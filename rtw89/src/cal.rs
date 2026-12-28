//! Calibrazioni della radio e della banda base: resistenze e condensatori (RCK), convertitori
//! (DAC), componente continua in ricezione (RX DCK), squilibrio I/Q (IQK), oscillatore (LCK) e
//! misura della potenza trasmessa (TSSI). La predistorsione (DPK) resta spenta e scavalcata.
//!
//! Sequenze e costanti da rtw89 di Linux (`rtw8852b_rfk.c`), Copyright(c) 2019-2020 Realtek
//! Corporation, sotto licenza BSD-3-Clause (`rtw89/LICENSE-BSD`), riscritte. La scheda ha due
//! percorsi radio uguali: i registri di B stanno 0x2000 (o 0x100) sopra quelli di A.
//! La RTL8852BT ha convertitori e prova I/Q propri (`cal_bt.rs`), la RTL8851B quasi tutto (`cal_s.rs`).
use crate::bb::{band, Chan};
use crate::io::{Io, Model, ALL, RF};
use crate::rfk_tbl::*;
use crate::tbl_bt;
use haiku_nicdrv::Hw;

/// Percorsi radio delle due RTL8852.
pub const PATHS: usize = 2;
/// Registri salvati intorno alla calibrazione I/Q.
const KEEP_BB: [u32; 3] = [0x2344, 0x5800, 0x7800];
const KEEP_RF: [u32; 11] = [0xde, 0xdf, 0x8b, 0x90, 0x97, 0x85, 0x1e, 0, 2, 5, 0x10005];
/// Filtro neutro: quello che resta se la calibrazione I/Q non riesce.
const NEUTRAL: u32 = 0x4000_0002;

/// Guadagni di prova dei quattro gruppi, per la banda 2,4 GHz e per la 5 GHz.
struct Groups {
    rx: [u32; 4],
    att2: [u32; 4],
    att1: [u32; 4],
    track: [u32; 4],
    gain: [u32; 4],
    itqt: [u32; 4],
}
const GROUPS: [Groups; 2] = [
    Groups {
        rx: [0x212, 0x21c, 0x350, 0x360],
        att2: [0, 0, 0x28, 0x5f],
        att1: [3, 3, 2, 1],
        track: [4, 4, 6, 6],
        gain: [8, 0xe, 6, 0xe],
        itqt: [9, 0x12, 0x1b, 0x24],
    },
    Groups {
        rx: [0x190, 0x198, 0x350, 0x352],
        att2: [0xf, 0xf, 0x3f, 0x7f],
        att1: [3, 1, 0, 0],
        track: [3, 3, 6, 6],
        gain: [8, 0xe, 6, 0xe],
        itqt: [0x12, 0x12, 0x12, 0x1b],
    },
];

/// Una prova del motore di calibrazione.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shot {
    LokCoarse,
    LokFine,
    LokBuffer,
    Tx,
    Rx,
}

/// Dati di fabbrica per la misura della potenza (dalla memoria della scheda), per percorso.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tssi {
    pub cck: [i8; 6],
    pub ofdm: [i8; 19],
    pub trim: [i8; 8],
    pub thermal: u8,
}

/// Correzione della potenza col calore, per la banda in uso: giù e su, 30 passi.
pub type Delta = [[i8; 30]; 2];

impl<H: Hw> Io<H> {
    fn by_bb(&mut self, path: usize, on: bool) {
        self.rfw(path, 5, 1, on as u32);
    }

    pub fn rck(&mut self) {
        for path in 0..self.paths() {
            let keep = self.rf(path, 5, RF);
            self.by_bb(path, false);
            self.rfw(path, 0, 0xf0000, 3);
            self.rfw(path, 0x1b, RF, 0x240);
            self.rf_wait(path, 0x1c, 8, 30, |v| v != 0);
            let v = self.rf(path, 0x1b, 0x7c00);
            self.rfw(path, 0x1b, RF, v);
            self.rfw(path, 5, RF, keep);
        }
    }

    /// Aspetta un campo della radio, per al massimo `us`.
    pub(crate) fn rf_wait(&mut self, path: usize, a: u32, m: u32, us: u64, ok: impl Fn(u32) -> bool) -> bool {
        let end = self.hw.now_us() + us;
        loop {
            if ok(self.rf(path, a, m)) {
                return true;
            }
            if self.hw.now_us() > end {
                return false;
            }
            self.us(1);
        }
    }

    /// Aspetta che nessun percorso stia trasmettendo.
    pub fn wait_rx_mode(&mut self) {
        for path in 0..self.paths() {
            self.rf_wait(path, 0, 0xf0000, 5000, |v| v != 2);
        }
    }

    /// `tssi`: la misura della potenza è attiva e va sospesa.
    pub fn rx_dck(&mut self, tssi: bool) {
        if self.model == Model::S {
            return self.rx_dck_s(tssi);
        }
        for path in 0..PATHS {
            let hold = 0x5818 + ((path as u32) << 13);
            let (keep, tune) = (self.rf(path, 5, RF), self.rf(path, 0x92, 2));
            if tssi {
                self.pw(hold, 1 << 30, 1);
            }
            self.by_bb(path, false);
            self.rfw(path, 0x92, 2, 0);
            self.rfw(path, 0, 0xf0000, 3);
            self.rfw(path, 0x93, 0xf, 0);
            self.rfw(path, 0x92, 1, 0);
            self.rfw(path, 0x92, 1, 1);
            self.us(1000);
            self.rfw(path, 0x92, 2, tune);
            self.rfw(path, 5, RF, keep);
            if tssi {
                self.pw(hold, 1 << 30, 0);
            }
        }
    }

    /// Convertitori: falso se uno non finisce (i valori restano quelli di riposo, si lavora lo stesso).
    pub fn dac(&mut self) -> bool {
        match self.model {
            Model::B => {}
            Model::Bt => return self.dac_bt(),
            Model::S => return self.dac_s(),
        }
        let keep = [self.rf(0, 0, RF), self.rf(1, 0, RF)];
        self.w32(0x8040, 0xf);
        self.put(&AFE_INIT);
        let mut ok = self.drck();
        for v in [None, Some(0x337e1)] {
            for path in 0..PATHS {
                match v {
                    None => self.by_bb(path, false),
                    Some(v) => self.rfw(path, 0, RF, v),
                }
            }
        }
        self.pw(0xc0f4, 0x30, 0);
        self.pw(0xc1d4, 0x30, 0);
        ok &= self.addck(0) & self.addck(1);
        self.addck_reload();
        for path in 0..PATHS {
            self.rfw(path, 1, RF, 0);
        }
        ok &= self.dack_a() & self.dack_b();
        for path in 0..PATHS {
            self.rfw(path, 0, RF, keep[path]);
        }
        for path in 0..PATHS {
            self.by_bb(path, true);
        }
        ok
    }

    fn drck(&mut self) -> bool {
        self.pw(0xc0cc, 0x40, 1);
        let ok = self.ppoll(0xc0d0, 8, 1, 10_000);
        self.pw(0xc0cc, 0x40, 0);
        self.pw(0xc094, 0x200, 1);
        self.us(1);
        self.pw(0xc094, 0x200, 0);
        let v = self.p(0xc0d0, 0xf8000);
        self.pw(0xc0cc, 0x200, 0);
        self.pw(0xc0cc, 0x1f, v);
        ok
    }

    fn addck(&mut self, path: usize) -> bool {
        let (o, up) = ((path as u32) << 8, 0x12b8 + ((path as u32) << 13));
        self.pw(up, 1 << 30, 1);
        self.pw(0x32c, 1 << 30, 0);
        self.pw(0x32c, 1 << 22, 0);
        self.pw(0x32c, 1 << 22, 1);
        self.pw(0x30c, 0xf << 24, 0xf);
        self.pw(0x32c, 1 << 16, 0);
        self.pw(0xc0d4 + o, 2, 1);
        self.pw(0x30c, 0xf << 24, 3);
        self.observe(path);
        self.pw(0xc0f4 + o, 0x800, 1);
        self.pw(0xc0f4 + o, 0x800, 0);
        self.us(1);
        self.pw(0xc0f4 + o, 0x300, 1);
        let ok = self.ppoll(0xc0fc + o, 1, 1, 10_000);
        self.observe(path);
        self.pw(0xc0d4 + o, 2, 0);
        self.pw(0x32c, 1 << 16, 1);
        self.pw(0x30c, 0xf << 24, 0xc);
        self.pw(0x32c, 1 << 30, 1);
        self.pw(up, 1 << 30, 0);
        ok
    }

    /// Punta l'osservatorio interno sul convertitore del percorso, come il driver di riferimento
    /// (che poi stampa la media: qui non serve).
    fn observe(&mut self, path: usize) {
        self.put(if path == 0 { &CHECK_ADDC_A } else { &CHECK_ADDC_B });
    }

    fn addck_reload(&mut self) {
        let mut d = [(0, 0); PATHS];
        for (path, d) in d.iter_mut().enumerate() {
            let o = (path as u32) << 8;
            self.pw(0xc0f4 + o, 0x300, 0);
            *d = (self.p(0xc0fc + o, 0xffc00), self.p(0xc0fc + o, 0x3ff));
        }
        for (path, (i, q)) in d.into_iter().enumerate() {
            let o = (path as u32) << 8;
            self.pw(0xc0f0 + o, 0x3ff0000, i);
            self.pw(0xc0f4 + o, 0xf, q >> 6);
            self.pw(0xc0f0 + o, 0xfc000000, q & 0x3f);
            self.pw(0xc0f4 + o, 0x30, 3);
        }
    }

    fn dack_a(&mut self) -> bool {
        self.put(&DACK_S0_1);
        let mut ok = self.dack_done(|w| w.p(0xc040, 1 << 31) != 0 && w.p(0xc064, 1 << 31) != 0);
        self.put(&DACK_S0_2);
        ok &= self.dack_done(|w| w.p(0xc05c, 4) != 0 && w.p(0xc080, 4) != 0);
        self.put(&DACK_S0_3);
        self.dack_dump(0);
        ok
    }

    fn dack_b(&mut self) -> bool {
        self.put(&DACK_S1_1);
        let mut ok = self.dack_done(|w| w.p(0xc140, 1 << 31) != 0 || w.p(0xc164, 1 << 31) != 0);
        self.put(&DACK_S1_2);
        ok &= self.dack_done(|w| w.p(0xc15c, 4) != 0 || w.p(0xc180, 4) != 0);
        self.put(&DACK_S1_3);
        self.put(&CHECK_DADC_EN_B);
        self.observe(1);
        self.put(&CHECK_DADC_DIS_B);
        self.dack_dump(1);
        ok
    }

    fn dack_done(&mut self, ok: impl Fn(&mut Self) -> bool) -> bool {
        let end = self.hw.now_us() + 10_000;
        while !ok(self) {
            if self.hw.now_us() > end {
                return false;
            }
        }
        true
    }

    /// Scorre i risultati: la lettura lascia i selettori sull'ultima posizione, come il riferimento.
    fn dack_dump(&mut self, path: u32) {
        let (o, up) = (path << 8, 0x12b8 + (path << 13));
        self.pw(up, 1 << 30, 1);
        for i in 0..16 {
            self.pw(0xc000 + o, 0x1e, i);
            self.pw(0xc020 + o, 0x1e, i);
        }
        self.pw(up, 1 << 30, 0);
    }

    /// Predistorsione: misura quanto arretrare e la scavalca.
    pub fn dpk_off(&mut self) {
        if self.model == Model::S {
            return self.mask32(0xd230, 0x3_ffff, 0x2_1861);
        }
        if self.p(0x44a0, 0x1f000) + self.p(0x44a0, 0x7f) >= 44 {
            for path in 0..PATHS as u32 {
                self.pw(0x81bc + (path << 8), 0x7fffff, 0x7f7f7f);
            }
        }
    }

    pub fn dpk_bypass(&mut self) {
        if self.model == Model::S {
            return self.pw(0x81bc, 0xf000_0000, 0);
        }
        // La taratura I/Q lascia gli orologi dei convertitori a modo suo: qui tornano a posto.
        self.pw(0x30c, 0xff00_0000, 0x13);
        self.pw(0x32c, 0xffff_0000, 0x41);
        if self.model == Model::Bt {
            self.pw(0x81bc, 1 << 24, 0);
            return self.pw(0x82bc, 1 << 24, 0);
        }
        for path in 0..PATHS {
            let order = 3 >> self.p(0x80a0, 3);
            self.pw(0x81bc + ((path as u32) << 8), 0xff00_0000, order << 1);
        }
    }

    /// Calibrazione I/Q di trasmissione e ricezione. Ritorna i percorsi (bit)
    /// in cui una prova è fallita: lì resta il filtro neutro.
    pub fn iqk(&mut self, at: Chan, times: u8) -> u8 {
        match self.model {
            Model::B => {}
            Model::Bt => return self.iqk_bt(at),
            Model::S => return self.iqk_s(at) as u8,
        }
        self.pw(0x9fe0, ALL, 0);
        let mut bad = 0;
        for path in 0..PATHS {
            bad |= (self.iqk_path(path, at, times + path as u8) as u8) << path;
        }
        bad
    }

    fn iqk_path(&mut self, path: usize, at: Chan, times: u8) -> bool {
        let (five, bw) = (at.five(), at.bw());
        let p = path as u32;
        let o = p << 8;
        self.rf(path, 0x18, RF);
        self.pw(0x9fe0, 0xff00_0000, 0x2a);
        self.pw(0x9fe4, 0xf << (p * 16), five as u32);
        self.pw(0x9fe4, 0xf0 << (p * 16), bw);
        self.pw(0x9fe4, 0xff00 << (p * 16), at.center as u32);
        let bb = KEEP_BB.map(|a| self.p(a, ALL));
        let rf = KEEP_RF.map(|a| self.rf(path, a, RF));
        self.put(&IQK_SET);
        self.pw(0x8104 + o, 1, 0);
        self.pw(0x8154 + o, 8, 0);
        self.by_bb(path, false);
        self.rfw(path, 0x10005, 1, 0);
        self.pw(0x8008, ALL, 0x80);
        self.pw(0x8088, ALL, 0x81ff_010a);

        self.pw(0x12b8, 1 << 30, 1);
        self.pw(0x32b8, 1 << 30, 1);
        self.us(1);
        self.pw(0x30c, 0xff << 24, 0x1f);
        self.us(1);
        self.pw(0x30c, 0xff << 24, 0x13);
        self.pw(0x32c, 0xffff_0000, 1);
        self.us(1);
        self.pw(0x32c, 0xffff_0000, 0x41);
        let (mut coarse, mut fine) = (false, false);
        for bias in 1..=3 {
            self.lok_table(path, five, bias);
            self.tx_setting(path, five);
            let bad;
            (coarse, fine, bad) = self.lok(path, five);
            if !bad {
                break;
            }
        }
        let tx = self.tx_groups(path, five, bw);
        self.rx_clock(at.width == 80);
        self.rfw(path, 0, 0xf0000, 0xc);
        self.rfw(path, 0x20, if five { 0x80 } else { 0x100 }, 1);
        let v = self.rf(path, 0x18, RF);
        self.rfw(path, 0x1f, RF, v);
        let rx = self.rx_groups(path, five, bw);

        for (i, f) in [coarse, fine, tx, rx].into_iter().enumerate() {
            self.pw(0x9fe0, 1 << (i as u32 + p * 4), f as u32);
        }
        self.pw(0x9fe8, 0xff00, times as u32);
        let bad = self.p(0x9fe0, 0xf << (p * 4)) != 0;
        self.pw(0x9fe8, 0xff0000 << (p * 4), bad as u32);

        // Risultati nei filtri a banda larga; se una prova è fallita, il filtro neutro.
        self.pw(0x8138 + o, ALL, if tx { NEUTRAL } else { NEUTRAL & !2 });
        self.pw(0x813c + o, ALL, if rx { NEUTRAL } else { NEUTRAL & !2 });
        self.pw(0x8000, ALL, 0xe19 + (p << 4));
        self.shot_result();
        self.pw(0x8010, 0xff, 0);
        self.pw(0x8008, ALL, 0);
        self.pw(0x8088, ALL, 0x8000_0000);
        self.pw(0x8120, 1 << 28, 0);
        self.pw(0x8220, 1 << 28, 0);
        self.pw(0x8220, 1 << 16, 0);
        self.rfw(path, 0xef, 4, 0);
        self.rfw(path, 0xef, 4, 0);
        self.rfw(path, 0, 0xf0000, 3);
        self.by_bb(path, true);
        self.rfw(path, 0x10005, 1, 1);
        self.put(&IQK_RESTORE);
        for (a, v) in KEEP_BB.into_iter().zip(bb) {
            self.pw(a, ALL, v);
        }
        for (a, v) in KEEP_RF.into_iter().zip(rf) {
            self.rfw(path, a, RF, v);
        }
        tx || rx
    }

    /// Fa partire una prova e aspetta l'esito. Vero: fallita.
    fn shot(&mut self, path: usize, k: Shot, bw: u32) -> bool {
        let who = 1 << (4 + path as u32);
        let (hold, cmd) = match k {
            Shot::LokCoarse => (1, 0x108),
            Shot::LokFine => (1, 0x208),
            Shot::LokBuffer => (1, 0x308),
            Shot::Tx => (0, 0x808 + (bw << 8)),
            Shot::Rx => (1, 0xb08 + (bw << 8)),
        };
        self.pw(0x5864, 1 << 29, hold);
        self.pw(0x8000, ALL, (cmd | who) + 1);
        self.us(1);
        let bad = self.shot_result();
        self.pw(0x5864, 1 << 29, 0);
        bad
    }

    fn shot_result(&mut self) -> bool {
        let ended = self.ppoll(0xbff8, 0xff, 0x55, 8200);
        self.us(200);
        let bad = !ended || self.p(0x8008, 1 << 26) != 0;
        self.pw(0x8010, 0xff, 0);
        self.p(0x8008, ALL);
        bad
    }

    fn lok_table(&mut self, path: usize, five: bool, bias: u32) {
        self.rfw(path, 0xef, RF, 2);
        self.rfw(path, 0x33, RF, five as u32);
        self.rfw(path, 0x3f, RF, bias);
        self.rfw(path, 0xef, RF, 0);
        self.rfw(path, 0x7c, 0x20, 1);
    }

    fn tx_setting(&mut self, path: usize, five: bool) {
        let first: &[(u32, u32, u32)] = if five {
            &[(0x85, 3, 0), (0x60, 7, 1)]
        } else {
            &[(0x90, 0x300, 0), (0x51, 0x80000, 0), (0x51, 0x800, 0), (0x52, 0x800, 1)]
        };
        for &(a, m, v) in first {
            self.rfw(path, a, m, v);
        }
        self.rfw(path, 0x55, 0x1f, 0);
        self.rfw(path, 0xef, 4, 1);
        self.rfw(path, 0x33, 0xff, if five { 0x80 } else { 0 });
        self.rfw(path, 0, 0xffff0, 0x403e);
        self.us(1);
    }

    /// Perdita dell'oscillatore. Ritorna: prova larga fallita, prova fine fallita, risultato fuori
    /// dai limiti (da rifare).
    fn lok(&mut self, path: usize, five: bool) -> (bool, bool, bool) {
        let o = (path as u32) << 8;
        self.pw(0x802c, 0xfff, 0x21);
        self.rfw(path, 0x11, 3, 0);
        self.rfw(path, 0x11, 0x70, if five { 4 } else { 6 });
        self.rfw(path, 0x11, 0x1f000, 0);
        self.pw(0x81cc + o, ALL, 9);
        let coarse = self.shot(path, Shot::LokCoarse, 0);
        self.rfw(path, 0x11, 0x1f000, 0x12);
        self.pw(0x81cc + o, ALL, 0x24);
        self.shot(path, Shot::LokBuffer, 0);
        self.rfw(path, 0x11, 0x1f000, 0);
        self.pw(0x81cc + o, ALL, 9);
        self.pw(0x802c, 0xfff, 0x21);
        let fine = self.shot(path, Shot::LokFine, 0);
        self.rfw(path, 0x11, 0x1f000, 0x12);
        self.pw(0x81cc + o, ALL, 0x24);
        self.shot(path, Shot::LokBuffer, 0);
        let v = self.rf(path, 0x58, RF);
        let core = [v >> 15 & 0x1f, v >> 10 & 0x1f].iter().all(|x| (2..=0x1d).contains(x));
        let v = self.rf(path, 0xa, RF);
        let buffer = [v >> 14 & 0x3f, v >> 4 & 0x3f].iter().all(|x| (2..=0x3d).contains(x));
        (coarse, fine, !core || !buffer)
    }

    fn tx_groups(&mut self, path: usize, five: bool, bw: u32) -> bool {
        let (p, g) = (path as u32, &GROUPS[five as usize]);
        let o = p << 8;
        let mut any = false;
        for i in 0..4 {
            self.rfw(path, 0x11, 3, 0);
            self.rfw(path, 0x11, 0x70, g.track[i]);
            self.rfw(path, 0x11, 0x1f000, g.gain[i]);
            self.pw(0x81cc + o, ALL, g.itqt[i]);
            self.pw(0x8154 + o, 0x100, 1);
            self.pw(0x8154 + o, 0x10, 1);
            self.pw(0x8154 + o, 4, 0);
            self.pw(0x8154 + o, 3, i as u32);
            self.pw(0x8010, 0xff, 0);
            let bad = self.shot(path, Shot::Tx, bw);
            self.pw(0x9fe0, 1 << (8 + i as u32 + p * 4), bad as u32);
            any |= bad;
        }
        self.pw(0x8124 + o, 0xf00, if any { 0 } else { 5 });
        any
    }

    fn rx_groups(&mut self, path: usize, five: bool, bw: u32) -> bool {
        let (p, g) = (path as u32, &GROUPS[five as usize]);
        let o = p << 8;
        let mut any = false;
        for i in 0..4 {
            self.rfw(path, 0, 0x3ff0, g.rx[i]);
            let (a, m2, m1) = if five { (0x8c, 0x7f, 0x180) } else { (0x83, 0x1fc00, 0x300) };
            self.rfw(path, a, m2, g.att2[i]);
            self.rfw(path, a, m1, g.att1[i]);
            self.pw(0x8154 + o, 0x100, 1);
            self.pw(0x8154 + o, 0x10, 0);
            self.pw(0x8154 + o, 7, i as u32);
            let bad = self.shot(path, Shot::Rx, bw);
            self.pw(0x9fe0, 1 << (16 + i as u32 + p * 4), bad as u32);
            any |= bad;
        }
        self.rfw(path, 0x20, 0x80, 0);
        self.pw(0x8124 + o, 0xf, if any { 0 } else { 5 });
        any
    }

    /// Orologi di ricezione; a 80 MHz vanno al doppio.
    fn rx_clock(&mut self, double: bool) {
        self.pw(0x12b8, 1 << 30, 1);
        self.pw(0x32b8, 1 << 30, 1);
        self.us(1);
        self.pw(0x30c, 0xff << 24, 0xf);
        self.us(1);
        self.pw(0x30c, 0xff << 24, 3);
        self.pw(0x32c, 0xffff_0000, 0xa001);
        self.us(1);
        self.pw(0x32c, 0xffff_0000, 0xa041);
        for a in [0x12a0, 0x32a0] {
            self.pw(a, 0x70000, 1 + double as u32);
            self.pw(a, 0x80000, 1);
        }
        self.pw(0x700, 1 << 24, 1);
        self.pw(0x700, 3 << 25, double as u32);
    }

    /// Canale e larghezza nella radio, con l'aggancio dell'oscillatore.
    pub fn rf_channel(&mut self, at: Chan) {
        let ch = at.center;
        let word = |v: u32| {
            let v = v & !(0x30000 | 0xf000 | 0x300 | 0xff) | ch as u32 | 0x1000;
            v | if ch > 14 { 0x10100 } else { 0 }
        };
        let two = self.paths() > 1;
        let regs = || [(0, 0x18), (1, 0x18), (0, 0x10018), (1, 0x10018)].into_iter().filter(move |r| two || r.0 == 0);
        for (path, a) in regs() {
            let v = word(self.rf(path, a, RF));
            if (path, a) == (0, 0x18) {
                if self.synth(v) {
                    self.lock_check();
                }
            } else {
                self.rfw(path, a, RF, v);
            }
            self.rfw(path, 0xcf, 1, 0);
            self.rfw(path, 0xcf, 1, 1);
        }
        for (path, a) in regs() {
            let v = self.rf(path, a, RF) & !0xfc00 | (3 - at.bw()) << 10 | 0x1000;
            self.rfw(path, a, RF, v);
        }
        for path in 0..self.paths() {
            self.rfw(path, 0xee, 4, 1);
            self.rfw(path, 0x33, 0x1f, 0x12);
            self.rfw(path, 0x3f, 0x3f, 0x1b - 8 * at.bw());
            self.rfw(path, 0xee, 4, 0);
        }
    }

    /// Scrive il canale nel sintetizzatore e aspetta che si fermi. Vero: fermo.
    fn synth(&mut self, v: u32) -> bool {
        let keep = self.rf(0, 0xb1, RF);
        let bt = self.model == Model::Bt;
        self.rfw(0, 0xb1, 0x1c0, 1);
        if bt {
            self.rfw(0, 0xd3, 0x100, 1);
        }
        self.rfw(0, 0x18, RF, v);
        let ok = self.rf_wait(0, 0xb7, 0x100, 1000, |v| v == 0);
        if bt {
            self.rfw(0, 0xd3, 0x100, 0);
        }
        self.rfw(0, 0xb1, RF, keep);
        ok
    }

    fn locked(&mut self) -> bool {
        self.rf(0, 0xc5, 0x8000) != 0
    }

    /// Se l'oscillatore non si è agganciato lo si scuote, sempre più forte.
    fn lock_check(&mut self) {
        if !self.locked() {
            for (m, v) in [(0x100, 1), (0x40, 0), (0x40, 1), (0x100, 0)] {
                self.rfw(0, 0xd5, m, v);
            }
        }
        self.us(10);
        if !self.locked() {
            self.resynth();
        }
        if !self.locked() {
            for a in [0xa0, 0xaf] {
                let v = self.rf(0, a, RF);
                self.rfw(0, a, RF, v);
            }
            self.rfw(0, 0xdd, 0x10, 1);
            self.rfw(0, 0xa0, 0xc, 0);
            self.rfw(0, 0xa0, 0xc, 3);
            self.rfw(0, 0xdd, 0x10, 0);
            self.resynth();
        }
    }

    fn resynth(&mut self) {
        self.rfw(0, 0xd3, 0x100, 1);
        let v = self.rf(0, 0x18, RF);
        self.synth(v);
        self.rfw(0, 0xd3, 0x100, 0);
    }

    /// Misura della potenza trasmessa, con l'allineamento di fabbrica della banda. Alla RTL8852BT,
    /// se non è `full`, si danno solo i valori che cambiano col canale.
    pub fn tssi(&mut self, at: Chan, t: &[Tssi; PATHS], delta: &[Delta; PATHS], full: bool) {
        if self.model == Model::S {
            return self.tssi_s(at, &t[0], &delta[0], full);
        }
        let (ch, five, bt) = (at.center, at.five(), self.model == Model::Bt);
        let full = full || !bt;
        for o in [0x5800, 0x7800] {
            self.pw(o + 0x20, 1 << 31, 0);
            self.pw(o + 0x18, 0x1800_0000, 1);
            self.pw(o + 0xe4, 0x4000, 1);
        }
        for path in 0..PATHS {
            self.rfw(path, 0x7f, if five { 0x100 } else { 2 }, 1);
            self.put_or(&TSSI_SYS, if bt { &tbl_bt::TSSI_SYS } else { &[] });
            if bt {
                self.pw(0x704, 0x300, (at.width == 80) as u32);
            }
            let a = path == 0;
            self.put(match (a, five) {
                (true, false) => &TSSI_SYS_A_2G,
                (true, true) => &TSSI_SYS_A_5G,
                (false, false) => &TSSI_SYS_B_2G,
                (false, true) => &TSSI_SYS_B_5G,
            });
            if full {
                self.put_or(if a { &TSSI_INIT_TXPWR_A } else { &TSSI_INIT_TXPWR_B }, if bt { &tbl_bt::TSSI_INIT_TXPWR[path] } else { &[] });
                self.put(if a { &TSSI_INIT_TXPWR_HE_TB_A } else { &TSSI_INIT_TXPWR_HE_TB_B });
                self.put(if a { &TSSI_DCK_A } else { &TSSI_DCK_B });
            }
            self.thermal(path, t[path].thermal, &delta[path]);
            if full {
                self.put(if a { &TSSI_DAC_GAIN_A } else { &TSSI_DAC_GAIN_B });
                let slope = match (a, five) {
                    (true, false) => &TSSI_SLOPE_A_2G,
                    (true, true) => &TSSI_SLOPE_A_5G,
                    (false, false) => &TSSI_SLOPE_B_2G,
                    (false, true) => &TSSI_SLOPE_B_5G,
                };
                self.put_or(slope, if bt && five { &tbl_bt::TSSI_SLOPE_5G[path] } else { &[] });
            }
            let align: &[_] = match (a, ch) {
                (true, 0..=14) => &TSSI_ALIGN_A_2G_ALL,
                (true, 15..=64) => &TSSI_ALIGN_A_5G1_ALL,
                (true, 65..=144) => &TSSI_ALIGN_A_5G2_ALL,
                (true, _) => &TSSI_ALIGN_A_5G3_ALL,
                (false, 0..=14) => &TSSI_ALIGN_B_2G_ALL,
                (false, 15..=64) => &TSSI_ALIGN_B_5G1_ALL,
                (false, 65..=144) => &TSSI_ALIGN_B_5G2_ALL,
                (false, _) => &TSSI_ALIGN_B_5G3_ALL,
            };
            self.put_or(align, if bt { tbl_bt::TSSI_ALIGN[path][band(ch)] } else { &[] });
            if full {
                self.put(if a { &TSSI_SLOPE_A } else { &TSSI_SLOPE_B });
            }
        }
        for path in 0..PATHS {
            let o = 0x5800 + ((path as u32) << 13);
            self.pw(o + 0x14, 0x800, 0);
            self.pw(o + 0xe4, 0xff800, 0x10);
            self.pw(o + 0xe4, 0x4000, 0);
            self.pw(o + 0x20, 1 << 31, 0);
            self.pw(o + 0x20, 1 << 31, 1);
            self.rfw(path, 0x10055, 0x80, 1);
            self.pw(o + 0x18, 0x1800_0000, 3);
            self.pw(o + 0x18, 0xff, 0xc0);
            self.pw(o + 0x18, 1 << 28, 0);
            self.pw(o + 0x18, 1 << 28, 1);
        }
        for (path, t) in t.iter().enumerate() {
            self.tssi_factory(path, ch, t);
        }
    }

    /// Correzioni di fabbrica della potenza per il canale.
    pub(crate) fn tssi_factory(&mut self, path: usize, ch: u8, t: &Tssi) {
        let (cck, ofdm, trim) = groups(ch);
        let o = 0x5800 + ((path as u32) << 13);
        let trim = t.trim[trim] as i32;
        // Un centro a cavallo di due gruppi ne prende la media.
        let ofdm = if ch > 14 && (ch - if ch > 144 { 149 } else { 36 }) % 8 > 4 { (t.ofdm[ofdm] as i32 + t.ofdm[ofdm + 1] as i32) / 2 } else { t.ofdm[ofdm] as i32 };
        for (regs, v) in [(&[0x58, 0x60][..], t.cck[cck] as i32), (&[0x38, 0x40, 0x48, 0x50, 0x28, 0x30], ofdm)] {
            for r in regs {
                self.pw(o + r, 0x3ff000, (v + trim) as u32);
            }
        }
    }

    /// Tabella dello scostamento della potenza secondo il calore (64 passi, metà per verso).
    pub(crate) fn thermal(&mut self, path: usize, thermal: u8, d: &Delta) {
        let o = (path as u32) << 13;
        self.pw(0x5810 + o, 1 << 16, 0);
        self.pw(0x5810 + o, 1 << 24, 1);
        let known = thermal != 0xff;
        let t = if known { thermal as u32 } else { 32 };
        self.pw(0x5810 + o, 0xfc00, t);
        self.pw(0x5864 + o, 0x3f0_0000, t);
        let mut table = [0u8; 64];
        if known {
            for i in 0..32 {
                table[i] = d[0][i.min(29)].wrapping_neg() as u8;
                table[63 - i] = d[1][(i + 1).min(29)] as u8;
            }
        }
        for (i, w) in table.chunks_exact(4).enumerate() {
            self.pw32(0x5c00 + o + 4 * i as u32, u32::from_le_bytes([w[0], w[1], w[2], w[3]]));
        }
        self.pw(0x5864 + o, 1 << 26, 1);
        self.pw(0x5864 + o, 1 << 26, 0);
    }
}

/// Gruppo di canali dei dati di fabbrica: CCK, OFDM, correzione.
fn groups(ch: u8) -> (usize, usize, usize) {
    let c = ch as usize;
    let g2 = match ch {
        0..=2 => 0,
        3..=5 => 1,
        6..=8 => 2,
        9..=11 => 3,
        _ => 4,
    };
    match ch {
        0..=14 => (if ch == 14 { 5 } else { g2 }, g2, (ch > 8) as usize),
        15..=64 => (0, 5 + (c.max(36) - 36) / 8, 2 + (ch > 48) as usize),
        65..=144 => (0, 9 + (c.max(100) - 100) / 8, 4 + (c.max(100) - 100) / 16),
        _ => (0, 15 + (c.clamp(149, 177) - 149) / 8, 7),
    }
}
