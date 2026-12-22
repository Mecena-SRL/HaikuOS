//! Accanto al codice (bibbia, «Il linguaggio delle app»): le parti lunghe si piegano, e una barra segna ciò che è
//! cambiato da quando il documento è stato aperto o sigillato. Di un programma si scelgono le righe dove fermarsi: lo
//! esegue il sistema, che poi dice dov'è (`FERMO`).
use super::*;
use crate::diff::{diff, Pezzo};

/// Oltre tante righe in mezzo a due cambiamenti non si cerca il meglio (il heap dell'app è di 1 MB).
const TANTE: usize = 4000;

/// Quanto è rientrata una riga; `None` se è vuota.
fn rientro(l: &str) -> Option<usize> {
    let t = l.trim_start();
    (!t.is_empty()).then(|| l[..l.len() - t.len()].chars().map(|c| if c == '\t' { 4 } else { 1 }).sum())
}

/// Solo parentesi che si chiudono: l'ultima riga di una parte.
fn chiude(l: &str) -> bool {
    l.trim_start().starts_with(['}', ')', ']']) && l.trim().chars().all(|c| "})];,".contains(c))
}

fn righe(s: &str) -> impl Iterator<Item = &str> {
    s.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l))
}

impl<S: Side> Testo<S> {
    // ---- le parti che si piegano

    /// Il testo ha parti: il codice, le configurazioni, i titoli.
    pub fn ha_parti(&self) -> bool {
        self.lang != Lang::Plain
    }

    /// Le righe della parte che comincia in `r`, senza contare la prima: quelle più rientrate e la parentesi che
    /// chiude, o tutto fino al prossimo titolo. `None` se sono meno di due.
    pub fn parte(&self, r: usize) -> Option<usize> {
        let (mut ultima, l) = (r, self.lines.get(r)?);
        if self.lang == Lang::Markdown {
            let liv = syntax::voce(self.lang, l)?.0;
            for (j, l) in self.lines.iter().enumerate().skip(r + 1) {
                match syntax::voce(self.lang, l) {
                    Some((g, _)) if g <= liv => break,
                    _ if !l.trim().is_empty() => ultima = j,
                    _ => {}
                }
            }
        } else {
            let mio = rientro(l).filter(|_| self.ha_parti())?;
            for (j, l) in self.lines.iter().enumerate().skip(r + 1) {
                match rientro(l) {
                    Some(i) if i > mio => ultima = j,
                    Some(i) => {
                        if i == mio && ultima > r && chiude(l) {
                            ultima = j;
                        }
                        break;
                    }
                    None => {}
                }
            }
        }
        (ultima > r + 1).then_some(ultima - r)
    }

    /// Come `parte`, ma si ferma appena lo sa: lo chiede ogni riga che si vede.
    fn comincia(&self, r: usize) -> bool {
        if self.lang == Lang::Markdown {
            return self.parte(r).is_some();
        }
        let Some(mio) = rientro(&self.lines[r]).filter(|_| self.ha_parti()) else { return false };
        let mut v = self.lines[r + 1..].iter().filter_map(|l| rientro(l).map(|i| (i, l)));
        v.next().is_some_and(|p| p.0 > mio) && v.next().is_some_and(|p| p.0 > mio || p.0 == mio && chiude(p.1))
    }

    /// La riga `r` è dentro una parte piegata: la più esterna.
    fn dentro(&self, r: usize) -> Option<(usize, usize)> {
        self.pieghe.iter().copied().find(|p| p.0 < r && r <= p.0 + p.1)
    }

    /// La prima riga che si vede da `r` in giù, che può essere oltre la fine, e in su.
    pub(crate) fn giu(&self, mut r: usize) -> usize {
        while let Some(p) = self.dentro(r) {
            r = p.0 + p.1 + 1;
        }
        r
    }

    pub(crate) fn su(&self, mut r: usize) -> usize {
        while let Some(p) = self.dentro(r) {
            r = p.0;
        }
        r
    }

    /// `p`, o se è in una parte piegata il primo posto che si vede andando avanti o indietro.
    pub(crate) fn in_vista(&self, p: Pos, avanti: bool) -> Pos {
        if self.dentro(p.row).is_none() {
            return p;
        }
        let (g, s) = (self.giu(p.row), self.su(p.row));
        if avanti && g < self.lines.len() { at(g, 0) } else { at(s, self.len(s)) }
    }

    /// Si apre quel che nasconde la riga `r`.
    pub(crate) fn mostra(&mut self, r: usize) {
        self.pieghe.retain(|p| !(p.0 < r && r <= p.0 + p.1));
    }

    /// Le righe da `a` a `b` sono diventate `n`: le pieghe più giù si spostano, quelle toccate si aprono.
    pub(crate) fn sposta_pieghe(&mut self, a: Pos, b: Pos, n: usize) {
        let via = b.row - a.row + 1;
        self.pieghe.retain_mut(|p| {
            if b.row < p.0 || b.row == p.0 && (b.col == 0 || a.row < p.0 || via == n) {
                p.0 = p.0 + n - via;
                return true;
            }
            a.row > p.0 + p.1
        });
    }

    /// Piega o riapre la parte che comincia in `r`.
    pub fn piega(&mut self, r: usize) -> bool {
        if let Some(i) = self.pieghe.iter().position(|p| p.0 == r) {
            self.pieghe.remove(i);
            return true;
        }
        let Some(n) = self.parte(r) else { return false };
        self.pieghe.push((r, n));
        self.pieghe.sort_unstable();
        if self.dentro(self.cur.row).is_some() {
            self.go(self.in_vista(self.cur, false), false);
        }
        self.clamp_top();
        true
    }

    /// Dove comincia la parte più interna intorno al cursore.
    pub(crate) fn parte_qui(&self) -> Option<usize> {
        let c = self.cur.row;
        (c.saturating_sub(TANTE)..=c).rev().find(|&r| self.parte(r).is_some_and(|n| r + n >= c))
    }

    /// Ctrl+Maiusc+P.
    pub(crate) fn piega_qui(&mut self) {
        if let Some(r) = self.parte_qui() {
            self.piega(r);
        }
    }

    /// Tutte le parti, o di nuovo tutto aperto. Se una le contiene tutte si piegano quelle dentro di lei.
    pub(crate) fn piega_tutto(&mut self) {
        if !core::mem::take(&mut self.pieghe).is_empty() {
            return;
        }
        let mut da = 0;
        while da < self.lines.len() {
            let (mut v, mut r) = (Vec::new(), da);
            while r < self.lines.len() {
                let n = self.parte(r);
                v.extend(n.map(|n| (r, n)));
                r += n.unwrap_or(0) + 1;
            }
            let sola = v.len() == 1;
            if !v.is_empty() {
                da = v[0].0 + 1;
                self.pieghe = v;
            }
            if !sola {
                break;
            }
        }
        self.go(self.in_vista(self.cur, false), false);
        self.top = (self.su(self.top.0.min(self.lines.len() - 1)), 0);
    }

    // ---- il programma

    /// Mette o toglie il punto di sosta della riga `r`.
    pub fn sosta(&mut self, r: usize) {
        match self.soste.iter().position(|&s| s == r) {
            Some(i) => _ = self.soste.remove(i),
            None => self.soste.push(r),
        }
    }

    /// Come `sposta_pieghe`; e il programma che si è fermato non è più questo.
    pub(crate) fn sposta_soste(&mut self, a: Pos, b: Pos, n: usize) {
        self.fermo = None;
        self.soste.retain_mut(|r| {
            let dopo = *r > b.row || *r == b.row && (b.row > a.row || b.col == 0);
            let resta = dopo || *r <= a.row;
            if dopo {
                *r = *r + n + a.row - b.row - 1;
            }
            resta
        });
    }

    /// Un messaggio `SYS_CODICE`.
    pub(crate) fn codice(&mut self, k: u32) {
        let r = ((k & (SIGILLATO - 1)) as usize).checked_sub(1).map(|r| r.min(self.lines.len() - 1));
        if k & ERRORE == SIGILLATO {
            return self.segna(self.text());
        }
        self.fermo = r.map(|r| (r, k & ERRORE == ERRORE));
        if let Some(r) = r {
            self.go(at(r, self.lines[r].chars().take_while(|c| c.is_whitespace()).count()), false);
            self.segui();
        }
    }

    /// `follow`, ma dove il programma è fermo si vede anche che cosa viene dopo.
    pub(crate) fn segui(&mut self) {
        let c = self.cur;
        if self.fermo.is_some_and(|f| f.0 == c.row) {
            let giu = self.giu((c.row + (self.rows() / 3).min(3)).min(self.lines.len() - 1)).min(self.lines.len() - 1);
            self.cur = at(self.su(giu), 0);
            self.follow();
            self.cur = c;
        }
        self.follow();
    }

    // ---- ciò che è cambiato

    /// Da qui si contano i cambiamenti. Un documento che era vuoto non ne ha: è tutto nuovo.
    pub fn segna(&mut self, era: String) {
        self.base = Some(era).filter(|b| !b.trim().is_empty());
        self.cambi.0 = u32::MAX;
    }

    /// I pezzi cambiati, `[da, a, da, a]`: righe di com'era e di com'è.
    pub fn cambi(&mut self) -> &[Pezzo] {
        if self.cambi.0 != self.ver {
            let (b, l) = (self.base.as_deref().unwrap_or(""), &self.lines);
            let n = righe(b).count();
            let pre = righe(b).zip(l).take_while(|p| p.0 == p.1).count();
            let post = b.rsplit('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).zip(l.iter().rev()).take(n.min(l.len()) - pre).take_while(|p| p.0 == p.1).count();
            let (na, nb) = (n - pre - post, l.len() - pre - post);
            let v = if self.base.is_none() || na + nb == 0 {
                Vec::new()
            } else if na.max(nb) > TANTE {
                alloc::vec![[pre, pre + na, pre, pre + nb]]
            } else {
                let a: Vec<&str> = righe(b).skip(pre).take(na).collect();
                let c: Vec<&str> = l[pre..pre + nb].iter().map(|l| l.as_str()).collect();
                diff(&a, &c).into_iter().map(|p| p.map(|x| x + pre)).collect()
            };
            self.cambi = (self.ver, v);
        }
        &self.cambi.1
    }

    /// Il pezzo cambiato dove sta il cursore.
    pub fn cambio_qui(&mut self) -> Option<Pezzo> {
        let (r, n) = (self.cur.row, self.lines.len());
        self.cambi().iter().copied().find(|p| r >= p[2].min(n - 1) && r < p[3].max(p[2] + 1))
    }

    /// Quelle righe tornano com'erano: un passo da annullare.
    pub(crate) fn com_era(&mut self) -> bool {
        let Some([a0, a1, b0, b1]) = self.cambio_qui() else { return false };
        let mut s = righe(self.base.as_deref().unwrap_or("")).skip(a0).take(a1 - a0).collect::<Vec<_>>().join("\n");
        let (n, fine) = (self.lines.len(), self.end());
        let (a, b) = match (a0 < a1, b0 < b1) {
            (true, true) => (at(b0, 0), at(b1 - 1, self.len(b1 - 1))),
            (_, true) if b1 == n && b0 > 0 => (at(b0 - 1, self.len(b0 - 1)), fine),
            (_, true) => (at(b0, 0), if b1 < n { at(b1, 0) } else { fine }),
            _ if b0 < n => {
                s.push('\n');
                (at(b0, 0), at(b0, 0))
            }
            _ => {
                s.insert(0, '\n');
                (fine, fine)
            }
        };
        self.edit(a, b, &s, false);
        self.cur = at(b0.min(self.lines.len() - 1), 0);
        true
    }

    // ---- il margine

    /// Un clic nel margine della riga `r`, o sulla capsula di una parte piegata.
    pub(crate) fn margine(&mut self, r: usize, x: i32, y: i32) -> bool {
        let g = self.sx() + self.gutter();
        let sotto = |q: &[i32; 4]| x >= q[0] && y >= q[1] && x < q[0] + q[2] && y < q[1] + q[3];
        match self.capsule.iter().find(|c| sotto(&c.0)) {
            Some(&(_, r)) => self.piega(r),
            None if self.numbers && x >= g - self.m.adv64 * 3 / 128 => self.comincia(r) && x < g + self.m.adv64 / 128 && self.piega(r),
            // Sul numero: il programma si ferma lì.
            None if self.js && x < g => {
                self.sosta(r);
                true
            }
            None => false,
        }
    }

    /// Accanto a un pezzo della riga `r`, alto da `y`: la barra del cambiamento, il segno per piegare (nel primo
    /// pezzo) e la capsula con le righe nascoste (dopo l'ultimo, che finisce a `fine`).
    pub(crate) fn paint_margine(&mut self, o: &mut Vec<u8>, r: usize, y: i32, primo: bool, fine: Option<i32>) {
        let (m, g, sx, n) = (self.m, self.gutter(), self.sx(), self.lines.len());
        let x = sx + g - (1 + self.ha_parti() as i32) * m.adv64 / 64 + 3;
        let nascoste = self.pieghe.iter().find(|p| p.0 == r).map_or(0, |p| p.1);
        // Una parte piegata dice anche dei cambiamenti che nasconde.
        if let Some(p) = self.cambi().iter().find(|p| g > 0 && r < p[3].max(p[2] + 1) && r + nascoste >= p[2].min(n - 1)) {
            if p[2] < p[3] {
                draw::rect(o, [x, y, 3, m.lh], 0, draw::VERDE);
            } else if primo {
                // Qui sopra (o in fondo) c'era qualcosa.
                draw::rect(o, [x, if p[2] == n { y + m.lh - 2 } else { y - 1 }, 8, 3], 1, draw::RED);
            }
        }
        let segno = primo && g > 0 && (nascoste > 0 || self.comincia(r));
        let capsula = fine.filter(|_| nascoste > 0).map(|x| {
            let w = m.fs * 9 / 2 + nascoste.ilog10() as i32 * m.fs * 5 / 8;
            [(x + m.adv64 / 64).min(m.w - w - 8), y + 1, w, m.lh - 2]
        });
        if segno || capsula.is_some() {
            draw::parte(o, [sx, y, if segno { g } else { 0 }, m.lh], capsula, nascoste);
        }
        self.capsule.extend(capsula.map(|c| (c, r)));
    }
}
