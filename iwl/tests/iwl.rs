//! Il driver contro la scheda finta, sempre dentro la corazza dei registri.
mod common;
use common::{firmware, Fake, AP, OWN};
use haiku_iwl::chip::{Chip, Unsupported};
use haiku_iwl::{identify, regs, Error, Iwl};
use haiku_nicdrv::cage::Cage;
use haiku_nicdrv::{Hw, Nic};
use haiku_wifi::wpa::{ap, Gtk};

type Card = Iwl<'static, Cage<Fake>>;

fn start(f: Fake) -> Result<Card, Error> {
    let mut hw = Cage::new(f, regs::POLICY);
    let chip = identify(&mut hw, 0x2723)?;
    Iwl::start(hw, chip, firmware().leak())
}
fn fake(w: &mut Card) -> &mut Fake {
    w.cage().inner()
}
fn joined(f: Fake) -> Card {
    let mut w = start(f).unwrap();
    let pw = fake(&mut w).ap.password;
    w.connect(b"Casa", pw, [5; 96]).unwrap();
    w
}
fn clean(w: &mut Card) {
    assert_eq!((w.cage().faults(), w.cage().last_fault()), (0, None), "la corazza non ha rifiutato niente");
}

#[test]
fn schede() {
    let c = Chip::detect(0x2723, 0x340, 0).unwrap();
    assert_eq!((c.name, c.fw, c.integrated), ("AX200", "iwlwifi-cc-a0-77.ucode", false));
    let c = Chip::detect(0x02f0, 0x351, 0x10a << 12).unwrap();
    assert_eq!((c.name, c.fw, c.xtal, c.ltr), ("AX201", "iwlwifi-QuZ-a0-hr-b0-77.ucode", 500, 1));
    assert_eq!(Chip::detect(0xa0f0, 0x332, 0x10a << 12).unwrap().fw, "iwlwifi-Qu-c0-hr-b0-77.ucode");
    assert_eq!(Chip::detect(0x02f0, 0x351, 0x108 << 12), Err(Unsupported::Radio(0x108)), "9560");
    assert!(Chip::detect(0x1234, 0x351, 0x10a << 12).is_err());
}

#[test]
fn avvio_e_scansione() {
    let mut w = start(Fake::new()).unwrap();
    assert_eq!(w.mac(), OWN);
    assert_eq!(fake(&mut w).fw_sections, 7);
    assert_eq!(w.channels().len(), 41);
    let n = w.scan().unwrap();
    let got: Vec<_> = n.iter().map(|b| (b.ssid().to_vec(), b.channel, b.rssi)).collect();
    assert_eq!(got.len(), 2);
    assert!(got.contains(&(b"Casa".to_vec(), 36, -50)), "{got:?}: canale dal descrittore a 5 GHz");
    assert!(!w.link());
    clean(&mut w);
}

#[test]
fn wpa2_fino_ai_dati() {
    let mut f = Fake::new();
    f.ap.repeat_m3 = 2; // il primo messaggio 4 si perde
    let mut w = joined(f);
    assert!(w.link());
    let mut out = [0u8; 1514];
    assert_eq!(w.recv(&mut out), None);
    // Chiavi: una di coppia e una di gruppo, mai rimesse per il messaggio 3 ripetuto.
    let tk = fake(&mut w).ap.ptk.as_ref().unwrap().tk;
    assert_eq!(fake(&mut w).keys, [(0, 0x0a, tk), (1, 0x410a, [0x77; 16])]);
    // Uscita: Ethernet → 802.11 cifrata.
    let e = [&AP[..3], &[9, 9, 9], &OWN, &[8, 0], &[0x45; 100]].concat();
    fake(&mut w).ap.got.clear();
    assert!(w.send(&e));
    let t = fake(&mut w).ap.got[0].clone();
    assert_eq!((t[0], t[1]), (0x08, 0x41));
    assert_eq!((&t[4..10], &t[10..16], &t[16..22]), (&AP[..], &OWN[..], &e[..6]));
    assert_eq!(t[24..], [&[0xaa, 0xaa, 3, 0, 0, 0][..], &e[12..]].concat());
    // Entrata: diretta e a tutti.
    let body = [&[0xaa, 0xaa, 3, 0, 0, 0, 8, 6][..], &[7; 28]].concat();
    fake(&mut w).data(OWN, [8, 8, 8, 8, 8, 8], &body);
    fake(&mut w).data([0xff; 6], [8, 8, 8, 8, 8, 8], &body);
    for to in [OWN, [0xff; 6]] {
        let n = w.recv(&mut out).unwrap();
        assert_eq!(out[..n], [&to[..], &[8; 6], &[8, 6], &[7; 28]].concat());
    }
    assert_eq!(w.recv(&mut out), None);
    clean(&mut w);
}

#[test]
fn wpa3_e_gestione_protetta() {
    let mut f = Fake::new();
    f.ap.wpa3 = true;
    let mut w = joined(f);
    let mut out = [0u8; 1514];
    let f = fake(&mut w);
    let tk = f.ap.ptk.as_ref().unwrap().tk;
    assert_eq!(f.keys[0], (0, 0x800a, tk), "chiave di coppia anche per la gestione");
    // Un addio in chiaro è falso; quello cifrato vale.
    let bye = f.frame([0xc0, 0], OWN, AP, &[7, 0]);
    f.air(&bye, None);
    f.notify(0, 0x99, &[]);
    assert_eq!((w.recv(&mut out), w.link()), (None, true));
    let f = fake(&mut w);
    f.air(&bye, Some((0, 70)));
    f.notify(0, 0x99, &[]);
    assert_eq!((w.recv(&mut out), w.link()), (None, false));
    clean(&mut w);
    // L'addio nostro è cifrato.
    let p = &mut fake(&mut w).ap;
    (p.ptk, p.repeat_m3) = (None, 1);
    w.connect(b"Casa", b"una password", [7; 96]).unwrap();
    w.leave();
    let last = fake(&mut w).ap.got.last().unwrap().clone();
    assert_eq!((last[0], last[1]), (0xc0, 0x40));
    clean(&mut w);
}

#[test]
fn trame_da_scartare() {
    let mut w = joined(Fake::new());
    let mut out = [0u8; 1514];
    let ok = [&[0xaa, 0xaa, 3, 0, 0, 0, 8, 0][..], &[7; 28]].concat();
    let f = fake(&mut w);
    f.data(OWN, [8; 6], &ok);
    // Ripetuta (stesso numero), in chiaro, da un altro AP, nostra di ritorno, senza SNAP, corta.
    let d = f.frame([0x08, 2], OWN, [8; 6], &ok);
    f.air(&d, Some((0, f.pn)));
    f.air(&d, None);
    let mut other = d.clone();
    other[10] ^= 4;
    f.air(&other, Some((0, 50)));
    f.data([0xff; 6], OWN, &ok);
    f.data(OWN, [8; 6], &[1; 30]);
    f.data(OWN, [8; 6], &[0xaa, 0xaa, 3]);
    // Frammento e aggregata mai negoziata.
    let mut frag = d.clone();
    frag[1] |= 4;
    f.air(&frag, Some((0, 90)));
    // MIC sbagliato: la scheda la passa ma non la garantisce.
    f.bad_mic = true;
    f.air(&d, Some((0, 95)));
    f.bad_mic = false;
    f.pn = 100;
    // Lunghezze false nel descrittore.
    f.notify(0, 0xc1, &[0xff; 60]);
    f.notify(0, 0xc1, &[0; 10]);
    f.data(OWN, [8; 6], &ok);
    assert!(w.recv(&mut out).is_some() && w.recv(&mut out).is_some());
    assert_eq!(w.recv(&mut out), None);
    assert!(w.link());
    clean(&mut w);
}

#[test]
fn molte_trame_nei_due_versi() {
    let mut f = Fake::new();
    f.ap.channel = 6;
    let mut w = joined(f);
    let mut out = [0u8; 1514];
    let ok = [&[0xaa, 0xaa, 3, 0, 0, 0, 8, 0][..], &[7; 1486]].concat();
    let e = [&[9; 6], &OWN[..], &[8, 0], &[1; 1500]].concat();
    for i in 0..2000 {
        fake(&mut w).data(OWN, [8; 6], &ok);
        assert_eq!(w.recv(&mut out), Some(1500), "{i}");
        assert!(w.send(&e), "{i}: posti liberati dagli esiti");
        assert_eq!(w.recv(&mut out), None);
    }
    // Senza esiti la coda si riempie e rifiuta, poi il blocco si riconosce.
    fake(&mut w).hold_tx = true;
    let n = (0..100).filter(|_| w.send(&e)).count();
    assert_eq!(n, 62);
    // Esito con un indice mai mandato: non libera niente.
    let mut r = [0u8; 48];
    (r[36], r[40], r[44]) = (2, 1, fake(&mut w).queues[1].read.wrapping_add(63));
    fake(&mut w).notify(1, 0x1c, &r);
    assert_eq!(w.recv(&mut out), None);
    assert!(!w.send(&e));
    // Quello vero ne libera uno.
    r[44] = fake(&mut w).queues[1].read.wrapping_add(1);
    fake(&mut w).notify(1, 0x1c, &r);
    assert_eq!(w.recv(&mut out), None);
    assert!(w.send(&e) && !w.send(&e));
    assert!(w.link());
    fake(&mut w).now += 11_000_000;
    assert!(!w.send(&e) && !w.link(), "firmware fermo");
    clean(&mut w);
}

#[test]
fn rinnovo_chiave_di_gruppo() {
    let mut w = joined(Fake::new());
    let mut out = [0u8; 1514];
    let all = [0xff; 6];
    let body = [0xaa, 0xaa, 3, 0, 0, 0, 8, 6, 1, 2];
    fake(&mut w).data(all, [8; 6], &body);
    assert_eq!(w.recv(&mut out), Some(16));
    // Due rinnovi: la seconda volta torna il numero 1, con una chiave nuova e i numeri da capo.
    for (i, (id, slot, flags)) in [(2, 2, 0x420a), (1, 1, 0x410a)].into_iter().enumerate() {
        let new = Gtk { id, key: [0x55 + id; 16] };
        let f = fake(&mut w);
        let mut m = [0u8; 256];
        let k = ap::group1(&mut m, 9 + i as u64, f.ap.ptk.as_ref().unwrap(), &new);
        f.data(OWN, AP, &[&[0xaa, 0xaa, 3, 0, 0, 0, 0x88, 0x8e], &m[..k]].concat());
        f.ap.got.clear();
        assert_eq!(w.recv(&mut out), None);
        let f = fake(&mut w);
        assert_eq!(f.keys.last(), Some(&(slot, flags, new.key)));
        assert_eq!(f.ap.got[0][1], 0x41, "conferma cifrata");
        (f.ap.gtk, f.pn_group) = (new, 0);
        f.data(all, [8; 6], &body);
        assert_eq!(w.recv(&mut out), Some(16));
    }
    clean(&mut w);
}

#[test]
fn rete_aperta_e_perdita() {
    let mut f = Fake::new();
    f.ap.password = b"";
    let mut w = joined(f);
    let mut out = [0u8; 1514];
    assert!(fake(&mut w).keys.is_empty());
    assert!(w.send(&[&[9; 6], &OWN[..], &[8, 0], &[1; 60]].concat()));
    assert_eq!(fake(&mut w).ap.got.last().unwrap()[1], 1, "in chiaro");
    // Pochi beacon persi: si resta; troppi: rete persa.
    fake(&mut w).notify(1, 0xa2, &[0, 0, 0, 0, 5, 0, 0, 0, 5, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!((w.recv(&mut out), w.link()), (None, true));
    fake(&mut w).notify(1, 0xa2, &[0, 0, 0, 0, 25, 0, 0, 0, 25, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!((w.recv(&mut out), w.link()), (None, false));
    // Ci si ricollega ripartendo da un firmware pulito.
    w.connect(b"Casa", b"", [6; 96]).unwrap();
    assert!(w.link());
    assert_eq!(fake(&mut w).boots, 2);
    // Addio dell'AP.
    let bye = fake(&mut w).frame([0xc0, 0], OWN, AP, &[7, 0]);
    fake(&mut w).air(&bye, None);
    fake(&mut w).notify(0, 0x99, &[]);
    assert_eq!((w.recv(&mut out), w.link()), (None, false));
    clean(&mut w);
}

#[test]
fn collegamenti_falliti() {
    let mut w = start(Fake::new()).unwrap();
    assert_eq!(w.connect(b"Altra", b"x", [1; 96]).err(), Some(Error::NotFound));
    // Password sbagliata: l'AP non risponde al messaggio 2.
    assert_eq!(w.connect(b"Casa", b"sbagliata", [1; 96]).err(), Some(Error::Timeout));
    assert_eq!(fake(&mut w).ap.got.last().unwrap()[0], 0xc0, "saluta l'AP");
    // Poi quella giusta, sulla stessa scheda.
    w.connect(b"Casa", b"una password", [2; 96]).unwrap();
    assert!(w.link());
    clean(&mut w);
    // AP muto: richiede l'autenticazione, poi si arrende.
    let mut f = Fake::new();
    f.ap.mute = true;
    let mut w = start(f).unwrap();
    assert_eq!(w.connect(b"Casa", b"una password", [1; 96]).err(), Some(Error::Timeout));
    let n = fake(&mut w).ap.got.iter().filter(|f| f[0] == 0xb0).count();
    assert!((8..=13).contains(&n), "{n} richieste in 6 s");
    let s = fake(&mut w).cmds.iter().filter(|c| (c.0, c.1) == (3, 5)).count();
    assert!((6..=8).contains(&s), "radio riservata di nuovo a ogni scadenza: {s}");
}

#[test]
fn firmware_guasto() {
    let mut f = Fake::new();
    f.no_alive = true;
    assert_eq!(start(f).err(), Some(Error::NoAlive));
    let mut f = Fake::new();
    f.regs.insert(regs::GP_CNTRL, 0);
    assert_eq!(start(f).err(), Some(Error::RadioOff));
    let mut f = Fake::new();
    f.regs.insert(regs::HW_REV, u32::MAX);
    assert_eq!(start(f).err(), Some(Error::Silent));
    // Comando rifiutato a metà collegamento: errore pulito e scheda riutilizzabile.
    let mut f = Fake::new();
    f.refuse = Some(0x18);
    let mut w = start(f).unwrap();
    assert_eq!(w.connect(b"Casa", b"una password", [1; 96]).err(), Some(Error::Refused(0x18)));
    fake(&mut w).refuse = None;
    w.connect(b"Casa", b"una password", [1; 96]).unwrap();
    // Il firmware cade: niente più rete, il prossimo collegamento lo ricarica.
    fake(&mut w).regs.insert(regs::INT, regs::INT_ERR);
    fake(&mut w).now += 200_000;
    let mut out = [0u8; 1514];
    assert_eq!((w.recv(&mut out), w.link(), w.send(&[0; 60])), (None, false, false));
    fake(&mut w).regs.insert(regs::INT, 0);
    let p = &mut fake(&mut w).ap;
    (p.ptk, p.repeat_m3) = (None, 1);
    w.connect(b"Casa", b"una password", [3; 96]).unwrap();
    // Buffer mai concesso: ci si ferma, niente letture a caso.
    fake(&mut w).wrong_vid = true;
    fake(&mut w).notify(0, 0x99, &[1, 2, 3, 4]);
    assert_eq!((w.recv(&mut out), w.link()), (None, false));
    clean(&mut w);
}

#[test]
fn corazza() {
    let mut c = Cage::new(Fake::new(), regs::POLICY);
    c.w32(regs::CTXT_INFO_BA, 0x1000);
    assert!(c.stopped(), "informazioni di contesto fuori dalla zona");
    let mut c = Cage::new(Fake::new(), regs::POLICY);
    c.w32(regs::PRPH_WADDR, regs::window(0xa0_0000));
    assert!(c.stopped(), "registro interno fuori elenco");
}

#[test]
fn file_firmware() {
    use haiku_iwl::fw::Image;
    let f = firmware();
    let i = Image::parse(&f).unwrap();
    assert_eq!((i.version, i.pages), (77, 1 + 2 + 3 + 1 + 2));
    for n in 0..f.len() {
        let _ = Image::parse(&f[..n]);
    }
    let mut b = f.clone();
    b[4] ^= 1;
    assert!(Image::parse(&b).is_none());
    // File veri della cartella firmware/, se ci sono: devono stare nella zona DMA.
    for n in ["cc-a0-77", "QuZ-a0-hr-b0-77"] {
        let p = format!("{}/../firmware/iwlwifi/iwlwifi-{n}.ucode", env!("CARGO_MANIFEST_DIR"));
        let b = std::fs::read(&p).expect(&p);
        let i = Image::parse(&b).unwrap();
        assert!(i.pages > 300 && (53 + 96 + i.pages) * 4096 <= haiku_iwl::DMA_LEN, "{n}: {} pagine", i.pages);
        assert_eq!((i.phy >> 16 & 15, i.phy >> 20 & 15), (3, 3), "{n}: due antenne");
    }
}
