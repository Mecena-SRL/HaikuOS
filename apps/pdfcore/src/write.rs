//! Aggiunte in coda al file (aggiornamento incrementale): quel che c'era non si tocca, e per annullare
//! basta tagliare.

use crate::obj::{Obj, File};
use alloc::vec::Vec;
use core::fmt::Write;

/// Un oggetto riscritto com'è.
pub fn put(out: &mut Vec<u8>, o: &Obj, depth: u8) {
    let hex = |out: &mut Vec<u8>, b: u8| out.extend_from_slice(&[b"0123456789ABCDEF"[b as usize >> 4], b"0123456789ABCDEF"[b as usize & 15]]);
    let name = |out: &mut Vec<u8>, n: &[u8]| {
        out.push(b'/');
        for &b in n {
            if b.is_ascii_graphic() && !b"#()<>[]{}/%".contains(&b) {
                out.push(b);
            } else {
                out.push(b'#');
                hex(out, b);
            }
        }
    };
    match o {
        Obj::Bool(v) => out.extend_from_slice(if *v { b" true" } else { b" false" }),
        Obj::Num(n) => {
            let _ = write!(W(out), " {n}");
        }
        Obj::Ref(n) => {
            let _ = write!(W(out), " {n} 0 R");
        }
        Obj::Str(s) => {
            out.push(b'<');
            s.iter().for_each(|&b| hex(out, b));
            out.push(b'>');
        }
        Obj::Name(n) => name(out, n),
        Obj::Arr(a) if depth < 40 => {
            out.push(b'[');
            a.iter().for_each(|o| put(out, o, depth + 1));
            out.push(b']');
        }
        Obj::Dict(d) if depth < 40 => {
            out.extend_from_slice(b"<<");
            for (k, v) in d.iter() {
                name(out, k);
                out.push(b' ');
                put(out, v, depth + 1);
            }
            out.extend_from_slice(b">>");
        }
        _ => out.extend_from_slice(b" null"),
    }
}

pub struct W<'a>(pub &'a mut Vec<u8>);
impl Write for W<'_> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        self.0.extend_from_slice(s.as_bytes());
        Ok(())
    }
}

/// La coda da aggiungere al file: gli oggetti `objs` (numero, corpo), la tabella e il rimando a quella di prima.
pub fn update(f: &File, objs: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let base = f.data.len();
    let prev = f.data.windows(9).rposition(|w| w == b"startxref").and_then(|i| {
        let t = f.data[i + 9..].iter().copied().skip_while(|c| c.is_ascii_whitespace()).take_while(u8::is_ascii_digit);
        t.fold(None, |v: Option<usize>, c| Some(v.unwrap_or(0) * 10 + (c - b'0') as usize))
    });
    let mut out = Vec::from(&b"\n"[..]);
    let mut at = Vec::new();
    for (n, body) in objs {
        at.push((*n, base + out.len()));
        let _ = writeln!(W(&mut out), "{n} 0 obj");
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = base + out.len();
    out.extend_from_slice(b"xref\n");
    for (n, p) in &at {
        let _ = write!(W(&mut out), "{n} 1\n{p:010} 00000 n \n");
    }
    let size = f.last().max(objs.iter().map(|o| o.0).max().unwrap_or(0)) + 1;
    let mut t: crate::obj::Dict = f.trailer.iter().filter(|e| matches!(e.0.as_slice(), b"Root" | b"Info" | b"ID")).cloned().collect();
    t.push((b"Size".to_vec(), Obj::Num(size as f64)));
    if let Some(p) = prev {
        t.push((b"Prev".to_vec(), Obj::Num(p as f64)));
    }
    out.extend_from_slice(b"trailer\n");
    put(&mut out, &Obj::Dict(alloc::rc::Rc::new(t)), 0);
    let _ = write!(W(&mut out), "\nstartxref\n{xref}\n%%EOF\n");
    out
}
