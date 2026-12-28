//! Orologi, date, fuso orario (`/etc/localtime`, o `TZ` con un nome di `/usr/share/zoneinfo`).
use crate::sys::fail;
use crate::thread::me;
use crate::*;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write;
use core::ptr::{null, null_mut};

/// Nanosecondi dell'orologio `c` di Linux.
pub unsafe fn nanos(c: i32) -> u64 {
    let mut t = [0u64; 2];
    raw!(228, c, t.as_mut_ptr());
    t[0] * 1_000_000_000 + t[1]
}
fn clock_id(c: i32) -> i32 {
    match c { 0 => 0, 4 | 5 | 8 | 9 => 4, 6 => 1, 12 => 2, 16 => 3, _ => -1 }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Tm { pub sec: i32, pub min: i32, pub hour: i32, pub day: i32, pub mon: i32, pub year: i32, pub wday: i32, pub yday: i32, dst: i32, off: i64, zone: usize }

/// Cambi d'ora del fuso: da quando, secondi, legale, nome. Il primo vale anche prima.
static mut ZONE: Option<Vec<(i64, i64, bool, usize)>> = None;
data! { tzname: [*const u8; 2] = [c"UTC".as_ptr().cast(); 2]; timezone: i64 = 0; daylight: i32 = 0; }

unsafe fn load() -> Vec<(i64, i64, bool, usize)> {
    let utc = alloc::vec![(i64::MIN, 0, false, c"UTC".as_ptr() as usize)];
    let path = match proc::var(c"TZ") { Some(t) if t.starts_with('/') => t, Some(t) if t.contains(',') => return rule(&t).unwrap_or(utc), Some(t) if !t.is_empty() => ["/usr/share/zoneinfo/", t.trim_start_matches(':')].concat(), Some(_) => return utc, None => "/etc/localtime".into() };
    folder::slurp(&path).ok().and_then(|b| parse(&b)).filter(|v| !v.is_empty()).unwrap_or(utc)
}
/// Gli altri fusi, letti quando servono. `GMT+0200`: sempre quello.
static mut ZONES: BTreeMap<String, Vec<(i64, i64, bool, usize)>> = BTreeMap::new();
static LOCK: thread::Lock = thread::Lock::new();
unsafe fn table(name: &str) -> &'static [(i64, i64, bool, usize)] {
    let all = &mut *&raw mut ZONES;
    if !all.contains_key(name) {
        let v = folder::slurp(&["/usr/share/zoneinfo/", name].concat()).ok().and_then(|b| parse(&b)).or_else(|| rule(name)).unwrap_or_else(|| {
            let far = name.strip_prefix("GMT").and_then(|r| r.replace(':', "").parse::<i64>().ok()).map_or(0, |h| h / 100 * 3600 + h % 100 * 60);
            alloc::vec![(i64::MIN, far, false, give(&[if far == 0 { "GMT" } else { name }.as_bytes(), b"\0"].concat()) as usize)]
        });
        all.insert(name.into(), v);
    }
    &all[name]
}
/// Secondi da Greenwich, ora legale, sigla. Nome vuoto: il fuso del computer.
pub fn offset(name: &str, t: f64) -> (i64, bool, String) {
    // SAFETY: le tabelle si leggono e si aggiungono col lucchetto; i nomi non si liberano mai.
    unsafe {
        LOCK.take();
        let (o, d, n) = if name.is_empty() { zone(math::floor(t) as i64) } else { let v = table(name); let c = v[v.partition_point(|c| c.0 <= math::floor(t) as i64).max(1) - 1]; (c.1, c.2, c.3) };
        LOCK.leave();
        (o, d, cstr(n).into())
    }
}
/// Il prossimo cambio d'ora.
pub fn change(name: &str, t: f64) -> Option<f64> { unsafe { LOCK.take(); let v = table(if name.is_empty() { "/etc/localtime" } else { name }); let r = v.iter().find(|c| c.0 as f64 > t).map(|c| c.0 as f64); LOCK.leave(); r } }
pub fn known(n: &str) -> bool { !n.is_empty() && !n.contains("..") && (n == "GMT" || n == "UTC" || n.starts_with("GMT") && offset(n, 0.0).0 != 0 || folder::stat(&["/usr/share/zoneinfo/", n].concat(), true).is_some_and(|s| s.mode >> 12 == 8)) }
pub fn names() -> Vec<String> { let mut v = alloc::vec!["GMT".into()]; for a in ["Africa", "America", "Antarctica", "Arctic", "Asia", "Atlantic", "Australia", "Europe", "Indian", "Pacific"] { v.extend(folder::names(&["/usr/share/zoneinfo/", a].concat()).unwrap_or_default().into_iter().map(|n| [a, "/", &n].concat())); } v }
/// Una data scritta come vuole `strftime`; senza fuso è quella di Greenwich.
pub fn written(f: &str, t: f64, name: Option<&str>) -> String {
    let (o, d, z) = name.map_or((0, false, "GMT".into()), |n| offset(n, t));
    let z = [&*z, "\0"].concat();
    let mut s = String::new();
    // SAFETY: `z` vive fino alla fine della scrittura.
    unsafe { show(&mut s, f.as_bytes(), &Tm { off: o, dst: d as i32, zone: z.as_ptr() as usize, ..split(math::floor(t) as i64 + o) }); }
    s
}
/// Il contrario: secondi dal 1970.
pub fn read(f: &str, t: &str, name: Option<&str>) -> Option<f64> { let mut m = Tm { day: 1, year: 70, ..Tm::default() }; (scan(t.as_bytes(), f.as_bytes(), &mut m)? == t.len()).then_some(())?; let n = join(&m); Some((n - if f.contains("%z") { m.off } else { let a = n - offset(name.unwrap_or(""), n as f64).0; offset(name.unwrap_or(""), a as f64).0 }) as f64) }
/// Il file dei fusi (RFC 8536): la seconda parte, coi numeri a 64 bit.
unsafe fn parse(b: &[u8]) -> Option<Vec<(i64, i64, bool, usize)>> {
    let n4 = |o: usize| Some(u32::from_be_bytes(b.get(o..o + 4)?.try_into().ok()?) as usize);
    let count = |o: usize| Some([n4(o + 20)?, n4(o + 24)?, n4(o + 28)?, n4(o + 32)?, n4(o + 36)?, n4(o + 40)?]);
    if !b.starts_with(b"TZif") { return None; }
    let [g, s, l, t, k, c] = count(0)?;
    let h = 44 + t * 5 + k * 6 + c + l * 8 + s + g;
    let [_, _, _, t, k, c] = count(h)?;
    let (times, which) = (h + 44, h + 44 + t * 8);
    let (kinds, names) = (which + t, which + t + k * 6);
    let text = give(&[b.get(names..names + c)?, b"\0"].concat()) as usize;
    let kind = |i: usize| Some((n4(kinds + i * 6)? as i32 as i64, *b.get(kinds + i * 6 + 4)? != 0, text + *b.get(kinds + i * 6 + 5)? as usize));
    let first = (0..k).find(|&i| kind(i).is_some_and(|k| !k.1)).unwrap_or(0);
    let mut v = Vec::new();
    let f = kind(first)?;
    v.push((i64::MIN, f.0, f.1, f.2));
    for i in 0..t {
        let k = kind(*b.get(which + i)? as usize)?;
        v.push((i64::from_be_bytes(b.get(times + i * 8..times + i * 8 + 8)?.try_into().ok()?), k.0, k.1, k.2));
    }
    // Dopo l'ultimo cambio scritto vale la regola in fondo (`CET-1CEST,M3.5.0,M10.5.0/3`): si scrivono i cambi fino al 2100.
    let rule = core::str::from_utf8(b.get(names + c + k_extra(b, h)?..)?).ok()?.trim_matches('\n');
    extend(&mut v, rule);
    Some(v)
}
fn k_extra(b: &[u8], h: usize) -> Option<usize> {
    let n4 = |o: usize| Some(u32::from_be_bytes(b.get(o..o + 4)?.try_into().ok()?) as usize);
    Some(n4(h + 28)? * 12 + n4(h + 24)? + n4(h + 20)?)
}
/// Un fuso dato con la sua regola, `CET-1CEST,M3.5.0,M10.5.0/3`: così lo dice HaikuOS, che non ha un archivio dei fusi.
unsafe fn rule(t: &str) -> Option<Vec<(i64, i64, bool, usize)>> {
    let mut v = alloc::vec![(i64::MIN, 0, false, 0)];
    extend(&mut v, t)?;
    let c = *v[1..].iter().find(|c| !c.2)?;
    v[0] = (i64::MIN, c.1, c.2, c.3);
    Some(v)
}
unsafe fn extend(v: &mut Vec<(i64, i64, bool, usize)>, rule: &str) -> Option<()> {
    let mut it = rule.split(',');
    let (names, from, to) = (it.next()?, it.next()?, it.next()?);
    let word = |s: &str| if s.starts_with('<') { s.find('>').map_or(0, |i| i + 1) } else { s.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(s.len()) };
    let secs = |s: &str| { let neg = s.starts_with('-'); let t = s.trim_start_matches(['+', '-']).split(':').zip([3600, 60, 1]).map(|(n, m)| n.parse::<i64>().unwrap_or(0) * m).sum::<i64>(); if neg { -t } else { t } };
    let a = word(names);
    let e = a + names[a..].find(|c: char| c.is_ascii_alphabetic() || c == '<')?;
    let off = -secs(&names[a..e]);
    let z = e + word(&names[e..]);
    let summer = if z < names.len() { -secs(&names[z..]) } else { off + 3600 };
    let keep = |s: &str| give(&[s.trim_matches(['<', '>']).as_bytes(), b"\0"].concat()) as usize;
    let (n0, n1) = (keep(&names[..a]), keep(&names[e..z]));
    // Mese, settimana (5: l'ultima), giorno, ora.
    let day = |r: &str, year: i64| {
        let (d, h) = r.split_once('/').unwrap_or((r, "2"));
        let mut p = d.strip_prefix('M')?.split('.').map(|x| x.parse::<i64>().unwrap_or(1));
        let (m, w, d) = (p.next()?, p.next()?, p.next()?);
        let first = days(year, m, 1);
        let mut k = first + (d - (first + 4)).rem_euclid(7) + (w - 1) * 7;
        while k >= if m == 12 { days(year + 1, 1, 1) } else { days(year, m + 1, 1) } { k -= 7; }
        Some(k * 86400 + secs(h))
    };
    let last = v.last()?.0;
    for y in 1970..2100 {
        let mut p = [(day(from, y)? - off, summer, true, n1), (day(to, y)? - summer, off, false, n0)];
        p.sort_unstable();
        v.extend(p.into_iter().filter(|c| c.0 > last));
    }
    Some(())
}
unsafe fn zone(t: i64) -> (i64, bool, usize) {
    let z = &mut *&raw mut ZONE;
    if z.is_none() { *z = Some(load()); }
    let v = z.as_ref().map_or(&[][..], |v| v);
    let c = v[v.partition_point(|c| c.0 <= t).max(1) - 1];
    (c.1, c.2, c.3)
}

/// Giorni dal 1970.
pub fn days(y: i64, m: i64, d: i64) -> i64 {
    let (y, m) = (y + (m - 1).div_euclid(12), (m - 1).rem_euclid(12) + 1);
    let y = if m <= 2 { y - 1 } else { y };
    let (era, yoe) = (y.div_euclid(400), y.rem_euclid(400));
    era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + (153 * ((m + 9) % 12) + 2) / 5 + d - 1 - 719468
}
pub fn split(t: i64) -> Tm {
    let (z, s) = (t.div_euclid(86400), t.rem_euclid(86400) as i32);
    let k = z + 719468;
    let (era, doe) = (k.div_euclid(146097), k.rem_euclid(146097));
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + (m <= 2) as i64;
    Tm { sec: s % 60, min: s / 60 % 60, hour: s / 3600, day: (doy - (153 * mp + 2) / 5 + 1) as i32, mon: m as i32 - 1, year: (y - 1900) as i32, wday: (z + 4).rem_euclid(7) as i32, yday: (z - days(y, 1, 1)) as i32, dst: 0, off: 0, zone: c"UTC".as_ptr() as usize }
}
pub fn join(t: &Tm) -> i64 {
    days(t.year as i64 + 1900, t.mon as i64 + 1, t.day as i64) * 86400 + t.hour as i64 * 3600 + t.min as i64 * 60 + t.sec as i64
}
const DAY: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const MONTH: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

unsafe fn show(o: &mut alloc::string::String, f: &[u8], t: &Tm) {
    let mut i = 0;
    while i < f.len() {
        if f[i] != b'%' || i + 1 >= f.len() { let n = f[i + 1..].iter().position(|&c| c == b'%').map_or(f.len(), |k| i + 1 + k); o.push_str(&alloc::string::String::from_utf8_lossy(&f[i..n])); i = n; continue; }
        i += 1;
        let bare = f[i] == b'-';
        while i + 1 < f.len() && matches!(f[i], b'E' | b'O' | b'-' | b'_' | b'0') { i += 1; }
        let (d, m) = (DAY[t.wday.rem_euclid(7) as usize], MONTH[t.mon.rem_euclid(12) as usize]);
        let y = t.year as i64 + 1900;
        let h12 = (t.hour + 11) % 12 + 1;
        // Settimana ISO: quella del suo giovedì.
        let iso = { let th = t.yday - (t.wday + 6) % 7 + 3; let len = |y: i64| (days(y + 1, 1, 1) - days(y, 1, 1)) as i32; if th < 0 { (y - 1, (th + len(y - 1)) / 7 + 1) } else if th >= len(y) { (y + 1, 1) } else { (y, th / 7 + 1) } };
        let two = |o: &mut alloc::string::String, v: i32| if bare { write!(o, "{v}") } else { write!(o, "{v:02}") };
        let _ = match f[i] {
            b'a' => o.write_str(&d[..3]), b'A' => o.write_str(d), b'b' | b'h' => o.write_str(&m[..3]), b'B' => o.write_str(m),
            b'c' => { show(o, b"%a %b %e %H:%M:%S %Y", t); Ok(()) } b'D' | b'x' => { show(o, b"%m/%d/%y", t); Ok(()) } b'F' => { show(o, b"%Y-%m-%d", t); Ok(()) }
            b'R' => { show(o, b"%H:%M", t); Ok(()) } b'T' | b'X' => { show(o, b"%H:%M:%S", t); Ok(()) } b'r' => { show(o, b"%I:%M:%S %p", t); Ok(()) } b'v' => { show(o, b"%e-%b-%Y", t); Ok(()) } b'+' => { show(o, b"%a %b %e %H:%M:%S %Z %Y", t); Ok(()) }
            b'C' => two(o, (y / 100) as i32), b'd' => two(o, t.day), b'e' => write!(o, "{:2}", t.day), b'H' => two(o, t.hour), b'I' => two(o, h12), b'k' => write!(o, "{:2}", t.hour), b'l' => write!(o, "{h12:2}"),
            b'j' => write!(o, "{:03}", t.yday + 1), b'm' => two(o, t.mon + 1), b'M' => two(o, t.min), b'S' => two(o, t.sec), b'n' => o.write_str("\n"), b't' => o.write_str("\t"), b'%' => o.write_str("%"),
            b'p' => o.write_str(if t.hour < 12 { "AM" } else { "PM" }), b'P' => o.write_str(if t.hour < 12 { "am" } else { "pm" }), b's' => write!(o, "{}", join(t) - t.off),
            b'u' => write!(o, "{}", (t.wday + 6) % 7 + 1), b'w' => write!(o, "{}", t.wday), b'U' => two(o, (t.yday + 7 - t.wday) / 7), b'W' => two(o, (t.yday + 7 - (t.wday + 6) % 7) / 7),
            b'G' => write!(o, "{}", iso.0), b'g' => write!(o, "{:02}", iso.0 % 100), b'V' => two(o, iso.1), b'y' => write!(o, "{:02}", y.rem_euclid(100)), b'Y' => write!(o, "{y}"),
            b'z' => write!(o, "{}{:02}{:02}", if t.off < 0 { '-' } else { '+' }, t.off.abs() / 3600, t.off.abs() / 60 % 60), b'Z' => o.write_str(if t.zone == 0 { "" } else { cstr(t.zone) }),
            c => { o.push('%'); o.push(c as char); Ok(()) }
        };
        i += 1;
    }
}
unsafe fn cstr<'a>(p: usize) -> &'a str {
    core::str::from_utf8(bytes(p as *const u8)).unwrap_or("")
}
/// Il contrario di `show`: quanti byte di `s` ha usato.
fn scan(s: &[u8], f: &[u8], t: &mut Tm) -> Option<usize> {
    let (mut k, mut i, mut pm) = (0, 0, None);
    let num = |k: &mut usize, max: usize| { while s.get(*k) == Some(&b' ') { *k += 1; } let n = s[*k..].iter().take(max).take_while(|c| c.is_ascii_digit()).count(); let v = core::str::from_utf8(&s[*k..*k + n]).ok()?.parse::<i32>().ok()?; *k += n; Some(v) };
    let name = |k: &mut usize, l: &[&str]| { let hit = |n: &&str| s.get(*k..*k + n.len()).is_some_and(|x| x.eq_ignore_ascii_case(n.as_bytes())); let i = l.iter().position(|n| hit(&&n[..3]))?; *k += if hit(&&l[i][..]) { l[i].len() } else { 3 }; Some(i as i32) };
    while i < f.len() {
        if f[i].is_ascii_whitespace() { while s.get(k).is_some_and(u8::is_ascii_whitespace) { k += 1; } i += 1; continue; }
        if f[i] != b'%' { if s.get(k) != Some(&f[i]) { return None; } (i, k) = (i + 1, k + 1); continue; }
        i += 1;
        while i < f.len() && matches!(f[i], b'E' | b'O' | b'-') { i += 1; }
        let sub = |k: &mut usize, f: &[u8], t: &mut Tm| { *k += scan(&s[*k..], f, t)?; Some(()) };
        match *f.get(i)? {
            b'Y' => t.year = num(&mut k, 4)? - 1900, b'm' => t.mon = num(&mut k, 2)? - 1, b'd' | b'e' => t.day = num(&mut k, 2)?, b'H' | b'k' => t.hour = num(&mut k, 2)?, b'I' | b'l' => t.hour = num(&mut k, 2)? % 12, b'M' => t.min = num(&mut k, 2)?, b'S' => t.sec = num(&mut k, 2)?,
            b'y' => { let y = num(&mut k, 2)?; t.year = if y < 69 { y + 100 } else { y } } b'j' => t.yday = num(&mut k, 3)? - 1, b'a' | b'A' => t.wday = name(&mut k, &DAY)?, b'b' | b'B' | b'h' => t.mon = name(&mut k, &MONTH)?,
            b'p' => { pm = Some(s.get(k)? | 32 == b'p'); k += 2; } b'T' => sub(&mut k, b"%H:%M:%S", t)?, b'D' => sub(&mut k, b"%m/%d/%y", t)?, b'F' => sub(&mut k, b"%Y-%m-%d", t)?, b'R' => sub(&mut k, b"%H:%M", t)?,
            b's' => { let n = s[k..].iter().take_while(|c| c.is_ascii_digit()).count(); let v = core::str::from_utf8(&s[k..k + n]).ok()?.parse().ok()?; k += n; *t = split(v); }
            b'z' => if s.get(k) == Some(&b'Z') { (k, t.off) = (k + 1, 0); } else { let neg = *s.get(k)? == b'-'; k += 1; let h = num(&mut k, 2)?; if s.get(k) == Some(&b':') { k += 1; } let o = (h * 60 + num(&mut k, 2)?) as i64 * 60; t.off = if neg { -o } else { o }; },
            b'Z' => k += s[k..].iter().take_while(|c| c.is_ascii_alphabetic()).count(), b'%' => { if s.get(k) != Some(&b'%') { return None; } k += 1; } b'n' | b't' => while s.get(k).is_some_and(u8::is_ascii_whitespace) { k += 1; },
            _ => return None,
        }
        i += 1;
    }
    if pm == Some(true) { t.hour = t.hour % 12 + 12; }
    if t.day > 0 { let n = days(t.year as i64 + 1900, t.mon as i64 + 1, t.day as i64); (t.wday, t.yday) = ((n + 4).rem_euclid(7) as i32, (n - days(t.year as i64 + 1900, 1, 1)) as i32); }
    Some(k)
}
unsafe fn mine() -> *mut Tm {
    me().tm.as_mut_ptr().cast()
}

c! {
    fn clock_gettime(c: i32, t: *mut u64) -> i32 { call!(228, clock_id(c), t) as i32 }
    fn clock_getres(c: i32, t: *mut u64) -> i32 { call!(229, clock_id(c), t) as i32 }
    fn clock_gettime_nsec_np(c: i32) -> u64 { nanos(clock_id(c)) }
    fn clock_settime(_c: i32, _t: usize) -> i32 { fail(1) }
    fn mach_absolute_time() -> u64 { nanos(1) }
    fn mach_timebase_info(o: *mut [u32; 2]) -> i32 { *o = [1, 1]; 0 }
    fn mach_wait_until(t: u64) -> i32 { let k = [t / 1_000_000_000, t % 1_000_000_000]; while raw!(230, 1, 1, k.as_ptr(), 0) == -4 {} 0 }
    fn gettimeofday(t: *mut i64, _z: usize) -> i32 { if !t.is_null() { let n = nanos(0); (*t, *t.add(1)) = ((n / 1_000_000_000) as i64, (n % 1_000_000_000 / 1000) as i64); } 0 }
    fn settimeofday(_t: usize, _z: usize) -> i32 { fail(1) }
    fn time(o: *mut i64) -> i64 { let t = (nanos(0) / 1_000_000_000) as i64; if !o.is_null() { *o = t; } t }
    fn clock() -> u64 { nanos(2) / 1000 }
    fn times(o: *mut [u64; 4]) -> u64 { let t = nanos(2) / 10_000_000; *o = [t, 0, 0, 0]; nanos(1) / 10_000_000 }
    fn difftime(a: i64, b: i64) -> f64 { (a - b) as f64 }
    fn nanosleep(t: *const u64, left: *mut u64) -> i32 { let r = thread::point(|| call!(35, t, left) as i32); thread::pthread_testcancel(); r }
    fn usleep(us: u32) -> i32 { let t = [us as u64 / 1_000_000, us as u64 % 1_000_000 * 1000]; nanosleep(t.as_ptr(), null_mut()) }
    fn sleep(s: u32) -> u32 { let mut l = [s as u64, 0]; if nanosleep(l.as_ptr(), l.as_mut_ptr()) < 0 { l[0] as u32 } else { 0 } }

    fn gmtime_r(t: *const i64, o: *mut Tm) -> *mut Tm { *o = split(*t); o }
    fn gmtime(t: *const i64) -> *mut Tm { gmtime_r(t, mine()) }
    fn localtime_r(t: *const i64, o: *mut Tm) -> *mut Tm { let (off, dst, name) = zone(*t); *o = Tm { dst: dst as i32, off, zone: name, ..split(*t + off) }; o }
    fn localtime(t: *const i64) -> *mut Tm { localtime_r(t, mine()) }
    fn timegm(t: *mut Tm) -> i64 { let n = join(&*t); *t = split(n); n }
    fn mktime(t: *mut Tm) -> i64 {
        let n = join(&*t);
        let a = n - zone(n).0;
        let mut r = n - zone(a).0;
        // L'ora che si ripete: quella che dice il programma.
        if (*t).dst > 0 && !zone(r).1 && zone(r - 3600).1 { r -= 3600; }
        localtime_r(&r, t);
        r
    }
    fn tzset() { ZONE = None; let now = (nanos(0) / 1_000_000_000) as i64; let (o, d, n) = zone(now); (timezone, daylight, tzname[d as usize]) = (-(o - d as i64 * 3600), d as i32, n as *const u8); }
    fn strftime(b: *mut u8, n: usize, f: *const u8, t: *const Tm) -> usize { let mut o = alloc::string::String::new(); show(&mut o, bytes(f), &*t); if o.len() >= n { return 0; } put(b, n, o.as_bytes()); o.len() }
    fn wcsftime(b: *mut u32, n: usize, f: *const u32, t: *const Tm) -> usize { let mut o = alloc::string::String::new(); show(&mut o, &wide::narrow(f, wide::wlen(f)), &*t); let w = wide::wide(o.as_bytes()); if w.len() > n { return 0; } core::ptr::copy_nonoverlapping(w.as_ptr(), b, w.len()); w.len() - 1 }
    fn strptime(s: *const u8, f: *const u8, t: *mut Tm) -> *const u8 { scan(bytes(s), bytes(f), &mut *t).map_or(null(), |k| s.add(k)) }
    fn asctime_r(t: *const Tm, b: *mut u8) -> *mut u8 { strftime(b, 26, c"%a %b %e %H:%M:%S %Y\n".as_ptr().cast(), t); b }
    fn asctime(t: *const Tm) -> *mut u8 { asctime_r(t, me().text.as_mut_ptr()) }
    fn ctime_r(t: *const i64, b: *mut u8) -> *mut u8 { let mut m = Tm::default(); asctime_r(localtime_r(t, &mut m), b) }
    fn ctime(t: *const i64) -> *mut u8 { ctime_r(t, me().text.as_mut_ptr()) }
}
also! { "mach_continuous_time" mach_absolute_time; "mach_approximate_time" mach_absolute_time; "timelocal" mktime; "strftime_l" strftime; "strptime_l" strptime; }
