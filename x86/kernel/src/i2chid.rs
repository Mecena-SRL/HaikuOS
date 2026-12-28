//! Touchpad (e mouse e tastiere) su I2C dei portatili: si trovano nell'AML per compatibilità
//! (`PNP0C50`), stanno su un controller DesignWare — Intel LPSS su PCI o in ACPI, AMD in ACPI — e il
//! resto lo fa `haiku_i2chid` dietro la corazza dei registri. I movimenti vanno a `usbhid::feed`.
//! Tutto in polling dal core 0, senza interrupt e senza mai aspettare: anche accensione e reset
//! avanzano a pezzi mentre la scrivania parte.
//!
//! Provata in QEMU solo la ricerca (scripts/test-touchpad.sh): nessun emulatore del controller su
//! x86. Hardware reale: **da verificare**.
use alloc::collections::VecDeque;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use haiku_aml::{crs::Res, Aml, Host, Obj};
use haiku_i2chid::dw::{lpss, Dw, POLICY};
use haiku_i2chid::{ids, skip, Bus, Dev, Event, Role, CID, DSM};
use haiku_nicdrv::cage::Cage;
use haiku_nicdrv::{Hw, W};
use haiku_touch::screen::Touch;

use crate::blkdev::{window, Mmio};
use crate::console::puts;
use crate::{battery, pci, timer, usbhid};

/// Registri del controller. Niente DMA: i dati passano dalle code.
struct Regs(Mmio);

impl Hw for Regs {
    fn read(&mut self, _: W, off: u32) -> u32 {
        self.0.r32(off as usize)
    }
    fn write(&mut self, _: W, off: u32, v: u32) {
        self.0.w32(off as usize, v)
    }
    fn dma_base(&self) -> u64 {
        0
    }
    fn dma_len(&self) -> usize {
        0
    }
    fn dma_read(&mut self, _: usize, _: &mut [u8]) {}
    fn dma_write(&mut self, _: usize, _: &[u8]) {}
    fn now_us(&mut self) -> u64 {
        timer::now_us()
    }
}

/// Un controller: come riaccenderlo dopo la sospensione, e per ogni dispositivo il percorso ACPI, il
/// nome e il registro dove leggere il piedino dell'interrupt (con "attivo basso").
struct Ctl {
    path: Vec<u8>,
    pci: Option<(pci::Dev, pci::Kept)>,
    /// Indirizzo fisico dei registri, se è un blocco LPSS da togliere dal reset.
    lpss: Option<u64>,
    bus: Bus<Cage<Regs>>,
    names: Vec<(Vec<u8>, String)>,
    pins: Vec<Option<(usize, bool)>>,
}

static mut CTLS: Vec<Ctl> = Vec::new();
/// Tocchi sullo schermo che la scrivania non ha ancora letto.
static mut SPOTS: VecDeque<Touch> = VecDeque::new();

fn ctls() -> &'static mut Vec<Ctl> {
    // SAFETY: solo il core 0, dall'avvio e dal giro dell'ingresso, che non rientrano.
    unsafe { &mut *core::ptr::addr_of_mut!(CTLS) }
}

fn dotted(p: &[u8]) -> String {
    let mut s = String::from("\\");
    for (i, c) in p.chunks(4).enumerate() {
        s += if i > 0 { "." } else { "" };
        s += core::str::from_utf8(c).unwrap_or("?").trim_end_matches('_');
    }
    s
}

/// I conteggi del firmware per questa velocità: pacchetto di tre interi (alto, basso, tenuta).
fn counts<H: Host>(a: &mut Aml<H>, c: &[u8], hz: u32) -> Option<(u16, u16, u32)> {
    let name = match hz {
        ..=100_000 => "SSCN",
        100_001..=999_999 => "FMCN",
        _ => "FPCN",
    };
    let Some(Ok(Obj::Pkg(p))) = a.child(c, name, Vec::new()) else { return None };
    let n = |i: usize| if let Some(Obj::Int(v)) = p.get(i) { Some(*v) } else { None };
    Some((n(0)? as u16, n(1)? as u16, n(2)? as u32))
}

fn open<H: Host>(a: &mut Aml<H>, c: &[u8], hz: u32) -> Result<Ctl, String> {
    a.power_on(c);
    let known = a.hid(c).and_then(|h| ids::acpi(&h));
    let (mut clock, base, len, priv_, dev) = match known {
        Some((clock, priv_)) => {
            let mem = a.resources(c).into_iter().find_map(|r| if let Res::Memory { base, len } = r { Some((base, len)) } else { None });
            let (base, len) = mem.ok_or("controller senza registri")?;
            (clock, base, len, priv_, None)
        }
        None => {
            let Some(Ok(Obj::Int(adr))) = a.child(c, "_ADR", Vec::new()) else {
                return Err(format!("controller {} non conosciuto", a.hid(c).unwrap_or_default()));
            };
            let (n, f) = ((adr >> 16) as u8, adr as u8);
            let id = pci::read(0, n, f, 0);
            if id & 0xFFFF != 0x8086 {
                return Err(format!("controller PCI 0:{n:x}.{f} assente o non Intel ({id:08x})"));
            }
            let d = pci::Dev { bus: 0, dev: n, func: f, vendor: 0x8086, class: 0, sub: 0, prog_if: 0 };
            pci::d0(d);
            let (base, len) = pci::bar(d, 0);
            // Solo memoria: niente DMA per questa scheda.
            pci::write(0, n, f, 4, pci::read(0, n, f, 4) & 0xFFFB | 2);
            // Un modello nuovo va bene lo stesso se il firmware dà i tempi: che sia un I2C lo dicono i registri.
            (ids::intel((id >> 16) as u16).unwrap_or_default(), base, len, true, Some((d, pci::save(d))))
        }
    };
    let need = if priv_ { 0x300 } else { 0x100 };
    let at = window(base, len).filter(|_| len >= need).ok_or_else(|| format!("registri a {base:#x} ({len} byte) non raggiungibili"))?;
    let mut hw = Cage::new(Regs(Mmio(at)), POLICY);
    if priv_ && !lpss(&mut hw, base) {
        return Err("il blocco LPSS non è un I2C".into());
    }
    (clock.hz, clock.counts) = (hz, counts(a, c, hz));
    let dw = Dw::new(&mut hw, &clock)?;
    Ok(Ctl { path: c.to_vec(), pci: dev, lpss: priv_.then_some(base), bus: Bus::new(hw, dw), names: Vec::new(), pins: Vec::new() })
}

/// Il piedino dell'interrupt sui chipset AMD: il livello sta nel bit 16 del registro del piedino.
/// Su Intel la mappa cambia a ogni generazione: lì si chiede a tempo.
fn pin<H: Host>(a: &mut Aml<H>, d: &[u8], res: &[Res]) -> Option<(usize, bool)> {
    let (n, low, chip) = res.iter().find_map(|r| if let Res::GpioInt { pins, low, chip } = r { Some((*pins.first()? as u64, *low, chip)) } else { None })?;
    let c = a.locate(chip, d)?;
    if !matches!(a.hid(&c)?.as_str(), "AMDI0030" | "AMDI0031" | "AMD0030") {
        return None;
    }
    let (base, len) = a.resources(&c).into_iter().find_map(|r| if let Res::Memory { base, len } = r { Some((base, len)) } else { None })?;
    (4 * n + 4 <= len).then_some(())?;
    Some((window(base, len)? + 4 * n as usize, low))
}

fn add<H: Host>(a: &mut Aml<H>, d: &[u8]) -> Result<(), String> {
    let hid = a.hid(d).unwrap_or_default();
    if skip(&hid) {
        return Err(format!("{hid}: non è un dispositivo HID"));
    }
    let res = a.resources(d);
    let (addr, hz, bus) = res
        .iter()
        .find_map(|r| if let Res::I2c { addr, ten: false, hz, bus } = r { Some((*addr, *hz, bus)) } else { None })
        .ok_or("nessun indirizzo I2C")?;
    let hz = if hz == 0 { 400_000 } else { hz };
    let c = a.locate(bus, d).ok_or_else(|| format!("controller {bus} assente"))?;
    let k = match ctls().iter().position(|x| x.path == c) {
        Some(k) => k,
        None => {
            let new = open(a, &c, hz)?;
            ctls().push(new);
            ctls().len() - 1
        }
    };
    let reg = match a.dsm(d, DSM, 1, 1) {
        Some(Ok(Obj::Int(v))) => v as u16,
        Some(Err(e)) => return Err(format!("_DSM: {e}")),
        _ => return Err("il firmware non dice dov'è il descrittore".into()),
    };
    a.power_on(d);
    let x = &mut ctls()[k];
    x.pins.push(pin(a, d, &res));
    x.names.push((d.to_vec(), hid));
    x.bus.devs.push(Dev::new(addr, reg));
    Ok(())
}

/// All'avvio, prima dei core secondari (le finestre dei registri si aprono solo allora).
pub fn init() {
    let Some(a) = battery::aml() else { return };
    for d in a.compatible(CID) {
        // Quelli che questo modello non monta: `_STA` lo dice dopo `_INI`.
        if !a.prepare(&d) {
            continue;
        }
        if let Err(e) = add(a, &d) {
            puts(&format!("[i2c-hid] {}: {e}\n", dotted(&d)));
        }
    }
    ctls().retain(|c| !c.names.is_empty());
}

fn give(e: Event) {
    match e {
        Event::Mouse(r) => usbhid::feed(true, &r),
        Event::Keys(k) => usbhid::feed(false, &k),
        Event::Touch(t) => {
            // SAFETY: come in `ctls`. Se nessuno legge (giochi a schermo intero) non cresce.
            let q = unsafe { &mut *core::ptr::addr_of_mut!(SPOTS) };
            if q.len() >= 256 {
                q.clear();
            }
            q.push_back(t);
        }
    }
}

/// Prossimo tocco sullo schermo.
pub fn touched() -> Option<Touch> {
    // SAFETY: come in `ctls`.
    unsafe { (*core::ptr::addr_of_mut!(SPOTS)).pop_front() }
}

pub fn poll() {
    for c in ctls() {
        let pins = &c.pins;
        // SAFETY: registro del piedino, dentro la finestra del controller GPIO aperta da `pin`; sola lettura.
        c.bus.poll(&mut |i| pins[i].map(|(at, low)| (unsafe { (at as *const u32).read_volatile() } >> 16 & 1 == 0) == low), &mut give);
        for (d, (path, hid)) in c.bus.devs.iter_mut().zip(&c.names) {
            if !core::mem::take(&mut d.news) {
                continue;
            }
            let what = match (d.error, d.role()) {
                (Some(e), _) => e,
                (_, Some(Role::Touchpad)) => "touchpad con i gesti",
                (_, Some(Role::Mouse)) => "mouse",
                (_, Some(Role::Keyboard)) => "tastiera",
                (_, Some(Role::Touchscreen)) => "schermo a tocco",
                _ => continue,
            };
            puts(&format!("[i2c-hid] {} {hid} {:04x}:{:04x}: {what}\n", dotted(path), d.desc.vendor, d.desc.product));
        }
    }
}

/// Un tasto della tastiera (codice set 1): per un attimo i nuovi tocchi non contano. Non per i
/// modificatori, che si usano insieme al clic, né per i rilasci.
pub fn typing(code: u8) {
    if code < 0x80 && !matches!(code, 0x1D | 0x2A | 0x36 | 0x38 | 0x5B | 0x5C) {
        let now = timer::now_us();
        ctls().iter_mut().for_each(|c| c.bus.typing(now));
    }
}

/// Dopo S3: controller e dispositivi hanno perso tutto.
pub fn wake() {
    let Some(a) = battery::aml() else { return };
    for c in ctls() {
        a.power_on(&c.path);
        if let Some((d, r)) = c.pci {
            pci::d0(d);
            pci::restore(d, r);
        }
        if let Some(base) = c.lpss {
            lpss(&mut c.bus.hw, base);
        }
        for (d, _) in &c.names {
            a.power_on(d);
        }
        c.bus.restart(&mut give);
    }
}
