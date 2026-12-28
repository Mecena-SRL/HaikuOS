//! Predistorsione digitale: l'amplificatore schiaccia i segnali forti, e la scheda, misurata la curva,
//! li deforma al contrario prima di trasmetterli. Senza, le velocità alte arrivano meno lontano.
//!
//! La misura è un anello: si trasmette un segnale di prova, lo si riascolta, e si regolano guadagno
//! di ricezione e potenza finché la perdita è quella che il motore sa correggere. Se non riesce, il
//! percorso trasmette com'è. Mentre la rete è in uso la correzione segue la temperatura (`track`).
//!
//! Sequenze e costanti da rtw89 di Linux (`rtw8851b_rfk.c`, `rtw8852b_rfk.c`, `rtw8852bt_rfk.c`),
//! Copyright(c) 2019-2023 Realtek Corporation, sotto licenza BSD-3-Clause (`rtw89/LICENSE-BSD`), riscritte.
use crate::bb::Chan;
use crate::cal::PATHS;
use crate::io::Op::{self, *};
use crate::io::{Io, Model, ALL, RF};
use haiku_nicdrv::Hw;

/// Ogni quanto si segue la temperatura (microsecondi).
pub const TRACK_US: u64 = 2_000_000;
/// Correzione della potenza a temperatura invariata.
const EVEN: i32 = 0x78;
/// Prove al massimo prima di accontentarsi.
const TRIES: u32 = 6;

/// Una correzione calcolata: canale e temperatura (6 bit) della misura, gruppi buoni (0: spenta).
#[derive(Clone, Copy, Default)]
struct Slot {
    ch: u8,
    heat: u8,
    ok: u32,
}

/// Correzioni in uso. I registri ne tengono due per percorso; la RTL8852BT le alterna fra i canali.
#[derive(Default)]
pub struct Dpk {
    slots: [[Slot; 2]; PATHS],
    cur: [usize; PATHS],
    /// Temperatura media, in sedicesimi.
    heat: [u16; PATHS],
    pub last: u64,
}

/// Impulsi agli orologi dei convertitori della RTL8852BT, prima di `AFE`.
static WAKE_BT: [Op; 7] = [
    P(0x20fc, 0xffff_0000, 0x303), P(0x12b8, 0x4000_0000, 1), P(0x32b8, 0x4000_0000, 1), P(0x30c, 0xff00_0000, 0x1f), Us(1),
    P(0x30c, 0xff00_0000, 0x13), P(0x32c, 0xffff_0000, 1),
];
static AFE: [Op; 30] = [
    Us(1), P(0x20fc, 0xffff_0000, 0x303), P(0x12b8, 0x4000_0000, 1), P(0x32b8, 0x4000_0000, 1), P(0x30c, 0xff00_0000, 0x13),
    P(0x32c, 0xffff_0000, 0x41), P(0x12b8, 0x1000_0000, 1), P(0x58c8, 0x100_0000, 1), P(0x78c8, 0x100_0000, 1),
    P(0x5864, 0xc000_0000, 3), P(0x7864, 0xc000_0000, 3), P(0x2008, 0x1ff_ffff, 0x1ff_ffff), P(0xc1c, 4, 1),
    P(0x700, 0x800_0000, 1), P(0xc70, 0x3ff, 0x3ff), P(0xc60, 3, 3), P(0xc6c, 1, 1), P(0x58ac, 0x800_0000, 1),
    P(0x78ac, 0x800_0000, 1), P(0xc3c, 0x200, 1), P(0x2344, 0x8000_0000, 1), P(0x4490, 0x8000_0000, 1),
    P(0x12a0, 0xf_f000, 0xbf), P(0x32a0, 0xf_0000, 0xb), P(0x700, 0x700_0000, 5), P(0x20fc, 0xffff_0000, 0x3333),
    P(0x580c, 0x8000, 1), P(0x5800, 0xffff, 0), P(0x780c, 0x8000, 1), P(0x7800, 0xffff, 0),
];
static AFE_OFF: [Op; 24] = [
    P(0x20fc, 0xffff_0000, 0x303), P(0x12b8, 0x4000_0000, 0), P(0x32b8, 0x4000_0000, 0), P(0x5864, 0xc000_0000, 0),
    P(0x7864, 0xc000_0000, 0), P(0x2008, 0x1ff_ffff, 0), P(0xc1c, 4, 0), P(0x700, 0x800_0000, 0), P(0xc70, 0x3ff, 0x63),
    P(0x12a0, 0xf_f000, 0), P(0x32a0, 0xf_f000, 0), P(0x700, 0x700_0000, 0), P(0x5864, 0x2000_0000, 0),
    P(0x7864, 0x2000_0000, 0), P(0x20fc, 0xffff_0000, 0), P(0x58c8, 0x100_0000, 0), P(0x78c8, 0x100_0000, 0),
    P(0xc3c, 0x200, 0), P(0x580c, 0x8000, 0), P(0x58e4, 0x1800_0000, 1), P(0x58e4, 0x1800_0000, 2), P(0x780c, 0x8000, 0),
    P(0x78e4, 0x1800_0000, 1), P(0x78e4, 0x1800_0000, 2),
];
static AFE_S: [Op; 18] = [
    P(0x20fc, 0x1111_0000, 0x101), Pw(0x5670, 0xd801_dffd), P(0x12a0, 0x8000, 0), P(0x12a0, 0x7000, 7), P(0x12a0, 0x8000, 1),
    P(0xc0ec, 0x6000, 0), P(0xc0e8, 0x40, 1), P(0x12b8, 0x4000_0000, 1), Us(1), P(0x30c, 0xff00_0000, 0x1f), Us(10),
    P(0x30c, 0xff00_0000, 0x13), Us(2), P(0x32c, 0xffff_0000, 1), Us(2), P(0x32c, 0xffff_0000, 0x41), Us(10),
    P(0x20fc, 0x1111_0000, 0x1111),
];
static AFE_OFF_S: [Op; 5] = [
    P(0x12b8, 0x4000_0000, 0), P(0x20fc, 0x1111_0000, 0x101), Pw(0x5670, 0), P(0x12a0, 0xf_f000, 0), P(0x20fc, 0x1111_0000, 0),
];

/// Registri da rimettere com'erano; quelli del motore, per percorso, 0x100 più su per il secondo.
const BB: [u32; 4] = [0x2344, 0x5800, 0x7800, 0x704];
const KIP: [u32; 7] = [0x813c, 0x8124, 0x8120, 0xc0d4, 0xc0d8, 0xc0c4, 0xc0ec];
const KIP_S: [u32; 8] = [0x813c, 0x8124, 0xc0ec, 0xc0e8, 0xc0c4, 0xc0d4, 0xc0d8, 0x12a0];
const RADIO: [u32; 11] = [5, 0x1_0005, 0xde, 0xdf, 0x8b, 0x90, 0x97, 0x85, 0x1e, 0, 2];
const RADIO_S: [u32; 4] = [0xde, 0x8f, 5, 0x1_0005];

/// Risultati della RTL8851BE, un registro per gruppo.
const PARA_S: [u32; 4] = [0x8190, 0x8194, 0x8198, 0x81a4];

/// Di quanto cambiare il guadagno di ricezione (passi) perché il segnale torni all'ampiezza giusta.
fn gain_step(level: u32) -> i32 {
    const STEPS: [u32; 14] =
        [0xaa5, 0x97d, 0x875, 0x789, 0x6b7, 0x5fc, 0x556, 0x4c1, 0x43d, 0x3c7, 0x35e, 0x2ac, 0x262, 0x220];
    6 - STEPS.iter().position(|&s| level >= s).unwrap_or(14) as i32
}

impl<H: Hw> Io<H> {
    /// Misura e accende la correzione per il canale in uso.
    pub fn dpk(&mut self, at: Chan, d: &mut Dpk) {
        if self.model == Model::S {
            return self.dpk_s(at, d);
        }
        let bt = self.model == Model::Bt;
        for path in 0..PATHS {
            let slots = &d.slots[path];
            d.cur[path] = match (0..2).rfind(|&k| slots[k].ch == at.center) {
                _ if !bt => 0,
                Some(k) => {
                    self.pw(0x8104 + ((path as u32) << 8), 0x100, k as u32);
                    k
                }
                None if slots[0].ch != 0 => 1 - d.cur[path],
                None => 0,
            };
        }
        let paths = || (0..PATHS).map(|p| (p, (p as u32) << 8));
        let (bb_n, kip_n, radio_n) = if bt { (4, 7, 8) } else { (3, 3, 11) };
        let bb = BB.map(|a| self.p(a, ALL));
        let kip = [0, 0x100].map(|o| KIP.map(|a| self.p(a + o, ALL)));
        let radio = [0, 1].map(|path| RADIO.map(|a| self.rf(path, a, RF)));
        self.pw(0x5818, 1 << 30, 1);
        self.pw(0x7818, 1 << 30, 1);
        if bt {
            self.put(&WAKE_BT);
        }
        self.put(&AFE);
        if bt {
            self.pw(0x32a0, 0xf000, 0xf);
            self.adc_bt(0, 3);
            self.adc_bt(1, 3);
        }
        let wide = at.width == 80 && !bt;
        if wide {
            self.pw(0xc0d8, 0x2000, 1);
            self.pw(0xc1d8, 0x2000, 1);
        }
        for (path, o) in paths() {
            let k = d.cur[path];
            let found = self.dpk_path(path, k, at);
            d.slots[path][k] = Slot { ch: at.center, heat: found.unwrap_or(0) as u8, ok: found.is_some() as u32 };
            let a = 0x81bc + o + 4 * k as u32;
            if bt {
                self.pw(a, 1 << 24, found.is_some() as u32);
            } else {
                let order = 3 >> self.p(0x80a0, 3);
                self.pw(a, 0xff00_0000, order << 1 | found.is_some() as u32);
            }
        }
        self.put(&AFE_OFF);
        if wide {
            self.pw(0xc0d8, 0x2000, 0);
            self.pw(0xc1d8, 0x2000, 0);
        }
        self.pw(0x8008, ALL, 0);
        self.pw(0x8088, ALL, 0x8000_0000);
        for (a, v) in BB.into_iter().zip(bb).take(bb_n) {
            self.pw(a, ALL, v);
        }
        let newer = self.version() > 0;
        for (path, o) in paths() {
            if newer {
                self.pw(0x81c8 + o, 0x8000, 1);
            }
            for (a, v) in KIP.into_iter().zip(kip[path]).take(kip_n) {
                self.pw(a + o, ALL, v);
            }
            for (a, v) in RADIO.into_iter().zip(radio[path]).take(radio_n).rev() {
                self.rfw(path, a, RF, v);
            }
            self.pw(0x5818 + ((path as u32) << 13), 1 << 30, 0);
        }
    }

    fn dpk_shot(&mut self, path: usize, id: u32) {
        self.pw(0x8000, ALL, id << 8 | 0x19 + ((path as u32) << 4));
        self.ppoll(0xbff8, 0xff, 0x55, 30_000);
        self.us(1);
        if self.model != Model::S {
            self.pw(0x80d4, ALL, 0x3_0000);
        }
        self.ppoll(0x80fc, 0xffff, 0x8000, 2000);
        self.pw(0x8010, 0xff, 0);
    }
    /// Come `dpk_shot`, coi segnali della radio tenuti dal motore.
    fn dpk_held(&mut self, path: usize, id: u32) {
        self.pw(0x5864, 1 << 29, 1);
        self.dpk_shot(path, id);
        self.pw(0x5864, 1 << 29, 0);
    }
    fn dpk_power(&mut self, path: usize, power: u32) {
        self.rfw(path, 0x1_0001, RF, power);
        self.dpk_held(path, 0x19);
    }
    /// Uno dei rapporti del motore.
    fn dpk_report(&mut self, which: u32) -> u32 {
        self.pw(0x80d4, 0x3f_0000, which);
        self.p(0x80fc, ALL)
    }
    /// Il segnale riascoltato si riconosce ed è centrato? Se sì, la sua ampiezza.
    fn dpk_level(&mut self) -> Option<u32> {
        let found = self.dpk_report(0) >> 8 & 0xff;
        let dc = self.dpk_report(9);
        let centered = |v: u32| ((v << 20) as i32 >> 20).abs() <= 200;
        if found < 170 || !centered(dc >> 16) || !centered(dc) {
            return None;
        }
        Some(self.dpk_report(0) >> 16 & 0xfff)
    }
    /// Perdita di guadagno (0-15).
    fn dpk_loss(&mut self) -> u32 {
        self.pw(0x80d4, 0x3f_0000, 6);
        self.pw(0x80bc, 0x4000, 1);
        self.p(0x80fc, 0xf0)
    }
    /// Energia in cima e in fondo alla curva misurata.
    fn dpk_curve(&mut self) -> [u32; 2] {
        self.pw(0x80d4, 0xff_0000, 6);
        self.pw(0x80bc, 0x4000, 0);
        self.pw(0x80c0, 0xff_0000, 8);
        [0, 0x1f].map(|i| {
            self.pw(0x80c0, 0xff00_0000, i);
            let v = self.p(0x80fc, ALL);
            let square = |v: u32| ((v << 20) as i32 >> 20).pow(2) as u32;
            square(v >> 16) + square(v)
        })
    }

    /// Un percorso delle RTL8852: la temperatura della misura, o niente se non riesce.
    fn dpk_path(&mut self, path: usize, k: usize, at: Chan) -> Option<u32> {
        let (o, five, bt) = ((path as u32) << 8, at.five(), self.model == Model::Bt);
        self.rfw(path, 5, 1, 0);
        self.rfw(path, 0x1_0005, 1, 0);
        self.pw(0x8008, ALL, 0x80);
        self.pw(0x8088, ALL, 0x807f_030a);
        self.pw(0x8120 + o, ALL, 0xce00_0a08);
        self.dpk_power(path, 0x38);
        self.rfw(path, 0, RF, 0x5_0220);
        let band: &[(u32, u32, u32)] =
            if five { &[(0x8c, 0xfe00, 5), (0x8b, RF, 0x9_20fc), (0x90, RF, 0x2c0), (0x97, RF, 0x3_8800)] } else { &[(0x83, 0xff, 0xf2)] };
        for &(a, m, v) in band.iter().chain(&[(0xdf, 0x1000, 1), (0x9e, 0x100, 1), (0xde, 4, 1)]) {
            self.rfw(path, a, m, v);
        }
        self.rfw(path, 0x1a, 0x7000, at.bw() + 1);
        self.rfw(path, 0x1a, 0xc00, 0);
        if !bt {
            self.rfw(path, 0x8f, 0xc00, 3);
            self.rfw(path, 0x93, 0xf, 0);
        }
        self.rfw(path, 0x92, 1, 0);
        self.rfw(path, 0x92, 1, 1);
        self.us(1000);
        self.pw(0x806c, 6, [1, 2, 0][at.bw() as usize]);
        self.dpk_shot(path, 0x16);
        let v = if bt { 0x5_0220 } else { self.rf(path, 0, RF) };
        self.pw(0x8078, RF, v);
        self.dpk_held(path, 0x15);
        self.pw(0x81ac + o, 0xff00_0000, 0x90 + 0x20 * k as u32);
        let power = self.dpk_level_out(path, at);
        self.rfw(path, 0x42, 1 << 19, 1);
        self.rfw(path, 0x42, 1 << 19, 0);
        self.rfw(path, 0x42, 1 << 19, 1);
        self.us(200);
        let heat = self.rf(path, 0x42, 0x7e);
        let power = power?;

        // Grado del polinomio: basta il più basso sui canali stretti a 5 GHz.
        let full = !five || at.width == 80;
        self.pw(0x80a0, 3, if full { 0 } else { 2 });
        self.pw(0x80a0, 0x1f00, if full { 3 } else { 0 });
        self.pw(0x8070, 0xf000_0000, full as u32);
        self.dpk_shot(path, 0x11);
        self.rfw(path, 0, 0xf_0000, 3);
        let a = 4 * k as u32 + o;
        self.pw(0x8104 + o, 0x100, k as u32);
        self.pw(0x81c4 + o, 0x3f00 << (16 * k), power);
        self.pw(0x81b4 + a, 0x1ff_0000, EVEN as u32);
        self.pw(0x81dc + o, 0x1_0000, 1);
        self.pw(0x81dc + o, 0x1_0000, 0);
        let scale = if self.backed_off() { 0x7f_7f7f } else { 0x5b_5b5b };
        self.pw(0x81bc + a, ALL, scale);
        self.pw(0x81bc + a, 0x600_0000, if full { 3 } else { 0 });
        self.pw(0x81a0 + o, ALL, 0);
        self.pw(0x8070, 1 << 31, 0);
        Some(heat)
    }

    /// Cerca guadagno di ricezione e potenza giusti. Niente se il segnale di prova non si riconosce.
    fn dpk_level_out(&mut self, path: usize, at: Chan) -> Option<u32> {
        const RANGE: (i32, i32) = (0x2e, 0x3f);
        let bt = self.model == Model::Bt;
        let (mut power, mut tries, mut stuck) = (0x38, 0, false);
        loop {
            self.dpk_shot(path, 0x10);
            let gain = self.rf(path, 0, 0x3e0) as i32;
            if bt && tries == 0 {
                self.dpk_receiver(path, at, gain);
            }
            let level = self.dpk_level()?;
            let step = gain_step(level);
            if stuck || bt && step == 0 {
                break;
            }
            let new = (gain + step).clamp(0, 0x1f);
            stuck = new != gain + step;
            self.rfw(path, 0, 0x3e0, new as u32);
            if if bt { at.width == 80 } else { step != 0 || tries == 0 } {
                self.dpk_receiver(path, at, new);
            }
            tries += 1;
            if tries >= TRIES {
                return Some(power as u32);
            }
            if (342..=1922).contains(&level) {
                break;
            }
        }
        while tries < TRIES {
            tries += 1;
            self.dpk_shot(path, 0x13);
            let loss = self.dpk_loss() as i32;
            let less = match loss {
                0 => {
                    let [top, bottom] = self.dpk_curve();
                    if top >= bottom * 8 / 5 { 3 } else { -2 }
                }
                7.. => 3,
                v => v,
            };
            let end = if less > 0 { RANGE.0 } else { RANGE.1 };
            if !(1..7).contains(&loss) && (power == end || bt && power == RANGE.1) {
                break;
            }
            let was = self.rf(path, 0x1_0001, RF) as i32 & 0xff;
            power = (was - less).clamp(RANGE.0, RANGE.1);
            self.dpk_power(path, power as u32);
            if (1..7).contains(&loss) {
                break;
            }
        }
        Some(power as u32)
    }

    /// Squilibrio I/Q dell'anello di prova: neutro sui canali stretti, misurato a 80 MHz.
    fn dpk_receiver(&mut self, path: usize, at: Chan, gain: i32) {
        let o = (path as u32) << 8;
        if at.width != 80 {
            self.pw(0x813c + o, 4, 1);
            return self.pw(0x813c + o, 1, 1);
        }
        self.pw(0x8074, 1 << 31, 1);
        self.pw(0x8124 + o, 0xf, 0);
        let v = self.rf(path, 0x18, RF);
        self.rfw(path, 0x1f, RF, v);
        self.rfw(path, 0, 0xf_0000, 0xd);
        self.rfw(path, 0x20, 0x20, 1);
        self.rfw(path, 0x98, 0x7f, match gain { 0x11.. => 0x13, 0xb.. => 5, _ => 0 });
        self.rfw(path, 0x85, 3, 0);
        self.rfw(path, 0x1e, 0x8_0000, 0);
        self.rfw(path, 0x1e, RF, 0x8_0014);
        self.us(100);
        self.pw(0x5864, 1 << 29, 1);
        self.pw(0x802c, 0xfff_0000, 0x25);
        self.dpk_shot(path, 6);
        self.pw(0x5864, 1 << 29, 0);
        self.rfw(path, 0x20, 0x20, 0);
        self.pw(0x8074, 1 << 31, 0);
        self.pw(0x80d0, 0x30_0000, 0);
        self.pw(0x81dc + o, 2, 1);
        self.rfw(path, 0, 0xf_0000, 5);
    }

    fn dpk_s(&mut self, at: Chan, d: &mut Dpk) {
        let kip = KIP_S.map(|a| self.p(a, ALL));
        let radio = RADIO_S.map(|a| self.rf(0, a, RF));
        self.pw(0x5818, 1 << 30, 1);
        self.pw(0x581c, 0x10_0000, 0);
        self.pw(0x4730, 1 << 31, 0);
        self.rfw(0, 0x1_0005, 1, 0);
        let (clocks, rest) = AFE_S.split_at(5);
        self.put(clocks);
        self.rx_clock_s(true);
        self.put(rest);
        let slot = self.dpk_path_s(at);
        self.dpk_radio_s(false);
        self.rfw(0, 0, 0xf_0000, 3);
        d.slots[0][0] = slot;
        self.pw(0x81bc, 0xf000_0000, slot.ok);
        self.dpk_shot(0, 0x31);
        self.dpk_radio_s(false);
        self.pw(0x56cc, 1 << 28, 0);
        self.pw(0x580c, 0x8000, 0);
        for (a, v) in KIP_S.into_iter().zip(kip) {
            self.pw(a, ALL, v);
        }
        for (a, v) in RADIO_S.into_iter().zip(radio) {
            self.rfw(0, a, RF, v);
        }
        self.put(&AFE_OFF_S);
        self.pw(0x4730, 1 << 31, 1);
        self.pw(0x581c, 0x10_0000, 1);
        self.pw(0x5818, 1 << 30, 0);
        self.pw(0x8008, ALL, 0);
        self.pw(0x8088, ALL, 0x8000_0000);
        self.pw(0x80f4, 0x4_0000, 1);
    }

    /// Chi comanda la radio: il motore, o il driver.
    fn dpk_radio_s(&mut self, engine: bool) {
        self.pw(0x5670, 2, engine as u32);
    }
    /// Applica la potenza (dBm, o quella che c'è) e legge quale gruppo di risultati le tocca.
    fn dpk_power_s(&mut self, dbm: Option<u32>) -> u32 {
        if let Some(v) = dbm {
            self.pw(0x56cc, 0xff8_0000, v << 2);
        }
        self.dpk_shot(0, 0x29);
        self.pw(0x81d4, 0x3f_0000, 0x10);
        self.p(0x81fc, 0xe000_0000).wrapping_sub(1)
    }

    fn dpk_path_s(&mut self, at: Chan) -> Slot {
        let none = Slot { ch: at.center, ..Slot::default() };
        self.dpk_radio_s(false);
        self.rfw(0, 5, 1, 0);
        self.rfw(0, 0x1_0005, RF, 0x3ffd);
        self.rfw(0, 0, RF, 0x5_0521);
        self.rfw(0, 0x1_0000, 0xf_0000, 5);
        let band: &[(u32, u32, u32)] = if at.five() { &[(0x8c, 0xe000, 3)] } else { &[(0x83, 7, 0), (0x83, 0xf0, 7)] };
        for &(a, m, v) in band.iter().chain(&[(0xde, 4, 1), (0x1a, 0x7000, at.bw() + 1), (0x1a, 0xc00, 0), (0x8f, 0x60, 0)]) {
            self.rfw(0, a, m, v);
        }
        self.dc_s(5);
        self.pw(0x8008, ALL, 0x80);
        self.pw(0x8088, ALL, 0x807f_030a);
        let v = self.rf(0, 0, RF);
        self.pw(0x8078, RF, v);
        self.pw(0x81bc, 0x3f00, 1);
        self.dpk_radio_s(true);
        self.dpk_shot(0, 0x28);
        self.pw(0x56cc, 1 << 28, 1);
        self.pw(0x580c, 0x8000, 1);
        let group = self.dpk_power_s(Some(17));
        let (m, v) = [(1, 0xf9f0_07d0), (2, 0xff40_09e0), (0, 0xffe0_fa00)][at.bw() as usize];
        self.pw(0x806c, 6, m);
        self.pw(0x8068, ALL, v);
        let Some(group) = self.dpk_level_out_s(at, group) else { return none };

        let order = match self.p(0x80dc, 3) {
            v if v & 1 != 0 => 2,
            2 => 1,
            _ => 0,
        };
        let v = [[0, 2, 3, 1], [1, 1, 0, 0], [2, 0, 0, 0]][order];
        for ((a, m), v) in [(0x80a0, 3), (0x809c, 0x600), (0x80a0, 0x1f00), (0x8070, 0x7000_0000)].into_iter().zip(v) {
            self.pw(a, m, v);
        }
        self.pw(0x809c, 0x100, 0);
        self.us(1000);
        self.dpk_shot(0, 0x2d);
        // Un gruppo che non esiste: la misura non vale.
        let Some(&para) = PARA_S.get(group as usize) else { return none };
        let heat = self.p(para, 0xfc00_0000) as u8;
        self.pw(0x81dc, 0x1_0000, 1);
        self.pw(0x81dc, 0x1_0000, 0);
        self.pw(0x81bc, 0x700_0000, [6, 2, 0][order]);
        self.pw(0x81bc, 0xf000_0000, 1 << group);
        self.pw(para, 0x7f, 0x5b);
        Slot { ch: at.center, heat, ok: 1 << group }
    }

    /// Come `dpk_level_out`, coi comandi più ricchi di questo motore. Rende il gruppo dei risultati.
    fn dpk_level_out_s(&mut self, at: Chan, mut group: u32) -> Option<u32> {
        let mut dbm = 17;
        for tries in 0..TRIES {
            self.dpk_radio_s(false);
            let v = self.rf(0, 0, RF);
            self.pw(0x8078, RF, v);
            self.dpk_radio_s(true);
            self.dpk_shot(0, 0x2a);
            if !(0x556..=0x5fc).contains(&self.dpk_level()?) {
                self.dpk_shot(0, 0x2b);
            }
            if tries == 0 {
                self.pw(0x81a0, 0x80, 1);
                if at.five() {
                    self.dpk_receiver_s();
                } else {
                    self.pw(0x813c, ALL, 0x4000_0002);
                }
            }
            self.dpk_shot(0, 0x2c);
            group = self.dpk_power_s(None);
            self.pw(0x81f0, 0x3_ffff, 0xf078);
            self.pw(0x81f0, 0xf000_0000, 0);
            let loss = self.dpk_loss();
            let [top, bottom] = self.dpk_curve();
            let new = if loss >= 7 || loss == 0 && top >= bottom && top >= bottom * 8 / 5 {
                if loss < 7 || top >= bottom { dbm.max(10) - 3 } else { dbm.min(22) + 2 }
            } else if loss == 0 || top < bottom {
                dbm.min(22) + 2
            } else {
                self.dpk_radio_s(false);
                let gain = (self.rf(0, 0, 0x3e0) + loss).min(0x1f);
                self.rfw(0, 0, 0x3e0, gain);
                self.dpk_radio_s(true);
                break;
            };
            if new == dbm {
                break;
            }
            dbm = new;
            group = self.dpk_power_s(Some(dbm));
        }
        Some(group)
    }

    fn dpk_receiver_s(&mut self) {
        self.pw(0x8074, 1 << 31, 1);
        self.dpk_radio_s(false);
        let (gain, tx, level) = (self.rf(0, 0, 0x3e0), self.rf(0, 0x11, RF), self.p(0x81cc, 0x3000));
        for (a, m, v) in [(0x11, 3, 0), (0x11, 0x70, 3), (0x11, 0x1_f000, 0xd), (0, 0x3e0, 0x1f)] {
            self.rfw(0, a, m, v);
        }
        self.pw(0x81cc, 0x3f, 0x12);
        self.pw(0x81cc, 0x3000, 3);
        self.dpk_radio_s(true);
        self.pw(0x802c, ALL, 0x25_0025);
        self.dpk_shot(0, 6);
        self.dpk_radio_s(false);
        self.rfw(0, 0x11, RF, tx);
        self.rfw(0, 0, 0x3e0, gain);
        self.pw(0x81cc, 0x3000, level);
        self.pw(0x8074, 1 << 31, 0);
        self.pw(0x80d0, 0x30_0000, 0);
        self.pw(0x81dc, 2, 1);
        self.dpk_radio_s(true);
    }

    /// Segue la temperatura: la potenza della correzione cambia con quella dell'amplificatore.
    pub fn dpk_track(&mut self, d: &mut Dpk, five: bool) {
        for path in 0..self.paths() {
            let (o, up, k) = ((path as u32) << 8, (path as u32) << 13, d.cur[path]);
            let slot = d.slots[path][k];
            if slot.ok == 0 {
                continue;
            }
            let sending = self.p(0x1c60 + up, 0x3f) != 0;
            if self.model == Model::S {
                self.pw(0x81d4, 0x3f_0000, 0xf);
                let warmer = (self.p(0x81fc, 0x3f) as i32 - slot.heat as i32) * 2 / 3;
                if sending && self.p(0x80dc, 1 << 31) == 0 {
                    self.pw(0x81b4, 0x7fc_0000, (EVEN - warmer) as u32 & 0x1ff);
                }
                continue;
            }
            let now = self.p(0x1c10 + up, 0x3f00_0000) as u16 * 16;
            let mean = &mut d.heat[path];
            *mean = if *mean == 0 { now } else { (*mean * 3 + now) / 4 };
            let heat = (*mean / 16) as i32;
            if heat == 0 || !sending || self.p(0x80f0, 1 << 31) != 0 {
                continue;
            }
            let mut v = EVEN + (slot.heat as i32 - heat) * if five { 5 } else { 3 } / 2;
            let power = self.p(0x1c60 + up, ALL);
            if self.p(0x81c8 + o, 0x8000) == 0 {
                v += (power >> 24) as i8 as i32;
            }
            if self.p(0x58d4 + up, 0xf000_0000) == 0 {
                v += self.p(0x1c04 + up, 7) as i32 - (power >> 16) as i8 as i32;
            }
            let a = 0x81b4 + o + 4 * k as u32;
            self.pw(a, 0x1ff, v as u32 & 0x1ff);
            self.pw(a, 0x1ff_0000, v as u32 & 0x1ff);
        }
    }
}
