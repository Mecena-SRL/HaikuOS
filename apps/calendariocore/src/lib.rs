//! Cuore del Calendario come Merkuro e KOrganizer (KDE): viste Mese, Settimana, Giorno e Agenda,
//! eventi con l'ora o per tutto il giorno, luogo, calendari colorati (Personale, Lavoro, Famiglia)
//! che si nascondono, ripetizioni come in RFC 5545, attività, avvisi con preavviso, inviti, fusi, Cerca (nella casella del
//! titolo se la disegna il sistema, `SYS_CERCA`), Canc con Ctrl+Z e il
//! mese a lato per spostarsi. Si salva in iCalendar (`.ics`, RFC 5545) come KOrganizer: un `.ics`
//! dell'utente si importa con Apri con. Sugli schermi stretti un foglio alla volta.
//! Disegno a comandi come `haiku-testo`; no_std + alloc, usato da `apps/calendario` (isolata) e
//! dalla scrivania (`desk/src/apps/calendar.rs`).
#![no_std]
extern crate alloc;

mod altro;
mod conto;
mod draw;
mod ics;
mod modifica;
mod rrule;
mod sync;
mod zone;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_sync;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use haiku_testo::{canc, K_PAROLA, K_TUTTO};
pub use modifica::{Edit, F};
pub use zone::Zone;
pub use conto::Form;
pub use haiku_dav::Filo;
pub use sync::{Rete, Sync};
pub use haiku_testo::{Metrics, Posti, K_ALT, K_CLICK, K_CTRL, K_DEL, K_DOWN, K_LEFT, K_MENU, K_PGDN, K_PGUP, K_RIGHT, K_SHIFT, K_SYS, K_UP, SYS_CERCA, SYS_FONT, SYS_WHEEL};

pub const VIEWS: [&str; 4] = ["Mese", "Settimana", "Giorno", "Agenda"];
pub const MESE: u8 = 0;
pub const SETTIMANA: u8 = 1;
pub const GIORNO: u8 = 2;
pub const AGENDA: u8 = 3;
/// I calendari di partenza: il nome va nel `.ics` come CATEGORIES.
pub const CALS: [&str; 3] = ["Personale", "Lavoro", "Famiglia"];
pub const MONTHS: [&str; 12] = ["gennaio", "febbraio", "marzo", "aprile", "maggio", "giugno", "luglio", "agosto", "settembre", "ottobre", "novembre", "dicembre"];
pub const DAYS: [&str; 7] = ["lunedì", "martedì", "mercoledì", "giovedì", "venerdì", "sabato", "domenica"];
/// Attività senza scadenza.
pub const SENZA: i32 = i32::MIN;

/// Giorni dal 1° gennaio 2000 (un sabato).
pub fn days(y: i32, m: u32, d: u32) -> i32 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((m as i32 + 9) % 12) + 2) / 5 + d as i32 - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 730_425
}

/// Anno, mese e giorno del giorno `n` (`days` al contrario).
pub fn ymd(n: i32) -> (i32, u32, u32) {
    let z = n + 730_425;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + (m <= 2) as i32, m, (doy - (153 * mp + 2) / 5 + 1) as u32)
}

/// Giorno della settimana, lunedì = 0.
pub fn wd(n: i32) -> i32 {
    (n + 5).rem_euclid(7)
}

pub fn month_len(y: i32, m: u32) -> u32 {
    let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    (days(ny, nm, 1) - days(y, m, 1)) as u32
}

/// Lo stesso giorno `k` mesi dopo (o l'ultimo del mese, se è più corto).
pub fn add_months(n: i32, k: i32) -> i32 {
    let (y, m, d) = ymd(n);
    let t = y * 12 + m as i32 - 1 + k;
    let (y, m) = (t.div_euclid(12), t.rem_euclid(12) as u32 + 1);
    days(y, m, d.min(month_len(y, m)))
}

/// «09:05».
pub fn hm(m: u16) -> String {
    format!("{:02}:{:02}", m / 60 % 24, m % 60)
}

/// «lunedì 14 dicembre» (con l'anno se non è `year`).
pub fn day_name(n: i32, year: i32) -> String {
    let (y, m, d) = ymd(n);
    let s = format!("{} {d} {}", DAYS[wd(n) as usize], MONTHS[m as usize - 1]);
    if y == year { s } else { format!("{s} {y}") }
}

/// Prima lettera maiuscola (i nomi dei mesi cominciano con una lettera ASCII).
pub fn cap(s: &str) -> String {
    let mut o = String::from(s);
    o[..1].make_ascii_uppercase();
    o
}

fn low(s: &str) -> String {
    s.to_ascii_lowercase()
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Ev {
    pub uid: String,
    /// Inizio e fine nel fuso `tz`: giorno (`days`), minuti (la fine fino a 1440), e quanti giorni dopo finisce.
    pub day: i32,
    pub from: u16,
    pub to: u16,
    pub span: u16,
    pub all: bool,
    /// Indice in `Cal::books`.
    pub cal: u8,
    pub title: String,
    pub place: String,
    pub note: String,
    /// RRULE («» = non si ripete), i giorni tolti (EXDATE) e, per una ripetizione cambiata, il suo giorno.
    pub rule: String,
    r: Option<rrule::Rule>,
    pub ex: Vec<i32>,
    pub orig: Option<i32>,
    /// Avviso: minuti rispetto all'inizio (negativi = prima).
    pub alarm: Option<i32>,
    /// Attività (VTODO): `day` è la scadenza.
    pub todo: bool,
    pub done: bool,
    pub people: Vec<Person>,
    /// TZID, «Z», o «» (ora di qui).
    pub tz: String,
    pub seq: u32,
    /// Righe del file che qui non si usano, riscritte come sono.
    pub extra: String,
    /// Sul server: indirizzo, versione, e se è cambiato qui.
    pub href: String,
    pub etag: String,
    pub changed: bool,
}

/// Invitato: indirizzo, nome, risposta (indice di `ics::PARTSTAT`), organizzatore.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Person {
    pub addr: String,
    pub name: String,
    pub part: u8,
    pub org: bool,
}

/// Un calendario; `url` «» = solo su questo computer.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Book {
    pub name: String,
    pub url: String,
    pub ctag: String,
    /// L'account (indirizzo) che lo sincronizza.
    pub account: String,
    pub hidden: bool,
}

/// Una ripetizione, in ora di qui.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Occ {
    /// Il giorno nel fuso dell'evento (per cambiare o togliere solo questa).
    pub src: i32,
    pub day: i32,
    pub from: u16,
    pub end: i32,
    pub to: u16,
}

impl Ev {
    pub fn set_rule(&mut self, r: &str) {
        self.rule = r.into();
        self.r = rrule::Rule::parse(r, self.day);
    }

    /// Una ripetizione comincia il giorno `s` (del fuso dell'evento).
    pub fn starts(&self, s: i32) -> bool {
        match &self.r {
            Some(r) => r.on(self.day, s) && !self.ex.contains(&s),
            None => s == self.day,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Hit {
    /// Casella del mese (anche l'intestazione dei giorni nelle viste a ore), giorno del mese a lato.
    Day(i32),
    Mini(i32),
    Connect,
    /// Colonna di un giorno nelle viste a ore: l'ora dal punto.
    Col(i32),
    Ev(usize, i32),
    Row(usize),
    View(u8),
    Go(i32),
    Cal(u8),
    Field(usize),
    Step(usize, i32),
    Done,
    Delete,
    Check(usize),
    Input(usize),
    Find,
    Nothing,
}

pub struct Cal {
    pub evs: Vec<Ev>,
    pub view: u8,
    /// Giorno scelto e ora scelta nelle viste a ore (a passi di mezz'ora).
    pub sel: i32,
    pub min: u16,
    /// Evento scelto (indice in `evs`) e riga scelta nell'Agenda.
    pub pick: Option<usize>,
    pub books: Vec<Book>,
    pub zones: Vec<Zone>,
    /// I miei indirizzi (per gli inviti) e le risorse tolte qui ma non ancora sul server: (calendario, href, etag).
    pub me: Vec<String>,
    pub sync: Sync,
    pub form: Option<Form>,
    /// Il file da scrivere in Documenti (nome, contenuto): lo fa l'app.
    pub export: Option<(String, String)>,
    /// L'evento preso col mouse (indice, giorno), il minuto sotto il puntatore e se si è già mosso.
    grab: Option<(usize, i32)>,
    grab_min: Option<i32>,
    moved: bool,
    pub gone: Vec<(String, String, String)>,
    pub row: usize,
    /// Oggi e adesso (minuti), dalla scrivania o dal kernel.
    pub today: i32,
    pub now: u16,
    pub ed: Option<Edit>,
    /// Cerca: parola, e se ha il fuoco.
    pub find: Option<String>,
    pub finding: bool,
    /// Cerca la disegna il sistema nel titolo (`SYS_CERCA`): niente campo sopra l'Agenda.
    pub cerca: bool,
    pub m: Metrics,
    posti: Posti,
    pub note: String,
    started: bool,
    loaded: bool,
    /// Prima ora a schermo nelle viste a ore, prima riga nell'Agenda; righe a schermo.
    top: i32,
    vis: i32,
    /// Viste a ore: alto della prima ora e altezza di un'ora (per il clic).
    grid: (i32, i32),
    /// Com'era (uid, i suoi eventi) prima dell'ultima eliminazione, per Ctrl+Z.
    undo: Option<(String, Vec<Ev>)>,
    dirty: bool,
    hits: Vec<([i32; 4], Hit)>,
}

impl Default for Cal {
    fn default() -> Self {
        Self::new()
    }
}

impl Cal {
    pub fn new() -> Cal {
        Cal {
            evs: Vec::new(),
            view: MESE,
            sel: 0,
            min: 9 * 60,
            pick: None,
            row: 0,
            today: 0,
            now: 0,
            ed: None,
            find: None,
            finding: false,
            cerca: false,
            books: CALS.iter().map(|n| Book { name: (*n).into(), ..Book::default() }).collect(),
            zones: Vec::new(),
            me: Vec::new(),
            sync: Sync::default(),
            form: None,
            export: None,
            grab: None,
            grab_min: None,
            moved: false,
            gone: Vec::new(),
            m: Metrics::default(),
            posti: Posti::lato(760),
            note: String::new(),
            started: false,
            loaded: false,
            top: 7,
            vis: 1,
            grid: (0, 1),
            undo: None,
            dirty: false,
            hits: Vec::new(),
        }
    }

    pub fn narrow(&self) -> bool {
        self.m.w < 600
    }

    /// Il mese piccolo e i calendari: a fianco, o sopra la vista; non sopra un evento a tutta pagina.
    pub(crate) fn posti(&self) -> Posti {
        self.posti.se(!(self.narrow() && self.ed.is_some()))
    }

    /// Oggi e adesso; la prima volta sceglie oggi.
    pub fn set_now(&mut self, day: i32, min: u16) {
        (self.today, self.now) = (day, min.min(1439));
        if !self.started {
            self.started = true;
            (self.sel, self.min) = (day, (min / 60 * 60).min(23 * 60));
        }
    }

    /// Esempi intorno a oggi, per le anteprime e le prove (il sistema vero parte vuoto).
    pub fn sample(&mut self) {
        if self.loaded || !self.evs.is_empty() {
            return;
        }
        let t = self.today;
        let (y, _, _) = ymd(t);
        let ev = |k: usize, day, from: u16, to: u16, rule: &str, cal, title: &str, place: &str| {
            let mut e = Ev { uid: format!("esempio-{k}@haikuos"), day, from, to, all: from == to, cal, title: title.into(), place: place.into(), ..Ev::default() };
            e.alarm = (!e.all).then_some(0);
            e.set_rule(rule);
            e
        };
        self.evs = alloc::vec![
            ev(1, t, 510, 540, "", 0, "Caffè con Giulia", "Bar Centrale"),
            ev(2, t, 600, 690, "", 1, "Revisione di HaikuOS", "Sala piccola"),
            ev(3, t + 1, 1080, 1140, "FREQ=WEEKLY", 0, "Palestra", ""),
            ev(4, t + 2, 1200, 1320, "", 2, "Cena dai nonni", "Via Roma 12"),
            ev(5, t - 1, 1020, 1080, "FREQ=WEEKLY", 0, "Lezione di chitarra", ""),
            ev(6, t - 2, 0, 0, "", 1, "Consegna della PSP", ""),
            ev(7, t + 3, 540, 780, "", 1, "Laboratorio", "Aula 3"),
            ev(8, t + 5, 0, 0, "FREQ=YEARLY", 2, "Compleanno di Marco", ""),
            ev(9, days(y, 12, 25), 0, 0, "FREQ=YEARLY", 2, "Natale", ""),
        ];
    }

    /// La ripetizione di `evs[i]` che tocca il giorno `n` (di qui).
    pub fn occ(&self, i: usize, n: i32) -> Option<Occ> {
        let e = &self.evs[i];
        if e.todo || e.all {
            let span = if e.todo { 0 } else { e.span as i32 };
            let src = (n - span..=n).rev().find(|&s| self.has(e, s))?;
            return Some(Occ { src, day: src, from: e.from, end: src + span, to: e.to });
        }
        // Il fuso può spostare di un giorno.
        let far = e.span as i32 + 1;
        (n - far..=n + 1).rev().filter(|&s| self.has(e, s)).find_map(|s| {
            let o = self.at(e, s);
            let last = if o.to == 0 && o.end > o.day { o.end - 1 } else { o.end };
            (o.day <= n && n <= last).then_some(o)
        })
    }

    fn has(&self, e: &Ev, s: i32) -> bool {
        e.starts(s) && (e.r.is_none() || !self.evs.iter().any(|x| x.orig == Some(s) && x.uid == e.uid))
    }

    /// La ripetizione che comincia il giorno `s` del suo fuso, in ora di qui.
    fn at(&self, e: &Ev, s: i32) -> Occ {
        if e.all || e.todo {
            return Occ { src: s, day: s, from: e.from, end: s + e.span as i32, to: e.to };
        }
        let (day, from) = zone::local(&self.zones, &e.tz, s, e.from);
        let (mut end, mut to) = zone::local(&self.zones, &e.tz, s + e.span as i32, e.to);
        // La mezzanotte è la fine del giorno prima.
        if to == 0 && end > day {
            (end, to) = (end - 1, 1440);
        }
        Occ { src: s, day, from, end, to }
    }

    /// Ore di `evs[i]` nel giorno `n`: da, a.
    pub fn times(&self, i: usize, n: i32) -> (u16, u16) {
        match self.occ(i, n) {
            Some(o) => (if n == o.day { o.from } else { 0 }, if n == o.end { o.to } else { 1440 }),
            None => (self.evs[i].from, self.evs[i].to),
        }
    }

    /// «09:00–10:30», «Tutto il giorno» o «Attività».
    pub fn when_text(&self, i: usize, n: i32) -> String {
        let e = &self.evs[i];
        match () {
            _ if e.todo => (if e.done { "Fatta" } else { "Da fare" }).into(),
            _ if e.all => "Tutto il giorno".into(),
            _ => {
                let (a, b) = self.times(i, n);
                format!("{}–{}", hm(a), hm(b))
            }
        }
    }

    fn shown(&self, e: &Ev) -> bool {
        self.books.get(e.cal as usize).is_none_or(|b| !b.hidden)
    }

    /// Eventi visibili del giorno `n` (calendari accesi, Cerca), prima quelli di tutto il giorno.
    pub fn of(&self, n: i32) -> Vec<usize> {
        let f = low(self.find.as_deref().unwrap_or(""));
        let mut v: Vec<(bool, u16, usize)> = (0..self.evs.len())
            .filter(|&i| {
                let e = &self.evs[i];
                self.shown(e) && (f.is_empty() || [&e.title, &e.place, &e.note].iter().any(|s| low(s).contains(&*f)))
            })
            .filter_map(|i| self.occ(i, n).map(|_| (!(self.evs[i].all || self.evs[i].todo), self.times(i, n).0, i)))
            .collect();
        v.sort_unstable();
        v.into_iter().map(|x| x.2).collect()
    }

    /// Per il sistema, i prossimi due mesi: (secondi di qui dal 2000, testo). L'ultima cifra dei secondi dice
    /// che farne (`desk::giorno`): 0 nel Foglio del giorno e avvisa, 1 solo nel Foglio, 2 solo avvisa.
    pub fn in_arrivo(&self) -> Vec<(u32, String)> {
        let mut v: Vec<(u32, String)> = Vec::new();
        let secs = |d: i32, m: i64| (d as i64 * 86_400 + m * 60).max(0) as u32;
        let next = |v: &mut Vec<(u32, String)>, t: u32, s: String| {
            if t / 86_400 >= self.today as u32 {
                v.push((t, s));
            }
        };
        for n in self.today..self.today + 62 {
            for i in self.of_all(n) {
                let e = &self.evs[i];
                let Some(o) = self.occ(i, n).filter(|o| o.day == n && !e.done) else { continue };
                let (allday, start) = (e.all || e.todo, if e.all || e.todo { 0 } else { o.from as i64 });
                let gone = !allday && n == self.today && o.from <= self.now;
                let s = if e.place.is_empty() { e.title.clone() } else { format!("{}: {}", e.title, e.place) };
                match e.alarm {
                    // All'inizio: una voce sola (per un giorno intero non suona, come «solo nel Foglio»).
                    Some(0) if !allday && !gone => next(&mut v, secs(n, start), s),
                    Some(a) if a != 0 => {
                        let ring = secs(n, start + a as i64);
                        if ring > secs(self.today, self.now as i64) {
                            let when = if allday { day_name(n, ymd(self.today).0) } else { format!("alle {}", hm(o.from)) };
                            let when = if e.place.is_empty() { when } else { format!("{when} · {}", e.place) };
                            v.push((ring + 2, format!("{}: {when}", e.title)));
                        }
                        if !gone {
                            next(&mut v, secs(n, start) + 1, s);
                        }
                    }
                    _ if !gone => next(&mut v, secs(n, start) + 1, s),
                    _ => {}
                }
            }
            if v.len() >= 40 {
                break;
            }
        }
        v.sort();
        v.truncate(40);
        v
    }

    /// Come `of`, senza Cerca.
    fn of_all(&self, n: i32) -> Vec<usize> {
        (0..self.evs.len()).filter(|&i| self.shown(&self.evs[i]) && self.occ(i, n).is_some()).collect()
    }

    /// Righe dell'Agenda (giorno, evento): le attività senza scadenza, poi due mesi dal giorno scelto; con Cerca
    /// un anno prima e uno dopo.
    pub fn agenda(&self) -> Vec<(i32, usize)> {
        let find = low(self.find.as_deref().unwrap_or(""));
        let (a, b) = if !find.is_empty() { (self.sel - 366, self.sel + 366) } else { (self.sel, self.sel + 62) };
        let undated = (0..self.evs.len()).filter(|&i| {
            let e = &self.evs[i];
            e.todo && e.day == SENZA && !e.done && self.shown(e) && (find.is_empty() || low(&e.title).contains(&*find))
        });
        undated.map(|i| (SENZA, i)).chain((a..b).flat_map(|n| self.of(n).into_iter().map(move |i| (n, i)))).take(300).collect()
    }

    /// Titolo del periodo in corso: «Dicembre 2026», «14 – 20 dicembre 2026», «lunedì 14 dicembre 2026».
    pub fn period(&self) -> String {
        let (y, m, _) = ymd(self.sel);
        match self.view {
            MESE => format!("{} {y}", cap(MONTHS[m as usize - 1])),
            SETTIMANA => {
                let a = self.sel - wd(self.sel);
                let ((y1, m1, d1), (y2, m2, d2)) = (ymd(a), ymd(a + 6));
                match (y1 == y2, m1 == m2) {
                    (_, true) => format!("{d1} – {d2} {} {y2}", MONTHS[m2 as usize - 1]),
                    (true, _) => format!("{d1} {} – {d2} {} {y2}", &MONTHS[m1 as usize - 1][..3], &MONTHS[m2 as usize - 1][..3]),
                    _ => format!("{d1} {} {y1} – {d2} {} {y2}", &MONTHS[m1 as usize - 1][..3], &MONTHS[m2 as usize - 1][..3]),
                }
            }
            GIORNO => day_name(self.sel, i32::MIN),
            _ if self.find.is_some() => "Cerca negli eventi".into(),
            _ => format!("Da {}", day_name(self.sel, ymd(self.today).0)),
        }
    }

    pub fn set_view(&mut self, v: u8) {
        (self.view, self.pick, self.row, self.top) = (v, None, 0, if v == AGENDA { 0 } else { self.top });
    }

    /// Periodo prima (-1), dopo (1) od oggi (0).
    fn go(&mut self, k: i32) {
        self.sel = match (k, self.view) {
            (0, _) => self.today,
            (_, MESE) => add_months(self.sel, k),
            (_, SETTIMANA | AGENDA) => self.sel + 7 * k,
            _ => self.sel + k,
        };
        (self.pick, self.row, self.top) = (None, 0, if self.view == AGENDA { 0 } else { self.top });
    }

    fn arrow(&mut self, b: u32) {
        let (dx, dy) = match b {
            K_LEFT => (-1, 0),
            K_RIGHT => (1, 0),
            K_UP => (0, -1),
            _ => (0, 1),
        };
        match self.view {
            AGENDA => self.row = (self.row as i32 + dy).clamp(0, self.agenda().len().saturating_sub(1) as i32) as usize,
            MESE => self.sel += dx + 7 * dy,
            _ => {
                self.sel += dx;
                self.min = (self.min as i32 + 30 * dy).clamp(0, 1410) as u16;
            }
        }
        if self.view != AGENDA {
            self.pick = None;
        }
    }

    /// Tab: l'evento dopo (o prima) nel giorno scelto.
    fn tab(&mut self, d: i32) {
        if self.view == AGENDA {
            return self.arrow(if d > 0 { K_DOWN } else { K_UP });
        }
        let v = self.of(self.sel);
        self.pick = match self.pick.and_then(|p| v.iter().position(|&i| i == p)) {
            _ if v.is_empty() => None,
            Some(k) => Some(v[(k as i32 + d).rem_euclid(v.len() as i32) as usize]),
            None => Some(v[if d > 0 { 0 } else { v.len() - 1 }]),
        };
    }

    fn start_find(&mut self) {
        self.find.get_or_insert_with(String::new);
        self.finding = true;
        self.set_view(AGENDA);
    }

    /// Invio: apre l'evento scelto; se non c'è ne crea uno (sul telefono dal mese si va al giorno).
    fn enter(&mut self) {
        if self.view == AGENDA {
            if let Some(&(n, i)) = self.agenda().get(self.row) {
                self.open(i, n);
            }
            return;
        }
        match self.pick {
            Some(i) => self.open(i, self.sel),
            None if self.narrow() && self.view == MESE => self.set_view(GIORNO),
            None => self.new_ev(false),
        }
    }

    /// Esc: chiude Cerca; sugli schermi stretti torna al mese.
    fn back(&mut self) -> bool {
        if self.find.is_some() {
            (self.find, self.finding, self.row, self.top) = (None, false, 0, 0);
        } else if self.narrow() && self.view != MESE {
            self.set_view(MESE);
        } else {
            return false;
        }
        true
    }

    pub fn wheel(&mut self, d: i32) {
        match self.view {
            MESE => self.go(-d.signum()),
            _ => self.top = (self.top - d).max(0),
        }
    }

    fn click(&mut self, x: i32, y: i32) {
        let Some(&(_, h)) = self.hits.iter().rev().find(|(r, _)| x >= r[0] && y >= r[1] && x < r[0] + r[2] && y < r[1] + r[3]) else {
            self.finding = false;
            return;
        };
        if !matches!(h, Hit::Find) {
            self.finding = false;
        }
        (self.grab, self.grab_min, self.moved) = (None, None, false);
        if let Hit::Ev(i, n) = h {
            self.grab = Some((i, n));
        }
        match h {
            // Un secondo clic sul giorno scelto crea un evento (sul telefono apre il giorno).
            Hit::Day(n) if n == self.sel && self.pick.is_none() => self.enter(),
            Hit::Day(n) | Hit::Mini(n) => {
                (self.sel, self.pick) = (n, None);
                self.posti.scelto();
            }
            Hit::Col(n) => {
                let m = (((y - self.grid.0) * 60 / self.grid.1.max(1) + self.top * 60) / 30 * 30).clamp(0, 1410) as u16;
                if (n, m) == (self.sel, self.min) && self.pick.is_none() {
                    self.new_ev(false);
                } else {
                    (self.sel, self.min, self.pick) = (n, m, None);
                }
            }
            Hit::Ev(i, n) if self.pick == Some(i) => {
                self.sel = n;
                self.open(i, n);
            }
            Hit::Ev(i, n) => (self.sel, self.pick) = (n, Some(i)),
            Hit::Row(k) if k == self.row => self.enter(),
            Hit::Row(k) => self.row = k,
            Hit::View(v) => self.set_view(v),
            Hit::Go(k) => self.go(k),
            Hit::Cal(c) => self.toggle_book(c as usize),
            Hit::Check(i) => self.check(i),
            Hit::Connect => (self.form, self.ed, self.finding) = (Some(Form::default()), None, false),
            Hit::Input(k) => self.form.iter_mut().for_each(|f| f.at = k),
            Hit::Field(k) => {
                if let Some(ed) = &mut self.ed {
                    ed.at = k;
                }
            }
            Hit::Step(k, d) => {
                if let Some(ed) = &mut self.ed {
                    ed.at = k;
                }
                self.step(d);
            }
            Hit::Done => self.done(),
            Hit::Delete => self.delete(),
            Hit::Find => self.start_find(),
            Hit::Nothing => {}
        }
    }

    /// Un messaggio dalla scrivania o dal kernel: `None` se non lo usa, `Some(true)` se gli
    /// eventi sono cambiati (da salvare).
    pub fn key(&mut self, k: u32) -> Option<bool> {
        self.posti = self.posti();
        if self.posti.key(k, &self.m) {
            return Some(false);
        }
        let used = if k & K_SYS != 0 {
            if k & haiku_orologio::SYS_QUI != 0 {
                haiku_orologio::set_qui(k & 0xFF);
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
                self.wheel(k as u8 as i8 as i32);
            } else {
                self.m.misura(k);
            }
            true
        } else if k & K_MENU != 0 {
            self.note.clear();
            return self.menu(k as u16);
        } else if k & K_CLICK != 0 && k & K_SHIFT != 0 {
            // Trascinamento: se la pressione aveva aperto l'evento, lo richiude.
            if self.grab.is_some() && !self.moved {
                self.ed = None;
            }
            self.drag((k >> 12 & 0xFFF) as i32, (k & 0xFFF) as i32);
            true
        } else if k & K_CLICK != 0 {
            self.note.clear();
            self.click((k >> 12 & 0xFFF) as i32, (k & 0xFFF) as i32);
            true
        } else {
            self.note.clear();
            self.press(k)
        };
        used.then(|| core::mem::take(&mut self.dirty))
    }

    fn press(&mut self, k: u32) -> bool {
        let (ctrl, alt, shift) = (k & K_CTRL != 0, k & K_ALT != 0, k & K_SHIFT != 0);
        let b = k & !(K_CTRL | K_ALT | K_SHIFT);
        let ch = char::from_u32(b).filter(|c| b < K_UP && !c.is_control());
        if self.form.is_some() {
            return self.form_key(b, ch, ctrl, shift);
        }
        if self.ed.is_some() {
            return self.edit_key(b, ch, ctrl, shift);
        }
        if self.finding && !ctrl && !alt && !matches!(b, K_UP | K_DOWN | K_PGUP | K_PGDN) {
            let f = self.find.get_or_insert_with(String::new);
            match (b, ch) {
                (27, _) => (self.find, self.finding) = (None, false),
                (13, _) => self.finding = false,
                (8 | K_PAROLA | K_TUTTO, _) => canc(f, b),
                (_, Some(x)) => f.push(x),
                _ => return false,
            }
            (self.row, self.top) = (0, 0);
            return true;
        }
        match (b, ch.map(|c| c.to_ascii_lowercase())) {
            (_, Some('n')) if ctrl => self.new_ev(shift),
            (_, Some(' ')) if self.picked().is_some_and(|i| self.evs[i].todo) => self.check(self.picked().unwrap_or(0)),
            (_, Some('t')) if ctrl => self.go(0),
            (_, Some('f')) if ctrl => self.start_find(),
            (_, Some('z')) if ctrl => self.restore(),
            (_, Some(d @ '1'..='4')) if alt => self.set_view(d as u8 - b'1'),
            _ if ctrl || alt => return false,
            (K_PGUP, _) => self.go(-1),
            (K_PGDN, _) => self.go(1),
            (K_LEFT | K_RIGHT | K_UP | K_DOWN, _) => self.arrow(b),
            (9, _) => self.tab(if shift { -1 } else { 1 }),
            (13, _) => self.enter(),
            (K_DEL, _) => self.delete(),
            (27 | 8, _) => return self.back(),
            _ => return false,
        }
        true
    }

    /// Voci del ☰ e dei verbi (`declare`).
    pub fn menu(&mut self, id: u16) -> Option<bool> {
        match id {
            1 => self.new_ev(false),
            5 => self.picked().into_iter().for_each(|i| self.check(i)),
            6 => self.new_ev(true),
            2 if self.view == AGENDA || self.pick.is_some() => self.enter(),
            3 => self.delete(),
            4 => self.restore(),
            10..=13 => self.set_view(id as u8 - 10),
            14 => self.go(0),
            15 => self.go(-1),
            16 => self.go(1),
            17 => self.start_find(),
            20..=29 => self.toggle_book(id as usize - 20),
            30 if self.form.is_some() => self.form_save(),
            30 => self.done(),
            31 => (self.ed, self.form) = (None, None),
            7 => self.export_picked(),
            42 => self.name_book(None),
            60..=69 => self.name_book(Some(id as usize - 60)),
            40 => (self.form, self.ed, self.finding) = (Some(Form::default()), None, false),
            41 => (self.sync.wanted, self.sync.new_account) = (true, Some(Default::default())),
            50..=59 => self.disconnect(id as usize - 50),
            _ => return None,
        }
        Some(core::mem::take(&mut self.dirty))
    }

    /// Riga in fondo: l'ultimo avviso, o il prossimo evento di oggi.
    pub fn status(&self) -> String {
        if !self.note.is_empty() {
            return self.note.clone();
        }
        if self.sync.state.contains(':') || self.syncing() {
            return self.sync.state.clone();
        }
        if self.ed.is_some() {
            return "Invio salva, Esc annulla, frecce cambiano i valori".into();
        }
        let next = self.of(self.today).into_iter().filter(|&i| !self.evs[i].all && !self.evs[i].todo).map(|i| (self.times(i, self.today), i)).find(|x| x.0 .1 > self.now);
        match next {
            Some(((a, _), i)) if a <= self.now => format!("Adesso: {}", self.evs[i].title),
            Some(((a, _), i)) => format!("Prossimo: {} {}", hm(a), self.evs[i].title),
            None => "Nessun altro evento oggi".into(),
                }
    }
}
