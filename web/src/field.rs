//! Lo stato dei campi di una pagina: quello scritto nel documento e quello cambiato dopo ([`Field`]). Lo leggono
//! l'impaginazione, i selettori, gli script e l'invio dei moduli.
use crate::dom::{Document, Element, Field, NodeData, NodeId};
use alloc::borrow::Cow;
use alloc::string::String;
use alloc::vec::Vec;

const TYPES: &[&str] = &[
    "hidden", "text", "search", "tel", "url", "email", "password", "date", "month", "week", "time", "datetime-local", "number", "range", "color", "checkbox", "radio", "file", "submit", "image", "reset", "button",
];
/// Il tipo di un `<input>`: sconosciuto o assente = `text`.
pub fn kind(e: &Element) -> &'static str {
    let t = e.attr("type").unwrap_or("");
    TYPES.iter().find(|k| k.eq_ignore_ascii_case(t)).unwrap_or(&"text")
}
/// Un campo in cui si scrive.
pub fn typed(e: &Element) -> bool {
    e.is_html("textarea") || e.is_html("input") && !matches!(kind(e), "hidden" | "range" | "color" | "checkbox" | "radio" | "file" | "submit" | "image" | "reset" | "button")
}
/// Il valore come lo tiene il campo: senza a capo, e vuoto se non è un numero o una data.
fn clean<'a>(kind: &str, v: Cow<'a, str>) -> Cow<'a, str> {
    let line = |v: Cow<'a, str>| if v.contains(['\n', '\r']) { v.replace(['\n', '\r'], "").into() } else { v };
    match kind {
        "number" => if crate::js::str_num(&v).is_finite() && !v.trim().is_empty() { v } else { "".into() },
        "date" | "month" | "week" | "time" | "datetime-local" => if number(kind, &v).is_some() { v } else { "".into() },
        "color" => {
            let ok = v.len() == 7 && v.starts_with('#') && v[1..].bytes().all(|b| b.is_ascii_hexdigit());
            if ok { v.to_ascii_lowercase().into() } else { "#000000".into() }
        }
        "url" | "email" => { let v = line(v); if v.trim().len() == v.len() { v } else { String::from(v.trim()).into() } }
        "text" | "search" | "tel" | "password" => line(v),
        _ => v,
    }
}

/// Le ragioni di [`Document::problem`], nell'ordine di `ValidityState`.
pub const MISSING: u16 = 1;
pub const TYPE: u16 = 2;
pub const PATTERN: u16 = 4;
pub const LONG: u16 = 8;
pub const SHORT: u16 = 16;
pub const UNDER: u16 = 32;
pub const OVER: u16 = 64;
pub const STEP: u16 = 128;
pub const CUSTOM: u16 = 256;

/// Il valore di un campo come numero: le date in millisecondi.
pub fn number(kind: &str, v: &str) -> Option<f64> {
    let parse_iso = |s: &str| crate::js::date::parse_iso(s).map(|x| x.0);
    match kind {
        "number" | "range" => Some(crate::js::str_num(v)).filter(|x| x.is_finite() && !v.trim().is_empty()),
        "date" => {
            // il 30 febbraio non è una data
            let mut p = v.split('-').map(|x| x.parse::<i64>().unwrap_or(0));
            let (y, m, d) = (p.next()?, p.next()?, p.next()?);
            let first = |y, m| crate::js::date::days_from_civil(y, m, 1);
            let days = first(y + m / 12, m % 12 + 1) - first(y, m);
            (v.len() >= 10 && d <= days).then(|| parse_iso(v)).flatten()
        }
        "datetime-local" => parse_iso(&alloc::format!("{v}Z")),
        "time" => parse_iso(&alloc::format!("1970-01-01T{v}Z")),
        "month" => (v.len() >= 7).then(|| parse_iso(&alloc::format!("{v}-01"))).flatten(),
        "week" => {
            let (y, w) = v.split_once("-W")?;
            // la settimana 1 è quella del 4 gennaio, e comincia di lunedì
            let d = crate::js::date::days_from_civil(y.parse().ok()?, 1, 4);
            Some((d - (d + 3).rem_euclid(7) + (w.parse::<i64>().ok()? - 1) * 7) as f64 * 86_400_000.0)
        }
        _ => None,
    }
}

impl Document {
    pub fn field_mut(&mut self, n: NodeId) -> &mut Field {
        self.fields.entry(n).or_default()
    }
    /// `value`
    pub fn value(&self, n: NodeId) -> Cow<'_, str> {
        let Some(e) = self.element(n) else { return "".into() };
        let own = self.fields.get(&n).and_then(|f| f.value.as_deref());
        match &*e.name {
            "textarea" => own.map_or_else(|| self.text_content(n).into(), |v| v.into()),
            "select" => self.chosen(n).first().map_or("".into(), |o| self.value(*o)),
            "option" => e.attr("value").map_or_else(|| self.text_content(n).split_ascii_whitespace().collect::<Vec<_>>().join(" ").into(), |v| v.into()),
            "input" => {
                let k = kind(e);
                let v = own.or(e.attr("value"));
                match k {
                    "checkbox" | "radio" => v.unwrap_or("on").into(),
                    "range" => {
                        let num = |k, d| e.attr(k).map(crate::js::str_num).filter(|v| v.is_finite()).unwrap_or(d);
                        let (lo, hi) = (num("min", 0.0), num("max", 100.0));
                        let given = v.filter(|v| !v.trim().is_empty()).map(crate::js::str_num).filter(|v| v.is_finite());
                        // senza un valore sta a metà; poi il passo più vicino, che non superi il massimo
                        let x = given.unwrap_or((lo + hi) / 2.0).min(hi).max(lo);
                        let y = match e.attr("step") {
                            Some(s) if s.trim().eq_ignore_ascii_case("any") => x,
                            s => {
                                let s = s.map(crate::js::str_num).filter(|s| *s > 0.0).unwrap_or(1.0);
                                let y = lo + crate::js::math::floor((x - lo) / s + 0.5) * s;
                                if y > hi { y - s } else { y }
                            }
                        };
                        if given == Some(y) { v.unwrap_or("").into() } else { String::from(crate::js::num_str(y).as_str()).into() }
                    }
                    k => clean(k, v.unwrap_or("").into()),
                }
            }
            _ => e.attr("value").unwrap_or("").into(),
        }
    }
    /// Scrive un valore in un campo.
    pub fn set_value(&mut self, n: NodeId, v: &str) {
        let k = self.element(n).map_or("", |e| if e.is_html("input") { kind(e) } else { "" });
        let v = String::from(clean(k, v.into()));
        let end = v.encode_utf16().count() as u32;
        let f = self.field_mut(n);
        if f.value.as_deref() != Some(&v) {
            f.sel = (end, end, false);
        }
        f.value = Some(v);
    }
    pub fn checked(&self, n: NodeId) -> bool {
        self.fields.get(&n).and_then(|f| f.checked).unwrap_or_else(|| self.element(n).is_some_and(|e| e.attr("checked").is_some()))
    }
    /// Mette o toglie la spunta; un bottone tondo la toglie agli altri del suo gruppo.
    pub fn set_checked(&mut self, n: NodeId, on: bool) {
        if on {
            for k in self.group(n) {
                if self.checked(k) {
                    self.field_mut(k).checked = Some(false);
                }
            }
        }
        self.field_mut(n).checked = Some(on);
    }
    /// Gli altri bottoni tondi dello stesso gruppo.
    pub fn group(&self, n: NodeId) -> Vec<NodeId> {
        let radio = |e: &Element| e.is_html("input") && kind(e) == "radio";
        let Some(name) = self.element(n).filter(|e| radio(e)).and_then(|e| e.attr("name")).filter(|n| !n.is_empty()) else { return Vec::new() };
        let form = self.form_of(n);
        self.walk(self.root(n)).filter(|k| *k != n && self.element(*k).is_some_and(|e| radio(e) && e.attr("name") == Some(name)) && self.form_of(*k) == form).collect()
    }
    /// Le voci di un menu a scelta.
    pub fn options(&self, select: NodeId) -> Vec<NodeId> {
        self.walk(select).filter(|n| self.element(*n).is_some_and(|e| e.is_html("option"))).collect()
    }
    pub fn select_of(&self, mut n: NodeId) -> Option<NodeId> {
        while let Some(p) = self.parent(n) {
            if self.element(p).is_some_and(|e| e.is_html("select")) {
                return Some(p);
            }
            n = p;
        }
        None
    }
    /// Le voci scelte: senza una scelta un menu semplice prende la prima buona.
    pub fn chosen(&self, select: NodeId) -> Vec<NodeId> {
        let v = self.options(select);
        let on: Vec<NodeId> = v.iter().copied().filter(|o| self.picked(*o)).collect();
        let Some(e) = self.element(select) else { return on };
        if e.attr("multiple").is_some() {
            return on;
        }
        match on.last() {
            Some(o) => alloc::vec![*o],
            // una scelta tolta apposta (`selectedIndex = -1`) resta vuota
            None if e.attr("size").and_then(|s| s.trim().parse().ok()).unwrap_or(1) > 1 || v.iter().any(|o| self.fields.get(o).is_some_and(|f| f.mixed)) => Vec::new(),
            None => v.iter().copied().find(|o| !self.disabled(*o)).into_iter().collect(),
        }
    }
    pub fn selected(&self, option: NodeId) -> bool {
        match self.select_of(option) {
            Some(s) => self.chosen(s).contains(&option),
            None => self.picked(option),
        }
    }
    /// Una voce segnata come scelta, da chi guarda o dalla pagina.
    pub fn picked(&self, option: NodeId) -> bool {
        self.fields.get(&option).and_then(|f| f.checked).unwrap_or_else(|| self.element(option).is_some_and(|e| e.attr("selected").is_some()))
    }
    /// Sceglie una voce sola (`None` = nessuna).
    pub fn choose(&mut self, select: NodeId, option: Option<NodeId>) {
        for o in self.options(select) {
            let f = self.field_mut(o);
            (f.checked, f.mixed) = (Some(Some(o) == option), option.is_none());
        }
    }
    /// Il modulo di un campo: quello indicato da `form="…"`, o quello che lo contiene.
    pub fn form_of(&self, n: NodeId) -> Option<NodeId> {
        let is_form = |k: &NodeId| self.element(*k).is_some_and(|e| e.is_html("form"));
        if let Some(id) = self.element(n).and_then(|e| e.attr("form")) {
            return self.walk(Document::ROOT).find(|k| self.element(*k).is_some_and(|e| e.id() == Some(id))).filter(is_form);
        }
        let mut at = self.parent(n);
        while let Some(p) = at.filter(|p| !is_form(p)) {
            at = self.parent(p);
        }
        at
    }
    /// I campi di un modulo, in ordine.
    pub fn controls(&self, form: NodeId) -> Vec<NodeId> {
        let ours = |e: &Element| matches!(&*e.name, "button" | "fieldset" | "input" | "object" | "output" | "select" | "textarea");
        // quelli fuori dal modulo hanno `form="…"`
        self.walk(self.root(form)).filter(|k| self.element(*k).is_some_and(ours) && self.form_of(*k) == Some(form)).collect()
    }
    /// La cima dell'albero in cui sta un nodo: il documento, o un pezzo ancora staccato.
    fn root(&self, mut n: NodeId) -> NodeId {
        while let Some(p) = self.parent(n) {
            n = p;
        }
        n
    }
    /// Spento, da sé o perché lo è il gruppo che lo contiene.
    pub fn disabled(&self, n: NodeId) -> bool {
        let Some(e) = self.element(n) else { return false };
        if !matches!(&*e.name, "button" | "input" | "select" | "textarea" | "fieldset" | "option" | "optgroup") {
            return false;
        }
        let off = |k: NodeId| self.element(k).is_some_and(|e| e.attr("disabled").is_some());
        if off(n) {
            return true;
        }
        let (mut at, mut from) = (self.parent(n), n);
        while let Some(p) = at {
            let Some(up) = self.element(p) else { break };
            if up.is_html("optgroup") && e.is_html("option") && off(p) {
                return true;
            }
            if up.is_html("fieldset") && off(p) {
                // la prima leggenda resta accesa
                let legend = self.children(p).iter().find(|k| self.element(**k).is_some_and(|e| e.is_html("legend")));
                if legend != Some(&from) {
                    return true;
                }
            }
            (from, at) = (p, self.parent(p));
        }
        false
    }
    /// Che cosa non va nel valore di un campo (`validity`); 0 = va bene.
    pub fn problem(&self, n: NodeId) -> u16 {
        let Some(e) = self.element(n) else { return 0 };
        let k = if e.is_html("input") { kind(e) } else { "" };
        let field = match &*e.name {
            "input" => !matches!(k, "hidden" | "reset" | "button"),
            "select" | "textarea" => true,
            "button" => !matches!(e.attr("type"), Some("button" | "reset")),
            _ => false,
        };
        if !field || self.disabled(n) || e.attr("readonly").is_some() {
            return 0;
        }
        let f = self.fields.get(&n);
        let mut out = if f.is_some_and(|f| !f.error.is_empty()) { CUSTOM } else { 0 };
        let v = self.value(n);
        let need = e.attr("required").is_some();
        let on = |k: NodeId| self.checked(k);
        let missing = match k {
            "checkbox" => !on(n),
            "radio" => {
                let all = self.group(n);
                !on(n) && !all.iter().any(|k| on(*k)) && (need || all.iter().any(|k| self.element(*k).is_some_and(|e| e.attr("required").is_some())))
            }
            _ => v.is_empty(),
        };
        if missing && (need || k == "radio") && !matches!(k, "range" | "color" | "submit" | "image") && e.name != "button" {
            out |= MISSING;
        }
        if v.is_empty() || e.name == "select" || e.name == "button" {
            return out;
        }
        match k {
            "email" => {
                let ok = |m: &str| m.split_once('@').is_some_and(|(a, d)| !a.is_empty() && !d.is_empty() && !d.contains('@') && !m.contains(|c: char| c.is_whitespace() || matches!(c, ',' | '<' | '>' | '(' | ')')) && d.split('.').all(|p| !p.is_empty() && !p.starts_with('-') && !p.ends_with('-')));
                if !(if e.attr("multiple").is_some() { v.split(',').all(|m| ok(m.trim())) } else { ok(&v) }) {
                    out |= TYPE;
                }
            }
            "url" if crate::url::Url::parse(&v).is_err() => out |= TYPE,
            _ => {}
        }
        // la lunghezza conta solo se il valore è stato cambiato
        if f.is_some_and(|f| f.value.is_some()) && typed(e) {
            let (len, lim) = (v.encode_utf16().count(), |k| e.attr(k).and_then(|v| v.trim().parse::<usize>().ok()));
            if lim("maxlength").is_some_and(|m| len > m) {
                out |= LONG;
            }
            if lim("minlength").is_some_and(|m| len < m) {
                out |= SHORT;
            }
        }
        if let (true, Some(p)) = (typed(e) && e.name == "input", e.attr("pattern")) {
            let re = crate::js::regex::Regex::new(&alloc::format!("^(?:{p})$"), "v").or_else(|_| crate::js::regex::Regex::new(&alloc::format!("^(?:{p})$"), "u"));
            if re.is_ok_and(|r| matches!(r.exec(&crate::js::value::Str::from(&*v), 0), Ok(None))) {
                out |= PATTERN;
            }
        }
        if let Some(x) = number(k, &v) {
            let lim = |a| e.attr(a).and_then(|v| number(k, v));
            if lim("min").is_some_and(|m| x < m) {
                out |= UNDER;
            }
            if lim("max").is_some_and(|m| x > m) {
                out |= OVER;
            }
            if let Some(s) = self.step(n) {
                let r = (x - lim("min").or_else(|| number(k, e.attr("value")?)).unwrap_or(0.0)) / s;
                if crate::js::fmod(r, 1.0).abs().min(1.0 - crate::js::fmod(r, 1.0).abs()) > 1e-6 {
                    out |= STEP;
                }
            }
        }
        out
    }
    /// Il passo di un campo con un numero o una data (`None` = qualunque valore).
    pub fn step(&self, n: NodeId) -> Option<f64> {
        let e = self.element(n)?;
        let unit = match kind(e) {
            "date" | "week" | "month" => 86_400_000.0,
            "time" | "datetime-local" => 1000.0,
            _ => 1.0,
        };
        match e.attr("step").map(str::trim) {
            Some(s) if s.eq_ignore_ascii_case("any") => None,
            Some(s) => s.parse::<f64>().ok().filter(|s| *s > 0.0).map(|s| s * unit).or(Some(unit)),
            None => Some(if unit == 1000.0 { 60_000.0 } else { unit }),
        }
    }
    /// Il campo di un'etichetta.
    pub fn label_target(&self, label: NodeId) -> Option<NodeId> {
        let ok = |k: &NodeId| self.element(*k).is_some_and(|e| matches!(&*e.name, "button" | "meter" | "output" | "progress" | "select" | "textarea") || e.is_html("input") && kind(e) != "hidden");
        match self.element(label).and_then(|e| e.attr("for")) {
            Some(id) => self.walk(self.root(label)).find(|k| self.element(*k).is_some_and(|e| e.id() == Some(id))).filter(ok),
            None => self.walk(label).find(ok),
        }
    }
    /// Quello che un modulo manda: nome e valore di ogni campo; `by` è il bottone premuto. I file li aggiunge chi
    /// li ha.
    pub fn entries(&self, form: NodeId, by: Option<NodeId>) -> Vec<(String, String, NodeId)> {
        let mut out = Vec::new();
        for n in self.controls(form) {
            let Some(e) = self.element(n).filter(|_| !self.disabled(n)) else { continue };
            let k = if e.is_html("input") { kind(e) } else { "" };
            let name = String::from(e.attr("name").unwrap_or(""));
            if name.is_empty() && k != "image" {
                continue;
            }
            match (&*e.name, k) {
                ("input", "submit" | "image" | "reset" | "button") | ("button", _) if by != Some(n) => {}
                ("input", "image") => {
                    let p = if name.is_empty() { name } else { name + "." };
                    out.push((p.clone() + "x", "0".into(), n));
                    out.push((p + "y", "0".into(), n));
                }
                ("input", "checkbox" | "radio") if !self.checked(n) => {}
                ("select", _) => out.extend(self.chosen(n).into_iter().filter(|o| !self.disabled(*o)).map(|o| (name.clone(), self.value(o).into(), n))),
                ("textarea", _) => out.push((name, self.value(n).replace("\r\n", "\n"), n)),
                ("input" | "button", _) => out.push((name, self.value(n).into(), n)),
                _ => {}
            }
        }
        out
    }
    /// Riporta un modulo com'era scritto.
    pub fn reset(&mut self, form: NodeId) {
        for n in self.controls(form) {
            for o in self.options(n) {
                self.fields.remove(&o);
            }
            let f = self.fields.remove(&n);
            // il testo di `<output>` torna quello di prima
            if let (true, Some(v)) = (self.element(n).is_some_and(|e| e.is_html("output")), f.and_then(|f| f.value)) {
                let t = self.create(NodeData::Text(v));
                self.nodes[n].children.clear();
                self.append(n, t);
            }
        }
    }
    pub fn is_empty_node(&self, n: NodeId) -> bool {
        !self.children(n).iter().any(|k| matches!(&self.nodes[*k].data, NodeData::Element(_) | NodeData::Text(_)))
    }
}
