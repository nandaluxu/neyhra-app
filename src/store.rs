use serde::{Deserialize, Serialize};
use std::{collections::HashMap, path::PathBuf, sync::OnceLock};

static DIR: OnceLock<PathBuf> = OnceLock::new();

pub fn set_dir(p: PathBuf) {
    let _ = DIR.set(p);
}

fn base_dir() -> PathBuf {
    let dir = DIR.get().cloned().unwrap_or_else(|| {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
        PathBuf::from(home).join(".neyhra")
    });
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn file() -> PathBuf {
    base_dir().join("data.json")
}

/// Folder sementara untuk hasil suara (mp3). Dikosongkan tiap app dibuka.
pub fn voice_dir() -> PathBuf {
    let d = base_dir().join("voice");
    let _ = std::fs::create_dir_all(&d);
    d
}

fn safe_name(id: &str) -> String {
    id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect()
}

/// Folder cache permanen (tidak pernah dikosongkan): avatar karakter + daftar karakter terakhir.
fn cache_dir() -> PathBuf {
    let d = base_dir().join("cache");
    let _ = std::fs::create_dir_all(&d);
    d
}

/// Avatar yang tersimpan di disk. `key` = alamat gambar lengkap; kalau alamatnya berubah, cache dianggap basi.
pub fn avatar_cached(id: &str, key: &str) -> Option<Vec<u8>> {
    let n = safe_name(id);
    let k = std::fs::read_to_string(cache_dir().join(format!("av_{n}.key"))).ok()?;
    if k != key {
        return None;
    }
    std::fs::read(cache_dir().join(format!("av_{n}.img"))).ok().filter(|b| !b.is_empty())
}

pub fn avatar_save(id: &str, key: &str, bytes: &[u8]) {
    let n = safe_name(id);
    // gambar dulu, kunci terakhir: kalau proses terputus di tengah, cache dianggap tidak ada
    if std::fs::write(cache_dir().join(format!("av_{n}.img")), bytes).is_ok() {
        let _ = std::fs::write(cache_dir().join(format!("av_{n}.key")), key);
    }
}

/// Balasan mentah /api/chars terakhir, supaya daftar karakter langsung tampil saat app dibuka.
pub fn chars_cache() -> Option<String> {
    std::fs::read_to_string(cache_dir().join("chars.json")).ok().filter(|s| !s.is_empty())
}

pub fn chars_cache_save(raw: &str) {
    let _ = std::fs::write(cache_dir().join("chars.json"), raw);
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Msg {
    pub r: String, // "user" | "char"
    pub x: String,
    pub t: u64, // detik epoch
    pub jp: String, // subtitle voice note
    pub vn: String, // teks yang diucapkan (dengan tag ekspresi)
    pub a: String,  // nama file mp3 di folder voice (kosong = tanpa suara)
}

/// Hasil layar AI Voice (permanen, mp3-nya di folder voice).
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct VNote {
    pub id: i32,
    pub char_id: String,
    pub label: String,
    pub text: String,
    pub t: u64,
    pub file: String,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Data {
    pub server: String,
    pub token: String,
    pub name: String,
    pub guest: bool,
    pub cid: String,
    pub theme: i32, // 0 otomatis, 1 terang, 2 gelap
    pub hist: HashMap<String, Vec<Msg>>,
    pub vcode: String,                      // kode voice (sama dengan di web)
    pub v_char: String,                     // karakter terpilih di layar Voice
    pub v_voice: HashMap<String, String>,   // karakter -> key suara terpilih
    pub v_results: Vec<VNote>,              // hasil AI Voice (permanen)
    pub v_note_off: bool,                   // voice note di chat dimatikan (default: nyala)
    pub v_lang: String,                     // id | jp | en | ko | zh (default jp, sama seperti web)
}

pub fn load() -> Data {
    let mut d: Data = std::fs::read_to_string(file())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    if d.server.is_empty() {
        d.server = crate::config::DEFAULT_SERVER.to_string();
    }
    if d.vcode.trim().is_empty() {
        d.vcode = crate::config::DEFAULT_VOICE_CODE.to_string();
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

pub fn new_id() -> String {
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(1);
    let p = std::process::id() as u128;
    format!("a{:x}{:x}", n, p.wrapping_mul(2654435761))
}
