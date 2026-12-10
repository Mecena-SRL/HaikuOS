//! Esplora: le sorgenti di fumetti e manga come in Komikku (solo le idee), a modo nostro.
//!  - Sorgenti: la lista filtrata per lingua (italiano per primo), con il tipo (ufficiale,
//!    tuo server, catalogo) e lo stato; «Impostazioni» apre la pagina Sorgenti.
//!  - Sorgenti (impostazioni): accese o spente, lingua dei capitoli, contenuti per adulti,
//!    risparmio dati, indirizzo e credenziali dei tuoi server.
//!  - Sorgente: sezioni (In italiano, Popolari, Novità), ricerca, griglia delle copertine.
//!  - Manga: scheda, «Segui» per le Novità, capitoli con crediti e download.
//!  - Download: la coda dei capitoli, una richiesta per volta con le pause chieste dall'API.
//! La logica sta in `suite::biblioteca::servers`; qui c'è la rete vera (HTTPS della scrivania).
use super::*;
use crate::apps::web::Net;
use alloc::boxed::Box;
use suite::biblioteca::servers::{self, Chapter, Get, JobState, Jobs, Kind as SKind, Manga, Server};
use web::http::{Client, Request};

/// Stato di Esplora.
#[derive(Default)]
pub(super) struct Explore {
    /// 0 sorgenti, 1 impostazioni, 2 sorgente, 3 manga.
    pub view: u8,
    pub server: String,
    pub sec: usize,
    pub list: Vec<Manga>,
    pub page: u32,
    pub more: bool,
    pub manga: Option<Manga>,
    pub chapters: Vec<Chapter>,
    pub err: Option<String>,
    pub jobs: Jobs,
    pub thumbs: BTreeMap<String, Option<Bitmap>>,
    /// Copertine da scaricare in rete, una per tick.
    pub want: Vec<(String, Get)>,
    pub query: TextField,
    pub typing: bool,
    /// Sorgente aperta nelle impostazioni e campo attivo (0 indirizzo, 1 utente, 2 password, 3 chiave).
    pub open: Option<usize>,
    pub field: Option<u8>,
    /// Risposte registrate al posto della rete (anteprime, prove).
    pub recorded: bool,
    /// Dopo il download apre il file.
    pub read_after: Option<String>,
    /// Serie seguite ancora da controllare.
    pub checking: Vec<usize>,
    client: Option<Client<Net>>,
}

impl Explore {
    pub fn typing(&self) -> bool {
        self.typing || self.field.is_some()
    }
}

/// La rete della scrivania (o le risposte registrate): GET con intestazioni.
fn fetch(rec: bool, client: &mut Option<Client<Net>>, g: &Get) -> Result<Vec<u8>, String> {
    if rec {
        return servers::recorded(g);
    }
    if g.url.starts_with("demo:") {
        return servers::offline(g);
    }
    let url = web::url::Url::parse(&g.url).map_err(|_| format!("Indirizzo non valido: {}", g.url))?;
    let mut req = Request::get(url);
    req.headers.set("Accept", "*/*");
    for (k, v) in &g.headers {
        req.headers.set(k, v);
    }
    let r = client.get_or_insert_with(|| Client::new(Net)).send(req).map_err(|e| match e {
        web::http::HttpError::Transport(t) => format!("Rete: {t}"),
        e => format!("Rete: {e:?}"),
    })?;
    match r.status {
        200..=299 => Ok(r.body),
        401 | 403 => Err(format!("Accesso negato ({}): controlla utente, password o chiave.", r.status)),
        429 => Err("Troppe richieste: la sorgente chiede di aspettare un po'.".into()),
        s => Err(format!("Il server risponde {s}.")),
    }
}

fn kind_label(k: SKind) -> &'static str {
    match k {
        SKind::Official => "Ufficiale",
        SKind::Mine => "Il tuo server",
        SKind::Catalog => "Catalogo aperto",
        SKind::Demo => "Prova, senza rete",
    }
}

fn lang_label(i: &servers::Info) -> String {
    if i.langs.contains(&"multi") {
        "Italiano e altre lingue".into()
    } else {
        i.langs.iter().map(|l| servers::LANGS.iter().find(|x| x.0 == *l).map_or(*l, |x| x.1)).collect::<Vec<_>>().join(", ")
    }
}

/// Colore della sorgente (per la tessera con le iniziali).
fn tint(id: &str) -> u32 {
    match id {
        "mangadex" => 0xFF6740,
        "prova" => 0x8E6CEF,
        "gutenberg" => 0x2F7D4F,
        "komga" => 0x005ED3,
        "kavita" => 0x4AC694,
        "suwayomi" => 0x1D2939,
        _ => 0x6E6E73,
    }
}

impl Biblioteca {
    fn srv(&self) -> Option<Box<dyn Server>> {
        servers::server(&self.ex.server)
    }

    fn net(&mut self, g: &Get) -> Result<Vec<u8>, String> {
        fetch(self.ex.recorded, &mut self.ex.client, g)
    }

    /// Carica una sezione (o la ricerca) della sorgente aperta; `more` aggiunge la pagina dopo.
    pub(super) fn load_list(&mut self, more: bool) {
        let Some(srv) = self.srv() else { return };
        let st = self.doc.settings(&self.ex.server);
        if !more {
            (self.ex.page, self.ex.list, self.scroll) = (0, Vec::new(), 0);
        } else {
            self.ex.page += 1;
        }
        let (rec, page) = (self.ex.recorded, self.ex.page);
        let q = String::from(self.ex.query.text.trim());
        let sec = servers::SECTIONS[self.ex.sec.min(2)].0;
        let client = &mut self.ex.client;
        let mut f = |g: &Get| fetch(rec, client, g);
        let r = if q.is_empty() { srv.browse(&st, sec, page, &mut f) } else { srv.search(&st, &q, page, &mut f) };
        match r {
            Ok(l) => {
                self.ex.more = l.len() >= 20;
                self.ex.list.extend(l);
                self.ex.err = None;
            }
            Err(e) => (self.ex.err, self.ex.more) = (Some(e), false),
        }
    }

    /// Apre una sorgente.
    pub(super) fn open_server(&mut self, id: &str) {
        let Some(srv) = servers::server(id) else { return };
        let i = srv.info();
        if i.needs_url && self.doc.settings(id).url.is_empty() {
            // da configurare: si apre la sua scheda nelle impostazioni
            self.ex.view = 1;
            self.ex.open = servers::IDS.iter().position(|x| *x == id);
            self.ex.field = Some(0);
            return;
        }
        (self.ex.view, self.ex.server, self.ex.query) = (2, id.into(), TextField::default());
        // la sezione «In italiano» solo se la sorgente ha più lingue
        self.ex.sec = if i.langs.contains(&"multi") && i.id != "suwayomi" { 0 } else { 1 };
        self.load_list(false);
    }

    /// Apre la scheda di un manga della lista.
    pub(super) fn open_manga(&mut self, k: usize) {
        let (Some(srv), Some(m)) = (self.srv(), self.ex.list.get(k).cloned()) else { return };
        let st = self.doc.settings(&self.ex.server);
        let rec = self.ex.recorded;
        let client = &mut self.ex.client;
        let mut f = |g: &Get| fetch(rec, client, g);
        // la scheda completa, se la sorgente ne ha una (altrimenti basta quella della lista)
        let full = srv.details(&st, &m.id, &mut f).ok().filter(|d| !d.title.is_empty());
        let mut man = full.unwrap_or(m.clone());
        if man.cover.is_empty() {
            man.cover = m.cover.clone();
        }
        if man.title.is_empty() {
            man.title = m.title.clone();
        }
        match srv.chapters(&st, &man.id, &mut f) {
            Ok(c) => (self.ex.chapters, self.ex.err) = (c, None),
            Err(e) => (self.ex.chapters, self.ex.err) = (Vec::new(), Some(e)),
        }
        (self.ex.manga, self.ex.view, self.scroll) = (Some(man), 3, 0);
    }

    /// Copertina (dalla cache; in rete arriva al tick dopo).
    fn cover(&mut self, srv: &dyn Server, m: &Manga) -> Option<Bitmap> {
        if m.cover.is_empty() {
            return None;
        }
        if let Some(b) = self.ex.thumbs.get(&m.cover) {
            return b.clone();
        }
        let st = self.doc.settings(srv.info().id);
        let g = srv.cover(&st, m)?;
        if self.ex.recorded || g.url.starts_with("demo:") {
            let bm = self.net(&g).ok().and_then(|b| prisma::image::decode(&b).ok()).map(|im| to_bitmap(&im, 160, 240));
            self.ex.thumbs.insert(m.cover.clone(), bm.clone());
            return bm;
        }
        if !self.ex.want.iter().any(|w| w.0 == m.cover) {
            self.ex.want.push((m.cover.clone(), g));
        }
        None
    }

    /// Un passo in rete: una copertina, un controllo degli aggiornamenti o un pezzo di download.
    pub(super) fn download_step(&mut self, fs: &mut Fs, now: u32) -> bool {
        if let Some((key, g)) = self.ex.want.pop() {
            let bm = self.net(&g).ok().and_then(|b| prisma::image::decode(&b).ok()).map(|im| to_bitmap(&im, 160, 240));
            self.ex.thumbs.insert(key, bm);
            return true;
        }
        if let Some(k) = self.ex.checking.pop() {
            self.check_follow(k);
            return true;
        }
        if self.ex.jobs.waiting() == 0 {
            return false;
        }
        let shelf = self.doc.clone();
        let (rec, now_ms) = (self.ex.recorded, self.now as u64);
        let client = &mut self.ex.client;
        let mut done: Option<String> = None;
        let mut save = |j: &servers::Job, b: &[u8]| {
            let books = servers::server(&j.server).is_some_and(|s| s.info().books);
            let root = if books { "Libri" } else { "Fumetti" };
            let mut dir = fs.docs;
            let mut parts = core::iter::once(root).chain(j.dest.split('/')).peekable();
            while let Some(name) = parts.next() {
                if parts.peek().is_none() {
                    match fs.lookup(dir, name) {
                        Some(f) => fs.write(f, b.to_vec()),
                        None => _ = fs.add(dir, name, FKind::Blob(b.to_vec()), b.len() as u64, now),
                    }
                    done = Some(j.dest.clone());
                    return true;
                }
                dir = match fs.lookup(dir, name) {
                    Some(d) => d,
                    None => fs.add(dir, name, FKind::Folder, 0, now),
                };
            }
            false
        };
        let r = self.ex.jobs.step(now_ms, &|id| shelf.settings(id), &mut |g| fetch(rec, client, g), &mut save);
        if let Some(d) = done {
            self.refresh(fs);
            if self.ex.read_after.as_deref() == Some(d.as_str()) {
                self.ex.read_after = None;
                if let Some(i) = self.items.iter().position(|it| it.path.ends_with(&d)) {
                    self.read(fs, i);
                }
            }
        }
        r
    }

    /// Controlla i capitoli nuovi di una serie seguita.
    fn check_follow(&mut self, k: usize) {
        let Some(fw) = self.doc.follows.get(k).cloned() else { return };
        let Some(srv) = servers::server(&fw.server) else { return };
        let st = self.doc.settings(&fw.server);
        let rec = self.ex.recorded;
        let client = &mut self.ex.client;
        if let Ok(ch) = srv.chapters(&st, &fw.id, &mut |g| fetch(rec, client, g)) {
            self.doc.follows[k].update(&ch);
            self.dirty = true;
        }
    }

    /// Mette in coda un capitolo della scheda aperta (`read`: aprilo quando arriva).
    fn get_chapter(&mut self, k: usize, read: bool) {
        let (Some(m), Some(c)) = (self.ex.manga.clone(), self.ex.chapters.get(k).cloned()) else { return };
        let books = self.srv().is_some_and(|s| s.info().books);
        let j = servers::Job::new(&self.ex.server, &m, &c, books);
        let dest = j.dest.clone();
        if self.items.iter().any(|it| it.path.ends_with(&dest)) {
            return;
        }
        self.ex.jobs.push(j);
        if read {
            self.ex.read_after = Some(dest);
        }
    }

    // ------------------------------------------------------------ disegno

    pub(super) fn draw_explore(&mut self, cx: &mut Ctx, p: &mut Painter, a: Rect) -> i32 {
        match self.ex.view {
            1 => self.draw_source_settings(cx, p, a),
            2 => self.draw_server(cx, p, a),
            3 => self.draw_remote_manga(cx, p, a),
            _ => self.draw_sources(cx, p, a),
        }
    }

    fn lang_chips(&mut self, cx: &mut Ctx, p: &mut Painter, x0: i32, y: i32, w: i32, cur: &str, hit: fn(u8) -> Hit) -> i32 {
        let th = *cx.th;
        let (mut x, mut y) = (x0, y);
        for (k, (code, name)) in servers::LANGS.iter().enumerate() {
            let pw = p.text_w(th.fs, name) + 24;
            if x + pw > x0 + w {
                (x, y) = (x0, y + th.row_h + 6);
            }
            let r = Rect::new(x, y, pw, th.row_h);
            let on = *code == cur;
            p.rrect(r, r.h / 2, if on { th.accent } else { th.sel_soft });
            p.text_center(r, th.fs, name, if on { rgb(0xFFFFFF) } else { th.text }, Weight::Medium);
            self.hits.push((r, hit(k as u8)));
            x += pw + 6;
        }
        y + th.row_h
    }

    fn back_title(&mut self, cx: &mut Ctx, p: &mut Painter, x0: i32, y: i32, back: &str, title: &str) -> i32 {
        let th = *cx.th;
        let bw = p.text_w(th.fs, back) + 22;
        let br = Rect::new(x0 - 4, y, bw, th.row_h);
        draw_sym(p, cx.icons, Sym::Back, Rect::new(br.x, br.y + (br.h - 12) / 2, 12, 12), th.accent);
        p.text(br.x + 18, br.y + (br.h - th.fs * 5 / 4) / 2, th.fs, back, th.accent);
        self.hits.push((br, Hit::SrcCancel));
        let y = y + th.row_h + 8;
        p.text_ex(x0, y, th.fs_title * 3 / 2, title, th.text, Face::Ui, Weight::Bold);
        y + th.fs_title * 2 + 6
    }

    fn draw_sources(&mut self, cx: &mut Ctx, p: &mut Painter, a: Rect) -> i32 {
        let th = *cx.th;
        let pad = if self.narrow { 12 } else { 28 };
        let (x0, w) = (a.x + pad, a.w - 2 * pad);
        let mut y = a.y;
        // lingua e impostazioni
        let sw = p.text_w(th.fs, "Sorgenti") + 40;
        let sr = Rect::new(x0 + w - sw, y, sw, th.row_h);
        p.stroke(sr, sr.h / 2, 1, th.sep);
        draw_sym(p, cx.icons, Sym::Sliders, Rect::new(sr.x + 10, sr.y + (sr.h - 14) / 2, 14, 14), th.accent);
        p.text(sr.x + 30, sr.y + (sr.h - th.fs * 5 / 4) / 2, th.fs, "Sorgenti", th.accent);
        self.hits.push((sr, Hit::SrcAdd));
        let lang = self.doc.lang.0.clone();
        y = self.lang_chips(cx, p, x0, y, w - sw - 12, &lang, Hit::SrcKind) + 10;
        p.text_fit(x0, y, th.fs_small, "Solo editori ufficiali, archivi aperti e i tuoi server: niente siti pirata.", th.text2, w, Weight::Regular);
        y += th.fs_small * 2;
        let ids: Vec<(usize, servers::Info)> = servers::IDS.iter().enumerate().filter_map(|(k, id)| servers::server(id).map(|s| (k, s.info()))).filter(|(_, i)| servers::speaks(i, &lang) && self.doc.settings(i.id).on).collect();
        if ids.is_empty() {
            self.empty(cx, p, Rect::new(a.x, y, a.w, 220), Sym::Comic, "Nessuna sorgente in questa lingua", "Scegli un'altra lingua o accendi le sorgenti nelle impostazioni.");
            return y - a.y + 220;
        }
        let cols = if w >= 640 { 2 } else { 1 };
        let cw = (w - (cols - 1) * 14) / cols;
        let ch = (th.row_h * 3).max(78);
        for (n, (k, i)) in ids.iter().enumerate() {
            let r = Rect::new(x0 + (n as i32 % cols) * (cw + 14), y + (n as i32 / cols) * (ch + 12), cw, ch);
            ui::group(p, r, &th);
            if r.contains(self.mouse.0, self.mouse.1) {
                p.rrect(r, 10, th.hover);
            }
            let ir = Rect::new(r.x + 14, r.y + (r.h - 44) / 2, 44, 44);
            p.rrect(ir, 11, rgb(tint(i.id)));
            let ini: String = i.name.split_whitespace().filter_map(|w| w.chars().next()).filter(|c| c.is_uppercase()).take(2).collect();
            p.text_center(ir, th.fs_title, &ini, rgb(0xFFFFFF), Weight::Bold);
            let tx = ir.r() + 14;
            let tw = r.r() - tx - 34;
            p.text_fit(tx, r.y + 12, th.fs, i.name, th.text, tw, Weight::Bold);
            p.text_fit(tx, r.y + 14 + th.fs * 5 / 4, th.fs_small, i.about, th.text2, tw, Weight::Regular);
            let st = self.doc.settings(i.id);
            let mut tags = vec![(String::from(kind_label(i.kind)), th.text2), (lang_label(i), th.text2)];
            if i.needs_url && st.url.is_empty() {
                tags.push(("Da configurare".into(), rgb(0xE08A00)));
            }
            if i.nsfw && st.nsfw {
                tags.push(("18+".into(), th.red));
            }
            let mut bx = tx;
            let by = r.b() - th.fs_small * 3 / 2 - 10;
            for (t, c) in tags {
                let tw2 = p.text_w(th.fs_small, &t) + 14;
                if bx + tw2 > r.r() - 30 {
                    break;
                }
                let tr = Rect::new(bx, by, tw2, th.fs_small * 3 / 2 + 2);
                p.rrect(tr, tr.h / 2, th.sel_soft);
                p.text_center(tr, th.fs_small, &t, c, Weight::Medium);
                bx += tw2 + 6;
            }
            draw_sym(p, cx.icons, Sym::Chevron, Rect::new(r.r() - 24, r.y + (r.h - 12) / 2, 12, 12), th.text3);
            self.hits.push((r, Hit::Src(*k)));
        }
        let rows = (ids.len() as i32 + cols - 1) / cols;
        y += rows * (ch + 12);
        y - a.y + 10
    }

    fn draw_source_settings(&mut self, cx: &mut Ctx, p: &mut Painter, a: Rect) -> i32 {
        let th = *cx.th;
        let pad = if self.narrow { 12 } else { 28 };
        let (x0, w) = (a.x + pad, (a.w - 2 * pad).min(720));
        let mut y = self.back_title(cx, p, x0, a.y, "Esplora", "Sorgenti");
        p.text(x0, y, th.fs_small, "LINGUA PREFERITA", th.text2);
        y += th.fs_small + 8;
        let lang = self.doc.lang.0.clone();
        y = self.lang_chips(cx, p, x0, y, w, &lang, Hit::SrcKind) + 8;
        p.text_fit(x0, y, th.fs_small, "La lista delle sorgenti e i capitoli seguono questa lingua; ogni sorgente può sceglierne un'altra.", th.text2, w, Weight::Regular);
        y += th.fs_small * 2 + 6;
        for (k, id) in servers::IDS.iter().enumerate() {
            let Some(i) = servers::server(id).map(|s| s.info()) else { continue };
            let st = self.doc.settings(id);
            let open = self.ex.open == Some(k);
            let row = Rect::new(x0, y, w, th.row_h + th.fs_small + 18);
            let ir = Rect::new(row.x + 10, row.y + (row.h - 30) / 2, 30, 30);
            p.rrect(ir, 8, rgb(tint(i.id)));
            let ini: String = i.name.split_whitespace().filter_map(|w| w.chars().next()).filter(|c| c.is_uppercase()).take(2).collect();
            p.text_center(ir, th.fs_small, &ini, rgb(0xFFFFFF), Weight::Bold);
            p.text_fit(ir.r() + 12, row.y + 8, th.fs, i.name, th.text, w - 140, Weight::Medium);
            let sub = format!("{} · {}", kind_label(i.kind), if i.needs_url { if st.url.is_empty() { String::from("da configurare") } else { st.url.clone() } } else if st.lang.is_empty() { String::from("tutte le lingue") } else { servers::LANGS.iter().find(|x| x.0 == st.lang).map_or(st.lang.clone(), |x| String::from(x.1)) });
            p.text_fit(ir.r() + 12, row.y + 10 + th.fs * 5 / 4, th.fs_small, &sub, th.text2, w - 140, Weight::Regular);
            self.hits.push((Rect::new(row.x, row.y, row.w - 60, row.h), Hit::SrvOpen(k)));
            let tr = Rect::new(row.r() - 46, row.y + (row.h - th.row_h) / 2, 36, th.row_h);
            ui::toggle(p, tr, st.on, &th);
            self.hits.push((tr, Hit::SrvOn(k)));
            y = row.b();
            if open {
                // la scheda aperta: lingua, interruttori, campi
                let fx = x0 + 52;
                let fw = w - 64;
                y += 4;
                // la lingua conta solo dove ci sono traduzioni (MangaDex, Gutenberg, OPDS)
                if matches!(i.kind, SKind::Official | SKind::Catalog) {
                    p.text(fx, y, th.fs_small, "LINGUA DEI CAPITOLI", th.text2);
                    y += th.fs_small + 6;
                    y = self.lang_chips(cx, p, fx, y, fw, &st.lang, Hit::SrvLang) + 10;
                }
                let mut flags = Vec::new();
                if i.nsfw {
                    flags.push(("Mostra contenuti per adulti", st.nsfw, 0u8));
                }
                if i.id == "mangadex" {
                    flags.push(("Risparmio dati (immagini più leggere)", st.saver, 1));
                }
                for (t, on, f) in flags {
                    p.text(fx, y + (th.row_h - th.fs * 5 / 4) / 2, th.fs, t, th.text);
                    ui::toggle(p, Rect::new(fx + fw - 36, y, 36, th.row_h), on, &th);
                    self.hits.push((Rect::new(fx, y, fw, th.row_h), Hit::SrvFlag(f)));
                    y += th.row_h + 4;
                }
                if i.needs_url {
                    let hint = match i.id {
                        "komga" => "http://nas:25600",
                        "kavita" => "http://nas:5000",
                        "suwayomi" => "http://raspberry:4567",
                        _ => "https://esempio.org/opds/catalogo.xml",
                    };
                    let mut fields = vec![("Indirizzo", st.url.clone(), hint, 0u8)];
                    if i.id != "opds" {
                        fields.push(("Utente", st.user.clone(), "facoltativo", 1));
                        fields.push(("Password", "•".repeat(st.pass.chars().count()), "facoltativa", 2));
                    }
                    if matches!(i.id, "kavita" | "komga") {
                        fields.push(("Chiave API", st.key.clone(), if i.id == "kavita" { "dal tuo profilo Kavita" } else { "al posto di utente e password" }, 3));
                    }
                    for (lab, val, hint, f) in fields {
                        p.text(fx, y + (th.row_h - th.fs * 5 / 4) / 2, th.fs, lab, th.text2);
                        let r = Rect::new(fx + 110, y, fw - 110, th.row_h);
                        let focus = self.ex.field == Some(f);
                        let shown = if focus && f != 2 { self.ex.query.text.clone() } else if focus { "•".repeat(self.ex.query.text.chars().count()) } else { val.clone() };
                        TextField::new(&shown).draw(p, r, focus, &th);
                        if shown.is_empty() && !focus {
                            p.text(r.x + 8, r.y + (r.h - th.fs * 5 / 4) / 2, th.fs, hint, th.text3);
                        }
                        self.hits.push((r, Hit::SrcField(f)));
                        y += th.row_h + 6;
                    }
                    p.text_fit(fx, y + 2, th.fs_small, "Le credenziali restano in ~/.biblioteca, in chiaro: usa un utente di sola lettura.", th.text3, fw, Weight::Regular);
                    y += th.fs_small * 2;
                }
                let ok = Rect::new(fx, y + 4, 140, th.row_h + 2);
                ui::button(p, ok, if i.needs_url { "Salva e apri" } else { "Apri" }, true, &th);
                self.hits.push((ok, Hit::SrcSave));
                y = ok.b() + 10;
            }
            p.fill(Rect::new(x0 + 52, y, w - 52, 1), th.sep);
            y += 1;
        }
        y - a.y + 20
    }

    fn draw_server(&mut self, cx: &mut Ctx, p: &mut Painter, a: Rect) -> i32 {
        let th = *cx.th;
        let Some(srv) = self.srv() else { return 0 };
        let i = srv.info();
        let pad = if self.narrow { 12 } else { 28 };
        let (x0, w) = (a.x + pad, a.w - 2 * pad);
        let mut y = self.back_title(cx, p, x0, a.y, "Sorgenti", i.name);
        // sezioni e ricerca
        let secs: Vec<&str> = servers::SECTIONS.iter().map(|s| s.1).collect();
        let multi = i.langs.contains(&"multi") && i.id != "suwayomi";
        let fw = 240.min(w / 2 - 10);
        let first = if multi { 0 } else { 1 };
        let n = secs.len() - first;
        let sr = Rect::new(x0, y, (n as i32 * 110).min(w - fw - 12), th.row_h);
        ui::segmented_text(p, sr, &secs[first..], self.ex.sec.saturating_sub(first).min(n - 1), &th);
        for k in 0..n {
            self.hits.push((ui::seg_rect(sr, n, k), Hit::SrvSec((k + first) as u8)));
        }
        let fr = Rect::new(x0 + w - fw, y, fw, th.row_h);
        ui::search_field(p, cx.icons, fr, &self.ex.query.text, self.ex.typing, "Cerca nella sorgente", &th);
        self.hits.push((fr, Hit::FeedSearch));
        y += th.row_h + 12;
        if i.id == "mangadex" {
            p.text_fit(x0, y, th.fs_small, "Dati e immagini da MangaDex; le traduzioni sono dei gruppi indicati in ogni capitolo.", th.text3, w, Weight::Regular);
            y += th.fs_small * 2;
        }
        if let Some(e) = self.ex.err.clone() {
            return self.error_card(cx, p, Rect::new(x0, y, w, 96), &e) - a.y + 10;
        }
        if self.ex.list.is_empty() {
            p.text(x0, y + 10, th.fs, "Niente da mostrare qui.", th.text2);
            return y - a.y + 50;
        }
        let cw = if self.narrow { 92 } else { 132 };
        let cols = ((w + 16) / (cw + 16)).max(2);
        let cw = (w - (cols - 1) * 16) / cols;
        let chh = cw * 3 / 2;
        let rowh = chh + th.fs * 3 + 8;
        for (k, m) in self.ex.list.clone().iter().enumerate() {
            let r = Rect::new(x0 + (k as i32 % cols) * (cw + 16), y + (k as i32 / cols) * (rowh + 10), cw, chh);
            p.shadow(r, 4, 8, 3, rgba(0, 50));
            match self.cover(&*srv, m) {
                Some(bm) => p.image(&bm, r, 4),
                None => {
                    // senza copertina: una sezione del catalogo o un titolo da leggere
                    p.rrect(r, 4, th.sel_soft);
                    let sym = if m.id.starts_with("file:") || !m.cover.is_empty() { Sym::Comic } else { Sym::Folder };
                    let s2 = (r.w / 3).min(44);
                    draw_sym(p, cx.icons, sym, Rect::new(r.cx() - s2 / 2, r.cy() - s2, s2, s2), rgb(tint(i.id)));
                    for (l, t) in ui::wrap(p, &m.title, th.fs_small, r.w - 16).iter().take(3).enumerate() {
                        p.text_center(Rect::new(r.x + 8, r.cy() + 8 + l as i32 * th.fs_small * 5 / 4, r.w - 16, th.fs_small * 5 / 4), th.fs_small, t, th.text, Weight::Medium);
                    }
                }
            }
            if m.nsfw {
                let br = Rect::new(r.r() - 34, r.y + 6, 28, th.fs_small + 6);
                p.rrect(br, 5, th.red);
                p.text_center(br, th.fs_small * 9 / 10, "18+", rgb(0xFFFFFF), Weight::Bold);
            }
            if self.doc.follows(i.id, &m.id) {
                let br = Rect::new(r.x + 6, r.y + 6, 22, 22);
                p.circle(br.cx(), br.cy(), 11, th.accent);
                draw_sym(p, cx.icons, Sym::Check, br.inset(6), rgb(0xFFFFFF));
            }
            let lines = ui::wrap(p, &m.title, th.fs, cw);
            for (l, t) in lines.iter().take(2).enumerate() {
                p.text_fit(r.x, r.b() + 6 + l as i32 * th.fs * 5 / 4, th.fs, t, th.text, cw, Weight::Regular);
            }
            if lines.len() < 2 && !m.authors.is_empty() {
                p.text_fit(r.x, r.b() + 6 + th.fs * 5 / 4, th.fs_small, &m.authors.join(", "), th.text2, cw, Weight::Regular);
            }
            self.hits.push((Rect::new(r.x, r.y, r.w, rowh), Hit::Entry(k)));
        }
        let rows = (self.ex.list.len() as i32 + cols - 1) / cols;
        y += rows * (rowh + 10);
        if self.ex.more {
            let br = Rect::new(x0 + (w - 160) / 2, y + 4, 160, th.row_h + 2);
            ui::button(p, br, "Altri", false, &th);
            self.hits.push((br, Hit::FeedBack));
            y = br.b() + 10;
        }
        y - a.y + 10
    }

    fn error_card(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, e: &str) -> i32 {
        let th = *cx.th;
        ui::group(p, r, &th);
        draw_sym(p, cx.icons, Sym::Cloud, Rect::new(r.x + 18, r.y + 26, 40, 40), th.text3);
        p.text_fit(r.x + 74, r.y + 20, th.fs, "La sorgente non risponde", th.text, r.w - 90, Weight::Bold);
        let lines = ui::wrap(p, e, th.fs_small, r.w - 90);
        for (k, l) in lines.iter().take(2).enumerate() {
            p.text(r.x + 74, r.y + 24 + th.fs * 5 / 4 + k as i32 * th.fs_small * 5 / 4, th.fs_small, l, th.text2);
        }
        p.text_fit(r.x + 74, r.b() - th.fs_small * 2, th.fs_small, "Il catalogo di prova funziona anche senza rete.", th.text3, r.w - 90, Weight::Regular);
        r.b()
    }

    fn draw_remote_manga(&mut self, cx: &mut Ctx, p: &mut Painter, a: Rect) -> i32 {
        let th = *cx.th;
        let (Some(srv), Some(m)) = (self.srv(), self.ex.manga.clone()) else { return 0 };
        let i = srv.info();
        let pad = if self.narrow { 12 } else { 28 };
        let (x0, w) = (a.x + pad, a.w - 2 * pad);
        let mut y = a.y;
        let bw = p.text_w(th.fs, i.name) + 22;
        let br = Rect::new(x0 - 4, y, bw, th.row_h);
        draw_sym(p, cx.icons, Sym::Back, Rect::new(br.x, br.y + (br.h - 12) / 2, 12, 12), th.accent);
        p.text(br.x + 18, br.y + (br.h - th.fs * 5 / 4) / 2, th.fs, i.name, th.accent);
        self.hits.push((br, Hit::SrcCancel));
        y += th.row_h + 10;
        let cw = if self.narrow { 90 } else { 170 };
        let cr = Rect::new(x0, y, cw, cw * 3 / 2);
        p.shadow(cr, 4, 10, 4, rgba(0, 60));
        match self.cover(&*srv, &m) {
            Some(bm) => p.image(&bm, cr, 4),
            None => p.rrect(cr, 4, mix(rgb(tint(i.id)), th.window, 70)),
        }
        let tx = cr.r() + 22;
        let tw = x0 + w - tx;
        let mut ty = y;
        for l in ui::wrap(p, &m.title, th.fs_title * 3 / 2, tw).iter().take(2) {
            p.text_ex(tx, ty, th.fs_title * 3 / 2, l, th.text, Face::Ui, Weight::Bold);
            ty += th.fs_title * 2;
        }
        let sub = [m.authors.join(", "), m.status.clone()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
        p.text_fit(tx, ty, th.fs, &sub, th.text2, tw, Weight::Regular);
        ty += th.fs * 3 / 2 + 4;
        let mut gx = tx;
        for g in m.genres.iter().take(5) {
            let gw = p.text_w(th.fs_small, g) + 16;
            if gx + gw > tx + tw {
                break;
            }
            let gr = Rect::new(gx, ty, gw, th.fs_small * 3 / 2 + 4);
            p.rrect(gr, gr.h / 2, th.sel_soft);
            p.text_center(gr, th.fs_small, g, th.text2, Weight::Regular);
            gx += gw + 6;
        }
        if !m.genres.is_empty() {
            ty += th.fs_small * 3 / 2 + 12;
        }
        let lines = if self.narrow { 2 } else { 4 };
        for l in ui::wrap(p, &m.summary, th.fs, tw).iter().take(lines) {
            p.text(tx, ty, th.fs, l, th.text);
            ty += th.fs * 3 / 2;
        }
        ty += 6;
        let following = self.doc.follows(i.id, &m.id);
        let fb = Rect::new(tx, ty, 130, th.row_h + 4);
        ui::button(p, fb, if following { "Seguito" } else { "Segui" }, !following, &th);
        if following {
            draw_sym(p, cx.icons, Sym::Check, Rect::new(fb.x + 12, fb.y + (fb.h - 12) / 2, 12, 12), th.accent);
        }
        self.hits.push((fb, Hit::Follow));
        let can = self.ex.chapters.iter().any(|c| c.external.is_empty());
        if can && !self.narrow {
            let gb = Rect::new(fb.r() + 10, ty, 150, th.row_h + 4);
            ui::button(p, gb, "Scarica tutti", false, &th);
            self.hits.push((gb, Hit::GetAll));
        }
        y = cr.b().max(fb.b()) + 22;
        if let Some(e) = self.ex.err.clone() {
            return self.error_card(cx, p, Rect::new(x0, y, w, 96), &e) - a.y + 10;
        }
        let st = self.doc.settings(i.id);
        let lang = if st.lang.is_empty() { String::new() } else { format!(" in {}", servers::LANGS.iter().find(|x| x.0 == st.lang).map_or(st.lang.as_str(), |x| x.1).to_lowercase()) };
        p.text_ex(x0, y, th.fs_title, &format!("{} capitoli{lang}", self.ex.chapters.len()), th.text, Face::Ui, Weight::Bold);
        y += th.fs_title * 2;
        if self.ex.chapters.is_empty() {
            p.text_fit(x0, y, th.fs, "Nessun capitolo in questa lingua: prova «Tutte» nelle impostazioni della sorgente.", th.text2, w, Weight::Regular);
            return y - a.y + 40;
        }
        let rh = th.row_h + th.fs_small + 14;
        for (k, c) in self.ex.chapters.clone().iter().enumerate() {
            let row = Rect::new(x0 - 8, y, w + 16, rh);
            if row.contains(self.mouse.0, self.mouse.1) {
                p.rrect(row, 8, th.hover);
            } else if k % 2 == 1 {
                p.rrect(row, 8, if th.dark { rgba(0xFFFFFF, 6) } else { rgba(0, 6) });
            }
            let job = self.ex.jobs.items.iter().find(|j| j.server == i.id && j.chapter.id == c.id).map(|j| (j.state.clone(), j.dest.clone()));
            let dest = servers::dest_for(&m, c, i.books);
            let have = self.items.iter().any(|it| it.path.ends_with(&dest));
            p.text_fit(x0 + 4, row.y + 8, th.fs, &c.label(), th.text, w - 190, Weight::Medium);
            let meta = [c.date.clone(), c.group.clone(), if c.pages > 0 { format!("{} pagine", c.pages) } else { String::new() }, c.lang.to_uppercase()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
            p.text_fit(x0 + 4, row.y + 10 + th.fs * 5 / 4, th.fs_small, &meta, th.text2, w - 190, Weight::Regular);
            let br = Rect::new(row.r() - 132, row.y + (row.h - th.row_h) / 2, 120, th.row_h);
            if !c.external.is_empty() {
                p.text_fit(br.x - 30, br.y + (br.h - th.fs_small * 5 / 4) / 2, th.fs_small, "Sul sito dell'editore", th.text3, 150, Weight::Regular);
            } else {
                match (have, job.map(|j| j.0)) {
                    (true, _) | (_, Some(JobState::Done(_))) => {
                        ui::button(p, br, "Leggi", false, &th);
                        draw_sym(p, cx.icons, Sym::Check, Rect::new(br.x - 20, br.y + (br.h - 12) / 2, 12, 12), th.green);
                    }
                    (_, Some(JobState::Pages(a2, b))) => {
                        let pr = Rect::new(br.x, br.cy() - 3, br.w, 6);
                        p.rrect(pr, 3, th.sel_soft);
                        p.rrect(Rect::new(pr.x, pr.y, pr.w * a2 as i32 / b.max(1) as i32, pr.h), 3, th.accent);
                        p.text_fit(br.x, pr.y - th.fs_small * 3 / 2, th.fs_small, &format!("{a2} di {b} pagine"), th.text2, br.w, Weight::Regular);
                    }
                    (_, Some(JobState::Waiting)) => p.text_center(br, th.fs_small, "In coda…", th.text2, Weight::Regular),
                    (_, Some(JobState::Failed(_))) => ui::button(p, br, "Riprova", true, &th),
                    _ => ui::button(p, br, "Scarica", true, &th),
                }
                self.hits.push((br, Hit::Get(k)));
            }
            y += rh + 2;
        }
        y - a.y + 10
    }

    /// Novità dalle sorgenti seguite (in cima alla scheda Novità).
    pub(super) fn draw_fresh(&mut self, cx: &mut Ctx, p: &mut Painter, a: Rect) -> i32 {
        let th = *cx.th;
        if self.doc.follows.is_empty() {
            return 0;
        }
        let pad = if self.narrow { 12 } else { 28 };
        let (x0, w) = (a.x + pad, a.w - 2 * pad);
        let mut y = a.y;
        p.text_ex(x0, y, th.fs_title, "Dalle sorgenti", th.text, Face::Ui, Weight::Bold);
        let t = if self.ex.checking.is_empty() { "Controlla" } else { "Controllo…" };
        let tw = p.text_w(th.fs, t);
        let r = Rect::new(x0 + w - tw, y, tw, th.fs * 3 / 2);
        p.text(r.x, r.y + 2, th.fs, t, th.accent);
        self.hits.push((r, Hit::Refresh));
        y += th.fs_title * 2;
        for (k, f) in self.doc.follows.clone().iter().enumerate() {
            let row = Rect::new(x0 - 8, y, w + 16, th.row_h + th.fs_small + 12);
            let name = servers::server(&f.server).map_or(String::new(), |s| String::from(s.info().name));
            p.text_fit(x0, row.y + 6, th.fs, &f.title, th.text, w - 150, Weight::Bold);
            let sub = match f.fresh.len() {
                0 => format!("{name} · nessun capitolo nuovo"),
                1 => format!("{name} · nuovo: {}", f.fresh[0].label()),
                n => format!("{name} · {n} capitoli nuovi"),
            };
            p.text_fit(x0, row.y + 8 + th.fs * 5 / 4, th.fs_small, &sub, th.text2, w - 150, Weight::Regular);
            if !f.fresh.is_empty() {
                p.circle(row.r() - 150, row.cy(), 4, th.accent);
            }
            let br = Rect::new(row.r() - 128, row.y + (row.h - th.row_h) / 2, 116, th.row_h);
            ui::button(p, br, "Apri", false, &th);
            self.hits.push((br, Hit::FreshOpen(k)));
            y += row.h + 4;
        }
        y - a.y + 16
    }

    pub(super) fn draw_downloads(&mut self, cx: &mut Ctx, p: &mut Painter, a: Rect) -> i32 {
        let th = *cx.th;
        let pad = if self.narrow { 12 } else { 28 };
        let (x0, w) = (a.x + pad, a.w - 2 * pad);
        let mut y = a.y;
        if self.ex.jobs.items.is_empty() {
            self.empty(cx, p, Rect::new(a.x, y, a.w, 260), Sym::Download, "Nessun download", "Scarica capitoli dalle sorgenti in Esplora: arrivano in Documenti/Fumetti.");
            return 260;
        }
        let done = self.ex.jobs.items.len() - self.ex.jobs.waiting();
        p.text_ex(x0, y, th.fs_title, &format!("{} in coda · {done} finiti", self.ex.jobs.waiting()), th.text, Face::Ui, Weight::Bold);
        if done > 0 {
            let t = "Togli i finiti";
            let tw = p.text_w(th.fs, t);
            let r = Rect::new(x0 + w - tw, y, tw, th.fs * 3 / 2);
            p.text(r.x, r.y + 2, th.fs, t, th.accent);
            self.hits.push((r, Hit::ClearDone));
        }
        y += th.fs_title * 2;
        for (k, j) in self.ex.jobs.items.clone().iter().enumerate() {
            let row = Rect::new(x0 - 8, y, w + 16, th.row_h * 2 + 6);
            if k % 2 == 1 {
                p.rrect(row, 10, if th.dark { rgba(0xFFFFFF, 6) } else { rgba(0, 6) });
            }
            let books = servers::server(&j.server).is_some_and(|s| s.info().books);
            let root = if books { "Libri" } else { "Fumetti" };
            let (sym, col, state) = match &j.state {
                JobState::Waiting => (Sym::Clock, th.text2, String::from("In coda")),
                JobState::Pages(a2, b) => (Sym::Download, th.accent, format!("Pagina {a2} di {b}")),
                JobState::Done(n) => (Sym::Done, th.green, format!("Scaricato · {} kB · Documenti/{root}/{}", n / 1024, j.dest)),
                JobState::Failed(e) => (Sym::Info, th.red, format!("Non riuscito: {e}")),
            };
            draw_sym(p, cx.icons, sym, Rect::new(x0, row.y + (row.h - 20) / 2, 20, 20), col);
            let title = if j.manga.title.is_empty() { j.chapter.label() } else { format!("{} — {}", j.manga.title, j.chapter.label()) };
            p.text_fit(x0 + 32, row.y + 8, th.fs, &title, th.text, w - 160, Weight::Medium);
            p.text_fit(x0 + 32, row.y + 10 + th.fs * 5 / 4, th.fs_small, &state, th.text2, w - 160, Weight::Regular);
            match j.state {
                JobState::Done(_) => {
                    let br = Rect::new(row.r() - 96, row.y + (row.h - th.row_h) / 2, 84, th.row_h);
                    ui::button(p, br, "Leggi", false, &th);
                    self.hits.push((br, Hit::DlOpen(k)));
                }
                JobState::Pages(a2, b) => {
                    let pr = Rect::new(row.r() - 140, row.cy() - 3, 128, 6);
                    p.rrect(pr, 3, th.sel_soft);
                    p.rrect(Rect::new(pr.x, pr.y, pr.w * a2 as i32 / b.max(1) as i32, pr.h), 3, th.accent);
                }
                _ => {}
            }
            y += row.h + 6;
        }
        y - a.y
    }

    // ------------------------------------------------------------ clic e tasti

    pub(super) fn sources_hit(&mut self, cx: &mut Ctx, h: Hit) {
        match h {
            Hit::Src(k) => self.open_server(servers::IDS[k.min(servers::IDS.len() - 1)]),
            Hit::SrcAdd => (self.ex.view, self.ex.open, self.scroll) = (1, None, 0),
            Hit::SrcKind(k) => {
                self.doc.lang = lib::Lang(servers::LANGS[k as usize % servers::LANGS.len()].0.into());
                self.dirty = true;
            }
            Hit::SrvLang(k) => {
                if let Some(id) = self.ex.open.map(|o| servers::IDS[o]) {
                    self.doc.settings_mut(id).lang = servers::LANGS[k as usize % servers::LANGS.len()].0.into();
                    self.dirty = true;
                }
            }
            Hit::SrvOn(k) => {
                let st = self.doc.settings_mut(servers::IDS[k]);
                st.on = !st.on;
                self.dirty = true;
            }
            Hit::SrvOpen(k) => {
                self.commit_field();
                self.ex.open = if self.ex.open == Some(k) { None } else { Some(k) };
            }
            Hit::SrvFlag(f) => {
                if let Some(id) = self.ex.open.map(|o| servers::IDS[o]) {
                    let st = self.doc.settings_mut(id);
                    if f == 0 {
                        st.nsfw = !st.nsfw;
                    } else {
                        st.saver = !st.saver;
                    }
                    self.dirty = true;
                }
            }
            Hit::SrcField(f) => {
                self.commit_field();
                if let Some(id) = self.ex.open.map(|o| servers::IDS[o]) {
                    let st = self.doc.settings(id);
                    self.ex.query = TextField::new([&st.url, &st.user, &st.pass, &st.key][f as usize % 4]);
                    self.ex.field = Some(f);
                }
            }
            Hit::SrcSave => {
                self.commit_field();
                if let Some(id) = self.ex.open.map(|o| servers::IDS[o]) {
                    self.doc.settings_mut(id).on = true;
                    self.ex.open = None;
                    self.open_server(id);
                }
            }
            Hit::SrcCancel => {
                self.commit_field();
                self.ex.typing = false;
                (self.ex.view, self.ex.err, self.scroll) = (if self.ex.view == 3 { 2 } else { 0 }, None, 0);
                if self.ex.view == 0 {
                    self.ex.query = TextField::default();
                }
            }
            Hit::SrvSec(k) => {
                self.ex.sec = k as usize;
                self.ex.query = TextField::default();
                self.load_list(false);
            }
            Hit::FeedSearch => self.ex.typing = true,
            Hit::FeedBack => self.load_list(true),
            Hit::Entry(k) => self.open_manga(k),
            Hit::Follow => {
                if let Some(m) = self.ex.manga.clone() {
                    let on = !self.doc.follows(&self.ex.server, &m.id);
                    self.doc.follow(&self.ex.server, &m, on);
                    if on {
                        let ch = self.ex.chapters.clone();
                        if let Some(f) = self.doc.follows.last_mut() {
                            f.update(&ch);
                        }
                    }
                    self.dirty = true;
                }
            }
            Hit::GetAll => {
                for k in 0..self.ex.chapters.len() {
                    if self.ex.chapters[k].external.is_empty() {
                        self.get_chapter(k, false);
                    }
                }
            }
            Hit::Get(k) => {
                let Some(m) = self.ex.manga.clone() else { return };
                let Some(c) = self.ex.chapters.get(k).cloned() else { return };
                let books = self.srv().is_some_and(|s| s.info().books);
                let dest = servers::dest_for(&m, &c, books);
                self.refresh(cx.fs);
                match self.items.iter().position(|it| it.path.ends_with(&dest)) {
                    Some(i) => self.read(cx.fs, i),
                    None => self.get_chapter(k, true),
                }
            }
            Hit::Refresh => self.ex.checking = (0..self.doc.follows.len()).collect(),
            Hit::FreshOpen(k) => {
                if let Some(f) = self.doc.follows.get(k).cloned() {
                    self.doc.follows[k].fresh.clear();
                    self.ctab = 3;
                    (self.ex.server, self.ex.view) = (f.server.clone(), 2);
                    self.ex.list = vec![Manga { id: f.id, title: f.title, cover: f.cover, ..Default::default() }];
                    self.open_manga(0);
                }
            }
            Hit::ClearDone => self.ex.jobs.items.retain(|j| j.active()),
            Hit::DlOpen(k) => {
                if let Some(j) = self.ex.jobs.items.get(k) {
                    let dest = j.dest.clone();
                    self.refresh(cx.fs);
                    if let Some(i) = self.items.iter().position(|it| it.path.ends_with(&dest)) {
                        self.read(cx.fs, i);
                    }
                }
            }
            _ => {}
        }
    }

    /// Scrive il campo delle impostazioni in modifica.
    fn commit_field(&mut self) {
        let (Some(f), Some(id)) = (self.ex.field.take(), self.ex.open.map(|o| servers::IDS[o])) else { return };
        let v = self.ex.query.text.trim().replace(['\t', '\n'], "");
        let st = self.doc.settings_mut(id);
        *[&mut st.url, &mut st.user, &mut st.pass, &mut st.key][f as usize % 4] = v;
        self.ex.query = TextField::default();
        self.dirty = true;
    }

    pub(super) fn sources_typing(&mut self, k: Key, m: Mods) -> bool {
        if self.ex.field.is_some() {
            match k {
                Key::Esc => {
                    self.ex.field = None;
                    self.ex.query = TextField::default();
                }
                Key::Enter => self.commit_field(),
                Key::Tab => {
                    let f = self.ex.field.unwrap_or(0);
                    self.sources_hit_field((f + 1) % 4);
                }
                _ => _ = self.ex.query.key(k, m),
            }
            return true;
        }
        if self.ex.typing {
            match k {
                Key::Esc => {
                    self.ex.typing = false;
                    self.ex.query = TextField::default();
                }
                Key::Enter => {
                    self.ex.typing = false;
                    if self.ex.view == 2 {
                        self.load_list(false);
                    }
                }
                _ => _ = self.ex.query.key(k, m),
            }
            return true;
        }
        false
    }

    fn sources_hit_field(&mut self, f: u8) {
        self.commit_field();
        if let Some(id) = self.ex.open.map(|o| servers::IDS[o]) {
            let st = self.doc.settings(id);
            self.ex.query = TextField::new([&st.url, &st.user, &st.pass, &st.key][f as usize % 4]);
            self.ex.field = Some(f);
        }
    }
}
