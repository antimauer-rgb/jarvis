//! Pakiet głosu: lokalny TTS (Piper) i STT (Whisper). Pobierany raz, na życzenie użytkownika.

use futures_util::StreamExt;
use serde::Serialize;
use serde_json::json;
use std::io::Write;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Emitter, Manager};

const PIPER_ZIP: &str =
    "https://github.com/rhasspy/piper/releases/download/2023.11.14-2/piper_windows_amd64.zip";
const WHISPER_ZIP: &str =
    "https://github.com/ggml-org/whisper.cpp/releases/download/v1.7.6/whisper-bin-x64.zip";
const WHISPER_MODEL_URL: &str =
    "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small-q5_1.bin";
const WHISPER_MODEL_FILE: &str = "ggml-small-q5_1.bin";

/// męskie: darkman, mc_speech; żeński: gosia
pub const VOICES: &[&str] = &["darkman", "mc_speech", "gosia"];

pub fn root(app: &AppHandle) -> PathBuf {
    app.path().app_data_dir().unwrap_or_default().join("voice")
}

fn find_file(dir: &Path, name: &str) -> Option<PathBuf> {
    let rd = std::fs::read_dir(dir).ok()?;
    let mut subdirs = Vec::new();
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            subdirs.push(p);
        } else if p.file_name().map(|n| n.eq_ignore_ascii_case(name)).unwrap_or(false) {
            return Some(p);
        }
    }
    subdirs.into_iter().find_map(|d| find_file(&d, name))
}

pub fn piper_exe(app: &AppHandle) -> Option<PathBuf> {
    find_file(&root(app).join("piper"), "piper.exe")
}

pub fn whisper_paths(app: &AppHandle) -> Option<(PathBuf, PathBuf)> {
    let exe = find_file(&root(app).join("whisper"), "whisper-cli.exe")
        .or_else(|| find_file(&root(app).join("whisper"), "main.exe"))?;
    let model = root(app).join("models").join(WHISPER_MODEL_FILE);
    model.exists().then_some((exe, model))
}

pub fn voice_model(app: &AppHandle, id: &str) -> Option<PathBuf> {
    if !VOICES.contains(&id) {
        return None;
    }
    let m = root(app).join("models").join(format!("pl_PL-{id}-medium.onnx"));
    let j = root(app).join("models").join(format!("pl_PL-{id}-medium.onnx.json"));
    (m.exists() && j.exists()).then_some(m)
}

#[derive(Serialize)]
pub struct Status {
    pub piper: bool,
    pub whisper: bool,
    pub stt_model: bool,
    pub voices: Vec<String>,
}

pub fn status(app: &AppHandle) -> Status {
    Status {
        piper: piper_exe(app).is_some(),
        whisper: find_file(&root(app).join("whisper"), "whisper-cli.exe").is_some(),
        stt_model: root(app).join("models").join(WHISPER_MODEL_FILE).exists(),
        voices: VOICES
            .iter()
            .filter(|v| voice_model(app, v).is_some())
            .map(|v| v.to_string())
            .collect(),
    }
}

async fn download(
    app: &AppHandle,
    label: &str,
    url: &str,
    dest: &Path,
    step: usize,
    steps: usize,
) -> Result<(), String> {
    if dest.exists() {
        return Ok(());
    }
    if let Some(p) = dest.parent() {
        std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    let resp = reqwest::Client::new()
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Pobieranie {label}: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Pobieranie {label}: serwer zwrócił {}", resp.status()));
    }
    let total = resp.content_length().unwrap_or(0);
    let part = dest.with_extension("part");
    let mut file = std::fs::File::create(&part).map_err(|e| e.to_string())?;
    let mut done: u64 = 0;
    let mut last = std::time::Instant::now();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| format!("Pobieranie {label}: {e}"))?;
        file.write_all(&chunk).map_err(|e| e.to_string())?;
        done += chunk.len() as u64;
        if last.elapsed().as_millis() > 150 {
            last = std::time::Instant::now();
            let _ = app.emit(
                "dl-progress",
                json!({ "label": label, "done": done, "total": total, "step": step, "steps": steps }),
            );
        }
    }
    drop(file);
    std::fs::rename(&part, dest).map_err(|e| e.to_string())
}

fn unzip(zip_path: &Path, to: &Path) -> Result<(), String> {
    let f = std::fs::File::open(zip_path).map_err(|e| e.to_string())?;
    let mut z = zip::ZipArchive::new(f).map_err(|e| e.to_string())?;
    for i in 0..z.len() {
        let mut entry = z.by_index(i).map_err(|e| e.to_string())?;
        let Some(rel) = entry.enclosed_name() else { continue }; // chroni przed ../ w archiwum
        let out = to.join(rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
        } else {
            if let Some(p) = out.parent() {
                std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
            }
            let mut o = std::fs::File::create(&out).map_err(|e| e.to_string())?;
            std::io::copy(&mut entry, &mut o).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

pub async fn install(app: AppHandle, voice: String) -> Result<(), String> {
    if !VOICES.contains(&voice.as_str()) {
        return Err("Nieznany głos.".into());
    }
    let r = root(&app);
    let st = status(&app);
    let steps = 4usize;

    if piper_exe(&app).is_none() {
        let zip = r.join("piper.zip");
        download(&app, "Piper (silnik głosu)", PIPER_ZIP, &zip, 1, steps).await?;
        let (z, to) = (zip.clone(), r.join("piper"));
        tauri::async_runtime::spawn_blocking(move || unzip(&z, &to)).await.map_err(|e| e.to_string())??;
        let _ = std::fs::remove_file(&zip);
    }
    if voice_model(&app, &voice).is_none() {
        let base = format!(
            "https://huggingface.co/rhasspy/piper-voices/resolve/main/pl/pl_PL/{voice}/medium/pl_PL-{voice}-medium.onnx"
        );
        let m = r.join("models").join(format!("pl_PL-{voice}-medium.onnx"));
        download(&app, &format!("Głos {voice}"), &base, &m, 2, steps).await?;
        let j = r.join("models").join(format!("pl_PL-{voice}-medium.onnx.json"));
        download(&app, &format!("Głos {voice} (konfiguracja)"), &format!("{base}.json"), &j, 2, steps).await?;
    }
    if !st.whisper {
        let zip = r.join("whisper.zip");
        download(&app, "Whisper (rozpoznawanie mowy)", WHISPER_ZIP, &zip, 3, steps).await?;
        let (z, to) = (zip.clone(), r.join("whisper"));
        tauri::async_runtime::spawn_blocking(move || unzip(&z, &to)).await.map_err(|e| e.to_string())??;
        let _ = std::fs::remove_file(&zip);
    }
    if !st.stt_model {
        download(
            &app,
            "Model rozpoznawania mowy",
            WHISPER_MODEL_URL,
            &r.join("models").join(WHISPER_MODEL_FILE),
            4,
            steps,
        )
        .await?;
    }
    let _ = app.emit("dl-done", json!({}));
    Ok(())
}
