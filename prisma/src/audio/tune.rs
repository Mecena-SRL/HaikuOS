//! Analisi e ritocchi musicali dell'audio: altezza (YIN), tempo (Smart Tempo: flusso
//! degli attacchi e autocorrelazione), correzione d'intonazione verso una scala
//! (alla "auto-tune": quantità e velocità di correzione), ricerca del punto di loop e
//! della nota radice per il Quick Sampler. Tutto offline, su `Pcm` mono o stereo.
use super::math::*;
use crate::Pcm;
use alloc::{vec, vec::Vec};
use core::f32::consts::TAU;

/// Mono f32 (media dei canali) di un `Pcm`.
pub fn mono(p: &Pcm) -> Vec<f32> {
    let ch = p.channels.max(1) as usize;
    p.data.chunks(ch).map(|c| c.iter().map(|&s| s as f32).sum::<f32>() / (ch as f32 * 32768.0)).collect()
}

/// Altezza di un tratto con YIN (60..1500 Hz); `None` se non è intonato.
pub fn yin(x: &[f32], rate: f32) -> Option<f32> {
    let tmax = ((rate / 60.0) as usize).min(x.len() / 2);
    let tmin = (rate / 1500.0) as usize;
    let w = x.len() - tmax;
    if tmax <= tmin + 2 || w < 32 {
        return None;
    }
    let mut d = vec![0.0f32; tmax + 1];
    for t in 1..=tmax {
        d[t] = (0..w).map(|j| (x[j] - x[j + t]) * (x[j] - x[j + t])).sum();
    }
    // differenza normalizzata con la media cumulativa
    let mut acc = 0.0;
    let mut dn = vec![1.0f32; tmax + 1];
    for t in 1..=tmax {
        acc += d[t];
        dn[t] = d[t] * t as f32 / acc.max(1e-12);
    }
    let mut t = tmin.max(2);
    while t < tmax {
        if dn[t] < 0.15 {
            while t + 1 < tmax && dn[t + 1] < dn[t] {
                t += 1;
            }
            let (a, b, c) = (dn[t - 1], dn[t], dn[t + 1]);
            let den = a - 2.0 * b + c;
            let off = if den.abs() > 1e-9 { 0.5 * (a - c) / den } else { 0.0 };
            return Some(rate / (t as f32 + off));
        }
        t += 1;
    }
    None
}

/// Altezza (Hz) ogni `hop` campioni su una versione decimata del segnale: `None` dove
/// non c'è nota. Restituisce anche il passo effettivo in campioni del `Pcm`.
pub fn track(p: &Pcm, hop_ms: f32) -> (Vec<Option<f32>>, usize) {
    let x = mono(p);
    let dec = (p.rate / 11_025).max(1) as usize;
    // passa-basso semplice prima di decimare (media mobile)
    let y: Vec<f32> = x.chunks(dec).map(|c| c.iter().sum::<f32>() / c.len() as f32).collect();
    let r = p.rate as f32 / dec as f32;
    let hop = ((hop_ms / 1000.0 * r) as usize).max(16);
    let win = (r / 60.0) as usize * 2 + 64;
    let mut out = Vec::new();
    let mut i = 0;
    while i + win <= y.len() {
        let s = &y[i..i + win];
        let e = s.iter().map(|v| v * v).sum::<f32>() / win as f32;
        out.push(if e > 1e-5 { yin(s, r) } else { None });
        i += hop;
    }
    (out, hop * dec)
}

/// Nota MIDI (con frazione) di una frequenza.
pub fn hz_midi(f: f32) -> f32 {
    69.0 + 12.0 * log2(f / 440.0)
}

/// Nota radice di un suono (mediana delle altezze trovate), per il Quick Sampler.
pub fn root(p: &Pcm) -> Option<u8> {
    let (t, _) = track(p, 20.0);
    let mut v: Vec<f32> = t.into_iter().flatten().map(hz_midi).collect();
    if v.len() < 3 {
        return None;
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(core::cmp::Ordering::Equal));
    Some(round(v[v.len() / 2]).clamp(0.0, 127.0) as u8)
}

/// Tempo (bpm, 60..180) dagli attacchi: flusso di energia in tre bande a 100 Hz,
/// autocorrelazione e preferenza morbida per i tempi vicini a 110.
pub fn tempo(p: &Pcm) -> Option<f32> {
    let x = mono(p);
    let rate = p.rate as f32;
    let hop = (rate / 100.0) as usize;
    if x.len() < hop * 300 {
        return None;
    }
    // tre bande con filtri a un polo: gravi, medi, acuti
    let (mut lo, mut mid) = (0.0f32, 0.0f32);
    let (kl, km) = (1.0 - exp(-TAU * 150.0 / rate), 1.0 - exp(-TAU * 2000.0 / rate));
    let mut prev = [0.0f32; 3];
    let mut flux = Vec::with_capacity(x.len() / hop);
    for c in x.chunks(hop) {
        let mut e = [0.0f32; 3];
        for &s in c {
            lo += (s - lo) * kl;
            mid += (s - mid) * km;
            e[0] += lo * lo;
            e[1] += (mid - lo) * (mid - lo);
            e[2] += (s - mid) * (s - mid);
        }
        let mut f = 0.0;
        for b in 0..3 {
            let l = ln(1.0 + 1000.0 * e[b] / c.len() as f32);
            f += (l - prev[b]).max(0.0);
            prev[b] = l;
        }
        flux.push(f);
    }
    let mean = flux.iter().sum::<f32>() / flux.len() as f32;
    flux.iter_mut().for_each(|f| *f = (*f - mean).max(0.0));
    let (lag_lo, lag_hi) = (100 * 60 / 180, 100 * 60 / 60);
    let mut best = (0usize, 0.0f32);
    for lag in lag_lo..=lag_hi.min(flux.len() / 3) {
        let ac: f32 = flux.iter().zip(&flux[lag..]).map(|(a, b)| a * b).sum::<f32>() / (flux.len() - lag) as f32;
        let bpm = 6000.0 / lag as f32;
        let w = exp(-0.5 * (log2(bpm / 110.0) / 0.9) * (log2(bpm / 110.0) / 0.9));
        if ac * w > best.1 {
            best = (lag, ac * w);
        }
    }
    (best.0 > 0).then(|| 6000.0 / best.0 as f32)
}

/// Correzione d'intonazione verso la scala `mask` (bit 0 = tonica `key`): `amount`
/// 0..1 quanto correggere, `speed_ms` quanto in fretta (0 = robotico).
pub fn retune(p: &Pcm, key: u8, mask: u16, amount: f32, speed_ms: f32) -> Pcm {
    let (track, hop) = track(p, 10.0);
    let ch = p.channels.max(1) as usize;
    let frames = p.data.len() / ch;
    // rapporto di correzione per fotogramma, lisciato dalla velocità
    let target = |m: f32| -> f32 {
        let mut best = (99.0f32, m);
        for k in -1..=13 {
            let note = floor(m) + k as f32 - 1.0;
            let pc = ((note as i32 - key as i32).rem_euclid(12)) as u16;
            if mask & (1 << pc) != 0 && (note - m).abs() < best.0 {
                best = ((note - m).abs(), note);
            }
        }
        best.1
    };
    let k = if speed_ms <= 0.0 { 1.0 } else { 1.0 - exp(-(hop as f32 / p.rate as f32) * 1000.0 / speed_ms) };
    let mut semis = vec![0.0f32; track.len()];
    let mut cur = 0.0;
    for (i, t) in track.iter().enumerate() {
        let want = t.map_or(0.0, |f| {
            let m = hz_midi(f);
            (target(m) - m) * amount.clamp(0.0, 1.0)
        });
        cur += (want - cur) * k;
        semis[i] = cur;
    }
    // pitch shift a due letture incrociate su una linea di ritardo, rapporto variabile
    let rate = p.rate as f32;
    let win = (rate * 0.03) as usize;
    let mut out = vec![0i16; p.data.len()];
    for c in 0..ch {
        let mut line = vec![0.0f32; win + 4];
        let mut w = 0usize;
        let mut ph = 0.0f32;
        for f in 0..frames {
            let x = p.data[f * ch + c] as f32;
            line[w] = x;
            let fi = f as f32 / hop as f32;
            let i0 = (fi as usize).min(semis.len().saturating_sub(1));
            let s = semis.get(i0).copied().unwrap_or(0.0);
            let step = (1.0 - exp2(s / 12.0)) / win as f32;
            ph = fract(ph + step);
            let read = |d: f32| {
                let n = line.len();
                let d = d.clamp(1.0, (n - 2) as f32);
                let i = d as usize;
                let fr = d - i as f32;
                let a = line[(w + n - i) % n];
                let b = line[(w + n - i - 1) % n];
                a + (b - a) * fr
            };
            let p2 = fract(ph + 0.5);
            let g1 = 0.5 - 0.5 * cos(TAU * ph);
            let y = if s.abs() < 1e-3 { x } else { read(1.0 + ph * win as f32) * g1 + read(1.0 + p2 * win as f32) * (1.0 - g1) };
            out[f * ch + c] = y.clamp(-32767.0, 32767.0) as i16;
            w = (w + 1) % line.len();
        }
    }
    Pcm { rate: p.rate, channels: p.channels, data: out }
}

/// Toglie il silenzio iniziale (sotto -50 dB), lasciando 2 ms prima dell'attacco.
pub fn trim(p: &Pcm) -> Pcm {
    let ch = p.channels.max(1) as usize;
    let first = p.data.chunks(ch).position(|c| c.iter().any(|s| s.unsigned_abs() > 100)).unwrap_or(0);
    let from = first.saturating_sub(p.rate as usize / 500);
    Pcm { rate: p.rate, channels: p.channels, data: p.data[from * ch..].to_vec() }
}

/// Punto di loop per la parte tenuta di un suono intonato: lungo un numero intero di
/// periodi (circa 0,25 s), fra due passaggi per lo zero in salita dove la forma
/// d'onda si somiglia di più. `None` se il suono è troppo corto o non intonato.
pub fn find_loop(p: &Pcm) -> Option<(u64, u64)> {
    let x = mono(p);
    let n = x.len();
    let rate = p.rate as f32;
    if n < p.rate as usize / 2 {
        return None;
    }
    let mid = &x[n * 2 / 5..(n * 2 / 5 + (rate * 0.1) as usize).min(n)];
    let per = rate / yin(mid, rate)?;
    let len = (round((rate * 0.25) / per).max(1.0) * per) as usize;
    let zc = |i: usize| i > 0 && x[i - 1] <= 0.0 && x[i] > 0.0;
    let near = |i: usize| (i..(i + per as usize * 2).min(n - 1)).find(|&k| zc(k));
    let mut best: Option<(f32, usize, usize)> = None;
    let mut a = n * 2 / 5;
    while a + len + 64 < n * 9 / 10 {
        if let Some(s) = near(a) {
            if let Some(e) = near(s + len - (per as usize).min(len) / 2) {
                let sq = |v: f32| v * v;
                let cost: f32 = (0..32).map(|k| sq(x[s + k] - x[e + k]) + sq(x[s.saturating_sub(k)] - x[e.saturating_sub(k)])).sum();
                if best.is_none_or(|b| cost < b.0) {
                    best = Some((cost, s, e));
                }
            }
        }
        a += per as usize * 3;
    }
    best.map(|(_, s, e)| (s as u64, e as u64))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(f: f32, secs: f32, rate: u32) -> Pcm {
        let n = (secs * rate as f32) as usize;
        Pcm { rate, channels: 1, data: (0..n).map(|i| (12000.0 * sin(TAU * f * i as f32 / rate as f32)) as i16).collect() }
    }

    #[test]
    fn finds_pitch_root_and_loop() {
        let p = sine(220.0, 1.0, 22050);
        let f = yin(&mono(&p)[..2048], 22050.0).unwrap();
        assert!((f - 220.0).abs() < 1.0, "{f}");
        assert_eq!(root(&p), Some(57));
        let (a, b) = find_loop(&p).unwrap();
        let per = 22050.0 / 220.0;
        let k = (b - a) as f32 / per;
        assert!((k - round(k)).abs() < 0.05, "loop di periodi interi: {k}");
        let silent = Pcm { rate: 22050, channels: 1, data: vec![0; 2000].into_iter().chain(p.data.iter().copied()).collect() };
        assert!(trim(&silent).data.len() < silent.data.len() - 1900);
    }

    #[test]
    fn detects_tempo_of_a_click_track() {
        for bpm in [90.0f32, 120.0, 140.0] {
            let rate = 22050;
            let n = rate as usize * 12;
            let beat = (60.0 / bpm * rate as f32) as usize;
            let mut data = vec![0i16; n];
            for i in 0..n {
                let k = i % beat;
                if k < 400 {
                    data[i] = ((sin(TAU * 1000.0 * k as f32 / rate as f32) * 20000.0) * (1.0 - k as f32 / 400.0)) as i16;
                }
            }
            let t = tempo(&Pcm { rate, channels: 1, data }).unwrap();
            assert!((t - bpm).abs() < 2.5, "{bpm}: {t}");
        }
    }

    #[test]
    fn retune_pulls_toward_the_scale() {
        // un La calante di 40 cent, scala di Do maggiore: torna verso il La
        let f = 440.0 * exp2(-0.4 / 12.0);
        let p = sine(f, 1.0, 22050);
        let out = retune(&p, 0, 0b1010_1011_0101, 1.0, 0.0);
        let g = yin(&mono(&out)[11000..13048], 22050.0).unwrap();
        assert!((hz_midi(g) - 69.0).abs() < 0.12, "{}", hz_midi(g));
        assert_eq!(out.data.len(), p.data.len());
    }
}
