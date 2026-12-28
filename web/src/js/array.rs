//! `Array`: le funzioni che non chiamano altre funzioni. Quelle con una funzione per argomento (`map`, `sort`…)
//! sono in `prelude.js`, così girano nella macchina senza usare la pila di Rust.
use super::coll::Iter;
use super::value::*;
use super::*;
use alloc::vec::Vec;

/// Indice relativo (negativo = dalla fine) fra 0 e `n`; `undefined` vale `def`.
pub fn rel(it: &mut Interp, v: &Value, n: usize, def: usize) -> Result<usize, Value> {
    Ok(match v {
        Value::Undef => def,
        Value::Int(i) if *i >= 0 => (*i as usize).min(n),
        v => {
            let i = it.to_int(v)?;
            if i < 0.0 { (n as f64 + i).max(0.0) as usize } else { i.min(n as f64) as usize }
        }
    })
}

impl Interp {
    /// Chiave di un indice qualunque, anche oltre quelli degli array.
    pub fn idx_key(&mut self, i: usize) -> Key {
        if (i as u64) < NO_IDX as u64 { Key::I(i as u32) } else { Key::S(self.atoms.get(&num_str(i as f64))) }
    }
    /// Un array senza sorprese: tutto in `elems`, i buchi valgono `undefined`.
    pub fn dense(&self, o: O) -> bool {
        let ob = &self.heap[o];
        matches!(ob.kind, Kind::Array(_))
            && ob.flags & (SPARSE | EXOTIC) == 0
            && ob.proto == Some(self.p.array)
            && !self.odd_idx
            && ob.elems.len() == self.len_of(o) as usize
            && self.heap[self.p.array].elems.is_empty()
            && self.heap[self.p.object].elems.is_empty()
    }
    /// Come `dense`, e si può anche cambiare.
    fn open(&self, o: O) -> bool {
        self.dense(o) && self.heap[o].flags & (NOEXT | ELRO | ELNC | LENRO) == 0
    }
    /// Gli elementi di un oggetto con `length`, per `apply` e simili.
    pub fn array_like(&mut self, v: &Value) -> Result<Vec<Value>, Value> {
        let Value::Obj(o) = v else { return self.fail("TypeError", "CreateListFromArrayLike called on non-object") };
        if self.dense(*o) {
            return Ok(self.heap[*o].elems.iter().map(|v| v.clone().or_undef()).collect());
        }
        let n = self.length(*o)?;
        if n > 1 << 20 {
            return self.fail("RangeError", "Invalid array length");
        }
        self.room(n * 48, "Invalid array length")?;
        (0..n).map(|i| self.at(*o, i)).collect()
    }
    /// La classe con cui creare un risultato (`constructor` e poi `Symbol.species`).
    pub fn species_or(&mut self, o: &Value, def: Value) -> Res {
        let c = self.get(o, "constructor")?;
        if c.is_undef() || strict_eq(&c, &def) && self.own_species(&c) {
            return Ok(def);
        }
        if c.obj().is_none() {
            return self.fail("TypeError", "object.constructor is not an object");
        }
        let s = self.get(&c, "@@species")?;
        if s.is_nil() {
            return Ok(def);
        }
        if !self.is_ctor(&s) {
            return self.fail("TypeError", "object.constructor[Symbol.species] is not a constructor");
        }
        Ok(s)
    }
    /// `Symbol.species` di serie: torna `this`.
    fn own_species(&self, c: &Value) -> bool {
        matches!(c, Value::Obj(o) if matches!(self.heap[*o].props.get(&self.n.species), Some(Prop { v: Value::Acc(Some(g), _), .. }) if matches!(self.heap[*g].kind, Kind::Native(d) if d.0 == "get @@species")))
    }
    pub fn species(&mut self, o: &Value, def: fn(&Protos) -> O) -> Res {
        let def = def(&self.p).into();
        self.species_or(o, def)
    }
    /// `ArraySpeciesCreate`
    fn species_array(&mut self, o: O, n: usize) -> Result<O, Value> {
        let mut c = Value::Undef;
        if self.is_array(&o.into())? {
            c = self.get(&o.into(), "constructor")?;
            if c.obj() == Some(self.p.array_ctor) && self.own_species(&c) {
                c = Value::Undef;
            } else if c.obj().is_some() {
                c = self.get(&c, "@@species")?;
                if let Value::Null = c {
                    c = Value::Undef;
                }
            }
        }
        if c.is_undef() {
            if n as u64 > NO_IDX as u64 {
                return self.fail("RangeError", "Invalid array length");
            }
            let a = self.new_array(Vec::new());
            let a = a.obj().unwrap_or(o);
            self.heap[a].kind = Kind::Array(n as u32);
            return Ok(a);
        }
        if !self.is_ctor(&c) {
            return self.fail("TypeError", "object.constructor[Symbol.species] is not a constructor");
        }
        Ok(self.construct(&c, &[n.into()], None)?.obj().unwrap_or(o))
    }
    fn put_len(&mut self, o: O, n: usize) -> Result<(), Value> {
        if self.open(o) && n == self.heap[o].elems.len() {
            return Ok(());
        }
        let k = Key::S(self.atoms.get("length"));
        self.set_v(&o.into(), &k, n.into(), true)
    }
    fn at(&mut self, o: O, i: usize) -> Res {
        self.tick()?;
        let k = self.idx_key(i);
        self.get_k(o, &k, &o.into())
    }
    /// L'elemento, se c'è.
    fn at_has(&mut self, o: O, i: usize) -> Result<Option<Value>, Value> {
        self.tick()?;
        let k = self.idx_key(i);
        if self.has_k(o, &k)? { self.get_k(o, &k, &o.into()).map(Some) } else { Ok(None) }
    }
    fn put_at(&mut self, o: O, i: usize, v: Value) -> Result<(), Value> {
        self.tick()?;
        let k = self.idx_key(i);
        self.set_v(&o.into(), &k, v, true)
    }
    fn cut_at(&mut self, o: O, i: usize) -> Result<(), Value> {
        self.delete(&o.into(), &i.into(), true).map(|_| ())
    }
    /// Un elenco vuoto con il posto per `n` valori.
    fn places(&mut self, n: usize) -> Result<Vec<Value>, Value> {
        self.room(n * 16, "Invalid array length")?;
        Ok(Vec::with_capacity(n.min(1 << 24)))
    }
    /// Sposta un elemento, buchi compresi.
    fn shift_at(&mut self, o: O, from: usize, to: usize) -> Result<(), Value> {
        match self.at_has(o, from)? {
            Some(v) => self.put_at(o, to, v),
            None => self.cut_at(o, to),
        }
    }
}

fn array(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let p = match it.nt {
        Some(nt) => it.proto_from(nt, |p| p.array)?,
        None => it.p.array,
    };
    let r = if a.len() == 1 && a[0].as_num().is_some() { Vec::new() } else { a.to_vec() };
    let v = it.new_array(r);
    if let Value::Obj(o) = v {
        it.heap[o].proto = Some(p);
        if let (Some(n), 1) = (arg(a, 0).as_num(), a.len()) {
            if n as u32 as f64 != n {
                return it.fail("RangeError", "Invalid array length");
            }
            // i buchi si creano davvero solo se sono pochi
            if n <= 4096.0 {
                it.heap[o].elems.resize(n as usize, Value::Hole);
            }
            it.heap[o].kind = Kind::Array(n as u32);
        }
    }
    Ok(v)
}
fn is_array(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    it.is_array(arg(a, 0)).map(Value::Bool)
}
fn of(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    if !it.is_ctor(t) || t.obj() == Some(it.p.array_ctor) {
        return Ok(it.new_array(a.to_vec()));
    }
    let Value::Obj(o) = it.construct(t, &[a.len().into()], None)? else { return Ok(Value::Undef) };
    for (i, v) in a.iter().enumerate() {
        it.create(o, &Key::I(i as u32), v.clone())?;
    }
    it.put_len(o, a.len())?;
    Ok(o.into())
}

fn push(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    if let Value::Obj(o) = t {
        if it.open(*o) {
            it.grow(*o, a.len())?;
            let e = &mut it.heap[*o].elems;
            e.extend_from_slice(a);
            return Ok(e.len().into());
        }
    }
    let o = it.to_object(t)?;
    let n = it.length(o)?;
    if n as f64 + a.len() as f64 > 9007199254740991.0 {
        return it.fail("TypeError", "Pushing elements past the maximum array-like length");
    }
    for (i, v) in a.iter().enumerate() {
        it.put_at(o, n + i, v.clone())?;
    }
    it.put_len(o, n + a.len())?;
    Ok((n + a.len()).into())
}
fn pop(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    let o = it.to_object(t)?;
    if it.open(o) {
        let v = it.heap[o].elems.pop().unwrap_or_default().or_undef();
        it.heap[o].kind = Kind::Array(0);
        return Ok(v);
    }
    let n = it.length(o)?;
    if n == 0 {
        it.put_len(o, 0)?;
        return Ok(Value::Undef);
    }
    let v = it.at(o, n - 1)?;
    it.cut_at(o, n - 1)?;
    it.put_len(o, n - 1)?;
    Ok(v)
}
fn shift(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    let o = it.to_object(t)?;
    if it.open(o) && !it.heap[o].elems.is_empty() {
        let v = it.heap[o].elems.remove(0).or_undef();
        it.heap[o].kind = Kind::Array(0);
        return Ok(v);
    }
    let n = it.length(o)?;
    if n == 0 {
        it.put_len(o, 0)?;
        return Ok(Value::Undef);
    }
    let v = it.at(o, 0)?;
    for i in 1..n {
        it.shift_at(o, i, i - 1)?;
    }
    it.cut_at(o, n - 1)?;
    it.put_len(o, n - 1)?;
    Ok(v)
}
fn unshift(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let o = it.to_object(t)?;
    if it.open(o) {
        it.grow(o, a.len())?;
        it.heap[o].elems.splice(0..0, a.iter().cloned());
        return Ok(it.heap[o].elems.len().into());
    }
    let (n, m) = (it.length(o)?, a.len());
    if m > 0 {
        if n as f64 + m as f64 > 9007199254740991.0 {
            return it.fail("TypeError", "Invalid array length");
        }
        for i in (0..n).rev() {
            it.shift_at(o, i, i + m)?;
        }
        for (i, v) in a.iter().enumerate() {
            it.put_at(o, i, v.clone())?;
        }
    }
    it.put_len(o, n + m)?;
    Ok((n + m).into())
}
fn slice(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let o = it.to_object(t)?;
    let n = it.length(o)?;
    let i = rel(it, arg(a, 0), n, 0)?;
    let j = rel(it, arg(a, 1), n, n)?.max(i);
    let r = it.species_array(o, j - i)?;
    if it.dense(o) && it.dense_new(r) && j <= it.heap[o].elems.len() {
        let v = it.heap[o].elems[i..j].to_vec();
        it.fill_new(r, v);
        return Ok(r.into());
    }
    let mut at = 0;
    for k in i..j {
        if let Some(v) = it.at_has(o, k)? {
            let key = it.idx_key(at);
            it.create(r, &key, v)?;
        }
        at += 1;
    }
    it.put_len(r, at)?;
    Ok(r.into())
}
impl Interp {
    /// Un array appena creato da `species_array`, ancora vuoto.
    fn dense_new(&self, o: O) -> bool {
        let ob = &self.heap[o];
        matches!(ob.kind, Kind::Array(_)) && ob.elems.is_empty() && ob.proto == Some(self.p.array) && ob.flags == 0
    }
    fn fill_new(&mut self, o: O, v: Vec<Value>) {
        self.heap.since += v.len() / 2;
        self.heap[o].kind = Kind::Array(v.len() as u32);
        self.heap[o].elems = v;
    }
}
fn splice(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let o = it.to_object(t)?;
    let n = it.length(o)?;
    let i = rel(it, arg(a, 0), n, 0)?;
    let del = match a.len() {
        0 => 0,
        1 => n - i,
        _ => it.to_int(&a[1])?.clamp(0.0, (n - i) as f64) as usize,
    };
    let new = a.get(2..).unwrap_or(&[]);
    if (n - del) as f64 + new.len() as f64 > 9007199254740991.0 {
        return it.fail("TypeError", "Invalid array length");
    }
    let r = it.species_array(o, del)?;
    if it.open(o) && it.dense_new(r) && it.heap[o].elems.len() == n {
        it.grow(o, new.len())?;
        let v = it.heap[o].elems.splice(i..i + del, new.iter().cloned()).collect();
        it.heap[o].kind = Kind::Array(0);
        it.fill_new(r, v);
        return Ok(r.into());
    }
    for k in 0..del {
        if let Some(v) = it.at_has(o, i + k)? {
            let key = it.idx_key(k);
            it.create(r, &key, v)?;
        }
    }
    it.put_len(r, del)?;
    let m = new.len();
    if m < del {
        for k in i..n - del {
            it.shift_at(o, k + del, k + m)?;
        }
        for k in (n - del + m..n).rev() {
            it.cut_at(o, k)?;
        }
    } else if m > del {
        for k in (i..n - del).rev() {
            it.shift_at(o, k + del, k + m)?;
        }
    }
    for (k, v) in new.iter().enumerate() {
        it.put_at(o, i + k, v.clone())?;
    }
    it.put_len(o, n - del + m)?;
    Ok(r.into())
}
fn concat(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let o = it.to_object(t)?;
    let r = it.species_array(o, 0)?;
    let mut n = 0;
    for v in [Value::Obj(o)].iter().chain(a) {
        let mut spread = false;
        if let Value::Obj(x) = v {
            let s = it.get(v, "@@isConcatSpreadable")?;
            spread = if s.is_undef() { it.is_array(v)? } else { truthy(&s) };
            if spread {
                let m = it.length(*x)?;
                if n as f64 + m as f64 > 9007199254740991.0 {
                    return it.fail("TypeError", "Invalid array length");
                }
                if *x != r && it.dense(*x) && it.dense(r) && it.heap[r].elems.len() == n {
                    it.grow(r, m)?;
                    let e = core::mem::take(&mut it.heap[*x].elems);
                    it.heap[r].elems.extend_from_slice(&e);
                    it.heap[*x].elems = e;
                } else {
                    for i in 0..m {
                        if let Some(y) = it.at_has(*x, i)? {
                            let k = it.idx_key(n + i);
                            it.create(r, &k, y)?;
                        }
                    }
                }
                n += m;
            }
        }
        if !spread {
            let k = it.idx_key(n);
            it.create(r, &k, v.clone())?;
            n += 1;
        }
    }
    it.put_len(r, n)?;
    Ok(r.into())
}
pub fn join_with(it: &mut Interp, o: O, n: usize, sep: &Str, local: bool) -> Res {
    // un array dentro se stesso vale ""
    if it.joining.contains(&o) {
        return Ok("".into());
    }
    it.joining.push(o);
    let mut s = String::new();
    let mut err = None;
    for i in 0..n {
        if i > 0 {
            s.push_str(sep.as_str());
        }
        let len = s.len() + sep.bytes();
        let r = it.at(o, i).and_then(|v| if v.is_nil() { Ok(None) } else { Ok(Some(if local { it.invoke(&v, "toLocaleString", &[])? } else { v })) }).and_then(|v| v.map(|v| it.to_str(&v)).transpose()).and_then(|x| it.fits(len + x.as_ref().map_or(0, |x| x.bytes())).map(|_| x));
        match r {
            Ok(Some(x)) => s.push_str(x.as_str()),
            Ok(None) => {}
            Err(e) => {
                err = Some(e);
                break;
            }
        }
    }
    it.joining.pop();
    match err {
        Some(e) => Err(e),
        None => Ok(s.into()),
    }
}
fn join(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let o = it.to_object(t)?;
    let n = it.length(o)?;
    let sep = if arg(a, 0).is_undef() { ",".into() } else { it.to_str(arg(a, 0))? };
    join_with(it, o, n, &sep, false)
}
pub fn to_string(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    let o = it.to_object(t)?;
    let f = it.get(&o.into(), "join")?;
    if it.is_callable(&f) { it.call(&f, &o.into(), &[]) } else { object::to_string(it, &o.into(), &[]) }
}
pub fn to_locale_string(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    let o = it.to_object(t)?;
    let n = it.length(o)?;
    join_with(it, o, n, &",".into(), true)
}
fn reverse(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    let o = it.to_object(t)?;
    if it.open(o) {
        it.heap[o].elems.reverse();
        return Ok(o.into());
    }
    let n = it.length(o)?;
    for i in 0..n / 2 {
        let j = n - 1 - i;
        let (x, y) = (it.at_has(o, i)?, it.at_has(o, j)?);
        let some = x.is_some() || y.is_some();
        match y {
            Some(y) => it.put_at(o, i, y)?,
            None if some => it.cut_at(o, i)?,
            None => {}
        }
        match x {
            Some(x) => it.put_at(o, j, x)?,
            None if some => it.cut_at(o, j)?,
            None => {}
        }
    }
    Ok(o.into())
}
fn index_of(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let o = it.to_object(t)?;
    let n = it.length(o)?;
    if n == 0 {
        return Ok(Value::Int(-1));
    }
    let i = rel(it, arg(a, 1), n, 0)?;
    if it.dense(o) {
        let e = &it.heap[o].elems;
        return Ok((i..e.len()).find(|i| strict_eq(&e[*i], arg(a, 0))).map_or(Value::Int(-1), Value::from));
    }
    for i in i..n {
        if it.at_has(o, i)?.is_some_and(|v| strict_eq(&v, arg(a, 0))) {
            return Ok(i.into());
        }
    }
    Ok(Value::Int(-1))
}
fn last_index_of(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let o = it.to_object(t)?;
    let n = it.length(o)?;
    if n == 0 {
        return Ok(Value::Int(-1));
    }
    let i = if a.len() > 1 { it.to_int(&a[1])? } else { n as f64 - 1.0 };
    let i = if i < 0.0 { i + n as f64 } else { i.min(n as f64 - 1.0) };
    if i < 0.0 {
        return Ok(Value::Int(-1));
    }
    for i in (0..=i as usize).rev() {
        if it.at_has(o, i)?.is_some_and(|v| strict_eq(&v, arg(a, 0))) {
            return Ok(i.into());
        }
    }
    Ok(Value::Int(-1))
}
fn includes(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let o = it.to_object(t)?;
    let n = it.length(o)?;
    if n == 0 {
        return Ok(false.into());
    }
    for i in rel(it, arg(a, 1), n, 0)?..n {
        let v = it.at(o, i)?;
        if same_value(&v, arg(a, 0), true) {
            return Ok(true.into());
        }
    }
    Ok(false.into())
}
fn at(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let o = it.to_object(t)?;
    let n = it.length(o)? as f64;
    let i = it.to_int(arg(a, 0))?;
    let i = if i < 0.0 { i + n } else { i };
    if i < 0.0 || i >= n { Ok(Value::Undef) } else { it.at(o, i as usize) }
}
fn fill(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let o = it.to_object(t)?;
    let n = it.length(o)?;
    let i = rel(it, arg(a, 1), n, 0)?;
    let j = rel(it, arg(a, 2), n, n)?;
    if it.open(o) && j <= it.heap[o].elems.len() {
        for x in it.heap[o].elems.iter_mut().take(j).skip(i) {
            *x = arg(a, 0).clone();
        }
        return Ok(o.into());
    }
    for i in i..j {
        it.put_at(o, i, arg(a, 0).clone())?;
    }
    Ok(o.into())
}
fn copy_within(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let o = it.to_object(t)?;
    let n = it.length(o)?;
    let to = rel(it, arg(a, 0), n, 0)?;
    let i = rel(it, arg(a, 1), n, 0)?;
    let j = rel(it, arg(a, 2), n, n)?;
    let c = j.saturating_sub(i).min(n - to);
    for k in 0..c {
        let k = if i < to && to < i + c { c - 1 - k } else { k };
        it.shift_at(o, i + k, to + k)?;
    }
    Ok(o.into())
}
/// Schiaccia gli array annidati fino a `depth`.
fn flat(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let o = it.to_object(t)?;
    let n = it.length(o)?;
    let depth = if arg(a, 0).is_undef() { 1.0 } else { it.to_int(arg(a, 0))? };
    let r = it.species_array(o, 0)?;
    let mut st = alloc::vec![(o, 0, n, depth)];
    let mut at = 0;
    while let Some((o, i, n, d)) = st.pop() {
        if i >= n {
            continue;
        }
        st.push((o, i + 1, n, d));
        let Some(v) = it.at_has(o, i)? else { continue };
        match v {
            Value::Obj(x) if d >= 1.0 && it.is_array(&v)? => {
                if st.len() > 5000 {
                    return it.fail("RangeError", "Maximum call stack size exceeded");
                }
                let m = it.length(x)?;
                st.push((x, 0, m, d - 1.0));
            }
            v => {
                let k = it.idx_key(at);
                it.create(r, &k, v)?;
                at += 1;
            }
        }
    }
    Ok(r.into())
}
/// Una copia semplice, con i buchi riempiti di `undefined`.
fn plain(it: &mut Interp, t: &Value) -> Result<(O, usize, Vec<Value>), Value> {
    let o = it.to_object(t)?;
    let n = it.length(o)?;
    if n as u64 > NO_IDX as u64 {
        return it.fail("RangeError", "Invalid array length");
    }
    Ok((o, n, it.places(n)?))
}
fn to_reversed(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    let (o, n, mut v) = plain(it, t)?;
    for i in (0..n).rev() {
        v.push(it.at(o, i)?);
    }
    Ok(it.new_array(v))
}
fn to_spliced(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let o = it.to_object(t)?;
    let n = it.length(o)?;
    let i = rel(it, arg(a, 0), n, 0)?;
    let del = match a.len() {
        0 => 0,
        1 => n - i,
        _ => it.to_int(&a[1])?.clamp(0.0, (n - i) as f64) as usize,
    };
    let new = a.get(2..).unwrap_or(&[]);
    let m = (n - del) as f64 + new.len() as f64;
    if m > 9007199254740991.0 {
        return it.fail("TypeError", "Invalid array length");
    }
    if m > NO_IDX as f64 {
        return it.fail("RangeError", "Invalid array length");
    }
    let mut v = it.places(m as usize)?;
    for k in 0..i {
        v.push(it.at(o, k)?);
    }
    v.extend_from_slice(new);
    for k in i + del..n {
        v.push(it.at(o, k)?);
    }
    Ok(it.new_array(v))
}
fn with(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let o = it.to_object(t)?;
    let n = it.length(o)?;
    let i = it.to_int(arg(a, 0))?;
    let i = if i < 0.0 { i + n as f64 } else { i };
    if i < 0.0 || i >= n as f64 {
        return it.fail("RangeError", "Invalid index");
    }
    let (_, _, mut v) = plain(it, t)?;
    for k in 0..n {
        v.push(if k == i as usize { arg(a, 1).clone() } else { it.at(o, k)? });
    }
    Ok(it.new_array(v))
}
fn iter<const K: u8>(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    let o = it.to_object(t)?;
    Ok(it.new_iter(it.p.array_iterator, Iter::Array(Some(o), 0, K)))
}

// ── Per il preludio ───────────────────────────────────────────────────────────────────────────

pub fn len(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let o = it.to_object(arg(a, 0))?;
    it.length(o).map(Value::from)
}
pub fn species(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let o = it.to_object(arg(a, 0))?;
    let n = it.to_len(arg(a, 1))?;
    it.species_array(o, n).map(Value::Obj)
}
/// I valori presenti e definiti dei primi `a[2]`, quanti `undefined`; con `all` i buchi contano come `undefined`.
pub fn gather(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let (o, n, all) = (it.to_object(arg(a, 0))?, it.to_len(arg(a, 2))?, truthy(arg(a, 1)));
    if n as u64 > NO_IDX as u64 {
        return it.fail("RangeError", "Invalid array length");
    }
    let mut v = it.places(n)?;
    let mut undef = 0;
    for i in 0..n {
        match if all { it.at(o, i).map(Some) } else { it.at_has(o, i) }? {
            Some(Value::Undef) => undef += 1,
            Some(x) => v.push(x),
            None => {}
        }
    }
    let v = it.new_array(v);
    Ok(it.new_array(alloc::vec![v, Value::Int(undef)]))
}
/// Ordina i valori di un array del preludio come testi.
pub fn sort_text(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let Value::Obj(o) = arg(a, 0) else { return Ok(Value::Undef) };
    it.room(it.heap[*o].elems.len() * 32, "Invalid array length")?;
    let v = core::mem::take(&mut it.heap[*o].elems);
    v.iter().for_each(|x| it.hold(x));
    let mut k = Vec::with_capacity(v.len());
    for x in v {
        it.tick()?;
        k.push((it.to_str(&x)?, x));
    }
    k.sort_by(|a, b| str_cmp(&a.0, &b.0));
    it.heap[*o].elems = k.into_iter().map(|x| x.1).collect();
    Ok(a[0].clone())
}
/// Rimette i valori ordinati, poi gli `undefined`, poi i buchi.
pub fn scatter(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let (Value::Obj(o), Value::Obj(v)) = (arg(a, 0), arg(a, 1)) else { return Ok(Value::Undef) };
    let (undef, n) = (it.to_len(arg(a, 2))?, it.to_len(arg(a, 3))?);
    let v = it.heap[*v].elems.clone();
    let m = v.len() + undef;
    if it.open(*o) && it.heap[*o].elems.len() == n && m == n {
        let e = &mut it.heap[*o].elems;
        *e = v;
        e.resize(n, Value::Undef);
        return Ok(a[0].clone());
    }
    for (i, x) in v.into_iter().chain((0..undef).map(|_| Value::Undef)).enumerate() {
        it.put_at(*o, i, x)?;
    }
    for i in m..n {
        it.cut_at(*o, i)?;
    }
    Ok(a[0].clone())
}
/// I valori di `a[0]`, da scorrere con il suo metodo `a[1]`.
pub fn list(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let mut s = match arg(a, 0) {
        Value::Obj(o) if it.plain_array(*o) => it.steps(&a[0])?,
        v => it.steps_from(v, arg(a, 1))?,
    };
    let v = it.collect(&mut s)?;
    Ok(it.new_array(v))
}

pub static CTOR: Def = Def("Array", 1, array);
pub static STATIC: &[Def] = &[Def("isArray", 1, is_array), Def("of", 0, of)];
pub static VALUES: Def = Def("values", 0, iter::<1>);
pub static TO_STRING: Def = Def("toString", 0, to_string);
pub static PROTO: &[Def] = &[
    Def("at", 1, at), Def("concat", 1, concat), Def("copyWithin", 2, copy_within), Def("fill", 1, fill), Def("lastIndexOf", 1, last_index_of), Def("pop", 0, pop), Def("push", 1, push),
    Def("reverse", 0, reverse), Def("shift", 0, shift), Def("unshift", 1, unshift), Def("slice", 2, slice), Def("splice", 2, splice), Def("includes", 1, includes), Def("indexOf", 1, index_of),
    Def("join", 1, join), Def("keys", 0, iter::<0>), Def("entries", 0, iter::<2>), Def("flat", 0, flat), Def("toLocaleString", 0, to_locale_string), Def("toReversed", 0, to_reversed),
    Def("toSpliced", 2, to_spliced), Def("with", 2, with),
];
