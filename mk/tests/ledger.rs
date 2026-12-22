use haiku_mk::bus::Bus;
use haiku_mk::ledger::{Ledger, Quota, QuotaError, Res};
use haiku_mk::proto::Msg;

const fn res(c: u16, g: u8, r: u32, v: u32) -> Res {
    Res { cpu_threads: c, gpu_pct: g, ram_kb: r, vram_kb: v }
}
const TOTAL: Res = res(8, 100, 1_000_000, 100_000);
const OS: Res = res(1, 10, 100_000, 10_000);

fn ledger() -> Ledger<4> {
    Ledger::new(TOTAL, 10, OS)
}

fn invariant(l: &Ledger<4>) {
    let (g, r) = (l.granted(), l.reserve());
    assert!(g.cpu_threads + r.cpu_threads + OS.cpu_threads <= TOTAL.cpu_threads);
    assert!(g.gpu_pct as u32 + r.gpu_pct as u32 + OS.gpu_pct as u32 <= 100);
    assert!(g.ram_kb + r.ram_kb + OS.ram_kb <= TOTAL.ram_kb);
    assert!(g.vram_kb + r.vram_kb + OS.vram_kb <= TOTAL.vram_kb);
}

#[test]
fn riserva_tra_5_e_10_per_cento() {
    assert_eq!(Ledger::<1>::new(TOTAL, 50, OS).reserve(), res(1, 10, 100_000, 10_000));
    assert_eq!(Ledger::<1>::new(TOTAL, 0, OS).reserve(), res(1, 5, 50_000, 5_000));
}

#[test]
fn avvio_con_minimo_poi_crescita() {
    let mut l = ledger();
    assert_eq!(l.admit(0, res(1, 0, 4_000, 0)), Ok(res(1, 0, 4_000, 0)));
    // Il gioco chiede 4 thread, 30% GPU, 200 MB RAM e 40 MB VRAM.
    assert_eq!(l.request(0, res(4, 30, 200_000, 40_000)), Ok(res(4, 30, 200_000, 40_000)));
    invariant(&l);
}

#[test]
fn la_riserva_non_si_concede_mai() {
    let mut l = ledger();
    l.admit(0, Res::default()).unwrap();
    let got = l.request(0, TOTAL).unwrap();
    // Libero = totale - OS - riserva.
    assert_eq!(got, res(6, 80, 800_000, 80_000));
    assert_eq!(l.free(), Res::default());
    invariant(&l);
    // Una seconda app non entra se il minimo non c'è, ma la riserva resta intatta.
    assert_eq!(l.admit(1, res(1, 0, 0, 0)), Err(QuotaError::NoRoom));
    assert_eq!(l.admit(1, Res::default()), Ok(Res::default()));
}

#[test]
fn concessione_parziale_quando_manca_spazio() {
    let mut l = ledger();
    l.admit(0, Res::default()).unwrap();
    l.admit(1, Res::default()).unwrap();
    l.request(0, res(5, 50, 500_000, 50_000)).unwrap();
    assert_eq!(l.request(1, res(4, 50, 500_000, 50_000)), Ok(res(1, 30, 300_000, 30_000)));
    invariant(&l);
}

#[test]
fn idle_torna_al_minimo_e_libera() {
    let mut l = ledger();
    l.admit(0, res(1, 0, 4_000, 0)).unwrap();
    l.request(0, res(4, 30, 200_000, 40_000)).unwrap();
    assert_eq!(l.idle(0), res(1, 0, 4_000, 0));
    assert_eq!(l.free(), res(5, 80, 796_000, 80_000));
}

#[test]
fn quota_fissa_resta_anche_se_vuota() {
    let mut l = ledger();
    l.admit(0, res(1, 0, 4_000, 0)).unwrap();
    l.pin(0, res(2, 10, 64_000, 16_000)).unwrap();
    assert_eq!(l.idle(0), res(2, 10, 64_000, 16_000));
    // Una richiesta più bassa non scende sotto la quota fissa.
    assert_eq!(l.request(0, Res::default()), Ok(res(2, 10, 64_000, 16_000)));
}

#[test]
fn tick_restringe_dopo_uso_basso_ripetuto() {
    let mut l = ledger();
    l.admit(0, res(1, 0, 4_000, 0)).unwrap();
    l.request(0, res(4, 40, 400_000, 40_000)).unwrap();
    l.report(0, res(1, 4, 40_000, 4_000)).unwrap();
    let mut seen = None;
    for _ in 0..3 {
        l.tick(|a, r| seen = Some((a, r)));
    }
    assert_eq!(seen, None, "non restringe prima di IDLE_TICKS");
    l.tick(|a, r| seen = Some((a, r)));
    // Uso + 25%, mai sotto il minimo.
    assert_eq!(seen, Some((0, res(1, 5, 50_000, 5_000))));
    assert_eq!(l.held(0), Some(res(1, 5, 50_000, 5_000)));
}

#[test]
fn uso_alto_non_restringe() {
    let mut l = ledger();
    l.admit(0, Res::default()).unwrap();
    l.request(0, res(4, 40, 400_000, 40_000)).unwrap();
    l.report(0, res(4, 40, 400_000, 40_000)).unwrap();
    for _ in 0..10 {
        l.tick(|_, _| panic!("non deve restringere"));
    }
}

#[test]
fn app_sconosciuta_e_slot_occupato() {
    let mut l = ledger();
    assert_eq!(l.request(0, TOTAL), Err(QuotaError::UnknownApp));
    assert_eq!(l.admit(9, Res::default()), Err(QuotaError::UnknownApp));
    l.admit(0, Res::default()).unwrap();
    assert_eq!(l.admit(0, Res::default()), Err(QuotaError::Full));
    l.release(0);
    assert_eq!(l.admit(0, Res::default()), Ok(Res::default()));
}

#[test]
fn messaggi_andata_e_ritorno() {
    let all = [
        Msg::Request { req: 7, app: 2, want: res(4, 30, 200_000, 40_000) },
        Msg::Grant { req: 7, app: 2, got: res(3, 20, 100_000, 1) },
        Msg::Revoke { app: 2, to: res(1, 0, 4_000, 0) },
        Msg::Usage { app: 2, used: res(1, 2, 3, 4) },
        Msg::Release { app: 2 },
        Msg::Deny { req: 9, app: 1, reason: 2 },
        Msg::Fault { ep: 3, reason: 1, restarts: 2 },
    ];
    let mut b = [0u8; haiku_mk::bus::MSG_BYTES];
    for m in all {
        let n = m.encode(&mut b);
        assert_eq!(Msg::decode(&b[..n]), Ok(m));
    }
    // Formato del guasto concordato con il supervisore.
    let n = Msg::Fault { ep: 3, reason: 1, restarts: 2 }.encode(&mut b);
    assert_eq!(&b[..n], &[0xFF, 3, 1, 2]);
    assert!(Msg::decode(&[0x01, 0]).is_err());
    assert!(Msg::decode(&[0x42]).is_err());
}

#[test]
fn monolite_risponde_sul_canale() {
    // Endpoint: 0 monolite, 1 app (tramite il suo layer), 2 driver GPU.
    let mut bus: Bus<3, 4> = Bus::new(4);
    for (f, t) in [(1, 0), (0, 1), (2, 0), (0, 2)] {
        bus.allow(f, t).unwrap();
    }
    let mut l = ledger();
    l.admit(1, res(1, 0, 4_000, 0)).unwrap();
    let mut b = [0u8; haiku_mk::bus::MSG_BYTES];
    let n = Msg::Request { req: 1, app: 1, want: res(4, 30, 200_000, 40_000) }.encode(&mut b);
    bus.send(1, 0, &b[..n]).unwrap();
    let n = Msg::Fault { ep: 2, reason: 1, restarts: 0 }.encode(&mut b);
    bus.send(2, 0, &b[..n]).unwrap();
    while let Some(m) = bus.recv(0) {
        if let Some(reply) = l.handle(m.from, Msg::decode(m.payload()).unwrap()) {
            let n = reply.encode(&mut b);
            bus.send(0, m.from, &b[..n]).unwrap();
        }
    }
    let got = Msg::decode(bus.recv(1).unwrap().payload()).unwrap();
    assert_eq!(got, Msg::Grant { req: 1, app: 1, got: res(4, 30, 200_000, 40_000) });
    assert_eq!(bus.recv(2), None);
}

#[test]
fn prova_di_avvio() {
    assert!(haiku_mk::ledger::selftest(TOTAL));
    // Macchina piccola (1 thread, poca RAM, niente VRAM) come QEMU.
    assert!(haiku_mk::ledger::selftest(res(1, 100, 128 * 1024, 0)));
}

#[test]
fn no_app_touches_another_quota() {
    let mut l = ledger();
    l.admit(1, res(1, 0, 4_000, 0)).unwrap();
    l.admit(2, res(1, 0, 4_000, 0)).unwrap();
    let r = l.handle(2, Msg::Request { req: 9, app: 1, want: res(4, 0, 200_000, 0) });
    assert!(matches!(r, Some(Msg::Deny { req: 9, app: 1, .. })));
    assert_eq!(l.handle(2, Msg::Release { app: 1 }), None);
    assert_eq!(l.held(1), Some(res(1, 0, 4_000, 0)));
}

#[test]
fn un_core_solo_va_alle_app() {
    let total = |n| Res { cpu_threads: n, ..TOTAL };
    let one = Res { cpu_threads: 1, ..Res::default() };
    let mut l: Ledger<4> = Ledger::new(total(1), 10, Res::default());
    assert_eq!(l.reserve().cpu_threads, 0);
    assert!(l.reserve().ram_kb > 0, "le altre riserve restano");
    assert_eq!(l.admit(1, one).unwrap().cpu_threads, 1);
    assert_eq!(l.request(1, total(4)).unwrap().cpu_threads, 1);
    assert_eq!(l.free().cpu_threads, 0);
    assert!(haiku_mk::ledger::selftest(total(1)));
    // Da due in su uno resta sempre al sistema.
    let mut l: Ledger<4> = Ledger::new(total(2), 10, Res::default());
    l.admit(1, one).unwrap();
    assert_eq!((l.reserve().cpu_threads, l.request(1, total(4)).unwrap().cpu_threads), (1, 1));
}
