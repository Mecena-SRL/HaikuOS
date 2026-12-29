//! La pagina vista da JavaScript: `window`, `document`, nodi, eventi, stili, rete e archivi. Un nodo ha un solo
//! involucro (`Kind::Node`), creato quando qualcuno lo guarda; elenchi di nodi, stili, eventi e indirizzi sono
//! oggetti che leggono il documento al momento (`Ex`). Le interfacce (`HTMLDivElement`, `MouseEvent`…) nascono la
//! prima volta che servono: quelle semplici da tabelle (`faces`, `event`), le classi intere da JavaScript (`*.js`).

/// Una riga di tabella per un nodo (`node`) o un elemento (`el`): si legge (`get`), si scrive (`set`), si chiama
/// (`fun`). Dopo un cambio partono gli avvisi per gli elementi con una classe della pagina.
macro_rules! def {
    (get $who:ident $name:literal |$it:ident, $n:ident| $x:expr) => {
        Def(concat!("get ", $name), 0, |$it, t, _| {
            let $n = $it.$who(t)?;
            let r = $x;
            Ok(r.into())
        })
    };
    (set $who:ident $name:literal |$it:ident, $n:ident, $v:ident| $x:expr) => {
        Def(concat!("set ", $name), 1, |$it, t, a| {
            let $n = $it.$who(t)?;
            let $v = arg(a, 0);
            $x;
            $it.done()
        })
    };
    (fun $who:ident $name:literal $len:literal |$it:ident, $n:ident, $a:ident| $x:expr) => {
        Def($name, $len, |$it, t, $a| {
            let $n = $it.$who(t)?;
            let r = $x;
            $it.told(r.into())
        })
    };
}

pub mod canvas;
mod computed;
pub mod event;
pub mod faces;
pub mod form;
pub mod idb;
pub mod input;
pub mod lists;
pub mod media;
mod motion;
pub mod net;
pub mod node;
mod sha;
pub mod storage;
pub mod style;
pub mod turn;
pub mod url;
pub mod view;
pub mod webauthn;
pub mod window;

use crate::css::selector::{MatchState, Places, Selector};
use crate::dom::{Document, NodeData, NodeId, Steps};
use crate::js::builtins::{native, open_table};
use crate::js::value::*;
use crate::js::*;
use crate::mem::Free;
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::rc::Rc;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// Gli oggetti della pagina che non sono nodi.
pub enum Ex {
    /// `window`: un nome che manca può essere un'interfaccia ancora da creare.
    Window,
    /// Nella catena di `window`: gli elementi con quell'`id`.
    Named,
    List(lists::List),
    /// `classList`, `relList`…: elemento e attributo.
    Tokens(NodeId, &'static str),
    /// `dataset`
    Data(NodeId),
    /// `attributes`, e un attributo solo (elemento, nome, valore quando è staccato).
    Attrs(NodeId),
    Attr(Option<NodeId>, String, String),
    /// `style`
    Style(NodeId),
    /// `getComputedStyle`: dell'elemento (0), del suo `::before` (1) o `::after` (2).
    Computed(NodeId, u8),
    /// `localStorage` (false) e `sessionStorage` (true)
    Store(bool),
    Url(Box<crate::url::Url>),
    Location,
    Event(Box<event::Ev>),
    /// Chi ascolta gli eventi di un oggetto.
    Ears(Vec<event::Ear>),
    /// `MutationObserver`: la sua funzione e quello che ha visto.
    Watcher(Value, Vec<Value>),
    /// `getContext("2d")` di un `<canvas>`; `Path2D`, sfumature, motivi (con pixel di un altro sito?) e misure di un testo.
    Canvas(NodeId),
    Path(Rc<core::cell::RefCell<crate::svg::path::Path>>),
    Gradient(Rc<crate::raster::Gradient>),
    Tile(Rc<crate::svg::Tile>, bool),
    Metrics(Box<canvas::Line>),
}

/// Segni di un nodo: sta nel documento; il suo script è già partito; ha una classe sua (`customElements`); è uno
/// script fatto da uno script, che parte appena arriva; la pulizia lo tiene; il suo `style` è quello di una regola.
pub const LIVE: u8 = 1;
pub const RAN: u8 = 2;
pub const CUSTOM: u8 = 4;
pub const FORCE: u8 = 8;
const KEEP: u8 = 16;
const RULE: u8 = 32;

#[derive(Clone, Copy)]
enum Lazy {
    Face(usize),
    Event(usize),
    Js(usize),
}

/// Una pagina, come la vede un service worker.
#[derive(Clone)]
pub struct Seen {
    pub id: u32,
    pub url: String,
    /// È servita da un worker, ed è in vista.
    pub ruled: bool,
    pub shown: bool,
}

#[derive(Default)]
pub struct Host {
    pub doc: Document,
    /// Cresce a ogni cambio del documento: chi tiene un elenco sa quando rifarlo.
    pub rev: u32,
    /// Cresce quando cambia la forma dell'albero (e non solo un attributo o un testo).
    shape: u32,
    /// L'involucro di ogni nodo.
    wraps: Vec<Option<O>>,
    marks: Vec<u8>,
    /// Posto di un nodo fra i fratelli l'ultima volta che si è cercato: un suggerimento.
    at: Vec<u32>,
    /// Elementi del documento per `id` e per `name`.
    ids: BTreeMap<String, Vec<NodeId>>,
    /// Quanti si possono chiamare `document.nome`.
    named: usize,
    /// Prototipo e costruttore di ogni interfaccia, e il prototipo per nome di elemento.
    faces: Vec<Option<(O, O)>>,
    kinds: BTreeMap<String, O>,
    lazy: Vec<(&'static str, Lazy)>,
    /// Classi scritte in JavaScript già caricate (un bit l'una) e l'oggetto con le funzioni che ricevono.
    loaded: u32,
    tools: Option<O>,
    /// Chiavi private: quello che un oggetto della pagina si porta dietro.
    slots: Vec<(&'static str, Str)>,
    sels: Vec<(Str, Rc<Vec<Selector>>)>,
    /// Le posizioni fra i fratelli per i selettori, finché la forma dell'albero è questa.
    places: (u32, Places),
    /// L'ultimo elemento di cui uno script ha toccato lo stile, il testo e le dichiarazioni.
    inline: (NodeId, String, Vec<crate::css::syntax::Declaration>),
    /// L'indirizzo da cui partono quelli relativi, e per quale stato della pagina (vedi `base`).
    from: core::cell::RefCell<(Option<u32>, String, Option<Rc<crate::url::Url>>)>,
    probe: crate::css::props::Probe,
    watch: Vec<node::Watch>,
    /// Avvisi per gli elementi con una classe loro, da mandare quando la nativa ha finito.
    todo: Vec<node::React>,
    /// Classi della pagina, per nome di elemento, e quelle che si stanno costruendo.
    custom: BTreeMap<String, node::Custom>,
    making: Vec<(O, Option<NodeId>)>,
    /// Classi di eventi già create.
    events: Vec<Option<(O, O)>>,
    /// Coppie leggi/scrivi di `onclick` e simili, per tipo di evento.
    ons: BTreeMap<String, (O, O)>,
    /// `window.event`
    now: Option<O>,
    ears: u32,
    /// Si sta già raccontando un errore: uno nuovo va dritto alla console.
    failing: bool,
    /// File scelti in un campo: nome, tipo e byte.
    pub files: BTreeMap<NodeId, Vec<(String, String, Vec<u8>)>>,
    clicking: Vec<NodeId>,
    /// Riquadri con un avviso `toggle` in arrivo, e se erano aperti.
    toggling: Vec<(NodeId, bool)>,
    /// Perché un campo non va bene: lo mostra il Browser.
    pub notice: Option<(NodeId, String)>,
    /// Com'era il campo quando ha preso il fuoco.
    typed: Option<String>,
    pub focus: Option<NodeId>,
    /// Sotto il puntatore, e premuto: dall'elemento agli antenati.
    pub hover: Vec<NodeId>,
    pub active: Vec<NodeId>,
    /// Il fuoco si è mosso con la tastiera (o da solo, prima di un clic).
    pub ring: bool,
    pub hand: input::Hand,
    /// Quello che la pagina chiede a chi la ospita.
    pub ask: Option<input::Ask>,
    /// L'elemento indicato dal frammento dell'indirizzo.
    target: Option<NodeId>,
    /// 0 la pagina si sta leggendo, 1 letta, 2 dopo `DOMContentLoaded`, 3 finita.
    pub ready: u8,
    /// Quando: letta, prima e dopo `DOMContentLoaded`, prima e dopo `load` (millisecondi dal 1970).
    pub times: [f64; 5],
    /// Lo script in corso.
    script: Option<NodeId>,
    pub url: String,
    /// `window.name`
    name: String,
    pub viewport: (f32, f32),
    pub load: net::Load,
    pub show: view::Show,
    pub moves: crate::css::play::Moves,
    /// Chi è scorso dall'ultimo fotogramma.
    moved: Vec<NodeId>,
    /// `URL.createObjectURL`: tipo e byte.
    blobs: BTreeMap<String, (String, Vec<u8>)>,
    /// Le voci della cronologia dentro questa pagina (`pushState`): indirizzo e stato; `here` = dove siamo.
    past: Vec<window::Spot>,
    here: usize,
    /// Quante pagine ci sono prima e dopo di questa nella cronologia della scheda.
    pub before: usize,
    pub after: usize,
    /// `history.scrollRestoration = "manual"`: tornando indietro lo scorrimento lo rimette la pagina.
    own_scroll: bool,
    /// Dove la pagina ha chiesto di andare.
    pub go: Option<window::Go>,
    /// Il testo scelto: da un nodo e un posto a un altro.
    pub chosen: Option<[(NodeId, usize); 2]>,
    /// Quello che la pagina ha copiato negli appunti.
    pub clip: Option<String>,
    /// Chi guarda la pagina l'ha già toccata: da qui in poi può suonare.
    pub acted: bool,
    pub media: BTreeMap<NodeId, media::Media>,
    pub easel: canvas::Easel,
    /// Fino a quando i filmati riposano, e i millisecondi passati intanto.
    pub lull: (f64, u32),
    /// Qualcuno guarda misure e incroci (`ResizeObserver`, `IntersectionObserver`): si controllano a ogni fotogramma.
    pub awake: bool,
    /// Byte a caso dal sistema.
    pub random: Option<fn(&mut [u8])>,
    /// La scheda non è davanti.
    pub hidden: bool,
    pub online: bool,
    pub store: Option<crate::storage::Shared>,
    /// Il posto della pagina fra quelle aperte del suo sito, se usa IndexedDB.
    pub seat: Option<crate::common::Seat>,
    /// È nata una transazione; un ascoltatore dell'ultimo evento ha sbagliato.
    pub born: bool,
    pub threw: bool,
    pub session: Option<crate::storage::Shared>,
    /// Quando si è aperta, un service worker copriva già la pagina.
    pub ruled: bool,
    /// Il numero della pagina, diverso per ognuna, e quello del service worker che gira qui (0 = una pagina).
    pub page: u32,
    pub worker: u32,
    /// Per un worker: le pagine aperte del suo sito.
    pub pages: Vec<Seen>,
    /// Lettere da spedire e lettere arrivate, col numero di chi le riceve (0 = tutte le pagine) o di chi le manda.
    pub mail: Vec<(u32, Vec<u8>)>,
    pub inbox: Vec<(u32, Vec<u8>)>,
    /// Un worker: non vuole aspettare che le pagine lascino quello di prima, gli script importati che gli mancano, e gli eventi
    /// in corso: il loro numero e la promessa che finiscano.
    pub skip: bool,
    pub missing: Vec<String>,
    pub events_on: Vec<(u32, O)>,
    /// Niente script: né quelli della pagina né gli `on…`.
    pub mute: bool,
    /// I cookie che gli script possono leggere, e quelli che hanno scritto.
    pub cookies: String,
    pub baked: Vec<String>,
    /// `importmap`
    imports: Vec<(String, String)>,
    /// Pila e memoria che restano.
    pub limit: crate::mem::Limit,
    /// La pagina non ci sta tutta: lo si è già detto.
    pub short: bool,
}

impl Host {
    /// È il prototipo di una classe della pagina (`EventTarget`…)?
    pub fn is_face(&self, p: O) -> bool {
        self.faces.iter().flatten().any(|f| f.0 == p)
    }
    pub fn mark_of(&self, n: NodeId) -> u8 {
        self.marks.get(n).copied().unwrap_or(0)
    }
    pub fn live(&self, n: NodeId) -> bool {
        self.mark_of(n) & LIVE != 0
    }
    fn set_mark(&mut self, n: NodeId, bit: u8, on: bool) {
        if self.marks.len() <= n {
            self.marks.resize(self.doc.nodes.len().max(n + 1), 0);
        }
        self.marks[n] = if on { self.marks[n] | bit } else { self.marks[n] & !bit };
    }
    fn hint(&mut self, n: NodeId, i: usize) {
        if self.at.len() <= n {
            self.at.resize(self.doc.nodes.len().max(n + 1), 0);
        }
        self.at[n] = i as u32;
    }
    /// Posto di un nodo fra i suoi fratelli.
    pub fn place(&mut self, n: NodeId) -> usize {
        let Some(p) = self.doc.parent(n) else { return 0 };
        let kids = self.doc.children(p);
        let g = self.at.get(n).map_or(0, |x| *x as usize);
        let near = g.saturating_sub(8)..(g + 9).min(kids.len());
        let i = near.clone().find(|i| kids[*i] == n).or_else(|| kids.iter().position(|k| *k == n)).unwrap_or(0);
        self.hint(n, i);
        i
    }
    /// Il fratello a `d` posti di distanza; con `el` si contano solo gli elementi.
    pub fn sibling(&mut self, n: NodeId, d: isize, el: bool) -> Option<NodeId> {
        let p = self.doc.parent(n)?;
        let mut i = self.place(n);
        loop {
            i = i.checked_add_signed(d)?;
            let k = *self.doc.children(p).get(i)?;
            if !el || self.doc.element(k).is_some() {
                self.hint(k, i);
                return Some(k);
            }
        }
    }
    /// Il primo elemento del documento con quel nome che passa la prova.
    pub fn by_name(&self, k: &str, f: impl Fn(&crate::dom::Element) -> bool) -> Option<NodeId> {
        let v = self.ids.get(k)?;
        let ok = |n: &&NodeId| self.doc.element(**n).is_some_and(&f);
        let first = *v.iter().find(ok)?;
        if v.len() == 1 {
            return Some(first);
        }
        self.doc.walk(Document::ROOT).find(|n| v.contains(n) && ok(&n))
    }
    pub fn by_id(&self, k: &str) -> Option<NodeId> {
        self.by_name(k, |e| e.id() == Some(k))
    }

    // ── Pulizia ───────────────────────────────────────────────────────────────────────────

    pub fn roots(&self, st: &mut Marks) {
        for (n, w) in self.wraps.iter().enumerate() {
            if self.live(n) {
                st.extend(w);
            }
        }
        st.extend(self.faces.iter().chain(&self.events).flatten().chain(self.ons.values()).flat_map(|x| [x.0, x.1]));
        st.extend(self.tools.iter().chain(&self.now));
        st.extend(self.watch.iter().map(|w| w.who));
        st.extend(self.making.iter().map(|m| m.0));
        st.extend(self.events_on.iter().map(|e| e.1));
        st.extend(self.past.iter().filter_map(|p| p.state.obj()));
        self.media.values().for_each(|m| m.mark(st));
        self.custom.values().for_each(|c| c.mark(st));
        self.load.mark(st);
        self.hand.mark(st);
    }
    /// Un nodo raggiungibile tiene vivo tutto il suo albero.
    pub fn mark_tree(&mut self, mut n: NodeId, st: &mut Marks) {
        while let (0, Some(p)) = (self.mark_of(n) & (LIVE | KEEP), self.doc.parent(n)) {
            n = p;
        }
        if self.mark_of(n) & (LIVE | KEEP) != 0 {
            return;
        }
        let mut w = Steps::new(n);
        while let Some(k) = w.next(&self.doc) {
            self.set_mark(k, KEEP, true);
            st.extend(self.wraps.get(k).copied().flatten());
            if let Some(c) = self.doc.element(k).and_then(|e| e.template_contents) {
                self.mark_tree(c, st);
            }
        }
    }
    pub fn mark(&mut self, x: &Ex, st: &mut Marks) {
        match x {
            Ex::List(l) => l.mark(self, st),
            Ex::Tokens(n, _) | Ex::Data(n) | Ex::Attrs(n) | Ex::Attr(Some(n), ..) | Ex::Style(n) | Ex::Computed(n, _) => self.mark_tree(*n, st),
            Ex::Event(e) => e.mark(st),
            Ex::Ears(v) => v.iter().for_each(|e| st.extend(e.f.obj())),
            Ex::Watcher(f, v) => st.extend(v.iter().chain([f]).filter_map(|v| v.obj())),
            Ex::Canvas(n) => {
                self.mark_tree(*n, st);
                self.easel.mark(*n, st);
            }
            _ => {}
        }
    }
    /// Dopo i segni: gli involucri morti si dimenticano, i nodi che nessuno può più raggiungere lasciano il posto.
    pub fn sweep(&mut self, live: &Marks) {
        self.wraps.iter_mut().filter(|w| w.is_some_and(|o| !live.has(o))).for_each(|w| *w = None);
        let mut st = Marks::default();
        let held: Vec<NodeId> = self.load.nodes().chain(self.watch.iter().map(|w| w.node)).chain(self.todo.iter().map(|r| r.node())).chain(self.script).chain(self.media.iter().filter(|m| m.1.busy()).map(|m| *m.0)).chain(self.moves.nodes()).collect();
        held.into_iter().for_each(|n| self.mark_tree(n, &mut st));
        for n in 0..self.doc.nodes.len() {
            if let (true, Some(c)) = (self.live(n), self.doc.element(n).and_then(|e| e.template_contents)) {
                self.mark_tree(c, &mut st);
            }
        }
        let vacant = self.doc.vacant();
        for (n, vacant) in vacant.into_iter().enumerate() {
            let m = self.mark_of(n);
            if m & KEEP != 0 {
                self.marks[n] = m & !KEEP;
            } else if m & LIVE == 0 && !vacant {
                self.doc.recycle(n);
                self.files.remove(&n);
                self.media.remove(&n);
                if self.easel.sheets.remove(&n).is_some() {
                    self.show.images.remove(&canvas::key(n));
                }
                if let Some(m) = self.marks.get_mut(n) {
                    *m = 0;
                }
            }
        }
    }
    /// La scheda è davanti?
    pub fn front(&self) -> bool {
        !self.hidden
    }
    pub fn state(&self) -> MatchState {
        MatchState { hover: self.hover.clone(), focus: self.focus, ring: self.ring, active: self.active.clone(), target: self.target, scope: None }
    }
}

/// Classi scritte in JavaScript: i nomi globali che creano, e il codice.
static JS: &[(&str, &str)] = &[
    ("URLSearchParams Headers Request Response FormData Blob File FileList FileReader XMLHttpRequest XMLHttpRequestUpload XMLHttpRequestEventTarget TextEncoder TextDecoder WebSocket EventSource", include_str!("net.js")),
    ("AbortSignal AbortController MediaQueryList VisualViewport Screen ScreenOrientation Navigator History Crypto Clipboard ClipboardItem PermissionStatus PublicKeyCredential AuthenticatorAttestationResponse AuthenticatorAssertionResponse \
      CredentialsContainer MessagePort MessageChannel Worker SharedWorker Notification DataTransfer CustomElementRegistry ElementInternals PerformanceObserver ReportingObserver IntersectionObserver IntersectionObserverEntry \
      ResizeObserver ResizeObserverEntry CSSRule CSSStyleRule CSSFontFaceRule CSSKeyframeRule CSSKeyframesRule CSSImportRule CSSGroupingRule CSSConditionRule CSSMediaRule CSSSupportsRule CSSStyleSheet MediaList FontFace FontFaceSet Image Option \
      Audio TimeRanges TextTrackList visualViewport trustedTypes CSS screen navigator history crypto customElements", include_str!("window.js")),
    ("DOMRectReadOnly DOMRect DOMPointReadOnly DOMPoint DOMMatrixReadOnly DOMMatrix WebKitCSSMatrix AbstractRange StaticRange Range Selection NodeFilter TreeWalker NodeIterator DOMParser XMLSerializer DOMImplementation XPathResult AnimationEffect \
      KeyframeEffect Animation CSSTransition CSSAnimation AnimationTimeline DocumentTimeline ShadowRoot SVGLength SVGAnimatedLength SVGAnimatedString SVGTransform SVGTransformList", include_str!("dom.js")),
    ("Cache CacheStorage ServiceWorker ServiceWorkerRegistration ServiceWorkerContainer caches", include_str!("storage.js")),
    ("ReadableStream ReadableStreamDefaultReader ReadableStreamDefaultController WritableStream WritableStreamDefaultWriter WritableStreamDefaultController TransformStream TransformStreamDefaultController TextEncoderStream TextDecoderStream \
      CountQueuingStrategy ByteLengthQueuingStrategy", include_str!("stream.js")),
    // solo dentro un worker
    ("", include_str!("worker.js")),
    ("DOMStringList IDBFactory IDBDatabase IDBTransaction IDBObjectStore IDBIndex IDBCursor IDBCursorWithValue IDBRecord IDBKeyRange IDBRequest IDBOpenDBRequest indexedDB", include_str!("idb.js")),
    ("BroadcastChannel Lock LockManager StorageManager", include_str!("tabs.js")),
    ("ImageData ImageBitmap ImageBitmapRenderingContext OffscreenCanvas OffscreenCanvasRenderingContext2D createImageBitmap", include_str!("canvas.js")),
];

impl Interp {
    // ── Interfacce ────────────────────────────────────────────────────────────────────────

    /// Il prototipo di un'interfaccia, creata adesso se non c'era.
    pub fn face(&mut self, name: &str) -> O {
        let i = faces::FACES.iter().position(|f| f.0 .0 == name).unwrap_or(0);
        self.face_at(i).0
    }
    fn face_at(&mut self, i: usize) -> (O, O) {
        if let Some(x) = self.host.faces.get(i).copied().flatten() {
            return x;
        }
        let f = &faces::FACES[i];
        let up = faces::FACES.iter().position(|x| x.0 .0 == f.1).map(|i| self.face_at(i));
        let p = self.heap.alloc(Obj::new(Some(up.map_or(self.p.object, |x| x.0)), Kind::Plain, 0));
        let c = native(self, &f.0, CTOR);
        self.host.faces.resize(faces::FACES.len(), None);
        self.host.faces[i] = Some((p, c));
        self.publish(f.0 .0, p, c, up);
        faces::reflect(self, p, c, f.3);
        open_table(self, p, f.4);
        let name = f.0 .0;
        if matches!(name, "HTMLElement" | "SVGElement" | "MathMLElement" | "Document") {
            self.put_ons(p, false);
        }
        if name == "Document" {
            ["readystatechange", "visibilitychange", "fullscreenchange", "fullscreenerror", "pointerlockchange", "pointerlockerror"].into_iter().for_each(|ty| self.put_on(p, ty));
        }
        match name {
            "URL" => open_table(self, c, url::STATIC),
            "CanvasRenderingContext2D" => [canvas::PATH, canvas::NUMBERS, canvas::KEYWORDS].into_iter().for_each(|t| open_table(self, p, t)),
            "Path2D" => open_table(self, p, canvas::PATH),
            _ => {}
        }
        // gli elenchi si percorrono come gli array
        let list = matches!(name, "NodeList" | "DOMTokenList");
        if list || matches!(name, "HTMLCollection" | "HTMLAllCollection" | "NamedNodeMap" | "CSSStyleDeclaration") {
            for k in ["@@iterator", "forEach", "entries", "keys", "values"].into_iter().take(if list { 5 } else { 1 }) {
                let a = self.atom(k);
                if let Some(v) = self.heap[self.p.array].props.get(&a).map(|p| p.v.clone()) {
                    self.set_raw(p, k, v, if k == "@@iterator" { WC } else { WEC });
                }
            }
        }
        (p, c)
    }
    /// Lega costruttore e prototipo e dà il nome globale, se la pagina non lo ha già preso.
    fn publish(&mut self, name: &str, p: O, c: O, up: Option<(O, O)>) {
        self.touch(c);
        self.set_raw(c, "prototype", p.into(), 0);
        self.set_raw(p, "constructor", c.into(), WC);
        self.set_raw(p, "@@toStringTag", name.into(), C);
        if let Some(u) = up {
            self.heap[c].proto = Some(u.1);
        }
        self.expose(name, c.into());
    }
    fn expose(&mut self, name: &str, v: Value) {
        self.host.lazy.retain(|x| x.0 != name);
        let k = self.atom(name);
        if self.heap[self.global].props.find(&k).is_none() {
            self.set_raw(self.global, name, v, WC);
        }
    }
    /// Un nome globale che non c'è: se è della pagina nasce adesso.
    fn named_global(&mut self, k: &Str) -> Result<bool, Value> {
        let Ok(i) = self.host.lazy.binary_search_by(|x| x.0.cmp(k.as_str())) else { return Ok(false) };
        match self.host.lazy[i].1 {
            Lazy::Face(i) => drop(self.face_at(i)),
            Lazy::Event(i) => drop(self.event_at(i)),
            Lazy::Js(i) => self.load_js(i)?,
        }
        Ok(true)
    }
    fn load_js(&mut self, i: usize) -> Result<(), Value> {
        if self.host.loaded >> i & 1 != 0 {
            return Ok(());
        }
        self.host.loaded |= 1 << i;
        self.host.lazy.retain(|x| !matches!(x.1, Lazy::Js(j) if j == i));
        let h = self.tools();
        let f = self.hidden(JS[i].1)?;
        let r = self.call(&f, &Value::Undef, &[h.into()])?;
        self.add_helpers(&r);
        Ok(())
    }
    /// Le funzioni che le classi in JavaScript ricevono.
    fn tools(&mut self) -> O {
        if let Some(o) = self.host.tools {
            return o;
        }
        let o = self.new_obj();
        self.host.tools = Some(o);
        builtins::table(self, o, builtins::HELP);
        builtins::table(self, o, window::TOOLS);
        builtins::table(self, o, storage::TOOLS);
        builtins::table(self, o, idb::TOOLS);
        builtins::table(self, o, motion::TOOLS);
        builtins::table(self, o, canvas::TOOLS);
        // la pagina può cambiare i nomi globali: qui restano quelli di serie
        for k in ["Promise", "DOMException", "structuredClone", "setTimeout", "clearTimeout", "queueMicrotask", "performance"] {
            let a = self.atom(k);
            if let Some(v) = self.heap[self.global].props.get(&a).map(|p| p.v.clone()) {
                self.set_raw(o, k, v, WC);
            }
        }
        o
    }
    /// Chiama una funzione scritta in JavaScript nel pezzo `i`.
    pub fn js(&mut self, i: usize, name: &str, this: &Value, args: &[Value]) -> Res {
        self.load_js(i)?;
        self.helper(name).map_or(Ok(Value::Undef), |f| self.call(&f, this, args))
    }
    /// Carica il pezzo in JavaScript che ha una classe.
    pub fn publisher(&mut self, class: &str) -> Result<(), Value> {
        JS.iter().position(|j| j.0.split_ascii_whitespace().any(|n| n == class)).map_or(Ok(()), |i| self.load_js(i))
    }

    /// Il risultato di una nativa che può aver cambiato il documento: prima partono gli avvisi.
    fn told(&mut self, r: Value) -> Res {
        if !self.host.todo.is_empty() {
            self.hold(&r);
            self.react()?;
        }
        Ok(r)
    }

    // ── Nodi ──────────────────────────────────────────────────────────────────────────────

    /// L'involucro di un nodo.
    pub fn wrap(&mut self, n: NodeId) -> O {
        if let Some(Some(o)) = self.host.wraps.get(n) {
            let o = *o;
            self.hold(&o.into());
            return o;
        }
        let (proto, fl) = match &self.host.doc.nodes[n].data {
            NodeData::Element(e) => {
                let fl = if e.is_html("form") || e.is_html("select") { EXOTIC } else { 0 };
                match self.host.kinds.get(&e.name) {
                    Some(p) => (*p, fl),
                    None => {
                        let (name, face) = (e.name.clone(), faces::of(e));
                        let p = self.face(face);
                        self.host.kinds.insert(name, p);
                        (p, fl)
                    }
                }
            }
            NodeData::Document => (self.face("HTMLDocument"), EXOTIC),
            NodeData::DocumentFragment => (self.face("DocumentFragment"), 0),
            NodeData::Doctype { .. } => (self.face("DocumentType"), 0),
            NodeData::Text(_) => (self.face("Text"), 0),
            NodeData::Comment(_) => (self.face("Comment"), 0),
        };
        let o = self.alloc(Obj::new(Some(proto), Kind::Node(n as u32), fl));
        if self.host.wraps.len() <= n {
            self.host.wraps.resize(self.host.doc.nodes.len(), None);
        }
        self.host.wraps[n] = Some(o);
        o
    }
    /// Un nodo come valore; niente = `null`.
    pub fn node_val(&mut self, n: Option<NodeId>) -> Value {
        n.map_or(Value::Null, |n| self.wrap(n).into())
    }
    pub fn node_of(&self, v: &Value) -> Option<NodeId> {
        match v.obj().map(|o| &self.heap[o].kind) {
            Some(Kind::Node(n)) => Some(*n as usize),
            _ => None,
        }
    }
    pub fn node(&mut self, t: &Value) -> Result<NodeId, Value> {
        self.node_of(t).map_or_else(|| self.fail("TypeError", "Illegal invocation"), Ok)
    }
    pub fn el(&mut self, t: &Value) -> Result<NodeId, Value> {
        match self.node_of(t).filter(|n| self.host.doc.element(*n).is_some()) {
            Some(n) => Ok(n),
            None => self.fail("TypeError", "Illegal invocation"),
        }
    }
    pub fn arg_node(&mut self, a: &[Value], i: usize) -> Result<NodeId, Value> {
        match self.node_of(arg(a, i)) {
            Some(n) => Ok(n),
            None => self.fail("TypeError", &brief!("parameter {} is not of type 'Node'.", i + 1)),
        }
    }
    pub fn arg_str(&mut self, a: &[Value], i: usize) -> Result<Str, Value> {
        self.to_str(arg(a, i))
    }
    /// Un oggetto della pagina.
    pub fn new_ex(&mut self, face: &str, x: Ex) -> O {
        let p = self.face(face);
        self.alloc(Obj::new(Some(p), Kind::Host(x.into()), EXOTIC))
    }
    pub fn ex(&self, v: &Value) -> Option<&Ex> {
        match v.obj().map(|o| &self.heap[o].kind) {
            Some(Kind::Host(x)) => Some(x),
            _ => None,
        }
    }

    // ── Proprietà private ─────────────────────────────────────────────────────────────────

    fn slot_key(&mut self, name: &'static str) -> Str {
        if let Some(s) = self.host.slots.iter().find(|s| s.0 == name) {
            return s.1.clone();
        }
        let s = Str::symbol(Some(name), PRIV);
        self.host.slots.push((name, s.clone()));
        s
    }
    /// Una cosa che un oggetto della pagina si porta dietro (chi lo ha non la vede).
    pub fn slot(&mut self, o: O, name: &'static str) -> Option<Value> {
        let k = self.slot_key(name);
        self.heap[o].props.get(&k).map(|p| p.v.clone())
    }
    pub fn set_slot(&mut self, o: O, name: &'static str, v: Value) {
        let k = self.slot_key(name);
        self.heap[o].props.set(&k, v, W);
    }
    /// Lo stesso oggetto ogni volta: nasce alla prima richiesta.
    pub fn once(&mut self, o: O, name: &'static str, f: impl FnOnce(&mut Interp) -> Value) -> Value {
        match self.slot(o, name) {
            Some(v) => v,
            None => {
                let v = f(self);
                self.set_slot(o, name, v.clone());
                v
            }
        }
    }

    // ── Agganci del motore ────────────────────────────────────────────────────────────────

    /// Una proprietà che l'oggetto calcola al momento.
    pub fn host_own(&mut self, o: O, k: &Key) -> Result<Option<(Value, u8)>, Value> {
        let x = match &self.heap[o].kind {
            Kind::Node(n) => return self.node_own(*n as usize, k),
            Kind::Host(x) => &**x,
            _ => return Ok(None),
        };
        match x {
            Ex::Window => {
                let Key::S(s) = k else { return Ok(None) };
                Ok(if self.named_global(s)? { self.heap[o].props.get(s).map(|p| (p.v.clone(), p.f)) } else { None })
            }
            Ex::Named => {
                let Key::S(s) = k else { return Ok(None) };
                let n = self.host.by_name(s.as_str(), |e| e.id() == Some(s.as_str()) || matches!(&*e.name, "img" | "form" | "embed" | "object" | "iframe" | "frame"));
                Ok(n.map(|n| (self.wrap(n).into(), WC)))
            }
            Ex::List(_) | Ex::Tokens(..) | Ex::Data(_) | Ex::Attrs(_) => self.list_own(o, k),
            Ex::Style(_) | Ex::Computed(..) => self.style_own(o, k),
            Ex::Store(_) => self.store_own(o, k),
            _ => Ok(None),
        }
    }
    /// Scrive una proprietà che l'oggetto gestisce da sé; `None` = è una qualunque.
    pub fn host_set(&mut self, o: O, k: &Key, v: &Value) -> Result<Option<bool>, Value> {
        let Kind::Host(x) = &self.heap[o].kind else { return self.node_set(o, k, v) };
        match &**x {
            Ex::Data(n) => self.data_set(*n, k, v),
            Ex::Style(n) => self.style_set(Some(*n), k, v),
            Ex::Computed(..) => self.style_set(None, k, v),
            Ex::Store(_) => self.store_set(o, k, v),
            Ex::List(l) => match k {
                Key::I(i) if self.host.is_html(l.of, "select") => self.set_option(l.of, *i, v).map(Some),
                _ => Ok(None),
            },
            _ => Ok(None),
        }
    }
    pub fn host_del(&mut self, o: O, k: &Key) -> Result<Option<bool>, Value> {
        let Kind::Host(x) = &self.heap[o].kind else { return Ok(None) };
        match &**x {
            Ex::Data(n) => self.data_del(*n, k),
            Ex::Store(_) => self.store_del(o, k),
            _ => Ok(None),
        }
    }
    pub fn host_keys(&mut self, o: O) -> Vec<Key> {
        match &self.heap[o].kind {
            Kind::Host(x) => match &**x {
                Ex::List(_) | Ex::Tokens(..) | Ex::Data(_) | Ex::Attrs(_) | Ex::Style(_) => self.list_keys(o),
                Ex::Store(_) => self.store_keys(o),
                _ => Vec::new(),
            },
            Kind::Node(n) => self.node_keys(*n as usize),
            _ => Vec::new(),
        }
    }
    fn key_text(&mut self, k: &Key) -> String {
        match k {
            Key::I(i) => i.to_string(),
            Key::S(s) => s.as_str().into(),
        }
    }

    // ── Inizio ────────────────────────────────────────────────────────────────────────────

    /// Dà una pagina al motore.
    pub fn open_page(&mut self, doc: Document, url: &str) {
        self.host.doc = doc;
        self.host.url = url.into();
        self.host.past = alloc::vec![window::Spot { url: url.into(), state: Value::Null, scroll: 0.0 }];
        (self.host.online, self.host.ring) = (true, true);
        self.loader.resolve = window::resolve_module;
        self.origin = self.now_ms;
        let mut lazy: Vec<(&'static str, Lazy)> = faces::FACES.iter().enumerate().map(|(i, f)| (f.0 .0, Lazy::Face(i))).collect();
        lazy.extend(event::EVENTS.iter().enumerate().map(|(i, e)| (e.0, Lazy::Event(i))));
        lazy.extend(JS.iter().enumerate().flat_map(|(i, j)| j.0.split_ascii_whitespace().map(move |n| (n, Lazy::Js(i)))));
        lazy.sort_unstable_by_key(|x| x.0);
        self.host.lazy = lazy;
        self.tools();
        window::install(self);
        for n in self.join(Document::ROOT) {
            self.start_script(n, true);
        }
    }
    /// Dà al motore l'ambito di un worker: niente pagina né elementi.
    pub fn open_worker(&mut self, url: &str) -> Result<(), Value> {
        self.open_page(Document::new(), url);
        window::bare(self)?;
        self.load_js(window::JS_WORKER)
    }
}
