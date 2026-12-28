//! Il nastro: ciò che entra da un microfono mentre lo si registra, e un file audio quando lo si apre. In memoria sta a
//! 16 bit, ma alzato finché ci sta: chi canta piano non perde niente rispetto al file, che è a 24. Insieme nasce
//! l'onda da disegnare.
use super::{prove::Giro, AudioRef, Body, Region, Song, MAX_BARS};
use alloc::{string::String, vec::Vec};
use prisma::audio::{wav, Stream};
use prisma::Pcm;

/// Fotogrammi per ogni punto dell'onda.
pub const ONDA: usize = 128;
/// I byte prima dei campioni nel file.
pub const TESTA: usize = 44;
/// Sotto questo picco (radice, su 255: −40 dB) non sta cantando nessuno.
const FIATO: u8 = 25;

pub struct Nastro {
    pub pcm: Pcm,
    /// Quante volte è stato raddoppiato rispetto a ciò che è entrato.
    alzato: u32,
    /// Il picco di ogni tratto lungo `ONDA`: la radice, su 255.
    pub onda: Vec<u8>,
}

impl Nastro {
    pub fn new(rate: u32, channels: u16) -> Nastro {
        Nastro { pcm: Pcm { rate, channels: channels.max(1), data: Vec::new() }, alzato: 8, onda: Vec::new() }
    }

    /// Un file audio qualunque, con tutti i suoi bit.
    pub fn apri(b: &[u8]) -> Option<Nastro> {
        let mut s = Stream::open(b).ok()?;
        let mut n = Nastro::new(s.rate, s.channels);
        while let Some(q) = s.next_q31() {
            n.metti(q);
        }
        (n.lungo() > 0).then_some(n)
    }

    pub fn lungo(&self) -> usize {
        self.pcm.data.len() / self.pcm.channels as usize
    }
    /// Di quanto va abbassato per risentirlo com'era.
    pub fn volume(&self) -> f32 {
        1.0 / (1u32 << self.alzato) as f32
    }

    /// Aggiunge in fondo, a 32 bit, coi canali del nastro uno dopo l'altro.
    pub fn metti(&mut self, q31: &[i32]) {
        let d = &mut self.pcm.data;
        if d.capacity() - d.len() < q31.len() {
            d.reserve_exact(q31.len().max(d.len() / 4).max(1 << 18));
        }
        let top = q31.iter().fold(0, |m, x| m.max(x.unsigned_abs()));
        let giu = (0..self.alzato).find(|g| top >> (16 - (self.alzato - g)) < 32767).unwrap_or(self.alzato);
        if giu > 0 {
            self.alzato -= giu;
            d.iter_mut().for_each(|x| *x = ((*x as i32 + (1 << (giu - 1))) >> giu) as i16);
        }
        let s = 16 - self.alzato;
        d.extend(q31.iter().map(|&x| ((x as i64 + (1 << (s - 1))) >> s).min(32767) as i16));
        let passo = ONDA * self.pcm.channels as usize;
        for t in d[self.onda.len() * passo..].chunks_exact(passo) {
            let p = t.iter().fold(0, |m, x| m.max(x.unsigned_abs())) as f32 / 32768.0 / (1u32 << self.alzato) as f32;
            self.onda.push((prisma::audio::math::sqrt(p) * 255.0) as u8);
        }
    }

    /// Lascia andare l'inizio, circa `n` fotogrammi: dice quanti.
    pub fn lascia(&mut self, n: usize) -> usize {
        let k = (n / ONDA).min(self.onda.len());
        self.onda.drain(..k);
        self.pcm.data.drain(..k * ONDA * self.pcm.channels as usize);
        k * ONDA
    }

    /// I byte del file dal fotogramma `da` in poi, a 24 bit: al massimo `n` fotogrammi.
    pub fn byte(&self, da: usize, n: usize) -> Vec<u8> {
        let ch = self.pcm.channels as usize;
        let d = &self.pcm.data[(da * ch).min(self.pcm.data.len())..];
        d[..d.len().min(n * ch)].iter().flat_map(|&x| (((x as i32) << 16) >> self.alzato).to_le_bytes()[1..].to_vec()).collect()
    }
    /// L'inizio di un file lungo `n` fotogrammi.
    pub fn testa(&self, n: usize) -> [u8; TESTA] {
        wav::head(self.pcm.rate, self.pcm.channels, 24, (n * 3 * self.pcm.channels as usize) as u32)
    }
    /// Un nastro vuoto per il file che comincia così, se l'ha scritto `testa`.
    pub fn di(b: &[u8]) -> Option<Nastro> {
        let m = b.get(..TESTA)?;
        let (ch, rate) = (m[22] as u16, u32::from_le_bytes([m[24], m[25], m[26], m[27]]));
        (matches!(ch, 1 | 2) && (8000..=192_000).contains(&rate) && m[..] == wav::head(rate, ch, 24, u32::from_le_bytes([m[40], m[41], m[42], m[43]]))).then(|| Nastro::new(rate, ch))
    }
    /// Il seguito del file: fotogrammi interi.
    pub fn leggi(&mut self, b: &[u8]) {
        let mut q = [0; 1536];
        for b in b.chunks(3 * q.len()) {
            for (q, b) in q.iter_mut().zip(b.chunks_exact(3)) {
                *q = i32::from_le_bytes([0, b[0], b[1], b[2]]);
            }
            self.metti(&q[..b.len() / 3]);
        }
    }

    /// Fra due fotogrammi si sente qualcosa.
    pub fn sente(&self, a: i64, b: i64) -> bool {
        let p = |f: i64| (f.max(0) as usize / ONDA).min(self.onda.len());
        self.onda[p(a)..p(b)].iter().any(|&x| x > FIATO)
    }
}

impl Song {
    /// Un file registrato in questo brano: se poi il tempo cambia, gli va dietro.
    pub fn nastro(&self, path: String) -> AudioRef {
        AudioRef { path, bpm: self.bpm as u16, tune: 0, flex: true }
    }

    /// Ciò che si è cantato partendo da `da` fino a `fine`, un pezzo per giro del ciclo. Il nastro comincia al tick
    /// `primo`, contato senza tornare indietro a ogni giro; i giri dove `sente` dice di no non sono prove.
    pub fn cantato(&self, da: u32, fine: i64, primo: i64, a: &AudioRef, sente: impl Fn(i64, i64) -> bool) -> Vec<Region> {
        let mut v = Vec::new();
        for k in 0.. {
            let Giro { da: g, a: z, qui } = self.giro_n(da, k);
            if g >= fine || k > 0 && z > fine && fine - g < self.bar() as i64 {
                break;
            }
            let (x, y) = (g.max(primo), z.min(fine).min(g + (MAX_BARS * self.bar() - qui) as i64));
            if x < y && sente(x - primo, y - primo) {
                let mut r = Region::new(qui + (x - g) as u32, (y - x) as u32, "", Body::Audio(a.clone()));
                r.skip = (x - primo) as u32;
                v.push(r);
            }
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use super::*;

    fn seno(n: usize, amp: f32) -> Vec<i32> {
        (0..n).map(|i| ((i as f32 * 0.05).sin() * amp * i32::MAX as f32) as i32).collect()
    }

    #[test]
    fn chi_canta_piano_non_perde_niente_e_il_file_torna_uguale() {
        let mut n = Nastro::new(48000, 1);
        // A −50 dB: a 16 bit secchi resterebbero sette bit.
        let piano = seno(48000, 0.003);
        piano.chunks(777).for_each(|q| n.metti(q));
        let errore = |n: &Nastro, q: &[i32], da: usize| n.pcm.data[da..].iter().zip(q).map(|(&a, &b)| (a as f64 / 32768.0 * n.volume() as f64 - b as f64 / 2147483648.0).abs()).fold(0.0, f64::max);
        assert!(n.alzato == 8 && errore(&n, &piano, 0) < 1e-7);
        // Poi grida: ciò che c'era si abbassa, e resta al suo posto.
        let forte = seno(48000, 0.9);
        n.metti(&forte);
        assert!(n.alzato == 0 && errore(&n, &piano, 0) < 2.1e-5 && errore(&n, &forte, 48000) < 2.1e-5);
        assert_eq!(n.onda.len(), 96000 / ONDA);
        assert!((n.onda[100], n.onda[700]) == (13, 241) && !n.sente(0, 47000) && n.sente(47000, 60000), "{:?}", (n.onda[100], n.onda[700]));
        // Sul disco a pezzi, e indietro; e lo legge anche chi apre un WAV qualunque.
        let mut f = n.testa(n.lungo()).to_vec();
        (0..n.lungo()).step_by(10_000).for_each(|da| f.extend(n.byte(da, 10_000)));
        assert_eq!(f.len(), TESTA + 96000 * 3);
        let mut m = Nastro::di(&f).unwrap();
        f[TESTA..].chunks(4096 * 3).for_each(|b| m.leggi(b));
        let w = Nastro::apri(&f).unwrap();
        assert!(m.pcm == n.pcm && m.onda == n.onda && w.pcm == n.pcm && w.volume() == n.volume());
        assert!(Nastro::di(&[0; 44]).is_none() && Nastro::apri(b"no").is_none());
    }

    #[test]
    fn i_giri_cantati_sono_prove_dello_stesso_nastro() {
        let mut s = Song::default();
        let bar = s.bar();
        (s.cycle, s.cycle_on) = ((4, 6), true);
        let a = s.nastro("Voce 1.wav".into());
        // Il nastro è partito col conteggio, una battuta prima; al secondo giro non si è cantato.
        let primo = 3 * bar as i64;
        let zitto = |x: i64, _: i64| x != 3 * bar as i64;
        let v = s.cantato(4 * bar, 11 * bar as i64 + 5, primo, &a, zitto);
        assert_eq!(v.iter().map(|r| (r.at, r.len, r.skip)).collect::<Vec<_>>(), [(4 * bar, 2 * bar, bar), (4 * bar, 2 * bar, 5 * bar), (4 * bar, bar + 5, 7 * bar)]);
        // Senza ciclo finisce dove ci si ferma; e se il nastro parte dopo, il pezzo comincia da lì.
        s.cycle_on = false;
        let v = s.cantato(4 * bar, 5 * bar as i64 + 7, 4 * bar as i64 + 30, &a, |_, _| true);
        assert_eq!(v.iter().map(|r| (r.at, r.len, r.skip)).collect::<Vec<_>>(), [(4 * bar + 30, bar - 23, 0)]);
        // Nel brano salvato c'è tutto.
        let t = s.add_track(Kind::Audio, None);
        s.prova(t, v[0].clone());
        assert_eq!(Song::from_text(&s.to_text()).unwrap(), s);
    }

    /// Tagliare non si sente, neanche di un campione; fra due prove il passaggio è morbido.
    #[test]
    fn tagli_e_passaggi() {
        let mut s = Song { bpm: 97, ..Song::default() };
        let bar = s.bar();
        let t = s.add_track(Kind::Audio, None);
        (s.tracks[t].fxs, s.tracks[t].fx) = (Vec::new(), Fx::default());
        s.tracks[t].fx.reverb = 0;
        let mut bank = Bank::new();
        let mut n = Nastro::new(48000, 1);
        n.metti(&seno(48000 * 8, 0.25));
        bank.add_tape("a", n);
        let a = Region { skip: 1111, ..Region::new(bar, bar, "", Body::Audio(s.nastro("a".into()))) };
        s.metti(t, a);
        let suona = |s: &Song, bank: &mut Bank| render_with(s, 48000, bank).data;
        let intero = suona(&s, &mut bank);
        assert!(intero.iter().any(|x| x.unsigned_abs() > 3000), "si sente");
        let mut tagliato = s.clone();
        tagliato.taglia((t, 0), bar + 1234);
        assert!(suona(&tagliato, &mut bank) == intero);
        // Un'altra prova da metà: nessuno scrocchio, cioè nessun salto più grande di quelli dell'onda.
        let salto = |v: &[i16]| v.chunks_exact(2).zip(v[2..].chunks_exact(2)).map(|(a, b)| (a[0] as i32 - b[0] as i32).abs()).max().unwrap();
        let mut due = s.clone();
        due.metti(t, Region { skip: 5555, ..Region::new(bar + bar / 2, bar / 2, "", Body::Audio(s.nastro("a".into()))) });
        assert!(salto(&suona(&due, &mut bank)) <= salto(&intero) * 11 / 10);
    }
}
