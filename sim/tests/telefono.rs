//! Telefono nel simulatore: SIM (APDU, file, PIN, ICCID/IMSI) e radio (attach, registrazione).
//! Tutto sull'host, senza hardware. Regole: docs/telefono-radio-sim.md.

use haiku_alloc_sim::radio::{Event, FakeBaseband, Radio, Reg, RadioError, State, RADIO_MANIFEST};
use haiku_alloc_sim::simcard::{
    decode_iccid, decode_imsi, encode, parse, ApduError, Command, SimError, Transport, Uicc, EF_ICCID, EF_IMSI,
    FID_DF_GSM, FID_MF, INS_READ_BINARY, INS_SELECT, INS_UNBLOCK, INS_VERIFY, SIM_MANIFEST,
};
use haiku_mk::{ordered, plan, Arch, Kind, Microkernel, Status, Target};

fn txt(d: &[u8]) -> String {
    d.iter().map(|x| (b'0' + x) as char).collect()
}

/// Carta finta: file trasparenti, PIN con tre tentativi, registro degli APDU ricevuti.
struct Card {
    files: Vec<(u16, Vec<u8>)>,
    sel: Option<u16>,
    pin: Vec<u8>,
    tries: u8,
    puk: Vec<u8>,
    puk_tries: u8,
    log: Vec<Vec<u8>>,
}

impl Card {
    fn new(files: Vec<(u16, Vec<u8>)>, pin: &[u8]) -> Self {
        Card { files, sel: None, pin: pin.to_vec(), tries: 3, puk: vec![0x12, 0x34, 0x56, 0x78, 0xFF, 0xFF, 0xFF, 0xFF], puk_tries: 10, log: Vec::new() }
    }
}

impl Transport for Card {
    fn transmit(&mut self, a: &[u8], resp: &mut [u8]) -> Result<usize, SimError> {
        self.log.push(a.to_vec());
        let (ins, p1, p2) = (a[1], a[2], a[3]);
        let (data, le): (&[u8], Option<u8>) = match a.len() {
            4 => (&[], None),
            5 => (&[], Some(a[4])),
            n => {
                let lc = a[4] as usize;
                (&a[5..5 + lc], if n == 6 + lc { Some(a[5 + lc]) } else { None })
            }
        };
        let want = le.map(|x| if x == 0 { 256 } else { x as usize });
        let (sw, body): (u16, Vec<u8>) = match ins {
            INS_SELECT => {
                let fid = u16::from_be_bytes([data[0], data[1]]);
                if fid == FID_MF || fid == FID_DF_GSM || self.files.iter().any(|(f, _)| *f == fid) {
                    self.sel = Some(fid);
                    (0x9000, vec![])
                } else {
                    (0x6A82, vec![])
                }
            }
            INS_READ_BINARY => {
                let off = (usize::from(p1) << 8) | usize::from(p2);
                match self.sel.and_then(|f| self.files.iter().find(|(x, _)| *x == f)) {
                    None => (0x6986, vec![]),
                    Some((_, c)) if off >= c.len() => (0x6B00, vec![]),
                    Some((_, c)) => {
                        let rem = c.len() - off;
                        let w = want.unwrap_or(256);
                        if w > rem {
                            (0x6C00 | rem as u16, vec![])
                        } else {
                            (0x9000, c[off..off + w].to_vec())
                        }
                    }
                }
            }
            INS_VERIFY => {
                if self.tries == 0 {
                    (0x6983, vec![])
                } else if data == self.pin.as_slice() {
                    self.tries = 3;
                    (0x9000, vec![])
                } else {
                    self.tries -= 1;
                    (0x63C0 | u16::from(self.tries), vec![])
                }
            }
            INS_UNBLOCK => {
                if self.puk_tries == 0 {
                    (0x6983, vec![])
                } else if data[..8] == self.puk[..] {
                    self.tries = 3;
                    self.puk_tries = 10;
                    self.pin = data[8..].to_vec();
                    (0x9000, vec![])
                } else {
                    self.puk_tries -= 1;
                    (0x63C0 | u16::from(self.puk_tries), vec![])
                }
            }
            _ => (0x6D00, vec![]),
        };
        resp[..body.len()].copy_from_slice(&body);
        resp[body.len()..body.len() + 2].copy_from_slice(&sw.to_be_bytes());
        Ok(body.len() + 2)
    }
}

const ICCID: [u8; 10] = [0x98, 0x93, 0x10, 0x32, 0x54, 0x76, 0x98, 0x10, 0x32, 0xF4];
const IMSI_ODD: [u8; 9] = [0x08, 0x29, 0x22, 0x10, 0x10, 0x32, 0x54, 0x76, 0x98];

// ---- APDU ----

#[test]
fn apdu_codifica_i_quattro_casi() {
    let mut b = [0u8; 300];
    let c1 = Command { cla: 0, ins: 0xA4, p1: 0, p2: 4, data: &[], le: None };
    let n = encode(&c1, &mut b).unwrap();
    assert_eq!(&b[..n], &[0x00, 0xA4, 0x00, 0x04]);
    let c2 = Command { cla: 0, ins: 0xB0, p1: 0, p2: 0, data: &[], le: Some(16) };
    let n = encode(&c2, &mut b).unwrap();
    assert_eq!(&b[..n], &[0x00, 0xB0, 0x00, 0x00, 0x10]);
    let c3 = Command { cla: 0, ins: 0xA4, p1: 0, p2: 4, data: &[1, 2, 3], le: None };
    let n = encode(&c3, &mut b).unwrap();
    assert_eq!(&b[..n], &[0x00, 0xA4, 0x00, 0x04, 3, 1, 2, 3]);
    let c4 = Command { cla: 0, ins: 0xA4, p1: 0, p2: 4, data: &[1, 2, 3], le: Some(256) };
    let n = encode(&c4, &mut b).unwrap();
    assert_eq!(&b[..n], &[0x00, 0xA4, 0x00, 0x04, 3, 1, 2, 3, 0x00]);
}

#[test]
fn apdu_limiti_e_errori() {
    let mut b = [0u8; 300];
    let big = [0u8; 256];
    let c = Command { cla: 0, ins: 0, p1: 0, p2: 0, data: &big, le: None };
    assert_eq!(encode(&c, &mut b), Err(ApduError::Lc));
    let c = Command { cla: 0, ins: 0, p1: 0, p2: 0, data: &[], le: Some(0) };
    assert_eq!(encode(&c, &mut b), Err(ApduError::Le));
    let c = Command { cla: 0, ins: 0, p1: 0, p2: 0, data: &[], le: Some(257) };
    assert_eq!(encode(&c, &mut b), Err(ApduError::Le));
    let c = Command { cla: 0, ins: 0, p1: 0, p2: 0, data: &[1, 2], le: None };
    assert_eq!(encode(&c, &mut [0u8; 3]), Err(ApduError::Buffer));
}

#[test]
fn apdu_risposta_separa_dati_e_sw() {
    let r = parse(&[0xAA, 0xBB, 0x90, 0x00]).unwrap();
    assert_eq!(r.data, &[0xAA, 0xBB]);
    assert_eq!(r.sw, 0x9000);
    assert_eq!(parse(&[0x90]), Err(ApduError::Short));
}

// ---- ICCID e IMSI ----

#[test]
fn iccid_nibble_invertiti_con_filler() {
    let d = decode_iccid(&ICCID).unwrap();
    assert_eq!(txt(d.digits()), "8939012345678901234");
    assert_eq!(decode_iccid(&ICCID[..9]), Err(SimError::BadData));
}

#[test]
fn imsi_dispari_e_pari() {
    let d = decode_imsi(&IMSI_ODD).unwrap();
    assert_eq!(txt(d.digits()), "222010123456789");
    let pari = [0x08, 0x21, 0x22, 0x10, 0x10, 0x32, 0x54, 0x76, 0xF8];
    assert_eq!(txt(decode_imsi(&pari).unwrap().digits()), "22201012345678");
    let tipo_sbagliato = [0x08, 0x22, 0x22, 0x10, 0x10, 0x32, 0x54, 0x76, 0x98];
    assert_eq!(decode_imsi(&tipo_sbagliato), Err(SimError::BadData));
}

// ---- Lettura file e PIN ----

#[test]
fn lettura_iccid_con_apdu_attesi() {
    let mut uicc = Uicc::new(Card::new(vec![(EF_ICCID, ICCID.to_vec())], b""));
    let mut out = [0u8; 10];
    let n = uicc.read_file(&[FID_MF, EF_ICCID], &mut out).unwrap();
    assert_eq!(n, 10);
    assert_eq!(out, ICCID);
    let card = uicc.into_transport();
    assert_eq!(card.log[0], vec![0x00, 0xA4, 0x00, 0x04, 0x02, 0x3F, 0x00]);
    assert_eq!(card.log[1], vec![0x00, 0xA4, 0x00, 0x04, 0x02, 0x2F, 0xE2]);
    assert_eq!(card.log[2], vec![0x00, 0xB0, 0x00, 0x00, 0x0A]);
}

#[test]
fn lettura_oltre_fine_file_si_ferma() {
    // Il file è di 200 byte, il buffer di 300: la carta risponde 6Cxx e poi 6B00.
    let file = vec![7u8; 200];
    let mut uicc = Uicc::new(Card::new(vec![(EF_IMSI, file)], b""));
    let mut out = [0u8; 300];
    assert_eq!(uicc.read_file(&[FID_DF_GSM, EF_IMSI], &mut out), Ok(200));
    assert!(out[..200].iter().all(|&b| b == 7));
}

#[test]
fn lettura_imsi_sotto_df_gsm() {
    let mut uicc = Uicc::new(Card::new(vec![(EF_IMSI, IMSI_ODD.to_vec())], b""));
    let mut out = [0u8; 9];
    assert_eq!(uicc.read_file(&[FID_DF_GSM, EF_IMSI], &mut out), Ok(9));
    assert_eq!(txt(decode_imsi(&out).unwrap().digits()), "222010123456789");
}

#[test]
fn file_inesistente_da_errore_di_stato() {
    let mut uicc = Uicc::new(Card::new(vec![], b""));
    let mut out = [0u8; 4];
    assert_eq!(uicc.read_file(&[0x1234], &mut out), Err(SimError::Status(0x6A82)));
}

#[test]
fn pin_codificato_e_tentativi() {
    let mut uicc = Uicc::new(Card::new(vec![], &[0x12, 0x34, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]));
    assert_eq!(uicc.verify_pin(&[1, 2]), Err(SimError::BadPin));
    assert_eq!(uicc.verify_pin(&[9, 9, 9, 9]), Err(SimError::PinWrong(2)));
    assert_eq!(uicc.verify_pin(&[1, 2, 3, 4]), Ok(()));
    let card = uicc.into_transport();
    // Il PIN corretto arriva come nibble BCD con riempimento F.
    assert_eq!(&card.log.last().unwrap()[5..13], &[0x12, 0x34, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]);
}

#[test]
fn pin_bloccato_dopo_tre_errori() {
    let mut uicc = Uicc::new(Card::new(vec![], &[0x12, 0x34, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]));
    assert_eq!(uicc.verify_pin(&[0, 0, 0, 0]), Err(SimError::PinWrong(2)));
    assert_eq!(uicc.verify_pin(&[0, 0, 0, 0]), Err(SimError::PinWrong(1)));
    assert_eq!(uicc.verify_pin(&[0, 0, 0, 0]), Err(SimError::PinWrong(0)));
    assert_eq!(uicc.verify_pin(&[1, 2, 3, 4]), Err(SimError::PinBlocked));
}

#[test]
fn pin_sbloccato_con_puk() {
    let mut uicc = Uicc::new(Card::new(vec![], &[0x12, 0x34, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]));
    for _ in 0..3 {
        let _ = uicc.verify_pin(&[0, 0, 0, 0]);
    }
    assert_eq!(uicc.verify_pin(&[1, 2, 3, 4]), Err(SimError::PinBlocked));
    assert_eq!(uicc.unblock_pin(&[9, 9, 9, 9, 9, 9, 9, 9], &[5, 6, 7, 8]), Err(SimError::PukWrong(9)));
    assert_eq!(uicc.unblock_pin(&[1, 2, 3, 4, 5, 6, 7, 8], &[5, 6, 7, 8]), Ok(()));
    // Dopo lo sblocco il nuovo PIN è quello valido, e il contatore torna a tre.
    assert_eq!(uicc.verify_pin(&[1, 2, 3, 4]), Err(SimError::PinWrong(2)));
    assert_eq!(uicc.verify_pin(&[5, 6, 7, 8]), Ok(()));
}

#[test]
fn puk_bloccato_dopo_dieci_errori() {
    let mut uicc = Uicc::new(Card::new(vec![], &[0x12, 0x34, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]));
    for k in (0..10).rev() {
        assert_eq!(uicc.unblock_pin(&[0; 8], &[5, 6, 7, 8]), Err(SimError::PukWrong(k)));
    }
    assert_eq!(uicc.unblock_pin(&[1, 2, 3, 4, 5, 6, 7, 8], &[5, 6, 7, 8]), Err(SimError::PukBlocked));
}

#[test]
fn unblock_rifiuta_input_malformati() {
    let mut uicc = Uicc::new(Card::new(vec![], &[0x12, 0x34, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]));
    assert_eq!(uicc.unblock_pin(&[1, 2, 3], &[5, 6, 7, 8]), Err(SimError::BadPin));
    assert_eq!(uicc.unblock_pin(&[1; 8], &[5, 6]), Err(SimError::BadPin));
    assert_eq!(uicc.unblock_pin(&[1, 2, 3, 4, 5, 6, 7, 10], &[5, 6, 7, 8]), Err(SimError::BadPin));
}

// ---- Radio ----

fn radio_acceso() -> Radio<FakeBaseband> {
    let mut r = Radio::new(FakeBaseband::new());
    r.power(true).unwrap();
    r.backend_mut().push(Event::PowerOn).unwrap();
    assert_eq!(r.pump(), (1, 0));
    r
}

#[test]
fn radio_attach_fino_alla_registrazione() {
    let mut r = radio_acceso();
    assert_eq!(r.state(), State::Searching);
    r.backend_mut().push(Event::Found).unwrap();
    r.backend_mut().push(Event::Attached(Reg::Home)).unwrap();
    assert_eq!(r.pump(), (2, 0));
    assert_eq!(r.state(), State::Registered(Reg::Home));
}

#[test]
fn radio_senza_sim_non_cerca_rete() {
    let mut r = radio_acceso();
    r.backend_mut().push(Event::SimMissing).unwrap();
    r.pump();
    assert_eq!(r.state(), State::NoSim);
    assert_eq!(r.apply(Event::Found), Err(RadioError::Transition));
    assert_eq!(r.state(), State::NoSim);
    r.apply(Event::SimReady).unwrap();
    assert_eq!(r.state(), State::Searching);
}

#[test]
fn radio_evento_non_valido_non_cambia_stato() {
    let mut r = Radio::new(FakeBaseband::new());
    assert_eq!(r.apply(Event::Attached(Reg::Home)), Err(RadioError::Transition));
    assert_eq!(r.state(), State::Off);
    r.backend_mut().push(Event::Lost).unwrap();
    assert_eq!(r.pump(), (0, 1));
    assert_eq!(r.state(), State::Off);
}

#[test]
fn radio_rifiuto_esce_solo_con_spegnimento() {
    let mut r = radio_acceso();
    r.apply(Event::Found).unwrap();
    assert_eq!(r.apply(Event::Rejected(13)), Ok(State::Denied(13)));
    assert_eq!(r.apply(Event::Found), Err(RadioError::Transition));
    assert_eq!(r.apply(Event::PowerOff), Ok(State::Off));
}

#[test]
fn radio_perdita_rete_torna_a_cercare() {
    let mut r = radio_acceso();
    r.apply(Event::Found).unwrap();
    r.apply(Event::Attached(Reg::Roaming)).unwrap();
    assert_eq!(r.apply(Event::Lost), Ok(State::Searching));
}

#[test]
fn radio_stop_spegne_e_blocca_gli_eventi() {
    let mut r = radio_acceso();
    assert_eq!(r.status(), Status::Ready);
    r.stop().unwrap();
    assert!(!r.backend_mut().powered());
    assert_eq!(r.state(), State::Off);
    assert_eq!(r.status(), Status::Stopped);
    assert_eq!(r.apply(Event::PowerOn), Err(RadioError::Stopped));
    assert_eq!(r.apply(Event::PowerOff), Ok(State::Off));
}

#[test]
fn radio_richiede_la_sim_nel_piano() {
    let ms = [RADIO_MANIFEST, SIM_MANIFEST];
    let t = Target { arch: Some(Arch::Arm64), ram_free: 1 << 20 };
    let p = plan(t, &ms).unwrap();
    let ordine: Vec<&str> = ordered(&p, &ms).map(|m| m.name).collect();
    assert_eq!(ordine, ["sim-uicc-generic", "radio-baseband-filtrato"]);
    assert_eq!(RADIO_MANIFEST.kind, Kind::Radio);
    // Su x86-64 nessuno dei due è dichiarato: non vengono attivati.
    let x = Target { arch: Some(Arch::X86_64), ram_free: 1 << 20 };
    assert_eq!(ordered(&plan(x, &ms).unwrap(), &ms).count(), 0);
}
