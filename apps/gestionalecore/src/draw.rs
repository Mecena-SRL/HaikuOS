//! Disegno a comandi (formato di `desk/src/apps/iso.rs`) e dichiarazione del ☰.
use super::*;
use officina::quanti;
use haiku_testo::draw::{vuoto, S_CERCA, item, label as lab, line as lin, menu, put_str, rect as rct, aspetto, button, campo, domanda, scelta, scorre, scorsa, segno, verb, S_SPUNTA, S_COMANDI, S_ELENCO, S_FINESTRA, S_PIU, S_TABELLA, ACCENT, FIELD, PICK, SEP, SIDEBAR, SOFT, TEXT, TEXT2, TEXT3, WINDOW};

const SEAL: u8 = 20;

// Le coordinate negative si fermano a 0: quel che esce in alto si taglia qui.
pub(crate) fn rect(o: &mut Vec<u8>, mut r: [i32; 4], rad: u8, c: u8) {
    if r[1] < 0 {
        r[3] += r[1];
        r[1] = 0;
    }
    rct(o, r, rad, c);
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn label(o: &mut Vec<u8>, x: i32, y: i32, w: i32, fs: i32, c: u8, st: u8, s: &str) {
    if y >= 0 && !s.is_empty() {
        // Testo dell'utente: non tradotto (bit 2) e tagliato coi puntini (bit 3).
        lab(o, x, y, w, fs as u8, c, st | 8, s);
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn user(o: &mut Vec<u8>, x: i32, y: i32, w: i32, fs: i32, c: u8, st: u8, s: &str) {
    label(o, x, y, w, fs, c, st | 4 | 8, s);
}

/// Una scelta fra tante, col suo numero a destra.
fn pulsante(o: &mut Vec<u8>, b: [i32; 4], n: &str, k: usize) {
    button(o, b, false, n);
    if k < 10 {
        label(o, b[0] + 12, b[1] + (b[3] - 14) / 2, b[2] - 24, 11, TEXT3, 2 | 4, &format!("{}", (k + 1) % 10));
    }
}

impl Gestionale {
    pub fn paint(&mut self, o: &mut Vec<u8>) {
        o.clear();
        self.hits.clear();
        let (w, h, fs) = (self.m.w, self.m.h, self.m.fs.max(8));
        self.panel_x = i32::MAX;
        rect(o, [0, 0, w, h], 0, WINDOW);
        if self.officina {
            self.paint_officina(o, h, fs);
        } else if self.narrow() {
            if self.page && self.sel.is_some() {
                self.card(o, [0, 0, w, h], fs, true);
            } else {
                self.list(o, [0, 0, w, h], fs);
            }
        } else {
            let side = self.posti.larghi(&self.m)[0];
            if side > 0 {
                self.side(o, [0, 0, side, h]);
            }
            let panel = if w - side >= 600 && self.sel.is_some() { 280 } else { 0 };
            self.main(o, [side, 0, w - side - panel, h], fs);
            // La scheda sopra la griglia che esce a destra (e i clic sul suo fondo non vanno sotto).
            if panel > 0 {
                self.panel_x = w - panel;
                rect(o, [w - panel, 0, panel, h], 0, WINDOW);
                self.hits.push(([w - panel, 0, panel, h], Hit::Head(self.col)));
                let r = aspetto(o, [w - panel, 0, panel, h]);
                self.card(o, r, fs, false);
            }
        }
        if let Some((_, col)) = self.posti.sopra(&self.m).filter(|_| !self.officina) {
            self.posti.velo(o, &self.m);
            self.hits.clear();
            self.side(o, col);
        }
        if self.ask.is_some() {
            self.ask_card(o, fs);
        }
    }

    fn side(&mut self, o: &mut Vec<u8>, col: [i32; 4]) {
        let n = self.hits.len();
        let mut l = self.posti.barra(o, col, &self.m);
        let r = l.occhiello_piu("Tabelle");
        self.hits.push((r, Hit::NewTable));
        for (i, tb) in self.base.tables.iter().enumerate() {
            let on = i == self.t && self.screen.is_none();
            let r = l.voce(o, (S_TABELLA, 0), &tb.name, &format!("{}", tb.rows.len()), 2 | (on && self.view.is_none()) as u8);
            self.hits.push((r, if on { Hit::View(None) } else { Hit::Table(i) }));
            if on {
                l.dx = 16;
                for (k, v) in tb.views.iter().enumerate() {
                    let r = l.voce(o, (S_ELENCO, 0), &v.0, "", 2 | (self.view == Some(k)) as u8);
                    self.hits.push((r, Hit::View(Some(k))));
                }
                let r = l.voce(o, (S_PIU, 0), "Nuova vista", "", 0);
                self.hits.push((r, Hit::NewView));
                l.dx = 0;
            }
        }
        if !self.base.screens.is_empty() {
            l.occhiello("Schermate");
            for (k, s) in self.base.screens.iter().enumerate() {
                let r = l.voce(o, (S_FINESTRA, 0), &s.0, "", 2 | (self.screen == Some(k)) as u8);
                self.hits.push((r, Hit::Screen(k)));
            }
        }
        if !self.base.rules.is_empty() {
            l.occhiello("Regole");
            for (k, s) in self.base.rules.iter().enumerate() {
                let r = l.voce(o, (S_COMANDI, 0), &s.0, "", 2);
                self.hits.push((r, Hit::Rule(k)));
            }
        }
        self.posti.fine(o, l, &mut self.hits[n..]);
    }

    /// Titolo della tabella e della vista.
    fn title(&self, o: &mut Vec<u8>, x: i32, y: i32, w: i32, fs: i32) {
        let tb = &self.base.tables[self.t];
        user(o, x, y, w, fs + 8, TEXT, 1, &tb.name);
        let v = self.view.and_then(|v| tb.views.get(v)).map_or("Tutte le righe", |v| v.0.as_str());
        user(o, x, y + fs * 2 + 10, w, fs - 1, TEXT3, 0, v);
    }

    fn main(&mut self, o: &mut Vec<u8>, r: [i32; 4], fs: i32) {
        if let Some(k) = self.screen.filter(|&k| k < self.base.screens.len()) {
            return self.screen_view(o, r, fs, k);
        }
        let x0 = r[0] + 24;
        let aw = r[2] - 48;
        self.title(o, x0, 16, aw, fs);
        let top = 16 + fs * 4 + 14;
        if self.board() {
            return self.board_view(o, [x0, top, aw, r[3] - top], fs);
        }
        if self.chart() {
            return self.chart_view(o, [x0, top, aw, r[3] - top], fs);
        }
        if let Some(f) = self.calendar() {
            return self.calendar_view(o, [x0, top, aw, r[3] - top - 12], fs, f);
        }
        let (rh, rows) = (fs * 2 + 6, self.rows());
        let (bottom, alta) = (r[3] - rh * 2, (rows.len() as i32 + 1) * rh);
        let scelta = rows.iter().position(|&r| Some(r) == self.sel).map_or(0, |p| p as i32 * rh);
        self.in_vista(scelta, rh, bottom - top - rh, alta);
        let tb = &self.base.tables[self.t];
        let add = fs * 3;
        // Se non c'è posto (scheda aperta) le ultime colonne restano nella scheda.
        let mut cols = self.cols();
        cols.truncate(((aw - add) / (fs * 7)).max(2) as usize);
        // Larghezze: il nome più largo, gli altri uguali; se non entrano si stringono.
        let want: Vec<i32> = cols.iter().map(|&f| if f == 0 { fs * 13 } else { fs * 9 }).collect();
        let total: i32 = want.iter().sum();
        let avail = aw - add;
        // Se non entrano si stringono fino a un minimo (così ogni campo resta raggiungibile).
        let ws: Vec<i32> = want.iter().map(|&x| if total > avail { (x * avail / total).max(fs * 6) } else { x }).collect();
        let gw = ws.iter().sum::<i32>() + add;
        // Intestazione: nome del campo e il suo tipo.
        rect(o, [x0, top, gw, rh], 8, SOFT);
        let mut x = x0;
        for (k, &f) in cols.iter().enumerate() {
            let fd = &tb.fields[f];
            let num = matches!(fd.kind, Kind::Num | Kind::Money | Kind::Serial | Kind::Formula(_) | Kind::Rollup(_));
            let kind = match fd.kind {
                Kind::Text => "",
                Kind::Num => "123",
                Kind::Date => "data",
                Kind::Bool => "sì/no",
                Kind::Choice(_) => "scelta",
                Kind::Link(_) => "→",
                Kind::Formula(_) => "=",
                Kind::Rollup(_) => "Σ",
                Kind::Serial => "N.",
                Kind::Long => "¶",
                Kind::Money => "€",
                Kind::File => "file",
            };
            let st = (self.col == f) as u8;
            let hint = !kind.is_empty() && !num && ws[k] >= fs * 9;
            let name = match self.order {
                Some((g, desc)) if g == f => format!("{} {}", fd.name, if desc { "↓" } else { "↑" }),
                _ => fd.name.clone(),
            };
            user(o, x + 10, top + (rh - fs * 5 / 4) / 2, ws[k] - 20 - if hint { fs * 3 } else { 0 }, fs - 1, TEXT2, st | if num { 2 } else { 0 }, &name);
            if hint {
                label(o, x + 10, top + (rh - fs * 5 / 4) / 2, ws[k] - 20, fs - 3, TEXT3, 2 | 4, kind);
            }
            self.hits.push(([x, top, ws[k], rh], Hit::Head(f)));
            x += ws[k];
        }
        label(o, x, top + (rh - fs * 5 / 4) / 2, add, fs + 2, ACCENT, 4, " +");
        self.hits.push(([x, top, add, rh], Hit::NewField));
        // Righe.
        let many = if self.anchor.is_some() { Some(self.chosen()) } else { None };
        let zona = [x0, top + rh, gw, bottom - top - rh];
        let n = self.hits.len();
        scorre(o, zona, self.scroll);
        let mut y = zona[1];
        for &ri in &rows {
            if y + rh > zona[1] + self.scroll && y < bottom + self.scroll {
                let on = self.sel == Some(ri);
                if on {
                    rect(o, [x0, y, gw, rh], 0, PICK);
                }
                let mut x = x0;
                for (k, &f) in cols.iter().enumerate() {
                    if many.as_ref().is_some_and(|m| m.0.contains(&ri) && m.1.contains(&f)) {
                        rect(o, [x, y, ws[k], rh], 0, PICK);
                    }
                    self.cell(o, [x, y, ws[k], rh], fs, ri, f, on && self.col == f);
                    self.hits.push(([x, y, ws[k], rh], Hit::Cell(ri, f)));
                    x += ws[k];
                }
                rect(o, [x0, y + rh - 1, gw, 1], 0, SEP);
            }
            y += rh;
        }
        label(o, x0 + 10, y + (rh - fs * 5 / 4) / 2, gw, fs, ACCENT, 0, "+ Nuova riga");
        self.hits.push(([x0, y, gw, rh], Hit::NewRow));
        scorsa(o, zona, self.scroll, alta, &mut self.hits[n..]);
        // Totali dei campi a numero, sotto la loro colonna.
        let y = (y + rh).min(bottom) + 6;
        rect(o, [x0, y, gw, rh], 8, SOFT);
        let n = rows.len();
        user(o, x0 + 10, y + (rh - fs * 5 / 4) / 2, ws[0] - 20, fs - 1, TEXT2, 0, &format!("Totali · {n} {}", if n == 1 { "riga" } else { "righe" }));
        let mut x = x0;
        for (k, &f) in cols.iter().enumerate() {
            if k > 0 && matches!(tb.fields[f].kind, Kind::Num | Kind::Money | Kind::Formula(_) | Kind::Rollup(_)) {
                let s: f64 = rows.iter().filter_map(|&ri| match self.base.value(self.t, ri, f) {
                    Some(Val::Num(v)) => Some(v),
                    _ => None,
                }).sum();
                let s = if self.base.is_money(self.t, f) { euro(s) } else { numero(s) };
                user(o, x + 10, y + (rh - fs * 5 / 4) / 2, ws[k] - 20, fs, TEXT, 1 | 2, &s);
            }
            x += ws[k];
        }
        if rows.is_empty() {
            let z = [x0, top + rh * 2, gw, r[1] + r[3] - top - rh * 2];
            if self.find.is_empty() {
                let b = vuoto(o, &self.m, z, S_TABELLA, "Nessuna riga", "Ogni riga è una cosa sola: un cliente, un libro, una spesa.", "Nuova riga");
                self.hits.push((b, Hit::NewRow));
            } else {
                vuoto(o, &self.m, z, S_CERCA, "Nessun risultato", "Prova con un'altra parola.", "");
            }
        }
    }

    /// Una cella: il valore come si mostra, o il campo aperto.
    fn cell(&self, o: &mut Vec<u8>, r: [i32; 4], fs: i32, ri: usize, f: usize, on: bool) {
        let ty = r[1] + (r[3] - fs * 5 / 4) / 2;
        if on {
            rect(o, r, 4, ACCENT);
            rect(o, [r[0] + 2, r[1] + 2, r[2] - 4, r[3] - 4], 3, if self.edit.is_some() { FIELD } else { WINDOW });
            if let Some(s) = &self.edit {
                lin(o, r[0] + 10, ty, fs as u8, TEXT, 0, s.chars().count() as u16, s);
                return;
            }
        }
        let fd = &self.base.tables[self.t].fields[f];
        let v = self.base.value(self.t, ri, f);
        match (&fd.kind, v) {
            (Kind::Bool, Some(Val::Bool(b))) => {
                let s = fs + 2;
                let (bx, by) = (r[0] + 10, r[1] + (r[3] - s) / 2);
                rect(o, [bx, by, s, s], 4, if b { ACCENT } else { SEP });
                if !b {
                    rect(o, [bx + 2, by + 2, s - 4, s - 4], 3, WINDOW);
                }
            }
            (Kind::Choice(_), Some(v)) => {
                let s = show(&v);
                let tw = (s.chars().count() as i32 * fs * 3 / 5 + 18).min(r[2] - 16);
                rect(o, [r[0] + 8, ty - 2, tw, fs * 5 / 4 + 4], 8, PICK);
                user(o, r[0] + 16, ty, tw - 14, fs - 1, ACCENT, 1, &s);
            }
            (Kind::Num | Kind::Money | Kind::Serial | Kind::Formula(_) | Kind::Rollup(_), Some(_)) => user(o, r[0] + 10, ty, r[2] - 20, fs, TEXT, 2 * !self.in_card as u8, &self.text(self.t, ri, f)),
            (Kind::Link(_) | Kind::File, Some(v)) => user(o, r[0] + 10, ty, r[2] - 20, fs, ACCENT, 0, &show(&v)),
            (Kind::Long, Some(v)) => user(o, r[0] + 10, ty, r[2] - 20, fs, TEXT2, 0, show(&v).lines().next().unwrap_or("")),
            (_, Some(v)) => user(o, r[0] + 10, ty, r[2] - 20, fs, TEXT, (f == 0) as u8, &show(&v)),
            _ => {}
        }
    }

    /// Lavagna: una colonna per valore del gruppo, una carta per riga.
    fn board_view(&mut self, o: &mut Vec<u8>, r: [i32; 4], fs: i32) {
        let (v, g) = self.groups();
        let cols = self.cols();
        let cw = (fs * 16).min((r[2] - 12 * (g.len() as i32 - 1).max(0)) / g.len().max(1) as i32);
        let mut x = r[0];
        for (name, rows) in &g {
            rect(o, [x, r[1], cw, r[3] - 16], 12, SIDEBAR);
            let head = if name.is_empty() { "Senza valore" } else { name.as_str() };
            user(o, x + 12, r[1] + 12, cw - 50, fs, TEXT, 1, head);
            label(o, x + 12, r[1] + 12, cw - 24, fs - 1, TEXT3, 2 | 4, &format!("{}", rows.len()));
            let mut y = r[1] + fs * 2 + 18;
            for &ri in rows {
                let lines = cols.iter().filter(|&&f| f != 0 && self.base.tables[self.t].fields[f].name != v.group).count().min(3) as i32;
                let ch = fs * 2 + 12 + lines * (fs + 8);
                if y + ch > r[1] + r[3] - 16 {
                    break;
                }
                let on = self.sel == Some(ri);
                rect(o, [x + 8, y, cw - 16, ch], 10, if on { ACCENT } else { SEP });
                rect(o, [x + 9, y + 1, cw - 18, ch - 2], 9, WINDOW);
                user(o, x + 20, y + 10, cw - 40, fs, TEXT, 1, self.base.tables[self.t].title(ri));
                let mut ly = y + fs * 2 + 6;
                for &f in cols.iter().filter(|&&f| f != 0 && self.base.tables[self.t].fields[f].name != v.group).take(3) {
                    let val = self.text(self.t, ri, f);
                    if !val.is_empty() {
                        let s = format!("{}: {val}", self.base.tables[self.t].fields[f].name);
                        user(o, x + 20, ly, cw - 40, fs - 1, TEXT2, 0, &s);
                    }
                    ly += fs + 8;
                }
                self.hits.push(([x + 8, y, cw - 16, ch], Hit::Cell(ri, 0)));
                y += ch + 8;
            }
            x += cw + 12;
        }
    }

    /// Grafico: una barra per gruppo, lunga quanto il totale (o il numero di righe).
    fn chart_view(&mut self, o: &mut Vec<u8>, r: [i32; 4], fs: i32) {
        let (v, g) = self.groups();
        let bars = v.chart(&self.base.cells(self.t), &g);
        let what = v.calc.first().map_or(String::from("Righe"), |c| format!("{} di {}", if c.0 == "sum" { "Somma" } else { c.0.as_str() }, c.1));
        user(o, r[0], r[1], r[2], fs - 1, TEXT2, 0, &what);
        let max = bars.iter().map(|b| b.1).fold(0.0f64, f64::max).max(1.0);
        let (lw, vw) = ((r[2] / 4).min(fs * 12), fs * 7);
        let bw = r[2] - lw - vw - 20;
        let rh = fs * 2 + 10;
        let mut y = r[1] + fs * 2 + 8;
        for (k, (n, val)) in bars.iter().enumerate() {
            if y + rh > r[1] + r[3] {
                break;
            }
            user(o, r[0], y + (rh - fs * 5 / 4) / 2, lw - 10, fs, TEXT, 0, if n.is_empty() { "Senza valore" } else { n });
            rect(o, [r[0] + lw, y + 4, bw, rh - 8], 6, SOFT);
            let len = ((val / max) * bw as f64) as i32;
            rect(o, [r[0] + lw, y + 4, len.max(4), rh - 8], 6, ACCENT);
            let money = v.calc.first().is_some_and(|c| c.0 != "count" && self.base.tables[self.t].field(&c.1).is_some_and(|f| self.base.is_money(self.t, f)));
            user(o, r[0] + lw + bw + 10, y + (rh - fs * 5 / 4) / 2, vw, fs, TEXT, 1 | 2, &if money { euro(*val) } else { numero(*val) });
            if let Some(&first) = g[k].1.first() {
                self.hits.push(([r[0], y, r[2], rh], Hit::Cell(first, 0)));
            }
            y += rh + 4;
        }
        if bars.is_empty() {
            vuoto(o, &self.m, r, S_TABELLA, "Nessuna riga in questa vista", "", "");
        }
    }

    /// Calendario: il mese in griglia, le righe nel giorno del campo `f`.
    fn calendar_view(&mut self, o: &mut Vec<u8>, r: [i32; 4], fs: i32, f: usize) {
        let today = haiku_md::props::date(&self.today).unwrap_or(20260101);
        let m = (today / 10000 * 12 + today / 100 % 100 - 1) as i32 + self.month;
        let (year, month) = (m / 12, m % 12 + 1);
        // Giorno della settimana del primo del mese, 0 = lunedì (Sakamoto).
        let y = if month < 3 { year - 1 } else { year };
        let first = (y + y / 4 - y / 100 + y / 400 + [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4][month as usize - 1] + 1 + 6) % 7;
        let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        let days = [31, 28 + leap as i32, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31][month as usize - 1];
        let hh = fs * 2 + 6;
        user(o, r[0], r[1] + 4, r[2] / 2, fs + 2, TEXT, 1, &format!("{} {year}", MESI[month as usize - 1]));
        for (k, (n, d)) in [("‹", -1), ("Oggi", 0), ("›", 1)].iter().enumerate() {
            let b = [r[0] + r[2] - fs * 12 + [0, fs * 3, fs * 9][k], r[1], [fs * 3, fs * 6, fs * 3][k] - 4, hh];
            button(o, b, false, n);
            self.hits.push((b, Hit::Month(*d)));
        }
        let top = r[1] + hh + 8;
        let cw = r[2] / 7;
        for (k, n) in ["lun", "mar", "mer", "gio", "ven", "sab", "dom"].iter().enumerate() {
            label(o, r[0] + k as i32 * cw + 8, top, cw - 8, fs - 2, TEXT3, 0, n);
        }
        let top = top + fs + 8;
        let weeks = (first + days + 6) / 7;
        let ch = (r[1] + r[3] - top) / weeks;
        let lh = fs + 8;
        let rows = self.rows();
        for d in 1..=days {
            let at = first + d - 1;
            let c = [r[0] + at % 7 * cw, top + at / 7 * ch, cw - 4, ch - 4];
            let date = (year * 10000 + month * 100 + d) as u32;
            rect(o, c, 8, if self.day == date { PICK } else { SOFT });
            label(o, c[0] + 8, c[1] + 4, c[2] - 12, fs - 1, if date == today { ACCENT } else { TEXT2 }, (date == today) as u8, &format!("{d}"));
            self.hits.push((c, Hit::Date(date)));
            let iso = format!("{year:04}-{month:02}-{d:02}");
            let here: Vec<usize> = rows.iter().copied().filter(|&ri| self.base.tables[self.t].rows[ri].cells[f] == iso).collect();
            let fit = ((c[3] - lh - 4) / lh).max(0) as usize;
            for (i, &ri) in here.iter().take(fit).enumerate() {
                let ly = c[1] + lh + 2 + i as i32 * lh;
                if i + 1 == fit && here.len() > fit {
                    label(o, c[0] + 8, ly, c[2] - 12, fs - 2, TEXT3, 0, &format!("+{}", here.len() - i));
                    break;
                }
                let on = self.sel == Some(ri);
                user(o, c[0] + 8, ly, c[2] - 12, fs - 1, ACCENT, on as u8, &self.row_name(self.t, ri));
                self.hits.push(([c[0], ly - 2, c[2], lh], Hit::Cell(ri, 0)));
            }
        }
    }

    /// Telefono: le righe in elenco.
    fn list(&mut self, o: &mut Vec<u8>, r: [i32; 4], fs: i32) {
        self.title(o, 16, 14, r[2] - 32, fs);
        let top = 14 + fs * 4 + 14;
        if self.chart() {
            return self.chart_view(o, [16, top, r[2] - 32, r[3] - top], fs);
        }
        let rh = fs * 3 + 12;
        let cols = self.cols();
        let zona = [0, top, r[2], r[3] - top];
        let (n, mut y, mut dove) = (self.hits.len(), top, 0);
        // Lavagna sul telefono: le colonne diventano gruppi uno sotto l'altro.
        let (v, g) = self.groups();
        let groups = if v.layout == haiku_md::vault::Layout::Board { g } else { alloc::vec![(String::new(), self.rows())] };
        let one = groups.len() == 1 && groups[0].0.is_empty();
        let testa = if one { 0 } else { fs * 2 + 14 };
        let alta = groups.iter().map(|g| testa + g.1.len() as i32 * rh).sum::<i32>() + rh;
        for (_, rows) in &groups {
            dove = rows.iter().position(|&r| Some(r) == self.sel).map_or(dove, |p| y - top + testa + p as i32 * rh);
            y += testa + rows.len() as i32 * rh;
        }
        self.in_vista(dove, rh, zona[3], alta);
        scorre(o, zona, self.scroll);
        y = top;
        let giu = self.scroll;
        for (name, rows) in groups {
            if !one {
                let hy = y + 6 + (fs * 2 + 4 - fs * 5 / 4) / 2;
                if y + fs * 3 > top + giu && y < r[3] + giu {
                    rect(o, [8, y + 6, r[2] - 16, fs * 2 + 4], 8, SIDEBAR);
                    user(o, 20, hy, r[2] - 80, fs, TEXT, 1, if name.is_empty() { "Senza valore" } else { &name });
                    label(o, 20, hy, r[2] - 40, fs - 1, TEXT3, 2 | 4, &format!("{}", rows.len()));
                }
                y += testa;
            }
            for ri in rows {
                if y + rh > top + giu && y < r[3] + giu {
                    let tb = &self.base.tables[self.t];
                    user(o, 16, y + 8, r[2] - 32, fs + 1, TEXT, 1, if tb.title(ri).is_empty() { "Senza nome" } else { tb.title(ri) });
                    // Calendario sul telefono: sotto il nome c'è la data.
                    let first = self.calendar().into_iter().chain(cols.iter().skip(1).copied()).map(|f| self.text(self.t, ri, f)).find(|v| !v.is_empty());
                    if let Some(v) = first {
                        user(o, 16, y + fs * 2 + 4, r[2] - 32, fs - 1, TEXT2, 0, &v);
                    }
                    rect(o, [16, y + rh - 1, r[2] - 32, 1], 0, SEP);
                    self.hits.push(([0, y, r[2], rh], Hit::Cell(ri, 0)));
                }
                y += rh;
            }
        }
        label(o, 16, y + 12, r[2], fs, ACCENT, 0, "+ Nuova riga");
        self.hits.push(([0, y, r[2], rh], Hit::NewRow));
        scorsa(o, zona, giu, alta, &mut self.hits[n..]);
    }

    /// Lo scorrimento resta dentro l'elenco (alto `alta`, se ne vede `h`); dopo un tasto la riga scelta,
    /// a `y` dall'inizio, resta in vista.
    fn in_vista(&mut self, y: i32, rh: i32, h: i32, alta: i32) {
        if core::mem::take(&mut self.segui) {
            self.scroll = self.scroll.min(y).max(y + rh - h);
        }
        self.scroll = self.scroll.clamp(0, (alta - h).max(0));
    }

    /// Scheda della riga scelta: un campo per riga, poi chi la collega.
    fn card(&mut self, o: &mut Vec<u8>, r: [i32; 4], fs: i32, page: bool) {
        let Some(ri) = self.sel.filter(|&s| s < self.base.tables[self.t].rows.len()) else { return };
        let (x, w) = if page { (r[0] + 20, r[2] - 40) } else { (r[0], r[2]) };
        let mut y = if page { 16 } else { r[1] - 6 };
        if page {
            label(o, x, y, 0, fs + 1, ACCENT, 1, "‹ Righe");
            self.hits.push(([r[0], 0, fs * 8, fs * 2 + 16], Hit::Back));
            y += fs * 2 + 6;
        } else {
            self.hits.push(([x + w - 22, r[1] - 14, 38, 36], Hit::Close));
        }
        let tb = &self.base.tables[self.t];
        user(o, x, y, w - fs * 2, fs + 6, TEXT, 1, if tb.title(ri).is_empty() { "Senza nome" } else { tb.title(ri) });
        y += fs * 3;
        // I campi scorrono sotto il nome.
        if self.card_of != (self.t, ri) {
            (self.card_of, self.card_scroll) = ((self.t, ri), 0);
        }
        let zona = [r[0], y - 6, r[2], (r[1] + r[3] - y + 6).max(0)];
        let (n, giu) = (self.hits.len(), self.card_scroll);
        scorre(o, zona, giu);
        // Prima dei campi, le righe figlie per tabella (le righe della fattura): cifra e «+ Nuova riga» collegata.
        let back = self.base.links_to(self.t, ri);
        let name = self.base.tables[self.t].name.clone();
        let kids: Vec<usize> = (0..self.base.tables.len()).filter(|&t| self.base.tables[t].fields.iter().any(|f| f.kind == Kind::Link(name.clone()))).collect();
        for ct in kids {
            let tb = &self.base.tables[ct];
            let num = tb.fields.iter().rposition(|f| matches!(f.kind, Kind::Formula(_) | Kind::Num | Kind::Money));
            y += 8;
            label(o, x, y, w, fs - 2, ACCENT, 1 | 4, &tb.name.to_uppercase());
            y += fs * 2;
            for &(_, r2) in back.iter().filter(|b| b.0 == ct) {
                user(o, x, y, w - fs * 6, fs, ACCENT, 0, &self.base.tables[ct].title(r2));
                if let Some(k) = num {
                    user(o, x, y, w, fs, TEXT2, 2, &self.text(ct, r2, k));
                }
                self.hits.push(([x, y - 4, w, fs * 2], Hit::Go(ct, r2)));
                y += fs * 2;
            }
            label(o, x, y, w, fs, ACCENT, 0, "+ Nuova riga");
            self.hits.push(([x, y - 4, w, fs * 2], Hit::NewChild(ct)));
            y += fs * 2 + 12;
        }
        let tb = &self.base.tables[self.t];
        let rh = fs * 2 + 10;
        self.in_card = true;
        for f in 0..tb.fields.len() {
            user(o, x, y, w, fs - 2, TEXT3, 0, &tb.fields[f].name);
            y += fs + 6;
            if tb.fields[f].kind == Kind::File {
                for p in tb.rows[ri].cells[f].split('|').filter(|p| !p.is_empty()) {
                    user(o, x, y, w - fs * 3, fs, ACCENT, 0, p.rsplit('/').next().unwrap_or(p));
                    label(o, x + w - fs, y, fs, fs, TEXT3, 4, "×");
                    self.hits.push(([x, y - 4, w - fs * 2, fs * 2], Hit::OpenFile(p.into())));
                    self.hits.push(([x + w - fs * 2, y - 4, fs * 2, fs * 2], Hit::Cell(ri, f)));
                    self.hits.push(([x + w - fs * 2, y - 4, fs * 2, fs * 2], Hit::Detach(p.into())));
                    y += fs * 2;
                }
                label(o, x, y, w, fs, ACCENT, 0, "+ Allega un file…");
                self.hits.push(([x, y - 4, w, fs * 2], Hit::Cell(ri, f)));
                self.hits.push(([x, y - 4, w, fs * 2], Hit::AttachFile));
                y += fs * 2 + 6;
                continue;
            }
            self.cell(o, [x - 10, y - 4, w + 20, rh], fs, ri, f, self.col == f && (self.edit.is_some() || page));
            self.hits.push(([x - 10, y - 4, w + 20, rh], Hit::Cell(ri, f)));
            y += rh;
        }
        self.in_card = false;
        if page {
            label(o, x, y + 16, w, fs, SEAL, 0, &self.msg);
            y += fs * 3;
        }
        let alta = y + 8 - zona[1];
        scorsa(o, zona, giu, alta, &mut self.hits[n..]);
        self.card_scroll = giu.min((alta - zona[3]).max(0));
    }

    /// Domanda in mezzo alla finestra: nome, tipo del campo, tabella da collegare, regole della vista.
    fn ask_card(&mut self, o: &mut Vec<u8>, fs: i32) {
        let Some((a, s)) = self.ask.clone() else { return };
        let (q, help) = match &a {
            Ask::NewTable => ("Nome della tabella nuova", "Per esempio Clienti, Ordini, Libri."),
            Ask::RenameTable => ("Nuovo nome della tabella", ""),
            Ask::FieldName => ("Nome del campo nuovo", "Per esempio Prezzo, Scadenza, Cliente."),
            Ask::FieldKind(_) => ("Che cosa ci va?", "Scegli con un clic o con il numero."),
            Ask::LinkTable(_) => ("Collegato a quale tabella?", "Scegline una o scrivi il nome di una nuova."),
            Ask::Formula(_) => ("Formula", "Con i nomi dei campi: Prezzo * Quantità, Budget - Speso."),
            Ask::Rollup(_) => ("Somma da quale tabella collegata?", "Tabella.Campo (Righe.Importo) o Tabella.count per contare."),
            Ask::Retype(_) => ("Che tipo diventa?", "I valori si rileggono. Ctrl+Z torna indietro."),
            Ask::Attach(..) => ("Allega un file", "Tocca per mettere o togliere; scrivi per cercare. Invio chiude."),
            Ask::DropTable => ("Togliere la tabella?", "Se ne vanno righe e viste. Ctrl+Z torna indietro."),
            Ask::RenameField(_) => ("Nuovo nome del campo", ""),
            Ask::ViewName => ("Nome della vista", "Per esempio Da pagare, Per stato."),
            Ask::ViewRules(_) => ("Regole della vista", "where: Pagato = false · sort: -Totale · group: Stato · as: board. Ctrl+Invio salva."),
            Ask::Find => ("Cerca nelle righe", "Invio cerca, Esc lascia stare."),
            Ask::Model => ("Modelli pronti", "Tabelle già fatte, da cambiare come vuoi."),
            Ask::Build => ("Che cosa ti serve?", "Scrivi come vuoi: «un registro clienti con fatture e scadenze, avvisami»."),
            Ask::Confirm => ("Ho capito così", "Invio costruisce tutto, Esc lascia stare. Ctrl+Z annulla."),
            Ask::Note => ("Una nota nel Filo", "Quel che vuoi ricordare: da fare, un dubbio, un'idea."),
            Ask::NewScreen => ("Nome della schermata", "Per esempio Nuova fattura, Scheda cliente, Copione."),
            Ask::Element(k) if self.dash() => (officina::PEZZI[*k], officina::ESEMPI[*k]),
            Ask::Element(7) => ("Riga ripetuta", "Nome e colonne: Righe: Descrizione, Quantità, Prezzo."),
            Ask::Element(_) => ("Come si chiama?", "Il nome dice il tipo: Scadenza è una data, Totale un numero, Pagata un sì o no."),
        };
        let lines: Vec<&str> = s.split('\n').collect();
        let (rh, bh, nota) = (self.m.riga(), self.m.riga() - 2, fs * 85 / 100);
        // Il verbo a destra; le scelte da un elenco non ne hanno, ci si clicca sopra.
        let verbo = match &a {
            Ask::FieldKind(_) | Ask::Model | Ask::Retype(_) => "",
            Ask::DropTable => "Togli",
            Ask::Attach(..) => "Fatto",
            Ask::NewTable | Ask::ViewName | Ask::NewScreen => "Crea",
            Ask::RenameTable | Ask::RenameField(_) => "Rinomina",
            Ask::ViewRules(_) => "Salva",
            Ask::Find => "Cerca",
            Ask::Confirm => "Costruisci",
            Ask::Note => "Annota",
            Ask::Element(_) => "Posa",
            _ => "Avanti",
        };
        let campi = |n: i32| if n > 1 { n * (fs + 8) + 14 } else { rh };
        let corpo = match &a {
            Ask::FieldKind(_) => (KINDS.len() as i32 + 1) / 2 * (rh + 6) - 6,
            Ask::Retype(_) => (RETYPE.len() as i32 + 1) / 2 * (rh + 6) - 6,
            Ask::DropTable => rh,
            Ask::Attach(..) => rh + self.found(&s).len().max(1) as i32 * (rh + 2),
            Ask::Model => haiku_archivio::MODELLI.len() as i32 * (rh + nota * 2) - 6,
            Ask::LinkTable(_) => self.base.tables.len() as i32 * (rh + 2) + 8 + rh,
            Ask::Confirm => self.plan.len() as i32 * (rh + 2),
            _ => campi(lines.len() as i32),
        };
        let ch = 18 + fs * 2 + if help.is_empty() { 0 } else { fs * 2 } + 6 + corpo + 16 + bh + 18;
        self.hits.clear();
        let [x, y, cw, _] = domanda(o, &self.m, (self.m.w - 40).min(fs * 34), ch);
        let (ix, iw) = (x + 20, cw - 40);
        let mut yy = y + 18;
        label(o, ix, yy, iw, fs + 3, TEXT, 1, q);
        yy += fs * 2;
        if !help.is_empty() {
            label(o, ix, yy, iw, fs, TEXT2, 0, help);
            yy += fs * 2;
        }
        yy += 6;
        let by = y + ch - bh - 18;
        let bw = (iw - 8).min(fs * 20) / 2;
        let no = [if verbo.is_empty() { ix + iw - bw } else { ix + iw - bw * 2 - 8 }, by, bw, bh];
        button(o, no, false, "Annulla");
        self.hits.push((no, Hit::No));
        if !verbo.is_empty() {
            let si = [ix + iw - bw, by, bw, bh];
            button(o, si, true, verbo);
            self.hits.push((si, Hit::Yes));
        }
        match &a {
            &Ask::Attach(r, f) => {
                campo(o, [ix, yy, iw, rh], true, false, &s, "Cerca…");
                yy += rh + 6;
                let have = &self.base.tables[self.t].rows[r].cells[f];
                let list = self.found(&s);
                if list.is_empty() {
                    label(o, ix, yy + (rh - fs * 5 / 4) / 2, iw, fs, TEXT2, 0, "Nessun file in Documenti, Scaricati o Immagini.");
                }
                for p in list {
                    let b = [ix - 8, yy, iw + 16, rh];
                    let on = have.split('|').any(|x| x == p);
                    scelta(o, b, on);
                    if on {
                        segno(o, ix + 4, yy + (rh - fs) / 2, fs, S_SPUNTA, ACCENT);
                    }
                    user(o, ix + fs + 12, yy + (rh - fs * 5 / 4) / 2, iw - fs - 14, fs, TEXT, 0, &p);
                    self.hits.push((b, Hit::Toggle(p)));
                    yy += rh + 2;
                }
            }
            Ask::DropTable => {
                let tb = &self.base.tables[self.t];
                user(o, ix, yy + (rh - fs * 5 / 4) / 2, iw, fs, TEXT, 1, &format!("{} · {}", tb.name, quanti(tb.rows.len(), "riga", "righe")));
            }
            Ask::FieldKind(_) | Ask::Retype(_) => {
                let bw = (iw - 8) / 2;
                let all = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9];
                let kinds: &[usize] = if let Ask::Retype(_) = a { &RETYPE } else { &all };
                for (i, &k) in kinds.iter().enumerate() {
                    let b = [ix + (i as i32 % 2) * (bw + 8), yy + (i as i32 / 2) * (rh + 6), bw, rh];
                    pulsante(o, b, KINDS[k], k);
                    self.hits.push((b, Hit::Kind(k)));
                }
            }
            Ask::Model => {
                for (k, (n, src)) in haiku_archivio::MODELLI.iter().enumerate() {
                    let tabs: Vec<String> = Base::parse(src).tables.into_iter().map(|t| t.name).collect();
                    let b = [ix - 8, yy, iw + 16, rh + nota * 2 - 6];
                    scelta(o, b, false);
                    label(o, ix + 4, yy + 6, iw - 24, fs, TEXT, 1, n);
                    user(o, ix + 4, yy + fs + 12, iw - 24, nota, TEXT2, 0, &tabs.join(" · "));
                    label(o, ix + 4, yy + 6, iw - 8, nota, TEXT3, 2 | 4, &format!("{}", k + 1));
                    self.hits.push((b, Hit::Model(k)));
                    yy += rh + nota * 2;
                }
            }
            Ask::Confirm => {
                for p in &self.plan {
                    segno(o, ix, yy + (rh - fs) / 2, fs, S_SPUNTA, ACCENT);
                    user(o, ix + fs + 10, yy + (rh - fs * 5 / 4) / 2, iw - fs - 10, fs, TEXT, 0, &p.titolo());
                    yy += rh + 2;
                }
            }
            _ => {
                if let Ask::LinkTable(_) = &a {
                    for (t, tb) in self.base.tables.iter().enumerate() {
                        let b = [ix - 8, yy, iw + 16, rh];
                        scelta(o, b, false);
                        user(o, ix + 4, yy + (rh - fs * 5 / 4) / 2, iw - 8, fs, TEXT, 0, &tb.name);
                        self.hits.push((b, Hit::Pick(t)));
                        yy += rh + 2;
                    }
                    yy += 8;
                }
                if lines.len() == 1 {
                    return campo(o, [ix, yy, iw, rh], true, false, &s, "");
                }
                let lh = fs + 8;
                rect(o, [ix, yy, iw, campi(lines.len() as i32)], 8, ACCENT);
                rect(o, [ix + 2, yy + 2, iw - 4, campi(lines.len() as i32) - 4], 6, FIELD);
                for (k, l) in lines.iter().enumerate() {
                    let caret = if k + 1 == lines.len() { l.chars().count() as u16 } else { u16::MAX };
                    lin(o, ix + 12, yy + 8 + k as i32 * lh, fs as u8, TEXT, 0, caret, l);
                }
            }
        }
    }

    /// I file da proporre che contengono le parole scritte (quanti ne stanno nella scheda).
    pub(crate) fn found(&self, s: &str) -> Vec<String> {
        let q = s.to_lowercase();
        let max = ((self.m.h - 260) / (self.m.riga() + 2)).clamp(3, 10) as usize;
        self.files.iter().filter(|p| p.to_lowercase().contains(&q)).take(max).cloned().collect()
    }

    pub fn declare(&mut self, o: &mut Vec<u8>) {
        o.clear();
        o.push(6);
        if self.officina {
            menu(o, "Officina");
            item(o, 30, 0, "", "Nuova schermata");
            item(o, 33, 0, "", "Annota nel Filo…");
            item(o, 34, 0, "", if self.map { "Torna alla schermata" } else { "Mappa del programma" });
            for (i, e) in (if self.dash() { officina::PEZZI } else { officina::ELEMENTI }).iter().enumerate() {
                item(o, 40 + i as u16, self.screen.is_none() as u8, "", e);
            }
            o.push(3);
            item(o, 10, !self.can_undo() as u8, "Ctrl Z", "Annulla");
            self.posti.vista(o, &self.m);
            verb(o, 30, 0, 3, "", "Nuova schermata");
            verb(o, 10, !self.can_undo() as u8, 0, "Ctrl Z", "Annulla");
            if self.map {
                let b = &self.base;
                o.push(4);
                return put_str(o, &format!("{} · {} · {}", quanti(b.screens.len(), "schermata", "schermate"), quanti(b.tables.len(), "tabella", "tabelle"), quanti(b.rules.len(), "regola", "regole")));
            }
            let (n, t) = self.screen.and_then(|k| self.base.screens.get(k)).map_or((0, None), |s| officina::form_of(&s.1).map_or((s.1.split(['\t', '\n']).filter(|e| !e.is_empty()).count(), None), |(t, f)| (f.len(), Some(t))));
            o.push(4);
            put_str(o, &match t {
                Some(t) => format!("{} · {t}", quanti(n, "elemento", "elementi")),
                None if n > 0 => quanti(n, "pezzo", "pezzi"),
                None => String::new(),
            });
            return;
        }
        let tb = &self.base.tables[self.t];
        let row = self.sel.is_none() as u8;
        menu(o, "Righe");
        item(o, 1, 0, "Ctrl N", "Nuova riga");
        item(o, 19, row, "Ctrl D", "Duplica la riga");
        item(o, 5, row, "", "Togli la riga");
        item(o, 57, row, "Ctrl C", "Copia");
        item(o, 58, row, "Ctrl X", "Taglia");
        item(o, 59, 0, "Ctrl V", "Incolla");
        item(o, 60, 0, "Ctrl A", "Scegli tutto");
        item(o, 12, 0, "Ctrl F", "Cerca nelle righe");
        item(o, 10, !self.can_undo() as u8, "Ctrl Z", "Annulla");
        menu(o, "Campi");
        item(o, 2, 0, "", "Nuovo campo");
        item(o, 7, 0, "", "Rinomina il campo");
        item(o, 21, (self.col == 0) as u8, "", "Cambia il tipo del campo");
        item(o, 22, (self.col < 2) as u8, "", "Sposta il campo a sinistra");
        item(o, 23, (self.col == 0 || self.col + 1 >= tb.fields.len()) as u8, "", "Sposta il campo a destra");
        item(o, 24, (self.col == 0) as u8, "", "Nascondi il campo");
        item(o, 25, self.view.is_none() as u8, "", "Mostra tutti i campi");
        item(o, 6, (self.col == 0) as u8, "", "Togli il campo");
        o.push(3);
        item(o, 26, 0, "", "Ordina per questo campo, dalla A");
        item(o, 27, 0, "", "Ordina per questo campo, dalla Z");
        item(o, 28, row, "", "Solo le righe con questo valore");
        item(o, 29, (self.order.is_none() && self.only.is_none() && self.find.is_empty()) as u8, "", "Togli ordine e filtro");
        menu(o, "Tabelle");
        for (i, t) in self.base.tables.iter().enumerate().take(99) {
            item(o, 100 + i as u16, ((i == self.t) as u8) << 1, "", &t.name);
        }
        o.push(3);
        item(o, 3, 0, "", "Nuova tabella");
        item(o, 8, 0, "", "Rinomina la tabella");
        item(o, 20, (self.base.tables.len() < 2) as u8, "", "Togli la tabella…");
        item(o, 13, 0, "", "Nuova tabella da modello");
        item(o, 17, 0, "Ctrl B", "Costruisci con una frase…");
        item(o, 14, 0, "", "Importa da Scaricati (CSV, Excel)");
        menu(o, "Viste");
        item(o, 200, (self.view.is_none() as u8) << 1, "", "Tutte le righe");
        for (k, v) in tb.views.iter().enumerate().take(98) {
            item(o, 201 + k as u16, ((self.view == Some(k)) as u8) << 1, "", &v.0);
        }
        o.push(3);
        item(o, 4, 0, "", "Nuova vista");
        item(o, 51, 0, "", "Mostra a tabella");
        item(o, 52, 0, "", "Mostra a lavagna");
        item(o, 53, 0, "", "Mostra a calendario");
        item(o, 54, 0, "", "Mostra a grafico");
        item(o, 55, 0, "", "Raggruppa per questo campo");
        item(o, 50, self.order.is_none() as u8, "", "Salva l'ordine come vista");
        item(o, 9, self.view.is_none() as u8, "", "Regole della vista");
        item(o, 11, self.view.is_none() as u8, "", "Togli la vista");
        o.push(3);
        self.posti.declare(o, &self.m);
        menu(o, "Esporta");
        item(o, 15, 0, "", "La vista in PDF");
        item(o, 16, 0, "", "La vista in CSV");
        item(o, 56, 0, "", "La vista in Excel");
        if self.base.tables[self.t].name == "Fatture" {
            item(o, 18, self.sel.is_none() as u8, "", "La fattura per lo SDI (XML)");
        }
        verb(o, 1, 0, 3, "Ctrl N", "Nuova riga");
        verb(o, 12, 0, 2, "Ctrl F", "Cerca");
        verb(o, 10, !self.can_undo() as u8, 0, "Ctrl Z", "Annulla");
        o.push(4);
        put_str(o, &self.status());
    }
}
