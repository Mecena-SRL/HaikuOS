//! Le misure automatiche (`NSLayoutConstraint`): ogni vincolo dice che un bordo sta a una certa distanza da un altro, con una sua importanza.
//! Si risolvono le due direzioni una per volta, i vincoli più importanti prima: chi viene dopo sceglie solo fra quello che è rimasto libero.
use crate::coll::{field, listing, things};
use crate::found::{auto, Rect, Size};
use crate::nib::Reader;
use crate::objc::*;
use crate::quartz::rect;
use crate::view::{self, view, win, NSView};
use crate::*;
use alloc::vec::Vec;

const NEAR: f64 = 1e-7;
/// Il sistema: ogni riga è una misura scritta con quelle libere, `chi = v + somma(a * colonna)`, e le colonne valgono zero. Le prime `n`
/// misure possono essere negative, le altre no.
struct Fit { n: usize, last: usize, cols: Vec<usize>, rows: Vec<(usize, f64, Vec<f64>)> }
impl Fit {
    fn new(n: usize) -> Fit { Fit { n, last: n, cols: (0..n).collect(), rows: Vec::new() } }
    /// Scambia la riga `r` con la colonna `c`.
    fn swap(&mut self, r: usize, c: usize) {
        let (b, v, mut a) = core::mem::take(&mut self.rows[r]);
        let k = -a[c];
        a[c] = -1.0;
        for x in &mut a { *x /= k; }
        let v = v / k;
        for w in self.rows.iter_mut().filter(|w| !w.2.is_empty() && w.2[c] != 0.0) { let q = core::mem::take(&mut w.2[c]); w.1 += q * v; for (x, y) in w.2.iter_mut().zip(&a) { *x += q * y; if x.abs() < 1e-11 { *x = 0.0; } } }
        self.rows[r] = (core::mem::replace(&mut self.cols[c], b), v, a);
    }
    fn cut(&mut self, c: usize) { self.cols.remove(c); for r in &mut self.rows { r.2.remove(c); } }
    /// Aggiunge «la somma di `form` più `v` fa zero», o «almeno zero», senza toccare chi è venuto prima: se non si può, ci va più vicino che può.
    fn add(&mut self, form: &[(usize, f64)], mut v: f64, equal: bool) {
        let mut a = alloc::vec![0.0; self.cols.len()];
        for &(i, q) in form { if let Some(c) = self.cols.iter().position(|&c| c == i) { a[c] += q; } else if let Some(r) = self.rows.iter().find(|r| r.0 == i) { v += q * r.1; for (x, y) in a.iter_mut().zip(&r.2) { *x += q * y; } } }
        if a.iter().all(|x| x.abs() < NEAR) { return; }
        let me = self.last;
        self.last += 1;
        if !equal && v >= 0.0 { return self.rows.push((me, v, a)); }
        // Quanto manca: si fa scendere fino a zero.
        if v < 0.0 { v = -v; a.iter_mut().for_each(|x| *x = -*x); }
        self.rows.push((me, v, a));
        for turn in 0..1000 {
            let Some(r) = self.rows.iter().position(|r| r.0 == me) else { break };
            let d = &self.rows[r].2;
            let good = |c: &usize| { let c = *c; if self.cols[c] < self.n { d[c].abs() > NEAR } else { d[c] < -NEAR } };
            let c = if turn < 200 { (0..d.len()).filter(good).max_by(|&x, &y| (self.cols[x] < self.n).cmp(&(self.cols[y] < self.n)).then(d[x].abs().total_cmp(&d[y].abs()))) } else { (0..d.len()).filter(good).min_by_key(|&c| self.cols[c]) };
            // Più giù non si va: quello che lo farebbe risalire resta fermo.
            let Some(c) = c else { for c in (0..d.len()).rev() { if self.rows[r].2[c] > NEAR { self.cut(c); } } self.rows.remove(r); return };
            let way = if d[c] > 0.0 { -1.0 } else { 1.0 };
            let far = |r: usize| self.rows[r].1.max(0.0) / -(self.rows[r].2[c] * way);
            let r = (0..self.rows.len()).filter(|&r| self.rows[r].0 >= self.n && self.rows[r].2[c] * way < -NEAR).min_by(|&x, &y| far(x).total_cmp(&far(y)).then((self.rows[y].0 == me).cmp(&(self.rows[x].0 == me))).then(self.rows[x].0.cmp(&self.rows[y].0)));
            let Some(r) = r else { return };
            self.swap(r, c);
        }
        // Arrivato: se deve fare zero non si muove più, se no può solo crescere.
        if let Some(c) = self.cols.iter().position(|&c| c == me) { if equal { self.cut(c); } else { for r in &mut self.rows { r.2[c] = -r.2[c]; } } }
    }
    fn get(&self, i: usize) -> f64 { self.rows.iter().find(|r| r.0 == i).map_or(0.0, |r| r.1) }
}

/// Un vincolo: `a.bordo = b.bordo * k + c`; `how` -1 al più, 0 uguale, 1 almeno; `home` la vista che lo tiene.
#[derive(Default)]
pub struct Tie { a: Ref, aa: i64, how: i64, b: Ref, ba: i64, k: f64, c: f64, rank: f32, home: Ref, space: bool, id: Ref }
unsafe fn tie<'a>(o: Ref) -> &'a mut Tie { state::<Tie>(o, 1) }
unsafe extern "C" fn gone_tie(o: Ref) { objc_release(tie(o).id); lose::<Tie>(o, 1) }
unsafe fn born(a: Ref, aa: i64, how: i64, b: Ref, ba: i64, k: f64, c: f64) -> Ref { let o = notes::new(&NSLayoutConstraint); *tie(o) = Tie { a, aa, how, b, ba, k, c, rank: 1000.0, ..Tie::default() }; auto(o) }
unsafe fn is_view(o: Ref) -> bool { is_kind(o, &NSView.class) }
/// Qualcosa è cambiato: la finestra rifà i conti prima di disegnarsi.
pub unsafe fn loosen(o: Ref) { if is_view(o) { let w = view(o).win(); if w != 0 { (win(w).loose, win(w).needs) = (true, true); } } }
/// La vista più vicina che contiene tutte e due.
unsafe fn common(a: Ref, b: Ref) -> Ref { if b == 0 || !is_view(b) { return a; } let mut v = a; while v != 0 { let mut u = b; while u != 0 { if u == v { return v; } u = view(u).up; } v = view(v).up; } a }
unsafe fn active(o: Ref, on: bool) {
    let t = tie(o);
    if on == (t.home != 0) { return; }
    if on { let h = common(t.a, t.b); if h != 0 { hang(h, o); } } else { let h = t.home; unhang(h, o); }
}
pub unsafe fn hang(v: Ref, o: Ref) { let t = tie(o); if t.home != 0 || o == 0 { return; } t.home = v; view(v).ties.push(objc_retain(o)); loosen(v); }
pub unsafe fn unhang(v: Ref, o: Ref) { let k = &mut view(v).ties; if let Some(i) = k.iter().position(|x| *x == o) { k.remove(i); tie(o).home = 0; loosen(v); objc_release(o); } }
/// Una vista muore: i suoi vincoli non la guardano più.
pub unsafe fn orphan(v: Ref) { for o in core::mem::take(&mut view(v).ties) { tie(o).home = 0; objc_release(o); } }

class! { NSLayoutConstraint: NSObject, 1 dies gone_tie;
    + "constraintWithItem:attribute:relatedBy:toItem:attribute:multiplier:constant:"(_c, a: Ref, aa: i64, how: i64, b: Ref, ba: i64, k: f64, c: f64) -> Ref { born(a, aa, how, b, ba, k, c) } + "activateConstraints:"(_c, l: Ref) { for o in things(l) { active(o, true) } } + "deactivateConstraints:"(_c, l: Ref) { for o in things(l) { active(o, false) } } + "constraintsWithVisualFormat:options:metrics:views:"(_c, f: Ref, o: usize, m: Ref, v: Ref) -> Ref { listing(drawn(&cf::string(f), o, m, v)) }
    - "initWithCoder:"(o, c: Ref) -> Ref { let r = Reader(c); let t = tie(o); let (a, b) = (r.get("NSFirstItem"), r.get("NSSecondItem")); let at = |x: &str, y: &str| if r.has(x) { r.int(x) } else { r.int(y) }; *t = Tie { a, aa: at("NSFirstAttributeV2", "NSFirstAttribute"), how: r.int("NSRelation"), b, ba: at("NSSecondAttributeV2", "NSSecondAttribute"), k: r.or("NSMultiplier", 1.0), c: r.or("NSConstantV2", r.real("NSConstant")), rank: r.or("NSPriority", 1000.0) as f32, home: 0, space: r.has("NSSymbolicConstant") && !r.has("NSConstant") && !r.has("NSConstantV2"), id: objc_retain(r.get("NSLayoutIdentifier")) }; o }
    - "firstItem"(o) -> Ref { tie(o).a } - "secondItem"(o) -> Ref { tie(o).b } - "firstAttribute"(o) -> i64 { tie(o).aa } - "secondAttribute"(o) -> i64 { tie(o).ba } - "relation"(o) -> i64 { tie(o).how } - "multiplier"(o) -> f64 { tie(o).k } - "constant"(o) -> f64 { tie(o).c } - "setConstant:"(o, c: f64) { let t = tie(o); if t.c != c { t.c = c; loosen(t.home) } } - "priority"(o) -> f32 { tie(o).rank } - "setPriority:"(o, p: f32) { let t = tie(o); t.rank = p; loosen(t.home) } - "isActive"(o) -> bool { tie(o).home != 0 } - "setActive:"(o, a: bool) { active(o, a) } - "identifier"(o) -> Ref { tie(o).id } - "setIdentifier:"(o, i: Ref) { objc_storeStrong(&mut tie(o).id, i) } - "shouldBeArchived"(_o) -> bool { false } - "setShouldBeArchived:"(_o, _s: bool) {} - "animator"(o) -> Ref { o }
}
// Un bordo di una vista, per chi scrive i vincoli nel programma. Campi: 1 la vista, 2 il bordo.
class! { NSLayoutAnchor: NSObject, 2;
    - "constraintEqualToAnchor:"(o, b: Ref) -> Ref { tied(o, 0, b, 1.0, 0.0) } - "constraintEqualToAnchor:constant:"(o, b: Ref, c: f64) -> Ref { tied(o, 0, b, 1.0, c) } - "constraintGreaterThanOrEqualToAnchor:"(o, b: Ref) -> Ref { tied(o, 1, b, 1.0, 0.0) } - "constraintGreaterThanOrEqualToAnchor:constant:"(o, b: Ref, c: f64) -> Ref { tied(o, 1, b, 1.0, c) } - "constraintLessThanOrEqualToAnchor:"(o, b: Ref) -> Ref { tied(o, -1, b, 1.0, 0.0) } - "constraintLessThanOrEqualToAnchor:constant:"(o, b: Ref, c: f64) -> Ref { tied(o, -1, b, 1.0, c) }
    - "constraintEqualToAnchor:multiplier:"(o, b: Ref, k: f64) -> Ref { tied(o, 0, b, k, 0.0) } - "constraintEqualToAnchor:multiplier:constant:"(o, b: Ref, k: f64, c: f64) -> Ref { tied(o, 0, b, k, c) } - "constraintGreaterThanOrEqualToAnchor:multiplier:"(o, b: Ref, k: f64) -> Ref { tied(o, 1, b, k, 0.0) } - "constraintLessThanOrEqualToAnchor:multiplier:"(o, b: Ref, k: f64) -> Ref { tied(o, -1, b, k, 0.0) } - "constraintEqualToConstant:"(o, c: f64) -> Ref { tied(o, 0, 0, 1.0, c) } - "constraintGreaterThanOrEqualToConstant:"(o, c: f64) -> Ref { tied(o, 1, 0, 1.0, c) } - "constraintLessThanOrEqualToConstant:"(o, c: f64) -> Ref { tied(o, -1, 0, 1.0, c) }
}
unsafe fn tied(o: Ref, how: i64, b: Ref, k: f64, c: f64) -> Ref { born(field(o, 1), field(o, 2) as i64, how, if b == 0 { 0 } else { field(b, 1) }, if b == 0 { 0 } else { field(b, 2) as i64 }, k, c) }
unsafe fn anchor(o: Ref, k: usize) -> Ref { let a = notes::new(&NSLayoutAnchor); coll::write(a, 1, o); coll::write(a, 2, k); auto(a) }
more! { NSView;
    - "leftAnchor"(o) -> Ref { anchor(o, 1) } - "rightAnchor"(o) -> Ref { anchor(o, 2) } - "topAnchor"(o) -> Ref { anchor(o, 3) } - "bottomAnchor"(o) -> Ref { anchor(o, 4) } - "leadingAnchor"(o) -> Ref { anchor(o, 5) } - "trailingAnchor"(o) -> Ref { anchor(o, 6) } - "widthAnchor"(o) -> Ref { anchor(o, 7) } - "heightAnchor"(o) -> Ref { anchor(o, 8) } - "centerXAnchor"(o) -> Ref { anchor(o, 9) } - "centerYAnchor"(o) -> Ref { anchor(o, 10) } - "lastBaselineAnchor"(o) -> Ref { anchor(o, 11) } - "firstBaselineAnchor"(o) -> Ref { anchor(o, 12) }
    - "translatesAutoresizingMaskIntoConstraints"(o) -> bool { !view(o).free } - "setTranslatesAutoresizingMaskIntoConstraints:"(o, t: bool) { view(o).free = !t; loosen(o) } - "addConstraint:"(o, c: Ref) { hang(o, c) } - "addConstraints:"(o, l: Ref) { for c in things(l) { hang(o, c) } } - "removeConstraint:"(o, c: Ref) { unhang(o, c) } - "removeConstraints:"(o, l: Ref) { for c in things(l) { unhang(o, c) } } - "constraints"(o) -> Ref { listing(view(o).ties.iter().copied()) }
    - "updateConstraints"(_o) {} - "setNeedsUpdateConstraints:"(o, n: bool) { if n { loosen(o) } } - "needsUpdateConstraints"(_o) -> bool { false } - "updateConstraintsForSubtreeIfNeeded"(_o) {} - "invalidateIntrinsicContentSize"(o) { if view(o).free { loosen(o) } } - "hasAmbiguousLayout"(_o) -> bool { false } - "fittingSize"(o) -> Size { fitting(o) } - "alignmentRectInsets"(_o) -> [f64; 4] { [0.0; 4] } - "alignmentRectForFrame:"(_o, r: Rect) -> Rect { r } - "frameForAlignmentRect:"(_o, r: Rect) -> Rect { r }
    - "setContentHuggingPriority:forOrientation:"(o, p: f32, a: usize) { view(o).hug[a & 1] = p; loosen(o) } - "contentHuggingPriorityForOrientation:"(o, a: usize) -> f32 { view(o).hug[a & 1] } - "setContentCompressionResistancePriority:forOrientation:"(o, p: f32, a: usize) { view(o).stiff[a & 1] = p; loosen(o) } - "contentCompressionResistancePriorityForOrientation:"(o, a: usize) -> f32 { view(o).stiff[a & 1] }
}
/// Quello che una vista dice di sé nei `.nib`.
pub unsafe fn from(o: Ref, r: Reader) {
    let v = view(o);
    v.free = r.on("NSDoNotTranslateAutoresizingMask");
    if let Some([x, y]) = r.nums("NSHuggingPriority") { v.hug = [x as f32, y as f32]; }
    if let Some([x, y]) = r.nums("NSAntiCompressionPriority") { v.stiff = [x as f32, y as f32]; }
    for c in r.list("NSViewConstraints") { if is_kind(c, &NSLayoutConstraint.class) { hang(o, c); } }
}

/// Dove sta una vista lungo una direzione: posizione e misura, ciascuna una somma di pezzi e una costante.
#[derive(Clone, Default)]
struct Form { v: Vec<(usize, f64)>, c: f64 }
impl Form { fn add(mut self, o: &Form, k: f64) -> Form { self.v.extend(o.v.iter().map(|e| (e.0, e.1 * k))); self.c += o.c * k; self } fn plus(mut self, c: f64) -> Form { self.c += c; self } fn var(i: usize) -> Form { Form { v: alloc::vec![(i, 1.0)], c: 0.0 } } fn at(&self, f: &Fit) -> f64 { self.c + self.v.iter().map(|e| f.get(e.0) * e.1).sum::<f64>() } }
unsafe fn walk(o: Ref, v: &mut Vec<Ref>) { v.push(o); for &k in &view(o).kids { walk(k, v); } }
/// Quanto una vista sporge da quello che si vede di lei, prima e dopo: è da lì che si contano i vincoli.
unsafe fn edge(o: Ref, a: usize) -> (f64, f64) { let v: [f64; 4] = if knobs::is_label(o) { [2.0, 0.0, 2.0, 0.0] } else if is_kind(o, &pages::NSBox.class) && send!(o, "boxType") == 0 { [3.0, 2.0, 3.0, 4.0] } else if is_kind(o, &pages::NSTabView.class) { [7.0, 6.0, 7.0, 10.0] } else { [0.0; 4] }; (v[a], v[a + 2]) }
/// Risolve una direzione (0 larghezze, 1 altezze): posizione e misura di ogni vista. `size`: quella di chi le contiene tutte, e quanto conta.
/// `given`: nelle larghezze, le altezze già decise (`ruled`); nelle altezze, la misura di prova per chi ha la larghezza legata all'altezza.
unsafe fn solve(all: &[Ref], a: usize, size: (f64, f32), wide: &[f64], given: &[f64]) -> Vec<(f64, f64)> {
    let trial = if a == 1 { given.first() } else { None };
    let set = |v: Ref| all.iter().position(|&x| x == v).and_then(|i| given.get(i)).copied().filter(|h| !h.is_nan());
    let mut forms: Vec<(Form, Form)> = Vec::with_capacity(all.len());
    let mut ties: Vec<(f32, Vec<(usize, f64)>, f64, bool)> = Vec::new();
    let part = |r: Rect| if a == 0 { (r.at.x, r.size.w) } else { (r.at.y, r.size.h) };
    for (i, &o) in all.iter().enumerate() {
        let (v, f) = (view(o), part(view(o).frame));
        if i == 0 { ties.push((size.1, alloc::vec![(1, 1.0)], -size.0, true)); ties.push((1000.0, alloc::vec![(1, 1.0)], 0.0, false)); forms.push((Form::default(), Form::var(1))); continue; }
        let up = all[..i].iter().rposition(|&u| u == v.up).unwrap_or(0);
        let (p, s) = &forms[up];
        // La posizione di adesso, contata dall'alto o da sinistra.
        let at = if a == 0 || view::flip(v.up) { p.clone().plus(f.0) } else { p.clone().add(s, 1.0).plus(-f.0 - f.1) };
        forms.push(if let Some(m) = pages::margins(v.up, o) { (p.clone().plus(m[a]), s.clone().plus(-m[a] - m[a + 2])) } else if v.free {
            let (x, w) = (Form::var(i * 2), Form::var(i * 2 + 1));
            let own = if a == 1 && wide[i] > 0.0 { knobs::tall(o, wide[i]) } else { None }.unwrap_or_else(|| { let z = send!(o, "intrinsicContentSize" => Size); if a == 0 { z.w } else { z.h } });
            let (own, was) = match trial { Some(&h) if by_height(o) => (-1.0, h), _ => (own, f.1) };
            if own >= 0.0 { ties.push((v.hug[a], alloc::vec![(i * 2 + 1, -1.0)], own, false)); ties.push((v.stiff[a], alloc::vec![(i * 2 + 1, 1.0)], -own, false)); }
            ties.push((1000.0, alloc::vec![(i * 2 + 1, 1.0)], 0.0, false));
            // Chi non dice niente resta dov'era.
            ties.push((2.0, alloc::vec![(i * 2 + 1, 1.0)], -was, true));
            let here = x.clone().add(&at, -1.0);
            ties.push((1.0, here.v, here.c, true));
            (x, w)
        } else { (at, Form { v: Vec::new(), c: f.1 }) });
    }
    let line = |o: Ref, k: i64| -> Option<Form> {
        let i = all.iter().position(|&x| x == o)?;
        let ((p, s), e) = (&forms[i], edge(o, a));
        Some(match k { 1 | 3 | 5 => p.clone().plus(e.0), 2 | 4 | 6 => p.clone().add(s, 1.0).plus(-e.1), 7 | 8 => s.clone().plus(-e.0 - e.1), 9 | 10 => p.clone().add(s, 0.5), 11 | 12 => p.clone().add(s, 0.5).plus(knobs::low(o)), _ => return None })
    };
    for &o in all { for &c in &view(o).ties {
        let t = tie(c);
        // Una larghezza legata a un'altezza: se l'altezza è un numero comanda lei, se no è l'altezza che segue.
        let mut rank = t.rank;
        if t.aa == 7 && t.ba == 8 && t.b != 0 {
            if trial.is_some() { continue; }
            let n = number(t.b);
            if a == 1 { if let (None, Some(i), Some(h)) = (n, all.iter().position(|&x| x == t.a), line(t.b, 8)) { let f = Form { v: Vec::new(), c: wide[i] - t.c }.add(&h, -t.k); let f = if t.how < 0 { Form::default().add(&f, -1.0) } else { f }; ties.push((t.rank, f.v, f.c, t.how == 0)); } continue; }
            if n.is_none() && set(t.b).is_none() { rank = 3.0; }
        }
        if t.aa == 0 || (matches!(t.aa, 1 | 2 | 5 | 6 | 7 | 9)) != (a == 0) { continue; }
        // Fra chi contiene e chi è contenuto lo spazio normale è 20, fra vicini 8.
        let k = if t.space { if view(t.a).up == t.b || t.b != 0 && view(t.b).up == t.a { 20.0 } else { 8.0 } } else { t.c };
        let Some(l) = line(t.a, t.aa) else { continue };
        // Una larghezza legata a un'altezza usa quella già trovata.
        let r = if t.ba == 0 || t.b == 0 { Form::default() } else if t.ba == 7 && a == 1 { let Some(i) = all.iter().position(|&x| x == t.b) else { continue }; Form { v: Vec::new(), c: wide[i] } } else if (matches!(t.ba, 1 | 2 | 5 | 6 | 7 | 9)) != (a == 0) { Form { v: Vec::new(), c: number(t.b).map_or(set(t.b).unwrap_or(view(t.b).frame.size.h), |c| c.c) } } else { let Some(r) = line(t.b, t.ba) else { continue }; r };
        let f = l.add(&r, -t.k).plus(-k);
        let f = if t.how < 0 { Form::default().add(&f, -1.0) } else { f };
        ties.push((rank, f.v, f.c, t.how == 0));
    } }
    let mut f = Fit::new(all.len() * 2);
    ties.sort_by(|x, y| y.0.total_cmp(&x.0).then(y.3.cmp(&x.3)));
    for t in &ties { f.add(&t.1, t.2, t.3); }
    forms.iter().map(|(p, s)| (p.at(&f), s.at(&f))).collect()
}
/// L'altezza di `v` scritta come numero.
unsafe fn number<'a>(v: Ref) -> Option<&'a mut Tie> { view(v).ties.iter().map(|&c| tie(c)).find(|c| c.a == v && c.aa == 8 && c.b == 0 && c.how == 0) }
unsafe fn by_height(o: Ref) -> bool { view(o).ties.iter().map(|&c| tie(c)).any(|t| t.a == o && t.aa == 7 && t.b == o && t.ba == 8) && number(o).is_none() }
/// Le altezze che i vincoli decidono da soli, per chi ne ricava la larghezza: quelle che non cambiano partendo da due misure diverse.
unsafe fn ruled(all: &[Ref], size: (f64, f32)) -> Vec<f64> {
    if !all.iter().any(|&o| by_height(o)) { return Vec::new(); }
    let none = alloc::vec![0.0; all.len()];
    let [p, q] = [10.0, 30.0].map(|h| solve(all, 1, size, &none, &[h]));
    p.iter().zip(&q).map(|(p, q)| if (p.1 - q.1).abs() < 0.01 { p.1 } else { f64::NAN }).collect()
}
unsafe fn everyone(o: Ref) -> Option<Vec<Ref>> { let mut v = Vec::new(); walk(o, &mut v); v.iter().any(|&k| view(k).free).then_some(v) }
/// La misura più piccola che rispetta tutto.
pub unsafe fn fitting(o: Ref) -> Size { let Some(v) = everyone(o) else { return view(o).frame.size }; let w = solve(&v, 0, (0.0, 50.0), &[], &ruled(&v, (0.0, 50.0))); let wide: Vec<f64> = w.iter().map(|e| e.1).collect(); Size { w: libm::ceil(w[0].1), h: libm::ceil(solve(&v, 1, (0.0, 50.0), &wide, &[])[0].1) } }
/// Mette al loro posto le viste di una finestra; se il contenuto non ci sta la finestra cresce.
pub unsafe fn settle(w: Ref) {
    for _ in 0..3 {
        if !core::mem::take(&mut win(w).loose) { return; }
        let root = win(w).content;
        if root == 0 { return; }
        let Some(all) = everyone(root) else { return };
        let all = view::Held::new(all);
        let z = view(root).frame.size;
        let x = solve(&all, 0, (z.w, 500.0), &[], &ruled(&all, (z.h, 500.0)));
        let wide: Vec<f64> = x.iter().map(|e| e.1).collect();
        let y = solve(&all, 1, (z.h, 500.0), &wide, &[]);
        let new = Size { w: libm::ceil(x[0].1 - 0.01), h: libm::ceil(y[0].1 - 0.01) };
        if (new.w - z.w).abs() > 0.5 || (new.h - z.h).abs() > 0.5 { send!(w, "setContentSize:", new => ()); if view(root).frame.size != z { win(w).loose = true; continue; } }
        for (i, &o) in all.iter().enumerate().skip(1) {
            let v = view(o);
            if v.up == 0 || !(v.free || pages::margins(v.up, o).is_some()) { continue; }
            let u = all[..i].iter().rposition(|&u| u == v.up).unwrap_or(0);
            let r = |v: f64| libm::round(v);
            let (left, right, top, low) = (r(x[i].0 - x[u].0), r(x[i].0 - x[u].0 + x[i].1), r(y[i].0 - y[u].0), r(y[i].0 - y[u].0 + y[i].1));
            let n = rect(left, if view::flip(v.up) { top } else { r(y[u].1) - low }, (right - left).max(0.0), (low - top).max(0.0));
            if v.frame != n { send!(o, "setFrame:", n => ()); }
        }
        // Chi cresce con chi lo contiene può aver spostato altre misure: si riguarda.
        if win(w).loose { win(w).loose = all.iter().any(|&o| !view(o).free && view(o).kids.iter().any(|&k| view(k).free) && o != root); }
    }
}
/// `H:|-[a]-8-[b(>=60)]-|`: i vincoli disegnati con le lettere.
unsafe fn drawn(f: &str, how: usize, m: Ref, views: Ref) -> Vec<Ref> {
    let tall = f.starts_with("V:");
    let f = f.trim_start_matches("H:").trim_start_matches("V:");
    let (near, far, size) = if tall { (3, 4, 8) } else { (5, 6, 7) };
    let value = |t: &str| t.trim().parse::<f64>().ok().unwrap_or_else(|| { let v = coll::at(m, t.trim()); if v == 0 { 0.0 } else { found::real(v) } });
    let test = |t: &str| -> (i64, alloc::string::String, f32) { let t = t.trim(); let (t, p) = t.split_once('@').map_or((t, 1000.0), |(a, b)| (a, value(b) as f32)); let (h, t) = if let Some(t) = t.strip_prefix(">=") { (1, t) } else if let Some(t) = t.strip_prefix("<=") { (-1, t) } else { (0, t.trim_start_matches("==")) }; (h, t.into(), p) };
    let mut out = Vec::new();
    let (mut last, mut gap, mut row): (Option<Ref>, Option<alloc::string::String>, Vec<Ref>) = (None, None, Vec::new());
    let mut edge_first = false;
    let first = f.split('[').nth(1).and_then(|t| t.split([']', '(']).next()).map_or(0, |n| coll::at(views, n));
    let up = if first == 0 || !is_view(first) { 0 } else { view(first).up };
    let mut t = f;
    while let Some(c) = t.chars().next() {
        let mut link = |a: Ref, at: i64, b: Ref, bt: i64, gap: &Option<alloc::string::String>| { let g = gap.as_deref(); let l = match g { None => alloc::vec![(0, 0.0, 1000.0)], Some("") => alloc::vec![(0, if a == up || b == up { 20.0 } else { 8.0 }, 1000.0)], Some(g) => g.trim_matches(['(', ')']).split(',').map(|p| { let (h, v, p) = test(p); (h, value(&v), p) }).collect() }; for (h, v, p) in l { let c = born(b, bt, h, a, at, 1.0, v); tie(c).rank = p; out.push(c); } };
        match c {
            '|' => { t = &t[1..]; match last { None => edge_first = true, Some(l) => link(l, far, up, far, &gap) } gap = None; }
            '-' => { t = &t[1..]; let n = if t.starts_with('(') { t.find(')').map_or(t.len(), |i| i + 1) } else { t.find(['-', '[', '|']).unwrap_or(t.len()) }; gap = Some(t[..n].into()); t = &t[n..]; if let Some(r) = t.strip_prefix('-') { t = r; } }
            '[' => {
                let end = t.find(']').unwrap_or(t.len() - 1);
                let (name, tests) = t[1..end].split_once('(').unwrap_or((&t[1..end], ""));
                t = &t[end + 1..];
                let v = coll::at(views, name.trim());
                if v == 0 { continue; }
                match last { None => if edge_first { link(up, near, v, near, &gap) }, Some(l) => link(l, far, v, near, &gap) }
                gap = None;
                for p in tests.trim_end_matches(')').split(',').filter(|p| !p.is_empty()) { let (h, n, p) = test(p); let b = if n.starts_with(|c: char| c.is_ascii_alphabetic()) { coll::at(views, n.trim()) } else { 0 }; let c = if b != 0 { born(v, size, h, b, size, 1.0, 0.0) } else { born(v, size, h, 0, 0, 1.0, value(&n)) }; tie(c).rank = p; out.push(c); }
                last = Some(v);
                row.push(v);
            }
            _ => t = &t[c.len_utf8()..],
        }
    }
    // Le viste in fila si allineano anche nell'altra direzione, se è chiesto: un bit per bordo.
    for b in 1..13 { if how >> b & 1 != 0 { for p in row.windows(2) { out.push(born(p[1], b as i64, 0, p[0], b as i64, 1.0, 0.0)); } } }
    out
}
