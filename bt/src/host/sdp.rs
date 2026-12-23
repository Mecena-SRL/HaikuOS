//! SDP (vol. 3 parte B): si legge cosa offre un dispositivo, e si risponde a chi chiede cosa offriamo noi (il
//! suono del computer e i suoi comandi).
use alloc::vec;
use alloc::vec::Vec;

/// Servizi: tastiere e simili, casse, sorgente di suono, comandi (chi li riceve e chi li manda).
pub const HID: u16 = 0x1124;
pub const SINK: u16 = 0x110B;
const SOURCE: u16 = 0x110A;
const TARGET: u16 = 0x110C;
const REMOTE: u16 = 0x110E;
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

/// I nostri servizi: attributi in ordine, e tutti i nomi per cui si trovano.
fn records() -> [(Vec<(u16, Vec<u8>)>, [u16; 6]); 3] {
    // Nome, canale e protocollo sotto (con la versione), profilo, cosa sa fare.
    let one = |n: u8, class: u16, psm: u16, proto: (u16, u16), profile: (u16, u16)| {
        let v = vec![
            (0, vec![0x0A, 0, 1, 0, n]),
            (1, seq(&[uuid16(class)])),
            (4, seq(&[seq(&[uuid16(0x0100), u16v(psm)]), seq(&[uuid16(proto.0), u16v(proto.1)])])),
            (5, seq(&[uuid16(0x1002)])),
            (9, seq(&[seq(&[uuid16(profile.0), u16v(profile.1)])])),
            (0x0311, u16v(1)),
        ];
        (v, [class, 0x0100, proto.0, 0x1002, profile.0, class])
    };
    [one(1, SOURCE, 0x19, (0x0019, 0x0103), (0x110D, 0x0103)), one(2, TARGET, 0x17, (0x0017, 0x0104), (0x110E, 0x0105)), one(3, REMOTE, 0x17, (0x0017, 0x0104), (0x110E, 0x0105))]
}

/// La risposta a una domanda, in al più `mtu` byte.
pub fn answer(m: &[u8], mtu: usize) -> Option<Vec<u8>> {
    let (op, tid) = (*m.first()?, u16::from_be_bytes(m.get(1..3)?.try_into().ok()?));
    let wrong = |e: u8| Some(pdu(1, tid, &[0, e]));
    let body = m.get(5..)?;
    let recs = records();
    // Chi: per nome (tutti quelli chiesti) o per numero.
    let (hit, rest): (Vec<usize>, _) = if op == 4 {
        let n = u32::from_be_bytes(body.get(..4)?.try_into().ok()?).wrapping_sub(0x10001);
        if n > 2 {
            return wrong(2);
        }
        (vec![n as usize], &body[4..])
    } else {
        let Some((6, want, rest)) = element(body) else { return wrong(3) };
        // Un nome da 16 byte vale come uno corto se è della famiglia Bluetooth.
        let ids: Vec<u32> = list(want).filter(|u| u.0 == 3).map(|u| if u.1.len() == 16 && u.1[4..] != [0, 0, 0x10, 0, 0x80, 0, 0, 0x80, 0x5F, 0x9B, 0x34, 0xFB] { 0 } else { num(u.1) }).collect();
        ((0..3).filter(|&k| ids.iter().all(|i| recs[k].1.iter().any(|x| *x as u32 == *i))).collect(), rest)
    };
    let max = u16::from_be_bytes(rest.get(..2)?.try_into().ok()?) as usize;
    let rest = &rest[2..];
    if op == 2 {
        let v: Vec<u8> = hit.iter().take(max).flat_map(|&k| [0, 1, 0, k as u8 + 1]).collect();
        let n = [0, (v.len() / 4) as u8];
        return Some(pdu(3, tid, &[&n[..], &n, &v, &[0]].concat()));
    }
    if op != 4 && op != 6 {
        return wrong(3);
    }
    let Some((6, ids, more)) = element(rest) else { return wrong(3) };
    let ids: Vec<(u32, u32)> = list(ids).map(|i| if i.1.len() == 4 { (num(i.1) >> 16, num(i.1) & 0xFFFF) } else { (num(i.1), num(i.1)) }).collect();
    let recs: Vec<Vec<u8>> = hit
        .iter()
        .map(|&k| {
            let v = recs[k].0.iter().filter(|a| ids.iter().any(|i| (i.0..=i.1).contains(&(a.0 as u32))));
            seq(&v.map(|a| [u16v(a.0), a.1.clone()].concat()).collect::<Vec<_>>())
        })
        .collect();
    let all = if op == 4 { recs.concat() } else { seq(&recs) };
    // Da dove si riparte: due byte.
    let at = match more {
        [2, a, b, ..] => u16::from_be_bytes([*a, *b]) as usize,
        _ => 0,
    };
    let Some(left) = all.get(at..) else { return wrong(5) };
    let n = left.len().min(max.max(7)).min(mtu.saturating_sub(10).max(7));
    let next = ((at + n) as u16).to_be_bytes();
    let tail = if n < left.len() { &[2, next[0], next[1]][..] } else { &[0] };
    Some(pdu(op + 1, tid, &[&(n as u16).to_be_bytes()[..], &left[..n], tail].concat()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn si_chiede_e_si_risponde() {
        // La stessa domanda a noi stessi, a pezzi piccoli.
        let (mut got, mut more) = (Vec::new(), Vec::new());
        for _ in 0..100 {
            let m = answer(&ask(7, SOURCE, &[4, 0x0311], &more), 48).unwrap();
            assert!(m.len() <= 48);
            let (p, c) = part(7, &m).unwrap();
            got.extend_from_slice(p);
            more = c.to_vec();
            if more.is_empty() {
                break;
            }
        }
        assert_eq!(attribute(&got, 0x0311), Some((1, &[0, 1][..])));
        assert_eq!(attribute(&got, 4).unwrap().1[..8], [0x36, 0, 6, 0x19, 1, 0, 9, 0]);
        assert_eq!(attribute(&got, 1), None);
        // Un servizio che non abbiamo: elenco vuoto.
        let m = answer(&ask(8, HID, &[4], &[]), 48).unwrap();
        assert_eq!(part(8, &m).unwrap(), (&[0x36, 0, 0][..], &[][..]));
        assert!(part(9, &m).is_none());
        let d = seq(&[seq(&[u16v(DESCRIPTORS), seq(&[seq(&[vec![8, 0x22], vec![0x25, 3, 1, 2, 3]])])])]);
        assert_eq!(descriptor(&d), Some(&[1, 2, 3][..]));
    }
}
