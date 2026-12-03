//! Musica: lettore multimediale per audio e video. Libreria per brani, album e artisti,
//! coda, riproduzione casuale e ripetizione, barra di avanzamento trascinabile, volume,
//! visualizzatore. I video generati mostrano i loro fotogrammi, quelli veri (MP4, MKV/WebM,
//! AVI, IVF con VP8, MJPEG, HKV...) li decodifica prisma (`video::Movie`, via `Thumbs`).
//! I file audio veri (`Kind::Blob`: WAV, AIFF, FLAC, MP3, Ogg Vorbis) suonano a flusso
//! sull'uscita comune (`audio::Out`, con `suite::audio::Feeder` su `prisma::audio::Stream`):
//! MP3 e Vorbis si decodificano un fotogramma alla volta. I brani di esempio senza byte
//! avanzano solo con l'orologio.
use crate::app::*;
use crate::fs::{Fs, Id, Kind};
use crate::geom::*;
use crate::icons::{draw_app, draw_sym, AppIcon, Sym};
use crate::input::{Key, Mods};
use crate::paint::Painter;
use crate::text::{Face, Weight};
use crate::ui;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Section {
    Songs,
    Albums,
    Artists,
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
    last_ms: u32,
    scroll: i32,
    sel: Option<Id>,
    album: Option<String>,
    rows: Vec<(Id, Rect)>,
    side: Vec<(Rect, Section)>,
    ctrl: Vec<(Rect, u8)>,
    seek: Rect,
    vol: Rect,
    dragging: u8,
    view: Rect,
    content_h: i32,
    albums_r: Vec<(Rect, String)>,
    /// Brano vero decodificato e se l'uscita audio è nostra.
    feed: Option<(Id, suite::audio::Feeder)>,
    claimed: bool,
}

/// File audio vero che prisma sa decodificare.
fn real(k: &Kind) -> bool {
    matches!(k, Kind::Blob(b) if prisma::audio::sniff(b).is_some())
}

/// Video generato o vero.
fn video(k: &Kind) -> bool {
    matches!(k, Kind::Video { .. }) || k.is_real_video()
}

fn secs(fs: &Fs, id: Id) -> u32 {
    match fs.get(id).map(|n| &n.kind) {
        Some(Kind::Audio { secs, .. }) | Some(Kind::Video { secs, .. }) => *secs,
        Some(Kind::Blob(b)) => prisma::probe::probe(b).map_or(0, |i| i.ms.div_ceil(1000) as u32),
        _ => 0,
    }
}

pub fn meta(fs: &Fs, id: Id) -> (String, String, String) {
    match fs.get(id).map(|n| &n.kind) {
        Some(Kind::Audio { title, artist, album, .. }) => (title.clone(), artist.clone(), album.clone()),
        Some(k) if video(k) => {
            let n = &fs.node(id).name;
            (n.rsplit_once('.').map_or(n.as_str(), |x| x.0).into(), "Video".into(), "Filmati".into())
        }
        Some(k) if real(k) => {
            let n = &fs.node(id).name;
            (n.rsplit_once('.').map_or(n.as_str(), |x| x.0).into(), "Artista sconosciuto".into(), String::new())
        }
        _ => (String::new(), String::new(), String::new()),
    }
}

/// Copertina, o per i file senza (audio veri) una nota su un riquadro neutro.
fn cover(p: &mut Painter, cx: &mut Ctx, id: Id, r: Rect, d: Rect, rad: i32) {
    if real(&cx.fs.node(id).kind) {
        p.rrect(r, rad, cx.th.control);
        draw_sym(p, cx.icons, Sym::Music, r.centered(r.w / 2, r.h / 2), cx.th.text3);
    } else {
        p.image(cx.thumbs.get(cx.fs, id, d.w, d.h), r, rad);
    }
}

fn mmss(ms: u32) -> String {
    let s = ms / 1000;
    format!("{}:{:02}", s / 60, s % 60)
}

impl Music {
    pub fn new(fs: &Fs, file: Option<Id>) -> Music {
        let mut m = Music {
            section: Section::Songs,
            queue: Vec::new(),
            idx: 0,
            playing: false,
            pos: 0,
            shuffle: false,
            repeat: false,
            last_ms: 0,
            scroll: 0,
            sel: None,
            album: None,
            rows: Vec::new(),
            side: Vec::new(),
            ctrl: Vec::new(),
            seek: Rect::default(),
            vol: Rect::default(),
            dragging: 0,
            view: Rect::default(),
            content_h: 0,
            albums_r: Vec::new(),
            feed: None,
            claimed: false,
        };
        if let Some(f) = file {
            m.play_file(fs, f);
        }
        m
    }

    pub fn list(&self, fs: &Fs) -> Vec<Id> {
        let mut v = match self.section {
            Section::Videos => fs.all_of(fs.home, video),
            _ => fs.all_of(fs.home, |k| matches!(k, Kind::Audio { .. }) || real(k)),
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

    pub fn play_file(&mut self, fs: &Fs, f: Id) {
        let is_video = video(&fs.node(f).kind);
        self.section = if is_video { Section::Videos } else { Section::Songs };
        self.album = None;
        self.queue = self.list(fs);
        self.idx = self.queue.iter().position(|&x| x == f).unwrap_or(0);
        if self.queue.is_empty() {
            self.queue = vec![f];
        }
        self.pos = 0;
        self.playing = true;
        self.sel = Some(f);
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

    /// Suona il brano corrente, se è un file vero e c'è una scheda.
    fn sound(&mut self, cx: &mut Ctx) {
        let Some(c) = self.current().filter(|&c| real(&cx.fs.node(c).kind)) else { return };
        if !cx.media.out.live() {
            return;
        }
        if self.feed.as_ref().is_none_or(|f| f.0 != c) {
            let s = cx.fs.bytes(c).and_then(|b| prisma::audio::Stream::open(b.to_vec()).ok());
            self.feed = Some((c, s.map_or_else(|| suite::audio::Feeder::new(Default::default()), suite::audio::Feeder::stream)));
            self.claimed = false;
        }
        if !self.claimed {
            self.claimed = true;
            cx.media.out.claim(AppKind::Music);
        }
        let f = &mut self.feed.as_mut().unwrap().1;
        let Some(out) = cx.media.out.sink(AppKind::Music) else { return };
        // Fuori passo (salto, brano rifatto): si riparte da `pos`. Il sink tiene fino a 1 s.
        if f.ms() < self.pos || f.ms() > self.pos + 1500 {
            f.seek(self.pos);
            out.claim(AppKind::Music);
        }
        f.feed(out, cx.media.volume);
    }

    fn toggle(&mut self, fs: &Fs) {
        if self.queue.is_empty() {
            let l = self.list(fs);
            if let Some(&f) = l.first() {
                self.play_file(fs, f);
            }
            return;
        }
        self.playing = !self.playing;
    }
}

impl App for Music {
    fn kind(&self) -> AppKind {
        AppKind::Music
    }
    fn title(&self, fs: &Fs) -> String {
        match self.current() {
            Some(c) if self.playing => meta(fs, c).0,
            _ => "Musica".into(),
        }
    }
    fn size(&self) -> (i32, i32) {
        (900, 580)
    }
    fn sidebar(&self) -> i32 {
        180
    }

    fn has_toolbar(&self) -> bool {
        true
    }
    fn toolbar(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        let t = match self.section {
            Section::Songs => "Brani",
            Section::Albums => "Album",
            Section::Artists => "Artisti",
            Section::Videos => "Video",
        };
        let t = match &self.album {
            Some(a) => a.clone(),
            None => t.into(),
        };
        p.text_b(r.x + 12, r.y + (r.h - th.fs_title * 5 / 4) / 2, th.fs_title, &t, th.text);
    }

    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        let win_top = r.y - th.title_h;
        let sb = if r.w < 520 { 0 } else { 180 };
        self.side.clear();
        if sb > 0 {
            let mut y = win_top + th.title_h + 6;
            ui::sidebar_header(p, r.x + 14, y + 6, "Libreria", &th);
            y += th.fs_small + 20;
            for (s, label, sec) in [(Sym::Music, "Brani", Section::Songs), (Sym::Gallery, "Album", Section::Albums), (Sym::User, "Artisti", Section::Artists), (Sym::Film, "Video", Section::Videos)] {
                let ir = Rect::new(r.x + 8, y, sb - 16, th.row_h);
                ui::sidebar_item(p, cx.icons, ir, s, label, self.section == sec, &th);
                self.side.push((ir, sec));
                y += th.row_h;
            }
        }
        let bar_h = 76.min(r.h / 3);
        let body = Rect::new(r.x + sb + 1, r.y, r.w - sb - 1, r.h - bar_h);
        let bar = Rect::new(r.x + sb + 1, r.b() - bar_h, r.w - sb - 1, bar_h);
        self.view = body;
        let old = p.clip_to(body);
        self.rows.clear();
        self.albums_r.clear();
        let cur = self.current();
        // Video in riproduzione: fotogramma grande.
        let video_playing = cur.is_some_and(|c| video(&cx.fs.node(c).kind)) && self.section == Section::Videos;
        if video_playing {
            let c = cur.unwrap();
            // finestra bassa: il fotogramma prende tutto, titolo sopra su velo scuro;
            // altrimenti sotto restano titolo e striscia degli altri video
            let tiny = body.h < 200;
            self.content_h = 0;
            let area = if tiny { body.inset(8) } else { body.inset(16) };
            let room = if tiny { area.h } else { area.h - 120 };
            let (w, h) = { let k = (area.w * 1024 / 16).min(room.max(9) * 1024 / 9); (16 * k / 1024, 9 * k / 1024) };
            let vr = Rect::new(area.x + (area.w - w) / 2, area.y + if tiny { (area.h - h) / 2 } else { 0 }, w, h);
            p.rrect(vr.inset(-1), 8, rgb(0));
            let d = p.dev(vr);
            // Registrazioni dello schermo: 5 fotogrammi al secondo; video generati: 8; veri: 25.
            let frame = match cx.fs.node(c).kind {
                Kind::Video { cap, .. } if cap > 0 => (self.pos / 200) as i32 * 16,
                Kind::Video { .. } => ((self.pos / 125) % 64) as i32 * 16,
                _ => (self.pos / 40) as i32,
            };
            p.image(cx.thumbs.frame(cx.fs, c, d.w.min(720), d.h.min(405), frame), vr, 8);
            let (t, _, _) = meta(cx.fs, c);
            if tiny {
                let s = Rect::new(vr.x, vr.b() - th.fs * 2 - 8, vr.w, th.fs * 2 + 8);
                let old = p.clip_to(vr);
                p.rrect_grad(s, 0, rgba(0, 0), rgba(0, 150));
                p.restore(old);
                p.text_fit(vr.x + 10, vr.b() - th.fs * 3 / 2 - 4, th.fs, &t, rgb(0xFFFFFF), vr.w - 20, Weight::Bold);
            } else {
                p.text_b(vr.x, vr.b() + 10, th.fs_title, &t, th.text);
            }
            let list = self.list(cx.fs);
            let (mut x, ty) = (vr.x, vr.b() + 22 + th.fs_title);
            for &id in list.iter().filter(|_| !tiny) {
                let tr = Rect::new(x, ty, 96, 54);
                if tr.r() > body.r() - 8 || tr.b() > body.b() {
                    break;
                }
                let d = p.dev(tr);
                p.image(cx.thumbs.get(cx.fs, id, d.w, d.h), tr, 5);
                if Some(id) == cur {
                    p.stroke(tr.inset(-2), 6, 2, th.accent);
                }
                self.rows.push((id, tr));
                x += 104;
            }
        } else if self.section == Section::Albums && self.album.is_none() {
            let list = self.list(cx.fs);
            let mut albums: Vec<(String, String, Id)> = Vec::new();
            for &id in &list {
                let (_, a, al) = meta(cx.fs, id);
                if !albums.iter().any(|x| x.0 == al) {
                    albums.push((al, a, id));
                }
            }
            let cw = 170;
            let cols = ((body.w - 24) / cw).max(1);
            for (i, (al, ar, id)) in albums.iter().enumerate() {
                let x = body.x + 16 + (i as i32 % cols) * cw;
                let y = body.y + 16 + (i as i32 / cols) * (cw + 40) - self.scroll;
                let ar_r = Rect::new(x, y, cw - 20, cw - 20);
                let d = p.dev(ar_r);
                let b = cx.thumbs.get(cx.fs, *id, d.w, d.h).clone();
                p.shadow(ar_r, 8, 10, 4, rgba(0, 60));
                p.image(&b, ar_r, 8);
                p.text_fit(x, ar_r.b() + 6, th.fs, al, th.text, cw - 20, Weight::Medium);
                p.text_fit(x, ar_r.b() + 8 + th.fs, th.fs_small, ar, th.text2, cw - 20, Weight::Regular);
                self.albums_r.push((ar_r, al.clone()));
            }
            self.content_h = ((albums.len() as i32 + cols - 1) / cols) * (cw + 40) + 30;
        } else {
            let list = self.list(cx.fs);
            let rh = th.row_h + 6;
            // Intestazione
            let hdr = Rect::new(body.x, body.y, body.w, rh);
            let cols = [("Titolo", 0), ("Artista", 45), ("Album", 70), ("Durata", 90)];
            for (label, pct) in cols {
                let x = if pct == 90 { hdr.r() - 22 - p.text_w_ex(th.fs_small, label, Face::Ui, Weight::Medium) } else { hdr.x + 16 + (hdr.w - 32) * pct / 100 };
                p.text_ex(x, hdr.y + (rh - th.fs_small * 5 / 4) / 2, th.fs_small, label, th.text2, Face::Ui, Weight::Medium);
            }
            p.fill(Rect::new(body.x + 12, hdr.b() - 1, body.w - 24, 1), th.sep);
            for (i, &id) in list.iter().enumerate() {
                let row = Rect::new(body.x + 6, hdr.b() + 2 + i as i32 * rh - self.scroll, body.w - 12, rh);
                self.rows.push((id, row));
                if row.b() < hdr.b() || row.y > body.b() {
                    continue;
                }
                let sel = self.sel == Some(id);
                if sel {
                    p.rrect(row, 6, th.accent);
                } else if i % 2 == 1 {
                    p.rrect(row, 6, if th.dark { rgba(0xFFFFFF, 8) } else { rgba(0, 8) });
                }
                let fg = if sel { rgb(0xFFFFFF) } else { th.text };
                let fg2 = if sel { rgba(0xFFFFFF, 200) } else { th.text2 };
                let (t, a, al) = meta(cx.fs, id);
                let w = row.w - 20;
                let ty = row.y + (rh - th.fs * 5 / 4) / 2;
                let k = rh - 10;
                let art = Rect::new(row.x + 8, row.y + 5, k, k);
                let d = p.dev(art);
                cover(p, cx, id, art, d, 3);
                if Some(id) == cur && self.playing {
                    // Barrette animate al posto della copertina.
                    p.rrect(art, 3, rgba(0, 120));
                    for k2 in 0..3 {
                        let hgt = 3 + ((sin1024((self.pos / 4) as i32 + k2 * 300).abs() * (art.h - 8)) / 1024);
                        p.fill(Rect::new(art.x + 4 + k2 * (art.w - 8) / 3, art.b() - 4 - hgt, (art.w - 8) / 3 - 2, hgt), rgb(0xFFFFFF));
                    }
                }
                p.text_fit(row.x + 14 + k, ty, th.fs, &t, if Some(id) == cur && !sel { th.accent } else { fg }, w * 45 / 100 - k - 10, Weight::Medium);
                p.text_fit(row.x + 10 + w * 45 / 100, ty, th.fs, &a, fg2, w * 25 / 100 - 8, Weight::Regular);
                p.text_fit(row.x + 10 + w * 70 / 100, ty, th.fs, &al, fg2, w * 20 / 100 - 8, Weight::Regular);
                let dur = mmss(secs(cx.fs, id) * 1000);
                let dw = p.text_w(th.fs, &dur);
                p.text(row.r() - dw - 16, ty, th.fs, &dur, fg2);
            }
            self.content_h = list.len() as i32 * rh + rh + 10;
            if list.is_empty() {
                p.text_center(body, th.fs_title, "Nessun elemento", th.text3, Weight::Medium);
            }
        }
        ui::scrollbar(p, body.inset(2), self.content_h, body.h, self.scroll, &th);
        p.restore(old);
        // Barra di riproduzione.
        p.fill(bar, th.toolbar);
        p.fill(Rect::new(bar.x, bar.y, bar.w, 1), th.sep);
        self.ctrl.clear();
        let k = bar.h - 20;
        let art = Rect::new(bar.x + 12, bar.y + 10, k, k);
        // stretta: solo precedente/play/successivo a destra e avanzamento a filo del bordo
        let compact = bar.w < 560;
        let tw = if compact { bar.r() - 150 - art.r() } else { bar.w / 4 };
        if let Some(c) = cur {
            let d = p.dev(art);
            cover(p, cx, c, art, d, 6);
            let (t, a, _) = meta(cx.fs, c);
            p.text_fit(art.r() + 12, art.y + 4, th.fs, &t, th.text, tw, Weight::Bold);
            p.text_fit(art.r() + 12, art.y + 8 + th.fs, th.fs_small, &a, th.text2, tw, Weight::Regular);
        } else {
            draw_app(p, cx.icons, AppIcon::Music, art);
            p.text(art.r() + 12, art.cy() - th.fs / 2, th.fs, "Nessun brano", th.text2);
        }
        let bs = 18;
        let play = if self.playing { Sym::Pause } else { Sym::Play };
        let (cxm, cy) = if compact { (bar.r() - 74, bar.cy()) } else { (bar.x + bar.w / 2, bar.y + 22) };
        let full = [(Sym::Shuffle, -100, 5u8, self.shuffle), (Sym::Prev, -50, 3, false), (play, 0, 1, false), (Sym::Next, 50, 2, false), (Sym::Repeat, 100, 6, self.repeat)];
        for &(s, dx, id, on) in if compact { &full[1..4] } else { &full[..] } {
            let dx = if compact { dx * 44 / 50 } else { dx };
            let sz = if id == 1 { bs + 6 } else { bs };
            let br = Rect::new(cxm + dx - sz / 2, cy - sz / 2, sz, sz);
            draw_sym(p, cx.icons, s, br, if on { th.accent } else { th.text });
            self.ctrl.push((br.inset(-6), id));
        }
        let dur = cur.map(|c| secs(cx.fs, c) * 1000).unwrap_or(0).max(1);
        let done = |w: i32| (w as i64 * self.pos as i64 / dur as i64) as i32;
        if compact {
            p.fill(Rect::new(bar.x, bar.y, bar.w, 3), th.sel_soft);
            p.fill(Rect::new(bar.x, bar.y, done(bar.w), 3), th.accent);
            self.seek = Rect::new(bar.x, bar.y, bar.w, 6);
            self.vol = Rect::default();
        } else {
            let sk = Rect::new(cxm - (bar.w / 5).min(220), bar.b() - 26, 2 * (bar.w / 5).min(220), 14);
            let t = mmss(self.pos);
            let tw = p.text_w(th.fs_small, &t);
            p.text(sk.x - 10 - tw, sk.y - 1, th.fs_small, &t, th.text2);
            p.text(sk.r() + 10, sk.y - 1, th.fs_small, &mmss(dur), th.text2);
            p.rrect(Rect::new(sk.x, sk.cy() - 2, sk.w, 4), 2, th.sel_soft);
            p.rrect(Rect::new(sk.x, sk.cy() - 2, done(sk.w), 4), 2, th.text2);
            self.seek = sk;
            let vr = Rect::new(bar.r() - 130, bar.cy() - 10, 100, 20);
            if vr.x - 30 > sk.r() + 50 {
                draw_sym(p, cx.icons, Sym::Volume, Rect::new(vr.x - 24, vr.cy() - 8, 16, 16), th.text2);
                ui::slider(p, vr, cx.media.volume, &th);
                self.vol = vr;
            } else {
                self.vol = Rect::default();
            }
        }
        self.sync(cx);
    }

    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, clicks: u8, _m: Mods) {
        if let Some(&(_, s)) = self.side.iter().find(|(r, _)| r.contains(x, y)) {
            self.section = s;
            self.album = None;
            self.scroll = 0;
            return;
        }
        if let Some(&(_, id)) = self.ctrl.iter().find(|(r, _)| r.contains(x, y)) {
            match id {
                1 => self.toggle(cx.fs),
                2 => self.next(cx.fs, 1),
                3 => {
                    if self.pos > 3000 {
                        self.pos = 0
                    } else {
                        self.next(cx.fs, -1)
                    }
                }
                5 => self.shuffle = !self.shuffle,
                6 => self.repeat = !self.repeat,
                _ => {}
            }
            return;
        }
        if self.seek.inset(-4).contains(x, y) {
            self.dragging = 1;
            self.drag(cx, x, y);
            return;
        }
        if self.vol.inset(-4).contains(x, y) {
            self.dragging = 2;
            self.drag(cx, x, y);
            return;
        }
        if let Some((_, al)) = self.albums_r.iter().find(|(r, _)| r.contains(x, y)) {
            self.album = Some(al.clone());
            return;
        }
        if let Some(&(id, _)) = self.rows.iter().find(|(_, r)| r.contains(x, y)) {
            self.sel = Some(id);
            if clicks >= 2 || self.section == Section::Videos {
                let sec = self.section;
                let al = self.album.clone();
                self.queue = self.list(cx.fs);
                self.idx = self.queue.iter().position(|&q| q == id).unwrap_or(0);
                self.pos = 0;
                self.playing = true;
                self.section = sec;
                self.album = al;
            }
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

    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        match k {
            Key::Char(' ') => self.toggle(cx.fs),
            Key::Right if m.cmd() => self.next(cx.fs, 1),
            Key::Left if m.cmd() => self.next(cx.fs, -1),
            Key::Up if m.cmd() => cx.media.volume = (cx.media.volume + 100).min(1000),
            Key::Down if m.cmd() => cx.media.volume = (cx.media.volume - 100).max(0),
            Key::Enter => {
                if let Some(s) = self.sel {
                    self.play_file(cx.fs, s);
                }
            }
            Key::Esc if self.album.is_some() => self.album = None,
            _ => return false,
        }
        true
    }

    fn tick(&mut self, cx: &mut Ctx) -> bool {
        // Comandi dal Centro di controllo: qui e non in `draw`, così barra del titolo e
        // contenuto vedono già lo stesso stato.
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
            if core::mem::take(&mut self.claimed) {
                cx.media.out.release(AppKind::Music);
            }
            return cmd != 0;
        }
        self.pos += dt;
        self.sound(cx);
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
        vec![(
            "Controlli",
            vec![
                MenuItem::new(if self.playing { "Pausa" } else { "Riproduci" }, "Spazio", 500),
                MenuItem::new("Successivo", "Cmd →", 501),
                MenuItem::new("Precedente", "Cmd ←", 502),
                MenuItem::sep(),
                MenuItem::new("Casuale", "", 503).on(self.shuffle),
                MenuItem::new("Ripeti", "", 504).on(self.repeat),
                MenuItem::sep(),
                MenuItem::new("Alza volume", "Cmd ↑", 505),
                MenuItem::new("Abbassa volume", "Cmd ↓", 506),
            ],
        )]
    }

    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        match id {
            500 => self.toggle(cx.fs),
            501 => self.next(cx.fs, 1),
            502 => self.next(cx.fs, -1),
            503 => self.shuffle = !self.shuffle,
            504 => self.repeat = !self.repeat,
            505 => cx.media.volume = (cx.media.volume + 100).min(1000),
            506 => cx.media.volume = (cx.media.volume - 100).max(0),
            _ => {}
        }
    }
}
