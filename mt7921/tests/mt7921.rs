//! Il driver contro la scheda finta, sempre dentro la corazza dei registri.
mod common;
use common::{le16, le32, patch, ram, ram_for, Fake, AP, OWN, SNAP};
use haiku_mt7921::{fw, regs, Error, Model, Mt};
use haiku_nicdrv::cage::Cage;
use haiku_nicdrv::{Hw, Nic};
use haiku_wifi::wpa::{ap, Gtk};

type Card = Mt<'static, Cage<Fake>>;

std::thread_local!(static CHIP: std::cell::Cell<u32> = const { std::cell::Cell::new(0x7922) });
/// La stessa prova su una scheda di ogni generazione.
fn both(f: impl Fn()) {
    for c in [0x7922, 0x7925] {
        CHIP.set(c);
        f();
    }
}
fn new() -> Fake {
    Fake::new(CHIP.get())
}
fn start(f: Fake) -> Result<Card, Error> {
    let m = match f.chip {
        0x7922 => Model::Mt7922,
        0x7902 => Model::Mt7902,
        0x7925 => Model::Mt7925,
        _ => Model::Mt7921,
    };
    let ram = ram_for(f.chip).leak();
    Mt::start(Cage::new(f, m.registers().1), m, patch().leak(), ram)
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
    assert_eq!(fake(w).lost, 0);
}
fn snap(kind: [u8; 2], n: u8, len: usize) -> Vec<u8> {
    [&SNAP[..], &kind, &vec![n; len]].concat()
}

#[test]
fn schede() {
    use haiku_mt7921::known;
    assert_eq!((known(0x14c3, 0x7961), known(0x14c3, 0x0608)), (Some(Model::Mt7921), Some(Model::Mt7921)));
    assert_eq!((known(0x14c3, 0x7922), known(0x0b48, 0x7922), known(0x14c3, 0x0616)), (Some(Model::Mt7922), Some(Model::Mt7922), Some(Model::Mt7922)));
    assert_eq!((known(0x14c3, 0x7920), known(0x14c3, 0x7902)), (Some(Model::Mt7920), Some(Model::Mt7902)));
    assert_eq!((known(0x14c3, 0x7925), known(0x14c3, 0x0717), known(0x14c3, 0x7927), known(0x8086, 0x7961)), (Some(Model::Mt7925), Some(Model::Mt7925), None, None));
}

#[test]
fn avvio_e_scansione() {
    both(prova_avvio_e_scansione);
}
fn prova_avvio_e_scansione() {
    let mut w = start(new()).unwrap();
    assert_eq!((w.mac(), w.about()), (OWN, (if CHIP.get() == 0x7925 { Model::Mt7925 } else { Model::Mt7922 }, 2)));
    // Ogni pezzo dei due file al suo posto, col suo modo.
    let (p, r) = (patch(), ram_for(CHIP.get()));
    let want: Vec<_> = (0..2).map(|i| fw::patch(&p, i).unwrap()).chain(fw::Image::parse(&r).unwrap().parts()).map(|x| (x.addr, x.mode, x.data.to_vec())).collect();
    assert_eq!(want.iter().map(|x| (x.0, x.1)).collect::<Vec<_>>(), [(0x900000, 0x8000_0049), (0x1234_0000, 0x8000_000b), (0x91b000, 0x8000_0049), (0x20000, 0x8000_0009)]);
    assert_eq!(fake(&mut w).loaded, want);
    // I limiti del mondo intero, per questo montaggio.
    let sent: Vec<_> = fake(&mut w).cmds.iter().filter(|c| c.cid == 0x5c).map(|c| (c.body[4], c.body[10], c.body[76..].to_vec())).collect();
    if CHIP.get() == 0x7925 {
        let sent: Vec<_> = fake(&mut w).cmds.iter().filter(|c| c.cid == 0x2c && c.body[4] == 3).map(|c| (c.body[12], c.body[8], c.body[18], c.body[84..].to_vec())).collect();
        assert_eq!(sent, [(0, 2, b'0', vec![3; 31]), (0, 2, b'0', vec![1; 20]), (1, 2, b'0', vec![4; 12])]);
    } else {
        assert_eq!(sent, [(0, b'0', vec![3; 31]), (1, b'0', vec![4; 12])]);
    }
    let n = w.scan().unwrap();
    let got: Vec<_> = n.iter().map(|b| (b.ssid().to_vec(), b.channel, b.rssi)).collect();
    assert_eq!(got.len(), 2);
    assert!(got.contains(&(b"Casa".to_vec(), 36, -50)), "{got:?}");
    assert!(!w.link());
    clean(&mut w);
}

#[test]
fn wpa2_fino_ai_dati() {
    for chip in [0x7922, 0x7961, 0x7902, 0x7925] {
        let mut f = Fake::new(chip);
        f.ap.repeat_m3 = 2; // il primo messaggio 4 si perde
        let mut w = joined(f);
        assert!(w.link());
        let mut out = [0u8; 1514];
        assert_eq!(w.recv(&mut out), None);
        // Chiavi: una di coppia e una di gruppo, mai rimesse per il messaggio 3 ripetuto.
        let tk = fake(&mut w).ap.ptk.as_ref().unwrap().tk;
        assert_eq!(fake(&mut w).keys, [(1, 0, tk), (19, 1, [0x77; 16])]);
        // Uscita: Ethernet → 802.11 cifrata dalla scheda.
        let e = [&AP[..3], &[9, 9, 9], &OWN, &[8, 0], &[0x45; 100]].concat();
        fake(&mut w).ap.got.clear();
        assert!(w.send(&e));
        let t = fake(&mut w).ap.got[0].clone();
        assert_eq!((t[0], t[1]), (0x08, 0x41));
        assert_eq!((&t[16..22], &t[32..]), (&e[..6], &e[14..]));
        // Entrata: diretta e a tutti.
        for to in [OWN, [0xff; 6]] {
            fake(&mut w).data(to, [8; 6], &snap([8, 6], 7, 28));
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
    both(prova_wpa3_e_gestione_protetta);
}
fn prova_wpa3_e_gestione_protetta() {
    let mut f = new();
    f.ap.wpa3 = true;
    let mut w = joined(f);
    let mut out = [0u8; 1514];
    // Un addio in chiaro è falso; quello cifrato vale.
    let f = fake(&mut w);
    let bye = f.frame([0xc0, 0], OWN, AP, &[7, 0]);
    f.air(&bye, None);
    assert_eq!((w.recv(&mut out), w.link()), (None, true));
    fake(&mut w).air(&bye, Some((0, 70)));
    assert_eq!((w.recv(&mut out), w.link()), (None, false));
    // L'addio nostro è cifrato, e dopo la scheda torna senza rete.
    let p = &mut fake(&mut w).ap;
    (p.ptk, p.repeat_m3) = (None, 1);
    w.connect(b"Casa", b"una password", [7; 96]).unwrap();
    w.leave();
    let f = fake(&mut w);
    let last = f.ap.got.last().unwrap();
    assert_eq!((last[0], last[1]), (0xc0, 0x40));
    assert!(!f.associated && f.boots == 1);
    clean(&mut w);
}

#[test]
fn trame_da_scartare() {
    both(prova_trame_da_scartare);
}
fn prova_trame_da_scartare() {
    let mut w = joined(new());
    let mut out = [0u8; 1514];
    let ok = snap([8, 0], 7, 28);
    let f = fake(&mut w);
    f.data(OWN, [8; 6], &ok);
    // Ripetuta (stesso numero), in chiaro, da un altro AP, nostra di ritorno, senza SNAP, corta.
    let d = f.frame([0x08, 2], OWN, [8; 6], &ok);
    f.air(&d, Some((0, f.pn)));
    f.air(&d, None);
    f.data([0xff; 6], OWN, &ok);
    f.data(OWN, [8; 6], &[1; 30]);
    f.data(OWN, [8; 6], &SNAP[..3]);
    // Diretta a un altro; frammento; tipo Ethernet che è una lunghezza.
    let mut other = d.clone();
    other[4] ^= 4;
    f.air(&other, Some((0, 80)));
    let mut frag = d.clone();
    frag[1] |= 4;
    f.air(&frag, Some((0, 90)));
    f.air(&f.frame([0x08, 2], OWN, [8; 6], &snap([0, 60], 7, 60)), Some((0, 91)));
    // Un indirizzo che è l'inizio di un pacchetto: attacco ai pacchetti riuniti.
    let mut fake_to = d.clone();
    fake_to[4..10].copy_from_slice(&SNAP);
    f.air(&fake_to, Some((0, 92)));
    // Firma o codice di controllo sbagliati, traduzione fallita, cifrario diverso, tipo non gestito.
    let old = [(1, 25), (1, 26), (1, 27), (1, 28), (1, 24), (1, 16), (2, 23), (2, 24), (2, 25), (2, 27)];
    let new = [(3, 24), (1, 25), (1, 26), (1, 24), (1, 23), (2, 16), (2, 23), (2, 24), (2, 25), (2, 27)];
    for (i, bit) in if CHIP.get() == 0x7925 { new } else { old } {
        f.flaw = [0; 5];
        f.flaw[i] = 1 << bit;
        f.air(&d, Some((0, 93)));
    }
    f.flaw = [0; 5];
    // Lunghezze false.
    f.put(2, &[&(2u32 << 27 | 0xffff).to_le_bytes()[..], &[0xff; 60]].concat());
    f.put(2, &[&(2u32 << 27 | 24).to_le_bytes()[..], &[0xff; 20]].concat());
    f.put(2, &[1; 10]);
    f.put(1, &[&(7u32 << 27 | 30).to_le_bytes()[..], &[0xff; 26]].concat());
    // Un pacchetto su due posti si butta, quello dopo no.
    f.put(2, &[&(2u32 << 27 | 3000).to_le_bytes()[..], &[0; 2996]].concat());
    f.pn = 100;
    f.data(OWN, [8; 6], &ok);
    assert!(w.recv(&mut out).is_some() && w.recv(&mut out).is_some());
    assert_eq!(w.recv(&mut out), None);
    assert!(w.link());
    clean(&mut w);
}

#[test]
fn molte_trame_nei_due_versi() {
    both(prova_molte_trame_nei_due_versi);
}
fn prova_molte_trame_nei_due_versi() {
    let mut f = new();
    f.ap.channel = 6;
    let mut w = joined(f);
    let mut out = [0u8; 1514];
    let ok = snap([8, 0], 7, 1486);
    let e = [&[9; 6], &OWN[..], &[8, 0], &[1; 1500]].concat();
    for i in 0..2000 {
        fake(&mut w).data(OWN, [8; 6], &ok);
        assert_eq!(w.recv(&mut out), Some(1500), "{i}");
        assert!(w.send(&e), "{i}: posti liberati dagli esiti");
        assert_eq!(w.recv(&mut out), None);
    }
    // Tante insieme, più dell'anello degli avvisi e quasi quanto quello delle trame.
    for _ in 0..350 {
        fake(&mut w).data(OWN, [8; 6], &ok);
    }
    assert_eq!(std::iter::from_fn(|| w.recv(&mut out)).count(), 350);
    // Senza esiti i buffer finiscono; l'esito di uno ne libera uno.
    fake(&mut w).hold_tx = true;
    assert_eq!((0..300).filter(|_| w.send(&e)).count(), 256);
    let k = fake(&mut w).held.remove(100);
    fake(&mut w).free(&[k]);
    assert_eq!(w.recv(&mut out), None);
    assert!(w.send(&e) && !w.send(&e));
    assert!(w.link());
    clean(&mut w);
}

#[test]
fn rinnovo_chiave_di_gruppo() {
    both(prova_rinnovo_chiave_di_gruppo);
}
fn prova_rinnovo_chiave_di_gruppo() {
    let mut w = joined(new());
    let mut out = [0u8; 1514];
    let all = [0xff; 6];
    let body = snap([8, 6], 1, 2);
    fake(&mut w).data(all, [8; 6], &body);
    assert_eq!(w.recv(&mut out), Some(16));
    for (i, id) in [2, 1].into_iter().enumerate() {
        let new = Gtk { id, key: [0x55 + id; 16], rsc: 3 };
        let f = fake(&mut w);
        let mut m = [0u8; 256];
        let k = ap::group1(&mut m, 9 + i as u64, f.ap.ptk.as_ref().unwrap(), &new);
        f.data(OWN, AP, &[&SNAP[..], &[0x88, 0x8e], &m[..k]].concat());
        f.ap.got.clear();
        assert_eq!(w.recv(&mut out), None);
        let f = fake(&mut w);
        assert_eq!(f.keys.last(), Some(&(19, id, new.key)));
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
    both(prova_rete_aperta_e_perdita);
}
fn prova_rete_aperta_e_perdita() {
    let mut f = new();
    f.ap.password = b"";
    let mut w = joined(f);
    let mut out = [0u8; 1514];
    assert!(fake(&mut w).keys.is_empty());
    assert!(w.send(&[&[9; 6], &OWN[..], &[8, 0], &[1; 60]].concat()));
    assert_eq!(fake(&mut w).ap.got.last().unwrap()[1], 1, "in chiaro");
    // Il firmware non sente più i beacon.
    if CHIP.get() == 0x7925 {
        fake(&mut w).event(0x0c, 0, 0, 6, &[0; 12]);
    } else {
        fake(&mut w).event(0x13, 0, 0, 0, &[0; 8]);
    }
    assert_eq!((w.recv(&mut out), w.link()), (None, false));
    // Ci si ricollega con lo stesso firmware.
    w.connect(b"Casa", b"", [6; 96]).unwrap();
    assert!(w.link());
    // Addio dell'AP.
    let bye = fake(&mut w).frame([0xc0, 0], OWN, AP, &[7, 0]);
    fake(&mut w).air(&bye, None);
    assert_eq!((w.recv(&mut out), w.link(), fake(&mut w).boots), (None, false, 1));
    clean(&mut w);
}

#[test]
fn collegamenti_falliti() {
    both(prova_collegamenti_falliti);
}
fn prova_collegamenti_falliti() {
    let mut w = start(new()).unwrap();
    assert_eq!(w.connect(b"Altra", b"x", [1; 96]).err(), Some(Error::NotFound));
    assert_eq!(w.connect(b"Casa", b"sbagliata", [1; 96]).err(), Some(Error::Timeout));
    assert_eq!(fake(&mut w).ap.got.last().unwrap()[0], 0xc0, "saluta l'AP");
    w.connect(b"Casa", b"una password", [2; 96]).unwrap();
    assert!(w.link());
    clean(&mut w);
    // AP muto: richiede l'autenticazione, poi si arrende.
    let mut f = new();
    f.ap.mute = true;
    let mut w = start(f).unwrap();
    assert_eq!(w.connect(b"Casa", b"una password", [1; 96]).err(), Some(Error::Timeout));
    let f = fake(&mut w);
    let n = f.ap.got.iter().filter(|f| f[0] == 0xb0).count();
    assert!((8..=13).contains(&n), "{n} richieste in 6 s");
    let s = f.cmds.iter().filter(|c| (c.kind, c.cid) == ('U', 0x27) && c.body[4] == 0).count();
    assert!((6..=8).contains(&s), "radio riservata di nuovo a ogni scadenza: {s}");
}

#[test]
fn firmware_guasto() {
    both(prova_firmware_guasto);
}
fn prova_firmware_guasto() {
    let mut f = new();
    f.no_start = true;
    assert_eq!(start(f).err(), Some(Error::NoAlive));
    let mut f = new();
    f.silent = true;
    assert_eq!(start(f).err(), Some(Error::Step(regs::FW_STATE)));
    assert_eq!(start(Fake::new(0x7927)).err(), Some(Error::Unsupported(0x7927)));
    // Comando rifiutato a metà collegamento: errore pulito e scheda riutilizzabile.
    let mut w = start(new()).unwrap();
    fake(&mut w).refuse = Some(3);
    assert_eq!(w.connect(b"Casa", b"una password", [1; 96]).err(), Some(Error::Refused(3)));
    fake(&mut w).refuse = None;
    w.connect(b"Casa", b"una password", [1; 96]).unwrap();
    // Il firmware cade: niente più rete, il prossimo collegamento lo ricarica.
    if CHIP.get() == 0x7925 {
        fake(&mut w).event(0x0a, 0, 0, 6, &[0; 100]);
    } else {
        fake(&mut w).event(0xf0, 0, 0, 0, &[0; 100]);
    }
    let mut out = [0u8; 1514];
    assert_eq!((w.recv(&mut out), w.link(), w.send(&[0; 60])), (None, false, false));
    let p = &mut fake(&mut w).ap;
    (p.ptk, p.repeat_m3) = (None, 1);
    w.connect(b"Casa", b"una password", [3; 96]).unwrap();
    assert!(w.link() && fake(&mut w).boots == 3);
    // Muto: chi aspetta una risposta si arrende.
    fake(&mut w).silent = true;
    w.leave();
    assert!(!w.link() && !w.send(&[0; 60]));
    clean(&mut w);
}

#[test]
fn corazza() {
    for (r, v) in [(regs::TX_RING, 0x1000), (regs::TX_RING + 0x110, 0x1000), (regs::RX_RING + 0x20, common::BASE as u32 + haiku_mt7921::DMA_LEN as u32 - 0x1000)] {
        let mut c = Cage::new(new(), regs::POLICY);
        c.w32(r, v);
        assert!(c.stopped(), "{r:#x} = {v:#x}");
    }
    // Un indirizzo interno fuori elenco, un anello che il driver non usa.
    for r in [regs::WINDOW + 0x400, regs::TX_RING + 0x10] {
        let mut c = Cage::new(new(), regs::POLICY);
        c.w32(r, 1);
        assert!(c.stopped(), "{r:#x}");
    }
}

/// Elementi di un AP a due flussi, sul canale 44 a 80 MHz: 802.11n e ac, poi ax.
fn elements(ax: bool) -> Vec<u8> {
    let mut e = vec![45, 26, 0x6f, 1, 3 | 4 << 2, 0xff, 0xff];
    e.resize(28, 0);
    e.extend([61, 22, 44, 5, 1]);
    e.resize(52, 0);
    e.extend([191, 12, 0x30, 1, 0x80, 3, 0xfa, 0xff, 0, 0, 0xfa, 0xff, 0, 0, 192, 5, 1, 42, 0, 0, 0]);
    e.extend([221, 8, 0, 0x50, 0xf2, 2, 1, 1, 0, 0]);
    if ax {
        e.extend([255, 22, 35, 1, 0x08, 0xa0, 0x08, 0, 0, 4, 0x20, 8, 0x18, 0, 0, 0, 0, 0, 0x40, 0, 0xfa, 0xff, 0xfa, 0xff]);
        e.extend([255, 7, 36, 0xf4, 0x3f, 0, 0x2a, 0xfc, 0xff, 255, 14, 38, 0, 3, 0xa4, 8, 0x27, 0xa4, 9, 0x42, 0x43, 10, 0x62, 0x32, 11]);
    }
    e
}
fn quick(wpa3: bool, ax: bool) -> Card {
    let mut f = new();
    (f.ap.channel, f.ap.fast, f.ap.wpa3) = (44, elements(ax), wpa3);
    joined(f)
}
/// Trama con priorità 0, numero `sn` e numero di pacchetto `pn`, che porta `n`; `sub`: vedi `air_as`.
fn qos(w: &mut Card, sn: u16, pn: u64, n: u8, sub: u32) {
    let f = fake(w);
    let q = [if sub > 0 { 0x80 } else { 0 }, 0];
    let mut b = f.frame([0x88, 2], OWN, [8; 6], &[&q[..], &snap([8, 0], n, 40)].concat());
    b[22..24].copy_from_slice(&(sn << 4).to_le_bytes());
    f.air_as(&b, Some((0, pn)), sub);
}
/// Quello che esce verso il sistema: il numero dentro ogni trama.
fn drain(w: &mut Card) -> Vec<u8> {
    let mut out = [0u8; 1514];
    std::iter::from_fn(|| w.recv(&mut out).map(|_| out[20])).collect()
}
fn action(w: &mut Card, body: &[u8], pn: Option<u64>) {
    let f = fake(w);
    let b = f.frame([0xd0, 0], OWN, AP, body);
    f.air(&b, pn.map(|p| (0, p)));
}

#[test]
fn veloce_e_gruppi_in_uscita() {
    both(prova_veloce_e_gruppi_in_uscita);
}
fn prova_veloce_e_gruppi_in_uscita() {
    for (ax, wpa3) in [(false, false), (true, false), (true, true)] {
        let mut w = quick(wpa3, ax);
        let p = w.plan();
        assert_eq!((p.width, p.center, p.streams(), p.top()), (80, 42, 2, if ax { 1201 } else { 866 }));
        let e = [&[9; 6], &OWN[..], &[8, 0], &[1; 1500]].concat();
        let most: u16 = if ax { 256 } else { 64 };
        fake(&mut w).ap.groups = Some((0, 3 | most << 6));
        // Il primo pacchetto fa chiedere i gruppi; finché l'AP non risponde si va da soli.
        assert!(w.send(&e));
        let f = fake(&mut w);
        assert_eq!(f.last_tx[7] >> 10 & 1, 0);
        let a = f.ap.got.iter().rfind(|g| g[0] == 0xd0).unwrap().clone();
        assert_eq!((a[1] & 0x40 != 0, &a[24..27], le16(&a, 27)), (wpa3, &[3, 0, 1][..], 3 | most << 6));
        assert!(drain(&mut w).is_empty());
        assert_eq!(fake(&mut w).windows, [(1, 0, most)]);
        for _ in 0..600 {
            assert!(w.send(&e));
            assert!(drain(&mut w).is_empty());
        }
        assert_eq!(fake(&mut w).last_tx[7] >> 10 & 1, 1, "la scheda può riunire");
        // L'AP non li vuole più: non si richiede.
        action(&mut w, &[3, 2, 0, 0, 0, 0], wpa3.then_some(900));
        assert!(drain(&mut w).is_empty() && fake(&mut w).windows.is_empty());
        let n = fake(&mut w).ap.got.len();
        assert!(w.send(&e) && fake(&mut w).ap.got.len() == n + 1);
        clean(&mut w);
    }
    // Rifiutati: si resta senza. Muto: tre volte e basta.
    let e = [&[9; 6], &OWN[..], &[8, 0], &[1; 100]].concat();
    for (answer, asks) in [(Some((37, 0x1003)), 1), (None, 3)] {
        let mut w = quick(false, true);
        fake(&mut w).ap.groups = answer;
        for _ in 0..10 {
            assert!(w.send(&e));
            assert!(drain(&mut w).is_empty());
            fake(&mut w).now += 1_100_000;
        }
        assert_eq!(fake(&mut w).ap.got.iter().filter(|g| g[0] == 0xd0).count(), asks);
        clean(&mut w);
    }
}

const OPEN: [u8; 9] = [3, 0, 7, 3, 0x10, 0, 0, 0xe0, 0xff]; // priorità 0, 64 trame, dalla 4094

#[test]
fn gruppi_e_riordino() {
    both(prova_gruppi_e_riordino);
}
fn prova_gruppi_e_riordino() {
    for wpa3 in [false, true] {
        let mut w = quick(wpa3, true);
        action(&mut w, &OPEN, wpa3.then_some(900));
        assert_eq!(drain(&mut w), []);
        let r = fake(&mut w).ap.got.last().unwrap().clone();
        assert_eq!((r[0], r[1] & 0x40 != 0, &r[24..]), (0xd0, wpa3, &[3, 1, 7, 0, 0, 2, 0x10, 0, 0][..]));
        assert_eq!(fake(&mut w).windows, [(2, 0, 64)]);
        // Fuori ordine, attraverso il giro dei numeri.
        for (sn, p) in [(4095, 2), (1, 4), (0, 3), (4094, 1)] {
            qos(&mut w, sn, p, p as u8, 0);
        }
        assert_eq!(drain(&mut w), [1, 2, 3, 4]);
        // Ripetuta con numero vecchio, e una vecchia rimandata con un numero di sequenza nuovo.
        qos(&mut w, 1, 4, 4, 0);
        qos(&mut w, 2, 4, 4, 0);
        assert_eq!(drain(&mut w), []);
        // Una falsa in chiaro non prende il posto di quella vera; quella dopo un buco aspetta.
        let f = fake(&mut w);
        let mut b = f.frame([0x88, 2], OWN, [8; 6], &[&[0, 0][..], &snap([8, 0], 9, 40)].concat());
        b[22..24].copy_from_slice(&(3u16 << 4).to_le_bytes());
        f.air(&b, None);
        qos(&mut w, 4, 6, 6, 0);
        assert_eq!(drain(&mut w), []);
        qos(&mut w, 3, 5, 5, 0);
        assert_eq!(drain(&mut w), [5, 6]);
        qos(&mut w, 9, 15, 15, 0);
        assert_eq!(drain(&mut w), []);
        fake(&mut w).now += 101_000;
        assert_eq!(drain(&mut w), [15], "attesa finita");
        if wpa3 {
            action(&mut w, &[3, 2, 0, 8, 0, 0], None);
            assert_eq!((drain(&mut w), fake(&mut w).windows.len()), (vec![], 1), "in chiaro non vale");
        }
        action(&mut w, &[3, 2, 0, 8, 0, 0], wpa3.then_some(901));
        assert_eq!(drain(&mut w), []);
        assert!(fake(&mut w).windows.is_empty());
        clean(&mut w);
    }
}

#[test]
fn pacchetti_riuniti() {
    both(prova_pacchetti_riuniti);
}
fn prova_pacchetti_riuniti() {
    // Tradotti dalla scheda, e 802.11 grezzi: stesso numero per tutti, il secondo giro è una ripetizione.
    for raw in [false, true] {
        let mut w = quick(false, true);
        fake(&mut w).translate = !raw;
        for _ in 0..2 {
            for (n, sub) in [(1, 3), (2, 2), (3, 1)] {
                qos(&mut w, 5, 10, n, sub);
            }
        }
        let got = drain(&mut w);
        assert_eq!(got[..3], [1, 2, 3], "{raw}");
        qos(&mut w, 6, 11, 7, 0);
        assert_eq!(drain(&mut w), [7]);
        clean(&mut w);
    }
}

#[test]
fn firmware_veri() {
    let dir = format!("{}/../firmware/mt7921", env!("CARGO_MANIFEST_DIR"));
    for (m, parts, entry) in [(Model::Mt7921, 0, true), (Model::Mt7922, 0, true), (Model::Mt7925, 0, true)] {
        let [p, r] = m.files().map(|f| std::fs::read(format!("{dir}/{f}")).expect(f));
        assert!(fw::patch_ok(&p));
        let i = fw::Image::parse(&r).unwrap();
        assert!(i.parts().count() > parts && i.entry().is_some() == entry);
        let mut n = vec![];
        if m == Model::Mt7925 {
            i.limits3(*b"00", 0, |t, _, _, d| n.push((t, d.len())));
            assert_eq!(n.iter().map(|x| x.1).collect::<Vec<_>>()[..4], [1314, 906, 622, 260]);
        } else {
            i.limits(*b"00", 0, |t, _, d| n.push((t, d.len())));
        }
        assert!(!n.is_empty() && n.iter().all(|x| x.1 < 1900), "{n:?}");
        for k in (0..r.len()).step_by(50_021) {
            let _ = fw::Image::parse(&r[..k]).map(|i| {
                i.limits(*b"00", 0, |_, _, _| ());
                i.limits3(*b"00", 0, |_, _, _, _| ());
            });
        }
    }
    // Un file tagliato o rovinato non fa mai uscire dai bordi.
    let (p, r) = (patch(), ram());
    for k in 0..p.len() {
        assert!(!fw::patch_ok(&p[..k]) || k == p.len());
    }
    for k in (r.len() - 200..r.len()).chain(0..40) {
        for v in [0, 0xff] {
            let mut b = r.clone();
            b[k] = v;
            if let Some(i) = fw::Image::parse(&b) {
                i.parts().for_each(drop);
                i.limits(*b"00", 0, |_, _, _| ());
            }
        }
    }
    // Le tabelle dell'MT7925: numeri e posti sbagliati ovunque.
    let r = ram_for(0x7925);
    for k in 9000..r.len() - 4096 - 156 {
        for v in [0, 1, 0x7f, 0xff] {
            let mut b = r.clone();
            b[k] = v;
            if let Some(i) = fw::Image::parse(&b) {
                i.limits3(*b"00", 1, |_, _, _, _| ());
            }
        }
    }
    let _ = le32(&p, 0);
}

/// Un comando a pezzi, come in `linux.txt`: nome del pezzo e contenuto.
fn pieces(c: &common::Got, new: bool) -> Vec<(String, Vec<u8>)> {
    let name = |t: &str| format!("{} {:02x} {:02x} {t}", c.kind, c.cid, c.ext);
    if c.kind == 'K' {
        return vec![(name("body"), c.body.clone())];
    }
    let head = if c.cid == 3 || c.cid == 0x15 { 8 } else { 4 };
    let mut v = vec![(name("head"), c.body[..head].to_vec())];
    let mut b = &c.body[head..];
    while !b.is_empty() {
        let (tag, n) = (b[0], le16(b, 2) as usize);
        let n = if c.cid == 3 && tag == 17 && !new { 80 } else { n };
        let mut d = &b[4..n];
        if c.cid == 3 && tag == 13 && !new {
            v.push((name("0d"), d[..8].to_vec()));
            d = &d[8..];
            while !d.is_empty() {
                let n = le16(d, 2) as usize;
                v.push((name(&format!("0d.{:02x}", d[0])), d[4..n].to_vec()));
                d = &d[n..];
            }
        } else {
            v.push((name(&format!("{tag:02x}")), d.to_vec()));
        }
        b = &b[n..];
    }
    v
}

/// Lo stesso collegamento fatto da Linux (driver mt7921e, kernel 7.4) su una scheda finta con gli
/// stessi AP: ogni registro scritto e ogni pezzo di comando deve comparire fra i suoi.
#[test]
fn come_linux() {
    for chip in [0x7922, 0x7961, 0x7902, 0x7925] {
        let new = chip == 0x7925;
        let linux = if new { include_str!("linux7925.txt") } else { include_str!("linux.txt") };
        let known: std::collections::HashSet<&str> = linux.lines().collect();
        for channel in [6u8, 36] {
            let mut f = Fake::new(chip);
            f.ap.password = b"";
            f.ap.channel = channel;
            f.ap.dtim = 1;
            f.ap.aid = 1;
            f.ap.level = 0x74;
            f.ap.groups = Some((0, 3 | 256 << 6));
            f.ap.fast = beacon_linux(channel);
            let mut w = joined(f);
            assert!(w.send(&[&[9; 6], &OWN[..], &[8, 0], &[1; 100]].concat()));
            assert!(drain(&mut w).is_empty());
            action(&mut w, &[3, 0, 77, 2, 0x10, 0, 0, 0x50, 0x12], None);
            assert!(drain(&mut w).is_empty());
            action(&mut w, &[3, 2, 0, 8, 0, 0], None);
            assert!(drain(&mut w).is_empty());
            w.leave();
            let f = fake(&mut w);
            for (a, v) in &f.trace {
                assert!((0xd4300..0xd4600).contains(a) || matches!(*a, regs::WINDOW_SEL | regs::WINDOW_SEL_7925 | regs::INT_ENABLE) || known.contains(&*format!("W {a:x} {v:x}")), "registro {a:x} = {v:x}");
            }
            for c in f.cmds.iter().filter(|c| c.kind == 'U' || matches!(c.cid, 0x0a | 0x0f | 0x1d | 0x5d | 0xb0 | 0xca | 0xed)) {
                for (n, mut b) in pieces(c, new) {
                    match &*n {
                        // Le tabelle finte dei limiti, i nostri elementi nelle sonde, il riposo (Linux lo permette).
                        "U 2c 00 03" | "U 16 00 0d" => continue,
                        // Linux ha cercato solo sui canali 6 e 36.
                        "U 16 00 0c" => {
                            assert_eq!((b.len(), &b[..2], &b[14..16], &b[30..32]), (132, &[4, 38][..], &[1, 6][..], &[2, 36][..]));
                            continue;
                        }
                        "U 0e 00 02" if b.windows(11).any(|w| w == b"KeepFullPwr") => continue,
                        // Il nostro numero d'ordine della radio riservata; velocità di priorità prima della rete.
                        "U 27 00 00" | "U 27 00 01" => continue,
                        "U 02 00 0f" => b[0] = 1,
                        // Centro del secondo blocco: Linux converte la frequenza 0 in un canale senza senso.
                        "U 02 00 02" if !new => b[2] = 0x51,
                        // Di quello che l'AP sa fare Linux copia anche il resto, che non riguarda noi.
                        "U 03 00 0a" => {
                            assert_eq!(b[..4], [0x30, 1, 0x80, 3]);
                            b[0] = 0xb2;
                        }
                        // Spegnendo la rete Linux lascia i dati di quella di prima.
                        "U 02 00 00" if b[8] == 1 => b.fill(0),
                        _ => {}
                    }
                    let hex: String = b.iter().map(|x| format!("{x:02x}")).collect();
                    let line = format!("{n} {}", if hex.is_empty() { "-" } else { &hex });
                    assert!(n == "U 02 00 00" && b == [0; 28] || known.contains(&*line), "{line}");
                }
            }
            clean(&mut w);
        }
    }
}
fn beacon_linux(channel: u8) -> Vec<u8> {
    let high = channel > 14;
    let mut e = vec![45, 26, if high { 0x6f } else { 0x2d }, 1, 0x17, 0xff, 0xff];
    e.resize(28, 0);
    e.extend([61, 22, channel, if high { 5 } else { 0 }]);
    e.resize(52, 0);
    if high {
        e.extend([191, 12, 0xb2, 1, 0x80, 3, 0xfa, 0xff, 0, 0, 0xfa, 0xff, 0, 0, 192, 5, 1, 42, 0, 0xfa, 0xff]);
    }
    e.extend([221, 24, 0, 0x50, 0xf2, 2, 1, 1, 0, 0, 3, 0xa4, 0, 0, 0x27, 0xa4, 0, 0, 0x42, 0x43, 0x5e, 0, 0x62, 0x32, 0x2f, 0]);
    e.extend([255, 30, 35, 1, 8, 160, 8, 0, 0, 12, 32, 8, 24, 0, 0, 128, 0, 0, 64, 0, 250, 255, 250, 255, 170, 255, 170, 255, 169, 133, 42, 28]);
    e.extend([255, 7, 36, 244, 63, 0, 42, 252, 255, 255, 14, 38, 0, 3, 164, 8, 39, 164, 9, 66, 67, 10, 98, 50, 11]);
    e
}
