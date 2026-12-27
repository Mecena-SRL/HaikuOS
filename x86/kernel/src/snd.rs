//! Il suono nel kernel (docs/audio.md): trova le schede sul PCI e fa girare il motore `haudio`
//! dentro l'interrupt del timer, un millesimo alla volta, anche mentre la scrivania disegna o
//! un'app calcola. Chi suona scrive in un tubo e non aspetta mai la scheda.
//!
//! Il motore si tocca dal ciclo principale con `with`, e dal giro: nell'interrupt del core 0 (`tick`, che se
//! trova occupato lascia il giro a `with`), o su un core tutto suo quando qualcuno suona dal vivo (`hand`).

use alloc::{boxed::Box, format, string::String, sync::Arc, vec::Vec};
use core::sync::atomic::{AtomicBool, AtomicI32, AtomicPtr, AtomicU64, AtomicUsize, Ordering::{Acquire, Relaxed, Release, SeqCst}};

use haudio::ac97::{self, Ac97};
use haudio::engine::{Dev, Ear, Engine, Play, Source, To, UNITY};
use haudio::fmt::Fmt;
use haudio::hal::{Bus, Card, Config, Mem};
use haudio::hda::Hda;
use haudio::midi::{Heard, Msg};
use haudio::pipe::Pipe;
use haiku_desk::suono::{Cosa, Fonte, Voce};
use haiku_gpu::host::{Dma, Host};
use haiku_virtio::Caps;
use haudio::virtio::{self, Virtio, Way};

use crate::gpus::Kern;
use crate::smp::{self, POOL};
use crate::{blkdev, idt, io, pci, timer};

/// Frequenza di chi suona nel sistema (voce, Studio): il motore la porta a quella della scheda.
pub const RATE: u32 = 48_000;
/// Il sistema come app, nelle quote.
pub const SYSTEM: u16 = 0;

static mut ENGINE: Option<Engine> = None;
/// Schede e loro configurazione PCI: dopo S3 va riscritta.
static mut CARDS: Vec<(pci::Dev, pci::Kept)> = Vec::new();
static BUSY: AtomicBool = AtomicBool::new(false);
static MISSED: AtomicBool = AtomicBool::new(false);
/// Quanti suonano o si ascoltano dal vivo, il core che per loro fa i giri (0: l'interrupt), e se ne sta facendo uno.
static LIVE: AtomicUsize = AtomicUsize::new(0);
static HAND: AtomicUsize = AtomicUsize::new(0);
static TURNING: AtomicBool = AtomicBool::new(false);
/// Istante dell'ultimo giro (0 = fermo), e misure: giri, nanosecondi in tutto, il giro più lungo.
static LAST: AtomicU64 = AtomicU64::new(0);
static TURNS: AtomicU64 = AtomicU64::new(0);
static SPENT: AtomicU64 = AtomicU64::new(0);
static WORST: AtomicU64 = AtomicU64::new(0);
/// La pausa più lunga fra due giri (µs).
static PAUSE: AtomicU64 = AtomicU64::new(0);

/// I registri di una scheda: in memoria, o porte di I/O (mixer e controller dell'AC97).
enum Regs {
    Mem(usize),
    Io(u16, u16),
}

impl Regs {
    fn port(a: u16, m: u16, off: usize) -> u16 {
        if off < ac97::CTL { a + off as u16 } else { m + (off - ac97::CTL) as u16 }
    }
}

// SAFETY dei blocchi qui sotto: BAR della scheda, verificata in `card`; `off` lo dà il suo driver.
impl Bus for Regs {
    fn read(&self, off: usize, size: u8) -> u32 {
        unsafe {
            match (self, size) {
                (Regs::Mem(b), 1) => ((b + off) as *const u8).read_volatile() as u32,
                (Regs::Mem(b), 2) => ((b + off) as *const u16).read_volatile() as u32,
                (Regs::Mem(b), _) => ((b + off) as *const u32).read_volatile(),
                (&Regs::Io(a, m), 1) => io::inb(Self::port(a, m, off)) as u32,
                (&Regs::Io(a, m), 2) => io::inw(Self::port(a, m, off)) as u32,
                (&Regs::Io(a, m), _) => io::inl(Self::port(a, m, off)),
            }
        }
    }

    fn write(&self, off: usize, size: u8, v: u32) {
        unsafe {
            match (self, size) {
                (Regs::Mem(b), 1) => ((b + off) as *mut u8).write_volatile(v as u8),
                (Regs::Mem(b), 2) => ((b + off) as *mut u16).write_volatile(v as u16),
                (Regs::Mem(b), _) => ((b + off) as *mut u32).write_volatile(v),
                (&Regs::Io(a, m), 1) => io::outb(Self::port(a, m, off), v as u8),
                (&Regs::Io(a, m), 2) => io::outw(Self::port(a, m, off), v as u16),
                (&Regs::Io(a, m), _) => io::outl(Self::port(a, m, off), v),
            }
        }
    }

    fn dma(&mut self, bytes: usize) -> Option<Mem> {
        dma(bytes)
    }

    fn free(&mut self, m: Mem) {
        free(m);
    }

    fn now_us(&self) -> u64 {
        timer::now_us()
    }
}

pub fn dma(bytes: usize) -> Option<Mem> {
    Kern.dma(bytes).map(|d| Mem { at: d.at(), bus: d.bus, len: d.len() })
}

pub fn free(m: Mem) {
    // SAFETY: gli stessi valori dati da `dma`.
    Kern.free(unsafe { Dma::new(m.at, m.len, m.bus) });
}

/// La scheda legge e scrive la RAM passando dalle cache della CPU: niente copie vecchie nell'anello.
fn coherent(d: pci::Dev) {
    let edit = |reg: u8, clear: u32, set: u32| pci::write(d.bus, d.dev, d.func, reg, pci::read(d.bus, d.dev, d.func, reg) & !clear | set);
    let mut cap = pci::read(d.bus, d.dev, d.func, 0x34) as u8 & 0xFC;
    for _ in 0..48 {
        let head = if cap == 0 { break } else { pci::read(d.bus, d.dev, d.func, cap) };
        if head as u8 == 0x10 {
            edit(cap + 8, 1 << 11 | 0xF << 16, 0); // PCI Express: "no snoop" spento, stati intatti
        }
        cap = (head >> 8) as u8 & 0xFC;
    }
    // Le parti fuori standard: classe di traffico (Intel), snoop (chipset AMD, NVIDIA).
    match d.vendor {
        0x8086 => edit(0x44, 7, 0),
        0x1002 | 0x1022 if d.func != 1 => edit(0x40, 7 << 16, 2 << 16),
        0x10DE => edit(0x4C, 0, 0xF << 16),
        _ => {}
    }
}

/// I registri di una scheda virtio, ognuno dov'è davvero.
fn way(d: pci::Dev) -> Option<Way> {
    let mut cfg = [0; 256];
    for (i, w) in cfg.chunks_exact_mut(4).enumerate() {
        w.copy_from_slice(&pci::read(d.bus, d.dev, d.func, 4 * i as u8).to_le_bytes());
    }
    let c = Caps::parse(&cfg).ok()?;
    let at = |c: haiku_virtio::Cap| blkdev::window(pci::bar(d, Some(c.bar).filter(|n| *n < 6)?).0 + c.offset as u64, c.length as u64);
    Some(Way::Pci { common: at(c.common)?, bell: at(c.notify)?, step: c.notify_mult as usize, conf: at(c.device?)? })
}

fn card(d: pci::Dev) -> Option<Box<dyn Card>> {
    let bar = |r| pci::read(d.bus, d.dev, d.func, r);
    let (lo, hi) = (bar(0x10), bar(0x14));
    pci::write(d.bus, d.dev, d.func, 4, bar(4) & 0xFFFF | 0b111);
    match d.sub {
        _ if d.vendor == haiku_virtio::VENDOR && bar(0) >> 16 == virtio::PCI as u32 => Some(Box::new(Virtio::new(Box::new(Regs::Mem(0)), way(d)?)?)),
        0x01 if d.vendor == 0x106B => crate::bce::sound(d),
        // I portatili Intel dal 2018 si dichiarano 01 (hanno anche un DSP), ma il controller è lo stesso.
        0x03 | 0x01 if lo & 1 == 0 && (d.sub == 3 || d.vendor == 0x8086) => {
            let at = (lo & !15) as u64 | if lo & 6 == 4 { (hi as u64) << 32 } else { 0 };
            let at = blkdev::window(at, 0x4000)?;
            coherent(d);
            Some(Box::new(Hda::new(Box::new(Regs::Mem(at)))?))
        }
        0x01 if lo & hi & 1 != 0 => Some(Box::new(Ac97::new(Box::new(Regs::Io(lo as u16 & !3, hi as u16 & !3)))?)),
        _ => None,
    }
}

/// Trova e accende le schede. Dopo l'APIC, prima degli altri core (`blkdev::window`).
pub fn init() {
    let mut found = Vec::new();
    pci::scan(|d| if d.class == 4 { found.push(d) });
    let mut e = Engine::new();
    for d in found {
        let Some(mut c) = card(d) else {
            let id = (pci::read(d.bus, d.dev, d.func, 0) >> 16) as u16;
            let what = haudio::catalog::card(d.vendor, id).unwrap_or("sconosciuta");
            kprintln!(&format!("[avviso] scheda audio {:04x}:{id:04x} senza driver o muta: {what}", d.vendor));
            continue;
        };
        introduce(&mut *c);
        // SAFETY: solo qui e in `wake`, sul core 0.
        unsafe { (*core::ptr::addr_of_mut!(CARDS)).push((d, pci::save(d))) };
        e.add_card(c);
    }
    if e.ports().next().is_some() {
        install(e);
    }
    crate::usbhid::sounds();
    if cfg!(feature = "audio-test") && with(|_| ()).is_some() {
        selftest();
    }
}

/// Dice che scheda è, e nelle prove la mette alla prova.
fn introduce(c: &mut dyn Card) {
    let keys = c.keys().iter().filter(|k| **k).count();
    kprintln!(&format!("[ok] audio {}: {} porte, {keys} ingressi e {} uscite MIDI", c.name(), c.ports().len(), c.keys().len() - keys));
    for p in c.ports() {
        let top = haudio::hal::RATES.iter().enumerate().rfind(|(i, _)| p.rates >> i & 1 != 0).map_or(0, |r| *r.1);
        let bits = Fmt::ALL.iter().filter(|f| p.fmts & f.bit() != 0).map(|f| f.bits()).max().unwrap_or(0);
        let way = if p.input { "ingresso" } else { "uscita" };
        let on = if p.plugged { "" } else { ", niente collegato" };
        kprintln!(&format!("[audio]   {way} {}: fino a {} canali, {top} Hz, {bits} bit{on}", p.kind.name(), 32 - p.ch.leading_zeros()));
    }
    if cfg!(feature = "audio-test") {
        conform(c);
    }
}

fn install(e: Engine) {
    // SAFETY: l'interrupt lo guarda, ma prima di qui trovava `None` e non può entrare a metà.
    BUSY.store(true, Relaxed);
    unsafe { *core::ptr::addr_of_mut!(ENGINE) = Some(e) };
    BUSY.store(false, Relaxed);
}

/// Una scheda arrivata dopo (USB).
pub fn add(mut c: Box<dyn Card>) {
    introduce(&mut *c);
    if with(|_| ()).is_none() {
        install(Engine::new());
        haiku_desk::porte::ridici();
    }
    with(|e| e.add_card(c));
}

/// Le porte per Impostazioni › Suono.
pub static PORTS: haiku_desk::porte::Motore = haiku_desk::porte::Motore {
    porte: || {
        use haiku_desk::porte::{Cosa, Porta};
        use haudio::hal::Kind;
        let cosa = |k| match k {
            Kind::Speaker => Cosa::Altoparlanti,
            Kind::Headphones => Cosa::Cuffie,
            Kind::Mic => Cosa::Microfono,
            Kind::Line => Cosa::Linea,
            Kind::Usb => Cosa::Usb,
            Kind::Bluetooth => Cosa::Bluetooth,
            Kind::Hdmi => Cosa::Hdmi,
            Kind::Digital => Cosa::Digitale,
            Kind::Virtual => Cosa::Altro,
        };
        with(|e| {
            let used = [false, true].map(|i| e.default_port(i));
            let port = |(d, name, p): (Dev, &str, &haudio::hal::Port)| Porta { scheda: name.into(), numero: d.port, cosa: cosa(p.kind), ingresso: p.input, collegata: p.plugged, usata: used.contains(&Some(d)) };
            e.ports().map(port).collect()
        })
        .unwrap_or_default()
    },
    scegli: |input, p| _ = with(|e| e.choose(input, p.map(|(name, port)| (name.as_str(), *port)))),
};

/// Le schede che suonano, per «Informazioni».
pub fn names() -> Vec<String> {
    with(|e| e.cards().map(String::from).collect()).unwrap_or_default()
}

/// Il motore, dal ciclo principale. `None` se non ci sono schede.
pub fn with<R>(f: impl FnOnce(&mut Engine) -> R) -> Option<R> {
    let was = BUSY.swap(true, SeqCst);
    while TURNING.load(SeqCst) {
        core::hint::spin_loop();
    }
    // SAFETY: core 0, e con `BUSY` acceso i giri non lo toccano.
    let r = unsafe { (*core::ptr::addr_of_mut!(ENGINE)).as_mut() }.map(|e| {
        let r = f(e);
        if MISSED.swap(false, Relaxed) {
            turn(e);
        }
        r
    });
    BUSY.store(was, SeqCst);
    r
}

fn turn(e: &mut Engine) {
    if !e.busy() {
        return LAST.store(0, Relaxed);
    }
    let t0 = timer::now_ns();
    let last = LAST.swap(t0, Relaxed);
    let dt = if last == 0 { 1000 } else { t0.saturating_sub(last) / 1000 };
    e.tick(dt);
    let ns = timer::now_ns() - t0;
    TURNS.fetch_add(1, Relaxed);
    SPENT.fetch_add(ns, Relaxed);
    WORST.fetch_max(ns, Relaxed);
    PAUSE.fetch_max(dt, Relaxed);
}

/// Dall'interrupt del timer sul core 0, ogni millesimo.
pub fn tick() {
    if HAND.load(Acquire) == 0 {
        if BUSY.load(Relaxed) {
            return MISSED.store(true, Relaxed);
        }
        // SAFETY: interrupt sul core 0, `BUSY` dice che il ciclo principale non lo sta usando, e nessun core fa i giri.
        if let Some(e) = unsafe { (*core::ptr::addr_of_mut!(ENGINE)).as_mut() } {
            turn(e);
        }
    }
    for (c, p) in COOKS.iter().enumerate() {
        // SAFETY: il tubo resta in vita finché è scritto qui, e lo toglie il ciclo principale di questo core.
        if unsafe { p.load(Relaxed).as_ref() }.is_some_and(|p| p.len() < p.cap() / 2) {
            smp::wake_one(c as u32);
        }
    }
    crate::usersnd::tick();
}

/// Giri per millesimo quando qualcuno suona dal vivo.
const QUICK: u32 = 4;

/// Il lavoro di un core finché qualcuno suona dal vivo: solo giri, più fitti, senza chi disegna in mezzo.
fn hand(_: usize) -> usize {
    smp::slice_timer(QUICK);
    while LIVE.load(Acquire) > 0 {
        TURNING.store(true, SeqCst);
        if !BUSY.load(SeqCst) {
            // SAFETY: `with` aspetta che `TURNING` si spenga, e l'interrupt del core 0 vede `HAND`.
            if let Some(e) = unsafe { (*core::ptr::addr_of_mut!(ENGINE)).as_mut() } {
                turn(e);
            }
        }
        TURNING.store(false, SeqCst);
        // SAFETY: come in `cook`; sveglia il timer di questo core.
        unsafe { core::arch::asm!("sti", "hlt", "cli", options(nomem, nostack)) };
    }
    smp::slice_timer(0);
    0
}

/// Dà i giri a un core se qualcuno suona dal vivo, e se li riprende quando ha finito. Con meno di tre core restano
/// all'interrupt: l'altro serve al brano.
fn hands() {
    let (live, c) = (LIVE.load(Relaxed) > 0, HAND.load(Relaxed));
    if live && c == 0 && smp::online(2) {
        let Some(c) = borrow() else { return };
        HAND.store(c, Release);
        if POOL.submit(c, hand, 0) {
            smp::wake_one(c as u32);
        } else {
            // Ci gira ancora un'app: si riprova fra poco.
            HAND.store(0, Release);
            crate::cpumk::lend(c, false);
        }
    } else if !live && c != 0 {
        smp::wake_one(c as u32);
        while POOL.take(c).is_none() {
            core::hint::spin_loop();
        }
        HAND.store(0, Release);
        crate::cpumk::lend(c, false);
    }
}

/// Toglie alle app il core meno occupato, fra quelli che non suonano già.
fn borrow() -> Option<usize> {
    let free = |c: &usize| smp::online(*c) && HAND.load(Relaxed) != *c && COOKS[*c].load(Relaxed).is_null();
    let c = (1..idt::CPUS).rev().filter(free).min_by_key(|&c| POOL.busy(c))?;
    crate::cpumk::lend(c, true);
    Some(c)
}

/// Un motore c'è (le schede possono anche essere andate via).
pub fn ready() -> bool {
    // SAFETY: solo lettura di un `Option` che diventa `Some` una volta, all'avvio o quando arriva la prima scheda.
    unsafe { (*core::ptr::addr_of!(ENGINE)).is_some() }
}

/// Dal ciclo della scrivania: suoni finiti, porte a riposo, prese collegate o tolte.
pub fn poll() {
    crate::usersnd::poll();
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let now = timer::now_us();
    if now >= NEXT.load(Relaxed) {
        NEXT.store(now + 50_000, Relaxed);
        haiku_desk::suono::set_registra(with(|e| {
            e.rest();
            e.recording()
        }) == Some(true));
        hands();
        crate::synth::poll();
        if crate::usbhid::sounds() && cfg!(feature = "audio-test") {
            selftest();
        }
    }
}

/// Prima di S3: schede ferme, e il giro aspetta `wake`.
#[cfg_attr(not(feature = "prova-s3"), allow(dead_code))]
pub fn sleep() {
    crate::synth::settle();
    (0..idt::CPUS).for_each(halt); // ripartono da `Voce::ms`
    let live = LIVE.swap(0, Release);
    hands(); // riparte da `poll`
    LIVE.store(live, Release);
    with(|e| e.sleep());
    BUSY.store(true, Relaxed);
}

#[cfg_attr(not(feature = "prova-s3"), allow(dead_code))]
/// Dopo S3 le schede hanno perso tutto: configurazione PCI, poi codec, poi le porte aperte.
pub fn wake() {
    // SAFETY: core 0, come `init`.
    for (d, r) in unsafe { &*core::ptr::addr_of!(CARDS) } {
        pci::restore(*d, *r);
        if d.sub == 3 {
            coherent(*d);
        }
    }
    LAST.store(0, Relaxed);
    with(|e| e.wake());
    BUSY.store(false, Relaxed); // da `sleep`
}

/// Un'uscita per chi disegna e suona nello stesso ciclo (voce del lettore, Studio): stereo a 16 bit.
/// Tiene nel tubo quanto basta per la pausa più lunga di recente fra due `pump`.
pub struct Out {
    id: u32,
    pipe: Arc<Pipe>,
    pcm: Vec<i16>,
    last: u64,
    pause: u64,
}

impl Out {
    /// `None` senza schede: chi chiama resta muto.
    pub fn new() -> Option<Out> {
        let pipe = Pipe::new(RATE as usize * 4);
        let src = Source::Pipe(pipe.clone());
        let id = with(|e| e.attach(SYSTEM, To::Out, Config::new(RATE, 2, Fmt::S16), src).ok())??;
        Some(Out { id, pipe, pcm: Vec::new(), last: timer::now_us(), pause: 40_000 })
    }

    /// `fill` riceve coppie sinistra e destra da riempire. `capo`: un suono nuovo che ne interrompe
    /// un altro, quindi ciò che era in coda si butta.
    pub fn pump(&mut self, capo: bool, fill: impl FnOnce(&mut [i16])) {
        if capo {
            with(|e| e.flush(self.id));
        }
        let now = timer::now_us();
        let gap = now - core::mem::replace(&mut self.last, now);
        // La pausa più lunga cala di metà in un paio di secondi.
        self.pause = gap.max(self.pause - self.pause * gap.min(1_000_000) / 3_000_000).min(600_000);
        let want = (self.pause * 3 / 2 + 5_000) * RATE as u64 / 1_000_000;
        let need = (want as usize).saturating_sub(self.pipe.len() / 4);
        if need > 0 {
            self.pcm.resize(need * 2, 0);
            fill(&mut self.pcm);
            // SAFETY: i16 senza buchi, x86-64 è little endian come `Fmt::S16`.
            self.pipe.write(unsafe { core::slice::from_raw_parts(self.pcm.as_ptr().cast(), need * 4) });
        }
    }

    /// C'è ancora qualcosa da far sentire.
    pub fn busy(&self) -> bool {
        self.pipe.len() > 0
    }
}

impl Drop for Out {
    fn drop(&mut self) {
        with(|e| e.detach(self.id));
    }
}

/// Il volume del computer, da 0 a 1000: al quadrato, perché l'orecchio lo senta salire a passi uguali.
pub fn volume(v: i32) {
    LEVEL.store(v, Relaxed);
    if SAID.swap(v, Relaxed) != v && with(|e| e.loud(((v * v) as i64 * UNITY as i64 / 1_000_000) as i32)).is_none() {
        revolume(); // il motore non c'è ancora
    }
}

/// Il volume del computer, e quello che il motore sa.
static LEVEL: AtomicI32 = AtomicI32::new(0);
static SAID: AtomicI32 = AtomicI32::new(-1);

pub fn level() -> i32 {
    LEVEL.load(Relaxed)
}

/// Una scheda ha cambiato idea su chi fa il volume: si ridice al motore.
pub fn revolume() {
    SAID.store(-1, Relaxed);
}

/// Per core: il tubo che sta riempiendo una `Fonte`, o nullo. Quando è mezzo vuoto l'interrupt sveglia il core;
/// quando diventa nullo il core lascia il lavoro.
static COOKS: [AtomicPtr<Pipe>; idt::CPUS] = [const { AtomicPtr::new(core::ptr::null_mut()) }; idt::CPUS];
/// Fotogrammi calcolati per volta.
const PIECE: usize = 256;

/// Una `Fonte`, il tubo che riempie e il pezzo in lavorazione. Mentre un core la calcola è solo sua.
struct Oven {
    src: Box<dyn Fonte>,
    pipe: Arc<Pipe>,
    buf: Vec<i32>,
}

impl Oven {
    /// Un pezzo, se ci sta.
    fn piece(&mut self) -> bool {
        let bytes = self.buf.len() * 4;
        self.pipe.room() >= bytes && {
            self.src.riempi(&mut self.buf);
            // SAFETY: i32 senza buchi, x86-64 è little endian come `Fmt::S32`.
            self.pipe.write(unsafe { core::slice::from_raw_parts(self.buf.as_ptr().cast(), bytes) }) > 0
        }
    }
}

/// Il lavoro di un core finché il brano suona: riempie il tubo e dorme.
fn cook(oven: usize) -> usize {
    // SAFETY: il ciclo principale non tocca l'`Oven` finché `halt` non ha ritirato questo lavoro.
    let oven = unsafe { &mut *(oven as *mut Oven) };
    let me = &COOKS[idt::cpu()];
    while !me.load(Acquire).is_null() {
        if !oven.piece() {
            // SAFETY: interrupt accesi solo per l'attesa, come in `nic::net_loop`.
            unsafe { core::arch::asm!("sti", "hlt", "cli", options(nomem, nostack)) };
        }
    }
    0
}

/// Il core `c` finisce il pezzo che ha in mano e torna libero.
fn halt(c: usize) {
    if !COOKS[c].swap(core::ptr::null_mut(), Release).is_null() {
        smp::wake_one(c as u32);
        while POOL.take(c).is_none() {
            core::hint::spin_loop();
        }
    }
}

/// Un brano aperto (`haiku_desk::suono`): i campioni in un tubo da un secondo, una `Fonte` calcolata da un altro
/// core, o le note suonate nel giro. O chi suona dal vivo, nel giro anche lui.
pub fn open(c: Cosa) -> Option<Box<dyn Voce>> {
    match c {
        Cosa::Campioni(hz, ch) => Some(Box::new(tape(hz, ch, None)?)),
        Cosa::Fonte(hz, ch, f) => Some(Box::new(tape(hz, ch, Some(f))?)),
        Cosa::Note(s) => crate::synth::open(s),
        Cosa::Viva(hz, by, ear) => {
            let cfg = Config::new(hz, 2, Fmt::S32);
            let id = with(|e| {
                let id = if ear { e.monitor(SYSTEM, To::In, To::Out, cfg, by) } else { e.attach(SYSTEM, To::Out, cfg, Source::Live(by)) }.ok()?;
                if !ear {
                    e.listen(SYSTEM, None, Ear::Live(id)).ok();
                }
                Some(id)
            })??;
            LIVE.fetch_add(1, Release);
            hands();
            Some(Box::new(Live(id)))
        }
        Cosa::Ascolta(hz) => {
            let cfg = Config::new(hz, 2, Fmt::S32);
            let pipe = Pipe::new((hz as usize * cfg.frame() * 3 / 2).min(1 << 20));
            let id = with(|e| e.attach(SYSTEM, To::In, cfg, Source::Pipe(pipe.clone())).ok())??;
            Some(Box::new(Taken { id, pipe, lost: 0 }))
        }
    }
}

/// Chi registra: un tubo suo dall'ingresso.
struct Taken {
    id: u32,
    pipe: Arc<Pipe>,
    lost: u64,
}

impl Voce for Taken {
    fn posto(&self) -> usize {
        0
    }
    fn scrivi(&mut self, _: &[i32]) {}
    fn ms(&mut self) -> u32 {
        0
    }
    fn vai(&mut self, _: u32) {}
    fn suona(&mut self, _: bool) {}
    fn vuota(&self) -> bool {
        self.pipe.is_empty()
    }
    fn raccogli(&mut self, q31: &mut Vec<i32>) -> Option<(u64, u32)> {
        let s = with(|e| e.status(self.id)).flatten()?;
        // Solo ciò che c'era quando si è letta l'ora; ciò che non ci stava resta silenzio, e il resto al suo posto.
        let (have, lost) = (self.pipe.len() / 8, s.starved - self.lost);
        let mut b = [0; 4096];
        let mut left = have * 8;
        while left > 0 {
            let n = self.pipe.read(&mut b[..left.min(4096)]);
            if n == 0 {
                break;
            }
            left -= n;
            q31.extend(b[..n].chunks_exact(4).map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]])));
        }
        if lost > 0 {
            q31.resize(q31.len() + 2 * lost as usize, 0);
            self.lost = s.starved;
        }
        Some((s.frames + s.starved, s.delay_us))
    }
}

impl Drop for Taken {
    fn drop(&mut self) {
        with(|e| e.detach(self.id));
    }
}

/// Chi suona o si ascolta dal vivo.
struct Live(u32);

impl Voce for Live {
    fn posto(&self) -> usize {
        0
    }
    fn scrivi(&mut self, _: &[i32]) {}
    fn ms(&mut self) -> u32 {
        0
    }
    fn vai(&mut self, _: u32) {}
    fn suona(&mut self, si: bool) {
        with(|e| e.hold(self.0, !si));
    }
    fn vuota(&self) -> bool {
        false
    }
    fn nota(&mut self, m: Msg) {
        with(|e| e.note(self.0, m));
    }
    fn ritardo(&mut self) -> Option<u32> {
        with(|e| Some(e.status(self.0)?.delay_us).filter(|_| !e.howls(self.0))).flatten()
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        with(|e| e.detach(self.0));
        LIVE.fetch_sub(1, Release);
        hands();
    }
}

fn tape(hz: u32, ch: u8, src: Option<Box<dyn Fonte>>) -> Option<Tape> {
    let cfg = Config::new(hz, ch, Fmt::S32);
    // Una `Fonte` sta avanti di 40 ms; se deve calcolarla chi disegna (un core solo), di 170.
    let ahead = if src.is_none() { hz } else if smp::online(1) { hz / 24 } else { hz / 6 };
    let pipe = Pipe::new((ahead as usize * cfg.frame()).min(1 << 19));
    let id = with(|e| {
        let id = e.attach(SYSTEM, To::Out, cfg, Source::Pipe(pipe.clone())).ok()?;
        e.calm(id);
        Some(id)
    })??;
    let oven = src.map(|src| Box::new(Oven { src, pipe: pipe.clone(), buf: alloc::vec![0; PIECE * ch as usize] }));
    Some(Tape { id, pipe, cfg, zero: 0, from: 0, last: 0, oven, on: false, lent: None })
}

struct Tape {
    id: u32,
    pipe: Arc<Pipe>,
    cfg: Config,
    /// Fotogrammi presi dal motore e millisecondi del brano all'ultimo salto; ultimo `ms` dato.
    zero: u64,
    from: u32,
    last: u32,
    oven: Option<Box<Oven>>,
    on: bool,
    /// Il core tolto alle app per calcolarla.
    lent: Option<usize>,
}

impl Tape {
    /// Il core che la sta calcolando.
    fn core(&self) -> Option<usize> {
        COOKS.iter().position(|p| core::ptr::eq(p.load(Relaxed), &*self.pipe))
    }

    /// Dà la `Fonte` a un core, meglio se libero; se ci gira un'app, quella si sposta e intanto si calcola qui.
    fn heat(&mut self) {
        if !self.on || self.core().is_some() {
            return;
        }
        let Some(oven) = &mut self.oven else { return };
        self.lent = self.lent.or_else(borrow);
        if let Some(c) = self.lent {
            COOKS[c].store(Arc::as_ptr(&self.pipe).cast_mut(), Release);
            if POOL.submit(c, cook, &mut **oven as *mut Oven as usize) {
                return smp::wake_one(c as u32);
            }
            COOKS[c].store(core::ptr::null_mut(), Release);
        }
        while oven.piece() {}
    }

    fn cool(&mut self) {
        self.on = false;
        if let Some(c) = self.core() {
            halt(c);
        }
        if let Some(c) = self.lent.take() {
            crate::cpumk::lend(c, false);
        }
    }
}

impl Voce for Tape {
    fn posto(&self) -> usize {
        self.pipe.room() / self.cfg.frame()
    }
    fn scrivi(&mut self, q31: &[i32]) {
        // SAFETY: i32 senza buchi, x86-64 è little endian come `Fmt::S32`.
        self.pipe.write(unsafe { core::slice::from_raw_parts(q31.as_ptr().cast(), q31.len() * 4) });
    }
    fn ms(&mut self) -> u32 {
        self.heat();
        // In pausa la porta può essere chiusa: resta l'ultimo.
        if let Some(s) = with(|e| e.status(self.id)).flatten() {
            let heard = (s.frames - self.zero) * 1000 / self.cfg.rate as u64;
            self.last = self.from + heard.saturating_sub(s.delay_us as u64 / 1000) as u32;
        }
        self.last
    }
    fn vai(&mut self, ms: u32) {
        (self.from, self.last) = (ms, ms);
        self.zero = with(|e| {
            e.flush(self.id);
            e.taken(self.id)
        })
        .unwrap_or(0);
    }
    fn suona(&mut self, si: bool) {
        if si {
            self.on = true;
            self.heat();
        } else {
            self.cool();
        }
        with(|e| e.hold(self.id, !si));
    }
    fn vuota(&self) -> bool {
        self.pipe.is_empty()
    }
}

impl Drop for Tape {
    fn drop(&mut self) {
        self.cool();
        with(|e| e.detach(self.id));
    }
}

/// La prova uguale per ogni driver, su ogni porta (`--features audio-test`).
fn conform(c: &mut dyn Card) {
    for p in 0..c.ports().len() {
        let r = haudio::conform::run(c, p, 300, &timer::now_us);
        let ok = if r.is_ok() { "[ok]" } else { "[ERRORE]" };
        kprintln!(&format!("{ok} audio {} porta {p}: {r:?}", c.name()));
    }
}

/// Nota di prova fatta dentro il giro: 1 kHz a un quarto del massimo, dall'onda esatta di 48 campioni.
struct Note(usize);

impl Play for Note {
    fn play(&mut self, out: &mut [i32], ch: usize) -> bool {
        // Seno di k·7,5° per il primo quarto d'onda, Q15.
        const Q: [i32; 13] = [0, 4277, 8481, 12540, 16384, 19948, 23170, 25997, 28378, 30274, 31651, 32488, 32768];
        for f in out.chunks_exact_mut(ch) {
            let k = self.0 % 48;
            let q = Q[if k % 24 > 12 { 24 - k % 24 } else { k % 24 }] << 14;
            f.fill(if k < 24 { q } else { -q });
            self.0 += 1;
        }
        true
    }
}

/// Due secondi di nota su ogni uscita e di ascolto da ogni ingresso, tutti insieme, con le misure
/// del motore. Dalle uscite MIDI parte una nota, e si dice che cosa arriva dagli ingressi.
pub fn selftest() {
    let c = Config::new(RATE, 2, Fmt::S32);
    let open = timer::now_us();
    let on = with(|e| {
        let all: Vec<_> = e.ports().map(|(d, name, p)| (d, format!("{name}, {}", p.kind.name()), p.input)).collect();
        all.into_iter()
            .map(|(d, name, input)| {
                let ear = Pipe::new(64 << 10);
                let src = if input { Source::Pipe(ear.clone()) } else { Source::Live(Box::new(Note(0))) };
                // Una scheda, una quota: dopo la sospensione il sistema ha già dei suoni suoi.
                (d, name, input, e.attach(u16::MAX - d.card as u16, To::Port(d), c, src), ear)
            })
            .collect::<Vec<_>>()
    });
    let keys = Pipe::new(4096);
    let ear = with(|e| {
        let out: Vec<_> = e.keys().filter(|k| !k.2).map(|k| k.0).collect();
        out.into_iter().for_each(|d| _ = e.say(d, Msg::new(&[0x90, 72, 1])));
        e.listen(SYSTEM, None, Ear::Pipe(keys.clone())).ok().filter(|_| e.keys().any(|k| k.2))
    });
    TURNS.store(0, Relaxed);
    SPENT.store(0, Relaxed);
    WORST.store(0, Relaxed);
    PAUSE.store(0, Relaxed);
    let t0 = timer::now_us();
    while timer::now_us() < t0 + 2_000_000 {
        on.iter().flatten().for_each(|x| x.4.clear());
        crate::apic::idle();
    }
    let n = TURNS.load(Relaxed).max(1);
    kprintln!(&format!("[audio] giri {n}: in media {} ns, il più lungo {} ns; pausa più lunga {} us, apertura {} us", SPENT.load(Relaxed) / n, WORST.load(Relaxed), PAUSE.load(Relaxed), t0 - open));
    with(|e| {
        for (d, name, input, id, _) in on.iter().flatten() {
            let Some((id, h, s)) = id.ok().and_then(|i| Some((i, e.health(*d)?, e.status(i)?))) else {
                kprintln!(&format!("[ERRORE] audio {name}: non si apre, {id:?}"));
                continue;
            };
            let ok = if h.xruns == 0 && s.frames > 80_000 { "[ok]" } else { "[ERRORE]" };
            let way = if *input { "registrati" } else { "suonati" };
            kprintln!(&format!("{ok} audio {name}: {way} {} fotogrammi in 2 s a {} Hz {:?}, anticipo {}, ritardo {} us, vuoti {}, orologio {:?}", s.frames, h.cfg.rate, h.cfg.fmt, h.lead, s.delay_us, h.xruns, h.real_hz));
            e.detach(id);
        }
        if let Some(id) = ear.flatten() {
            e.detach(id);
            let got: Vec<_> = core::iter::from_fn(|| Heard::take(&keys)).map(|h| h.msg).collect();
            let ok = if got.is_empty() { "[ERRORE]" } else { "[ok]" };
            kprintln!(&format!("{ok} audio MIDI: {} messaggi arrivati, {:02x?}", got.len(), got.iter().take(4).map(Msg::bytes).collect::<Vec<_>>()));
        }
    });
    // Le porte si chiudono da sole dopo un po' di riposo: si aspetta, i loro anelli servono alle altre prove.
    let t = timer::now_us();
    while timer::now_us() < t + haudio::engine::Engine::REST_US + 100_000 {
        poll();
        crate::apic::idle();
    }
}

/// Una `Fonte` suona due secondi mentre il ciclo principale non fa altro che aspettare: la calcola un altro core.
#[cfg(feature = "audio-test")]
pub fn cook_selftest() {
    struct Nota(usize);
    impl Fonte for Nota {
        fn riempi(&mut self, q31: &mut [i32]) {
            Note(self.0).play(q31, 2);
            self.0 += q31.len() / 2;
        }
    }
    let Some(mut v) = tape(RATE, 2, Some(Box::new(Nota(0)))) else { return };
    v.suona(true);
    let t = timer::now_us();
    while timer::now_us() < t + 2_000_000 {
        core::hint::spin_loop();
    }
    let (core, s) = (v.core(), with(|e| e.status(v.id)).flatten());
    let ms = v.ms();
    v.suona(false);
    let free = core.is_some_and(|c| !POOL.busy(c));
    let ok = free && ms > 1_700 && s.is_some_and(|s| s.starved == 0);
    let tag = if ok { "[ok]" } else { "[ERRORE]" };
    kprintln!(&format!("{tag} audio calcolato da un altro core ({core:?}): {ms} ms sentiti in 2 s col ciclo principale fermo, {s:?}"));
}

/// Chi suonava dal vivo prima di S3 suona ancora dopo, e il suo core è tornato.
#[cfg(all(feature = "audio-test", feature = "prova-s3"))]
pub fn across_s3(sleep: impl FnOnce()) {
    let mut v = open(Cosa::Viva(RATE, Box::new(Note(0)), false));
    v.iter_mut().for_each(|v| v.suona(true));
    let core = HAND.load(Relaxed);
    sleep();
    let turns = |us| {
        let (t, n) = (timer::now_us(), TURNS.load(Relaxed));
        while timer::now_us() < t + us {
            hands();
        }
        TURNS.load(Relaxed) - n
    };
    turns(200_000);
    let n = turns(1_000_000);
    let tag = if n > 500 && core != 0 && HAND.load(Relaxed) != 0 { "[ok]" } else { "[ERRORE]" };
    kprintln!(&format!("{tag} audio dal vivo dopo S3: {n} giri in 1 s, core {core} prima e {} dopo", HAND.load(Relaxed)));
}

/// Dal vivo: i giri passano a un core solo loro, e tornano all'interrupt. Una nota, e ciò che entra, per due secondi.
#[cfg(feature = "audio-test")]
pub fn live_selftest() {
    for ear in [false, true] {
        let by: Box<dyn Play> = if ear { Box::new(haudio::engine::Thru) } else { Box::new(Note(0)) };
        let Some(mut v) = open(Cosa::Viva(RATE, by, ear)) else { continue };
        v.suona(true);
        let wait = |us| {
            let t = timer::now_us();
            while timer::now_us() < t + us {
                poll();
                core::hint::spin_loop();
            }
        };
        wait(6_000_000);
        [&TURNS, &SPENT, &WORST, &PAUSE].iter().for_each(|x| x.store(0, Relaxed));
        let xruns = || with(|e| e.ports().map(|p| p.0).collect::<Vec<_>>().into_iter().filter_map(|d| e.health(d)).map(|h| (h.lead, h.xruns)).collect::<Vec<_>>());
        let was = xruns();
        wait(2_000_000);
        // Dal microfono agli altoparlanti dello stesso computer si tace, e il ritardo non c'è.
        let howl = ear && with(|e| e.default_port(false).is_some_and(|d| e.ports().any(|p| p.0 == d && p.2.kind == haudio::hal::Kind::Speaker))) == Some(true);
        let (core, n, late) = (HAND.load(Relaxed), TURNS.load(Relaxed), v.ritardo());
        kprintln!(&format!("[audio] dal vivo: {n} giri in 2 s, in media {} ns, il più lungo {} ns, pausa più lunga {} us, anticipo e vuoti {was:?} {:?}", SPENT.load(Relaxed) / n.max(1), WORST.load(Relaxed), PAUSE.load(Relaxed), xruns()));
        drop(v);
        let ok = late.is_none() == howl && HAND.load(Relaxed) == 0 && (core == 0 || n > 5_000 && !POOL.busy(core));
        let tag = if ok { "[ok]" } else { "[ERRORE]" };
        kprintln!(&format!("{tag} audio dal vivo {}: {late:?} us, giri sul core {core}", if ear { "da un ingresso all'uscita" } else { "dalla nota all'uscita" }));
    }
}
