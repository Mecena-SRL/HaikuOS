//! Audio del video: la traccia Opus o Vorbis del WebM (demux e codec di `prisma`), portata a
//! 48 kHz stereo i16 per il suono di sistema.

use alloc::collections::VecDeque;
use alloc::vec::Vec;
use prisma::audio::{opus::OpusDecoder, vorbis::VorbisPackets};
use prisma::container::{demux, Codec};

enum Dec {
    Opus(OpusDecoder, Vec<i16>),
    Vorbis(VorbisPackets),
}

impl Dec {
    /// Decodificatore nuovo, frequenza, canali e campioni da scartare in testa (pre-skip di Opus).
    fn new(codec: Codec, head: &[u8]) -> Option<(Dec, u32, usize, usize)> {
        Some(match codec {
            Codec::Opus => {
                let d = OpusDecoder::new(head).ok()?;
                let (ch, skip) = (d.channels as usize, d.pre_skip as usize);
                (Dec::Opus(d, Vec::new()), 48_000, ch, skip)
            }
            _ => {
                let d = VorbisPackets::new(head).ok()?;
                let (r, ch) = (d.rate, d.channels as usize);
                (Dec::Vorbis(d), r, ch, 0)
            }
        })
    }
}

/// Traccia audio: pacchetti (ms, dati), decodificatore e campioni pronti da far uscire.
pub struct Audio {
    pk: Vec<(u32, Vec<u8>)>,
    head: Vec<u8>,
    codec: Codec,
    dec: Dec,
    next: usize,
    rate: u32,
    ch: usize,
    skip: usize,
    acc: u32,
    /// L,R interlacciati a 48 kHz.
    pub out: VecDeque<i16>,
}

/// Anticipo dell'audio decodificato sul tempo del video.
const AHEAD_MS: u32 = 250;

impl Audio {
    pub fn open(data: &[u8]) -> Option<Audio> {
        let d = demux(data).ok()?;
        let t = d.tracks.iter().find(|t| !t.video && matches!(t.codec, Codec::Opus | Codec::Vorbis))?;
        let ms = |pts: i64| (pts.max(0) as u64 * 1000 / t.timescale.max(1) as u64) as u32;
        let pk = d.packets.iter().filter(|p| p.track == t.id).map(|p| (ms(p.pts), p.data.clone())).collect();
        let (dec, rate, ch, skip) = Dec::new(t.codec, &t.codec_private)?;
        Some(Audio { pk, head: t.codec_private.clone(), codec: t.codec, dec, next: 0, rate, ch, skip, acc: 0, out: VecDeque::new() })
    }

    /// Da capo (il video ricomincia): decodificatore nuovo, coda vuota.
    pub fn restart(&mut self) {
        if let Some((d, _, _, s)) = Dec::new(self.codec, &self.head) {
            (self.dec, self.skip) = (d, s);
        }
        (self.next, self.acc) = (0, 0);
        self.out.clear();
    }

    /// Decodifica i pacchetti fino a `t` ms (più l'anticipo) e mette i campioni in coda.
    pub fn fill(&mut self, t: u32) {
        while let Some((ms, pk)) = self.pk.get(self.next) {
            if *ms > t + AHEAD_MS || self.out.len() > 96_000 {
                break;
            }
            self.next += 1;
            let pcm: &[i16] = match &mut self.dec {
                Dec::Opus(d, buf) => {
                    buf.clear();
                    let _ = d.decode(pk, buf);
                    buf
                }
                Dec::Vorbis(d) => d.decode(pk),
            };
            let ch = self.ch.max(1);
            let cut = (self.skip * ch).min(pcm.len());
            self.skip -= cut / ch;
            for f in pcm[cut..].chunks_exact(ch) {
                let (l, r) = (f[0], f[(ch > 1) as usize]);
                // Altre frequenze: il campione più vicino (44,1 kHz → 48 kHz si sente appena).
                self.acc += 48_000;
                while self.acc >= self.rate {
                    self.acc -= self.rate;
                    self.out.push_back(l);
                    self.out.push_back(r);
                }
            }
        }
    }
}
