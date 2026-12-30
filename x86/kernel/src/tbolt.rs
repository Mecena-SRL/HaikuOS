//! Thunderbolt sui Mac (`haiku-tbolt`): all'avvio, prima dei driver dei dischi, si aprono i
//! collegamenti PCIe verso ciò che è attaccato e gli si danno bus e indirizzi. Niente collegamento a
//! macchina accesa. Sui PC li apre il firmware ([`pc`]). Mai provato su macchine vere.
use crate::blkdev::{wait_until, window, Dma};
use crate::{console, pci};
use haiku_tbolt::{pci::Cfg, Bus, Nhi};

struct Hw {
    bar: usize,
    mem: Dma,
}

impl Bus for Hw {
    fn r32(&mut self, reg: usize) -> u32 {
        // SAFETY: registri del NHI, dentro la finestra di BAR0 (256 KB).
        unsafe { ((self.bar + reg) as *const u32).read_volatile() }
    }
    fn w32(&mut self, reg: usize, v: u32) {
        // SAFETY: come sopra.
        unsafe { ((self.bar + reg) as *mut u32).write_volatile(v) }
    }
    fn mem(&mut self) -> &mut [u8] {
        self.mem.bytes()
    }
    fn phys(&self) -> u64 {
        self.mem.phys
    }
    fn now_us(&mut self) -> u64 {
        crate::timer::now_us()
    }
}

struct Config;

impl Cfg for Config {
    fn read(&mut self, bdf: u16, reg: u8) -> u32 {
        pci::read((bdf >> 8) as u8, (bdf >> 3) as u8 & 31, bdf as u8 & 7, reg)
    }
    fn write(&mut self, bdf: u16, reg: u8, v: u32) {
        pci::write((bdf >> 8) as u8, (bdf >> 3) as u8 & 31, bdf as u8 & 7, reg, v)
    }
}

/// Cactus Ridge (MacBook Pro di inizio 2013) e Falcon Ridge (fine 2013).
fn is_nhi(d: pci::Dev) -> bool {
    d.vendor == 0x8086 && matches!(pci::read(d.bus, d.dev, d.func, 0) >> 16, 0x1547 | 0x1548 | 0x156A | 0x156C) && d.class == 0x08
}

pub fn init() {
    if pci::read(0, 0, 0, 0x2C) & 0xFFFF != 0x106B {
        return pc::init();
    }
    let mut nhi = None;
    pci::scan(|d| {
        if is_nhi(d) {
            nhi = Some(d);
        }
    });
    let Some(d) = nhi else { return };
    let bar = (pci::read(d.bus, d.dev, d.func, 0x10) & 0xFFFF_FFF0) as u64;
    let (Some(bar), Some(mem)) = (window(bar, 0x4_0000), Dma::new(0)) else { return };
    pci::write(d.bus, d.dev, d.func, 4, pci::read(d.bus, d.dev, d.func, 4) & 0xFFFF | 6);
    let mut n = Nhi::new(Hw { bar: bar as usize, mem });
    let mut new = 0;
    let done = n.scan(|r, fresh| {
        new += fresh as u32;
        console::puts(&alloc::format!("[ok] Thunderbolt: dispositivo {:04x}:{:04x}{}\n", r.vendor, r.device, if fresh { ", PCIe collegato" } else { "" }));
    });
    // Anelli spenti: la memoria torna libera.
    n.bus.w32(haiku_tbolt::TX_OPTIONS, 0);
    n.bus.w32(haiku_tbolt::RX_OPTIONS, 0);
    if let Err(e) = done {
        console::puts(&alloc::format!("[avviso] Thunderbolt: il controller non risponde ({e:?})\n"));
    }
    if new > 0 {
        wait_until(200_000, || false); // il collegamento PCIe si allena
    }
    // La porta del NHI sta accanto a quelle PCIe: i fratelli del suo ponte.
    let mut found = 0;
    let sec = |b, s| pci::read(b, s, 0, 0x18) >> 8 & 0xFF;
    let parent = (0..d.bus).find(|&b| (0..32).any(|s| pci::read(b, s, 0, 0x0C) >> 16 & 0x7F == 1 && sec(b, s) == d.bus as u32));
    for (bus, dev) in parent.into_iter().flat_map(|b| (0..32).map(move |s| (b, s))) {
        if sec(bus, dev) != d.bus as u32 {
            found += haiku_tbolt::pci::assign(&mut Config, (bus as u16) << 8 | (dev as u16) << 3);
        }
    }
    if found > 0 {
        console::puts(&alloc::format!("[ok] Thunderbolt: {found} dispositivi PCIe pronti\n"));
    }
}

pub use pc::{alerts, hooks, poll, sleep, wake};

/// PC Intel: il firmware del controller apre i collegamenti, il sistema dà il permesso
/// (`haiku_tbolt::icm`). Con la feature `usb4`, sui PC con USB4 li apre il sistema (`haiku_tbolt::usb4`). Ciò che compare lo prende `pcie.rs`, come ogni dispositivo inserito a caldo:
/// senza IOMMU resta bloccato, quindi il permesso non si dà nemmeno.
mod pc {
    use super::{Dma, Hw};
    use crate::{console, pci, timer};
    use alloc::format;
    use alloc::string::String;
    use alloc::vec::Vec;
    use haiku_desk::tbolt::{Dispositivo, Ganci, Stato};
    use haiku_tbolt::icm::{family, Family, Icm, Level, Tunnel};
    use haiku_tbolt::usb4::{Cm, Refused};

    /// Registri del controller usati qui: fino a `FW_STS`.
    const BAR_LEN: u64 = 0x4_0000;
    const POLL_US: u64 = 50_000;
    /// Integrati (Intel, dalla decima generazione): richiesta di accensione e «firmware pronto».
    const POWER: u8 = 0xFC;
    const READY: u8 = 0xC8;
    const POWER_US: u64 = 1_500_000;
    const MAX: usize = 4;

    enum Stage {
        /// Il firmware si accende, fino a.
        Power(Hw, u64),
        Run(Icm<Hw>),
        /// Lo comanda il sistema.
        System(Cm<Hw>),
        /// Prima di S3.
        Asleep(Hw, pci::Kept),
        Dead,
        /// Il sistema non lo comanda, e perché.
        No(&'static str),
    }

    struct Pc {
        d: pci::Dev,
        /// `None`: lo comanda il sistema.
        family: Option<Family>,
        stage: Stage,
        /// Dispositivi già annunciati.
        told: Vec<u32>,
    }

    struct State {
        all: Vec<Pc>,
        /// C'è un controller, ma lo dovrebbe comandare il sistema (USB4 di AMD, Intel recenti).
        software: bool,
        alerts: Vec<(String, String)>,
        next: u64,
    }

    static mut S: State = State { all: Vec::new(), software: false, alerts: Vec::new(), next: 0 };

    fn st() -> &'static mut State {
        // SAFETY: un solo core, senza rientri (avvio e ciclo principale).
        unsafe { &mut *core::ptr::addr_of_mut!(S) }
    }

    /// Accende il controller. Quelli integrati vanno svegliati; gli altri sono già accesi.
    fn power(d: pci::Dev, f: Option<Family>, hw: Hw) -> Stage {
        pci::wake(d);
        if f.is_none() {
            return system(hw);
        }
        if f == Some(Family::Integrated) {
            let v = pci::read(d.bus, d.dev, d.func, POWER) & 0x00FF_FFFF;
            pci::write(d.bus, d.dev, d.func, POWER, v | 0x22 << 24 | 2);
        }
        Stage::Power(hw, timer::now_us() + POWER_US)
    }

    /// USB4, PCIe e schermi si chiedono insieme: il controller è uno solo. Senza `_OSC` non c'è nessuno a cui chiedere.
    fn grant() -> u32 {
        use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
        // Una volta sola.
        static GRANT: AtomicU32 = AtomicU32::new(u32::MAX);
        if GRANT.load(Relaxed) == u32::MAX {
            GRANT.store(crate::battery::usb4_control(7).unwrap_or(7), Relaxed);
        }
        GRANT.load(Relaxed)
    }

    /// Prende il comando del controller. Subito, prima dei driver: ciò che il firmware ha aperto si chiude.
    fn system(hw: Hw) -> Stage {
        match Cm::new(hw, || Some(grant()).filter(|g| g & 5 != 0).map(|g| g & 1 != 0)) {
            Ok(c) => {
                console::puts("[ok] USB4: controller comandato dal sistema\n");
                Stage::System(c)
            }
            Err((_, why)) => {
                let why = match why {
                    Refused::Screen => "uno schermo passa da questo controller USB4: resta com'e'",
                    Refused::Firmware => "il firmware non cede il controller USB4",
                    Refused::Silent => "il controller USB4 non risponde",
                };
                console::puts(&format!("[avviso] USB4: {why}\n"));
                Stage::No(why)
            }
        }
    }

    pub fn init() {
        let mut found = Vec::new();
        let s = st();
        pci::scan(|d| {
            let id = (pci::read(d.bus, d.dev, d.func, 0) >> 16) as u16;
            // Nella prova il controller è un pezzo di memoria condivisa (`ivshmem` di QEMU).
            let test = cfg!(feature = "tbolt-test") && (d.vendor, id) == (0x1AF4, 0x1110);
            let usb4 = (d.class, d.sub, d.prog_if) == (0x0C, 3, 0x40) || test && cfg!(feature = "usb4-test");
            match if test && !usb4 { Some(Family::Titan) } else { family(id).filter(|_| d.vendor == 0x8086) } {
                Some(f) if found.len() < MAX => found.push((d, Some(f), id)),
                None if usb4 && cfg!(feature = "usb4") && found.len() < MAX => found.push((d, None, id)),
                None if usb4 => s.software = true,
                _ => {}
            }
        });
        for (d, f, id) in found {
            let (at, len) = pci::bar(d, if cfg!(feature = "tbolt-test") { 2 } else { 0 });
            let Some(bar) = (len >= BAR_LEN).then(|| super::window(at, BAR_LEN)).flatten() else { continue };
            let Some(mem) = Dma::new(0) else { continue };
            if f.is_some() {
                console::puts(&format!("[ok] Thunderbolt: controller {:04x}, comandato dal suo firmware\n", id));
            }
            s.all.push(Pc { d, family: f, stage: power(d, f, Hw { bar, mem }), told: Vec::new() });
        }
        if s.software {
            console::puts("[avviso] USB4: controller comandato dal sistema, da fare\n");
        }
    }

    /// Un giro ogni 50 ms: avvisi del firmware ed esiti dei permessi.
    pub fn poll() {
        let s = st();
        let now = timer::now_us();
        if s.all.is_empty() || now < s.next {
            return;
        }
        s.next = now + POLL_US;
        for p in &mut s.all {
            match core::mem::replace(&mut p.stage, Stage::Dead) {
                Stage::Power(hw, end) => {
                    let Some(f) = p.family else { continue };
                    let up = f != Family::Integrated || pci::read(p.d.bus, p.d.dev, p.d.func, READY) >> 31 != 0;
                    p.stage = if up {
                        Stage::Run(Icm::new(hw, f))
                    } else if now > end {
                        console::puts("[avviso] Thunderbolt: il firmware non si accende\n");
                        Stage::Dead
                    } else {
                        Stage::Power(hw, end)
                    };
                }
                Stage::Run(mut i) => {
                    let was = i.on();
                    if i.poll() {
                        if i.on() && !was {
                            console::puts(&format!("[ok] Thunderbolt: firmware pronto, livello {:?}\n", i.level));
                        }
                        news(firmware(&i), &mut p.told, &mut s.alerts);
                    }
                    if i.off() {
                        console::puts("[avviso] Thunderbolt: il firmware non risponde\n");
                        i.stop();
                    } else {
                        p.stage = Stage::Run(i);
                    }
                }
                Stage::System(mut c) => {
                    if c.poll() {
                        news(system_list(&c), &mut p.told, &mut s.alerts);
                    }
                    p.stage = Stage::System(c);
                }
                other => p.stage = other,
            }
        }
        #[cfg(feature = "tbolt-test")]
        test();
    }

    /// La persona della prova: a ogni avviso dà il permesso, e scrive sulla seriale ciò che vedrebbe.
    /// Staccato il primo dispositivo, sospende: al risveglio tutto deve ripartire da capo.
    #[cfg(feature = "tbolt-test")]
    fn test() {
        static mut SEEN: String = String::new();
        static mut SLEPT: bool = false;
        // SAFETY: un solo core, come `st`.
        let (seen, slept) = unsafe { (&mut *core::ptr::addr_of_mut!(SEEN), &mut *core::ptr::addr_of_mut!(SLEPT)) };
        let now = format!("{:?}", list().map(|v| v.into_iter().map(|d| (d.nome, d.stato)).collect::<Vec<_>>()));
        if *seen != now {
            console::puts(&format!("[tbolt-test] elenco {}\n", now));
            let gone = now == "Ok([])" && seen.contains("Aperto");
            *seen = now;
            if gone && !core::mem::replace(slept, true) {
                console::puts(if crate::acpi::suspend() { "[tbolt-test] risveglio\n" } else { "[tbolt-test] sospensione rifiutata\n" });
            }
        }
        for (_, text) in &st().alerts {
            console::puts(&format!("[tbolt-test] avviso {}\n", text));
            for d in list().unwrap_or_default().iter().filter(|d| d.stato == Stato::Aspetta) {
                console::puts(&format!("[tbolt-test] consenti {:?}\n", allow(d.id)));
            }
        }
        st().alerts.clear();
    }

    /// Un avviso per ogni dispositivo nuovo che aspetta il permesso.
    fn news(all: Vec<Dispositivo>, told: &mut Vec<u32>, out: &mut Vec<(String, String)>) {
        told.retain(|id| all.iter().any(|d| d.id == *id));
        for d in all.into_iter().filter(|d| d.stato == Stato::Aspetta) {
            if !told.contains(&d.id) {
                told.push(d.id);
                out.push(("Dispositivo Thunderbolt".into(), format!("{}: se ti fidi, scrivi «thunderbolt consenti» nel Terminale", d.nome)));
            }
        }
    }

    /// I dispositivi di un controller comandato dal firmware, col numero che dà lui.
    fn firmware(i: &Icm<Hw>) -> Vec<Dispositivo> {
        let state = |t| match t {
            Tunnel::Waiting if i.level == Level::NoPcie => Stato::Vietato,
            Tunnel::Waiting if i.level == Level::Open => Stato::Apre,
            Tunnel::Waiting => Stato::Aspetta,
            Tunnel::Opening => Stato::Apre,
            Tunnel::Open => Stato::Aperto,
            Tunnel::Failed => Stato::Fallito,
        };
        i.devices().map(|d| Dispositivo { id: d.id, nome: called(d.name()), stato: state(d.tunnel) }).collect()
    }

    /// E di uno comandato dal sistema. Chi non ha PCIe non aspetta niente: è solo USB.
    fn system_list(c: &Cm<Hw>) -> Vec<Dispositivo> {
        let state = |d: &haiku_tbolt::usb4::Device| match d.tunnel {
            Tunnel::Open => Stato::Aperto,
            _ if !d.pcie => Stato::Aperto,
            _ if grant() & 4 == 0 => Stato::Vietato,
            _ => Stato::Aspetta,
        };
        c.devices().map(|d| Dispositivo { id: d.id, nome: format!("USB4 {:04x}:{:04x}", d.vendor, d.device), stato: state(&d) }).collect()
    }

    fn called(name: &str) -> String {
        String::from(if name.is_empty() { "Senza nome" } else { name })
    }

    pub fn alerts() -> Vec<(String, String)> {
        core::mem::take(&mut st().alerts)
    }

    /// Prima di S3: il firmware sa che il sistema smette di ascoltare.
    pub fn sleep() {
        for p in &mut st().all {
            p.stage = match core::mem::replace(&mut p.stage, Stage::Dead) {
                Stage::Run(i) => Stage::Asleep(i.stop(), pci::save(p.d)),
                Stage::System(c) => Stage::Asleep(c.stop(), pci::save(p.d)),
                Stage::Power(hw, _) => Stage::Asleep(hw, pci::save(p.d)),
                other => other,
            };
        }
    }

    /// Dopo S3: da capo. Il firmware ridice che cosa è attaccato.
    pub fn wake() {
        for p in &mut st().all {
            p.stage = match core::mem::replace(&mut p.stage, Stage::Dead) {
                Stage::Asleep(hw, k) => {
                    pci::restore(p.d, k);
                    power(p.d, p.family, hw)
                }
                other => other,
            };
        }
    }

    fn list() -> Result<Vec<Dispositivo>, &'static str> {
        let s = st();
        let mut out = Vec::new();
        let (mut on, mut starting, mut no) = (false, false, None);
        for (n, p) in s.all.iter().enumerate() {
            match &p.stage {
                Stage::Run(i) if i.on() => {
                    on = true;
                    out.extend(firmware(i).into_iter().map(|d| Dispositivo { id: number(n, d.id), ..d }));
                }
                Stage::System(c) => {
                    on = true;
                    out.extend(system_list(c).into_iter().map(|d| Dispositivo { id: number(n, d.id), ..d }));
                }
                Stage::Dead => {}
                Stage::No(why) => no = Some(*why),
                _ => starting = true,
            }
        }
        if s.software {
            no = Some("questo controller lo comanda il sistema, non il firmware: non ancora supportato");
        }
        match (on, starting, s.all.is_empty(), no) {
            (true, ..) => Ok(out),
            (_, true, ..) => Err("il controller Thunderbolt si sta accendendo: riprova tra poco"),
            (.., Some(why)) => Err(why),
            (_, _, false, _) => Err("il controller Thunderbolt non risponde"),
            _ => Err("nessun controller Thunderbolt"),
        }
    }

    /// Numero mostrato alla persona: quello del dispositivo e il suo controller.
    fn number(n: usize, id: u32) -> u32 {
        (id - 1) * MAX as u32 + n as u32 + 1
    }

    fn allow(num: u32) -> Result<(), &'static str> {
        // Senza una IOMMU sicura (interrupt compresi) `pcie.rs` lo terrebbe spento, ma il collegamento sarebbe già aperto: meglio di no.
        if !crate::pcie::protected() {
            return Err("serve la protezione DMA: riavvia e scegli «HaikuOS (protezione DMA, in prova)»");
        }
        let (n, id) = ((num.wrapping_sub(1) as usize) % MAX, num.wrapping_sub(1) / MAX as u32 + 1);
        let ok = match st().all.get_mut(n).map(|p| &mut p.stage) {
            Some(Stage::Run(i)) => i.approve(id),
            Some(Stage::System(_)) if grant() & 4 == 0 => return Err("il firmware di questo computer vieta il PCIe sull'USB4"),
            Some(Stage::System(c)) if c.devices().any(|d| d.id == id && d.pcie && d.tunnel != Tunnel::Open) => {
                return c.approve(id).then_some(()).ok_or("il collegamento non si apre: se sta dietro un altro dispositivo, consenti prima quello");
            }
            _ => false,
        };
        ok.then_some(()).ok_or("il dispositivo non aspetta un permesso")
    }

    pub fn hooks() -> Ganci {
        Ganci { elenco: list, consenti: allow }
    }
}
