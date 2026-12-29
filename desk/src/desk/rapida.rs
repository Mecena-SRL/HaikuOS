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
    /// La prima pagina di un documento.
    pagina: Option<crate::paint::Bitmap>,
    /// Il PDF che la sta disegnando, i pixel arrivati, se ne aspetta, e da quanto.
    pdf: Option<Pdf>,
    /// Un programma installato che la sta disegnando, e da quando.
    altro: Option<(crate::fornitori::Richiesta, u32)>,
    /// Le ultime fatte da un programma, che ci mette: file, sua data, pagina.
    fatte: Vec<(Id, u32, crate::paint::Bitmap)>,
}

pub(super) struct Pdf {
    pub(super) app: alloc::boxed::Box<apps::iso::Iso>,
    px: Vec<u32>,
    chiesta: bool,
    da: u32,
}

/// La pagina dell'anteprima: A4 a 72 dpi (le stesse misure di `Page::a4`), a fasce di 256 righe.
const FOGLIO: (i32, i32, u32) = (595, 841, 72);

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
        (self.ql.pagina, self.ql.pdf, self.ql.altro) = (None, None, None);
        let Some(f) = f else { return };
        let n = self.fs.node(f);
        let low = n.name.to_ascii_lowercase();
        let ha = |e: &[&str]| e.iter().any(|e| low.ends_with(e));
        if matches!(n.kind, Kind::Office(_)) && ha(&[".pdf"]) && apps::iso::ready() {
            let app = alloc::boxed::Box::new(apps::iso::Iso::with_file(apps::iso::RAPIDA, Some(f)));
            self.ql.pdf = Some(Pdf { app, px: Vec::new(), chiesta: false, da: self.now });
        } else if matches!(n.kind, Kind::Rich(_)) || matches!(n.kind, Kind::Office(_)) && ha(&[".docx", ".odt", ".xlsx", ".ods", ".csv"]) {
            self.ql.pagina = crate::stampa::prima_pagina(&self.fs, f, FOGLIO.2, &mut self.fonts, &self.th);
        } else if let Some(b) = self.ql.fatte.iter().find(|x| (x.0, x.1) == (f, n.mtime)) {
            self.ql.pagina = Some(b.2.clone());
        } else if matches!(n.kind, Kind::Office(_) | Kind::Archive | Kind::Text(_) | Kind::Code(_)) {
            // Quel che il sistema non sa mostrare, o mostra solo come testo (i disegni DXF), lo chiede a un programma installato.
            // Prima si guarda se il file si porta dentro la sua immagine: c'è subito; se è piccola il programma ne farà una migliore.
            let pezzo = !matches!(n.kind, Kind::Archive);
            self.ql.pagina = pezzo.then(|| crate::pacchetti::byte(&self.fs, f)).flatten().and_then(|b| crate::incluse::dentro(&b));
            if self.ql.pagina.as_ref().is_none_or(|b| b.w.max(b.h) < 512) {
                self.ql.altro = crate::fornitori::Richiesta::nuova(&mut self.fs, f).map(|r| (r, self.now));
            }
        }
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

    /// Un passo del PDF che si sta disegnando (già fatto il suo `tick`): chiede le fasce e le mette insieme.
    pub(super) fn ql_pdf(&mut self, mut p: Pdf) {
        let (w, h, dpi) = FOGLIO;
        if self.overlay != Overlay::QuickLook {
            return;
        }
        if p.app.fogli().is_some_and(|n| n > 0) {
            let n = (p.px.len() / (w as usize * 256)) as u32;
            if !p.chiesta {
                p.app.chiedi_fascia(0, n, dpi);
                p.chiesta = true;
            } else if let Some(b) = p.app.fascia_stampa() {
                p.px.extend(b.chunks_exact(4).map(|c| 0xFF00_0000 | u32::from_le_bytes([c[0], c[1], c[2], c[3]])));
                p.chiesta = false;
            }
        }
        if p.px.len() >= (w * h) as usize {
            p.px.truncate((w * h) as usize);
            self.ql_fatta(crate::paint::Bitmap { w, h, px: p.px.into() });
        } else if self.now.wrapping_sub(p.da) < 10_000 {
            // Chiede la password o non si legge: resta l'icona.
            self.ql.pdf = Some(p);
        }
    }

    pub(super) fn ql_avanza(&mut self, ns: u64) -> bool {
        self.ql.altro.as_mut().is_some_and(|a| a.0.avanza(&mut self.fs, ns))
    }

    /// La pagina è pronta; si tiene, per quando si ripassa di qui.
    fn ql_fatta(&mut self, b: crate::paint::Bitmap) {
        if let Some(f) = self.ql.f {
            self.ql.fatte.truncate(7);
            self.ql.fatte.insert(0, (f, self.fs.node(f).mtime, b.clone()));
        }
        self.ql.pagina = Some(b);
        self.scene_ok = false;
    }

    pub(super) fn ql_prendi_pdf(&mut self) -> Option<Pdf> {
        self.ql.pdf.take()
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
            self.ql.altro = None;
            return false;
        }
        if let Some((r, t0)) = &mut self.ql.altro {
            let fatto = r.pronta(&mut self.fs);
            if fatto.is_some() || self.now.wrapping_sub(*t0) > crate::fornitori::ATTESA {
                self.ql.altro = None;
                self.scene_ok = false;
            }
            match (fatto.flatten(), self.ql.f) {
                (Some(crate::fornitori::Pagina::Punti(b)), _) => self.ql_fatta(b),
                (Some(crate::fornitori::Pagina::Pdf(b)), Some(f)) if apps::iso::ready() => {
                    let app = alloc::boxed::Box::new(apps::iso::Iso::with_dati(f, b));
                    self.ql.pdf = Some(Pdf { app, px: Vec::new(), chiesta: false, da: self.now });
                }
                _ => {}
            }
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
        suona || cmd != 0 || self.ql.altro.is_some() || self.ql.velo.muove(suona, self.now)
    }

    /// Vero mentre l'anteprima di un video è a schermo intero.
    pub(super) fn ql_pieno(&self) -> bool {
        self.overlay == Overlay::QuickLook && self.ql.pieno
    }

    /// La cosa mostrata adesso.
    pub fn ql_file(&self) -> Option<Id> {
        self.ql.f
    }

    /// Un programma sta facendo la pagina; la pagina c'è. Per le prove.
    pub fn ql_stato(&self) -> (bool, bool) {
        (self.ql.altro.is_some(), self.ql.pagina.is_some())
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
            _ if self.ql.pagina.is_some() || self.ql.pdf.is_some() => {
                let (bw, bh) = self.ql.pagina.as_ref().map_or((FOGLIO.0, FOGLIO.1), |b| (b.w, b.h));
                let h = (mh - 50).min((mw - 20) * bh / bw.max(1));
                ((h * bw / bh.max(1) + 20).max(260), h + 50)
            }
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
            Kind::Text(t) | Kind::Code(t) if self.ql.pagina.is_none() => {
                let oc = p.clip_to(body);
                let face = if matches!(n.kind, Kind::Code(_)) { crate::text::Face::Mono } else { crate::text::Face::Ui };
                for (i, l) in t.lines().enumerate().take((body.h / (th.fs + 6)) as usize + 1) {
                    p.text_ex(body.x + 14, body.y + 8 + i as i32 * (th.fs + 6), th.fs, l, th.text, face, Weight::Regular);
                }
                p.restore(oc);
            }
            Kind::Audio { .. } | Kind::Video { .. } => {}
            _ if self.ql.pagina.is_some() => {
                if let Some(b) = &self.ql.pagina {
                    let s = (body.w * 1024 / b.w.max(1)).min(body.h * 1024 / b.h.max(1));
                    p.image(b, body.centered(b.w * s / 1024, b.h * s / 1024), 0);
                }
            }
            _ => {
                let s = (body.h * 6 / 10).min(128);
                draw_app(p, &mut self.icons, icona_di(&self.fs, f), Rect::new(body.cx() - s / 2, body.cy() - s * 5 / 8, s, s));
                let info = if let Some((r, _)) = self.ql.altro.as_ref().filter(|a| !a.0.app.is_empty()) {
                    format!("{} {}", r.app, crate::lang::say("prepara l'anteprima…", "is preparing the preview…"))
                } else if n.is_dir() { format!("{} · {}", crate::lang::tr("Cartella"), human_size(self.fs.size(f))) } else { format!("{} · {}", crate::lang::tr(n.type_name()), human_size(n.size)) };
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
