//! Un font del PDF: dai codici di una stringa ai glifi (tracciato, avanzamento, lettera).
use crate::glyphs::{Cff, TrueType, Type1};
use crate::names;
use crate::obj::{Dict, File, Lex, Obj};
use alloc::collections::BTreeMap;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::RefCell;
use hdraw::raster::Seg;

macro_rules! lib {
    ($f:literal) => {
        include_bytes!(concat!("../../../fonts/Liberation/", $f, ".ttf")).as_slice()
    };
}
/// Al posto dei font non inclusi nel file: Liberation, con le stesse misure di Arial e Times.
static FALLBACK: [&[u8]; 8] =
    [lib!("Sans-Regular"), lib!("Sans-Bold"), lib!("Sans-Italic"), lib!("Sans-BoldItalic"), lib!("Serif-Regular"), lib!("Serif-Bold"), lib!("Serif-Italic"), lib!("Serif-BoldItalic")];

enum Program {
    TrueType(TrueType),
    Cff(Cff),
    Type1(Type1),
    /// Font non incluso: si disegna col sostituto e si allarga alla misura dichiarata.
    Fallback(TrueType),
    /// Ogni glifo è un flusso di disegno (lo fa l'interprete).
    Type3,
}

pub struct Font {
    program: Program,
    /// Codici a due byte (Type0).
    pub wide: bool,
    unicode: BTreeMap<u32, String>,
    /// Font semplici: nome (dalle differenze) e lettera di ogni codice.
    enc: Vec<(Vec<u8>, Option<char>)>,
    widths: BTreeMap<u32, f32>,
    default_w: f32,
    cid_to_gid: Vec<u8>,
    pub type3: Option<(Rc<Dict>, [f32; 6], Dict)>,
    mono: bool,
    cache: RefCell<BTreeMap<u32, Rc<Vec<Seg>>>>,
}

pub struct Glyph {
    pub code: u32,
    /// Avanzamento in unità di testo.
    pub w: f32,
    pub text: String,
}

/// CMap `ToUnicode`: bfchar e bfrange.
fn to_unicode(d: &[u8]) -> BTreeMap<u32, String> {
    let code = |s: &[u8]| s.iter().fold(0u32, |a, &b| a << 8 | b as u32);
    let utf16 = |s: &[u8]| -> String {
        if s.len() == 1 {
            return String::from(s[0] as char);
        }
        char::decode_utf16(s.chunks(2).map(|c| u16::from_be_bytes([c[0], *c.get(1).unwrap_or(&0)]))).map(|c| c.unwrap_or('\u{FFFD}')).collect()
    };
    let mut m = BTreeMap::new();
    let mut l = Lex::new(d);
    let mut st: Vec<Obj> = Vec::new();
    while let Some(o) = l.obj() {
        match o {
            Obj::Op(w) => {
                if w.as_slice() == b"endbfchar" {
                    for p in st.chunks_exact(2) {
                        m.insert(code(p[0].str()), utf16(p[1].str()));
                    }
                } else if w.as_slice() == b"endbfrange" {
                    for p in st.chunks_exact(3) {
                        let (a, b) = (code(p[0].str()), code(p[1].str()));
                        for k in 0..=b.saturating_sub(a).min(0xFFFF) {
                            let s = match &p[2] {
                                Obj::Arr(v) => v.get(k as usize).map(|o| utf16(o.str())),
                                o => {
                                    let mut s = utf16(o.str());
                                    s.pop().and_then(|c| char::from_u32(c as u32 + k)).map(|c| {
                                        s.push(c);
                                        s
                                    })
                                }
                            };
                            if let Some(s) = s {
                                m.insert(a + k, s);
                            }
                        }
                    }
                }
                st.clear();
            }
            o => st.push(o),
        }
    }
    m
}

impl Font {
    pub fn load(f: &File, d: &Dict) -> Font {
        let sub = f.key(d, "Subtype");
        let mut font = Font {
            program: Program::Type3,
            wide: false,
            unicode: BTreeMap::new(),
            enc: Vec::new(),
            widths: BTreeMap::new(),
            default_w: 0.0,
            cid_to_gid: Vec::new(),
            type3: None,
            mono: false,
            cache: Default::default(),
        };
        if let Some(u) = f.stream_data(crate::obj::get(d, "ToUnicode")) {
            font.unicode = to_unicode(&u);
        }
        let mut desc = f.key(d, "FontDescriptor");
        let mut base = f.key(d, "BaseFont").name().to_vec();
        if sub.name() == b"Type0" {
            font.wide = true;
            let kid = f.key(d, "DescendantFonts").arr().first().map(|o| f.resolve(o)).unwrap_or_default();
            let kid = kid.dict().cloned().unwrap_or_default();
            desc = f.key(&kid, "FontDescriptor");
            base = f.key(&kid, "BaseFont").name().to_vec();
            font.default_w = match f.key(&kid, "DW") {
                Obj::Null => 1.0,
                o => o.num() as f32 / 1000.0,
            };
            let w = f.key(&kid, "W");
            let w: Vec<Obj> = w.arr().iter().map(|o| f.resolve(o)).collect();
            let mut i = 0;
            while i + 1 < w.len() {
                let first = w[i].int() as u32;
                if let Obj::Arr(a) = &w[i + 1] {
                    for (k, v) in a.iter().enumerate() {
                        font.widths.insert(first + k as u32, v.num() as f32 / 1000.0);
                    }
                    i += 2;
                } else {
                    let last = (w[i + 1].int() as u32).min(first + 65535);
                    let v = w.get(i + 2).map_or(0.0, |o| o.num() as f32 / 1000.0);
                    (first..=last).for_each(|c| _ = font.widths.insert(c, v));
                    i += 3;
                }
            }
            font.cid_to_gid = f.stream_data(crate::obj::get(&kid, "CIDToGIDMap")).unwrap_or_default();
        } else {
            let first = f.key(d, "FirstChar").int() as u32;
            let scale = if sub.name() == b"Type3" { 1.0 } else { 0.001 };
            for (k, w) in f.key(d, "Widths").arr().iter().enumerate() {
                font.widths.insert(first + k as u32, f.resolve(w).num() as f32 * scale);
            }
        }
        let desc = desc.dict().cloned().unwrap_or_default();
        let flags = f.key(&desc, "Flags").int();
        if font.default_w == 0.0 {
            font.default_w = f.key(&desc, "MissingWidth").num() as f32 / 1000.0;
        }
        // I Courier dei quattordici standard non dichiarano larghezze.
        font.mono = flags & 1 != 0 || base.windows(7).any(|w| w == b"Courier");
        if font.default_w == 0.0 && font.widths.is_empty() && font.mono {
            font.default_w = 0.6;
        }
        // Il programma incluso, se c'è e si legge.
        let program = if sub.name() == b"Type3" {
            None
        } else if let Some(v) = f.stream_data(crate::obj::get(&desc, "FontFile2")) {
            TrueType::parse(v).map(Program::TrueType)
        } else if let Some(v) = f.stream_data(crate::obj::get(&desc, "FontFile3")) {
            if v.starts_with(&[0, 1, 0, 0]) {
                TrueType::parse(v).map(Program::TrueType)
            } else {
                Cff::parse(v).map(Program::Cff)
            }
        } else {
            f.stream_data(crate::obj::get(&desc, "FontFile")).and_then(|v| Type1::parse(&v)).map(Program::Type1)
        };
        font.program = match program {
            _ if sub.name() == b"Type3" => Program::Type3,
            Some(p) => p,
            None => {
                let low = base.to_ascii_lowercase();
                let has = |s: &str| low.windows(s.len()).any(|w| w == s.as_bytes());
                let serif = !has("arial") && !has("helvetica") && !has("sans") && (flags & 2 != 0 || has("times") || has("roman") || has("georgia") || has("serif"));
                let bold = has("bold") || f.key(&desc, "StemV").num() > 120.0;
                let italic = has("italic") || has("oblique") || flags & 64 != 0;
                let k = serif as usize * 4 + bold as usize + italic as usize * 2;
                match TrueType::parse(FALLBACK[k].to_vec()) {
                    Some(t) => Program::Fallback(t),
                    None => Program::Type3,
                }
            }
        };
        if !font.wide {
            let e = f.key(d, "Encoding");
            let (mut bname, diffs) = match &e {
                Obj::Name(n) => (n.to_vec(), Obj::Null),
                Obj::Dict(e) => (f.key(e, "BaseEncoding").name().to_vec(), f.key(e, "Differences")),
                _ => (Vec::new(), Obj::Null),
            };
            // Senza codifica dichiarata: quella del programma, o la standard per chi non è simbolico.
            if bname.is_empty() {
                let embedded = matches!(font.program, Program::Type1(_) | Program::Cff(_));
                if matches!(font.program, Program::TrueType(_)) && flags & 4 == 0 {
                    bname = b"WinAnsiEncoding".to_vec();
                } else if !embedded && flags & 4 == 0 {
                    bname = b"StandardEncoding".to_vec();
                }
            }
            font.enc = (0..=255u8)
                .map(|c| {
                    let ch = if bname.is_empty() { None } else { names::encoded(&bname, c) };
                    let mut n = Vec::new();
                    if let Program::Type1(t) = &font.program {
                        if bname.is_empty() {
                            n = t.encoding.get(&c).cloned().unwrap_or_else(|| names::encoded(b"StandardEncoding", c).and_then(names::name).unwrap_or("").into());
                        }
                    }
                    (n, ch)
                })
                .collect();
            let mut code = 0usize;
            for o in diffs.arr() {
                match o {
                    Obj::Num(n) => code = *n as usize,
                    Obj::Name(n) => {
                        if code < 256 {
                            font.enc[code] = (n.to_vec(), names::unicode(n));
                        }
                        code += 1;
                    }
                    _ => {}
                }
            }
        }
        if sub.name() == b"Type3" {
            let m = f.key(d, "FontMatrix");
            let m: [f32; 6] = core::array::from_fn(|i| m.arr().get(i).map_or(0.0, |o| o.num() as f32));
            let procs = f.key(d, "CharProcs").dict().cloned().unwrap_or_default();
            let res = f.key(d, "Resources").dict().map(|d| (**d).clone()).unwrap_or_default();
            // Le larghezze sono in unità del glifo.
            font.widths.values_mut().for_each(|w| *w *= m[0]);
            font.type3 = Some((procs, m, res));
        }
        font
    }

    /// Spezza una stringa nei suoi glifi.
    pub fn glyphs(&self, s: &[u8]) -> Vec<Glyph> {
        let step = if self.wide { 2 } else { 1 };
        s.chunks(step)
            .map(|c| {
                let code = c.iter().fold(0u32, |a, &b| a << 8 | b as u32);
                let w = self.widths.get(&code).copied().unwrap_or_else(|| match &self.program {
                    Program::Fallback(t) if !self.wide && self.default_w == 0.0 => t.advance(t.gid(self.char_of(code), code)),
                    _ => self.default_w,
                });
                let text = self.unicode.get(&code).cloned().unwrap_or_else(|| self.char_of(code).map_or_else(String::new, String::from));
                Glyph { code, w, text }
            })
            .collect()
    }

    fn char_of(&self, code: u32) -> Option<char> {
        if let Some(s) = self.unicode.get(&code) {
            return s.chars().next();
        }
        self.enc.get(code as usize).and_then(|e| e.1)
    }

    /// Il nome di un codice per i font a nomi.
    fn name_of(&self, code: u32) -> Vec<u8> {
        match self.enc.get(code as usize) {
            Some((n, _)) if !n.is_empty() => n.clone(),
            Some((_, Some(c))) => names::name(*c).unwrap_or("").into(),
            _ => Vec::new(),
        }
    }

    pub fn type3_proc(&self, code: u32) -> Option<Obj> {
        let (procs, ..) = self.type3.as_ref()?;
        let n = self.enc.get(code as usize)?;
        procs.iter().find(|e| e.0 == n.0).map(|e| e.1.clone())
    }

    /// Il tracciato del glifo, con la linea di base in y = 0 e la y verso l'alto. `true` in uscita
    /// se va allargato (o stretto) alla larghezza `w`.
    pub fn outline(&self, code: u32, w: f32) -> Rc<Vec<Seg>> {
        if let Some(o) = self.cache.borrow().get(&code) {
            return o.clone();
        }
        let mut out = Vec::new();
        match &self.program {
            Program::TrueType(t) => {
                let cid = self.wide.then(|| match self.cid_to_gid.get(2 * code as usize..2 * code as usize + 2) {
                    Some(m) => u16::from_be_bytes([m[0], m[1]]) as u32,
                    None => code,
                });
                let gid = cid.unwrap_or_else(|| match t.gid(self.enc.get(code as usize).and_then(|e| e.1), code) {
                    0 => code,
                    g => g,
                });
                t.outline(gid, &mut out);
            }
            Program::Cff(c) => {
                let gid = if self.wide {
                    c.gid_of_cid(code)
                } else {
                    let n = self.name_of(code);
                    match (!n.is_empty()).then(|| c.gid_of_name(&n)).filter(|&g| g != 0) {
                        Some(g) => g,
                        None => c.gid_of_code(code),
                    }
                };
                c.outline(gid, &mut out);
            }
            Program::Type1(t) => t.outline(&self.name_of(code), &mut out),
            Program::Fallback(t) => {
                let gid = t.gid(self.char_of(code), code);
                t.outline(gid, &mut out);
                let own = t.advance(gid);
                if own > 0.0 && w > 0.0 {
                    // Passo fisso (Courier): la lettera sta in mezzo alla casella, non si tira.
                    let shift = if self.mono { (w - own) / 2.0 } else { 0.0 };
                    let k = if self.mono { (w / own).min(1.0) } else { w / own };
                    for s in &mut out {
                        match s {
                            Seg::M(x, _) | Seg::L(x, _) => *x = *x * k + shift.max(0.0),
                            Seg::Q(a, _, x, _) => (*a = *a * k + shift.max(0.0), *x = *x * k + shift.max(0.0)).1,
                            Seg::C(a, _, b, _, x, _) => (*a = *a * k + shift.max(0.0), *b = *b * k + shift.max(0.0), *x = *x * k + shift.max(0.0)).2,
                            Seg::Z => {}
                        }
                    }
                }
            }
            Program::Type3 => {}
        }
        let out = Rc::new(out);
        self.cache.borrow_mut().insert(code, out.clone());
        out
    }
}
