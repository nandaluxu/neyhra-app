//! Pemutar mp3 sederhana.
//! Android: android.media.MediaPlayer lewat JNI (tanpa library C++ tambahan).
//! Desktop (cargo run): buka lewat pemutar bawaan sistem, cukup buat uji coba.

#[cfg(target_os = "android")]
mod imp {
    use jni::{
        objects::{GlobalRef, JValue},
        JNIEnv, JavaVM,
    };
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Mutex,
    };

    static VM: AtomicUsize = AtomicUsize::new(0);
    static PLAYER: Mutex<Option<GlobalRef>> = Mutex::new(None);

    pub fn set_vm(ptr: usize) {
        VM.store(ptr, Ordering::SeqCst);
    }

    fn with_env<R>(f: impl FnOnce(&mut JNIEnv) -> jni::errors::Result<R>) -> Result<R, String> {
        let ptr = VM.load(Ordering::SeqCst);
        if ptr == 0 {
            return Err("Pemutar audio belum siap".into());
        }
        let vm = unsafe { JavaVM::from_raw(ptr as *mut jni::sys::JavaVM) }.map_err(|e| e.to_string())?;
        let mut env = vm.attach_current_thread().map_err(|e| e.to_string())?;
        let r = f(&mut *env);
        if r.is_err() {
            let _ = env.exception_clear();
        }
        r.map_err(|e| e.to_string())
    }

    pub fn play(path: &str) -> Result<(), String> {
        stop();
        let g = with_env(|env| {
            let mp = env.new_object("android/media/MediaPlayer", "()V", &[])?;
            let p = env.new_string(path)?;
            env.call_method(&mp, "setDataSource", "(Ljava/lang/String;)V", &[JValue::Object(&p)])?;
            env.call_method(&mp, "prepare", "()V", &[])?;
            env.call_method(&mp, "start", "()V", &[])?;
            env.new_global_ref(&mp)
        })
        .map_err(|_| "Gagal memutar suara".to_string())?;
        *PLAYER.lock().unwrap() = Some(g);
        Ok(())
    }

    pub fn stop() {
        let g = PLAYER.lock().unwrap().take();
        if let Some(g) = g {
            let _ = with_env(|env| {
                if env.call_method(&g, "stop", "()V", &[]).is_err() {
                    let _ = env.exception_clear(); // stop() di player yang sudah selesai boleh gagal
                }
                env.call_method(&g, "release", "()V", &[])?;
                Ok(())
            });
        }
    }

    pub fn is_playing() -> bool {
        let g = PLAYER.lock().unwrap().clone();
        match g {
            Some(g) => with_env(|env| env.call_method(&g, "isPlaying", "()Z", &[])?.z()).unwrap_or(false),
            None => false,
        }
    }
}

#[cfg(not(target_os = "android"))]
mod imp {
    use std::{
        process::{Child, Command},
        sync::Mutex,
    };

    static CHILD: Mutex<Option<Child>> = Mutex::new(None);

    pub fn play(path: &str) -> Result<(), String> {
        stop();
        let mut cmd = if cfg!(target_os = "macos") {
            let mut c = Command::new("afplay");
            c.arg(path);
            c
        } else if cfg!(target_os = "windows") {
            let mut c = Command::new("cmd");
            c.args(["/C", "start", "", path]);
            c
        } else {
            let mut c = Command::new("xdg-open");
            c.arg(path);
            c
        };
        let child = cmd.spawn().map_err(|_| "Tidak bisa membuka pemutar audio".to_string())?;
        *CHILD.lock().unwrap() = Some(child);
        Ok(())
    }

    pub fn stop() {
        if let Some(mut c) = CHILD.lock().unwrap().take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }

    pub fn is_playing() -> bool {
        match CHILD.lock().unwrap().as_mut() {
            Some(c) => matches!(c.try_wait(), Ok(None)),
            None => false,
        }
    }
}

pub use imp::{is_playing, play, stop};

#[cfg(target_os = "android")]
pub use imp::set_vm;
