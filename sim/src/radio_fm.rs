//! Radio FM, AM (onde medie, lunghe, corte) con RDS: Si4735/Si4732 via I2C, a comandi.
//! Solo ricezione di trasmissioni pubbliche. Comandi dalla guida AN332 di Skyworks; la parte AM
//! (0x40-0x42, proprietà 0x34xx) è **da verificare** sul chip.

use crate::i2c::{I2c, I2cError};

/// Indirizzo con SEN a massa (0x63 con SEN alto).
pub const ADDR: u8 = 0x11;
const POWER_UP: u8 = 0x01;
const POWER_DOWN: u8 = 0x11;
const SET_PROPERTY: u8 = 0x12;
const GET_INT_STATUS: u8 = 0x14;
const FM_TUNE_FREQ: u8 = 0x20;
const FM_SEEK_START: u8 = 0x21;
const FM_TUNE_STATUS: u8 = 0x22;
const FM_RDS_STATUS: u8 = 0x24;
const AM_TUNE_FREQ: u8 = 0x40;
const AM_SEEK_START: u8 = 0x41;
const AM_TUNE_STATUS: u8 = 0x42;
const CTS: u8 = 0x80;
const ERR: u8 = 0x40;
const STCINT: u8 = 0x01;
const OPMODE_ANALOG: u8 = 0x05;
const RX_VOLUME: u16 = 0x4000;
const RX_HARD_MUTE: u16 = 0x4001;
const FM_BAND: [u16; 3] = [0x1400, 0x1401, 0x1402];
const AM_BAND: [u16; 3] = [0x3400, 0x3401, 0x3402];
const FM_RDS_INT_SOURCE: u16 = 0x1500;
const FM_RDS_CONFIG: u16 = 0x1502;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Banda {
    /// 87,5-108 MHz, passo 100 kHz. Frequenze in decine di kHz (10110 = 101,1 MHz).
    Fm,
    /// Onde medie 520-1710 kHz, passo 9 kHz (Europa). Frequenze in kHz.
    Om,
    /// Onde lunghe 153-279 kHz, passo 9 kHz.
    Ol,
    /// Onde corte 2,3-26,1 MHz, passo 5 kHz.
    Oc,
}

impl Banda {
    /// (minimo, massimo, passo) nell'unità della banda.
    pub fn limiti(self) -> (u16, u16, u16) {
        match self {
            Banda::Fm => (8750, 10800, 10),
            Banda::Om => (520, 1710, 9),
            Banda::Ol => (153, 279, 9),
            Banda::Oc => (2300, 26100, 5),
        }
    }
    fn fm(self) -> bool {
        self == Banda::Fm
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stazione {
    pub freq: u16,
    /// dBµV e dB.
    pub rssi: u8,
    pub snr: u8,
    pub valida: bool,
}

/// Nome della stazione (RDS PS, 8 caratteri), costruito a pezzi di 2.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rds {
    pub ps: [u8; 8],
    visti: u8,
}

impl Rds {
    /// Il nome è completo quando sono arrivati tutti e 4 i segmenti.
    pub fn nome(&self) -> Option<&[u8]> {
        (self.visti == 0x0F).then_some(&self.ps[..])
    }
}

pub struct Si4735 {
    addr: u8,
    banda: Banda,
    pub rds: Rds,
}

fn attendi_cts(bus: &mut dyn I2c, addr: u8, r: &mut [u8]) -> Result<(), I2cError> {
    for _ in 0..1000 {
        bus.read(addr, r)?;
        if r[0] & CTS != 0 {
            return if r[0] & ERR != 0 { Err(I2cError::Chip) } else { Ok(()) };
        }
    }
    Err(I2cError::Bus)
}

impl Si4735 {
    fn cmd(&self, bus: &mut dyn I2c, c: &[u8], r: &mut [u8]) -> Result<(), I2cError> {
        bus.write(self.addr, c)?;
        attendi_cts(bus, self.addr, r)
    }

    fn prop(&self, bus: &mut dyn I2c, p: u16, v: u16) -> Result<(), I2cError> {
        let [ph, pl] = p.to_be_bytes();
        let [vh, vl] = v.to_be_bytes();
        self.cmd(bus, &[SET_PROPERTY, 0, ph, pl, vh, vl], &mut [0])
    }

    /// Accende il ricevitore sulla banda, con uscita audio analogica.
    pub fn accendi(bus: &mut dyn I2c, addr: u8, banda: Banda) -> Result<Self, I2cError> {
        let r = Si4735 { addr, banda, rds: Rds::default() };
        let func = if banda.fm() { 0 } else { 1 };
        r.cmd(bus, &[POWER_UP, 0x10 | func, OPMODE_ANALOG], &mut [0])?; // XOSCEN: quarzo 32768 Hz
        let (lo, hi, passo) = banda.limiti();
        let props = if banda.fm() { FM_BAND } else { AM_BAND };
        for (p, v) in props.into_iter().zip([lo, hi, passo]) {
            r.prop(bus, p, v)?;
        }
        if banda.fm() {
            r.prop(bus, FM_RDS_INT_SOURCE, 0x0001)?;
            r.prop(bus, FM_RDS_CONFIG, 0xAA01)?; // RDS acceso, errori tollerati 2 per blocco
        }
        Ok(r)
    }

    pub fn spegni(self, bus: &mut dyn I2c) -> Result<(), I2cError> {
        self.cmd(bus, &[POWER_DOWN], &mut [0])
    }

    pub fn volume(&self, bus: &mut dyn I2c, v: u8) -> Result<(), I2cError> {
        self.prop(bus, RX_VOLUME, v.min(63) as u16)
    }

    /// Silenzia l'uscita audio (destra e sinistra).
    pub fn muto(&self, bus: &mut dyn I2c, muto: bool) -> Result<(), I2cError> {
        self.prop(bus, RX_HARD_MUTE, if muto { 3 } else { 0 })
    }

    pub fn banda(&self) -> Banda {
        self.banda
    }

    /// Sintonizza `freq` (unità della banda) e aspetta la fine.
    pub fn sintonizza(&mut self, bus: &mut dyn I2c, freq: u16) -> Result<Stazione, I2cError> {
        let (lo, hi, _) = self.banda.limiti();
        if !(lo..=hi).contains(&freq) {
            return Err(I2cError::Chip);
        }
        let [fh, fl] = freq.to_be_bytes();
        if self.banda.fm() {
            self.cmd(bus, &[FM_TUNE_FREQ, 0, fh, fl, 0], &mut [0])?;
        } else {
            self.cmd(bus, &[AM_TUNE_FREQ, 0, fh, fl, 0, 0], &mut [0])?;
        }
        self.rds = Rds::default();
        self.stato(bus)
    }

    /// Cerca la prossima stazione (su o giù). `None` se la banda è finita senza trovarne.
    pub fn cerca(&mut self, bus: &mut dyn I2c, su: bool) -> Result<Option<Stazione>, I2cError> {
        let c = if self.banda.fm() { FM_SEEK_START } else { AM_SEEK_START };
        let a = if su { 0x08 } else { 0x00 }; // SEEKUP, senza WRAP
        if self.banda.fm() {
            self.cmd(bus, &[c, a], &mut [0])?;
        } else {
            self.cmd(bus, &[c, a, 0, 0, 0, 0], &mut [0])?;
        }
        self.rds = Rds::default();
        let s = self.stato(bus)?;
        Ok(s.valida.then_some(s))
    }

    /// Scansione: tutte le stazioni della banda, dal basso. Ritorna quante ne ha scritte.
    pub fn scansione(&mut self, bus: &mut dyn I2c, out: &mut [Stazione]) -> Result<usize, I2cError> {
        let (lo, _, _) = self.banda.limiti();
        self.sintonizza(bus, lo)?;
        let mut n = 0;
        let mut ultima = 0;
        while n < out.len() {
            match self.cerca(bus, true)? {
                Some(s) if s.freq > ultima => {
                    out[n] = s;
                    n += 1;
                    ultima = s.freq;
                }
                _ => break,
            }
        }
        Ok(n)
    }

    /// Aspetta STC (fine sintonia o ricerca) e legge frequenza e segnale.
    fn stato(&self, bus: &mut dyn I2c) -> Result<Stazione, I2cError> {
        let mut st = [0u8];
        for _ in 0..1000 {
            self.cmd(bus, &[GET_INT_STATUS], &mut st)?;
            if st[0] & STCINT != 0 {
                let c = if self.banda.fm() { FM_TUNE_STATUS } else { AM_TUNE_STATUS };
                let mut r = [0u8; 8];
                self.cmd(bus, &[c, 0x01], &mut r)?; // INTACK
                let bltf = r[1] & 0x80 != 0;
                return Ok(Stazione {
                    freq: u16::from_be_bytes([r[2], r[3]]),
                    rssi: r[4],
                    snr: r[5],
                    valida: r[1] & 0x01 != 0 && !bltf,
                });
            }
        }
        Err(I2cError::Bus)
    }

    /// Legge i gruppi RDS in coda e aggiorna il nome della stazione (gruppo 0A/0B).
    pub fn leggi_rds(&mut self, bus: &mut dyn I2c) -> Result<(), I2cError> {
        if !self.banda.fm() {
            return Ok(());
        }
        for _ in 0..16 {
            let mut r = [0u8; 13];
            self.cmd(bus, &[FM_RDS_STATUS, 0x01], &mut r)?;
            if r[3] == 0 && r[1] & 0x01 == 0 {
                break; // coda vuota
            }
            let b = u16::from_be_bytes([r[6], r[7]]);
            let errori_bd = (r[12] >> 4) & 3 | r[12] & 3;
            if b >> 12 == 0 && errori_bd == 0 {
                let seg = (b & 3) as usize;
                self.rds.ps[2 * seg] = r[10];
                self.rds.ps[2 * seg + 1] = r[11];
                self.rds.visti |= 1 << seg;
            }
            if r[3] <= 1 {
                break;
            }
        }
        Ok(())
    }
}
