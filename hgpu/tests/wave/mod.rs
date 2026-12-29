//! Simulatore di un gruppo di onde AMD, RDNA (GFX10-12) e GCN (GFX6-9): legge le istruzioni dai bit e le esegue
//! corsia per corsia. Ferma la prova se un'onda usa un dato prima che arrivi, chiede ciò che la scheda non
//! sa fare o inciampa in un difetto noto.
#![allow(dead_code)]
use haiku_gpu::rdna::Gen::{self, *};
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
/// dei fili, sotto 128 quelli dell'onda, 255 la costante in coda. `op` è il numero di RDNA 1 e 2, o il suo per
/// quelle che non hanno.
#[derive(Clone)]
pub struct Ins {
    pub gen: Gen,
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
    /// Dove va il riporto, o ciò che dice una divisione.
    pub carry: Option<u32>,
    pub glc: bool,
    pub size: usize,
}

pub const M0: usize = 124;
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

/// Istruzioni dei fili col numero della forma lunga, di RDNA e di GCN 3 e 5: le corte a due operandi stanno
/// a 0x100, quelle a uno a 0x180 (0x140 nelle GCN 3 e 5). Le GCN 1 e 2 hanno i numeri di RDNA, meno due.
const VALU: &[(u32, u32, &str, usize, Eval)] = &[
    (0x01, 0x41, "v_cmp_lt_f32", 2, |s| B::FLt.eval(s[0], s[1])),
    (0x02, 0x42, "v_cmp_eq_f32", 2, |s| B::FEq.eval(s[0], s[1])),
    (0x03, 0x43, "v_cmp_le_f32", 2, |s| B::FGe.eval(s[1], s[0])),
    (0x04, 0x44, "v_cmp_gt_f32", 2, |s| B::FLt.eval(s[1], s[0])),
    (0x06, 0x46, "v_cmp_ge_f32", 2, |s| B::FGe.eval(s[0], s[1])),
    (0x08, 0x48, "v_cmp_u_f32", 2, |s| (f(s[0]).is_nan() || f(s[1]).is_nan()) as u32),
    (0x0d, 0x4d, "v_cmp_neq_f32", 2, |s| B::FNe.eval(s[0], s[1])),
    (0x81, 0xc1, "v_cmp_lt_i32", 2, |s| B::ILt.eval(s[0], s[1])),
    (0x83, 0xc3, "v_cmp_le_i32", 2, |s| B::IGe.eval(s[1], s[0])),
    (0x84, 0xc4, "v_cmp_gt_i32", 2, |s| B::ILt.eval(s[1], s[0])),
    (0x86, 0xc6, "v_cmp_ge_i32", 2, |s| B::IGe.eval(s[0], s[1])),
    (0xc1, 0xc9, "v_cmp_lt_u32", 2, |s| B::Lt.eval(s[0], s[1])),
    (0xc2, 0xca, "v_cmp_eq_u32", 2, |s| B::Eq.eval(s[0], s[1])),
    (0xc3, 0xcb, "v_cmp_le_u32", 2, |s| B::Ge.eval(s[1], s[0])),
    (0xc4, 0xcc, "v_cmp_gt_u32", 2, |s| B::Lt.eval(s[1], s[0])),
    (0xc5, 0xcd, "v_cmp_ne_u32", 2, |s| B::Ne.eval(s[0], s[1])),
    (0xc6, 0xce, "v_cmp_ge_u32", 2, |s| B::Ge.eval(s[0], s[1])),
    (CNDMASK, 0x100, "v_cndmask_b32", 2, NONE),
    (0x103, 0x101, "v_add_f32", 2, |s| B::FAdd.eval(s[0], s[1])),
    (0x104, 0x102, "v_sub_f32", 2, |s| B::FSub.eval(s[0], s[1])),
    (0x105, 0x103, "v_subrev_f32", 2, |s| B::FSub.eval(s[1], s[0])),
    (0x108, 0x105, "v_mul_f32", 2, |s| B::FMul.eval(s[0], s[1])),
    (0x10b, 0x108, "v_mul_u32_u24", 2, |s| small(s[0], s[1])),
    (0x10f, 0x10a, "v_min_f32", 2, |s| min(s[0], s[1])),
    (0x110, 0x10b, "v_max_f32", 2, |s| max(s[0], s[1])),
    (0x111, 0x10c, "v_min_i32", 2, |s| B::IMin.eval(s[0], s[1])),
    (0x112, 0x10d, "v_max_i32", 2, |s| B::IMax.eval(s[0], s[1])),
    (0x113, 0x10e, "v_min_u32", 2, |s| B::Min.eval(s[0], s[1])),
    (0x114, 0x10f, "v_max_u32", 2, |s| B::Max.eval(s[0], s[1])),
    (0x116, 0x110, "v_lshrrev_b32", 2, |s| B::Shr.eval(s[1], s[0])),
    (0x118, 0x111, "v_ashrrev_i32", 2, |s| B::Sar.eval(s[1], s[0])),
    (0x11a, 0x112, "v_lshlrev_b32", 2, |s| B::Shl.eval(s[1], s[0])),
    (0x11b, 0x113, "v_and_b32", 2, |s| s[0] & s[1]),
    (0x11c, 0x114, "v_or_b32", 2, |s| s[0] | s[1]),
    (0x11d, 0x115, "v_xor_b32", 2, |s| s[0] ^ s[1]),
    (0x125, 0x119, "v_add_nc_u32", 2, |s| s[0].wrapping_add(s[1])),
    (0x126, 0x11a, "v_sub_nc_u32", 2, |s| s[0].wrapping_sub(s[1])),
    (0x127, 0x11b, "v_subrev_nc_u32", 2, |s| s[1].wrapping_sub(s[0])),
    (ADDC, 0x11c, "v_add_co_ci_u32", 2, NONE),
    (0x143, 0x1c3, "v_mad_u32_u24", 3, |s| small(s[0], s[1]).wrapping_add(s[2])),
    (FMA, 0x1cb, "v_fma_f32", 3, NONE),
    (0x15f, 0x1de, "v_div_fixup_f32", 3, div_fixup),
    (0x169, 0x285, "v_mul_lo_u32", 2, |s| s[0].wrapping_mul(s[1])),
    (0x16a, 0x286, "v_mul_hi_u32", 2, |s| B::MulHi.eval(s[0], s[1])),
    (0x16c, 0x287, "v_mul_hi_i32", 2, |s| B::IMulHi.eval(s[0], s[1])),
    (DIV_SCALE, 0x1e0, "v_div_scale_f32", 3, NONE),
    (DIV_FMAS, 0x1e2, "v_div_fmas_f32", 3, NONE),
    (0x181, 0x141, "v_mov_b32", 1, |s| s[0]),
    (0x185, 0x145, "v_cvt_f32_i32", 1, |s| U::IToF.eval(s[0])),
    (0x186, 0x146, "v_cvt_f32_u32", 1, |s| U::UToF.eval(s[0])),
    (0x187, 0x147, "v_cvt_u32_f32", 1, |s| U::FToU.eval(s[0])),
    (0x188, 0x148, "v_cvt_i32_f32", 1, |s| U::FToI.eval(s[0])),
    (TO_HALF, 0x14a, "v_cvt_f16_f32", 1, |s| half(s[0])),
    (FROM_HALF, 0x14b, "v_cvt_f32_f16", 1, |s| U::HToF.eval(s[0] & 0xffff)),
    (0x1a1, 0x15c, "v_trunc_f32", 1, |s| U::FTrunc.eval(s[0])),
    (0x1a2, 0x15d, "v_ceil_f32", 1, |s| U::FCeil.eval(s[0])),
    (0x1a3, 0x15e, "v_rndne_f32", 1, |s| U::FRound.eval(s[0])),
    (0x1a4, 0x15f, "v_floor_f32", 1, |s| U::FFloor.eval(s[0])),
    (0x1a5, 0x160, "v_exp_f32", 1, |s| U::FExp2.eval(s[0])),
    (0x1a7, 0x161, "v_log_f32", 1, |s| U::FLog2.eval(s[0])),
    (RCP, 0x162, "v_rcp_f32", 1, |s| U::FRcp.eval(s[0])),
    (0x1ae, 0x164, "v_rsq_f32", 1, |s| U::FRsq.eval(s[0])),
    (0x1b3, 0x167, "v_sqrt_f32", 1, |s| U::FSqrt.eval(s[0])),
    (0x1b7, 0x16b, "v_not_b32", 1, |s| !s[0]),
    (0x1b8, 0x16c, "v_bfrev_b32", 1, |s| s[0].reverse_bits()),
    (0x1b9, 0x16d, "v_ffbh_u32", 1, |s| if s[0] == 0 { !0 } else { s[0].leading_zeros() }),
    (0x1ba, 0x16e, "v_ffbl_b32", 1, |s| U::Lsb.eval(s[0])),
    (0x364, 0x28b, "v_bcnt_u32_b32", 2, |s| s[0].count_ones().wrapping_add(s[1])),
];
const CNDMASK: u32 = 0x101;
const ADDC: u32 = 0x128;
const FMA: u32 = 0x14b;
const DIV_SCALE: u32 = 0x16d;
const DIV_FMAS: u32 = 0x16f;
const TO_HALF: u32 = 0x18a;
const FROM_HALF: u32 = 0x18b;
const RCP: u32 = 0x1aa;
const ADD: std::ops::RangeInclusive<u32> = 0x125..=0x127;
/// Come si chiamano somme e sottrazioni nelle GCN: 1 e 2, 3, 5.
const SUMS: [[&str; 3]; 4] = [
    ["v_add_i32", "v_add_u32", "v_add_u32"],
    ["v_sub_i32", "v_sub_u32", "v_sub_u32"],
    ["v_subrev_i32", "v_subrev_u32", "v_subrev_u32"],
    ["v_addc_u32", "v_addc_u32", "v_addc_co_u32"],
];

/// Le altre: tipo, numero di RDNA e di GCN 3 e 5 (0xff = non c'è), nome, operandi. Le GCN 1 e 2 hanno i numeri di RDNA.
const NO: u32 = 0xff;
const OTHERS: &[(Kind, u32, u32, &str, usize)] = &[
    (Sop2, 0, 0, "s_add_u32", 2), (Sop2, 14, 12, "s_and_b32", 2), (Sop2, 16, 14, "s_or_b32", 2), (Sop2, 18, 16, "s_xor_b32", 2), (Sop2, 20, 18, "s_andn2_b32", 2),
    (Sop2, 15, 13, "s_and_b64", 2), (Sop2, 17, 15, "s_or_b64", 2), (Sop2, 19, 17, "s_xor_b64", 2), (Sop2, 21, 19, "s_andn2_b64", 2), (Sop2, 38, 36, "s_mul_i32", 2),
    (Sop1, 3, 0, "s_mov_b32", 1), (Sop1, 4, 1, "s_mov_b64", 1), (Sop1, 60, NO, "s_and_saveexec_b32", 1), (Sop1, 61, NO, "s_or_saveexec_b32", 1),
    (Sop1, 36, 32, "s_and_saveexec_b64", 1), (Sop1, 37, 33, "s_or_saveexec_b64", 1), (Sopk, 23, NO, "s_waitcnt_vscnt", 0),
    (Sopp, 0, 0, "s_nop", 0), (Sopp, 1, 1, "s_endpgm", 0), (Sopp, 8, 8, "s_cbranch_execz", 0), (Sopp, 9, 9, "s_cbranch_execnz", 0), (Sopp, 10, 10, "s_barrier", 0), (Sopp, 12, 12, "s_waitcnt", 0),
    (Sopp, 31, NO, "s_code_end", 0), (Sopp, 35, NO, "s_waitcnt_depctr", 0), (Smem, 2, 2, "s_load_dwordx4", 0), (Smem, 3, 3, "s_load_dwordx8", 0), (Smem, 4, 4, "s_load_dwordx16", 0),
    // Operandi: indirizzo e dati.
    (Ds, 13, 13, "ds_write_b32", 2), (Ds, 54, 54, "ds_read_b32", 1), (Ds, 32, 32, "ds_add_rtn_u32", 2), (Ds, 37, 37, "ds_min_rtn_i32", 2), (Ds, 38, 38, "ds_max_rtn_i32", 2),
    (Ds, 39, 39, "ds_min_rtn_u32", 2), (Ds, 40, 40, "ds_max_rtn_u32", 2), (Ds, 41, 41, "ds_and_rtn_b32", 2), (Ds, 42, 42, "ds_or_rtn_b32", 2), (Ds, 43, 43, "ds_xor_rtn_b32", 2),
    (Ds, 45, 45, "ds_wrxchg_rtn_b32", 2), (Ds, 48, 48, "ds_cmpst_rtn_b32", 3),
    (Mubuf, 12, 20, "buffer_load_dword", 1), (Mubuf, 28, 28, "buffer_store_dword", 1), (Mubuf, 48, 64, "buffer_atomic_swap", 1), (Mubuf, 49, 65, "buffer_atomic_cmpswap", 1),
    (Mubuf, 50, 66, "buffer_atomic_add", 1), (Mubuf, 53, 68, "buffer_atomic_smin", 1), (Mubuf, 54, 69, "buffer_atomic_umin", 1), (Mubuf, 55, 70, "buffer_atomic_smax", 1),
    (Mubuf, 56, 71, "buffer_atomic_umax", 1), (Mubuf, 57, 72, "buffer_atomic_and", 1), (Mubuf, 58, 73, "buffer_atomic_or", 1), (Mubuf, 59, 74, "buffer_atomic_xor", 1),
    // Solo RDNA 4.
    (Sop1, 0x14e, NO, "s_barrier_signal", 1), (Sopp, 0x114, NO, "s_barrier_wait", 0), (Sopp, 0x141, NO, "s_wait_storecnt", 0), (Sopp, 0x147, NO, "s_wait_kmcnt", 0),
    (Sopp, 0x148, NO, "s_wait_loadcnt_dscnt", 0),
];

/// I numeri che le RDNA 3 e 4 hanno cambiato: quello di RDNA 1 e 2, poi i loro.
const VALU3: &[(u32, u32, u32)] = &[
    (0x01, 0x11, 0x11), (0x02, 0x12, 0x12), (0x03, 0x13, 0x13), (0x04, 0x14, 0x14), (0x06, 0x16, 0x16), (0x08, 0x18, 0x18), (0x0d, 0x1d, 0x1d),
    (0x81, 0x41, 0x41), (0x83, 0x43, 0x43), (0x84, 0x44, 0x44), (0x86, 0x46, 0x46),
    (0xc1, 0x49, 0x49), (0xc2, 0x4a, 0x4a), (0xc3, 0x4b, 0x4b), (0xc4, 0x4c, 0x4c), (0xc5, 0x4d, 0x4d), (0xc6, 0x4e, 0x4e),
    (0x10f, 0x10f, 0x115), (0x110, 0x110, 0x116), (0x116, 0x119, 0x119), (0x118, 0x11a, 0x11a), (0x11a, 0x118, 0x118), (ADDC, 0x120, 0x120),
    (0x143, 0x20b, 0x20b), (FMA, 0x213, 0x213), (0x15f, 0x227, 0x227), (0x169, 0x32c, 0x32c), (0x16a, 0x32d, 0x32d), (0x16c, 0x32e, 0x32e),
    (DIV_SCALE, 0x2fc, 0x2fc), (DIV_FMAS, 0x237, 0x237), (0x364, 0x31e, 0x31e),
];
const OTHERS3: &[(Kind, u32, u32, u32)] = &[
    (Sop2, 14, 22, 22), (Sop2, 16, 24, 24), (Sop2, 18, 26, 26), (Sop2, 20, 34, 34), (Sop2, 38, 44, 44), (Sop1, 3, 0, 0), (Sop1, 60, 32, 32), (Sop1, 61, 34, 34),
    (Sop1, 4, NO, NO), (Sop1, 36, NO, NO), (Sop1, 37, NO, NO), (Sop2, 15, NO, NO), (Sop2, 17, NO, NO), (Sop2, 19, NO, NO), (Sop2, 21, NO, NO),
    (Sopk, 23, 24, NO), (Sopp, 1, 48, 48), (Sopp, 8, 37, 37), (Sopp, 9, 38, 38), (Sopp, 10, 61, NO), (Sopp, 12, 9, NO), (Sopp, 35, 8, 8),
    (Sop1, 0x14e, NO, 0x4e), (Sopp, 0x114, NO, 0x14), (Sopp, 0x141, NO, 0x41), (Sopp, 0x147, NO, 0x47), (Sopp, 0x148, NO, 0x48),
    (Mubuf, 12, 20, 20), (Mubuf, 28, 26, 26), (Mubuf, 48, 51, 51), (Mubuf, 49, 52, 52), (Mubuf, 50, 53, 53), (Mubuf, 53, 56, 56), (Mubuf, 54, 57, 57), (Mubuf, 55, 58, 58),
    (Mubuf, 56, 59, 59), (Mubuf, 57, 60, 60), (Mubuf, 58, 61, 61), (Mubuf, 59, 62, 62),
];

/// L'istruzione all'inizio di `w`.
pub fn read(gen: Gen, w: &[u32]) -> Ins {
    let (a, b) = (w[0], w.get(1).copied().unwrap_or(0));
    // Le GCN 3 e 5 hanno i loro numeri, e così le RDNA 3 e 4.
    let (new, moved) = (gen >= Rdna, matches!(gen, Gcn3 | Gcn5));
    let at = |w: u32, lo: u32, n: u32| w >> lo & ((1u64 << n) - 1) as u32;
    let (kind, op, long) = match a {
        _ if a >> 23 == 0b1_0111_1101 => (Sop1, at(a, 8, 8), false),
        _ if a >> 23 == 0b1_0111_1111 => (Sopp, at(a, 16, 7), false),
        _ if a >> 28 == 0b1011 => (Sopk, at(a, 23, 5), false),
        _ if a >> 30 == 0b10 => (Sop2, at(a, 23, 7), false),
        _ if new && a >> 26 == 0b11_1101 => (Smem, at(a, if gen == Rdna4 { 13 } else { 18 }, 8), true),
        _ if moved && a >> 26 == 0b11_0000 => (Smem, at(a, 18, 8), true),
        _ if !new && !moved && a >> 27 == 0b1_1000 => (Smem, at(a, 22, 5), false),
        _ if a >> 25 == 0b011_1111 => (Vop1, if moved { 0x140 } else { 0x180 } + at(a, 9, 8), false),
        _ if a >> 25 == 0b011_1110 => (Vopc, at(a, 17, 8), false),
        _ if a >> 31 == 0 => (Vop2, 0x100 + at(a, 25, 6), false),
        _ if new && a >> 26 == 0b11_0101 || moved && a >> 26 == 0b11_0100 => (Vop3, at(a, 16, 10), true),
        _ if !new && !moved && a >> 26 == 0b11_0100 => (Vop3, at(a, 17, 9), true),
        _ if a >> 26 == 0b11_0110 => (Ds, at(a, if moved { 17 } else { 18 }, 8), true),
        _ if gen == Rdna4 && a >> 26 == 0b11_0001 => (Mubuf, at(a, 14, 8), true),
        _ if gen < Rdna4 && a >> 26 == 0b11_1000 => (Mubuf, at(a, 18, 7), true),
        _ => panic!("istruzione {a:08x}"),
    };
    let vector = matches!(kind, Vop1 | Vop2 | Vopc | Vop3);
    let pick = |old: u32, change: Option<(u32, u32)>| change.map_or(old, |(three, four)| if gen == Rdna3 { three } else { four });
    let mine = |new_op: u32, moved_op: u32| match gen {
        Rdna => new_op,
        Rdna3 | Rdna4 => pick(new_op, VALU3.iter().find(|n| n.0 == new_op).map(|n| (n.1, n.2))),
        // GCN 5: le somme senza riporto.
        Gcn5 if ADD.contains(&new_op) => new_op + 15,
        Gcn3 | Gcn5 => moved_op,
        _ => match new_op {
            CNDMASK => 0x100,
            0x364 => 0x122,
            n => n,
        },
    };
    let known = if vector {
        VALU.iter().find(|v| mine(v.0, v.1) == op).map(|v| (v.0, v.2, v.3, v.4))
    } else {
        let mine = |o: &(Kind, u32, u32, &str, usize)| match gen {
            Rdna3 | Rdna4 => pick(o.1, OTHERS3.iter().find(|n| (n.0, n.1) == (o.0, o.1)).map(|n| (n.2, n.3))),
            _ if moved => o.2,
            _ => o.1,
        };
        OTHERS.iter().find(|o| (o.0, mine(o)) == (kind, op) && op != NO).map(|o| (o.1, o.3, o.4, NONE))
    };
    let Some((op, name, count, eval)) = known else { panic!("{gen:?} {kind:?} {op:#x}: {a:08x}") };
    let sums = [0x125, 0x126, 0x127, ADDC].iter().position(|o| *o == op && vector);
    let name = match sums {
        Some(k) if !new => SUMS[k][(gen as usize).saturating_sub(1)],
        _ => name,
    };
    let mut i = Ins { gen, kind, op, name, eval, d: 0, s: vec![], tail: 0, neg: 0, imm: 0, carry: None, glc: false, size: 1 + long as usize };
    match kind {
        Sop2 => (i.d, i.s) = (at(a, 16, 7), vec![at(a, 0, 8), at(a, 8, 8)]),
        Sop1 => (i.d, i.s) = (at(a, 16, 7), vec![at(a, 0, 8)]),
        Sopk => (i.d, i.imm) = (at(a, 16, 7), at(a, 0, 16)),
        Sopp => i.imm = at(a, 0, 16),
        Smem if long => {
            (i.d, i.s, i.imm) = (at(a, 6, 7), vec![2 * at(a, 0, 6)], at(b, 0, 21));
            // Le GCN dicono in un bit che l'indirizzo sta nell'istruzione, le RDNA che non c'è altro da sommare.
            assert!(i.imm % 4 == 0 && match gen {
                Rdna => (at(a, 13, 5), b >> 21) == (0, 125 << 4),
                Rdna3 => (at(a, 13, 5), b >> 21) == (0, 124 << 4),
                Rdna4 => (at(a, 21, 5), b >> 21) == (0, 124 << 4),
                _ => (at(a, 13, 5), b >> 21) == (16, 0),
            }, "{a:08x} {b:08x}");
        }
        Smem => {
            (i.d, i.s, i.imm) = (at(a, 15, 7), vec![2 * at(a, 9, 6)], 4 * at(a, 0, 8));
            assert_eq!(at(a, 8, 1), 1);
        }
        Vop1 => (i.d, i.s) = (256 + at(a, 17, 8), vec![at(a, 0, 9)]),
        Vop2 => (i.d, i.s) = (256 + at(a, 17, 8), vec![at(a, 0, 9), 256 + at(a, 9, 8)]),
        Vopc => (i.d, i.s) = (VCC as u32, vec![at(a, 0, 9), 256 + at(a, 9, 8)]),
        Vop3 => {
            let count = count + (op == CNDMASK) as usize;
            i.d = if op < 0x100 { at(a, 0, 8) } else { 256 + at(a, 0, 8) };
            i.s = (0..count as u32).map(|k| at(b, 9 * k, 9)).collect();
            i.neg = b >> 29;
            // Dove finisce il riporto: di una divisione in `vcc`, di una somma nei due registri che non servono più.
            i.carry = if op == DIV_SCALE { Some(VCC as u32) } else if ADD.contains(&op) && gen < Gcn5 { Some(0) } else { None };
            assert_eq!((at(a, 8, 8), at(b, 27, 2)), (i.carry.unwrap_or(0), 0));
            assert_eq!(b >> (9 * count).min(27) & ((1 << (27 - 9 * count)) - 1), 0, "operandi di troppo: {a:08x} {b:08x}");
        }
        Ds => {
            assert_eq!(at(a, 0, if moved { 17 } else { 18 }), 0, "{a:08x}");
            i.d = 256 + (b >> 24);
            i.s = (0..count as u32).map(|k| 256 + at(b, 8 * k, 8)).collect();
        }
        Mubuf if gen == Rdna4 => {
            let atom = op >= 48;
            // Si somma il registro, da nessuno in più; le atomiche valgono per tutta la scheda.
            assert_eq!((at(a, 0, 14), at(a, 22, 4), at(b, 8, 1), at(b, 16, 2), at(b, 21, 3), b >> 30), (124, 0, 0, 0, 4, 1), "{a:08x} {b:08x}");
            assert_eq!((at(b, 18, 2), w[2] >> 8), (2 * atom as u32, 0), "{b:08x}");
            (i.d, i.s, i.imm, i.glc) = (256 + at(b, 0, 8), vec![256 + at(w[2], 0, 8)], at(b, 9, 7), at(b, 20, 1) == 1);
            assert!(i.imm % 4 == 0 && (atom || !i.glc));
            i.size = 3;
        }
        Mubuf if gen == Rdna3 => {
            assert_eq!((at(a, 0, 14), at(a, 15, 3), at(a, 25, 1), at(b, 21, 3), b >> 24), (0, 0, 0, 2, 128), "{a:08x} {b:08x}");
            (i.d, i.s, i.imm, i.glc) = (256 + at(b, 8, 8), vec![256 + at(b, 0, 8)], 4 * at(b, 16, 5), at(a, 14, 1) == 1);
        }
        Mubuf => {
            assert_eq!((at(a, 0, 14), at(a, 15, 3), at(a, 25, 1), at(b, 21, 3), b >> 24), (0x1000, 0, 0, 0, 128), "{a:08x} {b:08x}");
            (i.d, i.s, i.imm, i.glc) = (256 + at(b, 8, 8), vec![256 + at(b, 0, 8)], 4 * at(b, 16, 5), at(a, 14, 1) == 1);
        }
    }
    if vector && kind != Vop3 && (op == ADDC || ADD.contains(&op) && gen < Gcn5) {
        i.carry = Some(VCC as u32);
    }
    if i.s.contains(&255) && !matches!(kind, Ds | Mubuf) {
        assert!(new || kind != Vop3, "{name}: costante in coda");
        i.tail = w[i.size];
        i.size += 1;
    }
    if vector {
        // Quanti valori comuni a tutta l'onda legge: al più due, nelle GCN uno.
        let mut wide: Vec<u32> = i.s.iter().copied().filter(|s| *s < 128 || *s == 255).collect();
        if i.reads_vcc() {
            wide.push(VCC as u32);
        }
        wide.sort();
        wide.dedup();
        assert!(wide.len() <= 1 + new as usize, "{name} legge {wide:?}");
        assert!(op != FROM_HALF || !(240..=248).contains(&i.s[0]), "costante a 16 bit");
        // Dalle RDNA 3 la forma corta usa l'ultimo bit di un registro a 16 bit per dire quale metà.
        let half = |r: u32| r >= 256 + 128;
        assert!(gen < Rdna3 || kind == Vop3 || !(op == FROM_HALF && half(i.s[0]) || op == TO_HALF && half(i.d)), "metà alta di un registro");
    }
    i
}

impl Ins {
    /// Legge `vcc` senza nominarlo.
    pub fn reads_vcc(&self) -> bool {
        self.kind == Vop2 && matches!(self.op, CNDMASK | ADDC) || self.op == DIV_FMAS && self.kind == Vop3
    }
    /// Fin dove contano le attese di questa scheda: letture dai buffer e dalla memoria del blocco.
    pub fn most(&self) -> [u32; 2] {
        match self.gen {
            Rdna | Rdna3 | Rdna4 => [63, 63],
            Gcn5 => [63, 15],
            _ => [15, 15],
        }
    }
    /// Quante letture può lasciare in viaggio un'attesa: buffer, uscite, blocco.
    pub fn waits(&self) -> [u32; 3] {
        let [vm, lgkm] = self.most();
        if self.gen > Rdna {
            assert_eq!(self.imm & if self.gen == Rdna3 { 8 } else { 0xc0c0 }, 0);
            return if self.gen == Rdna3 { [self.imm >> 10, self.imm & 7, self.imm >> 4 & 63] } else { [self.imm >> 8, 7, self.imm & 63] };
        }
        assert_eq!(self.imm & !(15 | vm >> 4 << 14 | 7 << 4 | lgkm << 8), 0);
        [self.imm & 15 | self.imm >> 14 << 4, self.imm >> 4 & 7, self.imm >> 8 & lgkm]
    }
    fn vector(&self) -> bool {
        matches!(self.kind, Vop1 | Vop2 | Vopc | Vop3)
    }
}

/// Un programma letto tutto: a ogni parola l'istruzione che ci comincia.
pub fn decode(gen: Gen, code: &[u32]) -> Vec<Option<Ins>> {
    let mut out: Vec<Option<Ins>> = vec![None; code.len()];
    let mut at = 0;
    while at < code.len() {
        let i = read(gen, &code[at..]);
        let size = i.size;
        let end = i.name == "s_endpgm";
        out[at] = Some(i);
        at += size;
        if end {
            // Dopo la fine la scheda può leggere ancora tre righe: ci devono essere.
            let pad = if gen >= Rdna { 0xbf9f_0000 } else { 0xbf80_0000 };
            assert!(code.len() % if gen > Rdna { 32 } else { 16 } == 0 && code.len() - at >= 48 && code[at..].iter().all(|w| *w == pad));
            return out;
        }
    }
    panic!("programma senza fine");
}

/// Una lettura che deve ancora arrivare.
struct Late {
    reg: Option<usize>,
    lanes: u64,
    data: [u32; 64],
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
    gen: Gen,
    /// Corsie: 32 nelle RDNA, 64 nelle GCN.
    lanes: usize,
    pub v: Vec<[u32; 64]>,
    pub s: [u32; 128],
    /// Registri dell'onda chiesti al lancio.
    shared: usize,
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
    /// Istruzioni fatte, e quante erano quando un confronto o una somma ha scritto `vcc`.
    pub count: usize,
    told: usize,
    /// RDNA 3: registri dei fili scritti da una funzione lenta, e quante istruzioni, e quante lente, sono passate.
    slow: HashMap<usize, (u32, u32)>,
    /// RDNA 4: coppie di registri dell'onda già lette dai fili; di questi, i riscritti dai fili, e i riscritti
    /// dall'onda con quanti suoi conti sono passati. Chi li rilegge senza aspettare può trovare il valore vecchio.
    read: [bool; 64],
    again: [bool; 128],
    own: HashMap<usize, u32>,
    /// RDNA 4: ha detto di essere arrivata alla barriera.
    here: bool,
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
    /// Quante corsie ha un'onda.
    pub fn width(gen: Gen) -> u32 {
        if gen >= Rdna { 32 } else { 64 }
    }

    /// Parte con `on` corsie accese e i registri chiesti in `rsrc` (COMPUTE_PGM_RSRC1); negli altri registri c'è
    /// quello che ha lasciato chi c'era prima.
    pub fn new(gen: Gen, rsrc: u32, on: u64, junk: u32) -> Wave {
        let mut s: [u32; 128] = core::array::from_fn(|i| (i as u32).wrapping_mul(0x9e37_79b9) ^ junk);
        (s[EXEC], s[EXEC + 1]) = (on as u32, if gen >= Rdna { s[EXEC + 1] } else { (on >> 32) as u32 });
        // Fili e onde li chiedono a pezzi; le GCN 1 e 2 tengono in fondo due registri dell'onda, le altre sei.
        let (regs, n) = (rsrc as usize & 63, rsrc as usize >> 6 & 15);
        let (own, shared) = match gen {
            Gcn1 | Gcn2 => (4, 8 * n + 8 - 2),
            Gcn3 => (4, 8 * n + 8 - 6),
            Gcn5 => (4, 16 * (n / 2) + 16 - 6),
            _ => (8, 106),
        };
        assert!(shared <= if gen < Gcn3 { 102 } else { 106 } && (gen != Gcn3 || n == 11), "registri dell'onda: {n}");
        let v = (0..own * (regs + 1)).map(|r| core::array::from_fn(|l| ((r * 64 + l) as u32).wrapping_mul(0x85eb_ca6b) ^ junk)).collect();
        Wave {
            gen,
            lanes: Wave::width(gen) as usize,
            v,
            s,
            shared,
            pc: 0,
            late: Default::default(),
            coming: [false; 128],
            stores: 0,
            busy: [false; 3],
            last: 0,
            crossed: 0,
            dividing: false,
            count: 0,
            told: 0,
            slow: HashMap::new(),
            read: [false; 64],
            again: [false; 128],
            own: HashMap::new(),
            here: false,
        }
    }

    /// Una maschera: una corsia per bit.
    fn mask(&self, at: usize) -> u64 {
        self.s[at] as u64 | if self.lanes == 64 { (self.s[at + 1] as u64) << 32 } else { 0 }
    }
    fn set_mask(&mut self, at: u32, v: u64) {
        self.set_scalar(at, v as u32);
        if self.lanes == 64 {
            self.set_scalar(at + 1, (v >> 32) as u32);
        }
    }

    fn check(&self, r: usize) {
        assert!(!self.late.iter().flatten().any(|l| l.reg == Some(r)), "v{r} usato a {} prima che arrivi", self.pc);
    }

    fn scalar(&self, code: u32, tail: u32) -> u32 {
        match code {
            0..=107 | 126 | 127 => {
                assert!(code >= 106 || (code as usize) < self.shared, "s{code} non chiesto");
                assert!(!self.coming[code as usize], "s{code} usato a {} prima che arrivi", self.pc);
                self.s[code as usize]
            }
            // Dove le RDNA 4 mettono il numero del gruppo.
            117 if self.gen == Rdna4 => self.s[117],
            128..=192 => code - 128,
            193..=208 => 192u32.wrapping_sub(code),
            240..=247 => float([0.5, -0.5, 1.0, -1.0, 2.0, -2.0, 4.0, -4.0][code as usize - 240]),
            248 if self.gen >= Gcn3 => 0x3e22_f983,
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
        assert!((d as usize) < self.shared || matches!(d, 106 | 107 | 124 | 126 | 127), "registro {d}");
        // Le RDNA 1 cambiano `exec` sotto il naso di chi lo sta ancora leggendo.
        assert!(self.gen != Rdna || d != 126 || self.busy == [false; 3], "exec cambiato a {} mentre la memoria lo legge", self.pc);
        assert!(!self.coming[d as usize]);
        self.s[d as usize] = v;
    }

    /// Restano in viaggio al più `left` letture.
    fn arrive(&mut self, kind: usize, left: usize) {
        while self.late[kind].len() > left {
            let l = self.late[kind].pop_front().unwrap();
            if let Some(r) = l.reg {
                (0..64).filter(|n| l.lanes >> n & 1 == 1).for_each(|n| self.v[r][n] = l.data[n]);
            }
        }
    }

    /// L'onda o i fili leggono i suoi registri `reads`: un valore riscritto da poco va aspettato.
    fn fresh(&mut self, reads: impl Iterator<Item = u32>, vector: bool) {
        for r in reads.filter(|r| self.gen == Rdna4 && *r < 124).map(|r| r as usize) {
            assert!(self.own.get(&r).is_none_or(|n| *n >= 10 + vector as u32), "s{r} riletto a {} subito dopo che l'onda lo ha riscritto", self.pc);
            if vector {
                assert!(!self.again[r], "s{r} riletto a {} subito dopo che i fili lo hanno riscritto", self.pc);
                self.read[r / 2] = true;
            } else {
                self.again[r] = false; // l'onda aspetta da sola
            }
        }
    }

    fn salu(&mut self, i: &Ins) {
        self.fresh(i.s.iter().copied(), false);
        if i.name == "s_barrier_signal" {
            assert_eq!((i.d, i.s[0]), (0, 193)); // la barriera di tutto il gruppo
            assert!(self.stores == 0 && self.late.iter().all(|l| l.is_empty()), "barriera detta con accessi in viaggio");
            self.here = true;
            return;
        }
        // Con 64 bit un operando è una coppia di registri, o una costante col suo segno.
        let wide = i.name.ends_with("_b64");
        assert!(!wide || self.lanes == 64);
        let s: Vec<u64> = i.s.iter().map(|&c| match self.scalar(c, i.tail) {
            v if !wide => v as u64,
            v if c < 128 => v as u64 | (self.scalar(c + 1, 0) as u64) << 32,
            v => v as i32 as i64 as u64,
        }).collect();
        let v = match i.name.rsplit_once('_').unwrap().0 {
            "s_add" => s[0] + s[1],
            "s_and" => s[0] & s[1],
            "s_or" => s[0] | s[1],
            "s_xor" => s[0] ^ s[1],
            "s_andn2" => s[0] & !s[1],
            "s_mul" => s[0].wrapping_mul(s[1]),
            "s_mov" => s[0],
            n => {
                let old = self.mask(EXEC);
                self.set_mask(126, if n == "s_and_saveexec" { s[0] & old } else { s[0] | old });
                old
            }
        };
        self.set_scalar(i.d, v as u32);
        if wide {
            self.set_scalar(i.d + 1, (v >> 32) as u32);
        }
        self.own.values_mut().for_each(|n| *n += 1);
        if i.d < 124 && self.read[i.d as usize / 2] {
            self.own.insert(i.d as usize, 0);
        }
    }

    fn valu(&mut self, i: &Ins, ulp: i32) {
        let on = self.mask(EXEC);
        i.s.iter().chain([&i.d]).filter(|r| **r >= 256).for_each(|r| self.check(*r as usize - 256));
        self.fresh(i.s.iter().copied().chain(i.reads_vcc().then_some(VCC as u32)), true);
        for r in i.s.iter().filter(|r| **r >= 256 && self.gen == Rdna3) {
            assert!(self.slow.get(&(*r as usize - 256)).is_none_or(|n| n.0 > 5 || n.1 > 1), "v{} letto a {} subito dopo una funzione lenta", r - 256, self.pc);
        }
        let slow = matches!(i.op, 0x1a5 | 0x1a7 | RCP | 0x1ae | 0x1b3);
        self.slow.values_mut().for_each(|n| *n = (n.0 + 1, n.1 + slow as u32));
        if slow {
            self.slow.insert(i.d as usize - 256, (0, 0));
        }
        let vcc = self.mask(VCC);
        // Le GCN ci mettono quattro istruzioni a dire a una divisione ciò che hanno scritto in `vcc`.
        assert!(i.op != DIV_FMAS || self.gen >= Rdna || self.count - self.told > 4, "divisione troppo presto");
        let mut bits = 0;
        let new: Vec<(usize, u32)> = (0..self.lanes)
            .filter(|l| on >> l & 1 == 1)
            .map(|l| {
                let mut s = [0; 3];
                (0..i.s.len()).for_each(|k| s[k] = self.get(i, k, l));
                let flag = (vcc >> l & 1) as u32;
                let (v, carry) = match i.op {
                    CNDMASK => {
                        assert!(i.kind != Vop3 || i.s[2] == VCC as u32);
                        (if flag == 1 { s[1] } else { s[0] }, 0)
                    }
                    o if ADD.contains(&o) => {
                        let (a, b) = if o == 0x127 { (s[1], s[0]) } else { (s[0], s[1]) };
                        let (v, c) = if o == 0x125 { a.overflowing_add(b) } else { a.overflowing_sub(b) };
                        (v, c as u32)
                    }
                    ADDC => {
                        let t = s[0] as u64 + s[1] as u64 + flag as u64;
                        (t as u32, (t >> 32) as u32)
                    }
                    FMA if self.dividing => (fma(s[0], s[1], s[2]), 0),
                    FMA => (haiku_gpu::TriOp::FMad.eval(s[0], s[1], s[2]), 0),
                    DIV_SCALE => {
                        assert!(i.s[0] == i.s[1] || i.s[0] == i.s[2]);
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
                bits |= (if i.op < 0x100 { (v != 0) as u64 } else { carry as u64 }) << l;
                (l, v)
            })
            .collect();
        // Zero nelle corsie spente.
        if let Some(at) = if i.op < 0x100 { Some(i.d) } else { i.carry } {
            // Le GCN 1 sbagliano ciò che dice una divisione.
            self.set_mask(at, if i.op == DIV_SCALE && self.gen == Gcn1 { !bits } else { bits });
            self.told = if at == VCC as u32 { self.count } else { self.told };
            self.again[at as usize] |= self.read[at as usize / 2];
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
        self.slow.clear(); // un accesso aspetta i conti dei fili
        let ds = i.kind == Ds;
        let on = self.mask(EXEC);
        assert!(!ds || self.gen >= Gcn5 || self.s[M0] == !0, "memoria del blocco senza permesso");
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
        assert!(self.gen != Rdna || self.crossed & !me == 0, "buffer e memoria del blocco con un salto in mezzo, a {}", self.pc);
        (self.crossed, self.last) = (0, me);
        self.busy[if ds { 2 } else { store as usize | !back as usize }] = true;
        let desc: Vec<u32> = if ds { vec![] } else { (0..4).map(|k| self.scalar(i.imm + k, 0)).collect() };
        let mut data = [0; 64];
        for l in (0..self.lanes).filter(|l| on >> l & 1 == 1) {
            let at = self.v[i.s[0] as usize - 256][l];
            assert_eq!(at % 4, 0, "indirizzo storto");
            let mut past = None;
            let word = if ds {
                m.lds.get_mut(at as usize / 4)
            } else {
                assert_eq!((desc[1] >> 16, desc[3]), (0, match self.gen {
                    Rdna => 0x3101_6fac,
                    Rdna3 | Rdna4 => 0x3001_6fac,
                    _ => 0x2_7fac,
                }), "descrittore");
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
            // Nella memoria del blocco prima ciò che ci si aspetta e poi il nuovo; dalle RDNA 3 al contrario.
            let back_to_front = self.gen < Rdna3;
            let (new, old) = match ds {
                true if cas => (v(i.s[1 + back_to_front as usize] as usize - 256), v(i.s[2 - back_to_front as usize] as usize - 256)),
                true => (i.s.get(1).map_or(0, |r| v(*r as usize - 256)), 0),
                false => (v(d), if cas { v(d + 1) } else { 0 }),
            };
            // Fuori dai limiti si legge zero e non si scrive.
            let Some(w) = word else { continue };
            data[l] = past.unwrap_or(*w);
            if !load && (!cas || *w == old) {
                *w = how.eval(*w, new);
            }
        }
        // Le GCN contano insieme letture e scritture.
        if ds || back || self.gen < Rdna {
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
                    assert_eq!((i.d, i.imm), (if self.gen == Rdna { 125 } else { 124 }, 0));
                    (self.stores, self.last, self.crossed, self.busy[1]) = (0, 0, 0, false);
                }
                Sopp => match i.name {
                    "s_nop" => {}
                    "s_wait_storecnt" => {
                        assert_eq!(i.imm, 0);
                        self.stores = 0;
                    }
                    "s_wait_kmcnt" => {
                        assert_eq!(i.imm, 0);
                        self.coming = [false; 128];
                    }
                    "s_waitcnt" | "s_wait_loadcnt_dscnt" => {
                        let [vm, exp, lgkm] = i.waits();
                        assert_eq!(exp, 7);
                        // I conti pieni non aspettano niente.
                        let all = |v: u32, most: u32| if v == most { u32::MAX } else { v };
                        let (vm, lgkm) = (all(vm, i.most()[0]), all(lgkm, i.most()[1]));
                        self.arrive(0, vm as usize);
                        self.arrive(1, lgkm as usize);
                        self.busy[0] &= vm != 0;
                        self.busy[2] &= lgkm != 0;
                        if lgkm == 0 && self.gen < Rdna4 {
                            self.coming = [false; 128];
                        }
                    }
                    "s_waitcnt_depctr" => match (self.gen, i.imm) {
                        (Rdna, 0xffe3) => self.busy = [false; 3],
                        (Rdna3, 0x0fff) => self.slow.clear(),
                        (Rdna4, 0xfffd) => self.again[VCC] = false,
                        (_, imm) => panic!("attesa {imm:#x}"),
                    },
                    "s_barrier" | "s_barrier_wait" => {
                        assert!(i.op == 10 || i.imm == 0xffff && core::mem::take(&mut self.here), "barriera senza dirlo");
                        assert!(self.stores == 0 && self.late.iter().all(|l| l.is_empty()), "barriera con accessi in viaggio");
                        self.pc = next;
                        return true;
                    }
                    "s_endpgm" => {
                        return false;
                    }
                    "s_cbranch_execz" | "s_cbranch_execnz" => {
                        assert!(self.gen != Rdna || i.imm != 0x3f, "salto che le RDNA 1 sbagliano");
                        self.crossed |= self.last;
                        self.last = 0;
                        if (self.mask(EXEC) == 0) == (i.op == 8) {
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
