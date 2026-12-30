//! Mac con processore Intel: ventole, temperature e luce dei tasti (SMC), luce dello schermo (gmux dove
//! le schede grafiche sono due, se no il PWM Intel, fino a Broadwell). F1/F2 e F5/F6 come in macOS; con
//! un modificatore restano tasti F. I controller sono in `haiku-applehw`; qui dove stanno e chi li usa.
//! Fatti sul PWM da Linux (`i915`); codice nostro. SMC provato con quello di QEMU, mai su un Mac vero.
use crate::blkdev::window;
use crate::console::puts;
use crate::io::{inb, inl, outb, outl};
use crate::{battery, pci};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};
use haiku_aml::crs::Res;
use haiku_applehw::gmux::Gmux;
use haiku_applehw::smc::{self, place, Key, Place, Smc};
use haiku_applehw::Regs;

static KEYS: AtomicU32 = AtomicU32::new(80); // luce dei tasti, 0..=255
static GPU: AtomicUsize = AtomicUsize::new(0); // BAR0 della Intel
static DARK: AtomicU32 = AtomicU32::new(0); // luminosità di prima, a coperchio chiuso

/// Registri di un controller: porte del processore o memoria.
enum At {
    Ports(u16),
    Memory(usize),
}
// SAFETY (tutto il blocco): porte e memoria sono quelle che il firmware dichiara per il controller (o
// quelle fisse dell'SMC, solo su un Mac), e gli spiazzamenti li dà `haiku-applehw`, dentro la misura
// controllata in `find`. Le usa solo il core 0.
impl Regs for At {
    fn r8(&mut self, at: u32) -> u8 {
        match self {
            At::Ports(p) => unsafe { inb(*p + at as u16) },
            At::Memory(m) => unsafe { ((*m + at as usize) as *const u8).read_volatile() },
        }
    }
    fn w8(&mut self, at: u32, v: u8) {
        match self {
            At::Ports(p) => unsafe { outb(*p + at as u16, v) },
            At::Memory(m) => unsafe { ((*m + at as usize) as *mut u8).write_volatile(v) },
        }
    }
    fn r32(&mut self, at: u32) -> u32 {
        match self {
            At::Ports(p) => unsafe { inl(*p + at as u16) },
            At::Memory(m) => unsafe { ((*m + at as usize) as *const u32).read_unaligned() },
        }
    }
    fn w32(&mut self, at: u32, v: u32) {
        match self {
            At::Ports(p) => unsafe { outl(*p + at as u16, v) },
            At::Memory(m) => unsafe { ((*m + at as usize) as *mut u32).write_unaligned(v) },
        }
    }
    fn now_us(&mut self) -> u64 {
        crate::timer::now_us()
    }
}

struct Mac {
    smc: Option<Smc<At>>,
    /// La luce dei tasti la regola l'SMC (coi T2 la tastiera, da sé).
    keys: bool,
    fans: usize,
    sensors: Vec<Key>,
    gmux: Option<Gmux<At>>,
}
static mut MAC: Mac = Mac { smc: None, keys: false, fans: 0, sensors: Vec::new(), gmux: None };

fn mac() -> &'static mut Mac {
    // SAFETY: solo il core 0, dall'avvio e dalla scrivania, che non rientrano.
    unsafe { &mut *core::ptr::addr_of_mut!(MAC) }
}

/// Porte e memoria che le tabelle ACPI danno al dispositivo `hid`, se sono abbastanza grandi.
fn find(hid: &str, ports: u8, memory: u64) -> (Option<At>, Option<At>) {
    let Some(a) = battery::aml() else { return (None, None) };
    let Some(d) = a.devices(hid).into_iter().next() else { return (None, None) };
    let (mut p, mut m) = (None, None);
    for r in a.resources(&d) {
        match r {
            Res::Io { base, len } if p.is_none() && len >= ports => p = Some(At::Ports(base)),
            Res::Memory { base, len } if m.is_none() && len >= memory => m = window(base, len.max(16)).map(At::Memory),
            _ => {}
        }
    }
    (p, m)
}

fn light(level: u8) -> bool {
    let m = mac();
    m.keys && m.smc.as_mut().is_some_and(|s| s.keys(level))
}

/// Ventole e gradi per «Informazioni», vuoto se non è un Mac. Le ventole le regola l'SMC da sé.
pub fn detail() -> String {
    let m = mac();
    let mut out = String::new();
    let Some(s) = &mut m.smc else { return out };
    // Di ogni posto il sensore più caldo; il processore lo misura già da sé (`profile::temperature`).
    for (p, name) in [(Place::Gpu, "grafica"), (Place::Memory, "memoria"), (Place::Battery, "batteria")] {
        if let Some(t) = m.sensors.iter().filter(|k| place(k) == p).filter_map(|k| s.degrees(k)).max() {
            out += &format!(" · {name} {t} °C");
        }
    }
    for i in 0..m.fans {
        if let Some(f) = s.fan(i) {
            out += &if m.fans == 1 { format!(" · ventola {} giri/min", f.now) } else { format!(" · ventola {} {} giri/min", i + 1, f.now) };
        }
    }
    out
}

/// Giri al minuto della prima ventola, per il Monitor attività.
pub fn fan() -> Option<u16> {
    mac().smc.as_mut()?.fan(0).map(|f| f.now as u16)
}

/// È un Mac: il ponte host porta il marchio Apple.
pub fn is() -> bool {
    pci::read(0, 0, 0, 0x2C) & 0xFFFF == 0x106B
}

/// Su un Mac (il ponte host porta il marchio Apple) o dove le tabelle ACPI dichiarano i suoi
/// controller: altrove non si tocca niente.
pub fn init() {
    let apple = is();
    let m = mac();
    let (ports, memory) = find("APP0001", 32, smc::MEMORY);
    m.smc = memory.and_then(Smc::memory).or_else(|| ports.or(apple.then_some(At::Ports(0x300))).and_then(Smc::ports));
    if let Some(s) = &mut m.smc {
        m.keys = s.has_keys();
        m.fans = s.fans();
        let mut found = [[0; 4]; 64];
        let n = s.sensors(&mut found);
        m.sensors = found[..n].to_vec();
        let mut v = [0; 6];
        s.read(b"REV ", &mut v);
        let way = if s.in_memory() { "memoria" } else { "porte" };
        puts(&format!("[ok] Mac: SMC {:x}.{:x}{:x} ({way}), ventole {}, sensori {n}\n", v[0], v[1], v[2], m.fans));
        if light(KEYS.load(Relaxed) as u8) {
            puts("[ok] Mac: luce dei tasti (F5/F6)\n");
        }
    }
    // Otto byte dichiarati, sedici usati.
    let (ports, memory) = find("APP000B", 0x78, 8);
    m.gmux = ports.and_then(|p| Gmux::new(p, false)).or_else(|| memory.and_then(|p| Gmux::new(p, true)));
    if let Some(g) = &mut m.gmux {
        let [a, b, c] = g.version;
        let who = if g.discrete() == Some(true) { "aggiuntiva" } else { "nel processore" };
        puts(&format!("[ok] Mac: gmux {a}.{b}.{c}, schermo sulla scheda grafica {who}, luminosita' (F1/F2)\n"));
        return;
    }
    // Ivy Bridge, Haswell e Broadwell: dopo, i registri del PWM sono altri.
    let id = pci::read(0, 2, 0, 0);
    if !apple || id & 0xFFFF != 0x8086 || !matches!(id >> 24, 0x01 | 0x04 | 0x0A | 0x0D | 0x16) {
        return;
    }
    let bar = (pci::read(0, 2, 0, 0x14) as u64) << 32 | (pci::read(0, 2, 0, 0x10) & 0xFFFF_FFF0) as u64;
    if let Some(b) = window(bar, 0x10_0000) {
        GPU.store(b as usize, Relaxed);
        puts("[ok] Mac: luminosita' (F1/F2)\n");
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

/// La luce dello schermo adesso e il suo massimo.
fn screen() -> Option<(u32, u32)> {
    if let Some(g) = &mut mac().gmux {
        return Some((g.light()?, g.max()));
    }
    let (reg, max) = pwm(Some(GPU.load(Relaxed)).filter(|&b| b != 0)?)?;
    // SAFETY: `reg` viene da `pwm`.
    Some((unsafe { reg.read_volatile() } & 0xFFFF, max))
}
fn set_screen(v: u32) {
    if let Some(g) = &mut mac().gmux {
        g.set_light(v);
    } else if let Some((reg, _)) = pwm(GPU.load(Relaxed)) {
        level(reg, v);
    }
}

/// Coperchio, guardato una volta al secondo: chiuso spegne schermo e tasti, aperto li rimette.
/// Non è una sospensione: il Mac resta acceso.
pub fn lid() {
    if GPU.load(Relaxed) == 0 && mac().gmux.is_none() {
        return;
    }
    let Some(open) = battery::lid_open() else { return };
    let dark = DARK.load(Relaxed);
    if !open && dark == 0 {
        if let Some((now, _)) = screen().filter(|s| s.0 != 0) {
            DARK.store(now, Relaxed);
            set_screen(0);
            light(0);
        }
    } else if open && dark != 0 {
        DARK.store(0, Relaxed);
        set_screen(dark);
        light(KEYS.load(Relaxed) as u8);
    }
}

/// Tasto HID `u` di una tastiera Apple: vero se è servito qui.
pub fn key(u: u8) -> bool {
    match u {
        // Un passo è un decimo del massimo; mai del tutto spento.
        0x3A | 0x3B => {
            let Some((now, max)) = screen() else { return false };
            set_screen(if u == 0x3B { (now + max / 10).min(max) } else { now.saturating_sub(max / 10).max(max / 20) });
        }
        0x3E | 0x3F if mac().keys => {
            let v = KEYS.load(Relaxed);
            let v = if u == 0x3F { (v + 32).min(255) } else { v.saturating_sub(32) };
            KEYS.store(v, Relaxed);
            light(v as u8);
        }
        _ => return false,
    }
    true
}
