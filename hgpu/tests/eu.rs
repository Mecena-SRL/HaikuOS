//! Traduttore Intel. I programmi tradotti girano in un piccolo simulatore dell'unità di esecuzione,
//! che legge le istruzioni dai bit, e devono dare gli stessi risultati dell'interprete `cpu`.
//! `come_iga` (a parte: vuole `iga64` di Intel) controlla che il disassemblatore ufficiale legga le
//! stesse istruzioni che legge il simulatore.
mod caso;
mod sim;

use caso::{Caso, TASTES};
use haiku_gpu::eu::{emit, Chip, Kernel, REST};
use haiku_gpu::{cpu, kernels, resize, rgba32, Error, Program};
use sim::{read, Arg, Ins, Ram, Thread, Ty, NAMES, NOP, SYNC};

const SKL: Chip = Chip { ver: 9, ivy: false, ultra: false, mul32: true, threads: 56, lanes: 16 };
const NEW: Chip = Chip { ver: 12, mul32: false, threads: 64, ..SKL };
const HSW: Chip = Chip { ver: 7, ..NEW };
const ARC: Chip = Chip { ver: 13, threads: 128, ..NEW };
const CHIPS: [Chip; 9] = [
    SKL,
    Chip { mul32: false, threads: 42, ..SKL },
    Chip { ver: 8, ..SKL },
    Chip { ver: 11, mul32: false, ..SKL },
    NEW,
    HSW,
    Chip { ivy: true, ..HSW },
    ARC,
    Chip { ultra: true, ..ARC },
];

const CONDS: [&str; 7] = ["", "eq", "ne", "gt", "ge", "lt", "le"];

/// L'istruzione come la scrive `iga64 -d -n -Xprint-hex-floats`, a spazi singoli.
fn text(i: &Ins) -> String {
    let (ver, mut t) = (i.ver, String::new());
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
        (49, k) if ver >= 12 => match k {
            3 => ".gtwy",
            7 => ".ts",
            10 => ".dc0",
            12 => ".dc1",
            14 => ".slm",
            _ => ".ugm",
        },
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
            (_, 0x70) => "sr0".into(),
            (_, 0x80) => "cr0".into(),
            (_, 0x90) => "n0".into(),
            _ => panic!("registro {nr:#x}"),
        };
        if sub { format!("{base}.{sub_at}") } else { base }
    };
    match i.op {
        36 if ver == 7 => t += &format!(" {}", i.jip * 16),
        34 | 36 | 40 | 41 => t += &format!(" {} {}", i.jip * 16, i.uip * 16),
        37 | 39 => t += &format!(" {}", i.jip * 16),
        NOP => {}
        SYNC => t += " null",
        49 if ver >= 12 => {
            let mut more = i.s.get(1).map_or("null".into(), |a| name(a, false));
            // La 12,5 dice a parte quanti registri ha il secondo pacco.
            let what = if ver > 12 { i.row << 24 } else { i.more << 6 };
            if ver > 12 {
                more += &format!(":{}", i.more);
            }
            t += &format!(" {} {} {more} {what:#X} 0x{:08X}", name(&i.d, false), name(&i.s[0], false), i.desc).replace("0X", "0x");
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
    let (far, token) = if i.wait < 32 { (i.wait & 7, 0) } else { (if i.wait >> 7 == 1 { i.wait >> 4 & 7 } else { 0 }, i.wait >> 4) };
    if far > 0 {
        let line = if token > 0 && i.op == 49 && ver > 12 { "A" } else { ["", "A", "F", "I"][if token > 0 { 0 } else { i.wait as usize >> 3 }] };
        more.push(format!("{line}@{far}"));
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
    /// Le parole che il lancio della 12,5 non porta nei registri.
    rest: Vec<u32>,
}

impl Ram for Bufs<'_> {
    fn word(&mut self, table: u32, at: u32) -> Option<&mut u32> {
        assert_eq!(at % 4, 0);
        let m = match table {
            0xfe => &mut self.slm,
            REST => &mut self.rest,
            _ => &mut self.bufs[table as usize],
        };
        assert!(table != 0xfe || (at as usize) < m.len() * 4, "fuori dalla memoria del blocco");
        m.get_mut(at as usize / 4)
    }
}

/// Un lancio come lo fa il driver: gruppi larghi `width`, l'ultimo con le corsie che restano.
fn launch(k: &Kernel, chip: Chip, block: u32, params: &[u32], bufs: &mut [Vec<u32>], first: u32, threads: u32) {
    let code: Vec<Ins> = k.code.iter().map(|w| read(*w, chip.ver, chip.ivy)).collect();
    let threads = threads.next_multiple_of(block);
    let all: Vec<u32> = [first, first / block].iter().chain(params).copied().chain(std::iter::repeat(0xbad0_bad1)).take(64).collect();
    // Alla 12,5 il lancio porta 8 parole sole, dopo il registro coi posti delle corsie.
    let (new, known) = (chip.ver > 12, 8 * if chip.ver > 12 { 1 } else { k.consts as usize });
    for group in 0..threads.div_ceil(k.width) {
        let mut m = Bufs { bufs, slm: vec![0xbad0_bad0; k.slm as usize / 4], rest: all[8..].to_vec() };
        let width = k.width.min(threads - group * k.width);
        let mut team: Vec<Thread> = (0..k.threads())
            .map(|t| {
                let mut r: Vec<u8> = (0..4096u32).map(|b| (b * 37 + 11 * t) as u8).collect();
                let mut set = |at: usize, v: u32| r[at..at + 4].copy_from_slice(&v.to_le_bytes());
                set(4, group);
                set(8, 0xf500_0077);
                all[..known].iter().enumerate().for_each(|(i, p)| set(32 * (1 + new as usize) + 4 * i, *p));
                for l in 0..k.lanes {
                    let at = 32 * (1 + if new { 0 } else { k.consts as usize }) + 2 * l as usize;
                    r[at..at + 2].copy_from_slice(&((t * k.lanes + l) as u16).to_le_bytes());
                }
                let on = (0..k.lanes).filter(|l| t * k.lanes + l < width).fold(0, |m, l| m | 1 << l);
                let new = Thread::new(r, on, group % 2 == 0);
                // Appaiato a un thread che può fare tutt'altra strada.
                let pair = if k.alone { 0 } else { (group * 64 + t + 1) as u64 * 0x9e37_79b9_7f4a_7c15 };
                if chip.ver >= 12 { new.late(pair, chip.ultra) } else { new }
            })
            .collect();
        sim::group(&code, &mut team, &mut m);
    }
}

fn cases(n: u64) -> impl Iterator<Item = (u64, Chip, Caso)> {
    let n = std::env::var("SEMI").ok().and_then(|s| s.parse().ok()).unwrap_or(n);
    // Una su otto a 8 corsie, come i programmi che non stanno nei registri.
    (0..n).map(|s| (s, Chip { lanes: if s % 8 == 7 { 8 } else { 16 }, ..CHIPS[s as usize / 3 % CHIPS.len()] }, caso::caso(s, TASTES[s as usize % 3])))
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
        launch(&k, chip, c.p.block, &c.params(threads), &mut bufs, 0, threads);
        let [_, out, all] = bufs;
        if let Some(e) = c.differ(&want, &[out, all], 0.0) {
            let list: Vec<String> = k.code.iter().map(|w| text(&read(*w, chip.ver, chip.ivy))).collect();
            panic!("seme {seed}, {chip:?}, {} corsie: {e}\n{}", k.lanes, list.join("\n"));
        }
    }
}

#[test]
fn angoli() {
    for chip in CHIPS {
        caso::angoli(true, |p, params, bufs, threads| {
            launch(&emit(p.code().unwrap(), chip).unwrap(), chip, p.block, params, bufs, 0, threads);
        });
    }
}

#[test]
fn memoria_del_blocco_pulita() {
    for chip in CHIPS {
        caso::pulita(|p, bufs| launch(&emit(p.code().unwrap(), chip).unwrap(), chip, p.block, &[], bufs, 0, 64));
    }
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
        launch(&k, SKL, p.block, &[], &mut bufs, 0, 64);
        assert_eq!(bufs, want);
    }
    assert_eq!(emit(make(150).code().unwrap(), SKL).err(), Some(Error::TooBig));
    // Alla 7ª un salto non va oltre 16384 istruzioni.
    let mut p = Box::new(Program::<1024>::new());
    let (g, at) = (p.gid(), p.konst(0));
    let x = (0..1000).fold(g, |x, _| p.un(haiku_gpu::UnOp::FSin, x));
    p.store(0, at, x);
    for c in CHIPS {
        let n = emit(p.code().unwrap(), c).map(|k| k.code.len());
        assert!(if c.ver == 7 { n == Err(Error::TooBig) } else { n.is_ok_and(|n| n > 1 << 14) }, "{c:?}: {n:?}");
    }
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

/// Istruzioni della 7ª dalle prove di Mesa (`src/intel/compiler/elk/tests`), coi bit che ci scrive lei:
/// il simulatore le deve leggere così. Ivy Bridge `iga64` non la conosce.
#[test]
fn come_mesa() {
    for (w, said) in [
        (0x0002_0008_0000_0000_2000_3c84_0061_0022, "(f0.0) if (8|M0) 64 16"),
        (0x0000_0004_008d_0000_2000_3c84_0080_0024, "else (16|M0) 32"),
        (0x0000_0002_008d_0000_2000_3c84_0060_0025, "endif (8|M0) 16"),
        (0x0000_fffa_008d_0000_2000_3c84_0071_0027, "(~f0.0) while (8|M0) -48"),
        (0x000a_0004_008d_0000_2000_1c84_0080_0028, "break (16|M0) 32 80"),
        (0x0006_0002_0060_1400_3400_1c00_0060_0029, "cont (8|M0) 16 48"),
        (0x0000_0000_008d_0b60_4980_03ad_0080_0013, "f32to16 (16|M0) r76.0<2>:w r91.0<8;8,1>:f"),
        (0x0000_0000_00ae_00c0_22a0_013d_0080_0014, "f16to32 (16|M0) r21.0<1>:f r6.0<16;8,2>:uw"),
        (0x008d_0000_0000_0040_2140_73bd_0180_0038, "math.inv (16|M0) r10.0<1>:f r2.0<0;1,0>:f"),
        (0x0547_200c_c020_6e01_191e_0000_0060_115b, "mad (8|M8) r25.0<1>:f r6.7<0;0>:f r6.3<0;0>:f r21.0<1>:f"),
        (0xaaaa_aaab_008d_0140_2400_0c20_0060_0041, "mul (8|M0) acc0.0<1>:ud r10.0<8;8,1>:ud 0xAAAAAAAB:ud"),
        (0xaaaa_aaab_008d_02e0_2040_0c21_1060_0249, "(W) mach (8|M0) r2.0<1>:ud r23.0<8;8,1>:ud 0xAAAAAAAB:ud {AccWrEn}"),
        (0x0003_0003_008d_0280_22a0_3ca5_0060_0041, "mul (8|M0) r21.0<1>:d r20.0<8;8,1>:d 3:w"),
        (0x0000_0001_0000_0044_2060_0c21_0580_0002, "sel (16|M0) (lt)f0.0 r3.0<1>:ud r2.1<0;1,0>:ud 0x1:ud"),
        (0x0421_5e01_008d_02e0_20a0_0c29_0a80_0031, "send (16|M0) r5 r23 0xA 0x04215E01"),
        (0x0420_5e01_008d_0040_2f00_0c29_0c80_0031, "send (16|M0) r120 r2 0xC 0x04205E01"),
    ] {
        assert_eq!(text(&read(w, 7, false)), said);
    }
}

/// `iga64` sta nel pacchetto `intel-gpu-tools`/`iga64`: `cargo test --test eu -- --ignored come_iga`.
#[test]
#[ignore]
fn come_iga() {
    let dir = std::env::temp_dir();
    for ver in [9, 11, 8, 12, 13, 7] {
        let mut words = vec![];
        for (_, chip, c) in cases(400) {
            if let (true, Ok(k)) = (chip.ver == ver, emit(c.p.code().unwrap(), chip)) {
                words.extend(k.code);
            }
        }
        let file = dir.join(format!("eu{ver}.krn"));
        std::fs::write(&file, words.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>()).unwrap();
        // Ivy Bridge ha le istruzioni di Haswell, la 7,5: cambiano solo porta e numeri dei messaggi.
        let name = match ver {
            7 => "-p=7p5".into(),
            12 => "-p=12p1".into(),
            13 => "-p=12p71".into(),
            _ => format!("-p={ver}"),
        };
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
            let i = read(*w, ver, false);
            let ours = text(&i);
            // Un messaggio dice anche il tipo del registro, che non conta.
            let l = if matches!(i.op, 49 | 51) { l.replace(":ud", "").replace(":uw", "").replace(":d", "") } else { l.clone() };
            assert_eq!(l, ours, "{w:032x}");
            seen.insert(ours.split(" (").next().unwrap().to_string() + ours.split_whitespace().last().unwrap().split(':').next_back().unwrap());
        }
        println!("generazione {ver}: {} istruzioni uguali, {} forme", words.len(), seen.len());
    }
}
