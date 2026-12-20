//! Foto RAW in DNG (Adobe, specifica aperta 1.4): i dati del sensore Bayer così come sono, a 16 bit,
//! con il disegno dei filtri colore e la matrice del colore. Serve un sensore che dia i dati grezzi
//! (`Capacita::raw`: i telefoni sì, le webcam no).
use alloc::vec::Vec;

/// Disegno dei filtri 2×2: 0 rosso, 1 verde, 2 blu (RGGB = [0, 1, 1, 2]).
pub struct Raw<'a> {
    pub w: u32,
    pub h: u32,
    pub cfa: [u8; 4],
    pub nero: u16,
    pub bianco: u16,
    /// Da XYZ a colori della camera (D65), in decimillesimi, riga per riga.
    pub matrice: [i32; 9],
    pub modello: &'a str,
    pub dati: &'a [u16],
}

/// sRGB lineare → XYZ invertita: va bene quando il sensore non ha una sua misura.
pub const MATRICE_SRGB: [i32; 9] = [32406, -15372, -4986, -9689, 18758, 415, 557, -2040, 10570];

pub fn scrivi(r: &Raw) -> Vec<u8> {
    let n = r.w as usize * r.h as usize;
    let mut modello = r.modello.as_bytes().to_vec();
    modello.push(0);
    let srat: Vec<u8> = r.matrice.iter().flat_map(|&v| [v.to_le_bytes(), 10_000i32.to_le_bytes()].concat()).collect();
    // (etichetta, tipo, quanti, byte): 1 byte, 2 testo, 3 short, 4 long, 10 frazione con segno.
    let mut voci: Vec<(u16, u16, u32, Vec<u8>)> = alloc::vec![
        (254, 4, 1, 0u32.to_le_bytes().to_vec()),
        (256, 4, 1, r.w.to_le_bytes().to_vec()),
        (257, 4, 1, r.h.to_le_bytes().to_vec()),
        (258, 3, 1, 16u16.to_le_bytes().to_vec()),
        (259, 3, 1, 1u16.to_le_bytes().to_vec()),
        (262, 3, 1, 32803u16.to_le_bytes().to_vec()),
        (271, 2, 9, b"HaikuOS\0\0".to_vec()),
        (272, 2, modello.len() as u32, modello.clone()),
        (273, 4, 1, alloc::vec![0; 4]),
        (277, 3, 1, 1u16.to_le_bytes().to_vec()),
        (278, 4, 1, r.h.to_le_bytes().to_vec()),
        (279, 4, 1, (n as u32 * 2).to_le_bytes().to_vec()),
        (284, 3, 1, 1u16.to_le_bytes().to_vec()),
        (33421, 3, 2, [2u16.to_le_bytes(), 2u16.to_le_bytes()].concat()),
        (33422, 1, 4, r.cfa.to_vec()),
        (50706, 1, 4, alloc::vec![1, 4, 0, 0]),
        (50708, 2, modello.len() as u32, modello),
        (50714, 3, 1, r.nero.to_le_bytes().to_vec()),
        (50717, 3, 1, r.bianco.to_le_bytes().to_vec()),
        (50721, 10, 9, srat),
        (50778, 3, 1, 21u16.to_le_bytes().to_vec()),
    ];
    let extra: usize = voci.iter().map(|v| if v.3.len() > 4 { v.3.len() + v.3.len() % 2 } else { 0 }).sum();
    let dati_at = (8 + 6 + 12 * voci.len() + extra) as u32;
    voci[8].3 = dati_at.to_le_bytes().to_vec();
    let mut o = b"II*\0\x08\0\0\0".to_vec();
    o.extend_from_slice(&(voci.len() as u16).to_le_bytes());
    let (mut at, mut coda) = (8 + 6 + 12 * voci.len(), Vec::new());
    for (t, ty, c, b) in &voci {
        o.extend_from_slice(&t.to_le_bytes());
        o.extend_from_slice(&ty.to_le_bytes());
        o.extend_from_slice(&c.to_le_bytes());
        if b.len() > 4 {
            o.extend_from_slice(&(at as u32).to_le_bytes());
            coda.extend_from_slice(b);
            if b.len() % 2 == 1 {
                coda.push(0);
            }
            at += b.len() + b.len() % 2;
        } else {
            let mut w = [0u8; 4];
            w[..b.len()].copy_from_slice(b);
            o.extend_from_slice(&w);
        }
    }
    o.extend_from_slice(&[0; 4]);
    o.extend_from_slice(&coda);
    o.reserve(n * 2);
    r.dati.iter().take(n).for_each(|v| o.extend_from_slice(&v.to_le_bytes()));
    o
}
