//! Banda base: tabelle del file, guadagni, canale e percorsi delle antenne.
//! Registri e valori dal driver rtw89 di Linux (BSD-3-Clause, vedi `LICENSE-BSD`).
use crate::efuse::Efuse;
use crate::file::{File, Table};
use crate::io::{Io, Model, ALL};
use haiku_nicdrv::Hw;

/// Canale su cui si lavora: quello dell'AP (da 20 MHz) e quello largo che lo contiene.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chan {
    pub ch: u8,
    /// Centro del canale largo; uguale a `ch` a 20 MHz.
    pub center: u8,
    /// 20, 40 o 80 MHz.
    pub width: u8,
}

impl Chan {
    pub fn narrow(ch: u8) -> Self {
        Chan { ch, center: ch, width: 20 }
    }
    pub fn five(&self) -> bool {
        self.ch > 14
    }
    /// Larghezza come la contano i registri: 0, 1, 2.
    pub fn bw(&self) -> u32 {
        (self.width / 40) as u32
    }
    /// Posto del canale da 20 in quello largo: dispari sopra il centro, pari sotto, dal più vicino.
    pub fn slot(&self) -> u32 {
        match self.width {
            20 => 0,
            _ if self.ch > self.center => (self.ch - self.center) as u32 >> 1,
            _ => (self.center - self.ch) as u32 / 2 + 1,
        }
    }
}

/// Guadagni di taratura, dal file: per banda (2.4, 5 bassa, 5 media, 5 alta) e percorso.
#[derive(Clone, Copy, Default)]
pub struct Gains {
    lna: [[[u8; 7]; 2]; 4],
    tia: [[[u8; 2]; 2]; 4],
    /// Scarti del segnale misurato: 20 MHz, 40 MHz (intero, basso, alto), 80 MHz.
    rpl20: [[i8; 2]; 4],
    rpl40: [[[i8; 3]; 2]; 4],
    rpl80: [[[i8; 11]; 2]; 4],
    /// Valori di fabbrica dei registri, letti dopo le tabelle.
    offset_base: i32,
    rssi_base: i32,
}

/// Quattro bande dei guadagni: 2.4, 36–64, 100–144, da 149.
pub(crate) fn band(ch: u8) -> usize {
    match ch {
        ..=14 => 0,
        ..=64 => 1,
        ..=144 => 2,
        _ => 3,
    }
}

impl Gains {
    pub fn read(t: &Table, rfe: u8, cv: u8) -> Option<Self> {
        let mut g = Gains::default();
        t.walk(rfe, cv, |a, v| {
            let [kind, b, path, what] = [a as u8, (a >> 16) as u8, (a >> 8) as u8, (a >> 24) as u8];
            let (b, path) = (b as usize, path as usize);
            if b >= 4 || path >= 2 {
                return;
            }
            let bytes = v.to_le_bytes();
            match (what, kind) {
                (0, 0) => g.lna[b][path][..4].copy_from_slice(&bytes),
                (0, 1) => g.lna[b][path][4..].copy_from_slice(&bytes[..3]),
                (0, 2) => g.tia[b][path].copy_from_slice(&bytes[..2]),
                (1, _) => {
                    // Larghezza del canale e primo sottocanale (0: intero).
                    let (bw, first) = (kind >> 4, (kind & 0xf) as usize);
                    let (row, n): (&mut [i8], usize) = match bw {
                        0 => (core::slice::from_mut(&mut g.rpl20[b][path]), 1),
                        1 => (&mut g.rpl40[b][path], if first == 0 { 1 } else { 2 }),
                        2 => (&mut g.rpl80[b][path], match first { 0 => 1, 9 => 2, _ => 4 }),
                        _ => return,
                    };
                    for (x, v) in row.iter_mut().skip(first).zip(&bytes[..n]) {
                        *x = *v as i8;
                    }
                }
                _ => {}
            }
        })
        .then_some(g)
    }
}

/// Registri dei guadagni: 2.4 GHz e 5 GHz per ogni percorso, maschera.
const LNA: [([u32; 2], [u32; 2], u32); 7] = [
    ([0x4678, 0x475c], [0x45dc, 0x4740], 0xff_0000),
    ([0x4678, 0x475c], [0x45dc, 0x4740], 0xff00_0000),
    ([0x467c, 0x4760], [0x4660, 0x4744], 0xff),
    ([0x467c, 0x4760], [0x4660, 0x4744], 0xff00),
    ([0x467c, 0x4760], [0x4660, 0x4744], 0xff_0000),
    ([0x467c, 0x4760], [0x4660, 0x4744], 0xff00_0000),
    ([0x4680, 0x4764], [0x4664, 0x4748], 0xff),
];
const TIA: [([u32; 2], [u32; 2], u32); 2] =
    [([0x4680, 0x4764], [0x4664, 0x4748], 0xff_0000), ([0x4680, 0x4764], [0x4664, 0x4748], 0xff00_0000)];

/// Soglie dello scarto di frequenza per le velocità CCK, canali da 1 a 14.
const SCO_BARKER: [u32; 14] = [
    0x1cfea, 0x1d0e1, 0x1d1d7, 0x1d2cd, 0x1d3c3, 0x1d4b9, 0x1d5b0, 0x1d6a6, 0x1d79c, 0x1d892, 0x1d988, 0x1da7f, 0x1db75,
    0x1ddc4,
];
const SCO_CCK: [u32; 14] = [
    0x27de3, 0x27f35, 0x28088, 0x281da, 0x2832d, 0x2847f, 0x285d2, 0x28724, 0x28877, 0x289c9, 0x28b1c, 0x28c6e, 0x28dc1,
    0x290ed,
];
/// Filtro d'uscita delle velocità CCK; il canale 14 ne ha uno suo.
const SHAPE: [u32; 8] = [0x23d23ff, 0x29b354, 0xfc1c8, 0xfdb053, 0xf86f9a, 0x6faef92, 0xfe5fcc, 0xffdff5];
const SHAPE_14: [u32; 8] = [0x23b13ff, 0x1c42de, 0xfdb0ad, 0xf60f6e, 0xfd8f92, 0x602d011, 0x1c02c, 0xfff00a];

/// Compensazione della frequenza centrale.
fn sco(ch: u8) -> u32 {
    match ch {
        1 => 109,
        2..=6 => 108,
        7..=10 => 107,
        11..=14 => 106,
        36..=38 => 51,
        40..=58 => 50,
        60..=64 => 49,
        100..=102 => 48,
        104..=126 => 47,
        128..=151 => 46,
        _ => 45,
    }
}

/// Numero del canale come lo riporta la banda base nelle trame ricevute.
pub(crate) fn code(ch: u8) -> u32 {
    let (group, first) = match ch {
        ..=14 => return ch as u32,
        ..=64 => (2, 36),
        ..=128 => (3, 100),
        ..=144 => (4, 132),
        _ => (5, 149),
    };
    group << 4 | (ch as u32 - first) >> 1
}

impl<H: Hw> Io<H> {
    /// Scrive le tabelle della banda base e della calibrazione (`Table`), attese comprese.
    pub fn table(&mut self, t: &Table, rfe: u8, cv: u8) -> bool {
        t.walk(rfe, cv, |a, v| match a {
            0xf9..=0xfe => self.us([1, 5, 50, 1000, 5000, 50_000][(a - 0xf9) as usize]),
            _ if v == 0xbabe_cafe => {}
            _ => self.pw32(a, v),
        })
    }

    /// Tabella della radio `path`. I registri della seconda pagina vanno anche al firmware:
    /// `keep` li riceve già impacchettati.
    pub fn radio_table(&mut self, path: usize, t: &Table, rfe: u8, cv: u8, mut keep: impl FnMut(u32)) -> bool {
        t.walk(rfe, cv, |a, v| {
            if a == 0xfe {
                return self.us(50_000);
            }
            self.rfw(path, a, crate::io::RF, v);
            if a >= 0x100 {
                keep(a << 20 | v);
            }
        })
    }

    /// Dopo le tabelle: valori di partenza dei guadagni, potenze per stazione a zero.
    pub fn bb_ready(&mut self, g: &mut Gains) {
        self.pw(0xd7c, 2, 0);
        if self.paths() > 1 {
            self.pw(0x2d7c, 2, 0);
        }
        for a in (0xd36c..=0xd568).step_by(4) {
            self.w32(a, 0);
        }
        g.offset_base = self.p(0x49b0, 0xff) as i8 as i32;
        g.rssi_base = self.p(0x4a00, 0xff) as i8 as i32;
    }

    /// Mette in pausa ricezione e misure per cambiare canale; `on` le riprende.
    pub fn channel_guard(&mut self, on: bool, ch: u8) {
        if on {
            self.ppdu(true);
            self.pw(0x20fc, 0xff00_0000, 0);
        } else {
            self.ppdu(false);
        }
        // La RTL8852BT non sospende l'altro registro della misura di potenza.
        let hold: &[u32] = self.model.pick(&[0x58dc, 0x5818, 0x78dc, 0x7818][..], &[0x5818, 0x7818], &[0x58dc, 0x5818]);
        let two = self.paths() > 1;
        for &a in hold {
            self.pw(a, 1 << 30, !on as u32);
        }
        if on {
            self.pw(0x1200, 7 << 28, 0);
            if two {
                self.pw(0x3200, 7 << 28, 0);
            }
            self.pw(0x704, 2, 1);
            if ch <= 14 {
                self.pw(0x2344, 1 << 31, 0);
            }
            self.pw(0xc3c, 0x200, 0);
        } else {
            self.pw(0x20fc, 0xff00_0000, 0xf);
            self.us(40);
            self.pw(0x2344, 1 << 31, 1);
            self.pw(0xc3c, 0x200, 1);
            self.pw(0x1200, 7 << 28, 7);
            if two {
                self.pw(0x3200, 7 << 28, 7);
            }
            self.us(1);
            self.pw(0x704, 2, 0);
        }
    }

    /// Rapporto dopo ogni trama ricevuta (segnale, canale): arriva sulla coda di ricezione.
    pub fn ppdu(&mut self, on: bool) {
        if on {
            self.w32(0xce40, 0x2b);
            self.mask32(0x9c18, 3, 1);
        } else {
            self.clr32(0xce40, 1);
        }
    }

    /// Canale nel controllore e nella banda base (la radio: `rf_channel`).
    pub fn bb_channel(&mut self, at: Chan, g: &Gains, e: &Efuse) {
        if self.model == Model::S {
            return self.bb_channel_s(at, g, e);
        }
        let (ch, two, slot) = (at.center, !at.five(), at.slot());
        self.mac_channel(at);
        self.pw(0x4738, 0x2_0000, two as u32);
        self.pw(0x4aa4, 0x2_0000, two as u32);
        self.bb_center(ch, g, e);

        self.pw(0x49c0, 3 << 30, at.bw());
        self.pw(0x49c4, 0x3000, 0);
        self.pw(0x49c4, 0xf00, slot);
        self.pw(0x12ac, 0xff_f000, 0x333);
        self.pw(0x32ac, 0xff_f000, 0x333);
        if at.width == 40 {
            self.pw(0x237c, 1, (slot == 1) as u32);
        }
        let b = self.model == Model::B;
        if !b && at.width == 20 {
            self.pw(0x4738, 0x1_0000, 1);
            self.pw(0x4aa4, 0x1_0000, 1);
        }
        for path in 0..2 {
            if b {
                self.pw(0xc0ec + 0x100 * path, 0x6000, 0);
                self.pw(0xc0e4 + 0x100 * path, 0x30, 2);
            } else {
                self.adc_bt(path as usize, at.bw());
            }
        }
        self.pw(0x700, 0x20, two as u32);
        self.pw(0x2344, 1 << 31, !two as u32);
        if !two && b {
            // A 5 GHz il Bluetooth non divide l'antenna.
            for (a, m) in [
                (0x4738, 0x8_0000),
                (0x4738, 0x40_0000),
                (0x4aa4, 0x8_0000),
                (0x4aa4, 0x40_0000),
                (0x49c4, 0x4000),
                (0x49c0, 0x3c0_0000),
                (0x4420, 1 << 31),
                (0xc6c, 0x20_0000),
            ] {
                self.pw(a, m, 0);
            }
        }
        if !b {
            self.spur(ch);
        }
        self.pw(0x734, 0xff_0000, code(at.ch));
        // Ai bordi del canale largo si riconosce chi trasmette appena fuori (5 MHz).
        let edge = at.width == 40 || slot >= 3;
        for a in [0x46f8, 0x47b8] {
            if edge {
                self.pw(a, 0x3f, 4);
                self.pw(a, 0x100, slot & 1);
                self.pw(a, 0x40, !slot & 1);
            }
            self.pw(a, 0x1000, edge as u32);
        }
        self.pw(0x4440, 1 << 31, edge as u32);
        self.bb_reset();
    }

    /// Canale e posto delle trame più strette, nel controllore; soglie delle velocità CCK.
    pub(crate) fn mac_channel(&mut self, at: Chan) {
        let (ch, two, slot) = (at.center, !at.five(), at.slot());
        self.mask8(0xc010, 3, at.bw() as u8);
        // Dove trasmettere le trame da 20 e da 40 MHz dentro il canale largo.
        let half = if at.width == 80 { 10 - (at.ch > ch) as u32 } else { 0 };
        self.w32(0xc088, slot | half << 4);
        if two {
            self.set8(0xc628, 0x10);
            self.clr8(0xc628, 3);
            let i = (at.ch.clamp(1, 14) - 1) as usize;
            self.pw(0x23b0, 0x7_ffff, SCO_BARKER[i]);
            self.pw(0x23b4, 0x7_ffff, SCO_CCK[i]);
        } else {
            self.clr8(0xc628, 0x10);
            self.set8(0xc628, 3);
        }
    }

    /// Centro del canale largo: scarto di frequenza, filtro CCK e guadagni della banda.
    pub(crate) fn bb_center(&mut self, ch: u8, g: &Gains, e: &Efuse) {
        let two = ch <= 14;
        self.pw(0x49c0, 0x7f, sco(ch));
        for (i, v) in if ch == 14 { SHAPE_14 } else { SHAPE }.into_iter().enumerate() {
            self.pw(0x2300 + 4 * i as u32, 0xff_ffff, v & 0xff_ffff);
        }
        let b = band(ch);
        for path in 0..self.paths() {
            let pick = |r: &([u32; 2], [u32; 2], u32)| (if two { r.0[path] } else { r.1[path] }, r.2);
            for (r, v) in LNA.iter().zip(g.lna[b][path]).chain(TIA.iter().zip(g.tia[b][path])) {
                let (a, m) = pick(r);
                self.pw(a, m, v as u32);
            }
        }
        self.gain_offset(ch, g, e);
        self.rpl(b, g);
    }

    /// Disturbo fisso della RTL8852BT a 5760 MHz: sui canali larghi che lo contengono la banda base
    /// salta quel tono. I toni si contano dal centro, ogni 78,125 kHz.
    fn spur(&mut self, center: u8) {
        let hit = matches!(center, 151 | 153 | 155 | 163);
        if hit {
            let khz = (5760 - (5000 + 5 * center as i32)) * 1000;
            self.pw(0x42b0, 0x7ff, (khz * 8 / 625).rem_euclid(2048) as u32);
        }
        self.pw(0x42c8, 0x80_0000, hit as u32);
    }

    pub(crate) fn bb_reset(&mut self) {
        let two = self.paths() > 1;
        self.pw(0x1200, 7 << 28, 7);
        if two {
            self.pw(0x3200, 7 << 28, 7);
        }
        self.us(1);
        self.pw(0x704, 2, 1);
        self.pw(0x704, 2, 0);
        self.pw(0x1200, 7 << 28, 0);
        if two {
            self.pw(0x3200, 7 << 28, 0);
        }
        self.pw(0x704, 2, 1);
    }

    /// Correzioni del guadagno misurate in fabbrica su questa scheda.
    pub(crate) fn gain_offset(&mut self, ch: u8, g: &Gains, e: &Efuse) {
        let b = band(ch);
        let byte = |v: i32| v.clamp(-128, 127) as u32 & 0xff;
        if let Some(comp) = &e.comp {
            for (path, a) in [0x4acc, 0x4ad8].into_iter().enumerate().take(self.paths()) {
                // La memoria ha cinque posti; quello di mezzo (5 GHz) non è usato.
                let i = [0, 1, 3, 4][b];
                self.pw(a, 0xff, byte((comp[path][i] as i32) << 2));
            }
        }
        let loss = |path: usize| e.gain.map_or(0, |o| ((-(o[path][1 + b] as i32) << 2) + (g.offset_base >> 2)) as i8 as i32);
        if self.model == Model::Bt {
            // Soglia di canale occupato, alzata della perdita media dei due percorsi (in potenza:
            // 3 dB sotto la più alta, se sono diverse).
            let (x, y) = (loss(0), loss(1));
            let avg = if x == y { x } else { (x.max(y) - 3) as i8 as i32 };
            self.pw(0x488c, 0x3e_0000, ((avg + 2 * avg.signum()) / 4 + 16).max(18) as u32);
        }
        let Some(offset) = &e.gain else { return };
        let of = |path: usize, i: usize| -(offset[path][i] as i32);
        for (path, a) in [0x4694, 0x4778].into_iter().enumerate().take(self.paths()) {
            self.pw(a, 0xff_0000, byte(-((of(path, 1 + b) << 2) + (g.offset_base >> 2))));
        }
        self.pw(0x49b0, 0xff, byte((of(0, 1 + b) << 4) + g.offset_base));
        self.pw(0x4a00, 0xff, byte((of(0, 1 + b) << 4) + g.rssi_base));
        if ch <= 14 {
            let v = (of(0, 0) << 3) + (g.offset_base >> 1);
            self.pw(0x23ac, 0x7f, v.clamp(-64, 63) as u32 & 0x7f);
        }
    }

    fn rpl(&mut self, b: usize, g: &Gains) {
        let two = self.paths() > 1;
        let avg = |x: [i8; 2]| if !two { x[0] as u32 & 0xff } else { ((x[0] as i32 + x[1] as i32) >> 1) as u32 & 0xff };
        let r40 = |i: usize| avg([g.rpl40[b][0][i], g.rpl40[b][1][i]]);
        let r80 = |i: usize| avg([g.rpl80[b][0][i], g.rpl80[b][1][i]]);
        let first = avg(g.rpl20[b]) | r40(0) << 8 | r40(1) << 16;
        self.pw(0x49b0, 0xffff_ff00, first);
        self.pw(0x4a00, 0xffff_ff00, first);
        let second = r40(2) | r80(0) << 8 | r80(1) << 16 | r80(10) << 24;
        let third = r80(2) | r80(3) << 8 | r80(4) << 16 | r80(9) << 24;
        for (a, v) in [(0x49b4, second), (0x4a04, second), (0x49b8, third), (0x4a08, third)] {
            self.pw32(a, v);
        }
    }

    /// Filtro d'uscita e potenza di riferimento (0 dBm), da rifare a ogni canale.
    pub fn bb_power(&mut self, ch: u8) {
        if ch <= 14 {
            for (i, v) in if ch == 14 { SHAPE_14 } else { SHAPE }.into_iter().enumerate() {
                self.pw(0x2300 + 4 * i as u32, ALL, v);
            }
        }
        self.pw(0x4494, 0x300_0000, 0);
        self.power_ref();
    }

    pub fn power_ref(&mut self) {
        self.mask32(0xd200, 0xfff_fc00, 0);
        for a in [0x5804, 0x5808, 0x7804, 0x7808].into_iter().take(2 * self.paths()) {
            self.pw(a, 0x7ff_ffff, 0x2b2_7000);
        }
    }

    /// Riceve con tutte e due le antenne. A 2.4 GHz la seconda è divisa col Bluetooth.
    pub fn rx_paths(&mut self, ch: u8, g: &Gains, e: &Efuse) {
        if self.model == Model::S {
            return self.rx_paths_s(ch, g, e);
        }
        for (a, m, v) in [
            (0x49c4, 0xf, 3),
            (0x49c0, 0x3_c000, 3),
            (0x49c0, 0x3c_0000, 3),
            (0xd18, 0x300, 1),
            (0xd18, 0x60_0000, 1),
            (0xd80, 0x3fc0, 4),
            (0xd80, 0x1_c000, 1),
            (0xd80, 0x380_0000, 1),
        ] {
            self.pw(a, m, v);
        }
        self.gain_offset(ch, g, e);
        self.shared_antenna(ch <= 14);
        self.pw(0x78dc, 3 << 30, 1);
        self.pw(0x78dc, 3 << 30, 3);
        for (a, m, v) in [
            (0x12ac, 0xffff_fff0, 0x123_3312),
            (0x12b0, 0xfff, 0x333),
            (0x32ac, 0xffff_fff0, 0x123_3312),
            (0x32b0, 0xfff, 0x333),
            (0xd18, 0x300, 1),
            (0xd18, 0x60_0000, 1),
            (0xd80, 0x1_c000, 1),
            (0xd80, 0x380_0000, 1),
            (0x9a4, 0x1c, 0),
        ] {
            self.pw(a, m, v);
        }
    }

    /// Ramo della seconda antenna: a 2.4 GHz passa dal divisore col Bluetooth.
    pub fn shared_antenna(&mut self, on: bool) {
        if self.model == Model::S {
            return self.shared_antenna_s(on);
        }
        let v = on as u32;
        for (a, m, v) in [
            (0x4738, 0x8_0000, v),
            (0x4738, 0x40_0000, 0),
            (0x476c, 0xff00_0000, if on { 0x20 } else { 0x1a }),
            (0x4778, 0xff, if on { 0x30 } else { 0x2a }),
            (0x4aa4, 0x8_0000, v),
            (0x4aa4, 0x40_0000, v),
            (0x980, 0x1e_0000, if on { 0 } else { 0xc }),
            (0x49c4, 0x4000, v),
            (0x49c0, 0x3c0_0000, 2 * v),
            (0x4420, 1 << 31, 1),
            (0xc6c, 0x20_0000, v),
        ] {
            self.pw(a, m, v);
        }
    }

    /// Correzioni della radio misurate in fabbrica: termometro e amplificatore.
    pub fn trim(&mut self, e: &Efuse) {
        if let Some(t) = e.thermal_trim {
            for (path, v) in t.into_iter().enumerate().take(self.paths()) {
                self.rfw(path, 0x43, 0xf_0000, ((v & 1) << 3 | (v & 0x1f) >> 1) as u32);
            }
        }
        if let Some(t) = e.bias_trim {
            for (path, v) in t.into_iter().enumerate().take(self.paths()) {
                self.rfw(path, 0x60, 0xf000, v as u32 & 0xf);
                self.rfw(path, 0x60, 0xf_0000, v as u32 >> 4);
            }
        }
    }
}

/// Le tabelle ci sono tutte per questa scheda?
pub fn known(f: &File, rfe: u8, cv: u8, paths: usize) -> bool {
    [&f.bb, &f.gain, &f.nctl].into_iter().chain(&f.radio[..paths]).all(|t| t.walk(rfe, cv, |_, _| {}))
}
