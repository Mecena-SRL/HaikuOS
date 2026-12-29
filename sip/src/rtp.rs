//! La voce: G.711 (A-law e µ-law, 8 kHz) in pacchetti RTP da 20 ms, e i toni dei tasti (RFC 4733).
use alloc::vec::Vec;

/// Campioni di un pacchetto da 20 ms.
pub const PASSO: usize = 160;

/// Codice G.711: `a` = A-law (Europa), se no µ-law.
pub fn comprimi(x: i16, a: bool) -> u8 {
    let (segno, mut m) = if x < 0 { (0x80, -(x as i32 + a as i32)) } else { (0, x as i32) };
    if !a {
        m = m.min(32_635) + 0x84;
        let e = 31 - (m as u32).leading_zeros() as i32 - 7;
        return !(segno | (e << 4) as u8 | (m >> (e + 3) & 15) as u8);
    }
    let m = m >> 3;
    let e = if m < 32 { 0 } else { 31 - (m as u32).leading_zeros() as i32 - 4 };
    (segno ^ 0x80 | (e << 4) as u8 | (m >> e.max(1) & 15) as u8) ^ 0x55
}

pub fn espandi(c: u8, a: bool) -> i16 {
    if !a {
        let c = !c;
        let m = (((c & 15) as i32) << 3) + 0x84 << (c >> 4 & 7);
        return if c & 0x80 != 0 { 0x84 - m } else { m - 0x84 } as i16;
    }
    let c = c ^ 0x55;
    let (e, f) = (c >> 4 & 7, ((c & 15) as i32) << 4);
    let m = if e == 0 { f + 8 } else { (f + 0x108) << (e - 1) };
    (if c & 0x80 != 0 { m } else { -m }) as i16
}

/// Quel che si manda: numero di pacchetto e orologio dei campioni.
#[derive(Default)]
pub struct Rtp {
    seq: u16,
    ts: u32,
    ssrc: u32,
}

impl Rtp {
    pub fn new(seme: u32) -> Rtp {
        Rtp { seq: seme as u16, ts: seme.rotate_left(8), ssrc: seme }
    }

    fn testa(&mut self, tipo: u8, ts: u32) -> Vec<u8> {
        self.seq = self.seq.wrapping_add(1);
        let mut p = alloc::vec![0x80, tipo];
        p.extend_from_slice(&self.seq.to_be_bytes());
        p.extend_from_slice(&ts.to_be_bytes());
        p.extend_from_slice(&self.ssrc.to_be_bytes());
        p
    }

    /// 20 ms di voce (`PASSO` campioni).
    pub fn voce(&mut self, s: &[i16], a: bool) -> Vec<u8> {
        let mut p = self.testa(if a { 8 } else { 0 }, self.ts);
        p.extend(s.iter().map(|&x| comprimi(x, a)));
        self.ts = self.ts.wrapping_add(s.len() as u32);
        p
    }

    /// Il tono di un tasto, tutto insieme: l'avvio, la durata e tre volte la fine (se uno si perde).
    pub fn tono(&mut self, c: char, tipo: u8) -> Vec<Vec<u8>> {
        let Some(e) = "0123456789*#".find(c) else { return Vec::new() };
        let ts = self.ts;
        self.ts = self.ts.wrapping_add(8 * PASSO as u32);
        (1..=7u16)
            .map(|k| {
                let mut p = self.testa(tipo | if k == 1 { 0x80 } else { 0 }, ts);
                let d = k.min(5) * PASSO as u16;
                p.extend([e as u8, if k >= 5 { 0x8A } else { 10 }, (d >> 8) as u8, d as u8]);
                p
            })
            .collect()
    }
}

/// I campioni di un pacchetto G.711 arrivato; `None` per tutto il resto.
pub fn ascolta(p: &[u8]) -> Option<Vec<i16>> {
    if p.len() < 12 || p[0] >> 6 != 2 {
        return None;
    }
    let a = match p[1] & 0x7F {
        0 => false,
        8 => true,
        _ => return None,
    };
    let mut da = 12 + 4 * (p[0] & 15) as usize;
    if p[0] & 0x10 != 0 {
        da += 4 + 4 * u16::from_be_bytes([*p.get(da + 2)?, *p.get(da + 3)?]) as usize;
    }
    let fine = p.len().checked_sub(if p[0] & 0x20 != 0 { p[p.len() - 1] as usize } else { 0 })?;
    Some(p.get(da..fine)?.iter().map(|&c| espandi(c, a)).collect())
}
