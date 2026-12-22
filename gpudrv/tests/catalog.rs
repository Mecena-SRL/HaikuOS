use haiku_gpudrv::catalog::{adreno, mali, nvidia, of, pci, Fam, Firmware, Found, Goal, Reuse};

fn who(f: Option<Found>) -> (Fam, &'static str) {
    let f = f.expect("non riconosciuta");
    (f.family.fam, f.chip.unwrap_or(""))
}

#[test]
fn macchine_di_ivan() {
    // Desktop: GTX 1060, dal registro e (senza registro) solo la marca.
    assert_eq!(who(nvidia(0x1360_00a1)), (Fam::Pascal, "GP106"));
    assert_eq!(nvidia(0x1360_00a1).unwrap().to_string(), "NVIDIA GP106 (Pascal, GTX 1000)");
    // MacBook Pro 16" 2019: UHD 630 e Radeon Pro 5300M/5500M.
    assert_eq!(who(pci(0x8086, 0x3e9b)), (Fam::IntelGen9, "Coffee Lake GT2"));
    assert_eq!(who(pci(0x1002, 0x7340)), (Fam::Gfx10, "Navi 14"));
    // Nexus 7 2013 e macchina virtuale.
    assert_eq!(who(of("qcom,adreno-320.2")).0, Fam::Adreno3);
    assert_eq!(pci(0x1af4, 0x1050).unwrap().to_string(), "QEMU virtio-gpu");
}

#[test]
fn ogni_marca() {
    for (v, d, f) in [
        (0x8086, 0x46a6, Fam::IntelXe), (0x8086, 0xe20b, Fam::IntelXe2), (0x8086, 0x7121, Fam::I810), (0x8086, 0x2562, Fam::IntelGen2),
        (0x1002, 0x7550, Fam::Gfx12), (0x1002, 0x744c, Fam::Gfx11), (0x1002, 0x163f, Fam::Gfx103), (0x1002, 0x5046, Fam::Rage128),
        (0x1002, 0x5159, Fam::R100), (0x1a03, 0x2000, Fam::Bmc), (0x102b, 0x0522, Fam::Bmc), (0x102b, 0x0525, Fam::Matrox), (0x121a, 0x0005, Fam::Voodoo),
        (0x15ad, 0x0405, Fam::Vmware), (0x1b36, 0x0100, Fam::Qxl), (0x1023, 0x9880, Fam::Trident), (0x6766, 0x3d00, Fam::Arise), (0x0731, 0x9100, Fam::Jingjia),
        (0x1ed5, 0x0201, Fam::Moore), (0x4c54, 0x5000, Fam::Cinesi), (0x12d2, 0x0018, Fam::Riva),
    ] {
        assert_eq!(who(pci(v, d)).0, f, "{v:04x}:{d:04x}");
    }
    // Modello mai visto di una marca nota: la famiglia più recente, senza inventare il chip.
    assert_eq!(who(pci(0x8086, 0xfff0)), (Fam::IntelXe2, ""));
    assert!(pci(0xabcd, 1).is_none());
}

#[test]
fn registri_di_identita() {
    assert_eq!(who(nvidia(0x2000_4000)).0, Fam::Riva);
    assert_eq!(who(nvidia(0x2010_4000)).0, Fam::Riva);
    assert_eq!(who(nvidia(0x0ea0_00a2)), (Fam::Kepler, "GK20A"));
    assert_eq!(who(nvidia(0x1b20_00a1)).0, Fam::Blackwell);
    // Un chip Blackwell che non è in tabella resta Blackwell; una scheda staccata non è niente.
    assert_eq!(who(nvidia(0x1b80_00a1)), (Fam::Blackwell, ""));
    assert!(nvidia(!0).is_none());
    assert_eq!(who(mali(0x0750_0011)), (Fam::Midgard, "Mali T760"));
    assert_eq!(who(mali(0x7212_0000)), (Fam::Bifrost, "Mali G52"));
    assert_eq!(who(mali(0xa867_0000)), (Fam::ValhallCsf, "Mali G610"));
    assert_eq!(who(of("apple,agx-t8103")).0, Fam::Agx);
    assert_eq!(who(of("arm,mali-450")).0, Fam::Utgard);
    assert_eq!(who(adreno(740)).0, Fam::Adreno7);
    assert!(of("qcom,adreno").is_none() && of("arm,cortex-a53").is_none());
}

#[test]
fn famiglie_oneste() {
    let i = |f: Fam| f.info();
    assert_eq!((i(Fam::Pascal).fw, i(Fam::Pascal).goal), (Firmware::Signed, Goal::Full));
    assert_eq!((i(Fam::IntelGen9).fw, i(Fam::IntelGen9).reuse), (Firmware::None, Reuse::Free));
    assert_eq!(i(Fam::Matrox).reuse, Reuse::Facts);
    assert_eq!((i(Fam::Moore).reuse, i(Fam::Moore).goal), (Reuse::Nothing, Goal::Name));
    // L'enum e la tabella vanno di pari passo.
    for f in [Fam::Virtio, Fam::Gfx10, Fam::Agx, Fam::Vecchie] {
        assert_eq!(i(f).fam, f);
    }
}
