//! BAR: misura (scrivendo tutti 1) e assegnazione degli indirizzi dentro la finestra di memoria
//! del bridge padre. Serve dopo un hotplug: il firmware non ha assegnato nulla al nuovo dispositivo.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bar {
    pub index: u8,
    pub size: u64,
    pub io: bool,
    pub wide: bool,
    pub prefetch: bool,
}

/// Decodifica una BAR dal valore originale e da quello letto dopo aver scritto tutti 1.
/// `hi` = registro alto letto dopo la prova, per le BAR a 64 bit. `None` = BAR non implementata.
pub fn decode(index: u8, orig: u32, probe: u32, hi: Option<u32>) -> Option<Bar> {
    let io = orig & 1 != 0;
    let wide = !io && (orig >> 1) & 3 == 2;
    let mask = if io { probe & !3 } else { probe & !0xF } as u64;
    let full = match (wide, hi) {
        (true, Some(h)) => (h as u64) << 32 | mask,
        _ => mask | if io { 0xFFFF_0000 } else { 0 } | 0xFFFF_FFFF_0000_0000,
    };
    if mask == 0 && !(wide && full != 0) {
        return None;
    }
    let size = (!full).wrapping_add(1);
    (size != 0).then_some(Bar { index, size, io, wide, prefetch: !io && orig & 8 != 0 })
}

/// Finestra di memoria di un bridge (registro 0x20: base 31:20 nei bit 15:4, limite nei bit 31:20).
pub fn mem_window(reg: u32) -> Option<(u64, u64)> {
    let base = ((reg & 0xFFF0) as u64) << 16;
    let limit = ((reg >> 16 & 0xFFF0) as u64) << 16 | 0xF_FFFF;
    (base < limit).then_some((base, limit + 1))
}

/// Finestra prefetchable (0x24 con le parti alte 0x28/0x2C se a 64 bit).
pub fn pref_window(reg: u32, base_hi: u32, limit_hi: u32) -> Option<(u64, u64)> {
    let wide = reg & 0xF == 1;
    let (bh, lh) = if wide { (base_hi as u64, limit_hi as u64) } else { (0, 0) };
    let base = bh << 32 | ((reg & 0xFFF0) as u64) << 16;
    let limit = lh << 32 | ((reg >> 16 & 0xFFF0) as u64) << 16 | 0xF_FFFF;
    (base < limit).then_some((base, limit + 1))
}

/// Allocatore a salire dentro una finestra `[start, end)`: ogni BAR allineata alla sua dimensione.
#[derive(Clone, Copy, Debug)]
pub struct Window {
    next: u64,
    end: u64,
}

impl Window {
    pub fn new(start: u64, end: u64) -> Self {
        Window { next: start, end }
    }
    pub fn alloc(&mut self, size: u64) -> Option<u64> {
        let size = size.max(4096); // mai due BAR nella stessa pagina: la mappa per pagine resta separata
        if !size.is_power_of_two() {
            return None;
        }
        let a = self.next.checked_add(size - 1)? & !(size - 1);
        let e = a.checked_add(size)?;
        (e <= self.end).then(|| {
            self.next = e;
            a
        })
    }
}

/// Assegna le BAR di memoria (dalla più grande, per sprecare meno allineamento). `out[i]` =
/// indirizzo per `bars[i]`, `None` se non entra (o è di I/O: non assegnate qui).
pub fn assign(bars: &[Bar], w: &mut Window, out: &mut [Option<u64>]) {
    let mut order: [usize; 6] = [0, 1, 2, 3, 4, 5];
    let n = bars.len().min(6);
    order[..n].sort_unstable_by(|a, b| bars[*b].size.cmp(&bars[*a].size));
    for &i in &order[..n] {
        if let Some(o) = out.get_mut(i) {
            *o = if bars[i].io { None } else { w.alloc(bars[i].size) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn misura() {
        // 32 bit da 1 MB, non prefetchable.
        assert_eq!(decode(0, 0, 0xFFF0_0000, None), Some(Bar { index: 0, size: 1 << 20, io: false, wide: false, prefetch: false }));
        // 64 bit prefetchable da 16 GB.
        let b = decode(2, 0xC, 0x0000_000C, Some(0xFFFF_FFFC)).unwrap();
        assert_eq!((b.size, b.wide, b.prefetch), (16 << 30, true, true));
        // I/O da 32 byte.
        assert_eq!(decode(4, 1, 0xFFFF_FFE1, None).unwrap().size, 32);
        assert_eq!(decode(1, 0, 0, None), None);
    }

    #[test]
    fn finestre() {
        // Base 0xFE80_0000, limite 0xFE9F_FFFF.
        assert_eq!(mem_window(0xFE90_FE80), Some((0xFE80_0000, 0xFEA0_0000)));
        assert_eq!(mem_window(0x0000_FFF0), None, "base > limite: finestra chiusa");
        assert_eq!(pref_window(0x0011_0011, 0x8, 0x8), Some((0x8_0010_0000, 0x8_0020_0000)));
    }

    #[test]
    fn assegna_allineato() {
        let bars = [
            decode(0, 0, 0xFFFF_F000, None).unwrap(), // 4 KB
            decode(1, 0, 0xFFF0_0000, None).unwrap(), // 1 MB
            decode(2, 1, 0xFFFF_FFE1, None).unwrap(), // I/O
        ];
        let mut w = Window::new(0xFE80_0000, 0xFEA0_0000);
        let mut out = [None; 3];
        assign(&bars, &mut w, &mut out);
        assert_eq!(out, [Some(0xFE90_0000), Some(0xFE80_0000), None]);
        let mut tiny = Window::new(0x1000, 0x2000);
        assert_eq!(tiny.alloc(1 << 20), None);
        assert_eq!(tiny.alloc(16), Some(0x1000));
        assert_eq!(tiny.alloc(16), None, "4 KB minimi per BAR");
    }
}
