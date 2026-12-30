//! Microkernel hardware del kernel x86-64, attivati con il contratto comune (`haiku-mk`).
//!
//! Ogni driver reale dichiara un manifest (risorsa, architetture, RAM, dipendenze). All'avvio
//! `plan` verifica architettura, RAM e dipendenze e decide l'ordine; poi i driver si attivano in
//! quell'ordine. Un driver obbligatorio che fallisce ferma l'avvio con un messaggio; uno
//! opzionale viene segnato fermo e il resto continua. Regole: docs/resource-microkernels.md.

use haiku_mk::{ordered, plan, Arch, Kind, Manifest, Status, Target};

use crate::console::{put_dec, puts};
use crate::{agpu, ahci, ata, blkdev, fb, gpus, igpu, input, mem, nvgpu, nvme, pci, sdhci, timer, vgpu};

const X86: &[Arch] = &[Arch::X86_64];

/// Driver del kernel, in ordine di dichiarazione (non di attivazione: quello lo decide `plan`).
pub const MANIFESTS: [Manifest; 12] = [
    vgpu::MANIFEST,
    igpu::MANIFEST,
    agpu::MANIFEST,
    nvgpu::MANIFEST,
    Manifest { name: "gpu-vbe", kind: Kind::Gpu, archs: X86, required: false, bytes: 4096, queue_depth: 0, deps: &[Kind::Memory] },
    Manifest { name: "storage-ahci", kind: Kind::Storage, archs: X86, required: false, bytes: 8192, queue_depth: 32, deps: &[Kind::Memory] },
    Manifest { name: "storage-nvme", kind: Kind::Storage, archs: X86, required: false, bytes: 16384, queue_depth: 32, deps: &[Kind::Memory] },
    Manifest { name: "storage-sdhci", kind: Kind::Storage, archs: X86, required: false, bytes: 4096, queue_depth: 1, deps: &[Kind::Memory] },
    Manifest { name: "storage-ata", kind: Kind::Storage, archs: X86, required: false, bytes: 1024, queue_depth: 1, deps: &[Kind::Cpu] },
    Manifest { name: "input-ps2", kind: Kind::Input, archs: X86, required: false, bytes: 1024, queue_depth: 16, deps: &[Kind::Cpu] },
    Manifest { name: "memory-buddy", kind: Kind::Memory, archs: X86, required: true, bytes: 16384, queue_depth: 0, deps: &[Kind::Cpu] },
    Manifest { name: "cpu-x86_64", kind: Kind::Cpu, archs: X86, required: true, bytes: 1024, queue_depth: 0, deps: &[] },
];

/// Ciò che i driver attivati lasciano al resto del kernel.
pub struct Boot {
    pub cpu_mhz: u32,
    pub fb: Option<fb::Fb>,
    pub disk: bool,
    pub ps2: Option<input::Ps2>,
    pub sata: u32,
    /// Stato per driver, nell'ordine di `MANIFESTS`.
    pub status: [Status; MANIFESTS.len()],
}

/// «Grafica di base» nel menu di avvio (`loader.asm`): le schede vere non si toccano.
fn plain() -> bool {
    // SAFETY: parola lasciata dal loader nella memoria bassa, in identità.
    unsafe { core::ptr::read_volatile(0x690 as *const u32) == u32::from_le_bytes(*b"BASE") }
}

fn activate(name: &str, b: &mut Boot) -> bool {
    match name {
        "cpu-x86_64" => {
            b.cpu_mhz = timer::init();
            puts("[ok] timer TSC ");
            put_dec(b.cpu_mhz);
            puts(" MHz\n");
            b.cpu_mhz > 0
        }
        "memory-buddy" => {
            puts("[ok] RAM utilizzabile: ");
            put_dec((mem::usable() >> 20) as u32);
            puts(" MB\n[ok] pagine fisiche libere: ");
            let pages = mem::init_phys();
            put_dec(pages as u32);
            puts("\n");
            pages > 0
        }
        "gpu-vbe" => {
            b.fb = fb::init();
            match &b.fb {
                Some(f) => {
                    puts("[ok] framebuffer ");
                    put_dec(f.w as u32);
                    puts("x");
                    put_dec(f.h as u32);
                    puts(" bpp ");
                    put_dec(f.bpp() as u32);
                    puts(" pitch ");
                    put_dec(f.pitch() as u32);
                    puts("\n");
                }
                None => puts("[avviso] framebuffer non valido: resto a testo\n"),
            }
            b.fb.is_some()
        }
        // Si attivano prima di gpu-vbe (ordine di dichiarazione); lo schermo si lega dopo, in `boot`.
        "gpu-virtio" => vgpu::init(),
        "gpu-intel" => !plain() && igpu::init(),
        "gpu-amd" => !plain() && agpu::init(),
        "gpu-nvidia" => !plain() && nvgpu::init(),
        "storage-ata" => {
            let mut mbr = [0u8; 512];
            b.disk = ata::read_sector(0, &mut mbr) && mbr[510] == 0x55 && mbr[511] == 0xAA;
            puts(if b.disk {
                "[ok] disco ATA: settore 0 letto, firma 0x55AA presente\n"
            } else {
                "[errore] disco ATA: settore 0 non letto\n"
            });
            // Interfaccia comune a blocchi (blkdev.rs): il disco IDE resta quello di ata.rs.
            for slave in [false, true] {
                if let Some(d) = blkdev::Ide::probe(slave) {
                    blkdev::register(alloc::boxed::Box::new(d));
                }
            }
            b.disk
        }
        "storage-nvme" => {
            let n = nvme::probe();
            puts("[ok] NVMe: ");
            put_dec(n);
            puts(" dischi\n");
            n > 0
        }
        "storage-sdhci" => sdhci::probe() > 0,
        "storage-ahci" => {
                // Prima: i dischi e le schede dietro Thunderbolt devono già esserci.
                crate::tbolt::init();
            let n = pci::report();
            puts("[ok] PCI: ");
            put_dec(n);
            puts(" dispositivi\n");
            b.sata = ahci::probe();
            puts("[ok] AHCI: ");
            put_dec(b.sata);
            puts(" dischi SATA\n");
            b.sata > 0
        }
        "input-ps2" => {
            b.ps2 = Some(input::Ps2::init());
            puts("[ok] tastiera e mouse PS/2\n");
            true
        }
        _ => false,
    }
}

/// Pianifica e attiva tutti i driver. Un driver obbligatorio che fallisce ferma il sistema.
pub fn boot() -> Boot {
    let target = Target { arch: Some(Arch::X86_64), ram_free: mem::usable() as usize };
    let p = match plan(target, &MANIFESTS) {
        Ok(p) => p,
        Err(e) => {
            puts("[errore] microkernel: piano non valido\n");
            panic!("piano dei microkernel: {:?}", e);
        }
    };
    puts("[mk] ordine:");
    for n in p.active.as_slice() {
        puts(" ");
        puts(n);
    }
    puts("\n");
    let mut b = Boot { cpu_mhz: 0, fb: None, disk: false, ps2: None, sata: 0, status: [Status::Stopped; MANIFESTS.len()] };
    let mut ready = 0;
    let mut fenced = false;
    for m in ordered(&p, &MANIFESTS) {
        // Processore, memoria e porte legacy ci sono. Prima di chi cerca schede PCI si dice quali non sono sue.
        if !fenced && matches!(m.kind, Kind::Gpu | Kind::Storage) && m.deps.contains(&Kind::Memory) {
            fenced = true;
            crate::pcie::early();
        }
        let ok = activate(m.name, &mut b);
        let i = MANIFESTS.iter().position(|x| x.name == m.name).unwrap_or(0);
        b.status[i] = if ok { Status::Ready } else { Status::Stopped };
        if ok {
            ready += 1;
        } else if m.required {
            panic!("microkernel obbligatorio non attivo: {}", m.name);
        } else {
            puts("[mk] ");
            puts(m.name);
            puts(": fermo, il sistema continua senza\n");
        }
    }
    // Una scheda con uno schermo lo prende (stessa misura di VBE, o la sua se VBE manca).
    b.fb = gpus::bind(b.fb.take());
    if !gpus::active() {
        puts("[mk] nessuna scheda prende lo schermo: resta VBE\n");
    }
    // Tastiere, mouse, audio e rete USB: dopo la memoria. La rete entra nel registro con `nic::init`.
    crate::mac::init();
    let n = crate::usbhid::init();
    if n > 0 {
        puts("[ok] USB HID: ");
        put_dec(n as u32);
        puts(" tra tastiere e mouse\n");
    }
    // USB 2.0 (EHCI), solo con la feature `ehci`: i controller li tiene `usbbus`.
    crate::ehci::init();
    // USB 1.1 (feature `usb11`), dopo l'EHCI che gli lascia le porte low/full speed.
    crate::usb11::init();
    // Porte seriali legacy COM1-4: scoperta, loopback, FIFO (`uart.rs`).
    crate::uart::boot();
    // Chiavetta Wi-Fi AR9271 e Bluetooth USB trovati insieme al resto.
    crate::usbhid::radios();
    // Wi-Fi Intel o Realtek su PCI, se non c'è già una chiavetta.
    crate::wifi::init();
    crate::bcmwl::init();
    // Tastiera e trackpad interni dei Mac col T2 (non stanno sull'xHCI).
    crate::bce::init();
    // Touchpad, mouse e tastiere su I2C, dichiarati in ACPI.
    crate::i2chid::init();
    // Rete: tutte le schede (virtio-net, e1000) e DHCP al boot, fuori dal registro dei microkernel.
    let up = crate::nic::init();
    if up > 0 && cfg!(feature = "hotspot") {
        crate::hotspot::start();
    }
    if up > 0 && cfg!(feature = "uplink-test") {
        crate::nic::uplink_test();
    }
    if up > 0 && cfg!(feature = "vie-test") {
        crate::netio::vie_test();
    }
    if up > 0 && cfg!(feature = "vpn-test") {
        crate::vpn::test();
    }
    if up > 0 && cfg!(feature = "relay-test") {
        crate::trama_net::serve_test();
    }
    if up > 0 && cfg!(feature = "trama-test") {
        crate::trama_net::test();
    }
    if up > 0 && cfg!(feature = "ipv6-test") {
        crate::netio::ipv6_test();
    }
    if up > 0 && cfg!(feature = "net-test") {
        if cfg!(feature = "dns-test") {
            // Server DNS di prova sull'host (10.0.2.2): il DNS di QEMU qui non esce in rete.
            crate::nic::with_default(|i| i.link.set_dns(&[[10, 0, 2, 2]]));
            if cfg!(feature = "web-test") {
                // Il Browser della scrivania prova siti veri: nomi dal DNS di prova, byte dal ponte (web-bridge.py).
                crate::nic::start_background();
                return b;
            }
            if cfg!(feature = "dns-bench") {
                crate::netio::dns_bench();
                crate::nic::start_background();
                return b;
            }
            if let Some((ip, path)) = crate::netio::resolve_info("aggiornamenti.haiku.test") {
                crate::console::puts("[ok] dns: aggiornamenti.haiku.test -> ");
                crate::nic::put_ip(ip);
                crate::console::puts(match path {
                    crate::netio::DnsPath::Tls => " (cifrato, tls)\n",
                    crate::netio::DnsPath::Https => " (cifrato, https)\n",
                    crate::netio::DnsPath::Plain => " (in chiaro)\n",
                    crate::netio::DnsPath::Known => "\n",
                });
            }
            if cfg!(feature = "tls-test") {
                crate::netio::update_test("https://aggiornamenti.haiku.test:8443");
                crate::netio::tls_reject_test("https://aggiornamenti.haiku.test:8444/manifest.txt");
            } else {
                crate::netio::update_test("http://aggiornamenti.haiku.test:8080");
            }
        } else {
            crate::netio::update_test("http://10.0.2.2:8080");
        }
    }
    crate::nic::start_background();
    puts("[ok] microkernel: ");
    put_dec(ready);
    puts(" attivi su ");
    put_dec(p.active.as_slice().len() as u32);
    puts(", RAM dichiarata ");
    put_dec((p.bytes / 1024) as u32);
    puts(" KB\n");
    b
}
