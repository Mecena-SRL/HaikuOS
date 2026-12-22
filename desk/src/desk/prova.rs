//! Console e variabili (bibbia, «Il linguaggio delle app»): sotto il foglio di un programma JavaScript, che cosa
//! scrive, dov'è fermo, i valori come un albero e una riga per provarne altri. L'app dice solo che la persona lo ha
//! fatto partire e le righe dove si ferma (`App::{esegue, soste}`); lo esegue il sistema (`web::js::sosta`), dal file.
use super::*;
use crate::text::Face;
use haiku_testo::{ERRORE, FERMO};
use web::js::sosta::{self, Corsa, Esito, Passo as Va, Voce};

/// «Copia» sul testo della console.
pub(super) const COPIA: u16 = 49;
/// Largo così, valori e console stanno accanto; più stretto uno alla volta.
const LARGO: i32 = 560;
/// Dal 1970 al 2026, da dove il sistema conta i minuti.
const EPOCA: f64 = 1_767_225_600_000.0;

#[derive(Clone, Copy, PartialEq)]
enum Stato {
    Fermo(u32),
    Finito,
    Errore(u32),
    /// La persona lo ha fermato, o ha cambiato il testo: i valori non ci sono più.
    Basta,
    Cambiato,
}

#[derive(Clone, PartialEq)]
enum Cosa {
    Va(Va),
    Esegui,
    Ferma,
    Chiudi,
    Pagina(bool),
    /// Un ramo dell'albero, o un gruppo.
    Apri(String),
}

pub(super) struct Prova {
    doc: Option<Id>,
    /// Il testo eseguito, e se nel disco è cambiato qualcosa da quando si è guardato.
    visto: u64,
    gen: u32,
    ora: f64,
    e: Esito,
    stato: Stato,
    /// Per ogni voce il suo posto nell'albero, e se dall'ultima fermata ha un altro valore.
    posti: Vec<(String, bool)>,
    /// I rami aperti; dei gruppi quelli chiusi.
    aperti: Vec<String>,
    /// Che cosa si è provato: dopo quante righe della console, la domanda, la risposta.
    prove: Vec<(usize, String, Result<String, String>)>,
    /// La domanda di prima che si sta riguardando, contando dall'ultima.
    prima: usize,
    pub(super) campo: ui::TextField,
    /// I tasti vanno al campo.
    pub(super) scrive: bool,
    /// Dove non stanno accanto: si vedono i valori.
    valori: bool,
    /// Quanto sono scesi i valori e salita la console, che di suo mostra il fondo.
    su: [i32; 2],
    zone: Vec<(Rect, Cosa)>,
    liste: [Rect; 2],
}

impl Prova {
    fn new(doc: Option<Id>) -> Prova {
        Prova { doc, visto: 0, gen: 0, ora: 0.0, e: Esito::default(), stato: Stato::Basta, posti: Vec::new(), aperti: Vec::new(), prove: Vec::new(), prima: 0, campo: ui::TextField::new(""), scrive: false, valori: false, su: [0; 2], zone: Vec::new(), liste: Default::default() }
    }

    fn fermo(&self) -> bool {
        self.e.fermo.is_some()
    }

    /// Quel che è uscito da una corsa.
    fn prendi(&mut self, e: Esito) {
        let era = core::mem::take(&mut self.posti);
        let prima = core::mem::take(&mut self.e.voci);
        let mut pila: Vec<&str> = Vec::new();
        for v in &e.voci {
            pila.truncate(v.liv as usize);
            pila.push(&v.nome);
            let posto = format!("{}/{}", v.globale as u8, pila.join("/"));
            let altro = e.fermo.is_some() && era.iter().position(|p| p.0 == posto).is_some_and(|k| prima[k].valore != v.valore);
            self.posti.push((posto, altro));
        }
        self.stato = match (&e.fermo, &e.errore) {
            (Some(p), _) => Stato::Fermo(p.riga),
            (_, Some(x)) => Stato::Errore(x.0),
            _ => Stato::Finito,
        };
        self.valori = e.fermo.is_some();
        self.su[1] = 0;
        self.e = e;
    }

    /// I valori non valgono più: resta quel che è stato scritto.
    fn lascia(&mut self, s: Stato) {
        (self.e.fermo, self.stato, self.valori) = (None, s, false);
        self.e.voci.clear();
        self.posti.clear();
    }

    /// Si può provare un'espressione: il programma è fermo o arrivato in fondo.
    fn vivo(&self) -> bool {
        !matches!(self.stato, Stato::Basta | Stato::Cambiato) && !self.e.errore.as_ref().is_some_and(|e| e.1.starts_with("SyntaxError") && self.e.voci.is_empty())
    }

    /// Le righe della console: il testo e se è una domanda (1), una risposta (2) o uno sbaglio (3).
    fn righe(&self) -> Vec<(&str, u8)> {
        let mut o = Vec::new();
        let mut prove = self.prove.iter().peekable();
        for k in 0..=self.e.log.len() {
            while let Some((_, d, r)) = prove.next_if(|p| p.0 <= k) {
                o.push((d.as_str(), 1));
                match r {
                    Ok(r) => o.extend(r.lines().map(|l| (l, 2))),
                    Err(e) => o.extend(e.lines().map(|l| (l, 3))),
                }
            }
            o.extend(self.e.log.get(k).into_iter().flat_map(|l| l.split('\n')).map(|l| (l, 0)));
            if k == self.e.log.len() {
                o.extend(self.e.errore.iter().flat_map(|e| e.1.lines()).map(|l| (l, 3)));
            }
        }
        o
    }

    pub(super) fn testo(&self) -> String {
        self.righe().iter().map(|r| r.0).collect::<Vec<_>>().join("\n")
    }

    /// I comandi della prima riga: solo quelli che adesso fanno qualcosa.
    fn comandi(&self) -> Vec<(Sym, &'static str, &'static str, Cosa)> {
        if !self.fermo() {
            return vec![(Sym::Play, "Esegui", "F5", Cosa::Esegui)];
        }
        let mut v = vec![(Sym::Play, "Continua", "F5", Cosa::Va(Va::Via)), (Sym::Scavalca, "La prossima riga", "F10", Cosa::Va(Va::Avanti)), (Sym::Entra, "Dentro la funzione", "F11", Cosa::Va(Va::Dentro))];
        if self.e.voci.iter().any(|v| !v.globale) {
            v.push((Sym::Esci, "Fuori dalla funzione", "Maiusc F11", Cosa::Va(Va::Fuori)));
        }
        v.push((Sym::Ferma, "Ferma", "Maiusc F5", Cosa::Ferma));
        v
    }

    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, col: Rect, focus: bool) {
        let th = *cx.th;
        self.zone.clear();
        self.liste = Default::default();
        let (mut r, via) = ui::sotto(p, cx.icons, col, "", &th);
        self.zone.push((via, Cosa::Chiudi));
        // La prima riga: com'è andata, e i comandi.
        let (lato, su) = (if th.row_h >= 44 { 32 } else { 26 }, r.y - 18);
        let cmd = self.comandi();
        let mut x = via.x - 10 - cmd.len() as i32 * (lato + 2);
        let (tinta, frase) = match self.stato {
            Stato::Fermo(n) => (th.yellow, crate::lang::say("Fermo alla riga %", "Paused at line %").replace('%', &format!("{n}"))),
            Stato::Errore(n) => (th.red, crate::lang::say("Errore alla riga %", "Error at line %").replace('%', &format!("{n}"))),
            Stato::Finito => (th.green, crate::lang::tr("Finito").into()),
            Stato::Basta => (th.text3, crate::lang::tr("Fermato").into()),
            Stato::Cambiato => (th.text3, crate::lang::tr("Il programma è cambiato").into()),
        };
        // Dove è stretto basta la riga.
        let frase = match self.stato {
            Stato::Fermo(n) if p.width_raw(th.fs, &frase, Face::Ui, Weight::Bold) > x - r.x - 36 => crate::lang::say("Riga %", "Line %").replace('%', &format!("{n}")),
            _ => frase,
        };
        p.circle(r.x + 18, su, 4, tinta);
        p.fit_raw(r.x + 30, su - th.fs * 5 / 8, th.fs, &frase, th.text, x - r.x - 36, Face::Ui, Weight::Bold);
        for (s, nome, tasto, c) in cmd {
            let q = Rect::new(x, su - lato / 2, lato, lato);
            ui::icon_button(p, cx.icons, q, s, false, &th);
            p.nome(q, &format!("{} · {tasto}", crate::lang::tr(nome)));
            self.zone.push((q, c));
            x += lato + 2;
        }
        // Accanto se c'è posto, se no uno alla volta.
        let tutti = !self.e.voci.is_empty();
        let mut console = Some(r);
        if tutti && r.w >= LARGO {
            let (a, b) = (r.w * 45 / 100, r.x + r.w * 45 / 100);
            p.fill(Rect::new(b, r.y, 1, r.h), th.sep);
            self.draw_valori(cx, p, Rect { w: a, ..r }, &th);
            console = Some(Rect::new(b + 1, r.y, r.r() - b - 1, r.h));
        } else if tutti {
            let h = if th.row_h >= 44 { 36 } else { 26 };
            let q = Rect::new(r.x + 12, r.y, (r.w - 24).min(260), h);
            for (z, v) in ui::segmenti(p, q, &["Valori", "Console"], !self.valori as usize, cx.mouse, &th).into_iter().zip([true, false]) {
                self.zone.push((z, Cosa::Pagina(v)));
            }
            (r.y, r.h) = (r.y + h + 6, r.h - h - 6);
            console = Some(r).filter(|_| !self.valori);
            if self.valori {
                self.draw_valori(cx, p, r, &th);
            }
        }
        if let Some(mut r) = console {
            if self.vivo() {
                let h = if th.row_h >= 44 { 40 } else { 28 };
                let giu;
                (r, giu) = (Rect { h: r.h - h - 6, ..r }, Rect::new(r.x + 10, r.b() - h - 2, r.w - 20, h));
                self.campo.campo(p, giu, crate::lang::tr("Prova un'espressione"), false, focus && self.scrive, &th);
            }
            self.draw_console(p, r, &th);
        }
    }

    fn draw_console(&mut self, p: &mut Painter, r: Rect, th: &Theme) {
        let (fs, lh) = (th.fs_small + 1, th.fs_small * 3 / 2 + 1);
        let adv = p.width_raw(fs * 16, "0", Face::Mono, Weight::Regular).max(16);
        let cols = ((r.w - 40) * 16 / adv).max(8) as usize;
        let mut v = Vec::new();
        for (l, che) in self.righe() {
            let k = haiku_testo::wrap_at(l, cols);
            for (n, &a) in k.iter().enumerate() {
                let fine = k.get(n + 1).copied().unwrap_or(usize::MAX);
                v.push((l.chars().skip(a).take(fine - a).collect::<String>(), che, n == 0));
            }
        }
        let tot = v.len() as i32 * lh;
        self.su[1] = self.su[1].clamp(0, (tot - r.h).max(0));
        // Dal basso quando è lunga, dall'alto quando è corta.
        let y0 = r.y + (r.h - tot).min(0) + self.su[1];
        let old = p.clip_to(r);
        for (k, (l, che, primo)) in v.iter().enumerate() {
            let y = y0 + k as i32 * lh;
            if y + lh > r.y && y < r.b() {
                let c = [th.text, th.text2, th.text, th.red][*che as usize];
                if *primo && *che == 1 {
                    p.text_raw(r.x + 12, y, fs, "›", th.accent, Face::Mono, Weight::Bold);
                }
                p.text_raw(r.x + 24, y, fs, l, c, Face::Mono, Weight::Regular);
            }
        }
        ui::scrollbar(p, r, tot, r.h, (tot - r.h - self.su[1]).max(0), th);
        p.restore(old);
        self.liste[1] = r;
    }

    fn draw_valori(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, th: &Theme) {
        let h = if th.row_h >= 44 { 40 } else { th.fs * 5 / 3 };
        let fs = th.fs_small + 1;
        // Prima quel che si vede dalla funzione, poi il programma; senza funzione i titoli non servono.
        let dentro = self.e.voci.iter().filter(|v| !v.globale && v.liv == 0).count();
        let fuori = self.e.voci.iter().filter(|v| v.globale && v.liv == 0).count();
        let mut righe: Vec<Result<(usize, &Voce), (&str, usize, bool)>> = Vec::new();
        let (mut gruppo, mut chiuso, mut taglio) = (None, false, u8::MAX);
        for (k, v) in self.e.voci.iter().enumerate() {
            if dentro > 0 && gruppo != Some(v.globale) {
                let nome = if v.globale { "In tutto il programma" } else { "In questa funzione" };
                chiuso = self.aperti.iter().any(|a| a == nome);
                righe.push(Err((nome, if v.globale { fuori } else { dentro }, !chiuso)));
                (gruppo, taglio) = (Some(v.globale), u8::MAX);
            }
            if chiuso || v.liv > taglio {
                continue;
            }
            taglio = if v.figli && !self.aperti.contains(&self.posti[k].0) { v.liv } else { u8::MAX };
            righe.push(Ok((k, v)));
        }
        let tot = righe.len() as i32 * h;
        self.su[0] = self.su[0].clamp(0, (tot - r.h).max(0));
        let old = p.clip_to(r);
        for (n, riga) in righe.iter().enumerate() {
            let q = Rect::new(r.x + 8, r.y + n as i32 * h - self.su[0], r.w - 18, h);
            if q.b() <= r.y || q.y >= r.b() {
                continue;
            }
            let vista = q.intersect(&r);
            match *riga {
                Err((nome, n, aperto)) => {
                    crate::elenco::gruppo(p, cx.icons, q, crate::lang::tr(nome), n, aperto, th);
                    self.zone.push((vista, Cosa::Apri(nome.into())));
                }
                Ok((k, v)) => {
                    let (posto, altro) = &self.posti[k];
                    if v.figli {
                        if p.tocco(q) > 0 {
                            p.rrect(q, 6, th.hover);
                        }
                        self.zone.push((vista, Cosa::Apri(posto.clone())));
                    }
                    let aperto = v.figli.then(|| self.aperti.contains(posto));
                    let (_, x) = crate::elenco::ramo(p, cx.icons, q, v.liv as i32, aperto, false, th.text2, th);
                    let y = q.cy() - fs * 5 / 8;
                    let w = p.fit_raw(x, y, fs, &v.nome, th.text, (q.r() - x) * 2 / 3, Face::Mono, Weight::Regular);
                    // Quel che è cambiato dall'ultima fermata si nota.
                    let (c, peso) = if *altro { (th.accent, Weight::Bold) } else { (th.text2, Weight::Regular) };
                    p.fit_raw(x + w + 12, y, fs, &v.valore, c, q.r() - x - w - 12, Face::Mono, peso);
                }
            }
        }
        ui::scrollbar(p, r, tot, r.h, self.su[0], th);
        p.restore(old);
        self.liste[0] = r;
    }
}

impl Win {
    /// Il posto sotto, se c'è: `col` come lo dà `Desk::prova_r`.
    pub(super) fn draw_prova(&mut self, cx: &mut Ctx, p: &mut Painter, col: Rect, focus: bool) {
        if let Some(q) = &mut self.prova {
            q.draw(cx, p, col, focus);
        }
    }

    /// Il campo del posto sotto, se ha i tasti.
    pub(super) fn campo_prova(&mut self) -> Option<&mut ui::TextField> {
        self.prova.as_mut().filter(|p| p.scrive).map(|p| &mut p.campo)
    }

    fn suo(&self) -> Option<Id> {
        self.doc.or(self.file)
    }
}

impl Desk {
    /// Il posto sotto del foglio `i`, dentro il suo contenuto `c`.
    pub(super) fn prova_r(&self, i: usize, c: Rect) -> Option<Rect> {
        self.wins[i].prova.as_ref().filter(|_| !self.bare(i))?;
        // Di suo un po' più di un terzo: ci stanno i valori, la console e il campo.
        let voluto = Some(self.posti_di(self.wins[i].app.kind())[2]).filter(|&v| v > 0).unwrap_or((c.h * 2 / 5).min(300));
        let h = ui::alto_di(voluto, c.h);
        Some(Rect::new(c.x, c.b() - h, c.w, h))
    }

    /// Il puntatore è sul posto sotto del foglio `i`.
    pub(super) fn sulla_prova(&self, i: usize, x: i32, y: i32) -> bool {
        self.prova_r(i, self.intero(i)).is_some_and(|r| r.contains(x, y))
    }

    /// Esegue il programma del foglio `i`: da capo, o (`passo`) da dov'è fermo.
    fn prova_corri(&mut self, i: usize, passo: Option<Va>) {
        let doc = self.wins[i].suo();
        let Some(src) = doc.and_then(|d| core::str::from_utf8(self.fs.testo(d)).ok()) else { return };
        let (visto, ora, gen) = (impronta(src.as_bytes()), EPOCA + self.now_min() as f64 * 60_000.0, self.fs.gen);
        let punti = self.wins[i].app.soste();
        let p = self.wins[i].prova.get_or_insert_with(|| Box::new(Prova::new(doc)));
        if passo.is_none() || visto != p.visto {
            let q = core::mem::replace(&mut **p, Prova::new(doc));
            (p.campo, p.scrive, p.aperti, p.ora) = (q.campo, q.scrive, q.aperti, ora);
        }
        let e = sosta::corri(src, &Corsa { punti: &punti, da: p.e.fermo, passo: passo.unwrap_or_default(), prove: &[], ora: p.ora });
        (p.visto, p.gen) = (visto, gen);
        p.prendi(e);
        let k = match p.stato {
            Stato::Fermo(r) => FERMO | r,
            Stato::Errore(r) => ERRORE | r,
            _ => FERMO,
        };
        self.wins[i].app.codice(k);
        self.scene_ok = false;
    }

    /// Prova quel che c'è nel campo, dove il programma è fermo o alla sua fine.
    fn prova_chiedi(&mut self, i: usize) {
        let punti = Vec::new();
        let w = &mut self.wins[i];
        let Some((p, src)) = w.prova.as_mut().zip(w.doc.or(w.file)).and_then(|(p, d)| Some((p, core::str::from_utf8(self.fs.testo(d)).ok()?))) else { return };
        let q: String = p.campo.text.trim().into();
        if q.is_empty() || impronta(src.as_bytes()) != p.visto {
            return;
        }
        let passo = if p.fermo() { Va::Qui } else { Va::Via };
        let mut e = sosta::corri(src, &Corsa { punti: &punti, da: p.e.fermo, passo, prove: core::slice::from_ref(&q), ora: p.ora });
        if let Some(r) = e.prove.pop() {
            p.prove.push((p.e.log.len(), q, r));
        }
        p.campo.set("");
        (p.prima, p.su[1], p.valori) = (0, 0, false);
        self.scene_ok = false;
    }

    fn prova_fai(&mut self, i: usize, c: Cosa) {
        self.scene_ok = false;
        let id = self.wins[i].id;
        let Some(p) = &mut self.wins[i].prova else { return };
        match c {
            Cosa::Va(v) => self.prova_corri(i, Some(v)),
            Cosa::Esegui => {
                self.autosave(id);
                // Lo chiede all'app: chi si salva da sé lo fa prima di dire di sì.
                let voce = crate::apps::iso::APP_IDS + haiku_testo::draw::ESEGUI;
                let Some(i) = self.index(id) else { return };
                self.wins[i].app.menu(&mut ctx!(self), voce);
                self.process_reqs();
            }
            Cosa::Ferma => {
                p.lascia(Stato::Basta);
                self.wins[i].app.codice(FERMO);
            }
            Cosa::Chiudi => {
                self.prova_scrivi(i, false);
                self.wins[i].prova = None;
                self.wins[i].app.codice(FERMO);
            }
            Cosa::Pagina(v) => p.valori = v,
            Cosa::Apri(k) => match p.aperti.iter().position(|a| *a == k) {
                Some(j) => _ = p.aperti.remove(j),
                None => p.aperti.push(k),
            },
        }
    }

    /// I tasti vanno al campo (`si`), o tornano al foglio.
    pub(super) fn prova_scrivi(&mut self, i: usize, si: bool) {
        let w = &mut self.wins[i];
        if let Some(p) = w.prova.as_mut().filter(|p| p.scrive != si) {
            p.scrive = si;
            w.app.dorme(si);
            self.scene_ok = false;
        }
    }

    /// Un clic nel foglio `i`: vero se era del posto sotto.
    pub(super) fn prova_premi(&mut self, i: usize, x: i32, y: i32) -> bool {
        let sua = self.sulla_prova(i, x, y);
        if !sua {
            self.prova_scrivi(i, false);
        } else if let Some(c) = self.wins[i].prova.as_ref().and_then(|p| p.zone.iter().find(|z| z.0.contains(x, y)).map(|z| z.1.clone())) {
            self.prova_fai(i, c);
        }
        sua
    }

    pub(super) fn prova_rotella(&mut self, i: usize, x: i32, y: i32, d: i32) -> bool {
        let sua = self.sulla_prova(i, x, y);
        if let Some(p) = self.wins[i].prova.as_mut().filter(|_| sua) {
            if let Some(k) = p.liste.iter().position(|l| l.contains(x, y)) {
                p.su[k] += if k == 0 { -d } else { d } * 40;
            }
        }
        sua
    }

    /// I tasti del campo, e quelli di un programma fermo: F5 continua, F10 la prossima riga, F11 dentro o fuori.
    pub(super) fn prova_tasto(&mut self, k: Key, m: Mods) -> bool {
        let Some(i) = self.top_index().filter(|_| self.overlay == Overlay::None) else { return false };
        let Some(p) = &mut self.wins[i].prova else { return false };
        let nudo = !m.ctrl && !m.alt && !m.sup;
        let c = match k {
            Key::F(5) if nudo && m.shift => Cosa::Ferma,
            Key::F(5) if nudo => Cosa::Va(Va::Via),
            Key::F(10) if nudo => Cosa::Va(Va::Avanti),
            Key::F(11) if nudo => Cosa::Va(if m.shift { Va::Fuori } else { Va::Dentro }),
            _ if !p.scrive => return false,
            Key::Enter => return { self.prova_chiedi(i); true },
            Key::Esc | Key::Tab => return { self.prova_scrivi(i, false); true },
            // Le domande di prima.
            Key::Up | Key::Down => {
                p.prima = if k == Key::Up { (p.prima + 1).min(p.prove.len()) } else { p.prima.saturating_sub(1) };
                let t = p.prove.len().checked_sub(p.prima).and_then(|j| p.prove.get(j)).map_or(String::new(), |q| q.1.clone());
                p.campo.set(&t);
                return true;
            }
            _ => return p.campo.key(k, m) || !m.cmd() && !m.alt && !matches!(k, Key::F(_)),
        };
        let si = p.fermo();
        if si {
            self.prova_fai(i, c);
        }
        si
    }

    /// Le app che hanno fatto partire il loro programma, e quelli che intanto sono cambiati.
    pub(super) fn prova_tick(&mut self) {
        for id in self.wins.iter_mut().filter_map(|w| w.app.esegue().then_some(w.id)).collect::<Vec<_>>() {
            self.autosave(id);
            self.index(id).into_iter().for_each(|i| self.prova_corri(i, None));
        }
        for w in &mut self.wins {
            let suo = w.suo();
            let Some(p) = w.prova.as_mut() else { continue };
            if p.doc != suo {
                w.prova = None;
                self.scene_ok = false;
            } else if core::mem::replace(&mut p.gen, self.fs.gen) != self.fs.gen && p.stato != Stato::Cambiato && suo.is_some_and(|d| impronta(self.fs.testo(d)) != p.visto) {
                p.lascia(Stato::Cambiato);
                w.app.codice(FERMO);
                self.scene_ok = false;
            }
        }
    }

    /// Che cosa dice il posto sotto del foglio `id`, per le prove: lo stato, i valori in vista, la console.
    pub fn prova_di(&self, id: u32) -> Option<(String, Vec<String>, String)> {
        let p = self.wins[self.index(id)?].prova.as_ref()?;
        let stato = match p.stato {
            Stato::Fermo(n) => format!("fermo {n}"),
            Stato::Errore(n) => format!("errore {n}"),
            Stato::Finito => "finito".into(),
            Stato::Basta => "basta".into(),
            Stato::Cambiato => "cambiato".into(),
        };
        Some((stato, p.e.voci.iter().zip(&p.posti).map(|(v, q)| format!("{}{}={}", if q.1 { "*" } else { "" }, q.0, v.valore)).collect(), p.testo()))
    }

    /// Dove si preme nel posto sotto: il comando dal suo segno, il ramo dal suo posto; per le prove.
    pub fn prova_zona(&self, id: u32, ramo: &str) -> Option<Rect> {
        let p = self.wins[self.index(id)?].prova.as_ref()?;
        p.zone.iter().find(|z| matches!(&z.1, Cosa::Apri(k) if k == ramo)).map(|z| z.0)
    }

    pub fn prova_campo(&self, id: u32) -> Option<Rect> {
        Some(self.wins[self.index(id)?].prova.as_ref()?.campo.vista.borrow().r)
    }
}
