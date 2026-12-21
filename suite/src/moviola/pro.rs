//! Moviola Pro: tutto quello che serve a un montatore, sopra la stessa trama magnetica.
//!
//! - **Fotogrammi chiave** su opacità, posizione, scala, rotazione e volume, con curve.
//! - **Marcatori** colorati con note; **catalogo dei media** (raccoglitori, parole chiave,
//!   preferiti e scartati, punti d'entrata/uscita della sorgente).
//! - **Codice di tempo** `hh:mm:ss:ff` a 25 fotogrammi al secondo.
//! - **Montaggio a tre e quattro punti**: inserisci, sovrascrivi, sostituisci, accoda.
//! - **Ritocchi**: ripple, roll, slip, slide (la lama è `Project::split`).
//! - **Clip composte** (sequenze annidate `seq:<nome>`) e **multicamera** (angoli in sincrono).
//! - **Tracce** V1.., A1.. con blocco, muto e solo: V1 è la trama, V2+ i video collegati per
//!   corsia, A1 l'audio della trama, A2+ i suoni per corsia, «T» i titoli, «M» la musica.
use super::*;

/// Parametri animabili: nome, etichetta, valore neutro.
pub const PARAMS: [(&str, &str, i32); 6] = [("opacity", "Opacità", 100), ("x", "Posizione X", 0), ("y", "Posizione Y", 0), ("scale", "Scala", 100), ("rot", "Rotazione", 0), ("vol", "Volume", 100)];
pub const OPACITY: u8 = 0;
pub const VOL: u8 = 5;
pub const CURVES: [(&str, &str); 3] = [("linear", "Lineare"), ("ease", "Morbida"), ("hold", "Tenuta")];
/// Colori dei marcatori (nome, etichetta, RGB).
pub const COLORS: [(&str, &str, u32); 8] = [
    ("red", "Rosso", 0xFF453A),
    ("orange", "Arancione", 0xFF9F0A),
    ("yellow", "Giallo", 0xFFD60A),
    ("green", "Verde", 0x30D158),
    ("cyan", "Ciano", 0x64D2FF),
    ("blue", "Blu", 0x0A84FF),
    ("purple", "Viola", 0xBF5AF2),
    ("pink", "Rosa", 0xFF375F),
];
/// Fotogrammi al secondo del codice di tempo (e dell'esportazione predefinita).
pub const FPS: u32 = 25;
/// Bit delle tracce.
pub const LOCK: u8 = 1;
pub const MUTE: u8 = 2;
pub const SOLO: u8 = 4;

/// Fotogramma chiave: parametro, istante dall'inizio dell'elemento, valore, curva verso il prossimo.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Keyf {
    pub p: u8,
    pub t: u32,
    pub v: i32,
    pub curve: u8,
}

/// Valore di `p` a `t` (ms dall'inizio dell'elemento); il neutro se non ci sono chiavi.
pub fn value(keys: &[Keyf], p: u8, t: u32) -> i32 {
    let mut prev: Option<&Keyf> = None;
    for k in keys.iter().filter(|k| k.p == p) {
        if k.t > t {
            let Some(a) = prev else { return k.v };
            let q = (t - a.t) as f32 / (k.t - a.t).max(1) as f32;
            let q = match a.curve {
                1 => q * q * (3.0 - 2.0 * q),
                2 => 0.0,
                _ => q,
            };
            return a.v + prisma::audio::math::floor((k.v - a.v) as f32 * q + 0.5) as i32;
        }
        prev = Some(k);
    }
    prev.map_or(PARAMS[p as usize % PARAMS.len()].2, |k| k.v)
}

/// Mette (o sostituisce) una chiave, in ordine di tempo.
pub fn set_key(keys: &mut Vec<Keyf>, k: Keyf) {
    keys.retain(|o| !(o.p == k.p && o.t == k.t));
    let at = keys.iter().position(|o| o.t > k.t).unwrap_or(keys.len());
    keys.insert(at, k);
}

/// Divide le chiavi al taglio `at`: la seconda metà riparte da 0, con i valori del taglio.
pub fn split_keys(keys: &[Keyf], at: u32) -> (Vec<Keyf>, Vec<Keyf>) {
    let (mut a, mut b): (Vec<Keyf>, Vec<Keyf>) = (Vec::new(), Vec::new());
    for p in 0..PARAMS.len() as u8 {
        if !keys.iter().any(|k| k.p == p) {
            continue;
        }
        let v = value(keys, p, at);
        set_key(&mut a, Keyf { p, t: at, v, curve: 0 });
        set_key(&mut b, Keyf { p, t: 0, v, curve: 0 });
    }
    for k in keys {
        if k.t < at {
            set_key(&mut a, *k);
        } else if k.t > at {
            set_key(&mut b, Keyf { t: k.t - at, ..*k });
        }
    }
    (a, b)
}

/// `opacity:0:100:ease,opacity:1000:0:linear`.
pub fn keys_text(keys: &[Keyf]) -> String {
    keys.iter().map(|k| format!("{}:{}:{}:{}", PARAMS[k.p as usize].0, k.t, k.v, CURVES[k.curve as usize].0)).collect::<Vec<_>>().join(",")
}
pub fn parse_keys(v: &str) -> Result<Vec<Keyf>, String> {
    let mut out = Vec::new();
    for s in v.split(',').filter(|s| !s.trim().is_empty() && *s != "none") {
        let f: Vec<&str> = s.trim().split(':').collect();
        let bad = || format!("chiave rotta / bad keyframe: {s}");
        let p = PARAMS.iter().position(|x| x.0 == f[0]).ok_or_else(bad)? as u8;
        let t = f.get(1).and_then(|x| x.parse().ok()).ok_or_else(bad)?;
        let v = f.get(2).and_then(|x| x.parse::<i32>().ok()).ok_or_else(bad)?.clamp(-10_000, 10_000);
        let curve = f.get(3).map_or(Ok(0), |c| pick(&CURVES, c))?;
        set_key(&mut out, Keyf { p, t, v, curve });
    }
    Ok(out)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Marker {
    pub t: u32,
    pub color: u8,
    pub note: String,
}

/// Scheda di una sorgente nel catalogo dei media.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Asset {
    pub src: String,
    pub bin: String,
    pub kw: Vec<String>,
    /// 1 preferito, -1 scartato.
    pub fav: i8,
    /// Entrata e uscita segnate nel visore sorgente (0 = nessuna uscita).
    pub inp: u32,
    pub out: u32,
    pub note: String,
}

impl Asset {
    pub fn set(&mut self, k: &str, v: &str) -> Result<(), String> {
        match k {
            "bin" => self.bin = crate::mcp::field(v, ",")?.into(),
            "kw" | "keywords" => self.kw = v.split(',').map(|s| s.trim()).filter(|s| !s.is_empty()).map(String::from).collect(),
            "fav" => self.fav = num(k, v)?.clamp(-1, 1) as i8,
            "in" => self.inp = num(k, v)?.max(0) as u32,
            "out" => self.out = num(k, v)?.max(0) as u32,
            "note" => self.note = crate::mcp::field(v, "")?.into(),
            _ => return Err(format!("proprietà sconosciuta / unknown property: {k}")),
        }
        Ok(())
    }
    fn line(&self) -> String {
        let mut o = format!("asset\t{}", self.src);
        kv(&mut o, "bin", &self.bin, self.bin.is_empty());
        kv(&mut o, "kw", self.kw.join(","), self.kw.is_empty());
        kv(&mut o, "fav", self.fav, self.fav == 0);
        kv(&mut o, "in", self.inp, self.inp == 0);
        kv(&mut o, "out", self.out, self.out == 0);
        kv(&mut o, "note", &self.note, self.note.is_empty());
        o
    }
}

/// Codice di tempo `hh:mm:ss:ff`.
pub fn tc(ms: u32) -> String {
    let f = ms as u64 * FPS as u64 / 1000;
    let fps = FPS as u64;
    format!("{:02}:{:02}:{:02}:{:02}", f / (fps * 3600), f / (fps * 60) % 60, f / fps % 60, f % fps)
}

/// Legge `hh:mm:ss:ff`, `mm:ss`, `ss` o solo cifre come nei programmi pro (`1012` = 10 s 12 f).
pub fn parse_tc(s: &str) -> Option<u32> {
    let s = s.trim();
    let parts: Vec<u64> = if s.contains([':', ';', '.']) {
        let v: Vec<u64> = s.split([':', ';', '.']).map(|x| x.trim().parse().ok()).collect::<Option<_>>()?;
        // con i separatori l'ultima parte sono i secondi, salvo che siano quattro (fotogrammi)
        if v.len() == 4 {
            v
        } else {
            v.into_iter().chain([0]).collect()
        }
    } else {
        if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) || s.len() > 8 {
            return None;
        }
        let pad = format!("{s:0>8}");
        (0..4).map(|i| pad[i * 2..i * 2 + 2].parse().unwrap()).collect()
    };
    let n = parts.len();
    if n > 4 {
        return None;
    }
    let get = |k: usize| if k < n { parts[n - 1 - k] } else { 0 };
    let (ff, ss, mm, hh) = (get(0), get(1), get(2), get(3));
    let frames = ((hh * 60 + mm) * 60 + ss) * FPS as u64 + ff;
    u32::try_from(frames * 1000 / FPS as u64).ok()
}

/// Come entra una clip dal visore sorgente.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    Insert,
    Overwrite,
    Replace,
    Append,
}
pub const HOWS: [(&str, &str); 4] = [("insert", "Inserisci"), ("overwrite", "Sovrascrivi"), ("replace", "Sostituisci"), ("append", "Accoda")];
impl How {
    pub fn from(i: u8) -> How {
        [How::Insert, How::Overwrite, How::Replace, How::Append][i as usize % 4]
    }
}

/// I quattro punti: dai segni della sorgente (`sin`, `sout`) e della linea del tempo
/// (`rin`, `rout`) ricava l'intervallo della sorgente e la velocità. Con tutti e quattro la
/// clip si adatta allo spazio (fit to fill). `max` è la durata della sorgente (0 = libera).
pub fn points(sin: u32, sout: Option<u32>, rin: u32, rout: Option<u32>, max: u32) -> (u32, u32, u16) {
    let room = rout.filter(|&o| o > rin).map(|o| o - rin);
    let end = |v: u32| if max > 0 { v.min(max) } else { v };
    match (sout.filter(|&o| o > sin), room) {
        (Some(o), Some(r)) => (sin, o, ((o - sin) as u64 * 100 / r as u64).clamp(1, 2000) as u16),
        (Some(o), None) => (sin, o, 100),
        (None, Some(r)) => (sin, end(sin + r).max(sin + 1), 100),
        (None, None) => (sin, if max > sin { max } else { sin + 4000 }, 100),
    }
}

/// Traccia di un elemento: `V1`, `V2`.., `A1`, `A2`.., `T`, `M`.
pub fn vtrack(lane: u8) -> String {
    format!("V{}", lane as u32 + 2)
}
pub fn atrack(lane: u8) -> String {
    format!("A{}", lane as u32 + 2)
}

impl Project {
    pub fn asset(&self, src: &str) -> Option<&Asset> {
        self.assets.iter().find(|a| a.src == src)
    }
    pub fn asset_mut(&mut self, src: &str) -> &mut Asset {
        let i = match self.assets.iter().position(|a| a.src == src) {
            Some(i) => i,
            None => {
                self.assets.push(Asset { src: src.into(), ..Asset::default() });
                self.assets.len() - 1
            }
        };
        &mut self.assets[i]
    }
    /// Tutte le parole chiave usate, in ordine.
    pub fn keywords(&self) -> Vec<String> {
        let mut v: Vec<String> = self.assets.iter().flat_map(|a| a.kw.iter().cloned()).collect();
        v.sort();
        v.dedup();
        v
    }

    pub fn marker(&mut self, t: u32, color: u8, note: &str) -> usize {
        self.markers.retain(|m| m.t != t);
        let at = self.markers.iter().position(|m| m.t > t).unwrap_or(self.markers.len());
        self.markers.insert(at, Marker { t, color: color % COLORS.len() as u8, note: note.into() });
        at
    }

    pub fn flags(&self, track: &str) -> u8 {
        self.tracks.iter().find(|t| t.0 == track).map_or(0, |t| t.1)
    }
    pub fn set_flag(&mut self, track: &str, bit: u8, on: bool) {
        match self.tracks.iter().position(|t| t.0 == track) {
            Some(i) => self.tracks[i].1 = if on { self.tracks[i].1 | bit } else { self.tracks[i].1 & !bit },
            None if on => self.tracks.push((track.into(), bit)),
            None => {}
        }
        self.tracks.retain(|t| t.1 != 0);
    }
    /// Una traccia si sente/vede: non muta e, se qualcuno è in solo, in solo anche lei.
    pub fn audible(&self, track: &str) -> bool {
        let f = self.flags(track);
        let audio = |s: &str| s.starts_with(['A', 'M']);
        f & MUTE == 0 && (f & SOLO != 0 || !self.tracks.iter().any(|t| t.1 & SOLO != 0 && audio(&t.0) == audio(track)))
    }

    /// Sposta di `-d` ms gli elementi collegati alla clip `id`: restano sul loro contenuto.
    fn hold_items(&mut self, id: u32, d: i32) {
        let fix = |a: &u32, o: &mut u32| {
            if *a == id {
                *o = (*o as i64 - d as i64).max(0) as u32;
            }
        };
        self.overs.iter_mut().for_each(|o| fix(&o.anchor, &mut o.off));
        self.titles.iter_mut().for_each(|o| fix(&o.anchor, &mut o.off));
        self.sounds.iter_mut().for_each(|o| fix(&o.anchor, &mut o.off));
    }
    fn src_d(&self, i: usize, d: i32) -> i64 {
        d as i64 * self.clips[i].speed.max(1) as i64 / 100
    }

    /// Ripple: allunga o accorcia l'inizio o la fine della clip `i` di `d` ms sulla linea del
    /// tempo; tutto quello che segue scorre (la trama è magnetica). `max` = durata sorgente.
    pub fn ripple(&mut self, i: usize, end: bool, d: i32, max: u32) -> Result<(), String> {
        let sd = self.src_d(i, d);
        let c = &self.clips[i];
        let lim = if max > 0 && !c.is_photo() { max as i64 } else { i64::MAX };
        let (from, to) = if end { (c.from as i64, (c.to as i64 + sd).clamp(c.from as i64 + 100, lim)) } else { ((c.from as i64 + sd).clamp(0, c.to as i64 - 100), c.to as i64) };
        let moved = if end { 0 } else { ((from - c.from as i64) * 100 / c.speed.max(1) as i64) as i32 };
        let id = c.id;
        (self.clips[i].from, self.clips[i].to) = (from as u32, to as u32);
        if moved != 0 {
            self.hold_items(id, moved);
        }
        Ok(())
    }

    /// Roll: sposta il taglio tra la clip `j - 1` e la `j` di `d` ms; la durata totale non cambia.
    pub fn roll(&mut self, j: usize, d: i32, max_a: u32) -> Result<(), String> {
        if j == 0 || j >= self.clips.len() {
            return Err("serve un taglio tra due clip / need an edit point".into());
        }
        let (sa, sb) = (self.src_d(j - 1, d), self.src_d(j, d));
        let (a, b) = (&self.clips[j - 1], &self.clips[j]);
        let lim = if max_a > 0 && !a.is_photo() { max_a as i64 } else { i64::MAX };
        let (ta, fb) = (a.to as i64 + sa, b.from as i64 + sb);
        if ta < a.from as i64 + 100 || ta > lim || fb < 0 || fb > b.to as i64 - 100 {
            return Err("oltre il materiale disponibile / out of media".into());
        }
        let id = b.id;
        self.clips[j - 1].to = ta as u32;
        self.clips[j].from = fb as u32;
        self.hold_items(id, d);
        Ok(())
    }

    /// Slip: cambia quale parte della sorgente si vede, senza spostare né allungare la clip.
    pub fn slip(&mut self, i: usize, d: i32, max: u32) -> Result<(), String> {
        let sd = self.src_d(i, d);
        let c = &mut self.clips[i];
        let len = (c.to - c.from) as i64;
        let lim = if max > 0 { max as i64 - len } else { i64::MAX };
        let from = (c.from as i64 + sd).clamp(0, lim.max(0));
        (c.from, c.to) = (from as u32, (from + len) as u32);
        Ok(())
    }

    /// Slide: la clip `i` scivola tra le vicine, che si accorciano e si allungano.
    pub fn slide(&mut self, i: usize, d: i32, max_prev: u32) -> Result<(), String> {
        if i == 0 || i + 1 >= self.clips.len() {
            return Err("serve una clip tra due clip / need a clip between two".into());
        }
        let (sa, sb) = (self.src_d(i - 1, d), self.src_d(i + 1, d));
        let (a, b) = (&self.clips[i - 1], &self.clips[i + 1]);
        let lim = if max_prev > 0 && !a.is_photo() { max_prev as i64 } else { i64::MAX };
        let (ta, fb) = (a.to as i64 + sa, b.from as i64 + sb);
        if ta < a.from as i64 + 100 || ta > lim || fb < 0 || fb > b.to as i64 - 100 {
            return Err("oltre il materiale disponibile / out of media".into());
        }
        let id = b.id;
        self.clips[i - 1].to = ta as u32;
        self.clips[i + 1].from = fb as u32;
        self.hold_items(id, d);
        Ok(())
    }

    /// Rende `t` un taglio (dividendo la clip sotto, o aggiungendo uno spazio vuoto oltre la
    /// fine) e ritorna l'indice della clip che comincia lì.
    pub fn cut(&mut self, t: u32) -> usize {
        let ms = self.ms();
        if t > ms {
            let mut g = Clip::new("gap", 0, t - ms);
            g.mute = true;
            self.push(g);
            return self.clips.len();
        }
        match self.at(t) {
            None => self.clips.len(),
            Some((i, 0)) => i,
            Some((i, l)) => self.split(t).unwrap_or(if l * 2 > self.clips[i].dur() { i + 1 } else { i }),
        }
    }

    /// Montaggio dal visore sorgente: `c` porta sorgente e intervallo, `rin` è l'entrata sulla
    /// linea del tempo. Ritorna l'indice della clip nuova.
    pub fn edit3(&mut self, mut c: Clip, rin: u32, how: How) -> usize {
        match how {
            How::Append => self.push(c),
            How::Insert => {
                let a = self.cut(rin);
                self.insert(a, c)
            }
            How::Replace => match self.at(rin.min(self.ms().saturating_sub(1))) {
                Some((i, _)) => {
                    let old = &self.clips[i];
                    // dall'entrata della sorgente, lunga quanto la clip che sostituisce
                    if old.dur() > 0 && c.speed == 100 && !c.is_photo() {
                        c.to = c.from + old.dur();
                    }
                    (c.id, c.tr, c.trms) = (old.id, old.tr, old.trms);
                    self.clips[i] = c;
                    i
                }
                None => self.push(c),
            },
            How::Overwrite => {
                let a = self.cut(rin);
                let b = self.cut(rin + c.dur());
                let new = self.next;
                let s = self.starts();
                // gli elementi collegati alle clip coperte passano alla nuova, allo stesso istante
                for k in a..b {
                    let (old, rel) = (self.clips[k].id, s[k] - s[a]);
                    let move_to = |an: &mut u32, off: &mut u32| {
                        if *an == old {
                            (*an, *off) = (new, *off + rel);
                        }
                    };
                    self.overs.iter_mut().for_each(|o| move_to(&mut o.anchor, &mut o.off));
                    self.titles.iter_mut().for_each(|o| move_to(&mut o.anchor, &mut o.off));
                    self.sounds.iter_mut().for_each(|o| move_to(&mut o.anchor, &mut o.off));
                }
                self.clips.drain(a..b);
                self.insert(a, c)
            }
        }
    }

    /// Toglie l'intervallo `t0..t1`: `ripple` chiude il buco (estrai), altrimenti resta uno
    /// spazio vuoto (solleva).
    pub fn remove_range(&mut self, t0: u32, t1: u32, ripple: bool) {
        let t1 = t1.min(self.ms());
        if t1 <= t0 {
            return;
        }
        let a = self.cut(t0);
        let b = self.cut(t1);
        for _ in a..b {
            self.remove(a);
        }
        if !ripple {
            let mut g = Clip::new("gap", 0, t1 - t0);
            g.mute = true;
            self.insert(a, g);
        }
    }

    /// Clip composta: le clip `i..=j` (con ciò che vi è collegato) diventano una sequenza
    /// annidata `seq:<nome>`, e al loro posto resta una clip sola.
    pub fn compound(&mut self, i: usize, j: usize, name: &str) -> Result<usize, String> {
        if i > j || j >= self.clips.len() {
            return Err("intervallo di clip non valido / bad clip range".into());
        }
        let mut name = String::from(crate::mcp::field(name, "")?);
        if name.is_empty() {
            name = "Clip composta".into();
        }
        let base = name.clone();
        let mut k = 2;
        while self.seqs.iter().any(|s| s.0 == name) {
            name = format!("{base} {k}");
            k += 1;
        }
        let mut n = Project::new(&name);
        n.clips = self.clips.drain(i..=j).collect();
        n.clips[0].tr = 0;
        n.next = n.clips.iter().map(|c| c.id).max().unwrap_or(0) + 1;
        let inside = |a: u32| n.clips.iter().any(|c| c.id == a);
        let (ov, ti, so) = (core::mem::take(&mut self.overs), core::mem::take(&mut self.titles), core::mem::take(&mut self.sounds));
        let (a, b): (Vec<_>, Vec<_>) = ov.into_iter().partition(|o| inside(o.anchor));
        (n.overs, self.overs) = (a, b);
        let (a, b): (Vec<_>, Vec<_>) = ti.into_iter().partition(|o| inside(o.anchor));
        (n.titles, self.titles) = (a, b);
        let (a, b): (Vec<_>, Vec<_>) = so.into_iter().partition(|o| inside(o.anchor));
        (n.sounds, self.sounds) = (a, b);
        let len = n.ms();
        self.seqs.push((name.clone(), n));
        Ok(self.insert(i, Clip::new(&format!("seq:{name}"), 0, len)))
    }
    pub fn seq(&self, name: &str) -> Option<&Project> {
        self.seqs.iter().find(|s| s.0 == name).map(|s| &s.1)
    }

    /// Clip multicamera: gli angoli partono insieme; ritorna l'indice nella trama.
    pub fn multicam(&mut self, name: &str, angles: Vec<String>, len: u32) -> Result<usize, String> {
        if angles.len() < 2 {
            return Err("servono almeno due angoli / need two angles".into());
        }
        let mut c = Clip::new(&angles[0], 0, len.max(100));
        self.multicams.push((name.into(), angles));
        c.mc = self.multicams.len() as u8;
        Ok(self.push(c))
    }
    /// Taglia passando all'angolo `a` dall'istante `t` (come premere 1, 2, 3 nel visore angoli).
    pub fn switch(&mut self, t: u32, a: usize) -> Result<usize, String> {
        let (i, l) = self.at(t).ok_or("niente qui / nothing here")?;
        let mc = self.clips[i].mc;
        let src = (mc as usize).checked_sub(1).and_then(|k| self.multicams.get(k)).and_then(|m| m.1.get(a)).cloned().ok_or("non è una clip multicamera o angolo mancante / not a multicam angle")?;
        let j = if l < 100 { i } else { self.split(t)? };
        let c = &mut self.clips[j];
        (c.src, c.angle) = (src, a as u8);
        Ok(j)
    }

    /// Righe Pro del file (dopo quelle classiche).
    pub(super) fn pro_text(&self, o: &mut String) {
        for b in &self.bins {
            *o += &format!("bin\t{b}\n");
        }
        for a in &self.assets {
            *o += &a.line();
            *o += "\n";
        }
        for m in &self.markers {
            *o += &format!("marker\t{}\t{}\t{}\n", m.t, COLORS[m.color as usize].0, m.note);
        }
        for (t, f) in &self.tracks {
            *o += &format!("track\t{t}\t{f}\n");
        }
        for (n, a) in &self.multicams {
            *o += &format!("multicam\t{n}\t{}\n", a.join("\t"));
        }
        self.mixer.text(o);
        for (n, p) in &self.seqs {
            let t = p.to_text();
            *o += &format!("seq\t{n}\t{}\n{t}", t.lines().count());
        }
    }
    /// Una riga Pro; falso se la riga non è Pro.
    pub(super) fn pro_line(&mut self, f: &[&str]) -> Result<bool, String> {
        let bad = || format!("riga rotta / bad line: {}", f.join("\t"));
        match f[0] {
            "bin" => self.bins.push(f.get(1).ok_or_else(bad)?.to_string()),
            "asset" => {
                let a = self.asset_mut(f.get(1).ok_or_else(bad)?);
                for (k, v) in super::attrs(&f[2..]) {
                    a.set(k, v)?;
                }
            }
            "marker" => {
                let t = f.get(1).and_then(|x| x.parse().ok()).ok_or_else(bad)?;
                let c = pick(&COLORS.map(|c| (c.0, c.1)), f.get(2).ok_or_else(bad)?)?;
                self.marker(t, c, f.get(3).unwrap_or(&""));
            }
            "track" => self.tracks.push((f.get(1).ok_or_else(bad)?.to_string(), f.get(2).and_then(|x| x.parse().ok()).ok_or_else(bad)?)),
            "multicam" => self.multicams.push((f.get(1).ok_or_else(bad)?.to_string(), f[2..].iter().map(|s| s.to_string()).collect())),
            "bus" | "master" => self.mixer.line(f)?,
            _ => return Ok(false),
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn three() -> Project {
        let mut p = Project::new("t");
        for s in ["a", "b", "c"] {
            p.push(Clip::new(s, 1000, 3000));
        }
        p
    }

    #[test]
    fn keyframes_and_curves() {
        let k = parse_keys("opacity:0:0:linear,opacity:1000:100:ease,opacity:2000:0:hold,scale:0:150").unwrap();
        assert_eq!(value(&k, 0, 500), 50);
        assert_eq!(value(&k, 0, 1250), 84); // morbida: 0,156 → più di metà
        assert_eq!(value(&k, 0, 1500), 50);
        assert_eq!(value(&k, 0, 2500), 0);
        assert_eq!(value(&k, 3, 9999), 150);
        assert_eq!(value(&k, 1, 10), 0);
        assert_eq!(value(&[], 5, 10), 100);
        assert_eq!(parse_keys(&keys_text(&k)).unwrap(), k);
        assert!(parse_keys("boh:1:2").is_err());
    }

    #[test]
    fn timecode() {
        assert_eq!(tc(0), "00:00:00:00");
        assert_eq!(tc(3_725_480), "01:02:05:12");
        assert_eq!(parse_tc("01:02:05:12"), Some(3_725_480));
        assert_eq!(parse_tc("1012"), Some(10_480));
        assert_eq!(parse_tc("1:30"), Some(90_000));
        assert_eq!(parse_tc("12"), Some(480));
        assert_eq!(parse_tc("x"), None);
    }

    #[test]
    fn ripple_roll_slip_slide() {
        let mut p = three();
        p.title(4500, 500, 0, "su b", "");
        // ripple della fine di a: tutto dopo scorre
        p.ripple(0, true, -500, 0).unwrap();
        assert_eq!((p.clips[0].to, p.ms()), (2500, 5500));
        // ripple dell'inizio di b: il titolo resta sullo stesso fotogramma di b
        let t0 = p.abs(p.titles[0].anchor, p.titles[0].off);
        p.ripple(1, false, 300, 0).unwrap();
        assert_eq!(p.clips[1].from, 1300);
        assert_eq!(p.abs(p.titles[0].anchor, p.titles[0].off), t0 - 300);
        // roll: il taglio si sposta, la durata no
        let ms = p.ms();
        p.roll(2, 200, 0).unwrap();
        assert_eq!((p.clips[1].to, p.clips[2].from, p.ms()), (3200, 1200, ms));
        assert!(p.roll(2, 5000, 0).is_err());
        // slip: stessa durata e posizione, altra parte della sorgente
        p.slip(1, -800, 4000).unwrap();
        assert_eq!((p.clips[1].from, p.clips[1].to, p.ms()), (500, 2400, ms));
        p.slip(1, 9000, 4000).unwrap();
        assert_eq!(p.clips[1].to, 4000);
        // slide: la clip di mezzo scivola, le vicine compensano
        let s = p.starts();
        p.slide(1, 300, 0).unwrap();
        assert_eq!((p.starts()[1], p.ms()), (s[1] + 300, ms));
        assert!(p.slide(0, 10, 0).is_err());
    }

    #[test]
    fn three_and_four_point_edits() {
        assert_eq!(points(1000, Some(3000), 0, None, 9000), (1000, 3000, 100));
        assert_eq!(points(1000, None, 500, Some(2500), 9000), (1000, 3000, 100));
        assert_eq!(points(1000, Some(5000), 0, Some(2000), 9000), (1000, 5000, 200));
        assert_eq!(points(0, None, 0, None, 7000), (0, 7000, 100));
        // inserisci a metà di una clip: la divide e spinge il resto
        let mut p = three();
        let i = p.edit3(Clip::new("x", 0, 1000), 1000, How::Insert);
        assert_eq!((i, p.clips.len(), p.ms()), (1, 5, 7000));
        // sovrascrivi: la durata non cambia, il titolo sotto passa alla nuova clip
        let mut p = three();
        p.title(2500, 300, 0, "t", "");
        let i = p.edit3(Clip::new("x", 0, 1000), 2000, How::Overwrite);
        assert_eq!((p.clips[i].src.as_str(), p.ms(), p.starts()[i]), ("x", 6000, 2000));
        assert_eq!((p.titles[0].anchor, p.abs(p.titles[0].anchor, p.titles[0].off)), (p.clips[i].id, 2500));
        // oltre la fine: uno spazio vuoto e poi la clip
        let i = p.edit3(Clip::new("y", 0, 1000), 8000, How::Overwrite);
        assert_eq!((p.clips[i - 1].src.as_str(), p.starts()[i]), ("gap", 8000));
        // sostituisci: stessa durata e stessa transizione
        let mut p = three();
        p.clips[1].tr = 1;
        let i = p.edit3(Clip::new("z", 5000, 9000), 2500, How::Replace);
        assert_eq!((i, p.clips[1].from, p.clips[1].to, p.clips[1].tr, p.ms()), (1, 5000, 7000, 1, 6000));
        // accoda; estrai e solleva
        p.edit3(Clip::new("w", 0, 500), 0, How::Append);
        assert_eq!(p.ms(), 6500);
        p.remove_range(1000, 2000, true);
        assert_eq!(p.ms(), 5500);
        p.remove_range(1000, 2000, false);
        assert_eq!(p.ms(), 5500);
        assert!(p.clips.iter().any(|c| c.src == "gap"));
    }

    #[test]
    fn compound_multicam_and_text() {
        let mut p = three();
        assert!(p.switch(500, 1).is_err(), "una clip normale non ha angoli");
        p.title(2500, 300, 0, "dentro", "");
        p.title(4500, 300, 0, "fuori", "");
        let i = p.compound(0, 1, "Inizio").unwrap();
        assert_eq!((i, p.clips.len(), p.ms(), p.clips[0].src.as_str()), (0, 2, 6000, "seq:Inizio"));
        assert_eq!((p.titles.len(), p.seq("Inizio").unwrap().titles.len()), (1, 1));
        let j = p.multicam("Concerto", alloc::vec!["cam1".into(), "cam2".into(), "cam3".into()], 5000).unwrap();
        let t = p.starts()[j] + 2000;
        let k = p.switch(t, 2).unwrap();
        assert_eq!((p.clips[k].src.as_str(), p.clips[k].angle, p.clips[k].from), ("cam3", 2, 2000));
        p.marker(1200, 3, "bella");
        p.asset_mut("cam1").set("kw", "palco, notte").unwrap();
        p.asset_mut("cam1").set("fav", "1").unwrap();
        p.bins.push("Concerti".into());
        p.set_flag("V2", MUTE, true);
        p.set_flag("A1", SOLO, true);
        assert!(!p.audible("V2") && p.audible("A1") && !p.audible("A2") && p.audible("V1"));
        let mut k = parse_keys("opacity:0:0:ease,opacity:500:100").unwrap();
        set_key(&mut k, Keyf { p: 3, t: 200, v: 120, curve: 0 });
        p.clips[1].keys = k;
        // le identità delle clip si rinumerano, il testo resta lo stesso
        let q = Project::from_text(&p.to_text()).unwrap();
        assert_eq!(q.to_text(), p.to_text());
        assert_eq!((q.seqs, q.markers, q.assets, q.tracks), (p.seqs.clone(), p.markers.clone(), p.assets.clone(), p.tracks.clone()));
        assert_eq!(p.keywords(), ["notte", "palco"]);
    }
}
