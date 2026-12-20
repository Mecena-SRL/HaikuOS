//! Strumenti sull'immagine viva, a interi e in una passata (640×480 in pochi millisecondi):
//! istogramma, falsi colori, zebra, peaking del fuoco e forma d'onda. Lavora sui pixel 0xAARRGGBB
//! del fotogramma prima che chi ospita lo disegni.
use alloc::vec;

/// Quali strumenti: zebra (soglia in %, 0 = spenta), peaking, falsi colori, forma d'onda.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Strumenti {
    pub zebra: u8,
    pub peaking: bool,
    pub falsi: bool,
    pub onda: bool,
}

fn luma(p: u32) -> u32 {
    ((p >> 16 & 0xFF) * 77 + (p >> 8 & 0xFF) * 150 + (p & 0xFF) * 29) >> 8
}

/// Falsi colori come sui monitor da cinema: viola sotto, blu ombre, verde il grigio medio,
/// rosa la pelle, giallo quasi bruciato, rosso bruciato; il resto in grigio.
fn falso(y: u32) -> u32 {
    let c = match y * 100 / 255 {
        0..=2 => 0x7A2BBF,
        3..=10 => 0x2B59E8,
        38..=42 => 0x2EA043,
        52..=56 => 0xF08FB0,
        97..=98 => 0xF2C12E,
        99.. => 0xE5322D,
        _ => y * 0x010101,
    };
    0xFF00_0000 | c
}

/// Applica gli strumenti e torna l'istogramma (32 colonne, la più alta = 255).
pub fn elabora(px: &mut [u32], w: usize, h: usize, s: Strumenti) -> [u8; 32] {
    let mut conta = [0u32; 32];
    let soglia = s.zebra as u32 * 255 / 100;
    let hh = h / 3;
    let mut onda = vec![0u8; if s.onda { w * hh } else { 0 }];
    let mut sopra = vec![0u32; w];
    for y in 0..h {
        let riga = &mut px[y * w..(y + 1) * w];
        let mut prima = 0;
        for x in 0..w {
            let p = riga[x];
            let l = luma(p);
            conta[(l >> 3) as usize] += 1;
            if s.onda && y % 2 == 0 {
                let i = (hh - 1 - (l as usize * hh / 256)) * w + x;
                onda[i] = onda[i].saturating_add(24);
            }
            let bordo = x > 0 && y > 0 && l.abs_diff(prima) + l.abs_diff(sopra[x]) > 48;
            (prima, sopra[x]) = (l, l);
            let mut q = if s.falsi { falso(l) } else { p };
            if soglia > 0 && l >= soglia && (x + y) / 4 % 2 == 0 {
                q = 0xFF00_0000;
            }
            if s.peaking && bordo {
                q = 0xFF33_C8F5;
            }
            riga[x] = q;
        }
    }
    if s.onda {
        // Il terzo in basso, scurito, con la luminosità di ogni colonna in verde.
        for (i, &v) in onda.iter().enumerate() {
            let p = &mut px[(h - hh) * w + i];
            let d = (*p >> 1) & 0x7F7F7F;
            let g = (v as u32 * 2).min(255).max(d >> 8 & 0xFF);
            *p = 0xFF00_0000 | (d & 0x7F007F) | g << 8;
        }
    }
    let max = conta.iter().copied().max().unwrap_or(1).max(1);
    core::array::from_fn(|i| (conta[i] * 255 / max) as u8)
}
