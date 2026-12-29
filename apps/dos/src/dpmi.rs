//! La memoria oltre il megabyte: XMS (per i programmi a 16 bit) e un ospite DPMI 0.9 (per quelli a 32: DJGPP, DOS/4GW).
//! Dalle specifiche pubbliche. In modo protetto il programma usa una LDT che sta appena sopra il megabyte; le
//! interruzioni che non si prende lui passano al BIOS e al DOS in modo reale, e si torna.
//! Non ci sono: eccezioni consegnate al programma, richiami dal modo reale (0303h), passaggio grezzo (0306h).
use crate::*;

/// Dove stanno la LDT (1024 descrittori) e l'inizio della memoria da dare.
const LDT_AT: u32 = 0x11_0000;
const LDT_N: u32 = 1024;
const EXT_AT: u32 = 0x12_0000;
/// Pile per le chiamate in modo reale: in alto, dove non c'è niente (C800-CFFF), 1 KB per livello.
const STACKS: u16 = 0xc800;

/// Tappi in F000 (il resto è in `lib.rs`): ritorno in modo protetto, ingresso DPMI, chiamata XMS.
pub(crate) const BACK: u16 = 0x900;
pub(crate) const ENTER: u16 = 0x910;
pub(crate) const XMS: u16 = 0x920;
/// L'indirizzo in modo reale che porta a una funzione in modo protetto (ne serve una: il mouse), e il suo ritorno.
pub(crate) const CALLBACK: u16 = 0x940;
pub(crate) const CALLED: u16 = 0x950;

/// Lo stato da rimettere quando una chiamata in modo reale torna.
struct Frame {
    seg: [Seg; 6],
    ip: u32,
    r: [u32; 8],
    /// `Some`: era «simula in modo reale» e i registri si scrivono nella struttura a questo indirizzo.
    sim: Option<u32>,
}

#[derive(Default)]
pub(crate) struct Dpmi {
    /// Byte di una parola del programma: 2 o 4. Zero finché nessuno è entrato.
    bits: u32,
    /// Vettori del modo protetto presi dal programma.
    pm: Vec<(u8, u16, u32)>,
    exceptions: Vec<(u8, u16, u32)>,
    frames: Vec<Frame>,
    /// Memoria estesa data: (inizio, byte), in ordine.
    blocks: Vec<(u32, u32)>,
    /// Selettori già fatti per un segmento del modo reale (funzione 0002h).
    segs: Vec<(u16, u16)>,
    /// Selettore che vede F000: i vettori non presi puntano ai suoi tappi.
    rom: u16,
    /// Blocchi XMS: la maniglia è la posizione più uno.
    handles: Vec<Option<(u32, u32)>>,
    /// La funzione chiamabile dal modo reale: selettore, offset, struttura dei registri, selettore della pila reale.
    callback: Option<(u16, u32, u16, u32, u16)>,
}

impl Pc {
    fn gap_ext(&self, size: u32) -> (u32, u32) {
        let (mut at, mut best) = (EXT_AT, (EXT_AT, 0));
        let end = self.hw.ram.len() as u32;
        for &(base, len) in self.dpmi.blocks.iter().chain([&(end, 0)]) {
            let free = base.saturating_sub(at);
            if free >= size { return (at, free); }
            if free > best.1 { best = (at, free); }
            at = base + len;
        }
        best
    }
    fn free_total(&self) -> u32 {
        (self.hw.ram.len() as u32).saturating_sub(EXT_AT) - self.dpmi.blocks.iter().map(|b| b.1).sum::<u32>()
    }
    pub(crate) fn take_ext(&mut self, size: u32) -> Option<u32> {
        let size = size.checked_add(0xfff)? & !0xfff;
        let (at, free) = self.gap_ext(size.max(0x1000));
        if free < size.max(0x1000) { return None; }
        let i = self.dpmi.blocks.partition_point(|b| b.0 < at);
        self.dpmi.blocks.insert(i, (at, size.max(0x1000)));
        self.hw.ram[at as usize..(at + size) as usize].fill(0);
        Some(at)
    }
    pub(crate) fn free_ext(&mut self, at: u32) -> bool {
        let n = self.dpmi.blocks.len();
        self.dpmi.blocks.retain(|b| b.0 != at);
        n != self.dpmi.blocks.len()
    }
    /// Sposta un blocco in uno della misura nuova.
    fn resize_ext(&mut self, at: u32, size: u32) -> Option<u32> {
        let i = self.dpmi.blocks.iter().position(|b| b.0 == at)?;
        let old = self.dpmi.blocks[i];
        self.dpmi.blocks.remove(i);
        let new = self.take_keep(size);
        match new {
            Some(new) => {
                let n = old.1.min(size) as usize;
                self.hw.ram.copy_within(at as usize..at as usize + n, new as usize);
                Some(new)
            }
            None => {
                let i = self.dpmi.blocks.partition_point(|b| b.0 < old.0);
                self.dpmi.blocks.insert(i, old);
                None
            }
        }
    }
    /// Come `take_ext` senza azzerare: ci si copia sopra quello che c'era.
    fn take_keep(&mut self, size: u32) -> Option<u32> {
        let size = (size.checked_add(0xfff)? & !0xfff).max(0x1000);
        let (at, free) = self.gap_ext(size);
        if free < size { return None; }
        let i = self.dpmi.blocks.partition_point(|b| b.0 < at);
        self.dpmi.blocks.insert(i, (at, size));
        Some(at)
    }

    /// La chiamata XMS (`CALL FAR` al punto dato da INT 2Fh AX=4310h).
    pub(crate) fn xms(&mut self) {
        let (ah, dx) = (self.ah(), self.lo(DX));
        let mut ok = true;
        let mut error = 0x80u8;
        let handle = |s: &Dpmi, h: u16| s.handles.get((h as usize).wrapping_sub(1)).copied().flatten();
        match ah {
            0x00 => { self.set(AX, 0x0300); self.set(BX, 0x0300); self.set(DX, 0); return; }
            0x01 | 0x02 => (ok, error) = (false, 0x90),
            0x03..=0x07 => {}
            0x08 => {
                let kb = |b: u32| (b / 1024).min(0xffff) as u16;
                self.set(AX, kb(self.gap_ext(u32::MAX).1));
                self.set(DX, kb(self.free_total()));
                self.set(BX, self.lo(BX) & 0xff00);
                return;
            }
            0x09 => match self.take_ext(dx as u32 * 1024) {
                Some(at) => {
                    let i = self.dpmi.handles.iter().position(Option::is_none).unwrap_or(self.dpmi.handles.len());
                    if i == self.dpmi.handles.len() { self.dpmi.handles.push(None); }
                    self.dpmi.handles[i] = Some((at, dx as u32 * 1024));
                    self.set(DX, i as u16 + 1);
                }
                None => (ok, error) = (false, 0xa0),
            },
            0x0a => match handle(&self.dpmi, dx) {
                Some((at, _)) => { self.free_ext(at); self.dpmi.handles[dx as usize - 1] = None; }
                None => (ok, error) = (false, 0xa2),
            },
            0x0b => {
                let at = self.at(DS, self.lo(SI));
                let len = self.peek(at, 4) as usize;
                let mut end = |pc: &mut Pc, k: u32| {
                    let (h, off) = (pc.peek(at + k, 2) as u16, pc.peek(at + k + 2, 4));
                    if h == 0 { Some(((off >> 16) * 16 + (off & 0xffff)) as usize) } else {
                        handle(&pc.dpmi, h).filter(|b| off as usize + len <= b.1 as usize).map(|b| (b.0 + off) as usize)
                    }
                };
                match (end(self, 4), end(self, 10)) {
                    (Some(from), Some(to)) if from.max(to).saturating_add(len) <= self.hw.ram.len() => {
                        for i in 0..len {
                            let v = self.hw.read((from + i) as u32);
                            self.hw.write((to + i) as u32, v);
                        }
                    }
                    _ => (ok, error) = (false, 0xa3),
                }
            }
            0x0c => match handle(&self.dpmi, dx) {
                Some((at, _)) => { self.set(DX, (at >> 16) as u16); self.set(BX, at as u16); }
                None => (ok, error) = (false, 0xa2),
            },
            0x0d => {}
            0x0e => match handle(&self.dpmi, dx) {
                Some((_, len)) => { self.set(DX, (len / 1024) as u16); self.set(BX, 32); }
                None => (ok, error) = (false, 0xa2),
            },
            0x0f => match handle(&self.dpmi, dx) {
                Some((at, _)) => {
                    let len = self.lo(BX) as u32 * 1024;
                    match self.resize_ext(at, len) {
                        Some(new) => self.dpmi.handles[dx as usize - 1] = Some((new, len)),
                        None => (ok, error) = (false, 0xa0),
                    }
                }
                None => (ok, error) = (false, 0xa2),
            },
            _ => ok = false,
        }
        self.set(AX, ok as u16);
        if !ok { self.set(BX, self.lo(BX) & 0xff00 | error as u16); }
    }

    fn desc(&self, sel: u16) -> usize { (LDT_AT + (sel & !7) as u32) as usize }
    fn valid(&self, sel: u16) -> bool { sel & 4 != 0 && (sel as u32) < LDT_N * 8 && self.hw.ram[self.desc(sel) + 5] != 0 }
    fn base(&self, sel: u16) -> u32 {
        let d = &self.hw.ram[self.desc(sel)..][..8];
        u32::from_le_bytes([d[2], d[3], d[4], d[7]])
    }
    pub(crate) fn set_base(&mut self, sel: u16, v: u32) {
        let at = self.desc(sel);
        let b = v.to_le_bytes();
        self.hw.ram[at + 2..at + 5].copy_from_slice(&b[..3]);
        self.hw.ram[at + 7] = b[3];
    }
    pub(crate) fn set_limit(&mut self, sel: u16, v: u32) {
        let (at, g) = (self.desc(sel), v > 0xf_ffff);
        let v = if g { v >> 12 } else { v };
        self.hw.ram[at..at + 2].copy_from_slice(&(v as u16).to_le_bytes());
        self.hw.ram[at + 6] = self.hw.ram[at + 6] & 0x50 | (v >> 16) as u8 & 15 | (g as u8) << 7;
    }
    /// `n` descrittori liberi di fila: il selettore del primo. Nascono dati a 16 bit, base e limite zero.
    pub(crate) fn alloc_desc(&mut self, n: u32) -> Option<u16> {
        let free = |i: u32| self.hw.ram[(LDT_AT + i * 8) as usize + 5] == 0;
        let first = (16..LDT_N.saturating_sub(n)).find(|&i| (i..i + n).all(free))?;
        for i in first..first + n {
            let at = (LDT_AT + i * 8) as usize;
            self.hw.ram[at..at + 8].copy_from_slice(&[0, 0, 0, 0, 0, 0xf2, 0, 0]);
        }
        Some((first * 8) as u16 | 7)
    }
    pub(crate) fn new_desc(&mut self, base: u32, limit: u32, access: u8, big: bool) -> u16 {
        let sel = self.alloc_desc(1).unwrap_or(0);
        if sel != 0 {
            let at = self.desc(sel);
            self.hw.ram[at + 5] = access;
            self.hw.ram[at + 6] = (big as u8) << 6;
            self.set_base(sel, base);
            self.set_limit(sel, limit);
        }
        sel
    }
    fn seg_desc(&mut self, seg: u16) -> u16 {
        if let Some(s) = self.dpmi.segs.iter().find(|s| s.0 == seg) { return s.1; }
        let sel = self.new_desc((seg as u32) << 4, 0xffff, 0xf2, false);
        self.dpmi.segs.push((seg, sel));
        sel
    }
    /// Rilegge i descrittori dei segmenti in uso, come fa ogni passaggio di livello.
    pub(crate) fn reload(&mut self) {
        for s in 0..6 {
            let sel = self.cpu.seg[s].sel;
            if self.cpu.load(&mut self.hw, s, sel).is_err() { let _ = self.cpu.load(&mut self.hw, s, 0); }
        }
    }

    /// Una LDT vuota e il processore in modo protetto (lo usa Windows 3.1).
    pub(crate) fn open_ldt(&mut self) {
        self.dpmi = Dpmi { bits: 2, ..Dpmi::default() };
        self.hw.ram[LDT_AT as usize..(LDT_AT + LDT_N * 8) as usize].fill(0);
        self.cpu.ldt = (LDT_AT, LDT_N * 8);
        self.cpu.protected = true;
    }
    pub(crate) fn free_desc(&mut self, sel: u16) { let at = self.desc(sel); self.hw.ram[at..at + 8].fill(0); }
    pub(crate) fn base_of(&self, sel: u16) -> u32 { if self.valid(sel) { self.base(sel) } else { 0 } }

    /// Il programma a 16 bit chiede il modo protetto (`CALL FAR` al punto dato da INT 2Fh AX=1687h).
    pub(crate) fn enter_protected(&mut self) {
        let (ip, cs) = (self.cpu.pop(&mut self.hw, 2), self.cpu.pop(&mut self.hw, 2));
        let bits = if self.lo(AX) & 1 != 0 { 4 } else { 2 };
        let real = self.cpu.seg;
        self.dpmi = Dpmi { bits, blocks: core::mem::take(&mut self.dpmi.blocks), handles: core::mem::take(&mut self.dpmi.handles), ..Dpmi::default() };
        self.hw.ram[LDT_AT as usize..(LDT_AT + LDT_N * 8) as usize].fill(0);
        let base = |s: usize| (real[s].sel as u32) << 4;
        let code = self.new_desc(cs << 4, 0xffff, 0xfa, false);
        let data = self.new_desc(base(DS), 0xffff, 0xf2, false);
        let stack = if real[SS].sel == real[DS].sel { data } else { self.new_desc(base(SS), 0xffff, 0xf2, false) };
        let psp = self.dos.psp();
        let psp_sel = self.new_desc((psp as u32) << 4, 0xff, 0xf2, false);
        // Nel PSP il segmento dell'ambiente diventa un selettore.
        let at = ((psp as usize) << 4) + 0x2c;
        let env = u16::from_le_bytes([self.hw.ram[at], self.hw.ram[at + 1]]);
        let env_sel = self.seg_desc(env);
        self.hw.ram[at..at + 2].copy_from_slice(&env_sel.to_le_bytes());
        self.dpmi.rom = self.new_desc(0xf0000, 0xffff, 0xfa, false);
        self.cpu.ldt = (LDT_AT, LDT_N * 8);
        self.cpu.protected = true;
        for (s, sel) in [(CS, code), (DS, data), (SS, stack), (ES, psp_sel), (FS, 0), (GS, 0)] {
            let _ = self.cpu.load(&mut self.hw, s, sel);
        }
        self.cpu.ip = ip;
        self.cpu.r[SP] &= 0xffff;
        self.cpu.flags &= !CF;
    }

    /// Un'interruzione mentre si è in modo protetto.
    pub(crate) fn interrupt_protected(&mut self, n: u8, software: bool) {
        if let Some(&(_, sel, off)) = self.dpmi.pm.iter().find(|v| v.0 == n) {
            let size = self.dpmi.bits;
            for v in [self.cpu.flags, self.cpu.seg[CS].sel as u32, self.cpu.ip] { self.cpu.push(&mut self.hw, size, v); }
            self.cpu.flags &= !(IF | TF);
            let _ = self.cpu.load(&mut self.hw, CS, sel);
            self.cpu.ip = off;
            return;
        }
        match n {
            0x31 if software => self.int31(),
            0x2f if software && self.lo(AX) == 0x1686 => self.set(AX, 0),
            _ => self.reflect(n),
        }
    }

    /// Un vettore che il programma non ha preso (o a cui è arrivato in catena dal suo gestore).
    pub(crate) fn default_vector(&mut self, n: u8) {
        let size = self.dpmi.bits;
        let (ip, cs, f) = (self.cpu.pop(&mut self.hw, size), self.cpu.pop(&mut self.hw, size), self.cpu.pop(&mut self.hw, size));
        let _ = self.cpu.load(&mut self.hw, CS, cs as u16);
        self.cpu.ip = ip;
        // Il gestore in modo reale cambia gli indicatori; IF resta quello di chi ha chiamato.
        self.cpu.flags = f & 0x7fd7 | 2;
        match n {
            0x31 => self.int31(),
            _ => self.reflect(n),
        }
    }

    /// Entra nella funzione chiamabile dal modo reale, con questi registri (nell'ordine della struttura).
    pub(crate) fn callback(&mut self, regs: [u32; 8]) {
        let Some((cs, ip, es, at, stack)) = self.dpmi.callback else { return self.mouse_return() };
        let base = self.base_of(es).wrapping_add(at);
        for (k, v) in regs.into_iter().enumerate() { self.poke(base + 4 * k as u32, 4, v); }
        let size = self.dpmi.bits;
        for v in [self.cpu.flags, self.dpmi.rom as u32, CALLED as u32] { self.cpu.push(&mut self.hw, size, v); }
        self.cpu.flags &= !(IF | TF);
        let _ = self.cpu.load(&mut self.hw, DS, stack);
        let _ = self.cpu.load(&mut self.hw, ES, es);
        (self.cpu.r[SI], self.cpu.r[DI]) = (0x100, at);
        let _ = self.cpu.load(&mut self.hw, CS, cs);
        self.cpu.ip = ip;
    }

    /// Passa al modo reale con la pila di servizio; il ritorno è sul tappo `BACK`.
    fn to_real(&mut self, sim: Option<u32>) {
        self.dpmi.frames.push(Frame { seg: self.cpu.seg, ip: self.cpu.ip, r: self.cpu.r, sim });
        let level = self.dpmi.frames.len().min(31) as u16;
        self.cpu.protected = false;
        for s in [DS, ES, FS, GS] { let _ = self.cpu.load(&mut self.hw, s, 0); }
        self.cpu.seg[SS] = Seg { sel: STACKS, base: (STACKS as u32) << 4, big: false };
        self.cpu.r[SP] = level as u32 * 0x400 - 2;
    }
    fn real_code(&mut self, cs: u16, ip: u16) {
        self.cpu.seg[CS] = Seg { sel: cs, base: (cs as u32) << 4, big: false };
        self.cpu.ip = ip as u32;
    }
    fn reflect(&mut self, n: u8) {
        self.to_real(None);
        self.real_code(ROM, BACK);
        self.cpu.interrupt(&mut self.hw, n);
    }

    /// La chiamata in modo reale è tornata.
    pub(crate) fn back_protected(&mut self) {
        let Some(f) = self.dpmi.frames.pop() else { return self.quit(255) };
        if let Some(at) = f.sim {
            for (k, g) in [DI, SI, BP, usize::MAX, BX, DX, CX, AX].into_iter().enumerate() {
                if g != usize::MAX { self.hw.ram_put(at + 4 * k as u32, 4, self.cpu.r[g]); }
            }
            self.hw.ram_put(at + 32, 2, self.cpu.flags);
            for (k, s) in [ES, DS, FS, GS].into_iter().enumerate() {
                self.hw.ram_put(at + 34 + 2 * k as u32, 2, self.cpu.seg[s].sel as u32);
            }
        }
        let flags = self.cpu.flags;
        self.cpu.protected = true;
        self.cpu.seg = f.seg;
        self.cpu.ip = f.ip;
        self.cpu.r[SP] = f.r[SP];
        if f.sim.is_some() {
            self.cpu.r = f.r;
            self.cpu.flags &= !CF;
        } else {
            self.cpu.flags = flags;
        }
        self.cpu.flags |= IF;
        self.reload();
    }

    /// Funzioni 0300h-0302h: esegue in modo reale con i registri dati nella struttura a ES:(E)DI.
    fn simulate(&mut self, f: u16) {
        let at = self.cpu.seg[ES].base.wrapping_add(self.offset(DI));
        let (n, words) = (self.cpu.r[BX] as u8, self.lo(CX) as u32);
        let from = self.cpu.seg[SS].base.wrapping_add(self.cpu.r[SP] & if self.cpu.seg[SS].big { u32::MAX } else { 0xffff });
        let args: Vec<u32> = (0..words.min(64)).map(|k| self.cpu.read(&mut self.hw, from + 2 * k, 2)).collect();
        self.to_real(Some(at));
        let mut get = |pc: &mut Pc, o: u32, size: u32| pc.cpu.read(&mut pc.hw, at + o, size);
        let (ss, sp) = (get(self, 48, 2) as u16, get(self, 46, 2));
        if ss != 0 || sp != 0 {
            let _ = self.cpu.load(&mut self.hw, SS, ss);
            self.cpu.r[SP] = sp;
        }
        for &a in args.iter().rev() { self.cpu.push(&mut self.hw, 2, a); }
        for (k, g) in [DI, SI, BP, usize::MAX, BX, DX, CX, AX].into_iter().enumerate() {
            if g != usize::MAX { self.cpu.r[g] = get(self, 4 * k as u32, 4); }
        }
        let flags = get(self, 32, 2);
        for (k, s) in [ES, DS, FS, GS].into_iter().enumerate() {
            let v = get(self, 34 + 2 * k as u32, 2) as u16;
            let _ = self.cpu.load(&mut self.hw, s, v);
        }
        let (ip, cs) = (get(self, 42, 2) as u16, get(self, 44, 2) as u16);
        self.cpu.flags = flags & 0x0cd5 | 2;
        self.real_code(ROM, BACK);
        if f == 0x300 {
            self.cpu.interrupt(&mut self.hw, n);
        } else {
            if f == 0x302 { self.cpu.push(&mut self.hw, 2, flags); }
            for v in [ROM, BACK] { self.cpu.push(&mut self.hw, 2, v as u32); }
            self.real_code(cs, ip);
        }
    }

    /// Un puntatore del programma: (E)DI o (E)SI secondo quant'è largo.
    fn offset(&self, r: usize) -> u32 { if self.dpmi.bits == 4 { self.cpu.r[r] } else { self.cpu.r[r] & 0xffff } }
    fn pair(&self, hi: usize, lo: usize) -> u32 { (self.cpu.r[hi] << 16) | self.cpu.r[lo] & 0xffff }
    fn set_pair(&mut self, hi: usize, lo: usize, v: u32) {
        self.set(hi, (v >> 16) as u16);
        self.set(lo, v as u16);
    }

    fn int31(&mut self) {
        let f = self.lo(AX);
        let (bx, cx, dx) = (self.lo(BX), self.lo(CX), self.lo(DX));
        let mut error = 0u16;
        let mut touched = false;
        // Le funzioni che vogliono un selettore in BX.
        if matches!(f, 1 | 6..=10 | 0x0b) && !self.valid(bx) {
            error = 0x8022;
        } else {
            match f {
                0x0000 => match self.alloc_desc(cx.max(1) as u32) { Some(s) => self.set(AX, s), None => error = 0x8011 },
                0x0001 => { let at = self.desc(bx); self.hw.ram[at..at + 8].fill(0); touched = true; }
                0x0002 => { let s = self.seg_desc(bx); self.set(AX, s); }
                0x0003 => self.set(AX, 8),
                0x0006 => { let b = self.base(bx); self.set_pair(CX, DX, b); }
                0x0007 => { self.set_base(bx, self.pair(CX, DX)); touched = true; }
                0x0008 => { self.set_limit(bx, self.pair(CX, DX)); touched = true; }
                0x0009 => {
                    let at = self.desc(bx);
                    self.hw.ram[at + 5] = cx as u8 | 0x10;
                    self.hw.ram[at + 6] = self.hw.ram[at + 6] & 0x0f | (cx >> 8) as u8 & 0xf0;
                    touched = true;
                }
                0x000a => {
                    match self.alloc_desc(1) {
                        Some(s) => {
                            let (from, to) = (self.desc(bx), self.desc(s));
                            self.hw.ram.copy_within(from..from + 8, to);
                            self.hw.ram[to + 5] = 0xf2;
                            self.set(AX, s);
                        }
                        None => error = 0x8011,
                    }
                }
                0x000b | 0x000c => {
                    let at = self.cpu.seg[ES].base.wrapping_add(self.offset(DI));
                    if f == 0x000c && (bx & 4 == 0 || bx as u32 >= LDT_N * 8) { error = 0x8022 } else {
                        let d = self.desc(bx) as u32;
                        let (from, to) = if f == 0x000b { (d, at) } else { (at, d) };
                        for i in 0..8 { let v = self.hw.read(from + i); self.hw.write(to + i, v); }
                        touched = true;
                    }
                }
                // Memoria del DOS.
                0x0100 => match self.dos_alloc(bx) {
                    Ok(seg) => {
                        let s = self.new_desc((seg as u32) << 4, (bx as u32 * 16).saturating_sub(1), 0xf2, false);
                        self.set(AX, seg);
                        self.set(DX, s);
                    }
                    Err(free) => { self.set(BX, free); error = 8 }
                },
                0x0101 => {
                    if self.valid(dx) {
                        let seg = (self.base(dx) >> 4) as u16;
                        self.dos_free(seg);
                        let at = self.desc(dx);
                        self.hw.ram[at..at + 8].fill(0);
                        touched = true;
                    } else {
                        error = 0x8022;
                    }
                }
                0x0102 => error = 8,
                0x0200 => {
                    let v = self.peek(cx_vector(bx), 4);
                    self.set_pair(CX, DX, v);
                }
                0x0201 => { let v = self.pair(CX, DX); self.poke(cx_vector(bx), 4, v); }
                0x0202 | 0x0204 => {
                    let list = if f == 0x0202 { &self.dpmi.exceptions } else { &self.dpmi.pm };
                    let (sel, off) = list.iter().find(|v| v.0 == bx as u8).map_or((self.dpmi.rom, (bx & 0xff) as u32 * 8), |v| (v.1, v.2));
                    self.set(CX, sel);
                    if self.dpmi.bits == 4 { self.cpu.r[DX] = off } else { self.set(DX, off as u16) }
                }
                0x0203 | 0x0205 => {
                    let (n, off) = (bx as u8, self.offset(DX));
                    let rom = self.dpmi.rom;
                    let list = if f == 0x0203 { &mut self.dpmi.exceptions } else { &mut self.dpmi.pm };
                    list.retain(|v| v.0 != n);
                    if cx != rom { list.push((n, cx, off)); }
                }
                0x0300..=0x0302 => {
                    self.cpu.flags &= !CF;
                    return self.simulate(f);
                }
                0x0303 => match self.alloc_desc(1) {
                    Some(stack) => {
                        self.set_base(stack, (STACKS as u32) << 4);
                        self.set_limit(stack, 0xffff);
                        let (es, di) = (self.cpu.seg[ES].sel, self.offset(DI));
                        // DS:(E)SI è la funzione: si leggono i registri, DS è un selettore.
                        self.dpmi.callback = Some((self.cpu.seg[DS].sel, self.offset(SI), es, di, stack));
                        self.set_pair(CX, DX, (ROM as u32) << 16 | CALLBACK as u32);
                    }
                    None => error = 0x8015,
                },
                0x0304 => {}
                0x0305 => {
                    self.set(AX, 0);
                    self.set_pair(BX, CX, (ROM as u32) << 16 | 0x930);
                    self.set(SI, self.dpmi.rom);
                    self.cpu.r[DI] = 0x930;
                }
                0x0400 => {
                    self.set(AX, 0x005a);
                    self.set(BX, if self.dpmi.bits == 4 { 5 } else { 4 });
                    self.set(CX, self.lo(CX) & 0xff00 | 3);
                    self.set(DX, 0x0870);
                }
                0x0500 => {
                    let at = self.cpu.seg[ES].base.wrapping_add(self.offset(DI));
                    let (big, all) = (self.gap_ext(u32::MAX).1, self.free_total());
                    for k in 0..12 { self.poke(at + 4 * k, 4, u32::MAX); }
                    for (k, v) in [big, big >> 12, big >> 12, all >> 12, all >> 12, all >> 12, all >> 12, all >> 12, 0].into_iter().enumerate() {
                        self.poke(at + 4 * k as u32, 4, v);
                    }
                }
                0x0501 => match self.take_ext(self.pair(BX, CX)) {
                    Some(at) => { self.set_pair(BX, CX, at); self.set_pair(SI, DI, at); }
                    None => error = 0x8013,
                },
                0x0502 => { let at = self.pair(SI, DI); if !self.free_ext(at) { error = 0x8023 } }
                0x0503 => match self.resize_ext(self.pair(SI, DI), self.pair(BX, CX)) {
                    Some(at) => { self.set_pair(BX, CX, at); self.set_pair(SI, DI, at); }
                    None => error = 0x8013,
                },
                0x0600..=0x0603 | 0x0701..=0x0703 => {}
                0x0604 => self.set_pair(BX, CX, 0x1000),
                // La memoria video tutta in fila e quella sotto il megabyte sono già a quell'indirizzo.
                0x0800 => if (0x10_0000..vga::LFB).contains(&self.pair(BX, CX)) { error = 0x8021 },
                0x0900..=0x0902 => {
                    let was = self.cpu.flags & IF != 0;
                    if f == 0x900 { self.cpu.flags &= !IF } else if f == 0x901 { self.cpu.flags |= IF }
                    self.set_al(was as u8);
                }
                // Il coprocessore c'è, ed è di un 486.
                0x0e00 => self.set(AX, 0x45),
                0x0e01 => {}
                _ => error = 0x8001,
            }
        }
        if touched { self.reload(); }
        self.cpu.flags &= !CF;
        if error != 0 {
            self.set(AX, error);
            self.cpu.flags |= CF;
        }
    }
}

/// L'indirizzo del vettore del modo reale.
fn cx_vector(n: u16) -> u32 { (n & 0xff) as u32 * 4 }
