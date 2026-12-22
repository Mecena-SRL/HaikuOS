//! Officina (docs/costruttore.md §15): si disegna la schermata, il dietro nasce da solo (`haiku_archivio::deduci`).
//! Una schermata di Officina è una riga `screen` con l'elemento `form Tabella: Campo, Campo, Righe[A, B]`.
//! A sinistra schermate ed elementi, al centro la schermata, a destra il dietro, la domanda e il Filo.
use super::*;
use crate::draw::{label, rect, user};
use haiku_archivio::deduci::{deduci, rispondi};
use haiku_testo::{K_DEL, K_DOWN, K_LEFT, K_RIGHT, K_UP};
use haiku_testo::draw::{button, campo, occhiello, scelta, ACCENT, SEP, SOFT, S_FINESTRA, S_LEGAMI, S_PIU, TEXT, TEXT2, TEXT3, WINDOW};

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

    /// Tre posti (bibbia §7): schermate ed elementi, la schermata, il dietro col Filo. Dove non stanno a
    /// fianco i due laterali si aprono sopra (`Posti`).
    pub(crate) fn paint_officina(&mut self, o: &mut Vec<u8>, h: i32, fs: i32) {
        let [lw, rw] = self.posti.larghi(&self.m);
        let r = self.posti.opera(o, &self.m);
        self.paint_opera(o, r, fs);
        if lw > 0 {
            self.paint_lato(o, [0, 0, lw, h]);
        }
        if rw > 0 {
            self.paint_dietro(o, [self.m.w - rw, 0, rw, h], fs);
        }
        if let Some((k, col)) = self.posti.sopra(&self.m) {
            self.posti.velo(o, &self.m);
            self.hits.clear();
            if k == 0 { self.paint_lato(o, col) } else { self.paint_dietro(o, col, fs) }
        }
    }

    fn paint_lato(&mut self, o: &mut Vec<u8>, col: [i32; 4]) {
        let n = self.hits.len();
        let mut l = self.posti.barra(o, col, &self.m);
        l.occhiello(o, "Schermate");
        for (k, s) in self.base.screens.iter().enumerate() {
            let r = l.voce(o, (S_FINESTRA, 0), &s.0, "", 2 | (self.screen == Some(k) && !self.map) as u8);
            self.hits.push((r, Hit::Screen(k)));
        }
        let r = l.voce(o, (S_PIU, 0), "Nuova schermata", "", 0);
        self.hits.push((r, Hit::NewScreen));
        let r = l.voce(o, (S_LEGAMI, 0), "Mappa del programma", "", self.map as u8);
        self.hits.push((r, Hit::Map));
        let dash = self.dash();
        l.occhiello(o, if dash { "Pezzi del cruscotto" } else { "Elementi" });
        for (i, e) in (if dash { PEZZI } else { ELEMENTI }).iter().enumerate() {
            let r = l.voce(o, (S_PIU, 0), e, "", 0);
            self.hits.push((r, Hit::Element(i)));
        }
        self.posti.fine(o, l, &mut self.hits[n..]);
    }

    /// Quel che scorre finisce dove finisce l'isola.
    fn bordi(&self, o: &mut Vec<u8>, [x, y, w, h]: [i32; 4]) {
        rect(o, [x, 0, w, y], 0, WINDOW);
        rect(o, [x, y + h, w, self.m.h - y - h], 0, WINDOW);
    }

    fn paint_opera(&mut self, o: &mut Vec<u8>, r: [i32; 4], fs: i32) {
        let [x, y, w, h] = r;
        let form = self.screen.and_then(|k| self.base.screens.get(k)).map(|s| (s.0.clone(), form_of(&s.1)));
        let vuota = match form {
            _ if self.map => {
                self.paint_map(o, [x + 24, y + 18, w - 48, h - 36], fs);
                return self.bordi(o, r);
            }
            Some((name, Some((t, fields)))) => {
                self.paint_form(o, r, fs, &name, &t, &fields);
                return self.bordi(o, r);
            }
            Some(_) => {
                let k = self.screen.unwrap_or(0);
                self.screen_view(o, r, fs, k);
                self.bordi(o, r);
                if !self.base.screens[k].1.is_empty() {
                    return;
                }
                ("Il cruscotto è vuoto", "Posa un pezzo dalla barra laterale e scrivi cosa vuoi vedere.")
            }
            _ => ("Nessuna schermata", "Creane una e posa gli elementi: il dietro si fa da sé."),
        };
        // Larghezze a stima, per centrare: grassetto e corpo.
        let cw = |s: &str, f: i32, k: i32| (s.chars().count() as i32 * f * k / 100).min(w - 32);
        let (a, b) = (cw(vuota.0, fs + 3, 56), cw(vuota.1, fs, 46));
        label(o, x + (w - a) / 2, y + h / 2 - fs * 2, w - 32, fs + 3, TEXT, 1, vuota.0);
        label(o, x + (w - b) / 2, y + h / 2 + 4, w - 32, fs, TEXT2, 0, vuota.1);
        if self.screen.is_none() {
            let bt = [x + (w - fs * 12) / 2, y + h / 2 + fs * 2 + 10, fs * 12, self.m.riga()];
            button(o, bt, true, "Nuova schermata");
            self.hits.push((bt, Hit::NewScreen));
        }
    }

    /// Il dietro, la domanda, il Filo.
    fn paint_dietro(&mut self, o: &mut Vec<u8>, col: [i32; 4], fs: i32) {
        let [x, mut y, iw, ih] = self.posti.aspetto(o, col, &self.m);
        let (h, nota) = (y + ih, fs * 85 / 100);
        let src = self.screen.and_then(|k| self.base.screens.get(k)).map_or("", |s| s.1.as_str());
        // Un cruscotto non ha un modulo: dietro ci sono le tabelle che nomina.
        let mut shown = if src.is_empty() { Vec::new() } else { tables_in(&self.base, src) };
        if let Some(t) = form_of(src).and_then(|f| self.base.table(&f.0)) {
            let name = &self.base.tables[t].name;
            shown = Vec::from([t]);
            shown.extend((0..self.base.tables.len()).filter(|&o| self.base.tables[o].fields.iter().any(|f| f.kind == Kind::Link(name.clone()))));
        }
        y -= 6;
        // Per prima la domanda: aspetta una risposta.
        if let Some(d) = self.domande.first().cloned() {
            occhiello(o, [x, y, iw - 30, nota * 2], "Una domanda");
            y += nota * 2 + 8;
            let (lh, bh) = (fs * 3 / 2, self.m.riga() - 4);
            let lines = wrap(&d.testo, ((iw - 24) * 19 / (fs * 10)).max(10) as usize);
            let ch = 12 + lines.len() as i32 * lh + 10 + bh + 12;
            rect(o, [x, y, iw, ch], 8, SEP);
            rect(o, [x + 1, y + 1, iw - 2, ch - 2], 7, WINDOW);
            for (i, l) in lines.iter().enumerate() {
                user(o, x + 12, y + 12 + lh * i as i32, iw - 24, fs, TEXT, 0, l);
            }
            let bw = (iw - 32) / 2;
            for (c, s) in d.scelte.iter().enumerate().rev() {
                let b = [x + 12 + (1 - c as i32) * (bw + 8), y + ch - bh - 12, bw, bh];
                button(o, b, c == 1, s);
                self.hits.push((b, Hit::Answer(c)));
            }
            y += ch + 18;
        }
        let vuoto = shown.is_empty();
        if !vuoto {
            occhiello(o, [x, y, iw - 30, nota * 2], "Il dietro, fatto da sé");
            y += nota * 2 + 8;
        }
        // Sotto restano sempre almeno quattro righe del Filo.
        let fine = h - nota * 9;
        for t in shown {
            if y > fine - fs * 2 {
                break;
            }
            let tb = &self.base.tables[t];
            user(o, x, y, iw, fs, TEXT, 1, &tb.name);
            y += fs * 2;
            for f in &tb.fields {
                if y > fine {
                    break;
                }
                user(o, x, y, iw / 2, fs, TEXT2, 0, &f.name);
                label(o, x + iw / 2, y, iw / 2, fs, TEXT, 2 | 4, &kind_name(&f.kind));
                y += fs * 3 / 2 + 4;
            }
            y += 10;
        }
        if vuoto && self.base.filo.is_empty() {
            label(o, x, y, iw - 30, fs, TEXT3, 0, "Qui il dietro e il Filo.");
        }
        if !self.base.filo.is_empty() {
            occhiello(o, [x, y, iw - 30, nota * 2], "Il Filo");
        }
        y += nota * 2 + 4;
        for (when, s) in self.base.filo.iter().rev() {
            if y > h - nota * 3 / 2 {
                break;
            }
            let (c, s) = match s.strip_prefix("nota: ") {
                Some(n) => (ACCENT, n),
                None => (TEXT2, s.strip_prefix("fatto: ").unwrap_or(s)),
            };
            user(o, x, y, iw, nota, c, 0, &format!("{} · {s}", when.get(5..).unwrap_or(when)));
            y += nota * 3 / 2 + 4;
        }
    }

    /// La schermata è un foglio di carta coi campi veri del sistema; il pezzo scelto ha il velo e il filo
    /// di luce, come un file.
    fn paint_form(&mut self, o: &mut Vec<u8>, r: [i32; 4], fs: i32, name: &str, t: &str, fields: &[String]) {
        let stretto = r[2] < 460;
        let (nota, ch, m) = (fs * 85 / 100, self.m.riga(), if stretto { 16 } else { 28 });
        let fw = (r[2] - if stretto { 24 } else { 56 }).min(fs * 44);
        let (x0, cima, iw) = (r[0] + (r[2] - fw) / 2, r[1] + if stretto { 12 } else { 24 }, fw - m * 2);
        // Alto quanto serve; se non ci sta, la rotella lo scorre.
        let y0 = cima - self.scroll;
        let ti = self.base.table(t);
        let (x0i, cols) = (x0 + m, if iw < 300 { 1 } else { 2 });
        let cw = (iw - 16 * (cols - 1)) / cols;
        // Etichetta, campo e aria fra due pezzi.
        let alto = nota * 3 / 2 + ch;
        let mut f_o = Vec::new();
        let mut hits = Vec::new();
        user(&mut f_o, x0i, y0 + m - 4, iw, fs * 3 / 2, TEXT, 1, name);
        let (mut col, mut y) = (0, y0 + m + fs * 3);
        for (pi, f) in fields.iter().enumerate() {
            let on = self.piece == Some(pi);
            if let Some((n, c)) = f.split_once('[') {
                if col > 0 {
                    (col, y) = (0, y + alto + 14);
                }
                let c: Vec<&str> = c.trim_end_matches(']').split(',').map(str::trim).collect();
                let z = [x0i - 8, y - 6, iw + 16, nota * 3 / 2 + ch * 2 + 12];
                if z[1] >= 0 {
                scelta(&mut f_o, z, on);
            }
                hits.push((z, Hit::Piece(pi)));
                label(&mut f_o, x0i, y, iw, nota, TEXT3, 4, n.trim());
                let ty = y + nota * 3 / 2;
                rect(&mut f_o, [x0i, ty, iw, ch], 8, SOFT);
                let ww = (iw - 12) / c.len().max(1) as i32;
                for (i, c) in c.iter().enumerate() {
                    user(&mut f_o, x0i + 12 + i as i32 * ww, ty + (ch - nota * 5 / 4) / 2, ww - 12, nota, TEXT2, 1, c);
                }
                label(&mut f_o, x0i + 12, ty + ch + (ch - fs * 5 / 4) / 2, iw, fs, ACCENT, 0, "+ Nuova riga");
                y = z[1] + z[3] + 14;
                continue;
            }
            let x = x0i + col * (cw + 16);
            let z = [x - 8, y - 6, cw + 16, alto + 14];
            if z[1] >= 0 {
                scelta(&mut f_o, z, on);
            }
            hits.push((z, Hit::Piece(pi)));
            user(&mut f_o, x, y, cw, nota, TEXT3, 0, f);
            let v = ti.and_then(|t| Some((t, self.base.tables[t].field(f)?))).filter(|(t, _)| !self.base.tables[*t].rows.is_empty()).and_then(|(t, k)| self.base.value(t, 0, k)).map(|v| show(&v));
            if y >= 0 {
                campo(&mut f_o, [x, y + nota * 3 / 2, cw, ch], false, false, v.as_deref().unwrap_or(""), "…");
            }
            col = (col + 1) % cols;
            if col == 0 {
                y += alto + 14;
            }
        }
        let fondo = y + if col > 0 { alto + 14 } else { 0 } + m - 14;
        let alt = fondo - y0;
        let resto = (alt + (cima - r[1]) * 2 - r[3]).max(0);
        if self.scroll > resto {
            self.scroll = resto;
            return self.paint_form(o, r, fs, name, t, fields);
        }
        rect(o, [x0 - 1, y0 - 1, fw + 2, alt + 2], 15, SEP);
        rect(o, [x0, y0, fw, alt], 14, WINDOW);
        o.extend(f_o);
        self.hits.extend(hits);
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
        // Nei fogli bassi la mappa tiene la sua altezza e scorre.
        let r = [r[0], r[1], r[2], r[3].max(fs * 22)];
        self.scroll = self.scroll.min((r[3] + 48 - self.m.h).max(0));
        let r = [r[0], r[1] - self.scroll, r[2], r[3]];
        let b = &self.base;
        let bh = fs * 4;
        let rows = [(r[1] + fs * 2, b.screens.len()), (r[1] + r[3] / 2 - bh / 2, b.tables.len()), (r[1] + r[3] - bh - fs, b.rules.len())];
        let at = |row: usize, i: usize| {
            let n = rows[row].1.max(1) as i32;
            let bw = (r[2] / n - 12).min(fs * 13);
            let gap = (r[2] - bw * n) / (n + 1);
            [r[0] + gap + i as i32 * (bw + gap), rows[row].0, bw, bh]
        };
        for (k, t) in ["Schermate", "Dati", "Regole"].iter().enumerate() {
            if rows[k].0 >= fs * 2 {
                occhiello(o, [r[0], rows[k].0 - fs * 2, r[2], fs * 2], t);
            }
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
            boxes.push((at(0, i), s.0.clone(), quanti(n, "pezzo", "pezzi"), scr[i].is_empty(), Some(Hit::Screen(i))));
        }
        for (t, tb) in b.tables.iter().enumerate() {
            let shown = scr.iter().any(|v| v.contains(&t));
            boxes.push((at(1, t), tb.name.clone(), format!("{} · {}", quanti(tb.fields.len(), "campo", "campi"), quanti(tb.rows.len(), "riga", "righe")), !shown, None));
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

pub(crate) fn quanti(n: usize, uno: &str, tanti: &str) -> String {
    format!("{n} {}", if n == 1 { uno } else { tanti })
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
