//! Nome di una nota: rinominare e spostare (i collegamenti `[[…]]` e le lavagne seguono), e rileggere
//! le note quando i file cambiano da fuori.
use super::*;
use haiku_md::canvas::{Canvas, NodeKind};

/// Riscrive il bersaglio dei `[[…]]` per cui `f` risponde; il codice recintato resta com'è.
fn relink(src: &str, f: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut code = false;
    for l in src.split_inclusive('\n') {
        let t = l.trim_start();
        code ^= t.starts_with("```") || t.starts_with("~~~");
        let mut rest = l;
        while let Some(a) = rest.find("[[").filter(|_| !code) {
            let Some(e) = rest[a..].find("]]") else { break };
            let inner = &rest[a + 2..a + e];
            let t = &inner[..inner.find(['|', '#', '^']).unwrap_or(inner.len())];
            out.push_str(&rest[..a + 2]);
            match f(t.trim()) {
                Some(n) => out.push_str(&n),
                None => out.push_str(t),
            }
            out.push_str(&inner[t.len()..]);
            out.push_str("]]");
            rest = &rest[a + e + 2..];
        }
        out.push_str(rest);
    }
    out
}

impl Appunti {
    /// Apre il campo col nome della nota.
    pub(crate) fn ask_name(&mut self) {
        self.ren = self.cur.map(|i| String::from(self.notes[i].0.trim_end_matches(".canvas")));
        self.ren_err = false;
        self.page_note = true;
        self.show_graph = false;
    }

    /// Nuovo nome (con `/` la nota cambia cartella): falso se non va bene o c'è già.
    pub fn rename(&mut self, new: &str) -> bool {
        let Some(i) = self.cur else { return false };
        self.name_note(i, new)
    }

    /// Una nota nuova lasciata prende il nome dal suo titolo.
    pub(crate) fn autoname(&mut self) {
        let Some(i) = self.cur else { return };
        let (dir, base) = self.notes[i].0.rsplit_once('/').map_or((String::new(), &self.notes[i].0[..]), |(a, b)| (format!("{a}/"), b));
        if !base.starts_with("Senza titolo") {
            return;
        }
        let title: String = haiku_md::parse(&self.notes[i].1).title().chars().map(|c| if "/\\[]|#^:".contains(c) { ' ' } else { c }).take(80).collect();
        if !title.trim().is_empty() {
            self.name_note(i, &format!("{dir}{}", title.trim()));
        }
    }

    fn name_note(&mut self, i: usize, new: &str) -> bool {
        let old = self.notes[i].0.clone();
        let mut new = String::from(new.trim().trim_matches('/').trim_end_matches(".md"));
        if old.ends_with(".canvas") && !new.ends_with(".canvas") {
            new.push_str(".canvas");
        }
        if new == old {
            return true;
        }
        let bad = new.split('/').any(|p| p.trim().is_empty() || p.starts_with('.')) || new.contains(['[', ']', '|', '#', '^', '\\']);
        if bad || self.notes.iter().enumerate().any(|(j, n)| j != i && n.0.eq_ignore_ascii_case(&new)) {
            return false;
        }
        let short = new.rsplit('/').next().unwrap_or(&new);
        let twin = self.notes.iter().enumerate().any(|(j, n)| j != i && n.0.rsplit('/').next().is_some_and(|s| s.eq_ignore_ascii_case(short)));
        let me = self.vault.notes.iter().position(|e| e.path == old);
        let mine = |t: &str| !t.is_empty() && self.vault.resolve(t) == me;
        let mut edits = Vec::new();
        for (j, (path, src)) in self.notes.iter().enumerate() {
            let s = if path.ends_with(".canvas") {
                let mut c = Canvas::parse(src);
                let mut hit = false;
                for n in c.nodes.iter_mut().filter(|n| n.kind == NodeKind::File && mine(&n.text)) {
                    n.text = format!("{new}.md");
                    hit = true;
                }
                if !hit {
                    continue;
                }
                c.write()
            } else {
                relink(src, |t| mine(t).then(|| String::from(if t.contains('/') || twin { &new } else { short })))
            };
            if s != *src {
                edits.push((j, s));
            }
        }
        let own = edits.iter().any(|e| e.0 == i);
        for (j, s) in edits {
            self.notes[j].1 = s;
            if !self.changed.contains(&j) {
                self.changed.push(j);
            }
        }
        self.notes[i].0 = new;
        self.want_move.push(i);
        self.reindex();
        if self.cur == Some(i) {
            if own {
                self.cur = None;
                self.open(i);
            } else {
                self.note = haiku_md::parse(&self.notes[i].1);
            }
        }
        true
    }

    /// Note rilette dai file (stesso ordine di `unlocked`): `cur` è dove è finita quella aperta.
    pub fn reload(&mut self, notes: Vec<(String, String)>, cur: Option<usize>, unlocked: Vec<usize>) {
        let same = cur.is_some_and(|i| self.cur.is_some_and(|o| self.notes[o].1 == notes[i].1));
        let page = self.page_note;
        self.notes = notes;
        self.unlocked = unlocked;
        self.changed.clear();
        self.want_move.clear();
        (self.pick, self.grab, self.slash) = (None, None, None);
        self.reindex();
        if same {
            self.cur = cur;
            return;
        }
        self.cur = None;
        match cur.or_else(|| self.list().first().copied()) {
            Some(i) => self.open(i),
            None => {
                self.t = Testo::new("", "nota.md");
                self.note = Default::default();
                (self.board, self.pw, self.ren) = (None, None, None);
            }
        }
        self.page_note = page && cur.is_some();
    }
}
