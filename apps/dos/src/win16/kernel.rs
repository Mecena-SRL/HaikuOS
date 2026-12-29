//! KERNEL: memoria globale e locale, avvio del programma.
use super::*;

impl Pc {
    /// Un blocco globale: il selettore è anche la maniglia. Oltre i 64 K i selettori vanno di fila.
    fn global_alloc(&mut self, size: u32) -> u16 {
        let size = size.clamp(1, 8 << 20);
        let n = size.div_ceil(0x10000);
        let Some(base) = self.take_ext(size) else { return 0 };
        let Some(sel) = self.alloc_desc(n) else { self.free_ext(base); return 0 };
        for i in 0..n {
            let s = sel + 8 * i as u16;
            self.set_base(s, base + i * 0x10000);
            self.set_limit(s, (size - i * 0x10000).min(0x10000) - 1);
        }
        self.win.globals.push((sel, base, size));
        sel
    }
    fn global_free(&mut self, sel: u16) {
        let Some(i) = self.win.globals.iter().position(|g| g.0 == sel) else { return };
        let (sel, base, size) = self.win.globals.remove(i);
        self.free_ext(base);
        for k in 0..size.div_ceil(0x10000) { self.free_desc(sel + 8 * k as u16); }
    }
    pub(crate) fn local_alloc(&mut self, size: u16, zero: bool) -> u16 {
        let size = (size.max(1) as u32 + 3) & !3;
        let (mut at, end) = (self.win.heap.0 as u32, self.win.heap.1 as u32);
        let mut i = 0;
        for &(start, len) in &self.win.locals {
            if at + size <= start as u32 { break; }
            at = start as u32 + len as u32;
            i += 1;
        }
        if at + size > end { return 0; }
        self.win.locals.insert(i, (at as u16, size as u16));
        if zero {
            let p = self.base_of(self.win.data) + at;
            for k in 0..size { self.poke(p + k, 1, 0); }
        }
        at as u16
    }

    pub(crate) fn kernel(&mut self, n: u16, a: &Args) -> Out {
        let block = |pc: &Pc, sel: u16| pc.win.globals.iter().find(|g| g.0 == sel).copied();
        if let Some(v) = self.kernel_files(n, a) { return Out::Ret(v); }
        Out::Ret(match n {
            3 => 0x0500_0a03,
            5 => self.local_alloc(a.w(1), a.w(0) & 0x40 != 0) as u32,
            7 => { let h = a.w(0); self.win.locals.retain(|l| l.0 != h); 0 }
            15 => self.global_alloc(a.l(1)) as u32,
            16 => {
                let Some((old, from, len)) = block(self, a.w(0)) else { return Out::Ret(0) };
                let new = self.global_alloc(a.l(1));
                if let Some((_, to, size)) = block(self, new) {
                    let (from, to) = (from as usize, to as usize);
                    self.hw.ram.copy_within(from..from + len.min(size) as usize, to);
                    self.global_free(old);
                }
                new as u32
            }
            17 => { self.global_free(a.w(0)); 0 }
            18 => (a.w(0) as u32) << 16,
            19 => 0,
            20 => block(self, a.w(0)).map_or(0, |g| g.2),
            21 => a.w(0) as u32 | (a.w(0) as u32) << 16,
            23 | 24 => a.w(0) as u32,
            47 => self.win.data as u32,
            49 => { let path = self.win.path.clone(); self.put_string(a.l(1), path.as_bytes(), a.w(2) as usize) }
            // MakeProcInstance: il segmento dei dati lo diamo già in AX a ogni richiamo.
            51 => a.l(0),
            // InitTask: PSP, riga di comando, limite della pila, come mostrarsi, istanza.
            91 => {
                let (psp, data) = (self.win.psp, self.win.data);
                let _ = self.cpu.load(&mut self.hw, ES, psp);
                for (r, v) in [(AX, psp), (BX, 0x81), (CX, 0x100), (DX, 1), (SI, 0), (DI, data)] { self.set(r, v); }
                return Out::Done;
            }
            // DOS3Call: INT 21h; serve solo per la fine del programma, la data e poco altro.
            102 => {
                if self.ah() == 0x4c { let code = self.al(); self.quit(code); }
                else { self.service(0x21); }
                return Out::Done;
            }
            131 => (self.win.psp as u32) << 16 | 0x100,
            132 => 0x0413,
            _ => 0,
        })
    }
}
