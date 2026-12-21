//! Schermate del Costruttore (docs/costruttore.md §12): righe `screen` del `.hbase` disegnate come elementi.
//! Ogni elemento è una frase separata da tab: `tile Etichetta|sum(Campo) where …`, `chart Vista|Campo`,
//! `list Vista`, `board Vista`, `calendar Vista`, `thread Tabella of Collegamento`, `script Tabella.Campo by Campo`,
//! `editor Tabella.Campo`, `form Tabella`, `button Etichetta|…`, `input Campo`. Quel che non si sa disegnare si salta.
use super::*;
use crate::draw::{label, rect, user};
use haiku_testo::draw::{ACCENT, PICK, SEP, SOFT, TEXT, TEXT2, TEXT3, WINDOW};

impl Gestionale {
    /// Tabella e sorgente di una vista, cercata per nome in tutto l'archivio.
    fn find_view(&self, name: &str) -> Option<(usize, String)> {
        self.base.tables.iter().enumerate().find_map(|(t, tb)| tb.views.iter().find(|v| v.0 == name).map(|v| (t, v.1.clone())))
    }

    fn num(&self, t: usize, rows: &[usize], field: &str) -> f64 {
        let Some(f) = self.base.tables[t].field(field) else { return rows.len() as f64 };
        rows.iter().filter_map(|&r| match self.base.value(t, r, f) { Some(Val::Num(n)) => Some(n), _ => None }).sum()
    }

    /// Righe (in ordine) di una vista o di una tabella intera.
    fn rows_of(&self, t: usize, src: &str) -> Vec<(String, Vec<usize>)> {
        self.base.view(t, src).1
    }

    pub(crate) fn screen_view(&mut self, o: &mut Vec<u8>, r: [i32; 4], fs: i32, k: usize) {
        let (name, src) = self.base.screens[k].clone();
        let (x0, aw) = (r[0] + 24, r[2] - 48);
        user(o, x0, 16, aw, fs + 8, TEXT, 1, &name);
        label(o, x0, 16 + fs * 2 + 10, aw, fs - 1, TEXT3, 0, "Schermata");
        let mut y = 16 + fs * 4 + 14;
        let els: Vec<&str> = src.split('\n').flat_map(|l| l.split('\t')).filter(|e| !e.trim().is_empty()).collect();
        // Le tessere stanno in fila.
        let tiles: Vec<&str> = els.iter().filter(|e| e.starts_with("tile ")).copied().collect();
        if !tiles.is_empty() {
            let tw = (aw - 12 * (tiles.len() as i32 - 1)) / tiles.len() as i32;
            for (i, e) in tiles.iter().enumerate() {
                let (lab, expr) = e[5..].split_once('|').unwrap_or((&e[5..], ""));
                let (calc, cond) = expr.split_once(" where ").unwrap_or((expr, ""));
                let field = calc.trim().trim_start_matches("sum(").trim_end_matches(')');
                let n = match self.base.tables.iter().position(|tb| tb.field(field).is_some()) {
                    Some(t) => {
                        let rows: Vec<usize> = self.rows_of(t, &format!("where: {cond}")).into_iter().flat_map(|g| g.1).collect();
                        self.num(t, &rows, field)
                    }
                    None => 0.0,
                };
                let x = x0 + i as i32 * (tw + 12);
                rect(o, [x - 1, y - 1, tw + 2, fs * 5 + 2], 12, SEP);
                rect(o, [x, y, tw, fs * 5], 11, WINDOW);
                user(o, x + 14, y + 10, tw - 28, fs - 1, TEXT2, 0, lab);
                label(o, x + 14, y + fs * 2 + 4, tw - 28, fs * 2, TEXT, 0, &numero(n));
            }
            y += fs * 5 + 16;
        }
        for e in els.iter().filter(|e| !e.starts_with("tile ")) {
            let (verb, rest) = e.split_once(' ').unwrap_or((e, ""));
            if y > r[3] - fs * 3 {
                break;
            }
            y = match verb {
                "chart" | "list" | "board" | "calendar" => self.el_list(o, x0, y, aw, fs, verb == "chart", rest),
                "thread" => self.el_thread(o, x0, y, aw, r[3], fs, rest),
                "script" | "editor" => self.el_text(o, x0, y, aw, r[3], fs, verb == "script", rest),
                "button" => {
                    let l = rest.split('|').next().unwrap_or(rest);
                    let w = l.chars().count() as i32 * fs * 3 / 5 + 32;
                    rect(o, [x0, y, w, fs * 2 + 4], 14, ACCENT);
                    user(o, x0 + 16, y + (fs * 2 + 4 - fs * 5 / 4) / 2, w - 20, fs, WINDOW, 1, l);
                    y + fs * 2 + 16
                }
                "input" | "form" | "side" => {
                    rect(o, [x0 - 1, y - 1, aw + 2, fs * 2 + 10], 16, SEP);
                    rect(o, [x0, y, aw, fs * 2 + 8], 15, WINDOW);
                    label(o, x0 + 16, y + (fs * 2 + 8 - fs * 5 / 4) / 2, aw, fs, TEXT3, 0, if verb == "input" { "Scrivi…" } else { "Scheda: tocca una riga per aprirla" });
                    y + fs * 2 + 20
                }
                _ => y,
            };
        }
    }

    /// Elenco (o grafico a barre) di una vista con nome: `Vista|Campo` somma il campo per gruppo.
    #[allow(clippy::too_many_arguments)]
    fn el_list(&mut self, o: &mut Vec<u8>, x: i32, y: i32, w: i32, fs: i32, bars: bool, rest: &str) -> i32 {
        let (name, field) = rest.split_once('|').unwrap_or((rest, ""));
        let Some((t, src)) = self.find_view(name.trim()) else { return y };
        let groups = self.rows_of(t, &src);
        let mut yy = y;
        user(o, x, yy, w, fs - 2, ACCENT, 1, &name.to_uppercase());
        yy += fs * 2;
        let field = if field.is_empty() { src.split("sum(").nth(1).and_then(|s| s.split(')').next()).unwrap_or("") } else { field };
        if bars {
            let vals: Vec<(String, f64)> = groups.iter().map(|g| (g.0.clone(), self.num(t, &g.1, field))).collect();
            let max = vals.iter().map(|v| v.1).fold(1.0, f64::max);
            for (g, v) in vals.iter().take(8) {
                user(o, x, yy, w / 4, fs - 1, TEXT, 0, g);
                rect(o, [x + w / 4, yy + 2, ((w * 3 / 5) as f64 * v / max) as i32 + 4, fs], 5, ACCENT);
                label(o, x, yy, w, fs - 1, TEXT2, 2 | 4, &numero(*v));
                yy += fs * 2;
            }
            return yy + 10;
        }
        for (g, rows) in &groups {
            if !g.is_empty() && groups.len() > 1 {
                user(o, x, yy, w, fs - 1, TEXT3, 1, g);
                yy += fs * 2;
            }
            for &ri in rows.iter().take(6) {
                rect(o, [x, yy, w, fs * 2 + 4], 10, SOFT);
                // Una riga che si chiama col numero (fatture) dice anche a chi è collegata.
                let tb = &self.base.tables[t];
                let mut name = String::from(tb.title(ri));
                if tb.fields[0].kind == Kind::Serial {
                    if let Some(l) = tb.fields.iter().position(|f| matches!(f.kind, Kind::Link(_))) {
                        name = format!("N. {name} · {}", self.base.value(t, ri, l).map(|v| show(&v)).unwrap_or_default());
                    }
                }
                user(o, x + 14, yy + (fs * 2 + 4 - fs * 5 / 4) / 2, w / 2, fs, TEXT, 1, &name);
                let n = self.num(t, &[ri], field);
                if !field.is_empty() {
                    label(o, x, yy + (fs * 2 + 4 - fs * 5 / 4) / 2, w - 14, fs, TEXT, 2 | 4, &numero(n));
                }
                self.hits.push(([x, yy, w, fs * 2 + 4], Hit::Go(t, ri)));
                yy += fs * 2 + 10;
            }
        }
        yy + 6
    }

    /// Filo di messaggi: `Messaggi of Conversazione`, la prima conversazione; a destra i miei (senza «Da»).
    #[allow(clippy::too_many_arguments)]
    fn el_thread(&mut self, o: &mut Vec<u8>, x: i32, y: i32, w: i32, bottom: i32, fs: i32, rest: &str) -> i32 {
        let (tn, of) = rest.split_once(" of ").unwrap_or((rest, ""));
        let Some(t) = self.base.table(tn) else { return y };
        let tb = &self.base.tables[t];
        // Solo la prima conversazione (il primo valore del collegamento), col suo nome in cima.
        let of = tb.field(of.trim());
        let first = of.and_then(|f| tb.rows.first().map(|r| r.cells[f].clone()));
        let mut y = y;
        if let (Some(f), Some(_)) = (of, &first) {
            user(o, x, y, w, fs - 2, ACCENT, 1, &self.base.value(t, 0, f).map(|v| show(&v)).unwrap_or_default().to_uppercase());
            y += fs * 2;
        }
        let text = tb.fields.iter().position(|f| f.kind == Kind::Long).unwrap_or(0);
        let from = tb.field("Da");
        let mut yy = y;
        for ri in 0..tb.rows.len() {
            if yy > bottom - fs * 6 {
                break;
            }
            if of.zip(first.as_ref()).is_some_and(|(f, v)| tb.rows[ri].cells[f] != *v) {
                continue;
            }
            let s = &tb.rows[ri].cells[text];
            let me = from.is_none_or(|f| tb.rows[ri].cells[f].is_empty());
            let bw = (s.chars().count() as i32 * fs * 3 / 5 + 32).min(w * 2 / 3);
            let bx = if me { x + w - bw } else { x };
            rect(o, [bx, yy, bw, fs * 2 + 8], 14, if me { ACCENT } else { SOFT });
            user(o, bx + 14, yy + (fs * 2 + 8 - fs * 5 / 4) / 2, bw - 24, fs, if me { WINDOW } else { TEXT }, 0, s);
            yy += fs * 2 + 16;
        }
        yy + 4
    }

    /// Copione (`script`: intestazioni, nomi al centro, battute) o pagina (`editor`: `#` titoli) dal testo lungo.
    #[allow(clippy::too_many_arguments)]
    fn el_text(&mut self, o: &mut Vec<u8>, x: i32, y: i32, w: i32, bottom: i32, fs: i32, script: bool, rest: &str) -> i32 {
        let path = rest.split(' ').next().unwrap_or(rest);
        let (tn, fname) = path.split_once('.').unwrap_or((path, ""));
        let Some(t) = self.base.table(tn) else { return y };
        let tb = &self.base.tables[t];
        let Some(f) = tb.field(fname) else { return y };
        let pw = w.min(fs * 40);
        let px = x + (w - pw) / 2;
        rect(o, [px - 1, y - 1, pw + 2, bottom - y - 10], 4, SEP);
        rect(o, [px, y, pw, bottom - y - 12], 3, WINDOW);
        let (ix, iw) = (px + fs * 3, pw - fs * 6);
        let mut yy = y + fs * 2;
        let center = |o: &mut Vec<u8>, yy: i32, s: &str, c: u8, st: u8| {
            let tw = s.chars().count() as i32 * fs * 3 / 5;
            user(o, ix + (iw - tw).max(0) / 2, yy, iw, fs, c, st, s);
        };
        let mut order: Vec<usize> = (0..tb.rows.len()).collect();
        if let Some(n) = rest.split(" by ").nth(1).and_then(|n| tb.field(n)) {
            order.sort_by_key(|&r| tb.rows[r].cells[n].parse::<u32>().unwrap_or(u32::MAX));
        }
        for ri in if script { order } else { order.into_iter().take(1).collect() } {
            if script {
                user(o, ix, yy, iw, fs, TEXT, 1, &tb.title(ri).to_uppercase());
                yy += fs * 2;
            }
            for l in tb.rows[ri].cells[f].lines() {
                if yy > bottom - fs * 4 {
                    return bottom;
                }
                let s: String = l.chars().take(120).collect();
                match () {
                    _ if s.is_empty() => {}
                    _ if !script && s.starts_with('#') => user(o, ix, yy, iw, fs + 6, TEXT, 1, s.trim_start_matches('#').trim()),
                    _ if script && s.chars().any(char::is_alphabetic) && s == s.to_uppercase() => center(o, yy, &s, TEXT, 1),
                    _ if script && s.starts_with('(') => center(o, yy, &s, TEXT2, 0),
                    _ => user(o, ix, yy, iw, fs, TEXT, 0, &s),
                }
                yy += if s.is_empty() { fs } else { fs * 3 / 2 + 4 };
            }
            yy += fs;
        }
        let _ = PICK;
        yy
    }
}
