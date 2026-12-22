//! Pagina Audio: il mixer. Ogni suono va in un bus secondo il suo ruolo (dialoghi, musica,
//! effetti, voce); ogni bus ha riduzione del rumore, equalizzatore a tre bande, compressore, volume
//! e panoramica, muto e solo (gli effetti sono quelli di sistema, `prisma::audio::fx`).
//! Poi il master: volume, normalizzazione della loudness (LUFS, ITU BS.1770) e limitatore.
//! `mixdown` lavora a blocchi di 100 ms: la memoria è quella dell'uscita, non del progetto intero.
use super::pro::{self, Keyf};
use super::render::{self, Media};
use super::{gen, kv, num, Project};
use alloc::{format, string::String, vec, vec::Vec};
use prisma::audio::dsp::{Effect, Loudness};
use prisma::audio::fx::{self, Fx, Late};
use prisma::audio::math::{db, to_db};
use prisma::Pcm;

pub const BUSES: [(&str, &str); 4] = [("dialog", "Dialoghi"), ("music", "Musica"), ("effects", "Effetti"), ("voice", "Voce")];
/// Obiettivi di loudness proposti (0 = nessuna normalizzazione): web, streaming, broadcast EBU R128.
pub const TARGETS: [(i8, &str); 4] = [(0, "Spenta"), (-14, "Web −14"), (-16, "Podcast −16"), (-23, "TV −23")];
/// Una misura dei livelli ogni 50 ms.
pub const METER_MS: u32 = 50;

/// Un bus: volume in decimi di dB, panoramica -100..=100, EQ (bassi, medi, alti) in dB,
/// compressore e riduzione del rumore 0..=100.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Bus {
    pub gain: i16,
    pub pan: i16,
    pub mute: bool,
    pub solo: bool,
    pub eq: [i8; 3],
    pub comp: u8,
    pub nr: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Mixer {
    pub bus: [Bus; 4],
    /// Volume del master (decimi di dB) e obiettivo LUFS (0 = spento).
    pub gain: i16,
    pub lufs: i8,
}

impl Bus {
    pub fn set(&mut self, k: &str, v: &str) -> Result<(), String> {
        let flag = !matches!(v, "0" | "false" | "no" | "off");
        match k {
            "gain" => self.gain = num(k, v)?.clamp(-600, 120) as i16,
            "pan" => self.pan = num(k, v)?.clamp(-100, 100) as i16,
            "mute" => self.mute = flag,
            "solo" => self.solo = flag,
            "eq" => {
                let x: Vec<i64> = v.split(',').map(|x| num(k, x)).collect::<Result<_, _>>()?;
                let [a, b, c] = x[..] else { return Err("eq: bassi,medi,alti / low,mid,high".into()) };
                self.eq = [a, b, c].map(|d| d.clamp(-15, 15) as i8);
            }
            "comp" => self.comp = num(k, v)?.clamp(0, 100) as u8,
            "nr" => self.nr = num(k, v)?.clamp(0, 100) as u8,
            _ => return Err(format!("proprietà del bus sconosciuta / unknown bus property: {k}")),
        }
        Ok(())
    }
    fn attrs(&self, o: &mut String) {
        kv(o, "gain", self.gain, self.gain == 0);
        kv(o, "pan", self.pan, self.pan == 0);
        kv(o, "mute", 1, !self.mute);
        kv(o, "solo", 1, !self.solo);
        kv(o, "eq", format!("{},{},{}", self.eq[0], self.eq[1], self.eq[2]), self.eq == [0; 3]);
        kv(o, "comp", self.comp, self.comp == 0);
        kv(o, "nr", self.nr, self.nr == 0);
    }
}

impl Mixer {
    /// `target` è il nome di un bus o `master` (chiavi `gain`, `lufs`).
    pub fn set(&mut self, target: &str, k: &str, v: &str) -> Result<(), String> {
        if target == "master" {
            match k {
                "gain" => self.gain = num(k, v)?.clamp(-600, 120) as i16,
                "lufs" => self.lufs = num(k, v)?.clamp(-40, 0) as i8,
                _ => return Err(format!("proprietà del master sconosciuta / unknown master property: {k}")),
            }
            return Ok(());
        }
        let i = BUSES.iter().position(|b| b.0 == target || b.1.eq_ignore_ascii_case(target)).ok_or_else(|| format!("bus sconosciuto / unknown bus: {target}"))?;
        self.bus[i].set(k, v)
    }
    pub(super) fn text(&self, o: &mut String) {
        for (b, (name, _)) in self.bus.iter().zip(BUSES) {
            if *b != Bus::default() {
                *o += &format!("bus\t{name}");
                b.attrs(o);
                *o += "\n";
            }
        }
        if self.gain != 0 || self.lufs != 0 {
            *o += "master";
            kv(o, "gain", self.gain, self.gain == 0);
            kv(o, "lufs", self.lufs, self.lufs == 0);
            *o += "\n";
        }
    }
    pub(super) fn line(&mut self, f: &[&str]) -> Result<(), String> {
        let (target, rest) = if f[0] == "master" { ("master", &f[1..]) } else { (*f.get(1).ok_or("bus senza nome / unnamed bus")?, &f[2..]) };
        for (k, v) in super::attrs(rest) {
            self.set(target, k, v)?;
        }
        Ok(())
    }
}

/// Livello di picco (lineare) sulla scala dei misuratori: -60..0 dB → 0..=255.
pub fn level(x: f32) -> u8 {
    if x <= 0.001 {
        0
    } else {
        ((to_db(x) + 60.0) * 255.0 / 60.0).clamp(0.0, 255.0) as u8
    }
}

/// Il mix finale con i livelli (4 bus, master sinistro e destro, ogni `METER_MS`), la
/// loudness integrata (LUFS) e il picco (dBFS) dell'uscita.
pub struct Mix {
    pub pcm: Pcm,
    pub meters: Vec<[u8; 6]>,
    pub lufs: f32,
    pub peak: f32,
}

/// Un suono sulla linea del tempo.
struct Item {
    src: usize,
    /// Inizio (campioni, sulla linea del tempo), durata, inizio/fine nella sorgente (campioni).
    at: u64,
    n: u64,
    from: f64,
    to: f64,
    /// Velocità all'inizio e alla fine (1 = normale), al contrario.
    a: f64,
    b: f64,
    rev: bool,
    vol: f32,
    fi: u64,
    fo: u64,
    duck: bool,
    bus: usize,
    keys: Vec<Keyf>,
    /// Ms da togliere al tempo dell'elemento per le chiavi (taglio J).
    kshift: u32,
    looped: bool,
}

/// Tutto il suono del progetto: stereo a `gen::RATE`, lungo quanto il filmato.
pub fn mixdown(p: &Project, m: &mut dyn Media) -> Mix {
    let rate = gen::RATE as u64;
    let sm = |ms: u32| ms as u64 * rate / 1000;
    let mut cache: Vec<(String, Option<Pcm>)> = Vec::new();
    let mut get = |m: &mut dyn Media, src: &str| -> Option<usize> {
        let i = match cache.iter().position(|c| c.0 == src) {
            Some(i) => i,
            None => {
                cache.push((src.into(), render::sound(m, src)));
                cache.len() - 1
            }
        };
        cache[i].1.is_some().then_some(i)
    };
    let mut items = Vec::new();
    let s = p.starts();
    for (i, c) in p.clips.iter().enumerate() {
        if c.mute || c.vol == 0 || c.speed == 0 || c.is_photo() || !p.audible("A1") {
            continue;
        }
        let Some(src) = get(m, &c.src) else { continue };
        // tagli J e L: solo a velocità normale
        let plain = c.speed == 100 && c.ramp == 0 && !c.rev;
        let ain = if plain { (c.ain as u32).min(s[i]).min(c.from) } else { 0 };
        let aout = if plain { c.aout as u32 } else { 0 };
        let (a, b) = (c.speed as f64 / 100.0, if c.ramp > 0 { c.ramp as f64 / 100.0 } else { c.speed as f64 / 100.0 });
        items.push(Item {
            src,
            at: sm(s[i] - ain),
            n: sm(c.dur() + ain + aout),
            from: sm(c.from - ain) as f64,
            to: sm(c.to + aout) as f64,
            a,
            b,
            rev: c.rev,
            vol: c.vol as f32 / 100.0,
            fi: sm(c.fin as u32),
            fo: sm(c.fout as u32),
            duck: false,
            bus: 0,
            keys: c.keys.clone(),
            kshift: ain,
            looped: false,
        });
    }
    for o in p.overs.iter().filter(|o| o.vol > 0 && p.audible(&pro::atrack(o.lane))) {
        if let Some(src) = get(m, &o.src) {
            items.push(Item { src, at: sm(p.abs(o.anchor, o.off)), n: sm(o.dur()), from: sm(o.from) as f64, to: sm(o.to) as f64, a: 1.0, b: 1.0, rev: false, vol: o.vol as f32 / 100.0, fi: 0, fo: 0, duck: false, bus: 0, keys: o.keys.clone(), kshift: 0, looped: false });
        }
    }
    for o in p.sounds.iter().filter(|o| p.audible(&pro::atrack(o.lane))) {
        if let Some(src) = get(m, &o.src) {
            let bus = [0, 1, 2, 3][o.kind as usize % 4];
            items.push(Item { src, at: sm(p.abs(o.anchor, o.off)), n: sm(o.dur()), from: sm(o.from) as f64, to: sm(o.to) as f64, a: 1.0, b: 1.0, rev: false, vol: o.vol as f32 / 100.0, fi: sm(o.fin as u32), fo: sm(o.fout as u32), duck: o.duck, bus, keys: Vec::new(), kshift: 0, looped: false });
        }
    }
    let total = sm(p.ms());
    if !p.music.is_empty() && p.audible("M") {
        if let Some(src) = get(m, &p.music) {
            // musica di sottofondo: ripetuta sotto tutto, entra in mezzo secondo ed esce in uno e mezzo
            items.push(Item { src, at: 0, n: total, from: 0.0, to: 0.0, a: 1.0, b: 1.0, rev: false, vol: p.music_vol as f32 / 100.0, fi: rate / 2, fo: rate * 3 / 2, duck: false, bus: 1, keys: Vec::new(), kshift: 0, looped: true });
        }
    }
    let pcms: Vec<Option<Pcm>> = cache.into_iter().map(|c| c.1).collect();
    let mx = p.mixer;
    let mut extra = 0.0;
    if mx.lufs != 0 {
        // primo giro solo per misurare, poi il guadagno che porta all'obiettivo
        let probe = run(p, &items, &pcms, total, 0.0, false);
        if probe.lufs > -70.0 {
            extra = (mx.lufs as f32 - probe.lufs).clamp(-20.0, 20.0);
        }
    }
    run(p, &items, &pcms, total, extra, true)
}

fn run(p: &Project, items: &[Item], pcms: &[Option<Pcm>], total: u64, extra_db: f32, keep: bool) -> Mix {
    const B: usize = 4800;
    let rate = gen::RATE as u64;
    let fr = rate as f32;
    let mx = p.mixer;
    let solo = mx.bus.iter().any(|b| b.solo);
    // catena di ogni bus, creata una volta: gli stati passano da un blocco all'altro
    let ready = |id: &str, set: &[(&str, f32)]| fx::ready(id, fr, 120.0, 1.0, set);
    let mut chains: Vec<(Vec<Fx>, Late)> = mx
        .bus
        .iter()
        .map(|b| {
            let mut v = Vec::new();
            if b.nr > 0 {
                v.push(ready("pulizia", &[("fruscio", b.nr as f32)]));
            }
            if b.eq != [0; 3] {
                let [low, mid, high] = b.eq.map(|x| x as f32);
                v.push(ready("equalizzatore", &[("0.acceso", 1.0), ("0.forma", 1.0), ("0.dove", 120.0), ("0.quanto", low), ("1.acceso", 1.0), ("1.quanto", mid), ("1.largo", 1.7), ("2.acceso", 1.0), ("2.forma", 2.0), ("2.dove", 8000.0), ("2.quanto", high)]));
            }
            if b.comp > 0 {
                let c = b.comp as f32;
                v.push(ready("compressore", &[("soglia", -8.0 - c * 0.24), ("rapporto", 1.5 + c / 20.0), ("recupera", c * 0.07)]));
            }
            (v, Late::default())
        })
        .collect();
    // I bus arrivano insieme, e tutto il mix di quanto guarda avanti il limitatore: quel pezzo si toglie in testa.
    let delay = |v: &[Fx]| v.iter().map(Fx::delay).sum::<usize>();
    let top = chains.iter().map(|c| delay(&c.0)).max().unwrap_or(0);
    chains.iter_mut().for_each(|c| c.1 = Late::new(top - delay(&c.0)));
    let mut limit = ready("limitatore", &[]);
    let late = top + limit.delay();
    let gains: Vec<(f32, f32)> = mx
        .bus
        .iter()
        .map(|b| {
            let g = if b.mute || (solo && !b.solo) { 0.0 } else { db(b.gain as f32 / 10.0) };
            let pan = b.pan as f32 / 100.0;
            (g * (1.0 - pan).min(1.0), g * (1.0 + pan).min(1.0))
        })
        .collect();
    let master = db(mx.gain as f32 / 10.0 + extra_db);
    let end = total + late as u64;
    let duckers: Vec<(u64, u64)> = items.iter().filter(|i| i.duck).map(|i| (i.at, i.at + i.n)).collect();
    let (low, ramp, look) = (p.duck as f32 / 100.0, 1.0 / (fr * 0.15), rate / 10);
    let mut env = 1.0f32;
    let mut bus = vec![[vec![0f32; B], vec![0f32; B]]; 4];
    let mut envb = vec![1f32; B];
    let (mut ml, mut mr) = (vec![0f32; B], vec![0f32; B]);
    let mut data = Vec::with_capacity(if keep { total as usize * 2 } else { 0 });
    let mut loud = Loudness::new(gen::RATE, 2);
    let win = (rate * METER_MS as u64 / 1000) as usize;
    let mut meters = Vec::with_capacity(if keep { total as usize / win + 1 } else { 0 });
    let mut cur = [0f32; 6];
    let mut wn = 0;
    let mut b0 = 0u64;
    while b0 < end {
        let len = (end - b0).min(B as u64) as usize;
        for o in 0..len {
            let t = b0 + o as u64;
            let on = duckers.iter().any(|&(s, e)| (t >= s && t < e) || (t + look >= s && t + look < e));
            env += ((if on { low } else { 1.0 }) - env).clamp(-ramp, ramp);
            envb[o] = env;
        }
        for c in bus.iter_mut().flatten() {
            c[..len].fill(0.0);
        }
        for it in items {
            let (s, e) = (it.at.max(b0), (it.at + it.n).min(b0 + len as u64));
            let Some(pcm) = pcms[it.src].as_ref().filter(|_| s < e) else { continue };
            let ch = pcm.channels.max(1) as usize;
            let frames = pcm.frames() as u64;
            let n = it.n.max(1) as f64;
            let [l, r] = &mut bus[it.bus];
            for t in s..e {
                let k = t - it.at;
                let sf = if it.looped {
                    k % frames.max(1)
                } else {
                    let kf = k as f64;
                    let adv = if it.a == it.b { kf * it.a } else { it.a * kf + (it.b - it.a) * kf * kf / (2.0 * n) };
                    let f = if it.rev { it.to - 1.0 - adv } else { it.from + adv };
                    if f < 0.0 || f >= frames as f64 {
                        continue;
                    }
                    f as u64
                };
                let mut g = it.vol;
                if it.fi > 0 && k < it.fi {
                    g *= k as f32 / it.fi as f32;
                }
                if it.fo > 0 && it.n - k < it.fo {
                    g *= (it.n - k) as f32 / it.fo as f32;
                }
                if !it.keys.is_empty() {
                    let ms = ((k * 1000 / rate) as u32).saturating_sub(it.kshift);
                    g *= pro::value(&it.keys, pro::VOL, ms) as f32 / 100.0;
                }
                if !it.duck {
                    g *= envb[(t - b0) as usize];
                }
                let i = sf as usize * ch;
                let o = (t - b0) as usize;
                l[o] += pcm.data[i] as f32 / 32767.0 * g;
                r[o] += pcm.data[i + (ch > 1) as usize] as f32 / 32767.0 * g;
            }
        }
        ml[..len].fill(0.0);
        mr[..len].fill(0.0);
        let mut peaks = [0f32; 4];
        for (k, ([l, r], (chain, even))) in bus.iter_mut().zip(chains.iter_mut()).enumerate() {
            let (l, r) = (&mut l[..len], &mut r[..len]);
            for e in chain {
                Effect::process(e, l, r);
            }
            even.run(l, r);
            let (gl, gr) = gains[k];
            for o in 0..len {
                let (a, b) = (l[o] * gl, r[o] * gr);
                ml[o] += a;
                mr[o] += b;
                peaks[k] = peaks[k].max(a.abs().max(b.abs()));
            }
        }
        ml[..len].iter_mut().chain(&mut mr[..len]).for_each(|x| *x *= master);
        Effect::process(&mut limit, &mut ml[..len], &mut mr[..len]);
        let head = (late as u64).saturating_sub(b0).min(len as u64) as usize;
        loud.push(&ml[head..len], &mr[head..len]);
        if keep {
            // i bus si misurano a blocchi: bastano per gli strumenti
            let [a, b, c, d] = peaks;
            for (c, p) in cur.iter_mut().zip(peaks) {
                *c = c.max(p);
            }
            for o in head..len {
                data.push((ml[o] * 32767.0) as i16);
                data.push((mr[o] * 32767.0) as i16);
                cur[4] = cur[4].max(ml[o].abs());
                cur[5] = cur[5].max(mr[o].abs());
                wn += 1;
                if wn == win {
                    meters.push(cur.map(level));
                    (cur, wn) = ([a, b, c, d, 0.0, 0.0], 0);
                }
            }
        }
        b0 += len as u64;
    }
    if keep && wn > 0 {
        meters.push(cur.map(level));
    }
    Mix { pcm: Pcm { rate: gen::RATE, channels: 2, data }, meters, lufs: loud.integrated(), peak: loud.peak() }
}

#[cfg(test)]
mod tests {
    use super::super::{Clip, Project};
    use super::*;

    struct No;
    impl Media for No {
        fn frame(&mut self, _: &str, _: u32, _: u32, _: u32) -> Option<prisma::Image> {
            None
        }
        fn audio(&mut self, _: &str) -> Option<Pcm> {
            None
        }
        fn info(&mut self, _: &str) -> Option<u32> {
            None
        }
    }

    fn rms(x: &[i16]) -> f64 {
        (x.iter().map(|&v| v as f64 * v as f64).sum::<f64>() / x.len().max(1) as f64).sqrt()
    }

    fn song() -> Project {
        let mut p = Project::new("t");
        p.push(Clip::new("gen:bg-ink", 0, 3000));
        p.music = "music:allegro".into();
        p
    }

    #[test]
    fn buses_mute_gain_and_text() {
        let base = mixdown(&song(), &mut No);
        assert_eq!(base.pcm.frames(), 3000 * 48);
        assert_eq!(base.meters.len(), 60);
        assert!(base.meters[30][1] > 100 && base.meters[30][0] == 0, "{:?}", base.meters[30]);
        let mut p = song();
        p.mixer.set("music", "gain", "-120").unwrap();
        let quiet = mixdown(&p, &mut No);
        assert!(rms(&quiet.pcm.data) * 3.0 < rms(&base.pcm.data));
        p.mixer.set("Musica", "mute", "1").unwrap();
        assert!(rms(&mixdown(&p, &mut No).pcm.data) < 1.0);
        // solo su un altro bus: la musica tace
        let mut q = song();
        q.mixer.set("dialog", "solo", "1").unwrap();
        assert!(rms(&mixdown(&q, &mut No).pcm.data) < 1.0);
        // panoramica tutta a sinistra
        let mut q = song();
        q.mixer.set("music", "pan", "-100").unwrap();
        let d = mixdown(&q, &mut No).pcm.data;
        let r: Vec<i16> = d.iter().skip(1).step_by(2).copied().collect();
        assert!(rms(&r) < 1.0);
        q.mixer.set("effects", "eq", "3,-2,4").unwrap();
        q.mixer.set("master", "lufs", "-16").unwrap();
        let mut back = Project::default();
        let t = {
            let mut o = String::new();
            q.mixer.text(&mut o);
            o
        };
        for l in t.lines() {
            back.mixer.line(&l.split('\t').collect::<Vec<_>>()).unwrap();
        }
        assert_eq!(back.mixer, q.mixer, "{t}");
        assert!(q.mixer.set("boh", "gain", "1").is_err());
    }

    #[test]
    fn loudness_normalisation_and_effects() {
        let mut p = song();
        let plain = mixdown(&p, &mut No);
        assert!(plain.lufs < -5.0 && plain.lufs > -40.0, "{}", plain.lufs);
        for target in [-23, -16] {
            p.mixer.lufs = target;
            let m = mixdown(&p, &mut No);
            assert!((m.lufs - target as f32).abs() < 1.5, "{target}: {}", m.lufs);
        }
        // compressore, gate ed EQ cambiano davvero il suono, senza rompere la durata
        let mut q = song();
        q.mixer.bus[1] = Bus { comp: 80, nr: 60, eq: [6, 0, -6], ..Bus::default() };
        let m = mixdown(&q, &mut No);
        assert_eq!(m.pcm.data.len(), plain.pcm.data.len());
        assert_ne!(m.pcm.data, plain.pcm.data);
    }

    #[test]
    fn j_cut_and_volume_keys() {
        // l'audio della seconda clip comincia prima del suo video
        let mut p = Project::new("t");
        p.push(Clip::new("gen:bg-ink", 0, 2000));
        p.push(Clip::new("music:sereno", 1000, 3000));
        p.clips[1].ain = 500;
        let m = mixdown(&p, &mut No);
        let before = &m.pcm.data[2 * 48 * 1600..2 * 48 * 1900];
        assert!(rms(before) > 100.0);
        p.clips[1].ain = 0;
        assert!(rms(&mixdown(&p, &mut No).pcm.data[2 * 48 * 1600..2 * 48 * 1900]) < 1.0);
        // chiavi di volume: silenzio a metà
        p.clips[1].keys = pro::parse_keys("vol:0:100:hold,vol:500:0:hold,vol:1500:100").unwrap();
        let d = mixdown(&p, &mut No).pcm.data;
        assert!(rms(&d[2 * 48 * 2700..2 * 48 * 3300]) < 1.0 && rms(&d[2 * 48 * 3600..2 * 48 * 3900]) > 100.0);
    }
}
