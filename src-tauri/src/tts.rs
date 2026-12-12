//! Mowa Jarvisa: lokalny, neuralny głos (Piper) odtwarzany na wybranym głośniku.

use crate::{audio, voicepack};
use rodio::buffer::SamplesBuffer;
use rodio::{OutputStream, OutputStreamHandle, Sink};
use serde_json::json;
use std::collections::VecDeque;
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

const NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone)]
pub struct Cfg {
    pub voice: String,
    pub speed: f32, // 1.0 = normalnie, większe = szybciej
    pub output: Option<String>,
    pub volume: f32, // 0.0 - 1.5
}

impl Default for Cfg {
    fn default() -> Self {
        Cfg { voice: "darkman".into(), speed: 1.0, output: None, volume: 1.0 }
    }
}

enum Play {
    Clip { samples: Vec<f32>, rate: u32, gen: u64 },
    Stop,
    Reconfig,
}

pub struct Tts {
    synth_tx: Mutex<mpsc::Sender<(String, u64)>>,
    play_tx: Mutex<mpsc::Sender<Play>>,
    cfg: Arc<Mutex<Cfg>>,
    gen: Arc<AtomicU64>,
}

impl Tts {
    pub fn new(app: AppHandle, mic_paused: Arc<AtomicBool>) -> Tts {
        let cfg = Arc::new(Mutex::new(Cfg::default()));
        let gen = Arc::new(AtomicU64::new(0));
        let (synth_tx, synth_rx) = mpsc::channel::<(String, u64)>();
        let (play_tx, play_rx) = mpsc::channel::<Play>();

        // wątek syntezy (Piper)
        {
            let (app, cfg, gen, play_tx) = (app.clone(), cfg.clone(), gen.clone(), play_tx.clone());
            std::thread::spawn(move || {
                while let Ok((text, g)) = synth_rx.recv() {
                    if g != gen.load(Ordering::SeqCst) {
                        continue;
                    }
                    let c = cfg.lock().unwrap().clone();
                    match synth(&app, &c, &text) {
                        Ok((samples, rate)) => {
                            if g == gen.load(Ordering::SeqCst) {
                                let _ = play_tx.send(Play::Clip { samples, rate, gen: g });
                            }
                        }
                        Err(e) => {
                            let _ = app.emit("tts-error", json!({ "message": e }));
                        }
                    }
                }
            });
        }

        // wątek odtwarzania (rodio) + poziom głosu do wizualizacji
        {
            let (app, cfg, gen) = (app.clone(), cfg.clone(), gen.clone());
            std::thread::spawn(move || player(app, cfg, gen, play_rx, mic_paused));
        }

        Tts { synth_tx: Mutex::new(synth_tx), play_tx: Mutex::new(play_tx), cfg, gen }
    }

    pub fn speak(&self, text: String) {
        let g = self.gen.load(Ordering::SeqCst);
        let _ = self.synth_tx.lock().unwrap().send((text, g));
    }

    pub fn stop(&self) {
        self.gen.fetch_add(1, Ordering::SeqCst);
        let _ = self.play_tx.lock().unwrap().send(Play::Stop);
    }

    pub fn configure(&self, cfg: Cfg) {
        *self.cfg.lock().unwrap() = cfg;
        let _ = self.play_tx.lock().unwrap().send(Play::Reconfig);
    }
}

fn synth(app: &AppHandle, cfg: &Cfg, text: &str) -> Result<(Vec<f32>, u32), String> {
    let exe = voicepack::piper_exe(app).ok_or("Brak silnika głosu. Pobierz pakiet głosu w Ustawieniach.")?;
    let model = voicepack::voice_model(app, &cfg.voice).ok_or("Brak wybranego głosu. Pobierz go w Ustawieniach.")?;
    let dir = exe.parent().unwrap_or(std::path::Path::new(".")).to_path_buf();
    let out = std::env::temp_dir().join(format!("jarvis-tts-{}.wav", std::process::id()));
    let length_scale = (1.0 / cfg.speed.clamp(0.6, 1.8)).to_string();

    let mut child = Command::new(&exe)
        .current_dir(&dir)
        .arg("--model")
        .arg(&model)
        .args(["--length_scale", &length_scale, "--sentence_silence", "0.15", "--output_file"])
        .arg(&out)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(NO_WINDOW)
        .spawn()
        .map_err(|e| format!("Nie mogę uruchomić Pipera: {e}"))?;
    if let Some(mut si) = child.stdin.take() {
        let line = text.replace('\n', " ");
        let _ = si.write_all(line.as_bytes());
        let _ = si.write_all(b"\n");
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    if !status.success() {
        return Err("Piper zakończył się błędem.".into());
    }
    let mut reader = hound::WavReader::open(&out).map_err(|e| format!("Nie mogę odczytać mowy: {e}"))?;
    let spec = reader.spec();
    let samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Int => reader.samples::<i16>().filter_map(|s| s.ok()).map(|s| s as f32 / 32768.0).collect(),
        hound::SampleFormat::Float => reader.samples::<f32>().filter_map(|s| s.ok()).collect(),
    };
    let _ = std::fs::remove_file(&out);
    if samples.is_empty() {
        return Err("Piper nie zwrócił dźwięku.".into());
    }
    Ok((samples, spec.sample_rate))
}

fn envelope(samples: &[f32], rate: u32) -> Vec<f32> {
    let win = (rate as usize / 20).max(1); // 50 ms
    samples
        .chunks(win)
        .map(|c| ((c.iter().map(|x| x * x).sum::<f32>() / c.len() as f32).sqrt() * 5.0).min(1.0))
        .collect()
}

struct Out {
    _stream: OutputStream,
    _handle: OutputStreamHandle,
    sink: Sink,
    device: Option<String>,
}

fn open_out(cfg: &Cfg) -> Option<Out> {
    let dev = audio::find_output(&cfg.output)?;
    let (stream, handle) = OutputStream::try_from_device(&dev).ok()?;
    let sink = Sink::try_new(&handle).ok()?;
    sink.set_volume(cfg.volume);
    Some(Out { _stream: stream, _handle: handle, sink, device: cfg.output.clone() })
}

fn player(
    app: AppHandle,
    cfg: Arc<Mutex<Cfg>>,
    gen: Arc<AtomicU64>,
    rx: mpsc::Receiver<Play>,
    mic_paused: Arc<AtomicBool>,
) {
    let speaking = Arc::new(AtomicBool::new(false));
    let mut out: Option<Out> = None;
    let mut clips: VecDeque<(Instant, Instant, Vec<f32>)> = VecDeque::new();
    let mut play_end = Instant::now();
    let mut active = false;

    let end_speaking = |app: &AppHandle, speaking: &Arc<AtomicBool>, mic_paused: &Arc<AtomicBool>| {
        speaking.store(false, Ordering::SeqCst);
        let _ = app.emit("tts-level", json!({ "level": 0.0 }));
        let _ = app.emit("tts-end", json!({}));
        // chwila ciszy, żeby mikrofon nie złapał końcówki własnego głosu
        let (sp, mp) = (speaking.clone(), mic_paused.clone());
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(450));
            if !sp.load(Ordering::SeqCst) {
                mp.store(false, Ordering::SeqCst);
            }
        });
    };

    loop {
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(Play::Clip { samples, rate, gen: g }) => {
                if g != gen.load(Ordering::SeqCst) {
                    continue;
                }
                let c = cfg.lock().unwrap().clone();
                if out.is_none() {
                    out = open_out(&c);
                    if out.is_none() {
                        let _ = app.emit("tts-error", json!({ "message": "Nie mogę otworzyć wybranego głośnika." }));
                    }
                }
                if let Some(o) = &out {
                    let dur = Duration::from_secs_f32(samples.len() as f32 / rate as f32);
                    let now = Instant::now();
                    let start = if play_end > now { play_end } else { now };
                    let end = start + dur;
                    play_end = end;
                    clips.push_back((start, end, envelope(&samples, rate)));
                    o.sink.append(SamplesBuffer::new(1, rate, samples));
                    if !active {
                        active = true;
                        speaking.store(true, Ordering::SeqCst);
                        mic_paused.store(true, Ordering::SeqCst);
                        let _ = app.emit("tts-start", json!({}));
                    }
                }
            }
            Ok(Play::Stop) => {
                if let Some(o) = out.take() {
                    o.sink.stop();
                }
                clips.clear();
                play_end = Instant::now();
                if active {
                    active = false;
                    end_speaking(&app, &speaking, &mic_paused);
                }
            }
            Ok(Play::Reconfig) => {
                let c = cfg.lock().unwrap().clone();
                match &out {
                    Some(o) if o.device != c.output => {
                        out = None; // inny głośnik: otworzymy od nowa przy następnej wypowiedzi
                        clips.clear();
                        play_end = Instant::now();
                        if active {
                            active = false;
                            end_speaking(&app, &speaking, &mic_paused);
                        }
                    }
                    Some(o) => o.sink.set_volume(c.volume),
                    None => {}
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }

        // poziom głosu do wizualizacji
        let now = Instant::now();
        while clips.front().map(|c| c.1 <= now).unwrap_or(false) {
            clips.pop_front();
        }
        if let Some((s, _, env)) = clips.front() {
            if *s <= now {
                let idx = ((now - *s).as_millis() / 50) as usize;
                let lvl = env.get(idx).copied().unwrap_or(0.0);
                let _ = app.emit("tts-level", json!({ "level": lvl }));
            }
        }
        if active && clips.is_empty() && out.as_ref().map(|o| o.sink.empty()).unwrap_or(true) {
            active = false;
            end_speaking(&app, &speaking, &mic_paused);
        }
    }
}
