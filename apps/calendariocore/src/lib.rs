//! Cuore del Calendario come Merkuro e KOrganizer (KDE): viste Mese, Settimana, Giorno e Agenda,
//! eventi con l'ora o per tutto il giorno, luogo, calendari colorati (Personale, Lavoro, Famiglia)
//! che si nascondono, ripetizione (ogni giorno, settimana, mese, anno), Cerca (nella casella del
//! titolo se la disegna il sistema, `SYS_CERCA`), Canc con Ctrl+Z e il
//! mese a lato per spostarsi. Si salva in iCalendar (`.ics`, RFC 5545) come KOrganizer: un `.ics`
//! dell'utente si importa con Apri con. Sugli schermi stretti un foglio alla volta.
//! Disegno a comandi come `haiku-testo`; no_std + alloc, usato da `apps/calendario` (isolata) e
//! dalla scrivania (`desk/src/apps/calendar.rs`).
#![no_std]
extern crate alloc;

mod draw;
mod ics;
#[cfg(test)]
mod tests;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use haiku_testo::{canc, K_PAROLA, K_TUTTO};
pub use haiku_testo::{Metrics, Posti, K_ALT, K_CLICK, K_CTRL, K_DEL, K_DOWN, K_LEFT, K_MENU, K_PGDN, K_PGUP, K_RIGHT, K_SHIFT, K_SYS, K_UP, SYS_CERCA, SYS_FONT, SYS_WHEEL};

pub const VIEWS: [&str; 4] = ["Mese", "Settimana", "Giorno", "Agenda"];
pub const MESE: u8 = 0;
pub const SETTIMANA: u8 = 1;
pub const GIORNO: u8 = 2;
pub const AGENDA: u8 = 3;
/// Calendari: il nome va nel `.ics` come CATEGORIES.
pub const CALS: [&str; 3] = ["Personale", "Lavoro", "Famiglia"];
pub const REPEAT: [&str; 5] = ["Mai", "Ogni giorno", "Ogni settimana", "Ogni mese", "Ogni anno"];
pub const MONTHS: [&str; 12] = ["gennaio", "febbraio", "marzo", "aprile", "maggio", "giugno", "luglio", "agosto", "settembre", "ottobre", "novembre", "dicembre"];
pub const DAYS: [&str; 7] = ["lunedì", "martedì", "mercoledì", "giovedì", "venerdì", "sabato", "domenica"];
/// Campi dell'evento aperto: Titolo, Luogo, Giorno, Tutto il giorno, Dalle, Alle, Calendario, Ripeti.
pub const FIELDS: [&str; 8] = ["Titolo", "Luogo", "Giorno", "Tutto il giorno", "Dalle", "Alle", "Calendario", "Ripeti"];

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
    /// Giorno (`days`), minuti d'inizio e di fine (fine fino a 1440).
    pub day: i32,
    pub from: u16,
    pub to: u16,
    pub all: bool,
    /// Indice in `REPEAT` e in `CALS`.
    pub rep: u8,
    pub cal: u8,
    pub title: String,
    pub place: String,
}

impl Ev {
    /// Vero se l'evento cade nel giorno `n` (ripetizioni comprese).
    pub fn on(&self, n: i32) -> bool {
        if n < self.day {
            return false;
        }
        let (a, b) = (ymd(n), ymd(self.day));
        match self.rep {
            0 => n == self.day,
            1 => true,
            2 => (n - self.day) % 7 == 0,
            3 => a.2 == b.2,
            _ => (a.1, a.2) == (b.1, b.2),
        }
    }

    /// «09:00–10:30» o «Tutto il giorno».
    pub fn hours(&self) -> String {
        if self.all { "Tutto il giorno".into() } else { format!("{}–{}", hm(self.from), hm(self.to)) }
    }
}

/// Evento aperto: copia da cambiare, campo col fuoco, evento di partenza (`None` = nuovo).
pub struct Edit {
    pub e: Ev,
    pub at: usize,
    pub i: Option<usize>,
}

impl Edit {
    fn skip(&self, k: usize) -> bool {
        self.e.all && (k == 4 || k == 5)
    }

    fn move_at(&mut self, d: i32) {
        loop {
            self.at = (self.at as i32 + d).rem_euclid(FIELDS.len() as i32) as usize;
            if !self.skip(self.at) {
                return;
            }
        }
    }

    fn text(&mut self) -> Option<&mut String> {
        match self.at {
            0 => Some(&mut self.e.title),
            1 => Some(&mut self.e.place),
            _ => None,
        }
    }

    /// Frecce su un campo a scelta: giorno, sì/no, ore a passi di 15 minuti (l'inizio sposta
    /// anche la fine), calendario, ripetizione.
    fn step(&mut self, d: i32) {
        let e = &mut self.e;
        match self.at {
            2 => e.day += d,
            3 => e.all = !e.all,
            4 => {
                let len = e.to.saturating_sub(e.from).max(15) as i32;
                let f = (e.from as i32 + 15 * d).clamp(0, 1440 - 15);
                (e.from, e.to) = (f as u16, (f + len).min(1440) as u16);
            }
            5 => e.to = (e.to as i32 + 15 * d).clamp(e.from as i32 + 15, 1440) as u16,
            6 => e.cal = (e.cal as i32 + d).rem_euclid(CALS.len() as i32) as u8,
            7 => e.rep = (e.rep as i32 + d).rem_euclid(REPEAT.len() as i32) as u8,
            _ => {}
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Hit {
    /// Casella del mese (anche l'intestazione dei giorni nelle viste a ore), giorno del mese a lato.
    Day(i32),
    Mini(i32),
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
    /// Calendari nascosti, un bit per calendario.
    pub hide: u8,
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
    /// Ultimo evento eliminato (posto, evento), per Ctrl+Z.
    undo: Option<(usize, Ev)>,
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
            hide: 0,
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

    /// Oggi e adesso; la prima volta sceglie oggi e, senza un calendario salvato, mette gli esempi.
    pub fn set_now(&mut self, day: i32, min: u16) {
        (self.today, self.now) = (day, min.min(1439));
        if !self.started {
            self.started = true;
            (self.sel, self.min) = (day, (min / 60 * 60).min(23 * 60));
            if !self.loaded && self.evs.is_empty() {
                self.sample();
            }
        }
    }

    /// Esempi intorno a oggi, come un calendario già usato.
    fn sample(&mut self) {
        let t = self.today;
        let (y, _, _) = ymd(t);
        let ev = |k: usize, day, from: u16, to: u16, rep, cal, title: &str, place: &str| Ev {
            uid: format!("esempio-{k}@haikuos"),
            day,
            from,
            to,
            all: from == to,
            rep,
            cal,
            title: title.into(),
            place: place.into(),
        };
        self.evs = alloc::vec![
            ev(1, t, 510, 540, 0, 0, "Caffè con Giulia", "Bar Centrale"),
            ev(2, t, 600, 690, 0, 1, "Revisione di HaikuOS", "Sala piccola"),
            ev(3, t + 1, 1080, 1140, 2, 0, "Palestra", ""),
            ev(4, t + 2, 1200, 1320, 0, 2, "Cena dai nonni", "Via Roma 12"),
            ev(5, t - 1, 1020, 1080, 2, 0, "Lezione di chitarra", ""),
            ev(6, t - 2, 0, 0, 0, 1, "Consegna della PSP", ""),
            ev(7, t + 3, 540, 780, 0, 1, "Laboratorio", "Aula 3"),
            ev(8, t + 5, 0, 0, 4, 2, "Compleanno di Marco", ""),
            ev(9, days(y, 12, 25), 0, 0, 4, 2, "Natale", ""),
        ];
    }

    /// Eventi visibili del giorno `n` (calendari accesi, Cerca), prima quelli di tutto il giorno.
    pub fn of(&self, n: i32) -> Vec<usize> {
        let f = low(self.find.as_deref().unwrap_or(""));
        let mut v: Vec<usize> = (0..self.evs.len())
            .filter(|&i| {
                let e = &self.evs[i];
                self.hide >> e.cal & 1 == 0 && e.on(n) && (f.is_empty() || low(&e.title).contains(&*f) || low(&e.place).contains(&*f))
            })
            .collect();
        v.sort_by_key(|&i| (!self.evs[i].all, self.evs[i].from, self.evs[i].to));
        v
    }

    /// I prossimi eventi per il sistema (secondi di qui dal 2000, «Titolo: luogo»): il Foglio del
    /// giorno li mostra e avvisa quando cominciano. Alle 0:00 quelli che durano tutto il giorno.
    pub fn in_arrivo(&self) -> Vec<(u32, String)> {
        let mut v = Vec::new();
        for n in self.today..self.today + 62 {
            let da = v.len();
            for e in self.evs.iter().filter(|e| self.hide >> e.cal & 1 == 0 && (e.all || n > self.today || e.from > self.now) && e.on(n)) {
                let s = if e.place.is_empty() { e.title.clone() } else { format!("{}: {}", e.title, e.place) };
                v.push((n.max(0) as u32 * 86_400 + if e.all { 0 } else { e.from as u32 * 60 }, s));
            }
            v[da..].sort();
            if v.len() >= 32 {
                break;
            }
        }
        v.truncate(32);
        v
    }

    /// Righe dell'Agenda (giorno, evento): due mesi dal giorno scelto; con Cerca un anno prima e
    /// uno dopo.
    pub fn agenda(&self) -> Vec<(i32, usize)> {
        let (a, b) = if self.find.as_deref().is_some_and(|f| !f.is_empty()) { (self.sel - 366, self.sel + 366) } else { (self.sel, self.sel + 62) };
        (a..b).flat_map(|n| self.of(n).into_iter().map(move |i| (n, i))).take(300).collect()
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

    /// Nuovo evento nel giorno scelto (all'ora scelta nelle viste a ore, se no alle 9).
    fn new_ev(&mut self) {
        let from = if matches!(self.view, SETTIMANA | GIORNO) { self.min } else { 9 * 60 };
        let uid = format!("{}-{}-{}@haikuos", self.today as i64 * 1440 + self.now as i64, self.sel, self.evs.len());
        let e = Ev { uid, day: self.sel, from, to: (from + 60).min(1440), ..Ev::default() };
        (self.ed, self.finding) = (Some(Edit { e, at: 0, i: None }), false);
    }

    fn open(&mut self, i: usize) {
        if let Some(e) = self.evs.get(i) {
            (self.ed, self.pick, self.finding) = (Some(Edit { e: e.clone(), at: 0, i: Some(i) }), Some(i), false);
        }
    }

    /// Fatto: senza titolo l'evento resta aperto.
    fn done(&mut self) {
        let Some(ed) = self.ed.take() else { return };
        if ed.e.title.trim().is_empty() {
            self.note = "Scrivi un titolo".into();
            self.ed = Some(ed);
            return;
        }
        let e = ed.e;
        self.sel = e.day;
        let i = match ed.i.filter(|&i| i < self.evs.len()) {
            Some(i) => {
                self.evs[i] = e;
                i
            }
            None => {
                self.evs.push(e);
                self.evs.len() - 1
            }
        };
        (self.pick, self.dirty) = (Some(i), true);
    }

    /// Canc: elimina l'evento scelto (o quello aperto); Ctrl+Z lo rimette.
    fn delete(&mut self) {
        let i = match &self.ed {
            Some(ed) => ed.i,
            None if self.view == AGENDA => self.agenda().get(self.row).map(|r| r.1),
            None => self.pick,
        };
        let Some(i) = i.filter(|&i| i < self.evs.len()) else { return };
        let e = self.evs.remove(i);
        self.note = format!("Eliminato «{}»: Ctrl+Z lo rimette", e.title);
        (self.undo, self.pick, self.ed, self.dirty) = (Some((i, e)), None, None, true);
    }

    fn restore(&mut self) {
        if let Some((i, e)) = self.undo.take() {
            let i = i.min(self.evs.len());
            self.sel = e.day;
            self.evs.insert(i, e);
            (self.pick, self.dirty) = (Some(i), true);
        }
    }

    fn start_find(&mut self) {
        self.find.get_or_insert_with(String::new);
        self.finding = true;
        self.set_view(AGENDA);
    }

    /// Invio: apre l'evento scelto; se non c'è ne crea uno (sul telefono dal mese si va al giorno).
    fn enter(&mut self) {
        if self.view == AGENDA {
            if let Some(&(_, i)) = self.agenda().get(self.row) {
                self.open(i);
            }
            return;
        }
        match self.pick {
            Some(i) => self.open(i),
            None if self.narrow() && self.view == MESE => self.set_view(GIORNO),
            None => self.new_ev(),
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
                    self.new_ev();
                } else {
                    (self.sel, self.min, self.pick) = (n, m, None);
                }
            }
            Hit::Ev(i, n) if self.pick == Some(i) => {
                self.sel = n;
                self.open(i);
            }
            Hit::Ev(i, n) => (self.sel, self.pick) = (n, Some(i)),
            Hit::Row(k) if k == self.row => self.enter(),
            Hit::Row(k) => self.row = k,
            Hit::View(v) => self.set_view(v),
            Hit::Go(k) => self.go(k),
            Hit::Cal(c) => self.hide ^= 1 << c,
            Hit::Field(k) => {
                if let Some(ed) = &mut self.ed {
                    ed.at = k;
                }
            }
            Hit::Step(k, d) => {
                if let Some(ed) = &mut self.ed {
                    ed.at = k;
                    ed.step(d);
                }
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
            if k & SYS_CERCA != 0 {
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
            (_, Some('n')) if ctrl => self.new_ev(),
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

    /// Tasti con un evento aperto: Tab e frecce su e giù tra i campi, destra e sinistra (e lo
    /// spazio) cambiano i valori, Invio salva, Esc annulla, Ctrl+Canc elimina.
    fn edit_key(&mut self, b: u32, ch: Option<char>, ctrl: bool, shift: bool) -> bool {
        match b {
            13 => self.done(),
            27 => self.ed = None,
            K_DEL if ctrl => self.delete(),
            _ => {
                let Some(ed) = &mut self.ed else { return false };
                let text = ed.at < 2;
                match (b, ch) {
                    (9, _) => ed.move_at(if shift { -1 } else { 1 }),
                    (K_UP, _) => ed.move_at(-1),
                    (K_DOWN, _) => ed.move_at(1),
                    (K_LEFT, _) => ed.step(-1),
                    (K_RIGHT, _) => ed.step(1),
                    (8, _) => _ = ed.text().map(String::pop),
                    (_, Some(' ')) if !text => ed.step(1),
                    (_, Some(c)) if text && !ctrl => _ = ed.text().map(|t| t.push(c)),
                    _ => return false,
                }
            }
        }
        true
    }

    /// Voci del ☰ e dei verbi (`declare`).
    pub fn menu(&mut self, id: u16) -> Option<bool> {
        match id {
            1 => self.new_ev(),
            2 if self.view == AGENDA || self.pick.is_some() => self.enter(),
            3 => self.delete(),
            4 => self.restore(),
            10..=13 => self.set_view(id as u8 - 10),
            14 => self.go(0),
            15 => self.go(-1),
            16 => self.go(1),
            17 => self.start_find(),
            20..=22 => self.hide ^= 1 << (id - 20),
            30 => self.done(),
            31 => self.ed = None,
            _ => return None,
        }
        Some(core::mem::take(&mut self.dirty))
    }

    /// Riga in fondo: l'ultimo avviso, o il prossimo evento di oggi.
    pub fn status(&self) -> String {
        if !self.note.is_empty() {
            return self.note.clone();
        }
        if self.ed.is_some() {
            return "Invio salva, Esc annulla, frecce cambiano i valori".into();
        }
        match self.of(self.today).into_iter().map(|i| &self.evs[i]).find(|e| !e.all && e.to > self.now) {
            Some(e) if e.from <= self.now => format!("Adesso: {}", e.title),
            Some(e) => format!("Prossimo: {} {}", hm(e.from), e.title),
            None => "Nessun altro evento oggi".into(),
        }
    }
}
