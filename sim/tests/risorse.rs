use haiku_alloc_sim::resource::*;

const ALL: &[Arch] = &[Arch::Gba, Arch::Arm64, Arch::X86_64];
const ARM_X86: &[Arch] = &[Arch::Arm64, Arch::X86_64];

fn m(name: &'static str, archs: &'static [Arch], required: bool, bytes: usize) -> Manifest {
    Manifest { name, kind: Kind::Gpu, archs, required, bytes, queue_depth: 2, deps: &[] }
}

fn t(arch: Option<Arch>, ram: usize) -> Target {
    Target { arch, ram_free: ram }
}

#[test]
fn opzionale_incompatibile_saltato() {
    let ms = [m("cpu", ALL, true, 10), m("gpu-nvidia", ARM_X86, false, 10)];
    let p = plan(t(Some(Arch::Gba), 100), &ms).unwrap();
    assert_eq!(p.active.as_slice(), &["cpu"]);
    assert_eq!(p.skipped.as_slice(), &["gpu-nvidia"]);
}

#[test]
fn richiesto_incompatibile_blocca_tutto() {
    let ms = [m("cpu", ALL, true, 10), m("cpu-x86", ARM_X86, true, 10)];
    assert_eq!(
        plan(t(Some(Arch::Gba), 100), &ms),
        Err(PlanError::RequiredIncompatible("cpu-x86"))
    );
}

#[test]
fn ram_insufficiente_blocca_tutto() {
    let ms = [m("cpu", ALL, true, 60)];
    assert_eq!(
        plan(t(Some(Arch::Gba), 50), &ms),
        Err(PlanError::NotEnoughRam { need: 60, have: 50 })
    );
}

#[test]
fn architettura_sconosciuta_non_carica_nulla() {
    let ms = [m("cpu", ALL, true, 10)];
    assert_eq!(plan(t(None, 100), &ms), Err(PlanError::UnknownArch));
}

#[test]
fn attivazione_fallita_fa_rollback_in_ordine_inverso() {
    let ms = [m("a", ALL, true, 1), m("b", ALL, true, 1), m("c", ALL, true, 1)];
    let err = activate(&ms, |x| x.name == "c").unwrap_err();
    assert_eq!(err.failed, "c");
    assert_eq!(err.rolled_back.as_slice(), &["b", "a"]);
}

#[test]
fn due_gpu_lavorano_in_parallelo_senza_mescolare_i_risultati() {
    let ms = [m("gpu-cpu", ALL, true, 1), m("gpu-amd", ARM_X86, false, 1)];
    let mut ds = activate(&ms, |_| false).unwrap();
    ds[0].submit(Request { id: 1, op: 10 }).unwrap();
    ds[0].submit(Request { id: 2, op: 20 }).unwrap();
    ds[1].submit(Request { id: 7, op: 70 }).unwrap();

    assert_eq!(tick(&mut ds), 2); // un passo per driver nello stesso giro
    assert_eq!(ds[1].take_completions().collect::<Vec<_>>(), vec![Completion { id: 7, result: Ok(71) }]);
    assert_eq!(tick(&mut ds), 1);
    assert_eq!(
        ds[0].take_completions().collect::<Vec<_>>(),
        vec![
            Completion { id: 1, result: Ok(11) },
            Completion { id: 2, result: Ok(21) },
        ]
    );
}

#[test]
fn coda_piena_rifiuta() {
    let mut d = Driver::new(m("gpu", ALL, true, 1));
    d.submit(Request { id: 1, op: 0 }).unwrap();
    d.submit(Request { id: 2, op: 0 }).unwrap();
    assert_eq!(d.submit(Request { id: 3, op: 0 }), Err(Error::Full));
}

#[test]
fn stop_di_un_driver_non_tocca_gli_altri() {
    let ms = [m("a", ALL, true, 1), m("b", ALL, true, 1)];
    let mut ds = activate(&ms, |_| false).unwrap();
    ds[0].submit(Request { id: 1, op: 0 }).unwrap();
    ds[0].stop();
    assert_eq!(ds[0].take_completions().collect::<Vec<_>>(), vec![Completion { id: 1, result: Err(Error::Stopped) }]);
    assert_eq!(ds[0].submit(Request { id: 2, op: 0 }), Err(Error::Stopped));
    ds[1].submit(Request { id: 9, op: 0 }).unwrap();
    tick(&mut ds);
    assert_eq!(ds[1].take_completions().collect::<Vec<_>>(), vec![Completion { id: 9, result: Ok(1) }]);
}

// ---- dipendenze tra microkernel ----

use haiku_alloc_sim::{cpu::CPU_MANIFEST, crypto::CRYPTO_MANIFEST, memory::MEMORY_MANIFEST};
use haiku_alloc_sim::{gpu::{GPU_EXTERNAL, GPU_GENERIC}, storage::STORAGE_MANIFEST, swap::SWAP_MANIFEST};
use haiku_alloc_sim::resource::ordered;

#[test]
fn ordine_di_attivazione_segue_le_dipendenze() {
    // Dati apposta in ordine sbagliato: swap prima di storage e crypto, GPU prima della memoria.
    let ms = [SWAP_MANIFEST, GPU_EXTERNAL, GPU_GENERIC, MEMORY_MANIFEST, STORAGE_MANIFEST, CRYPTO_MANIFEST, CPU_MANIFEST];
    let p = plan(t(Some(Arch::X86_64), 1 << 20), &ms).unwrap();
    let order = p.active.as_slice();
    let pos = |n: &str| order.iter().position(|x| *x == n).unwrap();
    assert!(pos("cpu-generic") < pos("memory-generic"));
    assert!(pos("memory-generic") < pos("gpu-generic"));
    assert!(pos("gpu-generic") < pos("gpu-external"));
    assert!(pos("storage-generic") < pos("swap-lzss-ascon"));
    assert!(pos("crypto-ascon") < pos("swap-lzss-ascon"));
    let names: Vec<_> = ordered(&p, &ms).map(|m| m.name).collect();
    assert_eq!(names, order);
    assert!(activate(&ordered(&p, &ms).cloned().collect::<Vec<_>>(), |_| false).is_ok());
}

#[test]
fn dipendenza_mancante_bloccante() {
    let ms = [SWAP_MANIFEST, STORAGE_MANIFEST];
    assert_eq!(
        plan(t(Some(Arch::Gba), 1 << 20), &ms),
        Err(PlanError::MissingDep { name: "swap-lzss-ascon", kind: Kind::Crypto })
    );
}

#[test]
fn nomi_duplicati_rifiutati() {
    let ms = [m("a", &[Arch::Gba], true, 1), m("a", &[Arch::Gba], true, 1)];
    assert_eq!(plan(t(Some(Arch::Gba), 100), &ms), Err(PlanError::Duplicate("a")));
}

#[test]
fn ciclo_rilevato() {
    let a = Manifest { name: "a", kind: Kind::Audio, archs: &[Arch::Gba], required: true, bytes: 1, queue_depth: 1, deps: &[Kind::Power] };
    let b = Manifest { name: "b", kind: Kind::Power, archs: &[Arch::Gba], required: true, bytes: 1, queue_depth: 1, deps: &[Kind::Audio] };
    assert_eq!(plan(t(Some(Arch::Gba), 100), &[a, b]), Err(PlanError::Cycle));
}

#[test]
fn ram_enorme_non_va_in_overflow() {
    let ms = [m("a", &[Arch::Gba], true, usize::MAX), m("b", &[Arch::Gba], true, usize::MAX)];
    assert!(matches!(plan(t(Some(Arch::Gba), 100), &ms), Err(PlanError::NotEnoughRam { .. })));
}
