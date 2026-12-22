//! Compressore di una pagina (famiglia LZ4) senza heap: tavola e uscita le dà chi chiama.
//! Formato: ripetuto { gettone (letterali << 4 | copia - 4), estensioni a 255, letterali,
//! distanza u16 LE, estensioni }. L'ultima sequenza ha solo letterali.

pub const HBITS: u32 = 11;
/// Tavola delle posizioni: posizione + 1, 0 = vuota.
pub type Table = [u16; 1 << HBITS];
const MIN: usize = 4;

fn at4(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

struct Out<'a> {
    b: &'a mut [u8],
    n: usize,
}

impl Out<'_> {
    fn put(&mut self, v: u8) -> Option<()> {
        *self.b.get_mut(self.n)? = v;
        self.n += 1;
        Some(())
    }
    fn ext(&mut self, mut v: usize) -> Option<()> {
        while v >= 255 {
            self.put(255)?;
            v -= 255;
        }
        self.put(v as u8)
    }
    /// Letterali e, se `copy` = (distanza, lunghezza), una copia.
    fn seq(&mut self, lit: &[u8], copy: Option<(usize, usize)>) -> Option<()> {
        let m = copy.map_or(0, |(_, l)| l - MIN);
        self.put((lit.len().min(15) << 4 | m.min(15)) as u8)?;
        if lit.len() >= 15 {
            self.ext(lit.len() - 15)?;
        }
        self.b.get_mut(self.n..self.n + lit.len())?.copy_from_slice(lit);
        self.n += lit.len();
        if let Some((d, _)) = copy {
            self.put(d as u8)?;
            self.put((d >> 8) as u8)?;
            if m >= 15 {
                self.ext(m - 15)?;
            }
        }
        Some(())
    }
}

/// Comprime `src` (al massimo 64 KB) in `out`. `None` se non ci sta: la pagina non conviene.
pub fn compress(src: &[u8], out: &mut [u8], t: &mut Table) -> Option<usize> {
    debug_assert!(src.len() < 1 << 16);
    t.fill(0);
    let mut o = Out { b: out, n: 0 };
    let (mut i, mut lit) = (0, 0);
    while i + MIN <= src.len() {
        let v = at4(src, i);
        let h = (v.wrapping_mul(2_654_435_761) >> (32 - HBITS)) as usize;
        let cand = t[h] as usize;
        t[h] = i as u16 + 1;
        if cand > 0 && at4(src, cand - 1) == v {
            let c = cand - 1;
            let mut l = MIN;
            while i + l < src.len() && src[c + l] == src[i + l] {
                l += 1;
            }
            o.seq(&src[lit..i], Some((i - c, l)))?;
            i += l;
            lit = i;
        } else {
            i += 1;
        }
    }
    o.seq(&src[lit..], None)?;
    Some(o.n)
}

/// Decomprime in `out`, che si deve riempire esattamente. `None` se i dati non sono validi.
pub fn decompress(src: &[u8], out: &mut [u8]) -> Option<()> {
    let (mut p, mut n) = (0usize, 0usize);
    let ext = |p: &mut usize, mut v: usize| -> Option<usize> {
        if v == 15 {
            loop {
                let x = *src.get(*p)?;
                *p += 1;
                v += x as usize;
                if x != 255 {
                    break;
                }
            }
        }
        Some(v)
    };
    loop {
        let tok = *src.get(p)? as usize;
        p += 1;
        let l = ext(&mut p, tok >> 4)?;
        out.get_mut(n..n.checked_add(l)?)?.copy_from_slice(src.get(p..p.checked_add(l)?)?);
        (p, n) = (p + l, n + l);
        if p == src.len() {
            return (n == out.len()).then_some(());
        }
        let d = *src.get(p)? as usize | (*src.get(p + 1)? as usize) << 8;
        p += 2;
        let m = ext(&mut p, tok & 15)? + MIN;
        if d == 0 || d > n || n + m > out.len() {
            return None;
        }
        for k in n..n + m {
            out[k] = out[k - d];
        }
        n += m;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round(src: &[u8]) -> Option<usize> {
        let (mut t, mut z, mut r) = ([0; 1 << HBITS], [0u8; 5000], [0u8; 4096]);
        let n = compress(src, &mut z, &mut t)?;
        decompress(&z[..n], &mut r[..src.len()]).expect("decompressione");
        assert_eq!(&r[..src.len()], src);
        Some(n)
    }

    #[test]
    fn andata_e_ritorno() {
        let mut x = 7u32;
        let mut rnd = || {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x
        };
        for _ in 0..400 {
            let (alfa, run) = (1 + rnd() % 255, 1 + rnd() % 40);
            let mut p = [0u8; 4096];
            let mut i = 0;
            while i < 4096 {
                let (v, l) = ((rnd() % alfa) as u8, (rnd() % run + 1) as usize);
                let e = (i + l).min(4096);
                p[i..e].fill(v);
                i = e;
            }
            round(&p).expect("sta in 5000 byte");
        }
        for n in 0..40 {
            round(&[9u8; 4096][..n]).unwrap();
        }
        assert!(round(&[1u8; 4096]).unwrap() < 40);
    }

    #[test]
    fn casuale_non_conviene_e_dati_rotti_non_escono_dai_bordi() {
        let mut x = 1u64;
        let p: [u8; 4096] = core::array::from_fn(|_| {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (x >> 56) as u8
        });
        let (mut t, mut z) = ([0; 1 << HBITS], [0u8; 3072]);
        assert_eq!(compress(&p, &mut z, &mut t), None);
        // Dati a caso nel decompressore: errore o riuscita, mai panico.
        let mut out = [0u8; 4096];
        for k in 0..3000 {
            let _ = decompress(&p[k..(k + 97).min(4096)], &mut out);
        }
    }
}
