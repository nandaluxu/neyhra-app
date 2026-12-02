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
}

pub fn chars(server: &str, token: &str) -> Result<Vec<CharData>, String> {
    let mut rq = agent().get(&format!("{}/api/chars", base(server)));
    if !token.is_empty() {
        rq = rq.set("Authorization", &format!("Bearer {token}"));
    }
    let j = rq
        .call()
        .map_err(err_of)?
        .into_json::<Value>()
        .map_err(|_| "Daftar karakter tidak terbaca".to_string())?;
    let s = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
    Ok(j.as_array()
        .map(|a| {
            a.iter()
                .map(|c| CharData {
                    id: s(c, "id"),
                    name: s(c, "name"),
                    tagline: s(c, "tagline"),
                    avatar: s(c, "avatar"),
                    greeting: s(c, "greeting"),
                })
                .filter(|c| !c.id.is_empty())
                .collect()
        })
        .unwrap_or_default())
}

/// Kirim pesan ke /api/chat tanpa voice. hist = (peran, teks) terakhir.
pub fn chat(
    server: &str,
    token: &str,
    cid: &str,
    char_id: &str,
    user_name: &str,
    message: &str,
    hist: Vec<(String, String)>,
) -> Result<String, String> {
    let h: Vec<Value> = hist.into_iter().map(|(r, x)| json!([r, x])).collect();
    let j = post(
        server,
        "/api/chat",
        token,
        json!({
            "clientId": cid, "char": char_id, "message": message,
            "userName": user_name, "history": h, "voice": { "on": false }
        }),
    )?;
    j["id"]
        .as_str()
        .map(String::from)
        .ok_or_else(|| "Balasan kosong".to_string())
}

/// Ambil gambar lalu kecilkan -> (rgba, lebar, tinggi)
pub fn avatar(server: &str, url: &str) -> Option<(Vec<u8>, u32, u32)> {
    let full = if url.starts_with("http") {
        url.to_string()
    } else if url.starts_with('/') {
        format!("{}{}", base(server), url)
    } else {
        return None;
    };
    let resp = agent().get(&full).call().ok()?;
    let mut buf = Vec::new();
    resp.into_reader().take(6_000_000).read_to_end(&mut buf).ok()?;
    let img = image::load_from_memory(&buf).ok()?.thumbnail(360, 480).to_rgba8();
    let (w, h) = (img.width(), img.height());
    Some((img.into_raw(), w, h))
}

pub fn logout(server: &str, token: &str) {
    let _ = post(server, "/api/auth/logout", token, json!({}));
}
