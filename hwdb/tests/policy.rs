//! Regole sulla tabella: licenze, stato coerente con i file del repo, abbinamenti noti.

use haiku_hwdb::*;
use std::collections::HashSet;
use std::path::Path;

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
}

#[test]
fn names_are_unique() {
    let mut seen = HashSet::new();
    for e in ENTRIES {
        assert!(seen.insert(e.driver), "driver duplicato: {}", e.driver);
    }
}

#[test]
fn every_entry_has_sources_and_archs() {
    for e in ENTRIES {
        assert!(!e.sources.is_empty(), "{}: nessuna fonte", e.driver);
        assert!(!e.matches.is_empty(), "{}: nessuna regola di abbinamento", e.driver);
        assert!(!e.archs.is_empty() || e.note.contains("Arm32"), "{}: archs vuoto senza nota Arm32", e.driver);
    }
}

/// Il codice con licenza non compatibile non si copia: si leggono solo i fatti.
#[test]
fn only_permissive_sources_are_copied() {
    for e in ENTRIES {
        for s in e.sources {
            if s.reuse == Reuse::Verbatim {
                assert!(s.licence.copy_ok(), "{}: copia di {} con licenza {:?}", e.driver, s.path, s.licence);
            }
            assert_ne!(s.licence, Licence::Proprietary, "{}: fonte proprietaria {}", e.driver, s.path);
        }
    }
}

#[test]
fn gpl_and_apple_sources_are_facts_only() {
    for e in ENTRIES {
        for s in e.sources {
            if matches!(s.licence, Licence::Gpl2 | Licence::Apsl2) {
                assert_eq!(s.reuse, Reuse::Facts, "{}: {}", e.driver, s.path);
            }
        }
    }
}

#[test]
fn a_source_that_was_read_names_its_file() {
    for e in ENTRIES {
        for s in e.sources {
            if !s.read.is_empty() {
                assert!(!s.path.is_empty(), "{}: letto ma senza percorso", e.driver);
            }
        }
    }
}

/// Lo stato dichiarato deve corrispondere a un file vero: niente "fatto" senza codice.
#[test]
fn state_matches_repo_files() {
    for e in ENTRIES {
        match e.state {
            State::Planned => assert!(e.repo.is_empty(), "{}: da fare ma con file {}", e.driver, e.repo),
            State::Done | State::Written => {
                assert!(!e.repo.is_empty(), "{}: senza file", e.driver);
                assert!(root().join(e.repo).is_file(), "{}: manca il file {}", e.driver, e.repo);
            }
        }
        if e.state == State::Written {
            assert!(!e.note.is_empty(), "{}: scritto ma senza nota su cosa non è provato", e.driver);
        }
    }
}

#[test]
fn firmware_entries_explain_themselves() {
    for e in ENTRIES.iter().filter(|e| e.firmware == Firmware::Sandbox) {
        assert!(!e.note.is_empty(), "{}: firmware senza nota", e.driver);
    }
}

fn pci(vendor: u16, device: u16, class: u8, sub: u8, prog: u8) -> Id<'static> {
    Id { pci: Some(Pci { vendor, device, class, sub, prog }), ..Default::default() }
}

fn names(id: &Id) -> Vec<&'static str> {
    let mut out = [&ENTRIES[0]; 8];
    let n = lookup(id, &mut out);
    out[..n].iter().map(|e| e.driver).collect()
}

#[test]
fn intel_82574l_goes_to_e1000() {
    assert_eq!(names(&pci(0x8086, 0x10D3, 0x02, 0x00, 0)), ["net-e1000"]);
}

#[test]
fn realtek_8168_has_a_driver_not_yet_proven() {
    let n = names(&pci(0x10EC, 0x8168, 0x02, 0x00, 0));
    assert_eq!(n, ["net-r8169"]);
    assert_eq!(by_driver("net-r8169").unwrap().state, State::Written);
}

#[test]
fn gtx_1060_tries_nvidia_then_gsp_then_generic() {
    // GP106: 10de:1c03, classe 03:00. Il chip vero lo sceglie PMC_BOOT_0 nel driver.
    assert_eq!(names(&pci(0x10DE, 0x1C03, 0x03, 0x00, 0)), ["gpu-nvidia", "gpu-nvidia-gsp", "gpu-vbe"]);
}

#[test]
fn amd_and_intel_gpus_fall_back_to_generic() {
    assert_eq!(names(&pci(0x1002, 0x73BF, 0x03, 0x00, 0)), ["gpu-amd", "gpu-vbe"]);
    assert_eq!(names(&pci(0x8086, 0x9A49, 0x03, 0x00, 0)), ["gpu-intel", "gpu-vbe"]);
}

#[test]
fn t2_and_wifi_of_the_mac() {
    assert_eq!(names(&pci(0x106B, 0x1801, 0x08, 0x80, 0)), ["input-t2-keyboard"]);
    assert_eq!(names(&pci(0x14E4, 0x4488, 0x02, 0x80, 0)), ["wifi-brcmfmac"]);
    assert_eq!(names(&pci(0x14E4, 0x5FA0, 0x0D, 0x11, 0)), ["bt-bcm4377"]);
}

#[test]
fn storage_and_usb_by_class() {
    assert_eq!(names(&pci(0x144D, 0xA808, 0x01, 0x08, 0x02)), ["storage-nvme"]);
    assert_eq!(names(&pci(0x8086, 0xA36D, 0x0C, 0x03, 0x30)), ["usb-xhci"]);
    assert_eq!(names(&pci(0x8086, 0x2658, 0x0C, 0x03, 0x00)), ["usb-uhci"]);
}

#[test]
fn xbox_by_interface_class() {
    let id = Id { usb: Some(Usb { vid: 0x1BAD, pid: 0xF016, class: 0xFF, sub: 0x5D, proto: 1 }), ..Default::default() };
    assert_eq!(names(&id), ["input-gamepad-xbox"]);
}

#[test]
fn steam_deck_controller_then_generic_hid() {
    let id = Id { usb: Some(Usb { vid: 0x28DE, pid: 0x1205, class: 0x03, sub: 0, proto: 0 }), ..Default::default() };
    assert_eq!(names(&id), ["input-steam-deck", "input-usb-hid"]);
}

#[test]
fn device_tree_and_acpi() {
    assert_eq!(names(&Id { dt: &["apple,aic2"], ..Default::default() }), ["irq-apple-aic"]);
    assert_eq!(names(&Id { dt: &["apple,t8103-dart"], ..Default::default() }), ["iommu-apple-dart"]);
    assert_eq!(names(&Id { acpi: &["APP000B"], ..Default::default() }), ["platform-apple-gmux"]);
    assert_eq!(names(&Id { dt: &["qcom,msm-uartdm-v1.3", "qcom,msm-uartdm"], ..Default::default() }), ["serial-msm"]);
}

#[test]
fn cpu_vendor_gets_pstate_and_microcode() {
    let n = names(&Id { cpu: Some("GenuineIntel"), ..Default::default() });
    assert_eq!(n, ["cpu-pstate-intel", "cpu-microcode-intel"]);
}

#[test]
fn unknown_device_matches_nothing() {
    assert!(names(&pci(0xDEAD, 0xBEEF, 0xFE, 0, 0)).is_empty());
}

#[test]
fn counts_add_up() {
    let (d, w, p) = counts();
    assert_eq!(d + w + p, ENTRIES.len());
    assert!(d > 0 && w > 0 && p > 0);
}
