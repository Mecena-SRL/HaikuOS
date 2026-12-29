//! I controller contro dispositivi finti: byte come li scrivono quelli veri secondo Linux 7.4.
use haiku_gamepad::{btn::*, evdev, find, nav, Dev, Found, Kind, Out, Pad};

fn iface(n: u8, (c, s, p): (u8, u8, u8), hid: u16, eps: &[(u8, u8)]) -> Vec<u8> {
    let mut v = vec![9, 4, n, 0, eps.len() as u8, c, s, p, 0];
    if hid > 0 {
        v.extend([9, 0x21, 0x11, 1, 0, 1, 0x22, hid as u8, (hid >> 8) as u8]);
    }
    eps.iter().for_each(|e| v.extend([7, 5, e.0, 3, 64, 0, e.1]));
    v
}
fn config(ifs: &[Vec<u8>]) -> Vec<u8> {
    let mut v = vec![9, 2, 0, 0, ifs.len() as u8, 1, 0, 0xA0, 250];
    ifs.iter().for_each(|i| v.extend(i));
    v
}
fn dev(kind: Kind, id: (u16, u16)) -> Dev {
    let e = |addr| haiku_gamepad::End { addr, mps: 64, interval: 4 };
    Dev::new(&Found { kind, iface: 2, input: e(0x81), output: Some(e(2)), desc: 0 }, id, 1)
}
/// Tutto quello che vuole mandare adesso.
fn all(d: &mut Dev, now: u64) -> Vec<Out> {
    std::iter::from_fn(|| d.next(now)).collect()
}
fn sent(d: &mut Dev, now: u64) -> Vec<Vec<u8>> {
    all(d, now).into_iter().map(|o| if let Out::Send(v) = o { v } else { panic!("{o:?}") }).collect()
}

#[test]
fn si_trovano_dalle_interfacce() {
    let x = (0xFF, 0x5D, 1);
    let c = config(&[iface(0, x, 0, &[(0x81, 4), (1, 8)]), iface(1, (0xFF, 0x5D, 3), 0, &[(0x82, 2)])]);
    let f = find((0x045E, 0x028E), &c);
    assert_eq!((f.len(), f[0].kind, f[0].input.addr, f[0].output.unwrap().addr), (1, Kind::Xbox360, 0x81, 1));
    // Il ricevitore: quattro posti, in mezzo le interfacce delle cuffie.
    let r = (0xFF, 0x5D, 0x81);
    let c = config(&(0..8).map(|n| iface(n, if n & 1 == 0 { r } else { (0xFF, 0x5D, 0x82) }, 0, &[(0x81 + n, 1), (1 + n, 8)])).collect::<Vec<_>>());
    assert_eq!(find((0x045E, 0x0291), &c).iter().map(|f| f.iface).collect::<Vec<_>>(), [0, 2, 4, 6]);
    let o = (0xFF, 0x47, 0xD0);
    let c = config(&[iface(0, o, 0, &[(2, 4), (0x82, 4)]), iface(1, o, 0, &[]), iface(2, o, 0, &[])]);
    assert_eq!(find((0x045E, 0x0B12), &c).iter().map(|f| f.kind).collect::<Vec<_>>(), [Kind::XboxOne]);
    // La Deck fa anche mouse e tastiera: conta solo la terza interfaccia.
    let c = config(&[iface(0, (3, 0, 2), 52, &[(0x81, 4)]), iface(1, (3, 1, 1), 65, &[(0x82, 4)]), iface(2, (3, 0, 0), 38, &[(0x83, 4)])]);
    assert_eq!(find((0x28DE, 0x1205), &c).iter().map(|f| (f.kind, f.iface)).collect::<Vec<_>>(), [(Kind::SteamDeck, 2)]);
    // Una tastiera boot no; un HID qualunque forse.
    let c = config(&[iface(0, (3, 1, 1), 65, &[(0x81, 4)]), iface(1, (3, 0, 0), 90, &[(0x82, 4)])]);
    assert_eq!(find((1, 2), &c).iter().map(|f| (f.kind, f.desc)).collect::<Vec<_>>(), [(Kind::Generic, 90)]);
    // Descrittori rovinati: mai un panico.
    for k in 0..c.len() {
        for v in [0, 1, 0xFF] {
            let mut c = c.clone();
            c[k] = v;
            find((1, 2), &c);
            find((1, 2), &c[..k]);
        }
    }
}

#[test]
fn xbox_360() {
    let mut d = dev(Kind::Xbox360, (0x045E, 0x028E));
    assert_eq!(all(&mut d, 0), [Out::Get([0xC1, 1], 0x100, 0, 20), Out::Send(vec![1, 3, 7])]);
    // Su, Start, A; grilletto destro in fondo; leva sinistra in alto a sinistra.
    let mut r = vec![0u8; 20];
    r[..14].copy_from_slice(&[0, 20, 0x11, 0x10, 0, 255, 0x00, 0x80, 0xFF, 0x7F, 0, 0, 0, 0]);
    assert!(d.report(&r));
    assert!(!d.report(&r), "uguale: niente di nuovo");
    let p = d.pad;
    assert_eq!((p.buttons, p.lt, p.rt, p.lx, p.ly), (UP | START | A, 0, 65535, -32768, -32768));
    // Altri messaggi non toccano niente.
    assert!(!d.report(&[1, 3, 0]) && !d.report(&[]));
    d.rumble(0x8000, 0x4000);
    assert_eq!(sent(&mut d, 0), [[0, 8, 0, 0x80, 0x40, 0, 0, 0]]);
    d.rumble(0, 0);
    assert!(all(&mut d, 1000).is_empty(), "non troppo spesso");
    assert_eq!(sent(&mut d, 60_000), [[0, 8, 0, 0, 0, 0, 0, 0]]);
}

#[test]
fn xbox_360_senza_fili() {
    let mut d = dev(Kind::Xbox360Radio, (0x045E, 0x0291));
    assert_eq!(sent(&mut d, 0), [[8, 0, 0x0F, 0xC0, 0, 0, 0, 0, 0, 0, 0, 0]]);
    assert!(!d.here);
    let mut r = vec![0u8; 29];
    (r[1], r[4 + 3]) = (1, 0x20);
    assert!(!d.report(&r), "dati da nessuno");
    assert!(d.report(&[8, 0x80]) && d.here);
    assert_eq!(sent(&mut d, 0), [[0, 0, 8, 0x47, 0, 0, 0, 0, 0, 0, 0, 0]]);
    assert!(d.report(&r) && d.pad.buttons == B);
    d.rumble(0xFFFF, 0);
    assert_eq!(sent(&mut d, 0), [[0, 1, 0x0F, 0xC0, 0, 0xFF, 0, 0, 0, 0, 0, 0]]);
    // Spento: tutto si lascia.
    assert!(d.report(&[8, 0]) && !d.here && d.pad == Pad::default());
}

#[test]
fn xbox_one() {
    let mut d = dev(Kind::XboxOne, (0x045E, 0x0B12));
    let v = all(&mut d, 0);
    assert_eq!(v[0], Out::Put([1, 11], 0, 1, vec![]));
    assert_eq!(v[1..], [vec![5, 0x20, 0, 1, 0], vec![0x0A, 0x20, 1, 3, 0, 1, 0x14], vec![6, 0x20, 2, 2, 1, 0]].map(Out::Send));
    // Si annuncia dopo: si riaccende, ma non per sempre.
    let n = (0..6).filter(|_| { d.report(&[2, 0x20, 1, 28]); !all(&mut d, 0).is_empty() }).count();
    assert_eq!(n, 3);
    let mut r = vec![0u8; 48];
    r[..4].copy_from_slice(&[0x20, 0, 9, 44]);
    (r[4], r[5], r[7], r[48 - 26]) = (0x14, 0x21, 2, 1);
    assert!(d.report(&r));
    assert_eq!((d.pad.buttons, d.pad.lt), (START | A | UP | RB | SHARE, (512u32 * 65535 / 1023) as u16));
    // Il pulsante centrale, da confermare subito, resta giù coi dati seguenti.
    assert!(d.report(&[7, 0x30, 0x55, 2, 1, 0x5B]));
    assert_eq!(sent(&mut d, 0), [[1, 0x20, 0x55, 9, 0, 7, 0x20, 2, 0, 0, 0, 0, 0]]);
    d.report(&r);
    assert!(d.pad.buttons & GUIDE != 0);
    d.rumble(65535, 0x8000);
    assert_eq!(sent(&mut d, 0)[0][3..], [9, 0, 0x0F, 0, 0, 127, 64, 0xFF, 0, 0xFF]);
    let mut d = dev(Kind::XboxOne, (0x24C6, 0x543A));
    assert_eq!(all(&mut d, 0).len(), 6);
}

#[test]
fn dualshock_4_e_dualsense() {
    let mut d = dev(Kind::DualShock4, (0x054C, 0x09CC));
    let v = sent(&mut d, 0);
    assert_eq!((v[0].len(), &v[0][..9]), (32, &[5, 3, 0, 0, 0, 0, 64, 0, 0][..]));
    let mut r = vec![0u8; 64];
    r[..10].copy_from_slice(&[1, 0, 128, 255, 128, 0x21, 0x12, 1, 255, 0]);
    // Un dito in basso a destra: x 1919, y 941.
    (r[33], r[35], r[36], r[37], r[38]) = (1, 5, 0x7F, 0x7 | 0xD0, 0x3A);
    r[39] = 0x80;
    assert!(d.report(&r));
    let p = d.pad;
    assert_eq!((p.buttons, p.lx, p.ly, p.rx, p.lt), (UP | RIGHT | A | RB | BACK | GUIDE, -32767, 0, 32767, 65535));
    assert_eq!(p.touch, [None, Some((32767, 32767))]);

    let mut d = dev(Kind::DualSense, (0x054C, 0x0CE6));
    let v = all(&mut d, 0);
    assert_eq!(v[0], Out::Get([0xA1, 1], 0x320, 2, 64));
    let Out::Send(l) = &v[1] else { panic!() };
    assert_eq!((l.len(), l[0], l[2], l[39], l[42], l[44], &l[45..48]), (63, 2, 0x14, 2, 2, 0b01010, &[64, 0, 0][..]));
    d.rumble(0x1200, 0x3400);
    let old = sent(&mut d, 0);
    assert_eq!((&old[0][..5], old[0][39]), (&[2, 3, 0, 0x34, 0x12][..], 0));
    // Firmware 2.21: il modo nuovo.
    let mut fw = vec![0u8; 64];
    (fw[0], fw[44], fw[45]) = (0x20, 0x15, 2);
    d.answer(&fw);
    d.rumble(0x1300, 0);
    let new = sent(&mut d, 100_000);
    assert_eq!((&new[0][..5], new[0][39]), (&[2, 2, 0, 0, 0x13][..], 4));
    let mut r = vec![0u8; 64];
    r[..11].copy_from_slice(&[1, 128, 128, 128, 128, 0, 255, 0, 0x88, 0x20, 6]);
    (r[33], r[37]) = (0x80, 0x80);
    assert!(d.report(&r));
    assert_eq!((d.pad.buttons, d.pad.rt, d.pad.touch), (Y | START | RPAD | SHARE, 65535, [None; 2]));
}

/// Lo Switch Pro finto: risponde alla stretta di mano e legge dalla sua memoria.
fn switch(d: &mut Dev, own: bool, deaf: u8) -> (Vec<Vec<u8>>, u64) {
    let (mut log, mut now, mut skip) = (vec![], 0, deaf);
    while now < 5_000_000 {
        now += 10_000;
        for o in sent(d, now) {
            log.push(o.clone());
            if skip > 0 {
                skip -= 1;
                continue;
            }
            match o[..] {
                [0x80, 4] => {}
                [0x80, c] => _ = d.report(&[0x81, c]),
                [1, ..] => {
                    let mut r = vec![0u8; 64];
                    (r[0], r[13], r[14]) = (0x21, 0x80, o[10]);
                    if o[10] == 0x10 {
                        let (at, n) = (u16::from_le_bytes([o[11], o[12]]), o[15] as usize);
                        r[15..20].copy_from_slice(&o[11..16]);
                        // Sopra 0x500, centro 0x800, sotto 0x600.
                        let p = [0x00, 0x05, 0x50];
                        let c = [0x00, 0x08, 0x80];
                        let s = [0x00, 0x06, 0x60];
                        let m = match at {
                            0x8010 | 0x801B => if own { vec![0xB2, 0xA1] } else { vec![0xFF, 0xFF] },
                            0x8012 | 0x603D => [p, c, s].concat(),
                            _ => [c, s, p].concat(),
                        };
                        assert_eq!(at < 0x8000 || own || m.len() == 2, true);
                        r[20..20 + n].copy_from_slice(&m[..n]);
                    }
                    d.report(&r);
                }
                _ => {}
            }
        }
    }
    (log, now)
}

#[test]
fn switch_pro() {
    for own in [false, true] {
        let mut d = dev(Kind::SwitchPro, (0x057E, 0x2009));
        let (log, now) = switch(&mut d, own, 0);
        assert_eq!(log.len(), 11);
        assert_eq!(log[..4], [[0x80, 2], [0x80, 3], [0x80, 2], [0x80, 4]]);
        assert_eq!(log[4], [1, 0, 0, 1, 0x40, 0x40, 0, 1, 0x40, 0x40, 0x10, 0x10, 0x80, 0, 0, 2]);
        assert_eq!(log[8][10..], [3, 0x30]);
        assert_eq!(log[10][10..], [0x30, 2]);
        let mut r = vec![0u8; 49];
        // B, Y, ZR, su, ZL, più; leva sinistra al massimo a destra e al centro; destra tutta in basso.
        r[0] = 0x30;
        r[3..6].copy_from_slice(&[0x85, 0x02, 0x82]);
        r[6..12].copy_from_slice(&[0x00, 0x0D, 0x80, 0x00, 0x08, 0x20]);
        assert!(d.report(&r));
        let p = d.pad;
        assert_eq!((p.buttons, p.lt, p.rt), (A | X | START | UP, 65535, 65535));
        assert_eq!((p.lx, p.ly, p.rx, p.ry), (32767, 0, 0, 32767));
        // La vibrazione si ripete finché dura.
        d.rumble(65535, 0);
        let v = sent(&mut d, now + 100_000);
        assert_eq!(v[0][..6], [0x10, v[0][1], 0, 1 + 0xC8, 0x40, 0x72]);
        assert_eq!(sent(&mut d, now + 200_000).len(), 1);
        d.rumble(0, 0);
        assert_eq!(sent(&mut d, now + 300_000)[0][2..6], [0, 1, 0x40, 0x40]);
        assert!(sent(&mut d, now + 400_000).is_empty());
    }
    // Sordo all'inizio, o del tutto: si arriva in fondo lo stesso.
    for deaf in [1, 3, 255] {
        let mut d = dev(Kind::SwitchPro, (0x057E, 0x2009));
        let (log, _) = switch(&mut d, false, deaf);
        assert_eq!(log.last().unwrap()[10..], [0x30, 2], "{deaf}");
    }
}

fn feature(o: &Out) -> &[u8] {
    match o {
        Out::Put([0x21, 9], 0x300, 2, v) if v.len() == 64 => v,
        _ => panic!("{o:?}"),
    }
}

#[test]
fn steam_deck() {
    let mut d = dev(Kind::SteamDeck, (0x28DE, 0x1205));
    let v = all(&mut d, 0);
    assert_eq!(feature(&v[0])[..2], [0x81, 0]);
    assert_eq!(feature(&v[1])[..9], [0x87, 6, 9, 0, 0, 71, 0, 0, 0]);
    let mut r = vec![0u8; 64];
    r[..4].copy_from_slice(&[1, 0, 9, 60]);
    (r[8], r[9], r[10], r[11], r[13], r[14]) = (0x81, 0x81, 0x14, 4, 2, 4);
    r[20..24].copy_from_slice(&[0xE8, 3, 0x18, 0xFC]);
    r[44..48].copy_from_slice(&[0xFF, 0x7F, 0, 0]);
    r[48..52].copy_from_slice(&[0, 0x80, 0xFF, 0x7F]);
    assert!(d.report(&r));
    let p = d.pad;
    assert_eq!(p.buttons, A | UP | L5 | RPAD | RS | L4 | SHARE);
    assert_eq!((p.lt, p.rt, p.lx, p.ly), (65535, 0, -32768, -32768));
    assert_eq!(p.touch, [None, Some((1000, 999))]);
    d.rumble(0x1234, 0x5678);
    let v = all(&mut d, 0);
    assert_eq!(feature(&v[0])[..11], [0xEB, 9, 0, 0, 0, 0x34, 0x12, 0x78, 0x56, 2, 0]);
    assert_eq!(all(&mut d, 50_000).len(), 1, "si ripete finché dura");
}

#[test]
fn steam_controller() {
    let mut d = dev(Kind::SteamRadio, (0x28DE, 0x1142));
    assert_eq!(feature(&all(&mut d, 0)[0])[0], 0xB4);
    let mut w = vec![0u8; 64];
    (w[0], w[2], w[4]) = (1, 3, 2);
    assert!(d.report(&w) && d.here);
    assert_eq!(feature(&all(&mut d, 0)[1])[..8], [0x87, 6, 7, 7, 0, 8, 7, 0]);
    let mut r = vec![0u8; 64];
    (r[0], r[2], r[11]) = (1, 1, 255);
    r[16..20].copy_from_slice(&[0x10, 0x27, 0, 0]);
    d.report(&r);
    assert_eq!((d.pad.lx, d.pad.lt, d.pad.touch), (10000, 65535, [None; 2]));
    // Adesso quei byte sono la superficie, con la leva ancora in uso.
    r[10] = 0x88;
    r[16] = 0x20;
    d.report(&r);
    assert_eq!((d.pad.lx, d.pad.touch[0]), (10000, Some((0x2720, -1))));
    r[10] = 0x08;
    d.report(&r);
    assert_eq!(d.pad.lx, 0);
    w[4] = 1;
    assert!(d.report(&w) && !d.here && d.pad == Pad::default());
}

/// Un controller senza marca: rapporto 3, leve di 8 bit, croce, 13 pulsanti.
fn plain(app: u8) -> Vec<u8> {
    vec![
        5, 1, 9, app, 0xA1, 1, 0x85, 3, 9, 0x30, 9, 0x31, 9, 0x32, 9, 0x35, 0x15, 0, 0x26, 0xFF, 0, 0x75, 8, 0x95, 4, 0x81, 2, 9, 0x39, 0x15, 0, 0x25, 7, 0x75, 4,
        0x95, 1, 0x81, 0x42, 5, 9, 0x19, 1, 0x29, 13, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 13, 0x81, 2, 0x75, 7, 0x95, 1, 0x81, 3, 0xC0,
    ]
}

#[test]
fn senza_marca() {
    let f = Found { kind: Kind::Generic, iface: 0, input: haiku_gamepad::End { addr: 0x81, mps: 8, interval: 8 }, output: None, desc: 60 };
    let mut fields = [haiku_hid::Field::default(); 64];
    let n = haiku_hid::parse(&plain(5), &mut fields).unwrap();
    let mut d = Dev::generic(&f, (1, 2), &fields[..n], 0).unwrap();
    // Leva a sinistra e in giù, croce in basso, pulsanti 1, 4 e 8.
    let b = 1 | 1 << 3 | 1 << 7;
    assert!(d.report(&[3, 0, 255, 128, 128, 4 | (b << 4) as u8, (b >> 4) as u8, 0]));
    let p = d.pad;
    assert_eq!((p.buttons, p.lx, p.ly, p.lt, p.rt), (A | X | DOWN | RB, -32767, 32767, 0, 0));
    assert!(!d.report(&[3, 0]) && !d.report(&[4, 0, 0, 0, 0, 0, 0, 0]));
    // Croce ferma: 8 o 15.
    d.report(&[3, 128, 128, 128, 128, 15, 0, 0]);
    assert_eq!(d.pad.buttons, 0);
    d.rumble(1, 1);
    assert!(all(&mut d, 0).is_empty());
    let n = haiku_hid::parse(&plain(4), &mut fields).unwrap();
    let mut d = Dev::generic(&f, (1, 2), &fields[..n], 0).unwrap();
    d.report(&[3, 0, 0, 0, 0, 0x2F, 4, 0]);
    // Numeri 2 e 7: il secondo è un grilletto.
    assert_eq!((d.pad.buttons, d.pad.lt), (A, 65535));
    // Un mouse non è un controller di gioco.
    let n = haiku_hid::parse(&plain(2), &mut fields).unwrap();
    assert!(Dev::generic(&f, (1, 2), &fields[..n], 0).is_none());
    // Descrittori rovinati.
    let whole = plain(5);
    for k in 0..whole.len() {
        for v in [0, 0x7F, 0xFF] {
            let mut c = whole.clone();
            c[k] = v;
            if let Ok(n) = haiku_hid::parse(&c, &mut fields) {
                if let Some(mut d) = Dev::generic(&f, (1, 2), &fields[..n], 0) {
                    d.report(&[3, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]);
                    d.report(&[3]);
                }
            }
        }
    }
}

/// Rapporti a caso su ogni tipo: mai un panico.
#[test]
fn rapporti_a_caso() {
    let mut x = 1u32;
    let mut rnd = || {
        x = x.wrapping_mul(1664525).wrapping_add(1013904223);
        (x >> 16) as u8
    };
    use Kind::*;
    for k in [Xbox360, Xbox360Radio, XboxOne, DualShock4, DualSense, SwitchPro, SteamDeck, SteamController, SteamRadio] {
        let mut d = dev(k, (0x045E, 0x0B00));
        for n in 0..20_000 {
            let mut r: Vec<u8> = (0..rnd() as usize % 65).map(|_| rnd()).collect();
            if n % 2 == 0 && !r.is_empty() {
                r.resize(64, rnd());
                r[0] = [0, 1, 0x20, 0x21, 0x30, 7, 0x0C, 2][n / 2 % 8];
                r[1] &= 0x81;
                r[2] %= 10;
            }
            d.report(&r);
            d.answer(&r);
            d.rumble(rnd() as u16 * 257, rnd() as u16);
            all(&mut d, n as u64 * 7_000);
        }
    }
}

#[test]
fn si_usa_il_computer() {
    let mut s = nav::State::default();
    let mut go = |p: Pad, now: u64| {
        let mut v = vec![];
        s.feed(&p, now, &mut |n| v.push(n));
        v
    };
    use nav::Nav::*;
    let b = |buttons| Pad { buttons, ..Pad::default() };
    assert_eq!(go(b(DOWN | A), 0), [Key(0xD0, false), Key(0x1C, false)]);
    // La leva dalla stessa parte non preme due volte.
    assert_eq!(go(Pad { ly: 30000, ..b(DOWN) }, 0), [Key(0x1C, true)]);
    assert_eq!(go(Pad { ly: 15000, ..b(0) }, 0), []);
    assert_eq!(go(Pad { ly: 9000, ..b(0) }, 0), [Key(0xD0, true)]);
    assert_eq!(go(Pad { ly: 15000, ..b(LB) }, 0), [Key(0x2A, false), Key(0x0F, false)]);
    assert_eq!(go(b(0), 0), [Key(0x0F, true), Key(0x2A, true)]);
    // La leva destra al massimo: 18 punti ogni 10 ms, non di più anche a giri più fitti.
    assert_eq!(go(Pad { rx: 32767, ..b(0) }, 20_000), [Mouse([0, 18, 0, 0])]);
    assert_eq!(go(Pad { rx: 32767, ..b(0) }, 25_000), []);
    assert_eq!(go(Pad { rx: 4000, rt: 40_000, ..b(0) }, 40_000), [Mouse([1, 0, 0, 0])]);
    assert_eq!(go(Pad { rt: 25_000, ..b(0) }, 60_000), []);
    // Il dito: di quanto si sposta, non dove si posa.
    assert_eq!(go(Pad { touch: [None, Some((20000, 0))], ..b(0) }, 80_000), [Mouse([0; 4])]);
    assert_eq!(go(Pad { touch: [None, Some((20000, 11000))], ..b(0) }, 81_000), [Mouse([0, 0, 1, 0])]);
    assert_eq!(go(b(GUIDE), 82_000), [Key(0xDB, false)]);
    let mut v = vec![];
    s.release(&mut |n| v.push(n));
    assert_eq!(v, [Key(0xDB, true)]);
}

#[test]
fn come_su_linux() {
    let old = Pad::default();
    let new = Pad { buttons: A | LEFT | GUIDE | L4, lt: 65535, rx: -5, ..old };
    assert_eq!(evdev::changes(&old, &new), [(1, 0x130, 1), (1, 0x13C, 1), (3, 2, 255), (3, 3, -5), (3, 0x10, -1), (0, 0, 0)]);
    assert!(evdev::changes(&new, &new).is_empty());
    let k = evdev::bits(1).unwrap();
    assert_eq!(k[0x130 / 8..0x140 / 8], [0b1101_1011, 0b0111_1100]);
    assert_eq!(evdev::bits(3).unwrap()[..3], [0x3F, 0, 3]);
    assert_eq!(evdev::bits(2), None);
    assert_eq!(evdev::pressed(&new)[0x130 / 8], 1);
}

/// Il CRC-32 di un messaggio HID via Bluetooth, tipo compreso, scritto in fondo.
fn signed(kind: u8, mut r: Vec<u8>) -> Vec<u8> {
    let n = r.len() - 4;
    let c = crc32(&[&[kind][..], &r[..n]].concat());
    r[n..].copy_from_slice(&c.to_le_bytes());
    r
}
/// A tabella: un'altra strada da quella del crate.
fn crc32(b: &[u8]) -> u32 {
    let t: Vec<u32> = (0..256u32).map(|i| (0..8).fold(i, |c, _| if c & 1 != 0 { 0xEDB8_8320 ^ c >> 1 } else { c >> 1 })).collect();
    !b.iter().fold(!0, |c, x| t[(c as u8 ^ x) as usize] ^ c >> 8)
}

#[test]
fn sony_senza_fili() {
    assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    // Prima la taratura, che li sveglia, poi luci e motori: come Linux.
    let mut d = Dev::radio((0x054C, 0x09CC), &[], 1).unwrap();
    let v = all(&mut d, 0);
    assert_eq!(v[0], Out::Get([0xA1, 1], 0x305, 0, 41));
    let Out::Send(o) = &v[1] else { panic!() };
    assert_eq!((o.len(), &o[..12]), (78, &[0x11, 0xC0, 0, 3, 0, 0, 0, 0, 64, 0, 0, 0][..]));
    assert_eq!(*o, signed(0xA2, o.clone()));
    // Quello corto.
    assert!(d.report(&[1, 0, 128, 255, 128, 0x21, 0x12, 1, 255, 0]));
    assert_eq!((d.pad.buttons, d.pad.lx, d.pad.rx, d.pad.lt), (UP | RIGHT | A | RB | BACK | GUIDE, -32767, 32767, 65535));
    // Quello intero: gli stessi byte del cavo, due più in là.
    let mut r = vec![0u8; 78];
    r[0] = 0x11;
    r[3..12].copy_from_slice(&[128, 128, 128, 128, 0x48, 0, 0, 0, 255]);
    (r[35], r[37], r[38], r[39], r[40]) = (1, 5, 0x7F, 0x7 | 0xD0, 0x3A);
    r[41] = 0x80;
    let r = signed(0xA1, r);
    assert!(d.report(&r));
    assert_eq!((d.pad.buttons, d.pad.lt, d.pad.rt, d.pad.touch[1]), (B, 0, 65535, Some((32767, 32767))));
    // Un bit sbagliato in aria, o il rapporto dell'altro.
    let mut bad = r.clone();
    bad[7] ^= 1;
    assert!(!d.report(&bad));
    let was = d.pad;
    d.report(&signed(0xA1, [&[0x31], &r[1..]].concat()));
    assert_eq!(d.pad, was);

    let mut d = Dev::radio((0x054C, 0x0CE6), &[], 1).unwrap();
    let v = all(&mut d, 0);
    assert_eq!(v[..2], [Out::Get([0xA1, 1], 0x305, 0, 41), Out::Get([0xA1, 1], 0x320, 0, 64)]);
    let Out::Send(o) = &v[2] else { panic!() };
    assert_eq!((o.len(), &o[..5], &o[47..50]), (78, &[0x31, 0, 0x10, 0, 0x14][..], &[64, 0, 0][..]));
    d.rumble(0x1200, 0x3400);
    let Out::Send(o) = all(&mut d, 0).remove(0) else { panic!() };
    assert_eq!(o[..7], [0x31, 0x10, 0x10, 3, 0, 0x34, 0x12]);
    assert_eq!(o, signed(0xA2, o.clone()));
    let mut r = vec![0u8; 78];
    r[..12].copy_from_slice(&[0x31, 0, 128, 128, 128, 128, 0, 255, 0, 0x88, 0x20, 6]);
    (r[34], r[38]) = (0x80, 0x80);
    assert!(d.report(&signed(0xA1, r)));
    assert_eq!((d.pad.buttons, d.pad.rt, d.pad.touch), (Y | START | RPAD | SHARE, 65535, [None; 2]));
}

#[test]
fn switch_pro_senza_fili() {
    let mut d = Dev::radio((0x057E, 0x2009), &[], 1).unwrap();
    let (log, _) = switch(&mut d, false, 0);
    // Niente stretta di mano: subito i comandi.
    assert_eq!(log.len(), 7);
    assert!(log.iter().all(|o| o[0] == 1));
    assert_eq!((&log[4][10..], &log[6][10..]), (&[3, 0x30][..], &[0x30, 2][..]));
}

/// Come [`plain`], ma con quanti pulsanti si vuole.
fn buttons(n: u8) -> Vec<u8> {
    let mut v = plain(5);
    let at = v.windows(2).position(|w| w == [0x29, 13]).unwrap();
    v[at + 1] = n;
    let at = v.windows(2).position(|w| w == [0x95, 13]).unwrap();
    v[at + 1] = n;
    let at = v.windows(4).position(|w| w == [0x75, 7, 0x95, 1]).unwrap();
    v[at + 1] = 20 - n;
    v
}

#[test]
fn xbox_senza_fili() {
    let mut fields = [haiku_hid::Field::default(); 64];
    let mut one = |n: u8, id| {
        let k = haiku_hid::parse(&buttons(n), &mut fields).unwrap();
        Dev::radio(id, &fields[..k], 0)
    };
    // Dieci pulsanti in fila, o quindici coi buchi: il settimo e l'undicesimo sono lo stesso.
    for (n, bit) in [(10, 6), (15, 10)] {
        let mut d = one(n, (0x045E, 0x0B13)).unwrap();
        assert_eq!((d.kind, d.rumbles()), (Kind::XboxAir, true));
        let b = 1u32 << bit << 4 | 15;
        assert!(d.report(&[3, 128, 128, 128, 128, b as u8, (b >> 8) as u8, (b >> 16) as u8]));
        assert_eq!(d.pad.buttons, BACK, "{n}");
        d.rumble(65535, 32768);
        assert_eq!(sent(&mut d, 0), [[3, 3, 0, 0, 100, 50, 255, 0, 255]]);
    }
    // Uno qualunque non si rinumera e non vibra.
    let mut d = one(10, (1, 2)).unwrap();
    d.report(&[3, 128, 128, 128, 128, 0x0F, 1 << 2, 0]);
    assert_eq!((d.pad.buttons, d.rumbles()), (LB, false));
    assert!(Dev::radio((0x045E, 0x0B13), &[], 0).is_none());
}

#[test]
fn a_caso_senza_fili() {
    let mut x = 7u32;
    let mut rnd = || {
        x = x.wrapping_mul(1664525).wrapping_add(1013904223);
        (x >> 16) as u8
    };
    for id in [(0x054C, 0x09CC), (0x054C, 0x0CE6), (0x057E, 0x2009)] {
        let mut d = Dev::radio(id, &[], 3).unwrap();
        for n in 0..20_000u64 {
            let len = [78, 10, 49, rnd() as usize % 90][n as usize % 4];
            let mut r: Vec<u8> = (0..len).map(|_| rnd()).collect();
            if len >= 10 {
                r[0] = [0x11, 0x31, 1, 0x21, 0x30, 0x3F][rnd() as usize % 6];
            }
            d.report(&if len == 78 { signed(0xA1, r.clone()) } else { r.clone() });
            d.answer(&r);
            all(&mut d, n * 7_000);
        }
    }
}
