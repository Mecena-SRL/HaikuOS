//! Date e numeri scritti come li scrive la persona: `NSDateFormatter`, `NSNumberFormatter`, `NSCalendar` (solo gregoriano) e i loro gemelli di
//! CoreFoundation. Le lingue sono quelle del sistema più qualcuna vicina; le altre ricevono l'inglese. Nomi e forme: dalle abitudini di ogni
//! paese, com'è nella documentazione Unicode «LDML».
use crate::cf::{self, held, made, string, Body::*, *};
use crate::found::*;
use crate::objc::*;
use crate::time::{days, join as seconds, split, Tm};
use crate::*;
use alloc::string::String;
use alloc::vec::Vec;

type Ref = usize;
// SAFETY (tutte): solo conti.
fn floor(x: f64) -> f64 { unsafe { math::floor(x) } }
fn ceil(x: f64) -> f64 { unsafe { math::ceil(x) } }
fn trunc(x: f64) -> f64 { unsafe { math::trunc(x) } }
fn pow(x: f64, y: f64) -> f64 { unsafe { math::pow(x, y) } }
/// Mesi, mesi corti, giorni da domenica, giorni corti, mattina e sera, virgolette, date dalla corta alla lunga, orologio di 12 ore, virgola e
/// migliaia, se la moneta va dopo.
pub struct Tongue { code: &'static str, months: &'static str, mon: &'static str, days: &'static str, day: &'static str, halves: [&'static str; 2], pub quotes: [&'static str; 4], dates: [&'static str; 4], twelve: bool, pub point: &'static str, pub group: &'static str, after: bool }
static TONGUES: [Tongue; 7] = [
    Tongue { code: "en", months: "January February March April May June July August September October November December", mon: "Jan Feb Mar Apr May Jun Jul Aug Sep Oct Nov Dec", days: "Sunday Monday Tuesday Wednesday Thursday Friday Saturday", day: "Sun Mon Tue Wed Thu Fri Sat",
        halves: ["AM", "PM"], quotes: ["“", "”", "‘", "’"], dates: ["M/d/yy", "MMM d, y", "MMMM d, y", "EEEE, MMMM d, y"], twelve: true, point: ".", group: ",", after: false },
    Tongue { code: "it", months: "gennaio febbraio marzo aprile maggio giugno luglio agosto settembre ottobre novembre dicembre", mon: "gen feb mar apr mag giu lug ago set ott nov dic", days: "domenica lunedì martedì mercoledì giovedì venerdì sabato", day: "dom lun mar mer gio ven sab",
        halves: ["AM", "PM"], quotes: ["«", "»", "“", "”"], dates: ["dd/MM/yy", "d MMM y", "d MMMM y", "EEEE d MMMM y"], twelve: false, point: ",", group: ".", after: true },
    Tongue { code: "fr", months: "janvier février mars avril mai juin juillet août septembre octobre novembre décembre", mon: "janv. févr. mars avr. mai juin juil. août sept. oct. nov. déc.", days: "dimanche lundi mardi mercredi jeudi vendredi samedi", day: "dim. lun. mar. mer. jeu. ven. sam.",
        halves: ["AM", "PM"], quotes: ["«", "»", "«", "»"], dates: ["dd/MM/y", "d MMM y", "d MMMM y", "EEEE d MMMM y"], twelve: false, point: ",", group: "\u{202F}", after: true },
    Tongue { code: "de", months: "Januar Februar März April Mai Juni Juli August September Oktober November Dezember", mon: "Jan. Feb. März Apr. Mai Juni Juli Aug. Sept. Okt. Nov. Dez.", days: "Sonntag Montag Dienstag Mittwoch Donnerstag Freitag Samstag", day: "So. Mo. Di. Mi. Do. Fr. Sa.",
        halves: ["AM", "PM"], quotes: ["„", "“", "‚", "‘"], dates: ["dd.MM.yy", "dd.MM.y", "d. MMMM y", "EEEE, d. MMMM y"], twelve: false, point: ",", group: ".", after: true },
    Tongue { code: "es", months: "enero febrero marzo abril mayo junio julio agosto septiembre octubre noviembre diciembre", mon: "ene feb mar abr may jun jul ago sept oct nov dic", days: "domingo lunes martes miércoles jueves viernes sábado", day: "dom lun mar mié jue vie sáb",
        halves: ["a. m.", "p. m."], quotes: ["«", "»", "“", "”"], dates: ["d/M/yy", "d MMM y", "d 'de' MMMM 'de' y", "EEEE, d 'de' MMMM 'de' y"], twelve: false, point: ",", group: ".", after: true },
    Tongue { code: "pt", months: "janeiro fevereiro março abril maio junho julho agosto setembro outubro novembro dezembro", mon: "jan. fev. mar. abr. mai. jun. jul. ago. set. out. nov. dez.", days: "domingo segunda-feira terça-feira quarta-feira quinta-feira sexta-feira sábado", day: "dom. seg. ter. qua. qui. sex. sáb.",
        halves: ["AM", "PM"], quotes: ["“", "”", "‘", "’"], dates: ["dd/MM/y", "d 'de' MMM 'de' y", "d 'de' MMMM 'de' y", "EEEE, d 'de' MMMM 'de' y"], twelve: false, point: ",", group: ".", after: false },
    Tongue { code: "nl", months: "januari februari maart april mei juni juli augustus september oktober november december", mon: "jan feb mrt apr mei jun jul aug sep okt nov dec", days: "zondag maandag dinsdag woensdag donderdag vrijdag zaterdag", day: "zo ma di wo do vr za",
        halves: ["a.m.", "p.m."], quotes: ["‘", "’", "“", "”"], dates: ["dd-MM-y", "d MMM y", "d MMMM y", "EEEE d MMMM y"], twelve: false, point: ",", group: ".", after: false },
];
pub fn tongue(l: &str) -> &'static Tongue { TONGUES.iter().find(|t| l.starts_with(t.code)).unwrap_or(&TONGUES[0]) }
/// Il paese: dopo la lingua, se c'è.
pub fn land(l: &str) -> &str { l.rsplit(['_', '-']).next().filter(|c| c.len() == 2 && c.bytes().all(|b| b.is_ascii_uppercase())).unwrap_or(match l.get(..2) { Some("it") => "IT", Some("fr") => "FR", Some("de") => "DE", Some("es") => "ES", Some("pt") => "PT", Some("nl") => "NL", _ => "US" }) }
/// La moneta: sigla e segno.
pub fn money(l: &str) -> (&'static str, &'static str) { match land(l) { "US" => ("USD", "$"), "GB" => ("GBP", "£"), "CH" => ("CHF", "CHF"), "JP" => ("JPY", "¥"), "BR" => ("BRL", "R$"), "CA" => ("CAD", "$"), "AU" => ("AUD", "$"), _ => ("EUR", "€") } }
fn first_day(l: &str) -> usize { if matches!(land(l), "US" | "CA" | "MX" | "BR" | "PT" | "JP") { 1 } else { 2 } }
/// Stile 0 niente, 1 corto, 2 medio, 3 lungo, 4 intero.
fn pattern(l: &str, date: usize, time: usize) -> String {
    let t = tongue(l);
    let british = t.code == "en" && !matches!(land(l), "US" | "CA");
    let d = if date == 0 { "" } else if british { ["dd/MM/y", "d MMM y", "d MMMM y", "EEEE, d MMMM y"][date.min(4) - 1] } else { t.dates[date.min(4) - 1] };
    let h = if time == 0 { "" } else if t.twelve && !british { ["h:mm\u{202F}a", "h:mm:ss\u{202F}a", "h:mm:ss\u{202F}a z", "h:mm:ss\u{202F}a zzzz"][time.min(4) - 1] } else { ["HH:mm", "HH:mm:ss", "HH:mm:ss z", "HH:mm:ss zzzz"][time.min(4) - 1] };
    [d, if d.is_empty() || h.is_empty() { "" } else if t.code == "en" && date > 2 { " 'at' " } else if t.code == "de" && date > 2 { " 'um' " } else if t.code == "fr" { " " } else { ", " }, h].concat()
}

/// Un modello di data, a pezzi: una lettera con quante volte, o parole così come sono.
enum Piece { Field(u8, usize), Text(String) }
fn cut(p: &str) -> Vec<Piece> {
    let (b, mut i, mut v, mut quoted) = (p.as_bytes(), 0, Vec::new(), false);
    let text = |v: &mut Vec<Piece>, t: &str| if let Some(Piece::Text(s)) = v.last_mut() { *s += t } else { v.push(Piece::Text(t.into())) };
    while i < b.len() {
        if b[i] == b'\'' { if b.get(i + 1) == Some(&b'\'') { text(&mut v, "'"); i += 2; } else { quoted = !quoted; i += 1; } continue; }
        let n = if !quoted && b[i].is_ascii_alphabetic() { b[i..].iter().take_while(|c| **c == b[i]).count() } else { 0 };
        if n > 0 { v.push(Piece::Field(b[i], n)); i += n; } else { let c = p[i..].chars().next().map_or(1, char::len_utf8); text(&mut v, &p[i..i + c]); i += c; }
    }
    v
}
fn nth(l: &'static str, i: i32) -> &'static str { l.split(' ').nth(i.max(0) as usize).unwrap_or("") }
/// Settimana ISO, e di che anno.
fn week(t: &Tm) -> (i64, i32) {
    let (y, th) = (t.year as i64 + 1900, t.yday - (t.wday + 6) % 7 + 3);
    let len = |y: i64| (days(y + 1, 1, 1) - days(y, 1, 1)) as i32;
    if th < 0 { (y - 1, (th + len(y - 1)) / 7 + 1) } else if th >= len(y) { (y + 1, 1) } else { (y, th / 7 + 1) }
}
/// `at`: secondi dal 1970.
fn told(at: f64, zone: &str, p: &str, l: &str) -> String {
    let (off, _, name) = time::offset(zone, at);
    let (t, g) = (split(floor(at) as i64 + off), tongue(l));
    let mut o = String::new();
    let far = |colon: bool| alloc::format!("{}{:02}{}{:02}", if off < 0 { '-' } else { '+' }, off.abs() / 3600, if colon { ":" } else { "" }, off.abs() / 60 % 60);
    for p in cut(p) {
        let (c, n) = match p { Piece::Text(s) => { o += &s; continue; } Piece::Field(c, n) => (c, n) };
        let y = t.year as i64 + 1900;
        let num = |v: i64| alloc::format!("{v:0n$}");
        o += &match c {
            b'y' | b'u' => if n == 2 { alloc::format!("{:02}", y.rem_euclid(100)) } else { num(y) }, b'Y' => num(week(&t).0), b'G' => if y > 0 { "AD" } else { "BC" }.into(),
            b'M' | b'L' => match n { 1 | 2 => num(t.mon as i64 + 1), 3 => nth(g.mon, t.mon).into(), 5 => nth(g.months, t.mon).chars().take(1).flat_map(char::to_uppercase).collect(), _ => nth(g.months, t.mon).into() },
            b'd' => num(t.day as i64), b'D' => num(t.yday as i64 + 1), b'w' => num(week(&t).1 as i64), b'Q' | b'q' => num(t.mon as i64 / 3 + 1),
            b'E' | b'c' | b'e' => match n { 4 => nth(g.days, t.wday).into(), 5 => nth(g.days, t.wday).chars().take(1).flat_map(char::to_uppercase).collect(), 1 | 2 if c != b'E' => num((t.wday as i64 + 8 - first_day(l) as i64) % 7 + 1), _ => nth(g.day, t.wday).into() },
            b'a' | b'b' => g.halves[(t.hour >= 12) as usize].into(), b'h' => num((t.hour as i64 + 11) % 12 + 1), b'H' => num(t.hour as i64), b'k' => num((t.hour as i64 + 23) % 24 + 1), b'K' => num(t.hour as i64 % 12),
            b'm' => num(t.min as i64), b's' => num(t.sec as i64), b'S' => alloc::format!("{:09}", ((at - floor(at)) * 1e9) as u64)[..n.min(9)].into(),
            b'Z' => match n { 5 if off == 0 => "Z".into(), 5 => far(true), 4 => ["GMT", &far(true)].concat(), _ => far(false) }, b'X' if off == 0 => "Z".into(), b'X' | b'x' => match n { 1 if off % 3600 == 0 => far(false)[..3].into(), 3 | 5 => far(true), _ => far(false) },
            b'z' | b'O' | b'v' => name.clone(), b'V' => zone.into(), _ => String::new(),
        };
    }
    o
}
/// Il contrario di `told`.
fn heard(s: &str, zone: &str, p: &str, l: &str) -> Option<f64> {
    let g = tongue(l);
    let (mut s, mut t, mut pm, mut off, mut part) = (s.trim(), split(946_684_800), None, None, 0.0);
    let pieces = cut(p);
    for (i, p) in pieces.iter().enumerate() {
        let (c, n) = match p { Piece::Text(x) => { let x = x.trim(); s = s.trim_start().strip_prefix(x)?.trim_start(); continue; } &Piece::Field(c, n) => (c, n) };
        // Due numeri attaccati: ognuno prende solo le sue cifre.
        let tight = matches!(pieces.get(i + 1), Some(Piece::Field(b'y' | b'M' | b'd' | b'H' | b'h' | b'm' | b's' | b'S', _)));
        let mut num = || { s = s.trim_start_matches(' '); let k = s.bytes().take(if tight { n } else { 9 }).take_while(u8::is_ascii_digit).count(); let v = s[..k].parse::<i32>().ok()?; s = &s[k..]; Some((v, k)) };
        match c {
            b'y' | b'u' | b'Y' => { let (y, k) = num()?; t.year = if n == 2 && k <= 2 { if y < 50 { y + 100 } else { y } } else { y - 1900 }; }
            b'M' | b'L' if n < 3 => t.mon = num()?.0 - 1,
            b'M' | b'L' | b'E' | b'c' | b'e' => {
                let low = s.to_lowercase();
                let (long, short) = if matches!(c, b'M' | b'L') { (g.months, g.mon) } else { (g.days, g.day) };
                let (k, n) = long.split(' ').enumerate().chain(short.split(' ').enumerate()).filter(|w| low.starts_with(&w.1.to_lowercase())).map(|w| (w.0, w.1.len())).max_by_key(|w| w.1)?;
                if long.len() == g.months.len() { t.mon = k as i32; }
                s = s.get(n..)?;
            }
            b'd' => t.day = num()?.0, b'H' => t.hour = num()?.0, b'h' | b'K' => t.hour = num()?.0 % 12, b'k' => t.hour = num()?.0 % 24, b'm' => t.min = num()?.0, b's' => t.sec = num()?.0, b'S' => { let (v, k) = num()?; part = v as f64 / pow(10.0, k as f64); }
            b'a' | b'b' => { let k = g.halves.iter().chain(&["AM", "PM"]).position(|h| s.get(..h.len()).is_some_and(|x| x.eq_ignore_ascii_case(h)))?; s = &s[if k < 2 { g.halves[k].len() } else { 2 }..]; pm = Some(k % 2 == 1); }
            b'Z' | b'X' | b'x' | b'z' => {
                if let Some(r) = s.strip_prefix('Z') { s = r; off = Some(0); continue; }
                s = s.strip_prefix("GMT").or(s.strip_prefix("UTC")).unwrap_or(s);
                off = Some(0);
                if s.starts_with(['+', '-']) { let k = 1 + s[1..].bytes().take_while(|c| c.is_ascii_digit() || *c == b':').count(); let d = s[1..k].replace(':', ""); let v = d.parse::<i64>().ok()?; let v = if d.len() < 3 { v * 3600 } else { v / 100 * 3600 + v % 100 * 60 }; off = Some(if s.starts_with('-') { -v } else { v }); s = &s[k..]; }
                else { s = s.trim_start_matches(|c: char| c.is_ascii_alphabetic()); }
            }
            _ => return None,
        }
    }
    if !s.trim().is_empty() || !(0..12).contains(&t.mon) || !(1..=31).contains(&t.day) || t.hour > 24 || t.min > 59 || t.sec > 60 { return None; }
    if pm == Some(true) { t.hour = t.hour % 12 + 12; }
    let n = seconds(&t);
    Some((n - off.unwrap_or_else(|| local(n, zone))) as f64 + part)
}
/// Quanto è lontano da Greenwich un orologio che lì segna `n`.
fn local(n: i64, zone: &str) -> i64 { let a = n - time::offset(zone, n as f64).0; time::offset(zone, a as f64).0 }

/// Lingua e fuso vuoti: quelli della persona.
#[derive(Default, Clone)]
struct Dates { date: usize, time: usize, pattern: Option<String>, lang: Option<String>, zone: String, soft: bool, iso: bool }
impl Dates {
    fn lang(&self) -> String { self.lang.clone().unwrap_or_else(cf::lang) }
    fn pattern(&self) -> String { if self.iso { return "yyyy-MM-dd'T'HH:mm:ssXXXXX".into(); } self.pattern.clone().unwrap_or_else(|| pattern(&self.lang(), self.date, self.time)) }
    fn said(&self, at: f64) -> String { told(at + SINCE_1970, if self.iso { "GMT" } else { &self.zone }, &self.pattern(), &self.lang()) }
}
unsafe extern "C" fn dates_die(o: Ref) { lose::<Dates>(o, 1) }
unsafe fn dates<'a>(o: Ref) -> &'a mut Dates { state(o, 1) }
unsafe fn many(l: &str) -> Ref { listing(l.split(' ').map(|t| words(t))) }
use crate::coll::listing;
class! { NSFormatter: NSObject;
    - "stringForObjectValue:"(_o, _x: Ref) -> Ref { 0 }
    - "copyWithZone:"(o, _z: usize) -> Ref { objc_retain(o) }
}
class! { NSDateFormatter: NSFormatter, 1 dies dates_die;
    + "localizedStringFromDate:dateStyle:timeStyle:"(_c, d: Ref, a: usize, b: usize) -> Ref { words(&Dates { date: a, time: b, ..Dates::default() }.said(CFDateGetAbsoluteTime(d))) }
    + "setDefaultFormatterBehavior:"(_c, _n: usize) {}
    + "dateFormatFromTemplate:options:locale:"(_c, t: Ref, _n: usize, l: Ref) -> Ref {
        // Quello che chiede il modello, nell'ordine del paese.
        let (t, l) = (string(t), string(l));
        let (d, h) = (t.contains('d'), t.contains(['H', 'h', 'j']));
        let mut p = if t.contains("MMMM") { if t.contains('E') { pattern(&l, 4, 0) } else { pattern(&l, 3, 0) } } else if t.contains("MMM") { pattern(&l, 2, 0) } else if t.contains('M') || d { pattern(&l, 1, 0) } else { String::new() };
        if !t.contains('y') { p = p.trim_end_matches(['y', ' ', ',', '/', '.', '-']).trim_end_matches("'de'").trim_end().into(); }
        if h { if !p.is_empty() { p += ", "; } p += &pattern(&l, 0, if t.contains('s') { 2 } else { 1 }); }
        words(&p)
    }
    - "copyWithZone:"(o, _z: usize) -> Ref { let n = send!(send!(*(o as *const Ref), "alloc"), "init"); *dates(n) = dates(o).clone(); n }
    - "setDateFormat:"(o, p: Ref) { dates(o).pattern = Some(string(p)); }
    - "dateFormat"(o) -> Ref { words(&dates(o).pattern()) }
    - "setLocalizedDateFormatFromTemplate:"(o, t: Ref) { let p = send!(*(o as *const Ref), "dateFormatFromTemplate:options:locale:", t, 0usize, words(&dates(o).lang())); dates(o).pattern = Some(string(p)); }
    - "setDateStyle:"(o, n: usize) { let d = dates(o); (d.date, d.pattern) = (n, None); }
    - "setTimeStyle:"(o, n: usize) { let d = dates(o); (d.time, d.pattern) = (n, None); }
    - "dateStyle"(o) -> usize { dates(o).date }
    - "timeStyle"(o) -> usize { dates(o).time }
    - "setLocale:"(o, l: Ref) { dates(o).lang = (l != 0).then(|| string(l)); }
    - "locale"(o) -> Ref { auto(made(Locale(dates(o).lang()))) }
    - "setTimeZone:"(o, z: Ref) { dates(o).zone = zone_of(z); }
    - "timeZone"(o) -> Ref { if dates(o).zone.is_empty() { auto(CFTimeZoneCopySystem()) } else { auto(made(Zone(dates(o).zone.clone()))) } }
    - "setLenient:"(o, y: bool) { dates(o).soft = y; }
    - "isLenient"(o) -> bool { dates(o).soft }
    - "setCalendar:"(_o, _c: Ref) {}
    - "calendar"(_o) -> Ref { auto(CFCalendarCopyCurrent()) }
    - "setFormatterBehavior:"(_o, _n: usize) {}
    - "setDoesRelativeDateFormatting:"(_o, _y: bool) {}
    - "setDefaultDate:"(_o, _d: Ref) {}
    - "stringFromDate:"(o, d: Ref) -> Ref { if d == 0 { return 0; } words(&dates(o).said(CFDateGetAbsoluteTime(d))) }
    - "stringForObjectValue:"(o, d: Ref) -> Ref { if is_kind(d, &NSDate.class) { send!(o, "stringFromDate:", d) } else { 0 } }
    - "dateFromString:"(o, s: Ref) -> Ref { let d = dates(o); if s == 0 { return 0; } heard(&string(s), &d.zone, &d.pattern(), &d.lang()).map_or(0, |t| auto(made(Date(t - SINCE_1970)))) }
    - "monthSymbols"(o) -> Ref { many(tongue(&dates(o).lang()).months) }
    - "standaloneMonthSymbols"(o) -> Ref { many(tongue(&dates(o).lang()).months) }
    - "shortMonthSymbols"(o) -> Ref { many(tongue(&dates(o).lang()).mon) }
    - "shortStandaloneMonthSymbols"(o) -> Ref { many(tongue(&dates(o).lang()).mon) }
    - "weekdaySymbols"(o) -> Ref { many(tongue(&dates(o).lang()).days) }
    - "standaloneWeekdaySymbols"(o) -> Ref { many(tongue(&dates(o).lang()).days) }
    - "shortWeekdaySymbols"(o) -> Ref { many(tongue(&dates(o).lang()).day) }
    - "shortStandaloneWeekdaySymbols"(o) -> Ref { many(tongue(&dates(o).lang()).day) }
    - "AMSymbol"(o) -> Ref { words(tongue(&dates(o).lang()).halves[0]) }
    - "PMSymbol"(o) -> Ref { words(tongue(&dates(o).lang()).halves[1]) }
}
class! { NSISO8601DateFormatter: NSDateFormatter;
    - "init"(o) -> Ref { dates(o).iso = true; o }
    - "setFormatOptions:"(_o, _n: usize) {}
}

// I numeri.
#[derive(Clone)]
struct Figures { style: usize, lang: Option<String>, least: usize, part: (usize, usize), grouped: bool, point: Option<String>, group: Option<String>, sign: Option<String>, before: Option<String>, after: Option<String>, times: f64, round: usize }
impl Default for Figures { fn default() -> Figures { Figures { style: 0, lang: None, least: 0, part: (0, 0), grouped: false, point: None, group: None, sign: None, before: None, after: None, times: 1.0, round: 4 } } }
impl Figures {
    fn lang(&self) -> String { self.lang.clone().unwrap_or_else(cf::lang) }
    /// 1 decimale, 2 moneta, 3 percento, 4 scientifico; 8, 9 e 10 sono monete.
    fn styled(&mut self, n: usize) { self.style = if matches!(n, 8..=10) { 2 } else { n }; (self.least, self.part, self.grouped, self.times) = match self.style { 1 => (1, (0, 3), true, 1.0), 2 => (1, (2, 2), true, 1.0), 3 => (1, (0, 0), true, 100.0), 4 => (1, (0, 16), false, 1.0), _ => (0, (0, 0), false, 1.0) }; }
    /// `#,##0.00`: quante cifre, se a gruppi, che cosa c'è intorno.
    fn shaped(&mut self, p: &str) {
        let p = p.split(';').next().unwrap_or("");
        let a = p.find(['#', '0', ',', '.']).unwrap_or(p.len());
        let z = a + p[a..].find(|c| !matches!(c, '#' | '0' | ',' | '.')).unwrap_or(p.len() - a);
        let (whole, part) = p[a..z].split_once('.').unwrap_or((&p[a..z], ""));
        self.least = whole.matches('0').count();
        self.part = (part.matches('0').count(), part.len());
        self.grouped = whole.contains(',');
        let clean = |t: &str| t.replace('\'', "").replace('¤', money(&self.lang()).1);
        (self.before, self.after) = (Some(clean(&p[..a])), Some(clean(&p[z..])));
        self.times = if p.contains('%') { 100.0 } else { 1.0 };
    }
    fn said(&self, v: f64) -> String {
        let (l, t) = (self.lang(), tongue(&self.lang()));
        if v.is_nan() { return "NaN".into(); }
        let point = self.point.as_deref().unwrap_or(t.point);
        let v = v * self.times;
        if self.style == 4 { return alloc::format!("{v:E}").replace('.', point); }
        // Il modo normale va al pari quando è a metà; gli altri li fa il conto.
        let ten = pow(10.0, self.part.1.min(15) as f64);
        let a = v.abs() * ten;
        let a = match (self.round, v < 0.0) { (0, false) | (1, true) | (3, _) => ceil(a) / ten, (0, true) | (1, false) | (2, _) => floor(a) / ten, (6, _) => floor(a + 0.5) / ten, _ => v.abs() };
        let s = if a.is_infinite() { "∞".into() } else { alloc::format!("{a:.*}", self.part.1.min(20)) };
        let (whole, part) = s.split_once('.').unwrap_or((&s, ""));
        let part = &part[..part.len() - part.bytes().skip(self.part.0).collect::<Vec<_>>().iter().rev().take_while(|c| **c == b'0').count()];
        let mut whole: String = if whole == "0" && self.least == 0 && !part.is_empty() { String::new() } else { alloc::format!("{whole:0>0$}", self.least) };
        if self.grouped { let mut i = whole.len(); while i > 3 { i -= 3; whole.insert_str(i, self.group.as_deref().unwrap_or(t.group)); } }
        let sign = self.sign.as_deref().unwrap_or(money(&l).1);
        let (b, z) = match self.style { 2 if t.after => (String::new(), ["\u{A0}", sign].concat()), 2 if t.code == "en" => (sign.into(), String::new()), 2 => ([sign, "\u{A0}"].concat(), String::new()), 3 if matches!(t.code, "de" | "fr" | "es") => (String::new(), "\u{A0}%".into()), 3 => (String::new(), "%".into()), _ => Default::default() };
        [if v < 0.0 && s.bytes().any(|c| matches!(c, b'1'..=b'9')) { "-" } else { "" }, self.before.as_deref().unwrap_or(&b), &whole, if part.is_empty() { "" } else { point }, part, self.after.as_deref().unwrap_or(&z)].concat()
    }
    fn heard(&self, s: &str) -> Option<f64> {
        let t = tongue(&self.lang());
        let l = self.lang();
        let mut s = String::from(s.trim());
        for x in [self.before.as_deref().unwrap_or(""), self.after.as_deref().unwrap_or(""), self.sign.as_deref().unwrap_or(money(&l).1), "%", "\u{A0}"] { if !x.is_empty() && (self.style > 1 || self.before.is_some()) { s = s.replace(x, ""); } }
        if self.grouped { s = s.replace(self.group.as_deref().unwrap_or(t.group), ""); }
        s.replace(self.point.as_deref().unwrap_or(t.point), ".").trim().parse::<f64>().ok().map(|v| v / self.times)
    }
}
unsafe extern "C" fn figures_die(o: Ref) { lose::<Figures>(o, 1) }
unsafe fn figures<'a>(o: Ref) -> &'a mut Figures { state(o, 1) }
unsafe fn text_or(r: Ref) -> Option<String> { (r != 0).then(|| string(r)) }
unsafe fn plain(v: f64) -> Ref { auto(made(if v == trunc(v) && v.abs() < 9e15 { Int(v as i64, 4) } else { Real(v, 6) })) }
class! { NSNumberFormatter: NSFormatter, 1 dies figures_die;
    + "localizedStringFromNumber:numberStyle:"(_c, n: Ref, s: usize) -> Ref { let mut f = Figures::default(); f.styled(s); words(&f.said(real(n))) }
    + "setDefaultFormatterBehavior:"(_c, _n: usize) {}
    - "copyWithZone:"(o, _z: usize) -> Ref { let n = send!(send!(*(o as *const Ref), "alloc"), "init"); *figures(n) = figures(o).clone(); n }
    - "setNumberStyle:"(o, n: usize) { figures(o).styled(n) }
    - "setLocalizesFormat:"(_o, _b: bool) {} - "localizesFormat"(_o) -> bool { true }
    - "numberStyle"(o) -> usize { figures(o).style }
    - "setLocale:"(o, l: Ref) { figures(o).lang = text_or(l); }
    - "locale"(o) -> Ref { auto(made(Locale(figures(o).lang()))) }
    - "setMinimumFractionDigits:"(o, n: usize) { let f = figures(o); f.part = (n, f.part.1.max(n)); }
    - "setMaximumFractionDigits:"(o, n: usize) { let f = figures(o); f.part = (f.part.0.min(n), n); }
    - "minimumFractionDigits"(o) -> usize { figures(o).part.0 }
    - "maximumFractionDigits"(o) -> usize { figures(o).part.1 }
    - "setMinimumIntegerDigits:"(o, n: usize) { figures(o).least = n; }
    - "setMaximumIntegerDigits:"(_o, _n: usize) {}
    - "setUsesGroupingSeparator:"(o, y: bool) { figures(o).grouped = y; }
    - "setHasThousandSeparators:"(o, y: bool) { figures(o).grouped = y; }
    - "setGroupingSize:"(_o, _n: usize) {}
    - "setGroupingSeparator:"(o, t: Ref) { figures(o).group = text_or(t); }
    - "setThousandSeparator:"(o, t: Ref) { figures(o).group = text_or(t); }
    - "setDecimalSeparator:"(o, t: Ref) { figures(o).point = text_or(t); }
    - "groupingSeparator"(o) -> Ref { let f = figures(o); words(f.group.as_deref().unwrap_or(tongue(&f.lang()).group)) }
    - "decimalSeparator"(o) -> Ref { let f = figures(o); words(f.point.as_deref().unwrap_or(tongue(&f.lang()).point)) }
    - "setCurrencySymbol:"(o, t: Ref) { figures(o).sign = text_or(t); }
    - "setCurrencyCode:"(o, t: Ref) { let t = string(t); figures(o).sign = Some(match &*t { "EUR" => "€".into(), "USD" => "$".into(), "GBP" => "£".into(), "JPY" => "¥".into(), _ => t }); }
    - "currencySymbol"(o) -> Ref { let f = figures(o); words(f.sign.as_deref().unwrap_or(money(&f.lang()).1)) }
    - "setPositiveFormat:"(o, t: Ref) { figures(o).shaped(&string(t)) }
    - "setNegativeFormat:"(_o, _t: Ref) {}
    - "setFormat:"(o, t: Ref) { figures(o).shaped(&string(t)) }
    - "setPositivePrefix:"(o, t: Ref) { figures(o).before = text_or(t); }
    - "setPositiveSuffix:"(o, t: Ref) { figures(o).after = text_or(t); }
    - "setMultiplier:"(o, n: Ref) { figures(o).times = if n == 0 { 1.0 } else { real(n) }; }
    - "setRoundingMode:"(o, n: usize) { figures(o).round = n; }
    - "setFormatterBehavior:"(_o, _n: usize) {}
    - "setAllowsFloats:"(o, y: bool) { if !y { figures(o).part = (0, 0); } }
    - "setLenient:"(_o, _y: bool) {}
    - "setGeneratesDecimalNumbers:"(_o, _y: bool) {}
    - "setMinimum:"(_o, _n: Ref) {}
    - "setMaximum:"(_o, _n: Ref) {}
    - "setZeroSymbol:"(_o, _t: Ref) {}
    - "setNilSymbol:"(_o, _t: Ref) {}
    - "stringFromNumber:"(o, n: Ref) -> Ref { if n == 0 { 0 } else { words(&figures(o).said(real(n))) } }
    - "stringForObjectValue:"(o, n: Ref) -> Ref { if is_kind(n, &NSNumber.class) { words(&figures(o).said(real(n))) } else { 0 } }
    - "numberFromString:"(o, t: Ref) -> Ref { figures(o).heard(&string(t)).map_or(0, |v| plain(v)) }
    - "getObjectValue:forString:errorDescription:"(o, to: *mut Ref, t: Ref, _e: *mut Ref) -> bool { let v = figures(o).heard(&string(t)); if let (Some(v), false) = (v, to.is_null()) { *to = plain(v); } v.is_some() }
}
class! { NSByteCountFormatter: NSFormatter;
    + "stringFromByteCount:countStyle:"(_c, n: i64, how: isize) -> Ref {
        let k = if how == 3 { 1024.0 } else { 1000.0 };
        let (mut v, mut i) = (n as f64, 0);
        while v.abs() >= k && i < 5 { v /= k; i += 1; }
        let mut f = Figures::default();
        f.styled(1);
        f.part = (0, match i { 0 | 1 => 0, 2 => 1, _ => 2 });
        words(&alloc::format!("{} {}", f.said(v), ["byte", "KB", "MB", "GB", "TB", "PB"][i]))
    }
    - "stringFromByteCount:"(_o, n: i64) -> Ref { send!(&raw const NSByteCountFormatter as Ref, "stringFromByteCount:countStyle:", n, 0isize) }
    - "setCountStyle:"(_o, _n: isize) {}
    - "setAllowedUnits:"(_o, _n: usize) {}
}

// Il calendario. Ogni parte ha un numero, che è anche il suo bit: anno 2, mese 3, giorno 4, ora 5, minuto 6, secondo 7, giorno della settimana 9…
const NONE: isize = isize::MAX;
#[derive(Clone)]
struct Parts([isize; 22]);
impl Default for Parts { fn default() -> Parts { Parts([NONE; 22]) } }
fn parts(at: f64, zone: &str, first: usize) -> Parts {
    let t = split(floor(at) as i64 + time::offset(zone, at).0);
    let mut p = Parts::default();
    let w = week(&t);
    // La settimana del mese comincia dal giorno del paese.
    let lead = (t.wday - (t.day - 1) - (first as i32 - 1)).rem_euclid(7);
    for (i, v) in [(1, 1), (2, t.year as i64 + 1900), (3, t.mon as i64 + 1), (4, t.day as i64), (5, t.hour as i64), (6, t.min as i64), (7, t.sec as i64), (8, w.1 as i64), (9, t.wday as i64 + 1), (10, (t.day as i64 - 1) / 7 + 1), (11, t.mon as i64 / 3 + 1), (12, ((t.day - 1 + lead) / 7 + 1) as i64), (13, w.1 as i64), (14, w.0), (15, ((at - floor(at)) * 1e9) as i64)] { p.0[i] = v as isize; }
    p
}
fn whole_date(p: &Parts, zone: &str) -> f64 {
    let g = |i: usize, d: isize| if p.0[i] == NONE { d as i64 } else { p.0[i] as i64 };
    let n = days(g(2, 1), g(3, 1), 1) * 86400 + (g(4, 1) - 1) * 86400 + g(5, 0) * 3600 + g(6, 0) * 60 + g(7, 0);
    (n - local(n, zone)) as f64 + g(15, 0) as f64 / 1e9
}
/// Anni e mesi portano allo stesso giorno, o all'ultimo del mese; giorni e settimane alla stessa ora; il resto sono secondi.
fn moved(at: f64, by: &Parts, zone: &str) -> f64 {
    let g = |i: usize| if by.0[i] == NONE { 0 } else { by.0[i] as i64 };
    let mut at = at;
    let (months, far) = (g(2) * 12 + g(3) + g(11) * 3, g(4) + (g(8) + g(12) + g(13)) * 7 + g(9));
    if months != 0 || far != 0 {
        let mut p = parts(at, zone, 1);
        let m = p.0[2] as i64 * 12 + p.0[3] as i64 - 1 + months;
        let last = days(m.div_euclid(12), m.rem_euclid(12) + 2, 1) - days(m.div_euclid(12), m.rem_euclid(12) + 1, 1);
        (p.0[2], p.0[3], p.0[4]) = (m.div_euclid(12) as isize, m.rem_euclid(12) as isize + 1, p.0[4].min(last as isize) + far as isize);
        at = whole_date(&p, zone);
    }
    at + (g(5) * 3600 + g(6) * 60 + g(7)) as f64 + g(15) as f64 / 1e9
}
fn between(a: f64, b: f64, units: usize, zone: &str) -> Parts {
    // Le parti già trovate si sommano tutte insieme da `a`: un 29 febbraio non diventa un 28 per strada.
    let (mut p, mut by, mut at) = (Parts::default(), Parts::default(), a);
    for (i, len) in [(2, 365.2425 * 86400.0), (3, 30.436875 * 86400.0), (13, 7.0 * 86400.0), (8, 7.0 * 86400.0), (4, 86400.0), (5, 3600.0), (6, 60.0), (7, 1.0), (15, 1e-9)] {
        if units & 1 << i == 0 { continue; }
        let mut n = trunc((b - at) / len) as isize + if b < at { -1 } else { 1 };
        let mut go = |n: isize| { by.0[i] = n; moved(a, &by, zone) };
        if len >= 1.0 { while if b < a { go(n) < b } else { go(n) > b } && n != 0 { n += if b < a { 1 } else { -1 }; } }
        p.0[i] = n;
        at = go(n);
    }
    p
}
/// Il primo secondo dell'unità che contiene `at`, e il primo di quella dopo.
fn span(at: f64, unit: usize, zone: &str, first: usize) -> (f64, f64) {
    let mut p = parts(at, zone, first);
    let i = unit.trailing_zeros() as usize;
    if matches!(i, 8 | 12 | 13 | 14) { p.0[4] -= (p.0[9] - first as isize).rem_euclid(7); }
    if i == 11 { p.0[3] -= (p.0[3] - 1) % 3; }
    for k in (if matches!(i, 8 | 9 | 10 | 12 | 13) { 5 } else if i == 11 { 4 } else { i + 1 })..8 { p.0[k] = if k < 5 { 1 } else { 0 }; }
    p.0[15] = 0;
    let a = whole_date(&p, zone);
    let mut by = Parts::default();
    by.0[if matches!(i, 9 | 10) { 4 } else { i }] = 1;
    (a, moved(a, &by, zone))
}
unsafe extern "C" fn parts_die(o: Ref) { lose::<Parts>(o, 1); objc_release(crate::coll::field(o, 2)); objc_release(crate::coll::field(o, 3)) }
unsafe fn parts_of<'a>(o: Ref) -> &'a mut Parts { state(o, 1) }
macro_rules! fields { ($($get:literal $set:literal $i:literal;)*) => { class! { NSDateComponents: NSObject, 3 dies parts_die;
    $( - $get(o) -> isize { parts_of(o).0[$i] } - $set(o, n: isize) { parts_of(o).0[$i] = n; } )*
    - "valueForComponent:"(o, u: usize) -> isize { parts_of(o).0[(u.trailing_zeros() as usize).min(21)] }
    - "setValue:forComponent:"(o, n: isize, u: usize) { parts_of(o).0[(u.trailing_zeros() as usize).min(21)] = n; }
    - "week"(o) -> isize { parts_of(o).0[8] }
    - "setWeek:"(o, n: isize) { parts_of(o).0[8] = n; }
    - "calendar"(o) -> Ref { crate::coll::field(o, 2) }
    - "setCalendar:"(o, c: Ref) { crate::coll::keep(o, 2, c) }
    - "timeZone"(o) -> Ref { crate::coll::field(o, 3) }
    - "setTimeZone:"(o, z: Ref) { crate::coll::keep(o, 3, z) }
    - "date"(o) -> Ref { let c = crate::coll::field(o, 2); if c == 0 { 0 } else { send!(c, "dateFromComponents:", o) } }
    - "isLeapMonth"(_o) -> bool { false }
    - "copyWithZone:"(o, _z: usize) -> Ref { let n = send!(send!(*(o as *const Ref), "alloc"), "init"); *parts_of(n) = parts_of(o).clone(); n }
} } }
fields! { "era" "setEra:" 1; "year" "setYear:" 2; "month" "setMonth:" 3; "day" "setDay:" 4; "hour" "setHour:" 5; "minute" "setMinute:" 6; "second" "setSecond:" 7; "weekday" "setWeekday:" 9; "weekdayOrdinal" "setWeekdayOrdinal:" 10; "quarter" "setQuarter:" 11; "weekOfMonth" "setWeekOfMonth:" 12; "weekOfYear" "setWeekOfYear:" 13; "yearForWeekOfYear" "setYearForWeekOfYear:" 14; "nanosecond" "setNanosecond:" 15; }

#[derive(Default, Clone)]
struct Calendar { zone: String, lang: Option<String>, first: usize }
impl Calendar { fn first(&self) -> usize { if self.first == 0 { first_day(&self.lang.clone().unwrap_or_else(cf::lang)) } else { self.first } } }
unsafe extern "C" fn calendar_die(o: Ref) { lose::<Calendar>(o, 1) }
unsafe fn calendar<'a>(o: Ref) -> &'a mut Calendar { state(o, 1) }
unsafe fn at(d: Ref) -> f64 { CFDateGetAbsoluteTime(d) + SINCE_1970 }
unsafe fn dated(t: f64) -> Ref { auto(made(Date(t - SINCE_1970))) }
unsafe fn given(p: Parts, units: usize) -> Ref { let o = auto(make(&raw const NSDateComponents.class as *mut Class, 0)); *parts_of(o) = p; for i in 0..22 { if units & 1 << i == 0 { parts_of(o).0[i] = NONE; } } o }
class! { NSCalendar: NSObject, 1 dies calendar_die;
    + "currentCalendar"(_c) -> Ref { auto(CFCalendarCopyCurrent()) }
    + "autoupdatingCurrentCalendar"(_c) -> Ref { auto(CFCalendarCopyCurrent()) }
    + "calendarWithIdentifier:"(_c, _n: Ref) -> Ref { auto(CFCalendarCopyCurrent()) }
    - "initWithCalendarIdentifier:"(o, _n: Ref) -> Ref { o }
    - "calendarIdentifier"(_o) -> Ref { words("gregorian") }
    - "copyWithZone:"(o, _z: usize) -> Ref { let n = CFCalendarCopyCurrent(); *calendar(n) = calendar(o).clone(); n }
    - "setTimeZone:"(o, z: Ref) { calendar(o).zone = zone_of(z); }
    - "timeZone"(o) -> Ref { auto(CFCalendarCopyTimeZone(o)) }
    - "setLocale:"(o, l: Ref) { calendar(o).lang = text_or(l); }
    - "locale"(o) -> Ref { auto(made(Locale(calendar(o).lang.clone().unwrap_or_else(cf::lang)))) }
    - "firstWeekday"(o) -> usize { calendar(o).first() }
    - "setFirstWeekday:"(o, n: usize) { calendar(o).first = n; }
    - "minimumDaysInFirstWeek"(o) -> usize { if calendar(o).first() == 1 { 1 } else { 4 } }
    - "setMinimumDaysInFirstWeek:"(_o, _n: usize) {}
    - "components:fromDate:"(o, u: usize, d: Ref) -> Ref { let c = calendar(o); given(parts(at(d), &c.zone, c.first()), u) }
    - "componentsInTimeZone:fromDate:"(o, z: Ref, d: Ref) -> Ref { given(parts(at(d), &zone_of(z), calendar(o).first()), usize::MAX) }
    - "component:fromDate:"(o, u: usize, d: Ref) -> isize { let c = calendar(o); parts(at(d), &c.zone, c.first()).0[(u.trailing_zeros() as usize).min(21)] }
    - "components:fromDate:toDate:options:"(o, u: usize, a: Ref, b: Ref, _n: usize) -> Ref { given(between(at(a), at(b), u, &calendar(o).zone), u) }
    - "dateFromComponents:"(o, p: Ref) -> Ref { let z = match send!(p, "timeZone") { 0 => calendar(o).zone.clone(), z => zone_of(z) }; dated(whole_date(parts_of(p), &z)) }
    - "dateByAddingComponents:toDate:options:"(o, p: Ref, d: Ref, _n: usize) -> Ref { dated(moved(at(d), parts_of(p), &calendar(o).zone)) }
    - "dateByAddingUnit:value:toDate:options:"(o, u: usize, n: isize, d: Ref, _h: usize) -> Ref { let mut p = Parts::default(); p.0[(u.trailing_zeros() as usize).min(21)] = n; dated(moved(at(d), &p, &calendar(o).zone)) }
    - "startOfDayForDate:"(o, d: Ref) -> Ref { let c = calendar(o); dated(span(at(d), 16, &c.zone, c.first()).0) }
    - "rangeOfUnit:startDate:interval:forDate:"(o, u: usize, s: *mut Ref, n: *mut f64, d: Ref) -> bool { let c = calendar(o); let (a, b) = span(at(d), u, &c.zone, c.first()); if !s.is_null() { *s = dated(a); } if !n.is_null() { *n = b - a; } true }
    - "rangeOfUnit:inUnit:forDate:"(o, small: usize, big: usize, d: Ref) -> Range { let c = calendar(o); let (a, b) = span(at(d), big, &c.zone, c.first()); let i = (small.trailing_zeros() as usize).min(21); let n = between(a, b, 1 << if matches!(i, 9 | 10) { 4 } else { i }, &c.zone).0[if matches!(i, 9 | 10) { 4 } else { i }]; Range { at: matches!(i, 3 | 4 | 8..=14) as isize, n: if n == NONE { 0 } else { n.max(1) } } }
    - "ordinalityOfUnit:inUnit:forDate:"(o, small: usize, big: usize, d: Ref) -> isize { let c = calendar(o); let i = match (small.trailing_zeros() as usize).min(21) { 9 | 10 => 4, i => i }; between(span(at(d), big, &c.zone, c.first()).0, at(d), 1 << i, &c.zone).0[i] + 1 }
    - "isDate:inSameDayAsDate:"(o, a: Ref, b: Ref) -> bool { let c = calendar(o); span(at(a), 16, &c.zone, 1).0 == span(at(b), 16, &c.zone, 1).0 }
    - "isDate:equalToDate:toUnitGranularity:"(o, a: Ref, b: Ref, u: usize) -> bool { let c = calendar(o); span(at(a), u, &c.zone, c.first()).0 == span(at(b), u, &c.zone, c.first()).0 }
    - "isDateInToday:"(o, a: Ref) -> bool { let c = calendar(o); span(at(a), 16, &c.zone, 1).0 == span(CFAbsoluteTimeGetCurrent() + SINCE_1970, 16, &c.zone, 1).0 }
    - "isDateInWeekend:"(o, a: Ref) -> bool { matches!(parts(at(a), &calendar(o).zone, 1).0[9], 1 | 7) }
    - "monthSymbols"(_o) -> Ref { many(tongue(&cf::lang()).months) }
    - "standaloneMonthSymbols"(_o) -> Ref { many(tongue(&cf::lang()).months) }
    - "shortMonthSymbols"(_o) -> Ref { many(tongue(&cf::lang()).mon) }
    - "weekdaySymbols"(_o) -> Ref { many(tongue(&cf::lang()).days) }
    - "shortWeekdaySymbols"(_o) -> Ref { many(tongue(&cf::lang()).day) }
}

// Gli stessi, coi nomi di CoreFoundation.
unsafe extern "C" fn v_apart(c: Ref, t: f64, what: *const u8, va: fmt::Va) -> u8 { let k = calendar(c); let p = parts(t + SINCE_1970, &k.zone, k.first()); for &l in bytes(what) { let to = fmt::next(va) as *mut i32; if let Some(i) = letter(l) { *to = p.0[i] as i32; } } 1 }
unsafe fn listed_parts(what: *const u8, va: fmt::Va) -> Parts { let mut p = Parts::default(); for &l in bytes(what) { let n = fmt::next(va) as i32; if let Some(i) = letter(l) { p.0[i] = n as isize; } } p }
unsafe extern "C" fn v_together(c: Ref, to: *mut f64, what: *const u8, va: fmt::Va) -> u8 { *to = whole_date(&listed_parts(what, va), &calendar(c).zone) - SINCE_1970; 1 }
unsafe extern "C" fn v_add(c: Ref, t: *mut f64, _how: usize, what: *const u8, va: fmt::Va) -> u8 { *t = moved(*t + SINCE_1970, &listed_parts(what, va), &calendar(c).zone) - SINCE_1970; 1 }
fn letter(l: u8) -> Option<usize> { Some(match l { b'G' => 1, b'y' => 2, b'M' => 3, b'd' => 4, b'H' => 5, b'm' => 6, b's' => 7, b'w' => 13, b'E' => 9, b'F' => 10, b'Q' => 11, b'W' => 12, b'Y' => 14, _ => return None }) }
variadic! { CFCalendarComposeAbsoluteTime 4 v_together; CFCalendarAddComponents 5 v_add; }
/// Gli argomenti decimali non spostano il conto di quelli interi: il quarto è qui il terzo.
unsafe extern "C" fn _hmac_apart(c: Ref, what: *const u8, va: fmt::Va, t: f64) -> u8 { v_apart(c, t, what, va) }
variadic! { CFCalendarDecomposeAbsoluteTime 3 _hmac_apart; }
c! {
    fn CFCalendarCopyCurrent() -> Ref { make(&raw const NSCalendar.class as *mut Class, 0) }
    fn CFCalendarCreateWithIdentifier(_a: usize, _n: Ref) -> Ref { CFCalendarCopyCurrent() }
    fn CFCalendarGetIdentifier(_c: Ref) -> Ref { kCFGregorianCalendar as *const _ as Ref }
    fn CFCalendarGetFirstWeekday(c: Ref) -> isize { calendar(c).first() as isize }
    fn CFCalendarSetFirstWeekday(c: Ref, n: isize) { calendar(c).first = n as usize; }
    fn CFCalendarGetMinimumDaysInFirstWeek(c: Ref) -> isize { if calendar(c).first() == 1 { 1 } else { 4 } }
    fn CFCalendarCopyTimeZone(c: Ref) -> Ref { if calendar(c).zone.is_empty() { CFTimeZoneCopySystem() } else { made(Zone(calendar(c).zone.clone())) } }
    fn CFCalendarSetTimeZone(c: Ref, z: Ref) { calendar(c).zone = zone_of(z); }
    fn CFCalendarSetLocale(c: Ref, l: Ref) { calendar(c).lang = text_or(l); }
    fn CFCalendarGetTimeRangeOfUnit(c: Ref, u: usize, t: f64, a: *mut f64, n: *mut f64) -> u8 { let k = calendar(c); let (x, y) = span(t + SINCE_1970, u, &k.zone, k.first()); if !a.is_null() { *a = x - SINCE_1970; } if !n.is_null() { *n = y - x; } 1 }

    fn CFDateFormatterCreate(_a: usize, l: Ref, d: isize, t: isize) -> Ref { let o = make(&raw const NSDateFormatter.class as *mut Class, 0); let f = dates(o); (f.lang, f.date, f.time) = (text_or(l), d.max(0) as usize, t.max(0) as usize); o }
    fn CFDateFormatterGetFormat(o: Ref) -> Ref { send!(o, "dateFormat") }
    fn CFDateFormatterSetFormat(o: Ref, p: Ref) { dates(o).pattern = Some(string(p)); }
    fn CFDateFormatterCreateDateFormatFromTemplate(_a: usize, t: Ref, n: usize, l: Ref) -> Ref { held(send!(&raw const NSDateFormatter as Ref, "dateFormatFromTemplate:options:locale:", t, n, l)) }
    fn CFDateFormatterCreateStringWithDate(_a: usize, o: Ref, d: Ref) -> Ref { cf::new(&dates(o).said(CFDateGetAbsoluteTime(d))) }
    fn CFDateFormatterCreateStringWithAbsoluteTime(_a: usize, o: Ref, t: f64) -> Ref { cf::new(&dates(o).said(t)) }
    fn CFDateFormatterGetAbsoluteTimeFromString(o: Ref, s: Ref, _r: usize, t: *mut f64) -> bool { let d = send!(o, "dateFromString:", s); if d != 0 && !t.is_null() { *t = CFDateGetAbsoluteTime(d); } d != 0 }
    fn CFDateFormatterCreateDateFromString(_a: usize, o: Ref, s: Ref, _r: usize) -> Ref { held(send!(o, "dateFromString:", s)) }
    fn CFDateFormatterCopyProperty(o: Ref, k: Ref) -> Ref {
        let (k, g) = (string(k), tongue(&dates(o).lang()));
        let short = k.contains("Short");
        if k.contains("Month") { held(many(if short { g.mon } else { g.months })) } else if k.contains("Weekday") { held(many(if short { g.day } else { g.days })) } else if k.contains("AMSymbol") { cf::new(g.halves[0]) } else if k.contains("PMSymbol") { cf::new(g.halves[1]) } else if k.contains("TimeZone") { held(send!(o, "timeZone")) } else { 0 }
    }
    fn CFDateFormatterSetProperty(o: Ref, k: Ref, v: Ref) { if string(k).contains("TimeZone") { dates(o).zone = zone_of(v); } }
    fn CFNumberFormatterCreate(_a: usize, l: Ref, n: isize) -> Ref { let o = make(&raw const NSNumberFormatter.class as *mut Class, 0); let f = figures(o); f.lang = text_or(l); f.styled(n as usize); if n == 0 { f.least = 1; } o }
    fn CFNumberFormatterSetFormat(o: Ref, p: Ref) { figures(o).shaped(&string(p)) }
    fn CFNumberFormatterCreateStringWithNumber(_a: usize, o: Ref, n: Ref) -> Ref { cf::new(&figures(o).said(real(n))) }
    fn CFNumberFormatterCreateStringWithValue(_a: usize, o: Ref, k: i64, p: *const u8) -> Ref { let n = CFNumberCreate(0, k, p); let r = CFNumberFormatterCreateStringWithNumber(0, o, n); CFRelease(n); r }
    fn CFNumberFormatterCreateNumberFromString(_a: usize, o: Ref, t: Ref, _r: usize, _h: usize) -> Ref { figures(o).heard(&string(t)).map_or(0, |v| held(plain(v))) }
    fn CFNumberFormatterCopyProperty(o: Ref, k: Ref) -> Ref { let k = string(k); if k.contains("DecimalSeparator") { held(send!(o, "decimalSeparator")) } else if k.contains("GroupingSeparator") { held(send!(o, "groupingSeparator")) } else if k.contains("CurrencySymbol") { held(send!(o, "currencySymbol")) } else { 0 } }
    fn CFNumberFormatterSetProperty(o: Ref, k: Ref, v: Ref) {
        let (k, f) = (string(k), figures(o));
        match k.trim_start_matches("kCFNumberFormatter").trim_end_matches("Key") {
            "CurrencySymbol" => f.sign = text_or(v), "CurrencyCode" => send!(o, "setCurrencyCode:", v => ()), "DecimalSeparator" => f.point = text_or(v), "GroupingSeparator" => f.group = text_or(v), "MinFractionDigits" => send!(o, "setMinimumFractionDigits:", int(v) => ()), "MaxFractionDigits" => send!(o, "setMaximumFractionDigits:", int(v) => ()),
            "MinIntegerDigits" => f.least = int(v) as usize, "UseGroupingSeparator" => f.grouped = real(v) != 0.0, "Multiplier" => f.times = real(v), "RoundingMode" => f.round = int(v) as usize, _ => {}
        }
    }
}
cf::names! { kCFGregorianCalendar "gregorian"; NSCalendarIdentifierGregorian "gregorian"; NSGregorianCalendar "gregorian"; }
