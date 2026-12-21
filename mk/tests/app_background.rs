//! App in background: solo con `BACKGROUND`, quota al minimo finché non torna in primo piano.
use haiku_caps::Caps;
use haiku_mk::bus::Bus;
use haiku_mk::ledger::{Ledger, Res};
use haiku_mk::sandbox::{AppManifest, Call, Reply, Sandboxes};

const MIN: Res = Res { cpu_threads: 1, gpu_pct: 0, ram_kb: 64, vram_kb: 0 };
const BIG: Res = Res { cpu_threads: 4, gpu_pct: 0, ram_kb: 4096, vram_kb: 0 };

fn launch(caps: Caps) -> (Sandboxes<4>, Ledger<4>) {
    let mut q = Ledger::<4>::new(Res { cpu_threads: 8, gpu_pct: 100, ram_kb: 1 << 20, vram_kb: 0 }, 10, Res::default());
    let mut bus = Bus::<4, 4>::new(4);
    let mut sb = Sandboxes::<4>::default();
    sb.launch(&mut q, &mut bus, 1, &AppManifest { name: "bg", caps, min: MIN, max: BIG }).unwrap();
    assert_eq!(sb.handle(&mut q, 1, Call::Want(BIG)), Reply::Granted(BIG));
    (sb, q)
}

#[test]
fn senza_permesso_si_ferma() {
    let (mut sb, mut q) = launch(Caps::DISPLAY);
    assert_eq!(sb.set_background(&mut q, 1, true), Some(false));
    assert!(!sb.may_run(1));
    assert_eq!(sb.set_background(&mut q, 1, false), Some(true));
    assert_eq!(sb.set_background(&mut q, 2, true), None);
}

#[test]
fn col_permesso_gira_col_minimo() {
    let (mut sb, mut q) = launch(Caps::BACKGROUND);
    assert_eq!(sb.set_background(&mut q, 1, true), Some(true));
    assert_eq!(sb.grant(1), Some(MIN));
    // In background non può crescere.
    assert_eq!(sb.handle(&mut q, 1, Call::Want(BIG)), Reply::Granted(MIN));
    // In primo piano sì.
    sb.set_background(&mut q, 1, false);
    assert_eq!(sb.handle(&mut q, 1, Call::Want(BIG)), Reply::Granted(BIG));
}

#[test]
fn revoca_del_permesso_ferma_l_app() {
    let (mut sb, mut q) = launch(Caps::BACKGROUND);
    sb.set_background(&mut q, 1, true);
    sb.revoke(&mut q, 1, Caps::BACKGROUND);
    assert!(!sb.may_run(1));
}
