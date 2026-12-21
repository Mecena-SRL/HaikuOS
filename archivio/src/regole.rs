//! Regole del Costruttore (docs/costruttore.md §6): `when …\tallora…`. Qui la **Prova**: su quali righe
//! scatterebbe oggi. Le regole a evento (`becomes`, `new`) scattano solo quando succede: la prova dice `None`.
use crate::Base;
use alloc::{format, vec::Vec};

/// Giorni dal 1/3/0000 di una data AAAAMMGG (come `haiku_md::props::date`): bastano per le differenze.
pub fn giorni(d: u32) -> i64 {
    let (y, m, g) = ((d / 10000) as i64, (d / 100 % 100) as i64, (d % 100) as i64);
    let (y, m) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    y * 365 + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + g
}

/// Righe (tabella, riga) su cui la regola scatterebbe il giorno `oggi` (`AAAA-MM-GG`).
pub fn prova(b: &Base, src: &str, oggi: &str) -> Option<Vec<(usize, usize)>> {
    let when = src.split('\t').next()?.strip_prefix("when ")?;
    let (head, cond) = when.split_once(" and ").unwrap_or((when, ""));
    let (path, test) = head.split_once(' ')?;
    let (tn, fname) = path.split_once('.')?;
    let t = b.table(tn)?;
    let f = b.tables[t].field(fname)?;
    let oggi = giorni(haiku_md::props::date(oggi)?);
    let n = |s: &str| s.trim().trim_end_matches('d').trim().parse::<i64>().ok();
    let pass: &dyn Fn(i64) -> bool = match test {
        "is today" => &|d| d == 0,
        _ if test.starts_with("within ") => {
            let k = n(&test[7..])?;
            &move |d| (0..=k).contains(&d)
        }
        _ if test.starts_with("older than ") => {
            let k = n(&test[11..])?;
            &move |d| -d > k
        }
        _ => return None,
    };
    let rows = b.view(t, &format!("where: {cond}")).1.into_iter().flat_map(|g| g.1);
    Some(rows.filter(|&r| haiku_md::props::date(&b.tables[t].rows[r].cells[f]).is_some_and(|d| pass(giorni(d) - oggi))).map(|r| (t, r)).collect())
}
