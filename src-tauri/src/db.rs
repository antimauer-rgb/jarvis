use rusqlite::{params, Connection};
use serde::Serialize;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Serialize, Clone, Debug)]
pub struct Item {
    pub id: i64,
    /// dla pamięci: rodzaj (preferencja, projekt, fakt...), dla wiedzy: temat
    pub kind: String,
    pub content: String,
    pub created: i64,
}

#[derive(Serialize, Clone, Debug)]
pub struct Msg {
    pub role: String,
    pub content: String,
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn open(path: &Path) -> rusqlite::Result<Connection> {
    let c = Connection::open(path)?;
    c.execute_batch(
        "CREATE TABLE IF NOT EXISTS memories(
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            kind TEXT NOT NULL, content TEXT NOT NULL, created INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS knowledge(
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            topic TEXT NOT NULL, content TEXT NOT NULL, created INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS settings(
            key TEXT PRIMARY KEY, value TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS messages(
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            role TEXT NOT NULL, content TEXT NOT NULL, created INTEGER NOT NULL);",
    )?;
    Ok(c)
}

// ---- pamięć ----

pub fn add_memory(c: &Connection, kind: &str, content: &str) -> rusqlite::Result<()> {
    // proste odfiltrowanie dokładnych duplikatów
    let exists: i64 = c.query_row(
        "SELECT COUNT(*) FROM memories WHERE content = ?1",
        params![content],
        |r| r.get(0),
    )?;
    if exists == 0 {
        c.execute(
            "INSERT INTO memories(kind, content, created) VALUES (?1, ?2, ?3)",
            params![kind, content, now()],
        )?;
    }
    Ok(())
}

pub fn list_memories(c: &Connection, limit: i64) -> rusqlite::Result<Vec<Item>> {
    let mut s = c.prepare(
        "SELECT id, kind, content, created FROM memories ORDER BY id DESC LIMIT ?1",
    )?;
    let rows = s.query_map(params![limit], |r| {
        Ok(Item { id: r.get(0)?, kind: r.get(1)?, content: r.get(2)?, created: r.get(3)? })
    })?;
    rows.collect()
}

pub fn delete_memory(c: &Connection, id: i64) -> rusqlite::Result<()> {
    c.execute("DELETE FROM memories WHERE id = ?1", params![id])?;
    Ok(())
}

pub fn replace_memories(c: &mut Connection, items: &[(String, String)]) -> rusqlite::Result<()> {
    let tx = c.transaction()?;
    tx.execute("DELETE FROM memories", [])?;
    for (k, v) in items {
        tx.execute(
            "INSERT INTO memories(kind, content, created) VALUES (?1, ?2, ?3)",
            params![k, v, now()],
        )?;
    }
    tx.commit()
}

// ---- wiedza ----

pub fn add_knowledge(c: &Connection, topic: &str, content: &str) -> rusqlite::Result<()> {
    c.execute(
        "INSERT INTO knowledge(topic, content, created) VALUES (?1, ?2, ?3)",
        params![topic, content, now()],
    )?;
    Ok(())
}

pub fn list_knowledge(c: &Connection, limit: i64) -> rusqlite::Result<Vec<Item>> {
    let mut s = c.prepare(
        "SELECT id, topic, content, created FROM knowledge ORDER BY id DESC LIMIT ?1",
    )?;
    let rows = s.query_map(params![limit], |r| {
        Ok(Item { id: r.get(0)?, kind: r.get(1)?, content: r.get(2)?, created: r.get(3)? })
    })?;
    rows.collect()
}

pub fn delete_knowledge(c: &Connection, id: i64) -> rusqlite::Result<()> {
    c.execute("DELETE FROM knowledge WHERE id = ?1", params![id])?;
    Ok(())
}

/// Szukanie po obu tabelach; puste zapytanie zwraca najnowsze wpisy.
pub fn search(c: &Connection, query: &str, limit: i64) -> rusqlite::Result<Vec<String>> {
    let like = format!("%{}%", query.replace('%', "").replace('_', ""));
    let mut out = Vec::new();
    let mut s = c.prepare(
        "SELECT kind, content FROM memories WHERE content LIKE ?1 OR kind LIKE ?1 ORDER BY id DESC LIMIT ?2",
    )?;
    for r in s.query_map(params![like, limit], |r| {
        Ok(format!("[pamięć/{}] {}", r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })? {
        out.push(r?);
    }
    let mut s = c.prepare(
        "SELECT topic, content FROM knowledge WHERE content LIKE ?1 OR topic LIKE ?1 ORDER BY id DESC LIMIT ?2",
    )?;
    for r in s.query_map(params![like, limit], |r| {
        Ok(format!("[wiedza/{}] {}", r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })? {
        out.push(r?);
    }
    Ok(out)
}

// ---- ustawienia ----

pub fn get_setting(c: &Connection, key: &str) -> Option<String> {
    c.query_row("SELECT value FROM settings WHERE key = ?1", params![key], |r| r.get(0))
        .ok()
}

pub fn set_setting(c: &Connection, key: &str, value: &str) -> rusqlite::Result<()> {
    c.execute(
        "INSERT INTO settings(key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

// ---- historia rozmowy ----

pub fn add_message(c: &Connection, role: &str, content: &str) -> rusqlite::Result<()> {
    c.execute(
        "INSERT INTO messages(role, content, created) VALUES (?1, ?2, ?3)",
        params![role, content, now()],
    )?;
    Ok(())
}

pub fn recent_messages(c: &Connection, limit: i64) -> rusqlite::Result<Vec<Msg>> {
    let mut s = c.prepare(
        "SELECT role, content FROM (SELECT id, role, content FROM messages ORDER BY id DESC LIMIT ?1) ORDER BY id ASC",
    )?;
    let rows = s.query_map(params![limit], |r| Ok(Msg { role: r.get(0)?, content: r.get(1)? }))?;
    rows.collect()
}

pub fn clear_messages(c: &Connection) -> rusqlite::Result<()> {
    c.execute("DELETE FROM messages", [])?;
    Ok(())
}
