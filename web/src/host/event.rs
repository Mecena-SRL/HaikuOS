//! Gli eventi: chi ascolta (`addEventListener`, `onclick`), il giro lungo i nodi, le classi (`MouseEvent`…).
use super::*;
use alloc::format;

/// Uno che ascolta.
pub struct Ear {
    ty: Str,
    /// Per `onclick` e simili `Undef` = il testo dell'attributo è ancora da compilare.
    pub f: Value,
    fl: u8,
    n: u32,
}
const CAPTURE: u8 = 1;
const ONCE: u8 = 2;
const PASSIVE: u8 = 4;
/// Il posto unico di `onclick`.
const SLOT: u8 = 8;

pub struct Ev {
    class: usize,
    pub ty: Str,
    fl: u16,
    phase: u8,
    target: Value,
    cur: Value,
    /// I nodi e gli oggetti attraversati.
    path: Vec<Step>,
    time: f64,
    /// Quello che la classe aggiunge, nell'ordine di `EVENTS` partendo dalla più generale.
    fields: Vec<Value>,
}
pub const BUBBLES: u16 = 1;
pub const CANCEL: u16 = 2;
const COMPOSED: u16 = 4;
const PREVENTED: u16 = 8;
const STOP: u16 = 16;
const STOP_NOW: u16 = 32;
const TRUSTED: u16 = 64;
/// Chi ascolta adesso ha promesso di non fermarlo.
const QUIET: u16 = 128;
const RUNNING: u16 = 256;

#[derive(Clone, Copy, PartialEq)]
enum Step {
    Node(NodeId),
    Obj(O),
}

impl Ev {
    pub fn mark(&self, st: &mut Marks) {
        st.extend(self.fields.iter().chain([&self.target, &self.cur]).filter_map(|v| v.obj()));
        st.extend(self.path.iter().filter_map(|s| if let Step::Obj(o) = s { Some(*o) } else { None }));
    }
}

/// Le classi: nome, da chi eredita, e le proprietà che aggiunge (`?` sì o no, `#` numero, `$` testo, `~` testo o
/// `null`, senza segno = qualunque cosa; dopo `:` il numero quando manca).
pub static EVENTS: &[(&str, &str, &str)] = &[
    ("Event", "", ""),
    ("UIEvent", "Event", "view #detail"),
    ("MouseEvent", "UIEvent", "#screenX #screenY #clientX #clientY ?ctrlKey ?shiftKey ?altKey ?metaKey #button #buttons relatedTarget #movementX #movementY"),
    ("PointerEvent", "MouseEvent", "#pointerId #width:1 #height:1 #pressure #tangentialPressure #tiltX #tiltY #twist $pointerType ?isPrimary"),
    ("WheelEvent", "MouseEvent", "#deltaX #deltaY #deltaZ #deltaMode"),
    ("DragEvent", "MouseEvent", "dataTransfer"),
    ("KeyboardEvent", "UIEvent", "$key $code #location ?ctrlKey ?shiftKey ?altKey ?metaKey ?repeat ?isComposing #charCode #keyCode"),
    ("TouchEvent", "UIEvent", "touches targetTouches changedTouches ?ctrlKey ?shiftKey ?altKey ?metaKey"),
    ("FocusEvent", "UIEvent", "relatedTarget"),
    ("InputEvent", "UIEvent", "~data ?isComposing $inputType dataTransfer"),
    ("CompositionEvent", "UIEvent", "$data"),
    ("CustomEvent", "Event", "detail"),
    ("MessageEvent", "Event", "data $origin $lastEventId source ports"),
    ("ErrorEvent", "Event", "$message $filename #lineno #colno error"),
    ("PromiseRejectionEvent", "Event", "promise reason"),
    ("PopStateEvent", "Event", "state ?hasUAVisualTransition"),
    ("HashChangeEvent", "Event", "$oldURL $newURL"),
    ("PageTransitionEvent", "Event", "?persisted"),
    ("BeforeUnloadEvent", "Event", ""),
    ("ProgressEvent", "Event", "?lengthComputable #loaded #total"),
    ("SubmitEvent", "Event", "submitter"),
    ("FormDataEvent", "Event", "formData"),
    ("ClipboardEvent", "Event", "clipboardData"),
    ("AnimationEvent", "Event", "$animationName #elapsedTime $pseudoElement"),
    ("TransitionEvent", "Event", "$propertyName #elapsedTime $pseudoElement"),
    ("StorageEvent", "Event", "~key ~oldValue ~newValue $url storageArea"),
    ("ToggleEvent", "Event", "$oldState $newState"),
    ("CloseEvent", "Event", "?wasClean #code $reason"),
    ("MediaQueryListEvent", "Event", "$media ?matches"),
    ("SecurityPolicyViolationEvent", "Event", "$documentURI $blockedURI $violatedDirective"),
    ("IDBVersionChangeEvent", "Event", "#oldVersion newVersion"),
    ("AnimationPlaybackEvent", "Event", "currentTime timelineTime"),
    ("ContentVisibilityAutoStateChangeEvent", "Event", "?skipped"),
];

/// Tipi di evento che hanno una proprietà `on…`.
const ONS: &str = "abort animationcancel animationend animationiteration animationstart auxclick beforeinput beforematch beforetoggle blur cancel canplay canplaythrough change click close contextmenu copy cuechange cut dblclick drag dragend \
    dragenter dragleave dragover dragstart drop durationchange emptied ended error focus formdata gotpointercapture input invalid keydown keypress keyup load loadeddata loadedmetadata loadstart lostpointercapture mousedown mouseenter mouseleave \
    mousemove mouseout mouseover mouseup paste pause play playing pointercancel pointerdown pointerenter pointerleave pointermove pointerout pointerover pointerup progress ratechange reset resize scroll scrollend securitypolicyviolation seeked \
    seeking select selectionchange selectstart slotchange stalled submit suspend timeupdate toggle transitioncancel transitionend transitionrun transitionstart volumechange waiting wheel";
/// Solo della finestra; con `WINDOW_TOO` è l'elenco di quelli che `<body>` passa alla finestra.
const WINDOW_ONS: &str = "afterprint beforeprint beforeunload hashchange languagechange message messageerror offline online pagehide pageshow popstate rejectionhandled storage unhandledrejection unload devicemotion deviceorientation";
const WINDOW_TOO: &[&str] = &["blur", "error", "focus", "load", "resize", "scroll"];

fn has(list: &str, w: &str) -> bool {
    list.split_ascii_whitespace().any(|x| x == w)
}

// ── Chi ascolta ───────────────────────────────────────────────────────────────────────────────

impl Interp {
    /// L'elenco di chi ascolta un oggetto; con `make` nasce adesso, con dentro gli attributi `on…` di un elemento.
    fn ears(&mut self, t: O, make: bool) -> Option<O> {
        if let Some(Value::Obj(o)) = self.slot(t, "ears") {
            return Some(o);
        }
        if !make {
            return None;
        }
        let o = self.alloc(Obj::new(None, Kind::Host(Box::new(Ex::Ears(Vec::new()))), 0));
        self.set_slot(t, "ears", o.into());
        if let Kind::Node(n) = self.heap[t].kind {
            let n = n as usize;
            let v: Vec<String> = self.host.doc.element(n).map_or(Vec::new(), |e| e.attrs.iter().filter_map(|a| a.name.strip_prefix("on")).map(|t| t.into()).collect());
            for ty in v {
                if self.holder(n, &ty) == Step::Node(n) {
                    self.put_slot(o, &ty, Value::Undef);
                }
            }
        }
        Some(o)
    }
    /// Un nodo che può ascoltare qualcosa: ha un ascoltatore o un attributo `on…`.
    pub fn listens(&mut self, n: NodeId) -> bool {
        self.host.wraps.get(n).copied().flatten().is_some_and(|o| self.slot(o, "ears").is_some()) || self.host.doc.element(n).is_some_and(|e| e.attrs.iter().any(|a| a.name.starts_with("on")))
    }
    fn ear_list(&mut self, o: O) -> &mut Vec<Ear> {
        if let Kind::Host(x) = &mut self.heap[o].kind {
            if let Ex::Ears(v) = &mut **x {
                return v;
            }
        }
        unreachable!()
    }
    fn put_slot(&mut self, ears: O, ty: &str, f: Value) {
        self.host.ears += 1;
        storage::keen(self, ty);
        let (n, k) = (self.host.ears, self.atoms.get(ty));
        let v = self.ear_list(ears);
        match v.iter_mut().find(|e| e.fl & SLOT != 0 && e.ty.as_str() == ty) {
            Some(e) => e.f = f,
            None => v.push(Ear { ty: k, f, fl: SLOT, n }),
        }
    }
    /// Chi riceve davvero `on…` scritto su un elemento: `<body onload>` è della finestra.
    fn holder(&self, n: NodeId, ty: &str) -> Step {
        let body = self.host.doc.element(n).is_some_and(|e| matches!(&*e.name, "body" | "frameset"));
        if body && (WINDOW_TOO.contains(&ty) || has(WINDOW_ONS, ty)) { Step::Obj(self.global) } else { Step::Node(n) }
    }
    /// L'attributo `on…` di un elemento è cambiato.
    pub fn reset_handler(&mut self, n: NodeId, ty: &str) {
        let has = self.host.attr(n, &format!("on{ty}")).is_some();
        let f = if has { Value::Undef } else { Value::Null };
        match self.holder(n, ty) {
            Step::Obj(o) => {
                if let Some(e) = self.ears(o, has) {
                    self.put_slot(e, ty, f);
                }
            }
            Step::Node(n) => {
                if let Some(Some(o)) = self.host.wraps.get(n) {
                    let o = *o;
                    if let Some(e) = self.ears(o, false) {
                        self.put_slot(e, ty, f);
                    }
                }
            }
        }
    }
    /// Gli attributi `on…` di `<body>` che valgono per la finestra.
    pub fn body_handlers(&mut self, n: NodeId) {
        let v: Vec<String> = self.host.doc.element(n).map_or(Vec::new(), |e| e.attrs.iter().filter_map(|a| a.name.strip_prefix("on")).map(|t| t.into()).collect());
        for ty in v {
            if self.holder(n, &ty) != Step::Node(n) {
                self.reset_handler(n, &ty);
            }
        }
    }
    /// La funzione di `on…`, compilata adesso se è ancora testo.
    fn handler(&mut self, t: O, ty: &str) -> Value {
        if self.host.mute {
            return Value::Null;
        }
        let Some(e) = self.ears(t, matches!(self.heap[t].kind, Kind::Node(_))) else { return Value::Null };
        match self.ear_list(e).iter().find(|e| e.fl & SLOT != 0 && e.ty.as_str() == ty).map(|e| e.f.clone()) {
            None => Value::Null,
            Some(Value::Undef) => {
                let f = self.compile_handler(t, ty);
                self.put_slot(e, ty, f.clone());
                f
            }
            Some(f) => f,
        }
    }
    fn compile_handler(&mut self, t: O, ty: &str) -> Value {
        let n = match self.heap[t].kind {
            Kind::Node(n) => Some(n as usize),
            _ => self.host.body(),
        };
        let Some((n, text)) = n.and_then(|n| self.host.attr(n, &format!("on{ty}")).map(|s| (n, s.to_string()))) else { return Value::Null };
        let args = if ty == "error" && t == self.global { "event,source,lineno,colno,error" } else { "event" };
        // il testo vede, nell'ordine, l'elemento, il suo modulo e il documento
        let src = format!("(function($d,$f,$e){{with($d)with($f)with($e)return function on{ty}({args}){{{text}\n}}}})");
        let url = self.host.url.clone();
        let doc = self.wrap(Document::ROOT);
        let form = self.host.doc.form_of(n);
        let form = match form {
            Some(f) => self.wrap(f),
            None => self.new_obj(),
        };
        let el = if t == self.global { self.new_obj() } else { t };
        let r = self.run_source(&src, &url, true).and_then(|f| self.call(&f, &Value::Undef, &[doc.into(), form.into(), el.into()]));
        r.unwrap_or_else(|e| {
            self.report(&e);
            Value::Null
        })
    }

    /// Le proprietà `on…` su un prototipo o sulla finestra.
    pub fn put_ons(&mut self, o: O, window: bool) {
        for ty in ONS.split_ascii_whitespace().chain(WINDOW_ONS.split_ascii_whitespace().filter(|_| window)) {
            self.put_on(o, ty);
        }
    }
    pub fn put_on(&mut self, o: O, ty: &str) {
        let (g, s) = match self.host.ons.get(ty) {
            Some(p) => *p,
            None => {
                let k = Value::from(self.atoms.get(ty));
                let g = self.new_clos(&format!("get on{ty}"), 0, get_on, alloc::vec![k.clone()]);
                self.hold(&g.into());
                let s = self.new_clos(&format!("set on{ty}"), 1, set_on, alloc::vec![k]);
                self.host.ons.insert(ty.into(), (g, s));
                (g, s)
            }
        };
        self.set_raw(o, &format!("on{ty}"), Value::Acc(Some(g), Some(s)), E | C);
    }

    // ── Il giro ───────────────────────────────────────────────────────────────────────────

    pub fn ev(&mut self, o: O) -> &mut Ev {
        if let Kind::Host(x) = &mut self.heap[o].kind {
            if let Ex::Event(e) = &mut **x {
                return e;
            }
        }
        unreachable!()
    }
    fn this_ev(&mut self, t: &Value) -> Result<O, Value> {
        match (self.ex(t), t) {
            (Some(Ex::Event(_)), Value::Obj(o)) => Ok(*o),
            _ => self.fail("TypeError", "Illegal invocation"),
        }
    }
    /// Manda un evento a un oggetto e a chi gli sta sopra. Torna falso se qualcuno lo ha fermato.
    pub fn dispatch(&mut self, ev: O, target: O) -> bool {
        self.dispatch_as(ev, target, target)
    }
    /// Un evento chiesto da un pezzo in JavaScript (`$.later`), senza script sotto: fra un ascoltatore e l'altro partono i
    /// lavori brevi. Lo riceve ogni oggetto del giro; alla fine si sa se nessuno l'ha fermato, e se qualcuno ha sbagliato.
    pub fn bring(&mut self, a: &[Value]) -> Result<(), Value> {
        let [path, class, ty, init, fl, on, after] = a else { return Ok(()) };
        a.iter().for_each(|v| self.hold(v));
        let path: Vec<Step> = self.list(path)?.iter().filter_map(|v| v.obj().map(Step::Obj)).collect();
        let (Some(Step::Obj(target)), Some(class), Some(ty)) = (path.first().copied(), class.str(), ty.str()) else { return Ok(()) };
        if on.obj().is_some() {
            self.call(on, &Value::Undef, &[])?;
        }
        let e = self.new_event(class.as_str(), ty.as_str(), fl.as_num().unwrap_or(0.0) as u16, &[]);
        self.hold(&e.into());
        if init.obj().is_some() {
            self.fill(e, init)?;
        }
        self.host.threw = false;
        let ok = self.dispatch_along(e, path, target);
        if after.obj().is_some() {
            self.call(after, &Value::Undef, &[ok.into(), self.host.threw.into()])?;
        }
        Ok(())
    }
    /// Qualcuno ascolta questo tipo di evento?
    pub fn hears(&mut self, o: O, ty: &str) -> bool {
        self.ears(o, false).is_some_and(|e| self.ear_list(e).iter().any(|e| e.ty.as_str() == ty))
    }
    /// `seen` = da chi dice di venire.
    pub fn dispatch_as(&mut self, ev: O, target: O, seen: O) -> bool {
        self.hold(&ev.into());
        self.hold(&target.into());
        let mut path = Vec::new();
        if let Kind::Node(n) = self.heap[target].kind {
            let mut at = Some(n as usize);
            while let Some(n) = at {
                path.push(Step::Node(n));
                at = self.host.doc.parent(n);
            }
            if path.last() == Some(&Step::Node(Document::ROOT)) && self.ev(ev).ty.as_str() != "load" {
                path.push(Step::Obj(self.global));
            }
        } else {
            path.push(Step::Obj(target));
        }
        self.dispatch_along(ev, path, seen)
    }
    fn dispatch_along(&mut self, ev: O, path: Vec<Step>, seen: O) -> bool {
        let e = self.ev(ev);
        e.target = seen.into();
        e.path = path.clone();
        e.fl |= RUNNING;
        let ty = e.ty.clone();
        let old = self.host.now;
        for (i, s) in path.iter().enumerate().rev() {
            self.hear(ev, *s, if i == 0 { 2 } else { 1 }, true, &ty);
        }
        for (i, s) in path.iter().enumerate() {
            if i == 0 || self.ev(ev).fl & BUBBLES != 0 {
                self.hear(ev, *s, if i == 0 { 2 } else { 3 }, false, &ty);
            }
        }
        self.host.now = old;
        let e = self.ev(ev);
        (e.phase, e.cur) = (0, Value::Null);
        e.fl &= !(RUNNING | STOP | STOP_NOW | QUIET);
        e.path.clear();
        e.fl & PREVENTED == 0
    }
    /// Chi ascolta in un punto del giro.
    fn hear(&mut self, ev: O, at: Step, phase: u8, capture: bool, ty: &Str) {
        if self.halt.is_some() || self.ev(ev).fl & STOP != 0 {
            return;
        }
        let t = match at {
            Step::Obj(o) => o,
            // un nodo senza involucro ascolta solo se ha l'attributo
            Step::Node(n) => match self.host.wraps.get(n).copied().flatten() {
                Some(o) if self.slot(o, "ears").is_some() => o,
                _ if self.host.doc.element(n).is_some_and(|e| e.attrs.iter().any(|a| a.name.strip_prefix("on") == Some(ty.as_str()))) => self.wrap(n),
                _ => return,
            },
        };
        let Some(ears) = self.ears(t, matches!(at, Step::Node(_))) else { return };
        let v: Vec<(u32, u8)> = self.ear_list(ears).iter().filter(|e| (e.fl & CAPTURE != 0) == capture && (e.ty.same(ty) || e.ty.as_str() == ty.as_str())).map(|e| (e.n, e.fl)).collect();
        for (n, fl) in v {
            let Some(i) = self.ear_list(ears).iter().position(|e| e.n == n) else { continue };
            let f = if fl & SLOT != 0 { self.handler(t, ty.as_str()) } else { self.ear_list(ears)[i].f.clone() };
            if let Value::Null = f {
                continue;
            }
            if fl & ONCE != 0 {
                self.ear_list(ears).remove(i);
            }
            let e = self.ev(ev);
            (e.phase, e.cur) = (phase, t.into());
            e.fl = if fl & PASSIVE != 0 { e.fl | QUIET } else { e.fl & !QUIET };
            self.host.now = Some(ev);
            self.hold(&f);
            let special = fl & SLOT != 0 && ty.as_str() == "error" && t == self.global;
            let r = if special {
                let v = self.ev(ev).fields.clone();
                self.call(&f, &t.into(), &v)
            } else if self.is_callable(&f) {
                self.call(&f, &t.into(), &[ev.into()])
            } else {
                self.get(&f, "handleEvent").and_then(|h| self.call(&h, &f, &[ev.into()]))
            };
            match r {
                Err(e) => {
                    self.host.threw = true;
                    self.report(&e);
                }
                Ok(Value::Bool(b)) if fl & SLOT != 0 && b == special => self.ev(ev).prevent(),
                _ => {}
            }
            self.rest();
            if self.halt.is_some() || self.ev(ev).fl & STOP_NOW != 0 {
                break;
            }
        }
    }
    /// Fra una funzione della pagina e l'altra: se nessuno sta aspettando, partono i lavori brevi.
    pub fn rest(&mut self) {
        if self.nest == 0 && self.frames.is_empty() {
            self.checkpoint();
        }
    }
    /// I lavori brevi, poi le promesse rifiutate che nessuno ha guardato.
    pub fn checkpoint(&mut self) {
        self.run_jobs();
        for p in core::mem::take(&mut self.rejected) {
            let Kind::Promise(x) = &self.heap[p].kind else { continue };
            if x.seen {
                continue;
            }
            let why = x.v.clone();
            self.hold(&why);
            if self.host.url.is_empty() {
                self.uncaught(&why);
                continue;
            }
            let e = self.new_event("PromiseRejectionEvent", "unhandledrejection", CANCEL, &[("promise", p.into()), ("reason", why.clone())]);
            if self.dispatch(e, self.global) {
                self.uncaught(&why);
            }
        }
        // le transazioni di IndexedDB nate in questo giro
        if core::mem::take(&mut self.host.born) {
            self.js(window::JS_IDB, "idbRest", &Value::Undef, &[]).unwrap_or_else(|e| { self.report(&e); e });
        }
    }

    // ── Eventi del browser ────────────────────────────────────────────────────────────────

    pub fn new_event(&mut self, class: &str, ty: &str, fl: u16, init: &[(&str, Value)]) -> O {
        init.iter().for_each(|x| self.hold(&x.1));
        let i = EVENTS.iter().position(|e| e.0 == class).unwrap_or(0);
        let (p, _) = self.event_at(i);
        let fields = fields(i).map(|f| init.iter().find(|x| x.0 == name_of(f)).map_or_else(|| blank(f), |x| x.1.clone())).collect();
        let time = self.clock() - self.origin;
        let e = Ev { class: i, ty: ty.into(), fl: fl | TRUSTED, phase: 0, target: Value::Null, cur: Value::Null, path: Vec::new(), time, fields };
        self.alloc(Obj::new(Some(p), Kind::Host(Box::new(Ex::Event(e.into()))), 0))
    }
    /// Le proprietà di un evento prese da un oggetto, ognuna col suo tipo.
    pub fn fill(&mut self, e: O, init: &Value) -> Result<(), Value> {
        let mut v = Vec::new();
        for f in fields(self.ev(e).class) {
            let x = self.get(init, name_of(f))?;
            v.push(match f.as_bytes()[0] {
                _ if x.is_undef() => blank(f),
                b'?' => truthy(&x).into(),
                b'#' => Value::num(self.to_num(&x)?),
                b'~' if x.is_nil() => Value::Null,
                b'$' | b'~' => self.to_str(&x)?.into(),
                _ => {
                    self.hold(&x);
                    x
                }
            });
        }
        self.ev(e).fields = v;
        Ok(())
    }
    /// Un evento del browser a un nodo.
    pub fn send(&mut self, n: NodeId, class: &str, ty: &str, fl: u16, init: &[(&str, Value)]) -> bool {
        let e = self.new_event(class, ty, fl, init);
        let t = self.wrap(n);
        self.dispatch(e, t)
    }
    /// Un evento semplice a un nodo (`load`, `change`…).
    pub fn tell(&mut self, n: NodeId, ty: &str, fl: u16) -> bool {
        self.send(n, "Event", ty, fl, &[])
    }
    /// Un evento alla finestra.
    pub fn tell_window(&mut self, class: &str, ty: &str, init: &[(&str, Value)]) -> bool {
        let e = self.new_event(class, ty, 0, init);
        self.dispatch(e, self.global)
    }
    /// Un evento alla finestra che dice di venire dal documento (`load`, `pageshow`, `beforeunload`).
    pub fn tell_page(&mut self, class: &str, ty: &str, fl: u16) -> bool {
        let (e, doc) = (self.new_event(class, ty, fl, &[]), self.wrap(Document::ROOT));
        self.dispatch_as(e, self.global, doc)
    }
    /// Un errore che nessuno ha preso: la pagina può vederlo (`onerror`), se no va nella console.
    pub fn report(&mut self, e: &Value) {
        self.hold(e);
        if self.host.url.is_empty() || self.halt.is_some() || self.host.failing {
            return self.uncaught(e);
        }
        self.host.failing = true;
        let msg = format!("Uncaught {}", self.describe(e));
        let at = self.peek(e, "stack").and_then(|s| s.str().and_then(|s| s.as_str().lines().nth(1).map(|l| l.trim_end_matches(')').to_string()))).unwrap_or_default();
        let mut w = at.rsplitn(3, ':');
        let (col, line) = (w.next().and_then(|c| c.parse().ok()).unwrap_or(0), w.next().and_then(|l| l.parse().ok()).unwrap_or(0));
        let file = w.next().map_or("", |f| f.rsplit(['(', ' ']).next().unwrap_or(""));
        let init = [("message", msg.as_str().into()), ("filename", file.into()), ("lineno", Value::Int(line)), ("colno", Value::Int(col)), ("error", e.clone())];
        let ev = self.new_event("ErrorEvent", "error", CANCEL, &init);
        if self.dispatch(ev, self.global) {
            self.uncaught(e);
        }
        self.host.failing = false;
    }

    // ── Classi ────────────────────────────────────────────────────────────────────────────

    /// Prototipo e costruttore di una classe di eventi.
    pub fn event_at(&mut self, i: usize) -> (O, O) {
        if let Some(x) = self.host.events.get(i).copied().flatten() {
            return x;
        }
        let (name, up, own) = EVENTS[i];
        let up = EVENTS.iter().position(|e| e.0 == up && !up.is_empty()).map(|i| (i, self.event_at(i)));
        let p = self.heap.alloc(Obj::new(Some(up.map_or(self.p.object, |x| x.1 .0)), Kind::Plain, 0));
        self.host.events.resize(EVENTS.len(), None);
        self.host.events[i] = Some((p, p));
        let c = self.new_clos(name, 1, construct, alloc::vec![Value::Int(i as i32)]);
        self.heap[c].flags |= CTOR;
        self.host.events[i] = Some((p, c));
        self.publish(name, p, c, up.map(|x| x.1));
        let from = up.map_or(0, |x| fields(x.0).count());
        for (j, f) in own.split_ascii_whitespace().enumerate() {
            let g = self.new_clos(&format!("get {}", name_of(f)), 0, field, alloc::vec![Value::from(from + j)]);
            self.set_raw(p, name_of(f), Value::Acc(Some(g), None), E | C);
        }
        let t: &'static [Def] = match name {
            "Event" => EVENT,
            "UIEvent" => UI,
            "MouseEvent" => MOUSE,
            "KeyboardEvent" => KEYBOARD,
            "CustomEvent" => CUSTOM_EVENT,
            "InputEvent" => INPUT,
            "PointerEvent" => POINTER,
            _ => &[],
        };
        open_table(self, p, t);
        let consts: &[(&str, i32)] = match name {
            "Event" => &[("NONE", 0), ("CAPTURING_PHASE", 1), ("AT_TARGET", 2), ("BUBBLING_PHASE", 3)],
            "WheelEvent" => &[("DOM_DELTA_PIXEL", 0), ("DOM_DELTA_LINE", 1), ("DOM_DELTA_PAGE", 2)],
            "KeyboardEvent" => &[("DOM_KEY_LOCATION_STANDARD", 0), ("DOM_KEY_LOCATION_LEFT", 1), ("DOM_KEY_LOCATION_RIGHT", 2), ("DOM_KEY_LOCATION_NUMPAD", 3)],
            _ => &[],
        };
        for (k, v) in consts {
            self.set_raw(p, k, Value::Int(*v), E);
            self.set_raw(c, k, Value::Int(*v), E);
        }
        (p, c)
    }
}

impl Ev {
    fn prevent(&mut self) {
        if self.fl & CANCEL != 0 && self.fl & QUIET == 0 {
            self.fl |= PREVENTED;
        }
    }
    /// L'ha fatto la pagina, non chi guarda.
    pub fn untrust(&mut self) {
        self.fl &= !TRUSTED;
    }
    pub fn trusted(&self) -> bool {
        self.fl & TRUSTED != 0
    }
    fn field(&self, name: &str) -> f64 {
        fields(self.class).position(|f| name_of(f) == name).map_or(0.0, |i| self.fields[i].as_num().unwrap_or(0.0))
    }
}

/// Le proprietà di una classe, prima quelle ereditate.
fn fields(i: usize) -> impl Iterator<Item = &'static str> {
    let mut up = Vec::new();
    let mut at = Some(i);
    while let Some(i) = at {
        up.push(EVENTS[i].2);
        at = EVENTS.iter().position(|e| e.0 == EVENTS[i].1);
    }
    up.into_iter().rev().flat_map(|t| t.split_ascii_whitespace())
}
fn name_of(f: &'static str) -> &'static str {
    f.trim_start_matches(['?', '#', '$', '~']).split(':').next().unwrap_or("")
}
fn blank(f: &str) -> Value {
    match f.as_bytes()[0] {
        b'?' => false.into(),
        b'#' => Value::Int(f.split_once(':').map_or(0, |(_, n)| n.parse().unwrap_or(0))),
        b'$' => "".into(),
        _ => Value::Null,
    }
}
fn construct(it: &mut Interp, _: &Value, a: &[Value]) -> Res {
    let (Value::Int(i), Some(nt)) = (it.bound(0), it.nt) else { return it.fail("TypeError", "Please use the 'new' operator, this DOM object constructor cannot be called as a function.") };
    let i = i as usize;
    if a.is_empty() {
        return it.fail("TypeError", &brief!("Failed to construct '{}': 1 argument required, but only 0 present.", EVENTS[i].0));
    }
    let ty = it.arg_str(a, 0)?;
    let o = it.new_event(EVENTS[i].0, "", 0, &[]);
    let (p, _) = it.event_at(i);
    let p = it.proto_or(nt, p)?;
    it.heap[o].proto = Some(p);
    let init = arg(a, 1);
    let mut fl = 0;
    if !init.is_nil() {
        for (k, bit) in [("bubbles", BUBBLES), ("cancelable", CANCEL), ("composed", COMPOSED)] {
            if truthy(&it.get(init, k)?) {
                fl |= bit;
            }
        }
        it.fill(o, init)?;
    }
    let e = it.ev(o);
    (e.ty, e.fl) = (ty, fl);
    Ok(o.into())
}
fn field(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    let o = it.this_ev(t)?;
    let Value::Int(i) = it.bound(0) else { return Ok(Value::Undef) };
    Ok(it.ev(o).fields.get(i as usize).cloned().unwrap_or_default())
}
/// `document.createEvent`
pub fn create_event(it: &mut Interp, _: &Value, a: &[Value]) -> Res {
    let s = it.arg_str(a, 0)?.as_str().to_ascii_lowercase();
    let s = s.trim_end_matches('s');
    let name = match s {
        "htmlevent" | "svgevent" => "Event",
        s => EVENTS.iter().map(|e| e.0).find(|n| n.eq_ignore_ascii_case(s)).unwrap_or(""),
    };
    if name.is_empty() {
        return it.dom_error("NotSupportedError", "Failed to execute 'createEvent' on 'Document': The provided event type is invalid.");
    }
    let e = it.new_event(name, "", 0, &[]);
    it.ev(e).fl = 0;
    Ok(e.into())
}

// ── Funzioni di EventTarget e di Event ────────────────────────────────────────────────────────

pub fn target(it: &mut Interp, _: &Value, _: &[Value]) -> Res {
    let Some(nt) = it.nt else { return it.fail("TypeError", "Please use the 'new' operator, this DOM object constructor cannot be called as a function.") };
    let p = it.face("EventTarget");
    let p = it.proto_or(nt, p)?;
    Ok(it.alloc(Obj::new(Some(p), Kind::Plain, 0)).into())
}
/// Chi riceve: senza `this` è la finestra.
fn who(it: &mut Interp, t: &Value) -> Result<O, Value> {
    match t {
        Value::Obj(o) => Ok(*o),
        v if v.is_nil() => Ok(it.global),
        _ => it.fail("TypeError", "Illegal invocation"),
    }
}
fn flags(it: &mut Interp, o: &Value) -> Result<(u8, Value), Value> {
    if o.obj().is_none() {
        return Ok((if truthy(o) { CAPTURE } else { 0 }, Value::Undef));
    }
    let mut fl = 0;
    for (k, bit) in [("capture", CAPTURE), ("once", ONCE), ("passive", PASSIVE)] {
        if truthy(&it.get(o, k)?) {
            fl |= bit;
        }
    }
    Ok((fl, it.get(o, "signal")?))
}
pub static TARGET: &[Def] = &[
    Def("addEventListener", 2, |it, t, a| {
        let t = who(it, t)?;
        let (ty, f) = (it.arg_str(a, 0)?, arg(a, 1).clone());
        let (fl, signal) = flags(it, arg(a, 2))?;
        if f.is_nil() {
            return Ok(Value::Undef);
        }
        if f.obj().is_none() {
            return it.fail("TypeError", "Failed to execute 'addEventListener' on 'EventTarget': parameter 2 is not of type 'Object'.");
        }
        if signal.obj().is_some() {
            if truthy(&it.get(&signal, "aborted")?) {
                return Ok(Value::Undef);
            }
            let g = it.new_clos("", 0, |it, _, _| { let (t, ty, f, c) = (it.bound(0), it.bound(1), it.bound(2), it.bound(3)); it.invoke(&t, "removeEventListener", &[ty, f, c]) }, alloc::vec![t.into(), ty.clone().into(), f.clone(), (fl & CAPTURE != 0).into()]);
            it.invoke(&signal, "addEventListener", &["abort".into(), g.into()])?;
        }
        it.host.ears += 1;
        let (n, ty) = (it.host.ears, it.atoms.of(&ty));
        storage::keen(it, ty.as_str());
        let Some(ears) = it.ears(t, true) else { return Ok(Value::Undef) };
        let v = it.ear_list(ears);
        if !v.iter().any(|e| e.fl & SLOT == 0 && e.fl & CAPTURE == fl & CAPTURE && e.f.obj() == f.obj() && e.ty.as_str() == ty.as_str()) {
            v.push(Ear { ty, f, fl, n });
        }
        Ok(Value::Undef)
    }),
    Def("removeEventListener", 2, |it, t, a| {
        let t = who(it, t)?;
        let ty = it.arg_str(a, 0)?;
        let fl = flags(it, arg(a, 2))?.0 & CAPTURE;
        let f = arg(a, 1).obj();
        if let Some(ears) = it.ears(t, false) {
            it.ear_list(ears).retain(|e| e.fl & SLOT != 0 || e.fl & CAPTURE != fl || e.f.obj() != f || e.ty.as_str() != ty.as_str());
        }
        Ok(Value::Undef)
    }),
    Def("dispatchEvent", 1, |it, t, a| {
        let t = who(it, t)?;
        let Some(Ex::Event(e)) = it.ex(arg(a, 0)) else { return it.fail("TypeError", "Failed to execute 'dispatchEvent' on 'EventTarget': parameter 1 is not of type 'Event'.") };
        if e.fl & RUNNING != 0 || e.ty.units() == 0 {
            return it.dom_error("InvalidStateError", "Failed to execute 'dispatchEvent' on 'EventTarget': The event is already being dispatched.");
        }
        let o = a[0].obj().unwrap_or(t);
        let e = it.ev(o);
        e.fl &= !TRUSTED;
        // un clic finto fa quello che farebbe uno vero
        let click = e.ty.as_str() == "click" && matches!(EVENTS[e.class].0, "MouseEvent" | "PointerEvent");
        if let (Kind::Node(n), true) = (&it.heap[t].kind, click) {
            let n = *n as usize;
            return Ok(it.click_with(n, o).into());
        }
        let r = it.dispatch(o, t);
        it.react()?;
        Ok(r.into())
    }),
];
fn get_on(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    let t = who(it, t)?;
    let ty = it.bound(0).str().cloned().unwrap_or_default();
    let t = match it.heap[t].kind {
        Kind::Node(n) if it.holder(n as usize, ty.as_str()) == Step::Obj(it.global) => it.global,
        _ => t,
    };
    Ok(it.handler(t, ty.as_str()))
}
fn set_on(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let t = who(it, t)?;
    let ty = it.bound(0).str().cloned().unwrap_or_default();
    let t = match it.heap[t].kind {
        Kind::Node(n) if it.holder(n as usize, ty.as_str()) == Step::Obj(it.global) => it.global,
        _ => t,
    };
    let f = if arg(a, 0).obj().is_some() { a[0].clone() } else { Value::Null };
    if let Some(e) = it.ears(t, f.obj().is_some() || matches!(it.heap[t].kind, Kind::Node(_))) {
        it.put_slot(e, ty.as_str(), f);
    }
    Ok(Value::Undef)
}

/// Una riga di tabella che legge l'evento.
macro_rules! ev {
    ($name:literal |$it:ident, $e:ident| $x:expr) => {
        Def($name, 0, |$it, t, _| { let $e = $it.this_ev(t)?; let r = $x; Ok(r.into()) })
    };
}
static EVENT: &[Def] = &[
    ev!("get type" |it, e| it.ev(e).ty.clone()),
    ev!("get target" |it, e| it.ev(e).target.clone()),
    ev!("get srcElement" |it, e| it.ev(e).target.clone()),
    ev!("get currentTarget" |it, e| it.ev(e).cur.clone()),
    ev!("get eventPhase" |it, e| it.ev(e).phase as i32),
    ev!("get bubbles" |it, e| it.ev(e).fl & BUBBLES != 0),
    ev!("get cancelable" |it, e| it.ev(e).fl & CANCEL != 0),
    ev!("get composed" |it, e| it.ev(e).fl & COMPOSED != 0),
    ev!("get defaultPrevented" |it, e| it.ev(e).fl & PREVENTED != 0),
    ev!("get isTrusted" |it, e| it.ev(e).fl & TRUSTED != 0),
    ev!("get timeStamp" |it, e| it.ev(e).time),
    ev!("get returnValue" |it, e| it.ev(e).fl & PREVENTED == 0),
    Def("set returnValue", 1, |it, t, a| { let e = it.this_ev(t)?; if !truthy(arg(a, 0)) { it.ev(e).prevent() } Ok(Value::Undef) }),
    ev!("get cancelBubble" |it, e| it.ev(e).fl & STOP != 0),
    Def("set cancelBubble", 1, |it, t, a| { let e = it.this_ev(t)?; if truthy(arg(a, 0)) { it.ev(e).fl |= STOP } Ok(Value::Undef) }),
    ev!("preventDefault" |it, e| it.ev(e).prevent()),
    ev!("stopPropagation" |it, e| it.ev(e).fl |= STOP),
    ev!("stopImmediatePropagation" |it, e| it.ev(e).fl |= STOP | STOP_NOW),
    ev!("composedPath" |it, e| {
        let v = it.ev(e).path.clone();
        let v = v.into_iter().map(|s| match s { Step::Node(n) => it.wrap(n).into(), Step::Obj(o) => o.into() }).collect();
        it.new_array(v)
    }),
    Def("initEvent", 1, init),
];
fn init(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let e = it.this_ev(t)?;
    let ty = it.arg_str(a, 0)?;
    let e = it.ev(e);
    if e.fl & RUNNING == 0 {
        e.ty = ty;
        e.fl = if truthy(arg(a, 1)) { BUBBLES } else { 0 } | if truthy(arg(a, 2)) { CANCEL } else { 0 };
    }
    Ok(Value::Undef)
}
/// `initMouseEvent` e simili: gli argomenti dopo i primi tre sono le proprietà, nell'ordine di `names`.
fn init_with(it: &mut Interp, t: &Value, a: &[Value], names: &str) -> Res {
    init(it, t, a)?;
    let e = it.this_ev(t)?;
    for (i, k) in names.split_ascii_whitespace().enumerate() {
        let class = it.ev(e).class;
        if let (Some(at), Some(v)) = (fields(class).position(|f| name_of(f) == k), a.get(i + 3)) {
            it.ev(e).fields[at] = v.clone();
        }
    }
    Ok(Value::Undef)
}
static UI: &[Def] = &[
    ev!("get which" |it, e| { let e = it.ev(e); if EVENTS[e.class].0 == "KeyboardEvent" { e.field("keyCode") } else if EVENTS[e.class].0 == "UIEvent" { 0.0 } else { e.field("button") + 1.0 } }),
    Def("initUIEvent", 1, |it, t, a| init_with(it, t, a, "view detail")),
];
fn modifier(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let e = it.this_ev(t)?;
    let k = match it.arg_str(a, 0)?.as_str() {
        "Control" => "ctrlKey",
        "Shift" => "shiftKey",
        "Alt" => "altKey",
        "Meta" => "metaKey",
        _ => return Ok(false.into()),
    };
    let e = it.ev(e);
    Ok(fields(e.class).position(|f| name_of(f) == k).is_some_and(|i| truthy(&e.fields[i])).into())
}
/// Posizione nel documento e dentro l'elemento.
fn point(it: &mut Interp, e: O, y: bool, inside: bool) -> f64 {
    let v = it.ev(e).field(if y { "clientY" } else { "clientX" });
    if !inside {
        return v + if y { it.host.show.scroll as f64 } else { 0.0 };
    }
    let t = it.ev(e).target.clone();
    match it.node_of(&t) {
        Some(n) => v - it.rect(n)[y as usize],
        None => v,
    }
}
static MOUSE: &[Def] = &[
    ev!("get x" |it, e| it.ev(e).field("clientX")),
    ev!("get y" |it, e| it.ev(e).field("clientY")),
    ev!("get pageX" |it, e| point(it, e, false, false)),
    ev!("get pageY" |it, e| point(it, e, true, false)),
    ev!("get offsetX" |it, e| point(it, e, false, true)),
    ev!("get offsetY" |it, e| point(it, e, true, true)),
    ev!("get layerX" |it, e| point(it, e, false, true)),
    ev!("get layerY" |it, e| point(it, e, true, true)),
    Def("getModifierState", 1, modifier),
    Def("initMouseEvent", 1, |it, t, a| init_with(it, t, a, "view detail screenX screenY clientX clientY ctrlKey altKey shiftKey metaKey button relatedTarget")),
];
static POINTER: &[Def] = &[
    Def("getCoalescedEvents", 0, |it, t, _| Ok(it.new_array(alloc::vec![t.clone()]))),
    Def("getPredictedEvents", 0, |it, _, _| Ok(it.new_array(Vec::new()))),
];
static KEYBOARD: &[Def] = &[
    Def("getModifierState", 1, modifier),
    Def("initKeyboardEvent", 1, |it, t, a| init_with(it, t, a, "view key location ctrlKey altKey shiftKey metaKey")),
];
static CUSTOM_EVENT: &[Def] = &[Def("initCustomEvent", 1, |it, t, a| init_with(it, t, a, "detail"))];
static INPUT: &[Def] = &[Def("getTargetRanges", 0, |it, _, _| Ok(it.new_array(Vec::new())))];
