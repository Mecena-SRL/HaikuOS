//! La pagina come si vede: fogli, stili, impaginazione, scorrimento, immagini. Si rifà solo quando qualcosa è
//! cambiato, anche in mezzo a uno script che misura: così le misure sono sempre quelle vere.
use super::*;
use crate::css::cascade::{Origin, StyleEngine, Styles, Stylesheet, Viewport, UA_CSS};
use crate::css::play::Who;
use crate::css::made::{Was, LOST, SIGN};
use crate::css::style::{ComputedStyle, Display, Position};
use crate::image::{ImageCache, Pic};
use crate::dom::Namespace;
use crate::layout::{layout_document, resolve, ApproxMeasure, Input, Item, Page, Rect, TextMeasure, View};
use crate::raster::{mul, M};
use crate::svg::path::Path;
use core::cell::Cell;

/// Byte di un pezzo di disegno, con le zone e i riquadri della pagina.
const ITEM: usize = 256;
/// Passi che gli script di un turno possono spendere a rifare le misure (un paio di secondi): poi leggono le ultime.
const MEASURES: i64 = 1 << 26;

/// Un foglio già letto: di quale elemento, da che testo, con che condizione.
struct Known {
    node: NodeId,
    text: Rc<str>,
    media: String,
    sheet: Rc<Stylesheet>,
}

pub struct Show {
    pub fonts: &'static dyn TextMeasure,
    pub images: ImageCache,
    /// Fogli di chi mostra la pagina, prima di quelli dell'autore, e regole `@font-face` aggiunte dagli script.
    pub extra: Vec<Rc<str>>,
    pub faces: String,
    /// `faces` è cambiato: i caratteri si rileggono.
    pub renew: bool,
    /// Fogli arrivati dalla rete, per elemento: ognuno dopo quelli che importa.
    pub linked: BTreeMap<NodeId, Vec<net::Part>>,
    known: Vec<Known>,
    used: Vec<Rc<Stylesheet>>,
    pub engine: Option<StyleEngine>,
    pub styles: Styles,
    pub page: Page,
    /// Stili di `::before` (false) e `::after`, e quelli chiesti di elementi dentro una parte nascosta: valgono fino
    /// alla prossima impaginazione.
    pub pseudo: BTreeMap<(NodeId, bool), Rc<ComputedStyle>>,
    pub unseen: BTreeMap<NodeId, Rc<ComputedStyle>>,
    /// `Host::rev` dell'ultima impaginazione, e di quella mostrata.
    seen: Option<u32>,
    /// I passi spesi qui in questo turno; e la pagina è così pesante che per un po' valgono le misure che ci sono.
    pub spent: i64,
    pub still: bool,
    pub drawn: Option<u32>,
    /// Da allora qualcuno si è mosso, senza rifare l'impaginazione.
    pub lit: bool,
    /// La misura della finestra che la pagina conosce.
    pub size: (f32, f32),
    pub scroll: f32,
    pub inner: Vec<(NodeId, f32, f32)>,
    /// Il cursore di scrittura è nella metà del tempo in cui non si vede.
    pub off: bool,
    /// Nell'ultimo giro è cambiato solo il fotogramma di qualche filmato.
    pub films: bool,
}

impl Default for Show {
    fn default() -> Show {
        Show {
            fonts: &ApproxMeasure, images: ImageCache::default(), extra: Vec::new(), faces: String::new(), renew: false, pseudo: BTreeMap::new(), unseen: BTreeMap::new(), linked: BTreeMap::new(), known: Vec::new(), used: Vec::new(), engine: None, styles: Styles::default(), page: Page::default(),
            seen: None, spent: 0, still: false, drawn: None, lit: false, size: (0.0, 0.0), scroll: 0.0, inner: Vec::new(), off: false, films: false,
        }
    }
}

impl Show {
    /// L'impaginazione è cambiata dall'ultimo fotogramma?
    pub fn stale(&self) -> bool {
        self.seen != self.drawn
    }
    pub fn shown(&mut self) {
        self.drawn = self.seen;
    }
}

/// Toglie dal documento i nodi aggiunti per impaginare: per chi clicca e misura sono il loro elemento. Torna gli stili di
/// `::before` e `::after`.
fn unmake(doc: &mut Document, st: &mut Styles, page: &mut Page) -> BTreeMap<(NodeId, bool), Rc<ComputedStyle>> {
    let (mut own, mut looks): (BTreeMap<NodeId, (NodeId, u8)>, _) = (BTreeMap::new(), BTreeMap::new());
    while let Some((n, was)) = st.was.pop() {
        match was {
            Was::Look(s) => st.styles[n] = Some(s),
            Was::Text(t) => doc.nodes[n].data = NodeData::Text(t),
        }
    }
    for (n, up, kind) in core::mem::take(&mut st.made) {
        looks.extend(st.styles[n].clone().filter(|_| kind < 2).map(|s| ((up, kind == 1), s)));
        // la lettera può stare in una casella aggiunta
        let up = own.get(&up).map_or(up, |o| o.0);
        own.extend(doc.descendants(n).into_iter().map(|k| (k, (up, kind))));
        doc.detach(n);
    }
    if own.is_empty() {
        return looks;
    }
    page.hits.iter_mut().for_each(|h| h.node = own.get(&h.node).map_or(h.node, |o| o.0));
    page.boxes.retain(|b| !own.contains_key(&b.0));
    for i in &mut page.items {
        let Item::Layer { spec: Some(l) } = i else { continue };
        if let Some(o) = own.get(&l.who) {
            // chi non è uno pseudo-elemento non si muove
            l.who = if o.1 < 2 { layer((o.0, o.1 + 1)) } else { NodeId::MAX };
        }
    }
    for k in own.into_keys() {
        st.styles[k] = None;
        doc.recycle(k);
    }
    looks
}

/// Il nome di chi si muove fra i gruppi di una pagina.
fn layer(w: Who) -> NodeId {
    if w.1 == 0 { w.0 } else { !(w.0 * 2 + w.1 as usize - 1) }
}

impl Host {
    pub fn view(&self) -> View<'_> {
        View { scroll: self.show.scroll, inner: &self.show.inner, height: self.viewport.1, off: self.show.off }
    }
    /// Rilegge i fogli cambiati; con fogli diversi il motore degli stili riparte.
    fn sheets(&mut self) {
        let Host { doc, show, viewport, limit, .. } = self;
        let (free, tank, old_page) = (limit.free, &*doc, doc.quirks == crate::dom::QuirksMode::Quirks);
        let mut old = core::mem::take(&mut show.known);
        let mut now: Vec<Known> = Vec::new();
        let mut add = |node: NodeId, text: &str, whole: Option<&Rc<str>>, media: &str| {
            let i = old.iter().position(|k| k.node == node && k.media == media && (k.text.as_ptr() == text.as_ptr() || *k.text == *text));
            now.push(match i {
                Some(i) => old.swap_remove(i),
                None => {
                    tank.toil(text.len() / 4);
                    let text = whole.map_or_else(|| text.into(), Rc::clone);
                    let sheet = Rc::new(Stylesheet::parse_media(text.clone(), Origin::Author, media, old_page, free));
                    Known { node, text, media: media.into(), sheet }
                }
            });
        };
        show.extra.iter().for_each(|x| add(NodeId::MAX, x, Some(x), ""));
        for n in doc.walk(Document::ROOT) {
            let Some(e) = doc.element(n) else { continue };
            let link = e.name == "link";
            if (!link && e.name != "style") || (link && e.attr("disabled").is_some()) || e.attr("type").is_some_and(|t| !t.trim().is_empty() && !t.trim().eq_ignore_ascii_case("text/css")) {
                continue;
            }
            let (media, own) = (e.attr("media").unwrap_or("").trim(), doc.sheets.get(&n));
            for p in show.linked.get(&n).into_iter().flatten().filter(|p| own.is_none() || !p.main) {
                if let Some(t) = &p.text {
                    add(n, t, Some(t), if p.media.is_empty() { media } else { &p.media });
                }
            }
            match own {
                Some(t) => add(n, t.as_str(), None, media),
                None if !link => add(n, &doc.text_content(n), None, media),
                None => {}
            }
        }
        if let Some(t) = doc.sheets.get(&Document::ROOT) {
            add(Document::ROOT, t.as_str(), None, "");
        }
        show.known = now;
        let vp = Viewport { width: viewport.0, height: viewport.1 };
        let ua = show.used.first().cloned().unwrap_or_else(|| Rc::new(Stylesheet::parse(UA_CSS, Origin::UserAgent)));
        let all: Vec<Rc<Stylesheet>> = core::iter::once(ua).chain(show.known.iter().map(|k| k.sheet.clone())).collect();
        let same = all.len() == show.used.len() && all.iter().zip(&show.used).all(|(a, b)| Rc::ptr_eq(a, b));
        if !same || core::mem::take(&mut show.renew) {
            let text = show.known.iter().map(|k| &*k.text).chain([show.faces.as_str()]);
            show.images.fonts = show.images.fonts.renew(text.flat_map(|t| crate::font::rules(t, free)).take(crate::font::MANY).collect());
        }
        if !same || show.engine.as_ref().is_none_or(|e| e.viewport() != vp) {
            let containers = show.engine.take().map_or(BTreeMap::new(), |e| e.containers);
            doc.toil(show.known.iter().map(|k| k.text.len() / 64).sum());
            // se l'indice non ci sta, la pagina resta senza i suoi stili
            let fit = doc.fits(StyleEngine::need(&all));
            doc.short |= !fit;
            let mut e = StyleEngine::new(if fit { all.clone() } else { all[..1].to_vec() }, vp);
            e.containers = containers;
            (show.engine, show.used) = (Some(e), all);
        }
    }
    /// Rifà stili e impaginazione, se qualcosa è cambiato da quando si sono fatti.
    pub fn layout(&mut self) -> bool {
        // con la pila quasi finita (uno script che misura mentre richiama sé stesso), o se si sono già rifatte troppe
        // volte, valgono le misure di prima
        if self.show.seen == Some(self.rev) || self.limit.deep() || ((self.show.still || self.show.spent > MEASURES) && self.doc.toil(500)) {
            return false;
        }
        self.show.seen = Some(self.rev);
        let left = self.doc.fuel.get();
        self.sheets();
        let (state, base, viewport, focus) = (self.state(), self.base(), self.viewport, self.focus);
        let Host { doc, show, moves, limit, load, .. } = self;
        let limit = *limit;
        // quello di prima e quello nuovo devono starci insieme; se no il primo si butta subito
        let old = show.engine.as_ref().map_or(0, StyleEngine::weight) + show.page.items.len() * ITEM;
        if !limit.free.room(old * 2) {
            (show.page, show.styles) = Default::default();
            show.engine.iter_mut().for_each(StyleEngine::forget);
            moves.leap();
        }
        let Show { fonts, images, engine: Some(engine), .. } = show else { return false };
        (engine.limit, images.free, moves.free) = (limit, limit.free, limit.free);
        let cut = core::mem::take(&mut doc.cut);
        moves.forget(doc, cut);
        load.lost.retain(|n| doc.element(*n).is_some_and(|e| e.name == "img"));
        if !load.lost.is_empty() && images.find(LOST).is_none() {
            images.free.room(1 << 12).then(|| Pic::load(SIGN.into(), *fonts, limit)).flatten().into_iter().for_each(|p| images.insert(LOST.into(), p));
        }
        let mut again = true;
        loop {
            let mut styles = engine.compute(doc, &state, Some(moves));
            engine.pseudos(doc, &state, &mut styles, Some(moves));
            styles.stand_in(doc, &load.lost, limit);
            let mut sizes = BTreeMap::new();
            let mut page = layout_document(Input { doc, styles: &styles, measure: *fonts, base: base.as_deref(), images, viewport, focus, limit }, again.then_some(&mut sizes));
            show.pseudo = unmake(doc, &mut styles, &mut page);
            // chi sta in un contenitore può guardarne la misura: nota quella, si rifà una volta
            if again && sizes != engine.containers {
                (engine.containers, again) = (sizes, false);
                continue;
            }
            show.unseen.clear();
            if (page.short || doc.short) && !core::mem::replace(&mut self.short, true) {
                self.notice = Some((Document::ROOT, "La pagina è troppo pesante: se ne vede solo una parte".into()));
            }
            (show.styles, show.page) = (styles, page);
            show.spent += left - doc.fuel.get();
            self.show.scroll = self.show.scroll.min(self.max_scroll());
            return true;
        }
    }
    /// Chi si muove solo nel disegno cambia aspetto senza rifare l'impaginazione. Falso: non si può, o si rifà comunque.
    pub fn glide(&mut self) -> bool {
        if self.show.seen != Some(self.rev) {
            return false;
        }
        let (base, viewport, focus) = (self.base(), self.viewport, self.focus);
        let Host { doc, show, moves, limit, .. } = self;
        let Show { fonts, images, engine: Some(engine), styles, pseudo, page, .. } = show else { return false };
        let now = |w: Who| if w.1 == 0 { styles.styles.get(w.0)?.clone() } else { pseudo.get(&(w.0, w.1 == 2)).cloned() };
        let Some(looks) = moves.glide(engine, now) else { return false };
        // i pezzi di un disegno SVG non hanno un gruppo loro: si rifà il disegno
        let (mut tops, left) = (Vec::new(), Cell::new(crate::svg::WORK));
        for n in page.pose(&looks.iter().map(|(w, s)| (layer(*w), s.clone())).collect()) {
            let svg = |n: NodeId| doc.element(n).is_some_and(|e| e.ns == Namespace::Svg);
            let mut top = n;
            while let Some(p) = doc.nodes.get(top).and_then(|t| t.parent).filter(|p| svg(top) && svg(*p)) {
                top = p;
            }
            if top != n && !tops.contains(&top) {
                tops.push(top);
            }
        }
        for (w, s) in looks {
            if w.1 == 0 { styles.styles[w.0] = Some(s) } else { drop(pseudo.insert((w.0, w.1 == 2), s)) }
        }
        let i = Input { doc, styles, measure: *fonts, base: base.as_deref(), images, viewport, focus, limit: *limit };
        for it in &mut page.items {
            let Item::Vector { node, rect, svg, .. } = it else { continue };
            if let Some(k) = tops.iter().position(|t| t == node) {
                *svg = Rc::new(crate::svg::inline(i, *node, rect.w, rect.h, &left));
                tops.swap_remove(k);
            }
        }
        show.lit = true;
        // chi non si vedeva per niente non ha nemmeno un disegno
        tops.is_empty()
    }
    /// La prossima richiesta rifà tutto (sono cambiati immagini, finestra, stato).
    pub fn touch(&mut self) {
        self.rev += 1;
    }
    pub fn max_scroll(&self) -> f32 {
        (self.show.page.height - self.viewport.1).max(0.0)
    }
    /// Riquadro di un elemento nel documento, senza scorrimenti né trasformazioni.
    pub fn bare(&self, n: NodeId) -> Option<Rect> {
        let b = &self.show.page.boxes;
        Some(b[b.binary_search_by_key(&n, |b| b.0).ok()?].1)
    }
    /// Un elemento con una misura sua, anche se sta in riga.
    pub fn solid(&self, n: NodeId) -> bool {
        self.doc.element(n).is_some_and(|e| matches!(&*e.name, "img" | "video" | "canvas" | "svg" | "iframe" | "embed" | "input" | "textarea" | "select" | "button"))
    }
    /// L'immagine di un elemento non c'è (`gone`), o potrebbe ancora esserci.
    pub fn lose(&mut self, n: NodeId, gone: bool) {
        let gone = gone && self.doc.element(n).is_some_and(|e| e.name == "img");
        if (if gone { self.load.lost.insert(n) } else { self.load.lost.remove(&n) }) && self.show.styles.get(n).is_some() {
            self.touch();
        }
    }
    /// L'elemento che fa le veci della finestra.
    fn is_view(&self, n: NodeId) -> bool {
        Some(n) == if self.doc.quirks == crate::dom::QuirksMode::Quirks { self.body() } else { self.html() }
    }
    /// L'indirizzo dell'immagine di un elemento: è la sua chiave fra le immagini.
    pub fn picture(&self, n: NodeId) -> Option<String> {
        let e = self.doc.element(n)?;
        let src = match &*e.name {
            "image" => e.attr("href").or_else(|| e.attr("xlink:href")),
            "video" => e.attr("poster"),
            _ => crate::img_src(e),
        };
        src.filter(|s| !s.trim().is_empty() && self.doc.fits(crate::layout::weight(s))).map(|s| resolve(self.base().as_deref(), s))
    }
}

impl Interp {
    /// Riquadro di un elemento nella finestra: x, y, larghezza, altezza.
    pub fn rect(&mut self, n: NodeId) -> [f64; 4] {
        self.host.layout();
        let h = &self.host;
        if let Some(r) = h.show.page.box_of(n, &h.view()) {
            return [r.x, r.y - h.show.scroll, r.w, r.h].map(f64::from);
        }
        // un pezzo di un disegno SVG
        if h.doc.element(n).is_none_or(|e| e.ns != Namespace::Svg) {
            return [0.0; 4];
        }
        let Some((m, b, _)) = self.drawn(n, true) else { return [0.0; 4] };
        let r = crate::svg::turned([b[0], b[1], b[0] + b[2], b[1] + b[3]], &m);
        [r[0], r[1], r[2] - r[0], r[3] - r[1]].map(f64::from)
    }
    /// Misura di un elemento, bordi compresi, senza trasformazioni (`offsetWidth`, `offsetHeight`).
    pub fn size(&mut self, n: NodeId) -> (i32, i32) {
        self.host.layout();
        self.host.bare(n).map_or((0, 0), |r| ((r.w + 0.5) as i32, (r.h + 0.5) as i32))
    }
    /// Per `IntersectionObserver`: il riquadro di un elemento, la parte che se ne vede dentro `root` (niente = la
    /// finestra), e il riquadro di `root` allargato dai margini (px e percentuale per lato, dall'alto in senso orario).
    pub fn meet(&mut self, n: NodeId, root: Option<NodeId>, m: &[f64]) -> (Rect, Option<Rect>, Rect) {
        self.host.layout();
        let h = &self.host;
        let (v, page, root) = (h.view(), &h.show.page, root.filter(|r| *r != Document::ROOT));
        let area = match root {
            None => Rect::new(0.0, v.scroll, h.viewport.0, h.viewport.1),
            Some(r) => {
                let clips = h.show.styles.get(r).filter(|s| s.overflow != [0, 0]);
                page.box_of(r, &v).unwrap_or_default().inset([0, 1, 2, 3].map(|i| clips.map_or(0.0, |s| s.border(i))))
            }
        };
        let side = |i: usize, whole: f32| (m.get(i * 2).unwrap_or(&0.0) + m.get(i * 2 + 1).unwrap_or(&0.0) / 100.0 * whole as f64) as f32;
        let (t, r, b, l) = (side(0, area.h), side(1, area.w), side(2, area.h), side(3, area.w));
        let area = Rect::new(area.x - l, area.y - t, area.w + l + r, area.h + t + b);
        let (all, seen) = page.seen_of(n, root, &v).unwrap_or_default();
        let seen = seen.filter(|_| root.is_none_or(|r| h.contains(r, n))).and_then(|s| s.touch(&area));
        let up = |r: Rect| Rect { y: r.y - v.scroll, ..r };
        (up(all), seen.map(up), up(area))
    }
    /// Per `ResizeObserver`: larghezza e altezza del contenuto e del riquadro col bordo, e quanto il contenuto sta
    /// dentro il bordo.
    pub fn sizes(&mut self, n: NodeId) -> [f32; 6] {
        self.host.layout();
        let h = &self.host;
        let (Some(r), Some(s)) = (h.bare(n), h.show.styles.get(n)) else { return [0.0; 6] };
        if s.display == Display::Inline && !h.solid(n) {
            return [0.0; 6];
        }
        let room = h.room(n, s)[2];
        let [t, a, b, l] = [0, 1, 2, 3].map(|i| s.padding[i].resolve(room));
        let c = r.inset([0, 1, 2, 3].map(|i| s.border(i) + [t, a, b, l][i]));
        [c.w, c.h, r.w, r.h, l, t]
    }
    /// Un elemento SVG: dal suo spazio alla finestra (o all'angolo del disegno, senza `page`), il riquadro di quello che
    /// contiene (angolo, larghezza e altezza), e il contorno se è una forma.
    pub fn drawn(&mut self, n: NodeId, page: bool) -> Option<(M, [f32; 4], Option<Path>)> {
        self.host.layout();
        let h = &self.host;
        let mut top = n;
        // sulla pagina, quello che serve solo ad altri non sta da nessuna parte
        let spare = |n: NodeId| h.doc.element(n).is_some_and(|e| matches!(&*e.name, "defs" | "clipPath" | "mask" | "marker" | "symbol" | "pattern" | "filter" | "linearGradient" | "radialGradient"));
        while let Some(p) = h.doc.parent(top).filter(|p| h.doc.element(*p).is_some_and(|e| e.ns == Namespace::Svg)) {
            if page && spare(top) {
                return None;
            }
            top = p;
        }
        let (r, s, base) = (h.bare(top)?, h.show.styles.get(top)?, h.base());
        let room = h.room(top, s)[2];
        let edge = [0, 1, 2, 3].map(|i| s.border(i) + s.padding[i].resolve(room));
        let c = r.inset(edge);
        let i = Input { doc: &h.doc, styles: &h.show.styles, measure: h.show.fonts, base: base.as_deref(), images: &h.show.images, viewport: h.viewport, focus: None, limit: h.limit };
        let (m, b, path) = crate::svg::measure(i, top, n, c.w, c.h)?;
        let at = h.show.page.box_of(top, &h.view()).filter(|_| page).map_or((0.0, 0.0), |r| (r.x + edge[3], r.y + edge[0] - h.show.scroll));
        Some((mul(&[1.0, 0.0, 0.0, 1.0, at.0, at.1], &m), [b[0], b[1], b[2] - b[0], b[3] - b[1]], path))
    }
    pub fn new_rect(&mut self, r: [f64; 4]) -> Res {
        self.js(window::JS_DOM, "rect", &Value::Undef, &r.map(Value::num))
    }
    /// Parte visibile dentro i bordi (`clientWidth`, `clientHeight`).
    pub fn client(&mut self, n: NodeId) -> (i32, i32) {
        self.host.layout();
        let h = &self.host;
        if h.is_view(n) {
            return (h.viewport.0 as i32, h.viewport.1 as i32);
        }
        let (Some(r), Some(s)) = (h.bare(n), h.show.styles.get(n)) else { return (0, 0) };
        if s.display == Display::Inline && !h.solid(n) {
            return (0, 0);
        }
        ((r.w - s.border(1) - s.border(3) + 0.5) as i32, (r.h - s.border(0) - s.border(2) + 0.5) as i32)
    }
    /// Larghezza di un bordo (`clientTop`, `clientLeft`).
    pub fn edge(&mut self, n: NodeId, side: usize) -> i32 {
        self.host.layout();
        self.host.show.styles.get(n).map_or(0, |s| s.border(side) as i32)
    }
    /// Un elemento che occupa un posto nella pagina.
    pub fn shown(&mut self, n: NodeId) -> bool {
        self.host.layout();
        self.host.show.styles.get(n).is_some_and(|s| !matches!(s.display, Display::None | Display::Contents))
    }
    /// Misura del contenuto (`scrollWidth`, `scrollHeight`).
    pub fn content(&mut self, n: NodeId) -> (i32, i32) {
        let c = self.client(n);
        let p = &self.host.show.page;
        if self.host.is_view(n) {
            return (p.width as i32, p.height as i32);
        }
        p.scrollers.iter().find(|s| s.node == n).map_or(c, |s| ((s.content.0 + 0.5) as i32, (s.content.1 + 0.5) as i32))
    }
    /// Di quanto è scorso un elemento, o la pagina.
    pub fn scroll_of(&mut self, n: NodeId) -> (f64, f64) {
        self.host.layout();
        let h = &self.host;
        if n == Document::ROOT || h.is_view(n) {
            return (0.0, h.show.scroll as f64);
        }
        let (x, y) = h.show.page.scrollers.iter().find(|s| s.node == n).map_or((0.0, 0.0), |s| h.view().of(s));
        (x as f64, y as f64)
    }
    /// Scorre un elemento (`None` = la pagina); l'evento parte al prossimo fotogramma.
    pub fn scroll_to(&mut self, n: Option<NodeId>, x: Option<f64>, y: Option<f64>) {
        self.host.layout();
        let h = &mut self.host;
        let n = n.filter(|n| *n != Document::ROOT && !h.is_view(*n));
        let to = |v: Option<f64>, old: f32, max: f32| v.filter(|v| v.is_finite()).map_or(old, |v| (v as f32).clamp(0.0, max));
        let moved = match n {
            None => {
                let y = to(y, h.show.scroll, h.max_scroll());
                core::mem::replace(&mut h.show.scroll, y) != y
            }
            Some(n) => {
                let Some(s) = h.show.page.scrollers.iter().find(|s| s.node == n) else { return };
                let (old, max) = (h.view().of(s), s.max());
                let new = (to(x, old.0, max.0), to(y, old.1, max.1));
                h.show.inner.retain(|i| i.0 != n);
                h.show.inner.push((n, new.0, new.1));
                new != old
            }
        };
        let n = n.unwrap_or(Document::ROOT);
        if moved && !h.moved.contains(&n) {
            h.moved.push(n);
        }
    }
    /// `scrollTo(x, y)`, `scrollTo({ top, left })`; con `by` si aggiunge a dov'è.
    pub fn scroll_args(&mut self, n: Option<NodeId>, a: &[Value], by: bool) -> Result<(), Value> {
        let (x, y) = if arg(a, 0).obj().is_some() { (self.get(&a[0], "left")?, self.get(&a[0], "top")?) } else { (arg(a, 0).clone(), arg(a, 1).clone()) };
        let at = self.scroll_of(n.unwrap_or(Document::ROOT));
        let mut to = |v: &Value, at: f64| Ok::<_, Value>(if v.is_undef() { None } else { Some(self.to_num(v)? + if by { at } else { 0.0 }) });
        let (x, y) = (to(&x, at.0)?, to(&y, at.1)?);
        self.scroll_to(n, x, y);
        Ok(())
    }
    /// Porta un elemento dentro la finestra e dentro i riquadri che scorrono; `how`: `start`, `center`, `end`,
    /// `nearest`.
    pub fn scroll_into_view(&mut self, n: NodeId, how: &str) {
        let place = |top: f64, h: f64, room: f64| match how {
            "center" => top - (room - h) / 2.0,
            "end" => top + h - room,
            "nearest" if top >= 0.0 && top + h <= room => 0.0,
            "nearest" if (top < 0.0) == (h <= room) => top,
            "nearest" => top + h - room,
            _ => top,
        };
        self.host.layout();
        let mut up = self.host.doc.parent(n);
        while let Some(p) = up {
            up = self.host.doc.parent(p);
            if self.host.show.page.scrollers.iter().any(|s| s.node == p && (s.axes.0 || s.axes.1)) {
                let (r, b, at) = (self.rect(n), self.rect(p), self.scroll_of(p));
                let x = if r[0] < b[0] || r[0] + r[2] > b[0] + b[2] { r[0] - b[0] } else { 0.0 };
                self.scroll_to(Some(p), Some(at.0 + x), Some(at.1 + place(r[1] - b[1], r[3], b[3])));
            }
        }
        let r = self.rect(n);
        let y = self.host.show.scroll as f64 + place(r[1], r[3], self.host.viewport.1 as f64);
        self.scroll_to(None, None, Some(y));
    }
    /// L'antenato da cui si misurano `offsetLeft` e `offsetTop`.
    pub fn offset_parent(&mut self, n: NodeId) -> Option<NodeId> {
        self.host.layout();
        let h = &self.host;
        let s = h.show.styles.get(n)?;
        if s.display == Display::None || s.position == Position::Fixed || Some(n) == h.body() || Some(n) == h.html() {
            return None;
        }
        let mut at = h.doc.parent(n);
        while let Some(p) = at {
            let q = h.show.styles.get(p)?;
            if q.position != Position::Static || h.is_html(p, "body") || (s.position == Position::Static && ["td", "th", "table"].iter().any(|t| h.is_html(p, t))) {
                return Some(p);
            }
            at = h.doc.parent(p);
        }
        None
    }
    pub fn offset(&mut self, n: NodeId) -> (i32, i32) {
        let p = self.offset_parent(n);
        let h = &self.host;
        let Some(r) = h.bare(n).filter(|_| Some(n) != h.body()) else { return (0, 0) };
        let from = p.and_then(|p| Some((h.bare(p)?, h.show.styles.get(p)?))).filter(|(_, s)| s.position != Position::Static || p != h.body());
        let (x, y) = from.map_or((0.0, 0.0), |(b, s)| (b.x + s.border(3), b.y + s.border(0)));
        let near = |v: f32| if v < 0.0 { (v - 0.5) as i32 } else { (v + 0.5) as i32 };
        (near(r.x - x), near(r.y - y))
    }
    /// Gli elementi sotto un punto della finestra, dal più in alto.
    pub fn hit(&mut self, x: f64, y: f64) -> Vec<NodeId> {
        self.host.layout();
        let h = &self.host;
        let (x, y) = (x as f32, y as f32);
        if !(0.0..=h.viewport.0).contains(&x) || !(0.0..=h.viewport.1).contains(&y) {
            return Vec::new();
        }
        h.doc.toil(h.show.page.hits.len() / 8);
        let mut v = h.show.page.all_at(x, y + h.show.scroll, &h.view());
        v.retain(|n| h.live(*n));
        if v.is_empty() {
            v.extend(h.html());
        }
        v
    }
    /// Misura vera di un'immagine.
    pub fn natural(&mut self, n: NodeId) -> (i32, i32) {
        let pic = self.host.picture(n);
        let size = pic.and_then(|u| self.host.show.images.find(&u).map(|p| p.natural(300.0, 150.0)));
        size.map_or((0, 0), |s| ((s.0 + 0.5) as i32, (s.1 + 0.5) as i32))
    }
}
