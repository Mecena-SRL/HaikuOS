//! Anteprima rapida (Spazio; bibbia §7, «Player»): un foglio come gli altri. Nella testa il cerchio
//! corallo e «Apri con» a sinistra, il nome a destra; la carta prende il colore della cosa. Un brano o un
//! video suonano subito coi tasti del player di sistema, e chiudendo si fermano.
use super::*;
use crate::fs::{human_size, Sort};
use crate::player::{Misura, Velo, SCHEDA};

#[derive(Default)]
pub(super) struct Rapida {
    f: Option<Id>,
    /// Cosa suona qui: il player del sistema è fermo intanto.
    m: Media,
    velo: Velo,
    pieno: bool,
}

impl Rapida {
    pub(super) fn suona(&mut self) -> &mut Media {
        &mut self.m
    }
}

/// I tre modi in cui il player entra nel foglio.
fn misura(k: &Kind, r: &Rect) -> Option<Misura> {
    match k {
        Kind::Video { .. } => Some(Misura::Sopra(0)),
        // Sugli schermi bassi la copertina grande non ci sta.
        Kind::Audio { .. } if r.h - SCHEDA.1 == r.w - SCHEDA.0 => Some(Misura::Scheda),
        Kind::Audio { .. } => Some(Misura::Riga),
        _ => None,
    }
}

impl Desk {
    /// Apre l'anteprima di `f`; di nuovo lo stesso, o None, la chiude.
    pub fn quick_look(&mut self, f: Option<Id>) {
        let f = f.filter(|&f| self.fs.exists(f) && !(self.overlay == Overlay::QuickLook && self.ql.f == Some(f)));
        self.ql.pieno = false;
        self.ql_mostra(f);
        if f.is_some() {
            (self.overlay, self.overlay_t0) = (Overlay::QuickLook, self.now);
        } else if self.overlay == Overlay::QuickLook {
            self.overlay = Overlay::None;
        }
        self.scene_ok = false;
    }

    /// Cambia la cosa mostrata; un brano o un video partono da soli, e chi suonava si ferma.
    fn ql_mostra(&mut self, f: Option<Id>) {
        if self.ql.f == f {
            return;
        }
        let volume = self.media.volume;
        (self.ql.f, self.ql.m) = (f, Media { volume, ..Media::default() });
        self.ql.velo.mostra(self.now);
        let Some(f) = f else { return };
        let dur = apps::music::secs(&self.fs, f) * 1000;
        if dur > 0 {
            let (mut title, artist, album) = apps::music::meta(&self.fs, f);
            if matches!(self.fs.node(f).kind, Kind::Video { .. }) {
                title.clear(); // Il nome sta già nella testa.
            }
            self.ql.m = Media { track: Some(f), title, artist: format!("{artist} · {album}"), playing: true, dur, volume, ..Media::default() };
            if self.media.playing {
                self.media.cmd = 1;
            }
        }
    }

    /// Il brano (o il video) accanto nella cartella.
    fn ql_accanto(&mut self, d: i32) {
        let Some(f) = self.ql.f else { return };
        let tipo = core::mem::discriminant(&self.fs.node(f).kind);
        let v: Vec<Id> = self.fs.sorted(self.fs.node(f).parent, Sort::Name, false).into_iter().filter(|&x| core::mem::discriminant(&self.fs.node(x).kind) == tipo).collect();
        let i = v.iter().position(|&x| x == f).unwrap_or(0) as i32;
        self.ql_mostra(v.get((i + d).rem_euclid(v.len().max(1) as i32) as usize).copied());
    }

    /// Fa andare il tempo ed esegue i tasti premuti. Vero se c'è da ridisegnare.
    pub(super) fn ql_tick(&mut self, dt: u32) -> bool {
        if self.overlay != Overlay::QuickLook {
            return false;
        }
        let m = &mut self.ql.m;
        m.vai = None;
        let cmd = core::mem::take(&mut m.cmd);
        self.media.volume = m.volume;
        if m.playing {
            m.pos += dt;
            if m.pos >= m.dur {
                (m.pos, m.playing) = (0, false);
            }
        }
        let suona = m.playing;
        match cmd {
            1 => self.ql.m.playing = !suona,
            2 => self.ql_accanto(1),
            3 => self.ql_accanto(-1),
            _ => {}
        }
        suona || cmd != 0 || self.ql.velo.muove(suona, self.now)
    }

    /// Vero mentre l'anteprima di un video è a schermo intero.
    pub(super) fn ql_pieno(&self) -> bool {
        self.overlay == Overlay::QuickLook && self.ql.pieno
    }

    /// La cosa mostrata adesso.
    pub fn ql_file(&self) -> Option<Id> {
        self.ql.f
    }

    /// Quel che suona nell'anteprima, per le prove.
    pub fn ql_media(&self) -> &Media {
        &self.ql.m
    }

    /// Dove sta il foglio dell'anteprima (anche per le prove).
    pub fn ql_rect(&self) -> Rect {
        let Some(n) = self.ql.f.and_then(|f| self.fs.get(f)) else { return Rect::default() };
        if self.ql.pieno {
            return Rect::new(0, 0, self.w, self.h);
        }
        let su = if self.bar_visible() { self.th.bar_h } else { 0 };
        let (mw, mh) = ((self.w * 62 / 100).max(260), (self.h - su) * 76 / 100);
        // Grande quanto la cosa, dentro `w` per `h`.
        let sta = |w: i32, h: i32| {
            let (aw, ah) = aspect(&self.fs, self.ql.f.unwrap());
            let k = (w * 1024 / aw.max(1)).min(h * 1024 / ah.max(1));
            (aw * k / 1024, ah * k / 1024)
        };
        let (w, h) = match n.kind {
            Kind::Video { .. } => sta(mw, mh),
            Kind::Image { .. } => {
                let (w, h) = sta(mw - 20, mh - 50);
                ((w + 20).max(260), h + 50)
            }
            Kind::Audio { .. } if mh >= SCHEDA.1 + 160 => {
                let c = (mh - SCHEDA.1).min(284).min(self.w - 20 - SCHEDA.0);
                (c + SCHEDA.0, c + SCHEDA.1)
            }
            Kind::Audio { .. } => (320.min(self.w - 20), self.th.head_h + 10 + player::ALTA_RIGA),
            Kind::Text(_) | Kind::Code(_) => (mw.min(640), mh),
            _ => (340.min(mw), 260.min(mh)),
        };
        Rect::new((self.w - w) / 2, su + (self.h - su - h) / 2, w, h)
    }

    /// Il cerchio che chiude e «Apri con»: fra il cerchio e il tondo del segno la stessa aria che c'è dal bordo (10).
    fn ql_testa(&self) -> [Rect; 2] {
        let (r, d) = (self.ql_rect(), self.th.head_h / 2);
        let (cx, cy) = (r.x + self.th.head_h / 2, r.y + self.th.head_h / 2);
        [cx, cx + self.th.head_h * 4 / 5].map(|x| Rect::new(x - d / 2 - 2, cy - d / 2 - 2, d + 4, d + 4))
    }

    fn ql_apri(&mut self) {
        if let Some(f) = self.ql.f {
            self.quick_look(None);
            self.open_file(f);
        }
    }

    pub(super) fn ql_key(&mut self, k: Key, m: Mods) {
        let video = self.ql.f.is_some_and(|f| matches!(self.fs.node(f).kind, Kind::Video { .. }));
        let (suona, pieno) = (self.ql.m.dur > 0, self.ql.pieno);
        match k {
            Key::Esc if pieno => self.ql.pieno = false,
            Key::Char(' ') | Key::Esc => self.quick_look(None),
            Key::Char('y') if m.cmd() => self.quick_look(None),
            Key::Enter => self.ql_apri(),
            Key::Char('f') if video => self.ql.pieno = !pieno,
            Key::Char('m') if suona => self.ql.m.muta(),
            Key::Left | Key::Right if suona && m.ctrl => self.ql_accanto(if k == Key::Right { 1 } else { -1 }),
            Key::Left | Key::Right if pieno => {
                let q = &mut self.ql.m;
                q.pos = if k == Key::Right { (q.pos + 5000).min(q.dur) } else { q.pos.saturating_sub(5000) };
            }
            Key::Up | Key::Down if suona && m.ctrl => {
                let q = &mut self.ql.m;
                q.volume = (q.volume + if k == Key::Up { 100 } else { -100 }).clamp(0, 1000);
            }
            _ => {
                // Le frecce scorrono la selezione dell'app sotto (File) e l'anteprima la segue.
                if let Some(i) = self.top_index() {
                    let mut cx = ctx!(self);
                    let used = self.wins[i].app.key(&mut cx, k, m);
                    self.reqs.retain(|r| !matches!(r, Req::QuickLook(_)));
                    if let Some(f) = self.wins[i].app.selected().filter(|_| used) {
                        self.ql_mostra(Some(f));
                    }
                }
            }
        }
        self.scene_ok = false;
    }

    /// Clic nell'anteprima rapida. Falso se il clic è fuori (prosegue sotto e la chiude).
    pub(super) fn ql_press(&mut self, x: i32, y: i32) -> bool {
        if !self.ql_rect().contains(x, y) {
            self.quick_look(None);
            return false;
        }
        let [chiudi, apri] = self.ql_testa();
        if chiudi.contains(x, y) {
            self.quick_look(None);
        } else if apri.contains(x, y) {
            self.ql_apri();
        } else {
            match self.ql.velo.down(&mut self.ql.m, x, y) {
                Some(Tasto::Pieno) => self.ql.pieno = !self.ql.pieno,
                // Un clic sul video lo ferma o lo fa andare, due lo mettono a tutto schermo.
                None if self.ql.f.is_some_and(|f| matches!(self.fs.node(f).kind, Kind::Video { .. })) => {
                    self.ql.m.cmd = 1;
                    self.ql.pieno ^= self.last_click.3 == 2;
                }
                _ => {}
            }
        }
        true
    }

    pub(super) fn ql_drag(&mut self, x: i32) {
        self.scene_ok &= !self.ql.velo.drag(&mut self.ql.m, x);
    }

    pub(super) fn ql_up(&mut self) {
        self.ql.velo.up();
    }

    pub(super) fn paint_quicklook(&mut self, p: &mut Painter) {
        let Some(f) = self.ql.f.filter(|&f| self.fs.exists(f)) else { return };
        let (n, r, m, now) = (self.fs.node(f).clone(), self.ql_rect(), (self.mx, self.my), self.now);
        let video = matches!(n.kind, Kind::Video { .. });
        let k = misura(&n.kind, &r);
        let scheda = k == Some(Misura::Scheda);
        // Il video sta al buio a ogni ora; sulla copertina sfocata si scrive di bianco.
        let mut th = if video { self.sera() } else { self.th };
        if video || scheda {
            th = player::sul_buio(&th);
        }
        let rad = if self.ql.pieno { 0 } else { self.win_rad() };
        let t = ease((now.wrapping_sub(self.overlay_t0) * 1024 / 200).min(1024) as i32, self.cfg.spring);
        let old = (p.s, p.ox, p.oy, p.opacity);
        let z = 900 + t * 100 / 1024;
        self.thumbs.scala = xform(p, r, Rect::new(r.cx() - r.w * z / 2000, r.cy() - r.h * z / 2000, r.w * z / 1000, r.h * z / 1000));
        p.opacity = (t * 255 / 1024).clamp(0, 255) as u32;
        if rad > 0 {
            p.shadow(r, rad, 30, 4, rgba(self.th.shadow, if self.th.dark { 190 } else { 130 }));
        }
        let hh = th.head_h;
        let mut luce = 255;
        if video {
            let q = p.dev(r);
            let b = self.thumbs.frame(&self.fs, f, q.w.clamp(1, 960), q.h.clamp(1, 540), apps::music::fotogramma(&n.kind, self.ql.m.pos)).clone();
            p.image(&b, r, rad);
            luce = self.ql.velo.luce(self.ql.m.playing, now);
            p.opacity = p.opacity * luce as u32 / 255;
            p.rrect_grad(Rect::new(r.x, r.y, r.w, 72), rad, rgba(0, 190), rgba(0, 0));
            p.opacity = (t * 255 / 1024).clamp(0, 255) as u32;
        } else if scheda {
            // La copertina stessa, da 8×8 punti, sotto un velo d'inchiostro.
            let b = self.thumbs.get(&self.fs, f, 8, 8).clone();
            p.image(&b, r, rad);
            p.rrect(r, rad, fade(rgb(0x0D1B2E), 90));
        } else {
            p.rrect(r, rad, th.window);
            p.stroke(r, rad, 1, th.sep);
        }
        let body = Rect::new(r.x + 10, r.y + hh, r.w - 20, r.h - hh - 10);
        match &n.kind {
            Kind::Image { .. } => {
                let (aw, ah) = aspect(&self.fs, f);
                let s = (body.w * 1024 / aw.max(1)).min(body.h * 1024 / ah.max(1));
                let ir = body.centered(aw * s / 1024, ah * s / 1024);
                let d = p.dev(ir);
                let b = self.thumbs.get(&self.fs, f, d.w.clamp(1, 1600), d.h.clamp(1, 1000)).clone();
                p.image(&b, ir, rad - 10);
            }
            Kind::Text(t) | Kind::Code(t) => {
                let oc = p.clip_to(body);
                let face = if matches!(n.kind, Kind::Code(_)) { crate::text::Face::Mono } else { crate::text::Face::Ui };
                for (i, l) in t.lines().enumerate().take((body.h / (th.fs + 6)) as usize + 1) {
                    p.text_ex(body.x + 14, body.y + 8 + i as i32 * (th.fs + 6), th.fs, l, th.text, face, Weight::Regular);
                }
                p.restore(oc);
            }
            Kind::Audio { .. } | Kind::Video { .. } => {}
            _ => {
                let s = (body.h * 6 / 10).min(128);
                draw_app(p, &mut self.icons, icona_di(&self.fs, f), Rect::new(body.cx() - s / 2, body.cy() - s * 5 / 8, s, s));
                let info = if n.is_dir() { format!("{} · {}", crate::lang::tr("Cartella"), human_size(self.fs.size(f))) } else { format!("{} · {}", crate::lang::tr(n.type_name()), human_size(n.size)) };
                p.text_center(Rect::new(body.x, body.cy() + s / 2, body.w, th.fs + 8), th.fs, &info, th.text2, Weight::Regular);
            }
        }
        if let Some(k) = k {
            let q = if k == Misura::Riga { Rect::new(body.x + 4, body.y, body.w - 8, player::ALTA_RIGA) } else { r };
            let (fs, thumbs) = (&self.fs, &mut self.thumbs);
            let mut cop = |p: &mut Painter, _: &mut Icons, a: Rect| {
                let d = p.dev(a);
                p.image(thumbs.get(fs, f, d.w, d.h), a, 10);
            };
            self.ql.velo.draw(p, &mut self.icons, k, (q, rad), &self.ql.m, &mut cop, m, now, &th);
        }
        // Testa: il cerchio resta sempre; segno e nome vanno e vengono coi tasti.
        let [chiudi, apri] = self.ql_testa();
        let su = |q: &Rect| q.contains(m.0, m.1);
        let (c, s) = ctl_col(&self.th, 0, true, if su(&chiudi) { 1024 } else { 0 }, false);
        p.circle(chiudi.cx(), chiudi.cy(), hh / 4, c);
        ctl_sign(p, 0, chiudi.cx(), chiudi.cy(), hh / 2, if su(&chiudi) { 1024 } else { 0 }, false, s);
        p.opacity = p.opacity * luce as u32 / 255;
        if su(&apri) {
            p.circle(apri.cx(), apri.cy(), apri.w / 2, th.hover);
        }
        draw_sym(p, &mut self.icons, Sym::OpenWith, apri.centered(16, 16), th.text);
        let fine = r.r() - hh / 2; // Dove finisce la curva, come il nome in ogni finestra.
        let max = fine - apri.r() - 10;
        let nome = self.fs.label(f);
        let w = p.text_w_ex(th.fs, nome, crate::text::Face::Ui, Weight::Bold).min(max);
        p.fit_raw(fine - w, r.y + (hh - th.fs * 5 / 4) / 2, th.fs, nome, th.text, max, crate::text::Face::Ui, Weight::Bold);
        (p.s, p.ox, p.oy, p.opacity) = old;
        self.thumbs.scala = 1024;
        let tip = if su(&chiudi) {
            Some((chiudi, format!("{} · {}", crate::lang::tr("Chiudi"), crate::lang::tr("Spazio"))))
        } else if su(&apri) {
            Some((apri, format!("{} {}", crate::lang::say("Apri con", "Open with"), self.app_per(f).name())))
        } else {
            self.ql.velo.cartellino(m.0, m.1).filter(|_| luce > 0)
        };
        if let Some(t) = tip.filter(|_| self.ingressi.puntatore) {
            self.paint_tip(p, t);
        }
    }
}
