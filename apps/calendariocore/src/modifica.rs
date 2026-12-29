//! L'evento (o l'attività) aperto: campi, valori a passi, salvare, eliminare, rimettere.
use super::*;

/// I campi; quali compaiono lo dice `Edit::fields`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum F {
    Scope,
    Title,
    Place,
    Day,
    AllDay,
    From,
    To,
    Last,
    Cal,
    Repeat,
    Times,
    Alarm,
    People,
    Reply,
    Done,
    Note,
}

impl F {
    pub fn name(self, todo: bool) -> &'static str {
        match self {
            F::Scope => "Modifica",
            F::Title => "Titolo",
            F::Place => "Luogo",
            F::Day if todo => "Scadenza",
            F::Day => "Giorno",
            F::AllDay => "Tutto il giorno",
            F::From => "Dalle",
            F::To => "Alle",
            F::Last => "Fino al giorno",
            F::Cal => "Calendario",
            F::Repeat => "Ripeti",
            F::Times => "Quante volte",
            F::Alarm => "Avviso",
            F::People => "Invitati",
            F::Reply => "La tua risposta",
            F::Done => "Fatta",
            F::Note => "Note",
        }
    }
    pub fn is_text(self) -> bool {
        matches!(self, F::Title | F::Place | F::People | F::Note)
    }
}

/// Evento aperto: copia da cambiare in ora di qui, campo col fuoco, evento di partenza (`None` = nuovo).
pub struct Edit {
    pub e: Ev,
    pub at: usize,
    pub i: Option<usize>,
    /// Ripetizione aperta: il suo giorno nel fuso dell'evento e quello mostrato.
    occ: Option<(i32, i32)>,
    /// «Modifica»: tutta la serie invece di questa sola.
    pub series: bool,
    /// Gli invitati come testo («a@x, b@y»).
    pub who: String,
}

impl Edit {
    pub fn fields(&self) -> Vec<F> {
        let e = &self.e;
        let mut v = Vec::new();
        if self.occ.is_some() {
            v.push(F::Scope);
        }
        v.push(F::Title);
        if e.todo {
            v.extend([F::Day, F::Done, F::Cal, F::Alarm, F::Note]);
            return v;
        }
        v.extend([F::Place, F::Day, F::AllDay]);
        if e.all {
            v.push(F::Last);
        } else {
            v.extend([F::From, F::To]);
        }
        v.push(F::Cal);
        if e.orig.is_none() && (self.occ.is_none() || self.series) {
            v.push(F::Repeat);
            if !e.rule.is_empty() {
                v.push(F::Times);
            }
        }
        v.extend([F::Alarm, F::People]);
        if e.people.len() > 1 {
            v.push(F::Reply);
        }
        v.push(F::Note);
        v
    }

    pub fn field(&self) -> F {
        let v = self.fields();
        v[self.at.min(v.len() - 1)]
    }

    fn text(&mut self) -> Option<&mut String> {
        match self.field() {
            F::Title => Some(&mut self.e.title),
            F::Place => Some(&mut self.e.place),
            F::People => Some(&mut self.who),
            F::Note => Some(&mut self.e.note),
            _ => None,
        }
    }
}

/// «10 minuti prima».
pub(crate) fn alarm_name(a: Option<i32>, allday: bool) -> String {
    let Some(a) = a else { return "Nessuno".into() };
    let n = -a;
    match a {
        0 if !allday => "All'inizio".into(),
        540 if allday => "Il giorno alle 9".into(),
        -900 if allday => "Il giorno prima alle 9".into(),
        -9540 if allday => "Una settimana prima".into(),
        _ if a > 0 => format!("{a} minuti dopo"),
        _ if n % 10080 == 0 && n > 0 => format!("{} settimane prima", n / 10080),
        _ if n % 1440 == 0 && n > 0 => format!("{} giorni prima", n / 1440),
        _ if n % 60 == 0 && n > 0 => format!("{} ore prima", n / 60),
        _ => format!("{n} minuti prima"),
    }
}

impl Cal {
    /// L'evento scelto (nell'Agenda la riga).
    pub(crate) fn picked(&self) -> Option<usize> {
        match &self.ed {
            Some(ed) => ed.i,
            None if self.view == AGENDA => self.agenda().get(self.row).map(|r| r.1),
            None => self.pick,
        }
        .filter(|&i| i < self.evs.len())
    }

    pub(crate) fn toggle_book(&mut self, k: usize) {
        if let Some(b) = self.books.get_mut(k) {
            b.hidden ^= true;
            self.dirty |= !b.url.is_empty();
        }
    }

    /// Nuovo evento (o attività) nel giorno scelto, all'ora scelta nelle viste a ore, se no alle 9.
    pub(crate) fn new_ev(&mut self, todo: bool) {
        let from = if matches!(self.view, SETTIMANA | GIORNO) { self.min } else { 9 * 60 };
        let uid = format!("{}-{}-{}@haikuos", self.today as i64 * 1440 + self.now as i64, self.sel, self.evs.len());
        let mut e = Ev { uid, day: self.sel, from, to: (from + 60).min(1440), todo, alarm: (!todo).then_some(-10), ..Ev::default() };
        // Il fuso di qui, se ha un nome: così l'ora resta giusta altrove e sul server.
        if !todo {
            e.tz = zone::here().into();
        } else {
            (e.from, e.to) = (0, 0);
        }
        e.cal = self.books.iter().position(|b| !b.hidden && !b.url.is_empty()).or_else(|| self.books.iter().position(|b| !b.hidden && !b.birthdays())).unwrap_or(0) as u8;
        (self.ed, self.finding) = (Some(Edit { e, at: 0, i: None, occ: None, series: false, who: String::new() }), false);
    }

    /// Apre `evs[i]`, la ripetizione del giorno `n`.
    pub(crate) fn open(&mut self, i: usize, n: i32) {
        if self.locked(i) {
            return;
        }
        let Some(m) = self.evs.get(i) else { return };
        let mut e = m.clone();
        let occ = self.occ(i, n).filter(|_| !m.rule.is_empty());
        let o = occ.unwrap_or_else(|| self.at(m, m.day));
        (e.day, e.from, e.to, e.span) = (o.day, o.from, o.to, (o.end - o.day).max(0) as u16);
        let who: Vec<&str> = e.people.iter().filter(|p| !p.org).map(|p| p.addr.as_str()).collect();
        let who = who.join(", ");
        let at = occ.is_some() as usize;
        (self.ed, self.pick, self.finding) = (Some(Edit { e, at, i: Some(i), occ: occ.map(|o| (o.src, o.day)), series: false, who }), Some(i), false);
    }

    fn move_at(&mut self, d: i32) {
        if let Some(ed) = &mut self.ed {
            ed.at = (ed.at as i32 + d).rem_euclid(ed.fields().len() as i32) as usize;
        }
    }

    /// Frecce su un campo a scelta.
    pub(crate) fn step(&mut self, d: i32) {
        let books = self.books.len().max(1) as i32;
        let today = self.today;
        let me = &self.me;
        let Some(ed) = &mut self.ed else { return };
        let k = ed.field();
        let e = &mut ed.e;
        let cycle = |at: usize, n: usize| (at as i32 + d).rem_euclid(n as i32) as usize;
        match k {
            F::Scope => ed.series = !ed.series,
            F::Day if e.day == SENZA => e.day = today,
            F::Day if e.todo && e.day + d < today => e.day = SENZA,
            F::Day => e.day += d,
            F::AllDay => {
                e.all = !e.all;
                (e.span, e.alarm) = (0, (!e.all).then_some(-10));
                if !e.all && e.to <= e.from {
                    (e.from, e.to) = (9 * 60, 10 * 60);
                }
            }
            F::From => {
                let len = e.to as i32 + 1440 * e.span as i32 - e.from as i32;
                let f = (e.from as i32 + 15 * d).clamp(0, 1440 - 15);
                let end = f + len.max(15);
                (e.from, e.span, e.to) = (f as u16, ((end - 1) / 1440) as u16, ((end - 1) % 1440 + 1) as u16);
            }
            F::To => {
                let end = (e.to as i32 + 1440 * e.span as i32 + 15 * d).clamp(e.from as i32 + 15, 1440 * 60);
                (e.span, e.to) = (((end - 1) / 1440) as u16, ((end - 1) % 1440 + 1) as u16);
            }
            F::Last => e.span = (e.span as i32 + d).clamp(0, 366) as u16,
            F::Cal => {
                // Nei compleanni non si scrive.
                e.cal = cycle(e.cal as usize, books as usize) as u8;
                if self.books.get(e.cal as usize).is_some_and(Book::birthdays) {
                    e.cal = cycle(e.cal as usize, books as usize) as u8;
                }
            }
            F::Repeat => {
                let p = rrule::presets(e.day);
                let base = rrule::split(&e.rule).0;
                let at = p.iter().position(|x| x.1 == base);
                let next = at.map_or(if d > 0 { 0 } else { p.len() - 1 }, |a| cycle(a, p.len()));
                e.set_rule(&p[next].1);
            }
            F::Times => {
                let (base, n) = rrule::split(&e.rule);
                let n = match (n as i32 + d, n) {
                    (1, 0) => 2,
                    (1, _) => 0,
                    (x, _) => x.clamp(0, 999),
                };
                e.set_rule(&if n == 0 { base } else { format!("{base};COUNT={n}") });
            }
            F::Alarm => {
                let p: &[Option<i32>] = if e.all || e.todo {
                    &[None, Some(540), Some(-900), Some(-9540)]
                } else {
                    &[None, Some(0), Some(-5), Some(-10), Some(-15), Some(-30), Some(-60), Some(-120), Some(-1440), Some(-10080)]
                };
                e.alarm = p[p.iter().position(|&a| a == e.alarm).map_or(0, |a| cycle(a, p.len()))];
            }
            F::Reply => {
                if let Some(p) = e.people.iter_mut().find(|p| me.iter().any(|m| m.eq_ignore_ascii_case(&p.addr))) {
                    p.part = cycle(p.part as usize, ics::PARTSTAT.len()) as u8;
                }
            }
            F::Done => e.done = !e.done,
            _ => {}
        }
    }

    /// Segna fatta (o da fare) un'attività.
    pub(crate) fn check(&mut self, i: usize) {
        if let Some(e) = self.evs.get_mut(i) {
            e.done = !e.done;
            (e.changed, e.seq, self.dirty) = (true, e.seq + 1, true);
        }
        self.sync_soon();
    }

    /// Fatto: senza titolo l'evento resta aperto.
    pub(crate) fn done(&mut self) {
        let Some(mut ed) = self.ed.take() else { return };
        if ed.e.title.trim().is_empty() {
            self.note = "Scrivi un titolo".into();
            self.ed = Some(ed);
            return;
        }
        // Invitati: restano quelli che ci sono, i nuovi aspettano risposta.
        let old = core::mem::take(&mut ed.e.people);
        let mut people: Vec<Person> = old.iter().filter(|p| p.org).cloned().collect();
        for a in ed.who.split([',', ';', ' ']).filter(|a| a.contains('@')) {
            people.push(old.iter().find(|p| !p.org && p.addr.eq_ignore_ascii_case(a)).cloned().unwrap_or_else(|| Person { addr: a.into(), ..Person::default() }));
        }
        if !people.is_empty() && !people.iter().any(|p| p.org) {
            if let Some(a) = self.books.get(ed.e.cal as usize).map(|b| b.account.clone()).filter(|a| !a.is_empty()) {
                people.insert(0, Person { addr: a, org: true, part: 1, ..Person::default() });
            }
        }
        ed.e.people = people;
        let mut e = ed.e;
        if e.day != SENZA {
            self.sel = e.day;
        }
        // Da ora di qui a quella del fuso dell'evento.
        if !e.all && !e.todo {
            let (d0, from) = zone::source(&self.zones, &e.tz, e.day, e.from);
            let (d1, to) = zone::source(&self.zones, &e.tz, e.day + e.span as i32, e.to);
            (e.day, e.from, e.span, e.to) = (d0, from, (d1 - d0).max(0) as u16, to);
            if e.to == 0 && e.span > 0 {
                (e.span, e.to) = (e.span - 1, 1440);
            }
        }
        (e.changed, e.seq) = (true, if ed.i.is_some() { e.seq + 1 } else { 0 });
        let i = match ed.i.filter(|&i| i < self.evs.len()) {
            Some(i) => match ed.occ {
                // Solo questa: una copia col suo giorno di partenza.
                Some((src, _)) if !ed.series => {
                    e.orig = Some(src);
                    (e.href, e.etag) = (String::new(), String::new());
                    e.set_rule("");
                    e.ex.clear();
                    self.evs[i].changed = true;
                    self.evs.push(e);
                    self.evs.len() - 1
                }
                // Tutta la serie: si sposta di quanto si è spostata questa.
                Some((src, _)) => {
                    let m = &self.evs[i];
                    let shift = e.day - src;
                    e.day = m.day + shift;
                    e.ex = m.ex.iter().map(|x| x + shift).collect();
                    let r = e.rule.clone();
                    e.set_rule(&r);
                    self.evs[i] = e;
                    i
                }
                None => {
                    let r = e.rule.clone();
                    e.set_rule(&r);
                    self.evs[i] = e;
                    i
                }
            },
            None => {
                let r = e.rule.clone();
                e.set_rule(&r);
                self.evs.push(e);
                self.evs.len() - 1
            }
        };
        (self.pick, self.dirty) = (Some(i), true);
        self.sync_soon();
    }

    /// Canc: elimina l'evento scelto (o quello aperto); Ctrl+Z lo rimette. Di una ripetizione toglie quella
    /// sola, salvo «Modifica: tutta la serie».
    pub(crate) fn delete(&mut self) {
        let Some(i) = self.picked() else { return };
        if self.locked(i) {
            return;
        }
        let (uid, title, orig) = (self.evs[i].uid.clone(), self.evs[i].title.clone(), self.evs[i].orig);
        let one = match &self.ed {
            Some(ed) => ed.occ.filter(|_| !ed.series).map(|o| o.0),
            None => self.occ(i, self.sel_day()).filter(|_| !self.evs[i].rule.is_empty()).map(|o| o.src),
        };
        let before: Vec<Ev> = self.evs.iter().filter(|e| e.uid == uid).cloned().collect();
        let master = self.evs.iter().position(|e| e.uid == uid && e.orig.is_none());
        match (one.or(orig), master) {
            (Some(d), Some(m)) => {
                self.evs[m].ex.push(d);
                (self.evs[m].changed, self.evs[m].seq) = (true, self.evs[m].seq + 1);
                if orig.is_some() {
                    self.evs.remove(i);
                }
            }
            _ => self.remove(&uid),
        }
        self.note = format!("Eliminato «{title}»: Ctrl+Z lo rimette");
        (self.undo, self.pick, self.ed, self.dirty) = (Some((uid, before)), None, None, true);
        self.sync_soon();
    }

    fn sel_day(&self) -> i32 {
        if self.view == AGENDA {
            self.agenda().get(self.row).map_or(self.sel, |r| r.0)
        } else {
            self.sel
        }
    }

    /// Toglie un evento con tutte le sue ripetizioni cambiate, e lo ricorda per il server.
    pub(crate) fn remove(&mut self, uid: &str) {
        for e in self.evs.iter().filter(|e| e.uid == uid && !e.href.is_empty()) {
            let url = self.books.get(e.cal as usize).map_or(String::new(), |b| b.url.clone());
            self.gone.push((url, e.href.clone(), e.etag.clone()));
        }
        self.evs.retain(|e| e.uid != uid);
        self.dirty = true;
    }

    pub(crate) fn restore(&mut self) {
        let Some((uid, before)) = self.undo.take() else { return };
        self.gone.retain(|g| !before.iter().any(|e| e.href == g.1));
        self.evs.retain(|e| e.uid != uid);
        if let Some(e) = before.iter().find(|e| e.day != SENZA) {
            self.sel = e.day;
        }
        let at = self.evs.len();
        self.evs.extend(before.into_iter().map(|e| Ev { changed: true, ..e }));
        (self.pick, self.dirty) = (Some(at), true);
        self.sync_soon();
    }

    /// Tasti con un evento aperto: Tab e frecce su e giù tra i campi, destra e sinistra (e lo
    /// spazio) cambiano i valori, Invio salva, Esc annulla, Ctrl+Canc elimina.
    pub(crate) fn edit_key(&mut self, b: u32, ch: Option<char>, ctrl: bool, shift: bool) -> bool {
        let Some(text) = self.ed.as_ref().map(|ed| ed.field().is_text()) else { return false };
        match (b, ch) {
            (13, _) => self.done(),
            (27, _) => self.ed = None,
            (K_DEL, _) if ctrl => self.delete(),
            (9, _) => self.move_at(if shift { -1 } else { 1 }),
            (K_UP, _) => self.move_at(-1),
            (K_DOWN, _) => self.move_at(1),
            (K_LEFT, _) => self.step(-1),
            (K_RIGHT, _) => self.step(1),
            (8 | K_PAROLA | K_TUTTO, _) if text => self.ed.iter_mut().filter_map(Edit::text).for_each(|t| canc(t, b)),
            (_, Some(' ')) if !text => self.step(1),
            (_, Some(c)) if text && !ctrl => self.ed.iter_mut().filter_map(Edit::text).for_each(|t| t.push(c)),
            _ => return false,
        }
        true
    }
}
