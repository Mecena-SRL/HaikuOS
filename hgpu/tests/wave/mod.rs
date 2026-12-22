//! Simulatore di un gruppo di onde RDNA (GFX10): legge le istruzioni dai bit e le esegue corsia per
//! corsia. Ferma la prova se un'onda usa un dato prima che arrivi, chiede ciò che la scheda non sa
//! fare o inciampa in un difetto noto delle RDNA 1.
#![allow(dead_code)]
use haiku_gpu::{AtomOp, BinOp as B, UnOp as U};
use std::collections::{HashMap, VecDeque};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Sop2,
    Sopk,
    Sop1,
    Sopp,
    Smem,
    Vop1,
    Vop2,
    Vopc,
    Vop3,
    Ds,
    Mubuf,
}
use Kind::*;

type Eval = fn([u32; 3]) -> u32;

/// Un'istruzione, letta dai bit. Gli operandi hanno i numeri della scheda: da 256 in su i registri
/// dei fili, sotto 128 quelli dell'onda, 255 la costante in coda.
#[derive(Clone)]
pub struct Ins {
    pub kind: Kind,
    pub op: u32,
    pub name: &'static str,
    pub eval: Eval,
    pub d: u32,
    pub s: Vec<u32>,
    pub tail: u32,
    pub neg: u32,
    /// Numero dentro l'istruzione; per un buffer il suo descrittore.
    pub imm: u32,
    pub glc: bool,
    pub size: usize,
}

pub const VCC: usize = 106;
pub const EXEC: usize = 126;

fn f(v: u32) -> f32 {
    f32::from_bits(v)
}
fn float(v: f32) -> u32 {
    v.to_bits()
}

/// Come sulla scheda: con +0 e -0 il minimo è -0 e il massimo +0.
fn min(a: u32, b: u32) -> u32 {
    match (f(a), f(b)) {
        (x, _) if x.is_nan() => b,
        (_, y) if y.is_nan() => a,
        (x, y) if x == y => a | b,
        (x, y) => if x < y { a } else { b },
    }
}
fn max(a: u32, b: u32) -> u32 {
    match (f(a), f(b)) {
        (x, y) if x == y => a & b,
        _ => min(a ^ 1 << 31, b ^ 1 << 31) ^ 1 << 31,
    }
}
fn small(a: u32, b: u32) -> u32 {
    (a & 0xff_ffff).wrapping_mul(b & 0xff_ffff)
}
/// Il segno e il resto di un NaN passano.
fn half(a: u32) -> u32 {
    if f(a).is_nan() { a >> 16 & 0x8000 | 0x7e00 | a >> 13 & 0x1ff } else { U::FToH.eval(a) }
}

/// a × b + c senza errore, con l'ultimo bit che ricorda se qualcosa è rimasto fuori: arrotondarlo
/// dopo a 24 bit dà il numero giusto.
fn wide(a: f32, b: f32, c: f32) -> f64 {
    let (p, c) = (a as f64 * b as f64, c as f64);
    let s = p + c;
    let v = s - p;
    let rest = (p - (s - v)) + (c - v);
    if rest == 0.0 || !s.is_finite() || s.to_bits() & 1 == 1 {
        return s;
    }
    f64::from_bits(if (rest > 0.0) == (s > 0.0) { s.to_bits() + 1 } else { s.to_bits() - 1 })
}
fn fma(a: u32, b: u32, c: u32) -> u32 {
    float(f(a).mul_add(f(b), f(c)))
}
fn exponent(v: u32) -> i32 {
    (v >> 23 & 255) as i32
}
fn tiny(v: f32) -> bool {
    v != 0.0 && v.abs() < f32::MIN_POSITIVE
}
/// Divisione, primo passo: `s` è uno dei due numeri, portato dove il conto riesce. In più dice se
/// alla fine va rimessa la scala.
fn div_scale([s, den, num]: [u32; 3]) -> (u32, bool) {
    let (n, d) = (f(num), f(den));
    let by = |v: f32| float((f(s) as f64 * v as f64) as f32);
    let (up, down) = (2f32.powi(64), 2f32.powi(-64));
    // Il quoziente visto dalla scheda: lontano da tutti i limiti il float a 64 bit basta.
    let (one, q) = (1.0 / d as f64, n as f64 / d as f64);
    let tiny = |v: f64| v != 0.0 && v.abs() < f32::MIN_POSITIVE as f64;
    if n == 0.0 || d == 0.0 {
        (float(f32::NAN), false)
    } else if exponent(num) - exponent(den) >= 96 {
        (if s == den { by(up) } else { s }, true)
    } else if tiny(d as f64) {
        (by(up), false)
    } else if tiny(one) && tiny(q) {
        // Il manuale scrive 64: col resto del metodo torna solo -64.
        (if s == den { by(down) } else { s }, true)
    } else if tiny(one) {
        (by(down), false)
    } else if tiny(q) {
        (if s == num { by(up) } else { s }, true)
    } else if exponent(num) <= 23 {
        (by(up), false)
    } else {
        (s, false)
    }
}
fn div_fmas([a, b, c]: [u32; 3], scale: bool) -> u32 {
    let by = 2f64.powi(match scale {
        false => 0,
        _ if exponent(c) > 127 => 64,
        _ => -64,
    });
    float((wide(f(a), f(b), f(c)) * by) as f32)
}
/// Ultimo passo: i casi speciali e il segno.
fn div_fixup([q, den, num]: [u32; 3]) -> u32 {
    let (n, d) = (f(num), f(den));
    let sign = (den ^ num) & 1 << 31;
    if n.is_nan() || d.is_nan() || n == 0.0 && d == 0.0 || n.is_infinite() && d.is_infinite() {
        float(f32::NAN)
    } else if d == 0.0 || n.is_infinite() {
        sign | float(f32::INFINITY)
    } else if d.is_infinite() || n == 0.0 {
        sign
    } else {
        sign | q & !(1 << 31)
    }
}

const NONE: Eval = |_| panic!("istruzione speciale");

/// Istruzioni dei fili col numero della forma lunga: le corte a due operandi stanno a 0x100, quelle a
/// uno a 0x180.
const VALU: &[(u32, &str, usize, Eval)] = &[
    (0x01, "v_cmp_lt_f32", 2, |s| B::FLt.eval(s[0], s[1])),
    (0x02, "v_cmp_eq_f32", 2, |s| B::FEq.eval(s[0], s[1])),
    (0x03, "v_cmp_le_f32", 2, |s| B::FGe.eval(s[1], s[0])),
    (0x04, "v_cmp_gt_f32", 2, |s| B::FLt.eval(s[1], s[0])),
    (0x06, "v_cmp_ge_f32", 2, |s| B::FGe.eval(s[0], s[1])),
    (0x08, "v_cmp_u_f32", 2, |s| (f(s[0]).is_nan() || f(s[1]).is_nan()) as u32),
    (0x0d, "v_cmp_neq_f32", 2, |s| B::FNe.eval(s[0], s[1])),
    (0x81, "v_cmp_lt_i32", 2, |s| B::ILt.eval(s[0], s[1])),
    (0x83, "v_cmp_le_i32", 2, |s| B::IGe.eval(s[1], s[0])),
    (0x84, "v_cmp_gt_i32", 2, |s| B::ILt.eval(s[1], s[0])),
    (0x86, "v_cmp_ge_i32", 2, |s| B::IGe.eval(s[0], s[1])),
    (0xc1, "v_cmp_lt_u32", 2, |s| B::Lt.eval(s[0], s[1])),
    (0xc2, "v_cmp_eq_u32", 2, |s| B::Eq.eval(s[0], s[1])),
    (0xc3, "v_cmp_le_u32", 2, |s| B::Ge.eval(s[1], s[0])),
    (0xc4, "v_cmp_gt_u32", 2, |s| B::Lt.eval(s[1], s[0])),
    (0xc5, "v_cmp_ne_u32", 2, |s| B::Ne.eval(s[0], s[1])),
    (0xc6, "v_cmp_ge_u32", 2, |s| B::Ge.eval(s[0], s[1])),
    (CNDMASK, "v_cndmask_b32", 2, NONE),
    (0x103, "v_add_f32", 2, |s| B::FAdd.eval(s[0], s[1])),
    (0x104, "v_sub_f32", 2, |s| B::FSub.eval(s[0], s[1])),
    (0x105, "v_subrev_f32", 2, |s| B::FSub.eval(s[1], s[0])),
    (0x108, "v_mul_f32", 2, |s| B::FMul.eval(s[0], s[1])),
    (0x10b, "v_mul_u32_u24", 2, |s| small(s[0], s[1])),
    (0x10f, "v_min_f32", 2, |s| min(s[0], s[1])),
    (0x110, "v_max_f32", 2, |s| max(s[0], s[1])),
    (0x111, "v_min_i32", 2, |s| B::IMin.eval(s[0], s[1])),
    (0x112, "v_max_i32", 2, |s| B::IMax.eval(s[0], s[1])),
    (0x113, "v_min_u32", 2, |s| B::Min.eval(s[0], s[1])),
    (0x114, "v_max_u32", 2, |s| B::Max.eval(s[0], s[1])),
    (0x116, "v_lshrrev_b32", 2, |s| B::Shr.eval(s[1], s[0])),
    (0x118, "v_ashrrev_i32", 2, |s| B::Sar.eval(s[1], s[0])),
    (0x11a, "v_lshlrev_b32", 2, |s| B::Shl.eval(s[1], s[0])),
    (0x11b, "v_and_b32", 2, |s| s[0] & s[1]),
    (0x11c, "v_or_b32", 2, |s| s[0] | s[1]),
    (0x11d, "v_xor_b32", 2, |s| s[0] ^ s[1]),
    (0x125, "v_add_nc_u32", 2, |s| s[0].wrapping_add(s[1])),
    (0x126, "v_sub_nc_u32", 2, |s| s[0].wrapping_sub(s[1])),
    (0x127, "v_subrev_nc_u32", 2, |s| s[1].wrapping_sub(s[0])),
    (ADDC, "v_add_co_ci_u32", 2, NONE),
    (0x143, "v_mad_u32_u24", 3, |s| small(s[0], s[1]).wrapping_add(s[2])),
    (FMA, "v_fma_f32", 3, NONE),
    (0x15f, "v_div_fixup_f32", 3, div_fixup),
    (0x169, "v_mul_lo_u32", 2, |s| s[0].wrapping_mul(s[1])),
    (0x16a, "v_mul_hi_u32", 2, |s| B::MulHi.eval(s[0], s[1])),
    (0x16c, "v_mul_hi_i32", 2, |s| B::IMulHi.eval(s[0], s[1])),
    (DIV_SCALE, "v_div_scale_f32", 3, NONE),
    (DIV_FMAS, "v_div_fmas_f32", 3, NONE),
    (0x181, "v_mov_b32", 1, |s| s[0]),
    (0x185, "v_cvt_f32_i32", 1, |s| U::IToF.eval(s[0])),
    (0x186, "v_cvt_f32_u32", 1, |s| U::UToF.eval(s[0])),
    (0x187, "v_cvt_u32_f32", 1, |s| U::FToU.eval(s[0])),
    (0x188, "v_cvt_i32_f32", 1, |s| U::FToI.eval(s[0])),
    (TO_HALF, "v_cvt_f16_f32", 1, |s| half(s[0])),
    (FROM_HALF, "v_cvt_f32_f16", 1, |s| U::HToF.eval(s[0] & 0xffff)),
    (0x1a1, "v_trunc_f32", 1, |s| U::FTrunc.eval(s[0])),
    (0x1a2, "v_ceil_f32", 1, |s| U::FCeil.eval(s[0])),
    (0x1a3, "v_rndne_f32", 1, |s| U::FRound.eval(s[0])),
    (0x1a4, "v_floor_f32", 1, |s| U::FFloor.eval(s[0])),
    (0x1a5, "v_exp_f32", 1, |s| U::FExp2.eval(s[0])),
    (0x1a7, "v_log_f32", 1, |s| U::FLog2.eval(s[0])),
    (RCP, "v_rcp_f32", 1, |s| U::FRcp.eval(s[0])),
    (0x1ae, "v_rsq_f32", 1, |s| U::FRsq.eval(s[0])),
    (0x1b3, "v_sqrt_f32", 1, |s| U::FSqrt.eval(s[0])),
    (0x1b7, "v_not_b32", 1, |s| !s[0]),
    (0x1b8, "v_bfrev_b32", 1, |s| s[0].reverse_bits()),
    (0x1b9, "v_ffbh_u32", 1, |s| if s[0] == 0 { !0 } else { s[0].leading_zeros() }),
    (0x1ba, "v_ffbl_b32", 1, |s| U::Lsb.eval(s[0])),
    (0x364, "v_bcnt_u32_b32", 2, |s| s[0].count_ones().wrapping_add(s[1])),
];
const CNDMASK: u32 = 0x101;
const ADDC: u32 = 0x128;
const FMA: u32 = 0x14b;
const DIV_SCALE: u32 = 0x16d;
const DIV_FMAS: u32 = 0x16f;
const TO_HALF: u32 = 0x18a;
const FROM_HALF: u32 = 0x18b;
const RCP: u32 = 0x1aa;

/// Le altre: tipo, numero, nome, operandi.
const OTHERS: &[(Kind, u32, &str, usize)] = &[
    (Sop2, 0, "s_add_u32", 2), (Sop2, 14, "s_and_b32", 2), (Sop2, 16, "s_or_b32", 2), (Sop2, 18, "s_xor_b32", 2), (Sop2, 20, "s_andn2_b32", 2), (Sop2, 38, "s_mul_i32", 2),
    (Sop1, 3, "s_mov_b32", 1), (Sop1, 60, "s_and_saveexec_b32", 1), (Sop1, 61, "s_or_saveexec_b32", 1), (Sopk, 23, "s_waitcnt_vscnt", 0),
    (Sopp, 0, "s_nop", 0), (Sopp, 1, "s_endpgm", 0), (Sopp, 8, "s_cbranch_execz", 0), (Sopp, 9, "s_cbranch_execnz", 0), (Sopp, 10, "s_barrier", 0), (Sopp, 12, "s_waitcnt", 0),
    (Sopp, 31, "s_code_end", 0), (Sopp, 35, "s_waitcnt_depctr", 0), (Smem, 2, "s_load_dwordx4", 0), (Smem, 3, "s_load_dwordx8", 0), (Smem, 4, "s_load_dwordx16", 0),
    // Operandi: indirizzo e dati.
    (Ds, 13, "ds_write_b32", 2), (Ds, 54, "ds_read_b32", 1), (Ds, 32, "ds_add_rtn_u32", 2), (Ds, 37, "ds_min_rtn_i32", 2), (Ds, 38, "ds_max_rtn_i32", 2), (Ds, 39, "ds_min_rtn_u32", 2),
    (Ds, 40, "ds_max_rtn_u32", 2), (Ds, 41, "ds_and_rtn_b32", 2), (Ds, 42, "ds_or_rtn_b32", 2), (Ds, 43, "ds_xor_rtn_b32", 2), (Ds, 45, "ds_wrxchg_rtn_b32", 2), (Ds, 48, "ds_cmpst_rtn_b32", 3),
    (Mubuf, 12, "buffer_load_dword", 1), (Mubuf, 28, "buffer_store_dword", 1), (Mubuf, 48, "buffer_atomic_swap", 1), (Mubuf, 49, "buffer_atomic_cmpswap", 1), (Mubuf, 50, "buffer_atomic_add", 1),
    (Mubuf, 53, "buffer_atomic_smin", 1), (Mubuf, 54, "buffer_atomic_umin", 1), (Mubuf, 55, "buffer_atomic_smax", 1), (Mubuf, 56, "buffer_atomic_umax", 1), (Mubuf, 57, "buffer_atomic_and", 1),
    (Mubuf, 58, "buffer_atomic_or", 1), (Mubuf, 59, "buffer_atomic_xor", 1),
];

/// L'istruzione all'inizio di `w`.
pub fn read(w: &[u32]) -> Ins {
    let (a, b) = (w[0], w.get(1).copied().unwrap_or(0));
    let at = |w: u32, lo: u32, n: u32| w >> lo & ((1u64 << n) - 1) as u32;
    let (kind, op, long) = match a {
        _ if a >> 23 == 0b1_0111_1101 => (Sop1, at(a, 8, 8), false),
        _ if a >> 23 == 0b1_0111_1111 => (Sopp, at(a, 16, 7), false),
        _ if a >> 28 == 0b1011 => (Sopk, at(a, 23, 5), false),
        _ if a >> 30 == 0b10 => (Sop2, at(a, 23, 7), false),
        _ if a >> 26 == 0b11_1101 => (Smem, at(a, 18, 8), true),
        _ if a >> 25 == 0b011_1111 => (Vop1, 0x180 + at(a, 9, 8), false),
        _ if a >> 25 == 0b011_1110 => (Vopc, at(a, 17, 8), false),
        _ if a >> 31 == 0 => (Vop2, 0x100 + at(a, 25, 6), false),
        _ if a >> 26 == 0b11_0101 => (Vop3, at(a, 16, 10), true),
        _ if a >> 26 == 0b11_0110 => (Ds, at(a, 18, 8), true),
        _ if a >> 26 == 0b11_1000 => (Mubuf, at(a, 18, 7), true),
        _ => panic!("istruzione {a:08x}"),
    };
    let vector = matches!(kind, Vop1 | Vop2 | Vopc | Vop3);
    let known = if vector { VALU.iter().find(|v| v.0 == op).map(|v| (v.1, v.2, v.3)) } else { OTHERS.iter().find(|o| (o.0, o.1) == (kind, op)).map(|o| (o.2, o.3, NONE)) };
    let Some((name, count, eval)) = known else { panic!("{kind:?} {op:#x}: {a:08x}") };
    let mut i = Ins { kind, op, name, eval, d: 0, s: vec![], tail: 0, neg: 0, imm: 0, glc: false, size: 1 + long as usize };
    match kind {
        Sop2 => (i.d, i.s) = (at(a, 16, 7), vec![at(a, 0, 8), at(a, 8, 8)]),
        Sop1 => (i.d, i.s) = (at(a, 16, 7), vec![at(a, 0, 8)]),
        Sopk => (i.d, i.imm) = (at(a, 16, 7), at(a, 0, 16)),
        Sopp => i.imm = at(a, 0, 16),
        Smem => {
            (i.d, i.s, i.imm) = (at(a, 6, 7), vec![2 * at(a, 0, 6)], at(b, 0, 21));
            assert!(at(a, 13, 5) == 0 && at(b, 21, 4) == 0 && b >> 25 == 125 && i.imm % 4 == 0, "{a:08x} {b:08x}");
        }
        Vop1 => (i.d, i.s) = (256 + at(a, 17, 8), vec![at(a, 0, 9)]),
        Vop2 => (i.d, i.s) = (256 + at(a, 17, 8), vec![at(a, 0, 9), 256 + at(a, 9, 8)]),
        Vopc => (i.d, i.s) = (VCC as u32, vec![at(a, 0, 9), 256 + at(a, 9, 8)]),
        Vop3 => {
            let count = count + (op == CNDMASK) as usize;
            i.d = if op < 0x100 { at(a, 0, 8) } else { 256 + at(a, 0, 8) };
            i.s = (0..count as u32).map(|k| at(b, 9 * k, 9)).collect();
            i.neg = b >> 29;
            i.imm = at(a, 8, 7);
            assert_eq!((i.imm, at(a, 15, 1), at(b, 27, 2)), (if op == DIV_SCALE { VCC as u32 } else { 0 }, 0, 0));
            assert_eq!(b >> (9 * count).min(27) & ((1 << (27 - 9 * count)) - 1), 0, "operandi di troppo: {a:08x} {b:08x}");
        }
        Ds => {
            assert_eq!(at(a, 0, 18), 0, "{a:08x}");
            i.d = 256 + (b >> 24);
            i.s = (0..count as u32).map(|k| 256 + at(b, 8 * k, 8)).collect();
        }
        Mubuf => {
            assert_eq!((at(a, 0, 14), at(a, 15, 3), at(a, 25, 1), at(b, 21, 3), b >> 24), (0x1000, 0, 0, 0, 128), "{a:08x} {b:08x}");
            (i.d, i.s, i.imm, i.glc) = (256 + at(b, 8, 8), vec![256 + at(b, 0, 8)], 4 * at(b, 16, 5), at(a, 14, 1) == 1);
        }
    }
    if i.s.contains(&255) && !matches!(kind, Ds | Mubuf) {
        i.tail = w[i.size];
        i.size += 1;
    }
    if vector {
        // Quanti valori comuni a tutta l'onda legge: al più due.
        let mut wide: Vec<u32> = i.s.iter().copied().filter(|s| *s < 128 || *s == 255).collect();
        if i.reads_vcc() {
            wide.push(VCC as u32);
        }
        wide.sort();
        wide.dedup();
        assert!(wide.len() <= 2, "{name} legge {wide:?}");
        assert!(op != FROM_HALF || !(240..=248).contains(&i.s[0]), "costante a 16 bit");
    }
    i
}

impl Ins {
    /// Legge `vcc` senza nominarlo.
    pub fn reads_vcc(&self) -> bool {
        self.kind == Vop2 && matches!(self.op, CNDMASK | ADDC) || self.op == DIV_FMAS && self.kind == Vop3
    }
    fn vector(&self) -> bool {
        matches!(self.kind, Vop1 | Vop2 | Vopc | Vop3)
    }
}

/// Un programma letto tutto: a ogni parola l'istruzione che ci comincia.
pub fn decode(code: &[u32]) -> Vec<Option<Ins>> {
    let mut out: Vec<Option<Ins>> = vec![None; code.len()];
    let mut at = 0;
    while at < code.len() {
        let i = read(&code[at..]);
        let size = i.size;
        let end = i.name == "s_endpgm";
        out[at] = Some(i);
        at += size;
        if end {
            // Dopo la fine la scheda può leggere ancora tre righe: ci devono essere.
            assert!(code.len() % 16 == 0 && code.len() - at >= 48 && code[at..].iter().all(|w| *w == 0xbf9f_0000));
            return out;
        }
    }
    panic!("programma senza fine");
}

/// Una lettura che deve ancora arrivare.
struct Late {
    reg: Option<usize>,
    lanes: u32,
    data: [u32; 32],
}

/// La memoria che vede un gruppo.
pub struct Ram<'a> {
    /// Dove cominciano gli argomenti, e quali sono.
    pub args: (u64, Vec<u32>),
    /// Indirizzo e parole di ogni buffer.
    pub bufs: Vec<(u64, &'a mut [u32])>,
    pub lds: Vec<u32>,
    /// Il reciproco dato dalla scheda: 0 il più vicino, 1 e -1 sempre quello sopra o quello sotto.
    pub ulp: i32,
    /// Dove si è scritto nei buffer.
    pub stores: Vec<u64>,
    /// Parole che una cache vicina ai fili ricorda vecchie: le vede chi legge e basta.
    pub stale: HashMap<u64, u32>,
}

/// Un'onda: registri, letture in viaggio, e ciò che serve a riconoscere i difetti della scheda.
pub struct Wave {
    pub v: Vec<[u32; 32]>,
    pub s: [u32; 128],
    pc: usize,
    late: [VecDeque<Late>; 2],
    /// Registri dell'onda in arrivo dalla memoria.
    coming: [bool; 128],
    /// Scritture nei buffer non ancora confermate.
    stores: usize,
    /// Letture, scritture e memoria del blocco che forse non hanno ancora letto `exec`.
    busy: [bool; 3],
    /// Ultimo accesso (1 buffer, 2 memoria del blocco), e quelli con un salto dopo.
    last: u32,
    crossed: u32,
    /// Dentro una divisione: qui a × b + c si arrotonda una volta sola. Fuori lo decide la scheda, e
    /// si fa come l'interprete per avere gli stessi bit.
    dividing: bool,
    pub count: usize,
}

/// Un gruppo: le onde vanno avanti una alla volta, da una barriera all'altra.
pub fn group(code: &[Option<Ins>], all: &mut [Wave], m: &mut Ram) {
    loop {
        let wait: Vec<bool> = all.iter_mut().map(|w| w.run(code, m)).collect();
        assert!(wait.iter().all(|w| *w == wait[0]), "una barriera senza tutti");
        if !wait[0] {
            return;
        }
    }
}

impl Wave {
    /// Parte con `on` corsie accese; negli altri registri c'è quello che ha lasciato chi c'era prima.
    pub fn new(regs: usize, on: u32, junk: u32) -> Wave {
        let mut s: [u32; 128] = core::array::from_fn(|i| (i as u32).wrapping_mul(0x9e37_79b9) ^ junk);
        s[EXEC] = on;
        let v = (0..regs).map(|r| core::array::from_fn(|l| ((r * 32 + l) as u32).wrapping_mul(0x85eb_ca6b) ^ junk)).collect();
        Wave { v, s, pc: 0, late: Default::default(), coming: [false; 128], stores: 0, busy: [false; 3], last: 0, crossed: 0, dividing: false, count: 0 }
    }

    fn check(&self, r: usize) {
        assert!(!self.late.iter().flatten().any(|l| l.reg == Some(r)), "v{r} usato a {} prima che arrivi", self.pc);
    }

    fn scalar(&self, code: u32, tail: u32) -> u32 {
        match code {
            0..=107 | 126 => {
                assert!(!self.coming[code as usize], "s{code} usato a {} prima che arrivi", self.pc);
                self.s[code as usize]
            }
            128..=192 => code - 128,
            193..=208 => 192u32.wrapping_sub(code),
            240..=247 => float([0.5, -0.5, 1.0, -1.0, 2.0, -2.0, 4.0, -4.0][code as usize - 240]),
            248 => 0x3e22_f983,
            255 => tail,
            _ => panic!("operando {code}"),
        }
    }

    fn get(&self, i: &Ins, k: usize, lane: usize) -> u32 {
        let v = match i.s[k] {
            r @ 256.. => self.v[r as usize - 256][lane],
            c => self.scalar(c, i.tail),
        };
        v ^ (i.neg >> k & 1) << 31
    }

    fn set_scalar(&mut self, d: u32, v: u32) {
        assert!(d < 108 || d == 126, "registro {d}");
        // Le RDNA 1 cambiano `exec` sotto il naso di chi lo sta ancora leggendo.
        assert!(d != 126 || self.busy == [false; 3], "exec cambiato a {} mentre la memoria lo legge", self.pc);
        assert!(!self.coming[d as usize]);
        self.s[d as usize] = v;
    }

    /// Restano in viaggio al più `left` letture.
    fn arrive(&mut self, kind: usize, left: usize) {
        while self.late[kind].len() > left {
            let l = self.late[kind].pop_front().unwrap();
            if let Some(r) = l.reg {
                (0..32).filter(|n| l.lanes >> n & 1 == 1).for_each(|n| self.v[r][n] = l.data[n]);
            }
        }
    }

    fn salu(&mut self, i: &Ins) {
        let s: Vec<u32> = i.s.iter().map(|c| self.scalar(*c, i.tail)).collect();
        let v = match i.name {
            "s_add_u32" => s[0].wrapping_add(s[1]),
            "s_and_b32" => s[0] & s[1],
            "s_or_b32" => s[0] | s[1],
            "s_xor_b32" => s[0] ^ s[1],
            "s_andn2_b32" => s[0] & !s[1],
            "s_mul_i32" => s[0].wrapping_mul(s[1]),
            "s_mov_b32" => s[0],
            _ => {
                let old = self.s[EXEC];
                self.set_scalar(126, if i.op == 60 { s[0] & old } else { s[0] | old });
                old
            }
        };
        self.set_scalar(i.d, v);
    }

    fn valu(&mut self, i: &Ins, ulp: i32) {
        let on = self.s[EXEC];
        i.s.iter().chain([&i.d]).filter(|r| **r >= 256).for_each(|r| self.check(*r as usize - 256));
        let vcc = self.s[VCC];
        let mut bits = 0;
        let new: Vec<(usize, u32)> = (0..32)
            .filter(|l| on >> l & 1 == 1)
            .map(|l| {
                let mut s = [0; 3];
                (0..i.s.len()).for_each(|k| s[k] = self.get(i, k, l));
                let flag = vcc >> l & 1;
                let (v, carry) = match i.op {
                    CNDMASK => {
                        let c = if i.kind == Vop3 { self.scalar(i.s[2], 0) >> l & 1 } else { flag };
                        (if c == 1 { s[1] } else { s[0] }, 0)
                    }
                    ADDC => {
                        let t = s[0] as u64 + s[1] as u64 + flag as u64;
                        (t as u32, (t >> 32) as u32)
                    }
                    FMA if self.dividing => (fma(s[0], s[1], s[2]), 0),
                    FMA => (haiku_gpu::TriOp::FMad.eval(s[0], s[1], s[2]), 0),
                    DIV_SCALE => {
                        assert!(s[0] == s[1] || s[0] == s[2]);
                        let (v, more) = div_scale(s);
                        (v, more as u32)
                    }
                    DIV_FMAS => (div_fmas(s, flag == 1), 0),
                    // I 16 bit alti restano com'erano.
                    TO_HALF => ((i.eval)(s) | self.v[i.d as usize - 256][l] & 0xffff_0000, 0),
                    RCP => {
                        let (v, exact) = ((i.eval)(s), 1.0 / f(s[0]) as f64);
                        let off = if f(v).is_normal() && (exact - f(v) as f64) * exact.signum() * ulp as f64 > 0.0 { ulp } else { 0 };
                        (v.wrapping_add_signed(off), 0)
                    }
                    _ => ((i.eval)(s), 0),
                };
                bits |= (if i.op < 0x100 { (v != 0) as u32 } else { carry }) << l;
                (l, v)
            })
            .collect();
        if i.op < 0x100 || matches!(i.op, ADDC | DIV_SCALE) {
            assert!(i.op >= 0x100 || i.d == VCC as u32);
            self.s[VCC] = bits; // zero nelle corsie spente
        }
        if i.op >= 0x100 {
            new.into_iter().for_each(|(l, v)| self.v[i.d as usize - 256][l] = v);
        }
        self.dividing = match i.op {
            DIV_SCALE => true,
            0x15f => false,
            _ => self.dividing,
        };
        self.busy = [false; 3];
    }

    /// Un accesso alla memoria: in ordine, ma ciò che torna arriva dopo.
    fn memory(&mut self, i: &Ins, m: &mut Ram) {
        let ds = i.kind == Ds;
        let on = self.s[EXEC];
        // Che cosa fa: leggere, scrivere, o un'atomica (coi valori: nuovo, atteso).
        let atom = |o: usize| [AtomOp::Swap, AtomOp::Swap, AtomOp::Add, AtomOp::Swap, AtomOp::Swap, AtomOp::IMin, AtomOp::Min, AtomOp::IMax, AtomOp::Max, AtomOp::And, AtomOp::Or, AtomOp::Xor][o];
        let (load, store, cas, how) = match (ds, i.op) {
            (true, 54) | (false, 12) => (true, false, false, AtomOp::Swap),
            (true, 13) | (false, 28) => (false, true, false, AtomOp::Swap),
            (true, 48) | (false, 49) => (false, false, true, AtomOp::Swap),
            (true, o) => (false, false, false, match o {
                32 => AtomOp::Add,
                37 => AtomOp::IMin,
                38 => AtomOp::IMax,
                39 => AtomOp::Min,
                40 => AtomOp::Max,
                41 => AtomOp::And,
                42 => AtomOp::Or,
                43 => AtomOp::Xor,
                _ => AtomOp::Swap,
            }),
            (false, o) => (false, false, false, atom(o as usize - 48)),
        };
        let back = load || if ds { !store } else { i.glc };
        let d = i.d as usize - 256;
        i.s.iter().for_each(|r| self.check(*r as usize - 256));
        if back || !ds {
            self.check(d);
        }
        if cas && !ds {
            self.check(d + 1);
        }
        // Con un salto tra un accesso ai buffer e uno alla memoria del blocco le RDNA 1 si confondono.
        let me = if ds { 2 } else { 1 };
        assert!(self.crossed & !me == 0, "buffer e memoria del blocco con un salto in mezzo, a {}", self.pc);
        (self.crossed, self.last) = (0, me);
        self.busy[if ds { 2 } else { store as usize | !back as usize }] = true;
        let desc: Vec<u32> = if ds { vec![] } else { (0..4).map(|k| self.scalar(i.imm + k, 0)).collect() };
        let mut data = [0; 32];
        for l in (0..32).filter(|l| on >> l & 1 == 1) {
            let at = self.v[i.s[0] as usize - 256][l];
            assert_eq!(at % 4, 0, "indirizzo storto");
            let mut past = None;
            let word = if ds {
                m.lds.get_mut(at as usize / 4)
            } else {
                assert_eq!((desc[1] >> 16, desc[3]), (0, 0x3101_6fac), "descrittore");
                let va = (desc[0] as u64 | (desc[1] as u64) << 32) + at as u64;
                (at < desc[2]).then(|| {
                    let (b, w) = m.bufs.iter_mut().find(|(b, w)| (*b..*b + 4 * w.len() as u64).contains(&va)).expect("fuori dalla memoria");
                    if !load {
                        m.stores.push(va);
                        m.stale.remove(&va);
                    }
                    past = m.stale.get(&va).copied();
                    &mut w[(va - *b) as usize / 4]
                })
            };
            let v = |r: usize| self.v[r][l];
            let (new, old) = match ds {
                true => (i.s.get(if cas { 2 } else { 1 }).map_or(0, |r| v(*r as usize - 256)), if cas { v(i.s[1] as usize - 256) } else { 0 }),
                false => (v(d), if cas { v(d + 1) } else { 0 }),
            };
            // Fuori dai limiti si legge zero e non si scrive.
            let Some(w) = word else { continue };
            data[l] = past.unwrap_or(*w);
            if !load && (!cas || *w == old) {
                *w = how.eval(*w, new);
            }
        }
        if ds || back {
            self.late[ds as usize].push_back(Late { reg: back.then_some(d), lanes: on, data });
        } else {
            self.stores += 1;
        }
    }

    /// Va avanti fino a una barriera (vero) o alla fine.
    fn run(&mut self, code: &[Option<Ins>], m: &mut Ram) -> bool {
        for _ in 0..200_000 {
            let i = code[self.pc].as_ref().expect("salto in mezzo a un'istruzione");
            self.count += 1;
            let next = self.pc + i.size;
            match i.kind {
                Sop1 | Sop2 => self.salu(i),
                Vop1 | Vop2 | Vopc | Vop3 => self.valu(i, m.ulp),
                Ds | Mubuf => self.memory(i, m),
                Smem => {
                    let base = self.s[i.s[0] as usize] as u64 | (self.s[i.s[0] as usize + 1] as u64) << 32;
                    assert!(base == m.args.0 && i.d % 4 == 0);
                    for k in 0..1usize << i.op {
                        self.s[i.d as usize + k] = m.args.1[i.imm as usize / 4 + k];
                        self.coming[i.d as usize + k] = true;
                    }
                }
                Sopk => {
                    assert_eq!((i.d, i.imm), (125, 0));
                    (self.stores, self.last, self.crossed, self.busy[1]) = (0, 0, 0, false);
                }
                Sopp => match i.name {
                    "s_nop" => {}
                    "s_waitcnt" => {
                        let (vm, lgkm) = (i.imm & 15 | i.imm >> 14 << 4, i.imm >> 8 & 63);
                        assert_eq!(i.imm >> 4 & 7, if i.imm == 0 { 0 } else { 7 });
                        self.arrive(0, vm as usize);
                        self.arrive(1, lgkm as usize);
                        self.busy[0] &= vm != 0;
                        self.busy[2] &= lgkm != 0;
                        if lgkm == 0 {
                            self.coming = [false; 128];
                        }
                    }
                    "s_waitcnt_depctr" => {
                        assert_eq!(i.imm, 0xffe3);
                        self.busy = [false; 3];
                    }
                    "s_barrier" => {
                        assert!(self.stores == 0 && self.late.iter().all(|l| l.is_empty()), "barriera con accessi in viaggio");
                        self.pc = next;
                        return true;
                    }
                    "s_endpgm" => {
                        return false;
                    }
                    "s_cbranch_execz" | "s_cbranch_execnz" => {
                        assert_ne!(i.imm, 0x3f, "salto che le RDNA 1 sbagliano");
                        self.crossed |= self.last;
                        self.last = 0;
                        if (self.s[EXEC] == 0) == (i.op == 8) {
                            self.pc = (next as i32 + i.imm as i16 as i32) as usize;
                            continue;
                        }
                    }
                    n => panic!("{n} eseguita"),
                },
            }
            self.pc = next;
        }
        panic!("programma senza fine");
    }
}
