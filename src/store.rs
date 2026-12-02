use serde::{Deserialize, Serialize};
use std::{collections::HashMap, path::PathBuf, sync::OnceLock};

static DIR: OnceLock<PathBuf> = OnceLock::new();

pub fn set_dir(p: PathBuf) {
    let _ = DIR.set(p);
}

fn file() -> PathBuf {
    let dir = DIR.get().cloned().unwrap_or_else(|| {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
        PathBuf::from(home).join(".neyhra")
    });
    let _ = std::fs::create_dir_all(&dir);
    dir.join("data.json")
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Msg {
    pub r: String, // "user" | "char"
    pub x: String,
    pub t: u64, // detik epoch
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Data {
    pub server: String,
    pub token: String,
    pub name: String,
    pub guest: bool,
    pub cid: String,
    pub theme: i32, // 0 otomatis, 1 terang, 2 gelap
    pub hist: HashMap<String, Vec<Msg>>,
}

pub fn load() -> Data {
    let mut d: Data = std::fs::read_to_string(file())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    if d.server.is_empty() {
        d.server = crate::config::DEFAULT_SERVER.to_string();
    }
    if d.cid.is_empty() {
        d.cid = new_id();
    }
    d
}

pub fn save(d: &Data) {
    if let Ok(s) = serde_json::to_string(d) {
        let _ = std::fs::write(file(), s);
    }
}

pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn new_id() -> String {
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(1);
    let p = std::process::id() as u128;
    format!("a{:x}{:x}", n, p.wrapping_mul(2654435761))
}
