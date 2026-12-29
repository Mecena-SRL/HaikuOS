//! ARM7TDMI (ARMv4T), ARM e Thumb. Solo il processore: la memoria la dà `Bus`, il resto (BIOS, schede) sta fuori.
//! `step` esegue un'istruzione e torna il numero di un `SWI`, che risolve chi ospita.
#![no_std]

/// La memoria della macchina. In lettura gli indirizzi arrivano allineati; in scrittura come sono (allinea chi
/// ospita: certe memorie a 8 bit guardano i bit bassi).
pub trait Bus {
    fn read8(&mut self, a: u32) -> u8;
    fn read16(&mut self, a: u32) -> u16;
    fn read32(&mut self, a: u32) -> u32;
    fn write8(&mut self, a: u32, v: u8);
    fn write16(&mut self, a: u32, v: u16);
    fn write32(&mut self, a: u32, v: u32);
    fn fetch16(&mut self, a: u32) -> u16 { self.read16(a) }
    fn fetch32(&mut self, a: u32) -> u32 { self.read32(a) }
}

pub const N: u32 = 1 << 31;
pub const Z: u32 = 1 << 30;
pub const C: u32 = 1 << 29;
pub const V: u32 = 1 << 28;
pub const I: u32 = 1 << 7;
pub const T: u32 = 1 << 5;
pub const USR: u32 = 0x10;
pub const IRQ: u32 = 0x12;
pub const SVC: u32 = 0x13;
pub const SYS: u32 = 0x1f;

#[derive(Clone)]
pub struct Cpu {
    /// Fra un'istruzione e l'altra `r[15]` è l'indirizzo della prossima.
    pub r: [u32; 16],
    pub cpsr: u32,
    /// Per banco (usr, fiq, irq, svc, abt, und): r13, r14, spsr.
    bank: [[u32; 3]; 6],
    /// r8..r12 che non sono in uso: quelli di FIQ, o gli altri mentre si è in FIQ.
    altri: [u32; 5],
    salto: bool,
}

fn banco(m: u32) -> usize {
    match m & 0x1f { 0x11 => 1, 0x12 => 2, 0x13 => 3, 0x17 => 4, 0x1b => 5, _ => 0 }
}

impl Default for Cpu {
    fn default() -> Self { Cpu { r: [0; 16], cpsr: SYS, bank: [[0; 3]; 6], altri: [0; 5], salto: false } }
}

impl Cpu {
    pub fn thumb(&self) -> bool { self.cpsr & T != 0 }
    /// Lo stack (r13) di un modo, per chi fa da BIOS all'avvio.
    pub fn set_sp(&mut self, modo: u32, sp: u32) {
        if banco(modo) == banco(self.cpsr) { self.r[13] = sp } else { self.bank[banco(modo)][0] = sp }
    }

    pub fn set_cpsr(&mut self, v: u32) {
        let (da, a) = (banco(self.cpsr), banco(v));
        if da != a {
            self.bank[da][0] = self.r[13];
            self.bank[da][1] = self.r[14];
            self.r[13] = self.bank[a][0];
            self.r[14] = self.bank[a][1];
            if (da == 1) != (a == 1) {
                for i in 0..5 { core::mem::swap(&mut self.r[8 + i], &mut self.altri[i]); }
            }
        }
        self.cpsr = v | 0x10;
    }

    fn spsr(&self) -> u32 {
        let b = banco(self.cpsr);
        if b == 0 { self.cpsr } else { self.bank[b][2] }
    }

    fn eccezione(&mut self, modo: u32, lr: u32, vettore: u32) {
        let prima = self.cpsr;
        self.set_cpsr((prima & !(0x1f | T)) | modo | I);
        self.bank[banco(modo)][2] = prima;
        self.r[14] = lr;
        self.r[15] = vettore;
    }

    /// Interruzione hardware, se il processore le accetta.
    pub fn irq(&mut self) -> bool {
        if self.cpsr & I != 0 { return false; }
        self.eccezione(IRQ, self.r[15].wrapping_add(4), 0x18);
        true
    }

    pub fn step<B: Bus>(&mut self, bus: &mut B) -> Option<u32> {
        self.salto = false;
        if self.thumb() {
            let at = self.r[15] & !1;
            let op = bus.fetch16(at) as u32;
            self.r[15] = at.wrapping_add(4);
            let swi = self.esegui_thumb(bus, op);
            if !self.salto { self.r[15] = at.wrapping_add(2); }
            swi
        } else {
            let at = self.r[15] & !3;
            let op = bus.fetch32(at);
            self.r[15] = at.wrapping_add(8);
            let swi = if self.cond(op >> 28) { self.esegui_arm(bus, op) } else { None };
            if !self.salto { self.r[15] = at.wrapping_add(4); }
            swi
        }
    }

    fn cond(&self, c: u32) -> bool {
        let f = self.cpsr;
        let (n, z, cf, v) = (f & N != 0, f & Z != 0, f & C != 0, f & V != 0);
        match c {
            0 => z, 1 => !z, 2 => cf, 3 => !cf, 4 => n, 5 => !n, 6 => v, 7 => !v,
            8 => cf && !z, 9 => !cf || z, 10 => n == v, 11 => n != v, 12 => !z && n == v, 13 => z || n != v,
            14 => true, _ => false,
        }
    }

    fn set(&mut self, rd: usize, v: u32) {
        self.r[rd] = v;
        if rd == 15 {
            self.r[15] &= if self.thumb() { !1 } else { !3 };
            self.salto = true;
        }
    }
    /// Salto che può cambiare fra ARM e Thumb.
    fn bx(&mut self, v: u32) {
        self.cpsr = if v & 1 != 0 { self.cpsr | T } else { self.cpsr & !T };
        self.set(15, v);
    }

    fn nz(&mut self, v: u32) {
        self.cpsr = self.cpsr & !(N | Z) | v & N | if v == 0 { Z } else { 0 };
    }
    fn carry(&mut self, c: bool) {
        self.cpsr = self.cpsr & !C | if c { C } else { 0 };
    }
    fn c(&self) -> u32 { self.cpsr >> 29 & 1 }

    /// Somma con riporto; la sottrazione è `add(a, !b, 1)`.
    fn add(&mut self, a: u32, b: u32, c: u32, flags: bool) -> u32 {
        let s = a as u64 + b as u64 + c as u64;
        let r = s as u32;
        if flags {
            self.nz(r);
            self.carry(s >> 32 != 0);
            self.cpsr = self.cpsr & !V | if !(a ^ b) & (a ^ r) & N != 0 { V } else { 0 };
        }
        r
    }

    /// Spostamento di `v` di `n` (0..=255): risultato e riporto. `imm`: la quantità è nell'istruzione.
    fn shift(&self, tipo: u32, v: u32, n: u32, imm: bool) -> (u32, bool) {
        let c = self.c() != 0;
        let n = if imm && n == 0 && (tipo == 1 || tipo == 2) { 32 } else { n };
        if imm && n == 0 && tipo == 3 {
            return ((v >> 1) | (self.c() << 31), v & 1 != 0); // RRX
        }
        if n == 0 { return (v, c); }
        match tipo {
            0 => if n < 32 { (v << n, v >> (32 - n) & 1 != 0) } else { (0, n == 32 && v & 1 != 0) },
            1 => if n < 32 { (v >> n, v >> (n - 1) & 1 != 0) } else { (0, n == 32 && v & N != 0) },
            2 => if n < 32 { ((v as i32 >> n) as u32, v >> (n - 1) & 1 != 0) } else { ((v as i32 >> 31) as u32, v & N != 0) },
            _ => { let r = v.rotate_right(n & 31); (r, r & N != 0) }
        }
    }

    // Letture non allineate come le fa l'ARM7.
    fn ldr<B: Bus>(b: &mut B, a: u32) -> u32 { b.read32(a & !3).rotate_right((a & 3) * 8) }
    fn ldrh<B: Bus>(b: &mut B, a: u32) -> u32 { (b.read16(a & !1) as u32).rotate_right((a & 1) * 8) }
    fn ldrsh<B: Bus>(b: &mut B, a: u32) -> u32 {
        if a & 1 != 0 { b.read8(a) as i8 as u32 } else { b.read16(a) as i16 as u32 }
    }

    /// Più registri insieme. `pre` e `su` come nei bit P e U.
    #[allow(clippy::too_many_arguments)]
    fn blocco<B: Bus>(&mut self, bus: &mut B, rn: usize, mut lista: u32, carica: bool, pre: bool, su: bool, wb: bool, s: bool) {
        let base = self.r[rn];
        let mut n = lista.count_ones();
        // Lista vuota: si muove r15 e la base va avanti di 16 parole.
        if lista == 0 { lista = 1 << 15; n = 16; }
        let dopo = if su { base.wrapping_add(4 * n) } else { base.wrapping_sub(4 * n) };
        let mut a = match (su, pre) {
            (true, false) => base,
            (true, true) => base.wrapping_add(4),
            (false, true) => dopo,
            (false, false) => dopo.wrapping_add(4),
        };
        // `^` senza r15 in lettura: i registri sono quelli dell'utente.
        let utente = s && !(carica && lista & 0x8000 != 0);
        let modo = self.cpsr;
        if utente { self.set_cpsr(modo & !0x1f | SYS); }
        let primo = lista.trailing_zeros() as usize;
        for i in 0..16 {
            if lista & 1 << i == 0 { continue; }
            if carica {
                let v = bus.read32(a & !3);
                if i == 15 && s { let p = self.spsr(); self.set_cpsr(p); }
                self.set(i, v);
            } else {
                let v = if i == 15 { self.r[15].wrapping_add(if self.thumb() { 2 } else { 4 }) }
                    else if i == rn && wb && i != primo { dopo } else { self.r[i] };
                bus.write32(a, v);
            }
            a = a.wrapping_add(4);
        }
        if utente { self.set_cpsr(modo); }
        if wb && !(carica && lista & 1 << rn != 0) { self.r[rn] = dopo; }
    }

    fn esegui_arm<B: Bus>(&mut self, bus: &mut B, op: u32) -> Option<u32> {
        let rn = (op >> 16 & 15) as usize;
        let rd = (op >> 12 & 15) as usize;
        let rm = (op & 15) as usize;
        let bit = |n: u32| op & 1 << n != 0;
        if op & 0x0fff_fff0 == 0x012f_ff10 {
            self.bx(self.r[rm]);
            return None;
        }
        match op >> 25 & 7 {
            5 => {
                if bit(24) { self.r[14] = self.r[15].wrapping_sub(4); }
                let d = ((op << 8) as i32 >> 6) as u32;
                self.set(15, self.r[15].wrapping_add(d));
            }
            4 => self.blocco(bus, rn, op & 0xffff, bit(20), bit(24), bit(23), bit(21), bit(22)),
            7 if bit(24) => return Some(op >> 16 & 0xff),
            2 | 3 => {
                if bit(25) && bit(4) { return None; }
                let off = if bit(25) { self.shift(op >> 5 & 3, self.r[rm], op >> 7 & 31, true).0 } else { op & 0xfff };
                let base = self.r[rn];
                let mosso = if bit(23) { base.wrapping_add(off) } else { base.wrapping_sub(off) };
                let a = if bit(24) { mosso } else { base };
                let wb = !bit(24) || bit(21);
                if bit(20) {
                    let v = if bit(22) { bus.read8(a) as u32 } else { Self::ldr(bus, a) };
                    if wb { self.r[rn] = mosso; }
                    self.set(rd, v);
                } else {
                    let v = if rd == 15 { self.r[15].wrapping_add(4) } else { self.r[rd] };
                    if bit(22) { bus.write8(a, v as u8) } else { bus.write32(a, v) }
                    if wb { self.r[rn] = mosso; }
                }
            }
            0 if op & 0x90 == 0x90 => {
                let rs = (op >> 8 & 15) as usize;
                if op & 0x60 == 0 {
                    if bit(24) {
                        // SWP
                        let a = self.r[rn];
                        let v = self.r[rm];
                        let old = if bit(22) { let o = bus.read8(a) as u32; bus.write8(a, v as u8); o }
                            else { let o = Self::ldr(bus, a); bus.write32(a, v); o };
                        self.set(rd, old);
                    } else if bit(23) {
                        // Prodotto a 64 bit: rn è la parte alta, rd la bassa.
                        let mut p = if bit(22) { (self.r[rm] as i32 as i64 * self.r[rs] as i32 as i64) as u64 }
                            else { self.r[rm] as u64 * self.r[rs] as u64 };
                        if bit(21) { p = p.wrapping_add((self.r[rn] as u64) << 32 | self.r[rd] as u64); }
                        self.r[rd] = p as u32;
                        self.r[rn] = (p >> 32) as u32;
                        if bit(20) { self.nz((p >> 32) as u32 | (p as u32 != 0) as u32); }
                    } else {
                        let mut v = self.r[rm].wrapping_mul(self.r[rs]);
                        if bit(21) { v = v.wrapping_add(self.r[rd]); }
                        self.r[rn] = v;
                        if bit(20) { self.nz(v); }
                    }
                } else {
                    // Mezze parole e byte col segno.
                    let off = if bit(22) { op >> 4 & 0xf0 | op & 15 } else { self.r[rm] };
                    let base = self.r[rn];
                    let mosso = if bit(23) { base.wrapping_add(off) } else { base.wrapping_sub(off) };
                    let a = if bit(24) { mosso } else { base };
                    let wb = !bit(24) || bit(21);
                    if bit(20) {
                        let v = match op >> 5 & 3 {
                            1 => Self::ldrh(bus, a),
                            2 => bus.read8(a) as i8 as u32,
                            _ => Self::ldrsh(bus, a),
                        };
                        if wb { self.r[rn] = mosso; }
                        self.set(rd, v);
                    } else {
                        let v = if rd == 15 { self.r[15].wrapping_add(4) } else { self.r[rd] };
                        if op >> 5 & 3 == 1 { bus.write16(a, v as u16); }
                        if wb { self.r[rn] = mosso; }
                    }
                }
            }
            0 | 1 => self.dati(op, rn, rd, rm),
            _ => {}
        }
        None
    }

    /// Operazioni sui registri, e lettura e scrittura di CPSR/SPSR.
    fn dati(&mut self, op: u32, rn: usize, rd: usize, rm: usize) {
        let bit = |n: u32| op & 1 << n != 0;
        let cod = op >> 21 & 15;
        let s = bit(20);
        let imm = (op & 0xff).rotate_right(op >> 7 & 30);
        if !s && (8..12).contains(&cod) {
            let spsr = bit(22);
            if !bit(21) {
                self.r[rd] = if spsr { self.spsr() } else { self.cpsr };
                return;
            }
            let v = if bit(25) { imm } else { self.r[rm] };
            let mut m = 0;
            for (b, x) in [(16, 0xff), (17, 0xff00), (18, 0x00ff_0000), (19, 0xff00_0000u32)] {
                if bit(b) { m |= x; }
            }
            if spsr {
                let b = banco(self.cpsr);
                if b != 0 { self.bank[b][2] = self.bank[b][2] & !m | v & m; }
            } else {
                if self.cpsr & 0x1f == USR { m &= 0xff00_0000; }
                self.set_cpsr(self.cpsr & !(m & !T) | v & m & !T);
            }
            return;
        }
        let mut a = self.r[rn];
        let (b, sc) = if bit(25) {
            (imm, if op & 0xf00 == 0 { self.c() != 0 } else { imm & N != 0 })
        } else if bit(4) {
            // Quantità in un registro: r15 si legge un passo più avanti.
            let mut v = self.r[rm];
            if rm == 15 { v = v.wrapping_add(4); }
            if rn == 15 { a = a.wrapping_add(4); }
            self.shift(op >> 5 & 3, v, self.r[(op >> 8 & 15) as usize] & 0xff, false)
        } else {
            self.shift(op >> 5 & 3, self.r[rm], op >> 7 & 31, true)
        };
        let f = s && rd != 15;
        let c = self.c();
        let v = match cod {
            0 | 8 => a & b,
            1 | 9 => a ^ b,
            2 | 10 => self.add(a, !b, 1, f),
            3 => self.add(b, !a, 1, f),
            4 | 11 => self.add(a, b, 0, f),
            5 => self.add(a, b, c, f),
            6 => self.add(a, !b, c, f),
            7 => self.add(b, !a, c, f),
            12 => a | b,
            13 => b,
            14 => a & !b,
            _ => !b,
        };
        if f && matches!(cod, 0 | 1 | 8 | 9 | 12..=15) {
            self.nz(v);
            self.carry(sc);
        }
        // `S` con r15: si torna dall'eccezione.
        if s && rd == 15 { let p = self.spsr(); self.set_cpsr(p); }
        if !(8..12).contains(&cod) { self.set(rd, v); }
    }

    fn esegui_thumb<B: Bus>(&mut self, bus: &mut B, op: u32) -> Option<u32> {
        let d = (op & 7) as usize;
        let s = (op >> 3 & 7) as usize;
        let n = (op >> 6 & 7) as usize;
        let h = (op >> 8 & 7) as usize;
        let imm8 = op & 0xff;
        let imm5 = op >> 6 & 31;
        match op >> 11 {
            0..=2 => {
                let (v, c) = self.shift(op >> 11, self.r[s], imm5, true);
                self.r[d] = v;
                self.nz(v);
                self.carry(c);
            }
            3 => {
                let b = if op & 0x400 != 0 { n as u32 } else { self.r[n] };
                self.r[d] = if op & 0x200 != 0 { self.add(self.r[s], !b, 1, true) } else { self.add(self.r[s], b, 0, true) };
            }
            4 => { self.r[h] = imm8; self.nz(imm8); }
            5 => { self.add(self.r[h], !imm8, 1, true); }
            6 => self.r[h] = self.add(self.r[h], imm8, 0, true),
            7 => self.r[h] = self.add(self.r[h], !imm8, 1, true),
            8 if op & 0x400 == 0 => {
                let (a, b, c) = (self.r[d], self.r[s], self.c());
                let cod = op >> 6 & 15;
                let v = match cod {
                    0 | 8 => a & b,
                    1 => a ^ b,
                    2 | 3 | 4 | 7 => {
                        let tipo = match cod { 2 => 0, 3 => 1, 4 => 2, _ => 3 };
                        let (v, c) = self.shift(tipo, a, b & 0xff, false);
                        self.carry(c);
                        v
                    }
                    5 => self.add(a, b, c, true),
                    6 => self.add(a, !b, c, true),
                    9 => self.add(0, !b, 1, true),
                    10 => self.add(a, !b, 1, true),
                    11 => self.add(a, b, 0, true),
                    12 => a | b,
                    13 => a.wrapping_mul(b),
                    14 => a & !b,
                    _ => !b,
                };
                if !matches!(cod, 5 | 6 | 9..=11) { self.nz(v); }
                if !matches!(cod, 8 | 10 | 11) { self.r[d] = v; }
            }
            8 => {
                // Registri alti e BX.
                let d = d | (op >> 4 & 8) as usize;
                let v = self.r[(op >> 3 & 15) as usize];
                match op >> 8 & 3 {
                    0 => self.set(d, self.r[d].wrapping_add(v)),
                    1 => { self.add(self.r[d], !v, 1, true); }
                    2 => self.set(d, v),
                    _ => self.bx(v),
                }
            }
            9 => self.r[h] = bus.read32((self.r[15] & !2).wrapping_add(imm8 * 4)),
            10 | 11 => {
                let a = self.r[s].wrapping_add(self.r[n]);
                match op >> 9 & 7 {
                    0 => bus.write32(a, self.r[d]),
                    1 => bus.write16(a, self.r[d] as u16),
                    2 => bus.write8(a, self.r[d] as u8),
                    3 => self.r[d] = bus.read8(a) as i8 as u32,
                    4 => self.r[d] = Self::ldr(bus, a),
                    5 => self.r[d] = Self::ldrh(bus, a),
                    6 => self.r[d] = bus.read8(a) as u32,
                    _ => self.r[d] = Self::ldrsh(bus, a),
                }
            }
            12 => bus.write32(self.r[s].wrapping_add(imm5 * 4), self.r[d]),
            13 => self.r[d] = Self::ldr(bus, self.r[s].wrapping_add(imm5 * 4)),
            14 => bus.write8(self.r[s].wrapping_add(imm5), self.r[d] as u8),
            15 => self.r[d] = bus.read8(self.r[s].wrapping_add(imm5)) as u32,
            16 => bus.write16(self.r[s].wrapping_add(imm5 * 2), self.r[d] as u16),
            17 => self.r[d] = Self::ldrh(bus, self.r[s].wrapping_add(imm5 * 2)),
            18 => bus.write32(self.r[13].wrapping_add(imm8 * 4), self.r[h]),
            19 => self.r[h] = Self::ldr(bus, self.r[13].wrapping_add(imm8 * 4)),
            20 => self.r[h] = (self.r[15] & !2).wrapping_add(imm8 * 4),
            21 => self.r[h] = self.r[13].wrapping_add(imm8 * 4),
            22 | 23 => match op >> 8 & 15 {
                0 => {
                    let v = (op & 0x7f) * 4;
                    self.r[13] = if op & 0x80 != 0 { self.r[13].wrapping_sub(v) } else { self.r[13].wrapping_add(v) };
                }
                4 | 5 => self.blocco(bus, 13, imm8 | (op & 0x100) << 6, false, true, false, true, false),
                12 | 13 => self.blocco(bus, 13, imm8 | (op & 0x100) << 7, true, false, true, true, false),
                _ => {}
            },
            24 | 25 => self.blocco(bus, h, imm8, op & 0x800 != 0, false, true, true, false),
            26 | 27 => {
                let c = op >> 8 & 15;
                if c == 15 { return Some(imm8); }
                if self.cond(c) {
                    self.set(15, self.r[15].wrapping_add((imm8 as i8 as i32 * 2) as u32));
                }
            }
            28 => self.set(15, self.r[15].wrapping_add(((op << 21) as i32 >> 20) as u32)),
            30 => self.r[14] = self.r[15].wrapping_add(((op << 21) as i32 >> 9) as u32),
            31 => {
                let a = self.r[14].wrapping_add((op & 0x7ff) * 2);
                self.r[14] = self.r[15].wrapping_sub(2) | 1;
                self.set(15, a);
            }
            _ => {}
        }
        None
    }
}
