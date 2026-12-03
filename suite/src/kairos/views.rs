//! Viste calcolate della libreria: anni, mesi e giorni, ricordi, luoghi, persone, ricerca.
//! Tutte lavorano su indici in `Library::photos` e saltano nascoste ed eliminate.
use super::*;
use alloc::collections::BTreeMap;

/// Livello di zoom della libreria.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Zoom {
    Years,
    Months,
    Days,
    All,
}

/// Gruppo di foto (anno, mese, giorno, data d'importazione).
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub key: u64,
    pub title: String,
    /// Luoghi principali del gruppo.
    pub sub: String,
    pub items: Vec<usize>,
}

/// Ricordo: una scelta di foto con titolo, da guardare come film.
#[derive(Clone, Debug, PartialEq)]
pub struct Memory {
    pub title: String,
    pub sub: String,
    /// In ordine di scatto.
    pub items: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub name: String,
    pub gps: Option<(i32, i32)>,
    pub items: Vec<usize>,
}

impl Library {
    /// Raggruppa `items` (dal più recente) per anno, mese o giorno di scatto.
    pub fn groups(&self, items: &[usize], z: Zoom) -> Vec<Group> {
        self.group_by(items, |p| match z {
            Zoom::Years => p.date / 100_000_000,
            Zoom::Months => p.date / 1_000_000,
            _ => p.date / 10_000,
        })
        .into_iter()
        .map(|mut g| {
            let d = self.photos[g.items[0]].date;
            g.title = match z {
                Zoom::Years => format!("{}", g.key),
                Zoom::Months => fmt_month(d),
                _ => fmt_day(d),
            };
            g
        })
        .collect()
    }

    /// Gruppi consecutivi con la stessa chiave; il sottotitolo elenca i luoghi.
    pub fn group_by(&self, items: &[usize], key: impl Fn(&Photo) -> u64) -> Vec<Group> {
        let mut v: Vec<Group> = Vec::new();
        for &i in items {
            let k = key(&self.photos[i]);
            match v.last_mut() {
                Some(g) if g.key == k => g.items.push(i),
                _ => v.push(Group { key: k, title: String::new(), sub: String::new(), items: alloc::vec![i] }),
            }
        }
        v.iter_mut().for_each(|g| g.sub = self.places_line(&g.items));
        v
    }

    /// "Cortina d'Ampezzo e Milano", "Milano, Roma e altri 2".
    pub fn places_line(&self, items: &[usize]) -> String {
        let mut n: Vec<(&str, usize)> = Vec::new();
        for &i in items {
            let p = self.photos[i].place.as_str();
            if p.is_empty() {
                continue;
            }
            match n.iter_mut().find(|x| x.0 == p) {
                Some(x) => x.1 += 1,
                None => n.push((p, 1)),
            }
        }
        n.sort_by(|a, b| b.1.cmp(&a.1));
        match n.len() {
            0 => String::new(),
            1 => n[0].0.into(),
            2 => format!("{} e {}", n[0].0, n[1].0),
            3 => format!("{}, {} e {}", n[0].0, n[1].0, n[2].0),
            k => format!("{}, {} e altri {}", n[0].0, n[1].0, k - 2),
        }
    }

    /// Foto di copertina: preferita, poi più stelle, poi la più recente.
    pub fn key_photo(&self, items: &[usize]) -> Option<usize> {
        items.iter().copied().max_by_key(|&i| {
            let p = &self.photos[i];
            (p.fav as u8 * 10 + p.stars, !p.video, p.date)
        })
    }

    /// Ricordi generati: luoghi, persone, mesi pieni e preferiti (dal più recente).
    pub fn memories(&self) -> Vec<Memory> {
        let all = self.matching(|_| true);
        let mut v: Vec<Memory> = Vec::new();
        let mut push = |title: String, mut items: Vec<usize>, min: usize| {
            if items.len() >= min {
                items.sort_by_key(|&i| self.photos[i].date);
                let sub = fmt_span(self.photos[items[0]].date, self.photos[*items.last().unwrap()].date);
                v.push(Memory { title, sub, items });
            }
        };
        for p in self.places() {
            push(p.name, p.items, 3);
        }
        for (name, items) in self.people() {
            let ad = if name.starts_with(['A', 'E', 'I', 'O', 'U']) { "ad" } else { "a" };
            push(format!("Insieme {ad} {name}"), items, 3);
        }
        for g in self.groups(&all, Zoom::Months) {
            push(g.title, g.items, 6);
        }
        push("I preferiti".into(), all.iter().copied().filter(|&i| self.photos[i].fav).collect(), 3);
        v.sort_by_key(|m| core::cmp::Reverse(self.photos[*m.items.last().unwrap()].date));
        v
    }

    /// Luoghi con foto, dal più fotografato; coordinate medie (o dal dizionario).
    pub fn places(&self) -> Vec<Place> {
        let mut m: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        for i in self.matching(|p| !p.place.is_empty()) {
            m.entry(self.photos[i].place.as_str()).or_default().push(i);
        }
        let mut v: Vec<Place> = m
            .into_iter()
            .map(|(name, items)| {
                let g: Vec<(i32, i32)> = items.iter().filter_map(|&i| self.photos[i].gps).collect();
                let gps = if g.is_empty() { place_gps(name) } else { Some((g.iter().map(|x| x.0 as i64).sum::<i64>() as i32 / g.len() as i32, (g.iter().map(|x| x.1 as i64).sum::<i64>() / g.len() as i64) as i32)) };
                Place { name: name.into(), gps, items }
            })
            .collect();
        v.sort_by(|a, b| b.items.len().cmp(&a.items.len()).then(a.name.cmp(&b.name)));
        v
    }

    /// Persone e animali con le loro foto, dal più presente.
    pub fn people(&self) -> Vec<(String, Vec<usize>)> {
        let mut m: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        for i in self.matching(|p| !p.people.is_empty()) {
            for n in &self.photos[i].people {
                m.entry(n.as_str()).or_default().push(i);
            }
        }
        let mut v: Vec<(String, Vec<usize>)> = m.into_iter().map(|(k, v)| (String::from(k), v)).collect();
        v.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then(a.0.cmp(&b.0)));
        v
    }

    /// Ricerca: ogni parola deve trovarsi nel nome, nella didascalia, nel luogo, nella
    /// fotocamera, nelle parole chiave, nelle persone o nella data ("ottobre", "2026").
    pub fn search(&self, q: &str) -> Vec<usize> {
        let words: Vec<&str> = q.split_whitespace().collect();
        if words.is_empty() {
            return Vec::new();
        }
        self.matching(|p| {
            let (y, m, _, _, _) = parts(p.date);
            words.iter().all(|w| {
                has(p.name(), w)
                    || has(&p.caption, w)
                    || has(&p.place, w)
                    || has(&p.camera, w)
                    || p.tags.iter().chain(&p.people).any(|t| has(t, w))
                    || (m >= 1 && m <= 12 && has(MESI[m as usize - 1], w))
                    || (w.len() == 4 && w.parse() == Ok(y))
                    || (p.fav && has("preferite", w))
                    || (p.video && has("video", w))
            })
        })
    }

    /// Suggerimenti per categoria mentre si scrive: (categoria, testo, quante foto).
    pub fn suggest(&self, q: &str) -> Vec<(&'static str, String, usize)> {
        let q = q.trim();
        if q.is_empty() {
            return Vec::new();
        }
        let mut v: Vec<(&'static str, String, usize)> = Vec::new();
        let mut add = |cat: &'static str, s: &str| match v.iter_mut().find(|x| x.0 == cat && x.1 == s) {
            Some(x) => x.2 += 1,
            None => v.push((cat, s.into(), 1)),
        };
        for i in self.matching(|_| true) {
            let p = &self.photos[i];
            for (cat, s) in [("Luoghi", &p.place), ("Fotocamere", &p.camera)] {
                if !s.is_empty() && has(s, q) {
                    add(cat, s);
                }
            }
            p.people.iter().filter(|t| has(t, q)).for_each(|t| add("Persone", t));
            p.tags.iter().filter(|t| has(t, q)).for_each(|t| add("Parole chiave", t));
            let mo = fmt_month(p.date);
            if p.date > 0 && has(&mo, q) {
                add("Date", &mo);
            }
        }
        v.truncate(8);
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_memories_places_search() {
        let mut l = Library::default();
        for i in 0..8u32 {
            let mut p = Photo::new(&format!("/f/{i}.jpg"));
            p.date = stamp(2026, 10 - i / 4, 1 + i, 10, 0);
            p.place = if i < 4 { "Cortina d'Ampezzo".into() } else { "Milano".into() };
            p.camera = "Fujifilm X-T5".into();
            if i % 2 == 0 {
                p.people.push("Anna".into());
            }
            p.fav = i < 3;
            l.add(p);
        }
        let all = l.matching(|_| true);
        assert_eq!(all[0], 3, "dalla più recente");
        let m = l.groups(&all, Zoom::Months);
        assert_eq!((m.len(), m[0].title.as_str(), m[0].sub.as_str()), (2, "Ottobre 2026", "Cortina d'Ampezzo"));
        assert_eq!(l.groups(&all, Zoom::Years)[0].sub, "Cortina d'Ampezzo e Milano");
        assert_eq!(l.groups(&all, Zoom::Days).len(), 8);
        let mem = l.memories();
        let t: Vec<&str> = mem.iter().map(|m| m.title.as_str()).collect();
        assert!(t.contains(&"Cortina d'Ampezzo") && t.contains(&"Insieme ad Anna") && t.contains(&"I preferiti"), "{t:?}");
        assert!(mem.iter().all(|m| m.items.windows(2).all(|w| l.photos[w[0]].date <= l.photos[w[1]].date)));
        let pl = l.places();
        assert_eq!((pl.len(), pl[0].items.len()), (2, 4));
        assert!(pl[0].gps.is_some(), "dal dizionario");
        assert_eq!(l.search("anna ottobre").len(), 2);
        assert_eq!(l.search("fuji 2026").len(), 8);
        assert!(l.search("parigi").is_empty());
        let s = l.suggest("mi");
        assert_eq!(s[0], ("Luoghi", "Milano".into(), 4));
        l.photos[3].hidden = true;
        assert_eq!(l.matching(|_| true).len(), 7);
    }
}
