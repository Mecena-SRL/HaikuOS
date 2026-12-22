//! Foto come GNOME (Foto e Loupe): nell'intestazione le viste Foto (per mese), Album (copertine
//! delle cartelle) e Preferiti; un clic apre il visore con frecce, cuore, proprietà (F9), rotazione
//! (Ctrl+R), regolazioni, presentazione (F5) e Canc nel Cestino con «Annulla». Frecce e Invio
//! nella griglia con `ui::focus` (console e PSP senza puntatore).
use crate::app::*;
use crate::apps::fotocat::{self, Cat, CATS};
use crate::fs::{Fs, Id, Kind, MONTHS_LONG};
use crate::geom::*;
use crate::icons::{draw_sym, Sym};
use crate::input::{Key, Mods};
use crate::lang::say;
use crate::paint::{Bitmap, Painter};
use crate::text::Weight;
use crate::ui;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Source {
    Library,
    Albums,
    Favorites,
    Album(Id),
    /// Raccolta automatica (Schermate, Video, Panorami...).
    Cat(Cat),
    /// Un mese (anno × 12 + mese): i «Ricordi» in cima a Foto.
    Month(u32),
    /// Foto nascoste: stanno solo qui, mai in Foto, Ricordi o Cerca.
    Hidden,
}

/// Le tessere dopo `CAT_BASE`: le raccolte e, ultima, Nascoste.
fn tile(id: Id) -> (Source, &'static str, Sym) {
    match CATS.get(id - CAT_BASE) {
        Some(&c) => (Source::Cat(c), c.name(), c.sym()),
        None => (Source::Hidden, "Nascoste", Sym::Eye),
    }
}

/// Le raccolte automatiche stanno tra gli album con numeri che non sono file.
const CAT_BASE: Id = 1 << 30;
/// I Ricordi in cima a Foto: numeri da `MEM_BASE` che indicano `Photos::memos`.
const MEM_BASE: Id = 1 << 29;

/// Filtri del ritocco (`Photos::look`): nome e funzione sul pixel.
const LOOKS: [&str; 4] = ["Originale", "B/N", "Seppia", "Vivido"];

pub struct Photos {
    pub src: Source,
    /// Lato delle miniature (punti).
    pub cell: i32,
    scroll: i32,
    pub open: Option<Id>,
    pub info: bool,
    pub rotate: u8,
    /// Regolazioni -500..=500.
    pub exposure: i32,
    pub saturation: i32,
    pub warmth: i32,
    /// Contrasto -500..=500 e filtro (indice in `LOOKS`).
    pub contrast: i32,
    pub look: u8,
    /// Parole della ricerca: si scrivono direttamente, Esc le toglie.
    pub query: ui::TextField,
    /// Quante ne trova la ricerca.
    trovate: usize,
    /// Ritocchi per foto (rotazione, esposizione, contrasto, saturazione, calore, filtro): restano finché il programma è aperto.
    saved: Vec<(Id, [i32; 6])>,
    now: u32,
    /// Chip delle raccolte, striscia del visore e mesi dei Ricordi.
    chips: Vec<(Rect, Option<Cat>)>,
    strip: Vec<(Id, Rect)>,
    memos: Vec<u32>,
    /// Foto nascoste, e per ogni foto con ritocchi o nascosta il percorso, per ritrovarla dopo la chiusura
    /// (`keep`/`restore`, su una riga): record divisi da «|»: `r;percorso;rot;esp;con;sat;cal;filtro` e `h;percorso`.
    hidden: Vec<Id>,
    names: Vec<(Id, String)>,
    pending: Vec<String>,
    /// Dove è iniziato il dito o il clic, per i gesti nel visore.
    press: Option<(i32, i32)>,
    /// Nascoste aperta con la password in questa visita: si richiude uscendo.
    unlocked: bool,
    pub editing: bool,
    pub slideshow: Option<u32>,
    prev_slide: Option<(Id, u32)>,
    /// Miniature (copertine nella vista Album) in ordine di lettura e quella col fuoco della tastiera.
    cells: Vec<(Id, Rect)>,
    kb: Option<usize>,
    sliders: Vec<(Rect, u8)>,
    drag_slider: Option<u8>,
    content_h: i32,
    view: Rect,
    edited: Option<([i32; 9], Bitmap)>,
    /// La foto aperta è tra i preferiti: il cuore dell'intestazione non vede i file.
    fav: bool,
    /// Proprietà a foglio intero al posto della foto (schermo stretto).
    sheet: bool,
    /// Foto scelte nella griglia, da dove parte Maiusc+clic, i tondi che scelgono, e quella del menu del tasto destro.
    sel: Vec<Id>,
    ancora: Option<Id>,
    tondi: Vec<(Rect, Id)>,
    ctx: Option<Id>,
    /// Foto mandate nel Cestino, volta per volta (Ctrl+Z le rimette), e l'avviso con «Annulla».
    trashed: Vec<Vec<Id>>,
    toast: Option<(String, u32)>,
    toast_r: Rect,
    stat: String,
}

/// Foto e video di una vista, dal più recente.
fn media(fs: &Fs, src: Source, q: &str, now: u32, hide: &[Id]) -> Vec<Id> {
    let m = |k: &Kind| matches!(k, Kind::Image { .. } | Kind::Video { .. });
    let mut v: Vec<Id> = match src {
        Source::Album(d) => fs.children(d).into_iter().filter(|&i| m(&fs.node(i).kind)).collect(),
        Source::Favorites => fs.all_of(fs.home, m).into_iter().filter(|&i| fs.node(i).fav).collect(),
        Source::Cat(c) => fs.all_of(fs.home, m).into_iter().filter(|&i| fotocat::is_in(c, fs, i, now)).collect(),
        Source::Month(k) => fs.all_of(fs.home, m).into_iter().filter(|&i| month_key(fs, i) == k).collect(),
        Source::Hidden => fs.all_of(fs.home, m).into_iter().filter(|i| hide.contains(i)).collect(),
        _ => fs.all_of(fs.home, m),
    };
    if src != Source::Hidden && !hide.is_empty() {
        v.retain(|i| !hide.contains(i));
    }
    if !q.is_empty() {
        v.retain(|&i| fotocat::matches(fs, i, q, now));
    }
    v.sort_by_key(|&i| core::cmp::Reverse(fotocat::taken(fs, i)));
    v
}

fn month_key(fs: &Fs, id: Id) -> u32 {
    let (y, m, _, _, _) = fotocat::taken(fs, id);
    y * 12 + m
}

/// Ritaglio al centro della foto, della misura esatta della cella, con gli angoli tondi: miniature,
/// copertine e Ricordi.
pub(crate) fn crop(cx: &mut Ctx, p: &mut Painter, id: Id, cell: Rect, rad: i32) {
    let (aw, ah) = aspect(cx.fs, id);
    let d = p.dev(cell);
    let (bw, bh) = if aw * d.h > ah * d.w { ((d.h * aw / ah).max(d.w), d.h) } else { (d.w, (d.w * ah / aw).max(d.h)) };
    let b = cx.thumbs.get(cx.fs, id, bw.max(1), bh.max(1));
    let (b0, b1) = (b.w, b.h);
    if (b0, b1) == (d.w, d.h) {
        return p.image(&b.clone(), cell, rad);
    }
    let (ox, oy) = ((b0 - d.w).max(0) / 2, (b1 - d.h).max(0) / 2);
    let mut o = Bitmap::new(d.w.max(1), d.h.max(1), 0);
    for y in 0..o.h.min(b1) {
        let (s0, d0) = (((y + oy) * b0 + ox) as usize, (y * o.w) as usize);
        let n = (o.w.min(b0 - ox)) as usize;
        o.px[d0..d0 + n].copy_from_slice(&b.px[s0..s0 + n]);
    }
    p.image(&o, cell, rad);
}

impl Photos {
    pub fn new(_fs: &Fs) -> Photos {
        Photos {
            src: Source::Library,
            cell: 120,
            scroll: 0,
            open: None,
            info: false,
            rotate: 0,
            exposure: 0,
            saturation: 0,
            warmth: 0,
            contrast: 0,
            look: 0,
            query: ui::TextField { filtri: true, ..Default::default() },
            trovate: 0,
            saved: Vec::new(),
            now: 0,
            chips: Vec::new(),
            strip: Vec::new(),
            memos: Vec::new(),
            hidden: Vec::new(),
            names: Vec::new(),
            pending: Vec::new(),
            press: None,
            unlocked: false,
            editing: false,
            slideshow: None,
            prev_slide: None,
            cells: Vec::new(),
            kb: None,
            sliders: Vec::new(),
            drag_slider: None,
            content_h: 0,
            view: Rect::default(),
            edited: None,
            fav: false,
            sheet: false,
            sel: Vec::new(),
            ancora: None,
            tondi: Vec::new(),
            ctx: None,
            trashed: Vec::new(),
            toast: None,
            toast_r: Rect::default(),
            stat: String::new(),
        }
    }

    pub fn photos(&self, fs: &Fs) -> Vec<Id> {
        media(fs, self.src, &self.query.text, self.now, &self.hidden)
    }

    /// Raccolte automatiche non vuote (numeri da `CAT_BASE`), poi gli album: Immagini e le sue cartelle.
    fn albums(&self, fs: &Fs) -> (Vec<Id>, usize) {
        let mut v: Vec<Id> = (0..CATS.len()).filter(|&k| !media(fs, Source::Cat(CATS[k]), "", self.now, &self.hidden).is_empty()).map(|k| CAT_BASE + k).collect();
        if !media(fs, Source::Hidden, "", self.now, &self.hidden).is_empty() {
            v.push(CAT_BASE + CATS.len());
        }
        let n = v.len();
        v.push(fs.pictures);
        v.extend(fs.children(fs.pictures).into_iter().filter(|&c| fs.node(c).is_dir()));
        (v, n)
    }

    fn step(&mut self, fs: &Fs, d: i32) {
        let list = self.photos(fs);
        if let Some(o) = self.open {
            if let Some(i) = list.iter().position(|&x| x == o) {
                let n = list.len() as i32;
                let ni = ((i as i32 + d) % n + n) % n;
                self.prev_slide = Some((o, 0));
                self.store();
                self.open = Some(list[ni as usize]);
                self.load();
            }
        }
    }

    fn reset_adjust(&mut self) {
        (self.exposure, self.contrast, self.saturation, self.warmth, self.look) = (0, 0, 0, 0, 0);
    }

    /// Ritocchi della foto aperta: si ricordano finché il programma è aperto, «Ripristina» li toglie.
    fn store(&mut self) {
        let Some(o) = self.open else { return };
        self.saved.retain(|s| s.0 != o);
        let r = [self.rotate as i32, self.exposure, self.contrast, self.saturation, self.warmth, self.look as i32];
        if r != [0; 6] {
            self.saved.push((o, r));
        }
    }

    fn load(&mut self) {
        let r = self.open.and_then(|o| self.saved.iter().find(|s| s.0 == o)).map_or([0; 6], |s| s.1);
        (self.rotate, self.exposure, self.contrast, self.saturation, self.warmth, self.look) = (r[0] as u8, r[1], r[2], r[3], r[4], r[5] as u8);
    }

    fn set_adjust(&mut self, k: u8, v: i32) {
        match k {
            1 => self.exposure = v,
            2 => self.saturation = v,
            4 => self.contrast = v,
            _ => self.warmth = v,
        }
    }

    /// Un clic (o Invio) apre la foto, o l'album nella vista Album, come GNOME.
    fn pick(&mut self, cx: &mut Ctx, id: Id) {
        if id >= CAT_BASE {
            let s = tile(id).0;
            if s == Source::Hidden && cx.has_password && !self.unlocked {
                return cx.reqs.push(Req::Unlock(AppKind::Photos));
            }
            self.go(s);
        } else if id >= MEM_BASE {
            let k = self.memos.get(id - MEM_BASE).copied().unwrap_or(0);
            self.go(Source::Month(k));
        } else if self.src == Source::Albums && self.query.text.is_empty() {
            self.go(Source::Album(id));
        } else {
            self.open = Some(id);
            self.load();
            self.prev_slide = None;
            cx.fs.touch_recent(id, cx.now_min);
        }
    }

    fn go(&mut self, s: Source) {
        if self.src == Source::Hidden && s != Source::Hidden {
            self.unlocked = false;
        }
        self.store();
        self.query.set("");
        self.sel.clear();
        (self.src, self.open, self.slideshow, self.scroll) = (s, None, None, 0);
        self.kb = self.kb.map(|_| 0);
    }

    /// Esc: esce dalla presentazione, poi dalle proprietà a foglio intero, dal visore, dall'album.
    fn back(&mut self) -> bool {
        if core::mem::take(&mut self.sheet) {
            (self.info, self.editing) = (false, false);
        } else if self.slideshow.take().is_none() {
            if self.open.is_some() {
                self.store();
                self.open = None;
            } else if !self.sel.is_empty() {
                self.sel.clear();
            } else if !self.query.text.is_empty() {
                self.query.set("");
            } else if matches!(self.src, Source::Month(_)) {
                self.go(Source::Library);
            } else if matches!(self.src, Source::Album(_) | Source::Cat(_) | Source::Hidden) {
                self.go(Source::Albums);
            } else {
                return false;
            }
        }
        true
    }

    /// Le foto su cui agisce un comando: quella aperta, quelle scelte, o quella del menu.
    fn bersagli(&self) -> Vec<Id> {
        match (self.open, self.ctx) {
            (Some(o), _) => vec![o],
            (_, Some(c)) if !self.sel.contains(&c) => vec![c],
            _ => self.sel.clone(),
        }
    }

    /// «il nome» se è una, il conto se sono di più.
    fn quali(fs: &Fs, v: &[Id]) -> String {
        if let [id] = v { format!("«{}»", fs.label(*id)) } else { format!("{} {}", v.len(), say("foto", "photos")) }
    }

    /// Nel visore, tolta la foto aperta si passa alla vicina.
    fn vicina(&mut self, list: &[Id], v: &[Id]) {
        if let Some(id) = self.open {
            let k = list.iter().position(|&x| x == id).unwrap_or(0);
            self.open = list.get(k + 1).or(list.get(k.wrapping_sub(1))).copied().filter(|n| !v.contains(n));
            self.load();
            (self.prev_slide, self.slideshow) = (None, None);
        }
        self.sel.clear();
    }

    /// Canc: le foto vanno nel Cestino e resta l'avviso con «Annulla» (Loupe); Ctrl+Z le rimette.
    fn trash(&mut self, cx: &mut Ctx) {
        let (list, mut v) = (self.photos(cx.fs), self.bersagli());
        let nome = Self::quali(cx.fs, &v);
        v.retain(|&id| cx.fs.trash_it(id).is_ok());
        if v.is_empty() {
            return;
        }
        self.saved.retain(|s| !v.contains(&s.0));
        self.vicina(&list, &v);
        self.toast = Some((format!("{} {}", nome, say("nel Cestino", "moved to Trash")), cx.now_ms));
        self.trashed.push(v);
    }

    fn undo(&mut self, cx: &mut Ctx) {
        if let Some(v) = self.trashed.pop() {
            for &id in &v {
                cx.fs.restore(id);
            }
            self.toast = None;
            // Di una sola si torna a guardarla; di più, tornano scelte.
            if let [id] = v[..] { self.open = Some(id) } else { (self.open, self.sel) = (None, v) }
        }
    }

    /// Le foto della griglia si scelgono; raccolte, album e ricordi si aprono e basta.
    fn si_sceglie(&self, id: Id) -> bool {
        id < MEM_BASE && !(self.src == Source::Albums && self.query.text.is_empty())
    }

    fn scegli(&mut self, id: Id) {
        self.ancora = Some(id);
        match self.sel.iter().position(|&s| s == id) {
            Some(i) => _ = self.sel.remove(i),
            None => self.sel.push(id),
        }
    }

    /// Ritrova le foto dei ritocchi salvati e tiene i percorsi di quelle di oggi (per `keep`).
    fn sync(&mut self, fs: &Fs) {
        for l in core::mem::take(&mut self.pending) {
            let mut w = l.split(';');
            let (kind, Some(path)) = (w.next(), w.next()) else { continue };
            let Some(id) = fs.resolve(fs.home, path) else { continue };
            let v: Vec<i32> = w.filter_map(|x| x.parse().ok()).collect();
            match (kind, v.len()) {
                (Some("r"), 6) => self.saved.push((id, [v[0], v[1], v[2], v[3], v[4], v[5]])),
                (Some("h"), 0) => self.hidden.push(id),
                _ => {}
            }
        }
        self.store();
        let ids: Vec<Id> = self.saved.iter().map(|s| s.0).chain(self.hidden.iter().copied()).collect();
        self.names.retain(|n| ids.contains(&n.0));
        for id in ids {
            if fs.exists(id) && !self.names.iter().any(|n| n.0 == id) {
                self.names.push((id, fs.path(id)));
            }
        }
    }

    /// Nascondi (o, in Nascoste, mostra di nuovo): la foto esce dalla vista e si passa alla seguente.
    fn hide(&mut self, cx: &mut Ctx) {
        let (list, v) = (self.photos(cx.fs), self.bersagli());
        if v.is_empty() {
            return;
        }
        let msg = if self.src == Source::Hidden {
            self.hidden.retain(|h| !v.contains(h));
            "di nuovo in Foto"
        } else {
            self.hidden.extend(&v);
            "in Album › Nascoste"
        };
        self.toast = Some((format!("{} {}", Self::quali(cx.fs, &v), msg), cx.now_ms));
        self.store();
        self.vicina(&list, &v);
    }

    fn slides(&mut self, cx: &mut Ctx) {
        if self.slideshow.take().is_none() {
            self.open = self.open.or_else(|| self.photos(cx.fs).first().copied());
            self.slideshow = Some(cx.now_ms);
        }
    }

    /// Foto regolata (cache dell'ultima variante).
    fn adjusted(&mut self, cx: &mut Ctx, id: Id, w: i32, h: i32) -> Bitmap {
        let key = [id as i32, self.exposure, self.contrast, self.saturation, self.warmth, self.rotate as i32, self.look as i32, w, h];
        if let Some(e) = &self.edited {
            if e.0 == key {
                return e.1.clone();
            }
        }
        let (sw, sh) = if self.rotate % 2 == 1 { (h, w) } else { (w, h) };
        let src = cx.thumbs.get(cx.fs, id, sw, sh).clone();
        let mut b = if self.rotate == 0 { src } else { rotate(&src, self.rotate) };
        if key[1..5] != [0; 4] || self.look != 0 {
            for p in b.px.iter_mut() {
                *p = adjust_ex(*p, self.exposure, self.contrast, self.saturation, self.warmth, self.look);
            }
        }
        self.edited = Some((key, b.clone()));
        b
    }

    /// In cima i filtri (chip), poi i Ricordi; sotto le foto a righe che tengono le proporzioni,
    /// divise per mese. Nella vista Album: Raccolte automatiche e album con copertina.
    fn draw_grid(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        self.now = cx.now_min;
        self.chips.clear();
        let head = r.h >= 300 && r.w >= 700 && self.src != Source::Albums;
        let top = if head { 40 } else { 0 };
        if head {
            let mut x = r.x + 16;
            let on = |s: Source| self.src == s;
            let mut chips: Vec<(String, Option<Cat>)> = vec![(String::from(say("Tutte", "All")), None)];
            chips.extend(CATS.iter().filter(|&&c| !media(cx.fs, Source::Cat(c), "", self.now, &self.hidden).is_empty()).map(|&c| (String::from(c.name()), Some(c))));
            for (name, c) in chips {
                let w = p.text_w(th.fs_small, &name) + 22;
                let cr = Rect::new(x, r.y + 10, w, 26);
                let sel = match c {
                    None => self.src == Source::Library,
                    Some(c) => on(Source::Cat(c)),
                };
                p.rrect(cr, 13, if sel { th.accent } else { th.sel_soft });
                p.text_center(cr, th.fs_small, &name, if sel { rgb(0xFFFFFF) } else { th.text }, Weight::Regular);
                self.chips.push((cr, c));
                x += w + 6;
            }
        }
        let r = Rect::new(r.x, r.y + top, r.w, r.h - top);
        self.view = r;
        let albums = self.src == Source::Albums && self.query.text.is_empty();
        let (list, ncats) = if albums { self.albums(cx.fs) } else { (self.photos(cx.fs), 0) };
        self.stat = if albums {
            format!("{} {} · {} {}", ncats, say("raccolte", "collections"), list.len() - ncats, say("album", "albums"))
        } else {
            let v = list.iter().filter(|&&i| matches!(cx.fs.node(i).kind, Kind::Video { .. })).count();
            format!("{} {}{}", list.len() - v, say("foto", "photos"), if v > 0 { format!(" · {} video", v) } else { String::new() })
        };
        let old = p.clip_to(r);
        self.cells.clear();
        self.tondi.clear();
        self.sel.retain(|s| list.contains(s));
        let pad = if albums { 16 } else { 14 };
        let mut y = r.y + 4 - self.scroll;
        let mut idx = 0usize;
        if albums {
            let (gap, want) = (16, (self.cell * 3 / 2).min(r.w / 4));
            let cols = ((r.w - 2 * pad + gap) / (want + gap)).max(1);
            let cw = (r.w - 2 * pad - (cols - 1) * gap) / cols;
            let below = th.fs * 5 / 2 + th.fs_small + 4;
            let (mut col, mut section) = (0, u32::MAX);
            for (k, &id) in list.iter().enumerate() {
                let key = (k >= ncats) as u32;
                if key != section {
                    if col != 0 {
                        (y, col) = (y + cw + gap + below, 0);
                    }
                    p.title_fit(r.x + pad + 2, y + 6, th.fs_title, if key == 0 { "Raccolte" } else { say("Album", "Albums") }, th.text, r.w - 2 * pad);
                    (y, section) = (y + th.fs_title * 5 / 4 + 18, key);
                }
                let cell = Rect::new(r.x + pad + col * (cw + gap), y, cw, cw);
                if cell.b() + below > r.y && cell.y < r.b() {
                    let (v, name) = if id >= CAT_BASE {
                        (media(cx.fs, tile(id).0, "", self.now, &self.hidden), String::from(tile(id).1))
                    } else {
                        (media(cx.fs, Source::Album(id), "", self.now, &self.hidden), cx.fs.display_name(id))
                    };
                    let locked = id >= CAT_BASE && tile(id).0 == Source::Hidden && cx.has_password && !self.unlocked;
                    match v.first() {
                        _ if locked => {
                            p.rrect(cell, 10, th.sel_soft);
                            draw_sym(p, cx.icons, Sym::Lock, cell.centered(cw / 4, cw / 4), th.text3);
                        }
                        Some(&c) => crop(cx, p, c, cell, 10),
                        None => {
                            p.rrect(cell, 10, th.sel_soft);
                            draw_sym(p, cx.icons, Sym::Folder, cell.centered(cw / 3, cw / 3), th.text3);
                        }
                    }
                    if id >= CAT_BASE {
                        p.circle(cell.x + 22, cell.y + 22, 14, rgba(0, 120));
                        draw_sym(p, cx.icons, tile(id).2, Rect::new(cell.x + 14, cell.y + 14, 16, 16), rgb(0xFFFFFF));
                    }
                    p.text_fit(cell.x, cell.b() + 8, th.fs, &name, th.text, cw, Weight::Regular);
                    p.text(cell.x, cell.b() + 10 + th.fs * 5 / 4, th.fs_small, &if locked { String::from(say("Chiusa con la password", "Locked with your password")) } else { format!("{} {}", v.len(), if id == CAT_BASE + 1 { "video" } else { say("foto", "photos") }) }, th.text2);
                    if self.kb == Some(k) {
                        p.stroke(cell.inset(-3), 12, 2, th.accent);
                    }
                }
                self.cells.push((id, cell));
                col += 1;
                if col == cols {
                    (y, col) = (y + cw + gap + below, 0);
                }
            }
            if col != 0 {
                y += cw + gap + below;
            }
        } else {
            let avail = r.w - 2 * pad;
            // I Ricordi: i mesi con più foto, come carte con copertina e titolo (solo nella vista Foto).
            self.memos.clear();
            if self.src == Source::Library && self.query.text.is_empty() && r.w >= 640 && r.h >= 360 {
                let mut months: Vec<(u32, usize)> = Vec::new();
                for &i in &list {
                    let k = month_key(cx.fs, i);
                    match months.iter_mut().find(|m| m.0 == k) {
                        Some(m) => m.1 += 1,
                        None => months.push((k, 1)),
                    }
                }
                months.retain(|m| m.1 >= 3);
                months.truncate(4);
                self.memos = months.iter().map(|m| m.0).collect();
                if !self.memos.is_empty() {
                    p.title_fit(r.x + pad + 2, y + 6, th.fs_title, "Ricordi", th.text, avail);
                    y += th.fs_title * 5 / 4 + 18;
                    let n = self.memos.len() as i32;
                    let (gap, ch) = (12, 150);
                    let cw = ((avail - (n - 1) * gap) / n).min(300);
                    for (m, &k) in self.memos.clone().iter().enumerate() {
                        let cell = Rect::new(r.x + pad + m as i32 * (cw + gap), y, cw, ch);
                        let v: Vec<Id> = list.iter().copied().filter(|&i| month_key(cx.fs, i) == k).collect();
                        if cell.b() > r.y && cell.y < r.b() {
                            let cover = v.iter().copied().find(|&i| cx.fs.node(i).fav).unwrap_or(v[0]);
                            crop(cx, p, cover, cell, 12);
                            p.rrect_grad(Rect::new(cell.x, cell.y + ch / 3, cw, ch - ch / 3), 12, rgba(0, 0), rgba(0, 190));
                            p.text_fit(cell.x + 12, cell.b() - th.fs_title * 5 / 4 - th.fs_small - 14, th.fs_title, &format!("{} {}", MONTHS_LONG[(k % 12) as usize], k / 12), rgb(0xFFFFFF), cw - 24, Weight::Bold);
                            p.text(cell.x + 12, cell.b() - th.fs_small - 10, th.fs_small, &format!("{} {}", v.len(), say("foto", "photos")), rgba(0xFFFFFF, 220));
                            if self.kb == Some(idx) {
                                p.stroke(cell.inset(-3), 14, 2, th.accent);
                            }
                        }
                        self.cells.push((MEM_BASE + m, cell));
                        idx += 1;
                    }
                    y += ch + 14;
                }
            }
            let (gap, rowh) = (4, (self.cell * 5 / 4).min(r.w / 5));
            let ar = |cx: &Ctx, id: Id| {
                let (w, h) = aspect(cx.fs, id);
                (w * 1000 / h.max(1)).clamp(560, 2200)
            };
            let mut i = 0;
            while i < list.len() {
                let key = month_key(cx.fs, list[i]);
                let mut j = i;
                while j < list.len() && month_key(cx.fs, list[j]) == key {
                    j += 1;
                }
                let title = format!("{} {}", MONTHS_LONG[(key % 12) as usize], key / 12);
                let tw = p.title_fit(r.x + pad + 2, y + 6, th.fs_title, &title, th.text, avail);
                p.text(r.x + pad + 2 + tw + 12, y + 6 + th.fs_title - th.fs_small, th.fs_small, &format!("{}", j - i), th.text3);
                y += th.fs_title * 5 / 4 + 16;
                let mut a = i;
                while a < j {
                    let (mut b, mut sum) = (a, 0);
                    loop {
                        sum += ar(cx, list[b]);
                        b += 1;
                        if b == j || sum * rowh / 1000 + (b - a - 1) as i32 * gap >= avail {
                            break;
                        }
                    }
                    let n = (b - a) as i32;
                    let full = sum * rowh / 1000 + (n - 1) * gap >= avail;
                    let h = if full { (avail - (n - 1) * gap) * 1000 / sum } else { rowh };
                    let mut x = r.x + pad;
                    for q in a..b {
                        let id = list[q];
                        let w = if full && q + 1 == b { r.x + pad + avail - x } else { ar(cx, id) * h / 1000 };
                        let cell = Rect::new(x, y, w, h);
                        if cell.b() > r.y && cell.y < r.b() {
                            crop(cx, p, id, cell, 6);
                            let nd = cx.fs.node(id);
                            if nd.fav {
                                draw_sym(p, cx.icons, Sym::HeartFull, Rect::new(cell.x + 7, cell.b() - 21, 14, 14), rgb(0xFFFFFF));
                            }
                            if let Kind::Video { secs, .. } = nd.kind {
                                let s = format!("{}:{:02}", secs / 60, secs % 60);
                                let sw = p.text_w(th.fs_small, &s);
                                p.rrect(Rect::new(cell.r() - sw - 16, cell.b() - th.fs_small - 14, sw + 10, th.fs_small + 8), 7, rgba(0, 120));
                                p.text(cell.r() - sw - 11, cell.b() - th.fs_small - 10, th.fs_small, &s, rgb(0xFFFFFF));
                            }
                            let scelta = self.sel.contains(&id);
                            if scelta {
                                p.stroke(cell, 6, 2, th.accent);
                                p.stroke(cell.inset(2), 4, 2, th.window);
                            } else if self.kb == Some(idx) {
                                p.stroke(cell.inset(-3), 8, 2, th.accent);
                            }
                            // Il tondo che sceglie: sulla foto sotto il puntatore, e su tutte mentre si sceglie.
                            if p.tocco(cell) > 0 || !self.sel.is_empty() {
                                let q = Rect::new(cell.r() - 28, cell.y + 6, 22, 22);
                                p.circle(q.cx(), q.cy(), 11, if scelta { th.accent } else { rgba(0, 90) });
                                p.ring(q.cx(), q.cy(), 11, 2, rgb(0xFFFFFF));
                                if scelta {
                                    draw_sym(p, cx.icons, Sym::Check, q.inset(5), th.on(th.accent));
                                }
                                self.tondi.push((q.inset(-4), id));
                            }
                        }
                        self.cells.push((id, cell));
                        idx += 1;
                        x += w + gap;
                    }
                    y += h + gap;
                    a = b;
                }
                y += 10;
                i = j;
            }
        }
        self.content_h = y + self.scroll - r.y + pad + if self.sel.is_empty() { 0 } else { ui::scelti_h(&th) };
        if list.is_empty() {
            let (s, t) = match (self.query.text.is_empty(), self.src) {
                (false, _) => (Sym::Search, "Nessun risultato"),
                (_, Source::Favorites) => (Sym::Heart, "Nessun preferito"),
                _ => (Sym::Photo, "Nessuna foto"),
            };
            draw_sym(p, cx.icons, s, r.centered(56, 56).offset(0, -30), th.text3);
            p.text_center(Rect::new(r.x, r.cy() + 10, r.w, th.fs_title * 2), th.fs_title, t, th.text2, Weight::Regular);
        }
        ui::scrollbar(p, r.inset(2), self.content_h, r.h, self.scroll, &th);
        p.restore(old);
    }

    fn draw_viewer(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, id: Id) {
        let th = *cx.th;
        // Il palco è sempre scuro, come in una camera oscura: la foto è l'unica luce.
        p.fill(r, rgb(0x0F1115));
        let list = self.photos(cx.fs);
        self.stat = format!("{} / {}", list.iter().position(|&x| x == id).map_or(0, |k| k + 1), list.len());
        // Poco spazio (PSP, telefono): un foglio alla volta, le proprietà al posto della foto.
        self.sheet = (self.info || self.editing) && r.w <= 560;
        let (main, side) = match (self.info || self.editing, self.sheet) {
            (false, _) => (r, Rect::default()),
            (true, false) => r.split_left(r.w - 260),
            (true, true) => {
                self.sliders.clear();
                return self.side_panel(cx, p, r, id);
            }
        };
        self.view = main;
        let (mut aw, mut ah) = aspect(cx.fs, id);
        if self.rotate % 2 == 1 {
            core::mem::swap(&mut aw, &mut ah);
        }
        // Nome e data in alto, striscia delle foto vicine in basso (solo se c'è spazio).
        let strip_h = if list.len() > 1 && main.h >= 420 { 76 } else { 0 };
        let cap = if main.h >= 300 { 30 } else { 0 };
        let area = Rect::new(main.x + 20, main.y + 14 + cap, main.w - 40, main.h - 28 - cap - strip_h);
        if cap > 0 {
            let n = cx.fs.node(id);
            let (yy, m, dd, _, _) = crate::apps::fotocat::taken(cx.fs, id);
            p.text_fit(main.x + 22, main.y + 14, th.fs, &n.name, rgb(0xFFFFFF), main.w / 2, Weight::Regular);
            let d = format!("{} {} {}", dd, MONTHS_LONG[m as usize], yy);
            let dw = p.text_w(th.fs_small, &d);
            p.text(main.r() - dw - 22, main.y + 16, th.fs_small, &d, rgba(0xFFFFFF, 170));
        }
        self.strip.clear();
        if strip_h > 0 {
            let (t, gap) = (56, 6);
            let n = ((main.w - 40) / (t + gap)).clamp(1, list.len() as i32);
            let cur = list.iter().position(|&x| x == id).unwrap_or(0) as i32;
            let first = (cur - n / 2).clamp(0, list.len() as i32 - n);
            let x0 = main.x + (main.w - n * (t + gap) + gap) / 2;
            for q in 0..n {
                let it = list[(first + q) as usize];
                let c = Rect::new(x0 + q * (t + gap), main.b() - strip_h + 10, t, t);
                let old = p.opacity;
                if it != id {
                    p.opacity = 150;
                }
                crop(cx, p, it, c, 6);
                p.opacity = old;
                if it == id {
                    p.stroke(c.inset(-2), 8, 2, rgb(0xFFFFFF));
                }
                self.strip.push((it, c));
            }
        }
        let k = (area.w * 1024 / aw.max(1)).min(area.h * 1024 / ah.max(1));
        let (w, h) = (aw * k / 1024, ah * k / 1024);
        let ir = Rect::new(area.x + (area.w - w) / 2, area.y + (area.h - h) / 2, w, h);
        let d = p.dev(ir);
        // Dissolvenza della presentazione.
        if let Some((prev, t)) = self.prev_slide {
            if t < 1024 && cx.fs.exists(prev) {
                let b = cx.thumbs.get(cx.fs, prev, d.w, d.h).clone();
                p.image(&b, ir, 0);
            }
        }
        let b = self.adjusted(cx, id, d.w.max(1), d.h.max(1));
        let old = p.opacity;
        if let Some((_, t)) = self.prev_slide {
            p.opacity = (t.min(1024) * 255 / 1024).max(1);
        }
        p.image(&b, ir, 0);
        p.opacity = old;
        if list.len() > 1 {
            for (s, x) in [(Sym::Back, main.x + 14), (Sym::Forward, main.r() - 46)] {
                let br = Rect::new(x, main.cy() - 16, 32, 32);
                p.circle(br.cx(), br.cy(), 16, rgba(0, 90));
                draw_sym(p, cx.icons, s, br.inset(9), rgb(0xFFFFFF));
            }
        }
        if self.slideshow.is_some() {
            p.text_center(Rect::new(main.x, main.b() - 30 - strip_h, main.w, 24), th.fs_small, "Presentazione — Esc per uscire", rgba(0xFFFFFF, 200), Weight::Regular);
        }
        self.sliders.clear();
        if !side.is_empty() {
            self.side_panel(cx, p, side, id);
        }
    }

    /// Pannello a destra: le Proprietà come in Loupe (etichetta piccola sopra il valore, tutti i dati del file e le
    /// Raccolte) oppure il piccolo editor: filtri, esposizione, contrasto, saturazione, calore.
    fn side_panel(&mut self, cx: &mut Ctx, p: &mut Painter, side: Rect, id: Id) {
        let th = *cx.th;
        p.fill(side, th.window);
        p.fill(Rect::new(side.x, side.y, 1, side.h), th.sep);
        let (x, w) = (side.x + 16, side.w - 32);
        let mut y = side.y + 14;
        if !(self.sheet && self.editing) {
            p.text_fit(x, y, th.fs, &cx.fs.node(id).name, th.text, w, Weight::Bold);
            y += th.fs * 2;
        }
        if self.editing {
            // Foglio intero (PSP, telefono): etichetta e cursore sulla stessa riga per stare in una schermata.
            let (ch, sw) = if self.sheet { (24, w / 3) } else { (26, 0) };
            let cw = (w - 3 * 4) / 4;
            for (i, l) in LOOKS.iter().enumerate() {
                let c = Rect::new(x + i as i32 * (cw + 4), y, cw, ch);
                p.rrect(c, 6, if self.look as usize == i { th.accent } else { th.sel_soft });
                p.text_center(c, th.fs_small, l, if self.look as usize == i { rgb(0xFFFFFF) } else { th.text }, Weight::Regular);
                self.sliders.push((c, 10 + i as u8));
            }
            y += ch + if self.sheet { 8 } else { 14 };
            for (k, label, v) in [(1u8, "Esposizione", self.exposure), (4, "Contrasto", self.contrast), (2, "Saturazione", self.saturation), (3, "Calore", self.warmth)] {
                p.text(x, y, th.fs_small, label, th.text);
                let sr = if sw > 0 { Rect::new(x + sw, y - 3, w - sw, 20) } else { Rect::new(x + 4, y + th.fs + 4, w - 8, 20) };
                ui::slider(p, sr, (v + 500).clamp(0, 1000), &th);
                self.sliders.push((sr, k));
                y += if sw > 0 { 24 } else { th.fs + 34 };
            }
            let (a, b) = (Rect::new(x, y, w / 2 - 3, 28), Rect::new(x + w / 2 + 3, y, w / 2 - 3, 28));
            ui::button(p, a, "Ripristina", false, &th);
            ui::button(p, b, "Fatto", true, &th);
            self.sliders.push((a, 9));
            self.sliders.push((b, 7));
            return;
        }
        // Etichetta sopra il valore; sul foglio intero (PSP) a fianco, per stare in una schermata.
        let (dx, dy) = if self.sheet { (w / 3, 0) } else { (0, th.fs_small * 5 / 4 + 2) };
        for (l, v) in fotocat::details(cx.fs, id, cx.now_min) {
            if y + th.fs * 2 > side.b() - 40 {
                break;
            }
            p.text(x, y + 2 * (dx > 0) as i32, th.fs_small, l, th.text3);
            p.text_fit(x + dx, y + dy, th.fs, &v, th.text, w - dx, Weight::Regular);
            y += dy + th.fs * 5 / 4 + if self.sheet { 4 } else { 8 };
        }
        let br = Rect::new(x, side.b() - 40, w, 28);
        ui::button(p, br, "Regola", false, &th);
        self.sliders.push((br, 8));
    }

    /// Le tre viste di GNOME Foto: nell'intestazione (in fondo sul telefono) e nel menu Vai.
    fn views(&self) -> Vec<MenuItem> {
        let s = self.src;
        vec![
            MenuItem::new("Foto", "Alt 1", 430).sym(Sym::Photo).on(matches!(s, Source::Library | Source::Cat(_) | Source::Month(_))),
            MenuItem::new(say("Album", "Albums"), "Alt 2", 431).sym(Sym::Folder).on(matches!(s, Source::Albums | Source::Album(_) | Source::Hidden)),
            MenuItem::new("Preferiti", "Alt 3", 432).sym(Sym::Heart).on(s == Source::Favorites),
        ]
    }

    /// Comandi della foto aperta: ☰ › Immagine e tasto destro nel visore.
    fn image_menu(&self) -> Vec<MenuItem> {
        let v = self.open.is_some();
        vec![
            MenuItem::new("Ruota a destra", "Ctrl R", 400).sym(Sym::Rotate).enabled(v),
            MenuItem::new("Ruota a sinistra", "Ctrl Maiusc R", 404).enabled(v),
            MenuItem::new("Preferito", ".", 401).sym(Sym::Heart).on(self.fav).enabled(v),
            MenuItem::new("Regola", "", 402).sym(Sym::Sliders).on(self.editing).enabled(v),
            MenuItem::new("Proprietà", "F9", 412).sym(Sym::Info).on(self.info).enabled(v),
            MenuItem::new("Cerca i volti", "", 409).sym(Sym::User),
            MenuItem::new("Manda a…", "", 408).sym(Sym::Share).enabled(v),
            MenuItem::new("Presentazione", "F5", 403).sym(Sym::Slideshow).on(self.slideshow.is_some()),
            MenuItem::new(if self.src == Source::Hidden { "Mostra di nuovo" } else { "Nascondi" }, "", 407).sym(Sym::Eye).enabled(v),
            MenuItem::sep(),
            MenuItem::new("Sposta nel Cestino", "Canc", 405).sym(Sym::Trash).enabled(v),
        ]
    }

    /// Per i test: apre una foto nel visore.
    pub fn show(&mut self, id: Id) {
        self.open = Some(id);
        self.load();
    }
}

pub fn rotate(b: &Bitmap, q: u8) -> Bitmap {
    let (w, h) = (b.w, b.h);
    let (nw, nh) = if q % 2 == 1 { (h, w) } else { (w, h) };
    let mut o = Bitmap::new(nw, nh, 0);
    let px = &mut o.px[..];
    for y in 0..h {
        for x in 0..w {
            let (nx, ny) = match q % 4 {
                1 => (h - 1 - y, x),
                2 => (w - 1 - x, h - 1 - y),
                3 => (y, w - 1 - x),
                _ => (x, y),
            };
            px[(ny * nw + nx) as usize] = b.px[(y * w + x) as usize];
        }
    }
    o
}

/// Regolazione di un pixel: esposizione, saturazione e calore in -500..=500.
pub fn adjust(p: u32, exp: i32, sat: i32, warm: i32) -> u32 {
    adjust_ex(p, exp, 0, sat, warm, 0)
}

/// Come `adjust` con contrasto (-500..=500 attorno al grigio medio) e filtro (`LOOKS`: 1 bianco e nero,
/// 2 seppia, 3 vivido). Solo interi: il kernel non ha la virgola mobile veloce.
pub fn adjust_ex(p: u32, exp: i32, con: i32, sat: i32, warm: i32, look: u8) -> u32 {
    let (mut r, mut g, mut b) = (((p >> 16) & 255) as i32, ((p >> 8) & 255) as i32, (p & 255) as i32);
    let (mut sat, mut warm) = (sat, warm);
    match look {
        1 => sat = -1000,
        2 => (sat, warm) = (-1000, warm + 330),
        3 => sat += 350,
        _ => {}
    }
    if con != 0 {
        let k = 1000 + con;
        (r, g, b) = ((128 + (r - 128) * k / 1000).clamp(0, 255), (128 + (g - 128) * k / 1000).clamp(0, 255), (128 + (b - 128) * k / 1000).clamp(0, 255));
    }
    let k = 1000 + exp;
    r = r * k / 1000;
    g = g * k / 1000;
    b = b * k / 1000;
    let l = (r * 54 + g * 183 + b * 19) >> 8;
    let s = 1000 + sat;
    r = l + (r - l) * s / 1000;
    g = l + (g - l) * s / 1000;
    b = l + (b - l) * s / 1000;
    r += warm / 12;
    b -= warm / 12;
    0xFF00_0000 | ((r.clamp(0, 255) as u32) << 16) | ((g.clamp(0, 255) as u32) << 8) | b.clamp(0, 255) as u32
}

impl App for Photos {
    fn kind(&self) -> AppKind {
        AppKind::Photos
    }
    fn title(&self, fs: &Fs) -> String {
        match (self.open, self.src) {
            (Some(id), _) if fs.exists(id) => fs.node(id).name.clone(),
            (_, Source::Album(d)) => fs.display_name(d),
            (_, Source::Albums) => say("Album", "Albums").into(),
            (_, Source::Favorites) => "Preferiti".into(),
            (_, Source::Cat(c)) => c.name().into(),
            (_, Source::Hidden) => "Nascoste".into(),
            (_, Source::Month(k)) => format!("{} {}", MONTHS_LONG[(k % 12) as usize], k / 12),
            _ => "Foto".into(),
        }
    }
    fn size(&self) -> (i32, i32) {
        (980, 620)
    }
    fn scelti(&self) -> Option<Scelti> {
        if self.open.is_some() || self.sel.is_empty() {
            return None;
        }
        let v = |n, k, id, s| MenuItem::new(n, k, id).sym(s);
        let nasc = if self.src == Source::Hidden { "Mostra di nuovo" } else { "Nascondi" };
        let conto = format!("{} {}", self.sel.len(), if self.sel.len() == 1 { say("scelta", "selected") } else { say("scelte", "selected") });
        Some(Scelti { area: self.view, conto, verbi: vec![v("Preferito", ".", 401, Sym::Heart), v(nasc, "", 407, Sym::Eye), v("Sposta nel Cestino", "Canc", 405, Sym::Trash)], lascia: 442 })
    }
    fn cerca(&self) -> Option<(ui::TextField, String)> {
        let stato = match self.trovate {
            _ if self.query.text.is_empty() => String::new(),
            0 => say("Nessun risultato", "No results").into(),
            n => format!("{n} {}", say(if n == 1 { "trovata" } else { "trovate" }, "found")),
        };
        self.open.is_none().then(|| (self.query.clone(), stato))
    }
    fn cerca_mut(&mut self) -> Option<&mut ui::TextField> {
        self.open.is_none().then_some(&mut self.query)
    }
    fn cerca_key(&mut self, cx: &mut Ctx, k: Key, m: Mods) {
        if k == Key::Esc {
            self.query.set("");
        } else {
            self.query.key(k, m);
        }
        (self.scroll, self.kb) = (0, None);
        self.trovate = self.photos(cx.fs).len();
    }
    fn filtri(&self, fs: &Fs) -> Vec<Filtro> {
        let testa = self.query.text.len() - haiku_testo::filtri(&self.query.text).1.len();
        let v = media(fs, self.src, &self.query.text[..testa], self.now, &self.hidden);
        // I mesi e i luoghi che ci sono, i più pieni prima.
        let mut p: Vec<Filtro> = Vec::new();
        for (n, sym) in v.iter().flat_map(|&i| [Some((fotocat::mese(fs, i), Sym::Clock)), fotocat::dove(fs, i).map(|d| (d, Sym::Globo))]).flatten() {
            match p.iter_mut().find(|f| f.parola == n) {
                Some(f) => f.conto += 1,
                None => p.push(Filtro { parola: n, sym: Some(sym), conto: 1 }),
            }
        }
        p.sort_by_key(|f| core::cmp::Reverse(f.conto));
        fotocat::FILTRI.iter().map(|&(f, s)| Filtro::new(f, s, v.iter().filter(|&&i| fotocat::passa(fs, i, f, self.now)).count())).chain(p.into_iter().take(12)).collect()
    }
    fn head(&self) -> Vec<MenuItem> {
        if self.open.is_none() {
            return self.views();
        }
        vec![
            MenuItem::new("Indietro", "Esc", 440).sym(Sym::Back),
            MenuItem::new("Preferito", ".", 401).sym(if self.fav { Sym::HeartFull } else { Sym::Heart }).on(self.fav),
            MenuItem::new("Proprietà", "F9", 412).sym(Sym::Info).on(self.info),
        ]
    }
    fn status(&self) -> Option<&str> {
        Some(&self.stat)
    }
    fn go(&mut self, to: &str) {
        if to == "sblocca" {
            self.unlocked = true;
            Photos::go(self, Source::Hidden);
        }
    }
    fn restore(&mut self, saved: &str) {
        self.pending = saved.split('|').map(String::from).collect();
    }
    /// Una foto data con «Apri con»: si apre nel visore.
    fn give(&mut self, f: Id) -> bool {
        self.open = Some(f);
        self.load();
        true
    }
    fn keep(&self) -> Option<String> {
        let path = |id: Id| self.names.iter().find(|n| n.0 == id).map(|n| n.1.as_str());
        let mut o = String::new();
        for (id, r) in &self.saved {
            if let Some(p) = path(*id) {
                o += &format!("|r;{};{};{};{};{};{};{}", p, r[0], r[1], r[2], r[3], r[4], r[5]);
            }
        }
        for &id in &self.hidden {
            if let Some(p) = path(id) {
                o += &format!("|h;{}", p);
            }
        }
        (!o.is_empty()).then(|| o[1..].into())
    }

    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        self.sync(cx.fs);
        let open = self.open.filter(|&i| cx.fs.exists(i) && cx.fs.node(i).parent != cx.fs.trash);
        self.fav = open.is_some_and(|i| cx.fs.node(i).fav);
        match open {
            Some(id) => self.draw_viewer(cx, p, r, id),
            None => {
                self.open = None;
                self.draw_grid(cx, p, r);
            }
        }
        self.toast_r = Rect::default();
        if let Some((t, _)) = &self.toast {
            self.toast_r = ui::biglietto(p, r, t, true, &th);
        }
    }

    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, _clicks: u8, m: Mods) {
        self.kb = None;
        self.ctx = None;
        self.press = Some((x, y));
        if self.toast_r.contains(x, y) {
            return self.undo(cx);
        }
        if self.open.is_none() {
            if let Some(&(_, c)) = self.chips.iter().find(|(r, _)| r.contains(x, y)) {
                return self.go(c.map_or(Source::Library, Source::Cat));
            }
            if let Some(&(_, id)) = self.tondi.iter().find(|(r, _)| r.contains(x, y)) {
                return self.scegli(id);
            }
            if let Some(&(id, _)) = self.cells.iter().find(|(_, r)| r.contains(x, y)) {
                let k = |id: Id| self.cells.iter().position(|c| c.0 == id);
                match (k(id), self.ancora.and_then(k)) {
                    _ if !self.si_sceglie(id) => self.pick(cx, id),
                    (Some(b), Some(a)) if m.shift => self.sel = self.cells[a.min(b)..=a.max(b)].iter().map(|c| c.0).collect(),
                    // Mentre si sceglie, un clic aggiunge o toglie.
                    _ if m.cmd() || m.shift || !self.sel.is_empty() => self.scegli(id),
                    _ => self.pick(cx, id),
                }
            }
            return;
        }
        match self.sliders.iter().find(|(r, _)| r.inset(-4).contains(x, y)) {
            Some(&(_, 8)) => (self.editing, self.info) = (true, false),
            Some(&(_, 7)) => (self.editing, self.sheet) = (false, false),
            Some(&(_, 9)) => {
                self.reset_adjust();
                self.rotate = 0;
            }
            Some(&(_, k @ 10..=13)) => self.look = k - 10,
            Some(&(_, k)) => {
                self.drag_slider = Some(k);
                self.drag(cx, x, y);
            }
            None if self.sheet => {}
            None if self.strip.iter().any(|(_, r)| r.contains(x, y)) => {
                let hit = self.strip.iter().find(|(_, r)| r.contains(x, y)).map(|s| s.0);
                if let (Some(id), true) = (hit, self.open != hit) {
                    self.store();
                    self.open = Some(id);
                    self.load();
                    self.prev_slide = None;
                }
            }
            None if x < self.view.x + 60 => self.step(cx.fs, -1),
            None if x > self.view.r() - 60 && x < self.view.r() => self.step(cx.fs, 1),
            None => {}
        }
    }

    fn drag(&mut self, _cx: &mut Ctx, x: i32, _y: i32) {
        let Some(k) = self.drag_slider else { return };
        if let Some(&(r, _)) = self.sliders.iter().find(|s| s.1 == k) {
            self.set_adjust(k, ui::slider_value(r, x) - 500);
        }
    }

    /// Gesti nel visore (telefono e tablet, ma vale anche col mouse): scorrere di lato cambia foto, tirare
    /// giù chiude.
    fn up(&mut self, cx: &mut Ctx, x: i32, y: i32) {
        let slid = self.drag_slider.take().is_some();
        let Some((px, py)) = self.press.take() else { return };
        if self.open.is_none() || slid || self.sheet || self.slideshow.is_some() {
            return;
        }
        let (dx, dy) = (x - px, y - py);
        if dx.abs() > 60 && dx.abs() > dy.abs() * 2 {
            self.step(cx.fs, if dx < 0 { 1 } else { -1 });
        } else if dy > 90 && dy > dx.abs() * 2 {
            self.back();
        }
    }

    fn wheel(&mut self, _cx: &mut Ctx, _x: i32, _y: i32, d: i32) {
        let max = (self.content_h - self.view.h).max(0);
        self.scroll = (self.scroll - d * 20).clamp(0, max);
    }

    fn context(&mut self, _cx: &mut Ctx, x: i32, y: i32) -> Option<Vec<MenuItem>> {
        if self.open.is_some() {
            return Some(self.image_menu());
        }
        let id = self.cells.iter().find(|(_, r)| r.contains(x, y)).map(|c| c.0).filter(|&i| self.si_sceglie(i))?;
        self.ctx = Some(id);
        let v = |n, k, id, s| MenuItem::new(n, k, id).sym(s);
        Some(vec![
            v("Apri", "Invio", 441, Sym::Photo),
            v(if self.sel.contains(&id) { "Togli dalla scelta" } else { "Seleziona" }, "", 443, Sym::Check),
            MenuItem::sep(),
            v("Preferito", ".", 401, Sym::Heart),
            v(if self.src == Source::Hidden { "Mostra di nuovo" } else { "Nascondi" }, "", 407, Sym::Eye),
            MenuItem::sep(),
            v("Sposta nel Cestino", "Canc", 405, Sym::Trash),
        ])
    }

    /// Tasti di Loupe e GNOME Foto: Ctrl+R ruota a destra (con Maiusc a sinistra), F9 proprietà,
    /// Canc nel Cestino, Ctrl+Z lo annulla, F5 presentazione, Alt+1..3 le viste, Esc indietro.
    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        let (v, ctrl) = (self.open.is_some(), m.ctrl && !m.sup);
        // Telefono a tasti: le cifre non scrivono nella ricerca; nel visore OK segna il preferito.
        if cx.forma == crate::config::Forma::Tastierino {
            match k {
                Key::Char(_) if !v => return true,
                Key::Enter if v => {
                    self.menu(cx, 401);
                    return true;
                }
                _ => {}
            }
        }
        self.ctx = None;
        let id = match k {
            Key::Char('.') if !self.sel.is_empty() => 401,
            Key::Char('f' | 'F') if ctrl && !v => 445,
            Key::Backspace if !v && !self.query.text.is_empty() => {
                self.cerca_key(cx, k, m);
                cx.reqs.push(Req::Cerca(true));
                return true;
            }
            Key::Char(c) if !v && !m.ctrl && !m.alt && !m.sup && (c as u32) >= 32 => {
                self.cerca_key(cx, k, m);
                cx.reqs.push(Req::Cerca(true));
                return true;
            }
            Key::Esc | Key::Backspace => return self.back(),
            Key::Left | Key::Right | Key::Char(' ') if v => {
                self.step(cx.fs, if k == Key::Left { -1 } else { 1 });
                return true;
            }
            Key::Left | Key::Right | Key::Up | Key::Down | Key::Enter if !v => {
                let Some(hit) = ui::focus(&mut self.kb, &self.cells, k, &mut self.scroll, self.view, self.content_h) else { return false };
                if let Some(id) = hit {
                    self.pick(cx, id);
                }
                return true;
            }
            Key::Char('r' | 'R') if ctrl && v => 400 + 4 * m.shift as u16,
            Key::Char('a') if ctrl && !v => 444,
            Key::Char('.') if v => 401,
            Key::Char(c @ '0'..='5') if v && !m.alt && !ctrl => {
                if let Some(o) = self.open {
                    cx.fs.node_mut(o).rating = c as u8 - b'0';
                }
                return true;
            }
            Key::F(9) if v => 412,
            Key::F(5) => 403,
            Key::Delete if v || !self.sel.is_empty() => 405,
            Key::Char('z') if ctrl && !self.trashed.is_empty() => 406,
            Key::Char('+') if ctrl => 410,
            Key::Char('-') if ctrl => 411,
            Key::Char(c @ '1'..='3') if m.alt => 430 + (c as u16 - '1' as u16),
            _ => return false,
        };
        self.menu(cx, id);
        true
    }

    fn tick(&mut self, cx: &mut Ctx) -> bool {
        let mut busy = false;
        if let Some((id, t)) = self.prev_slide {
            if t < 1024 {
                self.prev_slide = Some((id, t + 128));
                busy = true;
            }
        }
        if let Some(t0) = self.slideshow {
            if cx.now_ms.wrapping_sub(t0) > 3000 {
                self.slideshow = Some(cx.now_ms);
                self.step(cx.fs, 1);
                busy = true;
            }
        }
        // L'avviso con «Annulla» se ne va da solo dopo 8 s; Ctrl+Z resta valido.
        if self.toast.as_ref().is_some_and(|t| cx.now_ms.wrapping_sub(t.1) >= 8000) {
            self.toast = None;
            busy = true;
        }
        busy
    }

    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        vec![("Vai", self.views()), ("Immagine", self.image_menu()), ("Vista", vec![MenuItem::new("Cerca", "Ctrl F", 445).sym(Sym::Search).enabled(self.open.is_none()), MenuItem::new("Seleziona tutto", "Ctrl A", 444).enabled(self.open.is_none()), MenuItem::sep(), MenuItem::new("Ingrandisci miniature", "Ctrl +", 410), MenuItem::new("Riduci miniature", "Ctrl -", 411)])]
    }

    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        match id {
            400 | 404 => self.rotate = (self.rotate + if id == 400 { 1 } else { 3 }) % 4,
            401 => {
                // Preferite tutte, o nessuna se lo sono già tutte.
                let v = self.bersagli();
                let f = !v.iter().all(|&i| cx.fs.node(i).fav);
                for id in v {
                    (cx.fs.node_mut(id).fav, self.fav) = (f, f);
                }
            }
            402 => (self.editing, self.info) = (!self.editing, false),
            403 => self.slides(cx),
            405 => self.trash(cx),
            407 => self.hide(cx),
            409 => {
                let n = crate::importa::find_faces(cx.fs);
                let tot = cx.fs.meta.values().filter(|m| m.faces.as_ref().is_some_and(|f| !f.is_empty())).count();
                self.toast = Some((format!("{} foto esaminate sul dispositivo · {} con volti (raccolta Persone)", n, tot), cx.now_ms));
            }
            408 => {
                if let Some((name, data)) = self.open.and_then(|o| crate::importa::jpeg_of(cx.fs, o)) {
                    crate::messaggi_dati::share(name, data);
                    cx.reqs.push(Req::Launch(AppKind::Messages));
                }
            }
            406 => self.undo(cx),
            410 => self.cell = (self.cell + 30).min(240),
            411 => self.cell = (self.cell - 30).max(60),
            412 => (self.info, self.editing) = (!self.info, false),
            430 => self.go(Source::Library),
            431 => self.go(Source::Albums),
            432 => self.go(Source::Favorites),
            440 => {
                self.back();
            }
            441 => {
                if let Some(id) = self.ctx {
                    self.pick(cx, id);
                }
            }
            442 => self.sel.clear(),
            443 => {
                if let Some(id) = self.ctx {
                    self.scegli(id);
                }
            }
            445 => cx.reqs.push(Req::Cerca(true)),
            444 => self.sel = self.cells.iter().map(|c| c.0).filter(|&i| self.si_sceglie(i)).collect(),
            _ => {}
        }
        self.ctx = None;
    }
}
