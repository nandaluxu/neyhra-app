# Neyhra Chat (Rust + Slint, native, bukan WebView)

App Android native. UI digambar Slint (GPU), data lewat HTTP ke server web yang sudah ada
(`/api/auth/*`, `/api/chars`, `/api/chat`). Server tidak diubah.

## Isi
- Login / daftar / lanjut tanpa akun
- Beranda: grid karakter potret 3:4 (gradasi + nama + tagline), pencarian
- Obrolan Terakhir
- Chat: bubble, indikator mengetik, sapaan karakter, riwayat tersimpan lokal
- **AI Voice** (tab Voice): ketik teks (maks 800) > pilih karakter > pilih suara (kalau karakternya punya >1) > Buat suara.
  Pakai endpoint yang sama dengan web (`POST /api/tts`, header `x-voice-code`) dan kode voice yang sama
  (dicek lewat `/api/unlock`, disimpan lokal). Ada tombol tag ekspresi `[whisper]`, `[laughing]`, dst.
  Hasil langsung diputar, bisa diputar ulang / dihentikan / dihapus. mp3 disimpan permanen di penyimpanan app (folder `voice`).
- **Voice note di chat**: kalau karakter punya suara, balasannya jadi pesan suara (teks + subtitle tetap tampil, langsung diputar,
  bisa diputar ulang kapan saja). Animasinya sama dengan web: waveform terisi mengikuti posisi putar (tap waveform = lompat),
  durasi berjalan, cincin berdenyut di tombol play, subtitle (Indonesia + Jepang) membuka pelan dengan kata muncul satu-satu lalu
  meredup saat berhenti (tap subtitle = tutup), dan indikator "merekam suara" (mic + batang equalizer) saat suara dibuat. Waveform
  dibaca langsung dari frame mp3 (`src/wave.rs`), tanpa library decoder. Nyala/mati lewat ikon speaker di header chat atau Pengaturan; bahasa voice
  (Indonesia/Jepang/Inggris/Korea/Mandarin) juga di Pengaturan. Kode voice bawaan sudah terisi (`DEFAULT_VOICE_CODE` di `src/config.rs`).
- **Akun web**: setelah masuk, riwayat obrolan dari akun web (cloud, `POST /api/auth/pull`) otomatis digabung ke app tiap app dibuka / login.
  Tombol manual: Pengaturan > Ambil data akun dari web. Cuma teks (audio voice note web tidak ikut tersimpan di akun). Tidak mengirim balik ke web.
- **Cache permanen**: daftar karakter + avatar disimpan di disk (`cache/`), jadi langsung tampil saat dibuka walau internet lambat.
- Tinggi status bar & tombol navigasi Android dibaca dari sistem (`src/insets.rs`), navbar bawah tidak lagi tertutup.
- Pengaturan: tema (otomatis/terang/gelap), alamat server, keluar

## Icon
Icon launcher ada di `res/` (adaptive icon, semua densitas) dan dipasang lewat `Cargo.toml` (`resources` + `icon`).
Desainnya sama dengan `assets/icon.svg`; versi PNG 512px ada di `assets/icon.png`. Ganti file di `res/mipmap-*` kalau mau icon lain.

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
Unduh/bagikan mp3 ke galeri, kirim voice note dari mic, chat global, profil, dompet, game, musik, telepon. Tiap fitur = tambah layar Slint
+ fungsi di `src/api.rs`.
