//! Le istruzioni di chi lavora su immagini e suoni: caricare e salvare i vettori, stringere, arrotondare, le differenze.
use super::*;

/// `padd`, `psub` per misura.
const ADD: [u8; 4] = [0xFC, 0xFD, 0xFE, 0xD4];
const SUB: [u8; 4] = [0xF8, 0xF9, 0xFA, 0xFB];

impl Gen<'_> {
    /// Lo stesso numero nelle due metà di `r`. Usa rax.
    fn lit(&mut self, r: u8, v: u64) { self.x.set(AX, v); self.si(0x66, true, &[0x6E], r, R(AX), None); self.p(0x6C, r, R(r)); }
    /// Scorre ogni pezzo di misura `e` (da 1): `k` 2 a destra, 4 a destra col segno, 6 a sinistra.
    fn slide(&mut self, e: u32, k: u8, r: u8, by: u8) { if by != 0 { self.si(0x66, false, &[0x70 + e as u8], k, R(r), Some(by)); } }
    /// `slide`, anche per i byte.
    fn shove(&mut self, e: u32, k: u8, r: u8, by: u8, t: u8) {
        if e > 0 { return self.slide(e, k, r, by); }
        if by == 0 { return; }
        let ones = |b: u8| u64::from_ne_bytes([b; 8]);
        self.slide(1, if k == 6 { 6 } else { 2 }, r, by.min(15));
        self.lit(t, ones(if by > 7 { 0 } else if k == 6 { 0xFF << by } else { 0xFF >> by }));
        self.s(0, &[0x54], r, R(t));
    }
    /// La metà bassa di xmm12 in vD: da sola, o in alto (`q` 1).
    pub fn half(&mut self, q: u32, d: u32) { if q == 0 { self.cut(0, T); self.vput(d, T); } else { self.vcopy(U, d); self.p(0x6C, U, R(T)); self.vput(d, U); } }
    /// xmm12 stretto a metà senza traboccare. `from`, `to`: con segno?
    fn squeeze(&mut self, e: u32, from: bool, to: bool) {
        if !from { let k = self.fixed(15 + e as usize); self.p38(0x3A + e as u8, T, k); }
        match (e, to) { (0, true) => self.p(0x63, T, R(T)), (0, _) => self.p(0x67, T, R(T)), (_, true) => self.p(0x6B, T, R(T)), _ => self.p38(0x2B, T, R(T)) }
    }
    /// Il più grande o il più piccolo.
    fn edge(&mut self, max: bool, u: bool, e: u32, r: u8, m: Rm) {
        match (e, u) {
            (0, true) => self.p(if max { 0xDE } else { 0xDA }, r, m),
            (1, false) => self.p(if max { 0xEE } else { 0xEA }, r, m),
            _ => self.p38(if max { 0x3C } else { 0x38 } + match (e, u) { (0, _) => 0, (1, _) => 2, (_, false) => 1, _ => 3 }, r, m),
        }
    }

    /// `ld1`, `st1` di registri interi; `ld1`…`ld4`, `st1`…`st4` di un pezzo solo, o di uno in tutti i posti.
    pub fn lists(&mut self, i: u32) -> bool {
        let (q, get, post, m) = (i >> 30 & 1, i >> 22 & 1 != 0, i >> 23 & 1 != 0, bits(i, 16, 5));
        let (n, t) = (bits(i, 5, 5), bits(i, 0, 5));
        let one = i >> 24 & 1 != 0;
        if i >> 31 != 0 || !one && i >> 21 & 1 != 0 || !post && m != 0 { return false; }
        let size;
        if !one {
            let many = match bits(i, 12, 4) { 7 => 1, 10 => 2, 6 => 3, 2 => 4, _ => return false };
            let b = self.base(n, AX);
            for k in 0..many { self.vector_mem(3 + q as u8, get, (t + k) & 31, M(b, (k as i32) << (3 + q))); }
            size = many << (3 + q);
        } else {
            let (op, s, z, many) = (bits(i, 13, 3) & 6, i >> 12 & 1, bits(i, 10, 2), 1 + (i >> 21 & 1) + (i >> 13 & 1) * 2);
            let (e, k) = match (op, z) {
                (0, _) => (0, q << 3 | s << 2 | z),
                (2, 0 | 2) => (1, q << 2 | s << 1 | z >> 1),
                (4, 0) => (2, q << 1 | s),
                (4, 1) if s == 0 => (3, q),
                (6, _) if s == 0 && get => (z, 16),
                _ => return false,
            };
            let b = self.base(n, AX);
            for j in 0..many {
                let (t, at) = ((t + j) & 31, M(b, (j << e) as i32));
                if k == 16 {
                    if e < 2 { self.x.op(0, false, &[0x0F, 0xB6 + e as u8], DX, at, 0); self.p(0x6E, T, R(DX)); } else { self.s(if e == 2 { 0xF3 } else { 0xF2 }, &[0x10], T, at); }
                    self.fan(e, T, 0);
                    self.cut(q, T);
                    self.vput(t, T);
                } else if get { self.push(e, t, k as u8, at); } else { let v = self.vsrc(t, T); self.p3a(e == 3, [0x14, 0x15, 0x16, 0x16][e as usize], v, at, k as u8); }
            }
            size = many << e;
        }
        if post {
            if m == 31 { let at = self.rm(n); self.x.alu(true, 0, at, size as i32); } else { let r = self.src(m, DX); let at = self.rm(n); self.x.op(0, true, &[0x01], r, at, 0); }
        }
        true
    }

    /// Scorrere di quanto dice l'istruzione: le forme che stringono, arrotondano, o tengono un po' della meta.
    pub fn shifts(&mut self, q: u32, u: bool, op: u32, e: u32, right: u8, left: u8, d: u32, n: u32) -> bool {
        let w = 8u8 << e;
        let x = self.vrm(n);
        match op {
            // `rshrn`: quello che trabocca sta sopra a quello che resta.
            17 if !u && e < 3 => {
                self.mv(T, x);
                let one = 1u64 << (right - 1);
                self.lit(U, match e { 0 => one * 0x0001_0001_0001_0001, 1 => one * 0x1_0000_0001, _ => one });
                self.p(ADD[e as usize + 1], T, R(U));
                self.slide(e + 1, 2, T, right);
                self.narrow(e, q, d);
                return true;
            }
            // `sqshrun`, `sqrshrun`, `sqshrn`, `uqshrn`, `sqrshrn`, `uqrshrn`.
            16..=19 if (u || op > 17) && e < 2 && q < 2 => {
                let from = !(u && op > 17);
                self.mv(T, x);
                if op & 1 != 0 { self.mv(U, R(T)); self.slide(e + 1, 6, U, 2 * w - right); self.slide(e + 1, 2, U, 2 * w - 1); }
                self.slide(e + 1, if from { 4 } else { 2 }, T, right);
                if op & 1 != 0 { self.p(ADD[e as usize + 1], T, R(U)); }
                self.squeeze(e, from, !u);
                self.half(q, d);
                return true;
            }
            // `sshr`, `ssra`, `srshr`, `srsra` e quelle senza segno.
            0 | 2 | 4 | 6 if u || e == 1 || e == 2 || e == 0 && right < 8 => {
                self.mv(T, x);
                if op & 4 != 0 { self.mv(U, R(T)); self.shove(e, 6, U, w - right, W); self.shove(e, 2, U, w - 1, W); }
                self.shove(e, if u || e == 0 { 2 } else { 4 }, T, right, W);
                if e == 0 && !u { self.lit(W, 0x0101_0101_0101_0101 * (0x80 >> right)); self.s(0, &[0x57], T, R(W)); self.p(SUB[0], T, R(W)); }
                if op & 4 != 0 { self.p(ADD[e as usize], T, R(U)); }
                if op & 2 != 0 { let a = self.vrm(d); self.p(ADD[e as usize], T, a); }
            }
            10 if !u => { self.mv(T, x); self.shove(e, 6, T, left, W); }
            // `sli`, `sri`.
            8 | 10 if u => {
                let (k, by, back) = if op == 10 { (6, left, 2) } else { (2, right, 6) };
                self.mv(T, x);
                self.shove(e, k, T, by, W);
                if by == 0 { return self.end(q, d); }
                self.vcopy(U, d);
                self.shove(e, k, U, w - by, W);
                self.shove(e, back, U, w - by, W);
                if by == w { self.vcopy(T, d); } else { self.s(0, &[0x56], T, R(U)); }
            }
            _ => return false,
        }
        self.end(q, d)
    }
    /// xmm12 in vD.
    fn end(&mut self, q: u32, d: u32) -> bool { self.cut(q, T); self.vput(d, T); true }

    /// Due registri, pezzo per pezzo.
    pub fn pairs(&mut self, q: u32, u: bool, e: u32, op: u32, d: u32, n: u32, m: u32) -> bool {
        let (x, y) = (self.vrm(n), self.vrm(m));
        if e == 3 && q == 0 { return false; }
        match op {
            // `uabd`, `uaba`: il più grande meno il più piccolo.
            14 | 15 if e < 3 => {
                self.mv(T, x);
                self.mv(U, x);
                self.edge(true, u, e, T, y);
                self.edge(false, u, e, U, y);
                self.p(SUB[e as usize], T, R(U));
                if op == 15 { let a = self.vrm(d); self.p(ADD[e as usize], T, a); }
            }
            // `uhadd`, `urhadd`: la media senza traboccare, per difetto o per eccesso.
            0 | 2 if e < 3 && (u || e > 0) => {
                self.mv(T, x);
                self.mv(U, x);
                self.s(0, &[if op == 0 { 0x54 } else { 0x56 }], T, y);
                self.s(0, &[0x57], U, y);
                self.shove(e, if u { 2 } else { 4 }, U, 1, W);
                self.p(if op == 0 { ADD } else { SUB }[e as usize], T, R(U));
            }
            // `sqdmulh`, `sqrdmulh`: solo −1 × −1 non ci sta.
            22 if e == 1 => { self.mv(U, y); self.high(u, n); }
            // `sshl`, `srshl`: di quanto lo dice il secondo registro, quasi sempre lo stesso per tutti.
            8 | 10 if e > 0 && (u || e < 3) => {
                let w = 8 << e;
                self.mv(U, y);
                self.mv(W, y);
                self.fan(e, W, 0);
                if e == 3 { self.p38(0x29, W, R(U)); } else { self.p(0x74 + e as u8, W, R(U)); }
                self.p(0xD7, AX, R(W));
                if q == 0 { self.x.op(0, false, &[0x0F, 0xB6], AX, R(AX), 0); }
                self.x.alu(false, 7, R(AX), if q == 0 { 0xFF } else { 0xFFFF });
                let mut v = alloc::vec![self.x.jump_if(5)];
                self.p(0x7E, U, R(AX));
                self.x.op(0, false, &[0x0F, 0xBE], AX, R(AX), 0);
                self.mv(T, x);
                self.x.op(0, false, &[0x85], AX, R(AX), 0);
                let down = self.x.jump_if(8);
                self.p(0x6E, U, R(AX));
                self.p(0xF0 + e as u8, T, R(U));
                let done = self.x.jump();
                self.x.land(down);
                self.x.op(0, false, &[0xF7], 3, R(AX), 0);
                self.x.alu(false, 7, R(AX), w);
                v.push(self.x.jump_if(7));
                self.p(0x6E, U, R(AX));
                if op == 10 {
                    // Il bit che si perde per ultimo, da sommare.
                    self.x.op(0, false, &[0xF7], 3, R(AX), 0);
                    self.x.alu(false, 0, R(AX), w);
                    self.p(0x6E, 15, R(AX));
                    self.mv(W, R(T));
                    self.p(0xF0 + e as u8, W, R(15));
                    self.slide(e, 2, W, w as u8 - 1);
                }
                self.p(if u { 0xD0 } else { 0xE0 } + e as u8, T, R(U));
                if op == 10 { self.p(ADD[e as usize], T, R(W)); }
                self.x.land(done);
                self.end(q, d);
                self.hard(v);
                return true;
            }
            // `addp` su mezzo registro.
            23 if q == 0 && (e == 1 || e == 2) => { self.mv(T, x); self.p(0x6C, T, y); self.p38(e as u8, T, R(T)); }
            // `mul`, `mla`, `mls` di byte: i pari e i dispari.
            18 | 19 if e == 0 && (op == 18 || !u) => {
                self.mv(T, x);
                self.mv(U, x);
                self.mv(W, y);
                self.p(0xD5, T, R(W));
                self.slide(1, 2, U, 8);
                self.slide(1, 2, W, 8);
                self.p(0xD5, U, R(W));
                self.slide(1, 6, U, 8);
                let k = self.fixed(15);
                self.s(0, &[0x54], T, k);
                self.s(0, &[0x56], T, R(U));
                if op == 18 { let a = self.vrm(d); if u { self.mv(U, a); self.p(SUB[0], U, R(T)); self.mv(T, R(U)); } else { self.p(ADD[0], T, a); } }
            }
            _ => return false,
        }
        self.end(q, d)
    }
    /// xmm12: la metà alta del doppio di vN × xmm13, di mezze parole; `u` arrotondata.
    fn high(&mut self, u: bool, n: u32) {
        self.vcopy(T, n);
        if u { self.p38(0x0B, T, R(U)); } else {
            self.mv(W, R(T));
            self.p(0xE5, T, R(U));
            self.p(0xD5, W, R(U));
            self.slide(1, 6, T, 1);
            self.slide(1, 2, W, 15);
            self.s(0, &[0x56], T, R(W));
        }
        let k = self.fixed(18);
        self.mv(U, k);
        self.p(0x75, U, R(T));
        self.s(0, &[0x57], T, R(U));
    }

    /// Le forme lunghe che mancano a `longer`: differenze, e la metà alta di una somma.
    pub fn gaps(&mut self, q: u32, u: bool, e: u32, op: u32, d: u32, n: u32, m: u32) -> bool {
        let z = e as usize;
        match op {
            // `uabdl`, `uabal`.
            5 | 7 if e < 2 => {
                self.widen_half(q, u, e, n, T);
                self.widen_half(q, u, e, m, U);
                self.p(SUB[z + 1], T, R(U));
                self.p38(0x1D + e as u8, T, R(T));
                if op == 5 { let a = self.vrm(d); self.p(ADD[z + 1], T, a); }
                self.vput(d, T);
            }
            // `addhn`, `subhn`, e arrotondate.
            4 | 6 if e < 3 => {
                let y = self.vrm(m);
                self.vcopy(T, n);
                self.p(if op == 4 { ADD } else { SUB }[z + 1], T, y);
                if u { self.lit(U, [0x0080_0080_0080_0080, 0x8000_0000_8000, 0x8000_0000][z]); self.p(ADD[z + 1], T, R(U)); }
                self.slide(e + 1, 2, T, 8 << e);
                self.narrow(e, q, d);
            }
            _ => return false,
        }
        true
    }

    /// Un registro per un pezzo solo di un altro, con numeri interi.
    pub fn by_piece(&mut self, i: u32, q: u32, u: bool, size: u32, d: u32, n: u32) -> bool {
        let (op, h, l) = (bits(i, 12, 4), i >> 11 & 1, i >> 21 & 1);
        let (m, k) = match size { 1 => (bits(i, 16, 4), h << 2 | l << 1 | i >> 20 & 1), 2 => (bits(i, 16, 5), h << 1 | l), _ => return false };
        let z = size as usize;
        match (op, u) {
            // `mul`, `mla`, `mls`.
            (8, false) | (0 | 4, true) => {
                self.vcopy(T, m);
                self.fan(size, T, k as u8);
                let x = self.vrm(n);
                if size == 1 { self.p(0xD5, T, x); } else { self.p38(0x40, T, x); }
                let a = self.vrm(d);
                if op == 0 { self.p(ADD[z], T, a); }
                if op == 4 { self.mv(U, a); self.p(SUB[z], U, R(T)); self.mv(T, R(U)); }
            }
            // `smull`, `smlal`, `smlsl`.
            (2 | 6 | 10, _) => {
                self.vcopy(U, m);
                self.fan(size, U, k as u8);
                self.p38([0, 0x23, 0x25][z] + if u { 0x10 } else { 0 }, U, R(U));
                self.widen_half(q, u, size, n, T);
                if size == 1 { self.p38(0x40, T, R(U)); } else if u { self.p(0xF4, T, R(U)); } else { self.p38(0x28, T, R(U)); }
                let a = self.vrm(d);
                if op == 2 { self.p(ADD[z + 1], T, a); }
                if op == 6 { self.mv(U, a); self.p(SUB[z + 1], U, R(T)); self.mv(T, R(U)); }
                self.vput(d, T);
                return true;
            }
            (12 | 13, false) if size == 1 => { self.vcopy(U, m); self.fan(1, U, k as u8); self.high(op == 13, n); }
            _ => return false,
        }
        self.end(q, d)
    }

    /// `trn1`, `trn2`, e `uzp1`, `uzp2` su mezzo registro.
    pub fn braid(&mut self, q: u32, two: u32, trn: bool, e: u32, d: u32, n: u32, m: u32) -> bool {
        let y = self.vrm(m);
        self.vcopy(T, n);
        if trn {
            let k = self.fixed(15 + e as usize);
            if two == 0 { self.s(0, &[0x54], T, k); self.mv(U, y); self.slide(e + 1, 6, U, 8 << e); } else { self.slide(e + 1, 2, T, 8 << e); self.mv(U, k); self.s(0, &[0x55], U, y); }
            self.s(0, &[0x56], T, R(U));
        } else {
            self.p(if e == 2 { 0x62 } else { 0x6C }, T, y);
            if e == 2 { if two == 1 { self.si(0x66, false, &[0x73], 3, R(T), Some(8)); } } else {
                if two == 1 { self.slide(e + 1, 2, T, 8 << e); }
                let k = self.fixed(5 + e as usize);
                self.p38(0x00, T, k);
            }
        }
        self.end(q, d)
    }

    /// Un registro solo: stringere senza traboccare, sommare i vicini.
    pub fn lone(&mut self, q: u32, u: bool, e: u32, op: u32, d: u32, n: u32) -> bool {
        self.vcopy(T, n);
        match op {
            // `sqxtun`; `sqxtn`, `uqxtn`.
            18 | 20 if e < 2 && q < 2 && (u || op == 20) => { self.squeeze(e, !u || op == 18, !u); self.half(q, d); return true; }
            // `uaddlp`, `uadalp`.
            2 | 6 if e < 2 => {
                self.mv(U, R(T));
                let k = if u { 2 } else { 4 };
                self.slide(e + 1, 6, U, 8 << e);
                self.slide(e + 1, k, U, 8 << e);
                self.slide(e + 1, k, T, 8 << e);
                self.p(ADD[e as usize + 1], T, R(U));
                if op == 6 { let a = self.vrm(d); self.p(ADD[e as usize + 1], T, a); }
            }
            _ => return false,
        }
        self.end(q, d)
    }
}
