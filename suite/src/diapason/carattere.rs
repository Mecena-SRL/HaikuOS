//! Il carattere di tutto il brano: quattro modi di rifinirlo, e quanto. È una fila di cinque effetti di sistema in
//! fondo all'uscita, sempre gli stessi: Semplice ne mostra il nome, Avanzata i valori veri.
use super::{plugin::Slot, Song};
use alloc::vec::Vec;

pub const CARATTERI: [(&str, &str); 4] = [
    ("Naturale", "Com'è, solo più pulito"), ("Caldo", "Bassi rotondi, voce vicina"), ("Aperto", "Più aria, più largo"), ("Forte", "Compatto, per la macchina"),
];
/// La fila, dal primo all'ultimo.
const FILA: [&str; 5] = ["equalizzatore", "compressore", "saturazione", "larghezza", "limitatore"];

/// Un valore: di quale effetto, quale, quanto vale a zero e quanto a cento.
type Valore = (usize, &'static str, f32, f32);
const fn v(i: usize, id: &'static str, a: f32, z: f32) -> Valore {
    (i, id, a, z)
}
/// Per ogni carattere i suoi valori; un effetto che non ne ha resta spento. La spinta del limitatore porta un brano
/// mixato come «Vento di mare» (−17 LUFS) vicino a −14, dove stanno gli altri brani; Forte un poco oltre.
const VALORI: [&[Valore]; 4] = [
    &[
        v(0, "0.acceso", 1.0, 1.0), v(0, "0.forma", 3.0, 3.0), v(0, "0.dove", 30.0, 30.0),
        v(0, "1.acceso", 1.0, 1.0), v(0, "1.dove", 320.0, 320.0), v(0, "1.quanto", 0.0, -2.5),
        v(0, "2.acceso", 1.0, 1.0), v(0, "2.forma", 2.0, 2.0), v(0, "2.dove", 9000.0, 9000.0), v(0, "2.quanto", 0.0, 2.5),
        v(1, "carattere", 0.0, 0.0), v(1, "soglia", -14.0, -22.0), v(1, "rapporto", 1.5, 1.5), v(1, "attacco", 30.0, 30.0), v(1, "ritorno", 180.0, 180.0), v(1, "recupera", 0.0, 1.5),
        v(4, "spinta", 0.0, 7.5), v(4, "tetto", -1.0, -1.0),
    ],
    &[
        v(0, "0.acceso", 1.0, 1.0), v(0, "0.forma", 1.0, 1.0), v(0, "0.dove", 130.0, 130.0), v(0, "0.quanto", 0.0, 4.0),
        v(0, "1.acceso", 1.0, 1.0), v(0, "1.dove", 2200.0, 2200.0), v(0, "1.quanto", 0.0, 1.5),
        v(0, "2.acceso", 1.0, 1.0), v(0, "2.forma", 2.0, 2.0), v(0, "2.dove", 7000.0, 7000.0), v(0, "2.quanto", 0.0, -4.0),
        v(1, "carattere", 2.0, 2.0), v(1, "soglia", -14.0, -24.0), v(1, "rapporto", 1.8, 1.8), v(1, "attacco", 25.0, 25.0), v(1, "ritorno", 200.0, 200.0), v(1, "recupera", 0.0, 2.0),
        v(2, "tipo", 0.0, 0.0), v(2, "spinta", 0.0, 9.0), v(2, "pende", 20.0, 20.0),
        v(4, "spinta", 0.0, 6.0), v(4, "tetto", -1.0, -1.0),
    ],
    &[
        v(0, "0.acceso", 1.0, 1.0), v(0, "0.forma", 1.0, 1.0), v(0, "0.dove", 90.0, 90.0), v(0, "0.quanto", 0.0, 1.0),
        v(0, "1.acceso", 1.0, 1.0), v(0, "1.dove", 380.0, 380.0), v(0, "1.quanto", 0.0, -3.0),
        v(0, "2.acceso", 1.0, 1.0), v(0, "2.forma", 2.0, 2.0), v(0, "2.dove", 8000.0, 8000.0), v(0, "2.quanto", 0.0, 5.0),
        v(1, "carattere", 0.0, 0.0), v(1, "soglia", -14.0, -20.0), v(1, "rapporto", 1.4, 1.4), v(1, "attacco", 35.0, 35.0), v(1, "recupera", 0.0, 1.0),
        v(3, "largo", 100.0, 150.0), v(3, "bassi", 120.0, 120.0),
        v(4, "spinta", 0.0, 6.5), v(4, "tetto", -1.0, -1.0),
    ],
    &[
        v(0, "0.acceso", 1.0, 1.0), v(0, "0.forma", 1.0, 1.0), v(0, "0.dove", 80.0, 80.0), v(0, "0.quanto", 0.0, 2.0),
        v(0, "1.acceso", 1.0, 1.0), v(0, "1.dove", 3200.0, 3200.0), v(0, "1.quanto", 0.0, 2.0),
        v(1, "carattere", 4.0, 4.0), v(1, "soglia", -14.0, -26.0), v(1, "rapporto", 2.5, 2.5), v(1, "attacco", 15.0, 15.0), v(1, "ritorno", 120.0, 120.0), v(1, "recupera", 0.0, 4.0),
        v(2, "tipo", 3.0, 3.0), v(2, "spinta", 0.0, 6.0),
        v(4, "spinta", 0.0, 10.5), v(4, "tetto", -1.0, -1.0),
    ],
];
/// Un valore a quella dose, a decimi: si scrive nel file e si rilegge uguale.
fn dose(a: f32, z: f32, quanto: u8) -> f32 {
    let x = (a + (z - a) * quanto as f32 / 100.0) * 10.0;
    (if x < 0.0 { x - 0.5 } else { x + 0.5 }) as i32 as f32 / 10.0
}
fn acceso(k: usize, i: usize) -> bool {
    VALORI[k].iter().any(|v| v.0 == i)
}

impl Song {
    /// Da dove comincia la fila nell'uscita, se c'è.
    pub fn fila(&self) -> Option<usize> {
        let v = &self.master.fxs;
        let da = v.len().checked_sub(FILA.len())?;
        v[da..].iter().zip(FILA).all(|(s, f)| s.id == f).then_some(da)
    }
    /// Quale carattere ha il brano, e quanto. Niente se in Avanzata qualcuno ne ha cambiato i valori.
    pub fn carattere(&self) -> Option<(usize, u8)> {
        let v = &self.master.fxs[self.fila()?..];
        (0..CARATTERI.len()).filter(|&k| v.iter().enumerate().all(|(i, s)| s.on == acceso(k, i))).find_map(|k| {
            let suoi: Vec<(f32, f32, f32)> = VALORI[k].iter().filter_map(|&(i, id, a, z)| Some((v[i].vals[v[i].index(id)?], a, z))).collect();
            (0..=100).find(|&q| suoi.iter().all(|&(x, a, z)| (x - dose(a, z, q)).abs() < 0.02)).map(|q| (k, q))
        })
    }
    /// Dà al brano un carattere, al posto di quello che aveva.
    pub fn dai_carattere(&mut self, k: usize, quanto: u8) {
        if let Some(da) = self.fila() {
            self.master.fxs.truncate(da);
        }
        let mut v: Vec<Slot> = FILA.iter().filter_map(|f| Slot::new(f)).collect();
        v.iter_mut().enumerate().for_each(|(i, s)| s.on = acceso(k, i));
        for &(i, id, a, z) in VALORI[k] {
            if let Some(p) = v[i].index(id) {
                v[i].set(p, dose(a, z, quanto.min(100)));
            }
        }
        self.master.fxs.extend(v);
    }
    /// Dove sta un effetto della fila nell'uscita: l'ultimo che c'è, acceso, o uno nuovo al suo posto.
    pub fn rifinisce(&mut self, id: &str) -> Option<usize> {
        let v = &mut self.master.fxs;
        if let Some(i) = v.iter().rposition(|s| s.id == id) {
            v[i].on = true;
            return Some(i);
        }
        let posto = |id: &str| FILA.iter().position(|f| *f == id).unwrap_or(1);
        let i = v.iter().position(|s| posto(&s.id) > posto(id)).unwrap_or(v.len());
        v.insert(i, Slot::new(id)?);
        Some(i)
    }
    /// Il brano senza gli effetti dell'uscita.
    pub fn grezzo(&self) -> Song {
        let mut s = self.clone();
        s.master.fxs.clear();
        s
    }
    /// Il brano com'era prima di dargli un carattere, da sentire accanto.
    pub fn senza_carattere(&self) -> Option<Song> {
        let da = self.fila()?;
        let mut s = self.clone();
        s.master.fxs.truncate(da);
        Some(s)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{render_with, vento, Bank};
    use super::*;

    /// Ogni carattere si riconosce, anche dopo averlo scritto e riletto, e suona come dice: caldo ha più bassi e meno
    /// acuti di aperto, forte è più forte, nessuno passa il tetto. L'uscita di chi scrive resta com'era.
    #[test]
    fn i_quattro_caratteri_suonano_come_dicono() {
        let mut s = vento::brano();
        s.esplicito();
        // Il primo ritornello.
        let bar = s.bar();
        s.tracks.iter_mut().for_each(|t| t.regions.retain(|r| r.at / bar == 12));
        let prima = s.master.fxs.clone();
        assert_eq!((s.carattere(), s.senza_carattere()), (None, None));
        let mut misure = Vec::new();
        for k in 0..4 {
            for q in [0, 37, 100] {
                s.dai_carattere(k, q);
                let di_nuovo = Song::from_text(&s.to_text()).unwrap();
                assert_eq!((s.carattere().map(|c| c.0), di_nuovo.carattere()), (Some(k), s.carattere()));
                assert!(q == 0 || s.carattere() == Some((k, q)), "{k} {q}");
                assert_eq!(s.master.fxs.len(), prima.len() + 5);
            }
            let p = render_with(&s, 44_100, &mut Bank::new());
            let x: Vec<f32> = p.data.iter().skip(12 * 4 * 2 * 28_000).take(44_100 * 8).map(|v| *v as f32 / 32768.0).collect();
            let (mut lento, mut bassi, mut acuti, mut tutto, mut punta) = ([0.0f32; 2], 0.0f64, 0.0f64, 0.0f64, 0.0f32);
            let mut ieri = [0.0f32; 2];
            for (i, &v) in x.iter().enumerate() {
                let c = i % 2;
                lento[c] += (v - lento[c]) * 0.02;
                bassi += (lento[c] * lento[c]) as f64;
                acuti += ((v - ieri[c]) * (v - ieri[c])) as f64;
                ieri[c] = v;
                tutto += (v * v) as f64;
                punta = punta.max(v.abs());
            }
            misure.push((bassi / tutto, acuti / tutto, tutto, punta));
        }
        let [n, c, a, f] = misure[..] else { panic!() };
        assert!(c.0 > a.0 && c.1 < a.1 && n.1 < a.1, "{misure:?}");
        assert!(f.2 > 1.5 * n.2 && misure.iter().all(|m| m.3 < 0.9), "{misure:?}");
        assert_eq!(s.senza_carattere().unwrap().master.fxs, prima);
        // Toccato in Avanzata non ha più un nome, ma cambiandolo non se ne aggiunge un altro.
        s.master.fxs.last_mut().unwrap().on = false;
        assert_eq!(s.carattere(), None);
        s.dai_carattere(1, 50);
        assert_eq!((s.carattere(), s.master.fxs.len()), (Some((1, 50)), prima.len() + 5));
    }
}
