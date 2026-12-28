//! Windows 3.1, il primo pezzo: il caricatore dei programmi NE e le funzioni di KERNEL, USER e GDI riscritte da noi
//! (numeri e argomenti dalla documentazione pubblica). Il programma gira in modo protetto a 16 bit; ogni funzione
//! importata è un tappo `HLT` in F000 a cui si risponde in Rust, e le finestre si disegnano su uno schermo 640×480.
//! C'è solo quello che serve a una finestra con testo, rettangoli, tasti, orologio e `MessageBox`: niente risorse,
//! menu, dialoghi, mouse o DLL. Alla prima funzione che manca il programma si ferma e la dice.
use crate::*;
use alloc::collections::VecDeque;

/// Dove stanno in F000 i tappi delle funzioni (uno per byte) e quello che riprende dopo un richiamo.
pub(crate) const API: u16 = 0xa000;
const NEXT: u16 = 0xafff;
const KERNEL: u8 = 0;
const USER: u8 = 1;
const GDI: u8 = 2;
const MODULES: [&str; 3] = ["KERNEL", "USER", "GDI"];
const FONT: &[u8; 4096] = include_bytes!("font.bin");
const TITLE: i32 = 20;

struct Window { class: usize, title: Vec<u8>, at: [i32; 4], shown: bool, invalid: bool, pen: u8, fill: u8 }
struct Class { name: Vec<u8>, proc: (u16, u16), back: u8 }

#[derive(Default)]
pub(crate) struct Win {
    imports: Vec<(u8, u16)>,
    /// Segmento dei tappi e segmento dei dati del programma.
    stubs: u16,
    data: u16,
    psp: u16,
    classes: Vec<Class>,
    windows: Vec<Option<Window>>,
    queue: VecDeque<[u32; 4]>,
    timers: Vec<(u16, u16, u64, u64)>,
    /// Dove tornare e cosa rendere quando finisce la funzione di finestra chiamata da noi.
    resume: Vec<(u16, u16, u16)>,
    /// Colori dei pennelli creati.
    brushes: Vec<u8>,
    quit: Option<u16>,
    box_drawn: bool,
}

/// Gli argomenti di ogni funzione, nell'ordine in cui si scrivono: `w` una parola, `l` due (anche un puntatore).
fn signature(module: u8, n: u16) -> Option<&'static str> {
    Some(match (module, n) {
        (KERNEL, 3 | 91 | 102) => "",
        (KERNEL, 23 | 24 | 30) => "w",
        (KERNEL, 47) => "l",
        (KERNEL, 51) => "lw",
        (USER, 5 | 6 | 53 | 124) => "w",
        (USER, 42) => "ww",
        (USER, 1) => "wllw",
        (USER, 10) => "wwwl",
        (USER, 12) => "ww",
        (USER, 33 | 39 | 40) => "wl",
        (USER, 41) => "lllwwwwwwwl",
        (USER, 57 | 113 | 114) => "l",
        (USER, 107) => "wwwl",
        (USER, 108) => "lwww",
        (USER, 125) => "wlw",
        (USER, 173 | 174) => "wl",
        (GDI, 2 | 45) => "ww",
        (GDI, 9) => "wl",
        (GDI, 27) => "wwwww",
        (GDI, 33) => "wwwlw",
        (GDI, 66) => "l",
        (GDI, 69 | 87) => "w",
        _ => return None,
    })
}

/// Il colore tra i 16 di base più vicino a un `COLORREF` (0x00BBGGRR).
fn colour(c: u32) -> u8 {
    let (r, g, b) = ((c & 255) as i32, (c >> 8 & 255) as i32, (c >> 16 & 255) as i32);
    (0..16u8).min_by_key(|&i| {
        let v = vga::BASE[i as usize].map(|v| v as i32 * 255 / 63);
        (v[0] - r).pow(2) + (v[1] - g).pow(2) + (v[2] - b).pow(2)
    }).unwrap_or(0)
}

impl Pc {
    /// Carica un programma NE e lo prepara a partire.
    pub(crate) fn start_ne(&mut self, image: &[u8], ne: usize) -> Result<(), &'static str> {
        const BAD: &str = "programma Windows rovinato";
        let byte = |i: usize| image.get(i).copied().ok_or(BAD);
        let word = |i: usize| Ok::<u16, &str>(u16::from_le_bytes([byte(i)?, byte(i + 1)?]));
        let count = word(ne + 0x1c)? as usize;
        let table = ne + word(ne + 0x22)? as usize;
        let shift = word(ne + 0x32)?.min(15);
        let auto = word(ne + 0x0e)? as usize;
        if self.hw.ram.len() <= 0x12_0000 { self.extended(4 << 20); }
        self.cpu = Cpu::default();
        self.win = Win::default();
        self.open_ldt();
        // PSP e riga di comando vuota.
        let psp = self.dos_alloc(16).map_err(|_| "memoria insufficiente")?;
        let at = (psp as usize) << 4;
        self.hw.ram[at..at + 256].fill(0);
        self.hw.ram[at..at + 2].copy_from_slice(&[0xcd, 0x20]);
        self.hw.ram[at + 0x81] = 13;
        self.win.psp = self.new_desc(at as u32, 0xff, 0xf2, false);
        self.win.stubs = self.new_desc(0xf0000, 0xffff, 0xfa, false);
        self.hw.ram[0xf0000 + API as usize..0xf0000 + NEXT as usize + 1].fill(0xf4);

        // I segmenti, ognuno col suo selettore.
        let mut segs = Vec::new();
        for n in 0..count.min(250) {
            let e = table + n * 8;
            let (sector, len, flags, min) = (word(e)? as usize, word(e + 2)? as usize, word(e + 4)?, word(e + 6)? as usize);
            let len = if len == 0 && sector != 0 { 0x10000 } else { len };
            let mut size = len.max(if min == 0 { 0x10000 } else { min });
            if n + 1 == auto { size = (size + word(ne + 0x10)? as usize + word(ne + 0x12)? as usize).min(0x10000); }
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
        // Il nome del modulo importato numero `n`.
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

        self.win.data = sel(auto)?;
        let (code, ip) = (sel(word(ne + 0x16)? as usize)?, word(ne + 0x14)?);
        let (ss, mut sp) = (word(ne + 0x1a)? as usize, word(ne + 0x18)?);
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
        self.hw.vga.set_vesa(0x101, true);
        self.fill([0, 0, 640, 480], 3);
        self.state = State::Running;
        Ok(())
    }

    /// Indirizzo lineare di un puntatore lontano del programma.
    fn far(&mut self, p: u32) -> u32 {
        let sel = (p >> 16) as u16;
        self.base_of(sel).wrapping_add(p & 0xffff)
    }
    fn string(&mut self, p: u32) -> Vec<u8> {
        if p >> 16 == 0 { return Vec::new(); }
        let at = self.far(p);
        (0..255).map(|i| self.hw.read(at + i)).take_while(|&c| c != 0).collect()
    }

    fn fill(&mut self, [x, y, w, h]: [i32; 4], c: u8) {
        for row in y.max(0)..(y + h).min(480) {
            let (a, b) = (x.clamp(0, 640), (x + w).clamp(0, 640));
            if let Some(line) = self.hw.vga.svga.mem.get_mut((row * 640 + a) as usize..(row * 640 + b) as usize) { line.fill(c); }
        }
    }
    fn print(&mut self, x: i32, y: i32, s: &[u8], c: u8) {
        for (k, &ch) in s.iter().enumerate() {
            for row in 0..16 {
                for col in 0..8 {
                    if FONT[ch as usize * 16 + row] >> (7 - col) & 1 != 0 { self.fill([x + k as i32 * 8 + col, y + row as i32, 1, 1], c); }
                }
            }
        }
    }
    fn frame_window(&mut self, [x, y, w, h]: [i32; 4], title: &[u8]) {
        self.fill([x - 1, y - TITLE - 1, w + 2, h + TITLE + 2], 0);
        self.fill([x, y - TITLE, w, TITLE - 1], 1);
        self.print(x + (w - title.len() as i32 * 8) / 2, y - TITLE + 2, title, 15);
    }
    /// La finestra sparisce e le si manda `WM_DESTROY` (dalla coda, non subito come farebbe Windows).
    fn destroy(&mut self, hwnd: u16) {
        let Some(w) = self.window(hwnd) else { return };
        w.shown = false;
        self.win.timers.retain(|t| t.0 != hwnd);
        self.win.queue.push_back([hwnd as u32, 2, 0, 0]);
        self.fill([0, 0, 640, 480], 3);
        for w in self.win.windows.iter_mut().flatten() { w.invalid = true; }
    }
    /// L'area di disegno di una finestra.
    fn area(&self, hwnd: u16) -> Option<[i32; 4]> {
        self.win.windows.get((hwnd as usize).wrapping_sub(1))?.as_ref().map(|w| w.at)
    }
    fn window(&mut self, hwnd: u16) -> Option<&mut Window> {
        self.win.windows.get_mut((hwnd as usize).wrapping_sub(1))?.as_mut()
    }

    /// Chiama la funzione di finestra, che tornerà a `back`.
    fn call_window(&mut self, hwnd: u16, msg: u16, wp: u16, lp: u32, back: (u16, u16)) {
        let Some(class) = self.window(hwnd).map(|w| w.class) else { return self.jump(back) };
        let proc = self.win.classes[class].proc;
        for v in [hwnd, msg, wp, (lp >> 16) as u16, lp as u16, back.0, back.1] { self.cpu.push(&mut self.hw, 2, v as u32); }
        let data = self.win.data;
        let _ = self.cpu.load(&mut self.hw, DS, data);
        self.set(AX, data);
        self.jump(proc);
    }
    fn jump(&mut self, (cs, ip): (u16, u16)) {
        let _ = self.cpu.load(&mut self.hw, CS, cs);
        self.cpu.ip = ip as u32;
    }

    /// Il prossimo messaggio, o niente se si deve aspettare.
    fn next_message(&mut self) -> Option<[u32; 4]> {
        if let Some(code) = self.win.quit { return Some([0, 0x12, code as u32, 0]); }
        if let Some(m) = self.win.queue.pop_front() { return Some(m); }
        let focus = self.win.windows.iter().rposition(|w| w.as_ref().is_some_and(|w| w.shown)).map_or(0, |i| i as u32 + 1);
        if let Some(k) = self.typed() {
            self.untype();
            let (scan, ch) = ((k >> 8) as u8, k as u8);
            let vk = match scan {
                0x4b => 0x25,
                0x48 => 0x26,
                0x4d => 0x27,
                0x50 => 0x28,
                _ => ch.to_ascii_uppercase(),
            };
            if ch != 0 { self.win.queue.push_back([focus, 0x102, ch as u32, 1]); }
            return Some([focus, 0x100, vk as u32, 1]);
        }
        let now = self.hw.time;
        if let Some(t) = self.win.timers.iter_mut().find(|t| t.3 <= now) {
            t.3 = now + t.2;
            return Some([t.0 as u32, 0x113, t.1 as u32, 0]);
        }
        let dirty = self.win.windows.iter().position(|w| w.as_ref().is_some_and(|w| w.shown && w.invalid))?;
        Some([dirty as u32 + 1, 0x0f, 0, 0])
    }

    /// Risponde a un tappo di Windows. Falso: si aspetta.
    pub(crate) fn win16(&mut self, at: u16) -> bool {
        if at == NEXT {
            let Some((cs, ip, ax)) = self.win.resume.pop() else { self.quit(255); return true };
            self.set(AX, ax);
            self.jump((cs, ip));
            return true;
        }
        let Some(&(module, n)) = self.win.imports.get((at - API) as usize) else { self.quit(255); return true };
        let Some(sig) = signature(module, n) else {
            let name = alloc::format!("Manca {}.{n}", MODULES[module as usize]);
            self.hw.vga.set_mode(3, true);
            self.cursor(0, 0);
            for c in name.bytes() { self.teletype(c); }
            self.quit(250);
            return true;
        };
        // Gli argomenti: l'ultimo scritto è in cima alla pila, dopo l'indirizzo di ritorno.
        let sp = self.cpu.seg[SS].base + (self.cpu.r[SP] & 0xffff);
        let mut a = alloc::vec![0u32; sig.len()];
        let mut off = 4;
        for (i, c) in sig.bytes().enumerate().rev() {
            let size = if c == b'l' { 4 } else { 2 };
            a[i] = self.peek(sp + off, size);
            off += size;
        }
        let w = |i: usize| a.get(i).map_or(0, |&v| v as u16);
        // `GetMessage` e `MessageBox` aspettano restando sul tappo, con gli argomenti al loro posto.
        let message = match (module, n) {
            (USER, 108) => match self.next_message() { Some(m) => Some(m), None => return false },
            (USER, 1) => {
                if !self.win.box_drawn {
                    let (text, title) = (self.string(a[1]), self.string(a[2]));
                    let width = (text.len().max(title.len()) as i32 * 8 + 32).clamp(200, 600);
                    let r = [(640 - width) / 2, 200, width, 90];
                    self.frame_window(r, &title);
                    self.fill(r, 7);
                    self.print(r[0] + 16, r[1] + 20, &text, 0);
                    self.print(320 - 16, r[1] + 60, b"[OK]", 0);
                    self.win.box_drawn = true;
                }
                let Some(k) = self.typed() else { return false };
                self.untype();
                if !matches!(k as u8, 13 | 27 | b' ') { return false; }
                self.win.box_drawn = false;
                for win in self.win.windows.iter_mut().flatten() { win.invalid = true; }
                None
            }
            _ => None,
        };
        let back = {
            let ip = self.cpu.pop(&mut self.hw, 2) as u16;
            (self.cpu.pop(&mut self.hw, 2) as u16, ip)
        };
        self.cpu.r[SP] = (self.cpu.r[SP] + off - 4) & 0xffff;
        self.jump(back);

        let mut ret = 1u32;
        match (module, n) {
            (KERNEL, 3) => ret = 0x0500_0a03,
            (KERNEL, 23 | 24) => ret = w(0) as u32,
            (KERNEL, 47) => ret = self.win.data as u32,
            (KERNEL, 51) => ret = a[0],
            // InitTask: PSP, riga di comando, limite della pila, come mostrarsi, istanza.
            (KERNEL, 91) => {
                let (psp, data) = (self.win.psp, self.win.data);
                let _ = self.cpu.load(&mut self.hw, ES, psp);
                for (r, v) in [(AX, psp), (BX, 0x81), (CX, 0x100), (DX, 1), (SI, 0), (DI, data)] { self.set(r, v); }
                return true;
            }
            // DOS3Call: come INT 21h; per ora solo la fine del programma.
            (KERNEL, 102) => {
                if self.ah() == 0x4c { let code = self.al(); self.quit(code); }
                return true;
            }
            (USER, 1) => {}
            (USER, 6) => self.win.quit = Some(w(0)),
            (USER, 10) => {
                self.win.timers.retain(|t| (t.0, t.1) != (w(0), w(1)));
                let every = (w(2) as u64).max(55) * 1000;
                self.win.timers.push((w(0), w(1), every, self.hw.time + every));
                ret = w(1) as u32;
            }
            (USER, 12) => self.win.timers.retain(|t| (t.0, t.1) != (w(0), w(1))),
            (USER, 33) => {
                let at = self.far(a[1]);
                let r = self.area(w(0)).unwrap_or([0; 4]);
                for (k, v) in [0, 0, r[2], r[3]].into_iter().enumerate() { self.poke(at + 2 * k as u32, 2, v as u32); }
            }
            // BeginPaint: il fondo della classe, e il contesto di disegno è la finestra stessa.
            (USER, 39) => {
                let at = self.far(a[1]);
                for k in 0..32 { self.poke(at + k, 1, 0); }
                self.poke(at, 2, w(0) as u32);
                if let Some(win) = self.window(w(0)) {
                    win.invalid = false;
                    (win.pen, win.fill) = (0, 15);
                    let (r, class) = (win.at, win.class);
                    let back = self.win.classes[class].back;
                    self.fill(r, back);
                    for (k, v) in [0, 0, r[2], r[3]].into_iter().enumerate() { self.poke(at + 4 + 2 * k as u32, 2, v as u32); }
                }
                ret = w(0) as u32;
            }
            (USER, 40) => {}
            (USER, 41) => {
                let name = self.string(a[0]);
                let title = self.string(a[1]);
                match self.win.classes.iter().position(|c| c.name == name) {
                    Some(class) => {
                        // CW_USEDEFAULT è 0x8000.
                        let pick = |v: u16, d: i32| if v == 0x8000 { d } else { v as i16 as i32 };
                        let (x, y) = (pick(w(3), 60), pick(w(4), 60).max(TITLE + 1));
                        let at = [x, y, pick(w(5), 400).clamp(1, 640), pick(w(6), 300).clamp(1, 480)];
                        self.win.windows.push(Some(Window { class, title, at, shown: false, invalid: true, pen: 0, fill: 15 }));
                        let hwnd = self.win.windows.len() as u16;
                        self.win.resume.push((back.0, back.1, hwnd));
                        let stubs = self.win.stubs;
                        // WM_CREATE.
                        self.call_window(hwnd, 1, 0, 0, (stubs, NEXT));
                        return true;
                    }
                    None => ret = 0,
                }
            }
            (USER, 42) => {
                let show = w(1) != 0;
                let Some(win) = self.window(w(0)) else { return true };
                (win.shown, win.invalid) = (show, show);
                let (r, title) = (win.at, win.title.clone());
                if show { self.frame_window(r, &title); }
            }
            (USER, 53) => self.destroy(w(0)),
            (USER, 57) => {
                let at = self.far(a[0]);
                let proc = self.peek(at + 2, 4);
                let brush = self.peek(at + 16, 2) as u16;
                let name = self.peek(at + 22, 4);
                let name = self.string(name);
                let back = self.brush(brush);
                self.win.classes.push(Class { name, proc: ((proc >> 16) as u16, proc as u16), back });
            }
            // DefWindowProc: la chiusura distrugge la finestra.
            (USER, 107) => {
                ret = 0;
                if w(1) == 0x10 { self.destroy(w(0)); }
            }
            (USER, 108) => {
                let m = message.unwrap_or_default();
                let at = self.far(a[0]);
                for (k, size, v) in [(0, 2, m[0]), (2, 2, m[1]), (4, 2, m[2]), (6, 4, m[3]), (10, 4, (self.hw.time / 1000) as u32), (14, 4, 0)] {
                    self.poke(at + k, size, v);
                }
                ret = (m[1] != 0x12) as u32;
            }
            (USER, 113) => ret = 0,
            (USER, 114) => {
                let at = self.far(a[0]);
                let (hwnd, msg, wp, lp) = (self.peek(at, 2) as u16, self.peek(at + 2, 2) as u16, self.peek(at + 4, 2) as u16, self.peek(at + 6, 4));
                self.call_window(hwnd, msg, wp, lp, back);
                return true;
            }
            (USER, 124) => {
                if self.window(w(0)).is_some_and(|win| win.shown && win.invalid) {
                    self.win.resume.push((back.0, back.1, 1));
                    let stubs = self.win.stubs;
                    self.call_window(w(0), 0x0f, 0, 0, (stubs, NEXT));
                    return true;
                }
            }
            (USER, 125) => if let Some(win) = self.window(w(0)) { win.invalid = true },
            (GDI, 9) => {
                let c = colour(a[1]);
                if let Some(win) = self.window(w(0)) { win.pen = c; }
                ret = 0;
            }
            (GDI, 27) => if let Some(r) = self.area(w(0)) {
                let [l, t, right, bottom] = [1, 2, 3, 4].map(|i| w(i) as i16 as i32);
                let fill = self.window(w(0)).map_or(15, |win| win.fill);
                // Dentro l'area della finestra.
                let cut = |x: i32, y: i32, dx: i32, dy: i32| {
                    let (x0, y0) = (x.max(0), y.max(0));
                    [r[0] + x0, r[1] + y0, ((x + dx).min(r[2]) - x0).max(0), ((y + dy).min(r[3]) - y0).max(0)]
                };
                self.fill(cut(l, t, right - l, bottom - t), 0);
                self.fill(cut(l + 1, t + 1, right - l - 2, bottom - t - 2), fill);
            },
            (GDI, 33) => if let Some(r) = self.area(w(0)) {
                let (x, y) = (w(1) as i16 as i32, w(2) as i16 as i32);
                let at = self.far(a[3]);
                let fit = ((r[2] - x) / 8).max(0) as u32;
                let text: Vec<u8> = (0..(w(4) as u32).min(fit)).map(|i| self.hw.read(at + i)).collect();
                if (0..=r[3] - 16).contains(&y) && x >= 0 {
                    let c = self.window(w(0)).map_or(0, |win| win.pen);
                    self.print(r[0] + x, r[1] + y, &text, c);
                }
            },
            // Pennelli: quelli di serie sono 0x100 + numero, quelli creati 0x200 + posto.
            (GDI, 45) => {
                let c = self.brush(w(1));
                if let Some(win) = self.window(w(0)) { win.fill = c; }
            }
            (GDI, 66) => {
                let c = colour(a[0]);
                let i = self.win.brushes.iter().position(|&x| x == c).unwrap_or(self.win.brushes.len());
                if i == self.win.brushes.len() { self.win.brushes.push(c); }
                ret = 0x200 + i as u32;
            }
            (GDI, 87) => ret = 0x100 + w(0) as u32,
            _ => {}
        }
        self.set(AX, ret as u16);
        self.set(DX, (ret >> 16) as u16);
        true
    }

    /// Il colore di un pennello (o di `COLOR_WINDOW + 1` e simili nelle classi).
    fn brush(&self, h: u16) -> u8 {
        match h {
            // WHITE, LTGRAY, GRAY, DKGRAY, BLACK.
            0x100 => 15,
            0x101 => 7,
            0x102 | 0x103 => 8,
            0x104 => 0,
            h if h >= 0x200 => self.win.brushes.get((h - 0x200) as usize).copied().unwrap_or(15),
            _ => 15,
        }
    }
}
