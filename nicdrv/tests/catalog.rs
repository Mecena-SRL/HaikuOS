//! Catalogo generato dai sorgenti di Linux: tabelle ordinate, schede note riconosciute con la
//! famiglia, la licenza e il firmware giusti.
use haiku_nicdrv::catalog::{self, Fw, Kind, Lic};
use haiku_nicdrv::{igb, pcnet, rtl8139};

#[test]
fn tabelle_grandi_e_ordinate() {
    let (pci, usb) = catalog::counts();
    assert!(pci > 1000, "{pci} ID PCI");
    assert!(usb > 2000, "{usb} ID USB");
    assert!(catalog::families().len() > 150);
}

#[test]
fn schede_madri_e_wifi_comuni() {
    let r = catalog::pci(0x10EC, 0x8168).unwrap(); // RTL8111/8168
    assert_eq!((r.linux, r.kind, r.lic, r.ours), ("ethernet/realtek/r8169", Kind::Ethernet, Lic::Gpl, Some("r8169")));
    let r = catalog::pci(0x10EC, 0x8125).unwrap(); // RTL8125 2,5 GbE
    assert_eq!(r.linux, "ethernet/realtek/r8169");
    let i = catalog::pci(0x8086, 0x15F3).unwrap(); // I225-V
    assert_eq!(i.linux, "ethernet/intel/igc");
    let w = catalog::pci(0x8086, 0x2723).unwrap(); // Wi-Fi 6 AX200
    assert_eq!((w.linux, w.kind, w.lic, w.fw), ("wireless/intel/iwlwifi", Kind::Wifi, Lic::Permissive, Fw::Closed));
    let m = catalog::pci(0x14C3, 0x0608).unwrap(); // MediaTek MT7921
    assert_eq!((m.linux, m.lic, m.fw), ("wireless/mediatek/mt76", Lic::Permissive, Fw::Closed));
    let q = catalog::pci(0x17CB, 0x1103).unwrap(); // Qualcomm QCA6390/WCN6855
    assert_eq!(q.linux, "wireless/ath/ath11k");
}

#[test]
fn nostri_driver_nel_catalogo() {
    for &(v, d) in rtl8139::IDS {
        let f = catalog::pci(v, d).unwrap_or_else(|| panic!("{v:04x}:{d:04x}"));
        assert_eq!(f.ours, Some("rtl8139"), "{v:04x}:{d:04x} {}", f.linux);
    }
    for &(v, d) in pcnet::IDS {
        assert_eq!(catalog::pci(v, d).unwrap().ours, Some("pcnet"));
    }
    for &(v, d) in igb::IDS {
        assert_eq!(catalog::pci(v, d).unwrap().ours, Some("igb"), "{v:04x}:{d:04x}");
    }
    assert_eq!(catalog::pci(0x8086, 0x100E).unwrap().ours, Some("e1000"));
    assert_eq!(catalog::pci(0x1AF4, 0x1000).unwrap().ours, Some("virtio-net"));
}

#[test]
fn usb_wifi_modem_e_classi() {
    let a = catalog::usb(0x0CF3, 0x9271).unwrap(); // AR9271
    assert_eq!((a.linux, a.fw, a.ours), ("wireless/ath/ath9k", Fw::Open, Some("ar9271")));
    let r = catalog::usb(0x0BDA, 0x8153).unwrap(); // RTL8153, adattatori USB 3
    assert_eq!((r.linux, r.kind), ("usb/r8152", Kind::UsbEthernet));
    let q = catalog::usb(0x2C7C, 0x0125).unwrap(); // Quectel EC25
    assert!(q.kind == Kind::Wwan || q.kind == Kind::Modem, "{}", q.linux);
    let e = catalog::usb_class(2, 6, 0).unwrap();
    assert_eq!((e.linux, e.ours), ("usb/cdc_ether", Some("usb-net")));
    // Un chip Realtek sta anche in `cdc_ether`, che lo nomina solo per lasciarlo a `r8152`.
    assert!(catalog::usb_all(0x0BDA, 0x8153).any(|f| f.linux == "usb/r8152"));
    assert!(catalog::usb_all(0x18D1, 0xFFFF).next().is_none());
    assert_eq!(catalog::usb_class(2, 13, 0).unwrap().linux, "usb/cdc_ncm");
    let acm = catalog::usb_class(2, 2, 1).unwrap(); // modem AT (V.250)
    assert_eq!((acm.linux, acm.kind), ("modem/cdc-acm", Kind::Modem));
    assert_eq!(catalog::usb_class(0xE0, 1, 3).unwrap().linux, "usb/rndis_host");
}

#[test]
fn sconosciute_e_classi_pci() {
    assert_eq!(catalog::pci(0xFFFF, 0x0001), None);
    assert_eq!(catalog::pci_class(0x02, 0x00), Some(Kind::Ethernet));
    assert_eq!(catalog::pci_class(0x02, 0x80), Some(Kind::Wifi));
    assert_eq!(catalog::pci_class(0x07, 0x03), Some(Kind::Modem));
    assert_eq!(catalog::pci_class(0x01, 0x06), None);
    let r = catalog::pci(0x10EC, 0x8127).unwrap();
    assert!(catalog::advice(r).contains("non ancora per questo modello"));
    let i = catalog::pci(0x1011, 0x0019).unwrap(); // tulip
    assert!(catalog::advice(i).contains("datasheet"));
}

#[test]
fn bluetooth_e_kernel_derivati() {
    use haiku_nicdrv::catalog::{SRC_ANDROID, SRC_ASAHI, SRC_LINUX, SRC_OPENHARMONY, SRC_STEAMOS};
    // Intel AX200 Bluetooth (USB 8087:0029): btusb, patch del produttore chiusa.
    let b = catalog::usb(0x8087, 0x0029).unwrap();
    assert_eq!((b.linux, b.kind, b.ours), ("bluetooth/btusb", Kind::Bluetooth, Some("btusb")));
    // Bluetooth dei Mac T2 e Apple Silicon (BCM4377, PCIe).
    let a = catalog::pci(0x14E4, 0x5FA0).unwrap();
    assert_eq!((a.linux, a.kind), ("bluetooth/hci_bcm4377", Kind::Bluetooth));
    assert_eq!(b.src & (SRC_LINUX | SRC_ANDROID | SRC_STEAMOS | SRC_ASAHI), SRC_LINUX | SRC_ANDROID | SRC_STEAMOS | SRC_ASAHI);
    // ID che c'è solo in SteamOS (rtw89 USB).
    assert_eq!(catalog::usb(0x057C, 0x8701).unwrap().linux, "wireless/realtek/rtw89");
    // Driver tolto da Linux ma ancora in OpenHarmony 5.10 (orinoco).
    let o = catalog::families().iter().find(|f| f.linux == "wireless/intersil/orinoco").unwrap();
    assert_eq!(o.src, SRC_OPENHARMONY);
}
