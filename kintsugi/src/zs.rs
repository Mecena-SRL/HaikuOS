//! Zstd per i record dei file (`compcol`, MIT): a record da 64 KB occupa circa un terzo in meno di [`crate::lz`]
//! sui testi e un quarto in meno sui programmi, e si legge altrettanto in fretta. I nodi dell'albero restano
//! LZ (piccoli, con un prefisso in chiaro).

use alloc::vec;
use alloc::vec::Vec;
use compcol::zstd::{EncoderConfig, Zstd};
use compcol::{Algorithm, Decoder, Encoder, Status};

/// `None` se non accorcia.
pub fn compress(src: &[u8]) -> Option<Vec<u8>> {
    let mut e = Zstd::encoder_with(EncoderConfig { level: 3, ..Default::default() });
    // Uscita grande quanto l'ingresso: se non basta, non valeva la pena.
    let mut out = vec![0u8; src.len()];
    let (mut i, mut o) = (0, 0);
    loop {
        let finito = i == src.len();
        let (p, s) = if finito { e.finish(&mut out[o..]) } else { e.encode(&src[i..], &mut out[o..]) }.ok()?;
        (i, o) = (i + p.consumed, o + p.written);
        if finito && s == Status::StreamEnd {
            out.truncate(o);
            return Some(out);
        }
        if o == out.len() || p.consumed + p.written == 0 {
            return None;
        }
    }
}

/// Esattamente `n` byte, o niente.
pub fn decompress(src: &[u8], n: usize) -> Option<Vec<u8>> {
    let mut d = Zstd::decoder_with(Default::default());
    let mut out = vec![0u8; n];
    let (mut i, mut o, mut fine) = (0, 0, false);
    while !fine {
        let (p, s) = d.decode(&src[i..], &mut out[o..]).ok()?;
        (i, o) = (i + p.consumed, o + p.written);
        fine = s == Status::StreamEnd;
        if p.consumed + p.written == 0 {
            break;
        }
    }
    if !fine {
        let (p, s) = d.finish(&mut out[o..]).ok()?;
        (o, fine) = (o + p.written, s == Status::StreamEnd);
    }
    (fine && o == n).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn andata_e_ritorno_e_byte_rovinati() {
        let testo: Vec<u8> = (0..4000).flat_map(|i| alloc::format!("riga {i} di un testo che si ripete\n").into_bytes()).take(65536).collect();
        let z = compress(&testo).unwrap();
        assert!(z.len() < testo.len() / 4);
        assert_eq!(decompress(&z, testo.len()).unwrap(), testo);
        assert_eq!(decompress(&z, testo.len() - 1), None);
        let mut seme = 1u64;
        for _ in 0..2000 {
            seme ^= seme << 13;
            seme ^= seme >> 7;
            seme ^= seme << 17;
            let mut x = z.clone();
            let k = seme as usize % x.len();
            x[k] ^= 1 << (seme >> 40 & 7);
            let _ = decompress(&x, testo.len());
        }
        let mut caso = vec![0u8; 65536];
        caso.iter_mut().for_each(|b| {
            seme ^= seme << 13;
            seme ^= seme >> 7;
            seme ^= seme << 17;
            *b = seme as u8;
        });
        assert_eq!(compress(&caso), None);
    }
}
