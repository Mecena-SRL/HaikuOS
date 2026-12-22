//! Traduttore Intel. I programmi tradotti girano in un piccolo simulatore dell'unità di esecuzione,
//! che legge le istruzioni dai bit, e devono dare gli stessi risultati dell'interprete `cpu`.
//! `come_iga` (a parte: vuole `iga64` di Intel) controlla che il disassemblatore ufficiale legga le
//! stesse istruzioni che legge il simulatore.
mod caso;

use caso::{Caso, Taste};
use haiku_gpu::eu::{emit, Chip, Kernel, HEAD};
use haiku_gpu::{cpu, kernels, resize, rgba32, BinOp, Error, Program, UnOp};

const SKL: Chip = Chip { ver: 9, mul32: true, threads: 56, lanes: 16 };
const CHIPS: [Chip; 4] = [SKL, Chip { mul32: false, threads: 42, ..SKL }, Chip { ver: 8, ..SKL }, Chip { ver: 11, mul32: false, ..SKL }];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ty {
    Ud,
    D,
    Uw,
    W,
    F,
    Hf,
}

impl Ty {
    fn of(code: u32, ver: u32) -> Ty {
        match (code, ver) {
            (0, _) => Ty::Ud,
            (1, _) => Ty::D,
            (2, _) => Ty::Uw,
            (3, _) => Ty::W,
            (7, 8 | 9) | (9, 11) => Ty::F,
            (10, 8 | 9) | (8, 11) => Ty::Hf,
            _ => panic!("tipo {code} sulla {ver}"),
        }
    }
    fn size(self) -> usize {
        if matches!(self, Ty::Uw | Ty::W | Ty::Hf) { 2 } else { 4 }
    }
    fn name(self) -> &'static str {
        ["ud", "d", "uw", "w", "f", "hf"][self as usize]
    }
}

#[derive(Clone, Copy, Debug)]
struct Arg {
    /// 0 speciale, 1 registro, 3 costante.
    file: u32,
    at: usize,
    ty: Ty,
    /// Passo tra le righe, larghezza, passo.
    v: usize,
    w: usize,
    h: usize,
    neg: bool,
    imm: u32,
}

/// Un'istruzione, letta dai bit.
struct Ins {
    op: u32,
    size: usize,
    high: bool,
    pred: bool,
    inv: bool,
    cond: u32,
    all: bool,
    acc: bool,
    switch: bool,
    eot: bool,
    d: Arg,
    s: Vec<Arg>,
    desc: u32,
    more: u32,
    jip: i32,
    uip: i32,
}

const NAMES: [(u32, &str, usize); 32] = [
    (1, "mov", 1), (2, "sel", 2), (4, "not", 1), (5, "and", 2), (6, "or", 2), (7, "xor", 2), (8, "shr", 2), (9, "shl", 2), (12, "asr", 2), (16, "cmp", 2), (23, "bfrev", 1), (34, "if", 0),
    (36, "else", 0), (37, "endif", 0), (39, "while", 0), (40, "break", 0), (41, "cont", 0), (48, "wait", 1), (49, "send", 0), (51, "sends", 0), (56, "math", 1), (64, "add", 2), (65, "mul", 2),
    (68, "rndu", 1), (69, "rndd", 1), (70, "rnde", 1), (71, "rndz", 1), (73, "mach", 2), (74, "lzd", 1), (76, "fbl", 1), (77, "cbit", 1), (91, "mad", 3),
];

fn read(w: u128, ver: u32) -> Ins {
    let b = |lo: u32, n: u32| (w >> lo) as u32 & ((1u64 << n) - 1) as u32;
    let op = b(0, 7);
    let Some(&(_, _, count)) = NAMES.iter().find(|n| n.0 == op) else { panic!("istruzione {op}: {w:032x}") };
    let mut i = Ins {
        op,
        size: 1 << b(21, 3),
        high: b(12, 2) == 1,
        pred: b(16, 4) == 1,
        inv: b(20, 1) == 1,
        cond: b(24, 4),
        all: b(34, 1) == 1,
        acc: b(28, 1) == 1,
        switch: b(14, 2) == 2,
        eot: false,
        d: Arg { file: 0, at: 0, ty: Ty::Ud, v: 0, w: 1, h: 1, neg: false, imm: 0 },
        s: vec![],
        desc: 0,
        more: 0,
        jip: b(96, 32) as i32 / 16,
        uip: b(64, 32) as i32 / 16,
    };
    assert!(b(9, 3) == 0 && b(13, 1) == 0 && b(29, 3) == 0 && b(32, 2) == 0 && b(16, 4) < 2, "bit che non si usano: {w:032x}");
    assert_eq!(b(8, 1) == 1, op == 91 && ver != 11);
    let reg = |file, at, ty| Arg { file, at, ty, v: 8, w: 8, h: 1, neg: false, imm: 0 };
    let nr = |lo: u32| b(lo, 8) as usize * 32;
    match op {
        34 | 36 | 40 | 41 => assert_eq!((b(35, 12), b(48, 16)), (0b0001_11_0000_00, 0x2000)),
        37 | 39 => assert_eq!((b(35, 12), b(48, 16), b(64, 32)), (0, 0x2000, 0x0e00_0000)),
        49 => {
            i.d = reg(b(35, 2), nr(53), Ty::of(b(37, 4), ver));
            i.s = vec![reg(b(41, 2), nr(69), Ty::Ud)];
            assert_eq!((b(41, 2), b(89, 2), b(48, 5), b(61, 3), b(64, 5), b(77, 12)), (1, 3, 0, 0, 0, 0));
            (i.desc, i.eot) = (b(96, 31), b(127, 1) == 1);
        }
        51 => {
            assert!(ver != 8 && b(35, 2) & 2 == 2);
            i.d = reg(b(35, 1), nr(53), Ty::of(b(37, 4), ver));
            i.s = vec![reg(1, nr(69), Ty::Ud), reg(1, nr(44), Ty::Ud)];
            i.more = b(64, 4);
            assert_eq!((b(52, 1), b(61, 3), b(68, 1), b(77, 19)), (0, 0, 0, 0));
            (i.desc, i.eot) = (b(96, 31), b(127, 1) == 1);
        }
        91 if ver == 11 => {
            assert_eq!((b(35, 11), b(46, 3), b(49, 7)), (1, 1, 0));
            i.d = reg(1, nr(56), Ty::F);
            let src = |lo: u32, h: u32| {
                assert_eq!(b(lo, 3), 1);
                let vec = b(h, 2) == 1;
                Arg { v: if vec { 8 } else { 0 }, w: if vec { 8 } else { 1 }, h: vec as usize, ..reg(1, b(h + 2, 13) as usize, Ty::F) }
            };
            i.s = vec![src(64, 69), src(85, 90), src(106, 111)];
            assert!([(67, 69), (88, 90)].iter().all(|(v, h)| b(*v, 2) == 3 * b(*h, 2)));
        }
        91 => {
            assert_eq!((b(35, 14), b(49, 7)), (0, 0xf));
            i.d = reg(1, nr(56), Ty::F);
            for k in 0..3 {
                let lo = 64 + 21 * k;
                let vec = b(lo, 1) == 0;
                assert!(b(lo + 1, 8) == if vec { 0xe4 } else { 0 } && b(lo + 20, 1) == 0);
                i.s.push(Arg { v: if vec { 8 } else { 0 }, w: if vec { 8 } else { 1 }, h: vec as usize, ..reg(1, nr(lo + 12) + b(lo + 9, 3) as usize * 4, Ty::F) });
            }
        }
        _ => {
            i.d = Arg { h: 1 << b(61, 2) >> 1, ..reg(b(35, 2), b(48, 13) as usize, Ty::of(b(37, 4), ver)) };
            assert_eq!(b(63, 1), 0);
            let two = op == 56 && matches!(i.cond, 9 | 12);
            for (file, at) in [(41, 64), (89, 96)].into_iter().take(count + two as usize) {
                let mut a = reg(b(file, 2), b(at, 13) as usize, Ty::of(b(file + 2, 4), ver));
                if a.file == 3 {
                    a.imm = b(96, 32);
                } else {
                    assert!(b(at + 13, 1) == 0 && b(at + 15, 1) == 0);
                    (a.neg, a.h, a.w, a.v) = (b(at + 14, 1) == 1, 1 << b(at + 16, 2) >> 1, 1 << b(at + 18, 3), 1 << b(at + 21, 4) >> 1);
                }
                i.s.push(a);
            }
            // Una costante sola, e nell'ultimo posto.
            assert!(i.s.iter().rev().skip(1).all(|a| a.file != 3) && (op != 56 || i.s.iter().all(|a| a.file != 3)), "{w:032x} {op} {:?}", i.s);
        }
    }
    i
}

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
    if i.op == 56 {
        t += ["", ".inv", ".log", ".exp", ".sqt", ".rsqt", "", "", "", ".fdiv", "", "", ".iqot"][i.cond as usize];
    }
    if i.op != 48 {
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
        49 | 51 => {
            // Il tipo di un messaggio non conta.
            t += &format!(" {}", name(&i.d, false));
            for a in &i.s {
                t += &format!(" {}", name(a, false));
            }
            t += &format!(" {:#X} 0x{:08X}", i.cond | i.more << 6 | (i.eot as u32) << 5, i.desc).replace("0X", "0x");
        }
        _ => {
            if matches!(i.op, 2 | 16) && i.cond > 0 {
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
                    _ if i.op == 91 && k == 2 => format!(" {}<{}>:{ty}", name(a, true), a.h),
                    _ if i.op == 91 => format!(" {}<{};{}>:{ty}", name(a, true), if ver == 11 || a.h == 0 { a.v } else { 2 }, a.h),
                    _ => format!(" {}{}<{};{},{}>:{ty}", if a.neg { "-" } else { "" }, name(a, true), a.v, a.w, a.h),
                };
            }
        }
    }
    let more: Vec<&str> = [(i.acc, "AccWrEn"), (i.switch, "Switch"), (i.eot, "EOT")].iter().filter(|m| m.0).map(|m| m.1).collect();
    if more.is_empty() { t } else { t + &format!(" {{{}}}", more.join(",")) }
}

#[derive(Clone, Copy)]
enum V {
    I(i128),
    F(f32),
}

struct Thread {
    r: Vec<u8>,
    acc: [i128; 8],
    flag: [bool; 16],
    /// Dove riprende ogni corsia; `usize::MAX` se non è mai partita.
    pc: [usize; 16],
    ip: usize,
}

/// La memoria che vede un gruppo: buffer e memoria del blocco.
struct Ram<'a> {
    bufs: &'a mut [Vec<u32>],
    slm: Vec<u32>,
}

impl Ram<'_> {
    fn word(&mut self, table: u32, at: u32) -> Option<&mut u32> {
        assert_eq!(at % 4, 0);
        let m = if table == 0xfe { &mut self.slm } else { &mut self.bufs[table as usize] };
        assert!(table != 0xfe || (at as usize) < m.len() * 4, "fuori dalla memoria del blocco");
        m.get_mut(at as usize / 4)
    }
}

impl Thread {
    fn u32(&self, at: usize) -> u32 {
        u32::from_le_bytes(self.r[at..at + 4].try_into().unwrap())
    }

    fn get(&self, a: &Arg, n: usize) -> V {
        let at = a.at + (n / a.w * a.v + n % a.w * a.h) * a.ty.size();
        let bits = match a.file {
            3 => a.imm,
            1 if a.ty.size() == 2 => u16::from_le_bytes(self.r[at..at + 2].try_into().unwrap()) as u32,
            1 => self.u32(at),
            _ => 0,
        };
        let sign = if a.neg { -1 } else { 1 };
        match a.ty {
            Ty::Ud => V::I(bits as i128 * sign),
            Ty::D => V::I(bits as i32 as i128 * sign),
            Ty::Uw => V::I((bits & 0xffff) as i128 * sign),
            Ty::W => V::I(bits as i16 as i128 * sign),
            Ty::F => V::F(f32::from_bits(bits ^ (a.neg as u32) << 31)),
            Ty::Hf => V::F(f32::from_bits(UnOp::HToF.eval(bits))),
        }
    }

    fn put(&mut self, d: &Arg, n: usize, v: V) {
        let bits = match (v, d.ty) {
            (V::I(v), Ty::F) => (v as f32).to_bits(),
            (V::I(v), _) => v as u32,
            (V::F(f), Ty::D) => f as i32 as u32,
            (V::F(f), Ty::Ud) => f as u32,
            (V::F(f), Ty::F) => f.to_bits(),
            // Il segno e il resto di un NaN passano, come fa la scheda.
            (V::F(f), Ty::Hf) if f.is_nan() => f.to_bits() >> 16 & 0x8000 | 0x7e00 | f.to_bits() >> 13 & 0x1ff,
            (V::F(f), Ty::Hf) => UnOp::FToH.eval(f.to_bits()),
            _ => panic!("conversione"),
        };
        if d.file == 1 {
            let at = d.at + n * d.h * d.ty.size();
            assert!(at >= 32, "r0 non si tocca");
            self.r[at..at + d.ty.size()].copy_from_slice(&bits.to_le_bytes()[..d.ty.size()]);
        }
    }

    /// Le corsie accese vanno avanti; se nessuna è alla prossima istruzione si salta a `to`.
    fn go(&mut self, to: usize) {
        let next = if self.pc.contains(&(self.ip + 1)) { self.ip + 1 } else { to };
        // Nessuno deve restare indietro, ad aspettare un'istruzione già passata.
        assert!(next <= self.ip || !self.pc.iter().any(|p| (self.ip + 1..next).contains(p)), "corsia persa a {}", self.ip);
        self.ip = next;
    }

    /// Va avanti fino a una barriera (vero) o alla fine.
    fn run(&mut self, code: &[Ins], m: &mut Ram) -> bool {
        let mut cr0 = false;
        for _ in 0..200_000 {
            let i = &code[self.ip];
            let ip = self.ip;
            let on: [bool; 16] = core::array::from_fn(|l| self.pc[l] == ip);
            let rel = |j: i32| (ip as i32 + j) as usize;
            let yes: [bool; 16] = core::array::from_fn(|l| !i.pred || self.flag[l] != i.inv);
            match i.op {
                34 => {
                    (0..16).filter(|l| on[*l]).for_each(|l| self.pc[l] = if yes[l] { ip + 1 } else { rel(i.jip) });
                    self.go(rel(i.jip));
                    continue;
                }
                36 => {
                    assert_eq!(i.jip, i.uip);
                    (0..16).filter(|l| on[*l]).for_each(|l| self.pc[l] = rel(i.uip));
                    self.go(rel(i.jip));
                    continue;
                }
                37 => {
                    (0..16).filter(|l| on[*l]).for_each(|l| self.pc[l] = ip + 1);
                    self.go(rel(i.jip));
                    continue;
                }
                40 | 41 => {
                    assert_eq!(code[rel(i.uip)].op, 39);
                    let out = rel(i.uip) + (i.op == 40) as usize;
                    (0..16).filter(|l| on[*l]).for_each(|l| self.pc[l] = if yes[l] { out } else { ip + 1 });
                    self.go(rel(i.jip));
                    continue;
                }
                39 => {
                    (0..16).filter(|l| on[*l]).for_each(|l| self.pc[l] = rel(i.jip));
                    self.ip = if on.contains(&true) { rel(i.jip) } else { ip + 1 };
                    continue;
                }
                _ => {}
            }
            assert!(i.high as usize * 8 + i.size <= 16);
            // Quali corsie scrivono: tutte, o le accese dove il segno vuole.
            let lane = |n: usize| n + i.high as usize * 8;
            let live = |n: usize| i.all || on[lane(n)] && (i.op == 2 || yes[lane(n)]);
            match i.op {
                48 => {}
                49 | 51 => {
                    if self.send(i, &live, m) {
                        assert!(self.pc.iter().all(|p| *p == ip || *p == usize::MAX), "fine con corsie altrove");
                        assert!(cr0 || self.ip > 0);
                        return false;
                    }
                }
                // Un'istruzione su due registri va in due tempi: la seconda metà legge dopo che la
                // prima ha scritto.
                _ => {
                    for part in (0..i.size).step_by(8) {
                        let lanes: Vec<usize> = (part..i.size.min(part + 8)).filter(|n| live(*n)).collect();
                        let new: Vec<V> = lanes.iter().map(|&n| self.alu(i, n, yes[lane(n)])).collect();
                        for (&n, v) in lanes.iter().zip(new) {
                            if i.d.file == 0 && i.d.at == 0x20 * 32 {
                                let V::I(v) = v else { panic!() };
                                self.acc[n] = v;
                            } else {
                                cr0 |= i.d.file == 0 && i.d.at == 0x80 * 32;
                                // Un confronto riempie di uno o di zero tutti i bit, qualunque sia il tipo.
                                let d = Arg { ty: if i.op == 16 { Ty::D } else { i.d.ty }, ..i.d };
                                self.put(&d, n, v);
                            }
                            if i.op == 16 {
                                self.flag[lane(n)] = matches!(v, V::I(-1));
                            }
                        }
                    }
                }
            }
            (0..16).filter(|l| on[*l]).for_each(|l| self.pc[l] = ip + 1);
            self.ip += 1;
            if i.op == 48 {
                return true;
            }
        }
        panic!("troppi passi");
    }

    fn alu(&mut self, i: &Ins, n: usize, yes: bool) -> V {
        use V::{F, I};
        let s: Vec<V> = i.s.iter().map(|a| self.get(a, n)).collect();
        let bits = |k: usize| match s[k] {
            I(v) => v as u32,
            F(f) => f.to_bits(),
        };
        let int = |k: usize| if let I(v) = s[k] { v } else { panic!("ci voleva un intero") };
        let float = |b: u32| F(f32::from_bits(b));
        // Vero, falso, o c'è un NaN.
        let compare = || match (s[0], s[1]) {
            (I(a), I(b)) => Some(a.cmp(&b)),
            (F(a), F(b)) => a.partial_cmp(&b),
            _ => panic!("tipi diversi"),
        };
        match (i.op, s[0]) {
            (1, v) => v,
            (2, _) if i.pred => s[!yes as usize],
            (2, _) => {
                let nan = |k: usize| matches!(s[k], F(f) if f.is_nan());
                let first = match i.cond {
                    5 => compare().is_some_and(|o| o.is_lt()),
                    4 => compare().is_some_and(|o| o.is_ge()),
                    c => panic!("sel {c}"),
                };
                s[!(first || nan(1) && !nan(0)) as usize]
            }
            (4, _) => I(!bits(0) as i128),
            (5, _) => I((bits(0) & bits(1)) as i128),
            (6, _) => I((bits(0) | bits(1)) as i128),
            (7, _) => I((bits(0) ^ bits(1)) as i128),
            (8, _) => I((bits(0) >> (bits(1) & 31)) as i128),
            (9, _) => I((bits(0) << (bits(1) & 31)) as i128),
            (12, _) => I((bits(0) as i32 >> (bits(1) & 31)) as i128),
            (16, _) => {
                let o = compare();
                I(-(match i.cond {
                    1 => o.is_some_and(|o| o.is_eq()),
                    2 => o.is_none_or(|o| o.is_ne()),
                    3 => o.is_some_and(|o| o.is_gt()),
                    4 => o.is_some_and(|o| o.is_ge()),
                    5 => o.is_some_and(|o| o.is_lt()),
                    6 => o.is_some_and(|o| o.is_le()),
                    c => panic!("cmp {c}"),
                } as i128))
            }
            (23, _) => I(bits(0).reverse_bits() as i128),
            (74, _) => I(bits(0).leading_zeros() as i128),
            (76, _) => I(UnOp::Lsb.eval(bits(0)) as i128),
            (77, _) => I(bits(0).count_ones() as i128),
            (64, I(a)) => I(a + int(1)),
            (64, F(a)) => if let F(b) = s[1] { F(a + b) } else { panic!() },
            (65, F(a)) => if let F(b) = s[1] { F(a * b) } else { panic!() },
            (65, I(a)) => I(a * int(1)),
            (73, I(a)) => {
                // La metà alta del secondo, sommata a ciò che l'accumulatore ha già.
                assert!(i.acc && i.size == 8);
                self.acc[n] += (a * (int(1) >> 16)) << 16;
                I(self.acc[n] >> 32)
            }
            (68, _) => float(UnOp::FCeil.eval(bits(0))),
            (69, _) => float(UnOp::FFloor.eval(bits(0))),
            (70, _) => float(UnOp::FRound.eval(bits(0))),
            (71, _) => float(UnOp::FTrunc.eval(bits(0))),
            (91, F(c)) => if let (F(a), F(b)) = (s[1], s[2]) { F(a * b + c) } else { panic!() },
            (56, _) => match i.cond {
                1 => float(UnOp::FRcp.eval(bits(0))),
                2 => float(UnOp::FLog2.eval(bits(0))),
                3 => float(UnOp::FExp2.eval(bits(0))),
                4 => float(UnOp::FSqrt.eval(bits(0))),
                5 => float(UnOp::FRsq.eval(bits(0))),
                9 => float(BinOp::FDiv.eval(bits(0), bits(1))),
                // Per zero la scheda fa a modo suo.
                12 => {
                    assert!(i.size == 8);
                    I(bits(0).checked_div(bits(1)).unwrap_or(0x1234) as i128)
                }
                c => panic!("math {c}"),
            },
            (o, _) => panic!("istruzione {o}"),
        }
    }

    /// Un messaggio; vero se è la fine del thread.
    fn send(&mut self, i: &Ins, live: &dyn Fn(usize) -> bool, m: &mut Ram) -> bool {
        let (kind, how, table) = (i.desc >> 14 & 0x1f, i.desc >> 8 & 0x3f, i.desc & 0xff);
        let (send, back) = (i.desc >> 25 & 15, i.desc >> 20 & 0x1f);
        let regs = i.size as u32 / 8;
        match i.cond {
            7 => {
                assert!(i.eot && i.all && i.desc == 0x0200_0010 && i.s[0].at >= 112 * 32);
                assert_eq!(self.r[i.s[0].at..i.s[0].at + 32], self.r[..32]);
                return true;
            }
            3 => assert_eq!(self.u32(i.s[0].at + 8), self.u32(8) & 0x8f00_0000 & self.u32(8)),
            10 => assert!(i.desc & !0xff == 0x0219_e000 && i.size == 8 && i.s[0].at == 0 && i.all),
            12 => {
                assert!(!i.all && (i.size == 16 || i.size == 8));
                let split = i.op == 51;
                let data = if split { i.s[1].at } else { i.s[0].at + 4 * i.size };
                let words = if split { i.more } else { send - regs } / regs;
                assert_eq!(if split { send } else { send - words * regs }, regs);
                let (from, to) = (i.s[0].at..i.s[0].at + 4 * i.size, data..data + words as usize * 4 * i.size);
                assert!(!split || from.end <= to.start || to.end <= from.start, "i pacchi si toccano");
                let mut old = vec![];
                for n in 0..i.size {
                    let at = self.u32(i.s[0].at + 4 * n);
                    let v = |k: usize| self.u32(data + 4 * (n + k * i.size));
                    if !live(n) {
                        continue;
                    }
                    match kind {
                        1 | 9 => assert_eq!(how, if i.size == 16 { 0x1e } else { 0x2e }),
                        _ => assert_eq!(how >> 4, if i.size == 16 { 2 } else { 3 }),
                    }
                    let (word, spare) = (m.word(table, at), &mut 0);
                    let w = word.unwrap_or(spare);
                    old.push((n, *w));
                    match kind {
                        1 => assert_eq!((words, back), (0, regs)),
                        9 => {
                            assert_eq!((words, back), (1, 0));
                            *w = v(0);
                        }
                        2 => {
                            assert_eq!((words, back), (1 + (how & 15 == 14) as u32, regs));
                            let o = *w;
                            *w = match how & 15 {
                                1 => o & v(0),
                                2 => o | v(0),
                                3 => o ^ v(0),
                                4 => v(0),
                                7 => o.wrapping_add(v(0)),
                                10 => (o as i32).max(v(0) as i32) as u32,
                                11 => (o as i32).min(v(0) as i32) as u32,
                                12 => o.max(v(0)),
                                13 => o.min(v(0)),
                                14 => if o == v(0) { v(1) } else { o },
                                k => panic!("atomica {k}"),
                            };
                        }
                        k => panic!("messaggio {k}"),
                    }
                }
                if back > 0 {
                    for (n, v) in old {
                        self.put(&i.d, n, V::I(v as i128));
                    }
                } else {
                    assert_eq!((i.d.file, i.d.at), (0, 0));
                }
            }
            u => panic!("unità {u}"),
        }
        assert!(!i.eot);
        false
    }
}

/// Un lancio come lo farà il driver: gruppi larghi `width`, l'ultimo con le corsie che restano.
fn launch(k: &Kernel, ver: u32, block: u32, params: &[u32], bufs: &mut [Vec<u32>], first: u32, threads: u32) {
    let code: Vec<Ins> = k.code.iter().map(|w| read(*w, ver)).collect();
    let threads = threads.next_multiple_of(block);
    for group in 0..threads.div_ceil(k.width) {
        let mut m = Ram { bufs, slm: vec![0xbad0_bad0; k.slm as usize / 4] };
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
                let pc = core::array::from_fn(|l| if (l as u32) < k.lanes && t * k.lanes + (l as u32) < width { 0 } else { usize::MAX });
                Thread { r, acc: [0; 8], flag: [group % 2 == 0; 16], pc, ip: 0 }
            })
            .collect();
        loop {
            let wait: Vec<bool> = all.iter_mut().map(|t| t.run(&code, &mut m)).collect();
            assert!(wait.iter().all(|w| *w == wait[0]), "una barriera senza tutti");
            if !wait[0] {
                break;
            }
        }
    }
}

const TASTES: [Taste; 3] = [
    Taste { wild: true, loose: true, group: false, rows: false },
    Taste { wild: true, loose: true, group: true, rows: false },
    Taste { wild: true, loose: true, group: false, rows: true },
];

fn cases(n: u64) -> impl Iterator<Item = (u64, Chip, Caso)> {
    let n = std::env::var("SEMI").ok().and_then(|s| s.parse().ok()).unwrap_or(n);
    // Una su cinque a 8 corsie, come i programmi che non stanno nei registri.
    (0..n).map(|s| (s, Chip { lanes: if s % 5 == 4 { 8 } else { 16 }, ..CHIPS[s as usize / 3 % 4] }, caso::caso(s, TASTES[s as usize % 3])))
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
    see("copiare", &made(kernels::copy_rect));
    see("sommare", &made(kernels::splitmix_sum));
    see("mescolare", &rgba32::program());
    see("ingrandire", &resize::program());
}

/// `iga64` sta nel pacchetto `intel-gpu-tools`/`iga64`: `cargo test --test eu -- --ignored come_iga`.
#[test]
#[ignore]
fn come_iga() {
    let dir = std::env::temp_dir();
    for ver in [9, 11, 8] {
        let mut words = vec![];
        for (_, chip, c) in cases(400) {
            if let (true, Ok(k)) = (chip.ver == ver, emit(c.p.code().unwrap(), chip)) {
                words.extend(k.code);
            }
        }
        let file = dir.join(format!("eu{ver}.krn"));
        std::fs::write(&file, words.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>()).unwrap();
        let out = std::process::Command::new("iga64").args([&format!("-p={ver}"), "-d", "-n", "-Xprint-hex-floats"]).arg(&file).output().unwrap();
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
