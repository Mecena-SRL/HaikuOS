//! Tabella delle voci. Dove `read` è `"v6.8"` il file è stato letto (ID, flusso, intestazione) il
//! 21/12/2026 da `raw.githubusercontent.com/torvalds/linux/v6.8/<percorso>` e la licenza è la riga
//! SPDX del file. Dove `read` è vuoto la fonte è attesa ma **non letta**: da verificare.

use crate::Firmware::{None as NoFw, Sandbox};
use crate::Licence as L;
use crate::Match::*;
use crate::Origin as O;
use crate::Reuse::{Facts, Verbatim};
use crate::State::*;
use crate::{Entry, Source};
use haiku_mk::{Arch, Kind};

const X86: &[Arch] = &[Arch::X86_64];
const ARM: &[Arch] = &[Arch::Arm64];
const BOTH: &[Arch] = &[Arch::X86_64, Arch::Arm64];
/// ARM a 32 bit (`armv7/`, Nexus 7): non è ancora in `haiku_mk::Arch` (il kernel armv7 non usa
/// `plan`), quindi l'elenco è vuoto e la nota dice "Arm32".
const ARM32: &[Arch] = &[];

/// Linux v6.8 letto: si prendono i fatti, il codice è riscritto.
const fn lx(path: &'static str, licence: L) -> Source {
    Source { origin: O::Linux, licence, reuse: Facts, path, read: "v6.8" }
}
/// Specifica pubblica.
const fn spec(name: &'static str) -> Source {
    Source { origin: O::Spec, licence: L::Spec, reuse: Facts, path: name, read: "" }
}
/// Fonte attesa ma non letta.
const fn unread(origin: O, licence: L, path: &'static str) -> Source {
    Source { origin, licence, reuse: Facts, path, read: "" }
}

const fn e(
    driver: &'static str,
    kind: Kind,
    archs: &'static [Arch],
    matches: &'static [crate::Match],
    sources: &'static [Source],
    state: crate::State,
    repo: &'static str,
    note: &'static str,
) -> Entry {
    Entry { driver, kind, archs, matches, sources, firmware: NoFw, state, repo, note }
}

const fn with_fw(mut x: Entry) -> Entry {
    x.firmware = Sandbox;
    x
}

pub const ENTRIES: &[Entry] = &[
    // ---- CPU ----
    e("cpu-pstate-intel", Kind::Cpu, X86, &[Cpu("GenuineIntel")],
        &[lx("drivers/cpufreq/intel_pstate.c", L::Gpl2), spec("Intel SDM vol. 3, MSR IA32_HWP_*")],
        Written, "cpu/src/pstate.rs", "HWP da Skylake, rapporto fisso da Sandy Bridge a Broadwell; sul modello, mai su una CPU vera"),
    e("cpu-pstate-amd", Kind::Cpu, X86, &[Cpu("AuthenticAMD")],
        &[lx("drivers/cpufreq/amd-pstate.c", L::Gpl2), spec("AMD PPR, CPPC")],
        Written, "cpu/src/pstate.rs", "CPPC coi registri MSR; sul modello, mai su una CPU vera"),
    with_fw(e("cpu-microcode-intel", Kind::Cpu, X86, &[Cpu("GenuineIntel")],
        &[lx("arch/x86/kernel/cpu/microcode/intel.c", L::Gpl2)],
        Written, "x86/kernel/src/microcode.rs", "file di Intel non modificati, con la licenza accanto (docs/microcode.md); mai provato su una CPU vera")),
    with_fw(e("cpu-microcode-amd", Kind::Cpu, X86, &[Cpu("AuthenticAMD")],
        &[lx("arch/x86/kernel/cpu/microcode/amd.c", L::Gpl2)],
        Written, "x86/kernel/src/microcode.rs", "come Intel, con le revisioni minime di AMD")),
    e("cpu-dt-freq", Kind::Cpu, ARM, &[Dt("arm,cortex-a53")],
        &[lx("drivers/cpufreq/cpufreq-dt.c", L::Gpl2)],
        Planned, "", "tabelle operating-points dal device tree; nessun cambio di frequenza oggi"),
    // ---- Interrupt, timer, IOMMU, seriale ARM ----
    e("irq-gicv3", Kind::Cpu, ARM, &[Dt("arm,gic-v3")],
        &[lx("drivers/irqchip/irq-gic-v3.c", L::Gpl2), spec("ARM IHI 0069 (GICv3)")],
        Done, "arm64/src/gic.rs", "GICv2, v3 e v4 all'indirizzo del device tree; provato in QEMU virt, anche da EL2; niente ITS né LPI"),
    e("irq-apple-aic", Kind::Cpu, ARM, &[Dt("apple,aic"), Dt("apple,aic2"), Dt("apple,t8103-aic")],
        &[lx("drivers/irqchip/irq-apple-aic.c", L::Gpl2), unread(O::Asahi, L::Mit, "m1n1 (src/aic.c)"),
          unread(O::Xnu, L::Apsl2, "pexpert/ (solo per capire la struttura del device tree)")],
        Planned, "", "AIC e FIQ del timer; per partire su Apple Silicon"),
    e("timer-armv8", Kind::Cpu, ARM, &[Dt("arm,armv8-timer")],
        &[lx("drivers/clocksource/arm_arch_timer.c", L::Gpl2)],
        Done, "arm64/src/timer.rs", "timer virtuale; provato in QEMU virt"),
    e("iommu-apple-dart", Kind::Memory, ARM, &[Dt("apple,t8103-dart"), Dt("apple,t6000-dart"), Dt("apple,t8110-dart")],
        &[lx("drivers/iommu/apple-dart.c", L::Gpl2)],
        Planned, "", "senza DART i periferici Apple non fanno DMA"),
    e("serial-msm", Kind::Input, ARM32, &[Dt("qcom,msm-uartdm-v1.3")],
        &[lx("drivers/tty/serial/msm_serial.c", L::Gpl2), Source { origin: O::Android, licence: L::Gpl2, reuse: Facts, path: "kernel/msm drivers/tty/serial/msm_serial_hs.c", read: "android-msm-flo-3.4-lollipop-mr1" }],
        Planned, "", "Arm32: Nexus 7 2013 (APQ8064 Krait), seriale per il primo avvio; manca Arch::Arm32 in haiku-mk"),
    // ---- Rete cablata ----
    e("net-e1000", Kind::Network, X86,
        &[Pci(0x8086, 0x100E), Pci(0x8086, 0x100F), Pci(0x8086, 0x1004), Pci(0x8086, 0x10D3)],
        &[spec("Intel 8254x Software Developer's Manual")],
        Done, "x86/kernel/src/e1000.rs", "provato in QEMU"),
    e("net-virtio", Kind::Network, BOTH, &[Pci(0x1AF4, 0x1000), Pci(0x1AF4, 0x1041)],
        &[spec("OASIS virtio 1.x")], Done, "virtio/src/net.rs", "provato in QEMU"),
    e("net-usb-cdc", Kind::Network, X86, &[UsbClass(0x02, 0x06, 0xFF)],
        &[spec("USB CDC ECM 1.2")], Done, "x86/kernel/src/usbnet.rs", "adattatori USB-Ethernet CDC-ECM"),
    e("net-r8169", Kind::Network, X86, &[Pci(0x10EC, 0x8168), Pci(0x10EC, 0x8136), Pci(0x10EC, 0x8125)],
        &[lx("drivers/net/ethernet/realtek/r8169_main.c", L::Gpl2)],
        Written, "x86/kernel/src/r8169.rs",
        "solo RTL8168g/gu/h (XID 0x4c0, 0x509, 0x541; crate rtl8169/); le altre revisioni, 8101 e 8125 stanno in nicdrv/src/r8169.rs. Provato solo con un modello software, non su scheda"),
    e("net-e1000e", Kind::Network, X86, &[Pci(0x8086, 0x156F), Pci(0x8086, 0x1570)],
        &[lx("drivers/net/ethernet/intel/e1000e/ich8lan.c", L::Gpl2), lx("drivers/net/ethernet/intel/e1000e/hw.h", L::Gpl2)],
        Written, "nicdrv/src/e1000e.rs", "provato in QEMU solo l'82574L, mai su scheda; I219-LM/V (Sunrise Point); le altre generazioni I219 hanno altri ID, da aggiungere dal file"),
    e("net-igc", Kind::Network, X86, &[Pci(0x8086, 0x15F2), Pci(0x8086, 0x15F3), Pci(0x8086, 0x125C)],
        &[lx("drivers/net/ethernet/intel/igc/igc_main.c", L::Gpl2), lx("drivers/net/ethernet/intel/igc/igc_hw.h", L::Gpl2)],
        Written, "nicdrv/src/igb.rs", "I225-LM/V e I226-V (2.5G), `init_igc`; provato solo con un modello software, non su scheda"),
    // ---- Wi-Fi e Bluetooth ----
    with_fw(e("wifi-ar9271", Kind::Network, X86, &[Usb(0x0CF3, 0x9271)],
        &[Source { origin: O::Linux, licence: L::Isc, reuse: Verbatim, path: "drivers/net/wireless/ath/ath9k/hif_usb.c", read: "v6.8" }],
        Written, "wifi/src/ar9271.rs", "tabelle ISC con la nota di copyright; mai provato su radio vera")),
    with_fw(e("wifi-iwlwifi", Kind::Network, X86, &[PciVendorClass(0x8086, 0x02, 0x80)],
        &[lx("drivers/net/wireless/intel/iwlwifi/pcie/drv.c", L::DualPermissive)],
        Written, "x86/kernel/src/iwlwifi.rs",
        "crate iwl/: AX200, AX201, AX210, AX211, BE200 e BE201, fino a 802.11ax 80 MHz 2x2 con aggregazione, WPA2/WPA3; niente Wi-Fi 7; AX411, BE211 e successive, 9560 e 7000-9000 non gestite. Firmware chiuso (linux-firmware) nella sandbox. Provato solo con un modello software, mai su scheda")),
    with_fw(e("wifi-rtw89", Kind::Network, X86, &[PciVendorClass(0x10EC, 0x02, 0x80)],
        &[lx("drivers/net/wireless/realtek/rtw89/pci.c", L::DualPermissive)],
        Written, "x86/kernel/src/rtw89.rs",
        "crate rtw89/: RTL8851BE (b851, un flusso), RTL8852BE (b852, b85b) e RTL8852BTE (b520), 802.11a/b/g/n/ac/ax fino a 80 MHz e due flussi, WPA2/WPA3; 8852A/C, 8922 non gestite. Firmware chiuso (linux-firmware) nella sandbox. Scritture uguali a quelle di Linux su una scheda finta, mai provato su scheda")),
    with_fw(e("wifi-mt76", Kind::Network, X86, &[PciVendorClass(0x14C3, 0x02, 0x80), Pci(0x0B48, 0x7922)],
        &[lx("drivers/net/wireless/mediatek/mt76/mt7921/pci.c", L::Bsd)],
        Written, "x86/kernel/src/mt7921.rs",
        "crate mt7921/: MT7921, MT7922 (anche RZ608 e RZ616 di AMD), MT7920, MT7902 e MT7925 (anche RZ717), 802.11a/b/g/n/ac/ax fino a 80 MHz e due flussi, WPA2/WPA3; niente 802.11be né 7927. Firmware chiuso (linux-firmware) nella sandbox. Comandi uguali a quelli di Linux su una scheda finta, mai provato su scheda")),
    with_fw(e("wifi-brcmfmac", Kind::Network, X86, &[PciVendorClass(0x14E4, 0x02, 0x80)],
        &[lx("drivers/net/wireless/broadcom/brcm80211/brcmfmac/pcie.c", L::Isc),
          unread(O::T2, L::Gpl2, "linux-t2-patches (firmware e CLM per BCM4377/4387 del T2)")],
        Planned, "", "Wi-Fi dei MacBook T2 (BCM4377B3, BCM4387C2); firmware Apple da estrarre, non ridistribuibile: da verificare")),
    e("bt-usb", Kind::Network, X86, &[UsbClass(0xE0, 0x01, 0x01)],
        &[lx("drivers/bluetooth/btusb.c", L::Gpl2), spec("Bluetooth Core 5.x, HCI USB")],
        Written, "x86/kernel/src/btusb.rs", "comandi HCI su xHCI; mai provato su controller vero"),
    e("bt-bcm4377", Kind::Network, X86, &[PciVendorClass(0x14E4, 0x0D, 0x11)],
        &[lx("drivers/bluetooth/hci_bcm4377.c", L::DualPermissive)],
        Planned, "", "Bluetooth PCIe dei MacBook T2; licenza doppia GPL-2.0 OR MIT: copiabile con la nota"),
    // ---- Audio ----
    e("audio-ac97", Kind::Audio, X86, &[Pci(0x8086, 0x2415), PciClass(0x04, 0x01, 0xFF)],
        &[spec("Intel AC'97 2.3")], Done, "haudio/src/ac97.rs", "macchine virtuali"),
    e("audio-hda", Kind::Audio, X86, &[PciClass(0x04, 0x03, 0xFF)],
        &[lx("sound/pci/hda/hda_intel.c", L::Gpl2), spec("Intel High Definition Audio 1.0a"),
          lx("sound/pci/hda/patch_cs8409.c", L::Gpl2)],
        Done, "haudio/src/hda.rs", "motore haudio (docs/audio.md), provato in QEMU, mai su scheda; CS8409 (MacBook T2) da fare. Portatili Intel dal 2018: microfoni e SoundWire dal DSP (haudio/src/sof.rs, firmware libero di Intel)"),
    e("audio-acp", Kind::Audio, X86, &[Pci(0x1022, 0x15E2)],
        &[Source { origin: O::Linux, licence: L::DualPermissive, reuse: Facts, path: "sound/soc/amd/acp", read: "" }],
        Written, "haudio/src/acp.rs", "microfoni digitali dei portatili AMD dal 2020, senza firmware; mai provato su hardware vero"),
    // ---- USB ----
    e("usb-xhci", Kind::Input, BOTH, &[PciClass(0x0C, 0x03, 0x30)],
        &[lx("drivers/usb/host/xhci-pci.c", L::Gpl2), spec("xHCI 1.2")], Done, "xhci/src/lib.rs", "hub anche a macchina accesa, provati in QEMU (full speed); high speed e SuperSpeed solo contro hub finti"),
    e("usb-ehci", Kind::Input, X86, &[PciClass(0x0C, 0x03, 0x20)],
        &[lx("drivers/usb/host/ehci-hcd.c", L::Gpl2), spec("EHCI 1.0")], Done, "x86/kernel/src/ehci.rs", "tastiere e mouse high speed provati in QEMU, mai su scheda; hub high speed e traduttori solo sul modello; spento di default (feature ehci)"),
    e("usb-ohci", Kind::Input, X86, &[PciClass(0x0C, 0x03, 0x10)],
        &[lx("drivers/usb/host/ohci-hcd.c", L::Gpl2), spec("OHCI 1.0a")], Done, "x86/kernel/src/usb11.rs", "tastiere e mouse provati in QEMU, anche dietro hub, mai su scheda; spento di default (feature usb11)"),
    e("usb-uhci", Kind::Input, X86, &[PciClass(0x0C, 0x03, 0x00)],
        &[lx("drivers/usb/host/uhci-hcd.c", L::Gpl2)], Done, "x86/kernel/src/usb11.rs", "tastiere e mouse provati in QEMU, anche dietro hub, mai su scheda; spento di default (feature usb11)"),
    // ---- Input ----
    e("input-usb-hid", Kind::Input, BOTH, &[UsbClass(0x03, 0xFF, 0xFF)],
        &[spec("USB HID 1.11")], Done, "x86/kernel/src/usbhid.rs", "protocollo boot"),
    e("input-i2c-hid", Kind::Input, X86, &[Acpi("PNP0C50")],
        &[lx("drivers/hid/i2c-hid/i2c-hid-core.c", L::Gpl2), spec("Microsoft HID over I2C 1.0")],
        Written, "i2chid/src/lib.rs", "touchpad con i gesti, schermi a tocco, mouse e tastiere; provato contro dispositivi finti, mai su un portatile vero"),
    e("i2c-designware", Kind::Input, X86,
        &[Acpi("AMDI0010"), Acpi("AMD0010"), Acpi("HYGO0010"), Acpi("INT33C2"), Acpi("INT33C3"), Acpi("INT3432"), Acpi("INT3433"),
          Acpi("INT3442"), Acpi("INT3443"), Acpi("INT34B2"), Acpi("INT34B3")],
        &[lx("drivers/i2c/busses/i2c-designware-master.c", L::Gpl2), lx("drivers/mfd/intel-lpss-pci.c", L::Gpl2),
          lx("drivers/mfd/intel-lpss.c", L::Gpl2), lx("drivers/acpi/acpi_apd.c", L::Gpl2)],
        Written, "i2chid/src/dw.rs", "Intel LPSS (190 ID PCI in i2chid/src/ids.rs, letti da Linux 7.4) e AMD, in polling; mai provato su hardware vero"),
    e("input-gamepad-xbox", Kind::Input, X86, &[UsbClass(0xFF, 0x5D, 0x01), UsbClass(0xFF, 0x5D, 0x81), UsbClass(0xFF, 0x47, 0xD0)],
        &[lx("drivers/input/joystick/xpad.c", L::Gpl2)],
        Written, "gamepad/src/xbox.rs", "Xbox 360 col filo e col ricevitore, One e Series (anche via Bluetooth), con vibrazione; provato contro controller finti"),
    e("input-gamepad-sony", Kind::Input, X86, &[Usb(0x054C, 0x05C4), Usb(0x054C, 0x09CC), Usb(0x054C, 0x0BA0), Usb(0x054C, 0x0CE6), Usb(0x054C, 0x0DF2)],
        &[lx("drivers/hid/hid-playstation.c", L::Gpl2)],
        Written, "gamepad/src/sony.rs", "DualShock 4 e DualSense via USB e Bluetooth, con superficie, luci e vibrazione; provato contro controller finti"),
    e("input-gamepad-switch", Kind::Input, X86, &[Usb(0x057E, 0x2009)],
        &[lx("drivers/hid/hid-nintendo.c", L::Gpl2)],
        Written, "gamepad/src/nintendo.rs", "Switch Pro via USB e Bluetooth, con taratura e vibrazione; provato contro controller finti"),
    e("input-steam-controller", Kind::Input, X86, &[Usb(0x28DE, 0x1102), Usb(0x28DE, 0x1142)],
        &[lx("drivers/hid/hid-steam.c", L::Gpl2)],
        Written, "gamepad/src/steam.rs", "col filo e col ricevitore; provato contro controller finti"),
    e("input-steam-deck", Kind::Input, X86, &[Usb(0x28DE, 0x1205)],
        &[lx("drivers/hid/hid-steam.c", L::Gpl2), unread(O::Valve, L::Gpl2, "linux-integration (driver della piattaforma Deck: percorsi non trovati nel tag 3.3.1)")],
        Written, "gamepad/src/steam.rs", "controller integrato del Deck, con le due superfici e la vibrazione; provato contro uno finto. I driver di piattaforma e ventole di Valve mancano"),
    e("input-apple-trackpad", Kind::Input, X86,
        &[Usb(0x05AC, 0x0236), Usb(0x05AC, 0x023F), Usb(0x05AC, 0x0242), Usb(0x05AC, 0x0245), Usb(0x05AC, 0x0249), Usb(0x05AC, 0x024C), Usb(0x05AC, 0x0252),
          Usb(0x05AC, 0x0259), Usb(0x05AC, 0x0262), Usb(0x05AC, 0x0263), Usb(0x05AC, 0x0265), Usb(0x05AC, 0x0272), Usb(0x05AC, 0x0273), Usb(0x05AC, 0x0290),
          Usb(0x05AC, 0x0291), Usb(0x05AC, 0x0324)],
        &[lx("drivers/input/mouse/bcm5974.c", L::Gpl2), lx("drivers/hid/hid-magicmouse.c", L::Gpl2)],
        Written, "touch/src/apple.rs", "MacBook 2009-2015 e Magic Trackpad 2 col cavo: dati grezzi e gesti; provato con quelli finti in QEMU, mai uno vero"),
    e("input-t2-keyboard", Kind::Input, X86, &[Pci(0x106B, 0x1801)],
        &[unread(O::T2, L::Gpl2, "apple-bce-drv"), lx("drivers/input/keyboard/applespi.c", L::Gpl2), lx("drivers/hid/hid-apple.c", L::Gpl2)],
        Written, "x86/kernel/src/bce.rs", "tastiera e trackpad coi gesti via BCE del T2 (da FreeBSD apple_bce e t2linux); mai provato su Mac vero"),
    e("platform-apple-gmux", Kind::Power, X86, &[Acpi("APP000B")],
        &[lx("drivers/platform/x86/apple-gmux.c", L::Gpl2)],
        Written, "applehw/src/gmux.rs", "luce dello schermo coi tre modi (porte, indice, T2) e chi pilota lo schermo; non si cambia scheda. Provato sul modello, mai su un Mac"),
    e("platform-apple-smc", Kind::Power, X86, &[Acpi("APP0001")],
        &[lx("drivers/hwmon/applesmc.c", L::Gpl2), unread(O::T2, L::DualPermissive, "3002-platform-x86-add-backend-for-macsmc-in-intel-macs.patch")],
        Written, "applehw/src/smc.rs", "ventole, temperature, luce dei tasti; sulle porte anche con l'SMC di QEMU, in memoria (T2) sul modello, mai su un Mac"),
    e("power-acpi-battery", Kind::Power, X86, &[Acpi("PNP0C0A")],
        &[lx("drivers/acpi/battery.c", L::Gpl2), spec("ACPI 6.5, 10.2")],
        Written, "x86/kernel/src/battery.rs", "mai provato su portatile vero"),
    // ---- Dischi ----
    e("storage-ahci", Kind::Storage, X86, &[PciClass(0x01, 0x06, 0x01)],
        &[spec("AHCI 1.3.1")], Done, "x86/kernel/src/ahci.rs", ""),
    e("storage-nvme", Kind::Storage, BOTH, &[PciClass(0x01, 0x08, 0x02), Pci(0x106B, 0x2001), Pci(0x106B, 0x2003), Pci(0x106B, 0x2005)],
        &[lx("drivers/nvme/host/pci.c", L::Gpl2), spec("NVMe 1.4")], Done, "x86/kernel/src/nvme.rs", "anche i Mac: T2 e MacBook 12\" (da verificare su Mac)"),
    e("storage-nvme-apple", Kind::Storage, ARM, &[Dt("apple,nvme-ans2")],
        &[lx("drivers/nvme/host/apple.c", L::Gpl2)],
        Planned, "", "ANS2 di Apple Silicon: coda e DART diversi dal NVMe standard"),
    e("storage-sdhci", Kind::Storage, BOTH, &[PciClass(0x08, 0x05, 0xFF)],
        &[lx("drivers/mmc/host/sdhci.c", L::Gpl2), lx("drivers/mmc/host/sdhci-pci-core.c", L::Gpl2), spec("SD Host Controller 4.20")],
        Done, "sdhci/src/lib.rs", "SD fino a 50 MHz provate in QEMU; eMMC solo sul modello; niente UHS-I né HS200, niente collegamento a caldo"),
    // ---- GPU ----
    e("gpu-virtio", Kind::Gpu, BOTH, &[Pci(0x1AF4, 0x1050)],
        &[spec("OASIS virtio-gpu, virgl")], Done, "x86/kernel/src/vgpu.rs", "2D e virgl in QEMU"),
    e("gpu-vbe", Kind::Gpu, X86, &[PciClass(0x03, 0xFF, 0xFF)],
        &[spec("UEFI GOP / VESA VBE")], Done, "x86/kernel/src/fb.rs", "ripiego per ogni GPU"),
    with_fw(e("gpu-nvidia", Kind::Gpu, X86, &[PciVendorClass(0x10DE, 0x03, 0x00)],
        &[lx("drivers/gpu/drm/nouveau/nvkm/engine/device/base.c", L::Mit),
          unread(O::Mesa, L::Mit, "src/nouveau/compiler/nak/sm50.rs")],
        Written, "x86/kernel/src/nvgpu.rs",
        "Maxwell 2, Pascal, Turing e Ampere: calcolo e copia sullo schermo, mai provati su scheda (docs/gpu-nvidia.md). Chip scelto da PMC_BOOT_0, non dall'ID PCI")),
    with_fw(e("gpu-nvidia-gsp", Kind::Gpu, X86, &[PciVendorClass(0x10DE, 0x03, 0x00)],
        &[unread(O::NvidiaOpen, L::Mit, "open-gpu-kernel-modules (src/nvidia: RM; kernel-open: shim Linux)"),
          unread(O::Nouveau, L::Mit, "nvkm/subdev/gsp (Nova)")],
        Planned, "",
        "RTX 40 e successive: tutto passa dal firmware GSP firmato. Il RM è in C ed è enorme: da usare come riferimento del protocollo con GSP, non da compilare nel kernel")),
    with_fw(e("gpu-amd", Kind::Gpu, X86, &[PciVendorClass(0x1002, 0x03, 0x00)],
        &[unread(O::Linux, L::Mit, "drivers/gpu/drm/amd/amdgpu (testo MIT nell'intestazione)"),
          Source { origin: O::Linux, licence: L::Mit, reuse: Facts, path: "drivers/gpu/drm/amd/amdgpu/amdgpu_device.c", read: "v6.8" },
          unread(O::Mesa, L::Mit, "src/amd (radeonsi, ACO)"), unread(O::Valve, L::Gpl2, "linux-integration (Van Gogh, Steam Deck)")],
        Written, "x86/kernel/src/agpu.rs", "GCN dalla HD 7000, Vega, RDNA 1 e 2: calcolo e copia sullo schermo, mai su scheda (docs/gpu-amd.md); di RDNA 3 e 4 c'è solo il traduttore dei programmi. AMD pubblica gli ISA; firmware (PSP, SMU, MES) chiuso: sandbox. Steam Deck = Van Gogh, ID PCI non trovato in amdgpu_drv.c v6.8")),
    with_fw(e("gpu-intel", Kind::Gpu, X86, &[PciVendorClass(0x8086, 0x03, 0x00)],
        &[unread(O::Linux, L::Mit, "drivers/gpu/drm/i915 (testo MIT nell'intestazione)"),
          lx("drivers/gpu/drm/xe/xe_device.c", L::Mit), unread(O::Mesa, L::Mit, "src/intel (iris, anv)")],
        Written, "x86/kernel/src/igpu.rs", "dalla 7ª alla 12ª generazione grafica, Core Ultra del 2024 e Arc A: calcolo e copia sullo schermo, mai su scheda (docs/gpu-intel.md)")),
    with_fw(e("gpu-adreno", Kind::Gpu, ARM, &[Dt("qcom,adreno")],
        &[lx("drivers/gpu/drm/msm/adreno/a3xx_gpu.c", L::Gpl2), lx("drivers/gpu/drm/msm/adreno/adreno_device.c", L::Gpl2)],
        Written, "armv7/src/gpu.rs", "Nexus 7 2013: Adreno 320 (chip id 0x03020000 letto); il device tree mainline di apq8064 non ha il nodo GPU: compatible da verificare")),
    e("gpu-vc4", Kind::Gpu, ARM, &[Dt("brcm,bcm2835-hvs"), Dt("brcm,bcm2711-hvs")],
        &[lx("drivers/gpu/drm/vc4/vc4_drv.c", L::Gpl2)], Planned, "", "Raspberry Pi: solo schermo (HVS); oggi framebuffer in `rpi/`"),
    with_fw(e("gpu-apple-agx", Kind::Gpu, ARM, &[Dt("apple,agx-g13g")],
        &[unread(O::Asahi, L::Gpl2, "AsahiLinux/linux drivers/gpu/drm/asahi"), unread(O::Asahi, L::Mit, "AsahiLinux/docs (registri e firmware)")],
        Planned, "", "compatible e percorsi non letti: il progetto Asahi è l'unica fonte, il firmware è del coprocessore Apple")),
];
