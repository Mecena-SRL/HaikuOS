//! iCalendar (RFC 5545), quanto serve al Calendario: VEVENT con UID, DTSTART e DTEND (un giorno, o
//! ora locale), SUMMARY, LOCATION, CATEGORIES (il calendario) e RRULE (solo FREQ). Le ore con un
//! fuso (TZID, Z) si leggono come ore locali; INTERVAL, BYDAY, COUNT e UNTIL non si usano ancora.
use super::*;

fn esc(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() {
        match c {
            '\\' | ';' | ',' => {
                o.push('\\');
                o.push(c);
            }
            '\n' => o.push_str("\\n"),
            _ => o.push(c),
        }
    }
    o
}

fn unesc(s: &str) -> String {
    let (mut o, mut it) = (String::new(), s.chars());
    while let Some(c) = it.next() {
        match (c, c == '\\') {
            (_, true) => match it.next() {
                Some('n' | 'N') => o.push('\n'),
                Some(x) => o.push(x),
                None => {}
            },
            _ => o.push(c),
        }
    }
    o
}

/// Riga di contenuto, piegata a 75 byte senza spezzare una lettera (§3.1).
fn put(o: &mut String, l: &str) {
    let mut n = 0;
    for c in l.chars() {
        if n + c.len_utf8() > 75 {
            o.push_str("\r\n ");
            n = 1;
        }
        o.push(c);
        n += c.len_utf8();
    }
    o.push_str("\r\n");
}

fn date(n: i32) -> String {
    let (y, m, d) = ymd(n);
    format!("{y:04}{m:02}{d:02}")
}

fn stamp(n: i32, m: u16) -> String {
    format!("{}T{:02}{:02}00", date(n), m / 60, m % 60)
}

/// «20261214» o «20261214T090000» (anche con Z): giorno e minuti (`None` = tutto il giorno).
fn when(v: &str) -> Option<(i32, Option<u16>)> {
    let num = |a: usize, n: usize| v.get(a..a + n)?.parse::<u32>().ok();
    let day = days(num(0, 4)? as i32, num(4, 2)?.clamp(1, 12), num(6, 2)?.clamp(1, 31));
    match v.as_bytes().get(8) {
        Some(b'T') => Some((day, Some((num(9, 2)?.min(23) * 60 + num(11, 2)?.min(59)) as u16))),
        _ => Some((day, None)),
    }
}

impl Cal {
    /// Il calendario in iCalendar; DTSTAMP è l'ora del sistema.
    pub fn save(&self) -> String {
        let mut o = String::new();
        for l in ["BEGIN:VCALENDAR", "VERSION:2.0", "PRODID:-//HaikuOS//Calendario//IT"] {
            put(&mut o, l);
        }
        let now = stamp(self.today, self.now);
        for e in &self.evs {
            put(&mut o, "BEGIN:VEVENT");
            put(&mut o, &format!("UID:{}", e.uid));
            put(&mut o, &format!("DTSTAMP:{now}Z"));
            if e.all {
                put(&mut o, &format!("DTSTART;VALUE=DATE:{}", date(e.day)));
                put(&mut o, &format!("DTEND;VALUE=DATE:{}", date(e.day + 1)));
            } else {
                // Le 24:00 sono le 00:00 del giorno dopo.
                put(&mut o, &format!("DTSTART:{}", stamp(e.day, e.from)));
                put(&mut o, &format!("DTEND:{}", if e.to >= 1440 { stamp(e.day + 1, 0) } else { stamp(e.day, e.to) }));
            }
            put(&mut o, &format!("SUMMARY:{}", esc(&e.title)));
            if !e.place.is_empty() {
                put(&mut o, &format!("LOCATION:{}", esc(&e.place)));
            }
            put(&mut o, &format!("CATEGORIES:{}", CALS[e.cal as usize % CALS.len()]));
            if e.rep > 0 {
                put(&mut o, &format!("RRULE:FREQ={}", ["", "DAILY", "WEEKLY", "MONTHLY", "YEARLY"][e.rep as usize % 5]));
            }
            put(&mut o, "END:VEVENT");
        }
        put(&mut o, "END:VCALENDAR");
        o
    }

    /// Il calendario salvato dall'app (prende il posto di quello che c'è).
    pub fn load(&mut self, s: &str) {
        self.evs.clear();
        self.import(s);
        (self.loaded, self.pick, self.dirty) = (true, None, false);
        self.note.clear();
    }

    /// Aggiunge gli eventi di un `.ics` (lo stesso UID prende il posto dell'evento che c'è) e lo
    /// dice nella riga in fondo: quanti.
    pub fn import(&mut self, s: &str) -> usize {
        // Righe ripiegate (che cominciano con uno spazio) riunite in una sola copia del file.
        let mut u = String::with_capacity(s.len());
        for l in s.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)) {
            match l.strip_prefix([' ', '\t']) {
                Some(rest) => u.push_str(rest),
                None => {
                    u.push('\n');
                    u.push_str(l);
                }
            }
        }
        // `sub`: dentro un componente dell'evento (VALARM), le sue righe non sono dell'evento.
        let (mut e, mut end, mut inside, mut sub, mut n) = (Ev::default(), None, false, 0, 0);
        for l in u.lines() {
            let Some((k, v)) = l.split_once(':') else { continue };
            let name = k.split(';').next().unwrap_or(k).to_ascii_uppercase();
            match name.as_str() {
                "BEGIN" if v.eq_ignore_ascii_case("VEVENT") => (e, end, inside, sub) = (Ev::default(), None, true, 0),
                _ if !inside => {}
                "BEGIN" => sub += 1,
                "END" if sub > 0 => sub -= 1,
                _ if sub > 0 => {}
                "END" if v.eq_ignore_ascii_case("VEVENT") => {
                    inside = false;
                    if !e.all {
                        e.to = match end {
                            Some((d, Some(t))) if d == e.day && t > e.from => t,
                            Some((d, _)) if d > e.day => 1440,
                            _ => (e.from + 60).min(1440),
                        };
                    }
                    if e.uid.is_empty() {
                        e.uid = format!("importato-{}-{}@haikuos", e.day, self.evs.len());
                    }
                    match self.evs.iter().position(|x| x.uid == e.uid) {
                        Some(i) => self.evs[i] = e.clone(),
                        None => self.evs.push(e.clone()),
                    }
                    n += 1;
                }
                "UID" => e.uid = v.into(),
                "SUMMARY" => e.title = unesc(v),
                "LOCATION" => e.place = unesc(v),
                "CATEGORIES" => {
                    let v = unesc(v);
                    e.cal = CALS.iter().position(|c| v.split(',').any(|x| x.trim().eq_ignore_ascii_case(c))).unwrap_or(0) as u8;
                }
                "RRULE" => {
                    let f = v.split(';').find_map(|p| p.strip_prefix("FREQ=")).unwrap_or("");
                    e.rep = ["", "DAILY", "WEEKLY", "MONTHLY", "YEARLY"].iter().position(|x| f.eq_ignore_ascii_case(x)).unwrap_or(0) as u8;
                }
                "DTSTART" => {
                    if let Some((d, t)) = when(v) {
                        (e.day, e.from, e.all) = (d, t.unwrap_or(0), t.is_none());
                    }
                }
                "DTEND" => end = when(v),
                _ => {}
            }
        }
        self.note = if n == 0 { "Nessun evento nel file".into() } else { format!("Eventi importati: {n}") };
        self.dirty |= n > 0;
        n
    }
}
