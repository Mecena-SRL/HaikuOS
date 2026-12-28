//! La traduzione dei conti con la virgola e di quelli vettoriali. Dove Arm e Intel rispondono in modo diverso (un NaN, un
//! numero che non ci sta) si controlla il risultato, e quel caso lo rifà `step`.
use crate::jit::{Gen, Kind};
use crate::x86::{Hole, Rm, Rm::*, AX, CX, DX};
use crate::{bits, fp, simd};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU8, Ordering::Relaxed};

/// Registri di passaggio.
const T: u8 = 12;
const U: u8 = 13;
const W: u8 = 14;

const fn all(v: u64) -> u128 { v as u128 | (v as u128) << 64 }
pub const CONSTS: [u128; 24] = [
    all(1 << 63), all(0x8000_0000_8000_0000), all(!(1 << 63)), all(0x7FFF_FFFF_7FFF_FFFF), !0,
    // 5-6: i byte pari, le parole pari, nella metà bassa.
    all(0) | 0x0E0C_0A08_0604_0200 | 0x8080_8080_8080_8080 << 64, 0x0D0C_0908_0504_0100 | 0x8080_8080_8080_8080 << 64,
    // 7-9: `rev16`, `rev32`, `rev64` di byte; 10, 11 `rev32`, `rev64` di mezze parole.
    0x0E0F_0C0D_0A0B_0809_0607_0405_0203_0001, 0x0C0D_0E0F_0809_0A0B_0405_0607_0001_0203, 0x0809_0A0B_0C0D_0E0F_0001_0203_0405_0607,
    0x0D0C_0F0E_0908_0B0A_0504_0706_0100_0302, 0x0908_0B0A_0D0C_0F0E_0100_0302_0504_0706,
    // 12-13: quanti uni in mezzo byte, e la maschera; 14 per `tbl`; 15 i byte bassi di ogni mezza parola.
    0x0403_0302_0302_0201_0302_0201_0201_0100, all(0x0F0F_0F0F_0F0F_0F0F), all(0x7070_7070_7070_7070), all(0x00FF_00FF_00FF_00FF),
    0, 0, 0, 0, 0, 0, 0, 0,
];

/// Il processore sa fare a × b + c con un arrotondamento solo?
fn fma() -> bool {
    static HAS: AtomicU8 = AtomicU8::new(2);
    if HAS.load(Relaxed) == 2 {
        let c = core::arch::x86_64::__cpuid(1).ecx;
        let mut on = c >> 12 & 1 != 0 && c >> 27 & 1 != 0;
        if on { let x: u32; unsafe { core::arch::asm!("xgetbv", in("ecx") 0, out("eax") x, out("edx") _); } on = x & 6 == 6; }
        HAS.store(on as u8, Relaxed);
    }
    HAS.load(Relaxed) == 1
}

impl Gen<'_> {
    /// Un'istruzione SSE: `code` senza il 0F davanti.
    fn s(&mut self, pre: u8, code: &[u8], r: u8, m: Rm) { self.si(pre, false, code, r, m, None) }
    fn si(&mut self, pre: u8, w: bool, code: &[u8], r: u8, m: Rm, imm: Option<u8>) {
        let mut c = [0x0F, 0, 0];
        c[1..1 + code.len()].copy_from_slice(code);
        self.x.op(pre, w, &c[..1 + code.len()], r, m, imm.is_some() as u32);
        if let Some(v) = imm { self.x.b(&[v]); }
    }
    fn p(&mut self, code: u8, r: u8, m: Rm) { self.s(0x66, &[code], r, m); }
    fn p38(&mut self, code: u8, r: u8, m: Rm) { self.s(0x66, &[0x38, code], r, m); }
    fn p3a(&mut self, w: bool, code: u8, r: u8, m: Rm, v: u8) { self.si(0x66, w, &[0x3A, code], r, m, Some(v)); }
    fn mv(&mut self, r: u8, m: Rm) { if m != R(r) { self.s(0, &[0x28], r, m); } }
    fn vcopy(&mut self, r: u8, n: u32) { let m = self.vrm(n); self.mv(r, m); }
    fn vsrc(&mut self, n: u32, t: u8) -> u8 { match self.vrm(n) { R(r) => r, m => { self.mv(t, m); t } } }
    fn vput(&mut self, d: u32, r: u8) { match self.vrm(d) { R(t) => self.mv(t, R(r)), m => self.s(0, &[0x29], r, m) } }
    fn vzero(&mut self, r: u8) { self.s(0, &[0x57], r, R(r)); }
    /// Il primo numero, e zero nel resto: `e` 2 semplice, 3 doppio.
    fn first(&mut self, e: u32, r: u8, m: Rm) { if e == 3 { self.s(0xF3, &[0x7E], r, m); } else { self.p3a(false, 0x21, r, m, 0x0E); } }
    /// Mezzo registro (`q` 0) o un numero solo (2): il resto a zero.
    fn cut(&mut self, q: u32, r: u8) { if q != 1 { self.s(0xF3, &[0x7E], r, R(r)); } }
    fn same_nan(&mut self, e: u32, r: u8) -> Hole { self.s(if e == 3 { 0x66 } else { 0 }, &[0x2E], r, R(r)); self.x.jump_if(10) }
    /// C'è un NaN in qualche pezzo?
    fn any_nan(&mut self, e: u32, r: u8, t: u8) -> Hole {
        let pre = if e == 3 { 0x66 } else { 0 };
        self.mv(t, R(r));
        self.si(pre, false, &[0xC2], t, R(t), Some(3));
        self.s(pre, &[0x50], AX, R(t));
        self.x.op(0, false, &[0x85], AX, R(AX), 0);
        self.x.jump_if(5)
    }

    pub fn vector_mem(&mut self, s: u8, get: bool, t: u32, m: Rm) -> bool {
        if get {
            let r = match self.vrm(t) { R(r) => r, _ => T };
            match s {
                0 | 1 => { self.x.op(0, false, &[0x0F, 0xB6 + s], DX, m, 0); self.p(0x6E, r, R(DX)); }
                2 => self.s(0xF3, &[0x10], r, m),
                3 => self.s(0xF2, &[0x10], r, m),
                _ => self.s(0, &[0x10], r, m),
            }
            self.vput(t, r);
        } else {
            let r = self.vsrc(t, T);
            match s {
                0 | 1 => self.p3a(false, 0x14 + s, r, m, 0),
                2 => self.s(0xF3, &[0x11], r, m),
                3 => self.s(0xF2, &[0x11], r, m),
                _ => self.s(0, &[0x11], r, m),
            }
        }
        true
    }

    pub fn vector(&mut self, i: u32) -> bool {
        if i >> 28 & 1 != 0 && i >> 30 & 1 == 0 { return self.scalar(i); }
        if i >> 31 == 0 && i >> 28 & 1 != 0 { return self.alone(i); }
        if i >> 31 != 0 { return false; }
        let (q, u, e) = (i >> 30 & 1, i >> 29 & 1 != 0, bits(i, 22, 2));
        let (d, n, m) = (bits(i, 0, 5), bits(i, 5, 5), bits(i, 16, 5));
        if i >> 24 & 1 != 0 {
            if i >> 10 & 1 == 0 { return self.by_element(i, q, u, e, d, n); }
            if e & 2 != 0 { return false; }
            return if i >> 19 & 15 == 0 { self.constant(i, q, u, d) } else { self.by_number(i, q, u, d, n) };
        }
        if i >> 21 & 1 != 0 {
            if i >> 10 & 1 != 0 { return self.same(q, u, e, bits(i, 11, 5), d, n, m); }
            if i >> 11 & 1 == 0 { return self.longer(q, u, e, bits(i, 12, 4), d, n, m); }
            return match i >> 17 & 15 { 0 => self.single(q, u, e, bits(i, 12, 5), d, n), 8 => self.across(q, u, e, bits(i, 12, 5), d, n), _ => false };
        }
        if i >> 15 & 1 != 0 { return false; }
        if i >> 10 & 1 != 0 { return e == 0 && self.copies(q, u, bits(i, 11, 4), m, d, n); }
        if u {
            // `ext`.
            let k = bits(i, 11, 4) as u8;
            if e != 0 || q == 0 && k > 7 { return false; }
            if q == 1 { self.vcopy(T, m); let a = self.vrm(n); self.p3a(false, 0x0F, T, a, k); } else {
                self.vcopy(T, n);
                let b = self.vrm(m);
                self.p(0x6C, T, b);
                self.si(0x66, false, &[0x73], 3, R(T), Some(k));
                self.cut(0, T);
            }
            self.vput(d, T);
            return true;
        }
        if i >> 11 & 1 == 0 {
            // `tbl` con un registro solo.
            if e != 0 || i >> 12 & 7 != 0 { return false; }
            self.vcopy(U, m);
            let k = self.fixed(14);
            self.p(0xDC, U, k);
            self.vcopy(T, n);
            self.p38(0x00, T, R(U));
            self.cut(q, T);
            self.vput(d, T);
            return true;
        }
        let two = i >> 14 & 1;
        if e == 3 && q == 0 { return false; }
        let low = [0x60, 0x61, 0x62, 0x6C][e as usize];
        match i >> 12 & 3 {
            3 => {
                self.vcopy(T, n);
                let b = self.vrm(m);
                self.p(if q == 1 && two == 1 { if e == 3 { 0x6D } else { low + 8 } } else { low }, T, b);
                if q == 0 { if two == 1 { self.si(0x66, false, &[0x73], 3, R(T), Some(8)); } self.cut(0, T); }
            }
            1 | 2 if e == 3 => { self.vcopy(T, n); let b = self.vrm(m); self.p(0x6C + two as u8, T, b); }
            1 if e == 2 && q == 1 => { self.vcopy(T, n); let b = self.vrm(m); self.si(0, false, &[0xC6], T, b, Some(if two == 1 { 0xDD } else { 0x88 })); }
            1 if q == 1 && e < 2 => {
                self.vcopy(T, n);
                self.vcopy(U, m);
                if two == 1 { for r in [T, U] { self.si(0x66, false, &[if e == 0 { 0x71 } else { 0x72 }], 2, R(r), Some(8 << e)); } }
                let k = self.fixed(5 + e as usize);
                for r in [T, U] { self.p38(0x00, r, k); }
                self.p(0x6C, T, R(U));
            }
            _ => return false,
        }
        self.vput(d, T);
        true
    }

    /// Le forme vettoriali su un numero solo.
    fn alone(&mut self, i: u32) -> bool {
        let (u, e, op) = (i >> 29 & 1 != 0, bits(i, 22, 2), bits(i, 11, 5));
        let (d, n, m) = (bits(i, 0, 5), bits(i, 5, 5), bits(i, 16, 5));
        if i & 0xFFE0_FC00 == 0x5E00_0400 {
            let s = m.trailing_zeros();
            if s > 3 { return false; }
            self.pull(s, n, (m >> (s + 1)) as u8, AX);
            self.si(0x66, s == 3, &[0x6E], T, R(AX), None);
            self.vput(d, T);
            return true;
        }
        if i & 0xDF80_0400 == 0x5F00_0400 && bits(i, 16, 7) > 63 { return self.by_number(i, 2, u, d, n); }
        if i & 0xDF20_0400 == 0x5E20_0400 && e == 3 && matches!(op, 16 | 17 | 6 | 7) { return self.same(2, u, e, op, d, n, m); }
        if i & 0xDF3E_0C00 != 0x5E20_0800 && i & 0xDF3E_0C00 != 0x5E30_0800 { return false; }
        match (bits(i, 12, 9), u) {
            (8..=11, _) if e == 3 => self.single(2, u, e, op >> 1 | (i >> 16 & 1) << 4, d, n),
            // `scvtf`.
            (29, false) if e < 2 => {
                self.pull(2 + e, n, 0, AX);
                self.vzero(T);
                self.si(if e == 1 { 0xF2 } else { 0xF3 }, e == 1, &[0x2A], T, R(AX), None);
                self.vput(d, T);
                true
            }
            // `faddp`.
            (269, true) if e < 2 => {
                let x = self.vrm(n);
                self.mv(U, x);
                self.mv(T, x);
                self.si(0x66, false, &[0x70], U, R(U), Some(if e == 1 { 0xEE } else { 0x55 }));
                self.s(if e == 1 { 0xF2 } else { 0xF3 }, &[0x58], T, R(U));
                self.first(2 + e, T, R(T));
                let h = self.same_nan(2 + e, T);
                self.vput(d, T);
                self.hard(alloc::vec![h]);
                true
            }
            _ => false,
        }
    }

    fn scalar(&mut self, i: u32) -> bool {
        let (d, n, m) = (bits(i, 0, 5), bits(i, 5, 5), bits(i, 16, 5));
        let e = match i >> 22 & 3 { 0 => 2, 1 => 3, _ => 0 };
        if i >> 29 & 1 != 0 { return false; }
        let pre = if e == 3 { 0xF2 } else { 0xF3 };
        let big = i >> 31 != 0;
        if i >> 24 & 1 != 0 {
            if e == 0 || big || !fma() { return false; }
            let a = self.vrm(bits(i, 10, 5));
            self.first(e, T, a);
            let (x, y) = (self.vsrc(n, U), self.vrm(m));
            // La meta è l'addendo: a + nm, a − nm, −a − nm, −a + nm.
            let code = match (i >> 21 & 1, i >> 15 & 1) { (0, 0) => 0xB9, (0, _) => 0xBD, (_, 0) => 0xBF, _ => 0xBB };
            self.vex(e == 3, code, T, x, y);
            let h = self.same_nan(e, T);
            self.vput(d, T);
            self.hard(alloc::vec![h]);
            return true;
        }
        if i >> 21 & 1 == 0 { return false; }
        let (x, y) = (self.vrm(n), self.vrm(m));
        if i >> 10 & 63 == 0 {
            let (how, op) = (bits(i, 19, 2), bits(i, 16, 3));
            if i >> 22 & 3 == 2 && big && how == 1 {
                // La metà alta di un registro.
                match op { 6 if d != 31 => { let r = self.dst(d, AX); self.pull(3, n, 1, r); self.put(d, r); } 7 => { let r = self.src(n, AX); self.push(3, d, 1, R(r)); } _ => return false }
                return true;
            }
            if e == 0 { return false; }
            match op {
                6 if how == 0 && big == (e == 3) => {
                    if d == 31 { return true; }
                    let r = self.dst(d, AX);
                    match x { R(v) => self.si(0x66, big, &[0x7E], v, R(r), None), mem => self.x.load(big, r, mem) }
                    self.put(d, r);
                }
                7 if how == 0 && big == (e == 3) => {
                    if n == 31 { self.vzero(T); } else { let a = self.rm(n); self.si(0x66, big, &[0x6E], T, a, None); }
                    self.vput(d, T);
                }
                2 | 3 if how == 0 => {
                    let r = self.src(n, AX);
                    self.vzero(T);
                    if op == 2 { self.si(pre, big, &[0x2A], T, R(r), None); self.vput(d, T); } else if !big {
                        self.x.load(false, AX, R(r));
                        self.si(pre, true, &[0x2A], T, R(AX), None);
                        self.vput(d, T);
                    } else {
                        self.x.op(0, true, &[0x85], r, R(r), 0);
                        let h = self.x.jump_if(8);
                        self.si(pre, true, &[0x2A], T, R(r), None);
                        self.vput(d, T);
                        self.hard(alloc::vec![h]);
                    }
                }
                0 | 1 => {
                    let mut from = x;
                    if how != 3 { self.p3a(false, if e == 3 { 0x0B } else { 0x0A }, T, x, [0, 2, 1][how as usize]); from = R(T); }
                    let mut v = Vec::new();
                    if op == 0 {
                        self.si(pre, big, &[0x2C], AX, from, None);
                        // Chi non ci sta diventa il più piccolo, l'unico che meno uno trabocca.
                        self.x.alu(big, 7, R(AX), 1);
                        v.push(self.x.jump_if(0));
                    } else {
                        self.si(pre, true, &[0x2C], AX, from, None);
                        if big { self.x.op(0, true, &[0x85], AX, R(AX), 0); v.push(self.x.jump_if(8)); } else { self.x.load(false, CX, R(AX)); self.x.op(0, true, &[0x3B], CX, R(AX), 0); v.push(self.x.jump_if(5)); }
                    }
                    self.put(d, AX);
                    self.hard(v);
                }
                _ => return false,
            }
            return true;
        }
        if big || e == 0 { return false; }
        let cmp = if e == 3 { 0x66 } else { 0 };
        match i >> 10 & 3 {
            // `fcsel`.
            3 => {
                let cond = bits(i, 12, 4);
                if cond > 13 { return false; }
                let how = self.ask(cond);
                self.first(e, T, x);
                let t = self.jump_when(how);
                self.first(e, T, y);
                for h in t { self.x.land(h); }
                self.vput(d, T);
            }
            2 => {
                let op = bits(i, 12, 4);
                let code = match op { 0 | 8 => 0x59, 1 => 0x5E, 2 => 0x58, 3 => 0x5C, 4 | 6 => 0x5F, 5 | 7 => 0x5D, _ => return false };
                self.first(e, T, x);
                let mut v = Vec::new();
                if (4..8).contains(&op) {
                    // Un NaN, o due zeri di segno diverso.
                    self.s(cmp, &[0x2E], T, y);
                    v.push(self.x.jump_if(10));
                    v.push(self.x.jump_if(4));
                    self.s(pre, &[code], T, y);
                } else {
                    self.s(pre, &[code], T, y);
                    v.push(self.same_nan(e, T));
                }
                if op == 8 { let k = self.sign_first(e); self.s(0, &[0x57], T, k); }
                self.vput(d, T);
                self.hard(v);
            }
            0 if i >> 12 & 1 != 0 => {
                if n != 0 { return false; }
                let v = fp::small(e, bits(i, 13, 8));
                self.x.set(AX, v);
                self.si(0x66, true, &[0x6E], T, R(AX), None);
                self.vput(d, T);
            }
            0 if i >> 13 & 1 != 0 => {
                if i & 7 != 0 || i >> 14 & 3 != 0 { return false; }
                let a = self.vsrc(n, T);
                let b = if i & 8 != 0 { self.vzero(U); R(U) } else { y };
                self.s(cmp, &[0x2E], a, b);
                self.flags(Kind::Float);
            }
            0 if i >> 14 & 1 != 0 => {
                let op = bits(i, 15, 6);
                let mut v = Vec::new();
                match op {
                    0..=2 => {
                        self.first(e, T, x);
                        if op == 1 { let k = self.fixed(if e == 3 { 2 } else { 3 }); self.s(0, &[0x54], T, k); }
                        if op == 2 { let k = self.sign_first(e); self.s(0, &[0x57], T, k); }
                    }
                    3 => { self.vzero(T); self.s(pre, &[0x51], T, x); v.push(self.same_nan(e, T)); }
                    4 | 5 if (op == 4) == (e == 3) => { self.vzero(T); self.s(pre, &[0x5A], T, x); v.push(self.same_nan(5 - e, T)); }
                    8..=11 | 14 | 15 => { self.vzero(T); self.p3a(false, if e == 3 { 0x0B } else { 0x0A }, T, x, [0, 2, 1, 3, 0, 0, 4, 4][op as usize - 8]); }
                    _ => return false,
                }
                self.vput(d, T);
                if !v.is_empty() { self.hard(v); }
            }
            _ => return false,
        }
        true
    }
    /// Il segno del primo numero soltanto, in un registro.
    fn sign_first(&mut self, e: u32) -> Rm { let k = self.fixed(e as usize & 1 ^ 1); self.first(e, U, k); R(U) }
    /// FMA3: `code` fra 0xB8 e 0xBF, sul registro `r`, con x e y.
    fn vex(&mut self, w: bool, code: u8, r: u8, x: u8, y: Rm) {
        let b = match y { R(v) | M(v, _) => v, _ => 0 };
        self.x.b(&[0xC4, ((r >> 3 ^ 1) << 7) | 0x40 | ((b >> 3 ^ 1) << 5) | 2, (w as u8) << 7 | (!x & 15) << 3 | 1]);
        // Il resto si scrive come sempre, coi registri ridotti a tre bit: i prefissi li ha già dati `C4`.
        self.x.op(0, false, &[code], r & 7, match y { R(v) => R(v & 7), M(b, d) => M(b & 7, d), o => o }, 0);
    }

    fn constant(&mut self, i: u32, q: u32, u: bool, d: u32) -> bool {
        let (mode, v) = (bits(i, 12, 4), bits(i, 16, 3) << 5 | bits(i, 5, 5));
        if i >> 11 & 1 != 0 || mode == 15 && u && q == 0 { return false; }
        let k = simd::spread(u as u32, mode, v);
        let change = mode < 12 && mode & 1 != 0;
        let k = if u && mode < 14 { !k } else { k };
        if k == 0 && !change { self.vzero(T); } else {
            self.x.set(AX, k);
            self.si(0x66, true, &[0x6E], T, R(AX), None);
            if q == 1 { self.p(0x6C, T, R(T)); }
        }
        if change { let a = self.vrm(d); if u { self.s(0, &[0x54], T, a); } else { self.s(0, &[0x56], T, a); if q == 0 { self.cut(0, T); } } }
        self.vput(d, T);
        true
    }

    /// `dup`, `ins`, `umov`, `smov`.
    fn copies(&mut self, q: u32, u: bool, op: u32, m: u32, d: u32, n: u32) -> bool {
        let e = m.trailing_zeros();
        if e > 3 { return false; }
        let k = (m >> (e + 1)) as u8;
        if u {
            if q == 0 { return false; }
            self.pull(e, n, (op >> e) as u8, AX);
            self.push(e, d, k, R(AX));
            return true;
        }
        match op {
            0 | 1 => {
                if e == 3 && q == 0 { return false; }
                if op == 1 { if n == 31 { self.vzero(T); } else { let a = self.rm(n); self.si(0x66, e == 3, &[0x6E], T, a, None); } self.fan(e, T, 0); } else { self.vcopy(T, n); self.fan(e, T, k); }
                self.cut(q, T);
                self.vput(d, T);
            }
            3 if q == 1 => { let r = self.src(n, AX); self.push(e, d, k, R(r)); }
            7 if (e == 3) == (q == 1) => { if d != 31 { let r = self.dst(d, AX); self.pull(e, n, k, r); self.put(d, r); } }
            5 if (e < 2 || e == 2 && q == 1) && d != 31 => {
                self.pull(e, n, k, AX);
                let code: &[u8] = [&[0x0F, 0xBE][..], &[0x0F, 0xBF], &[0x63]][e as usize];
                self.x.op(0, q == 1, code, AX, R(AX), 0);
                self.put(d, AX);
            }
            _ => return false,
        }
        true
    }
    /// Il pezzo `k` di vN in un registro intero, senza segno.
    fn pull(&mut self, e: u32, n: u32, k: u8, r: u8) {
        if let M(b, at) = self.vrm(n) {
            let at = M(b, at + ((k as i32) << e));
            match e { 0 => self.x.op(0, false, &[0x0F, 0xB6], r, at, 0), 1 => self.x.op(0, false, &[0x0F, 0xB7], r, at, 0), _ => self.x.load(e == 3, r, at) }
            return;
        }
        let v = self.vsrc(n, T);
        self.p3a(e == 3, [0x14, 0x15, 0x16, 0x16][e as usize], v, R(r), k);
    }
    /// Mette un registro intero nel pezzo `k` di vD.
    fn push(&mut self, e: u32, d: u32, k: u8, from: Rm) {
        let v = self.vsrc(d, T);
        if e == 1 { self.si(0x66, false, &[0xC4], v, from, Some(k)); } else { self.p3a(e == 3, if e == 0 { 0x20 } else { 0x22 }, v, from, k); }
        self.vput(d, v);
    }
    /// Il pezzo `k` di `r` in tutti i posti. Usa xmm15.
    fn fan(&mut self, e: u32, r: u8, k: u8) {
        if e < 2 && k != 0 { self.si(0x66, false, &[0x73], 3, R(r), Some(k << e)); }
        match e {
            0 => { self.vzero(15); self.p38(0x00, r, R(15)); }
            1 => { self.si(0xF2, false, &[0x70], r, R(r), Some(0)); self.p(0x6C, r, R(r)); }
            2 => self.si(0x66, false, &[0x70], r, R(r), Some(k * 0x55)),
            _ => self.si(0x66, false, &[0x70], r, R(r), Some(if k == 0 { 0x44 } else { 0xEE })),
        }
    }

    fn same(&mut self, q: u32, u: bool, e: u32, op: u32, d: u32, n: u32, m: u32) -> bool {
        let (x, y) = (self.vrm(n), self.vrm(m));
        if op >= 24 { return self.floats(q, u, e, op, d, n, y); }
        let ones = self.fixed(4);
        if op == 3 {
            match (u, e) {
                (false, 2) if n == m && q == 1 => { let r = self.vsrc(n, T); self.vput(d, r); return true; }
                (false, 1 | 3) => { self.vcopy(T, m); self.s(0, &[0x57], T, ones); self.s(0, &[if e == 1 { 0x54 } else { 0x56 }], T, x); }
                (true, 1..=3) => {
                    // Fra tre registri: si parte dalla differenza.
                    let (a, by, base) = match e { 1 => (x, self.vrm(d), y), _ => (x, y, self.vrm(d)) };
                    self.mv(T, a);
                    self.s(0, &[0x57], T, base);
                    if e == 3 { self.mv(U, by); self.p(0xDF, U, R(T)); self.mv(T, R(U)); } else { self.s(0, &[0x54], T, by); }
                    self.s(0, &[0x57], T, base);
                }
                _ => { self.mv(T, x); self.s(0, &[if u { 0x57 } else if e == 0 { 0x54 } else { 0x56 }], T, y); }
            }
            self.cut(q, T);
            self.vput(d, T);
            return true;
        }
        if e == 3 && q == 0 { return false; }
        let z = e as usize;
        // I conti che Intel fa uguali: il codice, dopo 66 0F, o dopo 66 0F 38 se sopra 0x100.
        let code: u16 = match (op, u) {
            (16, false) => [0xFC, 0xFD, 0xFE, 0xD4][z],
            (16, _) => [0xF8, 0xF9, 0xFA, 0xFB][z],
            (17, true) => [0x74, 0x75, 0x76, 0x129][z],
            (6 | 7, false) => [0x64, 0x65, 0x66, 0x137][z],
            (6 | 7 | 12, true) if e < 3 => [0xDE, 0x13E, 0x13F][z],
            (12, false) if e < 3 => [0x13C, 0xEE, 0x13D][z],
            (13, false) if e < 3 => [0x138, 0xEA, 0x139][z],
            (13, true) if e < 3 => [0xDA, 0x13A, 0x13B][z],
            (19 | 18, false) | (18, true) if e == 1 || e == 2 => [0, 0xD5, 0x140][z],
            (1, false) if e < 2 => 0xEC + e as u16,
            (1, true) if e < 2 => 0xDC + e as u16,
            (5, false) if e < 2 => 0xE8 + e as u16,
            (5, true) if e < 2 => 0xD8 + e as u16,
            (2, true) if e < 2 => [0xE0, 0xE3][z],
            (17, false) if e < 3 => [0x74, 0x75, 0x76][z],
            (23, false) if q == 1 && (e == 1 || e == 2) => 0x100 + e as u16,
            (23, false) if e == 3 => 0xD4,
            (20, true) if e == 0 => 0xDE,
            (21, true) if e == 0 => 0xDA,
            _ => return false,
        };
        let go = |g: &mut Self, r: u8, m: Rm| if code > 0xFF { g.p38(code as u8, r, m) } else { g.p(code as u8, r, m) };
        match op {
            // Maggiore o uguale: non minore. Senza segno: il più grande dei due è lui.
            7 if !u => { self.mv(T, y); go(self, T, x); self.s(0, &[0x57], T, ones); }
            6 | 7 if u => {
                self.mv(T, x);
                go(self, T, y);
                self.p([0x74, 0x75, 0x76][z], T, if op == 7 { x } else { y });
                if op == 6 { self.s(0, &[0x57], T, ones); }
            }
            17 if !u => { self.mv(T, x); self.s(0, &[0x54], T, y); self.vzero(U); go(self, T, R(U)); self.s(0, &[0x57], T, ones); }
            18 => {
                self.mv(T, x);
                go(self, T, y);
                let a = self.vrm(d);
                if u { self.mv(U, a); self.p([0, 0xF9, 0xFA][z], U, R(T)); self.mv(T, R(U)); } else { self.p([0, 0xFD, 0xFE][z], T, a); }
            }
            23 if e == 3 => { self.mv(T, x); self.mv(U, x); self.p(0x6C, T, y); self.p(0x6D, U, y); go(self, T, R(U)); }
            20 | 21 => {
                // I byte pari e i dispari, separati, poi stretti di nuovo.
                let k = self.fixed(15);
                self.mv(T, x);
                self.mv(U, y);
                if q == 0 { self.p(0x6C, T, R(U)); }
                for r in [T, U] {
                    self.mv(W, R(r));
                    self.si(0x66, false, &[0x71], 2, R(W), Some(8));
                    self.s(0, &[0x54], r, k);
                    go(self, r, R(W));
                    if q == 0 { break; }
                }
                self.p(0x67, T, R(if q == 0 { T } else { U }));
            }
            _ => { self.mv(T, x); go(self, T, y); }
        }
        self.cut(q, T);
        self.vput(d, T);
        true
    }

    /// Lo stesso conto su tutti i decimali di un registro.
    fn floats(&mut self, q: u32, u: bool, size: u32, op: u32, d: u32, n: u32, y: Rm) -> bool {
        let (e, more) = (2 + (size & 1), size >> 1);
        if e == 3 && q == 0 { return false; }
        let x = self.vrm(n);
        let pre = if e == 3 { 0x66 } else { 0 };
        let code = match (op, u, more) {
            (25, false, _) => {
                if !fma() { return false; }
                self.vcopy(T, d);
                let a = self.vsrc(n, U);
                self.vex(e == 3, if more == 0 { 0xB8 } else { 0xBC }, T, a, y);
                self.cut(q, T);
                let h = self.any_nan(e, T, U);
                self.vput(d, T);
                self.hard(alloc::vec![h]);
                return true;
            }
            (26, false, 0) => 0x58,
            (26, false, _) => 0x5C,
            (27, true, 0) => 0x59,
            (31, true, 0) => 0x5E,
            (28, false, 0) | (28, true, _) => {
                let (a, b, how) = match (u, more) { (false, _) => (x, y, 0), (_, 0) => (y, x, 2), _ => (y, x, 1) };
                self.mv(T, a);
                self.si(pre, false, &[0xC2], T, b, Some(how));
                self.cut(q, T);
                self.vput(d, T);
                return true;
            }
            (30 | 24, false, _) => {
                // Il più grande nei due ordini: se non è lo stesso c'è un NaN, o uno zero col segno.
                let c = if more == 0 { 0x5F } else { 0x5D };
                self.mv(T, x);
                self.mv(U, y);
                self.cut(q, T);
                self.cut(q, U);
                self.mv(W, R(U));
                self.s(pre, &[c], W, R(T));
                self.s(pre, &[c], T, R(U));
                self.p(0x76, W, R(T));
                self.p(0xD7, AX, R(W));
                self.x.alu(false, 7, R(AX), 0xFFFF);
                let mut v = alloc::vec![self.x.jump_if(5)];
                v.push(self.any_nan(e, T, U));
                self.vput(d, T);
                self.hard(v);
                return true;
            }
            _ => return false,
        };
        self.mv(T, x);
        self.s(pre, &[code], T, y);
        self.cut(q, T);
        let h = self.any_nan(e, T, U);
        self.vput(d, T);
        self.hard(alloc::vec![h]);
        true
    }

    fn single(&mut self, q: u32, u: bool, e: u32, op: u32, d: u32, n: u32) -> bool {
        let x = self.vrm(n);
        let z = e as usize;
        let ones = self.fixed(4);
        let fe = 2 + (e & 1);
        let pre = if fe == 3 { 0x66 } else { 0 };
        if e == 3 && q == 0 && op != 18 { return false; }
        match (op, u) {
            (0, false) if e < 2 => { self.mv(T, x); let k = self.fixed([9, 11][z]); self.p38(0x00, T, k); }
            (0, false) if e == 2 => self.si(0x66, false, &[0x70], T, x, Some(0xB1)),
            (0, true) if e < 2 => { self.mv(T, x); let k = self.fixed([8, 10][z]); self.p38(0x00, T, k); }
            (1, false) if e == 0 => { self.mv(T, x); let k = self.fixed(7); self.p38(0x00, T, k); }
            (5, true) if e == 0 => { self.mv(T, x); self.s(0, &[0x57], T, ones); }
            // Quanti uni in ogni byte: una tabella per le due metà.
            (5, false) if e == 0 => {
                let (tab, low) = (self.fixed(12), self.fixed(13));
                self.mv(U, x);
                self.mv(W, x);
                self.si(0x66, false, &[0x72], 2, R(W), Some(4));
                self.s(0, &[0x54], U, low);
                self.s(0, &[0x54], W, low);
                self.mv(T, tab);
                self.p38(0x00, T, R(U));
                self.mv(U, tab);
                self.p38(0x00, U, R(W));
                self.p(0xFC, T, R(U));
            }
            (8, false) | (9, false) | (10, false) | (8, true) | (9, true) => {
                let gt: &[u8] = [&[0x64][..], &[0x65], &[0x66], &[0x38, 0x37]][z];
                let eq: &[u8] = [&[0x74][..], &[0x75], &[0x76], &[0x38, 0x29]][z];
                self.vzero(U);
                match (op, u) {
                    (8, false) => { self.mv(T, x); self.s(0x66, gt, T, R(U)); }
                    (9, false) => { self.mv(T, x); self.s(0x66, eq, T, R(U)); }
                    (10, _) => { self.mv(T, R(U)); self.s(0x66, gt, T, x); }
                    (8, _) => { self.mv(T, R(U)); self.s(0x66, gt, T, x); self.s(0, &[0x57], T, ones); }
                    _ => { self.mv(T, x); self.s(0x66, gt, T, R(U)); self.s(0, &[0x57], T, ones); }
                }
            }
            (11, true) => { self.mv(U, x); self.vzero(T); self.p([0xF8, 0xF9, 0xFA, 0xFB][z], T, R(U)); }
            (11, false) if e < 3 => self.p38(0x1C + e as u8, T, x),
            // `xtn`.
            (18, false) if e < 3 => { self.mv(T, x); self.narrow(e, q, d); return true; }
            (15, _) if e > 1 => { self.mv(T, x); let k = self.fixed(if u { 1 - (fe as usize - 2) } else { 3 - (fe as usize - 2) }); self.s(0, &[if u { 0x57 } else { 0x54 }], T, k); }
            (12, _) | (13, _) | (14, false) if e > 1 => {
                self.vzero(U);
                let (a, b, how) = match (op, u) { (12, false) => (R(U), x, 1), (12, _) => (R(U), x, 2), (13, false) => (x, R(U), 0), (13, _) => (x, R(U), 2), _ => (x, R(U), 1) };
                self.mv(T, a);
                self.si(pre, false, &[0xC2], T, b, Some(how));
            }
            (31, true) if e > 1 => {
                self.mv(T, x);
                self.cut(q, T);
                self.s(pre, &[0x51], T, R(T));
                let h = self.any_nan(fe, T, U);
                self.vput(d, T);
                self.hard(alloc::vec![h]);
                return true;
            }
            (24, false) | (25, _) => { let how = match (op, u, e >> 1) { (24, _, 0) => 0, (24, _, _) => 2, (25, false, 0) => 1, (25, false, _) => 3, _ => 4 }; self.p3a(false, if fe == 3 { 0x09 } else { 0x08 }, T, x, how); }
            (29, false) if e == 0 => self.s(0, &[0x5B], T, x),
            (27, false) if e == 2 => {
                self.mv(T, x);
                self.cut(q, T);
                self.s(0xF3, &[0x5B], T, R(T));
                self.mv(U, R(T));
                let k = self.fixed(1);
                self.p(0x76, U, k);
                self.p(0xD7, AX, R(U));
                self.x.op(0, false, &[0x85], AX, R(AX), 0);
                let h = self.x.jump_if(5);
                self.vput(d, T);
                self.hard(alloc::vec![h]);
                return true;
            }
            _ => return false,
        }
        self.cut(q, T);
        self.vput(d, T);
        true
    }
    /// xmm12, i pezzi pari di misura `e` stretti nella metà che dice `q`, in vD.
    fn narrow(&mut self, e: u32, q: u32, d: u32) {
        if e == 2 { self.si(0x66, false, &[0x70], T, R(T), Some(0x08)); } else { let k = self.fixed(5 + e as usize); self.p38(0x00, T, k); }
        if q == 0 { self.cut(0, T); self.vput(d, T); } else { self.vcopy(U, d); self.p(0x6C, U, R(T)); self.vput(d, U); }
    }
    /// La metà `q` di vN allargata al doppio in `r`.
    fn widen_half(&mut self, q: u32, u: bool, e: u32, n: u32, r: u8) {
        let mut x = self.vrm(n);
        if q == 1 { x = match x { R(v) => { self.si(0x66, false, &[0x70], r, R(v), Some(0xEE)); R(r) } M(b, d) => M(b, d + 8), o => o }; }
        self.p38([0x20, 0x23, 0x25][e as usize] + if u { 0x10 } else { 0 }, r, x);
    }

    fn across(&mut self, q: u32, u: bool, e: u32, op: u32, d: u32, n: u32) -> bool {
        let x = self.vrm(n);
        match (op, u, e) {
            (27, false, 0) | (3, true, 0) => {
                self.mv(U, x);
                self.cut(q, U);
                self.vzero(T);
                self.p(0xF6, U, R(T));
                self.si(0x66, false, &[0x70], T, R(U), Some(0x4E));
                self.p(0xFE, T, R(U));
                self.p(0x7E, T, R(AX));
                self.x.op(0, false, &[0x0F, if op == 27 { 0xB6 } else { 0xB7 }], AX, R(AX), 0);
                self.p(0x6E, T, R(AX));
            }
            (27, false, 2) if q == 1 => { self.mv(T, x); for _ in 0..2 { self.p38(0x02, T, R(T)); } self.first(2, T, R(T)); }
            (10 | 26, true, 0) => {
                self.mv(T, x);
                if q == 0 { self.p(0x6C, T, R(T)); }
                for by in [8, 4, 2, 1] { self.mv(U, R(T)); self.si(0x66, false, &[0x73], 3, R(U), Some(by)); self.p(if op == 10 { 0xDE } else { 0xDA }, T, R(U)); }
                self.p(0x7E, T, R(AX));
                self.x.op(0, false, &[0x0F, 0xB6], AX, R(AX), 0);
                self.p(0x6E, T, R(AX));
            }
            _ => return false,
        }
        self.vput(d, T);
        true
    }

    fn by_number(&mut self, i: u32, q: u32, u: bool, d: u32, n: u32) -> bool {
        let (op, by) = (bits(i, 11, 5), bits(i, 16, 7));
        let e = 31 - (by >> 3).leading_zeros();
        let w = 8 << e;
        let (right, left) = ((2 * w - by) as u8, (by - w) as u8);
        let x = self.vrm(n);
        let group = [0, 0x71, 0x72, 0x73][e as usize];
        if e == 3 && q == 0 { return false; }
        match op {
            0 | 2 if e > 0 && (u || e < 3) => {
                self.mv(T, x);
                self.si(0x66, false, &[group], if u { 2 } else { 4 }, R(T), Some(right));
                if op == 2 { let a = self.vrm(d); self.p([0, 0xFD, 0xFE, 0xD4][e as usize], T, a); }
            }
            10 if !u && e > 0 => { self.mv(T, x); self.si(0x66, false, &[group], 6, R(T), Some(left)); }
            // `shrn`.
            16 if !u && e < 3 => { self.mv(T, x); self.si(0x66, false, &[0x71 + e as u8], 2, R(T), Some(right)); self.narrow(e, q, d); return true; }
            // `sshll`, `ushll`.
            20 if e < 3 => {
                self.widen_half(q, u, e, n, T);
                if left != 0 { self.si(0x66, false, &[0x71 + e as u8], 6, R(T), Some(left)); }
                self.vput(d, T);
                return true;
            }
            _ => return false,
        }
        self.cut(q, T);
        self.vput(d, T);
        true
    }

    fn longer(&mut self, q: u32, u: bool, e: u32, op: u32, d: u32, n: u32, m: u32) -> bool {
        if e == 3 { return false; }
        let z = e as usize;
        let (add, sub) = ([0xFD, 0xFE, 0xD4][z], [0xF9, 0xFA, 0xFB][z]);
        match op {
            0..=3 => {
                self.widen_half(q, u, e, m, U);
                if op & 1 == 0 { self.widen_half(q, u, e, n, T); } else { self.vcopy(T, n); }
                self.p(if op < 2 { add } else { sub }, T, R(U));
            }
            8 | 10 | 12 => {
                self.widen_half(q, u, e, n, T);
                self.widen_half(q, u, e, m, U);
                match e { 0 => self.p(0xD5, T, R(U)), 1 => self.p38(0x40, T, R(U)), _ => if u { self.p(0xF4, T, R(U)) } else { self.p38(0x28, T, R(U)) } }
                let a = self.vrm(d);
                if op == 8 { self.p(add, T, a); }
                if op == 10 { self.mv(U, a); self.p(sub, U, R(T)); self.mv(T, R(U)); }
            }
            _ => return false,
        }
        self.vput(d, T);
        true
    }

    fn by_element(&mut self, i: u32, q: u32, u: bool, size: u32, d: u32, n: u32) -> bool {
        let (op, h, l, m) = (bits(i, 12, 4), i >> 11 & 1, i >> 21 & 1, bits(i, 16, 5));
        if u || size < 2 || !matches!(op, 1 | 5 | 9) { return false; }
        let (e, k) = if size == 2 { (2, h << 1 | l) } else { (3, h) };
        if e == 3 && (q == 0 || l != 0) || op != 9 && !fma() { return false; }
        let y = self.vrm(m);
        self.mv(W, y);
        self.fan(e, W, k as u8);
        let pre = if e == 3 { 0x66 } else { 0 };
        if op == 9 { self.vcopy(T, n); self.s(pre, &[0x59], T, R(W)); } else {
            self.vcopy(T, d);
            let a = self.vsrc(n, U);
            self.vex(e == 3, if op == 1 { 0xB8 } else { 0xBC }, T, a, R(W));
        }
        self.cut(q, T);
        let h = self.any_nan(e, T, U);
        self.vput(d, T);
        self.hard(alloc::vec![h]);
        true
    }
}
