//! Motore PDF di HaikuOS (docs/anteprima.md): apre, disegna le pagine, dà il testo, il sommario e
//! i collegamenti. Gira nell'app isolata Anteprima: il file è un dato non fidato.
#![cfg_attr(not(test), no_std)]

extern crate alloc;

mod canvas;
mod color;
mod crypt;
mod filter;
mod font;
mod glyphs;
mod image;
mod names;
mod obj;
mod render;
mod write;

use alloc::collections::BTreeMap;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use canvas::Canvas;
use core::cell::RefCell;
use obj::{get, Dict, File, Obj};
use render::{then, Matrix, Render};

pub use canvas::Canvas as Pixmap;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    NotPdf,
    /// Serve la password, o quella data è sbagliata.
    Password,
}

/// Una lettera: byte in `Page::text` e riquadro [x0, y0, x1, y1].
#[derive(Clone, Copy, Debug)]
pub struct Char {
    pub at: u32,
    pub len: u8,
    pub r: [f32; 4],
}

/// Il testo delle lettere `lettere` di `t` (le `Char` di una pagina), con gli spazi e gli a capo che il
/// PDF non scrive: si deducono da dove stanno le lettere.
pub fn testo(t: &str, lettere: &[Char]) -> String {
    let mut s = String::new();
    let mut prima: Option<[f32; 4]> = None;
    for c in lettere {
        let Some(q) = t.get(c.at as usize..c.at as usize + c.len as usize) else { continue };
        if let Some(p) = prima {
            let h = (c.r[3] - c.r[1]).max(1.0);
            let mezzo = (c.r[1] + c.r[3]) / 2.0;
            if mezzo < p[1] || mezzo > p[3] {
                s.push('\n');
            } else if (c.r[0] - p[2] > h * 0.15 || c.r[2] < p[0] - h) && !s.ends_with(' ') && q != " " {
                s.push(' ');
            }
        }
        s.push_str(q);
        prima = Some(c.r);
    }
    s
}

struct PageRef {
    dict: Rc<Dict>,
    res: Obj,
    num: u32,
    media: [f32; 4],
    rotate: i64,
}

pub struct Doc {
    file: File,
    pages: Vec<PageRef>,
    fonts: RefCell<BTreeMap<u32, Rc<font::Font>>>,
    /// Livelli opzionali spenti (numeri degli oggetti).
    off: Vec<u32>,
}

/// Voce del sommario.
pub struct Heading {
    pub level: u8,
    pub title: String,
    pub page: usize,
}

/// Testo di PDF: UTF-16 con la marca, se no (quasi) Latin-1.
fn text_string(s: &[u8]) -> String {
    match s {
        [0xFE, 0xFF, rest @ ..] => char::decode_utf16(rest.chunks(2).map(|c| u16::from_be_bytes([c[0], *c.get(1).unwrap_or(&0)]))).map(|c| c.unwrap_or('?')).collect(),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => s.iter().map(|&c| c as char).collect(),
    }
}

fn rect(f: &File, o: &Obj) -> Option<[f32; 4]> {
    let a: Vec<f32> = o.arr().iter().map(|o| f.resolve(o).num() as f32).collect();
    (a.len() == 4).then(|| [a[0].min(a[2]), a[1].min(a[3]), a[0].max(a[2]), a[1].max(a[3])])
}

impl Doc {
    pub fn open(data: Vec<u8>, password: &str) -> Result<Doc, Error> {
        // La password viaggia in Latin-1 (vecchi file) o UTF-8 (AES-256).
        let latin: Vec<u8> = password.chars().map(|c| c as u32 as u8).collect();
        let file = match File::open(data.clone(), password.as_bytes()) {
            Ok(f) => f,
            Err(false) => return Err(Error::NotPdf),
            Err(true) => File::open(data, &latin).map_err(|_| Error::Password)?,
        };
        let root = file.key(&file.trailer, "Root").dict().cloned().ok_or(Error::NotPdf)?;
        let mut doc = Doc { file, pages: Vec::new(), fonts: Default::default(), off: Vec::new() };
        let oc = doc.file.key(&root, "OCProperties");
        if let Some(d) = oc.dict().map(|d| doc.file.key(d, "D")).and_then(|d| d.dict().cloned()) {
            doc.off = doc.file.key(&d, "OFF").arr().iter().filter_map(|o| if let Obj::Ref(n) = o { Some(*n) } else { None }).collect();
        }
        // L'albero delle pagine; risorse, riquadro e rotazione si ereditano.
        let mut todo = alloc::vec![(get(&root, "Pages").clone(), Obj::Null, [0.0, 0.0, 612.0, 792.0], 0i64, 0u8)];
        let mut seen = 0;
        while let Some((o, res, media, rotate, depth)) = todo.pop() {
            seen += 1;
            if seen > 200_000 || depth > 60 {
                break;
            }
            let num = if let Obj::Ref(n) = o { n } else { 0 };
            let Some(d) = doc.file.resolve(&o).dict().cloned() else { continue };
            let res = match get(&d, "Resources") {
                Obj::Null => res,
                r => r.clone(),
            };
            let media = rect(&doc.file, &doc.file.key(&d, "CropBox")).or_else(|| rect(&doc.file, &doc.file.key(&d, "MediaBox"))).unwrap_or(media);
            let rotate = match doc.file.key(&d, "Rotate") {
                Obj::Num(r) => (r as i64).rem_euclid(360),
                _ => rotate,
            };
            let kids = doc.file.key(&d, "Kids");
            if kids.arr().is_empty() {
                doc.pages.push(PageRef { dict: d, res, num, media, rotate });
            } else {
                todo.extend(kids.arr().iter().rev().map(|k| (k.clone(), res.clone(), media, rotate, depth + 1)));
            }
        }
        if doc.pages.is_empty() {
            return Err(Error::NotPdf);
        }
        Ok(doc)
    }

    pub fn pages(&self) -> usize {
        self.pages.len()
    }

    /// I byte del file.
    pub fn data(&self) -> &[u8] {
        &self.file.data
    }

    /// Quel che va aggiunto in coda al file per evidenziare i riquadri `rects` (in punti, come le lettere) della
    /// pagina `page`. `None` se il file è protetto (la coda andrebbe cifrata) o la pagina non si può riscrivere.
    pub fn highlight(&self, page: usize, rects: &[[f32; 4]]) -> Option<Vec<u8>> {
        let p = self.pages.get(page).filter(|p| p.num != 0 && self.file.crypt.is_none() && !rects.is_empty())?;
        // Da punti sullo schermo a punti del PDF: l'inversa di `matrix`.
        let [a, b, c, d, e, f] = self.matrix(page, 1.0);
        let det = a * d - b * c;
        let back = |x: f32, y: f32| ((d * (x - e) - c * (y - f)) / det, (a * (y - f) - b * (x - e)) / det);
        let (mut quads, mut all) = (Vec::new(), [f32::MAX, f32::MAX, f32::MIN, f32::MIN]);
        for r in rects {
            // In alto a sinistra, in alto a destra, in basso a sinistra, in basso a destra.
            for (x, y) in [(r[0], r[1]), (r[2], r[1]), (r[0], r[3]), (r[2], r[3])] {
                let (x, y) = back(x, y);
                all = [all[0].min(x), all[1].min(y), all[2].max(x), all[3].max(y)];
                quads.extend([x, y].map(|v| Obj::Num(v as f64)));
            }
        }
        let n = self.file.last() + 1;
        let name = |s: &str| Obj::Name(Rc::new(s.as_bytes().to_vec()));
        let arr = |v: Vec<Obj>| Obj::Arr(Rc::new(v));
        let entry = |k: &str, v: Obj| (k.as_bytes().to_vec(), v);
        let annot: Dict = alloc::vec![
            entry("Type", name("Annot")),
            entry("Subtype", name("Highlight")),
            entry("Rect", arr(all.iter().map(|&v| Obj::Num(v as f64)).collect())),
            entry("QuadPoints", arr(quads)),
            entry("C", arr([1.0, 0.86, 0.25].map(Obj::Num).into())),
            entry("F", Obj::Num(4.0)),
        ];
        let mut annots = self.file.key(&p.dict, "Annots").arr().to_vec();
        annots.push(Obj::Ref(n));
        let mut dict: Dict = p.dict.iter().filter(|e| e.0 != b"Annots").cloned().collect();
        dict.push(entry("Annots", arr(annots)));
        let body = |d: Dict| {
            let mut out = Vec::new();
            write::put(&mut out, &Obj::Dict(Rc::new(d)), 0);
            out
        };
        Some(write::update(&self.file, &[(p.num, body(dict)), (n, body(annot))]))
    }

    /// Larghezza e altezza della pagina in punti, già ruotata.
    pub fn size(&self, page: usize) -> (f32, f32) {
        let p = &self.pages[page.min(self.pages.len() - 1)];
        let (w, h) = ((p.media[2] - p.media[0]).clamp(1.0, 20_000.0), (p.media[3] - p.media[1]).clamp(1.0, 20_000.0));
        if p.rotate % 180 == 90 {
            (h, w)
        } else {
            (w, h)
        }
    }

    /// Da punti del PDF a pixel della pagina ingrandita `s` volte.
    fn matrix(&self, page: usize, s: f32) -> Matrix {
        let p = &self.pages[page];
        let [x0, y0, x1, y1] = p.media;
        match p.rotate {
            90 => [0.0, s, s, 0.0, -y0 * s, -x0 * s],
            180 => [-s, 0.0, 0.0, s, x1 * s, -y0 * s],
            270 => [0.0, -s, -s, 0.0, y1 * s, x1 * s],
            _ => [s, 0.0, 0.0, -s, -x0 * s, y1 * s],
        }
    }

    pub(crate) fn font(&self, o: &Obj) -> Rc<font::Font> {
        let n = if let Obj::Ref(n) = o { *n } else { 0 };
        if let Some(f) = self.fonts.borrow().get(&n).filter(|_| n != 0) {
            return f.clone();
        }
        let d = self.file.resolve(o).dict().cloned().unwrap_or_default();
        let f = Rc::new(font::Font::load(&self.file, &d));
        if n != 0 {
            let mut c = self.fonts.borrow_mut();
            // La memoria resta limitata anche coi documenti pieni di font.
            if c.len() > 64 {
                c.clear();
            }
            c.insert(n, f.clone());
        }
        f
    }

    /// Un oggetto in un livello opzionale spento.
    pub(crate) fn hidden(&self, d: &Dict) -> bool {
        matches!(get(d, "OC"), Obj::Ref(n) if self.off.contains(n))
    }

    /// Disegna il pezzo di pagina che parte da (`x`, `y`) pixel, largo `w` e alto `h`, con la
    /// pagina ingrandita `scale` volte. Restituisce i pixel (0x00RRGGBB) e le lettere che ci cadono.
    pub fn render(&self, page: usize, scale: f32, x: i32, y: i32, w: i32, h: i32) -> Page {
        self.disegna(page, scale, x, y, w, h, false)
    }

    /// Le lettere di tutta la pagina, coi riquadri in punti: per cercare e copiare.
    pub fn letters(&self, page: usize) -> (String, Vec<Char>) {
        let (w, h) = self.size(page);
        let p = self.disegna(page, 0.1, 0, 0, (w * 0.1) as i32 + 1, (h * 0.1) as i32 + 1, true);
        let mut c = p.chars;
        c.iter_mut().for_each(|c| c.r.iter_mut().for_each(|v| *v *= 10.0));
        (p.text, c)
    }

    fn disegna(&self, page: usize, scale: f32, x: i32, y: i32, w: i32, h: i32, solo_testo: bool) -> Page {
        let page = page.min(self.pages.len() - 1);
        let p = &self.pages[page];
        let mut r = Render::new(self, Canvas::new(w, h, 0xFFFF_FFFF));
        r.solo_testo = solo_testo;
        let ctm = then(&self.matrix(page, scale), &[1.0, 0.0, 0.0, 1.0, -x as f32, -y as f32]);
        let res = self.file.resolve(&p.res).dict().cloned().unwrap_or_default();
        let contents = self.file.key(&p.dict, "Contents");
        let mut data = Vec::new();
        match &contents {
            Obj::Arr(a) => a.iter().filter_map(|o| self.file.stream_data(o)).for_each(|d| {
                data.extend_from_slice(&d);
                data.push(b'\n');
            }),
            o => data = self.file.stream_data(o).unwrap_or_default(),
        }
        r.page(&data, &res, ctm);
        self.annotations(&mut r, p, ctm);
        r.canvas.px.iter_mut().for_each(|p| *p &= 0xFF_FFFF);
        Page { px: r.canvas.px, text: r.text, chars: r.chars }
    }

    /// Note, evidenziature e campi dei moduli: il loro aspetto sopra la pagina.
    fn annotations(&self, r: &mut Render, p: &PageRef, ctm: Matrix) {
        let f = &self.file;
        for a in f.key(&p.dict, "Annots").arr().iter().take(2000) {
            let Some(a) = f.resolve(a).dict().cloned() else { continue };
            let flags = f.key(&a, "F").int();
            let kind = f.key(&a, "Subtype");
            if flags & (2 | 32) != 0 || self.hidden(&a) || kind.name() == b"Popup" {
                continue;
            }
            let Some(rc) = rect(f, &f.key(&a, "Rect")) else { continue };
            let ap = f.key(&a, "AP");
            let mut n = ap.dict().map(|d| get(d, "N").clone()).unwrap_or_default();
            if let Obj::Dict(states) = f.resolve(&n) {
                n = get(&states, core::str::from_utf8(f.key(&a, "AS").name()).unwrap_or("Off")).clone();
            }
            let form = f.resolve(&n);
            if let Obj::Stream(d, ..) = &form {
                // Il riquadro della forma, trasformato dalla sua matrice, va su quello dell'annotazione.
                let bb = rect(f, &f.key(d, "BBox")).unwrap_or([0.0, 0.0, 1.0, 1.0]);
                let m = f.key(d, "Matrix");
                let m: Matrix = if m.arr().len() == 6 { core::array::from_fn(|i| m.arr()[i].num() as f32) } else { render::ID };
                let q = [(bb[0], bb[1]), (bb[2], bb[1]), (bb[2], bb[3]), (bb[0], bb[3])].map(|p| glyphs::apply(&m, p.0, p.1));
                let (x0, x1) = q.iter().fold((f32::MAX, f32::MIN), |a, p| (a.0.min(p.0), a.1.max(p.0)));
                let (y0, y1) = q.iter().fold((f32::MAX, f32::MIN), |a, p| (a.0.min(p.1), a.1.max(p.1)));
                let (sx, sy) = ((rc[2] - rc[0]) / (x1 - x0).max(1e-3), (rc[3] - rc[1]) / (y1 - y0).max(1e-3));
                let place = [sx, 0.0, 0.0, sy, rc[0] - x0 * sx, rc[1] - y0 * sy];
                r.form_at(&form, then(&place, &ctm));
            } else if matches!(kind.name(), b"Highlight" | b"Underline" | b"StrikeOut" | b"Squiggly") {
                let nums = |k: &str| -> Vec<f32> { f.key(&a, k).arr().iter().map(|o| o.num() as f32).collect() };
                render::markup(r, kind.name(), &nums("QuadPoints"), &nums("C"), &ctm);
            }
        }
    }

    /// La pagina di una destinazione (`[pagina /XYZ …]`, un nome, o un dizionario `/D`).
    fn dest(&self, o: &Obj) -> Option<usize> {
        let f = &self.file;
        let mut o = f.resolve(o);
        if let Obj::Name(n) | Obj::Str(n) = &o {
            let n = n.clone();
            let root = f.key(&f.trailer, "Root").dict().cloned()?;
            let old = f.key(&root, "Dests");
            o = match old.dict().and_then(|d| d.iter().find(|e| e.0 == *n)) {
                Some(e) => f.resolve(&e.1),
                None => {
                    let names = f.key(&root, "Names").dict().cloned()?;
                    self.named(&f.key(&names, "Dests"), &n, 0)?
                }
            };
        }
        if let Some(d) = o.dict() {
            o = f.key(d, "D");
        }
        match o.arr().first()? {
            Obj::Ref(n) => self.pages.iter().position(|p| p.num == *n),
            Obj::Num(k) => Some((*k as usize).min(self.pages.len() - 1)),
            _ => None,
        }
    }

    fn named(&self, node: &Obj, name: &[u8], depth: u8) -> Option<Obj> {
        let d = node.dict()?;
        let names = self.file.key(d, "Names");
        if let Some(p) = names.arr().chunks_exact(2).find(|p| p[0].str() == name) {
            return Some(self.file.resolve(&p[1]));
        }
        if depth > 16 {
            return None;
        }
        self.file.key(d, "Kids").arr().iter().find_map(|k| self.named(&self.file.resolve(k), name, depth + 1))
    }

    /// Il sommario (segnalibri del file), appiattito.
    pub fn outline(&self) -> Vec<Heading> {
        let f = &self.file;
        let mut out = Vec::new();
        let Some(root) = f.key(&f.trailer, "Root").dict().cloned() else { return out };
        let Some(top) = f.key(&root, "Outlines").dict().cloned() else { return out };
        let mut todo = alloc::vec![(get(&top, "First").clone(), 1u8)];
        let mut seen = 0;
        while let Some((o, level)) = todo.pop() {
            let Some(d) = f.resolve(&o).dict().cloned() else { continue };
            seen += 1;
            if seen > 2000 {
                break;
            }
            let action = f.key(&d, "A");
            let page = self.dest(get(&d, "Dest")).or_else(|| action.dict().and_then(|a| self.dest(get(a, "D"))));
            out.push(Heading { level, title: text_string(f.key(&d, "Title").str()), page: page.unwrap_or(0) });
            todo.push((get(&d, "Next").clone(), level));
            todo.push((get(&d, "First").clone(), level.saturating_add(1)));
        }
        out
    }

    /// I collegamenti della pagina: riquadro in punti dall'angolo in alto a sinistra, e dove porta.
    pub fn links(&self, page: usize) -> Vec<([f32; 4], Link)> {
        let f = &self.file;
        let m = self.matrix(page, 1.0);
        let annots = f.key(&self.pages[page].dict, "Annots");
        annots
            .arr()
            .iter()
            .take(2000)
            .filter_map(|a| {
                let a = f.resolve(a).dict().cloned()?;
                if f.key(&a, "Subtype").name() != b"Link" {
                    return None;
                }
                let rc = rect(f, &f.key(&a, "Rect"))?;
                let (p, q) = (glyphs::apply(&m, rc[0], rc[1]), glyphs::apply(&m, rc[2], rc[3]));
                let act = f.key(&a, "A");
                let link = match act.dict() {
                    Some(d) if f.key(d, "S").name() == b"URI" => Link::Web(text_string(f.key(d, "URI").str())),
                    Some(d) => Link::Page(self.dest(get(d, "D"))?),
                    None => Link::Page(self.dest(get(&a, "Dest"))?),
                };
                Some(([p.0.min(q.0), p.1.min(q.1), p.0.max(q.0), p.1.max(q.1)], link))
            })
            .collect()
    }
}

pub enum Link {
    Page(usize),
    Web(String),
}

pub struct Page {
    pub px: Vec<u32>,
    pub text: String,
    pub chars: Vec<Char>,
}
