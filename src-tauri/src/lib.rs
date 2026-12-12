mod actions;
mod audio;
mod claude;
mod db;
mod tts;
mod voicepack;

use claude::{ChatMsg, Db};
use std::sync::{Arc, Mutex};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};

struct AppState {
    db: Db,
}

fn err<E: ToString>(e: E) -> String {
    e.to_string()
}

#[tauri::command]
async fn send_message(
    app: AppHandle,
    state: State<'_, AppState>,
    history: Vec<ChatMsg>,
    now: String,
) -> Result<String, String> {
    let brain = {
        let c = state.db.lock().unwrap();
        db::get_setting(&c, "brain").unwrap_or_else(|| "auto".into())
    };
    let use_api = match brain.as_str() {
        "api" => true,
        "cli" => false,
        _ => claude::load_key().is_some(),
    };
    if use_api {
        match claude::run_chat(app.clone(), state.db.clone(), history.clone(), now.clone()).await {
            Err(e) if brain == "auto" && e.contains("credit balance") && claude::find_cli().is_some() => {
                claude::run_cli_chat(app, state.db.clone(), history, now).await
            }
            other => other,
        }
    } else {
        claude::run_cli_chat(app, state.db.clone(), history, now).await
    }
}

#[derive(serde::Serialize)]
struct BrainStatus {
    cli: Option<String>,
    has_key: bool,
    workspace: String,
}

#[tauri::command]
fn brain_status() -> BrainStatus {
    BrainStatus {
        cli: claude::find_cli(),
        has_key: claude::load_key().is_some(),
        workspace: claude::workspace_dir().to_string_lossy().to_string(),
    }
}

#[tauri::command]
fn remember_cmd(state: State<'_, AppState>, kind: String, content: String) -> Result<(), String> {
    let c = state.db.lock().unwrap();
    db::add_memory(&c, if kind.trim().is_empty() { "fakt" } else { kind.trim() }, content.trim()).map_err(err)
}

#[tauri::command]
fn learn_cmd(state: State<'_, AppState>, topic: String, content: String) -> Result<(), String> {
    let c = state.db.lock().unwrap();
    db::add_knowledge(&c, topic.trim(), content.trim()).map_err(err)
}

#[tauri::command]
fn audio_devices() -> audio::Devices {
    audio::list_devices()
}

#[tauri::command]
async fn mic_start(app: AppHandle, device: Option<String>) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mic = app.state::<audio::Mic>();
        mic.start(app.clone(), device)
    })
    .await
    .map_err(err)?
}

#[tauri::command]
fn mic_stop(state: State<'_, audio::Mic>) {
    state.stop();
}

#[tauri::command]
fn tts_speak(state: State<'_, tts::Tts>, text: String) {
    if !text.trim().is_empty() {
        state.speak(text);
    }
}

#[tauri::command]
fn tts_stop(state: State<'_, tts::Tts>) {
    state.stop();
}

#[tauri::command]
fn tts_config(state: State<'_, tts::Tts>, voice: String, speed: f32, output: Option<String>, volume: f32) {
    state.configure(tts::Cfg { voice, speed, output, volume });
}

#[tauri::command]
fn voice_status(app: AppHandle) -> voicepack::Status {
    voicepack::status(&app)
}

#[tauri::command]
async fn install_voice_pack(app: AppHandle, voice: String) -> Result<(), String> {
    voicepack::install(app, voice).await
}

#[tauri::command]
fn set_api_key(key: String) -> Result<(), String> {
    claude::store_key(&key)
}

#[tauri::command]
fn has_api_key() -> bool {
    claude::load_key().is_some()
}

#[tauri::command]
fn list_memories(state: State<'_, AppState>) -> Result<Vec<db::Item>, String> {
    let c = state.db.lock().unwrap();
    db::list_memories(&c, 500).map_err(err)
}

#[tauri::command]
fn delete_memory(state: State<'_, AppState>, id: i64) -> Result<(), String> {
    let c = state.db.lock().unwrap();
    db::delete_memory(&c, id).map_err(err)
}

#[tauri::command]
fn list_knowledge(state: State<'_, AppState>) -> Result<Vec<db::Item>, String> {
    let c = state.db.lock().unwrap();
    db::list_knowledge(&c, 500).map_err(err)
}

#[tauri::command]
fn delete_knowledge(state: State<'_, AppState>, id: i64) -> Result<(), String> {
    let c = state.db.lock().unwrap();
    db::delete_knowledge(&c, id).map_err(err)
}

#[tauri::command]
async fn reflect(state: State<'_, AppState>) -> Result<String, String> {
    claude::reflect(state.db.clone()).await
}

#[tauri::command]
fn get_setting(state: State<'_, AppState>, key: String) -> Option<String> {
    let c = state.db.lock().unwrap();
    db::get_setting(&c, &key)
}

#[tauri::command]
fn set_setting(state: State<'_, AppState>, key: String, value: String) -> Result<(), String> {
    let c = state.db.lock().unwrap();
    db::set_setting(&c, &key, &value).map_err(err)
}

#[tauri::command]
fn load_history(state: State<'_, AppState>, limit: i64) -> Result<Vec<db::Msg>, String> {
    let c = state.db.lock().unwrap();
    db::recent_messages(&c, limit).map_err(err)
}

#[tauri::command]
fn save_message(state: State<'_, AppState>, role: String, content: String) -> Result<(), String> {
    let c = state.db.lock().unwrap();
    db::add_message(&c, &role, &content).map_err(err)
}

#[tauri::command]
fn clear_history(state: State<'_, AppState>) -> Result<(), String> {
    let c = state.db.lock().unwrap();
    db::clear_messages(&c).map_err(err)
}

fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            // baza w katalogu danych aplikacji
            let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let conn = db::open(&dir.join("jarvis.db")).map_err(|e| e.to_string())?;
            app.manage(AppState { db: Arc::new(Mutex::new(conn)) });
            let mic = audio::Mic::default();
            let tts = tts::Tts::new(app.handle().clone(), mic.paused.clone());
            app.manage(mic);
            app.manage(tts);

            // tray
            let show = MenuItem::with_id(app, "show", "Pokaż Jarvisa", true, None::<&str>)?;
            let mic = MenuItem::with_id(app, "mic", "Włącz / wycisz mikrofon", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Wyjdź", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show, &mic, &quit])?;
            let mut tray = TrayIconBuilder::new()
                .tooltip("Jarvis")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => show_main(app),
                    "mic" => {
                        let _ = app.emit("toggle-mic", ());
                    }
                    "quit" => app.exit(0),
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        show_main(tray.app_handle());
                    }
                });
            if let Some(icon) = app.default_window_icon() {
                tray = tray.icon(icon.clone());
            }
            tray.build(app)?;
            Ok(())
        })
        .on_window_event(|window, event| {
            // zamknięcie = schowanie do tray
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![
            send_message,
            brain_status,
            remember_cmd,
            learn_cmd,
            audio_devices,
            mic_start,
            mic_stop,
            tts_speak,
            tts_stop,
            tts_config,
            voice_status,
            install_voice_pack,
            actions::open_target,
            set_api_key,
            has_api_key,
            list_memories,
            delete_memory,
            list_knowledge,
            delete_knowledge,
            reflect,
            get_setting,
            set_setting,
            load_history,
            save_message,
            clear_history,
        ])
        .run(tauri::generate_context!())
        .expect("błąd uruchomienia Jarvisa");
}
