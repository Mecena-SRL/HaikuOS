//! Disegno a comandi e dichiarazione di Documenti (formato di `desk/src/apps/iso.rs`).
use super::*;
use haiku_testo::draw::*;

/// Nomi degli stili di paragrafo, per titolo 0-3.
pub const STYLES: [&str; 4] = ["Testo normale", "Titolo 1", "Titolo 2", "Titolo 3"];

/// Parte di `r` dentro `v` (i comandi non sanno andare sotto lo zero).
fn clip(r: [i32; 4], v: [i32; 4]) -> [i32; 4] {
    let (x, y) = (r[0].max(v[0]), r[1].max(v[1]));
    [x, y, (r[0] + r[2]).min(v[0] + v[2]) - x, (r[1] + r[3]).min(v[1] + v[3]) - y]
}

impl Carta {
    /// Comandi di disegno dell'area: pagine, testo, selezione, cursore, struttura, barra
    /// degli strumenti in alto e barra di ricerca in fondo.
    pub fn paint(&mut self, o: &mut Vec<u8>) {
        o.clear();
        self.btns.clear();
        self.layout();
        self.clamp_scroll();
        self.figure.clear();
        let v = self.view();
        let (pw, ph, _) = self.page();
        let paged = self.paged();
        rect(o, v, 0, if paged { SIDEBAR } else { WINDOW });
        if paged {
            let px = self.page_x();
            for i in 0..self.npages {
                let y = v[1] + self.page_top(i) - self.scroll;
                if y < v[1] + v[3] && y + ph > v[1] {
                    rect(o, clip([px - 1, y - 1, pw + 2, ph + 2], v), 0, SEP);
                    rect(o, clip([px, y, pw, ph], v), 0, WINDOW);
                }
            }
        }
        self.paint_bordi(o, v);
        self.prima_delle_note();
        self.paint_text(o, v);
        self.paint_nota(o, v);
        self.paint_indirizzo(o);
        self.t.paint_bar(o, self.tb_h());
        self.strumenti = o.len();
        self.paint_tools(o);
        let col = [0, v[1], v[0], v[3]];
        if self.t.posti.pagina == note::PAGINA {
            self.paint_commenti(o, col);
        } else {
            self.t.paint_lato(o, col);
        }
    }

    fn paint_text(&mut self, o: &mut Vec<u8>, v: [i32; 4]) {
        let tx = self.text_x();
        let sel = self.t.sel();
        let k = chars(&self.t.fields[0]);
        let find = self.t.finding() && k > 0;
        let qui = if find && self.t.on_hit() { sel.map(|s| s.0) } else { None };
        let cv = (self.t.focus.is_none() && !self.t.dorme && !self.scrive_nota() && self.scrive.is_none()).then(|| self.vis_of(self.t.cur));
        let first = self.vis_at(self.scroll);
        let mut hits = (usize::MAX, Vec::new());
        (self.scelta, self.t.sbaglio) = (None, None);
        // I fili delle tabelle, dall'inizio della riga che sta in cima.
        let cima = self.lay.get(first).map_or(0, |v| self.lay.partition_point(|u| u.row < v.row));
        for i in cima..self.lay.len() {
            if v[1] + self.lay[i].y - self.scroll >= v[1] + v[3] {
                break;
            }
            for [x, y, w, h] in self.riquadri(i) {
                let (x, y) = (tx + x, v[1] + y - self.scroll);
                for r in [[x, y, w, 1], [x, y + h - 1, w, 1], [x, y, 1, h], [x + w - 1, y, 1, h]] {
                    rect(o, clip(r, v), 0, SEP);
                }
            }
        }
        for i in first..self.lay.len() {
            let vi = self.lay[i];
            let y = v[1] + vi.y - self.scroll;
            if y >= v[1] + v[3] {
                break;
            }
            if y + vi.h <= v[1] || y < 0 {
                continue;
            }
            let len = chars(&self.t.lines[vi.row]);
            self.evidenzia(o, &vi, tx, y);
            let band = |s: &Self, o: &mut Vec<u8>, c0: usize, c1: usize, col: u8| {
                if c0 < c1 {
                    let x0 = tx + s.x_in(&vi, c0);
                    let x1 = if c1 > vi.b { tx + s.x_in(&vi, vi.b) + vi.size / 3 } else { tx + s.x_in(&vi, c1) };
                    rect(o, [x0, y, x1 - x0, vi.h], 0, col);
                }
            };
            if find {
                if hits.0 != vi.row {
                    hits = (vi.row, self.t.hits(vi.row));
                }
                for &c in &hits.1 {
                    band(self, o, c.max(vi.a), (c + k).min(vi.b), if qui == Some(at(vi.row, c)) { QUI } else { MARK });
                }
            }
            if let Some((sa, sb)) = sel.filter(|(sa, sb)| qui.is_none() && sa.row <= vi.row && vi.row <= sb.row) {
                let c0 = if vi.row == sa.row { sa.col } else { 0 };
                let c1 = if vi.row == sb.row { sb.col } else { len + 1 };
                let (c0, c1) = (c0.max(vi.a), c1.min(if vi.b == len { vi.b + 1 } else { vi.b }));
                band(self, o, c0, c1, PICK);
                if c0 < c1 {
                    let (x0, x1) = (tx + self.x_in(&vi, c0), tx + self.x_in(&vi, c1.min(vi.b)));
                    self.scelta = Some(unisci(self.scelta, [x0, y, x1 - x0, vi.h]));
                }
            }
            for n in self.t.sbagli(vi.row) {
                let (x0, x1) = (tx + self.x_in(&vi, n.da.max(vi.a)), tx + self.x_in(&vi, n.a.min(vi.b)));
                if n.da.max(vi.a) < n.a.min(vi.b) {
                    onda(o, x0, y + (vi.h + vi.size * 5 / 4) / 2, x1 - x0);
                    if self.t.tocca(vi.row, &n) {
                        self.t.sbaglio = Some(([x0, y, x1 - x0, vi.h], n));
                    }
                }
            }
            if vi.voce > 0 {
                self.paint_voce(o, &vi, tx, y);
            }
            self.paint_line(o, &vi, tx, y, qui.filter(|q| q.row == vi.row).map_or(0..0, |q| q.col..q.col + k));
            for (j, c) in self.t.lines[vi.row].chars().enumerate().skip(vi.a).take(vi.b - vi.a) {
                let Some((n, (w, h))) = figure::figura(c).and_then(|n| Some((n, self.misure(n)?))) else { continue };
                if self.t.m.cells {
                    line(o, tx + self.x_in(&vi, j), y, vi.size as u8, TEXT3, 0, u16::MAX, "▣");
                } else {
                    let r = [tx + self.x_in(&vi, j), y + vi.h - h - 4, w, h];
                    self.figure.push((n, at(vi.row, j), r));
                }
            }
            if cv == Some(i) {
                let x = tx + self.x_in(&vi, self.t.cur.col);
                let size = self.px(self.attr(), vi.base);
                let th = size * 5 / 4;
                self.colora_qui = [x, y, 1, vi.h];
                if self.t.m.cells {
                    // Nel terminale il cursore è una cella, con la lettera al rovescio.
                    let c = self.t.cur.col;
                    rect(o, [x, y, self.t.m.adv64 / 64, vi.h], 0, ACCENT);
                    let s: String = self.t.lines[vi.row].chars().skip(c).take(1).collect();
                    line(o, x, y, vi.size as u8, WINDOW, 0, u16::MAX, &s);
                } else {
                    let base = y + vi.su + (vi.h - vi.su - vi.size * 5 / 4) / 2 + (vi.size - size) * 97 / 100;
                    rect(o, [x, base - 1, 2, th + 2], 0, ACCENT);
                }
            }
        }
    }

    /// Testo di una riga a video, a pezzi con lo stesso segno (e a parole se giustificata); `qui` è
    /// l'occorrenza dove sei, d'inchiostro.
    fn paint_line(&self, o: &mut Vec<u8>, vi: &Vis, tx: i32, y: i32, qui: core::ops::Range<usize>) {
        let l: Vec<char> = self.t.lines[vi.row].chars().collect();
        let runs = &self.t.side.runs[vi.row];
        let ty = y + vi.su + (vi.h - vi.su - vi.size * 5 / 4) / 2;
        let mut a = vi.a;
        while a < vi.b {
            // Un titolo è già in grassetto: delle lettere conta solo il colore.
            let segno = |j: usize| runs.get(j).map_or(0, |&k| if vi.head { k & (RUN_C | RUN_X) | RUN_B } else { k & !RUN_N });
            let k = segno(a);
            let size = self.px(k, vi.base).min(255);
            let mut b = a + 1;
            let imm = |j: usize| figure::figura(l[j]).is_some() || nota_piede(l[j]).is_some();
            while b < vi.b && qui.contains(&b) == qui.contains(&a) && segno(b) == k && imm(b) == imm(a) && nota_piede(l[b]).is_none() && nota_piede(l[a]).is_none() && !(vi.gap > 0 && (l[b] == ' ') != (l[a] == ' ')) {
                b += 1;
            }
            let s: String = l[a..b].iter().collect();
            if let Some(n) = nota_piede(l[a]) {
                let n = format!("{}", self.richiamo(n));
                line(o, tx + self.x_in(vi, a), ty - size / 6, (size * 2 / 3) as u8, ACCENT, 0, u16::MAX, &n);
            }
            if !imm(a) && (!s.trim().is_empty() || k & (RUN_U | RUN_S) != 0) {
                let link = k & RUN_K != 0;
                let faccia = self.faccia(k, vi.head);
                if faccia > 2 {
                    o.extend_from_slice(&[26, (faccia - 3) as u8]);
                }
                let st = (k as u8 & 7) << 2 | [0, 32, 1].get(faccia).copied().unwrap_or(0) | if k & RUN_S != 0 { 64 } else { 0 } | (link as u8) << 4;
                let c = match self.t.side.tinta(k) {
                    _ if qui.contains(&a) => INCHIOSTRO,
                    Some(c) => {
                        tinta(o, c);
                        TINTA
                    }
                    None if link => ACCENT,
                    None => TEXT,
                };
                line(o, tx + self.x_in(vi, a), ty + (vi.size - size) * 97 / 100, size as u8, c, st, u16::MAX, &s);
            }
            a = b;
        }
        // Nel terminale i titoli si sottolineano nella riga sotto, come i titoli di Markdown.
        if self.t.m.cells && vi.head && vi.b >= chars(&self.t.lines[vi.row]) {
            let c = if self.t.side.tags[vi.row] & HEAD == 1 { "═" } else { "─" };
            let n = l[..vi.b].iter().rposition(|&c| c != ' ').map_or(0, |i| i + 1).saturating_sub(vi.a).max(1);
            line(o, tx + vi.x, ty + vi.h, vi.size.min(255) as u8, TEXT3, 0, u16::MAX, &c.repeat(n));
        }
    }

    /// Una riga del sommario: parole, puntini e pagina.
    fn paint_voce(&mut self, o: &mut Vec<u8>, vi: &Vis, tx: i32, y: i32) {
        let ty = y + (vi.h - vi.size * 5 / 4) / 2;
        let size = vi.size.min(255) as u8;
        let tw = self.page().0 - 2 * self.page().2;
        if vi.voce > self.t.lines.len() {
            return line(o, tx, ty, size, TEXT3, 0, u16::MAX, "Sommario: metti dei titoli nel documento");
        }
        let (livello, testo, pagina) = self.voce(vi.voce - 1);
        let largo = |s: &Self, t: &str| t.chars().map(|c| if s.t.m.cells { s.t.m.adv64 } else { s.cw(c, vi.size, false, 0) }).sum::<i32>() / 64;
        let (x, n) = ((livello as i32 - 1) * vi.size * 3 / 2, format!("{pagina}"));
        line(o, tx + x, ty, size, TEXT, 0, u16::MAX, &testo);
        let (da, a) = (x + largo(self, &testo) + 6, tw - largo(self, &n) - 6);
        let punto = largo(self, " .").max(1);
        if a > da {
            line(o, tx + da, ty, size, TEXT3, 0, u16::MAX, &" .".repeat(((a - da) / punto) as usize));
        }
        line(o, tx + tw - largo(self, &n), ty, size, TEXT, 0, u16::MAX, &n);
    }

    /// Pulsante piatto della barra, acceso col fondo tenue; `f` disegna il segno.
    fn tool(&mut self, o: &mut Vec<u8>, x: &mut i32, w: i32, on: bool, id: u16, f: impl Fn(&mut Vec<u8>, [i32; 4])) {
        let b = self.tb_h() - 8;
        if *x + w > self.fine {
            return self.altri.push(id);
        }
        let r = [*x, 4, w, b];
        if on {
            rect(o, r, 6, SOFT);
        }
        f(o, r);
        self.btns.push((r, id));
        *x += w + 2;
    }

    /// Barra degli strumenti come Writer: stile, grassetto, corsivo, sottolineato, allineamento,
    /// elenchi. Quelli che non ci stanno passano sotto i tre puntini, coi loro nomi.
    fn paint_tools(&mut self, o: &mut Vec<u8>) {
        let (m, h) = (self.t.m, self.tb_h());
        rect(o, [0, 0, m.w, h], 0, WINDOW);
        rect(o, [0, h - 1, m.w, 1], 0, SEP);
        let (b, fs) = (h - 8, m.fs);
        let tag = self.t.side.tags[self.t.cur.row];
        let style = STYLES[(tag & HEAD) as usize];
        let sw = if m.cells { (chars(style) as i32 + 4) * m.adv64 / 64 } else { fs * 9 };
        button(o, [6, 4, sw, b], false, style);
        line(o, 6 + sw - fs, 4 + (b - fs * 5 / 4) / 2, fs as u8, TEXT2, 0, u16::MAX, "▾");
        self.btns.push(([6, 4, sw, b], 80));
        let mut x = 6 + sw + 10;
        // Tutti: dieci strumenti e due stacchi; se no un posto è dei puntini.
        self.fine = m.w - 4 - if m.cells || x + 10 * (b + 2) + 14 <= m.w - 4 { 0 } else { b + 2 };
        self.altri.clear();
        let (k, cy) = (self.attr(), 4 + (b - fs * 5 / 4) / 2);
        for (i, s) in ["G", "C", "S"].iter().enumerate() {
            let st = [4u8, 8, 16][i];
            self.tool(o, &mut x, b, k & (1 << i) != 0, 44 + i as u16, |o, r| line(o, r[0] + r[2] / 2 - fs * 3 / 10, cy, fs as u8, TEXT, st, u16::MAX, s));
        }
        if m.cells {
            // Nel terminale i segni disegnati non si leggono: allineamento ed elenchi restano nel ☰.
            return self.paint_popup(o, sw, tag);
        }
        let colore = self.colore();
        self.tool(o, &mut x, b, false, COLORE, |o, r| {
            line(o, r[0] + r[2] / 2 - fs * 3 / 10, cy - 2, fs as u8, TEXT, 0, u16::MAX, "A");
            colore.into_iter().for_each(|c| tinta(o, c));
            rect(o, [r[0] + 6, r[1] + r[3] - 6, r[2] - 12, 3], 0, colore.map_or(TEXT, |_| TINTA));
        });
        x += 8;
        let al = (tag >> 2) & 3;
        for i in 0..4u8 {
            self.tool(o, &mut x, b, al == i, 47 + i as u16, |o, r| {
                let (w, lh) = (r[2] - 12, (r[3] - 8) / 4);
                for j in 0..4 {
                    let lw = if i == 3 || j % 2 == 0 { w } else { w * 3 / 5 };
                    let lx = r[0] + 6 + match i {
                        1 => (w - lw) / 2,
                        2 => w - lw,
                        _ => 0,
                    };
                    rect(o, [lx, r[1] + 5 + j * lh, lw, 2], 0, TEXT2);
                }
            });
        }
        x += 8;
        let (p, n) = prefix(&self.t.lines[self.t.cur.row]);
        for num in [false, true] {
            self.tool(o, &mut x, b, p > 0 && n.is_some() == num, if num { 52 } else { 51 }, |o, r| {
                let lh = (r[3] - 6) / 3;
                for j in 0..3 {
                    let y = r[1] + 4 + j * lh + lh / 2;
                    if num {
                        rect(o, [r[0] + 6, y - 2, 2, 5], 0, TEXT2);
                    } else {
                        circle(o, r[0] + 7, y, 2, TEXT2);
                    }
                    rect(o, [r[0] + 12, y - 1, r[2] - 18, 2], 0, TEXT2);
                }
            });
        }
        if !self.altri.is_empty() {
            let r = [x, 4, b, b];
            (-1..2).for_each(|i| circle(o, r[0] + b / 2 + i * 5, r[1] + b / 2, 1, TEXT));
            self.btns.push((r, ALTRI));
        }
        self.paint_popup(o, sw, tag);
    }

    /// Stili di paragrafo sotto il pulsante dello stile.
    fn paint_popup(&mut self, o: &mut Vec<u8>, sw: i32, tag: u8) {
        let (m, h, fs) = (self.t.m, self.tb_h(), self.t.m.fs);
        if self.popup {
            let (rh, w) = (m.lh + 8, sw + fs * 2);
            let r = [6 + self.dx, h, w, rh * 4 + 8];
            rect(o, [r[0] - 1, r[1] - 1, r[2] + 2, r[3] + 2], 7, SEP);
            rect(o, r, 6, WINDOW);
            for (i, s) in STYLES.iter().enumerate() {
                let y = h + 4 + i as i32 * rh;
                if i as u8 == tag & HEAD {
                    rect(o, [r[0] + 4, y, w - 8, rh], 4, SOFT);
                }
                label(o, r[0] + 12, y + (rh - fs * 5 / 4) / 2, 0, fs as u8, TEXT, (i > 0) as u8, s);
                self.btns.push(([r[0], y, w, rh], 40 + i as u16));
            }
        }
    }

    /// Dichiarazione: misure (record 6), ☰ (Modifica, Formato, Inserisci, Visualizza), verbi della
    /// zona libera e riga in fondo.
    pub fn declare(&mut self, o: &mut Vec<u8>) {
        o.clear();
        o.push(6);
        let (sel, undo, redo) = (self.t.sel().is_none() as u8, !self.t.can_undo() as u8, !self.t.can_redo() as u8);
        let (tag, k) = (self.t.side.tags[self.t.cur.row], self.attr());
        let (p, n) = prefix(&self.t.lines[self.t.cur.row]);
        let on = |b: bool| (b as u8) << 1;
        menu(o, "Modifica");
        item(o, 1, undo, "Ctrl Z", "Annulla");
        item(o, 2, redo, "Ctrl Y", "Ripeti");
        o.push(3);
        item(o, 3, sel, "Ctrl X", "Taglia");
        item(o, 4, sel, "Ctrl C", "Copia");
        item(o, 5, self.t.clip.is_empty() as u8, "Ctrl V", "Incolla");
        item(o, 6, 0, "Ctrl A", "Seleziona tutto");
        o.push(3);
        item(o, 10, 0, "Ctrl F", "Cerca…");
        item(o, 11, 0, "Ctrl H", "Sostituisci…");
        item(o, 12, 0, "F3", "Trova successivo");
        item(o, 13, 0, "Maiusc F3", "Trova precedente");
        item(o, 15, (self.t.case as u8) << 1, "", "Distingui maiuscole");
        o.push(3);
        item(o, CORREGGI, !self.t.rivede as u8, "Alt Invio", "Correggi");
        item(o, 32, (self.t.rivede as u8) << 1, "", "Segna gli sbagli");
        menu(o, "Formato");
        for (i, s) in STYLES.iter().enumerate() {
            item(o, 40 + i as u16, on(tag & HEAD == i as u8), &format!("Ctrl {i}"), s);
        }
        o.push(3);
        for (i, (key, s)) in [("Ctrl B", "Grassetto"), ("Ctrl I", "Corsivo"), ("Ctrl U", "Sottolineato")].iter().enumerate() {
            item(o, 44 + i as u16, on(k & (1 << i) != 0), key, s);
        }
        o.push(3);
        for (i, (key, s)) in [("Ctrl L", "A sinistra"), ("Ctrl E", "Al centro"), ("Ctrl R", "A destra"), ("Ctrl J", "Giustificato")].iter().enumerate() {
            item(o, 47 + i as u16, on((tag >> 2) & 3 == i as u8), key, s);
        }
        o.push(3);
        item(o, 51, on(p > 0 && n.is_none()), "Maiusc F12", "Elenco puntato");
        item(o, 52, on(n.is_some()), "F12", "Elenco numerato");
        item(o, COLORE, self.t.m.cells as u8, "", "Colore del testo…");
        o.push(3);
        item(o, 100, on(k & RUN_S != 0), "Ctrl Maiusc X", "Barrato");
        item(o, 101, 0, "Ctrl Maiusc .", "Ingrandisci il testo");
        item(o, 102, 0, "Ctrl Maiusc ,", "Rimpicciolisci il testo");
        item(o, 103, on(k & RUN_G == 0), "", "Grandezza normale");
        for (i, s) in ["Carattere normale", "Senza grazie", "Con le grazie", "Spaziatura fissa"].iter().enumerate() {
            item(o, 104 + i as u16, on((k & RUN_F) >> 17 == i as Segno && k & RUN_T == 0), "", s);
        }
        for (i, s) in self.famiglie.iter().enumerate() {
            item(o, 180 + i as u16, on(self.t.side.tipo_di(k) == Some(s)), "", s);
        }
        let l = self.t.side.runs[self.t.cur.row].first().map_or(0, |&k| (k & RUN_L) >> 23);
        for (i, s) in ["Interlinea singola", "Interlinea 1,15", "Interlinea 1,5", "Interlinea doppia"].iter().enumerate() {
            item(o, 110 + i as u16, on(l == i as Segno), "", s);
        }
        o.push(3);
        for (i, s) in ["Margini normali", "Margini stretti", "Margini larghi"].iter().enumerate() {
            item(o, 140 + i as u16, on(self.t.side.foglio & 3 == i as u8), "", s);
        }
        item(o, 143, on(self.t.side.foglio & 4 != 0), "", "Pagina orizzontale");
        o.push(3);
        item(o, 53, 0, "Ctrl M", "Cancella formattazione");
        menu(o, "Inserisci");
        item(o, 120, on(!self.t.side.testa.is_empty()), "", "Intestazione");
        item(o, 121, on(!self.t.side.piede.is_empty()), "", "Piè di pagina");
        item(o, 122, on(self.t.side.numeri), "", "Numeri di pagina");
        o.push(3);
        item(o, 57, self.t.m.cells as u8, "", "Immagine…");
        item(o, 150, 0, "Ctrl K", "Collegamento…");
        if self.link_qui().is_some() {
            item(o, 151, 0, "", "Apri collegamento");
            item(o, 152, 0, "", "Togli collegamento");
        }
        item(o, 153, 0, "Ctrl Alt F", "Nota a piè di pagina");
        item(o, 154, 0, "", "Sommario");
        item(o, 58, table::riga(&self.t.lines[self.t.cur.row]) as u8, "", "Tabella");
        if table::riga(&self.t.lines[self.t.cur.row]) {
            item(o, 90, 0, "", "Riga sotto");
            item(o, 91, 0, "", "Elimina riga");
            item(o, 92, 0, "", "Colonna a destra");
            item(o, 93, 0, "", "Elimina colonna");
            for (i, s) in ["Grafico a colonne", "Grafico a barre", "Grafico a linee", "Grafico a torta"].iter().enumerate() {
                item(o, 130 + i as u16, self.t.m.cells as u8, "", s);
            }
        }
        item(o, note::COMMENTA, (self.t.m.cells || self.t.lines[self.t.cur.row].trim().is_empty()) as u8, "Ctrl Alt M", "Commento");
        o.push(3);
        item(o, 60, 0, "Ctrl Invio", "Interruzione di pagina");
        item(o, 61, 0, "Ctrl Maiusc Invio", "Sezione · pagina successiva");
        item(o, 62, 0, "", "Sezione · continua");
        item(o, 63, (tag & BREAK == 0) as u8, "", "Rimuovi interruzione");
        menu(o, "Visualizza");
        self.t.posti.declare(o, &self.t.m);
        o.push(3);
        item(o, 71, on(self.paged()) | self.t.m.cells as u8, "", "Pagine");
        o.push(3);
        item(o, 72, 0, "Ctrl +", "Zoom avanti");
        item(o, 73, 0, "Ctrl -", "Zoom indietro");
        item(o, 74, on(self.zoom_now() == 100), "", "Zoom 100%");
        item(o, 75, on(self.zoom.is_none()), "", "Larghezza pagina");
        verb(o, 1, undo, 0, "Ctrl Z", "Annulla");
        verb(o, 2, redo, 1, "Ctrl Y", "Ripeti");
        if !self.t.cerca {
            verb(o, 10, 0, 2, "Ctrl F", "Cerca");
        }
        self.t.declare_cerca(o);
        if !self.t.m.cells {
            // Stile, B I U, colore, quattro allineamenti, due elenchi: come `paint_tools`.
            let (h, fs) = (self.tb_h(), self.t.m.fs);
            riga(o, 6, 4, fs * 9 + 24 + 10 * (h - 6), h - 8, h);
        }
        o.push(4);
        put_str(o, &self.status());
    }
}

/// Cerchio pieno (comando 4).
fn circle(o: &mut Vec<u8>, x: i32, y: i32, r: u8, c: u8) {
    if o.len() + 7 <= MAX_PAINT {
        o.push(4);
        nums(o, &[x, y]);
        o.extend_from_slice(&[r, c]);
    }
}
