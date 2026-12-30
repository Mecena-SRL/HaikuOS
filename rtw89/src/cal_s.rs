//! La parte radio propria della RTL8851BE, che ha un percorso solo: canale nella banda base, antenna
//! divisa col Bluetooth, convertitori, squilibrio I/Q e potenza. Il resto è in `bb.rs` e `cal.rs`.
//!
//! Sequenze e costanti da rtw89 di Linux (`rtw8851b.c`, `rtw8851b_rfk.c`), Copyright(c) 2022-2023
//! Realtek Corporation, sotto licenza BSD-3-Clause (`rtw89/LICENSE-BSD`), riscritte.
use crate::bb::{code, Chan, Gains};
use crate::cal::{Delta, Tssi};
use crate::efuse::Efuse;
use crate::io::{Io, ALL, RF};
use crate::tbl_s::*;
use haiku_nicdrv::Hw;

const KEEP_BB: [u32; 7] = [0xc0d4, 0xc0d8, 0xc0c4, 0xc0ec, 0xc0e8, 0x12a0, 0xc0f0];
const KEEP_RF: [u32; 8] = [0xef, 0xde, 0, 0x1e, 2, 0x85, 0x90, 5];

/// Prove dell'oscillatore: guadagno d'uscita e livello, per banda.
const LOK: [u32; 10] = [2, 6, 0xa, 0xc, 0xe, 0x10, 0x12, 0x14, 0x16, 0x17];
const LOK_AT: [u32; 10] = [0, 4, 8, 0xc, 0xe, 0x10, 0x12, 0x14, 0x16, 0x17];
const LOK_LEVEL: [[u32; 10]; 2] =
    [[9, 9, 9, 9, 9, 9, 0x12, 0x12, 0x12, 0x1b], [9, 9, 9, 0x12, 0x12, 0x12, 0x1b, 0x1b, 0x1b, 0x1b]];

/// Una prova del motore di calibrazione, col suo comando.
#[derive(Clone, Copy)]
enum Shot {
    Tx(u32),
    TxNarrow,
    RxGain,
    RxNarrow,
    Rx(u32),
}

impl<H: Hw> Io<H> {
    /// L'antenna è una e serve anche al Bluetooth? Se no ne ha due, fra cui la Wi-Fi sceglie.
    fn one_antenna(&self) -> bool {
        self.rfe == 0 || self.rfe % 3 == 1
    }

    /// Dopo le tabelle: commutatore d'antenna. Con due antenne si usa la principale.
    pub fn switch_s(&mut self) {
        self.put(&SWITCH);
        if self.one_antenna() || self.rfe % 3 != 2 {
            return;
        }
        if self.rfe <= 50 {
            // Il selettore d'antenna esce dai piedini 16 e 17, uno rovescio dell'altro.
            self.pw(0x340, 3, 0);
            self.pw(0x5890, 1 << 16, 1);
            self.pw(0x5888, 0xf, 8);
            self.pw(0x340, 0xc, 0);
            self.pw(0x5890, 1 << 17, 0);
            self.pw(0x5888, 0xf0, 8);
            self.mask8(0x2d8, 0xf, 8);
            self.mask8(0x2d8, 0xf0, 8);
        }
        for (a, m, v) in [
            (0x5868, 1, 0),
            (0x5868, 2, 0),
            (0x728, 0xf, 0),
            (0x728, 0x1000, 0),
            (0x5868, 0x1000, 0),
            (0x5870, 0xffff, 0x100),
            (0x586c, 1 << 21, 1),
            (0x586c, 1 << 16, 0),
            (0x586c, 1 << 23, 0),
            (0x586c, 1 << 25, 0),
            // Principale per ricevere e trasmettere, l'altra di riserva.
            (0x586c, 1 << 17, 0),
            (0x586c, 0xf0, 0),
            (0x586c, 0xf00, 1),
            (0x586c, 0xf000, 0),
        ] {
            self.pw(a, m, v);
        }
    }

    /// Gruppi di trame Wi-Fi che il Bluetooth può coprire: trasmettendo lui, solo se l'antenna è una.
    pub fn masks_s(&mut self) {
        self.rfw(0, 2, RF, 0);
        self.rfw(0, 0xef, RF, 0x2_0000);
        // Ogni modello di antenna ha i suoi gruppi: gli altri tre non contano.
        let last = if self.one_antenna() { 0x55f } else { 0x5ff };
        for (group, v) in [(3, 0x5ff), (5, 0x5df), (4, last)] {
            self.rfw(0, 0x33, RF, group);
            self.rfw(0, 0x3f, RF, v);
        }
        self.rfw(0, 0xef, RF, 0);
    }

    pub(crate) fn bb_channel_s(&mut self, at: Chan, g: &Gains, e: &Efuse) {
        let (ch, two, slot, bw) = (at.center, !at.five(), at.slot(), at.bw());
        self.mac_channel(at);
        self.pw(0x4738, 0x2_0000, two as u32);
        self.bb_center(ch, g, e);
        self.pw(0x49c0, 3 << 30, bw);
        self.pw(0x49c4, 0x3000, 0);
        self.pw(0x49c4, 0xf00, slot);
        if at.width == 40 {
            self.pw(0x237c, 1, (slot == 1) as u32);
        }
        // Convertitore di ricezione, secondo la taratura di fabbrica.
        for (a, m, v) in [
            (0xc0d8, 0x1e0, match e.adc { 0x11 => 5, 9 => 3, _ => 4 }),
            (0xc0c4, 0x3e_0000, 0xf),
            (0xc0e8, 0xffff_0000, 0xa),
            (0xc0ec, 0xff_0000, 3),
            (0xc0d4, 0x780, 8),
            (0xc0d4, 0x7800, 2),
            (0xc0d4, 0xc00_0000, 2),
            (0xc0ec, 0x6000, if bw == 2 { 0 } else { 2 }),
            (0xc0e4, 0x30, 2),
            (0xc0f0, 0x1_0000, 0),
            (0x12a0, 0xff80_0000, 0x92),
            (0x2344, 1 << 31, !two as u32),
            (0xc80, 1 << 31, !two as u32),
            (0x700, 0x20, two as u32),
        ] {
            self.pw(a, m, v);
        }
        self.spur_s(at);
        if !two {
            // A 5 GHz il Bluetooth non divide l'antenna.
            for (a, m) in [
                (0x4738, 0x8_0000),
                (0x4738, 0x40_0000),
                (0x49c4, 0x4000),
                (0x49c0, 0x3c0_0000),
                (0x4420, 1 << 31),
                (0xc6c, 0x20_0000),
            ] {
                self.pw(a, m, 0);
            }
        }
        self.pw(0x734, 0xff_0000, code(at.ch));
        let edge = at.width == 40 || slot >= 3;
        if edge {
            self.pw(0x46f8, 0x3f, 5);
            self.pw(0x46f8, 0x100, slot & 1);
            self.pw(0x46f8, 0x40, !slot & 1);
        }
        self.pw(0x46f8, 0x1000, edge as u32);
        self.pw(0x4440, 1 << 31, edge as u32);
        // Picchi del segnale trasmesso: più stretti ai bordi della banda a 2.4 GHz.
        let border = at.width == 20 && matches!(ch, 1 | 13);
        let v = if border { [0xf8, 0x120, 0, 3] } else { [0x120, 0x3ff, 3, 7] };
        for ((a, m), v) in [(0x4b30, 0x3ff), (0x4b30, 0xf_fc00), (0x4b3c, 0xf000), (0x4b3c, 0xf_0000)].into_iter().zip(v) {
            self.pw(a, m, v);
        }
        self.bb_reset();
    }

    /// Disturbi fissi della scheda, a 5280 e a 5760 MHz: la banda base salta quei toni, nel segnale
    /// (passi di 312,5 kHz) e nella stima del canale (passi di 78,125).
    fn spur_s(&mut self, at: Chan) {
        let mhz = match at.center {
            151 | 153 | 155 | 163 => 5760,
            54 | 58 => 5280,
            _ => {
                self.pw(0x46e4, 0x1000, 0);
                self.pw(0x47a4, 0x1000, 0);
                return self.pw(0x42c8, 0x80_0000, 0);
            }
        };
        let tone = (mhz - (5000 + 5 * at.center as i32)) * 1000 * 8 / 625;
        let notch = match at.width {
            20 => (tone / 4 + 32).rem_euclid(64),
            40 => (tone / 4).rem_euclid(128),
            _ => (tone / 4).rem_euclid(256),
        };
        self.pw(0x46e4, 0xff, notch as u32);
        self.pw(0x46e4, 0xc00, 0);
        self.pw(0x46e4, 0x1000, 0);
        self.pw(0x46e4, 0x1000, 1);
        self.pw(0x47a4, 0x1000, 0);
        self.pw(0x42b0, 0x7ff, tone.rem_euclid(2048) as u32);
        self.pw(0x42c8, 0x80_0000, 1);
    }

    pub(crate) fn rx_paths_s(&mut self, ch: u8, g: &Gains, e: &Efuse) {
        for (a, m, v) in [
            (0x49c4, 0xf, 1),
            (0x49c0, 0x3_c000, 1),
            (0x49c0, 0x3c_0000, 1),
            (0xd18, 0x300, 0),
            (0xd18, 0x60_0000, 0),
            (0xd80, 0x3fc0, 4),
            (0xd80, 0x1_c000, 0),
            (0xd80, 0x380_0000, 0),
        ] {
            self.pw(a, m, v);
        }
        self.gain_offset(ch, g, e);
        self.pw(0x58dc, 3 << 30, 1);
        self.pw(0x58dc, 3 << 30, 3);
        self.pw(0x9a4, 0x1c, 0);
    }

    pub(crate) fn shared_antenna_s(&mut self, two: bool) {
        self.put(&NO_PREAGC);
        self.pw(0x4688, 0xff00_0000, if two { 0x20 } else { 0x1a });
        self.pw(0x4694, 0xff, if two { 0x30 } else { 0x2a });
        if !self.one_antenna() {
            return;
        }
        let v = two as u32;
        for (a, m, v) in [
            (0x4738, 0x8_0000, v),
            (0x4738, 0x40_0000, v),
            (0x980, 0x1e_0000, if two { 0 } else { 0xc }),
            (0x49c4, 0x4000, v),
            (0x49c0, 0x3c0_0000, v),
            (0x4420, 1 << 31, 1),
            (0xc6c, 0x20_0000, v),
        ] {
            self.pw(a, m, v);
        }
    }

    /// Corrente dell'oscillatore: si rimisura finché tutti e quattro i rami ne danno una.
    pub fn aack(&mut self) {
        let keep = [5, 0xd3].map(|a| (a, self.rf(0, a, RF)));
        self.rfw(0, 0, 0xf_0000, 3);
        self.rfw(0, 5, RF, 0);
        self.rfw(0, 0xd3, 0x10, 0);
        for _ in 0..4 {
            self.rfw(0, 0xca, RF, 0x8_201e);
            self.rfw(0, 0xca, RF, 0x8_201f);
            self.us(100);
            self.rf_wait(0, 0xd0, 1 << 16, 1000, |v| v != 0);
            self.rfw(0, 0xb3, 0x80, 1);
            let mut good = true;
            for i in 0..4 {
                self.rfw(0, 0xb2, 0x300, i);
                good &= self.rf(0, 0xc9, 0x1f) != 0;
            }
            self.rfw(0, 0xb3, 0x80, 0);
            if good {
                break;
            }
        }
        for (a, v) in keep {
            self.rfw(0, a, RF, v);
        }
    }

    /// Componente continua in ricezione, poi il risultato va nella tabella del modo di ricezione.
    pub(crate) fn rx_dck_s(&mut self, tssi: bool) {
        let keep = self.rf(0, 5, RF);
        if tssi {
            self.pw(0x5818, 1 << 30, 1);
        }
        self.rfw(0, 5, 1, 0);
        self.rfw(0, 0, 0xf_0000, 3);
        self.dc_s(3);
        self.rfw(0, 5, RF, keep);
        if tssi {
            self.pw(0x5818, 1 << 30, 0);
        }
    }
    /// La misura della componente continua, per un modo della radio (3 ricezione, 5 predistorsione).
    pub(crate) fn dc_s(&mut self, mode: u32) {
        self.rfw(0, 0x92, 1, 0);
        self.rfw(0, 0x92, 1, 1);
        self.rf_wait(0, 0x92, 0x100, 2000, |v| v != 0);
        self.rfw(0, 0x92, 1, 0);
        let (i, q) = (self.rf(0, 0x92, 0xf_0000), self.rf(0, 0x93, 0xf_0000));
        self.rfw(0, 0xee, 0x40, 1);
        self.rfw(0, 0x33, RF, mode);
        self.rfw(0, 0x3f, RF, q << 4 | i);
        self.rfw(0, 0xee, 0x40, 0);
    }

    /// Convertitori: falso se uno non finisce.
    pub(crate) fn dac_s(&mut self) -> bool {
        self.pw(0xc0c4, 0x200, 1);
        let mut ok = self.drck_new();
        self.put(&DACK_MANUAL_OFF);
        self.rfw(0, 0, RF, 0x3_37e1);
        self.rfw(0, 5, 1, 0);
        // Ricezione.
        self.pw(0xc0f4, 4, 1);
        self.pw(0xc0f4, 0x10, 1);
        self.pw(0xc0f4, 0x10, 0);
        self.us(1);
        self.pw(0xc0f4, 0x300, 1);
        ok &= self.ppoll(0xc0fc, 1, 1, 10_000);
        self.pw(0xc0f4, 4, 0);
        self.pw(0xc0f4, 0x300, 0);
        let (i, q) = (self.p(0xc0fc, 0xf_fc00), self.p(0xc0fc, 0x3ff));
        self.pw(0xc0f8, 0xffc_0000, i);
        self.pw(0xc0f8, 0x3_ff00, q);
        self.pw(0xc0f8, 0x3000_0000, 3);
        // Trasmissione.
        self.rfw(0, 0, RF, 0x4_0001);
        self.put(&DACK_S0_1);
        self.pw(0xc000, 0x2_0000, 0);
        self.pw(0xc000, 0x2_0000, 1);
        self.pw(0xc004, 1, 1);
        ok &= self.dack_wait(0, 10_000);
        self.put(&DACK_S0_2);
        self.dack_fix(0, 24);
        // Componente continua fra i due, in dodici bit col segno.
        self.put(&DADCK_SETUP);
        ok &= self.ppoll(0xc0fc, 1, 1, 10_000);
        let dc = [0, 1].map(|k| {
            self.pw(0xc0f4, 0x400, k);
            let v = (self.p(0xc0fc, 0xfff0) << 20) as i32 >> 20;
            (0x80 - v * 6) as u32
        });
        self.pw(0xc210, 0x3f_c000, dc[0]);
        self.pw(0xc224, 0x3f_c000, dc[1]);
        self.put(&DADCK_POST);
        self.rfw(0, 5, 1, 1);
        ok
    }

    /// Orologio di ricezione per le prove: normale o doppio.
    pub(crate) fn rx_clock_s(&mut self, double: bool) {
        self.pw(0x12a0, 0x8_0000, 0);
        self.pw(0x12a0, 0x7_0000, 2 + double as u32);
        self.pw(0x12a0, 0x8_0000, 1);
        let v = if double { [9, 0, 0, 3, 0xf, 0xa, 0x49] } else { [8, 2, 2, 4, 0xf, 0xa, 0x92] };
        for ((a, m), v) in [
            (0xc0d4, 0x780),
            (0xc0d4, 0x7800),
            (0xc0d4, 0xc00_0000),
            (0xc0d8, 0x1e0),
            (0xc0c4, 0x3e_0000),
            (0xc0e8, 0xffff_0000),
            (0x12a0, 0xff80_0000),
        ].into_iter().zip(v) {
            self.pw(a, m, v);
        }
    }

    /// Fa partire una prova e aspetta che finisca. Vero: non è finita.
    fn go_s(&mut self, cmd: u32) -> bool {
        self.pw(0x8000, ALL, cmd);
        self.done_s()
    }
    fn done_s(&mut self) -> bool {
        let mut late = !self.ppoll(0xbff8, 0xff, 0x55, 8200);
        self.us(10);
        late |= !self.ppoll(0x80fc, 0xffff, 0x8000, 200);
        self.us(10);
        self.pw(0x8010, 0xff, 0);
        late
    }

    fn shot_s(&mut self, k: Shot) -> bool {
        let (hold, cmd) = match k {
            Shot::Tx(bw) => (0, 0x819 + (bw << 8)),
            Shot::TxNarrow => (0, 0x419),
            Shot::RxGain => (1, 0x719),
            Shot::RxNarrow => (1, 0x619),
            Shot::Rx(bw) => (1, 0xc19 + (bw << 8)),
        };
        self.pw(0x5670, 2, hold);
        match k {
            Shot::TxNarrow => self.pw(0x802c, 0xfff, 0x11),
            Shot::RxNarrow => self.pw(0x802c, 0xfff_0000, 0x11),
            _ => {}
        }
        let late = self.go_s(cmd);
        self.pw(0x5670, 2, 0);
        late
    }

    /// Calibrazione I/Q. Vero se una prova è fallita: lì resta il filtro della prova stretta.
    pub(crate) fn iqk_s(&mut self, at: Chan) -> bool {
        let (five, bw) = (at.five(), at.bw());
        let bb = KEEP_BB.map(|a| self.p(a, ALL));
        let rf = KEEP_RF.map(|a| self.rf(0, a, RF));
        self.put(&IQK_MACBB);
        self.pw(0x12a0, 0x8000, 0);
        self.pw(0x12a0, 0x7000, 7);
        self.pw(0x12a0, 0x8000, 1);
        self.pw(0x5670, 0x2000, 1);
        self.rx_clock_s(true);
        self.put(&IQK_MACBB_BH);
        self.rfw(0, 5, 1, 0);
        self.pw(0x8008, ALL, 0x80);
        self.pw(0x8088, ALL, 0x81ff_010a);
        self.put(if five { &IQK_TXK_5GHZ } else { &IQK_TXK_2GHZ });
        self.lok_s(five);
        let tx = self.tx_groups_s(five, bw);

        self.rfw(0, 0x8f, 0x1000, 1);
        self.pw(0x20fc, 0xffff_0000, 0x101);
        self.pw(0x5670, 0x2000, 1);
        self.rx_clock_s(false);
        self.put(if bw == 2 { &IQK_RXCLK_80 } else { &IQK_RXCLK_OTHERS });
        self.rfw(0, 0, 0xf_0000, 0xc);
        self.rfw(0, 0x1e, 0x8_0000, 0);
        self.rfw(0, 0x1e, 0x8_0000, 1);
        self.pw(0x20fc, 0xffff_0000, 0x101);
        self.us(10);
        self.pw(0x20fc, 0xffff_0000, 0x1111);
        let rx = self.rx_groups_s(five, bw);

        self.pw(0x8000, ALL, 0x1219);
        self.us(10);
        self.done_s();
        self.rfw(0, 0xef, 4, 0);
        self.rfw(0, 0xdf, 0x1000, 0);
        self.pw(0x8010, 0xff, 0);
        self.pw(0x8008, ALL, 0);
        self.pw(0x8088, ALL, 0x8000_0000);
        self.put(&IQK_AFEBB_RESTORE);
        for (a, v) in KEEP_BB.into_iter().zip(bb) {
            self.pw(a, ALL, v);
        }
        for (a, v) in KEEP_RF.into_iter().zip(rf) {
            self.rfw(0, a, RF, v);
        }
        tx || rx
    }

    /// Perdita dell'oscillatore, misurata a dieci guadagni: i risultati restano nella radio.
    fn lok_s(&mut self, five: bool) {
        self.rfw(0, 0xdf, 4, 0);
        self.rfw(0, 0x11, 3, 0);
        self.rfw(0, 0x11, 0x70, 6 + five as u32);
        for ((gain, at), level) in LOK.into_iter().zip(LOK_AT).zip(LOK_LEVEL[five as usize]) {
            self.rfw(0, 0x11, 0x1_f000, gain);
            self.rfw(0, 0x33, 0xff, at | (five as u32) << 7);
            self.pw(0x5670, 2, 1);
            self.pw(0x81cc, 0x3f, level);
            self.pw(0x802c, 0xfff, 0x21);
            self.go_s(0x119);
            self.pw(0x81cc, 0x3f, level);
            self.go_s(0x319);
            self.pw(0x5670, 2, 0);
        }
    }

    fn tx_groups_s(&mut self, five: bool, bw: u32) -> bool {
        // Guadagno, attenuazione, gruppo di filtri.
        let groups: &[(u32, u32, u32)] = if five { &[(8, 0, 2), (0xd, 2, 3)] } else { &[(0x10, 0, 0)] };
        self.pw(0x810c, ALL, if five { 0x3333_2222 } else { 0 });
        let (mut late, mut narrow) = (false, 0);
        for &(gain, att, group) in groups {
            self.rfw(0, 0x11, 3, 0);
            self.rfw(0, 0x11, 0x70, 6 + five as u32);
            self.rfw(0, 0x11, 0x1_f000, gain);
            if five {
                self.rfw(0, 0x60, 7, att);
            }
            for (m, v) in [(0x100, 1), (8, 1), (4, 0), (3, group)] {
                self.pw(0x8154, m, v);
            }
            self.pw(0x8010, 0xff, 0);
            self.pw(0x81cc, ALL, 0x12);
            self.shot_s(Shot::TxNarrow);
            narrow = self.p(0x8138, ALL) | 2;
            late = self.shot_s(Shot::Tx(bw));
        }
        let bad = !late && self.p(0x8008, 1 << 26) != 0;
        self.pw(0x8138, ALL, if bad { narrow } else { 0x4000_0000 });
        bad
    }

    fn rx_groups_s(&mut self, five: bool, bw: u32) -> bool {
        let gains: [u32; 4] = if five { [0x10c, 0x112, 0x28c, 0x292] } else { [0x10e, 0x116, 0x28e, 0x296] };
        let mut keep = 0;
        if five {
            self.rx_table_s(0x17);
            keep = self.rf(0, 0x8c, 0x20);
            self.rfw(0, 0, 0xf_0000, 0xc);
        }
        let (mut late, mut narrow) = (false, 0);
        for (i, gain) in (0..).zip(gains) {
            self.rfw(0, 0, 0x3ff0, gain);
            if five {
                self.rfw(0, 0x8c, 0xf, 0xf);
                self.rfw(0, 0x8c, 0x20, 1);
            } else {
                self.rfw(0, 0x83, 0xf00, (i & 1) * 0xf);
            }
            for (m, v) in [(0x100, 1), (8, 0), (7, i)] {
                self.pw(0x8154, m, v);
            }
            self.rfw(0, 0x1e, RF, 0x8_0013);
            self.us(if five { 100 } else { 10 });
            let v = self.rf(0, 0, RF);
            self.pw(0x8024, RF, v);
            self.pw(0x8044, 0xe000, i + 4 * five as u32);
            self.pw(0x802c, 0xfff_0000, 0x11);
            self.shot_s(Shot::RxGain);
            self.rfw(0, 0x1e, 0x3f, 0x13);
            self.shot_s(Shot::RxNarrow);
            narrow = self.p(0x813c, ALL) | 2;
            late = self.shot_s(Shot::Rx(bw));
        }
        let bad = !late && self.p(0x8008, 1 << 26) != 0;
        if bad && five {
            self.pw(0x8124, 0xf, 0);
        }
        self.pw(0x813c, ALL, if bad { narrow } else { 0x4000_0000 });
        if five {
            self.rfw(0, 0x8c, 0x20, keep);
            self.rx_table_s(0x37);
        }
        bad
    }

    /// Due righe della tabella dell'amplificatore a 5 GHz: `v` cambia per la durata della prova.
    fn rx_table_s(&mut self, v: u32) {
        for (a, v) in [(0xef, 0x1000), (0x33, 4), (0x3f, v), (0x33, 5), (0x3f, 0x27), (0xef, 0)] {
            self.rfw(0, a, RF, v);
        }
    }

    /// Misura della potenza trasmessa. Se non è `full`, solo i valori che cambiano col canale.
    pub(crate) fn tssi_s(&mut self, at: Chan, t: &Tssi, delta: &Delta, full: bool) {
        let five = at.five();
        for (a, m, v) in [
            (0x5820, 1 << 31, 0),
            (0x5818, 1 << 28, 0),
            (0x5818, 1 << 28, 1),
            (0x5818, 1 << 28, 0),
            (0x58e4, 0x4000, 1),
        ] {
            self.pw(a, m, v);
        }
        self.put(&TSSI_SYS);
        self.put(if five { &TSSI_SYS_A_5G } else { &TSSI_SYS_A_2G });
        if full {
            self.put(&TSSI_INIT_TXPWR_A);
            self.put(&TSSI_INIT_TXPWR_HE_TB_A);
            self.put(&TSSI_DCK_A);
        }
        self.thermal(0, t.thermal, delta);
        if full {
            self.put(&TSSI_DAC_GAIN_A);
        }
        self.put(if five { &TSSI_SLOPE_A_5G } else { &TSSI_SLOPE_A_2G });
        self.put(if five { &TSSI_ALIGN_A_5G[..] } else { &TSSI_ALIGN_A_2G });
        if full {
            self.put(&TSSI_SLOPE_A);
        }
        self.put(&TSSI_TRACK_A);
        self.put(&TSSI_MV_AVG_A);
        self.pw(0x58e4, 0x4000, 0);
        self.pw(0x5820, 1 << 31, 0);
        self.pw(0x5820, 1 << 31, 1);
        self.rfw(0, 0x1_0055, 0x80, 1);
        for (m, v) in [(1 << 28, 0), (0x1800_0000, 3), (0xff, 0xc0), (1 << 28, 0), (1 << 28, 1)] {
            self.pw(0x5818, m, v);
        }
        self.tssi_factory(0, at.center, t);
    }
}
