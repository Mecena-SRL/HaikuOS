//! Il file del firmware di Realtek (`rtw8852b_fw-2.bin` e sorelle): un indice con un'immagine per ogni
//! versione della scheda, poi gli "elementi", cioè le tabelle di taratura della banda base, della
//! radio e delle potenze. Il file non si modifica: si legge, e l'immagine si spedisce alla scheda.
use crate::pwr::Power;

fn u32le(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}

/// Sezioni al massimo in un'immagine.
const MAX: usize = 10;

/// Un'immagine: intestazione da spedire per prima, poi le sezioni (indirizzate nel file).
pub struct Image<'f> {
    pub head: &'f [u8],
    sections: [&'f [u8]; MAX],
}

impl<'f> Image<'f> {
    /// Lungo quanto un pezzo di sezione in un pacchetto.
    pub const PART: usize = 2020;

    fn parse(b: &'f [u8]) -> Option<Self> {
        let n = (u32le(b, 24)? >> 8 & 0xff) as usize;
        let base = 32 + 16 * n;
        if n == 0 || n > MAX {
            return None;
        }
        let dynamic = u32le(b, 28)? >> 16 & 1 != 0;
        let mut at = if dynamic { (u32le(b, 12)? >> 16 & 0xff) as usize } else { base };
        if at < base {
            return None;
        }
        let mut sections = [&b[..0]; MAX];
        for (i, s) in sections[..n].iter_mut().enumerate() {
            let w1 = u32le(b, 32 + 16 * i + 4)?;
            // Le firme staccate per le schede bloccate non ci sono in questo file.
            if w1 >> 24 & 0xf == 9 && u32le(b, 32 + 16 * i + 8)? != 0 {
                return None;
            }
            let len = (w1 & 0xff_ffff) as usize + if w1 >> 28 & 1 != 0 { 8 } else { 0 };
            *s = b.get(at..at + len)?;
            at += len;
        }
        (at == b.len()).then_some(Image { head: &b[..base], sections })
    }

    /// Pezzi da spedire, nell'ordine.
    pub fn parts(&self) -> impl Iterator<Item = &'f [u8]> + '_ {
        self.sections.iter().flat_map(|s| s.chunks(Self::PART))
    }
}

/// Tabella di coppie registro, valore, con rami per modello di radio (`rfe`) e versione (`cv`).
#[derive(Clone, Copy, Default)]
pub struct Table<'f>(&'f [u8]);

impl Table<'_> {
    fn get(&self, i: usize) -> Option<(u32, u32)> {
        Some((u32le(self.0, 8 * i)?, u32le(self.0, 8 * i + 4)?))
    }

    /// Scorre le righe valide per questa scheda. Falso se la tabella non la prevede.
    pub fn walk(&self, rfe: u8, cv: u8, mut f: impl FnMut(u32, u32)) -> bool {
        let head = (0..).take_while(|&i| self.get(i).is_some_and(|r| r.0 >> 28 == 0xf)).count();
        let targets = || (0..head).filter_map(|i| self.get(i)).map(|r| r.0 & 0xfff_ffff);
        let exact = |rfe: u8, cv: u8| targets().find(|&t| t == (rfe as u32) << 16 | cv as u32);
        // A parità di versione vince l'ultima riga, come nel driver di Linux.
        let newest = |rfe: u8| targets().filter(|t| (t >> 16) as u8 == rfe).max_by_key(|t| *t as u8);
        let wanted = match head {
            0 => self.get(0).map(|r| r.0 & 0xfff_ffff),
            _ => exact(rfe, cv).or_else(|| exact(rfe, 0xff)).or_else(|| newest(rfe)).or_else(|| newest(0xff)),
        };
        let Some(wanted) = wanted else { return false };
        let (mut target, mut on, mut found) = (0, true, false);
        for i in head.. {
            let Some((a, v)) = self.get(i) else { break };
            match a >> 28 {
                8 | 9 => target = a & 0xfff_ffff,
                4 if found => on = false,
                4 => (on, found) = (target == wanted, target == wanted),
                0xa if !found => return false,
                0xa => on = false,
                0xb => (on, found) = (true, false),
                _ if on => f(a, v),
                _ => {}
            }
        }
        true
    }
}

/// Correzioni della potenza con la temperatura: 30 passi per banda, percorso e verso.
#[derive(Clone, Copy, Default)]
pub struct Track<'f>(&'f [u8]);

impl Track<'_> {
    /// Tabelle in giù e in su del percorso `path` per il canale `ch`.
    pub fn delta(&self, path: usize, ch: u8) -> crate::cal::Delta {
        // Righe: 5G B-, B+, A-, A+ (tre bande ciascuna), poi 2.4G negli stessi quattro.
        let base = if ch <= 14 {
            12 + (1 - path) * 2
        } else {
            (1 - path) * 6 + match ch { ..=64 => 0, ..=144 => 1, _ => 2 }
        };
        let step = if ch <= 14 { 1 } else { 3 };
        let mut d = [[0i8; 30]; 2];
        for (i, t) in d.iter_mut().enumerate() {
            let row = self.0.get((base + i * step) * 30..).unwrap_or(&[]);
            for (x, b) in t.iter_mut().zip(row) {
                *x = *b as i8;
            }
        }
        d
    }
}

pub struct File<'f> {
    data: &'f [u8],
    elements: usize,
    pub bb: Table<'f>,
    pub gain: Table<'f>,
    /// La seconda manca nel file della scheda a un percorso solo.
    pub radio: [Table<'f>; 2],
    pub nctl: Table<'f>,
    pub track: Track<'f>,
}

impl<'f> File<'f> {
    pub fn parse(data: &'f [u8]) -> Option<Self> {
        // Indice: firma 0xff, quante immagini, poi 16 byte per ognuna.
        if *data.first()? != 0xff {
            return None;
        }
        let n = *data.get(1)? as usize;
        let mut end = 16 + 16 * n;
        for i in 0..n {
            let (size, shift) = Self::place(data, i)?;
            end = end.max(shift.checked_add(size)?);
        }
        let none = Table(&[]);
        let mut f = File { data, elements: end, bb: none, gain: none, radio: [none; 2], nctl: none, track: Track(&[]) };
        let (mut bb, mut gain, mut a, mut b, mut nctl, mut track) = (none, none, none, none, none, Track(&[]));
        f.each(|id, info, body| match id {
            2 => bb = Table(body),
            3 => gain = Table(body),
            4 => a = Table(body),
            5 => b = Table(body),
            8 => nctl = Table(body),
            // Dodici righe a 5 GHz e otto a 2.4 GHz; sulla RTL8851BE prima ce ne sono sedici a 6 GHz.
            18 if info[..4] == [0xf0, 0xff, 0, 0] => track = Track(body),
            18 if info[..4] == [0xff, 0xff, 0, 0] => track = Track(body.get(16 * 30..).unwrap_or(&[])),
            _ => {}
        });
        (f.bb, f.gain, f.radio, f.nctl, f.track) = (bb, gain, [a, b], nctl, track);
        let full = [bb, gain, a, nctl].iter().all(|t| !t.0.is_empty()) && track.0.len() == 600;
        full.then_some(f)
    }

    fn place(data: &[u8], i: usize) -> Option<(usize, usize)> {
        let at = 16 + 16 * i;
        Some((u32le(data, at + 8)? as usize, u32le(data, at + 4)? as usize))
    }

    /// L'immagine per la versione `cv` della scheda: la sua, o la più vicina che la precede.
    pub fn image(&self, cv: u8) -> Option<Image<'f>> {
        let best = (0..self.data[1] as usize)
            .filter(|&i| {
                let e = &self.data[16 + 16 * i..];
                e[1] == 5 && e[0] <= cv && e[2] == 0
            })
            .max_by_key(|&i| self.data[16 + 16 * i])?;
        let (size, shift) = Self::place(self.data, best)?;
        Image::parse(self.data.get(shift..shift + size)?)
    }

    /// Passa in rassegna gli elementi: tipo, 8 byte propri del tipo, contenuto.
    fn each(&self, mut f: impl FnMut(u32, &'f [u8], &'f [u8])) {
        let mut at = self.elements.next_multiple_of(16);
        while let (Some(id), Some(size)) = (u32le(self.data, at), u32le(self.data, at + 4)) {
            let Some(body) = self.data.get(at + 32..at + 32 + size as usize) else { return };
            f(id, &self.data[at + 24..at + 32], body);
            at = (at + 32 + size as usize).next_multiple_of(16);
        }
    }

    /// Potenze per il modello di radio `rfe` e il paese `country`.
    pub fn power(&self, rfe: u8, country: [u8; 2], paths: usize) -> Power {
        Power::read(|f| self.each(|a, b, c| f(a, b, c)), rfe, country, paths)
    }
}
