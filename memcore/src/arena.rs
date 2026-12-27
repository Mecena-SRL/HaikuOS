//! Heap per le macchine con molta memoria: ogni operazione costa uguale, piena o vuota che sia (`Heap` scorre la
//! lista dei liberi, e una pagina web ne fa decine di migliaia). La regione è in pagine da 4 KB, con una scheda
//! per pagina all'inizio. Fino a 2 KB un blocco sta in una pagina divisa in pezzi tutti uguali; oltre, prende
//! pagine intere. Nessuna intestazione: chi libera ridà la misura e l'allineamento che aveva chiesto.

use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};

const PAGE: usize = 4096;
const SMALL: usize = PAGE / 2;
const ALIGN: usize = 16;
const NIL: u32 = u32::MAX;
/// Liste dei tratti liberi: una per misura fino a 31 pagine, poi otto per ogni raddoppio; l'ultima tiene tutti i più lunghi.
const BINS: usize = 128;
/// Quanto lascia libero, almeno, chi si regola su `room`.
pub const KEEP: usize = 8 << 20;

/// La scheda di una pagina.
#[derive(Clone, Copy)]
struct Page {
    /// Vicini di lista: i tratti liberi di quella misura, o le pagine a pezzi con posto.
    next: u32,
    prev: u32,
    /// Pagine del tratto libero, scritto sulla prima e sull'ultima. Zero: in uso.
    run: u32,
    /// Primo pezzo libero (contato da 1, in passi di 16 byte; il seguente è scritto dentro), e quanti sono in uso.
    free: u16,
    used: u16,
}

pub struct Arena {
    map: *mut Page,
    base: usize,
    pages: usize,
    bins: [u32; BINS],
    /// Quali liste hanno qualcosa.
    some: u128,
    /// Pagine con posto, per numero di pezzi in cui sono divise.
    parts: [u32; PAGE / ALIGN + 1],
    /// Byte nelle pagine libere: si legge senza lucchetto.
    pub free: AtomicUsize,
    /// Come `free`, ma non più di `KEEP` oltre il tratto più lungo: chi qui vede `n + KEEP` byte può prenderne `n` in
    /// un blocco solo, anche quando la memoria libera è a pezzetti.
    pub room: AtomicUsize,
}

impl Arena {
    pub const fn new() -> Self {
        Self { map: core::ptr::null_mut(), base: 0, pages: 0, bins: [NIL; BINS], some: 0, parts: [NIL; PAGE / ALIGN + 1], free: AtomicUsize::new(0), room: AtomicUsize::new(0) }
    }

    /// Prende la regione `[start, start + len)`.
    ///
    /// # Safety
    /// La regione deve essere valida, scrivibile, riservata a questo heap per tutta la vita.
    pub unsafe fn init(&mut self, start: usize, len: usize) {
        let map = start.next_multiple_of(ALIGN);
        let n = (start + len).saturating_sub(map) / (PAGE + size_of::<Page>());
        self.map = map as *mut Page;
        self.base = (map + n * size_of::<Page>()).next_multiple_of(PAGE);
        self.pages = ((start + len).saturating_sub(self.base) / PAGE).min(n);
        for i in 0..self.pages {
            // SAFETY: le schede stanno all'inizio della regione, prima di `base`.
            unsafe { self.map.add(i).write(Page { next: NIL, prev: NIL, run: 0, free: 0, used: 0 }) };
        }
        if self.pages > 0 {
            self.give(0, self.pages);
        }
    }

    pub fn free_bytes(&self) -> usize {
        self.free.load(Relaxed)
    }

    /// L'indirizzo è di questo heap.
    pub fn contains(&self, addr: usize) -> bool {
        (self.base..self.at(self.pages)).contains(&addr)
    }

    /// Alloca `size` byte con allineamento `align`. Restituisce l'indirizzo.
    pub fn alloc(&mut self, size: usize, align: usize) -> Option<usize> {
        if size > SMALL || align > ALIGN {
            // dove serve più di una pagina di allineamento si prende di più, e si rende ciò che avanza ai lati
            let (n, extra) = (size.max(1).div_ceil(PAGE), align.max(PAGE) / PAGE - 1);
            let i = self.take(n.checked_add(extra)?)?;
            let k = (self.at(i).next_multiple_of(align) - self.base) / PAGE;
            self.give(i, k - i);
            self.give(k + n, i + extra - k);
            return Some(self.at(k));
        }
        let k = parts(size);
        let i = match self.parts[k] {
            NIL => self.cut(k)?,
            i => i as usize,
        };
        let (at, p) = (self.at(i), self.page(i));
        let s = at + (p.free as usize - 1) * ALIGN;
        // SAFETY: pezzo libero di questa pagina: porta il numero del seguente.
        p.free = unsafe { *(s as *const u16) };
        p.used += 1;
        if p.free == 0 {
            self.parts[k] = self.unlink(i);
        }
        Some(s)
    }

    /// Libera il blocco in `addr`.
    ///
    /// # Safety
    /// `addr` deve provenire da `alloc` su questo heap con la stessa misura e lo stesso allineamento, e non
    /// essere già stato liberato.
    pub unsafe fn dealloc(&mut self, addr: usize, size: usize, align: usize) {
        let i = (addr - self.base) / PAGE;
        if size > SMALL || align > ALIGN {
            return self.give(i, size.max(1).div_ceil(PAGE));
        }
        let (k, p) = (parts(size), self.page(i));
        // SAFETY: il pezzo torna a questo heap.
        unsafe { *(addr as *mut u16) = p.free };
        let full = p.free == 0;
        p.free = (addr % PAGE / ALIGN) as u16 + 1;
        p.used -= 1;
        let empty = p.used == 0;
        if full {
            self.parts[k] = self.link(i, self.parts[k]);
        } else if empty {
            let next = self.unlink(i);
            if self.parts[k] == i as u32 {
                self.parts[k] = next;
            }
            self.give(i, 1);
        }
    }

    /// Cambia misura a un blocco senza spostarlo. Falso: non si può, e tutto resta com'era.
    ///
    /// # Safety
    /// Come `dealloc`; se torna vero il blocco si libera con la misura nuova.
    pub unsafe fn resize(&mut self, addr: usize, old: usize, new: usize, align: usize) -> bool {
        let small = |s: usize| s <= SMALL && align <= ALIGN;
        if small(old) || small(new) {
            return small(old) && small(new) && parts(old) == parts(new);
        }
        let (i, a, b) = ((addr - self.base) / PAGE, old.max(1).div_ceil(PAGE), new.max(1).div_ceil(PAGE));
        if b <= a {
            self.give(i + b, a - b);
            return true;
        }
        let run = if i + a < self.pages { self.page(i + a).run as usize } else { 0 };
        if run < b - a {
            return false;
        }
        self.grab(i + a, run, b - a);
        true
    }

    /// Una pagina nuova divisa in `k` pezzi, in testa alla sua lista.
    #[cold]
    fn cut(&mut self, k: usize) -> Option<usize> {
        let i = self.take(1)?;
        let (at, step) = (self.at(i), PAGE / k / ALIGN);
        for j in 0..k {
            let next = if j + 1 < k { (j + 1) * step + 1 } else { 0 };
            // SAFETY: la pagina è appena stata presa.
            unsafe { *((at + j * step * ALIGN) as *mut u16) = next as u16 };
        }
        (self.page(i).free, self.page(i).used) = (1, 0);
        self.parts[k] = self.link(i, NIL);
        Some(i)
    }

    /// Toglie dai liberi un tratto di `n` pagine: il più piccolo che basta, o quasi.
    fn take(&mut self, n: usize) -> Option<usize> {
        let b = bin(n);
        // Da qui in su ogni tratto basta; se non ce n'è, forse ne basta uno della stessa lista.
        let sure = b + (n > floor(b)) as usize;
        let above = if sure < BINS { self.some >> sure } else { 0 };
        let i = if above != 0 {
            self.bins[sure + above.trailing_zeros() as usize]
        } else {
            let mut i = *self.bins.get(b)?;
            while i != NIL && (self.page(i as usize).run as usize) < n {
                i = self.page(i as usize).next;
            }
            i
        };
        if i == NIL {
            return None;
        }
        let run = self.page(i as usize).run as usize;
        self.grab(i as usize, run, n);
        Some(i as usize)
    }

    /// Prende le prime `n` pagine del tratto libero in `i`, lungo `run`.
    fn grab(&mut self, i: usize, run: usize, n: usize) {
        self.leave(i, run);
        self.free.fetch_sub(run * PAGE, Relaxed);
        self.give(i + n, run - n);
        self.note();
    }

    fn note(&self) {
        let run = self.some.checked_ilog2().map_or(0, |b| floor(b as usize) * PAGE);
        self.room.store(self.free.load(Relaxed).min(run + KEEP), Relaxed);
    }

    /// Rende `n` pagine (anche nessuna), unite ai tratti liberi ai lati.
    fn give(&mut self, mut i: usize, mut n: usize) {
        if n == 0 {
            return;
        }
        self.free.fetch_add(n * PAGE, Relaxed);
        let next = if i + n < self.pages { self.page(i + n).run as usize } else { 0 };
        if next > 0 {
            self.leave(i + n, next);
            n += next;
        }
        let prev = if i > 0 { self.page(i - 1).run as usize } else { 0 };
        if prev > 0 {
            i -= prev;
            self.leave(i, prev);
            n += prev;
        }
        self.page(i).run = n as u32;
        self.page(i + n - 1).run = n as u32;
        let b = bin(n);
        self.bins[b] = self.link(i, self.bins[b]);
        self.some |= 1 << b;
        self.note();
    }

    /// Toglie dalla sua lista il tratto libero in `i`, lungo `n`.
    fn leave(&mut self, i: usize, n: usize) {
        self.page(i).run = 0;
        self.page(i + n - 1).run = 0;
        let (b, next) = (bin(n), self.unlink(i));
        if self.bins[b] == i as u32 {
            self.bins[b] = next;
            if next == NIL {
                self.some &= !(1 << b);
            }
        }
    }

    /// Mette `i` davanti a `head`: è la testa nuova.
    fn link(&mut self, i: usize, head: u32) -> u32 {
        (self.page(i).next, self.page(i).prev) = (head, NIL);
        if head != NIL {
            self.page(head as usize).prev = i as u32;
        }
        i as u32
    }

    /// Stacca `i` dai vicini; torna quello dopo.
    fn unlink(&mut self, i: usize) -> u32 {
        let Page { next, prev, .. } = *self.page(i);
        if next != NIL {
            self.page(next as usize).prev = prev;
        }
        if prev != NIL {
            self.page(prev as usize).next = next;
        }
        next
    }

    fn at(&self, i: usize) -> usize {
        self.base + i * PAGE
    }

    fn page(&mut self, i: usize) -> &mut Page {
        debug_assert!(i < self.pages);
        // SAFETY: `i` è una pagina della regione, la sua scheda è scritta da `init`.
        unsafe { &mut *self.map.add(i) }
    }
}

/// In quanti pezzi si divide una pagina per blocchi da `size` byte.
fn parts(size: usize) -> usize {
    PAGE / size.max(1).next_multiple_of(ALIGN)
}

/// La lista di un tratto di `n` pagine.
fn bin(n: usize) -> usize {
    if n < 32 {
        return n;
    }
    let e = n.ilog2() as usize;
    (32 + (e - 5) * 8 + (n >> (e - 3)) % 8).min(BINS - 1)
}

/// Il tratto più corto della lista `b`.
fn floor(b: usize) -> usize {
    if b < 32 { b } else { (8 + b % 8) << (b / 8 - 2) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arena(mem: &mut Vec<u64>, bytes: usize) -> Arena {
        mem.resize(bytes / 8, 0);
        let mut a = Arena::new();
        unsafe { a.init(mem.as_mut_ptr() as usize, bytes) };
        a
    }

    #[test]
    fn bins_are_ordered() {
        for n in 1..70_000 {
            let b = bin(n);
            assert!(floor(b) <= n && n < floor(b + 1), "{n}");
        }
        assert!(bin(65_535) < BINS && bin(usize::MAX >> 12) < BINS);
    }

    /// Una pagina sì e una no: metà della memoria è libera, ma nessuno può contarci per un blocco grande.
    #[test]
    fn room_knows_the_longest_run() {
        let mut mem = Vec::new();
        let mut a = arena(&mut mem, 64 << 20);
        let all = a.free_bytes();
        assert_eq!(a.room.load(Relaxed), all);
        let v: Vec<usize> = (0..all / PAGE).map(|_| a.alloc(PAGE, 1).unwrap()).collect();
        assert_eq!(a.room.load(Relaxed), 0);
        v.iter().step_by(2).for_each(|p| unsafe { a.dealloc(*p, PAGE, 1) });
        assert_eq!(a.room.load(Relaxed), KEEP + PAGE);
        v.iter().skip(1).step_by(2).take(1000).for_each(|p| unsafe { a.dealloc(*p, PAGE, 1) });
        let n = a.room.load(Relaxed) - KEEP;
        assert!(n > 1700 * PAGE && a.alloc(n, 1).is_some());
    }

    /// Migliaia di blocchi a caso, presi, cambiati di misura e resi: nessuno ne tocca un altro, e alla fine
    /// la memoria torna tutta in un pezzo.
    #[test]
    fn random_blocks_never_overlap() {
        let mut mem = Vec::new();
        let mut a = arena(&mut mem, 8 << 20);
        let (start, mut seed) = (a.free_bytes(), 7u64);
        let mut rnd = |n: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize % n
        };
        let mut live: Vec<(usize, usize, usize, u8)> = Vec::new();
        let check = |b: &(usize, usize, usize, u8), n: usize| unsafe { core::slice::from_raw_parts(b.0 as *const u8, n) }.iter().all(|&c| c == b.3);
        for step in 0..200_000 {
            let size = [rnd(64), rnd(600), rnd(5000), rnd(60_000)][[0, 0, 0, 1, 1, 2, 2, 3][rnd(8)]];
            match rnd(5) {
                0 | 1 if live.len() < 2000 => {
                    let align = [1, 8, 16, 64, 4096, 65536][if rnd(10) == 0 { rnd(6) } else { rnd(3) }];
                    if let Some(p) = a.alloc(size, align) {
                        assert_eq!(p % align, 0);
                        unsafe { core::ptr::write_bytes(p as *mut u8, step as u8, size) };
                        live.push((p, size, align, step as u8));
                    }
                }
                2 if !live.is_empty() => {
                    let i = rnd(live.len());
                    let b = live[i];
                    if unsafe { a.resize(b.0, b.1, size, b.2) } {
                        assert!(check(&b, b.1.min(size)));
                        unsafe { core::ptr::write_bytes(b.0 as *mut u8, b.3, size) };
                        live[i].1 = size;
                    }
                }
                _ if !live.is_empty() => {
                    let b = live.swap_remove(rnd(live.len()));
                    assert!(check(&b, b.1));
                    unsafe { a.dealloc(b.0, b.1, b.2) };
                }
                _ => {}
            }
        }
        for b in live {
            assert!(check(&b, b.1));
            unsafe { a.dealloc(b.0, b.1, b.2) };
        }
        assert_eq!(a.free_bytes(), start);
        assert!(a.alloc(start, 1).is_some(), "tutta in un pezzo");
        assert!(a.alloc(1, 1).is_none());
    }

    #[test]
    fn grows_in_place_until_the_neighbour() {
        let mut mem = Vec::new();
        let mut a = arena(&mut mem, 1 << 20);
        let p = a.alloc(5000, 8).unwrap();
        unsafe {
            assert!(a.resize(p, 5000, 40_000, 8));
            let q = a.alloc(3000, 8).unwrap();
            assert!(!a.resize(p, 40_000, 80_000, 8) && a.resize(p, 40_000, 2100, 8));
            assert_eq!(a.alloc(30_000, 8), Some(p + PAGE), "la coda resa si riusa");
            a.dealloc(q, 3000, 8);
        }
    }

    /// Una regione troppo piccola per una pagina non dà niente, e non si rompe.
    #[test]
    fn tiny_region_is_empty() {
        let mut mem = Vec::new();
        assert!(arena(&mut mem, 4000).alloc(1, 1).is_none());
    }
}
