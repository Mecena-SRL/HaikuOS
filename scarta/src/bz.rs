//! bzip2 come lo scrive NSIS: niente intestazione né controlli, un byte solo davanti a ogni blocco.
use crate::bit::{Bit, Codici};
use alloc::vec::Vec;

pub fn apri(b: &[u8], max: usize) -> Option<Vec<u8>> {
    let (mut b, mut o) = (Bit::new(b, false), Vec::new());
    loop {
        match b.prendi(8)? {
            0x31 => blocco(&mut b, &mut o, max)?,
            0x17 => return Some(o),
            _ => return None,
        }
    }
}

fn blocco(b: &mut Bit, o: &mut Vec<u8>, max: usize) -> Option<()> {
    let inizio = b.prendi(24)?;
    // Quali byte ci sono, sedici per volta.
    let gruppi = b.prendi(16)?;
    let mut simboli: Vec<u8> = Vec::new();
    for g in (0..16).filter(|g| gruppi >> (15 - g) & 1 == 1) {
        let q = b.prendi(16)?;
        simboli.extend((0..16).filter(|i| q >> (15 - i) & 1 == 1).map(|i| (g * 16 + i) as u8));
    }
    let (tavole, scelte) = (b.prendi(3)?, b.prendi(15)?);
    let mut in_testa: Vec<usize> = (0..tavole).collect();
    let mut quale = Vec::new();
    for _ in 0..scelte {
        let mut i = 0;
        while b.prendi(1)? == 1 { i += 1; }
        let t = *in_testa.get(i)?;
        in_testa[..=i].rotate_right(1);
        quale.push(t);
    }
    let alfabeto = simboli.len() + 2;
    let mut codici = Vec::new();
    for _ in 0..tavole {
        let mut l = b.prendi(5)?;
        let mut v = Vec::new();
        for _ in 0..alfabeto {
            while b.prendi(1)? == 1 {
                l = if b.prendi(1)? == 0 { l + 1 } else { l.checked_sub(1)? };
            }
            v.push(u8::try_from(l).ok().filter(|l| (1..=20).contains(l))?);
        }
        codici.push(Codici::new(&v)?);
    }
    // Il blocco mescolato (al più 900 KB), un numero per byte: serve anche per rimetterlo in ordine.
    let (mut t, mut quanti) = (Vec::<u32>::new(), [0u32; 257]);
    let (mut di_fila, mut peso) = (0usize, 1usize);
    'tutto: for &q in &quale {
        let c = codici.get(q)?;
        for _ in 0..50 {
            let s = c.leggi(b)?;
            if s < 2 {
                di_fila += peso << s;
                peso = peso.checked_mul(2).filter(|&p| p < 1 << 21)?;
                continue;
            }
            if di_fila > 0 {
                let x = *simboli.first()?;
                if t.len() + di_fila > 900_000 { return None; }
                t.resize(t.len() + di_fila, x as u32);
                quanti[x as usize + 1] += di_fila as u32;
                (di_fila, peso) = (0, 1);
            }
            if s == alfabeto - 1 { break 'tutto; }
            simboli.get_mut(..s)?.rotate_right(1);
            t.push(simboli[0] as u32);
            quanti[simboli[0] as usize + 1] += 1;
        }
    }
    if t.len() > 900_000 { return None; }
    for i in 1..257 { quanti[i] += quanti[i - 1]; }
    for i in 0..t.len() {
        let x = (t[i] & 255) as usize;
        t[quanti[x] as usize] |= (i as u32) << 8;
        quanti[x] += 1;
    }
    let (mut p, mut uguali, mut prima) = (*t.get(inizio)?, 0, 256);
    for _ in 0..t.len() {
        p = *t.get(p as usize >> 8)?;
        let x = p & 255;
        // Dopo quattro byte uguali viene quante altre volte.
        if uguali == 4 {
            o.resize(o.len() + x as usize, prima as u8);
            (uguali, prima) = (0, 256);
        } else {
            uguali = if x == prima { uguali + 1 } else { 1 };
            prima = x;
            o.push(x as u8);
        }
        if o.len() > max { return None; }
    }
    Some(())
}

/// Un `.bz2` normale: intestazione, un segno di sei byte e un controllo davanti a ogni blocco.
pub fn intero(b: &[u8], max: usize) -> Option<Vec<u8>> {
    let (mut b, mut o) = (Bit::new(b.strip_prefix(b"BZh")?.get(1..)?, false), Vec::new());
    loop {
        let segno = (b.prendi(24)? as u64) << 24 | b.prendi(24)? as u64;
        b.prendi(16)?;
        b.prendi(16)?;
        match segno {
            0x3141_5926_5359 if b.prendi(1)? == 0 => blocco(&mut b, &mut o, max)?,
            0x1772_4538_5090 => return Some(o),
            _ => return None,
        }
    }
}
