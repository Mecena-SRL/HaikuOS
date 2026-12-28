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
static DARK: AtomicU32 = AtomicU32::new(0); // luminosità di prima, a coperchio chiuso

/// Aspetta lo stato dell'SMC: 0x02 ingresso occupato, 0x04 comando in corso.
fn wait(mask: u8, val: u8) -> bool {
    // SAFETY: porta di stato dell'SMC, sola lettura.
    wait_until(10_000, || unsafe { inb(CMD) } & mask == val)
}

/// Un byte verso l'SMC; `busy`: dopo il comando deve risultare «in corso».
fn send(port: u16, b: u8, busy: bool) -> bool {
    let ok = wait(0x02, 0) && (!busy || wait(0x04, 0x04));
    if ok {
        // SAFETY: porte dell'SMC, usate solo dal core 0.
        unsafe { outb(port, b) };
    }
    ok
}

/// Comando `cmd` (0x10 leggi, 0x11 scrivi) sulla chiave `key` di `len` byte.
fn ask(cmd: u8, key: &[u8; 4], len: u8) -> bool {
    send(CMD, cmd, false) && key.iter().all(|&b| send(DATA, b, true)) && send(DATA, len, true)
}

/// Scrive la chiave `LKSB` (due byte: livello, 0).
fn light(level: u8) -> bool {
    ask(0x11, b"LKSB", 2) && send(DATA, level, true) && send(DATA, 0, true) && wait(0x04, 0)
}

/// Giri al minuto della prima ventola (`F0Ac`, in quarti di giro). Le regola l'SMC da sé.
pub fn fan() -> Option<u16> {
    if SMC.load(Relaxed) == 0 || !ask(0x10, b"F0Ac", 2) {
        return None;
    }
    let mut v = [0; 2];
    for b in &mut v {
        if !wait(0x07, 0x05) {
            return None;
        }
        // SAFETY: l'SMC ha un byte pronto.
        *b = unsafe { inb(DATA) };
    }
    Some(u16::from_be_bytes(v) >> 2)
}

/// È un Mac: il ponte host porta il marchio Apple.
pub fn is() -> bool {
    pci::read(0, 0, 0, 0x2C) & 0xFFFF == 0x106B
}

/// Solo sui Mac: altrove non si tocca niente.
pub fn init() {
    if !is() {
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

/// Il PWM dello schermo: indirizzo del registro (chi comanda è il PCH, bit 30 di CTL1, o la CPU) e massimo.
fn pwm(base: usize) -> Option<(*mut u32, u32)> {
    // SAFETY: registri del PWM dentro BAR0.
    let r = |o: usize| unsafe { ((base + o) as *const u32).read_volatile() };
    let max = r(0xC8254) >> 16;
    let reg = if r(0xC8250) & 1 << 30 != 0 { 0xC8254 } else { 0x48254 };
    (max != 0).then_some(((base + reg) as *mut u32, max))
}

/// Livello del PWM a `new`, lasciando il resto del registro.
fn level(reg: *mut u32, new: u32) {
    // SAFETY: `reg` viene da `pwm`.
    unsafe { reg.write_volatile(reg.read_volatile() & !0xFFFF | new) };
}

/// Coperchio, guardato una volta al secondo: chiuso spegne schermo e tasti, aperto li rimette.
/// Non è una sospensione: il Mac resta acceso.
pub fn lid() {
    let gpu = GPU.load(Relaxed);
    if gpu == 0 {
        return;
    }
    let (Some(open), Some((reg, _))) = (crate::battery::lid_open(), pwm(gpu)) else { return };
    let dark = DARK.load(Relaxed);
    // SAFETY: `reg` viene da `pwm`.
    let now = unsafe { reg.read_volatile() } & 0xFFFF;
    if !open && dark == 0 && now != 0 {
        DARK.store(now, Relaxed);
        level(reg, 0);
        light(0);
    } else if open && dark != 0 {
        DARK.store(0, Relaxed);
        level(reg, dark);
        light(KEYS.load(Relaxed) as u8);
    }
}

/// Un passo di luminosità: un decimo del massimo, mai del tutto spento.
fn bright(base: usize, up: bool) {
    let Some((reg, max)) = pwm(base) else { return };
    // SAFETY: `reg` viene da `pwm`.
    let (now, step) = (unsafe { reg.read_volatile() } & 0xFFFF, max / 10);
    level(reg, if up { (now + step).min(max) } else { now.saturating_sub(step).max(max / 20) });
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
