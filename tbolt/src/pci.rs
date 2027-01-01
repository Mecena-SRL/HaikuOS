//! I dispositivi comparsi dietro un collegamento nuovo non hanno ancora bus né indirizzi: li si
//! assegna dentro quelli che il firmware ha riservato al ponte Thunderbolt.

/// Spazio di configurazione PCI; `bdf` = bus << 8 | dispositivo << 3 | funzione.
pub trait Cfg {
    fn read(&mut self, bdf: u16, reg: u8) -> u32;
    fn write(&mut self, bdf: u16, reg: u8, v: u32);
}

impl<T: Cfg + ?Sized> Cfg for &mut T {
    fn read(&mut self, bdf: u16, reg: u8) -> u32 {
        (**self).read(bdf, reg)
    }
    fn write(&mut self, bdf: u16, reg: u8, v: u32) {
        (**self).write(bdf, reg, v);
    }
}

const BUSES: u8 = 0x18;
const WINDOW: u8 = 0x20;
/// Memoria e bus master.
const ON: u32 = 6;
/// Ponti in fila: sei dock, il massimo di Thunderbolt, con due ponti ciascuno; il resto è di scorta. Il limite ferma
/// un dispositivo che mostra ponti senza fine.
const DEPTH: u8 = 14;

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
    let mut s = Space { next: base as u64, end, bus: sec, last: sub, ..Space::default() };
    s.bus(c, sec, 0);
    if s.done > 0 {
        let cmd = c.read(top, 4) & 0xFFFF;
        c.write(top, 4, cmd | ON);
    }
    s.done
}

/// Come `assign`, per un dock appena arrivato (niente di già configurato sotto `top`). Lo spazio che avanza
/// si divide fra le sue porte con slot, così ciò che vi si collega dopo trova bus e memoria.
pub fn assign_dock(c: &mut impl Cfg, top: u16) -> usize {
    let done = assign(c, top);
    let (b, w) = (c.read(top, BUSES), c.read(top, WINDOW));
    let (sec, last) = ((b >> 8) as u8, (b >> 16) as u8);
    if done == 0 && !(bridge(c, top) && sec != 0) {
        return 0;
    }
    let (base, end) = (((w & 0xFFF0) as u64) << 16, (w & 0xFFF0_0000) as u64 + 0x10_0000);
    let mut u = Used { bus: sec, next: base, slots: 0 };
    used(c, sec, 0, &mut u);
    if u.slots == 0 || base == 0 || base >= end {
        return done;
    }
    let spare = ((last.saturating_sub(u.bus)) / u.slots, (end.saturating_sub(u.next) / u.slots as u64) & !0xF_FFFF);
    if spare == (0, 0) {
        return done;
    }
    let mut again = |spare| {
        clear(c, sec, 0);
        let mut s = Space { next: base, end, bus: sec, last, spare, ..Space::default() };
        s.bus(c, sec, 0);
        s.done
    };
    let mut n = again(spare);
    if n < done {
        // L'allineamento ha mangiato la scorta: meglio tutto acceso senza.
        n = again((0, 0));
    }
    let cmd = c.read(top, 4) & 0xFFFF;
    c.write(top, 4, cmd | ON);
    n
}

/// Ciò che un dock già configurato occupa, e quante porte con slot ha.
struct Used {
    bus: u8,
    next: u64,
    slots: u8,
}

/// Ogni funzione del bus, con i ponti segnati.
fn each(c: &mut impl Cfg, bus: u8, mut f: impl FnMut(&mut dyn Cfg, u16, bool)) {
    for slot in 0..32u16 {
        for func in 0..8u16 {
            let bdf = (bus as u16) << 8 | slot << 3 | func;
            let here = c.read(bdf, 0) & 0xFFFF != 0xFFFF;
            // Prima di `f`, che può spegnere il ponte.
            let more = here && c.read(bdf, 0x0C) & 0x80_0000 != 0;
            if here {
                let b = c.read(bdf, 0x0C) >> 16 & 0x7F == 1;
                f(c, bdf, b);
            }
            if func == 0 && !more {
                break;
            }
        }
    }
}

fn used(c: &mut impl Cfg, bus: u8, depth: u8, u: &mut Used) {
    each(c, bus, |c, bdf, bridge| {
        let mut c = c;
        if !bridge {
            return;
        }
        let (b, w) = (c.read(bdf, BUSES), c.read(bdf, WINDOW));
        let (sec, sub) = ((b >> 8) as u8, (b >> 16) as u8);
        u.slots = u.slots.saturating_add(slot(&mut c, bdf) as u8);
        u.bus = u.bus.max(sub);
        if w & 0xFFF0 <= w >> 16 & 0xFFF0 {
            u.next = u.next.max((w & 0xFFF0_0000) as u64 + 0x10_0000);
        }
        if sec > bus && depth < DEPTH {
            used(&mut c, sec, depth + 1, u);
        }
    });
}

/// Spegne ciò che c'è sul bus e toglie i numeri ai ponti, dal fondo.
fn clear(c: &mut impl Cfg, bus: u8, depth: u8) {
    each(c, bus, |c, bdf, bridge| {
        let mut c = c;
        let sec = if bridge { (c.read(bdf, BUSES) >> 8) as u8 } else { 0 };
        if sec > bus && depth < DEPTH {
            clear(&mut c, sec, depth + 1);
        }
        let cmd = c.read(bdf, 4) & 0xFFFF;
        c.write(bdf, 4, cmd & !ON);
        if bridge {
            let b = c.read(bdf, BUSES);
            c.write(bdf, BUSES, b & 0xFF00_0000);
        }
    });
}

/// Porta PCIe con uno slot in cui si inserisce a sistema acceso.
fn slot(c: &mut impl Cfg, bdf: u16) -> bool {
    if c.read(bdf, 4) >> 20 & 1 == 0 {
        return false; // nessuna capacità
    }
    let mut at = c.read(bdf, 0x34) as u8 & 0xFC;
    for _ in 0..48 {
        if at < 0x40 {
            return false;
        }
        let head = c.read(bdf, at);
        if head as u8 == 0x10 {
            // Slot presente (registro PCIe, bit 8) e hotplug (Slot Capabilities, bit 6).
            return at <= 0xE8 && head >> 24 & 1 != 0 && c.read(bdf, at + 0x14) >> 6 & 1 != 0;
        }
        at = (head >> 8) as u8 & 0xFC;
    }
    false
}

/// Senza un firmware che l'abbia già fatto (macchine virtuali avviate senza UEFI): tutto il PCI, dal bus 0, con le BAR
/// in `[base, end)` e i bus fino a `last`. Non tocca niente se il bus 0 ha già un indirizzo.
pub fn root(c: &mut impl Cfg, (base, end): (u64, u64), last: u8) -> usize {
    let given = (0..32u16).any(|s| c.read(s << 3, 0) & 0xFFFF != 0xFFFF && !bridge(c, s << 3) && (0x10..0x28).step_by(4).any(|r| c.read(s << 3, r) & !0xF != 0));
    let mut s = Space { next: base, end, bus: 0, last, ..Space::default() };
    if !given {
        s.bus(c, 0, 0);
    }
    s.done
}

#[derive(Default)]
struct Space {
    next: u64,
    end: u64,
    /// Ultimo bus dato, e ultimo che si può dare.
    bus: u8,
    last: u8,
    done: usize,
    /// Bus e memoria in più per ogni porta con slot.
    spare: (u8, u64),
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
        if c.read(bdf, BUSES) >> 8 & 0xFF != 0 || self.bus >= self.last || depth >= DEPTH {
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
        if self.spare != (0, 0) && slot(c, bdf) {
            self.bus = self.bus.saturating_add(self.spare.0).min(self.last);
            self.next = (self.next.next_multiple_of(0x10_0000) + self.spare.1).min(self.end);
        }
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
