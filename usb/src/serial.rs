//! Seriali USB da usare: CDC-ACM (Arduino, Pico, modem) e i due convertitori di cui il produttore pubblica il
//! protocollo, FTDI (AN232B-05, FT_000053) e Silicon Labs CP210x (AN571). Il WCH CH340/CH341, che non ha un
//! documento, viene dal driver libero di FreeBSD e NetBSD (`uchcom.c`, BSD-2-Clause). Qui come si riconoscono e
//! quali richieste li aprono: **solo quando la persona apre la porta**, mai alla scoperta.

use haiku_serial::{Line, Parity, Stop};

use crate::desc::{Config, Transfer};
use crate::setup::{self, Setup, CLASS, INTERFACE, VENDOR};

const DEVICE: u8 = 0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chip {
    Acm,
    Ftdi,
    Cp210x,
    Ch34x,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Port {
    pub chip: Chip,
    /// Interfaccia a cui vanno le richieste.
    pub iface: u8,
    /// Indirizzo e pacchetto: ingresso, uscita.
    pub input: (u8, u16),
    pub out: (u8, u16),
}

/// La porta seriale del dispositivo `id` (produttore, prodotto), se si sa usare.
pub fn find(id: (u16, u16), cfg: &Config) -> Option<Port> {
    let bulk = |chip, iface: u8, data: u8| {
        let d = cfg.get(data, 0)?;
        let (i, o) = (d.find(Transfer::Bulk, true)?, d.find(Transfer::Bulk, false)?);
        Some(Port { chip, iface, input: (i.addr, i.packet()), out: (o.addr, o.packet()) })
    };
    match id {
        // FT232B/R e FT-X: gli altri hanno più porte e un altro conto per la velocità.
        (0x0403, 0x6001 | 0x6015) => return bulk(Chip::Ftdi, 0, 0),
        (0x10C4, 0xEA60) => return bulk(Chip::Cp210x, 0, 0),
        // CH340, CH341 e le loro copie. I CH343 e CH9102 parlano anche CDC-ACM: bastano le regole sotto.
        (0x1A86, 0x7523 | 0x7522 | 0x5523) | (0x4348, 0x5523) => return bulk(Chip::Ch34x, 0, 0),
        _ => {}
    }
    // Il protocollo 0xFF è di RNDIS, che non è una seriale.
    let ctl = cfg.primary().find(|i| (i.class, i.sub) == (2, 2) && i.proto != 0xFF)?;
    let data = ctl.cdc_union.filter(|u| u.0 == ctl.number).map_or(ctl.number.checked_add(1)?, |u| u.1);
    bulk(Chip::Acm, ctl.number, data)
}

impl Port {
    /// Le richieste che aprono la porta a `line`, in ordine; `ask` ne manda una e dice se è andata.
    /// `false`: la porta non accetta queste impostazioni.
    pub fn open(&self, line: Line, mut ask: impl FnMut(Setup, &[u8]) -> bool) -> bool {
        let i = self.iface as u16;
        match self.chip {
            Chip::Acm => {
                // Chi non ha una linea vera (Pico, Arduino) può rifiutare la velocità: non importa.
                let _ = ask(setup::cdc_set_line_coding(self.iface), &line.to_cdc());
                ask(setup::cdc_set_control_lines(self.iface, true, true), &[])
            }
            Chip::Ftdi => {
                let Some((value, index)) = ftdi_divisor(line.baud) else { return false };
                let ask = &mut |req, value, index| ask(Setup::new(VENDOR | DEVICE, req, value, index, 0), &[]);
                // Reset, velocità, forma dei dati, DTR e RTS, nessun controllo di flusso.
                ask(0, 0, 0) && ask(3, value, index) && ask(4, shape(&line, 8, 11), 0) && ask(1, 0x0303, 0) && ask(2, 0, 0)
            }
            Chip::Cp210x => {
                let mut to = |req, value, data: &[u8]| ask(Setup::new(VENDOR | INTERFACE, req, value, i, data.len() as u16), data);
                // Accesa, velocità, forma dei dati, DTR e RTS.
                let bits = (line.data_bits as u16) << 8 | shape(&Line { data_bits: 0, ..line }, 4, 0);
                to(0x00, 1, &[]) && to(0x1E, 0, &line.baud.to_le_bytes()) && to(0x03, bits, &[]) && to(0x07, 0x0303, &[])
            }
            Chip::Ch34x => {
                let (Some(speed), Some(form)) = (ch34x_divisor(line.baud), ch34x_form(&line)) else { return false };
                let mut to = |req, value, index| ask(Setup::new(VENDOR | DEVICE, req, value, index, 0), &[]);
                // Reset, due registri come li vuole il chip, forma e velocità, DTR e RTS (attivi a zero).
                to(0xA1, 0, 0) && to(0x9A, 0x1312, 0xD982) && to(0x9A, 0x0F2C, 0x0007) && to(0xA1, form, speed) && to(0xA4, 0x9F, 0)
            }
        }
    }

    /// DTR e RTS giù.
    pub fn close(&self, mut ask: impl FnMut(Setup, &[u8]) -> bool) {
        let _ = match self.chip {
            Chip::Acm => ask(Setup::new(CLASS | INTERFACE, setup::CDC_SET_CONTROL_LINE_STATE, 0, self.iface as u16, 0), &[]),
            Chip::Ftdi => ask(Setup::new(VENDOR | DEVICE, 1, 0x0300, 0, 0), &[]),
            Chip::Cp210x => ask(Setup::new(VENDOR | INTERFACE, 0x00, 0, self.iface as u16, 0), &[]),
            Chip::Ch34x => ask(Setup::new(VENDOR | DEVICE, 0xA4, 0xFF, 0, 0), &[]),
        };
    }

    /// I byte della linea in un pacchetto arrivato: FTDI mette davanti due byte di stato.
    pub fn payload<'a>(&self, packet: &'a [u8]) -> &'a [u8] {
        match self.chip {
            Chip::Ftdi => packet.get(2..).unwrap_or(&[]),
            _ => packet,
        }
    }
}

/// Bit di dati, parità al bit `p`, stop al bit `s`: gli stessi numeri in FTDI e CP210x.
fn shape(l: &Line, p: u32, s: u32) -> u16 {
    let parity = match l.parity {
        Parity::None => 0,
        Parity::Odd => 1,
        Parity::Even => 2,
        Parity::Mark => 3,
        Parity::Space => 4u16,
    };
    let stop = match l.stop {
        Stop::One => 0,
        Stop::OneHalf => 1,
        Stop::Two => 2u16,
    };
    l.data_bits as u16 | parity << p | stop << s
}

/// Divisore FTDI di 3 MHz in ottavi, con la sua strana codifica della frazione (valore, indice).
/// `None` se la velocità vera sarebbe lontana più del 3% da quella chiesta.
fn ftdi_divisor(baud: u32) -> Option<(u16, u16)> {
    const BASE: u32 = 24_000_000;
    if !(183..=3_000_000).contains(&baud) {
        return None;
    }
    let d = (BASE + baud / 2) / baud;
    // 3 e 2 Mbaud hanno un codice loro; tra 1 e 2 non c'è altro.
    let (d, code) = match d {
        0..=9 => (8, 0),
        10..=13 => (12, 1),
        14..=16 => (16, 2),
        _ => (d, d >> 3 | [0, 3, 2, 4, 1, 5, 6, 7][(d & 7) as usize] << 14),
    };
    let real = BASE / d;
    (real.abs_diff(baud) <= baud / 33 && code >> 17 == 0).then_some((code as u16, (code >> 16) as u16))
}

/// Velocità di un CH340: orologio da scegliere (byte basso) e `256 - divisore` (byte alto). `None` oltre il 3%.
fn ch34x_divisor(baud: u32) -> Option<u16> {
    // Dal più preciso; quello da 12 MHz serve solo dove 6 MHz non basta (921600).
    [(3, 6_000_000), (7, 12_000_000), (2, 750_000), (1, 93_750), (0, 11_719)].into_iter().find_map(|(clock, hz)| {
        let n = (hz + baud / 2).checked_div(baud)?;
        ((2..=256).contains(&n) && (hz / n).abs_diff(baud) <= baud / 33).then(|| ((256 - n) << 8 | 0x80 | clock) as u16)
    })
}

/// Forma dei dati di un CH340. Parità fissa e uno stop e mezzo no: nessuna fonte li conferma.
fn ch34x_form(l: &Line) -> Option<u16> {
    let parity = match l.parity {
        Parity::None => 0,
        Parity::Odd => 0x08,
        Parity::Even => 0x18,
        _ => return None,
    };
    let stop = match l.stop {
        Stop::One => 0,
        Stop::Two => 0x04,
        _ => return None,
    };
    let bits = l.data_bits.checked_sub(5).filter(|b| *b < 4)? as u16;
    Some(0x9C | (0xC0 | parity | stop | bits) << 8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    #[test]
    fn divisori_ftdi() {
        // Le frazioni della nota AN232B-05: 9600 = 3 MHz / 312,5 è 312 col codice 01, e così via.
        for (baud, want) in [(300, 0x2710), (9600, 0x4138), (19200, 0x809C), (38400, 0xC04E), (57600, 0xC034), (115_200, 0x001A), (230_400, 0x000D), (460_800, 0x4006), (921_600, 0x8003), (3_000_000, 0), (2_000_000, 1), (1_000_000, 3)] {
            assert_eq!(ftdi_divisor(baud), Some((want, 0)), "{baud}");
        }
        assert_eq!((ftdi_divisor(100), ftdi_divisor(2_500_000), ftdi_divisor(4_000_000)), (None, None, None));
        // A 1,45 Mbaud il chip può fare solo 1,41 o 1,5: oltre il 3% di errore, meglio dire di no.
        assert_eq!(ftdi_divisor(1_454_823), None);
        for baud in (200..1_400_000).step_by(997) {
            assert!(ftdi_divisor(baud).is_some(), "{baud}");
        }
    }

    #[test]
    fn divisori_ch340() {
        for (baud, want) in [(1200, 0xB281), (9600, 0xB282), (115_200, 0xCC83), (921_600, 0xF387), (1_000_000, 0xFA83), (2_000_000, 0xFD83)] {
            assert_eq!(ch34x_divisor(baud), Some(want), "{baud}");
        }
        assert_eq!((ch34x_divisor(0), ch34x_divisor(30), ch34x_divisor(8_000_000)), (None, None, None));
        for baud in (50..230_400).step_by(97) {
            assert!(ch34x_divisor(baud).is_some(), "{baud}");
        }
        assert_eq!(ch34x_form(&Line::DEFAULT), Some(0xC39C));
        assert_eq!(ch34x_form(&Line { parity: Parity::Mark, ..Line::DEFAULT }), None);
    }

    #[test]
    fn richieste_di_apertura() {
        let l = Line { baud: 9600, data_bits: 7, parity: Parity::Even, stop: Stop::Two };
        let p = |chip| Port { chip, iface: 1, input: (0x81, 64), out: (2, 64) };
        let log = |chip| {
            let mut v = Vec::new();
            assert!(p(chip).open(l, |s, d| {
                assert_eq!(s.length as usize, d.len());
                v.push((s.request_type, s.request, s.value, s.index, d.to_vec()));
                true
            }));
            v
        };
        assert_eq!(log(Chip::Acm), [(0x21, 0x20, 0, 1, l.to_cdc().to_vec()), (0x21, 0x22, 3, 1, Vec::new())]);
        let f: Vec<_> = log(Chip::Ftdi).iter().map(|x| (x.0, x.1, x.2)).collect();
        assert_eq!(f, [(0x40, 0, 0), (0x40, 3, 0x4138), (0x40, 4, 0x1207), (0x40, 1, 0x303), (0x40, 2, 0)]);
        let c: Vec<_> = log(Chip::Cp210x).iter().map(|x| (x.0, x.1, x.2)).collect();
        assert_eq!(c, [(0x41, 0, 1), (0x41, 0x1E, 0), (0x41, 3, 0x0722), (0x41, 7, 0x303)]);
        let w: Vec<_> = log(Chip::Ch34x).iter().map(|x| (x.0, x.1, x.2, x.3)).collect();
        assert_eq!(w, [(0x40, 0xA1, 0, 0), (0x40, 0x9A, 0x1312, 0xD982), (0x40, 0x9A, 0x0F2C, 7), (0x40, 0xA1, 0xDE9C, 0xB282), (0x40, 0xA4, 0x9F, 0)]);
        // Un rifiuto ferma tutto; i byte di stato di FTDI si tolgono, anche se mancano.
        assert!(!p(Chip::Cp210x).open(l, |s, _| s.request != 3));
        assert_eq!((p(Chip::Ftdi).payload(&[1, 0x60, 65]), p(Chip::Ftdi).payload(&[1]), p(Chip::Acm).payload(&[1])), (&[65][..], &[][..], &[1][..]));
    }
}
