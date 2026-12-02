//! Accelerometro, giroscopio e bussola: ICM-20948 (Sense HAT (B) di Waveshare) via I2C.
//! Registri dal datasheet TDK (banco 0); bussola AK09916 dietro il bypass I2C. Solo interi.

use crate::i2c::{I2c, I2cError};

pub const ADDR: u8 = 0x68;
const AK: u8 = 0x0C;
const WHO_AM_I: u8 = 0x00;
const ID: u8 = 0xEA;
const PWR_MGMT_1: u8 = 0x06;
const PWR_MGMT_2: u8 = 0x07;
const INT_PIN_CFG: u8 = 0x0F;
const BYPASS_EN: u8 = 0x02;
const ACCEL_XOUT_H: u8 = 0x2D;
const BANK_SEL: u8 = 0x7F;
const AK_WIA2: u8 = 0x01;
const AK_ID: u8 = 0x09;
const AK_HXL: u8 = 0x11;
const AK_CNTL2: u8 = 0x31;
const AK_100HZ: u8 = 0x08;

/// Una lettura: accelerazione in mg, rotazione in milligradi/s, campo magnetico in decimi di µT.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Misura {
    pub acc_mg: [i32; 3],
    pub gyro_mdps: [i32; 3],
    pub mag_dut: Option<[i32; 3]>,
}

/// Verso dello schermo, dalla gravità.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verso {
    Verticale,
    Capovolto,
    OrizzontaleSinistra,
    OrizzontaleDestra,
    /// Steso sul tavolo: si tiene il verso di prima.
    Piatto,
}

pub struct Icm20948 {
    addr: u8,
    bussola: bool,
}

impl Icm20948 {
    /// Sveglia il chip, accende accelerometro e giroscopio (±2 g, ±250 °/s) e, se c'è, la bussola.
    pub fn init(bus: &mut dyn I2c, addr: u8) -> Result<Self, I2cError> {
        let mut id = [0];
        bus.write(addr, &[BANK_SEL, 0])?;
        bus.write_read(addr, &[WHO_AM_I], &mut id)?;
        if id[0] != ID {
            return Err(I2cError::Chip);
        }
        bus.write(addr, &[PWR_MGMT_1, 0x01])?; // fuori dal sonno, clock migliore
        bus.write(addr, &[PWR_MGMT_2, 0x00])?; // tutti gli assi accesi
        bus.write(addr, &[INT_PIN_CFG, BYPASS_EN])?;
        let bussola = bus.write_read(AK, &[AK_WIA2], &mut id).is_ok()
            && id[0] == AK_ID
            && bus.write(AK, &[AK_CNTL2, AK_100HZ]).is_ok();
        Ok(Icm20948 { addr, bussola })
    }

    pub fn leggi(&mut self, bus: &mut dyn I2c) -> Result<Misura, I2cError> {
        let mut r = [0u8; 12];
        bus.write_read(self.addr, &[ACCEL_XOUT_H], &mut r)?;
        let be = |i: usize| i16::from_be_bytes([r[2 * i], r[2 * i + 1]]) as i32;
        let mut m = Misura::default();
        for k in 0..3 {
            m.acc_mg[k] = be(k) * 1000 / 16384;
            m.gyro_mdps[k] = be(3 + k) * 1000 / 131;
        }
        if self.bussola {
            // HXL..HZH più ST2 (la lettura di ST2 sblocca il campione seguente).
            let mut h = [0u8; 9];
            if bus.write_read(AK, &[AK_HXL], &mut h).is_ok() {
                let le = |i: usize| i16::from_le_bytes([h[2 * i], h[2 * i + 1]]) as i32;
                m.mag_dut = Some([le(0) * 3 / 2, le(1) * 3 / 2, le(2) * 3 / 2]); // 0,15 µT/LSB
            }
        }
        Ok(m)
    }
}

/// Verso dello schermo: l'asse con più gravità vince se supera ~0,6 g.
pub fn verso(acc_mg: [i32; 3]) -> Verso {
    let [x, y, z] = acc_mg;
    if z.abs() > x.abs().max(y.abs()) || x.abs().max(y.abs()) < 600 {
        return Verso::Piatto;
    }
    match (x.abs() > y.abs(), x, y) {
        (true, x, _) if x > 0 => Verso::OrizzontaleSinistra,
        (true, _, _) => Verso::OrizzontaleDestra,
        (false, _, y) if y > 0 => Verso::Verticale,
        _ => Verso::Capovolto,
    }
}

/// Scossa: accelerazione totale lontana da 1 g di più di `soglia_mg`.
pub fn scossa(acc_mg: [i32; 3], soglia_mg: i32) -> bool {
    let q: i64 = acc_mg.iter().map(|&a| (a as i64) * (a as i64)).sum();
    let (lo, hi) = ((1000 - soglia_mg).max(0) as i64, (1000 + soglia_mg) as i64);
    q < lo * lo || q > hi * hi
}
