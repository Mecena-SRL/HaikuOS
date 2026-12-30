//! Calibrazioni proprie della RTL8852BTE: convertitori e squilibrio I/Q. Il resto è in `cal.rs`.
//!
//! Sequenze e costanti da rtw89 di Linux (`rtw8852bt_rfk.c`), Copyright(c) 2024 Realtek
//! Corporation, sotto licenza BSD-3-Clause (`rtw89/LICENSE-BSD`), riscritte.
use crate::bb::Chan;
use crate::cal::PATHS;
use crate::io::{Io, ALL, RF};
use crate::tbl_bt::*;
use haiku_nicdrv::Hw;

const KEEP_BB: [u32; 4] = [0x2344, 0x5800, 0x7800, 0x704];
const KEEP_RF: [u32; 8] = [0xde, 0xdf, 0x8b, 0x90, 0x97, 0x85, 5, 0x10005];

/// Orologi dei convertitori: verso l'antenna, e dall'antenna secondo la larghezza (0-3: 20-160 MHz).
const DAC_160: u32 = 3;
const DAC_960: u32 = 7;

/// Guadagni di prova: trasmissione in quattro gruppi, ricezione in due; 2,4 e 5 GHz.
struct Groups {
    track: [u32; 4],
    gain: [u32; 4],
    rx: [u32; 2],
    att2: [u32; 2],
    att1: [u32; 2],
    agc: [u32; 2],
}
const GROUPS: [Groups; 2] = [
    Groups { track: [4, 4, 6, 6], gain: [8, 0xe, 8, 0xe], rx: [0x212, 0x310], att2: [0, 0x20], att1: [3, 2], agc: [0, 2] },
    Groups { track: [3, 3, 6, 6], gain: [8, 0x10, 8, 0xe], rx: [0x110, 0x290], att2: [0xf, 0xf], att1: [2, 2], agc: [4, 6] },
];
const ITQT: [u32; 4] = [9, 0x12, 0x1b, 0x24];

impl<H: Hw> Io<H> {
    /// Convertitore di ricezione per la larghezza `bw`.
    pub fn adc_bt(&mut self, path: usize, bw: u32) {
        let o = (path as u32) << 8;
        self.pw(0xc0d4 + o, 0x780, 8);
        self.pw(0xc0e8 + o, 0xffff_0000, 9);
        self.pw(0xc0e4 + o, 0x30, 2);
        self.pw(0x12a0 + ((path as u32) << 13), 0xff80_0000, 0x49);
        self.pw(0xc0ec + o, 0x6000, 0);
        // Corrente, campionamento, amplificatore, scarto, ciclo, orologio della misura di potenza.
        let v = match bw {
            0 | 1 => [2, 3, 0xf, 0, if self.rfe >= 51 { 2 } else { 3 }, 0],
            2 => [2, 2, 8, 0, 3, 1],
            _ => [0, 2, 4, 6, 3, 2],
        };
        for ((a, m), v) in [
            (0xc0d4 + o, 0x7800),
            (0xc0d4 + o, 0xc00_0000),
            (0xc0d8 + o, 0x1e0),
            (0xc0c4 + o, 0x3e_0000),
            (0xc0ec + o, 0xff_0000),
            (0x704, 0x300),
        ].into_iter().zip(v) {
            self.pw(a, m, v);
        }
    }

    fn tx_clock_bt(&mut self, path: usize, force: Option<u32>) {
        let a = 0x12a0 + ((path as u32) << 13);
        self.pw(a, 0x8000, 0);
        if let Some(v) = force {
            self.pw(a, 0x7000, v);
            self.pw(a, 0x8000, 1);
        }
    }

    /// Orologio di ricezione fisso per la larghezza `bw` (1-3), o libero.
    fn rx_clock_bt(&mut self, force: Option<u32>) {
        for path in 0..PATHS {
            let a = 0x12a0 + ((path as u32) << 13);
            self.pw(a, 0x8_0000, 0);
            if let Some(bw) = force {
                self.pw(a, 0x7_0000, bw);
                self.pw(a, 0x8_0000, 1);
                self.adc_bt(path, bw);
            }
        }
    }

    /// Resistenze e condensatori del convertitore.
    pub(crate) fn drck_new(&mut self) -> bool {
        self.pw(0xc0c4, 0x40, 1);
        let ok = self.ppoll(0xc0c8, 8, 1, 10_000);
        self.pw(0xc0c4, 0x40, 0);
        self.pw(0xc094, 0x200, 1);
        self.us(1);
        self.pw(0xc094, 0x200, 0);
        let v = self.p(0xc0c8, 0x7c00);
        self.pw(0xc0c4, 0x200, 0);
        self.pw(0xc0c4, 0x1f, v);
        ok
    }

    /// Convertitori: falso se uno non finisce.
    pub fn dac_bt(&mut self) -> bool {
        let mut ok = self.drck_new();
        // Via i valori imposti in precedenza.
        for a in [0xc0f8, 0xc1f8] {
            self.pw(a, 0x3000_0000, 0);
        }
        for a in [0xc210, 0xc224, 0xc238, 0xc24c] {
            self.pw(a, 1, 0);
        }
        for v in [(5, 0), (0, 0x3_37e1)] {
            for path in 0..PATHS {
                self.rfw(path, v.0, RF, v.1);
            }
        }
        self.rx_clock_bt(Some(2));
        for a in [0xc0f4, 0xc1f4] {
            self.pw(a, 0x30, 0);
        }
        let mut d = [(0, 0); PATHS];
        for (path, d) in d.iter_mut().enumerate() {
            ok &= self.addck_bt(path, d);
        }
        self.rx_clock_bt(None);
        for (path, (i, q)) in d.into_iter().enumerate() {
            let a = 0xc0f8 + ((path as u32) << 8);
            self.pw(a, 0xffc_0000, i);
            self.pw(a, 0x3_ff00, q);
            self.pw(a, 0x3000_0000, 3);
        }
        for path in 0..PATHS {
            self.rfw(path, 1, RF, 0);
        }
        for path in 0..PATHS {
            ok &= self.dack_bt(path);
        }
        for path in 0..PATHS {
            self.rfw(path, 5, RF, 1);
        }
        ok
    }

    fn addck_bt(&mut self, path: usize, d: &mut (u32, u32)) -> bool {
        let (o, up) = ((path as u32) << 8, 0x12b8 + ((path as u32) << 13));
        self.pw(up, 1 << 30, 1);
        self.pw(0x32c, 1 << 30, 0);
        self.pw(0x32c, 1 << 22, 0);
        self.pw(0x32c, 1 << 22, 1);
        self.pw(0x30c, 0xf << 24, 0xf);
        self.us(100);
        self.pw(0x32c, 1 << 16, 0);
        self.pw(0xc0d4 + o, 0x10, 1);
        self.pw(0x30c, 0xf << 24, 3);
        self.pw(0xc0f4 + o, 0x800, 1);
        self.pw(0xc0f4 + o, 0x800, 0);
        self.us(1);
        self.pw(0xc0f4 + o, 0x300, 1);
        let ok = self.ppoll(0xc0fc + o, 1, 1, 10_000);
        self.pw(0xc0d4 + o, 0x10, 0);
        self.pw(0x32c, 1 << 16, 1);
        self.pw(0x30c, 0xf << 24, 0xc);
        self.pw(0x32c, 1 << 30, 1);
        self.pw(0xc0f4 + o, 0x300, 0);
        *d = (self.p(0xc0fc + o, 0xffc00), self.p(0xc0fc + o, 0x3ff));
        self.pw(up, 1 << 30, 0);
        ok
    }

    /// Misura il convertitore di trasmissione e fissa il risultato nei registri di comando.
    fn dack_bt(&mut self, path: usize) -> bool {
        let (o, up) = ((path as u32) << 8, 0x12b8 + ((path as u32) << 13));
        let half = [0xc000 + o, 0xc020 + o];
        self.tx_clock_bt(path, Some(DAC_160));
        self.pw(up, 1 << 30, 1);
        self.pw(0x30c, 1 << 28, 1);
        self.pw(0x32c, 1 << 31, 0);
        self.us(100);
        for a in half {
            self.pw(a + 4, 0xfff0_0000, 0x30);
        }
        self.pw(half[0], 0x2_0000, 0);
        self.pw(half[0], 0x2_0000, 1);
        self.pw(half[0] + 4, 1, 1);
        self.us(1);
        let ok = self.dack_wait(o, 20_000);
        self.pw(half[0] + 4, 1, 0);
        self.tx_clock_bt(path, None);
        self.dack_fix(path, 0);
        ok
    }

    /// Aspetta che le due metà del convertitore abbiano finito.
    pub(crate) fn dack_wait(&mut self, o: u32, us: u64) -> bool {
        let end = self.hw.now_us() + us;
        while [(0xc040, 1 << 31), (0xc064, 1 << 31), (0xc05c, 4), (0xc080, 4)].iter().any(|&(a, m)| self.p(a + o, m) == 0) {
            if self.hw.now_us() > end {
                return false;
            }
        }
        true
    }

    /// Legge i risultati e li impone nei registri di comando; `extra` si somma alla componente continua.
    pub(crate) fn dack_fix(&mut self, path: usize, extra: u32) {
        let (o, up) = ((path as u32) << 8, 0x12b8 + ((path as u32) << 13));
        let half = [0xc000 + o, 0xc020 + o];
        // La seconda metà dei registri c'è solo con due percorsi.
        let manual = &[0xc004, 0xc024, 0xc104, 0xc124][..2 * self.paths()];
        self.pw(up, 1 << 30, 1);
        let mut msb = [[0u8; 16]; 2];
        for i in 0..16 {
            for (k, a) in half.into_iter().enumerate() {
                self.pw(a, 0x1e, i as u32);
                msb[k][i] = self.p([0xc05c, 0xc080][k] + o, 0xff00_0000) as u8;
            }
        }
        let rest = [(0xc048, 0xc060), (0xc06c, 0xc084)].map(|(bias, dc)| self.p(bias + o, 0xffc) << 22 | self.p(dc + o, 0xff00_0000) + extra << 14);
        for k in 0..2 {
            for &a in manual {
                self.pw(a, 0x2_0000, 1);
            }
            let to = 0xc200 + 0x28 * path as u32 + 0x14 * k as u32;
            for (i, w) in msb[k].chunks_exact(4).rev().enumerate() {
                self.pw32(to + 4 * i as u32, u32::from_le_bytes([w[0], w[1], w[2], w[3]]));
            }
            self.pw32(to + 0x10, rest[k]);
            self.pw(to + 0x10, 1, 1);
        }
        self.pw(up, 1 << 30, 0);
    }

    /// Calibrazione I/Q. Ritorna i percorsi (bit) in cui una prova è fallita.
    pub fn iqk_bt(&mut self, at: Chan) -> u8 {
        self.pw(0x9fe0, ALL, 0);
        (0..PATHS).fold(0, |bad, path| bad | (self.iqk_path_bt(path, at) as u8) << path)
    }

    fn iqk_path_bt(&mut self, path: usize, at: Chan) -> bool {
        let (five, bw, g) = (at.five(), at.bw(), &GROUPS[at.five() as usize]);
        let p = path as u32;
        let o = p << 8;
        let bb = KEEP_BB.map(|a| self.p(a, ALL));
        let rf = KEEP_RF.map(|a| self.rf(path, a, RF));
        self.put(&IQK_SET);
        for path in 0..PATHS {
            self.tx_clock_bt(path, Some(DAC_960));
        }
        self.rx_clock_bt(Some(3));
        self.put(&IQK_CLOCK);
        self.pw(0x8104 + o, 1, 0);
        self.pw(0x8154 + o, 8, 0);
        self.pw(0x8138 + o, ALL, 0x4000_0000);
        self.pw(0x813c + o, ALL, 0x4000_0000);
        self.rfw(path, 5, 1, 0);
        self.rfw(path, 0x10005, 1, 0);
        self.pw(0x8008, ALL, 0x80);
        self.pw(0x8088, ALL, 0x81ff_010a);

        // Perdita dell'oscillatore: due giri, ognuno con la sua regolazione d'uscita.
        let first: &[(u32, u32, u32)] = if five { &[(0x60, 7, 1)] } else { &[(0x51, 0x80000, 0), (0x51, 0x800, 0), (0x52, 0x800, 1)] };
        for &(a, m, v) in first {
            self.rfw(path, a, m, v);
        }
        for (a, m, v) in [
            (0x55, 0x1f, 0),
            (0xef, 4, 1),
            (0x33, 0xff, if five { 0x80 } else { 0 }),
            (0, 0xffff0, 0x403e),
            (0x11, 3, 0),
            (0x11, 0x70, if five { 4 } else { 5 }),
        ] {
            self.rfw(path, a, m, v);
        }
        self.us(1);
        for (cmd, gain, q) in [(0x119, 0, 9), (0x319, 0x12, 0x24), (0x219, 0, 9), (0x319, 0x12, 0x24)] {
            self.rfw(path, 0x11, 0x1f000, gain);
            self.pw(0x5864, 1 << 29, 1);
            self.pw(0x81cc + o, 0x3f, q);
            if cmd == 0x119 {
                self.pw(0x802c, 0xfff, 0x21);
            }
            self.shot_bt(cmd + (p << 4));
            self.pw(0x5864, 1 << 29, 0);
        }

        let mut late = false;
        for i in 0..4 {
            self.rfw(path, 0x11, 3, 0);
            self.rfw(path, 0x11, 0x70, g.track[i]);
            self.rfw(path, 0x11, 0x1f000, g.gain[i]);
            self.pw(0x81cc + o, if five { ALL } else { 0x3f }, ITQT[i]);
            for (m, v) in [(0x100, 1), (0x10, 1), (4, 0), (3, i as u32)] {
                self.pw(0x8154 + o, m, v);
            }
            self.pw(0x802c, 0xfff, 9);
            self.shot_bt(0x419 + (p << 4));
            late = self.shot_bt(0x819 + (bw << 8) + (p << 4));
        }
        let tx = !late && self.p(0x8008, 1 << 26) != 0;
        if tx {
            self.pw(0x8124 + o, 0xf00, 0);
        }

        self.rx_width_bt(at.width == 80);
        self.pw(0x20fc, 0xffff_0000, 0x303);
        self.us(10);
        self.pw(0x20fc, 0xffff_0000, 0x3333);
        self.rfw(path, 0, 0xf0000, 0xc);
        self.rfw(path, 0x20, if five { 0x80 } else { 0x100 }, 1);
        let v = self.rf(path, 0x18, RF);
        self.rfw(path, 0x1f, RF, v);
        for i in 0..2 {
            self.rfw(path, 0, 0x3ff0, g.rx[i]);
            let (a, m2, m1) = if five { (0x8c, 0x7f, 0x180) } else { (0x83, 0x1fc00, 0x300) };
            self.rfw(path, a, m2, g.att2[i]);
            self.rfw(path, a, m1, g.att1[i]);
            for (m, v) in [(0x100, 1), (0x10, 0), (7, 2 * i as u32)] {
                self.pw(0x8154 + o, m, v);
            }
            // Prima il guadagno, poi la prova stretta e quella larga.
            for (k, cmd) in [0x509 + (p << 1), 0x609, 0xb09 + (bw << 8)].into_iter().enumerate() {
                if k < 2 {
                    self.rfw(path, 0x1e, RF, 0x8_0013);
                    self.us(200);
                }
                if k == 0 {
                    let v = self.rf(path, 0, RF);
                    self.pw(0x8024, RF, v);
                    self.pw(0x8044, 0xe000, g.agc[i]);
                }
                self.pw(0x5864, 1 << 29, 1);
                if k < 2 {
                    self.pw(0x802c, 0xfff_0000, 0x11);
                }
                late = self.shot_bt(cmd | 0x10 << p);
                self.pw(0x5864, 1 << 29, 0);
            }
        }
        let rx = !late && self.p(0x8008, 1 << 26) != 0;
        if rx {
            self.pw(0x8124 + o, 0xf, 0);
        }
        self.rfw(path, 0x20, 0x100, 0);

        // Filtri neutri: la correzione sta nella memoria della taratura.
        self.pw(0x8138 + o, ALL, 0x4000_0000);
        self.pw(0x813c + o, ALL, 0x4000_0000);
        self.shot_bt(0xe19 + (p << 4));
        self.pw(0x8008, ALL, 0);
        self.pw(0x8088, ALL, 0x8000_0000);
        self.pw(0x808c, ALL, 0);
        self.pw(0x8220, 1 << 16, 0);
        self.pw(0x8120 + o, 1 << 28, 0);
        self.rfw(path, 0xef, 4, 0);
        self.rfw(path, 0, 0xf0000, 3);
        self.rfw(path, 5, 1, 1);
        self.rfw(path, 0x10005, 1, 1);
        self.put(&IQK_RESTORE);
        for (a, v) in KEEP_BB.into_iter().zip(bb) {
            self.pw(a, ALL, v);
        }
        for (a, v) in KEEP_RF.into_iter().zip(rf) {
            self.rfw(path, a, RF, v);
        }
        late || tx || rx
    }

    /// Fa partire una prova e aspetta che finisca. Vero: non è finita.
    fn shot_bt(&mut self, cmd: u32) -> bool {
        self.pw(0x8000, ALL, cmd);
        self.ppoll(0xbff8, 0xff, 0x55, 8200);
        self.us(10);
        let late = !self.ppoll(0x80fc, 0xffff, 0x8000, 400);
        self.us(10);
        self.pw(0x8010, 0xff, 0);
        late
    }

    /// Orologi per la prova di ricezione; a 80 MHz vanno al doppio.
    fn rx_width_bt(&mut self, double: bool) {
        self.pw(0x20fc, 0xffff_0000, 0x303);
        self.rx_clock_bt(Some(1 + double as u32));
        self.us(1);
        self.pw(0x700, 1 << 24, 1);
        self.pw(0x700, 3 << 25, double as u32);
        for (a, m, v) in [
            (0xc0d4, 0xc00_0000, 3 - double as u32),
            (0xc0d8, 0x1e0, if double { 8 } else { 0xf }),
            (0xc0d4, 0x780, 8),
            (0xc0d4, 0x7800, 2),
        ] {
            self.pw(a, m, v);
            self.pw(a + 0x100, m, v);
        }
        self.pw(0xc0c4, 0x3e_0000, 0);
        self.pw(0x12b8, 1 << 30, 1);
        self.pw(0x32b8, 1 << 30, 1);
        self.us(1);
        self.pw(0x30c, 0xff << 24, 0xf);
        self.us(1);
        self.pw(0x30c, 0xff << 24, 3);
        self.pw(0x32c, 0xffff_0000, 0xa001);
        self.us(1);
        self.pw(0x32c, 0xffff_0000, 0xa041);
        self.pw(0x20fc, 0xffff_0000, 0x3333);
    }
}
