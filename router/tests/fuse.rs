//! Fusione delle reti: distribuzione dei flussi per capacità, classi, preferenze, salute.
use haiku_router::fuse::{Class, Fuse, Medium, Prefer};

fn three() -> Fuse {
    // Cavo, due Wi-Fi: come nell'esempio di Ivan (LAN + due schede Wi-Fi).
    let mut f = Fuse::new();
    f.add(0, Medium::Cable);
    f.add(1, Medium::Wifi);
    f.add(2, Medium::Wifi);
    for i in 0..3 {
        let l = f.link_mut(i).unwrap();
        l.up = true;
        l.healthy = true;
    }
    f
}

#[test]
fn flussi_normali_in_proporzione_alla_capacita() {
    let mut f = three();
    // Capacità misurate: 100, 50 e 50 Mbit/s.
    for (i, mbit) in [(0, 100u64), (1, 50), (2, 50)] {
        f.link_mut(i).unwrap().cap_bps = mbit * 1_000_000 / 8;
    }
    let mut count = [0; 3];
    for _ in 0..40 {
        let i = f.pick(Class::Normal, Prefer::Any).unwrap();
        f.open(i);
        count[i] += 1;
    }
    assert_eq!(count, [20, 10, 10], "tutte e tre usate, il cavo il doppio");
    let (n, cap) = f.total();
    assert_eq!((n, cap), (3, 200_000_000 / 8));
}

#[test]
fn interattivo_sul_ritardo_piu_basso_massa_sulla_capacita_libera() {
    let mut f = three();
    f.link_mut(0).unwrap().rtt_ms = 30; // cavo verso un router lento
    f.link_mut(1).unwrap().rtt_ms = 3;
    f.link_mut(2).unwrap().rtt_ms = 12;
    assert_eq!(f.pick(Class::Interactive, Prefer::Any), Some(1));
    for (i, mbit) in [(0, 100u64), (1, 50), (2, 300)] {
        f.link_mut(i).unwrap().cap_bps = mbit * 1_000_000 / 8;
    }
    assert_eq!(f.pick(Class::Bulk, Prefer::Any), Some(2));
    // La scheda veloce è già piena: la massa va dove c'è spazio.
    f.link_mut(2).unwrap().rate_bps = 300_000_000 / 8;
    assert_eq!(f.pick(Class::Bulk, Prefer::Any), Some(0));
}

#[test]
fn massa_mai_sul_modem_a_consumo_se_ce_altro() {
    let mut f = Fuse::new();
    f.add(0, Medium::Cellular);
    f.add(1, Medium::Wifi);
    for i in 0..2 {
        let l = f.link_mut(i).unwrap();
        l.up = true;
        l.healthy = true;
    }
    let m = f.link_mut(0).unwrap();
    m.metered = true;
    m.cap_bps = 500_000_000 / 8; // 5G veloce
    f.link_mut(1).unwrap().cap_bps = 20_000_000 / 8;
    assert_eq!(f.pick(Class::Bulk, Prefer::Any), Some(1));
    // Il Wi-Fi cade: resta solo il modem, e la massa ci va.
    f.link_mut(1).unwrap().healthy = false;
    assert_eq!(f.pick(Class::Bulk, Prefer::Any), Some(0));
}

#[test]
fn preferenze_per_app_e_tunnel() {
    let mut f = three();
    f.add(3, Medium::Tunnel);
    let t = f.link_mut(3).unwrap();
    t.up = true;
    t.healthy = true;
    assert_eq!(f.pick(Class::Normal, Prefer::Only(Medium::Tunnel)), Some(3));
    assert_eq!(f.pick(Class::Normal, Prefer::Only(Medium::Cable)), Some(0));
    for _ in 0..10 {
        let i = f.pick(Class::Normal, Prefer::Avoid(Medium::Wifi)).unwrap();
        assert_eq!(i, 0, "il tunnel si usa solo se chiesto");
        f.open(i);
    }
    f.link_mut(0).unwrap().healthy = false;
    f.link_mut(3).unwrap().healthy = false;
    // Niente altro di sano: «evita» cede, «solo» no.
    assert!(matches!(f.pick(Class::Normal, Prefer::Avoid(Medium::Wifi)), Some(1) | Some(2)));
    assert_eq!(f.pick(Class::Normal, Prefer::Only(Medium::Cable)), None);
}

#[test]
fn salute_e_ritorno() {
    let mut f = three();
    for i in 0..3 {
        f.link_mut(i).unwrap().healthy = i == 2;
    }
    for _ in 0..5 {
        assert_eq!(f.pick(Class::Normal, Prefer::Any), Some(2));
    }
    f.link_mut(0).unwrap().healthy = true;
    assert_eq!(f.pick(Class::Interactive, Prefer::Any), Some(0));
    for i in 0..3 {
        f.link_mut(i).unwrap().healthy = false;
    }
    assert_eq!(f.pick(Class::Normal, Prefer::Any), None);
}

#[test]
fn misura_della_velocita_e_della_capacita() {
    let mut f = three();
    f.tick(0);
    f.bytes(1, 5_000_000);
    f.tick(1000);
    let l = f.link(1).unwrap();
    assert_eq!((l.rate_bps, l.cap_bps), (5_000_000, 5_000_000));
    f.tick(2000);
    let l = f.link(1).unwrap();
    assert_eq!(l.rate_bps, 0);
    assert_eq!(l.cap_bps, 4_950_000, "decade dell'1% a periodo");
    // Misure troppo ravvicinate: ignorate.
    f.bytes(1, 1);
    f.tick(2100);
    assert_eq!(f.link(1).unwrap().rate_bps, 0);
    f.close(1);
    assert_eq!(f.link(1).unwrap().flows, 0);
}

#[test]
fn senza_modem_e_mai_sul_tunnel() {
    let mut f = Fuse::new();
    for (i, m) in [Medium::Usb, Medium::Cellular, Medium::Tunnel, Medium::Wifi].into_iter().enumerate() {
        f.add(i, m);
        let l = f.link_mut(i).unwrap();
        l.up = true;
        l.healthy = true;
    }
    for c in [Class::Interactive, Class::Normal, Class::Bulk] {
        assert_eq!(f.pick(c, Prefer::NoModem), Some(3));
    }
    // Cade il Wi-Fi: meglio USB o modem che niente, ma non il tunnel.
    f.link_mut(3).unwrap().healthy = false;
    assert!(matches!(f.pick(Class::Normal, Prefer::NoModem), Some(0) | Some(1)));
    f.link_mut(0).unwrap().healthy = false;
    f.link_mut(1).unwrap().healthy = false;
    for p in [Prefer::Any, Prefer::NoModem, Prefer::Avoid(Medium::Tunnel)] {
        assert_eq!(f.pick(Class::Normal, p), None);
    }
    assert_eq!(f.pick(Class::Normal, Prefer::Only(Medium::Tunnel)), Some(2));
}
