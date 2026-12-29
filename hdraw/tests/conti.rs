//! Quante operazioni costa a una scheda video ogni pixel della scrivania. I 64 fili di un blocco vanno insieme: un'operazione
//! si paga se serve anche a uno solo, come sulle schede vere. È il numero che decide se una scheda piccola conviene.
use haiku_gpu::hal::{Gpu, Lines, Point};
use haiku_gpu::soft::{Run, Soft};
use haiku_gpu::{opt, Code, Error, Mem, Op, Sys};
use hdraw::geom::Rect;
use hdraw::raster::Mask;
use hdraw::{Bitmap, Come, Cosa, Dove, Film, Lista, Scheda};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::Arc;

const FILI: usize = 64;
/// Operazioni e letture pagate da un blocco, sommate su tutti i blocchi di chi dipinge.
static CONTI: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
/// Quante volte si è pagata ogni operazione, per chi vuole vedere dove vanno (`TRACCIA`).
static DOVE: [AtomicU64; 4096] = [const { AtomicU64::new(0) }; 4096];

/// I fili accesi, un bit l'uno.
type Accesi = u64;

struct Blocco<'a> {
    ops: &'a [Op],
    p: &'a [u32],
    bufs: &'a [&'a [AtomicU32]],
    suo: Vec<AtomicU32>,
    r: Vec<[u32; FILI]>,
    primo: u32,
    pagate: [u64; 2],
    conta: bool,
}

impl Blocco<'_> {
    fn parola(&self, m: Mem, a: u32) -> &AtomicU32 {
        let parole = match m {
            Mem::Buf(b) => self.bufs[b as usize],
            Mem::Group => &self.suo,
        };
        &parole[a as usize / 4]
    }

    /// Da `pc` alla fine del ramo o del ciclo che lo contiene, coi fili `m`. Ritorna dove si ferma, e chi è uscito dal ciclo e chi
    /// salta al giro dopo.
    fn corri(&mut self, mut pc: usize, mut m: Accesi) -> (usize, Accesi, Accesi) {
        let (mut via, mut dopo) = (0, 0);
        while let Some(&op) = self.ops.get(pc) {
            if m != 0 && !matches!(op, Op::Const(..) | Op::Param(..) | Op::Sys(..) | Op::EndIf | Op::EndLoop | Op::Loop | Op::Barrier) {
                self.pagate[0] += 1;
                self.pagate[1] += matches!(op, Op::Load(_, Mem::Buf(_), _)) as u64;
                if self.conta {
                    DOVE[pc].fetch_add(1, Relaxed);
                }
            }
            pc += 1;
            let accesi = |r: &Self, c: haiku_gpu::R| (0..FILI).filter(|&i| m >> i & 1 != 0 && r.r[c.0 as usize][i] != 0).fold(0, |v, i| v | 1u64 << i);
            match op {
                Op::If(c) => {
                    let si = accesi(self, c);
                    let (a, v, d) = self.corri(pc, si);
                    (via, dopo) = (via | v, dopo | d);
                    pc = a;
                    if self.ops[pc - 1] == Op::Else {
                        let (b, v, d) = self.corri(pc, m & !si);
                        (via, dopo) = (via | v, dopo | d);
                        pc = b;
                    }
                    m &= !(via | dopo);
                }
                Op::Else | Op::EndIf | Op::EndLoop => return (pc, via, dopo),
                Op::Loop => {
                    let mut giro = m;
                    loop {
                        let (fine, v, _) = self.corri(pc, giro);
                        giro &= !v;
                        if giro == 0 {
                            pc = fine;
                            break;
                        }
                    }
                }
                Op::BreakIf(c) => { let v = accesi(self, c); via |= v; m &= !v; }
                Op::NextIf(c) => { let v = accesi(self, c); dopo |= v; m &= !v; }
                Op::Barrier => {}
                _ => for i in (0..FILI).filter(|&i| m >> i & 1 != 0) {
                    let g = |x: haiku_gpu::R| self.r[x.0 as usize][i];
                    let v = match op {
                        Op::Const(_, v) => v,
                        Op::Param(_, k) => self.p[k as usize],
                        Op::Sys(_, Sys::Gid) => self.primo + i as u32,
                        Op::Sys(_, Sys::Lid) => i as u32,
                        Op::Sys(_, Sys::Group) => self.primo / FILI as u32,
                        Op::Un(o, _, a) => o.eval(g(a)),
                        Op::Bin(o, _, a, b) => o.eval(g(a), g(b)),
                        Op::Tri(o, _, a, b, c) => o.eval(g(a), g(b), g(c)),
                        Op::Load(_, m, a) => self.parola(m, g(a)).load(Relaxed),
                        Op::Store(m, a, v) => { self.parola(m, g(a)).store(g(v), Relaxed); continue }
                        Op::Atom(o, _, m, a, v) => { let (w, v) = (self.parola(m, g(a)), g(v)); let old = w.load(Relaxed); w.store(o.eval(old, v), Relaxed); old }
                        _ => unreachable!("{op:?}"),
                    };
                    self.r[op.dst().unwrap().0 as usize][i] = v;
                },
            }
        }
        (pc, via, dopo)
    }
}

fn conta(c: Code<'_>) -> Option<Box<Run>> {
    let p = opt::tune(c, opt::Target { native: |_| true, imm: opt::consts, flat: false }).unwrap();
    // Chi dipinge scrive lo schermo leggendo altre memorie: chi sfoca un vetro no.
    let conta = c.ops().iter().any(|o| matches!(o, Op::Store(Mem::Buf(0), ..))) && c.ops().iter().any(|o| matches!(o.mem(), Some(Mem::Buf(1..))));
    if conta && std::env::var("TRACCIA").is_ok() {
        println!("{} operazioni, {} registri", p.code().ops().len(), p.temps);
    }
    Some(Box::new(move |params, bufs, da, fili| -> Result<(), Error> {
        for primo in (da..da + fili).step_by(FILI) {
            let c = p.code();
            let suo = (0..c.group()).map(|_| AtomicU32::new(0)).collect();
            let mut b = Blocco { ops: c.ops(), p: params, bufs, suo, r: vec![[0; FILI]; c.regs()], primo, pagate: [0; 2], conta };
            b.corri(0, !0);
            if conta {
                CONTI.iter().zip(b.pagate).for_each(|(c, n)| _ = c.fetch_add(n, Relaxed));
            }
        }
        if conta && std::env::var("TRACCIA").is_ok() {
            let mut dentro = 0;
            for (o, n) in p.code().ops().iter().zip(&DOVE) {
                dentro -= matches!(o, Op::EndIf | Op::EndLoop | Op::Else) as usize;
                if !matches!(o, Op::Const(..)) {
                    println!("{:9.2} {}{o:?}", n.swap(0, Relaxed) as f64 / (fili.div_ceil(FILI as u32) as f64), "  ".repeat(dentro));
                }
                dentro += matches!(o, Op::If(_) | Op::Loop | Op::Else) as usize;
            }
        }
        Ok(())
    }))
}

/// Che cosa c'è su un foglio di 512×512, dipinto tutto da capo.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Scena {
    Sfondo,
    Finestra,
    Testo,
    Immagini,
    Vetro,
    /// Un filmato a grandezza naturale, ingrandito e rimpicciolito.
    Film(i32),
}

const LATO: i32 = 512;

fn disegna(l: &mut Lista, s: Scena, foto: &Bitmap, lettere: &[Arc<Mask>]) {
    let (tutto, f) = (Rect::new(0, 0, LATO, LATO), Rect::new(40, 40, 432, 400));
    l.comincia(LATO, LATO);
    l.metti(tutto, 255, Cosa::Immagine { b: foto.clone(), r: tutto, rad: 0, come: Come::Da(0, 0), opaca: true });
    if s == Scena::Sfondo {
        return;
    }
    if let Scena::Film(w) = s {
        let px = foto.px.iter().copied().cycle().take(Film::parole(w, w)).collect::<Vec<_>>();
        return l.metti(tutto, 255, Cosa::Film { f: Film::nuovo((w, w), w, true, false, px.into()).unwrap(), r: tutto, rad: 0 });
    }
    l.metti(tutto, 255, Cosa::Ombra { r: f.offset(0, 8), rad: 14, b: 28, buco: f.inset(14), c: 0x5000_0000 });
    l.metti(f, 255, Cosa::Piena { r: f, rad: 14, c: [0xFFFF_FCF7; 2] });
    l.metti(f, 255, Cosa::Filo { r: f, rad: 14, w: 1, c: 0x3000_0000 });
    match s {
        Scena::Testo => for riga in 0..24 {
            let parole = (0..50).map(|i| (lettere[(7 * i + 3 * riga) as usize % lettere.len()].clone(), f.x + 16 + 8 * i));
            Dove::Elenco(l).scritta(f, 255, parole, f.y + 14 + 15 * riga, 0, 0, 0xFF1B_2A3E);
        },
        Scena::Immagini => for (x, y) in (0..12).map(|i| (f.x + 12 + 138 * (i % 3), f.y + 12 + 96 * (i / 3))) {
            l.metti(f, 255, Cosa::Immagine { b: foto.clone(), r: Rect::new(x, y, 130, 88), rad: 8, come: Come::Stira, opaca: true });
        },
        Scena::Vetro => l.metti(tutto, 255, Cosa::Vetro { r: f.inset(30), rad: 18, tinta: 0xA0FF_FFFF, f: 6, passate: 2, n: 0 }),
        _ => {}
    }
}

/// Operazioni e letture per pixel; i pixel devono essere quelli del processore.
fn costo(s: Scena) -> [u64; 2] {
    let n = (LATO * LATO) as usize;
    let foto = Bitmap { w: LATO, h: LATO, px: (0..n as u32).map(|i| (i ^ i >> 9).wrapping_mul(0x1_0307) | 0xFF << 24).collect::<Vec<_>>().into() };
    let lettere: Vec<_> = (1..40).map(|k: u32| Arc::new(Mask::new(0, 0, 7, 11, (0..77).map(|i| (i * k * 37 >> 2) as u8).collect()))).collect();
    let (linee, mut ram, mut ops) = (Lines::new(), vec![0u32; 1 << 24], vec![Op::Barrier; 1 << 15]);
    let mut gpu = Soft::<16, 8>::new("conta", &mut ram, &mut ops, &linee, || 0).with(1, conta);
    let mut card = Scheda::nuova(&mut gpu, Point { line: 0, value: 0 }).unwrap();
    let (mut a, mut b, mut mie, mut sue) = (vec![0u32; n], vec![0u32; n], Lista::default(), Lista::default());
    // SAFETY: `b` vive più della memoria che la mostra.
    let uscita = unsafe { gpu.import(&[haiku_gpu::hal::Part { addr: b.as_mut_ptr() as usize, len: 4 * n }]) }.unwrap();
    disegna(&mut mie, s, &foto, &lettere);
    disegna(&mut sue, s, &foto, &lettere);
    mie.dipingi(&mut a, LATO as usize, &hvideo::Solo);
    CONTI.iter().for_each(|c| c.store(0, Relaxed));
    sue.dipingi_su(&mut card, &mut gpu, &|_, _| Ok(()), Some(uscita)).unwrap();
    assert!(a == b, "{s:?}: pixel diversi");
    [0, 1].map(|i| CONTI[i].load(Relaxed) / (n / FILI) as u64)
}

/// Chi cambia i programmi qui vede quanto pesa: coi tetti di oggi, un po' larghi.
#[test]
fn quanto_costa_un_pixel() {
    for (s, tetto) in [(Scena::Sfondo, [36, 5]), (Scena::Finestra, [128, 13]), (Scena::Testo, [254, 23]), (Scena::Immagini, [333, 28]), (Scena::Vetro, [328, 26]), (Scena::Film(512), [208, 23]), (Scena::Film(384), [618, 50]), (Scena::Film(1024), [428, 36])] {
        let c = costo(s);
        println!("{s:?}: {} operazioni e {} letture per pixel", c[0], c[1]);
        assert!(c[0] <= tetto[0] && c[1] <= tetto[1], "{s:?}: {c:?}, tetto {tetto:?}");
    }
}
