//! Chiamate di contenuto dell'app (disegno, file, rete, audio): permesso prima, limiti poi.
use haiku_caps::Caps;
use haiku_mk::bus::Bus;
use haiku_mk::ledger::{Ledger, Res};
use haiku_mk::sandbox::{AppLayer, AppManifest, Call, Deny, Reply, Sandboxes, Sound, Way, MAX_READ, MAX_SEND, MAX_SOUND};

fn r(c: u16, g: u8, ram: u32, v: u32) -> Res {
    Res { cpu_threads: c, gpu_pct: g, ram_kb: ram, vram_kb: v }
}

/// App 1 con i permessi dati. Ritorna il registro, il monolite, il bus e la macchina dell'app.
fn setup(caps: Caps) -> (Ledger<4>, Sandboxes<4>, Bus<4, 4>, AppLayer) {
    let mut q = Ledger::<4>::new(r(8, 100, 1 << 20, 1 << 19), 10, Res::default());
    let mut bus = Bus::<4, 4>::new(4);
    let mut sb = Sandboxes::<4>::default();
    let m = AppManifest { name: "prova", caps, min: r(1, 0, 4096, 0), max: r(8, 100, 1 << 20, 1 << 19) };
    let g = sb.launch(&mut q, &mut bus, 1, &m).expect("avvio");
    (q, sb, bus, AppLayer::new(1, g))
}

/// Manda una chiamata e legge la risposta del monolite.
fn ask(q: &mut Ledger<4>, sb: &mut Sandboxes<4>, bus: &mut Bus<4, 4>, app: &mut AppLayer, c: Call) -> Option<Reply> {
    app.call(bus, c).ok()?;
    sb.serve(q, bus);
    app.poll(bus)
}

#[test]
fn disegno_richiede_display() {
    let (mut q, mut sb, mut bus, mut app) = setup(Caps::FS_READ);
    let c = Call::Draw { x: 0, y: 0, w: 10, h: 10 };
    assert_eq!(ask(&mut q, &mut sb, &mut bus, &mut app, c), Some(Reply::Denied(Deny::NoPerm)));
}

#[test]
fn con_permesso_il_disegno_e_accettato() {
    let (mut q, mut sb, mut bus, mut app) = setup(Caps::DISPLAY);
    let c = Call::Draw { x: 5, y: 6, w: 100, h: 50 };
    assert_eq!(ask(&mut q, &mut sb, &mut bus, &mut app, c), Some(Reply::Ok));
}

fn open(way: Way, ms: u16) -> Call {
    Call::Sound(Sound::Open { way, ch: 2, fmt: 2, ms, rate: 48_000 })
}

#[test]
fn suonare_non_apre_il_microfono() {
    let (mut q, mut sb, mut bus, mut app) = setup(Caps::AUDIO);
    assert_eq!(ask(&mut q, &mut sb, &mut bus, &mut app, open(Way::In, 20)), Some(Reply::Denied(Deny::NoPerm)));
    assert_eq!(ask(&mut q, &mut sb, &mut bus, &mut app, open(Way::Keys, 20)), Some(Reply::Ok));
}

#[test]
fn file_rete_audio_ognuno_col_suo_permesso() {
    let (mut q, mut sb, mut bus, mut app) = setup(Caps::FS_READ.union(Caps::AUDIO));
    assert_eq!(ask(&mut q, &mut sb, &mut bus, &mut app, Call::Read { file: 7, len: 128 }), Some(Reply::Ok));
    assert_eq!(ask(&mut q, &mut sb, &mut bus, &mut app, open(Way::Out, 500)), Some(Reply::Ok));
    assert_eq!(ask(&mut q, &mut sb, &mut bus, &mut app, Call::Send { len: 64 }), Some(Reply::Denied(Deny::NoPerm)));
}

#[test]
fn limiti_fissi_anche_con_permesso() {
    let (mut q, mut sb, mut bus, mut app) = setup(Caps::all());
    let bad = [
        Call::Read { file: 1, len: MAX_READ + 1 },
        Call::Read { file: 1, len: 0 },
        Call::Send { len: MAX_SEND + 1 },
        open(Way::Out, 2001),
        Call::Sound(Sound::Data { h: 0, len: MAX_SOUND + 1 }),
        Call::Draw { x: 0, y: 0, w: 0, h: 10 },
    ];
    for c in bad {
        assert_eq!(ask(&mut q, &mut sb, &mut bus, &mut app, c), Some(Reply::Denied(Deny::BadCall)), "{c:?}");
    }
}

#[test]
fn revoca_del_permesso_blocca_la_chiamata() {
    let (mut q, mut sb, mut bus, mut app) = setup(Caps::DISPLAY.union(Caps::AUDIO));
    assert_eq!(ask(&mut q, &mut sb, &mut bus, &mut app, open(Way::Out, 10)), Some(Reply::Ok));
    sb.revoke(&mut q, 1, Caps::AUDIO);
    assert_eq!(ask(&mut q, &mut sb, &mut bus, &mut app, open(Way::Out, 10)), Some(Reply::Denied(Deny::NoPerm)));
}

#[test]
fn codifica_round_trip() {
    for c in [
        Call::Draw { x: 1, y: 2, w: 3, h: 4 },
        Call::Read { file: 0xDEAD, len: 99 },
        Call::Send { len: 1500 },
        open(Way::In, 2000),
        Call::Sound(Sound::Data { h: 3, len: 16384 }),
        Call::Sound(Sound::Hold { h: 1, on: true }),
        Call::Sound(Sound::Close { h: 2 }),
    ] {
        assert_eq!(Call::decode(&c.encode()), Some(c));
    }
    let r = Reply::Sound { h: 3, n: 16384, left: 1 << 20, delay_us: 70_000 };
    assert_eq!(Reply::decode(&r.encode()), Some(r));
    assert_eq!(Reply::decode(&Reply::Ok.encode()), Some(Reply::Ok));
}
