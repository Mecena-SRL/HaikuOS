//! Controller di gioco HID (gamepad e joystick): dai report ai tasti che il sistema capisce già, così
//! funziona in ogni app. Croce e leva → frecce, i primi due pulsanti → Invio, i due dopo e Start → Esc,
//! i dorsali → Spazio. I controller Xbox non sono HID e restano fuori.
use haiku_hid::Field;

use crate::hid::bits;

/// Tasti in set 1 (bit 7 = prefisso E0), nell'ordine dei bit di [`Pad::tasti`].
pub const TASTI: [u8; 7] = [0xC8, 0xD0, 0xCB, 0xCD, 0x1C, 0x01, 0x39];
const SU: u8 = 1;
const GIU: u8 = 2;
const SINISTRA: u8 = 4;
const DESTRA: u8 = 8;
const OK: u8 = 16;
const ESC: u8 = 32;
const SPAZIO: u8 = 64;

/// Il descrittore dice «joystick» o «gamepad» (pagina desktop, usage 4 o 5).
pub fn e_un_pad(desc: &[u8]) -> bool {
    matches!(desc, [0x05, 0x01, 0x09, 0x04 | 0x05, ..])
}

/// I tasti tenuti secondo il report `r` (un bit per voce di [`TASTI`]); `None` se non è un report coi comandi.
pub fn tasti(campi: &[Field], r: &[u8]) -> Option<u8> {
    let (mut t, mut visto) = (0, false);
    for f in campi.iter().filter(|f| f.input && !f.constant && f.variable && (1..=32).contains(&f.size)) {
        // Col report ID il primo byte dice quale report è, e i bit si contano dopo.
        let dati = match f.report_id {
            0 => r,
            id if r.first() == Some(&id) => &r[1..],
            _ => continue,
        };
        for k in 0..f.count.min(32) {
            let Some(v) = bits(dati, f.bit + k * f.size, f.size as u8) else { break };
            let u = f.usage_at(k);
            // I pulsanti sono dichiarati dal primo all'ultimo: il numero è il posto nel campo.
            if f.usage_page == 9 {
                visto = true;
                if v != 0 {
                    t |= match k + 1 {
                        1 | 2 => OK,
                        3 | 4 | 9..=10 => ESC,
                        5..=8 => SPAZIO,
                        _ => 0,
                    };
                }
                continue;
            }
            let min = f.logical_min as i64;
            let max = if f.logical_max as i64 > min { f.logical_max as i64 } else { (1i64 << f.size) - 1 };
            let v = if min < 0 { ((v << (32 - f.size)) as i32 >> (32 - f.size)) as i64 } else { v as i64 };
            match (f.usage_page, u) {
                // Croce a cappello: 0 è in su, poi in senso orario; fuori misura è al centro.
                (1, 0x39) if (min..=max).contains(&v) => {
                    const OTTO: [u8; 8] = [SU, SU | DESTRA, DESTRA, GIU | DESTRA, GIU, GIU | SINISTRA, SINISTRA, SU | SINISTRA];
                    t |= OTTO.get((v - min) as usize).copied().unwrap_or(0);
                }
                (1, 0x30 | 0x31) => {
                    let quarto = (max - min) / 4;
                    let (meno, piu) = if u == 0x30 { (SINISTRA, DESTRA) } else { (SU, GIU) };
                    t |= if v < min + quarto { meno } else if v > max - quarto { piu } else { 0 };
                }
                _ => {}
            }
        }
    }
    visto.then_some(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// X, Y (0..255), cappello (0..7) e 10 pulsanti.
    const DESC: [u8; 55] = [
        0x05, 0x01, 0x09, 0x05, 0xA1, 0x01, 0x09, 0x30, 0x09, 0x31, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x95,
        0x02, 0x81, 0x02, 0x09, 0x39, 0x25, 0x07, 0x75, 0x04, 0x95, 0x01, 0x81, 0x42, 0x05, 0x09, 0x19, 0x01, 0x29,
        0x0A, 0x25, 0x01, 0x75, 0x01, 0x95, 0x0A, 0x81, 0x02, 0x75, 0x02, 0x95, 0x01, 0x81, 0x01, 0xC0, 0, 0, 0,
    ];

    #[test]
    fn leva_cappello_e_pulsanti() {
        assert!(e_un_pad(&DESC) && !e_un_pad(&[0x05, 0x01, 0x09, 0x02]));
        let mut f = [Field::default(); 8];
        let n = haiku_hid::parse(&DESC[..52], &mut f).unwrap();
        let f = &f[..n];
        // Al centro, cappello fuori misura: niente.
        assert_eq!(tasti(f, &[128, 128, 0x08, 0]), Some(0));
        // Leva a sinistra, cappello in alto, pulsante 1.
        assert_eq!(tasti(f, &[0, 128, 0x10, 0]), Some(SINISTRA | SU | OK));
        // Leva in basso, cappello a destra, pulsanti 3 e 5.
        assert_eq!(tasti(f, &[128, 255, 0x42 | 0x00, 0x01]), Some(GIU | DESTRA | ESC | SPAZIO));
    }
}
