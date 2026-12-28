//! Ripetizioni (RRULE, RFC 5545 §3.3.10) a passo di giorno: FREQ, INTERVAL, COUNT, UNTIL, BYDAY (anche «il secondo
//! martedì», «l'ultimo venerdì»), BYMONTHDAY, BYMONTH, BYSETPOS e WKST. Ore e minuti non si ripetono.
use super::*;

const WD: [&str; 7] = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"];
const FREQ: [&str; 4] = ["DAILY", "WEEKLY", "MONTHLY", "YEARLY"];

#[derive(Default, Clone, PartialEq, Debug)]
pub struct Rule {
    /// Indice in `FREQ`.
    freq: u8,
    every: i32,
    /// Ultimo giorno possibile (da UNTIL o COUNT).
    last: i32,
    /// (quale: 0 tutti, 2 il secondo, -1 l'ultimo; giorno della settimana).
    byday: Vec<(i8, u8)>,
    monthday: Vec<i8>,
    /// Un bit per mese; 0 = tutti.
    months: u16,
    setpos: i8,
    wkst: i32,
}

/// Il valore di `k` in «FREQ=…;INTERVAL=…».
pub fn part<'a>(r: &'a str, k: &str) -> Option<&'a str> {
    r.split(';').find_map(|p| p.split_once('=').filter(|x| x.0.eq_ignore_ascii_case(k)).map(|x| x.1))
}

impl Rule {
    /// La regola `r` di un evento che comincia il giorno `start`; `None` se non ripete (o non si capisce).
    pub fn parse(r: &str, start: i32) -> Option<Rule> {
        let freq = FREQ.iter().position(|f| part(r, "FREQ").is_some_and(|x| x.eq_ignore_ascii_case(f)))? as u8;
        let list = |k| part(r, k).into_iter().flat_map(|v| v.split(','));
        let num = |k| part(r, k).and_then(|v| v.parse::<i32>().ok());
        let day = |s: &str| {
            let (n, d) = s.split_at_checked(s.len().checked_sub(2)?)?;
            Some((n.parse().unwrap_or(0), WD.iter().position(|w| w.eq_ignore_ascii_case(d))? as u8))
        };
        let mut x = Rule {
            freq,
            every: num("INTERVAL").unwrap_or(1).clamp(1, 1000),
            last: part(r, "UNTIL").and_then(|v| ics::when(v)).map_or(i32::MAX, |w| w.0),
            byday: list("BYDAY").filter_map(day).collect(),
            monthday: list("BYMONTHDAY").filter_map(|v| v.parse().ok()).collect(),
            months: list("BYMONTH").filter_map(|v| v.parse::<u32>().ok()).filter(|m| (1..=12).contains(m)).fold(0, |a, m| a | 1 << (m - 1)),
            setpos: num("BYSETPOS").unwrap_or(0).clamp(-31, 31) as i8,
            wkst: part(r, "WKST").and_then(|v| WD.iter().position(|w| w.eq_ignore_ascii_case(v))).unwrap_or(0) as i32,
        };
        // COUNT diventa l'ultimo giorno, contando una volta sola (al più vent'anni).
        if let Some(count) = num("COUNT") {
            let (mut n, mut d) = (1, start);
            while n < count && d < start + 7305 {
                d += 1;
                n += x.hits(start, d) as i32;
            }
            x.last = x.last.min(d);
        }
        Some(x)
    }

    /// Il giorno `d` ha i requisiti (senza BYSETPOS).
    fn fits(&self, start: i32, d: i32) -> bool {
        let ((y, m, dom), (_, sm, sdom)) = (ymd(d), ymd(start));
        let len = month_len(y, m) as i32;
        if self.months != 0 && self.months >> (m - 1) & 1 == 0 {
            return false;
        }
        if self.freq == 3 && self.months == 0 && m != sm {
            return false;
        }
        let md = || self.monthday.iter().any(|&k| if k > 0 { k as i32 == dom as i32 } else { len + 1 + k as i32 == dom as i32 });
        let wday = || {
            self.byday.iter().any(|&(k, w)| {
                w as i32 == wd(d) && (k == 0 || self.freq < 2 || if k > 0 { (dom as i32 - 1) / 7 + 1 == k as i32 } else { (len - dom as i32) / 7 + 1 == -k as i32 })
            })
        };
        match (self.byday.is_empty(), self.monthday.is_empty()) {
            (false, false) => wday() && md(),
            (false, true) => wday(),
            (true, false) => md(),
            _ => match self.freq {
                0 => true,
                1 => wd(d) == wd(start),
                _ => dom == sdom,
            },
        }
    }

    /// Il giorno `d` è nella serie (senza guardare `last`).
    fn hits(&self, start: i32, d: i32) -> bool {
        let ((y, m, _), (sy, sm, _)) = (ymd(d), ymd(start));
        let week = |n: i32| (n + 5 - self.wkst).div_euclid(7);
        let steps = match self.freq {
            0 => d - start,
            1 => week(d) - week(start),
            2 => (y - sy) * 12 + m as i32 - sm as i32,
            _ => y - sy,
        };
        if steps % self.every != 0 || !self.fits(start, d) {
            return false;
        }
        if self.setpos == 0 || self.freq != 2 {
            return true;
        }
        let first = days(y, m, 1);
        let all: Vec<i32> = (first..first + month_len(y, m) as i32).filter(|&n| self.fits(start, n)).collect();
        let k = if self.setpos > 0 { self.setpos as i32 - 1 } else { all.len() as i32 + self.setpos as i32 };
        all.get(k as usize) == Some(&d)
    }

    /// La serie che comincia `start` ha una ripetizione il giorno `d` (il primo c'è sempre).
    pub fn on(&self, start: i32, d: i32) -> bool {
        d == start || d > start && d <= self.last && self.hits(start, d)
    }
}

/// Le scelte di «Ripeti» per un evento che comincia il giorno `d`: (parola, regola).
pub fn presets(d: i32) -> [(String, String); 8] {
    const NTH: [&str; 5] = ["il primo", "il secondo", "il terzo", "il quarto", "il quinto"];
    let w = wd(d) as usize;
    let (y, m, dom) = ymd(d);
    let k = (dom as usize - 1) / 7;
    let last = dom + 7 > month_len(y, m);
    let nth = if last { "l'ultimo" } else { NTH[k] };
    let _ = y;
    [
        ("Mai".into(), String::new()),
        ("Ogni giorno".into(), "FREQ=DAILY".into()),
        ("Nei giorni feriali".into(), "FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR".into()),
        ("Ogni settimana".into(), "FREQ=WEEKLY".into()),
        ("Ogni 2 settimane".into(), "FREQ=WEEKLY;INTERVAL=2".into()),
        ("Ogni mese".into(), "FREQ=MONTHLY".into()),
        (format!("{} {} del mese", cap(nth), DAYS[w]), format!("FREQ=MONTHLY;BYDAY={}{}", if last { -1 } else { k as i32 + 1 }, WD[w])),
        ("Ogni anno".into(), "FREQ=YEARLY".into()),
    ]
}

/// La regola senza COUNT e UNTIL, e il numero di volte (0 = per sempre).
pub fn split(r: &str) -> (String, u32) {
    let base: Vec<&str> = r.split(';').filter(|p| !p.starts_with("COUNT=") && !p.starts_with("UNTIL=")).collect();
    (base.join(";"), part(r, "COUNT").and_then(|v| v.parse().ok()).unwrap_or(0))
}
