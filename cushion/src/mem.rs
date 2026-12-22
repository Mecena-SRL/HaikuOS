//! Memoria di un processo Linux: zone (`mmap`, `brk`, stack) e pagine vere solo dove servono. Le pagine
//! dei file si dividono fra i processi e si copiano alla prima scrittura, come dopo una `fork`.
use crate::{EACCES, EFAULT, EINVAL, ENOMEM};
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::rc::Rc;
use alloc::vec::Vec;
use core::cell::{Cell, RefCell};

pub const PAGE: u64 = 4096;
pub const R: u8 = 1;
pub const W: u8 = 2;
pub const X: u8 = 4;
/// Spazio di un programma: metà bassa degli indirizzi, tranne i primi 64 KB (un puntatore nullo deve fallire).
pub const LOW: u64 = 1 << 16;
pub const HIGH: u64 = 1 << 47;
/// Sotto qui si scelgono i posti liberi: fra 512 GB e 1 TB, lontano dai programmi a indirizzo fisso.
pub const TOP: u64 = 1 << 40;
/// Pagine vere al massimo, se chi avvia non dice altro (256 MB).
pub const MAX_PAGES: usize = 65536;

/// `Cell`: mentre la guardiamo può cambiarla un programma, o più d'uno (`Zone`).
#[derive(Clone)]
#[repr(C, align(4096))]
pub struct Frame(pub Cell<[u8; PAGE as usize]>);

/// Pagina vera: 4 KB allineati, senza niente attorno, così il sistema può prenderli da una riserva apposta.
#[derive(Clone)]
pub struct Page(pub Box<Frame>);

impl Page {
    pub fn zero() -> Rc<Page> {
        Self::new([0; PAGE as usize])
    }
    pub fn new(b: [u8; PAGE as usize]) -> Rc<Page> {
        Rc::new(Page(Box::new(Frame(Cell::new(b)))))
    }
    /// Copia di `p`, se la memoria c'è.
    pub fn prova(p: &Page) -> Option<Rc<Page>> {
        // `Box` non sa dire di no: prima si prova con chi sa.
        let mut v: Vec<Frame> = Vec::new();
        v.try_reserve_exact(1).ok()?;
        drop(core::hint::black_box(v));
        Some(Rc::new(p.clone()))
    }
    /// Copia da o verso la pagina, dal punto `o`: `b` deve starci.
    pub fn read(&self, o: usize, b: &mut [u8]) {
        let c: &Cell<[u8]> = &self.0 .0;
        let c = &c.as_slice_of_cells()[o..o + b.len()];
        b.iter_mut().zip(c).for_each(|(d, s)| *d = s.get());
    }
    pub fn write(&self, o: usize, b: &[u8]) {
        let c: &Cell<[u8]> = &self.0 .0;
        b.iter().zip(&c.as_slice_of_cells()[o..o + b.len()]).for_each(|(s, d)| d.set(*s));
    }
}

/// Memoria che più programmi vedono insieme: le sue pagine, che nascono quando servono.
#[derive(Default)]
pub struct Zone(RefCell<BTreeMap<u64, Rc<Page>>>);

#[derive(Clone, Copy)]
struct Area {
    end: u64,
    prot: u8,
    /// File da cui nascono le pagine che mancano, e quanto togliere all'indirizzo per avere il punto nel file.
    file: Option<(u64, u64)>,
    /// Parte di una `Zone`: scriverci non fa una copia.
    shared: bool,
}

#[derive(Clone, Default)]
pub struct Mem {
    /// Inizio della zona e fino a dove arriva. Mai sovrapposte.
    areas: BTreeMap<u64, Area>,
    pages: BTreeMap<u64, Rc<Page>>,
    /// Le zone in comune: dove cominciano, e da che punto.
    zones: BTreeMap<u64, (Rc<Zone>, u64)>,
    /// Indirizzi la cui pagina va rimessa nelle tabelle della CPU (`Machine::map`).
    pub dirty: Vec<u64>,
    /// Pagine che si vedono anche altrove (`twin`).
    twins: Vec<(u64, u64)>,
    pub brk: (u64, u64),
    /// Dove sta la pagina dell'ora (`Session::clock`), se c'è.
    pub vdso: u64,
    /// Fine dello stack; sotto `top` vanno le zone nuove.
    pub stack: u64,
    pub top: u64,
    /// Pagine vere al massimo.
    pub max: usize,
    /// Indirizzo che una chiamata ha toccato e che va letto da un file (vedi `LATER`).
    pub want: u64,
}

/// Risposta interna: la pagina sta in un file non ancora letto. Chi ha i file la carica e ripete la chiamata.
pub const LATER: i64 = 1 << 32;

pub fn up(a: u64) -> Option<u64> {
    Some(a.checked_add(PAGE - 1)? & !(PAGE - 1))
}

impl Mem {
    /// Taglia in due la zona che attraversa `at`.
    fn cut(&mut self, at: u64) {
        if let Some((_, a)) = self.areas.range_mut(..at).next_back().filter(|(_, a)| a.end > at) {
            let right = *a;
            a.end = at;
            self.areas.insert(at, right);
        }
    }

    fn span(a: u64, len: u64) -> Result<(u64, u64), i64> {
        let e = up(len).and_then(|l| a.checked_add(l)).ok_or(EINVAL)?;
        if a % PAGE != 0 || len == 0 { Err(EINVAL) } else if a < LOW || e > HIGH { Err(ENOMEM) } else { Ok((a, e)) }
    }

    /// Mai scrivibile ed eseguibile insieme (W^X).
    pub fn prot(p: u64) -> Result<u8, i64> {
        let p = p as u8 & 7;
        if p & (W | X) == W | X { Err(EACCES) } else { Ok(p) }
    }

    pub fn unmap(&mut self, a: u64, len: u64) -> Result<(), i64> {
        let (s, e) = Self::span(a, len)?;
        self.cut(s);
        self.cut(e);
        let gone: Vec<u64> = self.areas.range(s..e).map(|x| *x.0).collect();
        gone.iter().for_each(|k| _ = (self.areas.remove(k), self.zones.remove(k)));
        let gone = self.mapped_in(s, e);
        gone.iter().for_each(|k| drop(self.pages.remove(k)));
        self.dirty.extend(gone);
        Ok(())
    }

    /// Zona nuova ad `a`, al posto di quello che c'era.
    pub fn map(&mut self, a: u64, len: u64, prot: u8) -> Result<(), i64> {
        self.unmap(a, len)?;
        let (s, e) = Self::span(a, len)?;
        self.areas.insert(s, Area { end: e, prot, file: None, shared: false });
        Ok(())
    }

    /// Posto libero per `len` byte, dall'alto in giù sotto `top`.
    pub fn free(&self, len: u64, top: u64) -> Result<u64, i64> {
        let len = up(len).filter(|&l| l > 0 && l < HIGH - LOW).ok_or(ENOMEM)?;
        let mut hi = top;
        for (&s, a) in self.areas.range(..top).rev() {
            if hi >= a.end && hi - a.end >= len {
                break;
            }
            hi = hi.min(s);
        }
        hi.checked_sub(len).filter(|&a| a >= LOW).ok_or(ENOMEM)
    }

    /// Vero se `[a, a+len)` è tutto libero.
    pub fn is_free(&self, a: u64, len: u64) -> bool {
        Self::span(a, len).is_ok_and(|(s, e)| self.areas.range(..e).next_back().is_none_or(|(_, x)| x.end <= s))
    }

    pub fn protect(&mut self, a: u64, len: u64, prot: u8) -> Result<(), i64> {
        let (s, e) = Self::span(a, len)?;
        self.cut(s);
        self.cut(e);
        let mut at = s;
        for (&k, x) in self.areas.range_mut(s..e) {
            if k != at {
                return Err(ENOMEM);
            }
            (x.prot, at) = (prot, x.end);
        }
        if at != e {
            return Err(ENOMEM);
        }
        self.dirty.extend(self.pages.range(s..e).map(|x| *x.0));
        Ok(())
    }

    fn area(&self, a: u64) -> Option<Area> {
        self.areas.range(..=a).next_back().map(|x| *x.1).filter(|x| a < x.end)
    }

    /// Le pagine di `[a, a+len)` che mancano si leggeranno da `file`, dal punto `off`.
    pub fn back(&mut self, a: u64, file: u64, off: u64) {
        if let Some(x) = self.areas.get_mut(&a) {
            x.file = Some((file, a.wrapping_sub(off)));
        }
    }

    /// La zona nata adesso ad `a` è un pezzo di `z`, dal punto `off`.
    pub fn share(&mut self, a: u64, z: Rc<Zone>, off: u64) {
        if let Some(x) = self.areas.get_mut(&a) {
            x.shared = true;
            self.zones.insert(a, (z, off));
        }
    }

    /// File e punto da cui leggere la pagina `a`, se manca ancora.
    pub fn file(&self, a: u64) -> Option<(u64, u64)> {
        let (f, d) = self.area(a)?.file?;
        (!self.pages.contains_key(&a)).then(|| (f, a.wrapping_sub(d)))
    }

    /// Qualche zona aspetta ancora pagine di `file`.
    pub fn holds(&self, file: u64) -> bool {
        self.areas.values().any(|a| a.file.is_some_and(|f| f.0 == file))
    }

    /// Mette una pagina già pronta (di un file) in una zona.
    pub fn put(&mut self, a: u64, p: Rc<Page>) -> Result<(), i64> {
        if self.pages.len() >= self.max {
            return Err(ENOMEM);
        }
        self.pages.insert(a, p);
        self.dirty.push(a);
        Ok(())
    }

    /// In `a` si vede la stessa pagina di `b`. Alla prossima scrittura in `b` quella di `a` va via, e si chiede di nuovo.
    pub fn twin(&mut self, a: u64, b: u64) -> bool {
        let Some(p) = self.pages.get(&b).cloned() else { return false };
        self.dirty.push(b);
        self.twins.retain(|t| *t != (b, a));
        self.twins.push((b, a));
        self.put(a, p).is_ok()
    }

    /// La pagina di `a`, se la zona permette `need`; nata adesso se mancava. Per scrivere dev'essere sua.
    fn page(&mut self, a: u64, need: u8) -> Result<&mut Rc<Page>, i64> {
        let a = a & !(PAGE - 1);
        let Some(area) = self.area(a).filter(|x| x.prot & need == need) else { return Err(EFAULT) };
        if !self.pages.contains_key(&a) {
            if self.file(a).is_some() {
                self.want = a;
                return Err(LATER);
            }
            let page = match self.zones.range(..=a).next_back().filter(|_| area.shared) {
                Some((s, (z, off))) => z.0.borrow_mut().entry(a - s + off).or_insert_with(Page::zero).clone(),
                None => Page::zero(),
            };
            self.put(a, page)?;
        }
        if need & W != 0 && !self.twins.is_empty() {
            let old = self.pages.get(&a).cloned();
            for t in self.twins.extract_if(.., |t| t.0 == a) {
                if self.pages.get(&t.1).zip(old.as_ref()).is_some_and(|(x, y)| Rc::ptr_eq(x, y)) {
                    self.pages.remove(&t.1);
                    self.dirty.push(t.1);
                }
            }
        }
        let p = self.pages.get_mut(&a).ok_or(EFAULT)?;
        if need & W != 0 && !area.shared && Rc::strong_count(p) > 1 {
            *p = Rc::new((**p).clone());
            self.dirty.push(a);
        }
        Ok(p)
    }

    /// Scrive in una pagina che il programma può solo leggere: la tiene aggiornata il sistema.
    pub fn poke(&mut self, a: u64, b: &[u8]) {
        let (at, o) = (a & !(PAGE - 1), (a % PAGE) as usize);
        if self.page(at, R).is_err() {
            return;
        }
        if let Some(p) = self.pages.get(&at).filter(|p| Rc::strong_count(p) == 1 && o + b.len() <= PAGE as usize) {
            p.write(o, b);
        }
    }

    /// Guasto di pagina del programma: vero se ora l'accesso può riuscire.
    pub fn fault(&mut self, a: u64, need: u8) -> bool {
        let a = a & !(PAGE - 1);
        // La pagina c'era, ma la CPU non lo sapeva ancora: le si dicono anche le vicine.
        let area = self.area(a);
        let had = self.pages.get(&a).is_some_and(|p| need & W == 0 || Rc::strong_count(p) == 1 || area.is_some_and(|x| x.shared));
        let ok = self.page(a, need).is_ok();
        // Un indirizzo che non è di nessuno (anche fuori dallo spazio dei programmi) non tocca le tabelle.
        if !ok {
            return false;
        }
        self.dirty.push(a);
        if let (true, Some(x)) = (had, self.area(a)) {
            let from = a & !(16 * PAGE - 1);
            self.dirty.extend(self.pages.range(from..x.end.min(from + 16 * PAGE)).map(|x| *x.0));
        }
        // Chi riempie la memoria in fila avrà bisogno anche delle prossime: un guasto solo per tutte.
        if need & W != 0 && self.pages.contains_key(&a.wrapping_sub(PAGE)) {
            let end = self.area(a).filter(|x| x.file.is_none() && !x.shared).map_or(a, |x| x.end.min(a + 16 * PAGE));
            for b in (a + PAGE..end).step_by(PAGE as usize) {
                if self.pages.contains_key(&b) || self.put(b, Page::zero()).is_err() {
                    break;
                }
            }
        }
        ok
    }

    /// Cosa va nelle tabelle della CPU per la pagina `a`: scrivibile solo se è di questo processo solo.
    pub fn entry(&self, a: u64) -> Option<(&Page, u8)> {
        let (p, x) = (self.pages.get(&a)?, self.area(a)?);
        (x.prot != 0).then(|| (&**p, if Rc::strong_count(p) > 1 && !x.shared { x.prot & !W } else { x.prot }))
    }

    /// Copia per `fork`: stesse pagine, divise finché nessuno scrive. Il padre perde solo il permesso di scriverle; il
    /// figlio, che spesso fa subito `exec`, le ritrova un guasto alla volta.
    pub fn fork(&mut self) -> Mem {
        let w: Vec<(u64, u64)> = self.areas.iter().filter(|a| a.1.prot & W != 0).map(|a| (*a.0, a.1.end)).collect();
        w.into_iter().for_each(|(s, e)| self.dirty.extend(self.pages.range(s..e).map(|x| *x.0)));
        Mem { dirty: Vec::new(), ..self.clone() }
    }

    pub fn read(&mut self, mut a: u64, mut out: &mut [u8]) -> Result<(), i64> {
        while !out.is_empty() {
            let o = (a % PAGE) as usize;
            let n = out.len().min(PAGE as usize - o);
            self.page(a, R)?.read(o, &mut out[..n]);
            (a, out) = (a.checked_add(n as u64).ok_or(EFAULT)?, &mut out[n..]);
        }
        Ok(())
    }

    pub fn write(&mut self, mut a: u64, mut b: &[u8]) -> Result<(), i64> {
        while !b.is_empty() {
            let o = (a % PAGE) as usize;
            let n = b.len().min(PAGE as usize - o);
            // `page` con W dà una pagina con un solo padrone, o in comune apposta.
            self.page(a, W)?.write(o, &b[..n]);
            (a, b) = (a.checked_add(n as u64).ok_or(EFAULT)?, &b[n..]);
        }
        Ok(())
    }

    /// `n` byte da `a`, al massimo 16 MB alla volta.
    pub fn get(&mut self, a: u64, n: u64) -> Result<Vec<u8>, i64> {
        if n > 4 * crate::CHUNK {
            return Err(EINVAL);
        }
        // Prima si controlla che la memoria ci sia, poi si alloca la copia.
        let mut v = Vec::new();
        let mut at = a;
        while (at - a) < n {
            let k = (n - (at - a)).min(PAGE - at % PAGE);
            let s = v.len();
            v.resize(s + k as usize, 0);
            self.read(at, &mut v[s..])?;
            at = at.checked_add(k).ok_or(EFAULT)?;
        }
        Ok(v)
    }

    pub fn u64(&mut self, a: u64) -> Result<u64, i64> {
        let mut b = [0; 8];
        self.read(a, &mut b)?;
        Ok(u64::from_le_bytes(b))
    }

    pub fn u32(&mut self, a: u64) -> Result<u32, i64> {
        let mut b = [0; 4];
        self.read(a, &mut b)?;
        Ok(u32::from_le_bytes(b))
    }

    /// Testo fino allo zero, al massimo `max` byte.
    pub fn cstr(&mut self, a: u64, max: usize) -> Result<Vec<u8>, i64> {
        let mut v = Vec::new();
        let mut at = a;
        while v.len() < max {
            let o = (at % PAGE) as usize;
            let p: &Cell<[u8]> = &self.page(at, R)?.0 .0;
            for c in &p.as_slice_of_cells()[o..] {
                match c.get() {
                    0 => return Ok(v),
                    c => v.push(c),
                }
            }
            at = (at | (PAGE - 1)) + 1;
        }
        Err(crate::ENAMETOOLONG)
    }

    /// Fine dell'heap: 0 (o un valore non ammesso) dice quella di adesso.
    pub fn set_brk(&mut self, to: u64) -> u64 {
        let (base, now) = self.brk;
        let (Some(old), Some(new)) = (up(now), up(to)) else { return now };
        if to < base || to > HIGH {
            return now;
        }
        if new < old && self.unmap(new, old - new).is_err() {
            return now;
        }
        if new > old {
            if !self.is_free(old, new - old) {
                return now;
            }
            // L'heap resta una zona sola, se si può.
            match self.areas.range_mut(..old).next_back().filter(|(s, a)| **s >= base && a.end == old && a.prot == R | W && a.file.is_none()) {
                Some((_, a)) => a.end = new,
                None => _ = self.areas.insert(old, Area { end: new, prot: R | W, file: None, shared: false }),
            }
        }
        self.brk.1 = to;
        to
    }

    /// `mremap`: accorcia, allunga sul posto o sposta (con le pagine) una zona.
    pub fn remap(&mut self, a: u64, old: u64, new: u64, flags: u64, to: u64) -> Result<u64, i64> {
        let (s, e) = Self::span(a, old)?;
        let len = up(new).filter(|&l| l > 0).ok_or(EINVAL)?;
        let prot = self.area(s).ok_or(EFAULT)?.prot;
        if flags & 2 == 0 {
            if len <= e - s {
                if len < e - s {
                    self.unmap(s + len, e - s - len)?;
                }
                return Ok(a);
            }
            if self.is_free(e, len - (e - s)) && self.area(s).is_some_and(|x| x.file.is_none()) {
                self.map(e, len - (e - s), prot)?;
                return Ok(a);
            }
        }
        if flags & 1 == 0 {
            return Err(ENOMEM);
        }
        let to = if flags & 2 != 0 { to } else { self.free(len, self.top)? };
        if to < e && s < to.saturating_add(len) {
            return Err(EINVAL);
        }
        let file = self.area(s).and_then(|x| x.file);
        self.map(to, len, prot)?;
        if let Some((f, d)) = file {
            self.back(to, f, s.wrapping_sub(d));
        }
        let moved: Vec<(u64, Rc<Page>)> = self.pages.range(s..e.min(s + len)).map(|(k, p)| (*k, p.clone())).collect();
        self.unmap(s, e - s)?;
        moved.into_iter().try_for_each(|(k, p)| self.put(k - s + to, p))?;
        Ok(to)
    }

    /// Butta il contenuto (`MADV_DONTNEED`): al prossimo uso ci sono zeri.
    pub fn discard(&mut self, a: u64, len: u64) -> Result<(), i64> {
        let (s, e) = Self::span(a, len)?;
        let gone = self.mapped_in(s, e);
        gone.iter().for_each(|k| drop(self.pages.remove(k)));
        self.dirty.extend(gone);
        Ok(())
    }

    /// Pagine di `[a, a+len)` che aspettano ancora il loro file.
    pub fn missing(&self, a: u64, len: u64) -> Vec<u64> {
        let e = a.saturating_add(len);
        let all = self.areas.iter().filter(|(s, x)| x.file.is_some() && **s < e && x.end > a);
        all.flat_map(|(&s, x)| (s.max(a)..x.end.min(e)).step_by(PAGE as usize)).filter(|&b| self.file(b).is_some()).collect()
    }

    fn mapped_in(&self, s: u64, e: u64) -> Vec<u64> {
        self.pages.range(s..e).map(|x| *x.0).collect()
    }

    /// Le pagine vere di `[s, e)`.
    pub fn pages_in(&self, s: u64, e: u64) -> impl Iterator<Item = (u64, &Rc<Page>)> {
        self.pages.range(s..e).map(|x| (*x.0, x.1))
    }

    /// Indirizzi con una pagina vera.
    pub fn mapped(&self) -> Vec<u64> {
        self.mapped_in(0, u64::MAX)
    }

    /// Zone: inizio, fine, permessi.
    pub fn list(&self) -> impl Iterator<Item = (u64, u64, u8)> + '_ {
        self.areas.iter().map(|(&s, a)| (s, a.end, a.prot))
    }

    /// Pagine vere in uso.
    pub fn used(&self) -> usize {
        self.pages.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un indirizzo che il kernel non può mettere nelle tabelle non ci deve arrivare: è un errore del programma.
    #[test]
    fn fuori_dallo_spazio() {
        let mut m = Mem::default();
        assert!(!m.fault(1 << 63, R) && !m.fault(0x10, R) && m.dirty.is_empty());
    }
}
