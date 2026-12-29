//! Il traduttore: un blocco di istruzioni x86-64 diventa codice ARM64 che lavora sui registri di `Cpu` in memoria.
//! Traduce le istruzioni di tutti i giorni (dati, conti interi, pila, salti); al primo che non conosce il blocco finisce, e
//! quella la esegue `Cpu::step`. Memoria, flag e scorrimenti passano da funzioni nostre: gli stessi dell'interprete.
use crate::*;
use core::mem::offset_of;

/// Istruzioni al massimo in un blocco.
const LONG: u32 = 64;
/// Parole che un'istruzione tradotta può occupare al massimo, più l'uscita.
const ROOM: usize = 96;
const IP: usize = offset_of!(Cpu, ip);
const FS: usize = offset_of!(Cpu, fs);
const GS: usize = offset_of!(Cpu, gs);
/// Registri ARM: la `Cpu`, il contesto, l'indirizzo dell'operando e un valore da tenere attraverso le chiamate.
const CPU: u32 = 19;
const CTX: u32 = 20;
const AT: u32 = 21;
const KEEP: u32 = 22;

/// Quello che le funzioni chiamate dal codice tradotto sanno, oltre alla `Cpu`. `fault` deve stare per primo.
#[repr(C)]
pub struct Ctx<B> {
    fault: u64,
    bus: *mut B,
}

/// Un blocco tradotto: torna con `ip` sulla prossima istruzione; 1 se un accesso in memoria è fallito.
pub type Block<B> = unsafe extern "C" fn(*mut Cpu, *mut Ctx<B>) -> u64;

/// Esegue un blocco già scritto nella memoria eseguibile. Vero se un accesso in memoria è fallito.
///
/// # Safety
/// `code` è l'uscita di `translate` per lo stesso `B`, in memoria eseguibile e con la cache delle istruzioni allineata.
pub unsafe fn run<B: Bus>(code: *const u32, cpu: &mut Cpu, bus: &mut B) -> bool {
    let mut ctx = Ctx { fault: 0, bus: bus as *mut B };
    core::mem::transmute::<*const u32, Block<B>>(code)(cpu, &mut ctx) != 0
}

unsafe extern "C" fn load<B: Bus>(c: &mut Ctx<B>, a: u64, n: u64) -> u64 {
    let b = &mut *c.bus;
    let v = b.load(a, n as u32);
    c.fault = b.stopped() as u64;
    v
}
unsafe extern "C" fn store<B: Bus>(c: &mut Ctx<B>, a: u64, n: u64, v: u64) {
    let b = &mut *c.bus;
    b.store(a, n as u32, v & mask(n as u32));
    c.fault = b.stopped() as u64;
}
extern "C" fn alu(c: &mut Cpu, f: u64, a: u64, b: u64, n: u64) -> u64 {
    c.alu(f as u8, a, b, n as u32)
}
/// INC e DEC lasciano CF.
extern "C" fn step_one(c: &mut Cpu, f: u64, a: u64, n: u64) -> u64 {
    let cf = c.flags & CF;
    let r = c.alu(f as u8, a, 1, n as u32);
    c.flag(CF, cf != 0);
    r
}
extern "C" fn shift(c: &mut Cpu, f: u64, a: u64, k: u64, n: u64) -> u64 {
    c.shift(f as usize, a, k, n as u32)
}
extern "C" fn imul(c: &mut Cpu, a: u64, b: u64, n: u64) -> u64 {
    c.imul(a, b, n as u32)
}
extern "C" fn cond(c: &mut Cpu, op: u64) -> u64 {
    c.cond(op as u8) as u64
}

/// L'indirizzo di un operando in memoria, come è scritto nell'istruzione.
#[derive(Clone, Copy)]
struct Mem {
    base: Option<usize>,
    index: Option<(usize, u32)>,
    disp: u64,
    rel: bool,
}

#[derive(Clone, Copy)]
enum Op {
    Reg(usize),
    Mem(Mem),
    Imm(u64),
}

/// Quello che il traduttore sa fare.
#[derive(Clone, Copy)]
enum Do {
    Nop,
    Mov(Op, Op),
    /// MOVZX, MOVSX, MOVSXD: i byte di partenza e se col segno.
    Extend(usize, Op, u32, bool),
    Lea(usize, Mem),
    /// ADD OR ADC SBB AND SUB XOR CMP (e TEST: AND che non scrive).
    Alu(u8, Op, Op, bool),
    Step(u8, Op),
    Shift(usize, Op, Op),
    Imul(usize, Op, Op),
    Push(Op),
    Pop(usize),
    Call(Op),
    Jmp(Op),
    Jcc(u8, u64),
    Ret,
}

struct Ins {
    act: Do,
    /// Byte dell'operando.
    size: u32,
    next: u64,
    seg: u8,
}

/// Legge l'istruzione a `ip`; `None` se non è fra quelle tradotte.
fn decode<B: Bus>(b: &mut B, start: u64) -> Option<Ins> {
    let mut ip = start;
    let mut fetch = |b: &mut B, n: u32| {
        let v = if n == 0 { 0 } else { b.load(ip, n) };
        ip = ip.wrapping_add(n as u64);
        (v, ip)
    };
    let (mut rex, mut o16, mut rep, mut seg) = (0u8, false, 0u8, 0u8);
    let mut op;
    let mut left = 6;
    loop {
        op = fetch(b, 1).0 as u8;
        match op {
            0x66 => o16 = true,
            0xF3 => rep = op,
            0x64 | 0x65 => seg = op,
            0x26 | 0x2E | 0x36 | 0x3E => {}
            0x40..=0x4F => {
                rex = op;
                op = fetch(b, 1).0 as u8;
                break;
            }
            _ => break,
        }
        left -= 1;
        if left == 0 {
            return None;
        }
    }
    let two = op == 0x0F;
    if two {
        op = fetch(b, 1).0 as u8;
    }
    let v: u32 = if rex & 8 != 0 { 8 } else if o16 { 2 } else { 4 };
    let w = if !two && op & 1 == 0 { 1 } else { v };
    let low = (op & 7) as usize | (rex as usize & 1) << 3;
    macro_rules! imm {
        ($n:expr) => {{
            let n: u32 = ($n).min(4);
            sext(fetch(b, n).0, n)
        }};
    }
    macro_rules! modrm {
        () => {{
            let m = fetch(b, 1).0 as u8;
            let (md, rm) = (m >> 6, (m & 7) as usize);
            let g = (m >> 3 & 7) as usize | (rex as usize & 4) << 1;
            let ext = (rex as usize & 1) << 3;
            if md == 3 {
                (g, Op::Reg(rm | ext))
            } else {
                let mut a = Mem { base: Some(rm | ext), index: None, disp: 0, rel: false };
                if rm == 4 {
                    let s = fetch(b, 1).0 as usize;
                    let (x, base) = (s >> 3 & 7 | (rex as usize & 2) << 2, s & 7);
                    a.index = (x != 4).then_some((x, (s >> 6) as u32));
                    a.base = (base != 5 || md != 0).then_some(base | ext);
                    if a.base.is_none() {
                        a.disp = imm!(4);
                    }
                } else if rm == 5 && md == 0 {
                    (a.base, a.rel) = (None, true);
                    a.disp = imm!(4);
                }
                if md == 1 {
                    a.disp = imm!(1);
                } else if md == 2 {
                    a.disp = imm!(4);
                }
                (g, Op::Mem(a))
            }
        }};
    }
    // Senza REX i registri a un byte da 4 a 7 sono AH CH DH BH: quelli li lascia all'interprete.
    let high = |o: Op, n: u32| n == 1 && rex == 0 && matches!(o, Op::Reg(4..=7));
    let mut size = w;
    let act = if two {
        match op {
            0x1E | 0x1F => {
                modrm!();
                Do::Nop
            }
            0x80..=0x8F => {
                let d = imm!(4);
                Do::Jcc(op, d)
            }
            0xAF => {
                let (g, m) = modrm!();
                Do::Imul(g, Op::Reg(g), m)
            }
            0xB6 | 0xB7 | 0xBE | 0xBF => {
                let from = 1 + (op & 1) as u32;
                let (g, m) = modrm!();
                size = v;
                if high(m, from) {
                    return None;
                }
                Do::Extend(g, m, from, op >= 0xBE)
            }
            _ => return None,
        }
    } else {
        match op {
            0x00..=0x3F if op & 7 < 6 => {
                let (dst, x) = match op & 7 {
                    0 | 1 => {
                        let (g, m) = modrm!();
                        (m, Op::Reg(g))
                    }
                    2 | 3 => {
                        let (g, m) = modrm!();
                        (Op::Reg(g), m)
                    }
                    _ => (Op::Reg(RAX), Op::Imm(imm!(w))),
                };
                if high(dst, w) || high(x, w) {
                    return None;
                }
                Do::Alu(op >> 3, dst, x, op >> 3 != 7)
            }
            0x50..=0x57 if !o16 => Do::Push(Op::Reg(low)),
            0x58..=0x5F if !o16 => Do::Pop(low),
            0x63 => {
                let (g, m) = modrm!();
                size = v;
                Do::Extend(g, m, 4, true)
            }
            0x68 | 0x6A => Do::Push(Op::Imm(imm!(if op == 0x68 { 4 } else { 1 }))),
            0x69 | 0x6B => {
                let (g, m) = modrm!();
                size = v;
                let k = imm!(if op == 0x69 { v } else { 1 });
                Do::Imul(g, m, Op::Imm(k))
            }
            0x70..=0x7F => Do::Jcc(op, imm!(1)),
            0x80 | 0x81 | 0x83 => {
                let (f, m) = modrm!();
                let k = imm!(if op == 0x81 { v } else { 1 });
                if high(m, w) {
                    return None;
                }
                Do::Alu(f as u8 & 7, m, Op::Imm(k), f & 7 != 7)
            }
            0x84 | 0x85 => {
                let (g, m) = modrm!();
                if high(m, w) || high(Op::Reg(g), w) {
                    return None;
                }
                Do::Alu(4, m, Op::Reg(g), false)
            }
            0x88..=0x8B => {
                let (g, m) = modrm!();
                if high(m, w) || high(Op::Reg(g), w) {
                    return None;
                }
                if op < 0x8A { Do::Mov(m, Op::Reg(g)) } else { Do::Mov(Op::Reg(g), m) }
            }
            0x8D => {
                size = v;
                match modrm!() {
                    (g, Op::Mem(a)) => Do::Lea(g, a),
                    _ => return None,
                }
            }
            0x90 if low == 0 => Do::Nop,
            0xA8 | 0xA9 => Do::Alu(4, Op::Reg(RAX), Op::Imm(imm!(w)), false),
            0xB0..=0xB7 => {
                size = 1;
                let k = fetch(b, 1).0;
                if high(Op::Reg(low), 1) {
                    return None;
                }
                Do::Mov(Op::Reg(low), Op::Imm(k))
            }
            0xB8..=0xBF => {
                size = v;
                Do::Mov(Op::Reg(low), Op::Imm(fetch(b, v).0))
            }
            0xC1 | 0xD1 | 0xD3 => {
                let (f, m) = modrm!();
                size = v;
                let k = match op {
                    0xC1 => Op::Imm(fetch(b, 1).0),
                    0xD1 => Op::Imm(1),
                    _ => Op::Reg(RCX),
                };
                Do::Shift(f & 7, m, k)
            }
            0xC3 => Do::Ret,
            0xC6 | 0xC7 => {
                let (_, m) = modrm!();
                let k = imm!(w);
                if high(m, w) {
                    return None;
                }
                Do::Mov(m, Op::Imm(k))
            }
            0xE8 => Do::Call(Op::Imm(imm!(4))),
            0xE9 => Do::Jmp(Op::Imm(imm!(4))),
            0xEB => Do::Jmp(Op::Imm(imm!(1))),
            0xFF => {
                let (f, m) = modrm!();
                size = v;
                match f & 7 {
                    0 => Do::Step(0, m),
                    1 => Do::Step(5, m),
                    2 => Do::Call(m),
                    4 => Do::Jmp(m),
                    6 => Do::Push(m),
                    _ => return None,
                }
            }
            _ => return None,
        }
    };
    // REP davanti a un salto o a `ret` non conta; altrove cambia l'istruzione.
    if rep != 0 && !matches!(act, Do::Nop | Do::Ret) {
        return None;
    }
    let next = fetch(b, 0).1;
    Some(Ins { act, size, next, seg })
}

/// L'istruzione riscrive tutti i flag senza leggerli: quelli di prima non servono a nessuno.
fn covers(a: &Do) -> bool {
    matches!(a, Do::Alu(f, ..) if !matches!(f, 2 | 3))
}

/// Il codice ARM64 di un blocco.
struct Asm<'a> {
    out: &'a mut [u32],
    n: usize,
}

impl Asm<'_> {
    fn put(&mut self, w: u32) {
        self.out[self.n] = w;
        self.n += 1;
    }
    fn imm(&mut self, d: u32, v: u64) {
        self.put(0xD280_0000 | (v as u32 & 0xFFFF) << 5 | d);
        for h in 1..4 {
            let part = (v >> (16 * h)) as u32 & 0xFFFF;
            if part != 0 {
                self.put(0xF280_0000 | h << 21 | part << 5 | d);
            }
        }
    }
    /// LDR e STR a 64 bit, `off` multiplo di 8.
    fn ldr(&mut self, t: u32, n: u32, off: usize) {
        self.put(0xF940_0000 | (off as u32 / 8) << 10 | n << 5 | t);
    }
    fn str(&mut self, t: u32, n: u32, off: usize) {
        self.put(0xF900_0000 | (off as u32 / 8) << 10 | n << 5 | t);
    }
    fn mov(&mut self, d: u32, m: u32) {
        self.put(0xAA00_03E0 | m << 16 | d);
    }
    fn add(&mut self, d: u32, n: u32, m: u32, shift: u32) {
        self.put(0x8B00_0000 | m << 16 | shift << 10 | n << 5 | d);
    }
    /// Tiene i primi `size` byte di `r`, col segno o senza.
    fn cut(&mut self, r: u32, size: u32, signed: bool) {
        let op = match (size, signed) {
            (1, false) => 0x5300_1C00,
            (2, false) => 0x5300_3C00,
            (4, false) => 0x2A00_03E0,
            (1, true) => 0x9340_1C00,
            (2, true) => 0x9340_3C00,
            (4, true) => 0x9340_7C00,
            _ => return,
        };
        // La parola di 32 bit è un MOV (il sorgente sta più in alto), le altre sono estensioni.
        let from = if size == 4 && !signed { r << 16 } else { r << 5 };
        self.put(op | from | r);
    }
    /// Chiama `f`; gli argomenti sono già in x0..x4.
    fn call(&mut self, f: usize) {
        self.imm(16, f as u64);
        self.put(0xD63F_0000 | 16 << 5);
    }
    fn leave(&mut self, code: u64) {
        self.imm(0, code);
        for w in [0xA942_5BF5, 0xA941_53F3, 0xA8C3_7BFD, 0xD65F_03C0] {
            self.put(w);
        }
    }
    /// L'indirizzo di `a` in `AT`.
    fn address(&mut self, a: Mem, next: u64, seg: u8) {
        self.imm(AT, if a.rel { a.disp.wrapping_add(next) } else { a.disp });
        if let Some(b) = a.base {
            self.ldr(9, CPU, 8 * b);
            self.add(AT, AT, 9, 0);
        }
        if let Some((x, s)) = a.index {
            self.ldr(9, CPU, 8 * x);
            self.add(AT, AT, 9, s);
        }
        if seg != 0 {
            self.ldr(9, CPU, if seg == 0x64 { FS } else { GS });
            self.add(AT, AT, 9, 0);
        }
    }
    /// Se l'ultimo accesso è fallito esce, con `ip` sull'istruzione: i registri non sono ancora cambiati.
    fn check(&mut self, ip: u64) {
        self.ldr(9, CTX, 0);
        let skip = self.n;
        self.put(0);
        self.imm(9, ip);
        self.str(9, CPU, IP);
        self.leave(1);
        // CBZ x9 oltre l'uscita.
        self.out[skip] = 0xB400_0000 | ((self.n - skip) as u32) << 5 | 9;
    }
}

/// Traduce in `out` il blocco che comincia a `ip`: le parole scritte e le istruzioni che contiene, o `None` se già la prima
/// non è fra quelle che conosce, o `out` è troppo piccolo.
pub fn translate<B: Bus>(b: &mut B, mut ip: u64, out: &mut [u32]) -> Option<(usize, u32)> {
    let mut a = Asm { out, n: 0 };
    if a.out.len() < 2 * ROOM {
        return None;
    }
    for w in [0xA9BD_7BFD, 0xA901_53F3, 0xA902_5BF5] {
        a.put(w);
    }
    a.mov(CPU, 0);
    a.mov(CTX, 1);
    let mut here = decode(b, ip).filter(|_| !b.stopped())?;
    let mut count = 0;
    loop {
        let after = (count + 1 < LONG && a.n + 2 * ROOM <= a.out.len() && !matches!(here.act, Do::Call(_) | Do::Jmp(_) | Do::Jcc(..) | Do::Ret))
            .then(|| decode(b, here.next))
            .flatten()
            .filter(|_| !b.stopped());
        let flags = !after.as_ref().is_some_and(|x| covers(&x.act));
        emit::<B>(&mut a, &here, ip, flags);
        count += 1;
        let Some(x) = after else {
            if !matches!(here.act, Do::Call(_) | Do::Jmp(_) | Do::Jcc(..) | Do::Ret) {
                a.imm(9, here.next);
                a.str(9, CPU, IP);
                a.leave(0);
            }
            return Some((a.n, count));
        };
        ip = here.next;
        here = x;
    }
}

/// L'operando `o` in `r`; se è in memoria l'indirizzo è già in `AT`.
fn value<B: Bus>(a: &mut Asm, o: Op, r: u32, size: u32, ip: u64) {
    match o {
        Op::Reg(g) => {
            a.ldr(r, CPU, 8 * g);
            a.cut(r, size, false);
        }
        Op::Imm(v) => a.imm(r, v & mask(size)),
        Op::Mem(_) => {
            a.mov(0, CTX);
            a.mov(1, AT);
            a.imm(2, size as u64);
            a.call(load::<B> as *const () as usize);
            a.check(ip);
            a.mov(r, 0);
        }
    }
}

/// Scrive `r` in `o`, come fa il processore (a 32 bit la metà alta si azzera, a 8 e 16 resta).
fn write<B: Bus>(a: &mut Asm, o: Op, r: u32, size: u32, ip: u64) {
    match o {
        Op::Reg(g) if size >= 4 => {
            a.cut(r, size, false);
            a.str(r, CPU, 8 * g);
        }
        Op::Reg(g) => {
            // BFI x9, r, #0, #bit
            a.ldr(9, CPU, 8 * g);
            a.put(0xB340_0000 | (8 * size - 1) << 10 | r << 5 | 9);
            a.str(9, CPU, 8 * g);
        }
        Op::Mem(_) => {
            a.mov(3, r);
            a.mov(0, CTX);
            a.mov(1, AT);
            a.imm(2, size as u64);
            a.call(store::<B> as *const () as usize);
            a.check(ip);
        }
        Op::Imm(_) => {}
    }
}

/// Mette `r` sulla pila.
fn push<B: Bus>(a: &mut Asm, r: u32, ip: u64) {
    a.ldr(AT, CPU, 8 * RSP);
    // SUB x21, x21, #8
    a.put(0xD100_2000 | AT << 5 | AT);
    write::<B>(a, Op::Mem(Mem { base: None, index: None, disp: 0, rel: false }), r, 8, ip);
    a.str(AT, CPU, 8 * RSP);
}

fn emit<B: Bus>(a: &mut Asm, i: &Ins, ip: u64, flags: bool) {
    let n = i.size;
    let here = |a: &mut Asm, o: Op| {
        if let Op::Mem(m) = o {
            a.address(m, i.next, i.seg);
        }
    };
    // Un salto: `ip` diventa `to`.
    let go = |a: &mut Asm, to: u64| {
        a.imm(9, to);
        a.str(9, CPU, IP);
        a.leave(0);
    };
    match i.act {
        Do::Nop => {}
        Do::Mov(d, s) => {
            here(a, d);
            here(a, s);
            value::<B>(a, s, KEEP, n, ip);
            write::<B>(a, d, KEEP, n, ip);
        }
        Do::Extend(g, s, from, signed) => {
            here(a, s);
            value::<B>(a, s, KEEP, from, ip);
            a.cut(KEEP, from, signed);
            write::<B>(a, Op::Reg(g), KEEP, n, ip);
        }
        Do::Lea(g, m) => {
            a.address(m, i.next, 0);
            write::<B>(a, Op::Reg(g), AT, n, ip);
        }
        Do::Alu(f, d, s, keep) => {
            here(a, d);
            here(a, s);
            value::<B>(a, s, KEEP, n, ip);
            value::<B>(a, d, 3, n, ip);
            let plain = match f {
                0 => Some(0x8B00_0000),
                1 => Some(0xAA00_0000),
                4 => Some(0x8A00_0000),
                5 => Some(0xCB00_0000),
                6 => Some(0xCA00_0000),
                _ => None,
            };
            match plain {
                // Flag che nessuno legge: basta l'istruzione di ARM.
                Some(op) if !flags => {
                    a.put(op | KEEP << 16 | 3 << 5);
                }
                _ => {
                    a.mov(2, 3);
                    a.mov(3, KEEP);
                    a.mov(0, CPU);
                    a.imm(1, f as u64);
                    a.imm(4, n as u64);
                    a.call(alu as *const () as usize);
                }
            }
            if keep {
                a.mov(KEEP, 0);
                write::<B>(a, d, KEEP, n, ip);
            }
        }
        Do::Step(f, d) => {
            here(a, d);
            value::<B>(a, d, KEEP, n, ip);
            a.mov(0, CPU);
            a.imm(1, f as u64);
            a.mov(2, KEEP);
            a.imm(3, n as u64);
            a.call(step_one as *const () as usize);
            a.mov(KEEP, 0);
            write::<B>(a, d, KEEP, n, ip);
        }
        Do::Shift(f, d, k) => {
            here(a, d);
            value::<B>(a, d, KEEP, n, ip);
            value::<B>(a, k, 3, 1, ip);
            a.mov(0, CPU);
            a.imm(1, f as u64);
            a.mov(2, KEEP);
            a.imm(4, n as u64);
            a.call(shift as *const () as usize);
            a.mov(KEEP, 0);
            write::<B>(a, d, KEEP, n, ip);
        }
        Do::Imul(g, x, y) => {
            here(a, x);
            here(a, y);
            // Quello in memoria per primo: la lettura è una chiamata.
            let (first, second) = if matches!(y, Op::Mem(_)) { (y, x) } else { (x, y) };
            value::<B>(a, first, KEEP, n, ip);
            value::<B>(a, second, 2, n, ip);
            a.mov(1, KEEP);
            a.mov(0, CPU);
            a.imm(3, n as u64);
            a.call(imul as *const () as usize);
            a.mov(KEEP, 0);
            write::<B>(a, Op::Reg(g), KEEP, n, ip);
        }
        Do::Push(s) => {
            here(a, s);
            value::<B>(a, s, KEEP, 8, ip);
            push::<B>(a, KEEP, ip);
        }
        Do::Pop(g) => {
            a.ldr(AT, CPU, 8 * RSP);
            value::<B>(a, Op::Mem(Mem { base: None, index: None, disp: 0, rel: false }), KEEP, 8, ip);
            // ADD x21, x21, #8
            a.put(0x9100_2000 | AT << 5 | AT);
            a.str(AT, CPU, 8 * RSP);
            a.str(KEEP, CPU, 8 * g);
        }
        Do::Call(to) => {
            here(a, to);
            match to {
                Op::Imm(d) => a.imm(KEEP, i.next.wrapping_add(d)),
                _ => value::<B>(a, to, KEEP, 8, ip),
            }
            // `push` lo passa a `store` prima di chiamare, quindi x14 non si perde.
            a.imm(14, i.next);
            push::<B>(a, 14, ip);
            a.str(KEEP, CPU, IP);
            a.leave(0);
        }
        Do::Jmp(Op::Imm(d)) => go(a, i.next.wrapping_add(d)),
        Do::Jmp(to) => {
            here(a, to);
            value::<B>(a, to, KEEP, 8, ip);
            a.str(KEEP, CPU, IP);
            a.leave(0);
        }
        Do::Jcc(op, d) => {
            a.mov(0, CPU);
            a.imm(1, op as u64);
            a.call(cond as *const () as usize);
            let skip = a.n;
            a.put(0);
            go(a, i.next.wrapping_add(d));
            // CBZ x0 sull'altra strada.
            a.out[skip] = 0xB400_0000 | ((a.n - skip) as u32) << 5;
            go(a, i.next);
        }
        Do::Ret => {
            a.ldr(AT, CPU, 8 * RSP);
            value::<B>(a, Op::Mem(Mem { base: None, index: None, disp: 0, rel: false }), KEEP, 8, ip);
            a.put(0x9100_2000 | AT << 5 | AT);
            a.str(AT, CPU, 8 * RSP);
            a.str(KEEP, CPU, IP);
            a.leave(0);
        }
    }
}
