//! Il driver contro la scheda finta, sempre dentro la corazza dei registri.
mod common;
use common::{seal, Fake, FIRMWARE, OWN};
use haiku_nicdrv::cage::Cage;
use haiku_nicdrv::{Hw, Nic};
use haiku_rtw89::file::File;
use haiku_rtw89::{regs, Error, Rtw};
use haiku_wifi::wpa::Gtk;

type Card = Rtw<'static, Cage<Fake>>;

fn start(f: Fake) -> Result<Card, Error> {
    Rtw::start(Cage::new(f, regs::POLICY), FIRMWARE)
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
const IP: [u8; 8] = [0xaa, 0xaa, 3, 0, 0, 0, 8, 0];

#[test]
fn avvio_e_scansione() {
    let mut w = start(Fake::new()).unwrap();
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
/// proposito (predistorsione, allineamento della potenza con trame di prova, soglie dinamiche,
/// interruzioni, segnali al Bluetooth) e i registri di passaggio.
#[test]
fn stato_come_linux() {
    const SKIP: [u32; 53] = [
        0x30, 0xac, 0x1a0, 0x1f4, 0x270, 0x2d4, 0x13b0, 0xdaf4, 0x10370, 0x10374, 0x10378, 0x10754, 0x10758, 0x10760,
        0x10764, 0x1076c, 0x10770, 0x10774, 0x10988, 0x10994, 0x109c4, 0x109c8, 0x10c28, 0x14530, 0x14534, 0x14538,
        0x1456c, 0x14570, 0x14574, 0x14578, 0x14580, 0x14588, 0x1459c, 0x145a0, 0x145a4, 0x145ac, 0x145b0, 0x145b4,
        0x145b8, 0x14884, 0x158dc, 0x158e4, 0x178dc, 0x178e4, 0x18000, 0x1806c, 0x18078, 0x180d4, 0x181ac, 0x181c8,
        0x182ac, 0x182c8, 0x19fe8,
    ];
    const SKIP_RF: [usize; 8] = [0x1a, 0x33, 0x3e, 0x3f, 0x42, 0x83, 0x8c, 0x9e];
    let digest = |log: &[(u8, u32, u32)]| {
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
            .filter(|a| !SKIP.contains(a) && !(0x1000..0x1200).contains(a) && ![0x1_e004, 0x1_f004].contains(a))
            .map(|a| (a, u32::from_le_bytes(m[a as usize..a as usize + 4].try_into().unwrap())))
            .collect();
        for (p, r) in rf.iter().enumerate() {
            all.extend((0..256).filter(|x| !SKIP_RF.contains(x)).map(|x| ((0x10_0000 | p << 8 | x) as u32, r[x])));
        }
        all.retain(|x| x.1 != 0);
        let bytes = all.iter().flat_map(|x| [x.0.to_le_bytes(), x.1.to_le_bytes()]).flatten();
        (all.len(), bytes.fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3)))
    };
    // Versione del chip, canali, impronte a 2.4 e a 5 GHz.
    for (cv, ch, want) in [
        (1, (6, 36), [(1715, 0x4e71_0e87_35f8_b585), (1720, 0x5ad9_e547_fd33_60df)]),
        (2, (11, 124), [(1713, 0xe410_e22e_d6fd_c125), (1719, 0xf220_e41f_a58c_6943)]),
    ] {
        let mut f = Fake::new();
        f.set(0xf0, cv << 12);
        (f.aps[0].channel, f.aps[1].channel) = ch;
        let mut w = start(f).unwrap();
        w.scan().unwrap();
        for (ssid, want) in [&b"prova24"[..], b"prova50"].into_iter().zip(want) {
            w.connect(ssid, b"", [5; 96]).unwrap();
            assert_eq!(digest(&fake(&mut w).log), want, "versione {cv}, {}", String::from_utf8_lossy(ssid));
            w.leave();
        }
        clean(&mut w);
    }
}

#[test]
fn firmware_intero_alla_scheda() {
    let mut w = start(Fake::new()).unwrap();
    // La scheda ha ricevuto le sezioni dell'immagine della sua versione, senza cambi.
    let got = fake(&mut w).image.clone();
    assert!(got.len() > 300_000);
    assert!(FIRMWARE.windows(4096).any(|b| b == &got[..4096]));
    assert!(FIRMWARE.windows(4096).any(|b| b == &got[got.len() - 4096..]));
}

#[test]
fn file_rovinato() {
    assert!(File::parse(FIRMWARE).is_some());
    for n in [0, 1, 15, 16, 100, 5000, 400_000, 1_200_000, FIRMWARE.len() - 1] {
        // Un file tronco si riconosce o dà meno dati: mai un panico.
        if let Some(f) = File::parse(&FIRMWARE[..n]) {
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
        let mut b = FIRMWARE.to_vec();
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
            f.power(1, *b"IT");
            f.track.delta(0, 40);
            f.bb.walk(1, 1, |_, _| {});
        }
    }
}

#[test]
fn wpa2_fino_ai_dati() {
    for i in [0, 1] {
        let mut f = protected(i, false);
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
    let n = (0..100).filter(|_| w.send(&e)).count();
    assert_eq!(n, 32);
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
    assert_eq!((0..100).filter(|_| w.send(&e)).count(), 31);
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
