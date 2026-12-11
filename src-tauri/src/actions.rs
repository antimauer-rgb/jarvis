//! Akcje na komputerze wywoływane przez Jarvisa: otwieranie adresów i aplikacji.
//! Celowo wąskie: tylko adresy http(s) i skróty z menu Start (żadnych dowolnych poleceń).

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const NO_WINDOW: u32 = 0x0800_0000;

fn start_menu_dirs() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Ok(p) = std::env::var("ProgramData") {
        v.push(Path::new(&p).join("Microsoft/Windows/Start Menu/Programs"));
    }
    if let Ok(p) = std::env::var("APPDATA") {
        v.push(Path::new(&p).join("Microsoft/Windows/Start Menu/Programs"));
    }
    v
}

fn walk(dir: &Path, depth: u8, out: &mut Vec<PathBuf>) {
    if depth == 0 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            walk(&p, depth - 1, out);
        } else if p.extension().map(|x| x.eq_ignore_ascii_case("lnk")).unwrap_or(false) {
            out.push(p);
        }
    }
}

fn find_shortcut(name: &str) -> Option<PathBuf> {
    let q = name.to_lowercase();
    let mut all = Vec::new();
    for d in start_menu_dirs() {
        walk(&d, 4, &mut all);
    }
    all.into_iter()
        .filter(|p| {
            let stem = p.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
            !stem.contains("uninstall") && !stem.contains("odinstaluj") && stem.contains(&q)
        })
        .min_by_key(|p| p.file_stem().map(|s| s.len()).unwrap_or(999))
}

fn explorer(arg: &std::ffi::OsStr) -> Result<(), String> {
    Command::new("explorer.exe")
        .arg(arg)
        .creation_flags(NO_WINDOW)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn open_target(target: String) -> Result<String, String> {
    let t = target.trim();
    if t.is_empty() {
        return Err("Pusty cel.".into());
    }
    if t.starts_with("https://") || t.starts_with("http://") {
        explorer(std::ffi::OsStr::new(t))?;
        return Ok(format!("Otwieram {t}"));
    }
    if let Some(lnk) = find_shortcut(t) {
        let label = lnk.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        explorer(lnk.as_os_str())?;
        return Ok(format!("Uruchamiam {label}"));
    }
    // znane programy systemowe po prostej nazwie (bez znaków specjalnych)
    let simple = t.chars().all(|c| c.is_ascii_alphanumeric() || c == ' ' || c == '.' || c == '-' || c == '_');
    if simple && t.len() <= 40 {
        let ok = Command::new("cmd")
            .args(["/C", "start", "", t])
            .creation_flags(NO_WINDOW)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            return Ok(format!("Uruchamiam {t}"));
        }
    }
    Err(format!("Nie znalazłem aplikacji „{t}”."))
}
