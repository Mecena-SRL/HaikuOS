//! La scelta della parola tra quelle che il modello propone.

use alloc::vec::Vec;

use crate::math::softmax;

#[derive(Clone, Copy, Debug)]
pub struct Sample {
    /// Zero: sempre la più probabile.
    pub heat: f32,
    /// Si sceglie tra le `top` più probabili, finché insieme fanno `mass`.
    pub top: usize,
    pub mass: f32,
    seed: u64,
}

impl Sample {
    pub fn new(seed: u64) -> Sample {
        Sample { heat: 0.7, top: 40, mass: 0.95, seed }
    }
    /// Sempre la stessa risposta: per le prove.
    pub fn sure() -> Sample {
        Sample { heat: 0.0, top: 1, mass: 1.0, seed: 0 }
    }

    fn next(&mut self) -> f32 {
        self.seed = self.seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let z = (self.seed ^ self.seed >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let z = (z ^ z >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ z >> 31) >> 40) as f32 / (1u32 << 24) as f32
    }

    /// `votes`: un voto per ogni token.
    pub fn pick(&mut self, votes: &[f32]) -> u32 {
        let best = |v: &[f32]| v.iter().enumerate().fold((0, f32::NEG_INFINITY), |b, (i, &x)| if x > b.1 { (i, x) } else { b }).0 as u32;
        if self.heat <= 0.0 || self.top <= 1 {
            return best(votes);
        }
        let mut v: Vec<(f32, u32)> = votes.iter().enumerate().filter(|(_, x)| x.is_finite()).map(|(i, &x)| (x, i as u32)).collect();
        let n = self.top.min(v.len());
        if n == 0 {
            return 0;
        }
        let down = |a: &(f32, u32), b: &(f32, u32)| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1));
        v.select_nth_unstable_by(n - 1, down);
        v.truncate(n);
        v.sort_unstable_by(down);
        let mut p: Vec<f32> = v.iter().map(|x| x.0 / self.heat).collect();
        softmax(&mut p);
        let mut sum = 0.0;
        let keep = p.iter().position(|x| {
            sum += x;
            sum >= self.mass
        });
        p.truncate(keep.map_or(n, |k| k + 1));
        let mut at = self.next() * p.iter().sum::<f32>();
        for (x, t) in p.iter().zip(&v) {
            at -= x;
            if at < 0.0 {
                return t.1;
            }
        }
        v[p.len() - 1].1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scelta() {
        let votes = [0.0, 3.0, 2.0, -1.0, f32::NAN, 2.9];
        assert_eq!(Sample::sure().pick(&votes), 1);
        let mut s = Sample { heat: 1.0, top: 3, mass: 0.8, seed: 1 };
        let mut n = [0; 6];
        (0..200_000).for_each(|_| n[s.pick(&votes) as usize] += 1);
        // e^3 : e^2,9; il terzo resta fuori perché i primi due fanno già l'84%.
        assert_eq!((n[0], n[2], n[3], n[4]), (0, 0, 0, 0));
        assert!((n[1] as f32 / n[5] as f32 - 1.105).abs() < 0.02, "{n:?}");
    }
}
