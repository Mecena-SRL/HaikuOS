//! Fogli (Carta e luce, fase 6, docs/carta-e-luce.md §5): il lavoro si salva da solo dopo una
//! pausa, chiudere e Ctrl+S sigillano una versione, il glifo dell'intestazione apre il foglietto
//! del documento (nome, posto, sigilli, permessi). L'intestazione la disegna il sistema: linguette
//! (del foglio o del fascicolo) e al centro la zona libera con i verbi dell'app. Un fascicolo sono
//! fogli uniti in una cornice: davanti uno, gli altri restano dietro, posati. L'app dice solo il suo
//! documento (`App::autosave`) e i suoi verbi (`App::head`); il resto è del sistema.
use super::*;
use crate::text::Face;

/// Pausa dopo l'ultimo tasto o clic in un foglio, prima di salvarlo.
const PAUSE: u32 = 1500;
/// I tasti di sistema dei posti: segno, nome, tasto.
const POSTI: [(Sym, &str, &str); 3] = [(Sym::Lato, "Barra laterale", "F9"), (Sym::Ispettore, "Ispettore", "Ctrl Alt I"), (Sym::Sotto, "Pannello sotto", "")];
/// Voce del foglietto e del menu del foglio: le versioni sul filo del tempo (`apps/versioni.rs`).
pub(super) const VERSIONI: u16 = 54;
/// Voci del fascicolo: porta davanti il foglio k (al massimo 16).
pub(super) const STACK: u16 = 53;

#[derive(Default)]
pub(super) struct Fogli {
    /// Foglio toccato per ultimo e quando: si salva dopo `PAUSE`.
    due: Option<(u32, u32)>,
    /// Ultimo numero di fascicolo dato.
    pub(super) stacks: u32,
    /// Foglio sotto il puntatore mentre se ne trascina un altro: al rilascio si uniscono.
    pub(super) join: Option<u32>,
    /// Quando si è guardato se le versioni sono da scrivere.
    scritti: u32,
    /// Schede chiuse: app e cosa mostravano (la cartella, o `App::keep`), per riaprirle.
    pub(super) chiuse: Vec<(AppKind, Option<Id>, String)>,
}

/// Parte dell'intestazione disegnata, per il clic e «Che cos'è?».
#[derive(Clone)]
pub(super) enum Head {
    /// Glifo del foglio davanti: il foglietto del documento.
    Glyph,
    /// Linguetta di un altro foglio del fascicolo.
    Tab(u32),
    /// «+N»: l'elenco dei fogli del fascicolo.
    More,
    /// Verbo della zona libera.
    Verb(MenuItem),
    /// I tre puntini: i verbi che non ci stanno, coi loro nomi.
    Altri(Vec<MenuItem>),
    /// Casella di Cerca (`false`) o lente (`true`, apre e chiude la casella sopra la zona).
    Cerca(bool),
    /// La × di Cancella nella casella di Cerca.
    Cancella,
    /// Righe delle schede: la × di una, e il «+».
    Chiudi(u32),
    Nuova,
    /// Una scheda del programma stesso (`App::schede`).
    Sua(usize),
}

/// Cartellino della × di Cerca.
pub(super) fn cancella() -> String {
    format!("{} · {}", crate::lang::say("Cancella il testo", "Clear text"), crate::lang::tr("Esc"))
}

impl Desk {
    /// Un tasto o un clic è arrivato al foglio `id`: si salverà alla prossima pausa. Se intanto si
    /// lavorava in un altro foglio, quello si salva subito.
    pub(super) fn touched(&mut self, id: u32) {
        if let Some((old, _)) = self.fogli.due.filter(|d| d.0 != id) {
            self.autosave(old);
        }
        self.fogli.due = Some((id, self.now));
    }

    /// Dal `tick`: salva il foglio toccato, passata la pausa.
    pub(super) fn save_due(&mut self) {
        if let Some((id, _)) = self.fogli.due.filter(|d| self.now.wrapping_sub(d.1) >= if self.index(d.0).is_some_and(|i| self.divide(i)) { divisa::PAUSA } else { PAUSE }) {
            self.fogli.due = None;
            self.autosave(id);
        }
    }

    /// Salva il lavoro del foglio e ne ricorda il documento (anche nei tavoli, per ritrovarlo
    /// dopo lo spegnimento). `None`: il foglio non ha documenti.
    pub(super) fn autosave(&mut self, id: u32) -> Option<Id> {
        let i = self.index(id)?;
        let f = {
            let mut cx = ctx!(self);
            self.wins[i].app.autosave(&mut cx)
        };
        self.scene_ok &= f.is_none(); // il segno del salvataggio nel titolo
        self.divisa_salvata(i, self.wins[i].doc.or(self.wins[i].file), f);
        if let Some(n) = f.filter(|_| self.wins[i].doc != f) {
            // Un documento nato qui è fra gli ultimi come uno aperto.
            if self.wins[i].file != f {
                let ora = self.now_min();
                self.fs.touch_recent(n, ora);
            }
            self.wins[i].file = f;
        }
        self.wins[i].doc = f;
        self.process_reqs();
        f
    }

    /// Prima di spegnere, riavviare o bloccare: tutti i fogli salvati.
    pub(super) fn save_all(&mut self) {
        self.fogli.due = None;
        for id in self.wins.iter().map(|w| w.id).collect::<Vec<_>>() {
            self.autosave(id);
        }
        self.sigilli_tick(true);
        self.siti.save();
    }

    /// Ctrl+S: salva e sigilla il documento del foglio. False se il foglio non ha documenti.
    pub(super) fn seal_win(&mut self, id: u32) -> bool {
        let Some(f) = self.autosave(id) else { return false };
        let new = self.fs.seal(f, self.now_min());
        self.index(id).into_iter().for_each(|i| self.wins[i].app.codice(haiku_testo::SIGILLATO));
        let at = self.fs.seals_of(f).first().map_or(0, |s| s.1);
        let (.., h, m) = crate::fs::date_of(at);
        let what = crate::lang::tr(if new { "Sigillato alle" } else { "Già sigillato alle" });
        self.aiuto.echo = Some((id, format!("{} {:02}:{:02} · {}", what, h, m, crate::lang::tr("Ctrl S")), self.now));
        self.scene_ok = false;
        true
    }

    /// Chiudere sigilla: il lavoro è salvato e la versione resta tra i sigilli del documento.
    pub(super) fn seal_on_close(&mut self, id: u32) {
        let ora = self.now_min();
        let altra = self.index(id).and_then(|i| self.wins[i].divisa.as_ref()?.doc);
        for f in self.autosave(id).into_iter().chain(altra).filter(|&f| self.fs.exists(f)).collect::<Vec<_>>() {
            self.fs.seal(f, ora);
        }
        // Chi si salva da sé lo fa adesso.
        self.index(id).into_iter().for_each(|i| self.wins[i].app.dorme(true));
    }

    /// Glifo dell'app nell'intestazione: la maniglia del documento.
    pub(super) fn glyph_rect(&self, f: &Rect) -> Rect {
        let hh = self.th.head_h;
        Rect::new(f.x + hh * 3 / 4, f.y + hh / 4, hh / 2, hh / 2)
    }

    /// La fascia di ogni foglio: quella dell'app, o quella del sistema se il documento è nel Cestino.
    pub(super) fn fasce_tick(&mut self) {
        for i in 0..self.wins.len() {
            let w = &self.wins[i];
            let via = w.doc.or(w.file).filter(|&f| w.app.kind() != AppKind::Files && self.fs.exists(f) && self.fs.nel_cestino(f));
            let f = self.stampa_fascia(w.id).or_else(|| w.app.fascia(&self.fs)).or_else(|| {
                via.map(|_| crate::app::Fascia { sym: Sym::Trash, testo: "Questo documento è nel Cestino.".into(), avviso: true, verbo: Some(("Rimettilo a posto".into(), 0, ui::Peso::Normale)), chiudi: Some(0) })
            });
            if f != self.wins[i].fascia {
                let prima = self.fascia_h(i);
                (self.wins[i].fascia, self.wins[i].fascia_via, self.scene_ok) = (f, false, false);
                // Un contenuto che non cambia misura non cede il posto: cresce il foglio.
                if self.wins[i].app.rigida() && !self.wins[i].full {
                    self.wins[i].frame.h += self.fascia_h(i) - prima;
                }
            }
        }
    }

    /// Quanto prende la fascia del foglio `i` sotto il titolo.
    pub(super) fn fascia_h(&self, i: usize) -> i32 {
        let w = &self.wins[i];
        if w.fascia.is_some() && !w.fascia_via && !self.slim(i) && !self.bare(i) { ui::fascia_h(&self.th) } else { 0 }
    }

    /// Un clic sulla fascia: il verbo, o la × che la toglie finché non cambia.
    pub(super) fn fascia_press(&mut self, i: usize, x: i32, y: i32) {
        let ([b, c], Some(f)) = (self.wins[i].fascia_r, self.wins[i].fascia.clone()) else { return };
        let id = match (b.contains(x, y), c.contains(x, y)) {
            (true, _) => f.verbo.map(|v| v.1),
            (_, true) => f.chiudi,
            _ => None,
        };
        let Some(id) = id else { return };
        self.scene_ok = false;
        if id == 0 {
            self.wins[i].fascia_via = true;
            if let Some(f) = self.wins[i].doc.or(self.wins[i].file).filter(|_| b.contains(x, y)) {
                self.fs.restore(f);
            }
            return;
        }
        match (f.sym, id) {
            (Sym::Print, stampa::VAI) => return self.stampa_vai(),
            (Sym::Print, stampa::LASCIA) => return self.stampa_lascia(),
            _ => {}
        }
        let mut cx = ctx!(self);
        self.wins[i].app.menu(&mut cx, id);
        self.process_reqs();
    }

    /// Un clic sui comandi della scelta multipla del foglio `i`; vero se la capsula sta lì sotto.
    pub(super) fn scelti_premi(&mut self, i: usize, x: i32, y: i32) -> bool {
        let Some(&(r, id)) = self.wins[i].scelti_r.iter().find(|c| c.0.contains(x, y)) else { return false };
        if id != 0 {
            // Un comando che apre un menu lo apre qui.
            self.wins[i].app.hover(r.x, r.y);
            let mut cx = ctx!(self);
            self.wins[i].app.menu(&mut cx, id);
            self.process_reqs();
            self.scene_ok = false;
        }
        true
    }

    /// Il cartellino di un comando della scelta multipla.
    pub(super) fn scelti_nome(&self, i: usize, x: i32, y: i32) -> Option<(Rect, String)> {
        let &(r, id) = self.wins[i].scelti_r.iter().find(|c| c.0.contains(x, y)).filter(|c| c.1 != 0)?;
        let s = self.wins[i].app.scelti()?;
        let Some(m) = s.verbi.iter().find(|m| m.id == id) else { return Some((r, crate::lang::tr("Lascia la scelta").into())) };
        let n = crate::lang::tr(&m.label);
        let n = n.trim_end_matches('…');
        Some((r, if m.key.is_empty() { n.into() } else { alloc::format!("{n} · {}", m.key) }))
    }

    /// I comandi della scelta multipla del foglio `id`, per le prove.
    pub fn scelti_di(&self, id: u32) -> Vec<(Rect, u16)> {
        self.index(id).map_or(Vec::new(), |i| self.wins[i].scelti_r.clone())
    }

    /// La fascia in vista del foglio `id`: frase, pulsante e ×, per le prove.
    pub fn fascia_di(&self, id: u32) -> Option<(String, [Rect; 2])> {
        let i = self.index(id).filter(|&i| self.fascia_h(i) > 0)?;
        self.wins[i].fascia.as_ref().map(|f| (f.testo.clone(), self.wins[i].fascia_r))
    }

    /// Foglietto del foglio (clic sul glifo, «Informazioni»): nome e posto del documento, i sigilli
    /// per tornare a una versione di prima, i permessi dell'app. Un menu come gli altri, a parole.
    pub(super) fn sheet_card(&mut self, id: u32) {
        let f = self.autosave(id);
        let Some(i) = self.index(id) else { return };
        let mut v = vec![MenuItem::new(&self.wins[i].app.title(&self.fs), "", 0).enabled(false)];
        if let Some(f) = f {
            let dir = self.fs.display_name(self.fs.node(f).parent);
            v.push(MenuItem::new(&format!("{} {}", crate::lang::tr("In"), crate::lang::tr(&dir)), "", 27));
            v.push(MenuItem::sep());
            v.push(self.voce_versioni(f));
            v.push(MenuItem::new("Sigilla una versione", "Ctrl S", 44));
        }
        v.push(MenuItem::sep());
        v.push(MenuItem::new("Permessi dell'app", "", 28));
        let g = self.head_rect(i, |h| matches!(h, Head::Glyph)).unwrap_or_else(|| self.glyph_rect(&self.wins[i].frame));
        self.open_context(v, g.x, g.b() + 6, Some(id));
    }

    /// «Versioni…»: spenta finché non ce n'è una.
    pub(super) fn voce_versioni(&self, f: Id) -> MenuItem {
        MenuItem::new("Versioni…", "Ctrl Maiusc S", VERSIONI).sym(Sym::Clock).enabled(self.copie_disco.is_some() || !self.fs.seals_of(f).is_empty())
    }

    /// Il filo delle versioni del foglio `id`, o il confronto con `altro`: prende il posto dell'app finché non si
    /// chiude. Falso se il foglio non ha documenti.
    pub(super) fn versioni(&mut self, id: u32, altro: Option<Id>) -> bool {
        let Some((f, i)) = self.autosave(id).and_then(|f| Some((f, self.index(id)?))) else { return false };
        // Già aperto: si chiude, come ogni comando che si ripete.
        if altro.is_none() && self.wins[i].app.menus(&self.fs).first().is_some_and(|m| m.0 == "Versioni") {
            let mut cx = ctx!(self);
            self.wins[i].app.key(&mut cx, Key::Esc, Mods::NONE);
            return true;
        }
        self.scene_ok = false;
        let mut prestate = Vec::new();
        if let (None, Some(copie), Some(n)) = (altro, self.copie_disco, self.fs.rel(self.fs.docs, f)) {
            // Solo versioni dello stesso tipo: un testo illeggibile non prende il posto di uno buono.
            let ora = core::mem::discriminant(&self.fs.node(f).kind);
            let v = copie(&n).into_iter().map(|(at, b)| (at, crate::fs::Kind::dal_disco(&n, b))).filter(|v| core::mem::discriminant(&v.1) == ora).collect();
            prestate = self.fs.presta_sigilli(f, v);
        }
        if altro.is_none() && self.fs.seals_of(f).is_empty() {
            self.eco(id, crate::lang::say("Ancora nessuna versione: Ctrl S ne sigilla una", "No versions yet: Ctrl S seals one").into());
            return true;
        }
        let app = core::mem::replace(&mut self.wins[i].app, Box::new(apps::about::About::new()));
        self.wins[i].app = Box::new(apps::versioni::Versioni::new(app, f, altro, prestate, &mut self.fs));
        self.wins[i].cerca = false;
        true
    }

    /// `Req::Confronta`: apre il secondo documento e gli mette accanto il primo.
    pub fn confronta(&mut self, a: Id, b: Id) {
        let k = crate::app::app_for_file(&self.fs.node(b).kind, &self.fs.node(b).name);
        let id = self.open(k, Some(b));
        self.versioni(id, Some(a));
    }

    pub(super) fn eco(&mut self, id: u32, s: String) {
        self.aiuto.echo = Some((id, s, self.now));
        self.scene_ok = false;
    }

    /// Le versioni cambiate vanno sul disco: al più ogni 5 secondi, e prima di spegnere (`subito`).
    pub(super) fn sigilli_tick(&mut self, subito: bool) {
        let Some(scrivi) = self.seals_store.filter(|_| subito || self.now.wrapping_sub(self.fogli.scritti) >= 5000) else { return };
        self.fogli.scritti = self.now;
        if self.fs.sigilli_cambiati().is_some_and(|v| !scrivi(&v)) {
            self.fs.seals_scritti = 0; // il disco non risponde: si riprova
        }
    }

    /// Intestazione del foglio `i`: le linguette (il foglio da solo, o i fogli del fascicolo: al
    /// massimo 6, poi «+N») con glifo e titolo, poi al centro la zona libera con i verbi dell'app,
    /// con parola e segno o, se non c'è posto, solo il segno. Ricorda dove ha disegnato ogni parte;
    /// dà il cartellino del verbo sotto il puntatore, da disegnare sopra il contenuto.
    pub(super) fn paint_head(&mut self, p: &mut Painter, i: usize, focus: bool) -> Option<(Rect, String)> {
        if self.pollice() {
            self.paint_riga(p, i, focus);
            return None;
        }
        let (th, f, mx, my) = (self.head_theme(i), self.wins[i].frame, self.mx, self.my);
        if self.slim(i) {
            // Striscia: solo il fondo; l'app ci scrive il sito (zona = striscia intera).
            p.fill(Rect::new(f.x, f.y, f.w, SLIM), th.toolbar);
            (self.wins[i].zone, self.wins[i].lead, self.wins[i].head) = (Rect::new(f.x, f.y, f.w, SLIM), Rect::default(), Vec::new());
            return None;
        }
        let (hh, live) = (th.head_h, p.s >= 200);
        // Col cassetto «Personalizza la barra» i verbi si portano: niente passaggio né cartellini.
        let modo = self.overlay == Overlay::Barra;
        let hot = |r: &Rect| live && !modo && r.contains(mx, my);
        p.fill(Rect::new(f.x, f.y, f.w, hh), th.toolbar);
        // Comandi della finestra a sinistra, strumenti al centro, foglio (nome e tessera) a destra.
        let end = self.menu_button(&f).map_or(f.r(), |m| m.x) - 8;
        let start = self.head_x0(&f);
        // Verbi: larghezza con la parola e con il solo segno.
        let (b, fs, gap) = (hh * 6 / 10, th.fs_small, 4);
        let ik = b * 6 / 10;
        // Fino a tre verbi, quattro se fra loro si sceglie (le viste di Musica), gli altri sotto i tre
        // puntini coi loro nomi (Ivan 22/12/2026: nessuno sparisce); i separatori dell'app (`MenuItem::sep`) solo tra due verbi: un filo fra i
        // gruppi (Ivan 21/12/2026).
        let (mut verbs, mut altri): (Vec<MenuItem>, Vec<MenuItem>) = Default::default();
        let kind = self.wins[i].app.kind();
        let tolti: Vec<u16> = self.nascosti.iter().filter(|n| n.0 == kind).map(|n| n.1).collect();
        self.wins[i].app.senza(&tolti);
        let (testa, quanti) = self.verbi_del_titolo(i);
        for v in testa {
            let dove = if verbs.iter().filter(|v| !v.is_sep()).count() == quanti { &mut altri } else { &mut verbs };
            if !v.is_sep() || dove.last().is_some_and(|l| !l.is_sep()) {
                dove.push(v);
            }
        }
        if verbs.last().is_some_and(|l| l.is_sep()) {
            verbs.pop();
        }
        let full: Vec<i32> = verbs.iter().map(|v| if v.is_sep() { 9 } else { p.text_w(fs, &v.label) + 16 + if v.sym.is_some() { ik + 6 } else { 0 } }).collect();
        let icon: Vec<i32> = verbs.iter().zip(&full).map(|(v, &w)| if v.sym.is_some() && !v.is_sep() { b } else { w }).collect();
        let sum = |w: &[i32]| w.iter().map(|w| w + gap).sum::<i32>();
        // Le schede: il foglio davanti resta sempre tra le prime 6. Le fissate hanno la loro riga.
        let mut tabs = self.members(i);
        let fisse = self.unica_qui() && tabs.iter().any(|&t| self.wins[t].fissa);
        if tabs.is_empty() || fisse {
            tabs = vec![i];
        }
        let n = tabs.len();
        if self.wins[i].app.head_tool() {
            self.righe_fuori(i, false);
            return self.paint_pills(p, i, end, focus);
        }
        // Il nome finisce dove finisce la curva dell'angolo, non dentro (Ivan 21/12/2026, «libero, a 20
        // punti»).
        let end = if self.menu_button(&f).is_some() { end } else { f.r() - self.win_rad() + 2 };
        // Tasti di sistema: la barra laterale dopo i cerchi, l'ispettore prima del nome; tondi alti come
        // la capsula dei verbi, poi 8 punti.
        let lati = self.wins[i].app.lati();
        let lw = |k: usize| if lati[k].is_some() { b + 14 } else { 0 };
        let (lb, rb) = (lw(0), lw(1) + lw(2));
        let start = start + lb;
        // Ricerca (Ivan 21/12/2026): la casella al centro del titolo; la lente (30 punti, poi 15) se
        // salgono gli strumenti o se la casella non ci sta. La barra unica fa i conti con la lente.
        let cerca = self.wins[i].app.cerca();
        let lente = if cerca.is_some() { b + 21 } else { 0 };
        // Niente tessera di base (Ivan 20/12/2026): il nome del documento e, in grigio, quello dell'app.
        let ico = self.cfg.icone_titolo;
        let (ts, gk, pad) = (crate::stile::corpo(&th), if ico { hh * 6 / 10 } else { 0 }, if ico { 30 } else { 20 });
        // Prima il titolo, fino al 40% della larghezza (gli strumenti stanno nel resto, quelli che ci
        // stanno); il nome dell'app in grigio solo se accanto il titolo resta intero, così col poco
        // spazio (telefono a tasti) non resta «… · Appunti».
        let base = gk + pad;
        let per = (end - rb - start - base - 8).max(0).min(f.w * 40 / 100);
        let (name, title) = (self.wins[i].app.kind().name(), self.wins[i].app.title(&self.fs));
        let sub = format!("·  {name}");
        let (sw, tw0) = (p.text_w(ts, &sub) + 8, p.text_w_ex(ts, &title, Face::Ui, Weight::Bold));
        // Barra unica (Ivan 21/12/2026): la riga degli strumenti dell'app (`App::riga`) sale qui se ci
        // sta intera col titolo intero, e i verbi vanno accanto ai cerchi; il nome dell'app resta se ci
        // sta anche lui.
        let short = !self.con_parole(kind) && verbs.iter().any(|v| v.sym.is_some());
        // La capsula dei verbi, poi 15 punti come dai cerchi alla capsula.
        let vt = if verbs.is_empty() { 0 } else { sum(if short { &icon } else { &full }) + 23 + if altri.is_empty() { 0 } else { b + 16 } };
        let room = end - rb - start - base - tw0 - 8 - vt - lente;
        let riga = if self.unica_qui() { self.wins[i].app.riga(p, &th) } else { None };
        // Una riga senza niente dentro (il titolo che un programma si disegna) sparisce comunque.
        let sale = riga.filter(|v| v[2] == 0 || tw0 <= per && v[2] <= room);
        // Più schede: nel titolo finché ci stanno coi nomi interi e gli strumenti non salgono, se no in
        // una riga propria (bibbia §7); la persona può volerla sempre.
        let mut spazio = (end - rb - start - 24 - vt - lente).max(0);
        let nomi: i32 = tabs.iter().map(|&t| p.text_w_ex(ts, &self.wins[t].app.title(&self.fs), Face::Ui, Weight::Bold) + 24).sum();
        let fuori = n > 1 && self.unica_qui() && (n > 6 || sale.is_some() || nomi > spazio || self.nascosti.contains(&(kind, RIGA_SCHEDE)));
        self.righe_fuori(i, fuori);
        if fuori {
            tabs = vec![i];
        } else if n > 6 {
            if !tabs[..6].contains(&i) {
                tabs[5] = i;
            }
            tabs.truncate(6);
            spazio -= 40;
        }
        let (riga, sale) = if tabs.len() == 1 { (riga, sale) } else { (None, None) };
        let (sub, sw) = if tabs.len() == 1 && title != name && !self.wins[i].app.solo_titolo() && tw0 + sw <= per && sale.map_or(true, |v| v[2] + sw <= room) { (sub, sw) } else { (String::new(), 0) };
        let fixed = base + sw;
        let mut hits = Vec::new();
        // Le schede che un programma avrebbe nel suo titolo: le stesse capsule. Tutte finché hanno un posto decente, sempre
        // quella davanti, e le altre nel «+N».
        let sue = if tabs.len() == 1 { self.wins[i].app.schede().filter(|s| s.0.len() > 1) } else { None };
        let una = tabs.len() == 1 && sue.is_none();
        let tabs_x = if let Some((nomi, qui)) = sue {
            let max = (spazio / 84).max(1) as usize;
            let (primi, tutte) = (if nomi.len() > max { (max - 1).max(1) } else { max }, nomi.len());
            let dentro = |k: usize| k < primi && (qui < primi || k + 1 < primi) || k == qui;
            let fuori: Vec<MenuItem> = nomi.iter().enumerate().filter(|x| !dentro(x.0)).map(|(k, t)| MenuItem::new(t, "", SUE + k as u16)).collect();
            let voci: Vec<_> = nomi.into_iter().enumerate().filter(|x| dentro(x.0)).map(|(k, t)| (t, k == qui, Head::Sua(k))).collect();
            let (per, piu) = ((spazio - 40 * (voci.len() < tutte) as i32) / voci.len() as i32 - 24, fuori.len());
            self.paint_nel_titolo(p, i, voci, end, per, (piu, Head::Altri(fuori)), focus, &mut hits)
        } else if tabs.len() > 1 {
            let voci = tabs.iter().map(|&t| (self.wins[t].app.title(&self.fs), t == i, if t == i { Head::Glyph } else { Head::Tab(self.wins[t].id) })).collect();
            self.paint_nel_titolo(p, i, voci, end, spazio / tabs.len() as i32 - 24, (n - tabs.len(), Head::More), focus, &mut hits)
        } else {
            end + 8 - fixed - tw0.min(per)
        };
        if una {
            let (t, tw) = (i, tw0.min(per));
            let r = Rect::new(tabs_x, f.y, gk + pad + tw + sw, hh);
            // Senza tessera il «glifo» è il titolo stesso: un clic apre il foglietto (posto, sigilli).
            let g = if ico { Rect::new(r.r() - 12 - gk, f.y + (hh - gk) / 2, gk, gk) } else { r.inset_xy(4, 6) };
            let gh = if ico { g.inset(-4) } else { g };
            if hot(&gh) {
                p.rrect(gh, 6, th.hover);
            }
            hits.push((gh, Head::Glyph));
            if ico {
                match self.wins[t].app.tile() {
                    Some((ch, bg, fg)) => {
                        p.rrect(g, g.w / 4, bg);
                        let cw = p.text_w_ex(g.h * 3 / 5, &ch, Face::Ui, Weight::Bold);
                        p.text_ex(g.x + (g.w - cw) / 2, g.y + g.h / 8, g.h * 3 / 5, &ch, fg, Face::Ui, Weight::Bold);
                    }
                    None => draw_app(p, &mut self.icons, self.wins[t].app.kind().icon(), g),
                }
            }
            let c = if focus { th.text } else { th.text3 };
            let ty = f.y + (hh - ts * 5 / 4) / 2;
            let w = p.title_fit(r.x + 10, ty, ts, &title, c, per);
            if !sub.is_empty() {
                let st = self.wins[t].app.stato();
                if st == crate::app::Stato::Nessuno {
                    p.text(r.x + 18 + w, ty, ts, &sub, th.text3);
                } else {
                    // Il pallino racconta il documento: colore e forma (pieno, a metà, anello).
                    let (x, dw) = (r.x + 18 + w, p.text_w(ts, "·"));
                    let (prima, t0) = self.wins[t].stato;
                    if prima != st {
                        let salvato_ora = prima == crate::app::Stato::DaSalvare && st == crate::app::Stato::Salvato;
                        self.wins[t].stato = (st, if salvato_ora { self.now } else { 0 });
                    }
                    let (t0, prima) = if prima != st { (self.wins[t].stato.1, st) } else { (t0, prima) };
                    let fresco = st == crate::app::Stato::Salvato && prima == st && t0 != 0 && self.now.wrapping_sub(t0) < 1000;
                    // Scelta di Ivan: quieto, si accende solo se serve. Forma: 0 pieno, 1 a metà, 2 anello.
                    let (c, forma) = match st {
                        crate::app::Stato::Salvato if fresco => (th.green, 0),
                        crate::app::Stato::Salvato => (th.text3, 0),
                        crate::app::Stato::DaSalvare => (th.yellow, 2),
                        crate::app::Stato::Errore => (th.seal, 0),
                        _ => (th.accent, 1),
                    };
                    // A metà fra le due parole e sul mezzo delle lettere minuscole; piccolo, in sedicesimi.
                    let (cx, cy) = ((2 * x - 8 + dw + p.text_w(ts, "  ")) / 2 * 16, (ty + (ts * 3 + 2) / 4) * 16);
                    let d = if forma == 0 && c != th.seal { ts * 5 } else { ts * 15 / 2 };
                    p.seg(cx, cy, cx, cy, d, c);
                    if forma != 0 {
                        // Anello, o mezzo pieno: dentro torna il colore dell'intestazione.
                        let old = p.clip_dev();
                        if forma == 1 {
                            p.clip_to(Rect::new(cx / 16, f.y, f.w, hh));
                        }
                        p.seg(cx, cy, cx, cy, d - 44, th.toolbar);
                        p.set_clip_dev(old);
                    }
                    p.text(x + dw, ty, ts, sub.trim_start_matches('·'), th.text3);
                }
            }
        }
        p.fill(Rect::new(f.x, f.y + hh - 1, f.w, 1), th.sep);
        // Zona libera tra i comandi e il foglio; gli strumenti stanno al centro.
        let zone = Rect::new(start + 8, f.y, tabs_x - rb - start - 16, hh);
        // La casella sta al centro tra i verbi (accanto ai cerchi) e il nome, larga fino a 280; sotto i
        // 160 diventa lente, come quando salgono gli strumenti. Aperta dalla lente, sta sopra la zona. Coi
        // gettoni dei filtri si allarga.
        let largo = if cerca.as_ref().is_some_and(|c| c.0.filtri && !haiku_testo::filtri(&c.0.text).0.is_empty()) { 440 } else { 280 };
        let py = f.y + (hh - b) / 2 - 3;
        let cw = (zone.r() - 4 - zone.x - vt).min(largo);
        let mut casella = cerca.as_ref().filter(|_| sale.is_none() && cw >= 160).map(|_| Rect::new((f.cx() - cw / 2).clamp(zone.x + vt, zone.r() - 4 - cw), py, cw, b + 6));
        let lens = (cerca.is_some() && casella.is_none()).then(|| Rect::new(if rb > 0 { tabs_x - rb + 3 } else { tabs_x + 10 } - 15 - b - 6, py, b + 6, b + 6));
        let zone = Rect::new(zone.x, zone.y, zone.w - lens.map_or(0, |_| lente), hh);
        self.wins[i].sopra = lens.is_some() && (self.wins[i].cerca || self.wins[i].app.cerca_ferma());
        // Ivan 21/12/2026: la lente si allarga sul posto in casella, verso sinistra, e spinge via gli
        // elementi accanto; fuori dalla casella (o Esc) torna lente.
        let mut zone = zone;
        if let Some(l) = lens.filter(|_| self.wins[i].sopra) {
            let w = (l.r() - zone.x - vt - 16).clamp(0, largo);
            let c = Rect::new(l.r() - w, py, w, b + 6);
            zone.w = zone.w.min(c.x - 8 - zone.x).max(0);
            casella = Some(c);
        }
        // La riga salita sta al centro del foglio dopo i verbi; quella dell'app con la barra (File)
        // prende tutto lo spazio, come il percorso nell'intestazione di Dolphin. Sale e scende in 200 ms.
        let (tool, now, old, su) = (self.wins[i].app.has_toolbar(), self.now, self.wins[i].unica, sale.is_some());
        let x = sale.map_or(0, |v| if tool { zone.x + vt } else { (f.cx() - v[2] / 2).min(zone.r() - v[2]).max(zone.x + vt) } - f.x);
        // L'app lo sa prima di disegnare: lassù le voci si fanno alte come i verbi, i menu le seguono.
        if riga.is_some() || old.is_some() {
            let (diviso, v) = (self.divide(i), sale.or(riga).unwrap_or_default());
            let da = self.area_app(i).x - f.x;
            let x = if diviso && !su { (f.w - v[2]) / 2 } else { x };
            self.wins[i].app.riga_su(su || diviso, if su || diviso { x - da - v[0] } else { 0 });
        }
        let riga = if su || self.divide(i) { self.wins[i].app.riga(p, &th) } else { riga };
        let band = riga.filter(|_| su).map(|v| Rect::new(x, (hh - v[3]) / 2, if tool { zone.r() - f.x - x } else { v[2] }, v[3]));
        self.wins[i].unica = riga.map(|v| match old {
            None => (su, now.wrapping_sub(200), band.unwrap_or_default(), v),
            Some((s0, t0, b0, _)) => {
                let t0 = if s0 != su { now.wrapping_sub(200 - now.wrapping_sub(t0).min(200)) } else { t0 };
                (su, t0, band.unwrap_or(b0), v)
            }
        });
        let e = self.su_e(i).0;
        self.wins[i].zone = match self.wins[i].unica {
            Some((true, _, b, _)) if tool && e == 1024 && !self.wins[i].sopra => Rect::new(f.x + b.x, f.y + b.y, b.w, b.h),
            _ => Rect::default(),
        };
        let w = if short { &icon[..] } else { &full[..] };
        // Quelli che non ci stanno passano sotto i tre puntini, un tondo a 10 punti dalla capsula.
        let mut k = w.len();
        let pt = |k: usize| if k < w.len() || !altri.is_empty() { b + 16 } else { 0 };
        while k > 0 && (sum(&w[..k]) + pt(k) > zone.w + gap || verbs[k - 1].is_sep()) {
            k -= 1;
        }
        // Spinti via dalla casella che si allarga: tornano quando si chiude.
        let via = casella.is_some_and(|c| c.x < zone.x + vt);
        let (k, pt) = if via { (0, 0) } else { (k, pt(k)) };
        let w = &w[..k];
        altri = verbs.split_off(k).into_iter().skip_while(MenuItem::is_sep).chain(altri).collect();
        let total = sum(w) - gap + pt;
        // Al centro della barra del titolo (Ivan 20/12/2026, seconda volta); accanto ai cerchi se al
        // centro c'è la casella di Cerca.
        let mid = (f.cx() - total / 2).min(zone.r() - total - 8).max(zone.x + 6);
        let e = if cerca.is_some() { 1024 } else { e };
        let mut vx = mid + (zone.x + 6 - mid) * e / 1024;
        let mut tip = None;
        for (k, l) in lati.iter().enumerate() {
            let Some((id, on)) = *l else { continue };
            // 15 punti dai cerchi e dal nome, come la capsula dei verbi.
            let r = Rect::new(match k { 0 => start - lb + 8, 1 => tabs_x - lw(1) + 3, _ => tabs_x - rb + 3 }, f.y + (hh - b) / 2 - 3, b + 6, b + 6);
            let (s, label, mut key) = POSTI[k];
            p.rrect(r, r.h / 2, if on { th.sel_soft } else if hot(&r) { th.hover } else { mix(th.toolbar, th.text, 9) });
            draw_sym(p, &mut self.icons, s, r.centered(ik, ik), if on && focus { th.accent } else if focus { th.text } else { th.text3 });
            let it = MenuItem::new(label, key, id).sym(s).on(on);
            if hot(&r) {
                // Il posto sotto ha il nome che gli dà l'app nel suo menu («Terminale · F4»).
                let voce = self.wins[i].app.menus(&self.fs).into_iter().flat_map(|m| m.1).find(|v| k == 2 && v.id == id);
                let nome = voce.map_or(it.label.clone(), |v| { key = v.key; v.label });
                tip = Some((r, format!("{nome} · {}", crate::lang::tr(key))));
            }
            hits.push((r, Head::Verb(it)));
        }
        if let Some((q, stato)) = &cerca {
            let on = self.wins[i].cerca && focus;
            if let Some(r) = lens.filter(|_| !self.wins[i].sopra) {
                let acc = self.wins[i].sopra || !q.text.is_empty();
                p.rrect(r, r.h / 2, if acc { th.sel_soft } else if hot(&r) { th.hover } else { mix(th.toolbar, th.text, 9) });
                draw_sym(p, &mut self.icons, Sym::Search, r.centered(ik, ik), if acc && focus { th.accent } else if focus { th.text } else { th.text3 });
                if hot(&r) {
                    tip = Some((r, crate::lang::tr("Cerca").into()));
                }
                hits.push((r, Head::Cerca(true)));
            }
            if let Some(r) = casella {
                tip = self.paint_casella(p, r, q, stato, on, &mut hits).or(tip);
            }
        }
        if k > 0 {
            p.rrect(Rect::new(vx - 6, zone.y + (hh - b) / 2 - 3, total - pt + 12, b + 6), (b + 6) / 2, mix(th.toolbar, th.text, 9));
        }
        if pt > 0 {
            let r = Rect::new(vx + if k > 0 { total - b } else { -6 }, zone.y + (hh - b) / 2 - 3, b + 6, b + 6);
            let on = self.menu_owner == Some(self.wins[i].id) && self.overlay == Overlay::Context && (self.menu_at.0 - r.x).abs() < 4;
            p.rrect(r, r.h / 2, if on { th.sel_soft } else if hot(&r) { th.hover } else { mix(th.toolbar, th.text, 9) });
            let c = if on && focus { th.accent } else if focus { th.text } else { th.text3 };
            for d in [-5, 0, 5] {
                p.seg((r.cx() + d) * 16, r.cy() * 16, (r.cx() + d) * 16, r.cy() * 16, 38, c);
            }
            if hot(&r) && !on {
                tip = Some((r, crate::lang::tr("Altri strumenti").into()));
            }
            hits.push((r, Head::Altri(altri)));
        }
        for ((v, &vw), &fw) in verbs.iter().zip(w).zip(&full) {
            let r = Rect::new(vx, zone.y + (hh - b) / 2, vw, b);
            vx += vw + gap;
            if v.is_sep() {
                p.fill(Rect::new(r.x + r.w / 2, r.y + 5, 1, b - 10), mix(th.toolbar, th.text, 22));
                if modo {
                    hits.push((r, Head::Verb(v.clone())));
                }
                continue;
            }
            let c = if !v.enabled { th.spento } else if focus { th.text } else { th.text3 };
            // Verbo acceso: le viste dell'app (come il selettore di GNOME).
            if v.checked {
                p.rrect(r, 6, th.sel_soft);
            }
            if v.enabled && hot(&r) {
                p.rrect(r, 6, th.hover);
                let key = crate::lang::tr(v.key);
                tip = match (short && v.sym.is_some(), key.is_empty()) {
                    (false, true) => None,
                    (false, false) => Some(key.into()),
                    (true, true) => Some(v.label.clone()),
                    (true, false) => Some(format!("{} · {}", v.label, key)),
                }
                .map(|s| (r, s));
            }
            let mut tx = r.x + 8 + (r.w - fw).max(0) / 2;
            if let Some(s) = v.sym {
                let sx = if short { r.x + (r.w - ik) / 2 } else { tx };
                draw_sym(p, &mut self.icons, s, Rect::new(sx, r.y + (b - ik) / 2, ik, ik), c);
                tx += ik + 6;
            }
            if !short || v.sym.is_none() {
                p.text(tx, r.y + (b - fs * 5 / 4) / 2, fs, &v.label, c);
            }
            if v.enabled || modo {
                hits.push((r, Head::Verb(v.clone())));
            }
        }
        let tip = self.paint_schede(p, i, focus, &mut hits).or(tip);
        self.wins[i].head = hits;
        tip
    }

    /// Come Safari: le schede sono pillole in fila; quella davanti è la zona dell'app (`App::head_tool`,
    /// il Browser ci disegna l'indirizzo), le altre restano strette con il segno e il titolo.
    fn paint_pills(&mut self, p: &mut Painter, i: usize, end: i32, focus: bool) -> Option<(Rect, String)> {
        let (th, f, mx, my) = (self.head_theme(i), self.wins[i].frame, self.mx, self.my);
        let (hh, gap) = (th.head_h, 6);
        let b = (hh - 12).clamp(26, 36);
        let live = p.s >= 200;
        let hot = |r: &Rect| live && r.contains(mx, my);
        // Tutte le schede del fascicolo (niente «+N»): oltre 6, o se non c'è posto, solo la tessera. Le
        // fissate hanno la loro riga.
        let mut tabs = self.members(i);
        tabs.retain(|&t| t == i || !self.unica_qui() || !self.wins[t].fissa);
        if tabs.is_empty() {
            tabs.push(i);
        }
        let lw = self.wins[i].app.lead_w();
        let s0 = self.head_x0(&f);
        self.wins[i].lead = if lw > 0 { Rect::new(s0 + 8, f.y + (hh - b) / 2, lw, b) } else { Rect::default() };
        let x0 = s0 + 10 + if lw > 0 { lw + 4 } else { 0 };
        let n = tabs.len() as i32;
        let room = end - x0 - gap * (n - 1);
        let tight = n > 6 || (room - 460) / (n - 1).max(1) < 90;
        let wo = if n == 1 { 0 } else if tight { b + 8 } else { ((room - 460) / (n - 1)).min(180) };
        // Una scheda sola: la barra al centro, non da bordo a bordo (come Safari).
        let aw = if n == 1 { room.min(720) } else { room - wo * (n - 1) };
        let mut x = if n == 1 { x0 + (room - aw) / 2 } else { x0 };
        let (mut hits, mut tip) = (Vec::new(), None);
        for &t in &tabs {
            let w = if t == i { aw } else { wo };
            let r = Rect::new(x, f.y + (hh - b) / 2, w, b);
            x += w + gap;
            if t == i {
                self.wins[i].zone = r;
                continue;
            }
            p.rrect(r, b / 2, if hot(&r) { th.hover } else { mix(th.toolbar, th.text, 10) });
            let k = b * 5 / 8;
            let g = if tight { r.centered(k, k) } else { Rect::new(r.x + 8, r.y + (b - k) / 2, k, k) };
            match self.wins[t].app.tile() {
                Some((ch, bg, fg)) => {
                    p.rrect(g, g.w / 4, bg);
                    p.text_center(g, g.h * 3 / 5, &ch, fg, Weight::Bold);
                }
                None => draw_app(p, &mut self.icons, self.wins[t].app.kind().icon(), g),
            }
            let title = self.wins[t].app.title(&self.fs);
            if tight {
                if hot(&r) {
                    tip = Some((r, title));
                }
            } else {
                p.text_fit(g.r() + 8, r.y + (b - th.fs_small * 5 / 4) / 2, th.fs_small, &title, if focus { th.text2 } else { th.text3 }, r.r() - g.r() - 16, Weight::Regular);
            }
            hits.push((r, Head::Tab(self.wins[t].id)));
        }
        p.fill(Rect::new(f.x, f.y + hh - 1, f.w, 1), th.sep);
        let tip = self.paint_schede(p, i, focus, &mut hits).or(tip);
        self.wins[i].head = hits;
        tip
    }

    /// I colori della sera, a ogni ora: per i fogli al buio (`App::buio`) e l'anteprima di un video.
    pub(super) fn sera(&self) -> Theme {
        self.tema(crate::config::Mode::Auto, 20)
    }

    /// I colori del foglio `i`: al buio se lo chiede, se no la luce scelta per l'app, se no quelli dell'ora.
    pub(super) fn tema_di(&self, i: usize) -> Theme {
        let app = &self.wins[i].app;
        match self.luci.iter().find(|l| l.0 == app.kind()) {
            _ if app.buio() => self.sera(),
            Some(&(_, scura)) if scura != self.th.dark => self.tema(crate::config::Mode::Auto, if scura { 20 } else { 12 }),
            _ => self.th,
        }
    }

    /// Tema dell'intestazione del foglio `i`: quello di sistema, o sopra il colore chiesto dall'app.
    pub(super) fn head_theme(&self, i: usize) -> Theme {
        let th = self.tema_di(i);
        self.wins[i].app.head_color().map_or(th, |c| th.over(c))
    }

    /// Telefono a tocco (docs/telefono.md §5.1): la pagina va da bordo a bordo, senza linguetta, glifo,
    /// sigillo né righe. In cima la riga del titolo: ‹ se l'app dichiara il verbo Indietro (× se
    /// Chiudi), il titolo grande dell'app o quello più piccolo della pagina (`App::pagina`, vuoto =
    /// nessuno), a destra i verbi col solo segno, finché lasciano al titolo metà riga (senza segno:
    /// pulsante pieno con la parola, come «Fatto»), e il ☰ per ultimo. Tutti i comandi sono nel ☰.
    fn paint_riga(&mut self, p: &mut Painter, i: usize, focus: bool) {
        let (th, f) = (self.th, self.wins[i].frame);
        let (cy, ink, b) = (f.y + self.head_h() / 2, if focus { th.text } else { th.text3 }, 44);
        let mut verbs = self.wins[i].app.head();
        verbs.retain(|v| !v.is_sep());
        // Barra laterale e ispettore, che qui si aprono sopra: i primi segni dopo Indietro.
        let lati = self.wins[i].app.lati();
        let mut posti = POSTI.into_iter().zip(lati).filter_map(|((s, t, _), l)| l.map(|(id, on)| MenuItem::new(t, "", id).sym(s).on(on))).collect::<Vec<_>>();
        let mut hits = Vec::new();
        let mut x = f.x + 16;
        if let Some(v) = verbs.iter().position(|v| matches!(v.sym, Some(Sym::Back | Sym::Close))).map(|k| verbs.remove(k)) {
            let r = Rect::new(f.x + 4, cy - b / 2, b, b);
            draw_sym(p, &mut self.icons, v.sym.unwrap_or(Sym::Back), r.inset(11), ink);
            hits.push((r, Head::Verb(v)));
            x = r.r() + 2;
        }
        posti.append(&mut verbs);
        let mut verbs = posti;
        let m = self.menu_button(&f).unwrap_or_default();
        draw_sym(p, &mut self.icons, Sym::List, m.inset(11), ink);
        // Ricerca: accesa, la casella prende la riga al posto di titolo e verbi; se no una lente.
        let cerca = self.wins[i].app.cerca();
        self.wins[i].sopra = cerca.is_some() && (self.wins[i].cerca || self.wins[i].app.cerca_ferma());
        if let Some((q, stato)) = cerca.as_ref().filter(|_| self.wins[i].sopra) {
            let r = Rect::new(x, cy - 18, m.x - 8 - x, 36);
            self.paint_casella(p, r, q, stato, focus && self.wins[i].cerca, &mut hits);
            self.wins[i].head = hits;
            return;
        }
        let mut e = m.x;
        if let Some((q, _)) = &cerca {
            let r = Rect::new(e - b, cy - b / 2, b, b);
            draw_sym(p, &mut self.icons, Sym::Search, r.inset(11), if q.text.is_empty() { ink } else { th.accent });
            hits.push((r, Head::Cerca(true)));
            e = r.x;
        }
        let ws: Vec<i32> = verbs.iter().map(|v| if v.sym.is_some() { b } else { p.text_w_ex(th.fs, &v.label, Face::Ui, Weight::Bold) + 36 }).collect();
        let mut n = ws.len().min(3);
        while n > 0 && ws[..n].iter().sum::<i32>() > (f.w - b) / 2 - (m.x - e) {
            n -= 1;
        }
        verbs.truncate(n);
        for (v, w) in verbs.into_iter().zip(ws).rev() {
            let c = if v.enabled { ink } else { th.spento };
            let r = match v.sym {
                Some(s) => {
                    let r = Rect::new(e - b, cy - b / 2, b, b);
                    draw_sym(p, &mut self.icons, s, r.inset(11), c);
                    r
                }
                None => {
                    let r = Rect::new(e - w, cy - 18, w - 4, 36);
                    p.rrect(r, 18, if v.enabled { th.accent } else { th.sep });
                    p.text_center(r, th.fs, &v.label, th.window, Weight::Bold);
                    r
                }
            };
            e = r.x;
            if v.enabled {
                hits.push((r, Head::Verb(v)));
            }
        }
        let (t, ts) = match self.wins[i].app.pagina() {
            Some(t) => (t, th.fs * 6 / 5),
            None => (self.wins[i].app.title(&self.fs), th.fs * 12 / 7),
        };
        p.text_fit(x, cy - ts * 5 / 8, ts, &t, ink, e - x - 8, Weight::Bold);
        self.wins[i].head = hits;
    }

    /// Cartellino sotto un verbo della zona libera: nome e tasto.
    pub(super) fn paint_tip(&self, p: &mut Painter, (r, s): (Rect, String)) {
        let fs = self.th.fs_small;
        let w = p.text_w(fs, &s) + 20;
        // Sotto il verbo, o sopra se è in fondo allo schermo (telefono).
        let y = if r.b() + fs + 18 > self.h { r.y - fs - 18 } else { r.b() + 6 };
        let t = Rect::new(r.cx() - w / 2, y, w, fs + 12);
        // Una capsula d'inchiostro con le parole color carta (bibbia, tavola 9).
        let t = Rect::new(t.x.clamp(6, (self.w - t.w - 6).max(6)), t.y, t.w, t.h);
        p.rrect(t, t.h / 2, self.th.text);
        p.text(t.x + 10, t.y + (t.h - fs * 5 / 4) / 2, fs, &s, self.th.window);
    }

    /// Casella di Cerca del titolo (`ui::search_field`) coi suoi clic; ritorna il cartellino della ×.
    fn paint_casella(&mut self, p: &mut Painter, r: Rect, q: &ui::TextField, stato: &str, on: bool, hits: &mut Vec<(Rect, Head)>) -> Option<(Rect, String)> {
        let m = (self.mx, self.my);
        let x = ui::search_field(p, &mut self.icons, r, q, on, crate::lang::tr("Cerca"), stato, m, &self.th);
        // Prima la ×, che sta sopra la casella.
        hits.extend(x.map(|x| (x, Head::Cancella)));
        hits.push((r, Head::Cerca(false)));
        x.filter(|x| x.contains(m.0, m.1) && self.overlay == Overlay::None).map(|x| (x, cancella()))
    }

    /// Dove è stata disegnata la prima parte dell'intestazione del foglio `i` che risponde a `want`.
    pub(super) fn head_rect(&self, i: usize, want: impl Fn(&Head) -> bool) -> Option<Rect> {
        self.wins[i].head.iter().find(|h| want(&h.1)).map(|h| h.0)
    }

    /// Parte dell'intestazione del foglio `i` in (x, y).
    pub(super) fn head_at(&self, i: usize, x: i32, y: i32) -> Option<Head> {
        self.wins[i].head.iter().find(|h| h.0.contains(x, y)).map(|h| h.1.clone())
    }

    /// Per i test e le anteprime: parti dell'intestazione del foglio `id` (glifo, linguette col
    /// titolo, «+N», verbi) e dove sono.
    pub fn head_view(&self, id: u32) -> Vec<(Rect, String)> {
        let Some(i) = self.index(id) else { return Vec::new() };
        let name = |h: &Head| match h {
            Head::Glyph => "glifo".into(),
            Head::Tab(t) => self.index(*t).map(|k| self.wins[k].app.title(&self.fs)).unwrap_or_default(),
            Head::More => "+N".into(),
            Head::Verb(it) => it.label.clone(),
            Head::Altri(_) => "…".into(),
            Head::Cerca(l) => if *l { "lente" } else { "Cerca" }.into(),
            Head::Cancella => "Cancella".into(),
            Head::Chiudi(t) => format!("× {}", self.index(*t).map(|k| self.wins[k].app.title(&self.fs)).unwrap_or_default()),
            Head::Nuova => "+".into(),
            Head::Sua(k) => self.wins[i].app.schede().and_then(|s| s.0.get(*k).cloned()).unwrap_or_default(),
        };
        self.wins[i].head.iter().map(|(r, h)| (*r, name(h))).collect()
    }

    /// Clic su una parte dell'intestazione del foglio `id`.
    pub(super) fn head_click(&mut self, id: u32, h: Head) {
        match h {
            Head::Glyph => self.sheet_card(id),
            Head::Tab(t) => self.premi_scheda(id, t),
            Head::Chiudi(t) => self.close(t),
            Head::Nuova => self.apri_scheda(id),
            Head::Sua(k) => {
                let Some(i) = self.index(id) else { return };
                let mut cx = ctx!(self);
                self.wins[i].app.scheda(&mut cx, k, false);
                self.process_reqs();
                self.touched(id);
            }
            Head::More => {
                let Some(i) = self.index(id) else { return };
                let r = self.head_rect(i, |h| matches!(h, Head::More)).unwrap_or(self.wins[i].frame);
                let v = self.stack_items(i);
                self.open_context(v, r.x, r.b() + 6, Some(id));
            }
            Head::Altri(v) => {
                let Some(i) = self.index(id) else { return };
                let r = self.head_rect(i, |h| matches!(h, Head::Altri(_))).unwrap_or(self.wins[i].frame);
                self.open_context(v, r.x, r.b() + 6, Some(id));
            }
            Head::Verb(it) => {
                self.menu_owner = Some(id);
                self.run(it);
            }
            Head::Cerca(lente) => {
                let Some(i) = self.index(id) else { return };
                // La lente chiude la casella aperta come Esc; se no il clic le dà il fuoco.
                let chiudi = lente && self.wins[i].sopra;
                if chiudi {
                    let mut cx = ctx!(self);
                    self.wins[i].app.cerca_key(&mut cx, Key::Esc, Mods::NONE);
                }
                self.cerca_su(i, !chiudi);
                if !lente && self.gettone_premi(i, self.mx, self.my) {
                    return;
                }
                // Il clic mette il cursore dov'è (le app a cuore scrivono sempre in fondo).
                if let Some(c) = self.wins[i].app.cerca_mut().filter(|c| !lente && c.sotto(self.mx, self.my)) {
                    c.premi(self.mx, self.my, self.mods.shift, self.last_click.3);
                    self.drag = Drag::Campo { id, x: self.mx, y: self.my };
                }
                self.process_reqs();
            }
            Head::Cancella => {
                let Some(i) = self.index(id) else { return };
                self.cerca_su(i, true);
                let mut cx = ctx!(self);
                self.wins[i].app.cerca_key(&mut cx, Key::Backspace, ui::TUTTO);
                self.process_reqs();
            }
        }
    }

    /// Fogli del fascicolo del foglio `i`, le fissate prima, nell'ordine dato dalla persona; vuoto se è da solo.
    pub(super) fn members(&self, i: usize) -> Vec<usize> {
        let s = self.wins[i].stack;
        let mut v: Vec<usize> = (0..self.wins.len()).filter(|&k| s != 0 && self.wins[k].stack == s).collect();
        v.sort_by_key(|&k| (!self.wins[k].fissa, self.wins[k].ord));
        // Una fissata resta tale anche da sola.
        if v.len() < 2 && !v.iter().any(|&k| self.wins[k].fissa) {
            v.clear();
        }
        v
    }

    /// Voci del fascicolo (menu del foglio, «+N»): i suoi fogli, poi «Separa dal fascicolo».
    pub(super) fn stack_items(&self, i: usize) -> Vec<MenuItem> {
        let m = self.members(i);
        if m.is_empty() {
            return Vec::new();
        }
        let mut v: Vec<MenuItem> = m.iter().take(16).enumerate().map(|(k, &w)| MenuItem::new(&self.wins[w].app.title(&self.fs), "", STACK + k as u16).on(w == i)).collect();
        v.push(MenuItem::new("Separa dal fascicolo", "", 29).sym(Sym::Split));
        v
    }

    /// Il foglio `i` prende il posto (cornice, tavolo) del foglio `j` e si vede.
    fn take_place(&mut self, i: usize, j: usize) {
        let (f, full, saved, space, home, righe) = { let w = &self.wins[j]; (w.frame, w.full, w.saved, w.space, w.home_space, w.righe) };
        let w = &mut self.wins[i];
        (w.frame, w.full, w.saved, w.space, w.home_space, w.min, w.righe) = (f, full, saved, space, home, false, righe);
    }

    /// Fascicolo: il foglio `id` viene davanti al posto di quello che c'era, che resta dietro.
    pub(super) fn to_front(&mut self, id: u32) {
        let Some(i) = self.index(id) else { return };
        let s = self.wins[i].stack;
        if let Some(j) = self.wins.iter().rposition(|w| s != 0 && w.stack == s).filter(|&j| j > i) {
            self.take_place(i, j);
            self.wins[j].min = true;
        }
    }

    /// Unisce il foglio `id` (trascinato) al fascicolo del foglio `to`, o ne fa uno: prende il suo
    /// posto e resta davanti.
    pub(super) fn stack_join(&mut self, id: u32, to: u32) {
        self.unstack(id);
        let (Some(i), Some(t)) = (self.index(id), self.index(to)) else { return };
        if self.wins[t].stack == 0 {
            self.fogli.stacks += 1;
            self.wins[t].stack = self.fogli.stacks;
        }
        self.wins[i].stack = self.wins[t].stack;
        self.take_place(i, t);
        self.wins[t].min = true;
        self.scene_ok = false;
    }

    /// Il foglio `id` esce dal fascicolo (chiuso, terminato o separato): se si vedeva, il prossimo
    /// prende il suo posto; un fascicolo rimasto con un foglio solo si scioglie.
    pub(super) fn unstack(&mut self, id: u32) {
        let Some(i) = self.index(id) else { return };
        let s = core::mem::take(&mut self.wins[i].stack);
        let rest: Vec<usize> = (0..self.wins.len()).filter(|&k| s != 0 && self.wins[k].stack == s).collect();
        if let Some(&k) = rest.last().filter(|&&k| k < i && !self.wins[i].min) {
            self.take_place(k, i);
        }
        if let [k] = rest[..] {
            if !self.wins[k].fissa {
                self.wins[k].stack = 0;
            }
        }
    }

    /// Il foglio che si vede subito dietro al foglio `i`, sullo stesso tavolo (per unirli da tastiera).
    pub(super) fn under(&self, i: usize) -> Option<usize> {
        let sp = self.wins[i].space;
        self.wins[..i].iter().rposition(|w| w.space == sp && !w.min)
    }

    /// «Separa dal fascicolo»: il foglio torna da solo, un poco più in basso, davanti.
    pub(super) fn separate(&mut self, id: u32) {
        self.unstack(id);
        let d = self.th.head_h;
        if let Some(i) = self.index(id) {
            self.wins[i].frame.x += d;
            self.wins[i].frame.y += d;
        }
        self.focus_id(id);
    }

    /// Mentre si trascina il foglio `id`: il foglio con l'intestazione in (x, y), a cui unirsi.
    pub(super) fn join_target(&self, id: u32, x: i32, y: i32) -> Option<u32> {
        if !self.seal() {
            return None;
        }
        let w = self.wins.iter().rev().find(|w| w.id != id && w.space == self.space && !w.min && w.frame.contains(x, y))?;
        let i = self.index(w.id)?;
        (y < w.frame.y + self.th.head_h + self.righe_h(i)).then_some(w.id)
    }

    /// Il foglio a cui si unirà quello trascinato: bordo e intestazione d'accento.
    pub(super) fn paint_join(&self, p: &mut Painter) {
        let Some(r) = self.fogli.join.and_then(|t| self.index(t)).map(|k| self.wins[k].frame) else { return };
        let th = self.th;
        p.rrect(Rect::new(r.x, r.y, r.w, th.head_h), self.win_rad(), fade(th.accent, 60));
        p.stroke(r.inset(-2), self.win_rad() + 2, 2, th.accent);
    }
}
