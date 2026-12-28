//! Moduli e campi, tabelle, finestre di dialogo e immagini: le funzioni degli elementi che ne hanno.
use super::lists::{List, Pick};
use super::*;
use crate::dom::Namespace;
use crate::field;
use alloc::format;

impl Interp {
    pub fn disabled(&self, n: NodeId) -> bool {
        self.host.doc.disabled(n)
    }
    /// I file di un campo: nome, tipo e byte. Il valore del campo è quello che si legge accanto al suo bottone.
    pub fn set_files(&mut self, n: NodeId, v: Vec<(String, String, Vec<u8>)>) {
        self.host.doc.field_mut(n).value = match &v[..] {
            [] => None,
            [f] => Some(f.0.clone()),
            v => Some(alloc::format!("{} file", v.len())),
        };
        self.host.files.insert(n, v);
        self.host.rev += 1;
    }
    /// Gli elementi con lo stesso nome in un modulo: più d'uno = un elenco.
    pub fn radios(&mut self, o: O, k: &str) -> Option<Value> {
        let (l, h) = self.list_mut(o)?;
        if !matches!(l.pick, Pick::Fields) {
            return None;
        }
        let v: Vec<NodeId> = l.items(h).iter().copied().filter(|n| h.attr(*n, "id") == Some(k) || h.attr(*n, "name") == Some(k)).collect();
        if v.len() < 2 {
            return None;
        }
        let p = self.face("RadioNodeList");
        let Value::Obj(o) = self.frozen(v) else { return None };
        self.heap[o].proto = Some(p);
        Some(o.into())
    }
    fn elements(&mut self, n: NodeId) -> O {
        let o = self.wrap(n);
        let v = self.once(o, "elements", |it| it.new_ex("HTMLFormControlsCollection", Ex::List(List::new(n, Pick::Fields, Vec::new()))).into());
        v.obj().unwrap_or(o)
    }
    /// `form.nome`, `form[0]`, `select[0]`
    pub fn form_own(&mut self, n: NodeId, k: &Key) -> Result<Option<(Value, u8)>, Value> {
        if self.host.is_html(n, "select") {
            let Key::I(i) = k else { return Ok(None) };
            let o = self.host.doc.options(n).get(*i as usize).copied();
            return Ok(o.map(|o| (self.wrap(o).into(), WEC)));
        }
        let s = match k {
            Key::S(s) if s.is(SYM) => return Ok(None),
            Key::S(s) => {
                // prima di cercare: c'è un campo con quel nome?
                let (h, k) = (&self.host, s.as_str());
                let top = h.doc.root(n);
                let known = if top == Document::ROOT { h.ids.contains_key(k) } else { h.doc.walk(top).any(|x| h.attr(x, "name") == Some(k) || h.attr(x, "id") == Some(k)) };
                if !known {
                    return Ok(None);
                }
                s.clone()
            }
            Key::I(_) => Str::default(),
        };
        let o = self.elements(n);
        if let Key::I(i) = k {
            let v = self.list_mut(o).and_then(|(l, h)| l.items(h).get(*i as usize).copied());
            return Ok(v.map(|n| (self.wrap(n).into(), E | C)));
        }
        if let Some(v) = self.radios(o, s.as_str()) {
            return Ok(Some((v, C)));
        }
        Ok(self.named_item(o, s.as_str()).map(|n| (self.wrap(n).into(), C)))
    }
    pub fn node_set(&mut self, o: O, k: &Key, v: &Value) -> Result<Option<bool>, Value> {
        match (&self.heap[o].kind, k) {
            (Kind::Node(n), Key::I(i)) if self.host.is_html(*n as usize, "select") => self.set_option(*n as usize, *i, v).map(Some),
            _ => Ok(None),
        }
    }
    /// `menu[i] = voce`: la cambia, la aggiunge in fondo, o con `null` la toglie.
    pub fn set_option(&mut self, n: NodeId, i: u32, v: &Value) -> Result<bool, Value> {
        if v.is_nil() {
            remove_option(self, n, &[i.into()])?;
            return Ok(true);
        }
        let len = self.host.doc.options(n).len();
        if (i as usize) > len {
            set_count(self, n, &i.into())?;
        }
        let k = self.node_of(v).filter(|k| self.host.is_html(*k, "option"));
        let Some(k) = k else { return self.fail("TypeError", "Failed to set an indexed property on 'HTMLOptionsCollection': parameter 2 is not of type 'HTMLOptionElement'.") };
        let old = self.host.doc.options(n).get(i as usize).copied();
        let p = old.and_then(|b| self.host.doc.parent(b)).unwrap_or(n);
        self.insert(p, k, old)?;
        if let Some(old) = old.filter(|o| *o != k) {
            self.detach(old);
        }
        Ok(true)
    }
    pub fn node_keys(&mut self, n: NodeId) -> Vec<Key> {
        let len = if self.host.is_html(n, "select") {
            self.host.doc.options(n).len()
        } else if self.host.is_html(n, "form") {
            let o = self.elements(n);
            self.list_mut(o).map_or(0, |(l, h)| l.items(h).len())
        } else {
            0
        };
        (0..len as u32).map(Key::I).collect()
    }

    // ── Clic ──────────────────────────────────────────────────────────────────────────────

    /// `elemento.click()`
    pub fn click(&mut self, n: NodeId) {
        if self.disabled(n) || self.host.clicking.contains(&n) {
            return;
        }
        self.host.clicking.push(n);
        let v = self.global.into();
        let e = self.new_event("PointerEvent", "click", event::BUBBLES | event::CANCEL, &[("view", v), ("pointerId", Value::Int(-1)), ("isPrimary", false.into())]);
        self.ev(e).untrust();
        self.click_with(n, e);
        self.host.clicking.pop();
    }
    /// Il clic su un nodo, con quello che l'elemento fa da sé se nessuno lo ferma. Torna falso se è stato fermato.
    pub fn click_with(&mut self, n: NodeId, e: O) -> bool {
        // la spunta cambia prima dell'evento, e torna com'era se qualcuno lo ferma
        let doer = self.doer(n);
        let before = doer.filter(|d| self.host.is_html(*d, "input") && !self.disabled(*d)).and_then(|d| {
            let k = self.host.doc.element(d).map_or("", field::kind);
            let on = self.host.doc.checked(d);
            match k {
                "checkbox" => {
                    self.host.doc.set_checked(d, !on);
                    let mixed = core::mem::replace(&mut self.host.doc.field_mut(d).mixed, false);
                    Some((d, on, mixed, None))
                }
                "radio" => {
                    let was = self.host.doc.group(d).into_iter().find(|k| self.host.doc.checked(*k));
                    self.host.doc.set_checked(d, true);
                    Some((d, on, false, was))
                }
                _ => None,
            }
        });
        if before.is_some() {
            self.host.rev += 1;
        }
        let t = self.wrap(n);
        let ok = self.dispatch(e, t);
        if let Some((d, on, mixed, was)) = before {
            if !ok {
                self.host.doc.set_checked(d, on);
                self.host.doc.field_mut(d).mixed = mixed;
                was.into_iter().for_each(|w| self.host.doc.set_checked(w, true));
            } else if self.host.live(d) && self.host.doc.checked(d) != on {
                self.tell(d, "input", event::BUBBLES);
                self.tell(d, "change", event::BUBBLES);
            }
            return ok;
        }
        if let (true, Some(d)) = (ok, doer) {
            let user = self.ev(e).trusted();
            self.act(d, n, user);
        }
        ok
    }
    /// Il primo elemento, da `n` in su, che a un clic fa qualcosa.
    fn doer(&self, n: NodeId) -> Option<NodeId> {
        let mut at = Some(n);
        while let Some(x) = at {
            let Some(e) = self.host.doc.element(x) else { return None };
            let yes = match &*e.name {
                "a" | "area" => e.attr("href").is_some() || e.attr("xlink:href").is_some(),
                "button" | "input" | "label" | "select" | "textarea" => true,
                "summary" => self.host.doc.parent(x).is_some_and(|p| self.host.is_html(p, "details")),
                "video" | "audio" => e.attr("controls").is_some(),
                _ => false,
            };
            if yes {
                return Some(x);
            }
            at = self.host.doc.parent(x);
        }
        None
    }
    /// Quello che un elemento fa quando ci si clicca: `n` è il punto esatto; `user` = l'ha fatto chi guarda.
    fn act(&mut self, d: NodeId, n: NodeId, user: bool) {
        let Some(e) = self.host.doc.element(d) else { return };
        let ty = e.attr("type").unwrap_or("").to_ascii_lowercase();
        match &*e.name {
            "a" | "area" => {
                let href: String = e.attr("href").or(e.attr("xlink:href")).unwrap_or("").trim().into();
                let m = self.host.hand.mods;
                let new = m.ctrl || m.meta || e.attr("target").is_some_and(|t| t.eq_ignore_ascii_case("_blank"));
                let file = e.attr("download").map(|d| d.to_string());
                self.open_link(&href, new, file);
            }
            "video" | "audio" => self.toggle_media(d),
            "label" => {
                // un clic su un bottone dentro l'etichetta è già suo
                let Some(t) = self.host.doc.label_target(d).filter(|t| *t != n) else { return };
                if self.focusable(t) {
                    self.set_focus(Some(t));
                }
                if user { self.tap(t, self.clicks()) } else { self.click(t) }
            }
            "summary" => {
                let Some(p) = self.host.doc.parent(d) else { return };
                let first = self.host.doc.children(p).iter().copied().find(|k| self.host.is_html(*k, "summary"));
                if first == Some(d) {
                    let open = self.host.attr(p, "open").is_some();
                    self.set_attr(p, "open", (!open).then_some(""));
                }
            }
            "button" | "input" if !self.disabled(d) => {
                if let Some(p) = self.popover_of(d) {
                    let want = match self.host.attr(d, "popovertargetaction").map(|a| a.to_ascii_lowercase()).as_deref() {
                        Some("show") => Some(true),
                        Some("hide") => Some(false),
                        _ => None,
                    };
                    return self.popover(p, want);
                }
                let input = self.host.is_html(d, "input");
                if input && ty == "file" {
                    self.host.ask = Some(input::Ask::File(d));
                    return;
                }
                let Some(form) = self.host.doc.form_of(d) else { return };
                match &*ty {
                    "reset" => self.reset_form(form),
                    "submit" | "image" => self.submit(form, Some(d)),
                    "button" => {}
                    _ if !input => self.submit(form, Some(d)),
                    _ => {}
                }
            }
            _ => {}
        }
    }
    /// `showPicker()`
    fn show_picker(&mut self, n: NodeId) {
        let Some(e) = self.host.doc.element(n).filter(|_| self.host.acted && !self.disabled(n)) else { return };
        if e.name == "select" {
            self.host.ask = Some(input::Ask::Menu(n));
        } else if field::kind(e) == "file" {
            self.host.ask = Some(input::Ask::File(n));
        }
    }
    fn popover_of(&self, n: NodeId) -> Option<NodeId> {
        let id = self.host.attr(n, "popovertarget")?;
        self.host.by_id(id).filter(|p| self.host.attr(*p, "popover").is_some())
    }

    // ── Moduli ────────────────────────────────────────────────────────────────────────────

    /// Manda un modulo: controlli, evento `submit`, e se nessuno lo ferma la richiesta.
    pub fn submit(&mut self, form: NodeId, by: Option<NodeId>) {
        if !self.host.live(form) {
            return;
        }
        let skip = self.host.attr(form, "novalidate").is_some() || by.is_some_and(|b| self.host.attr(b, "formnovalidate").is_some());
        if !skip && !self.check(form, true) {
            return;
        }
        let b = self.node_val(by);
        if self.send(form, "SubmitEvent", "submit", event::BUBBLES | event::CANCEL, &[("submitter", b)]) {
            self.send_form(form, by);
        }
    }
    fn send_form(&mut self, form: NodeId, by: Option<NodeId>) {
        let own = by.and_then(|b| self.host.attr(b, "formmethod")).or(self.host.attr(form, "method"));
        if own.is_some_and(|m| m.eq_ignore_ascii_case("dialog")) {
            let mut at = self.host.doc.parent(form);
            while let Some(d) = at.filter(|d| !self.host.is_html(*d, "dialog")) {
                at = self.host.doc.parent(d);
            }
            if let Some(d) = at {
                let v = by.and_then(|b| self.host.attr(b, "value")).map(|v| v.to_string());
                self.close_dialog(d, v);
            }
            return;
        }
        self.host.go = Some(window::Go::Form(form, by));
    }
    pub fn reset_form(&mut self, form: NodeId) {
        if self.tell(form, "reset", event::BUBBLES | event::CANCEL) {
            self.host.doc.reset(form);
            for n in self.host.doc.controls(form) {
                self.host.files.remove(&n);
            }
            self.host.rev += 1;
        }
    }
    /// Controlla un campo, o tutti quelli di un modulo; con `show` il primo sbagliato lo dice.
    pub fn check(&mut self, n: NodeId, show: bool) -> bool {
        let all = if self.host.is_html(n, "form") {
            self.host.doc.controls(n)
        } else if self.host.is_html(n, "fieldset") {
            self.host.doc.walk(n).collect()
        } else {
            alloc::vec![n]
        };
        let mut bad = None;
        for k in all {
            if self.host.doc.problem(k) != 0 && self.tell(k, "invalid", event::CANCEL) && bad.is_none() {
                bad = Some(Some(k));
            } else if self.host.doc.problem(k) != 0 && bad.is_none() {
                bad = Some(None);
            }
        }
        if let (true, Some(Some(k))) = (show, bad) {
            self.set_focus(Some(k));
            self.host.notice = Some((k, self.problem_text(k)));
        }
        bad.is_none()
    }
    /// Perché un campo non va bene, detto a chi guarda.
    fn problem_text(&self, n: NodeId) -> String {
        let (p, e) = (self.host.doc.problem(n), self.host.doc.element(n));
        let at = |k: &str| e.and_then(|e| e.attr(k)).unwrap_or("").to_string();
        let kind = e.map_or("", |e| if e.is_html("input") { field::kind(e) } else { "" });
        if p & field::CUSTOM != 0 {
            self.host.doc.fields.get(&n).map_or(String::new(), |f| f.error.clone())
        } else if p & field::MISSING != 0 {
            match kind {
                "checkbox" => "Seleziona questa casella se vuoi procedere.",
                "radio" => "Seleziona una di queste opzioni.",
                "file" => "Seleziona un file.",
                _ if e.is_some_and(|e| e.is_html("select")) => "Seleziona un elemento nell'elenco.",
                _ => "Compila questo campo.",
            }
            .into()
        } else if p & field::TYPE != 0 {
            if kind == "url" { "Inserisci un indirizzo web." } else { "Inserisci un indirizzo email." }.into()
        } else if p & field::PATTERN != 0 {
            let t = at("title");
            if t.is_empty() { "Usa il formato richiesto.".into() } else { format!("Usa il formato richiesto. {t}") }
        } else if p & field::LONG != 0 {
            format!("Usa al massimo {} caratteri.", at("maxlength"))
        } else if p & field::SHORT != 0 {
            format!("Usa almeno {} caratteri.", at("minlength"))
        } else if p & field::UNDER != 0 {
            format!("Il valore deve essere superiore o uguale a {}.", at("min"))
        } else if p & field::OVER != 0 {
            format!("Il valore deve essere inferiore o uguale a {}.", at("max"))
        } else if p & field::BAD != 0 {
            if kind == "number" { "Inserisci un numero." } else { "Inserisci un valore valido." }.into()
        } else if p & field::STEP != 0 {
            "Inserisci un valore valido.".into()
        } else {
            String::new()
        }
    }

    // ── Finestre di dialogo e riquadri ────────────────────────────────────────────────────

    fn open_dialog(&mut self, n: NodeId, modal: bool) -> Result<(), Value> {
        if self.host.attr(n, "open").is_some() {
            return if self.host.doc.top.contains(&(n, true)) == modal { Ok(()) } else { self.dom_error("InvalidStateError", "The dialog is already open.") };
        }
        if modal && !self.host.live(n) {
            return self.dom_error("InvalidStateError", "The element is not in a Document.");
        }
        if !self.swings(n, false) || self.host.attr(n, "open").is_some() {
            return Ok(());
        }
        self.set_attr(n, "open", Some(""));
        if modal {
            self.host.doc.top.push((n, true));
        }
        let o = self.wrap(n);
        let old = self.node_val(self.host.focus);
        self.set_slot(o, "before", old);
        let first = self.host.doc.walk(n).find(|k| self.host.attr(*k, "autofocus").is_some()).or_else(|| self.host.doc.walk(n).find(|k| self.focusable(*k)));
        if first.is_some() {
            self.set_focus(first);
        }
        self.toggle_later(n, false);
        Ok(())
    }
    pub fn close_dialog(&mut self, n: NodeId, v: Option<String>) {
        if self.host.attr(n, "open").is_none() {
            return;
        }
        self.swings(n, true);
        self.set_attr(n, "open", None);
        self.host.doc.top.retain(|t| t.0 != n);
        let o = self.wrap(n);
        if let Some(v) = v {
            self.set_slot(o, "result", v.into());
        }
        let back = self.slot(o, "before").and_then(|v| self.node_of(&v)).filter(|b| self.focusable(*b));
        if back.is_some() {
            self.set_focus(back);
        }
        self.later(n, "close");
        self.toggle_later(n, true);
    }
    /// `beforetoggle`: sta per aprirsi, o chiudersi (`was` = ora è aperto). Falso = la pagina non vuole.
    fn swings(&mut self, n: NodeId, was: bool) -> bool {
        let name = |a: bool| if a { "open" } else { "closed" }.into();
        self.send(n, "ToggleEvent", "beforetoggle", if was { 0 } else { event::CANCEL }, &[("oldState", name(was)), ("newState", name(!was))]) && self.host.live(n)
    }
    /// Un evento semplice, dopo lo script in corso.
    pub fn later(&mut self, n: NodeId, ty: &str) {
        let f = self.new_clos("", 0, |it, _, _| {
            let (n, ty) = (it.bound(0), it.bound(1));
            match (it.node_of(&n), ty.str().map_or("", |t| t.as_str())) {
                (Some(n), "toggle") => {
                    let was = it.host.toggling.iter().position(|t| t.0 == n).is_some_and(|i| it.host.toggling.swap_remove(i).1);
                    let open = it.host.attr(n, "popover").map_or(it.host.attr(n, "open").is_some(), |_| it.host.doc.top.contains(&(n, false)));
                    let name = |a: bool| if a { "open" } else { "closed" }.into();
                    it.send(n, "ToggleEvent", "toggle", 0, &[("oldState", name(was)), ("newState", name(open))]);
                }
                (Some(n), ty) => {
                    it.tell(n, ty, 0);
                    if ty == "playing" {
                        it.rolling(n);
                    }
                }
                _ => {}
            }
            Ok(Value::Undef)
        }, Vec::new());
        let o = self.wrap(n);
        if let Kind::Clos(c) = &mut self.heap[f].kind {
            c.1 = alloc::vec![o.into(), ty.into()];
        }
        self.set_timer(0.0, f.into(), Vec::new(), None);
    }
    /// Apre o chiude un riquadro (`None` = il contrario di com'è).
    pub fn popover(&mut self, n: NodeId, want: Option<bool>) {
        let Some(kind) = self.host.attr(n, "popover").map(|k| k.to_string()) else { return };
        let is = self.host.doc.top.contains(&(n, false));
        let want = want.unwrap_or(!is);
        if want == is || want && !self.host.live(n) {
            return;
        }
        if !self.swings(n, is) && want {
            return;
        }
        if want {
            // gli altri riquadri automatici si chiudono, tranne quelli che contengono questo
            if kind != "manual" {
                let v: Vec<NodeId> = self.host.doc.top.iter().filter(|t| !t.1 && t.0 != n && self.host.attr(t.0, "popover") != Some("manual") && !self.host.contains(t.0, n)).map(|t| t.0).collect();
                v.into_iter().for_each(|k| self.popover(k, Some(false)));
            }
            self.host.doc.top.push((n, false));
        } else {
            self.host.doc.top.retain(|t| t.0 != n);
        }
        self.host.rev += 1;
        self.toggle_later(n, is);
    }
    /// `<details>` si è aperto o chiuso: uno solo aperto per ogni `name`.
    pub fn toggled(&mut self, n: NodeId) {
        let open = self.host.attr(n, "open").is_some();
        if let (true, Some(name)) = (open, self.host.attr(n, "name").filter(|k| !k.is_empty()).map(|k| k.to_string())) {
            let v: Vec<NodeId> = self.host.doc.walk(Document::ROOT).filter(|k| *k != n && self.host.is_html(*k, "details") && self.host.attr(*k, "name") == Some(&name) && self.host.attr(*k, "open").is_some()).collect();
            v.into_iter().for_each(|k| self.set_attr(k, "open", None));
        }
        self.toggle_later(n, !open);
    }
    /// L'avviso `toggle`: uno solo, anche se intanto si è aperto e chiuso più volte.
    fn toggle_later(&mut self, n: NodeId, was: bool) {
        if self.host.toggling.iter().all(|t| t.0 != n) {
            self.host.toggling.push((n, was));
            self.later(n, "toggle");
        }
    }

    // ── Fuoco ─────────────────────────────────────────────────────────────────────────────

    pub fn set_focus(&mut self, n: Option<NodeId>) {
        let old = self.host.focus;
        if old == n {
            return;
        }
        let (a, b) = (self.node_val(n), self.node_val(old));
        self.host.focus = None;
        self.host.rev += 1;
        if let Some(o) = old {
            self.changed(o);
            self.send(o, "FocusEvent", "blur", 0, &[("relatedTarget", a.clone())]);
            self.send(o, "FocusEvent", "focusout", event::BUBBLES, &[("relatedTarget", a)]);
        }
        let Some(n) = n.filter(|n| self.host.live(*n) && self.host.focus.is_none()) else { return };
        self.host.focus = Some(n);
        self.host.hand.start = Some(n);
        self.host.rev += 1;
        self.send(n, "FocusEvent", "focus", 0, &[("relatedTarget", b.clone())]);
        self.send(n, "FocusEvent", "focusin", event::BUBBLES, &[("relatedTarget", b)]);
    }
    /// Finito di scrivere in un campo (lo si lascia, o Invio): `change`, se il testo non è più quello di prima.
    pub fn changed(&mut self, n: NodeId) {
        if self.host.typed.take().is_some_and(|was| self.host.doc.value(n) != was) {
            self.tell(n, "change", event::BUBBLES);
        }
    }
    /// Chi guarda ha scritto in un campo: il testo nuovo, e la scelta che resta.
    pub fn type_in(&mut self, n: NodeId, v: &str, sel: (u32, u32), data: Option<&str>, kind: &str) {
        if self.host.typed.is_none() {
            self.host.typed = Some(self.host.doc.value(n).into_owned());
        }
        if self.host.doc.element(n).is_some_and(|e| e.is_html("input") && field::kind(e) == "number") {
            // un numero a metà (`-`, `1e`) si vede, ma non è ancora un valore
            let t = v.replace(',', ".");
            self.host.doc.set_value(n, t.strip_suffix('.').unwrap_or(&t));
            self.host.doc.field_mut(n).part = v.into();
        } else {
            self.host.doc.set_value(n, v);
        }
        self.host.doc.field_mut(n).sel = (sel.0, sel.1, false);
        self.host.rev += 1;
        self.send(n, "InputEvent", "input", event::BUBBLES, &[("data", data.map_or(Value::Null, Value::from)), ("inputType", kind.into())]);
    }
}

// ── Pezzi in comune fra i campi ───────────────────────────────────────────────────────────────

const FORM_OF: Def = def!(get el "form" |it, n| { let f = it.host.doc.form_of(n); it.node_val(f) });
const LABELS_OF: Def = def!(get el "labels" |it, n| {
    let v = it.host.doc.walk(Document::ROOT).filter(|k| it.host.is_html(*k, "label") && it.host.doc.label_target(*k) == Some(n)).collect();
    it.frozen(v)
});
const VALIDITY: Def = Def("get validity", 0, |it, t, _| {
    let n = it.el(t)?;
    let p = it.host.doc.problem(n);
    let o = it.new_obj();
    let names = ["valueMissing", "typeMismatch", "patternMismatch", "tooLong", "tooShort", "rangeUnderflow", "rangeOverflow", "stepMismatch", "customError", "badInput"];
    names.iter().enumerate().for_each(|(i, k)| it.set_raw(o, k, (p >> i & 1 != 0).into(), WEC));
    it.set_raw(o, "valid", (p == 0).into(), WEC);
    Ok(o.into())
});
const WHY: Def = def!(get el "validationMessage" |it, n| it.problem_text(n));
const WILL: Def = def!(get el "willValidate" |it, n| !it.disabled(n) && it.host.attr(n, "readonly").is_none() && !matches!(it.host.attr(n, "type"), Some("hidden" | "button" | "reset")));
const CHECK: Def = def!(fun el "checkValidity" 0 |it, n, _a| it.check(n, false));
const REPORT: Def = def!(fun el "reportValidity" 0 |it, n, _a| it.check(n, true));
const SET_WHY: Def = def!(fun el "setCustomValidity" 1 |it, n, a| { let s = it.arg_str(a, 0)?; it.host.rev += 1; it.host.doc.field_mut(n).error = s.as_str().into() });
const VALUE: Def = def!(get el "value" |it, n| it.host.doc.value(n).into_owned());

pub static OWNED: &[Def] = &[FORM_OF];
pub static LABELS: &[Def] = &[LABELS_OF];
pub static BUTTON: &[Def] = &[FORM_OF, LABELS_OF, VALIDITY, WHY, WILL, CHECK, REPORT, SET_WHY, POP_GET, POP_SET];
const POP_GET: Def = def!(get el "popoverTargetElement" |it, n| { let p = it.popover_of(n); it.node_val(p) });
const POP_SET: Def = def!(set el "popoverTargetElement" |it, n, v| { let id = it.node_of(v).and_then(|p| it.host.attr(p, "id")).map(|i| i.to_string()); it.set_attr(n, "popovertarget", id.as_deref()) });

// ── Testo scelto ──────────────────────────────────────────────────────────────────────────────

pub fn selection(it: &Interp, n: NodeId) -> (u32, u32, bool) {
    let len = it.host.doc.written(n).encode_utf16().count() as u32;
    let s = it.host.doc.fields.get(&n).map_or((0, 0, false), |f| f.sel);
    (s.0.min(len), s.1.min(len), s.2)
}
fn select(it: &mut Interp, n: NodeId, a: f64, b: f64, back: bool) {
    let len = it.host.doc.value(n).encode_utf16().count() as f64;
    let b = b.max(0.0).min(len);
    it.host.doc.field_mut(n).sel = (a.max(0.0).min(b) as u32, b as u32, back);
    it.host.rev += 1;
}
/// Solo i campi con del testo hanno una scelta; gli altri danno `null`.
fn has_text(it: &Interp, n: NodeId) -> bool {
    it.host.doc.element(n).is_some_and(|e| e.is_html("textarea") || matches!(field::kind(e), "text" | "search" | "tel" | "url" | "password"))
}
const SEL_START: Def = def!(get el "selectionStart" |it, n| if has_text(it, n) { Value::Int(selection(it, n).0 as i32) } else { Value::Null });
const SEL_END: Def = def!(get el "selectionEnd" |it, n| if has_text(it, n) { Value::Int(selection(it, n).1 as i32) } else { Value::Null });
const SEL_DIR: Def = def!(get el "selectionDirection" |it, n| if !has_text(it, n) { Value::Null } else if selection(it, n).2 { "backward".into() } else { "forward".into() });
const SET_START: Def = def!(set el "selectionStart" |it, n, v| { let (a, s) = (it.to_num(v)?, selection(it, n)); select(it, n, a, a.max(s.1 as f64), s.2) });
const SET_END: Def = def!(set el "selectionEnd" |it, n, v| { let (b, s) = (it.to_num(v)?, selection(it, n)); select(it, n, s.0 as f64, b, s.2) });
const SET_DIR: Def = def!(set el "selectionDirection" |it, n, v| { let (d, s) = (it.to_str(v)?, selection(it, n)); select(it, n, s.0 as f64, s.1 as f64, d.as_str() == "backward") });
const SELECT_ALL: Def = def!(fun el "select" 0 |it, n, _a| { select(it, n, 0.0, f64::MAX, false); if it.focusable(n) { it.set_focus(Some(n)) } it.tell(n, "select", event::BUBBLES); });
const SELECT_RANGE: Def = def!(fun el "setSelectionRange" 2 |it, n, a| {
    let (x, y) = (it.to_num(arg(a, 0))?, it.to_num(arg(a, 1))?);
    let d = if arg(a, 2).is_undef() { "none".into() } else { it.arg_str(a, 2)? };
    select(it, n, x, y, d.as_str() == "backward")
});
const RANGE_TEXT: Def = def!(fun el "setRangeText" 1 |it, n, a| {
    let new = it.arg_str(a, 0)?;
    let v: Str = (*it.host.doc.value(n)).into();
    let (s, len) = (selection(it, n), v.units() as f64);
    let (x, y) = if a.len() > 1 { (it.to_num(&a[1])?.max(0.0).min(len), it.to_num(arg(a, 2))?.max(0.0).min(len)) } else { (s.0 as f64, s.1 as f64) };
    let t = format!("{}{new}{}", v.sub(0, x as usize), v.sub(y.max(x) as usize, v.units()));
    it.host.doc.set_value(n, &t);
    let end = x + new.units() as f64;
    match arg(a, 3).str().map_or("preserve", |m| m.as_str()) {
        "select" => select(it, n, x, end, false),
        "start" => select(it, n, x, x, false),
        "end" => select(it, n, end, end, false),
        _ => {
            let shift = |p: f64| if p > y { p + end - y } else if p > x { end } else { p };
            select(it, n, shift(s.0 as f64), shift(s.1 as f64), false)
        }
    }
});

// ── input ─────────────────────────────────────────────────────────────────────────────────────

pub static INPUT: &[Def] = &[
    def!(get el "value" |it, n| {
        if let Some(f) = it.host.files.get(&n) { f.first().map_or(String::new(), |f| format!("C:\\fakepath\\{}", f.0)) } else { it.host.doc.value(n).into_owned() }
    }),
    def!(set el "value" |it, n, v| {
        let s = if let Value::Null = v { "".into() } else { it.to_str(v)? };
        match it.host.doc.element(n).map_or("", field::kind) {
            "hidden" | "submit" | "image" | "reset" | "button" | "checkbox" | "radio" => it.set_attr(n, "value", Some(s.as_str())),
            "file" => if s.units() == 0 { it.set_files(n, Vec::new()) } else { return it.dom_error("InvalidStateError", "This input element accepts a filename, which may only be programmatically set to the empty string.") },
            _ => {
                it.host.doc.set_value(n, s.as_str());
                it.host.rev += 1
            }
        }
    }),
    def!(get el "checked" |it, n| it.host.doc.checked(n)),
    def!(set el "checked" |it, n, v| { it.host.doc.set_checked(n, truthy(v)); it.host.rev += 1 }),
    def!(get el "indeterminate" |it, n| it.host.doc.fields.get(&n).is_some_and(|f| f.mixed)),
    def!(set el "indeterminate" |it, n, v| { it.host.doc.field_mut(n).mixed = truthy(v); it.host.rev += 1 }),
    Def("get files", 0, |it, t, a| {
        let n = it.el(t)?;
        if it.host.doc.element(n).map_or("", field::kind) != "file" {
            return Ok(Value::Null);
        }
        it.js(window::JS_NET, "files", t, a)
    }),
    def!(set el "files" |_it, _n, _v| ()),
    def!(get el "valueAsNumber" |it, n| { let k = it.host.doc.element(n).map_or("", field::kind); field::number(k, &it.host.doc.value(n)).unwrap_or(f64::NAN) }),
    def!(set el "valueAsNumber" |it, n, v| {
        let (x, k) = (it.to_num(v)?, it.host.doc.element(n).map_or("", field::kind));
        let s = as_text(k, x);
        it.host.doc.set_value(n, &s);
        it.host.rev += 1
    }),
    def!(get el "valueAsDate" |it, n| {
        let k = it.host.doc.element(n).map_or("", field::kind);
        match field::number(k, &it.host.doc.value(n)).filter(|_| matches!(k, "date" | "month" | "week" | "time")) {
            Some(t) => { let c = it.get(&it.global.into(), "Date")?; it.construct(&c, &[Value::num(t)], None)? }
            None => Value::Null,
        }
    }),
    def!(set el "valueAsDate" |it, n, v| {
        let (x, k) = (if v.is_nil() { f64::NAN } else { it.to_num(v)? }, it.host.doc.element(n).map_or("", field::kind));
        let s = as_text(k, x);
        it.host.doc.set_value(n, &s);
        it.host.rev += 1
    }),
    def!(fun el "stepUp" 0 |it, n, a| step(it, n, a, 1.0)?),
    def!(fun el "stepDown" 0 |it, n, a| step(it, n, a, -1.0)?),
    def!(get el "list" |it, n| { let l = it.host.attr(n, "list").and_then(|i| it.host.by_id(i)).filter(|l| it.host.is_html(*l, "datalist")); it.node_val(l) }),
    def!(get el "width" |it, n| it.host.attr(n, "width").and_then(faces::int).unwrap_or(0)),
    def!(fun el "showPicker" 0 |it, n, _a| it.show_picker(n)),
    FORM_OF, LABELS_OF, VALIDITY, WHY, WILL, CHECK, REPORT, SET_WHY, SEL_START, SEL_END, SEL_DIR, SET_START, SET_END, SET_DIR, SELECT_ALL, SELECT_RANGE, RANGE_TEXT, POP_GET, POP_SET,
];
/// Un numero come lo scrive un campo di quel tipo.
fn as_text(kind: &str, x: f64) -> String {
    if !x.is_finite() {
        return String::new();
    }
    let iso = date::iso(x);
    match kind {
        "date" => iso[..10].into(),
        "month" => iso[..7].into(),
        "datetime-local" => iso.trim_end_matches('Z').trim_end_matches(":00.000").trim_end_matches(".000").into(),
        "time" => iso[11..].trim_end_matches('Z').trim_end_matches(":00.000").trim_end_matches(".000").into(),
        "week" => {
            // il giovedì dice a che anno appartiene la settimana
            let d = math::floor(x / 86_400_000.0) as i64;
            let th = d - (d + 3).rem_euclid(7) + 3;
            let y: i64 = date::iso(th as f64 * 86_400_000.0)[..4].parse().unwrap_or(1970);
            format!("{y:04}-W{:02}", (th - date::days_from_civil(y, 1, 1)) / 7 + 1)
        }
        _ => num_str(x).as_str().into(),
    }
}
pub fn step(it: &mut Interp, n: NodeId, a: &[Value], dir: f64) -> Result<(), Value> {
    let by = if arg(a, 0).is_undef() { 1.0 } else { it.to_num(&a[0])? };
    let k = it.host.doc.element(n).map_or("", field::kind);
    let Some(s) = it.host.doc.step(n) else { return it.dom_error("InvalidStateError", "This form element does not have an allowed value step.") };
    let lim = |a: &str| it.host.attr(n, a).and_then(|v| field::number(k, v));
    let base = lim("min").unwrap_or(0.0);
    let x = field::number(k, &it.host.doc.value(n)).unwrap_or(0.0);
    let on = (x - base) / s;
    // fuori dai gradini, il primo passo porta sul gradino vicino
    let near = math::floor(on + 0.5);
    let to = if (on - near).abs() < 1e-9 { near + dir * by } else if dir > 0.0 { math::floor(on) + by } else { math::floor(on) + 1.0 - by };
    // i conti con la virgola lasciano briciole
    let v = math::floor((base + to * s) * 1e10 + 0.5) / 1e10;
    let v = v.min(lim("max").unwrap_or(f64::MAX)).max(lim("min").unwrap_or(f64::MIN));
    let t = as_text(k, v);
    it.host.doc.set_value(n, &t);
    it.host.rev += 1;
    Ok(())
}

// ── textarea, select, option ──────────────────────────────────────────────────────────────────

pub static TEXTAREA: &[Def] = &[
    VALUE,
    def!(set el "value" |it, n, v| {
        let s = if let Value::Null = v { "".into() } else { it.to_str(v)? };
        it.host.doc.set_value(n, &s.as_str().replace("\r\n", "\n").replace('\r', "\n"));
        it.host.rev += 1
    }),
    def!(get el "defaultValue" |it, n| it.host.doc.text_content(n)),
    def!(set el "defaultValue" |it, n, v| { let s = it.to_str(v)?; it.set_text(n, s.as_str()) }),
    def!(get el "textLength" |it, n| it.host.doc.value(n).encode_utf16().count()),
    def!(get el "type" |_it, _n| "textarea"),
    FORM_OF, LABELS_OF, VALIDITY, WHY, WILL, CHECK, REPORT, SET_WHY, SEL_START, SEL_END, SEL_DIR, SET_START, SET_END, SET_DIR, SELECT_ALL, SELECT_RANGE, RANGE_TEXT,
];
/// Il posto di `n` in un elenco vivo.
fn rank(it: &mut Interp, list: &Value, n: NodeId) -> Option<usize> {
    let (l, h) = it.list_mut(list.obj()?)?;
    l.items(h).iter().position(|k| *k == n)
}
fn option_list(it: &mut Interp, n: NodeId) -> Value {
    let o = it.wrap(n);
    it.once(o, "options", |it| {
        let is = |d: &Document, of: NodeId, k: NodeId| d.element(k).is_some_and(|e| e.is_html("option")) && d.select_of(k) == Some(of);
        it.new_ex("HTMLOptionsCollection", Ex::List(List::new(n, Pick::Has(is), Vec::new()))).into()
    })
}
fn add_option(it: &mut Interp, n: NodeId, a: &[Value]) -> Result<(), Value> {
    let k = it.arg_node(a, 0)?;
    let before = match arg(a, 1) {
        v if v.is_nil() => None,
        v => match it.node_of(v) {
            Some(b) => Some(b),
            None => { let i = it.to_num(v)?; it.host.doc.options(n).get(i as usize).copied().filter(|_| i >= 0.0) }
        },
    };
    let p = before.and_then(|b| it.host.doc.parent(b)).unwrap_or(n);
    it.insert(p, k, before)
}
fn remove_option(it: &mut Interp, n: NodeId, a: &[Value]) -> Result<(), Value> {
    let i = it.to_num(arg(a, 0))?;
    if let Some(o) = it.host.doc.options(n).get(i as usize).copied().filter(|_| i >= 0.0) {
        it.detach(o);
    }
    Ok(())
}
fn set_count(it: &mut Interp, n: NodeId, v: &Value) -> Result<(), Value> {
    let (want, v) = (it.to_num(v)? as usize, it.host.doc.options(n));
    v.iter().skip(want).for_each(|o| it.detach(*o));
    for _ in v.len()..want.min(10_000) {
        let o = it.new_el("option", Namespace::Html);
        it.insert(n, o, None)?;
    }
    Ok(())
}
fn pick(it: &mut Interp, n: NodeId, i: f64) {
    let o = it.host.doc.options(n).get(i as usize).copied().filter(|_| i >= 0.0);
    it.host.doc.choose(n, o);
    it.host.rev += 1;
}
pub static SELECT: &[Def] = &[
    VALUE,
    def!(set el "value" |it, n, v| {
        let s = it.to_str(v)?;
        let o = it.host.doc.options(n).into_iter().find(|o| it.host.doc.value(*o) == s.as_str());
        it.host.doc.choose(n, o);
        it.host.rev += 1
    }),
    def!(get el "selectedIndex" |it, n| { let c = it.host.doc.chosen(n).first().copied(); c.and_then(|c| it.host.doc.options(n).iter().position(|o| *o == c)).map_or(-1, |i| i as i32) }),
    def!(set el "selectedIndex" |it, n, v| { let i = it.to_num(v)?; pick(it, n, i) }),
    Def("get options", 0, |it, t, _| { let n = it.el(t)?; Ok(option_list(it, n)) }),
    def!(get el "selectedOptions" |it, n| { let v = it.host.doc.chosen(n); let l = it.frozen(v); if let Value::Obj(o) = l { it.heap[o].proto = Some(it.face("HTMLCollection")) } l }),
    def!(get el "length" |it, n| it.host.doc.options(n).len()),
    def!(set el "length" |it, n, v| set_count(it, n, v)?),
    def!(get el "type" |it, n| if it.host.attr(n, "multiple").is_some() { "select-multiple" } else { "select-one" }),
    def!(fun el "item" 1 |it, n, a| { let i = it.to_num(arg(a, 0))?; let o = it.host.doc.options(n).get(i as usize).copied().filter(|_| i >= 0.0); it.node_val(o) }),
    def!(fun el "namedItem" 1 |it, n, a| { let k = it.arg_str(a, 0)?; let o = it.host.doc.options(n).into_iter().find(|o| it.host.attr(*o, "id") == Some(k.as_str()) || it.host.attr(*o, "name") == Some(k.as_str())); it.node_val(o) }),
    def!(fun el "add" 1 |it, n, a| add_option(it, n, a)?),
    def!(fun el "remove" 0 |it, n, a| if a.is_empty() { it.detach(n) } else { remove_option(it, n, a)? }),
    def!(fun el "showPicker" 0 |it, n, _a| it.show_picker(n)),
    FORM_OF, LABELS_OF, VALIDITY, WHY, WILL, CHECK, REPORT, SET_WHY,
];
/// Il menu di un elenco `options`.
fn of_list(it: &mut Interp, t: &Value) -> Result<NodeId, Value> {
    match it.ex(t) {
        Some(Ex::List(l)) => Ok(l.of),
        _ => it.fail("TypeError", "Illegal invocation"),
    }
}
pub static OPTIONS: &[Def] = &[
    Def("get length", 0, super::lists::length),
    Def("set length", 1, |it, t, a| { let n = of_list(it, t)?; set_count(it, n, arg(a, 0))?; it.done() }),
    Def("add", 1, |it, t, a| { let n = of_list(it, t)?; add_option(it, n, a)?; it.done() }),
    Def("remove", 1, |it, t, a| { let n = of_list(it, t)?; remove_option(it, n, a)?; it.done() }),
    Def("get selectedIndex", 0, |it, t, _| { let n = of_list(it, t)?; let s = it.wrap(n); it.get(&s.into(), "selectedIndex") }),
    Def("set selectedIndex", 1, |it, t, a| { let n = of_list(it, t)?; let i = it.to_num(arg(a, 0))?; pick(it, n, i); Ok(Value::Undef) }),
];
pub static OPTION: &[Def] = &[
    VALUE,
    def!(set el "value" |it, n, v| { let s = it.to_str(v)?; it.set_attr(n, "value", Some(s.as_str())) }),
    def!(get el "text" |it, n| it.host.doc.text_content(n).split_ascii_whitespace().collect::<Vec<_>>().join(" ")),
    def!(set el "text" |it, n, v| { let s = it.to_str(v)?; it.set_text(n, s.as_str()) }),
    def!(get el "label" |it, n| it.host.attr(n, "label").filter(|l| !l.is_empty()).map_or_else(|| it.host.doc.text_content(n).trim().to_string(), |l| l.to_string())),
    def!(set el "label" |it, n, v| { let s = it.to_str(v)?; it.set_attr(n, "label", Some(s.as_str())) }),
    def!(get el "selected" |it, n| it.host.doc.selected(n)),
    def!(set el "selected" |it, n, v| {
        let on = truthy(v);
        match it.host.doc.select_of(n).filter(|s| it.host.attr(*s, "multiple").is_none()) {
            Some(s) if on => it.host.doc.choose(s, Some(n)),
            _ => it.host.doc.field_mut(n).checked = Some(on),
        }
        it.host.rev += 1
    }),
    def!(get el "index" |it, n| it.host.doc.select_of(n).and_then(|s| { let l = option_list(it, s); rank(it, &l, n) }).unwrap_or(0)),
    def!(get el "form" |it, n| { let f = it.host.doc.select_of(n).and_then(|s| it.host.doc.form_of(s)); it.node_val(f) }),
];
pub static DATALIST: &[Def] = &[Def("get options", 0, |it, t, _| {
    let n = it.el(t)?;
    let o = it.wrap(n);
    Ok(it.once(o, "options", |it| it.new_ex("HTMLCollection", Ex::List(List::new(n, Pick::Tag("option".into()), Vec::new()))).into()))
})];
pub static RADIOS: &[Def] = &[
    Def("get value", 0, |it, t, _| {
        let Some(o) = t.obj() else { return Ok(Value::Undef) };
        let v = it.list_mut(o).and_then(|(l, h)| l.items(h).iter().copied().find(|n| h.doc.checked(*n)));
        Ok(v.map_or("".into(), |n| it.host.doc.value(n).into_owned()).into())
    }),
    Def("set value", 1, |it, t, a| {
        let (Some(o), s) = (t.obj(), it.arg_str(a, 0)?) else { return Ok(Value::Undef) };
        if let Some(n) = it.list_mut(o).and_then(|(l, h)| l.items(h).iter().copied().find(|n| h.doc.value(*n) == s.as_str())) {
            it.host.doc.set_checked(n, true);
            it.host.rev += 1;
        }
        Ok(Value::Undef)
    }),
];

// ── form, fieldset, label, output, progress ───────────────────────────────────────────────────

pub static FORM: &[Def] = &[
    def!(get el "elements" |it, n| it.elements(n)),
    def!(get el "length" |it, n| { let o = it.elements(n); it.list_mut(o).map_or(0, |(l, h)| l.items(h).len()) }),
    def!(get el "action" |it, n| match it.host.attr(n, "action").filter(|a| !a.trim().is_empty()) { Some(a) => it.host.resolve(a.trim()).map_or(a.into(), |u| u.as_string()), None => it.host.url.clone() }),
    def!(set el "action" |it, n, v| { let s = it.to_str(v)?; it.set_attr(n, "action", Some(s.as_str())) }),
    def!(fun el "submit" 0 |it, n, _a| if it.host.live(n) { it.send_form(n, None) }),
    def!(fun el "requestSubmit" 0 |it, n, a| { let by = if arg(a, 0).is_nil() { None } else { Some(it.arg_node(a, 0)?) }; it.submit(n, by) }),
    def!(fun el "reset" 0 |it, n, _a| it.reset_form(n)),
    CHECK, REPORT,
];
pub static FIELDSET: &[Def] = &[
    def!(get el "elements" |it, n| {
        let o = it.wrap(n);
        let is = |d: &Document, _: NodeId, k: NodeId| d.element(k).is_some_and(|e| matches!(&*e.name, "button" | "fieldset" | "input" | "object" | "output" | "select" | "textarea"));
        it.once(o, "elements", |it| it.new_ex("HTMLCollection", Ex::List(List::new(n, Pick::Has(is), Vec::new()))).into())
    }),
    def!(get el "type" |_it, _n| "fieldset"),
    FORM_OF, VALIDITY, WHY, WILL, CHECK, REPORT, SET_WHY,
];
pub static LABEL: &[Def] = &[
    def!(get el "control" |it, n| { let c = it.host.doc.label_target(n); it.node_val(c) }),
    def!(get el "form" |it, n| { let f = it.host.doc.label_target(n).and_then(|c| it.host.doc.form_of(c)); it.node_val(f) }),
];
pub static OUTPUT: &[Def] = &[
    def!(get el "value" |it, n| it.host.doc.text_content(n)),
    // cambiato il testo, quello di prima resta per `reset()`
    def!(set el "value" |it, n, v| {
        let s = it.to_str(v)?;
        let old = it.host.doc.text_content(n);
        it.host.doc.field_mut(n).value.get_or_insert(old);
        it.set_text(n, s.as_str())
    }),
    def!(get el "defaultValue" |it, n| it.host.doc.fields.get(&n).and_then(|f| f.value.clone()).unwrap_or_else(|| it.host.doc.text_content(n))),
    def!(set el "defaultValue" |it, n, v| {
        let s = it.to_str(v)?;
        match it.host.doc.fields.get_mut(&n).and_then(|f| f.value.as_mut()) {
            Some(old) => *old = s.as_str().into(),
            None => it.set_text(n, s.as_str()),
        }
    }),
    def!(get el "type" |_it, _n| "output"),
    FORM_OF, LABELS_OF, VALIDITY, WHY, WILL, CHECK, REPORT, SET_WHY,
];
fn progress(it: &Interp, n: NodeId) -> (Option<f64>, f64) {
    let num = |k: &str| it.host.attr(n, k).map(str_num).filter(|v| v.is_finite());
    let max = num("max").filter(|m| *m > 0.0).unwrap_or(1.0);
    (num("value").map(|v| v.max(0.0).min(max)), max)
}
pub static PROGRESS: &[Def] = &[
    def!(get el "value" |it, n| Value::num(progress(it, n).0.unwrap_or(0.0))),
    def!(set el "value" |it, n, v| { let x = it.to_num(v)?; it.set_attr(n, "value", Some(num_str(x).as_str())) }),
    def!(get el "position" |it, n| match progress(it, n) { (Some(v), m) => Value::num(v / m), _ => Value::Int(-1) }),
    LABELS_OF,
];
/// I numeri di `<meter>`: minimo, massimo, valore, soglia bassa, soglia alta, valore migliore.
fn meter(it: &Interp, n: NodeId, i: usize) -> Value {
    let num = |k: &str| it.host.attr(n, k).map(str_num).filter(|v| v.is_finite());
    let lo = num("min").unwrap_or(0.0);
    let hi = num("max").unwrap_or(1.0).max(lo);
    let within = |v: f64, lo: f64| v.min(hi).max(lo);
    let low = within(num("low").unwrap_or(lo), lo);
    Value::num([lo, hi, within(num("value").unwrap_or(0.0), lo), low, within(num("high").unwrap_or(hi), low), within(num("optimum").unwrap_or((lo + hi) / 2.0), lo)][i])
}
fn set_meter(it: &mut Interp, n: NodeId, k: &str, v: &Value) -> Result<(), Value> {
    let x = it.to_num(v)?;
    it.set_attr(n, k, Some(num_str(x).as_str()));
    Ok(())
}
pub static METER: &[Def] = &[
    def!(get el "min" |it, n| meter(it, n, 0)),
    def!(set el "min" |it, n, v| set_meter(it, n, "min", v)?),
    def!(get el "max" |it, n| meter(it, n, 1)),
    def!(set el "max" |it, n, v| set_meter(it, n, "max", v)?),
    def!(get el "value" |it, n| meter(it, n, 2)),
    def!(set el "value" |it, n, v| set_meter(it, n, "value", v)?),
    def!(get el "low" |it, n| meter(it, n, 3)),
    def!(set el "low" |it, n, v| set_meter(it, n, "low", v)?),
    def!(get el "high" |it, n| meter(it, n, 4)),
    def!(set el "high" |it, n, v| set_meter(it, n, "high", v)?),
    def!(get el "optimum" |it, n| meter(it, n, 5)),
    def!(set el "optimum" |it, n, v| set_meter(it, n, "optimum", v)?),
    LABELS_OF,
];
pub static DIALOG: &[Def] = &[
    def!(fun el "show" 0 |it, n, _a| it.open_dialog(n, false)?),
    def!(fun el "showModal" 0 |it, n, _a| it.open_dialog(n, true)?),
    def!(fun el "close" 0 |it, n, a| { let v = if arg(a, 0).is_undef() { None } else { Some(it.arg_str(a, 0)?.as_str().into()) }; it.close_dialog(n, v) }),
    def!(fun el "requestClose" 0 |it, n, a| { let v = if arg(a, 0).is_undef() { None } else { Some(it.arg_str(a, 0)?.as_str().into()) }; if it.tell(n, "cancel", event::CANCEL) { it.close_dialog(n, v) } }),
    def!(get el "returnValue" |it, n| { let o = it.wrap(n); it.slot(o, "result").unwrap_or("".into()) }),
    def!(set el "returnValue" |it, n, v| { let s = it.to_str(v)?; let o = it.wrap(n); it.set_slot(o, "result", s.into()) }),
];

// ── Immagini, disegni, cornici ────────────────────────────────────────────────────────────────

pub static IMAGE: &[Def] = &[
    def!(get el "width" |it, n| it.host.attr(n, "width").and_then(faces::int).unwrap_or(it.natural(n).0)),
    def!(get el "height" |it, n| it.host.attr(n, "height").and_then(faces::int).unwrap_or(it.natural(n).1)),
    def!(set el "width" |it, n, v| { let x = it.to_num(v)?; it.set_attr(n, "width", Some(&to_i32(x).to_string())) }),
    def!(set el "height" |it, n, v| { let x = it.to_num(v)?; it.set_attr(n, "height", Some(&to_i32(x).to_string())) }),
    def!(get el "naturalWidth" |it, n| it.natural(n).0),
    def!(get el "naturalHeight" |it, n| it.natural(n).1),
    def!(get el "complete" |it, n| !it.host.load.coming(n) || it.natural(n).0 > 0),
    def!(get el "currentSrc" |it, n| it.host.doc.element(n).and_then(crate::img_src).map_or(String::new(), |s| it.host.resolve(s).map_or(s.into(), |u| u.as_string()))),
    def!(get el "x" |it, n| Value::num(it.rect(n)[0])),
    def!(get el "y" |it, n| Value::num(it.rect(n)[1])),
    Def("decode", 0, |it, t, _| {
        let n = it.el(t)?;
        let p = it.new_promise();
        it.hold(&p.into());
        let url = it.host.doc.element(n).and_then(crate::img_src).and_then(|s| it.host.resolve(s)).map(|u| u.as_string());
        if it.host.load.coming(n) {
            it.host.load.decoding.push((n, p));
        } else {
            let ok = url.is_some_and(|u| it.host.show.images.find(&u).is_some());
            it.decoded(p, ok);
        }
        Ok(p.into())
    }),
];
pub static CANVAS: &[Def] = &[
    def!(fun el "getContext" 1 |_it, _n, _a| Value::Null),
    def!(fun el "toDataURL" 0 |_it, _n, _a| "data:,"),
    def!(fun el "toBlob" 1 |it, _n, a| { it.set_timer(0.0, arg(a, 0).clone(), alloc::vec![Value::Null], None); }),
];
pub static FRAME: &[Def] = &[
    def!(get el "contentWindow" |_it, _n| Value::Null),
    def!(get el "contentDocument" |_it, _n| Value::Null),
    def!(fun el "getSVGDocument" 0 |_it, _n, _a| Value::Null),
];

// ── Tabelle ───────────────────────────────────────────────────────────────────────────────────

fn kids(it: &Interp, n: NodeId, names: &[&str]) -> Vec<NodeId> {
    it.host.doc.children(n).iter().copied().filter(|k| names.iter().any(|t| it.host.is_html(*k, t))).collect()
}
/// Le righe di una tabella nell'ordine in cui si vedono: intestazione, corpo, piede.
fn rows(d: &Document, t: NodeId) -> Vec<NodeId> {
    let is = |k: NodeId, name: &str| d.element(k).is_some_and(|e| e.is_html(name));
    let part = |name: &str| d.children(t).iter().copied().filter(|k| is(*k, name)).flat_map(|s| d.children(s).iter().copied().filter(|k| is(*k, "tr"))).collect::<Vec<_>>();
    let body = d.children(t).iter().copied().flat_map(|k| if is(k, "tr") { alloc::vec![k] } else if is(k, "tbody") { d.children(k).iter().copied().filter(|k| is(*k, "tr")).collect() } else { Vec::new() });
    part("thead").into_iter().chain(body).chain(part("tfoot")).collect()
}
fn row_list(it: &mut Interp, t: NodeId) -> Value {
    let o = it.wrap(t);
    it.once(o, "rows", |it| it.new_ex("HTMLCollection", Ex::List(List::new(t, Pick::Rows, Vec::new()))).into())
}
fn table_of(it: &Interp, n: NodeId) -> Option<NodeId> {
    let mut at = it.host.doc.parent(n);
    while let Some(x) = at.filter(|x| !it.host.is_html(*x, "table")) {
        at = it.host.doc.parent(x);
    }
    at
}
fn list_of(it: &mut Interp, n: NodeId, key: &'static str, is: fn(&Document, NodeId, NodeId) -> bool) -> Value {
    let o = it.wrap(n);
    it.once(o, key, |it| it.new_ex("HTMLCollection", Ex::List(List::new(n, Pick::Has(is), Vec::new()))).into())
}
/// Mette un elemento nuovo al posto `i` fra quelli di `v` (−1 = in fondo).
fn put_new(it: &mut Interp, p: NodeId, v: &[NodeId], i: &Value, name: &str) -> Res {
    let i = if i.is_undef() { -1.0 } else { it.to_num(i)? };
    if i < -1.0 || i > v.len() as f64 {
        return it.dom_error("IndexSizeError", &brief!("The index provided ({}) is outside the range [-1, {}].", num_str(i), v.len()));
    }
    let n = it.new_el(name, Namespace::Html);
    let before = if i < 0.0 { None } else { v.get(i as usize).copied() };
    let p = before.and_then(|b| it.host.doc.parent(b)).unwrap_or(p);
    it.insert(p, n, before)?;
    Ok(it.wrap(n).into())
}
fn delete(it: &mut Interp, v: &[NodeId], i: &Value) -> Result<(), Value> {
    let i = it.to_num(i)?;
    let n = if i == -1.0 { v.last() } else { v.get(i as usize).filter(|_| i >= 0.0) };
    match n {
        Some(n) => it.detach(*n),
        None if i == -1.0 => {}
        None => return it.dom_error("IndexSizeError", "The index provided is outside the range."),
    }
    Ok(())
}
fn part(it: &mut Interp, n: NodeId, name: &str, make: bool) -> Res {
    if let Some(k) = kids(it, n, &[name]).first() {
        return Ok(it.wrap(*k).into());
    }
    if !make {
        return Ok(Value::Null);
    }
    let k = it.new_el(name, Namespace::Html);
    let before = match name {
        "caption" => it.host.doc.children(n).first().copied(),
        "thead" => it.host.doc.children(n).iter().copied().find(|k| it.host.doc.element(*k).is_some_and(|e| !matches!(&*e.name, "caption" | "colgroup"))),
        _ => None,
    };
    it.insert(n, k, before)?;
    Ok(it.wrap(k).into())
}
pub static TABLE: &[Def] = &[
    def!(get el "rows" |it, n| row_list(it, n)),
    def!(get el "tBodies" |it, n| list_of(it, n, "tBodies", |d, t, k| d.parent(k) == Some(t) && d.element(k).is_some_and(|e| e.is_html("tbody")))),
    def!(get el "tHead" |it, n| part(it, n, "thead", false)?),
    def!(get el "tFoot" |it, n| part(it, n, "tfoot", false)?),
    def!(get el "caption" |it, n| part(it, n, "caption", false)?),
    def!(fun el "createTHead" 0 |it, n, _a| part(it, n, "thead", true)?),
    def!(fun el "createTFoot" 0 |it, n, _a| part(it, n, "tfoot", true)?),
    def!(fun el "createCaption" 0 |it, n, _a| part(it, n, "caption", true)?),
    def!(fun el "createTBody" 0 |it, n, _a| { let k = it.new_el("tbody", Namespace::Html); let last = kids(it, n, &["tbody"]).last().and_then(|b| it.host.sibling(*b, 1, false)); it.insert(n, k, last)?; it.wrap(k) }),
    def!(fun el "deleteTHead" 0 |it, n, _a| if let Some(k) = kids(it, n, &["thead"]).first() { it.detach(*k) }),
    def!(fun el "deleteTFoot" 0 |it, n, _a| if let Some(k) = kids(it, n, &["tfoot"]).first() { it.detach(*k) }),
    def!(fun el "deleteCaption" 0 |it, n, _a| if let Some(k) = kids(it, n, &["caption"]).first() { it.detach(*k) }),
    def!(fun el "insertRow" 0 |it, n, a| {
        let v = rows(&it.host.doc, n);
        let p = match v.last().and_then(|r| it.host.doc.parent(*r)).or(kids(it, n, &["tbody"]).last().copied()) {
            Some(p) => p,
            None => { let b = it.new_el("tbody", Namespace::Html); it.insert(n, b, None)?; b }
        };
        put_new(it, p, &v, arg(a, 0), "tr")?
    }),
    def!(fun el "deleteRow" 1 |it, n, a| { let v = rows(&it.host.doc, n); delete(it, &v, arg(a, 0))? }),
];
pub static SECTION: &[Def] = &[
    def!(get el "rows" |it, n| list_of(it, n, "rows", |d, t, k| d.parent(k) == Some(t) && d.element(k).is_some_and(|e| e.is_html("tr")))),
    def!(fun el "insertRow" 0 |it, n, a| { let v = kids(it, n, &["tr"]); put_new(it, n, &v, arg(a, 0), "tr")? }),
    def!(fun el "deleteRow" 1 |it, n, a| { let v = kids(it, n, &["tr"]); delete(it, &v, arg(a, 0))? }),
];
pub static ROW: &[Def] = &[
    def!(get el "cells" |it, n| list_of(it, n, "cells", |d, t, k| d.parent(k) == Some(t) && d.element(k).is_some_and(|e| e.is_html("td") || e.is_html("th")))),
    def!(get el "rowIndex" |it, n| table_of(it, n).and_then(|t| { let l = row_list(it, t); rank(it, &l, n) }).map_or(-1, |i| i as i32)),
    def!(get el "sectionRowIndex" |it, n| it.host.doc.parent(n).and_then(|p| kids(it, p, &["tr"]).iter().position(|r| *r == n)).map_or(-1, |i| i as i32)),
    def!(fun el "insertCell" 0 |it, n, a| { let v = kids(it, n, &["td", "th"]); put_new(it, n, &v, arg(a, 0), "td")? }),
    def!(fun el "deleteCell" 1 |it, n, a| { let v = kids(it, n, &["td", "th"]); delete(it, &v, arg(a, 0))? }),
];
pub static CELL: &[Def] = &[def!(get el "cellIndex" |it, n| it.host.doc.parent(n).and_then(|p| kids(it, p, &["td", "th"]).iter().position(|c| *c == n)).map_or(-1, |i| i as i32))];

/// Le righe di una tabella, per il suo elenco.
pub fn table_rows(d: &Document, t: NodeId) -> Vec<NodeId> {
    rows(d, t)
}
