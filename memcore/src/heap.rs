//! Heap generico su una regione fissa: lista libera ordinata per indirizzo,
//! first-fit, fusione dei blocchi adiacenti alla liberazione. Nessuna dipendenza.
//! Ogni blocco ha dimensione multipla di 16 byte; l'allocazione non usa intestazioni,
//! quindi `dealloc` deve ricevere la stessa dimensione passata ad `alloc`.
//! Allineamento: qualunque potenza di 2; oltre 16 byte il pezzo saltato resta un blocco libero.

const NIL: usize = usize::MAX;
const ALIGN: usize = 16;

pub struct Heap {
    base: usize,
    len: usize,
    /// Offset (dentro la regione) del primo blocco libero, in ordine di indirizzo.
    head: usize,
}

impl Heap {
    pub const fn new() -> Self {
        Self { base: 0, len: 0, head: NIL }
    }

    /// Prende la regione `[start, start + len)` (allineata a 16 o arrotondata).
    ///
    /// # Safety
    /// La regione deve essere valida, scrivibile, riservata a questo heap per tutta la vita.
    pub unsafe fn init(&mut self, start: usize, len: usize) {
        let base = start.next_multiple_of(ALIGN);
        let skipped = base - start;
        self.base = base;
        self.len = len.saturating_sub(skipped) & !(ALIGN - 1);
        self.head = NIL;
        if self.len >= ALIGN {
            self.wr(0, self.len, NIL);
            self.head = 0;
        }
    }

    /// Byte liberi totali (somma dei blocchi nella lista).
    pub fn free_bytes(&self) -> usize {
        let mut total = 0;
        let mut cur = self.head;
        while cur != NIL {
            total += self.rd(cur);
            cur = self.rd(cur + 8);
        }
        total
    }

    /// Aggiunge la zona `[start, start + len)`, sopra quella data a `init`.
    ///
    /// # Safety
    /// Come `init`, e la zona è libera e non tocca quella di prima.
    pub unsafe fn extend(&mut self, start: usize, len: usize) {
        self.len = start + len - self.base;
        self.dealloc(start, len)
    }

    /// Alloca `size` byte con allineamento `align`. Restituisce l'indirizzo.
    pub fn alloc(&mut self, size: usize, align: usize) -> Option<usize> {
        let (need, align) = (round(size)?, align.max(ALIGN));
        let mut prev = NIL;
        let mut cur = self.head;
        while cur != NIL {
            let csz = self.rd(cur);
            let next = self.rd(cur + 8);
            let at = (self.base + cur).next_multiple_of(align) - self.base;
            let skip = at - cur;
            if csz >= skip && csz - skip >= need {
                // csz, need e skip sono multipli di 16: ogni resto è 0 oppure almeno 16.
                let rest = csz - skip - need;
                let replacement = if rest == 0 {
                    next
                } else {
                    self.wr(at + need, rest, next);
                    at + need
                };
                if skip > 0 {
                    self.wr(cur, skip, replacement);
                } else if prev == NIL {
                    self.head = replacement;
                } else {
                    self.wr_next(prev, replacement);
                }
                return Some(self.base + at);
            }
            prev = cur;
            cur = next;
        }
        None
    }

    /// Allunga da `old` a `new` byte senza spostare, se subito dopo c'è abbastanza libero:
    /// un `Vec` grande raddoppia senza tenere due copie.
    pub fn grow(&mut self, addr: usize, old: usize, new: usize) -> bool {
        let (Some(a), Some(b)) = (round(old), round(new)) else { return false };
        let end = addr - self.base + a;
        let (mut prev, mut cur) = (NIL, self.head);
        while cur != NIL && cur < end {
            (prev, cur) = (cur, self.rd(cur + 8));
        }
        let more = b.saturating_sub(a);
        if more == 0 {
            return new >= old;
        }
        if cur != end || self.rd(cur) < more {
            return false;
        }
        let (rest, mut next) = (self.rd(cur) - more, self.rd(cur + 8));
        if rest > 0 {
            self.wr(end + more, rest, next);
            next = end + more;
        }
        if prev == NIL {
            self.head = next;
        } else {
            self.wr_next(prev, next);
        }
        true
    }

    /// Libera `size` byte partendo da `addr`, restituiti da `alloc` con la stessa `size`.
    ///
    /// # Safety
    /// `addr` deve provenire da `alloc` su questo heap, e non essere già stato liberato.
    pub unsafe fn dealloc(&mut self, addr: usize, size: usize) {
        let Some(need) = round(size) else { return };
        let off = addr - self.base;
        debug_assert!(off + need <= self.len);
        let mut prev = NIL;
        let mut cur = self.head;
        while cur != NIL && cur < off {
            prev = cur;
            cur = self.rd(cur + 8);
        }
        let mut sz = need;
        let mut next = cur;
        if cur != NIL && off + need == cur {
            sz += self.rd(cur);
            next = self.rd(cur + 8);
        }
        if prev != NIL && prev + self.rd(prev) == off {
            self.wr(prev, self.rd(prev) + sz, next);
            return;
        }
        self.wr(off, sz, next);
        if prev == NIL {
            self.head = off;
        } else {
            self.wr_next(prev, off);
        }
    }

    fn rd(&self, off: usize) -> usize {
        // SAFETY: `off` cade dentro della regione per invariante della lista.
        unsafe { core::ptr::read_volatile((self.base + off) as *const usize) }
    }

    fn wr(&mut self, off: usize, size: usize, next: usize) {
        // SAFETY: come sopra; il blocco libero ha almeno 16 byte.
        unsafe {
            core::ptr::write_volatile((self.base + off) as *mut usize, size);
            core::ptr::write_volatile((self.base + off + 8) as *mut usize, next);
        }
    }

    fn wr_next(&mut self, off: usize, next: usize) {
        // SAFETY: come sopra.
        unsafe { core::ptr::write_volatile((self.base + off + 8) as *mut usize, next) };
    }
}

fn round(size: usize) -> Option<usize> {
    Some(size.max(1).checked_add(ALIGN - 1)? & !(ALIGN - 1))
}

#[cfg(test)]
mod tests {
    use super::Heap;

    #[test]
    fn allunga_sul_posto() {
        let mut m = Mem([0; 4096]);
        let mut h = heap(&mut m);
        let a = h.alloc(64, 16).unwrap();
        assert!(h.grow(a, 64, 128));
        let b = h.alloc(64, 16).unwrap();
        assert_eq!(b, a + 128);
        assert!(!h.grow(a, 128, 256));
        assert!(h.grow(b, 64, 4096 - 128));
        assert_eq!(h.free_bytes(), 0);
    }

    /// Regione da 4 KB allineata a 16 byte.
    #[repr(align(16))]
    struct Mem([u8; 4096]);

    fn heap(m: &mut Mem) -> Heap {
        let mut h = Heap::new();
        unsafe { h.init(m.0.as_mut_ptr() as usize, 4096) };
        h
    }

    #[test]
    fn alloc_and_free_restore_full_region() {
        let mut m = Mem([0; 4096]);
        let mut h = heap(&mut m);
        let a = h.alloc(100, 1).unwrap();
        let b = h.alloc(200, 8).unwrap();
        let c = h.alloc(50, 16).unwrap();
        assert_eq!(a % 16, 0);
        assert_eq!(c % 16, 0);
        assert!(a != b && b != c);
        unsafe {
            // Ordine misto: il coalescing deve riunire tutto.
            h.dealloc(b, 200);
            h.dealloc(a, 100);
            h.dealloc(c, 50);
        }
        assert_eq!(h.free_bytes(), 4096);
        assert!(h.alloc(4096, 16).is_some());
    }

    #[test]
    fn exhaustion_returns_none() {
        let mut m = Mem([0; 4096]);
        let mut h = heap(&mut m);
        assert!(h.alloc(4096, 1).is_some());
        assert!(h.alloc(1, 1).is_none());
        assert!(h.alloc(1, 32).is_none());
    }

    #[test]
    fn alignment_leaves_the_gap_usable() {
        #[repr(align(4096))]
        struct Big([u8; 16384]);
        let mut m = Big([0; 16384]);
        let mut h = Heap::new();
        unsafe { h.init(m.0.as_mut_ptr() as usize, 16384) };
        let a = h.alloc(100, 1).unwrap();
        let b = h.alloc(4096, 4096).unwrap();
        let c = h.alloc(1216, 64).unwrap();
        assert_eq!((b % 4096, c % 64), (0, 0));
        assert!(c < b, "il pezzo saltato si riusa");
        assert!(h.alloc(4096, 8192).is_some());
        unsafe {
            h.dealloc(b, 4096);
            h.dealloc(a, 100);
            h.dealloc(c, 1216);
        }
        assert_eq!(h.free_bytes(), 16384 - 4096);
    }

    #[test]
    fn reuses_freed_hole() {
        let mut m = Mem([0; 4096]);
        let mut h = heap(&mut m);
        let a = h.alloc(1024, 1).unwrap();
        let _b = h.alloc(1024, 1).unwrap();
        unsafe { h.dealloc(a, 1024) };
        assert_eq!(h.alloc(1024, 1), Some(a));
    }
}
