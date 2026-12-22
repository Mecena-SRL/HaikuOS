//! Schermate del Costruttore (docs/costruttore.md §12): righe `screen` del `.hbase` disegnate come elementi.
//! Ogni elemento è una frase separata da tab: `tile Etichetta|sum(Campo) where …`, `chart Vista|Campo`,
//! `list Vista`, `board Vista`, `calendar Vista`, `thread Tabella of Collegamento`, `script Tabella.Campo by Campo`,
//! `editor Tabella.Campo`, `strips Tabella by Collegamento`, `form Tabella`, `button Etichetta|…`, `input Campo`. Quel che non si sa disegnare si salta.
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
        self.base.view(t, &self.filtered(t, src)).1
    }

    /// La vista col filtro del cruscotto, se riguarda questa tabella (`where: … and Campo = valore`).
    fn filtered(&self, t: usize, src: &str) -> String {
        // Vale per la sua tabella e per quelle che hanno un campo con lo stesso nome.
        let Some((_, f, v)) = self.filtro.as_ref().filter(|x| x.0 == t || self.base.tables[t].field(&x.1).is_some()) else { return String::from(src) };
        let c = format!("{f} = {v}");
        match src.lines().position(|l| l.starts_with("where:")) {
            Some(i) => src.lines().enumerate().map(|(k, l)| if k != i { String::from(l) } else if l.trim() == "where:" { format!("where: {c}") } else { format!("{l} and {c}") }).collect::<Vec<_>>().join("\n"),
            None => format!("{src}\nwhere: {c}"),
        }
    }

    /// Il campo del gruppo di una vista (`group: Campo` o `group: Campo: a, b`).
    fn group_of(src: &str) -> Option<String> {
        src.lines().find_map(|l| l.strip_prefix("group:")).map(|g| String::from(g.split(':').next().unwrap_or(g).trim()))
    }

    pub(crate) fn screen_view(&mut self, o: &mut Vec<u8>, r: [i32; 4], fs: i32, k: usize) {
        let (name, src) = self.base.screens[k].clone();
        let (x0, aw) = (r[0] + 24, r[2] - 48);
        let prima = (o.len(), self.hits.len());
        let sy = r[1] + 16 - self.scroll;
        user(o, x0, sy, aw, fs + 8, TEXT, 1, &name);
        label(o, x0, sy + fs * 2 + 10, aw, fs - 1, TEXT3, 0, "Schermata");
        if let Some((_, f, v)) = self.filtro.clone() {
            let s = format!("{f}: {v}   ×");
            let cw = s.chars().count() as i32 * fs * 3 / 5 + 28;
            rect(o, [x0 + aw - cw, sy + 4, cw, fs * 2 + 4], 14, ACCENT);
            user(o, x0 + aw - cw + 14, sy + 4 + (fs * 2 + 4 - fs * 5 / 4) / 2, cw - 20, fs, WINDOW, 1, &s);
            self.hits.push(([x0 + aw - cw, sy + 4, cw, fs * 2 + 4], Hit::Unfilter));
        }
        // La rotella scorre i cruscotti lunghi (i pezzi sopra il bordo si tagliano).
        let y0 = r[1] + 16 + fs * 4 + 14 - self.scroll;
        let els: Vec<String> = src.split('\n').flat_map(|l| l.split('\t')).map(|e| String::from(e.trim())).filter(|e| !e.is_empty()).collect();
        let fine = self.layout(o, [x0, y0, aw, r[1] + r[3]], fs, &els);
        // Non oltre la fine: si torna su di quel che avanza e si ridisegna.
        let troppo = (r[1] + r[3] - 16 - fine).clamp(0, self.scroll);
        if troppo > 0 {
            self.scroll -= troppo;
            o.truncate(prima.0);
            self.hits.truncate(prima.1);
            self.screen_view(o, r, fs, k);
        }
    }

    /// Griglia dei pezzi: `half`, `third`, `quarter` davanti a un pezzo lo mettono accanto ai vicini (una riga si
    /// chiude quando è piena); le tessere senza misura stanno in fila fra loro. Ogni pezzo da cruscotto ha il suo
    /// riquadro. Torna il fondo.
    pub(crate) fn layout(&mut self, o: &mut Vec<u8>, r: [i32; 4], fs: i32, els: &[String]) -> i32 {
        let (x0, aw, bottom) = (r[0], r[2], r[3]);
        let ntiles = els.iter().filter(|e| e.starts_with("tile ")).count().clamp(1, 4) as i32;
        let (mut y, mut used, mut row_h) = (r[1], 0, 0);
        const GAP: i32 = 14;
        for (i, e) in els.iter().enumerate() {
            let (span, e) = match e.split_once(' ') {
                Some(("half", rest)) => (6, rest),
                Some(("third", rest)) => (4, rest),
                Some(("quarter", rest)) => (3, rest),
                Some(("twothirds", rest)) => (8, rest),
                _ if e.starts_with("tile ") => (12 / ntiles, e.as_str()),
                _ => (12, e.as_str()),
            };
            // Sul telefono un pezzo per riga; i numeri grandi a due a due.
            let span = if aw >= 420 { span } else if e.starts_with("tile ") { 6 } else { 12 };
            if used + span > 12 {
                (y, used, row_h) = (y + row_h + GAP, 0, 0);
            }
            if y > bottom - fs * 3 {
                break;
            }
            let w = (aw + GAP) * span / 12 - GAP;
            let x = x0 + (aw + GAP) * used / 12;
            let (verb, rest) = e.split_once(' ').unwrap_or((e, ""));
            let boxed = matches!(verb, "tile" | "chart" | "list" | "board" | "calendar" | "trend" | "stack" | "gauge" | "table" | "pie");
            // Il riquadro va sotto il contenuto: si disegna il pezzo a parte, poi riquadro e pezzo.
            let mut inner = Vec::new();
            let pad = if boxed { 16 } else { 0 };
            let (ix, iy, iw) = (x + pad, y + pad, w - pad * 2);
            let end = match verb {
                "tile" => self.el_tile(&mut inner, ix, iy, iw, fs, rest),
                "chart" | "list" | "board" | "calendar" => self.el_list(&mut inner, ix, iy, iw, fs, verb == "chart", rest),
                "trend" => self.el_trend(&mut inner, ix, iy, iw, fs, rest),
                "stack" | "pie" => self.el_stack(&mut inner, ix, iy, iw, fs, rest),
                "gauge" => self.el_gauge(&mut inner, ix, iy, iw, fs, rest),
                "table" => self.el_table(&mut inner, ix, iy, iw, fs, rest),
                "text" => {
                    let (t, note) = rest.split_once('|').unwrap_or((rest, ""));
                    user(&mut inner, x, y, w, fs + 4, TEXT, 1, t);
                    user(&mut inner, x, y + fs * 2 + 4, w, fs - 1, TEXT2, 0, note);
                    y + fs * 2 + if note.is_empty() { 0 } else { fs * 2 }
                }
                "thread" => self.el_thread(&mut inner, x, y, w, bottom, fs, rest),
                "strips" => self.el_strips(&mut inner, x, y, w, bottom, fs, rest),
                "script" | "editor" => self.el_text(&mut inner, x, y, w, bottom, fs, verb == "script", rest),
                "button" => {
                    let l = rest.split('|').next().unwrap_or(rest);
                    let bw = l.chars().count() as i32 * fs * 3 / 5 + 32;
                    rect(&mut inner, [x, y, bw, fs * 2 + 4], 14, ACCENT);
                    user(&mut inner, x + 16, y + (fs * 2 + 4 - fs * 5 / 4) / 2, bw - 20, fs, WINDOW, 1, l);
                    y + fs * 2 + 4
                }
                "input" | "form" | "side" => {
                    rect(&mut inner, [x - 1, y - 1, w + 2, fs * 2 + 10], 16, SEP);
                    rect(&mut inner, [x, y, w, fs * 2 + 8], 15, WINDOW);
                    let c = if self.draft.is_empty() { TEXT3 } else { TEXT };
                    user(&mut inner, x + 16, y + (fs * 2 + 8 - fs * 5 / 4) / 2, w, fs, c, 0, if verb == "input" && !self.draft.is_empty() { &self.draft } else if verb == "input" { "Scrivi…" } else { "Scheda: tocca una riga per aprirla" });
                    y + fs * 2 + 8
                }
                _ => y,
            };
            let h = end - y + pad;
            // In Officina ogni pezzo si sceglie, si sposta e si toglie come gli elementi di una scheda.
            let pick = self.officina && self.piece == Some(i);
            if boxed || pick {
                rect(o, [x - 2, y - 2, w + 4, h + 4], 14, if pick { ACCENT } else { SEP });
                rect(o, [x, y, w, h], 12, WINDOW);
            }
            o.extend(inner);
            if self.officina {
                self.hits.push(([x, y, w, h], Hit::Piece(i)));
            }
            (used, row_h) = (used + span, row_h.max(h));
        }
        y + row_h
    }

    /// Numero grande: `tile Etichetta|sum(Campo) where …` (anche `count`, `avg(Campo)`).
    fn el_tile(&mut self, o: &mut Vec<u8>, x: i32, y: i32, w: i32, fs: i32, rest: &str) -> i32 {
        let (lab, expr) = rest.split_once('|').unwrap_or((rest, ""));
        let n = self.calc(expr);
        user(o, x, y, w, fs - 1, TEXT2, 0, lab);
        label(o, x, y + fs * 2, w, fs * 2, TEXT, 0, &numero(n));
        y + fs * 5 - 6
    }

    /// `sum(Campo) where …`, `avg(Campo)`, `count T where …` su tutto l'archivio (la tabella col campo).
    pub(crate) fn calc(&self, expr: &str) -> f64 {
        let (calc, cond) = expr.split_once(" where ").unwrap_or((expr, ""));
        let calc = calc.trim();
        let (op, field) = match calc.split_once('(') {
            Some((op, f)) => (op, f.trim_end_matches(')').trim()),
            None => ("count", calc.strip_prefix("count").unwrap_or(calc).trim()),
        };
        let t = if op == "count" { self.base.table(field).or(self.base.tables.iter().position(|tb| tb.field(field).is_some())) } else { self.base.tables.iter().position(|tb| tb.field(field).is_some()) };
        let Some(t) = t else { return 0.0 };
        let rows: Vec<usize> = self.rows_of(t, &format!("where: {cond}")).into_iter().flat_map(|g| g.1).collect();
        match op {
            "count" => rows.len() as f64,
            "avg" if !rows.is_empty() => self.num(t, &rows, field) / rows.len() as f64,
            _ => self.num(t, &rows, field),
        }
    }

    /// Andamento per mese: `trend Campo by Data` (somma) o `trend Tabella by Data` (quante righe); ultimi 12 mesi.
    fn el_trend(&mut self, o: &mut Vec<u8>, x: i32, y: i32, w: i32, fs: i32, rest: &str) -> i32 {
        let (what, by) = rest.split_once(" by ").unwrap_or((rest, ""));
        let (what, by) = (what.trim(), by.trim());
        let t = self.base.tables.iter().position(|tb| tb.field(by).is_some() && (tb.field(what).is_some() || tb.name == what));
        user(o, x, y, w, fs - 2, ACCENT, 1, &format!("{} PER MESE", what.to_uppercase()));
        let Some(t) = t else { return y + fs * 2 };
        let d = self.base.tables[t].field(by).unwrap_or(0);
        let mut months: Vec<(u32, f64)> = Vec::new();
        let keep: Vec<usize> = self.rows_of(t, "").into_iter().flat_map(|g| g.1).collect();
        for ri in keep {
            let Some(Val::Date(v)) = self.base.value(t, ri, d) else { continue };
            let m = v / 100;
            let n = if self.base.tables[t].field(what).is_some() { self.num(t, &[ri], what) } else { 1.0 };
            match months.iter_mut().find(|x| x.0 == m) {
                Some(x) => x.1 += n,
                None => months.push((m, n)),
            }
        }
        months.sort_by_key(|m| m.0);
        let months = &months[months.len().saturating_sub(12)..];
        let (ch, top) = (fs * 8, y + fs * 3);
        let max = months.iter().map(|m| m.1).fold(1.0, f64::max);
        let cw = w / months.len().max(1) as i32;
        const MESI: [&str; 12] = ["gen", "feb", "mar", "apr", "mag", "giu", "lug", "ago", "set", "ott", "nov", "dic"];
        rect(o, [x, top + ch, w, 1], 0, SEP);
        for (i, (m, v)) in months.iter().enumerate() {
            let bh = ((ch as f64) * v / max) as i32;
            let bw = (cw * 3 / 5).min(fs * 5);
            let bx = x + i as i32 * cw + (cw - bw) / 2;
            rect(o, [bx, top + ch - bh, bw, bh.max(2)], 4, if i + 1 == months.len() { ACCENT } else { PICK });
            label(o, bx, top + ch - bh - fs * 3 / 2, cw, fs - 3, TEXT2, 4, &numero(*v));
            label(o, bx, top + ch + 6, cw, fs - 2, TEXT3, 0, MESI[((m % 100) as usize).clamp(1, 12) - 1]);
        }
        top + ch + fs * 2
    }

    /// Composizione: `stack Vista|Campo` (o `pie`): una barra a pezzi colorati per gruppo, con la legenda e le parti.
    fn el_stack(&mut self, o: &mut Vec<u8>, x: i32, y: i32, w: i32, fs: i32, rest: &str) -> i32 {
        let (name, field) = rest.split_once('|').unwrap_or((rest, ""));
        user(o, x, y, w, fs - 2, ACCENT, 1, &name.to_uppercase());
        let Some((t, src)) = self.find_view(name.trim()) else { return y + fs * 2 };
        let vals: Vec<(String, f64)> = self.rows_of(t, &src).iter().map(|g| (g.0.clone(), self.num(t, &g.1, field.trim()))).filter(|v| v.1 > 0.0).collect();
        let tot: f64 = vals.iter().map(|v| v.1).sum::<f64>().max(1.0);
        const COL: [u8; 6] = [ACCENT, 16, 17, 19, 14, 15];
        let (mut bx, by) = (x, y + fs * 2);
        for (i, (_, v)) in vals.iter().enumerate() {
            let bw = if i + 1 == vals.len() { x + w - bx } else { ((w as f64) * v / tot) as i32 };
            rect(o, [bx, by, bw.max(2), fs * 2], 0, COL[i % 6]);
            bx += bw;
        }
        let mut yy = by + fs * 3;
        let gf = Self::group_of(&src);
        for (i, (g, v)) in vals.iter().enumerate().take(6) {
            if let Some(f) = &gf {
                self.hits.push(([x, yy - 2, w, fs * 3 / 2 + 4], Hit::Filter(t, f.clone(), g.clone())));
            }
            rect(o, [x, yy + 3, fs - 2, fs - 2], 3, COL[i % 6]);
            user(o, x + fs + 4, yy, w / 2, fs - 1, TEXT, 0, if g.is_empty() { "—" } else { g });
            label(o, x, yy, w, fs - 1, TEXT2, 2 | 4, &format!("{} · {}%", numero(*v), (v * 100.0 / tot + 0.5) as i64));
            yy += fs * 3 / 2 + 4;
        }
        yy
    }

    /// Obiettivo: `gauge Etichetta|sum(Campo) of 10000 where …`: barra di avanzamento con la parte fatta.
    fn el_gauge(&mut self, o: &mut Vec<u8>, x: i32, y: i32, w: i32, fs: i32, rest: &str) -> i32 {
        let (lab, expr) = rest.split_once('|').unwrap_or((rest, ""));
        let (calc, tail) = expr.split_once(" of ").unwrap_or((expr, "0"));
        let (goal, cond) = tail.split_once(" where ").map_or((tail, ""), |(g, c)| (g, c));
        let n = self.calc(&if cond.is_empty() { String::from(calc) } else { format!("{calc} where {cond}") });
        let goal: f64 = goal.trim().parse().unwrap_or(0.0);
        let p = if goal > 0.0 { (n / goal).clamp(0.0, 1.0) } else { 0.0 };
        user(o, x, y, w, fs - 1, TEXT2, 0, lab);
        label(o, x, y + fs * 2, w, fs * 2, TEXT, 0, &format!("{}%", (p * 100.0 + 0.5) as i64));
        let by = y + fs * 5;
        rect(o, [x, by, w, fs], 8, SOFT);
        rect(o, [x, by, ((w as f64) * p) as i32 + 2, fs], 8, if p >= 1.0 { 19 } else { ACCENT });
        label(o, x, by + fs * 2 - 4, w, fs - 2, TEXT3, 4, &format!("{} di {}", numero(n), numero(goal)));
        by + fs * 3
    }

    /// Tabella compatta di una vista: `table Vista` (le colonne di `show:` o le prime quattro), 8 righe.
    fn el_table(&mut self, o: &mut Vec<u8>, x: i32, y: i32, w: i32, fs: i32, rest: &str) -> i32 {
        user(o, x, y, w, fs - 2, ACCENT, 1, &rest.to_uppercase());
        let Some((t, src)) = self.find_view(rest.trim()).or(self.base.table(rest.trim()).map(|t| (t, String::new()))) else { return y + fs * 2 };
        let (v, groups) = self.base.view(t, &self.filtered(t, &src));
        let tb = &self.base.tables[t];
        let cols: Vec<usize> = if v.show.is_empty() { (0..tb.fields.len().min(4)).collect() } else { v.show.iter().filter_map(|n| tb.field(n)).collect() };
        let cw = w / cols.len().max(1) as i32;
        let mut yy = y + fs * 2;
        for (i, &f) in cols.iter().enumerate() {
            user(o, x + i as i32 * cw, yy, cw - 8, fs - 2, TEXT3, 1, &tb.fields[f].name);
        }
        yy += fs * 3 / 2 + 4;
        for ri in groups.into_iter().flat_map(|g| g.1).take(8) {
            rect(o, [x, yy - 3, w, 1], 0, SEP);
            for (i, &f) in cols.iter().enumerate() {
                let s = self.base.value(t, ri, f).map(|v| show(&v)).unwrap_or_default();
                user(o, x + i as i32 * cw, yy + 3, cw - 8, fs - 1, TEXT, 0, &s);
            }
            self.hits.push(([x, yy - 3, w, fs * 2], Hit::Go(t, ri)));
            yy += fs * 2;
        }
        yy
    }

    /// Dove va quel che si scrive in un `editor`/`script` (`Tabella.Campo by Campo`): il documento scelto o il
    /// primo; nel copione l'ultima scena.
    pub(crate) fn page_row(&self, rest: &str) -> Option<(usize, usize, usize)> {
        let path = rest.split(' ').next()?;
        let (tn, fname) = path.split_once('.')?;
        let t = self.base.table(tn)?;
        let tb = &self.base.tables[t];
        let f = tb.field(fname)?;
        let r = match rest.split(" by ").nth(1).and_then(|n| tb.field(n)) {
            Some(n) => (0..tb.rows.len()).max_by_key(|&r| tb.rows[r].cells[n].parse::<u32>().unwrap_or(0))?,
            None => self.sel.filter(|&s| self.t == t && s < tb.rows.len()).or((!tb.rows.is_empty()).then_some(0))?,
        };
        Some((t, r, f))
    }

    /// Piano di lavorazione a strisce (come Movie Magic): `Scene by Giorno di ripresa`. Una striscia per scena,
    /// colorata come sul set (interno giorno bianca, esterno giorno gialla, interno notte azzurra, esterno notte
    /// verde); a fine giorno la striscia scura con le pagine in ottavi. In fondo le scene ancora da fissare.
    #[allow(clippy::too_many_arguments)]
    fn el_strips(&mut self, o: &mut Vec<u8>, x: i32, y: i32, w: i32, bottom: i32, fs: i32, rest: &str) -> i32 {
        let (tn, by) = rest.split_once(" by ").unwrap_or((rest, ""));
        let Some(t) = self.base.table(tn.trim()) else { return y };
        let tb = &self.base.tables[t];
        let Some(day) = tb.field(by.trim()) else { return y };
        let (num, pag, who) = (tb.field("Numero"), tb.field("Pagine"), tb.fields.iter().position(|f| f.name == "Personaggi"));
        let Kind::Link(dn) = tb.fields[day].kind.clone() else { return y };
        let days: Vec<(u32, String)> = self.base.table(&dn).map_or(Vec::new(), |d| self.base.tables[d].rows.iter().map(|r| (r.id, String::from(r.cells.first().map_or("", |c| c.as_str())))).collect());
        let eighths = |p: f64| {
            let n = (p * 8.0 + 0.5) as i64;
            match (n / 8, n % 8) {
                (0, k) => format!("{k}/8"),
                (i, 0) => format!("{i}"),
                (i, k) => format!("{i} {k}/8"),
            }
        };
        let sh = fs * 2 + 4;
        let mut yy = y;
        let mut groups: Vec<(String, u32, Vec<usize>)> = days.iter().map(|(id, n)| (n.clone(), *id, (0..tb.rows.len()).filter(|&r| tb.rows[r].cells[day].split(',').any(|x| x.parse() == Ok(*id))).collect())).collect();
        groups.push((String::from("Da fissare"), 0, (0..tb.rows.len()).filter(|&r| tb.rows[r].cells[day].is_empty()).collect()));
        for (g, id, rows) in groups {
            let mut tot = 0.0;
            for ri in rows {
                if yy > bottom - sh * 2 {
                    return bottom;
                }
                let head = tb.title(ri).to_uppercase();
                let ext = head.starts_with("EST") || head.starts_with("EXT");
                let night = head.contains("NOTTE") || head.contains("NIGHT");
                let c = match (ext, night) {
                    (false, false) => WINDOW,
                    (true, false) => 13,
                    (false, true) => PICK,
                    (true, true) => 22,
                };
                let held = self.drag == Some((t, ri));
                rect(o, [x - 2, yy - 2, w + 4, sh + 4], 5, if held { ACCENT } else { SEP });
                rect(o, [x, yy, w, sh], 3, c);
                let ty = yy + (sh - fs * 5 / 4) / 2;
                let n = num.map_or(String::new(), |k| tb.rows[ri].cells[k].clone());
                user(o, x + 10, ty, fs * 3, fs, TEXT, 1, &n);
                user(o, x + fs * 3, ty, w * 2 / 5, fs, TEXT, 1, &head);
                let p = pag.and_then(|k| match self.base.value(t, ri, k) {
                    Some(Val::Num(v)) => Some(v),
                    _ => None,
                });
                tot += p.unwrap_or(0.0);
                if let Some(Val::List(l)) = who.and_then(|k| self.base.value(t, ri, k)) {
                    user(o, x + w * 2 / 5 + fs * 4, ty, w * 2 / 5, fs - 1, TEXT2, 0, &l.join(", "));
                }
                if let Some(p) = p {
                    label(o, x, ty, w - 12, fs - 1, TEXT2, 2 | 4, &eighths(p));
                }
                self.hits.push(([x, yy, w, sh], Hit::Strip(t, ri)));
                yy += sh + 2;
            }
            // Fine del giorno: la striscia scura.
            rect(o, [x, yy, w, sh], 3, 15);
            let txt = if g == "Da fissare" { g.clone() } else { format!("Fine di {} · {} pagine", g.to_lowercase(), eighths(tot)) };
            user(o, x + 12, yy + (sh - fs * 5 / 4) / 2, w - 24, fs, 18, 1, &txt);
            self.hits.push(([x, yy, w, sh], Hit::Day(id)));
            yy += sh + 10;
        }
        yy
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
            let gf = Self::group_of(&src);
            for (g, v) in vals.iter().take(8) {
                if let Some(f) = &gf {
                    self.hits.push(([x, yy - 2, w, fs * 2], Hit::Filter(t, f.clone(), g.clone())));
                }
                let (nw, vw) = (w * 3 / 10, fs * 7 / 2);
                user(o, x, yy, nw - 8, fs - 1, TEXT, 0, g);
                rect(o, [x + nw, yy + 2, ((w - nw - vw - 8) as f64 * v / max) as i32 + 4, fs], 5, ACCENT);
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
                let name = self.row_name(t, ri);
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
        let target = self.page_row(rest);
        for ri in if script { order } else { order.into_iter().take(1).collect() } {
            if script {
                user(o, ix, yy, iw, fs, TEXT, 1, &tb.title(ri).to_uppercase());
                yy += fs * 2;
            }
            let mut text = tb.rows[ri].cells[f].clone();
            if target == Some((t, ri, f)) {
                text.push('|');
            }
            let n = (iw * 2 / fs).max(10) as usize;
            let lines: Vec<String> = text.split('\n').flat_map(|l| if l.chars().count() > n { officina::wrap(l, n) } else { alloc::vec![String::from(l)] }).collect();
            for s in lines {
                if yy > bottom - fs * 4 {
                    return bottom;
                }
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
        // La pagina arriva in fondo: il resto della schermata non ci va sopra.
        if script { yy } else { bottom }
    }
}
