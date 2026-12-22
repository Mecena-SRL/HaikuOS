//! Proiettore: lettore di filmati sul modello di QuickTime Player (logica in `suite::proiettore`).
//!
//! - L'immagine riempie la finestra su fondo nero; i comandi sono una capsula di vetro che compare
//!   col mouse e sparisce dopo 3 s mentre si guarda (sempre in vista se il filmato è fermo).
//! - Barra del tempo trascinabile (si ferma mentre la sposti), salto di 10 s, volume, velocità
//!   da 0,25× a 4×, sottotitoli `.srt` accanto al file, passo di un fotogramma.
//! - **Taglia** (Cmd T): barra gialla con due maniglie, come QuickTime; **Dividi clip**, ruota,
//!   capovolgi, annulla e ripeti; **Esporta**: Originale (senza ricodificare), 1080p/720p/480p, audio.
//! - **Ispettore** (Cmd I): formato, codec, dimensioni, fotogrammi al secondo, e se si decodifica.
//! - Un file con codec che non sappiamo decodificare (H.264, AAC…) si apre lo stesso: ispettore,
//!   taglio e unione senza ricodifica restano disponibili.
use crate::app::*;
use crate::fs::{Fs, Id, Kind};
use crate::geom::*;
use crate::icons::{draw_app, draw_sym, AppIcon, Sym};
use crate::input::{Key, Mods};
use crate::paint::{Bitmap, Painter};
use crate::text::Weight;
use crate::ui;
use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use suite::audio::Sink;
use suite::proiettore::{clock, export, fit_rect, Fit, Player, SPEEDS};

/// Cosa c'è sotto il puntatore.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Hit {
    PlayPause,
    Back,
    Forward,
    Mute,
    Volume,
    Speed,
    Subs,
    Trim,
    Share,
    Scrub,
    TrimIn,
    TrimOut,
    TrimOk,
    TrimCancel,
    Record,
    /// La capsula stessa: i clic nei vuoti non fanno niente.
    Hud,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Drag {
    None,
    /// Barra del tempo; `bool`: stava suonando.
    Scrub(bool),
    Volume,
    TrimIn,
    TrimOut,
}

/// Esportazione in corso.
struct Job {
    x: export::Exporter,
    name: String,
    dir: Id,
}

/// Quanto resta in vista la capsula dei comandi mentre si guarda.
const HUD_MS: u32 = 3000;

// id dei menu
const M_REC: u16 = 10;
const M_EXPORT: u16 = 20; // + indice della preimpostazione
const M_UNDO: u16 = 30;
const M_REDO: u16 = 31;
const M_TRIM: u16 = 32;
const M_SPLIT: u16 = 33;
const M_DELETE: u16 = 34;
const M_ROT_L: u16 = 35;
const M_ROT_R: u16 = 36;
const M_FLIP_H: u16 = 37;
const M_FLIP_V: u16 = 38;
const M_RESET: u16 = 40;
const M_INFO: u16 = 54;
const M_SUBS: u16 = 56;
const M_SPEED: u16 = 60; // + indice di SPEEDS
const M_LOOP: u16 = 68;
const M_MUTE: u16 = 69;
const M_STEP_B: u16 = 70;
const M_STEP_F: u16 = 71;

pub struct Proiettore {
    pub file: Option<Id>,
    name: String,
    player: Option<Player>,
    err: Option<String>,
    fit: Fit,
    /// Volume scelto nella capsula, 0..=1 (poi moltiplicato per quello del sistema).
    vol: f32,
    hud_until: u32,
    moved: bool,
    mouse: (i32, i32),
    drag: Drag,
    hits: Vec<(Rect, Hit)>,
    track: Rect,
    vol_track: Rect,
    /// Modalità Taglia: inizio e fine in ms.
    trim: Option<(u32, u32)>,
    info: bool,
    claimed: bool,
    last_ms: u32,
    now: u32,
    /// Fotogramma già convertito in bitmap e quale (contatore `Stats::shown`).
    shot: Option<(u32, Bitmap)>,
    job: Option<Job>,
    toast: Option<(String, u32)>,
}

impl Proiettore {
    pub fn new(fs: &Fs, file: Option<Id>) -> Proiettore {
        let mut a = Proiettore { file: None, name: String::new(), player: None, err: None, fit: Fit::Fit, vol: 1.0, hud_until: u32::MAX, moved: false, mouse: (0, 0), drag: Drag::None, hits: Vec::new(), track: Rect::default(), vol_track: Rect::default(), trim: None, info: false, claimed: false, last_ms: 0, now: 0, shot: None, job: None, toast: None };
        if let Some(f) = file.filter(|&f| fs.exists(f)) {
            a.load(fs, f);
        }
        a
    }

    fn load(&mut self, fs: &Fs, f: Id) {
        self.file = Some(f);
        self.name = fs.node(f).name.clone();
        self.err = None;
        match &fs.node(f).kind {
            Kind::Blob(b) => match Player::open(&self.name, b.clone()) {
                Ok(mut p) => {
                    // sottotitoli: un .srt con lo stesso nome nella stessa cartella
                    let stem = self.name.rsplit_once('.').map_or(self.name.as_str(), |x| x.0);
                    let srt = fs.children(fs.node(f).parent).into_iter().find(|&i| {
                        let n = &fs.node(i).name;
                        n.len() == stem.len() + 4 && n.starts_with(stem) && n[stem.len()..].eq_ignore_ascii_case(".srt")
                    });
                    if let Some(t) = srt.and_then(|i| match &fs.node(i).kind {
                        Kind::Blob(b) => core::str::from_utf8(b).ok().map(String::from),
                        _ => fs.text(i).map(String::from),
                    }) {
                        p.load_subtitles(&t);
                    }
                    self.player = Some(p);
                }
                Err(e) => (self.player, self.err) = (None, Some(e)),
            },
            _ => (self.player, self.err) = (None, Some("Questo non è un filmato vero: aprilo con Musica / Not a real movie".into())),
        }
    }

    // ------------------------------------------------------------ comandi

    fn say(&mut self, t: &str) {
        self.toast = Some((t.into(), self.now.wrapping_add(2500)));
    }

    fn undo_edit(&mut self, redo: bool) {
        let Some(p) = &mut self.player else { return };
        if !(if redo { p.redo() } else { p.undo() }) {
            self.say("Niente da annullare");
        }
    }

    fn trim_start(&mut self) {
        if let Some(p) = &self.player {
            self.trim = Some((0, p.ms()));
        }
    }

    fn trim_commit(&mut self) {
        let (Some(p), Some((a, b))) = (&mut self.player, self.trim.take()) else { return };
        match p.trim(a, b) {
            Ok(()) => self.say("Tagliato: Cmd Z per annullare"),
            Err(_) => self.say("Intervallo vuoto"),
        }
    }

    fn do_split(&mut self) {
        if let Some(p) = &mut self.player {
            if !p.split() {
                self.say("Sposta la testina dove vuoi dividere");
            }
        }
    }

    fn delete_clip(&mut self) {
        let Some(p) = &mut self.player else { return };
        let i = p.edit.locate(p.pos).map_or(0, |x| x.0);
        if p.delete_clip(i).is_err() {
            self.say("Deve restare almeno una clip");
        }
    }

    fn set_speed(&mut self, s: f32) {
        if let Some(p) = &mut self.player {
            p.set_speed(s);
        }
        self.say(&format!("Velocità {}", speed_label(s)));
    }

    fn start_export(&mut self, cx: &mut Ctx, key: &str) {
        let (Some(p), Some(f)) = (&self.player, self.file) else { return };
        if self.job.is_some() {
            return self.say("Un'esportazione è già in corso");
        }
        let Some(pr) = export::preset(key) else { return };
        match export::Exporter::new(p, pr) {
            Ok(x) => {
                let dir = if cx.fs.exists(f) { cx.fs.node(f).parent } else { cx.fs.movies };
                self.job = Some(Job { x, name: self.name.clone(), dir });
            }
            Err(e) => self.say(&e),
        }
    }

    /// Il compito rapido del pulsante Condividi: l'originale senza ricodificare, o 720p se serve.
    fn quick_export(&mut self, cx: &mut Ctx) {
        let key = match &self.player {
            Some(p) if p.edit.transformed() || !p.edit.edited() && !p.playable() => "720p",
            Some(p) if !p.edit.edited() => return self.say("Niente da esportare: taglia, ruota o dividi prima"),
            _ => "originale",
        };
        self.start_export(cx, key);
    }

    fn step_job(&mut self, cx: &mut Ctx) -> bool {
        let Some(j) = &mut self.job else { return false };
        // due fotogrammi a giro: la finestra resta viva
        let mut done = false;
        for _ in 0..2 {
            match j.x.step() {
                Ok(true) => {
                    done = true;
                    break;
                }
                Ok(false) => {}
                Err(e) => {
                    self.job = None;
                    self.say(&e);
                    return true;
                }
            }
        }
        if done {
            let Job { x, name, dir } = self.job.take().unwrap();
            match x.finish() {
                Ok((ext, bytes)) => {
                    let base = export::out_name(&name, ext);
                    let free = cx.fs.free_name(dir, &base);
                    let n = bytes.len() as u64;
                    cx.fs.add(dir, &free, Kind::Blob(bytes), n, cx.now_min);
                    self.say(&format!("Salvato: {free}"));
                    cx.reqs.push(Req::Notify { app: AppKind::Proiettore, title: "Esportazione finita".into(), body: free });
                }
                Err(e) => self.say(&e),
            }
        }
        true
    }

    /// Posizione 0..=1 della barra del tempo → ms.
    fn scrub_ms(&self, x: i32) -> u32 {
        let ms = self.player.as_ref().map_or(0, |p| p.ms()) as i64;
        ((x - self.track.x).clamp(0, self.track.w.max(1)) as i64 * ms / self.track.w.max(1) as i64) as u32
    }

    fn x_of(&self, ms: u32) -> i32 {
        let tot = self.player.as_ref().map_or(1, |p| p.ms().max(1)) as i64;
        self.track.x + (ms as i64 * self.track.w as i64 / tot) as i32
    }

    fn show_hud(&mut self) {
        self.hud_until = self.now.wrapping_add(HUD_MS);
    }

    fn hud_visible(&self) -> bool {
        let playing = self.player.as_ref().is_some_and(|p| p.playing);
        !playing || self.trim.is_some() || self.drag != Drag::None || (self.hud_until.wrapping_sub(self.now) as i32) > 0
    }

    fn exec(&mut self, cx: &mut Ctx, id: u16) {
        match id {
            M_REC => cx.reqs.push(Req::ScreenRecord),
            i if (M_EXPORT..M_EXPORT + export::PRESETS.len() as u16).contains(&i) => {
                let key = export::PRESETS[(i - M_EXPORT) as usize].key;
                self.start_export(cx, key);
            }
            M_UNDO => self.undo_edit(false),
            M_REDO => self.undo_edit(true),
            M_TRIM => self.trim_start(),
            M_SPLIT => self.do_split(),
            M_DELETE => self.delete_clip(),
            M_ROT_L | M_ROT_R => {
                if let Some(p) = &mut self.player {
                    p.rotate(id == M_ROT_R);
                }
            }
            M_FLIP_H | M_FLIP_V => {
                if let Some(p) = &mut self.player {
                    p.flip(id == M_FLIP_H);
                }
            }
            M_RESET => {
                if let Some(p) = &mut self.player {
                    p.edit.reset();
                    p.seek(0);
                }
            }
            50 => self.fit = Fit::Fit,
            51 => self.fit = Fit::Fill,
            52 => self.fit = Fit::Actual,
            M_INFO => self.info = !self.info,
            M_SUBS => {
                if let Some(p) = &mut self.player {
                    p.subs_on = !p.subs_on;
                }
            }
            i if (M_SPEED..M_SPEED + SPEEDS.len() as u16).contains(&i) => self.set_speed(SPEEDS[(i - M_SPEED) as usize]),
            M_LOOP => {
                if let Some(p) = &mut self.player {
                    p.looping = !p.looping;
                }
            }
            M_MUTE => {
                if let Some(p) = &mut self.player {
                    p.muted = !p.muted;
                }
            }
            M_STEP_B | M_STEP_F => {
                if let Some(p) = &mut self.player {
                    p.step(if id == M_STEP_F { 1 } else { -1 });
                }
            }
            _ => {}
        }
        self.show_hud();
    }

    fn items_edit(&self) -> Vec<MenuItem> {
        let p = self.player.as_ref();
        let has = p.is_some();
        vec![
            MenuItem::new("Annulla", "Cmd Z", M_UNDO).enabled(p.is_some_and(|p| p.edit.can_undo())),
            MenuItem::new("Ripeti", "Cmd Maiusc Z", M_REDO).enabled(p.is_some_and(|p| p.edit.can_redo())),
            MenuItem::sep(),
            MenuItem::new("Taglia…", "Cmd T", M_TRIM).sym(Sym::Scissors).enabled(has),
            MenuItem::new("Dividi clip", "Cmd Y", M_SPLIT).sym(Sym::Split).enabled(has),
            MenuItem::new("Elimina clip", "", M_DELETE).enabled(p.is_some_and(|p| p.edit.clips.len() > 1)),
            MenuItem::sep(),
            MenuItem::new("Ruota a sinistra", "Cmd L", M_ROT_L).sym(Sym::Rotate).enabled(has),
            MenuItem::new("Ruota a destra", "Cmd R", M_ROT_R).sym(Sym::RotateCw).enabled(has),
            MenuItem::new("Capovolgi orizzontalmente", "", M_FLIP_H).sym(Sym::FlipH).enabled(has),
            MenuItem::new("Capovolgi verticalmente", "", M_FLIP_V).sym(Sym::FlipV).enabled(has),
            MenuItem::sep(),
            MenuItem::new("Ripristina l'originale", "", M_RESET).enabled(p.is_some_and(|p| p.edit.edited())),
        ]
    }
}

fn speed_label(s: f32) -> String {
    // 0,25× · 0,5× · 1× · 1,25×
    let hundredths = (s * 100.0 + 0.5) as u32;
    if hundredths % 100 == 0 {
        format!("{}×", hundredths / 100)
    } else if hundredths % 10 == 0 {
        format!("{},{}×", hundredths / 100, hundredths / 10 % 10)
    } else {
        format!("{},{:02}×", hundredths / 100, hundredths % 100)
    }
}

impl App for Proiettore {
    fn kind(&self) -> AppKind {
        AppKind::Proiettore
    }
    fn title(&self, _fs: &Fs) -> String {
        match (&self.player, self.name.is_empty()) {
            (Some(p), false) if p.edit.edited() => format!("{} — Modificato", self.name),
            (_, false) => self.name.clone(),
            _ => "Proiettore".into(),
        }
    }
    fn size(&self) -> (i32, i32) {
        // la misura dell'immagine, entro lo schermo (resta la capsula sopra)
        match &self.player {
            Some(p) if p.has_picture() => {
                let (w, h) = p.picture_size();
                let k = (860.0 / w.max(1) as f32).min(520.0 / h.max(1) as f32).min(1.0);
                (((w as f32 * k) as i32).max(480), ((h as f32 * k) as i32).max(272))
            }
            _ => (720, 440),
        }
    }
    fn min_size(&self) -> (i32, i32) {
        (320, 200)
    }

    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        let p = self.player.as_ref();
        let exports: Vec<MenuItem> = export::PRESETS.iter().enumerate().map(|(i, e)| MenuItem::new(e.label, "", M_EXPORT + i as u16).enabled(p.is_some())).collect();
        let mut file = vec![MenuItem::new("Nuova registrazione dello schermo", "Cmd Maiusc 5", M_REC).sym(Sym::Record), MenuItem::sep()];
        file.extend(exports);
        let speeds: Vec<MenuItem> = SPEEDS.iter().enumerate().map(|(i, &s)| MenuItem::new(&format!("Velocità {}", speed_label(s)), "", M_SPEED + i as u16).on(p.is_some_and(|p| (p.speed - s).abs() < 0.001))).collect();
        let mut play = vec![MenuItem::new("Fotogramma indietro", ",", M_STEP_B).enabled(p.is_some()), MenuItem::new("Fotogramma avanti", ".", M_STEP_F).enabled(p.is_some()), MenuItem::sep()];
        play.extend(speeds);
        play.push(MenuItem::sep());
        play.push(MenuItem::new("Ripeti", "", M_LOOP).on(p.is_some_and(|p| p.looping)));
        play.push(MenuItem::new("Muto", "M", M_MUTE).on(p.is_some_and(|p| p.muted)));
        let view = vec![
            MenuItem::new("Adatta alla finestra", "", 50).on(self.fit == Fit::Fit),
            MenuItem::new("Riempi la finestra", "", 51).on(self.fit == Fit::Fill),
            MenuItem::new("Dimensioni reali", "Cmd 1", 52).on(self.fit == Fit::Actual),
            MenuItem::sep(),
            MenuItem::new("Mostra l'ispettore", "Cmd I", M_INFO).sym(Sym::Info).on(self.info),
            MenuItem::new("Sottotitoli", "", M_SUBS).sym(Sym::Caption).on(p.is_some_and(|p| p.subs_on)).enabled(p.is_some_and(|p| !p.subs.is_empty())),
        ];
        vec![("File", file), ("Modifica", self.items_edit()), ("Vista", view), ("Riproduzione", play)]
    }

    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        self.exec(cx, id);
    }

    fn context(&mut self, _cx: &mut Ctx, _x: i32, _y: i32) -> Option<Vec<MenuItem>> {
        self.player.as_ref()?;
        let mut v = vec![MenuItem::new("Taglia…", "Cmd T", M_TRIM).sym(Sym::Scissors), MenuItem::new("Dividi clip", "Cmd Y", M_SPLIT).sym(Sym::Split), MenuItem::sep()];
        v.extend(self.items_edit().into_iter().skip(7));
        v.push(MenuItem::sep());
        v.push(MenuItem::new("Mostra l'ispettore", "Cmd I", M_INFO).sym(Sym::Info).on(self.info));
        Some(v)
    }

    fn immersive(&self) -> bool {
        true
    }

    fn chrome_visible(&self) -> bool {
        self.hud_visible()
    }

    fn hover(&mut self, x: i32, y: i32) -> Cursor {
        if self.mouse != (x, y) {
            self.mouse = (x, y);
            self.moved = true;
        }
        match self.hits.iter().rev().find(|(r, _)| r.contains(x, y)).map(|h| h.1) {
            Some(Hit::TrimIn | Hit::TrimOut) => Cursor::ResizeH,
            Some(_) => Cursor::Hand,
            None => Cursor::Arrow,
        }
    }

    fn tick(&mut self, cx: &mut Ctx) -> bool {
        let dt = cx.now_ms.wrapping_sub(self.last_ms).min(500);
        let first = self.last_ms == 0;
        self.last_ms = cx.now_ms;
        self.now = cx.now_ms;
        if first {
            self.show_hud();
        }
        let mut redraw = core::mem::take(&mut self.moved);
        if redraw {
            self.show_hud();
        }
        if let Some((_, until)) = &self.toast {
            if (until.wrapping_sub(cx.now_ms) as i32) <= 0 {
                self.toast = None;
                redraw = true;
            }
        }
        redraw |= self.step_job(cx);
        let master = cx.media.volume.clamp(0, 1000) as f32 / 1000.0;
        let Some(p) = &mut self.player else { return redraw };
        p.volume = self.vol * if cx.media.volume == 0 && !cx.media.out.live() { 1.0 } else { master };
        if p.playing {
            let live = cx.media.out.live();
            if live && !self.claimed {
                self.claimed = true;
                cx.media.out.claim(AppKind::Proiettore);
            }
            let out: Option<&mut dyn Sink> = cx.media.out.sink(AppKind::Proiettore).map(|o| o as &mut dyn Sink);
            redraw |= p.tick(dt, out);
            // la capsula si nasconde da sola: un ultimo ridisegno quando scade
            redraw |= !self.hud_visible() && self.hud_until != u32::MAX;
        } else if self.claimed {
            self.claimed = false;
            cx.media.out.release(AppKind::Proiettore);
        }
        redraw || self.job.is_some()
    }

    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        self.hits.clear();
        p.fill(r, rgb(0x000000));
        let compact = r.w < 520;
        let hud_vis = self.hud_visible();
        let Some(pl) = self.player.as_mut() else {
            self.draw_welcome(cx, p, r);
            return;
        };
        // l'immagine
        let (pw, _) = pl.picture_size();
        if pl.has_picture() && pw > 0 {
            // un fotogramma nuovo diventa bitmap una volta sola, non a ogni ridisegno
            let fresh = pl.frame().is_some();
            let shown = pl.stats.shown;
            if fresh && self.shot.as_ref().map(|s| s.0) != Some(shown) {
                if let Some(i) = pl.frame() {
                    self.shot = Some((shown, Bitmap { w: i.w as i32, h: i.h as i32, px: i.px.clone() }));
                }
            }
            if let Some((_, b)) = &self.shot {
                let (x, y, w, h) = fit_rect(self.fit, (b.w as u32, b.h as u32), (r.w, r.h));
                let old = p.clip_to(r);
                p.image(b, Rect::new(r.x + x, r.y + y, w, h), 0);
                p.restore(old);
            }
        } else {
            // solo suono, o codec che non si decodifica
            let (sym, msg) = if pl.info().has_video() { (Sym::Film, "Questo video non si può ancora guardare: l'ispettore dice perché") } else { (Sym::Music, "Solo audio") };
            let c = Rect::new(r.x + r.w / 2 - 28, r.y + r.h / 2 - 56, 56, 56);
            draw_sym(p, cx.icons, sym, c, rgba(0xFFFFFF, 90));
            p.text_center(Rect::new(r.x + 16, r.y + r.h / 2 + 4, r.w - 32, th.fs * 2), th.fs, msg, rgba(0xFFFFFF, 150), Weight::Medium);
        }
        // sottotitolo
        if let Some(t) = pl.subtitle() {
            let lines: Vec<&str> = t.lines().collect();
            let fs = if compact { th.fs } else { th.fs * 5 / 4 };
            let bottom = r.b() - if hud_vis { 92 } else { 24 };
            for (i, l) in lines.iter().rev().enumerate() {
                let w = p.text_w(fs, l);
                let (x, y) = (r.x + (r.w - w) / 2, bottom - (i as i32 + 1) * (fs * 3 / 2));
                p.rrect(Rect::new(x - 8, y - 2, w + 16, fs * 3 / 2 + 2), 5, rgba(0x000000, 170));
                p.text(x, y, fs, l, rgb(0xFFFFFF));
            }
        }
        if self.info {
            self.draw_info(cx, p, r);
        }
        if hud_vis {
            self.draw_hud(cx, p, r, compact);
        }
        // avanzamento dell'esportazione, avviso
        if let Some(j) = &self.job {
            let w = 260.min(r.w - 24);
            let card = Rect::new(r.x + (r.w - w) / 2, r.y + 14, w, 46);
            p.frost(card, 12, rgba(0x1C1C1E, 190));
            let done = if j.x.total == 0 { 0 } else { (j.x.done * 100 / j.x.total).min(100) };
            p.text_fit(card.x + 12, card.y + 8, th.fs_small, &format!("Esporto {} · {}%", j.x.preset.label, done), rgb(0xFFFFFF), w - 24, Weight::Medium);
            let bar = Rect::new(card.x + 12, card.b() - 14, w - 24, 5);
            p.rrect(bar, 2, rgba(0xFFFFFF, 60));
            p.rrect(Rect::new(bar.x, bar.y, (bar.w * done as i32 / 100).max(4), bar.h), 2, th.accent);
        } else if let Some((t, _)) = &self.toast {
            let w = (p.text_w(th.fs_small, t) + 28).min(r.w - 24);
            let card = Rect::new(r.x + (r.w - w) / 2, r.y + 14, w, th.fs_small * 2 + 6);
            p.frost(card, 12, rgba(0x1C1C1E, 190));
            p.text_center(card, th.fs_small, t, rgb(0xFFFFFF), Weight::Medium);
        }
    }

    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, clicks: u8, _m: Mods) {
        self.show_hud();
        let hit = self.hits.iter().rev().find(|(r, _)| r.contains(x, y)).map(|h| h.1);
        let Some(h) = hit else {
            // sull'immagine: un clic ferma e riparte, il doppio clic (di sistema) ingrandisce
            if clicks == 1 {
                if let Some(p) = &mut self.player {
                    p.toggle();
                }
            }
            return;
        };
        match h {
            Hit::PlayPause => {
                if let Some(p) = &mut self.player {
                    p.toggle();
                }
            }
            Hit::Back | Hit::Forward => {
                if let Some(p) = &mut self.player {
                    p.skip(if h == Hit::Back { -10_000 } else { 10_000 });
                }
            }
            Hit::Mute => {
                if let Some(p) = &mut self.player {
                    p.muted = !p.muted;
                }
            }
            Hit::Volume => {
                self.drag = Drag::Volume;
                self.vol = ((x - self.vol_track.x) as f32 / self.vol_track.w.max(1) as f32).clamp(0.0, 1.0);
                if let Some(p) = &mut self.player {
                    p.muted = false;
                }
            }
            Hit::Speed => {
                let cur = self.player.as_ref().map_or(1.0, |p| p.speed);
                let next = SPEEDS.iter().copied().find(|&s| s > cur + 0.001).unwrap_or(SPEEDS[0]);
                self.set_speed(next);
            }
            Hit::Subs => {
                if let Some(p) = &mut self.player {
                    if p.subs.is_empty() {
                        self.say("Nessun sottotitolo: metti un .srt con lo stesso nome");
                    } else {
                        p.subs_on = !p.subs_on;
                    }
                }
            }
            Hit::Trim => self.trim_start(),
            Hit::Share => self.quick_export(cx),
            Hit::Scrub => {
                if let Some(p) = &mut self.player {
                    let was = p.playing;
                    p.pause();
                    self.drag = Drag::Scrub(was);
                    let ms = self.scrub_ms(x);
                    if let Some(p) = &mut self.player {
                        p.seek(ms);
                    }
                }
            }
            Hit::TrimIn => self.drag = Drag::TrimIn,
            Hit::TrimOut => self.drag = Drag::TrimOut,
            Hit::TrimOk => self.trim_commit(),
            Hit::TrimCancel => self.trim = None,
            Hit::Record => cx.reqs.push(Req::ScreenRecord),
            Hit::Hud => {}
        }
    }

    fn drag(&mut self, _cx: &mut Ctx, x: i32, _y: i32) {
        self.moved = true;
        let ms = self.scrub_ms(x);
        match self.drag {
            Drag::Scrub(_) => {
                if let Some(p) = &mut self.player {
                    p.seek(ms);
                }
            }
            Drag::Volume => self.vol = ((x - self.vol_track.x) as f32 / self.vol_track.w.max(1) as f32).clamp(0.0, 1.0),
            Drag::TrimIn => {
                if let Some((a, b)) = &mut self.trim {
                    *a = ms.min(b.saturating_sub(200));
                    if let Some(p) = &mut self.player {
                        p.seek(*a);
                    }
                }
            }
            Drag::TrimOut => {
                if let Some((a, b)) = &mut self.trim {
                    *b = ms.max(*a + 200);
                    let b = *b;
                    if let Some(p) = &mut self.player {
                        p.seek(b);
                    }
                }
            }
            Drag::None => {}
        }
    }

    fn up(&mut self, _cx: &mut Ctx, _x: i32, _y: i32) {
        if let Drag::Scrub(was) = self.drag {
            if was {
                if let Some(p) = &mut self.player {
                    p.play();
                }
            }
        }
        self.drag = Drag::None;
    }

    fn wheel(&mut self, _cx: &mut Ctx, _x: i32, _y: i32, d: i32) {
        if let Some(p) = &mut self.player {
            p.skip(d as i64 * -1000);
        }
        self.show_hud();
    }

    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        self.show_hud();
        if self.player.is_none() {
            return false;
        }
        if m.cmd() {
            let id = match k {
                Key::Char('z') if m.shift => M_REDO,
                Key::Char('z') => M_UNDO,
                Key::Char('t') => M_TRIM,
                Key::Char('y') => M_SPLIT,
                Key::Char('l') => M_ROT_L,
                Key::Char('r') => M_ROT_R,
                Key::Char('i') => M_INFO,
                Key::Char('1') => 52,
                Key::Char('e') => {
                    self.quick_export(cx);
                    return true;
                }
                _ => return false,
            };
            self.exec(cx, id);
            return true;
        }
        let p = self.player.as_mut().unwrap();
        match k {
            Key::Char(' ') => p.toggle(),
            Key::Left if m.shift => p.step(-1),
            Key::Right if m.shift => p.step(1),
            Key::Left => p.skip(-5000),
            Key::Right => p.skip(5000),
            Key::Char(',') => p.step(-1),
            Key::Char('.') => p.step(1),
            Key::Up => self.vol = (self.vol + 0.1).min(1.0),
            Key::Down => self.vol = (self.vol - 0.1).max(0.0),
            Key::Char('m') => p.muted = !p.muted,
            Key::Char('j') => p.slower(),
            Key::Char('k') => p.pause(),
            Key::Char('l') => {
                if !p.playing {
                    p.play();
                } else {
                    p.faster();
                }
            }
            Key::Home => p.seek(0),
            Key::End => p.seek(p.ms()),
            Key::Esc => {
                if self.trim.take().is_none() {
                    if self.info {
                        self.info = false;
                    } else {
                        return false;
                    }
                }
            }
            Key::Enter if self.trim.is_some() => self.trim_commit(),
            _ => return false,
        }
        true
    }
}

impl Proiettore {
    fn draw_welcome(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        p.fill(r, if th.dark { rgb(0x1A1A1C) } else { rgb(0xE9E9EC) });
        let c = Rect::new(r.x + (r.w - 72) / 2, r.y + r.h / 2 - 110, 72, 72);
        draw_app(p, cx.icons, AppIcon::Proiettore, c);
        p.text_center(Rect::new(r.x, c.b() + 8, r.w, th.fs_title * 2), th.fs_title, "Proiettore", th.text, Weight::Bold);
        let msg = self.err.clone().unwrap_or_else(|| "Apri un filmato dai File, o registra lo schermo".into());
        p.text_center(Rect::new(r.x + 16, c.b() + 8 + th.fs_title * 2, r.w - 32, th.fs * 2), th.fs, &msg, th.text2, Weight::Regular);
        let b = Rect::new(r.x + (r.w - 220) / 2, c.b() + 8 + th.fs_title * 2 + th.fs * 3, 220, 32);
        ui::button(p, b, "Registra lo schermo", true, &th);
        self.hits.push((b, Hit::Record));
        let n = Rect::new(b.x, b.b() + 8, 220, th.fs_small * 3);
        p.text_center(n, th.fs_small, "Microfono e fotocamera: non ancora collegati", th.text3, Weight::Regular);
    }

    fn draw_info(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        let Some(pl) = &self.player else { return };
        let i = pl.info();
        let mut rows: Vec<(String, String)> = vec![("Formato".into(), i.format.into()), ("Durata".into(), clock(i.ms)), ("Dimensione".into(), crate::fs::human_size(i.bytes as u64))];
        if i.has_video() {
            rows.push(("Immagine".into(), format!("{}×{} a {}.{:02} fps", i.w, i.h, i.fps100 / 100, i.fps100 % 100)));
        }
        for t in &i.tracks {
            let how = if t.playable { "" } else { " · solo taglio" };
            if t.video {
                rows.push(("Video".into(), format!("{}{how}", t.codec)));
            } else {
                rows.push(("Audio".into(), format!("{} {} Hz {} ch{how}", t.codec, t.rate, t.channels)));
            }
        }
        if !i.meta.title.is_empty() {
            rows.push(("Titolo".into(), i.meta.title.clone()));
        }
        rows.push(("Fotogrammi".into(), format!("{} · saltati {}", pl.stats.shown, pl.stats.dropped)));
        let w = 280.min(r.w - 24);
        let lh = th.fs * 3 / 2 + 4;
        let card = Rect::new(r.r() - w - 12, r.y + 12, w, rows.len() as i32 * lh + 20);
        p.frost(card, 12, rgba(0x1C1C1E, 205));
        for (k, (a, b)) in rows.iter().enumerate() {
            let y = card.y + 10 + k as i32 * lh;
            p.text(card.x + 12, y, th.fs_small, a, rgba(0xFFFFFF, 140));
            p.text_fit(card.x + 92, y, th.fs_small, b, rgb(0xFFFFFF), w - 104, Weight::Medium);
        }
    }

    fn draw_hud(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, compact: bool) {
        let th = *cx.th;
        let Some(pl) = &self.player else { return };
        let two = r.h >= 240;
        let hud_h = if two { 66 } else { 38 };
        let w = (r.w - 24).min(680);
        let hud = Rect::new(r.x + (r.w - w) / 2, r.b() - hud_h - 12, w, hud_h);
        p.shadow(hud, 14, 18, 4, rgba(0x000000, 120));
        p.frost(hud, 14, rgba(0x1C1C1E, 170));
        let white = rgb(0xFFFFFF);
        let dim = rgba(0xFFFFFF, 150);
        let row = Rect::new(hud.x + 10, hud.y + 6, hud.w - 20, 30);
        let btn = |x: i32, s: i32| Rect::new(x, row.y + (row.h - s) / 2, s, s);
        let trimming = self.trim;
        // centro: indietro, play/pausa, avanti
        let cx0 = row.x + row.w / 2;
        if trimming.is_none() {
            let (b, pp, f) = (btn(cx0 - 62, 26), btn(cx0 - 17, 34), btn(cx0 + 36, 26));
            draw_sym(p, cx.icons, Sym::Prev, b, white);
            draw_sym(p, cx.icons, if pl.playing { Sym::Pause } else { Sym::Play }, pp, white);
            draw_sym(p, cx.icons, Sym::Next, f, white);
            self.hits.extend([(b.inset(-4), Hit::Back), (pp.inset(-2), Hit::PlayPause), (f.inset(-4), Hit::Forward)]);
            // sinistra: volume
            let v = btn(row.x, 22);
            draw_sym(p, cx.icons, Sym::Volume, v, if pl.muted { rgba(0xFFFFFF, 90) } else { white });
            self.hits.push((v.inset(-4), Hit::Mute));
            if !compact {
                let t = Rect::new(v.r() + 8, row.y + row.h / 2 - 2, 64, 4);
                p.rrect(t, 2, rgba(0xFFFFFF, 70));
                let lvl = if pl.muted { 0.0 } else { self.vol };
                p.rrect(Rect::new(t.x, t.y, ((t.w as f32 * lvl) as i32).max(3), t.h), 2, white);
                p.circle(t.x + (t.w as f32 * lvl) as i32, t.y + 2, 5, white);
                self.vol_track = t;
                self.hits.push((Rect::new(t.x - 4, row.y, t.w + 8, row.h), Hit::Volume));
            }
            // destra: velocità, sottotitoli, taglia, condividi
            let mut x = row.r();
            let share = btn(x - 24, 24);
            x -= 32;
            let cut = btn(x - 24, 24);
            x -= 32;
            draw_sym(p, cx.icons, Sym::Share, share, white);
            draw_sym(p, cx.icons, Sym::Scissors, cut, white);
            self.hits.extend([(share.inset(-4), Hit::Share), (cut.inset(-4), Hit::Trim)]);
            if !compact {
                let cc = btn(x - 24, 24);
                x -= 32;
                draw_sym(p, cx.icons, Sym::Caption, cc, if pl.subs.is_empty() { rgba(0xFFFFFF, 70) } else if pl.subs_on { white } else { dim });
                self.hits.push((cc.inset(-4), Hit::Subs));
            }
            let lab = speed_label(pl.speed);
            let lw = p.text_w(th.fs, &lab) + 14;
            let sp = Rect::new(x - lw, row.y + 4, lw, row.h - 8);
            p.rrect(sp, 8, rgba(0xFFFFFF, if (pl.speed - 1.0).abs() < 0.001 { 28 } else { 70 }));
            p.text_center(sp, th.fs, &lab, white, Weight::Medium);
            self.hits.push((sp, Hit::Speed));
        } else {
            let (ok, cancel) = (Rect::new(row.r() - 84, row.y + 2, 84, 26), Rect::new(row.r() - 84 - 92, row.y + 2, 84, 26));
            p.rrect(cancel, 7, rgba(0xFFFFFF, 40));
            p.text_center(cancel, th.fs, "Annulla", white, Weight::Medium);
            p.rrect(ok, 7, rgb(0xFFCC00));
            p.text_center(ok, th.fs, "Taglia", rgb(0x1C1C1E), Weight::Bold);
            self.hits.extend([(ok, Hit::TrimOk), (cancel, Hit::TrimCancel)]);
            let (a, b) = trimming.unwrap();
            p.text(row.x, row.y + 6, th.fs, &format!("{} → {}  ({})", clock(a), clock(b), clock(b - a)), white);
        }
        // barra del tempo
        let sy = if two { hud.b() - 22 } else { hud.y + 6 };
        if !two {
            // schermo basso: la barra sta sopra la capsula, a tutta larghezza
            self.track = Rect::new(hud.x + 10, hud.y - 10, hud.w - 20, 6);
        } else {
            let tl = p.text_w(th.fs_small, "00:00:00");
            self.track = Rect::new(hud.x + 12 + tl + 8, sy + 8, hud.w - 24 - 2 * (tl + 8), 6);
            p.text(hud.x + 12, sy + 4, th.fs_small, &clock(pl.pos), dim);
            let left = clock(pl.ms().saturating_sub(pl.pos));
            let left = format!("-{left}");
            let lw = p.text_w(th.fs_small, &left);
            p.text(hud.r() - 12 - lw, sy + 4, th.fs_small, &left, dim);
        }
        let t = self.track;
        p.rrect(t, 3, rgba(0xFFFFFF, 60));
        let play_x = self.x_of(pl.pos);
        match trimming {
            None => {
                p.rrect(Rect::new(t.x, t.y, (play_x - t.x).max(3), t.h), 3, white);
                // un segno a ogni inizio di clip
                for i in 1..pl.edit.clips.len() {
                    let x = self.x_of(pl.edit.start(i));
                    p.fill(Rect::new(x - 1, t.y - 2, 2, t.h + 4), rgb(0x1C1C1E));
                }
                p.circle(play_x, t.y + t.h / 2, 6, white);
            }
            Some((a, b)) => {
                let (ax, bx) = (self.x_of(a), self.x_of(b));
                let bar = Rect::new(ax, t.y - 4, (bx - ax).max(4), t.h + 8);
                p.rrect(bar, 4, rgb(0xFFCC00));
                p.rrect(Rect::new(ax - 5, t.y - 7, 10, t.h + 14), 3, rgb(0xFFCC00));
                p.rrect(Rect::new(bx - 5, t.y - 7, 10, t.h + 14), 3, rgb(0xFFCC00));
                p.fill(Rect::new(play_x - 1, t.y - 8, 2, t.h + 16), white);
                self.hits.push((Rect::new(ax - 9, t.y - 10, 18, t.h + 20), Hit::TrimIn));
                self.hits.push((Rect::new(bx - 9, t.y - 10, 18, t.h + 20), Hit::TrimOut));
            }
        }
        // la barra intera si può premere (sotto le maniglie, che vengono prima)
        let grab = Rect::new(t.x - 6, t.y - 8, t.w + 12, t.h + 16);
        self.hits.insert(0, (grab, Hit::Scrub));
        // il passaggio nella capsula non deve cadere nel clic sull'immagine
        self.hits.insert(0, (hud, Hit::Hud));
    }
}

/// L'app come la crea la scrivania.
pub fn make(fs: &Fs, file: Option<Id>) -> Box<dyn App> {
    Box::new(Proiettore::new(fs, file))
}
