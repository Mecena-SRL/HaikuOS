//! Regole del Costruttore (docs/costruttore.md §6): `when …\tallora…`. La **Prova** dice su quali righe
//! scatterebbe oggi; `avvisi`, `dopo` e `nuova` le fanno scattare davvero (avvisi e campi che cambiano).
//! Le azioni: `notify me|testo` (avviso a chi usa il programma) e `set Campo = valore`. Mai codice.
use crate::Base;
use alloc::{format, string::String, vec::Vec};
use haiku_md::Val;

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

/// `{Campo}` nel testo → il valore di quel campo nella riga (`fmt` lo scrive come a schermo).
pub fn testo(b: &Base, t: usize, r: usize, tmpl: &str, fmt: &dyn Fn(&Val) -> String) -> String {
    let mut out = String::new();
    let mut rest = tmpl;
    while let Some((a, z)) = rest.split_once('{') {
        out.push_str(a);
        let Some((name, after)) = z.split_once('}') else { break };
        if let Some(v) = b.tables[t].field(name).and_then(|f| b.value(t, r, f)) {
            out.push_str(&fmt(&v));
        }
        rest = after;
    }
    out + rest
}

/// La riga passa la condizione `and …` della regola?
fn passa(b: &Base, t: usize, r: usize, cond: &str) -> bool {
    cond.is_empty() || b.view(t, &format!("where: {cond}")).1.iter().any(|g| g.1.contains(&r))
}

/// Parti di una regola: (tabella, campo o «new», prova, condizione, azione).
fn parti(src: &str) -> Option<(&str, &str, &str, &str, &str)> {
    let (when, act) = src.split_once('\t')?;
    let when = when.strip_prefix("when ")?;
    let (head, cond) = when.split_once(" and ").unwrap_or((when, ""));
    let (path, test) = head.split_once(' ').unwrap_or((head, ""));
    let (t, f) = path.split_once('.')?;
    Some((t, f, test, cond, act))
}

/// Esegue l'azione sulla riga: l'avviso torna come testo, `set` cambia il campo. Una riga di Filo o di avviso.
fn fai(b: &mut Base, name: &str, t: usize, r: usize, act: &str, fmt: &dyn Fn(&Val) -> String) -> Option<String> {
    if let Some(m) = act.strip_prefix("notify me|") {
        return Some(testo(b, t, r, m, fmt));
    }
    let (f, v) = act.strip_prefix("set ")?.split_once(" = ")?;
    let k = b.tables[t].field(f.trim())?;
    b.set(t, r, k, v.trim()).ok()?;
    Some(format!("regola «{name}»: {} = {}", f.trim(), v.trim()))
}

/// Avvisi a tempo di oggi (`notify me` delle regole con `is today`, `within`, `older than`).
pub fn avvisi(b: &Base, oggi: &str, fmt: &dyn Fn(&Val) -> String) -> Vec<String> {
    let mut out = Vec::new();
    for (_, src) in &b.rules {
        let Some(m) = src.split_once('\t').and_then(|a| a.1.strip_prefix("notify me|")) else { continue };
        for (t, r) in prova(b, src, oggi).unwrap_or_default() {
            out.push(testo(b, t, r, m, fmt));
        }
    }
    out
}

/// Il campo `f` della riga `r` è appena cambiato (prima valeva `prima`): scattano le regole `becomes`.
pub fn dopo(b: &mut Base, t: usize, r: usize, f: usize, prima: &str, fmt: &dyn Fn(&Val) -> String) -> Vec<String> {
    let tn = b.tables[t].name.clone();
    let fname = b.tables[t].fields[f].name.clone();
    let rules = b.rules.clone();
    let mut out = Vec::new();
    for (name, src) in &rules {
        let Some((rt, rf, test, cond, act)) = parti(src) else { continue };
        let Some(want) = test.strip_prefix("becomes ") else { continue };
        let ora = b.value(t, r, f);
        let si = |v: &Option<Val>| match (v, want) {
            (Some(Val::Bool(x)), "true") => *x,
            (Some(Val::Bool(x)), "false") => !*x,
            (Some(v), w) => fmt(v) == w,
            (None, _) => false,
        };
        let era = match want {
            "true" => !prima.is_empty(),
            "false" => prima.is_empty(),
            w => prima == w,
        };
        if rt == tn && rf == fname && si(&ora) && !era && passa(b, t, r, cond) {
            out.extend(fai(b, name, t, r, act, fmt));
        }
    }
    out
}

/// Riga nuova in `t`: scattano le regole `T.new` (un messaggio arrivato, un ordine nuovo).
pub fn nuova(b: &mut Base, t: usize, r: usize, fmt: &dyn Fn(&Val) -> String) -> Vec<String> {
    let tn = b.tables[t].name.clone();
    let rules = b.rules.clone();
    let mut out = Vec::new();
    for (name, src) in &rules {
        match parti(src) {
            Some((rt, "new", _, cond, act)) if rt == tn && passa(b, t, r, cond) => out.extend(fai(b, name, t, r, act, fmt)),
            _ => {}
        }
    }
    out
}
