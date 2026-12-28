//! IndexedDB, la parte vicina ai dati: le chiavi come byte che stanno in ordine, i valori lungo un percorso, gli indici, gli
//! intervalli. Le classi e l'ordine delle richieste sono in `idb.js`; chi aspetta chi, in `crate::common`.
use super::storage::{done, store};
use super::*;
use crate::common::{Seat, DATA};
use crate::storage::{Origin, Shared};
use crate::vault::{num, take_num, Full, Spot, Undo, Vault};
use alloc::collections::BTreeSet;
use core::ops::Bound;
use typed::U8;

/// Il primo byte di una chiave dice di che specie è: numeri, date, testi, byte, elenchi, nell'ordine in cui si confrontano.
const NUMBER: u8 = 0x10;
const DATE: u8 = 0x20;
const TEXT: u8 = 0x30;
const BYTES: u8 = 0x40;
const LIST: u8 = 0x50;
/// Viene dopo qualunque chiave che comincia allo stesso modo.
const PAST: u8 = 0xff;
/// Elenchi uno dentro l'altro, al massimo.
const DEEP: u32 = 2000;

/// Una chiave nell'archivio del sito: base di dati, magazzino, e quale parte (il contatore, le voci, un indice), poi la chiave
/// della pagina; negli indici anche quella della voce.
const HEAD: usize = 13;
const COUNTER: u32 = 0;
const RECORDS: u32 = 1;

fn head(parts: &[u32]) -> Vec<u8> {
    let mut v = alloc::vec![DATA];
    parts.iter().for_each(|n| v.extend_from_slice(&n.to_be_bytes()));
    v
}
/// Quanto è lunga la prima chiave di una fila.
fn first(b: &[u8]) -> usize {
    let (mut i, mut open) = (0, 0);
    while let Some(tag) = b.get(i) {
        i += 1;
        match *tag {
            NUMBER | DATE => i += 8,
            TEXT => {
                while let Some(c) = b.get(i).filter(|c| **c != 0) {
                    i += if *c < 0x80 { 1 } else if *c < 0xc0 { 2 } else { 3 };
                }
                i += 1;
            }
            BYTES => i += b[i..].iter().take_while(|c| **c != 0).count() + 1,
            LIST => open += 1,
            _ => open -= 1,
        }
        if open <= 0 {
            break;
        }
    }
    i.min(b.len())
}
fn put_num(out: &mut Vec<u8>, tag: u8, n: f64) {
    // −0 è 0; i negativi alla rovescia
    let b = (n + 0.0).to_bits();
    out.push(tag);
    out.extend_from_slice(&if b >> 63 != 0 { !b } else { b | 1 << 63 }.to_be_bytes());
}
fn take_f64(b: &mut &[u8]) -> Option<f64> {
    let n = u64::from_be_bytes(b.split_off(..8)?.try_into().ok()?);
    Some(f64::from_bits(if n >> 63 != 0 { n ^ 1 << 63 } else { !n }))
}

/// Un indice com'è scritto nella pagina: nome, numero, percorso, se le chiavi sono uniche, se un elenco dà una chiave per voce.
struct Index {
    name: Value,
    id: u32,
    path: Value,
    unique: bool,
    multi: bool,
}

/// Le voci ancora da leggere, fra due chiavi dell'archivio; all'indietro; una sola per ogni chiave dell'indice.
struct Window {
    lo: Vec<u8>,
    hi: Vec<u8>,
    back: bool,
    uniq: bool,
}
impl Window {
    /// La prossima voce; la finestra ricomincia da dopo.
    fn step(&mut self, v: &Vault) -> Option<(Vec<u8>, Spot)> {
        let mut r = v.range(Bound::Included(&self.lo), Bound::Excluded(&self.hi));
        let (mut k, mut s) = if self.back { r.next_back() } else { r.next() }?;
        let own = HEAD + first(k.get(HEAD..)?);
        if self.uniq && self.back {
            // di quelle con la stessa chiave, la prima
            (k, s) = v.range(Bound::Included(&k[..own]), Bound::Unbounded).next()?;
        }
        let end = if self.uniq { own } else { k.len() };
        if self.back { self.hi = k[..end].to_vec() } else { self.lo = [&k[..end], &[PAST]].concat() }
        Some((k.to_vec(), s))
    }
}

impl Interp {
    /// Un valore come chiave; falso = non è una chiave valida.
    fn key_in(&mut self, out: &mut Vec<u8>, v: &Value, depth: u32) -> Result<bool, Value> {
        self.tick()?;
        self.room(out.len() + self.weight(v) * 3, FULL)?;
        match v {
            Value::Int(_) | Value::Num(_) => {
                let n = self.to_num(v)?;
                put_num(out, NUMBER, n);
                return Ok(!n.is_nan());
            }
            Value::Str(s) => {
                out.push(TEXT);
                if s.ascii() {
                    // 0x7f non sta in un byte
                    s.as_str().bytes().for_each(|c| if c < 0x7f { out.push(c + 1) } else { out.extend_from_slice(&[0x80, 0]) });
                } else {
                    for u in s.wide() {
                        match u {
                            0..0x7f => out.push(*u as u8 + 1),
                            0x7f..0x407f => out.extend_from_slice(&(u - 0x7f + 0x8000).to_be_bytes()),
                            _ => {
                                out.push(0xc0);
                                out.extend_from_slice(&u.to_be_bytes());
                            }
                        }
                    }
                }
                out.push(0);
                return Ok(true);
            }
            _ => {}
        }
        let Value::Obj(o) = v else { return Ok(false) };
        match self.heap[*o].kind {
            Kind::Date(d) => {
                put_num(out, DATE, d);
                Ok(!d.is_nan())
            }
            Kind::Buf(_) | Kind::View(_) | Kind::Data(_) => {
                let Some(b) = self.bytes_of(v) else { return Ok(false) };
                self.host.doc.toil(b.len() / 8);
                out.push(BYTES);
                self.bytes_of(v).unwrap_or(&[]).iter().for_each(|c| if *c < 2 { out.extend_from_slice(&[1, c + 1]) } else { out.push(*c) });
                out.push(0);
                Ok(true)
            }
            Kind::Array(_) => {
                if depth > DEEP || self.deep() {
                    return Ok(false);
                }
                out.push(LIST);
                for i in 0..self.len_of(*o) {
                    let k = Key::I(i);
                    if self.own(*o, &k)?.is_none() {
                        return Ok(false);
                    }
                    let x = self.get_k(*o, &k, v)?;
                    self.hold(&x);
                    if !self.key_in(out, &x, depth + 1)? {
                        return Ok(false);
                    }
                }
                out.push(0);
                Ok(true)
            }
            _ => Ok(false),
        }
    }
    /// La chiave di un valore, o niente se non può esserlo.
    fn key_of_value(&mut self, v: &Value) -> Result<Option<Vec<u8>>, Value> {
        let mut out = Vec::new();
        Ok(self.key_in(&mut out, v, 0)?.then_some(out))
    }
    /// Il valore di una chiave.
    fn key_out(&mut self, b: &mut &[u8]) -> Option<Value> {
        let tag = *b.split_off_first()?;
        Some(match tag {
            NUMBER => Value::num(take_f64(b)?),
            DATE => {
                let d = take_f64(b)?;
                self.alloc(Obj::new(Some(self.p.date), Kind::Date(d), 0)).into()
            }
            TEXT => {
                let mut v = Vec::new();
                loop {
                    let c = *b.split_off_first()?;
                    v.push(match c {
                        0 => break,
                        1..0x80 => c as u16 - 1,
                        0x80..0xc0 => (u16::from_be_bytes([c, *b.split_off_first()?]) - 0x8000) + 0x7f,
                        _ => u16::from_be_bytes([*b.split_off_first()?, *b.split_off_first()?]),
                    });
                }
                Str::from_units(&v).into()
            }
            BYTES => {
                let mut v = Vec::new();
                loop {
                    match *b.split_off_first()? {
                        0 => break,
                        1 => v.push(b.split_off_first()?.wrapping_sub(1)),
                        c => v.push(c),
                    }
                }
                self.new_buf(v).into()
            }
            LIST => {
                let mut v = Vec::new();
                while *b.first()? != 0 {
                    if self.deep() {
                        return None;
                    }
                    let x = self.key_out(b)?;
                    self.hold(&x);
                    v.push(x);
                }
                b.split_off_first();
                self.new_array(v)
            }
            _ => return None,
        })
    }
    /// Quello che c'è in fondo a un percorso (`a.b.c`): solo proprietà dell'oggetto stesso.
    fn at_path(&mut self, v: &Value, path: &str) -> Result<Option<Value>, Value> {
        let mut v = v.clone();
        for name in path.split('.').filter(|_| !path.is_empty()) {
            self.tick()?;
            v = match &v {
                Value::Str(s) if name == "length" => Value::num(s.units() as f64),
                Value::Obj(o) => {
                    let k = self.key(name);
                    let x = self.own(*o, &k)?.map(|x| x.0);
                    match x {
                        Some(x) => x,
                        // di un file si vedono anche questi
                        None if matches!(name, "size" | "type" | "name" | "lastModified") && self.made_by(*o).is_some_and(|c| c == "Blob" || c == "File") => self.get(&v, name)?,
                        None => return Ok(None),
                    }
                }
                _ => return Ok(None),
            };
            if v.is_undef() {
                return Ok(None);
            }
        }
        Ok(Some(v))
    }
    /// Le chiavi lungo un percorso, che è un testo o un elenco di testi. `None` = non c'è niente; nessuna = non è una chiave.
    fn keys_at(&mut self, v: &Value, path: &Value, multi: bool) -> Result<Option<Vec<Vec<u8>>>, Value> {
        if let Value::Str(p) = path {
            let Some(x) = self.at_path(v, p.as_str())? else { return Ok(None) };
            let Some(o) = x.obj().filter(|o| multi && matches!(self.heap[*o].kind, Kind::Array(_))) else { return Ok(Some(self.key_of_value(&x)?.into_iter().collect())) };
            let mut all = BTreeSet::new();
            for i in 0..self.len_of(o) {
                let x = self.get_k(o, &Key::I(i), &x)?;
                all.extend(self.key_of_value(&x)?);
            }
            return Ok(Some(all.into_iter().collect()));
        }
        let mut out = alloc::vec![LIST];
        for p in self.list(path)? {
            let Some(x) = self.at_path(v, p.str().map_or("", |p| p.as_str()))? else { return Ok(None) };
            if !self.key_in(&mut out, &x, 1)? {
                return Ok(Some(Vec::new()));
            }
        }
        out.push(0);
        Ok(Some(alloc::vec![out]))
    }
    /// Quello che una voce mette negli indici: quale indice, e la chiave nell'archivio (senza quella della voce).
    fn entries(&mut self, b: &[u8], db: u32, st: u32, ix: &[Index]) -> Result<Vec<(usize, Vec<u8>)>, Value> {
        let mut out = Vec::new();
        if ix.is_empty() {
            return Ok(out);
        }
        let v = self.thaw(b, &[])?;
        self.hold(&v);
        for (i, x) in ix.iter().enumerate() {
            for k in self.keys_at(&v, &x.path, x.multi)?.unwrap_or_default() {
                out.push((i, [head(&[db, st, x.id]), k].concat()));
            }
        }
        Ok(out)
    }
}

/// I byte di un argomento (una chiave, un valore già copiato).
fn raw(it: &Interp, a: &[Value], i: usize) -> Vec<u8> {
    it.bytes_of(arg(a, i)).map_or(Vec::new(), |b| b.to_vec())
}
fn int(it: &mut Interp, a: &[Value], i: usize) -> Result<u32, Value> {
    Ok(it.to_num(arg(a, i))? as u32)
}
fn view(it: &mut Interp, b: &[u8]) -> Value {
    it.new_view(U8, b.to_vec())
}
/// L'archivio del sito e il posto della pagina, che lo prende la prima volta.
fn seat(it: &mut Interp) -> Result<(Shared, u32), Value> {
    let st = store(it)?;
    // con tante cose aperte anche cercare costa
    it.host.doc.toil(st.borrow().common.len() / 8);
    let s = it.host.seat.get_or_insert_with(|| Seat::new(st.clone()));
    Ok((st, s.id))
}
/// Gli indici: un elenco di coppie nome e descrizione.
fn indexes(it: &mut Interp, v: &Value) -> Result<Vec<Index>, Value> {
    let mut out = Vec::new();
    for x in it.list(v)? {
        let (name, d) = (it.get(&x, "0")?, it.get(&x, "1")?);
        let id = it.get(&d, "id")?;
        out.push(Index { name, id: it.to_num(&id)? as u32, path: it.get(&d, "path")?, unique: truthy(&it.get(&d, "unique")?), multi: truthy(&it.get(&d, "multi")?) });
    }
    Ok(out)
}
fn window(it: &mut Interp, v: &Value) -> Result<Window, Value> {
    let (lo, hi) = (it.get(v, "lo")?, it.get(v, "hi")?);
    let of = |it: &Interp, v: &Value| it.bytes_of(v).map_or(Vec::new(), |b| b.to_vec());
    Ok(Window { lo: of(it, &lo), hi: of(it, &hi), back: truthy(&it.get(v, "back")?), uniq: truthy(&it.get(v, "uniq")?) })
}
/// Scrive dove è arrivata una finestra.
fn moved(it: &mut Interp, v: &Value, w: Window) {
    let Value::Obj(o) = v else { return };
    let (k, b) = if w.back { ("hi", w.hi) } else { ("lo", w.lo) };
    let b = it.new_view(U8, b);
    it.set_raw(*o, k, b, W);
}
/// Cambia i dati dentro la transazione `a[0]`.
fn change(it: &mut Interp, a: &[Value], f: impl FnOnce(&mut Vault, &mut Undo) -> Result<(), Full>) -> Res {
    let tx = int(it, a, 0)?;
    let st = store(it)?;
    let r = st.borrow_mut().change(tx, f);
    match r {
        Some(r) => done(it, r),
        None => it.dom_error("AbortError", "The transaction was aborted."),
    }
}
fn read(it: &mut Interp, st: &Shared, s: Spot) -> Result<Vec<u8>, Value> {
    it.room(s.len as usize, FULL)?;
    let b = st.borrow().vault.read(s);
    b.map_or_else(|| it.dom_error("UnknownError", "Failed to read the value."), Ok)
}
fn taken(it: &mut Interp, x: &Index) -> Value {
    let name = x.name.str().map_or("", |s| s.as_str());
    it.dom_error::<()>("ConstraintError", &brief!("Unable to add key to index '{name}': at least one key does not satisfy the uniqueness requirements.")).unwrap_err()
}
/// Un'altra voce ha già questa chiave nell'indice?
fn clash(st: &Shared, e: &[u8], k: &[u8]) -> bool {
    st.borrow().vault.under(e).any(|x| x.0[e.len()..] != *k)
}

/// Mette una voce: transazione, base di dati, magazzino, chiave, valore, solo se non c'è, indici.
fn put(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let (db, mag, k, v) = (int(it, a, 1)?, int(it, a, 2)?, raw(it, a, 3), raw(it, a, 4));
    let ix = indexes(it, arg(a, 6))?;
    let st = store(it)?;
    let rec = [head(&[db, mag, RECORDS]), k.clone()].concat();
    let old = st.borrow().vault.spot(&rec);
    if old.is_some() && truthy(arg(a, 5)) {
        return it.dom_error("ConstraintError", "Key already exists in the object store.");
    }
    let new = it.entries(&v, db, mag, &ix)?;
    if let Some(x) = new.iter().find(|x| ix[x.0].unique && clash(&st, &x.1, &k)) {
        return Err(taken(it, &ix[x.0]));
    }
    let gone = match old.filter(|_| !ix.is_empty()) {
        Some(s) => {
            let b = read(it, &st, s)?;
            it.entries(&b, db, mag, &ix)?
        }
        None => Vec::new(),
    };
    change(it, a, |vault, undo| {
        gone.into_iter().for_each(|x| vault.del(&[x.1, k.clone()].concat(), undo));
        vault.put(&rec, &v, undo)?;
        new.into_iter().try_for_each(|x| vault.put(&[x.1, k.clone()].concat(), &[], undo))
    })
}
/// Quante voci per volta, nei lavori lunghi.
const SLICE: usize = 100;
/// Passa su un po' di voci: transazione, base di dati, magazzino, finestra, indici. Con `fill` le mette negli indici, se no le
/// toglie. Vero = ce ne sono ancora.
fn sweep<const FILL: bool>(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let (db, mag) = (int(it, a, 1)?, int(it, a, 2)?);
    let (mut w, ix, st) = (window(it, arg(a, 3))?, indexes(it, arg(a, 4))?, store(it)?);
    for _ in 0..SLICE {
        it.tick()?;
        let next = w.step(&st.borrow().vault);
        let Some((rec, s)) = next else { return Ok(false.into()) };
        let (b, k) = (if ix.is_empty() { Vec::new() } else { read(it, &st, s)? }, &rec[HEAD..]);
        let v = it.entries(&b, db, mag, &ix)?;
        if let Some(x) = v.iter().find(|x| FILL && ix[x.0].unique && clash(&st, &x.1, k)) {
            return Err(taken(it, &ix[x.0]));
        }
        change(it, a, |vault, undo| {
            let mut v = v.into_iter().map(|x| [&x.1, k].concat());
            if FILL {
                return v.try_for_each(|e| vault.put(&e, &[], undo));
            }
            v.for_each(|e| vault.del(&e, undo));
            Ok(vault.del(&rec, undo))
        })?;
    }
    moved(it, arg(a, 3), w);
    Ok(true.into())
}
/// Che cosa si vuole di ogni voce, una dietro l'altra: chiave, chiave primaria, valore, e i byte delle due chiavi. Niente = quante sono.
const KEY: u32 = 1;
const PRIMARY: u32 = 2;
const VALUE: u32 = 4;
const RAW: u32 = 8;
/// Legge fino a `n` voci di una finestra, da una chiave (e una chiave primaria) in poi.
fn scan(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let (mut w, n, what, st) = (window(it, arg(a, 0))?, it.to_num(arg(a, 1))? as usize, int(it, a, 2)?, store(it)?);
    if it.bytes_of(arg(a, 3)).is_some() {
        let mut at = [&w.lo[..HEAD.min(w.lo.len())], &raw(it, a, 3), &raw(it, a, 4)].concat();
        if w.back {
            at.push(PAST);
            w.hi = w.hi.min(at);
        } else {
            w.lo = w.lo.max(at);
        }
    }
    if what == 0 {
        let n = st.borrow().vault.range(Bound::Included(&w.lo), Bound::Excluded(&w.hi)).count();
        it.host.doc.toil(n);
        return Ok(Value::num(n as f64));
    }
    let mut found = Vec::new();
    while found.len() < n {
        it.tick()?;
        let Some(x) = w.step(&st.borrow().vault) else { break };
        it.more(&found)?;
        found.push(x);
    }
    moved(it, arg(a, 0), w);
    let mut out = Vec::new();
    for (k, s) in found {
        let (own, index) = (HEAD + first(&k[HEAD..]), k[9..HEAD] != RECORDS.to_be_bytes());
        let p = if index { &k[own..] } else { &k[HEAD..] };
        for bit in [KEY, PRIMARY, VALUE, RAW].into_iter().filter(|b| what & b != 0) {
            let v = match bit {
                KEY => it.key_out(&mut &k[HEAD..own]).unwrap_or_default(),
                PRIMARY => it.key_out(&mut &p[..]).unwrap_or_default(),
                VALUE => {
                    let s = if index { st.borrow().vault.spot(&[&k[..9], &RECORDS.to_be_bytes(), p].concat()).unwrap_or_default() } else { s };
                    let b = read(it, &st, s)?;
                    it.thaw(&b, &[])?
                }
                _ => {
                    let v = view(it, &k[HEAD..own]);
                    out.push(v);
                    view(it, p)
                }
            };
            it.hold(&v);
            it.more(&out)?;
            out.push(v);
        }
    }
    Ok(it.new_array(out))
}
/// Una finestra: base di dati, magazzino, parte, chiave più bassa e più alta, e se restano fuori.
fn open(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let h = head(&[int(it, a, 0)?, int(it, a, 1)?, int(it, a, 2)?]);
    let end = |it: &Interp, i: usize, past: bool| [&h[..], &raw(it, a, i), if past { &[PAST] } else { &[] }].concat();
    let none = |i: usize| arg(a, i).is_undef();
    let (lo, hi) = (end(it, 3, !none(3) && truthy(arg(a, 5))), end(it, 4, none(4) || !truthy(arg(a, 6))));
    let o = it.new_obj();
    for (k, b) in [("lo", lo), ("hi", hi)] {
        let b = it.new_view(U8, b);
        it.set_raw(o, k, b, WEC);
    }
    Ok(o.into())
}
/// Il contatore di un magazzino: dà una chiave nuova; se la chiave l'ha scelta la pagina, le prossime vengono dopo.
fn count(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    const MOST: u64 = 1 << 53;
    let (at, given, st) = (head(&[int(it, a, 1)?, int(it, a, 2)?, COUNTER]), raw(it, a, 3), store(it)?);
    let n = st.borrow().vault.get(&at).and_then(|b| take_num(&mut &b[..])).unwrap_or(1);
    let (next, mut k) = (if given.is_empty() { n } else { take_f64(&mut &given[1..]).filter(|_| given[0] == NUMBER).map_or(0, |x| (x as u64).min(MOST)) }, Vec::new());
    if next < n {
        return Ok(Value::Undef);
    }
    if given.is_empty() && n > MOST {
        return it.dom_error("ConstraintError", "Maximum key generator value reached.");
    }
    let mut b = Vec::new();
    num(&mut b, next + 1);
    change(it, a, |vault, undo| vault.put(&at, &b, undo))?;
    put_num(&mut k, NUMBER, next as f64);
    Ok(it.new_view(U8, k))
}

pub static TOOLS: &[Def] = &[
    // chiavi
    Def("idbKey", 1, |it, _, a| Ok(it.key_of_value(arg(a, 0))?.map_or(Value::Undef, |b| it.new_view(U8, b)))),
    Def("idbVal", 1, |it, _, a| { let b = raw(it, a, 0); Ok(it.key_out(&mut &b[..]).unwrap_or_default()) }),
    Def("idbCmp", 2, |it, _, a| Ok(Value::Int(it.bytes_of(arg(a, 0)).cmp(&it.bytes_of(arg(a, 1))) as i32))),
    // la chiave dentro un valore copiato: `null` = non è valida, niente = non c'è
    Def("idbAt", 2, |it, _, a| {
        let b = raw(it, a, 0);
        let v = it.thaw(&b, &[])?;
        it.hold(&v);
        Ok(match it.keys_at(&v, arg(a, 1), false)? {
            None => Value::Undef,
            Some(v) => v.into_iter().next().map_or(Value::Null, |b| it.new_view(U8, b)),
        })
    }),
    // dati
    Def("idbOpen", 7, open), Def("idbScan", 5, scan), Def("idbPut", 7, put), Def("idbCount", 4, count),
    Def("idbDel", 5, sweep::<false>), Def("idbFill", 5, sweep::<true>),
    // tutto quello che sta sotto: transazione, base di dati, magazzino, parte
    Def("idbDrop", 4, |it, _, a| {
        let parts = (1..a.len()).map(|i| int(it, a, i)).collect::<Result<Vec<_>, _>>()?;
        let mut n = 0;
        change(it, a, |vault, undo| { n = vault.clear(&head(&parts), undo); Ok(()) })?;
        it.host.doc.toil(n * 8);
        Ok(Value::Undef)
    }),
    // basi di dati: come sono fatte
    Def("idbBases", 0, |it, _, _| {
        let st = store(it)?;
        let v: Vec<(u32, String)> = st.borrow().bases().map(|b| (b.0, b.1.into())).collect();
        Ok(it.new_array(v.into_iter().flat_map(|b| [Value::num(b.0 as f64), b.1.into()]).collect()))
    }),
    Def("idbMeta", 1, |it, _, a| {
        let (id, st) = (int(it, a, 0)?, store(it)?);
        let s = st.borrow().bases().find(|b| b.0 == id).map(|b| b.2);
        let Some(s) = s else { return Ok(Value::Undef) };
        let b = read(it, &st, s)?;
        it.thaw(&b, &[])
    }),
    Def("idbNew", 0, |it, _, _| { let st = store(it)?; let n = st.borrow_mut().new_base(); Ok(Value::num(n as f64)) }),
    Def("idbKeep", 4, |it, _, a| {
        let (id, name, b) = (int(it, a, 1)?, it.arg_str(a, 2)?, raw(it, a, 3));
        let k = Origin::base_key(id, name.as_str());
        change(it, a, |vault, undo| if b.is_empty() { Ok(vault.del(&k, undo)) } else { vault.put(&k, &b, undo) })
    }),
    // chi aspetta chi
    Def("idbAsk", 1, |it, _, a| { let (n, (st, me)) = (it.arg_str(a, 0)?, seat(it)?); let id = st.borrow_mut().common.ask(me, n.as_str()); Ok(Value::num(id as f64)) }),
    Def("idbFirst", 1, |it, _, a| { let (id, (st, _)) = (int(it, a, 0)?, seat(it)?); let r = st.borrow().common.first(id); Ok(r.into()) }),
    Def("idbServed", 1, |it, _, a| { let (id, (st, _)) = (int(it, a, 0)?, seat(it)?); st.borrow_mut().common.served(id); Ok(Value::Undef) }),
    Def("idbConn", 1, |it, _, a| { let (n, (st, me)) = (it.arg_str(a, 0)?, seat(it)?); let id = st.borrow_mut().common.connect(me, n.as_str()); Ok(Value::num(id as f64)) }),
    Def("idbLives", 1, |it, _, a| { let (id, (st, _)) = (int(it, a, 0)?, seat(it)?); let r = st.borrow().common.connected(id); Ok(r.into()) }),
    Def("idbShut", 1, |it, _, a| { let (id, (st, _)) = (int(it, a, 0)?, seat(it)?); st.borrow_mut().common.close(id); Ok(Value::Undef) }),
    Def("idbCall", 3, |it, _, a| {
        let (n, old, new) = (it.arg_str(a, 0)?, it.to_num(arg(a, 1))?, it.to_num(arg(a, 2))?);
        seat(it)?.0.borrow_mut().common.call(n.as_str(), old as u64, new as u64);
        Ok(Value::Undef)
    }),
    Def("idbCalls", 0, |it, _, _| {
        let (st, me) = seat(it)?;
        let v = st.borrow_mut().common.calls(me);
        Ok(it.new_array(v.into_iter().flat_map(|c| [c.0 as f64, c.1 as f64, c.2 as f64].map(Value::num)).collect()))
    }),
    Def("idbTold", 1, |it, _, a| { let (id, (st, _)) = (int(it, a, 0)?, seat(it)?); st.borrow_mut().common.told(id); Ok(Value::Undef) }),
    Def("idbLeft", 1, |it, _, a| { let (n, (st, _)) = (it.arg_str(a, 0)?, seat(it)?); let r = st.borrow().common.left(n.as_str()); Ok(Value::Int(r as i32)) }),
    Def("idbBegin", 3, |it, _, a| {
        let (conn, scope, (st, _)) = (int(it, a, 0)?, it.list(arg(a, 1))?, seat(it)?);
        let scope = scope.iter().filter_map(|v| v.as_num().map(|n| n as u32)).collect();
        // a fine giro smette di essere attiva
        it.host.born = true;
        let id = st.borrow_mut().common.begin(conn, scope, truthy(arg(a, 2)));
        Ok(id.map_or(Value::Undef, |n| Value::num(n as f64)))
    }),
    Def("idbFree", 1, |it, _, a| { let (id, (st, _)) = (int(it, a, 0)?, seat(it)?); let r = st.borrow().common.free(id); Ok(r.map_or(Value::Undef, |b| b.into())) }),
    Def("idbEnd", 3, |it, _, a| {
        let (id, (st, _)) = (int(it, a, 0)?, seat(it)?);
        let r = st.borrow_mut().end(id, truthy(arg(a, 1)));
        if truthy(arg(a, 2)) {
            st.borrow_mut().vault.save();
        }
        Ok(r.into())
    }),
    // eventi consegnati senza script sotto: giro, classe, tipo, proprietà, segni, che cosa fare prima e dopo
    Def("later", 7, |it, _, a| { it.set_timer(0.0, Value::Null, a.to_vec(), None); Ok(Value::Undef) }),
    Def("hears", 2, |it, _, a| {
        let (v, ty) = (it.list(arg(a, 0))?, it.arg_str(a, 1)?);
        Ok(v.iter().filter_map(|v| v.obj()).any(|o| it.hears(o, ty.as_str())).into())
    }),
];
