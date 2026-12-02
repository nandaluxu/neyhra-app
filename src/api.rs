use serde_json::{json, Value};
use std::io::Read;
use std::time::Duration;

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .timeout(Duration::from_secs(70))
        .build()
}

fn base(server: &str) -> String {
    server.trim().trim_end_matches('/').to_string()
}

fn err_of(e: ureq::Error) -> String {
    match e {
        ureq::Error::Status(_, r) => r
            .into_json::<Value>()
            .ok()
            .and_then(|j| j.get("error").and_then(|x| x.as_str()).map(String::from))
            .unwrap_or_else(|| "Server menolak permintaan".into()),
        _ => "Gagal terhubung ke server".into(),
    }
}

fn post(server: &str, path: &str, token: &str, body: Value) -> Result<Value, String> {
    let mut rq = agent()
        .post(&format!("{}{}", base(server), path))
        .set("Content-Type", "application/json");
    if !token.is_empty() {
        rq = rq.set("Authorization", &format!("Bearer {token}"));
    }
    rq.send_json(body)
        .map_err(err_of)?
        .into_json::<Value>()
        .map_err(|_| "Balasan server tidak terbaca".to_string())
}

pub struct Session {
    pub token: String,
    pub name: String,
}

pub fn auth(server: &str, register: bool, user: &str, pass: &str) -> Result<Session, String> {
    let path = if register { "/api/auth/register" } else { "/api/auth/login" };
    let j = post(server, path, "", json!({ "username": user, "password": pass }))?;
    Ok(Session {
        token: j["token"].as_str().unwrap_or("").to_string(),
        name: j["name"].as_str().unwrap_or(user).to_string(),
    })
}

pub struct CharData {
    pub id: String,
    pub name: String,
    pub tagline: String,
    pub avatar: String,
    pub greeting: String,
    pub novoice: bool,
    pub voices: Vec<(String, String)>, // (key, label); kosong = hanya 1 suara
}

/// Ambil /api/chars mentah (JSON)
pub fn chars_json(server: &str, token: &str) -> Result<Value, String> {
    let mut rq = agent().get(&format!("{}/api/chars", base(server)));
    if !token.is_empty() {
        rq = rq.set("Authorization", &format!("Bearer {token}"));
    }
    rq.call()
        .map_err(err_of)?
        .into_json::<Value>()
        .map_err(|_| "Daftar karakter tidak terbaca".to_string())
}

pub fn parse_chars(j: &Value) -> Vec<CharData> {
    let s = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
    j.as_array()
        .map(|a| {
            a.iter()
                .map(|c| CharData {
                    id: s(c, "id"),
                    name: s(c, "name"),
                    tagline: s(c, "tagline"),
                    avatar: s(c, "avatar"),
                    greeting: s(c, "greeting"),
                    novoice: c["novoice"].as_bool().unwrap_or(false),
                    voices: c["voices"]
                        .as_array()
                        .map(|v| v.iter().map(|x| (s(x, "key"), s(x, "label"))).collect())
                        .unwrap_or_default(),
                })
                .filter(|c| !c.id.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// Data akun dari cloud web (POST /api/auth/pull): JSON cadangan {app, chars:[{id, log:[...]}], wipes, ...}.
/// Ok(None) = akun belum punya data di cloud.
pub fn pull(server: &str, token: &str) -> Result<Option<Value>, String> {
    let j = post(server, "/api/auth/pull", token, json!({}))?;
    match j["data"].as_str() {
        Some(s) => serde_json::from_str::<Value>(s)
            .map(Some)
            .map_err(|_| "Data akun tidak terbaca".to_string()),
        None => Ok(None),
    }
}

pub struct ChatReply {
    pub id: String,
    pub jp: String, // subtitle (kosong kalau voice mati)
    pub vn: String, // teks untuk TTS (kosong kalau voice mati)
}

/// Kirim pesan ke /api/chat. lang = Some("jp"|"id"|"en"|"ko"|"zh") untuk minta voice note, None = teks saja.
pub fn chat(
    server: &str,
    token: &str,
    cid: &str,
    char_id: &str,
    user_name: &str,
    message: &str,
    hist: Vec<(String, String)>,
    lang: Option<&str>,
) -> Result<ChatReply, String> {
    let h: Vec<Value> = hist.into_iter().map(|(r, x)| json!([r, x])).collect();
    let voice = match lang {
        Some(l) => json!({ "on": true, "lang": l }),
        None => json!({ "on": false }),
    };
    let j = post(
        server,
        "/api/chat",
        token,
        json!({
            "clientId": cid, "char": char_id, "message": message,
            "userName": user_name, "history": h, "voice": voice
        }),
    )?;
    let id = j["id"].as_str().map(String::from).ok_or_else(|| "Balasan kosong".to_string())?;
    Ok(ChatReply {
        id,
        jp: j["jpText"].as_str().unwrap_or("").to_string(),
        vn: j["vn"].as_str().unwrap_or("").to_string(),
    })
}

/// alamat gambar lengkap (None kalau bukan http / path server)
pub fn avatar_url(server: &str, url: &str) -> Option<String> {
    if url.starts_with("http") {
        Some(url.to_string())
    } else if url.starts_with('/') {
        Some(format!("{}{}", base(server), url))
    } else {
        None
    }
}

/// Unduh gambar mentah (untuk disimpan permanen di disk)
pub fn avatar_download(full: &str) -> Option<Vec<u8>> {
    let resp = agent().get(full).call().ok()?;
    let mut buf = Vec::new();
    resp.into_reader().take(6_000_000).read_to_end(&mut buf).ok()?;
    Some(buf)
}

/// Decode + kecilkan -> (rgba, lebar, tinggi)
pub fn avatar_decode(buf: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    let img = image::load_from_memory(buf).ok()?.thumbnail(360, 480).to_rgba8();
    let (w, h) = (img.width(), img.height());
    Some((img.into_raw(), w, h))
}

pub fn logout(server: &str, token: &str) {
    let _ = post(server, "/api/auth/logout", token, json!({}));
}

/// Cek kode voice ke server (POST /api/unlock). Salah -> Err("Kode salah").
pub fn unlock(server: &str, code: &str) -> Result<(), String> {
    post(server, "/api/unlock", "", json!({ "code": code })).map(|_| ())
}

pub struct TtsErr {
    pub status: u16, // 0 = gagal jaringan
    pub msg: String,
}

/// Teks -> mp3 lewat POST /api/tts (sama dengan voice note di web).
pub fn tts(
    server: &str,
    token: &str,
    code: &str,
    char_id: &str,
    text: &str,
    voice: &str,
) -> Result<Vec<u8>, TtsErr> {
    let code: String = code.chars().filter(|c| (' '..='~').contains(c)).collect();
    let mut rq = agent()
        .post(&format!("{}/api/tts", base(server)))
        .set("Content-Type", "application/json")
        .set("x-voice-code", code.trim());
    if !token.is_empty() {
        rq = rq.set("Authorization", &format!("Bearer {token}"));
    }
    match rq.send_json(json!({ "char": char_id, "text": text, "voice": voice })) {
        Ok(resp) => {
            let mut buf = Vec::new();
            resp.into_reader()
                .take(12_000_000)
                .read_to_end(&mut buf)
                .map_err(|_| TtsErr { status: 0, msg: "Audio terputus, coba lagi".into() })?;
            if buf.is_empty() {
                return Err(TtsErr { status: 0, msg: "Audio kosong".into() });
            }
            Ok(buf)
        }
        Err(ureq::Error::Status(status, r)) => {
            let msg = r
                .into_json::<Value>()
                .ok()
                .and_then(|j| j.get("error").and_then(|x| x.as_str()).map(String::from))
                .unwrap_or_else(|| "Gagal membuat suara".into());
            Err(TtsErr { status, msg })
        }
        Err(_) => Err(TtsErr { status: 0, msg: "Gagal terhubung ke server".into() }),
    }
}
