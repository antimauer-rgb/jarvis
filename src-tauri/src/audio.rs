//! Mikrofon: wybór urządzenia, nagrywanie, wykrywanie mowy (VAD) i transkrypcja Whisperem.

use crate::voicepack;
use rodio::cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use rodio::cpal::{self, SampleFormat};
use serde::Serialize;
use serde_json::json;
use std::collections::VecDeque;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Instant;
use tauri::{AppHandle, Emitter};

const NO_WINDOW: u32 = 0x0800_0000;
const RATE: usize = 16_000;
const FRAME: usize = 320; // 20 ms

#[derive(Serialize)]
pub struct Devices {
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    pub default_in: Option<String>,
    pub default_out: Option<String>,
}

pub fn list_devices() -> Devices {
    let host = cpal::default_host();
    let names = |it: Result<Vec<cpal::Device>, String>| -> Vec<String> {
        it.unwrap_or_default().iter().filter_map(|d| d.name().ok()).collect()
    };
    let inputs = names(host.input_devices().map(|i| i.collect()).map_err(|e| e.to_string()));
    let outputs = names(host.output_devices().map(|i| i.collect()).map_err(|e| e.to_string()));
    Devices {
        inputs,
        outputs,
        default_in: host.default_input_device().and_then(|d| d.name().ok()),
        default_out: host.default_output_device().and_then(|d| d.name().ok()),
    }
}

pub fn find_input(name: &Option<String>) -> Option<cpal::Device> {
    let host = cpal::default_host();
    if let Some(n) = name.as_ref().filter(|n| !n.is_empty()) {
        if let Ok(mut it) = host.input_devices() {
            if let Some(d) = it.find(|d| d.name().ok().as_deref() == Some(n.as_str())) {
                return Some(d);
            }
        }
    }
    host.default_input_device()
}

pub fn find_output(name: &Option<String>) -> Option<cpal::Device> {
    let host = cpal::default_host();
    if let Some(n) = name.as_ref().filter(|n| !n.is_empty()) {
        if let Ok(mut it) = host.output_devices() {
            if let Some(d) = it.find(|d| d.name().ok().as_deref() == Some(n.as_str())) {
                return Some(d);
            }
        }
    }
    host.default_output_device()
}

// ---------- wykrywanie mowy ----------

struct Vad {
    app: AppHandle,
    tx: mpsc::Sender<Vec<f32>>,
    paused: Arc<AtomicBool>,
    acc: f32,
    cnt: f32,
    phase: f32,
    frame: Vec<f32>,
    in_speech: bool,
    speech_frames: u32,
    silence_frames: u32,
    preroll: VecDeque<Vec<f32>>,
    utt: Vec<f32>,
    noise: f32,
    n: u32,
}

impl Vad {
    fn new(app: AppHandle, tx: mpsc::Sender<Vec<f32>>, paused: Arc<AtomicBool>) -> Self {
        Vad {
            app,
            tx,
            paused,
            acc: 0.0,
            cnt: 0.0,
            phase: 0.0,
            frame: Vec::with_capacity(FRAME),
            in_speech: false,
            speech_frames: 0,
            silence_frames: 0,
            preroll: VecDeque::new(),
            utt: Vec::new(),
            noise: 0.004,
            n: 0,
        }
    }

    fn feed(&mut self, data: &[f32], ch: usize, rate: f32) {
        let ratio = rate / RATE as f32;
        for chunk in data.chunks(ch.max(1)) {
            let m = chunk.iter().sum::<f32>() / chunk.len() as f32;
            self.acc += m;
            self.cnt += 1.0;
            self.phase += 1.0;
            if self.phase >= ratio {
                self.phase -= ratio;
                let s = self.acc / self.cnt;
                self.acc = 0.0;
                self.cnt = 0.0;
                self.frame.push(s);
                if self.frame.len() == FRAME {
                    let f = std::mem::replace(&mut self.frame, Vec::with_capacity(FRAME));
                    self.on_frame(f);
                }
            }
        }
    }

    fn on_frame(&mut self, f: Vec<f32>) {
        let rms = (f.iter().map(|x| x * x).sum::<f32>() / f.len() as f32).sqrt();
        self.n += 1;
        if self.n % 3 == 0 {
            let lvl = if self.paused.load(Ordering::Relaxed) { 0.0 } else { (rms * 9.0).min(1.0) };
            let _ = self.app.emit("mic-level", json!({ "level": lvl }));
        }
        // Jarvis mówi: nie słuchaj (żeby nie słyszeć samego siebie)
        if self.paused.load(Ordering::Relaxed) {
            self.reset();
            return;
        }
        if !self.in_speech {
            self.noise = (self.noise * 0.97 + rms * 0.03).clamp(0.0015, 0.05);
        }
        let thr = (self.noise * 3.2).max(0.013);
        if !self.in_speech {
            self.preroll.push_back(f);
            while self.preroll.len() > 14 {
                self.preroll.pop_front();
            }
            if rms > thr {
                self.speech_frames += 1;
                if self.speech_frames >= 3 {
                    self.in_speech = true;
                    self.silence_frames = 0;
                    self.utt = self.preroll.drain(..).flatten().collect();
                }
            } else {
                self.speech_frames = 0;
            }
        } else {
            self.utt.extend_from_slice(&f);
            if rms > thr {
                self.silence_frames = 0;
            } else {
                self.silence_frames += 1;
            }
            if self.silence_frames >= 36 || self.utt.len() > RATE * 20 {
                self.finish();
            }
        }
    }

    fn finish(&mut self) {
        let utt = std::mem::take(&mut self.utt);
        self.reset();
        if utt.len() >= RATE * 6 / 10 {
            let _ = self.tx.send(utt);
        }
    }

    fn reset(&mut self) {
        self.in_speech = false;
        self.speech_frames = 0;
        self.silence_frames = 0;
        self.utt.clear();
        self.preroll.clear();
    }
}

// ---------- sterowanie nagrywaniem ----------

pub struct Mic {
    pub paused: Arc<AtomicBool>,
    stop: Mutex<Option<mpsc::Sender<()>>>,
    transcriber: Mutex<Option<mpsc::Sender<Vec<f32>>>>,
}

impl Default for Mic {
    fn default() -> Self {
        Mic { paused: Arc::new(AtomicBool::new(false)), stop: Mutex::new(None), transcriber: Mutex::new(None) }
    }
}

impl Mic {
    pub fn stop(&self) {
        if let Some(tx) = self.stop.lock().unwrap().take() {
            let _ = tx.send(());
        }
        self.transcriber.lock().unwrap().take();
    }

    pub fn start(&self, app: AppHandle, device: Option<String>) -> Result<(), String> {
        self.stop();
        let (utt_tx, utt_rx) = mpsc::channel::<Vec<f32>>();
        spawn_transcriber(app.clone(), utt_rx);

        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();
        let paused = self.paused.clone();
        let app2 = app.clone();
        let utt_tx2 = utt_tx.clone();

        std::thread::spawn(move || {
            let build = || -> Result<cpal::Stream, String> {
                let dev = find_input(&device).ok_or("Nie znalazłem żadnego mikrofonu.")?;
                let cfg = dev.default_input_config().map_err(|e| format!("Mikrofon: {e}"))?;
                let rate = cfg.sample_rate().0 as f32;
                let ch = cfg.channels() as usize;
                let fmt = cfg.sample_format();
                let mut vad = Vad::new(app2.clone(), utt_tx2.clone(), paused.clone());
                let app_err = app2.clone();
                let err_fn = move |e: cpal::StreamError| {
                    let _ = app_err.emit("stt-error", json!({ "message": format!("Błąd mikrofonu: {e}") }));
                };
                let conf: cpal::StreamConfig = cfg.into();
                let stream = match fmt {
                    SampleFormat::F32 => dev.build_input_stream(
                        &conf,
                        move |d: &[f32], _: &cpal::InputCallbackInfo| vad.feed(d, ch, rate),
                        err_fn,
                        None,
                    ),
                    SampleFormat::I16 => dev.build_input_stream(
                        &conf,
                        move |d: &[i16], _: &cpal::InputCallbackInfo| {
                            let v: Vec<f32> = d.iter().map(|s| *s as f32 / 32768.0).collect();
                            vad.feed(&v, ch, rate)
                        },
                        err_fn,
                        None,
                    ),
                    SampleFormat::U16 => dev.build_input_stream(
                        &conf,
                        move |d: &[u16], _: &cpal::InputCallbackInfo| {
                            let v: Vec<f32> = d.iter().map(|s| (*s as f32 - 32768.0) / 32768.0).collect();
                            vad.feed(&v, ch, rate)
                        },
                        err_fn,
                        None,
                    ),
                    other => return Err(format!("Nieobsługiwany format mikrofonu: {other:?}")),
                }
                .map_err(|e| format!("Nie mogę otworzyć mikrofonu: {e}"))?;
                stream.play().map_err(|e| format!("Nie mogę uruchomić mikrofonu: {e}"))?;
                Ok(stream)
            };
            match build() {
                Ok(stream) => {
                    let _ = ready_tx.send(Ok(()));
                    let _ = stop_rx.recv(); // trzymaj strumień, aż ktoś poprosi o stop
                    drop(stream);
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                }
            }
        });

        match ready_rx.recv_timeout(std::time::Duration::from_secs(8)) {
            Ok(Ok(())) => {
                *self.stop.lock().unwrap() = Some(stop_tx);
                *self.transcriber.lock().unwrap() = Some(utt_tx);
                Ok(())
            }
            Ok(Err(e)) => Err(e),
            Err(_) => Err("Mikrofon nie odpowiedział w czasie.".into()),
        }
    }
}

// ---------- transkrypcja (Whisper) ----------

const HALLUCINATIONS: &[&str] = &[
    "dziękuję za oglądanie",
    "dziękuję za uwagę",
    "napisy stworzone przez społeczność amara.org",
    "napisy stworzone przez",
    "subskrybuj",
    "dziękuję.",
    "do zobaczenia",
    "[muzyka]",
    "(muzyka)",
];

fn spawn_transcriber(app: AppHandle, rx: mpsc::Receiver<Vec<f32>>) {
    std::thread::spawn(move || {
        let mut warned = false;
        while let Ok(utt) = rx.recv() {
            let Some((exe, model)) = voicepack::whisper_paths(&app) else {
                if !warned {
                    warned = true;
                    let _ = app.emit(
                        "stt-error",
                        json!({ "message": "Brak pakietu głosu. Pobierz go w Ustawieniach (sekcja Głos)." }),
                    );
                }
                continue;
            };
            let _ = app.emit("stt-busy", json!({ "busy": true }));
            let started = Instant::now();
            let text = transcribe(&exe, &model, &utt);
            let _ = app.emit("stt-busy", json!({ "busy": false }));
            match text {
                Ok(t) => {
                    let t = t.trim().to_string();
                    let low = t.to_lowercase();
                    let junk = t.chars().filter(|c| c.is_alphanumeric()).count() < 2
                        || HALLUCINATIONS.iter().any(|h| low.trim_matches(|c: char| !c.is_alphanumeric() && c != '[' && c != '(') == *h || low.starts_with(h));
                    if !junk {
                        let _ = app.emit(
                            "stt-result",
                            json!({ "text": t, "ms": started.elapsed().as_millis() as u64 }),
                        );
                    }
                }
                Err(e) => {
                    let _ = app.emit("stt-error", json!({ "message": e }));
                }
            }
        }
    });
}

fn transcribe(exe: &std::path::Path, model: &std::path::Path, samples: &[f32]) -> Result<String, String> {
    let dir = std::env::temp_dir().join("jarvis-stt");
    let _ = std::fs::create_dir_all(&dir);
    let wav = dir.join(format!("u{}.wav", std::process::id()));
    {
        let spec = hound::WavSpec { channels: 1, sample_rate: RATE as u32, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        let mut w = hound::WavWriter::create(&wav, spec).map_err(|e| e.to_string())?;
        for s in samples {
            w.write_sample((s.clamp(-1.0, 1.0) * 32767.0) as i16).map_err(|e| e.to_string())?;
        }
        w.finalize().map_err(|e| e.to_string())?;
    }
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(2, 8);
    let out = Command::new(exe)
        .current_dir(exe.parent().unwrap_or(std::path::Path::new(".")))
        .args(["-m"])
        .arg(model)
        .args(["-l", "pl", "-nt", "-np", "-bs", "1", "-bo", "1", "-t", &threads.to_string(), "--prompt", "Jarvis, słuchaj.", "-f"])
        .arg(&wav)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(NO_WINDOW)
        .output()
        .map_err(|e| format!("Nie mogę uruchomić Whispera: {e}"))?;
    let _ = std::fs::remove_file(&wav);
    if !out.status.success() {
        return Err(format!("Whisper zwrócił błąd: {}", String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or("")));
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" "))
}
