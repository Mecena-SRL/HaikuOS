//! I dispositivi comparsi dietro un collegamento nuovo non hanno ancora bus né indirizzi: li si
//! assegna dentro quelli che il firmware ha riservato al ponte Thunderbolt.

/// Spazio di configurazione PCI; `bdf` = bus << 8 | dispositivo << 3 | funzione.
pub trait Cfg {
    fn read(&mut self, bdf: u16, reg: u8) -> u32;
    fn write(&mut self, bdf: u16, reg: u8, v: u32);
}

const BUSES: u8 = 0x18;
const WINDOW: u8 = 0x20;
/// Memoria e bus master.
const ON: u32 = 6;

fn bridge(c: &mut impl Cfg, bdf: u16) -> bool {
    c.read(bdf, 0x0C) >> 16 & 0x7F == 1
}

/// Sotto il ponte `top` configura ciò che non lo è. Ritorna quante funzioni finali ha acceso;
/// 0 se il firmware non ha riservato bus o memoria, o se non c'è niente di nuovo.
pub fn assign(c: &mut impl Cfg, top: u16) -> usize {
    if !bridge(c, top) {
        return 0;
    }
    let (b, w) = (c.read(top, BUSES), c.read(top, WINDOW));
    let (sec, sub) = ((b >> 8) as u8, (b >> 16) as u8);
    let (base, end) = ((w & 0xFFF0) << 16, (w & 0xFFF0_0000) as u64 + 0x10_0000);
    if sec == 0 || base == 0 || base as u64 >= end {
        return 0;
    }
    let mut s = Space { next: base as u64, end, bus: sec, last: sub, done: 0 };
    s.bus(c, sec, 0);
    if s.done > 0 {
        let cmd = c.read(top, 4) & 0xFFFF;
        c.write(top, 4, cmd | ON);
    }
    s.done
}

/// Senza un firmware che l'abbia già fatto (macchine virtuali avviate senza UEFI): tutto il PCI, dal bus 0, con le BAR
/// in `[base, end)` e i bus fino a `last`. Non tocca niente se il bus 0 ha già un indirizzo.
pub fn root(c: &mut impl Cfg, (base, end): (u64, u64), last: u8) -> usize {
    let given = (0..32u16).any(|s| c.read(s << 3, 0) & 0xFFFF != 0xFFFF && !bridge(c, s << 3) && (0x10..0x28).step_by(4).any(|r| c.read(s << 3, r) & !0xF != 0));
    let mut s = Space { next: base, end, bus: 0, last, done: 0 };
    if !given {
        s.bus(c, 0, 0);
    }
    s.done
}

struct Space {
    next: u64,
    end: u64,
    /// Ultimo bus dato, e ultimo che si può dare.
    bus: u8,
    last: u8,
    done: usize,
}

impl Space {
    fn take(&mut self, size: u64) -> Option<u64> {
        let at = self.next.next_multiple_of(size);
        (at + size <= self.end).then(|| {
            self.next = at + size;
            at
        })
    }

    fn bus(&mut self, c: &mut impl Cfg, bus: u8, depth: u8) {
        for slot in 0..32u16 {
            for func in 0..8u16 {
                let bdf = (bus as u16) << 8 | slot << 3 | func;
                if c.read(bdf, 0) & 0xFFFF == 0xFFFF {
                    if func == 0 {
                        break;
                    }
                    continue;
                }
                if bridge(c, bdf) {
                    self.bridge(c, bdf, bus, depth);
                } else {
                    self.function(c, bdf);
                }
                if func == 0 && c.read(bdf, 0x0C) & 0x80_0000 == 0 {
                    break;
                }
            }
        }
    }

    fn bridge(&mut self, c: &mut impl Cfg, bdf: u16, bus: u8, depth: u8) {
        if c.read(bdf, BUSES) >> 8 & 0xFF != 0 || self.bus >= self.last || depth >= 6 {
            return; // già configurato (dal firmware), o non ci sono più bus
        }
        self.bus += 1;
        let sec = self.bus;
        // Finché non si sa cosa c'è sotto, gli passa tutto il resto.
        let head = c.read(bdf, BUSES) & 0xFF00_0000 | bus as u32 | (sec as u32) << 8;
        c.write(bdf, BUSES, head | (self.last as u32) << 16);
        self.next = self.next.next_multiple_of(0x10_0000);
        let from = self.next;
        self.bus(c, sec, depth + 1);
        c.write(bdf, BUSES, head | (self.bus as u32) << 16);
        self.next = self.next.next_multiple_of(0x10_0000).min(self.end);
        // Finestra vuota: base oltre il limite.
        let w = if self.next > from { (from >> 16) as u32 & 0xFFF0 | ((self.next - 1) as u32 & 0xFFF0_0000) } else { 0x0000_FFF0 };
        c.write(bdf, WINDOW, w);
        c.write(bdf, 0x24, 0x0000_FFF0); // niente finestra prefetch: tutto nell'altra
        let cmd = c.read(bdf, 4) & 0xFFFF;
        c.write(bdf, 4, cmd | ON);
    }

    /// BAR di memoria; quelle di I/O si lasciano. Se anche una sola non ci sta, resta spento.
    fn function(&mut self, c: &mut impl Cfg, bdf: u16) {
        let cmd = c.read(bdf, 4) & 0xFFFF;
        if cmd & 2 != 0 {
            return; // già acceso
        }
        let (mut reg, mut got) = (0x10u8, false);
        while reg <= 0x24 {
            let old = c.read(bdf, reg);
            let wide = old & 7 == 4;
            if old & 1 == 0 {
                c.write(bdf, reg, !0);
                let mask = c.read(bdf, reg) & !0xF;
                if mask != 0 {
                    let Some(at) = self.take((!mask).wrapping_add(1) as u64) else { return };
                    c.write(bdf, reg, at as u32);
                    if wide {
                        c.write(bdf, reg + 4, 0);
                    }
                    got = true;
                } else {
                    c.write(bdf, reg, old);
                }
            }
            reg += if wide { 8 } else { 4 };
        }
        if got {
            c.write(bdf, 4, cmd | ON);
            self.done += 1;
        }
    }
}
