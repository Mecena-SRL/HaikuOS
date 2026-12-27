//! Il brano che esce dal programma: una sua parte, uno dei suoi mix, in un file. I byte escono man mano che il
//! motore suona (`Uscita::passo`): in memoria non c'è mai il brano intero.
use super::{deck::BLOCK, sound::Engine, Bank, Song, Track};
use alloc::vec::Vec;
use prisma::audio::{mp3::{id3, Mp3Encoder}, wav};
use prisma::Result;

/// Fotogrammi al secondo di ciò che si consegna.
pub const HZ: u32 = 48_000;
/// Dopo l'ultima nota: quanto si aspetta che sala ed eco si spengano, e in quanto si spengono del tutto.
const CODA: u32 = 3;
const SFUMA: u64 = HZ as u64;
/// Il bitrate della canzone leggera: il più alto che un MP3 può avere.
const KBPS: u16 = 320;

/// Che cosa si sente nel file.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mix {
    Intero,
    SenzaVoce,
    SoloVoce,
    /// Una traccia da sola, senza gli effetti dell'uscita: chi la riceve ci fa il suo mix.
    Traccia(usize),
    /// Ritmo, strumenti o voci: le tre parti che chi monta un film alza e abbassa.
    Film(u8),
}

impl Track {
    pub fn canta(&self) -> bool {
        self.patch().cat == 8
    }
    /// La parte che le tocca in `Mix::Film`.
    pub fn parte(&self) -> u8 {
        if self.canta() { 2 } else { !matches!(self.patch().cat, 4 | 7) as u8 }
    }
}

impl Mix {
    fn tiene(self, i: usize, t: &Track) -> bool {
        !t.mute
            && match self {
                Mix::Intero => true,
                Mix::SenzaVoce => !t.canta(),
                Mix::SoloVoce => t.canta(),
                Mix::Traccia(k) => k == i,
                Mix::Film(g) => g == t.parte(),
            }
    }
}

impl Song {
    /// Il brano ha qualcosa da dare a questo mix.
    pub fn ha(&self, m: Mix) -> bool {
        self.tracks.iter().enumerate().any(|(i, t)| !t.regions.is_empty() && m.tiene(i, t))
    }
    /// I mix da consegnare quando si chiedono le tracce, o le parti per il film.
    pub fn mix_di(&self, v: impl Iterator<Item = Mix>) -> Vec<Mix> {
        v.filter(|&m| self.ha(m)).collect()
    }
    /// Il brano come lo sente chi riceve il mix. Il solo serve a chi lavora: qui non conta.
    fn mix(&self, m: Mix) -> Song {
        let mut s = Song { cycle_on: false, click: false, ..self.clone() };
        for (i, t) in s.tracks.iter_mut().enumerate() {
            (t.mute, t.solo) = (!m.tiene(i, t), false);
        }
        if let Mix::Traccia(_) = m {
            s.master.vol = 80;
            s.master.fxs.iter_mut().for_each(|f| f.on = false);
        }
        s
    }
}

/// L'etichetta di un brano: titolo, autore e copertina, un'immagine col suo tipo.
#[derive(Clone, Default)]
pub struct Etichetta {
    pub titolo: alloc::string::String,
    pub autore: alloc::string::String,
    pub copertina: Vec<u8>,
}

/// Un file che si sta scrivendo.
pub struct Uscita {
    motore: Engine,
    /// Il ritardo degli effetti, da togliere all'inizio.
    salta: usize,
    fatti: u64,
    tutti: u64,
    /// Chi scrive l'MP3; se no è un WAV a 24 bit.
    mp3: Option<Mp3Encoder>,
    testa: Vec<u8>,
    lungo: u64,
    q: Vec<f32>,
}

impl Uscita {
    /// Il brano da `da` ad `a` (in tick), più la coda.
    pub fn new(song: &Song, m: Mix, (da, a): (u32, u32), mp3: Option<&Etichetta>, bank: &mut Bank) -> Result<Uscita> {
        let mut motore = Engine::with(&song.mix(m), HZ, None, bank);
        motore.seek(da);
        let tutti = lungo(song, (da, a));
        let mut enc = mp3.map(|_| Mp3Encoder::new(HZ, KBPS, tutti)).transpose()?;
        let (testa, suono) = match (&mut enc, mp3) {
            (Some(e), Some(t)) => {
                let png = t.copertina.starts_with(b"\x89PNG");
                let c = (!t.copertina.is_empty()).then_some((if png { "image/png" } else { "image/jpeg" }, &t.copertina[..]));
                let (mut v, n) = (id3(&t.titolo, &t.autore, c), e.len());
                let h = e.head();
                let n = n - h.len() as u64;
                v.extend(h);
                (v, n)
            }
            _ => (wav::head(HZ, 2, 24, (tutti * 6) as u32).to_vec(), tutti * 6),
        };
        let lungo = testa.len() as u64 + suono;
        Ok(Uscita { salta: motore.ritardo(), motore, fatti: 0, tutti, mp3: enc, testa, lungo, q: Vec::new() })
    }

    /// Quanti byte avrà il file.
    pub fn lungo(&self) -> u64 {
        self.lungo
    }
    /// Quanto è fatto, da 0 a 1.
    pub fn fatto(&self) -> f32 {
        self.fatti as f32 / self.tutti.max(1) as f32
    }

    /// Suona altri `n` fotogrammi e mette in fondo a `out` i byte che ne vengono. Falso quando è finito.
    pub fn passo(&mut self, n: usize, out: &mut Vec<u8>) -> bool {
        out.append(&mut self.testa);
        // Il ritardo si toglie a parte: così i pezzetti del mixer cominciano per tutti nello stesso punto del brano, e
        // le tracce sommate fanno il brano.
        self.q.resize(core::mem::take(&mut self.salta) * 2, 0.0);
        self.motore.render_f32(&mut self.q);
        self.q.resize(n.next_multiple_of(BLOCK) * 2, 0.0);
        self.motore.render_f32(&mut self.q);
        let (q, n) = (&mut self.q[..], n.next_multiple_of(BLOCK));
        let n = (n as u64).min(self.tutti - self.fatti) as usize;
        for (i, f) in q.chunks_exact_mut(2).take(n).enumerate() {
            let resta = self.tutti - self.fatti - i as u64;
            let g = if resta < SFUMA { resta as f32 / SFUMA as f32 } else { 1.0 };
            f.iter_mut().for_each(|x| *x = (*x * g).clamp(-1.0, 1.0));
        }
        match &mut self.mp3 {
            Some(e) => e.push(&q[..2 * n], out),
            None => out.extend(q[..2 * n].iter().flat_map(|x| {
                let b = ((x * 8_388_607.0) as i32).to_le_bytes();
                [b[0], b[1], b[2]]
            })),
        }
        self.fatti += n as u64;
        if self.fatti < self.tutti {
            return true;
        }
        self.mp3.take().into_iter().for_each(|e| e.finish(out));
        false
    }
}

/// I fotogrammi di una parte del brano, coda compresa.
fn lungo(s: &Song, (da, a): (u32, u32)) -> u64 {
    (s.ms(a.max(da)) - s.ms(da)) * HZ as u64 / 1000 + (CODA * HZ) as u64
}

/// Quanti byte farà un file, senza cominciarlo.
pub fn byte(s: &Song, parte: (u32, u32), mp3: bool) -> u64 {
    let n = lungo(s, parte);
    if mp3 { n * KBPS as u64 / 8 * 1000 / HZ as u64 } else { n * 6 + 44 }
}

#[cfg(test)]
mod tests {
    use super::super::vento;
    use super::*;
    use alloc::vec;

    fn tutto(s: &Song, m: Mix, parte: (u32, u32), mp3: Option<&Etichetta>) -> Vec<u8> {
        let mut u = Uscita::new(s, m, parte, mp3, &mut Bank::new()).unwrap();
        let (n, mut o) = (u.lungo(), vec![]);
        while u.passo(12_000, &mut o) {}
        assert_eq!((o.len() as u64, u.fatto()), (n, 1.0));
        o
    }

    #[test]
    fn i_file_sono_il_brano() {
        let mut s = vento::brano();
        s.esplicito();
        assert!(!s.ha(Mix::SoloVoce));
        s.tracks[4].patch = super::super::sound::patch("Coro aah");
        // Quattro battute del ritornello, con un coro e un solo dimenticato acceso.
        let parte = (s.markers[2].at * s.bar(), (s.markers[2].at + 4) * s.bar());
        s.tracks[0].solo = true;
        let pcm = |b: &[u8]| -> Vec<f32> { prisma::audio::decode(b).unwrap().data.iter().map(|&x| x as f32 / 32768.0).collect() };
        let forza = |v: &[f32]| v.iter().map(|x| x * x).sum::<f32>();
        let lontani = |a: &[f32], b: &[f32]| {
            assert_eq!(a.len(), b.len());
            a.iter().zip(b).map(|(a, b)| (a - b) * (a - b)).sum::<f32>() / forza(a)
        };
        let intero = pcm(&tutto(&s, Mix::Intero, parte, None));
        assert_eq!(intero.len() as u64, 2 * lungo(&s, parte));
        assert_eq!(byte(&s, parte, false), intero.len() as u64 * 3 + 44);
        // La canzone leggera è la stessa, con la sua etichetta.
        let e = Etichetta { titolo: "Vento di mare".into(), autore: "Giada".into(), copertina: vec![] };
        let leggera = tutto(&s, Mix::Intero, parte, Some(&e));
        assert!(lontani(&intero, &pcm(&leggera)) < 0.003);
        assert_eq!(prisma::audio::mp3::tags(&leggera).artist, "Giada");
        assert!(byte(&s, parte, true).abs_diff(leggera.len() as u64) < 3000);
        // Ha una voce: senza, cambia; le tracce sommate fanno il brano senza gli effetti dell'uscita, se il tetto che
        // c'è sempre in fondo non ha niente da fermare.
        assert!(s.ha(Mix::SoloVoce) && lontani(&intero, &pcm(&tutto(&s, Mix::SenzaVoce, parte, None))) > 0.001);
        let mut nuda = s.clone();
        nuda.master.vol = 80;
        nuda.tracks.iter_mut().for_each(|t| t.vol -= 25);
        nuda.master.fxs.iter_mut().for_each(|f| f.on = false);
        let nudo = pcm(&tutto(&nuda, Mix::Intero, parte, None));
        let mut somma = vec![0.0; nudo.len()];
        for i in 0..s.tracks.len() {
            somma.iter_mut().zip(pcm(&tutto(&nuda, Mix::Traccia(i), parte, None))).for_each(|(a, b)| *a += b);
        }
        assert!(lontani(&nudo, &somma) < 1e-5);
        // Alla fine è silenzio.
        assert!(intero[intero.len() - 20..].iter().all(|x| x.abs() < 0.001));
    }
}
