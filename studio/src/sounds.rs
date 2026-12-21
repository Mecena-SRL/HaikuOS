//! Pannello "Suoni" dell'editor (F10 o Ctrl+U): lista di effetti e canzoni (del progetto e
//! preset), griglia tracker per scrivere le note di una traccia, Invio = ascolta.
//! L'ascolto non suona qui: l'editor mette una `synth::Listen` in `Editor::listen` e l'host la
//! passa ad `Audio::listen`. Modificare una voce preset la copia nel progetto.

use crate::art::text_w;
use crate::theme::*;
use crate::editor::{EdKey, Editor, Request};
use crate::format;
use crate::model::*;
use crate::synth::{self, Listen, HOLD, REST};
use crate::ui::{Layout, Rect};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use haiku_engine::raster::Surface;

const BEAT: u32 = 0x202128;

/// Campi di un effetto modificabili con Sinistra/Destra.
pub const SOUND_FIELDS: [&str; 5] = ["Onda", "Frequenza", "Scivola fino a", "Durata", "Volume"];

/// Voce della lista: tipo (`sound`/`song`), id, preset (non ancora nel progetto).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Entry {
    pub song: bool,
    pub id: String,
    pub preset: bool,
}

pub struct Panel {
    pub sel: usize,
    pub top: usize,
    /// Fuoco sulla griglia/campi (`true`) o sulla lista.
    pub grid: bool,
    pub track: usize,
    pub step: usize,
    pub gtop: usize,
    /// Ottava per le note nuove.
    pub oct: u8,
    pub field: usize,
    /// Suoni e canzoni preset, letti all'apertura.
    pre: Project,
    /// Già salvato lo stato per annulla in questa sessione di modifica.
    snapped: bool,
}

impl Panel {
    pub fn new() -> Panel {
        Panel { sel: 0, top: 0, grid: false, track: 0, step: 0, gtop: 0, oct: 4, field: 0, pre: format::parse(crate::presets::AUDIO).unwrap_or_default(), snapped: false }
    }

    /// Lista: effetti e canzoni del progetto, poi i preset che il progetto non ha.
    pub fn entries(&self, p: &Project) -> Vec<Entry> {
        let mut v: Vec<Entry> = p.sounds.iter().map(|s| Entry { song: false, id: s.id.clone(), preset: false }).collect();
        v.extend(p.songs.iter().map(|s| Entry { song: true, id: s.id.clone(), preset: false }));
        v.extend(self.pre.sounds.iter().filter(|s| find(&p.sounds, &s.id).is_none()).map(|s| Entry { song: false, id: s.id.clone(), preset: true }));
        v.extend(self.pre.songs.iter().filter(|s| find(&p.songs, &s.id).is_none()).map(|s| Entry { song: true, id: s.id.clone(), preset: true }));
        v
    }

    fn song<'a>(&'a self, p: &'a Project, id: &str) -> Option<&'a Song> {
        get(&p.songs, id).or_else(|| get(&self.pre.songs, id))
    }

    fn sound<'a>(&'a self, p: &'a Project, id: &str) -> Option<&'a Sound> {
        get(&p.sounds, id).or_else(|| get(&self.pre.sounds, id))
    }
}

impl Default for Panel {
    fn default() -> Panel {
        Panel::new()
    }
}

/// Passi di una traccia come parole.
fn words(notes: &str) -> Vec<String> {
    notes.split_whitespace().map(|w| w.to_string()).collect()
}

/// Cambia la voce scelta: la copia nel progetto se è un preset, salva per annulla una volta.
fn edit_entry(ed: &mut Editor, e: &Entry, f: impl FnOnce(&mut Project, &str)) {
    let Some(mut pn) = ed.snd.take() else { return };
    if !pn.snapped {
        ed.snap();
        pn.snapped = true;
    }
    if e.preset {
        if e.song {
            if let Some(s) = get(&pn.pre.songs, &e.id) {
                ed.proj.songs.push(s.clone());
            }
        } else if let Some(s) = get(&pn.pre.sounds, &e.id) {
            ed.proj.sounds.push(s.clone());
        }
    }
    f(&mut ed.proj, &e.id);
    ed.dirty = true;
    // La lista cambia ordine quando un preset entra nel progetto: si segue la voce.
    let list = pn.entries(&ed.proj);
    pn.sel = list.iter().position(|x| x.id == e.id && x.song == e.song).unwrap_or(pn.sel);
    ed.snd = Some(pn);
}

/// Ascolto della voce scelta.
fn listen(ed: &mut Editor) {
    let Some(pn) = &ed.snd else { return };
    let list = pn.entries(&ed.proj);
    let Some(e) = list.get(pn.sel) else { return };
    ed.listen = if e.song { pn.song(&ed.proj, &e.id).cloned().map(Listen::Song) } else { pn.sound(&ed.proj, &e.id).cloned().map(Listen::Sound) };
    ed.status = format!("Ascolto: {}  ·  Spazio ferma", e.id);
    ed.status_err = false;
}

/// Apre o chiude il pannello (pulsante Suoni della barra in alto).
pub fn toggle(ed: &mut Editor) {
    if ed.snd.take().is_some() {
        ed.listen = Some(Listen::Stop);
        ed.status.clear();
    } else {
        ed.snd = Some(Panel::new());
    }
}

/// Tasti con il pannello aperto (o F10/Ctrl+U per aprirlo). `None` = tasto non preso:
/// passa all'editor.
pub fn key(ed: &mut Editor, k: EdKey) -> Option<Option<Request>> {
    if ed.snd.is_none() {
        if matches!(k, EdKey::F(10) | EdKey::Ctrl('u')) {
            ed.snd = Some(Panel::new());
            ed.status.clear();
            return Some(None);
        }
        return None;
    }
    match k {
        EdKey::Esc | EdKey::F(10) | EdKey::Ctrl('u') => {
            ed.snd = None;
            ed.listen = Some(Listen::Stop);
            ed.status.clear();
            return Some(None);
        }
        // Salva, esci, annulla, gioca: all'editor.
        EdKey::Ctrl('s' | 'q' | 'z' | 'y') | EdKey::F(5) | EdKey::F(9) => {
            ed.snd.as_mut()?.snapped = false;
            return None;
        }
        EdKey::Enter => {
            listen(ed);
            return Some(None);
        }
        EdKey::Char(' ') => {
            ed.listen = Some(Listen::Stop);
            return Some(None);
        }
        EdKey::Tab | EdKey::BackTab => {
            let pn = ed.snd.as_mut()?;
            pn.grid = !pn.grid;
            return Some(None);
        }
        _ => {}
    }
    let pn = ed.snd.as_mut()?;
    let list = pn.entries(&ed.proj);
    let n = list.len();
    if !pn.grid {
        match k {
            EdKey::Up => pn.sel = pn.sel.saturating_sub(1),
            EdKey::Down => pn.sel = (pn.sel + 1).min(n.saturating_sub(1)),
            EdKey::PageUp => pn.sel = pn.sel.saturating_sub(10),
            EdKey::PageDown => pn.sel = (pn.sel + 10).min(n.saturating_sub(1)),
            EdKey::Home => pn.sel = 0,
            EdKey::End => pn.sel = n.saturating_sub(1),
            EdKey::Right => pn.grid = true,
            _ => {}
        }
        (pn.track, pn.step, pn.gtop, pn.field, pn.snapped) = (0, 0, 0, 0, false);
        let rows = list_rows(&ed.layout());
        let pn = ed.snd.as_mut()?;
        pn.top = pn.top.min(pn.sel).max((pn.sel + 1).saturating_sub(rows));
        return Some(None);
    }
    let Some(e) = list.get(pn.sel).cloned() else { return Some(None) };
    if e.song {
        song_key(ed, &e, k);
    } else {
        sound_key(ed, &e, k);
    }
    Some(None)
}

fn sound_key(ed: &mut Editor, e: &Entry, k: EdKey) {
    let Some(pn) = ed.snd.as_mut() else { return };
    let d: i32 = match k {
        EdKey::Up => {
            pn.field = pn.field.saturating_sub(1);
            return;
        }
        EdKey::Down => {
            pn.field = (pn.field + 1).min(SOUND_FIELDS.len() - 1);
            return;
        }
        EdKey::Left | EdKey::Char('-') => -1,
        EdKey::Right | EdKey::Char('+') => 1,
        _ => return,
    };
    let field = pn.field;
    edit_entry(ed, e, |p, id| {
        let Some(i) = find(&p.sounds, id) else { return };
        let s = &mut p.sounds[i];
        let pct = |v: u32| ((v as i32 + d * (v as i32 / 10).max(5)).clamp(20, 20000)) as u32;
        match field {
            0 => s.wave = format::WAVES[(format::WAVES.iter().position(|w| w.1 == s.wave).unwrap_or(0) as i32 + d).rem_euclid(6) as usize].1,
            1 => s.freq = pct(s.freq),
            2 => s.to = if s.to == 0 && d > 0 { s.freq } else if s.to <= 20 && d < 0 { 0 } else { pct(s.to) },
            3 => s.ms = (s.ms as i32 + d * 10).clamp(10, 5000) as u32,
            _ => s.vol = (s.vol as i32 + d).clamp(0, 15) as u8,
        }
    });
    listen(ed);
}

fn song_key(ed: &mut Editor, e: &Entry, k: EdKey) {
    let Some(pn) = ed.snd.as_mut() else { return };
    let Some(song) = pn.song(&ed.proj, &e.id) else { return };
    let tracks = song.tracks.len();
    let len = song.tracks.get(pn.track).map(|t| t.notes.split_whitespace().count()).unwrap_or(0);
    let cur = song.tracks.get(pn.track).and_then(|t| t.notes.split_whitespace().nth(pn.step)).and_then(synth::step_code);
    let (track, step, oct) = (pn.track, pn.step, pn.oct);
    // Nuovo valore del passo (codice), o movimento.
    let code: u8 = match k {
        EdKey::Up => {
            pn.step = pn.step.saturating_sub(1);
            return;
        }
        EdKey::Down => {
            pn.step = (pn.step + 1).min(len.saturating_sub(1));
            return;
        }
        EdKey::PageUp => {
            pn.step = pn.step.saturating_sub(16);
            return;
        }
        EdKey::PageDown => {
            pn.step = (pn.step + 16).min(len.saturating_sub(1));
            return;
        }
        EdKey::Left => {
            if pn.track == 0 {
                pn.grid = false;
            }
            pn.track = pn.track.saturating_sub(1);
            return;
        }
        EdKey::Right => {
            pn.track = (pn.track + 1).min(tracks.saturating_sub(1));
            return;
        }
        EdKey::Char(c @ '0'..='9') => {
            pn.oct = c as u8 - b'0';
            match cur {
                Some(m) if m != REST && m != HOLD => ((pn.oct as u32 + 1) * 12 + m as u32 % 12).min(127) as u8,
                _ => return,
            }
        }
        EdKey::Char(c @ ('a'..='g' | 'A'..='G')) => {
            let semi = [9u8, 11, 0, 2, 4, 5, 7][(c.to_ascii_lowercase() as u8 - b'a') as usize];
            ((oct as u32 + 1) * 12 + semi as u32).min(127) as u8
        }
        EdKey::Char('#') => match cur {
            Some(m) if m != REST && m != HOLD && m < 127 => m + 1,
            _ => return,
        },
        EdKey::Char('.') | EdKey::Backspace | EdKey::Delete => REST,
        EdKey::Char('-') => HOLD,
        EdKey::Char('+') => {
            // Una battuta di pause in fondo alla traccia.
            edit_entry(ed, e, |p, id| {
                if let Some(t) = p.songs.iter_mut().find(|s| s.id == id).and_then(|s| s.tracks.get_mut(track)) {
                    let mut w = words(&t.notes);
                    w.extend((0..16).map(|_| ".".to_string()));
                    t.notes = w.join(" ");
                }
            });
            return;
        }
        EdKey::Char('w') => {
            edit_entry(ed, e, |p, id| {
                if let Some(t) = p.songs.iter_mut().find(|s| s.id == id).and_then(|s| s.tracks.get_mut(track)) {
                    let i = format::WAVES.iter().position(|w| w.1 == t.wave).unwrap_or(0);
                    t.wave = format::WAVES[(i + 1) % 6].1;
                }
            });
            return;
        }
        _ => return,
    };
    if len == 0 {
        return;
    }
    edit_entry(ed, e, |p, id| {
        if let Some(t) = p.songs.iter_mut().find(|s| s.id == id).and_then(|s| s.tracks.get_mut(track)) {
            let mut w = words(&t.notes);
            if let Some(x) = w.get_mut(step) {
                *x = match code {
                    REST => ".".into(),
                    HOLD => "-".into(),
                    m => synth::note_name(m),
                };
            }
            t.notes = w.join(" ");
        }
    });
    // Si sente la nota scritta; poi si scende di un passo (non per ottava e diesis).
    if code != REST && code != HOLD {
        let wave = get(&ed.proj.songs, &e.id).and_then(|s| s.tracks.get(track).map(|t| t.wave)).unwrap_or_default();
        let f = synth::freq(code) as u32;
        ed.listen = Some(Listen::Sound(Sound { id: String::new(), wave, freq: f, to: 0, ms: 160, vol: 9 }));
    }
    if let (Some(pn), false) = (ed.snd.as_mut(), matches!(k, EdKey::Char('0'..='9' | '#'))) {
        pn.step = (step + 1).min(len - 1);
    }
}

// ------------------------------------------------------------------ geometria e disegno

/// Zona del pannello: tutto il corpo sotto le schede (lista a sinistra, griglia a destra).
pub fn area(l: &Layout) -> (Rect, Rect, Rect) {
    let body = Rect::new(0, l.side.y, l.w, l.side.h);
    // Stretto, `side` è tutto il corpo: la lista prende una parte sola.
    let sw = if l.narrow { (l.u * 16).min(l.w * 2 / 5) } else { l.side.w };
    let list = Rect::new(0, body.y, sw, body.h);
    let main = Rect::new(sw, body.y, l.w - sw, body.h);
    (body, list, main)
}

/// Nome italiano di un'onda.
pub fn wave_name(w: Wave) -> &'static str {
    match format::wave_text(w) {
        "square" => "Quadra",
        "pulse" => "Impulso",
        "triangle" => "Triangolo",
        "saw" => "Dente di sega",
        "sine" => "Sinusoide",
        _ => "Rumore",
    }
}

/// Parti dell'area destra: intestazione, pulsante Ascolta, righe dei campi di un effetto.
struct Geo {
    head: Rect,
    play: Rect,
    rows: [Rect; 5],
}

fn geo(l: &Layout, main: Rect) -> Geo {
    let (u, rh) = (l.u, l.rh);
    let pw = button_w(u, l.fs, "Ascolta", true);
    let head = Rect::new(main.x + u, main.y, main.w - 3 * u - pw, rh + u);
    let play = Rect::new(main.x + main.w - u - pw, main.y + u / 2, pw, rh);
    let fw = (main.w - 2 * u).min(u * 30);
    let mut rows = [Rect::new(0, 0, 0, 0); 5];
    for (i, r) in rows.iter_mut().enumerate() {
        *r = Rect::new(main.x + u, main.y + rh + u * 2 + i as i32 * (rh + u / 3), fw, rh);
    }
    Geo { head, play, rows }
}

/// Quadratini − e + a destra di una riga.
fn steps(r: Rect) -> (Rect, Rect) {
    let sq = r.h - 6;
    (Rect::new(r.x + r.w - 2 * sq - 2, r.y + 3, sq, sq), Rect::new(r.x + r.w - sq, r.y + 3, sq, sq))
}

/// Clic con il pannello aperto. `None` = fuori dal pannello (il pannello si chiude e il clic
/// passa all'editor).
pub fn click(ed: &mut Editor, x: i32, y: i32) -> Option<Option<Request>> {
    let l = ed.layout();
    let (body, list, main) = area(&l);
    if l.sounds.contains(x, y) {
        toggle(ed);
        return Some(None);
    }
    if !body.contains(x, y) {
        ed.snd = None;
        ed.listen = Some(Listen::Stop);
        return None;
    }
    let pn = ed.snd.as_mut()?;
    if list.contains(x, y) {
        let row = ((y - list.y - l.rh - l.u) / l.rh).max(0) as usize + pn.top;
        if row < pn.entries(&ed.proj).len() {
            pn.sel = row;
            pn.grid = false;
            (pn.track, pn.step, pn.gtop, pn.field) = (0, 0, 0, 0);
            listen(ed);
        }
        return Some(None);
    }
    pn.grid = true;
    let g = geo(&l, main);
    if g.play.contains(x, y) {
        listen(ed);
        return Some(None);
    }
    let e = pn.entries(&ed.proj).get(pn.sel).cloned()?;
    if !e.song {
        if let Some(i) = g.rows.iter().position(|r| r.contains(x, y)) {
            pn.field = i;
            let (a, b) = steps(g.rows[i]);
            if a.contains(x, y) || b.contains(x, y) {
                sound_key(ed, &e, if a.contains(x, y) { EdKey::Left } else { EdKey::Right });
            }
        }
    }
    Some(None)
}

/// Tasti utili con il pannello aperto (formato di `theme::hints`).
pub fn hint(ed: &Editor) -> &'static str {
    let Some(pn) = &ed.snd else { return "" };
    let song = pn.entries(&ed.proj).get(pn.sel).map(|e| e.song).unwrap_or(false);
    match (pn.grid, song) {
        (false, _) => "↑↓|scegli · Invio|ascolta · Tab →|modifica · Esc|chiudi",
        (true, true) => "A-G|nota · 0-9|ottava · #|diesis · .|pausa · -|tiene · +|battuta · W|onda · Invio|ascolta · Spazio|ferma · Tab|lista",
        (true, false) => "↑↓|campo · ←→|cambia e ascolta · Invio|ascolta · Tab|lista · Esc|chiudi",
    }
}

/// Righe visibili della lista.
fn list_rows(l: &Layout) -> usize {
    ((l.side.h - l.rh - l.u * 2) / l.rh).max(1) as usize
}

/// Disegna il pannello sopra il corpo dell'editor.
pub fn draw<S: Surface + ?Sized>(s: &mut S, ed: &Editor, l: &Layout) {
    let Some(pn) = &ed.snd else { return };
    let (u, fs, rh) = (l.u, l.fs, l.rh);
    let (body, list, main) = area(l);
    fill(s, body, BG);
    fill(s, list, PANEL);
    fill(s, Rect::new(list.x + list.w - 1, list.y, 1, list.h), LINE);
    // Lista: come le altre liste dell'editor (riga scelta blu con la barretta a sinistra).
    label(s, shrink(Rect::new(list.x, list.y, list.w, rh + u), u), fs * 9 / 10, "SUONI E CANZONI", MUTED);
    let entries = pn.entries(&ed.proj);
    let rows = list_rows(l);
    let top = pn.top.min(pn.sel).max((pn.sel + 1).saturating_sub(rows));
    for (i, e) in entries.iter().enumerate().skip(top).take(rows) {
        let a = Rect::new(list.x + u / 2, list.y + rh + u + (i - top) as i32 * rh, list.w - u, rh);
        if i == pn.sel {
            rr(s, a, u / 3, if pn.grid { HOVER } else { SEL });
            if !pn.grid {
                rr(s, Rect::new(a.x, a.y + u / 2, u / 5 + 1, a.h - u), u / 10, ACCENT);
            }
        }
        icon(s, Rect::new(a.x + u / 3, a.y, rh * 3 / 4, rh), if e.song { "note" } else { "play" }, if e.song { VIOLET } else { TEAL });
        let nw = if e.preset { text_w(fs * 4 / 5, "preset") + u } else { 0 };
        label(s, Rect::new(a.x + u / 3 + rh, a.y, a.w - rh - nw - u / 2, a.h), fs, &e.id, if e.preset { MUTED } else if i == pn.sel { TEXT } else { 0xC9CCD4 });
        if e.preset {
            label_r(s, Rect::new(a.x, a.y, a.w - u * 2 / 3, a.h), fs * 4 / 5, "preset", DIM);
        }
    }
    scrollbar(s, Rect::new(list.x, list.y + rh + u, list.w, rows as i32 * rh), u, top, rows, entries.len());
    // Area destra.
    let Some(e) = entries.get(pn.sel) else {
        empty(s, main, fs, "Nessun suono", "");
        return;
    };
    let g = geo(l, main);
    button(s, g.play, u, fs, "Ascolta", "play", Kind::Normal, g.play.contains(ed.mx, ed.my), false);
    if e.song {
        let Some(song) = pn.song(&ed.proj, &e.id) else { return };
        let head = format!("{}  ·  {} bpm  ·  {} passi  ·  {:.1} s{}", song.name, song.bpm, synth::song_steps(song), synth::song_ms(song) as f32 / 1000.0, if song.looped { "  ·  in loop" } else { "" });
        label(s, g.head, fs * 6 / 5, &head, TEXT);
        draw_grid(s, pn, song, l, Rect::new(main.x + u, main.y + rh + u, main.w - 2 * u, main.h - rh - u * 2));
    } else {
        let Some(snd) = pn.sound(&ed.proj, &e.id) else { return };
        label(s, g.head, fs * 6 / 5, &format!("Effetto «{}»", snd.id), TEXT);
        let vals = [wave_name(snd.wave).to_string(), format!("{} Hz", snd.freq), if snd.to == 0 { "uguale".into() } else { format!("{} Hz", snd.to) }, format!("{} ms", snd.ms), format!("{} di 15", snd.vol)];
        for (i, (name, v)) in SOUND_FIELDS.iter().zip(vals.iter()).enumerate() {
            let a = g.rows[i];
            let lw = (a.w * 2 / 5).max(u * 6);
            label(s, Rect::new(a.x + u / 2, a.y, lw - u, a.h), fs * 9 / 10, name, MUTED);
            let (m, p) = steps(a);
            let bx = Rect::new(a.x + lw, a.y + 3, m.x - 4 - a.x - lw, a.h - 6);
            rr(s, bx, u / 4, if bx.contains(ed.mx, ed.my) { HOVER } else { FIELD });
            if pn.grid && i == pn.field {
                outline(s, bx, u / 4, 1.5, ACCENT);
            }
            label(s, Rect::new(bx.x + u / 2, bx.y, bx.w - u, bx.h), fs, v, TEXT);
            for (b, ic) in [(m, "-"), (p, "+")] {
                rr(s, b, u / 4, if b.contains(ed.mx, ed.my) { PRESS } else { HOVER });
                icon(s, b, ic, TEXT);
            }
        }
        // Glissando: da freq a to nel tempo (scala logaritmica approssimata).
        let gy = g.rows[4].y + rh * 2;
        let (gw, gh) = (g.rows[0].w, rh * 4);
        rr(s, Rect::new(main.x + u, gy, gw, gh), u / 3, PANEL);
        let lg = |f: u32| 32 - (f.max(20)).leading_zeros() as i32;
        let yf = |f: u32| gy + gh - u / 2 - (lg(f) - 4).clamp(0, 11) * (gh - u) / 11;
        let (y0, y1) = (yf(snd.freq), yf(if snd.to == 0 { snd.freq } else { snd.to }));
        let mut p = haiku_engine::raster::Path::new();
        p.move_to((main.x + u * 2) as f32, y0 as f32);
        p.line_to((main.x + gw) as f32, y1 as f32);
        let mut o = haiku_engine::raster::Path::new();
        p.stroke_into(&mut o, (u / 4).max(2) as f32);
        o.fill(s, ACCENT, 255);
    }
}

fn draw_grid<S: Surface + ?Sized>(s: &mut S, pn: &Panel, song: &Song, l: &Layout, a: Rect) {
    let (u, fs, rh) = (l.u, l.fs * 9 / 10, l.rh * 4 / 5);
    let numw = u * 3;
    let colw = ((a.w - numw) / song.tracks.len().max(1) as i32).min(u * 8);
    let rows = ((a.h - rh) / rh).max(1) as usize;
    let tr: Vec<Vec<&str>> = song.tracks.iter().map(|t| t.notes.split_whitespace().collect()).collect();
    let len = tr.iter().map(|t| t.len()).max().unwrap_or(0);
    let top = if pn.step < rows / 2 { 0 } else { (pn.step - rows / 2).min(len.saturating_sub(rows)) };
    for (i, t) in song.tracks.iter().enumerate() {
        let x = a.x + numw + i as i32 * colw;
        label(s, Rect::new(x + u / 3, a.y, colw - u / 2, rh), fs, &format!("{} {}", wave_name(t.wave), t.vol), if pn.grid && i == pn.track { TEXT } else { MUTED });
    }
    for r in 0..rows.min(len.saturating_sub(top)) {
        let st = top + r;
        let y = a.y + rh + r as i32 * rh;
        if st % 4 == 0 {
            s.fill_rect(a.x, y, numw + colw * song.tracks.len() as i32, rh, BEAT);
        }
        if st % 16 == 0 {
            s.fill_rect(a.x, y, numw + colw * song.tracks.len() as i32, 1, LINE);
        }
        label(s, Rect::new(a.x, y, numw, rh), fs * 4 / 5, &format!("{st}"), DIM);
        for (i, t) in tr.iter().enumerate() {
            let x = a.x + numw + i as i32 * colw;
            if pn.grid && i == pn.track && st == pn.step {
                rr(s, Rect::new(x, y, colw - u / 4, rh), u / 4, SEL);
                outline(s, Rect::new(x, y, colw - u / 4, rh), u / 4, 1.2, ACCENT);
            }
            // Le tracce più corte ricominciano: la ripetizione si vede in grigio.
            let (w, again) = match t.get(st) {
                Some(w) => (*w, false),
                None if song.looped && !t.is_empty() => (t[st % t.len()], true),
                None => continue,
            };
            let (txt, c) = match w {
                "." => ("·", DIM),
                "-" => ("|", if again { DIM } else { MUTED }),
                n => (n, if again { MUTED } else { TEXT }),
            };
            label(s, Rect::new(x + u / 3, y, colw - u / 2, rh), fs, txt, c);
        }
    }
    scrollbar(s, Rect::new(a.x, a.y + rh, numw + colw * song.tracks.len() as i32 + u / 2, rows as i32 * rh), u, top, rows, len);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_edits_a_preset_song_and_listens() {
        let p = format::parse(&crate::presets::starter("T")).unwrap();
        let mut ed = Editor::new(p);
        assert_eq!(ed.key(EdKey::F(10)), None);
        assert!(ed.snd.is_some());
        let list = ed.snd.as_ref().unwrap().entries(&ed.proj);
        let i = list.iter().position(|e| e.song && e.id == "titolo").unwrap();
        for _ in 0..i {
            ed.key(EdKey::Down);
        }
        ed.key(EdKey::Enter);
        assert!(matches!(ed.listen.take(), Some(Listen::Song(s)) if s.id == "titolo"));
        ed.key(EdKey::Tab);
        ed.key(EdKey::Char('3'));
        ed.key(EdKey::Char('c'));
        let s = get(&ed.proj.songs, "titolo").expect("copiata nel progetto");
        let w: Vec<&str> = s.tracks[0].notes.split_whitespace().collect();
        assert_eq!(&w[..2], &["C3", "-"]);
        ed.key(EdKey::Up);
        ed.key(EdKey::Char('#'));
        assert!(get(&ed.proj.songs, "titolo").unwrap().tracks[0].notes.starts_with("C#3 -"));
        assert!(matches!(ed.listen.take(), Some(Listen::Sound(_))));
        // La lista ora ha la canzone nel progetto e la segue.
        let pn = ed.snd.as_ref().unwrap();
        assert_eq!(pn.entries(&ed.proj)[pn.sel].id, "titolo");
        assert!(ed.dirty);
        assert_eq!(format::parse(&format::write(&ed.proj)).unwrap(), ed.proj);
        ed.key(EdKey::Ctrl('z'));
        assert!(get(&ed.proj.songs, "titolo").is_none());
        ed.key(EdKey::Esc);
        assert!(ed.snd.is_none() && ed.listen == Some(Listen::Stop));
    }

    #[test]
    fn panel_edits_a_sound() {
        let mut ed = Editor::new(format::parse(&crate::presets::starter("T")).unwrap());
        ed.key(EdKey::Ctrl('u'));
        ed.key(EdKey::Tab);
        ed.key(EdKey::Down);
        ed.key(EdKey::Right);
        let s = &ed.proj.sounds[0];
        let pre = crate::presets::sound(&s.id).unwrap();
        assert!(s.freq > pre.freq);
        assert!(matches!(ed.listen, Some(Listen::Sound(_))));
    }
}
