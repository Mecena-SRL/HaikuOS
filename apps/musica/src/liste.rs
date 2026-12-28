//! Le playlist: «Preferiti», «In coda» (quel che suonerà, da riordinare) e quelle con un nome, salvate
//! nel file «liste» (`=nome`, poi una riga `titolo⇥album` per brano). M3U: lo scrive e lo legge il
//! sistema, che conosce i percorsi (`File` op 23 e 24).
use super::*;

pub const FAV: u8 = 0;
pub const CODA: u8 = 1;
/// La riga «Nuova playlist».
pub const NUOVA: u8 = 255;
/// Quante playlist con un nome, e quante righe di brani in tutto.
const LISTE: usize = 16;
const RIGHE: usize = 4096;
const FILE: &[u8] = b"liste";

#[derive(Clone, Copy)]
pub struct Liste {
    pub nomi: [[u8; 48]; LISTE],
    /// Lunghezza del nome: 0 = posto libero.
    pub lun: [u8; LISTE],
    /// (lista, brano) in ordine: fra le righe della stessa lista vale l'ordine dell'array.
    pub righe: [(u8, u16); RIGHE],
    pub n: usize,
}

pub static mut L: Liste = Liste { nomi: [[0; 48]; LISTE], lun: [0; LISTE], righe: [(0, 0); RIGHE], n: 0 };

pub fn l() -> &'static mut Liste {
    // SAFETY: un solo thread per app.
    unsafe { &mut *core::ptr::addr_of_mut!(L) }
}

impl Liste {
    pub fn nome(&self, k: usize) -> &[u8] {
        &self.nomi[k][..self.lun[k] as usize]
    }
    pub fn conta(&self, k: usize) -> usize {
        self.righe[..self.n].iter().filter(|r| r.0 as usize == k).count()
    }
    pub fn libera(&self) -> Option<usize> {
        self.lun.iter().position(|&n| n == 0)
    }
    pub fn chiama(&mut self, k: usize, nome: &[u8]) {
        let mut n = nome.len().min(48);
        while n < nome.len() && nome[n] & 0xC0 == 0x80 {
            n -= 1;
        }
        self.nomi[k][..n].copy_from_slice(&nome[..n]);
        self.lun[k] = n as u8;
    }
    pub fn aggiungi(&mut self, k: usize, brano: u16) {
        if self.n < RIGHE {
            self.righe[self.n] = (k as u8, brano);
            self.n += 1;
        }
    }
    /// Il posto nell'array della riga `i` della lista `k`.
    fn posto(&self, k: usize, i: usize) -> Option<usize> {
        self.righe[..self.n].iter().enumerate().filter(|r| r.1 .0 as usize == k).nth(i).map(|r| r.0)
    }
    pub fn togli(&mut self, k: usize, i: usize) {
        if let Some(p) = self.posto(k, i) {
            self.righe.copy_within(p + 1..self.n, p);
            self.n -= 1;
        }
    }
    pub fn scambia(&mut self, k: usize, i: usize, j: usize) {
        if let (Some(a), Some(b)) = (self.posto(k, i), self.posto(k, j)) {
            self.righe.swap(a, b);
        }
    }
    pub fn elimina(&mut self, k: usize) {
        let mut n = 0;
        for i in 0..self.n {
            if self.righe[i].0 as usize != k {
                self.righe[n] = self.righe[i];
                n += 1;
            }
        }
        (self.n, self.lun[k]) = (n, 0);
    }

    /// Scrive il file a pezzi (l'ultima eliminata, `via`, non c'è più).
    pub fn salva(&self, via: Option<usize>, d: &mut Cmds, reply: &mut [u8; 16]) {
        let mut b = [0u8; 3000];
        let (mut n, mut off) = (0, 0u32);
        let mut riga = |d: &mut Cmds, pezzi: &[&[u8]], n: &mut usize, b: &mut [u8; 3000]| {
            if *n + pezzi.iter().map(|p| p.len()).sum::<usize>() + 1 > b.len() {
                d.file(true, FILE, off, &b[..*n], reply);
                d.file_wait(reply);
                (off, *n) = (off + *n as u32, 0);
            }
            for p in pezzi.iter().copied().chain([&b"\n"[..]]) {
                b[*n..*n + p.len()].copy_from_slice(p);
                *n += p.len();
            }
        };
        for k in (0..LISTE).filter(|&k| self.lun[k] > 0 && Some(k) != via) {
            riga(d, &[b"=", self.nome(k)], &mut n, &mut b);
            for r in self.righe[..self.n].iter().filter(|r| r.0 as usize == k) {
                let t = &tracks()[r.1 as usize];
                riga(d, &[b"-", txt(t.title), b"\t", txt(t.album)], &mut n, &mut b);
            }
        }
        d.file(true, FILE, off, &b[..n], reply);
        d.file_wait(reply);
    }

    /// Rilegge il file; `brani` = quanti ce ne sono in raccolta.
    pub fn leggi(&mut self, brani: usize, d: &mut Cmds, reply: &mut [u8; 16]) {
        (self.n, self.lun) = (0, [0; LISTE]);
        let (mut off, mut k) = (0u32, None);
        loop {
            d.file(false, FILE, off, &[], reply);
            let Some(len) = d.file_wait(reply) else { return };
            let Some(fine) = d.b[..len].iter().rposition(|&c| c == b'\n') else { return };
            for riga in d.b[..fine].split(|&c| c == b'\n') {
                match riga.split_first() {
                    Some((b'=', nome)) if !nome.is_empty() => {
                        k = self.libera();
                        if let Some(k) = k {
                            self.chiama(k, nome);
                        }
                    }
                    Some((b'-', r)) => {
                        let mut p = r.split(|&c| c == b'\t');
                        let (t, al) = (p.next().unwrap_or(b""), p.next().unwrap_or(b""));
                        let i = tracks()[..brani].iter().position(|x| txt(x.title) == t && txt(x.album) == al);
                        if let (Some(k), Some(i)) = (k, i) {
                            self.aggiungi(k, i as u16);
                        }
                    }
                    _ => {}
                }
            }
            off += fine as u32 + 1;
        }
    }
}
