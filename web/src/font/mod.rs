//! Caratteri: quali file scrivono un testo e come. Le regole `@font-face` si scaricano solo quando
//! una lettera ne ha bisogno; [`Face`] è la lista dei caratteri voluti da uno stile, dal preferito
//! alle riserve, e mette in fila i segni di un testo per chi misura e per chi disegna.

mod cff;
mod open;
mod shape;
mod vary;
mod woff;

pub use open::Font;
pub use shape::Glyph;
pub use woff::sfnt;

use crate::css::style::ComputedStyle;
use crate::css::syntax::{parse_declarations, weight, Cv, Tok};
use crate::css::values::{split_commas, Color};
use crate::layout::TextMeasure;
use crate::math::floor;
use crate::mem::Free;
use crate::svg::path::Path;
use alloc::collections::BTreeMap;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::{OnceCell, RefCell};
use shape::Rules;

pub type Tag = [u8; 4];

/// Famiglia di sistema. Quelle senza nome sono riserve per i segni che mancano a tutte le altre.
pub struct Family {
    pub names: &'static [&'static str],
    /// Pesi (dal, al), corsivo, file.
    pub files: &'static [(u16, u16, bool, fn() -> &'static [u8])],
}

// --- Regole ---------------------------------------------------------------------------------------

/// Da dove viene un carattere.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    Url(String),
    /// Nome di un carattere di sistema.
    Local(String),
}

#[derive(Debug, Clone, Default)]
enum State {
    #[default]
    Idle,
    /// Qualche testo ne ha bisogno.
    Wanted,
    Ready(Rc<Font>),
    Broken,
}

/// Regola `@font-face`.
#[derive(Debug, Clone)]
pub struct Rule {
    /// In minuscolo.
    pub family: String,
    pub weight: (u16, u16),
    pub italic: bool,
    pub stretch: (f32, f32),
    /// Segni che copre (vuoto = tutti).
    pub range: Vec<(u32, u32)>,
    pub src: Vec<Source>,
    /// `size-adjust`, poi `ascent-override`, `descent-override` e `line-gap-override`.
    pub adjust: f32,
    pub line: [Option<f32>; 3],
    state: RefCell<State>,
}

impl Rule {
    fn covers(&self, c: char) -> bool {
        self.range.is_empty() || self.range.iter().any(|r| (r.0..=r.1).contains(&(c as u32)))
    }

    /// Descrizione comune ai pezzi di uno stesso carattere.
    fn same(&self, o: &Rule) -> bool {
        self.weight == o.weight && self.italic == o.italic && self.stretch == o.stretch
    }
}

/// Regole `@font-face` di una pagina: le altre non si guardano.
pub const MANY: usize = 5000;
/// Modi diversi di scrivere (famiglia, peso, assi…) che si tengono pronti.
pub const FACES: usize = 500;

/// Le regole `@font-face` di un foglio che hanno una sorgente leggibile.
pub fn rules(css: &str, free: Free) -> Vec<Rule> {
    let mut out = Vec::new();
    let mut rest = css;
    while let Some(i) = rest.find("@font-face") {
        rest = &rest[i + 10..];
        let Some(end) = rest.find('}') else { break };
        let Some(open) = rest[..end].find('{') else { continue };
        let body = &rest[open + 1..end];
        rest = &rest[end..];
        if out.len() == MANY || !free.room(weight(body)) {
            break;
        }
        out.extend(rule(body));
    }
    out
}

fn rule(body: &str) -> Option<Rule> {
    let mut r = Rule { family: String::new(), weight: (400, 400), italic: false, stretch: (100.0, 100.0), range: Vec::new(), src: Vec::new(), adjust: 1.0, line: [None; 3], state: RefCell::default() };
    for d in parse_declarations(body) {
        let words = || d.value.iter().filter(|c| **c != Cv::Tok(Tok::Ws));
        let word = words().find_map(|c| match c {
            Cv::Tok(Tok::Ident(s) | Tok::Str(s)) => Some(s.to_ascii_lowercase()),
            _ => None,
        });
        // Uno o due estremi: numeri, percentuali, parole.
        let ends = |f: &dyn Fn(&Cv) -> Option<f32>| {
            let v: Vec<f32> = words().filter_map(f).collect();
            v.first().map(|a| (*a, v.last().map_or(*a, |b| b.max(*a))))
        };
        let pct = || words().find_map(|c| if let Cv::Tok(Tok::Percentage(p)) = c { Some(p / 100.0) } else { None });
        match d.name.as_str() {
            // Un nome senza virgolette può avere più parole.
            "font-family" => r.family = words().filter_map(|c| match c { Cv::Tok(Tok::Ident(s) | Tok::Str(s)) => Some(s.to_ascii_lowercase()), _ => None }).collect::<Vec<_>>().join(" "),
            "font-weight" => {
                let v = ends(&|c| match c {
                    Cv::Tok(Tok::Number(n, _)) => Some(*n),
                    Cv::Tok(Tok::Ident(s)) if s.eq_ignore_ascii_case("bold") => Some(700.0),
                    _ => None,
                });
                r.weight = v.map_or((400, 400), |v| (v.0 as u16, v.1 as u16));
            }
            "font-stretch" | "font-width" => r.stretch = ends(&stretch).unwrap_or(r.stretch),
            "unicode-range" => r.range = ranges(body),
            "font-style" => r.italic = word.is_some_and(|w| w != "normal"),
            "size-adjust" => r.adjust = pct().unwrap_or(1.0),
            "ascent-override" => r.line[0] = pct(),
            "descent-override" => r.line[1] = pct(),
            "line-gap-override" => r.line[2] = pct(),
            "src" => r.src = split_commas(&d.value).into_iter().filter_map(source).collect(),
            _ => {}
        }
    }
    (!r.family.is_empty() && !r.src.is_empty()).then_some(r)
}

/// Larghezza di un carattere in percento, da una percentuale o da una parola.
pub fn stretch(c: &Cv) -> Option<f32> {
    Some(match c {
        Cv::Tok(Tok::Percentage(p)) => *p,
        Cv::Tok(Tok::Ident(s)) => match s.to_ascii_lowercase().as_str() {
            "ultra-condensed" => 50.0,
            "extra-condensed" => 62.5,
            "condensed" => 75.0,
            "semi-condensed" => 87.5,
            "normal" => 100.0,
            "semi-expanded" => 112.5,
            "expanded" => 125.0,
            "extra-expanded" => 150.0,
            "ultra-expanded" => 200.0,
            _ => return None,
        },
        _ => return None,
    })
}

/// Una voce di `src`, se il formato è uno di quelli che apriamo.
fn source(v: &[Cv]) -> Option<Source> {
    let text = |a: &[Cv]| a.iter().find_map(|c| match c { Cv::Tok(Tok::Str(s) | Tok::Ident(s)) => Some(s.clone()), _ => None });
    let mut out = None;
    for c in v {
        match c {
            Cv::Tok(Tok::Url(u)) => out = Some(u.clone()),
            Cv::Func(n, a) if n.eq_ignore_ascii_case("url") => out = text(a),
            Cv::Func(n, a) if n.eq_ignore_ascii_case("local") => return text(a).map(|s| Source::Local(s.to_ascii_lowercase())),
            Cv::Func(n, a) if n.eq_ignore_ascii_case("format") => {
                let f = text(a)?.to_ascii_lowercase();
                if !matches!(f.trim_end_matches("-variations"), "truetype" | "opentype" | "woff" | "woff2") {
                    return None;
                }
            }
            _ => {}
        }
    }
    // Senza `format()` si scartano le estensioni dei formati morti.
    out.filter(|u| {
        let l = u.to_ascii_lowercase();
        let l = l.split(['?', '#']).next().unwrap_or("");
        ![".eot", ".svg", ".svgz"].iter().any(|e| l.ends_with(e))
    }).map(Source::Url)
}

/// Intervalli di `unicode-range`, letti dal testo della regola (`U+0-FF, U+131, U+4??`).
fn ranges(body: &str) -> Vec<(u32, u32)> {
    let Some(i) = body.find("unicode-range") else { return Vec::new() };
    let v = body[i..].split([';', '}']).next().unwrap_or("");
    v.split(',').filter_map(|r| {
        let r = &r[r.find(['U', 'u'])? + 1..];
        let r = r.rsplit('+').next()?.trim();
        let hex = |s: &str| u32::from_str_radix(s.trim(), 16).ok();
        match r.split_once('-') {
            Some((a, b)) => Some((hex(a)?, hex(b)?)),
            None => Some((hex(&r.replace('?', "0"))?, hex(&r.replace('?', "F"))?)),
        }
    }).collect()
}

// --- Scelta ---------------------------------------------------------------------------------------

/// Carattere chiesto dallo stile di un testo.
#[derive(Debug, Clone, PartialEq)]
pub struct Want {
    pub families: Rc<Vec<String>>,
    pub weight: u16,
    pub italic: bool,
    /// `font-stretch`, in percento.
    pub stretch: f32,
    /// Misura in px: conta solo per i caratteri con disegni diversi per misura (`opsz`).
    pub size: f32,
    /// `font-variation-settings`.
    pub axes: Rc<Vec<(Tag, f32)>>,
    /// Funzioni OpenType chieste o spente; il terzo numero è la proprietà da cui vengono.
    pub features: Rc<Vec<(Tag, u16, u8)>>,
}

impl Want {
    pub fn of(s: &ComputedStyle) -> Want {
        Want {
            families: s.font_family.clone(), weight: s.font_weight, italic: s.italic, stretch: s.font_stretch, size: s.font_size,
            axes: s.font_axes.clone(), features: s.font_features.clone(),
        }
    }

    /// Lo stile `s` chiede proprio questo carattere? (0 = va bene per ogni misura.)
    pub fn suits(&self, s: &ComputedStyle) -> bool {
        self.weight == s.font_weight && self.italic == s.italic && self.stretch == s.font_stretch && (self.size == 0.0 || self.size == s.font_size)
            && (Rc::ptr_eq(&self.families, &s.font_family) || self.families == s.font_family) && self.axes == s.font_axes && self.features == s.font_features
    }

    fn feature(&self, t: &Tag) -> Option<u16> {
        self.features.iter().rev().find(|f| f.0 == *t).map(|f| f.1)
    }
}

/// Quanto un peso `has` è lontano da quello chiesto (CSS Fonts 4 §5.2): da un peso leggero si cerca
/// prima verso il basso, da uno forte verso l'alto.
fn far(has: (u16, u16), want: u16) -> u32 {
    let near = want.clamp(has.0, has.1);
    let d = near.abs_diff(want) as u32;
    let first = match want {
        400..=500 => near >= want && near <= 500,
        0..=399 => near <= want,
        _ => near >= want,
    };
    d + if first { 0 } else if matches!(want, 400..=500) && near > want { 2000 } else { 1000 }
}

/// Quanto un carattere è lontano da quello chiesto: larghezza, corsivo, peso.
fn distance(w: &Want, stretch: (f32, f32), italic: bool, weight: (u16, u16)) -> u32 {
    let near = w.stretch.max(stretch.0).min(stretch.1);
    let side = (near > w.stretch) == (w.stretch > 100.0);
    let s = ((near - w.stretch).abs() * 10.0) as u32 + if near == w.stretch || side { 0 } else { 2000 };
    s * 40_000 + (italic != w.italic) as u32 * 20_000 + far(weight, w.weight)
}

/// Caratteri di una pagina: le sue regole e le liste già preparate.
#[derive(Debug, Clone, Default)]
pub struct FontSet {
    rules: Rc<Vec<Rule>>,
    faces: RefCell<Vec<Rc<Face>>>,
}

impl PartialEq for FontSet {
    fn eq(&self, o: &FontSet) -> bool {
        Rc::ptr_eq(&self.rules, &o.rules)
    }
}

impl FontSet {
    pub fn new(rules: Vec<Rule>) -> FontSet {
        FontSet { rules: Rc::new(rules), faces: RefCell::default() }
    }

    /// Le stesse regole di prima tengono i caratteri che hanno già.
    pub fn renew(&self, rules: Vec<Rule>) -> FontSet {
        let old: BTreeMap<_, _> = self.rules.iter().map(|o| ((&o.src, &o.family), o)).collect();
        for r in &rules {
            if let Some(o) = old.get(&(&r.src, &r.family)) {
                *r.state.borrow_mut() = o.state.borrow().clone();
            }
        }
        FontSet::new(rules)
    }

    /// Aggiunge un carattere già aperto (come `document.fonts.add`).
    pub fn add(&mut self, r: Rule, f: Font) {
        *r.state.borrow_mut() = State::Ready(Rc::new(f));
        let mut all = (*self.rules).clone();
        all.push(r);
        *self = FontSet::new(all);
    }

    /// Caratteri di cui l'ultima impaginazione ha avuto bisogno, con i loro indirizzi in ordine.
    pub fn wanted(&self) -> Vec<(usize, Vec<String>)> {
        self.rules.iter().enumerate().filter(|(_, r)| matches!(*r.state.borrow(), State::Wanted)).map(|(i, r)| {
            (i, r.src.iter().filter_map(|s| if let Source::Url(u) = s { Some(u.clone()) } else { None }).collect())
        }).collect()
    }

    pub fn loaded(&self) -> usize {
        self.rules.iter().filter(|r| matches!(*r.state.borrow(), State::Ready(_))).count()
    }

    /// Esito di uno scaricamento.
    pub fn settle(&self, rule: usize, font: Option<Font>) {
        *self.rules[rule].state.borrow_mut() = font.map_or(State::Broken, |f| State::Ready(Rc::new(f)));
        self.faces.borrow_mut().clear();
    }

    /// Come `settle`, per tutte le regole che aspettavano quelle sorgenti; falso se non le aspettava nessuna.
    pub fn settle_src(&self, src: &[String], font: Option<Font>) -> bool {
        let who: Vec<usize> = self.wanted().into_iter().filter(|w| w.1 == src).map(|w| w.0).collect();
        let new = font.map(Rc::new);
        for i in &who {
            *self.rules[*i].state.borrow_mut() = new.clone().map_or(State::Broken, State::Ready);
        }
        self.faces.borrow_mut().clear();
        !who.is_empty()
    }

    /// La lista di caratteri per uno stile.
    pub fn face(&self, m: &dyn TextMeasure, mut w: Want) -> Rc<Face> {
        // I disegni per misura contano solo se un carattere li ha: così le liste restano poche.
        let optical = self.rules.iter().any(|r| matches!(&*r.state.borrow(), State::Ready(f) if f.axis(b"opsz").is_some()));
        if !optical {
            w.size = 0.0;
        }
        if let Some(f) = self.faces.borrow().iter().find(|f| f.want == w) {
            return f.clone();
        }
        let mut f = self.build(m.families(), w);
        f.late = m.late();
        let f = Rc::new(f);
        let mut all = self.faces.borrow_mut();
        // un movimento ne chiede uno nuovo a ogni fotogramma
        if all.len() == FACES {
            all.clear();
        }
        all.push(f.clone());
        f
    }

    fn build(&self, sys: &'static [Family], w: Want) -> Face {
        let mut cuts: Vec<Cut> = Vec::new();
        let mut used: Vec<*const Family> = Vec::new();
        let mut system = |f: &'static Family, cuts: &mut Vec<Cut>| {
            if used.contains(&(f as *const Family)) {
                return;
            }
            used.push(f);
            if let Some((c, font)) = pick_file(f, &w) {
                cuts.push(Cut::new(&w, font, (c.0, c.1), c.2, (100.0, 100.0)));
            }
        };
        for fam in w.families.iter().take(100).map(|f| f.to_ascii_lowercase()) {
            let own = || self.rules.iter().enumerate().filter(|(_, r)| r.family == fam);
            if let Some((_, best)) = own().min_by_key(|(_, r)| distance(&w, r.stretch, r.italic, r.weight)) {
                // I pezzi dello stesso carattere si dividono i segni: vince l'ultimo scritto.
                for (i, r) in own().filter(|(_, r)| r.same(best)).collect::<Vec<_>>().into_iter().rev() {
                    cuts.extend(self.ready(i, r, sys, &w));
                }
            } else if let Some(f) = sys.iter().find(|f| f.names.contains(&fam.as_str())) {
                system(f, &mut cuts);
            }
        }
        // Senza un nome conosciuto si scrive con le grazie, come in ogni browser; poi le riserve.
        for f in sys.iter().filter(|f| f.names.contains(&"serif")).chain(sys.iter().filter(|f| f.names.is_empty())) {
            system(f, &mut cuts);
        }
        let caps = w.feature(b"smcp").is_some_and(|v| v > 0);
        if caps {
            cuts = small_caps(cuts);
        }
        let mono = w.families.iter().any(|f| f.contains("mono") || f.contains("ourier"));
        let rough = if mono { 39322 } else { 32768 } * if w.weight >= 600 { 21 } else { 20 } / 20;
        let main = cuts.iter().find_map(|c| Some((c, c.font.as_ref()?)).filter(|_| !c.caps && c.rule.map_or(true, |r| self.rules[r].covers(' '))));
        let (line, room) = main.map_or(((0.8, 0.2, 0.2), (0.0, 0.0)), |(c, f)| {
            let r = c.rule.map(|r| &self.rules[r]);
            let px = |v: i32| v as f32 / f.upem as f32 * c.scale;
            let one = |v: i32, i: usize| r.and_then(|r| r.line[i]).map_or(px(v), |v| v * c.scale);
            ((one(f.line.0, 0), one(f.line.1, 1), one(f.line.2, 2)), (px(f.room.0), px(f.room.1)))
        });
        Face { want: w, rules: self.rules.clone(), cuts, late: None, extra: OnceCell::new(), line, room, rough, known: RefCell::default() }
    }

    /// La regola `i` come carattere pronto o da scaricare; niente se non è utilizzabile.
    fn ready(&self, i: usize, r: &Rule, sys: &'static [Family], w: &Want) -> Option<Cut> {
        // Un carattere di sistema chiesto per nome non si scarica.
        let local = matches!(*r.state.borrow(), State::Idle).then(|| r.src.iter().find_map(|s| match s {
            Source::Url(_) => Some(None),
            Source::Local(n) => sys.iter().find(|f| f.names.contains(&n.as_str())).and_then(|f| pick_file(f, w)).map(|f| Some(f.1)),
        })).flatten().flatten();
        if let Some(f) = local {
            *r.state.borrow_mut() = State::Ready(f);
        }
        let mut c = match &*r.state.borrow() {
            State::Ready(f) => Cut::new(w, f.clone(), r.weight, r.italic, r.stretch),
            State::Broken => return None,
            _ if r.src.iter().all(|s| matches!(s, Source::Local(_))) => return None,
            _ => Cut::default(),
        };
        c.rule = Some(i);
        Some(if r.adjust == 1.0 { c } else { c.scaled(r.adjust) })
    }
}

/// Il file di una famiglia di sistema più vicino a quello chiesto.
fn pick_file(f: &'static Family, w: &Want) -> Option<(&'static (u16, u16, bool, fn() -> &'static [u8]), Rc<Font>)> {
    let c = f.files.iter().min_by_key(|c| distance(w, (100.0, 100.0), c.2, (c.0, c.1)))?;
    Some((c, Rc::new(Font::open((c.3)())?)))
}

/// Maiuscoletto finto: davanti a ogni carattere che non l'ha, una sua copia più piccola.
fn small_caps(cuts: Vec<Cut>) -> Vec<Cut> {
    let mut out = Vec::new();
    for c in cuts {
        if c.font.as_ref().is_some_and(|f| !shape::offers(f, b"smcp")) {
            out.push(Cut { caps: true, ..c.copy().scaled(0.7) });
        }
        out.push(c);
    }
    out
}

/// Mescola un numero in un'impronta.
fn mix(h: u32, v: u32) -> u32 {
    (h ^ v).wrapping_mul(0x0100_0193)
}

/// Un file come lo vuole uno stile.
pub struct Cut {
    /// `None` = ancora da scaricare.
    font: Option<Rc<Font>>,
    rule: Option<usize>,
    /// Posizione degli assi.
    at: Vec<i16>,
    /// Ritocchi per il peso e l'inclinazione che al file mancano.
    bold: bool,
    slant: bool,
    scale: f32,
    /// Scrive in maiuscolo le lettere minuscole (e solo quelle).
    caps: bool,
    /// Distingue i disegni di questo file da ogni altro, per chi li tiene da parte.
    pub id: u32,
    rules: OnceCell<Rules>,
}

impl Default for Cut {
    fn default() -> Cut {
        Cut { font: None, rule: None, at: Vec::new(), bold: false, slant: false, scale: 1.0, caps: false, id: 0, rules: OnceCell::new() }
    }
}

impl core::fmt::Debug for Cut {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{:?}{:?}", self.font, self.at)
    }
}

impl Cut {
    fn new(w: &Want, font: Rc<Font>, weight: (u16, u16), italic: bool, stretch: (f32, f32)) -> Cut {
        let leans = font.axis(b"slnt").is_some() || font.axis(b"ital").is_some();
        let at = font.place(|t| w.axes.iter().rev().find(|a| a.0 == *t).map(|a| a.1).or(match t {
            b"wght" => Some(w.weight.clamp(weight.0, weight.1) as f32),
            b"wdth" => Some(w.stretch.max(stretch.0).min(stretch.1)),
            b"opsz" if w.size > 0.0 => Some(w.size),
            b"slnt" if w.italic => Some(-14.0),
            b"ital" if w.italic => Some(1.0),
            _ => None,
        }));
        let (bold, slant) = (w.weight >= 600 && weight.1 < 600, w.italic && !italic && !leans);
        let id = at.iter().fold(font.id ^ (bold as u32) << 1 ^ slant as u32, |h, v| mix(h, *v as u16 as u32));
        Cut { at, id, bold, slant, font: Some(font), ..Cut::default() }
    }

    fn scaled(mut self, k: f32) -> Cut {
        self.scale *= k;
        self.id = mix(self.id, self.scale.to_bits());
        self
    }

    fn copy(&self) -> Cut {
        Cut { font: self.font.clone(), rule: self.rule, at: self.at.clone(), rules: OnceCell::new(), ..*self }
    }

    fn rules(&self, w: &Want) -> &Rules {
        self.rules.get_or_init(|| {
            let on = |t: &Tag| match w.feature(t) {
                Some(0) => None,
                Some(_) => Some(false),
                None => match t {
                    b"rvrn" | b"locl" | b"ccmp" | b"rlig" | b"rclt" => Some(false),
                    b"liga" | b"clig" | b"calt" => Some(true),
                    _ => None,
                },
            };
            self.font.as_ref().map_or_else(Rules::default, |f| Rules::new(f, &self.at, &on, w.feature(b"kern") != Some(0)))
        })
    }

    /// Contorno di un segno in em, con la penna nell'origine e y verso il basso.
    fn outline(&self, gid: u16) -> Path {
        let mut p = self.font.as_ref().map_or_else(Path::default, |f| f.outline(gid, &self.at));
        if self.bold {
            p = p.swell(1.0 / 48.0);
        }
        if self.slant || self.scale != 1.0 {
            p = p.seen(&[self.scale, 0.0, if self.slant { -0.25 * self.scale } else { 0.0 }, self.scale, 0.0, 0.0]);
        }
        p
    }
}

/// Segno già cercato: carattere, segno, avanzamento.
type Found = (u8, u16, i32);

struct Known {
    ascii: [Option<Found>; 128],
    other: BTreeMap<char, Found>,
    /// Coppie di segni vicini già misurate, ognuna al posto dato dai suoi numeri.
    pairs: Vec<(u64, i32)>,
    /// Appoggio per misurare.
    line: Vec<Glyph>,
}

impl Default for Known {
    fn default() -> Known {
        Known { ascii: [None; 128], other: BTreeMap::new(), pairs: alloc::vec![(u64::MAX, 0); 512], line: Vec::new() }
    }
}

/// Lista di caratteri di uno stile, dal preferito alle riserve.
pub struct Face {
    pub want: Want,
    rules: Rc<Vec<Rule>>,
    cuts: Vec<Cut>,
    late: Option<crate::layout::Late>,
    /// Il carattere di `late`, dopo il primo ideogramma: viene dopo tutti, col numero `cuts.len()`.
    extra: OnceCell<Option<Cut>>,
    /// Sopra la linea di base, sotto, spazio in più fra due righe (em).
    pub line: (f32, f32, f32),
    /// Larghezza media di un segno e della scatola che li contiene tutti (em): i campi dei moduli
    /// si misurano così.
    pub room: (f32, f32),
    /// Avanzamento a occhio di ogni lettera, se non c'è nessun carattere (1/65536 di em).
    rough: i32,
    known: RefCell<Known>,
}

impl PartialEq for Face {
    fn eq(&self, o: &Face) -> bool {
        self.want == o.want
    }
}

impl core::fmt::Debug for Face {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{:?} {}{}", self.want.families, self.want.weight, if self.want.italic { " italic" } else { "" })
    }
}

/// Segni che cambiano il precedente e non si vedono da soli: unione, varianti, etichette.
pub fn joiner(c: char) -> bool {
    matches!(c, '\u{200c}' | '\u{200d}' | '\u{fe00}'..='\u{fe0f}' | '\u{e0020}'..='\u{e007f}')
}

/// Segni che non occupano spazio e non si disegnano.
pub fn invisible(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}') || (c.is_ascii_control() && !c.is_ascii_whitespace())
}

/// Accenti e segni che stanno sul precedente.
fn combining(c: char) -> bool {
    matches!(c as u32, 0x300..=0x36f | 0x483..=0x489 | 0x591..=0x5bd | 0x610..=0x61a | 0x64b..=0x65f | 0x1ab0..=0x1aff | 0x1dc0..=0x1dff | 0x20d0..=0x20ff | 0xfe20..=0xfe2f)
}

/// Segni che di norma si vedono a colori (`Emoji_Presentation`).
fn emoji(c: char) -> bool {
    matches!(c as u32, 0x231a..=0x231b | 0x23e9..=0x23ec | 0x23f0 | 0x23f3 | 0x25fd..=0x25fe | 0x2614..=0x2615 | 0x2648..=0x2653 | 0x267f | 0x2693 | 0x26a1
        | 0x26aa..=0x26ab | 0x26bd..=0x26be | 0x26c4..=0x26c5 | 0x26ce | 0x26d4 | 0x26ea | 0x26f2..=0x26f3 | 0x26f5 | 0x26fa | 0x26fd | 0x2705 | 0x270a..=0x270b
        | 0x2728 | 0x274c | 0x274e | 0x2753..=0x2755 | 0x2757 | 0x2795..=0x2797 | 0x27b0 | 0x27bf | 0x2b1b..=0x2b1c | 0x2b50 | 0x2b55 | 0x1f004 | 0x1f0cf | 0x1f18e
        | 0x1f191..=0x1f19a | 0x1f1e6..=0x1f1ff | 0x1f201 | 0x1f21a | 0x1f22f | 0x1f232..=0x1f236 | 0x1f238..=0x1f23a | 0x1f250..=0x1f251 | 0x1f300..=0x1f320
        | 0x1f32d..=0x1f335 | 0x1f337..=0x1f37c | 0x1f37e..=0x1f393 | 0x1f3a0..=0x1f3ca | 0x1f3cf..=0x1f3d3 | 0x1f3e0..=0x1f3f0 | 0x1f3f4 | 0x1f3f8..=0x1f43e
        | 0x1f440 | 0x1f442..=0x1f4fc | 0x1f4ff..=0x1f53d | 0x1f54b..=0x1f54e | 0x1f550..=0x1f567 | 0x1f57a | 0x1f595..=0x1f596 | 0x1f5a4 | 0x1f5fb..=0x1f64f
        | 0x1f680..=0x1f6c5 | 0x1f6cc | 0x1f6d0..=0x1f6d2 | 0x1f6d5..=0x1f6d7 | 0x1f6dc..=0x1f6df | 0x1f6eb..=0x1f6ec | 0x1f6f4..=0x1f6fc | 0x1f7e0..=0x1f7eb
        | 0x1f7f0 | 0x1f90c..=0x1f93a | 0x1f93c..=0x1f945 | 0x1f947..=0x1f9ff | 0x1fa70..=0x1faff)
}

/// Larghezza degli spazi speciali quando il carattere non li ha (1/65536 di em).
fn blank(c: char) -> Option<i32> {
    Some(65536 / match c {
        '\u{2001}' | '\u{2003}' | '\u{3000}' => 1,
        '\u{2000}' | '\u{2002}' => 2,
        '\u{2004}' => 3,
        '\u{2005}' | '\u{205f}' => 4,
        '\u{2006}' | '\u{202f}' => 6,
        '\u{2009}' => 5,
        '\u{200a}' => 10,
        _ => return None,
    })
}

impl Face {
    /// Il carattere che disegna un segno.
    pub fn cut(&self, g: &Glyph) -> Option<&Cut> {
        self.nth(g.cut as usize)
    }

    fn nth(&self, i: usize) -> Option<&Cut> {
        self.cuts.get(i).or_else(|| self.extra.get()?.as_ref().filter(|_| i == self.cuts.len()))
    }

    /// Cinese, giapponese e coreano, se nessun altro li ha.
    fn ideogram(&self, c: char) -> Option<Found> {
        if !matches!(c as u32, 0x2e80..=0x9fff | 0xac00..=0xd7a3 | 0xf900..=0xfaff | 0xfe30..=0xfe4f | 0xff00..=0xffef) {
            return None;
        }
        let late = || Some(Cut::new(&self.want, Rc::new(Font::open((self.late?)()?)?), (400, 400), false, (100.0, 100.0)));
        let g = self.extra.get_or_init(late).as_ref()?.font.as_ref()?.gid(c);
        let i = self.cuts.len();
        (g != 0).then(|| (i as u8, g, self.advance_of(i, g)))
    }

    /// Contorno di un segno in em, con la penna nell'origine e y verso il basso. Senza nessun
    /// carattere ogni lettera è un rettangolo.
    pub fn outline(&self, g: &Glyph) -> Path {
        match self.cut(g) {
            Some(c) => c.outline(g.gid),
            None if g.space => Path::default(),
            None => crate::svg::path::rect(0.0, -0.7, 0.5, 0.7, 0.0, 0.0),
        }
    }

    /// Strati di un segno a colori: segno e colore, `None` = quello del testo.
    pub fn layers(&self, g: &Glyph) -> Option<Vec<(Glyph, Option<Color>)>> {
        let l = self.cut(g)?.font.as_ref().filter(|f| f.colored())?.layers(g.gid)?;
        Some(l.into_iter().map(|(gid, c)| (Glyph { gid, ..*g }, c)).collect())
    }

    /// Chi disegna `c`; se serve un carattere da scaricare lo segna. `color`: meglio a colori.
    fn find(&self, c: char, color: bool) -> Found {
        let mut first = None;
        let colored = |k: &&(usize, &Cut)| k.1.font.as_ref().is_some_and(|f| f.colored());
        let all: Vec<(usize, &Cut)> = self.cuts.iter().enumerate().collect();
        let order = all.iter().filter(|k| color && colored(k)).chain(all.iter());
        for &(i, k) in order {
            let rule = k.rule.map(|r| &self.rules[r]);
            if rule.is_some_and(|r| !r.covers(c)) || (k.caps && !c.is_lowercase()) {
                continue;
            }
            let Some(f) = &k.font else {
                if let Some(s) = rule.map(|r| &r.state).filter(|s| matches!(*s.borrow(), State::Idle)) {
                    *s.borrow_mut() = State::Wanted;
                }
                continue;
            };
            let up = if k.caps { c.to_uppercase().next().unwrap_or(c) } else { c };
            match f.gid(up) {
                0 => first = first.or(Some(i)),
                g => return (i as u8, g, self.advance_of(i, g)),
            }
        }
        if let Some(f) = self.ideogram(c) {
            return f;
        }
        // Manca a tutti: uno spazio della misura giusta, un segno uguale o il riquadro vuoto del primo.
        match c {
            '\u{a0}' if first.is_some() => self.find(' ', false),
            '\u{2010}' | '\u{2011}' if first.is_some() => self.find('-', false),
            _ => match (blank(c), first) {
                (Some(w), Some(_)) => {
                    let s = self.find(' ', false);
                    (s.0, s.1, w)
                }
                (_, i) => i.map_or((0, 0, self.rough), |i| (i as u8, 0, self.advance_of(i, 0))),
            },
        }
    }

    fn advance_of(&self, cut: usize, gid: u16) -> i32 {
        self.nth(cut).and_then(|k| Some(em(k.font.as_ref()?.advance(gid, &k.at), k.font.as_ref()?.upem, k.scale))).unwrap_or(self.rough)
    }

    /// Mette in fila i segni di `text`, in coda a `out`: se c'è già qualcosa, è il testo che viene
    /// prima. `spaced`: c'è spaziatura fra le lettere, quindi niente legature. Le legature non
    /// attraversano gli spazi: misurare una parola alla volta dà lo stesso risultato.
    pub fn shape(&self, text: &str, spaced: bool, out: &mut Vec<Glyph>) {
        let known = &mut *self.known.borrow_mut();
        let (mut word, mut chars) = (out.len(), text.chars().peekable());
        while let Some(c) = chars.next() {
            // Un segno che ne cambia un altro resta col carattere del primo.
            let (ghost, mark) = (joiner(c), combining(c));
            if ghost || mark || matches!(c, '\u{1f3fb}'..='\u{1f3ff}') {
                let with = out[word..].last().and_then(|g| {
                    let gid = self.cut(g)?.font.as_ref()?.gid(c);
                    (gid != 0).then(|| Glyph { gid, cut: g.cut, mark, ghost, adv: self.advance_of(g.cut as usize, gid), ..Glyph::default() })
                });
                if with.is_some() || ghost {
                    out.extend(with);
                    continue;
                }
            }
            if invisible(c) {
                continue;
            }
            let c = if c.is_ascii_whitespace() { ' ' } else { c };
            let color = emoji(c) || chars.peek() == Some(&'\u{fe0f}');
            let f = match known.ascii.get_mut(c as usize) {
                _ if color => self.find(c, true),
                Some(s) => *s.get_or_insert_with(|| self.find(c, false)),
                None => *known.other.entry(c).or_insert_with(|| self.find(c, false)),
            };
            let space = c == ' ' || c == '\u{a0}';
            if space {
                self.settle(known, spaced, out, word);
            }
            out.push(Glyph { gid: f.1, cut: f.0, adv: f.2, space, mark, ..Glyph::default() });
            if space {
                word = out.len();
                self.settle(known, spaced, out, word - 1);
            }
        }
        self.settle(known, spaced, out, word);
    }

    /// Sostituzioni e posizioni di una parola (`out[a..]`), un tratto per ogni carattere.
    fn settle(&self, known: &mut Known, spaced: bool, out: &mut Vec<Glyph>, mut a: usize) {
        while a < out.len() {
            let cut = out[a].cut;
            let mut b = a + out[a..].iter().take_while(|g| g.cut == cut).count();
            if let Some((k, f)) = self.nth(cut as usize).and_then(|k| Some((k, k.font.as_ref()?))) {
                let r = k.rules(&self.want);
                if out[a..b].iter().any(|g| g.ghost || r.starts(g.gid)) {
                    let mut part = out.split_off(a);
                    let rest = part.split_off(b - a);
                    shape::substitute(f, r, spaced, &mut part);
                    // I segni che servivano solo alle legature non si disegnano.
                    part.retain(|g| !g.ghost);
                    part.iter_mut().for_each(|g| g.adv = self.advance_of(cut as usize, g.gid));
                    b = a + part.len();
                    out.extend(part);
                    out.extend(rest);
                }
                self.positions(known, k, f, r, &mut out[..b], a);
            }
            a = b;
        }
    }

    /// Coppie di lettere vicine e accenti dei segni da `a` in poi, tutti di `k`.
    fn positions(&self, known: &mut Known, k: &Cut, f: &Font, r: &Rules, g: &mut [Glyph], a: usize) {
        let units = |v: i32| em(v, f.upem, k.scale);
        let kerned = self.want.feature(b"kern") != Some(0);
        let cut = g[a].cut;
        let mut last = g[..a].iter().rposition(|g| !g.mark).filter(|l| g[*l].cut == cut);
        for i in a..g.len() {
            if let Some(l) = last.filter(|_| g[i].mark || shape::is_mark(f, g[i].gid)) {
                // L'accento parte da dove è arrivata la penna: si torna alla sua lettera.
                let back: i32 = g[l..i].iter().map(|g| g.adv).sum();
                let near = shape::attach(f, r, &k.at, g[i - 1].gid, g[i].gid).filter(|_| i - 1 > l).map(|p| (units(p.0) + g[i - 1].dx, units(p.1) + g[i - 1].dy));
                let place = near.or_else(|| shape::attach(f, r, &k.at, g[l].gid, g[i].gid).map(|p| (units(p.0) - back, units(p.1))));
                // Senza un punto d'attacco il segno è già disegnato a sinistra della penna, o si centra.
                (g[i].dx, g[i].dy) = place.unwrap_or((if r.attaches() { -g[i].adv } else { -(back + g[i].adv) / 2 }, 0));
                (g[i].adv, g[i].mark) = (0, true);
                continue;
            }
            if let Some(l) = last.filter(|_| kerned) {
                let key = (cut as u64) << 32 | (g[l].gid as u64) << 16 | g[i].gid as u64;
                let slot = &mut known.pairs[(g[l].gid as usize * 37 + g[i].gid as usize) % 512];
                if slot.0 != key {
                    *slot = (key, units(shape::kern(f, r, &k.at, g[l].gid, g[i].gid)));
                }
                g[l].adv += slot.1;
            }
            last = Some(i);
        }
    }

    /// Come un em si divide sopra e sotto la linea di base: lo chiede `textBaseline` di `<canvas>`.
    pub fn em(&self) -> (f32, f32) {
        let typo = self.cuts.iter().find_map(|c| c.font.as_ref().filter(|_| !c.caps)).and_then(|f| f.typo());
        let (a, d) = typo.map_or((self.line.0, self.line.1), |t| (t.0 as f32, t.1 as f32));
        (a / (a + d).max(1e-6), d / (a + d).max(1e-6))
    }

    /// Larghezza in px di un testo su una riga; `gap`: spazio in più dopo ogni segno e ogni spazio.
    pub fn width(&self, text: &str, size: f32, gap: (f32, f32)) -> f32 {
        self.width_after(&mut None, text, size, gap).1
    }

    /// Come `width` per un testo che segue il segno `prev`: prima il ritocco fra i due, poi la
    /// larghezza. In `prev` resta l'ultimo segno.
    pub fn width_after(&self, prev: &mut Option<Glyph>, text: &str, size: f32, gap: (f32, f32)) -> (f32, f32) {
        let mut line = core::mem::take(&mut self.known.borrow_mut().line);
        line.clear();
        line.extend(*prev);
        let from = line.len();
        self.shape(text, gap.0 != 0.0, &mut line);
        let near = prev.map_or(0, |p| line[0].adv - p.adv);
        let (mut em, mut n, mut sp) = (0i64, 0, 0);
        for g in &line[from..] {
            em += g.adv as i64;
            n += !g.mark as i32;
            sp += g.space as i32;
        }
        *prev = line.iter().rfind(|g| !g.mark).copied();
        self.known.borrow_mut().line = line;
        let k = size / 65536.0;
        (near as f32 * k, em as f32 * k + gap.0 * n as f32 + gap.1 * sp as f32)
    }
}

/// Da unità del carattere a 1/65536 di em.
fn em(v: i32, upem: i32, scale: f32) -> i32 {
    let u = upem.max(1) as i64;
    let q = (v as i64 * 65536 + u / 2).div_euclid(u) as i32;
    if scale == 1.0 { q } else { floor(q as f32 * scale + 0.5) as i32 }
}
