//! Le GPU viste dal monolite (docs/gpu-driver.md): di qualunque marca, sempre `hal::Gpu`, e tutte
//! insieme, processore compreso, una `Gpu` sola (`haiku_fusion::Team`). Qui la prova di ogni scheda
//! all'avvio, lo schermo e i lavori del sistema (lo sfondo della scrivania).
//!
//! Lo schermo è il buffer di lavoro (`fb::BACK`) mostrato alla scheda: un flush le manda solo il
//! rettangolo cambiato e torna subito, la CPU non copia pixel. Se la scheda si ferma si torna alla
//! VRAM VBE.

use alloc::alloc::{alloc_zeroed, dealloc, Layout};
use alloc::{boxed::Box, format, vec, vec::Vec};
use core::arch::asm;
use core::sync::atomic::AtomicU32;

use haiku_desk::{art, art_gpu};
use haiku_fusion::team::Speed;
use haiku_fusion::{Grant, Team};
use haiku_gpu::conform::Failure;
use haiku_gpu::hal::{Class, Cmd, Error, Gpu, Info, Lines, Mem, Part, Pipe, Point, Span};
use haiku_gpu::host::{Dma, Host};
use haiku_gpu::soft::{Run, Soft};
use haiku_gpu::{surface::Rect, Code};
use haiku_gpudrv::{catalog, Frame};
use haiku_mk::chan::{Chan, Device};

use crate::{blkdev, fb, fwbox, igpu, mem, misure, nvgpu, pci, timer, unimem};

/// Le linee del tempo di tutte le schede.
pub static LINES: Lines = Lines::new();
/// Una linea per lo schermo, due per i lavori del sistema, una per l'altro schermo e una per chi dipinge (`hdraw::Pittore`), poi una per scheda.
const SHOW: u8 = 0;
const WORK: u8 = 1;
const WORK2: u8 = 2;
const OTHER: u8 = 3;
pub const PAINT: u8 = 4;
/// Chi lavora sulla memoria dei programmi (`fusione`).
pub const SHARE: u8 = 5;
const CARDS: u8 = 8;

/// Ciò che il kernel dà ai driver. RAM in identità: l'indirizzo della CPU è quello della scheda.
pub struct Kern;

/// Fin qui pagine dell'allocatore fisico; i pezzi più grandi vengono dal heap, contiguo anche lui.
const SMALL: usize = 64 << 10;

impl Host for Kern {
    fn dma(&mut self, bytes: usize) -> Option<Dma> {
        let len = bytes.max(1).next_multiple_of(4096);
        let (at, len) = if len <= SMALL {
            let len = len.next_power_of_two();
            let at = mem::alloc_pages((len / 4096).trailing_zeros() as usize)? as usize;
            // SAFETY: pagine appena prese, in identità.
            unsafe { core::ptr::write_bytes(at as *mut u8, 0, len) };
            (at, len)
        } else {
            // SAFETY: misura non nulla.
            (unsafe { alloc_zeroed(Layout::from_size_align(len, 4096).ok()?) } as usize, len)
        };
        // SAFETY: appena presa, di nessun altro fino a `free`.
        (at != 0).then(|| unsafe { Dma::new(at, len, at as u64) })
    }

    fn free(&mut self, d: Dma) {
        if d.len() <= SMALL {
            mem::free_pages(d.bus, (d.len() / 4096).trailing_zeros() as usize);
        } else if let Ok(l) = Layout::from_size_align(d.len(), 4096) {
            // SAFETY: presa da `dma` con la stessa misura.
            unsafe { dealloc(d.at() as *mut u8, l) };
        }
    }

    fn bus(&self, at: usize, len: usize) -> Option<u64> {
        let (at, len) = (at as u64, len as u64);
        if at < unimem::BASE {
            return blkdev::mapped(at, len).then_some(at);
        }
        // Memoria dei programmi, ferma: può stare oltre 4 GB, dove le schede arrivano (39 bit la più
        // corta) ma l'IOMMU, quando è accesa, non le lascia andare.
        unimem::bus(at, len).filter(|b| b + len <= 4 << 30 || !cfg!(feature = "iommu"))
    }

    fn now_us(&self) -> u64 {
        timer::now_us()
    }

    fn who(&self) -> u8 {
        misure::chi()
    }

    fn worked(&mut self, k: usize, who: u8, us: u64) {
        misure::grafica(k, who, us);
    }

    fn clean(&self, at: usize, len: usize) {
        for line in (at & !63..at + len).step_by(64) {
            // SAFETY: riga di RAM del kernel; il contenuto non cambia.
            unsafe { asm!("clflush [{}]", in(reg) line, options(nostack, preserves_flags)) };
        }
        // SAFETY: solo una barriera.
        unsafe { asm!("mfence", options(nostack, preserves_flags)) };
    }
}

struct Gpus {
    /// Tutte le schede, come una sola.
    team: Team<'static, Kern>,
    /// Le schede che calcolano bene.
    good: Grant,
    /// Programma dello sfondo; `None` = nessuna scheda lo fa meglio della versione in Rust.
    wall: Option<Pipe>,
    /// Buffer di lavoro visto dalle schede, e la sua misura.
    screen: Option<(Mem, i32, i32)>,
    /// Punto dell'ultimo flush.
    shown: Point,
    refused: u32,
    /// I pixel dell'altro schermo, e la stessa memoria vista dalle schede.
    other: (Vec<u32>, Option<Mem>),
    /// Durante S3: dove stava ogni scheda, e il modo video di una macchina virtuale.
    kept: (Vec<(pci::Dev, pci::Kept)>, Option<fb::Mode>),
}

fn gpus() -> &'static mut Gpus {
    static mut GPUS: Option<Gpus> = None;
    // SAFETY: le schede si usano solo dal ciclo principale, sul core di avvio.
    unsafe { (*core::ptr::addr_of_mut!(GPUS)).get_or_insert_with(Gpus::new) }
}

impl Gpus {
    fn new() -> Self {
        Gpus { team: Team::new(Kern, &LINES), good: Grant::NONE, wall: None, screen: None, shown: LINES.next(SHOW), refused: 0, other: (Vec::new(), None), kept: (Vec::new(), None) }
    }

    /// Manda sullo schermo un rettangolo del buffer di lavoro, senza aspettare. Se quello di prima è
    /// andato perso con una scheda, lo manda tutto.
    fn show(&mut self, x: i32, y: i32, w: i32, h: i32) -> Result<(), Error> {
        let (mem, sw, sh) = self.screen.ok_or(Error::Unsupported)?;
        let (x, y, w, h) = if self.team.lost(self.shown) { (0, 0, sw, sh) } else { (x, y, w, h) };
        let (x0, x1, y0, y1) = (x.clamp(0, sw), (x + w).clamp(0, sw), y.clamp(0, sh), (y + h).clamp(0, sh));
        if x0 >= x1 || y0 >= y1 {
            return Ok(());
        }
        let rect = Rect { x: x0 as u16, y: y0 as u16, w: (x1 - x0) as u16, h: (y1 - y0) as u16 };
        let (pitch, p) = (sw as u32 * 4, Point { line: SHOW, value: self.shown.value + 1 });
        let src = Span { mem, off: 0, len: pitch as u64 * sh as u64 };
        self.team.submit(0, &[Cmd::Present { screen: 0, src, pitch, rect }], &[], p)?;
        self.shown = p;
        Ok(())
    }

    /// Aspetta l'ultimo flush. Se intanto si ferma un'altra scheda lo rimanda; se è quella dello
    /// schermo, `show` non trova più chi lo fa.
    fn settle(&mut self) -> Result<(), Error> {
        loop {
            match self.team.wait(self.shown) {
                Err(Error::Lost) => {
                    kprintln!(GONE);
                    self.show(0, 0, 0, 0)?;
                }
                Err(Error::Program(_)) => {} // è di un altro lavoro
                r => return r,
            }
        }
    }

    /// Un pezzo dello sfondo, dal pixel `first`, senza aspettare. `line` è anche la coda: chi è in
    /// code diverse non si aspetta.
    fn paint(&mut self, line: u8, size: (i32, i32, i32), dst: Span, first: u32, threads: u32) -> Result<Point, Error> {
        let (pipe, p) = (self.wall.ok_or(Error::Unsupported)?, LINES.next(line));
        let cmd = Cmd::Dispatch { pipe, params: &art_gpu::params(size.0, size.1, size.2), bufs: &[dst], first, threads };
        self.team.submit(line as usize, &[cmd], &[], p).map(|_| p)
    }

    /// Lo sfondo della scrivania, scritto dalle schede nei pixel `px`. Se una si ferma, tocca alle altre.
    fn wall(&mut self, size: (i32, i32, i32), px: &mut [u32]) -> Result<(), Error> {
        self.with(px, |g, s| loop {
            match g.paint(WORK, size, s, 0, s.len as u32 / 4).and_then(|p| g.team.wait(p)) {
                Err(Error::Lost) if g.team.cards().any(|c| c.2) => kprintln!(GONE),
                r => return r,
            }
        })
    }

    /// Mostra `px` alle schede finché dura `f`.
    fn with(&mut self, px: &mut [u32], f: impl FnOnce(&mut Self, Span) -> Result<(), Error>) -> Result<(), Error> {
        let part = Part { addr: px.as_mut_ptr() as usize, len: px.len() * 4 };
        // SAFETY: `px` è nostro fino a `free`, qui sotto; una scheda ferma non lo tocca più.
        let mem = unsafe { self.team.import(&[part]) }?;
        f(self, Span { mem, off: 0, len: part.len as u64 }).and(self.team.free(mem))
    }

    /// Traduce il programma dello sfondo e lo prova su ogni scheda da sola, giorno e notte, contro la
    /// versione in Rust: chi sbaglia non calcola più. Poi due schede insieme sulla stessa immagine.
    fn learn_wall(&mut self) -> Result<(), Error> {
        self.wall = Some(self.team.pipeline(art_gpu::program().code().map_err(Error::Program)?)?);
        let (w, h, times) = (160, 100, [12 * 16, 2 * 16]);
        let t0 = timer::now_us();
        let want = times.map(|t| art::wallpaper(w, h, t).px);
        let rust = timer::now_us() - t0;
        let mut px = vec![0u32; (w * h) as usize];
        let (mut good, mut worth) = (Vec::new(), false);
        for k in 0..self.team.cards().count() {
            let Some((name, cpu)) = self.team.cards().nth(k).filter(|c| c.1.ops_us > 0).map(|c| (c.0.name, c.0.class == Class::Cpu)) else { continue };
            self.team.grant(only(k));
            let t0 = timer::now_us();
            let same = (0..2).all(|i| self.wall((w, h, times[i]), &mut px).is_ok() && px[..] == want[i][..]);
            let us = timer::now_us() - t0;
            kprintln!(&format!("[gpu] sfondo {w}x{h}, {name}: {} in {us} us, in Rust {rust}", if same { "uguale" } else { "DIVERSO" }));
            if same {
                good.push((k, name));
                worth |= !cpu || us < rust;
            }
        }
        if let [(a, x), (b, y), ..] = good[..] {
            px.fill(0);
            let half = (w * h / 2) as u32 / 64 * 64;
            let done = self.with(&mut px, |g, s| {
                g.team.grant(only(a));
                let one = g.paint(WORK, (w, h, times[0]), s, 0, half)?;
                g.team.grant(only(b));
                let two = g.paint(WORK2, (w, h, times[0]), s, half, (w * h) as u32 - half)?;
                g.team.wait(one).and_then(|_| g.team.wait(two))
            });
            kprintln!(&format!("[gpu] sfondo {w}x{h}, metà {x} e metà {y}: {}", if done.is_ok() && px[..] == want[0][..] { "uguale" } else { "DIVERSO" }));
        }
        self.good.devices = good.iter().fold(0, |m, g| m | 1 << g.0);
        self.team.grant(self.good);
        if !worth {
            self.wall = None;
        }
        Ok(())
    }

    fn lose(&mut self, e: Error) {
        self.screen = None;
        self.refused += 1;
        kprintln!(&format!("[mk] schermo: errore {e:?}, ripiego su VBE"));
    }
}

const GONE: &str = "[gpu] una scheda si è fermata: il suo lavoro passa alle altre";

fn only(k: usize) -> Grant {
    Grant { devices: 1 << k, power_cap_mw: 0 }
}

/// Le schede che possono dipingere, posto e nome: il processore dipinge già da sé.
pub fn painters() -> Vec<(usize, &'static str)> {
    let g = gpus();
    let card = |(k, c): (usize, (&Info, Speed, bool, u64))| (g.good.devices >> k & 1 != 0 && c.2 && c.0.class != Class::Cpu).then_some((k, c.0.name));
    g.team.cards().enumerate().filter_map(card).collect()
}

/// `f` con la scheda `k` e nessun'altra.
pub fn on<R>(k: usize, f: impl FnOnce(&mut dyn Gpu) -> R) -> R {
    let _t = misure::qui(misure::MK_GPU);
    let g = gpus();
    g.team.grant(only(k));
    let r = f(&mut g.team);
    g.team.grant(g.good);
    r
}

/// C'è ancora qualcuno che calcola.
pub fn alive() -> bool {
    let g = gpus();
    let any = g.team.cards().enumerate().any(|(k, c)| g.good.devices >> k & 1 != 0 && c.2);
    any
}

/// Tutte le schede che calcolano bene, come una sola.
pub fn all<R>(f: impl FnOnce(&mut dyn Gpu) -> R) -> R {
    let _t = misure::qui(misure::MK_GPU);
    f(&mut gpus().team)
}

/// Per il Monitor attività: ogni scheda (il processore no: il suo tempo è già contato), se è viva, e milioni di
/// operazioni al secondo.
pub fn conta(mut f: impl FnMut(usize, &Info, bool, u64)) {
    for (k, (i, s, viva, _)) in gpus().team.cards().enumerate().filter(|c| c.1 .0.class != Class::Cpu) {
        f(k, i, viva, s.ops_us);
    }
}

/// La scheda con più memoria propria tra quelle che calcolano bene, e quanta ne ha.
pub fn roomy() -> Option<(usize, u64)> {
    let g = gpus();
    let cards = g.team.cards().enumerate().filter(|(k, c)| g.good.devices >> k & 1 != 0 && c.2 && c.0.local > 0);
    cards.map(|(k, c)| (k, c.0.local)).max_by_key(|c| c.1)
}

/// Prende una scheda, che lavora con le altre. Se dice di saper calcolare, prima deve passare la
/// prova uguale per tutte: qui si dice che cosa ha sbagliato.
pub fn add(gpu: Box<dyn Gpu>) -> Result<(), Failure> {
    let (g, i, t0) = (gpus(), *gpu.info(), timer::now_us());
    let screen = gpu.screens().first().map_or("nessuno schermo".into(), |s| format!("schermo {}x{}", s.w, s.h));
    let r = g.team.add(gpu, CARDS + g.team.cards().count() as u8);
    let us = timer::now_us() - t0;
    let speed = g.team.cards().last().map_or(Speed::default(), |c| c.1);
    kprintln!(&match r {
        Err((what, e)) => format!("[ERRORE] {}: {screen}, prova di conformità fallita ({what}, {e:?}): niente calcolo", i.name),
        Ok(()) if speed.ops_us == 0 => format!("[ok] {}: {screen}, senza calcolo", i.name),
        Ok(()) => format!(
            "[ok] {}: {screen}, prova di conformità superata in {us} us; avvio {} us, {} operazioni/us, {} MB/s",
            i.name,
            speed.launch_ns / 1000,
            speed.ops_us,
            1_000_000 / speed.byte_ps
        ),
    });
    r
}

/// Accende con `start` le schede di una marca che il catalogo conosce, e le fa lavorare con le altre.
/// Vero = almeno una lavora.
pub fn each(vendor: u16, tag: &str, start: impl Fn(pci::Dev, &'static str) -> Result<Box<dyn Gpu>, Error>) -> bool {
    let mut found = Vec::new();
    pci::scan(|d| {
        if d.vendor == vendor && d.class == 3 {
            found.push(d);
        }
    });
    let mut up = false;
    for d in found {
        let known = if vendor == 0x10de {
            // Dice da sé che chip è, ma il firmware può averla lasciata muta: chi ha lo schermo altrove.
            pci::wake(d);
            catalog::nvidia(nvgpu::boot0(d))
        } else {
            catalog::pci(vendor, (pci::read(d.bus, d.dev, d.func, 0) >> 16) as u16)
        };
        let Some(name) = known.and_then(|f| f.chip) else { continue };
        match start(d, name) {
            Ok(g) => match add(g) {
                Ok(()) => up = true,
                Err((what, e)) => kprintln!(&format!("[{tag}] prova fallita: {what}, {e:?}")),
            },
            Err(Error::Unsupported) => {} // un'altra generazione
            Err(e) => kprintln!(&format!("[{tag}] {name}: errore {e:?}")),
        }
    }
    up
}

/// L'archivio `name` dei firmware di `driver`, aperto: vuoto se non va, e la riga lo dice.
pub fn unpack(driver: &str, name: &str) -> Vec<u8> {
    fwbox::open(driver, name).unwrap_or_else(|e| {
        kprintln!(&format!("[{}] firmware {e}", driver.trim_start_matches("gpu-")));
        Vec::new()
    })
}

/// Lo schermo del firmware, se sta nella finestra di una scheda sulla sua memoria: indirizzo e byte.
pub fn screen((window, span): (u64, u64)) -> Option<Frame> {
    fb::init().filter(|f| f.std32()).zip(fb::span()).and_then(|(f, (at, len))| {
        let at = at.checked_sub(window).filter(|at| at + len <= span)?;
        Some(Frame { at, pitch: f.pitch() as u32, w: f.w as u16, h: f.h as u16 })
    })
}

/// Un programma compilato per il processore e i suoi core.
pub fn compile(code: Code<'_>) -> Option<Box<Run>> {
    let p = haiku_gpu::jit::Prog::new(code, &crate::smp::Squadra)?;
    Some(Box::new(move |params: &[u32], bufs: &[&[AtomicU32]], first, threads| p.run(params, bufs, first, threads)))
}

/// Dopo l'avvio dei core: il processore entra come scheda in più, coi programmi compilati
/// (`jit::Prog`) sui core liberi, e tutte imparano lo sfondo.
pub fn start(cores: u32) {
    // La RAM sua serve solo alla prova: i dati li vede dove sono.
    let cpu = Soft::<256, 128>::new("processore", vec![0; 1024].leak(), &mut [], &LINES, timer::now_ns);
    let _ = add(Box::new(cpu.with(cores as u16, compile)));
    if let Err(e) = gpus().learn_wall() {
        kprintln!(&format!("[ERRORE] sfondo delle schede: {e:?}"));
    }
}

/// La memoria delle schede che ne hanno di propria, in KB: la più grande.
pub fn vram_kb() -> Option<u32> {
    Some((gpus().team.info().local >> 10) as u32).filter(|kb| *kb > 0)
}

/// Quanto calcola la scheda con questo nome nel catalogo, in miliardi di operazioni al secondo: 0 se non lo fa.
pub fn speed(name: &str) -> u64 {
    gpus().team.cards().find(|c| c.0.name.starts_with(name) && c.1.ops_us > 0 && c.2).map_or(0, |c| (c.1.ops_us / 1000).max(1))
}

/// C'è almeno una scheda dietro il contratto.
pub fn ready() -> bool {
    gpus().team.cards().next().is_some()
}

/// Lo schermo passa da una scheda.
pub fn active() -> bool {
    gpus().screen.is_some()
}

/// Lega lo schermo al buffer di lavoro. Con VBE: stessa misura dello schermo VBE. Senza: quella
/// della scheda. Se non riesce resta lo schermo VBE. Una scheda vera scrive nello schermo acceso dal
/// firmware, che anche la CPU vede: prima di fidarsi si guarda se i pixel sono arrivati.
pub fn bind(vbe: Option<fb::Fb>) -> Option<fb::Fb> {
    let g = gpus();
    let Some(s) = g.team.screens().first().copied() else { return vbe };
    let f = match vbe {
        Some(f) => f,
        None => fb::Fb::gpu_only(s.w as i32, s.h as i32)?,
    };
    let seen = f.has_vram() && g.team.shown_by(0).is_some_and(|i| i.class != Class::Virtual);
    if seen {
        // Quasi nero, ma ogni pixel è diverso dal vicino.
        for (i, p) in f.back_px().iter_mut().enumerate() {
            *p = (i as u32).wrapping_mul(0x9e37_79b1) >> 8 & 0x03_0303;
        }
    }
    let part = Part { addr: fb::BACK, len: f.w as usize * f.h as usize * 4 };
    // SAFETY: il buffer di lavoro esiste per tutta la vita del kernel.
    let made = unsafe { g.team.import(&[part]) }.and_then(|m| {
        g.screen = Some((m, f.w, f.h));
        g.show(0, 0, f.w, f.h)?;
        g.settle()?;
        if seen && !f.rows_match(f.h as usize) { Err(Error::Range) } else { Ok(()) }
    });
    match made {
        Ok(()) => {
            let vbe = if f.has_vram() { "VBE resta di riserva" } else { "senza VBE" };
            kprintln!(&format!("[ok] {}: schermo legato al buffer di lavoro {}x{}, {vbe}", name(), f.w, f.h));
            Some(f)
        }
        Err(e) => {
            g.lose(e);
            f.has_vram().then_some(f)
        }
    }
}

/// L'altro schermo, quello per chi guarda: la seconda uscita accesa, di questa scheda o di un'altra. Si sa solo
/// all'avvio, e solo dove il driver sa mostrare su più uscite (oggi virtio-gpu).
pub fn other() -> Option<(i32, i32)> {
    gpus().team.screens().get(1).filter(|_| active()).map(|s| (s.w as i32, s.h as i32))
}

/// Ci mostra ciò che `draw` disegna; se `draw` dice falso non cambia niente. Falso = la scheda non ce la fa.
pub fn show_other(draw: impl FnOnce(&mut Vec<u32>) -> bool) -> bool {
    let _t = misure::qui(misure::MK_GPU);
    let (g, Some((w, h))) = (gpus(), other()) else { return false };
    if !draw(&mut g.other.0) {
        return true;
    }
    let len = g.other.0.len() * 4;
    let mem = match g.other.1 {
        Some(m) => Ok(m),
        // SAFETY: il buffer nasce qui sopra alla prima volta e non si muove più.
        None => unsafe { g.team.import(&[Part { addr: g.other.0.as_mut_ptr() as usize, len }]) },
    };
    let done = mem.and_then(|mem| {
        g.other.1 = Some(mem);
        let (p, src) = (LINES.next(OTHER), Span { mem, off: 0, len: len as u64 });
        g.team.submit(0, &[Cmd::Present { screen: 1, src, pitch: w as u32 * 4, rect: Rect { x: 0, y: 0, w: w as u16, h: h as u16 } }], &[], p)?;
        g.team.wait(p)
    });
    if let Err(e) = done {
        kprintln!(&format!("[mk] altro schermo: errore {e:?}"));
    }
    done.is_ok()
}

/// La scheda del primo schermo.
fn name() -> &'static str {
    gpus().team.shown_by(0).map_or("nessuna", |i| i.name)
}

/// Codici del canale: un rettangolo sullo schermo (4 x i16 nell'argomento), attesa dell'ultimo.
const FLUSH: u8 = 1;
const SYNC: u8 = 2;

/// Lato driver: riceve solo messaggi dal canale mk.
struct ScreenDev;

impl Device for ScreenDev {
    fn call(&mut self, code: u8, a: u64, _: &mut [u8], _: usize) -> Result<usize, u32> {
        let v = |k: u32| (a >> (16 * k)) as i16 as i32;
        let g = gpus();
        let r = match code {
            FLUSH => g.show(v(0), v(1), v(2), v(3)),
            SYNC => g.settle(),
            _ => return Err(1),
        };
        r.map(|_| 0).map_err(|e| {
            g.lose(e);
            1
        })
    }
}

fn call(code: u8, arg: u64) -> bool {
    static mut CH: Option<Chan<ScreenDev, 8, 2>> = None;
    // SAFETY: lo schermo si usa solo dal ciclo principale, sul core di avvio.
    active() && unsafe { (*core::ptr::addr_of_mut!(CH)).get_or_insert_with(|| Chan::new(ScreenDev)) }.call(code, arg, &[], &mut []).is_ok()
}

/// Porta un rettangolo sullo schermo, passando dal canale mk. Falso = nessuna scheda lo fa.
pub fn flush(x: i32, y: i32, w: i32, h: i32) -> bool {
    let _t = misure::qui(misure::MK_GPU);
    call(FLUSH, [x, y, w, h].iter().rev().fold(0, |a, &v| a << 16 | v as i16 as u16 as u64))
}

/// Aspetta che la scheda abbia letto l'ultimo flush: prima di ridisegnare il buffer di lavoro (lo
/// fa `Fb::back_px`). Senza flush in volo non costa nulla.
pub fn sync() {
    let _t = misure::qui(misure::MK_GPU);
    call(SYNC, 0);
}

/// Dopo S3 lo schermo torna: lo riaccende il suo driver, o è quello di una macchina virtuale, o non c'è. Le
/// altre schede resterebbero nere.
pub fn wakes() -> bool {
    igpu::panel().is_some() || fb::mode().is_some() || fb::init().is_none() && !active()
}

/// Prima di S3: le schede finiscono ciò che fanno, e lo schermo si spegne.
pub fn sleep() {
    sync();
    let g = gpus();
    g.team.sleep();
    pci::scan(|d| if d.class == 3 { g.kept.0.push((d, pci::save(d))) });
    g.kept.1 = fb::mode();
    if let Some(p) = igpu::panel() {
        p.sleep();
    }
}

/// Dopo S3, o se non si è dormito: lo schermo torna com'era. Il lavoro di una scheda che non si risveglia
/// passa alle altre; se era quella dello schermo, i pixel li copia la CPU.
pub fn wake() {
    let g = gpus();
    let (cards, mode) = core::mem::take(&mut g.kept);
    cards.into_iter().for_each(|(d, r)| pci::restore(d, r));
    if let Some(m) = mode {
        fb::set_mode(m);
    }
    if let Some(p) = igpu::panel() {
        p.wake();
    }
    let _ = g.team.wake();
    if let Some((_, w, h)) = g.screen {
        flush(0, 0, w, h);
        sync();
    }
    if let Some(f) = fb::init().filter(|_| !active()) {
        f.flush_with(0);
    }
}

/// Riga di stato del microkernel nel log di avvio.
pub fn report() {
    sync();
    let up = if active() { "pronto" } else { "fermo" };
    kprintln!(&format!("[mk] schermo {up}: flush completati {}, rifiutati {}", LINES.next(SHOW).value - 1, gpus().refused));
}

/// Media in µs su 16 prove: (tempo fino allo schermo, tempo di CPU per l'invio).
fn avg_us(mut send: impl FnMut()) -> (u64, u64) {
    let (mut all, mut cpu) = (0, 0);
    for _ in 0..16 {
        let t0 = timer::now_ns();
        send();
        let t1 = timer::now_ns();
        sync();
        all += timer::now_ns() - t0;
        cpu += t1 - t0;
    }
    (all / 16_000, cpu / 16_000)
}

/// Misure per il profilo macchina: flush a schermo pieno e di un rettangolo 64×64, scheda contro
/// copia nella VRAM VBE (se c'è). "CPU" è il solo invio: il resto lo fa la scheda mentre la CPU
/// disegna il fotogramma dopo.
pub fn bench(f: &fb::Fb) {
    let line = |what: &str, full: (u64, u64), small: (u64, u64)| {
        kprintln!(&format!(
            "[profilo] flush {what} {}x{}: pieno {} us (CPU {} us), 64x64 {} us (CPU {} us), media di 16, misurato",
            f.w, f.h, full.0, full.1, small.0, small.1
        ));
    };
    if !active() {
        return;
    }
    let (w, h) = (f.w, f.h);
    line(name(), avg_us(|| _ = flush(0, 0, w, h)), avg_us(|| _ = flush(w / 2, h / 2, 64, 64)));
    if f.has_vram() {
        line("VBE", avg_us(|| f.flush_with(0)), avg_us(|| f.vram_rect(w / 2, h / 2, 64, 64)));
    }
}

/// Generatore dello sfondo per la scrivania (`haiku_desk::desk::WallGen`): le schede, se sanno farlo,
/// altrimenti la versione in Rust. Scrive nel log chi l'ha fatto, quanto ognuno e in quanto tempo.
pub fn wallpaper(w: i32, h: i32, hour16: i32, px: &mut [u32]) {
    let _t = misure::qui(misure::MK_GPU);
    let (g, t0) = (gpus(), timer::now_us());
    let count = |g: &Gpus| g.team.cards().map(|c| c.3).collect::<Vec<_>>();
    let before = count(g);
    let mut who = alloc::string::String::from("CPU");
    match g.wall((w, h, hour16), px) {
        Ok(()) => {
            who.clear();
            for ((c, n), old) in g.team.cards().zip(count(g)).zip(before).filter(|((_, n), old)| n > old) {
                who += &format!("{}{} {}%", if who.is_empty() { "" } else { ", " }, c.0.name, (n - old) * 100 / (w * h) as u64);
            }
        }
        r => {
            if g.wall.take().is_some() {
                kprintln!(&format!("[gpu] sfondo: errore {r:?}, da ora lo fa la CPU"));
            }
            px.copy_from_slice(&art::wallpaper(w, h, hour16).px);
        }
    }
    kprintln!(&format!("[desk] sfondo {w}x{h} calcolato da {who} in {} us", timer::now_us() - t0));
}
