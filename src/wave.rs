//! Bentuk gelombang voice note, sama seperti di web (batang yang terisi mengikuti posisi putar).
//!
//! Web men-decode mp3 lalu mengambil RMS. Di sini kita tidak perlu decoder: setiap frame mp3 menyimpan
//! `part2_3_length` (jumlah bit data suara). Frame hening nilainya ~0, frame bersuara besar, jadi bentuknya
//! mengikuti naik-turun suara. Tanpa library tambahan, tanpa decode, cukup membaca header frame.

pub struct Info {
    /// durasi dalam detik (dari jumlah frame)
    pub dur: f32,
    /// 120 nilai energi (0..1), seperti `bins` di web
    pub bins: Vec<f32>,
}

const BR1: [u32; 16] = [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 0];
const BR2: [u32; 16] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160, 0];

fn bits(b: &[u8], pos: usize, n: usize) -> u32 {
    let mut v = 0u32;
    for i in 0..n {
        let p = pos + i;
        let byte = b.get(p >> 3).copied().unwrap_or(0);
        v = (v << 1) | (((byte >> (7 - (p & 7))) & 1) as u32);
    }
    v
}

pub fn analyze(d: &[u8]) -> Option<Info> {
    let mut i = 0usize;
    if d.len() > 10 && &d[..3] == b"ID3" {
        let sz = (((d[6] & 127) as usize) << 21)
            | (((d[7] & 127) as usize) << 14)
            | (((d[8] & 127) as usize) << 7)
            | ((d[9] & 127) as usize);
        i = 10 + sz;
    }
    let mut frames: Vec<f32> = Vec::new();
    let mut sr_hz = 0f32;
    let mut spf = 0f32;
    while i + 4 <= d.len() {
        if d[i] != 0xFF || (d[i + 1] & 0xE0) != 0xE0 {
            i += 1;
            continue;
        }
        let ver = (d[i + 1] >> 3) & 3; // 3 = MPEG1, 2 = MPEG2, 0 = MPEG2.5
        let layer = (d[i + 1] >> 1) & 3; // 1 = layer III
        if ver == 1 || layer != 1 {
            i += 1;
            continue;
        }
        let bi = (d[i + 2] >> 4) as usize;
        let si = ((d[i + 2] >> 2) & 3) as usize;
        if bi == 0 || bi == 15 || si == 3 {
            i += 1;
            continue;
        }
        let pad = ((d[i + 2] >> 1) & 1) as usize;
        let crc = (d[i + 1] & 1) == 0;
        let mono = (d[i + 3] >> 6) == 3;
        let mpeg1 = ver == 3;
        let sr: u32 = match ver {
            3 => [44100u32, 48000, 32000][si],
            2 => [22050u32, 24000, 16000][si],
            _ => [11025u32, 12000, 8000][si],
        };
        let br = (if mpeg1 { BR1[bi] } else { BR2[bi] }) * 1000;
        let fl = (if mpeg1 { 144 * br / sr } else { 72 * br / sr }) as usize + pad;
        if fl < 24 {
            i += 1;
            continue;
        }
        if i + fl > d.len() {
            break;
        }
        // frame pertama sering cuma header Xing/Info (tanpa suara): lewati
        if frames.is_empty() && d[i..i + fl].windows(4).take(48).any(|w| w == b"Xing" || w == b"Info") {
            i += fl;
            continue;
        }
        let nch = if mono { 1 } else { 2 };
        let base = (i + 4 + if crc { 2 } else { 0 }) * 8;
        let (start, ngr, stride) = if mpeg1 {
            (base + 9 + if mono { 5 } else { 3 } + 4 * nch, 2usize, 59usize)
        } else {
            (base + 8 + if mono { 1 } else { 2 }, 1usize, 63usize)
        };
        let mut tot = 0u32;
        for g in 0..ngr {
            for c in 0..nch {
                tot += bits(d, start + (g * nch + c) * stride, 12);
            }
        }
        frames.push(tot as f32);
        sr_hz = sr as f32;
        spf = if mpeg1 { 1152.0 } else { 576.0 };
        i += fl;
    }
    if frames.is_empty() || sr_hz <= 0.0 {
        return None;
    }
    let dur = frames.len() as f32 * spf / sr_hz;
    let mut bins = shrink(&frames, 120);
    let mx = bins.iter().cloned().fold(0.0f32, f32::max);
    if mx > 0.0 {
        for b in bins.iter_mut() {
            *b /= mx;
        }
    }
    Some(Info { dur, bins })
}

/// rata-rata per kelompok, jadi tepat `n` nilai (n >= 1)
fn shrink(v: &[f32], n: usize) -> Vec<f32> {
    let k = v.len() as f32 / n as f32;
    (0..n)
        .map(|i| {
            let a = ((i as f32 * k).floor() as usize).min(v.len() - 1);
            let b = (((i + 1) as f32 * k).floor() as usize).max(a + 1).min(v.len());
            let s: f32 = v[a..b].iter().sum();
            s / (b - a) as f32
        })
        .collect()
}

/// tinggi batang (0.14..1.0) untuk `n` batang. Tanpa data -> pola sinus tetap, sama seperti cadangan di web.
pub fn bars(bins: &[f32], n: usize, seed: usize) -> Vec<f32> {
    if bins.is_empty() {
        return (0..n).map(|i| 0.2 + (i as f32 * 1.9 + seed as f32).sin().abs() * 0.7).collect();
    }
    let out = shrink(bins, n);
    let mx = out.iter().cloned().fold(0.0f32, f32::max);
    let mx = if mx > 0.0 { mx } else { 1.0 };
    out.iter().map(|v| (v / mx).powf(1.3).max(0.14)).collect()
}

/// jumlah batang seperti di web: durasi * 4, dibatasi 20..30
pub fn bar_count(dur: f32) -> usize {
    ((dur * 4.0).round() as i32).clamp(20, 30) as usize
}

/// perkiraan durasi kalau file tidak bisa dibaca (rumus yang sama dengan web)
pub fn est_dur(text: &str) -> f32 {
    let cjk = text.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c));
    let kana = text
        .chars()
        .any(|c| ('\u{3040}'..='\u{30ff}').contains(&c) || ('\u{ac00}'..='\u{d7a3}').contains(&c));
    let n = if cjk && !kana {
        text.chars().filter(|c| !c.is_whitespace()).count() as f32 * 0.32
    } else {
        text.split(' ').count() as f32 * 0.42
    };
    n.round().max(2.0)
}

/// "m:ss" seperti `fmt` di web
pub fn clock(sec: f32) -> String {
    let s = sec.max(0.0) as u32;
    format!("{}:{:02}", s / 60, s % 60)
}
