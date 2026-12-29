//! Le funzioni del BIOS (`SWI`), rifatte da noi dalla loro descrizione pubblica.
use super::Gba;
use a32::Bus;
use alloc::vec::Vec;

/// Scioglie quello che sta in `s` verso `d`, a byte (`largo` 1) o a mezze parole (la grafica).
fn scrivi<B: Bus>(m: &mut B, d: u32, out: &[u8], largo: usize) {
    for (i, c) in out.chunks(largo).enumerate() {
        let a = d.wrapping_add((i * largo) as u32);
        if largo == 1 { m.write8(a, c[0]) } else { m.write16(a, u16::from_le_bytes([c[0], *c.get(1).unwrap_or(&0)])) }
    }
}

fn arctan(tan: i32) -> i32 {
    let a = -(tan.wrapping_mul(tan) >> 14);
    let mut b = 0xa9;
    for k in [0x390, 0x91c, 0xfb6, 0x16aa, 0x2081, 0x3651, 0xa2f9] {
        b = (b * a >> 14) + k;
    }
    tan.wrapping_mul(b) >> 16
}

fn arctan2(x: i32, y: i32) -> i32 {
    if y == 0 { return if x >= 0 { 0 } else { 0x8000 }; }
    if x == 0 { return if y >= 0 { 0x4000 } else { 0xc000 }; }
    let dx = arctan((x << 14) / y);
    let dy = arctan((y << 14) / x);
    let r = if y >= 0 {
        if x >= 0 && x >= y { dy } else if x < 0 && -x >= y { dy + 0x8000 } else { 0x4000 - dx }
    } else if x <= 0 && -x > -y { dy + 0x8000 } else if x > 0 && x >= -y { dy + 0x1_0000 } else { 0xc000 - dx };
    r & 0xffff
}

/// Seno e coseno dell'angolo (i suoi 8 bit alti) a 14 bit di frazione.
fn seno(angolo: u32) -> (i32, i32) {
    let t = (angolo >> 8 & 255) as f32 * core::f32::consts::TAU / 256.0;
    ((libm::sinf(t) * 16384.0) as i32, (libm::cosf(t) * 16384.0) as i32)
}

impl Gba {
    fn div(&mut self, a: i32, b: i32) {
        let (q, r) = if b == 0 { (if a < 0 { -1 } else { 1 }, a) } else { (a.wrapping_div(b), a.wrapping_rem(b)) };
        self.cpu.r[0] = q as u32;
        self.cpu.r[1] = r as u32;
        self.cpu.r[3] = q.unsigned_abs();
    }

    fn matrice(sx: i16, sy: i16, angolo: u32) -> [i16; 4] {
        let (s, c) = seno(angolo);
        [(sx as i32 * c >> 14) as i16, (-(sx as i32 * s) >> 14) as i16, (sy as i32 * s >> 14) as i16, (sy as i32 * c >> 14) as i16]
    }

    pub(super) fn swi(&mut self, n: u32) {
        let [r0, r1, r2, r3] = [self.cpu.r[0], self.cpu.r[1], self.cpu.r[2], self.cpu.r[3]];
        self.mem.now += 40;
        match n {
            0x00 => { self.cpu.r[15] = 0x0800_0000; self.cpu.cpsr &= !a32::T; }
            0x01 => {
                let m = &mut self.mem;
                if r0 & 1 != 0 { m.ewram.fill(0); }
                if r0 & 2 != 0 { m.iwram[..0x7e00].fill(0); }
                if r0 & 4 != 0 { m.pal.fill(0); }
                if r0 & 8 != 0 { m.vram.fill(0); }
                if r0 & 16 != 0 { m.oam.fill(0); }
                m.io[0] = 0x80;
            }
            0x02 | 0x03 => self.mem.halted = true,
            // IntrWait e VBlankIntrWait: si ripete l'istruzione finché il gestore del gioco non segna il bit.
            0x04 | 0x05 => {
                let (scarta, mask) = if n == 5 { (1, 1) } else { (r0, r1 as u16) };
                let m = &mut self.mem;
                let flags = m.read16(0x0300_7ff8);
                if !self.waiting && scarta != 0 {
                    m.write16(0x0300_7ff8, flags & !mask);
                } else if flags & mask != 0 {
                    m.write16(0x0300_7ff8, flags & !mask);
                    self.waiting = false;
                    return;
                }
                self.waiting = true;
                m.io[super::IME / 2] = 1;
                m.halted = true;
                m.irq_check();
                self.cpu.r[15] = self.cpu.r[15].wrapping_sub(if self.cpu.thumb() { 2 } else { 4 });
            }
            0x06 => self.div(r0 as i32, r1 as i32),
            0x07 => self.div(r1 as i32, r0 as i32),
            0x08 => self.cpu.r[0] = r0.isqrt(),
            0x09 => self.cpu.r[0] = arctan(r0 as i32) as u32,
            0x0a => self.cpu.r[0] = arctan2(r0 as i16 as i32, r1 as i16 as i32) as u32,
            0x0b | 0x0c => {
                let m = &mut self.mem;
                let parole = n == 0x0c || r2 & 1 << 26 != 0;
                let fisso = r2 & 1 << 24 != 0;
                let mut conto = r2 & 0x1f_ffff;
                if n == 0x0c { conto = (conto + 7) & !7; }
                let size = if parole { 4 } else { 2 };
                for i in 0..conto {
                    let s = r0.wrapping_add(if fisso { 0 } else { i * size });
                    let d = r1.wrapping_add(i * size);
                    if parole { let v = m.read32(s & !3); m.write32(d & !3, v); } else { let v = m.read16(s & !1); m.write16(d & !1, v); }
                }
            }
            0x0d => self.cpu.r[0] = 0xbaae_187f,
            0x0e => {
                for i in 0..r2.min(256) {
                    let (s, d) = (r0 + i * 20, r1 + i * 16);
                    let m = &mut self.mem;
                    let (ox, oy) = (m.read32(s) as i32, m.read32(s + 4) as i32);
                    let (cx, cy) = (m.read16(s + 8) as i16 as i32, m.read16(s + 10) as i16 as i32);
                    let p = Self::matrice(m.read16(s + 12) as i16, m.read16(s + 14) as i16, m.read16(s + 16) as u32);
                    for (k, v) in p.iter().enumerate() { m.write16(d + 2 * k as u32, *v as u16); }
                    m.write32(d + 8, (ox - (p[0] as i32 * cx + p[1] as i32 * cy)) as u32);
                    m.write32(d + 12, (oy - (p[2] as i32 * cx + p[3] as i32 * cy)) as u32);
                }
            }
            0x0f => {
                for i in 0..r2.min(256) {
                    let (s, d) = (r0 + i * 8, r1 + i * r3 * 4);
                    let m = &mut self.mem;
                    let p = Self::matrice(m.read16(s) as i16, m.read16(s + 2) as i16, m.read16(s + 4) as u32);
                    for (k, v) in p.iter().enumerate() { m.write16(d + k as u32 * r3, *v as u16); }
                }
            }
            0x10 => self.unpack(r0, r1, r2),
            0x11..=0x18 => self.sciogli(n, r0, r1),
            0x1f => {
                let hz = self.mem.read32(r0.wrapping_add(4));
                let k = (180.0 - r1 as f32 - r2 as f32 / 256.0) / 12.0;
                self.cpu.r[0] = (hz as f32 / libm::powf(2.0, k)) as u32;
            }
            // Il resto riguarda il motore audio del BIOS, che i giochi portano da sé.
            _ => {}
        }
    }

    fn unpack(&mut self, mut s: u32, mut d: u32, info: u32) {
        let m = &mut self.mem;
        let len = m.read16(info);
        let (da, a) = (m.read8(info + 2) as u32, m.read8(info + 3) as u32);
        let base = m.read32(info + 4);
        if !matches!(da, 1 | 2 | 4 | 8) || !matches!(a, 1 | 2 | 4 | 8 | 16 | 32) { return; }
        let (mut out, mut n) = (0u32, 0);
        for _ in 0..len {
            let byte = m.read8(s) as u32;
            s += 1;
            for k in (0..8).step_by(da as usize) {
                let mut v = byte >> k & ((1 << da) - 1);
                if v != 0 || base & 1 << 31 != 0 { v = v.wrapping_add(base & 0x7fff_ffff); }
                out |= v << n;
                n += a;
                if n >= 32 { m.write32(d, out); d += 4; out = 0; n = 0; }
            }
        }
    }

    /// LZ77 (0x11 e 0x12), Huffman (0x13), ripetizioni (0x14, 0x15) e differenze (0x16..0x18).
    fn sciogli(&mut self, n: u32, s: u32, d: u32) {
        let m = &mut self.mem;
        let testa = m.read32(s);
        let size = (testa >> 8) as usize;
        if size > 0x4_0000 { return; }
        let mut at = s + 4;
        let mut out: Vec<u8> = Vec::with_capacity(size + 4);
        macro_rules! byte { () => {{ let v = m.read8(at); at += 1; v }} }
        match n {
            0x11 | 0x12 => while out.len() < size {
                let flags = byte!();
                for bit in 0..8 {
                    if out.len() >= size { break; }
                    if flags & 0x80 >> bit == 0 { out.push(byte!()); continue; }
                    let (a, b) = (byte!() as usize, byte!() as usize);
                    let indietro = ((a & 15) << 8 | b) + 1;
                    if indietro > out.len() { return; }
                    for _ in 0..(a >> 4) + 3 { out.push(out[out.len() - indietro]); }
                }
            },
            0x14 | 0x15 => while out.len() < size {
                let f = byte!();
                if f & 0x80 != 0 {
                    let v = byte!();
                    out.resize(out.len() + (f & 0x7f) as usize + 3, v);
                } else {
                    for _ in 0..=f { out.push(byte!()); }
                }
            },
            0x13 => {
                let bits = testa & 15;
                let albero = s + 5;
                let mut flusso = albero + (m.read8(s + 4) as u32 * 2 + 1);
                let (mut nodo, mut parola, mut piena) = (albero, 0u32, 0);
                while out.len() < size && bits != 0 {
                    let w = m.read32(flusso);
                    flusso += 4;
                    for k in (0..32).rev() {
                        let x = m.read8(nodo);
                        let dir = w >> k & 1;
                        let figlio = (nodo & !1) + (x as u32 & 63) * 2 + 2 + dir;
                        if x & 0x80 >> dir != 0 {
                            parola |= (m.read8(figlio) as u32) << piena;
                            piena += bits;
                            nodo = albero;
                            if piena >= 32 {
                                out.extend_from_slice(&parola.to_le_bytes());
                                parola = 0;
                                piena = 0;
                                if out.len() >= size { break; }
                            }
                        } else {
                            nodo = figlio;
                        }
                    }
                }
            }
            0x16 | 0x17 => {
                let mut x = 0u8;
                while out.len() < size { x = x.wrapping_add(byte!()); out.push(x); }
            }
            _ => {
                let mut x = 0u16;
                while out.len() < size {
                    let (a, b) = (byte!(), byte!());
                    x = x.wrapping_add(u16::from_le_bytes([a, b]));
                    out.extend_from_slice(&x.to_le_bytes());
                }
            }
        }
        // 0x12, 0x15 e 0x17 scrivono nella grafica, a mezze parole; Huffman a parole.
        scrivi(m, d, &out, if matches!(n, 0x12 | 0x13 | 0x15 | 0x17 | 0x18) { 2 } else { 1 });
    }
}
