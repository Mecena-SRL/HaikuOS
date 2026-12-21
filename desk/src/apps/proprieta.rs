//! Proprietà di un file o di una cartella in una finestra a parte, come le Proprietà di Windows e
//! «Ottieni informazioni» del Finder (Ivan, 21/12/2026, «Finestra a parte»): si sposta e se ne
//! aprono più d'una, una per file. Due schede: Generale (nome da cambiare, tipo, l'app predefinita,
//! posizione, dimensione, data, etichette) e Dettagli (quelli del tipo, versioni, commento).
//! «Si apre con» dice una sola app: la predefinita del tipo, non tutte quelle che sanno aprirlo.
use super::mini::Hits;
use crate::app::*;
use crate::fs::{date_str, human_size, Fs, Id, Kind};
use crate::geom::*;
use crate::icons::draw_app;
use crate::input::{Key, Mods};
use crate::lang::{say, tr};
use crate::paint::Painter;
use crate::text::Weight;
use crate::ui::{self, TextField};
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use alloc::format;

/// Zone dei clic: nome, schede (10, 11), posizione, versioni, etichette (30-36).
pub const NOME: u16 = 1;
pub const SCHEDA: u16 = 10;
pub const POSIZIONE: u16 = 20;
pub const SIGILLA: u16 = 21;
pub const ETICHETTA: u16 = 30;

pub struct Proprieta {
    f: Id,
    scheda: usize,
    nome: Option<TextField>,
    /// Il campo del nome si apre al primo disegno (F2 e «Rinomina…» della scrivania).
    apri_nome: bool,
    errore: &'static str,
    hits: Hits,
}

impl Proprieta {
    pub fn new(f: Id) -> Proprieta {
        Proprieta { f, scheda: 0, nome: None, apri_nome: false, errore: "", hits: Hits::default() }
    }

    /// Per le prove: dove sta la zona `z` (disegnata l'ultima volta).
    pub fn zona(&self, z: u16) -> Option<Rect> {
        self.hits.0.iter().find(|h| h.1 == z).map(|h| h.0)
    }

    /// Cambia il nome col testo del campo; se il nome non va, il campo resta e dice perché.
    fn conferma(&mut self, cx: &mut Ctx) {
        let Some(t) = self.nome.as_ref().map(|tf| tf.text.trim().to_string()) else { return };
        match if cx.fs.get(self.f).is_some_and(|n| n.name == t) { Ok(()) } else { cx.fs.rename(self.f, &t) } {
            Ok(()) => self.nome = None,
            Err(e) => self.errore = e,
        }
    }
}

/// Le righe della scheda (0 Generale, 1 Dettagli): nome, valore e zona (10 app, 20 posizione,
/// 21 versioni, 30 etichette).
pub fn righe(fs: &Fs, scelte: &[(String, AppKind)], now: u32, f: Id, scheda: usize) -> Vec<(&'static str, String, u16)> {
    let n = fs.node(f);
    let mut v = Vec::new();
    if scheda == 0 {
        let e = estensione(&n.name);
        v.push(("Tipo", if e.is_empty() || n.is_dir() { tr(n.type_name()).to_string() } else { format!("{} (.{e})", tr(n.type_name())) }, 0));
        if !n.is_dir() {
            v.push(("Si apre con", tr(app_predefinita(&n.kind, &n.name, scelte).name()).to_string(), 10));
        }
        // La posizione coi nomi di File («Casa › Scrivania»); il percorso vero lo dà «Copia percorso».
        let mut ch = fs.chain(n.parent);
        ch.drain(..ch.iter().position(|&c| c == fs.home).unwrap_or(1.min(ch.len())));
        let dove: Vec<String> = ch.iter().map(|&c| if c == fs.home { tr("Casa").into() } else { fs.display_name(c) }).collect();
        v.push(("Posizione", dove.join(" › "), 20));
        let b = n.size.to_string();
        let byte: String = b.chars().enumerate().flat_map(|(i, c)| ((i > 0 && (b.len() - i) % 3 == 0).then_some('.')).into_iter().chain([c])).collect();
        let peso = human_size(n.size);
        let dim = if n.is_dir() {
            format!("{}, {}", say("% elementi", "% items").replace('%', &fs.count(f).to_string()), human_size(fs.size(f)))
        } else if n.size < 1024 {
            peso
        } else {
            format!("{peso} ({byte} byte)")
        };
        v.push(("Dimensione", dim, 0));
        v.push(("Modificato", date_str(n.mtime, now), 0));
        v.push(("Etichette", String::new(), ETICHETTA));
        return v;
    }
    let durata = |s: u32| format!("{}:{:02}", s / 60, s % 60);
    if let Some(a) = crate::pacchetti::di(fs, f).and_then(crate::pacchetti::app) {
        v.extend([("Versione", a.versione(), 0), ("Fatta per", crate::pacchetti::origine_nome(a.origin).unwrap_or("HaikuOS").into(), 0), ("Sviluppatore", a.impronta(), 0), ("Nome tecnico", a.id, 0)]);
        return v;
    }
    match &n.kind {
        Kind::Folder => {
            let (d, k) = fs.children(f).iter().fold((0, 0), |(d, k), &c| if fs.node(c).is_dir() { (d + 1, k) } else { (d, k + 1) });
            v.push(("Contenuto", say("% cartelle, & file", "% folders, & files").replace('%', &d.to_string()).replace('&', &k.to_string()), 0));
        }
        Kind::Image { w, h, .. } => v.push(("Pixel", format!("{w} × {h}"), 0)),
        Kind::Audio { title, artist, album, secs, .. } => {
            v.extend([("Titolo", title.clone(), 0), ("Artista", artist.clone(), 0), ("Album", album.clone(), 0), ("Durata", durata(*secs), 0)]);
        }
        Kind::Video { secs, .. } => v.push(("Durata", durata(*secs), 0)),
        Kind::Text(t) | Kind::Code(t) => v.push(("Contenuto", say("% righe, & parole", "% lines, & words").replace('%', &t.lines().count().to_string()).replace('&', &t.split_whitespace().count().to_string()), 0)),
        _ => {}
    }
    if !n.is_dir() {
        v.push(("Versioni", say("% sigillate", "% sealed").replace('%', &fs.seals_of(f).len().to_string()), SIGILLA));
    }
    if !n.note.is_empty() {
        v.push(("Commento", n.note.clone(), 0));
    }
    v
}

impl App for Proprieta {
    fn kind(&self) -> AppKind {
        AppKind::Proprieta
    }
    fn title(&self, fs: &Fs) -> String {
        fs.get(self.f).map_or_else(|| tr("Proprietà").into(), |n| format!("{} {}", tr("Proprietà di"), n.name))
    }
    fn size(&self) -> (i32, i32) {
        (440, 380)
    }
    fn min_size(&self) -> (i32, i32) {
        (300, 260)
    }
    fn selected(&self) -> Option<Id> {
        Some(self.f)
    }
    fn typing(&self) -> bool {
        self.nome.is_some()
    }
    fn claims(&self, _k: Key, m: Mods) -> bool {
        self.nome.is_some() && !m.sup
    }
    fn goto(&mut self, what: &str) {
        self.apri_nome = what == "nome";
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        self.hits.clear();
        let f = self.f;
        if !cx.fs.exists(f) {
            ui::notice(p, r, tr("Il file non c'è più"), &th);
            return;
        }
        if core::mem::take(&mut self.apri_nome) {
            (self.nome, self.errore) = (Some(TextField::new(&cx.fs.node(f).name)), "");
        }
        let n = cx.fs.node(f).clone();
        // Finestra bassa (PSP): miniatura e righe più strette.
        let basso = r.h < 330;
        let (ts, pad, rh) = if basso { (40, 12, th.fs + 8) } else { (56, 20, th.fs + 16) };
        let ir = Rect::new(r.x + pad, r.y + pad - 4, ts, ts);
        if matches!(n.kind, Kind::Image { .. } | Kind::Video { .. }) {
            let d = p.dev(ir);
            let b = cx.thumbs.get(cx.fs, f, d.w, d.h).clone();
            p.image(&b, ir, 8);
        } else {
            draw_app(p, cx.icons, icona_di(cx.fs, f), ir);
        }
        let tx = ir.r() + 14;
        let nr = Rect::new(tx - 6, ir.y, r.r() - pad - tx + 6, th.fs_title + 14);
        match &self.nome {
            Some(tf) => tf.draw(p, nr, true, &th),
            None => {
                p.text_fit(tx, nr.y + (nr.h - th.fs_title * 5 / 4) / 2, th.fs_title, &n.name, th.text, nr.w - 6, Weight::Bold);
            }
        }
        self.hits.area(nr, NOME);
        let sub = if !self.errore.is_empty() {
            tr(self.errore).to_string()
        } else if self.nome.is_some() {
            say("Invio cambia il nome, Esc lo lascia com'era", "Enter renames, Esc keeps the old name").into()
        } else {
            format!("{} · {}", tr(n.type_name()), human_size(if n.is_dir() { cx.fs.size(f) } else { n.size }))
        };
        p.text_fit(tx, nr.b() + 4, th.fs_small, &sub, if self.errore.is_empty() { th.text2 } else { th.seal }, r.r() - pad - tx, Weight::Regular);
        // Le schede, come il controllo segmentato del sistema ma a parole.
        let sw = (r.w - 2 * pad).min(260);
        let sr = Rect::new(r.x + (r.w - sw) / 2, ir.b() + if basso { 8 } else { 16 }, sw, th.row_h);
        p.rrect(sr, 7, th.sel_soft);
        for (i, t) in ["Generale", "Dettagli"].into_iter().enumerate() {
            let c = ui::seg_rect(sr, 2, i);
            if i == self.scheda {
                p.shadow(c.inset(2), 5, 3, 1, rgba(0, 40));
                p.rrect(c.inset(2), 5, th.control);
            }
            p.text_center(c, th.fs_small, t, th.text, if i == self.scheda { Weight::Medium } else { Weight::Regular });
            self.hits.area(c, SCHEDA + i as u16);
        }
        let mut y = sr.b() + if basso { 4 } else { 12 };
        let (lx, vr) = (r.x + (r.w * 30 / 100).clamp(90, 130), r.r() - pad);
        for (lab, val, z) in righe(cx.fs, cx.predefinite, cx.now_min, f, self.scheda) {
            let ty = y + (rh - th.fs * 5 / 4) / 2;
            let lw = p.text_w(th.fs_small, lab);
            p.text(lx - lw, ty + 1, th.fs_small, lab, th.text3);
            let x = lx + 14;
            match z {
                // Una sola app per tipo di file (Ivan, 21/12/2026): la predefinita, con la sua tessera.
                10 => {
                    let is = 16.min(rh - 4);
                    draw_app(p, cx.icons, app_predefinita(&n.kind, &n.name, cx.predefinite).icon(), Rect::new(x, y + (rh - is) / 2, is, is));
                    p.text_fit(x + is + 8, ty, th.fs, &val, th.text, vr - x - is - 8, Weight::Regular);
                }
                ETICHETTA => {
                    let d = th.fs + 2;
                    for (i, (c, _)) in crate::fs::TAGS.iter().enumerate() {
                        let cr = Rect::new(x + i as i32 * (d + 8), y + (rh - d) / 2, d, d);
                        p.circle(cr.cx(), cr.cy(), d / 2, rgb(*c));
                        if n.tags & (1 << i) == 0 {
                            p.circle(cr.cx(), cr.cy(), d / 2 - 2, th.window);
                        }
                        self.hits.area(cr.inset(-3), ETICHETTA + i as u16);
                    }
                }
                _ => {
                    let vw = p.text_fit(x, ty, th.fs, &val, if z == POSIZIONE { th.accent } else { th.text }, vr - x, Weight::Regular);
                    if z == POSIZIONE {
                        self.hits.area(Rect::new(x, y, vw, rh), POSIZIONE);
                    }
                    if z == SIGILLA {
                        let sx = x + vw + 14;
                        let lw = p.text_fit(sx, ty, th.fs, tr("Sigilla ora"), th.accent, vr - sx, Weight::Medium);
                        self.hits.area(Rect::new(sx, y, lw, rh), SIGILLA);
                    }
                }
            }
            y += rh;
        }
    }
    fn campi(&mut self) -> Vec<&mut TextField> {
        self.nome.iter_mut().collect()
    }
    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, _c: u8, _m: Mods) {
        let hit = self.hits.at(x, y);
        // Un clic fuori dal campo del nome lo conferma (come il Finder).
        if hit != Some(NOME) {
            self.conferma(cx);
        }
        let f = self.f;
        if !cx.fs.exists(f) {
            return;
        }
        match hit {
            Some(NOME) if self.nome.is_none() => self.nome = Some(TextField::new(&cx.fs.node(f).name)),
            Some(z @ 10..=11) => self.scheda = (z - SCHEDA) as usize,
            Some(POSIZIONE) => cx.reqs.push(Req::OpenWith(AppKind::Files, f)),
            Some(SIGILLA) => {
                cx.fs.seal(f, cx.now_min);
            }
            Some(z @ 30..=36) => cx.fs.node_mut(f).tags ^= 1 << (z - ETICHETTA),
            _ => {}
        }
    }
    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        if let Some(tf) = self.nome.as_mut() {
            match k {
                Key::Esc => self.nome = None,
                Key::Enter => self.conferma(cx),
                _ => {
                    tf.key(k, m);
                    self.errore = "";
                }
            }
            return true;
        }
        match k {
            Key::F(2) => self.apri_nome = true,
            Key::Left | Key::Right => self.scheda ^= 1,
            Key::Esc | Key::Enter => cx.reqs.push(Req::CloseMe),
            _ => return false,
        }
        true
    }
}
