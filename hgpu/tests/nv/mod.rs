//! Le prove del traduttore NVIDIA, uguali per ogni generazione. I programmi tradotti girano in un piccolo
//! simulatore dei gruppi di fili, che legge istruzioni e attese dai bit, e devono dare gli stessi risultati
//! dell'interprete `cpu`. Chi le usa dice come si traduce (`emit`), come si leggono le istruzioni (`decode`),
//! che cosa chiede il descrittore di un lancio (`sheet`) e come va avanti un gruppo (`group`).
use crate::caso::{self, Caso, Rng, TASTES};
use crate::warp::Ram;
use crate::{decode, emit, group, sheet, AT};
use haiku_gpu::nv::Kernel;
use haiku_gpu::{cpu, kernels, resize, rgba32, AtomOp, BinOp, Error, Mem, Program, R};

/// Dove stanno gli argomenti di un lancio.
pub const ARGS: u64 = 0x7_ffff_ff00;

/// Ciò che un lancio chiede alla scheda: gruppi, fili di un gruppo, byte della sua memoria, registri di un filo, byte
/// degli argomenti, se i fili si aspettano, byte della pila dei rami.
pub struct Sheet {
    pub groups: u32,
    pub width: u32,
    pub shared: u32,
    pub regs: u32,
    pub len: u32,
    pub bars: u32,
    pub stack: u32,
}

/// I bit `lo..lo + n` del descrittore di un lancio.
pub fn field(q: &[u32; 64], lo: usize, n: u32) -> u32 {
    q[lo / 32] >> (lo % 32) & ((1u64 << n) - 1) as u32
}

/// Un lancio come lo fa il driver, letto dal suo descrittore.
fn launch(k: &Kernel, block: u32, params: &[u32], bufs: &mut [Vec<u32>], first: u32, threads: u32, ulp: i32) -> usize {
    let code = decode(k);
    let threads = threads.next_multiple_of(block);
    let va = |b: usize| (b as u64 + 1) << 36 | 0xffff_ff80; // a cavallo dei 32 bit
    let mut args = vec![0; k.size()];
    let head = [&[first, first / block], params].concat();
    // Una parola a metà in fondo non conta.
    k.args(&mut args, &head, threads, bufs.iter().enumerate().map(|(b, v)| (va(b), 4 * v.len() as u32 + b as u32 % 4)));
    let s = sheet(&k.launch(AT, ARGS, threads.div_ceil(k.width)));
    // Ciò che resta dell'ultimo pezzo non è degli argomenti.
    args.truncate(s.len as usize / 4);
    assert!(s.width == k.width && s.groups * s.width >= threads && s.shared % 256 == 0);
    assert_eq!(s.bars, code.iter().any(|i| i.name == "bar") as u32);
    assert!(s.regs * s.width.next_multiple_of(128) <= 65536, "i fili di un gruppo non ci stanno");
    let mut count = 0;
    for g in 0..s.groups {
        let mut far: Vec<_> = bufs.iter_mut().enumerate().map(|(b, v)| (va(b), &mut v[..])).collect();
        let shared = vec![0xbad0_bad0; s.shared as usize / 4];
        // Trentadue fili per volta, gli ultimi anche di meno.
        let on = (0..s.width.div_ceil(32)).map(|w| [w, !0 >> (32 - (s.width - 32 * w).min(32))]);
        count += group(&code, &s, g, on, &mut Ram { args: args.clone(), far: &mut far, shared, ulp, fresh: Default::default() });
    }
    count
}

fn cases(n: u64) -> impl Iterator<Item = (u64, Caso)> {
    let n = std::env::var("SEMI").ok().and_then(|s| s.parse().ok()).unwrap_or(n);
    (0..n).map(|s| (s, caso::caso(s, TASTES[s as usize % 3])))
}

#[test]
fn programmi_a_caso() {
    for (seed, c) in cases(400) {
        let k = emit(c.p.code().unwrap()).unwrap();
        // Anche lanci che non riempiono l'ultimo gruppo.
        let threads = [64u32, 100, 128][seed as usize % 3].next_multiple_of(c.p.block);
        let want = c.want(threads);
        let [out, all] = c.start(threads);
        let mut bufs = [c.input.clone(), out, all];
        // Il driver taglia i lanci lunghi: ogni tanto in due pezzi.
        let cut = if seed % 4 == 1 { (threads / 2).next_multiple_of(c.p.block) } else { threads };
        launch(&k, c.p.block, &c.params(threads), &mut bufs, 0, cut, 0);
        if cut < threads {
            launch(&k, c.p.block, &c.params(threads), &mut bufs, cut, threads - cut, 0);
        }
        let [_, out, all] = bufs;
        if let Some(e) = c.differ(&want, &[out, all], 0.0) {
            let list: Vec<String> = decode(&k).iter().enumerate().map(|(at, i)| format!("{at:5} {i}")).collect();
            panic!("seme {seed}: {e}\n{}", list.join("\n"));
        }
    }
}

#[test]
fn angoli() {
    caso::angoli(true, |p, params, bufs, threads| {
        launch(&emit(p.code().unwrap()).unwrap(), p.block, params, bufs, 0, threads, 0);
    });
}

/// Le divisioni partono da un reciproco che la scheda arrotonda a modo suo: quella tra interi viene
/// giusta sempre, quella tra float al peggio sbaglia l'ultimo bit, meno di una volta su cento.
#[test]
fn divisioni() {
    let mut p = Program::<64>::new();
    let (g, two) = (p.gid(), p.konst(2));
    let at = p.shl(g, two);
    let (a, b) = (p.load(0, at), p.load(1, at));
    for (buf, o) in [(2, BinOp::FDiv), (3, BinOp::Div)] {
        let q = p.bin(o, a, b);
        p.store(buf, at, q);
    }
    let k = emit(p.code().unwrap()).unwrap();
    let mut rng = Rng(7);
    let mut hard = || match rng.below(4) {
        0 => rng.int(),
        1 => rng.float(true).to_bits(),
        // Esponenti ovunque, mantisse piene o vuote.
        2 => rng.next(),
        _ => rng.next() & 0xff80_0000 | [0, 1, 0x7f_ffff, 0x40_0000][rng.below(4)],
    };
    const N: usize = 1 << 14;
    let (a, b): (Vec<u32>, Vec<u32>) = (0..N).map(|_| (hard(), hard())).unzip();
    for ulp in [0, 1, -1] {
        let mut bufs = [a.clone(), b.clone(), vec![0; N], vec![0; N]];
        launch(&k, p.block, &[], &mut bufs, 0, N as u32, ulp);
        let mut off = 0;
        for i in 0..N {
            let (want, got) = (BinOp::FDiv.eval(a[i], b[i]), bufs[2][i]);
            let nan = f32::from_bits(want).is_nan() && f32::from_bits(got).is_nan();
            assert!(nan || want.abs_diff(got) <= 1, "{ulp}: {:#x} / {:#x} = {want:#x}, non {got:#x}", a[i], b[i]);
            off += (!nan && want != got) as usize;
            assert_eq!(bufs[3][i], BinOp::Div.eval(a[i], b[i]), "{ulp}: {} / {}", a[i], b[i]);
        }
        assert!(off < N / 100, "{ulp}: {off} quozienti con l'ultimo bit sbagliato");
    }
}

/// Tanti valori vivi insieme, finché bastano i registri di un filo; di meno se il gruppo è grande,
/// perché i suoi fili devono starci tutti.
#[test]
fn registri_finiti() {
    let make = |n: u32, block: u32| {
        let mut p = Box::new(Program::<2048>::new());
        (p.block, p.group) = (block, (block > 64) as u32);
        let g = p.gid();
        let two = p.konst(2);
        let at = p.shl(g, two);
        let all: Vec<_> = (0..n)
            .map(|k| {
                let k = p.konst(4 * k);
                let a = p.add(at, k);
                p.load(0, a)
            })
            .collect();
        let sum = all.iter().rev().copied().reduce(|a, b| p.xor(a, b)).unwrap();
        p.store(1, at, sum);
        p
    };
    for (n, block) in [(40, 64), (230, 64), (40, 1024)] {
        let p = make(n, block);
        let threads = 1024;
        let mut bufs = [(0..2048u32).map(|k| k.wrapping_mul(0x9e37_79b9)).collect(), vec![0; 1024]];
        let mut want = bufs.clone();
        let [a, b] = &mut want;
        cpu::run(&p, &[], &mut [a, b], threads).unwrap();
        launch(&emit(p.code().unwrap()).unwrap(), p.block, &[], &mut bufs, 0, threads, 0);
        assert_eq!(bufs, want);
    }
    for (n, block) in [(245, 64), (50, 1024)] {
        assert_eq!(emit(make(n, block).code().unwrap()).err(), Some(Error::TooBig));
    }
}

/// Rami e cicli uno dentro l'altro fino in fondo, con chi esce, chi salta il resto del giro e chi fa
/// l'altra strada; un ciclo lungo, e rami di ogni lunghezza.
#[test]
fn salti() {
    fn nest(p: &mut Program<4096>, deep: u32, v: R, g: R) {
        if deep == 16 {
            return;
        }
        let k = p.konst(deep);
        let bits = p.shr(g, k);
        let one = p.konst(1);
        let odd = p.and(bits, one);
        let step = |p: &mut Program<4096>, by: u32| {
            let (by, three) = (p.konst(by), p.konst(3));
            let w = p.mad(v, three, by);
            p.set(v, w);
        };
        if deep % 3 == 0 {
            p.begin_if(odd);
            nest(p, deep + 1, v, g);
            p.begin_else();
            step(p, 7 + deep);
            p.end_if();
        } else {
            let (n, zero) = (p.reg(), p.konst(0));
            p.set(n, zero);
            p.begin_loop();
            let end = p.konst(2 + deep % 2);
            let out = p.ge(n, end);
            p.break_if(out);
            let next = p.add(n, one);
            p.set(n, next);
            step(p, deep);
            let two = p.konst(2);
            let same = p.eq(next, two);
            let skip = p.xor(same, odd);
            p.next_if(skip);
            nest(p, deep + 1, v, g);
            p.end_loop();
        }
        step(p, 100 + deep);
    }
    let mut p = Box::new(Program::<4096>::new());
    let (g, two) = (p.gid(), p.konst(2));
    let (at, v) = (p.shl(g, two), p.reg());
    p.set(v, g);
    nest(&mut p, 0, v, g);
    p.store(0, at, v);
    let (mut got, mut want) = ([vec![0; 256]], vec![0; 256]);
    cpu::run(&p, &[], &mut [&mut want], 256).unwrap();
    launch(&emit(p.code().unwrap()).unwrap(), 64, &[], &mut got, 0, 256, 0);
    assert_eq!(got[0], want);

    // Chi salta il resto del giro non deve lasciare segni sulla pila.
    let mut p = Program::<64>::new();
    let (g, two, one, three) = (p.gid(), p.konst(2), p.konst(1), p.konst(3));
    let (at, i, v) = (p.shl(g, two), p.reg(), p.reg());
    p.set(i, g);
    p.set(v, g);
    p.begin_loop();
    let next = p.add(i, one);
    p.set(i, next);
    let end = p.konst(300);
    let stop = p.ge(next, end);
    p.break_if(stop);
    let odd = p.and(next, one);
    p.next_if(odd);
    let w = p.mad(v, three, next);
    p.set(v, w);
    p.end_loop();
    p.store(0, at, v);
    let (mut got, mut want) = ([vec![0; 64]], vec![0; 64]);
    cpu::run(&p, &[], &mut [&mut want], 64).unwrap();
    launch(&emit(p.code().unwrap()).unwrap(), 64, &[], &mut got, 0, 64, 0);
    assert_eq!(got[0], want);

    // Chi salta da dentro due rami: intanto gli altri ne aprono altri due.
    let mut p = Program::<96>::new();
    let (g, one, two, three) = (p.gid(), p.konst(1), p.konst(2), p.konst(3));
    let (at, n, v) = (p.shl(g, two), p.reg(), p.reg());
    let bits = [1, 3, 5, 2, 4].map(|k| {
        let k = p.konst(k);
        p.and(g, k)
    });
    let zero = p.konst(0);
    p.set(n, zero);
    p.set(v, g);
    p.begin_loop();
    let stop = p.ge(n, three);
    p.break_if(stop);
    let next = p.add(n, one);
    p.set(n, next);
    p.begin_if(bits[0]);
    p.begin_if(bits[1]);
    p.next_if(bits[2]);
    p.end_if();
    p.end_if();
    p.begin_if(bits[3]);
    p.begin_if(bits[4]);
    let w = p.mad(v, three, next);
    p.set(v, w);
    p.end_if();
    p.end_if();
    p.end_loop();
    p.store(0, at, v);
    let (mut got, mut want) = ([vec![0; 256]], vec![0; 256]);
    cpu::run(&p, &[], &mut [&mut want], 256).unwrap();
    launch(&emit(p.code().unwrap()).unwrap(), 64, &[], &mut got, 0, 256, 0);
    assert_eq!(got[0], want);

    // Decide il blocco, e in una fila ci stanno più blocchi: dopo il ramo si va avanti insieme, se no il resto si fa
    // due volte.
    let mut p = Program::<64>::new();
    p.block = 16;
    let (g, b, one, two) = (p.gid(), p.group(), p.konst(1), p.konst(2));
    let (at, odd, v) = (p.shl(g, two), p.and(b, one), p.reg());
    p.set(v, g);
    p.begin_if(odd);
    p.store(1, at, g);
    p.end_if();
    for _ in 0..9 {
        let w = p.mad(v, at, one);
        p.set(v, w);
    }
    p.store(0, at, v);
    let (mut got, mut want) = ([vec![0; 256], vec![0; 256]], [vec![0; 256], vec![0; 256]]);
    let [x, y] = &mut want;
    cpu::run(&p, &[], &mut [x, y], 256).unwrap();
    let k = emit(p.code().unwrap()).unwrap();
    let count = launch(&k, 16, &[], &mut got, 0, 256, 0);
    // All'incontro ognuno arriva per conto suo.
    assert!(got == want && count <= 8 * (decode(&k).len() + 1), "{count}");

    let make = |n: u32| {
        let mut p = Box::new(Program::<40000>::new());
        let (g, two, one) = (p.gid(), p.konst(2), p.konst(1));
        let (at, odd) = (p.shl(g, two), p.and(g, one));
        let v = p.reg();
        p.set(v, g);
        p.begin_if(odd);
        for _ in 0..n {
            let w = p.xor(v, at);
            let w = p.add(w, one);
            p.set(v, w);
        }
        p.end_if();
        p.store(0, at, v);
        p
    };
    for n in (0..12).chain([12000]) {
        let p = make(n);
        let (mut got, mut want) = ([vec![0; 64]], vec![0; 64]);
        cpu::run(&p, &[], &mut [&mut want], 64).unwrap();
        launch(&emit(p.code().unwrap()).unwrap(), 64, &[], &mut got, 0, 64, 0);
        assert_eq!(got[0], want, "{n}");
    }
}

/// Dopo una barriera un filo legge ciò che ha scritto un altro lontano da lui, anche dove aveva già
/// guardato: nei buffer, nella memoria del blocco, e con un numero composto da blocco e posto.
#[test]
fn barriere() {
    for (block, group, whole) in [(256, 0, true), (128, 128, true), (128, 128, false)] {
        let mut p = Program::<128>::new();
        (p.block, p.group) = (block, group);
        let (two, half, all) = (p.konst(2), p.konst(2 * block), p.konst(508));
        let g = if whole {
            p.gid()
        } else {
            let (b, l, n) = (p.group(), p.lid(), p.konst(128));
            p.mad(b, n, l)
        };
        let mine = p.shl(g, two);
        let yours = p.xor(mine, half);
        let old = p.load(0, yours);
        p.barrier();
        let new = p.mad(old, g, two);
        p.store(0, mine, new);
        if group > 0 {
            let here = p.and(mine, all);
            p.gstore(here, new);
        }
        p.barrier();
        let mut v = p.load(0, yours);
        if group > 0 {
            let there = p.and(yours, all);
            let w = p.gload(there);
            v = p.mad(v, two, w);
        }
        p.store(1, mine, v);
        let start: [Vec<u32>; 2] = [(0..256u32).map(|k| k.wrapping_mul(0x9e37_79b9)).collect(), vec![0; 256]];
        let (mut got, mut want) = (start.clone(), start);
        let [a, b] = &mut want;
        cpu::run(&p, &[], &mut [a, b], 256).unwrap();
        launch(&emit(p.code().unwrap()).unwrap(), block, &[], &mut got, 0, 256, 0);
        assert!(got == want, "{block} {group} {whole}");
    }

    // Quanti cicli uno dentro l'altro si può: in fondo ci si aspetta, e a ogni giro di ognuno qualcuno salta la fine.
    fn nest(p: &mut Program<1024>, deep: u32, v: R, g: R) {
        let (one, three) = (p.konst(1), p.konst(3));
        if deep == 16 {
            let (two, half) = (p.konst(2), p.konst(256));
            let mine = p.shl(g, two);
            let yours = p.xor(mine, half);
            p.store(0, mine, v);
            p.barrier();
            let w = p.load(0, yours);
            let w = p.mad(v, three, w);
            p.set(v, w);
            return p.barrier();
        }
        let (n, zero, end, k) = (p.reg(), p.konst(0), p.konst(1 + deep / 14), p.konst(deep % 7));
        p.set(n, zero);
        p.begin_loop();
        let stop = p.ge(n, end);
        p.break_if(stop);
        let next = p.add(n, one);
        p.set(n, next);
        nest(p, deep + 1, v, g);
        let bits = p.shr(g, k);
        let odd = p.and(bits, one);
        p.next_if(odd);
        let w = p.mad(v, three, next);
        p.set(v, w);
        p.end_loop();
    }
    let mut p = Box::new(Program::<1024>::new());
    p.block = 128;
    let (g, v, two) = (p.gid(), p.reg(), p.konst(2));
    p.set(v, g);
    nest(&mut p, 0, v, g);
    let at = p.shl(g, two);
    p.store(0, at, v);
    let (mut got, mut want) = ([vec![0; 256]], vec![0; 256]);
    cpu::run(&p, &[], &mut [&mut want], 256).unwrap();
    launch(&emit(p.code().unwrap()).unwrap(), 128, &[], &mut got, 0, 256, 0);
    assert_eq!(got[0], want);
}

/// Un indirizzo qualunque: fuori dai limiti si legge zero e non si scrive, uno storto vale per la
/// parola in cui cade. Il resto della memoria, che è delle altre app, non si tocca mai.
#[test]
fn limiti() {
    let mut rng = Rng(11);
    let at: Vec<u32> = (0..64u32)
        .map(|i| match i % 4 {
            0 => 4 * (i * 5 % 64),
            1 => 4 * (i * 5 % 64) + 1 + i % 3,
            2 => 256 + i / 4 * (i % 3),
            _ => rng.next() | 1 << (8 + i % 24),
        })
        .collect();
    // Sette accessi, a due memorie, con un indirizzo di cui non si sa niente, che è di certo intero e serve ancora
    // dopo, o che va oltre di una parola sola.
    for (m, k) in (0..42).map(|k| ([Mem::Buf(1), Mem::Group][k / 21], k % 21)) {
        let (what, how) = (k % 7, k / 7);
        let mut p = Program::<128>::new();
        p.group = if m == Mem::Group { 64 } else { 0 };
        let (g, two) = (p.gid(), p.konst(2));
        let mine = p.shl(g, two);
        let v = p.param(0);
        if m == Mem::Group {
            p.gstore(mine, g);
            p.barrier();
        }
        let a = match how {
            0 => p.load(0, mine),
            1 => {
                let (a, words) = (p.load(0, mine), p.konst(!3));
                p.and(a, words)
            }
            _ => {
                let (l, four) = (p.lid(), p.konst(4));
                p.mad(l, four, four)
            }
        };
        let start = at.clone();
        let at: Vec<u32> = at.iter().zip(0..).map(|(a, i)| [*a, *a & !3, 4 * i + 4][how]).collect();
        let d = match what {
            // Tante letture di fila, ognuna col suo predicato.
            0 => (0..8).fold(g, |sum, k| {
                let k = p.konst(4 * k);
                let a = p.xor(a, k);
                let w = match m {
                    Mem::Buf(b) => p.load(b, a),
                    Mem::Group => p.gload(a),
                };
                p.add(sum, w)
            }),
            1 | 2 => p.atom([AtomOp::Add, AtomOp::Swap][what - 1], m, a, v),
            3 => {
                // Da istruzioni che ci mettono un tempo loro.
                let was = p.shr(a, two);
                let [was, v] = [was, v].map(|r| {
                    let r = p.utof(r);
                    p.ftou(r)
                });
                p.cas(m, a, was, v)
            }
            // Senza il valore di prima.
            4 | 5 => {
                p.atom([AtomOp::Add, AtomOp::Swap][what - 4], m, a, v);
                g
            }
            _ => {
                match m {
                    Mem::Buf(b) => p.store(b, a, v),
                    Mem::Group => p.gstore(a, v),
                }
                g
            }
        };
        p.store(2, mine, d);
        if how == 1 {
            p.store(0, mine, a);
        }
        if m == Mem::Group {
            p.barrier();
            let v = p.gload(mine);
            p.store(1, mine, v);
        }
        let mut words: Vec<u32> = (0..64).collect();
        let back: Vec<u32> = at.iter().zip(0..).map(|(a, i)| {
            let w = a / 4;
            let old = words.get_mut(w as usize).map_or(0, |v| std::mem::replace(v, match what {
                0 => w,
                1 | 4 => w + 1000,
                _ => 1000,
            }));
            match what {
                0 => i + (0..8).filter(|_| w < 64).map(|k| w ^ k).sum::<u32>(),
                1..4 => old,
                _ => i,
            }
        }).collect();
        let mut bufs = [start.clone(), (0..64).collect(), vec![0; 64]];
        launch(&emit(p.code().unwrap()).unwrap(), 64, &[1000], &mut bufs, 0, 64, 0);
        assert_eq!(bufs, [if how == 1 { at } else { start }, words, back], "{m:?} {what} {how}");
    }
}

#[test]
fn memoria_del_blocco_pulita() {
    caso::pulita(|p, bufs| {
        launch(&emit(p.code().unwrap()).unwrap(), p.block, &[], bufs, 0, 64, 0);
    });
}

#[test]
fn programmi_del_sistema() {
    fn see<const N: usize>(name: &str, p: &Program<N>) {
        let k = emit(p.code().unwrap()).unwrap();
        let (code, regs) = (decode(&k), sheet(&k.launch(AT, ARGS, 1)).regs);
        println!("{name}: {} istruzioni, {} cicli, {regs} registri", code.len(), code.iter().map(|i| i.delay).sum::<u32>());
    }
    fn made(f: fn(&mut Program<128>)) -> Program<128> {
        let mut p = Program::new();
        f(&mut p);
        p
    }
    see("riempire", &made(kernels::fill));
    see("copiare", &made(kernels::copy));
    see("copiare a righe", &made(kernels::copy_rect));
    see("sommare", &made(kernels::splitmix_sum));
    see("mescolare", &rgba32::program());
    see("ingrandire", &resize::program());
}
