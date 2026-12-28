//! iCalendar (RFC 5545): VEVENT e VTODO con ripetizioni, eccezioni, fusi, avvisi (VALARM) e invitati. Le righe che
//! qui non si usano restano e si riscrivono. Le righe `X-HAIKU-…` sono le note dell'app (calendari, server) e non
//! escono mai dal computer.
use super::*;

/// (PARTSTAT, parola a schermo).
pub const PARTSTAT: [(&str, &str); 4] = [("NEEDS-ACTION", "Da rispondere"), ("ACCEPTED", "Accetto"), ("TENTATIVE", "Forse"), ("DECLINED", "Rifiuto")];

fn esc(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() {
        match c {
            '\\' | ';' | ',' => {
                o.push('\\');
                o.push(c);
            }
            '\n' => o.push_str("\\n"),
            '\r' => {}
            _ => o.push(c),
        }
    }
    o
}

fn unesc(s: &str) -> String {
    let (mut o, mut it) = (String::new(), s.chars());
    while let Some(c) = it.next() {
        match c {
            '\\' => match it.next() {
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

/// «20261214T090000»; le 24:00 sono le 00:00 del giorno dopo.
fn stamp(n: i32, m: u16) -> String {
    format!("{}T{:02}{:02}00", date(n + (m >= 1440) as i32), m / 60 % 24, m % 60)
}

/// «20261214» o «20261214T090000» (anche con Z): giorno e minuti (`None` = tutto il giorno).
pub fn when(v: &str) -> Option<(i32, Option<u16>)> {
    let num = |a: usize, n: usize| v.get(a..a + n)?.parse::<u32>().ok();
    let day = days(num(0, 4)?.clamp(1900, 2200) as i32, num(4, 2)?.clamp(1, 12), num(6, 2)?.clamp(1, 31));
    match v.as_bytes().get(8) {
        Some(b'T') => Some((day, Some((num(9, 2)?.min(23) * 60 + num(11, 2)?.min(59)) as u16))),
        _ => Some((day, None)),
    }
}

/// «-P1DT2H30M» in minuti.
fn duration(v: &str) -> Option<i32> {
    let (sign, v) = match v.strip_prefix('-') {
        Some(r) => (-1, r),
        None => (1, v.strip_prefix('+').unwrap_or(v)),
    };
    let (mut t, mut n) = (0i32, 0i32);
    for c in v.strip_prefix('P')?.chars() {
        let unit = match c {
            '0'..='9' => {
                n = (n * 10 + c as i32 - '0' as i32).min(100_000);
                continue;
            }
            'W' => 10080,
            'D' => 1440,
            'H' => 60,
            'M' => 1,
            _ => 0,
        };
        t = t.saturating_add(n.saturating_mul(unit));
        n = 0;
    }
    Some(sign * t)
}

/// Valore del parametro `k` in «NOME;K=V;K2="V;2"».
fn param<'a>(head: &'a str, k: &str) -> Option<&'a str> {
    let at = head.match_indices(';').find(|(i, _)| head[i + 1..].len() > k.len() && head[i + 1..].is_char_boundary(k.len()) && head[i + 1..][..k.len()].eq_ignore_ascii_case(k) && head[i + 1 + k.len()..].starts_with('='))?.0;
    let v = &head[at + k.len() + 2..];
    match v.strip_prefix('"') {
        Some(q) => q.split('"').next(),
        None => v.split(';').next(),
    }
}

/// «testa:valore», coi due punti fuori dalle virgolette.
fn split(l: &str) -> Option<(&str, &str)> {
    let mut quoted = false;
    let at = l.bytes().position(|b| {
        quoted ^= b == b'"';
        b == b':' && !quoted
    })?;
    Some((&l[..at], &l[at + 1..]))
}

fn person(head: &str, v: &str, org: bool) -> Person {
    let addr = v.get(..7).filter(|p| p.eq_ignore_ascii_case("mailto:")).map_or(v, |_| &v[7..]);
    let part = param(head, "PARTSTAT").and_then(|p| PARTSTAT.iter().position(|x| x.0.eq_ignore_ascii_case(p))).unwrap_or(org as usize);
    Person { addr: addr.into(), name: param(head, "CN").unwrap_or("").into(), part: part as u8, org }
}

/// Righe ripiegate (che cominciano con uno spazio) riunite.
pub(crate) fn unfold(s: &str) -> String {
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
    u
}

/// Il componente in lettura.
#[derive(Default)]
struct Reading {
    e: Ev,
    end: Option<(i32, Option<u16>)>,
    dur: Option<i32>,
    start: bool,
    ex: Vec<(i32, Option<u16>)>,
    orig: Option<(i32, Option<u16>)>,
    rule: String,
    category: String,
    /// VALARM in corso e se il suo TRIGGER si è capito.
    alarm: String,
    own_alarm: bool,
}

impl Reading {
    fn line(&mut self, l: &str, head: &str, v: &str) {
        let name = head.split(';').next().unwrap_or(head).to_ascii_uppercase();
        let tz = || param(head, "TZID").unwrap_or(if v.ends_with(['Z', 'z']) { "Z" } else { "" });
        let e = &mut self.e;
        match name.as_str() {
            "UID" => e.uid = v.into(),
            "SUMMARY" => e.title = unesc(v),
            "LOCATION" => e.place = unesc(v),
            "DESCRIPTION" => e.note = unesc(v),
            "CATEGORIES" => self.category = unesc(v),
            "RRULE" => self.rule = v.into(),
            "SEQUENCE" => e.seq = v.parse().unwrap_or(0),
            "DTSTART" | "DUE" => {
                if let Some((d, t)) = when(v).filter(|_| name == "DUE" || !e.todo || !self.start) {
                    (e.day, e.from, e.all, self.start) = (d, t.unwrap_or(0), t.is_none(), true);
                    e.tz = if t.is_some() { tz().into() } else { String::new() };
                }
            }
            "DTEND" => self.end = when(v),
            "DURATION" => self.dur = duration(v),
            "EXDATE" => self.ex.extend(v.split(',').filter_map(when)),
            "RECURRENCE-ID" => self.orig = when(v),
            "STATUS" if e.todo => e.done = v.eq_ignore_ascii_case("COMPLETED"),
            "ATTENDEE" => e.people.push(person(head, v, false)),
            "ORGANIZER" => e.people.insert(0, person(head, v, true)),
            "X-HAIKU-HREF" => e.href = v.into(),
            "X-HAIKU-ETAG" => e.etag = v.into(),
            "X-HAIKU-CHANGED" => e.changed = true,
            "DTSTAMP" | "LAST-MODIFIED" | "COMPLETED" | "PERCENT-COMPLETE" => {}
            _ => {
                e.extra.push_str(l);
                e.extra.push('\n');
            }
        }
    }

    fn close(mut self, books: &[Book]) -> Option<Ev> {
        let mut e = core::mem::take(&mut self.e);
        if !self.start {
            if !e.todo {
                return None;
            }
            (e.day, e.all) = (SENZA, false);
        }
        if let Some(a) = books.iter().position(|b| self.category.split(',').any(|c| c.trim().eq_ignore_ascii_case(&b.name))) {
            e.cal = a as u8;
        }
        if e.todo {
            // La scadenza è un giorno (l'ora resta per chi la usa).
            (e.to, e.all) = (e.from, false);
        } else if e.all {
            e.span = match self.end {
                Some((d, _)) => (d - e.day - 1).clamp(0, 366) as u16,
                None => self.dur.map_or(0, |m| (m / 1440 - 1).clamp(0, 366) as u16),
            };
        } else {
            let start = e.day as i64 * 1440 + e.from as i64;
            let end = match (self.end, self.dur) {
                (Some((d, t)), _) => d as i64 * 1440 + t.unwrap_or(0) as i64,
                (None, Some(m)) => start + m as i64,
                _ => start,
            };
            let len = (end - start).clamp(0, 60 * 1440);
            // Senza durata, mezz'ora perché si veda.
            let end = e.from as i64 + if len == 0 { 30 } else { len };
            (e.span, e.to) = (((end - 1) / 1440) as u16, ((end - 1) % 1440 + 1) as u16);
        }
        e.ex = self.ex.iter().map(|x| x.0).collect();
        e.orig = self.orig.map(|x| x.0);
        e.set_rule(&self.rule);
        Some(e)
    }
}

impl Cal {
    /// Un evento come componente; `notes`: con le righe dell'app.
    fn component(&self, o: &mut String, e: &Ev, notes: bool) {
        let kind = if e.todo { "VTODO" } else { "VEVENT" };
        put(o, &format!("BEGIN:{kind}"));
        put(o, &format!("UID:{}", e.uid));
        put(o, &format!("DTSTAMP:{}Z", stamp(self.today, self.now)));
        // Un orario col suo fuso: «;TZID=…:» o la Z in fondo.
        let at = |day: i32, min: u16| match e.tz.as_str() {
            "" => format!(":{}", stamp(day, min)),
            "Z" => format!(":{}Z", stamp(day, min)),
            z => format!(";TZID={z}:{}", stamp(day, min)),
        };
        let start = |day: i32| if e.all || (e.todo && e.from == 0) { format!(";VALUE=DATE:{}", date(day)) } else { at(day, e.from) };
        if e.todo {
            if e.day != SENZA {
                put(o, &format!("DUE{}", start(e.day)));
            }
            if e.done {
                put(o, "STATUS:COMPLETED");
            }
        } else {
            put(o, &format!("DTSTART{}", start(e.day)));
            if e.all {
                put(o, &format!("DTEND;VALUE=DATE:{}", date(e.day + e.span as i32 + 1)));
            } else {
                put(o, &format!("DTEND{}", at(e.day + e.span as i32, e.to)));
            }
        }
        if let Some(d) = e.orig {
            put(o, &format!("RECURRENCE-ID{}", start(d)));
        }
        if !e.rule.is_empty() {
            put(o, &format!("RRULE:{}", e.rule));
        }
        for &d in &e.ex {
            put(o, &format!("EXDATE{}", start(d)));
        }
        put(o, &format!("SUMMARY:{}", esc(&e.title)));
        for (k, v) in [("LOCATION", &e.place), ("DESCRIPTION", &e.note)] {
            if !v.is_empty() {
                put(o, &format!("{k}:{}", esc(v)));
            }
        }
        if let Some(b) = self.books.get(e.cal as usize) {
            put(o, &format!("CATEGORIES:{}", esc(&b.name)));
        }
        if e.seq > 0 {
            put(o, &format!("SEQUENCE:{}", e.seq));
        }
        for p in &e.people {
            let cn = if p.name.is_empty() { String::new() } else { format!(";CN=\"{}\"", p.name.replace('"', "'")) };
            let l = if p.org {
                format!("ORGANIZER{cn}:mailto:{}", p.addr)
            } else {
                let rsvp = if p.part == 0 { ";RSVP=TRUE" } else { "" };
                format!("ATTENDEE{cn};PARTSTAT={}{rsvp}:mailto:{}", PARTSTAT[p.part as usize % 4].0, p.addr)
            };
            put(o, &l);
        }
        for l in e.extra.lines() {
            put(o, l);
        }
        if let Some(a) = e.alarm {
            let sign = if a < 0 { "-" } else { "" };
            for l in ["BEGIN:VALARM", "ACTION:DISPLAY", &format!("DESCRIPTION:{}", esc(&e.title)), &format!("TRIGGER:{sign}PT{}M", a.unsigned_abs()), "END:VALARM"] {
                put(o, l);
            }
        }
        if notes {
            for (k, v) in [("HREF", &e.href), ("ETAG", &e.etag)] {
                if !v.is_empty() {
                    put(o, &format!("X-HAIKU-{k}:{v}"));
                }
            }
            if e.changed {
                put(o, "X-HAIKU-CHANGED:1");
            }
        }
        put(o, &format!("END:{kind}"));
    }

    fn begin() -> String {
        let mut o = String::new();
        for l in ["BEGIN:VCALENDAR", "VERSION:2.0", "PRODID:-//HaikuOS//Calendario//IT"] {
            put(&mut o, l);
        }
        o
    }

    /// I fusi usati dagli eventi `of`.
    fn zones_of<'a>(&self, o: &mut String, of: impl Iterator<Item = &'a Ev> + Clone) {
        for z in &self.zones {
            if of.clone().any(|e| e.tz == z.id) {
                o.push_str(&z.raw);
            }
        }
        let here = zone::here();
        if !here.is_empty() && !self.zones.iter().any(|z| z.id == here) && of.clone().any(|e| e.tz == here) {
            o.push_str(&zone::vtimezone());
        }
    }

    /// Il calendario dell'app, con calendari, server e cose da mandare.
    pub fn save(&self) -> String {
        let mut o = Self::begin();
        for b in self.books.iter().filter(|b| !b.birthdays()) {
            let f = [&b.name, &b.url, &b.ctag, &b.account].map(|s| s.replace(['\t', '\n', '\r'], " ")).join("\t");
            put(&mut o, &format!("X-HAIKU-BOOK:{f}\t{}", b.hidden as u8));
        }
        for (a, url) in &self.sync.servers {
            put(&mut o, &format!("X-HAIKU-SERVER:{a}\t{url}"));
        }
        for (url, href, etag) in &self.gone {
            put(&mut o, &format!("X-HAIKU-GONE:{url}\t{href}\t{etag}"));
        }
        self.zones_of(&mut o, self.evs.iter());
        for e in self.evs.iter().filter(|e| !self.books.get(e.cal as usize).is_some_and(Book::birthdays)) {
            self.component(&mut o, e, true);
        }
        put(&mut o, "END:VCALENDAR");
        o
    }

    /// Un evento con le sue ripetizioni cambiate: il file da mettere sul server.
    pub fn resource(&self, uid: &str) -> String {
        let mut o = Self::begin();
        let of = self.evs.iter().filter(|e| e.uid == uid);
        self.zones_of(&mut o, of.clone());
        for e in of {
            self.component(&mut o, e, false);
        }
        put(&mut o, "END:VCALENDAR");
        o
    }

    /// Il calendario salvato dall'app (prende il posto di quello che c'è).
    pub fn load(&mut self, s: &str) {
        (self.evs, self.zones, self.gone) = (Vec::new(), Vec::new(), Vec::new());
        let u = unfold(s);
        let books: Vec<Book> = u
            .lines()
            .filter_map(|l| l.strip_prefix("X-HAIKU-BOOK:"))
            .filter_map(|l| {
                let f: Vec<&str> = l.split('\t').collect();
                (f.len() == 5).then(|| Book { name: f[0].into(), url: f[1].into(), ctag: f[2].into(), account: f[3].into(), hidden: f[4] == "1" })
            })
            .collect();
        if !books.is_empty() {
            self.books = books;
        }
        self.sync.servers = u.lines().filter_map(|l| l.strip_prefix("X-HAIKU-SERVER:")?.split_once('\t')).map(|(a, b)| (a.into(), b.into())).collect();
        for l in u.lines().filter_map(|l| l.strip_prefix("X-HAIKU-GONE:")) {
            let mut f = l.split('\t').map(String::from);
            if let (Some(a), Some(b), Some(c)) = (f.next(), f.next(), f.next()) {
                self.gone.push((a, b, c));
            }
        }
        self.parse(&u, None);
        (self.loaded, self.pick, self.dirty) = (true, None, false);
        self.note.clear();
    }

    /// Aggiunge gli eventi di un `.ics` (lo stesso UID prende il posto di quello che c'è; METHOD:CANCEL lo
    /// toglie) e lo dice nella riga in fondo.
    pub fn import(&mut self, s: &str) -> usize {
        let u = unfold(s);
        let cancel = u.lines().any(|l| l.eq_ignore_ascii_case("METHOD:CANCEL"));
        let from = self.evs.len();
        let n = self.parse(&u, None);
        if cancel {
            let uids: Vec<String> = self.evs[from..].iter().map(|e| e.uid.clone()).collect();
            self.evs.truncate(from);
            uids.iter().for_each(|u| self.remove(u));
            self.note = "Evento annullato".into();
        } else {
            self.evs[from..].iter_mut().for_each(|e| e.changed = true);
            self.note = if n == 0 { "Nessun evento nel file".into() } else { format!("Eventi importati: {n}") };
        }
        // Gli UID nuovi prendono il posto di quelli di prima.
        let new: Vec<String> = self.evs.iter().skip(from).map(|e| e.uid.clone()).collect();
        let mut k = 0;
        let mut old: Vec<(String, String, String, u8)> = Vec::new();
        self.evs.retain(|e| {
            k += 1;
            let keep = k > from || !new.contains(&e.uid);
            if !keep && !e.href.is_empty() {
                old.push((e.uid.clone(), e.href.clone(), e.etag.clone(), e.cal));
            }
            keep
        });
        for (uid, href, etag, cal) in old {
            for e in self.evs.iter_mut().filter(|e| e.uid == uid) {
                (e.href, e.etag, e.cal) = (href.clone(), etag.clone(), cal);
            }
        }
        self.dirty |= n > 0;
        n
    }

    /// Legge i componenti di un testo già riunito (`unfold`) e li aggiunge; `cal`: il calendario se è del server.
    pub(crate) fn parse(&mut self, u: &str, cal: Option<u8>) -> usize {
        let (mut r, mut z, mut inside, mut sub, mut n) = (Reading::default(), None::<Zone>, false, 0, 0);
        let mut offset = 0;
        for l in u.lines() {
            let Some((k, v)) = split(l) else { continue };
            let is = |a: &str, b: &str| k.eq_ignore_ascii_case(a) && v.eq_ignore_ascii_case(b);
            if let Some(zone) = &mut z {
                // VTIMEZONE: spostamenti e domeniche di cambio.
                zone.raw.push_str(l);
                zone.raw.push_str("\r\n");
                let min = |v: &str| {
                    let t = v.trim_start_matches(['+', '-']);
                    let n: i32 = t.get(..4).and_then(|t| t.parse().ok()).unwrap_or(0);
                    (n / 100 * 60 + n % 100) * if v.starts_with('-') { -1 } else { 1 }
                };
                match k.split(';').next().unwrap_or(k) {
                    "TZID" => zone.id = v.into(),
                    "BEGIN" => offset = v.eq_ignore_ascii_case("DAYLIGHT") as i32,
                    "TZOFFSETTO" if offset == 1 => zone.dst = min(v),
                    "TZOFFSETTO" => zone.std = min(v),
                    "DTSTART" => {
                        let t = when(v).and_then(|x| x.1).unwrap_or(120) as i32;
                        if offset == 1 {
                            zone.from.2 = t;
                        } else {
                            zone.to.2 = t;
                        }
                    }
                    "RRULE" => {
                        let month = rrule::part(v, "BYMONTH").and_then(|m| m.parse().ok()).unwrap_or(0);
                        let nth = if rrule::part(v, "BYDAY").is_some_and(|d| d.starts_with('-')) { -1 } else { rrule::part(v, "BYDAY").and_then(|d| d.get(..1)?.parse().ok()).unwrap_or(1) };
                        let side = if offset == 1 { &mut zone.from } else { &mut zone.to };
                        (side.0, side.1) = (month, nth);
                    }
                    "END" if v.eq_ignore_ascii_case("VTIMEZONE") => {
                        let zone = z.take().unwrap_or_default();
                        // Senza tutte e due le regole non c'è ora legale.
                        let mut zone = zone;
                        if zone.from.0 == 0 || zone.to.0 == 0 {
                            zone.from.0 = 0;
                        }
                        if !self.zones.iter().any(|x| x.id == zone.id) {
                            self.zones.push(zone);
                        }
                    }
                    _ => {}
                }
                continue;
            }
            if is("BEGIN", "VTIMEZONE") {
                z = Some(Zone { raw: "BEGIN:VTIMEZONE\r\n".into(), ..Zone::default() });
            } else if !inside && (is("BEGIN", "VEVENT") || is("BEGIN", "VTODO")) {
                (r, inside, sub) = (Reading::default(), true, 0);
                r.e.todo = v.eq_ignore_ascii_case("VTODO");
                r.e.cal = cal.unwrap_or(0);
            } else if !inside {
            } else if k.eq_ignore_ascii_case("BEGIN") {
                // Dentro l'evento (VALARM…): il primo avviso che si capisce è il nostro.
                sub += 1;
                r.alarm.push_str(l);
                r.alarm.push('\n');
            } else if sub > 0 {
                r.alarm.push_str(l);
                r.alarm.push('\n');
                if k.eq_ignore_ascii_case("TRIGGER") && r.e.alarm.is_none() {
                    r.e.alarm = duration(v);
                    r.own_alarm = r.e.alarm.is_some();
                }
                if k.eq_ignore_ascii_case("END") {
                    sub -= 1;
                    if sub == 0 {
                        // Gli altri avvisi restano nel file come sono.
                        if !core::mem::take(&mut r.own_alarm) {
                            let a = core::mem::take(&mut r.alarm);
                            r.e.extra.push_str(&a);
                        }
                        r.alarm.clear();
                    }
                }
            } else if is("END", "VEVENT") || is("END", "VTODO") {
                inside = false;
                if let Some(mut e) = core::mem::take(&mut r).close(&self.books) {
                    if let Some(c) = cal {
                        e.cal = c;
                    }
                    if e.uid.is_empty() {
                        e.uid = format!("importato-{}-{}@haikuos", e.day, self.evs.len());
                    }
                    self.evs.push(e);
                    n += 1;
                }
            } else {
                r.line(l, k, v);
            }
        }
        n
    }
}
