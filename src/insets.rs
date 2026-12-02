//! Tinggi status bar / tombol navigasi Android, dibaca dari WindowInsets milik Activity.
//! Dipakai supaya navbar bawah app tidak tertutup tombol navigasi (atau gesture bar) sistem.

#[cfg(target_os = "android")]
mod imp {
    use jni::{
        objects::{GlobalRef, JObject},
        JavaVM,
    };
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Mutex,
    };

    static VM: AtomicUsize = AtomicUsize::new(0);
    static ACT: Mutex<Option<GlobalRef>> = Mutex::new(None);

    /// dipanggil sekali dari android_main (thread yang sudah terhubung ke JVM)
    pub fn init(vm: usize, activity: usize) {
        VM.store(vm, Ordering::SeqCst);
        if vm == 0 || activity == 0 {
            return;
        }
        let Ok(jvm) = (unsafe { JavaVM::from_raw(vm as *mut jni::sys::JavaVM) }) else { return };
        let Ok(mut env) = jvm.attach_current_thread() else { return };
        let obj = unsafe { JObject::from_raw(activity as jni::sys::jobject) };
        if let Ok(g) = env.new_global_ref(&obj) {
            *ACT.lock().unwrap() = Some(g);
        }
    }

    /// (atas, bawah) dalam piksel fisik; None kalau belum bisa dibaca
    pub fn px() -> Option<(i32, i32)> {
        let act = ACT.lock().unwrap().clone()?;
        let vm = VM.load(Ordering::SeqCst);
        let jvm = unsafe { JavaVM::from_raw(vm as *mut jni::sys::JavaVM) }.ok()?;
        let mut env = jvm.attach_current_thread().ok()?;
        // local frame: dipanggil berulang dari event loop, jangan menumpuk referensi JNI
        let r = env.with_local_frame(16, |env| -> jni::errors::Result<Option<(i32, i32)>> {
            let win = env.call_method(&act, "getWindow", "()Landroid/view/Window;", &[])?.l()?;
            let dec = env.call_method(&win, "getDecorView", "()Landroid/view/View;", &[])?.l()?;
            let ins = env
                .call_method(&dec, "getRootWindowInsets", "()Landroid/view/WindowInsets;", &[])?
                .l()?;
            if ins.is_null() {
                return Ok(None);
            }
            let t = env.call_method(&ins, "getSystemWindowInsetTop", "()I", &[])?.i()?;
            let b = env.call_method(&ins, "getSystemWindowInsetBottom", "()I", &[])?.i()?;
            Ok(Some((t, b)))
        });
        match r {
            Ok(v) => v,
            Err(_) => {
                let _ = env.exception_clear();
                None
            }
        }
    }
}

#[cfg(target_os = "android")]
pub use imp::{init, px};
