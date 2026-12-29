//! Traduttore AMD. I programmi tradotti girano in un piccolo simulatore delle onde, che legge le
//! istruzioni dai bit, e devono dare gli stessi risultati dell'interprete `cpu`. `come_llvm` (a
//! parte: vuole `llvm-mc-18`) controlla che il disassemblatore di LLVM legga le stesse istruzioni
//! che legge il simulatore.
mod caso;
mod wave;

use caso::{Caso, Rng, TASTES};
use haiku_gpu::rdna::Gen::{self, *};
use haiku_gpu::rdna::{buffer, emit, Kernel};
use haiku_gpu::{cpu, kernels, resize, rgba32, BinOp, Error, Program, UnOp};
use wave::{Ins, Kind, Ram, Wave, VCC};

const GENS: [Gen; 7] = [Gcn1, Gcn2, Gcn3, Gcn5, Rdna, Rdna3, Rdna4];

/// L'istruzione come la scrive `llvm-mc -disassemble`.
fn text(i: &Ins) -> String {
    use Kind::*;
    let (new, next) = (i.gen >= Rdna, i.gen > Rdna);
    let float = |v: u32| ["0.5", "-0.5", "1.0", "-1.0", "2.0", "-2.0", "4.0", "-4.0", "0.15915494"][v as usize - 240].to_string();
    let reg = |c: u32| match c {
        106 => if new { "vcc_lo" } else { "vcc" }.into(),
        126 => if new { "exec_lo" } else { "exec" }.into(),
        0..=105 if i.name.ends_with("_b64") => format!("s[{c}:{}]", c + 1),
        0..=105 => format!("s{c}"),
        117 => "ttmp9".into(),
        124 if next => "null".into(),
        124 => "m0".into(),
        125 => "null".into(),
        128..=192 => (c - 128).to_string(),
        193..=208 => (192 - c as i32).to_string(),
        240..=248 => float(c),
        255 => format!("0x{:x}", i.tail),
        _ => format!("v{}", c - 256),
    };
    let row = |c: u32, n: u32| format!("s[{c}:{}]", c + n - 1);
    // Una maschera sono due registri, nelle GCN.
    let mask = |c: u32| if new || c == VCC as u32 { reg(c) } else { row(c, 2) };
    let mut args: Vec<String> = i.s.iter().enumerate().map(|(k, c)| if i.neg >> k & 1 == 1 { format!("-{}", reg(*c)) } else { reg(*c) }).collect();
    let vector = matches!(i.kind, Vop1 | Vop2 | Vopc);
    // Le RDNA 3 e 4 hanno cambiato nome a molte.
    let i = &Ins { name: NAMES.iter().filter(|n| next && i.gen >= n.0).find(|n| n.1 == i.name).map_or(i.name, |n| n.2), ..i.clone() };
    let name = match i.kind {
        _ if vector => format!("{}_e32", i.name),
        // La forma lunga di un'istruzione che ne ha anche una corta.
        Vop3 if i.op < 0x140 || (0x180..0x200).contains(&i.op) || i.op == 0x364 && i.gen < Gcn3 => format!("{}_e64", i.name),
        _ => i.name.into(),
    };
    match i.kind {
        Sopp => {
            return match i.name {
                "s_nop" => format!("s_nop {}", i.imm),
                "s_cbranch_execz" | "s_cbranch_execnz" => format!("{} {}", i.name, i.imm),
                "s_waitcnt_depctr" | "s_wait_alu" | "s_wait_loadcnt_dscnt" | "s_wait_storecnt" | "s_wait_kmcnt" | "s_barrier_wait" => format!("{} 0x{:x}", i.name, i.imm),
                "s_waitcnt" => {
                    let ([vm, exp, lgkm], [bufs, group]) = (i.waits(), i.most());
                    let one = |n: &str, v: u32, all: u32| if v == all { String::new() } else { format!(" {n}({v})") };
                    format!("s_waitcnt{}{}{}", one("vmcnt", vm, bufs), one("expcnt", exp, 7), one("lgkmcnt", lgkm, group))
                }
                n => n.into(),
            }
        }
        Sopk => return format!("{name} null, 0x{:x}", i.imm),
        Smem => {
            // Le GCN 1 e 2 contano a parole.
            let at = if i.imm == 0 && new { "null".into() } else { format!("0x{:x}", if i.gen < Gcn3 { i.imm / 4 } else { i.imm }) };
            return format!("{name} {}, {}, {at}", row(i.d, 1 << i.op), row(i.s[0], 2));
        }
        Mubuf => {
            let data = if i.op == 49 { format!("v[{}:{}]", i.d - 256, i.d - 255) } else { reg(i.d) };
            let (more, how) = match i.gen {
                Rdna4 => ("null", [" th:TH_ATOMIC_RETURN", ""][!i.glc as usize].to_string() + ["", " scope:SCOPE_DEV"][(i.op >= 48) as usize]),
                _ => ("0", ["", " glc"][i.glc as usize].into()),
            };
            return format!("{name} {data}, {}, {}, {more} offen{how}", args[0], row(i.imm, 4));
        }
        Sop1 if i.op == 0x14e => return format!("{name} {}", args[0]),
        Ds if i.op == 13 => {}
        Vopc | Vop3 if i.op < 0x100 => args.insert(0, mask(i.d)),
        _ => args.insert(0, reg(i.d)),
    }
    if let Some(c) = i.carry {
        args.insert(1, mask(c));
    }
    if i.kind == Vop2 && i.reads_vcc() {
        args.push(reg(VCC as u32));
    }
    format!("{name} {}", args.join(", "))
}

/// Chi ha cambiato nome, da che generazione.
const NAMES: &[(Gen, &str, &str)] = &[
    (Rdna3, "s_andn2_b32", "s_and_not1_b32"),
    (Rdna3, "s_load_dwordx4", "s_load_b128"),
    (Rdna3, "s_load_dwordx8", "s_load_b256"),
    (Rdna3, "s_load_dwordx16", "s_load_b512"),
    (Rdna3, "v_ffbh_u32", "v_clz_i32_u32"),
    (Rdna3, "v_ffbl_b32", "v_ctz_i32_b32"),
    (Rdna3, "ds_write_b32", "ds_store_b32"),
    (Rdna3, "ds_read_b32", "ds_load_b32"),
    (Rdna3, "ds_wrxchg_rtn_b32", "ds_storexchg_rtn_b32"),
    (Rdna3, "ds_cmpst_rtn_b32", "ds_cmpstore_rtn_b32"),
    (Rdna3, "buffer_load_dword", "buffer_load_b32"),
    (Rdna3, "buffer_store_dword", "buffer_store_b32"),
    (Rdna3, "buffer_atomic_swap", "buffer_atomic_swap_b32"),
    (Rdna3, "buffer_atomic_cmpswap", "buffer_atomic_cmpswap_b32"),
    (Rdna3, "buffer_atomic_add", "buffer_atomic_add_u32"),
    (Rdna3, "buffer_atomic_smin", "buffer_atomic_min_i32"),
    (Rdna3, "buffer_atomic_umin", "buffer_atomic_min_u32"),
    (Rdna3, "buffer_atomic_smax", "buffer_atomic_max_i32"),
    (Rdna3, "buffer_atomic_umax", "buffer_atomic_max_u32"),
    (Rdna3, "buffer_atomic_and", "buffer_atomic_and_b32"),
    (Rdna3, "buffer_atomic_or", "buffer_atomic_or_b32"),
    (Rdna3, "buffer_atomic_xor", "buffer_atomic_xor_b32"),
    (Rdna4, "s_add_u32", "s_add_co_u32"),
    (Rdna4, "s_waitcnt_depctr", "s_wait_alu"),
    (Rdna4, "v_min_f32", "v_min_num_f32"),
    (Rdna4, "v_max_f32", "v_max_num_f32"),
];

/// Un lancio come lo fa il driver: gruppi larghi `width`, l'ultimo con le corsie che restano.
fn launch(gen: Gen, k: &Kernel, block: u32, params: &[u32], bufs: &mut [Vec<u32>], first: u32, threads: u32, ulp: i32) -> usize {
    let code = wave::decode(gen, &k.code);
    let threads = threads.next_multiple_of(block);
    let va = |b: usize| (b as u64 + 1) << 36 | 0xffff_f000; // a cavallo dei 32 bit
    let mut args = vec![first, first / block];
    args.extend(params);
    args.resize(k.words as usize, 0);
    for b in 0..k.bufs as usize {
        args.extend(buffer(gen, va(b), bufs.get(b).map_or(0, |v| 4 * v.len() as u32)));
    }
    let new = gen >= Rdna;
    // Il modo dei float; fino alle RDNA 2 un bit sui NaN, che poi ha cambiato mestiere; letture in ordine, dove si chiedono.
    let mode = 0xf0 << 12 | ((gen <= Rdna) as u32) << 21 | (matches!(gen, Rdna | Rdna3) as u32) << 30;
    assert_eq!((k.rsrc[0] >> if new { 6 } else { 10 }, k.rsrc[1] & 0x7fff), (mode >> if new { 6 } else { 10 }, 0x84));
    let lanes = Wave::width(gen);
    let mut count = 0;
    for group in 0..threads.div_ceil(k.width) {
        let mut m = Ram {
            args: (0x7_ffff_fff0, args.clone()),
            bufs: bufs.iter_mut().enumerate().map(|(b, v)| (va(b), &mut v[..])).collect(),
            lds: vec![0xbad0_bad0; if gen == Gcn1 { 64 } else { 128 } * (k.rsrc[1] >> 15) as usize],
            ulp,
            stores: vec![],
            stale: Default::default(),
        };
        let width = k.width.min(threads - group * k.width);
        let mut all: Vec<Wave> = (0..width.div_ceil(lanes))
            .map(|w| {
                let on = (0..lanes).filter(|l| w * lanes + l < width).fold(0, |m, l| m | 1 << l);
                let mut t = Wave::new(gen, k.rsrc[0], on, group * 77 + w);
                (0..lanes).filter(|l| on >> l & 1 == 1).for_each(|l| t.v[0][l as usize] = w * lanes + l);
                t.s[..2].copy_from_slice(&[0xffff_fff0, 7]);
                t.s[if gen == Rdna4 { 117 } else { 2 }] = group;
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
    for (seed, c) in cases(600) {
        let gen = GENS[seed as usize % GENS.len()];
        let k = emit(gen, c.p.code().unwrap()).unwrap();
        // Anche lanci che non riempiono l'ultimo gruppo.
        let threads = [64u32, 100, 128][seed as usize % 3].next_multiple_of(c.p.block);
        let want = c.want(threads);
        let [out, all] = c.start(threads);
        let mut bufs = [c.input.clone(), out, all];
        launch(gen, &k, c.p.block, &c.params(threads), &mut bufs, 0, threads, 0);
        let [_, out, all] = bufs;
        if let Some(e) = c.differ(&want, &[out, all], 0.0) {
            let list: Vec<String> = wave::decode(gen, &k.code).iter().enumerate().filter_map(|(at, i)| Some(format!("{at:5} {}", text(i.as_ref()?)))).collect();
            panic!("seme {seed}, {gen:?}: {e}\n{}", list.join("\n"));
        }
    }
}

#[test]
fn angoli() {
    for gen in GENS {
        caso::angoli(true, |p, params, bufs, threads| {
            launch(gen, &emit(gen, p.code().unwrap()).unwrap(), p.block, params, bufs, 0, threads, 0);
        });
    }
}

/// Le divisioni partono da un reciproco che la scheda arrotonda a modo suo: quella tra interi viene
/// giusta sempre, quella tra float al peggio sbaglia l'ultimo bit.
#[test]
fn funzioni_lente() {
    // Lette dopo `n` altri conti, e di là da un salto che lascia indietro chi le aspettava.
    let all = [UnOp::FRcp, UnOp::FRsq, UnOp::FSqrt, UnOp::FExp2, UnOp::FLog2];
    for (gen, n, o) in [Rdna3, Rdna4].into_iter().flat_map(|g| (0..9).flat_map(move |n| all.map(|o| (g, n, o)))) {
        let mut p = Program::<64>::new();
        let (g, two, zero, out) = (p.gid(), p.konst(2), p.param(0), p.reg());
        let at = p.shl(g, two);
        let x = p.load(0, at);
        let y = p.un(o, x);
        let other = (0..n).fold(at, |a, _| p.xor(a, g));
        let sum = p.xor(y, other);
        p.store(1, at, sum);
        let z = p.un(o, y);
        p.begin_if(zero);
        let v = p.and(z, g);
        p.set(out, v);
        p.begin_else();
        let v = p.xor(z, g);
        p.set(out, v);
        p.end_if();
        p.store(2, at, out);
        let mut bufs = [(1..=64).map(|k| (k as f32 / 8.0).to_bits()).collect(), vec![0; 64], vec![0; 64]];
        let mut want = bufs.clone();
        cpu::run(&p, &[0], &mut want.iter_mut().map(|b| &mut b[..]).collect::<Vec<_>>(), 64).unwrap();
        launch(gen, &emit(gen, p.code().unwrap()).unwrap(), p.block, &[0], &mut bufs, 0, 64, 0);
        assert_eq!(bufs, want, "{o:?} {n}");
    }
}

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
    for (gen, ulp) in [(Rdna, 0), (Rdna, 1), (Rdna, -1), (Gcn1, 1), (Gcn3, -1), (Gcn5, 0), (Rdna3, 1), (Rdna4, -1)] {
        let mut bufs = [a.clone(), b.clone(), vec![0; N], vec![0; N]];
        launch(gen, &emit(gen, p.code().unwrap()).unwrap(), p.block, &[], &mut bufs, 0, N as u32, ulp);
        for i in 0..N {
            let (want, got) = (BinOp::FDiv.eval(a[i], b[i]), bufs[2][i]);
            let nan = f32::from_bits(want).is_nan() && f32::from_bits(got).is_nan();
            assert!(nan || want.abs_diff(got) <= ulp.unsigned_abs(), "{ulp}: {:#x} / {:#x} = {want:#x}, non {got:#x}", a[i], b[i]);
            assert_eq!(bufs[3][i], BinOp::Div.eval(a[i], b[i]), "{ulp}: {} / {}", a[i], b[i]);
        }
    }
}

/// I registri dell'onda: otto buffer, trentadue parametri e tanti «se» aperti insieme, finché ci stanno.
#[test]
fn registri_dell_onda() {
    let make = |deep: u32| {
        let mut p = Box::new(Program::<512>::new());
        let (g, two, out) = (p.gid(), p.konst(2), p.reg());
        let (at, mut sum) = (p.shl(g, two), g);
        for i in 0..32 {
            let v = p.param(i);
            sum = p.add(sum, v);
        }
        for b in 0..7 {
            let v = p.load(b, at);
            sum = p.xor(sum, v);
        }
        p.set(out, sum);
        for k in 0..deep {
            let bit = p.konst(1 << k % 6);
            let (c, v) = (p.and(g, bit), p.add(out, bit));
            p.begin_if(c);
            p.set(out, v);
        }
        (0..deep).for_each(|_| p.end_if());
        p.store(7, at, out);
        p
    };
    for (gen, most) in GENS.into_iter().zip([15, 15, 9, 15, 16, 16, 16]) {
        let p = make(most);
        let params: Vec<u32> = (0..32).map(|i| 0x9e37_79b9u32.wrapping_mul(i)).collect();
        let mut bufs: Vec<Vec<u32>> = (0..8).map(|b| (0..64).map(|k| 0x85eb_ca6bu32.wrapping_mul(64 * b + k)).collect()).collect();
        let mut want = bufs.clone();
        cpu::run(&p, &params, &mut want.iter_mut().map(|b| &mut b[..]).collect::<Vec<_>>(), 64).unwrap();
        launch(gen, &emit(gen, p.code().unwrap()).unwrap(), p.block, &params, &mut bufs, 0, 64, 0);
        assert_eq!(bufs, want);
        assert_eq!(make(most + 1).code().and_then(|c| emit(gen, c)).err(), Some(Error::TooBig));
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
        // Un numero a 16 bit in uno degli ultimi registri.
        let low = p.and(all[0], at);
        let f = p.un(UnOp::UToF, low);
        let h = p.un(UnOp::FToH, f);
        let f = p.un(UnOp::HToF, h);
        let sum = all.iter().rev().copied().fold(f, |a, b| p.xor(a, b));
        p.store(1, at, sum);
        p
    };
    for (gen, n, block) in GENS.iter().flat_map(|g| [(*g, 130, 64), (*g, 240, 64), (*g, 40, 1024)]) {
        let p = make(n, block);
        let k = emit(gen, p.code().unwrap()).unwrap();
        let threads = 1024;
        let mut bufs = [(0..2048u32).map(|k| k.wrapping_mul(0x9e37_79b9)).collect(), vec![0; 1024]];
        let mut want = bufs.clone();
        let [a, b] = &mut want;
        cpu::run(&p, &[], &mut [a, b], threads).unwrap();
        launch(gen, &k, p.block, &[], &mut bufs, 0, threads, 0);
        assert_eq!(bufs, want);
    }
    for (gen, n, block) in GENS.iter().flat_map(|g| [(*g, 260, 64), (*g, 80, 1024)]) {
        assert_eq!(emit(gen, make(n, block).code().unwrap()).err(), Some(Error::TooBig));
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
    for (n, gen) in (20..40).flat_map(|n| [Gcn1, Rdna, Rdna3, Rdna4].map(|g| (n, g))) {
        let p = make(n);
        let (mut got, mut want) = ([vec![0; 64]], vec![0; 64]);
        cpu::run(&p, &[], &mut [&mut want], 64).unwrap();
        launch(gen, &emit(gen, p.code().unwrap()).unwrap(), 64, &[], &mut got, 0, 64, 0);
        assert_eq!(got[0], want, "{n}");
    }
    assert_eq!(emit(Rdna, make(13000).code().unwrap()).map(|k| k.code.len() > 0).err(), None);
    let long = {
        let mut p = make(0);
        let (g, two) = (p.gid(), p.konst(2));
        p.begin_if(g);
        (0..17000).for_each(|_| p.store(0, two, g));
        p.end_if();
        p
    };
    assert_eq!(emit(Rdna, long.code().unwrap()).err(), Some(Error::TooBig));
}

#[test]
fn memoria_del_blocco_pulita() {
    for gen in GENS {
        caso::pulita(|p, bufs| {
            launch(gen, &emit(gen, p.code().unwrap()).unwrap(), p.block, &[], bufs, 0, 64, 0);
        });
    }
}

#[test]
fn programmi_del_sistema() {
    fn see<const N: usize>(name: &str, p: &Program<N>) {
        for gen in [Rdna4, Rdna3, Rdna, Gcn5, Gcn3, Gcn1] {
            let k = emit(gen, p.code().unwrap()).unwrap();
            let size = if gen >= Rdna { 8 } else { 4 };
            println!("{name} {gen:?}: {} istruzioni, {} registri", wave::decode(gen, &k.code).iter().flatten().count(), size * (k.rsrc[0] & 63) + size);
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

/// L'assemblatore di LLVM, letto ciò che scrive `text`, deve dare le stesse parole: le istruzioni che la
/// scheda non ha, o con troppi valori dell'onda, le rifiuta. `llvm-mc-18` sta nel pacchetto `llvm-18`:
/// `cargo test --test rdna -- --ignored come_llvm`.
#[test]
#[ignore]
fn come_llvm() {
    // Le RDNA 1 e 2 leggono le stesse istruzioni, e così quelle di ogni generazione dopo.
    let old = [(Gcn1, "tahiti"), (Gcn2, "hawaii"), (Gcn3, "polaris10"), (Gcn5, "gfx900"), (Gcn5, "gfx90c"), (Rdna, "gfx1012"), (Rdna, "gfx1030")];
    let new = [(Rdna3, "gfx1100"), (Rdna3, "gfx1103"), (Rdna3, "gfx1150"), (Rdna4, "gfx1200"), (Rdna4, "gfx1201")];
    for (gen, chip) in old.into_iter().chain(new) {
        let mut seen = std::collections::BTreeMap::new();
        for (_, c) in cases(400) {
            let k = emit(gen, c.p.code().unwrap()).unwrap();
            for (at, i) in wave::decode(gen, &k.code).iter().enumerate().filter_map(|(at, i)| Some((at, i.as_ref()?))) {
                seen.insert(k.code[at..at + i.size].to_vec(), text(i));
            }
        }
        let file = std::env::temp_dir().join(format!("{chip}.s"));
        std::fs::write(&file, seen.values().map(|t| format!("{t}\n")).collect::<String>()).unwrap();
        let narrow = if gen >= Rdna { "-mattr=+wavefrontsize32,-wavefrontsize64" } else { "-mattr=" };
        let out = std::process::Command::new("llvm-mc-18").args(["-arch=amdgcn", &format!("-mcpu={chip}"), narrow, "-show-encoding"]).arg(&file).output().unwrap();
        assert!(out.status.success(), "{chip}: {}", String::from_utf8_lossy(&out.stderr));
        let list = String::from_utf8(out.stdout).unwrap();
        let codes: Vec<Vec<u32>> = list
            .lines()
            .filter_map(|l| l.split_once("encoding: [")?.1.strip_suffix(']'))
            .map(|l| l.split(',').map(|b| u32::from_str_radix(&b[2..], 16).unwrap()).collect::<Vec<_>>().chunks(4).map(|b| b[0] | b[1] << 8 | b[2] << 16 | b[3] << 24).collect())
            .collect();
        assert_eq!(codes.len(), seen.len(), "{chip}");
        for (c, (w, ours)) in codes.iter().zip(&seen) {
            assert_eq!(c, w, "{chip} {ours}: {c:08x?} {w:08x?}");
        }
        let forms: std::collections::BTreeSet<&str> = seen.values().map(|t| t.split(' ').next().unwrap()).collect();
        println!("{chip}: {} istruzioni uguali, {} tipi", seen.len(), forms.len());
    }
}
