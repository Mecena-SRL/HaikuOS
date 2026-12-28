//! Controllore: accensione, spegnimento, porta della rete, tabelle, arbitro col Bluetooth.
//! Registri e ordine dal driver rtw89 di Linux (BSD-3-Clause, vedi `LICENSE-BSD`).
use crate::efuse::Efuse;
use crate::io::{Io, Model, Op, Op::*};
use crate::mac_tbl::BB_ON;
use crate::tbl_bt::LDO;
use haiku_nicdrv::Hw;

/// Attesa massima di un passo dell'accensione.
const STEP: u32 = 20_000;

static POWER_ON_1: [Op; 9] = [
    W16(0x228, 0x4f42),
    C32(4, 0x1800),
    S32(4, 0x4_0000),
    S32(0x90, 2),
    C32(4, 0x8000),
    C32(4, 0x400),
    Until(4, 0x2_0000, 0x2_0000, STEP),
    S32(0x20, 0x80_0000),
    Until(0x20, 0x80_0000, 0x80_0000, STEP),
];
static POWER_ON_2: [Op; 28] = [
    S32(4, 0x1_0000),
    S32(4, 0x100),
    Until(4, 0x100, 0, STEP),
    S8(0x88, 1),
    C8(0x88, 1),
    S8(0x88, 1),
    C8(0x88, 1),
    S8(0x88, 1),
    C32(0x70, 0x1000),
    S32(0x18, 0x40),
    X(0x90, 0x40, 0x40),
    S32(0x18, 0x20),
    X(0x90, 0x20, 0x20),
    X(0x90, 4, 4),
    X(0x90, 8, 8),
    X(0x90, 0x10, 0),
    X(0x90, 1, 1),
    X(0x90, 2, 2),
    X(0x90, 0x80, 0),
    X(0xa1, 2, 0),
    X(0x24, 0x70, 0),
    X(0x26, 0xf, 0),
    S32(0xcc, 4),
    S32(0, 0x100),
    C32(0, 0x8000),
    Us(1000),
    C32(0, 0x4000),
    C32(0xcc, 4),
];
/// La RTL8852BT ha l'alimentatore di un altro tipo, sempre a commutazione.
static POWER_ON_BT: [Op; 8] = [
    S32(0x218, 0x1_0000),
    C32(4, 0x1800),
    S32(4, 0x4_0000),
    S32(0x90, 2),
    C32(4, 0x8000),
    C32(4, 0x400),
    M32(0x200, 0xe000, 7),
    Until(4, 0x2_0000, 0x2_0000, STEP),
];
/// La RTL8851BE: come le sorelle senza regolazioni dell'alimentatore, più un passo del quarzo.
static POWER_ON_S: [Op; 6] =
    [C32(4, 0x1800), S32(4, 0x4_0000), S32(0x90, 2), C32(4, 0x8000), C32(4, 0x400), Until(4, 0x2_0000, 0x2_0000, STEP)];
static POWER_ON_S_2: [Op; 8] = [
    X(0x15, 0x10, 0),
    S32(0xcc, 4),
    S32(0, 0x100),
    C32(0, 0x8000),
    Us(1000),
    C32(0, 0x4000),
    C32(0xcc, 4),
    S32(0x2e4, 0x8_0400),
];
static POWER_ON_3: [Op; 3] = [S32(0x8400, 0x7fff_8000), S32(0xc000, 0x7000_803f), M32(0x2d8, 0xf0, 1)];

static POWER_OFF: [Op; 22] = [
    W16(0x228, 0x4f42),
    X(0x90, 0x10, 0x10),
    X(0x90, 8, 0),
    X(0x90, 4, 0),
    X(0x80, 1, 0),
    X(0x81, 1, 0),
    X(0x90, 0x80, 0x80),
    X(0x90, 2, 0),
    X(0x90, 1, 0),
    S32(4, 0x1_0000),
    C32(0x2f0, 0x2_0000),
    C8(2, 3),
    C32(0x18, 0x20),
    X(0x90, 0x20, 0),
    C32(0x18, 0x40),
    X(0x90, 0x40, 0),
    S32(4, 0x200),
    Until(4, 0x200, 0, STEP),
    W32(0x90, 0x1_a0b2),
    S32(0x10, 0x400),
    M32(0x200, 0x6_0000, 3),
    S32(4, 0x400),
];

static POWER_OFF_S: [Op; 14] = [
    X(0x90, 0x10, 0x10),
    X(0x90, 8, 0),
    X(0x90, 4, 0),
    X(0x80, 1, 0),
    X(0x90, 0x80, 0x80),
    X(0x90, 2, 0),
    X(0x90, 1, 0),
    S32(0x274, 1),
    S32(4, 0x1_0000),
    C32(0x2f0, 0x2_0000),
    C8(2, 3),
    S32(4, 0x200),
    Until(4, 0x200, 0, STEP),
    W32(0x90, 0x1_a0b2),
];
/// Alimentatore della RTL8851BE: dalla seconda versione regola da solo i suoi impulsi.
static PULSES: [Op; 2] = [S32(0x204, 8), S32(0x224, 8)];
static PULSES_OFF_FIRST: [Op; 4] = [S32(4, 0x2000_0000), S32(4, 0x8000_0000), S32(0x90, 0x200), S32(0x90, 0x2_0000)];

impl<H: Hw> Io<H> {
    /// Accende il controllore. La memoria di fabbrica, se già letta, corregge l'alimentatore.
    pub fn power_on(&mut self, e: Option<&Efuse>) -> Result<(), u32> {
        // Rimasta accesa da un avvio precedente: prima si spegne.
        if self.r32(0x3f0) >> 8 & 3 == 1 {
            self.power_off()?;
        }
        if self.model == Model::S {
            self.power_on_s()?;
            self.run(&POWER_ON_3)?;
            self.w8(0xaf, 0x81);
            return Ok(());
        }
        let bt = self.model == Model::Bt;
        self.run(if bt { &POWER_ON_BT } else { &POWER_ON_1 })?;
        if bt {
        } else if e.is_some_and(|e| e.rfe == 5) {
            self.run(&[M32(0x400, 3, 1), M32(0x400, 0xc, 1), M32(0x400, 0x30, 2), M32(0x400, 0xc0, 1)])?;
        } else {
            self.run(&[M32(0x400, 3, 1), M32(0x400, 0x30, 3)])?;
        }
        self.run(&POWER_ON_2)?;
        if e.is_some_and(|e| e.loaded && !e.power_k) {
            self.run(&[M32(0x200, 0xf, 9), M32(0x200, 0x3c0_0000, 0xa)])?;
            if !bt && self.version() == 1 {
                self.run(&[S32(0xcc, 4), M16(0x7a, 0xf, 0xa), C32(0xcc, 4)])?;
            }
        }
        self.run(&POWER_ON_3)?;
        self.w8(0xaf, 0x81);
        Ok(())
    }

    fn power_on_s(&mut self) -> Result<(), u32> {
        self.run(&POWER_ON_S)?;
        // In comune con le altre: controllore, orologio, quarzo.
        self.run(&POWER_ON_2[..9])?;
        self.run(&POWER_ON_2[13..21])?;
        self.run(&POWER_ON_S_2)?;
        if self.version() == 0 {
            self.cut = self.otp_cut();
        }
        self.clr32(0x274, 1);
        if self.version() != 0 {
            self.run(&PULSES)?;
        }
        Ok(())
    }

    /// Banda base e radio alimentate; sulla RTL8852BT, prima degli oscillatori, la loro tensione.
    pub fn bb_on(&mut self) -> Result<(), u32> {
        let (power, clocks) = BB_ON.split_at(5);
        if self.model == Model::S {
            // Non ha l'alimentatore del secondo passo.
            self.run(&[power[0]])?;
            self.run(&power[2..])?;
            return self.run(clocks);
        }
        self.run(power)?;
        if self.model == Model::Bt {
            self.run(&LDO)?;
        }
        self.run(clocks)
    }

    pub fn power_off(&mut self) -> Result<(), u32> {
        if self.model == Model::S {
            self.run(&POWER_OFF_S)?;
            let first = self.version() == 0;
            self.run(if first { &PULSES_OFF_FIRST } else { &PULSES })?;
            self.set32(4, 0x400);
            self.w8(0xaf, 0x80);
            return Ok(());
        }
        // La prima riga regola l'alimentatore della RTL8852B, che l'altra non ha.
        self.run(&POWER_OFF[(self.model == Model::Bt) as usize..])?;
        self.w8(0xaf, 0x80);
        Ok(())
    }

    /// Versione del silicio (1: B, 2: C).
    pub fn version(&mut self) -> u8 {
        self.cut.unwrap_or((self.r32(0xf0) >> 12 & 0xf) as u8)
    }

    /// Scrive un registro della parte fisica PCI Express, per le due velocità del bus.
    pub fn mdio(&mut self, reg: u8, f: impl Fn(u16) -> u16) -> Result<(), u32> {
        for gen in [0u16, 2] {
            let page = (gen + (reg >= 0x20) as u16) << 12;
            let go = |io: &mut Self, bit: u16| {
                io.w8(0x10a0, reg & 0x1f);
                let v = io.r16(0x10a0) & !0x3000 | page;
                io.w16(0x10a0, v);
                io.w16(0x10a0, v | bit);
                io.poll(0x10a0, bit as u32, 0, 2000).then_some(()).ok_or(0x10a0u32)
            };
            go(self, 0x200)?;
            let old = self.r16(0x10a6);
            let new = f(old);
            if new != old {
                self.w16(0x10a4, new);
                go(self, 0x100)?;
            }
        }
        Ok(())
    }

    /// Toglie di mezzo il Bluetooth: la radio è tutta della Wi-Fi.
    pub fn wifi_only(&mut self) {
        self.lte_write(0x38, 0x7700_7700);
        self.set8(0x73, 4);
        self.w16(0xc67c, 0x111);
    }

    /// Porta 0 del controllore; `linked`: stazione di una rete, col suo intervallo dei beacon.
    pub fn port(&mut self, linked: bool, interval: u16) {
        const CFG: u32 = 0xc400;
        if self.r32(CFG) & 4 != 0 {
            self.us((interval as u32 + 1) * 1000);
            self.clr32(CFG, 4 | 0x1_0000);
            self.set32(CFG, 0x20);
            self.w32(0xc434, 0);
        }
        self.clr32(CFG, 3);
        self.mask32(CFG, 0xc00, 2 * linked as u32);
        if linked {
            self.set32(CFG, 0x1_2000 | 0x10 | 8);
        } else {
            self.clr32(CFG, 0x1_2000 | 0x10 | 8);
        }
        self.clr32(CFG, 0x1000);
        self.mask32(0xc414, 0xffff, interval as u32);
        self.w8(0xc590, 0);
        self.set8(0xca08, 3);
        self.mask16(0xc426, 0xff00, linked as u16);
        self.clr32(0xc63c, 0x1_0001);
        self.mask32(0xc404, 0xff, 2);
        self.mask32(0xc404, 0xfff_0000, 0xc8);
        self.mask32(0xc408, 0xfff_0000, 0);
        self.mask16(0xc40e, 0xfff, 5);
        self.mask16(0xc412, 0xff00, 1);
        self.mask32(0xc6a0, 0x3f, 0);
        self.clr32(0xc568, 0xff_fffe);
        self.set32(CFG, 4);
        self.us(20);
        self.mask32(0xc40c, 0xfff, 0xa0);
        self.mask32(0xce84, 0x7ff, 0);
    }

    /// Tabelle della stazione 0 nella memoria del controllore.
    pub fn station_tables(&mut self) {
        for i in 0..4 {
            self.w32(0xc04, 0x1880_0000 + (i << 2));
            self.w32(0x4_0000, 0);
        }
        self.w32(0xc04, 0x1884_0000);
        for (i, v) in [4, 0x400a_0004, 0, 0, 0, 0xe43_000b, 0, 0xb_8109].into_iter().enumerate() {
            self.w32(0x4_0000 + 4 * i as u32, v);
        }
    }
}
