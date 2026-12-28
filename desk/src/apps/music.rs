//! Musica come GNOME Musica: nell'intestazione le viste Album (copertine), Artisti (brani sotto il
//! nome) e Brani (tabella); un album si apre in una scheda con copertina, durata e «Riproduci»; un
//! clic suona il brano con la vista come coda. Video dal ☰ (Alt+4). Barra di riproduzione in fondo,
//! casuale, ripetizione, avanzamento trascinabile, volume; frecce e Invio con `ui::focus`.
//! Il suono lo fa il sistema (`crate::suono`): qui si dice solo che cosa suona e a che punto.
use crate::app::*;
use crate::fs::{Fs, Id, Kind};
use crate::geom::*;
use crate::elenco::{Colonne, Testa};
use crate::icons::Sym;
use crate::input::{Key, Mods};
use crate::lang::say;
use crate::paint::Painter;
use crate::player::{Striscia, Visione};
use crate::text::Weight;
use crate::ui;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Section {
    Albums,
    Artists,
    Songs,
    Videos,
}

pub struct Music {
    pub section: Section,
    pub queue: Vec<Id>,
    pub idx: usize,
    pub playing: bool,
    pub pos: u32,
    pub shuffle: bool,
    /// Da cosa Casuale pesca il prossimo.
    caso: u16,
    pub repeat: bool,
    last_ms: u32,
    scroll: i32,
    /// Album aperto nella sua scheda.
    pub album: Option<String>,
    /// Brani (o copertine: il primo brano dell'album) in ordine di lettura e il fuoco della tastiera.
    rows: Vec<(Id, Rect)>,
    kb: Option<usize>,
    /// «Riproduci» della scheda dell'album.
    pub tondi: [Rect; 2],
    /// Il player di sistema in fondo.
    player: Striscia,
    /// Si sta guardando un video: riempie il foglio, al buio, coi tasti sopra.
    guarda: bool,
    vis: Visione,
    view: Rect,
    content_h: i32,
    /// La tabella dei brani: le sue colonne e quella che ordina (vero: all'indietro).
    colonne: Colonne,
    ordine: Option<(usize, bool)>,
}

pub(crate) fn secs(fs: &Fs, id: Id) -> u32 {
    match fs.get(id).map(|n| &n.kind) {
        Some(Kind::Audio { secs, .. }) | Some(Kind::Video { secs, .. }) => *secs,
        _ => 0,
    }
}

pub fn meta(fs: &Fs, id: Id) -> (String, String, String) {
    match fs.get(id).map(|n| &n.kind) {
        Some(Kind::Audio { title, artist, album, .. }) => (title.clone(), artist.clone(), album.clone()),
        Some(Kind::Video { .. }) => {
            let n = &fs.node(id).name;
            (n.trim_end_matches(".mp4").into(), "Video".into(), "Filmati".into())
        }
        _ => (String::new(), String::new(), String::new()),
    }
}

/// Il fotogramma del video a `pos` ms: 5 al secondo le registrazioni dello schermo, 8 i video generati.
pub(crate) fn fotogramma(k: &Kind, pos: u32) -> i32 {
    if matches!(k, Kind::Video { cap, .. } if *cap > 0) { (pos / 200) as i32 * 16 } else { ((pos / 125) % 64) as i32 * 16 }
}

fn mmss(ms: u32) -> String {
    let s = ms / 1000;
    format!("{}:{:02}", s / 60, s % 60)
}

/// Copertina (o fotogramma) di un brano.
fn art(cx: &mut Ctx, p: &mut Painter, id: Id, r: Rect, rad: i32) {
    let d = p.dev(r);
    let b = cx.thumbs.get(cx.fs, id, d.w, d.h).clone();
    p.image(&b, r, rad);
}

/// Tre barrette che ballano sul brano che suona, larghe 16 in mezzo a `r`.
fn bars(p: &mut Painter, r: Rect, pos: u32, c: Color) {
    let r = r.centered(16, 14);
    for k in 0..3 {
        let h = 4 + (sin1024((pos / 4) as i32 + k * 300).abs() * (r.h - 4)) / 1024;
        p.rrect(Rect::new(r.x + k * 6, r.b() - h, 4, h), 2, c);
    }
}

impl Music {
    pub fn new(fs: &Fs, file: Option<Id>) -> Music {
        let mut m = Music {
            section: Section::Albums,
            queue: Vec::new(),
            idx: 0,
            playing: false,
            pos: 0,
            shuffle: false,
            caso: 0,
            repeat: false,
            last_ms: 0,
            scroll: 0,
            album: None,
            rows: Vec::new(),
            kb: None,
            player: Striscia::default(),
            guarda: false,
            vis: Visione::default(),
            tondi: Default::default(),
            view: Rect::default(),
            content_h: 0,
            colonne: Colonne::new(&[450, 250, 180, 120]),
            ordine: None,
        };
        if let Some(f) = file {
            m.play_file(fs, f);
        }
        m
    }

    pub fn list(&self, fs: &Fs) -> Vec<Id> {
        let mut v = match self.section {
            Section::Videos => fs.all_of(fs.home, |k| matches!(k, Kind::Video { .. })),
            _ => fs.all_of(fs.home, |k| matches!(k, Kind::Audio { .. })),
        };
        v.sort_by(|a, b| {
            let (ma, mb) = (meta(fs, *a), meta(fs, *b));
            match self.section {
                Section::Artists => ma.1.cmp(&mb.1).then(ma.2.cmp(&mb.2)).then(fs.node(*a).name.cmp(&fs.node(*b).name)),
                _ => ma.2.cmp(&mb.2).then(fs.node(*a).name.cmp(&fs.node(*b).name)),
            }
        });
        if let Some(al) = &self.album {
            v.retain(|&i| &meta(fs, i).2 == al);
        } else if let Some((k, giu)) = self.ordine.filter(|_| self.tabella()) {
            v.sort_by_cached_key(|&i| {
                let m = meta(fs, i);
                (if k == 3 { secs(fs, i) } else { 0 }, crate::fs::lower([&m.0, &m.1, &m.2, ""][k]))
            });
            if giu {
                v.reverse();
            }
        }
        v
    }

    /// Brani e video stanno in una tabella; gli album e gli artisti hanno la loro forma.
    fn tabella(&self) -> bool {
        self.album.is_none() && matches!(self.section, Section::Songs | Section::Videos)
    }

    pub fn current(&self) -> Option<Id> {
        self.queue.get(self.idx).copied()
    }

    /// Apre un file da fuori (File, Indice): la vista dei brani o dei video.
    pub fn play_file(&mut self, fs: &Fs, f: Id) {
        self.section = if matches!(fs.node(f).kind, Kind::Video { .. }) { Section::Videos } else { Section::Songs };
        self.album = None;
        self.play(fs, f);
    }

    /// Suona `f` con la vista attuale come coda (un clic su un brano, come GNOME Musica).
    fn play(&mut self, fs: &Fs, f: Id) {
        self.queue = self.list(fs);
        match self.queue.iter().position(|&x| x == f) {
            Some(i) => self.idx = i,
            None => (self.queue, self.idx) = (vec![f], 0),
        }
        (self.pos, self.playing) = (0, true);
        self.guardando(fs);
    }

    /// Nella vista Video quel che suona si guarda.
    fn guardando(&mut self, fs: &Fs) {
        self.guarda = self.playing && self.section == Section::Videos && self.current().is_some_and(|c| matches!(fs.node(c).kind, Kind::Video { .. }));
        self.vis.mostra(self.last_ms);
    }

    /// Un clic (o Invio): apre l'album, o suona il brano.
    fn pick(&mut self, fs: &Fs, id: Id) {
        if self.section == Section::Albums && self.album.is_none() {
            (self.album, self.scroll) = (Some(meta(fs, id).2), 0);
            self.kb = self.kb.map(|_| 0);
        } else {
            self.play(fs, id);
        }
    }

    /// Il posto nella coda `d` brani più in là.
    fn posto(&self, d: i32) -> usize {
        let n = self.queue.len().max(1) as i32;
        let step = if self.shuffle && d > 0 { 1 + (self.caso as i32 * 7 + self.idx as i32 * 13) % (n.max(2) - 1) } else { d };
        (self.idx as i32 + step).rem_euclid(n) as usize
    }

    /// Il brano che verrà da solo.
    fn poi(&self) -> Option<Id> {
        (self.repeat || self.idx + 1 < self.queue.len()).then(|| self.queue.get(self.posto(1)).copied()).flatten()
    }

    fn next(&mut self, fs: &Fs, d: i32) {
        if self.queue.is_empty() {
            return;
        }
        (self.idx, self.pos, self.caso) = (self.posto(d), 0, fs.gen as u16);
        self.vis.mostra(self.last_ms);
    }

    fn sync(&self, cx: &mut Ctx) {
        let cur = self.current();
        let (t, a, _) = cur.map(|c| meta(cx.fs, c)).unwrap_or_default();
        let m = &mut cx.media;
        let changed = m.track != cur || m.playing != self.playing;
        m.track = cur;
        m.title = t;
        m.artist = a;
        m.playing = self.playing;
        m.pos = self.pos;
        m.dur = cur.map(|c| secs(cx.fs, c) * 1000).unwrap_or(0);
        (m.casuale, m.ripeti) = (self.shuffle, self.repeat);
        if changed && self.playing {
            cx.reqs.push(Req::NowPlaying);
        }
    }

    fn toggle(&mut self, fs: &Fs) {
        if self.queue.is_empty() {
            let l = self.list(fs);
            if let Some(&f) = l.first() {
                self.play(fs, f);
            }
            return;
        }
        self.playing = !self.playing;
        if self.playing {
            self.guardando(fs);
        }
        self.vis.mostra(self.last_ms);
    }

    /// Le viste di GNOME Musica: nell'intestazione (le prime tre) e nel menu Vai.
    fn views(&self) -> Vec<MenuItem> {
        let s = self.section;
        vec![
            MenuItem::new(say("Album", "Albums"), "Alt 1", 510).sym(Sym::Gallery).on(s == Section::Albums),
            MenuItem::new("Artisti", "Alt 2", 511).sym(Sym::User).on(s == Section::Artists),
            MenuItem::new("Brani", "Alt 3", 512).sym(Sym::Music).on(s == Section::Songs),
            MenuItem::new("Video", "Alt 4", 513).sym(Sym::Film).on(s == Section::Videos),
        ]
    }

    /// Copertine degli album: titolo e artista sotto (il fuoco col filo).
    fn draw_albums(&mut self, cx: &mut Ctx, p: &mut Painter, body: Rect, list: &[Id], y: i32) -> i32 {
        let th = *cx.th;
        let (gap, pad, below) = (16, 16, th.fs * 5 / 2 + 6);
        // Tre copertine almeno sugli schermi stretti (PSP): più piccole, si fanno prima.
        let cols = ((body.w - 2 * pad + gap) / (150.min(body.w / 4) + gap)).max(1);
        let cw = (body.w - 2 * pad - (cols - 1) * gap) / cols;
        let (mut k, mut last) = (0, String::new());
        for &id in list {
            let (_, ar, al) = meta(cx.fs, id);
            if al == last {
                continue;
            }
            let cell = Rect::new(body.x + pad + (k % cols) * (cw + gap), y + (k / cols) * (cw + gap + below), cw, cw);
            if cell.b() + below > body.y && cell.y < body.b() {
                art(cx, p, id, cell, 6);
                p.text_fit(cell.x, cell.b() + 8, th.fs, &al, th.text, cw, Weight::Regular);
                p.text_fit(cell.x, cell.b() + 10 + th.fs * 5 / 4, th.fs_small, &ar, th.text2, cw, Weight::Regular);
                if self.kb == Some(self.rows.len()) {
                    ui::anello(p, cell, 5, &th);
                }
            }
            self.rows.push((id, cell));
            (k, last) = (k + 1, al);
        }
        y + (k + cols - 1) / cols * (cw + gap + below)
    }

    /// Brani: tabella (Brani), sotto il nome dell'artista (Artisti) o numerati nella scheda dell'album.
    fn draw_rows(&mut self, cx: &mut Ctx, p: &mut Painter, body: Rect, list: &[Id], mut y: i32) -> i32 {
        let th = *cx.th;
        let (cur, detail, rh) = (self.current(), self.album.is_some(), th.row_h + 6);
        let mut celle = Vec::new();
        if detail && !list.is_empty() {
            // Testata dell'album: copertina, titolo, una riga (artista, brani, durata) e i comandi.
            let (_, ar, al) = meta(cx.fs, list[0]);
            let total: u32 = list.iter().map(|&i| secs(cx.fs, i)).sum();
            let nota = format!("{ar} · {} {} · {} min", list.len(), say("brani", "songs"), (total + 30) / 60);
            let (bassa, verbi) = (body.h < 320, [(Sym::Play, "Riproduci", false), (Sym::Shuffle, "Casuale", false)]);
            let posa = haiku_testo::draw::posa(th.fs, th.row_h >= 44, bassa, [body.x + 16, y, body.w - 32], 120.min(body.h / 4), true, verbi.len());
            let [vx, vy, vw, vh] = posa.volto;
            art(cx, p, list[0], Rect::new(vx, vy, vw, vh), 6);
            crate::anteprima::testata(p, Some(cx.icons), &posa, bassa, &al, &nota, &verbi, &th);
            self.tondi = [0, 1].map(|i| Rect::new(posa.comandi[i][0], posa.comandi[i][1], posa.comandi[i][2], posa.comandi[i][3]));
            y += posa.alta + 20;
        } else if self.section != Section::Artists {
            celle = self.colonne.testa(p, cx.icons, Rect::new(body.x + 6, y, body.w - 12, th.row_h), &[("Titolo", false), ("Artista", false), ("Album", false), ("Durata", true)], self.ordine, &th);
            y += th.row_h + 4;
        }
        let mut group = String::new();
        let sm = th.fs_small;
        for &id in list {
            let (t, a, al) = meta(cx.fs, id);
            if self.section == Section::Artists && !detail && a != group {
                p.title_fit(body.x + 16, y + 10, th.fs_title, &a, th.text, body.w - 32);
                y += th.fs_title * 5 / 4 + 18;
                group = a.clone();
            }
            let (i, row) = (self.rows.len(), Rect::new(body.x + 6, y, body.w - 12, rh));
            self.rows.push((id, row));
            y += rh;
            if row.b() < body.y || row.y > body.b() {
                continue;
            }
            let caldo = p.tocco(row) > 0;
            ui::scelta(p, row, &th, self.kb == Some(i), !p.dietro, caldo);
            if self.kb != Some(i) && !caldo && i % 2 == 1 {
                p.rrect(row, 8, if th.dark { rgba(0xFFFFFF, 8) } else { rgba(0, 8) });
            }
            let (on, w, lead) = (Some(id) == cur, row.w - 20, rh - 10);
            let ty = row.y + (rh - th.fs * 5 / 4) / 2;
            let ar = Rect::new(row.x + 8, row.y + 5, lead, lead);
            let suona = on && self.playing;
            if !detail {
                art(cx, p, id, ar, 3);
                if suona {
                    p.rrect(ar, 3, rgba(0, 120));
                    bars(p, ar, self.pos, rgb(0xFFFFFF));
                }
            } else if suona {
                bars(p, ar, self.pos, th.accent);
            } else {
                p.text_center(ar, th.fs_small, &format!("{}", i + 1), th.text3, Weight::Regular);
            }
            let ink = if on { th.accent } else { th.text };
            if let [c0, c1, c2, c3] = celle[..] {
                let c = |c: Rect| Rect { y: row.y, h: rh, ..c };
                Colonne::dato(p, Rect::new(ar.r(), row.y, c0.r() - ar.r(), rh), th.fs, &t, ink, false);
                Colonne::dato(p, c(c1), sm, &a, th.text2, false);
                Colonne::dato(p, c(c2), sm, &al, th.text2, false);
                Colonne::dato(p, c(c3), sm, &mmss(secs(cx.fs, id) * 1000), th.text2, true);
                continue;
            }
            let cols: [(&str, i32, i32); 3] = if detail {
                [(&t, 0, 88), ("", 0, 0), ("", 0, 0)]
            } else {
                [(&t, 0, 55), (&al, 55, 35), ("", 0, 0)]
            };
            for (k, (s, x0, cw)) in cols.into_iter().enumerate().filter(|c| !c.1 .0.is_empty()) {
                let (x, cw) = (row.x + 10 + w * x0 / 100, w * cw / 100 - 8);
                if k == 0 {
                    p.text_fit(x + lead + 4, ty, th.fs, s, ink, cw - lead - 4, Weight::Regular);
                } else {
                    p.text_fit(x, ty, sm, s, th.text2, cw, Weight::Regular);
                }
            }
            p.text(row.x + 10 + w * 90 / 100, ty, sm, &mmss(secs(cx.fs, id) * 1000), th.text2);
        }
        y
    }
}

impl App for Music {
    fn kind(&self) -> AppKind {
        AppKind::Music
    }
    fn title(&self, fs: &Fs) -> String {
        match (self.current(), &self.album) {
            // Il riproduttore intero ha già il titolo sotto la copertina: qui l'album.
            (Some(c), _) if self.player.intero() => meta(fs, c).2,
            (Some(c), _) if self.playing || self.guarda => meta(fs, c).0,
            (_, Some(a)) => a.clone(),
            _ => "Musica".into(),
        }
    }
    fn size(&self) -> (i32, i32) {
        (900, 580)
    }
    fn head(&self) -> Vec<MenuItem> {
        if self.album.is_some() || self.guarda || self.player.intero() {
            return vec![MenuItem::new("Indietro", "Esc", 540).sym(Sym::Back)];
        }
        self.views()
    }

    fn buio(&self) -> bool {
        self.guarda
    }
    fn bare(&self) -> bool {
        self.guarda
    }

    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        if self.guarda {
            self.sync(cx);
            return self.vis.draw(cx, p, r, None);
        }
        let th = *cx.th;
        let (bar, body) = Striscia::dividi(cx, r);
        self.view = body;
        let old = p.clip_to(body);
        self.rows.clear();
        self.colonne.via();
        self.tondi = Default::default();
        let list = self.list(cx.fs);
        let y = body.y + 12 - self.scroll;
        let end = if self.section == Section::Albums && self.album.is_none() { self.draw_albums(cx, p, body, &list, y) } else { self.draw_rows(cx, p, body, &list, y) };
        self.content_h = end + self.scroll - body.y + 12;
        if list.is_empty() {
            ui::vuoto(p, cx.icons, body, Sym::Music, "Niente da ascoltare", "Metti un suono nella cartella Musica e compare qui.", None, &th);
        }
        ui::scrollbar(p, body.inset(2), self.content_h, body.h, self.scroll, &th);
        p.restore(old);
        // Il player del sistema, in fondo.
        self.sync(cx);
        self.player.sale = true;
        self.player.draw(cx, p, r, bar);
    }

    fn cartellino(&self, x: i32, y: i32) -> Option<(Rect, String)> {
        if self.guarda { self.vis.cartellino(x, y) } else { self.player.cartellino(x, y) }
    }

    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, clicks: u8, _m: Mods) {
        self.kb = None;
        if self.guarda {
            return self.vis.down(cx, x, y, clicks);
        }
        if self.player.down(cx.media, x, y) {
            return;
        }
        if let Some(k) = self.tondi.iter().position(|r| r.contains(x, y)) {
            // Casuale parte da un brano a caso e mescola, Riproduci dal primo e in ordine.
            self.shuffle = k == 1;
            let i = if k == 1 { (cx.now_ms as usize / 16) % self.rows.len().max(1) } else { 0 };
            if let Some(&(f, _)) = self.rows.get(i) {
                self.play(cx.fs, f);
            }
            return self.sync(cx);
        }
        match self.colonne.premi(x, y, clicks) {
            // Il terzo tocco torna all'ordine di partenza: per album.
            Some(Testa::Ordina(k)) => {
                self.ordine = match self.ordine {
                    Some((o, giu)) if o == k => (!giu).then_some((k, true)),
                    _ => Some((k, false)),
                };
                return;
            }
            Some(Testa::Bordo) => return,
            None => {}
        }
        if let Some(&(id, _)) = self.rows.iter().find(|(_, r)| r.contains(x, y)) {
            self.pick(cx.fs, id);
        }
    }

    fn hover(&mut self, x: i32, y: i32) -> Cursor {
        if self.colonne.sul_bordo(x, y) { Cursor::ResizeH } else { Cursor::Arrow }
    }

    fn drag(&mut self, cx: &mut Ctx, x: i32, _y: i32) {
        if self.colonne.tira(x) {
            return;
        }
        self.vis.drag(cx.media, x);
        self.player.drag(cx.media, x);
    }

    fn up(&mut self, _cx: &mut Ctx, _x: i32, _y: i32) {
        self.vis.up();
        self.player.up();
        self.colonne.lascia();
    }

    fn wheel(&mut self, _cx: &mut Ctx, _x: i32, _y: i32, d: i32) {
        if self.player.intero() {
            // Il dito che tira giù lo abbassa.
            if d > 0 {
                self.player.chiudi();
            }
            return;
        }
        let max = (self.content_h - self.view.h).max(0);
        self.scroll = (self.scroll - d * 16).clamp(0, max);
    }

    /// Spazio suona o ferma, Ctrl+frecce brano e volume, Alt+1..4 le viste, Esc chiude l'album o il
    /// video; guardando un video i tasti sono quelli di `Visione`.
    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        let ctrl = m.ctrl && !m.sup;
        if self.guarda && self.vis.tasto(cx, k, m) {
            return true;
        }
        let id = match k {
            Key::Char(' ') => 500,
            Key::Right if ctrl => 501,
            Key::Left if ctrl => 502,
            Key::Up if ctrl => 505,
            Key::Down if ctrl => 506,
            Key::Esc | Key::Backspace if self.album.is_some() || self.guarda || self.player.intero() => 540,
            // Senza una cella scelta, le frecce vanno avanti e indietro di 5 s (bibbia §7, Player).
            Key::Left | Key::Right if self.playing && self.kb.is_none() && !m.alt => {
                self.pos = if k == Key::Left { self.pos.saturating_sub(5000) } else { self.pos + 5000 };
                return true;
            }
            Key::Char('m') | Key::Char('M') if !m.cmd() => 509,
            Key::Char(c @ '1'..='4') if m.alt => 510 + (c as u16 - '1' as u16),
            Key::Left | Key::Right | Key::Up | Key::Down | Key::Enter => {
                let Some(hit) = ui::focus(&mut self.kb, &self.rows, k, &mut self.scroll, self.view, self.content_h) else { return false };
                if let Some(id) = hit {
                    self.pick(cx.fs, id);
                }
                return true;
            }
            _ => return false,
        };
        self.menu(cx, id);
        true
    }

    fn tick(&mut self, cx: &mut Ctx) -> bool {
        // Comandi dal Centro di controllo e dai file aperti, prima del disegno (anche a finestra ridotta).
        let cmd = core::mem::take(&mut cx.media.cmd);
        let prima = (self.playing, self.idx);
        match cmd {
            1 => self.toggle(cx.fs),
            2 => self.next(cx.fs, 1),
            3 => self.menu(cx, 502),
            4 => self.shuffle = !self.shuffle,
            5 => self.repeat = !self.repeat,
            9 => {
                if let Some(t) = cx.media.track {
                    self.play_file(cx.fs, t);
                }
            }
            _ => {}
        }
        if let Some(v) = cx.media.vai.take() {
            self.pos = v;
        }
        let dt = cx.now_ms.wrapping_sub(self.last_ms).min(500);
        self.last_ms = cx.now_ms;
        if !self.playing {
            // Anche senza disegnarsi (ridotta, schermo bloccato) il player del sistema dice il vero.
            if cmd != 0 {
                self.sync(cx);
            }
            return cmd != 0 || self.player.muove(cx.now_ms) || self.guarda && self.vis.muove(false, cx.now_ms);
        }
        self.pos += dt;
        let dur = self.current().map(|c| secs(cx.fs, c) * 1000).unwrap_or(0);
        if self.pos >= dur {
            if self.repeat || self.idx + 1 < self.queue.len() {
                self.next(cx.fs, 1);
            } else {
                self.playing = false;
                self.pos = 0;
            }
        }
        (cx.media.pos, cx.media.poi) = (self.pos, self.poi());
        if cmd != 0 || prima != (self.playing, self.idx) {
            self.sync(cx);
        }
        true
    }

    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        vec![
            ("Vai", self.views()),
            (
                "Controlli",
                vec![
                    MenuItem::new(if self.playing { "Pausa" } else { "Riproduci" }, "Spazio", 500),
                    MenuItem::new("Successivo", "Ctrl →", 501),
                    MenuItem::new("Precedente", "Ctrl ←", 502),
                    MenuItem::sep(),
                    MenuItem::new("Casuale", "", 503).on(self.shuffle),
                    MenuItem::new("Ripeti", "", 504).on(self.repeat),
                    MenuItem::sep(),
                    MenuItem::new("Alza volume", "Ctrl ↑", 505),
                    MenuItem::new("Abbassa volume", "Ctrl ↓", 506),
                    MenuItem::new("Muto", "M", 509),
                    MenuItem::new("Schermo intero", "F", 508).enabled(self.guarda),
                ],
            ),
        ]
    }

    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        match id {
            500 => self.toggle(cx.fs),
            501 => self.next(cx.fs, 1),
            // Indietro ricomincia il brano se è già partito da un po' (GNOME Musica).
            502 if self.pos > 3000 => self.pos = 0,
            502 => self.next(cx.fs, -1),
            503 => self.shuffle = !self.shuffle,
            504 => self.repeat = !self.repeat,
            505 => cx.media.volume = (cx.media.volume + 100).min(1000),
            506 => cx.media.volume = (cx.media.volume - 100).max(0),
            507 => {
                if let Some(&(f, _)) = self.rows.first() {
                    self.play(cx.fs, f);
                }
            }
            508 => self.vis.schermo(cx),
            509 => cx.media.muta(),
            510..=513 => {
                self.section = [Section::Albums, Section::Artists, Section::Songs, Section::Videos][(id - 510) as usize];
                (self.album, self.scroll) = (None, 0);
                self.kb = self.kb.map(|_| 0);
                self.guardando(cx.fs);
            }
            540 if self.guarda => {
                (self.guarda, self.playing) = (false, false);
                self.sync(cx);
            }
            540 if self.player.intero() => self.player.chiudi(),
            540 => {
                (self.album, self.scroll) = (None, 0);
                self.kb = self.kb.map(|_| 0);
            }
            _ => {}
        }
    }
}
