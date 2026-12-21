//! Officina (docs/costruttore.md §15): si disegna la schermata, il dietro nasce da solo (`haiku_archivio::deduci`).
//! Una schermata di Officina è una riga `screen` con l'elemento `form Tabella: Campo, Campo, Righe[A, B]`.
//! A sinistra schermate ed elementi, al centro la schermata, a destra il dietro, la domanda e il Filo.
use super::*;
use crate::draw::{label, rect, user};
use haiku_archivio::deduci::{deduci, rispondi};
use haiku_testo::{K_DEL, K_DOWN, K_LEFT, K_RIGHT, K_UP};
use haiku_testo::draw::{ACCENT, PICK, SEP, SIDEBAR, SOFT, TEXT, TEXT2, TEXT3, WINDOW};

/// Elementi della Cassetta e il tipo che impongono quando il nome non dice niente.
pub const ELEMENTI: [&str; 8] = ["Casella", "Numero", "Data", "Sì o no", "Scelta", "Testo lungo", "Totale", "Riga ripetuta"];
/// Pezzi di un cruscotto (schermata senza `form`): si scrivono a parole, il resto si deduce (`add_widget`).
pub const PEZZI: [&str; 8] = ["Numero grande", "Barre per gruppo", "Andamento per mese", "Composizione", "Obiettivo", "Tabella", "Classifica", "Titolo"];
/// Esempi sotto la domanda, per pezzo.
pub const ESEMPI: [&str; 8] = ["Da incassare: Totale dove Pagata = false", "Totale per Cliente", "Totale per mese", "Totale per Stato", "Incassato: Totale 10000 dove Pagata = true", "Fatture", "Clienti per Fatturato", "Come va il mese"];

/// Il nome dice cruscotto: «Cruscotto», «Dashboard», «Riepilogo vendite»…
pub fn is_dash(name: &str) -> bool {
    let n = name.to_lowercase();
    ["cruscott", "dashboard", "riepilog", "pannell", "statistic", "andament", "panoramic"].iter().any(|k| n.contains(k))
}

/// Campi di `form T: a, b, Righe[c, d]` (le virgole dentro le quadre non dividono).
pub fn form_of(src: &str) -> Option<(String, Vec<String>)> {
    let f = src.split(['\t', '\n']).find_map(|e| e.strip_prefix("form "))?;
    let (t, rest) = f.split_once(':').unwrap_or((f, ""));
    let (mut out, mut cur, mut depth) = (Vec::new(), String::new(), 0);
    for c in rest.chars() {
        match c {
            '[' => depth += 1,
            ']' => depth -= 1,
            ',' if depth == 0 => {
                out.push(core::mem::take(&mut cur).trim().into());
                continue;
            }
            _ => {}
        }
        cur.push(c);
    }
    out.push(cur.trim().into());
    out.retain(|s: &String| !s.is_empty());
    Some((String::from(t.trim()), out))
}

/// «Nuova fattura» → «Fatture», «Scheda cliente» → «Clienti»: la tabella che una schermata mostra.
pub fn tabella_della(schermata: &str) -> String {
    let last = schermata.split_whitespace().last().unwrap_or(schermata);
    let p = haiku_archivio::deduci::plurale(&last.to_lowercase());
    let mut c = p.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

impl Gestionale {
    /// Campi della schermata aperta (con la tabella), per spostarli.
    /// Per un cruscotto la «tabella» è vuota e i pezzi sono gli elementi della riga `screen`.
    fn pieces(&self) -> Option<(usize, String, Vec<String>)> {
        let s = self.screen.filter(|&s| s < self.base.screens.len())?;
        let src = &self.base.screens[s].1;
        form_of(src).map(|(t, f)| (s, t, f)).or_else(|| Some((s, String::new(), src.split(['\t', '\n']).filter(|e| !e.trim().is_empty()).map(String::from).collect())))
    }

    fn set_pieces(&mut self, s: usize, t: &str, f: &[String]) {
        self.base.screens[s].1 = if t.is_empty() { f.join("\t") } else { format!("form {t}: {}", f.join(", ")) };
        self.changed = true;
    }

    /// La schermata aperta è un cruscotto (niente `form`).
    pub(crate) fn dash(&self) -> bool {
        self.screen.and_then(|k| self.base.screens.get(k)).is_some_and(|s| !s.1.contains("form "))
    }

    /// Un pezzo di cruscotto dalle parole: il campo nominato (il nome più lungo che compare), «per X» = gruppo,
    /// un numero = obiettivo, «dove …» = condizione (`Campo = valore`), «Etichetta: …» = titolo del pezzo.
    pub(crate) fn add_widget(&mut self, k: usize, phrase: &str) {
        let Some(s) = self.screen.filter(|&s| s < self.base.screens.len()) else { return };
        let (lab, body) = phrase.split_once(':').map_or((phrase.trim(), phrase.trim()), |(a, b)| (a.trim(), b.trim()));
        let (body, cond) = body.split_once(" dove ").map_or((body, ""), |(a, b)| (a, b.trim()));
        let low = body.to_lowercase();
        let (head, group) = low.split_once(" per ").map_or((low.as_str(), ""), |(a, b)| (a, b.trim()));
        // Campo (il nome più lungo nominato) e la sua tabella; se nessun campo, una tabella nominata.
        let mut best: Option<(usize, usize)> = None;
        for (t, tb) in self.base.tables.iter().enumerate() {
            for (f, fd) in tb.fields.iter().enumerate() {
                let n = fd.name.to_lowercase();
                if head.contains(&n) && best.is_none_or(|(bt, bf)| self.base.tables[bt].fields[bf].name.len() < n.len()) {
                    best = Some((t, f));
                }
            }
        }
        let table = self.base.tables.iter().position(|tb| head.contains(&tb.name.to_lowercase()));
        let t = best.map(|b| b.0).or(table);
        let field = best.map(|(t, f)| self.base.tables[t].fields[f].name.clone());
        let gf = t.and_then(|t| self.base.tables[t].fields.iter().find(|f| !group.is_empty() && group.starts_with(&f.name.to_lowercase())).map(|f| f.name.clone()));
        let goal = body.split_whitespace().find_map(|w| w.replace('.', "").parse::<f64>().ok());
        let w = if cond.is_empty() { String::new() } else { format!(" where {cond}") };
        let sum = field.as_ref().map_or_else(|| format!("count {}", t.map_or("", |t| self.base.tables[t].name.as_str())), |f| format!("sum({f})"));
        let el = match (k, t) {
            (7, _) => format!("text {phrase}"),
            (_, None) => {
                self.note(format!("non trovo un campo o una tabella in «{phrase}»"));
                return;
            }
            (0, _) => format!("tile {lab}|{sum}{w}"),
            (4, _) => format!("half gauge {lab}|{sum} of {}{w}", goal.unwrap_or(0.0)),
            (2, Some(t)) => match self.base.tables[t].fields.iter().find(|f| f.kind == Kind::Date) {
                Some(d) => format!("half trend {} by {}", field.clone().unwrap_or_else(|| self.base.tables[t].name.clone()), d.name),
                None => {
                    self.note(format!("«{}» non ha una data per l'andamento", self.base.tables[t].name));
                    return;
                }
            },
            (5, Some(t)) => format!("table {}", self.base.tables[t].name),
            (1 | 3 | 6, Some(t)) => {
                // Una vista nuova col nome del pezzo: gruppo e somma, o la classifica per il campo.
                let f = field.clone().unwrap_or_default();
                let src = match (k, &gf) {
                    (6, _) => format!("sort: -{f}{}", if cond.is_empty() { String::new() } else { format!("\nwhere: {cond}") }),
                    (_, Some(g)) => format!("group: {g}\ncalc: sum({f}){}", if cond.is_empty() { String::new() } else { format!("\nwhere: {cond}") }),
                    _ => {
                        self.note(format!("per le barre scrivi «… per Campo»: «{phrase}»"));
                        return;
                    }
                };
                let tb = &mut self.base.tables[t];
                if let Some(v) = tb.views.iter_mut().find(|v| v.0 == lab) {
                    v.1 = src;
                } else {
                    tb.views.push((String::from(lab), src));
                }
                format!("half {} {lab}|{f}", ["", "chart", "", "stack", "", "", "list"][k])
            }
            _ => return,
        };
        self.snap();
        let (_, _, mut els) = self.pieces().unwrap_or_default();
        els.push(el.clone());
        self.set_pieces(s, "", &els);
        let name = self.base.screens[s].0.clone();
        self.note(format!("posato «{lab}» in «{name}»: {}", el.split(' ').find(|w| !matches!(*w, "half" | "third" | "quarter")).unwrap_or("")));
    }

    /// Sposta l'elemento `i` al posto `j` (trascinamento o frecce): cambia solo il davanti.
    pub fn move_piece(&mut self, i: usize, j: usize) {
        let Some((s, t, mut f)) = self.pieces().filter(|p| i < p.2.len() && j < p.2.len() && i != j) else { return };
        self.snap();
        let e = f.remove(i);
        f.insert(j, e);
        self.set_pieces(s, &t, &f);
        self.piece = Some(j);
    }

    /// Frecce, Canc ed Esc sull'elemento scelto.
    pub(crate) fn piece_key(&mut self, b: u32) -> bool {
        let (Some(i), Some((s, t, mut f))) = (self.piece, self.pieces()) else { return false };
        match b {
            K_UP | K_LEFT => self.move_piece(i, i.saturating_sub(1)),
            K_DOWN | K_RIGHT => self.move_piece(i, (i + 1).min(f.len().saturating_sub(1))),
            27 => self.piece = None,
            K_DEL | 8 if i < f.len() => {
                // Si toglie dalla schermata; il dato resta nella tabella.
                self.snap();
                let e = f.remove(i);
                self.set_pieces(s, &t, &f);
                self.piece = None;
                self.note(format!("tolto «{e}» da «{}» (il dato resta)", self.base.screens[s].0));
            }
            _ => return false,
        }
        true
    }

    /// Lasciato il tasto del mouse: se si trascinava un elemento su un altro, prende il suo posto.
    pub fn drop_at(&mut self, x: i32, y: i32) -> bool {
        let under = self.hits.iter().rev().find(|(r, _)| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]).map(|h| h.1.clone());
        if let Some((t, r)) = self.drag.take() {
            return self.drop_strip(t, r, under);
        }
        let Some(i) = self.piece.filter(|_| self.officina) else { return false };
        let j = under.and_then(|h| match h {
            Hit::Piece(j) => Some(j),
            _ => None,
        });
        match j {
            Some(j) if j != i => {
                self.move_piece(i, j);
                true
            }
            _ => false,
        }
    }

    /// Striscia lasciata: su un giorno o su una striscia di un altro giorno prende quel giorno; lasciata dov'era
    /// si apre la scena. Il Filo annota lo spostamento.
    fn drop_strip(&mut self, t: usize, r: usize, under: Option<Hit>) -> bool {
        let Some(k) = self.base.tables[t].fields.iter().position(|f| matches!(&f.kind, Kind::Link(n) if self.base.table(n).is_some_and(|d| self.base.tables[d].fields.iter().any(|x| x.kind == Kind::Date)))) else { return false };
        let day = match under {
            Some(Hit::Day(id)) => Some(if id == 0 { String::new() } else { format!("{id}") }),
            Some(Hit::Strip(t2, r2)) if t2 == t && r2 != r => Some(self.base.tables[t].rows[r2].cells[k].clone()),
            Some(Hit::Strip(..)) => return self.click_hit(Hit::Go(t, r)),
            _ => None,
        };
        let Some(day) = day.filter(|d| *d != self.base.tables[t].rows[r].cells[k]) else { return false };
        self.snap();
        self.base.tables[t].rows[r].cells[k] = day;
        let dove = self.base.value(t, r, k).map(|v| show(&v)).filter(|s| !s.is_empty()).unwrap_or_else(|| String::from("da fissare"));
        let scena = String::from(self.base.tables[t].title(r));
        self.note(format!("spostata «{scena}» in {dove}"));
        true
    }

    /// Dove eri rimasto: la schermata nominata per ultima nel Filo (o l'ultima fatta).
    pub fn resume(&mut self) {
        let sc = &self.base.screens;
        self.screen = self.base.filo.iter().rev().find_map(|(_, s)| sc.iter().position(|(n, _)| s.contains(&format!("«{n}»")))).or(sc.len().checked_sub(1));
    }

    pub(crate) fn note(&mut self, s: String) {
        let when = if self.today.is_empty() { String::from("oggi") } else { self.today.clone() };
        self.base.filo.push((when, s));
    }

    /// Nuova schermata vuota col suo nome: la tabella si deduce dal nome.
    pub(crate) fn new_screen(&mut self, name: &str) {
        self.snap();
        let t = tabella_della(name);
        self.base.screens.push((name.into(), if is_dash(name) { String::new() } else { format!("form {t}:") }));
        self.screen = Some(self.base.screens.len() - 1);
        self.note(format!("fatto: nuova schermata «{name}»"));
    }

    /// Posa un elemento (`k` in `ELEMENTI`) col nome scritto, poi deduce il dietro.
    pub(crate) fn add_element(&mut self, k: usize, name: &str) {
        if self.dash() {
            return self.add_widget(k, name);
        }
        let Some(s) = self.screen.filter(|&s| s < self.base.screens.len()) else { return };
        let Some((t, mut fields)) = form_of(&self.base.screens[s].1) else { return };
        self.snap();
        let name = if k == 7 && !name.contains('[') {
            let (n, cols) = name.split_once(':').unwrap_or(("Righe", name));
            format!("{}[{}]", n.trim(), cols.trim())
        } else {
            String::from(name)
        };
        fields.push(name.clone());
        self.base.screens[s].1 = format!("form {t}: {}", fields.join(", "));
        self.note(format!("posato «{name}» in «{}»", self.base.screens[s].0));
        let refs: Vec<&str> = fields.iter().map(String::as_str).collect();
        let (fatto, domande) = deduci(&mut self.base, &t, &refs);
        // Il tipo dell'elemento vale quando il nome non dice niente (Casella e Riga ripetuta non impongono).
        let forced = match k {
            1 | 6 => Some(Kind::Num),
            2 => Some(Kind::Date),
            3 => Some(Kind::Bool),
            4 => Some(Kind::Choice(Vec::new())),
            5 => Some(Kind::Long),
            _ => None,
        };
        if let (Some(kind), Some(ti)) = (forced, self.base.table(&t)) {
            if let Some(f) = self.base.tables[ti].field(&name).filter(|&f| self.base.tables[ti].fields[f].kind == Kind::Text) {
                self.base.tables[ti].fields[f].kind = kind;
            }
        }
        for f in fatto {
            self.note(format!("fatto: {f}"));
        }
        self.domande.extend(domande);
    }

    pub(crate) fn answer_q(&mut self, i: usize, c: usize) {
        if i >= self.domande.len() {
            return;
        }
        self.snap();
        let d = self.domande.remove(i);
        match rispondi(&mut self.base, &d, c) {
            Some(s) => self.note(s),
            None => self.note(format!("deciso: {} si scrive", d.campo)),
        }
    }

    pub(crate) fn paint_officina(&mut self, o: &mut Vec<u8>, w: i32, h: i32, fs: i32) {
        let (lw, rw) = (fs * 13, fs * 21);
        // Sinistra: schermate ed elementi.
        rect(o, [0, 0, lw, h], 0, SIDEBAR);
        let (x, iw, rh) = (10, lw - 20, fs * 2 + 4);
        let mut y = 14;
        label(o, x + 6, y, iw, fs - 2, ACCENT, 1, "SCHERMATE");
        y += fs * 2;
        for k in 0..self.base.screens.len() {
            let on = self.screen == Some(k) && !self.map;
            if on {
                rect(o, [x, y, iw, rh], 8, PICK);
            }
            user(o, x + 10, y + (rh - fs * 5 / 4) / 2, iw - 20, fs, TEXT, on as u8, &self.base.screens[k].0);
            self.hits.push(([x, y, iw, rh], Hit::Screen(k)));
            y += rh;
        }
        label(o, x + 10, y + (rh - fs * 5 / 4) / 2, iw, fs, ACCENT, 0, "+ Nuova schermata");
        self.hits.push(([x, y, iw, rh], Hit::NewScreen));
        y += rh;
        if self.map {
            rect(o, [x, y, iw, rh], 8, PICK);
        }
        label(o, x + 10, y + (rh - fs * 5 / 4) / 2, iw, fs, ACCENT, self.map as u8, "Mappa del programma");
        self.hits.push(([x, y, iw, rh], Hit::Map));
        y += rh + 14;
        let dash = self.dash();
        label(o, x + 6, y, iw, fs - 2, ACCENT, 1, if dash { "PEZZI DEL CRUSCOTTO" } else { "ELEMENTI" });
        y += fs * 2;
        for (i, e) in (if dash { PEZZI } else { ELEMENTI }).iter().enumerate() {
            rect(o, [x, y, iw, rh - 4], 8, WINDOW);
            label(o, x + 10, y + (rh - 4 - fs * 5 / 4) / 2, iw - 20, fs - 1, TEXT, 0, e);
            self.hits.push(([x, y, iw, rh - 4], Hit::Element(i)));
            y += rh + 2;
        }
        // Centro: la schermata.
        let (cx, cw) = (lw, w - lw - rw);
        rect(o, [cx, 0, cw, h], 0, SOFT);
        let form = self.screen.and_then(|k| self.base.screens.get(k)).map(|s| (s.0.clone(), form_of(&s.1)));
        match form {
            _ if self.map => self.paint_map(o, [cx + 24, 24, cw - 48, h - 48], fs),
            Some((name, Some((t, fields)))) => self.paint_form(o, [cx + 30, 30, cw - 60, h - 60], fs, &name, &t, &fields),
            Some(_) => {
                let k = self.screen.unwrap_or(0);
                self.screen_view(o, [cx, 0, cw, h], fs, k);
                if self.base.screens[k].1.is_empty() {
                    label(o, cx + 24, h / 2, cw - 48, fs, TEXT3, 0, "Cruscotto vuoto: posa i pezzi a sinistra e scrivi cosa vuoi vedere.");
                }
            }
            _ => label(o, cx + 30, h / 2, cw - 60, fs, TEXT3, 0, "Nuova schermata a sinistra, poi posa gli elementi: il dietro si fa da sé."),
        }
        // Destra: il dietro, la domanda, il Filo.
        let rx = w - rw;
        rect(o, [rx, 0, rw, h], 0, WINDOW);
        rect(o, [rx, 0, 1, h], 0, SEP);
        let (x, iw) = (rx + 16, rw - 32);
        let mut y = 14;
        label(o, x, y, iw, fs - 2, ACCENT, 1, "DIETRO · SI FA DA SÉ");
        y += fs * 2;
        let t = form_of(self.screen.and_then(|k| self.base.screens.get(k)).map_or("", |s| s.1.as_str())).and_then(|f| self.base.table(&f.0));
        let mut shown = Vec::new();
        if let Some(t) = t {
            shown.push(t);
            let name = &self.base.tables[t].name;
            shown.extend((0..self.base.tables.len()).filter(|&o| self.base.tables[o].fields.iter().any(|f| f.kind == Kind::Link(name.clone()))));
        }
        for t in shown {
            let tb = &self.base.tables[t];
            user(o, x, y, iw, fs, TEXT, 1, &tb.name);
            y += fs * 2;
            for f in &tb.fields {
                if y > h / 2 + fs * 4 {
                    break;
                }
                user(o, x + 8, y, iw / 2, fs - 1, TEXT, 0, &f.name);
                label(o, x, y, iw, fs - 2, TEXT3, 2 | 4, &kind_name(&f.kind));
                y += fs * 3 / 2 + 4;
            }
            y += 8;
        }
        if let Some(d) = self.domande.first().cloned() {
            let lines = wrap(&d.testo, ((iw - 24) * 5 / (fs * 3)).max(10) as usize);
            let ch = fs * 5 + 20 + lines.len() as i32 * (fs * 3 / 2);
            rect(o, [x - 2, y - 2, iw + 4, ch + 4], 12, ACCENT);
            rect(o, [x, y, iw, ch], 10, WINDOW);
            label(o, x + 12, y + 8, iw - 24, fs, TEXT, 1, "Una domanda");
            for (i, l) in lines.iter().enumerate() {
                user(o, x + 12, y + fs * 2 + 6 + i as i32 * (fs * 3 / 2), iw - 24, fs - 1, TEXT2, 0, l);
            }
            let bw = (iw - 36) / 2;
            for (c, s) in d.scelte.iter().enumerate().rev() {
                let bx = x + 12 + (1 - c as i32) * (bw + 12);
                let by = y + ch - fs * 2 - 12;
                rect(o, [bx, by, bw, fs * 2], 10, if c == 1 { ACCENT } else { SOFT });
                label(o, bx + 10, by + (fs * 2 - fs * 5 / 4) / 2, bw - 20, fs - 1, if c == 1 { WINDOW } else { TEXT }, 1, s);
                self.hits.push(([bx, by, bw, fs * 2], Hit::Answer(c)));
            }
            y += ch + 16;
        }
        label(o, x, y, iw, fs - 2, ACCENT, 1, "IL FILO");
        y += fs * 2;
        for (when, s) in self.base.filo.iter().rev() {
            if y > h - fs * 2 {
                break;
            }
            let (c, s) = match s.strip_prefix("nota: ") {
                Some(n) => (ACCENT, n),
                None => (TEXT2, s.strip_prefix("fatto: ").unwrap_or(s)),
            };
            user(o, x, y, iw, fs - 2, c, 0, &format!("{} · {s}", when.get(5..).unwrap_or(when)));
            y += fs * 3 / 2 + 2;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_form(&mut self, o: &mut Vec<u8>, r: [i32; 4], fs: i32, name: &str, t: &str, fields: &[String]) {
        let fw = r[2].min(fs * 40);
        let x0 = r[0] + (r[2] - fw) / 2;
        let ti = self.base.table(t);
        let mut y = r[1];
        rect(o, [x0 - 1, y - 1, fw + 2, fs * 3 + 2], 12, SEP);
        rect(o, [x0, y, fw, fs * 3], 12, WINDOW);
        user(o, x0 + 16, y + (fs * 3 - fs * 5 / 4) / 2, fw - 32, fs + 1, TEXT, 1, name);
        y += fs * 3 + 10;
        let cw = (fw - 12) / 2;
        let (mut col, mut row_y) = (0, y);
        for (pi, f) in fields.iter().enumerate() {
            let edge = if self.piece == Some(pi) { ACCENT } else { SEP };
            if let Some((n, cols)) = f.split_once('[') {
                if col == 1 {
                    row_y += fs * 4 + 8;
                    col = 0;
                }
                let cols: Vec<&str> = cols.trim_end_matches(']').split(',').map(str::trim).collect();
                label(o, x0, row_y, fw, fs - 2, TEXT3, 4, n.trim());
                let ty = row_y + fs * 3 / 2;
                rect(o, [x0 - 2, ty - 2, fw + 4, fs * 4 + 4], 11, edge);
                self.hits.push(([x0, row_y, fw, ty - row_y + fs * 4], Hit::Piece(pi)));
                rect(o, [x0, ty, fw, fs * 4], 10, WINDOW);
                let ww = fw / cols.len().max(1) as i32;
                for (i, c) in cols.iter().enumerate() {
                    user(o, x0 + 12 + i as i32 * ww, ty + 6, ww - 16, fs - 2, TEXT3, 1, c);
                }
                label(o, x0 + 12, ty + fs * 2 + 6, fw, fs - 1, TEXT3, 0, "+ riga");
                row_y = ty + fs * 4 + 14;
                continue;
            }
            let x = x0 + col * (cw + 12);
            user(o, x, row_y, cw, fs - 2, TEXT3, 0, f);
            let by = row_y + fs * 3 / 2;
            let v = ti.and_then(|t| Some((t, self.base.tables[t].field(f)?))).filter(|(t, _)| !self.base.tables[*t].rows.is_empty()).and_then(|(t, k)| self.base.value(t, 0, k)).map(|v| show(&v));
            rect(o, [x - 2, by - 2, cw + 4, fs * 2 + 8], 10, edge);
            self.hits.push(([x, row_y, cw, by - row_y + fs * 2 + 4], Hit::Piece(pi)));
            rect(o, [x, by, cw, fs * 2 + 4], 8, WINDOW);
            user(o, x + 10, by + (fs * 2 + 4 - fs * 5 / 4) / 2, cw - 20, fs, if v.is_some() { TEXT } else { TEXT3 }, 0, v.as_deref().unwrap_or("…"));
            col = 1 - col;
            if col == 0 {
                row_y += fs * 4 + 8;
            }
        }
    }
}

/// Tabelle di una schermata o di una regola: quelle nominate; se nessuna, quella con più campi nominati.
pub fn tables_in(b: &Base, src: &str) -> Vec<usize> {
    let words: Vec<&str> = src.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let named: Vec<usize> = (0..b.tables.len()).filter(|&t| words.contains(&b.tables[t].name.as_str())).collect();
    if !named.is_empty() {
        return named;
    }
    let score = |t: usize| b.tables[t].fields.iter().filter(|f| words.contains(&f.name.as_str())).count();
    (0..b.tables.len()).filter(|&t| score(t) > 0).max_by_key(|&t| score(t)).into_iter().collect()
}

/// Riga di 2 px da `a` a `b` a gomito (giù, di lato, giù); tratteggiata se `dash`.
fn wire(o: &mut Vec<u8>, a: (i32, i32), b: (i32, i32), c: u8, dash: bool) {
    let mid = (a.1 + b.1) / 2;
    for [x, y, w, h] in [[a.0, a.1, 2, mid - a.1], [a.0.min(b.0), mid, (a.0 - b.0).abs() + 2, 2], [b.0, mid, 2, b.1 - mid]] {
        if !dash {
            rect(o, [x, y, w.max(2), h.max(2)], 0, c);
            continue;
        }
        let n = (w.max(h) / 8).max(1);
        for i in 0..n {
            let (dx, dy) = if w > h { (i * 8, 0) } else { (0, i * 8) };
            rect(o, [x + dx, y + dy, if w > h { 4 } else { 2 }, if w > h { 2 } else { 4 }], 0, c);
        }
    }
}

impl Gestionale {
    /// La mappa viva (§15): sopra le schermate, in mezzo i dati, sotto le regole; i fili fra loro.
    /// Tratteggiato quel che manca: schermate senza dati, tabelle che nessuna schermata mostra.
    fn paint_map(&mut self, o: &mut Vec<u8>, r: [i32; 4], fs: i32) {
        let b = &self.base;
        let bh = fs * 4;
        let rows = [(r[1] + fs * 2, b.screens.len()), (r[1] + r[3] / 2 - bh / 2, b.tables.len()), (r[1] + r[3] - bh - fs, b.rules.len())];
        let at = |row: usize, i: usize| {
            let n = rows[row].1.max(1) as i32;
            let bw = (r[2] / n - 12).min(fs * 13);
            let gap = (r[2] - bw * n) / (n + 1);
            [r[0] + gap + i as i32 * (bw + gap), rows[row].0, bw, bh]
        };
        for (k, t) in ["SCHERMATE", "DATI", "REGOLE"].iter().enumerate() {
            label(o, r[0], rows[k].0 - fs * 3 / 2, r[2], fs - 2, ACCENT, 1, t);
        }
        let scr: Vec<Vec<usize>> = b.screens.iter().map(|s| tables_in(b, &s.1)).collect();
        let rul: Vec<Vec<usize>> = b.rules.iter().map(|s| tables_in(b, &s.1)).collect();
        // Fili prima delle scatole.
        for (i, ts) in scr.iter().enumerate() {
            let a = at(0, i);
            for &t in ts {
                let c = at(1, t);
                wire(o, (a[0] + a[2] / 2, a[1] + bh), (c[0] + c[2] / 2, c[1]), ACCENT, false);
            }
        }
        for (i, ts) in rul.iter().enumerate() {
            let a = at(2, i);
            for &t in ts {
                let c = at(1, t);
                wire(o, (c[0] + c[2] / 2 + 6, c[1] + bh), (a[0] + a[2] / 2, a[1]), TEXT3, false);
            }
        }
        for (t, tb) in b.tables.iter().enumerate() {
            for f in &tb.fields {
                if let Kind::Link(n) = &f.kind {
                    if let Some(u) = b.table(n) {
                        let (a, c) = (at(1, t), at(1, u));
                        let y = a[1] + bh + fs + (t as i32 % 3) * 6;
                        let (x1, x2) = (a[0] + a[2] / 3, c[0] + c[2] * 2 / 3);
                        rect(o, [x1, a[1] + bh, 2, y - a[1] - bh], 0, SEP);
                        rect(o, [x1.min(x2), y, (x1 - x2).abs() + 2, 2], 0, SEP);
                        rect(o, [x2, c[1] + bh, 2, y - c[1] - bh], 0, SEP);
                    }
                }
            }
        }
        let mut boxes = Vec::new();
        for (i, s) in b.screens.iter().enumerate() {
            let n = form_of(&s.1).map_or(s.1.split(['\t', '\n']).count(), |f| f.1.len());
            boxes.push((at(0, i), s.0.clone(), format!("{n} {}", if n == 1 { "pezzo" } else { "pezzi" }), scr[i].is_empty(), Some(Hit::Screen(i))));
        }
        for (t, tb) in b.tables.iter().enumerate() {
            let shown = scr.iter().any(|v| v.contains(&t));
            boxes.push((at(1, t), tb.name.clone(), format!("{} campi · {} righe", tb.fields.len(), tb.rows.len()), !shown, None));
        }
        for (i, s) in b.rules.iter().enumerate() {
            let what = s.1.split(['\t', '\n']).nth(1).and_then(|a| a.split_whitespace().next()).unwrap_or("");
            boxes.push((at(2, i), s.0.clone(), String::from(what), rul[i].is_empty(), None));
        }
        for (bx, name, sub, missing, hit) in boxes {
            if missing {
                rect(o, bx, 8, SOFT);
                let [x, y, w, h] = bx;
                for (a, c) in [((x, y), (x + w, y)), ((x, y + h), (x + w, y + h)), ((x, y), (x, y + h)), ((x + w, y), (x + w, y + h))] {
                    wire(o, a, c, TEXT3, true);
                }
            } else {
                rect(o, [bx[0] - 1, bx[1] - 1, bx[2] + 2, bh + 2], 9, SEP);
                rect(o, bx, 8, WINDOW);
            }
            user(o, bx[0] + 10, bx[1] + 6, bx[2] - 20, fs, TEXT, 1, &name);
            user(o, bx[0] + 10, bx[1] + fs * 2 + 2, bx[2] - 20, fs - 2, TEXT3, 0, &sub);
            if let Some(h) = hit {
                self.hits.push((bx, h));
            }
        }
        if b.screens.is_empty() && b.tables.is_empty() {
            label(o, r[0], r[1] + r[3] / 2, r[2], fs, TEXT3, 0, "Il programma è vuoto: fai una schermata a sinistra.");
        }
    }
}

/// Testo a righe di `n` lettere, a parole intere.
pub(crate) fn wrap(s: &str, n: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in s.split(' ') {
        match out.last_mut() {
            Some(l) if l.chars().count() + w.chars().count() < n => {
                l.push(' ');
                l.push_str(w);
            }
            _ => out.push(w.into()),
        }
    }
    out
}

fn kind_name(k: &Kind) -> String {
    match k {
        Kind::Text => "testo".into(),
        Kind::Num => "numero".into(),
        Kind::Date => "data".into(),
        Kind::Bool => "sì/no".into(),
        Kind::Choice(_) => "scelta".into(),
        Kind::Link(t) => format!("→ {t}"),
        Kind::Formula(x) => format!("= {x}"),
        Kind::Long => "testo lungo".into(),
        Kind::Serial => "progressivo".into(),
        Kind::Rollup(x) => format!("Σ {x}"),
    }
}
