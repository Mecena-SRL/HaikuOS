//! Cuore dei Contatti come GNOME Contatti (e Merkuro di KDE): elenco con le iniziali colorate, i
//! preferiti in cima e le lettere dell'alfabeto, Cerca mentre si scrive (nome, azienda, email o
//! numero; nella casella del titolo se la disegna il sistema, `SYS_CERCA`), scheda della persona
//! (telefoni, email, indirizzo, compleanno con gli anni, sito, note),
//! modifica sul posto con i numeri e le email che si aggiungono da soli, preferiti, Canc con
//! Ctrl+Z, ordine per nome o per cognome, il prossimo compleanno nella riga in fondo, biglietti
//! vCard da importare ed esportare. Sugli schermi stretti un foglio alla volta.
//! Rubrica e controlli del telefono (`haiku-phonecore`); disegno a comandi come `haiku-testo`;
//! no_std + alloc, usato da `apps/contatti` (isolata) e dalla scrivania (`desk/src/apps/contacts.rs`).
#![no_std]
extern crate alloc;

pub mod draw;
pub mod sync;
#[cfg(test)]
mod tests;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
pub use haiku_dav::Filo;
pub use haiku_phonecore::contacts::{Book, Contact, ContactError, MAX_FIELDS, TIPI};
use haiku_testo::draw::{S_CAMPANA, S_CHIAMA, S_ETICHETTA, S_POSTA, S_STELLA};
use haiku_testo::{canc, filtri, filtro, K_PAROLA, K_TUTTO};
pub use haiku_testo::{Metrics, K_ALT, K_CLICK, K_CTRL, K_DEL, K_DOWN, K_END, K_HOME, K_MENU, K_PGDN, K_PGUP, K_SHIFT, K_SYS, K_UP, SYS_CERCA, SYS_FONT, SYS_WHEEL};

/// Campi del modulo; telefoni ed email possono essere più d'uno (fino a `MAX_FIELDS`).
pub const FIELDS: [&str; 9] = ["Nome", "Azienda", "Telefono", "Email", "Indirizzo", "Compleanno", "Sito web", "Note", "Gruppi"];
const HINTS: [&str; 9] = ["Nome e cognome", "Azienda o ruolo", "Numero", "nome@esempio.it", "Via e città", "gg/mm/aaaa", "https://", "Una riga di note", "Famiglia, Lavoro"];
pub const MONTHS: [&str; 12] = ["gennaio", "febbraio", "marzo", "aprile", "maggio", "giugno", "luglio", "agosto", "settembre", "ottobre", "novembre", "dicembre"];

/// Le foto dei biglietti (`PHOTO` in base64, vCard 3.0 e 4.0): (nome, byte del file).
pub fn foto_di(v: &str) -> Vec<(String, Vec<u8>)> {
    let t = v.replace('\r', "").replace("\n ", "").replace("\n\t", "");
    t.split("BEGIN:VCARD")
        .filter_map(|c| {
            let riga = |n: &str| c.lines().find(|l| l.split([':', ';']).next().is_some_and(|k| k.rsplit('.').next() == Some(n)));
            let (k, d) = riga("PHOTO")?.split_once(':')?;
            let d = d.split_once("base64,").map(|x| x.1).or_else(|| k.to_ascii_uppercase().contains("ENCODING=B").then_some(d))?;
            let mut b = Book::new();
            b.read_vcard(&format!("BEGIN:VCARD{c}"));
            Some((b.all().first()?.name.clone(), haiku_dav::http::unb64(d)))
        })
        .collect()
}

/// Giorni dal 1° gennaio 2000 (come `haiku_calendario::days`).
fn days(y: i32, m: u32, d: u32) -> i32 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((m as i32 + 9) % 12) + 2) / 5 + d as i32 - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 730_425
}

/// Minuscole senza accenti, per ordinare e cercare.
pub fn fold(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'à' | 'á' | 'â' | 'ä' | 'ã' | 'å' => 'a',
            'è' | 'é' | 'ê' | 'ë' => 'e',
            'ì' | 'í' | 'î' | 'ï' => 'i',
            'ò' | 'ó' | 'ô' | 'ö' | 'õ' => 'o',
            'ù' | 'ú' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            c => c,
        })
        .collect()
}

/// Chiave d'ordine; per cognome va davanti il cognome.
fn key(c: &Contact, surname: bool) -> String {
    let (f, n) = c.split();
    fold(&if surname && !n.is_empty() { format!("{f} {n}") } else { c.name.trim().into() })
}

/// Iniziali: la prima lettera della prima e dell'ultima parola.
pub fn initials(name: &str) -> String {
    let mut w = name.split_whitespace();
    let first = w.next().and_then(|s| s.chars().next());
    first.into_iter().chain(w.last().and_then(|s| s.chars().next())).flat_map(char::to_uppercase).collect()
}

/// Numero da leggere: «+39 333 123 4567» (prefisso del paese, poi gruppi di tre e l'ultimo
/// fino a quattro). Nella rubrica restano solo le cifre.
pub fn tel(p: &str) -> String {
    let n = match p.strip_prefix('+') {
        Some(r) if r.starts_with(['1', '7']) => 2,
        Some(_) => 3,
        None => 0,
    }
    .min(p.len());
    let (mut o, mut rest) = (String::from(&p[..n]), &p[n..]);
    while !rest.is_empty() {
        let k = if rest.len() <= 4 { rest.len() } else { 3 };
        if !o.is_empty() {
            o.push(' ');
        }
        o.push_str(&rest[..k]);
        rest = &rest[k..];
    }
    o
}

/// «15 marzo 1990», senza anno «15 marzo».
pub fn bday_text(b: u32) -> String {
    let (y, m, d) = (b / 10000, b / 100 % 100, b % 100);
    let s = format!("{d} {}", MONTHS[(m as usize + 11) % 12]);
    if y > 0 {
        format!("{s} {y}")
    } else {
        s
    }
}

/// Dal modulo: «15/3/1990», «15-03», «15.3.90» → `aaaammgg`; vuoto = nessuno, `None` se non va.
fn parse_day(s: &str) -> Option<u32> {
    let n: Vec<u32> = s.split(|c: char| !c.is_ascii_digit()).filter(|p| !p.is_empty()).map(|p| p.parse().unwrap_or(0)).collect();
    let (d, m, y) = match n[..] {
        [] => return Some(0),
        [d, m] => (d, m, 0),
        [d, m, y] if y < 100 => (d, m, y + if y < 30 { 2000 } else { 1900 }),
        [d, m, y] => (d, m, y),
        _ => return None,
    };
    ((1..=12).contains(&m) && (1..=31).contains(&d) && (y == 0 || (1900..=2200).contains(&y))).then_some(y * 10000 + m * 100 + d)
}

/// «1 contatto», «3 contatti».
fn count(n: usize) -> String {
    if n == 1 {
        "1 contatto".into()
    } else {
        format!("{n} contatti")
    }
}

/// Riga dell'elenco: intestazione dei preferiti, lettera, contatto (id).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Row {
    Fav,
    Letter(char),
    C(u32),
}

#[derive(Clone, Copy, PartialEq)]
enum Hit {
    Row(usize),
    Find,
    Field(usize),
    Label(usize),
    Done,
    Cancel,
    New,
    Group(usize),
    Dups,
    Merge,
    Skip,
    Go(u8),
    Fav,
    Nothing,
}

/// Persona aperta nel modulo: campi (tipo da `FIELDS`, testo), campo col fuoco, numero
/// (0 = nuova), preferito.
pub struct Edit {
    /// (campo, testo, etichetta di `TIPI`).
    pub f: Vec<(u8, String, u8)>,
    pub at: usize,
    pub id: u32,
    pub fav: bool,
}

impl Edit {
    fn of(c: &Contact) -> Edit {
        let mut f = alloc::vec![(0u8, c.name.clone(), 0), (1, c.org.clone(), 0)];
        for (k, v) in [(2u8, &c.phones), (3, &c.emails)] {
            f.extend(v.iter().map(|s| (k, s.clone(), c.kind(s))));
            if v.len() < MAX_FIELDS {
                f.push((k, String::new(), 0));
            }
        }
        let (y, m, d) = (c.bday / 10000, c.bday / 100 % 100, c.bday % 100);
        let b = match (c.bday, y) {
            (0, _) => String::new(),
            (_, 0) => format!("{d:02}/{m:02}"),
            _ => format!("{d:02}/{m:02}/{y}"),
        };
        f.extend([(4, c.addr.clone(), 0), (5, b, 0), (6, c.web.clone(), 0), (7, c.note.clone(), 0), (8, c.groups.join(", "), 0)]);
        Edit { f, at: 0, id: c.id, fav: c.fav }
    }

    /// Scritto nell'ultimo telefono (o email) vuoto: ne compare un altro sotto, fino a 4.
    fn grow(&mut self) {
        let k = self.f[self.at].0;
        if matches!(k, 2 | 3) && self.f.get(self.at + 1).is_none_or(|f| f.0 != k) && self.f.iter().filter(|f| f.0 == k).count() < MAX_FIELDS {
            self.f.insert(self.at + 1, (k, String::new(), 0));
        }
    }

    /// I testi di un tipo, senza spazi ai lati e senza i vuoti.
    fn all(&self, k: u8) -> impl Iterator<Item = &str> {
        self.f.iter().filter(move |f| f.0 == k).map(|f| f.1.trim()).filter(|s| !s.is_empty())
    }

    /// Etichetta dopo per il numero o l'indirizzo `i` (gli indirizzi mail non sono cellulari).
    fn label(&mut self, i: usize) {
        if let Some(f) = self.f.get_mut(i).filter(|f| matches!(f.0, 2 | 3)) {
            f.2 = (f.2 + 1) % TIPI.len() as u8;
            if f.0 == 3 && f.2 == 1 {
                f.2 = 2;
            }
            self.at = i;
        }
    }

    fn one(&self, k: u8) -> String {
        self.all(k).next().unwrap_or("").into()
    }
}

/// La persona risponde al filtro della ricerca?
fn passa(c: &Contact, f: &str) -> bool {
    match filtro(f) {
        ("solo", v) if v == "preferiti" => c.fav,
        ("con", v) => match &*v {
            "telefono" => !c.phones.is_empty(),
            "email" => !c.emails.is_empty(),
            "compleanno" => c.bday != 0,
            _ => false,
        },
        ("gruppo", v) => c.groups.iter().any(|g| g.to_lowercase() == v),
        _ => false,
    }
}

pub struct Rubrica {
    pub book: Book,
    pub m: Metrics,
    /// Oggi (anno, mese, giorno), dalla scrivania o dal kernel: anni e compleanni.
    pub today: (i32, u32, u32),
    pub sel: Option<u32>,
    pub rows: Vec<Row>,
    /// Cerca: parola, e se ha il fuoco.
    pub find: String,
    pub finding: bool,
    /// Cerca la disegna il sistema nel titolo (`SYS_CERCA`): niente campo sopra l'elenco.
    pub cerca: bool,
    pub ed: Option<Edit>,
    /// Ordine per cognome (l'ultima parola del nome).
    pub surname: bool,
    /// Sugli schermi stretti la scheda al posto dell'elenco.
    pub page: bool,
    pub note: String,
    /// vCard da scrivere in Documenti: lo prende chi ospita il cuore (app isolata o scrivania).
    pub export: Option<String>,
    undo: Option<Contact>,
    /// Unione fatta (la scelta com'era, l'altra): Ctrl+Z le rimette tutte e due.
    undo_merge: Option<(Contact, Contact)>,
    /// Gruppo mostrato nell'elenco, pagina dei doppioni aperta, coppie dette «non sono la stessa».
    pub group: Option<String>,
    pub dup: bool,
    /// CardDAV; gli account del cassetto (li dà chi ospita) e quello da salvarci.
    pub sync: sync::Sync,
    pub conti: String,
    pub salva_conto: Option<(String, String)>,
    /// Modulo «Collega un account»: indirizzo, password, server, e il campo col fuoco.
    pub conto: Option<([String; 3], usize)>,
    /// Foto da dare al sistema (le disegna lui nei ritratti) e nomi cambiati (prima, dopo).
    pub foto: Vec<(String, Vec<u8>)>,
    pub rinomine: Vec<(String, String)>,
    /// Dove andare dalla scheda (0 chiama, 1 scrive un messaggio, 2 scrive una mail) e a chi: lo prende chi ospita il cuore.
    pub go: Option<(u8, String)>,
    apart: Vec<(u32, u32)>,
    /// Prima riga dell'elenco a schermo, righe di contatto a schermo; la scelta va mostrata.
    top: usize,
    vis: usize,
    reveal: bool,
    /// Scheda scorsa (punti) e quanto è alta.
    stop: i32,
    tall: i32,
    dirty: bool,
    hits: Vec<([i32; 4], Hit)>,
}

impl Default for Rubrica {
    fn default() -> Self {
        Self::new()
    }
}

impl Rubrica {
    pub fn new() -> Rubrica {
        Rubrica {
            book: Book::new(),
            m: Metrics::default(),
            today: (0, 0, 0),
            sel: None,
            rows: Vec::new(),
            find: String::new(),
            finding: false,
            cerca: false,
            ed: None,
            surname: false,
            page: false,
            note: String::new(),
            export: None,
            undo: None,
            undo_merge: None,
            group: None,
            dup: false,
            sync: Default::default(),
            conti: String::new(),
            salva_conto: None,
            conto: None,
            foto: Vec::new(),
            rinomine: Vec::new(),
            go: None,
            apart: Vec::new(),
            top: 0,
            vis: 1,
            reveal: true,
            stop: 0,
            tall: 0,
            dirty: false,
            hits: Vec::new(),
        }
    }

    pub fn narrow(&self) -> bool {
        Metrics::elenco(self.m.w) == 0
    }

    /// La rubrica salvata (vCard).
    pub fn load(&mut self, s: &str) {
        self.book.read_vcard(s);
        self.sync.load(s);
        self.refresh();
    }

    pub fn save(&self) -> String {
        self.book.to_vcard() + &self.sync.save()
    }

    /// Un passo della sincronizzazione (ms d'orologio, `now` per gli UID): vero se c'è da ridisegnare,
    /// e da salvare se la rubrica è cambiata.
    pub fn giro(&mut self, filo: &mut dyn haiku_dav::Filo, ms: u32, now: u64) -> bool {
        // Non sotto le mani di chi sta scrivendo.
        if self.ed.is_some() || !self.sync.giro(&mut self.book, filo, &self.conti, ms, now) {
            return false;
        }
        self.foto.append(&mut self.sync.foto);
        self.refresh();
        true
    }

    /// «Collega un account»: parte dal primo account di posta che c'è già.
    fn collega(&mut self) {
        let c = self.conti.split('\x1e').filter_map(haiku_account::Conto::leggi).next().unwrap_or_default();
        let (i, s) = if self.sync.attivo() { (self.sync.indirizzo.clone(), self.sync.server.clone()) } else { (c.indirizzo.clone(), String::new()) };
        let p = self.conti.split('\x1e').filter_map(haiku_account::Conto::leggi).find(|c| c.indirizzo == i).map_or(String::new(), |c| c.segreto);
        (self.conto, self.ed, self.dup, self.page) = (Some(([i, p, s], 0)), None, false, true);
    }

    fn collegato(&mut self) {
        let Some(([i, p, s], _)) = self.conto.clone() else { return };
        let i = String::from(i.trim());
        if !i.contains('@') || p.is_empty() {
            self.note = "Scrivi l'indirizzo e la password per le app".into();
            return;
        }
        if s.trim().is_empty() && (i.ends_with("@gmail.com") || i.ends_with("@googlemail.com")) {
            self.note = "Google vuole l'accesso dal browser: non ancora possibile".into();
            return;
        }
        let mut c = self.conti.split('\x1e').filter_map(haiku_account::Conto::leggi).find(|c| c.indirizzo == i).unwrap_or_else(|| {
            let (imap, smtp) = haiku_account::Conto::consigliati(&i);
            haiku_account::Conto { indirizzo: i.clone(), imap, smtp, ..Default::default() }
        });
        if c.segreto != p {
            c.segreto = p;
            self.salva_conto = Some((i.clone(), c.salva()));
            self.conti = c.salva() + "\x1e" + &self.conti;
        }
        self.sync.collega(&i, s.trim());
        (self.conto, self.page, self.dirty) = (None, false, true);
    }

    /// Un `.vcf` dato dall'utente: si aggiunge chi non c'è già.
    pub fn import(&mut self, s: &str) {
        let (a, d) = self.book.read_vcard(s);
        self.foto.extend(foto_di(s));
        self.note = match (a, d) {
            (0, 0) => "Nel file non ci sono contatti".into(),
            (0, _) => "I contatti del file c'erano già".into(),
            (_, 0) => format!("Importati: {}", count(a)),
            _ => format!("Importati: {} (già presenti: {d})", count(a)),
        };
        self.dirty |= a > 0;
        self.refresh();
    }

    pub fn cur(&self) -> Option<&Contact> {
        self.sel.and_then(|id| self.book.get(id))
    }

    /// I filtri da proporre alla ricerca, con quante persone lasciano.
    pub fn filtri(&self) -> Vec<(u8, usize, String)> {
        let (gia, _) = filtri(&self.find);
        let v: Vec<&Contact> = self.book.all().iter().filter(|c| gia.iter().all(|f| passa(c, f))).collect();
        let mut o: Vec<(u8, String)> = alloc::vec![(S_STELLA, "solo:preferiti".into()), (S_CHIAMA, "con:telefono".into()), (S_POSTA, "con:email".into()), (S_CAMPANA, "con:compleanno".into())];
        for g in v.iter().flat_map(|c| &c.groups) {
            let g = format!("gruppo:{g}");
            if o.len() < 12 && !o.iter().any(|f| f.1 == g) {
                o.push((S_ETICHETTA, g));
            }
        }
        o.into_iter().map(|(s, f)| (s, v.iter().filter(|c| passa(c, &f)).count(), f)).collect()
    }

    /// Elenco a schermo: senza Cerca prima i preferiti, poi gli altri sotto la loro lettera; con
    /// Cerca solo chi corrisponde, per nome, azienda, email o numero.
    pub fn refresh(&mut self) {
        let (filtri, q) = filtri(&self.find);
        let q = fold(q.trim());
        let digits: String = q.chars().filter(char::is_ascii_digit).collect();
        let num = !digits.is_empty() && q.chars().all(|c| c.is_ascii_digit() || " +-/.".contains(c));
        let g = self.group.clone();
        let hit = |c: &Contact| {
            g.as_ref().is_none_or(|g| c.groups.contains(g)) && filtri.iter().all(|f| passa(c, f)) && (q.is_empty() || fold(&c.name).contains(&q) || fold(&c.org).contains(&q) || c.emails.iter().any(|e| fold(e).contains(&q)) || num && c.phones.iter().any(|p| p.contains(&digits)))
        };
        let mut v: Vec<(bool, String, u32)> = self.book.all().iter().filter(|c| hit(c)).map(|c| (!(c.fav && q.is_empty() && self.group.is_none()), key(c, self.surname), c.id)).collect();
        v.sort();
        self.rows.clear();
        let mut last = None;
        for (other, k, id) in v {
            let h = if other { Row::Letter(k.chars().next().filter(char::is_ascii_alphabetic).map_or('#', |c| c.to_ascii_uppercase())) } else { Row::Fav };
            if q.is_empty() && last != Some(h) {
                self.rows.push(h);
                last = Some(h);
            }
            self.rows.push(Row::C(id));
        }
        if !self.sel.is_some_and(|s| self.rows.contains(&Row::C(s))) {
            let first = self.ids().next();
            (self.sel, self.stop) = (first, 0);
        }
        self.reveal = true;
    }

    /// I contatti dell'elenco, senza le intestazioni.
    fn ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.rows.iter().filter_map(|r| match r {
            Row::C(i) => Some(*i),
            _ => None,
        })
    }

    fn step(&mut self, d: i32) {
        let v: Vec<u32> = self.ids().collect();
        if let Some(&last) = v.last() {
            let i = self.sel.and_then(|s| v.iter().position(|&x| x == s)).map_or(0, |i| (i as i32 + d).clamp(0, v.len() as i32 - 1) as usize);
            (self.sel, self.stop, self.reveal) = (Some(*v.get(i).unwrap_or(&last)), 0, true);
        }
    }

    pub fn new_contact(&mut self) {
        (self.ed, self.finding) = (Some(Edit::of(&Contact::default())), false);
    }

    fn open(&mut self) {
        match self.cur() {
            Some(c) => (self.ed, self.finding) = (Some(Edit::of(c)), false),
            None => self.new_contact(),
        }
    }

    /// Fatto: i controlli della rubrica; un errore lascia aperto il modulo e lo dice.
    fn done(&mut self) {
        let Some(ed) = &self.ed else { return };
        let Some(bday) = parse_day(&ed.one(5)) else {
            self.note = "Compleanno: scrivi giorno/mese/anno, come 15/03/1990".into();
            return;
        };
        let pulito = |k: u8, s: &str| -> String { if k == 2 { s.chars().filter(|c| c.is_ascii_digit() || *c == '+').collect() } else { s.trim().into() } };
        // Quel che il modulo non mostra resta.
        let prima = self.book.get(ed.id).cloned().unwrap_or_default();
        let c = Contact {
            id: ed.id,
            family: if ed.one(0) == prima.name { prima.family.clone() } else { String::new() },
            kinds: ed.f.iter().filter(|f| f.2 != 0).map(|f| (pulito(f.0, &f.1), f.2)).collect(),
            rest: prima.rest.clone(),
            name: ed.one(0),
            org: ed.one(1),
            phones: ed.all(2).map(|s| s.chars().filter(|c| c.is_ascii_digit() || *c == '+').collect()).collect(),
            emails: ed.all(3).map(String::from).collect(),
            addr: ed.one(4),
            bday,
            web: ed.one(6),
            note: ed.one(7),
            fav: ed.fav,
            groups: ed.one(8).split(',').map(|g| String::from(g.trim())).filter(|g| !g.is_empty()).collect(),
        };
        let nuovo = c.name.clone();
        match self.book.put(c) {
            Ok(id) => {
                if !prima.name.is_empty() && prima.name != nuovo {
                    self.rinomine.push((prima.name.clone(), nuovo));
                }
                (self.sel, self.ed, self.dirty, self.page) = (Some(id), None, true, true);
                self.refresh();
            }
            Err(e) => {
                self.note = match e {
                    ContactError::BadName => "Scrivi un nome (al più 64 lettere)",
                    ContactError::BadPhone => "Numero non valido: da 3 a 20 cifre, col + solo davanti",
                    ContactError::BadEmail => "Email non valida",
                    _ => "Rubrica piena",
                }
                .into()
            }
        }
    }

    /// Gruppi che esistono, in ordine.
    pub fn groups(&self) -> Vec<String> {
        let mut v: Vec<String> = self.book.all().iter().flat_map(|c| c.groups.iter().cloned()).collect();
        v.sort_by_key(|g| fold(g));
        v.dedup();
        v
    }

    /// Prossimo gruppo (Ctrl+G): Tutti, poi uno per volta.
    fn next_group(&mut self) {
        let g = self.groups();
        let i = self.group.as_ref().and_then(|x| g.iter().position(|y| y == x));
        self.group = match i {
            None if self.group.is_none() => g.first().cloned(),
            Some(i) => g.get(i + 1).cloned(),
            None => None,
        };
        self.top = 0;
        self.refresh();
    }

    /// Le coppie da proporre: stesso numero, tranne quelle scartate.
    pub fn pairs(&self) -> Vec<(u32, u32)> {
        let mut v = self.book.dups();
        v.retain(|p| !self.apart.contains(p));
        v
    }

    /// Della prima coppia: chi si tiene (ha più dati) e chi si unisce.
    fn pick(&self) -> Option<(u32, u32)> {
        let &(a, b) = self.pairs().first()?;
        let n = |i| self.book.get(i).map_or(0, |c| c.phones.len() + c.emails.len() + c.org.len().min(1));
        Some(if n(b) > n(a) { (b, a) } else { (a, b) })
    }

    /// Unisce la prima coppia.
    fn merge(&mut self) {
        let Some((keep, gone)) = self.pick() else { return };
        if let Ok(u) = self.book.merge(keep, gone) {
            self.note = format!("Uniti: «{}» e «{}» (Ctrl+Z annulla)", u.0.name, u.1.name);
            (self.undo_merge, self.sel, self.dirty, self.dup) = (Some(u), Some(keep), true, self.pairs().len() > 1);
            self.refresh();
        }
    }

    /// Chiama, scrive un messaggio o una mail alla persona scelta.
    fn goto(&mut self, k: u8) {
        let Some(c) = self.cur() else { return };
        let to = if k == 2 { c.emails.first() } else { c.phones.first() };
        if let Some(to) = to.cloned() {
            self.go = Some((k, to));
        }
    }

    fn skip(&mut self) {
        if let Some(&p) = self.pairs().first() {
            self.apart.push(p);
        }
        self.dup = !self.pairs().is_empty();
    }

    /// Canc: elimina la persona scelta (o quella aperta) e passa alla dopo; Ctrl+Z la rimette.
    fn delete(&mut self) {
        let id = self.ed.as_ref().map_or(self.sel, |e| (e.id != 0).then_some(e.id));
        let Some(c) = id.and_then(|id| self.book.remove(id).ok()) else { return };
        let v: Vec<u32> = self.ids().collect();
        let i = v.iter().position(|&x| x == c.id).unwrap_or(0);
        self.sel = v.get(i + 1).or(v.get(i.wrapping_sub(1))).copied();
        self.note = format!("Eliminato «{}»: Ctrl+Z lo rimette", c.name);
        (self.undo, self.ed, self.dirty, self.page) = (Some(c), None, true, false);
        self.refresh();
    }

    fn restore(&mut self) {
        if let Some((a, b)) = self.undo_merge.take() {
            _ = self.book.put(a.clone());
            _ = self.book.put(b);
            (self.sel, self.dirty) = (Some(a.id), true);
            return self.refresh();
        }
        if let Some(id) = self.undo.take().and_then(|c| self.book.put(c).ok()) {
            (self.sel, self.dirty) = (Some(id), true);
            self.refresh();
        }
    }

    /// Ctrl+D: preferito sì o no (nel modulo vale al Fatto).
    fn fav(&mut self) {
        if let Some(ed) = &mut self.ed {
            ed.fav = !ed.fav;
            return;
        }
        let Some(mut c) = self.cur().cloned() else { return };
        c.fav = !c.fav;
        self.note = (if c.fav { "Aggiunto ai preferiti" } else { "Tolto dai preferiti" }).into();
        if self.book.put(c).is_ok() {
            self.dirty = true;
            self.refresh();
        }
    }

    fn export(&mut self) {
        if self.book.is_empty() {
            return;
        }
        self.export = Some(self.book.to_vcard());
        self.note = format!("Esportati: {}, in Documenti come Contatti.vcf", count(self.book.len()));
    }

    fn start_find(&mut self) {
        (self.finding, self.page) = (true, false);
    }

    fn set_find(&mut self, f: impl FnOnce(&mut String)) {
        f(&mut self.find);
        self.top = 0;
        self.refresh();
    }

    /// Esc e ←: sugli schermi stretti dalla scheda all'elenco.
    fn back(&mut self) -> bool {
        let b = self.narrow() && self.page || self.dup || self.conto.is_some();
        self.conto = None;
        (self.page, self.dup) = (false, false);
        b
    }

    /// Anni compiuti oggi (`None` senza anno).
    pub fn age(&self, b: u32) -> Option<u32> {
        let (y, md) = (b / 10000, b % 10000);
        let (ty, tm, td) = self.today;
        (y > 0 && ty > 0).then(|| (ty as u32).saturating_sub(y + ((tm * 100 + td) < md) as u32))
    }

    /// Giorni al prossimo compleanno (0 = oggi).
    pub fn until(&self, b: u32) -> i32 {
        let (ty, tm, td) = self.today;
        let (m, d) = (b / 100 % 100, b % 100);
        days(ty + ((m * 100 + d) < (tm * 100 + td)) as i32, m, d) - days(ty, tm, td)
    }

    pub fn wheel(&mut self, d: i32) {
        if self.narrow() && self.page {
            self.stop = (self.stop - d * self.m.lh).max(0);
        } else {
            self.top = (self.top as i32 - d).clamp(0, self.rows.len().saturating_sub(1) as i32) as usize;
        }
    }

    fn click(&mut self, x: i32, y: i32) {
        let h = self.hits.iter().rev().find(|(r, _)| x >= r[0] && y >= r[1] && x < r[0] + r[2] && y < r[1] + r[3]).map_or(Hit::Nothing, |h| h.1);
        self.finding = h == Hit::Find;
        match h {
            Hit::Row(i) => {
                if let Some(&Row::C(id)) = self.rows.get(i) {
                    (self.sel, self.page, self.stop) = (Some(id), true, 0);
                }
            }
            Hit::Field(k) => {
                if let Some(c) = &mut self.conto {
                    c.1 = k;
                } else if let Some(ed) = &mut self.ed {
                    ed.at = k;
                }
            }
            Hit::Label(k) => {
                if let Some(ed) = &mut self.ed {
                    ed.label(k);
                }
            }
            Hit::Done if self.conto.is_some() => self.collegato(),
            Hit::Done => self.done(),
            Hit::Cancel => (self.ed, self.conto) = (None, None),
            Hit::New => self.new_contact(),
            Hit::Group(i) => {
                self.group = i.checked_sub(1).and_then(|i| self.groups().get(i).cloned());
                (self.top, self.page) = (0, false);
                self.refresh();
            }
            Hit::Dups => (self.dup, self.page) = (true, false),
            Hit::Merge => self.merge(),
            Hit::Skip => self.skip(),
            Hit::Go(k) => self.goto(k),
            Hit::Fav => self.fav(),
            Hit::Find | Hit::Nothing => {}
        }
    }

    /// Un messaggio dalla scrivania o dal kernel: `None` se non lo usa, `Some(true)` se la
    /// rubrica è cambiata (da salvare).
    pub fn key(&mut self, k: u32) -> Option<bool> {
        let used = if k & K_SYS != 0 {
            if k & SYS_CERCA != 0 {
                // La casella del titolo prende i tasti (bit 0) o li lascia.
                self.cerca = true;
                if k & 1 != 0 {
                    self.start_find();
                } else {
                    self.finding = false;
                }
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
                self.click((k >> 12 & 0xFFF) as i32, (k & 0xFFF) as i32);
                true
            } else {
                self.press(k)
            }
        };
        used.then(|| core::mem::take(&mut self.dirty))
    }

    fn press(&mut self, k: u32) -> bool {
        let (ctrl, alt, shift) = (k & K_CTRL != 0, k & K_ALT != 0, k & K_SHIFT != 0);
        let b = k & !(K_CTRL | K_ALT | K_SHIFT);
        let ch = char::from_u32(b).filter(|c| b < K_UP && !c.is_control());
        if let Some((f, at)) = &mut self.conto {
            match b {
                13 => self.collegato(),
                27 => self.conto = None,
                9 | K_DOWN => *at = (*at + if shift { 2 } else { 1 }) % 3,
                K_UP => *at = (*at + 2) % 3,
                8 | K_PAROLA | K_TUTTO => canc(&mut f[*at], b),
                _ => match ch.filter(|_| !ctrl && f[*at].len() < 200) {
                    Some(c) => f[*at].push(c),
                    None => return false,
                },
            }
            return true;
        }
        if self.ed.is_some() {
            return self.edit_key(b, ch, ctrl, shift);
        }
        if self.dup {
            match b {
                13 => self.merge(),
                9 => self.skip(),
                27 | 8 => self.dup = false,
                _ => return false,
            }
            return true;
        }
        let sheet = self.narrow() && self.page;
        let line = if b == K_UP || b == K_PGUP { -1 } else { 1 } * if matches!(b, K_PGUP | K_PGDN) { self.m.h / 2 } else { self.m.lh };
        match (b, ch.map(|c| c.to_ascii_lowercase())) {
            (_, Some('n')) if ctrl => self.new_contact(),
            (_, Some('f')) if ctrl => self.start_find(),
            (_, Some('d')) if ctrl => self.fav(),
            (_, Some('z')) if ctrl => self.restore(),
            (_, Some('g')) if ctrl => self.next_group(),
            (_, Some('k')) if ctrl => self.collega(),
            (13, _) if ctrl => self.goto(0),
            _ if ctrl || alt => return false,
            // Si scrive e si cerca, come in GNOME.
            (_, Some(_)) => {
                self.start_find();
                self.set_find(|f| f.extend(ch));
            }
            (8 | K_PAROLA | K_TUTTO, _) if !self.find.is_empty() => self.set_find(|f| canc(f, b)),
            (27, _) if self.finding || !self.find.is_empty() => {
                self.finding = false;
                self.set_find(String::clear);
            }
            (13, _) if self.finding => (self.finding, self.page) = (false, self.sel.is_some()),
            (27 | 8, _) => return self.back(),
            (K_UP | K_DOWN | K_PGUP | K_PGDN, _) if sheet => self.stop = (self.stop + line).clamp(0, self.tall.max(0)),
            (K_UP, _) => self.step(-1),
            (K_DOWN, _) => self.step(1),
            (9, _) => self.step(if shift { -1 } else { 1 }),
            (K_PGUP, _) => self.step(-(self.vis.max(1) as i32)),
            (K_PGDN, _) => self.step(self.vis.max(1) as i32),
            (K_HOME, _) => self.step(-100_000),
            (K_END, _) => self.step(100_000),
            (13, _) if self.narrow() && !self.page && self.sel.is_some() => (self.page, self.stop) = (true, 0),
            (13, _) => self.open(),
            (K_DEL, _) => self.delete(),
            _ => return false,
        }
        true
    }

    /// Tasti col modulo aperto: Tab e frecce tra i campi, Invio salva, Esc annulla, Ctrl+Canc
    /// elimina.
    fn edit_key(&mut self, b: u32, ch: Option<char>, ctrl: bool, shift: bool) -> bool {
        match (b, ch) {
            (13, _) => self.done(),
            (27, _) => self.ed = None,
            (K_DEL, _) if ctrl => self.delete(),
            (_, Some('d' | 'D')) if ctrl => self.fav(),
            (_, Some('t' | 'T')) if ctrl => {
                if let Some(ed) = &mut self.ed {
                    ed.label(ed.at);
                }
            }
            _ => {
                let Some(ed) = &mut self.ed else { return false };
                let n = ed.f.len();
                match (b, ch) {
                    (9, _) => ed.at = (ed.at + if shift { n - 1 } else { 1 }) % n,
                    (K_UP, _) => ed.at = ed.at.saturating_sub(1),
                    (K_DOWN, _) => ed.at = (ed.at + 1).min(n - 1),
                    (8 | K_PAROLA | K_TUTTO, _) => canc(&mut ed.f[ed.at].1, b),
                    (_, Some(c)) if !ctrl && ed.f[ed.at].1.len() < 250 => {
                        ed.f[ed.at].1.push(c);
                        ed.grow();
                    }
                    _ => return false,
                }
            }
        }
        true
    }

    /// Voci del ☰ e dei verbi (`declare`).
    pub fn menu(&mut self, id: u16) -> Option<bool> {
        match id {
            1 => self.new_contact(),
            2 => self.open(),
            3 => self.delete(),
            4 => self.restore(),
            5 => self.fav(),
            6 => self.export(),
            10 | 11 => {
                self.surname = id == 11;
                self.refresh();
            }
            12 => self.start_find(),
            13 => self.dup = !self.pairs().is_empty(),
            14 => self.next_group(),
            20..=22 => self.goto(id as u8 - 20),
            33 => _ = self.back(),
            15 => self.collega(),
            18 => {
                if let Some(n) = self.cur().map(|c| c.name.clone()) {
                    self.foto.push((n, Vec::new()));
                }
            }
            16 => self.sync.ora(),
            17 => {
                self.sync.scollega();
                self.dirty = true;
                self.note = "Scollegato: i contatti restano qui".into();
            }
            30 if self.conto.is_some() => self.collegato(),
            30 => self.done(),
            31 => (self.ed, self.conto) = (None, None),
            _ => return None,
        }
        Some(core::mem::take(&mut self.dirty))
    }

    /// Riga in fondo: l'ultimo avviso, il prossimo compleanno entro un mese (come Merkuro), o
    /// quante persone e quanti preferiti.
    pub fn status(&self) -> String {
        if !self.note.is_empty() {
            return self.note.clone();
        }
        if self.sync.stato.starts_with("Sincronizz") && !self.sync.stato.starts_with("Sincronizzato") {
            return self.sync.stato.clone();
        }
        if self.ed.is_some() {
            return "Invio salva, Esc annulla, Tab passa al campo dopo".into();
        }
        let soon = self.book.all().iter().filter(|c| c.bday != 0 && self.today.0 > 0).map(|c| (self.until(c.bday), c)).filter(|x| x.0 <= 30).min_by_key(|x| x.0);
        if let Some((d, c)) = soon {
            let when = match d {
                0 => "oggi".into(),
                1 => "domani".into(),
                d => format!("tra {d} giorni"),
            };
            return match self.age(c.bday) {
                Some(a) => format!("Compleanno di {}: {when}, {} anni", c.name, a + (d > 0) as u32),
                None => format!("Compleanno di {}: {when}", c.name),
            };
        }
        match self.book.all().iter().filter(|c| c.fav).count() {
            0 => count(self.book.len()),
            f => format!("{}, preferiti: {f}", count(self.book.len())),
        }
    }
}
