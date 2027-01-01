//! Il driver contro la scheda finta, sempre dentro la corazza dei registri.
mod common;
use common::{firmware, firmware3, firmware4, firmware72, pnvm, Fake, AP, OWN};
use haiku_iwl::chip::{dma_len, Chip, Unsupported};
use haiku_iwl::{identify, regs, Error, Iwl};
use haiku_nicdrv::cage::Cage;
use haiku_nicdrv::{Hw, Nic};
use haiku_wifi::wpa::{ap, Gtk};

type Card = Iwl<'static, Cage<Fake>>;

fn start(f: Fake) -> Result<Card, Error> {
    let (gen3, old, bz, rev) = (f.gen3, f.old, f.bz, f.regs[&regs::HW_REV]);
    let mut hw = Cage::new(f, regs::POLICY);
    let chip = identify(&mut hw, if bz { if rev >> 4 == 0x47 { 0x272b } else { 0xa840 } } else if old { 0x51f0 } else if gen3 { 0x2725 } else { 0x2723 })?;
    let (file, radio) = if bz { (firmware4(), pnvm()) } else if old { (firmware72(), pnvm()) } else if gen3 { (firmware3(), pnvm()) } else { (firmware(), vec![]) };
    Iwl::start(hw, chip, file.leak(), radio.leak())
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
    let c = Chip::detect(0x2725, 0x420, 0x10d << 12).unwrap();
    assert_eq!((c.name, c.fw, c.pnvm, c.gen3), ("AX210", "iwlwifi-ty-a0-gf-a0-77.ucode", Some("iwlwifi-ty-a0-gf-a0.pnvm"), true));
    assert_eq!(Chip::detect(0x2725, 0x420, 0x10a << 12), Err(Unsupported::Radio(0x10a)));
    let c = Chip::detect(0x51f0, 0x370, 0x10d << 12).unwrap();
    assert_eq!((c.name, c.fw, c.pnvm, c.gen3, c.xtal, c.ltr), ("AX211", "iwlwifi-so-a0-gf-a0-72.ucode", Some("iwlwifi-so-a0-gf-a0.pnvm"), true, 12000, 2));
    let c = Chip::detect(0x7af0, 0x430, 0x10c << 12).unwrap();
    assert_eq!((c.name, c.fw, c.pnvm, c.gen3), ("AX201", "iwlwifi-so-a0-hr-b0-72.ucode", None, true));
    assert_eq!(Chip::detect(0x51f0, 0x370, 0x1010d << 12), Err(Unsupported::Radio(0x10d)), "AX411: due radio insieme");
    let c = Chip::detect(0x272b, 0x472, 0x112 << 12).unwrap();
    assert_eq!((c.name, c.fw, c.pnvm, c.gen3, c.bz, c.integrated), ("BE200", "iwlwifi-gl-c0-fm-c0-92.ucode", Some("iwlwifi-gl-c0-fm-c0.pnvm"), true, true, false));
    for (d, rev) in [(0xa840, 0x460), (0x7740, 0x4b0), (0x4d40, 0x4b0)] {
        let c = Chip::detect(d, rev, 0x112 << 12).unwrap();
        assert_eq!((c.name, c.fw, c.pnvm, c.integrated, c.ltr), ("BE201", "iwlwifi-bz-b0-fm-c0-93.ucode", Some("iwlwifi-bz-b0-fm-c0.pnvm"), true, 2));
        assert_eq!(Chip::detect(d, rev, 0x113 << 12), Err(Unsupported::Radio(0x113)), "BE211: altro firmware");
    }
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
    wpa2(Fake::new());
    wpa2(Fake::new3());
    wpa2(Fake::new_so());
    wpa2(Fake::new4());
    wpa2(Fake::new_bz());
}
/// La gestione protetta nei comandi STA_CONFIG, in ordine.
fn protected(w: &mut Card) -> Vec<u8> {
    fake(w).cmds.iter().filter(|c| (c.0, c.1) == (3, 10)).map(|c| c.2[36]).collect()
}
fn wpa2(mut f: Fake) {
    f.ap.repeat_m3 = 2; // il primo messaggio 4 si perde
    let mut w = joined(f);
    assert!(w.link());
    let mut out = [0u8; 1514];
    assert_eq!(w.recv(&mut out), None);
    // Chiavi: una di coppia e una di gruppo, mai rimesse per il messaggio 3 ripetuto.
    let tk = fake(&mut w).ap.ptk.as_ref().unwrap().tk;
    let bz = fake(&mut w).bz;
    assert_eq!(fake(&mut w).keys, if bz { [(0, 2, tk), (1, 0x42, [0x77; 16])] } else { [(0, 0x0a, tk), (1, 0x410a, [0x77; 16])] });
    if bz {
        assert_eq!(protected(&mut w), [1, 1, 0], "gestione protetta finché non si sa che l'AP non la usa");
    }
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
    wpa3(Fake::new());
    wpa3(Fake::new4());
}
fn wpa3(mut f: Fake) {
    let bz = f.bz;
    f.ap.wpa3 = true;
    let mut w = joined(f);
    let mut out = [0u8; 1514];
    let f = fake(&mut w);
    let tk = f.ap.ptk.as_ref().unwrap().tk;
    assert_eq!(f.keys[0], (0, if bz { 0x22 } else { 0x800a }, tk), "chiave di coppia anche per la gestione");
    assert!(protected(&mut w).iter().all(|m| *m == 1));
    let f = fake(&mut w);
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
    scarta(Fake::new());
    scarta(Fake::new3());
    scarta(Fake::new4());
}
fn scarta(f: Fake) {
    let mut w = joined(f);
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
    molte(Fake::new());
    molte(Fake::new3());
    molte(Fake::new4());
}
fn molte(mut f: Fake) {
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
    let n = (0..300).filter(|_| w.send(&e)).count();
    assert_eq!(n, 254);
    // Esito con un indice mai mandato: non libera niente.
    let mut r = [0u8; 48];
    (r[36], r[40], r[44]) = (2, 1, fake(&mut w).queues[1].read.wrapping_add(255) as u8);
    fake(&mut w).notify(1, 0x1c, &r);
    assert_eq!(w.recv(&mut out), None);
    assert!(!w.send(&e));
    // Quello vero ne libera uno.
    r[44] = fake(&mut w).queues[1].read.wrapping_add(1) as u8;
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
    rinnovo(Fake::new());
    rinnovo(Fake::new4());
}
fn rinnovo(f: Fake) {
    let bz = f.bz;
    let mut w = joined(f);
    let mut out = [0u8; 1514];
    let all = [0xff; 6];
    let body = [0xaa, 0xaa, 3, 0, 0, 0, 8, 6, 1, 2];
    fake(&mut w).data(all, [8; 6], &body);
    assert_eq!(w.recv(&mut out), Some(16));
    // Due rinnovi: la seconda volta torna il numero 1, con una chiave nuova e i numeri da capo.
    for (i, (id, slot, flags)) in [(2, 2, 0x420a), (1, 1, 0x410a)].into_iter().enumerate() {
        let new = Gtk { id, key: [0x55 + id; 16], rsc: 3 };
        let f = fake(&mut w);
        let mut m = [0u8; 256];
        let k = ap::group1(&mut m, 9 + i as u64, f.ap.ptk.as_ref().unwrap(), &new);
        f.data(OWN, AP, &[&[0xaa, 0xaa, 3, 0, 0, 0, 0x88, 0x8e], &m[..k]].concat());
        f.ap.got.clear();
        assert_eq!(w.recv(&mut out), None);
        let f = fake(&mut w);
        assert_eq!(f.keys.last(), Some(&if bz { (id, 0x42, new.key) } else { (slot, flags, new.key) }));
        assert_eq!(f.ap.got[0][1], 0x41, "conferma cifrata");
        // Il numero 3 l'AP dice di averlo già usato: chi lo ripete non passa.
        (f.ap.gtk, f.pn_group) = (new, 2);
        f.data(all, [8; 6], &body);
        assert_eq!(w.recv(&mut out), None);
        fake(&mut w).data(all, [8; 6], &body);
        assert_eq!(w.recv(&mut out), Some(16));
    }
    clean(&mut w);
}

#[test]
fn rete_aperta_e_perdita() {
    aperta(Fake::new());
    aperta(Fake::new4());
}
fn aperta(mut f: Fake) {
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
fn ax210_dati_della_radio() {
    let mut w = start(Fake::new3()).unwrap();
    let f = fake(&mut w);
    assert_eq!(f.radio, Some([vec![2; 1657], vec![0x12; 12000]].concat()), "quelli della sua radio");
    assert_eq!((f.fw_sections, w.scan().unwrap().iter().count()), (7, 2));
    clean(&mut w);
    // Dotazione assente dal file: il firmware aspetta comunque il campanello.
    let mut f = Fake::new3();
    f.sku = [99, 0, 0];
    assert_eq!(fake(&mut start(f).unwrap()).radio, None);
    // Dotazione zero: niente campanello.
    let mut f = Fake::new3();
    f.sku = [0; 3];
    let mut w = start(f).unwrap();
    assert!(!fake(&mut w).prph.contains_key(&regs::window3(regs::prph::DOORBELL)));
    // Senza caricatore nel file non si parte.
    let mut hw = Cage::new(Fake::new3(), regs::POLICY);
    let chip = identify(&mut hw, 0x2725).unwrap();
    assert_eq!(Iwl::start(hw, chip, firmware().leak(), &[]).err(), Some(Error::Firmware));
}

#[test]
fn be200_avvio() {
    let mut w = start(Fake::new4()).unwrap();
    assert_eq!((w.mac(), w.chip().name, w.channels().len()), (OWN, "BE200", 41));
    assert_eq!(fake(&mut w).radio, Some([vec![4; 1657], vec![0x14; 12000]].concat()), "a pezzi, quelli della sua radio");
    assert_eq!(w.scan().unwrap().iter().count(), 2);
    clean(&mut w);
    w.stop();
    assert_eq!(fake(&mut w).regs[&regs::GP_CNTRL] & (regs::BZ_INIT | regs::BZ_ACCESS_REQ), 0, "spenta");
    clean(&mut w);
    let mut f = Fake::new4();
    f.no_alive = true;
    assert_eq!(start(f).err(), Some(Error::NoAlive));
    // Comando rifiutato col firmware che cade: il prossimo collegamento lo ricarica.
    let mut w = joined(Fake::new_bz());
    fake(&mut w).regs.insert(regs::INT, regs::INT_ERR);
    fake(&mut w).now += 200_000;
    assert_eq!((w.recv(&mut [0; 1514]), w.link()), (None, false));
    fake(&mut w).regs.insert(regs::INT, 0);
    let p = &mut fake(&mut w).ap;
    (p.ptk, p.repeat_m3) = (None, 1);
    w.connect(b"Casa", b"una password", [3; 96]).unwrap();
    assert_eq!(fake(&mut w).boots, 2);
    clean(&mut w);
}

#[test]
fn ax210_guasti() {
    guasti(Fake::new3());
    guasti(Fake::new4());
}
fn guasti(f: Fake) {
    // Un pacchetto su due buffer si butta, quello dopo no.
    let mut w = joined(f);
    let mut out = [0u8; 1514];
    let ok = [&[0xaa, 0xaa, 3, 0, 0, 0, 8, 0][..], &[7; 28]].concat();
    fake(&mut w).long();
    fake(&mut w).data(OWN, [8; 6], &ok);
    assert!(w.recv(&mut out).is_some());
    assert!(w.recv(&mut out).is_none() && w.link());
    // Rete persa e ripresa con un firmware ricaricato.
    fake(&mut w).notify(1, 0xa2, &[0, 0, 0, 0, 25, 0, 0, 0, 25, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!((w.recv(&mut out), w.link()), (None, false));
    let p = &mut fake(&mut w).ap;
    (p.ptk, p.repeat_m3) = (None, 1);
    w.connect(b"Casa", b"una password", [3; 96]).unwrap();
    assert_eq!(fake(&mut w).boots, 2);
    clean(&mut w);
    fake(&mut w).wrong_vid = true;
    fake(&mut w).notify(0, 0x99, &[1, 2, 3, 4]);
    assert_eq!((w.recv(&mut out), w.link()), (None, false));
    let mut f = Fake::new3();
    f.no_alive = true;
    assert_eq!(start(f).err(), Some(Error::NoAlive));
}

#[test]
fn corazza() {
    for (r, v) in [(regs::CTXT_ADDR, 0x1000), (regs::LOADER_ADDR, common::BASE as u32 + (4 << 20) - 0x4000), (regs::LOADER_SIZE, 0x8000)] {
        let mut c = Cage::new(Fake::new3(), regs::POLICY);
        c.w32(r, v);
        assert!(c.stopped(), "{r:#x} = {v:#x}");
    }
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
    for (n, fixed, id) in [("cc-a0-77", 236 + 256, 0x2723), ("QuZ-a0-hr-b0-77", 236 + 256, 0x02f0), ("Qu-b0-hr-b0-77", 236 + 256, 0x02f0), ("Qu-c0-hr-b0-77", 236 + 256, 0x02f0), ("ty-a0-gf-a0-77", 271 + 256, 0x2725), ("so-a0-gf-a0-72", 271 + 256, 0x51f0), ("so-a0-hr-b0-72", 271 + 256, 0x51f0), ("gl-c0-fm-c0-92", 271 + 256, 0x272b), ("bz-b0-fm-c0-93", 271 + 256, 0xa840)] {
        let p = format!("{}/../firmware/iwlwifi/iwlwifi-{n}.ucode", env!("CARGO_MANIFEST_DIR"));
        let b = std::fs::read(&p).expect(&p);
        let i = Image::parse(&b).unwrap();
        assert!(i.pages > 300 && (fixed + i.pages) * 4096 <= dma_len(id), "{n}: {} pagine", i.pages);
        assert_eq!((i.phy >> 16 & 15, i.phy >> 20 & 15), (3, 3), "{n}: due antenne");
        let bz = [0x272b, 0xa840].contains(&id);
        let gen3 = bz || [0x2725, 0x51f0].contains(&id);
        assert_eq!((i.capable(32), i.capable(114)), (bz, bz), "{n}: dati della radio a pezzi, gestione protetta");
        assert!(!bz || i.loader.len() <= 4 * 4096);
        assert_eq!(i.loader.is_empty(), !gen3, "{n}");
        // Le forme dei comandi che il driver sa scrivere.
        let (queue, groups) = (i.version((5, 0x17)), i.version((5, 0x16)));
        if bz {
            let v = [(3, 8), (3, 9), (3, 10), (5, 0x18), (0, 0x0d), (0, 8), (5, 0x0f), (3, 5)].map(|c| i.version(c));
            assert_eq!(v, [Some(2), Some(2), None, Some(1), Some(17), Some(5), Some(4), Some(2)], "{n}");
        }
        assert_eq!((queue, groups), if n.ends_with("72") { (None, Some(1)) } else { (Some(3), Some(2)) }, "{n}");
    }
    // Dati della radio: le quattro dotazioni del file vero, due pezzi l'una.
    let p = format!("{}/../firmware/iwlwifi/iwlwifi-ty-a0-gf-a0.pnvm", env!("CARGO_MANIFEST_DIR"));
    let b = std::fs::read(&p).expect(&p);
    for s in [0x0610d0, 0x0510d0, 0x4510d0, 0x4610d0] {
        let [x, y] = haiku_iwl::fw::pnvm(&b, [s, 0, 0], 0x42, 0x10d).unwrap();
        assert!(x.len() == 1656 && (11996..=12048).contains(&y.len()), "{s:#x}: {} {}", x.len(), y.len());
    }
    // Quello della AX211: quattro dotazioni, per i due MAC So.
    let p = format!("{}/../firmware/iwlwifi/iwlwifi-so-a0-gf-a0.pnvm", env!("CARGO_MANIFEST_DIR"));
    let so = std::fs::read(&p).expect(&p);
    for (s, mac) in [([0x0610d1, 0, 0], 0x37), ([0x0610d1, 3, 0], 0x43), ([0x0a10d1, 0, 0], 0x37), ([0x0510d1, 0, 0], 0x43)] {
        let [x, y] = haiku_iwl::fw::pnvm(&so, s, mac, 0x10d).unwrap();
        assert!(x.len() == 1656 && (11984..=12184).contains(&y.len()), "{s:x?}: {} {}", x.len(), y.len());
    }
    // Quelli di BE200 e BE201: il primo pezzo sta in tre pagine, il secondo in otto.
    for (n, macs) in [("gl-c0-fm-c0", &[0x47][..]), ("bz-b0-fm-c0", &[0x46, 0x4b])] {
        let p = format!("{}/../firmware/iwlwifi/iwlwifi-{n}.pnvm", env!("CARGO_MANIFEST_DIR"));
        let b = std::fs::read(&p).expect(&p);
        for mac in macs {
            for s in [[0x051120, 0, 0], [0x061120, 0, 0], [0x051121, 0, 0], [0x061121, 0, 0], [0x0a1121, 0, 0]] {
                let [x, y] = haiku_iwl::fw::pnvm(&b, s, *mac, 0x112).unwrap_or_else(|| panic!("{n} {mac:#x} {s:x?}"));
                assert!(x.len() == 1656 && x.len() + y.len() <= 8 * 4096, "{n} {s:x?}: {}", y.len());
            }
        }
    }
    assert_eq!(haiku_iwl::fw::pnvm(&b, [0x0610d0, 0, 0], 0x42, 0x10a), None);
    assert_eq!(haiku_iwl::fw::pnvm(&b, [0x0610d0, 1, 0], 0x42, 0x10d), None);
    for n in 0..pnvm().len() {
        let _ = haiku_iwl::fw::pnvm(&pnvm()[..n], [7, 0, 0], 0x42, 0x10d);
    }
}

/// Elementi di un AP 802.11ac a due flussi, 80 MHz, sul canale 44.
fn vht() -> Vec<u8> {
    let mut e = vec![45, 26, 0x6f, 1, 3 | 4 << 2, 0xff, 0xff];
    e.resize(28, 0);
    e.extend([61, 22, 44, 5, 1]);
    e.resize(52, 0);
    e.extend([191, 12, 0x30, 1, 0x80, 3, 0xfa, 0xff, 0, 0, 0xfa, 0xff, 0, 0, 192, 5, 1, 42, 0, 0, 0]);
    e.extend([221, 8, 0, 0x50, 0xf2, 2, 1, 1, 0, 0]);
    e
}
fn quick(mut f: Fake, wpa3: bool) -> Card {
    (f.ap.channel, f.ap.fast, f.ap.wpa3, f.group_acks) = (44, vht(), wpa3, true);
    joined(f)
}
/// Trama con priorità 0, numero `sn` e numero di pacchetto `pn`, che porta `n`; `to`: finestra del firmware.
fn qos(w: &mut Card, sn: u16, pn: u64, n: u8, to: Option<u16>) {
    let f = fake(w);
    let mut b = f.frame([0x88, 2], OWN, [8; 6], &[&[0, 0, 0xaa, 0xaa, 3, 0, 0, 0, 8, 0][..], &[n; 40]].concat());
    b[22..24].copy_from_slice(&(sn << 4).to_le_bytes());
    f.reorder = to.map_or(0x7f << 24, |t| t as u32 | (sn as u32) << 12 | 5 << 24);
    f.air(&b, Some((0, pn)));
    f.reorder = 0x7f << 24;
}
/// Quello che esce verso il sistema: il numero dentro ogni trama.
fn drain(w: &mut Card) -> Vec<u8> {
    fake(w).notify(0, 0x99, &[]);
    let mut out = [0u8; 1514];
    std::iter::from_fn(|| w.recv(&mut out).map(|_| out[20])).collect()
}
/// Trama di azione dell'AP sui gruppi.
fn action(w: &mut Card, body: &[u8], pn: Option<u64>) {
    let f = fake(w);
    let b = f.frame([0xd0, 0], OWN, AP, body);
    f.air(&b, pn.map(|p| (0, p)));
}
const OPEN: [u8; 9] = [3, 0, 7, 3, 0x10, 0, 0, 0xe0, 0xff]; // priorità 0, 64 trame, dalla 4094

#[test]
fn ac_a_80_mhz() {
    for (f, wpa3) in [(Fake::new(), false), (Fake::new3(), true), (Fake::new_so(), true), (Fake::new4(), false), (Fake::new_bz(), true)] {
        let bz = f.bz;
        let mut w = quick(f, wpa3);
        let p = *w.plan().unwrap();
        assert_eq!((p.width, p.center, p.streams(), p.top()), (80, 42, 2, 866));
        let f = fake(&mut w);
        let last = |g, c| f.cmds.iter().rfind(|x| (x.0.max(1), x.1) == (g, c)).unwrap().2.clone();
        assert_eq!(last(1, 8)[8..15], [44, 0, 0, 0, 0, 2, 4], "80 MHz, canale appena sopra il centro");
        if bz {
            let s = last(3, 10);
            assert_eq!([28, 36, 40, 48, 56, 60, 64].map(|o| common::le32(&s, o)), [5, wpa3 as u32, 1, 0, 4, 7, 128]);
            let l = last(3, 9);
            assert_eq!([24, 28, 52, 56].map(|o| common::le32(&l, o)), [0x1e, 1, 6, 3], "schede vecchie intorno");
        } else {
            let s = last(1, 0x18);
            assert_eq!(common::le32(&s, 20), 2 << 26 | 1 << 28 | 7 << 19 | 4 << 23);
            assert_eq!(common::le32(&s, 24), 3 << 26 | 3 << 28 | 1 << 17 | 15 << 19 | 7 << 23);
            let m = last(1, 0x28);
            assert_eq!((common::le32(&m, 40), common::le32(&m, 56)), (0x180_0000, 3), "schede vecchie intorno");
        }
        let t = last(5, 0x0f);
        assert_eq!((&t[4..10], &t[12..14], &t[18..20]), (&[2, 2, 3, 7, 3, 0][..], &[0xff, 3][..], &[0xff, 3][..]));
        // La richiesta di associazione porta gli elementi nuovi.
        let a = f.ap.got.iter().find(|g| g[0] == 0).unwrap();
        assert!(a.windows(3).any(|x| x == [45, 26, 0x6f]) && a.windows(3).any(|x| x == [191, 12, 0x30]));
        // Dati a pieno anello, liberati dalle conferme a gruppi.
        let e = [&[9; 6], &OWN[..], &[8, 0], &[1; 1500]].concat();
        for i in 0..600 {
            assert!(w.send(&e), "{i}");
            assert!(drain(&mut w).is_empty());
        }
        assert_eq!(fake(&mut w).ap.got.last().unwrap()[24..], [&[0xaa, 0xaa, 3, 0, 0, 0][..], &e[12..]].concat());
        clean(&mut w);
    }
}

#[test]
fn wifi_6() {
    // Capacità (LDPC, 32 bit di conferme, code da 8 µs), funzionamento (colore 42), attese su invito.
    let ax = [
        &[255, 22, 35, 1, 0x08, 0xa0, 0x08, 0, 0, 4, 0x20, 8, 0x18, 0, 0, 0, 0, 0, 0x40, 0, 0xfa, 0xff, 0xfa, 0xff][..],
        &[255, 7, 36, 0xf4, 0x3f, 0, 0x2a, 0xfc, 0xff, 255, 14, 38, 0, 3, 0xa4, 8, 0x27, 0xa4, 9, 0x42, 0x43, 10, 0x62, 0x32, 11],
    ]
    .concat();
    for (mut f, no_ax) in [(Fake::new(), false), (Fake::new3(), false), (Fake::new_so(), false), (Fake::new3(), true), (Fake::new4(), false), (Fake::new4(), true)] {
        (f.ap.channel, f.ap.fast, f.no_ax) = (44, [vht(), ax.clone()].concat(), no_ax);
        let (gen3, bz) = (f.gen3, f.bz);
        let mut w = joined(f);
        assert_eq!(w.plan().unwrap().top(), if no_ax { 866 } else { 1201 });
        let f = fake(&mut w);
        let find = |g, c| f.cmds.iter().rfind(|x| (x.0.max(1), x.1) == (g, c)).map(|x| x.2.clone());
        // Filtri del MAC col segno di 802.11ax: un campo suo nella BE200.
        let mac = if bz { find(3, 8).map(|m| common::le32(&m, 20) | (m[24] as u32) << 14) } else { find(1, 0x28).map(|m| common::le32(&m, 52)) }.unwrap();
        let asked = f.ap.got.iter().find(|g| g[0] == 0).unwrap().clone();
        let ours = asked.windows(3).position(|x| x == [255, 22, 35]);
        if no_ax {
            assert_eq!((find(5, 7), mac, ours), (None, 4, None));
            assert!(!bz || common::le32(&find(3, 9).unwrap(), 24) & 0x20 == 0);
            continue;
        }
        let (h, at) = if bz { (find(3, 9).unwrap(), 104) } else { (find(5, 7).unwrap(), 48) };
        if bz {
            let s = find(3, 10).unwrap();
            assert_eq!((common::le32(&s, 48), &s[72..92]), (1, &[[0, 7].repeat(4), vec![7, 7]].concat().repeat(2)[..]));
            assert_eq!((h[100], h[165], common::le16(&h, 146)), (4, 0x2a, 1023));
            assert_eq!([24, 148, 152].map(|o| common::le32(&h, o)), [0x3e, 2, 2]);
        } else {
            assert_eq!((h[..2].to_vec(), common::le32(&h, 4)), (vec![0, 8], 1 << 7 | 1 << 8 | 1 << 11 | 1 << 12 | 1 << 13));
            assert_eq!((&h[24..40], &h[40..44]), (&[0, 7].repeat(8)[..], &[0x2a, 4, 0xff, 3][..]));
        }
        let w16 = |o: usize| u16::from_le_bytes([h[at + o], h[at + o + 1]]);
        assert_eq!([0, 2, 4, 6, 8, 10, 12, 14].map(w16), [4, 10, 7, 9, 4, 10, 3, 8], "prima BK, poi BE");
        let t = find(5, 0x0f).unwrap();
        assert_eq!((&t[4..10], &t[12..14], &t[18..20]), (&[2, 3, 3, 0, 0xb, 0][..], &[0xff, 0xf][..], &[0xff, 0xf][..]));
        assert_eq!(mac, 4 | 1 << 14);
        let e = &asked[ours.unwrap() + 3..][..17];
        assert_eq!((e[0], e[6], e[8] >> 6, e[15] & 0xc), (0, 4, gen3 as u8, if gen3 { 0xc } else { 0 }), "senza campo di controllo, 80 MHz");
        clean(&mut w);
    }
}

#[test]
fn gruppi_e_riordino() {
    for (f, wpa3) in [(Fake::new(), false), (Fake::new3(), true), (Fake::new_so(), true), (Fake::new4(), true)] {
        let mut w = quick(f, wpa3);
        let pn = wpa3.then_some(900);
        action(&mut w, &OPEN, pn);
        assert_eq!(drain(&mut w), []);
        let r = fake(&mut w).ap.got.last().unwrap().clone();
        assert_eq!((r[0], r[1] & 0x40 != 0, &r[24..]), (0xd0, wpa3, &[3, 1, 7, 0, 0, 2, 0x10, 0, 0][..]));
        assert_eq!(fake(&mut w).windows, [0]);
        // Fuori ordine, attraverso il giro dei numeri: i numeri di pacchetto tornano in fila.
        for (sn, p) in [(4095, 2), (1, 4), (0, 3), (4094, 1)] {
            qos(&mut w, sn, p, p as u8, Some(4094));
        }
        assert_eq!(drain(&mut w), [1, 2, 3, 4]);
        // Ripetuta con numero di sequenza vecchio, e una vecchia rimandata con un numero di sequenza nuovo.
        qos(&mut w, 1, 4, 4, Some(2));
        qos(&mut w, 2, 4, 4, Some(3));
        assert_eq!(drain(&mut w), []);
        // Una falsa in chiaro non prende il posto di quella vera.
        let f = fake(&mut w);
        let mut b = f.frame([0x88, 2], OWN, [8; 6], &[&[0, 0, 0xaa, 0xaa, 3, 0, 0, 0, 8, 0][..], &[9; 40]].concat());
        for sn in [60u16, 3] {
            b[22..24].copy_from_slice(&(sn << 4).to_le_bytes());
            f.air(&b, None);
        }
        assert_eq!(drain(&mut w), []);
        // Ne manca una: la scheda dice di non aspettarla, con la trama dopo o con un avviso.
        qos(&mut w, 4, 6, 6, Some(3));
        assert_eq!(drain(&mut w), []);
        qos(&mut w, 5, 7, 7, Some(6));
        assert_eq!(drain(&mut w), [6, 7]);
        qos(&mut w, 8, 10, 10, Some(6));
        fake(&mut w).notify(1, 0xc3, &[5, 0, 9, 0]);
        assert_eq!(drain(&mut w), [10]);
        qos(&mut w, 11, 13, 13, Some(9));
        fake(&mut w).notify(1, 0xc2, &[0, 0, 0, 0, 12, 0xb0, 0, 5]);
        assert_eq!(drain(&mut w), [13]);
        // Un avviso per una finestra mai aperta non conta.
        qos(&mut w, 13, 15, 15, Some(12));
        fake(&mut w).notify(1, 0xc3, &[9, 0, 50, 0]);
        assert_eq!(drain(&mut w), []);
        fake(&mut w).now += 101_000;
        assert_eq!(drain(&mut w), [15], "attesa finita");
        // Più pacchetti in una trama: rifiutati nella risposta, quindi non validi.
        let f = fake(&mut w);
        let b = f.frame([0x88, 2], OWN, [8; 6], &[&[0x80, 0][..], &[1; 80]].concat());
        f.air(&b, Some((0, 50)));
        assert_eq!(drain(&mut w), []);
        // Chiusura: in chiaro con WPA3 non vale.
        if wpa3 {
            action(&mut w, &[3, 2, 0, 8, 1, 0], None);
            assert_eq!((drain(&mut w), fake(&mut w).windows.len()), (vec![], 1));
        }
        action(&mut w, &[3, 2, 0, 8, 1, 0], wpa3.then_some(901));
        assert_eq!(drain(&mut w), []);
        assert!(fake(&mut w).windows.is_empty());
        qos(&mut w, 700, 60, 60, None);
        assert_eq!(drain(&mut w), [60]);
        clean(&mut w);
    }
}

#[test]
fn ac_nei_limiti_del_paese() {
    // Un AP senza elementi nuovi resta a 802.11g, e una richiesta di gruppi non ha effetto.
    let mut w = joined(Fake::new());
    assert_eq!(w.plan().unwrap().top(), 54);
    action(&mut w, &OPEN, None);
    assert_eq!((drain(&mut w), fake(&mut w).windows.len()), (vec![], 0));
    clean(&mut w);
}
