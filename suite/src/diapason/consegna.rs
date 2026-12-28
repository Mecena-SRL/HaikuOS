//! Il brano che esce dal programma: una sua parte, uno dei suoi mix, in un file. I byte escono man mano che il
//! motore suona (`Uscita::passo`): in memoria non c'è mai il brano intero.
use super::{deck::BLOCK, sound::Engine, Bank, Kind, Song, Track};
use alloc::vec::Vec;
use prisma::audio::{mp3::{id3, Mp3Encoder}, wav};
use prisma::Result;

/// Come si scrive un file.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Come {
    /// Una canzone leggera, se no un WAV a `bit` bit.
    pub mp3: bool,
    pub bit: u16,
    /// Fotogrammi al secondo.
    pub hz: u32,
    /// Dopo l'ultima nota: quanti secondi si aspetta che sala ed eco si spengano. L'ultimo si spegne del tutto.
    pub coda: u32,
}

impl Come {
    pub const LEGGERA: Come = Come { mp3: true, ..Come::PIENA };
    pub const PIENA: Come = Come { mp3: false, bit: 24, hz: 48_000, coda: 3 };

    /// I fotogrammi di una parte del brano, coda compresa.
    fn lungo(self, s: &Song, (da, a): (u32, u32)) -> u64 {
        (s.ms(a.max(da)) - s.ms(da)) * self.hz as u64 / 1000 + (self.coda * self.hz) as u64
    }
    fn uno(self) -> u64 {
        self.bit as u64 / 4
    }
    /// Quanti byte farà un file, senza cominciarlo.
    pub fn byte(self, s: &Song, parte: (u32, u32)) -> u64 {
        let n = self.lungo(s, parte);
        if self.mp3 { n * KBPS as u64 / 8 * 1000 / self.hz as u64 } else { n * self.uno() + 44 }
    }
}
impl Default for Come {
    fn default() -> Come {
        Come::PIENA
    }
}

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
    /// Le note di tutti gli strumenti, senza suono: un file MIDI, per continuare il brano in un altro programma.
    Note,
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
                Mix::Note => matches!(t.kind, Kind::Inst | Kind::Drummer),
                Mix::Film(g) => g == t.parte(),
            }
    }
}

impl Song {
    /// Fra `da` e `a` (in tick) il brano ha qualcosa da dare a questo mix.
    pub fn ha(&self, m: Mix, (da, a): (u32, u32)) -> bool {
        self.tracks.iter().enumerate().any(|(i, t)| m.tiene(i, t) && t.regions.iter().any(|r| r.at < a && r.end() > da))
    }
    /// Il brano come lo sente chi riceve il mix. Il solo serve a chi lavora: qui non conta.
    fn mix(&self, m: Mix, a: u32) -> Song {
        let mut s = Song { cycle_on: false, click: false, ..self.clone() };
        for (i, t) in s.tracks.iter_mut().enumerate() {
            (t.mute, t.solo) = (!m.tiene(i, t), false);
            // Dopo la parte resta solo la coda degli effetti, non ciò che viene dopo nel brano.
            t.regions.retain(|r| r.at < a);
            t.regions.iter_mut().for_each(|r| r.len = r.len.min(a - r.at));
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
    come: Come,
    /// In quanti fotogrammi si spegne la fine.
    sfuma: u64,
    /// Chi scrive l'MP3; se no è un WAV.
    mp3: Option<Mp3Encoder>,
    /// Il caso che a 16 bit copre lo scalino dell'arrotondamento.
    caso: u32,
    testa: Vec<u8>,
    lungo: u64,
    q: Vec<f32>,
}

impl Uscita {
    /// Il brano da `parte.0` a `parte.1` (in tick), più la coda; l'etichetta va nella canzone leggera.
    pub fn new(song: &Song, m: Mix, parte: (u32, u32), come: Come, t: &Etichetta, bank: &mut Bank) -> Result<Uscita> {
        // Le note escono tutte insieme, e non suona niente.
        let note = m == Mix::Note;
        let come = Come { mp3: come.mp3 && !note, ..come };
        let mut motore = Engine::with(&if note { Song::default() } else { song.mix(m, parte.1) }, come.hz, None, bank);
        motore.seek(parte.0);
        let tutti = if note { 0 } else { come.lungo(song, parte) };
        let mut enc = come.mp3.then(|| Mp3Encoder::new(come.hz, KBPS, tutti)).transpose()?;
        let (testa, suono) = match &mut enc {
            Some(e) => {
                let png = t.copertina.starts_with(b"\x89PNG");
                let c = (!t.copertina.is_empty()).then_some((if png { "image/png" } else { "image/jpeg" }, &t.copertina[..]));
                let (mut v, n) = (id3(&t.titolo, &t.autore, c), e.len());
                let h = e.head();
                let n = n - h.len() as u64;
                v.extend(h);
                (v, n)
            }
            None if note => (song.midi(parte), 0),
            None => (wav::head(come.hz, 2, come.bit, (tutti * come.uno()) as u32).to_vec(), tutti * come.uno()),
        };
        let lungo = testa.len() as u64 + suono;
        let sfuma = come.hz as u64 / if come.coda > 0 { 1 } else { 100 };
        Ok(Uscita { salta: motore.ritardo(), motore, come, sfuma, caso: 1, fatti: 0, tutti, mp3: enc, testa, lungo, q: Vec::new() })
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
            let g = if resta < self.sfuma { resta as f32 / self.sfuma as f32 } else { 1.0 };
            f.iter_mut().for_each(|x| *x = (*x * g).clamp(-1.0, 1.0));
        }
        match &mut self.mp3 {
            Some(e) => e.push(&q[..2 * n], out),
            None if self.come.bit == 16 => out.extend(q[..2 * n].iter().flat_map(|x| {
                let mut dado = || {
                    self.caso = self.caso.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    (self.caso >> 8) as f32 / (1 << 24) as f32
                };
                let y = x * 32_767.0 + dado() - dado();
                ((y + if y < 0.0 { -0.5 } else { 0.5 }) as i16).to_le_bytes()
            })),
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

#[cfg(test)]
mod tests {
    use super::super::vento;
    use super::*;
    use alloc::vec;

    fn tutto(s: &Song, m: Mix, parte: (u32, u32), come: Come, e: &Etichetta) -> Vec<u8> {
        let mut u = Uscita::new(s, m, parte, come, e, &mut Bank::new()).unwrap();
        let (n, mut o) = (u.lungo(), vec![]);
        while u.passo(12_000, &mut o) {}
        assert_eq!((o.len() as u64, u.fatto()), (n, 1.0));
        o
    }

    fn tutto_note(s: &Song, parte: (u32, u32), e: &Etichetta) -> Vec<u8> {
        let (mut u, mut o) = (Uscita::new(s, Mix::Note, parte, Come::LEGGERA, e, &mut Bank::new()).unwrap(), vec![]);
        assert!(s.ha(Mix::Note, parte) && !u.passo(12_000, &mut o));
        o
    }

    #[test]
    fn i_file_sono_il_brano() {
        let mut s = vento::brano();
        s.esplicito();
        assert!(!s.ha(Mix::SoloVoce, (0, s.end())));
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
        let e = Etichetta { titolo: "Vento di mare".into(), autore: "Giada".into(), copertina: vec![] };
        let intero = pcm(&tutto(&s, Mix::Intero, parte, Come::PIENA, &e));
        assert_eq!(intero.len() as u64, 2 * Come::PIENA.lungo(&s, parte));
        assert_eq!(Come::PIENA.byte(&s, parte), intero.len() as u64 * 3 + 44);
        // La canzone leggera è la stessa, con la sua etichetta.
        let leggera = tutto(&s, Mix::Intero, parte, Come::LEGGERA, &e);
        assert!(lontani(&intero, &pcm(&leggera)) < 0.003);
        assert_eq!(prisma::audio::mp3::tags(&leggera).artist, "Giada");
        assert!(Come::LEGGERA.byte(&s, parte).abs_diff(leggera.len() as u64) < 3000);
        // Ha una voce: senza, cambia; le tracce sommate fanno il brano senza gli effetti dell'uscita, se il tetto che
        // c'è sempre in fondo non ha niente da fermare.
        assert!(s.ha(Mix::SoloVoce, parte) && lontani(&intero, &pcm(&tutto(&s, Mix::SenzaVoce, parte, Come::PIENA, &e))) > 0.001);
        let mut nuda = s.clone();
        nuda.master.vol = 80;
        nuda.tracks.iter_mut().for_each(|t| t.vol -= 25);
        nuda.master.fxs.iter_mut().for_each(|f| f.on = false);
        let nudo = pcm(&tutto(&nuda, Mix::Intero, parte, Come::PIENA, &e));
        let mut somma = vec![0.0; nudo.len()];
        for i in 0..s.tracks.len() {
            somma.iter_mut().zip(pcm(&tutto(&nuda, Mix::Traccia(i), parte, Come::PIENA, &e))).for_each(|(a, b)| *a += b);
        }
        assert!(lontani(&nudo, &somma) < 1e-5);
        // A 16 bit, da negozio, è lo stesso brano con un fruscio che non si sente.
        let cd = Come { bit: 16, ..Come::PIENA };
        let b = tutto(&s, Mix::Intero, parte, cd, &e);
        assert_eq!(b.len() as u64, cd.byte(&s, parte));
        assert!(lontani(&intero, &pcm(&b)) < 1e-6);
        assert_eq!(tutto_note(&s, parte, &e), s.midi(parte));
        // Dopo la parte c'è solo la sua coda, anche se il ritornello va avanti; alla fine è silenzio.
        let sec = |k: usize| forza(&intero[intero.len() - k * 96_000..][..96_000]);
        assert!(sec(2) < sec(4) * 0.02, "{} {}", sec(2), sec(4));
        assert!(intero[intero.len() - 20..].iter().all(|x| x.abs() < 0.001));
    }
}
