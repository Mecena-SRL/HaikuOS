//! Volume pari: ogni brano è portato alla stessa forza di suono (ITU BS.1770), così fra l'uno e l'altro non si tocca
//! la manopola. La misura è su venti pezzetti sparsi nel file (28 ms di conto per un brano di tre minuti, entro mezzo
//! decibel da quella intera). Chi viene alzato non distorce: dove un picco non ci starebbe, il guadagno scende prima.
use prisma::audio::{dsp::Loudness, math::db, Stream};

/// La forza di suono voluta (LUFS), come Musica di Apple.
const VOLUTA: f32 = -16.0;
/// Il picco di chi viene alzato resta sotto un decibel dal massimo (qui in lineare), e il limitatore non toglie più di 3 dB.
const TETTO: f32 = 0.89;

/// I decibel che portano il file alla forza voluta. Sposta il file: dopo ci vuole un `seek`.
pub fn misura<B: AsRef<[u8]>>(s: &mut Stream<B>) -> f32 {
    let (ch, w) = (s.channels.max(1) as usize, (s.rate as u64 * 4 / 10).max(1));
    let n = (s.frames / w).min(20);
    let mut m = Loudness::new(s.rate, 2);
    let mut b = [[0f32; 256]; 2];
    for i in 0..n {
        s.seek(s.frames * (2 * i + 1) / (2 * n));
        let mut left = w as usize;
        while left > 0 {
            let Some(x) = s.next_q31() else { break };
            for f in x[..(x.len() / ch).min(left) * ch].chunks(256 * ch) {
                let k = f.len() / ch;
                for (i, f) in f.chunks_exact(ch).enumerate() {
                    // Oltre due canali la voce sta al centro: conta in tutti e due i lati.
                    let c = if ch > 2 { f[2] as f32 * 0.7 } else { 0.0 };
                    (b[0][i], b[1][i]) = ((f[0] as f32 + c) / 2_147_483_648.0, (f[(ch > 1) as usize] as f32 + c) / 2_147_483_648.0);
                }
                m.push(&b[0][..k], &b[1][..k]);
                left -= k;
            }
        }
    }
    match m.integrated() {
        l if l <= -70.0 => 0.0,
        l => (VOLUTA - l).min(3.0 - 1.0 - m.peak()).min(9.0),
    }
}

/// Il guadagno di chi sta suonando: quello voluto e quello di adesso, lineari.
pub struct Pari {
    vuole: f32,
    ora: f32,
}

impl Default for Pari {
    fn default() -> Self {
        Pari { vuole: 1.0, ora: 1.0 }
    }
}

/// Quanto si può alzare questo pezzo senza passare il tetto; abbassare non serve mai.
fn tetto(q: &[i32]) -> f32 {
    let p = q.iter().fold(0, |m, x| m.max(x.unsigned_abs())) as f32 / 2_147_483_648.0;
    (TETTO / p).max(1.0)
}

impl Pari {
    /// Un altro brano, da portare di `d` decibel. Dello stesso album (`insieme`): resta com'era quello prima, se non se ne
    /// allontana di più di 3, e dove cambia lo fa piano.
    pub fn brano(&mut self, d: f32, insieme: bool) {
        if insieme {
            self.vuole = self.vuole.clamp(db(d - 3.0), db(d + 3.0));
        } else {
            (self.vuole, self.ora) = (db(d), db(d));
        }
    }

    /// Acceso o spento mentre suona: ci arriva piano.
    pub fn vai(&mut self, d: f32) {
        self.vuole = db(d);
    }

    /// Il primo pezzo dopo un salto: da qui si parte.
    pub fn primo(&mut self, q: &[i32]) {
        self.ora = self.ora.min(tetto(q));
    }

    /// Porta al suo volume `q` sapendo cosa viene `dopo`: il guadagno cammina dritto da un pezzo all'altro, e a ogni
    /// giunta va bene a tutti e due.
    pub fn passa(&mut self, q: &mut [i32], dopo: &[i32], ch: usize, rate: u32) {
        let (da, n) = (self.ora, (q.len() / ch).max(1));
        if da == 1.0 && self.vuole == 1.0 {
            return;
        }
        // Risale (o si sposta) di 6 dB al secondo.
        let f = db(6.0 * n as f32 / rate.max(1) as f32);
        let a = self.vuole.clamp(da / f, da * f).min(tetto(q)).min(tetto(dopo));
        self.ora = a;
        const UNO: f32 = (1u32 << 30) as f32;
        let (mut g, passo) = ((da * UNO) as i64, ((a - da) * UNO) as i64 / n as i64);
        for f in q.chunks_exact_mut(ch) {
            f.iter_mut().for_each(|x| *x = ((*x as i64 * g) >> 30).clamp(i32::MIN as i64, i32::MAX as i64) as i32);
            g += passo;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use prisma::Pcm;

    /// Un brano di `s` secondi: 440 Hz a `a` del massimo, che per due millesimi di ogni secondo sale a `p`.
    fn brano(s: usize, a: f64, p: f64) -> Stream<Vec<u8>> {
        let v = |i: usize| (i as f64 * 440.0 / 48_000.0 * core::f64::consts::TAU).sin() * if i % 48_000 < 96 { p } else { a } * 32_767.0;
        Stream::pcm(Pcm { rate: 48_000, channels: 2, data: (0..s * 48_000).flat_map(|i| [v(i) as i16; 2]).collect() })
    }

    /// Tutto il brano al volume pari: forza di suono e picco, tutti e due in decibel.
    fn suonato(mut s: Stream<Vec<u8>>) -> (f32, f32) {
        let mut g = Pari::default();
        g.brano(misura(&mut s), false);
        s.seek(0);
        let (mut m, mut dopo) = (Loudness::new(48_000, 2), s.next_q31().unwrap().to_vec());
        g.primo(&dopo);
        while !dopo.is_empty() {
            let mut q = core::mem::take(&mut dopo);
            dopo.extend_from_slice(s.next_q31().unwrap_or(&[]));
            g.passa(&mut q, &dopo, 2, 48_000);
            let l: Vec<f32> = q.iter().step_by(2).map(|x| *x as f32 / 2_147_483_648.0).collect();
            m.push(&l, &l);
        }
        (m.integrated(), m.peak())
    }

    #[test]
    fn piano_e_forte_alla_pari() {
        for a in [0.9, 0.5, 0.2, 0.08] {
            let (l, p) = suonato(brano(12, a, a));
            assert!((l + 16.0).abs() < 0.3 && p < 0.0, "{a}: {l} LUFS, picco {p}");
        }
        // Troppo piano per arrivarci: 9 dB e non di più. Il silenzio resta silenzio.
        let (l, _) = suonato(brano(12, 0.01, 0.01));
        assert!((l + 31.0).abs() < 1.5, "{l}");
        assert_eq!(misura(&mut brano(3, 0.0, 0.0)), 0.0);
        assert_eq!(misura(&mut Stream::<Vec<u8>>::pcm(Pcm { rate: 48_000, channels: 1, data: vec![] })), 0.0);
    }

    /// Un brano piano coi colpi forti si alza, ma i colpi non passano il tetto.
    #[test]
    fn i_picchi_non_distorcono() {
        let mut s = brano(12, 0.03, 0.8);
        let d = misura(&mut s);
        assert!(d > 0.5, "{d}");
        let (_, p) = suonato(s);
        assert!((-1.5..-0.95).contains(&p), "{p}");
        // Anche se la misura non li ha visti.
        let mut g = Pari::default();
        g.brano(9.0, false);
        let mut q = vec![1 << 28; 2000];
        g.primo(&q);
        g.passa(&mut q, &[i32::MAX / 2; 2000], 1, 48_000);
        assert!(q[0] > 5 << 27 && q[1999] < 2 * (1 << 28), "{} {}", q[0], q[1999]);
    }

    /// Dentro un album il guadagno resta, se non è troppo lontano; e senza niente da fare i campioni non si toccano.
    #[test]
    fn un_album_resta_un_album() {
        let mut g = Pari::default();
        let mut q = [12_345, -7, i32::MAX, i32::MIN];
        g.passa(&mut q, &[], 2, 48_000);
        assert_eq!(q, [12_345, -7, i32::MAX, i32::MIN]);
        g.brano(-6.0, false);
        g.brano(-4.0, true);
        assert_eq!((g.vuole, g.ora), (db(-6.0), db(-6.0)));
        g.brano(4.0, true);
        assert_eq!((g.vuole, g.ora), (db(1.0), db(-6.0)));
    }
}
