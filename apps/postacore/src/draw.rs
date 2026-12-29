//! Disegno a comandi e dichiarazione, come `haiku_testo::draw`: l'app dice cosa, la scrivania
//! disegna con i suoi caratteri e colori.
use super::*;
use haiku_testo::draw::{filtro, *};

/// Le prime parole scritte da chi manda, su una riga.
fn assaggio(b: &str) -> String {
    let v: Vec<&str> = b.lines().filter(|l| !l.starts_with('>') && !l.trim().is_empty()).take(4).collect();
    v.join(" ")
}

/// Testo dell'utente in `w` coi puntini (`label`: bit 0 grassetto, 2 non tradotto, 3 adattato).
fn fit(o: &mut Vec<u8>, [x, y, w]: [i32; 3], fs: u8, c: u8, bold: bool, s: &str) {
    label(o, x, y, w.max(1), fs, c, 4 | 8 | bold as u8, cut(s, 255));
}

/// Testo dell'app a capo dentro `r` (comando 5); le righe citate (`>`) le smorza la scrivania.
fn para(o: &mut Vec<u8>, r: [i32; 4], c: u8, s: &str) {
    let s = cut(s, MAX_PAINT.saturating_sub(o.len() + 13).min(0xFFFF));
    if !s.is_empty() && r[2] > 0 && r[3] > 0 {
        o.push(5);
        nums(o, &r);
        o.extend_from_slice(&[0, c]);
        o.extend_from_slice(&(s.len() as u16).to_le_bytes());
        o.extend_from_slice(s.as_bytes());
    }
}

impl Posta {
    fn small(&self) -> u8 {
        (self.m.fs * 85 / 100) as u8
    }

    /// Alto del testo per centrarlo in una riga alta `h` che parte da `y`.
    fn ty(&self, y: i32, h: i32) -> i32 {
        y + (h - self.m.fs * 5 / 4) / 2
    }

    fn field(&self, o: &mut Vec<u8>, r: [i32; 4], t: &str, hint: &str, on: bool) {
        if r[3] < self.m.lh * 3 {
            return campo(o, r, on, false, t, hint);
        }
        // A più righe: lo tiene il sistema. Troppo lungo per un disegno, si scrive senza cursore mobile.
        if riquadro(o, r, on, t, hint) {
            return;
        }
        let k = 1 + on as i32;
        rect(o, r, 14, if on { ACCENT } else { SEP });
        rect(o, [r[0] + k, r[1] + k, r[2] - 2 * k, r[3] - 2 * k], 14 - k as u8, FIELD);
        // Il punto dove si scrive resta in vista, in fondo.
        let fits = ((r[3] - 8) / (self.m.fs * 3 / 2)).max(1) as usize;
        let mut s = String::from(t);
        let p = self.compose.as_ref().map_or(0, |c| c.punto).min(t.len());
        if on {
            s.insert(p, '|');
        }
        let riga = t[..p].matches('\n').count() + 1;
        let s: Vec<&str> = s.split('\n').skip(riga.saturating_sub(fits)).take(fits).collect();
        para(o, [r[0] + 14, self.ty(r[1], self.m.lh + 8), r[2] - 28, r[3] - 8], TEXT, &s.join("\n"));
    }

    fn folders(&mut self, o: &mut Vec<u8>, col: [i32; 4]) {
        let n = self.hits.len();
        let mut l = self.posti.barra(o, col, &self.m);
        l.occhiello(self.conto.as_ref().map_or("Cartelle locali", |c| c.indirizzo.as_str()));
        for k in self.in_fila() {
            let u = self.unread(k);
            let u = if u > 0 { format!("{u}") } else { String::new() };
            let s = [S_VASSOIO, S_INVIA, S_MATITA, S_CESTINO, S_ARCHIVIO, S_SPUNTA, S_SCUDO].get(k as usize).copied().unwrap_or(S_CARTELLA);
            let row = l.voce(o, (s, 0), self.nome_cartella(k), &u, (k == self.folder) as u8);
            self.hits.push((row, Hit::Folder(k)));
        }
        let qui = self.conto.as_ref().map_or("", |c| c.indirizzo.as_str());
        if self.conti.iter().any(|c| c.indirizzo != qui) {
            l.occhiello("Altri account");
            for (k, c) in self.conti.iter().enumerate().filter(|c| c.1.indirizzo != qui) {
                let row = l.voce(o, (S_VASSOIO, 0), &c.indirizzo, "", 0);
                self.hits.push((row, Hit::Account(k)));
            }
        }
        self.posti.fine(o, l, &mut self.hits[n..]);
    }

    /// Cerca veloce e l'elenco a discussioni in `r`: chi, che cosa, un assaggio, quando.
    fn list(&mut self, o: &mut Vec<u8>, r: [i32; 4]) {
        let (x, w, rh) = (r[0], r[2], self.m.anteprima(true));
        let find = self.find.clone().unwrap_or_default();
        let mut y = r[1] + 6;
        if !self.cerca {
            let fr = [x + 8, r[1] + 8, w - 16, self.m.lh + 8];
            self.field(o, fr, &find, "Cerca nei messaggi", self.finding);
            self.hits.push((fr, Hit::Find));
            y = fr[1] + fr[3] + 8;
        }
        if self.conto.is_none() {
            let br = [x + 8, y, w - 16, self.m.lh + 8];
            button(o, br, true, "Aggiungi account");
            self.hits.push((br, Hit::Conto(0)));
            y += br[3] + 8;
        }
        let out = matches!(self.folder, USCITA | BOZZE | INVIATA);
        let rows = self.rows();
        // Le ultime righe restano sopra la capsula della scelta.
        let fondo = r[1] + r[3] - if self.scelti.is_empty() { 0 } else if self.m.dito { 72 } else { 60 };
        self.vis = ((fondo - y) / rh).max(1) as usize;
        self.top = self.top.min(rows.len().saturating_sub(self.vis));
        // In fondo all'elenco, i messaggi più vecchi rimasti sul server.
        let k = rows.len() - self.top.min(rows.len());
        if self.altri() && k < self.vis {
            let br = [x + 8, y + k as i32 * rh + 4, w - 16, self.m.lh + 8];
            button(o, br, false, "Carica altri");
            self.hits.push((br, Hit::Altri));
        }
        if rows.is_empty() {
            let (k, t, f) = if !find.is_empty() { (S_CERCA, "Nessun risultato", "Prova con un'altra parola.") } else { (S_VASSOIO, "Nessun messaggio", "In questa cartella non c'è niente.") };
            vuoto(o, &self.m, [x, y, w, r[1] + r[3] - y], k, t, f, "");
        }
        azioni(o, if self.archivia() == ARRIVO { (S_VASSOIO, "In Arrivo") } else { (S_ARCHIVIO, "Archivia") }, (S_CESTINO, if self.folder == CESTINO { "Elimina" } else { "Cestino" }));
        for (k, &(i, re)) in rows.iter().enumerate().skip(self.top).take(self.vis + 1) {
            let m = &self.msgs[i];
            // Chi segue nella discussione rientra sotto chi l'ha cominciata.
            let ind = if re { 16 } else { 0 };
            let row = [x + 6 + ind, y + (k - self.top) as i32 * rh, w - 12 - ind, rh - 2];
            if row[1] + row[3] > r[1] + r[3] {
                break;
            }
            let st = |c: bool, b: u8| if c { b } else { 0 };
            let presa = self.scelti.contains(&i);
            let chi = name(if out { &m.to } else { &m.from });
            anteprima(o, row, &Anteprima {
                chi: if chi.is_empty() { "Senza destinatario" } else { chi },
                quando: &when(m.t, self.now, false),
                oggetto: if m.subj.is_empty() { "Senza oggetto" } else { &m.subj },
                assaggio: &assaggio(&m.body),
                st: R_LATO | R_RITRATTO | st(presa, R_PRESA) | st(self.scelti.is_empty() && Some(i) == self.open, R_SCELTA) | st(m.flags & READ == 0, R_NUOVA) | st(m.flags & STAR != 0, R_STELLA),
                ..Anteprima::default()
            });
            self.hits.push((row, Hit::Row(i)));
            self.hits.push(([row[0], row[1], 58, row[3]], Hit::Volto(i)));
        }
    }

    /// Il messaggio scelto: oggetto, chi scrive a chi e quando, poi il testo.
    fn reader(&mut self, o: &mut Vec<u8>, r: [i32; 4]) {
        let (fs, sm) = (self.m.fs, self.small());
        let Some(m) = self.open.and_then(|i| self.msgs.get(i)) else {
            vuoto(o, &self.m, r, S_POSTA, "Scegli un messaggio", "", "");
            return;
        };
        let (x, w, dw) = (r[0] + 22, r[2] - 44, fs * 8);
        let mut y = r[1] + 14;
        fit(o, [x, y, w], 1, TEXT, true, if m.subj.is_empty() { "Senza oggetto" } else { &m.subj });
        y += fs * 6 / 5 * 5 / 4 + 14;
        ritratto(o, x, y, 36, name(&m.from), S_NIENTE);
        let tx = x + 46;
        fit(o, [tx, y, w - 46 - dw], 0, TEXT, true, name(&m.from));
        label(o, x + w - dw, y + 1, dw, sm, TEXT3, 2 | 4, &when(m.t, self.now, true));
        let a: Vec<&str> = m.to.split(',').map(|a| name(a.trim())).collect();
        fit(o, [tx, y + fs * 4 / 3, w - 46], sm, TEXT3, false, &format!("a {}", a.join(", ")));
        let body: Vec<&str> = m.body.split('\n').collect();
        let skip = self.skip.min(body.len().saturating_sub(1));
        y += 36 + 14;
        // Il testo comincia sotto il nome, se la colonna è larga; mai più lungo di quanto si legge bene.
        let bx = if w > 460 { tx } else { x };
        for (j, (n, k)) in m.att.iter().take(6).enumerate() {
            let peso = if *k >= 1 << 20 { format!("{} MB", k >> 20) } else { format!("{} KB", k.div_ceil(1024)) };
            o.push(7);
            o.extend_from_slice(&(bx as u16).to_le_bytes());
            o.extend_from_slice(&(y as u16).to_le_bytes());
            o.extend_from_slice(&[fs as u8, S_ALLEGA, TEXT3]);
            fit(o, [bx + fs * 3 / 2, y, x + w - bx - fs * 2], sm, TEXT2, false, &if *k == 0 { format!("{n} · Salva") } else { format!("{n} · {peso} · Salva") });
            self.hits.push(([bx, y, x + w - bx, fs * 3 / 2], Hit::Salva(j)));
            y += fs * 3 / 2;
        }
        if !m.pronto {
            label(o, bx, y, 0, sm, TEXT3, 0, "Il testo arriva appena c'è la rete");
            return;
        }
        para(o, [bx, y, (x + w - bx).min(fs * 46), r[1] + r[3] - y - 8], TEXT, &body[skip..].join("\n"));
    }

    /// Il modulo dell'account: indirizzo e password bastano, i server si possono correggere.
    fn modulo(&mut self, o: &mut Vec<u8>, r: [i32; 4]) {
        let Some((f, at)) = self.nuovo.clone() else { return };
        let (fs, fh) = (self.m.fs, self.m.lh + 8);
        let (x, w) = (r[0] + 16, (r[2] - 32).min(fs * 40));
        let mut y = r[1] + 14;
        if let Some(a) = &self.accesso {
            fit(o, [x, y, w], 1, TEXT, true, "Accesso Microsoft");
            let sito = if a.codice.is_empty() { String::from("Chiedo il codice a Microsoft…") } else { format!("Su un telefono o un computer apri {} e scrivi questo codice:", a.sito) };
            para(o, [x, y + fs * 3, w, fs * 5], TEXT2, &sito);
            fit(o, [x, y + fs * 8, w], 1, TEXT, true, &a.codice);
            para(o, [x, y + fs * 11, w, fs * 5], TEXT2, "La posta si apre da sola appena hai confermato. Esc annulla.");
            return;
        }
        fit(o, [x, y, w], 1, TEXT, true, "Account di posta");
        y += fs * 3;
        let (pi, ps) = Conto::consigliati(f[0].trim());
        let punti = "•".repeat(f[1].chars().count().min(64));
        for (k, (nome, testo, aiuto)) in [("Indirizzo", f[0].as_str(), "nome@esempio.it"), ("Password", punti.as_str(), "o password per le app"), ("Server IMAP", f[2].as_str(), pi.as_str()), ("Server SMTP", f[3].as_str(), ps.as_str()), ("Firma", f[4].as_str(), "facoltativa")].into_iter().enumerate() {
            label(o, x, y, 0, self.small(), TEXT2, 0, nome);
            y += fs * 3 / 2;
            let fr = [x, y, w, fh];
            campo(o, fr, at == k, false, testo, aiuto);
            self.hits.push((fr, Hit::Conto(k)));
            y += fh + 8;
        }
        let br = [x, y + 4, fs * 10, fh];
        button(o, br, true, "Accedi");
        self.hits.push((br, Hit::Accedi));
        y += fh + 12;
        if !self.client.is_empty() {
            let mr = [x, y, fs * 16, fh];
            button(o, mr, false, "Accedi con Microsoft");
            self.hits.push((mr, Hit::Microsoft));
        } else if pi.starts_with("outlook.") {
            para(o, [x, y, w, fs * 5], TEXT2, "Outlook chiede l'accesso di Microsoft, che HaikuOS non ha ancora: per ora non si può entrare.");
        }
    }

    fn composer(&mut self, o: &mut Vec<u8>, r: [i32; 4]) {
        let Some(c) = &self.compose else { return };
        let (fs, fh) = (self.m.fs, self.m.lh + 8);
        let (x, w, lw) = (r[0] + 16, r[2] - 32, fs * 5);
        let f = c.f.clone();
        let at = c.at;
        let copie = c.copie;
        let righe: &[(usize, &str)] = if copie { &[(0, "A:"), (3, "Cc:"), (4, "Ccn:"), (1, "Oggetto:")] } else { &[(0, "A:"), (1, "Oggetto:")] };
        for (riga, &(k, n)) in righe.iter().enumerate() {
            let y = r[1] + 12 + riga as i32 * (fh + 8);
            label(o, x, self.ty(y, fh), 0, 0, TEXT2, 0, n);
            // Finché non servono, Cc e Ccn stanno dietro un pulsante in fondo ad «A».
            let fr = [x + lw, y, w - lw - if k == 0 && !copie { fs * 5 } else { 0 }, fh];
            if k != 1 {
                campo_con(o, fr, (at == k) as u8 | T_PERSONE, &f[k], "nome@esempio.it");
                if at == k {
                    self.campo_a = [fr[0], fr[1], fr[2].min(fs * 30), fh];
                }
            } else {
                self.field(o, fr, &f[k], "", at == k);
            }
            self.hits.push((fr, Hit::Field(k)));
            if k == 0 && !copie {
                let cr = [x + w - fs * 4, y, fs * 4, fh];
                button(o, cr, false, "Cc");
                self.hits.push((cr, Hit::Copie));
            }
        }
        let y = r[1] + 12 + righe.len() as i32 * (fh + 8);
        let n_att = self.compose.as_ref().map_or(0, |c| c.att.len()) as i32;
        let br = [x, y, w, r[1] + r[3] - y - fh - 24 - n_att * (fs * 3 / 2)];
        self.field(o, br, &f[2], "Scrivi il messaggio", at == 2);
        self.hits.push((br, Hit::Field(2)));
        let sr = [x + w - fs * 11, r[1] + r[3] - fh - 12, fs * 11, fh];
        button(o, sr, true, "Metti in uscita");
        self.hits.push((sr, Hit::Send));
        let ar = [x, sr[1], fs * 8, fh];
        button(o, ar, false, "Allega");
        self.hits.push((ar, Hit::Allega));
        // I file allegati, sopra i pulsanti: un clic toglie.
        let att: Vec<String> = self.compose.as_ref().map_or(Vec::new(), |c| c.att.iter().map(|a| format!("{} · {} KB · Togli", a.nome, a.dati.len().div_ceil(1024))).collect());
        for (j, t) in att.iter().enumerate() {
            let y = sr[1] - (att.len() - j) as i32 * (fs * 3 / 2) - 4;
            fit(o, [x, y, w], fs as u8, TEXT2, false, t);
            self.hits.push(([x, y, w, fs * 3 / 2], Hit::Togli(j)));
        }
    }

    pub fn paint(&mut self, o: &mut Vec<u8>) {
        o.clear();
        self.hits.clear();
        let (w, h) = (self.m.w, self.m.h);
        rect(o, [0, 0, w, h], 0, WINDOW);
        if self.narrow() {
            // Una pagina alla volta; le cartelle si aprono sopra l'elenco.
            let r = [0, 0, w, h];
            if self.nuovo.is_some() {
                self.modulo(o, r);
            } else if self.compose.is_some() {
                self.composer(o, r);
            } else if self.page {
                self.reader(o, r);
            } else {
                self.list(o, r);
            }
            if let Some((_, col)) = self.posti().sopra(&self.m) {
                self.posti.velo(o, &self.m);
                self.hits.clear();
                self.folders(o, col);
            }
            return;
        }
        let (fw, ew) = self.colonne();
        if fw > 0 {
            self.folders(o, [0, 0, fw, h]);
        }
        self.list(o, [fw, 0, ew, h]);
        rect(o, [fw + ew, 0, 1, h], 0, SEP);
        let r = [fw + ew + 1, 0, w - fw - ew - 1, h];
        if self.nuovo.is_some() {
            self.modulo(o, r);
        } else if self.compose.is_some() {
            self.composer(o, r);
        } else {
            self.reader(o, r);
        }
        if let Some((_, col)) = self.posti().sopra(&self.m) {
            self.posti.velo(o, &self.m);
            self.hits.clear();
            self.folders(o, col);
        }
    }

    /// Dichiarazione: misure (record 6), il ☰ (Messaggio, Cartella), i verbi, Cerca del titolo
    /// (record 10, con l'elenco a schermo) e la riga in fondo.
    pub fn declare(&mut self, o: &mut Vec<u8>) {
        o.clear();
        o.push(6);
        let none = self.open.is_none() as u8;
        // I segni che hanno tutti quelli su cui si lavora.
        let quali = self.quali();
        let flags = quali.iter().fold(if quali.is_empty() { 0 } else { READ | STAR }, |f, &i| f & self.msgs[i].flags);
        let (none1, none) = (none, quali.is_empty() as u8);
        if self.nuovo.is_some() {
            menu(o, "Account");
            item(o, 18, 0, "Invio", "Accedi");
            item(o, 19, 0, "Esc", "Annulla");
            if self.narrow() {
                pagina(o, 19, "Account");
            }
        } else if self.compose.is_some() {
            menu(o, "Messaggio");
            item(o, 30, 0, "Ctrl Invio", "Metti in uscita");
            item(o, 31, 0, "Esc", "Tieni nelle Bozze");
            item(o, 32, 0, "Ctrl M", "Allega un file…");
            item(o, 34, 0, "Ctrl B", "Cc e Ccn");
            if self.narrow() {
                let how = self.compose.as_ref().map_or(0, |c| c.how as usize);
                pagina(o, 31, ["Nuovo messaggio", "Rispondi", "Rispondi a tutti", "Inoltra"][how]);
            }
            verb(o, 30, 0, 12 + S_INVIA, "Ctrl Invio", "Metti in uscita");
            if !self.narrow() {
                verb(o, 31, 0, 8, "Esc", "Bozze");
            }
            let chi = self.chi();
            if !chi.is_empty() {
                suggeriti(o, self.campo_a, false);
                for c in chi {
                    suggerito(o, P_VOLTO, "", name(c), c.split_once('<').map_or("", |a| a.1.trim_end_matches('>')));
                }
            }
        } else {
            menu(o, "Messaggio");
            item(o, 1, 0, "Ctrl N", "Nuovo messaggio");
            item(o, 2, none1, "R", "Rispondi");
            item(o, 3, none1, "A", "Rispondi a tutti");
            item(o, 4, none1, "F", "Inoltra");
            o.push(3);
            item(o, 5, none | ((flags & READ == 0) as u8 * 2), "M", "Da leggere");
            item(o, 6, none | ((flags & STAR != 0) as u8 * 2), "S", "Importante");
            o.push(3);
            let archivia = if self.archivia() == ARRIVO { (S_VASSOIO, "Riporta in Arrivo") } else { (S_ARCHIVIO, "Archivia") };
            item(o, 9, none, "E", archivia.1);
            item(o, 7, none, "Canc", if self.folder == CESTINO { "Elimina per sempre" } else { "Sposta nel Cestino" });
            item(o, 8, self.undo.is_empty() as u8, "Ctrl Z", "Annulla");
            menu(o, "Cartella");
            for (n, k) in self.in_fila().into_iter().enumerate().take(12) {
                let tasto = if n < 9 { format!("Alt {}", n + 1) } else { String::new() };
                item(o, 40 + k as u16, (k == self.folder) as u8 * 2, &tasto, self.nome_cartella(k));
            }
            item(o, 17, 0, "", if self.conto.is_some() { "Account…" } else { "Aggiungi account" });
            if self.conto.is_some() {
                item(o, 35, 0, "", "Un altro account…");
            }
            o.push(3);
            item(o, 20, 0, "Ctrl F", "Cerca nei messaggi");
            item(o, 16, (!self.msgs.iter().any(|m| m.folder == CESTINO)) as u8, "", "Svuota il cestino");
            // Sul foglio stretto l'elenco ha solo Scrivi, il messaggio i suoi.
            let (stretto, page) = (self.narrow(), self.narrow() && self.page);
            if page {
                pagina(o, 33, "");
            } else {
                verb(o, 1, 0, 3, "Ctrl N", "Scrivi");
            }
            if page || !stretto {
                verb(o, 2, none1, 12 + S_RISPONDI, "R", "Rispondi");
                verb(o, 9, none, 12 + archivia.0, "E", archivia.1);
                verb(o, 7, none, 5, "Canc", "Cestino");
            }
            if !self.scelti.is_empty() && !page {
                let (fw, ew) = self.colonne();
                scelti(o, self.scelti.len(), 15, [fw, 0, if stretto { self.m.w } else { ew }, self.m.h]);
                della_scelta(o, 9, 12 + archivia.0, "E", archivia.1);
                della_scelta(o, 5, 12 + S_POSTA, "M", if flags & READ != 0 { "Da leggere" } else { "Letti" });
                della_scelta(o, 6, 6, "S", "Importante");
                della_scelta(o, 7, 5, "Canc", if self.folder == CESTINO { "Elimina" } else { "Cestino" });
            }
            if !self.fatto.is_empty() {
                fatto(o, 8, self.fatti, &self.fatto);
            }
            if !page {
                let q = self.find.as_deref().unwrap_or("");
                cerca(o, self.finding, q, 0, if q.is_empty() { 0 } else { self.rows().len() });
                for (s, n, f) in if self.finding || !q.is_empty() { self.filtri() } else { Vec::new() } {
                    filtro(o, s, n, &f);
                }
            }
        }
        // Posta nuova: l'avvisa il sistema (record 7, con l'ora di adesso).
        if let Some((t, s)) = &self.avviso {
            let s = cut(s, 200);
            o.push(7);
            o.extend_from_slice(&t.to_le_bytes());
            o.push(s.len() as u8);
            o.extend_from_slice(s.as_bytes());
        }
        self.posti().vista(o, &self.m);
        o.push(4);
        put_str(o, &self.status());
    }
}
