//! La rete vista dalla pagina: cosa chiede, e cosa succede quando arriva. Chi scarica è il Browser, che prende le
//! richieste con `next_fetch` e ridà le risposte ad `arrived`; qui stanno l'ordine degli script, l'attesa dei fogli,
//! `DOMContentLoaded` e `load`.
use super::event::{BUBBLES, CANCEL};
use super::turn::BUDGET;
use super::*;
use crate::adblock::Kind as Sort;
use crate::charset::decode;
use crate::css::cascade::imports;
use crate::font::{sfnt, Font};
use crate::image::Pic;
use crate::layout::{Item, Paint};
use crate::url::Url;
use alloc::collections::{BTreeSet, VecDeque};

/// Una richiesta da mandare.
pub struct Fetch {
    pub id: u32,
    pub url: String,
    pub method: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub sort: Sort,
    /// Chi la fa potrà leggere la risposta: se è di un altro sito, quel sito deve permetterlo.
    pub cors: bool,
    /// I cookie partono anche verso un altro sito.
    pub creds: bool,
    /// Arriva in fondo anche se la pagina intanto si chiude (`keepalive`).
    pub keep: bool,
}
impl Fetch {
    /// Una richiesta semplice, di qualcosa che la pagina mostra e non legge.
    pub fn get(url: &str, sort: Sort) -> Self {
        Self { id: 0, url: url.into(), method: "GET".into(), headers: Vec::new(), body: Vec::new(), sort, cors: false, creds: true, keep: false }
    }
    /// La stessa richiesta dopo un rimando con codice `status`.
    pub fn follow(&mut self, status: u16, to: &Url) {
        self.url = to.as_string();
        if status == 303 && self.method != "HEAD" || status < 303 && self.method == "POST" {
            self.method = "GET".into();
            self.body.clear();
            self.headers.retain(|h| !h.0.to_ascii_lowercase().starts_with("content-"));
        }
    }
}
#[derive(Default)]
pub struct Answer {
    pub status: u16,
    pub reason: String,
    /// Dopo i rimandi.
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// Ci si è arrivati con un rimando.
    pub moved: bool,
    /// `Response.type`, se la risposta viene da un service worker e ne ha già uno.
    pub kind: String,
}
impl Answer {
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }
    /// Dove rimanda, se rimanda altrove.
    pub fn next(&self) -> Option<Url> {
        let to = self.header("location");
        if !matches!(self.status, 301 | 302 | 303 | 307 | 308) || to.is_empty() {
            return None;
        }
        Url::parse(&self.url).ok()?.join(to).ok()
    }
    pub fn header(&self, name: &str) -> &str {
        self.headers.iter().find(|h| h.0.eq_ignore_ascii_case(name)).map_or("", |h| &h.1)
    }
    pub fn text(&self) -> String {
        let kind = self.header("content-type").to_ascii_lowercase();
        let set = kind.split(';').find_map(|p| p.trim().strip_prefix("charset=").map(|c| c.trim_matches('"').to_string()));
        decode(&self.body, set.as_deref())
    }
}

/// Chi aspetta una risposta.
enum What {
    /// `fetch` e `XMLHttpRequest`: la funzione che la riceve.
    Js(O),
    Script(NodeId),
    Module(String),
    Sheet(NodeId, u32),
    Image(String),
    Sprite(String),
    /// Le sorgenti di un carattere, e quale si sta provando.
    Font(Vec<String>, usize),
    /// Filmato o suono di un elemento.
    Media(NodeId, String),
}

/// Un pezzo dei fogli di un elemento, nell'ordine in cui valgono.
pub struct Part {
    id: u32,
    url: String,
    /// Il foglio di un `<link>`: gli altri li importa lui.
    pub main: bool,
    pub media: String,
    /// `None` = sta arrivando.
    pub text: Option<Rc<str>>,
}

/// Quando parte uno script: al suo turno, dopo la lettura della pagina (`defer`), appena arriva (`async`).
#[derive(Clone, Copy, PartialEq)]
enum Way {
    Now,
    Later,
    Any,
}
struct Script {
    node: NodeId,
    way: Way,
    url: String,
    module: bool,
    /// Ha un indirizzo suo: alla fine riceve `load` o `error`.
    src: bool,
    text: Option<Result<String, ()>>,
    /// Il modulo è partito: la promessa che finisca.
    run: Option<O>,
}

#[derive(Default)]
pub struct Load {
    /// Prima quello che tiene ferma la pagina (`rank`).
    queue: [VecDeque<Fetch>; 5],
    open: BTreeMap<u32, What>,
    next: u32,
    scripts: Vec<Script>,
    /// `document.write`: gli script scritti passano davanti agli altri.
    pub writing: bool,
    /// Immagini in arrivo: elemento e indirizzo.
    pics: BTreeMap<NodeId, String>,
    /// Gli elementi che aspettano un'immagine (o l'aspettavano).
    fans: BTreeMap<String, Vec<NodeId>>,
    /// Immagini già chieste una volta: vero se stanno arrivando.
    asked: BTreeMap<String, bool>,
    /// Quelle che si chiedono solo quando stanno per vedersi.
    lazy: Vec<NodeId>,
    /// Gli `<img>` rimasti senza: l'indirizzo non c'è, o non ha dato un'immagine.
    pub lost: BTreeSet<NodeId>,
    /// Le immagini di cui gli script possono leggere i pixel: di questo sito, o date da un altro col suo permesso.
    clean: BTreeSet<String>,
    /// `img.decode()` che aspettano la loro immagine.
    pub decoding: Vec<(NodeId, O)>,
    /// Immagini arrivate (o perse) di cui gli elementi non sanno ancora.
    done: Vec<(NodeId, bool)>,
}

/// Davanti all'indirizzo di quello che si chiede a un altro sito per leggerlo (`crossorigin`), e non solo per mostrarlo.
const CORS: &str = "cors ";
/// Si chiede per leggerlo? E il suo indirizzo.
fn plain(key: &str) -> (bool, &str) {
    key.strip_prefix(CORS).map_or((false, key), |u| (true, u))
}

const MAX_SCRIPT: usize = 16 << 20;
const MAX_CSS: usize = 8 << 20;
const MAX_FONT: usize = 2 << 20;
const MAX_FILM: usize = 24 << 20;
/// Oltre queste, le immagini si chiedono solo quando stanno per vedersi.
const EAGER: usize = 40;
/// Richieste di una pagina in viaggio insieme, e immagini: le altre aspettano qui, così chi è più urgente le passa.
const MANY: usize = 96;
const SOME: usize = 32;

/// L'urgenza di una richiesta: 0 tiene ferma la pagina.
pub fn rank(s: Sort) -> usize {
    match s {
        Sort::Document | Sort::Stylesheet => 0,
        Sort::Script => 1,
        Sort::Xhr => 2,
        Sort::Font => 3,
        _ => 4,
    }
}

/// Rende assoluti gli `url()` di un foglio esterno: nel documento varrebbero rispetto alla pagina.
fn rebase_urls(css: String, base: &Url) -> String {
    if !css.contains("url(") {
        return css;
    }
    let mut out = String::with_capacity(css.len());
    let mut rest = &*css;
    // chi si gonfia troppo non è un foglio vero: il resto rimane com'è
    let most = css.len() * 2 + (1 << 20);
    while let Some(i) = rest.find("url(").filter(|_| out.len() < most) {
        out.push_str(&rest[..i + 4]);
        rest = &rest[i + 4..];
        let Some(end) = rest.find(')') else { break };
        let raw = rest[..end].trim().trim_matches(['"', '\'']);
        match base.join(raw) {
            Ok(u) if !raw.starts_with("data:") && !raw.starts_with('#') => {
                out.push('"');
                out.push_str(&u.to_string().replace('"', "%22"));
                out.push('"');
            }
            _ => out.push_str(&rest[..end]),
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// Il tipo di uno script: `Some(true)` = modulo; `None` = non è JavaScript.
fn script_type(e: &crate::dom::Element) -> Option<bool> {
    let t = e.attr("type").map(|t| t.trim().to_ascii_lowercase());
    let t = t.or_else(|| e.attr("language").filter(|l| !l.is_empty()).map(|l| alloc::format!("text/{}", l.to_ascii_lowercase())));
    match t.as_deref().unwrap_or("") {
        "module" => Some(true),
        "" | "text/javascript" | "application/javascript" | "application/x-javascript" | "text/ecmascript" | "application/ecmascript" | "text/x-javascript" | "text/jscript" | "text/livescript" => Some(false),
        t if t.starts_with("text/javascript1.") => Some(false),
        _ => None,
    }
}

impl Load {
    pub fn is_clean(&self, url: &str) -> bool {
        url.starts_with("data:") || url.starts_with("blob:") || self.clean.contains(url)
    }
    pub fn mark(&self, st: &mut Marks) {
        st.extend(self.open.values().filter_map(|w| if let What::Js(o) = w { Some(*o) } else { None }));
        st.extend(self.scripts.iter().filter_map(|s| s.run));
        st.extend(self.decoding.iter().map(|d| d.1));
    }
    /// I nodi che aspettano qualcosa: la pulizia li tiene.
    pub fn nodes(&self) -> impl Iterator<Item = NodeId> + '_ {
        let open = self.open.values().filter_map(|w| if let What::Script(n) | What::Sheet(n, _) | What::Media(n, _) = w { Some(*n) } else { None });
        open.chain(self.scripts.iter().map(|s| s.node)).chain(self.pics.keys().copied())
    }
    /// L'immagine di un elemento sta ancora arrivando?
    pub fn coming(&self, n: NodeId) -> bool {
        self.pics.contains_key(&n)
    }
    /// Quante richieste non hanno ancora avuto risposta.
    pub fn busy(&self) -> usize {
        self.open.len()
    }
    /// Quante risposte sono arrivate, e quante cose la pagina ha chiesto finora.
    pub fn progress(&self) -> (u32, u32) {
        (self.next - self.open.len() as u32, self.next)
    }
    /// Qualcuno aspetta ancora la risposta a questa?
    pub fn waits(&self, id: u32) -> bool {
        self.open.contains_key(&id)
    }
    /// Non chiede più niente; torna quello che stava aspettando.
    pub fn stop(&mut self) -> Vec<u32> {
        self.queue = Default::default();
        self.open.keys().copied().collect()
    }
    /// La pagina si chiude: le richieste che devono partire lo stesso.
    pub fn last(&mut self) -> Vec<Fetch> {
        self.queue.iter_mut().flat_map(|q| core::mem::take(q)).filter(|f| f.keep).collect()
    }
    /// Sta arrivando qualche carattere?
    pub fn fonting(&self) -> bool {
        self.open.values().any(|w| matches!(w, What::Font(..)))
    }
    fn drop(&mut self, id: u32) {
        self.open.remove(&id);
        self.queue.iter_mut().for_each(|q| q.retain(|f| f.id != id));
    }
}

impl Host {
    fn ask(&mut self, url: &str, sort: Sort, cors: bool, what: What) -> u32 {
        let l = &mut self.load;
        l.next += 1;
        l.open.insert(l.next, what);
        l.queue[rank(sort)].push_back(Fetch { id: l.next, cors, creds: !cors, ..Fetch::get(url, sort) });
        l.next
    }
    fn ask_image(&mut self, key: String) {
        if self.load.asked.insert(key.clone(), true) != Some(true) {
            let (cors, url) = plain(&key);
            self.ask(&url.to_string(), Sort::Image, cors, What::Image(key));
        }
    }
    /// Come si chiede `url` per un elemento: con `crossorigin` un altro sito deve dire di sì.
    fn key(&self, n: NodeId, url: &str) -> String {
        let other = self.attr(n, "crossorigin").is_some() && Url::parse(url).is_ok_and(|u| !matches!(u.scheme(), "data" | "blob") && u.origin() != self.origin());
        [if other { CORS } else { "" }, url].concat()
    }
    /// Gli script possono leggere quello che è arrivato?
    fn readable(&self, a: &Answer, cors: bool) -> bool {
        match &*a.kind {
            "" => cors || matches!(a.url.split(':').next(), Some("data" | "blob")) || Url::parse(&a.url).is_ok_and(|u| u.origin() == self.origin()),
            k => !k.starts_with("opaque"),
        }
    }
    /// Il filmato di un elemento: quello di prima non serve più.
    pub fn ask_media(&mut self, n: NodeId, url: &str) {
        let old: Vec<u32> = self.load.open.iter().filter(|w| matches!(w.1, What::Media(m, _) if *m == n)).map(|w| *w.0).collect();
        old.into_iter().for_each(|id| self.load.drop(id));
        let key = self.key(n, url);
        self.ask(url, Sort::Media, plain(&key).0, What::Media(n, key));
    }
    /// Qualche foglio che serve sta ancora arrivando?
    pub fn styling(&self) -> bool {
        self.show.linked.iter().any(|(n, v)| self.live(*n) && v.iter().any(|p| p.text.is_none()))
    }
    /// Mette in coda i fogli che un testo importa, prima del pezzo `at` dello stesso elemento.
    fn imports(&mut self, n: NodeId, css: &str, base: &Url, at: Option<u32>) {
        if !css.contains("@import") || self.show.linked.get(&n).is_some_and(|v| v.len() > 40) {
            return;
        }
        for (u, media) in imports(css) {
            let Ok(u) = base.join(&u) else { continue };
            let url = u.as_string();
            let id = self.ask(&url, Sort::Stylesheet, false, What::Sheet(n, self.load.next + 1));
            let v = self.show.linked.entry(n).or_default();
            let i = at.and_then(|at| v.iter().position(|p| p.id == at)).unwrap_or(v.len());
            v.insert(i, Part { id, url, main: false, media: crate::css::values::text(&media, "").trim().into(), text: None });
        }
    }
    /// Una risposta che non passa dalla rete: indirizzi `data:` e `blob:`.
    pub fn local(&self, url: &str) -> Option<Result<Answer, String>> {
        let (kind, body) = if !self.limit.free.room(url.len() * 4) {
            return Some(Err("memoria esaurita".into()));
        } else if url.starts_with("data:") {
            let Some((kind, body)) = crate::url::data(url) else { return Some(Err("Invalid URL".into())) };
            (kind.to_string(), body)
        } else if url.starts_with("blob:") {
            let Some((kind, body)) = self.blobs.get(url.split('#').next().unwrap_or("")) else { return Some(Err("Not found".into())) };
            if !self.limit.free.room(body.len() * 2) {
                return Some(Err("memoria esaurita".into()));
            }
            (kind.clone(), body.clone())
        } else {
            return None;
        };
        let headers = alloc::vec![("content-type".to_string(), kind), ("content-length".to_string(), body.len().to_string())];
        Some(Ok(Answer { status: 200, reason: "OK".into(), url: url.into(), headers, body, ..Answer::default() }))
    }
}

impl Interp {
    /// La prossima richiesta da mandare. Quelle che hanno già la risposta si servono qui, finché c'è tempo in questo giro.
    pub fn next_fetch(&mut self) -> Option<Fetch> {
        let end = self.clock() + BUDGET;
        while self.clock() < end {
            let l = &mut self.host.load;
            let out = l.open.len().saturating_sub(l.queue.iter().map(VecDeque::len).sum());
            let f = l.queue.iter_mut().take(if out < SOME { 5 } else if out < MANY { 4 } else { 0 }).find_map(VecDeque::pop_front)?;
            match self.host.local(&f.url) {
                Some(r) => self.arrived(f.id, r),
                None => return Some(f),
            }
        }
        None
    }
    /// La richiesta di uno script della pagina.
    pub fn send_js(&mut self, f: Fetch, to: O) -> u32 {
        let id = self.host.ask(&f.url, Sort::Xhr, f.cors, What::Js(to));
        if let Some(q) = self.host.load.queue[rank(Sort::Xhr)].back_mut() {
            *q = Fetch { id, ..f };
        }
        id
    }
    /// Nessuno aspetta più quella risposta.
    pub fn cancel(&mut self, id: u32) {
        self.host.load.drop(id);
    }
    /// È arrivata una risposta, o il motivo per cui non arriva.
    pub fn arrived(&mut self, id: u32, r: Result<Answer, String>) {
        self.fresh();
        let Some(w) = self.host.load.open.remove(&id) else { return };
        let base = self.temps.len();
        let good = r.as_ref().ok().filter(|a| a.ok());
        match w {
            What::Js(f) => {
                self.temps.push(f);
                let args = match r {
                    Err(e) => alloc::vec![Value::from(e)],
                    Ok(a) => {
                        let h = a.headers.iter().flat_map(|h| [Value::from(h.0.as_str()), Value::from(h.1.as_str())]).collect();
                        let h = self.new_array(h);
                        self.hold(&h);
                        let b = self.new_view(typed::U8, a.body);
                        alloc::vec![Value::Null, Value::Int(a.status as i32), a.reason.into(), a.url.into(), h, b, a.moved.into(), a.kind.into()]
                    }
                };
                args.iter().for_each(|v| self.hold(v));
                if let Err(e) = self.call(&f.into(), &Value::Undef, &args) {
                    self.report(&e);
                }
            }
            What::Script(n) => {
                let text = good.filter(|a| a.body.len() <= MAX_SCRIPT && !a.header("content-type").starts_with("text/html")).map(|a| a.text());
                if let Some(s) = self.host.load.scripts.iter_mut().find(|s| s.node == n) {
                    s.text = Some(text.ok_or(()));
                }
            }
            What::Module(u) => match good.filter(|a| a.body.len() <= MAX_SCRIPT && !a.header("content-type").starts_with("text/html")) {
                Some(a) => self.module_text(&u, Ok(&a.text())),
                None => self.module_text(&u, Err(&alloc::format!("Failed to fetch dynamically imported module: {u}"))),
            },
            What::Sheet(n, id) => {
                let css = good.filter(|a| a.body.len() <= MAX_CSS && self.room(a.body.len() * 8, "").is_ok()).map(|a| (a.text(), Url::parse(&a.url).ok().and_then(Url::into_base)));
                drop(r);
                let css = css.map(|(t, u)| match u {
                    Some(u) => {
                        self.host.imports(n, &t, &u, Some(id));
                        rebase_urls(t, &u)
                    }
                    None => t,
                });
                let ok = css.is_some();
                let Some(v) = self.host.show.linked.get_mut(&n) else { return };
                let Some(p) = v.iter_mut().find(|p| p.id == id) else { return };
                p.text = Some(css.unwrap_or_default().into());
                let main = p.main;
                let done = v.iter().all(|p| p.text.is_some());
                self.host.touch();
                if (main && !ok) || done {
                    self.later(n, if main && !ok { "error" } else { "load" });
                }
            }
            What::Image(k) => {
                let (cors, u) = plain(&k);
                let a = r.ok().filter(Answer::ok);
                // con lo stesso indirizzo resta la prima, o quella col permesso
                if let Some(a) = a.as_ref().filter(|_| cors || self.host.show.images.find(u).is_none()) {
                    if self.host.readable(a, cors) { self.host.load.clean.insert(u.into()) } else { self.host.load.clean.remove(u) };
                }
                let pic = a.and_then(|a| Pic::load(a.body, self.host.show.fonts, self.host.limit));
                self.picture_in(k, pic);
            }
            What::Sprite(u) => {
                if let Some(s) = good.and_then(|a| crate::svg::Sprite::load(&a.body, self.host.limit)) {
                    self.host.show.images.sprites.push((u, Rc::new(s)));
                    self.host.touch();
                }
            }
            What::Font(v, i) => {
                let fits = self.host.limit.room(8 * MAX_FONT);
                let f = good.filter(|a| fits && a.body.len() <= MAX_FONT).and_then(|a| Font::open(sfnt(&a.body, MAX_FONT)?));
                let next = v.get(i + 1).filter(|_| f.is_none()).and_then(|u| self.host.resolve(u));
                if let Some(u) = next {
                    self.host.ask(&u.as_string(), Sort::Font, true, What::Font(v, i + 1));
                } else if self.host.show.images.fonts.settle_src(&v, f) {
                    self.host.touch();
                }
            }
            What::Media(n, k) => {
                let (cors, u) = plain(&k);
                let ok = good.is_some_and(|a| a.body.len() <= MAX_FILM);
                let clean = ok && r.as_ref().is_ok_and(|a| self.host.readable(a, cors));
                let body = r.ok().filter(|_| ok).map(|a| a.body);
                self.media_in(n, u, body, clean);
            }
        }
        self.rest();
        self.temps.truncate(base);
    }

    // ── Script ────────────────────────────────────────────────────────────────────────────

    /// Uno script è entrato nel documento: parte adesso, o si mette in coda. `read` = l'ha scritto la pagina.
    pub fn start_script(&mut self, n: NodeId, read: bool) {
        let h = &self.host;
        let Some(e) = h.doc.element(n).filter(|_| h.mark_of(n) & RAN == 0 && !h.mute) else { return };
        let (src, own) = (e.attr("src").or_else(|| e.attr("href").filter(|_| e.ns == crate::dom::Namespace::Svg)).map(|s| s.trim().to_string()), h.doc.text_content(n));
        if src.is_none() && own.trim().is_empty() {
            return;
        }
        if e.attr("type").is_some_and(|t| t.trim().eq_ignore_ascii_case("importmap")) {
            self.host.set_mark(n, RAN, true);
            return self.import_map(&own);
        }
        let Some(module) = script_type(e) else { return };
        let forced = h.mark_of(n) & FORCE != 0;
        let way = match (module, src.is_some()) {
            (true, _) | (false, true) if e.attr("async").is_some() || (!read && forced) => Way::Any,
            (true, _) => Way::Later,
            (_, true) if h.load.writing => Way::Now,
            (_, true) if !read || e.attr("defer").is_some() => Way::Later,
            _ => Way::Now,
        };
        let skip = !module && e.attr("nomodule").is_some();
        self.host.set_mark(n, RAN, true);
        if skip {
            return;
        }
        let mut s = Script { node: n, way, url: self.host.url.clone(), module, src: src.is_some(), text: None, run: None };
        match src {
            Some(u) => match self.host.resolve(&u).filter(|_| !u.is_empty()) {
                None => return self.later(n, "error"),
                Some(u) => {
                    s.url = u.as_string();
                    if module {
                        self.module_load(&s.url);
                        self.ask_modules();
                    } else {
                        self.host.ask(&s.url, Sort::Script, false, What::Script(n));
                    }
                }
            },
            // uno script scritto in pagina da un altro script parte subito
            None if !module && (!read || self.host.load.writing) => return self.play_text(n, &own, &self.host.url.clone()),
            None => {
                s.text = Some(Ok(own));
                if module {
                    // ogni modulo ha un indirizzo suo
                    self.host.load.next += 1;
                    s.url = alloc::format!("{}#{}", s.url.split('#').next().unwrap_or(""), self.host.load.next);
                }
            }
        }
        let v = &mut self.host.load.scripts;
        let at = if self.host.load.writing { 0 } else { v.len() };
        v.insert(at, s);
    }
    /// I moduli che servono e non ci sono ancora.
    pub fn ask_modules(&mut self) {
        for u in core::mem::take(&mut self.loader.wants) {
            if !self.host.load.open.values().any(|w| matches!(w, What::Module(m) if *m == u)) {
                self.host.ask(&u.clone(), Sort::Script, true, What::Module(u));
            }
        }
    }
    fn import_map(&mut self, text: &str) {
        let r = self.json_parse(text);
        let Ok(m) = r else { return };
        self.hold(&m);
        let Ok(v) = self.get(&m, "imports") else { return };
        let Value::Obj(o) = v else { return };
        for k in self.own_keys(o).unwrap_or_default() {
            if let Ok(Value::Str(to)) = self.get_v(&v, &k) {
                let k = self.key_val(&k);
                if let Value::Str(k) = k {
                    self.host.imports.push((k.as_str().into(), to.as_str().into()));
                }
            }
        }
        // il nome più lungo vince
        self.host.imports.sort_by_key(|x| core::cmp::Reverse(x.0.len()));
    }
    fn play_text(&mut self, n: NodeId, text: &str, url: &str) {
        let old = self.host.script.replace(n);
        if let Err(e) = self.run_source(text, url, false) {
            self.report(&e);
        }
        self.host.script = old;
        self.rest();
    }
    /// Si può andare avanti con questo script?
    fn settled(&self, s: &Script) -> bool {
        if s.module { s.run.is_none_or(|p| !self.loader.waits(p)) } else { s.text.is_some() }
    }
    fn play(&mut self, i: usize) {
        let s = &mut self.host.load.scripts[i];
        if s.module && s.run.is_none() {
            let (n, url, text) = (s.node, s.url.clone(), s.text.take().and_then(|t| t.ok()));
            let p = self.module_run(&url, text.as_deref());
            // un errore si racconta quando succede, anche dopo un `await`
            let tell = self.new_clos("", 1, |it, _, a| {
                if !it.module_lost(arg(a, 0)) {
                    it.report(arg(a, 0));
                }
                Ok(Value::Undef)
            }, Vec::new());
            self.on_settle(p, Value::Undef, tell.into());
            self.ask_modules();
            if let Some(s) = self.host.load.scripts.iter_mut().find(|s| s.node == n) {
                s.run = Some(p);
            }
            return self.rest();
        }
        let s = self.host.load.scripts.remove(i);
        let ok = match (s.run, s.text) {
            (Some(p), _) => !self.promise_state(p).is_some_and(|r| r.is_err_and(|e| self.module_lost(&e))),
            (_, Some(Ok(t))) => {
                self.play_text(s.node, &t, &s.url);
                true
            }
            _ => false,
        };
        if s.src {
            self.tell(s.node, if ok { "load" } else { "error" }, 0);
        }
    }
    /// Fa una cosa sola fra quelle che si possono fare: uno script, o un passo del caricamento. Falso = per ora basta.
    /// Senza `all` solo quello che la lettura della pagina farebbe di fila: il resto lascia passare i timer scaduti.
    pub fn load_step(&mut self, all: bool) -> bool {
        if self.halt.is_some() {
            return false;
        }
        self.fresh();
        self.tell_pictures();
        self.ask_modules();
        let (v, styling) = (&self.host.load.scripts, self.host.styling());
        let ready = |w: Way| v.iter().position(|s| s.way == w).map(|i| (i, self.settled(&v[i]) && !styling));
        if let Some(i) = v.iter().position(|s| all && s.way == Way::Any && self.settled(s)) {
            self.play(i);
            return true;
        }
        let next = ready(Way::Now).or_else(|| if self.host.ready > 0 { ready(Way::Later) } else { None });
        if let Some((i, ok)) = next {
            let ok = ok && (all || !v[i].src);
            if ok {
                self.play(i);
            }
            return ok;
        }
        match self.host.ready {
            0 => {
                self.host.ready = 1;
                self.host.times[0] = self.clock();
                self.tell(Document::ROOT, "readystatechange", 0);
            }
            1 => {
                self.host.ready = 2;
                self.host.times[1] = self.clock();
                self.tell(Document::ROOT, "DOMContentLoaded", BUBBLES);
                self.host.times[2] = self.clock();
                self.first_target();
            }
            2 if all && v.is_empty() && !styling && !self.host.load.open.values().any(|w| matches!(w, What::Script(_) | What::Module(_) | What::Image(_))) => {
                self.host.ready = 3;
                self.tell(Document::ROOT, "readystatechange", 0);
                self.host.times[3] = self.clock();
                self.tell_page("Event", "load", 0);
                self.host.times[4] = self.clock();
                self.tell_page("PageTransitionEvent", "pageshow", 0);
                self.first_target();
                if self.host.ruled {
                    drop(self.js(super::window::JS_STORAGE, "renew", &Value::Undef, &[]));
                }
            }
            _ => return false,
        }
        true
    }
    /// La pagina si apre sul punto indicato dall'indirizzo, se chi guarda non l'ha già mossa.
    fn first_target(&mut self) {
        if !self.host.acted {
            self.show_target();
        }
    }

    // ── Fogli e immagini ──────────────────────────────────────────────────────────────────

    /// Un `<link>` o uno `<style>` è entrato nel documento, o è cambiato.
    pub fn start_link(&mut self, n: NodeId) {
        let h = &mut self.host;
        let Some(e) = h.doc.element(n) else { return };
        h.rev += 1;
        if e.name == "style" {
            h.doc.sheets.remove(&n);
            let css = h.doc.text_content(n);
            if css.contains("@import") && !h.show.linked.contains_key(&n) {
                if let Some(b) = h.base() {
                    h.imports(n, &css, &b, None);
                }
            }
            return;
        }
        let rel = |w: &str| e.attr("rel").is_some_and(|r| r.split_ascii_whitespace().any(|x| x.eq_ignore_ascii_case(w)));
        let print = e.attr("media").is_some_and(|m| !m.trim().is_empty() && m.split(',').all(|q| ["print", "speech"].iter().any(|p| q.trim().to_ascii_lowercase().starts_with(p))));
        let url = e.attr("href").filter(|u| !u.trim().is_empty()).and_then(|u| h.resolve(u)).map(|u| u.as_string());
        if !rel("stylesheet") || rel("alternate") || print || e.attr("disabled").is_some() || url.is_none() {
            h.show.linked.remove(&n);
            // chi aspetta `load` per accenderlo (`media="print"`, `rel="preload"`) non resta fermo
            if url.is_some() && (rel("preload") || rel("modulepreload") || print) {
                self.later(n, "load");
            }
            return;
        }
        let url = url.unwrap_or_default();
        if h.show.linked.get(&n).is_some_and(|v| v.iter().any(|p| p.main && p.url == url)) {
            return;
        }
        h.doc.sheets.remove(&n);
        let id = h.ask(&url, Sort::Stylesheet, false, What::Sheet(n, h.load.next + 1));
        h.show.linked.insert(n, alloc::vec![Part { id, url, main: true, media: String::new(), text: None }]);
    }
    /// L'immagine di un elemento è da prendere (o lo sarà quando sta per vedersi).
    pub fn start_image(&mut self, n: NodeId) {
        let h = &mut self.host;
        let Some(url) = h.picture(n) else {
            h.load.pics.remove(&n);
            return h.lose(n, true);
        };
        let key = h.key(n, &url);
        if h.load.pics.get(&n) == Some(&key) {
            return;
        }
        let known = h.show.images.find(&url).is_some() && (!plain(&key).0 || h.load.is_clean(&url));
        if known || h.load.asked.get(&key) == Some(&false) {
            h.load.pics.remove(&n);
            h.lose(n, !known);
            return self.later(n, if known { "load" } else { "error" });
        }
        h.lose(n, false);
        h.load.pics.insert(n, key.clone());
        h.load.fans.entry(key.clone()).or_default().push(n);
        let lazy = h.attr(n, "loading").is_some_and(|l| l.eq_ignore_ascii_case("lazy")) || h.load.asked.len() >= EAGER;
        if lazy && !url.starts_with("data:") {
            h.load.lazy.push(n);
        } else {
            h.ask_image(key);
        }
    }
    /// È arrivata un'immagine: la sanno tutti gli elementi che la mostrano.
    fn picture_in(&mut self, key: String, pic: Option<Pic>) {
        let (ok, l) = (pic.is_some(), &mut self.host.load);
        let v = l.fans.remove(&key).unwrap_or_default();
        l.done.extend(v.into_iter().filter(|n| l.pics.get(n) == Some(&key)).map(|n| (n, ok)));
        if let Some(p) = pic {
            let images = &mut self.host.show.images;
            match plain(&key) {
                (true, url) => images.replace(url, p),
                (_, url) => images.insert(url.into(), p),
            }
            self.host.touch();
        }
        self.host.load.asked.insert(key, false);
    }
    /// Gli avvisi delle immagini arrivate. Mentre la pagina aspetta uno script stanno fermi: nella lettura vera gli
    /// elementi dopo di lui non ci sarebbero ancora.
    fn tell_pictures(&mut self) {
        if self.host.load.scripts.iter().any(|s| s.way == Way::Now) {
            return;
        }
        for (n, ok) in core::mem::take(&mut self.host.load.done) {
            let n = self.wrap(n).into();
            self.soon(|it, _, _| {
                let (Some(n), ok) = (it.node_of(&it.bound(0)), truthy(&it.bound(1))) else { return Ok(Value::Undef) };
                if it.host.load.pics.remove(&n).is_some() {
                    it.host.lose(n, !ok);
                    it.tell(n, if ok { "load" } else { "error" }, 0);
                    let (mine, rest) = core::mem::take(&mut it.host.load.decoding).into_iter().partition(|d| d.0 == n);
                    it.host.load.decoding = rest;
                    let mine: Vec<_> = mine;
                    mine.into_iter().for_each(|d| it.decoded(d.1, ok));
                }
                Ok(Value::Undef)
            }, alloc::vec![n, ok.into()]);
        }
    }
    /// Risponde a `img.decode()`.
    pub fn decoded(&mut self, p: O, ok: bool) {
        let v = if ok { Value::Undef } else { self.dom_error::<()>("EncodingError", "The source image cannot be decoded.").err().unwrap_or(Value::Undef) };
        self.settle(p, ok, v);
    }
    /// Dopo l'impaginazione: sfondi, caratteri, disegni e immagini di cui adesso c'è bisogno.
    pub fn need(&mut self) {
        let h = &mut self.host;
        let mut want: Vec<String> = Vec::new();
        for i in &h.show.page.items {
            let mut add = |p: &Paint| if let Paint::Image { src, .. } = p { want.push(src.clone()) };
            match i {
                Item::Fill { paint, .. } => add(paint),
                Item::Layer { spec: Some(l) } => l.mask.iter().for_each(|m| add(&m.1)),
                Item::Image { src: Some(s), .. } if !h.load.lazy.is_empty() || h.load.pics.is_empty() => want.push(s.clone()),
                _ => {}
            }
        }
        let lazy = core::mem::take(&mut h.load.lazy);
        let (top, bottom) = (h.show.scroll - h.viewport.1, h.show.scroll + 2.0 * h.viewport.1);
        let (mut near, mut far) = (Vec::new(), BTreeSet::new());
        for n in lazy {
            let Some(u) = h.load.pics.get(&n).cloned() else { continue };
            if h.show.page.box_of(n, &h.view()).is_some_and(|r| r.y < bottom && r.bottom() > top) {
                near.push(u);
            } else {
                far.insert(plain(&u).1.to_string());
                h.load.lazy.push(n);
            }
        }
        for u in near.into_iter().chain(want.into_iter().filter(|u| !far.contains(u))) {
            if !h.load.asked.contains_key(&u) && h.show.images.find(&u).is_none() && !h.load.asked.contains_key(&[CORS, &u].concat()) {
                h.ask_image(u);
            }
        }
        if let Some(b) = h.base() {
            for u in crate::sprite_links(&h.doc, &b).into_iter().take(8).map(|u| u.as_string()) {
                if h.load.asked.insert(u.clone(), false).is_none() {
                    h.ask(&u.clone(), Sort::Image, false, What::Sprite(u));
                }
            }
        }
        self.need_fonts();
    }
    pub fn need_fonts(&mut self) {
        let h = &mut self.host;
        for (_, src) in h.show.images.fonts.wanted().into_iter().take(64) {
            if !h.load.open.values().any(|w| matches!(w, What::Font(v, _) if *v == src)) {
                match src.first().and_then(|u| h.resolve(u)) {
                    Some(u) => drop(h.ask(&u.as_string(), Sort::Font, true, What::Font(src, 0))),
                    None => drop(h.show.images.fonts.settle_src(&src, None)),
                }
            }
        }
    }
    /// Prima di lasciare la pagina: falso se la pagina chiede di restare.
    pub fn leaving(&mut self) -> bool {
        self.tell_page("BeforeUnloadEvent", "beforeunload", CANCEL)
    }
}
