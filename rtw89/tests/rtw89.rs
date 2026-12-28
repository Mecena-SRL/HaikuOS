//! Il driver contro la scheda finta, sempre dentro la corazza dei registri.
mod common;
use common::{pack, seal, Fake, FIRMWARE, FIRMWARE_BT, FIRMWARE_S, OWN};
use haiku_nicdrv::cage::Cage;
use haiku_nicdrv::{Hw, Nic};
use haiku_rtw89::file::File;
use haiku_rtw89::{regs, Error, Model, Rtw};
use haiku_wifi::ht::Mode;
use haiku_wifi::wpa::Gtk;

type Card = Rtw<'static, Cage<Fake>>;

fn start(f: Fake) -> Result<Card, Error> {
    let m = f.model;
    Rtw::start(Cage::new(f, regs::POLICY), m, firmware(m))
}
fn firmware(m: Model) -> &'static [u8] {
    m.pick(FIRMWARE, FIRMWARE_BT, FIRMWARE_S)
}
fn fake(w: &mut Card) -> &mut Fake {
    w.cage().inner()
}
fn clean(w: &mut Card) {
    assert_eq!((w.cage().faults(), w.cage().last_fault()), (0, None), "la corazza non ha rifiutato niente");
}
/// Scheda con la rete `i` protetta: WPA2 o WPA3.
fn protected(i: usize, wpa3: bool) -> Fake {
    let mut f = Fake::new();
    f.aps[i].password = b"una password";
    f.aps[i].wpa3 = wpa3;
    f
}
fn joined(mut f: Fake, i: usize) -> Card {
    let (ssid, pw) = (f.aps[i].ssid, f.aps[i].password);
    f.aps[i].got.clear();
    let mut w = start(f).unwrap();
    w.connect(ssid, pw, [5; 96]).unwrap();
    assert!(w.link());
    w
}
/// Elementi di un AP a due flussi: 802.11n, con `vht` anche ac.
fn fast(ch: u8, width: u8, center: u8, vht: bool) -> Vec<u8> {
    let side = match width {
        20 => 0,
        _ if (ch / 4 - if ch > 144 { 0 } else { 1 }) % 2 == if ch > 144 { 1 } else { 0 } => 5,
        _ => 7,
    };
    let mut e = vec![45, 26, 0x6f | 0x80, 1, 3 | 5 << 2, 0xff, 0xff];
    e.resize(28, 0);
    e.extend([61, 22, ch, side, 0]);
    e.resize(52, 0);
    if vht {
        e.extend([191, 12, 0x30, 1, 0x80, 3, 0xfa, 0xff, 0, 0, 0xfa, 0xff, 0, 0]);
        e.extend([192, 5, (width == 80) as u8, if width == 80 { center } else { 0 }, 0, 0, 0]);
    }
    e.extend([221, 8, 0, 0x50, 0xf2, 2, 1, 1, 0, 0]);
    e
}
const IP: [u8; 8] = [0xaa, 0xaa, 3, 0, 0, 0, 8, 0];

#[test]
fn avvio_e_scansione() {
    for model in [Model::B, Model::Bt, Model::S] {
        avvio_e_scansione_di(model);
    }
}
fn avvio_e_scansione_di(model: Model) {
    let mut f = Fake::new();
    f.model = model;
    let mut w = start(f).unwrap();
    // La scheda ha ricevuto le sezioni dell'immagine della sua versione, senza cambi.
    let (got, file) = (fake(&mut w).image.clone(), firmware(model));
    assert!(got.len() > 200_000);
    assert!(file.windows(4096).any(|b| b == &got[..4096]));
    assert!(file.windows(4096).any(|b| b == &got[got.len() - 4096..]));
    assert_eq!(w.mac(), OWN);
    fake(&mut w).signal = 121;
    let n = w.scan().unwrap();
    let got: Vec<_> = n.iter().map(|b| (b.ssid().to_vec(), b.channel, b.rssi)).collect();
    assert_eq!(got, [(b"prova24".to_vec(), 6, -50), (b"prova50".to_vec(), 36, -50)]);
    // Una domanda sola depositata, e tolta alla fine.
    let ops: Vec<_> = fake(&mut w).cmds.iter().filter(|c| (c.0, c.1, c.2) == (1, 9, 1)).map(|c| c.5[1]).collect();
    assert_eq!(ops, [0, 1]);
    // Sui canali dove serve ascoltare prima, nessuna trasmissione.
    let list = fake(&mut w).cmds.iter().find(|c| (c.0, c.1, c.2) == (1, 9, 22)).unwrap().5.clone();
    for e in list[4..].chunks(28) {
        assert_eq!(e[5] & 0x10 != 0, e[3] <= 11, "canale {}", e[3]);
    }
    assert_eq!(list[4..].len() / 28, list[0] as usize);
    clean(&mut w);
}

/// Registri e radio come li lascia il driver di Linux 7.4 collegato alla stessa scheda finta:
/// numero di valori e loro impronta, calcolati dalla sua traccia. Fuori ciò che il driver non fa di
/// proposito (allineamento della potenza con trame di prova, soglie dinamiche,
/// interruzioni, segnali al Bluetooth) e i registri di passaggio.
#[test]
fn stato_come_linux() {
    const SKIP: [u32; 47] = [
        0x30, 0xac, 0x1a0, 0x1f4, 0x270, 0x2d4, 0x13b0, 0xdaf4, 0x10370, 0x10374, 0x10378, 0x10754, 0x10758, 0x10760,
        0x10764, 0x1076c, 0x10770, 0x10774, 0x10988, 0x10994, 0x109c4, 0x109c8, 0x10c28, 0x14530, 0x14534, 0x14538, 0x1456c,
        0x14570, 0x14574, 0x14578, 0x14580, 0x14588, 0x1459c, 0x145a0, 0x145a4, 0x145ac, 0x145b0, 0x145b4, 0x145b8,
        0x14860, 0x14884, 0x14b64, 0x14b74, 0x158dc, 0x178dc, 0x180d4, 0x19fe8,
    ];
    const SKIP_RF: [usize; 4] = [0x33, 0x3e, 0x3f, 0x42];
    // Soglie delle velocità CCK: a 5 GHz qui restano quelle dell'ultimo canale basso.
    const SKIP_S: [u32; 2] = [0x1_23b0, 0x1_23b4];
    let digest = |model: Model, five: bool, log: &[(u8, u32, u32)]| {
        let skip = if model == Model::S && five { &SKIP_S[..] } else { &[] };
        let (mut m, mut rf) = (vec![0u8; 0x5_0000], [[0u32; 256]; 2]);
        for &(n, a, v) in log {
            m[a as usize..][..n as usize].copy_from_slice(&v.to_le_bytes()[..n as usize]);
            if a == 0x1_0370 {
                let mask = if v >> 31 != 0 { u32::from_le_bytes(m[0x1_0374..0x1_0378].try_into().unwrap()) } else { !0 };
                let r = &mut rf[(v >> 28 & 1) as usize][(v >> 20 & 0xff) as usize];
                *r = *r & !(mask & 0xf_ffff) | v & mask & 0xf_ffff;
            }
        }
        let mut all: Vec<(u32, u32)> = (0..0x2_0000u32)
            .step_by(4)
            .filter(|a| !SKIP.contains(a) && !skip.contains(a) && !(0x1000..0x1200).contains(a) && ![0x1_e004, 0x1_f004].contains(a))
            .map(|a| (a, u32::from_le_bytes(m[a as usize..a as usize + 4].try_into().unwrap())))
            .collect();
        for (p, r) in rf.iter().enumerate() {
            all.extend((0..256).filter(|x| !SKIP_RF.contains(x)).map(|x| ((0x10_0000 | p << 8 | x) as u32, r[x])));
        }
        all.retain(|x| x.1 != 0);
        let bytes = all.iter().flat_map(|x| [x.0.to_le_bytes(), x.1.to_le_bytes()]).flatten();
        (all.len(), bytes.fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3)))
    };
    // Segnale di prova della predistorsione (`Fake::echo`), versione del chip, canali, 802.11n e ac
    // (larghezza e centro a 5 GHz), impronte a 2.4 e a 5 GHz.
    let b = [
        (0, 1, (6, 36), None, [(1733, 0xab83_8a24_85b3_2aed), (1739, 0x49a0_6e99_927d_f0da)]),
        (0, 2, (11, 124), None, [(1731, 0x323b_760b_f10d_4619), (1738, 0xb79b_b661_01db_395a)]),
        (0, 2, (11, 124), Some((20, 124, true)), [(1732, 0x2de8_ebc1_4ef0_d790), (1739, 0x0510_049b_db3f_43f7)]),
        (0, 1, (6, 36), Some((40, 38, true)), [(1734, 0xf1c4_b6d5_2f43_9e68), (1746, 0xf77a_106b_5bec_b223)]),
        (0, 2, (11, 136), Some((40, 134, false)), [(1732, 0x2de8_ebc1_4ef0_d790), (1745, 0x96c9_dd41_3c4d_e58b)]),
        (0, 1, (6, 36), Some((80, 42, true)), [(1734, 0xf1c4_b6d5_2f43_9e68), (1754, 0xadaa_e445_3e26_c9f2)]),
        (0, 1, (6, 124), Some((80, 122, true)), [(1734, 0xf1c4_b6d5_2f43_9e68), (1754, 0xe789_e24e_f879_e9ff)]),
        (0, 2, (11, 157), Some((80, 155, true)), [(1732, 0x2de8_ebc1_4ef0_d790), (1753, 0xbf6a_cadc_dfdc_846f)]),
        (1, 1, (6, 36), Some((80, 42, true)), [(1729, 0x2ae1_6d9e_5743_3f4a), (1749, 0x6b0a_90ee_4008_cb11)]),
        (1, 2, (11, 136), Some((40, 134, false)), [(1727, 0xd0a7_e8f2_165a_29ba), (1741, 0x4104_184a_deaa_6473)]),
        (2, 1, (6, 36), Some((80, 42, true)), [(1733, 0xb58d_4f75_1a66_582d), (1754, 0x973d_ddb6_41da_d80d)]),
        (2, 2, (11, 136), Some((40, 134, false)), [(1731, 0x6281_3a36_2b19_d2ed), (1744, 0x4448_f388_e656_e6c6)]),
        (3, 1, (6, 36), Some((80, 42, true)), [(1733, 0x2fc1_c00d_ca5d_23b8), (1752, 0xe250_380c_2486_b04f)]),
        (3, 2, (11, 136), Some((40, 134, false)), [(1731, 0x8933_9309_07b9_4238), (1744, 0xf632_457f_989b_9417)]),
    ];
    let bt = [
        (0, 0, (6, 36), Some((20, 36, true)), [(2262, 0x5eb1_3670_1c4d_753a), (2272, 0xf056_6bf9_fe87_eb1c)]),
        (0, 0, (13, 36), Some((40, 38, true)), [(2262, 0x94f8_0451_01e2_1df4), (2278, 0xc837_8ef6_1c5c_b3a8)]),
        (0, 0, (11, 124), Some((40, 126, true)), [(2261, 0x422f_cfa8_065e_9e88), (2278, 0xeb43_e8da_93e5_528c)]),
        (0, 0, (6, 36), Some((80, 42, true)), [(2262, 0x5eb1_3670_1c4d_753a), (2286, 0x1a59_043a_1c21_0a7f)]),
        (0, 0, (6, 157), Some((80, 155, true)), [(2262, 0x5eb1_3670_1c4d_753a), (2286, 0x5589_70c2_d907_d9dc)]),
        (1, 0, (6, 36), Some((80, 42, true)), [(2257, 0xa7e2_f71b_abbd_fd41), (2280, 0xb8fc_d520_8aa0_a4f9)]),
        (1, 0, (13, 36), Some((40, 38, true)), [(2257, 0xeb3b_aa00_486b_b08f), (2272, 0x8e60_cf25_6080_2dd4)]),
        (2, 0, (6, 36), Some((80, 42, true)), [(2261, 0xef4f_d938_a0ea_a912), (2286, 0x2453_12f7_ff7f_8b11)]),
        (2, 0, (13, 36), Some((40, 38, true)), [(2261, 0x203b_7c10_7521_36e8), (2277, 0xa390_7585_5978_d0e4)]),
        (3, 0, (6, 36), Some((80, 42, true)), [(2261, 0x3a6b_f64f_4fb3_d263), (2284, 0x6428_d91d_e932_9877)]),
        (3, 0, (13, 36), Some((40, 38, true)), [(2261, 0x89dd_92fb_af76_544d), (2277, 0xffdc_35ee_99a0_aec9)]),
    ];
    let s = [
        (0, 0, (6, 36), Some((20, 36, true)), [(1774, 0x74bc_7e49_c82e_5413), (1764, 0x9e1a_0baf_c1ca_8a17)]),
        (0, 1, (13, 36), Some((40, 38, true)), [(1776, 0x3eb3_3d97_b769_cb8f), (1770, 0xfa19_0ae8_1ba9_09be)]),
        (0, 1, (1, 124), Some((40, 126, true)), [(1776, 0x1db6_0341_0073_9c61), (1772, 0xa501_44f7_8aee_8771)]),
        (0, 0, (6, 36), Some((80, 42, true)), [(1774, 0x74bc_7e49_c82e_5413), (1771, 0x5042_ad9c_6ef5_270b)]),
        (0, 1, (11, 60), Some((80, 58, true)), [(1776, 0xc71e_ef27_8a6e_db60), (1773, 0x8791_020f_2c0a_8961)]),
        (0, 0, (6, 157), Some((80, 155, true)), [(1774, 0x74bc_7e49_c82e_5413), (1781, 0xaf7c_82ae_cb5f_17f9)]),
        (1, 0, (6, 36), Some((80, 42, true)), [(1770, 0xe687_7e93_7f90_0fd6), (1768, 0x77cc_1a74_19e2_bfdb)]),
        (1, 1, (13, 36), Some((40, 38, true)), [(1772, 0x2f07_4b57_a75f_8f8a), (1767, 0x0369_574a_7579_dea2)]),
        (2, 0, (6, 36), Some((80, 42, true)), [(1774, 0xf0b3_4545_5c63_05d8), (1771, 0x4f11_e10d_829d_6388)]),
        (2, 1, (13, 36), Some((40, 38, true)), [(1776, 0x4a97_3f8b_f853_d754), (1770, 0x696d_fb59_0fb5_6ca5)]),
        (3, 0, (6, 36), Some((80, 42, true)), [(1774, 0xaa04_90d1_2662_69a5), (1771, 0xb341_f36f_ae05_f11d)]),
        (3, 1, (13, 36), Some((40, 38, true)), [(1776, 0x044a_e4d3_f912_f261), (1770, 0x7875_0468_57af_cb28)]),
    ];
    let all = b.map(|c| (Model::B, c)).into_iter().chain(bt.map(|c| (Model::Bt, c))).chain(s.map(|c| (Model::S, c)));
    for (model, (echo, cv, ch, wide, want)) in all {
        let mut f = Fake::new();
        f.model = model;
        f.echo = echo;
        f.set(0xf0, cv << 12);
        (f.aps[0].channel, f.aps[1].channel) = ch;
        if let Some((width, center, vht)) = wide {
            f.aps[0].fast = fast(ch.0, 20, ch.0, false);
            f.aps[1].fast = fast(ch.1, width, center, vht);
        }
        let mut w = start(f).unwrap();
        w.scan().unwrap();
        for (ssid, want) in [&b"prova24"[..], b"prova50"].into_iter().zip(want) {
            w.connect(ssid, b"", [5; 96]).unwrap();
            assert_eq!(digest(model, ssid == b"prova50", &fake(&mut w).log), want, "{model:?} versione {cv}, {wide:?}, prova {echo}, {}", String::from_utf8_lossy(ssid));
            w.leave();
        }
        clean(&mut w);
    }
}

/// La predistorsione segue la temperatura mentre la rete è in uso, e si spegne se la prova fallisce.
#[test]
fn predistorsione() {
    for model in [Model::B, Model::Bt, Model::S] {
        for echo in [0, 1] {
            let mut f = Fake::new();
            (f.model, f.echo) = (model, echo);
            let mut w = joined(f, 1);
            let f = fake(&mut w);
            let on = f.get(0x1_81bc) & model.pick(1 << 24, 1 << 24, 0xf000_0000) != 0;
            assert_eq!(on, echo == 0, "{model:?}");
            // Si trasmette, con l'amplificatore 6 gradi più caldo che alla prova.
            for p in [0, 0x2000] {
                f.set(0x1_1c60 + p, 5);
                f.set(0x1_1c10 + p, 6 << 24);
            }
            f.set(0x1_81fc, 6);
            let before = f.get(0x1_81b4);
            let mut out = [0; 2048];
            let end = f.now + 2_500_000;
            while fake(&mut w).now < end {
                assert!(w.recv(&mut out).is_none());
            }
            let f = fake(&mut w);
            let got = f.get(0x1_81b4);
            match (model, echo) {
                (_, 1) => assert_eq!(got, before),
                (Model::S, _) => assert_eq!(got >> 18 & 0x1ff, 0x78 - 4),
                _ => assert_eq!((got & 0x1ff, got >> 16 & 0x1ff), (0x78 - 15, 0x78 - 15)),
            }
            clean(&mut w);
        }
    }
}

/// La RTL8851BE: un flusso solo, versione del silicio dalla memoria di fabbrica, antenne.
#[test]
fn un_percorso_solo() {
    let quick = |f: &mut Fake| {
        f.model = Model::S;
        f.aps[1].fast = fast(36, 80, 42, true);
    };
    let mut f = Fake::new();
    quick(&mut f);
    f.set(0xf0, 0);
    f.efuse[0x5ea] = 0x1f;
    let mut w = joined(f, 1);
    let p = w.plan();
    assert_eq!((p.mode, p.width, p.streams(), p.top()), (Mode::Vht, 80, 1, 433));
    // Si trasmette dal primo percorso, l'unico; la seconda radio non si tocca mai.
    let f = fake(&mut w);
    assert_eq!(f.cmds.iter().find(|c| (c.0, c.1, c.2) == (1, 5, 2)).unwrap().5[26], 1);
    assert_eq!(f.rf[1], [0; 256]);
    assert!(f.log.iter().any(|x| x.1 == 0x204), "regolazioni della seconda versione");
    // Chi trasmette se il Bluetooth trasmette: solo quando l'antenna è una.
    let masks = |f: &Fake| f.log.iter().any(|x| x.1 == 0x1_0370 && x.2 & 0xf_ffff == 0x55f);
    assert!(masks(f));
    clean(&mut w);
    // Due antenne: la principale, scelta dai piedini 16 e 17.
    let mut f = Fake::new();
    quick(&mut f);
    let mut log = vec![0xff; 2048];
    log[0x400..0x406].copy_from_slice(&OWN);
    log[0x2b8..0x2ba].copy_from_slice(&[0x7f, 0x3c]);
    log[0x2ca..0x2cd].copy_from_slice(&[2, b'I', b'T']);
    f.efuse = pack(&log);
    let mut w = joined(f, 1);
    let f = fake(&mut w);
    assert_eq!((f.get(0x1_5888) & 0xff, f.get(0x1_5890) >> 16 & 3, f.get(0x2d8) & 0xff), (0x88, 1, 0x88));
    assert_eq!((f.get(0x1_5870) & 0xffff, f.get(0x1_586c) & 0xfff0), (0x100, 0x100));
    assert!(!masks(f));
    clean(&mut w);
}

#[test]
fn file_rovinato() {
    for file in [FIRMWARE, FIRMWARE_BT, FIRMWARE_S] {
        rovina(file);
    }
}
fn rovina(file: &'static [u8]) {
    assert!(File::parse(file).is_some());
    for n in [0, 1, 15, 16, 100, 5000, 400_000, 1_200_000, file.len() - 1] {
        // Un file tronco si riconosce o dà meno dati: mai un panico.
        if let Some(f) = File::parse(&file[..n.min(file.len())]) {
            for cv in 0..4 {
                if let Some(i) = f.image(cv) {
                    let _ = i.parts().count();
                }
            }
        }
    }
    // Byte cambiati a caso nelle intestazioni.
    let mut x = 1u32;
    for _ in 0..300 {
        let mut b = file.to_vec();
        for _ in 0..4 {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
            let at = (x >> 8) as usize % 600;
            b[at] = x as u8;
        }
        if let Some(f) = File::parse(&b) {
            for cv in 0..3 {
                if let Some(i) = f.image(cv) {
                    let _ = i.parts().count();
                }
            }
            f.power(1, *b"IT", 2);
            f.track.delta(0, 40);
            f.bb.walk(1, 1, |_, _| {});
        }
    }
}

#[test]
fn wpa2_fino_ai_dati() {
    for (i, model) in [Model::B, Model::Bt, Model::S].into_iter().flat_map(|m| [(0, m), (1, m)]) {
        let mut f = protected(i, false);
        f.model = model;
        f.aps[i].repeat_m3 = 2; // il primo messaggio 4 si perde
        let mut w = joined(f, i);
        let bssid = fake(&mut w).aps[i].bssid;
        let mut out = [0u8; 1514];
        assert_eq!(w.recv(&mut out), None);
        // Uscita: Ethernet → 802.11 cifrata; l'AP finto l'ha decifrata.
        let e = [&bssid[..3], &[9, 9, 9], &OWN, &[8, 0], &[0x45; 100]].concat();
        fake(&mut w).aps[i].got.clear();
        assert!(w.send(&e));
        let t = fake(&mut w).aps[i].got[0].clone();
        assert_eq!((t[0], t[1]), (0x08, 0x41));
        assert_eq!((&t[4..10], &t[10..16], &t[16..22]), (&bssid[..], &OWN[..], &e[..6]));
        assert_eq!(t[24..], [&IP[..6], &e[12..]].concat());
        // Entrata: diretta e a tutti.
        let body = [&IP[..6], &[8, 6], &[7; 28]].concat();
        for to in [OWN, [0xff; 6]] {
            fake(&mut w).data(i, to, [8; 6], &body);
        }
        for to in [OWN, [0xff; 6]] {
            let n = w.recv(&mut out).unwrap();
            assert_eq!(out[..n], [&to[..], &[8; 6], &[8, 6], &[7; 28]].concat());
        }
        assert_eq!(w.recv(&mut out), None);
        clean(&mut w);
    }
}

#[test]
fn wpa3_e_gestione_protetta() {
    let mut w = joined(protected(1, true), 1);
    let mut out = [0u8; 1514];
    // Un addio in chiaro è falso; quello cifrato vale.
    let f = fake(&mut w);
    let bye = f.build(1, [0xc0, 0], OWN, f.aps[1].bssid, &[7, 0]);
    f.frame(&bye);
    assert_eq!((w.recv(&mut out), w.link()), (None, true));
    let f = fake(&mut w);
    let safe = f.seal(1, bye);
    f.frame(&safe);
    assert_eq!((w.recv(&mut out), w.link()), (None, false));
    // L'addio nostro è cifrato: l'AP finto lo controlla.
    let p = &mut fake(&mut w).aps[1];
    (p.ptk, p.repeat_m3, p.seen) = (None, 1, 0);
    w.connect(b"prova50", b"una password", [7; 96]).unwrap();
    w.leave();
    let last = fake(&mut w).aps[1].got.last().unwrap().clone();
    assert_eq!((last[0], last[1], last.len()), (0xc0, 0x40, 26));
    clean(&mut w);
}

#[test]
fn chiave_ripetuta_non_azzera_i_contatori() {
    let mut w = joined(protected(0, false), 0);
    let mut out = [0u8; 1514];
    let body = [&IP[..], &[7; 28]].concat();
    fake(&mut w).data(0, OWN, [8; 6], &body);
    assert!(w.recv(&mut out).is_some());
    let old = fake(&mut w).sent.len();
    // Messaggio 3 ripetuto, in chiaro come prima dell'installazione: si risponde e basta.
    let f = fake(&mut w);
    let p = f.aps[0].ptk.clone().unwrap();
    let mut m = [0u8; 256];
    let k = haiku_wifi::wpa::ap::msg3_igtk(&mut m, 9, &[0xa7; 32], &p, &f.aps[0].gtk, None);
    let e = [&IP[..6], &[0x88, 0x8e], &m[..k]].concat();
    let r = f.build(0, [8, 2], OWN, f.aps[0].bssid, &e);
    f.frame(&r);
    assert_eq!(w.recv(&mut out), None);
    assert!(fake(&mut w).sent.len() > old, "messaggio 4 ripetuto");
    // La trama di prima, ripetuta, resta rifiutata; e i numeri nostri salgono ancora.
    let f = fake(&mut w);
    let d = f.build(0, [8, 2], OWN, [8; 6], &body);
    let again = seal(&p.tk, 0, 1, &d);
    f.frame(&again);
    assert_eq!(w.recv(&mut out), None);
    assert!(w.send(&[&[9; 6], &OWN[..], &[8, 0], &[1; 50]].concat()));
    assert!(w.link());
}

#[test]
fn trame_da_scartare() {
    let mut w = joined(protected(0, false), 0);
    let mut out = [0u8; 1514];
    let ok = [&IP[..], &[7; 28]].concat();
    let f = fake(&mut w);
    let tk = f.aps[0].ptk.as_ref().unwrap().tk;
    f.data(0, OWN, [8; 6], &ok);
    let d = f.build(0, [8, 2], OWN, [8; 6], &ok);
    // Ripetuta, in chiaro, da un altro AP, verso un altro, nostra di ritorno, senza SNAP, corta.
    f.frame(&seal(&tk, 0, 1, &d));
    f.frame(&d);
    for (at, pn) in [(10, 50), (4, 51)] {
        let mut o = d.clone();
        o[at] ^= 4;
        f.frame(&seal(&tk, 0, pn, &o));
    }
    f.data(0, [0xff; 6], OWN, &ok);
    f.data(0, OWN, [8; 6], &[1; 30]);
    f.data(0, OWN, [8; 6], &[0xaa, 0xaa, 3]);
    // Frammento, trama aggregata, MIC sbagliato, chiave di gruppo mai data, diretta col gruppo.
    let mut o = d.clone();
    o[1] |= 4;
    f.frame(&seal(&tk, 0, 90, &o));
    let mut o = [&d[..24], &[0x80, 0], &d[24..]].concat();
    o[0] = 0x88;
    f.frame(&seal(&tk, 0, 94, &o));
    f.frame(&seal(&[1; 16], 0, 95, &d));
    f.frame(&seal(&tk, 2, 96, &d));
    let mut o = d.clone();
    o[4..10].fill(0xff);
    f.frame(&seal(&[0x77; 16], 3, 1, &o));
    // Errore di controllo segnalato dalla scheda.
    f.bad_crc = true;
    f.frame(&seal(&tk, 0, 97, &d));
    f.bad_crc = false;
    assert_eq!(std::iter::from_fn(|| w.recv(&mut out)).count(), 1, "passa solo la prima");
    // Lunghezze false nel descrittore, scarti di ogni genere.
    for len in 0..64 {
        for v in [0u8, 0xff, 0x0a, 0x81] {
            fake(&mut w).rx(0, &vec![v; len]);
            while w.recv(&mut out).is_some() {
                assert_eq!(out[20..42], [7; 22], "solo la trama buona");
            }
        }
    }
    let f = fake(&mut w);
    f.aps[0].pn = 200;
    f.data(0, OWN, [8; 6], &ok);
    assert_eq!(w.recv(&mut out), Some(42));
    assert_eq!(w.recv(&mut out), None);
    assert!(w.link());
    clean(&mut w);
}

#[test]
fn molte_trame_nei_due_versi() {
    let mut w = joined(protected(0, false), 0);
    let mut out = [0u8; 1514];
    let ok = [&IP[..], &[7; 1486]].concat();
    let e = [&[9; 6], &OWN[..], &[8, 0], &[1; 1500]].concat();
    for i in 0..10_000 {
        let f = fake(&mut w);
        // Ogni tanto l'indice arriva prima del pacchetto.
        f.late_tag = if i % 7 == 0 { 3 } else { 0 };
        f.data(0, OWN, [8; 6], &ok);
        fake(&mut w).log.clear();
        fake(&mut w).sent.clear();
        let got = (0..5).find_map(|_| w.recv(&mut out));
        assert_eq!(got, Some(1500), "{i}");
        assert!(w.send(&e), "{i}: posti liberati dai rapporti");
        assert_eq!(w.recv(&mut out), None);
    }
    // Senza rapporti la coda si riempie e rifiuta.
    fake(&mut w).hold_tx = true;
    let n = (0..200).filter(|_| w.send(&e)).count();
    assert_eq!(n, 128);
    // Rapporto per un posto mai usato: non libera niente. Quello vero ne libera uno.
    fake(&mut w).report(0x7fff << 16);
    assert_eq!(w.recv(&mut out), None);
    assert!(!w.send(&e));
    let seq = u16::from_le_bytes(fake(&mut w).sent.iter().rev().nth(n - 1).unwrap().1[48..50].try_into().unwrap()) & 0x7fff;
    fake(&mut w).report((seq as u32) << 16);
    assert_eq!(w.recv(&mut out), None);
    assert!(w.send(&e) && !w.send(&e));
    assert!(w.link());
    // Scheda lenta a prendere le trame: l'anello non si riempie mai del tutto, o sembrerebbe vuoto.
    let mut w = joined(Fake::new(), 0);
    fake(&mut w).stalled = true;
    assert_eq!((0..200).filter(|_| w.send(&e)).count(), 127);
    clean(&mut w);
}

#[test]
fn tentativi_falliti() {
    let mut f = protected(0, false);
    f.aps[1].mute = true;
    let mut w = start(f).unwrap();
    assert_eq!(w.connect(b"nessuna", b"", [1; 96]).unwrap_err(), Error::NotFound);
    assert!(w.connect(b"prova24", b"sbagliata!", [1; 96]).is_err());
    assert_eq!(w.connect(b"prova50", b"", [1; 96]).unwrap_err(), Error::Timeout);
    assert!(!w.link() && !w.send(&[0; 60]));
    fake(&mut w).aps[0].ptk = None;
    w.connect(b"prova24", b"una password", [1; 96]).unwrap();
    // Scansione da collegati: la rete resta e i dati ripartono.
    assert_eq!(w.scan().unwrap().iter().count(), 2);
    assert!(w.link());
    let mut out = [0u8; 1514];
    fake(&mut w).data(0, OWN, [8; 6], &[&IP[..], &[7; 28]].concat());
    assert_eq!(w.recv(&mut out), Some(42));
    // L'AP sparisce: dopo un po' la rete cade da sola.
    fake(&mut w).now += 60_000_000;
    assert_eq!((w.recv(&mut out), w.link()), (None, false));
    clean(&mut w);
}

#[test]
fn rinnovo_della_chiave_di_gruppo() {
    let mut w = joined(protected(0, false), 0);
    let mut out = [0u8; 1514];
    let f = fake(&mut w);
    let p = f.aps[0].ptk.clone().unwrap();
    f.aps[0].gtk = Gtk { id: 2, key: [0x99; 16], rsc: 7 };
    f.aps[0].pn_group = 0;
    let mut m = [0u8; 256];
    let k = haiku_wifi::wpa::ap::group1(&mut m, 9, &p, &f.aps[0].gtk);
    f.data(0, OWN, f.aps[0].bssid, &[&IP[..6], &[0x88, 0x8e], &m[..k]].concat());
    let all = f.build(0, [8, 2], [0xff; 6], [8; 6], &[&IP[..], &[7; 28]].concat());
    // Il numero 7 l'AP dice di averlo già usato: chi lo ripete non passa.
    f.frame(&seal(&[0x99; 16], 2, 7, &all));
    assert_eq!(w.recv(&mut out), None);
    fake(&mut w).frame(&seal(&[0x99; 16], 2, 8, &all));
    assert_eq!(w.recv(&mut out), Some(42));
    // La stessa chiave un'altra volta: i numeri già visti restano bruciati.
    let f = fake(&mut w);
    let k = haiku_wifi::wpa::ap::group1(&mut m, 10, &p, &f.aps[0].gtk);
    f.data(0, OWN, f.aps[0].bssid, &[&IP[..6], &[0x88, 0x8e], &m[..k]].concat());
    f.frame(&seal(&[0x99; 16], 2, 8, &all));
    assert_eq!(w.recv(&mut out), None);
    clean(&mut w);
}

#[test]
fn scheda_guasta() {
    // Il firmware non parte, o non risponde ai comandi.
    let mut f = Fake::new();
    f.no_boot = true;
    assert!(start(f).is_err());
    let mut f = Fake::new();
    f.set(0xf0, 0);
    assert!(matches!(start(f), Err(Error::Unsupported(..))), "versione sconosciuta");
    let mut f = Fake::new();
    f.efuse.fill(0xff);
    assert!(start(f).is_err(), "memoria di fabbrica vuota");

    let mut w = joined(Fake::new(), 0);
    fake(&mut w).deaf = true;
    assert!(w.scan().is_err());
    // Firmware caduto: la rete cade, poi un nuovo tentativo riavvia la scheda.
    fake(&mut w).deaf = false;
    w.connect(b"prova24", b"", [5; 96]).unwrap();
    assert!(w.link());
    clean(&mut w);
}

#[test]
fn spegnimento_e_corazza() {
    let mut w = start(Fake::new()).unwrap();
    w.stop();
    clean(&mut w);
    assert_eq!(fake(&mut w).get(0x1000) & 0x2800, 0, "niente più accessi alla memoria");
    // Indirizzi DMA fuori zona e registri non elencati.
    for (off, v) in [(0x1110, 0x1000), (0x1114, 1), (0x0c04, 0), (0x2000, 1)] {
        let mut c = Cage::new(Fake::new(), regs::POLICY);
        c.w32(off, v);
        assert_eq!(c.faults(), 1, "{off:#x}");
    }
}

/// Scheda collegata a 80 MHz con la rete protetta sul canale 36.
fn quick(wpa3: bool) -> Card {
    let mut f = protected(1, wpa3);
    f.aps[1].fast = fast(36, 80, 42, true);
    joined(f, 1)
}
/// Trama con priorità 0, numero `sn` e numero di pacchetto `pn`, che porta `n`.
fn qos(w: &mut Card, sn: u16, pn: u64, n: u8) {
    let f = fake(w);
    let tk = f.aps[1].ptk.as_ref().unwrap().tk;
    let mut b = f.build(1, [0x88, 2], OWN, [8; 6], &[&[0, 0][..], &IP, &[n; 40]].concat());
    b[22..24].copy_from_slice(&(sn << 4).to_le_bytes());
    f.frame(&seal(&tk, 0, pn, &b));
}
/// Quello che esce verso il sistema: il numero dentro ogni trama.
fn drain(w: &mut Card) -> Vec<u8> {
    let mut out = [0u8; 1514];
    std::iter::from_fn(|| w.recv(&mut out).map(|_| out[20])).collect()
}
/// Trama di azione dell'AP, cifrata con `pn`.
fn action(w: &mut Card, body: &[u8], pn: Option<u64>) {
    let f = fake(w);
    let tk = f.aps[1].ptk.as_ref().unwrap().tk;
    let b = f.build(1, [0xd0, 0], OWN, f.aps[1].bssid, body);
    f.frame(&pn.map_or(b.clone(), |p| seal(&tk, 0, p, &b)));
}
fn last(w: &mut Card, id: (u8, u8, u8)) -> Vec<u8> {
    fake(w).cmds.iter().rfind(|c| (c.0, c.1, c.2) == id).unwrap().5.clone()
}
const OPEN: [u8; 9] = [3, 0, 7, 3, 0x10, 0, 0, 0xe0, 0xff]; // priorità 0, 64 trame, dalla 4094

#[test]
fn ac_a_80_mhz() {
    for wpa3 in [false, true] {
        let mut w = quick(wpa3);
        let p = w.plan();
        assert_eq!((p.mode, p.width, p.center, p.streams(), p.top()), (Mode::Vht, 80, 42, 2, 866));
        // Come Linux: due flussi a 80 MHz, intervallo corto, LDPC. Le velocità basse restano.
        assert_eq!(last(&mut w, (2, 1, 0)), [0x94, 0, 0xf4, 1, 0x10, 0xf0, 0x3f, 0xff, 3, 0, 0, 0, 0, 0, 0, 0]);
        let a = fake(&mut w).aps[1].got.iter().find(|g| g[0] == 0).unwrap().clone();
        assert!(a.windows(2).any(|x| x == [45, 26]) && a.windows(2).any(|x| x == [191, 12]));
        // La prima trama chiede i gruppi e va da sola, le altre in gruppo; descrittori come Linux.
        let e = [&[9; 6], &OWN[..], &[8, 0], &[1; 1500]].concat();
        fake(&mut w).sent.clear();
        for i in 0..600 {
            assert!(w.send(&e), "{i}");
            assert!(drain(&mut w).is_empty());
        }
        let f = fake(&mut w);
        assert_eq!(f.sent.iter().filter(|s| s.2[0] == 0xd0).count(), 1, "una richiesta sola");
        let data: Vec<_> = f.sent.iter().filter(|s| s.2[0] == 0x88).collect();
        assert_eq!(data.len(), 600);
        for (i, s) in data.iter().enumerate() {
            let w = |n: usize| u32::from_le_bytes(s.1[4 * n..4 * n + 4].try_into().unwrap());
            let on = (i > 0) as u32;
            assert_eq!([w(0), w(3), w(6), w(7), w(8)], [0x40_6880, i as u32 | on << 12, 0x1800, 0x4_0000 | on * 63, on * (5 << 18)], "{i}");
            assert_eq!(u16::from_le_bytes([s.2[22], s.2[23]]) >> 4, i as u16);
        }
        assert_eq!(f.aps[1].got.last().unwrap()[24..], [&[0, 0], &IP[..6], &e[12..]].concat());
        clean(&mut w);
    }
}

#[test]
fn wifi_6_come_linux() {
    // Gli stessi elementi dati al driver di Linux: code a 20 e 80 MHz, colore 42, attese su invito.
    let ax = [
        &[255, 30, 35, 1, 0x08, 0xa0, 0x08, 0, 0, 0x0c, 0x20, 8, 0x18, 0, 0, 0x80, 0, 0, 0x40, 0, 0xfa, 0xff, 0xfa, 0xff, 0xaa, 0xff, 0xaa, 0xff][..],
        &(1u32 | 5 << 3 | 0o1605_2413 << 7).to_le_bytes()[..],
        &[255, 7, 36, 0xf4, 0x3f, 0, 0x2a, 0xfc, 0xff, 255, 14, 38, 0, 3, 0xa4, 8, 0x27, 0xa4, 9, 0x42, 0x43, 10, 0x62, 0x32, 11],
    ]
    .concat();
    let mut f = protected(1, false);
    let ch = f.aps[1].channel;
    f.aps[1].fast = [fast(ch, 80, 42, true), ax].concat();
    let mut w = joined(f, 1);
    let p = w.plan();
    assert_eq!((p.mode, p.width, p.top()), (Mode::He, 80, 1201));
    assert_eq!(last(&mut w, (2, 1, 0)), [0xa4, 0, 0xf7, 1, 0x10, 0xf0, 0xff, 0xff, 0xf, 0, 0, 0, 0, 0x38, 0, 0]);
    let control = last(&mut w, (1, 5, 2));
    // 8 µs a 20 e 80 MHz; dove l'AP tace noi 16, Linux 8.
    assert_eq!((control[25], control[30], control[31], control[35]), (0x20, 2 | 1 << 4 | 2 << 6, 1 << 6, 2 << 4));
    assert_eq!(last(&mut w, (1, 8, 0)), [0, 0x10, 0, 6]);
    let address = last(&mut w, (1, 6, 0));
    assert_eq!((address[33], address[53]), (0x40, 0x2a));
    let reg = |f: &Fake, a: u32| f.log.iter().rfind(|x| x.1 == a).unwrap().2;
    let f = fake(&mut w);
    assert_eq!([0xc350, 0xc354, 0xc358, 0xc35c].map(|a| reg(f, a)), [0x800_a42b, 0x900_a44f, 0xa00_4322, 0xb00_3222]);
    assert_eq!((reg(f, 0xc370), reg(f, 0xc6a0), reg(f, 0x1_43b0)), (0x11, 0x2a, 0x1a80_0800));
    let asked = f.aps[1].got.iter().find(|g| g[0] == 0).unwrap().clone();
    let at = asked.windows(3).position(|x| x == [255, 22, 35]).unwrap();
    assert_eq!((asked[at + 3], asked[at + 9], &asked[at + 20..at + 24]), (0, 4, &[0xfa, 0xff, 0xfa, 0xff][..]));
    w.leave();
    assert_eq!(reg(fake(&mut w), 0xc370), 0);
    clean(&mut w);
}

#[test]
fn gruppi_rifiutati_o_senza_risposta() {
    let e = [&[9; 6], &OWN[..], &[8, 0], &[1; 100]].concat();
    for (window, asks) in [(Some(0), 1), (None, 3), (Some(16), 1)] {
        let mut w = quick(true);
        fake(&mut w).aps[1].window = window;
        fake(&mut w).sent.clear();
        for _ in 0..10 {
            assert!(w.send(&e));
            assert!(drain(&mut w).is_empty());
            fake(&mut w).now += 1_100_000;
            fake(&mut w).data(1, [0xff; 6], [8; 6], &[1; 40]); // la rete è viva
        }
        assert_eq!(fake(&mut w).sent.iter().filter(|s| s.2[0] == 0xd0).count(), asks, "{window:?}");
        let agg = fake(&mut w).sent.last().unwrap().1[28];
        assert_eq!(agg, if window == Some(16) { 15 } else { 0 });
        // L'AP non li vuole più.
        let pn = fake(&mut w).aps[1].pn + 1;
        action(&mut w, &[3, 2, 0, 0, 1, 0], Some(pn));
        assert!(drain(&mut w).is_empty() && w.send(&e));
        assert_eq!(fake(&mut w).sent.last().unwrap().1[28], 0);
        assert!(w.link());
        clean(&mut w);
    }
}

#[test]
fn gruppi_e_riordino() {
    for wpa3 in [false, true] {
        let mut w = quick(wpa3);
        action(&mut w, &OPEN, wpa3.then_some(900));
        assert_eq!(drain(&mut w), []);
        let r = fake(&mut w).aps[1].got.last().unwrap().clone();
        assert_eq!((r[0], r[1] & 0x40 != 0, &r[24..]), (0xd0, wpa3, &[3, 1, 7, 0, 0, 2, 0x10, 0, 0][..]));
        assert_eq!(last(&mut w, (1, 12, 0)), [3, 0, 0xe0, 0xff, 0, 0, 0, 0]);
        // Fuori ordine, attraverso il giro dei numeri: i numeri di pacchetto tornano in fila.
        for (sn, p) in [(4095, 2), (1, 4), (0, 3), (4094, 1)] {
            qos(&mut w, sn, p, p as u8);
        }
        assert_eq!(drain(&mut w), [1, 2, 3, 4]);
        // Ripetuta, e una vecchia rimandata con un numero di sequenza nuovo.
        qos(&mut w, 1, 4, 4);
        qos(&mut w, 2, 4, 4);
        assert_eq!(drain(&mut w), []);
        // Ne manca una: si aspetta un decimo di secondo, poi si va avanti.
        qos(&mut w, 4, 6, 6);
        qos(&mut w, 5, 7, 7);
        assert_eq!(drain(&mut w), []);
        fake(&mut w).now += 101_000;
        assert_eq!(drain(&mut w), [6, 7]);
        // Trama contraffatta, con la chiave sbagliata o in chiaro: non sposta la finestra né prende il posto.
        let f = fake(&mut w);
        let mut b = f.build(1, [0x88, 2], OWN, [8; 6], &[&[0, 0][..], &IP, &[9; 40]].concat());
        b[22..24].copy_from_slice(&(60u16 << 4).to_le_bytes());
        f.frame(&seal(&[1; 16], 0, 500, &b));
        f.frame(&b);
        b[22..24].copy_from_slice(&(6u16 << 4).to_le_bytes());
        f.frame(&b);
        qos(&mut w, 6, 8, 8);
        assert_eq!(drain(&mut w), [8]);
        // Trame arrivate mentre si aspetta la risposta a un comando: messe da parte in ordine.
        qos(&mut w, 8, 10, 10);
        qos(&mut w, 7, 9, 9);
        let _ = w.scan();
        assert_eq!(drain(&mut w), [9, 10]);
        // Chiusura: in chiaro con WPA3 non vale.
        if wpa3 {
            action(&mut w, &[3, 2, 0, 8, 1, 0], None);
            assert_eq!(drain(&mut w), []);
            assert_eq!(last(&mut w, (1, 12, 0))[0], 3);
        }
        action(&mut w, &[3, 2, 0, 8, 1, 0], wpa3.then_some(901));
        assert_eq!(drain(&mut w), []);
        assert_eq!(last(&mut w, (1, 12, 0)), [0; 8]);
        qos(&mut w, 700, 60, 60);
        assert_eq!(drain(&mut w), [60]);
        // Due finestre al massimo; la terza si rifiuta. Uscendo si smontano.
        for (tid, code) in [(1u8, 0), (2, 0), (3, 37)] {
            action(&mut w, &[3, 0, 9, 2 | tid << 2, 0x10, 0, 0, 0, 0], wpa3.then_some(910 + tid as u64));
            assert_eq!(drain(&mut w), []);
            assert_eq!(fake(&mut w).aps[1].got.last().unwrap()[27], code, "priorità {tid}");
        }
        w.leave();
        assert_eq!(last(&mut w, (1, 12, 0)), [4, 0, 0, 0, 0, 0, 0, 0]);
        clean(&mut w);
    }
}
