//! Fusi orari: i VTIMEZONE del file, se no le città dell'Orologio (per i nomi IANA più usati), e il fuso di qui
//! (quello scelto nelle Impostazioni). Un orario senza fuso vale «di qui».
use super::*;
use haiku_orologio::{qui, City, CITIES};

/// Nome IANA delle città dell'Orologio.
const IANA: [(&str, &str); 22] = [
    ("Roma", "Europe/Rome"),
    ("Londra", "Europe/London"),
    ("Dublino", "Europe/Dublin"),
    ("Lisbona", "Europe/Lisbon"),
    ("Parigi", "Europe/Paris"),
    ("Madrid", "Europe/Madrid"),
    ("Berlino", "Europe/Berlin"),
    ("Amsterdam", "Europe/Amsterdam"),
    ("Zurigo", "Europe/Zurich"),
    ("Atene", "Europe/Athens"),
    ("Mosca", "Europe/Moscow"),
    ("Dubai", "Asia/Dubai"),
    ("Mumbai", "Asia/Kolkata"),
    ("Bangkok", "Asia/Bangkok"),
    ("Pechino", "Asia/Shanghai"),
    ("Tokyo", "Asia/Tokyo"),
    ("Sydney", "Australia/Sydney"),
    ("New York", "America/New_York"),
    ("Chicago", "America/Chicago"),
    ("Denver", "America/Denver"),
    ("Los Angeles", "America/Los_Angeles"),
    ("San Paolo", "America/Sao_Paulo"),
];

/// Un VTIMEZONE: minuti da Greenwich d'inverno e d'estate, e quando cambiano (mese, quale domenica con -1
/// l'ultima, ora di muro). `from.0 == 0`: niente ora legale.
#[derive(Clone, Default)]
pub struct Zone {
    pub id: String,
    pub std: i32,
    pub dst: i32,
    pub from: (u32, i8, i32),
    pub to: (u32, i8, i32),
    /// Le righe del file, da riscrivere.
    pub raw: String,
}

impl Zone {
    /// Spostamento (minuti) all'ora di muro `t` (minuti dal 2000).
    fn off(&self, t: i64) -> i32 {
        if self.from.0 == 0 {
            return self.std;
        }
        let y = ymd((t / 1440) as i32).0;
        let at = |(m, n, min): (u32, i8, i32)| {
            let first = days(y, m, 1);
            let sunday = first + 6 - wd(first);
            let d = if n > 0 { sunday + 7 * (n as i32 - 1) } else { sunday + (month_len(y, m) as i32 - 1 - (sunday - first)) / 7 * 7 };
            d as i64 * 1440 + min as i64
        };
        let (a, b) = (at(self.from), at(self.to));
        let summer = if a < b { a <= t && t < b } else { t >= a || t < b };
        if summer { self.dst } else { self.std }
    }
}

fn city(tz: &str) -> Option<&'static City> {
    let name = IANA.iter().find(|x| x.1 == tz)?.0;
    CITIES.iter().find(|c| c.name == name)
}

/// Il nome IANA del fuso di qui, se c'è: con quello nascono gli eventi nuovi.
pub fn here() -> &'static str {
    IANA.iter().find(|x| x.0 == qui().name).map_or("", |x| x.1)
}

/// (giorno, minuti) nel fuso `tz` → minuti dal 2000 di Greenwich; `None` = il fuso non si conosce.
fn utc(zones: &[Zone], tz: &str, t: i64) -> Option<i64> {
    if tz == "Z" {
        Some(t)
    } else if let Some(z) = zones.iter().find(|z| z.id == tz) {
        Some(t - z.off(t) as i64)
    } else {
        city(tz).map(|c| t - c.offset(t * 60 - c.off as i64 * 60) / 60)
    }
}

/// Da un'ora nel fuso `tz` all'ora di qui.
pub fn local(zones: &[Zone], tz: &str, day: i32, min: u16) -> (i32, u16) {
    let t = day as i64 * 1440 + min as i64;
    let t = match utc(zones, tz, t).filter(|_| !tz.is_empty()) {
        Some(u) => u + qui().offset(u * 60) / 60,
        None => t,
    };
    (t.div_euclid(1440) as i32, t.rem_euclid(1440) as u16)
}

/// Il contrario: da un'ora di qui a quella del fuso `tz`.
pub fn source(zones: &[Zone], tz: &str, day: i32, min: u16) -> (i32, u16) {
    let t = day as i64 * 1440 + min as i64;
    if tz.is_empty() || utc(zones, tz, t).is_none() {
        return (day, min);
    }
    let u = haiku_orologio::utc(t * 60) / 60;
    // Si stima con lo spostamento dell'istante, e si corregge se cade dall'altra parte del cambio d'ora.
    let off = |w: i64| w - utc(zones, tz, w).unwrap_or(w);
    let w = u + off(u + off(u));
    (w.div_euclid(1440) as i32, w.rem_euclid(1440) as u16)
}

/// Il VTIMEZONE del fuso di qui, per chi legge il file.
pub fn vtimezone() -> String {
    let (id, c) = (here(), qui());
    if id.is_empty() {
        return String::new();
    }
    let z = |m: i32| format!("{}{:02}{:02}", if m < 0 { '-' } else { '+' }, m.abs() / 60, m.abs() % 60);
    let (s, d) = (c.off as i32, c.off as i32 + 60);
    let mut o = format!("BEGIN:VTIMEZONE\r\nTZID:{id}\r\n");
    let mut part = |kind: &str, from: i32, to: i32, start: &str| {
        o.push_str(&format!("BEGIN:{kind}\r\nTZOFFSETFROM:{}\r\nTZOFFSETTO:{}\r\nDTSTART:{start}\r\n", z(from), z(to)));
        if c.dst != 0 {
            let month = start[4..6].parse::<u32>().unwrap_or(1);
            let n = match (c.dst, month) {
                (1, _) | (4, 9) => "-1",
                (2, 3) => "2",
                _ => "1",
            };
            o.push_str(&format!("RRULE:FREQ=YEARLY;BYMONTH={month};BYDAY={n}SU\r\n"));
        }
        o.push_str(&format!("END:{kind}\r\n"));
    };
    // Regole di `haiku_orologio`: Europa, Stati Uniti, Australia, Nuova Zelanda.
    let (a, b) = [("19700329T020000", "19701025T030000"), ("19700308T020000", "19701101T020000"), ("19701004T020000", "19700405T030000"), ("19700927T020000", "19700405T030000")][(c.dst.max(1) - 1) as usize];
    part("STANDARD", if c.dst == 0 { s } else { d }, s, b);
    if c.dst != 0 {
        part("DAYLIGHT", s, d, a);
    }
    o.push_str("END:VTIMEZONE\r\n");
    o
}
