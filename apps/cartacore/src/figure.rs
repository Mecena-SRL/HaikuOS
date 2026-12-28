//! Immagini nel testo, «come carattere» (Writer): U+F000+n è l'immagine `n` del documento. Scriverci
//! accanto, tagliarla, incollarla e annullare sono quelli del testo; l'elenco non si accorcia mai.
use super::*;

const PRIMA: u32 = 0xF000;

/// Un'immagine: il file JPEG, le misure vere e quanto è larga in punti al 100% (0: le sue).
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Immagine {
    pub jpg: Vec<u8>,
    pub w: u16,
    pub h: u16,
    pub largo: u16,
    /// Se è il grafico di una tabella: il tipo e i dati da cui è stato disegnato.
    pub grafico: Option<(u8, String)>,
}

pub fn figura(c: char) -> Option<usize> {
    (c as u32).checked_sub(PRIMA).filter(|&n| n < 256).map(|n| n as usize)
}

pub fn segno(n: usize) -> char {
    char::from_u32(PRIMA + n as u32).unwrap_or(' ')
}

/// Il posto di `i` nell'elenco, aggiunta se non c'è. None se è pieno.
pub fn metti(v: &mut Vec<Immagine>, i: &Immagine) -> Option<usize> {
    v.iter().position(|x| x == i).or_else(|| {
        (v.len() < 256).then(|| {
            v.push(i.clone());
            v.len() - 1
        })
    })
}

/// I segni di `lines` (immagini di `da`) detti coi numeri di `a`.
pub(crate) fn prendi(a: &mut Vec<Immagine>, da: &[Immagine], lines: &mut [String]) {
    for l in lines.iter_mut().filter(|l| l.chars().any(|c| figura(c).is_some())) {
        *l = l.chars().map(|c| figura(c).and_then(|n| da.get(n)).and_then(|i| metti(a, i)).map_or(c, segno)).collect();
    }
}

const B64: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub(crate) fn scrivi(s: &mut String, i: &Immagine) {
    s.push_str(&format!("{},{},{},", i.w, i.h, i.largo));
    for c in i.jpg.chunks(3) {
        let v = c.iter().fold(0u32, |a, &b| a << 8 | b as u32) << (8 * (3 - c.len()));
        for k in 0..=c.len() {
            s.push(B64[(v >> (18 - 6 * k) & 63) as usize] as char);
        }
    }
    if let Some((t, d)) = &i.grafico {
        s.push_str(&format!(",{t},"));
        s.extend(d.chars().map(|c| if c == '\n' { '\u{E402}' } else { c }));
    }
}

pub(crate) fn leggi(s: &str) -> Option<Immagine> {
    let mut p = s.splitn(6, ',');
    let (w, h, largo) = (p.next()?.parse().ok()?, p.next()?.parse().ok()?, p.next()?.parse().ok()?);
    let (mut jpg, mut v, mut n) = (Vec::new(), 0u32, 0);
    for c in p.next()?.bytes() {
        v = v << 6 | B64.iter().position(|&b| b == c)? as u32;
        n += 6;
        if n >= 8 {
            n -= 8;
            jpg.push((v >> n) as u8);
        }
    }
    let grafico = p.next().and_then(|t| t.parse().ok()).zip(p.next()).map(|(t, d)| (t, d.replace('\u{E402}', "\n")));
    Some(Immagine { jpg, w, h, largo, grafico })
}

impl Carta {
    /// Larghezza e altezza a video dell'immagine `n`: mai oltre il testo né la pagina.
    pub(crate) fn misure(&self, n: usize) -> Option<(i32, i32)> {
        let i = self.t.side.figure.get(n)?;
        let (pw, ph, mg) = self.page();
        let w = (if i.largo > 0 { i.largo } else { i.w } as i32 * self.zoom_now() / 100).min(pw - 2 * mg).max(8);
        let h = (w * i.h as i32 / i.w.max(1) as i32).max(1);
        let max = if self.paged() { ph - 2 * mg - 8 } else { i32::MAX / 8 };
        Some(if h > max { ((w * max / h).max(8), max) } else { (w, h) })
    }

    /// Un'immagine nuova dove sta il cursore, su una riga sua.
    pub fn inserisci_figura(&mut self, i: Immagine) -> bool {
        let Some(n) = metti(&mut self.t.side.figure, &i) else { return false };
        let prima = if self.t.sel().map_or(self.t.cur.col, |s| s.0.col) > 0 { "\n" } else { "" };
        self.t.type_str(&format!("{prima}{}\n", segno(n)));
        true
    }

    /// I grafici la cui tabella (quella sopra) ha numeri nuovi: (immagine, tipo, dati). Non mentre ci si scrive.
    pub fn grafici_da_rifare(&self) -> Vec<(usize, u8, String)> {
        let mut v = Vec::new();
        for r in 1..self.t.lines.len() {
            let Some(n) = self.t.lines[r].chars().next().and_then(figura) else { continue };
            let Some((tipo, erano)) = self.t.side.figure.get(n).and_then(|i| i.grafico.as_ref()) else { continue };
            let dentro = self.t.cur.row < r && (self.t.cur.row..r).all(|x| table::riga(&self.t.lines[x]));
            if !table::riga(&self.t.lines[r - 1]) || dentro {
                continue;
            }
            if let Some(ora) = self.dati(r - 1).filter(|d| d != erano) {
                v.push((n, *tipo, ora));
            }
        }
        v
    }

    /// Il grafico `n` ridisegnato.
    pub fn rifai_grafico(&mut self, n: usize, mut i: Immagine) {
        if let Some(era) = self.t.side.figure.get_mut(n) {
            i.largo = era.largo;
            *era = i;
            self.t.ver += 1;
        }
    }

    /// Sceglie l'immagine che sta in `p`.
    pub fn scegli_figura(&mut self, p: Pos) {
        self.t.focus = None;
        self.t.go(p, false);
        self.t.go(at(p.row, p.col + 1), true);
    }

    /// L'immagine `n` larga `w` punti a video.
    pub fn allarga(&mut self, n: usize, w: i32) {
        let z = self.zoom_now().max(1);
        if let Some(i) = self.t.side.figure.get_mut(n) {
            i.largo = (w * 100 / z).clamp(24, 640) as u16;
            self.key.0 = u32::MAX;
        }
    }
}
