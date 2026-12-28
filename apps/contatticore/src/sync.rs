//! CardDAV a due sensi (`haiku-dav`). Lo stato sta in fondo al file della rubrica, in righe fuori dai
//! biglietti: è della stessa persona e si salva insieme a lei. Regole: chi cambia da una parte sola va
//! dall'altra; cambiato da tutte e due, restano due schede; non si cancella mai per un server vuoto.
use super::*;
use haiku_account::Conto;
use haiku_dav::{confronta, corpo_etag, corpo_multiget, multistatus, Cliente, Errore, Filo, Risposta, Scoperta, Tipo, Url, Voce};

/// Ogni quanto si riguarda (ms) e quante schede si chiedono per volta.
const OGNI: u32 = 15 * 60_000;
const LOTTO: usize = 20;
const SEGNO: &str = "X-SYNC:";
const UNO: &str = "X-E:";

#[derive(Clone, Default, Debug, PartialEq)]
struct Legame {
    uid: String,
    href: String,
    etag: String,
    /// Impronta del biglietto com'è sul server.
    hash: u64,
}

enum Passo {
    Scoperta(Scoperta),
    Elenco,
    Scarico,
    /// In viaggio un PUT (uid, href, impronta) o un DELETE (uid vuoto).
    Invio(String, String, u64),
}

#[derive(Default)]
pub struct Sync {
    pub indirizzo: String,
    /// Scritto dall'utente; vuoto = si indovina dall'indirizzo.
    pub server: String,
    legami: Vec<Legame>,
    linea: Option<(Cliente, Passo)>,
    raccolta: Option<Url>,
    elenco: Vec<Voce>,
    da_scaricare: Vec<String>,
    scaricate: Vec<Voce>,
    invii: Vec<(String, String, String, String)>,
    /// Quando ripartire (0 = subito).
    prossimo: u32,
    fatto: bool,
    pub stato: String,
    /// Foto arrivate dal server (nome, byte).
    pub foto: Vec<(String, Vec<u8>)>,
}

/// FNV-1a.
fn impronta(s: &str) -> u64 {
    s.bytes().fold(0xcbf29ce484222325, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3))
}

fn uid(c: &Contact) -> Option<&str> {
    c.rest.iter().find_map(|r| r.strip_prefix("UID:"))
}

/// Il server di chi non l'ha scritto.
fn server_di(indirizzo: &str) -> String {
    let d = indirizzo.rsplit_once('@').map_or("", |x| x.1).to_lowercase();
    match d.as_str() {
        "icloud.com" | "me.com" | "mac.com" => "contacts.icloud.com".into(),
        "yahoo.com" | "yahoo.it" => "carddav.address.yahoo.com".into(),
        "fastmail.com" => "carddav.fastmail.com".into(),
        d => d.into(),
    }
}

/// La prima scheda di un testo vCard.
fn scheda(s: &str) -> Option<Contact> {
    let mut b = Book::new();
    b.read_vcard(s);
    b.all().first().map(|c| Contact { id: 0, ..c.clone() })
}

/// Le righe della foto del server: qui non si tengono, ma non si devono perdere.
fn foto(s: &str) -> String {
    let mut o = String::new();
    let mut dentro = false;
    for l in s.split_inclusive('\n') {
        if !l.starts_with([' ', '\t']) {
            let n = l.split([':', ';']).next().unwrap_or("").rsplit('.').next().unwrap_or("");
            dentro = ["PHOTO", "LOGO", "SOUND"].iter().any(|k| n.eq_ignore_ascii_case(k));
        }
        if dentro {
            o.push_str(l);
        }
    }
    o
}

impl Sync {
    /// Le righe da accodare al file della rubrica.
    pub fn save(&self) -> String {
        if self.indirizzo.is_empty() {
            return String::new();
        }
        let mut o = format!("{SEGNO}{}\t{}\r\n", self.indirizzo, self.server);
        for l in &self.legami {
            o.push_str(&format!("{UNO}{}\t{}\t{}\t{:x}\r\n", l.uid, l.href, l.etag, l.hash));
        }
        o
    }

    pub fn load(&mut self, s: &str) {
        for r in s.lines() {
            let r = r.trim_end_matches('\r');
            if let Some((a, b)) = r.strip_prefix(SEGNO).and_then(|r| r.split_once('\t')) {
                (self.indirizzo, self.server) = (a.into(), b.into());
            } else if let Some(r) = r.strip_prefix(UNO) {
                let mut f = r.split('\t');
                if let (Some(u), Some(h), Some(e), Some(x)) = (f.next(), f.next(), f.next(), f.next()) {
                    self.legami.push(Legame { uid: u.into(), href: h.into(), etag: e.into(), hash: u64::from_str_radix(x, 16).unwrap_or(0) });
                }
            }
        }
    }

    pub fn collega(&mut self, indirizzo: &str, server: &str) {
        if self.indirizzo != indirizzo || self.server != server {
            *self = Sync { indirizzo: indirizzo.into(), server: server.into(), ..Sync::default() };
        }
        self.ora();
    }

    pub fn scollega(&mut self) {
        *self = Sync::default();
    }

    /// Ripartire al prossimo giro.
    pub fn ora(&mut self) {
        self.prossimo = 0;
        self.fatto = false;
    }

    pub fn attivo(&self) -> bool {
        !self.indirizzo.is_empty()
    }

    fn base(&self) -> Option<Url> {
        Url::leggi(&if self.server.is_empty() { server_di(&self.indirizzo) } else { self.server.clone() })
    }

    fn fine(&mut self, ms: u32, stato: String) {
        (self.linea, self.stato, self.fatto, self.prossimo) = (None, stato, true, ms.wrapping_add(OGNI));
        (self.elenco, self.scaricate, self.invii) = Default::default();
    }

    /// Un passo, senza aspettare. `conti` = gli account del cassetto (`Conto::salva` separati da `\x1e`);
    /// `now` semina gli UID nuovi. Vero se la rubrica o lo stato sono cambiati.
    pub fn giro(&mut self, book: &mut Book, filo: &mut dyn Filo, conti: &str, ms: u32, now: u64) -> bool {
        if !self.attivo() {
            return false;
        }
        if self.linea.is_none() {
            if self.fatto && ms.wrapping_sub(self.prossimo) as i32 <= 0 {
                return false;
            }
            let conto = conti.split('\x1e').filter_map(Conto::leggi).find(|c| c.indirizzo == self.indirizzo);
            let (Some(conto), Some(base)) = (conto, self.base()) else {
                self.fine(ms, "Sincronizzazione: manca la password, ricollega l'account".into());
                return true;
            };
            let mut c = Cliente::nuovo(base, &conto.indirizzo, &conto.segreto, 0);
            let s = Scoperta::avvia(&mut c, Tipo::Rubrica);
            (self.linea, self.stato) = (Some((c, Passo::Scoperta(s))), "Sincronizzo…".into());
            return true;
        }
        let Some((mut c, passo)) = self.linea.take() else { return false };
        let poi = match passo {
            Passo::Scoperta(mut s) => match s.giro(&mut c, filo, ms) {
                None => Some(Passo::Scoperta(s)),
                Some(Ok(v)) => match v.into_iter().next() {
                    Some((u, _)) => {
                        c.propfind(u.clone(), "1", corpo_etag());
                        self.raccolta = Some(u);
                        Some(Passo::Elenco)
                    }
                    None => return self.errore(ms, "il server non ha rubriche"),
                },
                Some(Err(e)) => return self.guasto(ms, e),
            },
            Passo::Elenco => match c.giro(filo, ms) {
                None => Some(Passo::Elenco),
                Some(Ok(r)) => {
                    self.elenco = multistatus(&String::from_utf8_lossy(&r.corpo));
                    self.elenco.retain(|v| !v.etag.is_empty() && !v.href.ends_with('/'));
                    if self.elenco.is_empty() && !self.legami.is_empty() {
                        return self.errore(ms, "il server risponde vuoto, qui non cancello nulla (Scollega e ricollega per ricominciare)");
                    }
                    if book.is_empty() && self.legami.len() > 1 {
                        return self.errore(ms, "la rubrica qui è vuota, sul server non cancello nulla (Scollega e ricollega per ricominciare)");
                    }
                    self.da_scaricare = self.chiedere(book);
                    self.scarica(&mut c, book, now)
                }
                Some(Err(e)) => return self.guasto(ms, e),
            },
            Passo::Scarico => match c.giro(filo, ms) {
                None => Some(Passo::Scarico),
                Some(Ok(r)) => {
                    self.scaricate.extend(multistatus(&String::from_utf8_lossy(&r.corpo)).into_iter().filter(|v| !v.dati.is_empty()));
                    self.scarica(&mut c, book, now)
                }
                Some(Err(e)) => return self.guasto(ms, e),
            },
            Passo::Invio(u, href, hash) => match c.giro(filo, ms) {
                None => Some(Passo::Invio(u, href, hash)),
                Some(r) => {
                    self.inviato(u, href, hash, r);
                    self.invia(&mut c)
                }
            },
        };
        match poi {
            Some(p) => {
                self.linea = Some((c, p));
                false
            }
            None => {
                let n = self.legami.len();
                self.fine(ms, format!("Sincronizzato: {}", count(n)));
                true
            }
        }
    }

    fn errore(&mut self, ms: u32, perche: &str) -> bool {
        self.fine(ms, format!("Sincronizzazione ferma: {perche}"));
        true
    }

    fn guasto(&mut self, ms: u32, e: Errore) -> bool {
        match e {
            Errore::Password => self.errore(ms, "password rifiutata (serve la password per le app)"),
            Errore::Rete => self.errore(ms, "il server non risponde"),
            Errore::Stato(n) => self.errore(ms, &format!("il server risponde {n}")),
            Errore::Risposta => self.errore(ms, "non è un server di contatti"),
        }
    }

    /// Le schede da scaricare: nuove o cambiate là, e quelle cambiate qui (serve la loro foto).
    fn chiedere(&self, book: &Book) -> Vec<String> {
        let miei: Vec<(String, String)> = self.legami.iter().map(|l| (l.href.clone(), l.etag.clone())).collect();
        let mut v: Vec<String> = confronta(&miei, &self.elenco).0.into_iter().map(String::from).collect();
        for l in &self.legami {
            let cambiata = book.all().iter().any(|c| uid(c) == Some(&l.uid) && impronta(&c.card()) != l.hash);
            if cambiata && !v.contains(&l.href) && self.elenco.iter().any(|e| e.href == l.href) {
                v.push(l.href.clone());
            }
        }
        v
    }

    fn scarica(&mut self, c: &mut Cliente, book: &mut Book, now: u64) -> Option<Passo> {
        let u = self.raccolta.clone()?;
        if !self.da_scaricare.is_empty() {
            let n = self.da_scaricare.len().min(LOTTO);
            let lotto: Vec<String> = self.da_scaricare.drain(..n).collect();
            c.report(u, corpo_multiget(Tipo::Rubrica, &lotto.iter().map(String::as_str).collect::<Vec<_>>()));
            return Some(Passo::Scarico);
        }
        self.applica(book, now);
        self.invia(c)
    }

    /// Mette in rubrica quel che viene dal server e prepara quel che va mandato.
    fn applica(&mut self, book: &mut Book, now: u64) {
        let trova = |book: &Book, u: &str| book.all().iter().find(|c| uid(c) == Some(u)).cloned();
        // Sparite dal server: via anche qui, se qui non sono cambiate.
        for l in core::mem::take(&mut self.legami) {
            if self.elenco.iter().any(|e| e.href == l.href) {
                self.legami.push(l);
            } else if let Some(c) = trova(book, &l.uid).filter(|c| impronta(&c.card()) == l.hash) {
                _ = book.remove(c.id);
            }
        }
        for v in core::mem::take(&mut self.scaricate) {
            let Some(mut nuova) = scheda(&v.dati) else { continue };
            self.foto.extend(foto_di(&v.dati));
            let vecchio = self.legami.iter().position(|l| l.href == v.href);
            let mut qui = vecchio.and_then(|i| trova(book, &self.legami[i].uid));
            let cambiata_la = vecchio.is_none_or(|i| self.legami[i].etag != v.etag);
            if !cambiata_la {
                // Cambiata solo qui: si manda, con la foto di là.
                if let (Some(i), Some(c)) = (vecchio, qui) {
                    let dati = c.card().replace("END:VCARD", &format!("{}END:VCARD", foto(&v.dati)));
                    self.invii.push((self.legami[i].uid.clone(), v.href.clone(), v.etag.clone(), dati));
                }
                continue;
            }
            if uid(&nuova).is_none() {
                nuova.rest.push(format!("UID:{}", vecchio.map_or_else(|| format!("haiku-{:x}", impronta(&v.href)), |i| self.legami[i].uid.clone())));
            }
            let u = String::from(uid(&nuova).unwrap_or(""));
            // Il contenuto di riferimento è quello del server, anche quando qui si aggiunge altro.
            let mut hash = impronta(&nuova.card());
            if let (Some(i), Some(c)) = (vecchio, qui.as_mut()) {
                if impronta(&c.card()) != self.legami[i].hash {
                    // Cambiata da tutte e due: la mia resta, da parte, come scheda nuova.
                    c.rest.retain(|r| !r.starts_with("UID:"));
                    _ = book.put(c.clone());
                    qui = None;
                }
            }
            match qui {
                Some(c) => nuova.id = c.id,
                // Primo incontro: la stessa persona c'è già qui senza legame.
                None if vecchio.is_none() => {
                    let pari = book.all().iter().find(|c| {
                        uid(c).is_none_or(|x| x == u || !self.legami.iter().any(|l| l.uid == x))
                            && fold(&c.name) == fold(&nuova.name)
                            && (c.phones.is_empty() || nuova.phones.is_empty() || c.phones.iter().any(|p| nuova.phones.contains(p)))
                    });
                    if let Some(c) = pari.cloned() {
                        let mut mia = c.clone();
                        mia.rest.retain(|r| !r.starts_with("UID:"));
                        _ = book.put(mia);
                        nuova.id = 0;
                        if let Ok(id) = book.put(nuova.clone()) {
                            if book.merge(id, c.id).is_ok() {
                                self.lega(&u, &v, hash);
                            }
                        }
                        continue;
                    }
                }
                None => {}
            }
            if book.put(nuova).is_ok() {
                if let Some(i) = vecchio {
                    self.legami.remove(i);
                }
                self.lega(&u, &v, core::mem::take(&mut hash));
            }
        }
        // Cancellate qui: via dal server.
        let cancellate: Vec<Legame> = self.legami.iter().filter(|l| trova(book, &l.uid).is_none()).cloned().collect();
        for l in cancellate {
            self.invii.push((String::new(), l.href, l.etag, String::new()));
        }
        // Nate qui (o unite al primo incontro): sul server.
        let base = self.raccolta.clone();
        let ids: Vec<u32> = book.all().iter().map(|c| c.id).collect();
        for id in ids {
            let Some(mut c) = book.get(id).cloned() else { continue };
            let legame = uid(&c).and_then(|u| self.legami.iter().find(|l| l.uid == u));
            match legame {
                Some(l) if impronta(&c.card()) != l.hash && !self.invii.iter().any(|i| i.1 == l.href) => {
                    let dati = c.card();
                    self.invii.push((l.uid.clone(), l.href.clone(), l.etag.clone(), dati));
                }
                Some(_) => {}
                None => {
                    if uid(&c).is_none() {
                        // Unico anche fra due computer: orologio e contenuto.
                        c.rest.push(format!("UID:haiku-{now:x}-{:x}", impronta(&c.card())));
                        if book.put(c.clone()).is_err() {
                            continue;
                        }
                    }
                    let u = String::from(uid(&c).unwrap_or(""));
                    let Some(b) = &base else { continue };
                    let file: String = u.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(80).collect();
                    let href = format!("{}/{file}.vcf", b.percorso.trim_end_matches('/'));
                    self.invii.push((u, href, String::new(), c.card()));
                }
            }
        }
    }

    fn lega(&mut self, uid: &str, v: &Voce, hash: u64) {
        self.legami.retain(|l| l.uid != uid && l.href != v.href);
        self.legami.push(Legame { uid: uid.into(), href: v.href.clone(), etag: v.etag.clone(), hash });
    }

    fn invia(&mut self, c: &mut Cliente) -> Option<Passo> {
        let (u, href, etag, dati) = self.invii.pop()?;
        let dove = self.raccolta.as_ref()?.segui(&href)?;
        // L'impronta è di quel che si è mandato, senza la foto aggiunta per il server.
        let hash = scheda(&dati).map_or(0, |s| impronta(&s.card()));
        if u.is_empty() {
            c.delete(dove, &etag);
        } else {
            c.put(dove, Tipo::Rubrica, &etag, dati);
        }
        Some(Passo::Invio(u, href, hash))
    }

    /// 412 e simili: si riprova al prossimo giro, dopo aver riletto il server.
    fn inviato(&mut self, u: String, href: String, hash: u64, r: Result<Risposta, Errore>) {
        let Ok(r) = r else { return };
        if u.is_empty() {
            self.legami.retain(|l| l.href != href);
        } else {
            let v = Voce { href, etag: r.etag, ..Voce::default() };
            self.lega(&u, &v, hash);
        }
    }
}
