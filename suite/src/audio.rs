//! Uscita audio comune: Diapason e Musica scrivono su un `Sink`, la scrivania ne ha uno solo
//! (`desk::audio::Out`) che il kernel svuota verso la scheda. Formato fisso: stereo i16.
use prisma::Pcm;

/// Destinazione del suono: coppie L,R interlacciate alla frequenza `rate`.
pub trait Sink {
    fn rate(&self) -> u32;
    /// Fotogrammi (coppie L,R) che si possono scrivere ora.
    fn room(&self) -> usize;
    /// Accoda coppie L,R (lunghezza pari); ritorna i fotogrammi accettati.
    fn write(&mut self, lr: &[i16]) -> usize;
}

/// Lettore di un `Pcm` verso un `Sink`: converte canali e frequenza (lineare), applica il volume.
#[derive(Debug, Clone, Default)]
pub struct Feeder {
    pub pcm: Pcm,
    /// Posizione nella sorgente in fotogrammi, a virgola fissa 32.32.
    pos: u64,
}

impl Feeder {
    pub fn new(pcm: Pcm) -> Feeder {
        Feeder { pcm, pos: 0 }
    }
    pub fn done(&self) -> bool {
        (self.pos >> 32) as usize >= self.pcm.frames()
    }
    pub fn ms(&self) -> u32 {
        ((self.pos >> 32) * 1000 / self.pcm.rate.max(1) as u64) as u32
    }
    pub fn seek(&mut self, ms: u32) {
        self.pos = (ms as u64 * self.pcm.rate as u64 / 1000) << 32;
    }

    /// Riempie lo spazio libero del sink; `vol` 0..=1000. Ritorna i fotogrammi scritti.
    pub fn feed(&mut self, out: &mut dyn Sink, vol: i32) -> usize {
        let (n, ch) = (self.pcm.frames(), self.pcm.channels.max(1) as usize);
        let step = ((self.pcm.rate as u64) << 32) / out.rate().max(1) as u64;
        let mut buf = [0i16; 512];
        let mut total = 0;
        loop {
            let want = out.room().min(buf.len() / 2);
            let mut k = 0;
            while k < want && ((self.pos >> 32) as usize) < n {
                let (i, f) = ((self.pos >> 32) as usize, (self.pos as u32 >> 17) as i32);
                let at = |c: usize| {
                    let s = |j: usize| self.pcm.data[j.min(n - 1) * ch + c.min(ch - 1)] as i32;
                    (s(i) + (((s(i + 1) - s(i)) * f) >> 15)) * vol / 1000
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
