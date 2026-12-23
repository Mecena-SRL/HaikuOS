//! La GPU del Nexus 7 2013 (docs/gpu-adreno.md): qui solo registri, RAM e firmware; il driver è
//! `haiku_gpudrv::adreno`. La si accende, la si prova come ogni altra scheda e le si fa fare un disegno che si
//! muove. Mai provato sul tablet: nessun emulatore lo imita.

use alloc::vec;
use core::arch::asm;
use core::fmt::Arguments;
use core::ptr::{addr_of_mut, read_volatile, write_bytes, write_volatile};
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

use haiku_gpu::hal::{Cmd, Error, Gpu, Lines, Part, Span};
use haiku_gpu::host::{Dma, Host};
use haiku_gpu::typed::{Shader, V};
use haiku_gpu::{conform, cpu};
use haiku_gpudrv::adreno::{Adreno, Card, Regs};
use haiku_memcore::Heap;

use crate::board::{now_us, Fb};
use crate::{fwbox, text};

static LINES: Lines = Lines::new();
/// La RAM che la GPU vede: la sua cache il processore non la guarda, quindi sta fuori dalla nostra.
static mut RAM: Heap = Heap::new();
/// L'ultimo registro toccato mentre la GPU si accende; poi `CALM`.
static TOUCHED: AtomicU32 = AtomicU32::new(0);
const CALM: u32 = !0;

struct Tablet;

impl Tablet {
    /// Prima di ogni registro. Uno di una parte senza orologio ferma il processore per sempre: sullo schermo
    /// resta quale.
    fn touch(at: u32) {
        let last = TOUCHED.load(Relaxed);
        if last != at && last != CALM {
            TOUCHED.store(at, Relaxed);
            text::mark(Some(at));
        }
        // Ciò che si è scritto in RAM deve esserci già arrivato: per chi guarda lo schermo, e per la GPU.
        unsafe { asm!("dsb", options(nostack, preserves_flags)) };
    }
}

impl Regs for Tablet {
    fn r32(&self, at: u32) -> u32 {
        Tablet::touch(at);
        // SAFETY: il driver tocca solo registri del chip, mappati come dispositivi.
        unsafe { read_volatile(at as *const u32) }
    }
    fn w32(&mut self, at: u32, v: u32) {
        Tablet::touch(at);
        // SAFETY: come sopra.
        unsafe { write_volatile(at as *mut u32, v) }
    }
    fn note(&self, line: Arguments) {
        say!("[adreno] {line}");
    }
}

impl Host for Tablet {
    fn dma(&mut self, bytes: usize) -> Option<Dma> {
        let len = bytes.max(1).next_multiple_of(4096);
        // SAFETY: un core solo; la zona è appena presa, e di nessun altro fino a `free`.
        unsafe {
            let at = (*addr_of_mut!(RAM)).alloc(len, 4096)?;
            write_bytes(at as *mut u8, 0, len);
            Some(Dma::new(at, len, at as u64))
        }
    }
    fn free(&mut self, d: Dma) {
        // SAFETY: presa da `dma` con la stessa misura.
        unsafe { (*addr_of_mut!(RAM)).dealloc(d.at(), d.len()) }
    }
    /// Dopo l'avvio si mostra alla GPU solo lo schermo, che è fuori dalla cache anche lui.
    fn bus(&self, at: usize, _: usize) -> Option<u64> {
        Some(at as u64)
    }
    fn now_us(&self) -> u64 {
        now_us()
    }
}

/// Accende la GPU, la prova e le dà la metà bassa dello schermo. Quanti fili vuole insieme non è scritto da
/// nessuna parte: si prova con sedici, poi con otto.
pub fn start(fb: Option<Fb>, (at, len): (usize, usize)) {
    // SAFETY: RAM di nessuno, fuori dalla cache; si dà una volta sola.
    unsafe { (*addr_of_mut!(RAM)).init(at, len) };
    let [a, b, c, d, e, f] = [0x188, 0x80, 0x8c, 0x1c8, 0x1dc, 0x240].map(|r| Tablet.r32(0x0400_0000 + r));
    say!("[adreno] com'era: corrente {a:#x}, orologio {b:#x} {c:#x}, fermi {d:#x} {e:#x} {f:#x}");
    let firmware = |name: &str| fwbox::get(fwbox::ADRENO, name).map_err(|e| say!("[adreno] firmware {e}")).ok();
    for wave in [16, 8] {
        let mut g = match Adreno::new(Tablet, Tablet, &LINES, Card { screen: None, wave, firmware: &firmware }) {
            Ok(g) => g,
            Err(e) => return report!(false, "GPU Adreno 320: non parte ({e:?})"),
        };
        TOUCHED.store(CALM, Relaxed);
        text::mark(None);
        let t = now_us();
        match conform::run(&mut g, &LINES, 0, &now_us) {
            Ok(()) => report!(true, "GPU Adreno 320: calcola giusto, {wave} fili insieme, prova in {} us", now_us() - t),
            Err((what, e)) => {
                report!(false, "GPU Adreno 320, {wave} fili insieme: prova {what} ({e:?})");
                g.off();
                continue;
            }
        }
        if let Some(Err(e)) = fb.map(|fb| lights(&mut g, fb)) {
            report!(false, "disegno della GPU: fermo ({e:?})");
        }
        return;
    }
}

type U<'a> = V<'a, u32>;

/// Quanto arriva, fino a 255, di una luce lontana `x`, `y`.
fn glow<'a>(x: U<'a>, y: U<'a>, size: U<'a>) -> U<'a> {
    size * 255 / (x * x + y * y + size)
}

/// Un colore in 16 bit.
fn short(c: U<'_>) -> U<'_> {
    c >> 8 & 0xf800 | c >> 5 & 0x7e0 | c >> 3 & 0x1f
}

/// Luci di sera (docs/manuale-design.md §2) che si muovono sulla carta. Un filo fa quattro punti vicini: così
/// scrive parole intere qualunque siano i byte di un punto.
fn program(bpp: usize) -> Shader {
    Shader::write(64, |g| {
        let [w, words, x0, y0, x1, y1, size] = g.params();
        let (col, y) = (g.gid() % w, g.gid() / w);
        let [a, b, c, d] = [0, 1, 2, 3].map(|i| {
            let x = col * 4 + i;
            let (cyan, cobalt) = (glow(x - x0, y - y0, size), glow(x - x1, y - y1, size));
            let part = |paper: u32, p: u32, q: u32| ((cyan * p + cobalt * q) / 255 + paper).min(255);
            part(0x12, 0x33, 0x2b) << 16 | part(0x16, 0xc8, 0x59) << 8 | part(0x1d, 0xf5, 0xe8)
        });
        let all = match bpp {
            2 => vec![short(a) | short(b) << 16, short(c) | short(d) << 16],
            3 => vec![a | b << 24, b >> 8 | c << 16, c >> 16 | d << 8],
            _ => vec![a, b, c, d],
        };
        let first = y * words + col * all.len() as u32;
        for (k, v) in all.into_iter().enumerate() {
            g.buf(0).put(first + k as u32, v);
        }
    })
}

/// Un'onda fra 0 e `n`, una ogni `ms`: due parabole, che a occhio sono un seno.
fn wave(ms: u64, n: usize) -> u32 {
    let x = (now_us() / 1000 % ms * 2048 / ms) as i32 - 1024;
    (x * (1024 - x.abs()) / 128 + 2048) as u32 * n as u32 / 4096
}

/// Il disegno, senza fine. Le prime righe del primo si confrontano con quelle che fa il processore.
fn lights(g: &mut dyn Gpu, fb: Fb) -> Result<(), Error> {
    const ROWS: usize = 16;
    let top = fb.h * 9 / 16;
    let (w, h, four) = (fb.w, fb.h - top, fb.w / 4);
    let shader = program(fb.bpp);
    let code = shader.code().map_err(Error::Program)?;
    let pipe = g.pipeline(code)?;
    let part = Part { addr: fb.base + top * fb.stride, len: h * fb.stride };
    // SAFETY: la metà bassa dello schermo da qui in poi è solo della GPU.
    let mem = unsafe { g.import(&[part]) }?;
    let out = Span { mem, off: 0, len: part.len as u64 };
    let mut since = now_us();
    for n in 0u64.. {
        let params = [four as u32, fb.stride as u32 / 4, wave(5300, w), wave(3700, h), wave(7900, w), wave(4700, h), (h * h / 40) as u32];
        let p = LINES.next(0);
        g.submit(0, &[Cmd::Dispatch { pipe, params: &params, bufs: &[out], first: 0, threads: (four * h) as u32 }], &[], p)?;
        conform::wait(g, &LINES, p, &now_us)?;
        if n == 0 {
            let mut want = vec![0; ROWS * fb.stride / 4];
            cpu::run_code(code, &params, &mut [&mut want], (four * ROWS) as u32).map_err(Error::Program)?;
            let got = g.map(mem).ok_or(Error::Range)?;
            let line = |y: usize| (0..w * fb.bpp / 4).all(|x| {
                let at = y * fb.stride + 4 * x;
                got[at..at + 4] == want[at / 4].to_le_bytes()
            });
            report!((0..ROWS).all(line), "disegno della GPU: come quello del processore");
            since = now_us();
        }
        if n == 100 {
            say!("[adreno] {w}x{h} punti, {} disegni al secondo", 100_000_000 / (now_us() - since));
        }
    }
    Ok(())
}
