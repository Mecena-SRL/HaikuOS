//! Cuore dell'Orologio come GNOME Orologi (e KClock di KDE): Mondo con l'ora di qui in grande e
//! le città scelte (giorno, differenza, giorno o notte), Sveglie (ora, giorni, nome, rimando,
//! interruttore), Cronometro coi giri, Timer anche più d'uno con le durate pronte. Sveglie e timer
//! si dicono al sistema (record 7 della dichiarazione), che avvisa anche a Orologio chiuso.
//! Disegno a comandi come `haiku-testo`; no_std + alloc, usato da `apps/orologio` (isolata) e
//! dalla scrivania (`desk/src/apps/clock.rs`).
#![no_std]
extern crate alloc;

mod draw;
#[cfg(test)]
mod tests;

use core::sync::atomic::{AtomicI32, AtomicU8, Ordering::Relaxed};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use haiku_testo::{canc, K_PAROLA, K_TUTTO};
pub use haiku_testo::{Metrics, K_ALT, K_CLICK, K_CTRL, K_DEL, K_DOWN, K_END, K_HOME, K_LEFT, K_MENU, K_PGDN, K_PGUP, K_RIGHT, K_SHIFT, K_SYS, K_UP, SYS_FONT, SYS_RIGA, SYS_WHEEL};

pub const VIEWS: [&str; 4] = ["Mondo", "Sveglie", "Cronometro", "Timer"];
/// Giorni della settimana da lunedì (riga Ripeti, bit 0 = lunedì).
pub const DAYS: [&str; 7] = ["lun", "mar", "mer", "gio", "ven", "sab", "dom"];
const DAYS_LONG: [&str; 7] = ["lunedì", "martedì", "mercoledì", "giovedì", "venerdì", "sabato", "domenica"];
const MONTHS: [&str; 12] = ["gennaio", "febbraio", "marzo", "aprile", "maggio", "giugno", "luglio", "agosto", "settembre", "ottobre", "novembre", "dicembre"];
/// Durate pronte dei timer, in minuti.
pub const PRESETS: [u32; 9] = [1, 2, 3, 5, 10, 15, 30, 45, 60];
/// Minuti di rimando delle sveglie.
const SNOOZE: [u8; 5] = [5, 10, 15, 20, 30];
pub const FIELDS: [&str; 4] = ["Ora", "Ripeti", "Nome", "Rimanda"];

/// Città: nome, paese, minuti dall'ora di Greenwich d'inverno, regola dell'ora legale
/// (0 nessuna, 1 Europa, 2 Stati Uniti e Canada, 3 Australia, 4 Nuova Zelanda).
pub struct City {
    pub name: &'static str,
    pub land: &'static str,
    pub off: i16,
    pub dst: u8,
}

const fn city(name: &'static str, land: &'static str, off: i16, dst: u8) -> City {
    City { name, land, off, dst }
}

/// La prima è il fuso di partenza.
pub const CITIES: [City; 40] = [
    city("Roma", "Italia", 60, 1),
    city("Londra", "Regno Unito", 0, 1),
    city("Dublino", "Irlanda", 0, 1),
    city("Lisbona", "Portogallo", 0, 1),
    city("Reykjavík", "Islanda", 0, 0),
    city("Parigi", "Francia", 60, 1),
    city("Madrid", "Spagna", 60, 1),
    city("Berlino", "Germania", 60, 1),
    city("Amsterdam", "Paesi Bassi", 60, 1),
    city("Zurigo", "Svizzera", 60, 1),
    city("Lagos", "Nigeria", 60, 0),
    city("Atene", "Grecia", 120, 1),
    city("Helsinki", "Finlandia", 120, 1),
    city("Johannesburg", "Sudafrica", 120, 0),
    city("Istanbul", "Turchia", 180, 0),
    city("Mosca", "Russia", 180, 0),
    city("Nairobi", "Kenya", 180, 0),
    city("Dubai", "Emirati Arabi Uniti", 240, 0),
    city("Nuova Delhi", "India", 330, 0),
    city("Bangkok", "Thailandia", 420, 0),
    city("Giacarta", "Indonesia", 420, 0),
    city("Pechino", "Cina", 480, 0),
    city("Hong Kong", "Cina", 480, 0),
    city("Singapore", "Singapore", 480, 0),
    city("Tokyo", "Giappone", 540, 0),
    city("Seul", "Corea del Sud", 540, 0),
    city("Sydney", "Australia", 600, 3),
    city("Auckland", "Nuova Zelanda", 720, 4),
    city("Honolulu", "Stati Uniti", -600, 0),
    city("Anchorage", "Stati Uniti", -540, 2),
    city("Los Angeles", "Stati Uniti", -480, 2),
    city("Vancouver", "Canada", -480, 2),
    city("Denver", "Stati Uniti", -420, 2),
    city("Città del Messico", "Messico", -360, 0),
    city("Chicago", "Stati Uniti", -360, 2),
    city("New York", "Stati Uniti", -300, 2),
    city("Toronto", "Canada", -300, 2),
    city("Bogotà", "Colombia", -300, 0),
    city("San Paolo", "Brasile", -180, 0),
    city("Buenos Aires", "Argentina", -180, 0),
];

/// Ora legale: (mese, quale domenica (5 = l'ultima), ora) d'inizio in ora solare e di fine in ora
/// legale della città; in Europa le ore sono di Greenwich.
const RULES: [[u8; 6]; 4] = [[3, 5, 1, 10, 5, 1], [3, 2, 2, 11, 1, 2], [10, 1, 2, 4, 1, 3], [9, 5, 2, 4, 1, 3]];

/// Giorni dal 1° gennaio 2000.
pub fn days(y: i32, m: u32, d: u32) -> i32 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((m as i32 + 9) % 12) + 2) / 5 + d as i32 - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 730_425
}

/// Anno, mese e giorno dai giorni dal 2000.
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

/// Giorno della settimana, 0 = lunedì (il 1° gennaio 2000 era sabato).
pub fn wd(n: i32) -> usize {
    (n + 5).rem_euclid(7) as usize
}

fn dim(y: i32, m: u32) -> u32 {
    match m {
        2 => 28 + (y % 4 == 0 && (y % 100 != 0 || y % 400 == 0)) as u32,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Giorno del mese della domenica `n` (5 = l'ultima).
fn sunday(y: i32, m: u32, n: u8) -> u32 {
    if n == 5 {
        dim(y, m) - (wd(days(y, m, dim(y, m))) as u32 + 1) % 7
    } else {
        1 + (6 - wd(days(y, m, 1)) as u32) % 7 + 7 * (n as u32 - 1)
    }
}

impl City {
    /// La variabile `TZ` dei programmi (il segno di POSIX è al contrario).
    pub fn posix(&self) -> String {
        let z = |m: i32| {
            let (s, a) = (if m < 0 { '-' } else { '+' }, m.abs());
            (format!("<{s}{:02}{:02}>", a / 60, a % 60), format!("{}{}:{:02}", if m < 0 { '+' } else { '-' }, a / 60, a % 60))
        };
        let (n, v) = z(self.off as i32);
        let Some(r) = RULES.get((self.dst as usize).wrapping_sub(1)) else { return n + &v };
        // Le ore della regola europea sono di Greenwich, le altre di qui.
        let h = |h: u8, piu: i32| if self.dst == 1 { h as i32 + (self.off as i32 + piu) / 60 } else { h as i32 };
        format!("{n}{v}{},M{}.{}.0/{},M{}.{}.0/{}", z(self.off as i32 + 60).0, r[0], r[1], h(r[2], 0), r[3], r[4], h(r[5], 60))
    }

    /// Secondi da aggiungere all'ora di Greenwich `u` (secondi dal 2000) per avere quella della città.
    pub fn offset(&self, u: i64) -> i64 {
        let std = self.off as i64 * 60;
        let Some(r) = RULES.get((self.dst as usize).wrapping_sub(1)) else { return std };
        let y = ymd(u.div_euclid(86_400) as i32).0;
        let at = |m: u8, n: u8, h: u8, off: i64| days(y, m as u32, sunday(y, m as u32, n)) as i64 * 86_400 + h as i64 * 3600 - if self.dst == 1 { 0 } else { off };
        let (a, b) = (at(r[0], r[1], r[2], std), at(r[3], r[4], r[5], std + 3600));
        std + if a < b { a <= u && u < b } else { u >= a || u < b } as i64 * 3600
    }
}

/// La città di qui (indice di `CITIES`: il fuso scelto nelle Impostazioni) e lo spostamento dell'orologio
/// chiesto dall'utente, in secondi, che il kernel scrive nell'orologio della macchina.
static QUI: AtomicU8 = AtomicU8::new(0);
/// `K_SYS | SYS_QUI | città`: il fuso scelto, per chi gira isolato e ha il suo `QUI`.
pub const SYS_QUI: u32 = 1 << 29;
pub static SHIFT: AtomicI32 = AtomicI32::new(0);

pub fn set_qui(i: u32) {
    QUI.store(i.min(CITIES.len() as u32 - 1) as u8, Relaxed);
}
pub fn qui() -> &'static City {
    &CITIES[QUI.load(Relaxed) as usize]
}

/// Ora di Greenwich dall'ora di qui (secondi dal 2000).
pub fn utc(here: i64) -> i64 {
    let c = qui();
    here - c.offset(here - c.off as i64 * 60)
}

/// «07:30» dai secondi.
pub fn hm(s: i64) -> String {
    let s = s.rem_euclid(86_400);
    format!("{:02}:{:02}", s / 3600, s / 60 % 60)
}

/// Cronometro: «mm:ss,d», con le ore davanti quando servono.
pub fn watch(ms: u32) -> String {
    let (s, d) = (ms / 1000, ms % 1000 / 100);
    match s / 3600 {
        0 => format!("{:02}:{:02},{d}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02},{d}", s / 60 % 60, s % 60),
    }
}

/// Timer: «mm:ss» o «h:mm:ss».
pub fn clock(s: u32) -> String {
    match s / 3600 {
        0 => format!("{:02}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

/// «1 ora e 30 minuti».
pub fn span(s: u32) -> String {
    let mut v: Vec<String> = Vec::new();
    for (n, one, many) in [(s / 3600, "ora", "ore"), (s / 60 % 60, "minuto", "minuti"), (s % 60, "secondo", "secondi")] {
        if n > 0 {
            v.push(format!("{n} {}", if n == 1 { one } else { many }));
        }
    }
    v.join(" e ")
}

/// «6 ore indietro», «4 ore e 30 avanti», «stessa ora».
fn diff(min: i64) -> String {
    let (h, m, way) = (min.abs() / 60, min.abs() % 60, if min > 0 { "avanti" } else { "indietro" });
    match (h, m) {
        (0, 0) => "stessa ora".into(),
        (0, m) => format!("{m} minuti {way}"),
        (h, m) => format!("{h} {}{} {way}", if h == 1 { "ora" } else { "ore" }, if m > 0 { format!(" e {m}") } else { String::new() }),
    }
}

/// Giorni di una sveglia: «Ogni giorno», «Dal lunedì al venerdì», «Una volta», «lun, mer, ven».
pub fn repeat(d: u8) -> String {
    match d & 0x7F {
        0 => "Una volta".into(),
        0x7F => "Ogni giorno".into(),
        0x1F => "Dal lunedì al venerdì".into(),
        0x60 => "Sabato e domenica".into(),
        d => DAYS.iter().enumerate().filter(|(i, _)| d >> i & 1 != 0).map(|(_, s)| *s).collect::<Vec<_>>().join(", "),
    }
}

/// Minuscole senza accenti, per cercare le città.
fn fold(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'à' | 'á' => 'a',
            'è' | 'é' => 'e',
            'ì' | 'í' => 'i',
            'ò' | 'ó' => 'o',
            'ù' | 'ú' => 'u',
            c => c,
        })
        .collect()
}

/// Ora della sveglia scritta: «7:30», «07.30», «730», «7».
fn parse_hm(s: &str) -> Option<u16> {
    let s = s.trim();
    let n = |t: &str| t.trim().parse::<u16>().ok();
    let (h, m) = match s.split_once([':', '.']) {
        Some((h, m)) => (n(h)?, n(m)?),
        None if s.len() > 2 && s.bytes().all(|b| b.is_ascii_digit()) => (n(&s[..s.len() - 2])?, n(&s[s.len() - 2..])?),
        None => (n(s)?, 0),
    };
    (h < 24 && m < 60).then_some(h * 60 + m)
}

/// Durata scritta: «7» minuti, «1:30» minuti e secondi, «1:00:00» ore, minuti e secondi.
fn parse_span(s: &str) -> Option<u32> {
    let p: Vec<u32> = s.trim().split([':', '.']).map(|x| x.trim().parse().ok()).collect::<Option<_>>()?;
    let t = match p[..] {
        [m] => m * 60,
        [m, s] if s < 60 => m * 60 + s,
        [h, m, s] if m < 60 && s < 60 => h * 3600 + m * 60 + s,
        _ => return None,
    };
    (1..=24 * 3600).contains(&t).then_some(t)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Alarm {
    /// Minuto del giorno.
    pub at: u16,
    /// Giorni: bit 0 lunedì … bit 6 domenica; 0 = una volta sola.
    pub days: u8,
    pub on: bool,
    pub name: String,
    /// Minuti di rimando.
    pub snooze: u8,
    /// Suona a quest'ora (secondi di qui dal 2000; 0 = no): dopo «Rimanda», e la sveglia d'una
    /// volta (così, passata a Orologio chiuso, si spegne invece di suonare il giorno dopo).
    pub again: u32,
}

impl Alarm {
    /// Accesa e d'una volta: la prossima volta che arriva la sua ora.
    fn arm(&mut self, now: u32) {
        let t = now / 86_400 * 86_400 + self.at as u32 * 60;
        self.again = if !self.on || self.days != 0 { 0 } else if t > now { t } else { t + 86_400 };
    }

    /// «Sveglia delle 07:30: Lavoro», per l'avviso del sistema.
    fn text(&self) -> String {
        let t = format!("Sveglia delle {}", hm(self.at as i64 * 60));
        if self.name.is_empty() { t } else { format!("{t}: {}", self.name) }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Timer {
    /// Durata in secondi.
    pub dur: u32,
    pub name: String,
    /// In corsa: quando finisce (secondi di qui dal 2000), se no 0.
    pub end: u32,
    /// Fermo: secondi che mancano.
    pub left: u32,
}

impl Timer {
    /// Il nome o la durata: «Pasta», «5 minuti».
    pub fn title(&self) -> String {
        if self.name.is_empty() { span(self.dur) } else { self.name.clone() }
    }
}

/// Cosa suona: la sveglia o il timer `n`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ring {
    Alarm(usize),
    Timer(usize),
}

/// Modulo della sveglia: quella che si modifica (o nuova), i campi, il campo e il giorno scelti.
#[derive(Clone, Debug)]
pub struct Edit {
    pub i: Option<usize>,
    pub time: String,
    pub days: u8,
    pub name: String,
    pub snooze: u8,
    pub at: usize,
    pub day: usize,
}

enum Undo {
    City(usize, usize),
    Alarm(usize, Alarm),
    Timer(usize, Timer),
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hit {
    View(usize),
    Row(usize),
    Switch(usize),
    Play(usize),
    Reset(usize),
    Preset(usize),
    Custom,
    Add,
    Main,
    Side,
    Field(usize),
    Nudge(i32),
    Day(usize),
    Snooze,
    Done,
    Cancel,
    Delete,
    Stop,
    Later,
}

pub struct Orologio {
    pub m: Metrics,
    /// Le viste sono salite nell'intestazione (barra unica, `SYS_RIGA`).
    pub su: bool,
    /// Vista: 0 Mondo, 1 Sveglie, 2 Cronometro, 3 Timer.
    pub view: usize,
    /// Adesso: millisecondi del sistema e secondi di qui dal 2000.
    pub ms: u32,
    pub now: u32,
    /// Città scelte (indici in `CITIES`).
    pub cities: Vec<usize>,
    pub alarms: Vec<Alarm>,
    pub timers: Vec<Timer>,
    /// Cronometro: avvio (ms) se corre, tempo messo da parte, tempo totale a ogni giro.
    pub sw_at: Option<u32>,
    pub sw_acc: u32,
    pub laps: Vec<u32>,
    /// Riga scelta per vista (città, sveglia, giro, timer).
    pub sel: [usize; 4],
    pub ring: Option<Ring>,
    pub ed: Option<Edit>,
    /// Aggiungi città: il testo cercato e la riga scelta.
    pub pick: Option<String>,
    pub pick_sel: usize,
    /// Nuovo timer: le durate pronte anche con dei timer, quella scritta, quella scelta (9 = scritta).
    pub adding: bool,
    pub custom: String,
    pub pre: usize,
    pub note: String,
    /// Dati cambiati da salvare.
    pub dirty: bool,
    /// Prima riga e righe visibili delle liste (4 = città da aggiungere).
    top: [usize; 5],
    vis: [usize; 5],
    undo: Option<Undo>,
    hits: Vec<([i32; 4], Hit)>,
    /// Ultimo minuto in cui si sono guardate le sveglie.
    checked: u32,
}

impl Default for Orologio {
    fn default() -> Self {
        Self::new()
    }
}

impl Orologio {
    pub fn new() -> Orologio {
        Orologio {
            m: Metrics::default(),
            su: false,
            view: 0,
            ms: 0,
            now: 0,
            cities: Vec::new(),
            alarms: Vec::new(),
            timers: Vec::new(),
            sw_at: None,
            sw_acc: 0,
            laps: Vec::new(),
            sel: [0; 4],
            ring: None,
            ed: None,
            pick: None,
            pick_sel: 0,
            adding: false,
            custom: String::new(),
            pre: 3,
            note: String::new(),
            dirty: false,
            top: [0; 5],
            vis: [1; 5],
            undo: None,
            hits: Vec::new(),
            checked: 0,
        }
    }

    /// Le città d'esempio di un Orologio nuovo, come in GNOME: qualcuna lontana.
    pub fn sample(&mut self) {
        self.cities = ["Londra", "New York", "Tokyo"].iter().filter_map(|n| CITIES.iter().position(|c| c.name == *n)).collect();
    }

    /// Adesso: ms del sistema, giorni dal 2000 e secondi del giorno, ora di qui. Vero se cambia
    /// quello che si vede (si ridisegna).
    pub fn set_now(&mut self, ms: u32, day: i32, day_s: u32) -> bool {
        let before = self.stamp();
        self.ms = ms;
        self.now = (day as i64 * 86_400 + day_s as i64).clamp(0, u32::MAX as i64) as u32;
        self.check() | (self.stamp() != before)
    }

    /// Cambia con quello che si vede: mezzi secondi di quello che suona, decimi del cronometro,
    /// secondi dei timer, minuti.
    fn stamp(&self) -> u32 {
        match self.view {
            _ if self.ring.is_some() => self.ms / 500,
            2 if self.sw_at.is_some() => self.ms / 100,
            3 if self.timers.iter().any(|t| t.end != 0) => self.now,
            _ => self.now / 60,
        }
    }

    /// Timer finiti e sveglie arrivate: suonano. Vero se comincia a suonare qualcosa.
    fn check(&mut self) -> bool {
        let now = self.now;
        // Finiti da più di un minuto (a Orologio chiuso: l'ha detto il sistema): pronti di nuovo.
        for t in self.timers.iter_mut().filter(|t| t.end != 0 && t.end + 60 < now) {
            (t.end, t.left) = (0, t.dur);
            self.dirty = true;
        }
        for a in self.alarms.iter_mut().filter(|a| a.again != 0 && a.again / 60 + 2 <= now / 60) {
            a.again = 0;
            a.on &= a.days != 0;
            self.dirty = true;
        }
        if let (None, Some(i)) = (self.ring, self.timers.iter().position(|t| t.end != 0 && t.end <= now)) {
            self.ring = Some(Ring::Timer(i));
            return true;
        }
        let min = now / 60;
        if min == self.checked {
            return false;
        }
        self.checked = min;
        let (day, m) = ((min / 1440) as i32, (min % 1440) as u16);
        let due = self.alarms.iter().position(|a| (a.on && a.at == m && a.days >> wd(day) & 1 != 0) || (a.again != 0 && a.again / 60 <= min));
        // Quella che suona e non è stata fermata lascia il posto.
        let Some(i) = due.filter(|&i| self.ring != Some(Ring::Alarm(i))) else { return false };
        self.stop();
        self.ring = Some(Ring::Alarm(i));
        true
    }

    /// Ferma quello che suona: il timer torna pronto, la sveglia d'una volta si spegne.
    fn stop(&mut self) {
        match self.ring.take() {
            Some(Ring::Timer(i)) => {
                if let Some(t) = self.timers.get_mut(i) {
                    (t.end, t.left) = (0, t.dur);
                }
            }
            Some(Ring::Alarm(i)) => {
                if let Some(a) = self.alarms.get_mut(i) {
                    a.again = 0;
                    a.on &= a.days != 0;
                }
            }
            None => return,
        }
        self.dirty = true;
    }

    /// Sveglia: suona di nuovo fra i minuti del rimando. Timer: riparte da capo.
    fn later(&mut self) {
        match self.ring.take() {
            Some(Ring::Alarm(i)) => {
                let a = &mut self.alarms[i];
                a.again = self.now / 60 * 60 + a.snooze as u32 * 60;
                self.note = format!("Suona di nuovo alle {}", hm(a.again as i64));
            }
            Some(Ring::Timer(i)) => self.timers[i].end = self.now + self.timers[i].dur,
            None => return,
        }
        self.dirty = true;
    }

    // Cronometro.

    pub fn sw(&self) -> u32 {
        self.sw_acc + self.sw_at.map_or(0, |s| self.ms.wrapping_sub(s))
    }

    /// Tempo del giro `i`.
    fn lap(&self, i: usize) -> u32 {
        self.laps[i] - if i > 0 { self.laps[i - 1] } else { 0 }
    }

    /// Avvia, Pausa, Riprendi.
    fn sw_main(&mut self) {
        match self.sw_at.take() {
            Some(s) => self.sw_acc += self.ms.wrapping_sub(s),
            None => self.sw_at = Some(self.ms),
        }
    }

    /// Giro se corre, Azzera se è fermo.
    fn sw_side(&mut self) {
        if self.sw_at.is_some() {
            self.laps.push(self.sw());
        } else {
            (self.sw_acc, self.laps) = (0, Vec::new());
        }
    }

    // Timer.

    /// Secondi che mancano.
    pub fn left(&self, t: &Timer) -> u32 {
        if t.end != 0 { t.end.saturating_sub(self.now) } else { t.left }
    }

    fn new_timer(&mut self, s: u32, name: &str) {
        self.timers.push(Timer { dur: s, name: name.trim().into(), end: self.now + s, left: s });
        (self.sel[3], self.adding, self.custom) = (self.timers.len() - 1, false, String::new());
        self.reveal(3);
        self.dirty = true;
    }

    /// Avvia, Pausa, Riprendi il timer `i`.
    fn play(&mut self, i: usize) {
        let now = self.now;
        if let Some(t) = self.timers.get_mut(i) {
            if t.end != 0 {
                (t.left, t.end) = (t.end.saturating_sub(now), 0);
            } else {
                t.end = now + t.left.max(1);
            }
            self.dirty = true;
        }
    }

    /// Un minuto in più al timer `i` (GNOME Orologi).
    fn more(&mut self, i: usize) {
        if let Some(t) = self.timers.get_mut(i) {
            (t.dur, t.left) = (t.dur + 60, t.left + 60);
            if t.end != 0 {
                t.end += 60;
            }
            self.dirty = true;
        }
    }

    fn reset(&mut self, i: usize) {
        if let Some(t) = self.timers.get_mut(i) {
            (t.end, t.left) = (0, t.dur);
            self.dirty = true;
        }
    }

    // Sveglie.

    fn new_alarm(&mut self) {
        let next = (self.now / 60 % 1440 + 60) / 60 * 60;
        self.ed = Some(Edit { i: None, time: hm(next as i64 * 60), days: 0, name: String::new(), snooze: 10, at: 0, day: 0 });
    }

    fn edit_alarm(&mut self, i: usize) {
        if let Some(a) = self.alarms.get(i) {
            self.ed = Some(Edit { i: Some(i), time: hm(a.at as i64 * 60), days: a.days, name: a.name.clone(), snooze: a.snooze, at: 0, day: 0 });
        }
    }

    fn toggle(&mut self, i: usize) {
        if let Some(a) = self.alarms.get_mut(i) {
            a.on = !a.on;
            a.arm(self.now);
            self.dirty = true;
        }
    }

    /// Sposta di `d` minuti l'ora scritta nel modulo.
    fn nudge(&mut self, d: i32) {
        if let Some(e) = &mut self.ed {
            let m = parse_hm(&e.time).unwrap_or(0) as i32 + d;
            (e.at, e.time) = (0, hm(m as i64 * 60));
        }
    }

    /// Fatto: l'ora deve essere giusta, poi la sveglia (accesa) torna nell'elenco in ordine d'ora.
    fn done(&mut self) {
        let Some(e) = self.ed.take() else { return };
        let Some(at) = parse_hm(&e.time) else {
            self.note = "Ora non valida: scrivi ore e minuti, come 7:30".into();
            self.ed = Some(Edit { at: 0, ..e });
            return;
        };
        let mut a = Alarm { at, days: e.days, on: true, name: String::from(e.name.trim()), snooze: e.snooze, again: 0 };
        a.arm(self.now);
        if let Some(i) = e.i.filter(|&i| i < self.alarms.len()) {
            self.alarms.remove(i);
        }
        let i = self.alarms.iter().position(|b| b.at > at).unwrap_or(self.alarms.len());
        self.alarms.insert(i, a);
        self.sel[1] = i;
        self.reveal(1);
        self.dirty = true;
        self.note = self.next_alarm().unwrap_or_default();
    }

    /// Canc: la città, la sveglia (anche dal modulo), il timer scelti; nel cronometro azzera.
    fn delete(&mut self) {
        let v = self.view;
        let i = self.ed.take().map_or(self.sel[v], |e| e.i.unwrap_or(usize::MAX));
        let name = match v {
            0 if i < self.cities.len() => {
                let c = self.cities.remove(i);
                self.undo = Some(Undo::City(i, c));
                CITIES[c].name.into()
            }
            1 if i < self.alarms.len() => {
                let a = self.alarms.remove(i);
                let n = format!("la sveglia delle {}", hm(a.at as i64 * 60));
                self.undo = Some(Undo::Alarm(i, a));
                if matches!(self.ring, Some(Ring::Alarm(_))) {
                    self.ring = None;
                }
                n
            }
            2 => {
                if self.sw_at.is_none() {
                    self.sw_side();
                }
                return;
            }
            3 if i < self.timers.len() => {
                let t = self.timers.remove(i);
                let n = format!("il timer «{}»", t.title());
                self.undo = Some(Undo::Timer(i, t));
                n
            }
            _ => return,
        };
        self.sel[v] = i.min(self.count(v).saturating_sub(1));
        self.note = format!("Tolto {name}: Ctrl+Z lo rimette");
        self.dirty = true;
    }

    fn restore(&mut self) {
        let v = match self.undo.take() {
            Some(Undo::City(i, c)) => {
                self.cities.insert(i.min(self.cities.len()), c);
                (0, i)
            }
            Some(Undo::Alarm(i, a)) => {
                self.alarms.insert(i.min(self.alarms.len()), a);
                (1, i)
            }
            Some(Undo::Timer(i, t)) => {
                self.timers.insert(i.min(self.timers.len()), t);
                (3, i)
            }
            None => return,
        };
        (self.view, self.sel[v.0]) = (v.0, v.1.min(self.count(v.0).saturating_sub(1)));
        self.reveal(v.0);
        self.dirty = true;
    }

    // Città.

    /// Città da aggiungere che rispondono al testo cercato, in ordine di nome.
    pub fn picks(&self) -> Vec<usize> {
        let q = fold(self.pick.as_deref().unwrap_or(""));
        let mut v: Vec<usize> = (1..CITIES.len()).filter(|i| !self.cities.contains(i) && (fold(CITIES[*i].name).contains(&q) || fold(CITIES[*i].land).contains(&q))).collect();
        v.sort_by_key(|&i| CITIES[i].name);
        v
    }

    fn add_city(&mut self, i: usize) {
        if let Some(&c) = self.picks().get(i) {
            self.cities.push(c);
            (self.pick, self.sel[0]) = (None, self.cities.len() - 1);
            self.reveal(0);
            self.dirty = true;
            self.note = format!("Aggiunta {}", CITIES[c].name);
        }
    }

    /// Ora di Greenwich adesso.
    fn utc(&self) -> i64 {
        utc(self.now as i64)
    }

    /// Ora della città `c` adesso e quanto è avanti o indietro: «Oggi, 6 ore indietro».
    pub fn city_time(&self, c: usize) -> (String, String, bool) {
        let u = self.utc();
        let t = u + CITIES[c].offset(u);
        let here = self.now as i64;
        let day = match t.div_euclid(86_400) - here.div_euclid(86_400) {
            0 => "Oggi",
            d if d > 0 => "Domani",
            _ => "Ieri",
        };
        let h = t.rem_euclid(86_400) / 3600;
        (hm(t), format!("{day}, {}", diff((t - here) / 60)), (6..18).contains(&h))
    }

    /// Data di oggi: «lunedì 14 dicembre».
    pub fn today(&self) -> String {
        let n = (self.now / 86_400) as i32;
        let (_, m, d) = ymd(n);
        format!("{} {d} {}", DAYS_LONG[wd(n)], MONTHS[m as usize - 1])
    }

    /// Prossime volte che suonano sveglie e timer (secondi di qui dal 2000, avviso), per il
    /// sistema: ogni sveglia per i prossimi otto giorni.
    pub fn upcoming(&self) -> Vec<(u32, String)> {
        let (now, today) = (self.now, (self.now / 86_400) as i32);
        let mut v = Vec::new();
        for a in &self.alarms {
            if a.again > now {
                v.push((a.again, a.text()));
            }
            for d in (0..8).filter(|&d| a.on && a.days >> wd(today + d) & 1 != 0) {
                let t = (today + d) as u32 * 86_400 + a.at as u32 * 60;
                if t > now {
                    v.push((t, a.text()));
                }
            }
        }
        v.extend(self.timers.iter().filter(|t| t.end > now).map(|t| (t.end, format!("Timer finito: {}", t.title()))));
        v.sort();
        v.truncate(24);
        v
    }

    /// «Prossima sveglia: domani alle 07:30».
    fn next_alarm(&self) -> Option<String> {
        let t = self.upcoming().into_iter().find(|u| u.1.starts_with("Sveglia"))?.0;
        let (d, today) = ((t / 86_400) as i32, (self.now / 86_400) as i32);
        let day = match d - today {
            0 => "oggi",
            1 => "domani",
            _ => DAYS_LONG[wd(d)],
        };
        Some(format!("Prossima sveglia: {day} alle {}", hm(t as i64)))
    }

    /// Riga in fondo.
    pub fn status(&self) -> String {
        if !self.note.is_empty() {
            return self.note.clone();
        }
        if let Some(r) = self.ring {
            return match r {
                Ring::Alarm(_) => "Invio ferma, Spazio rimanda",
                Ring::Timer(_) => "Invio ferma, Spazio ricomincia",
            }
            .into();
        }
        if self.ed.is_some() {
            return "Invio salva, Esc annulla, Tab passa al campo dopo".into();
        }
        if self.pick.is_some() {
            return "Scrivi per cercare, Invio aggiunge, Esc torna indietro".into();
        }
        match self.view {
            0 => {
                let o = qui().offset(self.utc()) / 3600;
                format!("{}: ora {} (UTC+{o})", qui().name, if o > qui().off as i64 / 60 { "legale" } else { "solare" })
            }
            1 => self.next_alarm().unwrap_or_else(|| "Nessuna sveglia accesa".into()),
            2 if self.laps.is_empty() => "Spazio avvia e ferma, Invio segna un giro".into(),
            2 => {
                let best = (0..self.laps.len()).map(|i| self.lap(i)).min().unwrap_or(0);
                format!("Giri: {}, il più veloce {}", self.laps.len(), watch(best))
            }
            _ => match self.timers.iter().filter(|t| t.end != 0).map(|t| t.end).min() {
                Some(e) => format!("Il prossimo finisce alle {}", hm(e as i64)),
                None if self.timers.is_empty() || self.adding => "Scegli una durata o scrivila: 7 sono minuti, 1:30 minuti e secondi".into(),
                None => "Invio avvia il timer scelto, Ctrl+N ne aggiunge un altro".into(),
            },
        }
    }

    /// Righe della vista `v`.
    fn count(&self, v: usize) -> usize {
        match v {
            0 => self.cities.len(),
            1 => self.alarms.len(),
            2 => self.laps.len(),
            3 => self.timers.len(),
            _ => self.picks().len(),
        }
    }

    /// La riga scelta si vede.
    fn reveal(&mut self, v: usize) {
        let s = if v == 4 { self.pick_sel } else { self.sel[v] };
        let vis = self.vis[v].max(1);
        self.top[v] = self.top[v].clamp(s.saturating_sub(vis - 1), s);
    }

    fn step(&mut self, d: i32) {
        let v = if self.pick.is_some() { 4 } else { self.view };
        let n = self.count(v) as i32;
        let s = if v == 4 { &mut self.pick_sel } else { &mut self.sel[v] };
        *s = (*s as i32 + d).clamp(0, (n - 1).max(0)) as usize;
        self.reveal(v);
    }

    fn go(&mut self, v: usize) {
        (self.view, self.pick, self.ed, self.adding) = (v, None, None, false);
    }

    /// Ctrl+N: città, sveglia o timer nuovi secondo la vista.
    fn new_item(&mut self) {
        match self.view {
            0 => (self.pick, self.pick_sel) = (Some(String::new()), 0),
            1 => self.new_alarm(),
            3 => self.adding = true,
            _ => {}
        }
    }

    pub fn wheel(&mut self, d: i32) {
        let v = if self.pick.is_some() { 4 } else { self.view };
        self.top[v] = (self.top[v] as i32 - d).clamp(0, self.count(v).saturating_sub(self.vis[v]) as i32) as usize;
    }

    fn click(&mut self, x: i32, y: i32) {
        let Some(h) = self.hits.iter().rev().find(|(r, _)| x >= r[0] && y >= r[1] && x < r[0] + r[2] && y < r[1] + r[3]).map(|h| h.1) else { return };
        match h {
            Hit::View(v) => self.go(v),
            Hit::Row(i) if self.pick.is_some() => self.add_city(i),
            Hit::Row(i) if self.view == 1 => {
                self.sel[1] = i;
                self.edit_alarm(i);
            }
            Hit::Row(i) => self.sel[self.view] = i,
            Hit::Switch(i) => self.toggle(i),
            Hit::Play(i) => self.play(i),
            Hit::Reset(i) => self.reset(i),
            Hit::Preset(i) => self.new_timer(PRESETS[i] * 60, ""),
            Hit::Custom if !self.custom.is_empty() => _ = self.preset_key(13, None),
            Hit::Custom => self.pre = 9,
            Hit::Add => self.new_item(),
            Hit::Main => self.sw_main(),
            Hit::Side => self.sw_side(),
            Hit::Field(f) => {
                if let Some(e) = &mut self.ed {
                    e.at = f;
                }
            }
            Hit::Nudge(d) => self.nudge(d),
            Hit::Day(d) => {
                if let Some(e) = &mut self.ed {
                    (e.at, e.day, e.days) = (1, d, e.days ^ 1 << d);
                }
            }
            Hit::Snooze => _ = self.edit_field(32, Some(' '), false, false, 3),
            Hit::Done => self.done(),
            Hit::Cancel => self.ed = None,
            Hit::Delete => self.delete(),
            Hit::Stop => self.stop(),
            Hit::Later => self.later(),
        }
    }

    /// Messaggi dalla scrivania: misure, rotella, voci del ☰, clic, tasti. `Some(true)` se i dati
    /// sono cambiati (da salvare).
    pub fn key(&mut self, k: u32) -> Option<bool> {
        let used = if k & K_SYS != 0 {
            if k & SYS_QUI != 0 {
                set_qui(k & 0xFF);
            } else if k & SYS_RIGA != 0 {
                self.su = k >> 12 & 1 != 0;
            } else if k & SYS_WHEEL != 0 {
                self.wheel(k as u8 as i8 as i32);
            } else {
                self.m.misura(k);
            }
            true
        } else {
            self.note.clear();
            if k & K_MENU != 0 {
                self.menu(k as u16)
            } else if k & K_CLICK != 0 {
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
        if self.ring.is_some() {
            match b {
                13 | 27 | 8 => self.stop(),
                32 => self.later(),
                _ => return !(ctrl || alt),
            }
            return true;
        }
        if alt && matches!(ch, Some('1'..='4')) {
            self.go(b as usize - '1' as usize);
            return true;
        }
        if let Some(f) = self.ed.as_ref().map(|e| e.at) {
            return self.edit_key(b, ch, ctrl, shift, f);
        }
        if self.pick.is_some() {
            return self.pick_key(b, ch);
        }
        match (b, ch.map(|c| c.to_ascii_lowercase())) {
            (_, Some('n')) if ctrl => self.new_item(),
            (_, Some('z')) if ctrl => self.restore(),
            _ if ctrl || alt => return false,
            _ if self.view == 3 && (self.adding || self.timers.is_empty()) => return self.preset_key(b, ch),
            (K_UP, _) if self.view != 2 => self.step(-1),
            (K_DOWN, _) if self.view != 2 => self.step(1),
            (K_PGUP, _) => self.step(-(self.vis[self.view] as i32)),
            (K_PGDN, _) => self.step(self.vis[self.view] as i32),
            (K_HOME, _) => self.step(-100_000),
            (K_END, _) => self.step(100_000),
            (K_DEL, _) => self.delete(),
            // Si scrive il nome di una città e si cerca, come nei Contatti.
            (_, Some(c)) if self.view == 0 && c != ' ' => (self.pick, self.pick_sel) = (Some(ch.into_iter().collect()), 0),
            (13, _) if self.view == 1 && !self.alarms.is_empty() => self.edit_alarm(self.sel[1]),
            (32, _) if self.view == 1 => self.toggle(self.sel[1]),
            (32, _) if self.view == 2 => self.sw_main(),
            (13, _) if self.view == 2 && self.sw_at.is_some() => self.sw_side(),
            (8, _) if self.view == 2 && self.sw_at.is_none() => self.sw_side(),
            (13 | 32, _) if self.view == 3 => self.play(self.sel[3]),
            (8, _) if self.view == 3 => self.reset(self.sel[3]),
            (_, Some('+')) if self.view == 3 => self.more(self.sel[3]),
            // I giri non hanno una riga scelta: le frecce li scorrono.
            (K_UP, _) if self.view == 2 => self.wheel(1),
            (K_DOWN, _) if self.view == 2 => self.wheel(-1),
            _ => return false,
        }
        true
    }

    /// Modulo della sveglia: Tab e frecce tra i campi, Invio salva, Esc annulla, Ctrl+Canc elimina;
    /// nei giorni ← → e Spazio, nel rimando ← → o Spazio.
    fn edit_key(&mut self, b: u32, ch: Option<char>, ctrl: bool, shift: bool, f: usize) -> bool {
        match b {
            13 => self.done(),
            27 => self.ed = None,
            K_DEL if ctrl => self.delete(),
            _ => return self.edit_field(b, ch, ctrl, shift, f),
        }
        true
    }

    fn edit_field(&mut self, b: u32, ch: Option<char>, ctrl: bool, shift: bool, f: usize) -> bool {
        let Some(e) = &mut self.ed else { return false };
        match (b, ch) {
            (9, _) => e.at = (e.at + if shift { 3 } else { 1 }) % 4,
            (K_UP, _) => e.at = e.at.saturating_sub(1),
            (K_DOWN, _) => e.at = (e.at + 1).min(3),
            (K_LEFT | K_RIGHT, _) if f == 0 => self.nudge(if b == K_LEFT { -5 } else { 5 }),
            (K_PGUP | K_PGDN, _) if f == 0 => self.nudge(if b == K_PGUP { 60 } else { -60 }),
            (K_LEFT | K_RIGHT, _) if f == 1 => e.day = (e.day + if b == K_LEFT { 6 } else { 1 }) % 7,
            (32, _) if f == 1 => e.days ^= 1 << e.day,
            (K_LEFT | K_RIGHT | 32, _) if f == 3 => {
                let i = SNOOZE.iter().position(|&s| s == e.snooze).unwrap_or(1);
                e.snooze = SNOOZE[(i + if b == K_LEFT { 4 } else { 1 }) % 5];
            }
            (8 | K_PAROLA | K_TUTTO, _) if f == 0 => canc(&mut e.time, b),
            (8 | K_PAROLA | K_TUTTO, _) if f == 2 => canc(&mut e.name, b),
            (_, Some(c)) if f == 0 && (c.is_ascii_digit() || c == ':' || c == '.') && e.time.len() < 5 => e.time.push(c),
            (_, Some(c)) if f == 2 && e.name.len() < 40 => e.name.push(c),
            _ => return !ctrl,
        }
        true
    }

    /// Aggiungi città: si scrive e si cerca, frecce, Invio aggiunge, Esc torna.
    fn pick_key(&mut self, b: u32, ch: Option<char>) -> bool {
        let Some(q) = &mut self.pick else { return false };
        match (b, ch) {
            (27, _) => self.pick = None,
            (13, _) => self.add_city(self.pick_sel),
            (8 | K_PAROLA | K_TUTTO, _) => canc(q, b),
            (K_UP, _) => self.step(-1),
            (K_DOWN, _) => self.step(1),
            (_, Some(c)) if q.len() < 24 => {
                q.push(c);
                (self.pick_sel, self.top[4]) = (0, 0);
            }
            _ => return false,
        }
        true
    }

    /// Durate pronte: frecce tra le caselle, Invio avvia; si scrive una durata e Invio la avvia.
    fn preset_key(&mut self, b: u32, ch: Option<char>) -> bool {
        match (b, ch) {
            (13, _) if self.pre == 9 || !self.custom.is_empty() => {
                let c = self.custom.clone();
                let (d, name) = c.split_once(' ').unwrap_or((&c, ""));
                match parse_span(d) {
                    Some(s) => self.new_timer(s, name),
                    None => self.note = "Durata non valida: 7 sono minuti, 1:30 minuti e secondi".into(),
                }
            }
            (13, _) => self.new_timer(PRESETS[self.pre.min(8)] * 60, ""),
            (32, _) if self.custom.is_empty() => self.new_timer(PRESETS[self.pre.min(8)] * 60, ""),
            (27, _) if !self.timers.is_empty() => self.adding = false,
            (8 | K_PAROLA | K_TUTTO, _) => canc(&mut self.custom, b),
            // La durata, poi (dopo uno spazio) il nome: «7 Pasta».
            (_, Some(c)) if self.custom.len() < 40 && (c.is_ascii_digit() || c == ':' || c == '.' || !self.custom.is_empty() && (c == ' ' || self.custom.contains(' '))) => {
                self.custom.push(c);
                self.pre = 9;
            }
            (K_LEFT, _) => self.pre = self.pre.min(9).saturating_sub(1),
            (K_RIGHT, _) => self.pre = (self.pre + 1).min(9),
            (K_UP, _) => self.pre = if self.pre == 9 { 7 } else { self.pre.saturating_sub(3) },
            (K_DOWN, _) => self.pre = if self.pre >= 6 { 9 } else { self.pre + 3 },
            _ => return false,
        }
        true
    }

    /// Voci del ☰ e verbi (`declare`).
    pub fn menu(&mut self, id: u16) -> bool {
        match id {
            1..=4 => self.go(id as usize - 1),
            10 => self.new_item(),
            11 => self.edit_alarm(self.sel[1]),
            12 => self.delete(),
            13 => self.restore(),
            14 => self.toggle(self.sel[1]),
            20 => self.sw_main(),
            21 => self.sw_side(),
            22 => self.play(self.sel[3]),
            23 => self.reset(self.sel[3]),
            24 => self.more(self.sel[3]),
            30 => self.done(),
            31 => self.ed = None,
            32 => self.pick = None,
            33 => self.adding = false,
            40 => self.stop(),
            41 => self.later(),
            _ => return false,
        }
        true
    }

    /// Città, sveglie e timer da salvare: righe `citta`, `sveglia`, `timer` (la prima riga c'è
    /// sempre: un Orologio senza città non torna alle città d'esempio).
    pub fn save(&self) -> String {
        let mut s = String::from("orologio 1\n");
        for &c in &self.cities {
            s += &format!("citta {}\n", CITIES[c].name);
        }
        for a in &self.alarms {
            s += &format!("sveglia {} {} {} {} {} {}\n", a.at, a.days, a.on as u8, a.snooze, a.again, a.name);
        }
        for t in &self.timers {
            s += &format!("timer {} {} {} {}\n", t.dur, t.end, t.left, t.name);
        }
        s
    }

    pub fn load(&mut self, s: &str) {
        for l in s.lines() {
            let Some((k, r)) = l.split_once(' ') else { continue };
            let mut p = r.splitn(if k == "timer" { 4 } else { 6 }, ' ');
            let mut n = || p.next().and_then(|x| x.parse::<u32>().ok());
            match k {
                "citta" => {
                    if let Some(c) = CITIES.iter().position(|c| c.name == r).filter(|c| !self.cities.contains(c)) {
                        self.cities.push(c);
                    }
                }
                "sveglia" => {
                    if let (Some(at), Some(d), Some(on), Some(sn), Some(ag)) = (n(), n(), n(), n(), n()) {
                        let name = p.next().unwrap_or("").into();
                        self.alarms.push(Alarm { at: at.min(1439) as u16, days: d as u8 & 0x7F, on: on != 0, name, snooze: sn.clamp(1, 60) as u8, again: ag });
                    }
                }
                "timer" => {
                    if let (Some(dur), Some(end), Some(left)) = (n(), n(), n()) {
                        let name = p.next().unwrap_or("").into();
                        self.timers.push(Timer { dur: dur.max(1), name, end, left: left.min(dur) });
                    }
                }
                _ => {}
            }
        }
    }
}
