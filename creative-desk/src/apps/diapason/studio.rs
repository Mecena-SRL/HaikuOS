//! Diapason, le viste dello studio: catena di plugin con le manopole e il gestore dei
//! plugin (con i preset `.dpreset` e gli strumenti a campioni SF2/SFZ/Quick Sampler),
//! traccia accordi, Session Player, sequencer a passi, partitura, Live Loops e assistente
//! di mastering con la suoneria.
use super::*;
use suite::diapason::plugin::{self, Slot, PLUGINS};
use suite::diapason::sound::Bank;
use suite::diapason::studio::{self as st, MasterReport, Player, Steps, MASTER_STYLES, PLAYERS, STYLES};
use suite::diapason::{AudioRef, Sampler};

/// Gesti delle viste dello studio.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum S {
    Slot(u8),
    Power(u8),
    Remove(u8),
    Manager,
    Pick(u8),
    Preset(u8),
    SavePreset,
    SampleFile(Id),
    Close,
    PKnob(u8),
    Tag(u8),
    ChordRow(u32),
    Strip(u8),
    Style(u8),
    SessXy,
    Step(u8, u8),
    StepLen(u8),
    Cell(u8, u8),
    Scene(u8),
    StopAll,
    Quant(u8),
    Perform,
    Score,
    ScaleQ,
    Chords,
    MasterStyle(u8),
    MasterGo,
    Ringtone,
    MasterOpen,
}

/// Trascinamenti delle viste dello studio.
#[derive(Clone, Copy, Debug)]
pub(super) enum SD {
    /// Manopola di un plugin: slot, parametro, y di presa, valore di partenza.
    Knob(u8, u8, i32, f32),
    SessXy,
}

/// Stato delle viste (non salvato nel brano).
#[derive(Default)]
pub(super) struct St {
    /// Campioni generati, strumenti caricati e file audio.
    pub bank: Bank,
    /// Slot della catena mostrato.
    pub plug: usize,
    /// Foglio aperto: 1 gestore dei plugin, 2 mastering.
    pub sheet: u8,
    pub live: bool,
    /// Cella che suona per traccia e cambi in attesa (dal tick indicato).
    pub active: Vec<Option<u8>>,
    pub next: Option<(u32, Vec<Option<u8>>)>,
    pub chords: bool,
    pub score: bool,
    /// Descrittori dei loop: 0 indifferente, 1 il primo, 2 il secondo della coppia.
    pub tags: [u8; 5],
    pub style: u8,
    pub report: Option<MasterReport>,
    pub peaks: BTreeMap<String, Vec<u8>>,
}

const NOTE_NAMES: [&str; 12] = ["Do", "Do#", "Re", "Re#", "Mi", "Fa", "Fa#", "Sol", "Sol#", "La", "La#", "Si"];

/// Nome di una nota MIDI ("Do4").
pub(super) fn note_name(k: u8) -> String {
    format!("{}{}", NOTE_NAMES[k as usize % 12], k as i32 / 12 - 1)
}

/// Nome di una riga del sequencer: suono di batteria o nota.
fn row_name(k: u8, drums: bool) -> String {
    if drums {
        let n = match k {
            35 | 36 => "Cassa",
            37 => "Bordo",
            38 | 40 => "Rullante",
            39 => "Battimani",
            42 | 44 => "Charleston",
            46 => "Charl. aperto",
            49 | 57 => "Crash",
            51 | 59 => "Ride",
            41 | 43 | 45 | 47 | 48 | 50 => "Tom",
            54 => "Tamburello",
            56 => "Campanaccio",
            _ => "Percussione",
        };
        return n.into();
    }
    note_name(k)
}

fn hex(c: u32) -> Color {
    rgb(c)
}

impl Diapason {
    // ------------------------------------------------------------ suono

    /// Il motore sul brano con la banca dei campioni pronta (file letti dal disco del
    /// progetto, relativi alla sua cartella).
    pub(super) fn engine(&mut self, cx: &mut Ctx, song: &Song, rate: u32, live: Option<usize>) -> Engine {
        self.prepare_bank(cx, song);
        Engine::with(song, rate, live, &mut self.st.bank)
    }

    pub(super) fn prepare_bank(&mut self, cx: &mut Ctx, song: &Song) {
        let dir = self.file.filter(|&f| cx.fs.exists(f)).map_or(cx.fs.music, |f| cx.fs.node(f).parent);
        let fs = &*cx.fs;
        self.st.bank.prepare(song, &mut |p| fs.resolve(dir, p).and_then(|id| fs.bytes(id)).map(|b| b.to_vec()));
    }

    /// Il brano che suona: la griglia Live Loops se ci sono celle attive.
    pub(super) fn playing_song(&self) -> Song {
        if self.st.live && self.st.active.iter().any(Option::is_some) {
            st::live_song(&self.doc, &self.st.active, 0, MAX_BARS.min(128))
        } else {
            self.doc.clone()
        }
    }

    /// Cambi della griglia che arrivano al loro momento (quantizzazione dell'avvio).
    pub(super) fn live_tick(&mut self) {
        if let Some((at, _)) = &self.st.next {
            if !self.playing() || self.pos() >= *at {
                let (_, v) = self.st.next.take().unwrap_or_default();
                self.st.active = v;
                self.stale = true;
            }
        }
    }

    // ------------------------------------------------------------ plugin

    /// Scheda Plugin dei Controlli rapidi: catena in alto, manopole dello slot scelto.
    pub(super) fn draw_plugins(&mut self, cx: &mut Ctx, p: &mut Painter, c: Rect, t: &Track) {
        let th = *cx.th;
        let dark = Theme { dark: true, ..th };
        let chain_h = if self.compact { 44 } else { (c.h * 40 / 100).clamp(64, 96) };
        let row = Rect::new(c.x, c.y, c.w, chain_h);
        let n = t.fxs.len();
        let gap = 8;
        let cw = if self.compact { 76 } else { 128 };
        let mut x = row.x;
        for (i, sl) in t.fxs.iter().enumerate() {
            let Some(info) = sl.info() else { continue };
            let r = Rect::new(x, row.y, cw, row.h);
            let col = hex(info.color);
            let sel = self.st.plug == i;
            if info.kind == plugin::Kind::Pedal {
                // pedale: scatola colorata con l'interruttore a pedale
                p.shadow(r, 10, 6, 2, rgba(0, 120));
                p.rrect_grad(r, 10, mix(col, rgb(0xFFFFFF), 40), mix(col, rgb(0x000000), 70));
                let fsz = (r.h / 3).min(18);
                p.circle(r.cx(), r.b() - fsz - 4, fsz / 2 + 2, rgb(0x2A2A2C));
                p.circle(r.cx(), r.b() - fsz - 4, fsz / 2, rgb(0xC7C7CC));
                p.circle(r.x + 10, r.y + 10, 4, if sl.on { rgb(0xFF453A) } else { rgb(0x4A1A18) });
            } else {
                // effetto da rack: placca scura con la striscia del colore
                p.rrect_grad(r, 8, rgb(0x3A3A3E), rgb(0x2A2A2D));
                p.rrect(Rect::new(r.x, r.y, 5, r.h), 3, if sl.on { col } else { rgb(0x4A4A4F) });
            }
            if sel {
                p.stroke(r.inset(-2), 11, 2, rgb(0xFFFFFF));
            }
            let fs = if self.compact { th.fs_small * 9 / 10 } else { th.fs_small };
            let ink = if info.kind == plugin::Kind::Pedal { rgb(0xFFFFFF) } else if sl.on { TX } else { TX3 };
            let nx = if info.kind == plugin::Kind::Pedal { r.x + 20 } else { r.x + 12 };
            p.text_fit(nx, r.y + 7, fs, info.name, ink, r.r() - nx - 24, Weight::Bold);
            if !self.compact && info.kind != plugin::Kind::Pedal {
                p.text_fit(r.x + 12, r.y + 9 + fs * 5 / 4, fs * 9 / 10, info.cat, TX2, r.w - 18, Weight::Regular);
            }
            self.at(r, Hit::S(S::Slot(i as u8)));
            let pw = Rect::new(r.r() - 22, r.y + 5, 17, 17);
            p.circle(pw.cx(), pw.cy(), 8, if sl.on { th.accent } else { rgb(0x4A4A4F) });
            draw_sym(p, cx.icons, Sym::Power, pw.inset(4), rgb(0xFFFFFF));
            self.at(pw.inset(-3), Hit::S(S::Power(i as u8)));
            if sel && !self.compact {
                let xr = Rect::new(r.r() - 22, r.b() - 22, 17, 17);
                p.circle(xr.cx(), xr.cy(), 8, rgba(0, 120));
                draw_sym(p, cx.icons, Sym::Close, xr.inset(4), TX);
                self.at(xr.inset(-3), Hit::S(S::Remove(i as u8)));
            }
            // cavo verso il prossimo
            p.fill(Rect::new(r.r(), r.cy() - 1, gap, 3), rgb(0x161618));
            x += cw + gap;
        }
        let add = Rect::new(x, row.y, if self.compact { 44 } else { 96 }, row.h);
        p.rrect(add, 8, rgba(0xFFFFFF, 14));
        p.stroke(add, 8, 1, rgba(0xFFFFFF, 50));
        let k = 16;
        if self.compact {
            draw_sym(p, cx.icons, Sym::Plus, add.centered(k, k), TX);
        } else {
            draw_sym(p, cx.icons, Sym::Plus, Rect::new(add.cx() - k / 2, add.cy() - k - 2, k, k), TX);
            p.text_center(Rect::new(add.x, add.cy() + 2, add.w, th.fs_small * 5 / 4), th.fs_small, "Plugin", TX2, Weight::Medium);
        }
        self.at(add, Hit::S(S::Manager));
        // manopole dello slot scelto (sotto la catena, o a fianco se manca l'altezza)
        let mut body = Rect::new(c.x, row.b() + 10, c.w, c.b() - row.b() - 10);
        let side = body.h < th.fs * 3 + 20;
        if side {
            body = Rect::new(add.r() + 12, row.y, c.r() - add.r() - 12, row.h);
        }
        let Some(sl) = t.fxs.get(self.st.plug.min(n.saturating_sub(1))).filter(|_| n > 0) else {
            let msg = if t.sampler.is_some() { "Strumento a campioni caricato: aggiungi effetti con +." } else { "Nessun plugin: + apre la libreria degli effetti, dei pedali e dei plugin MIDI." };
            p.text_center(body, th.fs_small, msg, TX2, Weight::Regular);
            return;
        };
        let Some(info) = sl.info() else { return };
        let si = self.st.plug.min(n - 1) as u8;
        let np = info.params.len() as i32;
        let kw = (body.w / np.max(1)).min(if self.compact { 76 } else { 120 });
        let ks = if side { (body.h - th.fs_small - 6).max(14) } else { (kw * 56 / 100).min(body.h - th.fs * 3).max(20) };
        let x0 = body.x + (body.w - kw * np) / 2;
        let col = hex(info.color);
        for (i, pa) in info.params.iter().enumerate() {
            let v = sl.vals.get(i).copied().unwrap_or(pa.def);
            let colr = Rect::new(x0 + i as i32 * kw, body.y, kw, body.h);
            let kr = if side { Rect::new(colr.cx() - ks / 2, colr.y, ks, ks) } else { Rect::new(colr.cx() - ks / 2, colr.y + (colr.h - ks - th.fs * 5 / 2) / 2, ks, ks) };
            let norm = ((v - pa.min) / (pa.max - pa.min).max(1e-6) * 1000.0) as i32;
            ui::knob(p, kr, norm, if sl.on { col } else { TX3 }, &dark);
            if side {
                p.text_center(Rect::new(colr.x, kr.b() + 2, colr.w, th.fs_small), th.fs_small * 9 / 10, pa.name, TX2, Weight::Regular);
                self.at(kr.inset(-4), Hit::S(S::PKnob(si * 16 + i as u8)));
                continue;
            }
            p.text_center(Rect::new(colr.x, kr.b() + 4, colr.w, th.fs * 5 / 4), th.fs_small, pa.name, TX, Weight::Medium);
            p.text_center(Rect::new(colr.x, kr.b() + 4 + th.fs * 5 / 4, colr.w, th.fs * 5 / 4), th.fs_small * 9 / 10, &plugin::show(info.id, i, pa, v), TX2, Weight::Regular);
            self.at(kr.inset(-6), Hit::S(S::PKnob(si * 16 + i as u8)));
        }
    }

    /// Foglio del gestore dei plugin: effetti per categoria, preset di fabbrica e
    /// strumenti a campioni trovati in Musica.
    pub(super) fn draw_manager(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = dark(cx.th);
        p.fill(r, rgba(0, 110));
        self.at(r, Hit::Block);
        let w = (r.w - 24).min(860);
        let h = (r.h - 24).min(560);
        let s = Rect::new(r.cx() - w / 2, r.cy() - h / 2, w, h);
        p.shadow(s, 14, 30, 10, rgba(0, 140));
        p.rrect(s, 14, rgb(0x232326));
        p.stroke(s, 14, 1, rgba(0xFFFFFF, 30));
        self.at(s, Hit::Block);
        let pad = if self.compact { 10 } else { 20 };
        let mut y = s.y + pad;
        draw_sym(p, cx.icons, Sym::Knob, Rect::new(s.x + pad, y, 22, 22), th.accent);
        p.text_ex(s.x + pad + 30, y + 1, th.fs + 2, "Plugin", TX, Face::Ui, Weight::Bold);
        let cl = Rect::new(s.r() - pad - 24, y, 24, 24);
        p.circle(cl.cx(), cl.cy(), 12, rgb(0x3A3A3D));
        draw_sym(p, cx.icons, Sym::Close, cl.inset(7), TX);
        self.at(cl, Hit::S(S::Close));
        y += 30;
        if !self.compact {
            p.text_fit(s.x + pad, y, th.fs_small, "Plugin nativi di Diapason. I VST e gli AU sono programmi per macOS e Windows e non girano su HaikuOS: al loro posto SoundFont (SF2) e strumenti SFZ.", TX2, s.w - 2 * pad, Weight::Regular);
            y += th.fs_small * 2;
        }
        // griglia dei plugin per categoria
        let cols = if self.compact { 3 } else { 4 };
        let gw = s.w - 2 * pad;
        let cw = (gw - (cols - 1) * 8) / cols;
        let ch = if self.compact { 26 } else { 46 };
        let mut i = 0;
        for (k, info) in PLUGINS.iter().enumerate() {
            let rr = Rect::new(s.x + pad + (i % cols) * (cw + 8), y + (i / cols) * (ch + 6), cw, ch);
            i += 1;
            p.rrect(rr, 8, rgb(0x303034));
            p.rrect(Rect::new(rr.x + 8, rr.cy() - 6, 12, 12), 3, hex(info.color));
            p.text_fit(rr.x + 28, rr.y + if self.compact { (ch - th.fs_small) / 2 - 1 } else { 6 }, th.fs_small, info.name, TX, rr.w - 34, Weight::Medium);
            if !self.compact {
                p.text_fit(rr.x + 28, rr.y + 8 + th.fs_small * 5 / 4, th.fs_small * 9 / 10, info.desc, TX2, rr.w - 34, Weight::Regular);
            }
            self.at(rr, Hit::S(S::Pick(k as u8)));
        }
        y += ((i + cols - 1) / cols) * (ch + 6) + 6;
        // preset di fabbrica
        label(p, Rect::new(s.x + pad, y, 200, th.fs + 4), th.fs_small, "Preset (.dpreset)", TX2, Weight::Bold);
        y += th.fs + 6;
        let mut x = s.x + pad;
        let ph = th.fs_small + 10;
        for (k, pr) in plugin::factory().iter().enumerate() {
            let w = p.text_w(th.fs_small, &pr.name) + 20;
            if x + w > s.r() - pad {
                x = s.x + pad;
                y += ph + 6;
            }
            let b = Rect::new(x, y, w, ph);
            p.rrect(b, ph / 2, if pr.instrument { rgb(0x3B4A6B) } else { rgb(0x3A3A3D) });
            p.text_center(b, th.fs_small, &pr.name, TX, Weight::Regular);
            self.at(b, Hit::S(S::Preset(k as u8)));
            x += w + 6;
        }
        let sw = p.text_w(th.fs_small, "Salva la catena…") + 20;
        if x + sw > s.r() - pad {
            x = s.x + pad;
            y += ph + 6;
        }
        let sv = Rect::new(x, y, sw, ph);
        {
            p.stroke(sv, ph / 2, 1, th.accent);
            p.text_center(sv, th.fs_small, "Salva la catena…", th.accent, Weight::Medium);
            self.at(sv, Hit::S(S::SavePreset));
        }
        y += ph + 12;
        // strumenti a campioni sul disco
        if y + th.fs * 3 < s.b() {
            label(p, Rect::new(s.x + pad, y, 300, th.fs + 4), th.fs_small, "Strumenti a campioni (SF2, SFZ, Quick Sampler)", TX2, Weight::Bold);
            y += th.fs + 6;
            let files = sample_files(cx.fs);
            if files.is_empty() {
                p.text(s.x + pad, y, th.fs_small, "Metti file .sf2, .sfz o .wav nella cartella Musica.", TX3);
            }
            let mut x = s.x + pad;
            for id in files {
                let nm = cx.fs.node(id).name.clone();
                let kind = if nm.to_lowercase().ends_with(".sf2") { "SoundFont" } else if nm.to_lowercase().ends_with(".sfz") { "SFZ" } else { "Quick Sampler" };
                let w = (p.text_w(th.fs_small, &nm) + p.text_w(th.fs_small * 9 / 10, kind) + 46).min(s.w - 2 * pad);
                if x + w > s.r() - pad {
                    x = s.x + pad;
                    y += ph + 8;
                }
                if y + ph > s.b() - pad {
                    break;
                }
                let b = Rect::new(x, y, w, ph + 2);
                p.rrect(b, 6, rgb(0x2F3A33));
                draw_sym(p, cx.icons, Sym::Wave, Rect::new(b.x + 8, b.cy() - 6, 12, 12), GREEN);
                let tw = p.text_fit(b.x + 26, b.y + 5, th.fs_small, &nm, TX, w - 40, Weight::Medium);
                p.text(b.x + 26 + tw + 8, b.y + 6, th.fs_small * 9 / 10, kind, TX2);
                self.at(b, Hit::S(S::SampleFile(id)));
                x += w + 6;
            }
        }
    }

    // ------------------------------------------------------------ traccia accordi

    /// Riga degli accordi sopra le tracce: un nome a ogni cambio (clic: accordo seguente
    /// della tonalità in quella battuta).
    pub(super) fn draw_chord_row(&mut self, p: &mut Painter, r: Rect, fs: i32) {
        p.fill(r, rgb(0x242428));
        let bar = self.doc.bar();
        let first = self.t_of(r.x) / bar;
        let last = self.t_of(r.r()) / bar + 1;
        let explicit = !self.doc.chords.is_empty();
        let mut prev = String::new();
        for b in first..=last {
            let x = self.x_of(b * bar);
            let c = st::chord_at(&self.doc, b * bar);
            let nm = c.name();
            let cr = Rect::new(x + 1, r.y + 2, self.px_bar - 2, r.h - 4);
            if nm != prev || self.px_bar >= 60 {
                let deg = st::diatonic(self.doc.key, self.doc.minor).iter().position(|d| d.root == c.root && d.q == c.q).unwrap_or(7);
                let hue = [0x7D7AFF, 0x5AC8FA, 0x63E06A, 0xFFD60A, 0xFF9F0A, 0xFF6482, 0xBF5AF2, 0x8E8E93][deg];
                p.rrect(Rect::new(cr.x, cr.y, 4, cr.h), 2, if explicit { rgb(hue) } else { fade(rgb(hue), 90) });
                p.text_fit(cr.x + 7, cr.y + (cr.h - fs) / 2 - 1, fs, &nm, if explicit { TX } else { TX3 }, cr.w - 8, Weight::Medium);
            }
            prev = nm;
            self.at(cr, Hit::S(S::ChordRow(b)));
        }
        p.fill(Rect::new(r.x, r.b() - 1, r.w, 1), rgba(0, 120));
    }

    /// Striscia degli accordi della tonalità (come le Chord Strips): `sel` evidenziato.
    fn draw_strip(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, sel: Option<usize>) {
        let th = *cx.th;
        let d = st::diatonic(self.doc.key, self.doc.minor);
        let n = d.len() as i32;
        let bw = (r.w - (n - 1) * 4) / n;
        for (i, c) in d.iter().enumerate() {
            let b = Rect::new(r.x + i as i32 * (bw + 4), r.y, bw, r.h);
            let on = sel == Some(i);
            p.rrect_grad(b, 8, if on { rgb(0x5E5CE6) } else { rgb(0x3C3C40) }, if on { rgb(0x4644C0) } else { rgb(0x2E2E31) });
            p.text_center(Rect::new(b.x, b.y + 4, b.w, b.h / 2), th.fs, &c.name(), TX, Weight::Bold);
            let rn = st::roman(self.doc.key, self.doc.minor, c).unwrap_or_default();
            p.text_center(Rect::new(b.x, b.cy(), b.w, b.h / 2 - 4), th.fs_small * 9 / 10, &rn, TX2, Weight::Regular);
            self.at(b, Hit::S(S::Strip(i as u8)));
        }
    }

    // ------------------------------------------------------------ Session Player

    pub(super) fn draw_session(&mut self, cx: &mut Ctx, p: &mut Painter, a: Rect, reg: &Region, pl: Player) {
        let th = *cx.th;
        let a = a.inset(if self.compact { 6 } else { 14 });
        let strip_h = if self.compact { 34 } else { 52 };
        let (strip, top) = a.split_bottom(strip_h + 8);
        let lw = if self.compact { top.w / 2 } else { (top.w * 36 / 100).min(320) };
        // stili del musicista
        let tr = Rect::new(top.x, top.y, lw, top.h);
        label(p, Rect::new(tr.x, tr.y, tr.w, th.fs + 4), th.fs, &format!("{} · sessione", PLAYERS[pl.kind as usize % 3]), TX, Weight::Bold);
        let mut y = tr.y + th.fs + 10;
        let bh = ((tr.h - th.fs - 10) / 4 - 5).clamp(16, 34);
        for (i, s) in STYLES.iter().enumerate().filter(|s| s.1 .0 == pl.kind) {
            if y + bh > tr.b() {
                break;
            }
            let b = Rect::new(tr.x, y, tr.w - 8, bh);
            let on = pl.style as usize == i;
            p.rrect(b, 7, if on { rgb(0x5E3C99) } else { rgb(0x313134) });
            p.text_fit(b.x + 10, b.y + if bh >= 30 { 4 } else { (bh - th.fs_small) / 2 - 1 }, th.fs_small, s.1, TX, b.w - 16, Weight::Bold);
            if bh >= 30 {
                p.text_fit(b.x + 10, b.y + 6 + th.fs_small, th.fs_small * 9 / 10, s.2, TX2, b.w - 16, Weight::Regular);
            }
            self.at(b, Hit::S(S::Style(i as u8)));
            y += bh + 5;
        }
        // piano XY: semplice → complesso, piano → forte
        let xr = Rect::new(tr.r() + 8, top.y, top.r() - tr.r() - 8, top.h - 4);
        if xr.h < 56 {
            let cur = st::chord_at(&self.doc, self.pos());
            let sel = st::diatonic(self.doc.key, self.doc.minor).iter().position(|d| d.root == cur.root && d.q == cur.q);
            return self.draw_strip(cx, p, Rect::new(strip.x, strip.y + 8, strip.w, strip_h), sel);
        }
        let side = xr.h.min(xr.w);
        let xy = Rect::new(xr.x + (xr.w - side) / 2, xr.y, side, side);
        p.rrect_grad(xy, 10, rgb(0x3D2F5C), rgb(0x2A2140));
        for k in 1..4 {
            p.fill(Rect::new(xy.x + xy.w * k / 4, xy.y + 6, 1, xy.h - 12), rgba(0xFFFFFF, 20));
            p.fill(Rect::new(xy.x + 6, xy.y + xy.h * k / 4, xy.w - 12, 1), rgba(0xFFFFFF, 20));
        }
        let fs = th.fs_small * 9 / 10;
        p.text(xy.x + 8, xy.b() - fs - 6, fs, "Semplice", TX2);
        let w = p.text_w(fs, "Complesso");
        p.text(xy.r() - w - 8, xy.b() - fs - 6, fs, "Complesso", TX2);
        p.text(xy.x + 8, xy.y + 6, fs, "Forte", TX2);
        let (px, py) = (xy.x + xy.w * pl.x as i32 / 100, xy.b() - xy.h * pl.y as i32 / 100);
        p.shadow(Rect::new(px - 10, py - 10, 20, 20), 10, 4, 1, rgba(0, 120));
        p.circle(px, py, 10, rgb(0xBF5AF2));
        p.ring(px, py, 10, 2, rgb(0xFFFFFF));
        self.xy = xy;
        self.at(xy, Hit::S(S::SessXy));
        // striscia degli accordi: l'accordo sotto la testina, clic per cambiarlo
        let cur = st::chord_at(&self.doc, self.pos());
        let sel = st::diatonic(self.doc.key, self.doc.minor).iter().position(|d| d.root == cur.root && d.q == cur.q);
        let _ = reg;
        self.draw_strip(cx, p, Rect::new(strip.x, strip.y + 8, strip.w, strip_h), sel);
    }

    // ------------------------------------------------------------ sequencer a passi

    pub(super) fn draw_steps(&mut self, cx: &mut Ctx, p: &mut Painter, a: Rect, head: Rect, sq: &Steps) {
        let th = *cx.th;
        let drums = self.track().is_some_and(|t| t.kind == Kind::Drummer || t.patch().cat == 7);
        // lunghezza: 8, 16, 32 passi
        let lw = if self.compact { 120 } else { 180 };
        let lr = Rect::new(head.r() - lw, head.y + 4, lw, head.h - 8);
        let lens = [8u8, 16, 32];
        seg_dark(p, lr, &["8", "16", "32"], lens.iter().position(|&l| l == sq.len).unwrap_or(1), th.fs_small);
        for i in 0..3 {
            self.at(ui::seg_rect(lr, 3, i), Hit::S(S::StepLen(lens[i])));
        }
        let a = a.inset(if self.compact { 4 } else { 12 });
        let nw = if self.compact { 64 } else { 110 };
        let rows = sq.rows.len().max(1) as i32;
        let rh = ((a.h - 10) / rows).min(34);
        let cols = sq.len as i32;
        let cw = ((a.w - nw) / cols.max(1)).max(6);
        // passo che suona
        let now = self.reg().filter(|_| self.playing()).map(|r| (self.pos().saturating_sub(r.at) / sq.grid.max(1) as u32) as i32 % cols.max(1));
        for (ri, (key, vels)) in sq.rows.iter().enumerate() {
            let y = a.y + ri as i32 * rh;
            p.text_fit(a.x, y + (rh - th.fs_small) / 2 - 1, th.fs_small, &row_name(*key, drums), TX2, nw - 8, Weight::Medium);
            for c in 0..cols {
                let v = vels.get(c as usize).copied().unwrap_or(0);
                let b = Rect::new(a.x + nw + c * cw + 1, y + 2, cw - 3, rh - 4);
                let beat = (c / 4) % 2 == 0;
                let base = if beat { rgb(0x3C3C42) } else { rgb(0x313136) };
                p.rrect(b, 4, base);
                if v > 0 {
                    // colore e luce dall'intensità: forte giallo pieno, piano arancio scuro
                    let col = mix(rgb(0x8A4A08), rgb(0xFFC53D), (v as u32 * 2).min(255));
                    p.rrect_grad(b.inset(1), 4, mix(col, rgb(0xFFFFFF), 40), col);
                }
                if now == Some(c) {
                    p.stroke(b, 4, 1, rgb(0xFFFFFF));
                }
                self.at(b, Hit::S(S::Step(ri as u8, c as u8)));
            }
        }
    }

    // ------------------------------------------------------------ partitura

    /// Partitura: pentagramma di violino e di basso, note con gambi, alterazioni e tagli.
    pub(super) fn draw_score(&mut self, cx: &mut Ctx, p: &mut Painter, a: Rect, reg: &Region) {
        let th = *cx.th;
        p.fill(a, rgb(0xF6F3EA));
        let notes = self.doc.region_notes(reg);
        // sistema di due pentagrammi centrato: 4 spazi + 6 fra i righi + 4 spazi
        let gap = ((a.h - 16) / 20).clamp(4, 10);
        let left = a.x + gap * 11;
        let treble_bottom = a.y + (a.h - 14 * gap) / 2 + 4 * gap;
        let bass_top = treble_bottom + gap * 6;
        let ink = rgb(0x1C1C1E);
        let staff_w = a.w - (left - a.x) - 12;
        for k in 0..5 {
            p.fill(Rect::new(a.x + 10, treble_bottom - k * gap, a.w - 22, 1), ink);
            p.fill(Rect::new(a.x + 10, bass_top + k * gap, a.w - 22, 1), ink);
        }
        p.fill(Rect::new(a.x + 10, treble_bottom - 4 * gap, 2, bass_top + 4 * gap - (treble_bottom - 4 * gap)), ink);
        // chiavi disegnate a tratti (niente font musicale)
        clef(p, a.x + 10 + gap * 3, treble_bottom - gap, gap, true, ink);
        clef(p, a.x + 10 + gap * 2, bass_top + gap, gap, false, ink);
        let sig = self.doc.sig;
        for top in [treble_bottom - 4 * gap, bass_top] {
            p.text_center(Rect::new(left - gap * 3, top - gap / 3, gap * 2, gap * 2), gap * 2, &format!("{}", sig.0), ink, Weight::Bold);
            p.text_center(Rect::new(left - gap * 3, top + 2 * gap - gap / 3, gap * 2, gap * 2), gap * 2, &format!("{}", sig.1), ink, Weight::Bold);
        }
        let bar = self.doc.bar();
        let bars = reg.len.div_ceil(bar).max(1);
        let span = (bars * bar) as i32;
        let xt = |t: u32| left + (t as i64 * (staff_w - gap * 2) as i64 / span as i64) as i32 + gap;
        for b in 1..=bars {
            let x = xt(b * bar) - gap;
            p.fill(Rect::new(x, treble_bottom - 4 * gap, 1, bass_top + 4 * gap - (treble_bottom - 4 * gap)), ink);
        }
        // posizione sul rigo: passi diatonici dal Do centrale
        let step = |k: u8| (k as i32 / 12) * 7 + [0, 0, 1, 1, 2, 3, 3, 4, 4, 5, 5, 6][k as usize % 12];
        let sharp = |k: u8| matches!(k % 12, 1 | 3 | 6 | 8 | 10);
        let e4 = step(64);
        let g2 = step(43);
        for n in notes.iter().take(400) {
            let s = step(n.key as u8);
            let (y, lo_line, hi_line) = if n.key >= 60 {
                (treble_bottom - (s - e4) * gap / 2, e4, e4 + 8)
            } else {
                (bass_top + 4 * gap - (s - g2) * gap / 2, g2, g2 + 8)
            };
            let base_y = if n.key >= 60 { treble_bottom } else { bass_top + 4 * gap };
            let x = xt(n.at);
            // tagli sopra e sotto il rigo
            let mut l = lo_line - 2;
            while l >= s {
                p.fill(Rect::new(x - gap + 1, base_y + (lo_line - l) * gap / 2, gap * 2, 1), ink);
                l -= 2;
            }
            let mut l = hi_line + 2;
            while l <= s {
                p.fill(Rect::new(x - gap + 1, base_y - (l - lo_line) * gap / 2, gap * 2, 1), ink);
                l += 2;
            }
            let open = n.len >= 2 * TPQ;
            let hr = gap * 6 / 10 + 1;
            if open {
                p.ring(x, y, hr, 1, ink);
            } else {
                p.circle(x, y, hr, ink);
            }
            if n.len < 4 * TPQ {
                p.fill(Rect::new(x + hr - 1, y - gap * 3, 1, gap * 3), ink);
                if n.len <= TPQ / 2 {
                    p.line(x + hr - 1, y - gap * 3, x + hr + gap, y - gap * 2, 16, ink);
                }
            }
            if sharp(n.key as u8) {
                p.text_ex(x - hr - gap - 2, y - gap, gap * 2, "#", ink, Face::Ui, Weight::Bold);
            }
        }
        if notes.is_empty() {
            p.text_center(Rect::new(a.x, a.b() - th.fs * 2, a.w, th.fs), th.fs_small, "Nessuna nota in questa regione", rgb(0x6B6B72), Weight::Regular);
        }
    }

    /// Pulsanti Partitura e Scala nella barra dell'editor MIDI (a sinistra dei comandi del rullo).
    pub(super) fn score_button(&mut self, cx: &mut Ctx, p: &mut Painter, head: Rect) {
        let th = *cx.th;
        let right = head.r() - if self.compact { 150 + 8 + 26 + 8 } else { 230 + 8 + 110 + 8 };
        let mut x = right;
        for (lbl, on, h) in [("Partitura", self.st.score, S::Score), ("Scala", false, S::ScaleQ)] {
            if self.compact && h == S::ScaleQ {
                continue;
            }
            let w = p.text_w(th.fs_small, lbl) + 18;
            let b = Rect::new(x - w, head.y + 4, w, head.h - 8);
            p.rrect(b, 5, if on { th.accent } else { rgb(0x46464C) });
            p.text_center(b, th.fs_small, lbl, TX, Weight::Medium);
            self.at(b, Hit::S(h));
            x -= w + 4;
        }
    }

    // ------------------------------------------------------------ Live Loops

    pub(super) fn draw_live(&mut self, cx: &mut Ctx, p: &mut Painter, a: Rect) {
        let th = *cx.th;
        p.fill(a, WS);
        let hw = if self.compact { 96 } else { 220 };
        let top = if self.compact { 24 } else { 34 };
        let foot = if self.compact { 30 } else { 44 };
        let scenes = self.doc.live.scenes.max(4) as i32;
        let n = self.doc.tracks.len();
        if self.st.active.len() < n {
            self.st.active.resize(n, None);
        }
        let grid = Rect::new(a.x + hw, a.y + top, a.w - hw, a.h - top - foot);
        let cw = (grid.w / scenes).clamp(60, 270);
        let rh = if self.compact { 34 } else { ((grid.h - 4) / n.max(1) as i32).clamp(48, 76) };
        // intestazioni delle scene: avvio di tutta la colonna
        p.fill(Rect::new(a.x, a.y, a.w, top), HDR);
        for s in 0..scenes {
            let r = Rect::new(grid.x + s * cw + 3, a.y + 4, cw - 6, top - 8);
            let on = (0..n).any(|t| self.st.active[t] == Some(s as u8));
            p.rrect(r, 6, if on { rgb(0x2F5D3A) } else { rgb(0x3A3A3D) });
            let k = r.h - 8;
            draw_sym(p, cx.icons, Sym::Play, Rect::new(r.x + 6, r.y + 4, k, k), if on { GREEN } else { TX2 });
            let nm = self.doc.markers.get(s as usize).map_or_else(|| SECTIONS.get(s as usize).copied().unwrap_or("Scena"), |m| m.name.as_str());
            p.text_fit(r.x + 10 + k, r.y + (r.h - th.fs_small) / 2 - 1, th.fs_small, &format!("{} {}", s + 1, if self.compact { "" } else { nm }), TX, r.w - k - 14, Weight::Medium);
            self.at(r, Hit::S(S::Scene(s as u8)));
        }
        let corner = Rect::new(a.x, a.y, hw, top);
        label(p, corner.inset_xy(10, 0), th.fs_small, "Live Loops", TX, Weight::Bold);
        let bar = self.doc.bar();
        let pos = self.pos();
        let queued = self.st.next.as_ref().map(|q| q.1.clone());
        for ti in 0..n {
            let y = grid.y + ti as i32 * rh;
            if y > grid.b() {
                break;
            }
            let t = self.doc.tracks[ti].clone();
            let hr = Rect::new(a.x, y, hw, rh);
            p.fill(hr, if self.sel == ti { HDR_SEL } else { HDR });
            p.fill(Rect::new(hr.x, hr.b() - 1, hr.w, 1), rgba(0, 140));
            let k = if self.compact { 22 } else { 34 };
            tile(p, cx.icons, Rect::new(hr.x + 8, hr.y + (rh - k) / 2, k, k), cat_of(&t));
            p.text_fit(hr.x + 16 + k, hr.y + (rh - th.fs) / 2 - 1, if self.compact { th.fs_small } else { th.fs }, &t.name, TX, hw - k - 24, Weight::Medium);
            self.at(hr, Hit::Head(ti));
            p.fill(Rect::new(grid.x, y, grid.w, rh), LANE);
            for s in 0..scenes {
                let cr = Rect::new(grid.x + s * cw + 3, y + 3, cw - 6, rh - 6);
                let cell = self.doc.live.cell(ti, s as usize).cloned();
                match cell {
                    Some(c) => {
                        let col = region_color(&c.region);
                        let playing = self.st.active[ti] == Some(s as u8);
                        let waiting = queued.as_ref().is_some_and(|q| q.get(ti).copied().flatten() == Some(s as u8)) && !playing;
                        p.rrect(cr, 8, mix(col, rgb(0x1C1C1E), if playing { 30 } else { 110 }));
                        // contenuto in miniatura
                        let lab = if self.compact { 0 } else { th.fs_small + 6 };
                        let inner = Rect::new(cr.x + 8, cr.y + 8, cr.w - 34, cr.h - 14 - lab);
                        let notes = self.doc.region_notes(&c.region);
                        let len = c.region.len.max(1);
                        if !notes.is_empty() {
                            let (lo, hi) = notes.iter().fold((127u8, 0u8), |m, n| (m.0.min(n.key), m.1.max(n.key)));
                            let range = (hi as i32 - lo as i32 + 1).max(8);
                            for nt in notes.iter().take(200) {
                                let x = inner.x + (nt.at as i64 * inner.w as i64 / len as i64) as i32;
                                let yy = inner.b() - 2 - (nt.key as i32 - lo as i32) * (inner.h - 3) / range;
                                p.fill(Rect::new(x, yy, ((nt.len as i64 * inner.w as i64 / len as i64) as i32).max(2), 2), mix(col, rgb(0xFFFFFF), 150));
                            }
                        }
                        // anello di avanzamento della cella che suona, attesa lampeggiante
                        let rc = Rect::new(cr.r() - 22, cr.y + 4, 18, 18);
                        if playing && self.playing() {
                            let ph = (pos % len) as i32 * 1000 / len as i32;
                            ui::knob(p, rc, ph, rgb(0xFFFFFF), &Theme { dark: true, ..th });
                        } else if waiting {
                            p.ring(rc.cx(), rc.cy(), 7, 2, if self.now / 250 % 2 == 0 { rgb(0xFFFFFF) } else { col });
                        } else {
                            draw_sym(p, cx.icons, Sym::Play, rc.inset(4), mix(col, rgb(0xFFFFFF), 160));
                        }
                        if playing {
                            p.stroke(cr, 8, 2, col);
                        }
                        if !self.compact {
                            p.text_fit(cr.x + 8, cr.b() - th.fs_small - 6, th.fs_small * 9 / 10, &c.region.name, TX, cr.w - 34, Weight::Medium);
                        }
                    }
                    None => {
                        p.stroke(cr, 8, 1, rgba(0xFFFFFF, 26));
                        p.circle(cr.cx(), cr.cy(), 3, rgba(0xFFFFFF, 40));
                    }
                }
                self.at(cr, Hit::S(S::Cell(ti as u8, s as u8)));
            }
        }
        let _ = bar;
        // piede: quantizzazione dell'avvio, ferma tutto, registra nell'arrangiamento
        let f = Rect::new(a.x, a.b() - foot, a.w, foot);
        p.fill(f, PANEL2);
        let bh = foot - 12;
        let qw = if self.compact { 150 } else { 260 };
        let qr = Rect::new(f.x + 10, f.y + 6, qw, bh);
        seg_dark(p, qr, &["Battuta", "Battito", "Subito"], self.doc.live.quant as usize % 3, th.fs_small);
        for i in 0..3 {
            self.at(ui::seg_rect(qr, 3, i), Hit::S(S::Quant(i as u8)));
        }
        let sb = Rect::new(qr.r() + 10, f.y + 6, if self.compact { 60 } else { 110 }, bh);
        p.rrect(sb, 6, rgb(0x3A3A3D));
        p.text_center(sb, th.fs_small, "Ferma tutto", TX, Weight::Medium);
        self.at(sb, Hit::S(S::StopAll));
        let pw = if self.compact { 110 } else { 230 };
        let pr = Rect::new(f.r() - pw - 10, f.y + 6, pw, bh);
        p.rrect(pr, 6, rgb(0x5E2A2A));
        draw_sym(p, cx.icons, Sym::Record, Rect::new(pr.x + 8, pr.cy() - 6, 12, 12), RED);
        p.text_center(Rect::new(pr.x + 16, pr.y, pr.w - 16, pr.h), th.fs_small, if self.compact { "Arrangia" } else { "Scene nell'arrangiamento" }, TX, Weight::Medium);
        self.at(pr, Hit::S(S::Perform));
    }

    // ------------------------------------------------------------ mastering

    /// Assistente di mastering senza file esterni (per le anteprime).
    pub(super) fn master_now(&mut self) {
        let mut doc = core::mem::take(&mut self.doc);
        self.st.report = Some(st::master(&mut doc, &mut self.st.bank, self.st.style as usize));
        self.doc = doc;
    }

    pub(super) fn draw_master_sheet(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = dark(cx.th);
        p.fill(r, rgba(0, 110));
        self.at(r, Hit::Block);
        let w = (r.w - 24).min(520);
        let pad = if self.compact { 10 } else { 22 };
        let h = (r.h - 24).min(if self.compact { 230 } else { 350 });
        let s = Rect::new(r.cx() - w / 2, r.cy() - h / 2, w, h);
        p.shadow(s, 14, 30, 10, rgba(0, 140));
        p.rrect(s, 14, rgb(0x232326));
        p.stroke(s, 14, 1, rgba(0xFFFFFF, 30));
        self.at(s, Hit::Block);
        let mut y = s.y + pad;
        draw_sym(p, cx.icons, Sym::Wand, Rect::new(s.x + pad, y, 22, 22), rgb(0xFFD60A));
        p.text_ex(s.x + pad + 30, y + 1, th.fs + 2, "Assistente di mastering", TX, Face::Ui, Weight::Bold);
        let cl = Rect::new(s.r() - pad - 24, y, 24, 24);
        p.circle(cl.cx(), cl.cy(), 12, rgb(0x3A3A3D));
        draw_sym(p, cx.icons, Sym::Close, cl.inset(7), TX);
        self.at(cl, Hit::S(S::Close));
        y += 34;
        let names: Vec<&str> = MASTER_STYLES.iter().map(|m| m.0).collect();
        let sr = Rect::new(s.x + pad, y, s.w - 2 * pad, 26);
        seg_dark(p, sr, &names, self.st.style as usize, th.fs_small);
        for i in 0..names.len() {
            self.at(ui::seg_rect(sr, names.len(), i), Hit::S(S::MasterStyle(i as u8)));
        }
        y += 36;
        if !self.compact {
            for l in ["Misura il mix, corregge l'equilibrio tonale e comprime con dolcezza,", "poi porta la loudness all'obiettivo senza superare −1 dB."] {
                p.text_fit(s.x + pad, y, th.fs_small, l, TX2, s.w - 2 * pad, Weight::Regular);
                y += th.fs_small * 3 / 2;
            }
            y += 6;
        }
        // misure: prima e dopo sulla scala LUFS, EQ applicato
        let mr = Rect::new(s.x + pad, y, s.w - 2 * pad, if self.compact { 50 } else { 120 });
        p.rrect(mr, 10, rgb(0x18181A));
        let target = MASTER_STYLES[self.st.style as usize % MASTER_STYLES.len()].1;
        let xl = |l: f32| mr.x + 12 + (((l + 30.0) / 26.0).clamp(0.0, 1.0) * (mr.w - 24) as f32) as i32;
        let bar_y = mr.y + 12;
        p.rrect(Rect::new(mr.x + 12, bar_y, mr.w - 24, 8), 4, rgb(0x2C2C2F));
        let tx = xl(target);
        p.fill(Rect::new(tx - 1, bar_y - 4, 2, 16), rgb(0xFFD60A));
        if let Some(rep) = self.st.report.clone() {
            p.rrect(Rect::new(mr.x + 12, bar_y, xl(rep.before) - mr.x - 12, 8), 4, rgb(0x5A5A60));
            p.rrect(Rect::new(mr.x + 12, bar_y + 2, xl(rep.after) - mr.x - 12, 4), 2, GREEN);
            if !self.compact {
                let ly = bar_y + 20;
                p.text(mr.x + 12, ly, th.fs_small, &format!("Prima {:.1} LUFS  →  dopo {:.1} LUFS (obiettivo {target:.0})", rep.before, rep.after), TX);
                p.text(mr.x + 12, ly + th.fs_small * 3 / 2, th.fs_small, &format!("Picco {:.1} dBFS · guadagno {:+.1} dB", rep.peak_db, rep.gain), TX2);
                // tre barre di EQ
                let ew = (mr.w - 24) / 3;
                for (i, (nm, v)) in ["Gravi", "Medi", "Acuti"].iter().zip(rep.eq).enumerate() {
                    let ex = mr.x + 12 + i as i32 * ew;
                    let ey = ly + th.fs_small * 3 + 6;
                    p.text(ex, ey, th.fs_small * 9 / 10, &format!("{nm} {v:+.1} dB"), TX2);
                    let cxp = ex + ew / 2;
                    let bw = (v.abs() / 4.0 * (ew / 2 - 8) as f32) as i32;
                    p.rrect(Rect::new(ex, ey + th.fs_small + 4, ew - 8, 6), 3, rgb(0x2C2C2F));
                    p.rrect(Rect::new(if v >= 0.0 { cxp } else { cxp - bw }, ey + th.fs_small + 4, bw.max(2), 6), 3, if v >= 0.0 { rgb(0x64D2FF) } else { rgb(0xFF9F0A) });
                }
            }
        } else if !self.compact {
            p.text(mr.x + 12, bar_y + 22, th.fs_small, "Premi Analizza: il risultato va sulla catena del master (EQ, compressore, limitatore).", TX3);
        }
        let bw = if self.compact { 110 } else { 150 };
        let go = Rect::new(s.r() - pad - bw, s.b() - pad - 28, bw, 28);
        ui::button(p, go, "Analizza e applica", true, &th);
        self.at(go, Hit::S(S::MasterGo));
        let rt = Rect::new(s.x + pad, go.y, bw, 28);
        ui::button(p, rt, "Suoneria (30 s)", false, &th);
        self.at(rt, Hit::S(S::Ringtone));
    }

    // ------------------------------------------------------------ forme d'onda dei file

    /// Picchi di un file audio della regione (dalla banca), calcolati una volta.
    pub(super) fn audio_peaks(&mut self, a: &AudioRef) -> Option<Vec<u8>> {
        if let Some(v) = self.st.peaks.get(&a.path) {
            return Some(v.clone());
        }
        let pcm = self.st.bank.file(&a.path)?;
        let ch = pcm.channels.max(1) as usize;
        let frames = pcm.data.len() / ch;
        let n = 512;
        let v: Vec<u8> = (0..n)
            .map(|i| {
                let (s, e) = (i * frames / n, ((i + 1) * frames / n).max(i * frames / n + 1).min(frames));
                let m = pcm.data[s * ch..e * ch].iter().map(|x| x.unsigned_abs()).max().unwrap_or(0);
                (m as u32 * 255 / 32768) as u8
            })
            .collect();
        self.st.peaks.insert(a.path.clone(), v.clone());
        Some(v)
    }

    /// Regione di un file audio: forma d'onda vera (adattata al tempo se c'è Flex).
    pub(super) fn draw_audio_region(&mut self, p: &mut Painter, inner: Rect, reg: &Region, ink: Color) {
        let Body::Audio(a) = &reg.body else { return };
        let Some(pk) = self.audio_peaks(a) else {
            p.text(inner.x + 4, inner.y + 2, 11, "file mancante", ink);
            return;
        };
        let secs_tick = 60.0 / (self.doc.bpm as f32 * TPQ as f32);
        let speed = if a.flex && a.bpm > 0 { self.doc.bpm as f32 / a.bpm as f32 } else { 1.0 };
        let total = {
            let Some(f) = self.st.bank.file(&a.path) else { return };
            f.data.len() as f32 / f.channels.max(1) as f32 / f.rate.max(1) as f32 / speed
        };
        let mid = inner.cy();
        for x in inner.x..inner.r() {
            let t = (x - inner.x) as f32 / inner.w.max(1) as f32 * reg.len as f32 * secs_tick;
            if t >= total {
                break;
            }
            let i = ((t / total) * pk.len() as f32) as usize;
            let h = pk[i.min(pk.len() - 1)] as i32 * inner.h / 2 / 255;
            p.fill(Rect::new(x, mid - h, 1, 2 * h + 1), ink);
        }
    }

    // ------------------------------------------------------------ gesti

    pub(super) fn s_down(&mut self, cx: &mut Ctx, h: S, x: i32, y: i32) {
        let t = self.sel;
        match h {
            S::Slot(i) => self.st.plug = i as usize,
            S::Power(i) => self.edit_track(cx, |tr| {
                if let Some(s) = tr.fxs.get_mut(i as usize) {
                    s.on = !s.on;
                }
            }),
            S::Remove(i) => {
                self.edit_track(cx, |tr| {
                    if (i as usize) < tr.fxs.len() {
                        tr.fxs.remove(i as usize);
                    }
                });
                self.st.plug = self.st.plug.saturating_sub(1);
            }
            S::Manager => self.st.sheet = 1,
            S::MasterOpen => {
                self.export = None;
                self.st.sheet = 2;
            }
            S::Close => self.st.sheet = 0,
            S::Pick(k) => {
                let info = &PLUGINS[k as usize % PLUGINS.len()];
                if info.kind == plugin::Kind::Instrument {
                    // il campionatore si carica scegliendo un file qui sotto
                    return;
                }
                let Some(sl) = Slot::new(info.id) else { return };
                self.edit_track(cx, |tr| {
                    if tr.fxs.len() < 8 {
                        tr.fxs.push(sl);
                    }
                });
                self.st.plug = self.track().map_or(0, |t| t.fxs.len().saturating_sub(1));
                self.st.sheet = 0;
                self.panel = Panel::Smart;
                self.smart_tab = 3;
            }
            S::Preset(k) => {
                let Some(pr) = plugin::factory().into_iter().nth(k as usize) else { return };
                let patch = pr.patch.as_deref().and_then(|n| PATCHES.iter().position(|p| p.name == n));
                self.edit_track(cx, |tr| {
                    tr.fxs = pr.chain.clone();
                    if let (true, Some(pi)) = (pr.instrument, patch) {
                        if tr.kind == Kind::Inst {
                            tr.patch = pi as u16;
                        }
                    }
                });
                self.st.plug = 0;
                self.st.sheet = 0;
                self.panel = Panel::Smart;
                self.smart_tab = 3;
            }
            S::SavePreset => self.save_preset(cx),
            S::SampleFile(id) => self.load_sample(cx, id),
            S::PKnob(k) => {
                let (si, pi) = (k / 16, k % 16);
                let v = self.track().and_then(|t| t.fxs.get(si as usize)).and_then(|s| s.vals.get(pi as usize).copied()).unwrap_or(0.0);
                self.st.plug = si as usize;
                self.begin();
                self.drag = Some(Drag::S(SD::Knob(si, pi, y, v)));
            }
            S::Tag(code) => {
                let (d, k) = ((code / 2) as usize % 5, code % 2 + 1);
                self.st.tags[d] = if self.st.tags[d] == k { 0 } else { k };
                self.loop_scroll = 0;
            }
            S::ChordRow(b) => {
                let bar = self.doc.bar();
                self.edit(cx, |s| {
                    let cur = st::chord_at(s, b * bar);
                    let d = st::diatonic(s.key, s.minor);
                    let i = d.iter().position(|c| c.root == cur.root && c.q == cur.q).map_or(0, |i| (i + 1) % 7);
                    set_chord(s, b, d[i]);
                });
            }
            S::Strip(i) => {
                let bar = self.doc.bar();
                let b = self.pos() / bar;
                self.edit(cx, |s| {
                    let d = st::diatonic(s.key, s.minor);
                    set_chord(s, b, d[i as usize % 7]);
                });
                if !self.playing() {
                    self.head = (b + 1) * bar;
                }
            }
            S::Style(i) => self.edit_session(cx, |p| p.style = i),
            S::SessXy => {
                self.begin();
                self.drag = Some(Drag::S(SD::SessXy));
                self.s_drag(cx, SD::SessXy, x, y);
            }
            S::Step(r, c) => {
                let Some(ri) = self.region else { return };
                self.edit(cx, |s| {
                    if let Some(Body::Steps(sq)) = s.tracks.get_mut(t).and_then(|tr| tr.regions.get_mut(ri)).map(|r| &mut r.body) {
                        if let Some(v) = sq.rows.get_mut(r as usize).and_then(|row| row.1.get_mut(c as usize)) {
                            *v = match *v {
                                0 => 110,
                                v if v > 90 => 70,
                                _ => 0,
                            };
                        }
                    }
                });
            }
            S::StepLen(l) => {
                let Some(ri) = self.region else { return };
                self.edit(cx, |s| {
                    if let Some(Body::Steps(sq)) = s.tracks.get_mut(t).and_then(|tr| tr.regions.get_mut(ri)).map(|r| &mut r.body) {
                        // il nuovo tratto ripete lo schema
                        for row in sq.rows.iter_mut() {
                            let old = row.1.clone();
                            row.1 = (0..l as usize).map(|i| old[i % old.len().max(1)]).collect();
                        }
                        sq.len = l;
                    }
                });
            }
            S::Cell(ti, sc) => {
                self.sel = ti as usize;
                if self.doc.live.cell(ti as usize, sc as usize).is_none() {
                    // cella vuota: ci va la regione selezionata (o la prima) della traccia
                    let src = self.doc.tracks.get(ti as usize).and_then(|tr| self.region.and_then(|r| tr.regions.get(r)).or(tr.regions.first())).cloned();
                    if let Some(mut r) = src {
                        r.at = 0;
                        self.edit(cx, |s| {
                            s.live.cells.push(suite::diapason::Cell { track: ti, scene: sc, region: r });
                            s.live.scenes = s.live.scenes.max(sc + 1);
                        });
                    }
                    return;
                }
                let mut next = self.st.next.as_ref().map_or_else(|| self.st.active.clone(), |q| q.1.clone());
                next.resize(self.doc.tracks.len(), None);
                let cur = next[ti as usize];
                next[ti as usize] = if cur == Some(sc) { None } else { Some(sc) };
                self.launch(cx, next);
            }
            S::Scene(sc) => {
                let next: Vec<Option<u8>> = (0..self.doc.tracks.len()).map(|t| self.doc.live.cell(t, sc as usize).map(|_| sc)).collect();
                self.launch(cx, next);
            }
            S::StopAll => {
                self.st.next = None;
                self.st.active.iter_mut().for_each(|a| *a = None);
                self.stop(cx);
            }
            S::Quant(q) => self.edit(cx, |s| s.live.quant = q),
            S::Perform => {
                let n = self.doc.live.scenes;
                let order: Vec<(u8, u32)> = (0..n).filter(|&sc| self.doc.live.cells.iter().any(|c| c.scene == sc)).map(|sc| (sc, 4)).collect();
                if !order.is_empty() {
                    self.edit(cx, |s| st::perform(s, &order));
                    self.st.live = false;
                    self.st.active.clear();
                    self.head = 0;
                }
            }
            S::Score => self.st.score = !self.st.score,
            S::Chords => self.st.chords = !self.st.chords,
            S::ScaleQ => {
                if let Some(r) = self.region {
                    self.edit(cx, |s| st::scale_quantize(s, t, r));
                }
            }
            S::MasterStyle(i) => self.st.style = i,
            S::MasterGo => {
                self.begin();
                let mut doc = core::mem::take(&mut self.doc);
                self.prepare_bank(cx, &doc);
                let rep = st::master(&mut doc, &mut self.st.bank, self.st.style as usize);
                self.doc = doc;
                self.st.report = Some(rep);
                self.done(cx);
            }
            S::Ringtone => self.ringtone(cx),
        }
    }

    pub(super) fn s_drag(&mut self, cx: &mut Ctx, d: SD, x: i32, y: i32) {
        let _ = cx;
        match d {
            SD::Knob(si, pi, y0, v0) => {
                if let Some(s) = self.track_mut().and_then(|t| t.fxs.get_mut(si as usize)) {
                    let Some(pa) = s.info().and_then(|i| i.params.get(pi as usize)) else { return };
                    let v = v0 + (y0 - y) as f32 * (pa.max - pa.min) / 150.0;
                    let v = if pa.max - pa.min <= 8.0 && plugin::choice(&s.id, pi as usize, 0.0).is_some() { ((v + 0.5) as i32) as f32 } else { v };
                    s.set(pi as usize, v);
                    self.stale = true;
                }
            }
            SD::SessXy => {
                let r = self.xy;
                let px = ((x - r.x) * 100 / r.w.max(1)).clamp(0, 100) as u8;
                let py = ((r.b() - y) * 100 / r.h.max(1)).clamp(0, 100) as u8;
                if let Some(Body::Session(p)) = self.region.and_then(|ri| self.doc.tracks.get_mut(self.sel)?.regions.get_mut(ri)).map(|r| &mut r.body) {
                    (p.x, p.y) = (px, py);
                    self.stale = true;
                }
            }
        }
    }

    // ------------------------------------------------------------ azioni

    fn edit_track(&mut self, cx: &mut Ctx, f: impl FnOnce(&mut Track)) {
        let t = self.sel;
        self.edit(cx, |s| {
            let tr = if t == MASTER { Some(&mut s.master) } else { s.tracks.get_mut(t) };
            if let Some(tr) = tr {
                f(tr);
            }
        });
    }

    fn edit_session(&mut self, cx: &mut Ctx, f: impl FnOnce(&mut Player)) {
        let (t, Some(ri)) = (self.sel, self.region) else { return };
        self.edit(cx, |s| {
            if let Some(r) = s.tracks.get_mut(t).and_then(|tr| tr.regions.get_mut(ri)) {
                if let Body::Session(p) = &mut r.body {
                    f(p);
                    r.name = p.style_name().into();
                }
            }
        });
    }

    /// Lancia celle: subito se fermi (e parte la riproduzione), altrimenti al prossimo
    /// confine della quantizzazione.
    fn launch(&mut self, cx: &mut Ctx, next: Vec<Option<u8>>) {
        if self.playing() {
            let at = self.doc.live.launch_at(&self.doc, self.pos() + 1);
            self.st.next = Some((at, next));
        } else {
            self.st.active = next;
            self.st.next = None;
            if self.st.active.iter().any(Option::is_some) {
                self.head = 0;
                self.toggle(cx);
            }
        }
    }

    fn save_preset(&mut self, cx: &mut Ctx) {
        let Some(t) = self.track().cloned() else { return };
        let pr = suite::diapason::Preset { name: t.name.clone(), instrument: t.kind == Kind::Inst, patch: Some(t.patch().name.into()), chain: t.fxs.clone() };
        let dir = self.file.filter(|&f| cx.fs.exists(f)).map_or(cx.fs.music, |f| cx.fs.node(f).parent);
        let n = cx.fs.free_name(dir, &format!("{}.dpreset", t.name));
        let b = pr.to_text().into_bytes();
        let size = b.len() as u64;
        cx.fs.add(dir, &n, FsKind::Blob(b), size, cx.now_min);
        cx.reqs.push(Req::Notify { app: AppKind::Diapason, title: "Preset salvato".into(), body: n });
        self.st.sheet = 0;
    }

    /// Carica un SoundFont, un SFZ o un campione (Quick Sampler) sulla traccia scelta (o
    /// su una nuova se è una batteria o audio).
    fn load_sample(&mut self, cx: &mut Ctx, id: Id) {
        let path = cx.fs.path(id);
        let nm = String::from(stem(&cx.fs.node(id).name));
        let sm = Sampler { name: nm.clone(), path: path.clone(), preset: 0, root: 0, looped: !path.to_lowercase().ends_with(".sf2") && !path.to_lowercase().ends_with(".sfz") };
        let fs = &*cx.fs;
        let zones = sound::load_sampler(&sm, &mut |p| fs.resolve(fs.home, p).and_then(|i| fs.bytes(i)).map(|b| b.to_vec()));
        let Some(z) = zones else {
            cx.reqs.push(Req::Notify { app: AppKind::Diapason, title: "Strumento non caricato".into(), body: format!("{nm}: file non leggibile") });
            return;
        };
        self.st.bank.add_sampler(&nm, z);
        let mut t = self.sel;
        if self.doc.tracks.get(t).is_none_or(|tr| tr.kind != Kind::Inst) {
            self.begin();
            t = self.doc.add_track(Kind::Inst, None);
            self.done(cx);
        }
        self.sel = t;
        self.edit(cx, |s| {
            s.samplers.retain(|x| x.name != sm.name);
            s.samplers.push(sm);
            s.tracks[t].sampler = Some(nm.clone());
            s.tracks[t].name = nm;
        });
        self.st.sheet = 0;
    }

    fn ringtone(&mut self, cx: &mut Ctx) {
        let doc = self.doc.clone();
        self.prepare_bank(cx, &doc);
        let pcm = st::ringtone(&doc, &mut self.st.bank, 44_100);
        let Ok(b) = prisma::audio::encode(&pcm, prisma::audio::Format::Aiff) else { return };
        let dir = self.file.filter(|&f| cx.fs.exists(f)).map_or(cx.fs.music, |f| cx.fs.node(f).parent);
        let base = self.file.filter(|&f| cx.fs.exists(f)).map_or(String::from("Brano"), |f| String::from(stem(&cx.fs.node(f).name)));
        let n = cx.fs.free_name(dir, &format!("{base} (suoneria).aiff"));
        let size = b.len() as u64;
        cx.fs.add(dir, &n, FsKind::Blob(b), size, cx.now_min);
        cx.reqs.push(Req::Notify { app: AppKind::Diapason, title: "Suoneria pronta".into(), body: n });
    }

    /// Mixdown per l'esportazione con la banca (campionatori e file audio).
    pub(super) fn mixdown(&mut self, cx: &mut Ctx) -> prisma::Pcm {
        let doc = self.doc.clone();
        self.prepare_bank(cx, &doc);
        sound::render_with(&doc, 44_100, &mut self.st.bank)
    }

    /// I loop che rispettano anche i descrittori scelti.
    pub(super) fn tags_ok(&self, l: &gen::Loop) -> bool {
        self.st.tags.iter().enumerate().all(|(d, &v)| v == 0 || l.has(d, v == 2))
    }

    /// Riga dei descrittori nel browser dei loop (coppie: Acustico/Elettrico...).
    pub(super) fn draw_tags(&mut self, p: &mut Painter, x0: i32, y: i32, w: i32, th: &Theme) -> i32 {
        let cols = 2;
        let gap = 6;
        let bw = (w - gap) / cols;
        let bh = th.fs_small + 8;
        let mut y = y;
        for (d, pair) in gen::DESCRIPTORS.iter().enumerate() {
            for k in 0..2 {
                let b = Rect::new(x0 + k * (bw + gap), y, bw, bh);
                let on = self.st.tags[d] == k as u8 + 1;
                p.rrect(b, 6, if on { th.accent } else { th.sel_soft });
                p.text_center(b, th.fs_small, if k == 0 { pair.0 } else { pair.1 }, if on { rgb(0xFFFFFF) } else { th.text }, Weight::Regular);
                self.at(b, Hit::S(S::Tag(d as u8 * 2 + k as u8)));
            }
            y += bh + 4;
        }
        y
    }

    /// Slot dei plugin nella striscia del mixer: nomi dei plugin della traccia.
    pub(super) fn mix_slots(&mut self, p: &mut Painter, s: Rect, ti: usize, t: &Track, mut y: i32, fs: i32) -> i32 {
        let max = if self.compact { 1 } else { 3 };
        for (i, sl) in t.fxs.iter().take(max).enumerate() {
            let Some(info) = sl.info() else { continue };
            let b = Rect::new(s.x + 8, y, s.w - 16, fs + 6);
            p.rrect(b, 4, if sl.on { mix(hex(info.color), rgb(0x1E1E20), 120) } else { rgb(0x1E1E20) });
            p.text_center(b, fs, info.name, if sl.on { TX } else { TX3 }, Weight::Regular);
            self.at(b, Hit::S(S::Slot(i as u8)));
            let _ = ti;
            y += fs + 9;
        }
        y
    }
}

/// Chiave di violino (`y` = rigo del Sol) o di basso (`y` = rigo del Fa) a tratti.
fn clef(p: &mut Painter, x: i32, y: i32, g: i32, treble: bool, ink: Color) {
    let pts: &[(f32, f32)] = if treble {
        &[(0.3, 0.0), (0.9, -0.3), (1.0, 0.5), (0.4, 1.1), (-0.5, 1.0), (-1.0, 0.2), (-0.8, -0.8), (0.0, -1.7), (0.6, -2.6), (0.7, -3.6), (0.3, -4.3), (-0.2, -3.7), (-0.3, -2.5), (0.0, -0.6), (0.3, 1.6), (0.3, 2.4), (-0.1, 2.8), (-0.6, 2.5)]
    } else {
        &[(0.0, 0.0), (0.2, -0.7), (0.9, -1.1), (1.7, -0.8), (2.0, 0.1), (1.6, 1.1), (0.9, 1.8), (0.0, 2.4)]
    };
    let at = |q: (f32, f32)| (x + (q.0 * g as f32) as i32, y + (q.1 * g as f32) as i32);
    for w in pts.windows(2) {
        let ((x0, y0), (x1, y1)) = (at(w[0]), at(w[1]));
        p.line(x0, y0, x1, y1, if treble { 26 } else { 30 }, ink);
    }
    if !treble {
        p.circle(x + g / 4, y, g * 4 / 10, ink);
        p.circle(x + g * 26 / 10, y - g / 2, g / 5 + 1, ink);
        p.circle(x + g * 26 / 10, y + g / 2, g / 5 + 1, ink);
    }
}

/// Mette l'accordo `c` alla battuta `b` (la traccia accordi resta ordinata, una per battuta).
fn set_chord(s: &mut Song, b: u32, c: suite::diapason::Chord) {
    let bar = s.bar();
    if s.chords.is_empty() {
        // la prima modifica scrive la progressione implicita, poi si cambia la battuta
        let n = s.bars().max(4);
        s.chords = (0..n).map(|k| suite::diapason::Chord { at: k * bar, ..st::chord_at(s, k * bar) }).collect();
    }
    s.chords.retain(|x| x.at != b * bar);
    s.chords.push(suite::diapason::Chord { at: b * bar, ..c });
    s.chords.sort_by_key(|x| x.at);
}

/// File di strumenti a campioni in Musica (e sottocartelle).
fn sample_files(fs: &Fs) -> Vec<Id> {
    let mut v = fs.all_of(fs.music, |k| matches!(k, FsKind::Blob(_)));
    v.retain(|&id| {
        let n = fs.node(id).name.to_lowercase();
        [".sf2", ".sfz", ".wav", ".aif", ".aiff", ".flac"].iter().any(|e| n.ends_with(e))
    });
    v.truncate(12);
    v
}

/// Regione nuova di sequencer a passi o di Session Player (per il menu della corsia).
pub(super) fn new_body(kind: Kind, patch_cat: u8) -> Body {
    if kind == Kind::Drummer || patch_cat == 7 {
        Body::Steps(Steps::drums())
    } else {
        Body::Session(Player::new(if patch_cat == 4 { 0 } else if patch_cat == 3 { 2 } else { 1 }))
    }
}
