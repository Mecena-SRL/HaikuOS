//! Scrivere sopra un PDF: evidenziature, testo, firma a tratti e moduli. Ogni modifica è un pezzo da
//! aggiungere in coda al file (`write::update`); `None` se il file è protetto (la coda andrebbe cifrata) o
//! la pagina non si può riscrivere. I riquadri sono in punti dello schermo, dall'alto, come le lettere.

use crate::obj::{get, Dict, Obj};
use crate::{rect, text_string, write, Doc};
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Text,
    /// Casella da spuntare o bottone di scelta, e se è acceso.
    Check(bool),
    /// Menu a tendina o elenco (`Field::options`).
    Choice,
}

/// Un campo di modulo che si vede nella pagina.
#[derive(Clone, Debug)]
pub struct Field {
    pub r: [f32; 4],
    pub kind: Kind,
    pub value: String,
    /// Il numero del riquadro (`set_field`).
    pub id: u32,
    /// Le voci di una scelta: valore da scrivere (`set_field`) e testo che si vede.
    pub options: Vec<(String, String)>,
}

/// Un riquadro del PDF in punti dello schermo.
fn shown(m: &[f32; 6], r: [f32; 4]) -> [f32; 4] {
    let at = |x: f32, y: f32| (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]);
    let (a, b) = (at(r[0], r[1]), at(r[2], r[3]));
    [a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1)]
}

fn name(s: &[u8]) -> Obj {
    Obj::Name(Rc::new(s.to_vec()))
}

fn nums(v: &[f32]) -> Obj {
    Obj::Arr(Rc::new(v.iter().map(|&v| Obj::Num(v as f64)).collect()))
}

fn set(d: &mut Dict, k: &str, v: Obj) {
    d.retain(|e| e.0 != k.as_bytes());
    d.push((k.as_bytes().to_vec(), v));
}

fn body(d: Dict) -> Vec<u8> {
    let mut out = Vec::new();
    write::put(&mut out, &Obj::Dict(Rc::new(d)), 0);
    out
}

/// Il testo di un campo o di una nota: ASCII com'è, il resto in UTF-16.
fn string(s: &str) -> Obj {
    Obj::Str(Rc::new(if s.is_ascii() { s.as_bytes().to_vec() } else { [0xFE, 0xFF].into_iter().chain(s.encode_utf16().flat_map(u16::to_be_bytes)).collect() }))
}

/// Il testo da disegnare con Helvetica (WinAnsi), fra parentesi.
fn literal(out: &mut String, s: &str) {
    out.push('(');
    for c in s.chars() {
        let b = match c {
            '€' => 0x80,
            '‘' => 0x91,
            '’' => 0x92,
            '“' => 0x93,
            '”' => 0x94,
            '–' => 0x96,
            c if (' '..='~').contains(&c) || ('\u{A0}'..='\u{FF}').contains(&c) => c as u32 as u8,
            _ => b'?',
        };
        if b"()\\".contains(&b) {
            out.push('\\');
        }
        if (32..127).contains(&b) {
            out.push(b as char);
        } else {
            let _ = write!(out, "\\{b:03o}");
        }
    }
    out.push(')');
}

/// Le righe di testo `s` in un riquadro alto `h`, grandi `size`.
fn lines(s: &str, size: f32, h: f32) -> String {
    let mut c = String::from("BT /Helv ");
    let many = s.contains('\n');
    let y = if many { h - size } else { (h - size) / 2.0 + size * 0.22 };
    let _ = write!(c, "{size} Tf 0.05 0.1 0.25 rg {} TL 2 {y} Td", size * 1.15);
    for (i, l) in s.split('\n').enumerate() {
        c.push_str(if i > 0 { " T* " } else { " " });
        literal(&mut c, l.trim_end_matches('\r'));
        c.push_str(" Tj");
    }
    c.push_str(" ET");
    c
}

impl Doc {
    pub fn writable(&self) -> bool {
        self.file.crypt.is_none()
    }

    /// Da punti dello schermo a punti del PDF: l'inversa di `matrix`.
    fn back(&self, page: usize) -> impl Fn(f32, f32) -> (f32, f32) {
        let [a, b, c, d, e, f] = self.matrix(page, 1.0);
        let det = a * d - b * c;
        move |x, y| ((d * (x - e) - c * (y - f)) / det, (a * (y - f) - b * (x - e)) / det)
    }

    /// Il riquadro dello schermo `r` nello spazio del PDF.
    fn placed(&self, page: usize, r: [f32; 4]) -> [f32; 4] {
        let back = self.back(page);
        let (a, b) = (back(r[0], r[1]), back(r[2], r[3]));
        [a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1)]
    }

    /// Il disegno di un'annotazione larga `w` e alta `h` come si vede, scritto in `content` (y in su): sulle
    /// pagine ruotate si gira con la sua matrice.
    fn appearance(&self, page: usize, w: f32, h: f32, content: &str) -> Vec<u8> {
        let m = match self.pages[page].rotate {
            90 => [0.0, 1.0, -1.0, 0.0],
            180 => [-1.0, 0.0, 0.0, -1.0],
            270 => [0.0, -1.0, 1.0, 0.0],
            _ => [1.0, 0.0, 0.0, 1.0],
        };
        let mut out = Vec::new();
        let _ = write!(
            write::W(&mut out),
            "<</Type/XObject/Subtype/Form/BBox[0 0 {w} {h}]/Matrix[{} {} {} {} 0 0]/Resources<</Font<</Helv<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>>>>>/Length {}>>\nstream\n{content}\nendstream",
            m[0],
            m[1],
            m[2],
            m[3],
            content.len()
        );
        out
    }

    /// La pagina con l'annotazione `annot` in più, e il suo disegno se ne ha uno.
    fn annotate(&self, page: usize, mut annot: Dict, look: Option<Vec<u8>>) -> Option<Vec<u8>> {
        let p = self.pages.get(page).filter(|p| p.num != 0 && self.writable())?;
        let n = self.file.last() + 1;
        let mut annots = self.file.key(&p.dict, "Annots").arr().to_vec();
        annots.push(Obj::Ref(n));
        let mut dict = (*p.dict).clone();
        set(&mut dict, "Annots", Obj::Arr(Rc::new(annots)));
        set(&mut annot, "Type", name(b"Annot"));
        set(&mut annot, "F", Obj::Num(4.0));
        if look.is_some() {
            set(&mut annot, "AP", Obj::Dict(Rc::new(alloc::vec![(b"N".to_vec(), Obj::Ref(n + 1))])));
        }
        let mut objs = alloc::vec![(p.num, body(dict)), (n, body(annot))];
        objs.extend(look.map(|l| (n + 1, l)));
        Some(write::update(&self.file, &objs))
    }

    /// Evidenzia i riquadri (uno per riga di testo).
    pub fn highlight(&self, page: usize, rects: &[[f32; 4]]) -> Option<Vec<u8>> {
        if rects.is_empty() || page >= self.pages.len() {
            return None;
        }
        let back = self.back(page);
        let (mut quads, mut all) = (Vec::new(), [f32::MAX, f32::MAX, f32::MIN, f32::MIN]);
        for r in rects {
            // In alto a sinistra, in alto a destra, in basso a sinistra, in basso a destra.
            for (x, y) in [(r[0], r[1]), (r[2], r[1]), (r[0], r[3]), (r[2], r[3])] {
                let (x, y) = back(x, y);
                all = [all[0].min(x), all[1].min(y), all[2].max(x), all[3].max(y)];
                quads.extend([x, y]);
            }
        }
        let mut a = Dict::new();
        set(&mut a, "Subtype", name(b"Highlight"));
        set(&mut a, "Rect", nums(&all));
        set(&mut a, "QuadPoints", nums(&quads));
        set(&mut a, "C", nums(&[1.0, 0.86, 0.25]));
        self.annotate(page, a, None)
    }

    /// Scrive `text` sulla pagina con l'angolo in alto a sinistra in `at`, grande `size` punti.
    pub fn add_text(&self, page: usize, at: (f32, f32), text: &str, size: f32) -> Option<Vec<u8>> {
        if text.is_empty() || page >= self.pages.len() {
            return None;
        }
        let w = text.split('\n').map(|l| l.chars().count()).max().unwrap_or(1) as f32 * size * 0.6 + 6.0;
        let h = text.split('\n').count() as f32 * size * 1.15 + size * 0.2;
        let mut a = Dict::new();
        set(&mut a, "Subtype", name(b"FreeText"));
        set(&mut a, "Rect", nums(&self.placed(page, [at.0, at.1, at.0 + w, at.1 + h])));
        set(&mut a, "Contents", string(text));
        set(&mut a, "DA", Obj::Str(Rc::new(alloc::format!("/Helv {size} Tf 0.05 0.1 0.25 rg").into_bytes())));
        self.annotate(page, a, Some(self.appearance(page, w, h, &lines(text, size, h))))
    }

    /// Tratti a mano (la firma): punti in [0, 1] dentro il riquadro `r`.
    pub fn add_ink(&self, page: usize, r: [f32; 4], strokes: &[Vec<(f32, f32)>]) -> Option<Vec<u8>> {
        if strokes.is_empty() || page >= self.pages.len() {
            return None;
        }
        let (w, h) = (r[2] - r[0], r[3] - r[1]);
        let back = self.back(page);
        let mut c = String::from("0.05 0.1 0.35 RG 1.4 w 1 J 1 j");
        let mut lists = Vec::new();
        for s in strokes {
            let mut list = Vec::new();
            for (i, &(x, y)) in s.iter().enumerate() {
                let _ = write!(c, " {:.1} {:.1} {}", x * w, (1.0 - y) * h, if i == 0 { "m" } else { "l" });
                // Un punto solo lascia comunque il segno.
                if s.len() == 1 {
                    let _ = write!(c, " {:.1} {:.1} l", x * w, (1.0 - y) * h);
                }
                let (px, py) = back(r[0] + x * w, r[1] + y * h);
                list.extend([px, py]);
            }
            c.push_str(" S");
            lists.push(nums(&list));
        }
        let mut a = Dict::new();
        set(&mut a, "Subtype", name(b"Ink"));
        set(&mut a, "Rect", nums(&self.placed(page, r)));
        set(&mut a, "InkList", Obj::Arr(Rc::new(lists)));
        set(&mut a, "C", nums(&[0.05, 0.1, 0.35]));
        self.annotate(page, a, Some(self.appearance(page, w, h, &c)))
    }

    /// Il dizionario `k` del riquadro, o quello di un antenato (i campi ereditano).
    fn inherited(&self, d: &Dict, k: &str) -> Obj {
        let mut d = d.clone();
        for _ in 0..16 {
            if !matches!(get(&d, k), Obj::Null) {
                return self.file.key(&d, k);
            }
            let Some(p) = self.file.key(&d, "Parent").dict().cloned() else { break };
            d = (*p).clone();
        }
        Obj::Null
    }

    /// Le voci di `Opt`: un testo, o la coppia [valore, testo].
    fn options(&self, a: &Dict) -> Vec<(String, String)> {
        let read = |o: &Obj| text_string(self.file.resolve(o).str());
        let pair = |o: &Obj| match self.file.resolve(o) {
            Obj::Arr(v) if v.len() == 2 => (read(&v[0]), read(&v[1])),
            o => (read(&o), read(&o)),
        };
        self.inherited(a, "Opt").arr().iter().take(500).map(pair).collect()
    }

    /// Quel che si è aggiunto sopra la pagina (evidenziature, testo, firma, note): riquadro e numero.
    pub fn marks(&self, page: usize) -> Vec<([f32; 4], u32)> {
        let f = &self.file;
        let Some(p) = self.pages.get(page).filter(|p| p.num != 0 && self.writable()) else { return Vec::new() };
        let m = self.matrix(page, 1.0);
        let annots = f.key(&p.dict, "Annots");
        annots.arr().iter().take(2000).filter_map(|o| {
            let &Obj::Ref(id) = o else { return None };
            let a = f.resolve(o).dict().cloned()?;
            let sub = f.key(&a, "Subtype");
            if !matches!(sub.name(), b"Highlight" | b"Underline" | b"StrikeOut" | b"Squiggly" | b"FreeText" | b"Ink" | b"Stamp" | b"Text") {
                return None;
            }
            Some((shown(&m, rect(f, &f.key(&a, "Rect"))?), id))
        }).collect()
    }

    /// Toglie dalla pagina l'annotazione `id` (col suo fumetto). Torna il file intero riscritto: quel che si
    /// toglie, e le versioni di prima, non restano dentro.
    pub fn remove(&self, page: usize, id: u32) -> Option<Vec<u8>> {
        let p = self.pages.get(page).filter(|p| p.num != 0 && self.writable())?;
        let gone = |o: &Obj| matches!(o, Obj::Ref(n) if *n == id) || self.file.resolve(o).dict().is_some_and(|a| matches!(get(a, "Parent"), Obj::Ref(n) if *n == id));
        let annots = self.file.key(&p.dict, "Annots").arr().iter().filter(|o| !gone(o)).cloned().collect();
        let mut dict = (*p.dict).clone();
        set(&mut dict, "Annots", Obj::Arr(Rc::new(annots)));
        let mut data = self.file.data.clone();
        data.extend(write::update(&self.file, &[(p.num, body(dict))]));
        crate::pages::clean(&Doc::open(data, "").ok()?, false, None)
    }

    /// Il file con le foto ricompresse, per mandarlo: `None` se non si può o non c'è niente da stringere.
    pub fn shrink(&self) -> Option<Vec<u8>> {
        let out = crate::pages::clean(self, true, None)?;
        (out.len() < self.file.data.len() * 9 / 10).then_some(out)
    }

    /// Il file cifrato con AES-256: per aprirlo servirà `password`; `seed` sono 32 byte casuali. `None` se
    /// è già protetto.
    pub fn protect(&self, password: &str, seed: [u8; 32]) -> Option<Vec<u8>> {
        crate::pages::clean(self, false, Some((password.as_bytes(), seed)))
    }

    /// I campi di testo e le caselle della pagina (vuoto se il file non si può scrivere).
    pub fn fields(&self, page: usize) -> Vec<Field> {
        let f = &self.file;
        let Some(p) = self.pages.get(page).filter(|_| self.writable()) else { return Vec::new() };
        let m = self.matrix(page, 1.0);
        let mut out = Vec::new();
        for o in f.key(&p.dict, "Annots").arr().iter().take(2000) {
            let &Obj::Ref(id) = o else { continue };
            let Some(a) = f.resolve(o).dict().cloned() else { continue };
            let (flags, ff) = (f.key(&a, "F").int(), self.inherited(&a, "Ff").int());
            // Non nascosti né di sola lettura.
            if f.key(&a, "Subtype").name() != b"Widget" || flags & (2 | 32) != 0 || ff & 1 != 0 {
                continue;
            }
            let Some(rc) = rect(f, &f.key(&a, "Rect")) else { continue };
            let v = self.inherited(&a, "V");
            let (kind, value) = match self.inherited(&a, "FT").name() {
                b"Tx" => (Kind::Text, text_string(v.str())),
                // Non i pulsanti che fanno qualcosa (inviare, azzerare).
                b"Btn" if ff & (1 << 16) == 0 => {
                    let state = f.key(&a, "AS");
                    (Kind::Check(!matches!(state.name(), b"" | b"Off")), String::new())
                }
                b"Ch" => {
                    // Con la scelta multipla vale la prima.
                    let v = v.arr().first().map(|o| f.resolve(o)).unwrap_or(v);
                    (Kind::Choice, text_string(v.str()))
                }
                _ => continue,
            };
            let options = if kind == Kind::Choice { self.options(&a) } else { Vec::new() };
            out.push(Field { r: shown(&m, rc), kind, value, id, options });
        }
        out
    }

    /// Riempie il campo di testo `id` con `value`, o inverte la casella (`value` non conta).
    pub fn set_field(&self, page: usize, id: u32, value: &str) -> Option<Vec<u8>> {
        let f = &self.file;
        let mut w = (*f.get(id).dict().cloned().filter(|_| self.writable() && page < self.pages.len())?).clone();
        // Il valore sta nel campo: il riquadro stesso, o il padre che ha il nome del tipo.
        let parent = match get(&w, "Parent") {
            &Obj::Ref(n) if matches!(get(&w, "FT"), Obj::Null) => Some(n),
            _ => None,
        };
        let mut field = parent.and_then(|n| f.get(n).dict().map(|d| (**d).clone()));
        let mut objs = Vec::new();
        if self.inherited(&w, "FT").name() == b"Btn" {
            // Lo stato acceso è la voce di `AP/N` che non è «Off».
            let on = |d: &Dict| f.key(d, "AP").dict().and_then(|ap| f.key(ap, "N").dict().cloned()).and_then(|n| n.iter().find(|e| e.0 != b"Off").map(|e| e.0.clone()));
            let state = if matches!(f.key(&w, "AS").name(), b"" | b"Off") { on(&w).unwrap_or_else(|| b"Yes".to_vec()) } else { b"Off".to_vec() };
            set(&mut w, "AS", name(&state));
            if let Some(p) = &mut field {
                set(p, "V", name(&state));
                // Gli altri bottoni dello stesso gruppo si spengono.
                for k in f.key(p, "Kids").arr().iter().take(100) {
                    let &Obj::Ref(n) = k else { continue };
                    let Some(mut d) = f.resolve(k).dict().map(|d| (**d).clone()).filter(|_| n != id) else { continue };
                    set(&mut d, "AS", name(b"Off"));
                    objs.push((n, body(d)));
                }
            } else {
                set(&mut w, "V", name(&state));
            }
        } else {
            let rc = rect(f, &f.key(&w, "Rect"))?;
            let (mut width, mut h) = (rc[2] - rc[0], rc[3] - rc[1]);
            if self.pages[page].rotate % 180 == 90 {
                (width, h) = (h, width);
            }
            // La grandezza chiesta dal modulo, o quella che sta nel riquadro.
            let da = self.inherited(&w, "DA");
            let asked = core::str::from_utf8(da.str()).ok().and_then(|s| s.split_whitespace().rev().skip_while(|&t| t != "Tf").nth(1)?.parse::<f32>().ok()).unwrap_or(0.0);
            let fit = (h * 0.66).min(12.0).min(if value.is_empty() { 12.0 } else { (width - 4.0) / (value.chars().count() as f32 * 0.52) }).max(4.0);
            let size = if asked > 0.0 { asked.min(h) } else { fit };
            let n = f.last() + 1;
            // Di una scelta si scrive il valore e si disegna il testo.
            let choice = self.inherited(&w, "FT").name() == b"Ch";
            let label = choice.then(|| self.options(&w).into_iter().find(|o| o.0 == value)).flatten().map(|o| o.1);
            let target = field.as_mut().unwrap_or(&mut w);
            set(target, "V", string(value));
            target.retain(|e| !(choice && e.0 == b"I"));
            let value = label.as_deref().unwrap_or(value);
            set(&mut w, "AP", Obj::Dict(Rc::new(alloc::vec![(b"N".to_vec(), Obj::Ref(n))])));
            let c = alloc::format!("/Tx BMC q 1 1 {} {} re W n {} Q EMC", width - 2.0, h - 2.0, lines(value, size, h));
            objs.push((n, self.appearance(page, width, h, &c)));
        }
        objs.push((id, body(w)));
        objs.extend(parent.zip(field).map(|(n, d)| (n, body(d))));
        Some(write::update(f, &objs))
    }
}
