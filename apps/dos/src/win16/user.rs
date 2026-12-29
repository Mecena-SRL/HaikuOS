//! USER: classi, finestre, messaggi, timer e le funzioni chiamate dal programma.
use super::*;
use ui::*;
use gdi::WHITE;
use gdi::SILVER;

pub(crate) struct Class { name: Vec<u8>, proc: (u16, u16), brush: u16, menu: u32, icon: u16 }

/// Chi risponde ai messaggi di una finestra.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Proc {
    Far((u16, u16)),
    /// Un dialogo: la funzione del programma, se c'è.
    Dialog(Option<(u16, u16)>),
    /// I comandi di serie: bottone, scritta, barra, casella.
    Button,
    Static,
    Scroll,
    Edit,
}

impl Window {
    /// Che comando è, anche se il programma ne ha sostituito la funzione.
    pub fn kind(&self) -> Proc { self.orig.unwrap_or(self.proc) }
}

pub(crate) struct Window {
    pub proc: Proc,
    /// Com'era prima di essere sostituita dal programma (`SetWindowLong` con `GWL_WNDPROC`).
    pub orig: Option<Proc>,
    class: usize,
    pub parent: u16,
    pub owner: u16,
    /// Rettangolo esterno: sullo schermo, o nell'area del genitore.
    pub at: [i32; 4],
    pub title: Vec<u8>,
    pub style: u32,
    pub id: u16,
    pub shown: bool,
    /// Il pezzo da ridisegnare e se va prima pulito.
    pub invalid: Option<[i32; 4]>,
    pub erase: bool,
    pub surf: Surf,
    pub menu: u16,
    pub checked: u16,
    /// Barre di scorrimento (orizzontale, verticale): minimo, massimo, posizione.
    pub scroll: [[i32; 3]; 2],
    extra: [u8; 32],
    pub icon: u16,
}

const WM_DESTROY: u16 = 2;
const WM_SIZE: u16 = 5;
const WM_PAINT: u16 = 0x0f;
const WM_CLOSE: u16 = 0x10;
const WM_QUIT: u16 = 0x12;
pub(crate) const WM_INITDIALOG: u16 = 0x110;
pub(crate) const WM_COMMAND: u16 = 0x111;
const WM_TIMER: u16 = 0x113;
pub(crate) const WS_CHILD: u32 = 0x4000_0000;
pub(crate) const WS_VISIBLE: u32 = 0x1000_0000;
pub(crate) const WS_DISABLED: u32 = 0x0800_0000;

pub(crate) fn msg(hwnd: u16, m: u16, wp: u16, lp: u32) -> Step { Step::Msg([hwnd as u32, m as u32, wp as u32, lp]) }

impl Pc {
    pub(crate) fn window(&mut self, h: u16) -> Option<&mut Window> { self.win.windows.get_mut((h as usize).wrapping_sub(1))?.as_mut() }
    pub(crate) fn win_ref(&self, h: u16) -> Option<&Window> { self.win.windows.get((h as usize).wrapping_sub(1))?.as_ref() }
    pub(crate) fn children(&self, h: u16) -> Vec<u16> {
        (1..=self.win.windows.len() as u16).filter(|&c| self.win_ref(c).is_some_and(|w| w.parent == h)).collect()
    }

    /// Crea una finestra (non ancora disegnata). `at` è il rettangolo esterno.
    pub(crate) fn new_window(&mut self, proc: Proc, at: [i32; 4], title: Vec<u8>, style: u32, parent: u16, owner: u16, id: u16) -> u16 {
        let i = self.win.windows.iter().position(Option::is_none).unwrap_or(self.win.windows.len());
        if i >= 200 { return 0; }
        if i == self.win.windows.len() { self.win.windows.push(None); }
        let h = i as u16 + 1;
        self.win.windows[i] = Some(Window {
            proc, orig: None, class: usize::MAX, parent, owner, at, title, style, id, shown: style & WS_VISIBLE != 0,
            invalid: None, erase: false, surf: Surf::default(), menu: 0, checked: 0, scroll: [[0, 100, 0]; 2], extra: [0; 32], icon: 0,
        });
        if parent == 0 { self.win.order.push(h); }
        self.resize(h);
        h
    }
    /// Rifà la superficie della finestra secondo il rettangolo, col fondo della classe.
    pub(crate) fn resize(&mut self, h: u16) {
        let Some([_, _, cw, ch]) = self.win_ref(h).map(|w| client(w)) else { return };
        let Some(w) = self.win_ref(h) else { return };
        let back = match self.win.classes.get(w.class) {
            Some(c) => self.brush(c.brush).unwrap_or(WHITE),
            None => SILVER,
        };
        if let Some(w) = self.window(h) { w.surf = Surf::new(cw, ch, back); }
        self.invalidate(h, None, true);
    }
    pub(crate) fn invalidate(&mut self, h: u16, r: Option<[i32; 4]>, erase: bool) {
        self.win.dirty = true;
        let Some(w) = self.window(h) else { return };
        if !matches!(w.proc, Proc::Far(_) | Proc::Dialog(_)) { return; }
        let r = r.unwrap_or([0, 0, w.surf.w, w.surf.h]);
        w.invalid = Some(w.invalid.map_or(r, |o| [o[0].min(r[0]), o[1].min(r[1]), o[2].max(r[2]), o[3].max(r[3])]));
        w.erase |= erase;
    }
    /// Toglie la finestra: prima si avvisa (`WM_DESTROY`) lei e chi dipende da lei.
    pub(crate) fn destroy(&mut self, h: u16) -> Vec<Step> {
        let mut steps = Vec::new();
        if self.win_ref(h).is_none() { return steps; }
        let owned: Vec<u16> = (1..=self.win.windows.len() as u16)
            .filter(|&c| self.win_ref(c).is_some_and(|w| w.owner == h && w.parent == 0 && c != h)).collect();
        for c in owned { steps.extend(self.destroy(c)); }
        steps.push(msg(h, WM_DESTROY, 0, 0));
        for c in self.children(h) { steps.extend(self.destroy(c)); }
        steps.push(Step::Free(h));
        if let Some(w) = self.window(h) { w.shown = false; }
        self.win.dirty = true;
        steps
    }
    pub(crate) fn free_window(&mut self, h: u16) {
        if let Some(w) = self.win.windows.get_mut((h as usize).wrapping_sub(1)) { *w = None; }
        self.win.order.retain(|&o| o != h);
        self.win.timers.retain(|t| t.0 != h);
        self.win.queue.retain(|m| m[0] != h as u32);
        for k in [&mut self.win.focus, &mut self.win.capture] { if *k == h { *k = 0; } }
        if self.win.open.as_ref().is_some_and(|p| p.hwnd == h) { self.win.open = None; }
        self.win.dirty = true;
    }

    /// Consegna un messaggio: `None` se ha chiamato il programma, se no il risultato.
    pub(crate) fn deliver(&mut self, [hwnd, m, wp, lp]: [u32; 4]) -> Option<u32> {
        let (h, m, wp) = (hwnd as u16, m as u16, wp as u16);
        let Some(proc) = self.win_ref(h).map(|w| w.proc) else { return Some(0) };
        let args = [h, m, wp, (lp >> 16) as u16, lp as u16];
        match proc {
            Proc::Far(p) => { self.call(p, &args); None }
            Proc::Dialog(p) => {
                if m == WM_PAINT { if let Some(w) = self.window(h) { w.invalid = None; } }
                if m == WM_CLOSE { self.win.queue.push_back([hwnd, WM_COMMAND as u32, 2, 0]); }
                match p {
                    Some(p) => { self.call(p, &args); None }
                    // Il riquadro di un messaggio: i bottoni lo chiudono col loro numero.
                    None => { if m == WM_COMMAND { self.end_dialog(h, wp); } Some(0) }
                }
            }
            _ => Some(self.control(h, m, wp, lp)),
        }
    }
    /// L'indirizzo della funzione di una finestra, come lo vede il programma.
    fn wndproc(&mut self, h: u16) -> u32 {
        let (s, o) = match self.win_ref(h).map(|w| w.proc) { Some(Proc::Far(p)) => p, Some(_) => self.stub(USER, ORIGINAL), None => return 0 };
        (s as u32) << 16 | o as u32
    }
    /// `CallWindowProc`: la funzione di prima, o una del programma.
    pub(super) fn call_window_proc(&mut self, proc: u32, m: [u32; 4]) -> Out {
        let (s, o) = ((proc >> 16) as u16, proc as u16);
        if s == 0 { return Out::Ret(0); }
        let h = m[0] as u16;
        let call = |(s, o): (u16, u16)| {
            let lp = m[3];
            Out::Do(alloc::vec![Step::Call((s, o), alloc::vec![h, m[1] as u16, m[2] as u16, (lp >> 16) as u16, lp as u16])], None)
        };
        if (s, o) != self.stub(USER, ORIGINAL) { return call((s, o)); }
        let Some(w) = self.window(h) else { return Out::Ret(0) };
        match w.orig {
            Some(Proc::Far(p)) => call(p),
            Some(Proc::Dialog(Some(p))) => {
                // Come `DefDlgProc`: il disegno è fatto, o tornerebbe per sempre.
                if m[1] as u16 == WM_PAINT { w.invalid = None; }
                call(p)
            }
            Some(orig) => {
                // I comandi di serie rispondono qui.
                let now = core::mem::replace(&mut w.proc, orig);
                let done = self.deliver(m);
                if let Some(w) = self.window(h) { w.proc = now; }
                Out::Ret(done.unwrap_or(0))
            }
            None => Out::Ret(0),
        }
    }
    /// Quello che fa Windows se la finestra non ci pensa.
    fn def_window(&mut self, h: u16, m: u16) -> Out {
        match m {
            WM_CLOSE => Out::Do(self.destroy(h), Some(0)),
            WM_PAINT => { if let Some(w) = self.window(h) { w.invalid = None; } Out::Ret(0) }
            0x14 => Out::Ret(1),
            _ => Out::Ret(0),
        }
    }

    /// Il prossimo messaggio: (finestra, messaggio, wParam, lParam). `take`: toglierlo dalla coda.
    pub(crate) fn next_message(&mut self, take: bool) -> Option<[u32; 4]> {
        if let Some(code) = self.win.quit { return Some([0, WM_QUIT as u32, code as u32, 0]); }
        if self.win.queue.is_empty() { self.win_keys(); }
        if let Some(&m) = self.win.queue.front() {
            if take { self.win.queue.pop_front(); }
            return Some(m);
        }
        let now = self.hw.time;
        if let Some(t) = self.win.timers.iter_mut().find(|t| t.3 <= now) {
            if take { t.3 = now + t.2; }
            return Some([t.0 as u32, WM_TIMER as u32, t.1 as u32, t.4]);
        }
        let dirty = (1..=self.win.windows.len() as u16)
            .find(|&h| self.win_ref(h).is_some_and(|w| w.invalid.is_some() && self.visible(h)))?;
        Some([dirty as u32, WM_PAINT as u32, 0, 0])
    }
    /// I tasti premuti diventano messaggi per la finestra col fuoco.
    fn win_keys(&mut self) {
        let Some(k) = self.typed() else { return };
        self.untype();
        let (scan, ch) = ((k >> 8) as u8, k as u8);
        let vk = match scan { 0x4b => 0x25, 0x48 => 0x26, 0x4d => 0x27, 0x50 => 0x28, _ => ch.to_ascii_uppercase() };
        let top = self.win.order.iter().rev().copied().find(|&h| self.visible(h)).unwrap_or(0);
        let focus = if self.win_ref(self.win.focus).is_some() { self.win.focus } else { top };
        if self.win.open.take().is_some() { self.win.dirty = true; if ch == 27 { return; } }
        // In un dialogo Invio è OK ed Esc è Annulla.
        let dialog = self.root(focus);
        if matches!(self.win_ref(dialog).map(|w| w.proc), Some(Proc::Dialog(_))) && matches!(ch, 13 | 27) {
            return self.win.queue.push_back([dialog as u32, WM_COMMAND as u32, if ch == 13 { 1 } else { 2 }, 0]);
        }
        self.win.queue.push_back([focus as u32, 0x100, vk as u32, 1]);
        if ch != 0 { self.win.queue.push_back([focus as u32, 0x102, ch as u32, 1]); }
    }
    fn put_message(&mut self, p: u32, m: [u32; 4]) {
        let at = self.far(p);
        let time = (self.hw.time / 1000) as u32;
        let pos = self.win.at;
        let pos = pos.0 as u16 as u32 | (pos.1 as u32) << 16;
        for (k, size, v) in [(0, 2, m[0]), (2, 2, m[1]), (4, 2, m[2]), (6, 4, m[3]), (10, 4, time), (14, 4, pos)] {
            self.poke(at + k, size, v);
        }
    }

    /// `wsprintf`: gli argomenti stanno sulla pila dopo formato e destinazione; li toglie chi chiama.
    fn sprintf(&mut self) -> u32 {
        let mut sp = self.cpu.seg[SS].base + (self.cpu.r[SP] & 0xffff) + 4;
        let mut arg = |pc: &mut Pc, size: u32| { let v = pc.peek(sp, size); sp += size; v };
        let to = arg(self, 4);
        let format = arg(self, 4);
        let format = self.string(format);
        let mut out = Vec::new();
        let mut i = 0;
        while i < format.len() {
            let c = format[i];
            i += 1;
            if c != b'%' { out.push(c); continue; }
            let (mut width, mut zero, mut left, mut long) = (0usize, false, false, false);
            while i < format.len() {
                match format[i] {
                    b'-' => left = true,
                    b'0' if width == 0 => zero = true,
                    d @ b'0'..=b'9' => width = (width * 10 + (d - b'0') as usize).min(200),
                    b'l' => long = true,
                    b'#' | b'.' => {}
                    _ => break,
                }
                i += 1;
            }
            let Some(&kind) = format.get(i) else { break };
            i += 1;
            let size = if long { 4 } else { 2 };
            let text = match kind {
                b's' => { let p = arg(self, 4); self.string(p) }
                b'c' => alloc::vec![arg(self, 2) as u8],
                b'd' | b'i' => { let v = arg(self, size); alloc::format!("{}", if long { v as i32 } else { v as u16 as i16 as i32 }).into_bytes() }
                b'u' => alloc::format!("{}", arg(self, size)).into_bytes(),
                b'x' => alloc::format!("{:x}", arg(self, size)).into_bytes(),
                b'X' => alloc::format!("{:X}", arg(self, size)).into_bytes(),
                c => alloc::vec![c],
            };
            let pad = width.saturating_sub(text.len());
            if !left { out.resize(out.len() + pad, if zero { b'0' } else { b' ' }); }
            out.extend_from_slice(&text);
            if left { out.resize(out.len() + pad, b' '); }
            if out.len() > 1024 { break; }
        }
        self.put_string(to, &out, 1025)
    }

    pub(crate) fn user(&mut self, n: u16, a: &Args, stub: u16) -> Out {
        if let Some(out) = self.dde(n, a) { return out; }
        // Le funzioni che caricano risorse dicono di quale modulo, col primo argomento.
        if matches!(n, 87 | 89 | 150 | 173 | 174 | 175 | 176 | 218 | 219 | 239 | 240 | 241 | 242) { self.win.inst = a.w(0); }
        let h = a.w(0);
        Out::Ret(match n {
            // InitApp: senza un sì il programma esce subito.
            5 => 1,
            1 => { let (text, title) = (self.string(a.l(1)), self.string(a.l(2))); return self.message_box(h, &text, &title, a.w(3), stub); }
            6 => { self.win.quit = Some(h); 0 }
            // SetTimer e KillTimer.
            10 => {
                let id = if h == 0 { self.win.timers.len() as u16 + 1 } else { a.w(1) };
                self.win.timers.retain(|t| (t.0, t.1) != (h, id));
                if self.win.timers.len() >= 32 { return Out::Ret(0); }
                let every = (a.w(2) as u64).max(55) * 1000;
                self.win.timers.push((h, id, every, self.hw.time + every, a.l(3)));
                id as u32
            }
            12 => { self.win.timers.retain(|t| (t.0, t.1) != (h, a.w(1))); 1 }
            13 => (self.hw.time / 1000) as u32,
            18 => core::mem::replace(&mut self.win.capture, h) as u32,
            19 => { self.win.capture = 0; 1 }
            22 => core::mem::replace(&mut self.win.focus, h) as u32,
            // GetClientRect.
            33 => { let r = self.win_ref(h).map_or([0; 4], client); self.put_words(a.l(1), &[0, 0, r[2], r[3]]); 1 }
            // EnableWindow.
            34 => {
                let on = a.w(1) != 0;
                self.win.dirty = true;
                self.window(h).map_or(0, |w| { let was = w.style & WS_DISABLED; w.style = if on { w.style & !WS_DISABLED } else { w.style | WS_DISABLED }; (was != 0) as u32 })
            }
            37 => { let text = self.string(a.l(1)); self.set_text(h, text); 1 }
            // BeginPaint: si pulisce il pezzo sporco e si dice quale è.
            39 => {
                let Some(w) = self.window(h) else { return Out::Ret(0) };
                let r = w.invalid.take().unwrap_or([0, 0, w.surf.w, w.surf.h]);
                let (erase, class) = (core::mem::take(&mut w.erase), w.class);
                let dc = self.new_dc(h, 0);
                let brush = self.win.classes.get(class).map_or(STOCK_GREY, |c| c.brush);
                if erase { self.fill_rect(dc, r, brush); }
                let at = self.far(a.l(1));
                for k in 0..32 { self.poke(at + k, 1, 0); }
                self.poke(at, 2, dc as u32);
                for (k, v) in r.into_iter().enumerate() { self.poke(at + 4 + 2 * k as u32, 2, v as u32); }
                dc as u32
            }
            40 => { let at = self.far(a.l(1)); let dc = self.peek(at, 2) as u16; self.free_dc(dc); 0 }
            41 => return self.create_window(a),
            // ShowWindow e UpdateWindow.
            42 => {
                let show = a.w(1) != 0;
                let Some(w) = self.window(h) else { return Out::Ret(0) };
                let was = core::mem::replace(&mut w.shown, show);
                // SW_MAXIMIZE: tutto lo schermo.
                if a.w(1) == 3 && w.parent == 0 { w.at = [0, 0, 640, 480]; self.resize(h); }
                else if show && !was { self.invalidate(h, None, true); }
                self.win.dirty = true;
                was as u32
            }
            124 => {
                if self.win_ref(h).is_some_and(|w| w.invalid.is_some()) && self.visible(h) {
                    return Out::Do(alloc::vec![msg(h, WM_PAINT, 0, 0)], Some(1));
                }
                0
            }
            53 => return Out::Do(self.destroy(h), Some(1)),
            57 => {
                let at = self.far(a.l(0));
                let proc = self.peek(at + 2, 4);
                let (icon, brush) = (self.peek(at + 12, 2) as u16, self.peek(at + 16, 2) as u16);
                let (menu, name) = (self.peek(at + 18, 4), self.peek(at + 22, 4));
                let name = self.string(name);
                self.win.classes.push(Class { name, proc: ((proc >> 16) as u16, proc as u16), brush, menu, icon });
                0xc000 + self.win.classes.len() as u32
            }
            // Barre di scorrimento: la barra è della finestra (0 orizzontale, 1 verticale) o è un comando (2).
            62 => {
                let bar = if a.w(1) == 1 { 1 } else { 0 };
                self.win.dirty = true;
                self.window(h).map_or(0, |w| { let s = &mut w.scroll[bar]; let old = s[2]; s[2] = a.s(2).clamp(s[0], s[1].max(s[0])); old as u32 })
            }
            64 => {
                let bar = if a.w(1) == 1 { 1 } else { 0 };
                self.win.dirty = true;
                if let Some(w) = self.window(h) { let s = &mut w.scroll[bar]; (s[0], s[1]) = (a.s(2), a.s(3)); s[2] = s[2].clamp(s[0], s[1].max(s[0])); }
                1
            }
            65 => {
                let s = self.win_ref(h).map_or([0, 100, 0], |w| w.scroll[if a.w(1) == 1 { 1 } else { 0 }]);
                self.put_words(a.l(2), &[s[0]]);
                self.put_words(a.l(3), &[s[1]]);
                1
            }
            66 => self.new_dc(h, 0) as u32,
            68 => { self.free_dc(a.w(1)); 1 }
            // PtInRect, IntersectRect.
            76 => {
                let [l, t, r, b] = self.rect(a.l(0));
                let (x, y) = (a.l(1) as u16 as i16 as i32, (a.l(1) >> 16) as u16 as i16 as i32);
                (x >= l && x < r && y >= t && y < b) as u32
            }
            79 => {
                let (p, q) = (self.rect(a.l(1)), self.rect(a.l(2)));
                let r = [p[0].max(q[0]), p[1].max(q[1]), p[2].min(q[2]), p[3].min(q[3])];
                let any = r[0] < r[2] && r[1] < r[3];
                self.put_words(a.l(0), if any { &r } else { &[0; 4] });
                any as u32
            }
            // FillRect, InvertRect, DrawIcon, DrawText.
            81 => { let r = self.rect(a.l(1)); self.fill_rect(h, r, a.w(2)); 1 }
            82 => { let r = self.rect(a.l(1)); self.invert(h, r); 1 }
            84 => { self.draw_icon(h, a.s(1), a.s(2), a.w(3)); 1 }
            85 => {
                let mut text = self.string(a.l(1));
                if a.w(2) != 0xffff { text.truncate(a.w(2) as usize); }
                self.draw_text(h, &text, a.l(3), a.w(4))
            }
            // Dialoghi.
            87 => return self.dialog_box(a.l(1), a.w(2), a.l(3), 0, stub),
            239 => return self.dialog_box(a.l(1), a.w(2), a.l(3), a.l(4), stub),
            89 => {
                let (d, steps) = self.create_dialog(a.l(1), a.w(2), a.l(3), 0);
                return Out::Do(steps, Some(d as u32));
            }
            88 => { self.end_dialog(h, a.w(1)); 1 }
            90 => 0,
            91 => self.item(h, a.w(1)) as u32,
            92 => { let text = self.string(a.l(2)); let c = self.item(h, a.w(1)); self.set_text(c, text); 1 }
            94 => {
                let text = if a.w(3) != 0 { alloc::format!("{}", a.s(2)) } else { alloc::format!("{}", a.w(2)) };
                let c = self.item(h, a.w(1));
                self.set_text(c, text.into_bytes());
                1
            }
            95 => {
                let c = self.item(h, a.w(1));
                let text = self.win_ref(c).map(|w| w.title.clone()).unwrap_or_default();
                let v = core::str::from_utf8(&text).ok().and_then(|t| t.trim().parse::<i32>().ok());
                if a.l(2) >> 16 != 0 { self.put_words(a.l(2), &[v.is_some() as i32]); }
                v.unwrap_or(0) as u32 & 0xffff
            }
            // CheckRadioButton e CheckDlgButton.
            96 => {
                for id in a.w(1)..=a.w(2).min(a.w(1).saturating_add(64)) {
                    let c = self.item(h, id);
                    if let Some(w) = self.window(c) { w.checked = (id == a.w(3)) as u16; }
                }
                self.win.dirty = true;
                1
            }
            97 => { let c = self.item(h, a.w(1)); if let Some(w) = self.window(c) { w.checked = a.w(2); } self.win.dirty = true; 1 }
            107 => return self.def_window(h, a.w(1)),
            // GetMessage e PeekMessage.
            108 => {
                let Some(m) = self.next_message(true) else { return Out::Wait };
                self.put_message(a.l(0), m);
                (m[1] != WM_QUIT as u32) as u32
            }
            109 => match self.next_message(a.w(4) & 1 != 0) {
                Some(m) => { self.put_message(a.l(0), m); 1 }
                None => 0,
            },
            111 => return Out::Do(alloc::vec![msg(h, a.w(1), a.w(2), a.l(3))], None),
            113 => 0,
            114 => {
                let at = self.far(a.l(0));
                let (hwnd, m, wp, lp) = (self.peek(at, 2) as u16, self.peek(at + 2, 2) as u16, self.peek(at + 4, 2) as u16, self.peek(at + 6, 4));
                // Un timer con la sua funzione non passa dalla finestra.
                if m == WM_TIMER && lp >> 16 != 0 {
                    let time = (self.hw.time / 1000) as u32;
                    let step = Step::Call(((lp >> 16) as u16, lp as u16), alloc::vec![hwnd, m, wp, (time >> 16) as u16, time as u16]);
                    return Out::Do(alloc::vec![step], None);
                }
                return Out::Do(alloc::vec![msg(hwnd, m, wp, lp)], None);
            }
            125 => {
                let r = (a.l(1) >> 16 != 0).then(|| self.rect(a.l(1)));
                self.invalidate(h, r, a.w(2) != 0);
                1
            }
            // GetWindowWord, GetWindowLong, SetWindowLong.
            133 | 135 | 136 => {
                let data = self.win.data;
                let Some(_) = self.window(h) else { return Out::Ret(0) };
                let off = a.s(1);
                let size = if n == 133 { 2 } else { 4 };
                if off == -4 {
                    let old = self.wndproc(h);
                    if n == 136 {
                        let new = a.l(2);
                        let original = self.stub(USER, ORIGINAL);
                        let new = ((new >> 16) as u16, new as u16);
                        if let Some(w) = self.window(h) {
                            let orig = w.orig.unwrap_or(w.proc);
                            (w.proc, w.orig) = if new == original { (orig, None) } else { (Proc::Far(new), Some(orig)) };
                        }
                    }
                    return Out::Ret(old);
                }
                let Some(w) = self.window(h) else { return Out::Ret(0) };
                match off {
                    -16 => w.style,
                    -12 => w.id as u32,
                    -8 => w.parent as u32,
                    -6 => data as u32,
                    0.. if off as usize + size <= w.extra.len() => {
                        let s = &mut w.extra[off as usize..off as usize + size];
                        let old = s.iter().rev().fold(0, |v, &b| v << 8 | b as u32);
                        if n == 136 { s.copy_from_slice(&a.l(2).to_le_bytes()); }
                        old
                    }
                    _ => 0,
                }
            }
            // Menu.
            151 => self.new_menu() as u32,
            154 => self.check_item(h, a.w(1), a.w(2), 0x08) as u32,
            155 => self.check_item(h, a.w(1), a.w(2), 0x03) as u32,
            157 => self.win_ref(h).map_or(0, |w| w.menu as u32),
            411 => { let text = if a.w(1) & 0x900 == 0 { self.string(a.l(3)) } else { Vec::new() }; self.append_menu(h, a.w(1), a.w(2), text) as u32 }
            414 => { let text = if a.w(2) & 0x900 == 0 { self.string(a.l(4)) } else { Vec::new() }; self.modify_menu(h, a.w(1), a.w(2), a.w(3), text) as u32 }
            173 => 1,
            174 => self.load_icon(a.l(1)) as u32,
            175 => self.load_bitmap(a.l(1)) as u32,
            // GetSystemMetrics.
            179 => match h { 0 => 640, 1 => 480, 2 | 3 => BAR, 4 => TITLE, 5 | 6 => 1, 11 | 12 => 32, 15 => TITLE, _ => 0 },
            // GetWindow: proprietario e primo figlio.
            262 => match a.w(1) {
                4 => self.win_ref(h).map_or(0, |w| if w.parent != 0 { 0 } else { w.owner as u32 }),
                5 => self.children(h).first().copied().unwrap_or(0) as u32,
                _ => 0,
            },
            420 => self.sprintf(),
            _ => 0,
        })
    }

    pub(crate) fn set_text(&mut self, h: u16, text: Vec<u8>) {
        if let Some(w) = self.window(h) { w.title = text; self.win.dirty = true; }
    }

    pub(crate) fn create_window(&mut self, a: &Args) -> Out {
        let (class, title, style) = (a.l(0), self.string(a.l(1)), a.l(2));
        let (parent, menu) = (a.w(7), a.w(8));
        let name = self.string(class);
        let found = if class >> 16 == 0 { (class as usize).checked_sub(0xc001).filter(|&i| i < self.win.classes.len()) }
            else { self.win.classes.iter().position(|c| c.name.eq_ignore_ascii_case(&name)) };
        let builtin = [(&b"BUTTON"[..], Proc::Button), (b"STATIC", Proc::Static), (b"SCROLLBAR", Proc::Scroll), (b"EDIT", Proc::Edit)]
            .into_iter().find(|b| b.0.eq_ignore_ascii_case(&name)).map(|b| b.1);
        let Some(proc) = found.map(|i| Proc::Far(self.win.classes[i].proc)).or(builtin) else { return Out::Ret(0) };
        // CW_USEDEFAULT è 0x8000.
        let pick = |v: u16, d: i32| if v == 0x8000 { d } else { v as i16 as i32 };
        let child = style & WS_CHILD != 0;
        let at = [pick(a.w(3), 40), pick(a.w(4), 30), pick(a.w(5), 480).clamp(0, 640), pick(a.w(6), 360).clamp(0, 480)];
        let (parent, owner) = if child { (parent, 0) } else { (0, parent) };
        let h = self.new_window(proc, at, title, style, parent, owner, if child { menu } else { 0 });
        if h == 0 { return Out::Ret(0); }
        if let Some(i) = found {
            let (class_menu, icon) = { let c = &self.win.classes[i]; (c.menu, c.icon) };
            let menu = if child { 0 } else if menu != 0 { menu } else if class_menu != 0 { self.load_menu(class_menu) } else { 0 };
            if let Some(w) = self.window(h) { (w.class, w.menu, w.icon) = (i, menu, icon); }
            self.resize(h);
        }
        let [_, _, cw, ch] = self.win_ref(h).map_or([0; 4], client);
        if !matches!(proc, Proc::Far(_)) { let steps = self.hooked(h, 0x81, 0); return Out::Do(steps, Some(h as u32)); }
        // Il CREATESTRUCT, in un angolo del mucchio locale.
        let data = self.win.data;
        let at_create = self.local_alloc(data, 34, true);
        let create = (self.win.data as u32) << 16 | at_create as u32;
        let p = self.far(create);
        for (k, v) in [a.w(9), menu, parent, a.w(6), a.w(5), a.w(4), a.w(3)].into_iter().enumerate() { self.poke(p + 4 + 2 * k as u32, 2, v as u32); }
        for (k, v) in [(0, a.l(10)), (18, style), (22, a.l(1)), (26, class)] { self.poke(p + k, 4, v); }
        self.local_free(data, at_create);
        let size = (ch as u32) << 16 | cw as u32 & 0xffff;
        let mut steps = self.hooked(h, 0x81, create);
        steps.extend([msg(h, 0x81, 0, create), msg(h, 1, 0, create), msg(h, WM_SIZE, 0, size)]);
        Out::Do(steps, Some(h as u32))
    }
}
/// Il tappo che vuol dire «la funzione che la finestra aveva prima».
const ORIGINAL: u16 = 60000;
const STOCK_GREY: u16 = 0x101;
