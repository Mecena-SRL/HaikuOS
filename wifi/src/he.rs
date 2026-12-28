//! 802.11ax (Wi-Fi 6): cosa dichiara l'AP negli elementi 35 (capacità), 36 (funzionamento) e 38
//! (attese per chi trasmette su invito), e il nostro elemento. Campi dalla norma 802.11ax-2021.

/// Capacità di base: 6 byte per il MAC, 11 per la radio.
pub type Base = [u8; 17];

/// Un AP 802.11ax.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct He {
    pub mac: [u8; 6],
    pub phy: [u8; 11],
    /// MCS che l'AP riceve fino a 80 MHz, un bit l'uno, per primo e secondo flusso.
    pub mcs: [u16; 2],
    /// Da quale modulazione vuole una coda di 8 e di 16 µs, per flussi (1, 2) e larghezza (20, 40, 80,
    /// 160 MHz). 0 = BPSK … 5 = 1024-QAM, 7 = mai.
    pub pad: [[[u8; 2]; 4]; 2],
    /// Colore della rete, 0 se spento.
    pub color: u8,
    /// L'AP accetta trame a portata lunga, su 20 MHz.
    pub far: bool,
    /// Coda delle risposte su invito (4 µs) e durata oltre cui chiedere il permesso (32 µs, 1023 = mai).
    pub tail: u8,
    pub rts: u16,
    /// Attese dopo una trasmissione su invito, per BE, BK, VI, VO: AIFSN, finestre, tempo.
    pub waits: Option<[[u8; 3]; 4]>,
}

/// MCS di una mappa HE per il flusso `n`: 0-7, 0-9, 0-11 o niente.
fn mcs(map: u16, n: usize) -> u16 {
    [0xff, 0x3ff, 0xfff, 0][(map >> (2 * n) & 3) as usize]
}

fn bits(b: &[u8], at: usize) -> Option<u8> {
    let pair = [*b.get(at / 8)?, b.get(at / 8 + 1).copied().unwrap_or(0)];
    Some((u16::from_le_bytes(pair) >> (at % 8)) as u8 & 7)
}

impl He {
    /// Dai corpi degli elementi 35, 36 e 38, già senza il numero.
    pub fn parse(cap: &[u8], op: &[u8], waits: Option<&[u8]>) -> Option<He> {
        let (mac, phy) = (cap.get(..6)?, cap.get(6..17)?);
        let map = u16::from_le_bytes([*cap.get(17)?, *cap.get(18)?]);
        cap.get(20)?;
        let mut h = He { mac: mac.try_into().ok()?, phy: phy.try_into().ok()?, mcs: [mcs(map, 0), mcs(map, 1)], ..He::default() };
        if h.mcs[0] == 0 {
            return None;
        }
        // Dopo le mappe a 80 MHz quelle a 160 e 80+80, se dichiarati; poi la tabella delle code.
        let table = cap.get(21 + 4 * (phy[0] >> 3 & 1) as usize + 4 * (phy[0] >> 4 & 1) as usize..);
        h.pad = match (phy[6] >> 7 != 0, phy[9] >> 6) {
            (true, _) => Self::table(table?)?,
            (_, 0) => [[[7, 7]; 4]; 2],
            (_, 1) => [[[0, 7]; 4]; 2],
            _ => [[[7, 0]; 4]; 2],
        };
        let p = u32::from_le_bytes([*op.first()?, *op.get(1)?, *op.get(2)?, 0]);
        let color = *op.get(3)?;
        op.get(5)?;
        h.color = if color >> 7 != 0 { 0 } else { color & 0x3f };
        (h.tail, h.rts) = ((p & 7) as u8, (p >> 4 & 0x3ff) as u16);
        h.far = p >> 16 & 1 == 0;
        h.waits = waits.filter(|w| w.len() >= 13).map(|w| [1, 4, 7, 10].map(|i| [w[i], w[i + 1], w[i + 2]]));
        Some(h)
    }

    fn table(t: &[u8]) -> Option<[[[u8; 2]; 4]; 2]> {
        let (streams, widths) = ((t.first()? & 7) as usize + 1, t[0] >> 3 & 0xf);
        // Dove l'AP tace si tiene la coda lunga: vale sempre.
        let mut r = [[[7, 0]; 4]; 2];
        let mut at = 7;
        for n in 0..streams {
            for w in (0..4).filter(|w| widths >> w & 1 != 0) {
                let (long, short) = (bits(t, at)?, bits(t, at + 3)?);
                at += 6;
                if let Some(r) = r.get_mut(n) {
                    r[w] = [short, long];
                }
            }
        }
        Some(r)
    }

    /// Esponente da sommare alla misura dei gruppi di 802.11n o ac.
    pub fn group(&self) -> u8 {
        self.mac[3] >> 3 & 3
    }
    /// Canali larghi 40 e 80 MHz a 5 GHz.
    pub fn wide(&self) -> bool {
        self.phy[0] & 4 != 0
    }
    pub fn ldpc(&self) -> bool {
        self.phy[1] & 0x20 != 0
    }
    pub fn stbc(&self) -> bool {
        self.phy[2] & 8 != 0
    }
    /// Riceve con due portanti uguali (più lontano, più lento).
    pub fn dcm(&self) -> bool {
        self.phy[3] & 0x18 != 0
    }
}

/// Il nostro elemento: capacità della scheda e MCS 0-11 per uno o due flussi, fino a 80 MHz.
pub fn element(base: &Base, streams: u8) -> [u8; 24] {
    let mut e = [0u8; 24];
    (e[0], e[1], e[2]) = (255, 22, 35);
    e[3..20].copy_from_slice(base);
    let map: u16 = if streams > 1 { 0xfffa } else { 0xfffe };
    e[20..22].copy_from_slice(&map.to_le_bytes());
    e[22..].copy_from_slice(&map.to_le_bytes());
    e
}
