//! Fotogrammi a caso: dipingere dall'elenco solo ciò che cambia, su più processori, dà gli stessi pixel di chi disegna
//! tutto da capo, una cosa dopo l'altra.
use hdraw::geom::Rect;
use hdraw::raster::{Mask, Seg};
use haiku_gpu::hal::{Error, Gpu, Lines, Part, Point};
use haiku_gpu::soft::{Run, Soft};
use haiku_gpu::{Code, Op};
use hdraw::{Bitmap, Come, Cosa, Costo, Dove, Film, Lista, Pittore, Scheda, Schede};
use hvideo::Team;
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
#[path = "../../hgpu/tests/exec/mod.rs"]
mod exec;

/// I programmi della scheda finta: compilati dove si può, se no interpretati.
fn compila(_c: Code<'_>) -> Option<Box<Run>> {
    #[cfg(all(target_arch = "x86_64", target_os = "linux"))]
    {
        let e = exec::Exec::new(_c, exec::levels().last()?);
        Some(Box::new(move |p, b, da, n| e.range(p, b, da, n)))
    }
    #[cfg(not(all(target_arch = "x86_64", target_os = "linux")))]
    None
}

struct Quattro;

impl Team for Quattro {
    fn cores(&self) -> usize {
        4
    }
    fn each(&self, n: usize, f: &(dyn Fn(usize) + Sync)) {
        let i = AtomicUsize::new(0);
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| while let Some(k) = Some(i.fetch_add(1, Ordering::Relaxed)).filter(|k| *k < n) { f(k) });
            }
        });
    }
}

struct Caso(u64);

impl Caso {
    fn n(&mut self, m: i32) -> i32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 20) % m as u64) as i32
    }
    /// Spesso uno dei soliti: due cose uguali una sull'altra devono contare due volte.
    fn colore(&mut self) -> u32 {
        let a = [255, 255, 255, 180, 60, 0][self.n(6) as usize];
        a << 24 | if self.n(2) == 0 { [0xFF_FFFF, 0x30_60C0][self.n(2) as usize] } else { self.n(1 << 24) as u32 }
    }
    /// Spesso a filo delle tessere, o quasi: lì una tessera è coperta per intero.
    fn rett(&mut self, w: i32, h: i32) -> Rect {
        let (l, a) = if self.n(3) == 0 { (w, h) } else { (90, 40) };
        let r = Rect::new(self.n(w + 40) - 30, self.n(h + 40) - 30, self.n(l) + 1, self.n(a) + 1);
        match self.n(3) {
            0 => r,
            k => Rect::new(r.x & !63, r.y & !63, (r.w + 64) & !63, (r.h + 64) & !63).inset((k - 1) * -self.n(6)),
        }
    }
    fn immagine(&mut self, w: i32, h: i32) -> Bitmap {
        let opaca = self.n(2) == 0;
        let px: Vec<u32> = (0..w * h).map(|_| self.n(1 << 24) as u32 | if opaca { 255 << 24 } else { (self.n(3) as u32 * 127) << 24 }).collect();
        Bitmap { w, h, px: px.into() }
    }
    /// Un fotogramma largo `w` e alto `h`.
    fn film(&mut self, w: i32, h: i32) -> Film {
        let passo = (w + 7 & !7) + 8 * self.n(3);
        let px: Vec<u32> = (0..Film::parole(passo, h)).map(|_| self.colore() ^ self.colore() << 9).collect();
        Film::nuovo((w, h), passo, self.n(2) == 0, self.n(2) == 0, px.into()).unwrap()
    }
    fn maschera(&mut self) -> Arc<Mask> {
        let (w, h) = (self.n(30) + 1, self.n(24) + 1);
        Arc::new(Mask::new(self.n(5) - 2, self.n(5) - 2, w, h, (0..w * h).map(|_| [0, 255, self.n(256)][self.n(3) as usize] as u8).collect()))
    }
}

#[derive(Clone)]
enum Voce {
    Una(Rect, u32, Cosa),
    Scritta(Rect, u32, Vec<(Arc<Mask>, i32)>, i32, i32, u32),
    Curva(Rect, u32, Vec<Seg>, [f32; 4], u32),
    Luce(Rect),
}

/// Un foglio: angoli messi via, contenuto, angoli rimessi.
#[derive(Clone)]
struct Foglio {
    r: Rect,
    rad: i32,
    voci: Vec<Voce>,
}

fn voce(c: &mut Caso, w: i32, h: i32, dentro: Rect) -> Voce {
    let r = c.rett(w, h).offset(dentro.x, dentro.y);
    let clip = if c.n(4) == 0 { dentro.intersect(&c.rett(w, h).offset(dentro.x, dentro.y)) } else { dentro };
    let op = [255, 255, 255, 120, 0][c.n(5) as usize];
    let rad = c.n(20).min(r.w / 2).min(r.h / 2) * c.n(2);
    let una = |cosa| Voce::Una(clip, op, cosa);
    match c.n(16) {
        0 | 1 => { let k = c.colore(); una(Cosa::Piena { r, rad, c: [k, k] }) }
        2 => una(Cosa::Piena { r, rad, c: [c.colore(), c.colore()] }),
        3 => una(Cosa::Filo { r, rad, w: c.n(4) + 1, c: c.colore() }),
        4 | 13 => { let b = c.n(20) + 1; una(Cosa::Ombra { r, rad, b, buco: r.offset(0, -c.n(4)).inset(rad + 1), c: c.colore() }) }
        5 => {
            let (a, d, rag) = ((r.x * 16 + c.n(16), r.y * 16 + c.n(16)), (c.n(1600) - 800, c.n(900) - 450), c.n(60) + 8);
            una(Cosa::Segmento { a, d, rag, c: c.colore() })
        }
        6 => { let (m, x, y) = (c.maschera(), r.x, r.y); una(Cosa::Maschera { m, x, y, c: c.colore() }) }
        7 | 8 => {
            let mut x = r.x;
            let v: Vec<_> = (0..c.n(30)).map(|_| { x += c.n(14); (c.maschera(), x) }).collect();
            Voce::Scritta(clip, op, v, r.y, [0, 0, 200][c.n(3) as usize], c.colore())
        }
        9 => {
            let (come, (bw, bh)) = match c.n(7) {
                0 => (Come::Da(0, 0), (w - c.n(9), h)),
                1 => (Come::Da(r.x - c.n(40) + 8, r.y - c.n(40) + 8), (c.n(200) + 1, c.n(200) + 1)),
                2 | 3 => (Come::Stira, (r.w, r.h)),
                4 => (Come::Stira, (c.n(2) + 1, c.n(3) + 1)),
                _ => (Come::Stira, (c.n(40) + 1, c.n(40) + 1)),
            };
            una(Cosa::Immagine { b: c.immagine(bw, bh), r, rad, come, opaca: false })
        }
        10 | 14 => una(Cosa::Vetro { r, rad, tinta: c.colore(), f: c.n(12) + 3, passate: c.n(4) as u32, n: 0 }),
        11 => {
            let p = |c: &mut Caso| (c.n(100) as f32, c.n(100) as f32);
            let mut v = vec![{ let a = p(c); Seg::M(a.0, a.1) }];
            for _ in 0..c.n(5) + 2 {
                let (a, b, d) = (p(c), p(c), p(c));
                v.push([Seg::L(a.0, a.1), Seg::Q(a.0, a.1, b.0, b.1), Seg::C(a.0, a.1, b.0, b.1, d.0, d.1)][c.n(3) as usize]);
            }
            v.push(Seg::Z);
            Voce::Curva(clip, op, v, [r.w as f32 / 100.0, r.h as f32 / 100.0, r.x as f32, r.y as f32], c.colore())
        }
        12 => {
            let (w, h) = match c.n(4) {
                0 => (r.w.max(1), r.h.max(1)),
                1 => (c.n(400) + 1, c.n(300) + 1),
                _ => (c.n(60) + 1, c.n(60) + 1),
            };
            una(Cosa::Film { f: c.film(w, h), r, rad })
        }
        _ => Voce::Luce(r.intersect(&clip)),
    }
}

/// La stessa voce, più in là.
fn sposta(v: &mut Voce, x: i32, y: i32) {
    let va = |r: &mut Rect| *r = r.offset(x, y);
    match v {
        Voce::Una(a, _, cosa) => {
            va(a);
            match cosa {
                Cosa::Piena { r, .. } | Cosa::Filo { r, .. } | Cosa::Immagine { r, .. } | Cosa::Film { r, .. } | Cosa::Vetro { r, .. } | Cosa::Prendi { r, .. } | Cosa::Rendi { r, .. } => va(r),
                Cosa::Ombra { r, buco, .. } => (va(r), va(buco)).0,
                Cosa::Segmento { a, .. } => *a = (a.0 + 16 * x, a.1 + 16 * y),
                Cosa::Maschera { x: a, y: b, .. } => (*a, *b) = (*a + x, *b + y),
                Cosa::Scritta { .. } => {}
            }
        }
        Voce::Scritta(a, _, v, riga, ..) => {
            va(a);
            *riga += y;
            v.iter_mut().for_each(|l| l.1 += x);
        }
        Voce::Curva(a, _, _, t, _) => {
            va(a);
            (t[2], t[3]) = (t[2] + x as f32, t[3] + y as f32);
        }
        Voce::Luce(a) => va(a),
    }
}

/// La stessa voce coi colori di un altro tema.
fn tinge(v: &mut Voce, m: u32) {
    match v {
        Voce::Una(_, _, cosa) => match cosa {
            Cosa::Piena { c, .. } => c.iter_mut().for_each(|c| *c ^= m),
            Cosa::Filo { c, .. } | Cosa::Ombra { c, .. } | Cosa::Segmento { c, .. } | Cosa::Maschera { c, .. } | Cosa::Vetro { tinta: c, .. } => *c ^= m,
            _ => {}
        },
        Voce::Scritta(.., c) | Voce::Curva(.., c) => *c ^= m,
        Voce::Luce(_) => {}
    }
}

/// Una cosa sola diversa, tutto il resto uguale.
fn ritocca(c: &mut Caso, v: &mut Voce) {
    let (k, col, op) = (c.n(5) - 2, c.colore(), [255, 254, 90][c.n(3) as usize]);
    let quale = c.n(5);
    if quale == 4 {
        return sposta(v, k, c.n(5) - 2);
    }
    let ritaglia = |c: &mut Caso, a: &mut Rect| {
        let (x, y) = (c.n(2) * c.n(9), c.n(2) * c.n(9));
        *a = Rect::new(a.x + x, a.y + y, (a.w - c.n(20)).max(0), (a.h - c.n(20)).max(0));
    };
    match v {
        Voce::Una(a, ..) | Voce::Scritta(a, ..) | Voce::Curva(a, ..) | Voce::Luce(a) if quale == 0 => ritaglia(c, a),
        Voce::Una(_, o, _) | Voce::Scritta(_, o, ..) | Voce::Curva(_, o, ..) if quale == 1 => *o = op,
        Voce::Una(_, _, cosa) => match cosa {
            Cosa::Piena { r, rad, c: v } => match quale {
                2 => v[0] = col,
                _ => (*r, *rad) = (r.inset(-1), *rad + 1),
            },
            Cosa::Filo { w, c: v, .. } => if quale == 2 { *v = col } else { *w += 1 },
            Cosa::Ombra { buco, c: v, .. } => if quale == 2 { *v = col } else { *buco = buco.offset(0, k) },
            Cosa::Segmento { a, c: v, .. } => if quale == 2 { *v = col } else { a.0 += k },
            Cosa::Maschera { m, c: v, .. } => if quale == 2 { *v = col } else { *m = c.maschera() },
            Cosa::Immagine { come: Come::Da(x, _), .. } if quale == 2 => *x += k,
            Cosa::Immagine { b, .. } => { let i = c.n(b.w * b.h) as usize; b.px[i] ^= 0xFF_FFFF }
            Cosa::Film { f, r, .. } => if quale == 2 { *r = r.inset(-1) } else { let i = c.n(f.px.len() as i32) as usize; f.px[i] ^= 0x4040_4040 },
            Cosa::Vetro { tinta, passate, .. } => if quale == 2 { *tinta = col } else { *passate ^= 1 },
            _ => {}
        },
        Voce::Scritta(_, _, v, _, obliquo, col2) => match quale {
            2 => *col2 = col,
            _ => match v.last_mut().filter(|_| c.n(3) > 0) {
                Some(l) if c.n(2) == 0 => l.1 += k,
                Some(l) => l.0 = c.maschera(),
                None => *obliquo ^= 100,
            },
        },
        Voce::Curva(_, _, s, t, v) => match quale {
            2 => *v = col,
            _ if c.n(2) == 0 => t[2] += k as f32 * 0.25,
            _ => drop(s.pop()),
        },
        Voce::Luce(_) => {}
    }
}

/// Disegna tutto: ritorna le luci chieste.
fn disegna(p: &mut Dove, tutto: Rect, (sfondo, come): (&Bitmap, Come), fogli: &[Foglio]) -> Vec<Option<u32>> {
    p.metti(tutto, 255, Cosa::Immagine { b: sfondo.clone(), r: tutto, rad: 0, come, opaca: false });
    let mut luci = Vec::new();
    for f in fogli {
        if f.rad > 0 {
            p.prendi(tutto, f.r, f.rad);
        }
        for v in &f.voci {
            match v.clone() {
                Voce::Una(clip, op, cosa) => p.metti(clip.intersect(&tutto), op, cosa),
                Voce::Scritta(clip, op, v, y, obliquo, c) => p.scritta(clip.intersect(&tutto), op, v.into_iter(), y, y + 12, obliquo, c),
                Voce::Curva(clip, op, s, t, c) => p.tracciato(clip.intersect(&tutto), op, &s, t, c),
                Voce::Luce(r) => luci.push(p.luce(r.intersect(&tutto))),
            }
        }
        if f.rad > 0 {
            p.rendi(tutto);
        }
    }
    luci
}

/// Con una scheda video (e le sue linee), la stessa storia anche lì: un altro elenco e un altro schermo, che lei e il processore
/// dipingono dandosi il cambio. Ritorna quanta parte dello schermo si è dipinta in media, su cento.
pub fn prova(seme: u64, vetri: bool, mut scheda: Option<(&mut dyn Gpu, &Lines)>) -> usize {
    let mut c = Caso(seme.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let (w, h) = (100 + c.n(500), 60 + c.n(400));
    let (tutto, passo) = (Rect::new(0, 0, w, h), (w + c.n(9)) as usize);
    let mut sfondo = c.immagine(w, h);
    sfondo.px.iter_mut().for_each(|p| *p |= 255 << 24);
    let mut fogli: Vec<Foglio> = Vec::new();
    let (mut l, mut a, mut dipinte) = (Lista::default(), vec![0u32; passo * h as usize], 0);
    let aspetta = |linee: &Lines, p: Point| if linee.reached(p) { Ok(()) } else { Err(Error::Lost) };
    let mut card = scheda.as_mut().map(|(gpu, linee)| {
        let mut ram = vec![0u32; (w * h) as usize];
        // SAFETY: `ram` vive più della memoria che la mostra.
        let uscita = unsafe { gpu.import(&[Part { addr: ram.as_mut_ptr() as usize, len: 4 * ram.len() }]) }.unwrap();
        (Scheda::nuova(*gpu, Point { line: 0, value: linee.next(0).value - 1 }).unwrap(), Lista::default(), uscita, ram)
    });
    for giro in 0..80 {
        for _ in 0..=c.n(3) {
            // Di solito cambia il foglio davanti.
            let k = if c.n(2) == 0 { fogli.len().saturating_sub(1) } else { c.n(fogli.len().max(1) as i32) as usize };
            match c.n(13) {
                0 | 1 if fogli.len() < 5 => {
                    let r = c.rett(w, h);
                    let rad = c.n(20).min(r.w / 2).min(r.h / 2) * c.n(2);
                    let mut voci: Vec<Voce> = (0..c.n(14) + 1).map(|_| voce(&mut c, w, h, r)).collect();
                    if c.n(4) > 0 {
                        // Il fondo, come ogni foglio vero.
                        let k = c.colore() | 255 << 24;
                        voci.insert(0, Voce::Una(r, 255, Cosa::Piena { r, rad: c.n(2) * rad, c: [k, k] }));
                    }
                    fogli.push(Foglio { r, rad, voci });
                }
                2 if !fogli.is_empty() => drop(fogli.remove(k)),
                3 if fogli.len() > 1 => fogli.swap(0, k),
                4 if c.n(6) == 0 => {
                    sfondo = c.immagine(w, h);
                    sfondo.px.iter_mut().for_each(|p| *p |= 255 << 24);
                }
                5 => sfondo.px[c.n(w * h) as usize] ^= 0xFF_FFFF,
                // Trascinato.
                6 | 7 if !fogli.is_empty() => {
                    let (x, y, f) = (c.n(25) - 12, c.n(25) - 12, &mut fogli[k]);
                    f.r = f.r.offset(x, y);
                    f.voci.iter_mut().for_each(|v| sposta(v, x, y));
                }
                8 => fogli.iter_mut().flat_map(|f| &mut f.voci).for_each(|v| tinge(v, 0x20_4060)),
                _ if !fogli.is_empty() => {
                    let f = &mut fogli[k];
                    let i = c.n(f.voci.len() as i32) as usize;
                    if c.n(3) == 0 {
                        f.voci[i] = voce(&mut c, w, h, f.r);
                    } else {
                        ritocca(&mut c, &mut f.voci[i]);
                    }
                }
                _ => {}
            }
        }
        if !vetri {
            fogli.iter_mut().for_each(|f| f.voci.retain(|v| !matches!(v, Voce::Una(_, _, Cosa::Vetro { .. }))));
            fogli.retain(|f| !f.voci.is_empty());
        }
        let mut b = vec![0u32; passo * h as usize];
        let fondo = (&sfondo, if seme % 3 == 0 { Come::Stira } else { Come::Da(0, 0) });
        let vere = disegna(&mut Dove::pixel(&mut b, w, h, passo), tutto, fondo, &fogli);
        l.comincia(w, h);
        let luci = disegna(&mut Dove::Elenco(&mut l), tutto, fondo, &fogli);
        let prima = a.clone();
        let zone = if giro % 2 == 0 { l.dipingi(&mut a, passo, &Quattro) } else { l.dipingi(&mut a, passo, &hvideo::Solo) };
        for (k, (x, y)) in a.iter().zip(&b).enumerate().filter(|(k, _)| (k % passo) < w as usize) {
            assert_eq!(x, y, "seme {seme} giro {giro}: ({}, {}) di {w}×{h}", k % passo, k / passo);
            let q = (k % passo, k / passo);
            assert!(prima[k] == *x || zone.iter().any(|z| z.contains(q.0 as i32, q.1 as i32)), "seme {seme} giro {giro}: cambiato fuori dalle zone");
        }
        if let (Some((s, l, uscita, ram)), Some((gpu, linee))) = (&mut card, &mut scheda) {
            let aspetta = |_: &mut dyn Gpu, p: Point| aspetta(linee, p);
            s.consegna(*gpu, &aspetta, l).unwrap();
            if c.n(15) == 0 {
                // Sullo schermo ha disegnato qualcun altro.
                ram.fill(c.colore());
                l.dimentica();
            }
            l.comincia(w, h);
            assert_eq!(luci, disegna(&mut Dove::Elenco(l), tutto, fondo, &fogli), "seme {seme} giro {giro}: luci della scheda");
            let (tocca_a_lei, quante) = (c.n(3) > 0, l.quante(s));
            assert!(quante[0] <= quante[1], "alla scheda non manca mai meno che al processore");
            let sue = if tocca_a_lei { l.dipingi_su(s, *gpu, &aspetta, Some(*uscita)).unwrap() } else { l.dipingi(ram, w as usize, &hvideo::Solo) };
            gpu.poll().unwrap();
            for (k, &p) in ram.iter().enumerate() {
                let (x, y) = (k % w as usize, k / w as usize);
                assert_eq!(p, a[y * passo + x], "seme {seme} giro {giro}: ({x}, {y}) di {w}×{h}, scheda {tocca_a_lei}");
                assert!(prima[y * passo + x] == p || sue.iter().any(|z| z.contains(x as i32, y as i32)), "seme {seme} giro {giro}: fuori dalle zone, scheda {tocca_a_lei}");
            }
        }
        // Un vetro che non si è ancora dipinto conta per la sua tinta e basta.
        assert!(vetri || luci == vere, "seme {seme} giro {giro}: luci {luci:?}, vere {vere:?}");
        dipinte += zone.iter().map(|z| (z.w * z.h) as usize).sum::<usize>() * 100 / (w * h) as usize;
    }
    if let (Some((s, _, uscita, _ram)), Some((gpu, _))) = (card, scheda) {
        s.libera(gpu);
        gpu.free(uscita).unwrap();
    }
    dipinte / 80
}

/// Semi a caso, su quattro processori. `SEMI` dice quanti, `DA` il primo.
fn semi(quanti: u64, prova: impl Fn(u64) -> usize + Sync) {
    let numero = |nome: &str| std::env::var(nome).ok().and_then(|v| v.parse::<u64>().ok());
    let (n, da, somma) = (numero("SEMI").unwrap_or(quanti), numero("DA").unwrap_or(1), AtomicUsize::new(0));
    Quattro.each(n as usize, &|k| _ = somma.fetch_add(prova(da + k as u64), Ordering::Relaxed));
    println!("dipinto in media il {}% dello schermo", somma.into_inner() / n as usize);
}

#[test]
fn gli_stessi_pixel_di_chi_ridisegna_tutto() {
    semi(150, |seme| prova(seme, seme % 2 == 0, None));
}

#[test]
fn gli_stessi_pixel_su_una_scheda_video() {
    semi(40, |seme| {
        let (linee, mut ram, mut ops) = (Lines::new(), vec![0u32; 1 << 24], vec![Op::Barrier; 4096]);
        let mut gpu = Soft::<16, 8>::new("finta", &mut ram, &mut ops, &linee, || 0).with(1, compila);
        prova(seme, seme % 2 == 0, Some((&mut gpu, &linee)))
    });
}

/// Lo stesso elenco dipinto dal processore, e a turno dal processore e dalla scheda. `disegna` ci mette i disegni di un fotogramma.
fn due_pittori(giri: i32, disegna: impl Fn(&mut Lista, i32)) {
    let (linee, mut mem, mut ops) = (Lines::new(), vec![0u32; 1 << 24], vec![Op::Barrier; 4096]);
    let mut gpu = Soft::<16, 8>::new("finta", &mut mem, &mut ops, &linee, || 0).with(1, compila);
    let mut s = Scheda::nuova(&mut gpu, Point { line: 0, value: 0 }).unwrap();
    let n = 320 * 192;
    let (mut a, mut b, mut mie, mut sue) = (vec![0u32; n], vec![0u32; n], Lista::default(), Lista::default());
    // SAFETY: `b` vive più della memoria che la mostra.
    let uscita = unsafe { gpu.import(&[Part { addr: b.as_mut_ptr() as usize, len: 4 * n }]) }.unwrap();
    for giro in 0..giri {
        for l in [&mut mie, &mut sue] {
            l.comincia(320, 192);
            disegna(l, giro);
        }
        mie.dipingi(&mut a, 320, &hvideo::Solo);
        if giro % 2 == 0 {
            sue.dipingi(&mut b, 320, &hvideo::Solo);
        } else {
            let aspetta = |_: &mut dyn Gpu, p| if linee.reached(p) { Ok(()) } else { Err(Error::Lost) };
            sue.dipingi_su(&mut s, &mut gpu, &aspetta, Some(uscita)).unwrap();
            s.consegna(&mut gpu, &aspetta, &mut sue).unwrap();
        }
        assert!(a == b, "giro {giro}");
    }
}

/// Un vetro già sfocato dal processore va sulla scheda mentre lei ne sfoca un altro: non si pestano.
#[test]
fn due_vetri_e_due_pittori() {
    let tutto = Rect::new(0, 0, 320, 192);
    due_pittori(6, |l, giro| {
        // Cambia solo ciò che sta sotto il primo vetro. Sono sulle stesse righe, e la scheda copia righe intere.
        let r = Rect::new(20 + 8 * giro, 10, 40, 30);
        l.metti(tutto, 255, Cosa::Piena { r: tutto, rad: 0, c: [0xFF10_2030, 0xFFE0_A040] });
        l.metti(tutto, 255, Cosa::Piena { r, rad: 0, c: [0xFFFF_0000; 2] });
        for x in [10, 214] {
            l.metti(tutto, 255, Cosa::Vetro { r: Rect::new(x, 8, 90, 40), rad: 12, tinta: 0x60FF_FFFF, f: 6, passate: 2, n: 0 });
        }
    });
}

/// Più voci in una tessera di quante ne stanno in un lancio.
#[test]
fn una_tessera_affollata() {
    let tutto = Rect::new(0, 0, 320, 192);
    due_pittori(2, |l, giro| {
        let mut c = Caso(7 + giro as u64);
        for _ in 0..5000 {
            let (r, k) = (Rect::new(60 + c.n(70), 50 + c.n(40), 3 + c.n(9), 3 + c.n(9)), c.colore());
            l.metti(tutto, 255, Cosa::Piena { r, rad: c.n(3), c: [k; 2] });
        }
    });
}

/// Dopo un vetro la prima voce di una tessera può essere una forma tonda a filo: negli angoli si vede ciò che c'era.
#[test]
fn una_forma_tonda_non_copre_gli_angoli() {
    let tutto = Rect::new(0, 0, 256, 192);
    due_pittori(2, |l, giro| {
        l.metti(tutto, 255, Cosa::Piena { r: tutto, rad: 0, c: [0xFF10_2030, 0xFFE0_A040] });
        l.metti(tutto, 255, Cosa::Vetro { r: Rect::new(6, 6 + giro, 40, 40), rad: 8, tinta: 0x60FF_FFFF, f: 6, passate: 2, n: 0 });
        l.metti(tutto, 255, Cosa::Piena { r: Rect::new(128, 64, 128, 128), rad: 14, c: [0xFF30_60C0 + giro as u32; 2] });
    });
}

/// Una scheda che sbaglia non dipinge, per veloce che sia.
#[test]
fn la_gara_guarda_anche_i_pixel() {
    let gara = |compila: fn(Code<'_>) -> Option<Box<Run>>| {
        let (linee, mut ram, mut ops, ora) = (Lines::new(), vec![0u32; 1 << 24], vec![Op::Barrier; 4096], AtomicUsize::new(0));
        let mut gpu = Soft::<16, 8>::new("finta", &mut ram, &mut ops, &linee, || 0).with(1, compila);
        let mut s = Scheda::nuova(&mut gpu, Point { line: 0, value: 0 }).unwrap();
        let r = s.gara(&mut gpu, &|_, p| if linee.reached(p) { Ok(()) } else { Err(Error::Lost) }, &Quattro, &|| ora.fetch_add(500, Ordering::Relaxed) as u64);
        s.libera(&mut gpu);
        r.unwrap()
    };
    // L'orologio finto fa durare tutto uguale.
    assert_eq!(gara(compila), Some([Costo { fisso: 500, tessera: 0 }; 2]));
    assert_eq!(gara(|_| Some(Box::new(|_, _, _, _| Ok(())))), None);
}

/// Le schede di un sistema finto: una sola, lenta o svelta quanto si vuole, che si può guastare.
struct Finte {
    gpu: RefCell<Soft<'static, 16, 8>>,
    linee: &'static Lines,
    /// L'orologio, quante volte l'hanno guardato, e quanto ci mette la scheda; il processore 1000.
    ora: Cell<[u64; 3]>,
    /// Quante attese vanno ancora a buon fine.
    salute: Cell<u32>,
    righe: RefCell<Vec<String>>,
}

impl Schede for Finte {
    fn quali(&self) -> Vec<(usize, &'static str)> {
        vec![(3, "finta")]
    }
    fn con(&self, k: usize, f: &mut dyn FnMut(&mut dyn Gpu)) {
        assert_eq!(k, 3);
        f(&mut *self.gpu.borrow_mut())
    }
    fn da(&self) -> Point {
        Point { line: 0, value: self.linee.next(0).value - 1 }
    }
    fn aspetta(&self, _: &mut dyn Gpu, p: Point) -> Result<(), Error> {
        let bene = self.salute.replace(self.salute.get().saturating_sub(1)) > 0;
        (bene && self.linee.reached(p)).then_some(()).ok_or(Error::Lost)
    }
    fn ora(&self) -> u64 {
        // Nella gara si guarda prima del processore, prima della scheda, e dopo.
        let [t, n, lei] = self.ora.get();
        let t = t + [1, 1000, lei][n as usize % 3];
        self.ora.set([t, n + 1, lei]);
        t
    }
    fn scrivi(&self, riga: &str) {
        self.righe.borrow_mut().push(riga.into());
    }
}

/// Dipinge la scheda se è più svelta, solo sulla sua tela; se si guasta, il processore rimette a posto lo schermo.
#[test]
fn il_pittore_e_chi_lo_sostituisce() {
    let linee: &'static Lines = Box::leak(Box::default());
    let gpu = Soft::new("finta", vec![0u32; 1 << 24].leak(), vec![Op::Barrier; 4096].leak(), linee, || 0).with(1, compila);
    let s: &'static Finte = Box::leak(Box::new(Finte { gpu: gpu.into(), linee, ora: [0, 0, 2000].into(), salute: u32::MAX.into(), righe: Default::default() }));
    let detto = |fine: &str| s.righe.borrow_mut().pop().is_some_and(|r| r.ends_with(fine));
    let n = 320 * 192;
    let (vera, altra) = (vec![0u32; n].leak(), vec![0u32; n].leak());
    let tela = Part { addr: vera.as_ptr() as usize, len: 4 * n };
    // Chi perde la gara rende tutto: la scheda finta ha solo otto posti per i programmi.
    for _ in 0..5 {
        // SAFETY: `vera` c'è per sempre.
        assert!(unsafe { Pittore::scegli(s, tela) }.is_none() && detto("dipinge sempre il processore"));
    }
    s.ora.set([0, 0, 10]);
    // Si guasta prima di dipingere l'ottavo fotogramma, o appena dopo.
    for (attese, suoi) in [(0, 7), (1, 8)] {
        s.salute.set(u32::MAX);
        // SAFETY: come sopra.
        let mut p = unsafe { Pittore::scegli(s, tela) }.unwrap();
        assert!(detto("dipinge da 1 tessere in su"));
        vera.fill(0);
        let (mut giusti, mut mia, mut sua) = (vec![0u32; n], Lista::default(), Lista::default());
        for giro in 0..12 {
            for l in [&mut mia, &mut sua] {
                let tutto = Rect::new(0, 0, 320, 192);
                l.comincia(320, 192);
                l.metti(tutto, 255, Cosa::Piena { r: tutto, rad: 0, c: [0xFF10_2030, 0xFFE0_A040] });
                l.metti(tutto, 200, Cosa::Piena { r: Rect::new(9 * giro, 20, 90, 70), rad: 9, c: [0xFF00_80FF + giro as u32; 2] });
            }
            mia.dipingi(&mut giusti, 320, &hvideo::Solo);
            if giro == 7 {
                s.salute.set(attese);
            }
            assert!(p.dipingi(&mut sua, altra, 320).is_none() && p.dipingi(&mut sua, vera, 319).is_none(), "non è la sua tela");
            if p.dipingi(&mut sua, vera, 320).is_none() {
                assert!(giro >= suoi);
                sua.dipingi(vera, 320, &hvideo::Solo);
            }
            assert_eq!((p.fatti() as i32, s.righe.borrow().len()), ((giro + 1).min(suoi), (giro >= 7) as usize), "giro {giro}");
            assert!(*vera == giusti, "giro {giro}");
        }
        assert!(detto("errore Lost, da ora dipinge il processore"));
    }
}
