//! Lavori delle schede sulla memoria unificata (docs/fusion-memory.md, sezione 8): unisce le pagine di
//! `unimem.rs`, le schede di `gpus.rs` e chi decide che cosa tenere nella loro memoria
//! (`haiku_fusion::share`).
//!
//! Con una scheda che ha memoria propria lavora quella, e ci tiene le parti più lette; altrimenti
//! lavorano insieme processore e scheda integrata, sulle stesse pagine e senza copie.
//!
//! Solo dal ciclo principale, come `gpus.rs`.

use alloc::{format, vec};

use haiku_fusion::share::{Launch, Pages, Prog, Share, Stats, Tile, PAGE};
use haiku_gpu::hal::{Error, Gpu, Point};
use haiku_gpu::soft::Soft;
use haiku_gpu::{kernels, Code, Op, Program};
use haiku_unimem as um;

use crate::gpus::{self, LINES, SHARE};
use crate::{timer, unimem};

struct Zone;

impl Pages for Zone {
    fn pin(&mut self, at: u32, n: u32) -> Result<usize, Error> {
        unimem::pin(at, n).map_err(|e| match e {
            um::Error::Busy => Error::Busy,
            um::Error::NoSpace => Error::NoSpace,
            um::Error::BadPage | um::Error::Lost => Error::Range,
        })
    }
    fn unpin(&mut self, at: u32, n: u32, cold: bool) {
        unimem::unpin(at, n, cold);
    }
    fn used(&mut self, at: u32, n: u32) {
        unimem::gpu_used(at, n);
    }
    fn learned(&self, at: u32) -> Option<u8> {
        unimem::gpu_learned(at)
    }
}

/// Chi lavora: una scheda con memoria propria, o tutte insieme.
#[derive(Default)]
struct Shop {
    share: Share,
    card: Option<usize>,
}

fn shop() -> &'static mut Shop {
    static mut SHOP: Option<Shop> = None;
    // SAFETY: solo dal ciclo principale, sul core di avvio.
    unsafe { (*core::ptr::addr_of_mut!(SHOP)).get_or_insert_with(Shop::default) }
}

fn on<R>(card: Option<usize>, f: impl FnOnce(&mut dyn Gpu) -> R) -> R {
    match card {
        Some(k) => gpus::on(k, f),
        None => gpus::all(f),
    }
}

impl Shop {
    /// Se la scheda di prima si è fermata, o ne è arrivata una migliore, le copie non valgono più.
    fn settle(&mut self) {
        let best = gpus::roomy();
        let card = best.map(|b| b.0);
        if card != self.card {
            on(self.card, |g| self.share.forget(g, &mut Zone));
            self.card = card;
        }
        // Un quarto resta alla scrivania e ai giochi.
        self.share.set_room(best.map_or(0, |b| b.1 / 4 * 3));
    }
}

/// Traduce un programma per tutte le schede.
pub fn program(code: Code<'_>) -> Result<Prog, Error> {
    gpus::all(|g| Prog::new(g, code))
}

/// Esegue un lancio e aspetta che sia finito: poi la CPU può leggere il risultato. Se la scheda si
/// ferma, il lavoro si rifà sulle altre. `Busy`: non ha ancora finito dopo venti secondi.
pub fn run(l: &Launch<'_>) -> Result<(), Error> {
    let s = shop();
    for _ in 0..TRIES {
        s.settle();
        let p = LINES.next(SHARE);
        match on(s.card, |g| once(&mut s.share, g, l, p)) {
            Err(Error::Lost) if gpus::alive() => on(s.card, |g| s.share.forget(g, &mut Zone)),
            r => return r,
        }
    }
    Err(Error::Lost)
}

fn once(s: &mut Share, g: &mut dyn Gpu, l: &Launch<'_>, p: Point) -> Result<(), Error> {
    let end = timer::now_us() + LIMIT_US;
    let late = || if timer::now_us() > end { Err(Error::Busy) } else { Ok(()) };
    loop {
        match s.run(g, &mut Zone, &LINES, l, p) {
            Err(Error::Busy) => g.poll().and_then(|_| late())?,
            r => break r?,
        }
    }
    while !LINES.reached(p) {
        g.poll().and_then(|_| late())?;
        core::hint::spin_loop();
    }
    s.collect(g, &mut Zone, &LINES);
    Ok(())
}

/// Oltre il limite dei driver, che di una scheda ferma se ne accorgono prima e la staccano dalla RAM. Chi
/// arriva qui potrebbe ancora scriverci: le sue pagine restano ferme finché non finisce.
const LIMIT_US: u64 = 20_000_000;
/// Una scheda alla volta può fermarsi: più di così non ce ne sono.
const TRIES: usize = 9;

/// Prima della sospensione: la memoria delle schede si spegne.
pub fn sleep() {
    let s = shop();
    on(s.card, |g| s.share.forget(g, &mut Zone));
}

// ---- prova ----

/// Dodici fasce da 64 righe di 2048 numeri a 8 bit: 1,5 MB, il doppio della RAM lasciata alla prova.
const BANDS: u32 = 12;
const BAND: u32 = 32;
const WORDS: usize = 512;
const ROWS: u32 = 64;
const PAGES: u32 = BANDS * (BAND + 1) + 1;
const FRAMES: usize = 192;

fn tiles(at: u32, b: u32) -> [Tile; 3] {
    let one = |at| Tile { at, pages: 1 };
    [Tile { at: at + b * BAND, pages: BAND }, one(at + BANDS * BAND), one(at + BANDS * BAND + 1 + b)]
}

/// Tre giri su tutta la matrice con `go`; vero se ogni riga torna uguale al conto della CPU.
fn turns(vp: u32, px: &mut [u32], want: &[i32], prog: &Prog, mut go: impl FnMut(&Launch<'_>) -> Result<(), Error>) -> Result<bool, Error> {
    let out = ((BANDS * BAND + 1) as usize) * 1024;
    let mut same = true;
    for _ in 0..3 {
        for b in 0..BANDS {
            go(&Launch { prog, params: &[WORDS as u32], tiles: &tiles(vp, b), first: 0, threads: ROWS })?;
        }
        for (b, w) in want.chunks(ROWS as usize).enumerate() {
            let got = &mut px[out + b * 1024..][..ROWS as usize];
            same &= got.iter().zip(w).all(|(g, w)| *g as i32 == *w);
            got.fill(0);
        }
    }
    Ok(same)
}

fn line(who: &str, r: Result<bool, Error>, us: u64, s: Stats) {
    let all = (s.local + s.ram).max(1);
    kprintln!(&match r {
        Ok(true) => format!("[ok] schede e memoria unificata, {who}: matrice da 1536 KB giusta tre volte in {us} us; letti dalla copia nella scheda {}%, copie {}", s.local * 100 / all, s.copies),
        Ok(false) => format!("[ERRORE] schede e memoria unificata, {who}: risultato sbagliato"),
        Err(e) => format!("[ERRORE] schede e memoria unificata, {who}: {e:?}"),
    });
}

/// Una matrice più grande della RAM che le si lascia, moltiplicata dalle schede del PC e poi da una
/// scheda finta con memoria per cinque fasce su dodici: così la parte che tiene le copie si prova anche
/// dove una scheda così non c'è.
pub fn selftest(cores: u32) {
    // Con poca RAM promessa altrove (nessun disco, nessuna VRAM) la prova sta tutta in RAM.
    let small = unimem::limit(Some(FRAMES)) && unimem::capacity() >= PAGES as usize;
    if !small {
        unimem::limit(None);
    }
    let Some(p) = unimem::alloc(um::key("prova", "matrice"), PAGES as usize) else {
        unimem::limit(None);
        return;
    };
    // SAFETY: memoria appena presa, di `PAGES` pagine.
    let px = unsafe { core::slice::from_raw_parts_mut(p as *mut u32, PAGES as usize * 1024) };
    let mut x = 7u32;
    for w in &mut px[..(BANDS * BAND) as usize * 1024 + WORDS] {
        x = x.wrapping_mul(0x5851_f42d).wrapping_add(0x1405_7b7f);
        *w = x ^ x >> 13;
    }
    let sum = |a: &[u32], b: &[u32]| a.iter().zip(b).flat_map(|(a, b)| a.to_le_bytes().into_iter().zip(b.to_le_bytes())).map(|(a, b)| a as i8 as i32 * b as i8 as i32).sum::<i32>();
    let v = &px[(BANDS * BAND) as usize * 1024..][..WORDS];
    let want: vec::Vec<i32> = px[..(BANDS * BAND) as usize * 1024].chunks(WORDS).map(|r| sum(r, v)).collect();

    let mut prog = Program::<96>::new();
    kernels::matvec8(&mut prog);
    let (vp, code) = (unimem::page(p), prog.code());
    let t = timer::now_us();
    let r = code.map_err(Error::Program).and_then(|c| {
        let q = program(c)?;
        let r = turns(vp, px, &want, &q, run);
        gpus::all(|g| g.drop_pipeline(q.pipe)).and(r)
    });
    line(gpus::roomy().map_or("in RAM", |_| "con memoria propria"), r, timer::now_us() - t, shop().share.stats());

    let room = 5 * BAND as u64 + 1;
    let (mut zone, mut ops) = (vec![0u32; (room * PAGE / 4) as usize], vec![Op::Loop; 96]);
    let mut far = Soft::<32, 2>::new("scheda di prova", &mut zone, &mut ops, &LINES, timer::now_ns).with(cores as u16, gpus::compile).apart();
    let mut s = Share::default();
    s.set_room(room * PAGE);
    let t = timer::now_us();
    let r = code.map_err(Error::Program).and_then(|c| {
        let q = Prog::new(&mut far, c)?;
        turns(vp, px, &want, &q, |l| once(&mut s, &mut far, l, LINES.next(SHARE)))
    });
    line("scheda finta", r, timer::now_us() - t, s.stats());
    s.forget(&mut far, &mut Zone);

    let sh = shop();
    let all = Tile { at: vp, pages: PAGES };
    let _ = on(sh.card, |g| sh.share.release(g, &mut Zone, &LINES, all));
    unimem::free(p);
    unimem::limit(None);
}
