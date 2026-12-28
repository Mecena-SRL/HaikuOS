//! Moduli ES: grafo delle dipendenze, legami vivi, `await` di primo livello e `import()`. Il motore chiede gli
//! indirizzi in `Loader::wants`, chi lo ospita porta i testi con `module_text`.
use super::parse::{Export, ModInfo, MODULES};
use super::value::*;
use super::*;
use alloc::vec::Vec;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum St {
    /// Il testo non è ancora arrivato.
    #[default]
    Wait,
    Ready,
    /// Collegato: le importazioni puntano alle variabili vere.
    Linked,
    /// Visita in corso.
    Run,
    /// Aspetta un `await`, suo o di un modulo che ha chiesto.
    Async,
    Done,
}

#[derive(Default)]
pub struct Mod {
    url: String,
    json: bool,
    st: St,
    info: Rc<ModInfo>,
    /// I moduli chiesti, nell'ordine di `info.reqs`.
    deps: Vec<usize>,
    code: Option<Rc<Code>>,
    /// Il quadro fermo dopo le dichiarazioni.
    gen: Option<O>,
    env: Option<O>,
    /// Posto nell'ambiente delle variabili esportabili.
    names: Props,
    /// `import * as x`: l'oggetto, e un ambiente che lo contiene.
    ns: Option<(O, O)>,
    /// Non si è potuto leggere (`bad`; `lost`: non è arrivato), o è finito con un errore (`err`).
    bad: Option<Value>,
    lost: bool,
    err: Option<Value>,
    idx: u32,
    low: u32,
    root: usize,
    /// Turno fra i moduli che aspettano (0 = non aspetta) e quanti ne aspetta ancora.
    order: u32,
    pending: u32,
    parents: Vec<usize>,
    prom: Option<O>,
}

pub struct Loader {
    /// Dal nome scritto in un modulo e dal suo indirizzo all'indirizzo da scaricare.
    pub resolve: fn(&Interp, &str, &str) -> Option<String>,
    /// Testi da scaricare.
    pub wants: Vec<String>,
    /// Chi aspetta un modulo: promessa del suo spazio dei nomi.
    waiting: Vec<(usize, O)>,
    order: u32,
}

impl Default for Loader {
    fn default() -> Loader {
        Loader { resolve: join, wants: Vec::new(), waiting: Vec::new(), order: 0 }
    }
}
impl Loader {
    pub fn mark(&self, st: &mut Marks) {
        st.extend(self.waiting.iter().map(|x| x.1));
    }
    /// A quel modulo manca ancora qualche testo, suo o di quelli che importa?
    pub fn waits(&self, p: O) -> bool {
        self.waiting.iter().any(|x| x.1 == p)
    }
}
impl Mod {
    pub fn mark(&self, st: &mut Marks) {
        st.extend(self.gen.iter().chain(&self.env).chain(&self.prom));
        st.extend(self.ns.iter().flat_map(|x| [x.0, x.1]));
        self.bad.iter().chain(&self.err).for_each(|v| vm::mark(v, st));
        if let Some(c) = &self.code {
            Interp::mark_source(&c.src, st);
        }
    }
}

/// Indirizzi relativi, quando chi ospita non ha regole sue.
fn join(_: &Interp, name: &str, base: &str) -> Option<String> {
    if name.contains("://") {
        return Some(name.into());
    }
    if !name.starts_with("./") && !name.starts_with("../") && !name.starts_with('/') {
        return None;
    }
    let mut v: Vec<&str> = if name.starts_with('/') { Vec::new() } else { base.rsplit_once('/').map_or(Vec::new(), |b| b.0.split('/').collect()) };
    for p in name.split('/') {
        match p {
            "." => {}
            ".." => {
                v.pop();
            }
            p => v.push(p),
        }
    }
    Some(v.join("/"))
}

impl Interp {
    // ── Testi ─────────────────────────────────────────────────────────────────────────────

    fn module_at(&mut self, url: &str, json: bool) -> usize {
        if let Some(i) = self.modules.iter().position(|m| m.url == url && m.json == json) {
            return i;
        }
        self.modules.push(Mod { url: url.into(), json, ..Mod::default() });
        if !self.loader.wants.iter().any(|w| w == url) {
            self.loader.wants.push(url.into());
        }
        self.modules.len() - 1
    }
    /// Un modulo che servirà: il suo testo si chiede già adesso.
    pub fn module_load(&mut self, url: &str) {
        self.module_at(url, false);
    }
    /// L'errore di un modulo che non è arrivato? Lo viene a sapere solo chi l'ha chiesto.
    pub fn module_lost(&self, e: &Value) -> bool {
        self.modules.iter().any(|m| m.lost && m.bad.as_ref().and_then(|b| b.obj()) == e.obj())
    }
    fn module_url(&mut self, name: &str, base: &str) -> Result<String, Value> {
        match (self.loader.resolve)(self, name, base) {
            Some(u) => Ok(u),
            None => self.fail("TypeError", &brief!("Failed to resolve module specifier '{name}'")),
        }
    }
    /// È arrivato il testo di un modulo (o il motivo per cui non arriva).
    pub fn module_text(&mut self, url: &str, text: Result<&str, &str>) {
        self.loader.wants.retain(|w| w != url);
        for i in 0..self.modules.len() {
            if self.modules[i].url != url || self.modules[i].st != St::Wait {
                continue;
            }
            let r = match text {
                Ok(t) => self.read_module(i, t),
                Err(e) => self.fail("TypeError", e),
            };
            self.modules[i].st = St::Ready;
            (self.modules[i].bad, self.modules[i].lost) = (r.err(), text.is_err());
        }
        self.module_progress();
    }
    fn read_module(&mut self, i: usize, text: &str) -> Result<(), Value> {
        let url = self.modules[i].url.clone();
        if self.modules[i].json {
            let v = self.json_parse(&inside(text))?;
            let k = self.atoms.get("default");
            let env = self.one(v);
            let (mut info, m) = (ModInfo::default(), &mut self.modules[i]);
            info.exports.push(Export::Local(k.clone(), k.clone()));
            info.by.add(k.clone(), Value::Int(0), 0);
            m.names.add(k, Value::Int(0), 0);
            (m.info, m.env) = (info.into(), Some(env));
            return Ok(());
        }
        let (code, info) = self.compile(Self::source(&inside(text), &url), Goal::Module, None)?;
        let mut deps = Vec::new();
        if self.modules.len() + info.reqs.len() > MODULES {
            return self.fail("RangeError", "Too many modules");
        }
        for (n, json) in &info.reqs {
            let Some(u) = (self.loader.resolve)(self, n.as_str(), &url) else {
                return self.fail("TypeError", &brief!("Failed to resolve module specifier \"{n}\". Relative references must start with either \"/\", \"./\", or \"../\"."));
            };
            deps.push(self.module_at(&u, *json));
        }
        let m = &mut self.modules[i];
        code.evals.iter().rev().take(1).flat_map(|e| e.scope.names()).for_each(|(n, i)| m.names.add(n.clone(), Value::Int(i as i32), 0));
        (m.code, m.info, m.deps) = (Some(code), info.into(), deps);
        Ok(())
    }
    /// Un ambiente con un valore solo.
    fn one(&mut self, v: Value) -> O {
        let mut ob = Obj::new(None, Kind::Env, 0);
        ob.elems.push(v);
        self.alloc(ob)
    }

    /// Carica (se serve), collega ed esegue un modulo: la promessa del suo spazio dei nomi.
    pub fn module_run(&mut self, url: &str, text: Option<&str>) -> O {
        let (m, p) = (self.module_at(url, false), self.new_promise());
        self.loader.waiting.push((m, p));
        match text {
            Some(t) => self.module_text(url, Ok(t)),
            None => self.module_progress(),
        }
        p
    }
    /// `import(x, { with: { type: "json" } })`
    pub fn dynamic_import(&mut self, v: &Value, opts: &Value, src: &Rc<Source>) -> Value {
        let p = self.new_promise();
        let r = self.to_str(v).and_then(|s| Ok((self.import_json(opts)?, self.module_url(s.as_str(), &src.url)?)));
        match r {
            Err(e) => self.settle(p, false, e),
            Ok((json, u)) => {
                let m = self.module_at(&u, json);
                self.loader.waiting.push((m, p));
                // anche un modulo già pronto parte dopo il codice in corso
                let f = self.new_clos("", 0, progress, Vec::new());
                self.jobs.push_back(promise::Job::Call(f.into(), Vec::new()));
            }
        }
        p.into()
    }
    /// Il secondo argomento di `import()`: vero se chiede un file JSON.
    fn import_json(&mut self, opts: &Value) -> Result<bool, Value> {
        let mut json = false;
        if opts.is_undef() {
            return Ok(json);
        }
        if opts.obj().is_none() {
            return self.fail("TypeError", "The second argument of import() must be an object");
        }
        let w = self.get(opts, "with")?;
        let o = match &w {
            Value::Undef => return Ok(json),
            Value::Obj(o) => *o,
            _ => return self.fail("TypeError", "The 'with' option must be an object"),
        };
        let mut all = Vec::new();
        for k in self.own_keys(o)? {
            if !k.is_sym() && self.own(o, &k)?.is_some_and(|p| p.1 & E != 0) {
                let v = self.get_v(&w, &k)?;
                all.push((self.key_val(&k), v));
            }
        }
        if all.iter().any(|x| !matches!(x.1, Value::Str(_))) {
            return self.fail("TypeError", "Import attribute value must be a string");
        }
        for (k, v) in all {
            let (k, v) = (self.show_key(&k), self.show_key(&v));
            match (k.as_str(), v.as_str()) {
                ("type", "json") => json = true,
                ("type", _) => return self.fail("TypeError", &brief!("\"{v}\" is not a valid module type")),
                _ => return self.fail("TypeError", &brief!("Invalid import attribute key \"{k}\"")),
            }
        }
        Ok(json)
    }
    pub fn import_meta(&mut self, src: &Rc<Source>) -> Value {
        if let Some(o) = src.meta.get() {
            return o.into();
        }
        let url = Value::from(&*src.url);
        let f = self.new_clos("resolve", 1, meta_resolve, alloc::vec![url.clone()]);
        let o = self.alloc(Obj::new(None, Kind::Plain, 0));
        self.set_raw(o, "url", url, WEC);
        self.set_raw(o, "resolve", f.into(), WEC);
        src.meta.set(Some(o));
        o.into()
    }

    /// Fa partire i moduli che hanno tutto il loro grafo.
    pub fn module_progress(&mut self) {
        let base = self.temps.len();
        let mut i = 0;
        while let Some((m, p)) = self.loader.waiting.get(i).copied() {
            let mut seen = Vec::new();
            let r = match self.loaded(m, &mut seen) {
                Ok(false) => {
                    i += 1;
                    continue;
                }
                Ok(true) => self.link(&seen),
                Err(e) => Err(e),
            };
            self.loader.waiting.remove(i);
            match r {
                Ok(()) => {
                    self.temps.push(p);
                    let q = self.evaluate(m);
                    let f = self.new_clos("", 1, arrived, alloc::vec![p.into(), true.into(), m.into()]);
                    let g = self.new_clos("", 1, arrived, alloc::vec![p.into(), false.into()]);
                    self.on_settle(q, f.into(), g.into());
                }
                // chi lo ha chiesto sente il nome di quello che voleva lui, anche se manca uno più sotto
                Err(e) if self.module_lost(&e) && !self.modules[m].lost => {
                    let text = alloc::format!("Failed to fetch dynamically imported module: {}", self.modules[m].url);
                    let e = self.fail::<()>("TypeError", &text).unwrap_err();
                    (self.modules[m].bad, self.modules[m].lost) = (Some(e.clone()), true);
                    self.settle(p, false, e);
                }
                Err(e) => self.settle(p, false, e),
            }
        }
        self.temps.truncate(base);
    }
    fn loaded(&self, m: usize, seen: &mut Vec<usize>) -> Result<bool, Value> {
        let mut st = alloc::vec![m];
        while let Some(m) = st.pop() {
            if seen.contains(&m) {
                continue;
            }
            seen.push(m);
            match &self.modules[m] {
                Mod { bad: Some(e), .. } => return Err(e.clone()),
                Mod { st: St::Wait, .. } => return Ok(false),
                x => st.extend(&x.deps),
            }
        }
        Ok(true)
    }

    // ── Collegamento ──────────────────────────────────────────────────────────────────────

    fn link(&mut self, all: &[usize]) -> Result<(), Value> {
        // prima esistono tutti gli ambienti, poi i nomi importati puntano lì
        for m in all {
            let x = &self.modules[*m];
            if let (St::Ready, None, Some(c)) = (x.st, x.gen, x.code.clone()) {
                let g = self.exec(c, Value::Undef, None)?.obj();
                let env = g.and_then(|g| if let Kind::Gen(g) = &self.heap[g].kind { g.f.as_ref()?.env } else { None });
                (self.modules[*m].gen, self.modules[*m].env) = (g, env);
            }
        }
        for m in all {
            if self.modules[*m].st != St::Ready {
                continue;
            }
            let info = self.modules[*m].info.clone();
            self.link_one(*m, &info)?;
        }
        for m in all {
            if self.modules[*m].st == St::Ready {
                self.modules[*m].st = St::Linked;
            }
        }
        Ok(())
    }
    fn link_one(&mut self, m: usize, info: &ModInfo) -> Result<(), Value> {
        let mut imps = Vec::with_capacity(info.imports.len());
        for (r, there, _) in &info.imports {
            imps.push(self.import_of(m, info, *r, there)?);
        }
        for e in &info.exports {
            if let Export::From(_, r, there) = e {
                self.import_of(m, info, *r, there)?;
            }
        }
        if let Some(c) = &self.modules[m].code {
            *c.src.imps.borrow_mut() = imps;
        }
        Ok(())
    }
    fn import_of(&mut self, m: usize, info: &ModInfo, r: usize, there: &Option<Str>) -> Result<(O, u16), Value> {
        let d = self.modules[m].deps[r];
        let Some(n) = there else { return Ok((self.namespace(d).1, 0)) };
        let from = &info.reqs[r].0;
        match self.find_export(d, n, &mut Vec::new()) {
            Ok(Some(x)) => Ok(x),
            Ok(None) => self.fail("SyntaxError", &brief!("The requested module '{from}' does not provide an export named '{n}'")),
            Err(()) => self.fail("SyntaxError", &brief!("The requested module '{from}' contains conflicting star exports for name '{n}'")),
        }
    }
    /// Dove sta la variabile esportata con un nome; `Err` = due stelle danno cose diverse.
    fn find_export(&mut self, m: usize, n: &Str, seen: &mut Vec<(usize, Str)>) -> Result<Option<(O, u16)>, ()> {
        if seen.iter().any(|s| s.0 == m && s.1.same(n)) {
            return Ok(None);
        }
        seen.push((m, n.clone()));
        let x = &self.modules[m];
        let slot = |t: &Props, k: &Str| t.get(k).and_then(|p| p.v.as_num()).map(|i| i as usize);
        let hit = slot(&x.info.by, n).map(|i| match &x.info.exports[i] {
            Export::Local(_, l) => Err(slot(&x.names, l).map(|i| i as u16)),
            Export::From(_, r, there) => Ok((x.deps[*r], there.clone())),
        });
        match hit {
            Some(Err(slot)) => return Ok(x.env.zip(slot)),
            Some(Ok((d, Some(n)))) => return self.find_export(d, &n, seen),
            Some(Ok((d, None))) => return Ok(Some((self.namespace(d).1, 0))),
            None if n.as_str() == "default" => return Ok(None),
            None => {}
        }
        let mut found = None;
        for d in self.stars(m) {
            match (self.find_export(d, n, seen)?, found) {
                (None, _) => {}
                (x, None) => found = x,
                (x, y) if x == y => {}
                _ => return Err(()),
            }
        }
        Ok(found)
    }
    fn stars(&self, m: usize) -> Vec<usize> {
        let x = &self.modules[m];
        x.info.stars.iter().map(|r| x.deps[*r]).collect()
    }
    /// L'oggetto con tutto quello che un modulo esporta, e un ambiente che lo contiene.
    fn namespace(&mut self, m: usize) -> (O, O) {
        if let Some(x) = self.modules[m].ns {
            return x;
        }
        let fl = EXOTIC | NOEXT;
        let o = self.alloc(Obj::new(None, Kind::Ns(Rc::default()), fl));
        let e = self.one(o.into());
        self.modules[m].ns = Some((o, e));
        let (mut names, mut st, mut seen): (Vec<Str>, _, _) = (Vec::new(), alloc::vec![m], Vec::new());
        while let Some(x) = st.pop() {
            if seen.contains(&x) {
                continue;
            }
            seen.push(x);
            names.extend(self.modules[x].info.by.iter().map(|p| p.0.clone()).filter(|n| x == m || n.as_str() != "default"));
            st.extend(self.stars(x));
        }
        names.sort_by(str_cmp);
        names.dedup_by(|a, b| a.same(b));
        let v: Vec<(Str, O, u16)> = names.into_iter().filter_map(|n| self.find_export(m, &n, &mut Vec::new()).ok().flatten().map(|x| (n, x.0, x.1))).collect();
        self.heap[o].kind = Kind::Ns(v.into());
        self.set_raw(o, "@@toStringTag", "Module".into(), 0);
        (o, e)
    }

    // ── Esecuzione ────────────────────────────────────────────────────────────────────────

    fn evaluate(&mut self, m: usize) -> O {
        let m = if let St::Async | St::Done = self.modules[m].st { self.modules[m].root } else { m };
        if let Some(p) = self.modules[m].prom {
            return p;
        }
        let p = self.new_promise();
        self.modules[m].prom = Some(p);
        let mut st = Vec::new();
        match self.visit(m, &mut st, &mut 0) {
            Ok(()) => {
                if self.modules[m].order == 0 {
                    self.settle(p, true, Value::Undef);
                }
            }
            Err(e) => {
                for x in st {
                    (self.modules[x].st, self.modules[x].err, self.modules[x].root) = (St::Done, Some(e.clone()), x);
                }
                self.settle(p, false, e);
            }
        }
        p
    }
    /// Esegue le dipendenze, poi il modulo; `st` tiene i cicli ancora aperti.
    fn visit(&mut self, m: usize, st: &mut Vec<usize>, n: &mut u32) -> Result<(), Value> {
        let x = &mut self.modules[m];
        match x.st {
            St::Async | St::Done => return x.err.clone().map_or(Ok(()), Err),
            St::Run => return Ok(()),
            _ => {}
        }
        *n += 1;
        (x.st, x.idx, x.low) = (St::Run, *n, *n);
        st.push(m);
        for d in x.deps.clone() {
            self.visit(d, st, n)?;
            let mut d = d;
            if self.modules[d].st == St::Run {
                self.modules[m].low = self.modules[m].low.min(self.modules[d].low);
            } else {
                d = self.modules[d].root;
                if let Some(e) = &self.modules[d].err {
                    return Err(e.clone());
                }
            }
            if self.modules[d].order > 0 {
                self.modules[m].pending += 1;
                self.modules[d].parents.push(m);
            }
        }
        let x = &self.modules[m];
        if x.pending > 0 || x.info.tla {
            self.loader.order += 1;
            self.modules[m].order = self.loader.order;
            if self.modules[m].pending == 0 {
                self.start_async(m);
            }
        } else {
            self.start(m)?;
        }
        if self.modules[m].low == self.modules[m].idx {
            while let Some(x) = st.pop() {
                self.modules[x].st = if self.modules[x].order == 0 { St::Done } else { St::Async };
                self.modules[x].root = m;
                if x == m {
                    break;
                }
            }
        }
        Ok(())
    }
    fn start(&mut self, m: usize) -> Result<(), Value> {
        let Some(g) = self.modules[m].gen else { return Ok(()) };
        match self.resume(g, 0, Value::Undef, Ret::Out) {
            None => self.nested(),
            Some(r) => r,
        }
        .map(|_| ())
    }
    /// Un modulo con `await`: la sua promessa dice quando ha finito.
    fn start_async(&mut self, m: usize) {
        let p = self.new_promise();
        if let Some(Kind::Gen(g)) = self.modules[m].gen.map(|g| &mut self.heap[g].kind) {
            if let Some(f) = &mut g.f {
                f.prom = Some(p);
            }
        }
        let f = self.new_clos("", 0, ended::<true>, alloc::vec![m.into()]);
        let g = self.new_clos("", 1, ended::<false>, alloc::vec![m.into()]);
        self.on_settle(p, f.into(), g.into());
        let _ = self.start(m);
    }
    fn finished(&mut self, m: usize) {
        (self.modules[m].st, self.modules[m].order) = (St::Done, 0);
        if let Some(p) = self.modules[m].prom {
            self.settle(p, true, Value::Undef);
        }
    }
    fn async_ok(&mut self, m: usize) {
        if self.modules[m].st == St::Done {
            return;
        }
        self.finished(m);
        // partono, in ordine, i moduli che aspettavano solo questo
        let (mut ready, mut st) = (Vec::new(), alloc::vec![m]);
        while let Some(x) = st.pop() {
            for p in self.modules[x].parents.clone() {
                if ready.contains(&p) || self.modules[self.modules[p].root].err.is_some() {
                    continue;
                }
                self.modules[p].pending -= 1;
                if self.modules[p].pending == 0 {
                    ready.push(p);
                    if !self.modules[p].info.tla {
                        st.push(p);
                    }
                }
            }
        }
        ready.sort_by_key(|x| self.modules[*x].order);
        for x in ready {
            if self.modules[x].st == St::Done {
                continue;
            }
            if self.modules[x].info.tla {
                self.start_async(x);
            } else {
                match self.start(x) {
                    Ok(()) => self.finished(x),
                    Err(e) => self.async_err(x, e),
                }
            }
        }
    }
    fn async_err(&mut self, m: usize, e: Value) {
        let mut st = alloc::vec![m];
        while let Some(m) = st.pop() {
            let x = &mut self.modules[m];
            if x.st == St::Done {
                continue;
            }
            (x.st, x.order, x.err) = (St::Done, 0, Some(e.clone()));
            st.extend(x.parents.iter().rev());
            if let Some(p) = x.prom {
                self.settle(p, false, e.clone());
            }
        }
    }
}

fn progress(it: &mut Interp, _t: &Value, _: &[Value]) -> Res {
    it.module_progress();
    Ok(Value::Undef)
}
/// Il modulo di un `import()` ha finito: promessa, com'è andata, modulo.
fn arrived(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let (Value::Obj(p), ok, m) = (it.bound(0), truthy(&it.bound(1)), it.bound(2)) else { return Ok(Value::Undef) };
    if ok {
        let ns = it.namespace(m.as_num().unwrap_or(0.0) as usize).0;
        it.resolve_with(p, ns.into());
    } else {
        it.settle(p, false, arg(a, 0).clone());
    }
    Ok(Value::Undef)
}
fn ended<const OK: bool>(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let m = it.bound(0).as_num().unwrap_or(0.0) as usize;
    if OK {
        it.async_ok(m);
    } else {
        it.async_err(m, arg(a, 0).clone());
    }
    Ok(Value::Undef)
}
fn meta_resolve(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let (base, n) = (it.bound(0), it.to_str(arg(a, 0))?);
    let base = it.to_str(&base)?;
    it.module_url(n.as_str(), base.as_str()).map(Value::from)
}
