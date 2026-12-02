slint::include_modules!();

mod api;
mod audio;
mod config;
mod insets;
mod store;
mod wave;

use slint::{ComponentHandle, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel, Weak};
use std::{
    cell::RefCell,
    collections::HashMap,
    rc::Rc,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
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
    waves: HashMap<String, (f32, Vec<f32>)>, // file mp3 -> (durasi detik, energi 120 nilai) untuk waveform
    open_sub: String,                        // file voice note yang subtitle-nya sedang terbuka
    sub_t0: Option<Instant>,                 // awal kata subtitle muncul bertahap (None = tampil penuh)
    av_key: HashMap<String, String>,         // id karakter -> alamat avatar yang sudah tampil
}
type Shared = Arc<Mutex<App>>;

thread_local! {
    // gambar avatar (Image tidak Send, jadi hanya hidup di thread UI)
    static AV: RefCell<HashMap<String, Image>> = RefCell::new(HashMap::new());
    // daftar pesan chat: satu model yang dipakai terus, baris di-update di tempat (bukan dibuat ulang)
    // supaya animasi voice note (subtitle membuka, cincin play) tidak ke-reset tiap ada perubahan
    static MSGS: Rc<VecModel<MsgItem>> = Rc::new(VecModel::default());
    // model batang waveform per file (dipakai ulang supaya baris dianggap tidak berubah)
    static WM: RefCell<HashMap<String, ModelRc<f32>>> = RefCell::new(HashMap::new());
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
    let mut started = false;
    if !was_playing && !file.is_empty() {
        let path = store::voice_dir().join(file);
        if !path.exists() {
            toast(ui, "File suara tidak ditemukan");
        } else {
            match audio::play(&path.to_string_lossy()) {
                Ok(()) => {
                    app.lock().unwrap().playing = file.to_string();
                    started = true;
                }
                Err(e) => toast(ui, &e),
            }
        }
    }
    let mut last = false;
    if started {
        // subtitle membuka; kalau tadinya tertutup, katanya muncul lagi dari awal (seperti web)
        let mut a = app.lock().unwrap();
        let h = a.data.hist.get(&a.cur);
        let in_chat = h.map(|h| h.iter().any(|m| m.a == file)).unwrap_or(false);
        last = h.and_then(|h| h.last()).map(|m| m.a == file).unwrap_or(false);
        if in_chat {
            a.sub_t0 = if a.open_sub != file { Some(Instant::now()) } else { None };
            a.open_sub = file.to_string();
        }
    } else {
        reset_play(ui);
    }
    rebuild_voice(ui, app);
    fill_msgs(ui, app);
    if started {
        tick_play(ui, app);
        if last {
            // tunggu subtitle selesai membuka, lalu gulir supaya terlihat penuh
            let w = ui.as_weak();
            slint::Timer::single_shot(Duration::from_millis(380), move || {
                if let Some(u) = w.upgrade() {
                    u.invoke_scroll_bottom();
                }
            });
        }
    }
}

/// tanda * (narasi roleplay) dibuang dari subtitle, sama seperti di web
fn clean(s: &str) -> String {
    s.replace('*', "")
}

/// teks subtitle voice note: Indonesia + Jepang (mode "keduanya" di web)
fn sub_of(m: &store::Msg) -> String {
    [m.x.as_str(), m.jp.as_str()]
        .iter()
        .map(|s| clean(s).trim().to_string())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// `n` kata pertama dari teks (spasi dan baris baru asli tetap dipertahankan)
fn reveal(text: &str, n: usize) -> String {
    let (mut count, mut in_word, mut end) = (0usize, false, text.len());
    for (i, c) in text.char_indices() {
        if c.is_whitespace() {
            in_word = false;
        } else if !in_word {
            count += 1;
            if count > n {
                end = i;
                break;
            }
            in_word = true;
        }
    }
    text[..end].trim_end().to_string()
}

/// durasi + energi suara dari file mp3 (dibaca sekali, lalu disimpan)
fn wave_info(a: &mut App, file: &str) -> (f32, Vec<f32>) {
    if let Some(v) = a.waves.get(file) {
        return v.clone();
    }
    let v = match std::fs::read(store::voice_dir().join(file)).ok().and_then(|b| wave::analyze(&b)) {
        Some(i) => (i.dur, i.bins),
        None => (0.0, Vec::new()),
    };
    a.waves.insert(file.to_string(), v.clone());
    v
}

fn sync_msgs(items: Vec<MsgItem>) {
    let model = MSGS.with(|m| m.clone());
    let want = items.len();
    for (i, it) in items.into_iter().enumerate() {
        if i < model.row_count() {
            model.set_row_data(i, it);
        } else {
            model.push(it);
        }
    }
    while model.row_count() > want {
        model.remove(model.row_count() - 1);
    }
}

fn fill_msgs(_ui: &MainWindow, app: &Shared) {
    let items: Vec<MsgItem> = {
        let mut guard = app.lock().unwrap();
        let a = &mut *guard;
        let msgs: Vec<store::Msg> = a.data.hist.get(&a.cur).cloned().unwrap_or_default();
        msgs.iter()
            .map(|m| {
                let has_audio = !m.a.is_empty();
                let mut wave_m: ModelRc<f32> = ModelRc::default();
                let mut dur_text = String::new();
                let mut sub = String::new();
                if has_audio {
                    let (mut dur, bins) = wave_info(a, &m.a);
                    sub = sub_of(m);
                    if dur <= 0.0 {
                        dur = wave::est_dur(&sub);
                    }
                    dur_text = wave::clock(dur);
                    wave_m = WM.with(|c| {
                        c.borrow_mut()
                            .entry(m.a.clone())
                            .or_insert_with(|| {
                                let bars = wave::bars(&bins, wave::bar_count(dur), m.x.chars().count());
                                ModelRc::from(Rc::new(VecModel::from(bars)))
                            })
                            .clone()
                    });
                }
                MsgItem {
                    mine: m.r == "user",
                    text: m.x.clone().into(),
                    time: hhmm(m.t).into(),
                    sub: sub.into(),
                    has_audio,
                    playing: has_audio && a.playing == m.a,
                    wave: wave_m,
                    dur_text: dur_text.into(),
                    sub_open: has_audio && !a.open_sub.is_empty() && a.open_sub == m.a,
                }
            })
            .collect()
    };
    sync_msgs(items);
}

fn reset_play(ui: &MainWindow) {
    ui.set_play_idx(-1);
    ui.set_play_progress(0.0);
    ui.set_play_clock("0:00".into());
    ui.set_play_sub("".into());
}

/// dipanggil ~20x/detik: geser waveform, hitung durasi berjalan, munculkan kata subtitle satu-satu
fn tick_play(ui: &MainWindow, app: &Shared) {
    let file = app.lock().unwrap().playing.clone();
    if file.is_empty() {
        return;
    }
    if !audio::is_playing() {
        // selesai diputar: tombol & waveform kembali ke awal (subtitle tetap terbuka, meredup)
        app.lock().unwrap().playing.clear();
        reset_play(ui);
        rebuild_voice(ui, app);
        fill_msgs(ui, app);
        return;
    }
    let pos = audio::position_ms().max(0) as f32 / 1000.0;
    let (idx, known_dur, sub, t0) = {
        let a = app.lock().unwrap();
        let hist = a.data.hist.get(&a.cur);
        let idx = hist.and_then(|h| h.iter().position(|m| m.a == file));
        let sub = hist.and_then(|h| h.iter().find(|m| m.a == file)).map(sub_of).unwrap_or_default();
        let d = a.waves.get(&file).map(|w| w.0).unwrap_or(0.0);
        (idx, d, sub, a.sub_t0)
    };
    let mut dur = known_dur;
    if dur <= 0.0 {
        dur = audio::duration_ms() as f32 / 1000.0;
    }
    if dur <= 0.0 {
        dur = wave::est_dur(&sub);
    }
    ui.set_play_idx(idx.map(|i| i as i32).unwrap_or(-1));
    ui.set_play_progress((pos / dur).clamp(0.0, 1.0));
    ui.set_play_clock(wave::clock(pos).into());
    let live = match t0 {
        Some(t) => reveal(&sub, (t.elapsed().as_millis() / 45) as usize + 1),
        None => sub,
    };
    ui.set_play_sub(live.into());
}

fn rebuild_msgs(ui: &MainWindow, app: &Shared) {
    fill_msgs(ui, app);
    scroll_later(ui);
}

/// avatar: dari cache disk dulu (langsung tampil, tanpa internet); baru diunduh kalau belum ada / alamatnya berubah.
/// Hasil unduhan disimpan permanen di disk.
fn load_avatars(w: &Weak<MainWindow>, app: &Shared, server: &str, urls: Vec<(String, String)>) {
    let queue = Arc::new(Mutex::new(urls));
    for _ in 0..4 {
        let (q, w, app, server) = (queue.clone(), w.clone(), app.clone(), server.to_string());
        std::thread::spawn(move || loop {
            let next = q.lock().unwrap().pop();
            let Some((id, url)) = next else { break };
            let Some(full) = api::avatar_url(&server, &url) else { continue };
            if app.lock().unwrap().av_key.get(&id) == Some(&full) {
                continue; // sudah tampil dari pemuatan sebelumnya
            }
            let bytes = match store::avatar_cached(&id, &full) {
                Some(b) => b,
                None => match api::avatar_download(&full) {
                    Some(b) => {
                        store::avatar_save(&id, &full, &b);
                        b
                    }
                    None => continue,
                },
            };
            if let Some((raw, wd, ht)) = api::avatar_decode(&bytes) {
                let app = app.clone();
                on_ui(&w, move |u| {
                    let buf = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&raw, wd, ht);
                    AV.with(|m| m.borrow_mut().insert(id.clone(), Image::from_rgba8(buf)));
                    app.lock().unwrap().av_key.insert(id, full);
                    rebuild_chars(u, &app);
                    rebuild_recents(u, &app);
                    rebuild_voice(u, &app);
                });
            }
        });
    }
}

/// Gabungkan data akun web ke riwayat chat di app. Pesan yang sudah ada tidak ditimpa; obrolan yang
/// dihapus di web (`wipes`) ikut terhapus di sini. Mengembalikan jumlah pesan baru.
fn merge_account(a: &mut App, data: &serde_json::Value) -> usize {
    if data["app"].as_str() != Some("neyhra-chat") {
        return 0;
    }
    let mut added = 0usize;
    let Some(chars) = data["chars"].as_array() else { return 0 };
    for c in chars {
        let Some(id) = c["id"].as_str() else { continue };
        let Some(log) = c["log"].as_array() else { continue };
        let wipe_ms = data["wipes"][id].as_f64().unwrap_or(0.0);
        let h = a.data.hist.entry(id.to_string()).or_default();
        let mut changed = false;
        if wipe_ms > 0.0 {
            let before = h.len();
            h.retain(|m| (m.t as f64) * 1000.0 > wipe_ms);
            changed |= h.len() != before;
        }
        let mut seen: std::collections::HashSet<(u64, bool)> = h.iter().map(|m| (m.t, m.r == "user")).collect();
        let only_greeting = h.len() == 1 && h[0].r == "char" && h[0].a.is_empty();
        let mut fresh: Vec<store::Msg> = Vec::new();
        for e in log {
            let (Some(t_ms), Some(r)) = (e["t"].as_f64(), e["r"].as_str()) else { continue };
            if t_ms <= wipe_ms {
                continue;
            }
            let x = e["x"].as_str().unwrap_or("").trim();
            if x.is_empty() {
                continue;
            }
            let mine = r == "me";
            if !mine && r != "them" && r != "vn" {
                continue; // "scene" dll. belum didukung di app
            }
            let t = (t_ms / 1000.0) as u64;
            if !seen.insert((t, mine)) {
                continue;
            }
            fresh.push(store::Msg {
                r: if mine { "user".into() } else { "char".into() },
                x: x.to_string(),
                t,
                jp: if r == "vn" { e["jp"].as_str().unwrap_or("").to_string() } else { String::new() },
                vn: String::new(),
                a: String::new(), // audio voice note tidak ikut tersimpan di akun
            });
        }
        if !fresh.is_empty() {
            if only_greeting {
                h.clear(); // sapaan otomatis app diganti riwayat asli dari akun
            }
            added += fresh.len();
            h.extend(fresh);
            changed = true;
        }
        if changed {
            h.sort_by_key(|m| m.t);
        }
    }
    added
}

fn load_chars(w: &Weak<MainWindow>, app: &Shared) {
    let (server, token) = {
        let a = app.lock().unwrap();
        (a.data.server.clone(), a.data.token.clone())
    };
    on_ui(w, |u| u.set_loading(true));
    let (w, app) = (w.clone(), app.clone());
    std::thread::spawn(move || {
        // 1) daftar karakter + avatar dari disk: langsung tampil tanpa nunggu internet
        if app.lock().unwrap().chars.is_empty() {
            if let Some(list) = store::chars_cache()
                .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
                .map(|j| api::parse_chars(&j))
                .filter(|l| !l.is_empty())
            {
                let urls: Vec<(String, String)> = list.iter().map(|c| (c.id.clone(), c.avatar.clone())).collect();
                app.lock().unwrap().chars = list;
                let a2 = app.clone();
                on_ui(&w, move |u| {
                    u.set_loading(false);
                    rebuild_chars(u, &a2);
                    rebuild_recents(u, &a2);
                    rebuild_voice(u, &a2);
                });
                load_avatars(&w, &app, &server, urls);
            }
        }
        // 2) segarkan dari server
        match api::chars_json(&server, &token) {
            Ok(j) => {
                let list = api::parse_chars(&j);
                if !list.is_empty() {
                    store::chars_cache_save(&j.to_string());
                }
                let urls: Vec<(String, String)> = list.iter().map(|c| (c.id.clone(), c.avatar.clone())).collect();
                app.lock().unwrap().chars = list;
                let a2 = app.clone();
                on_ui(&w, move |u| {
                    u.set_loading(false);
                    rebuild_chars(u, &a2);
                    rebuild_recents(u, &a2);
                    rebuild_voice(u, &a2);
                });
                load_avatars(&w, &app, &server, urls);
            }
            Err(e) => {
                let has = !app.lock().unwrap().chars.is_empty();
                on_ui(&w, move |u| {
                    u.set_loading(false);
                    if !has {
                        toast(u, &e);
                    }
                });
            }
        }
        // 3) data akun web (riwayat obrolan) ikut diambil
        if !token.is_empty() {
            sync_account(&w, &app, false);
        }
    });
}

/// Ambil riwayat obrolan dari akun web lalu gabungkan. Dipanggil dari thread latar.
/// manual = true -> tampilkan hasilnya (toast), termasuk kalau gagal.
fn sync_account(w: &Weak<MainWindow>, app: &Shared, manual: bool) {
    let (server, token) = {
        let a = app.lock().unwrap();
        (a.data.server.clone(), a.data.token.clone())
    };
    if token.is_empty() {
        if manual {
            on_ui(w, |u| toast(u, "Masuk dulu untuk ambil data akun"));
        }
        return;
    }
    let res = api::pull(&server, &token);
    let app = app.clone();
    on_ui(w, move |u| match res {
        Ok(Some(data)) => {
            let n = {
                let mut a = app.lock().unwrap();
                let n = merge_account(&mut a, &data);
                if n > 0 {
                    store::save(&a.data);
                }
                n
            };
            if n > 0 {
                rebuild_recents(u, &app);
                if u.get_screen() == "chat" {
                    rebuild_msgs(u, &app);
                }
            }
            if manual {
                toast(u, &if n > 0 { format!("{n} pesan dari akun diambil") } else { "Sudah yang terbaru".to_string() });
            }
        }
        Ok(None) => {
            if manual {
                toast(u, "Akun ini belum punya data di web");
            }
        }
        Err(e) => {
            if manual {
                toast(u, &e);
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
        waves: HashMap::new(),
        open_sub: String::new(),
        sub_t0: None,
        av_key: HashMap::new(),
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
    ui.set_msgs(ModelRc::from(MSGS.with(|m| m.clone())));
    ui.set_char_total(0);
    ui.set_chat_name("".into());
    ui.set_chat_initial("".into());
    ui.set_account_name("".into());

    rebuild_voice(&ui, &app);

    #[cfg(target_os = "android")]
    {
        // nilai awal sebelum ukuran asli terbaca
        ui.set_safe_top(30.0);
        ui.set_safe_bottom(24.0);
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
        // tombol back: chat -> obrolan terakhir -> beranda; di beranda tekan 2x (dalam 2 detik) untuk keluar
        let w = ui.as_weak();
        let last_back: Rc<RefCell<Option<Instant>>> = Rc::new(RefCell::new(None));
        ui.on_back(move || {
            let ui = w.unwrap();
            let scr = ui.get_screen();
            match scr.as_str() {
                "chat" => ui.invoke_goto("recent".into()),
                "recent" | "voice" | "settings" => ui.invoke_goto("home".into()),
                _ => {
                    let now = Instant::now();
                    let again = last_back.borrow().map(|t| now.duration_since(t) < Duration::from_secs(2)).unwrap_or(false);
                    if again {
                        let _ = slint::quit_event_loop();
                    } else {
                        *last_back.borrow_mut() = Some(now);
                        toast(&ui, "Tekan sekali lagi untuk keluar");
                    }
                }
            }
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
    // tap waveform: lompat ke posisi itu (kalau lagi diputar), atau mulai putar
    {
        let (w, app) = (ui.as_weak(), app.clone());
        ui.on_wave_tap(move |idx, frac| {
            let ui = w.unwrap();
            let (file, now_playing, known) = {
                let a = app.lock().unwrap();
                let f = a.data.hist.get(&a.cur).and_then(|h| h.get(idx as usize)).map(|m| m.a.clone()).unwrap_or_default();
                let np = !f.is_empty() && a.playing == f;
                let d = a.waves.get(&f).map(|w| w.0).unwrap_or(0.0);
                (f, np, d)
            };
            if file.is_empty() {
                return;
            }
            if now_playing {
                let dur = if known > 0.0 { known } else { audio::duration_ms() as f32 / 1000.0 };
                if dur > 0.0 {
                    audio::seek_ms((frac.clamp(0.0, 1.0) * dur * 1000.0) as i32);
                    tick_play(&ui, &app);
                }
            } else {
                toggle_file(&ui, &app, &file);
            }
        });
    }
    // Pengaturan > Ambil data akun
    {
        let (w, app) = (ui.as_weak(), app.clone());
        ui.on_sync_account(move || {
            let (w, app) = (w.clone(), app.clone());
            std::thread::spawn(move || sync_account(&w, &app, true));
        });
    }
    // tap subtitle: tutup manual
    {
        let (w, app) = (ui.as_weak(), app.clone());
        ui.on_close_sub(move |_idx| {
            let ui = w.unwrap();
            {
                let mut a = app.lock().unwrap();
                a.open_sub.clear();
                a.sub_t0 = None;
            }
            fill_msgs(&ui, &app);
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
    // animasi voice note: progres waveform, durasi berjalan, kata subtitle; sekaligus reset tombol kalau audio selesai
    let play_timer = slint::Timer::default();
    {
        let (w, app) = (ui.as_weak(), app.clone());
        play_timer.start(slint::TimerMode::Repeated, Duration::from_millis(50), move || {
            if let Some(u) = w.upgrade() {
                tick_play(&u, &app);
            }
        });
    }

    // tinggi status bar & tombol navigasi Android dibaca dari sistem (bukan angka tetap), diperbarui berkala
    let inset_timer = slint::Timer::default();
    #[cfg(target_os = "android")]
    {
        let w = ui.as_weak();
        inset_timer.start(slint::TimerMode::Repeated, Duration::from_millis(700), move || {
            if let (Some(u), Some((top, bottom))) = (w.upgrade(), insets::px()) {
                let sf = u.window().scale_factor().max(0.5);
                u.set_safe_top(top as f32 / sf);
                u.set_safe_bottom(bottom as f32 / sf);
            }
        });
    }

    ui.run().unwrap();
    drop(inset_timer);
    drop(play_timer);
}

#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(app: slint::android::AndroidApp) {
    if let Some(p) = app.internal_data_path() {
        store::set_dir(p);
    }
    audio::set_vm(app.vm_as_ptr() as usize);
    insets::init(app.vm_as_ptr() as usize, app.activity_as_ptr() as usize);
    slint::android::init(app).unwrap();
    run();
}
