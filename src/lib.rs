slint::include_modules!();

mod api;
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

fn rebuild_msgs(ui: &MainWindow, app: &Shared) {
    let items: Vec<MsgItem> = {
        let a = app.lock().unwrap();
        a.data
            .hist
            .get(&a.cur)
            .map(|h| {
                h.iter()
                    .map(|m| MsgItem { mine: m.r == "user", text: m.x.clone().into(), time: hhmm(m.t).into() })
                    .collect()
            })
            .unwrap_or_default()
    };
    ui.set_msgs(ModelRc::from(Rc::new(VecModel::from(items))));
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
    let app: Shared = Arc::new(Mutex::new(App { data, chars: vec![], cur: String::new(), query: String::new() }));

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
                    a.data.hist.entry(id.clone()).or_default().push(store::Msg { r: "char".into(), x: greet, t: store::now() });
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
            let (server, token, cid, name, cur, hist) = {
                let mut a = app.lock().unwrap();
                let cur = a.cur.clone();
                let h = a.data.hist.entry(cur.clone()).or_default();
                let prior: Vec<(String, String)> =
                    h.iter().rev().take(24).rev().map(|m| (m.r.clone(), m.x.clone())).collect();
                h.push(store::Msg { r: "user".into(), x: text.clone(), t: store::now() });
                store::save(&a.data);
                let nm = if a.data.name.is_empty() { "Kamu".to_string() } else { a.data.name.clone() };
                (a.data.server.clone(), a.data.token.clone(), a.data.cid.clone(), nm, cur, prior)
            };
            ui.set_draft("".into());
            ui.set_busy(true);
            rebuild_msgs(&ui, &app);
            let (w, app) = (w.clone(), app.clone());
            std::thread::spawn(move || {
                let res = api::chat(&server, &token, &cid, &cur, &name, &text, hist);
                on_ui(&w, move |u| {
                    u.set_busy(false);
                    match res {
                        Ok(reply) => {
                            {
                                let mut a = app.lock().unwrap();
                                a.data.hist.entry(cur.clone()).or_default().push(store::Msg { r: "char".into(), x: reply, t: store::now() });
                                store::save(&a.data);
                            }
                            // kalau user sudah pindah chat, balasan tetap tersimpan di log karakter aslinya
                            if app.lock().unwrap().cur == cur {
                                rebuild_msgs(u, &app);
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

    ui.run().unwrap();
}

#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(app: slint::android::AndroidApp) {
    if let Some(p) = app.internal_data_path() {
        store::set_dir(p);
    }
    slint::android::init(app).unwrap();
    run();
}
