//! Le finestre di tipo vecchio (X11). Accanto all'app, nella sua sandbox, gira `Xwayland`: fa da server X11 e disegna ogni
//! finestra come una superficie Wayland. Qui c'è il gestore delle finestre che gli serve: dice quali si aprono, di che
//! misura, chi ha la tastiera, e porta gli appunti di qua e di là. I bordi sono i nostri.
//!
//! Ogni finestra sta, per X11, dove la mette la scrivania: così un menu sa quanto spazio ha intorno.
use super::sys::le;
use super::*;
use screen::Screen;

/// Il nome su cui `Xwayland :0` aspetta i programmi.
pub(crate) const SOCKET: &str = "\0/tmp/.X11-unix/X0";
/// Più di così negli appunti non passa.
const CLIP: usize = 1 << 20;

macro_rules! atoms {
    ($($n:ident $s:literal)*) => {
        #[allow(dead_code)]
        #[derive(Clone, Copy)]
        enum A { $($n),* }
        const ATOMS: &[&str] = &[$($s),*];
    };
}
atoms! {
    Surface "WL_SURFACE_ID"
    Protocols "WM_PROTOCOLS"
    Delete "WM_DELETE_WINDOW"
    TakeFocus "WM_TAKE_FOCUS"
    State "WM_STATE"
    Utf8 "UTF8_STRING"
    Clipboard "CLIPBOARD"
    Targets "TARGETS"
    Plain "text/plain;charset=utf-8"
    Ours "HAIKU_CLIP"
    Manager "WM_S0"
    // Da qui in poi, quello che diciamo di saper fare.
    Supported "_NET_SUPPORTED"
    Check "_NET_SUPPORTING_WM_CHECK"
    Name "_NET_WM_NAME"
    Active "_NET_ACTIVE_WINDOW"
    Work "_NET_WORKAREA"
    Close "_NET_CLOSE_WINDOW"
    NetState "_NET_WM_STATE"
    Full "_NET_WM_STATE_FULLSCREEN"
    MaxV "_NET_WM_STATE_MAXIMIZED_VERT"
    MaxH "_NET_WM_STATE_MAXIMIZED_HORZ"
}
/// Atomi che ci sono sempre.
const ATOM: u32 = 4;
const CARDINAL: u32 = 6;
const STRING: u32 = 31;
const WINDOW: u32 = 33;
const WM_NAME: u32 = 39;
const WM_HINTS: u32 = 40;
const WM_FOR: u32 = 68;

/// Di che cosa è la risposta che aspettiamo.
enum Ask {
    Atom(usize),
    Extension(bool),
    Property(u32, u32),
    /// Una risposta che non serve.
    Skip,
}

/// Una finestra di X11.
#[derive(Default)]
pub(crate) struct Win {
    pub id: u32,
    /// La sua superficie Wayland, e se `wayland.rs` l'ha presa.
    pub surface: u32,
    pub taken: bool,
    /// Decide lei dove stare: un menu, un avviso.
    pub popup: bool,
    pub at: [i32; 4],
    pub title: String,
    /// La finestra per cui è aperta.
    pub over: u32,
    pub limits: [i32; 4],
    /// Sa chiudersi da sola, e prendersi la tastiera.
    delete: bool,
    focus: bool,
    full: bool,
    /// Qualcosa è cambiato.
    pub new: bool,
}

#[derive(Default)]
pub(crate) struct Wm {
    io: Option<(End, End)>,
    /// Il processo di Xwayland.
    pub pid: i32,
    buf: Vec<u8>,
    up: bool,
    seq: u16,
    wait: VecDeque<(u16, Ask)>,
    atoms: Vec<u32>,
    root: u32,
    /// La nostra finestra, che non si vede: tiene gli appunti.
    me: u32,
    composite: u8,
    fixes: u8,
    fixes_event: u8,
    pub wins: Vec<Win>,
    front: u32,
    size: (u16, u16),
    clip: String,
}

/// Una richiesta: numero, byte in più, corpo.
struct Req(Vec<u8>);

impl Req {
    fn new(op: u8, data: u8) -> Req {
        Req(vec![op, data, 0, 0])
    }
    fn u(mut self, v: u32) -> Req {
        self.0.extend(v.to_le_bytes());
        self
    }
    fn b(mut self, b: &[u8]) -> Req {
        self.0.extend_from_slice(b);
        self
    }
    /// Una proprietà di `win`: numeri di 32 bit, o byte se `unit` è 8.
    fn property(win: u32, name: u32, kind: u32, unit: u8, b: &[u8]) -> Req {
        Req::new(18, 0).u(win).u(name).u(kind).u(unit as u32).u((b.len() / (unit as usize / 8)) as u32).b(b)
    }
}

fn words(v: &[u32]) -> Vec<u8> {
    v.iter().flat_map(|v| v.to_le_bytes()).collect()
}

impl Wm {
    /// Xwayland `pid` ha cominciato ad ascoltare: ci si collega per primi.
    pub(crate) fn start(pid: i32, read: End, write: End, size: (u16, u16)) -> Wm {
        write.0.borrow_mut().buf.extend([b'l', 0, 11, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        Wm { io: Some((read, write)), pid, size, ..Default::default() }
    }

    fn a(&self, a: A) -> u32 {
        self.atoms.get(a as usize).copied().unwrap_or(0)
    }

    fn send(&mut self, r: Req) {
        let mut b = r.0;
        b.resize(b.len().next_multiple_of(4), 0);
        let n = (b.len() / 4) as u32;
        b[2..4].copy_from_slice(&(n.min(0xFFFF) as u16).to_le_bytes());
        self.seq = self.seq.wrapping_add(1);
        if let Some((_, w)) = &self.io {
            w.0.borrow_mut().buf.extend(b);
        }
    }

    fn ask(&mut self, r: Req, what: Ask) {
        self.send(r);
        self.wait.push_back((self.seq, what));
    }

    fn get(&mut self, win: u32, name: u32) {
        self.ask(Req::new(20, 0).u(win).u(name).u(0).u(0).u((CLIP / 4) as u32), Ask::Property(win, name));
    }

    /// Un avviso alla finestra `win`.
    fn tell(&mut self, win: u32, mask: u32, kind: u32, v: [u32; 5]) {
        let r = Req::new(25, 0).u(win).u(mask).b(&[33, 32, 0, 0]).u(win).u(kind).b(&words(&v));
        self.send(r);
    }

    /// La finestra `id` vuole tutto lo schermo?
    pub(crate) fn full(&self, id: u32) -> bool {
        self.wins.iter().any(|w| w.id == id && w.full)
    }

    fn win(&mut self, id: u32) -> Option<&mut Win> {
        self.wins.iter_mut().find(|w| w.id == id)
    }

    /// La mette al suo posto con la sua misura, e glielo dice.
    fn place(&mut self, id: u32) {
        let Some(w) = self.win(id) else { return };
        let [x, y, ww, h] = w.at;
        self.send(Req::new(12, 0).u(id).u(1 | 2 | 4 | 8 | 16).b(&words(&[x as u32, y as u32, ww as u32, h as u32, 0])));
        let half = |a: i32, b: i32| (a as u32 & 0xFFFF) | (b as u32) << 16;
        self.send(Req::new(25, 0).u(id).u(1 << 17).b(&words(&[22, id, id, 0, half(x, y), half(ww, h), 0, 0])));
    }

    // ---- Dalla scrivania ----

    pub(crate) fn resize(&mut self, id: u32, w: i32, h: i32) {
        if let Some(x) = self.win(id).filter(|x| x.at[2..] != [w, h]) {
            (x.at[2], x.at[3]) = (w.max(1), h.max(1));
            self.place(id);
        }
    }

    pub(crate) fn moved(&mut self, id: u32, x: i32, y: i32) {
        if let Some(w) = self.win(id).filter(|w| w.at[..2] != [x, y] && !w.popup) {
            (w.at[0], w.at[1]) = (x, y);
            self.place(id);
        }
    }

    pub(crate) fn close(&mut self, id: u32) {
        if self.win(id).is_some_and(|w| w.delete) {
            let (p, d) = (self.a(A::Protocols), self.a(A::Delete));
            self.tell(id, 0, p, [d, 0, 0, 0, 0]);
        } else {
            self.send(Req::new(113, 0).u(id));
        }
    }

    /// La finestra davanti (0: nessuna).
    pub(crate) fn focus(&mut self, id: u32) {
        if core::mem::replace(&mut self.front, id) == id {
            return;
        }
        // Chi se la prende da solo la vuole comunque: X11 la dà una volta sola.
        self.send(Req::new(42, 1).u(id.max(1)).u(0));
        let (p, t, a, root) = (self.a(A::Protocols), self.a(A::TakeFocus), self.a(A::Active), self.root);
        if self.win(id).is_some_and(|w| w.focus) {
            self.tell(id, 0, p, [t, 0, 0, 0, 0]);
        }
        self.send(Req::property(root, a, WINDOW, 32, &words(&[id])));
    }

    /// Gli appunti sono cambiati, e non li ha cambiati lui: adesso sono nostri.
    pub(crate) fn offer(&mut self, clip: &str) {
        if self.up && self.clip != clip {
            self.clip = clip.into();
            let c = self.a(A::Clipboard);
            self.send(Req::new(22, 0).u(self.me).u(c).u(0));
        }
    }

    // ---- Da Xwayland ----

    /// Legge quello che è arrivato. Vero se c'era qualcosa.
    fn turn(&mut self, sc: &mut Screen) -> bool {
        let Some((r, _)) = &self.io else { return false };
        let n = {
            let mut p = r.0.borrow_mut();
            if p.buf.is_empty() && p.writers.strong_count() == 0 {
                drop(p);
                *self = Wm::default();
                return true;
            }
            self.buf.extend(p.buf.drain(..));
            self.buf.len()
        };
        let b = core::mem::take(&mut self.buf);
        let mut at = 0;
        while n - at >= 32 || !self.up && n - at >= 8 {
            let m = &b[at..];
            let k = match m[0] {
                _ if !self.up => 8 + 4 * le(m, 6, 2) as usize,
                1 | 35 => 32 + 4 * le(m, 4, 4) as usize,
                _ => 32,
            };
            let Some(m) = m.get(..k) else { break };
            at += k;
            if !self.up {
                if self.hello(m).is_none() {
                    *self = Wm::default();
                    return true;
                }
                continue;
            }
            let seq = le(m, 2, 2) as u16;
            match m[0] {
                0 | 1 => {
                    if self.wait.front().is_some_and(|w| w.0 == seq) {
                        if let (1, Some((_, what))) = (m[0], self.wait.pop_front()) {
                            self.reply(what, m, sc);
                        }
                    }
                }
                e => self.event(e & 127, m),
            }
        }
        self.buf = b[at..].to_vec();
        at > 0
    }

    /// La prima risposta: chi è la finestra di fondo, e che numeri possiamo usare.
    fn hello(&mut self, m: &[u8]) -> Option<()> {
        if m[0] != 1 || m.len() < 40 {
            return None;
        }
        let screens = 40 + (le(m, 24, 2) as usize).next_multiple_of(4) + 8 * m[29] as usize;
        self.root = le(m.get(screens..screens + 4)?, 0, 4) as u32;
        self.me = le(m, 12, 4) as u32 | 1;
        self.up = true;
        self.atoms = vec![0; ATOMS.len()];
        for (i, n) in ATOMS.iter().enumerate() {
            self.ask(Req::new(16, 0).u(n.len() as u32).b(n.as_bytes()), Ask::Atom(i));
        }
        for (n, fixes) in [("XFIXES", true), ("Composite", false)] {
            self.ask(Req::new(98, 0).u(n.len() as u32).b(n.as_bytes()), Ask::Extension(fixes));
        }
        Some(())
    }

    /// Si sa tutto: il gestore siamo noi.
    fn rule(&mut self) {
        let (root, me) = (self.root, self.me);
        // Le finestre nuove passano da qui (SubstructureRedirect e SubstructureNotify).
        self.send(Req::new(2, 0).u(root).u(0x800).u(3 << 19));
        self.ask(Req::new(self.composite, 0).u(0).u(4), Ask::Skip);
        self.send(Req::new(self.composite, 2).u(root).u(1));
        self.send(Req::new(1, 0).u(me).u(root).u(0).u(1 | 1 << 16).u(1 << 16).u(0).u(0));
        let (m, c, n, s, w, u, clip) = (self.a(A::Manager), self.a(A::Check), self.a(A::Name), self.a(A::Supported), self.a(A::Work), self.a(A::Utf8), self.a(A::Clipboard));
        self.send(Req::new(22, 0).u(me).u(m).u(0));
        [root, me].iter().for_each(|&x| self.send(Req::property(x, c, WINDOW, 32, &words(&[me]))));
        self.send(Req::property(me, n, u, 8, b"HaikuOS"));
        let all = words(&self.atoms[A::Supported as usize..]);
        self.send(Req::property(root, s, ATOM, 32, &all));
        self.send(Req::property(root, w, CARDINAL, 32, &words(&[0, 0, self.size.0 as u32, self.size.1 as u32])));
        if self.fixes != 0 {
            self.ask(Req::new(self.fixes, 0).u(5).u(0), Ask::Skip);
            self.send(Req::new(self.fixes, 2).u(me).u(clip).u(1));
        }
    }

    fn reply(&mut self, what: Ask, m: &[u8], sc: &mut Screen) {
        match what {
            Ask::Atom(i) => self.atoms[i] = le(m, 8, 4) as u32,
            Ask::Extension(true) => (self.fixes, self.fixes_event) = (m[9], m[10]),
            Ask::Extension(false) => {
                self.composite = m[9];
                self.rule();
            }
            Ask::Property(win, name) => {
                let n = le(m, 16, 4) as usize * (m[1] as usize / 8);
                let v = m.get(32..32 + n).unwrap_or(&[]);
                self.property(win, name, le(m, 8, 4) as u32, v, sc);
            }
            Ask::Skip => {}
        }
    }

    fn property(&mut self, win: u32, name: u32, kind: u32, v: &[u8], sc: &mut Screen) {
        let word = |i: usize| v.get(i * 4..i * 4 + 4).map_or(0, |b| le(b, 0, 4) as u32);
        // Il testo vecchio è Latin-1.
        let text = || if kind == STRING { v.iter().map(|&b| b as char).collect() } else { String::from_utf8_lossy(v).into_owned() };
        let (utf, clip, protocols, del, take) = (self.a(A::Name), self.a(A::Ours), self.a(A::Protocols), self.a(A::Delete), self.a(A::TakeFocus));
        if win == self.me && name == clip {
            if !v.is_empty() {
                self.clip = text();
                sc.clip.clone_from(&self.clip);
                sc.copied = true;
            }
            return;
        }
        let Some(w) = self.win(win) else { return };
        match name {
            _ if name == utf && !v.is_empty() => w.title = Screen::title(&text()),
            WM_NAME if w.title.is_empty() => w.title = Screen::title(&text()),
            WM_FOR => w.over = word(0),
            WM_HINTS => {
                let has = |b: u32| (word(0) & b != 0) as i32;
                w.limits = [5, 6, 7, 8].map(|i| (word(i) as i32).clamp(0, 1 << 14) * has(if i < 7 { 16 } else { 32 }));
            }
            _ if name == protocols => {
                let has = |a: u32| (0..v.len() / 4).any(|i| word(i) == a);
                (w.delete, w.focus) = (has(del), has(take));
            }
            _ => return,
        }
        w.new = true;
    }

    fn event(&mut self, e: u8, m: &[u8]) {
        let u = |i: usize| le(m, i, 4) as u32;
        let i = |i: usize| le(m, i, 2) as i16 as i32;
        let n = |i: usize| le(m, i, 2) as i32;
        let id = u(8);
        match e {
            16 if id != self.me => self.wins.push(Win { id, at: [i(12), i(14), n(16), n(18)], popup: m[22] != 0, ..Default::default() }),
            17 => self.wins.retain(|w| w.id != id),
            18 => {
                if let Some(w) = self.win(id) {
                    (w.surface, w.taken) = (0, false);
                }
                if self.front == id {
                    self.front = 0;
                }
            }
            // Vuole aprirsi: si guarda che cos'è, e la si lascia fare.
            20 => {
                self.send(Req::new(2, 0).u(id).u(0x800).u(1 << 22));
                for p in [self.a(A::Name), WM_NAME, WM_FOR, WM_HINTS, self.a(A::Protocols)] {
                    self.get(id, p);
                }
                let s = self.a(A::State);
                self.send(Req::property(id, s, s, 32, &words(&[1, 0])));
                if let Some(w) = self.win(id) {
                    (w.at[0], w.at[1]) = (0, 0);
                }
                self.place(id);
                self.send(Req::new(8, 0).u(id));
            }
            22 => {
                if let Some(w) = self.win(id).filter(|w| w.popup) {
                    (w.at, w.new) = ([i(16), i(18), n(20), n(22)], true);
                }
            }
            23 => {
                let mask = n(26);
                if let Some(w) = self.win(id) {
                    if mask & 4 != 0 && !w.full {
                        w.at[2] = n(20);
                    }
                    if mask & 8 != 0 && !w.full {
                        w.at[3] = n(22);
                    }
                    self.place(id);
                }
            }
            28 if u(4) != self.me => self.get(u(4), id),
            // Gli appunti li ha un altro: si legge cosa c'è.
            _ if e == self.fixes_event && e != 0 => {
                if u(8) != self.me && u(8) != 0 {
                    let (c, t, p) = (self.a(A::Clipboard), self.a(A::Utf8), self.a(A::Ours));
                    self.send(Req::new(24, 0).u(self.me).u(c).u(t).u(p).u(0));
                }
            }
            31 if u(20) != 0 => self.get(self.me, u(20)),
            // Qualcuno incolla.
            30 => {
                let (to, sel, target, prop, time) = (u(12), u(16), u(20), u(24), u(4));
                let prop = if prop == 0 { target } else { prop };
                let (t, utf, plain) = (self.a(A::Targets), self.a(A::Utf8), self.a(A::Plain));
                let r = if target == t {
                    Some(Req::property(to, prop, ATOM, 32, &words(&[t, utf, plain, STRING])))
                } else if [utf, plain, STRING].contains(&target) && self.clip.len() <= CLIP {
                    let latin: Vec<u8> = self.clip.chars().map(|c| if (c as u32) < 256 { c as u8 } else { b'?' }).collect();
                    Some(Req::property(to, prop, target, 8, if target == STRING { &latin } else { self.clip.as_bytes() }))
                } else {
                    None
                };
                let ok = r.is_some();
                if let Some(r) = r {
                    self.send(r);
                }
                self.send(Req::new(25, 0).u(to).u(0).b(&words(&[31, time, to, sel, target, if ok { prop } else { 0 }, 0, 0])));
            }
            33 => {
                let (win, kind) = (u(4), u(8));
                let (state, full, close, surface, front) = (self.a(A::NetState), self.a(A::Full), self.a(A::Close), self.a(A::Surface), self.a(A::Active));
                if kind == surface {
                    if let Some(w) = self.win(win) {
                        (w.surface, w.taken) = (u(12), false);
                    }
                } else if kind == state && [u(16), u(20)].contains(&full) {
                    let (ww, h) = (self.size.0 as i32, self.size.1 as i32);
                    if let Some(w) = self.win(win) {
                        w.full = match u(12) { 0 => false, 1 => true, _ => !w.full };
                        let on = w.full;
                        if on {
                            (w.at[2], w.at[3]) = (ww, h);
                        }
                        self.send(Req::property(win, state, ATOM, 32, &words(&[full][..on as usize])));
                        self.place(win);
                    }
                } else if kind == close {
                    self.close(win);
                } else if kind == front {
                    if let Some(w) = self.win(win) {
                        w.new = true;
                    }
                }
            }
            _ => {}
        }
    }
}

impl Session {
    /// Qualcuno cerca X11 e nessuno risponde: se l'app ha `Xwayland`, parte adesso. Vero: aspettare.
    pub(crate) fn wake_x11(&mut self, w: &mut World) -> bool {
        if self.screen.size.0 > 0 && self.xwm.pid == 0 {
            self.xwm.pid = self.launch(w, "/usr/bin/Xwayland :0 -rootless -ac -noreset -shm -nolisten tcp", true).unwrap_or(-1);
        }
        self.procs.get(&self.xwm.pid).is_some_and(|p| p.zombie.is_none())
    }

    /// Un giro del gestore: le finestre nuove diventano finestre della scrivania.
    pub(crate) fn xwm(&mut self) -> bool {
        if !self.xwm.turn(&mut self.screen) && self.xwm.wins.iter().all(|w| w.surface == 0 || w.taken && !w.new) {
            return false;
        }
        self.adopt()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un server finto: accoglie, dà i numeri agli atomi, e chiede di aprire una finestra.
    #[test]
    fn apre_una_finestra() {
        let [(r, y), (s, x)] = sys::socket(1, false);
        let (mut wm, mut sc) = (Wm::start(1, r, y, (800, 600)), Screen::default());
        let put = |b: &[u32]| x.0.borrow_mut().buf.extend(words(b));
        let sent = || {
            let b: Vec<u8> = s.0.borrow_mut().buf.drain(..).collect();
            let (mut v, mut at) = (Vec::new(), 0);
            while at < b.len() {
                let n = 4 * le(&b, at + 2, 2) as usize;
                v.push(b[at..at + n].to_vec());
                at += n;
            }
            v
        };
        assert_eq!(s.0.borrow_mut().buf.drain(..).count(), 12);
        // Un formato e uno schermo: la finestra di fondo è la 77.
        put(&[1 | 11 << 16, 11 << 16, 0, 0x20_0000, 0x1F_FFFF, 0, 0, 1 << 8 | 1, 0, 0, 0, 0, 77]);
        assert!(wm.turn(&mut sc));
        let ask = sent();
        assert_eq!(ask.len(), ATOMS.len() + 2);
        for (i, a) in ask.iter().enumerate() {
            put(&[1 | (i as u32 + 1) << 16, 0, if a[0] == 16 { 100 + i as u32 } else { 1 | 140 << 8 }, 0, 0, 0, 0, 0]);
        }
        wm.turn(&mut sc);
        let r = sent();
        assert_eq!((r[0][0], le(&r[0], 4, 4), le(&r[0], 12, 4)), (2, 77, 3 << 19));
        // Nasce, vuole aprirsi, e dice qual è la sua superficie.
        put(&[16, 77, 9, 0, 300 | 200 << 16, 0, 0, 0]);
        put(&[20, 77, 9, 0, 0, 0, 0, 0]);
        put(&[33 | 32 << 8, 9, 100, 5, 0, 0, 0, 0]);
        wm.turn(&mut sc);
        assert!(sent().iter().any(|r| r[0] == 8 && le(r, 4, 4) == 9));
        assert_eq!((wm.wins[0].surface, wm.wins[0].at, wm.wins[0].taken), (5, [0, 0, 300, 200], false));
        // Non sa chiudersi da sola: la chiude il server.
        wm.close(9);
        assert_eq!(sent()[0][0], 113);
        // Quello che arriva rotto non ferma niente.
        x.0.borrow_mut().buf.extend([255; 4096]);
        wm.turn(&mut sc);
    }
}
