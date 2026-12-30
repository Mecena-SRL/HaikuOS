//! Riordinare, ruotare, togliere e unire pagine: un file nuovo con dentro solo quello che le pagine scelte
//! usano, così una pagina tolta non resta nascosta nel file. Si perdono il sommario e i segnalibri.

use crate::crypt::Lock;
use crate::obj::{get, Dict, Obj};
use crate::{write, Doc};
use alloc::collections::BTreeMap;
use alloc::rc::Rc;
use alloc::vec::Vec;
use core::fmt::Write;

struct Copy<'a> {
    docs: &'a [&'a Doc],
    /// (documento, numero vecchio) → numero nuovo.
    map: BTreeMap<(usize, u32), u32>,
    todo: Vec<(usize, u32)>,
    next: u32,
}

impl Copy<'_> {
    /// Il riferimento `n` del documento `d` nel file nuovo: nullo se porta a una pagina non scelta.
    fn refer(&mut self, d: usize, n: u32) -> Obj {
        if let Some(&new) = self.map.get(&(d, n)) {
            return Obj::Ref(new);
        }
        let f = &self.docs[d].file;
        match f.get(n).dict().map(|x| f.key(x, "Type")).as_ref().map(|t| t.name()) {
            Some(b"Page") => Obj::Null,
            Some(b"Pages") => Obj::Ref(2),
            Some(b"Catalog") => Obj::Ref(1),
            _ => {
                let new = self.next;
                self.next += 1;
                self.map.insert((d, n), new);
                self.todo.push((d, n));
                Obj::Ref(new)
            }
        }
    }

    fn value(&mut self, d: usize, o: &Obj, depth: u8) -> Obj {
        match o {
            &Obj::Ref(n) => self.refer(d, n),
            Obj::Arr(a) if depth < 40 => Obj::Arr(Rc::new(a.iter().map(|o| self.value(d, o, depth + 1)).collect())),
            Obj::Dict(x) if depth < 40 => Obj::Dict(Rc::new(self.dict(d, x, depth + 1))),
            Obj::Arr(_) | Obj::Dict(_) => Obj::Null,
            o => o.clone(),
        }
    }

    fn dict(&mut self, d: usize, x: &Dict, depth: u8) -> Dict {
        x.iter().map(|(k, v)| (k.clone(), self.value(d, v, depth))).collect()
    }
}

fn entry(k: &str, v: Obj) -> (Vec<u8>, Obj) {
    (k.as_bytes().to_vec(), v)
}

fn object(out: &mut Vec<u8>, at: &mut BTreeMap<u32, usize>, n: u32, o: &Obj, stream: Option<&[u8]>) {
    at.insert(n, out.len());
    let _ = writeln!(write::W(out), "{n} 0 obj");
    write::put(out, o, 0);
    if let Some(s) = stream {
        out.extend_from_slice(b"\nstream\n");
        out.extend_from_slice(s);
        out.extend_from_slice(b"\nendstream");
    }
    out.extend_from_slice(b"\nendobj\n");
}

/// La tabella degli oggetti scritti (numeri sotto `size`) e la coda; `root` sono le voci del trailer.
fn finish(mut out: Vec<u8>, at: &BTreeMap<u32, usize>, size: u32, root: Dict) -> Vec<u8> {
    let xref = out.len();
    let _ = write!(write::W(&mut out), "xref\n0 {size}\n0000000000 65535 f \n");
    for n in 1..size {
        match at.get(&n) {
            Some(p) => {
                let _ = writeln!(write::W(&mut out), "{p:010} 00000 n ");
            }
            None => out.extend_from_slice(b"0000000000 00000 f \n"),
        }
    }
    out.extend_from_slice(b"trailer\n");
    let mut t = root;
    t.push(entry("Size", Obj::Num(size as f64)));
    write::put(&mut out, &Obj::Dict(Rc::new(t)), 0);
    let _ = write!(write::W(&mut out), "\nstartxref\n{xref}\n%%EOF\n");
    out
}

const HEADER: &[u8] = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n";

fn refs(o: &Obj, to: &mut Vec<u32>, depth: u8) {
    match o {
        &Obj::Ref(n) => to.push(n),
        Obj::Arr(a) if depth < 40 => a.iter().for_each(|o| refs(o, to, depth + 1)),
        Obj::Dict(d) if depth < 40 => d.iter().for_each(|e| refs(&e.1, to, depth + 1)),
        _ => {}
    }
}

/// Lo stesso documento riscritto da capo, con dentro solo quel che si raggiunge: le versioni di prima e
/// quel che si è tolto non restano nel file. Numeri, sommario e segnalibri restano quelli.
pub(crate) fn clean(doc: &Doc, shrink: bool, lock: Option<(&[u8], [u8; 32])>) -> Option<Vec<u8>> {
    let f = &doc.file;
    if f.crypt.is_some() {
        return None;
    }
    let mut root: Dict = f.trailer.iter().filter(|e| matches!(e.0.as_slice(), b"Root" | b"Info" | b"ID")).cloned().collect();
    let mut lock = lock.map(|(pw, seed)| Lock::new(pw, seed));
    let mut todo = Vec::new();
    root.iter().for_each(|e| refs(&e.1, &mut todo, 0));
    let (mut out, mut at) = (Vec::from(HEADER), BTreeMap::new());
    while let Some(n) = todo.pop() {
        if n == 0 || n >= 1 << 22 || at.contains_key(&n) {
            continue;
        }
        if out.len() > 64 << 20 {
            return None;
        }
        match f.get(n) {
            Obj::Stream(x, start, len, _) => {
                let raw = f.data.get(start..start + len).unwrap_or_default();
                let mut x = (*x).clone();
                x.retain(|e| e.0 != b"Length");
                let small = shrink.then(|| smaller(doc, &mut x, raw)).flatten();
                let raw = small.as_deref().unwrap_or(raw);
                x.iter().for_each(|e| refs(&e.1, &mut todo, 0));
                let mut x = Obj::Dict(Rc::new(x));
                let sealed = lock.as_mut().map(|(l, _)| {
                    l.strings(&mut x);
                    l.encrypt(raw)
                });
                let raw = sealed.as_deref().unwrap_or(raw);
                if let Obj::Dict(d) = &mut x {
                    Rc::make_mut(d).push(entry("Length", Obj::Num(raw.len() as f64)));
                }
                object(&mut out, &mut at, n, &x, Some(raw));
            }
            mut o => {
                refs(&o, &mut todo, 0);
                if let Some((l, _)) = &mut lock {
                    l.strings(&mut o);
                }
                object(&mut out, &mut at, n, &o, None);
            }
        }
    }
    let mut size = at.keys().next_back()? + 1;
    if let Some((_, dict)) = lock {
        // Il dizionario della serratura resta in chiaro; l'identificatore del file ci vuole.
        object(&mut out, &mut at, size, &Obj::Dict(Rc::new(dict)), None);
        root.push(entry("Encrypt", Obj::Ref(size)));
        size += 1;
        if !root.iter().any(|e| e.0 == b"ID") {
            let id = Obj::Str(Rc::new(b"HaikuOS-protetto".to_vec()));
            root.push(entry("ID", Obj::Arr(Rc::new(alloc::vec![id.clone(), id]))));
        }
    }
    Some(finish(out, &at, size, root))
}

/// Il file con le pagine `pages` (documento in `docs`, pagina, gradi da aggiungere alla rotazione), in
/// quest'ordine. `None` se non ce ne sono, o se un documento è protetto.
pub fn compose(docs: &[&Doc], pages: &[(usize, usize, i64)]) -> Option<Vec<u8>> {
    if pages.is_empty() || docs.iter().any(|d| d.file.crypt.is_some()) {
        return None;
    }
    let mut c = Copy { docs, map: BTreeMap::new(), todo: Vec::new(), next: 3 };
    // Prima i numeri delle pagine, perché i collegamenti fra loro li trovino. Una pagina ripetuta è una copia.
    let numbers: Vec<u32> = pages
        .iter()
        .map(|&(d, p, _)| {
            let n = c.next;
            c.next += 1;
            if let Some(p) = docs[d].pages.get(p).filter(|p| p.num != 0) {
                c.map.entry((d, p.num)).or_insert(n);
            }
            n
        })
        .collect();
    let mut out = Vec::from(HEADER);
    let mut at = BTreeMap::new();
    let mut fields = Vec::new();
    for (&(d, p, turn), &n) in pages.iter().zip(&numbers) {
        let (doc, page) = (docs[d], docs[d].pages.get(p)?);
        let mut x: Dict = page.dict.iter().filter(|e| !matches!(e.0.as_slice(), b"Parent" | b"Resources" | b"MediaBox" | b"CropBox" | b"Rotate" | b"B" | b"StructParents")).cloned().collect();
        x.push(entry("Resources", page.res.clone()));
        let mut x = c.dict(d, &x, 0);
        x.push(entry("Parent", Obj::Ref(2)));
        x.push(entry("MediaBox", Obj::Arr(Rc::new(page.media.iter().map(|&v| Obj::Num(v as f64)).collect()))));
        x.push(entry("Rotate", Obj::Num((page.rotate + turn).rem_euclid(360) as f64)));
        object(&mut out, &mut at, n, &Obj::Dict(Rc::new(x)), None);
        // I campi dei moduli che questa pagina mostra: il capostipite di ogni riquadro.
        for a in doc.file.key(&page.dict, "Annots").arr().iter().take(2000) {
            let &Obj::Ref(mut top) = a else { continue };
            if doc.file.resolve(a).dict().map(|x| doc.file.key(x, "Subtype")).as_ref().map(|t| t.name()) != Some(b"Widget") {
                continue;
            }
            for _ in 0..16 {
                let Some(&Obj::Ref(up)) = doc.file.get(top).dict().map(|x| get(x, "Parent")) else { break };
                top = up;
            }
            let r = c.refer(d, top);
            if !fields.iter().any(|f| matches!((f, &r), (Obj::Ref(a), Obj::Ref(b)) if a == b)) {
                fields.push(r);
            }
        }
    }
    let form = docs.iter().enumerate().find_map(|(d, doc)| {
        let root = doc.file.key(&doc.file.trailer, "Root");
        Some((d, (**doc.file.key(root.dict()?, "AcroForm").dict()?).clone()))
    });
    let mut catalog = alloc::vec![entry("Type", Obj::Name(Rc::new(b"Catalog".to_vec()))), entry("Pages", Obj::Ref(2))];
    if let Some((d, mut x)) = form.filter(|_| !fields.is_empty()) {
        x.retain(|e| !matches!(e.0.as_slice(), b"Fields" | b"CO" | b"XFA"));
        let mut x = c.dict(d, &x, 0);
        x.push(entry("Fields", Obj::Arr(Rc::new(fields))));
        catalog.push(entry("AcroForm", Obj::Dict(Rc::new(x))));
    }
    object(&mut out, &mut at, 1, &Obj::Dict(Rc::new(catalog)), None);
    let kids = Obj::Arr(Rc::new(numbers.iter().map(|&n| Obj::Ref(n)).collect()));
    let tree = alloc::vec![entry("Type", Obj::Name(Rc::new(b"Pages".to_vec()))), entry("Kids", kids), entry("Count", Obj::Num(numbers.len() as f64))];
    object(&mut out, &mut at, 2, &Obj::Dict(Rc::new(tree)), None);
    // Tutto quel che le pagine usano.
    while let Some((d, n)) = c.todo.pop() {
        if out.len() > 64 << 20 {
            return None;
        }
        let new = c.map[&(d, n)];
        match docs[d].file.get(n) {
            Obj::Stream(x, start, len, _) => {
                let raw = docs[d].file.data.get(start..start + len).unwrap_or_default();
                let mut x = (*x).clone();
                x.retain(|e| e.0 != b"Length");
                let mut x = c.dict(d, &x, 0);
                x.push(entry("Length", Obj::Num(raw.len() as f64)));
                object(&mut out, &mut at, new, &Obj::Dict(Rc::new(x)), Some(raw));
            }
            o => {
                let o = c.value(d, &o, 0);
                object(&mut out, &mut at, new, &o, None);
            }
        }
    }
    Some(finish(out, &at, c.next, alloc::vec![entry("Root", Obj::Ref(1))]))
}

/// Una foto JPEG (grigi o RGB) ricompressa, col lato lungo al più 1600 pixel, se viene più piccola;
/// `x` prende le misure nuove.
fn smaller(doc: &Doc, x: &mut Dict, raw: &[u8]) -> Option<Vec<u8>> {
    let f = &doc.file;
    let filter = f.key(x, "Filter");
    let filter = filter.arr().first().map_or(filter.name(), |o| o.name());
    if f.key(x, "Subtype").name() != b"Image" || filter != b"DCTDecode" || f.key(x, "Filter").arr().len() > 1 || !matches!(get(x, "Decode"), Obj::Null) {
        return None;
    }
    let cs = f.key(x, "ColorSpace");
    let n = match cs.arr().get(1) {
        Some(p) => f.resolve(p).dict().map_or(0.0, |d| f.key(d, "N").num()),
        None if matches!(cs.name(), b"DeviceRGB" | b"DeviceGray") => 3.0,
        None => 0.0,
    };
    if n != 1.0 && n != 3.0 {
        return None;
    }
    let mut img = prisma::image::decode(raw).ok()?;
    let l = img.w.max(img.h);
    if l > 1600 {
        let k = |v: u32| (v as u64 * 1600 / l as u64).max(1) as u32;
        img = prisma::image::ops::resize(&img, k(img.w), k(img.h), prisma::image::ops::Filter::Bilinear);
    }
    let out = prisma::image::jpeg::encode(&img, 65).ok()?;
    if out.len() >= raw.len() * 9 / 10 {
        return None;
    }
    x.retain(|e| !matches!(e.0.as_slice(), b"Width" | b"Height" | b"ColorSpace" | b"BitsPerComponent" | b"Filter" | b"DecodeParms"));
    for (k, v) in [("Width", img.w), ("Height", img.h), ("BitsPerComponent", 8)] {
        x.push(entry(k, Obj::Num(v as f64)));
    }
    x.push(entry("ColorSpace", Obj::Name(Rc::new(b"DeviceRGB".to_vec()))));
    x.push(entry("Filter", Obj::Name(Rc::new(b"DCTDecode".to_vec()))));
    Some(out)
}
