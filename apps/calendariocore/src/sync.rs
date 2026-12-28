//! CalDAV sopra `haiku-dav`. Un giro per account: elenco dei calendari (col loro ctag); per quelli cambiati
//! si mandano le eliminazioni e le modifiche di qui (condizionate all'etag), poi si scaricano i file nuovi.
//! Se un evento è cambiato da tutte e due le parti vince il server e la modifica di qui resta come copia.
use super::*;
use haiku_account::Conto;
use haiku_dav::{confronta, corpo_etag, corpo_multiget, multistatus, Cliente, Errore, Filo, Risposta, Scoperta, Tipo, Url, Voce};

/// Ogni quanto si guarda il server ad app aperta, e quanto si aspetta dopo una modifica (ms).
const OGNI: u32 = 300_000;
const DOPO: u32 = 3_000;

/// La rete dell'app e il cassetto degli account.
pub trait Rete: Filo {
    fn conti(&mut self) -> String;
    fn salva_conto(&mut self, indirizzo: &str, dati: &str);
}

/// L'indirizzo CalDAV dei fornitori comuni («» = non si può con una password).
pub fn server(address: &str) -> String {
    let d = address.rsplit_once('@').map_or("", |x| x.1).to_ascii_lowercase();
    match d.as_str() {
        "icloud.com" | "me.com" | "mac.com" => "https://caldav.icloud.com/".into(),
        "yahoo.com" | "yahoo.it" => "https://caldav.calendar.yahoo.com/".into(),
        "fastmail.com" => "https://caldav.fastmail.com/".into(),
        // Google e Microsoft vogliono OAuth.
        "" | "gmail.com" | "googlemail.com" | "outlook.com" | "outlook.it" | "hotmail.com" | "hotmail.it" | "live.com" | "live.it" => String::new(),
        _ => format!("https://{d}/"),
    }
}

fn text(u: &Url) -> String {
    format!("{}://{}:{}{}", if u.cifrato { "https" } else { "http" }, u.host, u.porta, u.percorso)
}

/// Il nome del file di un evento nuovo.
fn file_name(uid: &str) -> String {
    let n: String = uid.chars().map(|c| if c.is_ascii_alphanumeric() || "-_.@".contains(c) { c } else { '-' }).collect();
    format!("{n}.ics")
}

enum Step {
    Scopri(Scoperta),
    Togli(usize),
    Manda(String),
    Etag(String),
    /// File da chiedere, e il ctag da segnare alla fine.
    Prendi(Vec<String>, String),
}

/// Il giro in corso: il calendario `queue[0]` al passo `step`.
struct Round {
    c: Cliente,
    account: usize,
    step: Step,
    queue: Vec<(Url, String)>,
}

#[derive(Default)]
pub struct Sync {
    /// (account, indirizzo del server).
    pub servers: Vec<(String, String)>,
    round: Option<Round>,
    /// Quando rifare il giro (ms), e l'account appena scritto da salvare.
    next: u32,
    pub(crate) wanted: bool,
    pub(crate) new_account: Option<(String, String)>,
    pub state: String,
    /// Uid mandati in questo giro (non si ritenta subito quel che il server rifiuta).
    tried: Vec<String>,
}

impl Cal {
    pub fn syncing(&self) -> bool {
        self.sync.round.is_some()
    }

    /// Una modifica da mandare: il giro parte fra poco.
    pub(crate) fn sync_soon(&mut self) {
        self.sync.wanted = true;
    }

    /// Toglie l'account `k` coi suoi calendari (sul server restano).
    pub(crate) fn disconnect(&mut self, k: usize) {
        if k >= self.sync.servers.len() {
            return;
        }
        let (a, _) = self.sync.servers.remove(k);
        let gone: Vec<usize> = (0..self.books.len()).filter(|&i| self.books[i].account == a && !self.books[i].url.is_empty()).collect();
        gone.into_iter().rev().for_each(|i| self.drop_book(i));
        (self.sync.round, self.dirty) = (None, true);
    }

    fn drop_book(&mut self, k: usize) {
        let url = self.books.remove(k).url;
        self.evs.retain(|e| e.cal as usize != k);
        self.evs.iter_mut().filter(|e| e.cal as usize > k).for_each(|e| e.cal -= 1);
        self.gone.retain(|g| g.0 != url);
        (self.pick, self.ed, self.undo) = (None, None, None);
    }

    /// Manda avanti la sincronizzazione; vero se c'è da ridisegnare (e salvare se `take_dirty`).
    pub fn tick(&mut self, net: &mut dyn Rete, ms: u32) -> bool {
        if let Some((a, pw)) = self.sync.new_account.take() {
            if !pw.is_empty() {
                let (imap, smtp) = Conto::consigliati(&a);
                net.salva_conto(&a, &Conto { indirizzo: a.clone(), segreto: pw, imap, smtp }.salva());
            }
            (self.sync.next, self.sync.round) = (ms, None);
        }
        let Some(mut r) = self.sync.round.take() else {
            if core::mem::take(&mut self.sync.wanted) {
                self.sync.next = self.sync.next.min(ms.saturating_add(DOPO));
            }
            if self.sync.servers.is_empty() || ms < self.sync.next {
                return false;
            }
            self.sync.next = ms.saturating_add(OGNI);
            self.sync.tried.clear();
            return self.start(net, 0);
        };
        let done = match &mut r.step {
            Step::Scopri(s) => match s.giro(&mut r.c, net, ms) {
                None => None,
                Some(Ok(list)) => {
                    self.listed(&mut r, list);
                    Some(self.next_book(&mut r))
                }
                Some(Err(e)) => return self.fail(net, r.account, e),
            },
            _ => match r.c.giro(net, ms) {
                None => None,
                Some(Err(Errore::Rete)) => return self.fail(net, r.account, Errore::Rete),
                Some(Err(Errore::Password)) => return self.fail(net, r.account, Errore::Password),
                Some(res) => Some(self.answer(&mut r, res)),
            },
        };
        match done {
            Some(false) => {
                let k = r.account + 1;
                self.start(net, k)
            }
            d => {
                self.sync.round = Some(r);
                d.is_some()
            }
        }
    }

    /// Comincia il giro dell'account `k`; finiti gli account, lo dice.
    fn start(&mut self, net: &mut dyn Rete, k: usize) -> bool {
        let Some((a, url)) = self.sync.servers.get(k).cloned() else {
            if !self.sync.state.contains(':') {
                self.sync.state = format!("Aggiornato alle {}", hm(self.now));
            }
            return true;
        };
        let conti = net.conti();
        self.me = conti.split('\x1e').filter_map(Conto::leggi).map(|c| c.indirizzo).collect();
        match (conti.split('\x1e').filter_map(Conto::leggi).find(|c| c.indirizzo == a), Url::leggi(&url)) {
            (Some(conto), Some(base)) => {
                let mut c = Cliente::nuovo(base, &conto.indirizzo, &conto.segreto, 0);
                let s = Scoperta::avvia(&mut c, Tipo::Calendario);
                self.sync.state = "Sincronizzo…".into();
                self.sync.round = Some(Round { c, account: k, step: Step::Scopri(s), queue: Vec::new() });
                true
            }
            _ => {
                self.sync.state = format!("{a}: manca la password o il server");
                self.start(net, k + 1)
            }
        }
    }

    fn fail(&mut self, net: &mut dyn Rete, k: usize, e: Errore) -> bool {
        net.chiudi(0);
        let a = self.sync.servers.get(k).map_or("", |s| s.0.as_str());
        let why = match e {
            Errore::Password => "password rifiutata",
            Errore::Rete => "il server non risponde",
            _ => "il server non parla CalDAV",
        };
        self.sync.state = format!("{a}: {why}");
        self.start(net, k + 1);
        true
    }

    /// I calendari del server: nuovi, spariti, e quali sono da guardare.
    fn listed(&mut self, r: &mut Round, list: Vec<(Url, Voce)>) {
        let a = self.sync.servers[r.account].0.clone();
        let list: Vec<(String, Url, Voce)> =
            list.into_iter().filter(|(_, v)| v.componenti.is_empty() || v.componenti.iter().any(|c| c == "VEVENT" || c == "VTODO")).map(|(u, v)| (text(&u), u, v)).collect();
        for k in (0..self.books.len()).rev() {
            let b = &self.books[k];
            if b.account == a && !b.url.is_empty() && !list.iter().any(|l| l.0 == b.url) {
                self.drop_book(k);
                self.dirty = true;
            }
        }
        for (url, u, v) in list {
            let k = match self.books.iter().position(|b| b.url == url) {
                Some(k) => k,
                None if self.books.len() < 32 => {
                    let name = if v.nome.is_empty() { "Calendario".into() } else { v.nome.clone() };
                    self.books.push(Book { name, url: url.clone(), account: a.clone(), ..Book::default() });
                    self.dirty = true;
                    self.books.len() - 1
                }
                None => continue,
            };
            let waiting = self.gone.iter().any(|g| g.0 == url) || self.evs.iter().any(|e| e.cal as usize == k && e.changed);
            if waiting || v.ctag.is_empty() || v.ctag != self.books[k].ctag {
                r.queue.push((u, v.ctag));
            }
        }
        // Un evento spostato di calendario: via da quello di prima, nuovo in quello di adesso.
        for i in 0..self.evs.len() {
            let e = &self.evs[i];
            let Some(url) = self.books.get(e.cal as usize).map(|b| &b.url) else { continue };
            let under = |u: &String| Url::leggi(u).is_some_and(|u| e.href.starts_with(&u.percorso) || e.href.contains(&format!("{}{}", u.host, u.percorso)));
            if e.changed && !e.href.is_empty() && !under(url) {
                if let Some(old) = self.books.iter().find(|b| under(&b.url)) {
                    self.gone.push((old.url.clone(), e.href.clone(), e.etag.clone()));
                }
                (self.evs[i].href, self.evs[i].etag) = (String::new(), String::new());
            }
        }
    }

    /// Il prossimo passo sul calendario in testa; `false` se non ce ne sono più.
    fn next_book(&mut self, r: &mut Round) -> bool {
        let Some((dir, _)) = r.queue.first().cloned() else { return false };
        let url = text(&dir);
        let Some(k) = self.books.iter().position(|b| b.url == url) else {
            r.queue.remove(0);
            return self.next_book(r);
        };
        if let Some(g) = self.gone.iter().position(|g| g.0 == url) {
            if let Some(u) = dir.segui(&self.gone[g].1) {
                r.c.delete(u, &self.gone[g].2);
                r.step = Step::Togli(g);
                return true;
            }
            self.gone.remove(g);
        }
        let waiting = self.evs.iter().find(|e| e.cal as usize == k && e.changed && !self.sync.tried.contains(&e.uid));
        if let Some((uid, href, etag)) = waiting.map(|e| {
            // L'etag è della risorsa: lo porta chi ce l'ha (una ripetizione cambiata no).
            let m = self.evs.iter().find(|x| x.uid == e.uid && !x.href.is_empty()).unwrap_or(e);
            (e.uid.clone(), m.href.clone(), m.etag.clone())
        }) {
            let href = if href.is_empty() { file_name(&uid) } else { href };
            self.sync.tried.push(uid.clone());
            match dir.segui(&href) {
                Some(u) => {
                    r.c.put(u, Tipo::Calendario, &etag, self.resource(&uid));
                    r.step = Step::Manda(uid);
                    return true;
                }
                None => return self.next_book(r),
            }
        }
        let ctag = r.queue[0].1.clone();
        r.c.propfind(dir, "1", corpo_etag());
        r.step = Step::Etag(ctag);
        true
    }

    /// La risposta del passo in corso.
    fn answer(&mut self, r: &mut Round, res: Result<Risposta, Errore>) -> bool {
        let Some((dir, _)) = r.queue.first().cloned() else { return false };
        let url = text(&dir);
        let Some(k) = self.books.iter().position(|b| b.url == url) else {
            r.queue.remove(0);
            return self.next_book(r);
        };
        match core::mem::replace(&mut r.step, Step::Togli(0)) {
            // Riuscita o no, il server è quello che vale: se è cambiato si riscarica.
            Step::Togli(g) => {
                if g < self.gone.len() {
                    self.gone.remove(g);
                    self.dirty = true;
                }
            }
            Step::Manda(uid) => match res {
                Ok(ok) => {
                    let had = self.evs.iter().find(|e| e.uid == uid && !e.href.is_empty()).map(|e| e.href.clone());
                    let href = had.unwrap_or_else(|| format!("{}{}", dir.percorso, file_name(&uid)));
                    for e in self.evs.iter_mut().filter(|e| e.uid == uid) {
                        (e.href, e.etag, e.changed) = (href.clone(), ok.etag.clone(), false);
                    }
                    self.dirty = true;
                }
                Err(Errore::Stato(409 | 412)) => self.conflict(&uid),
                Err(_) => self.sync.state = format!("{}: il server rifiuta un evento", self.books[k].name),
            },
            Step::Etag(ctag) => {
                let Ok(ok) = res else {
                    r.queue.remove(0);
                    return self.next_book(r);
                };
                let server = multistatus(&String::from_utf8_lossy(&ok.corpo));
                let mut mine: Vec<(String, String)> = self.evs.iter().filter(|e| e.cal as usize == k && !e.href.is_empty()).map(|e| (e.href.clone(), e.etag.clone())).collect();
                mine.sort();
                mine.dedup();
                let (new, gone) = confronta(&mine, &server);
                let before = self.evs.len();
                self.evs.retain(|e| !(e.cal as usize == k && !e.changed && gone.contains(&e.href.as_str())));
                if self.evs.len() != before {
                    (self.pick, self.ed, self.dirty) = (None, None, true);
                }
                let new: Vec<String> = new.into_iter().map(String::from).collect();
                self.fetch(r, new, ctag);
                return r.queue.first().is_some() || self.next_book(r);
            }
            Step::Prendi(rest, ctag) => {
                if let Ok(ok) = res {
                    for v in multistatus(&String::from_utf8_lossy(&ok.corpo)) {
                        self.take(k, &v);
                    }
                    self.fetch(r, rest, ctag);
                    return r.queue.first().is_some() || self.next_book(r);
                }
                r.queue.remove(0);
            }
            Step::Scopri(_) => {}
        }
        self.next_book(r)
    }

    /// Chiede i file che mancano, 30 per volta; finiti, il calendario è aggiornato.
    fn fetch(&mut self, r: &mut Round, mut hrefs: Vec<String>, ctag: String) {
        let dir = r.queue[0].0.clone();
        if hrefs.is_empty() {
            let url = text(&dir);
            if let Some(b) = self.books.iter_mut().find(|b| b.url == url) {
                (b.ctag, self.dirty) = (ctag, true);
            }
            r.queue.remove(0);
            self.next_book(r);
            return;
        }
        let rest = hrefs.split_off(hrefs.len().min(30));
        let ask: Vec<&str> = hrefs.iter().map(String::as_str).collect();
        r.c.report(dir, corpo_multiget(Tipo::Calendario, &ask));
        r.step = Step::Prendi(rest, ctag);
    }

    /// Un file del server prende il posto di quel che c'è con lo stesso indirizzo.
    fn take(&mut self, k: usize, v: &Voce) {
        if v.dati.is_empty() || self.evs.iter().any(|e| e.cal as usize == k && e.href == v.href && e.changed) {
            return;
        }
        self.evs.retain(|e| !(e.cal as usize == k && e.href == v.href));
        let from = self.evs.len();
        self.parse(&ics::unfold(&v.dati), Some(k as u8));
        let uids: Vec<String> = self.evs[from..].iter().map(|e| e.uid.clone()).collect();
        // Lo stesso evento creato qui e non ancora segnato come mandato.
        let mut i = 0;
        self.evs.retain(|e| {
            i += 1;
            i > from || !(e.cal as usize == k && e.href.is_empty() && uids.contains(&e.uid))
        });
        for e in self.evs.iter_mut().rev().take(uids.len()) {
            (e.href, e.etag, e.changed) = (v.href.clone(), v.etag.clone(), false);
        }
        (self.pick, self.ed, self.dirty) = (None, None, true);
    }

    /// Cambiato da tutte e due le parti: la modifica di qui diventa una copia, poi arriva quella del server.
    fn conflict(&mut self, uid: &str) {
        let mine: Vec<Ev> = self.evs.iter().filter(|e| e.uid == uid).cloned().collect();
        for e in self.evs.iter_mut().filter(|e| e.uid == uid) {
            (e.changed, e.etag) = (false, String::new());
        }
        let copy = format!("copia-{uid}");
        for mut e in mine {
            (e.uid, e.href, e.etag, e.changed) = (copy.clone(), String::new(), String::new(), true);
            e.title.push_str(" (copia di qui)");
            self.evs.push(e);
        }
        (self.pick, self.ed, self.dirty) = (None, None, true);
        self.note = "Cambiato anche sul server: la tua modifica è in una copia".into();
    }

    /// Vero se i dati sono cambiati dall'ultima volta (da salvare).
    pub fn take_dirty(&mut self) -> bool {
        core::mem::take(&mut self.dirty)
    }
}
