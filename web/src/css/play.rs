//! Chi si muove in una pagina: transizioni (css-transitions-2), animazioni (css-animations-2) e movimenti chiesti dagli
//! script (web-animations-1). Qui nascono, finiscono e dicono fra che valori si trovano; la cascata mette quei valori al
//! posto dei suoi. Curve, tempi e valori fra due stanno in `motion`.

use super::cascade::{Shared, StyleEngine};
use super::motion::{mix_tokens, nth, Ease, Point, Timing};
use super::props::{known, longhands, Decl, P};
use super::style::{ComputedStyle, Display};
use crate::dom::{Document, NodeId};
use crate::js::math::floor;
use crate::mem::Free;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;

/// Di chi è uno stile: di un elemento (0), del suo `::before` (1) o del suo `::after` (2).
pub type Who = (NodeId, u8);

/// Un fotogramma chiave: dove sta (0..1), la curva fino al prossimo, che cosa dice.
#[derive(Debug, Clone)]
pub struct Key {
    pub at: f64,
    pub ease: Option<Ease>,
    pub decls: Rc<Vec<Decl>>,
}

pub enum Kind {
    /// Una proprietà (col nome, se è una variabile) passa da un valore all'altro; `back`: il valore che la farebbe
    /// tornare indietro, e `short` quanto è accorciata perché stava già tornando.
    Change { p: P, name: String, from: Rc<ComputedStyle>, to: Rc<ComputedStyle>, back: Rc<ComputedStyle>, short: f64 },
    /// `animation-name`.
    Named(String),
    Script,
}

pub struct Motion {
    pub id: u32,
    pub kind: Kind,
    pub time: Timing,
    pub keys: Rc<Vec<Key>>,
    /// La curva fra un fotogramma e l'altro, se non la dicono loro.
    pub ease: Ease,
    /// Quando è partito, sull'orologio della pagina; o il suo tempo, se sta fermo; e quanto corre.
    pub start: Option<f64>,
    pub hold: Option<f64>,
    pub rate: f64,
    /// Parte quando il fotogramma è disegnato.
    pub wait: bool,
    /// L'ultimo `animation-play-state`.
    halt: bool,
    /// Le proprietà che tocca, ognuna con i fotogrammi che la dicono.
    what: Vec<(P, String, Vec<u32>)>,
    /// Lo stile dell'elemento in ogni fotogramma, e con che regole e che genitore è fatto.
    looks: Vec<Rc<ComputedStyle>>,
    made: (usize, usize),
    /// A che punto era all'ultimo giro, se era arrivato in fondo, e i valori che si vedono.
    seen: Point,
    over: bool,
    marks: Vec<(u32, f32)>,
}

/// Un valore fra `a` e `b` (niente = quello che ci sarebbe senza movimento). `soft`: cede a un `!important`.
pub struct Blend {
    pub p: P,
    pub a: Option<Rc<ComputedStyle>>,
    pub b: Option<Rc<ComputedStyle>>,
    pub k: f32,
    pub soft: bool,
}

/// I valori in movimento di un elemento, per la cascata.
#[derive(Default)]
pub struct Fx {
    pub blends: Vec<Blend>,
    pub vars: Vec<Decl>,
    /// Come `ComputedStyle::moving`.
    pub moving: u8,
}

/// Una cosa successa a un movimento, da dire alla pagina: quando, a chi, che evento, il nome della proprietà o
/// dell'animazione, a che punto era (secondi).
pub struct Note {
    pub when: f64,
    pub who: Who,
    pub id: u32,
    pub ty: &'static str,
    pub name: String,
    pub secs: f64,
}

/// I movimenti della pagina, e gli stili di prima con cui si confrontano i nuovi.
#[derive(Default)]
pub struct Moves {
    /// L'ora della pagina, in millisecondi.
    pub now: f64,
    last: u32,
    pub all: BTreeMap<Who, Vec<Motion>>,
    pub(super) base: Vec<Option<Rc<Shared>>>,
    pub(super) side: BTreeMap<Who, Rc<Shared>>,
    /// Chi, all'ultimo giro, è cambiato solo nel disegno.
    lit: Vec<Who>,
    pub notes: Vec<Note>,
    /// Uno script vuole sapere quando il fotogramma è disegnato.
    pub ask: bool,
    pub free: Free,
}

/// Quante voci di `animation` o di `transition` si guardano per ogni elemento.
const MANY: usize = 100;
/// Lettere del nome di un'animazione o di una variabile che si muove: oltre non si guarda.
pub const LONG: usize = 1000;
/// Quanto pesa lo stile di un fotogramma.
const LOOK: usize = 2048;

/// Le proprietà dette dai fotogrammi, ognuna coi suoi.
fn touched(keys: &[Key]) -> Vec<(P, String, Vec<u32>)> {
    let (mut out, mut at) = (Vec::<(P, String, Vec<u32>)>::new(), BTreeMap::new());
    for (i, k) in keys.iter().enumerate() {
        for d in k.decls.iter() {
            let one = [d.id];
            let ids = match d.id {
                P::Short => longhands(&d.name),
                P::BackgroundPosition => &[P::BackgroundPositionX, P::BackgroundPositionY],
                _ => &one,
            };
            let name = if d.id == P::Custom { d.name.as_str() } else { "" };
            for &p in ids.iter().filter(|p| **p != P::All && !(P::AnimationName..=P::TransitionBehavior).contains(*p)) {
                let j = *at.entry((p, name)).or_insert(out.len());
                if j == out.len() {
                    out.push((p, name.into(), Vec::new()));
                }
                if out[j].2.last() != Some(&(i as u32)) {
                    out[j].2.push(i as u32);
                }
            }
        }
    }
    out
}

/// `a` e `b` danno lo stesso valore a una proprietà (o a una variabile)?
fn same(p: P, name: &str, a: &ComputedStyle, b: &ComputedStyle) -> bool {
    if p == P::Custom { a.custom.get(name) == b.custom.get(name) } else { p.same(a, b) }
}

/// Mette in `s` il valore fra due; falso se non si mescolano (e allora salta a metà strada).
fn between(eng: &StyleEngine, p: P, name: &str, a: &ComputedStyle, b: &ComputedStyle, k: f32, s: &mut ComputedStyle) -> bool {
    if p != P::Custom {
        let ok = p.mix(a, b, k, s);
        if !ok {
            p.copy(s, if k < 0.5 { a } else { b });
        }
        return ok;
    }
    let (x, y) = (a.custom.get(name), b.custom.get(name));
    let new = x.zip(y).filter(|_| eng.typed(name)).and_then(|(x, y)| mix_tokens(x, y, k));
    let ok = new.is_some();
    match new.map(Rc::new).or_else(|| if k < 0.5 { x } else { y }.cloned()) {
        Some(v) => drop(Rc::make_mut(&mut s.custom).insert(name.into(), v)),
        None => drop(Rc::make_mut(&mut s.custom).remove(name)),
    }
    ok
}

impl Motion {
    fn new(id: u32, kind: Kind, time: Timing, keys: Rc<Vec<Key>>) -> Motion {
        let what = match &kind {
            Kind::Change { p, name, .. } => alloc::vec![(*p, name.clone(), Vec::new())],
            _ => touched(&keys),
        };
        Motion {
            id, kind, time, keys, ease: Ease::Linear, start: None, hold: Some(0.0), rate: 1.0, wait: true, halt: false, what, looks: Vec::new(), made: (0, 0),
            seen: Point { phase: 3, turn: 0.0, at: None }, over: false, marks: Vec::new(),
        }
    }

    /// Il suo tempo, quando la pagina è all'ora `now`.
    pub fn at(&self, now: f64) -> Option<f64> {
        self.hold.or_else(|| {
            let t = (now - self.start?) * self.rate;
            Some(if self.rate > 0.0 { t.min(self.time.end()) } else { t.max(0.0) })
        })
    }

    pub fn point(&self, now: f64) -> Point {
        self.time.point(self.at(now), self.rate < 0.0)
    }

    /// È arrivato in fondo?
    fn over(&self, now: f64) -> bool {
        self.at(now).is_some_and(|t| if self.rate < 0.0 { t <= 0.0 } else { t >= self.time.end() })
    }

    /// Uno script gli dà un altro tempo.
    pub fn set(&mut self, now: f64, start: Option<f64>, hold: Option<f64>, rate: f64, wait: bool) {
        (self.start, self.hold, self.rate, self.wait) = (start, hold, rate, wait);
        self.over &= self.over(now);
    }

    /// Fermo al suo tempo di adesso.
    pub fn pause(&mut self, now: f64) {
        (self.hold, self.start, self.wait) = (self.at(now), None, false);
    }
    /// Riparte da dov'è, dal prossimo fotogramma.
    pub fn play(&mut self, now: f64) {
        (self.hold, self.start, self.wait) = (self.at(now).or(Some(0.0)), None, true);
    }

    pub fn set_keys(&mut self, keys: Rc<Vec<Key>>) {
        (self.what, self.keys) = (touched(&keys), keys);
        self.looks.clear();
    }

    /// La proprietà che cambia, o l'animazione.
    pub fn name(&self) -> String {
        match &self.kind {
            Kind::Change { p: P::Custom, name, .. } | Kind::Named(name) => name.clone(),
            Kind::Change { p, .. } => p.name().into(),
            Kind::Script => String::new(),
        }
    }

    fn script(&self) -> bool {
        matches!(self.kind, Kind::Script)
    }

    fn changes(&self) -> bool {
        matches!(self.kind, Kind::Change { .. })
    }

    fn holds(&self, p: P, name: &str) -> bool {
        self.what.iter().any(|w| w.0 == p && w.1 == name)
    }

    /// Il fotogramma al posto `j` fra quelli di una proprietà, dove i capi che mancano contano come vuoti.
    fn stop(&self, l: &[u32], j: usize) -> Option<usize> {
        let lead = (self.keys[l[0] as usize].at > 0.0) as usize;
        l.get(j.wrapping_sub(lead)).map(|i| *i as usize)
    }

    /// Per ogni proprietà, fra che fotogrammi si trova quando è avanti `x`, e a che punto.
    fn spots(&self, x: f64) -> Vec<(u32, f32)> {
        self.what.iter().map(|(.., l)| {
            let [Some(first), Some(last)] = [l.first(), l.last()].map(|i| i.map(|i| self.keys[*i as usize].at)) else { return (0, x as f32) };
            let ends = l.len() + (first > 0.0) as usize + (last < 1.0) as usize;
            let at = |j: usize| self.stop(l, j).map_or((j > 0) as u8 as f64, |i| self.keys[i].at);
            let (mut j, mut end) = (1, ends - 1);
            while j < end {
                let mid = (j + end) / 2;
                if at(mid) <= x { j = mid + 1 } else { end = mid }
            }
            let (a, b) = (at(j - 1), at(j));
            let ease = self.stop(l, j - 1).and_then(|i| self.keys[i].ease.as_ref()).unwrap_or(&self.ease);
            (j as u32, ease.at(if b > a { (x - a) / (b - a) } else { 1.0 }, false) as f32)
        }).collect()
    }

    /// Aggiunge a `fx` i valori di adesso, per un elemento con le regole `base` dentro `parent`.
    fn sample(&mut self, eng: &StyleEngine, now: f64, base: &Rc<Shared>, parent: &Rc<ComputedStyle>, fx: &mut Fx) {
        let p = self.point(now);
        if p.phase < 2 {
            let moves = |l: &[P]| self.what.iter().any(|w| l.contains(&w.0));
            fx.moving |= moves(&[P::Opacity]) as u8 | moves(&[P::Transform, P::Translate, P::Rotate, P::Scale, P::Filter]) as u8 * 3;
        }
        self.marks = p.at.map_or(Vec::new(), |x| self.spots(x));
        if self.marks.is_empty() {
            return;
        }
        let made = (Rc::as_ptr(base) as usize, Rc::as_ptr(parent) as usize);
        if self.looks.is_empty() || self.made != made {
            self.looks.clear();
            if !eng.limit.room(self.keys.len() * LOOK) {
                self.marks.clear();
                return;
            }
            self.looks = self.keys.iter().map(|k| Rc::new(eng.again(base, parent, &k.decls, None))).collect();
            self.made = made;
        }
        self.blends(eng, &base.style, fx);
    }

    fn blends(&self, eng: &StyleEngine, base: &ComputedStyle, fx: &mut Fx) {
        for ((p, name, l), &(j, k)) in self.what.iter().zip(&self.marks) {
            let look = |j: usize| self.stop(l, j).map(|i| self.looks[i].clone());
            let (a, b) = match &self.kind {
                Kind::Change { from, to, .. } => (Some(from.clone()), Some(to.clone())),
                _ => (look(j as usize - 1), look(j as usize)),
            };
            if *p != P::Custom {
                fx.blends.push(Blend { p: *p, a, b, k, soft: !self.changes() });
                continue;
            }
            let side = |s: &Option<Rc<ComputedStyle>>| s.as_deref().unwrap_or(base).custom.get(name).cloned();
            let (x, y) = (side(&a), side(&b));
            let mixed = x.as_ref().zip(y.as_ref()).filter(|_| eng.typed(name)).and_then(|(x, y)| mix_tokens(x, y, k));
            if let Some(value) = mixed.map(Rc::new).or(if k < 0.5 { x } else { y }) {
                fx.vars.push(Decl { id: P::Custom, imp: false, var: false, name: name.clone(), value });
            }
        }
    }

    /// Si vede solo nel disegno, senza rifare l'impaginazione?
    fn light(&self) -> bool {
        self.what.iter().all(|w| w.0.light())
    }
}

impl Fx {
    /// Chi sta dentro a un elemento così ne sente i valori?
    pub(super) fn flows(&self, s: &ComputedStyle) -> bool {
        !self.vars.is_empty() || self.blends.iter().any(|b| b.p.inherited() || (s.preserve && matches!(b.p, P::Transform | P::Rotate)))
    }

    /// Mette i valori di `p` in `s`; `hard`: li fissa un `!important`.
    pub(super) fn put(&self, p: P, hard: bool, s: &mut ComputedStyle) {
        for b in self.blends.iter().filter(|b| b.p == p && !(b.soft && hard)) {
            let under = (b.a.is_none() || b.b.is_none()).then(|| Rc::new(s.clone()));
            if let (Some(x), Some(y)) = (b.a.as_ref().or(under.as_ref()), b.b.as_ref().or(under.as_ref())) {
                p.put(x, y, b.k, s);
            }
        }
    }
}

impl Moves {
    fn id(&mut self) -> u32 {
        self.last += 1;
        self.last
    }

    /// Gli stili di prima si buttano per fare posto: il prossimo cambio è un salto.
    pub fn leap(&mut self) {
        self.base.clear();
    }

    /// Questi nodi hanno lasciato il loro posto: se tornano, sono come nuovi.
    pub fn forget(&mut self, doc: &Document, cut: Vec<u32>) {
        let mut st: Vec<NodeId> = cut.into_iter().map(|n| n as NodeId).collect();
        while let Some(n) = st.pop() {
            // sotto chi non aveva uno stile non ce l'ha nessuno, o è in elenco anche lui
            if self.base.get_mut(n).is_some_and(|b| b.take().is_some()) {
                for k in 0..3 {
                    self.side.remove(&(n, k));
                    self.stop((n, k));
                }
                st.extend(doc.children(n));
            }
        }
    }

    /// Un elemento non si vede più: finisce quello che gli fanno fare gli stili.
    fn stop(&mut self, who: Who) {
        let Some(own) = self.all.remove(&who) else { return };
        let (keep, end): (Vec<Motion>, Vec<Motion>) = own.into_iter().partition(Motion::script);
        end.iter().for_each(|m| self.end(who, m));
        if !keep.is_empty() {
            self.all.insert(who, keep);
        }
    }

    /// Gli elementi (o i loro pseudo-elementi) che l'ultimo calcolo degli stili non ha trovato.
    pub(super) fn settle(&mut self, pseudo: bool) {
        let gone: Vec<Who> = self.all.keys().filter(|w| (w.1 > 0) == pseudo && if pseudo { !self.side.contains_key(w) } else { self.base.get(w.0).is_none_or(Option::is_none) }).copied().collect();
        gone.into_iter().for_each(|w| self.stop(w));
    }

    /// Gli stili fermano un movimento: lo sentono l'elemento e, se c'è, il suo oggetto.
    fn end(&mut self, who: Who, m: &Motion) {
        self.cancel(who, m);
        self.note(who, m, "cancel", self.now, 0.0);
    }

    /// Un movimento finisce prima del tempo.
    fn cancel(&mut self, who: Who, m: &Motion) {
        if m.seen.phase < 2 {
            let t = (m.at(self.now).unwrap_or(0.0) - m.time.delay).clamp(0.0, m.time.active());
            self.note(who, m, if m.changes() { "transitioncancel" } else { "animationcancel" }, self.now, t);
        }
    }

    fn note(&mut self, who: Who, m: &Motion, ty: &'static str, when: f64, t: f64) {
        // l'elenco cresce raddoppiando, e per metterlo in ordine ne serve metà
        let n = self.notes.len();
        if self.free.room(if n < self.notes.capacity() { 0 } else { n * 3 * size_of::<Note>() }) {
            self.notes.push(Note { when, who, id: m.id, ty, name: m.name(), secs: floor(t * 1000.0 + 0.5) / 1e6 });
        }
    }

    /// Un elemento con lo stile `old` adesso ha `new`: nascono, cambiano e finiscono i suoi movimenti. Torna i valori di
    /// questo momento, se si muove.
    pub(super) fn meet(&mut self, eng: &StyleEngine, who: Who, new: &Rc<Shared>, old: Option<&Rc<Shared>>, parent: &Rc<ComputedStyle>) -> Option<Fx> {
        let s = &new.style;
        let mut own = if self.all.is_empty() { Vec::new() } else { self.all.remove(&who).unwrap_or_default() };
        if old.is_none_or(|o| !Rc::ptr_eq(o, new)) {
            // chi non si vedeva non ha un valore da cui partire
            if let Some(o) = old.filter(|o| o.style.display != Display::None) {
                if own.iter().any(Motion::changes) || s.trans.dur.iter().chain(&s.trans.delay).any(|t| *t > 0.0) {
                    self.change(eng, who, &o.style, s, &mut own);
                }
            }
            let gone = s.display == Display::None && !own.iter().any(|m| m.changes() && m.holds(P::Display, ""));
            if gone || !s.anim.names.is_empty() || own.iter().any(|m| matches!(m.kind, Kind::Named(_))) {
                self.named(eng, who, s, gone, &mut own);
            }
        }
        if own.is_empty() {
            return None;
        }
        let mut fx = Fx::default();
        own.iter_mut().for_each(|m| m.sample(eng, self.now, new, parent, &mut fx));
        self.all.insert(who, own);
        (fx.moving > 0 || !fx.blends.is_empty() || !fx.vars.is_empty()).then_some(fx)
    }

    /// Transizioni: css-transitions-1 §3.
    fn change(&mut self, eng: &StyleEngine, who: Who, a: &Rc<ComputedStyle>, b: &Rc<ComputedStyle>, own: &mut Vec<Motion>) {
        // Per ogni proprietà l'ultima voce dell'elenco che la riguarda.
        let plan = &b.trans;
        let mut rows: Vec<Option<usize>> = alloc::vec![None; P::LONG.len()];
        let mut vars: BTreeMap<&str, Option<usize>> = BTreeMap::new();
        let n = plan.names.len().min(MANY);
        // `all` copre tutto quello che c'è prima
        for i in plan.names[..n].iter().rposition(|n| n == "all").unwrap_or(0)..n.max(1) {
            match plan.names.get(i).map_or("all", String::as_str) {
                "all" => {
                    rows.fill(Some(i));
                    vars.extend(eng.all_typed().map(|n| (n, Some(i))));
                }
                n if n.starts_with("--") => drop(vars.insert(n, Some(i))),
                n => {
                    let one = known(n);
                    let ids: &[P] = match &one {
                        Some(P::BackgroundPosition) => &[P::BackgroundPositionX, P::BackgroundPositionY],
                        Some(p) => core::slice::from_ref(p),
                        None => longhands(n),
                    };
                    ids.iter().for_each(|p| rows[*p as usize] = Some(i));
                }
            }
        }
        let running: BTreeSet<(P, String)> = own.iter().filter_map(|m| if let Kind::Change { p, name, .. } = &m.kind { Some((*p, name.clone())) } else { None }).collect();
        let runs = |p: P, n: &str| running.contains(&(p, n.into()));
        for r in running.iter().filter(|r| r.0 == P::Custom) {
            vars.entry(&r.1).or_insert(None);
        }
        vars.retain(|n, _| n.len() <= LONG);
        let long = P::LONG.iter().filter(|p| !p.still()).map(|p| (*p, "", rows[*p as usize]));
        let mut work: Vec<(P, &str, Option<usize>)> = long.chain(vars.iter().map(|v| (P::Custom, *v.0, *v.1))).filter(|w| runs(w.0, w.1) || (w.2.is_some() && !same(w.0, w.1, a, b))).collect();
        // in ordine di nome: così li sente la pagina
        work.sort_by_key(|w| if w.0 == P::Custom { w.1 } else { w.0.name() });
        let mut s: Option<ComputedStyle> = None;
        for (p, name, row) in work {
            if !eng.limit.room(0) {
                break;
            }
            let s = s.get_or_insert_with(|| (**b).clone());
            let (mut from, mut back, mut short) = (a.clone(), None, 1.0);
            if let Some(i) = own.iter().position(|m| m.changes() && m.holds(p, name)) {
                if row.is_some() && matches!(&own[i].kind, Kind::Change { to, .. } if same(p, name, to, b)) {
                    continue;
                }
                let m = own.remove(i);
                self.end(who, &m);
                let (Some(_), Kind::Change { from: x, to: y, back: was, short: cut, .. }) = (row, &m.kind) else { continue };
                // Riparte da dov'era arrivata; se torna indietro, ci mette il tempo che ha fatto.
                let k = m.point(self.now).at.unwrap_or(1.0);
                between(eng, p, name, x, y, k as f32, s);
                from = Rc::new(s.clone());
                if same(p, name, was, b) {
                    short = (k * cut + 1.0 - cut).abs().min(1.0);
                    back = Some(y.clone());
                }
                if same(p, name, &from, b) {
                    continue;
                }
            } else if own.iter().any(|m| m.holds(p, name)) {
                // chi è già mosso da un'animazione non cambia piano
                continue;
            }
            let Some(row) = row else { continue };
            let mut time = plan.timing(row);
            (time.fill, time.dur, time.iter) = (2, time.dur * short, 1.0);
            if time.delay < 0.0 {
                time.delay *= short;
            }
            if time.dur + time.delay > 0.0 && ((p != P::Display && between(eng, p, name, &from, b, 0.5, s)) || nth(&plan.flag, row, false)) {
                let back = back.unwrap_or_else(|| from.clone());
                let new = Motion::new(self.id(), Kind::Change { p, name: name.into(), from, to: b.clone(), back, short }, time, Rc::default());
                own.insert(own.iter().take_while(|m| m.changes()).count(), new);
            }
        }
    }

    /// `animation-name`: ognuna ritrova la sua, dall'ultima; chi manca nasce, chi avanza finisce.
    fn named(&mut self, eng: &StyleEngine, who: Who, s: &ComputedStyle, gone: bool, own: &mut Vec<Motion>) {
        let (mut old, mut rest) = (Vec::new(), Vec::new());
        for m in core::mem::take(own) {
            match m.kind {
                Kind::Named(_) => old.push(m),
                Kind::Change { .. } if gone => self.end(who, &m),
                _ => rest.push(m),
            }
        }
        let mut list = Vec::new();
        for (i, name) in s.anim.names.iter().take(MANY).enumerate().rev().filter(|_| !gone && eng.limit.room(0)) {
            let Some(keys) = eng.keyframes(name) else { continue };
            let mut time = s.anim.timing(i);
            // la curva scritta vale da un fotogramma all'altro
            let ease = core::mem::replace(&mut time.ease, Ease::Linear);
            let halt = nth(&s.anim.flag, i, false);
            let mut m = match old.iter().rposition(|m| matches!(&m.kind, Kind::Named(n) if n == name)) {
                Some(j) => old.remove(j),
                None => Motion::new(self.id(), Kind::Named(name.clone()), time.clone(), keys.clone()),
            };
            if !Rc::ptr_eq(&m.keys, &keys) {
                m.set_keys(keys);
            }
            (m.time, m.ease) = (time, ease);
            if core::mem::replace(&mut m.halt, halt) != halt {
                if halt { m.pause(self.now) } else { m.play(self.now) }
            }
            list.push(m);
        }
        old.iter().for_each(|m| self.end(who, m));
        let at = rest.iter().take_while(|m| m.changes()).count();
        rest.splice(at..at, list.into_iter().rev());
        *own = rest;
    }

    /// Un movimento chiesto da uno script; torna il suo numero.
    pub fn animate(&mut self, who: Who, keys: Vec<Key>, time: Timing) -> u32 {
        let id = self.id();
        self.all.entry(who).or_default().push(Motion::new(id, Kind::Script, time, Rc::new(keys)));
        id
    }

    /// Gli elementi che si muovono, o che lo devono ancora sapere.
    pub fn nodes(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.all.keys().map(|w| w.0).chain(self.notes.iter().map(|n| n.who.0))
    }

    pub fn find(&mut self, id: u32) -> Option<&mut Motion> {
        self.all.values_mut().flatten().find(|m| m.id == id)
    }

    /// Uno script ferma un movimento: sparisce, ma uno dei fogli di stile resta al suo posto, vuoto, se no rinasce.
    pub fn cancel_id(&mut self, id: u32) {
        let Some((who, i)) = self.all.iter().find_map(|(w, own)| Some((*w, own.iter().position(|m| m.id == id)?))) else { return };
        let Some(own) = self.all.get_mut(&who) else { return };
        let mut m = own.remove(i);
        if !m.script() {
            self.cancel(who, &m);
        }
        if let (Kind::Named(_), Some(own)) = (&m.kind, self.all.get_mut(&who)) {
            (m.start, m.hold, m.wait, m.seen.phase) = (None, None, false, 3);
            own.insert(i, m);
        } else if self.all.get(&who).is_some_and(Vec::is_empty) {
            self.all.remove(&who);
        }
    }

    /// È l'ora `now`: chi comincia, ricomincia e finisce lo dice in `notes`. Torna che cosa si deve rifare: 0 niente,
    /// 1 solo il disegno di chi si muove, 2 tutto.
    pub fn step(&mut self, now: f64) -> u8 {
        self.now = now;
        self.lit.clear();
        let (mut todo, mut all) = (0, core::mem::take(&mut self.all));
        all.retain(|who, own| {
            let shown = if who.1 == 0 { self.base.get(who.0).is_some_and(Option::is_some) } else { self.side.contains_key(who) };
            // uno script guarda com'è finito il suo: se ne va al giro dopo
            let mut gone = Vec::new();
            for i in 0..own.len() {
                let p = own[i].point(now);
                self.tell(*who, &own[i], p);
                let m = &mut own[i];
                let over = m.over(now);
                let was = core::mem::replace(&mut m.over, over);
                if over && !was {
                    self.note(*who, m, "finish", now, 0.0);
                } else if over && p.at.is_none() && m.script() {
                    gone.push(m.id);
                }
                let marks = p.at.map_or(Vec::new(), |x| m.spots(x));
                let ends = p.phase == 2 && m.seen.phase != 2;
                if shown && (ends || marks.len() != m.marks.len()) {
                    todo = 2;
                } else if shown && marks != m.marks {
                    todo = todo.max(if m.light() { 1 } else { 2 });
                    if self.lit.last() != Some(who) {
                        self.lit.push(*who);
                    }
                }
                (m.seen, m.marks) = (p, marks);
                // l'ultimo che resta fermo su una proprietà prende il posto di quelli prima
                if ends && m.script() && p.at.is_some() {
                    let what: Vec<_> = m.what.iter().map(|w| (w.0, w.1.clone())).collect();
                    for m in own[..i].iter_mut().filter(|m| m.script() && m.seen.phase == 2 && m.time.fill > 0 && m.what.iter().all(|w| what.iter().any(|x| x.0 == w.0 && x.1 == w.1))) {
                        m.time.fill = 0;
                        self.note(*who, m, "remove", now, 0.0);
                    }
                }
            }
            own.iter().filter(|m| gone.contains(&m.id)).for_each(|m| self.note(*who, m, "gone", now, 0.0));
            own.retain(|m| if m.changes() { m.seen.phase != 2 } else { !gone.contains(&m.id) });
            !own.is_empty()
        });
        self.all = all;
        self.notes.sort_by(|a, b| a.when.total_cmp(&b.when));
        todo
    }

    /// Gli eventi di un movimento che arriva al punto `p` (css-animations-2 §4.2, css-transitions-2 §5.1).
    fn tell(&mut self, who: Who, m: &Motion, p: Point) {
        let (was, t) = (m.seen, &m.time);
        // l'ora della pagina in cui il suo tempo era `x`
        let when = |x: f64| m.start.map_or(self.now, |s| s + x / m.rate).min(self.now);
        let (from, to) = ((0.0 - t.delay).clamp(0.0, t.active()), t.active());
        let (begin, end) = (when(t.delay.max(0.0)), when(t.delay + to));
        let fresh = was.phase == 3;
        if p.phase == 3 || (p.phase == was.phase && (p.phase != 1 || p.turn == was.turn)) {
            return;
        }
        if m.changes() {
            if fresh {
                self.note(who, m, "transitionrun", when(0.0), from);
            }
            if p.phase > 0 && (fresh || was.phase != 1) {
                self.note(who, m, "transitionstart", begin, from);
            }
            if p.phase == 2 {
                self.note(who, m, "transitionend", end, to);
            } else if p.phase == 0 && !fresh {
                self.note(who, m, "transitionend", self.now, 0.0);
            }
            return;
        }
        if !m.script() {
            let back = m.rate < 0.0;
            if p.phase == 1 && was.phase == 1 {
                let x = if back { p.turn + 1.0 - t.iter_start } else { p.turn - t.iter_start } * t.dur;
                self.note(who, m, "animationiteration", when(t.delay + x), x);
            } else if p.phase == 1 || fresh && p.phase == 2 || was.phase + p.phase == 2 {
                self.note(who, m, "animationstart", if back { end } else { begin }, if back { to } else { from });
            }
            if p.phase == 2 || (p.phase == 0 && !fresh) {
                self.note(who, m, "animationend", if p.phase == 2 { end } else { begin }, if p.phase == 2 { to } else { 0.0 });
            }
        }
    }

    /// Il fotogramma è disegnato: chi aspettava parte adesso.
    pub fn launch(&mut self) {
        for m in self.all.values_mut().flatten().filter(|m| m.wait) {
            let gone = if m.rate == 0.0 { 0.0 } else { m.hold.take().unwrap_or(0.0) / m.rate };
            (m.start, m.wait) = (Some(self.now - gone), false);
        }
    }

    /// Gli stili nuovi di chi si muove solo nel disegno, a partire da quelli che ha adesso; niente = si rifà tutto.
    pub fn glide(&self, eng: &StyleEngine, now: impl Fn(Who) -> Option<Rc<ComputedStyle>>) -> Option<Vec<(Who, Rc<ComputedStyle>)>> {
        const LIGHT: [P; 6] = [P::Opacity, P::Translate, P::Rotate, P::Scale, P::Transform, P::Filter];
        self.lit.iter().map(|who| {
            let own = self.all.get(who)?;
            let base = if who.1 == 0 { self.base.get(who.0)?.as_ref() } else { self.side.get(who) }?;
            let was = now(*who)?;
            // chi mostra il retro decide che cosa si vede dentro
            if was.preserve || was.backface {
                return None;
            }
            let mut s = (*was).clone();
            LIGHT.iter().for_each(|p| p.copy(&mut s, &base.style));
            let mut fx = Fx::default();
            own.iter().for_each(|m| m.blends(eng, &base.style, &mut fx));
            LIGHT.iter().for_each(|p| fx.put(*p, eng.hard(base, *p), &mut s));
            Some((*who, Rc::new(s)))
        }).collect()
    }
}
