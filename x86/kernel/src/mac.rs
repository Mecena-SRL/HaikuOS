//! MacBook Intel: retroilluminazione dei tasti (SMC) e luminosità dello schermo (PWM Intel, fino a
//! Broadwell), su F1/F2 e F5/F6 come in macOS. Con un modificatore restano tasti F.
//! Fatti su porte e registri da Linux (`applesmc`, `i915`); codice nostro. Mai provato su un Mac vero.
use crate::blkdev::{wait_until, window};
use crate::io::{inb, outb};
use crate::pci;
use core::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};

const DATA: u16 = 0x300;
const CMD: u16 = 0x304;

static KEYS: AtomicU32 = AtomicU32::new(80); // luce dei tasti, 0..=255
static SMC: AtomicU32 = AtomicU32::new(0);
static GPU: AtomicUsize = AtomicUsize::new(0); // BAR0 della Intel

/// Aspetta lo stato dell'SMC: 0x02 ingresso occupato, 0x04 comando in corso.
fn wait(mask: u8, val: u8) -> bool {
    // SAFETY: porta di stato dell'SMC, sola lettura.
    wait_until(10_000, || unsafe { inb(CMD) } & mask == val)
}

/// Scrive la chiave `LKSB` (due byte: livello, 0).
fn light(level: u8) -> bool {
    let send = |port: u16, b: u8, busy: bool| {
        let ok = wait(0x02, 0) && (!busy || wait(0x04, 0x04));
        if ok {
            // SAFETY: porte dell'SMC, usate solo dal core 0.
            unsafe { outb(port, b) };
        }
        ok
    };
    send(CMD, 0x11, false) && [b'L', b'K', b'S', b'B', 2, level, 0].iter().all(|&b| send(DATA, b, true)) && wait(0x04, 0)
}

/// Solo sui Mac (il ponte host porta il marchio Apple): altrove non si tocca niente.
pub fn init() {
    if pci::read(0, 0, 0, 0x2C) & 0xFFFF != 0x106B {
        return;
    }
    if light(KEYS.load(Relaxed) as u8) {
        SMC.store(1, Relaxed);
        crate::console::puts("[ok] Mac: luce dei tasti (F5/F6)\n");
    }
    // Ivy Bridge, Haswell e Broadwell: dopo, i registri del PWM sono altri.
    let id = pci::read(0, 2, 0, 0);
    if id & 0xFFFF != 0x8086 || !matches!(id >> 24, 0x01 | 0x04 | 0x0A | 0x0D | 0x16) {
        return;
    }
    let bar = (pci::read(0, 2, 0, 0x14) as u64) << 32 | (pci::read(0, 2, 0, 0x10) & 0xFFFF_FFF0) as u64;
    if let Some(b) = window(bar, 0x10_0000) {
        GPU.store(b as usize, Relaxed);
        crate::console::puts("[ok] Mac: luminosita' (F1/F2)\n");
    }
}

/// Un passo di luminosità: un decimo del massimo, mai del tutto spento.
fn bright(base: usize, up: bool) {
    // SAFETY (lettura e scrittura): registri del PWM dentro BAR0.
    let r = |o: usize| unsafe { ((base + o) as *const u32).read_volatile() };
    let max = r(0xC8254) >> 16;
    if max == 0 {
        return;
    }
    // Chi comanda il PWM: il PCH (bit 30 di CTL1) o la CPU.
    let reg = if r(0xC8250) & 1 << 30 != 0 { 0xC8254 } else { 0x48254 };
    let (old, step) = (r(reg), max / 10);
    let now = old & 0xFFFF;
    let new = if up { (now + step).min(max) } else { now.saturating_sub(step).max(max / 20) };
    unsafe { ((base + reg) as *mut u32).write_volatile(old & !0xFFFF | new) };
}

/// Tasto HID `u` di una tastiera Apple: vero se è servito qui.
pub fn key(u: u8) -> bool {
    let gpu = GPU.load(Relaxed);
    match u {
        0x3A | 0x3B if gpu != 0 => bright(gpu, u == 0x3B),
        0x3E | 0x3F if SMC.load(Relaxed) != 0 => {
            let v = KEYS.load(Relaxed);
            let v = if u == 0x3F { (v + 32).min(255) } else { v.saturating_sub(32) };
            KEYS.store(v, Relaxed);
            light(v as u8);
        }
        _ => return false,
    }
    true
}
