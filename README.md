# Neyhra Chat (Rust + Slint, native, bukan WebView)

App Android native. UI digambar Slint (GPU), data lewat HTTP ke server web yang sudah ada
(`/api/auth/*`, `/api/chars`, `/api/chat`). Server tidak diubah.

## Isi
- Login / daftar / lanjut tanpa akun
- Beranda: grid karakter potret 3:4 (gradasi + nama + tagline), pencarian
- Obrolan Terakhir
- Chat: bubble, indikator mengetik, sapaan karakter, riwayat tersimpan lokal
- Pengaturan: tema (otomatis/terang/gelap), alamat server, keluar

## Langkah 1: set alamat server
Edit `src/config.rs` (`DEFAULT_SERVER`), atau ubah nanti di app: Pengaturan > Alamat server.

## Langkah 2: build APK lewat GitHub
1. Upload folder ini ke repo GitHub baru (branch `main`).
2. Tab **Actions** > **Build APK** > Run workflow (atau otomatis tiap push).
3. Selesai ~10-15 menit. Unduh artifact `neyhra-chat-apk`, install `.apk`.

## Build lokal
    rustup target add aarch64-linux-android
    cargo install cargo-apk
    keytool -genkey -v -keystore release.keystore -alias neyhra -keyalg RSA -keysize 2048 \
      -validity 10000 -storepass neyhra123 -keypass neyhra123 -dname "CN=Neyhra"
    export ANDROID_HOME=... ANDROID_NDK_ROOT=...
    cargo apk build --release --lib

## Coba di PC dulu (tanpa HP)
    cargo run

## Belum ada (tahap berikutnya)
Voice note, chat global, profil, dompet, game, musik, telepon. Tiap fitur = tambah layar Slint
+ fungsi di `src/api.rs`.
