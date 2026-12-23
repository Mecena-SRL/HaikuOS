//! Quello che fa chi guarda: puntatore, rotella e tasti diventano gli eventi che la pagina si aspetta; poi, se nessuno
//! li ferma, quello che un elemento fa da sé (prende il fuoco, scrive, apre un menu, scorre).
use super::*;
use crate::field;
use crate::layout::{self, byte, units};
use event::{BUBBLES, CANCEL};

const BOTH: u16 = BUBBLES | CANCEL;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Mods {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub meta: bool,
}

/// Un gesto. Posizioni in px della finestra; i tasti del puntatore sono 0 sinistro, 1 centrale, 2 destro; quelli della
/// tastiera hanno i nomi di `KeyboardEvent.key`.
#[derive(Debug, Clone, Copy)]
pub enum Act<'a> {
    Move(f64, f64),
    /// Il puntatore è uscito dalla finestra.
    Leave,
    Down(f64, f64, i32),
    Up(f64, f64, i32),
    Wheel(f64, f64, f64, f64),
    Key(&'a str),
    Copy,
    Cut,
    Paste(&'a str),
    /// Nome e password, da scrivere nei loro campi.
    Login(&'a str, &'a str),
}

/// Quello che serve chiedere a chi ospita la pagina: le voci di un menu, dei file.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Ask {
    Menu(NodeId),
    File(NodeId),
}

/// Cosa si muove col tasto premuto.
#[derive(Default)]
enum Drag {
    #[default]
    None,
    /// La scelta in un campo: da che pezzo è partita, e quanti clic (2 = a parole).
    Text(NodeId, (u32, u32), i32),
    /// Un cursore a scorrimento, e il valore che aveva.
    Range(NodeId, String),
    /// Un elenco che mostra più voci, e quelle che erano scelte.
    List(NodeId, Vec<NodeId>),
    /// Un elemento `draggable`: da dove, i dati che porta, su chi è (vero = appena arrivato), e se lì si può lasciare.
    Thing(NodeId, (f64, f64), Option<O>, Option<(NodeId, bool)>, bool),
}

/// Puntatore e tastiera fra un gesto e l'altro.
#[derive(Default)]
pub struct Hand {
    pub at: Option<(f64, f64)>,
    step: (f64, f64),
    pub mods: Mods,
    over: Option<NodeId>,
    /// Tasti premuti (1 sinistro, 2 destro, 4 centrale), e l'elemento su cui si è premuto.
    held: i32,
    down: Option<NodeId>,
    /// Da dove riparte Tab quando nessuno ha il fuoco: l'ultimo punto premuto, o chi l'aveva.
    pub start: Option<NodeId>,
    /// L'ultimo clic: ora, posto, tasto, e quanti di fila.
    last: (f64, f64, f64, i32, i32),
    /// Fermato `pointerdown`, gli eventi `mouse…` tacciono fino al rilascio.
    quiet: bool,
    /// Chi vuole tutti gli eventi del puntatore (`setPointerCapture`), e chi li ha: cambia al gesto dopo.
    pub caught: Option<NodeId>,
    grip: Option<NodeId>,
    drag: Drag,
    /// Annulla e ripeti, del campo `of`: testo e scelta. `run` = si sta scrivendo di fila.
    of: Option<NodeId>,
    done: Vec<(String, u32, u32)>,
    undone: Vec<(String, u32, u32)>,
    run: bool,
    /// La colonna a cui tornano le frecce su e giù.
    goal: Option<f32>,
    /// Da quando il cursore è fermo.
    pub since: f64,
    /// `autofocus` è già servito.
    pub begun: bool,
    /// Il testo negli appunti del sistema, per Ctrl+V.
    pub board: String,
    /// Il campo dell'accesso già riempito dal sistema.
    pub filled: Option<NodeId>,
}

impl Hand {
    /// L'elemento sotto il puntatore.
    pub fn over(&self) -> Option<NodeId> {
        self.over
    }
    pub fn mark(&self, st: &mut Vec<O>) {
        if let Drag::Thing(_, _, Some(o), ..) = self.drag {
            st.push(o);
        }
    }
}

/// `code` e `keyCode` di un tasto.
fn code(k: &str) -> (String, i32) {
    const NAMED: &[(&str, i32)] = &[
        ("Backspace", 8), ("Tab", 9), ("Enter", 13), ("Escape", 27), ("PageUp", 33), ("PageDown", 34), ("End", 35), ("Home", 36), ("ArrowLeft", 37), ("ArrowUp", 38), ("ArrowRight", 39), ("ArrowDown", 40), ("Insert", 45), ("Delete", 46),
    ];
    const SIGNS: &[(&str, &str, i32)] = &[
        (" ", "Space", 32), (";:", "Semicolon", 186), ("=+", "Equal", 187), (",<", "Comma", 188), ("-_", "Minus", 189), (".>", "Period", 190), ("/?", "Slash", 191), ("`~", "Backquote", 192), ("[{", "BracketLeft", 219), ("\\|", "Backslash", 220), ("]}", "BracketRight", 221), ("'\"", "Quote", 222),
    ];
    if let Some(x) = NAMED.iter().find(|x| x.0 == k) {
        return (k.into(), x.1);
    }
    if let Some(n) = k.strip_prefix('F').and_then(|n| n.parse::<i32>().ok()) {
        return (k.into(), 111 + n);
    }
    match k.chars().next() {
        Some(c) if c.is_ascii_alphabetic() => (alloc::format!("Key{}", c.to_ascii_uppercase()), c.to_ascii_uppercase() as i32),
        Some(c) if c.is_ascii_digit() => (alloc::format!("Digit{c}"), c as i32),
        Some(c) if ")!@#$%^&*(".contains(c) => {
            let i = ")!@#$%^&*(".find(c).unwrap_or(0);
            (alloc::format!("Digit{i}"), 48 + i as i32)
        }
        _ => SIGNS.iter().find(|x| x.0.contains(k)).map_or((String::new(), 0), |x| (x.1.into(), x.2)),
    }
}

/// Il posto accanto a `i`: un segno intero, con i suoi accenti.
fn near(t: &str, i: usize, ahead: bool) -> usize {
    let tail = |c: char| matches!(c as u32, 0x300..=0x36f | 0x200d | 0xfe00..=0xfe0f | 0x1f3fb..=0x1f3ff);
    let mut ends = t.char_indices().map(|c| (c.0, tail(c.1))).chain([(t.len(), false)]).filter(|c| !c.1).map(|c| c.0);
    if ahead { ends.find(|e| *e > i).unwrap_or(t.len()) } else { ends.take_while(|e| *e < i).last().unwrap_or(0) }
}
/// La parola prima o dopo `i`.
fn word(t: &str, i: usize, ahead: bool) -> usize {
    let is = |c: &char| c.is_alphanumeric() || *c == '_';
    if ahead {
        let skip = t[i..].find(|c| is(&c)).map_or(t.len(), |k| i + k);
        t[skip..].find(|c| !is(&c)).map_or(t.len(), |k| skip + k)
    } else {
        let skip = t[..i].rfind(|c| is(&c)).map_or(0, |k| k + 1);
        t[..skip.min(i)].char_indices().rev().take_while(|c| is(&c.1)).last().map_or(skip.min(i), |c| c.0)
    }
}
/// Il pezzo attorno a `i` scelto con `clicks` clic: niente, una parola, la riga.
fn piece(t: &str, i: usize, clicks: i32) -> (usize, usize) {
    match clicks {
        1 => (i, i),
        2 => {
            let kind = |c: char| if c.is_alphanumeric() || c == '_' { 0 } else if c == ' ' { 1 } else { 2 };
            let Some(k) = t[i..].chars().next().or(t[..i].chars().next_back()).map(kind) else { return (i, i) };
            let from = t[..i].char_indices().rev().take_while(|c| kind(c.1) == k).last().map_or(i, |c| c.0);
            (from, t[i..].find(|c| kind(c) != k).map_or(t.len(), |e| i + e))
        }
        _ => (t[..i].rfind('\n').map_or(0, |k| k + 1), t[i..].find('\n').map_or(t.len(), |k| i + k)),
    }
}

impl Interp {
    /// Un gesto di chi guarda. Vero = è servito alla pagina: chi la ospita non deve farne altro.
    pub fn input(&mut self, a: Act, m: Mods) -> bool {
        let base = self.temps.len();
        self.fresh();
        self.host.hand.mods = m;
        if !matches!(a, Act::Move(..) | Act::Leave) {
            self.host.acted = true;
            self.host.hand.since = self.now_ms;
        }
        let used = match a {
            Act::Move(x, y) => self.moving(x, y),
            Act::Leave => {
                self.go(None, false);
                false
            }
            Act::Down(x, y, b) => self.press(x, y, b),
            Act::Up(x, y, b) => self.release(x, y, b),
            Act::Wheel(x, y, dx, dy) => self.wheel(x, y, dx, dy),
            Act::Key(k) => self.strike(k),
            Act::Copy => self.copy(false),
            Act::Cut => self.copy(true),
            Act::Paste(s) => self.paste(s),
            Act::Login(user, secret) => self.sign_in(user, secret),
        };
        self.checkpoint();
        self.temps.truncate(base);
        used
    }

    // ── Puntatore ─────────────────────────────────────────────────────────────────────────

    /// Dall'elemento alla radice.
    fn chain(&self, n: Option<NodeId>) -> Vec<NodeId> {
        core::iter::successors(n, |n| self.host.doc.parent(*n)).filter(|n| self.host.doc.element(*n).is_some()).collect()
    }
    fn mouse(&mut self, button: i32, count: i32, to: Option<NodeId>) -> Vec<(&'static str, Value)> {
        let to = self.node_val(to);
        let h = &self.host.hand;
        let ((x, y), m, held) = (h.at.unwrap_or_default(), h.mods, h.held);
        let num = |k: &'static str, v: f64| (k, Value::num(v));
        alloc::vec![
            ("view", self.global.into()), ("detail", Value::Int(count)), num("screenX", x), num("screenY", y), num("clientX", x), num("clientY", y),
            ("ctrlKey", m.ctrl.into()), ("shiftKey", m.shift.into()), ("altKey", m.alt.into()), ("metaKey", m.meta.into()),
            ("button", Value::Int(button)), ("buttons", Value::Int(held)), ("relatedTarget", to), num("movementX", h.step.0), num("movementY", h.step.1),
            ("pointerId", Value::Int(1)), num("pressure", if held != 0 { 0.5 } else { 0.0 }), ("pointerType", "mouse".into()), ("isPrimary", true.into()),
        ]
    }
    /// Uno stato (`:hover`, o `:active` con `press`) passa a questi elementi: gli stili si rifanno solo se a qualcuno
    /// importa.
    fn under(&mut self, v: Vec<NodeId>, press: bool) {
        let h = &mut self.host;
        let mut v = v;
        for i in 0..v.len() {
            // un'etichetta porta con sé il suo campo
            if let Some(t) = Some(v[i]).filter(|l| h.is_html(*l, "label")).and_then(|l| h.doc.label_target(l)).filter(|t| !v.contains(t)) {
                v.push(t);
            }
        }
        let old = core::mem::replace(if press { &mut h.active } else { &mut h.hover }, v);
        let new = if press { &h.active } else { &h.hover };
        let odd: Vec<NodeId> = old.iter().filter(|n| !new.contains(n)).chain(new.iter().filter(|n| !old.contains(n))).copied().collect();
        if !odd.is_empty() && h.show.engine.as_ref().is_some_and(|e| e.reacts(&h.doc, &h.state(), &odd, press)) {
            h.touch();
        }
    }
    /// Il puntatore arriva in un punto; con `still` è la pagina che gli si è mossa sotto.
    pub fn go(&mut self, at: Option<(f64, f64)>, still: bool) {
        let old = core::mem::replace(&mut self.host.hand.at, at);
        self.host.hand.step = old.zip(at).map_or((0.0, 0.0), |(a, b)| (b.0 - a.0, b.1 - a.1));
        self.grab();
        let held = self.host.hand.grip.filter(|n| self.host.live(*n));
        let to = held.or_else(|| at.and_then(|(x, y)| self.hit(x, y).first().copied()));
        let from = core::mem::replace(&mut self.host.hand.over, to).filter(|n| self.host.live(*n));
        let (was, now) = (self.chain(from), self.chain(to));
        if was != now {
            self.under(now.clone(), false);
        }
        let twins: &[(&str, &str, i32)] = &[("PointerEvent", "pointer", -1), ("MouseEvent", "mouse", 0)];
        let twins = &twins[..if self.host.hand.quiet { 1 } else { 2 }];
        let say = |it: &mut Self, w: &(&str, &str, i32), n: NodeId, what: &str, fl: u16, other: Option<NodeId>| {
            if it.host.live(n) && (fl != 0 || it.listens(n)) {
                let e = it.mouse(w.2, 0, other);
                it.send(n, w.0, &alloc::format!("{}{what}", w.1), fl, &e);
            }
        };
        for w in twins.iter().filter(|_| from != to) {
            if let Some(n) = from {
                say(self, w, n, "out", BOTH, to);
                was.iter().filter(|n| !now.contains(n)).for_each(|n| say(self, w, *n, "leave", 0, to));
            }
            if let Some(n) = to {
                say(self, w, n, "over", BOTH, from);
                now.iter().rev().filter(|n| !was.contains(n)).for_each(|n| say(self, w, *n, "enter", 0, from));
            }
        }
        if let Some(n) = to.filter(|_| !still) {
            twins.iter().for_each(|w| say(self, w, n, "move", BOTH, None));
        }
    }
    fn moving(&mut self, x: f64, y: f64) -> bool {
        if matches!(self.host.hand.drag, Drag::Thing(..)) && self.carry(x, y) {
            return true;
        }
        self.go(Some((x, y)), false);
        match &self.host.hand.drag {
            Drag::Text(n, from, clicks) => {
                let (n, from, clicks) = (*n, *from, *clicks);
                self.stretch(n, from, clicks, x, y);
            }
            Drag::Range(n, _) => {
                let n = *n;
                self.slide(n, x);
            }
            Drag::List(n, _) => {
                let n = *n;
                self.mark_option(n);
            }
            _ => return false,
        }
        true
    }
    /// Un comando spento non riceve i clic.
    fn asleep(&self, n: NodeId) -> bool {
        self.chain(Some(n)).into_iter().any(|k| self.disabled(k) && !self.host.is_html(k, "fieldset"))
    }
    fn press(&mut self, x: f64, y: f64, b: i32) -> bool {
        self.go(Some((x, y)), self.host.hand.at == Some((x, y)));
        let now = self.now_ms;
        let h = &mut self.host.hand;
        let again = h.last.3 == b && now - h.last.0 < 500.0 && (h.last.1 - x).abs() < 5.0 && (h.last.2 - y).abs() < 5.0;
        h.last = (now, x, y, b, if again { h.last.4 + 1 } else { 1 });
        let (first, clicks) = (h.held == 0, h.last.4);
        h.held |= [1, 4, 2][b.clamp(0, 2) as usize];
        h.drag = Drag::None;
        h.down = h.over;
        let Some(t) = h.over else { return false };
        h.start = Some(t);
        let e = self.mouse(b, 0, None);
        let ok = self.send(t, "PointerEvent", if first { "pointerdown" } else { "pointermove" }, BOTH, &e);
        self.host.hand.quiet |= first && !ok;
        let e = self.mouse(b, clicks, None);
        let ok = self.host.hand.quiet || self.asleep(t) || self.send(t, "MouseEvent", "mousedown", BOTH, &e);
        let v = self.chain(Some(t));
        self.under(v, true);
        if ok && self.host.live(t) {
            self.take(t, (x, y), b, clicks);
        }
        b == 2 && self.host.live(t) && {
            let e = self.mouse(2, 0, None);
            !self.send(t, "PointerEvent", "contextmenu", BOTH, &e)
        }
    }
    /// I riquadri aperti si chiudono quando si clicca altrove, tranne che sul loro bottone.
    fn dismiss(&mut self) {
        let v: Vec<NodeId> = self.chain(self.host.hand.down).into_iter().chain(self.chain(self.host.hand.over)).collect();
        let own: Vec<NodeId> = v.iter().filter_map(|n| self.host.attr(*n, "popovertarget")).filter_map(|id| self.host.by_id(id)).collect();
        let open: Vec<NodeId> = self.host.doc.top.iter().filter(|p| !p.1 && !v.contains(&p.0) && !own.contains(&p.0) && self.host.attr(p.0, "popover") != Some("manual")).map(|p| p.0).collect();
        open.into_iter().for_each(|n| self.popover(n, Some(false)));
    }
    /// Quello che succede da sé quando si preme: il fuoco, il cursore, l'inizio di un trascinamento.
    fn take(&mut self, t: NodeId, at: (f64, f64), b: i32, clicks: i32) {
        let v = self.chain(Some(t));
        let f = v.iter().copied().find(|n| self.focusable(*n));
        self.host.ring = false;
        self.set_focus(f);
        let thing = v.iter().copied().find(|n| self.host.attr(*n, "draggable").is_some_and(|d| d.eq_ignore_ascii_case("true")));
        let Some(n) = f.filter(|n| self.host.focus == Some(*n)) else {
            if let Some(n) = thing.filter(|_| b == 0) {
                self.host.hand.drag = Drag::Thing(n, at, None, None, false);
            }
            return;
        };
        let Some(e) = self.host.doc.element(n) else { return };
        let (typed, kind) = (field::typed(e), if e.is_html("input") { field::kind(e) } else { "" });
        if typed {
            let Some(k) = self.spot(n, at.0, at.1) else { return };
            let (from, to, back) = form::selection(self, n);
            if b == 2 && (from..=to).contains(&k) && from < to {
                return;
            }
            let start = if self.host.hand.mods.shift { if back { to } else { from } } else { k };
            let from = if clicks > 1 { self.around(n, start, clicks) } else { (start, start) };
            self.host.hand.drag = Drag::Text(n, from, clicks);
            self.stretch(n, from, clicks, at.0, at.1);
        } else if b == 0 && kind == "range" {
            self.host.hand.drag = Drag::Range(n, self.host.doc.value(n).into_owned());
            self.capture(n, true);
            self.slide(n, at.0);
        } else if b == 0 && self.host.is_html(n, "select") {
            if self.rows(n) {
                self.host.hand.drag = Drag::List(n, self.host.doc.chosen(n));
                self.mark_option(n);
            } else {
                self.host.ask = Some(Ask::Menu(n));
            }
        } else if let Some(n) = thing.filter(|_| b == 0) {
            self.host.hand.drag = Drag::Thing(n, at, None, None, false);
        }
    }
    fn release(&mut self, x: f64, y: f64, b: i32) -> bool {
        let drag = core::mem::take(&mut self.host.hand.drag);
        if let Drag::Thing(n, _, Some(d), over, ok) = drag {
            self.host.hand.held = 0;
            if let Some((o, fresh)) = over {
                let ok = if fresh { self.pull(o, "dragover", d, None) } else { ok };
                self.pull(o, if ok { "drop" } else { "dragleave" }, d, None);
            }
            self.pull(n, "dragend", d, None);
            self.under(Vec::new(), true);
            self.go(Some((x, y)), true);
            return true;
        }
        self.go(Some((x, y)), self.host.hand.at == Some((x, y)));
        let h = &mut self.host.hand;
        h.held &= ![1, 4, 2][b.clamp(0, 2) as usize];
        let (last, quiet, clicks, down) = (h.held == 0, h.quiet, h.last.4, h.down);
        if let Some(t) = h.over {
            let e = self.mouse(b, 0, None);
            self.send(t, "PointerEvent", if last { "pointerup" } else { "pointermove" }, BOTH, &e);
            if !quiet && !self.asleep(t) {
                let e = self.mouse(b, clicks, None);
                self.send(t, "MouseEvent", "mouseup", BOTH, &e);
            }
        }
        self.under(Vec::new(), true);
        match drag {
            Drag::Range(n, was) if self.host.live(n) && self.host.doc.value(n) != was => drop(self.tell(n, "change", BUBBLES)),
            Drag::List(n, was) if self.host.live(n) && self.host.doc.chosen(n) != was => self.chose(n),
            _ => {}
        }
        self.dismiss();
        let to = self.chain(self.host.hand.over);
        if last {
            self.host.hand.quiet = false;
            self.host.hand.caught = None;
            self.grab();
        }
        let used = self.click_on(down, &to, b, clicks);
        if last && self.host.hand.at == Some((x, y)) {
            self.go(Some((x, y)), true);
        }
        used
    }
    /// Il clic va all'elemento che contiene i due punti, quello premuto e quello lasciato.
    fn click_on(&mut self, down: Option<NodeId>, to: &[NodeId], b: i32, clicks: i32) -> bool {
        let Some(n) = self.chain(down).into_iter().find(|n| to.contains(n)).filter(|n| !self.asleep(*n)) else { return false };
        let init = self.mouse(b, clicks, None);
        let e = self.new_event("PointerEvent", if b == 0 { "click" } else { "auxclick" }, BOTH, &init);
        if b == 0 {
            self.click_with(n, e);
            if clicks % 2 == 0 && self.host.live(n) {
                self.send(n, "MouseEvent", "dblclick", BOTH, &init);
            }
            return true;
        }
        let o = self.wrap(n);
        let href = self.dispatch(e, o).then(|| self.link_at(Some(n))).flatten();
        if let (1, Some(u)) = (b, href) {
            self.open_link(&u, true, None);
            return true;
        }
        false
    }
    /// Un clic di chi guarda che arriva per un'altra strada: l'etichetta di un campo, un tasto.
    pub fn tap(&mut self, n: NodeId, count: i32) {
        if self.disabled(n) || !self.host.live(n) {
            return;
        }
        let e = self.mouse(0, count, None);
        let e = self.new_event("PointerEvent", "click", BOTH, &e);
        self.click_with(n, e);
    }
    /// Quanti clic di fila si sono fatti.
    pub fn clicks(&self) -> i32 {
        self.host.hand.last.4
    }
    /// `setPointerCapture`: tutti gli eventi del puntatore vanno a un elemento finché si tiene premuto.
    pub fn capture(&mut self, n: NodeId, on: bool) {
        if on != (self.host.hand.caught == Some(n)) && !(on && self.host.hand.held == 0) {
            self.host.hand.caught = on.then_some(n);
        }
    }
    fn grab(&mut self) {
        let want = self.host.hand.caught;
        let old = core::mem::replace(&mut self.host.hand.grip, want);
        for (n, ty) in [(old, "lostpointercapture"), (want, "gotpointercapture")] {
            if let Some(n) = n.filter(|n| old != want && self.host.live(*n)) {
                let e = self.mouse(if self.host.hand.held == 0 { 0 } else { -1 }, 0, None);
                self.send(n, "PointerEvent", ty, BUBBLES, &e);
            }
        }
    }
    /// Il collegamento che contiene un elemento (quello sotto il puntatore, se non si dice quale).
    pub fn link_at(&self, n: Option<NodeId>) -> Option<String> {
        let v = self.chain(n.or(self.host.hand.over));
        let href = v.into_iter().find_map(|n| self.host.doc.element(n).filter(|e| matches!(&*e.name, "a" | "area")).and_then(|e| e.attr("href").or(e.attr("xlink:href"))))?;
        Some(self.host.resolve(href)?.as_string())
    }
    /// Forma del puntatore: 0 di sempre, 1 mano, 2 testo, 3 freccia, 4 spostamento, 5 vietato.
    pub fn shape(&self) -> u8 {
        self.host.hand.over.and_then(|n| self.host.show.styles.get(n)).map_or(0, |s| s.cursor)
    }
    /// I campi di un accesso: il nome e la password (uno dei due può mancare, quando si chiedono uno alla volta).
    pub fn login(&self) -> Option<(Option<NodeId>, Option<NodeId>)> {
        let h = &self.host;
        let v: Vec<NodeId> = h.doc.walk(Document::ROOT).filter(|n| h.is_html(*n, "input") && self.writable(*n) && h.bare(*n).is_some()).collect();
        let kind = |n: NodeId| h.doc.element(n).map_or("", field::kind);
        if let Some(i) = v.iter().position(|n| kind(*n) == "password") {
            let form = h.doc.form_of(v[i]);
            let user = v[..i].iter().rev().copied().find(|n| matches!(kind(*n), "text" | "email" | "tel") && h.doc.form_of(*n) == form);
            return Some((user, Some(v[i])));
        }
        let user = v.into_iter().find(|n| h.attr(*n, "autocomplete").is_some_and(|a| a.split_ascii_whitespace().any(|t| t.eq_ignore_ascii_case("username"))))?;
        Some((Some(user), None))
    }
    fn sign_in(&mut self, user: &str, secret: &str) -> bool {
        let Some((u, p)) = self.login() else { return false };
        let was = self.host.focus;
        self.host.hand.filled = p.or(u);
        for (n, s) in [(u, user), (p, secret)] {
            let Some(n) = n.filter(|n| !s.is_empty() && self.host.live(*n)) else { continue };
            self.set_focus(Some(n));
            let end = units(&self.host.doc.written(n));
            self.choose(n, 0, end, false);
            self.put_chosen(n, s, "insertReplacementText");
        }
        // chi scriveva altrove continua lì; se no resta sulla password, e Invio manda
        if let Some(n) = was.filter(|n| self.host.live(*n)) {
            self.set_focus(Some(n));
        }
        true
    }
    /// Si sta scrivendo in un campo.
    pub fn writing(&self) -> bool {
        self.host.focus.is_some_and(|n| self.writable(n))
    }
    /// Quello che si può premere nella parte di pagina che si vede, dall'alto: riquadri di collegamenti, bottoni e campi,
    /// in px della finestra (chi non ha un puntatore li sceglie coi numeri).
    pub fn targets(&self) -> Vec<layout::Rect> {
        let h = &self.host;
        let (page, v) = (&h.show.page, h.view());
        let mut links: Vec<&layout::Link> = Vec::new();
        for l in &page.links {
            if !links.iter().any(|k| k.href == l.href) {
                links.push(l);
            }
        }
        let links = links.into_iter().map(|l| {
            let d = page.shift(l.place, &v);
            layout::Rect { x: l.rect.x + d.0, y: l.rect.y + d.1, ..l.rect }
        });
        let rest = h.doc.walk(Document::ROOT).filter(|n| self.focusable(*n) && !h.is_html(*n, "a")).filter_map(|n| page.box_of(n, &v));
        let mut all: Vec<layout::Rect> = links.chain(rest).map(|r| layout::Rect { y: r.y - h.show.scroll, ..r }).filter(|r| r.w > 0.0 && r.h > 0.0 && r.y >= 0.0 && r.y < h.viewport.1).collect();
        all.sort_by(|a, b| (a.y, a.x).partial_cmp(&(b.y, b.x)).unwrap_or(core::cmp::Ordering::Equal));
        all
    }
    fn wheel(&mut self, x: f64, y: f64, dx: f64, dy: f64) -> bool {
        self.go(Some((x, y)), self.host.hand.at == Some((x, y)));
        let Some(t) = self.host.hand.over else { return false };
        let mut e = self.mouse(0, 0, None);
        e.extend([("deltaX", Value::num(dx)), ("deltaY", Value::num(dy))]);
        if !self.send(t, "WheelEvent", "wheel", BOTH, &e) {
            return true;
        }
        let (dx, dy) = if self.host.hand.mods.shift && dx == 0.0 { (dy, 0.0) } else { (dx, dy) };
        self.host.layout();
        let h = &self.host;
        let who = h.show.page.scroller_at(x as f32, y as f32 + h.show.scroll, &h.view(), dx as f32, dy as f32).map(|s| s.node);
        self.scroll_by(who, dx, dy)
    }
    /// Scorre un riquadro, o la pagina se non è bloccata. Vero = si è mosso qualcosa.
    fn scroll_by(&mut self, n: Option<NodeId>, dx: f64, dy: f64) -> bool {
        let h = &self.host;
        let shut = |n: Option<NodeId>| n.and_then(|n| h.show.styles.get(n)).map_or(0, |s| s.overflow[1]);
        // `overflow: hidden` sulla pagina: la muovono solo gli script
        if n.is_none() && (shut(h.html()) == 1 || shut(h.html()) == 0 && shut(h.body()) == 1) {
            return false;
        }
        let at = self.scroll_of(n.unwrap_or(Document::ROOT));
        self.scroll_to(n, Some(at.0 + dx), Some(at.1 + dy));
        self.scroll_of(n.unwrap_or(Document::ROOT)) != at
    }

    // ── Trascinare un elemento ────────────────────────────────────────────────────────────

    fn pull(&mut self, n: NodeId, ty: &str, d: O, to: Option<NodeId>) -> bool {
        let mut e = self.mouse(0, 0, to);
        e.push(("dataTransfer", d.into()));
        self.host.live(n) && !self.send(n, "DragEvent", ty, if matches!(ty, "dragend" | "dragleave") { BUBBLES } else { BOTH }, &e)
    }
    /// Un elemento `draggable` si muove col puntatore. Falso = non è ancora partito.
    fn carry(&mut self, x: f64, y: f64) -> bool {
        let Drag::Thing(n, from, data, over, _) = self.host.hand.drag else { return false };
        let d = match data {
            Some(d) => d,
            None if (x - from.0).abs() + (y - from.1).abs() < 4.0 => return false,
            None => {
                let Ok(Value::Obj(d)) = self.js(window::JS_WINDOW, "transfer", &Value::Undef, &[]) else { return false };
                self.hold(&d.into());
                self.go(Some((x, y)), false);
                self.host.hand.drag = Drag::None;
                if self.pull(n, "dragstart", d, None) || !self.host.live(n) {
                    return true;
                }
                let e = self.mouse(-1, 0, None);
                self.send(n, "PointerEvent", "pointercancel", BUBBLES, &e);
                d
            }
        };
        self.host.hand.at = Some((x, y));
        self.host.hand.drag = Drag::Thing(n, from, Some(d), over, false);
        let to = self.hit(x, y).first().copied();
        // appena arrivati su un elemento il primo `dragover` aspetta il movimento dopo, che non ha `drag`
        let old = over.map(|o| o.0);
        if to != old || over.is_none_or(|o| !o.1) {
            self.pull(n, "drag", d, None);
        }
        let ok = if to == old {
            to.is_some_and(|t| self.pull(t, "dragover", d, None))
        } else {
            let ok = to.is_some_and(|t| self.pull(t, "dragenter", d, old));
            if let Some(o) = old {
                self.pull(o, "dragleave", d, to);
            }
            ok
        };
        self.host.hand.drag = Drag::Thing(n, from, Some(d), to.map(|t| (t, to != old)), ok);
        true
    }

    // ── Testo nei campi ───────────────────────────────────────────────────────────────────

    /// Il carattere di un campo più vicino a un punto della finestra.
    fn spot(&mut self, n: NodeId, x: f64, y: f64) -> Option<u32> {
        self.host.layout();
        let h = &self.host;
        let (e, d) = h.show.page.edit(n, &h.view())?;
        Some(e.at(x as f32 - d.0, y as f32 + h.show.scroll - d.1))
    }
    fn around(&self, n: NodeId, k: u32, clicks: i32) -> (u32, u32) {
        let t = self.host.doc.written(n);
        let (a, b) = piece(&t, byte(&t, k), clicks);
        (units(&t[..a]), units(&t[..b]))
    }
    /// La scelta va da `from` al punto.
    fn stretch(&mut self, n: NodeId, from: (u32, u32), clicks: i32, x: f64, y: f64) {
        let Some(k) = self.spot(n, x, y) else { return };
        let to = if clicks > 1 { self.around(n, k, clicks) } else { (k, k) };
        self.choose(n, from.0.min(to.0), from.1.max(to.1), to.0 < from.0);
    }
    /// Cambia la scelta in un campo e la tiene in vista.
    fn choose(&mut self, n: NodeId, a: u32, b: u32, back: bool) {
        let old = self.host.doc.fields.get(&n).map(|f| f.sel);
        self.host.hand.run = false;
        if old != Some((a, b, back)) {
            self.host.doc.field_mut(n).sel = (a, b, back);
            self.host.touch();
            self.tell(n, "selectionchange", BUBBLES);
            if a != b {
                self.tell(n, "select", BUBBLES);
            }
        }
        self.reveal(n);
    }
    /// Scorre un campo fin dove si vede il cursore.
    fn reveal(&mut self, n: NodeId) {
        self.host.layout();
        let h = &self.host;
        let (page, v, sel) = (&h.show.page, h.view(), h.doc.fields.get(&n).map_or((0, 0, false), |f| f.sel));
        let (Some((e, _)), Some(s)) = (page.edit(n, &v), page.scrollers.iter().find(|s| s.node == n)) else { return };
        let ((x, y), at) = (e.place(if sel.2 { sel.0 } else { sel.1 }), v.of(s));
        let fit = |p: f32, size: f32, room: f32, at: f32| at.min(p).max(p + size - room) as f64;
        let to = (fit(x - s.rect.x, 1.0, s.rect.w, at.0), fit(y - s.rect.y, e.h, s.rect.h, at.1));
        self.scroll_to(Some(n), Some(to.0), Some(to.1));
    }
    /// Mette `s` al posto di un pezzo del testo (in byte), se la pagina non si oppone.
    fn type_over(&mut self, n: NodeId, from: usize, to: usize, s: &str, ty: &str) {
        let data = |s| Some(s).filter(|s: &&str| !s.is_empty() && ty != "insertLineBreak");
        if !self.may_input(n, data(s), ty) {
            return;
        }
        let old = self.host.doc.written(n).into_owned();
        let (from, to) = if to <= old.len() && old.is_char_boundary(from) && old.is_char_boundary(to) { (from, to) } else { (old.len(), old.len()) };
        let room = self.host.attr(n, "maxlength").and_then(|m| m.trim().parse::<u32>().ok()).map_or(u32::MAX, |m| m.saturating_sub(units(&old) - units(&old[from..to])));
        // in un numero entrano solo i segni dei numeri
        let number = self.host.doc.element(n).is_some_and(|e| e.is_html("input") && field::kind(e) == "number");
        let s: String = s.chars().filter(|c| !number || c.is_ascii_digit() || "+-.,eE".contains(*c)).collect();
        let s = &s[..byte(&s, room)];
        if s.is_empty() && from == to && ty == "insertText" {
            return;
        }
        let new = [&old[..from], s, &old[to..]].concat();
        let sel = self.host.doc.fields.get(&n).map_or((0, 0, false), |f| f.sel);
        let h = &mut self.host.hand;
        if h.of != Some(n) {
            (h.of, h.done, h.run) = (Some(n), Vec::new(), false);
        }
        h.undone.clear();
        // le lettere scritte di fila si annullano insieme, una parola per volta
        let run = ty == "insertText" && s != " ";
        if !(h.run && run) {
            h.done.push((old, sel.0, sel.1));
            let most = if new.len() > 1 << 16 { 8 } else { 100 };
            let more = h.done.len().saturating_sub(most);
            h.done.drain(..more);
        }
        h.run = run;
        let at = units(&new[..from + s.len()]);
        self.type_in(n, &new, (at, at), data(s), ty);
        self.reveal(n);
    }
    /// `beforeinput`: la pagina può opporsi.
    fn may_input(&mut self, n: NodeId, data: Option<&str>, ty: &str) -> bool {
        self.send(n, "InputEvent", "beforeinput", BOTH, &[("data", data.map_or(Value::Null, Value::from)), ("inputType", ty.into())]) && self.host.live(n)
    }
    /// Mette `s` al posto di quello che è scelto.
    pub fn put_chosen(&mut self, n: NodeId, s: &str, ty: &str) {
        let (a, b, _) = form::selection(self, n);
        let t = self.host.doc.written(n);
        let (a, b) = (byte(&t, a), byte(&t, b));
        self.type_over(n, a, b, s, ty);
    }
    fn undo(&mut self, n: NodeId, redo: bool) {
        let old = self.host.doc.written(n).into_owned();
        let sel = form::selection(self, n);
        let ty = if redo { "historyRedo" } else { "historyUndo" };
        let h = &self.host.hand;
        if h.of != Some(n) || if redo { h.undone.is_empty() } else { h.done.is_empty() } || !self.may_input(n, None, ty) {
            return;
        }
        let h = &mut self.host.hand;
        let (from, to) = if redo { (&mut h.undone, &mut h.done) } else { (&mut h.done, &mut h.undone) };
        let Some((t, a, b)) = from.pop() else { return };
        to.push((old, sel.0, sel.1));
        h.run = false;
        self.type_in(n, &t, (a, b), None, ty);
        self.reveal(n);
    }
    fn copy(&mut self, cut: bool) -> bool {
        let r = self.js(window::JS_DOM, "exec", &Value::Undef, &[if cut { "cut" } else { "copy" }.into()]);
        r.is_ok_and(|v| truthy(&v))
    }
    fn paste(&mut self, s: &str) -> bool {
        let Some(n) = self.host.focus.or(self.host.body()) else { return false };
        let o = self.wrap(n);
        if self.js(window::JS_DOM, "paste", &o.into(), &[s.into()]).is_ok_and(|v| truthy(&v)) {
            return true;
        }
        let Some(n) = self.host.focus.filter(|n| self.writable(*n)) else { return false };
        let s = s.replace("\r\n", "\n").replace('\r', "\n");
        let s = if self.host.is_html(n, "textarea") { s } else { s.trim_end_matches('\n').replace('\n', " ") };
        self.put_chosen(n, &s, "insertFromPaste");
        true
    }
    /// Un campo in cui si può scrivere adesso.
    fn writable(&self, n: NodeId) -> bool {
        self.host.doc.element(n).is_some_and(|e| field::typed(e) && e.attr("readonly").is_none()) && !self.disabled(n)
    }

    // ── Tasti ─────────────────────────────────────────────────────────────────────────────

    fn strike(&mut self, k: &str) -> bool {
        let m = self.host.hand.mods;
        let mut c = k.chars();
        let one = c.next().filter(|_| c.next().is_none());
        let text = one.filter(|_| !m.ctrl && !m.meta);
        let ((code, num), view) = (code(k), Value::from(self.global));
        let say = |it: &mut Self, ty: &str, num: i32, ch: i32| {
            let Some(n) = it.host.focus.or(it.host.body()).or(it.host.html()) else { return true };
            let init = [
                ("view", view.clone()), ("key", k.into()), ("code", code.as_str().into()), ("ctrlKey", m.ctrl.into()), ("shiftKey", m.shift.into()), ("altKey", m.alt.into()), ("metaKey", m.meta.into()),
                ("keyCode", Value::Int(num)), ("charCode", Value::Int(ch)),
            ];
            it.send(n, "KeyboardEvent", ty, BOTH, &init)
        };
        let ok = say(self, "keydown", num, 0);
        // un collegamento si apre già qui, senza `keypress`
        let link = k == "Enter" && self.host.focus.is_some_and(|n| self.host.doc.element(n).is_some_and(|e| matches!(&*e.name, "a" | "area")));
        let ch = text.map(|c| c as i32).or((k == "Enter" && !link).then_some(13));
        let ok = ok && ch.is_none_or(|c| say(self, "keypress", c, c));
        // la barra spaziatrice preme un bottone quando si lascia
        let late = k == " " && self.host.focus.is_some_and(|n| self.host.doc.element(n).is_some_and(|e| matches!(&*e.name, "button" | "summary" | "input") && !field::typed(e)));
        let used = !ok || !late && self.stroke(k, text);
        say(self, "keyup", num, 0);
        if ok && late {
            return self.stroke(k, text);
        }
        used
    }
    /// Quello che un tasto fa da sé. Vero = è servito.
    fn stroke(&mut self, k: &str, text: Option<char>) -> bool {
        let m = self.host.hand.mods;
        if let Some(n) = self.host.focus.filter(|n| !self.disabled(*n)) {
            let typed = self.host.doc.element(n).is_some_and(field::typed);
            if if typed { self.write(n, k, text) } else { self.work(n, k, text) } {
                return true;
            }
        }
        if m.ctrl || m.meta {
            return match k {
                "c" | "C" => self.copy(false),
                "a" | "A" => self.js(window::JS_DOM, "exec", &Value::Undef, &["selectall".into()]).is_ok(),
                "v" | "V" => {
                    let s = self.host.hand.board.clone();
                    self.paste(&s)
                }
                "Home" | "End" => self.travel_by(k),
                _ => false,
            };
        }
        match k {
            "Tab" => self.tab(m.shift),
            "Escape" => {
                let Some(&(n, modal)) = self.host.doc.top.last() else { return false };
                if !modal {
                    self.popover(n, Some(false));
                } else if self.tell(n, "cancel", CANCEL) {
                    self.close_dialog(n, None);
                }
                true
            }
            _ => !m.alt && self.travel_by(k),
        }
    }
    /// I tasti che scorrono: il riquadro in cui si è, o la pagina.
    fn travel_by(&mut self, k: &str) -> bool {
        self.host.layout();
        let h = &self.host;
        let page = 0.875;
        let (dx, dy) = match k {
            "ArrowDown" => (0.0, 40.0),
            "ArrowUp" => (0.0, -40.0),
            "ArrowRight" => (40.0, 0.0),
            "ArrowLeft" => (-40.0, 0.0),
            "PageUp" => (0.0, -page),
            " " if h.hand.mods.shift => (0.0, -page),
            "PageDown" | " " => (0.0, page),
            "Home" => (0.0, -1e9),
            "End" => (0.0, 1e9),
            _ => return false,
        };
        let v = self.chain(h.focus.or(h.hand.start));
        let moves = |n: &NodeId| h.show.page.scrollers.iter().find(|s| s.node == *n).is_some_and(|s| {
            let (at, max) = (h.view().of(s), s.max());
            let free = |on: bool, d: f64, at: f32, max: f32| on && (d > 0.0 && at < max - 0.5 || d < 0.0 && at > 0.5);
            free(s.axes.0, dx, at.0, max.0) || free(s.axes.1, dy, at.1, max.1)
        });
        let n = v.into_iter().find(moves);
        let tall = h.show.page.scrollers.iter().find(|s| Some(s.node) == n).map_or(h.viewport.1, |s| s.rect.h);
        self.scroll_by(n, dx, if dy.abs() == page { dy * tall as f64 } else { dy })
    }
    /// Un riquadro che scorre e non ha dentro niente da raggiungere: ci si arriva con Tab per muoverlo.
    fn bare_scroller(&self, n: NodeId) -> bool {
        let h = &self.host;
        h.show.page.scrollers.iter().any(|s| s.node == n && (s.axes.0 && s.max().0 > 0.5 || s.axes.1 && s.max().1 > 0.5)) && h.attr(n, "tabindex").is_none() && !h.doc.walk(n).any(|k| self.focusable(k))
    }
    /// Il fuoco va all'elemento dopo (o prima), nell'ordine di `tabindex`; oltre l'ultimo esce dalla pagina.
    fn tab(&mut self, back: bool) -> bool {
        self.host.layout();
        let h = &self.host;
        let scope = h.doc.top.iter().rev().find(|t| t.1).map_or(Document::ROOT, |t| t.0);
        let seen = |n: NodeId| h.show.styles.get(n).is_some_and(|s| !s.visibility_hidden) && h.bare(n).is_some();
        let mut v: Vec<(i32, usize, NodeId)> = Vec::new();
        let mut start = None;
        for (i, n) in h.doc.walk(scope).enumerate() {
            if h.hand.start == Some(n) {
                start = Some(i);
            }
            let order = if self.focusable(n) { self.tab_index(n) } else if self.bare_scroller(n) { 0 } else { -1 };
            if order >= 0 && seen(n) {
                v.push((if order == 0 { i32::MAX } else { order }, i, n));
            }
        }
        // di un gruppo di bottoni tondi conta solo quello scelto, e chi ci è già dentro ne esce
        v.retain(|t| {
            let all = h.doc.group(t.2);
            h.focus == Some(t.2) || !all.iter().any(|k| h.focus == Some(*k)) && (h.doc.checked(t.2) || !all.iter().any(|k| h.doc.checked(*k)))
        });
        v.sort_by_key(|t| t.0);
        let next = match (v.iter().position(|t| Some(t.2) == h.focus), start) {
            (Some(i), _) if back => i.checked_sub(1),
            (Some(i), _) => Some(i + 1),
            (None, Some(s)) if back => v.iter().rposition(|t| t.1 < s),
            (None, Some(s)) => v.iter().position(|t| t.1 > s),
            _ if back => v.len().checked_sub(1),
            _ => Some(0),
        };
        let Some(&(.., n)) = next.and_then(|i| v.get(i)) else {
            self.set_focus(None);
            self.host.hand.start = None;
            return false;
        };
        self.host.ring = true;
        self.set_focus(Some(n));
        if self.host.focus == Some(n) {
            if self.host.doc.element(n).is_some_and(|e| e.is_html("input") && field::typed(e)) {
                let end = units(&self.host.doc.written(n));
                self.choose(n, 0, end, false);
            }
            self.scroll_into_view(n, "nearest");
        }
        true
    }
    /// Un tasto in un campo di testo.
    fn write(&mut self, n: NodeId, k: &str, c: Option<char>) -> bool {
        let Some(e) = self.host.doc.element(n) else { return false };
        let (area, kind) = (e.is_html("textarea"), if e.is_html("input") { field::kind(e) } else { "" });
        let m = self.host.hand.mods;
        let free = self.writable(n);
        if field::date(kind, "", "").is_some() {
            return self.write_date(n, kind, k, c, free);
        }
        let t = self.host.doc.written(n).into_owned();
        let (a, b, back) = form::selection(self, n);
        let (i, j) = (byte(&t, a), byte(&t, b));
        let head = if back { i } else { j };
        let goal = self.host.hand.goal.take();
        let ahead = matches!(k, "ArrowRight" | "ArrowDown" | "End" | "PageDown" | "Delete");
        let to = match k {
            "ArrowLeft" | "ArrowRight" if m.ctrl || m.alt => Some(word(&t, head, ahead)),
            "ArrowLeft" if i != j && !m.shift => Some(i),
            "ArrowRight" if i != j && !m.shift => Some(j),
            "ArrowLeft" | "ArrowRight" => Some(near(&t, head, ahead)),
            "Home" if m.ctrl || !area => Some(0),
            "End" if m.ctrl || !area => Some(t.len()),
            "ArrowUp" | "ArrowDown" if kind == "number" => {
                if free {
                    self.nudge(n, if ahead { -1.0 } else { 1.0 });
                }
                return true;
            }
            "ArrowUp" if !area => Some(0),
            "ArrowDown" if !area => Some(t.len()),
            "Home" | "End" | "ArrowUp" | "ArrowDown" | "PageUp" | "PageDown" if area => {
                self.host.layout();
                let h = &self.host;
                let Some((e, _)) = h.show.page.edit(n, &h.view()) else { return false };
                let at = units(&t[..head]);
                let ((x, y), l) = (e.place(at), &e.lines[e.line(at)]);
                let x = goal.unwrap_or(x);
                let rows = if k.starts_with("Page") { h.bare(n).map_or(1.0, |r| crate::math::floor(r.h / e.lh)).max(1.0) } else { 1.0 };
                let y = if ahead { y + e.lh * rows } else { y - e.lh * rows } + e.h / 2.0;
                let to = match k {
                    "Home" => l.0,
                    "End" => e.at(f32::MAX, l.3),
                    _ if y < e.lines[0].3 => 0,
                    _ if y > e.lines[e.lines.len() - 1].3 + e.lh => units(&t),
                    _ => e.at(x, y),
                };
                if !matches!(k, "Home" | "End") {
                    self.host.hand.goal = Some(x);
                }
                Some(byte(&t, to))
            }
            _ => None,
        };
        if let Some(p) = to {
            let (tail, p) = (if back { b } else { a }, units(&t[..p]));
            let from = if m.shift { tail } else { p };
            self.choose(n, from.min(p), from.max(p), p < from);
            return true;
        }
        if (m.ctrl || m.meta) && !matches!(k, "Backspace" | "Delete" | "Enter") {
            match k {
                "a" | "A" => self.choose(n, 0, units(&t), false),
                "x" | "X" if free => drop(self.copy(true)),
                "z" | "Z" if free => self.undo(n, m.shift),
                "y" | "Y" if free => self.undo(n, true),
                _ => return false,
            }
            return true;
        }
        if k == "Enter" && !area {
            if self.may_input(n, None, "insertLineBreak") {
                self.changed(n);
                self.press_enter(n);
            }
            return true;
        }
        if !free {
            return false;
        }
        let (from, to, s, ty) = match k {
            "Backspace" if i != j => (i, j, String::new(), "deleteContentBackward"),
            "Delete" if i != j => (i, j, String::new(), "deleteContentForward"),
            "Backspace" if m.ctrl => (word(&t, i, false), i, String::new(), "deleteWordBackward"),
            "Delete" if m.ctrl => (i, word(&t, i, true), String::new(), "deleteWordForward"),
            "Backspace" => (near(&t, i, false), i, String::new(), "deleteContentBackward"),
            "Delete" => (i, near(&t, i, true), String::new(), "deleteContentForward"),
            "Enter" => (i, j, "\n".into(), "insertLineBreak"),
            "Escape" if kind == "search" && !t.is_empty() => (0, t.len(), String::new(), "deleteContentBackward"),
            _ => match c {
                Some(c) => (i, j, c.into(), "insertText"),
                None => return false,
            },
        };
        if from < to || !s.is_empty() {
            self.type_over(n, from, to, &s, ty);
        }
        true
    }
    /// Una data si batte a cifre.
    fn write_date(&mut self, n: NodeId, kind: &'static str, k: &str, c: Option<char>, free: bool) -> bool {
        if k == "Enter" {
            self.changed(n);
            self.press_enter(n);
            return true;
        }
        let had = !self.host.doc.value(n).is_empty();
        let v = match (k, c) {
            _ if !free => return false,
            ("ArrowUp" | "ArrowDown", _) if had => {
                self.nudge(n, if k == "ArrowUp" { 1.0 } else { -1.0 });
                return true;
            }
            ("Backspace" | "Delete", _) => {
                let f = self.host.doc.field_mut(n);
                f.part.pop();
                String::new()
            }
            (_, Some(c)) => {
                let mut part = core::mem::take(&mut self.host.doc.field_mut(n).part);
                let v = field::date_digit(kind, &mut part, c);
                self.host.doc.field_mut(n).part = part;
                v.unwrap_or_default()
            }
            _ => return false,
        };
        self.host.touch();
        if had || !v.is_empty() {
            let part = core::mem::take(&mut self.host.doc.field_mut(n).part);
            self.type_in(n, &v, (0, 0), None, "insertText");
            if self.host.doc.value(n).is_empty() {
                self.host.doc.field_mut(n).part = part;
            } else {
                self.changed(n);
            }
        }
        true
    }
    /// Un passo in su o in giù.
    fn nudge(&mut self, n: NodeId, by: f64) {
        let old = self.host.doc.value(n).into_owned();
        if form::step(self, n, &[], by).is_ok() && self.host.doc.value(n) != old {
            if self.host.doc.element(n).is_some_and(|e| field::kind(e) == "number") {
                let new = self.host.doc.value(n).into_owned();
                self.host.doc.set_value(n, &old);
                if !self.may_input(n, Some(&new), "insertText") {
                    return;
                }
                self.host.doc.set_value(n, &new);
            }
            self.tell(n, "input", BUBBLES);
            self.tell(n, "change", BUBBLES);
        }
    }
    /// Invio in un campo: vale il primo bottone che manda il modulo.
    fn press_enter(&mut self, n: NodeId) {
        let Some(form) = self.host.doc.form_of(n) else { return };
        let all = self.host.doc.controls(form);
        let sends = |n: &NodeId| self.host.doc.element(*n).is_some_and(|e| match &*e.name {
            "button" => !e.attr("type").is_some_and(|t| t.eq_ignore_ascii_case("button") || t.eq_ignore_ascii_case("reset")),
            "input" => matches!(field::kind(e), "submit" | "image"),
            _ => false,
        });
        match all.iter().copied().find(sends) {
            Some(b) => self.tap(b, 0),
            None if all.iter().filter(|n| self.host.doc.element(**n).is_some_and(|e| e.is_html("input") && field::typed(e))).count() < 2 => self.submit(form, None),
            None => {}
        }
    }
    /// Un tasto su un comando che non è un campo di testo.
    fn work(&mut self, n: NodeId, k: &str, c: Option<char>) -> bool {
        let Some(e) = self.host.doc.element(n) else { return false };
        let kind = if e.is_html("input") { field::kind(e) } else { "" };
        let ahead = matches!(k, "ArrowDown" | "ArrowRight" | "End" | "PageDown");
        let arrow = k.starts_with("Arrow");
        match (&*e.name, kind, k) {
            ("a" | "area", _, "Enter") | ("button" | "summary", _, "Enter" | " ") | ("input", "submit" | "button" | "reset" | "image" | "file" | "color", "Enter" | " ") | ("input", "checkbox" | "radio", " ") => {
                if kind != "radio" || !self.host.doc.checked(n) {
                    self.tap(n, 0);
                }
            }
            ("video" | "audio", _, " ") if e.attr("controls").is_some() => self.toggle_media(n),
            ("input", _, "Enter") => self.press_enter(n),
            ("input", "radio", _) if arrow => {
                let mut v = self.host.doc.group(n);
                v.push(n);
                let v: Vec<NodeId> = self.host.doc.walk(Document::ROOT).filter(|k| v.contains(k) && !self.disabled(*k)).collect();
                let Some(i) = v.iter().position(|k| *k == n) else { return false };
                let to = v[if ahead { i + 1 } else { i + v.len() - 1 } % v.len()];
                if to != n {
                    self.host.ring = true;
                    self.set_focus(Some(to));
                    self.tap(to, 0);
                }
            }
            ("input", "range", "Home" | "End" | "PageUp" | "PageDown") => {
                let num = |k: &str, d: f64| self.host.attr(n, k).and_then(|v| v.trim().parse().ok()).unwrap_or(d);
                let (lo, hi) = (num("min", 0.0), num("max", 100.0));
                let at = field::number("range", &self.host.doc.value(n)).unwrap_or(lo);
                let to = match k { "Home" => lo, "End" => hi, "PageUp" => at + (hi - lo) / 10.0, _ => at - (hi - lo) / 10.0 };
                if self.set_range(n, to) {
                    self.tell(n, "change", BUBBLES);
                }
            }
            ("input", "range", _) if arrow => self.nudge(n, if matches!(k, "ArrowUp" | "ArrowRight") { 1.0 } else { -1.0 }),
            ("select", _, "Enter" | " ") if !self.rows(n) => self.host.ask = Some(Ask::Menu(n)),
            ("select", ..) if arrow || matches!(k, "Home" | "End") || c.is_some() => {
                let v: Vec<NodeId> = self.host.doc.options(n).into_iter().filter(|o| !self.disabled(*o)).collect();
                let at = self.host.doc.chosen(n).first().and_then(|o| v.iter().position(|k| k == o));
                let to = match (k, c) {
                    ("Home", _) => Some(0),
                    ("End", _) => v.len().checked_sub(1),
                    // una lettera porta alla prossima voce che comincia così
                    (_, Some(c)) => {
                        let first = |o: &NodeId| self.host.doc.text_content(*o).trim_start().chars().next().is_some_and(|x| x.to_lowercase().eq(c.to_lowercase()));
                        let from = at.map_or(0, |i| i + 1);
                        (from..v.len()).chain(0..from).find(|i| v.get(*i).is_some_and(first))
                    }
                    _ if ahead => Some(at.map_or(0, |i| i + 1)),
                    _ => at.and_then(|i| i.checked_sub(1)),
                };
                if let Some(o) = to.and_then(|i| v.get(i)) {
                    self.choose_option(n, *o);
                }
            }
            _ => return false,
        }
        true
    }

    // ── Scelte ────────────────────────────────────────────────────────────────────────────

    /// Un menu che mostra più voci insieme.
    fn rows(&self, n: NodeId) -> bool {
        self.host.doc.element(n).is_some_and(|e| e.attr("multiple").is_some() || e.attr("size").and_then(|s| s.trim().parse::<u32>().ok()).unwrap_or(1) > 1)
    }
    /// Il puntatore sceglie la voce di un elenco che ci sta sotto.
    fn mark_option(&mut self, n: NodeId) {
        let v = self.chain(self.host.hand.over);
        let Some(o) = v.into_iter().find(|o| self.host.is_html(*o, "option")).filter(|o| self.host.doc.select_of(*o) == Some(n) && !self.disabled(*o)) else { return };
        if self.host.attr(n, "multiple").is_some() && self.host.hand.mods.ctrl {
            let on = self.host.doc.selected(o);
            self.host.doc.field_mut(o).checked = Some(!on);
        } else if self.host.doc.chosen(n) != [o] {
            self.host.doc.choose(n, Some(o));
        }
        self.host.touch();
    }
    /// Scelta una voce di un menu.
    pub fn choose_option(&mut self, n: NodeId, o: NodeId) {
        if self.disabled(o) || self.host.doc.chosen(n) == [o] {
            return;
        }
        self.host.doc.choose(n, Some(o));
        self.chose(n);
    }
    fn chose(&mut self, n: NodeId) {
        self.host.touch();
        self.tell(n, "input", BUBBLES);
        self.tell(n, "change", BUBBLES);
    }
    fn set_range(&mut self, n: NodeId, v: f64) -> bool {
        let old = self.host.doc.value(n).into_owned();
        self.host.doc.set_value(n, num_str(v).as_str());
        let new = self.host.doc.value(n).into_owned();
        self.host.doc.set_value(n, &new);
        if new == old {
            return false;
        }
        self.host.touch();
        self.tell(n, "input", BUBBLES);
        true
    }
    /// Il cursore a scorrimento va sotto il puntatore.
    fn slide(&mut self, n: NodeId, x: f64) {
        let r = self.rect(n);
        let num = |k: &str, d: f64| self.host.attr(n, k).and_then(|v| v.trim().parse().ok()).unwrap_or(d);
        let (lo, hi) = (num("min", 0.0), num("max", 100.0));
        let k = ((x - r[0] - 8.0) / (r[2] - 16.0).max(1.0)).clamp(0.0, 1.0);
        self.set_range(n, lo + (hi - lo) * k);
    }
    /// Il primo `autofocus` della pagina, se nessuno ha ancora preso il fuoco.
    pub fn begin_focus(&mut self) {
        if self.host.hand.begun || self.host.focus.is_some() || self.host.acted {
            return;
        }
        let first = self.host.doc.walk(Document::ROOT).find(|n| self.host.attr(*n, "autofocus").is_some() && self.focusable(*n) && self.host.bare(*n).is_some());
        if first.is_some() {
            self.host.hand.begun = true;
            self.set_focus(first);
        }
    }
}
