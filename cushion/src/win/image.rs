//! Un programma o una libreria in memoria. Le pagine nascono dal file quando servono, con gli indirizzi già corretti per il posto
//! in cui sta, e sono le stesse per tutti i processi che la tengono lì: si copiano alla prima scrittura (`mem.rs`).
use crate::sys::le;
use crate::mem::{Mem, Page, PAGE};
use crate::{World, ENOEXEC, ENOMEM};
use alloc::collections::BTreeMap;
use alloc::rc::{Rc, Weak};
use alloc::vec::Vec;
use core::cell::RefCell;

/// Quelle che qualcuno tiene ancora.
pub type Pool = Rc<RefCell<Vec<Weak<Image>>>>;
/// Correzioni al massimo: Chrome ne ha 2 MB.
const MOVES: u64 = 64 << 20;

/// Da dove si leggono i byte.
#[derive(Clone, Copy)]
pub enum Src {
    File(u64),
    Own(&'static [u8]),
}

impl Src {
    pub fn size(self, w: &World) -> u64 {
        match self {
            Src::File(f) => w.files.stat(f).map_or(0, |s| s.size),
            Src::Own(b) => b.len() as u64,
        }
    }
    /// Quello che manca resta com'è.
    pub fn read(self, w: &World, at: u64, to: &mut [u8]) {
        match self {
            Src::File(f) => _ = w.files.read(f, at, to),
            Src::Own(b) => b.iter().skip(at as usize).zip(to).for_each(|(s, d)| *d = *s),
        }
    }
    /// Il file, o un numero che nessun file ha.
    pub fn id(self) -> u64 {
        match self {
            Src::File(f) => f,
            Src::Own(_) => u64::MAX,
        }
    }
    fn same(self, o: Src) -> bool {
        match (self, o) {
            (Src::File(a), Src::File(b)) => a == b,
            (Src::Own(a), Src::Own(b)) => core::ptr::eq(a, b),
            _ => false,
        }
    }
}

pub struct Image {
    src: Src,
    pub base: u64,
    pub len: u64,
    /// Quanto è lontana dal posto per cui è stata scritta.
    by: u64,
    /// I pezzi che stanno nel file: posto, lunghezza, punto nel file.
    parts: Vec<(u64, u64, u64)>,
    /// Le correzioni, e dove cominciano e quante sono quelle di ogni pagina, in ordine.
    fixes: Vec<u8>,
    moves: Vec<(u32, u32, u32)>,
    pages: RefCell<BTreeMap<u64, Rc<Page>>>,
}

impl Image {
    /// `relocs`: dove stanno le correzioni, e quanti byte sono.
    pub fn new(w: &World, src: Src, (base, len, want): (u64, u64, u64), parts: Vec<(u64, u64, u64)>, relocs: (u64, u64)) -> Result<Image, i64> {
        let mut i = Image { src, base, len, by: base.wrapping_sub(want), parts, fixes: Vec::new(), moves: Vec::new(), pages: RefCell::default() };
        if i.by == 0 {
            return Ok(i);
        }
        if relocs.1 > MOVES || relocs.0 + relocs.1 > len {
            return Err(ENOEXEC);
        }
        i.fixes.try_reserve_exact(relocs.1 as usize).map_err(|_| ENOMEM)?;
        i.fixes.resize(relocs.1 as usize, 0);
        let mut b = core::mem::take(&mut i.fixes);
        i.raw(w, relocs.0 as i64, &mut b);
        let mut at = 0;
        while at + 8 <= b.len() {
            let (page, size) = (le(&b, at, 4), le(&b, at + 4, 4) as usize);
            if size < 8 || at + size > b.len() || page % PAGE != 0 || b[at + 8..at + size].chunks_exact(2).any(|e| !matches!(e[1] >> 4, 0 | 3 | 10)) {
                return Err(ENOEXEC);
            }
            i.moves.push((page as u32, at as u32 + 8, size as u32 - 8));
            at += size;
        }
        i.moves.sort_unstable();
        i.fixes = b;
        Ok(i)
    }

    /// La stessa, se qualcuno la tiene già in un posto che anche qui è libero.
    pub fn found(pool: &Pool, src: Src, mem: &Mem) -> Option<Rc<Image>> {
        pool.borrow().iter().filter_map(Weak::upgrade).find(|i| i.src.same(src) && mem.is_free(i.base, i.len))
    }

    /// I byte da `at` in poi come stanno nel file; dove non c'è niente non tocca.
    fn raw(&self, w: &World, at: i64, to: &mut [u8]) {
        for &(va, n, off) in &self.parts {
            let (s, e) = (at.max(va as i64), (at + to.len() as i64).min((va + n) as i64));
            if s < e {
                self.src.read(w, off + (s as u64 - va), &mut to[(s - at) as usize..(e - at) as usize]);
            }
        }
    }

    /// La pagina ad `at`, se nel file ce n'è un pezzo.
    fn page(&self, w: &World, at: u64) -> Option<Rc<Page>> {
        if let Some(p) = self.pages.borrow().get(&at) {
            return Some(p.clone());
        }
        self.parts.iter().find(|p| p.0 < at + PAGE && at < p.0 + p.1)?;
        // Un indirizzo può stare a cavallo di due pagine: se ne guardano 8 byte in più da ogni parte.
        let mut b = [0u8; PAGE as usize + 16];
        self.raw(w, at as i64 - 8, &mut b);
        let from = self.moves.partition_point(|m| m.0 as u64 + PAGE < at);
        for &(page, s, n) in self.moves[from..].iter().take_while(|m| m.0 as u64 <= at) {
            for e in self.fixes[s as usize..(s + n) as usize].chunks_exact(2).filter(|e| e[1] >> 4 != 0) {
                // 10: un indirizzo di 8 byte; 3, di 4.
                let l = if e[1] >> 4 == 3 { 4 } else { 8 };
                let o = (page as u64 + (le(e, 0, 2) & 0xFFF) + 8).saturating_sub(at) as usize;
                if o > 0 {
                    let v = le(&b, o, l).wrapping_add(self.by);
                    b[o..o + l].copy_from_slice(&v.to_le_bytes()[..l]);
                }
            }
        }
        let p = Page::zero();
        p.write(0, &b[8..8 + PAGE as usize]);
        self.pages.borrow_mut().insert(at, p.clone());
        Some(p)
    }

    /// Mette in `mem` la pagina che manca ad `a`, e quelle vicine che stanno nel file. Falso se lì non c'è un'immagine.
    pub fn bring(w: &World, mem: &mut Mem, a: u64) -> bool {
        let a = a & !(PAGE - 1);
        let Some(i) = mem.image(a).cloned() else { return false };
        let near = a & !(16 * PAGE - 1);
        for b in (near.max(i.base)..(near + 16 * PAGE).min(i.base + i.len)).step_by(PAGE as usize) {
            if mem.file(b).is_some() {
                match i.page(w, b - i.base) {
                    Some(p) => mem.put_common(b, p),
                    None if b == a => _ = mem.put(b, Page::zero()),
                    None => {}
                }
            }
        }
        true
    }

    /// Mette in `mem` tutte le pagine di `[a, a+n)`, per chi le legge senza passare da un guasto.
    pub fn touch(w: &World, mem: &mut Mem, a: u64, n: u64) {
        let mut b = a & !(PAGE - 1);
        while b < a.saturating_add(n) {
            if mem.file(b).is_some() {
                Self::bring(w, mem, b);
            }
            b += PAGE;
        }
    }

    pub fn pages(&self) -> usize {
        self.pages.borrow().len()
    }
    /// Butta quelle che adesso non usa nessuno.
    pub fn trim(&self) {
        self.pages.borrow_mut().retain(|_, p| Rc::strong_count(p) > 1);
    }
}
