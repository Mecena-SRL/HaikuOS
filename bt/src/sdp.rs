//! SDP (vol. 3 parte B), dalla parte di chi chiede: cosa offre un dispositivo. A chi chiede a noi risponde
//! `classic::card`.
use alloc::vec;
use alloc::vec::Vec;

/// Servizi: tastiere e simili, casse.
pub const HID: u16 = 0x1124;
pub const SINK: u16 = 0x110B;
/// Chi è: produttore e modello, coi numeri di USB se `SOURCE` è 2.
pub const PNP: u16 = 0x1200;
pub const VENDOR: u16 = 0x0201;
pub const PRODUCT: u16 = 0x0202;
pub const NUMBERS: u16 = 0x0205;
/// Il descrittore HID.
pub const DESCRIPTORS: u16 = 0x0206;

/// Un elemento: tipo (1 numero, 3 UUID, 4 testo, 6 e 7 elenchi) e contenuto, e ciò che segue.
pub fn element(b: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&h, r) = b.split_first()?;
    let (n, r) = match h & 7 {
        0 if h == 0 => (0, r),
        k @ 0..=4 => (1 << k, r),
        5 => (*r.first()? as usize, &r[1..]),
        6 => (u16::from_be_bytes(r.get(..2)?.try_into().ok()?) as usize, &r[2..]),
        _ => (u32::from_be_bytes(r.get(..4)?.try_into().ok()?) as usize, &r[4..]),
    };
    Some((h >> 3, r.get(..n)?, &r[n..]))
}

/// Gli elementi di un elenco.
fn list(mut b: &[u8]) -> impl Iterator<Item = (u8, &[u8])> {
    core::iter::from_fn(move || {
        let (t, d, r) = element(b)?;
        b = r;
        Some((t, d))
    })
}

fn num(d: &[u8]) -> u32 {
    d.iter().take(4).fold(0, |a, &x| a << 8 | x as u32)
}

/// Il valore dell'attributo `id` nel primo servizio che ce l'ha: tipo e contenuto.
pub fn attribute(answer: &[u8], id: u16) -> Option<(u8, &[u8])> {
    let (6, all, _) = element(answer)? else { return None };
    list(all).filter(|s| s.0 == 6).find_map(|s| {
        let mut l = list(s.1);
        while let (Some(k), Some(v)) = (l.next(), l.next()) {
            if k.0 == 1 && num(k.1) == id as u32 {
                return Some(v);
            }
        }
        None
    })
}

/// Produttore e modello, se sono numeri di USB.
pub fn who(answer: &[u8]) -> Option<(u16, u16)> {
    let n = |id| attribute(answer, id).filter(|v| v.0 == 1).map(|v| num(v.1) as u16);
    (n(NUMBERS) == Some(2)).then_some((n(VENDOR)?, n(PRODUCT)?))
}

/// Il descrittore dei rapporti (0x22) nell'attributo `DESCRIPTORS`.
pub fn descriptor(answer: &[u8]) -> Option<&[u8]> {
    let (6, v) = attribute(answer, DESCRIPTORS)? else { return None };
    list(v).filter(|x| x.0 == 6).find_map(|x| {
        let mut l = list(x.1);
        (num(l.next()?.1) == 0x22).then_some(())?;
        l.next().filter(|d| d.0 == 4).map(|d| d.1)
    })
}

/// Domanda: gli attributi `ids` dei servizi `uuid`; `more` è il segno di dove si era arrivati.
pub fn ask(tid: u16, uuid: u16, ids: &[u16], more: &[u8]) -> Vec<u8> {
    let mut a = Vec::new();
    ids.iter().for_each(|i| a.extend_from_slice(&u16v(*i)));
    let body = [&seq(&[uuid16(uuid)])[..], &[4, 0], &seq(&[a]), &[more.len() as u8], more].concat();
    pdu(6, tid, &body)
}

/// Risposta alla domanda `tid`: il pezzo, e il segno per il prossimo (vuoto: finito).
pub fn part(tid: u16, m: &[u8]) -> Option<(&[u8], &[u8])> {
    let n = u16::from_be_bytes(m.get(5..7)?.try_into().ok()?) as usize;
    (m[0] == 7 && m[1..3] == tid.to_be_bytes()).then_some(())?;
    let c = m.get(7 + n..)?;
    Some((&m[7..7 + n], c.get(1..1 + *c.first()? as usize)?))
}

fn pdu(op: u8, tid: u16, body: &[u8]) -> Vec<u8> {
    [&[op], &tid.to_be_bytes()[..], &(body.len() as u16).to_be_bytes(), body].concat()
}

fn u16v(v: u16) -> Vec<u8> {
    vec![9, (v >> 8) as u8, v as u8]
}

fn uuid16(v: u16) -> Vec<u8> {
    vec![0x19, (v >> 8) as u8, v as u8]
}

fn seq(v: &[Vec<u8>]) -> Vec<u8> {
    let b = v.concat();
    [&[0x36], &(b.len() as u16).to_be_bytes()[..], &b].concat()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classic::card;

    const SOURCE: u16 = 0x110A;

    #[test]
    fn si_chiede_e_si_risponde() {
        // La stessa domanda a noi stessi, a pezzi piccoli.
        let (mut got, mut more) = (Vec::new(), Vec::new());
        for _ in 0..100 {
            let m = card(&ask(7, SOURCE, &[4, 0x0311], &more), 48).unwrap();
            assert!(m.len() <= 48);
            let (p, c) = part(7, &m).unwrap();
            got.extend_from_slice(p);
            more = c.to_vec();
            if more.is_empty() {
                break;
            }
        }
        assert_eq!(attribute(&got, 0x0311), Some((1, &[0, 1][..])));
        assert_eq!(attribute(&got, 4).unwrap().1[..8], [0x35, 6, 0x19, 1, 0, 9, 0, 0x19]);
        assert_eq!(attribute(&got, 1), None);
        // Un servizio che non abbiamo: elenco vuoto.
        let m = card(&ask(8, HID, &[4], &[]), 48).unwrap();
        assert_eq!(part(8, &m).unwrap(), (&[0x35, 0][..], &[][..]));
        assert!(part(9, &m).is_none());
        let d = seq(&[seq(&[u16v(DESCRIPTORS), seq(&[seq(&[vec![8, 0x22], vec![0x25, 3, 1, 2, 3]])])])]);
        assert_eq!(descriptor(&d), Some(&[1, 2, 3][..]));
    }
}
