//! Mappe di bit di un disco, a pagine da 128 MB di disco: quelle tutte libere o tutte piene non occupano memoria.
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::vec::Vec;

/// Parole di una pagina: un blocco della space map.
pub const PAGE: usize = crate::BS / 8;
/// Blocchi in una pagina.
const BITS: u64 = PAGE as u64 * 64;

#[derive(Clone)]
enum Page {
    Zero,
    Full,
    /// Le parole, e quanti bit accesi.
    Mixed(Box<[u64; PAGE]>, u32),
}

/// Un bit per blocco; acceso vuol dire occupato.
#[derive(Clone)]
pub struct Bitmap {
    pages: Vec<Page>,
    words: usize,
}

impl Bitmap {
    pub fn new(n: u64) -> Self {
        let mut b = Bitmap { pages: Vec::new(), words: 0 };
        b.resize(n);
        b
    }
    /// I bit in più nascono spenti; quelli oltre la fine si perdono.
    pub fn resize(&mut self, n: u64) {
        self.words = n.div_ceil(64) as usize;
        self.pages.resize(self.words.div_ceil(PAGE), Page::Zero);
    }
    pub fn bits(&self) -> u64 {
        self.words as u64 * 64
    }
    /// La parola `w` della mappa.
    #[inline]
    fn word(&self, w: usize) -> u64 {
        match &self.pages[w / PAGE] {
            Page::Zero => 0,
            Page::Full => u64::MAX,
            Page::Mixed(p, _) => p[w % PAGE],
        }
    }
    #[inline]
    pub fn get(&self, i: u64) -> bool {
        i < self.bits() && self.word((i / 64) as usize) >> (i % 64) & 1 == 1
    }
    #[inline]
    pub fn set(&mut self, i: u64, v: bool) {
        if i < self.bits() && self.get(i) != v {
            self.put(i / BITS, (i % BITS / 64) as usize, 1 << (i % 64), v);
        }
    }
    /// Accende o spegne i bit di `mask` nella parola `w` della pagina `p`.
    fn put(&mut self, p: u64, w: usize, mask: u64, v: bool) {
        let page = &mut self.pages[p as usize];
        if let Page::Zero | Page::Full = page {
            let full = matches!(page, Page::Full);
            if full == v {
                return;
            }
            *page = Page::Mixed(Box::new([if full { u64::MAX } else { 0 }; PAGE]), if full { BITS as u32 } else { 0 });
        }
        let Page::Mixed(b, n) = page else { return };
        let old = b[w];
        b[w] = if v { old | mask } else { old & !mask };
        *n = *n + b[w].count_ones() - old.count_ones();
        match *n as u64 {
            0 => *page = Page::Zero,
            BITS => *page = Page::Full,
            _ => {}
        }
    }
    pub fn set_range(&mut self, a: u64, n: u64, v: bool) {
        let end = (a + n).min(self.bits());
        let mut i = a;
        while i < end {
            if i % BITS == 0 && i + BITS <= end {
                self.pages[(i / BITS) as usize] = if v { Page::Full } else { Page::Zero };
                i += BITS;
                continue;
            }
            let k = (64 - i % 64).min(end - i);
            let mask = (u64::MAX >> (64 - k)) << (i % 64);
            self.put(i / BITS, (i % BITS / 64) as usize, mask, v);
            i += k;
        }
    }
    /// Le parole della pagina `p`, come stanno sul disco.
    pub fn load(&mut self, p: usize, w: &[u64; PAGE]) {
        // Oltre la fine del disco non c'è niente da ricordare.
        let mut w = *w;
        w[self.words.saturating_sub(p * PAGE).min(PAGE)..].fill(0);
        let n: u32 = w.iter().map(|x| x.count_ones()).sum();
        if let Some(page) = self.pages.get_mut(p) {
            *page = match n as u64 {
                0 => Page::Zero,
                BITS => Page::Full,
                _ => Page::Mixed(Box::new(w), n),
            };
        }
    }
    /// Come `load`, all'indietro, con i bit di `but` spenti.
    pub fn page_without(&self, p: usize, but: &Bitmap) -> [u64; PAGE] {
        let mut out = [0; PAGE];
        for (i, o) in out.iter_mut().enumerate() {
            let w = p * PAGE + i;
            if w < self.words {
                *o = self.word(w) & !but.word(w);
            }
        }
        out
    }
    /// Bit accesi fra 0 e `n`.
    pub fn ones(&self, n: u64) -> u64 {
        let mut t = 0;
        let mut i = 0;
        while i < n.min(self.bits()) {
            let left = n - i;
            let (k, on) = match &self.pages[(i / BITS) as usize] {
                Page::Zero => (BITS, 0),
                Page::Full => (BITS, left.min(BITS)),
                Page::Mixed(_, k) if left >= BITS && i % BITS == 0 => (BITS, *k as u64),
                Page::Mixed(b, _) => {
                    let w = b[(i % BITS / 64) as usize];
                    (64, (if left < 64 { w & (u64::MAX >> (64 - left)) } else { w }).count_ones() as u64)
                }
            };
            t += on;
            i += k;
        }
        t
    }
    /// Memoria che occupa, in byte.
    pub fn bytes(&self) -> usize {
        self.pages.len() * core::mem::size_of::<Page>() + self.pages.iter().filter(|p| matches!(p, Page::Mixed(..))).count() * PAGE * 8
    }
    /// Se da `i` una pagina o una parola è tutta uguale: quanti bit, e se sono accesi.
    #[inline]
    fn same(&self, i: u64) -> Option<(u64, bool)> {
        if i % 64 != 0 {
            return None;
        }
        match &self.pages[(i / BITS) as usize] {
            Page::Zero => Some((BITS - i % BITS, false)),
            Page::Full => Some((BITS - i % BITS, true)),
            Page::Mixed(b, _) => match b[(i % BITS / 64) as usize] {
                0 => Some((64, false)),
                u64::MAX => Some((64, true)),
                _ => None,
            },
        }
    }
    /// Prima sequenza di `n` bit spenti in [from, end).
    pub fn find(&self, n: u64, from: u64, end: u64) -> Option<u64> {
        self.free_runs(from, end, |a, len| (len >= n).then_some(a), n)
    }
    /// Passa i tratti spenti di [from, end) a `f`, che si ferma quando risponde. Un tratto si chiude appena è
    /// lungo `stop`, e il successivo comincia lì.
    pub fn free_runs<T>(&self, from: u64, end: u64, mut f: impl FnMut(u64, u64) -> Option<T>, stop: u64) -> Option<T> {
        let end = end.min(self.bits());
        let (mut i, mut run) = (from, 0);
        while i < end {
            let (n, used) = self.same(i).unwrap_or_else(|| {
                let w = self.word((i / 64) as usize) >> (i % 64);
                let used = w & 1 == 1;
                (((if used { !w } else { w }).trailing_zeros() as u64).min(64 - i % 64), used)
            });
            let n = n.min(end - i);
            if used {
                if run > 0 {
                    if let Some(t) = f(i - run, run) {
                        return Some(t);
                    }
                }
                run = 0;
                i += n;
                continue;
            }
            // Mai oltre `stop`: chi cerca un posto si ferma al primo che basta.
            let n = n.min(stop - run);
            run += n;
            i += n;
            if run == stop {
                if let Some(t) = f(i - run, run) {
                    return Some(t);
                }
                run = 0;
            }
        }
        if run > 0 { f(i - run, run) } else { None }
    }
    /// Primo posto per `n` blocchi (fino a 16) in un gruppo di 16 già cominciato.
    pub fn find_hole(&self, n: u64, from: u64, end: u64) -> Option<u64> {
        let mut g = from / 16 * 16;
        while g < end {
            if let Some((k, _)) = self.same(g) {
                g += k;
                continue;
            }
            let used = (self.word((g / 64) as usize) >> (g % 64)) as u16;
            if used != 0 && used != u16::MAX {
                if let Some(a) = self.find(n, g.max(from), (g + 16).min(end)) {
                    return Some(a);
                }
            }
            g += 16;
        }
        None
    }
    /// Quanti pezzi separati di `n` blocchi si possono allocare, contando fino a `max`.
    pub fn runs(&self, n: u64, from: u64, end: u64, max: u64) -> u64 {
        if max == 0 {
            return 0;
        }
        let mut got = 0;
        let full = self.free_runs(from, end, |_, len| {
            got += len / n;
            (got >= max).then_some(())
        }, n * 4096);
        if full.is_some() { max } else { got }
    }
}

/// Posti già visitati, su tutti i dischi: una pagina per ogni 128 MB in cui c'è qualcosa.
#[derive(Default)]
pub struct Places(BTreeMap<(u8, u64), Box<[u64; PAGE]>>);

impl Places {
    pub fn get(&self, dev: u8, a: u64) -> bool {
        self.0.get(&(dev, a / BITS)).is_some_and(|p| p[(a % BITS / 64) as usize] >> (a % 64) & 1 == 1)
    }
    pub fn insert(&mut self, dev: u8, a: u64) {
        self.0.entry((dev, a / BITS)).or_insert_with(|| Box::new([0; PAGE]))[(a % BITS / 64) as usize] |= 1 << (a % 64);
    }
    /// Vero se c'era.
    pub fn remove(&mut self, dev: u8, a: u64) -> bool {
        let Some(p) = self.0.get_mut(&(dev, a / BITS)) else { return false };
        let w = &mut p[(a % BITS / 64) as usize];
        let was = *w >> (a % 64) & 1 == 1;
        *w &= !(1 << (a % 64));
        was
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Come una mappa fatta di soli `bool`, qualunque cosa si faccia.
    #[test]
    fn same_as_a_plain_list() {
        let mut s = 7u64;
        let mut rnd = |m: u64| {
            s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (s >> 33) % m
        };
        for n in [100u64, BITS, BITS * 3 + 777] {
            let size = n.div_ceil(64) * 64;
            let (mut b, mut v) = (Bitmap::new(n), alloc::vec![false; size as usize]);
            for step in 0..600 {
                let a = rnd(size);
                let k = [1, 5, 70, 5000, 40_000][rnd(5) as usize].min(size - a);
                let on = rnd(2) == 1;
                if step % 3 == 0 {
                    b.set(a, on);
                    v[a as usize] = on;
                } else {
                    b.set_range(a, k, on);
                    v[a as usize..(a + k) as usize].fill(on);
                }
                if step % 20 != 0 {
                    continue;
                }
                assert!((0..size).all(|i| b.get(i) == v[i as usize]) && !b.get(size));
                let to = rnd(size + 1);
                assert_eq!(b.ones(to), v[..to as usize].iter().filter(|x| **x).count() as u64);
                let want = 1 + rnd(40);
                let (from, end) = (rnd(size), to);
                let fits = |i: u64| i + want <= end && v[i as usize..(i + want) as usize].iter().all(|x| !x);
                assert_eq!(b.find(want, from, end), (from..end.max(from)).find(|i| fits(*i)));
                let (mut runs, mut i) = (0, from);
                while i < end {
                    if fits(i) {
                        runs += 1;
                        i += want;
                    } else {
                        i += 1;
                    }
                }
                assert_eq!(b.runs(want, from, end, u64::MAX), runs);
                assert_eq!(b.runs(want, from, end, 3), runs.min(3));
                let hole = b.find_hole(1 + want % 4, from, end);
                assert!(hole.is_none_or(|a| (a..a + 1 + want % 4).all(|i| !v[i as usize])));
                let mut c = Bitmap::new(n);
                for p in 0..b.pages.len() {
                    c.load(p, &b.page_without(p, &Bitmap::new(n)));
                }
                assert!((0..size).all(|i| c.get(i) == b.get(i)) && c.bytes() == b.bytes());
            }
        }
        // Un disco da 1 TB vuoto o pieno non costa quasi niente.
        let mut b = Bitmap::new(1 << 28);
        assert!(b.bytes() < 200_000);
        b.set_range(0, 1 << 28, true);
        assert!(b.bytes() < 200_000);
    }
}
