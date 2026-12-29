//! Cuore di Posta come KMail (KDE) e Mail: tre colonne (cartelle, elenco con anteprima a discussioni, il
//! messaggio con intestazione e citazioni) che stringendo diventano due e poi una, con Indietro. Risposta,
//! risposta a tutti e inoltro, Bozze che si salvano da sole, Archivio e Cestino con Annulla (anche di molti
//! insieme, o tirando la riga di lato), Cerca veloce sopra l'elenco (o nella casella del titolo, se il
//! sistema la disegna: `SYS_CERCA`).
//! Disegno a comandi come `haiku-testo`; no_std + alloc, usato da `apps/posta` (isolata) e dalla
//! scrivania (`desk/src/apps/mail.rs`). Nessun account ancora: i messaggi restano «In uscita».
#![no_std]
extern crate alloc;

mod draw;
pub mod imap;
pub mod mime;
pub mod smtp;
mod sync;
#[cfg(test)]
mod tests;

pub use haiku_account::Conto;
pub use sync::{Rete, PAGINA};

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use haiku_testo::draw::{SUGG, S_OROLOGIO, S_PERSONA, S_POSTA, S_STELLA};
use haiku_testo::{canc, filtri, filtro, persone, scrivi, K_PAROLA, K_TUTTO, SYS_TESTO};
pub use haiku_testo::{Metrics, Posti, K_ALT, K_CLICK, K_CTRL, K_DEL, K_DOWN, K_END, K_HOME, K_MENU, K_PGDN, K_PGUP, K_SHIFT, K_SYS, K_UP, SYS_CERCA, SYS_FONT, SYS_WHEEL};

/// Le cartelle fisse; dopo, da `ALTRE` in su, quelle in più del server.
pub const FOLDERS: [&str; 7] = ["Arrivo", "In uscita", "Bozze", "Cestino", "Archivio", "Inviata", "Indesiderata"];
/// Come stanno in fila nella barra laterale e in Alt+1…7.
const IN_FILA: [u8; 7] = [ARRIVO, USCITA, BOZZE, INVIATA, ARCHIVIO, SPAM, CESTINO];
pub const ARRIVO: u8 = 0;
pub const USCITA: u8 = 1;
pub const BOZZE: u8 = 2;
pub const CESTINO: u8 = 3;
pub const ARCHIVIO: u8 = 4;
pub const INVIATA: u8 = 5;
pub const SPAM: u8 = 6;
pub const ALTRE: u8 = 7;
/// Segni del messaggio: letto, importante.
pub const READ: u8 = 1;
pub const STAR: u8 = 2;
/// Chi scrive da qui, finché non ci sono account.
pub const ME: &str = "Io";
const MONTHS: [&str; 12] = ["gen", "feb", "mar", "apr", "mag", "giu", "lug", "ago", "set", "ott", "nov", "dic"];

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Msg {
    pub folder: u8,
    pub flags: u8,
    /// Minuti di `stamp`: ordina e dice data e ora.
    pub t: u32,
    pub from: String,
    pub to: String,
    pub subj: String,
    pub body: String,
    /// Numero sul server (0 = solo qui, o non ancora ritrovato).
    pub uid: u32,
    /// Message-ID.
    pub mid: String,
    /// Come il server lo ha: cartella e segni.
    pub srv: (u8, u8),
    /// Il testo è arrivato.
    pub pronto: bool,
    /// Nomi e misure degli allegati.
    pub att: Vec<(String, u32)>,
    /// Copie di ciò che si scrive qui (in quel che arriva il Cc sta già in `to`).
    pub cc: String,
    pub ccn: String,
}

/// Scrittura: A, Oggetto, Testo; campo attivo; bozza da cui viene; come (0 nuovo, 1 risposta,
/// 2 a tutti, 3 inoltro).
#[derive(Default)]
pub struct Compose {
    /// A, Oggetto, Testo, Cc, Ccn.
    pub f: [String; 5],
    /// Cc e Ccn a vista.
    pub copie: bool,
    pub at: usize,
    pub draft: Option<usize>,
    pub how: u8,
    /// Dove si scrive nel testo, in byte (`haiku_testo::scrivi`).
    pub punto: usize,
    pub att: Vec<mime::Allegato>,
}

/// I campi di indirizzi: A, Cc, Ccn.
fn indirizzi_in(k: usize) -> bool {
    matches!(k, 0 | 3 | 4)
}

/// Il campo dopo (o prima) nell'ordine in cui si vedono.
fn vicino(c: &Compose, indietro: bool) -> usize {
    let giro: &[usize] = if c.copie { &[0, 3, 4, 1, 2] } else { &[0, 1, 2] };
    let k = giro.iter().position(|&x| x == c.at).unwrap_or(0);
    giro[(k + if indietro { giro.len() - 1 } else { 1 }) % giro.len()]
}

#[derive(Clone, Copy, PartialEq)]
enum Hit {
    Folder(u8),
    Row(usize),
    /// Il ritratto di una riga: mette il messaggio nella scelta, o lo toglie.
    Volto(usize),
    Find,
    Field(usize),
    Send,
    /// Campo del modulo dell'account, «Accedi».
    Conto(usize),
    Accedi,
    Altri,
    /// Salva il suo `n`-esimo allegato.
    Salva(usize),
    /// «Allega» e «togli il suo `n`-esimo allegato», mentre si scrive.
    Allega,
    Togli(usize),
    /// Mostra Cc e Ccn.
    Copie,
    Microsoft,
    /// Il `n`-esimo account.
    Account(usize),
}

const TESTI_SALVATI: usize = 512 << 10;
const MAX_ALLEGATI: usize = 8 << 20;

pub struct Posta {
    pub msgs: Vec<Msg>,
    pub folder: u8,
    /// Messaggio scelto (indice in `msgs`).
    pub open: Option<usize>,
    /// Foglio stretto: il messaggio a tutta pagina sopra l'elenco.
    pub page: bool,
    /// Cerca veloce: parola, e se ha il fuoco.
    pub find: Option<String>,
    pub finding: bool,
    /// Cerca la disegna il sistema nel titolo (`SYS_CERCA`): niente campo sopra l'elenco.
    pub cerca: bool,
    pub compose: Option<Compose>,
    /// Dove sta il campo «A» nell'ultimo disegno.
    pub(crate) campo_a: [i32; 4],
    pub m: Metrics,
    posti: Posti,
    /// Adesso (`stamp`): l'ora per i messaggi di oggi e per quelli nuovi.
    pub now: u32,
    /// Prima riga dell'elenco a schermo, righe che ci stanno, righe del messaggio saltate.
    top: usize,
    vis: usize,
    skip: usize,
    /// Più messaggi scelti insieme (indici in `msgs`).
    pub scelti: Vec<usize>,
    /// Da dove si allunga la scelta (Maiusc).
    ancora: Option<usize>,
    /// Ultimo spostamento (messaggio, cartella di prima), per Annulla e Ctrl+Z; quanti ne sono stati fatti,
    /// e che cosa dice il biglietto.
    undo: Vec<(usize, u8)>,
    fatti: u8,
    fatto: String,
    note: &'static str,
    dirty: bool,
    /// L'account (nel cassetto cifrato), il modulo per metterlo (campi e campo attivo).
    pub conto: Option<Conto>,
    pub nuovo: Option<([String; 5], usize)>,
    /// In fondo a quel che si scrive; si cambia nel modulo dell'account.
    pub firma: String,
    chiedi_conto: bool,
    /// Tutti gli account del cassetto e l'indirizzo di quello di cui si vede la posta.
    pub(crate) conti: Vec<Conto>,
    attivo: String,
    /// Si passa a un altro account (con la sua firma, se appena scritta): l'app cambia file e chiama `cambia`.
    pub cambio: Option<(Conto, Option<String>)>,
    /// L'identificativo per l'accesso Microsoft (`oauth::CLIENT_MICROSOFT`) e l'accesso in corso.
    pub client: &'static str,
    pub accesso: Option<sync::Accesso>,
    salva_conto: bool,
    linea: sync::Linea,
    /// Cartelle del server: quelle con un uso, e le altre (indici da `ALTRE`).
    cartelle_fisse: Vec<imap::Cartella>,
    pub cartelle: Vec<imap::Cartella>,
    validita: Vec<(String, u32)>,
    totale: Vec<(u8, u32)>,
    /// Pagine da `PAGINA` messaggi chieste.
    pagine: u16,
    /// Eliminati per sempre, da togliere anche sul server.
    via: Vec<(u8, u32)>,
    /// Allegati del messaggio aperto.
    pub allegati: Vec<mime::Allegato>,
    /// Di quale messaggio sono (cartella del server, uid) e quale va salvato.
    allegati_di: (u8, u32),
    da_salvare: Option<(u8, u32, usize)>,
    /// Cosa si è cercato sul server e quali (cartella, uid) ha trovato.
    trovati: (String, Vec<(u8, u32)>),
    /// Gli allegati dei messaggi scritti qui e non ancora partiti, per Message-ID.
    pub(crate) uscite: Vec<(String, Vec<mime::Allegato>)>,
    /// `uscite` è cambiata: l'app la riscrive (`salva_uscite`).
    pub uscite_nuove: bool,
    /// Le bozze copiate sul server: Message-ID e impronta di com'erano.
    pub(crate) bozze_su: Vec<(String, u32)>,
    /// L'utente vuole allegare: l'app chiede al sistema di fargli scegliere un file.
    pub scegli_file: bool,
    /// L'ultima posta arrivata da avvisare: quando (secondi di qui dal 2000) e «chi: oggetto».
    avviso: Option<(u32, String)>,
    /// Adesso in secondi dal 2000, per l'avviso.
    pub secondi: u32,
    /// Fuso, in minuti da UTC (date dei messaggi).
    pub tz: i32,
    hits: Vec<([i32; 4], Hit)>,
}

/// Minuti dal 2000 con mesi di 31 giorni: basta per ordinare e ridire data e ora.
pub fn stamp(y: u32, mo: u32, d: u32, h: u32, mi: u32) -> u32 {
    (((y.saturating_sub(2000) * 12 + mo.clamp(1, 12) - 1) * 31 + d.clamp(1, 31) - 1) * 24 + h) * 60 + mi
}

/// La data di un messaggio nuovo come la vuole la posta (RFC 5322).
fn quando(t: u32, tz: i32) -> String {
    let m = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][(t / 44640 % 12) as usize];
    format!("{} {m} {} {:02}:{:02}:00 {}{:02}{:02}", t / 1440 % 31 + 1, 2000 + t / 535_680, t / 60 % 24, t % 60, if tz < 0 { '-' } else { '+' }, tz.abs() / 60, tz.abs() % 60)
}

/// «08:40» per oggi, «13 dic» per gli altri giorni; `full` sempre «13 dic 08:40».
pub fn when(t: u32, now: u32, full: bool) -> String {
    let (day, hm) = (format!("{} {}", t / 1440 % 31 + 1, MONTHS[(t / 44640 % 12) as usize]), format!("{:02}:{:02}", t / 60 % 24, t % 60));
    match (full, t / 1440 == now / 1440) {
        (true, _) => format!("{day} {hm}"),
        (_, true) => hm,
        _ => day,
    }
}

/// Oggetto della discussione, senza «Re:», «Fwd:», «R:», «I:» davanti.
pub fn thread(mut s: &str) -> &str {
    loop {
        s = s.trim_start();
        match ["re:", "r:", "fwd:", "fw:", "i:"].iter().find(|p| s.len() >= p.len() && s.as_bytes()[..p.len()].eq_ignore_ascii_case(p.as_bytes())) {
            Some(p) => s = &s[p.len()..],
            None => return s.trim_end(),
        }
    }
}

/// Nome senza l'indirizzo: «Giulia Rossi <giulia@esempio.it>» → «Giulia Rossi».
pub fn name(s: &str) -> &str {
    s.split(" <").next().unwrap_or(s)
}

fn sample() -> Vec<Msg> {
    let m = |flags, t, from: &str, to: &str, subj: &str, body: &str| Msg { folder: ARRIVO, flags, t, from: from.into(), to: to.into(), subj: subj.into(), body: body.into(), pronto: true, ..Msg::default() };
    let (g, k) = ("Giulia Rossi <giulia@esempio.it>", "Marco Bianchi <marco@esempio.it>");
    alloc::vec![
        m(0, stamp(2026, 12, 12, 9, 0), "HaikuOS <benvenuto@haiku.local>", ME, "Benvenuto in Posta", "Ciao!\n\nPosta funziona come KMail: a sinistra le cartelle, in alto i messaggi raccolti per discussione, qui sotto quello scelto.\n\nR risponde, A risponde a tutti, F inoltra, S segna come importante, Canc sposta nel Cestino e Ctrl+Z lo riporta. Ctrl+F cerca, Ctrl+N scrive. Quello che lasci a metà resta nelle Bozze.\n\nQuesti sono messaggi di esempio: con «Aggiungi account» arriva la tua posta."),
        m(READ, stamp(2026, 12, 13, 10, 15), g, &format!("{ME}, {k}"), "Riunione di lunedì", "Ciao a tutti,\nlunedì alle 10 ci vediamo per il punto sul progetto. Portate le schermate nuove.\n\nGiulia"),
        m(READ, stamp(2026, 12, 13, 11, 2), k, &format!("{g}, {ME}"), "Re: Riunione di lunedì", "Per me va bene, porto anche i tempi della PSP.\n\n> lunedì alle 10 ci vediamo per il punto sul progetto.\n\nMarco"),
        m(0, stamp(2026, 12, 14, 8, 40), g, &format!("{ME}, {k}"), "Re: Riunione di lunedì", "Perfetto: sala piccola, il caffè lo porto io.\n\n> Per me va bene, porto anche i tempi della PSP."),
        m(READ | STAR, stamp(2026, 12, 12, 19, 30), "Luca Verdi <luca@esempio.it>", ME, "Foto della gita", "Ecco le foto di domenica: le trovi nella cartella condivisa. La terza è la mia preferita!"),
        m(READ, stamp(2026, 12, 11, 16, 5), "Biblioteca civica <prestiti@esempio.it>", ME, "Il libro è arrivato", "Gentile lettore,\nil libro che ha prenotato è disponibile al banco prestiti fino a sabato.\n\nBiblioteca civica"),
    ]
}

impl Default for Posta {
    fn default() -> Self {
        Self::new()
    }
}

impl Posta {
    pub fn new() -> Posta {
        Posta { msgs: sample(), folder: ARRIVO, open: None, page: false, find: None, finding: false, cerca: false, compose: None, campo_a: [0; 4], m: Metrics::default(), posti: Posti::lato(760), now: stamp(2026, 12, 14, 12, 0), top: 0, vis: 8, skip: 0, scelti: Vec::new(), ancora: None, undo: Vec::new(), fatti: 0, fatto: String::new(), note: "", dirty: false, conto: None, nuovo: None, firma: String::new(), chiedi_conto: true, conti: Vec::new(), attivo: String::new(), cambio: None, client: haiku_account::oauth::CLIENT_MICROSOFT, accesso: None, salva_conto: false, linea: sync::Linea::nuova(), cartelle_fisse: Vec::new(), cartelle: Vec::new(), validita: Vec::new(), totale: Vec::new(), pagine: 1, via: Vec::new(), allegati: Vec::new(), allegati_di: (0, 0), da_salvare: None, trovati: Default::default(), uscite: Vec::new(), uscite_nuove: false, bozze_su: Vec::new(), scegli_file: false, avviso: None, secondi: 0, tz: 60, hits: Vec::new() }
    }

    /// Messaggi e cartelle salvati (`save`): campi separati da 0x1F, righe da 0x1E.
    pub fn load(&mut self, s: &str) {
        let (mut v, mut fisse, mut altre, mut su, mut firma) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), String::new());
        for r in s.split('\x1e').filter(|r| !r.is_empty()) {
            let f: Vec<&str> = r.split('\x1f').collect();
            let g = |i: usize| f.get(i).copied().unwrap_or("");
            let n = |i: usize| g(i).parse::<u32>().unwrap_or(0);
            if g(0) == "A" {
                self.attivo = g(1).into();
                continue;
            }
            if g(0) == "F" {
                firma = g(1).into();
                continue;
            }
            if g(0) == "B" {
                su.push((g(1).into(), n(2)));
                continue;
            }
            if g(0) == "C" {
                use imap::Uso::*;
                let uso = [Arrivo, Inviata, Bozze, Cestino, Archivio, Spam, Altro][n(3).min(6) as usize];
                let c = imap::Cartella { server: g(1).into(), nome: g(2).into(), uso };
                if uso == Altro { altre.push(c) } else { fisse.push(c) }
                continue;
            }
            let att = g(12).split('|').filter_map(|a| a.rsplit_once(':')).map(|(n, k)| (n.into(), k.parse().unwrap_or(0))).collect();
            let folder = n(0).min(250) as u8;
            v.push(Msg { folder, flags: n(1) as u8, t: n(2), from: g(3).into(), to: g(4).into(), subj: g(5).into(), body: g(6).into(), uid: n(7), mid: g(8).into(), srv: (f.get(9).map_or(folder, |_| n(9) as u8), n(10) as u8), pronto: f.len() < 8 || n(11) == 1, att, cc: g(13).into(), ccn: g(14).into() });
        }
        (self.cartelle_fisse, self.cartelle, self.bozze_su, self.firma) = (fisse, altre, su, firma);
        if !v.is_empty() {
            (self.msgs, self.open) = (v, None);
            self.dimentica();
        }
    }

    pub fn save(&self) -> String {
        let pulito = |s: &str| s.replace(['\x1e', '\x1f'], " ");
        let c = self.cartelle_fisse.iter().chain(&self.cartelle).map(|c| format!("C\x1f{}\x1f{}\x1f{}\x1e", pulito(&c.server), pulito(&c.nome), c.uso as u8));
        // I testi: solo i più recenti fino a mezzo MB (gli altri si riscaricano aprendoli); le cose
        // scritte qui restano sempre.
        let mut per_data: Vec<(u32, usize)> = self.msgs.iter().filter(|m| m.uid > 0).map(|m| (m.t, m.body.len())).collect();
        per_data.sort_unstable_by(|a, b| b.cmp(a));
        let mut spazio = TESTI_SALVATI;
        let soglia = per_data.iter().find(|x| spazio.checked_sub(x.1).map(|r| spazio = r).is_none()).map_or(0, |x| x.0 + 1);
        let m = self.msgs.iter().map(|m| {
            let tieni = m.uid == 0 || m.t >= soglia;
            let att: Vec<String> = m.att.iter().map(|a| format!("{}:{}", pulito(&a.0).replace('|', " "), a.1)).collect();
            format!("{}\x1f{}\x1f{}\x1f{}\x1f{}\x1f{}\x1f{}\x1f{}\x1f{}\x1f{}\x1f{}\x1f{}\x1f{}\x1f{}\x1f{}\x1e", m.folder, m.flags, m.t, pulito(&m.from), pulito(&m.to), pulito(&m.subj), pulito(if tieni { &m.body } else { "" }), m.uid, pulito(&m.mid), m.srv.0, m.srv.1, (m.pronto && tieni) as u8, att.join("|"), pulito(&m.cc), pulito(&m.ccn))
        });
        let b = self.bozze_su.iter().map(|b| format!("B\x1f{}\x1f{}\x1e", pulito(&b.0), b.1));
        let f = Some(format!("F\x1f{}\x1e", pulito(&self.firma))).filter(|_| !self.firma.is_empty());
        let a = self.conto.as_ref().map(|c| format!("A\x1f{}\x1e", pulito(&c.indirizzo)));
        c.chain(a).chain(f).chain(b).chain(m).collect()
    }

    /// Salvato: `giro` non lo richiede più.
    pub fn pulito(&mut self) {
        self.dirty = false;
    }

    pub fn nome_cartella(&self, f: u8) -> &str {
        FOLDERS.get(f as usize).copied().or_else(|| self.cartelle.get((f - ALTRE) as usize).map(|c| c.nome.as_str())).unwrap_or(FOLDERS[0])
    }

    /// Le cartelle a schermo, in ordine: senza account solo quelle locali.
    pub(crate) fn in_fila(&self) -> Vec<u8> {
        let mut v: Vec<u8> = IN_FILA.into_iter().filter(|&f| matches!(f, ARRIVO | USCITA | BOZZE | CESTINO | ARCHIVIO) || self.conto.is_some() && self.sul_server(f).is_some()).collect();
        v.extend((0..self.cartelle.len()).map(|k| ALTRE + k as u8));
        v
    }

    /// Passa all'account `c`; `salvato` è il suo file (vuoto se è nuovo).
    pub fn cambia(&mut self, c: Conto, firma: Option<String>, salvato: &str) {
        self.msgs.clear();
        (self.cartelle_fisse, self.cartelle, self.validita, self.totale) = Default::default();
        (self.open, self.compose, self.nuovo, self.find, self.finding, self.page) = (None, None, None, None, false, false);
        (self.folder, self.top, self.pagine, self.trovati, self.da_salvare, self.avviso) = (ARRIVO, 0, 1, Default::default(), None, None);
        self.firma.clear();
        self.bozze_su.clear();
        self.via.clear();
        self.allegati.clear();
        self.dimentica();
        self.load(salvato);
        if let Some(f) = firma {
            self.firma = f;
        }
        self.attivo = c.indirizzo.clone();
        (self.conto, self.salva_conto, self.dirty) = (Some(c), true, true);
        self.linea.stato = "Collegamento…".into();
    }

    /// Il modulo per un account in più, vuoto.
    pub fn altro_conto(&mut self) {
        self.nuovo_conto();
        self.nuovo = Some((Default::default(), 0));
    }

    /// Il modulo dell'account, già compilato se ce n'è uno.
    pub fn nuovo_conto(&mut self) {
        let c = self.conto.clone().unwrap_or_default();
        let at = if c.indirizzo.is_empty() { 0 } else { 1 };
        self.nuovo = Some(([c.indirizzo, String::new(), c.imap, c.smtp, self.firma.clone()], at));
        (self.compose, self.finding, self.page) = (None, false, false);
    }

    /// «Accedi»: l'account va nel cassetto e si scarica la posta.
    fn accedi(&mut self) {
        let Some(([a, p, i, s, firma], at)) = &mut self.nuovo else { return };
        let a = a.trim();
        let firma = String::from(firma.trim());
        // Stesso indirizzo e password vuota: resta quella di prima (si cambia solo la firma, o un server).
        if let (true, Some(x)) = (p.is_empty(), self.conto.as_ref().filter(|x| x.indirizzo == a)) {
            p.clone_from(&x.segreto);
        }
        if !a.contains('@') {
            (*at, self.note) = (0, "Manca l'indirizzo");
            return;
        }
        if p.is_empty() {
            (*at, self.note) = (1, "Manca la password");
            return;
        }
        let (pi, ps) = Conto::consigliati(a);
        let c = Conto { indirizzo: a.into(), segreto: p.clone(), imap: if i.is_empty() { pi } else { i.clone() }, smtp: if s.is_empty() { ps } else { s.clone() } };
        self.usa_conto(c, firma);
    }

    /// «Accedi con Microsoft»: serve solo l'indirizzo, il resto si fa sul sito di Microsoft.
    pub fn accedi_microsoft(&mut self) {
        let Some(([a, _, i, s, firma], at)) = &mut self.nuovo else { return };
        let a = a.trim();
        if !a.contains('@') {
            (*at, self.note) = (0, "Manca l'indirizzo");
            return;
        }
        let server = |v: &str, o: &str| String::from(if v.is_empty() { o } else { v });
        let (imap, smtp) = (server(i, "outlook.office365.com:993"), server(s, "smtp-mail.outlook.com:587"));
        self.accesso = Some(sync::Accesso::new(a.into(), imap, smtp, firma.trim().into()));
    }

    pub(crate) fn usa_conto(&mut self, c: Conto, firma: String) {
        // Un account in più: quello di prima tiene la sua posta nel suo file.
        if self.conto.as_ref().is_some_and(|x| x.indirizzo != c.indirizzo) {
            (self.cambio, self.nuovo) = (Some((c, Some(firma))), None);
            return;
        }
        // Il primo account: gli esempi non restano.
        if self.conto.is_none() {
            self.msgs.retain(|m| m.folder == BOZZE || m.folder == USCITA);
            (self.cartelle_fisse, self.cartelle, self.validita, self.totale, self.open) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), None);
            self.dimentica();
        }
        (self.conto, self.nuovo, self.salva_conto, self.dirty, self.folder, self.firma) = (Some(c), None, true, true, ARRIVO, firma);
        self.linea.stato = "Collegamento…".into();
    }

    /// Restano messaggi più vecchi da scaricare nella cartella?
    pub(crate) fn altri(&self) -> bool {
        // Non oltre 2000 per cartella: i più vecchi si trovano con la ricerca.
        self.pagine < 10 && self.totale.iter().any(|t| t.0 == self.folder && t.1 > PAGINA.saturating_mul(self.pagine as u32))
    }

    /// Una colonna sola: elenco e messaggio sono due pagine.
    pub fn narrow(&self) -> bool {
        Metrics::elenco(self.m.w) == 0
    }

    /// Larghezza delle cartelle a fianco e dell'elenco (0 = una cosa sola per volta).
    pub(crate) fn colonne(&self) -> (i32, i32) {
        let fw = self.posti().larghi(&self.m)[0];
        (fw, if self.narrow() { 0 } else { Metrics::elenco(self.m.w - fw).max(230) })
    }

    /// Le cartelle: a fianco, o sopra l'elenco sul foglio stretto; non sopra un messaggio a tutta pagina.
    pub(crate) fn posti(&self) -> Posti {
        self.posti.se(!self.narrow() || !self.page && self.compose.is_none() && self.nuovo.is_none())
    }

    pub fn unread(&self, f: u8) -> usize {
        self.msgs.iter().filter(|m| m.folder == f && m.flags & READ == 0).count()
    }

    /// Righe dell'elenco: messaggio, e se segue nella discussione di quello sopra. Discussioni
    /// dalla più recente; dentro, in ordine di arrivo. Cerca guarda chi, oggetto e testo.
    pub fn rows(&self) -> Vec<(usize, bool)> {
        let (filtri, needle) = filtri(self.find.as_deref().unwrap_or(""));
        let needle = needle.to_lowercase();
        let mut v: Vec<(u32, String, u32, usize)> = (0..self.msgs.len())
            .filter(|&i| {
                let m = &self.msgs[i];
                m.folder == self.folder && filtri.iter().all(|f| self.passa(m, f)) && (needle.is_empty() || [&m.from, &m.to, &m.subj, &m.body].iter().any(|s| s.to_lowercase().contains(&needle)) || self.trovati.0 == needle && self.trovati.1.contains(&(m.srv.0, m.uid)))
            })
            .map(|i| (0, thread(&self.msgs[i].subj).to_lowercase(), self.msgs[i].t, i))
            .collect();
        v.sort_by(|a, b| a.1.cmp(&b.1).then(a.2.cmp(&b.2)).then(a.3.cmp(&b.3)));
        // Ogni discussione prende l'ora del suo messaggio più recente.
        let mut k = v.len();
        while k > 0 {
            let fine = k;
            let ultimo = u32::MAX - v[fine - 1].2;
            while k > 0 && v[k - 1].1 == v[fine - 1].1 {
                k -= 1;
                v[k].0 = ultimo;
            }
        }
        v.sort();
        (0..v.len()).map(|k| (v[k].3, k > 0 && v[k - 1].1 == v[k].1)).collect()
    }

    /// Il messaggio risponde al filtro della ricerca?
    fn passa(&self, m: &Msg, f: &str) -> bool {
        match filtro(f) {
            ("da", v) => m.from.to_lowercase().contains(&v),
            ("a", v) => m.to.to_lowercase().contains(&v),
            ("non", v) if v == "letti" => m.flags & READ == 0,
            ("con", v) if v == "stella" => m.flags & STAR != 0,
            ("ultima", v) if v == "settimana" => self.now.saturating_sub(m.t) < 7 * 1440,
            _ => false,
        }
    }

    /// I filtri da proporre, con quanti messaggi lasciano: i tre di sempre, poi chi scrive di più (prima chi
    /// comincia come la parola che si sta scrivendo).
    pub fn filtri(&self) -> Vec<(u8, usize, String)> {
        let q = self.find.as_deref().unwrap_or("").to_lowercase();
        let ultima = q.rsplit(' ').next().unwrap_or("");
        let (gia, _) = filtri(self.find.as_deref().unwrap_or(""));
        let v: Vec<&Msg> = self.msgs.iter().filter(|m| m.folder == self.folder && gia.iter().all(|f| self.passa(m, f))).collect();
        let quanti = |f: &str| v.iter().filter(|m| self.passa(m, f)).count();
        let mut o: Vec<_> = [(S_POSTA, "non:letti"), (S_STELLA, "con:stella"), (S_OROLOGIO, "ultima:settimana")].iter().map(|&(s, f)| (s, quanti(f), f.into())).collect();
        let mut chi: Vec<(bool, usize, &str)> = Vec::new();
        for n in v.iter().map(|m| name(&m.from)) {
            match chi.iter_mut().find(|c| c.2 == n) {
                Some(c) => c.1 += 1,
                None => chi.push((ultima.is_empty() || !n.to_lowercase().split(' ').any(|p| p.starts_with(ultima)), 1, n)),
            }
        }
        chi.sort_by_key(|c| (c.0, usize::MAX - c.1));
        o.extend(chi.into_iter().take(6).map(|(_, k, n)| (S_PERSONA, k, format!("da:{n}"))));
        o
    }

    /// Salva in Download l'allegato `n` del messaggio aperto; i byte non si tengono, si riscaricano.
    pub fn salva_allegato(&mut self, n: usize) {
        if let Some(m) = self.open.map(|i| &self.msgs[i]).filter(|m| m.uid > 0) {
            (self.da_salvare, self.note) = (Some((m.srv.0, m.uid, n)), "Scarico l'allegato…");
            self.linea.corpo = None;
        }
    }

    fn copie(&mut self) {
        if let Some(c) = &mut self.compose {
            (c.copie, c.at) = (true, 3);
        }
    }

    /// Il file scelto entra nel messaggio che si sta scrivendo.
    pub fn allega(&mut self, nome: &str, dati: Vec<u8>) {
        // Un file dato da fuori («Apri con»): si comincia un messaggio.
        if self.compose.is_none() {
            self.key(K_CTRL | 'n' as u32);
        }
        let Some(c) = &mut self.compose else { return };
        if c.att.iter().map(|a| a.dati.len()).sum::<usize>() + dati.len() > MAX_ALLEGATI {
            self.note = "Allegati troppo grandi: al massimo 8 MB";
        } else {
            c.att.push(mime::Allegato { nome: nome.into(), tipo: String::new(), dati });
        }
    }

    /// Gli allegati in attesa di partire, da tenere in un file a parte.
    pub fn salva_uscite(&self) -> String {
        let mut s = String::new();
        for (mid, v) in &self.uscite {
            for a in v {
                s += &format!("{}\x1f{}\x1f{}\x1e", mid, a.nome.replace(['\x1e', '\x1f'], " "), mime::b64(&a.dati));
            }
        }
        s
    }

    pub fn carica_uscite(&mut self, s: &str) {
        for r in s.split('\x1e') {
            let mut f = r.split('\x1f');
            let (Some(mid), Some(nome), Some(b)) = (f.next(), f.next(), f.next()) else { continue };
            let a = mime::Allegato { nome: nome.into(), tipo: String::new(), dati: mime::unb64(b.as_bytes()) };
            match self.uscite.iter_mut().find(|u| u.0 == mid) {
                Some(u) => u.1.push(a),
                None => self.uscite.push((mid.into(), [a].into())),
            }
        }
    }

    /// Sceglie il messaggio e lo segna letto.
    fn pick(&mut self, i: usize) {
        self.dirty |= self.msgs[i].flags & READ == 0;
        (self.open, self.skip, self.ancora) = (Some(i), 0, Some(i));
        self.allegati.clear();
        (self.allegati_di, self.da_salvare, self.note) = ((0, 0), None, "");
        self.scelti.clear();
        self.msgs[i].flags |= READ;
    }

    /// Mette `i` nella scelta o lo toglie; `insieme`: con quello aperto, se è il primo.
    fn prende(&mut self, i: usize, insieme: bool) {
        if self.scelti.is_empty() && insieme {
            self.scelti.extend(self.open.filter(|&o| o != i));
        }
        match self.scelti.iter().position(|&k| k == i) {
            Some(k) => _ = self.scelti.remove(k),
            None => self.scelti.push(i),
        }
        self.ancora = Some(i);
    }

    /// Allunga la scelta fino a `i` (Maiusc): uno solo non è una scelta.
    fn fino(&mut self, i: usize) {
        let rows = self.rows();
        let k = |i: usize| rows.iter().position(|r| r.0 == i);
        if let (Some(a), Some(b)) = (self.ancora.or(self.open).and_then(k).or(Some(0)), k(i)) {
            self.scelti = rows[a.min(b)..=a.max(b)].iter().map(|r| r.0).collect();
            if a == b {
                self.scelti.clear();
            }
        }
    }

    /// I messaggi su cui lavorano i comandi: quelli scelti, o quello aperto.
    fn quali(&self) -> Vec<usize> {
        if self.scelti.is_empty() { self.open.into_iter().collect() } else { self.scelti.clone() }
    }

    /// Su o giù di `d` righe nell'elenco, tenendo in vista quella scelta; `allunga`: scelte tutte fin lì.
    fn step(&mut self, d: i32, allunga: bool) {
        let rows = self.rows();
        if rows.is_empty() {
            return;
        }
        let at = rows.iter().position(|r| Some(r.0) == self.open).map_or(if d > 0 { -1 } else { rows.len() as i32 }, |p| p as i32);
        let k = (at + d).clamp(0, rows.len() as i32 - 1) as usize;
        if allunga {
            self.open = Some(rows[k].0);
            self.fino(rows[k].0);
        } else {
            self.pick(rows[k].0);
        }
        self.top = self.top.clamp(k.saturating_sub(self.vis.max(1) - 1), k);
    }

    fn go_folder(&mut self, f: u8) {
        (self.folder, self.open, self.top, self.skip, self.find, self.finding, self.page) = (f, None, 0, 0, None, false, false);
        (self.pagine, self.nuovo) = (1, None);
        self.linea_rileggi(f);
        self.scelti.clear();
        self.posti.scelto();
    }

    /// Segno `bit` ai messaggi scelti: se ce l'hanno tutti lo toglie.
    fn flag(&mut self, bit: u8) {
        let v = self.quali();
        let tutti = v.iter().all(|&i| self.msgs[i].flags & bit != 0);
        for &i in &v {
            self.msgs[i].flags = self.msgs[i].flags & !bit | if tutti { 0 } else { bit };
        }
        self.dirty |= !v.is_empty();
    }

    fn dimentica(&mut self) {
        self.scelti.clear();
        self.undo.clear();
        self.fatto.clear();
    }

    /// Porta i messaggi `v` in `f`; Annulla li rimette dov'erano. Dal Cestino al Cestino è per sempre. Se
    /// c'era quello aperto si passa al seguente.
    fn sposta(&mut self, mut v: Vec<usize>, f: u8) {
        let Some(&primo) = v.first() else { return };
        let at = self.rows().iter().position(|r| r.0 == primo).unwrap_or(0);
        let aperto = self.open.is_some_and(|i| v.contains(&i));
        let tanti = v.len() > 1;
        if f == CESTINO && self.folder == CESTINO {
            v.sort();
            for i in v.into_iter().rev() {
                let m = &self.msgs[i];
                if m.uid > 0 {
                    self.via.push((m.srv.0, m.uid));
                }
                self.togli(i);
            }
            self.dimentica();
            (self.note, self.page) = ("Eliminato per sempre", self.page && !aperto);
        } else {
            self.undo = v.iter().map(|&i| (i, self.msgs[i].folder)).collect();
            v.iter().for_each(|&i| self.msgs[i].folder = f);
            self.scelti.clear();
            self.fatti = self.fatti.wrapping_add(1);
            self.fatto = match (f, tanti) {
                (CESTINO, false) => "Spostato nel Cestino",
                (CESTINO, _) => "Messaggi spostati nel Cestino",
                (ARCHIVIO, false) => "Messaggio archiviato",
                (ARCHIVIO, _) => "Messaggi archiviati",
                (_, false) => "Riportato in Arrivo",
                _ => "Messaggi riportati in Arrivo",
            }
            .into();
            if aperto {
                self.open = None;
                let rows = self.rows();
                match rows.get(at.min(rows.len().saturating_sub(1))).filter(|_| !tanti) {
                    Some(&(j, _)) => self.pick(j),
                    None => self.page = false,
                }
            }
        }
        self.dirty = true;
    }

    /// Dove manda «Archivia»: dall'Archivio e dal Cestino si torna in Arrivo.
    fn archivia(&self) -> u8 {
        if matches!(self.folder, ARCHIVIO | CESTINO) { ARRIVO } else { ARCHIVIO }
    }

    fn restore(&mut self) {
        let v = core::mem::take(&mut self.undo);
        let Some(&(i, f)) = v.first() else { return };
        v.iter().for_each(|&(i, f)| self.msgs[i].folder = f);
        self.go_folder(f);
        self.fatto.clear();
        (self.open, self.note, self.dirty) = (Some(i).filter(|_| v.len() == 1), "Rimesso dov'era", true);
    }

    /// Messaggio nuovo già indirizzato a `to`, col cursore sull'oggetto.
    pub fn write_to(&mut self, to: &str) {
        self.write(0);
        if let Some(c) = &mut self.compose {
            (c.f[0], c.at) = (to.into(), 1);
        }
    }

    /// Scrive: 0 nuovo, 1 risponde, 2 a tutti, 3 inoltra il messaggio scelto.
    fn write(&mut self, how: u8) {
        let mut c = Compose { how, punto: usize::MAX, ..Compose::default() };
        if how > 0 {
            let Some(m) = self.open.map(|i| self.msgs[i].clone()) else { return };
            let quote: String = m.body.lines().map(|l| format!(">{}{l}\n", if l.starts_with('>') { "" } else { " " })).collect();
            let [a, oggetto, testo] = if how == 3 {
                [String::new(), format!("Fwd: {}", thread(&m.subj)), format!("---- Messaggio inoltrato ----\nDa: {}\nA: {}\nOggetto: {}\n\n{}\n\n", m.from, m.to, m.subj, m.body)]
            } else {
                let first = if m.from == ME { m.to.clone() } else { m.from.clone() };
                let mut to = first.clone();
                if how == 2 {
                    for x in m.to.split(',').map(str::trim).filter(|x| !x.is_empty() && name(x) != ME && *x != first) {
                        to = format!("{to}, {x}");
                    }
                }
                // Si scrive sotto la citazione, come in KMail.
                [to, format!("Re: {}", thread(&m.subj)), format!("{}, {} ha scritto:\n{quote}\n", when(m.t, 0, true), name(&m.from))]
            };
            (c.f[0], c.f[1], c.f[2]) = (a, oggetto, testo);
            c.at = if how == 3 { 0 } else { 2 };
        }
        if !self.firma.is_empty() {
            let firma = format!("\n\n-- \n{}", self.firma);
            // Il cursore sta sopra la firma; inoltrando, la firma precede il messaggio di prima.
            if how == 3 {
                (c.f[2], c.punto) = (format!("{firma}\n\n{}", c.f[2]), 0);
            } else {
                c.punto = c.f[2].len();
                c.f[2] += &firma;
            }
        }
        (self.compose, self.finding) = (Some(c), false);
    }

    /// Bozza da riprendere (Invio su un messaggio delle Bozze).
    fn edit(&mut self, i: usize) {
        let m = &self.msgs[i];
        let att = self.uscite.iter().find(|u| !m.mid.is_empty() && u.0 == m.mid).map_or(Vec::new(), |u| u.1.clone());
        let copie = !m.cc.is_empty() || !m.ccn.is_empty();
        self.compose = Some(Compose { f: [m.to.clone(), m.subj.clone(), m.body.clone(), m.cc.clone(), m.ccn.clone()], copie, at: 2, draft: Some(i), how: 0, punto: usize::MAX, att });
    }

    /// Mette in uscita: serve un indirizzo con @.
    /// Chi può essere quello che si sta scrivendo in «A»: le persone dei messaggi, dalle più recenti.
    pub(crate) fn chi(&self) -> Vec<&str> {
        let Some(c) = self.compose.as_ref().filter(|c| indirizzi_in(c.at)) else { return Vec::new() };
        let (gia, q) = persone(&c.f[c.at]);
        let q = q.trim().to_lowercase();
        let mut m: Vec<&Msg> = self.msgs.iter().filter(|_| !q.is_empty() && !q.ends_with('>')).collect();
        m.sort_by_key(|m| u32::MAX - m.t);
        let mut v = Vec::new();
        for p in m.iter().flat_map(|m| [&m.from, &m.to]).flat_map(|s| s.split(',')).map(str::trim) {
            let l = p.to_lowercase();
            if p.contains('@') && l != q && !v.contains(&p) && !gia.contains(&p) && l.split([' ', '<', '@']).any(|w| w.starts_with(&q)) {
                v.push(p);
            }
        }
        v.truncate(6);
        v
    }

    /// Mette la persona `k` di `chi` al posto di quel che si era scritto.
    fn metti(&mut self, k: usize) {
        let Some(p) = self.chi().get(k).map(|p| String::from(*p)) else { return };
        if let Some(c) = &mut self.compose {
            let f = &mut c.f[c.at];
            let n = f.len() - persone(f).1.len();
            f.truncate(n);
            *f += &format!("{p}, ");
        }
    }

    fn send(&mut self) {
        let Some(c) = &mut self.compose else { return };
        if ![0, 3, 4].iter().any(|&k| c.f[k].contains('@')) {
            (c.at, self.note) = (0, "Manca l'indirizzo: scrivilo in A");
            return;
        }
        let c = self.compose.take().unwrap();
        self.put(c, USCITA);
        self.note = if self.conto.is_some() { "In uscita" } else { "In uscita: partirà quando ci sarà un account" };
    }

    /// Esc: quello che è scritto resta nelle Bozze.
    fn keep(&mut self) {
        let Some(c) = self.compose.take() else { return };
        // La sola firma non è un messaggio cominciato.
        let testo = c.f[2].trim();
        let vuoto = testo.is_empty() || !self.firma.is_empty() && testo.strip_prefix("--").is_some_and(|t| t.trim() == self.firma);
        if !vuoto || [0, 1, 3, 4].iter().any(|&k| !c.f[k].trim().is_empty()) || !c.att.is_empty() {
            self.put(c, BOZZE);
            self.note = "Tenuto nelle Bozze";
        }
    }

    fn put(&mut self, c: Compose, folder: u8) {
        let [to, subj, body, cc, ccn] = c.f;
        let netto = |s: String| String::from(s.trim_end_matches([',', ' ']));
        let (to, cc, ccn) = (netto(to), netto(cc), netto(ccn));
        let from = self.conto.as_ref().map_or(ME.into(), |c| c.indirizzo.clone());
        let mut m = Msg { folder, flags: READ, t: self.now, from, to, subj, body, cc, ccn, pronto: true, ..Msg::default() };
        // La bozza di prima non ha più i suoi allegati: quelli buoni sono questi.
        if let Some(d) = c.draft.and_then(|d| self.msgs.get(d)) {
            let prima = self.uscite.len();
            self.uscite.retain(|u| u.0 != d.mid);
            self.uscite_nuove |= prima != self.uscite.len();
        }
        if let Some(d) = c.draft.and_then(|d| self.msgs.get(d)) {
            m.mid = d.mid.clone();
        }
        if m.mid.is_empty() {
            m.mid = format!("<{}.{}.{}@haiku.local>", self.secondi, m.t, self.msgs.len());
        }
        if !c.att.is_empty() {
            m.att = c.att.iter().map(|a| (a.nome.clone(), a.dati.len() as u32)).collect();
            self.uscite.push((m.mid.clone(), c.att));
            self.uscite_nuove = true;
        }
        self.linea_ritenta();
        match c.draft.filter(|&d| d < self.msgs.len()) {
            Some(d) => self.msgs[d] = m,
            None => self.msgs.push(m),
        }
        self.dirty = true;
    }

    /// Invio nella ricerca: quel che non è ancora scaricato (o il testo mai aperto) lo cerca il server.
    fn cerca_sul_server(&mut self) {
        let parola = filtri(self.find.as_deref().unwrap_or("")).1.to_lowercase();
        if self.conto.is_some() && !parola.is_empty() {
            self.trovati = (parola.clone(), Vec::new());
            self.linea.cerca = Some((self.folder, parola));
            self.note = "Cerco anche sul server…";
        }
    }

    fn start_find(&mut self) {
        self.find.get_or_insert_with(String::new);
        (self.finding, self.page) = (true, false);
    }

    /// Invio: apre il messaggio (stretto) o la bozza.
    fn enter(&mut self) {
        match self.open {
            None => self.step(1, false),
            Some(i) if self.msgs[i].folder == BOZZE => self.edit(i),
            _ => self.page = self.narrow(),
        }
    }

    /// Indietro (Esc, ←): un foglio indietro sugli schermi stretti, se no chiude Cerca.
    fn back(&mut self) -> bool {
        if !self.scelti.is_empty() {
            self.scelti.clear();
        } else if self.narrow() && self.page {
            self.page = false;
        } else if self.find.is_some() {
            (self.find, self.finding) = (None, false);
        } else {
            return false;
        }
        true
    }

    /// La rotella sulla colonna `x`: scorre il messaggio o l'elenco.
    pub fn wheel(&mut self, d: i32, x: i32) {
        let (fw, ew) = self.colonne();
        if if self.narrow() { self.page } else { x > fw + ew } {
            self.skip = (self.skip as i32 - d * 2).max(0) as usize;
        } else {
            self.top = (self.top as i32 - d).clamp(0, self.rows().len().saturating_sub(1) as i32) as usize;
        }
    }

    /// Un clic coi suoi modificatori (`K_SHIFT`, `K_CTRL`); con `K_ALT` è una riga tirata di lato.
    fn click(&mut self, x: i32, y: i32, k: u32) {
        let Some(&(_, h)) = self.hits.iter().rev().find(|(r, _)| x >= r[0] && y >= r[1] && x < r[0] + r[2] && y < r[1] + r[3]) else {
            self.finding = false;
            return;
        };
        match h {
            Hit::Folder(f) => self.go_folder(f),
            Hit::Row(i) | Hit::Volto(i) if k & K_ALT != 0 => {
                let v = if self.scelti.contains(&i) { self.scelti.clone() } else { [i].into() };
                self.sposta(v, if k & K_CTRL != 0 { CESTINO } else { self.archivia() });
            }
            Hit::Row(i) | Hit::Volto(i) if k & K_SHIFT != 0 => self.fino(i),
            Hit::Row(i) if k & K_CTRL != 0 || self.m.dito && !self.scelti.is_empty() => self.prende(i, true),
            Hit::Volto(i) => self.prende(i, k & K_CTRL != 0),
            Hit::Row(i) => {
                self.pick(i);
                (self.finding, self.page) = (false, self.narrow());
            }
            Hit::Find => self.start_find(),
            Hit::Salva(n) => self.salva_allegato(n),
            Hit::Allega => self.scegli_file = self.compose.is_some(),
            Hit::Copie => self.copie(),
            Hit::Account(k) => self.cambio = self.conti.get(k).map(|c| (c.clone(), None)),
            Hit::Togli(n) => {
                if let Some(c) = self.compose.as_mut().filter(|c| n < c.att.len()) {
                    c.att.remove(n);
                }
            }
            Hit::Field(k) => {
                if let Some(c) = &mut self.compose {
                    c.at = k;
                }
            }
            Hit::Send => self.send(),
            Hit::Conto(k) => match &mut self.nuovo {
                Some(n) => n.1 = k,
                None => self.nuovo_conto(),
            },
            Hit::Accedi => self.accedi(),
            Hit::Microsoft => self.accedi_microsoft(),
            Hit::Altri => {
                self.pagine += 1;
                self.linea_rileggi(self.folder);
            }
        }
    }

    /// Un messaggio dalla scrivania o dal kernel: `None` se non lo usa, `Some(true)` se i
    /// messaggi sono cambiati (da salvare).
    pub fn key(&mut self, k: u32) -> Option<bool> {
        self.posti = self.posti();
        if self.posti.key(k, &self.m) {
            return Some(false);
        }
        let used = if k & K_SYS != 0 {
            if k & SYS_TESTO == SYS_TESTO {
                if let Some(c) = &mut self.compose {
                    scrivi(&mut c.f[2], &mut c.punto, k);
                }
            } else if k & SYS_CERCA != 0 {
                // La casella del titolo prende i tasti (bit 0) o li lascia.
                self.cerca = true;
                if k & 1 != 0 {
                    self.start_find();
                } else {
                    self.finding = false;
                    self.find = self.find.take().filter(|f| !f.is_empty());
                }
            } else if k & SYS_WHEEL != 0 {
                self.wheel(k as u8 as i8 as i32, (k >> 12 & 0xFFF) as i32);
            } else {
                self.m.misura(k);
            }
            true
        } else if k & K_MENU != 0 {
            return self.menu(k as u16);
        } else if k & K_CLICK != 0 {
            self.note = "";
            self.click((k >> 12 & 0xFFF) as i32, (k & 0xFFF) as i32, k);
            true
        } else {
            self.note = "";
            self.press(k)
        };
        used.then(|| core::mem::take(&mut self.dirty))
    }

    fn press(&mut self, k: u32) -> bool {
        let (ctrl, alt, shift) = (k & K_CTRL != 0, k & K_ALT != 0, k & K_SHIFT != 0);
        let b = k & !(K_CTRL | K_ALT | K_SHIFT);
        let ch = char::from_u32(b).filter(|c| b < K_UP && !c.is_control());
        if let Some((f, at)) = &mut self.nuovo {
            match (b, ch) {
                (27, _) => (self.nuovo, self.accesso) = (None, None),
                (9, _) => *at = (*at + if shift { 4 } else { 1 }) % 5,
                (13, _) => self.accedi(),
                (8, _) => _ = f[*at].pop(),
                (K_TUTTO | K_PAROLA, _) => f[*at].clear(),
                (_, Some(c)) if !ctrl && !alt => f[*at].push(c),
                _ => return false,
            }
            return true;
        }
        if let Some(c) = &mut self.compose {
            match (b, ch) {
                (13, _) if ctrl => self.send(),
                (_, Some('m')) if ctrl => self.scegli_file = true,
                (27, _) => self.keep(),
                (9, _) => c.at = vicino(c, shift),
                (13, _) if c.at != 2 => c.at = vicino(c, false),
                (_, Some('b')) if ctrl => (c.copie, c.at) = (true, 3),
                (13 | 8 | K_PAROLA | K_TUTTO, _) if c.at == 2 => _ = scrivi(&mut c.f[2], &mut c.punto, b),
                (_, Some(_)) if c.at == 2 && !ctrl && !alt => _ = scrivi(&mut c.f[2], &mut c.punto, b),
                (8 | K_PAROLA | K_TUTTO, _) => canc(&mut c.f[c.at], b),
                (_, Some(x)) if !ctrl && !alt => c.f[c.at].push(x),
                _ => return false,
            }
            return true;
        }
        if self.finding && !ctrl && !alt && !matches!(b, K_UP | K_DOWN | K_PGUP | K_PGDN) {
            let f = self.find.get_or_insert_with(String::new);
            match (b, ch) {
                (27, _) => (self.find, self.finding) = (None, false),
                (13, _) => {
                    self.cerca_sul_server();
                    // Ai risultati: il primo si apre.
                    self.finding = false;
                    if self.open.is_none() {
                        self.step(1, false);
                    }
                }
                (8 | K_PAROLA | K_TUTTO, _) => canc(f, b),
                (_, Some(x)) => f.push(x),
                _ => return false,
            }
            (self.top, self.open) = (0, self.open.filter(|i| self.rows().iter().any(|r| r.0 == *i)));
            return true;
        }
        let low = ch.map(|c| c.to_ascii_lowercase());
        match (b, low) {
            (_, Some('n')) if ctrl => self.write(0),
            (_, Some('f')) if ctrl => self.start_find(),
            (_, Some('z')) if ctrl => self.restore(),
            (_, Some('a')) if ctrl => self.scelti = self.rows().iter().map(|r| r.0).collect(),
            (_, Some(d @ '1'..='9')) if alt => {
                if let Some(&f) = self.in_fila().get((d as u8 - b'1') as usize) {
                    self.go_folder(f);
                }
            }
            _ if ctrl || alt => return false,
            (_, Some('r')) => self.write(1),
            (_, Some('a')) => self.write(2),
            (_, Some('f')) => self.write(3),
            (_, Some('s')) => self.flag(STAR),
            (_, Some('m')) => self.flag(READ),
            (_, Some('e')) => self.sposta(self.quali(), self.archivia()),
            (_, Some(' ')) => self.skip += 4,
            (K_DEL, _) => self.sposta(self.quali(), CESTINO),
            (13, _) => self.enter(),
            (27 | 8, _) => return self.back(),
            (K_UP, _) => self.step(-1, shift),
            (K_DOWN, _) => self.step(1, shift),
            (K_PGUP, _) => self.step(-(self.vis.max(1) as i32), shift),
            (K_PGDN, _) => self.step(self.vis.max(1) as i32, shift),
            (K_HOME, _) => self.step(-100_000, shift),
            (K_END, _) => self.step(100_000, shift),
            _ => return false,
        }
        true
    }

    /// Voci del ☰ e dei verbi (`declare`).
    pub fn menu(&mut self, id: u16) -> Option<bool> {
        match id {
            1..=4 => self.write(id as u8 - 1),
            5 => self.flag(READ),
            6 => self.flag(STAR),
            7 => self.sposta(self.quali(), CESTINO),
            8 => self.restore(),
            9 => self.sposta(self.quali(), self.archivia()),
            40..=299 => self.go_folder((id - 40) as u8),
            17 => self.nuovo_conto(),
            35 => self.altro_conto(),
            18 => self.accedi(),
            36 => self.accedi_microsoft(),
            19 => (self.nuovo, self.accesso) = (None, None),
            15 => self.scelti.clear(),
            16 => {
                let mut i = self.msgs.len();
                while i > 0 {
                    i -= 1;
                    let m = &self.msgs[i];
                    if m.folder == CESTINO {
                        if m.uid > 0 {
                            self.via.push((m.srv.0, m.uid));
                        }
                        self.togli(i);
                    }
                }
                self.dimentica();
                (self.open, self.dirty) = (None, true);
            }
            20 => self.start_find(),
            30 => self.send(),
            31 => self.keep(),
            32 => self.scegli_file = self.compose.is_some(),
            34 => self.copie(),
            33 => _ = self.back(),
            SUGG..=999 => self.metti((id - SUGG) as usize),
            _ => return None,
        }
        Some(core::mem::take(&mut self.dirty))
    }

    /// Riga in fondo: l'ultimo avviso, o i messaggi della cartella.
    pub fn status(&self) -> String {
        let n = self.msgs.iter().filter(|m| m.folder == self.folder).count();
        match (self.note, self.compose.is_some(), self.unread(self.folder)) {
            (s, _, _) if !s.is_empty() => s.into(),
            _ if !self.linea_stato().is_empty() => self.linea_stato().into(),
            (_, true, _) => "Ctrl+Invio mette in uscita, Esc tiene nelle Bozze".into(),
            _ if n == 1 => "1 messaggio".into(),
            (_, _, 0) => format!("{n} messaggi"),
            (_, _, u) => format!("{n} messaggi, {u} da leggere"),
        }
    }
}
