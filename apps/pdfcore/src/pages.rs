//! Riordinare, ruotare, togliere e unire pagine: un file nuovo con dentro solo quello che le pagine scelte
//! usano, così una pagina tolta non resta nascosta nel file. Si perdono il sommario e i segnalibri.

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
    let mut out = Vec::from(&b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n"[..]);
    let mut at = BTreeMap::new();
    let object = |out: &mut Vec<u8>, at: &mut BTreeMap<u32, usize>, n: u32, o: &Obj, stream: Option<&[u8]>| {
        at.insert(n, out.len());
        let _ = writeln!(write::W(out), "{n} 0 obj");
        write::put(out, o, 0);
        if let Some(s) = stream {
            out.extend_from_slice(b"\nstream\n");
            out.extend_from_slice(s);
            out.extend_from_slice(b"\nendstream");
        }
        out.extend_from_slice(b"\nendobj\n");
    };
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
    let xref = out.len();
    let _ = write!(write::W(&mut out), "xref\n0 {}\n0000000000 65535 f \n", c.next);
    for n in 1..c.next {
        match at.get(&n) {
            Some(p) => {
                let _ = writeln!(write::W(&mut out), "{p:010} 00000 n ");
            }
            None => out.extend_from_slice(b"0000000000 00000 f \n"),
        }
    }
    let _ = write!(write::W(&mut out), "trailer\n<</Size {}/Root 1 0 R>>\nstartxref\n{xref}\n%%EOF\n", c.next);
    Some(out)
}
