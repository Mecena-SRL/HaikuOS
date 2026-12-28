//! Tabelle: un paragrafo che comincia con U+F100 è una riga, e ogni U+F100 apre una cella. Righe di
//! seguito fanno una tabella, a colonne uguali. Il testo resta testo: stili, annulla e cerca valgono.
use super::*;

pub const CELLA: char = '\u{F100}';
/// Spazio fra il filo e le parole.
const ARIA: i32 = 6;

pub fn riga(l: &str) -> bool {
    l.starts_with(CELLA)
}

impl Carta {
    /// Il pezzo a video finisce col suo paragrafo o con la sua cella.
    pub(crate) fn fine_pezzo(&self, v: &Vis) -> bool {
        self.t.lines[v.row].chars().nth(v.b).is_none_or(|c| c == CELLA)
    }

    /// Le righe a video di una riga di tabella larga `tw`, da `y`: una riga di ogni cella per volta.
    pub(crate) fn impagina_riga(&self, lay: &mut Vec<Vis>, base: Vis, tw: i32) -> i32 {
        let r = base.row;
        let l: Vec<char> = self.t.lines[r].chars().collect();
        let n = l.iter().filter(|&&c| c == CELLA).count() as i32;
        let w = tw / n.max(1);
        let celle: Vec<Vec<(usize, usize)>> = (0..l.len())
            .filter(|&i| l[i] == CELLA)
            .map(|i| {
                let fine = l[i + 1..].iter().position(|&c| c == CELLA).map_or(l.len(), |k| i + 1 + k);
                self.wrap_fra(r, i + 1, fine, w - 2 * ARIA, w - 2 * ARIA, base.base, base.head)
            })
            .collect();
        let alte = celle.iter().map(Vec::len).max().unwrap_or(1);
        let tag = self.t.side.tags[r];
        let mut y = base.y + ARIA / 2;
        for k in 0..alte {
            let imm = celle.iter().filter_map(|c| c.get(k)).flat_map(|&(a, b)| &l[a..b]);
            let alta = imm.filter_map(|&c| figure::figura(c).and_then(|n| self.misure(n))).map(|m| m.1 + 4).max().unwrap_or(0);
            let (size, h) = celle.iter().filter_map(|c| c.get(k)).map(|&(a, b)| if self.t.m.cells { (base.base, self.t.m.lh) } else { self.alte(r, a, b, base.base, base.head) }).fold((0, 0), |m, x| (m.0.max(x.0), m.1.max(x.1)));
            for (i, c) in celle.iter().enumerate() {
                let Some(&(a, b)) = c.get(k) else { continue };
                let spazio = (w - 2 * ARIA) * 64 - self.measure(r, a, b, base.base, base.head).0;
                let sposta = match (tag >> 2) & 3 {
                    1 => spazio / 128,
                    2 => spazio / 64,
                    _ => 0,
                };
                lay.push(Vis { a, b, x: i as i32 * w + ARIA + sposta.max(0), y, h: h.max(alta), su: (alta - h).max(0), size, cella: [i as i32 * w, w], ..base });
            }
            y += h.max(alta);
        }
        y + ARIA / 2
    }

    /// I riquadri delle celle della riga a video `i`, se è la prima della sua riga di tabella:
    /// (x dal bordo del testo, y del documento, w, h).
    pub(crate) fn riquadri(&self, i: usize) -> Vec<[i32; 4]> {
        let v = self.lay[i];
        if v.cella[1] == 0 || i > 0 && self.lay[i - 1].row == v.row {
            return Vec::new();
        }
        let fondo = self.lay[i..].iter().take_while(|u| u.row == v.row).map(|u| u.y + u.h).max().unwrap_or(v.y) + ARIA / 2;
        let n = self.t.lines[v.row].chars().filter(|&c| c == CELLA).count() as i32;
        (0..n).map(|k| [k * v.cella[1], v.y - ARIA / 2, v.cella[1] + 1, fondo - v.y + ARIA / 2 + 1]).collect()
    }

    /// Inizio di ogni cella (dopo il suo segno) nella riga `r`.
    fn inizi(&self, r: usize) -> Vec<usize> {
        self.t.lines[r].chars().enumerate().filter(|x| x.1 == CELLA).map(|x| x.0 + 1).collect()
    }

    fn e_riga(&self, r: usize) -> bool {
        self.t.lines.get(r).is_some_and(|l| riga(l))
    }

    fn vuota(&self, r: usize) -> bool {
        self.t.lines[r].chars().all(|c| c == CELLA)
    }

    /// Una tabella nuova di 3 righe e 3 colonne dove sta il cursore.
    pub(crate) fn nuova_tabella(&mut self) {
        if self.e_riga(self.t.cur.row) {
            return;
        }
        let una: String = [CELLA; 3].iter().collect();
        let prima = if self.t.sel().map_or(self.t.cur.col, |s| s.0.col) > 0 { "\n" } else { "" };
        self.t.type_str(&format!("{prima}{una}\n{una}\n{una}\n"));
        let r = self.t.cur.row - 3;
        self.t.go(at(r, 1), false);
    }

    fn riga_nuova(&mut self, r: usize) {
        let n = self.inizi(r).len();
        self.t.go(at(r, chars(&self.t.lines[r])), false);
        let s: String = core::iter::once('\n').chain(core::iter::repeat_n(CELLA, n)).collect();
        self.t.type_str(&s);
        self.t.go(at(r + 1, 1), false);
    }

    fn togli_riga(&mut self, r: usize) {
        let e = chars(&self.t.lines[r]);
        let (a, b) = if r + 1 < self.t.lines.len() { (at(r, 0), at(r + 1, 0)) } else if r > 0 { (at(r - 1, chars(&self.t.lines[r - 1])), at(r, e)) } else { (at(r, 0), at(r, e)) };
        self.t.replace_range(a, b, "");
    }

    /// Aggiunge (o toglie) la colonna del cursore a tutta la tabella.
    fn colonna(&mut self, piu: bool) {
        let c = self.t.cur;
        let k = self.inizi(c.row).iter().filter(|&&i| i <= c.col).count().max(1) - 1;
        let (mut a, mut b) = (c.row, c.row);
        while a > 0 && self.e_riga(a - 1) {
            a -= 1;
        }
        while self.e_riga(b + 1) {
            b += 1;
        }
        for (volta, r) in (a..=b).enumerate() {
            let (inizi, fine) = (self.inizi(r), chars(&self.t.lines[r]));
            let Some(&i) = inizi.get(k.min(inizi.len().saturating_sub(1))) else { continue };
            let j = inizi.get(k + 1).map_or(fine, |&j| j - 1);
            if piu {
                self.t.replace_range(at(r, j), at(r, j), "\u{F100}");
            } else if inizi.len() > 1 {
                self.t.replace_range(at(r, i - 1), at(r, j), "");
            }
            if volta > 0 {
                self.t.chain();
            }
        }
        let inizi = self.inizi(c.row);
        let k = if piu { k + 1 } else { k };
        self.t.go(at(c.row, inizi[k.min(inizi.len() - 1)]), false);
    }

    /// I dati della tabella del cursore per un grafico: il titolo (l'intestazione della colonna dei numeri)
    /// e poi «nome numero» per riga. La colonna è la prima, dopo quella dei nomi, che ha dei numeri.
    pub(crate) fn dati(&self, qui: usize) -> Option<String> {
        let mut a = qui;
        while a > 0 && self.e_riga(a - 1) {
            a -= 1;
        }
        let righe: Vec<Vec<&str>> = (a..self.t.lines.len()).take_while(|&r| self.e_riga(r)).map(|r| self.t.lines[r].split(CELLA).skip(1).collect()).collect();
        // «1.200,50 €» → «1200,50».
        let numero = |s: &str| {
            let n: String = s.chars().filter(|c| !c.is_whitespace() && !"€$£%".contains(*c)).collect();
            let n = if n.contains(',') { n.replace('.', "") } else { n };
            n.replace(',', ".").parse::<f64>().ok().filter(|v| v.is_finite()).map(|_| n)
        };
        let col = (1..16).find(|&c| righe.iter().any(|r| r.get(c).is_some_and(|s| numero(s).is_some())))?;
        let mut s = String::new();
        for (i, r) in righe.iter().enumerate() {
            match r.get(col).and_then(|v| numero(v)) {
                Some(v) => s += &format!("{} {v}\n", r[0]),
                None if i == 0 => s += &format!("{}\n", r.get(col).unwrap_or(&"")),
                None => {}
            }
        }
        Some(s)
    }

    /// Il grafico va subito sotto la tabella: il cursore ci va.
    pub fn chiedi_grafico(&mut self) -> Option<(u32, String)> {
        let tipo = self.grafico.take()?;
        let dati = self.dati(self.t.cur.row)?;
        let mut r = self.t.cur.row;
        while self.e_riga(r + 1) {
            r += 1;
        }
        if r + 1 == self.t.lines.len() {
            self.t.go(at(r, chars(&self.t.lines[r])), false);
            self.t.type_str("\n");
        } else {
            self.t.go(at(r + 1, 0), false);
        }
        Some((tipo, dati))
    }

    /// Le voci del menu: 90 riga sotto, 91 togli riga, 92 colonna a destra, 93 togli colonna.
    pub(crate) fn act_tabella(&mut self, id: u16) {
        let r = self.t.cur.row;
        if !self.e_riga(r) {
            return;
        }
        match id {
            90 => self.riga_nuova(r),
            91 => {
                self.togli_riga(r);
                let r = self.t.cur.row;
                self.t.go(at(r, self.e_riga(r) as usize), false);
            }
            _ => self.colonna(id == 92),
        }
    }

    /// I tasti dentro una tabella (`b` senza modificatori): vero se è fatto.
    pub(crate) fn tasto_tabella(&mut self, b: u32, shift: bool, ctrl: bool, scrive: bool) -> bool {
        let c = self.t.cur;
        if self.t.focus.is_some() || !self.e_riga(c.row) || ctrl {
            return false;
        }
        let inizi = self.inizi(c.row);
        match b {
            9 => {
                let k = inizi.iter().filter(|&&i| i <= c.col).count().max(1) - 1;
                let a = match (shift, inizi.get(k + 1)) {
                    (false, Some(&i)) => at(c.row, i),
                    (false, None) if self.e_riga(c.row + 1) => at(c.row + 1, 1),
                    (false, None) => {
                        self.riga_nuova(c.row);
                        return true;
                    }
                    (true, _) if k > 0 => at(c.row, inizi[k - 1]),
                    (true, _) if c.row > 0 && self.e_riga(c.row - 1) => at(c.row - 1, self.inizi(c.row - 1).pop().unwrap_or(1)),
                    _ => c,
                };
                self.t.go(a, false);
            }
            // Invio: una riga sotto; sull'ultima riga vuota si esce dalla tabella.
            13 => {
                if self.vuota(c.row) && !self.e_riga(c.row + 1) {
                    self.t.replace_range(at(c.row, 0), at(c.row, inizi.len()), "");
                } else {
                    self.riga_nuova(c.row);
                }
            }
            // A inizio cella il segno non si cancella: una riga tutta vuota se ne va.
            8 if self.t.sel().is_none() && (c.col == 0 || inizi.contains(&c.col)) => {
                if self.vuota(c.row) {
                    self.togli_riga(c.row);
                } else if c.col > 1 {
                    self.t.go(at(c.row, c.col - 1), false);
                }
            }
            K_DEL if self.t.sel().is_none() && self.t.lines[c.row].chars().nth(c.col).is_none_or(|x| x == CELLA) => {}
            // Prima della prima cella non si scrive.
            _ if scrive && c.col == 0 => {
                self.t.go(at(c.row, 1), false);
                return false;
            }
            _ => return false,
        }
        true
    }
}
