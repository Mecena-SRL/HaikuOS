//! Oggetti del PDF. Niente tabella xref: si scorre il file una volta sola e l'ultima definizione
//! vince (così valgono anche gli aggiornamenti in coda e i file con la tabella rotta).
use crate::crypt::Crypt;
use crate::filter;
use alloc::collections::BTreeMap;
use alloc::rc::Rc;
use alloc::vec::Vec;
use core::cell::RefCell;

#[derive(Clone, Debug, Default)]
pub enum Obj {
    #[default]
    Null,
    Bool(bool),
    Num(f64),
    Str(Rc<Vec<u8>>),
    Name(Rc<Vec<u8>>),
    Arr(Rc<Vec<Obj>>),
    Dict(Rc<Dict>),
    /// Dizionario, inizio e lunghezza dei dati nel file, numero dell'oggetto.
    Stream(Rc<Dict>, usize, usize, u32),
    Ref(u32),
    /// Un operatore (solo nei flussi di contenuto).
    Op(Rc<Vec<u8>>),
}

pub type Dict = Vec<(Vec<u8>, Obj)>;

pub fn get<'a>(d: &'a Dict, k: &str) -> &'a Obj {
    d.iter().rev().find(|e| e.0 == k.as_bytes()).map_or(&Obj::Null, |e| &e.1)
}

impl Obj {
    pub fn num(&self) -> f64 {
        match self {
            Obj::Num(n) => *n,
            Obj::Bool(b) => *b as u8 as f64,
            _ => 0.0,
        }
    }
    pub fn int(&self) -> i64 {
        self.num() as i64
    }
    pub fn name(&self) -> &[u8] {
        match self {
            Obj::Name(n) => n,
            _ => b"",
        }
    }
    pub fn str(&self) -> &[u8] {
        match self {
            Obj::Str(s) => s,
            _ => b"",
        }
    }
    pub fn arr(&self) -> &[Obj] {
        match self {
            Obj::Arr(a) => a,
            _ => &[],
        }
    }
    pub fn dict(&self) -> Option<&Rc<Dict>> {
        match self {
            Obj::Dict(d) | Obj::Stream(d, ..) => Some(d),
            _ => None,
        }
    }
}

pub fn white(c: u8) -> bool {
    matches!(c, 0 | 9 | 10 | 12 | 13 | 32)
}
pub fn delim(c: u8) -> bool {
    white(c) || matches!(c, b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%')
}

/// Lettore di oggetti: per il file e per i flussi di contenuto.
pub struct Lex<'a> {
    pub d: &'a [u8],
    pub i: usize,
}

impl<'a> Lex<'a> {
    pub fn new(d: &'a [u8]) -> Self {
        Lex { d, i: 0 }
    }
    pub fn skip(&mut self) {
        while let Some(&c) = self.d.get(self.i) {
            if c == b'%' {
                while self.d.get(self.i).is_some_and(|&c| c != 10 && c != 13) {
                    self.i += 1;
                }
            } else if white(c) {
                self.i += 1;
            } else {
                break;
            }
        }
    }
    fn word(&mut self) -> &'a [u8] {
        let s = self.i;
        while self.d.get(self.i).is_some_and(|&c| !delim(c)) {
            self.i += 1;
        }
        &self.d[s..self.i]
    }
    /// Il prossimo oggetto o operatore; `None` alla fine.
    pub fn obj(&mut self) -> Option<Obj> {
        self.val(0)
    }
    fn val(&mut self, depth: u8) -> Option<Obj> {
        self.skip();
        let c = *self.d.get(self.i)?;
        self.i += 1;
        Some(match c {
            b'/' => {
                let w = self.word();
                let mut n = Vec::with_capacity(w.len());
                let mut k = 0;
                while k < w.len() {
                    match (w[k], w.get(k + 1).and_then(|&c| hex(c)), w.get(k + 2).and_then(|&c| hex(c))) {
                        (b'#', Some(a), Some(b)) => (n.push(a * 16 + b), k += 3),
                        (c, ..) => (n.push(c), k += 1),
                    };
                }
                Obj::Name(Rc::new(n))
            }
            b'(' => Obj::Str(Rc::new(self.literal())),
            b'<' if self.d.get(self.i) == Some(&b'<') => {
                self.i += 1;
                let mut d = Dict::new();
                loop {
                    self.skip();
                    if self.d.get(self.i..).is_none_or(|r| r.starts_with(b">>") || r.is_empty()) {
                        self.i += 2;
                        break;
                    }
                    let k = self.val(depth + 1)?;
                    if let Obj::Name(k) = k {
                        self.skip();
                        if !self.d.get(self.i..).is_some_and(|r| r.starts_with(b">>")) {
                            d.push((k.to_vec(), self.val(depth + 1)?));
                        }
                    }
                }
                Obj::Dict(Rc::new(d))
            }
            b'<' => {
                let mut v = Vec::new();
                let mut hi = None;
                while let Some(&c) = self.d.get(self.i) {
                    self.i += 1;
                    if c == b'>' {
                        break;
                    }
                    let Some(x) = hex(c) else { continue };
                    match hi.take() {
                        None => hi = Some(x),
                        Some(h) => v.push(h * 16 + x),
                    }
                }
                v.extend(hi.map(|h| h * 16));
                Obj::Str(Rc::new(v))
            }
            b'[' => {
                let mut a = Vec::new();
                loop {
                    self.skip();
                    match self.d.get(self.i) {
                        None => break,
                        Some(b']') => {
                            self.i += 1;
                            break;
                        }
                        _ if depth > 32 => return None,
                        _ => a.push(self.val(depth + 1)?),
                    }
                }
                Obj::Arr(Rc::new(a))
            }
            b']' | b'>' | b'{' | b'}' | b')' => Obj::Op(Rc::new(alloc::vec![c])),
            _ => {
                self.i -= 1;
                let w = self.word();
                if w.first().is_some_and(|c| c.is_ascii_digit() || matches!(c, b'+' | b'-' | b'.')) {
                    let n = number(w);
                    // «n g R»: riferimento.
                    if depth > 0 && n >= 0.0 {
                        let back = self.i;
                        self.skip();
                        let g = self.word();
                        self.skip();
                        if !g.is_empty() && g.iter().all(u8::is_ascii_digit) && self.word() == b"R" {
                            return Some(Obj::Ref(n as u32));
                        }
                        self.i = back;
                    }
                    Obj::Num(n)
                } else {
                    match w {
                        b"true" => Obj::Bool(true),
                        b"false" => Obj::Bool(false),
                        b"null" => Obj::Null,
                        _ => Obj::Op(Rc::new(w.to_vec())),
                    }
                }
            }
        })
    }
    fn literal(&mut self) -> Vec<u8> {
        let (mut v, mut depth) = (Vec::new(), 0);
        while let Some(&c) = self.d.get(self.i) {
            self.i += 1;
            match c {
                b'\\' => {
                    let Some(&e) = self.d.get(self.i) else { break };
                    self.i += 1;
                    match e {
                        b'n' => v.push(10),
                        b'r' => v.push(13),
                        b't' => v.push(9),
                        b'b' => v.push(8),
                        b'f' => v.push(12),
                        b'0'..=b'7' => {
                            let mut n = (e - b'0') as u32;
                            for _ in 0..2 {
                                match self.d.get(self.i) {
                                    Some(&d @ b'0'..=b'7') => (n = n * 8 + (d - b'0') as u32, self.i += 1),
                                    _ => break,
                                };
                            }
                            v.push(n as u8);
                        }
                        13 => self.i += (self.d.get(self.i) == Some(&10)) as usize,
                        10 => {}
                        _ => v.push(e),
                    }
                }
                b'(' => (depth += 1, v.push(c)).1,
                b')' if depth == 0 => break,
                b')' => (depth -= 1, v.push(c)).1,
                _ => v.push(c),
            }
        }
        v
    }
}

pub fn hex(c: u8) -> Option<u8> {
    (c as char).to_digit(16).map(|d| d as u8)
}

fn number(w: &[u8]) -> f64 {
    let (mut n, mut div, mut neg) = (0.0f64, 0.0f64, false);
    for &c in w {
        match c {
            b'0'..=b'9' => {
                n = n * 10.0 + (c - b'0') as f64;
                div *= 10.0;
            }
            b'.' => div = 1.0,
            b'-' => neg = true,
            _ => {}
        }
    }
    if div > 1.0 {
        n /= div;
    }
    if neg {
        -n
    } else {
        n
    }
}

#[derive(Clone, Copy)]
enum Loc {
    /// Posizione dell'oggetto nel file.
    At(usize),
    /// Dentro un flusso di oggetti: (flusso, posizione nel flusso decodificato).
    In(u32, usize),
}

pub struct File {
    pub data: Vec<u8>,
    at: BTreeMap<u32, Loc>,
    pub trailer: Dict,
    pub crypt: Option<Crypt>,
    stms: RefCell<BTreeMap<u32, Rc<Vec<u8>>>>,
}

/// Dati al massimo di un flusso decodificato.
pub const MAX_STREAM: usize = 64 << 20;

fn find(h: &[u8], p: &[u8], from: usize) -> Option<usize> {
    h.get(from..)?.windows(p.len()).position(|w| w == p).map(|k| k + from)
}

impl File {
    /// Scorre il file. `password` serve ai PDF protetti: `Err(true)` = manca o è sbagliata.
    pub fn open(data: Vec<u8>, password: &[u8]) -> Result<File, bool> {
        if find(&data[..data.len().min(1024)], b"%PDF", 0).is_none() {
            return Err(false);
        }
        let mut f = File { data, at: BTreeMap::new(), trailer: Dict::new(), crypt: None, stms: Default::default() };
        let mut stms = Vec::new();
        let mut l = Lex::new(&f.data);
        // Le ultime due parole lette: numero e generazione prima di «obj».
        let mut last = [None::<f64>; 2];
        loop {
            l.skip();
            let start = l.i;
            let Some(o) = l.obj() else { break };
            match o {
                Obj::Num(n) => last = [last[1], Some(n)],
                Obj::Op(w) if w.as_slice() == b"obj" => {
                    let Some(n) = last[0].map(|n| n as u32) else { continue };
                    f.at.insert(n, Loc::At(l.i));
                    let Some(Obj::Dict(d)) = l.obj() else { continue };
                    l.skip();
                    if !l.d.get(l.i..).is_some_and(|r| r.starts_with(b"stream")) {
                        continue;
                    }
                    let (s, len) = stream_span(l.d, l.i, &d);
                    l.i = s + len;
                    match get(&d, "Type").name() {
                        b"ObjStm" => stms.push((n, start)),
                        b"XRef" => merge(&mut f.trailer, &d),
                        _ => {}
                    }
                }
                Obj::Op(w) if w.as_slice() == b"trailer" => {
                    if let Some(Obj::Dict(d)) = l.obj() {
                        merge(&mut f.trailer, &d);
                    }
                }
                // Flussi e spazzatura fuori posto: avanti.
                _ => last = [None; 2],
            }
        }
        let enc = get(&f.trailer, "Encrypt").clone();
        if !matches!(enc, Obj::Null) {
            let n = if let Obj::Ref(n) = enc { n } else { 0 };
            let d = f.resolve(&enc).dict().cloned().ok_or(false)?;
            let id = get(&f.trailer, "ID").arr().first().map_or(Vec::new(), |o| o.str().to_vec());
            f.crypt = Some(Crypt::new(&d, &id, password, n).ok_or(true)?);
        }
        // Gli oggetti nei flussi: valgono se il flusso viene dopo la definizione diretta.
        for (n, start) in stms {
            let Some(d) = f.stream_data(&Obj::Ref(n)).map(Rc::new) else { continue };
            let dict = f.get(n).dict().cloned().unwrap_or_default();
            let (count, first) = (get(&dict, "N").int() as usize, get(&dict, "First").int() as usize);
            let mut h = Lex::new(&d);
            for _ in 0..count.min(100_000) {
                let (Some(Obj::Num(o)), Some(Obj::Num(off))) = (h.obj(), h.obj()) else { break };
                let newer = matches!(f.at.get(&(o as u32)), Some(&Loc::At(p)) if p > start);
                if !newer {
                    f.at.insert(o as u32, Loc::In(n, first + off as usize));
                }
            }
            f.stms.borrow_mut().insert(n, d);
        }
        Ok(f)
    }

    /// Il numero d'oggetto più alto.
    pub fn last(&self) -> u32 {
        self.at.keys().next_back().copied().unwrap_or(0)
    }

    /// L'oggetto numero `n`.
    pub fn get(&self, n: u32) -> Obj {
        match self.at.get(&n) {
            Some(&Loc::At(p)) => {
                let mut l = Lex { d: &self.data, i: p };
                let Some(mut o) = l.obj() else { return Obj::Null };
                if let Obj::Dict(d) = &o {
                    l.skip();
                    if l.d.get(l.i..).is_some_and(|r| r.starts_with(b"stream")) {
                        let (s, len) = stream_span(l.d, l.i, d);
                        o = Obj::Stream(d.clone(), s, len, n);
                    }
                }
                if let Some(c) = &self.crypt {
                    c.strings(&mut o, n);
                }
                o
            }
            Some(&Loc::In(s, p)) => {
                let d = self.stms.borrow().get(&s).cloned();
                d.and_then(|d| Lex { d: &d, i: p.min(d.len()) }.val(1)).unwrap_or_default()
            }
            None => Obj::Null,
        }
    }

    /// Segue i riferimenti.
    pub fn resolve(&self, o: &Obj) -> Obj {
        let mut o = o.clone();
        for _ in 0..8 {
            match o {
                Obj::Ref(n) => o = self.get(n),
                _ => return o,
            }
        }
        Obj::Null
    }

    /// Valore di una chiave, risolto.
    pub fn key(&self, d: &Dict, k: &str) -> Obj {
        self.resolve(get(d, k))
    }

    /// I byte di un flusso, decifrati e senza filtri. I filtri di immagine (DCT, CCITT) restano.
    pub fn stream_data(&self, o: &Obj) -> Option<Vec<u8>> {
        let Obj::Stream(d, s, len, n) = self.resolve(o) else { return None };
        let raw = self.data.get(s..s + len)?;
        let mut v = match &self.crypt {
            Some(c) if get(&d, "Type").name() != b"XRef" => c.decrypt(raw, n),
            _ => raw.to_vec(),
        };
        let (f, p) = (self.key(&d, "Filter"), self.key(&d, "DecodeParms"));
        let filters: Vec<Obj> = match &f {
            Obj::Arr(a) => a.iter().map(|o| self.resolve(o)).collect(),
            Obj::Null => Vec::new(),
            _ => alloc::vec![f.clone()],
        };
        for (k, f) in filters.iter().enumerate() {
            let parm = match &p {
                Obj::Arr(a) => a.get(k).map(|o| self.resolve(o)).unwrap_or_default(),
                _ => p.clone(),
            };
            v = filter::apply(self, f.name(), parm.dict().map(|d| &**d), v)?;
        }
        Some(v)
    }
}

/// Da «stream» ai dati: inizio e lunghezza (quella dichiarata se torna, se no fino a «endstream»).
fn stream_span(d: &[u8], at: usize, dict: &Dict) -> (usize, usize) {
    let mut s = at + 6;
    s += (d.get(s) == Some(&13)) as usize;
    s += (d.get(s) == Some(&10)) as usize;
    if let Obj::Num(n) = get(dict, "Length") {
        let n = *n as usize;
        if let Some(mut e) = s.checked_add(n).filter(|&e| e <= d.len()) {
            while d.get(e).is_some_and(|&c| white(c)) {
                e += 1;
            }
            if d[e..].starts_with(b"endstream") {
                return (s, n);
            }
        }
    }
    let s = s.min(d.len());
    let mut e = find(d, b"endstream", s).unwrap_or(d.len());
    e -= (e > s && d[e - 1] == 10) as usize;
    e -= (e > s && d[e - 1] == 13) as usize;
    (s, e.saturating_sub(s))
}

fn merge(t: &mut Dict, d: &Dict) {
    for k in ["Root", "Encrypt", "ID", "Info"] {
        let v = get(d, k);
        if !matches!(v, Obj::Null) {
            t.push((k.into(), v.clone()));
        }
    }
}
