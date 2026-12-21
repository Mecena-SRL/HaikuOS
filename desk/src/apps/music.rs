//! Musica come GNOME Musica: nell'intestazione le viste Album (copertine), Artisti (brani sotto il
//! nome) e Brani (tabella); un album si apre in una scheda con copertina, durata e «Riproduci»; un
//! clic suona il brano con la vista come coda. Video dal ☰ (Alt+4). Barra di riproduzione in fondo,
//! casuale, ripetizione, avanzamento trascinabile, volume; frecce e Invio con `ui::focus`.
//! Limite onesto: nessun driver audio nel kernel, quindi il suono non esce (docs/desk.md).
use crate::app::*;
use crate::fs::{Fs, Id, Kind};
use crate::geom::*;
use crate::icons::{draw_app, draw_sym, AppIcon, Sym};
use crate::input::{Key, Mods};
use crate::lang::say;
use crate::paint::Painter;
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
    pub repeat: bool,
    /// Volume di prima del muto (0 = non muto).
    muto: i32,
    last_ms: u32,
    scroll: i32,
    /// Album aperto nella sua scheda.
    pub album: Option<String>,
    /// Brani (o copertine: il primo brano dell'album) in ordine di lettura e il fuoco della tastiera.
    rows: Vec<(Id, Rect)>,
    kb: Option<usize>,
    ctrl: Vec<(Rect, u16)>,
    seek: Rect,
    vol: Rect,
    dragging: u8,
    view: Rect,
    content_h: i32,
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

/// Barrette che ballano sul brano che suona.
fn bars(p: &mut Painter, r: Rect, pos: u32) {
    p.rrect(r, 3, rgba(0, 120));
    for k in 0..3 {
        let h = 3 + (sin1024((pos / 4) as i32 + k * 300).abs() * (r.h - 8)) / 1024;
        p.fill(Rect::new(r.x + 4 + k * (r.w - 8) / 3, r.b() - 4 - h, (r.w - 8) / 3 - 2, h), rgb(0xFFFFFF));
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
            repeat: false,
            muto: 0,
            last_ms: 0,
            scroll: 0,
            album: None,
            rows: Vec::new(),
            kb: None,
            ctrl: Vec::new(),
            seek: Rect::default(),
            vol: Rect::default(),
            dragging: 0,
            view: Rect::default(),
            content_h: 0,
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
        }
        v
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

    fn next(&mut self, fs: &Fs, d: i32) {
        if self.queue.is_empty() {
            return;
        }
        let n = self.queue.len() as i32;
        let step = if self.shuffle && d > 0 { 1 + (fs.gen as i32 * 7 + self.idx as i32 * 13) % (n.max(2) - 1) } else { d };
        self.idx = ((self.idx as i32 + step).rem_euclid(n)) as usize;
        self.pos = 0;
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
                p.text_fit(cell.x, cell.b() + 8, th.fs, &al, th.text, cw, Weight::Medium);
                p.text_fit(cell.x, cell.b() + 10 + th.fs * 5 / 4, th.fs_small, &ar, th.text2, cw, Weight::Regular);
                if self.kb == Some(self.rows.len()) {
                    p.stroke(cell.inset(-3), 8, 2, th.accent);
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
        if detail && !list.is_empty() {
            // Scheda dell'album: copertina, titolo, artista, durata e «Riproduci» (a destra se c'è
            // poca altezza, come sulla PSP).
            let k = 140.min(body.w / 3).min(body.h / 2);
            let cover = Rect::new(body.x + 16, y, k, k);
            art(cx, p, list[0], cover, 6);
            let (_, ar, al) = meta(cx.fs, list[0]);
            let (tx, ts, low) = (cover.r() + 20, th.fs_title * 3 / 2, k < 100);
            let tw = body.r() - tx - 16 - if low { 136 } else { 0 };
            p.title_fit(tx, y + 2, ts, &al, th.text, tw);
            p.text_fit(tx, y + 8 + ts * 5 / 4, th.fs, &ar, th.text2, tw, Weight::Medium);
            let total: u32 = list.iter().map(|&i| secs(cx.fs, i)).sum();
            let iy = y + 12 + ts * 5 / 4 + th.fs * 5 / 4;
            p.text(tx, iy, th.fs_small, &format!("{} {} · {} min", list.len(), say("brani", "songs"), (total + 30) / 60), th.text3);
            let pb = if low { Rect::new(body.r() - 136, y + 2, 120, 30) } else { Rect::new(tx, cover.b() - 30, 120.min(tw), 30) };
            ui::button(p, pb, "Riproduci", true, &th);
            self.ctrl.push((pb, 507));
            y = cover.b().max(iy + th.fs_small * 5 / 4) + 20;
        } else if self.section != Section::Artists {
            for (label, pct) in [("Titolo", 0), ("Artista", 45), ("Album", 70), ("Durata", 90)] {
                let x = body.x + 16 + (body.w - 32) * pct / 100 + if pct == 0 { rh - 6 } else { 0 };
                p.text(x, y + (rh - th.fs_small * 5 / 4) / 2, th.fs_small, label, th.text3);
            }
            p.fill(Rect::new(body.x + 12, y + rh - 1, body.w - 24, 1), th.sep);
            y += rh + 2;
        }
        let mut group = String::new();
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
            if self.kb == Some(i) {
                p.rrect(row, 6, th.sel_soft);
            } else if i % 2 == 1 {
                p.rrect(row, 6, if th.dark { rgba(0xFFFFFF, 8) } else { rgba(0, 8) });
            }
            let (on, w, lead) = (Some(id) == cur, row.w - 20, rh - 10);
            let ty = row.y + (rh - th.fs * 5 / 4) / 2;
            let ar = Rect::new(row.x + 8, row.y + 5, lead, lead);
            if on && self.playing {
                bars(p, ar, self.pos);
            } else if detail {
                p.text_center(ar, th.fs_small, &format!("{}", i + 1), th.text3, Weight::Regular);
            } else {
                art(cx, p, id, ar, 3);
            }
            let cols: [(&str, i32, i32); 3] = if detail {
                [(&t, 0, 88), ("", 0, 0), ("", 0, 0)]
            } else if self.section == Section::Artists {
                [(&t, 0, 55), (&al, 55, 35), ("", 0, 0)]
            } else {
                [(&t, 0, 45), (&a, 45, 25), (&al, 70, 20)]
            };
            for (k, (s, x0, cw)) in cols.into_iter().enumerate().filter(|c| !c.1 .0.is_empty()) {
                let (x, cw) = (row.x + 10 + w * x0 / 100, w * cw / 100 - 8);
                if k == 0 {
                    p.text_fit(x + lead + 4, ty, th.fs, s, if on { th.accent } else { th.text }, cw - lead - 4, Weight::Medium);
                } else {
                    p.text_fit(x, ty, th.fs_small, s, th.text2, cw, Weight::Regular);
                }
            }
            p.text(row.x + 10 + w * 90 / 100, ty, th.fs_small, &mmss(secs(cx.fs, id) * 1000), th.text2);
        }
        y
    }

    /// Video che suona: fotogramma grande e, sotto, gli altri video.
    fn draw_video(&mut self, cx: &mut Ctx, p: &mut Painter, body: Rect, list: &[Id], c: Id) {
        let th = *cx.th;
        let area = body.inset(16);
        // Sotto, titolo e altri video solo se c'è posto (sulla PSP il video prende tutto).
        let below = if area.h > 240 { 60 } else { 0 };
        let k = (area.w * 1024 / 16).min((area.h - below) * 1024 / 9);
        let vr = Rect::new(area.x + (area.w - 16 * k / 1024) / 2, area.y, 16 * k / 1024, 9 * k / 1024);
        p.rrect(vr.inset(-1), 8, rgb(0));
        let d = p.dev(vr);
        // Registrazioni dello schermo: 5 fotogrammi al secondo; video generati: 8.
        let rec = matches!(cx.fs.node(c).kind, Kind::Video { cap, .. } if cap > 0);
        let frame = if rec { (self.pos / 200) as i32 * 16 } else { ((self.pos / 125) % 64) as i32 * 16 };
        let b = cx.thumbs.frame(cx.fs, c, d.w.min(720), d.h.min(405), frame).clone();
        p.image(&b, vr, 8);
        if below == 0 {
            return;
        }
        p.title_fit(vr.x, vr.b() + 10, th.fs_title, &meta(cx.fs, c).0, th.text, vr.w);
        let mut x = vr.x;
        for &id in list {
            let tr = Rect::new(x, vr.b() + 40, 96, 54);
            if tr.b() > body.b() {
                break;
            }
            art(cx, p, id, tr, 5);
            if id == c {
                p.stroke(tr.inset(-2), 6, 2, th.accent);
            }
            self.rows.push((id, tr));
            x += 104;
        }
    }
}

impl App for Music {
    fn kind(&self) -> AppKind {
        AppKind::Music
    }
    fn title(&self, fs: &Fs) -> String {
        match (self.current(), &self.album) {
            (Some(c), _) if self.playing => meta(fs, c).0,
            (_, Some(a)) => a.clone(),
            _ => "Musica".into(),
        }
    }
    fn size(&self) -> (i32, i32) {
        (900, 580)
    }
    fn head(&self) -> Vec<MenuItem> {
        if self.album.is_some() {
            return vec![MenuItem::new("Indietro", "Esc", 540).sym(Sym::Back)];
        }
        self.views()
    }

    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        let (bar, body) = r.split_bottom(76.min(r.h / 3));
        self.view = body;
        let old = p.clip_to(body);
        self.rows.clear();
        self.ctrl.clear();
        let cur = self.current();
        let list = self.list(cx.fs);
        let y = body.y + 12 - self.scroll;
        let end = match cur.filter(|&c| self.section == Section::Videos && matches!(cx.fs.node(c).kind, Kind::Video { .. })) {
            Some(c) => {
                self.draw_video(cx, p, body, &list, c);
                body.b()
            }
            None if self.section == Section::Albums && self.album.is_none() => self.draw_albums(cx, p, body, &list, y),
            None => self.draw_rows(cx, p, body, &list, y),
        };
        self.content_h = end + self.scroll - body.y + 12;
        if list.is_empty() {
            p.text_center(body, th.fs_title, "Nessun elemento", th.text3, Weight::Medium);
        }
        ui::scrollbar(p, body.inset(2), self.content_h, body.h, self.scroll, &th);
        p.restore(old);
        // Barra di riproduzione.
        p.fill(bar, th.toolbar);
        p.fill(Rect::new(bar.x, bar.y, bar.w, 1), th.sep);
        // Stretto (PSP, telefono): niente casuale e ripeti (restano nel ☰), avanzamento a filo sopra.
        let (k, narrow) = (bar.h - 20, bar.w < 640);
        let ar = Rect::new(bar.x + 12, bar.y + 10, k, k);
        let (cxm, bs, cy) = (bar.x + bar.w / 2, 18, if narrow { bar.cy() } else { bar.y + 22 });
        let tw = if narrow { cxm - 70 - ar.r() - 12 } else { bar.w / 4 };
        if let Some(c) = cur {
            art(cx, p, c, ar, 6);
            let (t, a, _) = meta(cx.fs, c);
            p.text_fit(ar.r() + 12, ar.y + 4, th.fs, &t, th.text, tw, Weight::Bold);
            p.text_fit(ar.r() + 12, ar.y + 8 + th.fs, th.fs_small, &a, th.text2, tw, Weight::Regular);
        } else {
            draw_app(p, cx.icons, AppIcon::Music, ar);
            p.text_fit(ar.r() + 12, ar.cy() - th.fs / 2, th.fs, "Nessun brano", th.text2, tw, Weight::Regular);
        }
        for (s, dx, id, on) in [
            (Sym::Shuffle, -100, 503u16, self.shuffle),
            (Sym::Prev, -50, 502, false),
            (if self.playing { Sym::Pause } else { Sym::Play }, 0, 500, false),
            (Sym::Next, 50, 501, false),
            (Sym::Repeat, 100, 504, self.repeat),
        ] {
            let sz = match id {
                500 => bs + 6,
                503 | 504 if narrow => continue,
                503 | 504 => bs - 4,
                _ => bs,
            };
            let br = Rect::new(cxm + dx - sz / 2, cy - sz / 2, sz, sz);
            draw_sym(p, cx.icons, s, br, if on { th.accent } else { th.text });
            self.ctrl.push((br.inset(-6), id));
        }
        let dur = cur.map(|c| secs(cx.fs, c) * 1000).unwrap_or(0).max(1);
        let sk = if narrow { Rect::new(bar.x, bar.y - 5, bar.w, 12) } else { Rect::new(cxm - (bar.w / 5).min(220), bar.b() - 26, 2 * (bar.w / 5).min(220), 14) };
        if !narrow {
            p.text(sk.x - 48, sk.y - 1, th.fs_small, &mmss(self.pos), th.text2);
            p.text(sk.r() + 10, sk.y - 1, th.fs_small, &mmss(dur), th.text2);
        }
        p.rrect(Rect::new(sk.x, sk.cy() - 2, sk.w, 4), 2, th.sel_soft);
        p.rrect(Rect::new(sk.x, sk.cy() - 2, (sk.w as i64 * self.pos as i64 / dur as i64) as i32, 4), 2, th.text2);
        self.seek = sk;
        let vr = Rect::new(bar.r() - 130, bar.cy() - 10, 100, 20);
        self.vol = Rect::default();
        if vr.x - 30 > sk.r() + 50 {
            draw_sym(p, cx.icons, Sym::Volume, Rect::new(vr.x - 24, vr.cy() - 8, 16, 16), th.text2);
            ui::slider(p, vr, cx.media.volume, &th);
            self.vol = vr;
        }
        self.sync(cx);
    }

    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, _clicks: u8, _m: Mods) {
        self.kb = None;
        if let Some(&(_, id)) = self.ctrl.iter().find(|(r, _)| r.contains(x, y)) {
            return self.menu(cx, id);
        }
        for (k, r) in [(1, self.seek), (2, self.vol)] {
            if r.inset(-4).contains(x, y) {
                self.dragging = k;
                return self.drag(cx, x, y);
            }
        }
        if let Some(&(id, _)) = self.rows.iter().find(|(_, r)| r.contains(x, y)) {
            self.pick(cx.fs, id);
        }
    }

    fn drag(&mut self, cx: &mut Ctx, x: i32, _y: i32) {
        match self.dragging {
            1 => {
                let dur = self.current().map(|c| secs(cx.fs, c) * 1000).unwrap_or(0);
                self.pos = (ui::slider_value(self.seek, x) as u32 * dur / 1000).min(dur);
            }
            2 => cx.media.volume = ui::slider_value(self.vol, x),
            _ => {}
        }
    }

    fn up(&mut self, _cx: &mut Ctx, _x: i32, _y: i32) {
        self.dragging = 0;
    }

    fn wheel(&mut self, _cx: &mut Ctx, _x: i32, _y: i32, d: i32) {
        let max = (self.content_h - self.view.h).max(0);
        self.scroll = (self.scroll - d * 16).clamp(0, max);
    }

    /// Spazio suona o ferma, Ctrl+frecce brano e volume, Alt+1..4 le viste, Esc chiude l'album.
    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        let ctrl = m.ctrl && !m.sup;
        let id = match k {
            Key::Char(' ') => 500,
            Key::Right if ctrl => 501,
            Key::Left if ctrl => 502,
            Key::Up if ctrl => 505,
            Key::Down if ctrl => 506,
            Key::Esc | Key::Backspace if self.album.is_some() => 540,
            // Senza una cella scelta, le frecce vanno avanti e indietro di 5 s (bibbia §7, Player).
            Key::Left | Key::Right if self.playing && self.kb.is_none() && !m.alt => {
                self.pos = if k == Key::Left { self.pos.saturating_sub(5000) } else { self.pos + 5000 };
                return true;
            }
            Key::Char('m') | Key::Char('M') if !m.cmd() => {
                (cx.media.volume, self.muto) = if self.muto > 0 { (self.muto, 0) } else { (0, cx.media.volume.max(1)) };
                return true;
            }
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
        match cmd {
            1 => self.toggle(cx.fs),
            2 => self.next(cx.fs, 1),
            3 => self.next(cx.fs, -1),
            9 => {
                if let Some(t) = cx.media.track {
                    self.play_file(cx.fs, t);
                }
            }
            _ => {}
        }
        let dt = cx.now_ms.wrapping_sub(self.last_ms).min(500);
        self.last_ms = cx.now_ms;
        if !self.playing {
            return cmd != 0;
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
        cx.media.pos = self.pos;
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
            510..=513 => {
                self.section = [Section::Albums, Section::Artists, Section::Songs, Section::Videos][(id - 510) as usize];
                (self.album, self.scroll) = (None, 0);
                self.kb = self.kb.map(|_| 0);
            }
            540 => {
                (self.album, self.scroll) = (None, 0);
                self.kb = self.kb.map(|_| 0);
            }
            _ => {}
        }
    }
}
