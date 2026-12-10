//! Backend virgl: traduce un programma della lingua in testo TGSI (shader di calcolo).
//!
//! Ogni registro `R(i)` è `TEMP[i].x`; `TEMP[regs]` è d'appoggio. Le costanti vanno in `IMM`,
//! quattro per riga; `IMM[0]` = (larghezza del blocco, 31, 0, 0). I parametri sono `CONST[0]`.
//! Scorrimenti: il conteggio è mascherato a 31 come nell'interprete (GLSL non lo definisce oltre).
//! Divisione per zero: l'interprete dà `!0`, la GPU non lo garantisce (i programmi la evitano).

use crate::{Error, Op, Program, BUFS, PARAMS};

struct W<'a> {
    out: &'a mut [u8],
    n: usize,
}

impl W<'_> {
    fn s(&mut self, s: &str) -> Result<(), Error> {
        let end = self.n + s.len();
        self.out.get_mut(self.n..end).ok_or(Error::Space)?.copy_from_slice(s.as_bytes());
        self.n = end;
        Ok(())
    }
    fn u(&mut self, mut v: u32) -> Result<(), Error> {
        let mut d = [0u8; 10];
        let mut i = d.len();
        loop {
            i -= 1;
            d[i] = b'0' + (v % 10) as u8;
            v /= 10;
            if v == 0 {
                break;
            }
        }
        self.s(core::str::from_utf8(&d[i..]).unwrap_or("0"))
    }
    /// `TEMP[i].x` (dest) o `TEMP[i].xxxx` (sorgente).
    fn t(&mut self, i: usize, src: bool) -> Result<(), Error> {
        self.s("TEMP[")?;
        self.u(i as u32)?;
        self.s(if src { "].xxxx" } else { "].x" })
    }
    /// `OP d, a, b[, c]`.
    fn op(&mut self, name: &str, d: usize, srcs: &[usize]) -> Result<(), Error> {
        self.s(name)?;
        self.s(" ")?;
        self.t(d, false)?;
        for &a in srcs {
            self.s(", ")?;
            self.t(a, true)?;
        }
        self.s("\n")
    }
}

const SW: [&str; 4] = ["xxxx", "yyyy", "zzzz", "wwww"];

/// Scrive in `out` il testo TGSI del programma; restituisce i byte scritti (senza zero finale).
pub fn emit<const N: usize>(p: &Program<N>, out: &mut [u8]) -> Result<usize, Error> {
    p.check()?;
    let ops = p.ops();
    let s = p.regs(); // registro d'appoggio
    let mut w = W { out, n: 0 };
    w.s("COMP\nPROPERTY CS_FIXED_BLOCK_WIDTH ")?;
    w.u(p.block)?;
    w.s("\nPROPERTY CS_FIXED_BLOCK_HEIGHT 1\nPROPERTY CS_FIXED_BLOCK_DEPTH 1\nDCL SV[0], THREAD_ID\nDCL SV[1], BLOCK_ID\n")?;
    let mut used = [false; BUFS];
    for op in ops {
        if let Op::Load(_, b, _) | Op::Store(b, _, _) = *op {
            used[b as usize] = true;
        }
    }
    for (b, _) in used.iter().enumerate().filter(|x| *x.1) {
        w.s("DCL BUFFER[")?;
        w.u(b as u32)?;
        w.s("]\n")?;
    }
    w.s("DCL CONST[0][0..")?;
    w.u((PARAMS / 4 - 1) as u32)?;
    w.s("]\nDCL TEMP[0..")?;
    w.u(s as u32)?;
    w.s("]\nIMM[0] UINT32 {")?;
    w.u(p.block)?;
    w.s(", 31, 0, 0}\n")?;
    // Costanti, quattro per riga, nell'ordine del programma.
    let consts = ops.iter().filter_map(|o| if let Op::Const(_, v) = o { Some(*v) } else { None });
    let mut k = 0;
    for v in consts {
        if k % 4 == 0 {
            w.s("IMM[")?;
            w.u(1 + k / 4)?;
            w.s("] UINT32 {")?;
        } else {
            w.s(", ")?;
        }
        w.u(v)?;
        k += 1;
        if k % 4 == 0 {
            w.s("}\n")?;
        }
    }
    if k % 4 != 0 {
        for _ in k % 4..4 {
            w.s(", 0")?;
        }
        w.s("}\n")?;
    }
    let mut k = 0usize;
    for op in ops {
        let r = |x: crate::R| x.0 as usize;
        match *op {
            Op::Const(d, _) => {
                w.s("MOV ")?;
                w.t(r(d), false)?;
                w.s(", IMM[")?;
                w.u(1 + k as u32 / 4)?;
                w.s("].")?;
                w.s(SW[k % 4])?;
                w.s("\n")?;
                k += 1;
            }
            Op::Param(d, i) => {
                w.s("UADD ")?;
                w.t(r(d), false)?;
                w.s(", CONST[0][")?;
                w.u(i as u32 / 4)?;
                w.s("].")?;
                w.s(SW[i as usize % 4])?;
                w.s(", IMM[0].zzzz\n")?;
            }
            Op::Gid(d) => {
                w.s("UMAD ")?;
                w.t(r(d), false)?;
                w.s(", SV[1].xxxx, IMM[0].xxxx, SV[0].xxxx\n")?;
            }
            Op::Mov(d, a) => w.op("MOV", r(d), &[r(a)])?,
            Op::Add(d, a, b) => w.op("UADD", r(d), &[r(a), r(b)])?,
            Op::FAdd(d, a, b) => w.op("ADD", r(d), &[r(a), r(b)])?,
            Op::FMul(d, a, b) => w.op("MUL", r(d), &[r(a), r(b)])?,
            Op::Sub(d, a, b) => {
                w.op("INEG", s, &[r(b)])?;
                w.op("UADD", r(d), &[r(a), s])?;
            }
            Op::Mul(d, a, b) => w.op("UMUL", r(d), &[r(a), r(b)])?,
            Op::MulHi(d, a, b) => w.op("UMUL_HI", r(d), &[r(a), r(b)])?,
            Op::Mad(d, a, b, c) => w.op("UMAD", r(d), &[r(a), r(b), r(c)])?,
            Op::And(d, a, b) => w.op("AND", r(d), &[r(a), r(b)])?,
            Op::Or(d, a, b) => w.op("OR", r(d), &[r(a), r(b)])?,
            Op::Xor(d, a, b) => w.op("XOR", r(d), &[r(a), r(b)])?,
            Op::Shl(d, a, b) | Op::Shr(d, a, b) => {
                w.s("AND ")?;
                w.t(s, false)?;
                w.s(", ")?;
                w.t(r(b), true)?;
                w.s(", IMM[0].yyyy\n")?;
                w.op(if matches!(op, Op::Shl(..)) { "SHL" } else { "USHR" }, r(d), &[r(a), s])?;
            }
            Op::Lt(d, a, b) => w.op("USLT", r(d), &[r(a), r(b)])?,
            Op::Ge(d, a, b) => w.op("USGE", r(d), &[r(a), r(b)])?,
            Op::Div(d, a, b) => w.op("UDIV", r(d), &[r(a), r(b)])?,
            Op::IDiv(d, a, b) => w.op("IDIV", r(d), &[r(a), r(b)])?,
            Op::ILt(d, a, b) => w.op("ISLT", r(d), &[r(a), r(b)])?,
            Op::IGe(d, a, b) => w.op("ISGE", r(d), &[r(a), r(b)])?,
            Op::IMin(d, a, b) => w.op("IMIN", r(d), &[r(a), r(b)])?,
            Op::IMax(d, a, b) => w.op("IMAX", r(d), &[r(a), r(b)])?,
            Op::Load(d, b, a) => {
                w.s("LOAD ")?;
                w.t(r(d), false)?;
                w.s(", BUFFER[")?;
                w.u(b as u32)?;
                w.s("], ")?;
                w.t(r(a), true)?;
                w.s("\n")?;
            }
            Op::Store(b, a, v) => {
                w.s("STORE BUFFER[")?;
                w.u(b as u32)?;
                w.s("].x, ")?;
                w.t(r(a), true)?;
                w.s(", ")?;
                w.t(r(v), true)?;
                w.s("\n")?;
            }
            Op::Loop => w.s("BGNLOOP\n")?,
            Op::EndLoop => w.s("ENDLOOP\n")?,
            Op::BreakIf(c) => {
                w.s("UIF ")?;
                w.t(r(c), true)?;
                w.s("\nBRK\nENDIF\n")?;
            }
            Op::If(c) => {
                w.s("UIF ")?;
                w.t(r(c), true)?;
                w.s("\n")?;
            }
            Op::EndIf => w.s("ENDIF\n")?,
        }
    }
    w.s("END\n")?;
    Ok(w.n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn testo_di_un_programma_piccolo() {
        let mut p = Program::<16>::new();
        p.block = 32;
        let g = p.gid();
        let four = p.konst(4);
        let a = p.mul(g, four);
        let x = p.param(5);
        let y = p.sub(x, g);
        let z = p.shr(y, four);
        p.begin_loop();
        p.break_if(z);
        p.end_loop();
        p.store(1, a, z);
        let mut out = [0u8; 2048];
        let n = emit(&p, &mut out).unwrap();
        let t = core::str::from_utf8(&out[..n]).unwrap();
        let want = "COMP
PROPERTY CS_FIXED_BLOCK_WIDTH 32
PROPERTY CS_FIXED_BLOCK_HEIGHT 1
PROPERTY CS_FIXED_BLOCK_DEPTH 1
DCL SV[0], THREAD_ID
DCL SV[1], BLOCK_ID
DCL BUFFER[1]
DCL CONST[0][0..3]
DCL TEMP[0..6]
IMM[0] UINT32 {32, 31, 0, 0}
IMM[1] UINT32 {4, 0, 0, 0}
UMAD TEMP[0].x, SV[1].xxxx, IMM[0].xxxx, SV[0].xxxx
MOV TEMP[1].x, IMM[1].xxxx
UMUL TEMP[2].x, TEMP[0].xxxx, TEMP[1].xxxx
UADD TEMP[3].x, CONST[0][1].yyyy, IMM[0].zzzz
INEG TEMP[6].x, TEMP[0].xxxx
UADD TEMP[4].x, TEMP[3].xxxx, TEMP[6].xxxx
AND TEMP[6].x, TEMP[1].xxxx, IMM[0].yyyy
USHR TEMP[5].x, TEMP[4].xxxx, TEMP[6].xxxx
BGNLOOP
UIF TEMP[5].xxxx
BRK
ENDIF
ENDLOOP
STORE BUFFER[1].x, TEMP[2].xxxx, TEMP[5].xxxx
END
";
        assert_eq!(t, want);
        assert_eq!(emit(&p, &mut [0u8; 100]), Err(Error::Space));
    }
}
