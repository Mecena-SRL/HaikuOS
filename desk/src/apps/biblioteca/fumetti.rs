//! Fumetti e manga in Biblioteca, con le idee di Komikku (GPL: solo le idee, nessun codice).
//!  - Libreria: le serie (cartelle di capitoli) con copertina, capitoli da leggere, categorie,
//!    filtri e ordine; la pagina della serie con i capitoli (letti, pagina, segnalibri).
//!  - Novità (capitoli per data), Cronologia (ultimi letti), Esplora (cataloghi OPDS, anche
//!    Komga e Kavita, e il catalogo di prova senza rete), Download (la coda).
//!  - Lettore: da destra (manga), da sinistra, verticale, webtoon; una o due pagine, adatta a
//!    schermo/larghezza/altezza/originale, zoom e spostamento, sfondo, rifilo dei margini,
//!    pagine larghe a tutta altezza, indicatore e cursore delle pagine, pagine dopo
//!    decodificate in anticipo, capitolo dopo in fondo.
//! La logica (formati, ordine di lettura, rifilo, OPDS) sta in `suite::biblioteca`.
use super::*;
use alloc::boxed::Box;
use prisma::Image;
use suite::biblioteca::comics::{self, Fit, Mode};
use suite::biblioteca::opds::{self, Feed, Queue, Source};

pub const TABS: [&str; 5] = ["Libreria", "Novità", "Cronologia", "Esplora", "Download"];
/// Nomi corti dei modi per il pannello.
const MODES: [&str; 4] = ["Manga", "Fumetto", "Verticale", "Webtoon"];
/// Pagine decodificate tenute in memoria.
const KEEP: usize = 10;

/// Una serie: la cartella dei capitoli (o un fumetto da solo).
pub(super) struct SeriesV {
    pub key: String,
    pub title: String,
    pub chapters: Vec<usize>,
    pub unread: usize,
    /// Primo capitolo da leggere (o il primo).
    pub next: usize,
    pub author: String,
    pub summary: String,
    pub genres: Vec<String>,
    pub mtime: u32,
    pub opened: u32,
}

type Decoded = Rc<(Image, (u32, u32, u32, u32))>;

/// Stato del lettore di fumetti.
#[derive(Default)]
pub(super) struct Reader {
    pub page: usize,
    /// Webtoon: pixel dall'inizio della striscia (-1 = vai alla pagina); gli altri modi:
    /// spostamento verticale quando la pagina è più alta della finestra.
    pub scroll: i32,
    pub panx: i32,
    /// Zoom in percento sopra l'adattamento.
    pub zoom: i32,
    pub hide: bool,
    pub settings: bool,
    pub press: Option<(i32, i32, i32, i32)>,
    pub moved: bool,
    pub view: Rect,
    pub content: (i32, i32),
    pub total: i32,
    pub slider: Rect,
    pub decoded: BTreeMap<(String, usize), Decoded>,
}

/// Esplora: fonti, feed aperti, coda dei download.
#[derive(Default)]
pub(super) struct Explore {
    pub src: usize,
    pub stack: Vec<(String, Feed)>,
    pub err: Option<String>,
    pub queue: Queue,
    pub thumbs: BTreeMap<String, Option<Bitmap>>,
    /// Nuova fonte: tipo, nome, indirizzo, campo attivo.
    pub form: Option<(u8, TextField, TextField, u8)>,
    pub query: TextField,
    pub typing: bool,
}

/// Rete: questa anteprima della scrivania non ne ha, e lo dice.
fn no_net(url: &str) -> Result<Vec<u8>, String> {
    Err(format!("Rete non disponibile: {url} non si raggiunge da qui."))
}

/// Testata di una rivista: il titolo senza il numero in fondo.
fn masthead(t: &str) -> &str {
    t.trim_end_matches(|c: char| c.is_ascii_digit() || c == ' ' || c == '.' || c == '#').trim_end_matches(" n").trim_end_matches(" N")
}

impl Biblioteca {
    // ------------------------------------------------------------ serie

    /// Le serie dei fumetti (capitoli raggruppati per cartella), filtrate e ordinate.
    pub(super) fn series_list(&self) -> Vec<SeriesV> {
        self.series_of(false)
    }

    /// Tutte le serie, senza filtri (per i capitoli vicini e la pagina della serie).
    pub(super) fn all_series(&self) -> Vec<SeriesV> {
        self.series_of(true)
    }

    fn series_of(&self, all: bool) -> Vec<SeriesV> {
        let mut out: Vec<SeriesV> = Vec::new();
        for (i, it) in self.items.iter().enumerate() {
            if lib::catalog(&it.path) != 2 || (it.comic.is_none() && it.err.is_none()) {
                continue;
            }
            let key = comics::series_key(&it.path);
            let k = match out.iter().position(|s| s.key == key) {
                Some(k) => k,
                None => {
                    let title = it.comic.as_ref().map(|c| c.series.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| String::from(lib::stem(&key)));
                    out.push(SeriesV { key, title, chapters: Vec::new(), unread: 0, next: i, author: String::new(), summary: String::new(), genres: Vec::new(), mtime: 0, opened: 0 });
                    out.len() - 1
                }
            };
            let s = &mut out[k];
            s.chapters.push(i);
            s.mtime = s.mtime.max(it.mtime);
            if let Some(c) = &it.comic {
                if s.author.is_empty() {
                    (s.author, s.summary, s.genres) = (c.writer.clone(), c.summary.clone(), c.genres.clone());
                }
            }
        }
        let num = |i: usize| self.items[i].comic.as_ref().and_then(|c| c.number).unwrap_or(f32::MAX);
        let q = if all { String::new() } else { crate::fs::lower(&self.query.text) };
        let (filter, cat) = if all { (0, None) } else { (self.filter, self.cat.as_ref()) };
        for s in &mut out {
            s.chapters.sort_by(|&a, &b| num(a).partial_cmp(&num(b)).unwrap_or(core::cmp::Ordering::Equal).then_with(|| comics::natural(&self.items[a].path, &self.items[b].path)));
            let done = |i: &usize| self.doc.get(&self.items[*i].path).is_some_and(|b| b.done);
            s.unread = s.chapters.iter().filter(|i| !done(i)).count();
            s.next = s.chapters.iter().copied().find(|i| !done(i)).unwrap_or(s.chapters[0]);
            s.opened = s.chapters.iter().filter_map(|&i| self.doc.get(&self.items[i].path)).map(|b| b.opened).max().unwrap_or(0);
        }
        let cats = |key: &str| self.doc.series.iter().find(|x| x.key == key).map(|x| x.cats.clone()).unwrap_or_default();
        out.retain(|s| {
            let n = s.chapters.len();
            let pass = match filter {
                1 => s.opened == 0,
                2 => s.opened > 0 && s.unread > 0,
                3 => s.unread == 0,
                _ => true,
            };
            pass && cat.is_none_or(|c| cats(&s.key).contains(c)) && n > 0 && (q.is_empty() || crate::fs::lower(&s.title).contains(&q))
        });
        out.sort_by(|a, b| match self.sort {
            1 | 2 => comics::natural(&a.title, &b.title),
            3 => a.unread.cmp(&b.unread).then_with(|| comics::natural(&a.title, &b.title)),
            _ => b.opened.cmp(&a.opened).then(b.mtime.cmp(&a.mtime)),
        });
        out
    }

    /// Capitolo vicino (`d` = ±1) nella serie del fumetto aperto.
    fn sibling(&self, d: i32) -> Option<usize> {
        let path = self.open.as_ref()?;
        let key = comics::series_key(path);
        let s = self.all_series().into_iter().find(|s| s.key == key)?;
        let k = s.chapters.iter().position(|&i| &self.items[i].path == path)? as i32 + d;
        s.chapters.get(usize::try_from(k).ok()?).copied()
    }

    // ------------------------------------------------------------ viste

    pub(super) fn draw_comics(&mut self, cx: &mut Ctx, p: &mut Painter, area: Rect) -> i32 {
        let th = *cx.th;
        let mut a = area;
        if self.narrow {
            let tr = Rect::new(a.x + 10, a.y, a.w - 20, th.row_h);
            ui::segmented_text(p, tr, &["Libreria", "Novità", "Storia", "Esplora", "Coda"], self.ctab as usize, &th);
            for i in 0..TABS.len() {
                self.hits.push((ui::seg_rect(tr, TABS.len(), i), Hit::Tool(30 + i as u8)));
            }
            a.y += th.row_h + 10;
        }
        let h = if let Some(key) = self.series.clone() {
            self.draw_series(cx, p, a, &key)
        } else {
            match self.ctab {
                1 => self.draw_updates(cx, p, a, false),
                2 => self.draw_updates(cx, p, a, true),
                3 => self.draw_explore(cx, p, a),
                4 => self.draw_downloads(cx, p, a),
                _ => self.draw_comic_library(cx, p, a),
            }
        };
        h + a.y - area.y
    }

    fn draw_comic_library(&mut self, cx: &mut Ctx, p: &mut Painter, a: Rect) -> i32 {
        let th = *cx.th;
        let pad = if self.narrow { 12 } else { 24 };
        // categorie, come le schede di Komikku
        let mut x = a.x + pad;
        let mut y = a.y;
        let cats: Vec<String> = core::iter::once(String::from("Tutte")).chain(self.doc.cats.iter().cloned()).collect();
        for (k, c) in cats.iter().enumerate() {
            let on = if k == 0 { self.cat.is_none() } else { self.cat.as_ref() == Some(c) };
            let w = p.text_w(th.fs, c) + 24;
            let r = Rect::new(x, y, w, th.row_h);
            p.rrect(r, r.h / 2, if on { th.accent } else { th.sel_soft });
            p.text_center(r, th.fs, c, if on { rgb(0xFFFFFF) } else { th.text }, Weight::Medium);
            self.hits.push((r, Hit::Cat(k)));
            x += w + 8;
        }
        match &self.new_cat {
            Some(f) => f.draw(p, Rect::new(x, y, 150, th.row_h), true, &th),
            None => {
                let r = Rect::new(x, y, th.row_h, th.row_h);
                p.stroke(r, r.h / 2, 1, th.sep);
                draw_sym(p, cx.icons, Sym::Plus, r.inset(7), th.text2);
                self.hits.push((r, Hit::NewCat));
            }
        }
        y += th.row_h + 12;
        y += self.draw_filters(cx, p, Rect::new(a.x, y, a.w, th.row_h + 16));
        let list = self.series_list();
        if list.is_empty() {
            let msg = if self.items.iter().any(|it| lib::catalog(&it.path) == 2) { ("Nessuna serie qui", "Cambia categoria o filtro, oppure togli la ricerca.") } else { ("Nessun fumetto", "Metti CBZ o cartelle di immagini in Documenti/Fumetti, o scaricali da Esplora.") };
            self.empty(cx, p, Rect::new(a.x, y, a.w, 260), Sym::Comic, msg.0, msg.1);
            return y - a.y + 260;
        }
        let cw = if self.narrow { 88 } else { 140 };
        let gap = if self.narrow { 14 } else { 28 };
        let cols = ((a.w - 2 * pad + gap) / (cw + gap)).max(1);
        let cw = (a.w - 2 * pad - (cols - 1) * gap) / cols;
        let ch = cw * 3 / 2;
        let cap = th.fs * 5 / 4 + th.fs_small * 5 / 4 + 16;
        for (k, s) in list.iter().enumerate() {
            let c = Rect::new(a.x + pad + (k as i32 % cols) * (cw + gap), y + (k as i32 / cols) * (ch + cap + gap), cw, ch);
            if c.y > a.b() + 600 {
                break;
            }
            let r = self.draw_book(p, s.chapters[0], c, true);
            // capitoli da leggere: il numero sull'angolo della copertina
            if s.unread > 0 {
                let t = format!("{}", s.unread);
                let bw = p.text_w(th.fs_small, &t) + 12;
                let br = Rect::new(r.r() - bw - 6, r.y + 6, bw, th.fs_small + 8);
                p.shadow(br, br.h / 2, 4, 1, rgba(0, 80));
                p.rrect(br, br.h / 2, th.accent);
                p.text_center(br, th.fs_small, &t, rgb(0xFFFFFF), Weight::Bold);
            }
            p.text_fit(r.x, c.b() + 8, th.fs, &s.title, th.text, cw, Weight::Medium);
            let n = s.chapters.len();
            let sub = if n == 1 { String::from("1 capitolo") } else { format!("{n} capitoli") };
            p.text_fit(r.x, c.b() + 10 + th.fs * 5 / 4, th.fs_small, &sub, th.text2, cw, Weight::Regular);
            self.hits.push((Rect::new(c.x, c.y, cw, ch + cap), Hit::Series(k)));
        }
        let rows = (list.len() as i32 + cols - 1) / cols;
        y + rows * (ch + cap + gap) - a.y
    }

    /// Pagina della serie: copertina, trama, generi, modo e categorie, capitoli.
    fn draw_series(&mut self, cx: &mut Ctx, p: &mut Painter, a: Rect, key: &str) -> i32 {
        let th = *cx.th;
        let Some(s) = self.all_series().into_iter().find(|s| s.key == key) else {
            self.series = None;
            return 0;
        };
        let pad = if self.narrow { 12 } else { 28 };
        let (x0, w) = (a.x + pad, a.w - 2 * pad);
        // indietro
        let back = Rect::new(x0 - 6, a.y, p.text_w(th.fs, "Libreria") + 28, th.row_h);
        draw_sym(p, cx.icons, Sym::Back, Rect::new(back.x + 4, back.y + (back.h - th.fs) / 2, th.fs, th.fs), th.accent);
        p.text(back.x + 22, back.y + (back.h - th.fs * 5 / 4) / 2, th.fs, "Libreria", th.accent);
        self.hits.push((back, Hit::SeriesBack));
        let mut y = a.y + th.row_h + 10;
        let cw = if self.narrow { 90 } else { 170 };
        let cov = Rect::new(x0, y, cw, cw * 3 / 2);
        self.draw_book(p, s.chapters[0], cov, false);
        let tx = cov.r() + if self.narrow { 14 } else { 26 };
        let tw = a.x + a.w - pad - tx;
        let mut ty = y + 2;
        p.text_ex(tx, ty, th.fs_title * 3 / 2, &s.title, th.text, Face::Ui, Weight::Bold);
        ty += th.fs_title * 2;
        let by = if s.author.is_empty() { format!("{} capitoli", s.chapters.len()) } else { format!("{} · {} capitoli", s.author, s.chapters.len()) };
        p.text_fit(tx, ty, th.fs, &by, th.text2, tw, Weight::Regular);
        ty += th.fs * 3 / 2 + 4;
        // generi a pillole
        let mut gx = tx;
        for g in &s.genres {
            let gw = p.text_w(th.fs_small, g) + 16;
            if gx + gw > tx + tw {
                break;
            }
            let gr = Rect::new(gx, ty, gw, th.fs_small + 10);
            p.rrect(gr, gr.h / 2, th.sel_soft);
            p.text_center(gr, th.fs_small, g, th.text2, Weight::Medium);
            gx += gw + 6;
        }
        if !s.genres.is_empty() {
            ty += th.fs_small + 18;
        }
        if !self.narrow && !s.summary.is_empty() {
            for l in ui::wrap(p, &s.summary, th.fs, tw).iter().take(3) {
                p.text(tx, ty, th.fs, l, th.text);
                ty += th.fs * 3 / 2;
            }
            ty += 6;
        }
        // Continua o Leggi, e il modo di lettura della serie
        let b = self.doc.get(&self.items[s.next].path).cloned().unwrap_or_default();
        let label = if b.opened > 0 && !b.done { "Continua" } else if s.unread == 0 { "Rileggi" } else { "Leggi" };
        let br = Rect::new(tx, ty, 120, th.row_h + 4);
        ui::button(p, br, label, true, &th);
        self.hits.push((br, Hit::Chapter(s.next)));
        let mode = self.doc.series.iter().find(|x| x.key == key).and_then(|x| x.mode);
        let opts = ["Automatico", "Manga", "Fumetto", "Verticale", "Webtoon"];
        let mw = (tw - 140).min(430);
        if mw > 220 {
            let mr = Rect::new(br.r() + 16, ty + 2, mw, th.row_h);
            ui::segmented_text(p, mr, &opts, mode.map_or(0, |m| m as usize + 1), &th);
            for i in 0..opts.len() {
                self.hits.push((ui::seg_rect(mr, opts.len(), i), Hit::SerMode(i as u8)));
            }
        }
        ty = br.b() + 12;
        // categorie della serie
        let cats = self.doc.series.iter().find(|x| x.key == key).map(|x| x.cats.clone()).unwrap_or_default();
        let mut cx0 = tx;
        for (k, c) in self.doc.cats.clone().iter().enumerate() {
            let on = cats.contains(c);
            let cw2 = p.text_w(th.fs_small, c) + 34;
            let r = Rect::new(cx0, ty, cw2, th.fs_small + 12);
            p.rrect(r, r.h / 2, if on { fade(th.accent, 40) } else { th.sel_soft });
            draw_sym(p, cx.icons, if on { Sym::Check } else { Sym::Plus }, Rect::new(r.x + 8, r.y + (r.h - 10) / 2, 10, 10), if on { th.accent } else { th.text2 });
            p.text(r.x + 22, r.y + (r.h - th.fs_small * 5 / 4) / 2, th.fs_small, c, th.text);
            self.hits.push((r, Hit::SerCat(k)));
            cx0 += cw2 + 6;
        }
        y = (cov.b()).max(ty + th.fs_small + 12) + 22;
        // capitoli
        p.text_ex(x0, y, th.fs_title * 5 / 4, &format!("{} capitoli", s.chapters.len()), th.text, Face::Ui, Weight::Bold);
        if s.unread > 0 {
            let t = "Segna tutti come letti";
            let lw = p.text_w(th.fs, t);
            let lr = Rect::new(x0 + w - lw, y + 2, lw, th.fs * 3 / 2);
            p.text(lr.x, lr.y, th.fs, t, th.accent);
            self.hits.push((lr, Hit::ReadAll));
        }
        y += th.fs_title * 2;
        let rh = th.row_h + th.fs_small + 14;
        for (k, &i) in s.chapters.iter().enumerate() {
            let row = Rect::new(x0 - 8, y, w + 16, rh);
            if row.contains(self.mouse.0, self.mouse.1) {
                p.rrect(row, 8, th.hover);
            } else if k % 2 == 1 {
                p.rrect(row, 8, if th.dark { rgba(0xFFFFFF, 6) } else { rgba(0, 6) });
            }
            let b = self.doc.get(&self.items[i].path).cloned().unwrap_or_default();
            let fg = if b.done { th.text3 } else { th.text };
            let ty = row.y + 8;
            if b.opened == 0 && !b.done {
                p.circle(x0 + 4, ty + th.fs * 5 / 8, 4, th.accent);
            }
            let title = if b.title.is_empty() { String::from(lib::stem(&self.items[i].path)) } else { b.title.clone() };
            p.text_fit(x0 + 16, ty, th.fs, &title, fg, w - 200, Weight::Medium);
            let n = self.items[i].comic.as_ref().map_or(0, |c| c.pages.len());
            let state = if let Some(e) = &self.items[i].err {
                e.split(':').next().unwrap_or("").into()
            } else if b.done {
                format!("Letto · {n} pagine")
            } else if b.opened > 0 {
                format!("Pagina {} di {n}", b.pos + 1)
            } else {
                format!("{n} pagine")
            };
            p.text_fit(x0 + 16, ty + th.fs * 5 / 4 + 3, th.fs_small, &state, if self.items[i].err.is_some() { th.red } else { th.text2 }, w - 200, Weight::Regular);
            if !b.marks.is_empty() {
                draw_sym(p, cx.icons, Sym::BookmarkFull, Rect::new(x0 + w - 120, ty + 2, 12, 14), rgb(0xE5484D));
            }
            if b.opened > 0 && !b.done {
                let bar = Rect::new(x0 + w - 100, row.cy() - 2, 100, 4);
                p.rrect(bar, 2, th.sel_soft);
                p.rrect(Rect::new(bar.x, bar.y, (bar.w * b.progress() as i32 / 100).max(4), 4), 2, th.accent);
            }
            self.hits.push((row, Hit::Chapter(i)));
            y += rh;
        }
        y + 10 - a.y
    }

    /// Novità (per data del file) o Cronologia (ultimi letti).
    fn draw_updates(&mut self, cx: &mut Ctx, p: &mut Painter, a: Rect, history: bool) -> i32 {
        let th = *cx.th;
        let pad = if self.narrow { 12 } else { 28 };
        let mut list: Vec<usize> = (0..self.items.len()).filter(|&i| lib::catalog(&self.items[i].path) == 2 && self.items[i].comic.is_some()).collect();
        let b = |i: usize| self.doc.get(&self.items[i].path).cloned().unwrap_or_default();
        if history {
            list.retain(|&i| b(i).opened > 0);
            list.sort_by_key(|&i| core::cmp::Reverse(b(i).opened));
        } else {
            list.sort_by_key(|&i| core::cmp::Reverse(self.items[i].mtime));
        }
        let mut y = a.y;
        if list.is_empty() {
            let (t, s) = if history { ("Niente letto, per ora", "I capitoli che apri compaiono qui, con la pagina a cui sei arrivato.") } else { ("Nessuna novità", "I capitoli nuovi delle tue serie arrivano qui.") };
            self.empty(cx, p, Rect::new(a.x, y, a.w, 260), if history { Sym::Clock } else { Sym::Bell }, t, s);
            return 260;
        }
        let today = cx.now_min / 1440;
        let mut last = String::new();
        let rh = (th.row_h * 2 + 12).max(64);
        let all = self.all_series();
        for i in list {
            let bk = self.doc.get(&self.items[i].path).cloned().unwrap_or_default();
            let day = if history { String::new() } else {
                match today.saturating_sub(self.items[i].mtime / 1440) {
                    0 => "Oggi".into(),
                    1 => "Ieri".into(),
                    2..=6 => "Questa settimana".into(),
                    7..=30 => "Questo mese".into(),
                    _ => "Prima".into(),
                }
            };
            if day != last {
                y += if last.is_empty() { 0 } else { 10 };
                p.text_ex(a.x + pad, y, th.fs_title, &day, th.text, Face::Ui, Weight::Bold);
                y += th.fs_title * 3 / 2 + 4;
                last = day;
            }
            let row = Rect::new(a.x + pad - 8, y, a.w - 2 * pad + 16, rh);
            if row.contains(self.mouse.0, self.mouse.1) {
                p.rrect(row, 8, th.hover);
            }
            self.draw_book(p, i, Rect::new(row.x + 8, row.y + 6, (rh - 12) * 2 / 3, rh - 12), false);
            let tx = row.x + 8 + (rh - 12) * 2 / 3 + 14;
            let tw = row.r() - tx - 130;
            let series = all.iter().find(|s| s.chapters.contains(&i)).map_or(String::new(), |s| s.title.clone());
            p.text_fit(tx, row.y + 10, th.fs, &series, th.text, tw, Weight::Bold);
            p.text_fit(tx, row.y + 12 + th.fs * 5 / 4, th.fs, &bk.title, th.text2, tw, Weight::Regular);
            let n = bk.len;
            let right = if history {
                if bk.done { "Letto".into() } else { format!("Pagina {} di {n}", bk.pos + 1) }
            } else if bk.opened == 0 && !bk.done {
                "Nuovo".into()
            } else if bk.done {
                "Letto".into()
            } else {
                format!("{}%", bk.progress())
            };
            let rw = p.text_w(th.fs_small, &right);
            let col = if right == "Nuovo" { th.accent } else { th.text2 };
            if right == "Nuovo" {
                p.circle(row.r() - 20 - rw - 10, row.cy(), 4, th.accent);
            }
            p.text(row.r() - 16 - rw, row.cy() - th.fs_small * 5 / 8, th.fs_small, &right, col);
            self.hits.push((row, Hit::Chapter(i)));
            y += rh + 4;
        }
        y - a.y
    }

    // ------------------------------------------------------------ esplora

    fn source(&self) -> Box<dyn Source> {
        match self.ex.src.checked_sub(1).and_then(|k| self.doc.sources.get(k)) {
            Some((k, n, u)) => opds::make(k, n, u),
            None => Box::new(opds::Demo),
        }
    }

    /// Apre un feed della fonte scelta (`push`: dentro quello attuale).
    pub(super) fn open_feed(&mut self, url: &str, push: bool) {
        let src = self.source();
        match src.feed(url, &mut no_net) {
            Ok(f) => {
                if !push {
                    self.ex.stack.clear();
                }
                self.ex.stack.push((url.into(), f));
                self.ex.err = None;
            }
            Err(e) => {
                if !push {
                    self.ex.stack.clear();
                }
                self.ex.err = Some(e);
            }
        }
        self.scroll = 0;
    }

    fn thumb(&mut self, url: &str) -> Option<Bitmap> {
        if !self.ex.thumbs.contains_key(url) {
            let src = self.source();
            let bm = src.get(url, &mut no_net).ok().and_then(|b| prisma::image::decode(&b).ok()).map(|im| to_bitmap(&im, 120, 180));
            self.ex.thumbs.insert(url.into(), bm);
        }
        self.ex.thumbs.get(url).cloned().flatten()
    }

    fn draw_explore(&mut self, cx: &mut Ctx, p: &mut Painter, a: Rect) -> i32 {
        let th = *cx.th;
        let pad = if self.narrow { 12 } else { 28 };
        let (x0, w) = (a.x + pad, a.w - 2 * pad);
        let mut y = a.y;
        if self.ex.stack.is_empty() && self.ex.err.is_none() {
            let start = self.source().start();
            self.open_feed(&start, false);
        }
        // fonti: pillole, poi «Aggiungi»
        let names: Vec<String> = core::iter::once(String::from("Catalogo di prova")).chain(self.doc.sources.iter().map(|s| s.1.clone())).collect();
        let mut x = x0;
        for (k, n) in names.iter().enumerate() {
            let on = self.ex.src == k;
            let pw = p.text_w(th.fs, n) + 24;
            let r = Rect::new(x, y, pw, th.row_h);
            p.rrect(r, r.h / 2, if on { th.accent } else { th.sel_soft });
            p.text_center(r, th.fs, n, if on { rgb(0xFFFFFF) } else { th.text }, Weight::Medium);
            self.hits.push((r, Hit::Src(k)));
            x += pw + 8;
        }
        let ar = Rect::new(x, y, p.text_w(th.fs, "Aggiungi fonte") + 34, th.row_h);
        p.stroke(ar, ar.h / 2, 1, th.sep);
        draw_sym(p, cx.icons, Sym::Plus, Rect::new(ar.x + 10, ar.y + (ar.h - 11) / 2, 11, 11), th.accent);
        p.text(ar.x + 26, ar.y + (ar.h - th.fs * 5 / 4) / 2, th.fs, "Aggiungi fonte", th.accent);
        self.hits.push((ar, Hit::SrcAdd));
        y += th.row_h + 14;
        // modulo della fonte nuova
        if let Some((kind, name, url, focus)) = &self.ex.form {
            let fr = Rect::new(x0, y, w.min(560), th.row_h * 4 + 92);
            ui::group(p, fr, &th);
            let mut fy = fr.y + 12;
            let kinds = ["OPDS", "Komga", "Kavita"];
            let sr = Rect::new(fr.x + 12, fy, 240, th.row_h);
            ui::segmented_text(p, sr, &kinds, *kind as usize, &th);
            for i in 0..3 {
                self.hits.push((ui::seg_rect(sr, 3, i), Hit::SrcKind(i as u8)));
            }
            fy += th.row_h + 10;
            let hint = ["https://esempio.org/opds", "http://nas:25600 (indirizzo di Komga)", "http://nas:5000 chiave-opds"][*kind as usize];
            for (k, (lab, f)) in [("Nome", name), ("Indirizzo", url)].into_iter().enumerate() {
                p.text(fr.x + 12, fy + (th.row_h - th.fs * 5 / 4) / 2, th.fs, lab, th.text2);
                let r = Rect::new(fr.x + 100, fy, fr.w - 112, th.row_h);
                f.draw(p, r, *focus == k as u8, &th);
                if f.text.is_empty() && *focus != k as u8 {
                    p.text(r.x + 8, r.y + (r.h - th.fs * 5 / 4) / 2, th.fs, if k == 0 { "Casa" } else { hint }, th.text3);
                }
                self.hits.push((r, Hit::SrcField(k as u8)));
                fy += th.row_h + 8;
            }
            p.text_fit(fr.x + 12, fy + 2, th.fs_small, "Solo cataloghi aperti o tuoi: niente siti pirata. Komga e Kavita parlano OPDS.", th.text2, fr.w - 24, Weight::Regular);
            let ok = Rect::new(fr.r() - 100, fr.b() - th.row_h - 10, 88, th.row_h + 2);
            ui::button(p, ok, "Aggiungi", true, &th);
            self.hits.push((ok, Hit::SrcSave));
            let no = Rect::new(ok.x - 96, ok.y, 88, ok.h);
            ui::button(p, no, "Annulla", false, &th);
            self.hits.push((no, Hit::SrcCancel));
            y = fr.b() + 16;
        }
        // errore (di solito: niente rete)
        if let Some(e) = self.ex.err.clone() {
            let r = Rect::new(x0, y, w, 96);
            ui::group(p, r, &th);
            draw_sym(p, cx.icons, Sym::Cloud, Rect::new(r.x + 18, r.y + 26, 40, 40), th.text3);
            p.text_fit(r.x + 74, r.y + 22, th.fs, "Il catalogo non risponde", th.text, r.w - 90, Weight::Bold);
            p.text_fit(r.x + 74, r.y + 26 + th.fs * 5 / 4, th.fs_small, &e, th.text2, r.w - 90, Weight::Regular);
            p.text_fit(r.x + 74, r.y + 30 + th.fs * 5 / 4 + th.fs_small * 5 / 4, th.fs_small, "Il catalogo di prova funziona anche senza rete.", th.text2, r.w - 90, Weight::Regular);
            return r.b() - a.y + 10;
        }
        let Some((_, feed)) = self.ex.stack.last().cloned() else { return y - a.y };
        // briciole: i feed aperti, con l'ultimo in grassetto
        let mut bx = x0;
        let depth = self.ex.stack.len();
        if depth > 1 {
            let br = Rect::new(bx - 4, y, th.fs + 8, th.row_h);
            draw_sym(p, cx.icons, Sym::Back, br.inset(5), th.accent);
            self.hits.push((br, Hit::FeedBack));
            bx += th.fs + 10;
        }
        p.text_ex(bx, y + (th.row_h - th.fs_title * 5 / 4) / 2, th.fs_title, &feed.title, th.text, Face::Ui, Weight::Bold);
        // ricerca nel catalogo
        if feed.search("x").is_some() {
            let fw = 220.min(w / 2);
            let fr = Rect::new(x0 + w - fw, y, fw, th.row_h);
            ui::search_field(p, cx.icons, fr, &self.ex.query.text, self.ex.typing, "Cerca nel catalogo", &th);
            self.hits.push((fr, Hit::FeedSearch));
        }
        y += th.row_h + 14;
        if feed.entries.is_empty() {
            p.text(x0, y, th.fs, "Nessuna voce in questo catalogo.", th.text2);
            return y - a.y + 40;
        }
        let rh = 118;
        for (k, e) in feed.entries.iter().enumerate() {
            let row = Rect::new(x0 - 8, y, w + 16, if e.acquisition().is_some() { rh } else { th.row_h * 2 + 8 });
            if row.contains(self.mouse.0, self.mouse.1) {
                p.rrect(row, 10, th.hover);
            }
            let mut tx = x0;
            if let Some(t) = e.thumbnail().map(|l| l.href.clone()) {
                let tr = Rect::new(x0, row.y + 8, (rh - 16) * 2 / 3, rh - 16);
                p.shadow(tr, 3, 6, 2, rgba(0, 50));
                match self.thumb(&t) {
                    Some(bm) => p.image(&bm, tr, 3),
                    None => p.rrect(tr, 3, th.sel_soft),
                }
                tx = tr.r() + 14;
            } else if e.navigation().is_some() {
                let ir = Rect::new(x0, row.y + (row.h - 28) / 2, 28, 28);
                p.rrect(ir, 7, fade(th.accent, 40));
                draw_sym(p, cx.icons, Sym::Folder, ir.inset(6), th.accent);
                tx = ir.r() + 12;
            }
            let tw = row.r() - tx - 140;
            p.text_fit(tx, row.y + 10, th.fs, &e.title, th.text, tw, Weight::Bold);
            let mut ty = row.y + 12 + th.fs * 5 / 4;
            let sub = [e.authors.join(", "), e.categories.join(" · ")].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" — ");
            if !sub.is_empty() {
                p.text_fit(tx, ty, th.fs_small, &sub, th.text2, tw, Weight::Regular);
                ty += th.fs_small * 5 / 4 + 6;
            }
            if !e.summary.is_empty() {
                let lines = if e.acquisition().is_some() { 2 } else { 1 };
                for l in ui::wrap(p, &e.summary, th.fs_small, tw).iter().take(lines) {
                    p.text(tx, ty, th.fs_small, l, th.text2);
                    ty += th.fs_small * 5 / 4 + 2;
                }
            }
            match (e.acquisition(), e.navigation()) {
                (Some(l), _) => {
                    let dest = opds::destination(&l.href);
                    let have = self.items.iter().any(|it| it.path.ends_with(&dest));
                    let queued = self.ex.queue.items.iter().find(|d| d.url == l.href).map(|d| d.state.clone());
                    let (label, primary) = match (have, queued) {
                        (true, _) | (_, Some(opds::State::Done(_))) => ("Apri", false),
                        (_, Some(opds::State::Waiting)) => ("In coda…", false),
                        (_, Some(opds::State::Failed(_))) => ("Riprova", true),
                        _ => ("Scarica", true),
                    };
                    let br = Rect::new(row.r() - 118, row.y + (row.h - th.row_h) / 2, 104, th.row_h + 2);
                    ui::button(p, br, label, primary, &th);
                    if !primary && label == "Apri" {
                        draw_sym(p, cx.icons, Sym::Check, Rect::new(br.x - 20, br.y + (br.h - 12) / 2, 12, 12), th.green);
                    }
                    self.hits.push((br, Hit::Get(k)));
                }
                (None, Some(_)) => {
                    draw_sym(p, cx.icons, Sym::Chevron, Rect::new(row.r() - 26, row.y + (row.h - 12) / 2, 12, 12), th.text3);
                    self.hits.push((row, Hit::Entry(k)));
                }
                _ => {}
            }
            y += row.h + 6;
        }
        y - a.y
    }

    fn draw_downloads(&mut self, cx: &mut Ctx, p: &mut Painter, a: Rect) -> i32 {
        let th = *cx.th;
        let pad = if self.narrow { 12 } else { 28 };
        let (x0, w) = (a.x + pad, a.w - 2 * pad);
        let mut y = a.y;
        if self.ex.queue.items.is_empty() {
            self.empty(cx, p, Rect::new(a.x, y, a.w, 260), Sym::Download, "Nessun download", "Scarica capitoli dai cataloghi in Esplora: arrivano in Documenti/Fumetti.");
            return 260;
        }
        let done = self.ex.queue.items.iter().filter(|d| !matches!(d.state, opds::State::Waiting)).count();
        p.text_ex(x0, y, th.fs_title, &format!("{} in coda · {done} finiti", self.ex.queue.waiting()), th.text, Face::Ui, Weight::Bold);
        if done > 0 {
            let t = "Togli i finiti";
            let tw = p.text_w(th.fs, t);
            let r = Rect::new(x0 + w - tw, y, tw, th.fs * 3 / 2);
            p.text(r.x, r.y + 2, th.fs, t, th.accent);
            self.hits.push((r, Hit::ClearDone));
        }
        y += th.fs_title * 2;
        for (k, d) in self.ex.queue.items.clone().iter().enumerate() {
            let row = Rect::new(x0 - 8, y, w + 16, th.row_h * 2 + 6);
            if k % 2 == 1 {
                p.rrect(row, 10, if th.dark { rgba(0xFFFFFF, 6) } else { rgba(0, 6) });
            }
            let (sym, col, state) = match &d.state {
                opds::State::Waiting => (Sym::Clock, th.text2, String::from("In coda")),
                opds::State::Done(n) => (Sym::Done, th.green, format!("Scaricato · {} kB · Documenti/Fumetti/{}", n / 1024, d.dest)),
                opds::State::Failed(e) => (Sym::Info, th.red, format!("Non riuscito: {e}")),
            };
            draw_sym(p, cx.icons, sym, Rect::new(x0, row.y + (row.h - 20) / 2, 20, 20), col);
            p.text_fit(x0 + 32, row.y + 8, th.fs, &d.title, th.text, w - 160, Weight::Medium);
            p.text_fit(x0 + 32, row.y + 10 + th.fs * 5 / 4, th.fs_small, &state, th.text2, w - 160, Weight::Regular);
            if matches!(d.state, opds::State::Done(_)) {
                let br = Rect::new(row.r() - 96, row.y + (row.h - th.row_h) / 2, 84, th.row_h);
                ui::button(p, br, "Leggi", false, &th);
                self.hits.push((br, Hit::DlOpen(k)));
            }
            y += row.h + 6;
        }
        y - a.y
    }

    /// Un passo della coda: scarica un file e lo salva in Documenti/Fumetti/<serie>/.
    pub(super) fn download_step(&mut self, fs: &mut Fs, now: u32) -> bool {
        if self.ex.queue.waiting() == 0 {
            return false;
        }
        let src = self.source();
        let mut save = |dest: &str, b: &[u8]| {
            let mut dir = fs.docs;
            let mut parts = core::iter::once("Fumetti").chain(dest.split('/')).peekable();
            while let Some(name) = parts.next() {
                if parts.peek().is_none() {
                    match fs.lookup(dir, name) {
                        Some(f) => fs.write(f, b.to_vec()),
                        None => _ = fs.add(dir, name, FKind::Blob(b.to_vec()), b.len() as u64, now),
                    }
                    return true;
                }
                dir = match fs.lookup(dir, name) {
                    Some(d) => d,
                    None => fs.add(dir, name, FKind::Folder, 0, now),
                };
            }
            false
        };
        self.ex.queue.step(&*src, &mut no_net, &mut save)
    }

    // ------------------------------------------------------------ riviste

    /// Riviste raggruppate per testata, numeri in griglia.
    pub(super) fn draw_magazines(&mut self, cx: &mut Ctx, p: &mut Painter, a: Rect, books: &[usize]) -> i32 {
        let th = *cx.th;
        let pad = if self.narrow { 12 } else { 30 };
        let mut heads: Vec<(String, Vec<usize>)> = Vec::new();
        for &i in books {
            let t = self.doc.get(&self.items[i].path).map_or(String::new(), |b| String::from(masthead(&b.title)));
            match heads.iter_mut().find(|h| h.0 == t) {
                Some(h) => h.1.push(i),
                None => heads.push((t, vec![i])),
            }
        }
        let mut y = a.y;
        let cw = if self.narrow { 96 } else { 150 };
        let gap = if self.narrow { 14 } else { 26 };
        for (t, v) in heads {
            p.text_ex(a.x + pad, y, th.fs_title * 5 / 4, &t, th.text, Face::Ui, Weight::Bold);
            let n = v.len();
            let sub = if n == 1 { String::from("1 numero") } else { format!("{n} numeri") };
            let tw = p.text_w_ex(th.fs_title * 5 / 4, &t, Face::Ui, Weight::Bold);
            p.text(a.x + pad + tw + 12, y + 4, th.fs, &sub, th.text2);
            y += th.fs_title * 2;
            let cols = ((a.w - 2 * pad + gap) / (cw + gap)).max(1) as usize;
            for (k, &i) in v.iter().enumerate() {
                let c = Rect::new(a.x + pad + (k % cols) as i32 * (cw + gap), y + (k / cols) as i32 * (cw * 4 / 3 + 60), cw, cw * 4 / 3);
                self.draw_book(p, i, c, true);
                self.caption(cx, p, i, c.x, c.b() + 8, cw);
                self.hits.push((Rect::new(c.x, c.y, cw, c.h + 50), Hit::Book(i)));
            }
            y += v.len().div_ceil(cols) as i32 * (cw * 4 / 3 + 60) + 10;
        }
        y - a.y
    }

    // ------------------------------------------------------------ lettore

    pub(super) fn comic_open(&self) -> bool {
        self.open.as_ref().and_then(|p| self.item(p)).is_some_and(|i| self.items[i].comic.is_some())
    }

    fn comic(&self) -> Option<(String, Rc<comics::Comic>)> {
        let p = self.open.clone()?;
        let c = self.items[self.item(&p)?].comic.clone()?;
        Some((p, c))
    }

    /// Prepara il lettore per il fumetto appena aperto.
    pub(super) fn open_comic(&mut self) {
        let Some((path, _)) = self.comic() else { return };
        let page = self.doc.get(&path).map_or(0, |b| b.pos as usize);
        self.cr = Reader { page, scroll: -1, zoom: 100, decoded: core::mem::take(&mut self.cr.decoded), ..Default::default() };
    }

    fn mode(&self) -> Mode {
        let Some((path, c)) = self.comic() else { return Mode::Ltr };
        if lib::catalog(&path) == 3 && self.doc.series.iter().all(|s| s.key != comics::series_key(&path)) {
            return Mode::Ltr; // le riviste si sfogliano da sinistra
        }
        lib::mode_for(&self.doc, &path, &c)
    }

    /// Pagina decodificata con il riquadro senza margini (cache).
    fn decode(&mut self, path: &str, c: &comics::Comic, k: usize) -> Option<Decoded> {
        let key = (String::from(path), k);
        if let Some(d) = self.cr.decoded.get(&key) {
            return Some(d.clone());
        }
        let im = prisma::image::decode(c.pages.get(k)?).ok()?;
        let tb = comics::trim(&im, 40);
        if self.cr.decoded.len() >= KEEP {
            // via la pagina più lontana da quella che si legge
            let cur = self.cr.page as i64;
            if let Some(far) = self.cr.decoded.keys().max_by_key(|(p, n)| if p == path { (*n as i64 - cur).abs() } else { i64::MAX }).cloned() {
                self.cr.decoded.remove(&far);
            }
        }
        let d = Rc::new((im, tb));
        self.cr.decoded.insert(key, d.clone());
        Some(d)
    }

    /// Dimensioni di una pagina (senza margini se il rifilo è acceso e la pagina è già nota).
    fn page_size(&self, path: &str, c: &comics::Comic, k: usize) -> (u32, u32) {
        if self.doc.comic.crop {
            if let Some(d) = self.cr.decoded.get(&(String::from(path), k)) {
                return (d.1 .2, d.1 .3);
            }
        }
        c.pages.get(k).and_then(|b| comics::dims(b)).unwrap_or((2, 3))
    }

    /// La pagina `k` nel riquadro `r` (bitmap alla risoluzione dello schermo, in cache).
    fn draw_page(&mut self, p: &mut Painter, path: &str, c: &comics::Comic, k: usize, r: Rect) {
        let dv = p.dev(r);
        let crop = self.doc.comic.crop;
        let key = (String::from(path), 0x4000_0000 | k as u32 | (crop as u32) << 29, dv.w, dv.h);
        if !self.bmps.contains_key(&key) {
            let Some(d) = self.decode(path, c, k) else {
                p.fill(r, rgba(0x808080, 60));
                return;
            };
            let (x, y, w, h) = if crop { d.1 } else { (0, 0, d.0.w, d.0.h) };
            let im = if (w, h) == (d.0.w, d.0.h) { d.0.clone() } else { prisma::image::ops::crop(&d.0, x, y, w, h) };
            if self.bmps.len() > 48 {
                self.bmps.retain(|k, _| k.1 & 0x4000_0000 == 0);
            }
            self.bmps.insert(key.clone(), to_bitmap(&im, dv.w, dv.h));
        }
        p.image(&self.bmps[&key], r, 0);
    }

    /// Prima copertina di un fumetto (la prima pagina, intera) per la libreria.
    pub(super) fn draw_page_cover(&mut self, p: &mut Painter, path: &str, r: Rect) {
        let dv = p.dev(r);
        let key = (String::from(path), u32::MAX - 1, dv.w, dv.h);
        if !self.bmps.contains_key(&key) {
            let Some(c) = self.item(path).and_then(|i| self.items[i].comic.clone()) else { return };
            let Some(im) = c.pages.first().and_then(|b| prisma::image::decode(b).ok()) else { return };
            // le strisce lunghe: solo la cima, nelle proporzioni della copertina
            let im = if im.h > im.w * 2 { prisma::image::ops::crop(&im, 0, 0, im.w, im.w * 3 / 2) } else { im };
            if self.bmps.len() > 64 {
                self.bmps.clear();
            }
            self.bmps.insert(key.clone(), to_bitmap(&im, dv.w, dv.h));
        }
        p.image(&self.bmps[&key], r, 3);
    }

    /// Gruppi di pagine per la finestra attuale.
    fn spreads(&self, path: &str, c: &comics::Comic, wide_view: bool) -> Vec<Vec<usize>> {
        let wide: Vec<bool> = (0..c.pages.len()).map(|k| {
            let (w, h) = self.page_size(path, c, k);
            w > h
        }).collect();
        comics::spreads(&wide, self.doc.comic.double && wide_view && self.mode().paged(), self.doc.comic.cover)
    }

    pub(super) fn draw_comic(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        let Some((path, c)) = self.comic() else { return self.close_book() };
        self.narrow = r.w < 520;
        let pr = self.doc.comic;
        let bg = rgb(lib::BACKGROUNDS[pr.bg as usize % 3].1);
        let fg = if pr.bg == 2 { rgb(0x1D1D1F) } else { rgb(0xF2F2F4) };
        let bar_h = if self.cr.hide { 0 } else if self.narrow { 34 } else { 52 };
        let a = Rect::new(r.x, r.y, r.w, r.h - bar_h);
        p.fill(r, bg);
        self.cr.view = a;
        self.page_r = a;
        let mode = self.mode();
        let n = c.pages.len();
        self.cr.page = self.cr.page.min(n.saturating_sub(1));
        let z = self.cr.zoom.max(100);
        let old = p.clip_to(a);
        if mode == Mode::Webtoon {
            // striscia continua: larghezza fissa, le pagine una sotto l'altra senza bordi
            let w = (if pr.fit == 0 { a.w.min(a.h * 9 / 10).max(a.w.min(720)) } else { a.w }) * z / 100;
            let w = w.min(a.w * z / 100);
            let hs: Vec<i32> = (0..n).map(|k| {
                let (iw, ih) = self.page_size(&path, &c, k);
                (ih as i64 * w as i64 / iw.max(1) as i64) as i32
            }).collect();
            let tops: Vec<i32> = hs.iter().scan(0, |t, h| Some((*t, *t += h).0)).collect();
            let total: i32 = hs.iter().sum();
            if self.cr.scroll < 0 {
                self.cr.scroll = tops.get(self.cr.page).copied().unwrap_or(0);
            }
            self.cr.scroll = self.cr.scroll.clamp(0, (total - a.h).max(0));
            self.cr.total = total;
            self.cr.content = (w, total);
            let x = a.x + (a.w - w) / 2 - if w > a.w { self.cr.panx } else { 0 };
            for k in 0..n {
                let y = a.y + tops[k] - self.cr.scroll;
                if y + hs[k] < a.y || y > a.b() {
                    continue;
                }
                self.draw_page(p, &path, &c, k, Rect::new(x, y, w, hs[k]));
            }
            let at = tops.partition_point(|&t| t <= self.cr.scroll + a.h / 3).saturating_sub(1);
            self.set_page(at, n);
        } else {
            let wide_view = a.w * 10 > a.h * 11 && !self.narrow;
            let sp = self.spreads(&path, &c, wide_view);
            let g = comics::spread_of(&sp, self.cr.page);
            let group = comics::on_screen(&sp[g], mode);
            let sizes: Vec<(i64, i64)> = group.iter().map(|&k| {
                let (w, h) = self.page_size(&path, &c, k);
                (w.max(1) as i64, h.max(1) as i64)
            }).collect();
            // larghezza totale con le pagine alte `h`
            let sumw = |h: i64| sizes.iter().map(|(w, ih)| w * h / ih).sum::<i64>();
            let mut fit = Fit::from(pr.fit);
            if pr.zoom_wide && group.len() == 1 && sizes[0].0 > sizes[0].1 {
                fit = Fit::Height; // pagina doppia a tutta altezza, da scorrere di lato
            }
            let (aw, ah) = (a.w as i64, a.h as i64);
            let h = match fit {
                Fit::Screen => ah.min(aw * ah / sumw(ah).max(1)),
                Fit::Height => ah,
                Fit::Width => aw * ah / sumw(ah).max(1),
                Fit::Original => sizes.iter().map(|s| s.1).max().unwrap_or(ah) * 256 / p.s.max(1) as i64,
            } * z as i64 / 100;
            let cw = sumw(h) as i32;
            let ch = h as i32;
            self.cr.content = (cw, ch);
            self.cr.panx = if cw > a.w { self.cr.panx.clamp(0, cw - a.w) } else { 0 };
            self.cr.scroll = if ch > a.h { self.cr.scroll.clamp(0, ch - a.h) } else { 0 };
            let mut x = if cw > a.w { a.x - self.cr.panx } else { a.x + (a.w - cw) / 2 };
            let y = if ch > a.h { a.y - self.cr.scroll } else { a.y + (a.h - ch) / 2 };
            for (j, &k) in group.iter().enumerate() {
                let w = (sizes[j].0 * h / sizes[j].1) as i32;
                let pr_ = Rect::new(x, y, w, ch);
                p.shadow(pr_, 0, 12, 2, rgba(0, 70));
                self.draw_page(p, &path, &c, k, pr_);
                x += w;
            }
            if group.len() == 2 {
                // piega al centro delle due pagine
                let gx = a.x + if cw > a.w { -self.cr.panx } else { (a.w - cw) / 2 } + (sizes[0].0 * h / sizes[0].1) as i32;
                for i in 0..12 {
                    p.fill(Rect::new(gx - 12 + i, y, 1, ch), rgba(0, (i * i / 3) as u8));
                    p.fill(Rect::new(gx + i, y, 1, ch), rgba(0, ((12 - i) * (12 - i) / 4) as u8));
                }
            }
        }
        p.restore(old);
        // indicatore discreto quando le barre sono nascoste
        let label = self.page_label(n);
        if self.cr.hide {
            let tw = p.text_w(th.fs_small, &label) + 20;
            let pr_ = Rect::new(a.cx() - tw / 2, a.b() - th.fs_small - 22, tw, th.fs_small + 10);
            p.rrect(pr_, pr_.h / 2, rgba(0, 150));
            p.text_center(pr_, th.fs_small, &label, rgb(0xFFFFFF), Weight::Medium);
        } else {
            self.draw_comic_bar(cx, p, Rect::new(r.x, a.b(), r.w, bar_h), n, &label, fg, bg);
        }
        if self.cr.settings {
            self.draw_comic_settings(cx, p, r);
        }
    }

    fn page_label(&self, n: usize) -> String {
        match self.comic() {
            Some((path, c)) if self.mode().paged() => {
                let sp = self.spreads(&path, &c, self.cr.view.w * 10 > self.cr.view.h * 11 && !self.narrow);
                let g = &sp[comics::spread_of(&sp, self.cr.page)];
                if g.len() == 2 { format!("{}–{} di {n}", g[0] + 1, g[1] + 1) } else { format!("{} di {n}", g[0] + 1) }
            }
            _ => format!("{} di {n}", self.cr.page + 1),
        }
    }

    /// Barra in basso: capitolo prima e dopo, cursore delle pagine (al contrario nei manga).
    #[allow(clippy::too_many_arguments)]
    fn draw_comic_bar(&mut self, cx: &mut Ctx, p: &mut Painter, br: Rect, n: usize, label: &str, fg: Color, bg: Color) {
        let th = *cx.th;
        p.fill(br, mix(bg, fg, 18));
        p.fill(Rect::new(br.x, br.y, br.w, 1), fade(fg, 30));
        let k = br.h * 5 / 10;
        let rtl = self.mode() == Mode::Rtl;
        for (d, sym, x) in [(-1, Sym::Prev, br.x + 12), (1, Sym::Next, br.r() - 12 - k)] {
            let has = self.sibling(d).is_some();
            let r = Rect::new(x, br.y + (br.h - k) / 2, k, k);
            draw_sym(p, cx.icons, sym, r.inset(2), if has { fg } else { fade(fg, 60) });
            if has {
                self.hits.push((r, Hit::CNav(d)));
            }
        }
        let lw = if self.narrow { 0 } else { p.text_w(th.fs_small, "000–000 di 000") + 16 };
        let track = Rect::new(br.x + k + 30, br.y + br.h / 2 - 2, br.w - 2 * k - 60 - lw, 4);
        self.cr.slider = track.inset_xy(0, -10);
        p.rrect(track, 2, fade(fg, 60));
        let frac = if n > 1 { self.cr.page as i32 * 1000 / (n as i32 - 1) } else { 1000 };
        let px = if rtl { track.r() - track.w * frac / 1000 } else { track.x + track.w * frac / 1000 };
        let (fx, fw) = if rtl { (px, track.r() - px) } else { (track.x, px - track.x) };
        p.rrect(Rect::new(fx, track.y, fw.max(4), 4), 2, th.accent);
        p.shadow(Rect::new(px - 7, track.cy() - 7, 14, 14), 7, 3, 1, rgba(0, 90));
        p.circle(px, track.cy(), 7, rgb(0xFFFFFF));
        self.hits.push((self.cr.slider, Hit::CSlider));
        if lw > 0 {
            p.text(track.r() + 16, br.y + (br.h - th.fs_small * 5 / 4) / 2, th.fs_small, label, fg);
        }
    }

    fn draw_comic_settings(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        let pr = self.doc.comic;
        // sugli schermi bassi due colonne: modo, adattamento e sfondo a sinistra, il resto a destra
        let left = 12 + 2 * (th.fs_small + 6 + th.row_h + 10) + 2 + th.row_h + 12;
        let right = 4 * (th.row_h + 4) + 8;
        let two = left + right > r.h - 12 && r.w >= 440;
        let w = if two { (r.w - 16).min(620) } else { 330.min(r.w - 16) };
        let h = if two { left.max(right + 20) } else { left + right }.min(r.h - 12);
        let pr_r = Rect::new(r.r() - w - 8, r.y + 6, w, h);
        popover(p, pr_r, &th);
        let old = p.clip_to(pr_r);
        let iw = if two { (pr_r.w - 42) / 2 } else { pr_r.w - 28 };
        let mut x = pr_r.x + 14;
        let mut y = pr_r.y + 12;
        let lab = |p: &mut Painter, x: i32, y: i32, t: &str| p.text_m(x, y, th.fs_small, t, th.text2);
        lab(p, x, y, "LETTURA (QUESTA SERIE)");
        y += th.fs_small + 6;
        let seg = Rect::new(x, y, iw, th.row_h);
        ui::segmented_text(p, seg, &MODES, self.mode() as usize, &th);
        for i in 0..4 {
            self.hits.push((ui::seg_rect(seg, 4, i), Hit::CSet(0, i as u8)));
        }
        y += th.row_h + 10;
        lab(p, x, y, "ADATTA");
        y += th.fs_small + 6;
        let seg = Rect::new(x, y, iw, th.row_h);
        ui::segmented_text(p, seg, &comics::FITS, pr.fit as usize, &th);
        for i in 0..4 {
            self.hits.push((ui::seg_rect(seg, 4, i), Hit::CSet(1, i as u8)));
        }
        y += th.row_h + 12;
        // sfondo e zoom sulla stessa riga
        p.text(x, y + (th.row_h - th.fs * 5 / 4) / 2, th.fs, "Sfondo", th.text);
        for (i, b) in lib::BACKGROUNDS.iter().enumerate() {
            let cr = Rect::new(x + 62 + i as i32 * (th.row_h + 4), y, th.row_h, th.row_h);
            p.circle(cr.cx(), cr.cy(), th.row_h / 2 - 3, rgb(b.1));
            p.ring(cr.cx(), cr.cy(), th.row_h / 2 - 3, 1, th.sep);
            if pr.bg as usize == i {
                p.ring(cr.cx(), cr.cy(), th.row_h / 2 - 1, 2, th.accent);
            }
            self.hits.push((cr, Hit::CSet(2, i as u8)));
        }
        let zw = 118.min(iw - 62 - 3 * (th.row_h + 4) - 8);
        let zr = Rect::new(x + iw - zw, y, zw, th.row_h);
        p.rrect(zr, 7, th.sel_soft);
        for (d, sym, bx) in [(0u8, Sym::Minus, zr.x), (2, Sym::Plus, zr.r() - th.row_h)] {
            let b = Rect::new(bx, zr.y, th.row_h, th.row_h);
            draw_sym(p, cx.icons, sym, b.inset(8), th.text);
            self.hits.push((b, Hit::CSet(7, d)));
        }
        let zt = Rect::new(zr.x + th.row_h, zr.y, zr.w - 2 * th.row_h, zr.h);
        p.text_center(zt, th.fs, &format!("{}%", self.cr.zoom.max(100)), th.text, Weight::Medium);
        self.hits.push((zt, Hit::CSet(7, 1)));
        y += th.row_h + 12;
        if two {
            (x, y) = (x + iw + 14, pr_r.y + 12);
        }
        for (k, (t, on)) in [("Due pagine affiancate", pr.double), ("Copertina da sola", pr.cover), ("Rifila i margini bianchi", pr.crop), ("Pagine doppie a tutta altezza", pr.zoom_wide)].into_iter().enumerate() {
            p.text_fit(x, y + (th.row_h - th.fs * 5 / 4) / 2, th.fs, t, th.text, iw - 44, Weight::Regular);
            ui::toggle(p, Rect::new(x + iw - 36, y, 36, th.row_h), on, &th);
            self.hits.push((Rect::new(x, y, iw, th.row_h), Hit::CSet(3 + k as u8, 0)));
            y += th.row_h + 4;
        }
        p.restore(old);
    }

    /// Ricorda la pagina (e «letto» all'ultima).
    fn set_page(&mut self, k: usize, n: usize) {
        let Some(path) = self.open.clone() else { return };
        self.cr.page = k.min(n.saturating_sub(1));
        let pg = self.cr.page as u32;
        if let Ok(b) = self.doc.find(&path) {
            if b.pos != pg || (pg + 1 == n as u32 && !b.done) {
                b.pos = pg;
                if pg + 1 == n as u32 {
                    (b.done, b.want) = (true, false);
                }
                self.dirty = true;
            }
        }
    }

    /// Avanti (`d` > 0) o indietro di un gruppo di pagine; oltre la fine il capitolo dopo.
    pub(super) fn comic_turn(&mut self, d: i32) {
        let Some((path, c)) = self.comic() else { return };
        let n = c.pages.len();
        let mode = self.mode();
        let a = self.cr.view;
        if mode == Mode::Webtoon {
            let before = self.cr.scroll;
            self.cr.scroll = (self.cr.scroll + d * a.h * 85 / 100).clamp(0, (self.cr.total - a.h).max(0));
            if self.cr.scroll == before {
                self.chapter_edge(d, n);
            }
            return;
        }
        // pagina più alta o larga della finestra: prima si scorre
        let (cw, ch) = self.cr.content;
        if ch > a.h && ((d > 0 && self.cr.scroll < ch - a.h) || (d < 0 && self.cr.scroll > 0)) {
            self.cr.scroll += d * a.h * 85 / 100;
            return;
        }
        let rtl = mode == Mode::Rtl;
        if cw > a.w && ((d > 0) != rtl && self.cr.panx < cw - a.w || (d > 0) == rtl && self.cr.panx > 0) {
            self.cr.panx += if (d > 0) != rtl { a.w * 85 / 100 } else { -a.w * 85 / 100 };
            return;
        }
        let sp = self.spreads(&path, &c, a.w * 10 > a.h * 11 && !self.narrow);
        let g = comics::spread_of(&sp, self.cr.page) as i32 + d;
        if g < 0 || g >= sp.len() as i32 {
            return self.chapter_edge(d, n);
        }
        let to = sp[g as usize][0];
        self.set_page(if d > 0 { *sp[g as usize].last().unwrap() } else { to }, n);
        self.cr.page = to;
        // la pagina nuova parte dall'inizio: in alto, e a destra nei manga
        self.cr.scroll = if d > 0 { 0 } else { i32::MAX };
        self.cr.panx = if rtl == (d > 0) { i32::MAX } else { 0 };
    }

    /// Oltre l'ultima pagina: capitolo dopo (o prima, all'indietro).
    fn chapter_edge(&mut self, d: i32, n: usize) {
        if d > 0 {
            self.set_page(n - 1, n);
        }
        if let Some(i) = self.sibling(d) {
            let p = self.items[i].path.clone();
            if d < 0 {
                if let Ok(b) = self.doc.find(&p) {
                    b.pos = b.len.saturating_sub(1);
                }
            } else if let Ok(b) = self.doc.find(&p) {
                b.pos = 0;
            }
            self.open = Some(p.clone());
            self.doc.touch(&p);
            self.dirty = true;
            self.open_comic();
        }
    }

    pub(super) fn comic_toolbar(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        let b = (th.title_h * 7 / 10).max(18);
        let y = r.y + (r.h - b) / 2;
        let mut x = r.x + 8;
        let mut rx = r.r() - 8;
        let tool = |s: &mut Self, p: &mut Painter, cx: &mut Ctx, rr: Rect, sym: Sym, on: bool, id: u8, col: Color| {
            if rr.contains(s.mouse.0, s.mouse.1) && !on {
                p.rrect(rr, 6, th.hover);
            }
            if on {
                p.rrect(rr, 6, th.sel_soft);
            }
            draw_sym(p, cx.icons, sym, rr.centered(b * 60 / 100, b * 60 / 100), col);
            s.hits.push((rr, Hit::Tool(id)));
        };
        tool(self, p, cx, Rect::new(x, y, b, b), Sym::Back, false, 40, th.text);
        x += b + 8;
        let marked = self.comic().is_some_and(|(path, _)| self.doc.get(&path).is_some_and(|bk| bk.marks.contains(&(self.cr.page as u32))));
        for (sym, id, on, col) in [(Sym::Sliders, 41u8, self.cr.settings, th.text), (if marked { Sym::BookmarkFull } else { Sym::Bookmark }, 42, false, if marked { rgb(0xE5484D) } else { th.text }), (Sym::Fullscreen, 43, self.cr.hide, th.text)] {
            rx -= b + 4;
            tool(self, p, cx, Rect::new(rx, y, b, b), sym, on, id, col);
        }
        let Some((path, c)) = self.comic() else { return };
        let series = if c.series.is_empty() { String::new() } else { format!("{} · ", c.series) };
        let t = format!("{series}{}", self.doc.get(&path).map_or(c.title.clone(), |b| b.title.clone()));
        let tw = p.text_w_ex(th.fs, &t, Face::Ui, Weight::Medium).min(rx - x - 16);
        let tx = ((r.x + r.r()) / 2 - tw / 2).clamp(x + 8, (rx - 8 - tw).max(x + 8));
        p.text_fit(tx, r.y + (r.h - th.fs * 5 / 4) / 2, th.fs, &t, th.text, rx - 8 - tx, Weight::Medium);
    }

    pub(super) fn comic_tool(&mut self, _cx: &mut Ctx, t: u8) {
        match t {
            40 => self.close_book(),
            41 => self.cr.settings = !self.cr.settings,
            42 => {
                let pg = self.cr.page as u32;
                if let Some(b) = self.book_mut() {
                    b.toggle_mark(pg);
                }
            }
            43 => self.cr.hide = !self.cr.hide,
            _ => {}
        }
    }

    /// Clic nel lettore: lati per voltare (nel verso del fumetto), centro per le barre.
    pub(super) fn comic_click(&mut self, x: i32) {
        let a = self.cr.view;
        if self.cr.settings {
            self.cr.settings = false;
        } else if x < a.x + a.w * 3 / 10 {
            self.comic_turn(comics::step(self.mode(), true));
        } else if x > a.r() - a.w * 3 / 10 {
            self.comic_turn(comics::step(self.mode(), false));
        } else {
            self.cr.hide = !self.cr.hide;
        }
    }

    pub(super) fn comic_hit(&mut self, cx: &mut Ctx, h: Hit, x: i32) {
        match h {
            Hit::CNav(d) => {
                if let Some(i) = self.sibling(d) {
                    if let Ok(b) = self.doc.find(&self.items[i].path.clone()) {
                        b.pos = 0;
                    }
                    self.read(cx.fs, i);
                }
            }
            Hit::CSlider => {
                let Some((_, c)) = self.comic() else { return };
                let n = c.pages.len();
                let s = self.cr.slider;
                let mut f = ui::slider_value(s, x);
                if self.mode() == Mode::Rtl {
                    f = 1000 - f;
                }
                let k = ((f as usize * (n.max(1) - 1) + 500) / 1000).min(n - 1);
                self.set_page(k, n);
                (self.cr.scroll, self.cr.panx) = (-1, 0);
                if self.mode() != Mode::Webtoon {
                    self.cr.scroll = 0;
                }
                self.cr.press = Some((x, 0, -1, -1));
            }
            Hit::CSet(k, v) => {
                let c = &mut self.doc.comic;
                match k {
                    0 => {
                        if let Some(path) = self.open.clone() {
                            self.doc.series_mut(&comics::series_key(&path)).mode = Some(v);
                            self.cr.scroll = -1;
                        }
                    }
                    1 => (c.fit, self.cr.zoom) = (v, 100),
                    2 => c.bg = v,
                    3 => c.double = !c.double,
                    4 => c.cover = !c.cover,
                    5 => c.crop = !c.crop,
                    6 => c.zoom_wide = !c.zoom_wide,
                    _ => self.cr.zoom = match v {
                        0 => (self.cr.zoom - 25).max(100),
                        2 => (self.cr.zoom + 25).min(400),
                        _ => 100,
                    },
                }
                self.dirty = true;
            }
            _ => {}
        }
    }

    pub(super) fn comic_key(&mut self, k: Key, m: Mods) -> bool {
        let mode = self.mode();
        match k {
            Key::Left => self.comic_turn(comics::step(mode, true)),
            Key::Right => self.comic_turn(comics::step(mode, false)),
            Key::Up | Key::PgUp => self.comic_turn(-1),
            Key::Down | Key::PgDn | Key::Char(' ') => self.comic_turn(if m.shift { -1 } else { 1 }),
            Key::Home => {
                self.set_page(0, usize::MAX);
                self.cr.scroll = -1;
            }
            Key::End => {
                let n = self.comic().map_or(1, |c| c.1.pages.len());
                self.set_page(n - 1, n);
                self.cr.scroll = -1;
            }
            Key::Char('+' | '=') => self.cr.zoom = (self.cr.zoom + 25).min(400),
            Key::Char('-') => self.cr.zoom = (self.cr.zoom - 25).max(100),
            Key::Char('0') => self.cr.zoom = 100,
            Key::Char('b' | 'B') => self.comic_tool_mark(),
            Key::Char('f' | 'F') => self.cr.hide = !self.cr.hide,
            Key::Esc if self.cr.settings => self.cr.settings = false,
            Key::Esc => self.close_book(),
            _ => return false,
        }
        if self.cr.scroll < 0 && mode != Mode::Webtoon {
            self.cr.scroll = 0;
        }
        true
    }

    fn comic_tool_mark(&mut self) {
        let pg = self.cr.page as u32;
        if let Some(b) = self.book_mut() {
            b.toggle_mark(pg);
        }
    }

    pub(super) fn comic_wheel(&mut self, d: i32) {
        let a = self.cr.view;
        let (_, ch) = self.cr.content;
        if self.mode() == Mode::Webtoon {
            self.cr.scroll = (self.cr.scroll - d * 60).clamp(0, (self.cr.total - a.h).max(0));
        } else if ch > a.h && !((d < 0 && self.cr.scroll >= ch - a.h) || (d > 0 && self.cr.scroll <= 0)) {
            self.cr.scroll = (self.cr.scroll - d * 60).clamp(0, ch - a.h);
        } else {
            self.comic_turn(if d > 0 { -1 } else { 1 });
            if d > 0 {
                self.cr.scroll = i32::MAX;
            }
        }
    }

    /// Trascinamento: sposta la pagina ingrandita (o la striscia), o il cursore delle pagine.
    pub(super) fn comic_drag(&mut self, x: i32, y: i32) {
        let Some((x0, y0, px, sy)) = self.cr.press else { return };
        if px < 0 {
            // cursore delle pagine
            return self.comic_hit_slider(x);
        }
        if (x - x0).abs() + (y - y0).abs() > 4 {
            self.cr.moved = true;
        }
        self.cr.panx = px - (x - x0);
        self.cr.scroll = sy - (y - y0);
    }

    fn comic_hit_slider(&mut self, x: i32) {
        let Some((_, c)) = self.comic() else { return };
        let n = c.pages.len();
        let mut f = ui::slider_value(self.cr.slider, x);
        if self.mode() == Mode::Rtl {
            f = 1000 - f;
        }
        self.set_page(((f as usize * (n.max(1) - 1) + 500) / 1000).min(n - 1), n);
        self.cr.scroll = if self.mode() == Mode::Webtoon { -1 } else { 0 };
    }

    /// Pagine dopo quella che si legge, decodificate prima che servano (una per volta).
    pub(super) fn comic_preload(&mut self) -> bool {
        let Some((path, c)) = self.comic() else { return false };
        let n = c.pages.len();
        for k in self.cr.page..(self.cr.page + 4).min(n) {
            if !self.cr.decoded.contains_key(&(path.clone(), k)) {
                self.decode(&path, &c, k);
                return true;
            }
        }
        false
    }

    /// Clic nelle viste dei fumetti.
    pub(super) fn comics_hit(&mut self, cx: &mut Ctx, h: Hit) {
        match h {
            Hit::Series(k) => {
                if let Some(s) = self.series_list().get(k) {
                    (self.series, self.scroll) = (Some(s.key.clone()), 0);
                }
            }
            Hit::SeriesBack => (self.series, self.scroll) = (None, 0),
            Hit::Chapter(i) => self.read(cx.fs, i),
            Hit::Cat(k) => self.cat = k.checked_sub(1).and_then(|k| self.doc.cats.get(k).cloned()),
            Hit::NewCat => self.new_cat = Some(TextField::default()),
            Hit::SerCat(k) => {
                if let (Some(key), Some(c)) = (self.series.clone(), self.doc.cats.get(k).cloned()) {
                    let on = !self.doc.series.iter().any(|x| x.key == key && x.cats.contains(&c));
                    let _ = self.doc.set_category(&key, &c, on);
                    self.dirty = true;
                }
            }
            Hit::SerMode(m) => {
                if let Some(key) = self.series.clone() {
                    self.doc.series_mut(&key).mode = m.checked_sub(1);
                    self.dirty = true;
                }
            }
            Hit::ReadAll => {
                if let Some(s) = self.series.clone().and_then(|k| self.all_series().into_iter().find(|s| s.key == k)) {
                    for i in s.chapters {
                        let p = self.items[i].path.clone();
                        let _ = self.doc.set_collection(&p, "Finiti", true);
                    }
                    self.dirty = true;
                }
            }
            Hit::Src(k) => {
                self.ex.src = k;
                self.ex.thumbs.clear();
                let s = self.source().start();
                self.open_feed(&s, false);
            }
            Hit::SrcAdd => self.ex.form = Some((0, TextField::default(), TextField::default(), 0)),
            Hit::SrcKind(k) => {
                if let Some(f) = &mut self.ex.form {
                    f.0 = k;
                }
            }
            Hit::SrcField(k) => {
                if let Some(f) = &mut self.ex.form {
                    f.3 = k;
                }
            }
            Hit::SrcCancel => self.ex.form = None,
            Hit::SrcSave => self.save_source(),
            Hit::FeedBack => {
                self.ex.stack.pop();
                self.scroll = 0;
            }
            Hit::FeedSearch => self.ex.typing = true,
            Hit::Entry(k) => {
                if let Some(u) = self.ex.stack.last().and_then(|f| f.1.entries.get(k)).and_then(|e| e.navigation()).map(|l| l.href.clone()) {
                    self.open_feed(&u, true);
                }
            }
            Hit::Get(k) => {
                let Some(e) = self.ex.stack.last().and_then(|f| f.1.entries.get(k)).cloned() else { return };
                let Some(l) = e.acquisition() else { return };
                let dest = opds::destination(&l.href);
                if let Some(i) = self.items.iter().position(|it| it.path.ends_with(&dest)) {
                    return self.read(cx.fs, i);
                }
                self.ex.queue.push(&e.title, &l.href);
            }
            Hit::ClearDone => self.ex.queue.items.retain(|d| d.state == opds::State::Waiting),
            Hit::DlOpen(k) => {
                if let Some(d) = self.ex.queue.items.get(k) {
                    let dest = d.dest.clone();
                    self.refresh(cx.fs);
                    if let Some(i) = self.items.iter().position(|it| it.path.ends_with(&dest)) {
                        self.read(cx.fs, i);
                    }
                }
            }
            _ => {}
        }
    }

    fn save_source(&mut self) {
        let Some((k, name, url, _)) = self.ex.form.take() else { return };
        let url = url.text.trim().replace(['\t', '\n'], "");
        if url.is_empty() {
            self.ex.form = Some((k, name, TextField::default(), 1));
            return;
        }
        let kind = ["OPDS", "Komga", "Kavita"][k as usize % 3];
        let name = if name.text.trim().is_empty() { String::from(kind) } else { name.text.trim().replace('\t', " ") };
        self.doc.sources.push((kind.into(), name, url));
        self.ex.src = self.doc.sources.len();
        self.dirty = true;
        let s = self.source().start();
        self.open_feed(&s, false);
    }

    /// Tasti nei campi delle viste dei fumetti (categoria nuova, fonte, ricerca nel catalogo).
    pub(super) fn comics_typing(&mut self, k: Key, m: Mods) -> bool {
        if let Some(f) = self.new_cat.as_mut() {
            match k {
                Key::Enter => {
                    let n = f.text.trim().replace(['|', '\t'], " ");
                    if !n.is_empty() && !self.doc.cats.contains(&n) {
                        self.doc.cats.push(n.clone());
                        self.cat = Some(n);
                        self.dirty = true;
                    }
                    self.new_cat = None;
                }
                Key::Esc => self.new_cat = None,
                _ => _ = f.key(k, m),
            }
            return true;
        }
        if let Some(f) = self.ex.form.as_mut() {
            match k {
                Key::Esc => self.ex.form = None,
                Key::Enter => self.save_source(),
                Key::Tab => f.3 ^= 1,
                _ => _ = if f.3 == 0 { f.1.key(k, m) } else { f.2.key(k, m) },
            }
            return true;
        }
        if self.ex.typing {
            match k {
                Key::Esc => self.ex.typing = false,
                Key::Enter => {
                    self.ex.typing = false;
                    let q = self.ex.query.text.clone();
                    if let Some(u) = self.ex.stack.last().and_then(|f| f.1.search(&q)) {
                        self.open_feed(&u, true);
                    }
                }
                _ => _ = self.ex.query.key(k, m),
            }
            return true;
        }
        false
    }

    pub(super) fn comics_typing_active(&self) -> bool {
        self.new_cat.is_some() || self.ex.form.is_some() || self.ex.typing
    }
}
