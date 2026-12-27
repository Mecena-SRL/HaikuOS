//! Traduttore Intel. I programmi tradotti girano in un piccolo simulatore dell'unità di esecuzione,
//! che legge le istruzioni dai bit, e devono dare gli stessi risultati dell'interprete `cpu`.
//! `come_iga` (a parte: vuole `iga64` di Intel) controlla che il disassemblatore ufficiale legga le
//! stesse istruzioni che legge il simulatore.
mod caso;
mod sim;

use caso::{Caso, TASTES};
use haiku_gpu::eu::{emit, Chip, Kernel, HEAD};
use haiku_gpu::{cpu, kernels, resize, rgba32, Error, Program};
use sim::{read, Arg, Ins, Ram, Thread, Ty, NAMES, NOP, SYNC};

const SKL: Chip = Chip { ver: 9, mul32: true, threads: 56, lanes: 16 };
const NEW: Chip = Chip { ver: 12, mul32: false, threads: 64, lanes: 16 };
const CHIPS: [Chip; 5] = [SKL, Chip { mul32: false, threads: 42, ..SKL }, Chip { ver: 8, ..SKL }, Chip { ver: 11, mul32: false, ..SKL }, NEW];

const CONDS: [&str; 7] = ["", "eq", "ne", "gt", "ge", "lt", "le"];

/// L'istruzione come la scrive `iga64 -d -n -Xprint-hex-floats`, a spazi singoli.
fn text(i: &Ins, ver: u32) -> String {
    let mut t = String::new();
    let sign = if i.inv { "~f0.0" } else { "f0.0" };
    match (i.all, i.pred) {
        (true, false) => t += "(W) ",
        (false, true) => t += &format!("({sign}) "),
        (true, true) => t += &format!("(W&{sign}) "),
        _ => {}
    }
    t += NAMES.iter().find(|n| n.0 == i.op).unwrap().1;
    t += match (i.op, i.cond) {
        (56, f) => ["", ".inv", ".log", ".exp", ".sqt", ".rsqt", "", "", "", ".fdiv", "", "", ".iqot"][f as usize],
        (49, 3) if ver == 12 => ".gtwy",
        (49, 7) if ver == 12 => ".ts",
        (49, 10) if ver == 12 => ".dc0",
        (49, 12) if ver == 12 => ".dc1",
        (SYNC, 2) => ".allrd",
        (SYNC, 3) => ".allwr",
        (SYNC, 14) => ".bar",
        (SYNC, _) => ".nop",
        _ => "",
    };
    if ![48, SYNC, NOP].contains(&i.op) {
        t += &format!(" ({}|M{})", i.size, if i.high { 8 } else { 0 });
    }
    let name = |a: &Arg, sub: bool| {
        let (nr, sub_at) = (a.at / 32, a.at % 32 / a.ty.size());
        let base = match (a.file, nr) {
            (1, _) => format!("r{nr}"),
            (_, 0) => return "null".into(),
            (_, 0x20) => "acc0".into(),
            (_, 0x30) => "f0".into(),
            (_, 0x80) => "cr0".into(),
            (_, 0x90) => "n0".into(),
            _ => panic!("registro {nr:#x}"),
        };
        if sub { format!("{base}.{sub_at}") } else { base }
    };
    match i.op {
        34 | 36 | 40 | 41 => return t + &format!(" {} {}", i.jip * 16, i.uip * 16),
        37 | 39 => return t + &format!(" {}", i.jip * 16),
        NOP => {}
        SYNC => t += " null",
        49 if ver == 12 => {
            let more = i.s.get(1).map_or("null".into(), |a| name(a, false));
            t += &format!(" {} {} {more} {:#X} 0x{:08X}", name(&i.d, false), name(&i.s[0], false), i.more << 6, i.desc).replace("0X", "0x");
        }
        49 | 51 => {
            // Il tipo di un messaggio non conta.
            t += &format!(" {}", name(&i.d, false));
            for a in &i.s {
                t += &format!(" {}", name(a, false));
            }
            t += &format!(" {:#X} 0x{:08X}", i.cond | i.more << 6 | (i.eot as u32) << 5, i.desc).replace("0X", "0x");
        }
        _ => {
            if matches!(i.op, 2 | 16 | 18) && i.cond > 0 {
                t += &format!(" ({})f0.0", CONDS[i.cond as usize]);
            }
            if i.op != 48 {
                t += &format!(" {}<{}>:{}", name(&i.d, true), i.d.h, i.d.ty.name());
            }
            for (k, a) in i.s.iter().enumerate() {
                let ty = a.ty.name();
                t += &match (a.file, a.ty) {
                    (3, Ty::D) => format!(" {}:{ty}", a.imm as i32),
                    (3, Ty::W) => format!(" {}:{ty}", a.imm as i16),
                    (3, _) => format!(" 0x{:X}:{ty}", a.imm),
                    _ if matches!(i.op, 18 | 91) && k == 2 => format!(" {}<{}>:{ty}", name(a, true), a.h),
                    _ if i.op == 18 => format!(" {}<4;1>:{ty}", name(a, true)),
                    _ if i.op == 91 => format!(" {}<{};{}>:{ty}", name(a, true), if ver >= 11 || a.h == 0 { a.v } else { 2 }, a.h),
                    _ => format!(" {}{}<{};{},{}>:{ty}", ["", "(abs)", "-", "-(abs)"][a.sign as usize], name(a, true), a.v, a.w, a.h),
                };
            }
        }
    }
    let mut more: Vec<String> = [(i.acc, "AccWrEn"), (i.switch, "Switch"), (i.eot, "EOT")].iter().filter(|m| m.0).map(|m| m.1.into()).collect();
    let (far, token) = if i.wait < 16 { (i.wait & 7, 0) } else { (if i.wait >> 7 == 1 { i.wait >> 4 & 7 } else { 0 }, i.wait >> 4) };
    if far > 0 {
        more.push(format!("@{far}"));
    }
    if token > 0 {
        let what = match token {
            3 => ".src",
            2 => ".dst",
            8.. if ![49, 56].contains(&i.op) => ".dst",
            _ => "",
        };
        more.push(format!("${}{what}", i.wait & 15));
    }
    if more.is_empty() { t } else { t + &format!(" {{{}}}", more.join(",")) }
}

struct Bufs<'a> {
    bufs: &'a mut [Vec<u32>],
    slm: Vec<u32>,
}

impl Ram for Bufs<'_> {
    fn word(&mut self, table: u32, at: u32) -> Option<&mut u32> {
        assert_eq!(at % 4, 0);
        let m = if table == 0xfe { &mut self.slm } else { &mut self.bufs[table as usize] };
        assert!(table != 0xfe || (at as usize) < m.len() * 4, "fuori dalla memoria del blocco");
        m.get_mut(at as usize / 4)
    }
}

/// Un lancio come lo fa il driver: gruppi larghi `width`, l'ultimo con le corsie che restano.
fn launch(k: &Kernel, ver: u32, block: u32, params: &[u32], bufs: &mut [Vec<u32>], first: u32, threads: u32) {
    let code: Vec<Ins> = k.code.iter().map(|w| read(*w, ver)).collect();
    let threads = threads.next_multiple_of(block);
    for group in 0..threads.div_ceil(k.width) {
        let mut m = Bufs { bufs, slm: vec![0xbad0_bad0; k.slm as usize / 4] };
        let width = k.width.min(threads - group * k.width);
        let mut all: Vec<Thread> = (0..k.threads())
            .map(|t| {
                let mut r: Vec<u8> = (0..4096u32).map(|b| (b * 37 + 11 * t) as u8).collect();
                let mut set = |at: usize, v: u32| r[at..at + 4].copy_from_slice(&v.to_le_bytes());
                set(4, group);
                set(8, 0x0500_0077);
                set(32, first);
                set(36, first / block);
                for (i, p) in params.iter().enumerate().take((8 * k.consts - HEAD) as usize) {
                    set(32 + 4 * (HEAD as usize + i), *p);
                }
                for l in 0..k.lanes {
                    let at = 32 * (1 + k.consts as usize) + 2 * l as usize;
                    r[at..at + 2].copy_from_slice(&((t * k.lanes + l) as u16).to_le_bytes());
                }
                let on = (0..k.lanes).filter(|l| t * k.lanes + l < width).fold(0, |m, l| m | 1 << l);
                let new = Thread::new(r, on, group % 2 == 0);
                // Appaiato a un thread che può fare tutt'altra strada.
                let pair = if k.alone { 0 } else { (group * 64 + t + 1) as u64 * 0x9e37_79b9_7f4a_7c15 };
                if ver == 12 { new.late(pair) } else { new }
            })
            .collect();
        sim::group(&code, &mut all, &mut m);
    }
}

fn cases(n: u64) -> impl Iterator<Item = (u64, Chip, Caso)> {
    let n = std::env::var("SEMI").ok().and_then(|s| s.parse().ok()).unwrap_or(n);
    // Una su sette a 8 corsie, come i programmi che non stanno nei registri.
    (0..n).map(|s| (s, Chip { lanes: if s % 7 == 6 { 8 } else { 16 }, ..CHIPS[s as usize / 3 % CHIPS.len()] }, caso::caso(s, TASTES[s as usize % 3])))
}

#[test]
fn programmi_a_caso() {
    for (seed, chip, c) in cases(400) {
        let k = emit(c.p.code().unwrap(), chip).unwrap();
        // Anche lanci che non riempiono l'ultimo gruppo.
        let threads = [64u32, 100, 128][seed as usize % 3].next_multiple_of(c.p.block);
        let want = c.want(threads);
        let [out, all] = c.start(threads);
        let mut bufs = [c.input.clone(), out, all];
        launch(&k, chip.ver, c.p.block, &c.params(threads), &mut bufs, 0, threads);
        let [_, out, all] = bufs;
        if let Some(e) = c.differ(&want, &[out, all], 0.0) {
            let list: Vec<String> = k.code.iter().map(|w| text(&read(*w, chip.ver), chip.ver)).collect();
            panic!("seme {seed}, {chip:?}, {} corsie: {e}\n{}", k.lanes, list.join("\n"));
        }
    }
}

#[test]
fn angoli() {
    for chip in CHIPS {
        caso::angoli(true, |p, params, bufs, threads| {
            launch(&emit(p.code().unwrap(), chip).unwrap(), chip.ver, p.block, params, bufs, 0, threads);
        });
    }
}

#[test]
fn memoria_del_blocco_pulita() {
    caso::pulita(|p, bufs| launch(&emit(p.code().unwrap(), CHIPS[0]).unwrap(), CHIPS[0].ver, p.block, &[], bufs, 0, 64));
}

/// Tanti valori vivi insieme: finché bastano 16 corsie, poi 8, poi basta.
#[test]
fn registri_finiti() {
    let make = |n: u32| {
        let mut p = Box::new(Program::<1024>::new());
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
    for (n, lanes) in [(40, 16), (100, 8)] {
        let p = make(n);
        let k = emit(p.code().unwrap(), SKL).unwrap();
        assert_eq!(k.lanes, lanes);
        let mut bufs = [(0..256u32).map(|k| k.wrapping_mul(0x9e37_79b9)).collect(), vec![0; 64]];
        let mut want = bufs.clone();
        let [a, b] = &mut want;
        cpu::run(&p, &[], &mut [a, b], 64).unwrap();
        launch(&k, 9, p.block, &[], &mut bufs, 0, 64);
        assert_eq!(bufs, want);
    }
    assert_eq!(emit(make(150).code().unwrap(), SKL).err(), Some(Error::TooBig));
}

/// I programmi del sistema stanno tutti a 16 corsie, sulle schede di ogni generazione.
#[test]
fn programmi_del_sistema() {
    fn see<const N: usize>(name: &str, p: &Program<N>) {
        for chip in CHIPS {
            let k = emit(p.code().unwrap(), chip).unwrap();
            assert_eq!(k.lanes, 16, "{name}");
            println!("{name} sulla {}: {} istruzioni", chip.ver, k.code.len());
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

/// `iga64` sta nel pacchetto `intel-gpu-tools`/`iga64`: `cargo test --test eu -- --ignored come_iga`.
#[test]
#[ignore]
fn come_iga() {
    let dir = std::env::temp_dir();
    for ver in [9, 11, 8, 12] {
        let mut words = vec![];
        for (_, chip, c) in cases(400) {
            if let (true, Ok(k)) = (chip.ver == ver, emit(c.p.code().unwrap(), chip)) {
                words.extend(k.code);
            }
        }
        let file = dir.join(format!("eu{ver}.krn"));
        std::fs::write(&file, words.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>()).unwrap();
        let name = if ver == 12 { "-p=12p1".into() } else { format!("-p={ver}") };
        let out = std::process::Command::new("iga64").args([&name, "-d", "-n", "-Xprint-hex-floats"]).arg(&file).output().unwrap();
        let list = String::from_utf8(out.stdout).unwrap();
        let lines: Vec<String> = list
            .lines()
            .map(|l| l.split("//").next().unwrap().split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|l| !l.is_empty())
            .collect();
        assert_eq!(lines.len(), words.len(), "{}", String::from_utf8_lossy(&out.stderr));
        let mut seen = std::collections::BTreeSet::new();
        for (l, w) in lines.iter().zip(&words) {
            let i = read(*w, ver);
            let ours = text(&i, ver);
            // Un messaggio dice anche il tipo del registro, che non conta.
            let l = if matches!(i.op, 49 | 51) { l.replace(":ud", "").replace(":d", "") } else { l.clone() };
            assert_eq!(l, ours, "{w:032x}");
            seen.insert(ours.split(" (").next().unwrap().to_string() + ours.split_whitespace().last().unwrap().split(':').next_back().unwrap());
        }
        println!("generazione {ver}: {} istruzioni uguali, {} forme", words.len(), seen.len());
    }
}
