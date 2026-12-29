//! Cuore del Telefono (docs/telefono.md §7): una pagina sola, **Chiamate**, coi preferiti in alto, i
//! filtri (Tutte, Perse, Segreteria, Registrate, Spam) e ogni riga che dice cosa è successo; la
//! tastiera a tessere col Chiama verde e le cifre che trovano anche i nomi (4-4-8 → Giulia); in
//! chiamata sei comandi (Muto, Tastiera, Vivavoce, Registra, Attesa, Aspetta per me), la trascrizione
//! dal vivo, il «premi 1, premi 2» che diventa pulsanti e Termina corallo; il **filtro** che fa
//! rispondere l'assistente agli sconosciuti; spam, numeri bloccati e Protezione; la registrazione con
//! **l'avviso all'altra persona acceso di serie** e «In breve» con il Promemoria. Tutto sul telefono:
//! voci e testi non escono. Le frasi arrivano da `voce` (il motore della voce, quando ci sarà; oggi le
//! prove e le anteprime). Quattro forme per larghezza: tasti (< 300), telefono (< 600), tablet (< 900),
//! scrivania. Modem e rubrica di `haiku-phonecore`; disegno a comandi come `haiku-testo`; no_std +
//! alloc, usato da `apps/telefono` (isolata) e dalla scrivania (`desk/src/apps/phone.rs`).
#![no_std]
extern crate alloc;

mod draw;
#[cfg(test)]
mod tests;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
pub use haiku_contatti::{fold, initials, MONTHS};
pub use haiku_phonecore::contacts::{Book, Contact};
pub use haiku_phonecore::phone::{CallState, Phone, PhoneError};
pub use haiku_phonecore::telephony::{Act, Event, Modem, SimModem};
use haiku_testo::{canc, K_PAROLA, K_TUTTO};
pub use haiku_testo::{Metrics, Posti, K_ALT, K_CLICK, K_CTRL, K_DEL, K_DOWN, K_LEFT, K_MENU, K_RIGHT, K_SHIFT, K_SYS, K_UP, SYS_CERCA, SYS_FONT, SYS_WHEEL};

/// Com'è andata: fatta, ricevuta, persa, filtrata dall'assistente, messaggio in segreteria, fermata
/// (numero bloccato o spam: non ha squillato).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Esito {
    Fatta,
    Ricevuta,
    Persa,
    Filtrata,
    Segreteria,
    Fermata,
}
const ESITI: [Esito; 6] = [Esito::Fatta, Esito::Ricevuta, Esito::Persa, Esito::Filtrata, Esito::Segreteria, Esito::Fermata];

/// Una frase: secondo dall'inizio, se l'ho detta io (o l'assistente per me), testo.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Riga {
    pub s: u32,
    pub io: bool,
    pub t: String,
}

/// Una chiamata della cronologia: `at` minuti dal 2000 (ora del posto), `dur` secondi di parlato.
/// La trascrizione resta solo se registrata, filtrata o in segreteria.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Chiamata {
    pub num: String,
    pub esito: Esito,
    pub at: u32,
    pub dur: u32,
    pub reg: bool,
    pub nota: String,
    pub righe: Vec<Riga>,
}

/// Numero segnalato: quante segnalazioni e di che tipo («Milano · telemarketing»).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Spam {
    pub num: String,
    pub n: u32,
    pub cosa: String,
}

/// La chiamata in corso (anche mentre squilla o la filtra l'assistente): `t0` quando è cominciata,
/// `su` quando ho cominciato a parlare (secondi che corrono).
#[derive(Clone, Default, Debug)]
pub struct Corrente {
    pub num: String,
    pub esce: bool,
    pub t0: u32,
    pub su: Option<u32>,
    pub filtro: bool,
    pub righe: Vec<Riga>,
    pub muto: bool,
    pub tasti: bool,
    pub viva: bool,
    pub reg: bool,
    pub attesa: bool,
    pub aspetta: bool,
    pub toni: String,
    pub ivr: Vec<(char, String)>,
    /// Chiamata cifrata fra HaikuOS (la porta chi ospita il cuore, non la linea telefonica).
    pub cifrata: bool,
}

impl Corrente {
    /// Acceso o spento, nell'ordine di `COMANDI`.
    pub fn flag(&self, i: usize) -> bool {
        [self.muto, self.tasti, self.viva, self.reg, self.attesa, self.aspetta][i]
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pagina {
    Chiamate,
    Tastiera,
    Scheda,
    Protezione,
    Bloccati,
    Linea,
}

/// Campi dell'account telefonico: server, utente, password.
pub const CAMPI: [(&str, &str); 3] = [("Server", "sip.operatore.it"), ("Utente", "Il nome o il numero dell'account"), ("Password", "La password dell'account")];

pub const FILTRI: [&str; 5] = ["Tutte", "Perse", "Segreteria", "Registrate", "Spam"];
pub const COMANDI: [&str; 6] = ["Muto", "Tastiera", "Vivavoce", "Registra", "Attesa", "Aspetta per me"];
/// Risposte pronte del filtro: la parola sul pulsante, la frase che l'assistente dice.
pub const PRONTE: [(&str, &str); 2] = [("Non mi interessa", "Non mi interessa, grazie. Buona giornata."), ("Mi scriva", "Può scrivermi un messaggio? Grazie.")];
pub const SALUTO: &str = "Ciao, risponde l'assistente. Chi parla e perché chiama?";
/// Finché non c'è un account o un telefono collegato: nessuna chiamata finta.
pub const SENZA_LINEA: &str = "Nessuna linea: le chiamate non partono ancora";
pub const AVVISO: &str = "La chiamata viene registrata.";
const GIORNI: [&str; 7] = ["domenica", "lunedì", "martedì", "mercoledì", "giovedì", "venerdì", "sabato"];
/// Dopo tanti squilli senza risposta la chiamata è persa.
const SQUILLI_S: u32 = 30;
const MAX_LOG: usize = 500;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Hit {
    Nulla,
    Riga(usize),
    Pref(usize),
    Trovato(usize),
    Filtro(u8),
    Prot,
    Fab,
    Cifra(char),
    Chiama,
    Cancella,
    Cmd(u8),
    Termina,
    Rispondi,
    Rifiuta(bool),
    Assistente,
    Pronta(u8),
    Blocca,
    Segnala,
    Play,
    Barra,
    Promemoria,
    Interr(u8),
    Bloccati,
    Sblocca(usize),
    Ivr(char),
    Contatto(usize),
    Linea,
    Campo(u8),
    Collega,
    Scollega,
}

/// Solo cifre, `+`, `*` e `#`: così si confrontano e si compongono.
pub fn cifre(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_digit() || matches!(c, '+' | '*' | '#')).collect()
}

/// Le ultime nove cifre: «+39 333 482 1907» e «3334821907» sono lo stesso numero.
fn coda(s: &str) -> String {
    let d: Vec<char> = s.chars().filter(char::is_ascii_digit).collect();
    d[d.len().saturating_sub(9)..].iter().collect()
}

pub fn stesso(a: &str, b: &str) -> bool {
    // Un nome (chiamate cifrate) non è un numero: le sue cifre non contano.
    if scritto(a) || scritto(b) {
        return a == b;
    }
    let a = coda(a);
    !a.is_empty() && a == coda(b)
}

fn scritto(s: &str) -> bool {
    s.chars().any(char::is_alphabetic)
}

/// Il numero da leggere, a gruppi; un nome resta com'è.
pub fn tel(s: &str) -> String {
    if scritto(s) { s.into() } else { haiku_contatti::tel(s) }
}

/// Lettera → tasto, come sui telefoni (2 abc … 9 wxyz).
fn t9(c: char) -> char {
    match c {
        'a'..='c' => '2',
        'd'..='f' => '3',
        'g'..='i' => '4',
        'j'..='l' => '5',
        'm'..='o' => '6',
        'p'..='s' => '7',
        't'..='v' => '8',
        'w'..='z' => '9',
        _ => '1',
    }
}

/// Minuti dal 1° gennaio 2000 (come `haiku_calendario::days`, poi l'ora).
pub fn minuti(y: i32, m: u32, d: u32, h: u32, mi: u32) -> u32 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((m as i32 + 9) % 12) + 2) / 5 + d as i32 - 1;
    let g = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 730_425;
    (g.max(0) as u32) * 1440 + h * 60 + mi
}

/// Giorni dal 1° gennaio 2000 → (anno, mese, giorno), il contrario di `minuti` (Howard Hinnant).
pub fn civil(d: i32) -> (i32, u32, u32) {
    let z = d + 730_425;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + (m <= 2) as i32, m, (doy - (153 * mp + 2) / 5 + 1) as u32)
}

/// «oggi», «ieri», «domani», il giorno della settimana nei sei vicini, poi «15 dicembre».
pub fn giorno_txt(d: u32, oggi: u32) -> String {
    match oggi as i64 - d as i64 {
        0 => "oggi".into(),
        1 => "ieri".into(),
        -1 => "domani".into(),
        -6..=6 => GIORNI[(d as i32 + 6).rem_euclid(7) as usize].into(),
        _ => {
            let (_, m, g) = civil(d as i32);
            format!("{g} {}", MONTHS[m as usize - 1])
        }
    }
}

pub fn durata(s: u32) -> String {
    if s < 60 {
        format!("{s} s")
    } else {
        format!("{} min", (s + 30) / 60)
    }
}

/// «04:32», o «1:02:03» oltre l'ora.
pub fn orologio(s: u32) -> String {
    match s / 3600 {
        0 => format!("{:02}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

pub fn maiuscola(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// Primi `n` caratteri, coi puntini se è più lungo.
fn corto(s: &str, n: usize) -> String {
    match s.char_indices().nth(n) {
        Some((i, _)) => format!("{}…", s[..i].trim_end()),
        None => s.into(),
    }
}

/// Il menu vocale detto dalla linea: «Per conto e carte premi 1, per mutui premi 2» →
/// [('1', "Conto e carte"), ('2', "Mutui")].
pub fn menu_vocale(t: &str) -> Vec<(char, String)> {
    let mut v = Vec::new();
    for p in t.split([',', '.', ';']) {
        let l = p.trim();
        let Some(i) = ["premi ", "prema ", "digiti ", "digita "].iter().filter_map(|w| l.find(w)).min() else { continue };
        let Some(k) = l[i..].chars().find(|c| c.is_ascii_digit() || matches!(c, '*' | '#')) else { continue };
        let s = l[..i].trim();
        let s = s.strip_prefix("Per ").or(s.strip_prefix("per ")).unwrap_or(s).trim();
        if !s.is_empty() && v.len() < 8 {
            v.push((k, maiuscola(s)));
        }
    }
    v
}

/// «In breve»: le frasi con un giorno, un'ora, una cifra o un impegno, al più tre. Regole semplici,
/// sul telefono: niente rete.
pub fn in_breve(c: &Chiamata) -> Vec<String> {
    const CHIAVI: [&str; 15] = ["domani", "oggi", "luned", "marted", "mercoled", "gioved", "venerd", "sabato", "domenica", "alle ", "entro", "porti", "portare", "appuntamento", "preventivo"];
    let mut v = Vec::new();
    for r in c.righe.iter().filter(|r| r.t != AVVISO && r.t != SALUTO) {
        for f in r.t.split(['.', '!', '?']).map(str::trim) {
            let l = fold(f);
            if v.len() < 3 && f.len() > 8 && (f.chars().any(|c| c.is_ascii_digit()) || CHIAVI.iter().any(|k| l.contains(k))) {
                v.push(maiuscola(f));
            }
        }
    }
    v
}

/// Quando dice una frase: «martedì alle 10», «domani alle 9:30» → minuti dal 2000; senza un'ora, o
/// se è già passato, niente.
pub fn quando(f: &str, now: u32) -> Option<u32> {
    let l = fold(f);
    let i = l.find("alle ")? + 5;
    let mut it = l[i..].split(|c: char| !c.is_ascii_digit());
    let h: u32 = it.next()?.parse().ok()?;
    let m: u32 = it.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    if h > 23 || m > 59 {
        return None;
    }
    let oggi = now / 1440;
    let wd = (oggi + 6) % 7;
    let g = if l.contains("domani") {
        oggi + 1
    } else if let Some(k) = ["domenica", "luned", "marted", "mercoled", "gioved", "venerd", "sabato"].iter().position(|g| l.contains(g)) {
        oggi + (k as u32 + 7 - wd) % 7
    } else {
        oggi
    };
    let t = g * 1440 + h * 60 + m;
    (t > now).then_some(t)
}

pub struct Telefono {
    pub ph: Phone<SimModem>,
    pub m: Metrics,
    posti: Posti,
    /// Minuti dal 2000 (ora del posto) e secondi che corrono: li dà chi ospita (`tick`).
    pub now: u32,
    pub sec: u32,
    pub log: Vec<Chiamata>,
    /// Le chiamate appena tolte e il loro posto, finché si può annullare; e quante volte finora.
    tolte: Vec<(usize, Chiamata)>,
    fatti: u8,
    pub spam: Vec<Spam>,
    pub bloccati: Vec<String>,
    /// Protezione: filtra gli sconosciuti, blocca il sospetto spam, avvisa l'altra persona quando
    /// registri, trascrizione e riassunto. Tutti accesi di serie.
    pub filtra: bool,
    pub blocca_spam: bool,
    pub avvisa: bool,
    pub trascrivi: bool,
    pub cur: Option<Corrente>,
    /// C'è chi ascolta e registra la voce. Senza, assistente, registrazione, trascrizione e Aspetta per
    /// me non si offrono: oggi esistono solo coi dati di prova.
    pub motore: bool,
    /// L'account della linea come è scritto nella pagina Linea, il campo col fuoco, come va; `collega`:
    /// da dare a chi porta la linea (tutto vuoto = scollega).
    pub conto: [String; 3],
    pub campo: u8,
    pub collega: bool,
    pub stato_linea: String,
    pub pagina: Pagina,
    pub filtro: u8,
    /// Chiamata scelta (indice in `log`).
    pub sel: Option<usize>,
    pub find: String,
    pub finding: bool,
    /// Ascolto della registrazione scelta: secondo, e da quando corre.
    pub pos: u32,
    pub play: Option<u32>,
    /// Promemoria (secondi dal 2000, testo): il sistema li fa suonare anche ad app chiusa.
    pub avvisi: Vec<(u32, String)>,
    pub note: String,
    /// Tasto appena premuto, acceso fino al secondo dato.
    pub lit: Option<(char, u32)>,
    /// Righe dell'elenco (indice in `log`, quante perse di fila), dalla più recente.
    pub(crate) rows: Vec<(usize, u32)>,
    pub(crate) top: usize,
    pub(crate) vis: usize,
    pub(crate) reveal: bool,
    /// Fogli che scorrono (scheda, Protezione): di quanto, e quanto sono alti.
    pub(crate) stop: i32,
    pub(crate) tall: i32,
    dirty: bool,
    pub(crate) hits: Vec<([i32; 4], Hit)>,
}

impl Default for Telefono {
    fn default() -> Self {
        Self::new()
    }
}

impl Telefono {
    pub fn new() -> Telefono {
        Telefono {
            ph: Phone::new(SimModem::new()),
            m: Metrics::default(),
            posti: Posti::lato(1000),
            now: 0,
            sec: 0,
            log: Vec::new(),
            tolte: Vec::new(),
            fatti: 0,
            spam: Vec::new(),
            bloccati: Vec::new(),
            filtra: true,
            blocca_spam: true,
            avvisa: true,
            trascrivi: true,
            cur: None,
            motore: false,
            conto: Default::default(),
            campo: 0,
            collega: false,
            stato_linea: String::new(),
            pagina: Pagina::Chiamate,
            filtro: 0,
            sel: None,
            find: String::new(),
            finding: false,
            pos: 0,
            play: None,
            avvisi: Vec::new(),
            note: String::new(),
            lit: None,
            rows: Vec::new(),
            top: 0,
            vis: 1,
            reveal: false,
            stop: 0,
            tall: 0,
            dirty: false,
            hits: Vec::new(),
        }
    }

    /// Forma per larghezza: 0 tasti (< 300), 1 telefono (< 600), 2 tablet (< 900), 3 scrivania.
    pub fn forma(&self) -> u8 {
        match self.m.w {
            ..300 => 0,
            ..600 => 1,
            ..1000 => 2,
            _ => 3,
        }
    }

    /// Le viste a sinistra solo sulla scrivania; altrove i filtri stanno sopra l'elenco.
    pub(crate) fn posti(&self) -> Posti {
        self.posti.se(self.forma() == 3)
    }

    pub fn chi(&self, num: &str) -> Option<&Contact> {
        self.ph.book.all().iter().find(|c| c.phones.iter().any(|p| stesso(p, num)))
    }

    pub fn spam_di(&self, num: &str) -> Option<&Spam> {
        self.spam.iter().find(|s| stesso(&s.num, num))
    }

    pub fn bloccato(&self, num: &str) -> bool {
        self.bloccati.iter().any(|b| stesso(b, num))
    }

    /// Nome da mostrare: dalla rubrica, «Sospetto spam», o il numero da leggere.
    pub fn nome(&self, num: &str) -> String {
        match (self.chi(num), self.spam_di(num)) {
            (Some(c), _) => c.name.clone(),
            (None, Some(_)) => "Sospetto spam".into(),
            _ => tel(num),
        }
    }

    pub fn preferiti(&self) -> Vec<&Contact> {
        self.ph.book.all().iter().filter(|c| c.fav && !c.phones.is_empty()).take(5).collect()
    }

    /// Chi corrisponde alle cifre: nel numero, o con le lettere dei tasti (4-4-8 → «Giulia»).
    pub fn corrisponde(&self, d: &str) -> Vec<&Contact> {
        let d = cifre(d);
        if d.len() < 2 {
            return Vec::new();
        }
        let nome = |c: &Contact| fold(&c.name).split_whitespace().any(|w| w.chars().map(t9).collect::<String>().starts_with(d.as_str()));
        self.ph.book.all().iter().filter(|c| c.phones.iter().any(|p| cifre(p).contains(d.as_str())) || nome(c)).take(3).collect()
    }

    fn passa(&self, c: &Chiamata) -> bool {
        let f = match self.filtro {
            0 => c.esito != Esito::Fermata,
            1 => c.esito == Esito::Persa,
            2 => c.esito == Esito::Segreteria,
            3 => c.reg,
            _ => c.esito == Esito::Fermata || self.spam_di(&c.num).is_some(),
        };
        let q = fold(&self.find);
        f && (q.is_empty() || fold(&self.nome(&c.num)).contains(&q) || cifre(&c.num).contains(q.as_str()))
    }

    /// Cercando: chi in rubrica ha quel nome o quel numero, anche se non si è mai sentito.
    pub fn in_rubrica(&self) -> Vec<(&str, &str)> {
        let q = fold(&self.find);
        if q.is_empty() {
            return Vec::new();
        }
        let ha = |c: &Contact| fold(&c.name).contains(&q) || c.phones.iter().any(|p| cifre(p).contains(q.as_str()));
        self.ph.book.all().iter().filter(|c| ha(c)).filter_map(|c| Some((c.name.as_str(), c.phones.first()?.as_str()))).take(20).collect()
    }

    fn chiama_trovato(&mut self, i: usize) {
        if let Some(n) = self.in_rubrica().get(i).map(|c| String::from(c.1)) {
            self.chiama(&n);
        }
    }

    pub fn svuota(&mut self) {
        if self.log.is_empty() {
            return;
        }
        self.tolte = core::mem::take(&mut self.log).into_iter().enumerate().rev().collect();
        (self.sel, self.pagina, self.fatti) = (None, Pagina::Chiamate, self.fatti.wrapping_add(1));
        self.cambiato();
    }

    /// Righe dell'elenco, dalla più recente; le perse di fila dallo stesso numero nello stesso giorno
    /// diventano una sola («Studio Ferri (2)»).
    pub fn refresh(&mut self) {
        let mut rows: Vec<(usize, u32)> = Vec::new();
        for (i, c) in self.log.iter().enumerate().rev() {
            if !self.passa(c) {
                continue;
            }
            match rows.last_mut() {
                Some((j, n)) if c.esito == Esito::Persa && self.log[*j].esito == Esito::Persa && self.log[*j].num == c.num && self.log[*j].at / 1440 == c.at / 1440 => *n += 1,
                _ => rows.push((i, 1)),
            }
        }
        self.rows = rows;
        self.top = self.top.min(self.rows.len().saturating_sub(1));
    }

    fn cambiato(&mut self) {
        self.dirty = true;
        self.refresh();
    }

    /// Da salvare dopo `tick` (una chiamata finita, una fermata).
    pub fn salvare(&mut self) -> bool {
        core::mem::take(&mut self.dirty)
    }

    /// Perse di oggi: il numero sul filtro «Perse».
    pub fn perse(&self) -> usize {
        self.log.iter().filter(|c| c.esito == Esito::Persa && c.at / 1440 == self.now / 1440).count()
    }

    /// Questo mese: chiamate fermate (spam e numeri bloccati) e sconosciuti filtrati.
    pub fn fermate(&self) -> (usize, usize) {
        let mese = |at: u32| {
            let (y, m, _) = civil((at / 1440) as i32);
            (y, m)
        };
        let n = |e| self.log.iter().filter(|c| c.esito == e && mese(c.at) == mese(self.now)).count();
        (n(Esito::Fermata), n(Esito::Filtrata))
    }

    pub fn squilla(&self) -> bool {
        matches!(self.ph.call, CallState::Ringing(_)) || self.cur.as_ref().is_some_and(|c| c.filtro)
    }

    /// Secondi di parlato della chiamata in corso.
    pub fn parla(&self, c: &Corrente) -> u32 {
        c.su.map_or(0, |s| self.sec.saturating_sub(s))
    }

    fn scelto(&self) -> Option<String> {
        self.sel.and_then(|i| self.log.get(i)).map(|c| c.num.clone())
    }

    /// Il tasto verde: risponde, chiama il numero scritto o la chiamata scelta; a vuoto apre Chiamate.
    pub fn verde(&mut self) {
        if self.squilla() {
            return self.rispondi();
        }
        if self.cur.is_some() {
            return;
        }
        if !self.ph.dial_buf.is_empty() {
            let n = self.ph.dial_buf.clone();
            return self.chiama(&n);
        }
        match self.scelto().filter(|_| matches!(self.pagina, Pagina::Chiamate | Pagina::Scheda)) {
            Some(n) => self.chiama(&n),
            None => self.pagina = Pagina::Chiamate,
        }
    }

    pub fn chiama(&mut self, num: &str) {
        let n = cifre(num);
        if self.cur.is_some() || n.is_empty() {
            return;
        }
        let old = core::mem::replace(&mut self.ph.dial_buf, n.clone());
        match self.ph.call() {
            Ok(()) => {
                self.ph.dial_buf.clear();
                self.cur = Some(Corrente { num: n, esce: true, t0: self.sec, ..Default::default() });
                self.pagina = Pagina::Chiamate;
            }
            Err(e) => {
                self.ph.dial_buf = old;
                self.note = if matches!(e, PhoneError::Modem(_)) { SENZA_LINEA } else { "Numero non valido" }.into();
            }
        }
    }

    /// Chiamata cifrata a `nome` (`esce`) o da `nome`: la segue chi ospita il cuore, con `ph.modem`.
    /// Falso se c'è già una chiamata.
    pub fn cifrata(&mut self, nome: &str, esce: bool) -> bool {
        if self.cur.is_some() || self.ph.call != CallState::Idle {
            return false;
        }
        self.ph.call = if esce { CallState::Dialing(nome.into()) } else { CallState::Ringing(nome.into()) };
        self.cur = Some(Corrente { num: nome.into(), esce, t0: self.sec, cifrata: true, ..Default::default() });
        self.pagina = Pagina::Chiamate;
        true
    }

    /// Arriva una chiamata: i numeri bloccati e lo spam oltre 50 segnalazioni non squillano; agli
    /// sconosciuti e al sospetto spam risponde l'assistente, se il filtro è acceso.
    fn arriva(&mut self, num: String) {
        let spam = self.spam_di(&num).map_or(0, |s| s.n);
        if self.bloccato(&num) || self.blocca_spam && spam > 50 {
            self.ph.hangup();
            let nota = if spam > 50 { "spam" } else { "numero bloccato" };
            self.log.push(Chiamata { num, esito: Esito::Fermata, at: self.now, dur: 0, reg: false, nota: nota.into(), righe: Vec::new() });
            return self.cambiato();
        }
        let filtra = self.motore && self.filtra && (spam > 0 || self.chi(&num).is_none());
        self.cur = Some(Corrente { num, t0: self.sec, ..Default::default() });
        if filtra {
            self.filtra_ora();
        }
    }

    /// L'assistente risponde a chi sta squillando: chiede chi è e perché chiama, e scrive.
    pub fn filtra_ora(&mut self) {
        let CallState::Ringing(n) = self.ph.call.clone() else { return };
        if self.ph.modem.answer().is_err() {
            return;
        }
        self.ph.call = CallState::Active(n);
        if let Some(c) = &mut self.cur {
            c.filtro = true;
            c.righe.push(Riga { s: 0, io: true, t: SALUTO.into() });
        }
    }

    /// Rispondi: alla chiamata che squilla, o prendi quella che sta filtrando l'assistente.
    pub fn rispondi(&mut self) {
        if let CallState::Ringing(n) = self.ph.call.clone() {
            if self.ph.modem.answer().is_err() {
                return;
            }
            self.ph.call = CallState::Active(n);
        }
        let sec = self.sec;
        if let Some(c) = &mut self.cur {
            c.filtro = false;
            c.su.get_or_insert(sec);
        }
    }

    /// Termina, o rifiuta; con `blocca` il numero non squilla più.
    pub fn termina(&mut self, blocca: bool) {
        let Some(n) = self.cur.as_ref().map(|c| c.num.clone()) else { return };
        if blocca && !self.bloccato(&n) {
            self.bloccati.push(n);
        }
        self.ph.hangup();
        self.chiudi();
    }

    /// La chiamata finita entra in cronologia.
    fn chiudi(&mut self) {
        let Some(c) = self.cur.take() else { return };
        let dur = self.parla(&c);
        let esito = match (c.esce, c.su.is_some(), c.filtro) {
            (true, ..) => Esito::Fatta,
            (_, true, _) => Esito::Ricevuta,
            (_, _, true) => Esito::Filtrata,
            _ => Esito::Persa,
        };
        let detto = c.righe.iter().find(|r| !r.io).map_or("", |r| r.t.as_str());
        let nota = if esito == Esito::Filtrata && !detto.is_empty() { format!("«{}»", corto(detto, 36)) } else { String::new() };
        let reg = c.reg && dur > 0;
        let righe = if reg || esito == Esito::Filtrata { c.righe } else { Vec::new() };
        let at = self.now.saturating_sub(self.sec.saturating_sub(c.t0) / 60);
        self.log.push(Chiamata { num: c.num, esito, at, dur, reg, nota, righe });
        if self.log.len() > MAX_LOG {
            self.log.remove(0);
            self.sel = None;
        }
        (self.play, self.pos) = (None, 0);
        self.cambiato();
    }

    /// Eventi del modem: chi chiama, chi risponde, chi chiude. Vero se è cambiato qualcosa.
    pub fn poll(&mut self) -> bool {
        let prima = self.ph.call.clone();
        self.ph.poll();
        if prima == self.ph.call {
            return false;
        }
        match self.ph.call.clone() {
            CallState::Ringing(n) => self.arriva(n),
            CallState::Active(_) => {
                let sec = self.sec;
                if let Some(c) = self.cur.as_mut().filter(|c| !c.filtro) {
                    c.su.get_or_insert(sec);
                }
            }
            CallState::Idle => self.chiudi(),
            CallState::Dialing(_) => {}
        }
        true
    }

    /// Il tempo che passa: secondi che corrono e minuti dal 2000. Vero se va ridisegnato.
    pub fn tick(&mut self, sec: u32, now: u32) -> bool {
        let passa = sec != self.sec;
        (self.sec, self.now) = (sec, now);
        let mut r = self.poll();
        if matches!(self.ph.call, CallState::Ringing(_)) && self.cur.as_ref().is_some_and(|c| sec.saturating_sub(c.t0) >= SQUILLI_S) {
            self.ph.hangup();
            self.chiudi();
            r = true;
        }
        if self.lit.is_some_and(|l| sec > l.1) {
            (self.lit, r) = (None, true);
        }
        let fine = self.sel.and_then(|i| self.log.get(i)).map_or(0, |c| c.dur);
        if self.play.is_some() && self.ora_pos() >= fine {
            (self.pos, self.play, r) = (fine, None, true);
        }
        r || passa && (self.cur.is_some() || self.play.is_some())
    }

    /// Una frase sentita sulla linea (dal motore della voce, sul telefono): `io` se l'ho detta io o
    /// l'assistente per me. Va nella trascrizione; il «premi 1, premi 2» diventa pulsanti; con Aspetta
    /// per me acceso, la prima voce vera fa suonare il telefono.
    pub fn voce(&mut self, io: bool, t: &str) {
        let (sec, on) = (self.sec, self.trascrivi);
        let Some(c) = &mut self.cur else { return };
        let mut torna = false;
        if !io {
            let ivr = menu_vocale(t);
            if !ivr.is_empty() {
                c.ivr = ivr;
            } else if c.aspetta {
                (c.aspetta, torna) = (false, true);
            }
        }
        if on || c.filtro || c.reg {
            c.righe.push(Riga { s: sec.saturating_sub(c.su.unwrap_or(c.t0)), io, t: corto(t, 400) });
        }
        if torna {
            self.note = "Ha risposto una persona: sei di nuovo in linea".into();
        }
    }

    /// Comandi in chiamata, nell'ordine di `COMANDI`.
    pub fn comando(&mut self, k: u8) {
        if !self.motore && matches!(k, 2 | 3 | 5) {
            return;
        }
        let (avvisa, sec) = (self.avvisa, self.sec);
        let Some(c) = self.cur.as_mut().filter(|c| !c.filtro) else { return };
        match k {
            0 => c.muto = !c.muto,
            1 => c.tasti = !c.tasti,
            2 => c.viva = !c.viva,
            3 => {
                c.reg = !c.reg;
                if c.reg && avvisa {
                    c.righe.push(Riga { s: sec.saturating_sub(c.su.unwrap_or(c.t0)), io: true, t: AVVISO.into() });
                }
            }
            4 => c.attesa = !c.attesa,
            _ => c.aspetta = !c.aspetta,
        }
        let (reg, asp) = (c.reg, c.aspetta);
        self.note = match k {
            3 if reg && avvisa => "Registrazione accesa: l'altra persona sente l'avviso".into(),
            3 if reg => "Registrazione accesa senza avviso".into(),
            5 if asp => "Aspetta per me: il telefono suona quando risponde una persona".into(),
            _ => String::new(),
        };
    }

    /// Una cifra: in chiamata è un tono, se no si compone.
    fn cifra(&mut self, ch: char) {
        self.lit = Some((ch, self.sec + 1));
        if let Some(c) = &mut self.cur {
            if c.toni.len() < 40 {
                c.toni.push(ch);
            }
            return;
        }
        self.ph.press(ch);
        self.pagina = Pagina::Tastiera;
    }

    pub fn apri_tastiera(&mut self) {
        match self.cur.is_some() {
            true => self.comando(1),
            false => self.pagina = Pagina::Tastiera,
        }
    }

    fn apri_scheda(&mut self, i: usize) {
        (self.sel, self.pagina, self.pos, self.play, self.stop) = (Some(i), Pagina::Scheda, 0, None, 0);
    }

    /// Indietro: chiude la ricerca, la tastiera, la scheda, Protezione; vero se è servito.
    pub fn indietro(&mut self) -> bool {
        if self.finding || !self.find.is_empty() {
            self.finding = false;
            self.find.clear();
            self.refresh();
            return true;
        }
        if let Some(c) = &mut self.cur {
            return core::mem::take(&mut c.tasti);
        }
        self.pagina = match self.pagina {
            Pagina::Chiamate => return false,
            Pagina::Bloccati => Pagina::Protezione,
            _ => Pagina::Chiamate,
        };
        self.ph.dial_buf.clear();
        (self.play, self.stop) = (None, 0);
        true
    }

    fn cerca(&mut self, su: bool) {
        self.finding = su;
        if su {
            self.pagina = Pagina::Chiamate;
        }
    }

    fn cancella(&mut self, b: u32) {
        if self.finding {
            canc(&mut self.find, b);
            self.refresh();
        } else if self.cur.is_none() && !self.ph.dial_buf.is_empty() {
            self.ph.backspace();
        } else {
            self.indietro();
        }
    }

    fn passo(&mut self, d: i32) {
        let n = self.rows.len() as i32;
        if n == 0 || self.cur.is_some() {
            return;
        }
        let at = self.sel.and_then(|s| self.rows.iter().position(|r| r.0 == s)).map_or(if d > 0 { -1 } else { n }, |p| p as i32);
        self.sel = Some(self.rows[(at + d).clamp(0, n - 1) as usize].0);
        self.reveal = true;
    }

    fn wheel(&mut self, d: i32) {
        if self.forma() == 1 && self.pagina != Pagina::Chiamate {
            self.stop = (self.stop - d * self.m.lh * 2).clamp(0, (self.tall - self.m.h).max(0));
        } else {
            self.top = (self.top as i32 - d).clamp(0, self.rows.len().saturating_sub(1) as i32) as usize;
        }
    }

    pub fn interr(&mut self, k: u8) {
        let b = match k {
            0 => &mut self.filtra,
            1 => &mut self.blocca_spam,
            2 => &mut self.avvisa,
            _ => &mut self.trascrivi,
        };
        *b = !*b;
        self.dirty = true;
    }

    /// Blocca o sblocca il numero scelto.
    pub fn blocca(&mut self) {
        let Some(n) = self.scelto() else { return };
        match self.bloccati.iter().position(|b| stesso(b, &n)) {
            Some(i) => {
                self.bloccati.remove(i);
                self.note = format!("{} sbloccato", tel(&n));
            }
            None => {
                self.bloccati.push(n.clone());
                self.note = format!("{} bloccato: non squillerà più", tel(&n));
            }
        }
        self.dirty = true;
    }

    /// Una segnalazione in più (solo su questo telefono).
    pub fn segnala(&mut self) {
        let Some(n) = self.scelto() else { return };
        match self.spam.iter_mut().find(|s| stesso(&s.num, &n)) {
            Some(s) => s.n += 1,
            None => self.spam.push(Spam { num: n, n: 1, cosa: "segnalato da te".into() }),
        }
        self.note = "Segnalato come spam su questo telefono".into();
        self.cambiato();
    }

    pub fn elimina(&mut self) {
        if let Some(i) = self.sel.filter(|&i| i < self.log.len()) {
            self.togli(i, 1);
        }
    }

    /// Toglie dalla cronologia la chiamata `j` e le altre perse della sua riga (`n` in tutto); Annulla le rimette.
    fn togli(&mut self, j: usize, n: u32) {
        let num = self.log[j].num.clone();
        let v: Vec<usize> = (0..=j).rev().filter(|&i| i == j || self.log[i].num == num && self.log[i].esito == Esito::Persa).take(n as usize).collect();
        self.tolte = v.into_iter().map(|i| (i, self.log.remove(i))).collect();
        (self.sel, self.pagina, self.fatti) = (None, Pagina::Chiamate, self.fatti.wrapping_add(1));
        self.cambiato();
    }

    fn rimetti(&mut self) {
        for (i, c) in core::mem::take(&mut self.tolte).into_iter().rev() {
            self.log.insert(i.min(self.log.len()), c);
        }
        self.cambiato();
    }

    /// Secondo della registrazione che si sta ascoltando.
    pub fn ora_pos(&self) -> u32 {
        self.pos + self.play.map_or(0, |t| self.sec.saturating_sub(t))
    }

    pub fn suona(&mut self) {
        let p = self.ora_pos();
        if self.play.take().is_some() {
            self.pos = p;
            return;
        }
        let fine = self.sel.and_then(|i| self.log.get(i)).map_or(0, |c| c.dur);
        if p >= fine {
            self.pos = 0;
        }
        self.play = Some(self.sec);
    }

    /// Il primo punto di «In breve» con un giorno e un'ora: (minuti dal 2000, frase).
    pub fn da_ricordare(&self) -> Option<(u32, String)> {
        let c = self.sel.and_then(|i| self.log.get(i))?;
        in_breve(c).into_iter().find_map(|f| quando(&f, self.now).map(|t| (t, f)))
    }

    pub fn promemoria(&mut self) {
        let Some((t, f)) = self.da_ricordare() else {
            self.note = "Nessun giorno e ora da ricordare".into();
            return;
        };
        let nome = self.scelto().map(|n| self.nome(&n)).unwrap_or_default();
        self.avvisi.retain(|a| a.0 > self.now * 60);
        self.avvisi.push((t * 60, format!("{nome}: {f}")));
        self.note = format!("Promemoria: {} alle {:02}:{:02}", giorno_txt(t / 1440, self.now / 1440), t / 60 % 24, t % 60);
        self.dirty = true;
    }

    fn click(&mut self, x: i32, y: i32, k: u32) {
        let (r, h) = self.hits.iter().rev().find(|(r, _)| x >= r[0] && y >= r[1] && x < r[0] + r[2] && y < r[1] + r[3]).copied().unwrap_or(([0; 4], Hit::Nulla));
        self.finding = false;
        match h {
            // Tirata di lato: a destra chiama, a sinistra se ne va.
            Hit::Riga(i) if k & K_ALT != 0 => {
                if let Some(&(j, n)) = self.rows.get(i) {
                    if k & K_CTRL != 0 {
                        self.togli(j, n);
                    } else {
                        let num = self.log[j].num.clone();
                        self.chiama(&num);
                    }
                }
            }
            Hit::Riga(i) => {
                if let Some(&(j, _)) = self.rows.get(i) {
                    self.apri_scheda(j);
                }
            }
            Hit::Pref(i) => {
                if let Some(n) = self.preferiti().get(i).map(|c| c.phones[0].clone()) {
                    self.chiama(&n);
                }
            }
            Hit::Trovato(i) => {
                let d = self.ph.dial_buf.clone();
                if let Some(n) = self.corrisponde(&d).get(i).and_then(|c| c.phones.first().cloned()) {
                    self.ph.dial_buf.clear();
                    self.chiama(&n);
                }
            }
            Hit::Filtro(f) => {
                (self.filtro, self.pagina) = (f, Pagina::Chiamate);
                self.refresh();
            }
            Hit::Prot => self.pagina = Pagina::Protezione,
            Hit::Fab => self.apri_tastiera(),
            Hit::Cifra(c) => self.cifra(c),
            Hit::Chiama => self.verde(),
            Hit::Cancella => self.cancella(8),
            Hit::Cmd(k) => self.comando(k),
            Hit::Termina => self.termina(false),
            Hit::Rispondi => self.rispondi(),
            Hit::Rifiuta(b) => self.termina(b),
            Hit::Assistente => self.filtra_ora(),
            Hit::Pronta(k) => self.voce(true, PRONTE[k as usize].1),
            Hit::Blocca => self.blocca(),
            Hit::Segnala => self.segnala(),
            Hit::Play => self.suona(),
            Hit::Barra => {
                let fine = self.sel.and_then(|i| self.log.get(i)).map_or(0, |c| c.dur);
                self.pos = ((x - r[0]).clamp(0, r[2]) as u32 * fine) / r[2].max(1) as u32;
                self.play = self.play.map(|_| self.sec);
            }
            Hit::Promemoria => self.promemoria(),
            Hit::Interr(k) => self.interr(k),
            Hit::Bloccati => self.pagina = Pagina::Bloccati,
            Hit::Sblocca(i) => {
                if i < self.bloccati.len() {
                    self.bloccati.remove(i);
                    self.dirty = true;
                }
            }
            Hit::Ivr(k) => {
                self.cifra(k);
                if let Some(c) = &mut self.cur {
                    c.ivr.clear();
                }
            }
            Hit::Contatto(i) => self.chiama_trovato(i),
            Hit::Linea => (self.pagina, self.campo) = (Pagina::Linea, 0),
            Hit::Campo(k) => self.campo = k,
            Hit::Collega => self.connetti(),
            Hit::Scollega => self.scollega(),
            Hit::Nulla => {}
        }
    }

    /// Un messaggio dalla scrivania o dal kernel: `None` se non lo usa, `Some(true)` se c'è da salvare.
    pub fn key(&mut self, k: u32) -> Option<bool> {
        self.posti = self.posti();
        if self.posti.key(k, &self.m) {
            return Some(false);
        }
        let used = if k & K_SYS != 0 {
            if k & SYS_CERCA != 0 {
                // La casella del titolo prende i tasti (bit 0) o li lascia.
                self.cerca(k & 1 != 0);
            } else if k & SYS_WHEEL != 0 {
                self.wheel(k as u8 as i8 as i32);
            } else {
                self.m.misura(k);
            }
            true
        } else {
            self.note.clear();
            if k & K_MENU != 0 {
                return self.menu(k as u16);
            }
            if k & K_CLICK != 0 {
                self.click((k >> 12 & 0xFFF) as i32, (k & 0xFFF) as i32, k);
                true
            } else {
                self.press(k)
            }
        };
        used.then(|| core::mem::take(&mut self.dirty))
    }

    /// Tasti: cifre compongono (in chiamata sono toni), lettere cercano, Invio apre o chiama,
    /// Ctrl+Invio è il tasto verde (in chiamata Termina), Esc torna, ◂ ▸ cambiano filtro.
    fn press(&mut self, k: u32) -> bool {
        let ctrl = k & K_CTRL != 0;
        let b = k & !(K_CTRL | K_ALT | K_SHIFT);
        let ch = char::from_u32(b).filter(|c| b < K_UP && !c.is_control());
        if self.pagina == Pagina::Linea && self.cur.is_none() && !ctrl && k & K_ALT == 0 {
            return self.scrivi_conto(b, ch);
        }
        let call = self.cur.is_some();
        match (b, ch.map(|c| c.to_ascii_lowercase())) {
            (13, _) if ctrl && call && !self.squilla() => self.termina(false),
            (13, _) if ctrl => self.verde(),
            (_, Some('m')) if ctrl => self.comando(0),
            (_, Some('t')) if ctrl => self.apri_tastiera(),
            (_, Some('l')) if ctrl => self.comando(2),
            (_, Some('r')) if ctrl => self.comando(3),
            (_, Some('h')) if ctrl => self.comando(4),
            (_, Some('f')) if ctrl => self.cerca(true),
            (_, Some('b')) if ctrl => self.blocca(),
            (_, Some('k')) if ctrl && !call => (self.pagina, self.campo) = (Pagina::Linea, 0),
            (_, Some('z')) if ctrl => self.rimetti(),
            _ if ctrl || k & K_ALT != 0 => return false,
            (_, Some(c)) if (c.is_ascii_digit() || matches!(c, '*' | '#' | '+')) && !self.finding => self.cifra(c),
            (_, Some(c)) if !call || self.finding => {
                (self.finding, self.pagina) = (true, Pagina::Chiamate);
                self.find.push(c);
                self.refresh();
            }
            (8 | K_PAROLA | K_TUTTO, _) => self.cancella(b),
            (27, _) => return self.indietro(),
            (13, _) if self.finding && self.rows.is_empty() => self.chiama_trovato(0),
            (13, _) if self.finding => self.finding = false,
            (13, _) if call && !self.squilla() && self.forma() == 0 => self.comando(2),
            (13, _) if !call && self.forma() == 1 && self.pagina == Pagina::Chiamate && self.ph.dial_buf.is_empty() && self.sel.is_some() => {
                self.apri_scheda(self.sel.unwrap_or(0));
            }
            (13, _) => self.verde(),
            (K_UP, _) => self.passo(-1),
            (K_DOWN, _) => self.passo(1),
            (K_LEFT | K_RIGHT, _) if !call && self.pagina == Pagina::Chiamate => {
                self.filtro = (self.filtro + if b == K_LEFT { 4 } else { 1 }) % 5;
                self.refresh();
            }
            (K_DEL, _) if !call => self.elimina(),
            _ => return false,
        }
        true
    }

    /// I tasti nella pagina Linea: scrivono nel campo, Invio e Tab passano al prossimo, in fondo collega.
    fn scrivi_conto(&mut self, b: u32, ch: Option<char>) -> bool {
        let k = self.campo as usize % 3;
        match (b, ch) {
            (_, Some(c)) if self.conto[k].len() < 80 => self.conto[k].push(c),
            (8 | K_PAROLA | K_TUTTO, _) => canc(&mut self.conto[k], b),
            (13, _) if k == 2 => self.connetti(),
            (9 | 13 | K_DOWN, _) => self.campo = (k as u8 + 1) % 3,
            (K_UP, _) => self.campo = (k as u8 + 2) % 3,
            (27, _) => return self.indietro(),
            _ => return false,
        }
        true
    }

    pub fn connetti(&mut self) {
        if self.conto.iter().any(|c| c.trim().is_empty()) {
            self.stato_linea = "Servono server, utente e password".into();
            return;
        }
        (self.collega, self.stato_linea) = (true, "Mi collego…".into());
    }

    pub fn scollega(&mut self) {
        self.conto = Default::default();
        (self.collega, self.stato_linea, self.ph.modem.online) = (true, String::new(), false);
    }

    /// Voci del ☰ e dei verbi (`declare`).
    pub fn menu(&mut self, id: u16) -> Option<bool> {
        match id {
            1 => self.apri_tastiera(),
            2 => self.verde(),
            3 => self.cerca(true),
            4 => self.pagina = Pagina::Protezione,
            5 => self.pagina = Pagina::Bloccati,
            6 => self.blocca(),
            7 => self.segnala(),
            8 => self.elimina(),
            9 => self.rimetti(),
            10..=14 => {
                (self.filtro, self.pagina) = ((id - 10) as u8, Pagina::Chiamate);
                self.refresh();
            }
            20 => self.rispondi(),
            21 => self.termina(false),
            22..=27 => self.comando((id - 22) as u8),
            28 => self.termina(false),
            29 => self.filtra_ora(),
            30..=33 => self.interr((id - 30) as u8),
            40 => self.promemoria(),
            41 => _ = self.indietro(),
            42 => self.svuota(),
            43 => (self.pagina, self.campo) = (Pagina::Linea, 0),
            _ => return None,
        }
        Some(core::mem::take(&mut self.dirty))
    }

    /// Riga in fondo: l'ultimo avviso, i tasti della chiamata o il conto. Sul telefono a tasti è la
    /// parola del tasto OK.
    pub fn status(&self) -> String {
        if self.forma() == 0 {
            return match &self.cur {
                Some(_) if self.squilla() => "Rispondi",
                Some(c) if c.viva => "Normale",
                Some(_) => "Vivavoce",
                None if !self.ph.dial_buf.is_empty() || self.sel.is_some() => "Chiama",
                None => "Chiamate",
            }
            .into();
        }
        if !self.note.is_empty() {
            return self.note.clone();
        }
        if !self.ph.modem.online && self.cur.is_none() {
            return SENZA_LINEA.into();
        }
        // Sul telefono (a tocco) niente tasti da suggerire.
        if let Some(c) = &self.cur {
            return match (self.squilla(), self.forma() == 1) {
                (true, true) => format!("{}: chiamata in arrivo", self.nome(&c.num)),
                (true, _) => format!("{}: Ctrl+Invio risponde", self.nome(&c.num)),
                (_, true) => format!("In chiamata con {}", self.nome(&c.num)),
                _ if !self.motore => "Ctrl+M muto · Ctrl+Invio termina".into(),
                _ => "Ctrl+M muto · Ctrl+R registra · Ctrl+Invio termina".into(),
            };
        }
        let n = self.log.iter().filter(|c| c.esito != Esito::Fermata).count();
        match (n, self.perse()) {
            (1, 0) => "Una chiamata".into(),
            (n, 0) => format!("{n} chiamate"),
            (n, 1) => format!("{n} chiamate, una persa oggi"),
            (n, p) => format!("{n} chiamate, {p} perse oggi"),
        }
    }

    /// Cronologia, protezione e numeri bloccati in righe di testo (la rubrica sta in Contatti).
    pub fn save(&self) -> String {
        let pulito = |s: &str| s.replace(['\n', '\t'], " ");
        let b = |v: bool| v as u8;
        let mut s = format!("telefono 2\nf {} {} {} {}\n", b(self.filtra), b(self.blocca_spam), b(self.avvisa), b(self.trascrivi));
        for n in &self.bloccati {
            s += &format!("b {n}\n");
        }
        for x in &self.spam {
            s += &format!("s {}\t{}\t{}\n", x.num, x.n, pulito(&x.cosa));
        }
        for c in &self.log {
            let e = ESITI.iter().position(|e| *e == c.esito).unwrap_or(0);
            s += &format!("c {}\t{e}\t{}\t{}\t{}\t{}\n", c.num, c.at, c.dur, b(c.reg), pulito(&c.nota));
            for r in &c.righe {
                s += &format!("r {}\t{}\t{}\n", r.s, b(r.io), pulito(&r.t));
            }
        }
        s
    }

    /// La rubrica di sistema (vCard) al posto di quella che c'era; vero se è cambiata.
    pub fn contatti(&mut self, vcard: &str) -> bool {
        let mut b = Book::new();
        b.read_vcard(vcard);
        let nuova = b.all() != self.ph.book.all();
        if nuova {
            self.ph.book = b;
            self.refresh();
        }
        nuova
    }

    /// La versione 1 partiva da una cronologia inventata e il modem era finto: di quella restano solo
    /// le scelte e i numeri bloccati dalla persona.
    pub fn load(&mut self, s: &str) {
        let finta = s.starts_with("telefono 1\n");
        let vera = |l: &&str| !finta || l.starts_with("f ") || l.starts_with("b ") && !["b +390212345678", "b 3401112223"].contains(l);
        for l in s.lines().filter(vera) {
            let (Some(k), Some(v)) = (l.get(..2), l.get(2..)) else { continue };
            let f: Vec<&str> = v.split('\t').collect();
            let n = |i: usize| f.get(i).and_then(|x| x.parse::<u32>().ok()).unwrap_or(0);
            match k {
                "f " => {
                    let b: Vec<bool> = v.split(' ').map(|x| x == "1").collect();
                    if let [a, b, c, d] = b[..] {
                        (self.filtra, self.blocca_spam, self.avvisa, self.trascrivi) = (a, b, c, d);
                    }
                }
                "b " => self.bloccati.push(v.into()),
                "s " if f.len() == 3 => self.spam.push(Spam { num: f[0].into(), n: n(1), cosa: f[2].into() }),
                "c " if f.len() == 6 => {
                    let esito = ESITI[(n(1) as usize).min(5)];
                    self.log.push(Chiamata { num: f[0].into(), esito, at: n(2), dur: n(3), reg: f[4] == "1", nota: f[5].into(), righe: Vec::new() });
                }
                "r " if f.len() == 3 => {
                    if let Some(c) = self.log.last_mut() {
                        c.righe.push(Riga { s: n(0), io: f[1] == "1", t: f[2].into() });
                    }
                }
                _ => {}
            }
        }
        self.refresh();
    }

    /// I dati delle tavole di docs/telefono.md §7 (nomi e numeri finti), per le anteprime e le prove:
    /// oggi alle 13:27 la cronologia è quella del telefono a tocco.
    pub fn esempio(&mut self) {
        self.motore = true;
        for (n, p) in [("Mamma", "3471125590"), ("Giulia Bianchi", "3334821907"), ("Marco Rossi", "3357712046"), ("Studio Ferri", "0287345521"), ("Luca Moretti", "3392058813")] {
            let _ = self.ph.book.put(Contact { name: n.into(), phones: alloc::vec![p.into()], fav: true, ..Contact::default() });
        }
        let _ = self.ph.book.add("Elena Conti", &["3482219034"], &[]);
        self.spam = alloc::vec![
            Spam { num: "+390294753310".into(), n: 214, cosa: "Milano · telemarketing".into() },
            Spam { num: "+390645217788".into(), n: 63, cosa: "Roma · energia".into() },
        ];
        self.bloccati = alloc::vec!["+390212345678".into(), "3401112223".into()];
        let oggi = self.now / 1440 * 1440;
        let r = |s: u32, io: bool, t: &str| Riga { s, io, t: t.into() };
        let c = |num: &str, esito: Esito, at: u32, dur: u32, nota: &str| Chiamata { num: num.into(), esito, at, dur, reg: false, nota: nota.into(), righe: Vec::new() };
        let mut log = Vec::new();
        for d in (1..9).rev() {
            log.push(c("+390645217788", Esito::Fermata, oggi - d * 1440 + 600 + d * 13, 0, "spam"));
        }
        log.push(c("+393519988776", Esito::Filtrata, oggi - 3 * 1440 + 15 * 60, 0, "«sondaggio sulla mobilità»"));
        log.push(c("3392058813", Esito::Ricevuta, oggi - 1440 + 18 * 60 + 40, 300, ""));
        log.push(c("3334821907", Esito::Fatta, oggi + 9 * 60 + 12, 180, ""));
        let mut s = c("3357712046", Esito::Segreteria, oggi + 11 * 60 + 20, 24, "«ti richiamo dopo pranzo»");
        s.righe.push(r(0, false, "Ciao, sono Marco: ti richiamo dopo pranzo per sabato. Porta tu le chiavi della cantina."));
        log.push(s);
        log.push(c("3471125590", Esito::Ricevuta, oggi + 12 * 60 + 40, 480, ""));
        log.push(c("0287345521", Esito::Persa, oggi + 12 * 60 + 55, 0, ""));
        log.push(c("0287345521", Esito::Persa, oggi + 12 * 60 + 58, 0, ""));
        let mut f = c("+390294753310", Esito::Filtrata, oggi + 13 * 60 + 5, 0, "«offerta luce e gas»");
        f.righe = alloc::vec![r(0, true, SALUTO), r(4, false, "Buongiorno, sono Elena. Chiamo per un'offerta sulla bolletta di luce e gas...")];
        log.push(f);
        let mut g = c("0287345521", Esito::Fatta, oggi + 13 * 60 + 10, 843, "");
        g.reg = true;
        g.righe = alloc::vec![
            r(0, true, AVVISO),
            r(12, false, "Buongiorno, la richiamo per la pratica del mutuo."),
            r(31, true, "Grazie! Quando possiamo vederci?"),
            r(48, false, "Le propongo martedì alle 10:00, in studio."),
            r(70, false, "Porti le buste paga e i documenti del mutuo."),
            r(95, true, "Va bene, ci sarò."),
            r(118, false, "Il preventivo arriva per posta entro venerdì."),
        ];
        log.push(g);
        self.log = log;
        self.refresh();
    }
}
