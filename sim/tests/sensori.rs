//! GPS (NMEA e SIM7600), accelerometro/giroscopio/bussola (ICM-20948) e radio FM/AM (Si4735),
//! contro chip finti che seguono i registri e i comandi dei datasheet.

use haiku_alloc_sim::gnss::{cgpsinfo, nmea};
use haiku_alloc_sim::i2c::{I2c, I2cError};
use haiku_alloc_sim::imu::{scossa, verso, Icm20948, Verso, ADDR as IMU};
use haiku_alloc_sim::radio_fm::{Banda, Si4735, Stazione, ADDR as FM};
use std::collections::HashMap;

// ---------- GPS ----------

#[test]
fn nmea_rmc_e_gga_esempi_classici() {
    let f = nmea(b"$GPRMC,123519,A,4807.038,N,01131.000,E,022.4,084.4,230394,003.1,W*6A").unwrap();
    assert_eq!((f.lat_e7, f.lon_e7), (481_173_000, 115_166_666));
    assert_eq!((f.velocita_cms, f.rotta_d, f.ora, f.data), (Some(1152), Some(844), Some(123519), Some(230394)));
    let g = nmea(b"$GPGGA,123519,4807.038,N,01131.000,E,1,08,0.9,545.4,M,46.9,M,,*47").unwrap();
    assert_eq!((g.lat_e7, g.sats, g.quota_cm), (481_173_000, Some(8), Some(54_540)));
}

#[test]
fn nmea_rifiuta_checksum_errato_e_fix_assente() {
    assert!(nmea(b"$GPRMC,123519,A,4807.038,N,01131.000,E,022.4,084.4,230394,003.1,W*6B").is_none());
    assert!(nmea(b"$GPRMC,123519,A,4807.038,N,01131.000,E,022.4,084.4,230394,003.1,W").is_none());
    // Stato V (non valido): nessuna posizione.
    let mut s = b"GNRMC,000000,V,,,,,,,010100,,,N".to_vec();
    let ck = s.iter().fold(0u8, |a, b| a ^ b);
    s.splice(0..0, *b"$");
    s.extend_from_slice(format!("*{ck:02X}").as_bytes());
    assert!(nmea(&s).is_none());
}

#[test]
fn cgpsinfo_del_sim7600_emisferi_sud_ovest() {
    let f = cgpsinfo(b"3352.128000,S,15112.558000,E,021226,031500.0,58.2,0.0,").unwrap();
    assert_eq!((f.lat_e7, f.lon_e7, f.quota_cm), (-338_688_000, 1_512_093_000, Some(5820)));
    assert_eq!((f.data, f.ora, f.velocita_cms), (Some(21226), Some(31500), Some(0)));
    assert!(cgpsinfo(b",,,,,,,,").is_none());
    assert!(cgpsinfo(b"4061.0,N,07400.0,W,,,,,").is_none(), "61 minuti non esistono");
}

// ---------- Bus finto ----------

/// ICM-20948 e AK09916 come mappe di registri; Si4735 come macchina a comandi.
#[derive(Default)]
struct Bus {
    regs: HashMap<(u8, u8), u8>,
    scritti: Vec<(u8, Vec<u8>)>,
    fm: Option<Radio>,
}

impl I2c for Bus {
    fn write(&mut self, addr: u8, d: &[u8]) -> Result<(), I2cError> {
        self.scritti.push((addr, d.to_vec()));
        if addr == FM {
            return self.fm.as_mut().ok_or(I2cError::Nack)?.comando(d);
        }
        if !self.regs.keys().any(|k| k.0 == addr) {
            return Err(I2cError::Nack);
        }
        for (i, &v) in d[1..].iter().enumerate() {
            self.regs.insert((addr, d[0] + i as u8), v);
        }
        Ok(())
    }
    fn write_read(&mut self, addr: u8, w: &[u8], r: &mut [u8]) -> Result<(), I2cError> {
        if addr == FM {
            let fm = self.fm.as_mut().ok_or(I2cError::Nack)?;
            r.iter_mut().zip(fm.risposta.iter().chain(std::iter::repeat(&0))).for_each(|(a, b)| *a = *b);
            return Ok(());
        }
        if !self.regs.keys().any(|k| k.0 == addr) {
            return Err(I2cError::Nack);
        }
        for (i, b) in r.iter_mut().enumerate() {
            *b = *self.regs.get(&(addr, w[0] + i as u8)).unwrap_or(&0);
        }
        Ok(())
    }
}

// ---------- IMU ----------

fn imu_bus(con_bussola: bool) -> Bus {
    let mut b = Bus::default();
    b.regs.insert((IMU, 0x00), 0xEA);
    b.regs.insert((IMU, 0x06), 0x41); // al reset dorme
    // Accelerazione (0, +1 g, 0) a ±2 g; giroscopio X = +90 °/s a ±250 °/s.
    for (r, v) in [(0x2D, 0i16), (0x2F, 16384), (0x31, 0), (0x33, 11790), (0x35, 0), (0x37, -131)] {
        let [h, l] = v.to_be_bytes();
        b.regs.insert((IMU, r), h);
        b.regs.insert((IMU, r + 1), l);
    }
    if con_bussola {
        b.regs.insert((0x0C, 0x01), 0x09);
        for (r, v) in [(0x11, 200i16), (0x13, -100), (0x15, 300)] {
            let [l, h] = v.to_le_bytes();
            b.regs.insert((0x0C, r), l);
            b.regs.insert((0x0C, r + 1), h);
        }
    }
    b
}

#[test]
fn imu_si_sveglia_e_legge_in_unita_fisiche() {
    let mut b = imu_bus(true);
    let mut imu = Icm20948::init(&mut b, IMU).unwrap();
    assert_eq!(b.regs[&(IMU, 0x06)], 0x01, "fuori dal sonno");
    assert_eq!(b.regs[&(0x0C, 0x31)], 0x08, "bussola a 100 Hz");
    let m = imu.leggi(&mut b).unwrap();
    assert_eq!(m.acc_mg, [0, 1000, 0]);
    assert_eq!(m.gyro_mdps, [90_000, 0, -1000]);
    assert_eq!(m.mag_dut, Some([300, -150, 450])); // 30 µT, -15 µT, 45 µT
    assert_eq!(verso(m.acc_mg), Verso::Verticale);
}

#[test]
fn imu_senza_bussola_e_chip_sbagliato() {
    let mut b = imu_bus(false);
    let m = Icm20948::init(&mut b, IMU).unwrap().leggi(&mut b).unwrap();
    assert_eq!(m.mag_dut, None);
    b.regs.insert((IMU, 0x00), 0x71); // un MPU-9250 al suo posto
    assert_eq!(Icm20948::init(&mut b, IMU).err(), Some(I2cError::Chip));
    assert_eq!(Icm20948::init(&mut Bus::default(), IMU).err(), Some(I2cError::Nack));
}

#[test]
fn verso_dello_schermo_e_scossa() {
    assert_eq!(verso([980, 50, 100]), Verso::OrizzontaleSinistra);
    assert_eq!(verso([-980, 50, 100]), Verso::OrizzontaleDestra);
    assert_eq!(verso([0, -990, 50]), Verso::Capovolto);
    assert_eq!(verso([10, 20, 1000]), Verso::Piatto);
    assert!(!scossa([0, 0, 1000], 500));
    assert!(scossa([1800, 900, 1000], 500));
    assert!(scossa([0, 0, 100], 500), "caduta libera");
}

// ---------- Radio ----------

/// Si4735 finto: stazioni (freq, rssi) in banda, ricerca verso l'alto senza wrap, RDS in coda.
struct Radio {
    acceso: Option<u8>,
    props: HashMap<u16, u16>,
    stazioni: Vec<(u16, u8)>,
    freq: u16,
    valida: bool,
    stc: bool,
    risposta: Vec<u8>,
    rds: Vec<[u8; 8]>,
}

impl Radio {
    fn new(stazioni: &[(u16, u8)]) -> Self {
        Radio { acceso: None, props: HashMap::new(), stazioni: stazioni.to_vec(), freq: 0, valida: false, stc: false, risposta: vec![0x80], rds: vec![] }
    }
    fn comando(&mut self, d: &[u8]) -> Result<(), I2cError> {
        let ok = |r: &mut Self, v: Vec<u8>| r.risposta = v;
        match d[0] {
            0x01 => {
                self.acceso = Some(d[1] & 0x0F);
                ok(self, vec![0x80]);
            }
            0x12 => {
                self.props.insert(u16::from_be_bytes([d[2], d[3]]), u16::from_be_bytes([d[4], d[5]]));
                ok(self, vec![0x80]);
            }
            0x20 | 0x40 => {
                self.freq = u16::from_be_bytes([d[2], d[3]]);
                self.valida = self.stazioni.iter().any(|s| s.0 == self.freq);
                self.stc = true;
                ok(self, vec![0x80]);
            }
            0x21 | 0x41 => {
                assert_eq!(d[1] & 0x0C, 0x08, "su, senza wrap");
                let top = self.props[&if d[0] == 0x21 { 0x1401 } else { 0x3401 }];
                match self.stazioni.iter().find(|s| s.0 > self.freq && s.0 <= top) {
                    Some(s) => (self.freq, self.valida) = (s.0, true),
                    None => (self.freq, self.valida) = (top, false),
                }
                self.stc = true;
                ok(self, vec![0x80]);
            }
            0x14 => ok(self, vec![0x80 | self.stc as u8]),
            0x22 | 0x42 => {
                self.stc = false;
                let bltf = if self.valida { 0 } else { 0x80 };
                let rssi = self.stazioni.iter().find(|s| s.0 == self.freq).map_or(3, |s| s.1);
                let [h, l] = self.freq.to_be_bytes();
                ok(self, vec![0x80, bltf | self.valida as u8, h, l, rssi, rssi / 2, 0, 0]);
            }
            0x24 => {
                let mut r = vec![0x80, 0, 0, self.rds.len() as u8, 0, 0];
                if let Some(g) = (!self.rds.is_empty()).then(|| self.rds.remove(0)) {
                    r[1] = 1;
                    r.extend_from_slice(&g[2..]);
                    r.splice(4..6, g[..2].iter().copied());
                    r.push(0);
                }
                r.resize(13, 0);
                ok(self, r);
            }
            0x11 => {
                self.acceso = None;
                ok(self, vec![0x80]);
            }
            _ => ok(self, vec![0xC0]), // ERR
        }
        Ok(())
    }
}

fn radio_bus(stazioni: &[(u16, u8)]) -> Bus {
    Bus { fm: Some(Radio::new(stazioni)), ..Bus::default() }
}

#[test]
fn fm_accensione_sintonia_e_scansione() {
    let mut b = radio_bus(&[(8890, 40), (10110, 55), (10550, 30)]);
    let mut r = Si4735::accendi(&mut b, FM, Banda::Fm).unwrap();
    let chip = b.fm.as_ref().unwrap();
    assert_eq!(chip.acceso, Some(0));
    assert_eq!((chip.props[&0x1400], chip.props[&0x1401], chip.props[&0x1402]), (8750, 10800, 10));
    let s = r.sintonizza(&mut b, 10110).unwrap();
    assert_eq!(s, Stazione { freq: 10110, rssi: 55, snr: 27, valida: true });
    assert!(!r.sintonizza(&mut b, 9000).unwrap().valida);
    assert_eq!(r.sintonizza(&mut b, 11000).err(), Some(I2cError::Chip));
    let mut out = [Stazione::default(); 8];
    let n = r.scansione(&mut b, &mut out).unwrap();
    assert_eq!(out[..n].iter().map(|s| s.freq).collect::<Vec<_>>(), vec![8890, 10110, 10550]);
    r.volume(&mut b, 200).unwrap();
    assert_eq!(b.fm.as_ref().unwrap().props[&0x4000], 63);
    r.muto(&mut b, true).unwrap();
    assert_eq!(b.fm.as_ref().unwrap().props[&0x4001], 3);
}

#[test]
fn onde_medie_e_corte() {
    let mut b = radio_bus(&[(657, 60), (900, 45)]);
    let mut r = Si4735::accendi(&mut b, FM, Banda::Om).unwrap();
    assert_eq!(b.fm.as_ref().unwrap().acceso, Some(1), "funzione AM");
    let mut out = [Stazione::default(); 4];
    let n = r.scansione(&mut b, &mut out).unwrap();
    assert_eq!(out[..n].iter().map(|s| (s.freq, s.rssi)).collect::<Vec<_>>(), vec![(657, 60), (900, 45)]);
    r.spegni(&mut b).unwrap();
    let mut b = radio_bus(&[(9410, 35)]);
    let mut r = Si4735::accendi(&mut b, FM, Banda::Oc).unwrap();
    assert_eq!(r.cerca(&mut b, true).unwrap().map(|s| s.freq), Some(9410));
    assert_eq!(r.cerca(&mut b, true).unwrap(), None, "fine banda");
}

#[test]
fn rds_compone_il_nome_della_stazione() {
    let mut b = radio_bus(&[(10110, 55)]);
    let mut r = Si4735::accendi(&mut b, FM, Banda::Fm).unwrap();
    r.sintonizza(&mut b, 10110).unwrap();
    // Gruppi 0A: blocco B = 0x0000 | segmento, blocco D = 2 caratteri.
    let g = |seg: u8, d: &[u8; 2]| [0x52, 0x01, 0x00, seg, 0, 0, d[0], d[1]];
    b.fm.as_mut().unwrap().rds = vec![g(0, b"RA"), g(1, b"DI"), g(3, b" 1")];
    r.leggi_rds(&mut b).unwrap();
    assert_eq!(r.rds.nome(), None, "manca un segmento");
    b.fm.as_mut().unwrap().rds = vec![g(2, b"O ")];
    r.leggi_rds(&mut b).unwrap();
    assert_eq!(r.rds.nome(), Some(&b"RADIO  1"[..]));
}
