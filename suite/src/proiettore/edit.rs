//! Montaggio non distruttivo di Proiettore, come «Modifica» di QuickTime: taglia (Trim),
//! dividi clip, elimina, riordina, aggiungi clip in fondo, ruota e capovolgi. Le sorgenti non
//! si toccano mai: si cambia solo l'elenco delle clip. Con annulla e ripeti illimitati.
use alloc::string::String;
use alloc::vec::Vec;
use alloc::{format, vec};
use prisma::image::ops;
use prisma::Image;

/// Un pezzo di sorgente: da `from` a `to` ms del file `src` (indice in `Edit::sources`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clip {
    pub src: usize,
    pub from: u32,
    pub to: u32,
}

impl Clip {
    pub fn ms(&self) -> u32 {
        self.to - self.from
    }
}

/// Stato annullabile: clip, rotazione e riflessi.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
struct Snap {
    clips: Vec<Clip>,
    turns: u8,
    flip_h: bool,
    flip_v: bool,
}

/// Il montaggio: sorgenti (percorso e durata), clip in ordine e trasformazione dell'immagine.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Edit {
    pub sources: Vec<(String, u32)>,
    pub clips: Vec<Clip>,
    /// Quarti di giro in senso orario, 0..=3.
    pub turns: u8,
    pub flip_h: bool,
    pub flip_v: bool,
    undo: Vec<Snap>,
    redo: Vec<Snap>,
}

/// Quanti passi di annulla si tengono.
const HISTORY: usize = 200;

impl Edit {
    /// Montaggio di una sola clip: il file intero.
    pub fn new(path: &str, ms: u32) -> Edit {
        Edit { sources: vec![(path.into(), ms)], clips: vec![Clip { src: 0, from: 0, to: ms }], ..Default::default() }
    }

    /// Durata totale in ms.
    pub fn ms(&self) -> u32 {
        self.clips.iter().map(Clip::ms).sum()
    }

    /// Istante d'inizio della clip `i` nel montaggio.
    pub fn start(&self, i: usize) -> u32 {
        self.clips.iter().take(i).map(Clip::ms).sum()
    }

    /// Clip che copre l'istante `t` e il tempo nella sorgente. A `t` = fine, l'ultimo istante.
    pub fn locate(&self, t: u32) -> Option<(usize, u32)> {
        let mut at = 0;
        for (i, c) in self.clips.iter().enumerate() {
            if t < at + c.ms() {
                return Some((i, c.from + (t - at)));
            }
            at += c.ms();
        }
        self.clips.len().checked_sub(1).map(|i| (i, self.clips[i].to))
    }

    /// Istante del montaggio che corrisponde al tempo `src_ms` della clip `i`.
    pub fn timeline(&self, i: usize, src_ms: u32) -> u32 {
        let c = &self.clips[i];
        self.start(i) + src_ms.clamp(c.from, c.to) - c.from
    }

    /// Montaggio diverso dall'originale (un file intero, senza trasformazioni).
    pub fn edited(&self) -> bool {
        self.turns != 0 || self.flip_h || self.flip_v || self.clips.len() != 1 || self.clips[0].from != 0 || self.clips[0].to != self.sources[0].1
    }

    /// C'è da ruotare o capovolgere l'immagine.
    pub fn transformed(&self) -> bool {
        self.turns % 4 != 0 || self.flip_h || self.flip_v
    }

    fn snap(&self) -> Snap {
        Snap { clips: self.clips.clone(), turns: self.turns, flip_h: self.flip_h, flip_v: self.flip_v }
    }

    fn restore(&mut self, s: Snap) {
        (self.clips, self.turns, self.flip_h, self.flip_v) = (s.clips, s.turns, s.flip_h, s.flip_v);
    }

    /// Prepara una modifica: ricorda lo stato di prima e scorda il «ripeti».
    fn push(&mut self) {
        let s = self.snap();
        self.undo.push(s);
        if self.undo.len() > HISTORY {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    pub fn undo(&mut self) -> bool {
        match self.undo.pop() {
            Some(s) => {
                let now = self.snap();
                self.redo.push(now);
                self.restore(s);
                true
            }
            None => false,
        }
    }
    pub fn redo(&mut self) -> bool {
        match self.redo.pop() {
            Some(s) => {
                let now = self.snap();
                self.undo.push(now);
                self.restore(s);
                true
            }
            None => false,
        }
    }

    /// Taglia (Trim): tiene solo il tratto da `a` a `b` ms del montaggio, le clip
    /// intere dentro e le due ai bordi accorciate.
    pub fn trim(&mut self, a: u32, b: u32) -> Result<(), String> {
        let total = self.ms();
        let (a, b) = (a.min(total), b.min(total));
        if b <= a {
            return Err("intervallo vuoto / empty range".into());
        }
        if a == 0 && b == total {
            return Ok(());
        }
        self.push();
        let (mut at, mut out) = (0, Vec::new());
        for c in &self.clips {
            let (s, e) = (at, at + c.ms());
            at = e;
            let (x, y) = (a.max(s), b.min(e));
            if y > x {
                out.push(Clip { src: c.src, from: c.from + (x - s), to: c.from + (y - s) });
            }
        }
        self.clips = out;
        Ok(())
    }

    /// Dividi clip: spezza in due la clip che copre `t`. Falso se `t` cade già su un taglio.
    pub fn split(&mut self, t: u32) -> bool {
        let Some((i, src)) = self.locate(t) else { return false };
        let c = self.clips[i];
        if src <= c.from || src >= c.to || t >= self.ms() {
            return false;
        }
        self.push();
        self.clips[i].to = src;
        self.clips.insert(i + 1, Clip { src: c.src, from: src, to: c.to });
        true
    }

    /// Elimina la clip `i` (almeno una resta).
    pub fn delete(&mut self, i: usize) -> Result<(), String> {
        if i >= self.clips.len() {
            return Err(format!("nessuna clip {i} / no clip {i}"));
        }
        if self.clips.len() == 1 {
            return Err("deve restare almeno una clip / at least one clip must remain".into());
        }
        self.push();
        self.clips.remove(i);
        Ok(())
    }

    /// Sposta la clip `i` al posto `to`.
    pub fn move_clip(&mut self, i: usize, to: usize) -> Result<(), String> {
        if i >= self.clips.len() || to >= self.clips.len() {
            return Err("clip inesistente / no such clip".into());
        }
        if i != to {
            self.push();
            let c = self.clips.remove(i);
            self.clips.insert(to, c);
        }
        Ok(())
    }

    /// Aggiungi clip in fondo: un altro file, intero. Torna l'indice della sorgente.
    pub fn append(&mut self, path: &str, ms: u32) -> usize {
        self.push();
        let src = match self.sources.iter().position(|(p, m)| p == path && *m == ms) {
            Some(i) => i,
            None => {
                self.sources.push((path.into(), ms));
                self.sources.len() - 1
            }
        };
        self.clips.push(Clip { src, from: 0, to: ms });
        src
    }

    /// Ruota di un quarto di giro (orario o antiorario).
    pub fn rotate(&mut self, clockwise: bool) {
        self.push();
        self.turns = if clockwise { (self.turns + 1) % 4 } else { (self.turns + 3) % 4 };
    }
    pub fn flip_horizontal(&mut self) {
        self.push();
        self.flip_h = !self.flip_h;
    }
    pub fn flip_vertical(&mut self) {
        self.push();
        self.flip_v = !self.flip_v;
    }

    /// Torna al file intero, senza trasformazioni.
    pub fn reset(&mut self) {
        if self.edited() {
            self.push();
            self.clips = vec![Clip { src: 0, from: 0, to: self.sources[0].1 }];
            (self.turns, self.flip_h, self.flip_v) = (0, false, false);
        }
    }

    /// Dimensioni dell'immagine dopo la rotazione.
    pub fn size(&self, w: u32, h: u32) -> (u32, u32) {
        if self.turns % 2 == 1 { (h, w) } else { (w, h) }
    }

    /// Applica riflessi e rotazione a un fotogramma (prima i riflessi, poi i quarti di giro).
    pub fn apply(&self, img: &Image) -> Image {
        let mut o = img.clone();
        if self.flip_h {
            ops::flip_h(&mut o);
        }
        if self.flip_v {
            ops::flip_v(&mut o);
        }
        match self.turns % 4 {
            1 => ops::rotate90(&o),
            2 => {
                ops::rotate180(&mut o);
                o
            }
            3 => ops::rotate270(&o),
            _ => o,
        }
    }

    /// Il montaggio come testo (`proiettore 1`), per salvarlo accanto al filmato.
    pub fn to_text(&self) -> String {
        let mut o = String::from("proiettore 1\n");
        for (p, ms) in &self.sources {
            o += &format!("src\t{p}\t{ms}\n");
        }
        for c in &self.clips {
            o += &format!("clip\t{}\t{}\t{}\n", c.src, c.from, c.to);
        }
        o + &format!("turns\t{}\nflip\t{}\t{}\n", self.turns, self.flip_h as u8, self.flip_v as u8)
    }

    pub fn from_text(t: &str) -> Result<Edit, String> {
        let mut lines = t.lines();
        if lines.next() != Some("proiettore 1") {
            return Err("non è un montaggio di Proiettore / not a Proiettore edit".into());
        }
        let mut e = Edit::default();
        let num = |s: Option<&str>| s.and_then(|x| x.parse::<u32>().ok()).ok_or_else(|| String::from("numero non valido / bad number"));
        for l in lines {
            let mut f = l.split('\t');
            match f.next() {
                Some("src") => {
                    let p = f.next().ok_or("manca il percorso / missing path")?;
                    e.sources.push((p.into(), num(f.next())?));
                }
                Some("clip") => {
                    let c = Clip { src: num(f.next())? as usize, from: num(f.next())?, to: num(f.next())? };
                    if c.src >= e.sources.len() || c.to <= c.from {
                        return Err("clip non valida / invalid clip".into());
                    }
                    e.clips.push(c);
                }
                Some("turns") => e.turns = (num(f.next())? % 4) as u8,
                Some("flip") => (e.flip_h, e.flip_v) = (num(f.next())? != 0, num(f.next())? != 0),
                _ => {}
            }
        }
        if e.clips.is_empty() {
            return Err("nessuna clip / no clips".into());
        }
        Ok(e)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clips(e: &Edit) -> Vec<(usize, u32, u32)> {
        e.clips.iter().map(|c| (c.src, c.from, c.to)).collect()
    }

    #[test]
    fn trim_split_delete_undo() {
        let mut e = Edit::new("/a.mkv", 10_000);
        assert_eq!((e.ms(), e.edited()), (10_000, false));
        assert!(e.split(4000));
        assert!(!e.split(4000), "già su un taglio");
        assert!(!e.split(0) && !e.split(10_000));
        assert_eq!(clips(&e), [(0, 0, 4000), (0, 4000, 10_000)]);
        // taglia da 2 s a 7 s: la prima clip perde l'inizio, la seconda la fine
        e.trim(2000, 7000).unwrap();
        assert_eq!(clips(&e), [(0, 2000, 4000), (0, 4000, 7000)]);
        assert_eq!(e.ms(), 5000);
        assert_eq!(e.locate(1999), Some((0, 3999)));
        assert_eq!(e.locate(2000), Some((1, 4000)));
        assert_eq!(e.locate(5000), Some((1, 7000)), "alla fine, l'ultimo istante");
        assert_eq!(e.timeline(1, 5000), 3000);
        e.delete(0).unwrap();
        assert!(e.delete(0).is_err(), "ne resta una");
        assert_eq!(clips(&e), [(0, 4000, 7000)]);
        assert!(e.trim(5, 5).is_err());
        // annulla fino all'inizio e ripeti
        while e.undo() {}
        assert_eq!(clips(&e), [(0, 0, 10_000)]);
        assert!(!e.edited());
        assert!(e.redo() && e.redo());
        assert_eq!(e.clips.len(), 2);
    }

    #[test]
    fn append_move_rotate_text() {
        let mut e = Edit::new("/a.mkv", 3000);
        assert_eq!(e.append("/b.mkv", 2000), 1);
        assert_eq!(e.append("/b.mkv", 2000), 1, "la stessa sorgente");
        assert_eq!(e.sources.len(), 2);
        assert_eq!(e.ms(), 7000);
        e.move_clip(2, 0).unwrap();
        assert_eq!(clips(&e)[0], (1, 0, 2000));
        assert!(e.move_clip(0, 9).is_err());
        e.rotate(true);
        e.rotate(true);
        e.rotate(false);
        e.flip_horizontal();
        assert_eq!((e.turns, e.flip_h, e.size(1920, 1080)), (1, true, (1080, 1920)));
        let back = Edit::from_text(&e.to_text()).unwrap();
        assert_eq!((back.sources.clone(), back.clips.clone(), back.turns, back.flip_h), (e.sources.clone(), e.clips.clone(), 1, true));
        assert!(Edit::from_text("moviola 2").is_err());
        assert!(Edit::from_text("proiettore 1\nsrc\t/a\t10\nclip\t3\t0\t5\n").is_err());
        e.reset();
        assert!(!e.edited());
        assert!(e.undo(), "anche il ripristino si annulla");
        assert!(e.edited());
    }

    #[test]
    fn transform_pixels() {
        // 2×1: rosso, blu
        let img = Image { w: 2, h: 1, px: vec![0xFFFF0000, 0xFF0000FF] };
        let mut e = Edit::new("/a", 1000);
        assert_eq!(e.apply(&img), img);
        e.flip_horizontal();
        assert_eq!(e.apply(&img).px, [0xFF0000FF, 0xFFFF0000]);
        e.flip_horizontal();
        e.rotate(true);
        let r = e.apply(&img);
        assert_eq!((r.w, r.h), (1, 2));
        assert_eq!(r.px, [0xFFFF0000, 0xFF0000FF], "in senso orario il rosso resta in alto");
        e.rotate(true);
        assert_eq!(e.apply(&img).px, [0xFF0000FF, 0xFFFF0000]);
        e.rotate(true);
        e.flip_vertical();
        assert_eq!((e.apply(&img).w, e.transformed()), (1, true));
    }
}
