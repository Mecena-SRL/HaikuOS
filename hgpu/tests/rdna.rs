//! Traduttore AMD. I programmi tradotti girano in un piccolo simulatore delle onde, che legge le
//! istruzioni dai bit, e devono dare gli stessi risultati dell'interprete `cpu`. `come_llvm` (a
//! parte: vuole `llvm-mc-18`) controlla che il disassemblatore di LLVM legga le stesse istruzioni
//! che legge il simulatore.
mod caso;
mod wave;

use caso::{Caso, Rng, TASTES};
use haiku_gpu::rdna::{buffer, emit, Kernel};
use haiku_gpu::{cpu, kernels, resize, rgba32, BinOp, Error, Program};
use wave::{Ins, Kind, Ram, Wave, VCC};

/// L'istruzione come la scrive `llvm-mc -disassemble`.
fn text(i: &Ins) -> String {
    use Kind::*;
    let float = |v: u32| ["0.5", "-0.5", "1.0", "-1.0", "2.0", "-2.0", "4.0", "-4.0", "0.15915494"][v as usize - 240].to_string();
    let reg = |c: u32| match c {
        0..=105 => format!("s{c}"),
        106 => "vcc_lo".into(),
        125 => "null".into(),
        126 => "exec_lo".into(),
        128..=192 => (c - 128).to_string(),
        193..=208 => (192 - c as i32).to_string(),
        240..=248 => float(c),
        255 => format!("0x{:x}", i.tail),
        _ => format!("v{}", c - 256),
    };
    let row = |c: u32, n: u32| format!("s[{c}:{}]", c + n - 1);
    let mut args: Vec<String> = i.s.iter().enumerate().map(|(k, c)| if i.neg >> k & 1 == 1 { format!("-{}", reg(*c)) } else { reg(*c) }).collect();
    let vector = matches!(i.kind, Vop1 | Vop2 | Vopc);
    let name = match i.kind {
        _ if vector => format!("{}_e32", i.name),
        // La forma lunga di un'istruzione che ne ha anche una corta.
        Vop3 if i.op < 0x140 || (0x180..0x200).contains(&i.op) => format!("{}_e64", i.name),
        _ => i.name.into(),
    };
    match i.kind {
        Sopp => {
            return match i.name {
                "s_nop" => format!("s_nop {}", i.imm),
                "s_cbranch_execz" | "s_cbranch_execnz" => format!("{} {}", i.name, i.imm),
                "s_waitcnt_depctr" => format!("{} 0x{:x}", i.name, i.imm),
                "s_waitcnt" => {
                    let (vm, exp, lgkm) = (i.imm & 15 | i.imm >> 14 << 4, i.imm >> 4 & 7, i.imm >> 8 & 63);
                    let one = |n: &str, v: u32, all: u32| if v == all { String::new() } else { format!(" {n}({v})") };
                    format!("s_waitcnt{}{}{}", one("vmcnt", vm, 63), one("expcnt", exp, 7), one("lgkmcnt", lgkm, 63))
                }
                n => n.into(),
            }
        }
        Sopk => return format!("{name} null, 0x{:x}", i.imm),
        Smem => {
            let at = if i.imm == 0 { "null".into() } else { format!("0x{:x}", i.imm) };
            return format!("{name} {}, {}, {at}", row(i.d, 1 << i.op), row(i.s[0], 2));
        }
        Mubuf => {
            let data = if i.op == 49 { format!("v[{}:{}]", i.d - 256, i.d - 255) } else { reg(i.d) };
            return format!("{name} {data}, {}, {}, 0 offen{}", args[0], row(i.imm, 4), if i.glc { " glc" } else { "" });
        }
        Ds if i.op == 13 => {}
        _ => args.insert(0, reg(i.d)),
    }
    if i.kind == Vop3 && i.imm != 0 || i.kind == Vop2 && i.op == 0x128 {
        args.insert(1, reg(VCC as u32));
    }
    if i.kind == Vop2 && i.reads_vcc() {
        args.push(reg(VCC as u32));
    }
    format!("{name} {}", args.join(", "))
}

/// Un lancio come lo fa il driver: gruppi larghi `width`, l'ultimo con le corsie che restano.
fn launch(k: &Kernel, block: u32, params: &[u32], bufs: &mut [Vec<u32>], first: u32, threads: u32, ulp: i32) -> usize {
    let code = wave::decode(&k.code);
    let threads = threads.next_multiple_of(block);
    let va = |b: usize| (b as u64 + 1) << 36 | 0xffff_f000; // a cavallo dei 32 bit
    let mut args = vec![first, first / block];
    args.extend(params);
    args.resize(k.words as usize, 0);
    for b in 0..k.bufs as usize {
        args.extend(bufs.get(b).map_or([0, 0, 0, 0x3101_6fac], |v| buffer(va(b), 4 * v.len() as u32)));
    }
    let regs = 8 * ((k.rsrc[0] & 63) as usize + 1);
    assert_eq!((k.rsrc[0] >> 6, k.rsrc[1] & 0x7fff), ((0xf0 << 12 | 1 << 21 | 1 << 30) >> 6, 0x84));
    let mut count = 0;
    for group in 0..threads.div_ceil(k.width) {
        let mut m = Ram {
            args: (0x7_ffff_fff0, args.clone()),
            bufs: bufs.iter_mut().enumerate().map(|(b, v)| (va(b), &mut v[..])).collect(),
            lds: vec![0xbad0_bad0; 128 * (k.rsrc[1] >> 15) as usize],
            ulp,
            stores: vec![],
            stale: Default::default(),
        };
        let width = k.width.min(threads - group * k.width);
        let mut all: Vec<Wave> = (0..width.div_ceil(32))
            .map(|w| {
                let on = (0..32).filter(|l| w * 32 + l < width).fold(0, |m, l| m | 1 << l);
                let mut t = Wave::new(regs, on, group * 77 + w);
                (0..32).filter(|l| on >> l & 1 == 1).for_each(|l| t.v[0][l as usize] = w * 32 + l);
                t.s[..3].copy_from_slice(&[0xffff_fff0, 7, group]);
                t
            })
            .collect();
        wave::group(&code, &mut all, &mut m);
        count += all.iter().map(|w| w.count).sum::<usize>();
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
        launch(&k, c.p.block, &c.params(threads), &mut bufs, 0, threads, 0);
        let [_, out, all] = bufs;
        if let Some(e) = c.differ(&want, &[out, all], 0.0) {
            let list: Vec<String> = wave::decode(&k.code).iter().enumerate().filter_map(|(at, i)| Some(format!("{at:5} {}", text(i.as_ref()?)))).collect();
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
/// giusta sempre, quella tra float al peggio sbaglia l'ultimo bit.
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
        for i in 0..N {
            let (want, got) = (BinOp::FDiv.eval(a[i], b[i]), bufs[2][i]);
            let nan = f32::from_bits(want).is_nan() && f32::from_bits(got).is_nan();
            assert!(nan || want.abs_diff(got) <= ulp.unsigned_abs(), "{ulp}: {:#x} / {:#x} = {want:#x}, non {got:#x}", a[i], b[i]);
            assert_eq!(bufs[3][i], BinOp::Div.eval(a[i], b[i]), "{ulp}: {} / {}", a[i], b[i]);
        }
    }
}

/// Tanti valori vivi insieme, finché bastano i 256 registri di un filo; di meno se il gruppo è
/// grande, perché le sue onde devono starci tutte.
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
    for (n, block) in [(40, 64), (240, 64), (40, 1024)] {
        let p = make(n, block);
        let k = emit(p.code().unwrap()).unwrap();
        let threads = 1024;
        let mut bufs = [(0..2048u32).map(|k| k.wrapping_mul(0x9e37_79b9)).collect(), vec![0; 1024]];
        let mut want = bufs.clone();
        let [a, b] = &mut want;
        cpu::run(&p, &[], &mut [a, b], threads).unwrap();
        launch(&k, p.block, &[], &mut bufs, 0, threads, 0);
        assert_eq!(bufs, want);
    }
    for (n, block) in [(260, 64), (80, 1024)] {
        assert_eq!(emit(make(n, block).code().unwrap()).err(), Some(Error::TooBig));
    }
}

/// Rami di ogni lunghezza: compreso il salto di 63 parole, che le RDNA 1 sbagliano, e quelli che non
/// stanno in un'istruzione.
#[test]
fn salti() {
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
    for n in 20..40 {
        let p = make(n);
        let (mut got, mut want) = ([vec![0; 64]], vec![0; 64]);
        cpu::run(&p, &[], &mut [&mut want], 64).unwrap();
        launch(&emit(p.code().unwrap()).unwrap(), 64, &[], &mut got, 0, 64, 0);
        assert_eq!(got[0], want, "{n}");
    }
    assert_eq!(emit(make(13000).code().unwrap()).map(|k| k.code.len() > 0).err(), None);
    let long = {
        let mut p = make(0);
        let (g, two) = (p.gid(), p.konst(2));
        p.begin_if(g);
        (0..17000).for_each(|_| p.store(0, two, g));
        p.end_if();
        p
    };
    assert_eq!(emit(long.code().unwrap()).err(), Some(Error::TooBig));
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
        println!("{name}: {} istruzioni, {} registri", wave::decode(&k.code).iter().flatten().count(), 8 * (k.rsrc[0] & 63) + 8);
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

/// `llvm-mc-18` sta nel pacchetto `llvm-18`: `cargo test --test rdna -- --ignored come_llvm`.
#[test]
#[ignore]
fn come_llvm() {
    let mut seen = std::collections::BTreeMap::new();
    for (_, c) in cases(400) {
        let k = emit(c.p.code().unwrap()).unwrap();
        for (at, i) in wave::decode(&k.code).iter().enumerate().filter_map(|(at, i)| Some((at, i.as_ref()?))) {
            seen.insert(k.code[at..at + i.size].to_vec(), text(i));
        }
    }
    let bytes: String = seen.keys().map(|w| w.iter().flat_map(|w| w.to_le_bytes()).map(|b| format!("0x{b:02x} ")).collect::<String>() + "\n").collect();
    let file = std::env::temp_dir().join("rdna.txt");
    std::fs::write(&file, bytes).unwrap();
    // Le due generazioni leggono le stesse istruzioni.
    for chip in ["gfx1012", "gfx1030"] {
        let out = std::process::Command::new("llvm-mc-18").args(["-arch=amdgcn", &format!("-mcpu={chip}"), "-mattr=+wavefrontsize32,-wavefrontsize64", "-disassemble"]).arg(&file).output().unwrap();
        let list = String::from_utf8(out.stdout).unwrap();
        let lines: Vec<String> = list.lines().map(|l| l.split("//").next().unwrap().split(" ;").next().unwrap().split_whitespace().collect::<Vec<_>>().join(" ")).filter(|l| !l.is_empty() && l != ".text").collect();
        assert_eq!(lines.len(), seen.len(), "{}", String::from_utf8_lossy(&out.stderr));
        for (l, (w, ours)) in lines.iter().zip(&seen) {
            assert_eq!(l, ours, "{w:08x?}");
        }
        let forms: std::collections::BTreeSet<&str> = seen.values().map(|t| t.split(' ').next().unwrap()).collect();
        println!("{chip}: {} istruzioni uguali, {} tipi", seen.len(), forms.len());
    }
}
