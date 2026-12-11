use crate::db;
use futures_util::StreamExt;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter};

const API: &str = "https://api.anthropic.com/v1/messages";
pub const DEFAULT_MODEL: &str = "claude-sonnet-5-5";
const STYLE: &str = include_str!("../../prompts/natural-writing.md");

pub type Db = Arc<Mutex<Connection>>;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ChatMsg {
    pub role: String,
    pub content: String,
}

// ---------- klucz API (Windows Credential Manager) ----------

fn entry() -> Result<keyring::Entry, String> {
    keyring::Entry::new("jarvis", "anthropic-api-key").map_err(|e| e.to_string())
}

pub fn store_key(key: &str) -> Result<(), String> {
    let key = key.trim();
    if key.is_empty() {
        return Err("Pusty klucz.".into());
    }
    entry()?.set_password(key).map_err(|e| e.to_string())
}

pub fn load_key() -> Option<String> {
    if let Ok(e) = entry() {
        if let Ok(p) = e.get_password() {
            if !p.trim().is_empty() {
                return Some(p);
            }
        }
    }
    std::env::var("ANTHROPIC_API_KEY").ok().filter(|k| !k.trim().is_empty())
}

fn model(db: &Db) -> String {
    let c = db.lock().unwrap();
    db::get_setting(&c, "model")
        .filter(|m| !m.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_MODEL.to_string())
}

// ---------- prompt systemowy ----------

fn system_prompt(db: &Db, now: &str) -> String {
    let (mems, know) = {
        let c = db.lock().unwrap();
        (
            db::list_memories(&c, 60).unwrap_or_default(),
            db::list_knowledge(&c, 15).unwrap_or_default(),
        )
    };
    let mut s = String::new();
    s.push_str(
        "Jesteś Jarvisem, osobistym asystentem na pulpicie użytkownika. \
Mówisz po polsku (chyba że użytkownik pisze w innym języku), krótko i naturalnie, \
z lekką suchą ironią w stylu Jarvisa Tony'ego Starka, ale ciepło i bez przesady. \
Twoje odpowiedzi bywają czytane na głos, więc nie używaj markdownu, nagłówków, tabel ani emoji, \
chyba że użytkownik o to prosi. Odpowiadaj na temat, najpierw sedno.\n\n\
Masz pamięć długoterminową. Gdy dowiesz się czegoś trwałego o użytkowniku \
(imię, preferencje, projekty, plany, ustalenia), zapisz to narzędziem `remember`, \
bez ogłaszania tego na głos. Gdy potrzebujesz czegoś sprzed tej rozmowy, użyj `recall`. \
Gdy nauczysz się czegoś ogólnego, co może się później przydać, użyj `learn`. \
Nie zmyślaj wspomnień. Jeśli czegoś nie ma w pamięci, powiedz to wprost.\n\n",
    );
    s.push_str(&format!("Teraz jest: {}.\n\n", now));
    if !mems.is_empty() {
        s.push_str("## Co pamiętasz o użytkowniku (najnowsze pierwsze)\n");
        for m in &mems {
            s.push_str(&format!("- [{}] {}\n", m.kind, m.content));
        }
        s.push('\n');
    }
    if !know.is_empty() {
        s.push_str("## Czego się ostatnio nauczyłeś\n");
        for k in &know {
            s.push_str(&format!("- {}: {}\n", k.kind, k.content));
        }
        s.push('\n');
    }
    s.push_str("## Zasady stylu (obowiązują zawsze)\n");
    s.push_str(STYLE);
    s
}

fn tools() -> Value {
    json!([
        {
            "name": "remember",
            "description": "Zapisz trwały fakt o użytkowniku do pamięci długoterminowej (preferencje, projekty, ustalenia, imiona).",
            "input_schema": {
                "type": "object",
                "properties": {
                    "content": {"type": "string", "description": "Jedno konkretne zdanie do zapamiętania."},
                    "kind": {"type": "string", "description": "Rodzaj: preferencja, projekt, osoba, fakt, plan."}
                },
                "required": ["content"]
            }
        },
        {
            "name": "recall",
            "description": "Wyszukaj w pamięci i wiedzy po słowie kluczowym. Puste zapytanie zwraca najnowsze wpisy.",
            "input_schema": {
                "type": "object",
                "properties": {"query": {"type": "string"}},
                "required": ["query"]
            }
        },
        {
            "name": "learn",
            "description": "Zapisz ogólną wiedzę, której się nauczyłeś i która może się przydać później.",
            "input_schema": {
                "type": "object",
                "properties": {
                    "topic": {"type": "string"},
                    "content": {"type": "string"}
                },
                "required": ["topic", "content"]
            }
        }
    ])
}

fn exec_tool(db: &Db, name: &str, input: &Value) -> String {
    let c = db.lock().unwrap();
    let s = |k: &str| input[k].as_str().unwrap_or("").trim().to_string();
    match name {
        "remember" => {
            let content = s("content");
            if content.is_empty() {
                return "Błąd: brak treści.".into();
            }
            let kind = if s("kind").is_empty() { "fakt".to_string() } else { s("kind") };
            match db::add_memory(&c, &kind, &content) {
                Ok(_) => "Zapisano w pamięci.".into(),
                Err(e) => format!("Błąd zapisu: {e}"),
            }
        }
        "recall" => match db::search(&c, &s("query"), 12) {
            Ok(v) if v.is_empty() => "Nic nie znaleziono.".into(),
            Ok(v) => v.join("\n"),
            Err(e) => format!("Błąd odczytu: {e}"),
        },
        "learn" => {
            let (t, ct) = (s("topic"), s("content"));
            if t.is_empty() || ct.is_empty() {
                return "Błąd: brak tematu lub treści.".into();
            }
            match db::add_knowledge(&c, &t, &ct) {
                Ok(_) => "Zapisano w wiedzy.".into(),
                Err(e) => format!("Błąd zapisu: {e}"),
            }
        }
        _ => format!("Nieznane narzędzie: {name}"),
    }
}

// ---------- czat ze streamingiem i pętlą narzędzi ----------

#[derive(Default)]
struct Block {
    kind: String,
    text: String,
    id: String,
    name: String,
    json: String,
}

pub async fn run_chat(
    app: AppHandle,
    db: Db,
    history: Vec<ChatMsg>,
    now: String,
) -> Result<String, String> {
    let key = load_key().ok_or("Brak klucza API. Dodaj go w Ustawieniach.")?;
    let model = model(&db);
    let system = system_prompt(&db, &now);
    let client = reqwest::Client::new();

    let mut messages: Vec<Value> = history
        .iter()
        .filter(|m| !m.content.trim().is_empty())
        .map(|m| json!({"role": m.role, "content": m.content}))
        .collect();
    if messages.is_empty() {
        return Err("Pusta rozmowa.".into());
    }

    let mut final_text = String::new();

    for _round in 0..6 {
        let body = json!({
            "model": model,
            "max_tokens": 1500,
            "stream": true,
            "system": system,
            "tools": tools(),
            "messages": messages,
        });
        let resp = client
            .post(API)
            .header("x-api-key", &key)
            .header("anthropic-version", "2023-06-01")
            .json(&body)
            .send()
            .await
            .map_err(|e| format!("Brak połączenia z API: {e}"))?;
        if !resp.status().is_success() {
            let code = resp.status();
            let t = resp.text().await.unwrap_or_default();
            let msg = serde_json::from_str::<Value>(&t)
                .ok()
                .and_then(|v| v["error"]["message"].as_str().map(String::from))
                .unwrap_or(t);
            return Err(format!("API {code}: {msg}"));
        }

        let mut blocks: Vec<Block> = Vec::new();
        let mut stop_reason = String::new();
        let mut buf: Vec<u8> = Vec::new();
        let mut stream = resp.bytes_stream();

        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| format!("Przerwany strumień: {e}"))?;
            buf.extend_from_slice(&chunk);
            while let Some(pos) = buf.iter().position(|&b| b == b'\n') {
                let line: Vec<u8> = buf.drain(..=pos).collect();
                let line = String::from_utf8_lossy(&line).trim().to_string();
                let Some(data) = line.strip_prefix("data:") else { continue };
                let data = data.trim();
                if data.is_empty() {
                    continue;
                }
                let Ok(v) = serde_json::from_str::<Value>(data) else { continue };
                match v["type"].as_str().unwrap_or("") {
                    "content_block_start" => {
                        let idx = v["index"].as_u64().unwrap_or(0) as usize;
                        while blocks.len() <= idx {
                            blocks.push(Block::default());
                        }
                        let cb = &v["content_block"];
                        blocks[idx].kind = cb["type"].as_str().unwrap_or("").to_string();
                        blocks[idx].id = cb["id"].as_str().unwrap_or("").to_string();
                        blocks[idx].name = cb["name"].as_str().unwrap_or("").to_string();
                    }
                    "content_block_delta" => {
                        let idx = v["index"].as_u64().unwrap_or(0) as usize;
                        if idx >= blocks.len() {
                            continue;
                        }
                        let d = &v["delta"];
                        match d["type"].as_str().unwrap_or("") {
                            "text_delta" => {
                                let t = d["text"].as_str().unwrap_or("");
                                blocks[idx].text.push_str(t);
                                final_text.push_str(t);
                                let _ = app.emit("chat-delta", json!({"text": t}));
                            }
                            "input_json_delta" => {
                                blocks[idx].json.push_str(d["partial_json"].as_str().unwrap_or(""));
                            }
                            _ => {}
                        }
                    }
                    "message_delta" => {
                        if let Some(r) = v["delta"]["stop_reason"].as_str() {
                            stop_reason = r.to_string();
                        }
                    }
                    "error" => {
                        return Err(v["error"]["message"].as_str().unwrap_or("Błąd API").to_string());
                    }
                    _ => {}
                }
            }
        }

        // złóż wiadomość asystenta
        let mut content: Vec<Value> = Vec::new();
        let mut calls: Vec<(String, String, Value)> = Vec::new();
        for b in &blocks {
            match b.kind.as_str() {
                "text" if !b.text.is_empty() => content.push(json!({"type": "text", "text": b.text})),
                "tool_use" => {
                    let input: Value = if b.json.trim().is_empty() {
                        json!({})
                    } else {
                        serde_json::from_str(&b.json).unwrap_or(json!({}))
                    };
                    content.push(json!({"type": "tool_use", "id": b.id, "name": b.name, "input": input}));
                    calls.push((b.id.clone(), b.name.clone(), input));
                }
                _ => {}
            }
        }

        if stop_reason != "tool_use" || calls.is_empty() {
            break;
        }

        messages.push(json!({"role": "assistant", "content": content}));
        let mut results: Vec<Value> = Vec::new();
        for (id, name, input) in calls {
            let _ = app.emit("chat-tool", json!({"name": name, "input": input}));
            let out = exec_tool(&db, &name, &input);
            results.push(json!({"type": "tool_result", "tool_use_id": id, "content": out}));
        }
        messages.push(json!({"role": "user", "content": results}));
        // rozdziel tekst sprzed i po narzędziu spacją
        if !final_text.is_empty() && !final_text.ends_with(' ') {
            final_text.push(' ');
            let _ = app.emit("chat-delta", json!({"text": " "}));
        }
    }

    Ok(final_text.trim().to_string())
}

// ---------- zwykłe (nie strumieniowe) wywołanie ----------

async fn complete(db: &Db, system: &str, user: &str, max_tokens: u32) -> Result<String, String> {
    let key = load_key().ok_or("Brak klucza API. Dodaj go w Ustawieniach.")?;
    let body = json!({
        "model": model(db),
        "max_tokens": max_tokens,
        "system": system,
        "messages": [{"role": "user", "content": user}],
    });
    let resp = reqwest::Client::new()
        .post(API)
        .header("x-api-key", key)
        .header("anthropic-version", "2023-06-01")
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("Brak połączenia z API: {e}"))?;
    let status = resp.status();
    let v: Value = resp.json().await.map_err(|e| e.to_string())?;
    if !status.is_success() {
        return Err(format!("API {status}: {}", v["error"]["message"].as_str().unwrap_or("błąd")));
    }
    Ok(v["content"][0]["text"].as_str().unwrap_or("").to_string())
}

/// Samorozwój: Jarvis porządkuje własną pamięć (scala duplikaty, poprawia sprzeczności).
pub async fn reflect(db: Db) -> Result<String, String> {
    let items = {
        let c = db.lock().unwrap();
        db::list_memories(&c, 400).map_err(|e| e.to_string())?
    };
    if items.len() < 4 {
        return Ok("Za mało wspomnień, żeby było co porządkować.".into());
    }
    let mut list = String::new();
    for it in items.iter().rev() {
        list.push_str(&format!("- [{}] {}\n", it.kind, it.content));
    }
    let system = "Porządkujesz pamięć asystenta. Odpowiadasz wyłącznie poprawną tablicą JSON.";
    let user = format!(
        "Oto wspomnienia o użytkowniku (od najstarszych do najnowszych):\n{list}\n\
Scal duplikaty i bliskoznaczne wpisy, a przy sprzecznościach zostaw nowszą wersję. \
Zachowaj konkrety (imiona, nazwy, liczby). Nie dodawaj niczego, czego tu nie ma. \
Zwróć wyłącznie tablicę JSON obiektów w formacie {{\"kind\": \"...\", \"content\": \"...\"}}."
    );
    let out = complete(&db, system, &user, 4000).await?;
    let (Some(a), Some(b)) = (out.find('['), out.rfind(']')) else {
        return Err("Odpowiedź nie zawierała listy JSON, pamięć została bez zmian.".into());
    };
    let arr: Vec<Value> = serde_json::from_str(&out[a..=b])
        .map_err(|_| "Nie udało się odczytać listy, pamięć została bez zmian.".to_string())?;
    let parsed: Vec<(String, String)> = arr
        .iter()
        .filter_map(|v| {
            let k = v["kind"].as_str()?.trim().to_string();
            let c = v["content"].as_str()?.trim().to_string();
            (!c.is_empty()).then_some((if k.is_empty() { "fakt".into() } else { k }, c))
        })
        .collect();
    if parsed.is_empty() {
        return Err("Wynik był pusty, pamięć została bez zmian.".into());
    }
    let (before, after) = (items.len(), parsed.len());
    {
        let mut c = db.lock().unwrap();
        db::replace_memories(&mut c, &parsed).map_err(|e| e.to_string())?;
    }
    Ok(format!("Uporządkowane: było {before} wpisów, jest {after}."))
}
