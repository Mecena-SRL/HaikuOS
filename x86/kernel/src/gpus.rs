//! Le GPU viste dal monolite (docs/gpu-driver.md): di qualunque marca, sempre `hal::Gpu`. Qui la
//! prova di ogni scheda all'avvio, lo schermo e i lavori del sistema (lo sfondo della scrivania).
//!
//! Lo schermo è il buffer di lavoro (`fb::BACK`) mostrato alla scheda: un flush le manda solo il
//! rettangolo cambiato e torna subito, la CPU non copia pixel. Se la scheda si ferma si torna alla
//! VRAM VBE.

use alloc::alloc::{alloc_zeroed, dealloc, Layout};
use alloc::{boxed::Box, format, vec};

use haiku_desk::{art, art_gpu};
use haiku_gpu::hal::{Cmd, Error, Gpu, Lines, Mem, Part, Pipe, Point, Span, Work};
use haiku_gpu::host::{Dma, Host};
use haiku_gpu::{conform, cpu, surface::Rect, Program};
use haiku_mk::chan::{Chan, Device};

use crate::{blkdev, fb, mem, simd, timer};

/// Le linee del tempo di tutte le schede.
pub static LINES: Lines = Lines::new();
/// Una linea per lo schermo, una per i lavori del sistema.
const SHOW: u8 = 0;
const WORK: u8 = 1;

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
        blkdev::mapped(at as u64, len as u64).then_some(at as u64)
    }

    fn now_us(&self) -> u64 {
        timer::now_us()
    }
}

struct Gpus {
    gpu: Box<dyn Gpu>,
    /// Programma dello sfondo; `None` = la scheda non calcola, o ha sbagliato la prova.
    wall: Option<Pipe>,
    /// Buffer di lavoro visto dalla scheda, e la sua misura.
    screen: Option<(Mem, i32, i32)>,
    /// Punto dell'ultimo flush.
    shown: Point,
    refused: u32,
}

static mut GPUS: Option<Gpus> = None;

fn gpus() -> Option<&'static mut Gpus> {
    // SAFETY: le schede si usano solo dal ciclo principale, sul core di avvio.
    unsafe { (*core::ptr::addr_of_mut!(GPUS)).as_mut() }
}

impl Gpus {
    /// Aspetta un punto. Il limite lo tiene il driver: una scheda muta dà `Lost`.
    fn wait(&mut self, p: Point) -> Result<(), Error> {
        while !LINES.reached(p) {
            self.gpu.poll()?;
            core::hint::spin_loop();
        }
        Ok(())
    }

    fn submit(&mut self, cmds: &[Cmd], p: Point) -> Result<(), Error> {
        loop {
            match self.gpu.submit(0, cmds, &[], p) {
                Err(Error::Busy) => self.gpu.poll()?,
                r => return r,
            }
        }
    }

    /// Manda sullo schermo un rettangolo del buffer di lavoro, senza aspettare.
    fn show(&mut self, x: i32, y: i32, w: i32, h: i32) -> Result<(), Error> {
        let (mem, sw, sh) = self.screen.ok_or(Error::Unsupported)?;
        let (x0, x1, y0, y1) = (x.clamp(0, sw), (x + w).clamp(0, sw), y.clamp(0, sh), (y + h).clamp(0, sh));
        if x0 >= x1 || y0 >= y1 {
            return Ok(());
        }
        let rect = Rect { x: x0 as u16, y: y0 as u16, w: (x1 - x0) as u16, h: (y1 - y0) as u16 };
        let (pitch, p) = (sw as u32 * 4, Point { line: SHOW, value: self.shown.value + 1 });
        let src = Span { mem, off: 0, len: pitch as u64 * sh as u64 };
        self.submit(&[Cmd::Present { screen: 0, src, pitch, rect }], p)?;
        self.shown = p;
        Ok(())
    }

    /// Lo sfondo della scrivania, scritto dalla scheda nei pixel `px`.
    fn wall(&mut self, w: i32, h: i32, hour16: i32, px: &mut [u32]) -> Result<(), Error> {
        let pipe = self.wall.ok_or(Error::Unsupported)?;
        let part = Part { addr: px.as_mut_ptr() as usize, len: px.len() * 4 };
        // SAFETY: `px` è nostro fino a `free`, qui sotto; se la scheda si ferma non lo tocca più.
        let mem = unsafe { self.gpu.import(&[part]) }?;
        let (bufs, p) = ([Span { mem, off: 0, len: part.len as u64 }], LINES.next(WORK));
        let cmd = Cmd::Dispatch { pipe, params: &art_gpu::params(w, h, hour16), bufs: &bufs, first: 0, threads: px.len() as u32 };
        let done = self.submit(&[cmd], p).and_then(|_| self.wait(p));
        done.and(self.gpu.free(mem))
    }

    /// Traduce il programma dello sfondo e lo confronta con la CPU, giorno e notte.
    fn learn_wall(&mut self) -> Result<bool, Error> {
        let mut prog = Box::new(Program::<{ art_gpu::OPS }>::new());
        art_gpu::program(&mut prog);
        self.wall = Some(self.gpu.pipeline(prog.code().map_err(Error::Program)?)?);
        let (w, h) = (160, 100);
        let mut px = vec![0u32; (w * h) as usize];
        for hour16 in [12 * 16, 2 * 16] {
            self.wall(w, h, hour16, &mut px)?;
            if px != art::wallpaper(w, h, hour16).px {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

/// Prende una scheda. Se dice di saper calcolare, prima deve passare la prova uguale per tutte.
pub fn add(mut gpu: Box<dyn Gpu>) {
    let i = *gpu.info();
    let (s, t0) = (gpu.screens().first().map_or((0, 0), |s| (s.w, s.h)), timer::now_us());
    let ok = if i.queues[0].has(Work::COPY.or(Work::COMPUTE)) {
        let r = conform::run(&mut *gpu, &LINES, WORK, &timer::now_us);
        let us = timer::now_us() - t0;
        kprintln!(&match r {
            Ok(()) => format!("[ok] {}: schermo {}x{}, prova di conformità superata in {us} us", i.name, s.0, s.1),
            Err((what, e)) => format!("[ERRORE] {}: prova di conformità fallita ({what}, {e:?}): niente calcolo", i.name),
        });
        r.is_ok()
    } else {
        kprintln!(&format!("[ok] {}: schermo {}x{}, senza calcolo", i.name, s.0, s.1));
        false
    };
    let mut g = Gpus { gpu, wall: None, screen: None, shown: LINES.next(SHOW), refused: 0 };
    if ok {
        match g.learn_wall() {
            Ok(true) => kprintln!("[gpu] sfondo 160x100: uguale alla CPU, giorno e notte"),
            r => {
                g.wall = None;
                kprintln!(&format!("[ERRORE] sfondo della GPU diverso dalla CPU: {r:?}"));
            }
        }
    }
    unsafe { *core::ptr::addr_of_mut!(GPUS) = Some(g) };
}

/// C'è almeno una scheda dietro il contratto.
pub fn ready() -> bool {
    gpus().is_some()
}

/// Lo schermo passa da una scheda.
pub fn active() -> bool {
    gpus().is_some_and(|g| g.screen.is_some())
}

/// Lega lo schermo al buffer di lavoro. Con VBE: stessa misura dello schermo VBE. Senza: quella
/// della scheda. Se non riesce resta lo schermo VBE.
pub fn bind(vbe: Option<fb::Fb>) -> Option<fb::Fb> {
    let Some(g) = gpus() else { return vbe };
    let Some(s) = g.gpu.screens().first().copied() else { return vbe };
    let f = match vbe {
        Some(f) => f,
        None => fb::Fb::gpu_only(s.w as i32, s.h as i32)?,
    };
    let part = Part { addr: fb::BACK, len: f.w as usize * f.h as usize * 4 };
    // SAFETY: il buffer di lavoro esiste per tutta la vita del kernel.
    let made = unsafe { g.gpu.import(&[part]) }.and_then(|m| {
        g.screen = Some((m, f.w, f.h));
        g.show(0, 0, f.w, f.h)?;
        g.wait(g.shown)
    });
    match made {
        Ok(()) => {
            let vbe = if f.has_vram() { "VBE resta di riserva" } else { "senza VBE" };
            kprintln!(&format!("[ok] {}: schermo legato al buffer di lavoro {}x{}, {vbe}", g.gpu.info().name, f.w, f.h));
            Some(f)
        }
        Err(e) => {
            g.lose(e);
            f.has_vram().then_some(f)
        }
    }
}

impl Gpus {
    fn lose(&mut self, e: Error) {
        self.screen = None;
        self.refused += 1;
        kprintln!(&format!("[mk] {}: errore {e:?}, ripiego su VBE", self.gpu.info().name));
    }
}

/// Codici del canale: un rettangolo sullo schermo (4 x i16 nell'argomento), attesa dell'ultimo.
const FLUSH: u8 = 1;
const SYNC: u8 = 2;

/// Lato driver: riceve solo messaggi dal canale mk.
struct ScreenDev;

impl Device for ScreenDev {
    fn call(&mut self, code: u8, a: u64, _: &mut [u8], _: usize) -> Result<usize, u32> {
        let v = |k: u32| (a >> (16 * k)) as i16 as i32;
        let g = gpus().ok_or(1u32)?;
        let r = match code {
            FLUSH => g.show(v(0), v(1), v(2), v(3)),
            SYNC => g.wait(g.shown),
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
    call(FLUSH, [x, y, w, h].iter().rev().fold(0, |a, &v| a << 16 | v as i16 as u16 as u64))
}

/// Aspetta che la scheda abbia letto l'ultimo flush: prima di ridisegnare il buffer di lavoro (lo
/// fa `Fb::back_px`). Senza flush in volo non costa nulla.
pub fn sync() {
    call(SYNC, 0);
}

/// Riga di stato del microkernel nel log di avvio.
pub fn report() {
    sync();
    let (up, n, bad) = gpus().map_or(("fermo", 0, 0), |g| (if g.screen.is_some() { "pronto" } else { "fermo" }, LINES.next(SHOW).value - 1, g.refused));
    kprintln!(&format!("[mk] gpu-virtio {up}: flush completati {n}, rifiutati {bad}"));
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
    let Some(g) = gpus().filter(|_| active()) else { return };
    let (w, h) = (f.w, f.h);
    line(g.gpu.info().name, avg_us(|| _ = flush(0, 0, w, h)), avg_us(|| _ = flush(w / 2, h / 2, 64, 64)));
    if f.has_vram() {
        line("VBE", avg_us(|| f.flush_with(0)), avg_us(|| f.vram_rect(w / 2, h / 2, 64, 64)));
    }
}

/// Lo stesso programma eseguito dai core con le istruzioni vettoriali, se la prima volta dà gli
/// stessi pixel di `art` e in meno tempo (in un emulatore può volerci di più). Falso = non fatto.
fn wall_simd(w: i32, h: i32, hour16: i32, px: &mut [u32]) -> bool {
    let run = |p: &simd::Prog, w: i32, h: i32, px: &mut [u32]| p.run(&art_gpu::params(w, h, hour16), &[cpu::atoms(px)], (w * h) as u32).is_ok();
    static mut PROG: Option<Option<simd::Prog>> = None;
    // SAFETY: lo sfondo si calcola solo dal ciclo principale, sul core di avvio.
    let p = unsafe { &mut *core::ptr::addr_of_mut!(PROG) }.get_or_insert_with(|| {
        let mut prog = Box::new(Program::<{ art_gpu::OPS }>::new());
        art_gpu::program(&mut prog);
        let p = simd::Prog::new(prog.code().ok()?)?;
        let mut px = vec![0; 96 * 60];
        let t0 = timer::now_us();
        let done = run(&p, 96, 60, &mut px);
        let t1 = timer::now_us();
        let same = done && px == art::wallpaper(96, 60, hour16).px;
        let (new, old) = (t1 - t0, timer::now_us() - t1);
        kprintln!(&format!("[simd] sfondo 96x60 {}: {new} us, senza {old}", if same { "uguale" } else { "DIVERSO" }));
        (same && new < old).then_some(p)
    });
    p.as_ref().is_some_and(|p| run(p, w, h, px))
}

/// Generatore dello sfondo per la scrivania (`haiku_desk::desk::WallGen`): la GPU se sa farlo,
/// altrimenti la CPU. Scrive nel log chi l'ha fatto e in quanto tempo.
pub fn wallpaper(w: i32, h: i32, hour16: i32, px: &mut [u32]) {
    let t0 = timer::now_us();
    let on_gpu = gpus().filter(|g| g.wall.is_some()).is_some_and(|g| {
        let r = g.wall(w, h, hour16, px);
        if let Err(e) = r {
            g.wall = None;
            kprintln!(&format!("[gpu] sfondo: errore {e:?}, da ora lo fa la CPU"));
        }
        r.is_ok()
    });
    let who = if on_gpu {
        "GPU"
    } else if wall_simd(w, h, hour16, px) {
        "CPU (SIMD)"
    } else {
        px.copy_from_slice(&art::wallpaper(w, h, hour16).px);
        "CPU"
    };
    kprintln!(&format!("[desk] sfondo {w}x{h} calcolato dalla {who} in {} us", timer::now_us() - t0));
}
