//! Uscita audio comune: Diapason e Musica scrivono su un `Sink`, la scrivania ne ha uno solo
//! (`desk::audio::Out`) che il kernel svuota verso la scheda. Formato fisso: stereo i16.
use alloc::vec::Vec;
use prisma::{audio::Stream, Pcm};

/// Destinazione del suono: coppie L,R interlacciate alla frequenza `rate`.
pub trait Sink {
    fn rate(&self) -> u32;
    /// Fotogrammi (coppie L,R) che si possono scrivere ora.
    fn room(&self) -> usize;
    /// Accoda coppie L,R (lunghezza pari); ritorna i fotogrammi accettati.
    fn write(&mut self, lr: &[i16]) -> usize;
}

/// Lettore di un flusso (`prisma::audio::Stream`, anche MP3/Ogg decodificati a pezzi) verso
/// un `Sink`: converte canali e frequenza (lineare), applica il volume.
pub struct Feeder {
    s: Stream<Vec<u8>>,
    /// Campioni decodificati, dal fotogramma `base` in poi.
    buf: Vec<i16>,
    base: u64,
    end: bool,
    /// Posizione nella sorgente in fotogrammi, a virgola fissa 32.32.
    pos: u64,
}

impl Feeder {
    pub fn new(pcm: Pcm) -> Feeder {
        Feeder::stream(Stream::pcm(pcm))
    }
    pub fn stream(s: Stream<Vec<u8>>) -> Feeder {
        Feeder { s, buf: Vec::new(), base: 0, end: false, pos: 0 }
    }
    fn ch(&self) -> usize {
        self.s.channels.max(1) as usize
    }
    /// Decodifica finché il buffer copre il fotogramma `i`; falso se il flusso è finito prima.
    fn fill(&mut self, i: u64) -> bool {
        let ch = self.ch();
        while i >= self.base + (self.buf.len() / ch) as u64 {
            if self.end {
                return false;
            }
            // si tiene solo da `i - 1` in poi (serve un campione prima per interpolare)
            let k = (i.saturating_sub(1).max(self.base) - self.base) as usize;
            self.buf.drain(..(k * ch).min(self.buf.len()));
            self.base += k as u64;
            match self.s.next_frame() {
                Some(x) => self.buf.extend_from_slice(x),
                None => self.end = true,
            }
        }
        true
    }
    pub fn done(&mut self) -> bool {
        !self.fill(self.pos >> 32)
    }
    pub fn ms(&self) -> u32 {
        ((self.pos >> 32) * 1000 / self.s.rate.max(1) as u64) as u32
    }
    pub fn seek(&mut self, ms: u32) {
        let f = ms as u64 * self.s.rate as u64 / 1000;
        self.s.seek(f);
        (self.buf, self.base, self.end, self.pos) = (Vec::new(), f, false, f << 32);
    }

    /// Riempie lo spazio libero del sink; `vol` 0..=1000. Ritorna i fotogrammi scritti.
    pub fn feed(&mut self, out: &mut dyn Sink, vol: i32) -> usize {
        let ch = self.ch();
        let step = ((self.s.rate as u64) << 32) / out.rate().max(1) as u64;
        let mut buf = [0i16; 512];
        let mut total = 0;
        loop {
            let want = out.room().min(buf.len() / 2);
            let mut k = 0;
            while k < want && self.fill(self.pos >> 32) {
                let i = self.pos >> 32;
                // il successivo può mancare alla fine: si ripete l'ultimo
                self.fill(i + 1);
                let (j, f, n) = ((i - self.base) as usize, (self.pos as u32 >> 17) as i32, self.buf.len() / ch);
                let at = |c: usize| {
                    let s = |j: usize| self.buf[j.min(n - 1) * ch + c.min(ch - 1)] as i32;
                    (s(j) + (((s(j + 1) - s(j)) * f) >> 15)) * vol / 1000
                };
                buf[2 * k] = at(0) as i16;
                buf[2 * k + 1] = at(1) as i16;
                self.pos += step;
                k += 1;
            }
            if k == 0 {
                return total;
            }
            total += out.write(&buf[..2 * k]);
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use alloc::{vec, vec::Vec};

    /// Sink di prova: accumula fino a `cap` fotogrammi.
    pub struct Cup(pub u32, pub usize, pub Vec<i16>);
    impl Sink for Cup {
        fn rate(&self) -> u32 {
            self.0
        }
        fn room(&self) -> usize {
            self.1 - self.2.len() / 2
        }
        fn write(&mut self, lr: &[i16]) -> usize {
            self.2.extend_from_slice(lr);
            lr.len() / 2
        }
    }

    #[test]
    fn mono_upsampled_to_stereo() {
        let mut f = Feeder::new(Pcm { rate: 24000, channels: 1, data: vec![0, 1000, 2000, 3000] });
        let mut c = Cup(48000, 100, Vec::new());
        assert_eq!(f.feed(&mut c, 1000), 8);
        assert_eq!(&c.2[..8], &[0, 0, 500, 500, 1000, 1000, 1500, 1500]);
        assert!(f.done());
    }

    #[test]
    fn respects_room_and_volume() {
        let mut f = Feeder::new(Pcm { rate: 48000, channels: 2, data: vec![1000; 2000] });
        let mut c = Cup(48000, 300, Vec::new());
        assert_eq!(f.feed(&mut c, 500), 300);
        assert_eq!(c.2[0], 500);
        assert!(!f.done());
        f.seek(0);
        assert_eq!(f.ms(), 0);
    }
}
