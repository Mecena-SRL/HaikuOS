//! La ROM della scheda, per due cose che sa solo lei: il programma che comanda la ventola finché nessuno ne
//! mette un altro, e i valori che smorzano gli sbalzi di corrente del motore di calcolo. Formati da nouveau
//! (Linux, `nvkm/subdev/bios`, `devinit/gm200.c`, `gr/gm107.c`; Copyright 2012-2014 Red Hat Inc., licenza MIT).

use alloc::vec::Vec;

/// La finestra sulla ROM fra i registri.
const MAX: usize = 1 << 20;

/// Il programma della ventola: la parte aperta, quella protetta e i dati, ognuna col suo posto, e da dove
/// comincia.
pub struct Fan {
    pub parts: [(usize, Vec<u8>); 3],
    pub entry: u32,
}

pub struct Rom {
    b: Vec<u8>,
    /// Byte della prima immagine, e dove comincia quella che ne continua gli indirizzi; zero = non c'è.
    first: usize,
    more: usize,
}

fn num(b: &[u8]) -> usize {
    b.iter().rev().fold(0, |v, b| v << 8 | *b as usize)
}

impl Rom {
    /// `r` legge una parola della ROM, a byte dal suo inizio.
    pub fn read(r: impl Fn(usize) -> u32) -> Option<Rom> {
        // Davanti alle immagini può esserci un'intestazione, che dice dove cominciano.
        let skip = match (r(0), r(4)) {
            (0x4947_564e, v) if matches!(v >> 8 & 0xff, 1 | 2) => r((v >> 16 & 0x7ffc) as usize + 4) as usize,
            (0x4947_564e, _) => return None,
            _ => 0,
        };
        let mut rom = Rom { b: Vec::new(), first: 0, more: 0 };
        let load = |b: &mut Vec<u8>, to: usize| (b.len()..to.min(MAX.saturating_sub(skip))).step_by(4).for_each(|i| b.extend(r(skip + i).to_le_bytes()));
        let mut at = 0;
        loop {
            load(&mut rom.b, at + PAGE);
            let Some((size, kind, last)) = rom.image(at).filter(|i| i.0 > 0) else { break };
            load(&mut rom.b, at + size);
            if at == 0 {
                rom.first = size;
            } else if kind == 0xe0 && rom.more == 0 {
                rom.more = at;
            }
            at += size;
            if last {
                break;
            }
        }
        (rom.first > 0).then_some(rom)
    }

    /// L'immagine che comincia a `at`: quanto è lunga, di che tipo è, se è l'ultima.
    fn image(&self, at: usize) -> Option<(usize, usize, bool)> {
        let get = |at: usize, n: usize| self.b.get(at..at + n).map(num);
        let about = at + get(at + 0x18, 2)?;
        let known = matches!(get(at, 2)?, 0xaa55 | 0xbb77 | 0x4e56) && matches!(get(about, 4)?, 0x5249_4350 | 0x5349_4752 | 0x5344_504e);
        let (size, kind, last) = (get(about + 0x10, 2)? * 512, get(about + 0x14, 1)?, get(about + 0x15, 1)? >> 7 == 1);
        // NVIDIA può correggere misura e fine con un pezzo suo, subito dopo.
        let own = (about + get(about + 0xa, 2)?).next_multiple_of(16);
        let i = match get(own, 4)? {
            _ if kind == 0x70 => (size, kind, true),
            0x4544_504e => (get(own + 8, 2)? * 512, kind, get(own + 0xa, 1)? >> 7 == 1),
            _ => (size, kind, last),
        };
        known.then_some(i)
    }

    /// `n` byte a un indirizzo della ROM.
    fn get(&self, at: usize, n: usize) -> Option<&[u8]> {
        let at = if at >= self.first && self.more > 0 { at - self.first + self.more } else { at };
        self.b.get(at..at.checked_add(n)?)
    }

    fn num(&self, at: usize, n: usize) -> Option<usize> {
        self.get(at, n).map(num)
    }

    /// Dove sta la tabella che la voce `id` dell'indice nomina al suo byte `skip`.
    fn table(&self, id: u8, skip: usize) -> Option<usize> {
        let head = self.b.windows(5).position(|w| w == b"\xff\xb8BIT")?;
        let step = self.num(head + 9, 1)?;
        let e = (0..self.num(head + 10, 1)?).map(|i| head + 12 + i * step).find(|&e| self.num(e, 1) == Some(id as usize))?;
        let good = self.num(e + 1, 1)? == 2 && self.num(e + 2, 2)? >= skip + 4;
        self.num(self.num(e + 4, 2)? + skip, 4).filter(|&t| good && t > 0)
    }

    pub fn fan(&self) -> Option<Fan> {
        let t = self.table(b'p', 0)?;
        let (head, step, n) = (self.num(t + 1, 1)?, self.num(t + 2, 1)?, self.num(t + 3, 1)?);
        let e = (0..n).map(|i| t + head + i * step).find(|&e| self.num(e, 1) == Some(1) && self.num(e + 2, 4) > Some(0))?;
        let d = self.num(e + 2, 4)?;
        let w = |i| self.num(d + i, 4);
        let (body, start, open) = (d + 0x30, w(0x10)? + w(0x18)?, w(0x1c)?.checked_sub(w(0x18)?)?);
        let part = |to: usize, at: usize, n: usize| Some((to, self.get(at, n)?.to_vec()));
        let parts = [part(start, body, open)?, part(start + open, body + open, w(0x20)?)?, part(w(0x28)?, body + w(0x24)?, w(0x2c)?)?];
        Some(Fan { parts, entry: w(8)? as u32 })
    }

    /// I registri che smorzano gli sbalzi, e i loro valori, in ordine.
    pub fn calm(&self) -> Vec<(u32, u32)> {
        const AT: [(u32, u32); 5] = [(0x41_9ed8, 0x41_9ee0), (0x41_9ad0, 0x41_9ad4), (0x41_9ae0, 0x41_9ae4), (0x41_9af0, 0x41_9af4), (0x41_9af8, 0x41_9afc)];
        let read = || {
            let t = self.table(b'P', 0x60).filter(|&t| self.num(t, 1) == Some(0x10))?;
            let (head, n, more) = (self.num(t + 1, 1)?, self.num(t + 2, 1)?, self.num(t + 3, 1)?);
            let v = |i: usize| self.num(t + head + 4 * i, 4).map(|v| v as u32);
            let mut list = Vec::new();
            for (i, (how, what)) in AT.into_iter().enumerate().take(n) {
                list.push((how, v(i)?));
                for k in n..n + more {
                    list.push((what, v(k)?));
                }
            }
            Some(list)
        };
        read().unwrap_or_default()
    }
}

/// Quanto si legge di un'immagine per sapere com'è fatta.
const PAGE: usize = 4096;
