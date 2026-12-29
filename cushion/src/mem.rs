//! Memoria di un processo Linux: zone (`mmap`, `brk`, stack) e pagine vere solo dove servono. Le pagine
//! dei file si dividono fra i processi e si copiano alla prima scrittura, come dopo una `fork`.
use crate::win::image::Image;
use crate::{EFAULT, EINVAL, ENOMEM};
use alloc::boxed::Box;
use alloc::collections::{BTreeMap, BTreeSet};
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

/// Memoria che più programmi vedono insieme, o un file che tengono in memoria: le sue pagine, che nascono quando servono.
#[derive(Default)]
pub struct Zone {
    pages: RefCell<BTreeMap<u64, Rc<Page>>>,
    /// Le pagine che adesso si eseguono: nessuno può scriverle. Le altre si scrivono, e non si eseguono.
    code: RefCell<BTreeSet<u64>>,
    /// Qualcuno ha potuto scriverci.
    pub wrote: Cell<bool>,
}

impl Zone {
    pub fn page(&self, k: u64) -> Option<Rc<Page>> {
        self.pages.borrow().get(&k).cloned()
    }
    /// La pagina `k`, fatta adesso se manca.
    pub fn born(&self, k: u64, new: impl FnOnce() -> Rc<Page>) -> Rc<Page> {
        self.pages.borrow_mut().entry(k).or_insert_with(new).clone()
    }
    /// Le pagine da `k` in poi.
    pub fn from(&self, k: u64) -> Vec<(u64, Rc<Page>)> {
        self.pages.borrow().range(k..).map(|(k, p)| (*k, p.clone())).collect()
    }
}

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
    /// I programmi e le librerie di Windows, da dove cominciano; e quante delle loro pagine sono ancora in comune con gli altri.
    images: BTreeMap<u64, Rc<Image>>,
    common: usize,
    /// Indirizzi la cui pagina va rimessa nelle tabelle della CPU (`Machine::map`).
    pub dirty: Vec<u64>,
    /// Pagine di zone scrivibili ed eseguibili che adesso si eseguono: le altre adesso si scrivono (`entry`).
    code: BTreeSet<u64>,
    /// Pagina in comune che l'ultimo guasto ha fatto passare da scrivibile a eseguibile, o viceversa (`stale`).
    pub flip: Option<(Rc<Zone>, u64)>,
    pub brk: (u64, u64),
    /// Dove sta la pagina dell'ora (`Session::clock`), se c'è.
    pub vdso: u64,
    /// Fine dello stack; sotto `top` vanno le zone nuove.
    pub stack: u64,
    pub top: u64,
    /// I posti liberi cominciano a un multiplo di questo, se non è zero.
    pub grain: u64,
    /// Pagine vere al massimo.
    pub max: usize,
    /// Risposte per pagine ancora da leggere da un file: ci vanno appena arrivano.
    pub late: Vec<(u64, Vec<u8>)>,
    /// Indirizzo che una chiamata ha toccato e che va letto da un file (vedi `LATER`).
    pub want: u64,
    /// Il tavolo di un programma a 32 bit (`compat.rs`), da `HIGH` in su: pagine nostre, che lui non può nominare. E quanto è pieno.
    desk: Vec<Rc<Page>>,
    laid: u64,
    /// La pagina delle istruzioni fatte da un'altra parte (`Session::aside`), se c'è.
    aside: u64,
    /// Quello che si può leggere si può eseguire: così era per i programmi che non dicono niente della loro pila.
    pub loose: bool,
}

/// Risposta interna: la pagina sta in un file non ancora letto. Chi ha i file la carica e ripete la chiamata.
pub const LATER: i64 = 1 << 32;

pub fn up(a: u64) -> Option<u64> {
    Some(a.checked_add(PAGE - 1)? & !(PAGE - 1))
}

impl Mem {
    /// Da qui in poi è di un programma a 32 bit.
    pub fn shrink(&mut self) {
        self.desk = alloc::vec![Page::zero()];
    }

    /// Quanto è lungo un `long` del programma.
    pub fn long(&self) -> u64 {
        if self.desk.is_empty() { 8 } else { 4 }
    }

    /// `n` numeri lunghi quanto un suo `long`: puntatori e misure.
    pub fn nums(&mut self, a: u64, n: u64) -> Result<Vec<u64>, i64> {
        let l = self.long() as usize;
        Ok(self.get(a, n * l as u64)?.chunks(l).map(|c| crate::sys::le(c, 0, l)).collect())
    }

    /// Un puntatore scritto ad `a`.
    pub fn ptr(&mut self, a: u64) -> Result<u64, i64> {
        Ok(self.nums(a, 1)?[0])
    }

    /// Sul tavolo, dopo quello che c'è già: a che indirizzo. `clear` lo libera, a ogni chiamata.
    pub fn lay(&mut self, b: &[u8]) -> u64 {
        let at = self.laid;
        self.laid = (at + b.len() as u64).next_multiple_of(8);
        while (self.desk.len() as u64) < self.laid.div_ceil(PAGE) {
            self.desk.push(Page::zero());
        }
        let _ = self.write(HIGH + at, b);
        HIGH + at
    }

    pub fn clear(&mut self) {
        self.laid = 0;
        self.desk.truncate(1);
    }

    /// I permessi veri di una zona chiesta con `prot`: chi scrive o esegue legge anche.
    pub fn wants(&self, prot: u64) -> u64 {
        let p = prot & 7 | (prot & 6 != 0) as u64;
        if self.loose && p != 0 { p | X as u64 } else { p }
    }

    /// Taglia in due la zona che attraversa `at`.
    fn cut(&mut self, at: u64) {
        if let Some((_, a)) = self.areas.range_mut(..at).next_back().filter(|(_, a)| a.end > at) {
            let right = *a;
            a.end = at;
            self.areas.insert(at, right);
            if let Some((z, k)) = self.zone(at).map(|(z, k)| (z.clone(), k)) {
                self.zones.insert(at, (z, k));
            }
        }
    }

    fn span(a: u64, len: u64) -> Result<(u64, u64), i64> {
        let e = up(len).and_then(|l| a.checked_add(l)).ok_or(EINVAL)?;
        if a % PAGE != 0 || len == 0 { Err(EINVAL) } else if a < LOW || e > HIGH { Err(ENOMEM) } else { Ok((a, e)) }
    }

    pub fn unmap(&mut self, a: u64, len: u64) -> Result<(), i64> {
        let (s, e) = Self::span(a, len)?;
        self.cut(s);
        self.cut(e);
        self.discard(a, len)?;
        let gone: Vec<u64> = self.areas.range(s..e).map(|x| *x.0).collect();
        gone.iter().for_each(|k| _ = (self.areas.remove(k), self.zones.remove(k)));
        self.images.retain(|_, i| i.base < s || i.base + i.len > e);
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
        let under = |hi: u64| hi.checked_sub(len).map_or(0, |a| a & !(self.grain.max(PAGE) - 1));
        let mut hi = top;
        for (&s, a) in self.areas.range(..top).rev() {
            if under(hi) >= a.end {
                break;
            }
            hi = hi.min(s);
        }
        Some(under(hi)).filter(|&a| a >= LOW).ok_or(ENOMEM)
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

    /// La zona nata adesso ad `i.base` è l'immagine `i` del file `file`.
    pub fn show(&mut self, i: Rc<Image>, file: u64) {
        self.back(i.base, file, 0);
        self.images.insert(i.base, i);
    }

    /// L'immagine di cui `a` fa parte.
    pub fn image(&self, a: u64) -> Option<&Rc<Image>> {
        self.area(a)?.file?;
        self.images.range(..=a).next_back().map(|x| x.1).filter(|i| a - i.base < i.len)
    }

    /// Una pagina di un'immagine, che gli altri possono avere uguale.
    pub fn put_common(&mut self, a: u64, p: Rc<Page>) {
        self.common += self.put(a, p).is_ok() as usize;
    }

    /// La zona nata adesso ad `a` è un pezzo di `z`, dal punto `off`.
    pub fn share(&mut self, a: u64, z: Rc<Zone>, off: u64) {
        if let Some(x) = self.areas.get_mut(&a) {
            x.shared = true;
            self.zones.insert(a, (z, off));
        }
    }

    /// La memoria in comune che si vede ad `a`, e il punto.
    pub fn zone(&self, a: u64) -> Option<(&Rc<Zone>, u64)> {
        self.area(a).filter(|x| x.shared)?;
        self.zones.range(..=a).next_back().map(|(s, (z, off))| (z, a - s + off))
    }

    /// La pagina `k` di `z` ha cambiato permessi: dovunque la si veda qui, le tabelle vanno rifatte.
    pub fn stale(&mut self, z: &Rc<Zone>, k: u64) {
        let all = self.zones.iter().filter(|(_, (y, off))| Rc::ptr_eq(y, z) && *off <= k).map(|(s, (_, off))| s + (k - off));
        let all: Vec<u64> = all.filter(|a| self.pages.contains_key(a) && self.zone(*a).is_some_and(|(y, i)| Rc::ptr_eq(y, z) && i == k)).collect();
        self.dirty.extend(all);
    }

    /// Ad `a` c'è qualcosa.
    pub fn has(&self, a: u64) -> bool {
        self.area(a).is_some()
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

    /// La pagina di `a`, se la zona permette `need`; nata adesso se mancava. Per scrivere dev'essere sua.
    fn page(&mut self, a: u64, need: u8) -> Result<&mut Rc<Page>, i64> {
        let a = a & !(PAGE - 1);
        if a >= HIGH {
            return self.desk.get_mut(((a - HIGH) / PAGE) as usize).ok_or(EFAULT);
        }
        let Some(area) = self.area(a).filter(|x| x.prot & need == need) else { return Err(EFAULT) };
        if !self.pages.contains_key(&a) {
            if self.file(a).is_some() {
                self.want = a;
                return Err(LATER);
            }
            let page = self.zone(a).map_or_else(Page::zero, |(z, k)| z.born(k, Page::zero));
            self.put(a, page)?;
        }
        if let Some((z, _)) = self.zone(a).filter(|_| need & W != 0) {
            z.wrote.set(true);
        }
        let image = need & W != 0 && self.image(a).is_some();
        let p = self.pages.get_mut(&a).ok_or(EFAULT)?;
        if need & W != 0 && !area.shared && Rc::strong_count(p) > 1 {
            *p = Rc::new((**p).clone());
            self.common -= image as usize;
            self.dirty.push(a);
        }
        Ok(p)
    }

    /// Come `write`, ma anche dove il programma può solo leggere (la zona di arrivo di binder).
    pub fn force(&mut self, mut a: u64, mut b: &[u8]) -> Result<(), i64> {
        while !b.is_empty() {
            let (at, o) = (a & !(PAGE - 1), (a % PAGE) as usize);
            let n = b.len().min(PAGE as usize - o);
            self.page(at, R)?;
            let p = self.pages.get_mut(&at).ok_or(EFAULT)?;
            if Rc::strong_count(p) > 1 {
                *p = Rc::new((**p).clone());
                self.dirty.push(at);
            }
            p.write(o, &b[..n]);
            (a, b) = (a + n as u64, &b[n..]);
        }
        Ok(())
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

    /// Una copia dell'istruzione a `at`, nel posto del thread `tid`, se sta in una pagina che si può scrivere ed eseguire.
    pub fn aside(&mut self, at: u64, tid: u64) -> Option<u64> {
        self.area(at).filter(|x| x.prot & (W | X) == W | X && !x.shared)?;
        let code = self.get(at, 15).or_else(|_| self.get(at, PAGE - at % PAGE)).ok()?;
        if self.area(self.aside).is_none_or(|x| x.prot != R | X) {
            self.aside = self.free(PAGE, self.top).ok()?;
            self.map(self.aside, PAGE, R | X).ok()?;
        }
        let to = self.aside + tid % (PAGE / 16) * 16;
        self.poke(to, &code);
        self.dirty.push(self.aside);
        Some(to)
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
        // Una zona può essere scrivibile ed eseguibile (chi si scrive il codice mentre gira), o vedersi in due posti; una
        // sua pagina è solo una delle due cose, e cambia quando il programma lo chiede.
        let turn = |c: &mut BTreeSet<u64>, k: u64| need & X != 0 && c.insert(k) || need & W != 0 && c.remove(&k);
        if let Some((z, k)) = self.zone(a) {
            let turned = turn(&mut z.code.borrow_mut(), k);
            self.flip = turned.then(|| (z.clone(), k));
        } else if area.is_some_and(|x| x.prot & (W | X) == W | X) {
            turn(&mut self.code, a);
        }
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
        let z = self.zone(a);
        let no = match z {
            None if x.prot & (W | X) != W | X => 0,
            _ if z.map_or_else(|| self.code.contains(&a), |(z, k)| z.code.borrow().contains(&k)) => W,
            _ => X,
        };
        if let Some((z, _)) = z.filter(|_| x.prot & !no & W != 0) {
            z.wrote.set(true);
        }
        (x.prot != 0).then(|| (&**p, x.prot & !no & if Rc::strong_count(p) > 1 && !x.shared { !W } else { !0 }))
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
            match self.page(a, W) {
                // Chi scrive una risposta ha già fatto il suo lavoro (ha letto dal file, dal socket): non lo rifà da capo.
                Err(LATER) => self.late.push((a, b[..n].to_vec())),
                p => p?.write(o, &b[..n]),
            }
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
            let prot = self.wants(3) as u8;
            match self.areas.range_mut(..old).next_back().filter(|(s, a)| **s >= base && a.end == old && a.prot == prot && a.file.is_none()) {
                Some((_, a)) => a.end = new,
                None => _ = self.areas.insert(old, Area { end: new, prot, file: None, shared: false }),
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
            if self.is_free(e, len - (e - s)) && self.area(s).is_some_and(|x| x.file.is_none() && !x.shared) {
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
        let zone = self.zone(s).map(|(z, k)| (z.clone(), k));
        self.map(to, len, prot)?;
        if let Some((z, k)) = zone {
            self.share(to, z, k);
        }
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
        if self.common > 0 {
            self.common -= gone.iter().filter(|k| self.image(**k).is_some() && self.pages.get(k).is_some_and(|p| Rc::strong_count(p) > 1)).count();
        }
        gone.iter().for_each(|k| drop(self.pages.remove(k)));
        self.dirty.extend(gone);
        Ok(())
    }

    /// Pagine di `[a, a+len)` che aspettano ancora il loro file.
    pub fn missing(&self, a: u64, len: u64) -> Vec<u64> {
        let e = a.saturating_add(len);
        let all = self.areas.iter().filter(|(s, x)| x.file.is_some() && !x.shared && **s < e && x.end > a);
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

    /// Le pagine che `own` conta, una per una: due uguali sono la stessa.
    pub fn each(&self) -> impl Iterator<Item = usize> + '_ {
        self.pages.iter().filter(|x| self.common == 0 || self.image(*x.0).is_none() || Rc::strong_count(x.1) == 1).map(|x| Rc::as_ptr(x.1) as usize)
    }

    /// Quelle che ha solo questo processo.
    pub fn own(&self) -> usize {
        self.pages.len() - self.common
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

    /// Chi si scrive il codice mentre gira: la zona è scrivibile ed eseguibile, la pagina una cosa per volta.
    #[test]
    fn scrivere_o_eseguire() {
        let mut m = Mem { max: 9, ..Default::default() };
        let a = 1 << 20;
        m.map(a, 2 * PAGE, R | W | X).unwrap();
        m.write(a, b"codice").unwrap();
        let e = |m: &Mem| m.entry(a).unwrap().1;
        assert_eq!(e(&m), R | W);
        assert!(m.fault(a, X) && e(&m) == R | X);
        assert!(m.fault(a, R) && e(&m) == R | X);
        assert!(m.fault(a, W) && e(&m) == R | W);
    }

    /// La stessa memoria in due programmi: chi la esegue ferma chi la scrive, e viceversa. Un pezzo tolto lascia l'altro.
    #[test]
    fn in_comune() {
        let mut m = Mem { max: 9, ..Default::default() };
        let (mut n, z, a) = (m.fork(), Rc::new(Zone::default()), 1 << 20);
        m.map(a, 4 * PAGE, R | W).unwrap();
        m.share(a, z.clone(), 0);
        n.map(a, 2 * PAGE, R | X).unwrap();
        n.share(a, z.clone(), PAGE);
        m.write(a + PAGE + 5, b"ciao").unwrap();
        let mut b = [0; 4];
        n.read(a + 5, &mut b).unwrap();
        assert_eq!(&b, b"ciao");
        assert!(z.wrote.get() && m.fault(a + PAGE, W) && m.flip.is_none());
        assert!(n.fault(a, X));
        let (y, k) = n.flip.take().unwrap();
        m.dirty.clear();
        m.stale(&y, k);
        assert_eq!((k, &m.dirty[..], m.entry(a + PAGE).unwrap().1, n.entry(a).unwrap().1), (PAGE, &[a + PAGE][..], R, R | X));
        assert!(m.fault(a + PAGE, W) && m.flip.is_some() && m.entry(a + PAGE).unwrap().1 == R | W && n.entry(a).unwrap().1 == R);
        m.unmap(a, PAGE).unwrap();
        m.read(a + PAGE + 5, &mut b).unwrap();
        assert_eq!((&b, m.zone(a + 2 * PAGE).unwrap().1), (b"ciao", 2 * PAGE));
    }
    /// La risposta a una chiamata, per una pagina ancora nel file: si tiene da parte, e la chiamata non si rifà.
    #[test]
    fn risposta_in_ritardo() {
        let (mut m, a) = (Mem { max: 9, ..Default::default() }, 1 << 20);
        m.map(a, 2 * PAGE, R | W).unwrap();
        m.back(a, 7, 0);
        m.write(a + PAGE - 2, b"ciao").unwrap();
        assert_eq!(m.late, [(a + PAGE - 2, b"ci".to_vec()), (a + PAGE, b"ao".to_vec())]);
        assert_eq!(m.read(a, &mut [0]), Err(LATER));
    }
}
