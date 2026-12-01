//! Pannello «Crea» dell'editor: elenco delle procedure guidate (filtrabile mentre si scrive),
//! domande una alla volta con anteprima, e riga «Scrivi in italiano» (`nl.rs`).
//! Si apre con il pulsante Crea in alto, Ctrl+G (Guida), Ctrl+Spazio, Ctrl+L (italiano).
//! Ogni modifica passa da `Editor::replace_proj`: Ctrl+Z la annulla come il resto.

use crate::art::{round_rect, text, text_w};
use crate::editor::{EdKey, Editor, Request, Tab, TextEd};
use crate::format;
use crate::model::*;
use crate::nl::{self, Ctx};
use crate::ui::{Layout, Rect};
use crate::wizard::{self, Built, Q, Wizard, PROCS};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use haiku_engine::raster::Surface;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Mode {
    /// Elenco delle procedure (e prima riga: fai la frase scritta).
    #[default]
    List,
    /// Riga «Scrivi in italiano».
    Nl,
    /// Procedura guidata in corso.
    Wiz,
}

#[derive(Clone, Debug, Default)]
pub struct Assist {
    pub open: bool,
    pub mode: Mode,
    pub input: TextEd,
    /// Il testo è il valore proposto: il primo tasto lo sostituisce.
    pub fresh: bool,
    pub sel: usize,
    pub top: usize,
    pub wiz: Option<Wizard>,
    /// Anteprima della procedura (ricalcolata a ogni risposta, non a ogni tasto).
    pub preview: Option<Result<Built, String>>,
    /// Esito dell'ultima frase: righe e se è un errore.
    pub out: Vec<String>,
    pub err: bool,
    pub ctx: Ctx,
}

/// Contesto dall'editor: mappa e cursore (solo sulla scheda Mappa), evento aperto.
fn context(ed: &Editor) -> Ctx {
    let mut c = Ctx::default();
    if let Some(m) = ed.cur_map() {
        c.map = m.id.clone();
        if ed.tab == Tab::Mappa {
            c.x = ed.cur.0.clamp(0, m.w as i32 - 1) as u16;
            c.y = ed.cur.1.clamp(0, m.h as i32 - 1) as u16;
        } else {
            (c.x, c.y) = (u16::MAX, u16::MAX);
        }
    }
    if ed.tab == Tab::Eventi && matches!(ed.text_of.0, "event" | "cutscene") {
        c.event = ed.text_of.1.clone();
        for m in &ed.proj.maps {
            for t in &m.things {
                if let ThingKind::Npc { name, event, .. } = &t.kind {
                    if *event == c.event {
                        c.who = name.clone();
                    }
                }
            }
        }
    }
    c
}

/// Apre il pannello.
pub fn open(ed: &mut Editor, mode: Mode) {
    ed.commit();
    let ctx = context(ed);
    ed.assist = Assist { open: true, mode, input: TextEd::new("", false, false), ctx, ..Default::default() };
    list_sel(ed);
}

fn close(ed: &mut Editor) {
    ed.assist.open = false;
    ed.assist.wiz = None;
    ed.assist.preview = None;
}

/// Voci dell'elenco: 0 = la frase scritta, poi le procedure che corrispondono.
pub fn entries(a: &Assist) -> Vec<usize> {
    wizard::filter(&a.input.text())
}

fn list_sel(ed: &mut Editor) {
    let a = &mut ed.assist;
    let typed = !a.input.text().trim().is_empty();
    a.sel = if typed && !entries(a).is_empty() { 1 } else { 0 };
    a.top = 0;
}

/// Scelte visibili della domanda corrente (filtrate da ciò che si scrive).
pub fn choices(ed: &Editor) -> Vec<(String, String)> {
    let a = &ed.assist;
    let Some(w) = &a.wiz else { return Vec::new() };
    let all = w.options(&ed.proj);
    if a.fresh || matches!(w.ask().map(|x| x.q), Some(Q::List(_))) {
        return all;
    }
    let f = nl::fold(a.input.text().trim());
    all.into_iter().filter(|(v, l)| nl::fold(l).contains(&f) || nl::fold(v).contains(&f)).collect()
}

/// Testo proposto per la domanda corrente: l'etichetta della scelta o il valore.
fn shown(ed: &Editor) -> String {
    let Some(w) = &ed.assist.wiz else { return String::new() };
    let v = w.vals.get(w.step).cloned().unwrap_or_default();
    match w.ask().map(|a| a.q) {
        Some(Q::Choice(_) | Q::YesNo) => w.options(&ed.proj).into_iter().find(|o| o.0 == v).map(|o| o.1).unwrap_or(v),
        _ => v,
    }
}

fn start_step(ed: &mut Editor) {
    let s = shown(ed);
    let a = &mut ed.assist;
    a.input = TextEd::new(&s, false, false);
    a.fresh = true;
    a.top = 0;
    let v = a.wiz.as_ref().and_then(|w| w.vals.get(w.step).cloned()).unwrap_or_default();
    ed.assist.sel = choices(ed).iter().position(|o| o.0 == v).unwrap_or(0);
    let p = ed.proj.clone();
    let a = &mut ed.assist;
    a.preview = a.wiz.as_ref().map(|w| w.build(&p, &a.ctx));
}

fn start_wizard(ed: &mut Editor, proc: usize) {
    let w = Wizard::new(&ed.proj, &ed.assist.ctx, proc);
    ed.assist.mode = Mode::Wiz;
    ed.assist.wiz = Some(w);
    ed.assist.out.clear();
    start_step(ed);
}

/// Applica un risultato: progetto nuovo o testo da unire, con controllo degli errori.
fn apply(ed: &mut Editor, b: &Built) -> Result<(), String> {
    let np = if b.replace { format::parse(&b.text).map_err(|e| e.msg)? } else { nl::apply(&ed.proj, &b.text)? };
    ed.replace_proj(np, &b.say);
    Ok(())
}

/// Esegue la frase scritta.
fn run_nl(ed: &mut Editor) {
    let src = ed.assist.input.text();
    if src.trim().is_empty() {
        return;
    }
    let r = nl::run(&ed.proj, &ed.assist.ctx, &src).and_then(|d| {
        let say = d.summary.first().map(|s| s.trim_end_matches(':').to_string()).unwrap_or_default();
        apply(ed, &Built { text: d.text.clone(), say, replace: false })?;
        Ok(d)
    });
    let a = &mut ed.assist;
    a.mode = Mode::Nl;
    match r {
        Ok(d) => {
            a.out = d.summary;
            a.err = false;
            a.input = TextEd::new("", false, false);
            // I comandi seguenti vanno nello stesso evento.
            if let Some(id) = d.text.lines().filter_map(|l| l.strip_prefix("event ")).next_back() {
                if a.ctx.event.is_empty() {
                    a.ctx.event = id.trim().to_string();
                }
            }
        }
        Err(e) => {
            a.out = alloc::vec![nl::cap(&e)];
            a.err = true;
        }
    }
}

fn answer(ed: &mut Editor) {
    let p = ed.proj.clone();
    let typed = ed.assist.input.text();
    let ch = choices(ed);
    let Some(w) = &mut ed.assist.wiz else { return };
    let q = w.ask().map(|a| a.q);
    let v = match q {
        Some(Q::Choice(_) | Q::YesNo) => ch.get(ed.assist.sel).map(|o| if o.0.is_empty() { o.1.clone() } else { o.0.clone() }).unwrap_or(typed),
        _ => typed,
    };
    let ctx = ed.assist.ctx.clone();
    match w.answer(&p, &ctx, &v) {
        Ok(()) => {
            ed.assist.out.clear();
            if w.done() {
                let b = w.build(&p, &ctx);
                match b.and_then(|b| apply(ed, &b).map(|_| b)) {
                    Ok(_) => close(ed),
                    Err(e) => {
                        ed.assist.out = alloc::vec![nl::cap(&e)];
                        ed.assist.err = true;
                        if let Some(w) = &mut ed.assist.wiz {
                            w.back();
                        }
                        start_step(ed);
                    }
                }
            } else {
                start_step(ed);
            }
        }
        Err(e) => {
            ed.assist.out = alloc::vec![nl::cap(&e)];
            ed.assist.err = true;
        }
    }
}

/// Tasti con il pannello aperto (o che lo aprono).
pub fn key(ed: &mut Editor, k: EdKey) -> Option<Request> {
    if !ed.assist.open {
        let m = if k == EdKey::Ctrl('l') { Mode::Nl } else { Mode::List };
        open(ed, m);
        return None;
    }
    match k {
        EdKey::Ctrl('z') => {
            ed.undo();
            return None;
        }
        EdKey::Ctrl('y') => {
            ed.redo();
            return None;
        }
        EdKey::Ctrl('s') => return Some(Request::Save),
        EdKey::Ctrl('l') => {
            ed.assist.mode = Mode::Nl;
            return None;
        }
        EdKey::Ctrl('g') | EdKey::Ctrl(' ') | EdKey::Char('\0') => {
            close(ed);
            return None;
        }
        _ => {}
    }
    let mode = ed.assist.mode;
    match (mode, k) {
        (Mode::Wiz, EdKey::Esc) => {
            ed.assist.out.clear();
            if ed.assist.wiz.as_mut().map(|w| w.back()) == Some(true) {
                start_step(ed);
            } else {
                ed.assist.mode = Mode::List;
                ed.assist.wiz = None;
                ed.assist.input = TextEd::new("", false, false);
                list_sel(ed);
            }
        }
        (_, EdKey::Esc) => close(ed),
        (Mode::List, EdKey::Up) => ed.assist.sel = ed.assist.sel.saturating_sub(1),
        (Mode::List, EdKey::Down) => ed.assist.sel = (ed.assist.sel + 1).min(entries(&ed.assist).len()),
        (Mode::List, EdKey::Enter) => {
            let e = entries(&ed.assist);
            match ed.assist.sel {
                0 => run_nl(ed),
                i => {
                    if let Some(&p) = e.get(i - 1) {
                        start_wizard(ed, p);
                    }
                }
            }
        }
        (Mode::Nl, EdKey::Enter) => run_nl(ed),
        (Mode::Wiz, EdKey::Up) => ed.assist.sel = ed.assist.sel.saturating_sub(1),
        (Mode::Wiz, EdKey::Down) => ed.assist.sel = (ed.assist.sel + 1).min(choices(ed).len().saturating_sub(1)),
        (Mode::Wiz, EdKey::Tab) => {
            // Lista: aggiunge la scelta evidenziata.
            if matches!(ed.assist.wiz.as_ref().and_then(|w| w.ask()).map(|a| a.q), Some(Q::List(_))) {
                if let Some(o) = choices(ed).get(ed.assist.sel).cloned() {
                    let mut t = if ed.assist.fresh { String::new() } else { ed.assist.input.text() };
                    if !t.trim().is_empty() {
                        t.push_str(", ");
                    }
                    t.push_str(&o.0);
                    ed.assist.input = TextEd::new(&t, false, false);
                    ed.assist.fresh = false;
                }
            }
        }
        (Mode::Wiz, EdKey::Enter) => answer(ed),
        _ => {
            let a = &mut ed.assist;
            if a.fresh && matches!(k, EdKey::Char(_) | EdKey::Backspace | EdKey::Delete) {
                a.input = TextEd::new("", false, false);
            }
            let before = a.input.text();
            a.input.key(k, 1);
            if a.input.text() != before {
                a.fresh = false;
                a.out.clear();
                match a.mode {
                    Mode::List => list_sel(ed),
                    Mode::Wiz => ed.assist.sel = 0,
                    Mode::Nl => {}
                }
            }
        }
    }
    None
}

// ------------------------------------------------------------------ geometria

pub struct Geo {
    pub panel: Rect,
    pub title: Rect,
    pub input: Rect,
    pub list: Rect,
    pub right: Rect,
    pub foot: Rect,
    pub rows: usize,
}

/// Geometria del pannello: nella procedura la domanda sta sopra la riga di testo, nella
/// modalità italiano c'è il titolo degli esempi sopra l'elenco.
pub fn geo(l: &Layout, mode: Mode) -> Geo {
    let (u, rh) = (l.u, l.rh);
    let w = (l.w - 4 * u).min(u * 76);
    let h = (l.h - 4 * u).min(u * 44);
    let panel = Rect::new((l.w - w) / 2, (l.h - h) / 2, w, h);
    let title = Rect::new(panel.x + u, panel.y + u / 2, w - 2 * u, rh + u / 2);
    let ask = if mode == Mode::Wiz { rh - u / 4 } else { 0 };
    let input = Rect::new(panel.x + u, title.y + title.h + ask, w - 2 * u, rh + u / 2);
    let body_y = input.y + input.h + u + if mode == Mode::Nl { rh * 3 / 4 } else { 0 };
    let foot = Rect::new(panel.x + u, panel.y + h - rh - u / 2, w - 2 * u, rh);
    let body_h = foot.y - body_y - u / 2;
    let lw = (w - 3 * u) * 9 / 20;
    let list = Rect::new(panel.x + u, body_y, lw, body_h);
    let right = Rect::new(list.x + lw + u, body_y, w - 3 * u - lw, body_h);
    Geo { panel, title, input, list, right, foot, rows: (body_h / rh).max(1) as usize }
}

/// Clic con il pannello aperto.
pub fn click(ed: &mut Editor, x: i32, y: i32) -> Option<Request> {
    let l = ed.layout();
    let g = geo(&l, ed.assist.mode);
    if !g.panel.contains(x, y) {
        close(ed);
        return None;
    }
    if !g.list.contains(x, y) {
        return None;
    }
    let rows = g.rows;
    let sel = ed.assist.sel;
    let top = if ed.assist.mode != Mode::Nl && sel >= ed.assist.top + rows { sel + 1 - rows } else if ed.assist.mode != Mode::Nl { ed.assist.top.min(sel) } else { ed.assist.top };
    let i = top + ((y - g.list.y) / l.rh) as usize;
    match ed.assist.mode {
        Mode::List => {
            if i <= entries(&ed.assist).len() {
                ed.assist.sel = i;
                return key(ed, EdKey::Enter);
            }
        }
        Mode::Wiz => {
            if i < choices(ed).len() {
                ed.assist.sel = i;
                if matches!(ed.assist.wiz.as_ref().and_then(|w| w.ask()).map(|a| a.q), Some(Q::List(_))) {
                    return key(ed, EdKey::Tab);
                }
                return key(ed, EdKey::Enter);
            }
        }
        Mode::Nl => {
            // Clic su un esempio: lo copia nella riga.
            if let Some(e) = nl::EXAMPLES.get(i) {
                ed.assist.input = TextEd::new(e, false, false);
            }
        }
    }
    None
}

pub fn wheel(ed: &mut Editor, dy: i32) {
    let a = &mut ed.assist;
    a.top = (a.top as i32 + dy * 3).max(0) as usize;
}

// ------------------------------------------------------------------ disegno

use crate::theme::{hints, icon, scrollbar, ACCENT, DIM, FIELD, GREEN, MUTED, POP as PANEL, RED, SEL, SOFT, TEXT};

fn line<S: Surface + ?Sized>(s: &mut S, r: Rect, fs: i32, t: &str, c: u32) {
    if r.w <= 0 {
        return;
    }
    let y = r.y + (r.h - fs * 6 / 5) / 2;
    if text_w(fs, t) <= r.w {
        text(s, r.x, y, fs, t, c);
        return;
    }
    let mut cut = String::new();
    for ch in t.chars() {
        cut.push(ch);
        if text_w(fs, &cut) + text_w(fs, "…") > r.w {
            cut.pop();
            break;
        }
    }
    cut.push('…');
    text(s, r.x, y, fs, &cut, c);
}

/// Righe di testo a capo nella larghezza `w`.
fn wrap(t: &str, fs: i32, w: i32) -> Vec<String> {
    let mut out = Vec::new();
    for para in t.split('\n') {
        let mut cur = String::new();
        let ind: String = para.chars().take_while(|c| *c == ' ').collect();
        for word in para.split(' ').filter(|x| !x.is_empty()) {
            let cand = if cur.is_empty() { format!("{ind}{word}") } else { format!("{cur} {word}") };
            if text_w(fs, &cand) > w && !cur.is_empty() {
                out.push(core::mem::take(&mut cur));
                cur = format!("{ind}  {word}");
            } else {
                cur = cand;
            }
        }
        out.push(cur);
    }
    out
}

/// Disegna il pannello sopra l'editor.
pub fn draw<S: Surface + ?Sized>(s: &mut S, ed: &Editor, l: &Layout) {
    let a = &ed.assist;
    if !a.open {
        return;
    }
    let (u, fs, rh) = (l.u, l.fs, l.rh);
    let g = geo(l, a.mode);
    round_rect(s, 0, 0, l.w, l.h, 0, 0x000000, 150);
    round_rect(s, g.panel.x - 1, g.panel.y - 1, g.panel.w + 2, g.panel.h + 2, u, 0x3A3D48, 255);
    round_rect(s, g.panel.x, g.panel.y, g.panel.w, g.panel.h, u, PANEL, 255);
    // Titolo.
    let (title, step) = match (a.mode, &a.wiz) {
        (Mode::Wiz, Some(w)) => (w.def().name.to_string(), format!("Domanda {} di {}", (w.step + 1).min(w.def().asks.len()), w.def().asks.len())),
        (Mode::Nl, _) => ("Scrivi in italiano".into(), "Ctrl+G elenco".into()),
        _ => ("Crea".into(), "Ctrl+L scrivi in italiano".into()),
    };
    icon(s, Rect::new(g.title.x, g.title.y, g.title.h, g.title.h), if a.mode == Mode::Nl { "pencil" } else { "+" }, ACCENT);
    line(s, Rect::new(g.title.x + g.title.h + u / 3, g.title.y, g.title.w - g.title.h, g.title.h), fs * 6 / 5, &title, TEXT);
    let sw = text_w(fs * 9 / 10, &step);
    line(s, Rect::new(g.title.x + g.title.w - sw, g.title.y, sw, g.title.h), fs * 9 / 10, &step, MUTED);
    // Domanda (procedura) sopra la riga di testo.
    let input = g.input;
    if let (Mode::Wiz, Some(w)) = (a.mode, &a.wiz) {
        if let Some(ask) = w.ask() {
            line(s, Rect::new(input.x, input.y - rh, input.w, rh), fs, ask.label, ACCENT);
        }
    }
    round_rect(s, input.x, input.y, input.w, input.h, u / 3, FIELD, 255);
    let ti = Rect::new(input.x + u / 2, input.y, input.w - u, input.h);
    let t = a.input.text();
    if t.is_empty() {
        let ph = match a.mode {
            Mode::List => "Cerca (nemico, mappa, porta…) o scrivi una frase in italiano",
            Mode::Nl => "Es.: metti un png anziano in villaggio 5 4 che dice 'Ciao'",
            Mode::Wiz => "Invio = va bene così",
        };
        line(s, ti, fs, ph, DIM);
    } else {
        // Il proposto è evidenziato: scrivendo si sostituisce.
        if a.fresh {
            let w = text_w(fs, &t).min(ti.w);
            round_rect(s, ti.x - 2, ti.y + u / 3, w + 4, ti.h - 2 * (u / 3), 2, SEL, 255);
        }
        line(s, ti, fs, &t, TEXT);
    }
    if !a.fresh || t.is_empty() {
        let before: String = t.chars().take(a.input.col).collect();
        let cx = (ti.x + text_w(fs, &before)).min(ti.x + ti.w);
        s.fill_rect(cx, input.y + u / 3, 2.max(u / 8), input.h - 2 * (u / 3), ACCENT);
    }
    let (list, right, rows) = (g.list, g.right, g.rows);
    // Elenco a sinistra.
    let items: Vec<(String, String)> = match a.mode {
        Mode::List => {
            let first = if t.trim().is_empty() { ("Scrivi in italiano…".to_string(), "Ctrl+L".to_string()) } else { (format!("Fai: «{}»", t.trim()), "frase".into()) };
            core::iter::once(first).chain(entries(a).into_iter().map(|i| (PROCS[i].name.to_string(), String::new()))).collect()
        }
        Mode::Wiz => choices(ed).into_iter().map(|(v, l)| (l, if matches!(a.wiz.as_ref().and_then(|w| w.ask()).map(|x| x.q), Some(Q::List(_))) { v } else { String::new() })).collect(),
        Mode::Nl => nl::EXAMPLES.iter().map(|e| (e.to_string(), String::new())).collect(),
    };
    let sel = if a.mode == Mode::Nl { usize::MAX } else { a.sel };
    let top = if sel != usize::MAX && sel >= a.top + rows { sel + 1 - rows } else { a.top.min(sel) };
    if a.mode == Mode::Nl {
        line(s, Rect::new(list.x, list.y - rh * 3 / 4, list.w, rh), fs * 8 / 10, "ESEMPI (clic per copiarli)", DIM);
    }
    if a.mode == Mode::Wiz && items.is_empty() {
        let hint = match a.wiz.as_ref().and_then(|w| w.ask()).map(|x| x.q) {
            Some(Q::Num(lo, hi)) => format!("Un numero da {lo} a {hi}"),
            Some(Q::Pos(_)) => "Colonna e riga, es. 5 4".into(),
            Some(Q::Phrases) => "Frasi in italiano, una dopo l'altra".into(),
            _ => "Scrivi e premi Invio".into(),
        };
        for (i, w) in wrap(&hint, fs, list.w).iter().enumerate() {
            line(s, Rect::new(list.x, list.y + i as i32 * rh, list.w, rh), fs, w, MUTED);
        }
    }
    for (k, (label, note)) in items.iter().enumerate().skip(top).take(rows) {
        let r = Rect::new(list.x, list.y + (k - top) as i32 * rh, list.w, rh);
        let on = k == sel;
        if on {
            round_rect(s, r.x, r.y + 1, r.w, r.h - 2, u / 3, SEL, 255);
        }
        let nw = if note.is_empty() { 0 } else { text_w(fs * 8 / 10, note) + u };
        line(s, Rect::new(r.x + u / 2, r.y, r.w - u - nw, r.h), fs, label, if on { TEXT } else if a.mode == Mode::Nl { MUTED } else { SOFT });
        if nw > 0 {
            line(s, Rect::new(r.x + r.w - nw, r.y, nw - u / 2, r.h), fs * 8 / 10, note, DIM);
        }
    }
    scrollbar(s, Rect::new(list.x, list.y, list.w + u / 2, rows as i32 * rh), u, top, rows, items.len());
    // A destra: descrizione, anteprima, esito.
    round_rect(s, right.x, right.y, right.w, right.h, u / 3, 0x1A1B20, 255);
    let inner = Rect::new(right.x + u / 2, right.y + u / 3, right.w - u, right.h - 2 * (u / 3));
    let mut ls: Vec<(String, u32, i32)> = Vec::new();
    let small = fs * 85 / 100;
    if !a.out.is_empty() {
        let c = if a.err { RED } else { GREEN };
        for o in &a.out {
            for w in wrap(o, fs, inner.w) {
                ls.push((w, c, fs));
            }
        }
        ls.push((String::new(), TEXT, fs));
    }
    match a.mode {
        Mode::List => {
            if a.sel == 0 {
                for w in wrap("Scrivi cosa vuoi fare con parole semplici e premi Invio. Per esempio:", fs, inner.w) {
                    ls.push((w, MUTED, fs));
                }
                for e in nl::EXAMPLES.iter().step_by(3) {
                    ls.push((format!("· {e}"), 0xC4C8D2, small));
                }
            } else if let Some(&p) = entries(a).get(a.sel - 1) {
                let pr = &PROCS[p];
                ls.push((pr.name.into(), TEXT, fs));
                for w in wrap(pr.desc, fs, inner.w) {
                    ls.push((w, MUTED, fs));
                }
                ls.push((String::new(), TEXT, fs));
                ls.push(("Domande:".into(), DIM, small));
                for q in pr.asks {
                    ls.push((format!("· {}", q.label), 0xC4C8D2, small));
                }
            }
        }
        Mode::Nl => {
            if a.out.is_empty() {
                for w in wrap("Comandi di evento (dice, chiede, se … altrimenti …, dai, togli, accendi, porta il giocatore, combatti, aspetta, suona la musica, fine del gioco) e modifiche del progetto (crea, nuova mappa, metti un png/una porta/un forziere, quando entro in …, lo stile del gioco è …).", fs, inner.w) {
                    ls.push((w, MUTED, fs));
                }
                if !a.ctx.event.is_empty() {
                    ls.push((String::new(), TEXT, fs));
                    ls.push((format!("I comandi vanno nell'evento «{}».", a.ctx.event), ACCENT, fs));
                }
            }
        }
        Mode::Wiz => {
            ls.push(("ANTEPRIMA".into(), DIM, small));
            match &a.preview {
                Some(Ok(b)) => {
                    for w in wrap(&b.say, fs, inner.w) {
                        ls.push((w, TEXT, fs));
                    }
                    ls.push((String::new(), TEXT, fs));
                    for l in b.text.lines().filter(|l| !l.trim_start().starts_with('|')).take(40) {
                        ls.push((l.to_string(), 0x9AA3B8, small));
                    }
                }
                Some(Err(e)) => ls.push((e.clone(), RED, fs)),
                None => {}
            }
        }
    }
    let lh = fs * 3 / 2;
    let mut y = inner.y;
    for (t, c, f) in ls {
        if y + lh > inner.y + inner.h {
            break;
        }
        line(s, Rect::new(inner.x, y, inner.w, lh), f, &t, c);
        y += if f < fs { lh * 9 / 10 } else { lh };
    }
    // Piede: tasti.
    let hint = match a.mode {
        Mode::List => "Scrivi|per cercare · ↑↓|scegli · Invio|apri · Esc|chiudi · Ctrl+L|scrivi in italiano · Ctrl+Z|annulla",
        Mode::Nl => "Invio|esegue · Esc|chiudi · Ctrl+G|elenco · Ctrl+Z|annulla l'ultima modifica",
        Mode::Wiz => match a.wiz.as_ref().and_then(|w| w.ask()).map(|x| x.q) {
            Some(Q::List(_)) => "Tab|aggiunge la scelta · Invio|conferma · Esc|indietro",
            Some(Q::Choice(_) | Q::YesNo) => "↑↓|scegli · Invio|conferma · Esc|indietro",
            _ => "Invio|va bene così · Esc|indietro",
        },
    };
    hints(s, g.foot, fs * 9 / 10, u, hint);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::parse;

    fn ed() -> Editor {
        Editor::new(parse(include_str!("../games/faro.hgame")).unwrap())
    }

    fn typ(e: &mut Editor, s: &str) {
        for c in s.chars() {
            e.key(EdKey::Char(c));
        }
    }

    #[test]
    fn natural_line_and_undo() {
        let mut e = ed();
        let n = e.proj.enemies.len();
        e.key(EdKey::Ctrl('l'));
        assert!(e.assist.open && e.assist.mode == Mode::Nl);
        typ(&mut e, "crea un nemico drago con 80 pv");
        e.key(EdKey::Enter);
        assert!(!e.assist.err, "{:?}", e.assist.out);
        assert_eq!(e.proj.enemies.len(), n + 1);
        typ(&mut e, "boh boh");
        e.key(EdKey::Enter);
        assert!(e.assist.err && e.assist.out[0].contains("Prova"));
        e.key(EdKey::Ctrl('z'));
        assert_eq!(e.proj.enemies.len(), n);
        e.key(EdKey::Esc);
        assert!(!e.assist.open);
    }

    #[test]
    fn wizard_from_list_uses_cursor() {
        let mut e = ed();
        let mi = find(&e.proj.maps, "villaggio").unwrap();
        e.open_map(mi);
        e.set_tab(Tab::Mappa);
        e.cur = (4, 4);
        e.key(EdKey::Ctrl('g'));
        typ(&mut e, "forz");
        assert_eq!(e.assist.sel, 1);
        e.key(EdKey::Enter);
        assert_eq!(e.assist.mode, Mode::Wiz);
        e.key(EdKey::Enter); // mappa: villaggio
        assert_eq!(e.assist.input.text(), "4 4");
        e.key(EdKey::Enter); // cella
        e.key(EdKey::Enter); // oggetto
        typ(&mut e, "3");
        e.key(EdKey::Enter);
        assert!(!e.assist.open, "{:?}", e.assist.out);
        let m = e.proj.map("villaggio").unwrap();
        assert!(matches!(&m.things[m.thing_at(4, 4).unwrap()].kind, ThingKind::Chest { n: 3, .. }));
        e.key(EdKey::Ctrl('z'));
        assert!(e.proj.map("villaggio").unwrap().thing_at(4, 4).is_none());
        // La riga «Fai: ...» esegue la frase.
        e.key(EdKey::Char('\0'));
        typ(&mut e, "metti un cartello che dice 'Ciao'");
        assert_eq!(e.assist.sel, 0);
        e.key(EdKey::Enter);
        assert!(e.proj.map("villaggio").unwrap().thing_at(4, 4).is_some(), "{:?}", e.assist.out);
    }

    #[test]
    fn draws_every_mode() {
        let mut e = ed();
        let mut px = alloc::vec![0u32; 800 * 480];
        for (k, s) in [(EdKey::Ctrl('g'), ""), (EdKey::Ctrl('l'), "dai"), (EdKey::Ctrl('g'), "png")] {
            e.key(k);
            typ(&mut e, s);
            if s == "png" {
                e.key(EdKey::Enter);
            }
            let mut sf = crate::art::Px { px: &mut px, w: 800, h: 480 };
            crate::ui::draw(&mut sf, &e, 800, 480);
            e.key(EdKey::Esc);
            e.key(EdKey::Esc);
        }
    }
}
