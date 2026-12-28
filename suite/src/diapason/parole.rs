//! Il testo da cantare: una riga per frase, ogni frase al suo posto nel brano. Le parole si dividono il tempo a sillabe.
use super::{Song, MAX_BARS};
use alloc::{string::String, vec::Vec};

/// Una frase del testo, in tick del brano.
#[derive(Clone, PartialEq, Debug)]
pub struct Verso {
    pub at: u32,
    pub len: u32,
    pub testo: String,
}

/// Le vocali di fila fanno una sillaba: basta per sapere quale parola è più lunga.
fn sillabe(w: &str) -> u32 {
    let mut prima = false;
    let n = w.chars().filter(|c| {
        let ora = "aeiouyàèéìíòóùúAEIOUYÀÈÉÌÒÙ".contains(*c);
        !core::mem::replace(&mut prima, ora) && ora
    }).count();
    (n as u32).max(1)
}

impl Verso {
    pub fn end(&self) -> u32 {
        self.at + self.len
    }
    /// Le parole, da quando a quando si cantano. In fondo alla frase resta il respiro.
    pub fn parole(&self) -> Vec<(u32, u32, &str)> {
        let tutte = self.testo.split_whitespace().map(sillabe).sum::<u32>().max(1);
        let quando = |n: u32| self.at + (self.len as u64 * 4 / 5 * n as u64 / tutte as u64) as u32;
        let mut n = 0;
        self.testo.split_whitespace().map(|w| {
            let da = n;
            n += sillabe(w);
            (quando(da), quando(n), w)
        }).collect()
    }
}

impl Song {
    /// Mette `testo` dalla battuta di `da`: una riga per frase. Una strofa riempie la sua sezione, e una riga vuota (o il nome
    /// della parte fra quadre) passa a quella dopo. Prende il posto di ciò che copre; dice fin dove è arrivato.
    pub fn incolla_testo(&mut self, da: u32, testo: &str) -> u32 {
        let bar = self.bar();
        let da = da / bar * bar;
        let mut b = da / bar;
        let mut nuovi: Vec<Verso> = Vec::new();
        let righe: Vec<&str> = testo.lines().map(str::trim).take(1000).collect();
        for strofa in righe.split_inclusive(|r| r.is_empty() || r.starts_with('[')) {
            // La riga che chiude il gruppo dice dove comincia il prossimo.
            let (frasi, dopo) = match strofa.split_last() {
                Some((u, f)) if u.is_empty() || u.starts_with('[') => (f, Some(*u)),
                _ => (strofa, None),
            };
            let resta = self.markers.iter().find(|m| (m.at..m.at + m.len).contains(&b)).map_or(u32::MAX, |m| m.at + m.len - b);
            let n = frasi.len() as u32;
            let quante = [4, 2, 1].into_iter().find(|q| resta != u32::MAX && n * q <= resta).unwrap_or(2);
            for f in frasi {
                if b + quante > MAX_BARS {
                    break;
                }
                nuovi.push(Verso { at: b * bar, len: quante * bar, testo: f.chars().take(200).collect() });
                b += quante;
            }
            if let Some(u) = dopo {
                let nome = u.trim_matches(['[', ']', ' ', ':']).to_lowercase();
                let mut poi = self.markers.iter().filter(|m| m.at >= b);
                let trovata = poi.clone().find(|m| !nome.is_empty() && nome.starts_with(&m.name.to_lowercase())).or_else(|| poi.next().filter(|_| nome.is_empty() && n > 0));
                b = trovata.map_or(b, |m| m.at);
            }
        }
        let fine = nuovi.last().map_or(da, Verso::end);
        self.versi.retain(|v| v.end() <= da || v.at >= fine);
        self.versi.append(&mut nuovi);
        self.versi.sort_by_key(|v| v.at);
        fine
    }
    /// Scrive la frase che comincia in `at`, lunga `len` se è nuova; vuota, si toglie.
    pub fn scrivi_verso(&mut self, at: u32, len: u32, testo: &str) {
        let testo = testo.trim();
        match self.versi.iter().position(|v| v.at == at) {
            Some(i) if testo.is_empty() => _ = self.versi.remove(i),
            Some(i) => self.versi[i].testo = testo.into(),
            None if testo.is_empty() => {}
            None => {
                self.versi.push(Verso { at, len, testo: testo.into() });
                self.versi.sort_by_key(|v| v.at);
            }
        }
    }
    /// Sposta la frase `i`, senza salire sulle vicine.
    pub fn sposta_verso(&mut self, i: usize, at: u32) {
        let prima = i.checked_sub(1).and_then(|k| self.versi.get(k)).map_or(0, Verso::end);
        let dopo = self.versi.get(i + 1).map_or(MAX_BARS * self.bar(), |v| v.at);
        if let Some(v) = self.versi.get_mut(i) {
            v.at = at.min(dopo.saturating_sub(v.len)).max(prima);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::Marker;
    use super::*;

    #[test]
    fn una_riga_per_frase() {
        let mut s = Song::default();
        let b = s.bar();
        s.markers = [(0, 4, "Intro"), (4, 8, "Strofa"), (12, 8, "Ritornello"), (20, 4, "Finale")].map(|(at, len, n)| Marker { at, len, name: n.into() }).to_vec();
        // Quattro righe in otto battute sono due l'una, due sono quattro; il nome fra quadre porta a quella parte.
        let fine = s.incolla_testo(4 * b, "Porta via le barche\ne il sale\nresta la mia voce\nsul mare\n\nTorna\nda me\n\n[Finale]\nmare");
        assert_eq!(s.versi.iter().map(|v| (v.at / b, v.len / b)).collect::<Vec<_>>(), [(4, 2), (6, 2), (8, 2), (10, 2), (12, 4), (16, 4), (20, 4)]);
        assert_eq!(fine, 24 * b);
        // Le parole si dividono la frase a sillabe, e in fondo si respira.
        let p = s.versi[0].parole();
        assert_eq!(p.iter().map(|w| w.2).collect::<Vec<_>>(), ["Porta", "via", "le", "barche"]);
        assert!(p[0].0 == 4 * b && p[2].1 - p[2].0 < p[0].1 - p[0].0 && p[3].1 < 6 * b);
        assert_eq!(Song::from_text(&s.to_text()).unwrap(), s, "il testo si salva");
        // Si sposta fino alla vicina, si riscrive, si toglie; incollare di nuovo prende il posto di ciò che copre.
        s.sposta_verso(1, 0);
        assert_eq!(s.versi[1].at, 6 * b);
        s.scrivi_verso(20 * b, 0, " ");
        assert_eq!(s.versi.len(), 6);
        s.incolla_testo(0, "[Ritornello]\nuna\ndue\ntre");
        assert_eq!(s.versi.iter().map(|v| (v.at / b, v.len / b)).collect::<Vec<_>>(), [(12, 2), (14, 2), (16, 2)]);
        // Una sezione si porta dietro le sue parole.
        s.move_marker(2, 30);
        assert_eq!(s.versi[0].at, 30 * b);
    }
}
