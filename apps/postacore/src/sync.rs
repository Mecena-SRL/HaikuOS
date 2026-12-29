//! La casella vera: tiene IMAP e SMTP collegati alla `Rete` dell'app e allinea i messaggi. Quello che si fa
//! (sposta, segna, elimina) cambia subito qui e va al server appena si può: senza rete resta in coda da sé,
//! perché ogni messaggio ricorda com'è sul server (`srv`).
use super::*;
use crate::imap::{Cartella, Evento, Imap, Lavoro, Testata, Uso};
use crate::mime::{componi, Nuovo};
use crate::smtp::{Esito, Smtp};
use haiku_account::{oauth, capo, Conto};

/// Flusso 0 IMAP, 1 SMTP. `false`/`None`: non collegato o caduto.
pub trait Rete {
    fn apri(&mut self, k: usize, host: &str, porta: u16, cifrato: bool) -> bool;
    fn cifra(&mut self, k: usize) -> bool;
    fn scrivi(&mut self, k: usize, d: &[u8]) -> bool;
    fn leggi(&mut self, k: usize, b: &mut [u8]) -> Option<usize>;
    fn chiudi(&mut self, k: usize);
    /// Gli account nel cassetto cifrato (`Conto::salva`, separati da `\x1e`) e come si salva il proprio.
    fn conti(&mut self) -> String;
    fn salva_conto(&mut self, indirizzo: &str, dati: &str);
    /// Un allegato in Download.
    fn salva_file(&mut self, nome: &str, dati: &[u8]) -> bool;
}

/// Messaggi più recenti presi per cartella; «Carica altri» ne aggiunge altrettanti.
pub const PAGINA: u32 = 200;
/// Ogni quanto si guarda la posta in arrivo (ms).
const OGNI: u32 = 60_000;
/// Testi scaricati in anticipo per ogni cartella aperta.
const ANTICIPO: u16 = 40;
/// Quanto si scarica di un messaggio per leggerlo, e per salvarne un allegato: la memoria dell'app è finita.
const ANTEPRIMA: u32 = 1 << 20;
const TUTTO: u32 = 12 << 20;

#[derive(Default)]
pub struct Linea {
    imap: Option<Imap>,
    smtp: Option<(Smtp, usize)>,
    /// Non prima di quest'ora (ms) si ritenta.
    riprova: u32,
    /// Ultimo controllo dell'Arrivo (0 = subito).
    visto: u32,
    /// Cartelle da rileggere.
    vecchie: Vec<u8>,
    lette: Vec<u8>,
    anticipati: u16,
    /// Testo chiesto (cartella, uid).
    pub(crate) corpo: Option<(u8, u32)>,
    /// La ricerca da chiedere al server (cartella, parola) e le testate che mancano.
    pub(crate) cerca: Option<(u8, String)>,
    mancanti: Option<(u8, Vec<u32>)>,
    /// Il comando della copia in Inviata, da scrivere al prossimo giro.
    appeso: Vec<u8>,
    /// La password è stata rifiutata: si aspetta che l'utente la cambi.
    rifiutata: bool,
    /// Accesso Microsoft: il gettone e fino a quando vale (ms), la risposta HTTP che sta arrivando.
    gettone: Option<(String, u32)>,
    http: Option<Vec<u8>>,
    /// Un invio rifiutato: si ritenta solo se l'utente lo rimette in uscita.
    fallito: bool,
    pub stato: String,
}

/// Un accesso Microsoft in corso: il codice da scrivere e quando richiedere se è fatto.
#[derive(Clone)]
pub struct Accesso {
    conto: Conto,
    firma: String,
    /// Il codice da mostrare (vuoto finché Microsoft non lo manda) e dove scriverlo.
    pub codice: String,
    pub sito: String,
    dispositivo: String,
    ogni: u32,
    prossimo: u32,
}

impl Accesso {
    pub(crate) fn new(indirizzo: String, imap: String, smtp: String, firma: String) -> Accesso {
        let conto = Conto { indirizzo, segreto: String::new(), imap, smtp };
        Accesso { conto, firma, codice: String::new(), sito: String::new(), dispositivo: String::new(), ogni: 5000, prossimo: 0 }
    }
}

impl Linea {
    pub fn nuova() -> Linea {
        Linea::default()
    }
}

impl Posta {
    /// Da rileggere al prossimo giro (cartella aperta o allungata).
    pub(crate) fn linea_rileggi(&mut self, f: u8) {
        self.linea.lette.retain(|&x| x != f);
        (self.linea.corpo, self.linea.anticipati) = (None, 0);
    }

    pub(crate) fn linea_ritenta(&mut self) {
        self.linea.fallito = false;
    }

    pub(crate) fn linea_stato(&self) -> &str {
        &self.linea.stato
    }

    /// Il nome sul server della cartella `f` (le locali non ne hanno).
    pub(crate) fn sul_server(&self, f: u8) -> Option<&str> {
        let uso = match f {
            ARRIVO => Uso::Arrivo,
            CESTINO => Uso::Cestino,
            ARCHIVIO => Uso::Archivio,
            INVIATA => Uso::Inviata,
            SPAM => Uso::Spam,
            USCITA | BOZZE => return None,
            _ => return self.cartelle.get((f - ALTRE) as usize).map(|c| c.server.as_str()),
        };
        self.cartelle_fisse.iter().find(|c| c.uso == uso).map(|c| c.server.as_str())
    }

    fn di_cartella(&self, server: &str) -> Option<u8> {
        (0..ALTRE + self.cartelle.len() as u8).find(|&f| self.sul_server(f) == Some(server))
    }

    /// Le cartelle del server: quelle con un uso al loro posto fisso, le altre in coda.
    fn prendi_cartelle(&mut self, v: Vec<Cartella>) {
        let (mut fisse, mut altre): (Vec<Cartella>, Vec<Cartella>) = (Vec::new(), Vec::new());
        for c in v {
            if c.uso != Uso::Altro && !fisse.iter().any(|x| x.uso == c.uso) {
                fisse.push(c);
            } else if c.uso != Uso::Bozze && altre.len() < 100 {
                altre.push(c);
            }
        }
        altre.sort_by(|a, b| a.nome.cmp(&b.nome));
        if fisse != self.cartelle_fisse || altre != self.cartelle {
            (self.cartelle_fisse, self.cartelle, self.dirty) = (fisse, altre, true);
        }
    }

    /// Toglie il messaggio `i` tenendo a posto chi punta agli altri.
    pub(crate) fn togli(&mut self, i: usize) {
        self.msgs.remove(i);
        let giu = |k: usize| (k != i).then(|| k - (k > i) as usize);
        self.open = self.open.and_then(giu);
        self.ancora = self.ancora.and_then(giu);
        self.scelti = self.scelti.iter().copied().filter_map(giu).collect();
        self.undo = self.undo.iter().filter_map(|&(k, f)| Some((giu(k)?, f))).collect();
        if let Some(c) = &mut self.compose {
            c.draft = c.draft.and_then(giu);
        }
        if self.open.is_none() {
            self.page = false;
        }
    }

    fn elenco(&mut self, f: u8, totale: u32, testate: Vec<Testata>) {
        let primo = if (testate.len() as u32) < totale { testate.iter().map(|t| t.uid).min().unwrap_or(0) } else { 0 };
        // Sparite dal server (o spostate altrove): via anche di qui.
        let mut i = 0;
        while i < self.msgs.len() {
            let m = &self.msgs[i];
            if m.srv.0 == f && m.folder == f && m.folder != USCITA && m.folder != BOZZE && (m.uid == 0 || m.uid >= primo && !testate.iter().any(|t| t.uid == m.uid)) && !testate.iter().any(|t| !t.p.id.is_empty() && t.p.id == m.mid) {
                self.togli(i);
                self.dirty = true;
            } else {
                i += 1;
            }
        }
        let prima = self.linea.lette.contains(&f);
        self.aggiungi(f, testate, prima);
        if !prima {
            self.linea.lette.push(f);
        }
    }

    /// Le testate arrivate dal server; `avvisa`: un non letto nuovo in Arrivo si dice.
    fn aggiungi(&mut self, f: u8, testate: Vec<Testata>, avvisa: bool) {
        for t in testate {
            let segni = if t.letta { READ } else { 0 } | if t.stella { STAR } else { 0 };
            let qui = self.msgs.iter().position(|m| m.srv.0 == f && (m.uid == t.uid || m.uid == 0 && !t.p.id.is_empty() && m.mid == t.p.id));
            match qui {
                Some(i) => {
                    let m = &mut self.msgs[i];
                    // Un cambio fatto qui e non ancora mandato vince.
                    if m.flags == m.srv.1 && m.flags != segni {
                        (m.flags, self.dirty) = (segni, true);
                    }
                    self.dirty |= m.uid != t.uid;
                    (m.uid, m.srv.1) = (t.uid, segni);
                }
                None => {
                    if avvisa && f == ARRIVO && !t.letta {
                        self.avviso = Some((self.secondi, format!("{}: {}", name(&t.p.from), t.p.subj)));
                    }
                    let to = if t.p.cc.is_empty() { t.p.to } else { format!("{}, {}", t.p.to, t.p.cc) };
                    self.msgs.push(Msg { folder: f, flags: segni, t: t.p.t, from: t.p.from, to, subj: t.p.subj, uid: t.uid, mid: t.p.id, srv: (f, segni), ..Msg::default() });
                    self.dirty = true;
                }
            }
        }
    }

    fn evento(&mut self, e: Evento) {
        match e {
            Evento::Cartelle(v) => {
                self.prendi_cartelle(v);
                (self.linea.visto, self.linea.lette, self.linea.stato) = (0, Vec::new(), String::new());
            }
            Evento::Elenco { cartella, totale, validita, testate } => {
                let Some(f) = self.di_cartella(&cartella) else { return };
                // Il server ha rinumerato: quel che c'era non vale più.
                match self.validita.iter_mut().find(|v| v.0 == cartella) {
                    Some(v) if v.1 != validita => {
                        v.1 = validita;
                        while let Some(i) = self.msgs.iter().position(|m| m.srv.0 == f && m.uid > 0) {
                            self.togli(i);
                        }
                    }
                    Some(_) => {}
                    None => self.validita.push((cartella, validita)),
                }
                self.totale.retain(|t| t.0 != f);
                self.totale.push((f, totale));
                self.elenco(f, totale, testate);
            }
            Evento::Corpo { cartella, uid, p, letti } => {
                let f = self.di_cartella(&cartella);
                if let Some(i) = self.msgs.iter().position(|m| Some(m.srv.0) == f && m.uid == uid) {
                    let m = &mut self.msgs[i];
                    m.body = p.text;
                    // Tagliato: le misure degli allegati non si sanno e i byte non si salvano.
                    let tagliato = letti == ANTEPRIMA || letti == TUTTO;
                    (m.att, m.pronto, self.dirty) = (p.att.iter().map(|a| (a.nome.clone(), if tagliato { 0 } else { a.dati.len() as u32 })).collect(), true, true);
                    let chi = (m.srv.0, uid);
                    if letti == TUTTO && self.da_salvare.is_some_and(|d| (d.0, d.1) == chi) {
                        (self.da_salvare, self.note) = (None, "Allegato troppo grande per ora");
                    } else if self.open == Some(i) && !tagliato {
                        (self.allegati, self.allegati_di) = (p.att, chi);
                    }
                }
            }
            Evento::Accesso(_) => {
                self.linea.rifiutata = true;
                self.linea.stato = "Accesso rifiutato: controlla indirizzo e password (Account)".into();
                self.nuovo_conto();
            }
            Evento::Errore(e) => self.linea.stato = format!("Il server dice: {e}"),
            Evento::Trovati { cartella, mut uids } => {
                let Some(f) = self.di_cartella(&cartella) else { return };
                uids.sort_unstable_by(|a, b| b.cmp(a));
                uids.truncate(PAGINA as usize);
                self.trovati.1 = uids.iter().map(|&u| (f, u)).collect();
                uids.retain(|&u| !self.msgs.iter().any(|m| m.srv.0 == f && m.uid == u));
                self.linea.mancanti = Some((f, uids)).filter(|m| !m.1.is_empty());
                (self.note, self.dirty) = ("Cercato anche sul server", true);
            }
            Evento::Testate { cartella, testate } => {
                if let Some(f) = self.di_cartella(&cartella) {
                    self.aggiungi(f, testate, false);
                }
            }
            Evento::Fatto => {}
        }
    }

    /// Le modifiche fatte qui e non ancora sul server.
    fn allinea(&mut self, imap: &mut Imap, out: &mut Vec<u8>) {
        self.allinea_bozze(imap, out);
        for (f, uid) in core::mem::take(&mut self.via) {
            if let Some(c) = self.sul_server(f) {
                imap.chiedi(Lavoro::Elimina { cartella: c.into(), uids: [uid].into() }, out);
            }
        }
        for i in 0..self.msgs.len() {
            let m = &self.msgs[i];
            let (uid, da, a, flags, prima) = (m.uid, m.srv.0, m.folder, m.flags, m.srv.1);
            let Some(c) = self.sul_server(da).filter(|_| uid > 0).map(String::from) else { continue };
            for (bit, segno) in [(READ, "\\Seen"), (STAR, "\\Flagged")] {
                if (flags ^ prima) & bit != 0 {
                    imap.chiedi(Lavoro::Segni { cartella: c.clone(), uids: [uid].into(), segno, metti: flags & bit != 0 }, out);
                }
            }
            self.msgs[i].srv.1 = flags;
            if da != a {
                if let Some(d) = self.sul_server(a).map(String::from) {
                    imap.chiedi(Lavoro::Sposta { cartella: c, uids: [uid].into(), in_: d }, out);
                    // Di là avrà un altro numero: la rilettura della cartella lo ritrova.
                    (self.msgs[i].srv.0, self.msgs[i].uid) = (a, 0);
                    if !self.linea.vecchie.contains(&a) {
                        self.linea.vecchie.push(a);
                    }
                }
            }
        }
    }

    /// La cartella Bozze del server rispecchia le bozze scritte qui: la copia cambiata si rifà, quella
    /// di una bozza partita o buttata si toglie. Quelle scritte altrove non si toccano.
    fn allinea_bozze(&mut self, imap: &mut Imap, out: &mut Vec<u8>) {
        let Some(c) = self.cartelle_fisse.iter().find(|c| c.uso == Uso::Bozze).map(|c| c.server.clone()) else { return };
        let ora: Vec<(usize, u32)> = (0..self.msgs.len()).filter(|&i| self.msgs[i].folder == BOZZE && !self.msgs[i].mid.is_empty()).map(|i| (i, impronta(&self.msgs[i]))).collect();
        let via: Vec<String> = self.bozze_su.iter().filter(|b| !ora.iter().any(|&(i, h)| self.msgs[i].mid == b.0 && h == b.1)).map(|b| b.0.clone()).collect();
        for mid in &via {
            imap.chiedi(Lavoro::Scarta { cartella: c.clone(), mid: mid.clone() }, out);
        }
        self.bozze_su.retain(|b| !via.contains(&b.0));
        for (i, h) in ora {
            let m = &self.msgs[i];
            if self.bozze_su.iter().any(|b| b.0 == m.mid) {
                continue;
            }
            let att = self.uscite.iter().find(|u| u.0 == m.mid).map_or(&[][..], |u| &u.1);
            let dati = componi(&Nuovo { from: &m.from, to: &m.to, cc: &m.cc, subj: &m.subj, body: &m.body, att, quando: &quando(m.t, self.tz), id: m.mid.trim_matches(['<', '>']) });
            imap.chiedi(Lavoro::Aggiungi { cartella: c.clone(), segni: "\\Draft \\Seen", dati }, out);
            self.bozze_su.push((m.mid.clone(), h));
            self.dirty = true;
        }
        self.dirty |= !via.is_empty();
    }

    /// La prossima cosa da chiedere al server, una per volta.
    fn prossimo(&mut self, ora: u32) -> Option<Lavoro> {
        let leggi = |p: &Posta, f: u8| Some(Lavoro::Elenco { cartella: p.sul_server(f)?.into(), salta: 0, quante: PAGINA.saturating_mul(p.pagine as u32) });
        if let Some((f, uid, _)) = self.da_salvare {
            if self.allegati_di != (f, uid) && self.linea.corpo != Some((f, uid)) {
                self.linea.corpo = Some((f, uid));
                return Some(Lavoro::Corpo { cartella: self.sul_server(f)?.into(), uid, max: TUTTO });
            }
        }
        if let Some((f, parola)) = self.linea.cerca.take() {
            if let Some(c) = self.sul_server(f) {
                return Some(Lavoro::Cerca { cartella: c.into(), parola });
            }
        }
        if let Some((f, uids)) = self.linea.mancanti.take() {
            return Some(Lavoro::Testate { cartella: self.sul_server(f)?.into(), uids });
        }
        if let Some(i) = self.open {
            let m = &self.msgs[i];
            if !m.pronto && m.uid > 0 && self.linea.corpo != Some((m.srv.0, m.uid)) {
                let (f, uid) = (m.srv.0, m.uid);
                self.linea.corpo = Some((f, uid));
                return Some(Lavoro::Corpo { cartella: self.sul_server(f)?.into(), uid, max: ANTEPRIMA });
            }
        }
        if let Some(f) = self.linea.vecchie.pop() {
            return leggi(self, f);
        }
        // La cartella appena aperta.
        if !self.linea.lette.contains(&self.folder) {
            if let Some(l) = leggi(self, self.folder) {
                return Some(l);
            }
        }
        // Il testo dei più recenti, per l'assaggio nell'elenco e per leggere senza rete.
        let recenti = self.msgs.iter().filter(|m| m.folder == self.folder && m.srv.0 == self.folder && m.uid > 0 && !m.pronto).max_by_key(|m| m.t);
        if let (Some(m), true) = (recenti, self.linea.anticipati < ANTICIPO) {
            let (f, uid) = (m.folder, m.uid);
            if self.linea.corpo != Some((f, uid)) {
                self.linea.corpo = Some((f, uid));
                self.linea.anticipati += 1;
                return Some(Lavoro::Corpo { cartella: self.sul_server(f)?.into(), uid, max: ANTEPRIMA });
            }
        }
        if self.linea.visto == 0 || ora.wrapping_sub(self.linea.visto) >= OGNI {
            self.linea.visto = ora.max(1);
            return leggi(self, ARRIVO);
        }
        None
    }

    /// Un giro di rete: legge quel che è arrivato, manda quel che c'è da mandare. `ora` in ms. Vero se
    /// c'è da ridisegnare.
    pub fn giro(&mut self, rete: &mut dyn Rete, ora: u32) -> bool {
        if self.chiedi_conto {
            self.chiedi_conto = false;
            self.conti = rete.conti().split('\x1e').filter_map(Conto::leggi).collect();
            let primo = self.conti.first().cloned();
            self.conto = self.conti.iter().find(|c| c.indirizzo == self.attivo).cloned().or(primo);
            // Quello di cui c'è il file non c'è più nel cassetto: si passa al suo posto, col suo file.
            if let Some(c) = self.conto.clone().filter(|c| !self.attivo.is_empty() && c.indirizzo != self.attivo) {
                (self.conto, self.cambio) = (None, Some((c, None)));
            }
        }
        if core::mem::take(&mut self.salva_conto) {
            if let Some(c) = &self.conto {
                rete.salva_conto(&c.indirizzo, &c.salva());
                self.attivo = c.indirizzo.clone();
                self.conti.retain(|x| x.indirizzo != c.indirizzo);
                self.conti.push(c.clone());
                self.conti.sort_by(|a, b| a.indirizzo.cmp(&b.indirizzo));
            }
            (0..2).for_each(|k| rete.chiudi(k));
            self.linea = Linea::nuova();
        }
        if let Some((_, _, n)) = self.da_salvare.filter(|d| (d.0, d.1) == self.allegati_di) {
            self.da_salvare = None;
            let fatto = self.allegati.get(n).is_some_and(|a| rete.salva_file(&a.nome, &a.dati));
            self.note = if fatto { "Allegato salvato in Download" } else { "Non è stato possibile salvare l'allegato" };
            self.dirty = true;
        }
        if self.accesso.is_some() {
            return self.entra(rete, ora);
        }
        let Some(conto) = self.conto.clone() else { return false };
        let prima = (self.linea.stato.clone(), self.dirty, self.msgs.len());
        if !self.linea.rifiutata {
            self.ricevi(rete, ora, &conto);
            self.spedisci(rete, &conto);
        }
        self.dirty || prima != (self.linea.stato.clone(), false, self.msgs.len())
    }

    fn ricevi(&mut self, rete: &mut dyn Rete, ora: u32, conto: &Conto) {
        let mut imap = match self.linea.imap.take() {
            Some(i) => i,
            None => {
                if (ora.wrapping_sub(self.linea.riprova) as i32) < 0 {
                    return;
                }
                // Accesso Microsoft: prima serve un gettone valido (sullo stesso canale, ancora libero).
                let gettone = match conto.segreto.strip_prefix(oauth::SEGNO) {
                    Some(r) => match self.rinnova(rete, ora, r) {
                        Some(g) => Some(g),
                        None => return,
                    },
                    None => None,
                };
                let (host, porta) = capo(&conto.imap, 993);
                if !rete.apri(0, host, porta, true) {
                    self.linea.stato = "Senza rete: si legge quel che c'è, il resto parte appena torna".into();
                    self.linea.riprova = ora.wrapping_add(30_000);
                    return;
                }
                Imap::new(&conto.indirizzo, gettone.as_deref().unwrap_or(&conto.segreto), gettone.is_some(), self.tz)
            }
        };
        let (mut b, mut out) = (alloc::vec![0u8; 32 * 1024], core::mem::take(&mut self.linea.appeso));
        let mut su = true;
        // Fino a 2 MB per giro: il disegno non aspetta di più.
        for _ in 0..64 {
            match rete.leggi(0, &mut b) {
                Some(0) => break,
                Some(n) => imap.feed(&b[..n], &mut out),
                None => {
                    su = false;
                    break;
                }
            }
        }
        for e in core::mem::take(&mut imap.eventi) {
            self.evento(e);
        }
        if core::mem::take(&mut imap.novita) {
            self.linea.visto = 0;
        }
        if imap.fermo() {
            self.allinea(&mut imap, &mut out);
        }
        if imap.fermo() {
            if let Some(l) = self.prossimo(ora) {
                imap.chiedi(l, &mut out);
            } else if let Some(c) = self.sul_server(ARRIVO) {
                imap.attendi(c, &mut out);
            }
        }
        if !out.is_empty() {
            su &= rete.scrivi(0, &out);
        }
        if su && !imap.morta() && !self.linea.rifiutata {
            self.linea.imap = Some(imap);
        } else {
            rete.chiudi(0);
            (self.linea.riprova, self.linea.corpo) = (ora.wrapping_add(10_000), None);
        }
    }

    /// Manda la richiesta a Microsoft o ne legge la risposta; `Some` quando è arrivato il corpo.
    fn microsoft(&mut self, rete: &mut dyn Rete, via: &str, campi: &[(&str, &str)]) -> Option<String> {
        let Some(mut r) = self.linea.http.take() else {
            if rete.apri(0, oauth::HOST, 443, true) && rete.scrivi(0, oauth::richiesta(via, campi).as_bytes()) {
                self.linea.http = Some(Vec::new());
            } else {
                rete.chiudi(0);
            }
            return None;
        };
        let mut b = [0; 4096];
        let chiuso = loop {
            match rete.leggi(0, &mut b) {
                Some(0) => break false,
                Some(n) if r.len() < 64 << 10 => r.extend_from_slice(&b[..n]),
                _ => break true,
            }
        };
        match oauth::corpo(&r, chiuso) {
            Some(c) => {
                rete.chiudi(0);
                Some(c.into())
            }
            None if chiuso => {
                rete.chiudi(0);
                None
            }
            None => {
                self.linea.http = Some(r);
                None
            }
        }
    }

    /// Il gettone per entrare: quello che si ha, finché vale, o uno nuovo dal gettone di rinnovo.
    fn rinnova(&mut self, rete: &mut dyn Rete, ora: u32, rinnovo: &str) -> Option<String> {
        if let Some((g, _)) = self.linea.gettone.as_ref().filter(|g| (ora.wrapping_sub(g.1) as i32) < 0) {
            return Some(g.clone());
        }
        if self.linea.http.is_none() && (ora.wrapping_sub(self.linea.riprova) as i32) < 0 {
            return None;
        }
        let client = self.client;
        let j = self.microsoft(rete, oauth::GETTONE, &[("client_id", client), ("grant_type", "refresh_token"), ("refresh_token", rinnovo), ("scope", oauth::POSTA)]);
        let Some(j) = j else {
            if self.linea.http.is_none() {
                self.linea.riprova = ora.wrapping_add(30_000);
                self.linea.stato = "Senza rete: si legge quel che c'è, il resto parte appena torna".into();
            }
            return None;
        };
        let Some(g) = oauth::campo(&j, "access_token") else {
            self.linea.rifiutata = true;
            self.linea.stato = "Accesso Microsoft scaduto: rifallo da Account".into();
            return None;
        };
        self.tieni_gettone(ora, &g, &j);
        // Il rinnovo può cambiare: si tiene il nuovo.
        if let (Some(r), Some(c)) = (oauth::campo(&j, "refresh_token"), self.conto.as_mut()) {
            c.segreto = format!("{}{r}", oauth::SEGNO);
            rete.salva_conto(&c.indirizzo, &c.salva());
        }
        Some(g)
    }

    fn tieni_gettone(&mut self, ora: u32, g: &str, j: &str) {
        let secondi: u32 = oauth::campo(j, "expires_in").and_then(|s| s.parse().ok()).unwrap_or(3600);
        // Un minuto di margine.
        self.linea.gettone = Some((g.into(), ora.wrapping_add(secondi.clamp(120, 86_400) * 1000 - 60_000)));
    }

    /// L'accesso col codice: lo chiede, lo mostra e aspetta che sia scritto sul sito.
    fn entra(&mut self, rete: &mut dyn Rete, ora: u32) -> bool {
        let Some(mut a) = self.accesso.clone() else { return false };
        // Il canale della posta serve per parlare con Microsoft.
        if self.linea.imap.take().is_some() {
            rete.chiudi(0);
        }
        if self.linea.http.is_none() && (ora.wrapping_sub(a.prossimo) as i32) < 0 && !a.codice.is_empty() {
            return false;
        }
        let client = self.client;
        let j = if a.codice.is_empty() {
            self.microsoft(rete, oauth::CODICE, &[("client_id", client), ("scope", oauth::POSTA)])
        } else {
            self.microsoft(rete, oauth::GETTONE, &[("client_id", client), ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"), ("device_code", &a.dispositivo)])
        };
        let Some(j) = j else { return false };
        a.prossimo = ora.wrapping_add(a.ogni);
        if a.codice.is_empty() {
            let (Some(codice), Some(d), Some(sito)) = (oauth::campo(&j, "user_code"), oauth::campo(&j, "device_code"), oauth::campo(&j, "verification_uri")) else {
                (self.accesso, self.note) = (None, "Microsoft non ha dato il codice");
                return true;
            };
            a.ogni = oauth::campo(&j, "interval").and_then(|s| s.parse::<u32>().ok()).unwrap_or(5).clamp(1, 60) * 1000;
            (a.codice, a.dispositivo, a.sito, a.prossimo) = (codice, d, sito, ora.wrapping_add(a.ogni));
            self.accesso = Some(a);
            return true;
        }
        match (oauth::campo(&j, "access_token"), oauth::campo(&j, "refresh_token"), oauth::campo(&j, "error").as_deref()) {
            (Some(g), Some(r), _) => {
                self.accesso = None;
                let mut c = a.conto;
                c.segreto = format!("{}{r}", oauth::SEGNO);
                self.usa_conto(c, a.firma);
                self.tieni_gettone(ora, &g, &j);
            }
            (_, _, Some("authorization_pending" | "slow_down")) => {
                self.accesso = Some(a);
                return false;
            }
            _ => (self.accesso, self.note) = (None, "Accesso non riuscito: riprova"),
        }
        true
    }

    /// Il primo messaggio in uscita.
    fn spedisci(&mut self, rete: &mut dyn Rete, conto: &Conto) {
        if self.linea.smtp.is_none() {
            // Solo con l'IMAP collegato: così c'è la rete e la copia va in Inviata.
            if self.linea.fallito || !self.linea.imap.as_ref().is_some_and(Imap::fermo) {
                return;
            }
            let Some(i) = self.msgs.iter().position(|m| m.folder == USCITA) else { return };
            let m = &mut self.msgs[i];
            m.from = conto.indirizzo.clone();
            if m.mid.is_empty() {
                m.mid = format!("<{}.{}.haiku@{}>", m.t, m.body.len() ^ m.subj.len() << 16, conto.indirizzo.rsplit('@').next().unwrap_or("haiku.local"));
            }
            let msg = componi(&Nuovo { from: &m.from, to: &m.to, cc: &m.cc, subj: &m.subj, body: &m.body, att: self.uscite.iter().find(|u| u.0 == m.mid).map_or(&[][..], |u| &u.1), quando: &quando(m.t, self.tz), id: m.mid.trim_matches(['<', '>']) });
            let gettone = conto.segreto.starts_with(oauth::SEGNO).then(|| self.linea.gettone.as_ref().map_or("", |g| &g.0));
            let (host, porta) = capo(&conto.smtp, 465);
            let s = Smtp::new(&conto.indirizzo, gettone.unwrap_or(&conto.segreto), gettone.is_some(), conto.starttls(), &conto.indirizzo, &[&m.to, &m.cc, &m.ccn], msg);
            if rete.apri(1, host, porta, !conto.starttls()) {
                self.linea.smtp = Some((s, i));
                self.linea.stato = "Invio in corso…".into();
            } else {
                self.linea.fallito = true;
                self.linea.stato = "Invio non riuscito: il messaggio resta in uscita".into();
            }
            return;
        }
        let Some((mut s, i)) = self.linea.smtp.take() else { return };
        let (mut b, mut out) = ([0u8; 2048], Vec::new());
        let e = match rete.leggi(1, &mut b) {
            Some(n) => s.feed(&b[..n], &mut out),
            None => Esito::Errore("collegamento caduto".into()),
        };
        let scritto = out.is_empty() || rete.scrivi(1, &out);
        match e {
            Esito::Ancora if scritto => return self.linea.smtp = Some((s, i)),
            Esito::Cifra if rete.cifra(1) => {
                let mut out = Vec::new();
                s.cifrato(&mut out);
                if rete.scrivi(1, &out) {
                    return self.linea.smtp = Some((s, i));
                }
                self.linea.stato = "Invio non riuscito: il messaggio resta in uscita".into();
            }
            Esito::Inviato => {
                self.inviato(conto, i);
                self.linea.stato = String::new();
                self.note = "Messaggio inviato";
            }
            Esito::Errore(e) => self.linea.stato = format!("Invio non riuscito: {e}"),
            _ => self.linea.stato = "Invio non riuscito: il messaggio resta in uscita".into(),
        }
        self.linea.fallito = self.msgs.iter().any(|m| m.folder == USCITA);
        rete.chiudi(1);
    }

    /// Partito: passa in Inviata, e la copia va sul server (se non la fa da sé).
    fn inviato(&mut self, conto: &Conto, i: usize) {
        let Some(m) = self.msgs.get_mut(i).filter(|m| m.folder == USCITA) else { return };
        (m.folder, m.srv, m.pronto, self.dirty) = (INVIATA, (INVIATA, READ), true, true);
        let dati = componi(&Nuovo { from: &m.from, to: &m.to, cc: &m.cc, subj: &m.subj, body: &m.body, att: self.uscite.iter().find(|u| u.0 == m.mid).map_or(&[][..], |u| &u.1), quando: &quando(m.t, self.tz), id: m.mid.trim_matches(['<', '>']) });
        if let (false, Some(c), Some(imap)) = (conto.salva_da_se(), self.sul_server(INVIATA).map(String::from), self.linea.imap.take()) {
            let mut imap = imap;
            let mut out = Vec::new();
            imap.chiedi(Lavoro::Aggiungi { cartella: c, segni: "\\Seen", dati }, &mut out);
            self.linea.appeso = out;
            self.linea.imap = Some(imap);
        }
        self.linea.vecchie.push(INVIATA);
        let mid = self.msgs[i].mid.clone();
        let prima = self.uscite.len();
        self.uscite.retain(|u| u.0 != mid);
        self.uscite_nuove |= prima != self.uscite.len();
    }
}

/// Cambia se cambia quel che la copia sul server deve avere (FNV-1a).
fn impronta(m: &Msg) -> u32 {
    let att = m.att.iter().flat_map(|a| a.0.bytes());
    [&m.to, &m.cc, &m.subj, &m.body].iter().flat_map(|s| s.bytes().chain([0])).chain(att).fold(0x811c_9dc5, |h, b| (h ^ b as u32).wrapping_mul(0x0100_0193))
}
