//! Traduttore Adreno 3xx. I programmi tradotti girano in un piccolo simulatore dei gruppi di fili, che
//! legge istruzioni e attese dai bit, e devono dare gli stessi risultati dell'interprete `cpu`.
mod caso;
mod fiber;

use caso::{Caso, Rng, Taste, TASTES};
use fiber::{Far, Ram, Wave};
use haiku_gpu::ir3::{emit, Kernel, BLOCK, LOST};
use haiku_gpu::{cpu, kernels, resize, rgba32, AtomOp, BinOp, Error, Mem, Program, UnOp, R};

/// Dove stanno la memoria dei blocchi, la parola a zero e quella che nessuno legge.
const OWN: [u32; 3] = [0x4000_0000, 0x5000_0040, 0x5000_0080];

/// Le memorie di una prova, con l'indirizzo di ognuna, e quella del blocco che sta girando.
struct Map<'a>(Vec<(u32, &'a mut [u32])>, std::ops::Range<u32>);

impl Map<'_> {
    fn word(&mut self, at: u32) -> &mut u32 {
        assert!(!(OWN[0]..OWN[1]).contains(&at) || self.1.contains(&at), "{at:#x} è di un altro blocco");
        self.0.iter_mut().find_map(|(b, w)| w.get_mut(at.checked_sub(*b)? as usize / 4)).unwrap_or_else(|| panic!("{at:#x} fuori dai buffer"))
    }
}

impl Far for Map<'_> {
    fn load(&mut self, at: u32, atom: bool) -> u32 {
        match at {
            _ if at == OWN[1] => {
                assert!(!atom, "un'atomica sulla parola a zero");
                0
            }
            _ if at == OWN[2] => {
                assert!(atom, "si legge ciò che nessuno deve leggere");
                0xbad_f00d
            }
            _ => *self.word(at),
        }
    }
    fn store(&mut self, at: u32, v: u32, _: bool) {
        if at != OWN[2] {
            *self.word(at) = v;
        }
    }
}

/// Un lancio come lo fa il driver.
fn launch(k: &Kernel, wave: u32, params: &[u32], bufs: &mut [Vec<u32>], first: u32, threads: u32, ulp: i32) -> usize {
    let code = fiber::decode(&k.code);
    let groups = threads.div_ceil(k.width);
    // L'ultimo buffer finisce dove finiscono gli indirizzi, e uno sta a metà.
    let n = bufs.len();
    let at: Vec<u32> = bufs.iter().enumerate().map(|(b, v)| if b + 1 == n { (4 * v.len() as u32).wrapping_neg() } else { 0x7ff0_0040 + 0x1000_0000 * b as u32 }).collect();
    // Una parola a metà in fondo non conta.
    let list: Vec<(u32, u32)> = at.iter().zip(bufs.iter()).enumerate().map(|(b, (at, v))| (*at, 4 * v.len() as u32 + b as u32 % 4)).collect();
    let consts = k.consts(first, OWN, params, threads, &list);
    assert_eq!(consts.len() % 4, 0);
    let mut own = vec![0xbad0_bad0; (groups * k.shared) as usize / 4];
    let mut far = Map(at.into_iter().zip(bufs.iter_mut().map(|v| &mut v[..])).chain([(OWN[0], &mut own[..])]).collect(), 0..0);
    let mut count = 0;
    for group in 0..groups {
        let mut args = consts.clone();
        args[BLOCK as usize..][..4].copy_from_slice(&[group, 0, 0, 0xbad_bad0]);
        args[LOST as usize..][..4].fill(0xbad_bad0);
        far.1 = OWN[0] + group * k.shared..OWN[0] + (group + 1) * k.shared;
        let mut m = Ram { args, far: &mut far, ulp, fresh: Default::default() };
        let mut all: Vec<Wave> = (0..k.width.div_ceil(wave))
            .map(|w| {
                let on = (0..wave).filter(|l| w * wave + l < k.width).fold(0, |m, l| m | 1 << l);
                Wave::new(k.regs as usize, w as usize, wave as usize, on)
            })
            .collect();
        // Chi si aspetta deve stare tutto nella scheda: sedici gruppi di fili, a coppie, in 64 posti.
        if code.iter().any(|i| i.name == "bar") {
            assert!(all.len() <= 16 && all.len().div_ceil(2) as u32 * k.regs * wave / 8 <= 64, "i fili di un blocco non ci stanno");
        }
        fiber::group(&code, &mut all, &mut m, group);
        count += all.iter().map(|w| w.count).sum::<usize>();
    }
    count
}

fn cases(n: u64) -> impl Iterator<Item = (u64, Caso)> {
    let n = std::env::var("SEMI").ok().and_then(|s| s.parse().ok()).unwrap_or(n);
    (0..n).map(|s| (s, caso::caso(s, Taste { div: false, ..TASTES[s as usize % 3] })))
}

fn list(k: &Kernel) -> String {
    fiber::decode(&k.code).iter().enumerate().map(|(at, i)| format!("{at:5} {i}\n")).collect()
}

#[test]
fn programmi_a_caso() {
    let mut big = 0;
    for (seed, c) in cases(400) {
        // Un'onda ha sedici fili, o otto.
        let wave = [16, 8][seed as usize / 3 % 2];
        let k = match emit(c.p.code().unwrap(), wave) {
            Err(Error::TooBig) => {
                big += 1;
                continue;
            }
            k => k.unwrap(),
        };
        if std::env::var("LISTA").is_ok_and(|s| s == seed.to_string()) {
            println!("{}", list(&k));
        }
        // Anche lanci che non riempiono l'ultimo gruppo.
        let threads = [64u32, 100, 128][seed as usize % 3].next_multiple_of(c.p.block);
        let want = c.want_as(caso::DUE, &c.params(threads), threads).unwrap(); // `mad.f32` arrotonda due volte
        let [out, all] = c.start(threads);
        let mut bufs = [c.input.clone(), out, all];
        // Il driver taglia i lanci lunghi: ogni tanto in due pezzi.
        let cut = if seed % 4 == 1 { (threads / 2).next_multiple_of(c.p.block) } else { threads };
        launch(&k, wave, &c.params(threads), &mut bufs, 0, cut, 0);
        if cut < threads {
            launch(&k, wave, &c.params(threads), &mut bufs, cut, threads - cut, 0);
        }
        let [_, out, all] = bufs;
        if let Some(e) = c.differ(&want, &[out, all], 0.0) {
            panic!("seme {seed}: {e}\n{}", list(&k));
        }
    }
    println!("{big} programmi troppo grandi");
    assert!(big <= 40, "{big} programmi troppo grandi");
}

#[test]
fn angoli() {
    caso::angoli(false, |p, params, bufs, threads| {
        launch(&emit(p.code().unwrap(), 16).unwrap(), 16, params, bufs, 0, threads, 0);
    });
}

/// Le divisioni partono da un reciproco che la scheda arrotonda a modo suo, e di cui nessuno ha mai
/// detto la precisione: quella tra interi viene giusta anche se sbaglia di dodici volte l'ultimo bit,
/// quella tra float sbaglia poco più di lui. I numeri minuscoli possono valere zero.
#[test]
fn divisioni() {
    const HARD: [u32; 8] = [0, 1, 7, !0, 0x7f80_0000, 0x7f7f_ffff, 0xc2f6_e979, 0x0080_0001];
    const N: usize = 1 << 12;
    // Gli operandi in un registro, in un parametro o costanti.
    // Nelle ultime due si sa che il divisore non passa per lo zero, ma non quanto è grande.
    const PAST: [(BinOp, u32); 2] = [(BinOp::FMax, 0x3f80_0000), (BinOp::FMin, 0xbf80_0000)];
    for (n, k) in [(0, 0), (5, 0), (6, 0)].into_iter().chain((1..5).flat_map(|n| HARD.map(|k| (n, k)))) {
        let mut p = Program::<64>::new();
        let (g, two) = (p.gid(), p.konst(2));
        let at = p.shl(g, two);
        let (mut a, mut b) = (p.load(0, at), p.load(1, at));
        let fixed = if n < 3 { p.param(0) } else { p.konst(k) }; // uno dei due, da 1 a 4
        match n {
            0 => {}
            1 | 3 => a = fixed,
            5 | 6 => {
                let (o, end) = PAST[n - 5];
                let end = p.konst(end);
                b = p.bin(o, b, end);
            }
            _ => b = fixed,
        }
        for (buf, o) in [(2, BinOp::FDiv), (3, BinOp::Div)] {
            let q = p.bin(o, a, b);
            p.store(buf, at, q);
        }
        // Da intero a float si arrotonda al più vicino, anche se la scheda tronca.
        let top = p.konst(0x3ff_ffff);
        let v = p.min(a, top);
        let v = p.un(UnOp::UToF, v);
        p.store(4, at, v);
        let kernel = emit(p.code().unwrap(), 16).unwrap();
        let mut rng = Rng(7);
        let mut hard = || match rng.below(4) {
            0 => rng.int(),
            1 => rng.float(true).to_bits(),
            // Esponenti ovunque, mantisse piene o vuote.
            2 => rng.next(),
            _ => rng.next() & 0xff80_0000 | [0, 1, 0x7f_ffff, 0x40_0000][rng.below(4)],
        };
        let (a, b): (Vec<u32>, Vec<u32>) = (0..N).map(|_| (hard(), hard())).unzip();
        for ulp in [0, 1, -1, 12, -12] {
            let mut bufs = [a.clone(), b.clone(), vec![0; N], vec![0; N], vec![0; N]];
            launch(&kernel, 16, &[k], &mut bufs, 0, N as u32, ulp);
            for i in 0..N {
                let (a, b) = match n {
                    1 | 3 => (k, b[i]),
                    2 | 4 => (a[i], k),
                    5 | 6 => (a[i], PAST[n - 5].0.eval(b[i], PAST[n - 5].1)),
                    _ => (a[i], b[i]),
                };
                let zero = |v: u32| if v << 1 < 1 << 24 { v & 1 << 31 } else { v };
                let near = |want: u32| {
                    let (f, g) = (f32::from_bits(want), f32::from_bits(bufs[2][i]));
                    f.is_nan() && g.is_nan() || want.abs_diff(bufs[2][i]) <= 2 + 2 * ulp.unsigned_abs()
                };
                let want = BinOp::FDiv.eval(a, b);
                assert!(near(want) || [a, zero(a)].iter().any(|a| near(BinOp::FDiv.eval(*a, zero(b)))), "{ulp}: {a:#x} / {b:#x} = {want:#x}, non {:#x}", bufs[2][i]);
                assert_eq!(bufs[3][i], BinOp::Div.eval(a, b), "{ulp}: {a} / {b}");
                assert_eq!(bufs[4][i], (a.min(0x3ff_ffff) as f32).to_bits(), "{ulp}: {a}");
            }
        }
    }
}

/// Tanti valori vivi insieme, finché bastano i registri di un filo; di meno se il blocco è grande,
/// perché i fili che si aspettano devono starci tutti.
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
    for (n, block) in [(40, 64), (110, 64), (16, 128)] {
        let p = make(n, block);
        let threads = 1024;
        let mut bufs = [(0..2048u32).map(|k| k.wrapping_mul(0x9e37_79b9)).collect(), vec![0; 1024]];
        let mut want = bufs.clone();
        let [a, b] = &mut want;
        cpu::run(&p, &[], &mut [a, b], threads).unwrap();
        launch(&emit(p.code().unwrap(), 16).unwrap(), 16, &[], &mut bufs, 0, threads, 0);
        assert_eq!(bufs, want);
    }
    for (n, block) in [(125, 64), (28, 128), (8, 512)] {
        assert_eq!(emit(make(n, block).code().unwrap(), 16).err(), Some(Error::TooBig));
    }
    // Un blocco che si aspetta sta al più in sedici gruppi di fili, anche se di registri ne ha pochi.
    let mut p = Program::<8>::new();
    p.barrier();
    for (block, fits) in [(256, true), (512, false)] {
        p.block = block;
        assert_eq!(emit(p.code().unwrap(), 16).is_ok(), fits);
    }
    // Le costanti di un lancio sono 2048 parole: dodici davanti, i fili, due per ogni buffer.
    for (n, fits) in [(2048 - 12 - 1 - 2, true), (2048 - 12 - 1 - 1, false)] {
        let mut p = Box::new(Program::<8192>::new());
        let (g, two) = (p.gid(), p.konst(2));
        let (at, mut v) = (p.shl(g, two), g);
        for k in 0..n {
            let c = p.konst(0x1000_0000 + k);
            v = if k % 2 == 0 { p.xor(v, c) } else { p.add(v, c) };
        }
        p.store(0, at, v);
        let k = emit(p.code().unwrap(), 16);
        assert_eq!(k.is_ok(), fits, "{n} costanti");
        if let Ok(k) = k {
            let (mut got, mut want) = ([vec![0; 64]], vec![0; 64]);
            cpu::run(&p, &[], &mut [&mut want], 64).unwrap();
            launch(&k, 16, &[], &mut got, 0, 64, 0);
            assert_eq!(got[0], want);
        }
    }
}

/// I fili non riempiono sempre un gruppo, né contano sempre da zero: l'ultimo è il numero più alto.
#[test]
fn quali_fili() {
    for (block, barrier, threads) in [(1, false, 101), (8, false, 200), (64, true, 192), (48, true, 96)] {
        let mut p = Program::<64>::new();
        p.block = block;
        if barrier {
            p.barrier();
        }
        let (g, l, b, n) = (p.gid(), p.lid(), p.group(), p.konst(1023));
        let two = p.konst(2);
        let at = p.and(g, n);
        let at = p.shl(at, two);
        [g, l, b].into_iter().enumerate().for_each(|(k, v)| p.store(k as u8, at, v));
        let k = emit(p.code().unwrap(), 16).unwrap();
        for first in [0, (1 << 31) / block * block, (!0 - threads + 1) / block * block] {
            let mut bufs = [vec![7; 1024], vec![7; 1024], vec![7; 1024]];
            launch(&k, 16, &[], &mut bufs, first, threads, 0);
            let mut want = [vec![7; 1024], vec![7; 1024], vec![7; 1024]];
            for g in first..=first + (threads - 1) {
                let at = g as usize % 1024;
                (want[0][at], want[1][at], want[2][at]) = (g, g % block, g / block);
            }
            assert!(bufs == want, "{block} {barrier} da {first:#x}");
        }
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
    launch(&emit(p.code().unwrap(), 16).unwrap(), 16, &[], &mut got, 0, 256, 0);
    assert_eq!(got[0], want);

    // Chi salta il resto del giro torna in cima con gli altri.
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
    launch(&emit(p.code().unwrap(), 16).unwrap(), 16, &[], &mut got, 0, 64, 0);
    assert_eq!(got[0], want);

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
    for n in (0..12).chain([4000]) {
        let p = make(n);
        let (mut got, mut want) = ([vec![0; 64]], vec![0; 64]);
        cpu::run(&p, &[], &mut [&mut want], 64).unwrap();
        launch(&emit(p.code().unwrap(), 16).unwrap(), 16, &[], &mut got, 0, 64, 0);
        assert_eq!(got[0], want, "{n}");
    }
    // Un salto non passa trentaduemila istruzioni.
    assert_eq!(emit(make(12000).code().unwrap(), 16).err(), Some(Error::TooBig));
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
        launch(&emit(p.code().unwrap(), 16).unwrap(), 16, &[], &mut got, 0, 256, 0);
        assert!(got == want, "{block} {group} {whole}");
    }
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
    // Sei accessi, a due memorie, con un indirizzo di cui non si sa niente, che è di certo intero, che
    // è solo pari, o che arriva al più alla prima parola fuori.
    for (m, know, what) in (0..48).map(|k| ([Mem::Buf(1), Mem::Group][k / 24], k / 6 % 4, k % 6)) {
        let mut p = Program::<128>::new();
        p.group = if m == Mem::Group { 64 } else { 0 };
        let (g, two) = (p.gid(), p.konst(2));
        let mine = p.shl(g, two);
        let v = p.param(0);
        if m == Mem::Group {
            p.gstore(mine, g);
            p.barrier();
        }
        let mut a = p.load(0, mine);
        let (mask, end) = [(!0, !0), (!3, !0), (254, !0), (!3, 256)][know];
        if know > 0 {
            let (mask, end) = (p.konst(mask), p.konst(end));
            a = p.and(a, mask);
            a = p.min(a, end);
        }
        let d = match what {
            0 => match m {
                Mem::Buf(b) => p.load(b, a),
                Mem::Group => p.gload(a),
            },
            1 | 2 => p.atom([AtomOp::Add, AtomOp::Swap][what - 1], m, a, v),
            3 => {
                let was = p.shr(a, two);
                p.cas(m, a, was, v)
            }
            // Senza il valore di prima.
            _ => {
                p.atom([AtomOp::Add, AtomOp::Swap][what - 4], m, a, v);
                g
            }
        };
        p.store(2, mine, d);
        if m == Mem::Group {
            p.barrier();
            let v = p.gload(mine);
            p.store(1, mine, v);
        }
        let mut words: Vec<u32> = (0..64).collect();
        let back: Vec<u32> = at.iter().enumerate().map(|(i, a)| {
            let old = words.get_mut((a & mask).min(end) as usize / 4).map_or(0, |w| std::mem::replace(w, match what {
                0 => *w,
                1 | 4 => *w + 1000,
                _ => 1000,
            }));
            if what < 4 { old } else { i as u32 }
        }).collect();
        let mut bufs = [at.clone(), (0..64).collect(), vec![0; 64]];
        launch(&emit(p.code().unwrap(), 16).unwrap(), 16, &[1000], &mut bufs, 0, 64, 0);
        assert_eq!(bufs[1..], [words, back], "{m:?} {know} {what}");
    }
    // La memoria del blocco è più grande del buffer: ciò che sta in una può non stare nell'altro.
    let mut p = Program::<64>::new();
    p.group = 64;
    let (l, two) = (p.lid(), p.konst(2));
    let at = p.shl(l, two);
    p.gstore(at, l);
    let (a, b) = (p.gload(at), p.load(0, at));
    let v = p.add(a, b);
    p.store(1, at, v);
    let mut bufs = [vec![100; 8], vec![0; 64]];
    launch(&emit(p.code().unwrap(), 16).unwrap(), 16, &[], &mut bufs, 0, 64, 0);
    assert!(bufs[1].iter().enumerate().all(|(i, v)| *v == i as u32 + if i < 8 { 100 } else { 0 }));
}

#[test]
fn memoria_del_blocco_pulita() {
    caso::pulita(|p, bufs| {
        launch(&emit(p.code().unwrap(), 16).unwrap(), 16, &[], bufs, 0, 64, 0);
    });
}

#[test]
fn programmi_del_sistema() {
    fn see<const N: usize>(name: &str, p: &Program<N>) {
        let k = emit(p.code().unwrap(), 16).unwrap();
        let code = fiber::decode(&k.code);
        println!("{name}: {} istruzioni, {} posti, {} registri", code.iter().filter(|i| i.name != "nop").count(), code.iter().map(|i| i.times).sum::<u64>(), 4 * k.regs);
        if std::env::var("LISTA").is_ok() {
            println!("{}", list(&k));
        }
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
