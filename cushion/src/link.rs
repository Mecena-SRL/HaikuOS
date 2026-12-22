//! Socket netlink: a chi guarda le schede di rete o l'arrivo di una chiavetta si risponde come farebbe un computer con una
//! scheda sola. Gli avvisi di hardware nuovo non arrivano mai.
use super::sys::{le, pack};
use super::*;

/// Un pezzo: lunghezza, tipo, dati, fino al prossimo multiplo di quattro.
fn attr(kind: u64, b: &[u8]) -> Vec<u8> {
    let mut v = [pack(&[(4 + b.len() as u64, 2), (kind, 2)]), b.to_vec()].concat();
    v.resize(v.len().next_multiple_of(4), 0);
    v
}

/// Indirizzo del computer nella sua rete, quello che dice anche `getsockname`, e del router.
pub(crate) const ME: [u8; 4] = [10, 0, 0, 1];
const GATE: [u8; 4] = [10, 0, 0, 254];

/// Le risposte alle domande in `b`, tutte in un messaggio. `net`: il programma ha la rete.
pub(crate) fn answer(mut b: &[u8], pid: u32, net: bool) -> Vec<u8> {
    let mut o = Vec::new();
    while b.len() >= 16 {
        let (len, kind, flags, seq) = (le(b, 0, 4) as usize, le(b, 4, 2), le(b, 6, 2), le(b, 8, 4));
        let mut put = |kind: u64, body: Vec<u8>| {
            o.extend(pack(&[(16 + body.len() as u64, 4), (kind, 2), (2, 2), (seq, 4), (pid as u64, 4)]));
            o.extend(body);
        };
        let cards = 1 + net as usize;
        match kind {
            // Le schede: `lo` e `eth0`.
            18 => {
                for (k, (kind, flags, name)) in [(772, 0x10049, "lo\0"), (1, 0x11043, "eth0\0")].into_iter().enumerate().take(cards) {
                    let mac: &[u8] = if k == 0 { &[0; 6] } else { &[2, 0, 0, 0, 0, 1] };
                    put(16, [pack(&[(0, 2), (kind, 2), (k as u64 + 1, 4), (flags, 4), (0, 4)]), attr(3, name.as_bytes()), attr(4, &1500u32.to_le_bytes()), attr(1, mac)].concat());
                }
            }
            // I loro indirizzi.
            22 => {
                for (k, (ip, bits, scope, name)) in [([127, 0, 0, 1], 8, 254, "lo\0"), (ME, 24, 0, "eth0\0")].into_iter().enumerate().take(cards) {
                    put(20, [pack(&[(2, 1), (bits, 1), (128, 1), (scope, 1), (k as u64 + 1, 4)]), attr(1, &ip), attr(2, &ip), attr(3, name.as_bytes())].concat());
                }
            }
            // La strada per tutto il resto.
            26 if net => put(24, [pack(&[(2, 1), (0, 3), (254, 1), (3, 1), (0, 1), (1, 1), (0, 4)]), attr(5, &GATE), attr(4, &2u32.to_le_bytes())].concat()),
            _ => {}
        }
        if flags & 0x300 != 0 {
            put(3, vec![0; 4]);
        } else if flags & 4 != 0 || !matches!(kind, 18 | 22 | 26) {
            // Una modifica: non si può.
            put(2, [(-(EPERM as i32)).to_le_bytes().to_vec(), b[..16].to_vec()].concat());
        }
        b = &b[len.max(16).next_multiple_of(4).min(b.len())..];
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schede_e_indirizzi() {
        let ask = |kind| pack(&[(20, 4), (kind, 2), (0x301, 2), (7, 4), (0, 4), (0, 4)]);
        let kinds = |b: &[u8]| {
            let (mut at, mut v) = (0, Vec::new());
            while at < b.len() {
                assert_eq!((le(b, at + 8, 4), le(b, at + 12, 4)), (7, 5));
                v.push(le(b, at + 4, 2));
                at += le(b, at, 4) as usize;
            }
            assert_eq!(at, b.len());
            v
        };
        assert_eq!(kinds(&answer(&ask(18), 5, true)), [16, 16, 3]);
        let a = answer(&ask(22), 5, true);
        assert_eq!(kinds(&a), [20, 20, 3]);
        assert!(a.windows(8).any(|w| w == [8, 0, 2, 0, 10, 0, 0, 1]));
        assert_eq!(kinds(&answer(&ask(26), 5, true)), [24, 3]);
        // Senza rete c'è solo il computer.
        assert_eq!(kinds(&answer(&ask(18), 5, false)), [16, 3]);
        assert_eq!(kinds(&answer(&ask(26), 5, false)), [3]);
        assert!(answer(&[255; 15], 5, true).is_empty());
    }
}
