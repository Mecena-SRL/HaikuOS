//! Simulatore dell'unità di esecuzione Intel (7ª, 8ª, 9ª, 11ª e 12ª generazione, e la 12,5, che qui è
//! la 13): legge le istruzioni dai bit e le esegue corsia per corsia. Le regole che la scheda non
//! perdona fermano la prova.
//!
//! La 7ª azzera i float piccolissimi; qui restano, come nell'interprete, e il programma non deve
//! provare a tenerli (`CR0`).
//!
//! Della 12ª fa il caso peggiore (`Late`): messaggi e conti lenti finiscono solo quando il programma
//! li aspetta, e un thread appaiato può attraversare a corsie spente i pezzi che altrimenti salterebbe.
//! Alla 12,5 anche ognuna delle due file, i conti tra float e quelli tra interi, non sa dell'altra.
#![allow(dead_code)]
use haiku_gpu::{BinOp, UnOp};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ty {
    Ud,
    D,
    Uw,
    W,
    F,
    Hf,
}

impl Ty {
    pub fn of(code: u32, ver: u32) -> Ty {
        match (code, ver) {
            (2, 12..) => Ty::Ud,
            (6, 12..) => Ty::D,
            (1, 12..) => Ty::Uw,
            (5, 12..) => Ty::W,
            (10, 12..) => Ty::F,
            (9, 12..) => Ty::Hf,
            (_, 12..) => panic!("tipo {code}"),
            (0, _) => Ty::Ud,
            (1, _) => Ty::D,
            (2, _) => Ty::Uw,
            (3, _) => Ty::W,
            (7, 7..=9) | (9, 11) => Ty::F,
            (10, 8 | 9) | (8, 11) => Ty::Hf,
            _ => panic!("tipo {code} sulla {ver}"),
        }
    }
    pub fn size(self) -> usize {
        if matches!(self, Ty::Uw | Ty::W | Ty::Hf) { 2 } else { 4 }
    }
    fn real(self) -> bool {
        matches!(self, Ty::F | Ty::Hf)
    }
    pub fn name(self) -> &'static str {
        ["ud", "d", "uw", "w", "f", "hf"][self as usize]
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Arg {
    /// 0 speciale, 1 registro, 3 costante.
    pub file: u32,
    pub at: usize,
    pub ty: Ty,
    /// Passo tra le righe, larghezza, passo.
    pub v: usize,
    pub w: usize,
    pub h: usize,
    /// 1: senza segno; 2: cambiato di segno.
    pub sign: u32,
    pub imm: u32,
}

/// Un'istruzione, letta dai bit.
pub struct Ins {
    pub op: u32,
    pub size: usize,
    pub high: bool,
    pub pred: bool,
    pub inv: bool,
    pub cond: u32,
    pub all: bool,
    pub acc: bool,
    pub switch: bool,
    pub eot: bool,
    pub d: Arg,
    pub s: Vec<Arg>,
    /// Di un messaggio: che cosa chiede, quanti registri ha il secondo pacco, e la riga della tabella
    /// (la 12,5).
    pub desc: u32,
    pub more: u32,
    pub row: u32,
    pub jip: i32,
    pub uip: i32,
    /// Che cosa aspetta, e il suo gettone (la 12ª).
    pub wait: u32,
    pub ver: u32,
    /// Ivy Bridge.
    pub ivy: bool,
}

/// Le istruzioni che ha solo la 12ª hanno qui il numero di prima, o uno inventato.
pub const SYNC: u32 = 128;
pub const NOP: u32 = 126;

pub const NAMES: [(u32, &str, usize); 37] = [
    (SYNC, "sync", 0), (NOP, "nop", 0), (18, "csel", 3), (19, "f32to16", 1), (20, "f16to32", 1),
    (1, "mov", 1), (2, "sel", 2), (4, "not", 1), (5, "and", 2), (6, "or", 2), (7, "xor", 2), (8, "shr", 2), (9, "shl", 2), (12, "asr", 2), (16, "cmp", 2), (23, "bfrev", 1), (34, "if", 0),
    (36, "else", 0), (37, "endif", 0), (39, "while", 0), (40, "break", 0), (41, "cont", 0), (48, "wait", 1), (49, "send", 0), (51, "sends", 0), (56, "math", 1), (64, "add", 2), (65, "mul", 2),
    (68, "rndu", 1), (69, "rndd", 1), (70, "rnde", 1), (71, "rndz", 1), (73, "mach", 2), (74, "lzd", 1), (76, "fbl", 1), (77, "cbit", 1), (91, "mad", 3),
];

/// Una costante: a 16 bit la scheda la vuole uguale nelle due metà della parola.
fn constant(v: u32, ty: Ty) -> u32 {
    assert!(ty.size() == 4 || v >> 16 == v & 0xffff, "costante a 16 bit scritta una volta sola: {v:#x}");
    if ty.size() == 4 { v } else { v & 0xffff }
}

/// La forma della 12ª.
fn read12(w: u128, ver: u32) -> Ins {
    let b = |lo: u32, n: u32| (w >> lo) as u32 & ((1u64 << n) - 1) as u32;
    let op = match b(0, 7) {
        1 => SYNC,
        96 => NOP,
        o @ 97..=123 => o - 96,
        o => o,
    };
    let Some(&(_, _, count)) = NAMES.iter().find(|n| n.0 == op && ![19, 20, 48, 51].contains(&op)) else { panic!("istruzione {op}: {w:032x}") };
    let place = |lo: u32, ty: Ty| Arg { file: b(lo, 1), at: b(lo + 1, 13) as usize, ty, v: 8, w: 8, h: 1, sign: 0, imm: 0 };
    let mut i = Ins {
        op,
        size: 1 << b(16, 3),
        high: b(19, 3) == 2,
        pred: b(24, 4) == 1,
        inv: b(28, 1) == 1,
        cond: b(92, 4),
        all: b(31, 1) == 1,
        acc: b(33, 1) == 1,
        switch: false,
        eot: false,
        d: place(50, Ty::Ud),
        s: vec![],
        desc: 0,
        more: 0,
        row: 0,
        jip: b(96, 32) as i32 / 16,
        uip: b(64, 32) as i32 / 16,
        wait: b(8, 8),
        ver,
        ivy: false,
    };
    assert!(b(7, 1) == 0 && b(19, 3) & 5 == 0 && b(22, 2) == 0 && b(24, 4) < 2 && b(29, 2) == 0 && b(32, 1) == 0, "bit che non si usano: {w:032x}");
    match op {
        NOP => assert_eq!(w, 96),
        SYNC => assert!(i.all && i.size == 1 && b(33, 59) == 1 << 15 && b(96, 32) == 0 && [0, 2, 3, 14].contains(&i.cond), "{w:032x}"),
        34 | 36 | 40 | 41 => assert!(b(33, 31) == 3 << 13 && (i.wait == 0 || ver > 12 && i.pred && (0x11..0x18).contains(&i.wait))),
        37 | 39 => assert_eq!((b(33, 31), b(64, 32), i.wait), (1 << 13, 0, 0)),
        49 => {
            (i.eot, i.acc) = (b(34, 1) == 1, false);
            i.desc = b(81, 11) | b(113, 9) << 11 | b(51, 5) << 20 | b(67, 5) << 25 | b(122, 1) << 30;
            i.more = b(99, 5);
            i.row = b(64, 2) | b(96, 2) << 2;
            i.d.at &= !31;
            i.s = [66, 98].map(|lo| Arg { at: place(lo, Ty::Ud).at & !31, ..place(lo, Ty::Ud) }).to_vec();
            assert_eq!((b(33, 1), b(35, 15), b(80, 1), b(112, 1), b(123, 5)), (0, 0, 0, 0, 0));
            assert!(ver > 12 || i.row == 0 && b(122, 1) == 0);
            // Il secondo pacco c'è solo se ha registri.
            assert_eq!(i.s[1].file == 1, i.more > 0);
            i.s.truncate(1 + (i.more > 0) as usize);
        }
        18 => {
            // Una forma sola: r1 riscritto com'è.
            assert_eq!((w & !(0xff << 8), ver), (0x0105_0105_1d05_0105_0104_0d50_8002_0072, 12));
            i.d.ty = Ty::W;
            i.s = [66, 98, 114].map(|lo| place(lo, Ty::W)).to_vec();
        }
        91 => {
            assert_eq!((b(33, 2), b(36, 4), b(40, 3), b(44, 6), b(80, 3), b(84, 7)), (0, 10, 2, 0, 2, 2 << 4));
            i.d.ty = Ty::F;
            let src = |lo: u32, far: Option<u32>| {
                let vec = b(lo, 2) == 1;
                assert!(b(lo, 2) < 2 && far.is_none_or(|f| b(f, 1) == vec as u32 && b(f + 8, 1) == vec as u32));
                Arg { v: if vec { 8 } else { 0 }, w: if vec { 8 } else { 1 }, h: vec as usize, ..place(lo + 2, Ty::F) }
            };
            i.s = vec![src(64, Some(35)), src(96, Some(83)), src(112, None)];
        }
        _ => {
            i.d.ty = Ty::of(b(36, 4), 12);
            i.d.h = 1 << b(48, 2) >> 1;
            assert!(i.d.h > 0 && b(34, 2) == 0);
            let two = op == 56 && matches!(i.cond, 9 | 12);
            for (kind, fixed, sign, at) in [(40, 46, 44, 64), (88, 47, 120, 96)].into_iter().take(count + two as usize) {
                let mut a = place(at + 2, Ty::of(b(kind, 4), 12));
                if b(fixed, 1) == 1 {
                    a = Arg { file: 3, imm: constant(b(96, 32), a.ty), ..a };
                } else {
                    assert_eq!(b(at + 16, 1), 0);
                    (a.sign, a.h, a.w, a.v) = (b(sign, 2), 1 << b(at, 2) >> 1, 1 << b(at + 17, 3), 1 << b(at + 20, 4) >> 1);
                }
                i.s.push(a);
            }
            assert!(i.s.iter().rev().skip(1).all(|a| a.file != 3) && (op != 56 || i.s.iter().all(|a| a.file != 3)), "{w:032x} {op} {:?}", i.s);
        }
    }
    i
}

/// Un'istruzione della 7ª, coi campi dove li ha l'8ª: anche le corsie spente, poi provenienza e tipo dei
/// tre operandi.
fn from7(w: u128) -> u128 {
    let f = |from: u32, n: u32, to: u32| (w >> from & ((1 << n) - 1)) << to;
    assert!(f(10, 2, 0) == 0 && f(47, 1, 0) == 0 && f(89, 7, 0) == 0, "bit che non si usano: {w:032x}");
    w & !(1 << 9 | 0x7fff << 32 | 0x7f << 89) | f(9, 1, 34) | f(32, 5, 35) | f(37, 5, 41) | f(42, 5, 89)
}

pub fn read(w: u128, ver: u32, ivy: bool) -> Ins {
    if ver >= 12 {
        return read12(w, ver);
    }
    let (op, old) = ((w & 0x7f) as u32, ver == 7);
    let jump = matches!(op, 34 | 36 | 37 | 39..=41);
    let w = if old && !jump && op != 91 { from7(w) } else { w };
    let b = |lo: u32, n: u32| (w >> lo) as u32 & ((1u64 << n) - 1) as u32;
    let Some(&(_, _, count)) = NAMES.iter().find(|n| n.0 == op) else { panic!("istruzione {op}: {w:032x}") };
    let mut i = Ins {
        op,
        size: 1 << b(21, 3),
        high: b(12, 2) == 1,
        pred: b(16, 4) == 1,
        inv: b(20, 1) == 1,
        cond: b(24, 4),
        all: b(34, 1) == 1 && !(old && jump),
        acc: b(28, 1) == 1,
        switch: b(14, 2) == 2,
        eot: false,
        d: Arg { file: 0, at: 0, ty: Ty::Ud, v: 0, w: 1, h: 1, sign: 0, imm: 0 },
        s: vec![],
        desc: 0,
        more: 0,
        row: 0,
        jip: b(96, 32) as i32 / 16,
        uip: b(64, 32) as i32 / 16,
        wait: 0,
        ver,
        ivy,
    };
    assert!(b(9, 3) == 0 && b(13, 1) == 0 && b(29, 3) == 0 && b(32, 2) == 0 && b(16, 4) < 2, "bit che non si usano: {w:032x}");
    assert_eq!(b(8, 1) == 1, op == 91 && ver != 11);
    let reg = |file, at, ty| Arg { file, at, ty, v: 8, w: 8, h: 1, sign: 0, imm: 0 };
    let nr = |lo: u32| b(lo, 8) as usize * 32;
    match op {
        _ if old && jump => {
            // Distanze da 16 bit, a passi di mezza istruzione; `else` ne ha una sola.
            assert!(b(96, 32) & 0x1_0001 == 0 && (!matches!(op, 36 | 37 | 39) || b(112, 16) == 0));
            i.jip = b(96, 16) as i16 as i32 / 2;
            i.uip = if op == 36 { i.jip } else { b(112, 16) as i16 as i32 / 2 };
            let shape = match op {
                34 => 0x2000_3c84,
                40 => 0x8d_0000_2000_1c84,
                41 => 0x60_1400_3400_1c00,
                _ => 0x8d_0000_2000_3c84,
            };
            assert_eq!((w >> 32) as u64, shape);
        }
        34 | 36 | 40 | 41 => assert_eq!((b(35, 12), b(48, 16)), (0b0001_11_0000_00, 0x2000)),
        37 | 39 => assert_eq!((b(35, 12), b(48, 16), b(64, 32)), (0, 0x2000, 0x0e00_0000)),
        49 => {
            i.d = reg(b(35, 2), nr(53), Ty::Ud);
            i.s = vec![reg(b(41, 2), nr(69), Ty::Ud)];
            assert_eq!((b(41, 5), b(89, 5), b(48, 5), b(64, 5)), (1, 3, 0, 0));
            assert_eq!((b(37, 4), b(61, 3), b(77, 12)), if old { (2, 1, 0x8d << 3) } else { (0, 0, 0) });
            assert!(!old || i.size >= 8);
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
            assert_eq!((b(34, 15), b(49, 7)), (0, 0xf));
            assert!(!ivy || i.size == 8, "Ivy Bridge non ne fa 16 insieme");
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
                    a.imm = constant(b(96, 32), a.ty);
                } else {
                    assert_eq!(b(at + 15, 1), 0);
                    (a.sign, a.h, a.w, a.v) = (b(at + 13, 2), 1 << b(at + 16, 2) >> 1, 1 << b(at + 18, 3), 1 << b(at + 21, 4) >> 1);
                }
                i.s.push(a);
            }
            // Una costante sola, e nell'ultimo posto.
            assert!(i.s.iter().rev().skip(1).all(|a| a.file != 3) && (op != 56 || i.s.iter().all(|a| a.file != 3)), "{w:032x} {op} {:?}", i.s);
            assert_eq!(matches!(op, 19 | 20), old && (i.d.ty == Ty::W || i.s[0].ty == Ty::Uw && i.d.ty == Ty::F));
            if old {
                old_rules(&i);
                assert!(op != 56 || two || (b(89, 6), b(96, 32)) == (7 << 2, 0x8d << 16), "il secondo numero che non c'è");
            }
        }
    }
    i
}

/// Ciò che la 7ª vuole in più nei conti.
fn old_rules(i: &Ins) {
    // Un confronto che scrive solo il segno lascia il posto a un altro thread.
    assert!(i.op != 16 || i.d.file == 1 || i.switch && i.d.ty == Ty::D);
    // Numeri a 16 bit in fila verso due registri: solo dal primo operando.
    let short = |a: &Arg| a.file == 1 && a.ty.size() == 2 && a.h == 1;
    assert!(i.size < 16 || !i.s.iter().skip(1).any(short));
    assert!(i.op != 19 || i.d.h == 2 && i.d.ty == Ty::W && i.s[0].ty == Ty::F && i.s[0].file == 1);
    assert!(i.op != 20 || i.d.ty == Ty::F && i.s[0].ty == Ty::Uw && i.s[0].file == 1);
    if i.ivy {
        assert!(i.op != 16 || i.d.file == 0 || i.size == 8, "un confronto a 16 corsie perde il segno");
        assert!(i.op != 73 || !i.high, "un accumulatore che non c'è");
    }
}

#[derive(Clone, Copy)]
enum V {
    I(i128),
    F(f32),
}

/// Un messaggio o un conto lento partito e non ancora finito: i registri che sta leggendo, quelli che
/// scriverà, e che cosa.
#[derive(Default)]
struct Flight {
    from: Vec<usize>,
    to: Vec<usize>,
    out: Vec<(Arg, usize, V)>,
    fence: Option<usize>,
    /// Legge la memoria del blocco (la 12,5).
    local: bool,
}

/// Ciò che la 12ª lascia guardare al programma.
struct Late {
    /// In volo, per gettone.
    air: [Flight; 16],
    /// In ogni fila, l'ultima istruzione che ha scritto e letto ogni registro, e i segni (`FLAGS`);
    /// quante ne sono partite, e quante sono finite di sicuro. La seconda fila l'ha solo la 12,5.
    wrote: [[u32; 129]; 2],
    read: [[u32; 129]; 2],
    now: [u32; 2],
    past: [u32; 2],
    /// Il caso di un thread appaiato; zero se è da solo.
    pair: u64,
    /// Scritture che forse non tutti vedono ancora: buffer e memoria del blocco.
    dirty: [bool; 2],
    /// Ha detto di essere alla barriera.
    called: bool,
    /// La prossima deve aspettare questa: ha toccato i registri speciali.
    special: bool,
    /// Core Ultra.
    ultra: bool,
    /// L'ultima fine chiesta per i buffer (la 12,5): per il gruppo, o per chi viene dopo il lancio.
    sent: u32,
}

const FLAGS: usize = 128;

/// Le due fini dei buffer, sulle Arc e sui Core Ultra: prima di una barriera e in fondo al programma.
const TEAM: [u32; 2] = [0x0214_161f, 0x0210_241f];
const LAST: [u32; 2] = [0x0214_021f, 0x0210_641f];

impl Late {
    /// Sa che nella fila `q` è finita anche l'istruzione `back` indietro.
    fn know(&mut self, q: usize, back: u32) {
        if back > 0 {
            self.past[q] = self.past[q].max((self.now[q] + 1).saturating_sub(back));
        }
    }

    /// Il messaggio col gettone `t` finisce.
    fn land(&mut self, t: usize) -> Vec<(Arg, usize, V)> {
        let f = std::mem::take(&mut self.air[t]);
        if let Some(k) = f.fence {
            self.dirty[k] = false;
        }
        f.out
    }

    /// Vero una volta su `n`, se il thread è appaiato.
    fn chance(&mut self, n: u64) -> bool {
        self.pair ^= self.pair << 13;
        self.pair ^= self.pair >> 7;
        self.pair ^= self.pair << 17;
        self.pair != 0 && self.pair % n == 0
    }
}

/// I registri che un operando tocca.
fn regs(a: &Arg, size: usize) -> Vec<usize> {
    let all = (0..size).flat_map(|n| {
        let at = a.at + (n / a.w * a.v + n % a.w * a.h) * a.ty.size();
        [at / 32, (at + a.ty.size() - 1) / 32]
    });
    if a.file == 1 { all.collect::<std::collections::BTreeSet<_>>().into_iter().collect() } else { vec![] }
}

/// Un thread dell'unità: registri, accumulatore, segni.
pub struct Thread {
    r: Vec<u8>,
    acc: [i128; 8],
    flag: [bool; 16],
    /// Ha detto di tenere i numeri piccolissimi, e quale memoria del blocco è la sua (Haswell).
    said: [bool; 2],
    /// Dove riprende ogni corsia; `usize::MAX` se non è mai partita.
    pc: [usize; 16],
    ip: usize,
    late: Option<Late>,
}

/// La memoria che vede un gruppo: la parola a `at` di una riga della tabella dei buffer (0xfe = la
/// memoria del blocco), o niente se è fuori.
pub trait Ram {
    fn word(&mut self, table: u32, at: u32) -> Option<&mut u32>;
}

/// Un gruppo: i thread vanno avanti insieme, da una barriera all'altra.
pub fn group(code: &[Ins], all: &mut [Thread], m: &mut dyn Ram) {
    loop {
        let wait: Vec<bool> = all.iter_mut().map(|t| t.run(code, m)).collect();
        assert!(wait.iter().all(|w| *w == wait[0]), "una barriera senza tutti");
        if !wait[0] {
            break;
        }
    }
}

impl Thread {
    /// Parte coi registri `r` (4 KB) e le corsie `on`; `junk` sono i segni lasciati da chi c'era prima.
    pub fn new(r: Vec<u8>, on: u32, junk: bool) -> Thread {
        assert_eq!(r.len(), 4096);
        Thread { r, acc: [0; 8], flag: [junk; 16], said: [false; 2], pc: core::array::from_fn(|l| if on >> l & 1 == 1 { 0 } else { usize::MAX }), ip: 0, late: None }
    }

    /// Un thread della 12ª, appaiato a un altro se `pair` non è zero.
    pub fn late(self, pair: u64, ultra: bool) -> Thread {
        let (wrote, read) = ([[0; 129]; 2], [[0; 129]; 2]);
        let late = Late { air: Default::default(), wrote, read, now: [0; 2], past: [0; 2], pair, dirty: [false; 2], called: false, special: false, ultra, sent: 0 };
        Thread { late: Some(late), ..self }
    }

    fn land(&mut self, t: usize) {
        for (d, n, v) in self.late.as_mut().unwrap().land(t) {
            self.put(&d, n, v);
        }
    }

    /// La 12ª, prima di eseguire `i`: aspetta chi il programma dice, poi guarda se bastava. A corsie
    /// spente chi non aspetta abbastanza legge o rovina dati a caso: vero se è successo.
    fn wait(&mut self, i: &Ins, awake: bool) -> bool {
        let (slow, w, new) = (i.op == 56 || i.op == 49 && !i.eot, i.wait, i.ver > 12);
        // La fila in cui va: alla 12,5 quella di ciò che scrive.
        let line = (new && !i.d.ty.real()) as usize;
        // Accanto a un gettone la distanza vale per la fila dei numeri che legge, o per tutte.
        let near = match new {
            true if i.op == 49 => 3,
            true if !i.s.iter().all(|a| a.ty.real()) => 2,
            _ => 1,
        };
        // In quali file guarda, distanza, gettone, e se lo prende, ne aspetta la fine o la lettura.
        let (lines, back, token) = match w >> 4 {
            0 | 1 if new && w > 0 => ([0, 3, 1, 2][w as usize >> 3], w & 7, None),
            0 => (1, w & 7, None),
            k @ 8..16 => (near, k - 8, Some((w & 15, if slow { 4 } else { 2 }))),
            k => (0, 0, Some((w & 15, k))),
        };
        assert!((new || w & 0xf8 != 8) && (w == 0 || token.is_some_and(|_| w < 0x80) || back > 0 && lines > 0), "attesa {w:#x} a {}", self.ip);
        assert_eq!(token.is_some_and(|t| t.1 == 4), slow, "attesa {w:#x} a {}", self.ip);
        let l = self.late.as_mut().unwrap();
        // Chi tocca i registri speciali aspetta tutti, e tutti aspettano lui.
        let special = i.op != 49 && i.d.file == 0 && i.d.at == 0x80 * 32;
        let all = back == 1 && (!new || lines == 3);
        assert!(!(std::mem::replace(&mut l.special, special) || special) || all);
        assert!(!i.eot || all && token.is_none());
        (0..2).filter(|q| lines >> q & 1 == 1).for_each(|q| l.know(q, back));
        match token {
            Some((t, 2 | 4)) => self.land(t as usize),
            Some((t, _)) => l.air[t as usize].from.clear(),
            None => {}
        }
        if i.op == SYNC {
            for t in 0..16 {
                match i.cond {
                    2 => self.late.as_mut().unwrap().air[t].from.clear(),
                    3 if !self.late.as_ref().unwrap().air[t].to.is_empty() => self.land(t),
                    _ => {}
                }
            }
            return false;
        }
        let (from, to): (Vec<usize>, Vec<usize>) = if i.op == 49 {
            let some = |a: &Arg, n: u32| if a.file == 1 { (a.at / 32..a.at / 32 + n as usize).collect() } else { vec![] };
            ([some(&i.s[0], i.desc >> 25 & 15), i.s.get(1).map_or(vec![], |a| some(a, i.more))].concat(), some(&i.d, i.desc >> 20 & 31))
        } else {
            let d = Arg { w: 16, ..i.d };
            // Chi riscrive un registro com'era non si aspetta: prima o dopo, si legge lo stesso.
            (i.s.iter().flat_map(|a| regs(a, i.size)).collect(), if i.op == 18 { vec![] } else { regs(&d, i.size) })
        };
        let ip = self.ip;
        let l = self.late.as_mut().unwrap();
        let mut bad = false;
        let mut check = |ok: bool, what: &str, r: usize| {
            assert!(ok || !awake, "{what} r{r} a {ip}");
            bad |= !ok;
        };
        // Chi scrive nella memoria del blocco senza risposta può arrivare prima di chi la leggeva.
        let own = i.op == 49 && i.cond == 14;
        assert!(!own || i.desc & 63 != 4 && i.desc & 63 != 31 || l.air.iter().all(|f| !f.local), "scrive ciò che un altro sta leggendo a {ip}");
        assert!(!l.ultra || i.op != 49 || !from.iter().any(|r| to.contains(r)), "la risposta sopra la domanda a {ip}");
        for &r in &from {
            check((0..2).all(|q| l.wrote[q][r] <= l.past[q]) && l.air.iter().all(|f| !f.to.contains(&r)), "legge prima che sia pronto", r);
        }
        // Un'altra fila, che non si sa a che punto è.
        let other = |q: usize| slow || q != line;
        for &r in &to {
            check(l.air.iter().all(|f| !f.to.contains(&r)), "scrive un registro che un altro scriverà", r);
            check(l.air.iter().all(|f| !f.from.contains(&r)), "scrive un registro che un altro legge", r);
            check((0..2).all(|q| !other(q) || l.wrote[q][r].max(l.read[q][r]) <= l.past[q]), "scrive troppo presto", r);
            for f in l.air.iter_mut().filter(|f| f.from.contains(&r)) {
                f.out.iter_mut().for_each(|o| o.2 = V::I(0x0bad_0bad));
            }
        }
        let (asks, sets) = (i.pred.then_some(&FLAGS), (i.op == 16).then_some(&FLAGS));
        for q in (0..2).filter(|q| other(*q)) {
            check(asks.or(sets).is_none() || l.wrote[q][FLAGS] <= l.past[q], "un segno che non c'è ancora", FLAGS);
            check(sets.is_none() || l.read[q][FLAGS] <= l.past[q], "scrive un segno che un altro legge", FLAGS);
        }
        if slow {
            let local = own && !matches!(i.desc & 63, 4 | 31);
            l.air[token.unwrap().0 as usize] = Flight { from, to, local, ..Flight::default() };
        } else {
            l.now[line] += 1;
            from.iter().chain(asks).for_each(|r| l.read[line][*r] = l.now[line]);
            to.iter().chain(sets).for_each(|r| l.wrote[line][*r] = l.now[line]);
        }
        bad
    }

    /// Il risultato di una corsia: subito, o quando finisce chi lo porta.
    fn give(&mut self, i: &Ins, d: Arg, n: usize, v: V) {
        match &mut self.late {
            Some(l) if i.op == 49 || i.op == 56 => l.air[i.wait as usize & 15].out.push((d, n, v)),
            _ => self.put(&d, n, v),
        }
    }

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
        assert!(a.sign & 1 == 0 || a.ty == Ty::F);
        let sign = if a.sign > 1 { -1 } else { 1 };
        match a.ty {
            Ty::Ud => V::I(bits as i128 * sign),
            Ty::D => V::I(bits as i32 as i128 * sign),
            Ty::Uw => V::I((bits & 0xffff) as i128 * sign),
            Ty::W => V::I(bits as i16 as i128 * sign),
            Ty::F => V::F(f32::from_bits(bits & !(a.sign << 31) ^ a.sign >> 1 << 31)),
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
            (V::F(f), Ty::Hf | Ty::W) if f.is_nan() => f.to_bits() >> 16 & 0x8000 | 0x7e00 | f.to_bits() >> 13 & 0x1ff,
            (V::F(f), Ty::Hf | Ty::W) => UnOp::FToH.eval(f.to_bits()),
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
        // Appaiato a un thread che ha corsie accese, può non saltare.
        let walk = self.late.as_mut().is_some_and(|l| l.chance(2));
        let next = if walk || self.pc.contains(&(self.ip + 1)) { self.ip + 1 } else { to };
        // Nessuno deve restare indietro, ad aspettare un'istruzione già passata.
        assert!(next <= self.ip || !self.pc.iter().any(|p| (self.ip + 1..next).contains(p)), "corsia persa a {}", self.ip);
        self.ip = next;
    }

    /// Va avanti fino a una barriera (vero) o alla fine.
    fn run(&mut self, code: &[Ins], m: &mut dyn Ram) -> bool {
        for _ in 0..200_000 {
            let i = &code[self.ip];
            let ip = self.ip;
            let on: [bool; 16] = core::array::from_fn(|l| self.pc[l] == ip);
            let rel = |j: i32| (ip as i32 + j) as usize;
            let yes: [bool; 16] = core::array::from_fn(|l| !i.pred || self.flag[l] != i.inv);
            assert!(i.ver != 12 || !matches!(i.op, 34 | 39 | 40) || code[ip - 1].op == 18, "un salto senza la sua istruzione finta");
            // Alla 12,5 il segno di un salto può venire dall'altra fila.
            if let (13, 34..=41, Some(l)) = (i.ver, i.op, &mut self.late) {
                l.know(0, i.wait & 7);
                assert!(!i.pred || !on.contains(&true) || l.wrote[0][FLAGS] <= l.past[0], "salta prima di avere il segno a {ip}");
            }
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
                    let again = self.late.as_mut().is_some_and(|l| l.chance(4));
                    self.ip = if again || on.contains(&true) { rel(i.jip) } else { ip + 1 };
                    continue;
                }
                _ => {}
            }
            assert!(i.high as usize * 8 + i.size <= 16);
            let awake = on.contains(&true);
            if self.late.is_some() && !awake && !i.all {
                self.ip += 1;
                continue;
            }
            let bad = self.late.is_some() && self.wait(i, awake);
            // Quali corsie scrivono: tutte, o le accese dove il segno vuole.
            let lane = |n: usize| n + i.high as usize * 8;
            let live = |n: usize| i.all || on[lane(n)] && (i.op == 2 || yes[lane(n)]);
            match i.op {
                48 | SYNC => {}
                49 | 51 => {
                    assert!(awake, "un messaggio da un thread spento");
                    if self.send(i, &live, m) {
                        assert!(self.pc.iter().all(|p| *p == ip || *p == usize::MAX), "fine con corsie altrove");
                        assert_eq!(self.said[0], i.ver > 7);
                        if let Some(l) = &self.late {
                            assert!(l.air.iter().all(|f| f.from.is_empty() && f.to.is_empty()) && !l.dirty[0] && code[ip + 1].op == NOP);
                            assert!(if i.ver > 12 { l.sent == LAST[l.ultra as usize] } else { !l.dirty[1] && self.acc == [0; 8] });
                        }
                        return false;
                    }
                }
                // Un'istruzione su due registri va in due tempi: la seconda metà legge dopo che la
                // prima ha scritto.
                _ => {
                    for part in (0..i.size).step_by(8) {
                        let lanes: Vec<usize> = (part..i.size.min(part + 8)).filter(|n| live(*n)).collect();
                        let new: Vec<V> = lanes.iter().map(|&n| if bad { V::I(0x0bad_0bad) } else { self.alu(i, n, yes[lane(n)]) }).collect();
                        for (&n, v) in lanes.iter().zip(new) {
                            if i.d.file == 0 && i.d.at == 0x20 * 32 {
                                assert!(i.ver > 7 || i.s[1].ty.size() == 4, "la 7ª prende da sé i 16 bit bassi");
                                self.acc[n % 8] = match v {
                                    V::I(v) => v,
                                    V::F(f) => f.to_bits() as i128,
                                };
                            } else {
                                self.said[0] |= i.d.file == 0 && i.d.at == 0x80 * 32;
                                if i.d.file == 0 && i.d.at / 32 == 0x70 {
                                    let mine = matches!(v, V::I(v) if v == self.u32(0) as i128 >> 16);
                                    assert!(mine && i.ver == 7 && !i.ivy && i.switch && i.d.at % 32 == 4 && i.d.ty == Ty::Uw);
                                    self.said[1] = true;
                                }
                                // Un confronto riempie di uno o di zero tutti i bit, qualunque sia il tipo.
                                let d = Arg { ty: if i.op == 16 { Ty::D } else { i.d.ty }, ..i.d };
                                self.give(i, d, n, v);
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
            if i.op == 48 || i.op == SYNC && i.cond == 14 {
                if let Some(l) = &mut self.late {
                    assert!(awake && std::mem::take(&mut l.called), "una barriera senza dirlo");
                }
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
            (18, _) => s[(int(2) != 0) as usize],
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
            (19, v) => v,
            (20, _) => float(UnOp::HToF.eval(bits(0))),
            (23, _) => I(bits(0).reverse_bits() as i128),
            (74, _) => I(bits(0).leading_zeros() as i128),
            (76, _) => I(UnOp::Lsb.eval(bits(0)) as i128),
            (77, _) => I(bits(0).count_ones() as i128),
            (64, I(a)) => I(a + int(1)),
            (64, F(a)) => if let F(b) = s[1] { F(a + b) } else { panic!() },
            (65, F(a)) => if let F(b) = s[1] { F(a * b) } else { panic!() },
            // La 7ª guarda solo i 16 bit bassi del secondo.
            (65, I(a)) if i.ver == 7 && i.s[1].ty.size() == 4 => I(a * (int(1) & 0xffff)),
            (65, I(a)) => I(a * int(1)),
            (73, I(a)) => {
                // La metà alta del secondo, sommata a ciò che l'accumulatore ha già.
                assert!(i.size == 8 && (i.acc || self.late.is_some()));
                self.acc[n] += (a * (int(1) >> 16)) << 16;
                I(if i.acc { self.acc[n] >> 32 } else { self.acc[n] as u32 as i128 })
            }
            (68, _) => float(UnOp::FCeil.eval(bits(0))),
            (69, _) => float(UnOp::FFloor.eval(bits(0))),
            (70, _) => float(UnOp::FRound.eval(bits(0))),
            (71, _) => float(UnOp::FTrunc.eval(bits(0))),
            (91, F(c)) => if let (F(a), F(b)) = (s[1], s[2]) { F(a.mul_add(b, c)) } else { panic!() },
            (56, _) => match i.cond {
                1 => float(UnOp::FRcp.eval(bits(0))),
                2 => float(UnOp::FLog2.eval(bits(0))),
                3 => float(UnOp::FExp2.eval(bits(0))),
                4 => float(UnOp::FSqrt.eval(bits(0))),
                5 => float(UnOp::FRsq.eval(bits(0))),
                9 if i.ver < 12 => float(BinOp::FDiv.eval(bits(0), bits(1))),
                // Per zero la scheda fa a modo suo.
                12 if i.ver < 13 => {
                    assert!(i.size == 8);
                    I(bits(0).checked_div(bits(1)).unwrap_or(0x1234) as i128)
                }
                c => panic!("math {c}"),
            },
            (o, _) => panic!("istruzione {o}"),
        }
    }

    /// Un messaggio alle porte della 12,5: il tipo, quale atomica e la riga della tabella, come li
    /// dicevano le schede di prima. Una richiesta a corsie spente (la fine di ciò che è in volo, o le
    /// parole uguali per tutti) la fa qui.
    fn port(&mut self, i: &Ins, m: &mut dyn Ram) -> Option<(u32, u32, u32)> {
        let (own, back, few) = (i.cond == 14, i.desc >> 20 & 31, i.size == 8);
        let l = self.late.as_mut().unwrap();
        if i.desc & 63 == 31 {
            if own {
                assert_eq!(i.desc, 0x0210_001f);
            } else {
                assert!([TEAM, LAST].iter().any(|d| d[l.ultra as usize] == i.desc));
                l.sent = i.desc;
            }
            assert!(i.all && i.size == 1 && i.s[0].at == 0 && i.row == 0 && i.more == 0);
            l.air[i.wait as usize & 15].fence = Some(own as usize);
            return None;
        }
        // Parole e indirizzi da 32 bit, e la cache più vicina saltata.
        assert_eq!(i.desc & !(0x1ff << 20 | 0xf << 12 | 63), if own { 0x500 } else { 0x6004_0500 });
        if i.desc >> 15 & 1 == 1 {
            assert!(!own && i.all && i.size == 1 && (i.desc >> 25 & 15, i.more, i.desc & 63) == (1, 0, 0) && i.d.file == 1);
            assert_eq!(8 << ((i.desc >> 12 & 7) - 4), 8 * back);
            for n in 0..8 * back {
                let v = m.word(i.row, self.u32(i.s[0].at) + 4 * n).map_or(0, |w| *w);
                self.give(i, i.d, n as usize, V::I(v as i128));
            }
            return None;
        }
        assert_eq!(i.desc >> 12 & 7, 0);
        let atomic = |k: u32| (2, if few { 0x30 } else { 0x20 } | k);
        let (kind, how) = match i.desc & 63 {
            o @ (0 | 4) => (if o == 0 { 1 } else { 9 }, if few { 0x2e } else { 0x1e }),
            11 => atomic(4),
            12 => atomic(7),
            14 => atomic(11),
            15 => atomic(10),
            16 => atomic(13),
            17 => atomic(12),
            18 => atomic(14),
            o @ 24..27 => atomic(o - 23),
            o => panic!("messaggio {o}"),
        };
        Some((kind, how, if own { 0xfe } else { i.row }))
    }

    /// Un messaggio; vero se è la fine del thread.
    fn send(&mut self, i: &Ins, live: &dyn Fn(usize) -> bool, m: &mut dyn Ram) -> bool {
        let (kind, how, table) = match i.cond {
            14 | 15 => match self.port(i, m) {
                Some(k) => k,
                None => return false,
            },
            _ => (i.desc >> 14 & 0x1f, i.desc >> 8 & 0x3f, i.desc & 0xff),
        };
        let (send, back) = (i.desc >> 25 & 15, i.desc >> 20 & 0x1f);
        let regs = i.size as u32 / 8;
        // Ivy Bridge riceve i messaggi di memoria all'altra porta, con altri numeri.
        let (unit, kind) = match (i.ivy, i.cond, kind) {
            (true, 10, 5 | 6 | 13) => (12, kind - 4),
            (true, 12, _) => panic!("una porta che non c'è"),
            (_, 14 | 15, _) => (12, kind),
            (_, 3, _) if i.eot => (7, kind),
            _ => (i.cond, kind),
        };
        match unit {
            7 => {
                assert_eq!(i.cond == 3, i.ver > 12);
                assert!(i.eot && i.all && i.desc == 0x0200_0010 && i.s[0].at >= 112 * 32);
                assert_eq!(self.r[i.s[0].at..i.s[0].at + 32], self.r[..32]);
                return true;
            }
            3 => {
                let id = [0x0f, 0x0f, 0x8f, 0, 0x7f, 0x7f, 0xff][i.ver as usize - 7] << 24;
                let team = self.u32(8) & id;
                assert_eq!((self.u32(i.s[0].at + 8), i.desc), (if i.ver > 12 { team | team >> 8 } else { team }, 0x0200_0004));
                if let Some(l) = &mut self.late {
                    assert!(l.dirty == [false; 2] && !std::mem::replace(&mut l.called, true));
                    assert!(i.ver < 13 || l.sent == TEAM[l.ultra as usize]);
                }
            }
            10 => {
                assert!(i.desc & !0xff == 0x0219_e000 && i.size == 8 && i.s[0].at == 0 && i.all);
                if let Some(l) = &mut self.late {
                    l.air[i.wait as usize & 15].fence = Some((table == 0xfe) as usize);
                }
            }
            12 => {
                assert!(!i.all && (i.size == 16 || i.size == 8));
                assert!(table != 0xfe || i.ver > 7 || i.ivy || self.said[1], "la memoria di quale blocco?");
                let split = i.op == 51 || i.more > 0;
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
                        self.give(i, i.d, n, V::I(v as i128));
                    }
                } else {
                    assert_eq!((i.d.file, i.d.at), (0, 0));
                }
                if let Some(l) = &mut self.late {
                    l.dirty[(table == 0xfe) as usize] |= kind != 1;
                }
            }
            u => panic!("unità {u}"),
        }
        assert!(!i.eot);
        false
    }
}
