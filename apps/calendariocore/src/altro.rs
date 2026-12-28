//! Compleanni dalla rubrica, esportare un evento, nomi dei calendari, trascinare col mouse.
use super::*;

/// Il calendario dei compleanni: si rifà dalla rubrica, non si salva e non si cambia qui.
pub(crate) const RUBRICA: &str = "rubrica";

impl Book {
    pub(crate) fn birthdays(&self) -> bool {
        self.url.is_empty() && self.account == RUBRICA
    }
}

/// Nome e compleanno (mese, giorno) di chi ce l'ha, dai biglietti della rubrica.
fn born(vcard: &str) -> Vec<(String, u32, u32)> {
    let mut v = Vec::new();
    let (mut name, mut day) = (String::new(), None);
    for l in crate::ics::unfold(vcard).lines() {
        let Some((k, val)) = l.split_once(':') else { continue };
        match k.split(';').next().unwrap_or("").to_ascii_uppercase().as_str() {
            "FN" => name = val.replace('\\', ""),
            "BDAY" => {
                // AAAA-MM-GG, AAAAMMGG o --MMGG: contano le ultime quattro cifre della data.
                let d: String = val.split('T').next().unwrap_or("").chars().filter(char::is_ascii_digit).collect();
                day = d.len().checked_sub(4).and_then(|a| d[a..].parse::<u32>().ok()).map(|n| (n / 100, n % 100));
            }
            "END" => {
                if let Some((m, d)) = day.take().filter(|x| (1..=12).contains(&x.0) && (1..=31).contains(&x.1)) {
                    v.push((core::mem::take(&mut name), m, d));
                }
                name.clear();
            }
            _ => {}
        }
    }
    v
}

impl Cal {
    /// Rifà i compleanni dalla rubrica (vCard); vero se è cambiato qualcosa. Non mentre si scrive.
    pub fn birthdays(&mut self, vcard: &str) -> bool {
        let list = born(vcard);
        let at = self.books.iter().position(Book::birthdays);
        let now: Vec<(String, i32)> = list.iter().map(|(n, m, d)| (format!("Compleanno di {n}"), days(2000, *m, *d))).collect();
        let same = self.evs.iter().filter(|e| Some(e.cal as usize) == at).map(|e| (&e.title, e.day)).eq(now.iter().map(|x| (&x.0, x.1)));
        if self.ed.is_some() || same {
            return false;
        }
        let cal = at.unwrap_or_else(|| {
            self.books.push(Book { name: "Compleanni".into(), account: RUBRICA.into(), ..Book::default() });
            self.books.len() - 1
        }) as u8;
        self.evs.retain(|e| e.cal != cal);
        for (k, (title, day)) in now.into_iter().enumerate() {
            let mut e = Ev { uid: format!("compleanno-{k}@rubrica"), day, to: 1440, all: true, cal, title, ..Ev::default() };
            e.set_rule("FREQ=YEARLY");
            self.evs.push(e);
        }
        (self.pick, self.undo) = (None, None);
        true
    }

    /// Vero se `evs[i]` viene dalla rubrica (e lo dice).
    pub(crate) fn locked(&mut self, i: usize) -> bool {
        let yes = self.evs.get(i).and_then(|e| self.books.get(e.cal as usize)).is_some_and(Book::birthdays);
        if yes {
            self.note = "I compleanni si cambiano in Contatti".into();
        }
        yes
    }

    /// L'evento scelto come file `.ics`, da scrivere in Documenti.
    pub(crate) fn export_picked(&mut self) {
        let Some(i) = self.picked() else { return };
        let e = &self.evs[i];
        let name: String = e.title.chars().map(|c| if c == '/' || c.is_control() { ' ' } else { c }).take(40).collect();
        let name = name.trim().trim_start_matches('.');
        self.export = Some((format!("{}.ics", if name.is_empty() { "Evento" } else { name }), self.resource(&e.uid)));
    }

    /// Il modulo del nome: calendario nuovo (`None`) o da rinominare.
    pub(crate) fn name_book(&mut self, k: Option<usize>) {
        let name = k.and_then(|k| self.books.get(k)).map_or(String::new(), |b| b.name.clone());
        let mut f = Form { nome: Some(k), ..Form::default() };
        f.v[0] = name;
        (self.form, self.ed, self.finding) = (Some(f), None, false);
    }

    pub(crate) fn save_name(&mut self, k: Option<usize>, name: &str) -> bool {
        if name.is_empty() || self.books.iter().enumerate().any(|(j, b)| Some(j) != k && b.name == name) {
            self.note = if name.is_empty() { "Scrivi un nome".into() } else { "C'è già un calendario con questo nome".into() };
            return false;
        }
        match k.and_then(|k| self.books.get_mut(k)) {
            Some(b) => b.name = name.into(),
            None => self.books.push(Book { name: name.into(), ..Book::default() }),
        }
        self.dirty = true;
        true
    }

    /// Il mouse premuto su un evento si muove: l'evento va sul giorno (e l'ora) sotto il puntatore.
    pub(crate) fn drag(&mut self, x: i32, y: i32) {
        let Some((i, from)) = self.grab else { return };
        let under = self.hits.iter().rev().find(|(r, h)| matches!(h, Hit::Day(_) | Hit::Col(_)) && x >= r[0] && y >= r[1] && x < r[0] + r[2] && y < r[1] + r[3]);
        let (n, min) = match under {
            Some(&(_, Hit::Day(n))) => (n, None),
            Some(&(_, Hit::Col(n))) => (n, Some(((y - self.grid.0) * 60 / self.grid.1.max(1) + self.top * 60) / 30 * 30)),
            _ => return,
        };
        let Some(e) = self.evs.get(i) else { return };
        let (uid, start) = (e.uid.clone(), self.occ(i, from).map_or(e.from, |o| o.from));
        // Nelle viste a ore conta di quanto ci si è spostati dal punto preso, non dall'inizio dell'evento.
        let dm = match (min, self.grab_min) {
            (Some(m), Some(g)) if !e.all => m - g,
            _ => 0,
        };
        if self.grab_min.is_none() {
            self.grab_min = min;
        }
        if (n == from && dm == 0) || self.locked(i) {
            return;
        }
        let before: Vec<Ev> = match &self.undo {
            Some((u, v)) if self.moved && *u == uid => v.clone(),
            _ => self.evs.iter().filter(|e| e.uid == uid).cloned().collect(),
        };
        self.open(i, from);
        let Some(ed) = &mut self.ed else { return };
        ed.e.day += n - from;
        if dm != 0 {
            let long = (ed.e.to as i32 - ed.e.from as i32).max(0);
            let new = (start as i32 + dm).clamp(0, 1440 - long.max(30));
            (ed.e.from, ed.e.to) = (new as u16, (new + long).min(1440) as u16);
        }
        self.done();
        self.undo = Some((uid.clone(), before));
        self.grab = self.of(n).into_iter().find(|&j| self.evs[j].uid == uid).map(|j| (j, n));
        (self.moved, self.grab_min) = (true, min);
    }
}
