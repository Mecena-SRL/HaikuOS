//! Grafo delle note (come Obsidian): ogni nota un pallino, ogni collegamento un filo; la nota
//! aperta e le sue vicine si accendono; un clic apre. Disposizione dal cuore (`Vault::layout`, interi),
//! rifatta solo quando cambiano le note o i collegamenti.
use super::*;
use crate::draw::*;
use haiku_testo::draw::nums;

/// Segmento sottile (comando 8).
fn seg(o: &mut Vec<u8>, a: (i32, i32), b: (i32, i32), c: u8) {
    if o.len() + 10 <= haiku_testo::draw::MAX_PAINT {
        o.push(8);
        nums(o, &[a.0, a.1, b.0, b.1]);
        o.push(c);
    }
}

impl Appunti {
    /// Posizioni del grafo, ricalcolate se i collegamenti sono cambiati.
    fn graph_pos(&mut self) -> Vec<(i32, i32)> {
        let edges = self.vault.edges();
        let key = edges.iter().fold(self.vault.notes.len() as u64, |h, e| h.wrapping_mul(31).wrapping_add((e.0 * 1009 + e.1) as u64));
        if self.graph.0 != key || self.graph.1.len() != self.vault.notes.len() {
            self.graph = (key, self.vault.layout(90));
        }
        self.graph.1.clone()
    }

    pub(crate) fn graph_pane(&mut self, o: &mut Vec<u8>, r: [i32; 4], fs: i32) {
        let pos = self.graph_pos();
        let n = pos.len();
        let narrow = self.narrow();
        let mut top = r[1] + 16;
        if narrow {
            label(o, r[0] + 14, top, 0, (fs + 1) as u8, ACCENT, 1, "‹ Note");
            self.hits.push(([r[0], top - 8, fs * 7, fs * 2 + 8], Hit::Back));
            top += fs * 2;
        }
        let edges = self.vault.edges();
        user(o, r[0] + 20, top, r[2] - 40, fs + 5, TEXT, true, "Grafo");
        let sub = format!("{} note · {} collegamenti", n, edges.len());
        label(o, r[0] + 20, top + fs * 2 + 2, 0, (fs - 1) as u8, TEXT3, 4, &sub);
        top += fs * 4 + 8;
        if n == 0 {
            return;
        }
        // Dal piano del grafo all'area, lasciando posto ai nomi.
        let (x0, x1) = (pos.iter().map(|p| p.0).min().unwrap(), pos.iter().map(|p| p.0).max().unwrap());
        let (y0, y1) = (pos.iter().map(|p| p.1).min().unwrap(), pos.iter().map(|p| p.1).max().unwrap());
        let pad = fs * 5;
        let (aw, ah) = ((r[2] - pad * 2).max(40), (r[3] - (top - r[1]) - fs * 6).max(40));
        let s = |v: i32, a: i32, b: i32, len: i32| if b > a { (v - a) as i64 * len as i64 / (b - a) as i64 } else { len as i64 / 2 } as i32;
        let at: Vec<(i32, i32)> = pos.iter().map(|p| (r[0] + pad + s(p.0, x0, x1, aw), top + fs + s(p.1, y0, y1, ah))).collect();
        // La nota aperta e le sue vicine.
        let me = self.cur.and_then(|c| self.vault.notes.iter().position(|e| e.path == self.notes[c].0));
        let near = |i: usize| edges.iter().any(|e| Some(e.0) == me && e.1 == i || Some(e.1) == me && e.0 == i);
        let mut deg = alloc::vec![0i32; n];
        for e in &edges {
            deg[e.0] += 1;
            deg[e.1] += 1;
        }
        for e in &edges {
            let on = Some(e.0) == me || Some(e.1) == me;
            seg(o, at[e.0], at[e.1], if on { ACCENT } else { SEP });
        }
        for i in 0..n {
            let (x, y) = at[i];
            let rad = (4 + deg[i] * 2).min(12);
            let e = &self.vault.notes[i];
            let (c, lc) = if Some(i) == me {
                (ACCENT, TEXT)
            } else if near(i) {
                (ACCENT, TEXT2)
            } else if e.path.ends_with(".canvas") {
                (17, TEXT3)
            } else if deg[i] == 0 {
                (SEP, TEXT3)
            } else {
                (TEXT3, TEXT3)
            };
            if Some(i) == me {
                circle(o, x, y, rad + 5, PICK);
            }
            circle(o, x, y, rad, c);
            if near(i) && Some(i) != me {
                circle(o, x, y, rad - 2, WINDOW);
                circle(o, x, y, rad - 4, c);
            }
            let name = e.name().trim_end_matches(".canvas");
            let w = fs * 9;
            // Il nome resta dentro l'area anche per i pallini sul bordo (telefono).
            let lx = (x - w / 2).clamp(r[0] + 4, (r[0] + r[2] - w - 4).max(r[0] + 4));
            label(o, lx, y + rad + 4, w, (fs - 2) as u8, lc, 4 | 8 | (Some(i) == me) as u8, name);
            let j = self.notes.iter().position(|nn| nn.0 == e.path).unwrap_or(i);
            self.hits.push(([x - rad - 6, y - rad - 6, rad * 2 + 12, rad * 2 + fs + 12], Hit::GNode(j)));
        }
        label(o, r[0] + 20, r[1] + r[3] - fs * 2 - 4, 0, (fs - 2) as u8, TEXT3, 0, "Un clic apre la nota · Esc chiude il grafo");
    }
}
