//! Che cosa sa suonare un monitor o una TV in HDMI o DisplayPort, e che cosa gli si manda insieme al suono. La scheda
//! video chiede al monitor e lo scrive nella scheda audio in una tabella (ELD, specifica Intel HDA 1.0a, 7.3.3.34);
//! formati, casse e avvisi sono quelli di CTA-861.

use alloc::string::String;

use crate::fmt::Fmt;
use crate::hal::{rates, Port};

/// Il posto nel cavo di ogni canale nostro (davanti, centro, bassi, dietro, lati). In 7.1 il cavo chiama «dietro» i lati.
const PLACES: [(u8, u8, &[u8]); 4] = [
    // Casse che servono, disposizione, posti.
    (0, 0, &[0, 1]),
    (1 << 3, 0x08, &[0, 1, 4, 5]),
    (0b1110, 0x0B, &[0, 1, 3, 2, 4, 5]),
    (0b100_1110, 0x13, &[0, 1, 3, 2, 6, 7, 4, 5]),
];

/// Il monitor, visto dalla scheda audio.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Eld {
    pub name: String,
    pub dp: bool,
    /// Canali (come `Port::ch`), frequenze (bit di `RATES`), e se accetta più di 16 bit.
    ch: u32,
    rates: u16,
    deep: bool,
}

impl Eld {
    /// `None` = la tabella non c'è, è rotta, o il monitor non accetta suono normale.
    pub fn parse(b: &[u8]) -> Option<Eld> {
        let (ver, len) = (b.first()? >> 3, 4 + 4 * *b.get(2)? as usize);
        let b = b.get(..len.min(b.len())).filter(|b| ver == 2 && b.len() >= 20)?;
        let name = b.get(20..20 + (b[4] & 0x1F) as usize)?;
        let speakers = b[7];
        // Tre byte per formato; il numero 1 è il suono non compresso, gli altri non si mandano.
        let pcm = || b[20 + name.len()..].chunks_exact(3).take((b[5] >> 4) as usize).filter(|s| s[0] >> 3 & 15 == 1);
        let hz = |s: &[u8]| {
            const HZ: [u32; 7] = [32_000, 44_100, 48_000, 88_200, 96_000, 176_400, 192_000];
            HZ.iter().enumerate().filter(|(i, _)| s[1] >> i & 1 != 0).fold(0, |m, (_, hz)| m | rates(&[*hz]))
        };
        let most = pcm().map(|s| (s[0] & 7) + 1).max()?;
        // Le frequenze buone con ogni numero di canali; se non ce n'è una, si resta a due canali.
        let common = pcm().fold(!0, |m, s| m & hz(s));
        let (most, rates) = if common != 0 { (most, common) } else { (2, pcm().map(hz).max()?) };
        let fits = |p: &&(u8, u8, &[u8])| p.0 & !speakers == 0 && p.2.len() <= most as usize;
        let ch = PLACES.iter().filter(fits).fold(0, |m, p| m | 1 << (p.2.len() - 1));
        let name = name.iter().map(|c| if c.is_ascii_graphic() { *c as char } else { ' ' }).collect::<String>().trim().into();
        (ch != 0 && rates != 0).then_some(Eld { name, dp: b[5] >> 2 & 3 == 1, ch, rates, deep: pcm().all(|s| s[2] & 6 != 0) })
    }

    /// Ciò che sente chiunque suoni, quando la scheda dice che c'è un monitor ma non che cosa accetta: due canali.
    pub fn least() -> Eld {
        Eld { ch: 0b10, rates: rates(&[32_000, 44_100, 48_000]), ..Eld::default() }
    }

    /// Restringe la porta, che dice che cosa sa fare la scheda, a ciò che il monitor accetta.
    pub fn limit(&self, p: &mut Port) {
        let rates = p.rates & self.rates;
        let fmts = if self.deep { p.fmts } else { p.fmts & Fmt::S16.bit() };
        (p.ch, p.rates, p.fmts) = (self.ch, if rates != 0 { rates } else { p.rates }, if fmts != 0 { fmts } else { p.fmts });
    }

    /// L'avviso che accompagna il suono: quanti canali, e per quali casse.
    pub fn notice(&self, ch: u8) -> [u8; 14] {
        let place = layout(ch);
        let mut b = [0; 14];
        if self.dp {
            (b[0], b[1], b[2], b[3], b[6]) = (0x84, 0x1B, 0x11 << 2, ch - 1, place);
        } else {
            // Il quarto byte porta a zero la somma di tutti.
            (b[0], b[1], b[2], b[4], b[7]) = (0x84, 1, 10, ch - 1, place);
            b[3] = b.iter().fold(0u8, |s, v| s.wrapping_sub(*v));
        }
        b
    }
}

fn place(ch: u8) -> &'static (u8, u8, &'static [u8]) {
    PLACES.iter().find(|p| p.2.len() >= ch as usize).unwrap_or(&PLACES[0])
}

/// Il numero che dice al monitor per quali casse sono i canali.
pub fn layout(ch: u8) -> u8 {
    place(ch).1
}

/// Che cosa mettere in ognuno degli otto posti del cavo: il canale, o 15 per niente.
pub fn slots(ch: u8) -> [u8; 8] {
    let mut s = [15; 8];
    for (k, at) in place(ch).2.iter().enumerate().take(ch as usize) {
        s[*at as usize] = k as u8;
    }
    s
}
