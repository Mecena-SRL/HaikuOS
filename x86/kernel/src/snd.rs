//! Il suono nel kernel (docs/audio.md): trova le schede sul PCI e fa girare il motore `haudio`
//! dentro l'interrupt del timer, un millesimo alla volta, anche mentre la scrivania disegna o
//! un'app calcola. Chi suona scrive in un tubo e non aspetta mai la scheda.
//!
//! Il motore si tocca solo sul core 0: dal ciclo principale con `with`, dall'interrupt con `tick`,
//! che se trova occupato lascia il giro a `with`.

use alloc::{boxed::Box, format, string::String, sync::Arc, vec::Vec};
use core::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering::Relaxed};

use haudio::ac97::{self, Ac97};
use haudio::engine::{Ear, Engine, Source, To, UNITY};
use haudio::fmt::Fmt;
use haudio::hal::{Bus, Card, Config, Mem};
use haudio::hda::Hda;
use haudio::midi::{Heard, Msg};
use haudio::pipe::Pipe;
use haiku_desk::suono::{Cosa, Voce};
use haiku_gpu::host::{Dma, Host};

use crate::gpus::Kern;
use crate::{blkdev, io, pci, timer};

/// Frequenza di chi suona nel sistema (voce, Studio): il motore la porta a quella della scheda.
pub const RATE: u32 = 48_000;
/// Il sistema come app, nelle quote.
pub const SYSTEM: u16 = 0;

static mut ENGINE: Option<Engine> = None;
/// Schede e loro configurazione PCI (comando, prime due BAR): dopo S3 va riscritta.
static mut CARDS: Vec<(pci::Dev, [u32; 3])> = Vec::new();
static BUSY: AtomicBool = AtomicBool::new(false);
static MISSED: AtomicBool = AtomicBool::new(false);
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

fn card(d: pci::Dev) -> Option<Box<dyn Card>> {
    let bar = |r| pci::read(d.bus, d.dev, d.func, r);
    let (lo, hi) = (bar(0x10), bar(0x14));
    pci::write(d.bus, d.dev, d.func, 4, bar(4) & 0xFFFF | 0b111);
    match d.sub {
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
    }
    with(|e| e.add_card(c));
}

/// Le schede che suonano, per «Informazioni».
pub fn names() -> Vec<String> {
    with(|e| e.cards().map(String::from).collect()).unwrap_or_default()
}

/// Il motore, dal ciclo principale. `None` se non ci sono schede.
pub fn with<R>(f: impl FnOnce(&mut Engine) -> R) -> Option<R> {
    BUSY.store(true, Relaxed);
    core::sync::atomic::compiler_fence(core::sync::atomic::Ordering::SeqCst);
    // SAFETY: core 0, e con `BUSY` acceso l'interrupt non lo tocca.
    let r = unsafe { (*core::ptr::addr_of_mut!(ENGINE)).as_mut() }.map(|e| {
        let r = f(e);
        if MISSED.swap(false, Relaxed) {
            turn(e);
        }
        r
    });
    core::sync::atomic::compiler_fence(core::sync::atomic::Ordering::SeqCst);
    BUSY.store(false, Relaxed);
    r
}

fn turn(e: &mut Engine) {
    if !e.busy() {
        return LAST.store(0, Relaxed);
    }
    let t0 = timer::now_ns();
    let last = LAST.swap(t0, Relaxed);
    let dt = if last == 0 { 1000 } else { (t0 - last) / 1000 };
    e.tick(dt);
    let ns = timer::now_ns() - t0;
    TURNS.fetch_add(1, Relaxed);
    SPENT.fetch_add(ns, Relaxed);
    WORST.fetch_max(ns, Relaxed);
    PAUSE.fetch_max(dt, Relaxed);
}

/// Dall'interrupt del timer sul core 0, ogni millesimo.
pub fn tick() {
    if BUSY.load(Relaxed) {
        return MISSED.store(true, Relaxed);
    }
    // SAFETY: interrupt sul core 0, e `BUSY` dice che il ciclo principale non lo sta usando.
    if let Some(e) = unsafe { (*core::ptr::addr_of_mut!(ENGINE)).as_mut() } {
        turn(e);
    }
}

/// Dal ciclo della scrivania: suoni finiti, porte a riposo, prese collegate o tolte.
pub fn poll() {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let now = timer::now_us();
    if now >= NEXT.load(Relaxed) {
        NEXT.store(now + 50_000, Relaxed);
        with(|e| e.rest());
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
        let id = with(|e| e.attach(SYSTEM, To::Out, Config::new(RATE, 2, Fmt::S16), src, false).ok())??;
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
    static LAST: AtomicI32 = AtomicI32::new(-1);
    if LAST.swap(v, Relaxed) != v && with(|e| e.loud(((v * v) as i64 * UNITY as i64 / 1_000_000) as i32)).is_none() {
        LAST.store(-1, Relaxed); // il motore non c'è ancora
    }
}

/// Un brano aperto (`haiku_desk::suono`): i campioni in un tubo da un secondo, o le note suonate nel giro.
pub fn open(c: Cosa) -> Option<Box<dyn Voce>> {
    let (hz, ch) = match c {
        Cosa::Campioni(hz, ch) => (hz, ch),
        Cosa::Note(s) => return crate::synth::open(s),
    };
    let cfg = Config::new(hz, ch, Fmt::S32);
    let pipe = Pipe::new((hz as usize * cfg.frame()).min(1 << 19));
    let src = Source::Pipe(pipe.clone());
    let id = with(|e| {
        let id = e.attach(SYSTEM, To::Out, cfg, src, false).ok()?;
        e.calm(id);
        Some(id)
    })??;
    Some(Box::new(Tape { id, pipe, cfg, zero: 0, from: 0, last: 0 }))
}

struct Tape {
    id: u32,
    pipe: Arc<Pipe>,
    cfg: Config,
    /// Fotogrammi presi dal motore e millisecondi del brano all'ultimo salto; ultimo `ms` dato.
    zero: u64,
    from: u32,
    last: u32,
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
        with(|e| e.hold(self.id, !si));
    }
    fn vuota(&self) -> bool {
        self.pipe.is_empty()
    }
}

impl Drop for Tape {
    fn drop(&mut self) {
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

impl haudio::engine::Play for Note {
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
                (d, name, input, e.attach(SYSTEM, To::Port(d), c, src, false), ear)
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
