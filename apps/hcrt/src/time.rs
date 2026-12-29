//! `time.h`. L'ora è UTC: il fuso della persona non arriva ancora ai programmi.
use crate::*;
use alloc::format;

/// Il `time_t` delle funzioni senza numero nel nome: quelle di `msvcrt.dll`, a 32 bit per i programmi a 32 bit.
#[cfg(target_arch = "x86")]
pub type Time = i32;
#[cfg(not(target_arch = "x86"))]
pub type Time = i64;

/// Da Windows (100 ns dal 1601) a secondi dal 1970.
pub fn unix(t: u64) -> i64 {
    (t / 10_000_000) as i64 - 11_644_473_600
}
unsafe fn now() -> u64 {
    let mut t = 0;
    GetSystemTimeAsFileTime(&mut t);
    t
}

/// Secondi, minuti, ore, giorno, mese, anno dal 1900, giorno della settimana, giorno dell'anno, ora legale.
pub type Tm = [i32; 9];
const fn leap(y: i64) -> bool {
    y % 4 == 0 && (y % 100 != 0 || y % 400 == 0)
}
/// Giorni dal 1970 al primo del mese (`m` da 0), nel calendario gregoriano.
fn days(y: i64, m: i64) -> i64 {
    let (y, m) = if m < 2 { (y - 1, m + 10) } else { (y, m - 2) };
    let (era, yoe) = (y.div_euclid(400), y.rem_euclid(400));
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + (153 * m + 2) / 5 - 719_468
}
pub fn split(t: i64) -> Tm {
    let (d, s) = (t.div_euclid(86400), t.rem_euclid(86400));
    let mut y = 1970 + d.div_euclid(366);
    while days(y + 1, 0) <= d { y += 1; }
    let m = (1..12).take_while(|&m| days(y, m) <= d).count() as i64;
    [s % 60, s / 60 % 60, s / 3600, d - days(y, m) + 1, m, y - 1900, (d + 4).rem_euclid(7), d - days(y, 0), 0].map(|v| v as i32)
}
pub fn join(t: &Tm) -> i64 {
    let [s, mi, h, d, m, y, ..] = t.map(|v| v as i64);
    (days(1900 + y + m.div_euclid(12), m.rem_euclid(12)) + d - 1) * 86400 + h * 3600 + mi * 60 + s
}

pub const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
pub const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

fn show(f: &[u8], t: &Tm, o: &mut String) {
    let [s, mi, h, d, m, y, wd, yd, _] = *t;
    let (day, month) = (DAYS[wd.rem_euclid(7) as usize], MONTHS[m.rem_euclid(12) as usize]);
    let h12 = (h + 11) % 12 + 1;
    let mut it = f.iter();
    while let Some(&c) = it.next() {
        if c != b'%' { o.push(c as char); continue; }
        let c = it.by_ref().find(|c| !matches!(c, b'#' | b'E' | b'O')).copied().unwrap_or(b'%');
        // Settimana ISO: quella che contiene il giovedì.
        let iso = || {
            let (year, w) = (1900 + y as i64, (yd - (wd + 6) % 7 + 10) / 7);
            let weeks = |y: i64| { let j = (days(y, 0) + 4).rem_euclid(7); 52 + (j == 4 || (leap(y) && j == 3)) as i32 };
            if w < 1 { (year - 1, weeks(year - 1)) } else if w > weeks(year) { (year + 1, 1) } else { (year, w) }
        };
        let r = match c {
            b'a' => day[..3].into(), b'A' => day.into(), b'b' | b'h' => month[..3].into(), b'B' => month.into(),
            b'd' => format!("{d:02}"), b'e' => format!("{d:2}"), b'm' => format!("{:02}", m + 1), b'y' => format!("{:02}", y.rem_euclid(100)), b'Y' => format!("{}", 1900 + y),
            b'C' => format!("{:02}", (1900 + y) / 100), b'H' => format!("{h:02}"), b'I' => format!("{h12:02}"), b'M' => format!("{mi:02}"), b'S' => format!("{s:02}"),
            b'p' => if h < 12 { "AM" } else { "PM" }.into(), b'j' => format!("{:03}", yd + 1), b'w' => format!("{wd}"), b'u' => format!("{}", (wd + 6) % 7 + 1),
            b'U' => format!("{:02}", (yd + 7 - wd) / 7), b'W' => format!("{:02}", (yd + 7 - (wd + 6) % 7) / 7),
            b'G' => format!("{}", iso().0), b'g' => format!("{:02}", iso().0 % 100), b'V' => format!("{:02}", iso().1),
            b'z' => "+0000".into(), b'Z' => "UTC".into(), b's' => format!("{}", join(t)), b'n' => "\n".into(), b't' => "\t".into(), b'%' => "%".into(),
            _ => {
                let f: &[u8] = match c { b'c' => b"%a %b %e %H:%M:%S %Y", b'x' | b'D' => b"%m/%d/%y", b'X' | b'T' => b"%H:%M:%S", b'F' => b"%Y-%m-%d", b'R' => b"%H:%M", b'r' => b"%I:%M:%S %p", _ => b"" };
                show(f, t, o);
                continue;
            }
        };
        o.push_str(&r);
    }
}
/// `:Sun:Sunday:Mon:Monday…`, in memoria che libera chi la chiede.
unsafe fn names(v: &[&str], w: bool) -> *mut u8 {
    let t: String = v.iter().map(|d| format!(":{}:{d}", &d[..3])).chain(["\0".into()]).collect();
    let k = 1 + w as usize;
    let p = stdlib::calloc(t.len(), k);
    if !p.is_null() { t.bytes().enumerate().for_each(|(i, c)| *p.add(i * k) = c); }
    p
}
unsafe fn put(v: &str) -> *const u8 {
    let t = &mut thread().text;
    let n = v.len().min(127);
    t[..n].copy_from_slice(&v.as_bytes()[..n]);
    t[n] = 0;
    t.as_ptr()
}

#[no_mangle]
pub static mut _tzname: [*const u8; 2] = [c"UTC".as_ptr().cast(), c"UTC".as_ptr().cast()];
#[no_mangle]
pub static mut _timezone: i32 = 0;
#[no_mangle]
pub static mut _daylight: i32 = 0;

c! {
    fn _time64(o: *mut i64) -> i64 { let t = unix(now()); if !o.is_null() { *o = t; } t }
    fn time(o: *mut Time) -> Time { let t = unix(now()) as Time; if !o.is_null() { *o = t; } t }
    fn _time32(o: *mut i32) -> i32 { let t = unix(now()) as i32; if !o.is_null() { *o = t; } t }
    fn _gmtime64(t: *const i64) -> *mut Tm { thread().tm = split(*t); &mut thread().tm }
    fn _localtime64(t: *const i64) -> *mut Tm { _gmtime64(t) }
    fn gmtime(t: *const Time) -> *mut Tm { _gmtime64(&(*t as i64)) }
    fn localtime(t: *const Time) -> *mut Tm { gmtime(t) }
    fn _gmtime32(t: *const i32) -> *mut Tm { _gmtime64(&(*t as i64)) }
    fn _localtime32(t: *const i32) -> *mut Tm { _gmtime32(t) }
    fn _gmtime64_s(o: *mut Tm, t: *const i64) -> i32 { *o = split(*t); 0 }
    fn _localtime64_s(o: *mut Tm, t: *const i64) -> i32 { _gmtime64_s(o, t) }
    fn _gmtime32_s(o: *mut Tm, t: *const i32) -> i32 { *o = split(*t as i64); 0 }
    fn _localtime32_s(o: *mut Tm, t: *const i32) -> i32 { _gmtime32_s(o, t) }
    fn _mkgmtime64(t: *mut Tm) -> i64 { let v = join(&*t); *t = split(v); v }
    fn _mktime64(t: *mut Tm) -> i64 { _mkgmtime64(t) }
    fn _mkgmtime32(t: *mut Tm) -> i32 { _mkgmtime64(t) as i32 }
    fn _mktime32(t: *mut Tm) -> i32 { _mkgmtime64(t) as i32 }
    fn mktime(t: *mut Tm) -> Time { _mkgmtime64(t) as Time }
    fn _difftime64(a: i64, b: i64) -> f64 { (a - b) as f64 }
    fn _difftime32(a: i32, b: i32) -> f64 { a as f64 - b as f64 }
    fn difftime(a: Time, b: Time) -> f64 { a as f64 - b as f64 }
    fn asctime(t: *const Tm) -> *const u8 { let mut s = String::new(); show(b"%c\n", &*t, &mut s); put(&s) }
    fn _ctime64(t: *const i64) -> *const u8 { asctime(&split(*t)) }
    fn _ctime32(t: *const i32) -> *const u8 { asctime(&split(*t as i64)) }
    fn ctime(t: *const Time) -> *const u8 { asctime(&split(*t as i64)) }
    fn strftime(b: *mut u8, n: usize, f: *const u8, t: *const Tm) -> usize {
        let mut s = String::new();
        show(bytes(f), &*t, &mut s);
        // I byte non ASCII del formato sono passati uno per uno: qui tornano com'erano.
        let v: Vec<u8> = s.chars().map(|c| c as u8).collect();
        if v.len() >= n { return 0; }
        core::ptr::copy_nonoverlapping(v.as_ptr(), b, v.len());
        *b.add(v.len()) = 0;
        v.len()
    }
    fn wcsftime(b: *mut u16, n: usize, f: *const u16, t: *const Tm) -> usize {
        let mut s = String::new();
        show(&narrow(units(f)), &*t, &mut s);
        let v = wide(&s.chars().map(|c| c as u8).collect::<Vec<_>>());
        if v.len() > n { return 0; }
        core::ptr::copy_nonoverlapping(v.as_ptr(), b, v.len());
        v.len() - 1
    }
    // I nomi dei giorni e dei mesi come li vuole la libreria di C++; `_Gettnames` è un segno che qui non serve.
    fn _Getdays() -> *mut u8 { names(&DAYS, false) }
    fn _Getmonths() -> *mut u8 { names(&MONTHS, false) }
    fn _W_Getdays() -> *mut u16 { names(&DAYS, true).cast() }
    fn _W_Getmonths() -> *mut u16 { names(&MONTHS, true).cast() }
    fn _Gettnames() -> *mut u8 { stdlib::calloc(1, 1024) }
    fn _W_Gettnames() -> *mut u8 { stdlib::calloc(1, 1024) }
    fn _Strftime(b: *mut u8, n: usize, f: *const u8, t: *const Tm, _n: usize) -> usize { strftime(b, n, f, t) }
    fn _Wcsftime(b: *mut u16, n: usize, f: *const u16, t: *const Tm, _n: usize) -> usize { wcsftime(b, n, f, t) }
    fn asctime_s(b: *mut u8, n: usize, t: *const Tm) -> i32 {
        let v = bytes(asctime(t));
        if n <= v.len() { return 34; }
        core::ptr::copy_nonoverlapping(v.as_ptr(), b, v.len() + 1);
        0
    }
    fn _ctime64_s(b: *mut u8, n: usize, t: *const i64) -> i32 { asctime_s(b, n, &split(*t)) }
    fn clock() -> i32 { static mut FROM: u64 = 0; if FROM == 0 { FROM = GetTickCount64().max(1); } (GetTickCount64() - FROM) as i32 }
    fn _ftime64(o: *mut u8) { let t = now(); *(o as *mut i64) = unix(t); *(o.add(8) as *mut [u16; 3]) = [(t / 10_000 % 1000) as u16, 0, 0]; }
    fn _ftime64_s(o: *mut u8) -> i32 { _ftime64(o); 0 }
    fn _ftime32(o: *mut u8) { let t = now(); *(o as *mut i32) = unix(t) as i32; *(o.add(4) as *mut [u16; 3]) = [(t / 10_000 % 1000) as u16, 0, 0]; }
    fn _ftime32_s(o: *mut u8) -> i32 { _ftime32(o); 0 }
    fn _ftime(o: *mut u8) { if SMALL { _ftime32(o) } else { _ftime64(o) } }
    fn _timespec64_get(o: *mut [i64; 2], base: i32) -> i32 { let t = now(); *o = [unix(t), (t % 10_000_000 * 100) as i64]; base }
    fn _tzset() {}
    fn __timezone() -> *mut i32 { &raw mut _timezone }
    fn __daylight() -> *mut i32 { &raw mut _daylight }
    fn __tzname() -> *mut *const u8 { (&raw mut _tzname).cast() }
    fn _get_timezone(o: *mut i32) -> i32 { *o = 0; 0 }
    fn _get_daylight(o: *mut i32) -> i32 { *o = 0; 0 }
    fn _get_dstbias(o: *mut i32) -> i32 { *o = 0; 0 }
}
