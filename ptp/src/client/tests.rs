use super::*;
use crate::{CONTAINER_COMMAND, FMT_ASSOCIATION, FMT_EXIF_JPEG, OP_OPEN_SESSION, RC_GENERAL_ERROR, RC_OK};
use haiku_usb::setup::Setup;
use std::collections::VecDeque;

const MPS: usize = 64;

/// Fotocamera finta: una memoria, DCIM con dentro tre foto. Conosce il confine dei pacchetti USB.
struct Cam {
    /// Trasferimenti in attesa: ognuno finisce con un pacchetto corto o vuoto.
    wire: VecDeque<Vec<u8>>,
    /// Intestazione dei dati in un trasferimento a parte, come alcune fotocamere.
    split: bool,
    /// Pacchetto vuoto dopo dati multipli esatti di `MPS`.
    zlp: bool,
    stall: bool,
    open: bool,
    ops: Vec<u16>,
    halts: usize,
}

fn photo(h: u32) -> Vec<u8> {
    // 10: multiplo esatto con l'intestazione (12 + 116 = 128). 11: qualche pacchetto. 12: grande.
    let n = match h { 10 => 116, 11 => 200, _ => 5000 };
    (0..n).map(|i| (i as u32 * 7 + h) as u8).collect()
}

fn string(v: &mut Vec<u8>, s: &str) {
    v.push(s.len() as u8 + 1);
    v.extend(s.encode_utf16().chain([0]).flat_map(|c| c.to_le_bytes()));
}

fn u32s(a: &[u32]) -> Vec<u8> {
    [a.len() as u32].iter().chain(a).flat_map(|x| x.to_le_bytes()).collect()
}

impl Cam {
    fn new() -> Cam {
        Cam { wire: VecDeque::new(), split: false, zlp: true, stall: false, open: false, ops: vec![], halts: 0 }
    }
    fn container(kind: u16, code: u16, tx: u32, body: &[u8]) -> Vec<u8> {
        let mut v = ((HEADER_LEN + body.len()) as u32).to_le_bytes().to_vec();
        v.extend(kind.to_le_bytes());
        v.extend(code.to_le_bytes());
        v.extend(tx.to_le_bytes());
        v.extend(body);
        v
    }
    fn answer(&mut self, op: u16, tx: u32, a: &[u32]) {
        self.ops.push(op);
        let mut code = RC_OK;
        let data = match op {
            OP_OPEN_SESSION => {
                if core::mem::replace(&mut self.open, true) {
                    code = RC_SESSION_ALREADY_OPEN;
                }
                None
            }
            OP_CLOSE_SESSION => None,
            OP_GET_STORAGE_IDS => Some(u32s(&[0x10001])),
            OP_GET_OBJECT_HANDLES if a[2] == ALL => Some(u32s(&[5])),
            // 20 id: 84 byte, quindi un id a cavallo di due pacchetti.
            OP_GET_OBJECT_HANDLES => Some(u32s(&(100..117).chain([10, 11, 12]).collect::<Vec<_>>())),
            OP_GET_OBJECT_INFO => {
                let folder = a[0] == 5;
                let mut v = 0x10001u32.to_le_bytes().to_vec();
                v.extend(if folder { FMT_ASSOCIATION } else { FMT_EXIF_JPEG }.to_le_bytes());
                v.extend([0; 2]);
                v.extend(if folder { 0 } else { photo(a[0]).len() as u32 }.to_le_bytes());
                v.extend([0; 40]);
                string(&mut v, &if folder { "DCIM".into() } else { format!("IMG_{:04}.JPG", a[0]) });
                string(&mut v, "20261201T101500");
                v.extend([0, 0]);
                Some(v)
            }
            OP_GET_OBJECT if (10..=12).contains(&a[0]) => Some(photo(a[0])),
            _ => {
                code = RC_GENERAL_ERROR;
                None
            }
        };
        if let Some(d) = data {
            let c = Cam::container(CONTAINER_DATA, op, tx, &d);
            if self.split {
                self.wire.push_back(c[..HEADER_LEN].to_vec());
                self.wire.push_back(c[HEADER_LEN..].to_vec());
            } else {
                self.wire.push_back(c);
            }
            let last = self.wire.back().unwrap().len();
            if self.zlp && last % MPS == 0 {
                self.wire.push_back(vec![]);
            }
        }
        self.wire.push_back(Cam::container(CONTAINER_RESPONSE, code, tx, &[]));
    }
}

impl Pipes for Cam {
    fn control(&mut self, s: Setup, _: &mut [u8]) -> Result<usize, XferError> {
        assert_eq!(s.request, setup::CLEAR_FEATURE);
        self.halts += 1;
        Ok(0)
    }
    fn bulk_out(&mut self, ep: u8, d: &[u8]) -> Result<usize, XferError> {
        assert_eq!(ep, 0x02);
        let c = Container::parse(d).unwrap();
        assert_eq!((c.kind, c.length as usize), (CONTAINER_COMMAND, d.len()));
        assert!(self.wire.is_empty(), "risposta di prima non letta");
        let a: Vec<u32> = d[HEADER_LEN..].chunks(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect();
        self.answer(c.code, c.transaction, &a);
        Ok(d.len())
    }
    fn bulk_in(&mut self, ep: u8, d: &mut [u8]) -> Result<usize, XferError> {
        assert_eq!((ep, d.len() % MPS), (0x81, 0), "letture a pacchetti interi");
        if self.stall {
            return Err(XferError::Stall);
        }
        let Some(mut t) = self.wire.pop_front() else { return Err(XferError::Timeout) };
        let n = t.len().min(d.len());
        d[..n].copy_from_slice(&t[..n]);
        if n < t.len() {
            self.wire.push_front(t.split_off(n));
        }
        Ok(n)
    }
    fn reset_endpoint(&mut self, _: u8) -> Result<(), XferError> {
        Ok(())
    }
}

fn read(c: &mut Client, cam: &mut Cam, h: u32, w: &mut [u8]) -> Result<Vec<u8>, Error> {
    let mut v = vec![];
    c.read_object(cam, h, w, &mut |b| {
        v.extend_from_slice(b);
        true
    })?;
    Ok(v)
}

#[test]
fn giro_completo_con_ogni_forma_di_dati() {
    for (split, zlp, work) in [(false, true, 1024), (false, false, 1024), (true, true, 1024), (true, false, 256), (false, true, MPS), (false, true, 1000)] {
        let mut cam = Cam { split, zlp, ..Cam::new() };
        let mut w = vec![0u8; work];
        let mut c = Client::new(0x81, 0x02, MPS as u16);
        c.open(&mut cam, &mut w).unwrap();
        let mut ids = [0u32; 32];
        assert_eq!(c.storages(&mut cam, &mut w, &mut ids).unwrap(), 1);
        let st = ids[0];
        assert_eq!(c.root(&mut cam, st, &mut w, &mut ids).unwrap(), (1, 1));
        let mut b = [0u8; 512];
        let i = c.object_info(&mut cam, ids[0], &mut w, &mut b).unwrap();
        assert!(i.is_folder() && i.filename.eq_ascii("DCIM"));
        assert_eq!(c.handles(&mut cam, st, 5, &mut w, &mut ids).unwrap(), (20, 20));
        assert_eq!(ids[16..20], [116, 10, 11, 12]);
        for h in 10..=12 {
            assert_eq!(c.object_info(&mut cam, h, &mut w, &mut b).unwrap().size as usize, photo(h).len());
            assert_eq!(read(&mut c, &mut cam, h, &mut w).unwrap(), photo(h), "oggetto {h} split {split} zlp {zlp}");
        }
        c.close(&mut cam, &mut w).unwrap();
        // Solo letture (e apertura e chiusura della sessione).
        assert!(cam.ops.iter().all(|&o| (OP_GET_DEVICE_INFO..=OP_GET_OBJECT).contains(&o)));
    }
}

#[test]
fn elenco_troppo_lungo_tiene_gli_ultimi() {
    let (mut cam, mut w) = (Cam::new(), [0u8; 256]);
    let mut c = Client::new(0x81, 0x02, MPS as u16);
    c.open(&mut cam, &mut w).unwrap();
    let mut ids = [0u32; 6];
    assert_eq!(c.handles(&mut cam, 1, 5, &mut w, &mut ids).unwrap(), (6, 20));
    assert_eq!(ids, [114, 115, 116, 10, 11, 12]);
}

#[test]
fn rifiuti_puliti_lasciano_il_client_usabile() {
    let (mut cam, mut w) = (Cam::new(), [0u8; 256]);
    cam.open = true; // sessione rimasta aperta da prima
    let mut c = Client::new(0x81, 0x02, MPS as u16);
    c.open(&mut cam, &mut w).unwrap();
    assert_eq!(read(&mut c, &mut cam, 99, &mut w), Err(Error::Ptp(PtpError::Response(RC_GENERAL_ERROR))));
    // Oggetto che il chiamante non vuole più a metà: letto fino in fondo, poi si continua.
    let mut n = 0;
    let r = c.read_object(&mut cam, 12, &mut w, &mut |b| {
        n += b.len();
        n < 1000
    });
    assert_eq!(r, Err(Error::TooBig));
    let mut small = [0u8; 8];
    assert_eq!(c.object_info(&mut cam, 10, &mut w, &mut small), Err(Error::TooBig));
    assert_eq!(read(&mut c, &mut cam, 11, &mut w).unwrap(), photo(11));
    assert!(!c.is_broken());
}

#[test]
fn dopo_un_guasto_non_si_riprova() {
    let (mut cam, mut w) = (Cam::new(), [0u8; 256]);
    let mut c = Client::new(0x81, 0x02, MPS as u16);
    c.open(&mut cam, &mut w).unwrap();
    cam.stall = true;
    assert_eq!(read(&mut c, &mut cam, 10, &mut w), Err(Error::Xfer(XferError::Stall)));
    assert_eq!(cam.halts, 2);
    cam.stall = false;
    let n = cam.ops.len();
    assert_eq!(read(&mut c, &mut cam, 10, &mut w), Err(Error::Broken));
    assert_eq!(cam.ops.len(), n);
    // Dati che appartengono a un'altra transazione.
    let mut cam = Cam::new();
    let mut c = Client::new(0x81, 0x02, MPS as u16);
    c.open(&mut cam, &mut w).unwrap();
    struct Old(Cam);
    impl Pipes for Old {
        fn control(&mut self, s: Setup, d: &mut [u8]) -> Result<usize, XferError> {
            self.0.control(s, d)
        }
        fn bulk_out(&mut self, _: u8, d: &[u8]) -> Result<usize, XferError> {
            self.0.wire.push_back(Cam::container(CONTAINER_DATA, OP_GET_OBJECT, 77, &[1, 2, 3]));
            Ok(d.len())
        }
        fn bulk_in(&mut self, ep: u8, d: &mut [u8]) -> Result<usize, XferError> {
            self.0.bulk_in(ep, d)
        }
        fn reset_endpoint(&mut self, _: u8) -> Result<(), XferError> {
            Ok(())
        }
    }
    let mut old = Old(cam);
    assert_eq!(c.read_object(&mut old, 10, &mut w, &mut |_| true), Err(Error::Ptp(PtpError::Transaction)));
    assert!(c.is_broken());
}
