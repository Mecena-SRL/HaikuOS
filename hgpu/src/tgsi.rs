//! Backend virgl: traduce un programma della lingua in testo TGSI (shader di calcolo).
//!
//! Il programma passa prima da `opt`. Ogni registro `R(i)` è `TEMP[i + 1].x`, `TEMP[0]` è
//! d'appoggio; i registri costanti sono parole di `IMM`, quattro per riga; `IMM[0]` = (larghezza
//! del blocco, 31, 0, tutte le barriere di memoria).
//! `CONST[0]` porta `CONSTS` parole, sempre tutte: i parametri, poi primo filo e primo blocco.
//! Scorrimenti: il conteggio è mascherato a 31 come nell'interprete (GLSL non lo definisce oltre).
//! Divisione per zero e float oltre i limiti di un intero: l'interprete ha un valore fisso, qui
//! dipende dalla scheda (i programmi li evitano).

use crate::opt::{self, Target};
use crate::{AtomOp, BinOp, Code, Error, Mem, Op, Sys, TriOp, UnOp, BUFS, DEPTH, PARAMS, R};
use alloc::{vec, vec::Vec};

/// Parole di costanti da mandare al lancio.
pub const CONSTS: usize = PARAMS + 4;
/// Posto del primo filo e del primo blocco del lancio.
pub const FIRST: usize = PARAMS;

/// Ciò che virglrenderer non ha o che GLSL non definisce (il resto coi negativi).
const TARGET: Target = Target { native: |o| !matches!(o, Op::Un(UnOp::FToH | UnOp::HToF, ..) | Op::Bin(BinOp::IRem, ..)), imm: opt::consts, flat: false };

/// Registro d'appoggio: diventa `TEMP[0]`.
const TMP: R = R(!0);

fn temp(r: R) -> P<'static> {
    U(r.0.wrapping_add(1) as u32)
}

struct W<'a> {
    out: &'a mut [u8],
    n: usize,
    /// Dal registro `temps` in su sono costanti.
    temps: u16,
}

/// Pezzo di una riga.
#[derive(Clone, Copy)]
enum P<'a> {
    S(&'a str),
    U(u32),
    /// Registro letto (`TEMP[i].xxxx`), o la sua costante.
    R(R),
    /// Parola `k` di una tabella a righe di quattro (`IMM[1 + k/4]`, `CONST[0][k/4]`).
    At(&'a str, usize),
    /// Memoria: `BUFFER[b]` o `MEMORY[0]`.
    M(Mem),
}
use P::{At, M, S, U};

impl W<'_> {
    fn put(&mut self, ps: &[P]) -> Result<(), Error> {
        for p in ps {
            match *p {
                S(s) => {
                    let end = self.n + s.len();
                    self.out.get_mut(self.n..end).ok_or(Error::Space)?.copy_from_slice(s.as_bytes());
                    self.n = end;
                }
                U(v) => {
                    let mut d = [0u8; 10];
                    let (mut i, mut v) = (d.len(), v);
                    while v > 0 || i == d.len() {
                        i -= 1;
                        d[i] = b'0' + (v % 10) as u8;
                        v /= 10;
                    }
                    self.put(&[S(core::str::from_utf8(&d[i..]).unwrap_or("0"))])?;
                }
                P::R(r) if r != TMP && r.0 >= self.temps => self.put(&[At("IMM[", IMM0 + (r.0 - self.temps) as usize)])?,
                P::R(r) => self.put(&[S("TEMP["), temp(r), S("].xxxx")])?,
                At(t, k) => self.put(&[S(t), U(k as u32 / 4), S(["].xxxx", "].yyyy", "].zzzz", "].wwww"][k % 4])])?,
                M(Mem::Buf(b)) => self.put(&[S("BUFFER["), U(b as u32), S("]")])?,
                M(Mem::Group) => self.put(&[S("MEMORY[0]")])?,
            }
        }
        Ok(())
    }

    /// `NOME TEMP[d].x, …`: una riga intera.
    fn op(&mut self, name: &str, d: R, src: &[P]) -> Result<(), Error> {
        self.put(&[S(name), S(" TEMP["), temp(d), S("].x")])?;
        for &p in src {
            self.put(&[S(", "), p])?;
        }
        self.put(&[S("\n")])
    }
}

const CONST: &str = "CONST[0][";
/// Le costanti cominciano dalla riga 1 di `IMM`.
const IMM0: usize = 4;

/// Il programma con davanti l'azzeramento della memoria del blocco: la scheda la lascia com'era,
/// anche dopo un'altra app.
pub(crate) fn clear(p: Code<'_>) -> Option<(Vec<Op>, u16)> {
    let n = p.regs() as u16;
    let [lid, two, at, end, step, zero, stop] = core::array::from_fn(|i| R(n + i as u16));
    let mut ops = vec![
        Op::Sys(lid, Sys::Lid),
        Op::Const(two, 2),
        Op::Const(end, 4 * p.group()),
        Op::Const(step, 4 * p.block()),
        Op::Const(zero, 0),
        Op::Bin(BinOp::Shl, at, lid, two),
        Op::Loop,
        Op::Bin(BinOp::Ge, stop, at, end),
        Op::BreakIf(stop),
        Op::Store(Mem::Group, at, zero),
        Op::Bin(BinOp::Add, at, at, step),
        Op::EndLoop,
        Op::Barrier,
    ];
    ops.extend(p.ops());
    (p.group() > 0).then_some((ops, n + 7))
}

/// Scrive in `out` il testo TGSI del programma; restituisce i byte scritti (senza zero finale).
pub fn emit(p: Code<'_>, out: &mut [u8]) -> Result<usize, Error> {
    let clean = clear(p);
    let t = opt::tune(clean.as_ref().map_or(p, |(ops, regs)| Code { ops, regs: *regs, ..p }), TARGET)?;
    let (p, tmp) = (t.code(), TMP);
    let ops = p.ops();
    // virglrenderer dà un tipo solo a tutta una memoria: minimi e massimi con e senza segno no.
    let minmax = |m: Mem, signed: bool| ops.iter().any(|o| matches!(*o, Op::Atom(a, _, n, ..) if n == m && if signed { matches!(a, AtomOp::IMin | AtomOp::IMax) } else { matches!(a, AtomOp::Min | AtomOp::Max) }));
    if ops.iter().filter_map(|o| o.mem()).any(|m| minmax(m, true) && minmax(m, false)) {
        return Err(Error::Unsupported);
    }
    let w = &mut W { out, n: 0, temps: t.temps };
    w.put(&[S("COMP\nPROPERTY CS_FIXED_BLOCK_WIDTH "), U(p.block())])?;
    w.put(&[S("\nPROPERTY CS_FIXED_BLOCK_HEIGHT 1\nPROPERTY CS_FIXED_BLOCK_DEPTH 1\nDCL SV[0], THREAD_ID\nDCL SV[1], BLOCK_ID\n")])?;
    // Sempre dal primo: virglrenderer numera i buffer da quello più basso dichiarato, ma li lega
    // col loro numero.
    let bufs = (0..BUFS as u8).rev().find(|b| ops.iter().any(|o| o.mem() == Some(Mem::Buf(*b)))).map_or(0, |b| b + 1);
    for b in 0..bufs {
        w.put(&[S("DCL "), M(Mem::Buf(b)), S("\n")])?;
    }
    if p.group() > 0 {
        w.put(&[S("DCL MEMORY[0], SHARED\n")])?;
    }
    w.put(&[S("DCL CONST[0][0.."), U((CONSTS / 4 - 1) as u32), S("]\nDCL TEMP[0.."), U(t.temps as u32 + DEPTH as u32), S("]\nIMM[0] UINT32 {"), U(p.block()), S(", 31, 0, 31}\n")])?;
    // Prima i registri costanti, poi i valori che vanno in una variabile.
    let mut vals = vec![0; p.regs() - t.temps as usize];
    for o in ops {
        match *o {
            Op::Const(d, v) if d.0 >= t.temps => vals[(d.0 - t.temps) as usize] = v,
            Op::Const(_, v) => vals.push(v),
            _ => {}
        }
    }
    for (i, v) in vals.chunks(4).enumerate() {
        let k = |i: usize| U(v.get(i).copied().unwrap_or(0));
        w.put(&[S("IMM["), U(i as u32 + 1), S("] UINT32 {"), k(0), S(", "), k(1), S(", "), k(2), S(", "), k(3), S("}\n")])?;
    }
    let mut k = IMM0 + p.regs() - t.temps as usize;
    // virglrenderer ignora CONT. Un ciclo con un salto al giro dopo diventa doppio: quello dentro
    // fa un giro solo, il salto ne esce, e un segno dice a quello fuori se era un'uscita vera.
    let to = p.jumps();
    let mut loops: Vec<Option<R>> = Vec::new();
    for (i, op) in ops.iter().enumerate() {
        let r = P::R;
        match *op {
            Op::Const(d, _) if d.0 >= t.temps => {}
            Op::Const(d, _) => {
                w.op("MOV", d, &[At("IMM[", k)])?;
                k += 1;
            }
            Op::Param(d, i) => w.op("UADD", d, &[At(CONST, i as usize), At("IMM[", 2)])?,
            Op::Sys(d, Sys::Gid) => {
                w.op("UMAD", d, &[S("SV[1].xxxx"), At("IMM[", 0), S("SV[0].xxxx")])?;
                w.op("UADD", d, &[r(d), At(CONST, FIRST)])?;
            }
            Op::Sys(d, Sys::Lid) => w.op("MOV", d, &[S("SV[0].xxxx")])?,
            Op::Sys(d, Sys::Group) => w.op("UADD", d, &[S("SV[1].xxxx"), At(CONST, FIRST + 1)])?,
            Op::Un(o, d, a) => {
                let name = match o {
                    UnOp::Mov => "MOV",
                    UnOp::Not => "NOT",
                    UnOp::Ones => "POPC",
                    UnOp::Msb => "UMSB",
                    UnOp::Lsb => "LSB",
                    UnOp::Rev => "BREV",
                    UnOp::FFloor => "FLR",
                    UnOp::FCeil => "CEIL",
                    UnOp::FTrunc => "TRUNC",
                    UnOp::FRound => "ROUND",
                    UnOp::FSqrt => "SQRT",
                    UnOp::FRcp => "RCP",
                    UnOp::FRsq => "RSQ",
                    UnOp::FExp2 => "EX2",
                    UnOp::FLog2 => "LG2",
                    UnOp::FSin => "SIN",
                    UnOp::FCos => "COS",
                    UnOp::FToI => "F2I",
                    UnOp::FToU => "F2U",
                    UnOp::IToF => "I2F",
                    UnOp::UToF => "U2F",
                    UnOp::FToH | UnOp::HToF => return Err(Error::Unsupported), // le toglie `TARGET`
                    // Il segno è un modificatore dell'operando.
                    UnOp::FNeg => {
                        w.put(&[S("MOV TEMP["), temp(d), S("].x, -"), r(a), S("\n")])?;
                        continue;
                    }
                    UnOp::FAbs => {
                        w.put(&[S("MOV TEMP["), temp(d), S("].x, |"), r(a), S("|\n")])?;
                        continue;
                    }
                };
                w.op(name, d, &[r(a)])?;
            }
            Op::Bin(o, d, a, b) => {
                let name = match o {
                    BinOp::Add => "UADD",
                    BinOp::Mul => "UMUL",
                    BinOp::MulHi => "UMUL_HI",
                    BinOp::IMulHi => "IMUL_HI",
                    BinOp::Div => "UDIV",
                    BinOp::IDiv => "IDIV",
                    BinOp::Rem => "UMOD",
                    BinOp::And => "AND",
                    BinOp::Or => "OR",
                    BinOp::Xor => "XOR",
                    BinOp::Eq => "USEQ",
                    BinOp::Ne => "USNE",
                    BinOp::Lt => "USLT",
                    BinOp::Ge => "USGE",
                    BinOp::ILt => "ISLT",
                    BinOp::IGe => "ISGE",
                    BinOp::Min => "UMIN",
                    BinOp::Max => "UMAX",
                    BinOp::IMin => "IMIN",
                    BinOp::IMax => "IMAX",
                    BinOp::FAdd => "ADD",
                    BinOp::FMul => "MUL",
                    BinOp::FDiv => "DIV",
                    BinOp::FMin => "MIN",
                    BinOp::FMax => "MAX",
                    BinOp::FEq => "FSEQ",
                    BinOp::FNe => "FSNE",
                    BinOp::FLt => "FSLT",
                    BinOp::FGe => "FSGE",
                    BinOp::Sub => {
                        w.op("INEG", tmp, &[r(b)])?;
                        w.op("UADD", d, &[r(a), r(tmp)])?;
                        continue;
                    }
                    BinOp::IRem => return Err(Error::Unsupported),
                    BinOp::FSub => {
                        w.put(&[S("ADD TEMP["), temp(d), S("].x, "), r(a), S(", -"), r(b), S("\n")])?;
                        continue;
                    }
                    BinOp::Shl | BinOp::Shr | BinOp::Sar => {
                        // Una costante sta già sotto 32.
                        let by = if b.0 >= t.temps { b } else { tmp };
                        if by == tmp {
                            w.op("AND", tmp, &[r(b), At("IMM[", 1)])?;
                        }
                        let name = match o {
                            BinOp::Shl => "SHL",
                            BinOp::Shr => "USHR",
                            _ => "ISHR",
                        };
                        w.op(name, d, &[r(a), r(by)])?;
                        continue;
                    }
                };
                w.op(name, d, &[r(a), r(b)])?;
            }
            Op::Tri(o, d, a, b, c) => {
                let name = match o {
                    TriOp::Mad => "UMAD",
                    TriOp::FMad => "MAD",
                    TriOp::Sel => "UCMP",
                };
                w.op(name, d, &[r(a), r(b), r(c)])?;
            }
            Op::Load(d, m, a) => w.op("LOAD", d, &[M(m), r(a)])?,
            Op::Store(m, a, v) => w.put(&[S("STORE "), M(m), S(".x, "), r(a), S(", "), r(v), S("\n")])?,
            Op::Atom(o, d, m, a, v) => {
                let name = match o {
                    AtomOp::Add => "ATOMUADD",
                    AtomOp::And => "ATOMAND",
                    AtomOp::Or => "ATOMOR",
                    AtomOp::Xor => "ATOMXOR",
                    AtomOp::Min => "ATOMUMIN",
                    AtomOp::Max => "ATOMUMAX",
                    AtomOp::IMin => "ATOMIMIN",
                    AtomOp::IMax => "ATOMIMAX",
                    AtomOp::Swap => "ATOMXCHG",
                };
                w.op(name, d, &[M(m), r(a), r(v)])?;
            }
            Op::Cas(d, m, a, old, new) => w.op("ATOMCAS", d, &[M(m), r(a), r(old), r(new)])?,
            Op::Barrier => w.put(&[S("MEMBAR "), At("IMM[", 3), S("\nBARRIER\n")])?,
            Op::Loop => {
                let twice = ops[i..to[i] as usize].iter().zip(&to[i..]).any(|(o, t)| matches!(o, Op::NextIf(_)) && *t == i as u32);
                let sign = R(t.temps + loops.len() as u16);
                if twice {
                    w.put(&[S("MOV TEMP["), temp(sign), S("].x, "), At("IMM[", 2), S("\nBGNLOOP\n")])?;
                }
                w.put(&[S("BGNLOOP\n")])?;
                loops.push(twice.then_some(sign));
            }
            Op::EndLoop => {
                if let Some(sign) = loops.pop().flatten() {
                    w.put(&[S("BRK\nENDLOOP\nUIF TEMP["), temp(sign), S("].xxxx\nBRK\nENDIF\n")])?;
                }
                w.put(&[S("ENDLOOP\n")])?;
            }
            Op::BreakIf(c) | Op::NextIf(c) => {
                if let (Op::BreakIf(_), Some(&Some(sign))) = (op, loops.last()) {
                    w.put(&[S("MOV TEMP["), temp(sign), S("].x, "), r(c), S("\n")])?;
                }
                w.put(&[S("UIF "), r(c), S("\nBRK\nENDIF\n")])?;
            }
            Op::If(c) => w.put(&[S("UIF "), r(c), S("\n")])?,
            Op::Else => w.put(&[S("ELSE\n")])?,
            Op::EndIf => w.put(&[S("ENDIF\n")])?,
        }
    }
    w.put(&[S("END\n")])?;
    Ok(w.n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Program;

    #[test]
    fn testo_di_un_programma_piccolo() {
        let mut p = Program::<32>::new();
        p.block = 32;
        let g = p.gid();
        let four = p.konst(4);
        let a = p.mul(g, four);
        let x = p.param(5);
        let y = p.sub(x, g);
        let z = p.shr(y, four);
        let f = p.fneg(z);
        let f = p.fsub(f, y);
        p.begin_loop();
        p.next_if(f);
        p.atom(AtomOp::Add, Mem::Buf(1), a, four);
        p.break_if(z);
        p.end_loop();
        p.store(1, a, z);
        let mut out = [0u8; 2048];
        let n = emit(p.code().unwrap(), &mut out).unwrap();
        let t = core::str::from_utf8(&out[..n]).unwrap();
        let want = "COMP
PROPERTY CS_FIXED_BLOCK_WIDTH 32
PROPERTY CS_FIXED_BLOCK_HEIGHT 1
PROPERTY CS_FIXED_BLOCK_DEPTH 1
DCL SV[0], THREAD_ID
DCL SV[1], BLOCK_ID
DCL BUFFER[0]
DCL BUFFER[1]
DCL CONST[0][0..8]
DCL TEMP[0..20]
IMM[0] UINT32 {32, 31, 0, 31}
IMM[1] UINT32 {4, 2, 0, 0}
UMAD TEMP[1].x, SV[1].xxxx, IMM[0].xxxx, SV[0].xxxx
UADD TEMP[1].x, TEMP[1].xxxx, CONST[0][8].xxxx
SHL TEMP[2].x, TEMP[1].xxxx, IMM[1].yyyy
UADD TEMP[3].x, CONST[0][1].yyyy, IMM[0].zzzz
INEG TEMP[0].x, TEMP[1].xxxx
UADD TEMP[1].x, TEMP[3].xxxx, TEMP[0].xxxx
USHR TEMP[3].x, TEMP[1].xxxx, IMM[1].xxxx
MOV TEMP[4].x, -TEMP[3].xxxx
ADD TEMP[1].x, TEMP[4].xxxx, -TEMP[1].xxxx
MOV TEMP[5].x, IMM[0].zzzz
BGNLOOP
BGNLOOP
UIF TEMP[1].xxxx
BRK
ENDIF
ATOMUADD TEMP[4].x, BUFFER[1], TEMP[2].xxxx, IMM[1].xxxx
MOV TEMP[5].x, TEMP[3].xxxx
UIF TEMP[3].xxxx
BRK
ENDIF
BRK
ENDLOOP
UIF TEMP[5].xxxx
BRK
ENDIF
ENDLOOP
STORE BUFFER[1].x, TEMP[2].xxxx, TEMP[3].xxxx
END
";
        assert_eq!(t, want);
        assert_eq!(emit(p.code().unwrap(), &mut [0u8; 100]), Err(Error::Space));
    }
}
