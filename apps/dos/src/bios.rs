//! Le funzioni del BIOS (e del mouse) che i programmi chiamano.
use crate::*;

/// Il mouse come lo racconta il driver `INT 33h`.
pub(crate) struct Mouse { x: i32, y: i32, max: (i32, i32), moved: (i32, i32), buttons: u8, pressed: [u16; 2],
    /// La funzione del programma (maschera, segmento, offset), gli eventi da dirle e lo stato di chi si è interrotto.
    handler: (u16, u16, u16), events: u16, saved: Option<([Seg; 6], u32, [u32; 8], u32)> }
impl Default for Mouse {
    fn default() -> Self { Mouse { x: 320, y: 100, max: (639, 199), moved: (0, 0), buttons: 0, pressed: [0; 2], handler: (0, 0, 0), events: 0, saved: None } }
}
impl Mouse {
    pub(crate) fn moved(&mut self, dx: i32, dy: i32, buttons: u8) {
        self.x = (self.x + dx).clamp(0, self.max.0);
        self.y = (self.y + dy).clamp(0, self.max.1);
        self.moved = (self.moved.0 + dx, self.moved.1 + dy);
        // Eventi: 1 mosso, poi premuto e lasciato per il sinistro (2, 4) e il destro (8, 16).
        if (dx, dy) != (0, 0) { self.events |= 1; }
        for b in 0..2 {
            let (now, was) = (buttons >> b & 1, self.buttons >> b & 1);
            if now != was { self.events |= (if now != 0 { 2 } else { 4 }) << (2 * b); }
        }
        for b in 0..2 {
            if buttons & !self.buttons & 1 << b != 0 { self.pressed[b] += 1; }
        }
        self.buttons = buttons;
    }
}

impl Pc {
    /// Il puntatore dell'app su uno schermo di 640×480: lo si riporta nel campo che il programma ha chiesto.
    pub(crate) fn dos_pointer(&mut self, x: i32, y: i32, down: bool) {
        let (mx, my) = self.mouse.max;
        let (x, y) = (x.clamp(0, 639) * (mx + 1) / 640, y.clamp(0, 479) * (my + 1) / 480);
        self.mouse.moved(x - self.mouse.x, y - self.mouse.y, down as u8);
    }

    /// Chiama la funzione del mouse del programma, se ne ha una che aspetta questi eventi.
    pub(crate) fn mouse_call(&mut self) {
        let (mask, seg, off) = self.mouse.handler;
        if self.mouse.events & mask == 0 || self.mouse.saved.is_some() || self.cpu.flags & IF == 0 || self.hw.isr != 0 { return; }
        let callback = seg == ROM && off == dpmi::CALLBACK;
        // Una funzione in modo protetto aspetta che il programma ci torni, e viceversa.
        if callback != self.cpu.protected { return; }
        let ev = core::mem::take(&mut self.mouse.events) & mask;
        let (mx, my) = core::mem::take(&mut self.mouse.moved);
        let m = &self.mouse;
        let regs = [my as u16 as u32, mx as u16 as u32, 0, 0, m.buttons as u32, m.y as u32, m.x as u32, ev as u32];
        self.mouse.saved = Some((self.cpu.seg, self.cpu.ip, self.cpu.r, self.cpu.flags));
        if callback {
            self.callback(regs);
        } else {
            for (r, v) in [DI, SI, BP, SP, BX, DX, CX, AX].into_iter().zip(regs) {
                if r != SP && r != BP { self.set(r, v as u16); }
            }
            for v in [ROM, dpmi::CALLED] { self.cpu.push(&mut self.hw, 2, v as u32); }
            self.cpu.load(&mut self.hw, CS, seg).ok();
            self.cpu.ip = off as u32;
        }
    }

    /// La funzione del mouse è tornata: tutto come prima.
    pub(crate) fn mouse_return(&mut self) {
        let Some((seg, ip, r, flags)) = self.mouse.saved.take() else { return };
        (self.cpu.seg, self.cpu.ip, self.cpu.r, self.cpu.flags) = (seg, ip, r, flags);
        if self.cpu.protected { self.reload(); }
    }

    pub(crate) fn al(&self) -> u8 { self.cpu.r[AX] as u8 }
    pub(crate) fn ah(&self) -> u8 { (self.cpu.r[AX] >> 8) as u8 }
    pub(crate) fn lo(&self, r: usize) -> u16 { self.cpu.r[r] as u16 }
    pub(crate) fn set(&mut self, r: usize, v: u16) { self.cpu.r[r] = self.cpu.r[r] & !0xffff | v as u32; }
    pub(crate) fn set_al(&mut self, v: u8) { self.cpu.r[AX] = self.cpu.r[AX] & !0xff | v as u32; }
    /// Cambia un indicatore che `IRET` restituirà al chiamante (sta in pila, dopo IP e CS).
    pub(crate) fn answer(&mut self, f: u32, on: bool) {
        let at = self.cpu.seg[SS].base + (self.lo(SP).wrapping_add(4)) as u32;
        let mut v = self.cpu.read(&mut self.hw, at, 2);
        if on { v |= f } else { v &= !f }
        self.cpu.write(&mut self.hw, at, 2, v);
    }
    /// L'indirizzo `segmento:posizione`.
    pub(crate) fn at(&self, seg: usize, off: u16) -> u32 { self.cpu.seg[seg].base + off as u32 }
    pub(crate) fn peek(&mut self, a: u32, size: u32) -> u32 { self.cpu.read(&mut self.hw, a, size) }
    pub(crate) fn poke(&mut self, a: u32, size: u32, v: u32) { self.cpu.write(&mut self.hw, a, size, v) }

    pub(crate) fn set_mode(&mut self, al: u8) {
        let mode = al & 0x7f;
        let clear = al & 0x80 == 0;
        self.hw.vga.set_mode(mode, clear);
        if clear {
            let blank: [u8; 2] = if mode <= 3 || mode == 7 { [b' ', 7] } else { [0, 0] };
            for c in self.hw.ram[0xb8000..0xc0000].chunks_mut(2) { c.copy_from_slice(&blank); }
        }
        self.hw.ram[0x449] = mode;
        self.cursor(0, 0);
    }
    pub(crate) fn cursor(&mut self, col: u8, row: u8) {
        (self.hw.ram[0x450], self.hw.ram[0x451]) = (col, row);
        let at = row as usize * 80 + col as usize;
        (self.hw.vga.crtc[0x0e], self.hw.vga.crtc[0x0f]) = ((at >> 8) as u8, at as u8);
    }
    fn graphic(&self) -> bool { !matches!(self.hw.vga.mode, 0..=3 | 7) }
    fn put(&mut self, ch: u8, color: Option<u8>, col: u8, row: u8) {
        if col >= 80 || row >= 60 { return; }
        if self.graphic() {
            let vga = &mut self.hw.vga;
            vga.glyph(&mut self.hw.ram, ch, col as usize, row as usize, color.unwrap_or(15));
        } else if row < 25 {
            let at = 0xb8000 + (row as usize * 80 + col as usize) * 2;
            self.hw.ram[at] = ch;
            if let Some(c) = color { self.hw.ram[at + 1] = c; }
        }
    }
    /// La console del DOS, con le sequenze `ESC [ … ` di ANSI.SYS: posizione, cancellazione, colori.
    pub(crate) fn console(&mut self, ch: u8) {
        if self.esc.is_empty() {
            return if ch == 27 && !self.graphic() { self.esc.push(ch) } else { self.teletype(ch) };
        }
        if self.esc.len() == 1 && ch != b'[' {
            self.esc.clear();
            return self.teletype(ch);
        }
        if !ch.is_ascii_alphabetic() || self.esc.len() == 1 {
            if self.esc.len() < 32 { self.esc.push(ch); } else { self.esc.clear(); }
            return;
        }
        let seq = core::mem::take(&mut self.esc);
        let mut n = [0u8; 8];
        let mut count = 1;
        for &c in &seq[2..] {
            match c {
                b'0'..=b'9' => n[count - 1] = n[count - 1].saturating_mul(10).saturating_add(c - b'0'),
                b';' if count < 8 => count += 1,
                _ => {}
            }
        }
        let (col, row) = (self.hw.ram[0x450], self.hw.ram[0x451]);
        let step = n[0].max(1);
        match ch {
            b'H' | b'f' => self.cursor(n[1].max(1).min(80) - 1, step.min(25) - 1),
            b'A' => self.cursor(col, row.saturating_sub(step)),
            b'B' => self.cursor(col, row.saturating_add(step).min(24)),
            b'C' => self.cursor(col.saturating_add(step).min(79), row),
            b'D' => self.cursor(col.saturating_sub(step), row),
            b'J' => { self.scroll(0, self.pen, (0, 0), (79, 24), true); self.cursor(0, 0); }
            b'K' => for x in col..80 { self.put(b' ', Some(self.pen), x, row) },
            b'm' => for &v in &n[..count] {
                // I colori ANSI hanno rosso e blu al contrario di quelli della VGA.
                let swap = |c: u8| (c & 2) | (c & 1) << 2 | c >> 2;
                self.pen = match v {
                    0 => 7,
                    1 => self.pen | 8,
                    5 => self.pen | 0x80,
                    7 => self.pen >> 4 & 7 | self.pen << 4 & 0x70,
                    30..=37 => self.pen & 0xf8 | swap(v - 30),
                    40..=47 => self.pen & 0x8f | swap(v - 40) << 4,
                    _ => self.pen,
                };
            },
            _ => {}
        }
    }
    /// Scrive un carattere come un telescrivente: va a capo e scorre.
    pub(crate) fn teletype(&mut self, ch: u8) {
        let (mut col, mut row) = (self.hw.ram[0x450], self.hw.ram[0x451]);
        match ch {
            7 => {}
            8 => col = col.saturating_sub(1),
            9 => col = (col | 7) + 1,
            10 => row += 1,
            13 => col = 0,
            _ => {
                self.put(ch, Some(self.pen), col, row);
                col += 1;
            }
        }
        if col >= 80 { (col, row) = (0, row + 1); }
        if row >= 25 {
            row = 24;
            if !self.graphic() { self.scroll(1, 7, (0, 0), (79, 24), true); }
        }
        self.cursor(col, row);
    }
    fn scroll(&mut self, lines: u8, attr: u8, from: (u8, u8), to: (u8, u8), up: bool) {
        if self.graphic() { return; }
        let (l, t, r, b) = (from.0.min(79) as usize, from.1.min(24) as usize, to.0.min(79) as usize, to.1.min(24) as usize);
        if r < l || b < t { return; }
        let h = b - t + 1;
        let n = if lines == 0 || lines as usize >= h { h } else { lines as usize };
        for k in 0..h {
            let y = if up { t + k } else { b - k };
            for x in l..=r {
                let dst = 0xb8000 + (y * 80 + x) * 2;
                if k + n < h {
                    let src = 0xb8000 + ((if up { y + n } else { y - n }) * 80 + x) * 2;
                    self.hw.ram.copy_within(src..src + 2, dst);
                } else {
                    self.hw.ram[dst..dst + 2].copy_from_slice(&[b' ', attr]);
                }
            }
        }
    }

    /// Risponde al tappo `n`. Falso: non ancora, il programma aspetta.
    pub(crate) fn service(&mut self, n: u8) -> bool {
        match n {
            0 => self.quit(255),
            8 => {
                let t = self.peek(0x46c, 4) + 1;
                self.poke(0x46c, 4, t);
                self.hw.isr &= !1;
            }
            // La tastiera: il tasto premuto va nel buffer del BIOS, quello che i programmi leggono.
            9 => self.pressed(),
            0x0a..=0x0f => self.hw.isr &= !(1 << (n - 8)),
            0x10 => self.video(),
            0x11 => self.set(AX, 0x23),
            0x12 => self.set(AX, 640),
            // L'offerta del tasto: si lascia tutto com'è.
            0x15 if self.ah() == 0x4f => {}
            0x15 => { self.cpu.r[AX] = self.cpu.r[AX] & !0xff00 | 0x8600; self.answer(CF, true); }
            0x16 => return self.keyboard(),
            0x1a => match self.ah() {
                0 => {
                    let t = self.peek(0x46c, 4);
                    self.set(CX, (t >> 16) as u16);
                    self.set(DX, t as u16);
                    self.set_al(0);
                }
                1 => { let t = (self.lo(CX) as u32) << 16 | self.lo(DX) as u32; self.poke(0x46c, 4, t); }
                _ => self.answer(CF, true),
            },
            0x20 => self.quit(0),
            0x21 => return self.int21(),
            0x2f => match self.lo(AX) {
                // XMS c'è, e il suo punto di chiamata.
                0x4300 => self.set_al(0x80),
                0x4310 => {
                    let _ = self.cpu.load(&mut self.hw, ES, ROM);
                    self.set(BX, dpmi::XMS);
                }
                // DPMI: versione 0.9, anche a 32 bit, su un 386; nessuna memoria di servizio.
                0x1687 => {
                    let _ = self.cpu.load(&mut self.hw, ES, ROM);
                    self.set(DI, dpmi::ENTER);
                    for (r, v) in [(AX, 0), (BX, 1), (CX, 3), (DX, 0x005a), (SI, 0)] { self.set(r, v); }
                }
                // MSCDEX: un lettore, la lettera D:.
                0x1500 if self.cd => { self.set(BX, 1); self.set(CX, 3); }
                0x150b if self.cd => { let d = self.lo(CX) == 3; self.set(BX, 0xadad); self.set(AX, d as u16); }
                0x150c if self.cd => self.set(BX, 0x0217),
                0x150d if self.cd => { let a = self.at(ES, self.lo(BX)); self.poke(a, 1, 3); }
                _ => {}
            },
            0x33 => self.int33(),
            _ => {}
        }
        true
    }

    /// Il buffer dei tasti è un anello di 16 posti in 40:1E, con testa in 40:1A e coda in 40:1C.
    pub(crate) fn typed(&mut self) -> Option<u16> {
        let head = self.peek(0x41a, 2);
        (head != self.peek(0x41c, 2)).then(|| self.peek(0x400 + head, 2) as u16)
    }
    pub(crate) fn untype(&mut self) {
        let head = self.peek(0x41a, 2) + 2;
        self.poke(0x41a, 2, if head >= 0x3e { 0x1e } else { head });
    }
    fn pressed(&mut self) {
        let (scan, ascii) = (self.al(), self.hw.ascii);
        // Maiuscole, Ctrl e Alt: un bit in 40:17 finché il tasto è giù.
        let bit = match scan & 0x7f { 0x36 => 1, 0x2a => 2, 0x1d => 4, 0x38 => 8, _ => 0 };
        if bit != 0 {
            if scan & 0x80 == 0 { self.hw.ram[0x417] |= bit; } else { self.hw.ram[0x417] &= !bit; }
        } else if scan & 0x80 == 0 {
            let tail = self.peek(0x41c, 2);
            let next = if tail + 2 >= 0x3e { 0x1e } else { tail + 2 };
            if next != self.peek(0x41a, 2) {
                self.poke(0x400 + tail, 2, (scan as u32) << 8 | ascii as u32);
                self.poke(0x41c, 2, next);
            }
        }
    }

    fn keyboard(&mut self) -> bool {
        let f = self.ah();
        let key = self.typed();
        match f {
            0 | 0x10 => {
                let Some(k) = key else { return false };
                self.untype();
                self.set(AX, k);
            }
            1 | 0x11 => {
                self.answer(ZF, key.is_none());
                if let Some(k) = key { self.set(AX, k); }
            }
            2 | 0x12 => { let v = self.hw.ram[0x417]; self.set_al(v); }
            _ => self.set_al(0),
        }
        true
    }

    fn video(&mut self) {
        let [ax, bx, cx, dx] = [self.lo(AX), self.lo(BX), self.lo(CX), self.lo(DX)];
        let (al, bl) = (ax as u8, bx as u8);
        let (col, row) = (self.hw.ram[0x450], self.hw.ram[0x451]);
        match ax >> 8 {
            0 => self.set_mode(al),
            1 => self.hw.vga.crtc[0x0a] = (cx >> 8) as u8,
            2 => self.cursor(dx as u8, (dx >> 8) as u8),
            3 => { self.set(DX, (row as u16) << 8 | col as u16); self.set(CX, 0x0e0f); }
            6 | 7 => self.scroll(al, (bx >> 8) as u8, (cx as u8, (cx >> 8) as u8), (dx as u8, (dx >> 8) as u8), ax >> 8 == 6),
            8 => {
                let at = 0xb8000 + (row as u32 * 80 + col as u32) * 2;
                let v = self.peek(at, 2) as u16;
                self.set(AX, v);
            }
            9 | 0x0a => {
                for k in 0..cx.min(2000) {
                    let at = col as u16 + k;
                    let color = (ax >> 8 == 9 || self.graphic()).then_some(bl);
                    self.put(al, color, (at % 80) as u8, row.saturating_add((at / 80) as u8));
                }
            }
            0x0e => self.teletype(al),
            0x0f => { self.set(AX, 80 << 8 | self.hw.vga.mode as u16); self.set(BX, bl as u16); }
            0x10 => match al {
                0x10 => for (k, v) in [(dx >> 8) as u8, (cx >> 8) as u8, cx as u8].into_iter().enumerate() {
                    self.hw.vga.dac[(bx as usize & 255) * 3 + k] = v & 63;
                },
                0x12 => for k in 0..(cx.min(256) * 3) as usize {
                    let a = self.at(ES, dx.wrapping_add(k as u16));
                    let v = self.peek(a, 1) as u8;
                    self.hw.vga.dac[(bx as usize * 3 + k) % 768] = v & 63;
                },
                _ => {}
            },
            // VGA presente, con 256 KiB.
            0x12 if bl == 0x10 => { self.set(BX, 3); self.set(CX, 9); }
            0x1a => { self.set_al(0x1a); self.set(BX, 8); }
            0x4f => self.vesa(al),
            _ => {}
        }
    }

    /// VESA BIOS 2.0 (INT 10h AH=4Fh).
    fn vesa(&mut self, f: u8) {
        let [bx, cx, dx, di] = [self.lo(BX), self.lo(CX), self.lo(DX), self.lo(DI)];
        let put = |pc: &mut Pc, at: u16, size: u32, v: u32| {
            let a = pc.at(ES, di.wrapping_add(at));
            pc.poke(a, size, v);
        };
        let mut ok = true;
        match f {
            0 => {
                let es = self.cpu.seg[ES].sel;
                for k in 0..256 { put(self, k, 1, 0); }
                put(self, 0, 4, u32::from_le_bytes(*b"VESA"));
                put(self, 4, 2, 0x200);
                // La lista dei modi sta nel blocco stesso.
                put(self, 14, 4, (es as u32) << 16 | di.wrapping_add(34) as u32);
                put(self, 18, 2, 64); // 4 MB: ci sta anche 1024x768 a 32 bit
                for (k, m) in vga::VESA.iter().map(|m| m.0).chain([0xffff]).enumerate() { put(self, 34 + 2 * k as u16, 2, m as u32); }
            }
            1 => match vga::VESA.iter().find(|m| m.0 == cx & 0x1ff) {
                Some(&(_, w, h, bpp)) => {
                    for k in 0..256 { put(self, k, 1, 0); }
                    let pitch = w as u32 * bpp as u32 / 8;
                    for (at, size, v) in [(0, 2, 0x9b), (2, 1, 7), (4, 2, 64), (6, 2, 64), (8, 2, 0xa000), (16, 2, pitch),
                        (18, 2, w as u32), (20, 2, h as u32), (22, 1, 8), (23, 1, 16), (24, 1, 1), (25, 1, bpp as u32), (26, 1, 1),
                        (27, 1, if bpp == 8 { 4 } else { 6 }), (30, 1, 1), (40, 4, vga::LFB)] {
                        put(self, at, size, v);
                    }
                    // Quanti bit e dove, per rosso, verde, blu e il resto.
                    let masks: [u8; 8] = match bpp { 16 => [5, 11, 6, 5, 5, 0, 0, 0], 32 => [8, 16, 8, 8, 8, 0, 8, 24], _ => [0; 8] };
                    for (k, v) in masks.into_iter().enumerate() { put(self, 31 + k as u16, 1, v as u32); }
                }
                None => ok = false,
            },
            2 => {
                if bx & 0x1ff < 0x100 { self.set_mode(bx as u8 & 0x7f | (bx >> 8) as u8 & 0x80) }
                else { ok = self.hw.vga.set_vesa(bx & 0x1ff, bx & 0x8000 == 0) }
            }
            3 => { let m = self.hw.vga.svga.mode; self.set(BX, if m != 0 { m } else { self.hw.vga.mode as u16 }); }
            5 => if bx >> 8 == 0 { self.hw.vga.svga.bank = dx } else { let b = self.hw.vga.svga.bank; self.set(DX, b) },
            6 => {
                let s = &mut self.hw.vga.svga;
                let n = vga::VESA.iter().find(|m| m.0 == s.mode).map_or(1, |m| (m.3 as usize + 7) / 8);
                // Riga logica più lunga dello schermo (BL 0 in punti, 2 in byte): per chi scorre o scambia pagine.
                if matches!(bx & 0xff, 0 | 2) && s.pitch != 0 {
                    let lines = s.mem.len() / s.pitch;
                    s.pitch = (cx as usize * if bx & 0xff == 0 { n } else { 1 }).clamp(n, 8192);
                    s.mem.resize((s.pitch * lines).min(4 << 20), 0);
                }
                let (pitch, size) = (s.pitch, s.mem.len());
                self.set(BX, pitch as u16);
                self.set(CX, (pitch / n) as u16);
                self.set(DX, (size / pitch.max(1)) as u16);
            }
            7 => {
                let s = &mut self.hw.vga.svga;
                if bx & 0x7f == 0 { s.start = dx as usize * s.pitch + cx as usize; }
            }
            8 => self.set(BX, 0x0600),
            9 if bx & 0x7f == 0 => for k in 0..cx.min(256) {
                let a = self.at(ES, di.wrapping_add(4 * k));
                let v = self.peek(a, 4);
                let at = (dx.wrapping_add(k) & 255) as usize * 3;
                for (j, c) in [v >> 16, v >> 8, v].into_iter().enumerate() { self.hw.vga.dac[at + j] = c as u8 & 63; }
            },
            _ => ok = false,
        }
        self.set(AX, if ok { 0x004f } else { 0x014f });
    }

    fn int33(&mut self) {
        // In 320 punti il driver conta comunque su 640 in orizzontale.
        match self.lo(AX) {
            0 => { self.mouse = Default::default(); self.set(AX, 0xffff); self.set(BX, 2); }
            3 => {
                let m = &self.mouse;
                let (x, y, b) = (m.x as u16, m.y as u16, m.buttons as u16);
                self.set(BX, b);
                self.set(CX, x);
                self.set(DX, y);
            }
            4 => (self.mouse.x, self.mouse.y) = (self.lo(CX) as i32, self.lo(DX) as i32),
            5 | 6 => {
                let k = (self.lo(BX) & 1) as usize;
                let count = if self.lo(AX) == 5 { core::mem::take(&mut self.mouse.pressed[k]) } else { 0 };
                let (x, y, b) = (self.mouse.x as u16, self.mouse.y as u16, self.mouse.buttons as u16);
                self.set(AX, b);
                self.set(BX, count);
                self.set(CX, x);
                self.set(DX, y);
            }
            7 => self.mouse.max.0 = self.lo(DX) as i32,
            8 => self.mouse.max.1 = self.lo(DX) as i32,
            0x0c | 0x14 => self.mouse.handler = (self.lo(CX), self.cpu.seg[ES].sel, self.lo(DX)),
            0x0b => {
                let (x, y) = core::mem::take(&mut self.mouse.moved);
                self.set(CX, x as u16);
                self.set(DX, y as u16);
            }
            _ => {}
        }
    }
}
