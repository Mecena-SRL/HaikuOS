//! Prove uguali per il driver di ogni scheda vera, contro la sua scheda finta (`Fake`): `banco!` le
//! mette tutte in fila. Ciò che una scheda ha di suo si prova nel suo file.
#![allow(dead_code)]
#[path = "../../../hgpu/tests/caso/mod.rs"]
pub mod caso;
#[path = "../../../h3d/tests/scene/mod.rs"]
mod scene;

use caso::Taste;
use haiku_gpu::hal::{Cmd, Error, Gpu, Heap, Lines, Mem, Part, Point, Screen, Span, Work};
use haiku_gpu::host::Host;
use haiku_gpu::surface::Rect;
use haiku_gpu::{conform, kernels, AtomOp, Program};
use hdraw::raster::Mask;
use hdraw::{Bitmap, Come, Cosa, Dove, Film, Lista, Scheda};
use std::sync::Arc;

/// Lo schermo del firmware: byte da una riga all'altra e misura.
pub const PITCH: u32 = 1280;
pub const WIDE: u16 = 300;
pub const HIGH: u16 = 200;

const BUDGET: Error = Error::Program(haiku_gpu::Error::Budget);

/// Una scheda finta.
pub trait Fake: Host + Clone {
    type Gpu: Gpu;
    /// Quanti modelli imita.
    const KINDS: usize;
    /// Divide due float come il processore, fino all'ultimo bit.
    const DIV: bool = true;
    /// I fili del blocco più grande che si possono aspettare tra loro.
    const BLOCK: u32 = 1024;

    fn new(kind: usize) -> Self;
    fn power(&self, lines: &'static Lines) -> Result<Self::Gpu, Error>;
    fn name(&self) -> &'static str;

    /// RAM di un altro programma, che la scheda può vedere; resta fino alla fine della prova.
    fn lend(&self, words: usize) -> &'static mut [u32];
    /// Ciò che mostra lo schermo, riga dopo riga (`PITCH`), e un po' di memoria intorno: 64 parole prima
    /// e dopo.
    fn pixels(&self) -> Vec<u32>;
    /// Il lancio numero `n`, da adesso, non finirà mai.
    fn fuse(&self, n: u32);
    fn sleep(&self, us: u64);
    /// La RAM basta ancora per `n` richieste.
    fn quota(&self, n: Option<usize>);
    /// Pezzi di RAM presi e pagine che la scheda vede.
    fn held(&self) -> (usize, usize);
    /// Abbandonata dal driver: non può più toccare la RAM.
    fn silent(&self) -> bool;
    /// Righe scritte dal driver nel registro di avvio, e volte che ha dovuto ripartire.
    fn notes(&self) -> Vec<String>;
    fn restarts(&self) -> u32;
    /// S3: perde tutto tranne la RAM. Falso = il suo driver non la sa ancora risvegliare.
    fn s3(&self) -> bool {
        false
    }
    /// Dopo una fila lunga di invii.
    fn busy(&self) {}
    /// Dopo un lancio con questi byte di memoria del blocco.
    fn group(&self, bytes: u32);
}

#[macro_export]
macro_rules! banco {
    ($fake:ty: $($name:ident)*) => {
        $(#[test]
        fn $name() {
            banco::$name::<$fake>()
        })*
    };
    ($fake:ty) => {
        $crate::banco!($fake: conformita programmi_a_caso schermo senza_fine fila_piena memorie resti ram_finita blocco_e_orologio confini scena sonno scrivania);
    };
}

pub fn lines() -> &'static Lines {
    Box::leak(Box::default())
}

/// Ogni modello, acceso.
fn each<F: Fake>() -> impl Iterator<Item = (F, F::Gpu, &'static Lines)> {
    (0..F::KINDS).map(|k| {
        let (f, lines) = (F::new(k), lines());
        let g = f.power(lines).unwrap_or_else(|e| panic!("{}: {e:?}\n{}", f.name(), f.notes().join("\n")));
        (f, g, lines)
    })
}

pub fn all(mem: Mem, words: usize) -> Span {
    Span { mem, off: 0, len: 4 * words as u64 }
}

/// Guarda finché il punto non arriva, e raccoglie gli errori che la scheda dice intanto.
pub fn until(g: &mut impl Gpu, lines: &Lines, p: Point) -> Vec<Error> {
    let mut errors = vec![];
    while !lines.reached(p) && errors.last() != Some(&Error::Lost) {
        errors.extend(g.poll().err());
    }
    errors
}

/// Un invio, fino in fondo.
pub fn run(g: &mut impl Gpu, lines: &Lines, cmds: &[Cmd]) {
    let p = lines.next(0);
    g.submit(0, cmds, &[], p).unwrap();
    assert_eq!(until(g, lines, p), []);
}

/// Una memoria con queste parole.
pub fn load(g: &mut impl Gpu, lines: &Lines, heap: Heap, v: &[u32]) -> Mem {
    let m = g.alloc(4 * v.len() as u64, heap).unwrap();
    if let Some(b) = g.map(m) {
        b.chunks_exact_mut(4).zip(v).for_each(|(b, v)| b.copy_from_slice(&v.to_le_bytes()));
        return m;
    }
    let t = load(g, lines, Heap::Shared, v);
    run(g, lines, &[Cmd::Copy { src: all(t, v.len()), dst: all(m, v.len()) }]);
    g.free(t).unwrap();
    m
}

/// Le prime `n` parole di una memoria; una copia, se la CPU non la vede.
pub fn words(g: &mut impl Gpu, lines: &Lines, m: Mem, n: usize) -> Vec<u32> {
    if let Some(b) = g.map(m) {
        return b.chunks_exact(4).take(n).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect();
    }
    let t = g.alloc(4 * n as u64, Heap::Shared).unwrap();
    run(g, lines, &[Cmd::Copy { src: all(m, n), dst: all(t, n) }]);
    let v = words(g, lines, t, n);
    g.free(t).unwrap();
    v
}

pub fn conformita<F: Fake>() {
    for (f, mut g, lines) in each::<F>() {
        assert_eq!((g.info().name, g.screens()), (f.name(), &[Screen { w: WIDE, h: HIGH }][..]));
        for _ in 0..3 {
            let done = conform::run(&mut g, lines, 3, &|| f.now_us());
            assert_eq!(done, Ok(()), "{}: {}", f.name(), f.notes().join("\n"));
        }
        assert_eq!((f.notes().len(), f.restarts()), (0, 0), "{}: {}", f.name(), f.notes().join("\n"));
    }
}

/// Programmi a caso, dal registro alla memoria: gli stessi risultati dell'interprete.
pub fn programmi_a_caso<F: Fake>() {
    let n = std::env::var("SEMI").ok().and_then(|s| s.parse().ok()).unwrap_or(120u64);
    let mut cards: Vec<_> = each::<F>().collect();
    for seed in 0..n {
        let i = seed as usize % F::KINDS;
        let (f, g, lines) = &mut cards[i];
        let c = caso::caso(seed, Taste { wild: true, loose: true, div: F::DIV, group: seed / 12 % 3 == 1, rows: seed / 12 % 3 == 2 });
        let threads = [64u32, 100, 128][seed as usize % 5 % 3].next_multiple_of(c.p.block);
        let start = c.start(threads);
        let heap = |i: u64| if seed >> i & 1 == 0 { Heap::Shared } else { Heap::Local };
        let bufs = [&c.input, &start[0], &start[1]];
        let bufs: Vec<_> = (0..).zip(bufs).map(|(i, v)| all(load(g, lines, heap(i), v), v.len())).collect();
        let pipe = g.pipeline(c.p.code().unwrap()).unwrap();
        // Uno su due in due pezzi, dal secondo al primo.
        let half = (seed as u32 % 2 * threads / 2).next_multiple_of(c.p.block).min(threads);
        let params = &c.params(threads)[..];
        let part = |first, threads| Cmd::Dispatch { pipe, params, bufs: &bufs, first, threads };
        run(g, lines, &[part(half, threads - half), part(0, half)]);
        let got = [1, 2].map(|i| words(g, lines, bufs[i].mem, bufs[i].len as usize / 4));
        // Chi non divide come l'interprete arrotonda due volte anche in `FMad`.
        let want = if F::DIV { c.want(threads) } else { c.want_as(caso::DUE, params, threads).unwrap() };
        assert_eq!(c.differ(&want, &got, 0.0), None, "seme {seed}, {}", f.name());
        bufs.iter().for_each(|b| g.free(b.mem).unwrap());
        g.drop_pipeline(pipe).unwrap();
    }
}

/// Un po' di tutto ciò che il motore 2D sa disegnare: ogni fotogramma la finestra è un po' più in là.
fn foglio(l: &mut Lista, foto: &Bitmap, lettere: &[Arc<Mask>], giro: i32) {
    use hdraw::geom::Rect;
    let (tutto, f) = (Rect::new(0, 0, 130, 100), Rect::new(9 + 3 * giro, 5 + giro, 108, 78));
    let mut p = Dove::Elenco(l);
    p.metti(tutto, 255, Cosa::Immagine { b: foto.clone(), r: tutto, rad: 0, come: Come::Da(-3, 0), opaca: false });
    p.metti(tutto, 255, Cosa::Ombra { r: f.offset(0, 6), rad: 12, b: 14, buco: f.inset(12), c: 0x5000_0000 });
    p.prendi(tutto, f, 12);
    p.metti(f, 255, Cosa::Piena { r: f, rad: 0, c: [0xFFFF_FCF7; 2] });
    p.metti(f, 200, Cosa::Piena { r: Rect { h: 22, ..f }, rad: 0, c: [0xFFF4_F0E8, 0xFF80_90D8] });
    p.metti(f, 255, Cosa::Immagine { b: foto.clone(), r: Rect::new(f.x + 66, f.y + 26, 34, 22), rad: 7, come: Come::Stira, opaca: false });
    p.metti(f, 255, Cosa::Filo { r: Rect::new(f.x + 66, f.y + 26, 34, 22), rad: 7, w: 2, c: 0x80D0_4020 });
    p.metti(f, 255, Cosa::Segmento { a: (16 * f.x + 90, 16 * f.y + 700), d: (1400, 300), rag: 24, c: 0xC020_60D0 });
    p.metti(f, 130, Cosa::Maschera { m: lettere[3].clone(), x: f.x + 80, y: f.y + 50, c: 0xFFE0_2040 });
    for riga in 0..2 {
        let parole = (0..7).map(|i| (lettere[(5 * i + riga) as usize % lettere.len()].clone(), f.x + 8 + 8 * i));
        p.scritta(f, 255, parole, f.y + 30 + 13 * riga, f.y + 40 + 13 * riga, 200 * (riga % 2), 0xFF1B_2A3E);
    }
    p.rendi(tutto);
    p.metti(tutto, 255, Cosa::Vetro { r: Rect::new(14, 66, 100, 30), rad: 14, tinta: 0xA0FF_FFFF, f: 6, passate: 2, n: 0 });
    // Un filmato rimpicciolito, e uno a grandezza naturale che riempie una tessera.
    let film = |w: i32, h: i32, r| Cosa::Film { f: Film::nuovo((w, h), w, giro % 2 == 0, giro == 1, foto.px[..Film::parole(w, h)].to_vec().into()).unwrap(), r, rad: 0 };
    p.metti(tutto, 255, film(48, 36, Rect::new(84, 4, 40, 30)));
    p.metti(tutto, 255, film(64, 64, Rect::new(0, 0, 64, 64)));
}

/// La scrivania dipinta dalla scheda: gli stessi pixel del processore, col programma nella sua lingua.
pub fn scrivania<F: Fake>() {
    const W: usize = 130;
    let n = W * 100;
    let foto = Bitmap { w: 140, h: 100, px: (0..140 * 100u32).map(|i| (i ^ i >> 9).wrapping_mul(0x1_0307) | 0xFF << 24).collect::<Vec<_>>().into() };
    let lettere: Vec<_> = (1..20).map(|k: u32| Arc::new(Mask::new(0, 0, 7, 11, (0..77).map(|i| (i * k * 37 >> 2) as u8).collect()))).collect();
    for (k, (f, mut g, lines)) in each::<F>().enumerate() {
        let mut s = Scheda::nuova(&mut g, Point { line: 1, value: 0 }).unwrap();
        let out = f.lend(n);
        // SAFETY: `out` resta fino alla fine, e la si guarda quando la scheda ha finito.
        let uscita = unsafe { g.import(&[Part { addr: out.as_ptr() as usize, len: 4 * n }]) }.unwrap();
        let aspetta = |g: &mut dyn Gpu, p: Point| conform::wait(g, lines, p, &|| f.now_us());
        let (mut a, mut mie, mut sue) = (vec![0u32; n], Lista::default(), Lista::default());
        // Una finestra che si muove si vede sul primo modello: sugli altri basta un fotogramma.
        for giro in 0..if k == 0 { 3 } else { 1 } {
            for l in [&mut mie, &mut sue] {
                l.comincia(W as i32, 100);
                foglio(l, &foto, &lettere, giro);
            }
            mie.dipingi(&mut a, W, &hvideo::Solo);
            sue.dipingi_su(&mut s, &mut g, &aspetta, Some(uscita)).unwrap();
            s.consegna(&mut g, &aspetta, &mut sue).unwrap();
            let male = a.iter().zip(&*out).position(|(a, b)| a != b);
            assert_eq!(male.map(|k| (k % W, k / W)), None, "{}, giro {giro}: {}", f.name(), f.notes().join("\n"));
        }
        g.free(uscita).unwrap();
        s.libera(&mut g);
        assert_eq!(f.restarts(), 0, "{}", f.name());
    }
}

pub fn schermo<F: Fake>() {
    for (f, mut g, lines) in each::<F>() {
        // Un'immagine più grande dello schermo, che comincia a metà di una memoria.
        let (w, h) = (330, 230);
        let v: Vec<u32> = (0..w * h + 5).map(|i| i as u32 * 3).collect();
        let mut want = f.pixels();
        for (n, r) in [(10, 20, 100, 50), (290, 190, 40, 40), (299, 199, 1, 1), (300, 0, 30, 9), (310, 5, 9, 9), (0, 200, 9, 30), (7, 220, 9, 9), (5, 5, 0, 0), (0, 0, 300, 200)].into_iter().enumerate() {
            let m = load(&mut g, lines, [Heap::Shared, Heap::Local][n % 2], &v);
            let src = Span { mem: m, off: 20, len: 4 * (w * h) as u64 };
            for y in r.1 as usize..(r.1 + r.3).min(HIGH) as usize {
                for x in r.0 as usize..(r.0 + r.2).min(WIDE) as usize {
                    want[64 + y * PITCH as usize / 4 + x] = 3 * (5 + y * w + x) as u32;
                }
            }
            let rect = Rect { x: r.0, y: r.1, w: r.2, h: r.3 };
            run(&mut g, lines, &[Cmd::Present { screen: 0, src, pitch: 4 * w as u32, rect }]);
            assert!(f.pixels() == want, "{}: rettangolo {n}", f.name());
            let none = Cmd::Present { screen: 1, src, pitch: 4 * w as u32, rect };
            assert_eq!(g.submit(0, &[none], &[], lines.next(0)), Err(Error::Range));
            g.free(m).unwrap();
        }
    }
}

/// Un lancio che non finisce mai: la scheda riparte, i lavori dopo di lui si fanno, l'errore si dice
/// una volta. Se succede tre volte di fila si rinuncia.
pub fn senza_fine<F: Fake>() {
    for (f, mut g, lines) in each::<F>() {
        let mems = [(); 8].map(|_| g.alloc(4000, Heap::Local).unwrap());
        f.fuse(3);
        for (i, m) in mems.iter().enumerate() {
            g.submit(0, &[Cmd::Fill { dst: all(*m, 1000), value: i as u32 + 1 }], &[], Point { line: 0, value: i as u64 + 1 }).unwrap();
        }
        assert_eq!(until(&mut g, lines, Point { line: 0, value: 8 }), [BUDGET], "{}", f.name());
        assert_eq!(f.restarts(), 1);
        assert!(f.notes()[0].contains("all'invio 4")); // il primo è del driver
        for (i, m) in mems.iter().enumerate() {
            let want = if i == 2 { 0 } else { i as u32 + 1 };
            assert!(words(&mut g, lines, *m, 1000).iter().all(|v| *v == want), "{}: {i}", f.name());
        }
        assert_eq!(conform::run(&mut g, lines, 3, &|| f.now_us()), Ok(()));
        // Una lunga pausa prima di un lavoro non è un lavoro lungo.
        f.sleep(60_000_000);
        run(&mut g, lines, &[Cmd::Fill { dst: all(mems[0], 1000), value: 7 }]);
        let mut errors = vec![];
        while errors.last() != Some(&Error::Lost) {
            f.fuse(1);
            let p = lines.next(0);
            g.submit(0, &[Cmd::Fill { dst: all(mems[0], 1000), value: 9 }], &[], p).unwrap();
            errors.extend(until(&mut g, lines, p));
        }
        assert_eq!(errors, [BUDGET, BUDGET, Error::Lost]);
        assert_eq!((g.submit(0, &[], &[], lines.next(0)), g.poll(), f.silent()), (Err(Error::Lost), Err(Error::Lost), true));
        g.free(mems[0]).unwrap();
    }
}

/// Molti invii di fila, ognuno sul risultato di quello prima: otto alla volta, in ordine, mentre la
/// coda gira più volte. In ognuno una copia prima e una dopo: chi legge soltanto non deve ricordare ciò che
/// un altro ha cambiato, nemmeno se intanto un altro ancora leggeva lì accanto.
pub fn fila_piena<F: Fake>() {
    let mut p = Program::<64>::new();
    let (g0, n, three, four) = (p.gid(), p.param(0), p.konst(3), p.konst(4));
    let at = p.mul(g0, four);
    let v = p.load(0, at);
    let v = p.mad(v, three, n);
    p.store(0, at, v);
    for (f, mut g, lines) in each::<F>() {
        for heap in [Heap::Shared, Heap::Local] {
            let (m, t) = (g.alloc(440, heap).unwrap(), g.alloc(840, heap).unwrap());
            let (pipe, from) = (g.pipeline(p.code().unwrap()).unwrap(), lines.next(0).value - 1);
            let (mut was, mut want, mut busy) = (0u32, 0u32, 0);
            let (fence, bufs) = (Cmd::Barrier { after: Work::ALL, before: Work::ALL }, [all(m, 100)]);
            let copy = |k: u64| Cmd::Copy { src: bufs[0], dst: Span { mem: t, off: 400 * k, len: 400 } };
            let beside = Cmd::Copy { src: Span { mem: m, off: 400, len: 40 }, dst: Span { mem: t, off: 800, len: 40 } };
            for n in 1..=100u32 {
                let params = [n, n + 7];
                let [a, b] = [0, 1].map(|k| Cmd::Dispatch { pipe, params: &params[k..=k], bufs: &bufs, first: 0, threads: 100 });
                let cmds = [copy(0), fence, a, fence, b, beside, fence, copy(1)];
                was = want;
                want = params.iter().fold(want, |v, k| v.wrapping_mul(3).wrapping_add(*k));
                while let Err(e) = g.submit(0, &cmds, &[], Point { line: 0, value: from + n as u64 }) {
                    assert_eq!((e, from + n as u64 - lines.next(0).value), (Error::Busy, 8));
                    busy += 1;
                    g.poll().unwrap();
                }
            }
            assert_eq!(until(&mut g, lines, Point { line: 0, value: from + 100 }), []);
            assert_eq!(words(&mut g, lines, m, 100), [want; 100], "{}", f.name());
            assert_eq!(words(&mut g, lines, t, 200), [[was; 100], [want; 100]].concat(), "{}", f.name());
            assert!(busy > 0 && f.restarts() == 0);
        }
        f.busy();
    }
}

/// RAM d'altri, memorie e programmi che vanno e vengono, finché non c'è più posto.
pub fn memorie<F: Fake>() {
    for (f, mut g, lines) in each::<F>() {
        let g = &mut g;
        let fill = |g: &mut F::Gpu, dst: Span, value: u32| run(g, lines, &[Cmd::Fill { dst, value }]);
        // RAM d'altri che comincia e finisce in mezzo a una pagina.
        let (a, b) = (f.lend(4096), f.lend(4096));
        let part = |s: &[u32]| Part { addr: s.as_ptr() as usize, len: 4 * s.len() };
        // SAFETY: `a` e `b` restano fino alla fine e la scheda li usa da sola.
        let m = unsafe { g.import(&[part(&a[3..1500])]) }.unwrap();
        fill(g, Span { mem: m, off: 8, len: 4 * 1494 }, 5);
        assert!(a.iter().enumerate().all(|(i, v)| *v == if (5..1499).contains(&i) { 5 } else { 0 }));
        assert_eq!(g.map(m).map(|m| m.len()), Some(4 * 1497));
        g.free(m).unwrap();
        // Pezzi sparsi, che per la scheda stanno in fila.
        // SAFETY: come sopra.
        let m = unsafe { g.import(&[part(&b[1000..1024]), part(&a[2048..3072]), part(&b[..7])]) }.unwrap();
        assert!(g.map(m).is_none());
        fill(g, all(m, 24 + 1024 + 7), 6);
        assert!(b[1000..1024].iter().chain(&a[2048..3072]).chain(&b[..7]).all(|v| *v == 6) && b[7] == 0 && b[999] == 0 && a[3072] == 0);
        g.free(m).unwrap();
        // SAFETY: rifiutati, non li usa nessuno.
        let bad = [&[][..], &[part(&a[..5]), part(&b[..5])], &[part(&a[..0])]].map(|p| unsafe { g.import(p) });
        assert_eq!(bad, [Err(Error::Range); 3]);
        // Una memoria grande, che la scheda vede fino in fondo.
        let (m, end) = (g.alloc(5 << 20, Heap::Shared).unwrap(), (5 << 20) - 4096);
        fill(g, Span { mem: m, off: end, len: 4096 }, 7);
        assert!(g.map(m).unwrap()[end as usize..].chunks(4).all(|v| v == 7u32.to_le_bytes()));
        g.free(m).unwrap();
        // Uno stesso posto che cambia RAM mentre la scheda lavora: la voce vecchia non deve servire.
        let other = g.alloc(100_000, Heap::Local).unwrap();
        for n in 1..50u32 {
            let m = g.alloc(4096 * (1 + n as u64 % 5), Heap::Shared).unwrap();
            assert!(words(g, lines, m, 1024).iter().all(|v| *v == 0));
            let (p, q) = (Point { line: 1, value: 2 * n as u64 }, Point { line: 1, value: 2 * n as u64 + 1 });
            g.submit(0, &[Cmd::Fill { dst: all(m, 1024), value: n }], &[], p).unwrap();
            while g.submit(0, &[Cmd::Fill { dst: all(other, 25_000), value: n }], &[], q) == Err(Error::Busy) {
                g.poll().unwrap();
            }
            assert_eq!(until(g, lines, p), []);
            assert!(words(g, lines, m, 1024).iter().all(|v| *v == n));
            g.free(m).unwrap();
        }
        assert_eq!(until(g, lines, Point { line: 1, value: 99 }), []);
        g.free(other).unwrap();
        // Tutto ciò che si è preso torna indietro, anche quando non c'è più posto.
        let before = f.held();
        let mut p = Program::<64>::new();
        kernels::copy(&mut p);
        for heap in [Heap::Local, Heap::Shared] {
            let (mut pipes, mut mems) = (vec![], vec![]);
            let full = loop {
                match g.pipeline(p.code().unwrap()) {
                    Ok(p) => pipes.push(p),
                    Err(e) => break e,
                }
            };
            let none = loop {
                match g.alloc(5000, heap) {
                    Ok(m) => mems.push(m),
                    Err(e) => break e,
                }
            };
            assert_eq!((full, pipes.len(), none, mems.len()), (Error::NoSpace, 64, Error::NoSpace, 128));
            assert_eq!((g.pipeline(p.code().unwrap()), g.alloc(9, heap)), (Err(Error::NoSpace), Err(Error::NoSpace)));
            // SAFETY: rifiutata, non la usa nessuno.
            assert_eq!(unsafe { g.import(&[part(&a[1000..1050])]) }, Err(Error::NoSpace));
            pipes.into_iter().for_each(|p| g.drop_pipeline(p).unwrap());
            mems.into_iter().for_each(|m| g.free(m).unwrap());
            assert_eq!((g.alloc(0, heap), g.alloc((1 << 30) + 1, heap)), (Err(Error::NoSpace), Err(Error::NoSpace)));
            assert_eq!(f.held(), before);
        }
        // SAFETY: come sopra.
        let m = unsafe { g.import(&[part(&a[1000..1050])]) }.unwrap();
        g.free(m).unwrap();
        assert_eq!(f.held(), before);
        // I posti finiscono, la memoria della scheda no: resta tutta libera.
        let mems = [(); 128].map(|_| g.alloc(9, Heap::Shared).unwrap());
        for _ in 0..200 {
            assert_eq!(g.alloc(5000, Heap::Local), Err(Error::NoSpace));
        }
        mems.into_iter().for_each(|m| g.free(m).unwrap());
        let m = g.alloc(g.info().local.clamp(4, 1 << 30), Heap::Local).unwrap();
        g.free(m).unwrap();
    }
}

/// Una memoria nuova è a zero, qualunque cosa le succeda per prima: nessuno legge i resti di un altro.
pub fn resti<F: Fake>() {
    for (f, mut g, lines) in each::<F>() {
        let g = &mut g;
        let full: Vec<u32> = (1..=5000).collect();
        for round in 0..12 {
            // Chi c'era prima.
            let old = load(g, lines, Heap::Local, &full);
            g.free(old).unwrap();
            let m = g.alloc(20_000, Heap::Local).unwrap();
            let mut want = vec![0; 5000];
            match round {
                0 => {}
                1 => {
                    run(g, lines, &[Cmd::Fill { dst: Span { mem: m, off: 400, len: 4000 }, value: 9 }]);
                    want[100..1100].fill(9);
                }
                2 => {
                    run(g, lines, &[Cmd::Fill { dst: all(m, 5000), value: 8 }]);
                    want.fill(8);
                }
                3 => {
                    // Due comandi sulla stessa memoria: si azzera una volta sola, prima del primo.
                    let [a, b] = [(0, 400), (4000, 400)].map(|(off, len)| Cmd::Fill { dst: Span { mem: m, off, len }, value: 7 });
                    run(g, lines, &[a, b]);
                    want[..100].fill(7);
                    want[1000..1100].fill(7);
                }
                4 => {
                    // L'invio che doveva azzerarla è rifiutato: ci pensa quello dopo.
                    let bad = [Cmd::Fill { dst: Span { mem: m, off: 0, len: 400 }, value: 6 }, Cmd::Fill { dst: all(m, 5001), value: 6 }];
                    assert_eq!(g.submit(0, &bad, &[], lines.next(0)), Err(Error::Range));
                }
                5 => {
                    // L'invio che doveva azzerarla non finisce, e quello dopo ci conta.
                    f.fuse(1);
                    let (p, q) = (lines.next(0), Point { line: 0, value: lines.next(0).value + 1 });
                    g.submit(0, &[Cmd::Fill { dst: Span { mem: m, off: 0, len: 400 }, value: 5 }], &[], p).unwrap();
                    g.submit(0, &[Cmd::Fill { dst: Span { mem: m, off: 800, len: 400 }, value: 4 }], &[], q).unwrap();
                    assert_eq!(until(g, lines, q), [BUDGET]);
                    want[200..300].fill(4);
                }
                _ => {
                    // Una parte, e subito letta.
                    let t = g.alloc(20_000, Heap::Shared).unwrap();
                    let fence = Cmd::Barrier { after: Work::ALL, before: Work::ALL };
                    let (off, len) = (400 * round as u64, 40);
                    run(g, lines, &[Cmd::Fill { dst: Span { mem: m, off, len }, value: 3 }, fence, Cmd::Copy { src: all(m, 5000), dst: all(t, 5000) }]);
                    want[off as usize / 4..][..10].fill(3);
                    assert!(words(g, lines, t, 5000) == want, "{}: {round}", f.name());
                    g.free(t).unwrap();
                }
            }
            assert!(words(g, lines, m, 5000) == want, "{}: {round}", f.name());
            g.free(m).unwrap();
        }
    }
}

/// Se la RAM finisce a metà di un lavoro, ciò che si era preso torna indietro.
pub fn ram_finita<F: Fake>() {
    let live = [false, true].map(|poor| {
        let f = F::new(F::KINDS / 2);
        let mut g = f.power(lines()).unwrap();
        let mut p = Program::<64>::new();
        kernels::copy(&mut p);
        // Così grande che servono più tabelle.
        for n in 0.. {
            f.quota(poor.then_some(n));
            if g.alloc(5 << 20, Heap::Shared).and_then(|m| g.free(m)).is_ok() {
                break;
            }
        }
        for n in 0.. {
            f.quota(poor.then_some(n));
            if g.pipeline(p.code().unwrap()).and_then(|p| g.drop_pipeline(p)).is_ok() {
                break;
            }
        }
        f.held()
    });
    assert_eq!(live[0], live[1]);
}

/// La memoria del blocco, di ogni misura, e l'orologio senza barriere in mezzo.
pub fn blocco_e_orologio<F: Fake>() {
    for (f, mut g, lines) in each::<F>() {
        let m = g.alloc(256, Heap::Shared).unwrap();
        for (n, group) in [1u32, 256, 257, 512, 1024, 2000, 8192].into_iter().enumerate() {
            let t = g.alloc(16, [Heap::Shared, Heap::Local][n % 2]).unwrap();
            let mut p = Program::<64>::new();
            (p.block, p.group) = (64, group);
            // Il primo filo lascia un numero in fondo alla memoria del blocco, e lo leggono tutti.
            let (l, zero, end, four, g0, b) = (p.lid(), p.konst(0), p.konst(4 * (group - 1)), p.konst(4), p.gid(), p.group());
            let first = p.eq(l, zero);
            p.begin_if(first);
            let v = p.add(b, four);
            p.gstore(end, v);
            p.end_if();
            p.barrier();
            let (v, at) = (p.gload(end), p.mul(l, four));
            let v = p.mad(g0, end, v);
            p.store(0, at, v);
            let pipe = g.pipeline(p.code().unwrap()).unwrap();
            let clock = |off| Cmd::Timestamp { dst: Span { mem: t, off, len: 8 } };
            run(&mut g, lines, &[clock(0), Cmd::Dispatch { pipe, params: &[], bufs: &[all(m, 64)], first: 192, threads: 64 }, clock(8)]);
            let want: Vec<u32> = (0..64).map(|i| (192 + i) * 4 * (group - 1) + 3 + 4).collect();
            assert_eq!(words(&mut g, lines, m, 64), want, "{}: {group}", f.name());
            f.group(4 * group);
            let v = words(&mut g, lines, t, 4);
            assert!(v[1] == 0 && v[3] == 0 && v[0] < v[2], "{v:?}");
            g.drop_pipeline(pipe).unwrap();
            g.free(t).unwrap();
        }
        // Blocchi grandi e piccoli insieme, senza barriere in mezzo: ognuno rovescia i suoi numeri.
        let (m, blocks) = (g.alloc(5 * 4096, Heap::Shared).unwrap(), [64, F::BLOCK / 2, 64, F::BLOCK, 64]);
        let pipes = blocks.map(|n| {
            let mut p = Program::<64>::new();
            (p.block, p.group) = (n, n);
            let (l, last, four, g0) = (p.lid(), p.konst(n - 1), p.konst(4), p.gid());
            let at = p.mul(l, four);
            p.gstore(at, g0);
            p.barrier();
            let far = p.sub(last, l);
            let far = p.mul(far, four);
            let (v, at) = (p.gload(far), p.mul(g0, four));
            p.store(0, at, v);
            g.pipeline(p.code().unwrap()).unwrap()
        });
        let bufs = [all(m, 5 * 1024)];
        let cmds: Vec<_> = (0..).zip(pipes).map(|(k, pipe)| Cmd::Dispatch { pipe, params: &[], bufs: &bufs, first: 1024 * k, threads: 1024 }).collect();
        run(&mut g, lines, &cmds);
        let want: Vec<u32> = (0..5 * 1024).map(|i| i ^ (blocks[i as usize / 1024] - 1)).collect();
        assert_eq!(words(&mut g, lines, m, 5 * 1024), want, "{}", f.name());
    }
}

/// Fili contati una volta sola, un buffer vuoto, uno più lungo di 2 MB.
pub fn confini<F: Fake>() {
    const LONG: u64 = (2 << 20) + 64;
    for (f, mut g, lines) in each::<F>() {
        let (few, long) = (g.alloc(16, Heap::Shared).unwrap(), g.alloc(LONG, Heap::Shared).unwrap());
        let (mut p, buf) = (Program::<64>::new(), haiku_gpu::Mem::Buf);
        p.block = 1;
        let (zero, one, four, end) = (p.konst(0), p.konst(1), p.konst(4), p.konst(LONG as u32 - 4));
        // Quanti fili sono passati, e la somma di ciò che leggono dove non c'è niente.
        p.atom(AtomOp::Add, buf(0), zero, one);
        p.store(2, zero, one);
        let (none, past) = (p.load(2, zero), p.add(end, four));
        p.store(1, past, one);
        let past = p.load(1, past);
        let v = p.add(none, past);
        p.atom(AtomOp::Add, buf(0), four, v);
        // L'ultima parola del buffer lungo, contata da tutti.
        p.atom(AtomOp::Add, buf(1), end, one);
        let pipe = g.pipeline(p.code().unwrap()).unwrap();
        let bufs = [all(few, 4), all(long, LONG as usize / 4), all(few, 0)];
        let count = |first, threads| Cmd::Dispatch { pipe, params: &[], bufs: &bufs, first, threads };
        run(&mut g, lines, &[count(0, 1007), count(5, 3), count(64, 16)]);
        let last = Cmd::Copy { src: Span { mem: long, off: LONG - 4, len: 4 }, dst: Span { mem: few, off: 8, len: 4 } };
        run(&mut g, lines, &[last]);
        assert_eq!(words(&mut g, lines, few, 4), [1026, 0, 1026, 0], "{}", f.name());
    }
}

/// Il computer dorme, coi lavori appena dati: la scheda li finisce e si ferma. Sveglia, ha i programmi e le
/// memorie di prima; se il suo driver non lo sa fare è persa, e non tocca più niente.
pub fn sonno<F: Fake>() {
    let mut p = Program::<64>::new();
    let (g0, n, three, four) = (p.gid(), p.param(0), p.konst(3), p.konst(4));
    let at = p.mul(g0, four);
    let v = p.load(0, at);
    let v = p.mad(v, three, n);
    p.store(0, at, v);
    for (f, mut g, lines) in each::<F>() {
        let v: Vec<u32> = (0..WIDE as u32 * HIGH as u32).collect();
        let (m, pipe) = (load(&mut g, lines, Heap::Shared, &v), g.pipeline(p.code().unwrap()).unwrap());
        let (src, rect) = (all(m, v.len()), Rect { x: 0, y: 0, w: WIDE, h: HIGH });
        for night in 1..=3 {
            let from = lines.next(0).value - 1;
            for n in 1..=3 {
                let job = Cmd::Dispatch { pipe, params: &[n as u32], bufs: &[src], first: 0, threads: v.len() as u32 };
                g.submit(0, &[job], &[], Point { line: 0, value: from + n }).unwrap();
            }
            g.sleep();
            assert!(lines.reached(Point { line: 0, value: from + 3 }) && f.silent(), "{}", f.name());
            if !f.s3() {
                assert_eq!((g.wake(), g.poll(), g.submit(0, &[], &[], lines.next(0))), (Err(Error::Lost), Err(Error::Lost), Err(Error::Lost)));
                break;
            }
            g.wake().unwrap();
            run(&mut g, lines, &[Cmd::Present { screen: 0, src, pitch: 4 * WIDE as u32, rect }]);
            // Ogni notte ((v * 3 + 1) * 3 + 2) * 3 + 3.
            let want: Vec<u32> = v.iter().map(|v| (0..night).fold(*v, |v, _| v.wrapping_mul(27).wrapping_add(18))).collect();
            assert!(words(&mut g, lines, m, v.len()) == want, "{}: {night}", f.name());
            let px = f.pixels();
            assert!((0..HIGH as usize).all(|y| px[64 + y * PITCH as usize / 4..][..WIDE as usize] == want[y * WIDE as usize..][..WIDE as usize]), "{}", f.name());
        }
    }
}

/// Una scena 3D intera (`h3d`): gli stessi pixel dell'interprete, a parte gli arrotondamenti delle divisioni.
pub fn scena<F: Fake>() {
    let (lati, l) = ([72, 60], lines());
    let (mut ram, mut ops) = (vec![0u32; 1 << 22], vec![haiku_gpu::Op::Loop; 1 << 16]);
    let vero = scene::quadro(&mut haiku_gpu::soft::Soft::<64, 64>::new("prova", &mut ram, &mut ops, l, || 0), l, lati);
    assert!(vero.iter().filter(|p| **p != vero[0]).count() > 2000);
    for (f, mut g, lines) in each::<F>() {
        let vicini = |a: u32, b: u32| a.to_le_bytes().iter().zip(b.to_le_bytes()).all(|(a, b)| a.abs_diff(b) < 2);
        let diversi = scene::quadro(&mut g, lines, lati).iter().zip(&vero).filter(|(a, b)| !vicini(**a, **b)).count();
        assert!(diversi < 10, "{}: {diversi} pixel diversi", f.name());
    }
}
