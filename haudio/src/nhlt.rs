//! La tabella ACPI «NHLT»: come chi ha fatto il portatile ha collegato i microfoni digitali al processore audio di Intel.
//! Per ogni formato c'è un blocco di regolazioni da dare al processore così com'è. La forma è pubblica (Intel, «Non-HD Audio ACPI
//! Specification»); i byte arrivano dal firmware della macchina e possono essere sbagliati: ogni lettura è controllata.

use alloc::vec::Vec;

/// Un collegamento di tipo PDM (microfoni digitali), in ingresso.
const PDM: u8 = 2;
const CAPTURE: u8 = 1;

/// I microfoni interni, nel formato migliore fra quelli che la macchina sa dare a 48 kHz.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mics {
    pub ch: u8,
    /// Bit di un campione in memoria: 16 o 32.
    pub bits: u8,
    /// Quale dei gruppi di microfoni.
    pub index: u8,
    /// Le regolazioni, da passare intatte.
    pub setup: Vec<u32>,
}

fn le(b: &[u8], at: usize, n: usize) -> Option<usize> {
    Some(b.get(at..at + n)?.iter().rev().fold(0, |v, x| v << 8 | *x as usize))
}

impl Mics {
    /// Dalla tabella intera. Due canali se si può (bastano, e il motore non deve mescolarli), e 32 bit prima di 16.
    pub fn find(table: &[u8]) -> Option<Mics> {
        let mut best: Option<Mics> = None;
        let mut at = 37;
        for _ in 0..*table.get(36)? {
            let Some(end) = le(table, at, 4).filter(|n| *n > 19).map(|n| at + n) else { break };
            let Some(point) = table.get(at..end) else { break };
            at = end;
            if (point[4], point[17]) == (PDM, CAPTURE) {
                let _ = formats(point, |m| {
                    let rank = |m: &Mics| (m.ch == 2, m.bits, m.ch);
                    if best.as_ref().is_none_or(|b| rank(&m) > rank(b)) {
                        best = Some(m);
                    }
                });
            }
        }
        best
    }
}

/// I formati di un collegamento. `None`: la tabella finisce prima del dovuto (quelli già letti valgono).
fn formats(p: &[u8], mut found: impl FnMut(Mics)) -> Option<()> {
    let mut at = 23 + le(p, 19, 4)?;
    let n = le(p, at, 1)?;
    at += 1;
    for _ in 0..n {
        let (ch, hz, bits, size) = (le(p, at + 2, 2)?, le(p, at + 4, 4)?, le(p, at + 14, 2)?, le(p, at + 40, 4)?);
        let setup = p.get(at + 44..at + 44 + size)?;
        at += 44 + size;
        if hz == 48_000 && matches!(ch, 1..=4) && matches!(bits, 16 | 32) && size > 0 && size % 4 == 0 && size <= 2048 {
            let setup = setup.chunks_exact(4).map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]])).collect();
            found(Mics { ch: ch as u8, bits: bits as u8, index: p[18] & 7, setup });
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un collegamento coi suoi formati: canali, Hz, bit, regolazioni.
    fn point(kind: u8, dir: u8, bus: u8, f: &[(u16, u32, u16, &[u8])]) -> Vec<u8> {
        let mut b = vec![0; 19];
        (b[4], b[17], b[18]) = (kind, dir, bus);
        b.extend([3, 0, 0, 0, 0, 1, 0xF, f.len() as u8]);
        for (ch, hz, bits, setup) in f {
            let mut w = vec![0; 40];
            w[2..4].copy_from_slice(&ch.to_le_bytes());
            w[4..8].copy_from_slice(&hz.to_le_bytes());
            w[14..16].copy_from_slice(&bits.to_le_bytes());
            b.extend(w);
            b.extend((setup.len() as u32).to_le_bytes());
            b.extend(*setup);
        }
        let n = b.len() as u32;
        b[..4].copy_from_slice(&n.to_le_bytes());
        b
    }

    fn table(points: &[Vec<u8>]) -> Vec<u8> {
        let mut t = vec![0; 36];
        t.push(points.len() as u8);
        points.iter().for_each(|p| t.extend(p));
        t
    }

    #[test]
    fn il_formato_migliore() {
        let four: (u16, u32, u16, &[u8]) = (4, 48_000, 32, &[4, 0, 0, 0]);
        let two: (u16, u32, u16, &[u8]) = (2, 48_000, 16, &[2, 0, 0, 1, 9, 0, 0, 0]);
        let slow: (u16, u32, u16, &[u8]) = (2, 16_000, 32, &[1, 0, 0, 0]);
        let codec = point(3, 1, 0, &[(2, 48_000, 32, &[7, 0, 0, 0])]);
        let find = |f: &[_]| Mics::find(&table(&[codec.clone(), point(2, 1, 0, f)])).map(|m| (m.ch, m.bits, m.setup));
        assert_eq!(find(&[four, slow]), Some((4, 32, vec![4])));
        assert_eq!(find(&[four, two, slow]), Some((2, 16, vec![0x0100_0002, 9])));
        assert_eq!(find(&[slow]), None);
        assert_eq!(Mics::find(&table(&[codec, point(2, 0, 0, &[four])])), None, "un'uscita non è un microfono");
        assert_eq!(Mics::find(&table(&[point(2, 1, 1, &[four])])).unwrap().index, 1);
    }

    #[test]
    fn una_tabella_rotta_non_fa_danni() {
        let t = table(&[point(2, 1, 0, &[(2, 48_000, 32, &[1; 64]), (4, 48_000, 32, &[2; 64])])]);
        for n in 0..t.len() {
            Mics::find(&t[..n]);
        }
        for i in 0..t.len() {
            for v in [0, 1, 0x7F, 0xFF] {
                let mut b = t.clone();
                b[i] = v;
                Mics::find(&b);
            }
        }
    }
}
