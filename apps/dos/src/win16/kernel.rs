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
    /// Un pezzo del mucchio locale del segmento dei dati `seg`.
    pub(crate) fn local_alloc(&mut self, seg: u16, size: u16, zero: bool) -> u16 {
        let size = (size.max(1) as u32 + 3) & !3;
        let Some((_, start, end)) = self.win.modules.iter().map(|m| m.heap).find(|h| h.0 == seg) else { return 0 };
        let (mut at, end) = (start as u32, end as u32);
        let mut i = self.win.locals.partition_point(|l| l.0 < seg);
        while let Some(&(_, start, len)) = self.win.locals.get(i).filter(|l| l.0 == seg) {
            if at + size <= start as u32 { break; }
            at = start as u32 + len as u32;
            i += 1;
        }
        if at + size > end { return 0; }
        self.win.locals.insert(i, (seg, at as u16, size as u16));
        if zero {
            let p = self.base_of(seg) + at;
            for k in 0..size { self.poke(p + k, 1, 0); }
        }
        at as u16
    }
    pub(crate) fn local_free(&mut self, seg: u16, h: u16) { self.win.locals.retain(|l| (l.0, l.1) != (seg, h)); }

    pub(crate) fn kernel(&mut self, n: u16, a: &Args) -> Out {
        let block = |pc: &Pc, sel: u16| pc.win.globals.iter().find(|g| g.0 == sel).copied();
        if let Some(v) = self.kernel_files(n, a) { return Out::Ret(v); }
        Out::Ret(match n {
            3 => 0x0500_0a03,
            5 => { let ds = self.cpu.seg[DS].sel | 1; self.local_alloc(ds, a.w(1), a.w(0) & 0x40 != 0) as u32 }
            7 => { let ds = self.cpu.seg[DS].sel | 1; self.local_free(ds, a.w(0)); 0 }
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
            // GetModuleHandle: per nome, o il programma.
            47 => {
                if a.l(0) >> 16 == 0 { return Out::Ret(a.l(0)); }
                let name = load::stem(&self.string(a.l(0)));
                if let Some(m) = self.win.modules.iter().find(|m| m.name == name) { m.handle as u32 }
                else { MODULES.iter().position(|m| m.as_bytes() == name).map_or(0, |i| 0xe000 + i as u32) }
            }
            // GetModuleUsage.
            48 => 1,
            49 => {
                let m = self.win.modules.iter().find(|m| m.handle == a.w(0)).or(self.win.modules.first());
                let path = m.map_or_else(String::new, |m| m.path.clone());
                self.put_string(a.l(1), path.as_bytes(), a.w(2) as usize)
            }
            // GetProcAddress: per numero o per nome.
            50 => {
                let name = if a.l(1) >> 16 == 0 { Vec::new() } else { self.string(a.l(1)) };
                let far = if a.w(0) >= 0xe000 {
                    name.is_empty().then(|| self.stub((a.w(0) - 0xe000) as u8, a.l(1) as u16))
                } else {
                    let m = self.win.modules.iter().find(|m| m.handle == a.w(0));
                    m.and_then(|m| if name.is_empty() { m.export(a.l(1) as u16) } else { m.by_name(&name) })
                };
                far.map_or(0, |(s, o)| (s as u32) << 16 | o as u32)
            }
            // LoadLibrary: 2 vuol dire file non trovato. Quelle di Windows ci sono sempre.
            95 => {
                let name = self.string(a.l(0));
                if let Some(i) = MODULES.iter().position(|m| m.as_bytes() == load::stem(&name)) { return Out::Ret(0xe000 + i as u32); }
                let Some(i) = self.library(&name) else { return Out::Ret(2) };
                let handle = self.win.modules[i].handle as u32;
                let inits = core::mem::take(&mut self.win.inits).into_iter().map(|i| Step::Init(i.0, i.1, i.2, i.3)).collect();
                return Out::Do(inits, Some(handle));
            }
            // FreeLibrary: le librerie restano.
            96 => 0,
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
                if self.ah() == 0x4c { let code = self.al(); self.quit(code); return Out::Done; }
                // La chiamata lontana diventa il telaio di un `INT`, così il riporto torna al chiamante.
                let (ip, cs) = (self.cpu.pop(&mut self.hw, 2), self.cpu.pop(&mut self.hw, 2));
                for v in [self.cpu.flags, cs, ip] { self.cpu.push(&mut self.hw, 2, v); }
                self.service(0x21);
                let (ip, cs, flags) = (self.cpu.pop(&mut self.hw, 2), self.cpu.pop(&mut self.hw, 2), self.cpu.pop(&mut self.hw, 2));
                self.cpu.flags = self.cpu.flags & !0xffff | flags;
                for v in [cs, ip] { self.cpu.push(&mut self.hw, 2, v); }
                return Out::Done;
            }
            131 => (self.win.env as u32) << 16,
            132 => 0x0425,
            _ => 0,
        })
    }
}
