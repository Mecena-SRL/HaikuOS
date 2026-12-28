//! Le note a piè di pagina (il loro posto in fondo alle pagine) e il sommario, che si fa da sé dai titoli.
use super::*;

/// Il paragrafo che è il sommario.
pub const SOMMARIO: &str = "\u{F101}";

impl Carta {
    pub(crate) fn corpo_nota(&self) -> i32 {
        (self.body() * 13 / 16).max(6)
    }

    /// Il numero che si legge della nota `n` (nell'ordine del testo).
    pub(crate) fn richiamo(&self, n: usize) -> usize {
        self.ordine.iter().position(|&x| x == n).map_or(1, |i| i + 1)
    }

    pub(crate) fn conta_note(&mut self) {
        self.ordine = self.t.lines.iter().flat_map(|l| l.chars().filter_map(rich::nota_piede)).collect();
    }

    /// La nota `n` a capo nella larghezza del testo.
    fn righe_nota(&self, n: usize, w: i32) -> Vec<String> {
        let size = self.corpo_nota();
        let largo = |s: &str| s.chars().map(|c| if self.t.m.cells { self.t.m.adv64 } else { self.cw(c, size, false, 0) }).sum::<i32>() / 64;
        let mut v = alloc::vec![format!("{}. ", self.richiamo(n))];
        for p in self.t.side.piedini.get(n).map_or("", |s| s).split_inclusive(' ') {
            let ultima = v.last_mut().map(|s| (largo(s) + largo(p.trim_end()), s));
            match ultima {
                Some((tot, s)) if tot <= w || s.trim().is_empty() => s.push_str(p),
                _ => v.push(p.into()),
            }
        }
        v
    }

    /// Le note richiamate nelle lettere `a..b` della riga `r`, e quanto sono alte.
    pub(crate) fn note_di(&self, r: usize, a: usize, b: usize, w: i32) -> (Vec<(usize, Vec<String>)>, i32) {
        let v: Vec<(usize, Vec<String>)> = self.t.lines[r].chars().skip(a).take(b - a).filter_map(rich::nota_piede).map(|n| (n, self.righe_nota(n, w))).collect();
        let h = v.iter().map(|x| x.1.len() as i32).sum::<i32>() * (self.corpo_nota() * 7 / 5);
        (v, h)
    }

    /// Le righe dei titoli, quelle del sommario.
    pub(crate) fn titoli(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.t.lines.len()).filter(|&r| self.t.side.tags[r] & HEAD != 0 && !self.t.lines[r].trim().is_empty())
    }

    /// La voce del sommario per il titolo della riga `h`: livello, parole, pagina.
    pub(crate) fn voce(&self, h: usize) -> (u8, String, usize) {
        let testo = self.t.lines[h].chars().filter(|&c| !matches!(c, '\u{F000}'..='\u{F2FF}')).collect();
        let pagina = self.lay.get(self.vis_of(at(h, 0))).map_or(1, |v| v.page as usize + 1);
        (self.t.side.tags[h] & HEAD, testo, pagina)
    }

    /// Il sommario com'è adesso, per chi esporta: (livello, parole, pagina).
    pub fn sommario(&self) -> Vec<(u8, String, usize)> {
        self.titoli().map(|h| self.voce(h)).collect()
    }
}
