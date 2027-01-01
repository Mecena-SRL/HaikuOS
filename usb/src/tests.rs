//! Prove di insieme con un dispositivo finto: scoperta, piano, attivazione, registro.

use crate::atom::{AtomId, Cap};
use crate::compose::{compose, Function, Status};
use crate::desc::{self, Transfer};
use crate::discover::discover;
use crate::pipe::{Pipes, XferError};
use crate::setup::{self, Setup};
use crate::{cdc, msc, registry, uas};
use haiku_serial::{Line, Serial};
use std::vec::Vec;

/// Tutti gli atomi che la piattaforma di prova sa eseguire.
const ALL: &[AtomId] = &[
    AtomId::Control, AtomId::BulkIn, AtomId::BulkOut, AtomId::InterruptIn, AtomId::InterruptOut, AtomId::IsoIn,
    AtomId::IsoOut, AtomId::HidDesc, AtomId::BootSubclass, AtomId::CdcUnionDesc, AtomId::HidBootKeyboard,
    AtomId::HidBootMouse, AtomId::HidReport, AtomId::MscBot, AtomId::Uas, AtomId::Scsi, AtomId::CdcAcm, AtomId::Hub,
    AtomId::Audio, AtomId::Video, AtomId::Printer, AtomId::IppUsb, AtomId::Ptp, AtomId::Adb, AtomId::Raw,
];

fn device(class: u8, usb: u16, vid: u16, pid: u16) -> [u8; 18] {
    let u = usb.to_le_bytes();
    let v = vid.to_le_bytes();
    let p = pid.to_le_bytes();
    [18, 1, u[0], u[1], class, 0, 0, 64, v[0], v[1], p[0], p[1], 0, 1, 1, 2, 3, 1]
}

fn config(ifaces: u8, parts: &[&[u8]]) -> Vec<u8> {
    let body: Vec<u8> = parts.concat();
    let total = (9 + body.len()) as u16;
    let t = total.to_le_bytes();
    let mut c = vec![9, 2, t[0], t[1], ifaces, 1, 0, 0x80, 50];
    c.extend(body);
    c
}

fn iface(n: u8, alt: u8, eps: u8, class: u8, sub: u8, proto: u8) -> [u8; 9] {
    [9, 4, n, alt, eps, class, sub, proto, 0]
}

fn ep(addr: u8, attrs: u8, mps: u16, interval: u8) -> [u8; 7] {
    let m = mps.to_le_bytes();
    [7, 5, addr, attrs, m[0], m[1], interval]
}

const HID_KBD: [u8; 9] = [9, 0x21, 0x11, 0x01, 0, 1, 0x22, 63, 0];

fn kbd_config() -> Vec<u8> {
    config(1, &[&iface(0, 0, 1, 3, 1, 1), &HID_KBD, &ep(0x81, 3, 8, 10)])
}

fn msc_config() -> Vec<u8> {
    config(1, &[&iface(0, 0, 2, 8, 6, 0x50), &ep(0x81, 2, 512, 0), &ep(0x02, 2, 512, 0)])
}

fn acm_config() -> Vec<u8> {
    config(
        2,
        &[
            &[8, 0x0B, 0, 2, 2, 2, 1, 0],
            &iface(0, 0, 1, 2, 2, 1),
            &[5, 0x24, 0, 0x10, 1],
            &[5, 0x24, 1, 0, 1],
            &[4, 0x24, 2, 2],
            &[5, 0x24, 6, 0, 1],
            &ep(0x83, 3, 16, 255),
            &iface(1, 0, 2, 0x0A, 0, 0),
            &ep(0x81, 2, 64, 0),
            &ep(0x02, 2, 64, 0),
        ],
    )
}

fn str_desc(s: &str) -> Vec<u8> {
    let mut b = vec![0, 3];
    for u in s.encode_utf16() {
        b.extend(u.to_le_bytes());
    }
    b[0] = b.len() as u8;
    b
}

/// Dispositivo finto: descrittori, un disco Bulk-Only da 64 blocchi, una porta CDC.
struct Fake {
    dev: [u8; 18],
    cfgs: Vec<Vec<u8>>,
    bos: Option<Vec<u8>>,
    log: Vec<Setup>,
    // Disco.
    disk: Vec<u8>,
    attention: bool,
    /// Perché: 0x29 è ripartito, 0x28 la scheda può essere un'altra.
    asc: u8,
    sense: [u8; 18],
    reply: Vec<u8>,
    csw: Option<[u8; 13]>,
    stall_data_once: bool,
    /// WRITE in corso: primo byte e quanti; poi protezione, cache e svuotamenti chiesti.
    out: Option<(usize, usize)>,
    protected: bool,
    no_cache: bool,
    syncs: u32,
    /// UAS: comandi insieme (0 = non è UAS), quanti gruppi e il più grande; disco da 2^33 blocchi.
    depth: usize,
    groups: Vec<usize>,
    huge: bool,
    // CDC.
    line: Option<[u8; 7]>,
    lines: u16,
    sent: Vec<u8>,
    resets: u32,
}

impl Fake {
    fn new(dev: [u8; 18], cfg: Vec<u8>) -> Fake {
        Fake {
            dev,
            cfgs: vec![cfg],
            bos: None,
            log: Vec::new(),
            disk: (0..64 * 512).map(|i| (i % 251) as u8).collect(),
            attention: true,
            asc: 0x29,
            sense: [0; 18],
            reply: Vec::new(),
            csw: None,
            stall_data_once: false,
            out: None,
            protected: false,
            no_cache: false,
            syncs: 0,
            depth: 0,
            groups: Vec::new(),
            huge: false,
            line: None,
            lines: 0,
            sent: Vec::new(),
            resets: 0,
        }
    }

    fn csw(tag: &[u8], residue: u32, status: u8) -> [u8; 13] {
        let mut c = [0u8; 13];
        c[..4].copy_from_slice(&0x5342_5355u32.to_le_bytes());
        c[4..8].copy_from_slice(tag);
        c[8..12].copy_from_slice(&residue.to_le_bytes());
        c[12] = status;
        c
    }

    fn scsi(&mut self, w: &[u8]) {
        let tag = &w[4..8];
        let len = u32::from_le_bytes([w[8], w[9], w[10], w[11]]) as usize;
        let cb = &w[15..15 + w[14] as usize];
        let mut status = 0;
        let sense = |key: u8, asc: u8| [0x70, 0, key, 0, 0, 0, 0, 10, 0, 0, 0, 0, asc, 0, 0, 0, 0, 0];
        self.reply = match cb[0] {
            msc::MODE_SENSE_6 => vec![3, 0, if self.protected { 0x80 } else { 0 }, 0],
            msc::WRITE_10 if self.attention => {
                (self.attention, self.sense, status) = (false, sense(6, self.asc), 1);
                self.out = Some((0, 0));
                vec![]
            }
            msc::WRITE_10 if self.protected => {
                (self.sense, status) = (sense(7, 0x27), 1);
                self.out = Some((0, 0));
                vec![]
            }
            msc::WRITE_10 => {
                let lba = u32::from_be_bytes([cb[2], cb[3], cb[4], cb[5]]) as usize;
                self.out = Some((lba * 512, u16::from_be_bytes([cb[7], cb[8]]) as usize * 512));
                vec![]
            }
            msc::SYNCHRONIZE_CACHE_10 => {
                self.syncs += 1;
                if self.no_cache {
                    (self.sense, status) = (sense(5, 0x20), 1);
                }
                vec![]
            }
            msc::INQUIRY if cb[1] & 1 == 1 && cb[2] == 0 => vec![0, 0, 0, 3, 0x00, 0x80, 0x83],
            msc::INQUIRY => {
                let mut r = vec![0u8; 36];
                r[1] = 0x80;
                r[8..16].copy_from_slice(b"HAIKU   ");
                r[16..32].copy_from_slice(b"DISCO DI PROVA  ");
                r[32..36].copy_from_slice(b"1.00");
                r
            }
            msc::TEST_UNIT_READY if self.attention => {
                self.attention = false;
                self.sense = [0x70, 0, 6, 0, 0, 0, 0, 10, 0, 0, 0, 0, self.asc, 0, 0, 0, 0, 0];
                status = 1;
                vec![]
            }
            msc::TEST_UNIT_READY => vec![],
            // Come su un disco vero, leggere l'errore lo cancella.
            msc::REQUEST_SENSE => core::mem::take(&mut self.sense).to_vec(),
            msc::READ_CAPACITY_10 if self.huge => vec![0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 2, 0],
            msc::SERVICE_IN_16 => {
                let mut r = (HUGE - 1).to_be_bytes().to_vec();
                r.extend([0, 0, 2, 0]);
                r.resize(32, 0);
                r
            }
            // Oltre 2^32 blocchi: qui l'indirizzo si ripiega sui 64 che ci sono davvero.
            msc::READ_16 => {
                let lba = u64::from_be_bytes(cb[2..10].try_into().unwrap());
                assert!(lba + 1 > 1 << 32 && lba < HUGE);
                let (at, n) = ((lba % 64) as usize, cb[13] as usize);
                self.disk[at * 512..(at + n) * 512].to_vec()
            }
            msc::WRITE_16 => {
                let lba = u64::from_be_bytes(cb[2..10].try_into().unwrap());
                self.out = Some(((lba % 64) as usize * 512, cb[13] as usize * 512));
                vec![]
            }
            msc::READ_CAPACITY_10 => vec![0, 0, 0, 63, 0, 0, 2, 0],
            msc::READ_10 => {
                let lba = u32::from_be_bytes([cb[2], cb[3], cb[4], cb[5]]) as usize;
                let n = u16::from_be_bytes([cb[7], cb[8]]) as usize;
                self.disk[lba * 512..(lba + n) * 512].to_vec()
            }
            _ => {
                status = 1;
                vec![]
            }
        };
        self.reply.truncate(len);
        let residue = if self.out.is_some() { 0 } else { (len - self.reply.len()) as u32 };
        self.csw = Some(Fake::csw(tag, residue, status));
    }
}

impl Pipes for Fake {
    fn control(&mut self, s: Setup, data: &mut [u8]) -> Result<usize, XferError> {
        self.log.push(s);
        let give = |src: &[u8], data: &mut [u8]| {
            let n = src.len().min(s.length as usize).min(data.len());
            data[..n].copy_from_slice(&src[..n]);
            Ok(n)
        };
        match (s.request_type, s.request) {
            (0x80, setup::GET_DESCRIPTOR) => match (s.value >> 8) as u8 {
                desc::DEVICE => give(&self.dev, data),
                desc::CONFIGURATION => match self.cfgs.get(s.value as u8 as usize) {
                    Some(c) => give(&c.clone(), data),
                    None => Err(XferError::Stall),
                },
                desc::STRING => match s.value as u8 {
                    0 => give(&[4, 3, 0x09, 0x04], data),
                    1 => give(&str_desc("Haiku"), data),
                    2 => give(&str_desc("Prova \"USB\""), data),
                    3 => give(&str_desc("SN42"), data),
                    _ => Err(XferError::Stall),
                },
                desc::BOS => match &self.bos {
                    Some(b) => give(&b.clone(), data),
                    None => Err(XferError::Stall),
                },
                _ => Err(XferError::Stall),
            },
            (0x80, setup::GET_STATUS) => give(&[1, 0], data),
            (0xA1, setup::MSC_GET_MAX_LUN) => give(&[0], data),
            (0x21, setup::MSC_RESET) => {
                self.resets += 1;
                Ok(0)
            }
            (0x02, setup::CLEAR_FEATURE) => Ok(0),
            (0x21, setup::CDC_SET_LINE_CODING) => {
                let mut l = [0u8; 7];
                l.copy_from_slice(&data[..7]);
                self.line = Some(l);
                Ok(7)
            }
            (0x21, setup::CDC_SET_CONTROL_LINE_STATE) => {
                self.lines = s.value;
                Ok(0)
            }
            _ => Err(XferError::Stall),
        }
    }

    fn bulk_in(&mut self, ep: u8, data: &mut [u8]) -> Result<usize, XferError> {
        assert_eq!(ep & 0x80, 0x80);
        if !self.reply.is_empty() {
            if self.stall_data_once {
                self.stall_data_once = false;
                self.reply.clear();
                if let Some(c) = &mut self.csw {
                    c[12] = 1;
                }
                return Err(XferError::Stall);
            }
            let n = self.reply.len().min(data.len());
            data[..n].copy_from_slice(&self.reply[..n]);
            self.reply.clear();
            return Ok(n);
        }
        match self.csw.take() {
            Some(c) => {
                data[..13].copy_from_slice(&c);
                Ok(13)
            }
            None => Err(XferError::Timeout),
        }
    }

    fn bulk_out(&mut self, _ep: u8, data: &[u8]) -> Result<usize, XferError> {
        if data.len() == 31 && data[..4] == 0x4342_5355u32.to_le_bytes() {
            self.scsi(data);
        } else if let Some((at, n)) = self.out.take() {
            self.disk[at..at + n].copy_from_slice(&data[..n]);
        } else {
            self.sent.extend_from_slice(data);
        }
        Ok(data.len())
    }

    fn reset_endpoint(&mut self, _ep: u8) -> Result<(), XferError> {
        Ok(())
    }

    fn uas_depth(&self) -> usize {
        self.depth.max(1)
    }

    /// Lo stesso disco visto da UAS: ogni comando passa da `scsi`, l'errore arriva con lo stato.
    fn uas(&mut self, jobs: &mut [uas::Job]) -> Result<(), XferError> {
        if self.depth == 0 {
            return Err(XferError::Io);
        }
        assert!(jobs.len() <= self.depth);
        self.groups.push(jobs.len());
        for (k, j) in jobs.iter_mut().enumerate() {
            assert_eq!((j.cmd[0], j.tag() as usize), (1, k + 1));
            let (len, input) = match &j.data {
                uas::Move::None => (0, false),
                uas::Move::In(b) => (b.len(), true),
                uas::Move::Out(b) => (b.len(), false),
            };
            let w = msc::cbw(1, len as u32, input, 0, &j.cmd[16..]);
            self.scsi(&w);
            let bad = self.csw.take().unwrap()[12] != 0;
            match &mut j.data {
                uas::Move::In(b) => {
                    b[..self.reply.len()].copy_from_slice(&self.reply);
                    j.got = self.reply.len();
                }
                uas::Move::Out(b) => {
                    if let Some((at, n)) = self.out.take() {
                        self.disk[at..at + n].copy_from_slice(&b[..n]);
                        j.got = n;
                    }
                }
                uas::Move::None => {}
            }
            self.reply.clear();
            j.status[0] = 3;
            j.status[2..4].copy_from_slice(&j.cmd[2..4]);
            j.status_len = 16;
            if bad {
                j.status[6] = 2;
                j.status[16..34].copy_from_slice(&core::mem::take(&mut self.sense));
                j.status_len = 34;
            }
        }
        Ok(())
    }
}

#[test]
fn iteratore_comune_dei_descrittori() {
    let c = kbd_config();
    let kinds: Vec<u8> = desc::iter(&c).map(|d| d.unwrap().kind).collect();
    assert_eq!(kinds, vec![2, 4, 0x21, 5]);
    // bLength 0: errore una sola volta, poi l'iteratore si ferma.
    let mut bad = c.clone();
    bad[9] = 0;
    let r: Vec<_> = desc::iter(&bad).collect();
    assert_eq!(r.len(), 2);
    assert_eq!(r[1], Err(desc::Error::BadLength));
}

#[test]
fn configurazioni_guaste_si_rifiutano() {
    let mut c = kbd_config();
    c[2] = 200; // wTotalLength oltre i byte veri
    assert_eq!(desc::parse_config(&c), Err(desc::Error::Truncated));
    // Endpoint prima di ogni interfaccia.
    let c = config(0, &[&ep(0x81, 3, 8, 10)]);
    assert_eq!(desc::parse_config(&c), Err(desc::Error::BadType));
    // Endpoint 0 dichiarato.
    let c = config(1, &[&iface(0, 0, 1, 3, 0, 0), &ep(0x80, 3, 8, 10)]);
    assert_eq!(desc::parse_config(&c), Err(desc::Error::BadType));
}

#[test]
fn tastiera_boot_piano_e_ripiego() {
    let c = desc::parse_config(&kbd_config()).unwrap();
    let (d, _) = desc::parse_device(&device(0, 0x200, 0x0627, 1)).unwrap();
    let p = compose(&d, &c, ALL);
    let u = p.units().next().unwrap();
    assert_eq!((u.function, u.status), (Function::Keyboard, Status::Ready));
    assert_eq!(u.class_atom(), Some(AtomId::HidBootKeyboard));
    assert_eq!(u.ep(AtomId::InterruptIn).map(|e| e.addr), Some(0x81));
    // Senza l'atomo boot, il compositore ripiega sul report generico.
    let no_boot: Vec<AtomId> = ALL.iter().copied().filter(|a| *a != AtomId::HidBootKeyboard).collect();
    let u = *compose(&d, &c, &no_boot).units().next().unwrap();
    assert_eq!((u.class_atom(), u.status), (Some(AtomId::HidReport), Status::Ready));
    // Senza nessun atomo HID: spento, con il motivo della variante preferita.
    let none: Vec<AtomId> = vec![AtomId::Control, AtomId::InterruptIn];
    let u = *compose(&d, &c, &none).units().next().unwrap();
    assert_eq!(u.status, Status::NotAvailable(AtomId::HidDesc));
}

#[test]
fn hid_senza_endpoint_resta_spento() {
    let c = desc::parse_config(&config(1, &[&iface(0, 0, 0, 3, 1, 2), &HID_KBD])).unwrap();
    let u = *compose(&desc::Device::default(), &c, ALL).units().next().unwrap();
    assert_eq!(u.status, Status::Missing(Cap::IntIn));
}

#[test]
fn disco_bulk_only_scoperta_e_lettura() {
    let mut f = Fake::new(device(0, 0x210, 0x46F4, 1), msc_config());
    // BOS con estensione USB 2.0 (LPM) e un Container ID.
    let mut bos = vec![5, 0x0F, 0, 0, 2, 7, 0x10, 2, 2, 0, 0, 0];
    bos.extend([20, 0x10, 4, 0]);
    bos.extend([0xAB; 16]);
    let t = (bos.len() as u16).to_le_bytes();
    bos[2] = t[0];
    bos[3] = t[1];
    f.bos = Some(bos);
    let found = discover(&mut f).unwrap();
    assert_eq!(found.refused, 0);
    assert_eq!((found.manufacturer.as_str(), found.serial.as_str()), ("Haiku", "SN42"));
    let b = found.bos.unwrap();
    assert!(b.lpm && b.container_id == Some([0xAB; 16]));
    assert_eq!(found.status, Some(1));
    // La scoperta ha mandato solo richieste ammesse.
    assert!(f.log.iter().all(|s| s.discovery_safe(0)));
    let cfg = found.config().unwrap();
    let plan = compose(&found.dev, &cfg, ALL);
    let u = *plan.ready().next().unwrap();
    assert_eq!(u.function, Function::MassStorage);
    assert!(u.has(AtomId::Scsi));
    // Attivazione: unit attention al primo TEST UNIT READY, poi pronto.
    let (i, o) = (u.ep(AtomId::BulkIn).unwrap().addr, u.ep(AtomId::BulkOut).unwrap().addr);
    let mut disk = msc::open(&mut f, u.iface, i, o).unwrap();
    assert_eq!((disk.blocks, disk.block_size), (64, 512));
    assert_eq!(msc::ascii(&disk.info.product), "DISCO DI PROVA");
    let mut s = [0u8; 1024];
    assert_eq!(disk.read(&mut f, 3, &mut s), Ok(1024));
    assert_eq!(s[0], (3 * 512 % 251) as u8);
    // Oltre la fine: rifiutato prima di mandare comandi.
    assert_eq!(disk.read(&mut f, 63, &mut s), Err(msc::Error::Short));
    let mut pages = [0u8; 8];
    assert_eq!(disk.vpd_pages(&mut f, &mut pages), 3);
    // Comandi che scrivono: rifiutati dall'atomo in sola lettura.
    let msc::Link::Bot(mut bot) = disk.link else { panic!() };
    assert_eq!(bot.command(&mut f, &[0x2A, 0, 0, 0, 0, 0, 0, 0, 1, 0], msc::Data::None), Err(msc::Error::Refused));
    // Registro: blocco leggibile e ritrovabile per identità.
    let mut out = [0u8; 2048];
    let n = registry::write(&found, &plan, &["blocchi 64x512"], &mut out).unwrap();
    let text = std::str::from_utf8(&out[..n]).unwrap();
    assert!(text.contains("usb 46f4:0001 serie=SN42"));
    assert!(text.contains("nome \"Haiku\" \"Prova _USB_\""));
    assert!(text.contains("if 0 08/06/50 mass storage pronto: controllo bulk-in@81 bulk-out@02 msc-bulk-only scsi"));
    assert!(text.contains("cap blocchi 64x512"));
    let reg = format!("{}\n{}", registry::HEADER, text);
    assert_eq!(registry::find(&reg, 0x46F4, 1, "SN42"), Some(text.trim_end()));
    assert_eq!(registry::find(&reg, 0x46F4, 2, "SN42"), None);
}

#[test]
fn si_scrive_solo_se_chiesto_e_se_non_e_protetto() {
    let mut f = Fake::new(device(0, 0x200, 1, 1), msc_config());
    let mut disk = msc::open(&mut f, 0, 0x81, 0x02).unwrap();
    let prima = f.disk.clone();
    let b = [0xA5u8; 1024];
    assert_eq!(disk.write(&mut f, 5, &b), Err(msc::Error::Refused));
    assert_eq!(f.disk, prima);
    assert!(disk.enable_write(&mut f) && disk.writable());
    // Dopo una "unit attention" si riprova, e si scrive solo dove si deve.
    f.attention = true;
    assert_eq!(disk.write(&mut f, 5, &b), Ok(()));
    let mut dopo = prima;
    dopo[5 * 512..7 * 512].fill(0xA5);
    assert_eq!(f.disk, dopo);
    // Oltre la fine o a pezzi di blocco: niente comandi.
    assert_eq!(disk.write(&mut f, 63, &b), Err(msc::Error::Short));
    assert_eq!(disk.write(&mut f, 0, &b[..700]), Err(msc::Error::Short));
    // Una cache che c'è si svuota ogni volta; chi non conosce il comando non se lo sente ripetere.
    assert_eq!((disk.flush(&mut f), disk.flush(&mut f), f.syncs), (Ok(()), Ok(()), 2));
    f.no_cache = true;
    assert_eq!((disk.flush(&mut f), disk.flush(&mut f), f.syncs), (Ok(()), Ok(()), 3));
    // Interruttore spostato mentre è collegata: l'errore chiude la scrittura.
    f.protected = true;
    assert!(matches!(disk.write(&mut f, 0, &b), Err(msc::Error::Failed(Some((7, _, _))))));
    assert!(!disk.writable());
    assert_eq!(disk.write(&mut f, 0, &b), Err(msc::Error::Refused));
    // Protetto dall'inizio.
    let mut disk = msc::open(&mut f, 0, 0x81, 0x02).unwrap();
    assert!(!disk.enable_write(&mut f));
    assert_eq!(f.disk, dopo);
}

#[test]
fn stallo_nella_fase_dati_si_riprende() {
    let mut f = Fake::new(device(0, 0x200, 1, 1), msc_config());
    let mut disk = msc::open(&mut f, 0, 0x81, 0x02).unwrap();
    f.stall_data_once = true;
    let mut s = [0u8; 512];
    assert_eq!(disk.read(&mut f, 0, &mut s), Err(msc::Error::Failed(None)));
    // Dopo lo stallo il dispositivo risponde ancora.
    assert_eq!(disk.read(&mut f, 0, &mut s), Ok(512));
}

#[test]
fn cdc_acm_dietro_la_stessa_interfaccia_della_uart() {
    let mut f = Fake::new(device(0xEF, 0x200, 0x2341, 0x43), acm_config());
    let found = discover(&mut f).unwrap();
    let cfg = found.config().unwrap();
    let plan = compose(&found.dev, &cfg, ALL);
    assert_eq!(plan.units().count(), 1); // l'interfaccia dati è parte della funzione
    let u = *plan.units().next().unwrap();
    assert_eq!((u.function, u.status, u.count), (Function::Serial, Status::Ready, 2));
    let acm = cdc::Acm::from_unit(&u).unwrap();
    assert_eq!((acm.ep_in, acm.ep_out, acm.ep_notify), (0x81, 0x02, Some(0x83)));
    let mut port = cdc::AcmPort { acm, pipes: &mut f };
    port.open(Line::DEFAULT).unwrap();
    let s: &mut dyn Serial = &mut port;
    haiku_serial::write_all(s, b"ciao", 3).unwrap();
    assert_eq!(s.name(), "cdc-acm");
    assert_eq!(f.line, Some(Line::DEFAULT.to_cdc()));
    assert_eq!((f.lines, f.sent.as_slice()), (3, &b"ciao"[..]));
    // Senza descrittore union il piano non si completa (fail closed).
    let mut c = acm_config();
    let at = c.windows(3).position(|w| w == [5, 0x24, 6]).unwrap();
    c[at + 2] = 0x07; // diventa un altro descrittore funzionale
    let cfg = desc::parse_config(&c).unwrap();
    let u = *compose(&found.dev, &cfg, ALL).units().next().unwrap();
    assert_eq!(u.status, Status::Missing(Cap::CdcUnion));
}

#[test]
fn vendor_grezzo_audio_riconosciuto_hub_e_uas() {
    let d = desc::Device::default();
    // Vendor (come un FTDI): solo tubi grezzi, nessun significato inventato.
    let c = desc::parse_config(&config(1, &[&iface(0, 0, 2, 0xFF, 0xFF, 0xFF), &ep(0x81, 2, 64, 0), &ep(0x02, 2, 64, 0)])).unwrap();
    let u = *compose(&d, &c, ALL).units().next().unwrap();
    assert_eq!((u.function, u.status, u.class_atom()), (Function::Vendor, Status::Ready, Some(AtomId::Raw)));
    assert_eq!(u.n, 4);
    // Audio: controllo + streaming con endpoint solo nell'alternativa 1. Riconosciuto, non attivo.
    let c = desc::parse_config(&config(
        2,
        &[&iface(0, 0, 0, 1, 1, 0), &iface(1, 0, 0, 1, 2, 0), &iface(1, 1, 1, 1, 2, 0), &ep(0x01, 0x09, 192, 1)],
    ))
    .unwrap();
    assert_eq!(c.alts(1), 2);
    let p = compose(&d, &c, ALL);
    assert_eq!(p.units().count(), 1);
    let u = *p.units().next().unwrap();
    assert_eq!((u.function, u.status, u.count), (Function::Audio, Status::RecognizedOnly, 2));
    assert_eq!(u.ep(AtomId::IsoOut).map(|e| e.transfer()), Some(Transfer::Isochronous));
    // Anche se la piattaforma non sa fare l'isocrono in uscita: resta riconosciuto.
    let few = [AtomId::Control, AtomId::Raw];
    assert_eq!(compose(&d, &c, &few).units().next().unwrap().status, Status::RecognizedOnly);
    // Hub senza l'atomo hub nella piattaforma: spento.
    let c = desc::parse_config(&config(1, &[&iface(0, 0, 1, 9, 0, 0), &ep(0x81, 3, 1, 12)])).unwrap();
    let no_hub: Vec<AtomId> = ALL.iter().copied().filter(|a| *a != AtomId::Hub).collect();
    assert_eq!(compose(&d, &c, &no_hub).units().next().unwrap().status, Status::NotAvailable(AtomId::Hub));
    // ACM con protocollo vendor 0xFF (RNDIS): non è una seriale.
    let c = desc::parse_config(&config(1, &[&iface(0, 0, 0, 2, 2, 0xFF)])).unwrap();
    assert!(matches!(compose(&d, &c, ALL).units().next().unwrap().status, Status::Unsupported(_)));
    // Mass storage UAS: variante senza atomo.
    let c = desc::parse_config(&config(1, &[&iface(0, 0, 0, 8, 6, 0x62)])).unwrap();
    assert!(matches!(compose(&d, &c, ALL).units().next().unwrap().status, Status::Unsupported(_)));
}

#[test]
fn piu_configurazioni_si_elencano() {
    let mut f = Fake::new(device(0, 0x200, 1, 2), kbd_config());
    f.dev[17] = 2;
    f.cfgs.push(msc_config());
    let found = discover(&mut f).unwrap();
    assert_eq!(found.others().len(), 1);
    assert_eq!(found.others()[0].ifaces, 1);
    assert_eq!(found.refused, 0);
}

#[test]
fn stampante_ptp_adb_e_ripiego_grezzo() {
    let d = desc::Device::default();
    let (i, o) = (ep(0x81, 2, 512, 0), ep(0x02, 2, 512, 0));
    let one = |class, sub, proto, eps: &[&[u8]]| {
        let f = iface(0, 0, eps.len() as u8, class, sub, proto);
        let mut parts: Vec<&[u8]> = vec![&f];
        parts.extend_from_slice(eps);
        desc::parse_config(&config(1, &parts)).unwrap()
    };
    // Come nel kernel di oggi: gli atomi di famiglia non ci sono, il grezzo sì.
    let few = [AtomId::Control, AtomId::BulkIn, AtomId::BulkOut, AtomId::Raw];
    for (class, sub, proto, atom, f, raw) in [
        (0x07, 1, 2, AtomId::Printer, Function::Printer, Function::Other(7)),
        (0x07, 1, 4, AtomId::IppUsb, Function::Printer, Function::Other(7)),
        (0x06, 1, 1, AtomId::Ptp, Function::Images, Function::Other(6)),
        (0xFF, 0x42, 1, AtomId::Adb, Function::Adb, Function::Vendor),
    ] {
        let c = one(class, sub, proto, &[&i, &o]);
        let u = *compose(&d, &c, ALL).units().next().unwrap();
        assert_eq!((u.function, u.status, u.class_atom()), (f, Status::Ready, Some(atom)));
        assert_eq!((u.ep(AtomId::BulkIn).unwrap().addr, u.ep(AtomId::BulkOut).unwrap().addr), (0x81, 0x02));
        let u = *compose(&d, &c, &few).units().next().unwrap();
        assert_eq!((u.function, u.status, u.class_atom()), (raw, Status::Ready, Some(AtomId::Raw)));
        // Senza bulk OUT nessuna famiglia è completa: resta il grezzo.
        let c = one(class, sub, proto, &[&i]);
        assert_eq!(compose(&d, &c, ALL).units().next().unwrap().class_atom(), Some(AtomId::Raw));
    }
    // Stampante unidirezionale: il solo bulk OUT basta. IPP-over-USB invece vuole la risposta.
    assert_eq!(compose(&d, &one(7, 1, 1, &[&o]), ALL).units().next().unwrap().class_atom(), Some(AtomId::Printer));
    assert_eq!(compose(&d, &one(7, 1, 4, &[&o]), ALL).units().next().unwrap().class_atom(), Some(AtomId::Raw));
    // Stessa classe vendor, altra terna (es. fastboot, protocollo 3): non è ADB.
    assert_eq!(compose(&d, &one(0xFF, 0x42, 3, &[&i, &o]), ALL).units().next().unwrap().function, Function::Vendor);
}

const HUGE: u64 = 1 << 33;

/// Interfaccia di un disco vero: Bulk-Only nell'impostazione 0, UAS nella 1.
fn uas_config() -> Vec<u8> {
    let tubo = |a: u8, id: u8| [&ep(a, 2, 1024, 0)[..], &[6, 0x30, 15, 5, 0, 0], &[4, 0x24, id, 0]].concat();
    let (cmd, st, i, o) = (tubo(0x04, 1), tubo(0x83, 2), tubo(0x81, 3), tubo(0x02, 4));
    config(1, &[&iface(0, 0, 2, 8, 6, 0x50), &ep(0x81, 2, 1024, 0), &ep(0x02, 2, 1024, 0), &iface(0, 1, 4, 8, 6, 0x62), &cmd, &st, &i, &o])
}

#[test]
fn uas_si_sceglie_da_solo_e_ripiega() {
    let c = desc::parse_config(&uas_config()).unwrap();
    let t = uas::Tubes::find(&c, 0).unwrap();
    assert_eq!((t.alt, t.cmd.addr, t.status.addr, t.data_in.addr, t.data_out.addr), (1, 0x04, 0x83, 0x81, 0x02));
    assert_eq!(t.streams(), 32);
    let (d, _) = desc::parse_device(&device(0, 0x300, 1, 1)).unwrap();
    let con = *compose(&d, &c, ALL).ready().next().unwrap();
    assert!(con.has(AtomId::Uas) && con.has(AtomId::Scsi) && !con.has(AtomId::MscBot));
    let senza: Vec<AtomId> = ALL.iter().copied().filter(|a| *a != AtomId::Uas).collect();
    let bot = *compose(&d, &c, &senza).ready().next().unwrap();
    assert!(bot.has(AtomId::MscBot) && bot.ep(AtomId::BulkIn).unwrap().addr == 0x81);
    // Un tubo di troppo o al verso sbagliato: niente UAS.
    let mut storto = uas_config();
    let k = storto.windows(4).position(|w| w == [4, 0x24, 2, 0]).unwrap();
    storto[k + 2] = 1;
    assert!(uas::Tubes::find(&desc::parse_config(&storto).unwrap(), 0).is_none());
}

#[test]
fn uas_a_gruppi_e_i_falliti_si_rifanno() {
    let mut f = Fake::new(device(0, 0x300, 1, 1), uas_config());
    f.depth = 4;
    let mut disk = msc::open_uas(&mut f).unwrap();
    disk.info.removable = false;
    assert_eq!((disk.blocks, disk.link.command(&mut f, &[msc::WRITE_10, 0, 0, 0, 0, 0, 0, 0, 1, 0], msc::Data::None)), (64, Err(msc::Error::Refused)));
    // 11 blocchi a pezzi da 2: gruppi da 4 e 2 (l'ultimo pezzo è di uno).
    f.groups.clear();
    let mut b = vec![0u8; 11 * 512];
    disk.transfer(&mut f, 3, msc::Data::In(&mut b), 1024).unwrap();
    assert_eq!((b, &f.groups[..]), (f.disk[3 * 512..14 * 512].to_vec(), &[4, 2][..]));
    // Senza permesso non si scrive nemmeno a gruppi.
    let dati: Vec<u8> = (0..4096).map(|i| (i / 7) as u8).collect();
    let prima = f.disk.clone();
    assert_eq!(disk.transfer(&mut f, 8, msc::Data::Out(&dati), 1024), Err(msc::Error::Refused));
    assert_eq!(f.disk, prima);
    assert!(disk.enable_write(&mut f));
    // Una "unit attention" colpisce il primo del gruppo: si rifà solo quello.
    (f.attention, f.groups) = (true, Vec::new());
    disk.transfer(&mut f, 8, msc::Data::Out(&dati), 1024).unwrap();
    assert_eq!(f.disk[8 * 512..16 * 512], dati[..]);
    assert_eq!(f.groups, [4, 1]);
    // Oltre la fine: errore, e niente oltre.
    assert_eq!(disk.transfer(&mut f, 60, msc::Data::Out(&dati), 1024), Err(msc::Error::Short));
}

#[test]
fn oltre_due_terabyte_si_usano_sedici_byte() {
    for depth in [0, 4] {
        let mut f = Fake::new(device(0, 0x300, 1, 1), uas_config());
        (f.huge, f.depth) = (true, depth);
        let mut disk = if depth == 0 { msc::open(&mut f, 0, 0x81, 0x02) } else { msc::open_uas(&mut f) }.unwrap();
        assert_eq!((disk.blocks, disk.block_size), (HUGE, 512));
        assert!(disk.enable_write(&mut f));
        let mut b = [0u8; 1024];
        disk.read(&mut f, (1 << 32) + 5, &mut b).unwrap();
        assert_eq!(b, f.disk[5 * 512..7 * 512]);
        disk.write(&mut f, HUGE - 2, &[7; 1024]).unwrap();
        assert_eq!(f.disk[62 * 512..], [7; 1024]);
        assert_eq!(disk.write(&mut f, HUGE - 1, &[7; 1024]), Err(msc::Error::Short));
    }
    // A cavallo del confine basta ancora il comando corto, poi serve il lungo.
    assert_eq!(msc::Rw::new(false, (1 << 32) - 1, 1).cb().len(), 10);
    assert_eq!(msc::Rw::new(false, (1 << 32) - 1, 2).cb().len(), 16);
}

#[test]
fn scheda_cambiata_niente_scritture_su_quella_nuova() {
    for depth in [0, 4] {
        let mut f = Fake::new(device(0, 0x200, 1, 1), msc_config());
        f.depth = depth;
        let mut disk = if depth > 0 { msc::open_uas(&mut f).unwrap() } else { msc::open(&mut f, 0, 0x81, 0x02).unwrap() };
        assert!(disk.enable_write(&mut f));
        assert_eq!(disk.check(&mut f), Ok(true));
        let prima = f.disk.clone();
        // Cambiata tra un comando e l'altro: il primo comando lo scopre, e nessuno scrive più.
        (f.attention, f.asc) = (true, 0x28);
        let b = [0xA5u8; 4096];
        assert_eq!(disk.transfer(&mut f, 8, msc::Data::Out(&b), 1024), Err(msc::Error::Changed), "{depth}");
        assert_eq!(disk.write(&mut f, 0, &b), Err(msc::Error::Changed));
        assert_eq!(disk.read(&mut f, 0, &mut [0; 512]), Err(msc::Error::Changed));
        assert_eq!((disk.flush(&mut f), disk.check(&mut f), disk.enable_write(&mut f)), (Err(msc::Error::Changed), Ok(false), false));
        assert_eq!(f.disk, prima);
        // Chiesto ogni tanto, si scopre senza scrivere niente; un disco fisso è solo ripartito.
        let mut disk = if depth > 0 { msc::open_uas(&mut f).unwrap() } else { msc::open(&mut f, 0, 0x81, 0x02).unwrap() };
        f.attention = true;
        assert_eq!(disk.check(&mut f), Ok(false));
        (disk.gone, disk.info.removable, f.attention) = (false, false, true);
        assert_eq!(disk.check(&mut f), Ok(true));
    }
}
