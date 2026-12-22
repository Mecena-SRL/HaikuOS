//! Hub finti USB 2 e SuperSpeed: accensione, collegamenti, reset, e il percorso verso i dispositivi a valle.
use haiku_usb::hub::{Hub, Path, FULL, HIGH, LOW, SUPER};
use haiku_usb::pipe::{Pipes, XferError};
use haiku_usb::setup::Setup;

#[derive(Default)]
struct Fake {
    ss: bool,
    depth: Option<u16>,
    /// (stato, cambi) delle porte.
    ports: Vec<(u16, u16)>,
    /// Bit di velocità USB 2 che la porta mostra dopo il reset.
    speed: u16,
    /// Letture prima che il reset finisca.
    slow: u32,
    left: u32,
    /// Reset che porta su il collegamento (4 o 28).
    works: u16,
    resets: Vec<u16>,
    ask: u16,
}

impl Pipes for Fake {
    fn control(&mut self, s: Setup, data: &mut [u8]) -> Result<usize, XferError> {
        let b = s.to_bytes();
        let port = s.index as usize;
        match (b[0], b[1]) {
            (0x20, 12) => self.depth = Some(s.value),
            (0xA0, 6) => {
                assert_eq!(s.value, if self.ss { 0x2A00 } else { 0x2900 });
                self.ask = s.length;
                let n = self.ports.len() as u8;
                let d: Vec<u8> = if self.ss { vec![12, 0x2A, n, 0, 0, 50, 0, 0, 0, 0, 0, 0] } else { vec![9, 0x29, n, 0x60, 0, 50, 0, 0, 0xFF] };
                let k = d.len().min(data.len());
                data[..k].copy_from_slice(&d[..k]);
                return Ok(k);
            }
            (0xA3, 0) => {
                let p = &mut self.ports[port - 1];
                if p.0 & 0x10 != 0 {
                    if self.left == 0 {
                        let k = *self.resets.last().unwrap();
                        p.0 = p.0 & !0x10 | if k == self.works { 2 } else { 0 } | self.speed;
                        p.1 |= if k == 28 { 0x30 } else { 0x10 };
                    } else {
                        self.left -= 1;
                    }
                }
                data[..2].copy_from_slice(&p.0.to_le_bytes());
                data[2..4].copy_from_slice(&p.1.to_le_bytes());
                return Ok(4);
            }
            (0x23, 3) if s.value == 8 => self.ports[port - 1].0 |= if self.ss { 0x200 } else { 0x100 },
            (0x23, 3) => {
                assert!(s.value == 4 || self.ss && s.value == 28);
                self.resets.push(s.value);
                self.left = self.slow;
                self.ports[port - 1].0 |= 0x10;
            }
            (0x23, 1) => {
                let bit = match s.value {
                    16..=20 => s.value - 16,
                    29 if self.ss => 5,
                    25 => 6,
                    26 => 7,
                    v => panic!("caratteristica {v}"),
                };
                self.ports[port - 1].1 &= !(1 << bit);
            }
            _ => panic!("richiesta {b:02x?}"),
        }
        Ok(0)
    }
    fn bulk_in(&mut self, _: u8, _: &mut [u8]) -> Result<usize, XferError> {
        unreachable!()
    }
    fn bulk_out(&mut self, _: u8, _: &[u8]) -> Result<usize, XferError> {
        unreachable!()
    }
    fn reset_endpoint(&mut self, _: u8) -> Result<(), XferError> {
        unreachable!()
    }
}

#[test]
fn hub_usb2() {
    let mut f = Fake { ports: vec![(0, 0), (1, 1), (0, 0), (0, 0)], slow: 5, works: 4, ..Fake::default() };
    let h = Hub::open(&mut f, &Path::root(3, HIGH)).unwrap();
    assert_eq!((h.ports, h.wait_ms, h.think, f.depth), (4, 100, 3, None));
    assert!(f.ports.iter().all(|p| p.0 & 0x100 != 0), "porte accese");
    assert_eq!(h.port(&mut f, 1), (false, false));
    assert_eq!(h.port(&mut f, 2), (true, true));
    assert_eq!(h.port(&mut f, 2), (true, false), "lo dice una volta");
    for (bits, speed) in [(0, FULL), (0x200, LOW), (0x400, HIGH)] {
        f.ports[1].0 = 0x101;
        f.speed = bits;
        let mut ms = 0;
        assert_eq!(h.reset(&mut f, 2, &mut |t| ms += t), Some(speed));
        assert_eq!(ms, 60);
        assert_eq!(f.ports[1].1, 0, "segni azzerati");
    }
    // Staccato durante il reset: niente dispositivo, e il segno resta per chi guarda dopo.
    (f.ports[1], f.works) = ((0x100, 1), 99);
    assert_eq!(h.reset(&mut f, 2, &mut |_| ()), None);
    assert_eq!(h.port(&mut f, 2), (false, true));
    // Un reset che non finisce mai non blocca.
    f.slow = u32::MAX;
    let mut ms = 0;
    assert_eq!(h.reset(&mut f, 2, &mut |t| ms += t), None);
    assert_eq!(ms, 800);
}

#[test]
fn sovraccarico_riaccende_la_porta() {
    let mut f = Fake { ports: vec![(0, 0)], ..Fake::default() };
    let h = Hub::open(&mut f, &Path::root(1, FULL)).unwrap();
    assert_eq!(h.think, 0);
    f.ports[0] = (0, 8);
    h.port(&mut f, 1);
    assert_eq!(f.ports[0], (0x100, 0));
}

#[test]
fn hub_superspeed() {
    let mut f = Fake { ss: true, ports: vec![(0x203, 0x41), (1, 0)], works: 28, ..Fake::default() };
    let path = Path::root(5, SUPER).child(1, 2, SUPER).unwrap();
    let h = Hub::open(&mut f, &path).unwrap();
    assert_eq!((h.ports, f.depth, f.ask), (2, Some(1), 12));
    assert_eq!(h.port(&mut f, 1), (true, true));
    assert_eq!(f.ports[0].1, 0);
    // Il reset normale non basta: ci vuole quello caldo.
    assert_eq!(h.reset(&mut f, 2, &mut |_| ()), Some(SUPER));
    assert_eq!((f.resets.as_slice(), f.ports[1].1), (&[4, 28][..], 0));
}

#[test]
fn percorso_e_traduttore() {
    let hub = Path::root(3, HIGH);
    assert_eq!(hub.slot(), [HIGH as u32 * (1 << 20) | 1 << 27, 3 << 16, 0]);
    // Tastiera low speed su un hub high speed: traduce lui.
    let kbd = hub.child(7, 2, LOW).unwrap();
    assert_eq!(kbd.slot(), [2 | 2 << 20 | 1 << 27, 3 << 16, 7 | 2 << 8]);
    // Hub full speed sotto quello high speed: chi sta sotto usa ancora il traduttore di prima.
    let full = hub.child(7, 4, FULL).unwrap();
    let mouse = full.child(9, 1, LOW).unwrap();
    assert_eq!((mouse.route, mouse.tt), (0x14, Some((7, 4))));
    assert_eq!(mouse.to_string(), "3.4.1");
    // High speed sotto high speed, e tutto full speed: nessun traduttore.
    assert_eq!(hub.child(7, 1, HIGH).unwrap().tt, None);
    assert_eq!(Path::root(1, FULL).child(2, 1, FULL).unwrap().tt, None);
    // Cinque hub in fila sì, sei no.
    let mut p = Path::root(1, HIGH);
    for k in 1..=5 {
        p = p.child(k, k, HIGH).unwrap();
    }
    assert_eq!((p.route, p.depth), (0x54321, 5));
    assert!(p.child(6, 1, HIGH).is_none());
}

#[test]
fn descrittore_corto_o_vuoto() {
    let mut f = Fake::default();
    assert!(Hub::open(&mut f, &Path::root(1, HIGH)).is_err(), "zero porte");
}
