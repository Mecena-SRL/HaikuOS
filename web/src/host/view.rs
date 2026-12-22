//! La pagina come si vede: fogli, stili, impaginazione, scorrimento, immagini. Si rifà solo quando qualcosa è
//! cambiato, anche in mezzo a uno script che misura: così le misure sono sempre quelle vere.
use super::*;
use crate::css::cascade::{Origin, StyleEngine, Styles, Stylesheet, Viewport, UA_CSS};
use crate::css::style::{Display, Position};
use crate::image::ImageCache;
use crate::layout::{layout_document, resolve, ApproxMeasure, Input, Item, Page, Rect, TextMeasure, View};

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
    /// Fogli arrivati dalla rete, per elemento: ognuno dopo quelli che importa.
    pub linked: BTreeMap<NodeId, Vec<net::Part>>,
    known: Vec<Known>,
    used: Vec<Rc<Stylesheet>>,
    engine: Option<StyleEngine>,
    pub styles: Styles,
    pub page: Page,
    /// `Host::rev` dell'ultima impaginazione.
    seen: Option<u32>,
    pub scroll: f32,
    pub inner: Vec<(NodeId, f32, f32)>,
}

impl Default for Show {
    fn default() -> Show {
        Show {
            fonts: &ApproxMeasure, images: ImageCache::default(), extra: Vec::new(), faces: String::new(), linked: BTreeMap::new(), known: Vec::new(), used: Vec::new(), engine: None, styles: Styles::default(), page: Page::default(),
            seen: None, scroll: 0.0, inner: Vec::new(),
        }
    }
}

/// Toglie dal documento le caselle di `::before` e `::after`: per chi clicca e misura sono il loro elemento.
fn unmake(doc: &mut Document, st: &mut Styles, page: &mut Page) {
    let mut own: BTreeMap<NodeId, (NodeId, bool)> = BTreeMap::new();
    for (n, up, after) in core::mem::take(&mut st.made) {
        own.extend(doc.descendants(n).into_iter().map(|k| (k, (up, after))));
        doc.detach(n);
    }
    if own.is_empty() {
        return;
    }
    page.hits.iter_mut().for_each(|h| h.node = own.get(&h.node).map_or(h.node, |o| o.0));
    page.boxes.retain(|b| !own.contains_key(&b.0));
    for i in &mut page.items {
        let Item::Layer { spec: Some(l) } = i else { continue };
        if let Some((a, o)) = l.anim.as_mut().and_then(|a| own.get(&a.node).map(|o| (a, o))) {
            a.node = !(o.0 * 2 + o.1 as usize);
        }
    }
    for k in own.into_keys() {
        st.styles[k] = None;
        doc.recycle(k);
    }
}

impl Host {
    pub fn view(&self) -> View<'_> {
        View { scroll: self.show.scroll, inner: &self.show.inner, height: self.viewport.1 }
    }
    /// Rilegge i fogli cambiati; con fogli diversi il motore degli stili riparte.
    fn sheets(&mut self) {
        let Host { doc, show, viewport, .. } = self;
        let mut old = core::mem::take(&mut show.known);
        let mut now: Vec<Known> = Vec::new();
        let mut add = |node: NodeId, text: Rc<str>, media: &str| {
            let i = old.iter().position(|k| k.node == node && k.media == media && (Rc::ptr_eq(&k.text, &text) || k.text == text));
            now.push(match i {
                Some(i) => old.swap_remove(i),
                None => {
                    let sheet = Rc::new(Stylesheet::parse_media(&text, Origin::Author, (!media.is_empty()).then_some(media)));
                    Known { node, text, media: media.into(), sheet }
                }
            });
        };
        show.extra.iter().for_each(|x| add(NodeId::MAX, x.clone(), ""));
        for n in doc.walk(Document::ROOT) {
            let Some(e) = doc.element(n) else { continue };
            let link = e.name == "link";
            if (!link && e.name != "style") || (link && e.attr("disabled").is_some()) || e.attr("type").is_some_and(|t| !t.trim().is_empty() && !t.trim().eq_ignore_ascii_case("text/css")) {
                continue;
            }
            let (media, own) = (e.attr("media").unwrap_or("").trim(), doc.sheets.get(&n));
            for p in show.linked.get(&n).into_iter().flatten().filter(|p| own.is_none() || !p.main) {
                if let Some(t) = &p.text {
                    add(n, t.clone(), if p.media.is_empty() { media } else { &p.media });
                }
            }
            match own {
                Some(t) => add(n, t.as_str().into(), media),
                None if !link => add(n, doc.text_content(n).into(), media),
                None => {}
            }
        }
        if let Some(t) = doc.sheets.get(&Document::ROOT) {
            add(Document::ROOT, t.as_str().into(), "");
        }
        show.known = now;
        let vp = Viewport { width: viewport.0, height: viewport.1 };
        let ua = show.used.first().cloned().unwrap_or_else(|| Rc::new(Stylesheet::parse(UA_CSS, Origin::UserAgent)));
        let all: Vec<Rc<Stylesheet>> = core::iter::once(ua).chain(show.known.iter().map(|k| k.sheet.clone())).collect();
        let same = all.len() == show.used.len() && all.iter().zip(&show.used).all(|(a, b)| Rc::ptr_eq(a, b));
        if !same {
            let text = show.known.iter().map(|k| &*k.text).chain([show.faces.as_str()]);
            show.images.fonts = show.images.fonts.renew(text.flat_map(crate::font::rules).collect());
        }
        if !same || show.engine.as_ref().is_none_or(|e| e.viewport() != vp) {
            let containers = show.engine.take().map_or(BTreeMap::new(), |e| e.containers);
            let mut e = StyleEngine::new(all.clone(), vp);
            e.containers = containers;
            (show.engine, show.used) = (Some(e), all);
        }
    }
    /// Rifà stili e impaginazione, se qualcosa è cambiato da quando si sono fatti.
    pub fn layout(&mut self) -> bool {
        if self.show.seen == Some(self.rev) {
            return false;
        }
        self.show.seen = Some(self.rev);
        self.sheets();
        let (state, base, viewport) = (self.state(), self.base(), self.viewport);
        let Host { doc, show, .. } = self;
        let Show { fonts, images, engine: Some(engine), .. } = show else { return false };
        let mut again = engine.uses_containers();
        loop {
            let mut styles = engine.compute(doc, &state);
            engine.pseudos(doc, &state, &mut styles);
            let mut sizes = BTreeMap::new();
            let mut page = layout_document(Input { doc, styles: &styles, measure: *fonts, base: base.as_ref(), images, viewport }, again.then_some(&mut sizes));
            unmake(doc, &mut styles, &mut page);
            // un `@container` guarda la misura del suo contenitore: nota quella, si rifà una volta
            if again && sizes != engine.containers {
                (engine.containers, again) = (sizes, false);
                continue;
            }
            (show.styles, show.page) = (styles, page);
            self.show.scroll = self.show.scroll.min(self.max_scroll());
            return true;
        }
    }
    /// La prossima richiesta rifà tutto (sono cambiati immagini, finestra, stato).
    pub fn touch(&mut self) {
        self.rev += 1;
    }
    pub fn max_scroll(&self) -> f32 {
        (self.show.page.height - self.viewport.1).max(0.0)
    }
    /// Riquadro di un elemento nel documento, senza scorrimenti né trasformazioni.
    fn bare(&self, n: NodeId) -> Option<Rect> {
        let b = &self.show.page.boxes;
        Some(b[b.binary_search_by_key(&n, |b| b.0).ok()?].1)
    }
    /// L'elemento che fa le veci della finestra.
    fn is_view(&self, n: NodeId) -> bool {
        Some(n) == if self.doc.quirks == crate::dom::QuirksMode::Quirks { self.body() } else { self.html() }
    }
    /// L'indirizzo dell'immagine di un elemento: è la sua chiave fra le immagini.
    pub fn picture(&self, n: NodeId) -> Option<String> {
        let e = self.doc.element(n)?;
        let src = if e.name == "image" { e.attr("href").or_else(|| e.attr("xlink:href")) } else { crate::img_src(e) };
        src.filter(|s| !s.trim().is_empty()).map(|s| resolve(self.base().as_ref(), s))
    }
}

impl Interp {
    /// Riquadro di un elemento nella finestra: x, y, larghezza, altezza.
    pub fn rect(&mut self, n: NodeId) -> [f64; 4] {
        self.host.layout();
        let h = &self.host;
        h.show.page.box_of(n, &h.view()).map_or([0.0; 4], |r| [r.x, r.y - h.show.scroll, r.w, r.h].map(f64::from))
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
        if s.display == Display::Inline {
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
        self.host.bare(n).is_some()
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
        if s.position == Position::Fixed || Some(n) == h.body() || Some(n) == h.html() {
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
        let size = pic.and_then(|u| self.host.show.images.find(&u).map(|p| p.1.natural(300.0, 150.0)));
        size.map_or((0, 0), |s| ((s.0 + 0.5) as i32, (s.1 + 0.5) as i32))
    }
}
