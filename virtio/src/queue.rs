//! Virtqueue split (virtio 1.x §2.7) a dimensione fissa, senza heap.
//!
//! Le tre aree (descrittori, anello `avail`, anello `used`) stanno in una regione fisica
//! contigua data dal kernel. La lista dei descrittori liberi è tenuta **qui** (`next`), non letta
//! dalla memoria condivisa: un dispositivo che scrive male non corrompe la lista.

use core::sync::atomic::{fence, Ordering};

use crate::Error;

/// Memoria condivisa con il dispositivo, a indirizzi fisici. Nel kernel: accessi volatili sulla
/// mappa identità. Nei test: un vettore.
pub trait Mem {
    fn r16(&self, a: u64) -> u16;
    fn r32(&self, a: u64) -> u32;
    fn w16(&mut self, a: u64, v: u16);
    fn w32(&mut self, a: u64, v: u32);
    fn w64(&mut self, a: u64, v: u64);
}

const F_NEXT: u16 = 1;
const F_WRITE: u16 = 2;
/// Anello avail: niente interrupt (il driver fa polling).
const AVAIL_NO_INTERRUPT: u16 = 1;

/// Un pezzo di una catena: indirizzo fisico, lunghezza, `write` = lo scrive il dispositivo.
#[derive(Clone, Copy, Debug)]
pub struct Seg {
    pub addr: u64,
    pub len: u32,
    pub write: bool,
}

/// Offset di avail e used, e byte totali, per una coda di `n` voci (allineamenti 16, 2, 4).
pub const fn layout(n: u16) -> (u64, u64, u64) {
    let n = n as u64;
    let avail = 16 * n;
    let used = (avail + 6 + 2 * n + 3) & !3;
    (avail, used, used + 6 + 8 * n)
}

/// Coda con al massimo `N` voci.
pub struct Queue<const N: usize> {
    size: u16,
    desc: u64,
    avail: u64,
    used: u64,
    next: [u16; N],
    /// Lunghezza della catena in volo per ogni testa (0 = libera).
    len: [u16; N],
    free_head: u16,
    num_free: u16,
    avail_idx: u16,
    last_used: u16,
}

impl<const N: usize> Queue<N> {
    /// Prepara una coda di `size` voci nella regione a `base` (lunga almeno `layout(size).2`).
    pub fn new(size: u16, base: u64, m: &mut impl Mem) -> Result<Self, Error> {
        if size == 0 || !size.is_power_of_two() || size as usize > N {
            return Err(Error::QueueSize);
        }
        let (a, u, _) = layout(size);
        let mut q = Queue {
            size,
            desc: base,
            avail: base + a,
            used: base + u,
            next: [0; N],
            len: [0; N],
            free_head: 0,
            num_free: size,
            avail_idx: 0,
            last_used: 0,
        };
        for i in 0..size as usize {
            q.next[i] = (i + 1) as u16;
        }
        m.w16(q.avail, AVAIL_NO_INTERRUPT);
        m.w16(q.avail + 2, 0);
        m.w16(q.used, 0);
        m.w16(q.used + 2, 0);
        Ok(q)
    }

    pub fn size(&self) -> u16 {
        self.size
    }

    /// Indirizzi fisici di descrittori, avail e used (per i registri della coda).
    pub fn addrs(&self) -> (u64, u64, u64) {
        (self.desc, self.avail, self.used)
    }

    pub fn free(&self) -> u16 {
        self.num_free
    }

    /// Mette una catena nell'anello avail e ritorna la testa. Il campanello lo suona il kernel.
    pub fn push(&mut self, m: &mut impl Mem, segs: &[Seg]) -> Result<u16, Error> {
        if segs.is_empty() || segs.len() > self.num_free as usize {
            return Err(Error::Full);
        }
        let head = self.free_head;
        let mut i = head;
        for (k, s) in segs.iter().enumerate() {
            let last = k + 1 == segs.len();
            let d = self.desc + 16 * i as u64;
            m.w64(d, s.addr);
            m.w32(d + 8, s.len);
            m.w16(d + 12, if s.write { F_WRITE } else { 0 } | if last { 0 } else { F_NEXT });
            m.w16(d + 14, if last { 0 } else { self.next[i as usize] });
            if !last {
                i = self.next[i as usize];
            }
        }
        self.free_head = self.next[i as usize];
        self.num_free -= segs.len() as u16;
        self.len[head as usize] = segs.len() as u16;
        m.w16(self.avail + 4 + 2 * (self.avail_idx % self.size) as u64, head);
        // I descrittori sono visibili prima dell'indice.
        fence(Ordering::SeqCst);
        self.avail_idx = self.avail_idx.wrapping_add(1);
        m.w16(self.avail + 2, self.avail_idx);
        fence(Ordering::SeqCst);
        Ok(head)
    }

    /// Prossimo completamento: (testa, byte scritti dal dispositivo). `None` se non ce ne sono.
    /// Una testa che non era in volo è un errore del dispositivo: si salta senza toccare la lista.
    pub fn pop(&mut self, m: &impl Mem) -> Result<Option<(u16, u32)>, Error> {
        fence(Ordering::SeqCst);
        if m.r16(self.used + 2) == self.last_used {
            return Ok(None);
        }
        fence(Ordering::SeqCst);
        let e = self.used + 4 + 8 * (self.last_used % self.size) as u64;
        let (id, written) = (m.r32(e), m.r32(e + 4));
        self.last_used = self.last_used.wrapping_add(1);
        if id >= self.size as u32 || self.len[id as usize] == 0 {
            return Err(Error::BadUsed);
        }
        let head = id as u16;
        let mut tail = head;
        for _ in 1..self.len[head as usize] {
            tail = self.next[tail as usize];
        }
        self.next[tail as usize] = self.free_head;
        self.free_head = head;
        self.num_free += self.len[head as usize];
        self.len[head as usize] = 0;
        Ok(Some((head, written)))
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Memoria finta: 64 KB a partire dall'indirizzo fisico 0x10000.
    pub struct Fake(pub Vec<u8>);
    pub const BASE: u64 = 0x10000;

    impl Fake {
        pub fn new() -> Fake {
            Fake(vec![0; 65536])
        }
        fn at(&self, a: u64, n: usize) -> core::ops::Range<usize> {
            let o = (a - BASE) as usize;
            o..o + n
        }
        pub fn r64(&self, a: u64) -> u64 {
            u64::from_le_bytes(self.0[self.at(a, 8)].try_into().unwrap())
        }
    }

    impl Mem for Fake {
        fn r16(&self, a: u64) -> u16 {
            u16::from_le_bytes(self.0[self.at(a, 2)].try_into().unwrap())
        }
        fn r32(&self, a: u64) -> u32 {
            u32::from_le_bytes(self.0[self.at(a, 4)].try_into().unwrap())
        }
        fn w16(&mut self, a: u64, v: u16) {
            let r = self.at(a, 2);
            self.0[r].copy_from_slice(&v.to_le_bytes());
        }
        fn w32(&mut self, a: u64, v: u32) {
            let r = self.at(a, 4);
            self.0[r].copy_from_slice(&v.to_le_bytes());
        }
        fn w64(&mut self, a: u64, v: u64) {
            let r = self.at(a, 8);
            self.0[r].copy_from_slice(&v.to_le_bytes());
        }
    }

    /// Lato dispositivo finto: consuma una catena da avail, la segue e scrive in used.
    /// Ritorna i segmenti visti (indirizzo, lunghezza, flag).
    pub struct Dev {
        pub seen: u16,
        pub done: u16,
    }

    impl Dev {
        pub fn take(&mut self, m: &mut Fake, size: u16) -> Option<(u16, Vec<(u64, u32, u16)>)> {
            let (a, u, _) = layout(size);
            if m.r16(BASE + a + 2) == self.seen {
                return None;
            }
            let head = m.r16(BASE + a + 4 + 2 * (self.seen % size) as u64);
            self.seen = self.seen.wrapping_add(1);
            let (mut i, mut segs) = (head, Vec::new());
            loop {
                let d = BASE + 16 * i as u64;
                let f = m.r16(d + 12);
                segs.push((m.r64(d), m.r32(d + 8), f));
                if f & F_NEXT == 0 {
                    break;
                }
                i = m.r16(d + 14);
            }
            let _ = u;
            Some((head, segs))
        }
        pub fn complete(&mut self, m: &mut Fake, size: u16, head: u16, written: u32) {
            let (_, u, _) = layout(size);
            let e = BASE + u + 4 + 8 * (self.done % size) as u64;
            m.w32(e, head as u32);
            m.w32(e + 4, written);
            self.done = self.done.wrapping_add(1);
            m.w16(BASE + u + 2, self.done);
        }
    }

    fn seg(addr: u64, len: u32, write: bool) -> Seg {
        Seg { addr, len, write }
    }

    #[test]
    fn layout_allineato() {
        assert_eq!(layout(64), (1024, 1024 + 136, 1024 + 136 + 6 + 512));
        let (a, u, _) = layout(2);
        assert_eq!((a % 2, u % 4), (0, 0));
        assert_eq!(u, 44); // 32 + 6 + 4 = 42, arrotondato a 44
    }

    #[test]
    fn dimensioni_non_valide() {
        let mut m = Fake::new();
        assert!(Queue::<8>::new(0, BASE, &mut m).is_err());
        assert!(Queue::<8>::new(6, BASE, &mut m).is_err());
        assert!(Queue::<8>::new(16, BASE, &mut m).is_err());
    }

    #[test]
    fn catena_comando_risposta() {
        let mut m = Fake::new();
        let mut q = Queue::<8>::new(8, BASE, &mut m).unwrap();
        assert_eq!(m.r16(BASE + layout(8).0), 1); // niente interrupt
        let h = q.push(&mut m, &[seg(0x9000, 40, false), seg(0x9100, 24, true)]).unwrap();
        assert_eq!(q.free(), 6);
        assert_eq!(q.pop(&m), Ok(None));
        let mut d = Dev { seen: 0, done: 0 };
        let (head, segs) = d.take(&mut m, 8).unwrap();
        assert_eq!(head, h);
        assert_eq!(segs, vec![(0x9000, 40, F_NEXT), (0x9100, 24, F_WRITE)]);
        d.complete(&mut m, 8, head, 24);
        assert_eq!(q.pop(&m), Ok(Some((h, 24))));
        assert_eq!(q.free(), 8);
    }

    #[test]
    fn coda_piena_e_giro_degli_indici() {
        let mut m = Fake::new();
        let mut q = Queue::<4>::new(4, BASE, &mut m).unwrap();
        let mut d = Dev { seen: 0, done: 0 };
        // Più giri dell'anello (indici a 16 bit che avvolgono) con catene da 2.
        for k in 0..70_000u32 {
            let a = q.push(&mut m, &[seg(1, 1, false), seg(2, 2, true)]).unwrap();
            let b = q.push(&mut m, &[seg(3, 3, false), seg(4, 4, true)]).unwrap();
            assert_eq!(q.push(&mut m, &[seg(5, 5, false)]), Err(Error::Full));
            // Il dispositivo completa in ordine inverso.
            let (ha, _) = d.take(&mut m, 4).unwrap();
            let (hb, _) = d.take(&mut m, 4).unwrap();
            assert_eq!((ha, hb), (a, b));
            d.complete(&mut m, 4, hb, k);
            d.complete(&mut m, 4, ha, 0);
            assert_eq!(q.pop(&m), Ok(Some((b, k))));
            assert_eq!(q.pop(&m), Ok(Some((a, 0))));
            assert_eq!(q.free(), 4);
        }
    }

    #[test]
    fn dispositivo_sbagliato_non_rompe_la_lista() {
        let mut m = Fake::new();
        let mut q = Queue::<4>::new(4, BASE, &mut m).unwrap();
        let mut d = Dev { seen: 0, done: 0 };
        let h = q.push(&mut m, &[seg(1, 1, false)]).unwrap();
        d.complete(&mut m, 4, 3, 0); // testa mai inviata
        d.complete(&mut m, 4, 99, 0); // fuori dalla coda
        assert_eq!(q.pop(&m), Err(Error::BadUsed));
        assert_eq!(q.pop(&m), Err(Error::BadUsed));
        assert_eq!(q.free(), 3);
        d.complete(&mut m, 4, h, 0);
        assert_eq!(q.pop(&m), Ok(Some((h, 0))));
        assert_eq!(q.free(), 4);
    }
}
