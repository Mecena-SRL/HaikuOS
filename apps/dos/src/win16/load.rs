//! Il caricatore dei programmi NE: segmenti, correzioni, partenza.
use super::*;

impl Pc {
    /// Carica un programma NE e lo prepara a partire.
    pub(crate) fn start_ne(&mut self, image: &[u8], ne: usize, name: &str) -> Result<(), &'static str> {
        const BAD: &str = "programma Windows rovinato";
        let byte = |i: usize| image.get(i).copied().ok_or(BAD);
        let word = |i: usize| Ok::<u16, &str>(u16::from_le_bytes([byte(i)?, byte(i + 1)?]));
        let count = word(ne + 0x1c)? as usize;
        let table = ne + word(ne + 0x22)? as usize;
        let shift = word(ne + 0x32)?.min(15);
        let auto = word(ne + 0x0e)? as usize;
        let (ss, mut sp) = (word(ne + 0x1a)? as usize, word(ne + 0x18)?);
        let stack = word(ne + 0x12)? as usize;
        if self.hw.ram.len() <= 0x12_0000 { self.extended(4 << 20); }
        self.cpu = Cpu::default();
        self.win = Win::default();
        self.open_ldt();
        // PSP, riga di comando vuota e, dopo, un ambiente vuoto.
        let psp = self.dos_alloc(32).map_err(|_| "memoria insufficiente")?;
        let at = (psp as usize) << 4;
        self.hw.ram[at..at + 512].fill(0);
        self.hw.ram[at..at + 2].copy_from_slice(&[0xcd, 0x20]);
        self.hw.ram[at + 0x81] = 13;
        self.win.psp = self.new_desc(at as u32, 0x1ff, 0xf2, false);
        self.win.stubs = self.new_desc(0xf0000, 0xffff, 0xfa, false);
        self.win.path = alloc::format!("C:\\{name}");
        self.hw.ram[0xf0000 + API as usize..0xf0000 + NEXT as usize + 1].fill(0xf4);

        // I segmenti, ognuno col suo selettore. Quello dei dati è intero: dopo la pila c'è il mucchio locale.
        let mut segs = Vec::new();
        for n in 0..count.min(250) {
            let e = table + n * 8;
            let (sector, len, flags, min) = (word(e)? as usize, word(e + 2)? as usize, word(e + 4)?, word(e + 6)? as usize);
            let len = if len == 0 && sector != 0 { 0x10000 } else { len };
            let fixed = len.max(if min == 0 { 0x10000 } else { min });
            let size = if n + 1 == auto { 0x10000 } else { fixed };
            if n + 1 == auto {
                if sp == 0 && ss == auto { sp = ((fixed + stack) & 0xfffe) as u16; }
                let end = (fixed + stack + 16).min(0xfff0) as u16 & !3;
                self.win.heap = (end, 0xfff0);
            }
            let base = self.take_ext(size as u32).ok_or("memoria insufficiente")?;
            let from = sector << shift;
            if sector != 0 {
                let bytes = image.get(from..from + len).ok_or(BAD)?;
                self.hw.ram[base as usize..base as usize + len].copy_from_slice(bytes);
            }
            let access = if flags & 1 != 0 { 0xf2 } else { 0xfa };
            let sel = self.new_desc(base, size as u32 - 1, access, false);
            segs.push((sel, base, size, from + len, flags));
        }
        let sel = |n: usize| segs.get(n.wrapping_sub(1)).map(|s| s.0).ok_or(BAD);

        // Il punto d'ingresso numero `n` della tabella: (segmento, posizione).
        let entry = |n: u16| -> Result<(usize, u16), &str> {
            let (mut at, mut first) = (ne + word(ne + 4)? as usize, 1u16);
            loop {
                let (k, seg) = (byte(at)? as u16, byte(at + 1)?);
                if k == 0 { return Err(BAD); }
                at += 2;
                let size = match seg { 0 => 0, 0xff => 6, _ => 3 };
                if n >= first && n < first + k {
                    let e = at + (n - first) as usize * size;
                    return match seg { 0 => Err(BAD), 0xff => Ok((byte(e + 3)? as usize, word(e + 4)?)), s => Ok((s as usize, word(e + 1)?)) };
                }
                at += k as usize * size;
                first += k;
            }
        };
        // Il modulo importato numero `n`.
        let module = |n: u16| -> Result<u8, &str> {
            let at = ne + word(ne + 0x2a)? as usize + word(ne + word(ne + 0x28)? as usize + (n as usize).wrapping_sub(1) * 2)? as usize;
            let name = image.get(at + 1..at + 1 + byte(at)? as usize).ok_or(BAD)?;
            MODULES.iter().position(|m| m.as_bytes() == name).map(|m| m as u8).ok_or("il programma vuole una DLL che non c'è")
        };

        for &(_, base, size, mut at, flags) in &segs {
            if flags & 0x100 == 0 { continue; }
            let n = word(at)?;
            at += 2;
            for _ in 0..n {
                let (kind, how) = (byte(at)?, byte(at + 1)?);
                let mut off = word(at + 2)?;
                let (a, b) = (word(at + 4)?, word(at + 6)?);
                at += 8;
                let (seg, value) = match how & 3 {
                    0 if a & 0xff == 0xff => { let (s, o) = entry(b)?; (sel(s)?, o) }
                    0 => (sel((a & 0xff) as usize)?, b),
                    1 => {
                        let m = module(a)?;
                        match (m, b) {
                            // Costanti travestite da funzioni: __AHSHIFT, __AHINCR, __WINFLAGS.
                            (KERNEL, 113) => (0, 3),
                            (KERNEL, 114) => (0, 8),
                            (KERNEL, 178) => (0, 0x0413),
                            _ => {
                                let i = self.win.imports.iter().position(|&x| x == (m, b)).unwrap_or(self.win.imports.len());
                                if i == self.win.imports.len() { self.win.imports.push((m, b)); }
                                (self.win.stubs, API + i as u16)
                            }
                        }
                    }
                    // Correzioni per la virgola mobile: il coprocessore c'è già.
                    3 => continue,
                    _ => return Err("importazione per nome: ancora non c'è"),
                };
                // La posizione è la testa di una catena, salvo nelle correzioni che si sommano.
                for _ in 0..0x8000 {
                    if off as usize + 2 > size { return Err(BAD); }
                    let p = base + off as u32;
                    let next = self.peek(p, 2) as u16;
                    let add = if how & 4 != 0 { next } else { 0 };
                    match kind {
                        0 => self.poke(p, 1, value.wrapping_add(add) as u32),
                        2 => self.poke(p, 2, seg as u32),
                        3 => { self.poke(p, 2, value.wrapping_add(add) as u32); self.poke(p + 2, 2, seg as u32) }
                        5 => self.poke(p, 2, value.wrapping_add(add) as u32),
                        _ => return Err(BAD),
                    }
                    if how & 4 != 0 || next == 0xffff { break; }
                    off = next;
                }
            }
        }

        self.load_resources(image, ne);
        self.win.data = sel(auto)?;
        let (code, ip) = (sel(word(ne + 0x16)? as usize)?, word(ne + 0x14)?);
        if sp == 0 { sp = (segs.get(ss.wrapping_sub(1)).ok_or(BAD)?.2 - 2) as u16; }
        for (s, v) in [(CS, code), (SS, sel(ss)?), (DS, self.win.data), (ES, self.win.psp)] {
            self.cpu.load(&mut self.hw, s, v).map_err(|_| BAD)?;
        }
        self.cpu.ip = ip as u32;
        self.cpu.r[SP] = sp as u32;
        self.cpu.r[BX] = word(ne + 0x12)? as u32;
        self.cpu.r[CX] = word(ne + 0x10)? as u32;
        self.cpu.r[DI] = self.win.data as u32;
        self.cpu.flags |= IF;
        self.screen();
        self.state = State::Running;
        Ok(())
    }
}
