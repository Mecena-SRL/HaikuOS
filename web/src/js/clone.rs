//! La copia strutturata: un valore in byte, e dai byte un valore uguale (`structuredClone`, i messaggi, IndexedDB).
//! I byte finiscono anche sul disco: un segno nuovo si aggiunge in fondo, quelli che ci sono non cambiano significato.
use super::regex::Regex;
use super::typed::{View, TYPES, U8};
use super::value::*;
use super::*;
use crate::vault::{num, take_num};
use alloc::collections::{BTreeMap, BTreeSet};

const UNDEF: u8 = 0;
const NULL: u8 = 1;
const FALSE: u8 = 2;
const TRUE: u8 = 3;
const INT: u8 = 4;
const NUM: u8 = 5;
const STR: u8 = 6;
const BIG: u8 = 7;
const OBJ: u8 = 8;
const ARR: u8 = 9;
const DATE: u8 = 10;
const RE: u8 = 11;
const MAP: u8 = 12;
const SET: u8 = 13;
const BUF: u8 = 14;
const VIEW: u8 = 15;
const DATA: u8 = 16;
const ERR: u8 = 17;
/// `Object(1)`: poi il valore.
const PRIM: u8 = 18;
/// Un oggetto della pagina (`Blob`, `File`…): il nome della classe e un array coi suoi pezzi.
const HOST: u8 = 19;
/// Un oggetto già scritto: il suo numero.
const SEEN: u8 = 20;
const HOLE: u8 = 21;

const ERRORS: [&str; 7] = ["Error", "EvalError", "RangeError", "ReferenceError", "SyntaxError", "TypeError", "URIError"];
const FULL: &str = "Data cannot be cloned, out of memory.";

struct Ice<'a> {
    out: Vec<u8>,
    /// Il numero di ogni oggetto già scritto; i primi sono quelli che passano senza copia.
    seen: BTreeMap<u32, u32>,
    next: u32,
    /// Come comincia il messaggio se qualcosa non si può copiare.
    who: &'a str,
}
struct Melt<'a> {
    b: &'a [u8],
    /// `None` = non è ancora finito, e nessuno può averlo già in mano.
    seen: Vec<Option<O>>,
}

impl Melt<'_> {
    fn num(&mut self) -> Option<usize> {
        take_num(&mut self.b).map(|n| n as usize)
    }
    fn f64(&mut self) -> Option<f64> {
        Some(f64::from_bits(u64::from_le_bytes(self.b.split_off(..8)?.try_into().ok()?)))
    }
    fn str(&mut self) -> Option<&str> {
        let n = self.num()?;
        core::str::from_utf8(self.b.split_off(..n)?).ok()
    }
}

impl Interp {
    /// Un valore in byte. Gli oggetti di `pass` non si copiano: chi legge li dà già pronti a [`Interp::thaw`], nello stesso
    /// ordine. `who` = «Failed to execute 'x' on 'Y'».
    pub fn freeze(&mut self, v: &Value, pass: &[Value], who: &str) -> Result<Vec<u8>, Value> {
        let base = self.temps.len();
        let seen: BTreeMap<u32, u32> = pass.iter().enumerate().filter_map(|(i, v)| Some((v.obj()?.n(), i as u32))).collect();
        let mut w = Ice { out: Vec::new(), seen, next: pass.len() as u32, who };
        let r = self.ice(&mut w, v);
        self.temps.truncate(base);
        r.map(|_| w.out)
    }
    /// Il valore scritto da [`Interp::freeze`]. Chi lo riceve lo tiene in mano (`hold`) prima di chiamare altro.
    pub fn thaw(&mut self, b: &[u8], got: &[Value]) -> Res {
        let base = self.temps.len();
        got.iter().for_each(|v| self.hold(v));
        let r = self.melt(&mut Melt { b, seen: got.iter().map(|v| v.obj()).collect() });
        self.temps.truncate(base);
        r
    }

    // ── In byte ───────────────────────────────────────────────────────────────────────────

    /// Posto per altri `n` byte.
    #[inline]
    fn ample(&mut self, w: &mut Ice, n: usize) -> Result<(), Value> {
        let len = w.out.len();
        if len + n > w.out.capacity() {
            self.room(len * 2 + n, FULL)?;
            w.out.reserve(n.max(len));
        }
        Ok(())
    }
    fn words(&mut self, w: &mut Ice, s: &str) -> Result<(), Value> {
        self.ample(w, s.len() + 10)?;
        num(&mut w.out, s.len() as u64);
        w.out.extend_from_slice(s.as_bytes());
        Ok(())
    }
    fn ice(&mut self, w: &mut Ice, v: &Value) -> Result<(), Value> {
        self.tick()?;
        self.ample(w, 32)?;
        match v {
            Value::Undef => w.out.push(UNDEF),
            Value::Null => w.out.push(NULL),
            Value::Bool(b) => w.out.push(if *b { TRUE } else { FALSE }),
            Value::Int(i) => {
                w.out.push(INT);
                num(&mut w.out, ((i << 1) ^ (i >> 31)) as u32 as u64);
            }
            Value::Num(n) => {
                w.out.push(NUM);
                w.out.extend_from_slice(&n.to_bits().to_le_bytes());
            }
            Value::Str(s) => {
                w.out.push(STR);
                self.words(w, s.as_str())?;
            }
            Value::Big(b) => {
                let (neg, m) = b.limbs();
                self.ample(w, m.len() * 4 + 16)?;
                w.out.extend_from_slice(&[BIG, neg as u8]);
                num(&mut w.out, m.len() as u64);
                m.iter().for_each(|d| w.out.extend_from_slice(&d.to_le_bytes()));
            }
            Value::Obj(o) => return self.ice_obj(w, v, *o),
            _ => return self.firm(w.who, v),
        }
        Ok(())
    }
    fn ice_obj(&mut self, w: &mut Ice, v: &Value, o: O) -> Result<(), Value> {
        if let Some(n) = w.seen.get(&o.n()) {
            w.out.push(SEEN);
            num(&mut w.out, *n as u64);
            return Ok(());
        }
        if self.deep() {
            return self.fail("RangeError", "Maximum call stack size exceeded");
        }
        self.hold(v);
        w.seen.insert(o.n(), w.next);
        w.next += 1;
        match &self.heap[o].kind {
            Kind::Plain if o != self.global => match self.made_by(o) {
                None => {
                    w.out.push(OBJ);
                    self.ice_names(w, o)
                }
                Some(c) => self.ice_host(w, v, c),
            },
            Kind::Array(_) => {
                let n = if self.heap[o].is(SPARSE) { 0 } else { self.heap[o].elems.len() };
                w.out.push(ARR);
                num(&mut w.out, self.len_of(o) as u64);
                num(&mut w.out, n as u64);
                for i in 0..n {
                    // un `get` più dentro può averlo accorciato
                    match self.heap[o].elems.get(i) {
                        None | Some(Value::Hole) => {
                            self.ample(w, 1)?;
                            w.out.push(HOLE);
                        }
                        Some(x) => {
                            let x = x.clone();
                            self.ice(w, &x)?;
                        }
                    }
                }
                self.ice_names(w, o)
            }
            Kind::Date(d) => {
                w.out.push(DATE);
                w.out.extend_from_slice(&d.to_bits().to_le_bytes());
                Ok(())
            }
            Kind::Regex(r) => {
                let r = r.clone();
                w.out.push(RE);
                self.words(w, &r.source)?;
                self.words(w, &r.flags)
            }
            Kind::Prim(p) if !matches!(p, Value::Sym(_)) => {
                let p = p.clone();
                w.out.push(PRIM);
                self.ice(w, &p)
            }
            Kind::Map(_) | Kind::Set(_) => self.ice_coll(w, o),
            Kind::Buf(Some(b)) => {
                let n = b.len();
                self.ample(w, n + 16)?;
                self.host.doc.toil(n / 256);
                w.out.push(BUF);
                num(&mut w.out, n as u64);
                w.out.extend_from_slice(self.bytes_of(v).unwrap_or(&[]));
                Ok(())
            }
            Kind::Buf(None) => self.dom_error("DataCloneError", &brief!("{}: An ArrayBuffer is detached and could not be cloned.", w.who)),
            Kind::View(x) | Kind::Data(x) => {
                let x = *x;
                let view = matches!(self.heap[o].kind, Kind::View(_));
                w.out.extend_from_slice(&[if view { VIEW } else { DATA }, x.ty]);
                num(&mut w.out, x.off as u64);
                num(&mut w.out, x.len as u64);
                self.ice(w, &x.buf.into())
            }
            Kind::Error => self.ice_error(w, v, o),
            _ => self.firm(w.who, v),
        }
    }
    /// Le proprietà visibili col nome; di un array solo quelle che non sono elementi di fila.
    fn ice_names(&mut self, w: &mut Ice, o: O) -> Result<(), Value> {
        let ob = &self.heap[o];
        let ks: Vec<Key> = if ob.is(SPARSE) || !matches!(ob.kind, Kind::Array(_)) && !ob.elems.is_empty() {
            self.own_keys(o)?
        } else {
            self.room(self.heap[o].props.v.len() * 24, FULL)?;
            self.heap[o].props.iter().filter(|x| !x.0.is(SYM)).map(|x| Key::S(x.0.clone())).collect()
        };
        for k in ks {
            // un `get` di prima può averla tolta
            let Some((v, _)) = self.own(o, &k)?.filter(|x| x.1 & E != 0 && !k.is_sym()) else { continue };
            let v = if let Value::Acc(..) = v { self.get_k(o, &k, &o.into())? } else { v };
            let Value::Str(s) = self.key_val(&k) else { continue };
            self.ample(w, s.bytes() + 10)?;
            num(&mut w.out, s.bytes() as u64 + 1);
            w.out.extend_from_slice(s.as_str().as_bytes());
            self.ice(w, &v)?;
        }
        self.ample(w, 1)?;
        w.out.push(0);
        Ok(())
    }
    fn ice_coll(&mut self, w: &mut Ice, o: O) -> Result<(), Value> {
        if let Kind::Map(c) | Kind::Set(c) = &self.heap[o].kind {
            self.room(c.len() * 40, FULL)?;
        }
        let (tag, v): (u8, Vec<Value>) = match &self.heap[o].kind {
            Kind::Map(c) => (MAP, c.pairs().flat_map(|(k, v)| [k.clone(), v.clone()]).collect()),
            Kind::Set(c) => (SET, c.pairs().map(|x| x.0.clone()).collect()),
            _ => return Ok(()),
        };
        v.iter().for_each(|x| self.hold(x));
        w.out.push(tag);
        num(&mut w.out, v.len() as u64);
        v.iter().try_for_each(|x| self.ice(w, x))
    }
    fn ice_error(&mut self, w: &mut Ice, v: &Value, o: O) -> Result<(), Value> {
        let name = self.get(v, "name")?;
        let kind = name.str().and_then(|s| ERRORS.iter().position(|e| *e == s.as_str())).unwrap_or(0);
        let own = |it: &mut Interp, k: &str| -> Result<Option<Value>, Value> {
            let k = it.key(k);
            Ok(it.own(o, &k)?.map(|x| x.0).filter(|v| !matches!(v, Value::Acc(..))))
        };
        let (msg, stack, cause) = (own(self, "message")?, own(self, "stack")?.filter(|s| s.str().is_some()), own(self, "cause")?);
        w.out.extend_from_slice(&[ERR, kind as u8, msg.is_some() as u8 | (stack.is_some() as u8) << 1 | (cause.is_some() as u8) << 2]);
        for s in msg.iter().chain(&stack) {
            let s = self.to_str(s)?;
            self.words(w, s.as_str())?;
        }
        cause.map_or(Ok(()), |c| self.ice(w, &c))
    }
    /// Un oggetto della pagina: dice da sé di che cosa è fatto (`"<Blob"` nei pezzi in JavaScript).
    fn ice_host(&mut self, w: &mut Ice, v: &Value, class: String) -> Result<(), Value> {
        let Some(f) = self.helper(&["<", &class].concat()) else { return self.firm(w.who, v) };
        let parts = self.call(&f, &Value::Undef, &[v.clone()])?;
        w.out.push(HOST);
        self.words(w, &class)?;
        self.ice(w, &parts)
    }
    /// La classe del motore da cui un oggetto discende: `Blob`, `EventTarget`… (`None` = è della pagina).
    pub fn made_by(&mut self, o: O) -> Option<String> {
        let k = self.atoms.get("constructor");
        let mut at = self.heap[o].proto;
        while let Some(p) = at.filter(|p| *p != self.p.object) {
            if let Some(Value::Obj(c)) = self.heap[p].props.get(&k).map(|p| &p.v) {
                match &self.heap[*c].kind {
                    Kind::Func { code, .. } if code.src.hidden => return Some(code.name.as_ref().map_or(String::new(), |n| n.as_str().into())),
                    Kind::Native(d) if self.host.is_face(p) => return Some(d.0.into()),
                    _ => {}
                }
            }
            at = self.heap[p].proto;
        }
        None
    }
    /// Il nome della classe scritto nel suo prototipo.
    fn tag(&mut self, o: O) -> String {
        let k = self.atom("@@toStringTag");
        let mut at = Some(o);
        while let Some(p) = at {
            if let Some(Value::Str(s)) = self.heap[p].props.get(&k).map(|p| &p.v) {
                return s.as_str().into();
            }
            at = self.heap[p].proto;
        }
        "Object".into()
    }
    /// Un valore che non si copia.
    #[inline(never)]
    fn firm(&mut self, who: &str, v: &Value) -> Result<(), Value> {
        let what = match v {
            Value::Obj(o) if *o == self.global => "#<Window>".into(),
            Value::Obj(o) => match self.heap[*o].kind {
                Kind::Plain | Kind::Node(_) | Kind::Host(_) => match self.tag(*o) {
                    c if c == "MessagePort" => return self.dom_error("DataCloneError", &brief!("{who}: A MessagePort could not be cloned because it was not transferred.")),
                    c => brief!("{c} object"),
                },
                Kind::Gen(_) => "[object Generator]".into(),
                Kind::Iter(_) => "[object Array Iterator]".into(),
                Kind::Prim(_) => "[object Symbol]".into(),
                _ => self.show(v),
            },
            v => self.show(v),
        };
        self.dom_error("DataCloneError", &brief!("{who}: {what} could not be cloned."))
    }

    // ── Dai byte ──────────────────────────────────────────────────────────────────────────

    fn melt(&mut self, w: &mut Melt) -> Res {
        self.tick()?;
        if self.deep() {
            return self.fail("RangeError", "Maximum call stack size exceeded");
        }
        match self.melt_one(w)? {
            Some(v) => Ok(v),
            None => self.dom_error("DataCloneError", "Unable to deserialize cloned data."),
        }
    }
    /// Un oggetto nuovo, che da qui in poi si può richiamare col suo numero.
    fn born(&mut self, w: &mut Melt, ob: Obj) -> O {
        let o = self.alloc(ob);
        self.temps.push(o);
        w.seen.push(Some(o));
        o
    }
    /// `None` = i byte sono rovinati.
    fn melt_one(&mut self, w: &mut Melt) -> Result<Option<Value>, Value> {
        let Some(tag) = w.b.split_off_first() else { return Ok(None) };
        Ok(match *tag {
            UNDEF => Some(Value::Undef),
            NULL => Some(Value::Null),
            FALSE => Some(false.into()),
            TRUE => Some(true.into()),
            INT => w.num().map(|n| Value::Int((n as u32 >> 1) as i32 ^ -((n & 1) as i32))),
            NUM => w.f64().map(Value::Num),
            STR => w.str().map(Value::from),
            BIG => self.melt_big(w),
            SEEN => w.num().and_then(|n| *w.seen.get(n)?).map(|o| o.into()),
            DATE => w.f64().map(|d| self.born(w, Obj::new(Some(self.p.date), Kind::Date(d), 0)).into()),
            OBJ => {
                let o = self.born(w, Obj::new(Some(self.p.object), Kind::Plain, 0));
                self.melt_names(w, o)?
            }
            ARR => self.melt_array(w)?,
            MAP | SET => self.melt_coll(w, *tag == MAP)?,
            VIEW | DATA => self.melt_view(w, *tag == VIEW)?,
            ERR => self.melt_error(w)?,
            t => self.melt_rare(w, t)?,
        })
    }
    /// Quelli rari a parte: la pila di chi scende in un valore profondo resta corta.
    #[inline(never)]
    fn melt_rare(&mut self, w: &mut Melt, tag: u8) -> Result<Option<Value>, Value> {
        Ok(match tag {
            RE => {
                let (Some(p), Some(f)) = (w.str().map(String::from), w.str().map(String::from)) else { return Ok(None) };
                let Ok(r) = Regex::new(&p, &f, self.limit()) else { return Ok(None) };
                let o = self.new_regex(Rc::new(r), None);
                self.temps.push(o);
                w.seen.push(Some(o));
                Some(o.into())
            }
            BUF => {
                let Some(b) = w.num().and_then(|n| w.b.split_off(..n)) else { return Ok(None) };
                self.room(b.len(), FULL)?;
                self.host.doc.toil(b.len() / 256);
                let o = self.new_buf(b.to_vec());
                self.temps.push(o);
                w.seen.push(Some(o));
                Some(o.into())
            }
            PRIM => {
                let at = w.seen.len();
                w.seen.push(None);
                let v = self.melt(w)?;
                let o = self.to_object(&v)?;
                self.temps.push(o);
                w.seen[at] = Some(o);
                Some(o.into())
            }
            HOST => {
                let Some(class) = w.str().map(String::from) else { return Ok(None) };
                let at = w.seen.len();
                w.seen.push(None);
                let parts = self.melt(w)?;
                self.publisher(&class)?;
                let Some(f) = self.helper(&[">", &class].concat()) else { return Ok(None) };
                let parts = self.list(&parts)?;
                let v = self.call(&f, &Value::Undef, &parts)?;
                self.hold(&v);
                w.seen[at] = v.obj();
                Some(v)
            }
            _ => None,
        })
    }
    fn melt_big(&mut self, w: &mut Melt) -> Option<Value> {
        let neg = *w.b.split_off_first()? != 0;
        let n = w.num()?.checked_mul(4)?;
        let m = w.b.split_off(..n)?.chunks_exact(4).map(|d| u32::from_le_bytes([d[0], d[1], d[2], d[3]])).collect();
        Some(Value::Big(Rc::new(Big::of(neg, m))))
    }
    fn melt_names(&mut self, w: &mut Melt, o: O) -> Result<Option<Value>, Value> {
        loop {
            let n = match w.num() {
                Some(0) => return Ok(Some(o.into())),
                Some(n) => n - 1,
                None => return Ok(None),
            };
            let Some(k) = w.b.split_off(..n).and_then(|b| core::str::from_utf8(b).ok()) else { return Ok(None) };
            let a = self.atoms.get(k);
            let k = Self::key_of(a);
            let v = self.melt(w)?;
            self.put_own(o, &k, v, WEC);
        }
    }
    fn melt_array(&mut self, w: &mut Melt) -> Result<Option<Value>, Value> {
        let (Some(len), Some(n)) = (w.num(), w.num()) else { return Ok(None) };
        if n > w.b.len() || len < n || len > u32::MAX as usize {
            return Ok(None);
        }
        self.room(n * 16, FULL)?;
        let o = self.born(w, Obj::new(Some(self.p.array), Kind::Array(if len > n { len as u32 } else { 0 }), 0));
        self.heap.since += n / 2;
        let mut v = Vec::with_capacity(n);
        for _ in 0..n {
            if w.b.first() == Some(&HOLE) {
                w.b.split_off_first();
                v.push(Value::Hole);
            } else {
                v.push(self.melt(w)?);
            }
        }
        self.heap[o].elems = v;
        self.melt_names(w, o)
    }
    fn melt_coll(&mut self, w: &mut Melt, map: bool) -> Result<Option<Value>, Value> {
        let Some(n) = w.num().filter(|n| *n <= w.b.len()) else { return Ok(None) };
        self.room(n * 104, FULL)?;
        let (p, c) = if map { (self.p.map, Kind::Map(Default::default())) } else { (self.p.set, Kind::Set(Default::default())) };
        let o = self.born(w, Obj::new(Some(p), c, 0));
        for _ in 0..if map { n / 2 } else { n } {
            let k = self.melt(w)?;
            let v = if map { self.melt(w)? } else { k.clone() };
            if let Kind::Map(c) | Kind::Set(c) = &mut self.heap[o].kind {
                c.set(k, v);
            }
        }
        Ok(Some(o.into()))
    }
    fn melt_view(&mut self, w: &mut Melt, view: bool) -> Result<Option<Value>, Value> {
        let Some(ty) = w.b.split_off_first().filter(|t| (**t as usize) < TYPES.len()) else { return Ok(None) };
        let (Some(off), Some(len)) = (w.num(), w.num()) else { return Ok(None) };
        let at = w.seen.len();
        w.seen.push(None);
        let Value::Obj(buf) = self.melt(w)? else { return Ok(None) };
        let size = if view { TYPES[*ty as usize].1 } else { 1 };
        let Kind::Buf(b) = &self.heap[buf].kind else { return Ok(None) };
        // un buffer ceduto prima di arrivare qui lascia una vista vuota
        let n = b.as_ref().map_or(usize::MAX, |b| b.len());
        if off % size != 0 || len.checked_mul(size).and_then(|x| x.checked_add(off)).is_none_or(|end| end > n) {
            return Ok(None);
        }
        let x = View { buf, ty: *ty, off, len };
        let ob = if view { Obj::new(Some(self.typed_protos[*ty as usize]), Kind::View(x), EXOTIC) } else { Obj::new(Some(self.p.dataview), Kind::Data(x), 0) };
        let o = self.alloc(ob);
        self.temps.push(o);
        w.seen[at] = Some(o);
        Ok(Some(o.into()))
    }
    fn melt_error(&mut self, w: &mut Melt) -> Result<Option<Value>, Value> {
        let Some([kind, has]) = w.b.split_off(..2) else { return Ok(None) };
        let Some(name) = ERRORS.get(*kind as usize) else { return Ok(None) };
        let o = self.born(w, Obj::new(Some(self.p.error_of(name)), Kind::Error, 0));
        for (i, k) in ["message", "stack"].into_iter().enumerate() {
            if has >> i & 1 != 0 {
                let Some(s) = w.str().map(Value::from) else { return Ok(None) };
                self.set_raw(o, k, s, WC);
            } else if i == 1 {
                self.set_raw(o, k, Value::Undef, WC);
            }
        }
        if has & 4 != 0 {
            let v = self.melt(w)?;
            self.set_raw(o, "cause", v, WC);
        }
        Ok(Some(o.into()))
    }

    // ── Oggetti che passano di mano ───────────────────────────────────────────────────────

    /// Si possono cedere tutti, una volta sola?
    fn movable(&mut self, v: &[Value], who: &str) -> Result<(), Value> {
        let mut had = BTreeSet::new();
        for (i, x) in v.iter().enumerate() {
            let why = match x.obj() {
                Some(o) if matches!(self.heap[o].kind, Kind::Buf(None)) => brief!("ArrayBuffer at index {i} is already detached."),
                Some(o) if matches!(self.heap[o].kind, Kind::Buf(_)) || self.made_by(o).is_some_and(|c| c == "MessagePort") => match (had.insert(o.n()), &self.heap[o].kind) {
                    (true, _) => continue,
                    (_, Kind::Buf(_)) => brief!("ArrayBuffer at index {i} is a duplicate of an earlier ArrayBuffer."),
                    _ => brief!("Message port at index {i} is a duplicate of an earlier port."),
                },
                _ => brief!("Value at index {i} does not have a transferable type."),
            };
            return self.dom_error("DataCloneError", &brief!("{who}: {why}"));
        }
        Ok(())
    }
    /// Quello che riceve chi sta dall'altra parte: una porta è la stessa, un buffer passa col suo contenuto e qui resta vuoto.
    fn hand_over(&mut self, v: &Value) -> Value {
        let Value::Obj(o) = v else { return Value::Undef };
        match &mut self.heap[*o].kind {
            Kind::Buf(b) => {
                let b = b.take().unwrap_or_default();
                self.new_buf(b).into()
            }
            _ => v.clone(),
        }
    }
}

/// Una copia per chi sta nello stesso interprete: valore, oggetti ceduti, inizio del messaggio d'errore.
pub fn copy(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let (pass, who) = (it.list(arg(a, 1))?, it.arg_str(a, 2)?);
    it.movable(&pass, who.as_str())?;
    let b = it.freeze(arg(a, 0), &pass, who.as_str())?;
    let got: Vec<Value> = pass.iter().map(|v| it.hand_over(v)).collect();
    it.thaw(&b, &got)
}
/// I byte di una copia per un altro interprete: valore, porte (di là ne nascono altre), buffer ceduti, inizio del messaggio.
pub fn pack(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let (ports, bufs, who) = (it.list(arg(a, 1))?, it.list(arg(a, 2))?, it.arg_str(a, 3)?);
    it.movable(&[&ports[..], &bufs[..]].concat(), who.as_str())?;
    let b = it.freeze(arg(a, 0), &ports, who.as_str())?;
    bufs.iter().for_each(|v| drop(it.hand_over(v)));
    Ok(it.new_view(U8, b))
}
/// Il valore di `pack`, con le porte nuove al posto di quelle di là.
pub fn unpack(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let got = it.list(arg(a, 1))?;
    let n = it.bytes_of(arg(a, 0)).map_or(0, |b| b.len());
    it.room(n, FULL)?;
    let b = it.bytes_of(arg(a, 0)).map_or(Vec::new(), |b| b.to_vec());
    it.thaw(&b, &got)
}
