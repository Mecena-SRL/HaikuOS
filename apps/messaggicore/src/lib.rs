//! Cuore di Messaggi (docs/messaggi-sicuri.md, tavole in `design/screens/messaggi-sicuri/`): SMS e
//! Trama in un elenco solo, cartelle scelte dall'utente, conversazione con bolle regolabili (sei
//! stili), intestazione a riga sola che si allarga con un tocco (timer, numero di sicurezza, stile),
//! messaggi che spariscono, cerca mentre si scrive. Non spedisce nulla: i messaggi da mandare
//! vanno in `out` (li prende chi ospita il cuore: modem o Trama), quelli arrivati si danno con
//! `receive`. Disegno a comandi come `haiku-contatti`; no_std + alloc.
#![no_std]
extern crate alloc;

pub mod cifra;
pub mod draw;
pub mod relayc;
mod devices;
pub mod atti;
pub mod groups;
pub use haiku_trama as trama;

/// Gli intervalli ammessi per le finestre (minuti).
pub fn finestre_intervalli() -> &'static [u32] {
    &haiku_trama::finestre::INTERVALS
}

pub fn finestre_clamp(m: u32) -> u32 {
    haiku_trama::finestre::clamp(m)
}
#[cfg(test)]
mod tests;

use alloc::string::String;
use alloc::vec::Vec;
use alloc::{format, vec};
use haiku_testo::{canc, scrivi, K_PAROLA, K_TUTTO, SYS_TESTO};
pub use haiku_testo::{Metrics, K_ALT, K_CLICK, K_CTRL, K_DEL, K_DOWN, K_END, K_HOME, K_MENU, K_PGDN, K_PGUP, K_SHIFT, K_SYS, K_UP, SYS_CERCA, SYS_FONT, SYS_WHEEL};

/// Separatore dei campi di un messaggio di gruppo (dentro il testo cifrato).
mod profilo;
pub mod chiamata;
const GTAG: char = '\u{2}';
/// Separatore dei campi di un pezzo di allegato (`fid␃indice␃totale␃nome␃byte in esadecimale`).
const ATAG: char = '\u{3}';
/// Byte per pezzo (ogni pezzo è una busta: il relay ne tiene 16 KB) e tetto di un allegato.
const CHUNK: usize = 4096;

/// Il numero del messaggio di un allegato: quello del file, senza il gruppo.
fn att_id(fid: &str) -> u64 {
    u64::from_str_radix(fid.split('.').next().unwrap_or(""), 16).unwrap_or(0)
}
pub const MAX_ATT: usize = 512 * 1024;

/// Come viaggia una conversazione: cifrata con Trama o come SMS dell'operatore.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Chan {
    Trama,
    Sms,
}

/// I sei stili di bolla; `Intreccio` è il predefinito (tra WhatsApp e Telegram).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Intreccio,
    Classica,
    Gradiente,
    Carta,
    Linee,
    Contorno,
}
pub const KINDS: [(Kind, &str); 6] = [(Kind::Intreccio, "Intreccio"), (Kind::Classica, "Classica"), (Kind::Gradiente, "Gradiente"), (Kind::Carta, "Carta"), (Kind::Linee, "Linee"), (Kind::Contorno, "Contorno")];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TimePos {
    Inside,
    Below,
    Never,
}

/// Aspetto delle bolle: stile, angoli (0..=24), coda sull'ultima del blocco, dove sta l'ora.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Style {
    pub kind: Kind,
    pub radius: u8,
    pub tail: bool,
    pub time: TimePos,
}

impl Default for Style {
    fn default() -> Style {
        Style { kind: Kind::Classica, radius: 16, tail: true, time: TimePos::Inside }
    }
}

/// Tempi dei messaggi che spariscono, in minuti: spento, 1 ora, 1 giorno, 1 settimana.
pub const TIMERS: [u32; 4] = [0, 60, 1440, 10_080];

#[derive(Default)]
pub struct Msg {
    pub mine: bool,
    pub text: String,
    /// Minuti dal 1° gennaio 2000.
    pub t: u32,
    /// Letto: dall'altra parte (i miei), o da me e confermato (gli altri).
    pub seen: bool,
    /// Numero del messaggio su Trama (0 = senza: SMS, allegati), uguale per chi manda e chi riceve.
    pub id: u64,
    /// Risponde a questo numero.
    pub reply: u64,
    pub edited: bool,
    /// Reazioni: (di chi, vuoto = mia; quale).
    pub reacts: Vec<(String, String)>,
    /// Chi l'ha scritto (indirizzo; vuoto i miei).
    pub by: String,
    /// I miei: chi non ha ancora confermato la consegna, quando rimandare e quante volte.
    pub wait: Vec<String>,
    pub next: u32,
    pub tries: u8,
    /// Chiave dell'allegato (`att_key`), 0 se il messaggio è solo testo.
    pub att: u32,
}

pub struct Chat {
    pub id: u32,
    pub name: String,
    pub peer: String,
    pub chan: Chan,
    pub msgs: Vec<Msg>,
    pub unread: u32,
    pub pinned: bool,
    /// Cartella dell'utente (1 = la prima di `Messaggi::folders`), 0 nessuna.
    pub folder: u8,
    /// Stile solo per questa conversazione.
    pub style: Option<Style>,
    /// Messaggi che spariscono dopo questi minuti (0 = mai).
    pub timer: u32,
    pub verified: bool,
    /// Numero di sicurezza da leggere (lo dà Trama), vuoto per gli SMS.
    pub safety: String,
    /// Ultimo indirizzo di rete noto della persona (lo dà la rete; non lo cerca nessuno).
    pub endpoint: String,
    /// Ogni quanti minuti apre la finestra con questa persona (0 = quello di tutti) e quello che
    /// ha scelto lei (0 = non si sa: si conta 10).
    pub window: u32,
    pub peer_min: u32,
    /// Gruppo (`peer` = «g:…»): gli indirizzi degli altri membri; il messaggio parte a ciascuno.
    pub members: Vec<String>,
    /// 0 normale, 1 senza avvisi, 2 bloccata (quello che manda si butta).
    pub quiet: u8,
}

#[derive(Clone, Copy, PartialEq)]
enum Hit {
    Row(usize),
    Folder(usize),
    Head,
    Send,
    New,
    Requests,
    Accept,
    Refuse,
    /// Un comando della testata: la voce di menu.
    Voce(u16),
    Allega,
    Micro,
    Annulla,
    /// Invito Trama arrivato in un messaggio: l'indice del messaggio.
    Invito(usize),
    /// «Crea il gruppo» mentre si scelgono le persone.
    Gruppo,
    /// Un messaggio: si sceglie (o si lascia) per le azioni.
    Bolla(usize),
    /// Lascia la risposta o la modifica in corso.
    Lascia,
    Nothing,
}

pub struct Messaggi {
    pub chats: Vec<Chat>,
    pub folders: Vec<String>,
    pub style: Style,
    /// Sfondo vettoriale generato dal nome (cerchi e fasce molto tenui), acceso di default.
    pub sfondo: bool,
    /// Ogni quanti minuti si apre la finestra di Trama (1, 5, 10, 15, 30, 60), per tutti.
    pub sync_min: u32,
    /// Modo Fantasma: le buste al relay passano da tre nodi (nessuno vede chi scrive a chi).
    pub ghost: bool,
    /// Più dispositivi (devices.rs): i miei altri dispositivi, chi mi ha collegato (vuoto se sono io il principale),
    /// il mio certificato, i dispositivi di ciascun contatto (contatto, dispositivo) e un collegamento da accettare.
    pub devices: Vec<String>,
    pub main: String,
    pub cert: String,
    pub alts: Vec<(String, String)>,
    pub link_req: Option<(String, String)>,
    /// Gruppi grandi (groups.rs): i loro segreti e catene; buste di gruppo da mettere nelle cassette (cassetta, busta);
    pub big: Vec<groups::Big>,
    pub gout: Vec<([u8; 32], Vec<u8>)>,
    pub m: Metrics,
    /// Adesso, in minuti dal 1° gennaio 2000.
    pub now: u32,
    /// Conversazione scelta, e (schermi stretti) se è aperta al posto dell'elenco.
    pub sel: Option<u32>,
    pub page: bool,
    /// Intestazione allargata.
    pub head_open: bool,
    pub compose: String,
    /// Dove si scrive in `compose` (`haiku_testo::scrivi`).
    punto: usize,
    /// Si vuole allegare una foto: la scrivania apre Foto.
    pub foto: bool,
    pub find: String,
    pub finding: bool,
    /// «Nuovo gruppo»: le conversazioni scelte finora.
    pub picking: Option<Vec<u32>>,
    /// Conferme di lettura (le mandano solo se accese).
    pub receipts: bool,
    /// Il messaggio scelto (posto nella conversazione), e la risposta o la modifica in corso.
    pub picked: Option<usize>,
    pub replying: Option<u64>,
    pub editing: Option<u64>,
    /// Testo da inoltrare: va nel campo della prossima conversazione aperta.
    carry: Option<String>,
    /// Testo da mettere negli appunti (lo prende chi ospita).
    pub copy: Option<String>,
    /// Avvisi da dare: (di chi, assaggio); li prende chi ospita.
    pub news: Vec<(String, String)>,
    /// Cartella mostrata (0 = Tutti).
    pub folder: usize,
    /// Messaggi da spedire: (canale, a chi, testo).
    pub out: Vec<(Chan, String, String)>,
    pub note: String,
    /// L'ultima conversazione eliminata e il suo posto, finché si può annullare; e quante finora.
    tolta: Option<(usize, Chat)>,
    fatti: u8,
    /// Chiavi di Trama (None finché il kernel non dà il seme): senza, le chat Trama non spediscono.
    pub vault: Option<cifra::Cassaforte>,
    /// Chi non conosci e ti scrive con Trama: (indirizzo, testo). Il testo si legge dopo «Accetta».
    pub requests: Vec<(String, String)>,
    /// Il nome dell'utente del sistema, e quello scelto con `/profilo`.
    pub account: String,
    pub profile: Option<String>,
    /// Chiesto dall'utente: (ripristina?, frase).
    pub backup: Option<(bool, String)>,
    /// L'ora in secondi (la dà chi ospita il cuore), la chiamata viva, gli ordini per il
    /// Telefono e i messaggi di servizio che non aspettano la finestra.
    pub now_s: u64,
    pub call: Option<chiamata::Call>,
    pub voce: Vec<chiamata::Voce>,
    pub ring: Vec<(String, String)>,
    /// Nomi che gli altri dicono di sé (indirizzo, nome); e a chi ho già detto il mio.
    names: Vec<(String, String)>,
    told: Vec<String>,
    /// Allegati arrivati interi (nome, byte): li prende chi ospita il cuore (la scrivania li mette in Foto).
    pub inbox: Vec<(String, Vec<u8>)>,
    /// Vocale in registrazione: i secondi passati. Il microfono è di chi ospita il cuore, che poi chiama `attach`.
    pub voice: Option<u32>,
    /// Si è toccato «Invia» mentre si registrava.
    pub voice_done: bool,
    /// Vocale toccato: la sua chiave (`att_key`), da far sentire (o fermare).
    pub play: Option<u32>,
    /// Password (docs/password.md): voci arrivate da un mio dispositivo da fondere, e la richiesta di
    /// mandare tutte le mie (un dispositivo si è appena collegato).
    pub vault_in: Vec<Vec<u8>>,
    /// Cassetti condivisi di Password arrivati da un contatto: (indirizzo della persona, voci).
    pub shared_in: Vec<(String, Vec<u8>)>,
    pub vault_want: bool,
    /// Miniature che la scrivania ha (chiavi): solo per queste la bolla riserva il posto, e disegna in `slots`
    /// (chiave, x, y, larghezza, altezza) dove la scrivania deve mettere l'immagine.
    pub have: Vec<u32>,
    pub slots: Vec<(u32, [i32; 4])>,
    /// Allegati a metà: (persona, id, nome, pezzi).
    parts: Vec<(String, String, String, Vec<Option<Vec<u8>>>)>,
    /// Pezzi degli allegati spediti, per il rinvio finché l'altro non conferma.
    att_out: Vec<(u64, Vec<String>)>,
    /// Mostra la prima richiesta al posto della conversazione.
    pub req_open: bool,
    pub rows: Vec<usize>,
    next: u32,
    top: usize,
    /// Messaggi scorsi all'indietro nella conversazione.
    back_n: usize,
    hits: Vec<([i32; 4], Hit)>,
}

impl Default for Messaggi {
    fn default() -> Self {
        Self::new()
    }
}

/// Intervallo successivo fra quelli ammessi (1, 5, 10, 15, 30, 60, poi di nuovo 1).
pub fn next_interval(m: u32) -> u32 {
    let i = haiku_trama::finestre::INTERVALS;
    i[(i.iter().position(|&x| x == haiku_trama::finestre::clamp(m)).unwrap_or(0) + 1) % i.len()]
}

pub fn fold(s: &str) -> String {
    s.chars().flat_map(char::to_lowercase).map(|c| match c { 'à' => 'a', 'è' | 'é' => 'e', 'ì' => 'i', 'ò' => 'o', 'ù' => 'u', c => c }).collect()
}

/// «23:18», «ieri», «3 g».
pub fn when(now: u32, t: u32) -> String {
    match (now / 1440).saturating_sub(t / 1440) {
        0 => format!("{:02}:{:02}", t % 1440 / 60, t % 60),
        1 => "ieri".into(),
        _ => {
            // Data breve: i minuti contano dal 1/1/2000 (algoritmo dei giorni civili).
            let z = (t / 1440) as i64 + 10957 + 719468;
            let doe = z.rem_euclid(146097);
            let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
            let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
            let mp = (5 * doy + 2) / 153;
            let (day, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
            format!("{day} {}", ["gen", "feb", "mar", "apr", "mag", "giu", "lug", "ago", "set", "ott", "nov", "dic"][m as usize - 1])
        }
    }
}

/// «1 ora», «1 giorno», «1 settimana», «mai».
pub fn timer_text(m: u32) -> &'static str {
    match m {
        0 => "mai",
        60 => "1 ora",
        1440 => "1 giorno",
        _ => "1 settimana",
    }
}

impl Messaggi {
    pub fn new() -> Messaggi {
        Messaggi {
            chats: Vec::new(),
            folders: Vec::new(),
            style: Style::default(),
            sfondo: false,
            sync_min: 10,
            ghost: false,
            devices: Vec::new(),
            main: String::new(),
            cert: String::new(),
            alts: Vec::new(),
            vault_in: Vec::new(),
            shared_in: Vec::new(),
            vault_want: false,
            link_req: None,
            big: Vec::new(),
            gout: Vec::new(),
            m: Metrics::default(),
            now: 0,
            sel: None,
            page: false,
            head_open: false,
            compose: String::new(),
            punto: 0,
            foto: false,
            picking: None,
            receipts: true,
            account: String::new(),
            profile: None,
            backup: None,
            now_s: 0,
            call: None,
            voce: Vec::new(),
            ring: Vec::new(),
            names: Vec::new(),
            told: Vec::new(),
            picked: None,
            replying: None,
            editing: None,
            carry: None,
            copy: None,
            news: Vec::new(),
            find: String::new(),
            finding: false,
            folder: 0,
            out: Vec::new(),
            note: String::new(),
            tolta: None,
            fatti: 0,
            vault: None,
            requests: Vec::new(),
            inbox: Vec::new(),
            voice: None,
            voice_done: false,
            play: None,
            have: Vec::new(),
            slots: Vec::new(),
            parts: Vec::new(),
            att_out: Vec::new(),
            req_open: false,
            rows: Vec::new(),
            next: 1,
            top: 0,
            back_n: 0,
            hits: Vec::new(),
        }
    }

    pub fn narrow(&self) -> bool {
        Metrics::elenco(self.m.w) == 0
    }

    pub fn chat(&self, id: u32) -> Option<&Chat> {
        self.chats.iter().find(|c| c.id == id)
    }
    fn chat_mut(&mut self, id: u32) -> Option<&mut Chat> {
        self.chats.iter_mut().find(|c| c.id == id)
    }
    pub fn cur(&self) -> Option<&Chat> {
        self.sel.and_then(|i| self.chat(i))
    }
    /// Stile in uso nella conversazione: il suo, o quello di tutti.
    pub fn style_of(&self, c: &Chat) -> Style {
        c.style.unwrap_or(self.style)
    }

    /// Apre (o crea, come SMS) la conversazione con `peer`: Contatti manda qui «Messaggio».
    pub fn go(&mut self, peer: &str) {
        let id = match self.chats.iter().find(|c| c.peer == peer) {
            Some(c) => c.id,
            None => self.add(Chan::Sms, peer, peer),
        };
        self.open(id);
    }

    pub fn add(&mut self, chan: Chan, name: &str, peer: &str) -> u32 {
        let id = self.next;
        self.next += 1;
        self.chats.push(Chat { id, name: name.into(), peer: peer.into(), chan, msgs: Vec::new(), unread: 0, pinned: false, folder: 0, style: None, timer: 0, verified: false, safety: String::new(), endpoint: String::new(), window: 0, peer_min: 0, members: Vec::new(), quiet: 0 });
        self.refresh();
        id
    }

    fn open(&mut self, id: u32) {
        (self.sel, self.page, self.back_n, self.head_open) = (Some(id), true, 0, false);
        if let Some(c) = self.chat_mut(id) {
            c.unread = 0;
        }
        self.finding = false;
        self.voice = None;
        (self.picked, self.replying, self.editing) = (None, None, None);
        if let Some(t) = self.carry.take() {
            (self.compose, self.punto) = (t, usize::MAX);
        }
        self.mark_read();
    }

    /// Un messaggio arrivato; crea la conversazione se non c'è (come `chan`).
    pub fn receive(&mut self, chan: Chan, peer: &str, name: &str, text: &str) {
        if self.blocked(peer) {
            return;
        }
        let id = match self.chats.iter().find(|c| c.peer == peer && c.chan == chan) {
            Some(c) => c.id,
            None => self.add(chan, name, peer),
        };
        let (now, open) = (self.now, self.sel == Some(id) && self.page);
        if let Some(c) = self.chat_mut(id) {
            c.msgs.push(Msg { mine: false, text: text.into(), t: now, seen: false, att: 0, ..Msg::default() });
            c.unread += !open as u32;
            if !open && c.quiet == 0 {
                let preview = if invite_in(text).is_some() { "Invito a scrivere cifrato".into() } else { plain(text) };
                let name = c.name.clone();
                self.news.push((name, preview));
            }
        }
        self.refresh();
    }

    /// Spedisce il testo scritto nella conversazione aperta.
    pub fn send(&mut self) {
        if let Some(d) = self.compose.trim().strip_prefix("/scollega ") {
            let d = d.trim().to_string_();
            self.unlink_device(&d);
            self.compose.clear();
            return;
        }
        if let Some(w) = self.compose.trim().strip_prefix("/togli ") {
            let w = w.trim().to_string_();
            if let Some(id) = self.sel {
                if !self.remove_member(id, &w) {
                    self.note = "Nessun membro così in questo gruppo".into();
                }
            }
            self.compose.clear();
            return;
        }
        if let Some(inv) = self.compose.trim().strip_prefix("/collega ") {
            let inv = inv.trim().to_string_();
            self.note = if self.link_device(&inv) { "Dispositivo collegato: accettalo sul nuovo".into() } else { "Invito non valido".into() };
            self.compose.clear();
            return;
        }
        if let Some(n) = self.compose.trim().strip_prefix("/nome ") {
            let n = n.trim().to_string_();
            self.rename(&n);
            self.compose.clear();
            return;
        }
        let typed = self.compose.trim();
        if let Some((restore, p)) = typed.strip_prefix("/copia ").map(|p| (false, p)).or_else(|| typed.strip_prefix("/ripristina ").map(|p| (true, p))) {
            if p.trim().chars().count() < 8 {
                self.note = "La frase della copia: almeno 8 caratteri".into();
            } else {
                self.backup = Some((restore, p.trim().into()));
                self.compose.clear();
            }
            return;
        }
        if let Some(n) = self.compose.trim().strip_prefix("/profilo ") {
            let n = n.trim().to_string_();
            self.set_profile(&n);
            self.compose.clear();
            return;
        }
        let (text, now) = (card_from_command(self.compose.trim()), self.now);
        let Some(id) = self.sel else { return };
        if text.is_empty() {
            return;
        }
        if let Some(m) = self.editing.take() {
            self.send_edit(m, &text);
            self.compose.clear();
            return;
        }
        let Some(c) = self.chat(id) else { return };
        let (chan, peer) = (c.chan, c.peer.clone());
        if peer.strip_prefix("g:").is_some_and(|g| self.big.iter().any(|b| b.id == g)) {
            if self.send_big(id, &text) {
                self.compose.clear();
                self.back_n = 0;
                self.refresh();
            } else {
                self.note = "Gruppo: mancano ancora le chiavi, riprova tra poco".into();
            }
            return;
        }
        if c.quiet == 2 {
            self.note = "È bloccata: sbloccala per scrivere".into();
            return;
        }
        let group = c.peer.strip_prefix("g:").map(|g| (g.to_string_(), c.name.clone(), c.members.clone()));
        let (mid, reply) = if chan == Chan::Trama { (self.new_msg_id(), self.replying.take().unwrap_or(0)) } else { (0, 0) };
        let framed = atti::frame(mid, reply, &text);
        // Trama: il testo parte cifrato; senza chiavi o senza la prechiave dell'altro non parte.
        let mut wires = Vec::new();
        let mut wait = Vec::new();
        match (chan, group) {
            (Chan::Sms, _) => wires.push((peer.clone(), plain(&text))),
            (Chan::Trama, None) => {
                wires.extend(self.vault.as_mut().and_then(|v| v.seal(&peer, &framed)).map(|w| (peer.clone(), w)));
                wait.push(peer.clone());
            }
            (Chan::Trama, Some((g, name, members))) => {
                // Gruppo: lo stesso messaggio a ciascuno, ognuno col suo canale cifrato.
                let me = self.vault.as_ref().map(|v| v.address()).unwrap_or_default();
                let body = atti::group_head(&g, &name, me, &members) + &framed;
                for m in &members {
                    wires.extend(self.vault.as_mut().and_then(|v| v.seal(m, &body)).map(|w| (m.clone(), w)));
                }
                if wires.len() != members.len() {
                    wires.clear();
                }
                wait = members;
            }
        }
        if wires.is_empty() {
            self.note = "Trama: mancano le chiavi di qualcuno, messaggio non spedito".into();
            return;
        }
        if chan == Chan::Trama && !peer.starts_with("g:") {
            wires.extend(self.fan(&peer, &framed));
        }
        if let Some(c) = self.chat_mut(id) {
            c.msgs.push(Msg { mine: true, text, t: now, id: mid, reply, wait, next: now + 1, ..Msg::default() });
        }
        let told: Vec<String> = wires.iter().map(|w| w.0.clone()).filter(|_| chan == Chan::Trama).collect();
        // Il nome parte prima del messaggio.
        for to in told {
            self.tell_name(&to);
        }
        for (to, w) in wires {
            self.out.push((chan, to, w));
        }
        self.safety_of(id);
        self.compose.clear();
        self.back_n = 0;
        self.refresh();
    }

    /// Mette nella chat il numero di sicurezza, se c'è una sessione con quella persona.
    fn safety_of(&mut self, id: u32) {
        let n = self.chat(id).and_then(|c| self.vault.as_ref()?.safety(&c.peer));
        if let (Some(n), Some(c)) = (n, self.chat_mut(id)) {
            c.safety = n;
        }
    }

    /// Un messaggio Trama arrivato dalla rete (esadecimale): si apre e finisce nella chat di chi
    /// l'ha scritto. Vero se era valido.
    pub fn receive_wire(&mut self, wire: &str) -> bool {
        // Busta di cassetta di gruppo (comincia con 16): si apre con la catena di chi scrive.
        if wire.starts_with("10") || wire.starts_with("11") {
            return cifra::unhex(wire).is_some_and(|b| self.receive_group_blob(&b));
        }
        let Some((addr, text)) = self.vault.as_mut().and_then(|v| v.open(wire)) else { return false };
        if let Some(rest) = text.strip_prefix(groups::KTAG) {
            return self.big_control(&addr, rest);
        }
        if let Some(rest) = text.strip_prefix(devices::DTAG) {
            return self.control(&addr, rest);
        }
        // Un dispositivo di una persona che conosco: è come se scrivesse lei.
        let addr = self.alts.iter().find(|a| a.1 == addr).map_or(addr, |a| a.0.clone());
        // Di una persona bloccata non entra niente, e non riceve conferme.
        if self.blocked(&addr) {
            return true;
        }
        if let Some(rest) = text.strip_prefix("\u{7}v\u{8}") {
            self.call_wire(&addr, rest, self.now_s);
            return true;
        }
        if let Some(n) = text.strip_prefix(profilo::NTAG) {
            self.learn_name(&addr, n);
            return true;
        }
        if let Some(rest) = text.strip_prefix(ATAG) {
            // Un allegato conta solo da chi è già nell'elenco (niente spam dagli sconosciuti).
            let name = self.chats.iter().find(|c| c.peer == addr).map(|c| c.name.clone()).or_else(|| self.fellow(&addr));
            return name.is_some_and(|n| self.receive_att(&addr, &n, rest));
        }
        if let Some(rest) = text.strip_prefix(atti::MTAG).filter(|r| !r.starts_with('m')) {
            return self.event(&addr, rest);
        }
        let known = self.chats.iter().find(|c| c.peer == addr).map(|c| c.name.clone());
        // Chi è con me in un gruppo non è uno sconosciuto, per quello che scrive lì.
        let Some(name) = known.or_else(|| self.fellow(&addr).filter(|_| text.starts_with(GTAG))) else {
            // Sconosciuto: una richiesta, non una conversazione (niente spam, scegli tu).
            if !self.requests.iter().any(|r| r.0 == addr) {
                self.requests.push((addr, text));
                self.news.push(("Messaggi".into(), "Qualcuno vuole scriverti con Trama".into()));
            }
            return true;
        };
        if let Some(rest) = text.strip_prefix(GTAG) {
            return self.receive_group(&addr, &name, rest);
        }
        self.arrive(&addr, &name, &addr, "", &text);
        if let Some(id) = self.chats.iter().find(|c| c.peer == addr).map(|c| c.id) {
            self.safety_of(id);
        }
        true
    }

    fn blocked(&self, peer: &str) -> bool {
        self.chats.iter().any(|c| c.peer == peer && c.quiet == 2)
    }

    /// Il nome di chi sta con me in un gruppo anche se non ci scriviamo a tu per tu.
    fn fellow(&self, addr: &str) -> Option<String> {
        self.chats.iter().any(|c| c.members.iter().any(|m| m == addr)).then(|| self.name_of(addr))
    }

    /// Spedisce un file nella conversazione aperta (solo Trama, da persona a persona): parte a pezzi,
    /// ognuno cifrato; nella chat resta una riga col nome. Falso (e una nota) se non si può.
    pub fn attach(&mut self, name: &str, data: &[u8]) -> bool {
        let Some(c) = self.sel.and_then(|id| self.chat(id)) else { return false };
        let (id, peer, chan) = (c.id, c.peer.clone(), c.chan);
        // In un gruppo il file va a ciascun membro (lo ricevono nella chat con te).
        let to: Vec<String> = if c.members.is_empty() { vec![peer.clone()] } else { c.members.clone() };
        let why = if chan != Chan::Trama {
            "Gli SMS non portano allegati: usa Trama"
        } else if data.is_empty() || data.len() > MAX_ATT {
            "Allegato troppo grande (al massimo 512 KB)"
        } else {
            ""
        };
        if !why.is_empty() {
            self.note = why.into();
            return false;
        }
        let Some(fid) = self.vault.as_mut().map(|v| v.random_id()) else {
            self.note = "Trama non è accesa".into();
            return false;
        };
        // In un gruppo il numero del file porta anche quale gruppo, così arriva in quella chat.
        let fid = match peer.strip_prefix("g:") {
            Some(g) => format!("{fid}.{g}"),
            None => fid,
        };
        let total = data.len().div_ceil(CHUNK);
        let mid = att_id(&fid);
        let (mut wires, mut bodies) = (Vec::new(), Vec::new());
        for (i, part) in data.chunks(CHUNK).enumerate() {
            let body = format!("{ATAG}{fid}{ATAG}{i}{ATAG}{total}{ATAG}{}{ATAG}{}", name.replace(ATAG, " "), cifra::hex(part));
            let sealed: Option<Vec<(String, String)>> = to.iter().map(|t| self.vault.as_mut().and_then(|v| v.seal(t, &body)).map(|w| (t.clone(), w))).collect();
            match sealed {
                Some(w) => (wires.extend(w), bodies.push(body)).1,
                None => {
                    self.note = "Trama: mancano le chiavi, allegato non spedito".into();
                    return false;
                }
            }
        }
        let (label, now, key) = (att_label(name, data.len()), self.now, att_key(name, data.len()));
        if let Some(c) = self.chat_mut(id) {
            // Il primo rinvio aspetta: l'altro ritira le buste un po' alla volta.
            c.msgs.push(Msg { mine: true, text: label, t: now, att: key, id: mid, wait: to.clone(), next: now + 5 + total as u32 / 8, tries: 1, ..Msg::default() });
        }
        // In memoria per il rinvio (le ultime 4); dopo un riavvio resta «…».
        if self.att_out.len() >= 4 {
            self.att_out.remove(0);
        }
        self.att_out.push((mid, bodies));
        for (t, w) in wires {
            self.out.push((chan, t, w));
        }
        self.refresh();
        true
    }

    /// Un pezzo di allegato (`fid␃indice␃totale␃nome␃byte`): quando ci sono tutti, il file va in `inbox`
    /// e nella chat compare la riga col nome.
    fn receive_att(&mut self, from: &str, from_name: &str, rest: &str) -> bool {
        let mut p = rest.splitn(5, ATAG);
        let (Some(fid), Some(i), Some(total), Some(name), Some(hex)) = (p.next().filter(|x| !x.is_empty() && x.len() <= 40), p.next().and_then(|x| x.parse::<usize>().ok()), p.next().and_then(|x| x.parse::<usize>().ok()), p.next(), p.next().and_then(cifra::unhex)) else { return false };
        if total == 0 || i >= total || total > MAX_ATT / CHUNK + 1 {
            return false;
        }
        let k = match self.parts.iter().position(|q| q.0 == from && q.1 == fid) {
            Some(k) => k,
            None => {
                if self.parts.len() >= 8 {
                    self.parts.remove(0);
                }
                self.parts.push((from.into(), fid.into(), name.into(), vec![None; total]));
                self.parts.len() - 1
            }
        };
        if self.parts[k].3.len() != total {
            return false;
        }
        self.parts[k].3[i] = Some(hex);
        if self.parts[k].3.iter().any(|x| x.is_none()) {
            return true;
        }
        let (_, fid, name, chunks) = self.parts.remove(k);
        let data: Vec<u8> = chunks.into_iter().flatten().flatten().collect();
        let mid = att_id(&fid);
        let label = att_label(&name, data.len());
        // Nel gruppo se chi manda ne fa parte, se no nella chat con lui.
        let group = fid.split_once('.').and_then(|(_, g)| self.chats.iter().find(|c| c.peer.strip_prefix("g:") == Some(g) && c.members.iter().any(|m| m == from)));
        let (to, title, label) = match group {
            Some(c) => (c.peer.clone(), c.name.clone(), format!("{from_name}: {label}")),
            None => (from.into(), String::from(from_name), label),
        };
        // Un rinvio di un file già arrivato si conferma soltanto.
        if !self.chats.iter().any(|c| c.peer == to && c.msgs.iter().any(|m| !m.mine && m.id == mid)) {
            self.receive(Chan::Trama, &to, &title, &label);
            if let Some(m) = self.chats.iter_mut().find(|c| c.peer == to).and_then(|c| c.msgs.last_mut()) {
                (m.att, m.id, m.by) = (att_key(&name, data.len()), mid, from.into());
            }
            self.inbox.push((name, data));
        }
        self.event_to(from, 'd', mid, "");
        if self.page && self.cur().is_some_and(|c| c.peer == to) {
            self.mark_read();
        }
        true
    }

    /// Messaggio di gruppo (`G<id>␂nome␂membri␂testo`) da una persona già accettata.
    fn receive_group(&mut self, from: &str, from_name: &str, rest: &str) -> bool {
        let mut p = rest.splitn(4, GTAG);
        let (Some(g), Some(name), Some(members), Some(body)) = (p.next().and_then(|g| g.strip_prefix('G')), p.next(), p.next(), p.next()) else { return false };
        let me = self.vault.as_ref().map(|v| v.address()).unwrap_or_default();
        let peer = alloc::format!("g:{g}");
        let others: Vec<String> = members.split(',').filter(|m| !m.is_empty() && *m != me).map(String::from).collect();
        // Nome e membri seguono quello che scrive chi è nel gruppo (o chi lo crea).
        let id = match self.chats.iter().find(|c| c.peer == peer) {
            Some(c) if !c.members.iter().any(|m| m == from) => return false,
            Some(c) => c.id,
            None => self.add(Chan::Trama, name, &peer),
        };
        if let Some(c) = self.chat_mut(id) {
            (c.name, c.members) = (name.into(), others);
        }
        self.arrive(&peer, name, from, &format!("{from_name}: "), body);
        true
    }

    /// Crea un gruppo con queste persone (le loro chat Trama, già accettate). Torna la chat.
    pub fn new_group(&mut self, name: &str, members: &[&str]) -> Option<u32> {
        // Dai 8 membri in su: chiavi del mittente e cassetta di gruppo (un messaggio solo, non uno a testa).
        if members.len() >= groups::BIG_FROM {
            return self.new_big_group(name, members);
        }
        let id = self.vault.as_mut()?.random_id();
        let known = members.iter().all(|m| self.chats.iter().any(|c| c.peer == *m && c.chan == Chan::Trama));
        if members.is_empty() || !known {
            return None;
        }
        let c = self.add(Chan::Trama, name, &alloc::format!("g:{id}"));
        self.chat_mut(c)?.members = members.iter().map(|m| String::from(*m)).collect();
        // Ognuno riceve le prechiavi degli altri, così può scrivere anche a chi non conosce.
        for m in members {
            let keys: Vec<String> = members.iter().filter(|o| *o != m).filter_map(|o| self.vault.as_ref()?.invite_of(o)).collect();
            if !keys.is_empty() {
                self.wire_to(m, &format!("{}B{}", groups::KTAG, keys.join(" ")));
            }
        }
        self.open(c);
        Some(c)
    }

    /// «/nome …»: cambia il nome della conversazione (in un gruppo lo vedono tutti al prossimo messaggio).
    fn rename(&mut self, name: &str) {
        let Some(id) = self.sel else { return };
        if let Some(c) = self.chat_mut(id).filter(|_| !name.is_empty()) {
            c.name = name.into();
        }
        self.refresh();
    }

    /// Crea il gruppo con le persone scelte; si chiama come loro finché non lo si rinomina.
    fn pick_done(&mut self) {
        let ids = self.picking.take().unwrap_or_default();
        let (names, peers): (Vec<String>, Vec<String>) = ids.iter().filter_map(|&i| self.chat(i)).map(|c| (c.name.clone(), c.peer.clone())).unzip();
        let refs: Vec<&str> = peers.iter().map(String::as_str).collect();
        if peers.len() < 2 {
            self.note = "Per un gruppo servono almeno due persone".into();
        } else if self.new_group(&format!("Gruppo di {}", peers.len() + 1), &refs).is_none() {
            self.note = "Gruppo non creato: servono conversazioni Trama".into();
        }
    }

    /// Lascia un gruppo piccolo: gli altri ricevono l'elenco senza di me, e la conversazione se ne va.
    fn leave(&mut self) {
        let Some(c) = self.cur().filter(|c| !c.members.is_empty()) else { return };
        let (id, g, name, members) = (c.id, c.peer[2..].to_string_(), c.name.clone(), c.members.clone());
        let body = format!("{GTAG}G{g}{GTAG}{name}{GTAG}{}{GTAG}ha lasciato il gruppo", members.join(","));
        for m in members {
            if let Some(w) = self.vault.as_mut().and_then(|v| v.seal(&m, &body)) {
                self.out.push((Chan::Trama, m, w));
            }
        }
        self.togli(id);
        self.tolta = None;
    }

    /// Un invito `trama:…` scritto, incollato o arrivato: apre la conversazione cifrata.
    fn join(&mut self, code: &str, name: &str) {
        let name = if name.is_empty() { "Persona nuova" } else { name };
        if !self.accept_invite(code, name) {
            self.note = if self.vault.is_none() { "Trama non è accesa".into() } else { "Invito non valido".into() };
        } else if name == "Persona nuova" {
            self.note = "Scrivi /nome e il suo nome per riconoscerla".into();
        }
    }

    /// Accetta la prima richiesta: nasce la chat Trama con quel che aveva scritto.
    pub fn accept(&mut self) {
        if self.requests.is_empty() {
            return;
        }
        let (addr, text) = self.requests.remove(0);
        let name = self.name_of(&addr);
        if let Some(rest) = text.strip_prefix(GTAG) {
            self.add(Chan::Trama, &name, &addr);
            self.receive_group(&addr, &name, rest);
        } else {
            self.add(Chan::Trama, &name, &addr);
            self.arrive(&addr, &name, &addr, "", &text);
        }
        if let Some(id) = self.chats.iter().find(|c| c.peer == addr).map(|c| c.id) {
            self.safety_of(id);
            self.open(id);
            self.tell_name(&addr);
        }
        self.req_open = !self.requests.is_empty();
    }

    /// Rifiuta la prima richiesta: sparisce, e resta tutto com'era (anche gli SMS).
    pub fn refuse(&mut self) {
        if self.requests.is_empty() {
            return;
        }
        let (addr, _) = self.requests.remove(0);
        if let Some(v) = self.vault.as_mut() {
            v.forget(&addr);
        }
        self.req_open = !self.requests.is_empty();
    }

    /// Un invito `trama:…` letto: da qui si può scrivere alla persona (chat Trama nuova).
    pub fn accept_invite(&mut self, code: &str, name: &str) -> bool {
        let Some(addr) = self.vault.as_mut().and_then(|v| v.accept_invite(code)) else { return false };
        let found = self.chats.iter().find(|c| c.peer == addr).map(|c| c.id);
        let id = match found {
            Some(i) => i,
            None => self.add(Chan::Trama, name, &addr),
        };
        // Gli do anche la mia prechiave: in un gruppo la passa a chi non mi conosce.
        if let Some(mine) = self.invite() {
            self.wire_to(&addr, &alloc::format!("{}B{mine}", groups::KTAG));
        }
        self.open(id);
        true
    }

    /// Tunnel diretto (dentro una finestra): primo datagramma da mandare alla persona della chat `peer`.
    pub fn link_hello(&mut self, peer: &str, unix_s: u64) -> Option<Vec<u8>> {
        self.vault.as_mut()?.link_hello(peer, unix_s)
    }

    /// Le buste in `out` per `peer` che passano dal tunnel invece che dal relay: datagrammi pronti.
    pub fn link_send(&mut self, peer: &str, now_ms: u64, sealed_hex: &str) -> Vec<Vec<u8>> {
        self.vault.as_mut().and_then(|v| v.link_send(peer, now_ms, sealed_hex)).unwrap_or_default()
    }

    /// Un datagramma del tunnel (da chiunque): apre le buste arrivate e dà i datagrammi da rimandare.
    pub fn link_in(&mut self, now_ms: u64, dg: &[u8]) -> Vec<Vec<u8>> {
        self.link_in_from(now_ms, dg).map(|x| x.1).unwrap_or_default()
    }

    /// Come `link_in`, e dice anche di chi era (indirizzo della persona).
    pub fn link_in_from(&mut self, now_ms: u64, dg: &[u8]) -> Option<(String, Vec<Vec<u8>>)> {
        let (peer, sends, blobs) = self.vault.as_mut().and_then(|v| v.link_in_any(now_ms, dg))?;
        for b in blobs {
            self.receive_wire(&b);
        }
        Some((peer, sends))
    }

    /// Ogni quanti minuti apro la finestra con questa chat.
    pub fn window_of(&self, c: &Chat) -> u32 {
        if c.window == 0 { self.sync_min } else { c.window }
    }

    /// La rete ha visto la persona a questo indirizzo (e questo intervallo, se l'ha detto).
    pub fn seen_at(&mut self, peer: &str, endpoint: &str, peer_min: u32) {
        if let Some(c) = self.chats.iter_mut().find(|c| c.peer == peer) {
            c.endpoint = endpoint.into();
            if peer_min != 0 {
                c.peer_min = haiku_trama::finestre::clamp(peer_min);
            }
        }
    }

    /// Prossima finestra comune con la persona (secondi sull'orologio), per la rete del kernel.
    pub fn next_window(&self, peer: &str, now_s: u64) -> Option<u64> {
        let c = self.chats.iter().find(|c| c.peer == peer && c.chan == Chan::Trama)?;
        let key = self.vault.as_ref()?.window_key(peer)?;
        Some(haiku_trama::finestre::next(&key, self.window_of(c), if c.peer_min == 0 { 10 } else { c.peer_min }, now_s))
    }

    /// Il mio invito, da dare ad altri (None senza chiavi).
    pub fn invite(&self) -> Option<String> {
        self.vault.as_ref().map(|v| v.invite())
    }

    /// Orologio: toglie i messaggi scaduti. Vero se qualcosa è sparito.
    pub fn tick(&mut self, now: u32) -> bool {
        self.now = now;
        let resent = self.resend();
        let mut gone = false;
        for c in &mut self.chats {
            if c.timer > 0 {
                let n = c.msgs.len();
                c.msgs.retain(|m| now.saturating_sub(m.t) < c.timer);
                gone |= n != c.msgs.len();
            }
        }
        if gone {
            self.picked = None;
            self.refresh();
        }
        gone || resent
    }

    /// Righe dell'elenco: fissate in cima, poi per ultimo messaggio; cartella e Cerca applicate.
    pub fn refresh(&mut self) {
        let f = fold(&self.find);
        let mut v: Vec<usize> = (0..self.chats.len())
            .filter(|&i| {
                let c = &self.chats[i];
                if self.picking.is_some() && (c.chan != Chan::Trama || c.peer.starts_with("g:")) {
                    return false;
                }
                (self.folder == 0 || c.folder as usize == self.folder) && (f.is_empty() || fold(&c.name).contains(&f) || fold(&c.peer).contains(&f) || c.msgs.iter().any(|m| fold(&m.text).contains(&f)))
            })
            .collect();
        v.sort_by_key(|&i| (!self.chats[i].pinned, core::cmp::Reverse(self.chats[i].msgs.last().map_or(0, |m| m.t))));
        self.rows = v;
        self.top = self.top.min(self.rows.len().saturating_sub(1));
    }

    pub fn unread(&self) -> u32 {
        self.chats.iter().map(|c| c.unread).sum()
    }

    fn step(&mut self, d: i32) {
        if self.rows.is_empty() {
            return;
        }
        let at = self.sel.and_then(|id| self.rows.iter().position(|&i| self.chats[i].id == id));
        let n = at.map_or(if d > 0 { 0 } else { self.rows.len() as i32 - 1 }, |a| (a as i32 + d).clamp(0, self.rows.len() as i32 - 1));
        let id = self.chats[self.rows[n as usize]].id;
        let page = self.page;
        self.open(id);
        self.page = page;
        self.top = self.top.min(n as usize).max((n as usize + 1).saturating_sub(self.vis()));
    }

    fn vis(&self) -> usize {
        ((self.m.h - 3 * self.m.lh) / (self.m.lh * 2 + 16)).max(1) as usize
    }

    fn style_mut(&mut self) -> &mut Style {
        let id = self.sel;
        match id.and_then(|i| self.chats.iter().position(|c| c.id == i)) {
            Some(i) => self.chats[i].style.get_or_insert(self.style),
            None => &mut self.style,
        }
    }

    /// La rotella sulla colonna `x`: scorre la conversazione o l'elenco.
    pub fn wheel(&mut self, d: i32, x: i32) {
        if self.sel.is_some() && if self.narrow() { self.page } else { x > Metrics::elenco(self.m.w) } {
            self.back_n = (self.back_n as i32 + d).clamp(0, self.cur().map_or(0, |c| c.msgs.len()) as i32) as usize;
        } else {
            self.top = (self.top as i32 - d).clamp(0, self.rows.len().saturating_sub(1) as i32) as usize;
        }
    }

    /// Un clic; con `K_ALT` è una riga tirata di lato: a destra si fissa in cima, a sinistra (`K_CTRL`) se ne va.
    fn click(&mut self, x: i32, y: i32, k: u32) {
        let h = self.hits.iter().rev().find(|(r, _)| x >= r[0] && y >= r[1] && x < r[0] + r[2] && y < r[1] + r[3]).map_or(Hit::Nothing, |h| h.1);
        self.finding = false;
        match h {
            Hit::Row(i) if k & K_ALT != 0 => {
                let Some(id) = self.rows.get(i).map(|&r| self.chats[r].id) else { return };
                if k & K_CTRL != 0 {
                    self.togli(id);
                } else if let Some(c) = self.chat_mut(id) {
                    c.pinned = !c.pinned;
                }
            }
            Hit::Row(i) if self.picking.is_some() => {
                if let (Some(&r), Some(p)) = (self.rows.get(i), self.picking.as_mut()) {
                    let id = self.chats[r].id;
                    match p.iter().position(|&x| x == id) {
                        Some(k) => _ = p.remove(k),
                        None => p.push(id),
                    }
                }
            }
            Hit::Gruppo => self.pick_done(),
            Hit::Bolla(i) => {
                self.picked = (self.picked != Some(i)).then_some(i);
                // Un tocco su un vocale lo fa anche sentire.
                self.play = self.cur().and_then(|c| c.msgs.get(i)).filter(|m| m.att != 0 && m.text.contains(VOICE_LABEL)).map(|m| m.att);
            }
            Hit::Lascia => {
                if self.editing.is_some() {
                    self.compose.clear();
                }
                (self.replying, self.editing) = (None, None);
            }
            Hit::Invito(i) => {
                let found = self.cur().and_then(|c| Some((invite_in(&c.msgs.get(i)?.text)?.to_string_(), c.name.clone(), c.chan)));
                if let Some((code, name, chan)) = found {
                    self.join(&code, if chan == Chan::Sms { &name } else { "" });
                }
            }
            Hit::Row(i) => {
                if let Some(&r) = self.rows.get(i) {
                    self.open(self.chats[r].id)
                }
            }
            Hit::Folder(i) => (self.folder, self.top) = (i, 0),
            Hit::Head => self.head_open = !self.head_open,
            Hit::Send if self.voice.is_some() => self.voice_done = true,
            Hit::Send => self.send(),
            Hit::Micro => (self.voice, self.voice_done) = (Some(0), false),
            Hit::Annulla => self.voice = None,
            Hit::New => self.new_chat(),
            Hit::Requests => self.req_open = !self.req_open,
            Hit::Accept => self.accept(),
            Hit::Refuse => self.refuse(),
            Hit::Voce(id) => _ = self.menu(id),
            Hit::Allega => {
                self.foto = true;
                self.note = "Scegli una foto e poi «Manda a…»: parte in questa conversazione".into();
            }
            Hit::Nothing => {}
        }
        self.refresh();
    }

    /// «Nuovo»: la conversazione con quello che c'è in Cerca (nome o numero).
    fn new_chat(&mut self) {
        let p = self.find.trim().to_string_();
        if let Some(code) = invite_in(&p) {
            let code = code.to_string_();
            self.find.clear();
            self.join(&code, "");
        } else if p.bytes().any(|b| b.is_ascii_digit()) && p.bytes().all(|b| b.is_ascii_digit() || b"+ -()*#".contains(&b)) {
            self.find.clear();
            self.go(&p);
        } else {
            // Una parola qualsiasi non è un destinatario: diventava un SMS a «sono carla».
            (self.finding, self.page, self.note) = (true, false, "Scrivi un numero o incolla un invito e premi Invio".into());
        }
    }

    /// Un messaggio dalla scrivania o dal kernel (tasti, clic, ☰, misure): `None` se non lo usa,
    /// `Some(true)` se i dati sono cambiati (da salvare).
    pub fn key(&mut self, k: u32) -> Option<bool> {
        if k & K_SYS != 0 {
            if k & SYS_TESTO == SYS_TESTO {
                scrivi(&mut self.compose, &mut self.punto, k);
            } else if k & SYS_CERCA != 0 {
                // La casella del titolo prende i tasti (bit 0) o li lascia.
                self.finding = k & 1 != 0;
                self.page &= !self.finding;
            } else if k & SYS_WHEEL != 0 {
                self.wheel(k as u8 as i8 as i32, (k >> 12 & 0xFFF) as i32);
            } else {
                self.m.misura(k);
            }
            return Some(false);
        }
        self.note.clear();
        let used = if k & K_MENU != 0 {
            return self.menu(k as u16);
        } else if k & K_CLICK != 0 {
            self.click((k >> 12 & 0xFFF) as i32, (k & 0xFFF) as i32, k);
            true
        } else {
            self.press(k)
        };
        used.then_some(true)
    }

    fn typing(&self) -> bool {
        !self.finding && self.sel.is_some() && (self.page || !self.narrow())
    }

    fn press(&mut self, k: u32) -> bool {
        let (ctrl, alt) = (k & K_CTRL != 0, k & K_ALT != 0);
        let b = k & !(K_CTRL | K_ALT | K_SHIFT);
        let ch = char::from_u32(b).filter(|c| b < K_UP && !c.is_control());
        match (b, ch.map(|c| c.to_ascii_lowercase())) {
            (_, Some('n')) if ctrl => self.new_chat(),
            (_, Some('f')) if ctrl => (self.finding, self.page) = (true, false),
            (_, Some('z')) if ctrl => self.rimetti(),
            (_, Some('i')) if ctrl => self.head_open = !self.head_open,
            (K_UP | K_DOWN, _) if alt && self.cur().is_some_and(|c| !c.msgs.is_empty()) => {
                let last = self.cur().map_or(0, |c| c.msgs.len() - 1);
                self.picked = Some(match (self.picked, b == K_UP) {
                    (None, _) => last,
                    (Some(p), true) => p.saturating_sub(1),
                    (Some(p), false) => (p + 1).min(last),
                });
            }
            _ if ctrl || alt => return false,
            (27, _) if self.picking.is_some() => self.picking = None,
            (13, _) if self.picking.is_some() => self.pick_done(),
            (_, Some(c)) if self.typing() => {
                if self.compose.len() < 1000 {
                    scrivi(&mut self.compose, &mut self.punto, ch.unwrap_or(c) as u32);
                }
            }
            (_, Some(_)) => {
                self.finding = true;
                self.find.extend(ch);
                self.refresh();
            }
            (8 | K_PAROLA | K_TUTTO, _) if self.typing() => _ = scrivi(&mut self.compose, &mut self.punto, b),
            // A capo con Maiusc, se no parte.
            (13, _) if self.typing() && k & K_SHIFT != 0 => _ = scrivi(&mut self.compose, &mut self.punto, 13),
            (8 | K_PAROLA | K_TUTTO, _) if self.finding && !self.find.is_empty() => {
                canc(&mut self.find, b);
                self.refresh();
            }
            (13, _) if self.typing() => self.send(),
            (13, _) if self.finding && !self.find.is_empty() && self.rows.is_empty() => self.new_chat(),
            (13, _) if self.finding => (self.finding, self.page) = (false, self.sel.is_some()),
            (27, _) if self.picked.is_some() => self.picked = None,
            (27, _) if self.replying.is_some() || self.editing.is_some() => {
                if self.editing.take().is_some() {
                    self.compose.clear();
                }
                self.replying = None;
            }
            (27, _) if self.head_open => self.head_open = false,
            (27, _) if self.finding || !self.find.is_empty() => {
                (self.finding, self.find) = (false, String::new());
                self.refresh();
            }
            (27 | 8, _) if self.page => self.page = false,
            (9, _) => self.folder = (self.folder + 1) % (self.folders.len() + 1),
            (K_UP, _) if self.typing() && !self.narrow() => self.step(-1),
            (K_DOWN, _) if self.typing() && !self.narrow() => self.step(1),
            (K_PGUP, _) if self.typing() => self.wheel(5, self.m.w),
            (K_PGDN, _) if self.typing() => self.wheel(-5, self.m.w),
            (K_UP, _) => self.step(-1),
            (K_DOWN, _) => self.step(1),
            (13, _) if self.sel.is_some() => self.page = true,
            (K_DEL, _) if !self.typing() => self.delete(),
            _ => return false,
        }
        self.refresh();
        true
    }

    fn delete(&mut self) {
        if let Some(id) = self.sel {
            self.togli(id);
        }
    }

    /// Elimina la conversazione `id`; Annulla la rimette.
    fn togli(&mut self, id: u32) {
        let Some(i) = self.chats.iter().position(|c| c.id == id) else { return };
        self.tolta = Some((i, self.chats.remove(i)));
        self.fatti = self.fatti.wrapping_add(1);
        if self.sel == Some(id) {
            (self.sel, self.page) = (None, false);
        }
    }

    fn rimetti(&mut self) {
        if let Some((i, c)) = self.tolta.take() {
            self.chats.insert(i.min(self.chats.len()), c);
        }
    }

    /// Voci del ☰ e dei verbi (`declare`).
    pub fn menu(&mut self, id: u16) -> Option<bool> {
        let nf = self.folders.len() as u8;
        match id {
            1 => self.new_chat(),
            2 => (self.finding, self.page) = (true, false),
            3 => self.sel.and_then(|i| self.chat_mut(i)).iter_mut().for_each(|c| c.pinned = !c.pinned),
            4 => self.delete(),
            9 => self.rimetti(),
            5 => self.head_open = !self.head_open,
            6 => self.sel.and_then(|i| self.chat_mut(i)).iter_mut().for_each(|c| c.verified = !c.verified),
            7 => self.sel.and_then(|i| self.chat_mut(i)).iter_mut().for_each(|c| c.folder = (c.folder + 1) % (nf + 1)),
            8 => self.sel.and_then(|i| self.chat_mut(i)).iter_mut().for_each(|c| c.timer = TIMERS[(TIMERS.iter().position(|&t| t == c.timer).unwrap_or(0) + 1) % 4]),
            40..=45 => self.style_mut().kind = KINDS[id as usize - 40].0,
            46 => self.style_mut().radius = (self.style_mut().radius + 4).min(24),
            47 => self.style_mut().radius = self.style_mut().radius.saturating_sub(4),
            48 => self.style_mut().tail ^= true,
            49 => {
                let s = self.style_mut();
                s.time = match s.time {
                    TimePos::Inside => TimePos::Below,
                    TimePos::Below => TimePos::Never,
                    TimePos::Never => TimePos::Inside,
                }
            }
            51 => self.sfondo ^= true,
            80..=82 if self.sel.is_some() => {
                // Una carta dal menu: il campo si prepara con il tipo, si scrive «titolo | dettaglio».
                self.compose = format!("/{} ", CARDS[id as usize - 80]);
                self.note = "Scrivi: titolo | dettaglio, poi Invio".into();
                (self.finding, self.punto) = (false, usize::MAX);
            }
            84..=91 if self.sel.is_some() => {
                self.compose = format!("/adesivo {}", STICKERS[id as usize - 84]);
                self.send();
            }
            70 => self.sync_min = next_interval(self.sync_min),
            72 => self.ghost = !self.ghost,
            74 => _ = self.accept_link(),
            75 => self.reject_link(),
            71 => self.sel.and_then(|i| self.chat_mut(i)).iter_mut().for_each(|c| c.window = if c.window == 0 { 5 } else if c.window >= 60 { 0 } else { next_interval(c.window) }),
            10 => {
                self.copy = self.invite();
                self.note = if self.copy.is_some() { "Il tuo invito è negli appunti: mandalo a chi vuoi".into() } else { "Trama non è accesa".into() };
            }
            11 => {
                if let (Some(inv), Some(c)) = (self.invite(), self.cur().filter(|c| c.chan == Chan::Sms)) {
                    let (id, peer, now) = (c.id, c.peer.clone(), self.now);
                    self.out.push((Chan::Sms, peer, inv.clone()));
                    if let Some(c) = self.chat_mut(id) {
                        c.msgs.push(Msg { mine: true, text: inv, t: now, seen: false, att: 0, ..Msg::default() });
                    }
                }
            }
            12 if self.sel.is_some() => {
                self.compose = "/nome ".into();
                (self.finding, self.punto) = (false, usize::MAX);
            }
            20 => self.start_call(),
            18 | 19 if self.sel.is_some() => {
                self.compose = if id == 18 { "/copia " } else { "/ripristina " }.into();
                (self.finding, self.punto) = (false, usize::MAX);
                self.note = "Scrivi una frase di almeno 8 caratteri e invia".into();
            }
            13 => (self.picking, self.page, self.folder) = (Some(Vec::new()), false, 0),
            14 => self.leave(),
            15 => self.receipts ^= true,
            16 => self.sel.and_then(|i| self.chat_mut(i)).iter_mut().for_each(|c| c.quiet = u8::from(c.quiet == 0)),
            17 => self.sel.and_then(|i| self.chat_mut(i)).filter(|c| c.members.is_empty()).iter_mut().for_each(|c| {
                c.quiet = if c.quiet == 2 { 0 } else { 2 };
                // Niente rinvii a chi si blocca.
                c.msgs.iter_mut().for_each(|m| m.wait.clear());
            }),
            100..=114 => self.act(id),
            60 => self.accept(),
            61 => self.refuse(),
            50 => self.sel.and_then(|i| self.chat_mut(i)).iter_mut().for_each(|c| c.style = None),
            33 => self.page = false,
            _ => return None,
        }
        self.refresh();
        Some(true)
    }

    pub fn status(&self) -> String {
        if !self.note.is_empty() {
            return self.note.clone();
        }
        match (self.chats.len(), self.unread()) {
            (0, _) => "Nessuna conversazione".into(),
            (n, u) => {
                let quante = if n == 1 { "1 conversazione".into() } else { format!("{n} conversazioni") };
                quante + &if u > 0 { format!(" · {u} non lette") } else { String::new() }
            }
        }
    }

    /// Salva: stile, cartelle e conversazioni (una riga ciascuna, testi con \n \t \\ protetti).
    pub fn save(&self) -> String {
        let mut o = self.save_chats();
        if let Some(v) = &self.vault {
            o = v.save() + &o;
        }
        o
    }

    fn save_chats(&self) -> String {
        let esc = |s: &str| s.replace('\\', "\\\\").replace('\n', "\\n").replace('\t', "\\t");
        let st = |s: &Style| format!("{}\t{}\t{}\t{}", KINDS.iter().position(|k| k.0 == s.kind).unwrap_or(0), s.radius, s.tail as u8, s.time as u8);
        // L'ultimo campo dice che lo stile è scelto: prima del 22/12/2026 quello di partenza era «Intreccio».
        let mut o = format!("S\t{}\t{}\t{}\t{}\t1\t{}\n", st(&self.style), self.sfondo as u8, self.sync_min, self.ghost as u8, self.receipts as u8);
        for d in &self.devices {
            o += &format!("D\t{d}\n");
        }
        if !self.main.is_empty() {
            o += &format!("R\t{}\t{}\n", self.main, self.cert);
        }
        for (p, a) in &self.alts {
            o += &format!("A\t{p}\t{a}\n");
        }
        for b in &self.big {
            let chains: Vec<String> = b.chains.iter().map(|c| format!("{}:{}:{}", c.0, cifra::hex(&c.1), cifra::hex(&c.2))).collect();
            o += &format!("B\t{}\t{}\t{}\t{}\t{}\n", b.id, cifra::hex(&b.secret), b.since, b.mine.map_or("-".into(), |m| cifra::hex(&m)), chains.join(","));
        }
        if let Some(p) = &self.profile {
            o += &format!("P\t{}\n", esc(p));
        }
        for (a, n) in &self.names {
            o += &format!("N\t{a}\t{}\n", esc(n));
        }
        for (a, t) in &self.requests {
            o += &format!("Q\t{a}\t{}\n", esc(t));
        }
        for f in &self.folders {
            o += &format!("F\t{}\n", esc(f));
        }
        for c in &self.chats {
            let (stl, ch) = (c.style.as_ref().map_or(String::from("-\t-\t-\t-"), st), c.chan as u8);
            o += &format!("C\t{}\t{ch}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n", c.id, c.pinned as u8, c.folder, c.timer, c.verified as u8, c.unread, esc(&c.name), esc(&c.peer), stl, esc(&c.endpoint), c.window, c.peer_min, c.members.join(","));
            if c.quiet != 0 {
                o.truncate(o.len() - 1);
                o += &format!("\t{}\n", c.quiet);
            }
            for m in &c.msgs {
                o += &format!("M\t{}\t{}\t{}\t{}\n", m.mine as u8, m.t, m.seen as u8, esc(&m.text));
                if m.id != 0 {
                    let reacts: Vec<String> = m.reacts.iter().map(|r| format!("{}={}", r.0, r.1)).collect();
                    o += &format!("X\t{:x}\t{:x}\t{}\t{}\t{}\t{}\n", m.id, m.reply, m.edited as u8, m.by, m.wait.join(","), reacts.join(";"));
                    // La chiave dell'allegato: senza, dopo il riavvio un vocale non si riascolta.
                    if m.att != 0 {
                        o.truncate(o.len() - 1);
                        o += &format!("\t{}\n", m.att);
                    }
                }
            }
        }
        o
    }

    pub fn load(&mut self, s: &str) {
        self.vault = cifra::Cassaforte::load(s).or(self.vault.take());
        self.load_chats(s);
    }

    fn load_chats(&mut self, s: &str) {
        let unesc = |s: &str| {
            let (mut o, mut it) = (String::new(), s.chars());
            while let Some(c) = it.next() {
                match (c, c == '\\') {
                    (_, true) => o.push(match it.next() { Some('n') => '\n', Some('t') => '\t', Some(x) => x, None => '\\' }),
                    _ => o.push(c),
                }
            }
            o
        };
        let style = |f: &[&str]| -> Option<Style> {
            let n = |i: usize| f.get(i)?.parse::<u8>().ok();
            Some(Style { kind: KINDS.get(n(0)? as usize)?.0, radius: n(1)?.min(24), tail: n(2)? != 0, time: [TimePos::Inside, TimePos::Below, TimePos::Never][n(3)?.min(2) as usize] })
        };
        (self.chats.clear(), self.folders.clear(), self.requests.clear());
        self.names.clear();
        self.profile = None;
        (self.devices.clear(), self.alts.clear(), self.main.clear(), self.cert.clear());
        self.big.clear();
        for l in s.lines() {
            let f: Vec<&str> = l.split('\t').collect();
            match f[..] {
                ["S", ..] => {
                    self.style = style(&f[1..]).filter(|_| f.len() > 8 || f[1..5] != ["0", "18", "1", "0"]).unwrap_or_default();
                    self.sfondo = f.get(5) != Some(&"0");
                    self.sync_min = f.get(6).and_then(|s| s.parse().ok()).map_or(10, haiku_trama::finestre::clamp);
                    self.ghost = f.get(7) == Some(&"1");
                    self.receipts = f.get(9) != Some(&"0");
                }
                ["F", n] => self.folders.push(unesc(n)),
                ["P", n] => self.profile = Some(unesc(n)),
                ["N", a, n] => self.names.push(((*a).into(), unesc(n))),
                ["D", d] => self.devices.push(d.into()),
                ["R", m, c] => (self.main, self.cert) = (m.into(), c.into()),
                ["A", p, a] => self.alts.push((p.into(), a.into())),
                ["B", id, sec, since, mine, chains] => {
                    let arr = |h: &str| cifra::unhex(h).and_then(|v| <[u8; 36]>::try_from(v).ok());
                    if let Some(secret) = cifra::unhex(sec).and_then(|v| <[u8; 32]>::try_from(v).ok()) {
                        let chains = chains.split(',').filter_map(|c| {
                            let mut f = c.split(':');
                            Some((f.next()?.into(), arr(f.next()?)?, cifra::unhex(f.next()?)?.try_into().ok()?))
                        }).collect();
                        self.big.push(groups::Big { id: (*id).into(), secret, since: since.parse().unwrap_or(0), mine: arr(mine), chains });
                    }
                }
                ["Q", a, t] => self.requests.push(((*a).into(), unesc(t))),
                ["C", id, ch, pin, fo, ti, ve, un, name, peer, ..] => {
                    let id = id.parse().unwrap_or(0);
                    self.next = self.next.max(id + 1);
                    let num = |s: &str| s.parse::<u32>().unwrap_or(0);
                    let c = Chat { id, name: unesc(name), peer: unesc(peer), chan: if ch == "0" { Chan::Trama } else { Chan::Sms }, msgs: vec![], unread: num(un), pinned: pin == "1", folder: num(fo) as u8, style: style(&f[10..]), timer: num(ti), verified: ve == "1", safety: String::new(), endpoint: unesc(f.get(14).unwrap_or(&"")), window: num(f.get(15).unwrap_or(&"")), peer_min: num(f.get(16).unwrap_or(&"")), members: f.get(17).map_or(Vec::new(), |m| m.split(',').filter(|s| !s.is_empty()).map(String::from).collect()), quiet: num(f.get(18).unwrap_or(&"")) as u8 };
                    self.chats.push(c);
                }
                ["M", mine, t, seen, ..] => {
                    let text = unesc(l.splitn(5, '\t').nth(4).unwrap_or(""));
                    if let Some(c) = self.chats.last_mut() {
                        c.msgs.push(Msg { mine: mine == "1", text, t: t.parse().unwrap_or(0), seen: seen == "1", ..Msg::default() });
                    }
                }
                ["X", id, reply, edited, by, wait, reacts, ref rest @ ..] => {
                    let hex = |x: &str| u64::from_str_radix(x, 16).unwrap_or(0);
                    if let Some(m) = self.chats.last_mut().and_then(|c| c.msgs.last_mut()) {
                        (m.id, m.reply, m.edited, m.by) = (hex(id), hex(reply), edited == "1", by.into());
                        m.att = rest.first().and_then(|a| a.parse().ok()).unwrap_or(0);
                        m.wait = wait.split(',').filter(|w| !w.is_empty()).map(String::from).collect();
                        m.reacts = reacts.split(';').filter_map(|r| r.split_once('=')).map(|r| (r.0.into(), r.1.into())).collect();
                    }
                }
                _ => {}
            }
        }
        self.refresh();
    }
}

/// L'invito `trama:…` (320 cifre) dentro un testo, se c'è.
pub fn invite_in(text: &str) -> Option<&str> {
    let s = &text[text.find("trama:")?..];
    let s = s.get(..326)?;
    s[6..].bytes().all(|b| b.is_ascii_hexdigit()).then_some(s)
}

/// Chiave di un allegato (dal nome e dalla lunghezza): uguale su chi manda e chi riceve, così la scrivania
/// ritrova la miniatura. Mai 0.
pub fn att_key(name: &str, n: usize) -> u32 {
    name.bytes().chain(n.to_le_bytes()).fold(0x811c_9dc5u32, |a, b| (a ^ b as u32).wrapping_mul(0x0100_0193)) | 1
}

/// Carte nella chat (luogo, evento, auguri, adesivo): un messaggio `␃tipo␃titolo␃dettaglio` che
/// chi riceve disegna come carta. Si scrivono con `/luogo Titolo | dettaglio` (o /evento, /auguri, /adesivo).
pub const CTAG: char = '\u{5}';
/// Adesivi pronti (il colore lo sceglie il disegno dal posto nell'elenco).
pub const STICKERS: [&str; 8] = ["Bravo", "Grazie", "Ciao", "Ok", "Evviva", "Scusa", "Cuore", "Buonanotte"];
pub const CARDS: [&str; 4] = ["luogo", "evento", "auguri", "adesivo"];

/// (tipo, titolo, dettaglio) se il testo è una carta.
pub fn card(text: &str) -> Option<(&str, &str, &str)> {
    let mut p = text.strip_prefix(CTAG)?.splitn(3, CTAG);
    let k = p.next()?;
    CARDS.contains(&k).then(|| (k, p.next().unwrap_or(""), p.next().unwrap_or("")))
}

/// Il testo com'è da leggere in un elenco o in un SMS: la carta diventa «Luogo: titolo, dettaglio».
pub fn plain(text: &str) -> String {
    match card(text) {
        Some((k, t, d)) => {
            let mut k = alloc::string::String::from(k);
            k[..1].make_ascii_uppercase();
            if d.is_empty() { alloc::format!("{k}: {t}") } else { alloc::format!("{k}: {t}, {d}") }
        }
        None => text.into(),
    }
}

/// «/luogo Titolo | dettaglio» → carta; altro testo resta com'è.
fn card_from_command(text: &str) -> String {
    let Some(rest) = text.strip_prefix('/') else { return text.into() };
    let (k, body) = rest.split_once(' ').unwrap_or((rest, ""));
    if !CARDS.contains(&k) {
        return text.into();
    }
    let (t, d) = body.split_once('|').unwrap_or((body, ""));
    alloc::format!("{CTAG}{k}{CTAG}{}{CTAG}{}", t.trim(), d.trim())
}

#[cfg(test)]
pub fn card_from_command_for_test(t: &str) -> String {
    card_from_command(t)
}

/// La riga che sta nella chat al posto del file: «Allegato: nome · 12 KB».
const VOICE_LABEL: &str = "Vocale ";

/// Il nome di un vocale (`Vocale-….wav`, solo lettere, cifre e trattini: viene da fuori).
pub fn is_voice(name: &str) -> bool {
    name.strip_prefix("Vocale-").and_then(|n| n.strip_suffix(".wav")).is_some_and(|n| n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
}

fn att_label(name: &str, n: usize) -> String {
    // Un vocale è WAV μ-law a 8 kHz: un byte per campione dopo 44 di testata.
    if is_voice(name) {
        let s = n.saturating_sub(44) / 8000;
        return format!("{VOICE_LABEL}{}:{:02}", s / 60, s % 60);
    }
    format!("Allegato: {name} · {}", if n >= 1024 { format!("{} KB", n / 1024) } else { format!("{n} byte") })
}

/// `str::trim().into()` senza importare `ToString` ovunque.
trait Own {
    fn to_string_(&self) -> String;
}
impl Own for str {
    fn to_string_(&self) -> String {
        String::from(self)
    }
}
