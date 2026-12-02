slint::include_modules!();

mod api;
mod audio;
mod config;
mod store;

use slint::{ComponentHandle, Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel, Weak};
use std::{
    cell::RefCell,
    collections::HashMap,
    rc::Rc,
    sync::{Arc, Mutex},
    time::Duration,
};

struct App {
    data: store::Data,
    chars: Vec<api::CharData>,
    cur: String,
    query: String,
    // Voice AI
    v_query: String,
    v_seq: i32,
    playing: String, // nama file mp3 yang sedang diputar ("" = tidak ada)
}
type Shared = Arc<Mutex<App>>;

thread_local! {
    // gambar avatar (Image tidak Send, jadi hanya hidup di thread UI)
    static AV: RefCell<HashMap<String, Image>> = RefCell::new(HashMap::new());
}

fn avatar_of(id: &str) -> Option<Image> {
    AV.with(|m| m.borrow().get(id).cloned())
}

fn initial(name: &str) -> slint::SharedString {
    name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default().into()
}

fn hhmm(t: u64) -> String {
    let s = (t + 7 * 3600) % 86400; // WIB
    format!("{:02}:{:02}", s / 3600, s % 3600 / 60)
}

fn on_ui<F: FnOnce(&MainWindow) + Send + 'static>(w: &Weak<MainWindow>, f: F) {
    let _ = w.upgrade_in_event_loop(move |u| f(&u));
}

fn toast(ui: &MainWindow, msg: &str) {
    ui.set_toast(msg.into());
    let w = ui.as_weak();
    slint::Timer::single_shot(Duration::from_millis(2600), move || {
        if let Some(u) = w.upgrade() {
            u.set_toast("".into());
        }
    });
}

fn scroll_later(ui: &MainWindow) {
    let w = ui.as_weak();
    slint::Timer::single_shot(Duration::from_millis(80), move || {
        if let Some(u) = w.upgrade() {
            u.invoke_scroll_bottom();
        }
    });
}

fn rebuild_chars(ui: &MainWindow, app: &Shared) {
    let (items, total) = {
        let a = app.lock().unwrap();
        let q = a.query.to_lowercase();
        let v: Vec<CharItem> = a
            .chars
            .iter()
            .filter(|c| q.is_empty() || c.name.to_lowercase().contains(&q) || c.tagline.to_lowercase().contains(&q))
            .map(|c| {
                let av = avatar_of(&c.id);
                CharItem {
                    id: c.id.clone().into(),
                    name: c.name.clone().into(),
                    tagline: c.tagline.clone().into(),
                    initial: initial(&c.name),
                    has_avatar: av.is_some(),
                    avatar: av.unwrap_or_default(),
                }
            })
            .collect();
        (v, a.chars.len())
    };
    ui.set_chars(ModelRc::from(Rc::new(VecModel::from(items))));
    ui.set_char_total(total as i32);
}

fn rebuild_recents(ui: &MainWindow, app: &Shared) {
    let items = {
        let a = app.lock().unwrap();
        let mut v: Vec<(u64, RecentItem)> = Vec::new();
        for c in &a.chars {
            if let Some(last) = a.data.hist.get(&c.id).and_then(|h| h.last()) {
                let av = avatar_of(&c.id);
                let prev: String = last.x.chars().take(60).collect();
                v.push((
                    last.t,
                    RecentItem {
                        id: c.id.clone().into(),
                        name: c.name.clone().into(),
                        preview: prev.into(),
                        time: hhmm(last.t).into(),
                        initial: initial(&c.name),
                        has_avatar: av.is_some(),
                        avatar: av.unwrap_or_default(),
                    },
                ));
            }
        }
        v.sort_by(|a, b| b.0.cmp(&a.0));
        v.into_iter().map(|x| x.1).collect::<Vec<_>>()
    };
    ui.set_recents(ModelRc::from(Rc::new(VecModel::from(items))));
}


const VOICE_MAX: usize = 800;

fn lang_of(d: &store::Data) -> String {
    match d.v_lang.as_str() {
        "id" | "jp" | "en" | "ko" | "zh" => d.v_lang.clone(),
        _ => "jp".to_string(),
    }
}

/// key suara yang dipakai untuk karakter ini (pilihan user, atau yang pertama)
fn voice_key(a: &App, c: &api::CharData) -> String {
    if c.voices.len() < 2 {
        return String::new();
    }
    match a.data.v_voice.get(&c.id) {
        Some(k) if c.voices.iter().any(|v| &v.0 == k) => k.clone(),
        _ => c.voices[0].0.clone(),
    }
}

fn rebuild_voice(ui: &MainWindow, app: &Shared) {
    let a = app.lock().unwrap();
    let q = a.v_query.trim().to_lowercase();

    let list: Vec<VoiceChar> = a
        .chars
        .iter()
        .filter(|c| !c.novoice)
        .filter(|c| q.is_empty() || c.name.to_lowercase().contains(&q) || c.id.to_lowercase().contains(&q))
        .map(|c| {
            let av = avatar_of(&c.id);
            VoiceChar {
                id: c.id.clone().into(),
                name: c.name.clone().into(),
                initial: initial(&c.name),
                has_avatar: av.is_some(),
                avatar: av.unwrap_or_default(),
                voices: if c.voices.len() > 1 { c.voices.len() as i32 } else { 0 },
                on: c.id == a.data.v_char,
            }
        })
        .collect();
    ui.set_v_chars(ModelRc::from(Rc::new(VecModel::from(list))));

    match a.chars.iter().find(|c| c.id == a.data.v_char && !c.novoice) {
        Some(c) => {
            ui.set_v_char_picked(true);
            ui.set_v_char_name(c.name.clone().into());
            ui.set_v_char_initial(initial(&c.name));
            match avatar_of(&c.id) {
                Some(img) => {
                    ui.set_v_char_avatar(img);
                    ui.set_v_char_has_avatar(true);
                }
                None => ui.set_v_char_has_avatar(false),
            }
            let cur = voice_key(&a, c);
            let opts: Vec<VoiceOpt> = if c.voices.len() > 1 {
                c.voices
                    .iter()
                    .map(|(k, l)| VoiceOpt { key: k.clone().into(), label: l.clone().into(), on: *k == cur })
                    .collect()
            } else {
                vec![]
            };
            ui.set_v_voices(ModelRc::from(Rc::new(VecModel::from(opts))));
        }
        None => {
            ui.set_v_char_picked(false);
            ui.set_v_voices(ModelRc::from(Rc::new(VecModel::<VoiceOpt>::default())));
        }
    }

    ui.set_v_has_code(!a.data.vcode.is_empty());

    let res: Vec<VoiceRes> = a
        .data
        .v_results
        .iter()
        .map(|r| {
            let name = a.chars.iter().find(|c| c.id == r.char_id).map(|c| c.name.clone()).unwrap_or_default();
            let av = avatar_of(&r.char_id);
            VoiceRes {
                id: r.id,
                initial: initial(&name),
                name: name.into(),
                label: r.label.clone().into(),
                text: r.text.clone().into(),
                time: hhmm(r.t).into(),
                has_avatar: av.is_some(),
                avatar: av.unwrap_or_default(),
                playing: a.playing == r.file,
            }
        })
        .collect();
    ui.set_v_results(ModelRc::from(Rc::new(VecModel::from(res))));
}

/// putar / hentikan satu file suara (tekan lagi = stop)
fn toggle_file(ui: &MainWindow, app: &Shared, file: &str) {
    let was_playing = app.lock().unwrap().playing == file;
    audio::stop();
    app.lock().unwrap().playing.clear();
    if !was_playing && !file.is_empty() {
        let path = store::voice_dir().join(file);
        if !path.exists() {
            toast(ui, "File suara tidak ditemukan");
        } else {
            match audio::play(&path.to_string_lossy()) {
                Ok(()) => app.lock().unwrap().playing = file.to_string(),
                Err(e) => toast(ui, &e),
            }
        }
    }
    rebuild_voice(ui, app);
    fill_msgs(ui, app);
}

fn fill_msgs(ui: &MainWindow, app: &Shared) {
    let items: Vec<MsgItem> = {
        let a = app.lock().unwrap();
        a.data
            .hist
            .get(&a.cur)
            .map(|h| {
                h.iter()
                    .map(|m| MsgItem {
                        mine: m.r == "user",
                        text: m.x.clone().into(),
                        time: hhmm(m.t).into(),
                        sub: m.jp.clone().into(),
                        has_audio: !m.a.is_empty(),
                        playing: !m.a.is_empty() && a.playing == m.a,
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    ui.set_msgs(ModelRc::from(Rc::new(VecModel::from(items))));
}

fn rebuild_msgs(ui: &MainWindow, app: &Shared) {
    fill_msgs(ui, app);
    scroll_later(ui);
}

fn load_chars(w: &Weak<MainWindow>, app: &Shared) {
    let (server, token) = {
        let a = app.lock().unwrap();
        (a.data.server.clone(), a.data.token.clone())
    };
    on_ui(w, |u| u.set_loading(true));
    let (w, app) = (w.clone(), app.clone());
    std::thread::spawn(move || {
        match api::chars(&server, &token) {
            Ok(list) => {
                let urls: Vec<(String, String)> = list.iter().map(|c| (c.id.clone(), c.avatar.clone())).collect();
                app.lock().unwrap().chars = list;
                let a2 = app.clone();
                on_ui(&w, move |u| {
                    u.set_loading(false);
                    rebuild_chars(u, &a2);
                    rebuild_recents(u, &a2);
                    rebuild_voice(u, &a2);
                });
                // avatar diunduh 4 thread paralel
                let queue = Arc::new(Mutex::new(urls));
                for _ in 0..4 {
                    let (q, w, app, server) = (queue.clone(), w.clone(), app.clone(), server.clone());
                    std::thread::spawn(move || loop {
                        let next = q.lock().unwrap().pop();
                        let Some((id, url)) = next else { break };
                        if url.is_empty() {
                            continue;
                        }
                        if let Some((raw, wd, ht)) = api::avatar(&server, &url) {
                            let app = app.clone();
                            on_ui(&w, move |u| {
                                let buf = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&raw, wd, ht);
                                AV.with(|m| m.borrow_mut().insert(id, Image::from_rgba8(buf)));
                                rebuild_chars(u, &app);
                                rebuild_recents(u, &app);
                                rebuild_voice(u, &app);
                            });
                        }
                    });
                }
            }
            Err(e) => {
                on_ui(&w, move |u| {
                    u.set_loading(false);
                    toast(u, &e);
                });
            }
        }
    });
}

pub fn run() {
    let ui = MainWindow::new().unwrap();
    let data = store::load();
    let app: Shared = Arc::new(Mutex::new(App {
        data,
        chars: vec![],
        cur: String::new(),
        query: String::new(),
        v_query: String::new(),
        v_seq: 0,
        playing: String::new(),
    }));
    {
        // lanjutkan penomoran id dari hasil yang sudah tersimpan (mp3 disimpan permanen di folder voice)
        let mut a = app.lock().unwrap();
        a.v_seq = a.data.v_results.iter().map(|r| r.id).max().unwrap_or(0);
    }

    // kosongkan data contoh dari app.slint (cuma buat preview)
    ui.set_screen("login".into());
    ui.set_chars(ModelRc::from(Rc::new(VecModel::<CharItem>::default())));
    ui.set_recents(ModelRc::from(Rc::new(VecModel::<RecentItem>::default())));
    ui.set_msgs(ModelRc::from(Rc::new(VecModel::<MsgItem>::default())));
    ui.set_char_total(0);
    ui.set_chat_name("".into());
    ui.set_chat_initial("".into());
    ui.set_account_name("".into());

    rebuild_voice(&ui, &app);

    #[cfg(target_os = "android")]
    {
        ui.set_safe_top(30.0);
        ui.set_safe_bottom(18.0);
    }

    {
        let a = app.lock().unwrap();
        ui.global::<Theme>().set_mode(a.data.theme);
        ui.set_server(a.data.server.clone().into());
        ui.set_account_name(a.data.name.clone().into());
        ui.set_guest(a.data.guest);
        ui.set_vn_on(!a.data.v_note_off);
        ui.set_vn_lang(lang_of(&a.data).into());
        if !a.data.token.is_empty() || a.data.guest {
            ui.set_screen("home".into());
        }
    }
    if ui.get_screen() == "home" {
        load_chars(&ui.as_weak(), &app);
    }

    // ---- login / daftar ----
    {
        let (w, app) = (ui.as_weak(), app.clone());
        ui.on_login(move |user, pass, register| {
            let ui = w.unwrap();
            let (user, pass) = (user.trim().to_string(), pass.to_string());
            if user.is_empty() || pass.is_empty() {
                ui.set_login_error("Isi username dan password.".into());
                return;
            }
            ui.set_login_error("".into());
            ui.set_login_busy(true);
            let server = app.lock().unwrap().data.server.clone();
            let (w, app) = (w.clone(), app.clone());
            std::thread::spawn(move || {
                let res = api::auth(&server, register, &user, &pass);
                let w2 = w.clone();
                on_ui(&w, move |u| {
                    u.set_login_busy(false);
                    match res {
                        Ok(s) => {
                            {
                                let mut a = app.lock().unwrap();
                                a.data.token = s.token;
                                a.data.name = s.name.clone();
                                a.data.guest = false;
                                store::save(&a.data);
                            }
                            u.set_account_name(s.name.into());
                            u.set_guest(false);
                            u.set_screen("home".into());
                            load_chars(&w2, &app);
                        }
                        Err(e) => u.set_login_error(e.into()),
                    }
                });
            });
        });
    }
    {
        let (w, app) = (ui.as_weak(), app.clone());
        ui.on_guest_login(move || {
            let ui = w.unwrap();
            {
                let mut a = app.lock().unwrap();
                a.data.guest = true;
                store::save(&a.data);
            }
            ui.set_guest(true);
            ui.set_screen("home".into());
            load_chars(&w, &app);
        });
    }

    // ---- navigasi ----
    {
        let (w, app) = (ui.as_weak(), app.clone());
        ui.on_goto(move |to| {
            let ui = w.unwrap();
            if to == "recent" {
                rebuild_recents(&ui, &app);
            }
            if to == "voice" {
                rebuild_voice(&ui, &app);
            }
            ui.set_screen(to);
        });
    }
    {
        let (w, app) = (ui.as_weak(), app.clone());
        ui.on_refresh(move || load_chars(&w, &app));
    }
    {
        let (w, app) = (ui.as_weak(), app.clone());
        ui.on_search(move |q| {
            app.lock().unwrap().query = q.to_string();
            rebuild_chars(&w.unwrap(), &app);
        });
    }

    // ---- buka chat ----
    {
        let (w, app) = (ui.as_weak(), app.clone());
        ui.on_open_char(move |id| {
            let ui = w.unwrap();
            let id = id.to_string();
            {
                let mut a = app.lock().unwrap();
                let Some(c) = a.chars.iter().find(|c| c.id == id) else { return };
                let (name, greet) = (c.name.clone(), c.greeting.clone());
                ui.set_chat_can_voice(!c.novoice);
                ui.set_chat_name(name.clone().into());
                ui.set_chat_initial(initial(&name));
                match avatar_of(&id) {
                    Some(img) => {
                        ui.set_chat_avatar(img);
                        ui.set_chat_has_avatar(true);
                    }
                    None => ui.set_chat_has_avatar(false),
                }
                a.cur = id.clone();
                // sapaan karakter: pesan pembuka pertama (sama seperti web)
                if !greet.trim().is_empty() && a.data.hist.get(&id).map(|h| h.is_empty()).unwrap_or(true) {
                    a.data.hist.entry(id.clone()).or_default().push(store::Msg { r: "char".into(), x: greet, t: store::now(), ..Default::default() });
                    store::save(&a.data);
                }
            }
            ui.set_draft("".into());
            rebuild_msgs(&ui, &app);
            ui.set_screen("chat".into());
        });
    }

    // ---- kirim pesan ----
    {
        let (w, app) = (ui.as_weak(), app.clone());
        ui.on_send(move |text| {
            let ui = w.unwrap();
            let text = text.trim().to_string();
            if text.is_empty() {
                return;
            }
            let (server, token, cid, name, cur, hist, vparams) = {
                let mut a = app.lock().unwrap();
                let cur = a.cur.clone();
                let h = a.data.hist.entry(cur.clone()).or_default();
                let prior: Vec<(String, String)> =
                    h.iter().rev().take(24).rev().map(|m| (m.r.clone(), m.x.clone())).collect();
                h.push(store::Msg { r: "user".into(), x: text.clone(), t: store::now(), ..Default::default() });
                store::save(&a.data);
                let nm = if a.data.name.is_empty() { "Kamu".to_string() } else { a.data.name.clone() };
                // voice note: nyala + karakter punya suara + ada kode -> (bahasa, kode, key suara)
                let vp = a
                    .chars
                    .iter()
                    .find(|c| c.id == cur && !c.novoice)
                    .filter(|_| !a.data.v_note_off && !a.data.vcode.is_empty())
                    .map(|c| (lang_of(&a.data), a.data.vcode.clone(), voice_key(&a, c)));
                (a.data.server.clone(), a.data.token.clone(), a.data.cid.clone(), nm, cur, prior, vp)
            };
            ui.set_draft("".into());
            ui.set_busy(true);
            rebuild_msgs(&ui, &app);
            let (w, app) = (w.clone(), app.clone());
            std::thread::spawn(move || {
                let lang = vparams.as_ref().map(|v| v.0.as_str());
                let res = api::chat(&server, &token, &cid, &cur, &name, &text, hist, lang);
                // voice note: minta mp3 untuk teks <vn>, simpan permanen
                let mut file = String::new();
                let mut tts_err: Option<(u16, String)> = None;
                if let (Ok(r), Some((_, code, key))) = (&res, &vparams) {
                    if !r.vn.trim().is_empty() {
                        on_ui(&w, |u| u.set_rec(true));
                        match api::tts(&server, &token, code, &cur, &r.vn, key) {
                            Ok(bytes) => {
                                let f = format!("c{}.mp3", store::new_id());
                                if std::fs::write(store::voice_dir().join(&f), &bytes).is_ok() {
                                    file = f;
                                } else {
                                    tts_err = Some((0, "Gagal menyimpan suara".into()));
                                }
                            }
                            Err(e) => tts_err = Some((e.status, e.msg)),
                        }
                    }
                }
                on_ui(&w, move |u| {
                    u.set_busy(false);
                    u.set_rec(false);
                    match res {
                        Ok(reply) => {
                            let has_audio = !file.is_empty();
                            {
                                let mut a = app.lock().unwrap();
                                a.data.hist.entry(cur.clone()).or_default().push(store::Msg {
                                    r: "char".into(),
                                    x: reply.id,
                                    t: store::now(),
                                    jp: if has_audio { reply.jp } else { String::new() },
                                    vn: if has_audio { reply.vn } else { String::new() },
                                    a: file.clone(),
                                });
                                if matches!(tts_err, Some((403, _))) {
                                    a.data.vcode.clear(); // kode ditolak server; load() akan memakai kode bawaan lagi saat app dibuka
                                }
                                store::save(&a.data);
                            }
                            if let Some((st, msg)) = &tts_err {
                                toast(u, if *st == 403 { "Kode voice tidak valid" } else { msg.as_str() });
                                rebuild_voice(u, &app);
                            }
                            // kalau user sudah pindah chat, balasan tetap tersimpan di log karakter aslinya
                            let here = app.lock().unwrap().cur == cur;
                            if here {
                                rebuild_msgs(u, &app);
                                if has_audio {
                                    toggle_file(u, &app, &file); // langsung diputar
                                }
                            }
                            rebuild_recents(u, &app);
                        }
                        Err(e) => {
                            u.set_draft(text.into());
                            toast(u, &e);
                        }
                    }
                });
            });
        });
    }
    {
        let (w, app) = (ui.as_weak(), app.clone());
        ui.on_play_msg(move |idx| {
            let ui = w.unwrap();
            let file = {
                let a = app.lock().unwrap();
                a.data.hist.get(&a.cur).and_then(|h| h.get(idx as usize)).map(|m| m.a.clone()).unwrap_or_default()
            };
            toggle_file(&ui, &app, &file);
        });
    }
    {
        let (w, app) = (ui.as_weak(), app.clone());
        ui.on_set_vn_on(move |on| {
            let ui = w.unwrap();
            ui.set_vn_on(on);
            let mut a = app.lock().unwrap();
            a.data.v_note_off = !on;
            store::save(&a.data);
            drop(a);
            toast(&ui, if on { "Voice note nyala" } else { "Voice note mati" });
        });
    }
    {
        let (w, app) = (ui.as_weak(), app.clone());
        ui.on_set_vn_lang(move |l| {
            w.unwrap().set_vn_lang(l.clone());
            let mut a = app.lock().unwrap();
            a.data.v_lang = l.to_string();
            store::save(&a.data);
        });
    }

    // ---- pengaturan ----
    {
        let (w, app) = (ui.as_weak(), app.clone());
        ui.on_set_theme(move |m| {
            w.unwrap().global::<Theme>().set_mode(m);
            let mut a = app.lock().unwrap();
            a.data.theme = m;
            store::save(&a.data);
        });
    }
    {
        let (w, app) = (ui.as_weak(), app.clone());
        ui.on_save_server(move |s| {
            let s = s.trim().trim_end_matches('/').to_string();
            if !s.starts_with("http") {
                toast(&w.unwrap(), "Alamat harus diawali http:// atau https://");
                return;
            }
            {
                let mut a = app.lock().unwrap();
                a.data.server = s.clone();
                store::save(&a.data);
            }
            let ui = w.unwrap();
            ui.set_server(s.into());
            toast(&ui, "Alamat server disimpan");
            load_chars(&w, &app);
        });
    }
    {
        let (w, app) = (ui.as_weak(), app.clone());
        ui.on_logout(move || {
            let (server, token) = {
                let mut a = app.lock().unwrap();
                let t = (a.data.server.clone(), a.data.token.clone());
                a.data.token.clear();
                a.data.name.clear();
                a.data.guest = false;
                store::save(&a.data);
                t
            };
            if !token.is_empty() {
                std::thread::spawn(move || api::logout(&server, &token));
            }
            let ui = w.unwrap();
            ui.set_account_name("".into());
            ui.set_guest(false);
            ui.set_screen("login".into());
        });
    }

    // ---- Voice AI ----
    {
        let w = ui.as_weak();
        ui.on_v_text_edited(move |t| {
            let ui = w.unwrap();
            let n = t.chars().count();
            if n > VOICE_MAX {
                let cut: String = t.chars().take(VOICE_MAX).collect();
                ui.set_v_text(cut.into());
                ui.set_v_count(VOICE_MAX as i32);
            } else {
                ui.set_v_count(n as i32);
            }
        });
    }
    {
        let w = ui.as_weak();
        ui.on_v_tag(move |tag| {
            let ui = w.unwrap();
            let cur = ui.get_v_text().to_string();
            let ins = format!("[{}] ", tag);
            let n = cur.chars().count() + ins.chars().count();
            if n > VOICE_MAX {
                toast(&ui, "Teks sudah mentok 800 karakter");
                return;
            }
            ui.set_v_text(format!("{cur}{ins}").into());
            ui.set_v_count(n as i32);
        });
    }
    {
        let (w, app) = (ui.as_weak(), app.clone());
        ui.on_v_search(move |q| {
            app.lock().unwrap().v_query = q.to_string();
            rebuild_voice(&w.unwrap(), &app);
        });
    }
    {
        let (w, app) = (ui.as_weak(), app.clone());
        ui.on_v_pick(move |id| {
            let ui = w.unwrap();
            {
                let mut a = app.lock().unwrap();
                a.data.v_char = id.to_string();
                a.v_query.clear();
                store::save(&a.data);
            }
            ui.set_v_pick_open(false);
            rebuild_voice(&ui, &app);
        });
    }
    {
        let (w, app) = (ui.as_weak(), app.clone());
        ui.on_v_voice(move |key| {
            {
                let mut a = app.lock().unwrap();
                let cid = a.data.v_char.clone();
                a.data.v_voice.insert(cid, key.to_string());
                store::save(&a.data);
            }
            rebuild_voice(&w.unwrap(), &app);
        });
    }
    {
        let (w, app) = (ui.as_weak(), app.clone());
        ui.on_v_unlock(move |code| {
            let ui = w.unwrap();
            let code: String = code.chars().filter(|c| (' '..='~').contains(c)).collect::<String>().trim().to_string();
            if code.is_empty() || ui.get_v_unlock_busy() {
                return;
            }
            ui.set_v_code_error("".into());
            ui.set_v_unlock_busy(true);
            let server = app.lock().unwrap().data.server.clone();
            let (w, app) = (w.clone(), app.clone());
            std::thread::spawn(move || {
                let res = api::unlock(&server, &code);
                on_ui(&w, move |u| {
                    u.set_v_unlock_busy(false);
                    match res {
                        Ok(()) => {
                            {
                                let mut a = app.lock().unwrap();
                                a.data.vcode = code;
                                store::save(&a.data);
                            }
                            rebuild_voice(u, &app);
                            toast(u, "Kode voice aktif");
                        }
                        Err(e) => {
                            let msg = if e == "Kode salah" {
                                "Kode salah. Tanya owner untuk petunjuknya.".to_string()
                            } else {
                                e
                            };
                            u.set_v_code_error(msg.into());
                        }
                    }
                });
            });
        });
    }
    {
        let (w, app) = (ui.as_weak(), app.clone());
        ui.on_v_generate(move || {
            let ui = w.unwrap();
            if ui.get_v_busy() {
                return;
            }
            let text: String = ui.get_v_text().trim().chars().take(VOICE_MAX).collect();
            if text.is_empty() {
                return;
            }
            let (server, token, code, ch, key) = {
                let a = app.lock().unwrap();
                let Some(c) = a.chars.iter().find(|c| c.id == a.data.v_char && !c.novoice) else {
                    toast(&ui, "Pilih karakter dulu");
                    return;
                };
                if a.data.vcode.is_empty() {
                    toast(&ui, "Masukkan kode voice dulu");
                    return;
                }
                let key = voice_key(&a, c);
                let label = c.voices.iter().find(|v| v.0 == key).map(|v| v.1.clone()).unwrap_or_default();
                (a.data.server.clone(), a.data.token.clone(), a.data.vcode.clone(), (c.id.clone(), label), key)
            };
            ui.set_v_busy(true);
            let (w, app) = (w.clone(), app.clone());
            std::thread::spawn(move || {
                let res = api::tts(&server, &token, &code, &ch.0, &text, &key).and_then(|bytes| {
                    // simpan permanen di folder voice
                    let f = format!("v{}.mp3", store::new_id());
                    std::fs::write(store::voice_dir().join(&f), &bytes)
                        .map(|_| f)
                        .map_err(|_| api::TtsErr { status: 0, msg: "Gagal menyimpan suara".into() })
                });
                on_ui(&w, move |u| {
                    u.set_v_busy(false);
                    match res {
                        Ok(file) => {
                            {
                                let mut a = app.lock().unwrap();
                                a.v_seq += 1;
                                let id = a.v_seq;
                                a.data.v_results.insert(
                                    0,
                                    store::VNote { id, char_id: ch.0, label: ch.1, text, t: store::now(), file: file.clone() },
                                );
                                store::save(&a.data);
                            }
                            toggle_file(u, &app, &file); // langsung diputar (sama seperti di web)
                        }
                        Err(e) if e.status == 403 => {
                            // kode ditolak server -> hapus kode (app berikutnya memakai kode bawaan lagi)
                            {
                                let mut a = app.lock().unwrap();
                                a.data.vcode.clear();
                                store::save(&a.data);
                            }
                            rebuild_voice(u, &app);
                            toast(u, "Kode voice tidak valid");
                        }
                        Err(e) => toast(u, &e.msg),
                    }
                });
            });
        });
    }
    {
        let (w, app) = (ui.as_weak(), app.clone());
        ui.on_v_play(move |id| {
            let file = app
                .lock()
                .unwrap()
                .data
                .v_results
                .iter()
                .find(|r| r.id == id)
                .map(|r| r.file.clone())
                .unwrap_or_default();
            toggle_file(&w.unwrap(), &app, &file);
        });
    }
    {
        let (w, app) = (ui.as_weak(), app.clone());
        ui.on_v_delete(move |id| {
            let ui = w.unwrap();
            let file = {
                let mut a = app.lock().unwrap();
                let Some(pos) = a.data.v_results.iter().position(|r| r.id == id) else { return };
                let r = a.data.v_results.remove(pos);
                store::save(&a.data);
                r.file
            };
            if app.lock().unwrap().playing == file {
                audio::stop();
                app.lock().unwrap().playing.clear();
            }
            let _ = std::fs::remove_file(store::voice_dir().join(&file));
            rebuild_voice(&ui, &app);
        });
    }
    // reset tombol putar kalau audio sudah selesai
    let play_timer = slint::Timer::default();
    {
        let (w, app) = (ui.as_weak(), app.clone());
        play_timer.start(slint::TimerMode::Repeated, Duration::from_millis(600), move || {
            let playing = !app.lock().unwrap().playing.is_empty();
            if playing && !audio::is_playing() {
                app.lock().unwrap().playing.clear();
                if let Some(u) = w.upgrade() {
                    rebuild_voice(&u, &app);
                    fill_msgs(&u, &app);
                }
            }
        });
    }

    ui.run().unwrap();
    drop(play_timer);
}

#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(app: slint::android::AndroidApp) {
    if let Some(p) = app.internal_data_path() {
        store::set_dir(p);
    }
    audio::set_vm(app.vm_as_ptr() as usize);
    slint::android::init(app).unwrap();
    run();
}
