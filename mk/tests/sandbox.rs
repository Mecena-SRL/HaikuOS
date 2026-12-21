//! App di prova in sandbox: parte col minimo, chiede di più, il sistema tiene la riserva.
use haiku_caps::Caps;
use haiku_mk::bus::Bus;
use haiku_mk::ledger::{Ledger, Res};
use haiku_mk::sandbox::{AppLayer, AppManifest, Call, Deny, Reply, SandboxError, Sandboxes, MONO};

/// Macchina di prova: 8 thread, GPU 100%, 1 GB RAM, 512 MB VRAM. Riserva 10%, nessuna quota OS.
const TOTAL: Res = Res { cpu_threads: 8, gpu_pct: 100, ram_kb: 1 << 20, vram_kb: 512 << 10 };

fn r(cpu: u16, gpu: u8, ram: u32, vram: u32) -> Res {
    Res { cpu_threads: cpu, gpu_pct: gpu, ram_kb: ram, vram_kb: vram }
}

type Q = Ledger<4>;

const GAME: AppManifest = AppManifest {
    name: "gioco",
    caps: Caps::DISPLAY.union(Caps::INPUT),
    min: Res { cpu_threads: 1, gpu_pct: 5, ram_kb: 4096, vram_kb: 1024 },
    max: Res { cpu_threads: 4, gpu_pct: 60, ram_kb: 256 << 10, vram_kb: 256 << 10 },
};

const TEXT: AppManifest = AppManifest {
    name: "documenti",
    caps: Caps::INPUT.union(Caps::FS_READ),
    min: Res { cpu_threads: 1, gpu_pct: 0, ram_kb: 2048, vram_kb: 0 },
    max: Res { cpu_threads: 8, gpu_pct: 100, ram_kb: 1 << 20, vram_kb: 512 << 10 },
};

type B = Bus<4, 4>;

fn setup() -> (Q, B, Sandboxes<4>) {
    (Q::new(TOTAL, 10, Res::default()), B::new(4), Sandboxes::default())
}

/// Manda una chiamata, il monolite serve, l'app legge la risposta.
fn round(q: &mut Q, bus: &mut B, sb: &mut Sandboxes<4>, app: &mut AppLayer, c: Call) -> Reply {
    app.call(bus, c).unwrap();
    assert_eq!(sb.serve(q, bus), 1);
    app.poll(bus).unwrap()
}

#[test]
fn parte_col_minimo_e_cresce_su_richiesta() {
    let (mut q, mut bus, mut sb) = setup();
    let m = sb.launch(&mut q, &mut bus, 1, &GAME).unwrap();
    assert_eq!(m, GAME.min);
    let mut app = AppLayer::new(1, m);
    let want = r(4, 40, 128 << 10, 128 << 10);
    assert_eq!(round(&mut q, &mut bus, &mut sb, &mut app, Call::Want(want)), Reply::Granted(want));
    assert_eq!(app.machine.cpu_threads, 4, "da 1 a 4 thread");
    assert_eq!(sb.grant(1), Some(want));
}

#[test]
fn non_supera_il_tetto_del_manifest() {
    let (mut q, mut bus, mut sb) = setup();
    let mut app = AppLayer::new(1, sb.launch(&mut q, &mut bus, 1, &GAME).unwrap());
    round(&mut q, &mut bus, &mut sb, &mut app, Call::Want(r(8, 100, 1 << 20, 512 << 10)));
    assert_eq!(app.machine, GAME.max);
}

#[test]
fn senza_display_niente_gpu_ne_vram() {
    let (mut q, mut bus, mut sb) = setup();
    let mut app = AppLayer::new(2, sb.launch(&mut q, &mut bus, 2, &TEXT).unwrap());
    round(&mut q, &mut bus, &mut sb, &mut app, Call::Want(r(2, 50, 8192, 4096)));
    assert_eq!(app.machine, r(2, 0, 8192, 0));
}

#[test]
fn la_riserva_resta_libera_anche_con_due_app_avide() {
    let (mut q, mut bus, mut sb) = setup();
    let mut a = AppLayer::new(1, sb.launch(&mut q, &mut bus, 1, &GAME).unwrap());
    let mut b = AppLayer::new(2, sb.launch(&mut q, &mut bus, 2, &TEXT).unwrap());
    round(&mut q, &mut bus, &mut sb, &mut a, Call::Want(GAME.max));
    round(&mut q, &mut bus, &mut sb, &mut b, Call::Want(TEXT.max));
    let s = q.granted();
    assert!(s.cpu_threads <= 7, "almeno 1 thread su 8 resta al sistema");
    assert!(s.gpu_pct <= 90 && s.ram_kb <= TOTAL.ram_kb - TOTAL.ram_kb / 10);
    assert_eq!(q.reserve(), r(1, 10, TOTAL.ram_kb / 10 + 1, TOTAL.vram_kb / 10 + 1));
    assert_eq!(b.machine.cpu_threads, 3, "la seconda prende solo quello che resta");
}

#[test]
fn in_attesa_restituisce_la_parte_non_fissa() {
    let (mut q, mut bus, mut sb) = setup();
    let mut app = AppLayer::new(1, sb.launch(&mut q, &mut bus, 1, &GAME).unwrap());
    round(&mut q, &mut bus, &mut sb, &mut app, Call::Want(GAME.max));
    let g = round(&mut q, &mut bus, &mut sb, &mut app, Call::Idle);
    assert_eq!(g, Reply::Granted(GAME.min), "torna al minimo");
    assert_eq!(app.machine.cpu_threads, 1);
}

#[test]
fn revoca_toglie_permesso_e_risorse_senza_ridarle() {
    let (mut q, mut bus, mut sb) = setup();
    let app_m = AppManifest { min: r(1, 0, 4096, 0), ..GAME };
    let mut app = AppLayer::new(1, sb.launch(&mut q, &mut bus, 1, &app_m).unwrap());
    round(&mut q, &mut bus, &mut sb, &mut app, Call::Want(r(2, 30, 8192, 8192)));
    assert_eq!(sb.revoke(&mut q, 1, Caps::DISPLAY), Some(r(2, 0, 8192, 0)));
    assert!(!sb.caps(1).unwrap().has(Caps::DISPLAY));
    round(&mut q, &mut bus, &mut sb, &mut app, Call::Want(r(2, 30, 8192, 8192)));
    assert_eq!(app.machine.gpu_pct, 0, "il permesso non torna chiedendo");
}

#[test]
fn revoca_di_un_permesso_necessario_chiude_l_app() {
    let (mut q, mut bus, mut sb) = setup();
    sb.launch(&mut q, &mut bus, 1, &GAME).unwrap();
    assert_eq!(sb.revoke(&mut q, 1, Caps::DISPLAY), None);
    assert_eq!(sb.grant(1), None);
    assert_eq!(q.granted(), Res::default());
}

#[test]
fn uscita_restituisce_tutto_e_chiude_l_app() {
    let (mut q, mut bus, mut sb) = setup();
    let mut app = AppLayer::new(1, sb.launch(&mut q, &mut bus, 1, &GAME).unwrap());
    round(&mut q, &mut bus, &mut sb, &mut app, Call::Want(GAME.max));
    round(&mut q, &mut bus, &mut sb, &mut app, Call::Exit);
    assert_eq!(q.granted(), Res::default());
    assert_eq!(sb.grant(1), None);
    assert_eq!(round(&mut q, &mut bus, &mut sb, &mut app, Call::Idle), Reply::Denied(Deny::UnknownApp));
}

#[test]
fn messaggi_non_validi_e_id_sbagliati() {
    let (mut q, mut bus, mut sb) = setup();
    assert_eq!(sb.launch(&mut q, &mut bus, MONO, &GAME), Err(SandboxError::BadId));
    assert_eq!(sb.launch(&mut q, &mut bus, 9, &GAME), Err(SandboxError::BadId));
    let bad = AppManifest { min: r(5, 0, 0, 0), max: r(4, 0, 4096, 0), ..TEXT };
    assert_eq!(sb.launch(&mut q, &mut bus, 2, &bad), Err(SandboxError::BadManifest));
    let gpu_senza_display = AppManifest { min: r(1, 5, 0, 0), ..TEXT };
    assert_eq!(sb.launch(&mut q, &mut bus, 2, &gpu_senza_display), Err(SandboxError::BadManifest));
    sb.launch(&mut q, &mut bus, 1, &GAME).unwrap();
    assert_eq!(sb.launch(&mut q, &mut bus, 1, &GAME), Err(SandboxError::BadId));
    bus.send(1, MONO, &[9; 12]).unwrap();
    sb.serve(&mut q, &mut bus);
    let mut app = AppLayer::new(1, GAME.min);
    assert_eq!(app.poll(&mut bus), Some(Reply::Denied(Deny::BadCall)));
    // Un'app non può parlare con un'altra: nessuna regola app → app.
    assert!(bus.send(1, 2, &[0; 12]).is_err());
}

#[test]
fn codifica_neutra_andata_e_ritorno() {
    for c in [Call::Want(r(4, 25, 70_000, 3)), Call::Idle, Call::Exit] {
        assert_eq!(Call::decode(&c.encode()), Some(c));
    }
    for p in [Reply::Granted(r(1, 2, 3, 4)), Reply::Denied(Deny::Quota)] {
        assert_eq!(Reply::decode(&p.encode()), Some(p));
    }
    assert_eq!(Call::decode(&[1, 0, 0]), None);
}

#[test]
fn prova_di_avvio_passa() {
    assert!(haiku_mk::sandbox::selftest());
}
