//! La stampa vista dalla persona: Ctrl+P (o «Stampa…» nel ☰) sul foglio davanti mette la fascia con la
//! stampante e le pagine; Invio stampa, Esc lascia perdere. Il lavoro sta nell'isola delle attività e va
//! avanti anche col foglio chiuso. Disegno e invio: `crate::stampa`.
use super::*;
use crate::lang::say;
use crate::stampa::{self, Lavoro as Stampa, Stampante};

/// «Stampa…», e i comandi della fascia.
pub(super) const STAMPA: u16 = 61;
pub(super) const VAI: u16 = 62;
pub(super) const LASCIA: u16 = 63;

/// La fascia di stampa di un foglio.
pub(super) struct Proposta {
    win: u32,
    file: Id,
    pagine: usize,
    stampante: Option<Stampante>,
    /// Invio stampa: finché non si batte altro.
    invio: bool,
}

/// La stampante che si propone: la prima che si può usare, se no la prima che c'è.
fn prima() -> Option<Stampante> {
    let mut v = stampa::stampanti();
    v.sort_by_key(|s| s.motivo.is_some());
    v.into_iter().next()
}

impl Desk {
    /// Il file che il foglio `i` stamperebbe: quello scelto in File, se no il suo documento.
    fn da_stampare(&self, i: usize) -> Option<Id> {
        let w = &self.wins[i];
        if w.app.chiede_permessi() {
            return None;
        }
        let f = if w.app.kind() == AppKind::Files { w.app.selected() } else { w.doc.or(w.file) }?;
        let n = self.fs.get(f)?;
        let low = n.name.to_ascii_lowercase();
        let si = match n.kind {
            crate::fs::Kind::Image { .. } | crate::fs::Kind::Text(_) | crate::fs::Kind::Code(_) | crate::fs::Kind::Rich(_) => true,
            // Un PDF lo stampa il suo foglio (da File prima si apre).
            crate::fs::Kind::Office(_) if low.ends_with(".pdf") && crate::apps::iso::ready() => w.app.fogli().is_some() || w.app.kind() == AppKind::Files,
            crate::fs::Kind::Office(_) => [".pdf", ".docx", ".odt", ".xlsx", ".ods", ".csv"].iter().any(|e| low.ends_with(e)),
            _ => false,
        };
        si.then_some(f)
    }

    /// La voce «Stampa…» del foglio `i`, se ha qualcosa da stampare.
    pub(super) fn voce_stampa(&self, i: usize) -> Option<MenuItem> {
        self.da_stampare(i).map(|_| MenuItem::new("Stampa…", "Ctrl P", STAMPA).sym(Sym::Print))
    }

    /// Ctrl+P: la fascia compare, o se c'è già si stampa. Falso se il foglio non ha niente da stampare.
    pub(super) fn stampa_apri(&mut self, id: u32) -> bool {
        if self.proposta.as_ref().is_some_and(|p| p.win == id) {
            self.stampa_vai();
            return true;
        }
        // Quello che si è appena scritto va sulla carta.
        self.autosave(id);
        let Some(mut file) = self.index(id).and_then(|i| self.da_stampare(i)) else { return false };
        let (mut id, pdf) = (id, self.fs.node(file).name.to_ascii_lowercase().ends_with(".pdf"));
        if pdf && crate::apps::iso::ready() && self.index(id).is_some_and(|i| self.wins[i].app.kind() == AppKind::Files) {
            self.open_file(file);
            let Some(w) = self.top_index().map(|i| &self.wins[i]).filter(|w| w.app.fogli().is_some()) else { return true };
            (id, file) = (w.id, w.file.unwrap_or(file));
        }
        let Some(pagine) = self.index(id).and_then(|i| self.wins[i].app.fogli()).or_else(|| stampa::pagine(&self.fs, file, &mut self.fonts)) else { return false };
        self.proposta = Some(Proposta { win: id, file, pagine, stampante: prima(), invio: true });
        self.scene_ok = false;
        true
    }

    /// La fascia di stampa del foglio `id`.
    pub(super) fn stampa_fascia(&self, id: u32) -> Option<crate::app::Fascia> {
        let p = self.proposta.as_ref().filter(|p| p.win == id)?;
        let (testo, si) = match &p.stampante {
            None => (String::from(say("Nessuna stampante collegata.", "No printer connected.")), false),
            Some(Stampante { nome, motivo: Some(m), .. }) => (format!("{nome}: {}", crate::lang::tr(m)), false),
            // Il PDF si sta ancora aprendo (o chiede la password).
            Some(Stampante { nome, .. }) if p.pagine == 0 => (nome.clone(), false),
            Some(s) => {
                let n = if p.pagine == 1 { String::from(say("1 pagina A4", "1 A4 page")) } else { format!("{} {}", p.pagine, say("pagine A4", "A4 pages")) };
                let c = if s.caps.color { say("a colori", "in colour") } else { say("in bianco e nero", "in black and white") };
                (format!("{} · {n} · {c}", s.nome), true)
            }
        };
        let verbo = si.then(|| (say("Stampa", "Print").into(), VAI, ui::Peso::Principale));
        Some(crate::app::Fascia { sym: Sym::Print, testo, avviso: false, verbo, chiudi: Some(LASCIA) })
    }

    pub(super) fn stampa_lascia(&mut self) {
        self.proposta = None;
        self.scene_ok = false;
    }

    /// Manda in coda la stampa della fascia.
    pub(super) fn stampa_vai(&mut self) {
        let Some(p) = self.proposta.take() else { return };
        self.scene_ok = false;
        let Some(s) = p.stampante.filter(|s| s.motivo.is_none()) else { return };
        let (nome, colore) = (s.nome.clone(), s.caps.color);
        let app = self.index(p.win).and_then(|i| self.wins[i].app.fogli()).map(|_| (p.win, p.pagine));
        match Stampa::nuovo(&self.fs, p.file, app, s, colore, &mut self.fonts) {
            Some(l) => self.stampe.push(l),
            None => self.notify(AppKind::Preview, say("Stampa non riuscita", "Could not print"), &nome),
        }
    }

    /// Invio ed Esc con la fascia di stampa sul foglio davanti; gli altri tasti passano, e da lì Invio è
    /// di nuovo dell'app: chi riprende a scrivere non stampa per sbaglio.
    pub(super) fn stampa_key(&mut self, id: u32, k: Key, m: Mods) -> bool {
        let Some(p) = self.proposta.as_mut().filter(|p| p.win == id && p.invio) else { return false };
        match k {
            Key::Enter if m == Mods::NONE => self.stampa_vai(),
            Key::Esc => self.stampa_lascia(),
            _ => {
                p.invio = matches!(k, Key::Char('p') if m.ctrl);
                return false;
            }
        }
        true
    }

    /// Porta avanti la prima stampa in coda; le altre aspettano.
    pub(super) fn stampa_tick(&mut self) {
        if self.proposta.as_ref().is_some_and(|p| self.index(p.win).is_none()) {
            self.stampa_lascia();
        }
        // Una stampante attaccata, tolta o che ha finito di dire che cosa sa fare cambia la fascia aperta.
        if let Some(p) = &mut self.proposta {
            let s = prima();
            let chi = |s: &Option<Stampante>| s.as_ref().map(|s| (s.id, s.motivo));
            if chi(&s) != chi(&p.stampante) {
                p.stampante = s;
                self.scene_ok = false;
            }
        }
        // Le pagine di un PDF arrivano quando l'app lo ha aperto, e cambiano se se ne tolgono.
        if let Some(p) = &mut self.proposta {
            if let Some(n) = self.wins.iter().find(|w| w.id == p.win).and_then(|w| w.app.fogli()) {
                if n != p.pagine {
                    p.pagine = n;
                    self.scene_ok = false;
                }
            }
        }
        let (th, now) = (self.th, self.now);
        let Some(l) = self.stampe.first_mut() else { return };
        // Il foglio che disegna è chiuso, mostra un altro file, o non risponde: la stampa si chiude.
        let mut foglio = l.app.and_then(|(id, f)| self.wins.iter_mut().find(|w| w.id == id && w.file == Some(f)));
        if l.app.is_some() && (foglio.is_none() || l.attesa.is_some_and(|t| now.wrapping_sub(t) > 30_000)) {
            l.ferma = true;
        }
        let mut fasce = |pagina, n, dpi, chiedi| {
            let w = foglio.as_mut()?;
            if chiedi {
                w.app.chiedi_fascia(pagina, n, dpi);
                return None;
            }
            w.app.fascia_stampa()
        };
        let Some(r) = l.passo(now, &mut self.fonts, &th, &mut fasce) else { return };
        let l = self.stampe.remove(0);
        match r {
            Ok(()) if l.ferma => {}
            Ok(()) => self.notify(AppKind::Preview, say("Mandato alla stampante", "Sent to the printer"), &format!("{} · {}", l.nome, l.stampante.nome)),
            Err(e) => self.notify(AppKind::Preview, say("Stampa non riuscita", "Could not print"), &format!("{}: {}", l.stampante.nome, crate::lang::tr(e))),
        }
    }

    /// Le stampe in corso per l'isola delle attività.
    pub(super) fn stampe_lavori(&self) -> Vec<Lavoro> {
        let testo = |l: &Stampa| if l.ferma { String::from(say("mi fermo", "stopping")) } else if l.aspetta() { String::from(say("aspetta la stampante", "waiting for the printer")) } else { format!("{} {} {} {}", say("pagina", "page"), l.pagina(), say("di", "of"), l.pagine) };
        self.stampe.iter().map(|l| Lavoro { nome: format!("{} {}", say("Stampo", "Printing"), l.nome), testo: testo(l), percento: l.percento() }).collect()
    }

    /// La × sulla stampa `n`: se non è cominciata si toglie, se no si chiude in fretta.
    pub(super) fn stampa_ferma(&mut self, n: usize) {
        match n {
            0 => self.stampe.iter_mut().take(1).for_each(|l| l.ferma = true),
            n if n < self.stampe.len() => _ = self.stampe.remove(n),
            _ => {}
        }
    }
}
