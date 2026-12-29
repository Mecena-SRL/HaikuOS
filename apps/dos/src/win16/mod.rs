//! Windows 3.1: il caricatore dei programmi NE e le funzioni di KERNEL, USER e GDI riscritte da noi (numeri e
//! argomenti dalla documentazione pubblica). Il programma gira in modo protetto a 16 bit; ogni funzione importata è
//! un tappo `HLT` in F000 a cui si risponde in Rust. Le finestre si tengono ognuna il suo disegno e si compongono su
//! uno schermo 640×480 a 256 colori (RGB 3-3-2, così AND e OR dei bit fanno quello che i programmi si aspettano).
//! Alla prima funzione che manca il programma si ferma e la dice.
mod dde;
mod files;
mod gdi;
mod kernel;
mod load;
mod res;
mod setup;
mod ui;
mod user;

use crate::*;
use alloc::collections::VecDeque;
use alloc::string::String;
pub use dde::Shortcut;
pub(crate) use gdi::{Dc, Obj, Surf};
pub(crate) use user::{Class, Window};

/// Dove stanno in F000 i tappi delle funzioni (uno per byte) e quello che riprende dopo un richiamo.
pub(crate) const API: u16 = 0xa000;
const NEXT: u16 = 0xafff;
const KERNEL: u8 = 0;
const USER: u8 = 1;
const GDI: u8 = 2;
/// Dal quarto in poi i moduli ci sono solo di nome: rispondono zero.
const MODULES: [&str; 13] = ["KERNEL", "USER", "GDI", "KEYBOARD", "SOUND", "COMMDLG", "DDEML", "SHELL", "MMSYSTEM", "VER",
    "LZEXPAND", "TOOLHELP", "WIN87EM"];

/// Un passo in coda da fare nel programma prima di tornare a chi ha chiamato.
pub(crate) enum Step {
    Msg([u32; 4]),
    /// Funzione del programma e argomenti, parole nell'ordine in cui si scrivono.
    Call((u16, u16), Vec<u16>),
    /// La finestra se ne va davvero (dopo il suo `WM_DESTROY`).
    Free(u16),
    /// L'aggancio `WH_CALLWNDPROC`: finestra, messaggio e lParam.
    Hook(u16, u16, u32),
    /// Avvia una libreria: ingresso, maniglia, dati e mucchio.
    Init((u16, u16), u16, u16, u16),
    /// Rimette DS, ES, SI, DI, CX com'erano.
    Regs([u16; 2], [u32; 3]),
}

struct Cont {
    back: (u16, u16),
    /// Cosa rendere; niente: quello che ha reso l'ultimo richiamo.
    ret: Option<u32>,
    todo: VecDeque<Step>,
    /// Quello che ha reso l'ultimo passo.
    last: u32,
}

#[derive(Default)]
pub(crate) struct Win {
    imports: Vec<(u8, u16)>,
    /// Segmento dei tappi, dei dati del programma e il PSP.
    stubs: u16,
    data: u16,
    psp: u16,
    env: u16,
    /// Il programma è il primo, poi le librerie.
    modules: Vec<load::Module>,
    /// Librerie da avviare: ingresso, maniglia, dati, mucchio.
    inits: Vec<((u16, u16), u16, u16, u16)>,
    res: Vec<res::Res>,
    /// Di quale modulo si stanno cercando le risorse.
    inst: u16,
    /// Pezzi presi nei mucchi locali: (segmento, inizio, lunghezza).
    locals: Vec<(u16, u16, u16)>,
    /// Blocchi globali: selettore, inizio, byte.
    globals: Vec<(u16, u32, u32)>,
    classes: Vec<Class>,
    windows: Vec<Option<Window>>,
    /// Le finestre di primo livello, dalla più sotto alla più sopra.
    order: Vec<u16>,
    queue: VecDeque<[u32; 4]>,
    /// DDE: atomi, dati preparati e gruppo del Program Manager in uso.
    /// L'aggancio `WH_CALLWNDPROC` (MFC ci lega le finestre ai suoi oggetti).
    hook: Option<(u16, u16)>,
    atoms: Vec<String>,
    dde_data: Vec<Vec<u8>>,
    group: String,
    timers: Vec<(u16, u16, u64, u64, u32)>,
    cont: Vec<Cont>,
    objs: Vec<Option<Obj>>,
    dcs: Vec<Option<Dc>>,
    menus: Vec<ui::Menu>,
    modals: Vec<ui::Modal>,
    /// Menu a tendina aperto.
    open: Option<ui::Popup>,
    capture: u16,
    focus: u16,
    /// Mouse sullo schermo e se il tasto è giù.
    at: (i32, i32),
    down: bool,
    /// Si aspetta la fine di un suono.
    playing: bool,
    quit: Option<u16>,
    /// Lo schermo va ricomposto.
    pub(crate) dirty: bool,
}

impl Win {
    pub(crate) fn path_empty(&self) -> bool { self.modules.is_empty() }
}

/// Gli argomenti di ogni funzione nell'ordine in cui si scrivono: `w` una parola, `l` due (anche un puntatore).
fn signature(module: u8, n: u16) -> Option<&'static str> {
    let table: &[(u16, &str)] = match module {
        KERNEL => &[(1, "w"), (3, ""), (5, "ww"), (6, "www"), (8, "w"), (9, "w"), (10, "w"), (36, ""), (55, "l"), (56, "lw"),
            (63, "w"), (137, "wl"), (353, "llw"), (7, "w"), (15, "wl"), (16, "wlw"), (17, "w"), (18, "w"), (19, "w"), (20, "w"),
            (21, "w"), (23, "w"), (24, "w"), (30, "w"), (47, "l"), (48, "w"), (49, "wlw"), (50, "wl"), (95, "l"), (96, "w"), (51, "lw"), (52, "l"), (91, ""),
            (57, "llw"), (58, "llllw"), (59, "lll"), (74, "llw"), (81, "w"), (82, "wlw"), (83, "lw"), (84, "wlw"), (85, "lw"),
            (86, "wlw"), (88, "ll"), (89, "ll"), (90, "l"), (97, "wlwl"), (102, ""), (107, "w"), (127, "llwl"), (128, "llllwl"),
            (129, "llll"), (131, ""), (132, ""), (134, "lw"), (135, "lw"), (136, "w"), (166, "lw"), (207, "w"), (349, "wll"),
            (350, "wll")],
        USER => &[(7, "lw"), (28, "wl"), (29, "wl"), (32, "wl"), (46, "w"), (67, "w"), (72, "lwwww"), (93, "wwlw"),
            (101, "wwwwl"), (119, ""), (120, ""), (121, "wl"), (122, "lwwwl"), (150, "wl"), (152, "w"), (159, "ww"),
            (177, "wl"), (178, "wwl"), (180, "w"), (218, "wwwl"), (219, "wlwl"), (232, "wwwwwww"), (234, "wl"),
            (235, "wwll"), (243, ""), (250, "www"), (263, "w"), (264, "ww"), (404, "wll"), (433, "w"), (434, "w"),
            (452, "llllwwwwwwwl"), (471, "ll"), (104, "w"), (291, "wlww"), (292, "l"), (293, "lwwl"), (1, "wllw"), (5, "w"), (6, "w"), (10, "wwwl"), (12, "ww"), (13, ""), (18, "w"), (19, ""), (22, "w"),
            (33, "wl"), (34, "ww"), (37, "wl"), (39, "wl"), (40, "wl"), (41, "lllwwwwwwwl"), (42, "ww"), (53, "w"),
            (57, "l"), (62, "wwww"), (64, "wwwww"), (65, "wwll"), (66, "w"), (68, "ww"), (76, "ll"), (79, "lll"),
            (81, "wlw"), (82, "wl"), (84, "wwww"), (85, "wlwlw"), (87, "wlwl"), (88, "ww"), (89, "wlwl"), (90, "wl"),
            (91, "ww"), (92, "wwl"), (94, "wwww"), (95, "wwlw"), (96, "wwww"), (97, "www"), (107, "wwwl"),
            (108, "lwww"), (109, "lwwww"), (110, "wwwl"), (111, "wwwl"), (113, "l"), (114, "l"), (124, "w"), (125, "wlw"),
            (133, "ww"), (135, "ww"), (136, "wwl"), (151, ""), (154, "www"), (155, "www"), (157, "w"), (173, "wl"),
            (174, "wl"), (175, "wl"), (179, "w"), (239, "wlwll"), (262, "ww"), (268, "l"), (269, "w"), (270, "l"), (271, "wlw"), (282, "www"), (283, "w"),
            (411, "wwwl"), (414, "wwwwl"), (420, "")],
        GDI => &[(56, "wwwwwwwwwwwwwl"), (58, "wl"), (60, "w"), (346, "ww"), (351, "wwwwllwl"), (440, "wwwwllw"), (1, "wl"), (2, "ww"), (3, "ww"), (4, "ww"), (9, "wl"), (19, "www"), (20, "www"), (27, "wwwww"), (48, "wwwwl"),
            (29, "wwwwwl"), (33, "wwwlw"), (34, "wwwwwwwwl"), (35, "wwwwwwwwwwl"), (45, "ww"), (49, "l"),
            (51, "www"), (52, "w"), (57, "l"), (61, "wwl"), (66, "l"), (67, "wlw"), (68, "w"), (69, "w"), (80, "ww"),
            (81, "w"), (82, "wwl"), (83, "www"), (87, "w"), (91, "wlw"), (93, "wl"), (100, "wwwwll"), (153, "llll"),
            (360, "l"), (442, "wllllw"), (471, "wlwl"), (483, "wwwl")],
        // Suono dell'altoparlantino, tastiera e finestre comuni: per ora non fanno niente.
        4 => &[(1, ""), (2, ""), (3, "ww"), (4, "wwww"), (5, "wwwww"), (8, "ww"), (9, ""), (10, "")],
        3 => &[(5, "ll"), (6, "ll"), (132, "")],
        9 => &[(6, "ll"), (7, "llll"), (11, "llll")],
        11 => &[(65, "lw"), (73, "wlw"), (74, "w")],
        6 => &[(2, "llll"), (3, "l"), (7, "llll"), (8, "l"), (11, "llllwwll"), (14, "lllllww"), (19, "l"), (20, "l"),
            (21, "llw"), (22, "ll"), (27, "llww")],
        // MMSYSTEM: sndPlaySound e il dispositivo dei campioni.
        8 => &[(2, "lw"), (201, ""), (401, ""), (404, "lwllll")],
        _ => &[(1, "l"), (2, "l")],
    };
    table.iter().find(|e| e.0 == n).map(|e| e.1)
}

/// Gli argomenti di una funzione: parole e doppie parole come sono arrivate.
pub(crate) struct Args(Vec<u32>);
impl Args {
    pub fn w(&self, i: usize) -> u16 { self.0.get(i).map_or(0, |&v| v as u16) }
    /// Parola col segno.
    pub fn s(&self, i: usize) -> i32 { self.w(i) as i16 as i32 }
    pub fn l(&self, i: usize) -> u32 { self.0.get(i).copied().unwrap_or(0) }
}

/// Cosa fare dopo una funzione.
pub(crate) enum Out {
    /// Torna al programma con questo in DX:AX.
    Ret(u32),
    /// Fai questi passi nel programma, poi torna con il valore dato.
    Do(Vec<Step>, Option<u32>),
    /// La funzione resta aperta: fai i passi e richiamala.
    Again(Vec<Step>),
    /// Non c'è niente da fare: si aspetta.
    Wait,
    /// I registri sono già a posto.
    Done,
}

impl Pc {
    /// Indirizzo lineare di un puntatore lontano del programma.
    pub(crate) fn far(&mut self, p: u32) -> u32 { self.base_of((p >> 16) as u16).wrapping_add(p & 0xffff) }
    pub(crate) fn string(&mut self, p: u32) -> Vec<u8> {
        if p >> 16 == 0 { return Vec::new(); }
        let at = self.far(p);
        (0..512).map(|i| self.hw.read(at + i)).take_while(|&c| c != 0).collect()
    }
    /// Scrive una stringa con lo zero, tagliata a `max` byte; rende quanti caratteri.
    pub(crate) fn put_string(&mut self, p: u32, s: &[u8], max: usize) -> u32 {
        if p >> 16 == 0 || max == 0 { return 0; }
        let (at, n) = (self.far(p), s.len().min(max - 1));
        for (i, &c) in s[..n].iter().chain(&[0]).enumerate() { self.poke(at + i as u32, 1, c as u32); }
        n as u32
    }
    /// Un `RECT` a 16 bit: sinistra, alto, destra, basso.
    pub(crate) fn rect(&mut self, p: u32) -> [i32; 4] {
        let at = self.far(p);
        core::array::from_fn(|i| self.peek(at + 2 * i as u32, 2) as i16 as i32)
    }
    pub(crate) fn put_words(&mut self, p: u32, words: &[i32]) {
        let at = self.far(p);
        for (i, &v) in words.iter().enumerate() { self.poke(at + 2 * i as u32, 2, v as u32); }
    }

    pub(crate) fn save_regs(&self) -> Step {
        Step::Regs([self.cpu.seg[DS].sel, self.cpu.seg[ES].sel], [self.cpu.r[SI], self.cpu.r[DI], self.cpu.r[CX]])
    }
    /// I passi che l'aggancio vuole prima di un messaggio.
    pub(crate) fn hooked(&self, hwnd: u16, m: u16, lp: u32) -> Vec<Step> {
        self.win.hook.map(|_| Step::Hook(hwnd, m, lp)).into_iter().collect()
    }
    fn jump(&mut self, (cs, ip): (u16, u16)) {
        let _ = self.cpu.load(&mut self.hw, CS, cs);
        self.cpu.ip = ip as u32;
    }
    /// Chiama una funzione del programma che tornerà a NEXT.
    pub(crate) fn call(&mut self, proc: (u16, u16), words: &[u16]) {
        for &v in words.iter().chain(&[self.win.stubs, NEXT]) { self.cpu.push(&mut self.hw, 2, v as u32); }
        let data = self.win.data;
        let _ = self.cpu.load(&mut self.hw, DS, data);
        self.set(AX, data);
        self.jump(proc);
    }
    /// Va avanti coi passi in coda finché uno chiama il programma o sono finiti.
    fn advance(&mut self) {
        loop {
            let Some(step) = self.win.cont.last_mut().and_then(|c| c.todo.pop_front()) else { break };
            match step {
                Step::Call(proc, words) => return self.call(proc, &words),
                Step::Free(hwnd) => self.free_window(hwnd),
                Step::Hook(hwnd, m, lp) => if let Some(proc) = self.win.hook {
                    // Il `CWPSTRUCT` sta nel PSP, al posto della riga di comando.
                    let at = self.base_of(self.win.psp) + 0x90;
                    for (k, v) in [(0, lp & 0xffff), (2, lp >> 16), (4, 0), (6, m as u32), (8, hwnd as u32)] { self.poke(at + k, 2, v); }
                    return self.call(proc, &[0, 1, self.win.psp, 0x90]);
                }
                Step::Init(entry, handle, data, heap) => {
                    let back = self.save_regs();
                    if let Some(c) = self.win.cont.last_mut() { c.todo.push_front(back); }
                    self.cpu.r[DI] = handle as u32;
                    self.cpu.r[CX] = heap as u32;
                    self.cpu.r[SI] = 0;
                    let _ = self.cpu.load(&mut self.hw, ES, 0);
                    let _ = self.cpu.load(&mut self.hw, DS, data);
                    for v in [self.win.stubs, NEXT] { self.cpu.push(&mut self.hw, 2, v as u32); }
                    self.set(AX, data);
                    return self.jump(entry);
                }
                Step::Regs([ds, es], [si, di, cx]) => {
                    (self.cpu.r[SI], self.cpu.r[DI], self.cpu.r[CX]) = (si, di, cx);
                    let _ = self.cpu.load(&mut self.hw, DS, ds);
                    let _ = self.cpu.load(&mut self.hw, ES, es);
                }
                Step::Msg(m) => if let Some(last) = self.deliver(m) {
                    if let Some(c) = self.win.cont.last_mut() { c.last = last; }
                } else { return },
            }
        }
        let Some(c) = self.win.cont.pop() else { return self.quit(255) };
        let v = c.ret.unwrap_or(c.last);
        self.set(AX, v as u16);
        self.set(DX, (v >> 16) as u16);
        self.jump(c.back);
    }

    /// Risponde a un tappo di Windows. Falso: si aspetta.
    pub(crate) fn win16(&mut self, at: u16) -> bool {
        if at == NEXT {
            let last = self.cpu.r[AX] as u16 as u32 | (self.cpu.r[DX] as u16 as u32) << 16;
            if let Some(c) = self.win.cont.last_mut() { c.last = last; }
            self.advance();
            return true;
        }
        let Some(&(module, n)) = self.win.imports.get((at - API) as usize) else { self.quit(255); return true };
        let Some(sig) = signature(module, n) else {
            let name = alloc::format!("Manca {}.{n}", MODULES[module as usize]);
            self.hw.vga.set_mode(3, true);
            self.win.dirty = false;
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
        let a = Args(a);
        if let Some(out) = self.extra(module, n, &a, at) { return self.finish(out, off, at, module, n); }
        let out = match module {
            KERNEL => self.kernel(n, &a),
            USER => self.user(n, &a, at),
            GDI => self.gdi(n, &a),
            // GetKBCodePage.
            3 => Out::Ret(437),
            6 => Out::Ret(self.ddeml(n, &a)),
            _ => Out::Ret(0),
        };
        self.finish(out, off, at, module, n)
    }
    fn finish(&mut self, out: Out, off: u32, at: u16, module: u8, n: u16) -> bool {
        match out {
            Out::Wait => return false,
            Out::Done => {
                if module == KERNEL && matches!(n, 91 | 102) { self.ret_far(off); }
            }
            Out::Ret(v) => {
                self.ret_far(off);
                self.set(AX, v as u16);
                self.set(DX, (v >> 16) as u16);
            }
            Out::Do(steps, ret) => {
                let back = self.ret_far(off);
                self.win.cont.push(Cont { back, ret, todo: steps.into(), last: 0 });
                self.advance();
            }
            Out::Again(steps) => {
                // Il programma torna sul tappo stesso, con gli argomenti ancora al loro posto.
                self.win.cont.push(Cont { back: (self.win.stubs, at), ret: None, todo: steps.into(), last: 0 });
                self.cpu.ip = at as u32;
                self.advance();
            }
        }
        true
    }
    /// Toglie dalla pila ritorno e argomenti (`off` byte in tutto) e ci va.
    fn ret_far(&mut self, off: u32) -> (u16, u16) {
        let ip = self.cpu.pop(&mut self.hw, 2) as u16;
        let cs = self.cpu.pop(&mut self.hw, 2) as u16;
        self.cpu.r[SP] = (self.cpu.r[SP] + off - 4) & 0xffff;
        self.jump((cs, ip));
        (cs, ip)
    }
}
