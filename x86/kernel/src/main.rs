#![no_std]
#![no_main]

extern crate alloc;

#[macro_use]
mod console;
mod chessmode;
mod studiomode;
mod diskmode;
mod installmode;
mod pacco;
mod dizionario;
mod grandi;
mod update;
mod ata;
mod atadisk;
mod carta;
mod fb;
mod comp;
mod input;
mod mac;
mod tbolt;
mod rtc;
mod boot;
mod docs;
mod fs;
mod e820;
mod mem;
mod mouse;
mod microcode;
#[cfg(any(feature = "win-test", feature = "scrivania-fuori", feature = "driver-prova", feature = "wl-prova", feature = "duo-test", feature = "vm-prova", feature = "prova-s3", feature = "usbnet-test"))]
mod fwcfg;
mod io;
mod pci;
mod pcie;
mod hotdisk;
mod hotnet;
mod agpu;
mod ahci;
mod timer;
mod storage;
mod desk;
#[cfg(feature = "scrivania-fuori")]
mod scrivania;
mod driver;
mod ia;
mod hv;
mod processo;
mod kfs;
mod idt;
mod drivers;
mod profile;
mod blkdev;
mod nvme;
mod pstate;
mod sdhci;
mod fusione;
mod gpus;
mod vgpu;
mod igpu;
mod nvgpu;
mod fwbox;
mod ar9271;
mod iwlwifi;
mod mt7921;
mod rtw89;
mod fibra;
mod wifi;
mod btusb;
mod vnet;
mod e1000;
mod ehci;
mod r8169;
mod nicpci;
mod corelock;
mod nic;
mod hotspot;
mod rng;
mod vpn;
mod vpns;
mod trama_net;
mod usbnet;
mod usb11;
mod usbbus;
mod usbradio;
mod usbhid;
mod usbadb;
mod usbflow;
mod usbprint;
mod usbpad;
mod usbtouch;
mod usbptp;
mod usbsnd;
mod usbatom;
mod usbser;
mod usbvol;
mod uart;
mod uvc;
mod bce;
mod i2chid;
mod bcmwl;
mod xhci;
mod nasd;
mod hnet;
mod tlsio;
mod netio;
mod flussi;
mod paging;
mod apic;
mod fpu;
mod smp;
mod snd;
mod sndhw;
mod sndpci;
mod synth;
mod system;
mod cpumk;
mod elastic;
mod user;
mod usersnd;
mod unimem;
mod kpti;
mod spectre;
mod linux;
mod linuxnet;
mod misure;
mod mkbell;
mod acpi;
mod battery;
mod amdvi;
mod iommu;

use core::arch::asm;
use core::panic::PanicInfo;
use haiku_gui::anim::{Budget, FRAME_US};
use haiku_gui::settings::PREFS_LEN;



/// Schermata di avvio: titolo, testo di stato e barra di avanzamento (pct 0..=100).
fn splash(f: &fb::Fb, pct: i32, what: &str) {
    use haiku_gui::layout::{Rect, FONT_W};
    use haiku_gui::palette::Tok::{T0, T1, T2, T3};
    use haiku_gui::render::Canvas;
    let mut c = f.canvas(0);
    let (w, h) = (f.w / f.scale, f.h / f.scale);
    let (cx, cy) = (w / 2, h / 2);
    c.fill(Rect::new(0, 0, w, h), T0);
    let cw = FONT_W + 1;
    c.text(cx - 7 * cw / 2, cy - 14, "HAIKUOS", T3);
    c.text(cx - what.len() as i32 * cw / 2, cy + 2, what, T1);
    let bw = w / 3;
    let (bx, by) = (cx - bw / 2, cy + 12);
    c.fill(Rect::new(bx - 1, by - 1, bw + 2, 6), T1);
    c.fill(Rect::new(bx, by, bw, 4), T0);
    c.fill(Rect::new(bx, by, bw * pct / 100, 4), T2);
    f.flush();
}

/// Righe del T2 ed errori delle schede video sullo schermo per 10 s: con UEFI è l'unico modo di leggerle.
fn hw_lines(f: &fb::Fb) {
    use haiku_gui::layout::Rect;
    use haiku_gui::palette::Tok::{T0, T3};
    use haiku_gui::render::Canvas;
    let log = console::kept();
    if log.is_empty() {
        return;
    }
    let mut c = f.canvas(0);
    c.fill(Rect::new(0, 0, f.w / f.scale, f.h / f.scale), T0);
    for (i, l) in log.lines().enumerate() {
        c.text(8, 8 + 10 * i as i32, &l.to_ascii_uppercase(), T3);
    }
    f.flush();
    let end = timer::now_us() + 10_000_000;
    while timer::now_us() < end {
        core::hint::spin_loop();
    }
}

#[no_mangle]
pub extern "C" fn kmain() -> ! {
    fpu::init();
    console::init();
    idt::init();
    if idt::self_test() {
        kprintln!("[ok] IDT: 32 eccezioni, double fault su stack proprio (IST)");
    } else {
        kprintln!("[errore] IDT: il breakpoint di prova non e' tornato");
    }
    #[cfg(feature = "prova-eccezione")]
    unsafe {
        // Prova voluta: lettura da un indirizzo non mappato (oltre 4 GB), deve dare #PF leggibile.
        core::ptr::read_volatile(0x0000_7fff_dead_b000 as *const u64);
    }
    // Prima delle difese: può aggiungere alla CPU le istruzioni che servono.
    microcode::init();
    let s = spectre::init();
    kprintln!(if s.direct { "[ok] Spectre: salti del kernel protetti dalla CPU" } else { "[ok] Spectre: salti del kernel protetti da retpoline" });
    kprintln!(if s.ibpb { "[ok] Spectre: barriera tra un programma e l'altro" } else { "[avviso] Spectre: CPU o microcodice senza barriera tra programmi" });
    match paging::harden() {
        Ok(nx) => {
            kprintln!(if nx { "[ok] W^X: codice in sola lettura, dati non eseguibili (NX)" } else { "[ok] W^X: codice in sola lettura (CPU senza NX: dati eseguibili)" });
            if let Some((b, n)) = fb::map_span() {
                kprintln!(if paging::map_fb(b, n) { "[ok] schermo: mappato in write-combining" } else { "[avviso] schermo fuori mappa" });
            }
            if !linux::init() {
                kprintln!("[avviso] programmi Linux non attivi (serve NX)");
            }
            let v = kpti::vulnerable();
            kprintln!(match (v.meltdown, kpti::init()) {
                (false, _) => "[ok] Meltdown: CPU non vulnerabile",
                (true, true) => "[ok] Meltdown: CPU vulnerabile, kernel fuori dalle tabelle delle app",
                (true, false) => "[ERRORE] Meltdown: CPU vulnerabile e protezione spenta",
            });
            if v.mds {
                kprintln!(if v.old_microcode { "[avviso] MDS: CPU vulnerabile col microcodice vecchio, buffer non svuotabili" } else { "[ok] MDS: buffer della CPU svuotati a ogni ritorno alle app" });
            }
        }
        Err(e) => {
            console::puts("[avviso] W^X non attivo: ");
            console::puts(e);
            console::puts("\n");
        }
    }
    #[cfg(feature = "prova-wx")]
    unsafe {
        // Prova voluta: scrittura sul codice del kernel, deve dare #PF "violazione di protezione, scrittura".
        core::ptr::write_volatile(kmain as usize as *mut u8, 0xC3);
    }
    mem::init_heap();
    if !pacco::monta() {
        senza_pacco();
    }
    {
        let v = alloc::vec![7u8; 4096];
        let ok = v.iter().all(|b| *b == 7);
        drop(v);
        if ok {
            console::puts("[ok] heap: Vec da 4 KB allocato e liberato, byte liberi ");
            console::put_dec(mem::heap_free() as u32);
            console::puts("\n");
        }
    }
    kprintln!("HaikuOS 0.1 - kernel x86-64 avviato in long mode");
    kprintln!("[ok] seriale COM1 e VGA attivi");
    // Driver hardware: pianificati e attivati con il contratto dei microkernel.
    let boot = drivers::boot();
    console::puts(if haiku_mk::selftest::run().ok() { "[ok] canale mk: code condivise, guasti, watchdog\n" } else { "[ERRORE] canale mk\n" });
    // Dopo il TSC (calibrazione del timer APIC): da qui la CPU può riposare con `hlt`.
    if apic::init() {
        kprintln!("[ok] APIC: timer 1000 Hz, CPU a riposo quando non c'e' lavoro");
        console::puts(match (fpu::keep(3), fpu::avx()) {
            (false, _) => "[ERRORE] registri vettoriali persi nelle interruzioni\n",
            (_, true) => "[ok] registri vettoriali AVX: salvi attraverso eccezioni e timer\n",
            _ => "[ok] registri vettoriali SSE: salvi attraverso eccezioni e timer\n",
        });
    } else {
        kprintln!("[avviso] APIC assente: ciclo in attesa attiva");
    }
    for b in battery::status() {
        console::puts("[ok] batteria: ");
        console::put_dec(b.percent as u32);
        console::puts(match b.state & 3 {
            1 => "%, in scarica\n",
            2 => "%, in carica\n",
            _ => "%\n",
        });
    }
    if let Some(on) = battery::ac() {
        pstate::power(!on);
        console::puts(if on { "[ok] alimentatore collegato\n" } else { "[ok] alimentatore scollegato\n" });
    }
    pstate::init();
    snd::init();
    let cores = smp::start();
    misure::parti();
    microcode::report(cores);
    console::puts("[ok] core attivi: ");
    console::put_dec(cores);
    console::puts("\n");
    console::puts(if smp::selftest(cores) { "[ok] core secondari: GDT, TSS e IDT propri\n" } else { "[ERRORE] core secondari: GDT/TSS\n" });
    console::puts(if smp::heap_selftest(cores) { "[ok] heap e pagine fisiche: allocazioni da tutti i core insieme\n" } else { "[ERRORE] heap tra i core\n" });
    // Memoria unificata (docs/fusion-memory.md): prima delle app, che la usano.
    if unimem::init() {
        console::puts(match unimem::selftest(cores) {
            Some(true) => "[ok] memoria unificata: 3 MB in 768 KB di RAM con tutti i core, ogni byte al suo posto\n",
            Some(false) => "[ok] memoria unificata: 3 MB in RAM, niente VRAM libera ne' disco di scambio dove mandarne\n",
            None => "[ERRORE] memoria unificata\n",
        });
        #[cfg(feature = "prova-nmi")]
        for _ in 0..10 {
            // Oltre 8 core QEMU ne ha più di quanti ne abbia il PC che lo ospita: bastano meno giri.
            let (n, ms) = unimem::storm(cores, if cores <= 8 { 10_000 } else { 2048 / cores as usize });
            console::puts(&alloc::format!("[ok] avvisi tra core: {n} in {ms} ms\n"));
        }
    } else {
        kprintln!("[avviso] memoria unificata spenta: le app stanno nel heap");
    }
    nic::start_core(cores);
    // Microkernel CPU e federazione: prima delle app, che prendono i core da qui (docs/cpu-microkernel.md).
    cpumk::init(cores);
    #[cfg(feature = "audio-test")]
    if cores > 1 {
        snd::cook_selftest();
        snd::live_selftest();
    }
    // Monolite: quote per app sulle risorse vere. VRAM: quella delle schede col driver o di VBE, se no il framebuffer.
    let vram_kb = match gpus::vram_kb().or_else(fb::vram_kb) {
        Some(k) => {
            console::puts("[ok] VRAM misurata: ");
            console::put_dec(k >> 10);
            console::puts(" MB\n");
            k
        }
        None => boot.fb.as_ref().map_or(0, |f| (f.w * f.h * 4 / 1024) as u32),
    };
    let total = haiku_mk::ledger::Res { cpu_threads: cores as u16, gpu_pct: 100, ram_kb: (mem::usable() >> 10) as u32, vram_kb };
    console::puts(if haiku_mk::ledger::selftest(total) { "[ok] monolite: quote, riserva 10%, revoca\n" } else { "[ERRORE] monolite: quote\n" });
    match comp::quota_selftest(total) {
        Some(k) => {
            console::puts("[ok] VRAM limitata dal monolite: ");
            console::put_dec(k);
            console::puts(" KB concessi, oltre rifiutata, revoca libera la VRAM\n");
        }
        None => console::puts("[ERRORE] VRAM limitata dal monolite\n"),
    }
    console::puts(if haiku_mk::sandbox::selftest() { "[ok] sandbox app: minimo, crescita, riserva, revoca\n" } else { "[ERRORE] sandbox app\n" });
    sched_bench(cores);
    if let Some((poll, ipi, adapt)) = mkbell::bench(cores) {
        console::puts("[ok] campanello tra core: polling ");
        console::put_dec(poll as u32);
        console::puts(" ns, IPI ");
        console::put_dec(ipi as u32);
        console::puts(" ns, adattivo ");
        console::put_dec(adapt as u32);
        console::puts(" ns per andata e ritorno\n");
    }
    match user::selftest(total) {
        Some((true, n, mask)) => {
            console::puts("[ok] app in ring 3: quote dal monolite, kernel non raggiungibile, guasti isolati\n");
            console::puts("[ok] app a piu' thread in ring 3: ");
            console::put_dec(n as u32);
            console::puts(" thread concessi dal monolite su ");
            console::put_dec(mask.count_ones());
            console::puts(" core, spazio di memoria proprio\n");
        }
        Some((false, ..)) => console::puts("[ERRORE] app in ring 3\n"),
        None => console::puts("[avviso] ring 3 non attivo (W^X spento)\n"),
    }
    console::puts(if user::spectre_selftest() { "[ok] Spectre: barriera a ogni cambio di programma\n" } else { "[ERRORE] Spectre: barriera a ogni cambio di programma\n" });
    if kpti::on() {
        match user::kpti_selftest() {
            Some((n, k)) => {
                console::puts("[ok] tabelle di un'app: ");
                console::put_dec(n as u32);
                console::puts(" pagine sue, del kernel solo le ");
                console::put_dec(k as u32);
                console::puts(" della finestra\n");
            }
            None => console::puts("[ERRORE] tabelle di un'app: kernel raggiungibile\n"),
        }
    }
    match user::preempt_selftest() {
        Some(n) => {
            console::puts("[ok] prelazione: 2 app infinite a turni sul core 0, ");
            console::put_dec(n);
            console::puts(" turni dal timer\n");
        }
        None => console::puts("[ERRORE] prelazione delle app\n"),
    }
    console::puts(if user::elf_selftest() {
        "[ok] app da file ELF in ring 3: apps/ciao, quota chiesta, finestra disegnata, calcolo, uscita\n"
    } else {
        "[ERRORE] app da file ELF\n"
    });
    console::puts(if user::grande_selftest() {
        "[ok] app grande in ring 3: dati su due tabelle delle pagine, ogni pagina al suo posto\n"
    } else {
        "[ERRORE] app grande\n"
    });
    if unimem::stats().is_some() {
        match user::strettezza_selftest() {
            Some(0) => console::puts("[avviso] app con poca RAM: niente VRAM libera ne' disco di scambio, prova saltata\n"),
            Some(n) => {
                console::puts("[ok] app con un quarto della RAM che le serve: ");
                console::put_dec(n as u32);
                console::puts(" pagine tornate da fuori, risultato giusto\n");
            }
            None => console::puts("[ERRORE] app con poca RAM\n"),
        }
    }
    match unimem::under_fire(linux::selftest) {
        Some((true, n)) if n > 0 => {
            console::puts("[ok] programmi Linux e memoria unificata insieme: ");
            console::put_dec(n);
            console::puts(" avvisi tra core, nessun danno\n");
        }
        Some(_) => console::puts("[ERRORE] programmi Linux e memoria unificata insieme\n"),
        None => console::puts("[avviso] programmi Linux e memoria unificata insieme: prova saltata\n"),
    }
    console::puts(if user::pixel_selftest() {
        "[ok] superficie di pixel in ring 3: due bitmap, l'ultima finita letta sul posto, consegne sbagliate rifiutate\n"
    } else {
        "[ERRORE] superficie di pixel\n"
    });
    console::puts(if linux::selftest() {
        "[ok] programma Linux in ring 3, e uno Windows: processi, thread, registri vettoriali, memoria copiata alla scrittura, kernel fuori dalle loro tabelle\n"
    } else {
        "[ERRORE] programma Linux o Windows nel cuscinetto\n"
    });
    if let Some((x, n)) = linux::speed() {
        kprintln!(&alloc::format!("[ok] programmi Linux su {n} core insieme: {}.{} volte la velocita' di uno", x / 10, x % 10));
    }
    if cores >= 3 {
        // Due core per l'app 1 dalla federazione: quelli di sistema restano fuori (rete).
        let two = cpumk::app_cores(1, 2, cores as usize);
        let (a, b) = (two.cpu[0].unwrap_or(1) as usize, two.cpu[1].unwrap_or(2) as usize);
        let moved = user::migrate_selftest(a, b);
        cpumk::release(1);
        match moved {
            Some((na, nb)) => {
                console::puts("[ok] prelazione tra core: app fermata sul core ");
                console::put_dec(a as u32);
                console::puts(" dopo ");
                console::put_dec(na as u32);
                console::puts(" passi, ripresa sul core ");
                console::put_dec(b as u32);
                console::puts(" per altri ");
                console::put_dec(nb as u32);
                console::puts("\n");
            }
            None => console::puts("[ERRORE] prelazione tra core\n"),
        }
        match elastic::selftest(cores) {
            Some((a, b, c)) => {
                console::puts("[ok] quote elastiche: app su ");
                console::put_dec(a);
                console::puts(" core, ristretta a ");
                console::put_dec(b);
                console::puts(", riallargata a ");
                console::put_dec(c);
                console::puts(" mentre gira\n");
            }
            None => console::puts("[ERRORE] quote elastiche\n"),
        }
        match elastic::auto_selftest(cores) {
            Some((a, b, ms)) => {
                console::puts("[ok] monolite dall'uso: ");
                console::put_dec(a);
                console::puts(" core concessi, l'app ne usa ");
                console::put_dec(b);
                console::puts(", quota ristretta da sola in ");
                console::put_dec(ms);
                console::puts(" ms\n");
            }
            None => console::puts("[ERRORE] monolite dall'uso\n"),
        }
    }
    // I thread in corso cambiano processore da soli, a seconda di guasti e carichi.
    cpumk::flow_selftest();
    // Un'app della scrivania, dalla stessa strada: gira dove dice l'organizzatore, non più qui.
    match user::ready().then(user::iso_selftest) {
        Some(Ok(((p, c), to))) => {
            console::puts(&alloc::format!("[cpu] ok: app isolata della scrivania sul core {c}, ferma lascia il core"));
            console::puts(&to.map_or(alloc::string::String::from("\n"), |(_, n)| alloc::format!("; processore {p} guasto, riprende sul core {n}\n")));
        }
        Some(Err(e)) => console::puts(&alloc::format!("[cpu] ERRORE: app isolata della scrivania, {e}\n")),
        None => {}
    }
    match user::ready().then(user::fili_selftest) {
        Some(Ok((n, one, all))) => console::puts(&alloc::format!("[cpu] ok: thread chiesti da un'app: {n} hanno lavorato, {} ms invece di {}, chiusi con lei\n", all / 1000, one / 1000)),
        Some(Err(e)) => console::puts(&alloc::format!("[cpu] ERRORE: thread chiesti da un'app, {e}\n")),
        None => {}
    }
    if cfg!(feature = "audio-test") && snd::ready() && user::ready() {
        match user::suono_selftest() {
            Ok((us, dry, rec)) => console::puts(&alloc::format!("[ok] audio di un'app isolata: ritardo {us} us, tubo vuoto {dry} volte, registrati {rec} fotogrammi, microfono solo col permesso\n")),
            Err(e) => console::puts(&alloc::format!("[ERRORE] audio di un'app isolata: {e}\n")),
        }
    }
    let cpu_mhz = boot.cpu_mhz;
    console::puts("[ok] frame ");
    console::put_dec(FRAME_US);
    console::puts(" us\n");
    let fbo = boot.fb;
    if let Some(f) = &fbo {
        hw_lines(f);
        splash(f, 0, "AVVIO IN CORSO");
    }
    // Profilo macchina: scoperta, poi profilo salvato o calibrazione (docs/machine-profile.md).
    // La calibrazione delle copie serve solo con una VRAM VBE.
    profile::init(fbo.as_ref().filter(|f| f.has_vram()), cpu_mhz);
    #[cfg(feature = "win-test")]
    linux::prova_win();
    if cores >= 2 {
        console::puts(if user::guard_selftest() {
            "[ok] app sicure in ring 3: registri a zero all'ingresso, app infinita sul core 1 fermata alla chiusura\n"
        } else {
            "[ERRORE] sicurezza app in ring 3\n"
        });
    }
    // Tutte le schede video e il processore come una sola (docs/fusion-gpu.md), per la scrivania.
    if mem::big_heap() {
        gpus::start(cores);
        fusione::selftest(cores);
    }
    // Schermo dietro una GPU (docs/virtio-gpu.md): misure del flush contro VBE.
    if let Some(f) = &fbo {
        gpus::bench(f);
    }
    gpus::report();
    // Dischi (docs/storage-atoms.md): prova nell'area riservata, se marcata, e velocità misurata.
    blkdev::selftest();
    #[cfg(feature = "iommu")]
    console::puts(match blkdev::iommu_selftest() {
        Some(true) if amdvi::on() => "[ok] IOMMU: AMD-Vi attivo, DMA del disco fuori zona bloccato, dentro la zona ok\n",
        Some(true) => "[ok] IOMMU: VT-d attivo, DMA del disco fuori zona bloccato, dentro la zona ok\n",
        Some(false) => "[ERRORE] IOMMU: isolamento del DMA\n",
        None => "[avviso] IOMMU: unità o disco AHCI assente\n",
    });
    // PCIe: enumerazione con ECAM, slot hotplug, blocco del DMA esterno (docs/thunderbolt-usb4.md).
    pcie::init();
    #[cfg(feature = "android-test")]
    linux::prova_android();
    // File system di sistema: dopo i driver, così i dischi AHCI/NVMe possono registrarsi.
    kfs::boot(fbo.as_ref());
    kfs::clock(timer::now_us());
    #[cfg(feature = "prova-grandi")]
    grandi::prova();
    system::check();
    unimem::load();
    // Preferenze salvate (Impostazioni) con il contatore di avvii: lette, incrementate, riscritte.
    let mut prefs_buf = [0u8; PREFS_LEN];
    let storage_ok = {
        use haiku_gui::settings::Prefs;
        use storage::Storage;
        let mut d = storage::Disk;
        let mut b = [0u8; 512];
        // Le impostazioni stanno nel file system di sistema; senza, nel vecchio settore fisso.
        let n = match kfs::read(kfs::PREFS) {
            Some(v) => {
                let n = v.len().min(b.len());
                b[..n].copy_from_slice(&v[..n]);
                n
            }
            None => d.load(&mut b),
        };
        let (mut prefs, theme) = match Prefs::decode(&b[..n]) {
            Some(pt) => pt,
            None => {
                // Vecchio formato: solo il contatore (u32).
                let mut p = Prefs::new();
                if n == 4 {
                    p.boots = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                }
                (p, 0)
            }
        };
        prefs.boots += 1;
        prefs.encode(theme, &mut prefs_buf);
        let saved = if kfs::ready() { kfs::write(kfs::PREFS, &prefs_buf) } else { !crate::mem::live() && d.save(&prefs_buf) };
        console::puts(if kfs::ready() { "[ok] impostazioni su Kintsugi: avvio n. " } else { "[ok] storage: avvio n. " });
        console::put_dec(prefs.boots);
        console::puts(if saved { " salvato\n" } else { " NON salvato\n" });
        saved
    };

    let disk = boot.disk;
    if !disk {
        kprintln!("[avviso] nessun disco: uso dati incorporati");
    } else if fs::show_root() {
        kprintln!("[ok] file system HAIKUFS1 letto");
    } else {
        kprintln!("[errore] file system HAIKUFS1 non trovato");
    }
    if let Some(f) = &fbo {
        splash(f, 30, if disk { "LETTURA DISCO" } else { "NESSUN DISCO: DATI INCORPORATI" });
    }

    match fbo {
        Some(f) => {
            kprintln!("[ok] framebuffer VBE con desktop");
            #[cfg(feature = "prova-s3")]
            {
                #[cfg(feature = "radio-test")]
                wifi::test_s3(true);
                console::puts("[acpi] sospensione S3\n");
                let before = cpumk::s3_begin();
                let sleep = || console::puts(if acpi::suspend() { "[acpi] risveglio da S3\n" } else { "[ERRORE] sospensione S3\n" });
                #[cfg(feature = "audio-test")]
                snd::across_s3(sleep);
                #[cfg(not(feature = "audio-test"))]
                sleep();
                microcode::report(cores);
                blkdev::selftest(); // i dischi, dopo che hanno perso corrente
                // Il file system di sistema, che può stare su un disco esterno.
                if kfs::write("/sistema/prova-s3", b"dopo il risveglio") {
                    kfs::sync();
                    console::puts(if kfs::read("/sistema/prova-s3").as_deref() == Some(b"dopo il risveglio") { "[acpi] file system: scritto e riletto dopo S3\n" } else { "[ERRORE] file system dopo S3\n" });
                }
                console::puts(if smp::selftest(cores) { "[acpi] core secondari ripartiti\n" } else { "[ERRORE] core secondari dopo S3\n" });
                console::puts(if cpumk::s3_end(before) { "[acpi] thread di app in corso ripresi dopo S3\n" } else { "[ERRORE] thread di app dopo S3\n" });
                console::puts(if nic::core_alive() { "[acpi] rete ripartita sul suo core\n" } else { "[ERRORE] rete dopo S3\n" });
                #[cfg(feature = "radio-test")]
                wifi::test_s3(false);
                #[cfg(feature = "audio-test")]
                snd::selftest();
                acpi::poweroff();
            }
            #[cfg(feature = "prova-spegni")]
            {
                console::puts("[acpi] spegnimento S5\n");
                acpi::poweroff();
                console::puts("[ERRORE] spegnimento ACPI\n");
            }
            // Con l'heap grande parte la scrivania configurata; altrimenti quella classica.
            if mem::big_heap() {
                #[cfg(feature = "driver-prova")]
                driver::prova();
                #[cfg(feature = "wl-prova")]
                driver::prova_wl();
                #[cfg(feature = "vm-prova")]
                hv::prova();
                #[cfg(feature = "scrivania-fuori")]
                desk::run_fuori(&f);
                desk::run(Some(&f));
            }
            update::started();
            let mut ps2 = boot.ps2.unwrap_or_else(input::Ps2::init);
            let (lw, lh) = (f.w / f.scale, f.h / f.scale);
            let mut shell = haiku_gui::Shell::new(&ICONS, lw, lh);
            splash(&f, 60, "CARICO DOCUMENTI");
            shell.docs = docs::load();
            // Documenti dal file system di sistema; al primo avvio si importano da HAIKUFS1.
            let boot_files = if disk { fs::list() } else { &[] };
            if kfs::ready() && kfs::fresh() && !boot_files.is_empty() {
                let n = kfs::import(boot_files);
                kprintln!(&alloc::format!("[ok] Kintsugi: {} documenti importati da HAIKUFS1", n));
            }
            let files = if kfs::ready() { kfs::documents() } else { boot_files };
            shell.mount_files(files);
            shell.load_prefs(&prefs_buf);
            shell.sys = haiku_gui::settings::SysInfo {
                screen_w: lw,
                screen_h: lh,
                scale: f.scale,
                ram_mb: (mem::usable() >> 20) as u32,
                cpu_mhz,
                disk: !files.is_empty(),
                storage: storage_ok,
            };
            // Compositore: superfici fuori schermo in memoria riservata (docs/vram.md).
            let mut comp = comp::Comp::new(&f);
            match &comp {
                Some(c) => {
                    console::puts("[ok] compositore: superfici ");
                    console::put_dec((c.pool_bytes() >> 20) as u32);
                    console::puts(" MB\n");
                }
                None => kprintln!("[avviso] compositore: memoria insufficiente, disegno diretto"),
            }
            let mut dmg = haiku_gui::damage::Damage::new();
            let mut prev_cursor = (0, 0);
            splash(&f, 100, "PRONTO");
            let (mut cx, mut cy) = (lw / 2, lh / 2); // cursore in unità logiche
            let mut left_prev = false;
            let mut acc = (0i32, 0i32);
            let mut dirty = true;
            let mut game: Option<alloc::boxed::Box<wilkanoid::Game>> = None;
            // Scacchi a schermo intero, aperti dall'icona SCACCHI (app 11), chiusi con F4.
            let mut chess: Option<alloc::boxed::Box<chessmode::Chess>> = None;
            // Carte napoletane a schermo intero (F5). Lo stato resta tra un'apertura e l'altra.
            let mut cards: Option<alloc::boxed::Box<napoletane::app::App>> = None;
            let mut cards_open = false;
            let mut cards_sig = (0u32, 0u8, false);
            // Haiku Studio a schermo intero (F6). Lo stato resta tra un'apertura e l'altra.
            let mut studio: Option<alloc::boxed::Box<studiomode::Studio>> = None;
            let mut studio_open = false;
            // App Dischi a schermo intero (F7).
            let mut disks: Option<alloc::boxed::Box<diskmode::Disks>> = None;
            let mut disks_open = false;
            let mut pointer = input::Pointer::new(f.w, f.h);
            let mut clock = (u8::MAX, u8::MAX);
            let mut clock_tz = u8::MAX;
            let mut bud = Budget::new(FRAME_US);
            // Fotogrammi solo ricomposti (puntatore, trascinamento, animazione), misurati a parte.
            let mut bud_c = Budget::new(FRAME_US);
            let mut next_frame = timer::now_us();
            let mut next_report = next_frame + 1_000_000;
            let mut reported = 0;
            loop {
                shell.tick((timer::now_us() / 1000) as u32);
                nic::poll_all();
                pcie::poll();
                cpumk::organize();
                unimem::idle();
                if shell.fs_dirty {
                    shell.fs_dirty = false;
                    kfs::save_docs(&shell.fs);
                }
                let now = rtc::time();
                if now != clock || shell.prefs.tz != clock_tz {
                    clock = now;
                    clock_tz = shell.prefs.tz;
                    shell.set_clock_utc(now.0, now.1);
                    dirty = true;
                }
                let polled = ps2.poll().and_then(|e| match (game.as_mut(), chess.as_mut(), cards.as_mut()) {
                    (None, None, _) if disks_open => {
                        if disks.as_mut().is_some_and(|d| d.input(e)) {
                            disks_open = false;
                            dirty = true;
                        }
                        None
                    }
                    (None, None, _) if studio_open => {
                        if studio.as_mut().is_some_and(|s| s.input(e)) {
                            studio_open = false;
                            dirty = true;
                        }
                        None
                    }
                    (Some(g), _, _) => input::route_game(g, &mut pointer, e, f.w, f.h),
                    (None, Some(c), _) => {
                        if c.input(e) {
                            chess = None;
                            dirty = true;
                        }
                        None
                    }
                    (None, None, Some(a)) if cards_open => {
                        let r = input::route_cards(a, &mut pointer, e, f.w, f.h);
                        dirty = true;
                        r
                    }
                    _ => Some(e),
                });
                match polled {
                    Some(input::Input::Disks) => {
                        if game.is_none() && chess.is_none() && !cards_open && !studio_open {
                            disks_open = true;
                            // Si riapre ogni volta: dischi e partizioni riletti dal vero.
                            kprintln!("[ok] dischi aperto");
                            disks = Some(diskmode::Disks::new(f.w, f.h));
                        }
                    }
                    Some(input::Input::Studio) => {
                        if game.is_none() && chess.is_none() && !cards_open {
                            studio_open = true;
                            if studio.is_none() {
                                kprintln!("[ok] haiku studio aperto");
                                studio = Some(studiomode::Studio::new(f.w, f.h));
                            }
                        }
                    }
                    Some(input::Input::Cards) => {
                        if game.is_none() && chess.is_none() {
                            cards_open = !cards_open;
                            if cards.is_none() {
                                cards = Some(alloc::boxed::Box::new(napoletane::app::App::new(timer::now_us() as u32 | 1)));
                            }
                            pointer = input::Pointer::new(f.w, f.h);
                            dirty = true;
                        }
                    }
                    Some(input::Input::Game) => {
                        game = if game.is_some() {
                            None
                        } else {
                            Some(alloc::boxed::Box::new(wilkanoid::Game::new(timer::now_us() as u32)))
                        };
                        pointer = input::Pointer::new(f.w, f.h);
                        dirty = true;
                    }
                    Some(input::Input::Key { key, ch }) => {
                        let sig = haiku_gui::damage::layout_sig(&shell);
                        if let Some(k) = key {
                            shell.key(k);
                        }
                        if ch != 0 {
                            shell.text(ch);
                        }
                        content_only(&shell, sig, &mut dmg, &mut dirty);
                    }
                    Some(input::Input::Theme) => {
                        // F2: rinomina nel file manager, altrove tema successivo.
                        let sig = haiku_gui::damage::layout_sig(&shell);
                        shell.f2();
                        content_only(&shell, sig, &mut dmg, &mut dirty);
                    }
                    Some(input::Input::Super) => {
                        shell.toggle_menu();
                        dirty = true;
                    }
                    Some(input::Input::Mouse { dx, dy, left }) => {
                        let (ox, oy) = (cx, cy);
                        let moving = shell.dragging().and_then(|(app, _)| shell.wm.find_app(app)).and_then(|i| shell.wm.get(i)).map(|w| w.frame);
                        acc.0 += dx;
                        acc.1 -= dy;
                        let div = shell.prefs.mouse_div();
                        cx = (cx + acc.0 / div).clamp(0, lw - 1);
                        cy = (cy + acc.1 / div).clamp(0, lh - 1);
                        acc = (acc.0 % div, acc.1 % div);
                        let left_prev_frame = left_prev;
                        if left && !left_prev {
                            shell.press(cx, cy);
                        } else if left {
                            shell.drag(cx, cy);
                        } else if left_prev {
                            shell.release();
                        }
                        left_prev = left;
                        // Pulsante cambiato: ridisegno completo. Solo movimento: si ricompone la zona
                        // del puntatore e, se si trascina una finestra, la sua vecchia e nuova posizione.
                        if left != left_prev_frame {
                            dirty = true;
                        } else {
                            dmg.pointer((ox, oy), (cx, cy));
                            if let (Some(from), Some(to)) = (moving, shell.dragging().and_then(|(app, _)| shell.wm.find_app(app)).and_then(|i| shell.wm.get(i)).map(|w| w.frame)) {
                                dmg.moved(from, to);
                            }
                        }
                    }
                    None => {}
                }
                if let Some(i) = shell.wm.find_app(11) {
                    // L'icona SCACCHI apre il gioco completo al posto della finestra.
                    shell.wm.close(i);
                    kprintln!("[ok] scacchi aperti");
                    chess = Some(chessmode::Chess::new(f.w, f.h));
                }
                if shell.take_save() {
                    use storage::Storage;
                    let mut b = [0u8; PREFS_LEN];
                    let n = shell.prefs_bytes(&mut b);
                    let ok = if kfs::ready() { kfs::write(kfs::PREFS, &b[..n]) } else { storage::Disk.save(&b[..n]) };
                    shell.saved(ok);
                    console::puts(if ok { "[ok] impostazioni salvate\n" } else { "[errore] impostazioni non salvate\n" });
                    dirty = true;
                }
                // Un frame per tick: si disegna solo allo scoccare del tick e solo se sporco.
                let t = timer::now_us();
                if t >= next_frame {
                    next_frame += FRAME_US as u64;
                    if t > next_frame + FRAME_US as u64 {
                        next_frame = t + FRAME_US as u64; // in ritardo: riparte dal tick corrente
                    }
                    if let (true, Some(d)) = (disks_open, disks.as_mut()) {
                        d.frame(&f, shell.theme as usize);
                    } else if let (true, Some(st)) = (studio_open, studio.as_mut()) {
                        st.frame(&f);
                    } else if let Some(c) = chess.as_mut() {
                        c.frame(&f);
                    } else if let Some(g) = game.as_mut() {
                        g.tick();
                        wilkanoid::render::render(g, f.back_px(), f.w as usize, f.h as usize);
                        f.flush();
                    } else if let (true, Some(a)) = (cards_open, cards.as_mut()) {
                        a.tick((t / 1000) as u32);
                        // Si ridisegna solo se qualcosa è cambiato: input, animazione, mossa o messaggio.
                        let sig = (a.last_move, a.screen as u8, a.banner.is_some());
                        if dirty || a.animating() || sig != cards_sig {
                            cards_sig = sig;
                            let mut c = f.canvas_px(0);
                            napoletane::view::draw(&mut c, a, f.w, f.h);
                            haiku_gui::render::pointer(&mut c, pointer.x, pointer.y);
                            f.flush();
                            bud.record((timer::now_us() - t) as u32);
                            dirty = false;
                        }
                    } else {
                        if dirty {
                            dmg.everything();
                        }
                        dirty = false;
                        let plan = dmg.take(&shell);
                        if plan != haiku_gui::damage::Repaint::None {
                            // Compositore se c'è memoria; altrimenti disegno diretto di tutto.
                            let done = comp.as_mut().is_some_and(|c| c.frame(&f, &shell, plan, (cx, cy), prev_cursor));
                            if !done {
                                let mut c = f.canvas(shell.theme as usize);
                                haiku_gui::render::draw_live(&mut c, &shell);
                                haiku_gui::render::pointer(&mut c, cx, cy);
                                f.flush();
                            }
                            prev_cursor = (cx, cy);
                            let us = (timer::now_us() - t) as u32;
                            if done && !matches!(plan, haiku_gui::damage::Repaint::Full) {
                                bud_c.record(us);
                            } else {
                                bud.record(us);
                            }
                        }
                    }
                    if t >= next_report {
                        next_report += 1_000_000;
                        if bud.frames + bud_c.frames != reported {
                            reported = bud.frames + bud_c.frames;
                            if bud_c.frames > 0 {
                                console::puts("[budget] ricomposti ");
                                console::put_dec(bud_c.frames);
                                console::puts(" medio ");
                                console::put_dec(bud_c.avg_us());
                                console::puts(" us max ");
                                console::put_dec(bud_c.max_us);
                                console::puts(" us\n");
                            }
                            console::puts("[budget] frame ");
                            console::put_dec(bud.frames);
                            console::puts(" sforati ");
                            console::put_dec(bud.over);
                            console::puts(" medio ");
                            console::put_dec(bud.avg_us());
                            console::puts(" us max ");
                            console::put_dec(bud.max_us);
                            console::puts(" us\n");
                        }
                    }
                }
            }
        }
        None => {
            // Senza schermo grafico la scrivania va in caratteri sulla seriale (docs/forme.md).
            if mem::big_heap() {
                desk::run(None);
            }
            kprintln!("[avviso] nessun framebuffer VBE, resto a testo")
        }
    }

    kprintln!("Sistema fermo.");
    halt()
}

// App di sistema: FILE, terminale, calcolatrice, browser, editor, impostazioni, orologio, lettore. Titoli in maiuscole per il font 3×5.
static ICONS: [haiku_gui::Icon; 11] = [
    haiku_gui::Icon { label: "FILE", app: 1, title: "FILE", w: 300, h: 180 },
    haiku_gui::Icon { label: "TERM", app: 2, title: "TERMINALE", w: 240, h: 150 },
    haiku_gui::Icon { label: "CALC", app: 3, title: "CALCOLATRICE", w: 80, h: 80 },
    haiku_gui::Icon { label: "WEB", app: 4, title: "BROWSER", w: 120, h: 80 },
    haiku_gui::Icon { label: "EDIT", app: 5, title: "EDITOR", w: 120, h: 80 },
    haiku_gui::Icon { label: "SET", app: 6, title: "IMPOSTAZIONI", w: 280, h: 170 },
    haiku_gui::Icon { label: "ORA", app: 7, title: "ORA", w: 80, h: 80 },
    haiku_gui::Icon { label: "READ", app: 8, title: "LETTORE", w: 120, h: 80 },
    haiku_gui::Icon { label: "IDE", app: 9, title: "IDE", w: 160, h: 120 },
    haiku_gui::Icon { label: "DOC", app: 10, title: "DOCUMENTI", w: 120, h: 80 },
    haiku_gui::Icon { label: "SCACCHI", app: 11, title: "SCACCHI", w: 120, h: 100 },
];

/// Dopo un tasto: se fuori dalle finestre non è cambiato nulla, basta ridisegnare la finestra
/// attiva (compositore); altrimenti ridisegno completo.
fn content_only(shell: &haiku_gui::Shell, before: u64, dmg: &mut haiku_gui::damage::Damage, dirty: &mut bool) {
    match shell.wm.top() {
        Some(w) if !shell.desk && haiku_gui::damage::layout_sig(shell) == before => dmg.window(w.app, w.frame),
        _ => *dirty = true,
    }
}

/// Monolite → scheduler → core: un'app pesante chiede 4 thread, il registro ne concede quanti ne
/// entrano, la federazione (`cpumk`) sceglie i core e si divide il lavoro. Misura contro 1 core.
fn sched_bench(cores: u32) {
    use haiku_mk::ledger::{Ledger, Quota, Res};
    use haiku_sched::cores::mix_work;
    const N: usize = 16_000_000;
    let mut l: Ledger<2> = Ledger::new(Res { cpu_threads: cores as u16, gpu_pct: 100, ram_kb: 1024, vram_kb: 0 }, 10, Res::default());
    let _ = l.admit(1, Res { cpu_threads: 1, ..Res::default() });
    let grant = l.request(1, Res { cpu_threads: 4, ..Res::default() }).map_or(1, |g| g.cpu_threads as usize);
    let mask = cpumk::app_cores(1, grant, cores as usize).mask();
    let t0 = timer::now_us();
    let one = mix_work(N);
    let t1 = timer::now_us();
    let many = smp::run(mask, mix_work, N);
    let t2 = timer::now_us();
    cpumk::report(1);
    cpumk::release(1);
    console::puts(if one == many { "[ok] scheduler: " } else { "[ERRORE] scheduler: " });
    console::put_dec(mask.count_ones());
    console::puts(" core pesanti (quota ");
    console::put_dec(grant as u32);
    console::puts("), ");
    console::put_dec(((t2 - t1) / 1000) as u32);
    console::puts(" ms contro ");
    console::put_dec(((t1 - t0) / 1000) as u32);
    console::puts(" ms su 1 core\n");
}

fn halt() -> ! {
    loop {
        unsafe { asm!("hlt", options(nomem, nostack)) };
    }
}

/// Il pacco dei file manca o non è di questo kernel: si dice e ci si ferma. Lo slot in prova non
/// viene confermato, quindi al riavvio torna la versione di prima.
fn senza_pacco() -> ! {
    use haiku_gui::{layout::Rect, palette::Tok, render::Canvas};
    const RIGHE: [&str; 3] = ["File di sistema mancanti o rovinati.", "Spegni e riaccendi: se hai appena aggiornato,", "torna la versione di prima. Se no, reinstalla HaikuOS."];
    kprintln!("[ERRORE] file di sistema mancanti o rovinati: sistema fermo");
    if let Some(f) = fb::init() {
        let mut c = f.canvas(0);
        c.fill(Rect::new(0, 0, f.w / f.scale, f.h / f.scale), Tok::T0);
        for (i, r) in RIGHE.iter().enumerate() {
            c.text(24, 24 + 20 * i as i32, r, Tok::T3);
        }
        f.flush();
    }
    halt()
}

/// Scrive `core::fmt` sulla console: serve al panic per stampare il messaggio.
struct Out;

impl core::fmt::Write for Out {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        console::puts(s);
        Ok(())
    }
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    use core::fmt::Write;
    unsafe { asm!("cli", options(nomem, nostack)) };
    console::quiet(false);
    let mut o = Out;
    let _ = write!(o, "\n[PANIC] {}", info.message());
    if let Some(l) = info.location() {
        let _ = write!(o, "\n[PANIC] in {}:{}:{}", l.file(), l.line(), l.column());
    }
    kprintln!("\n[PANIC] sistema fermo");
    halt()
}
