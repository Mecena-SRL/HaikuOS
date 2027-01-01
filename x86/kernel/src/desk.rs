//! Avvio della scrivania configurata (`haiku-desk`): logo con barra di avanzamento (q100),
//! schermata di accesso (q102), poi barra, dock e app. Input PS/2 grezzo con modificatori e
//! rotella; si ridisegna solo quando la scena cambia, altrimenti si sposta solo il puntatore.
use alloc::string::String;
use alloc::vec::Vec;
use crate::fb::Fb;
use crate::io::outb;
use crate::{console, gpus, rtc, timer};
use haiku_desk::celle::{tasti, Celle};
use haiku_desk::input::{Event, Ps2};
use haiku_desk::{Desk, Time};
use haiku_gpu::hal::{Error, Gpu, Part, Point};
use crate::mouse::{init_ps2, read_byte, wait_write, DATA};

/// Ripetizione dei tasti: sulla tastiera PS/2 la fa lei (comando 0xF3), su USB la facciamo noi.
fn ripetizione(ritardo_ms: u32, al_secondo: u32) {
    crate::usbhid::repeat(ritardo_ms, al_secondo);
    // Bit 5-6 l'attesa a passi di 250 ms, bit 0-4 la frequenza (30, 20, 10 al secondo).
    let v = ((ritardo_ms / 250 - 1).min(3) << 5) as u8 | match al_secondo { 30.. => 0x00, 20.. => 0x04, _ => 0x0C };
    for b in [0xF3, v] {
        wait_write();
        unsafe { outb(DATA, b) };
        read_byte();
    }
}

fn now_time() -> Time {
    let (year, month, day, hour, min, sec) = rtc::datetime_a(timer::now_us() / 1000);
    Time { year, month, day, hour, min, sec }
}

/// Logo e barra di avanzamento direttamente sul framebuffer.
pub fn splash(f: &Fb, pct: i32) {
    let scale = if f.w >= 2560 { 512 } else { 256 };
    haiku_desk::desk::splash(f.back_px(), f.w, f.h, f.w as usize, scale, pct);
    f.flush();
}

/// Nanosecondi del 1970 all'accensione. Una volta sola: l'orologio di sistema va a secondi, e leggerlo
/// ogni volta farebbe saltare l'ora dei programmi.
fn linux_real() -> u64 {
    static AT: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
    let o = core::sync::atomic::Ordering::Relaxed;
    if AT.load(o) == 0 {
        AT.store((rtc::unix() * 1_000_000).saturating_sub(timer::now_us()) * 1000, o);
    }
    AT.load(o)
}

/// Quello che la macchina presta alle pagine del Browser.
static PAGINE: haiku_desk::apps::web::Motore = haiku_desk::apps::web::Motore {
    ora: || (linux_real() / 1000 + timer::now_us()) as f64 / 1000.0,
    prepara: |it| {
        it.free = crate::mem::heap_counter();
        it.tz = rtc::zone();
        it.rng = crate::rng::u64() | 1;
        it.host.random = Some(crate::rng::fill);
        it.set_stack(3 << 20);
        // nell'emulatore delle prove, decine di volte più lento, gli script si fermano solo a passi
        it.time = (!cfg!(feature = "web-test")).then_some(PAGINE.ora);
        it.pulse = &crate::apic::APIC_TICKS;
    },
    libera: crate::mem::heap_counter,
};

/// La scrivania fuori dal kernel, in prova: stesso mouse e stessa rotella di quella interna.
#[cfg(feature = "scrivania-fuori")]
pub fn run_fuori(f: &Fb) {
    let wheel = init_ps2();
    crate::usbhid::set_wheel(wheel);
    // SAFETY: `run_fuori` non torna finché il processo gira; il framebuffer vive quanto il kernel.
    crate::scrivania::run(unsafe { &*(f as *const Fb) }, wheel);
}

/// Le schede video per chi dipinge la scrivania.
struct Schede;

impl hdraw::Schede for Schede {
    fn quali(&self) -> Vec<(usize, &'static str)> {
        gpus::painters()
    }
    fn con(&self, k: usize, f: &mut dyn FnMut(&mut dyn Gpu)) {
        gpus::on(k, f)
    }
    fn da(&self) -> Point {
        Point { line: gpus::PAINT, value: gpus::LINES.next(gpus::PAINT).value - 1 }
    }
    fn aspetta(&self, gpu: &mut dyn Gpu, p: Point) -> Result<(), Error> {
        haiku_gpu::conform::wait(gpu, &gpus::LINES, p, &timer::now_us)
    }
    fn ora(&self) -> u64 {
        timer::now_ns()
    }
    fn scrivi(&self, riga: &str) {
        kprintln!(riga)
    }
}

/// Con `fo` sullo schermo; senza, la scrivania intera in caratteri sulla seriale (80×24, forma
/// Terminale, docs/forme.md): tasti dalla seriale, solo le celle cambiate in uscita.
pub fn run(fo: Option<&Fb>) -> ! {
    let (w, h) = fo.map_or((640, 384), |f| (f.w, f.h));
    let scale = if w >= 2560 { 512 } else { 256 };
    if let Some(f) = fo {
        splash(f, 70);
    }
    let wheel = init_ps2();
    let mut dec = Ps2::new();
    // La rotella può arrivare da USB o da un touchpad anche se il mouse PS/2 non ce l'ha.
    dec.wheel = true;
    crate::input::packets(wheel);
    haiku_desk::apps::web::set_net(crate::netio::desk_connect);
    haiku_desk::apps::web::set_motore(&PAGINE);
    static CORES: &dyn hvideo::Team = &crate::smp::Squadra;
    hvideo::set_team(&CORES);
    prisma::mem::set_free(crate::mem::heap_counter());
    if cfg!(feature = "web-test") {
        // Una riga sulla seriale per risposta: protocollo, codifica, byte (docs/internet.md).
        web::http::set_trace(|s| crate::console::serial(&alloc::format!("\r\n{} MB liberi, {s}", crate::mem::heap_free() >> 20)));
    }
    haiku_desk::net::set_stato(crate::netio::desk_stato);
    haiku_desk::net::set_fusione(crate::netio::desk_fusione, crate::nicpci::senza_driver);
    haiku_desk::vpn::set_stato(crate::vpn::stato);
    haiku_desk::stampa::set_ganci(crate::usbprint::hooks());
    haiku_desk::adb::set_ganci(crate::usbadb::hooks());
    haiku_desk::tbolt::set_ganci(crate::tbolt::hooks());
    haiku_desk::seriali::set_ganci(crate::usbser::hooks());
    haiku_desk::net::set_hnet(&crate::hnet::HOOKS);
    haiku_desk::updates::set_hooks(&crate::update::HOOKS);
    haiku_desk::ia::set_hooks(&crate::ia::HOOKS);
    haiku_desk::dizionario::set(crate::dizionario::leggi);
    haiku_desk::sysinfo::set(crate::profile::sysinfo);
    haiku_desk::misure::set(&crate::misure::GANCI);
    haiku_desk::sysinfo::set_disco(crate::kfs::disco);
    if let Some(f) = fo {
        crate::update::set_fb(f);
    }
    // Dati leggibili anche tornando all'altra copia del sistema.
    crate::kfs::set_zstd(crate::update::zstd_ok());
    crate::kfs::set_registro(crate::update::registro_ok());
    haiku_desk::wifi::set(&crate::wifi::HOOKS);
    haiku_desk::bluetooth::set(&crate::btusb::HOOKS);
    let mut d = Desk::new(w, h, scale);
    if crate::mem::inst_module().is_some() {
        d.set_live();
    }
    if fo.is_none() {
        d.set_inputs(haiku_desk::config::Ingressi { tocco: false, pad: false, puntatore: false, celle: true, tasti: false });
    }
    d.office_store = Some(crate::kfs::carta_write);
    d.fs.servizio = Some(crate::kfs::SERVIZIO);
    d.copie_disco = Some(crate::kfs::carta_copies);
    d.seals_store = Some(|v| {
        let ok = crate::kfs::library_write("Seals", v);
        console::puts(if ok { "[versioni] salvate\n" } else { "[avviso] versioni non salvate\n" });
        ok
    });
    // Casa cifrata per utente: i documenti si leggono dopo l'accesso (`load_docs`).
    d.home = Some(crate::kfs::home);
    haiku_desk::apps::iso::set_hooks(haiku_desk::apps::iso::Hooks { load: crate::user::iso_load, frame: crate::user::iso_frame, wants: crate::user::iso_wants, key: crate::user::iso_key, close: crate::user::iso_close, req: crate::user::iso_req, answer: crate::user::iso_answer, sorda: crate::user::iso_deaf, seq: crate::user::iso_seq, surf: crate::user::iso_surface, big: crate::mem::big_heap });
    haiku_desk::apps::macchina::set_ganci(&crate::hv::GANCI);
    // Prova in QEMU (`scripts/test-vm.sh finestra`): l'immagine arriva in Scaricati.
    #[cfg(feature = "vm-prova")]
    if let Some((_, b)) = crate::fwcfg::file("scarica-").into_iter().next() {
        let (dl, n) = (d.fs.downloads, b.len() as u64);
        d.fs.add(dl, "Prova.iso", haiku_desk::fs::Kind::Office(b), n, 0);
    }
    haiku_desk::suono::set_apri(crate::snd::open);
    haiku_desk::porte::set(&crate::snd::PORTS);
    haiku_desk::apps::diapason::suoni::set_disco(&crate::kfs::SUONI);
    haiku_desk::apps::diapason::nastri::set_casa(&crate::kfs::NASTRI);
    haiku_desk::apps::diapason::consegna::set_casa(&crate::kfs::CONSEGNE);
    haiku_desk::linux::set_hooks(haiku_desk::linux::Hooks {
        machine: || crate::linux::machine().map(|m| m as &mut dyn haiku_cushion::Machine),
        mono: || timer::now_us() * 1000,
        real: linux_real,
        random: crate::rng::u64,
        free: || (crate::mem::frames_free(), crate::mem::heap_free()),
        net: crate::linuxnet::new,
        pads: crate::usbpad::pads,
        rumble: crate::usbpad::rumble,
        officina: haiku_sistema::grande!("../../../apps/bin/officina-x86_64.gz"),
        github: if cfg!(feature = "web-test") { "http://github.prova" } else { "" },
    });
    static REGOLE: haiku_desk::apps::server::Regole = haiku_desk::apps::server::Regole { cartelle: crate::kfs::folder_rules, cambia: crate::kfs::set_folder_rules, spazio: crate::kfs::space_limit, limita: crate::kfs::set_space_limit, cerca: crate::kfs::deleted_find, cancellati: crate::kfs::deleted_next, rimetti: crate::kfs::bring_back };
    haiku_desk::apps::server::set_regole(&REGOLE);
    // Dischi è una finestra della scrivania: i dischi e il pool veri li dà il file system di sistema.
    haiku_desk::apps::dischi::set_host(haiku_desk::apps::dischi::Host { disks: crate::diskmode::disk_list, copies: crate::kfs::copies, pool: || crate::kfs::pool_info().unwrap_or_default(), new_volume: crate::kfs::create_volume, unlock: crate::kfs::unlock_volume, add_disk: crate::kfs::add_disk, add_spare: crate::kfs::add_spare, add_fast: crate::kfs::add_fast, replace_disk: crate::kfs::replace_disk, protect: crate::kfs::protect, limits: crate::kfs::limits, names: crate::kfs::names, remove_disk: crate::kfs::remove_disk, keep_disk: crate::kfs::keep_disk, check: crate::kfs::check, cover: crate::kfs::cover });
    haiku_desk::apps::camera::set_sorgente(haiku_desk::apps::camera::Sorgente { modo: crate::usbhid::cam_modo, archivio: crate::kfs::photo_write, frame: crate::usbhid::cam_frame, fps: crate::usbhid::cam_fps, regola: crate::usbhid::cam_regola });
    // SAFETY: un solo thread, prima che la scrivania disegni.
    unsafe { haiku_desk::ritocca::ARCHIVIO = Some(crate::kfs::photo_write) };
    d.power = Some(|r, t| {
        crate::kfs::library_write("Tables", t.as_bytes());
        if r { crate::acpi::reboot() } else { crate::acpi::poweroff() }
    });
    d.can_sleep = crate::acpi::can_suspend().is_some();
    d.mac = crate::mac::is();
    let mut coperchio = None;
    d.set_wall_gen(Some(crate::gpus::wallpaper));
    if let Some(f) = fo {
        // SAFETY: il buffer di lavoro esiste per tutta la vita del kernel.
        d.set_pittore(unsafe { hdraw::Pittore::scegli(&Schede, Part { addr: crate::fb::BACK, len: 4 * f.w as usize * f.h as usize }) });
    }
    d.set_time(now_time());
    // Dopo l'ora: il cambio d'ora ricalcola il tema e scarta lo sfondo in memoria.
    let mut saved = cache_load(&mut d);
    let mut last_save = timer::now_us();
    let mut last_tables = 0u64;
    accounts_load(&mut d);
    crate::nasd::load();
    apps_load(&mut d);
    // Chiavetta live: prima la proposta di installazione (come Ubuntu), poi la scrivania.
    if let (Some(f), Some(_)) = (fo, crate::mem::inst_module()) {
        install(f, &mut dec);
    }
    d.lock();
    if let Some(f) = fo {
        splash(f, 100);
    }
    console::puts("[ok] scrivania configurata: ");
    console::put_dec(d.w as u32);
    console::puts("x");
    console::put_dec(d.h as u32);
    console::puts(if wheel { " punti, rotella attiva\n" } else { " punti\n" });
    let mut next = 0u64;
    let mut last_sec = u32::MAX;
    let mut moved = true;
    let mut frames = 0u32;
    let mut locked = true;
    // Dischi è una finestra: la seriale dice quando compare e quando sparisce (prove in QEMU).
    let mut dischi = false;
    let mut ripeti = (500, 30);
    // Indirizzi a mano: scelta e numero di schede già visti (una USB può arrivare dopo).
    let mut indirizzi = (u32::MAX, 0);
    // Persona della sessione. Al cambio di persona si toglie ciò che è nato dopo l'avvio (id da
    // `base` in su) e i documenti di esempio tornano com'erano: niente passa da una casa all'altra.
    let mut who = String::new();
    let base = d.fs.len();
    let samples: Vec<(usize, haiku_desk::fs::Node)> = (0..base).filter(|&id| d.fs.exists(id) && d.fs.is_within(id, d.fs.home)).map(|id| (id, d.fs.node(id).clone())).collect();
    // Terminale: pixel solo per gli sfondi delle celle, tasti in attesa, ultima griglia mandata.
    let (mut px, mut keys, mut key_t, mut sent_grid) = (Vec::new(), Vec::new(), 0u64, None::<Celle>);
    if fo.is_none() {
        px = alloc::vec![0u32; (w * h) as usize];
        console::puts("[ok] scrivania in caratteri sulla seriale (80x24)\n");
        console::quiet(true);
    }
    // L'altro schermo, se all'avvio ce n'erano due: ci va solo ciò che un'app mostra a chi guarda (`App::fuori`).
    let altro = crate::gpus::other().filter(|_| fo.is_some());
    let mut di_la = altro.is_some();
    d.set_altro(altro);
    if let Some((w, h)) = altro {
        console::puts(&alloc::format!("[ok] altro schermo: {w}x{h}\n"));
    }
    // Voce del lettore di schermo e suono delle app: l'uscita c'è solo finché serve (senza scheda, muto).
    let mut voce: Option<crate::snd::Out> = None;
    // Aggiornamenti: conferma dell'avvio sano dopo un minuto, poi controllo ogni 24 ore.
    let mut upd_t = 0u64;
    // Ultimo input: la manutenzione di Kintsugi lavora solo a sistema fermo.
    let mut last_in = 0u64;
    // Foto da fotocamere e telefoni USB: dopo l'accesso, a sistema fermo da un secondo.
    let mut foto: Option<crate::usbptp::Import> = None;
    let mut prima = timer::now_us();
    loop {
        let now_in = timer::now_us();
        // Prova dei siti: i giri oltre il decimo di secondo finiscono sulla seriale (nessuno deve aspettare la rete).
        let giro = now_in - core::mem::replace(&mut prima, now_in);
        if cfg!(feature = "web-test") && giro > 100_000 {
            console::puts(&alloc::format!("[giro] {} ms\n", giro / 1000));
        }
        crate::kfs::housekeeping(now_in, now_in.saturating_sub(last_in));
        for (t, b) in crate::kfs::alerts() {
            d.notify(haiku_desk::app::AppKind::Disks, &t, &b);
        }
        for (t, b) in crate::tbolt::alerts() {
            d.notify(haiku_desk::app::AppKind::Settings, &t, &b);
        }
        crate::nic::poll_all();
        crate::pcie::poll();
        crate::tbolt::poll();
        crate::netio::poll();
        crate::vpn::poll();
        if cfg!(feature = "usbnet-test") {
            crate::usbnet::test();
        }
        if cfg!(all(feature = "radio-test", not(feature = "prova-s3"))) {
            crate::wifi::test();
            crate::btusb::test();
        }
        #[cfg(feature = "audio-test")]
        crate::uvc::test();
        crate::nasd::poll();
        crate::cpumk::organize();
        crate::snd::poll();
        crate::snd::volume(d.volume_uscita());
        let ora = (haiku_desk::net::giro(), crate::nic::all().len());
        if ora != indirizzi {
            indirizzi = ora;
            crate::netio::manuali();
        }
        // Fuso, ora rimessa e ripetizione dei tasti scelti nelle Impostazioni.
        haiku_desk::orologio::set_qui(d.cfg.citta);
        let sposta = haiku_desk::orologio::SHIFT.swap(0, core::sync::atomic::Ordering::Relaxed);
        if sposta != 0 {
            rtc::shift(sposta);
        }
        d.trackpad = {
            let c = &d.cfg;
            crate::usbhid::scelte(haiku_touch::pad::Scelte {
                velocita: c.tp_pct,
                tocco: c.tp_tocco,
                destro: c.tp_destro,
                // La scrivania gira già la rotella se il mouse è «naturale»: qui si compensa.
                naturale: c.tp_naturale != c.naturale,
                inerzia: c.tp_inerzia,
                zoom: c.tp_zoom,
                tre: c.tp_tre,
            })
        };
        if ripeti != (d.cfg.tasto_ritardo, d.cfg.tasto_frequenza) {
            ripeti = (d.cfg.tasto_ritardo, d.cfg.tasto_frequenza);
            ripetizione(ripeti.0, ripeti.1);
        }
        if crate::timer::now_us() >= upd_t.max(60_000_000) {
            if upd_t == 0 {
                if let Some(b) = crate::update::confirm() {
                    let body = alloc::format!("La build {b} non è partita: sei sulla build {}. Il sistema funziona come prima.", haiku_desk::updates::build());
                    d.notify(haiku_desk::app::AppKind::Settings, "Aggiornamento non riuscito", &body);
                }
                if cfg!(feature = "update-test") {
                    let _ = (crate::update::HOOKS.install)(false);
                }
            }
            upd_t = crate::timer::now_us() + 86_400_000_000;
            crate::update::auto(d.cfg.upd_auto.then_some(d.cfg.upd_anteprima));
        }
        if let Some(b) = crate::update::auto(None) {
            d.notify(haiku_desk::app::AppKind::Settings, "Aggiornamento disponibile", &alloc::format!("Build {b}: Impostazioni › Sistema"));
        }
        if d.voce_attiva() {
            voce = voce.or_else(crate::snd::Out::new);
            if let Some(c) = voce.as_mut() {
                c.pump(d.voce_da_capo(), |b| d.voce_pcm(b));
            }
        } else if voce.as_ref().is_some_and(|c| !c.busy()) {
            voce = None;
        }
        // Tutti i byte in attesa, poi un solo fotogramma.
        for _ in 0..64 {
            let Some((b, mouse)) = crate::input::byte() else { break };
            last_in = timer::now_us();
            if mouse {
                let mut out = [None; 3];
                dec.mouse(b, &mut out);
                for e in out.into_iter().flatten() {
                    d.event(e);
                    moved = true;
                }
            } else if let Some(e) = dec.key(b) {
                // Tasti del kernel solo a schermo sbloccato e se l'app davanti non li vuole per sé
                // (`App::claims`: F7 è il pannello di File e di Anteprima, come in KDE).
                let free = matches!(e, Event::Key(k, m) if !d.locked() && !d.claims(k, m));
                if let (Event::Key(haiku_desk::input::Key::F(12), _), true, Some(f)) = (e, free, fo) {
                    tour(f, &mut d);
                    moved = true;
                    continue;
                }
                // F7: Dischi da qualunque punto, dopo la conferma dell'amministratore (`Desk::open`).
                if let (Event::Key(haiku_desk::input::Key::F(7), _), true) = (e, free) {
                    d.open(haiku_desk::app::AppKind::Disks, None);
                    moved = true;
                    continue;
                }
                // F8: «Installa HaikuOS», solo dalla chiavetta live.
                if let (Event::Key(haiku_desk::input::Key::F(8), _), true, Some(f)) = (e, crate::mem::inst_module().is_some(), fo) {
                    install(f, &mut dec);
                    d.invalidate();
                    moved = true;
                    continue;
                }
                d.event(e);
                moved = true;
            }
        }
        while let Some(u) = crate::usbhid::media() {
            last_in = timer::now_us();
            d.tasto_media(u);
            moved = true;
        }
        crate::btusb::leds((dec.maiusc_fisse() as u8) << 1);
        // Dita e puntatori assoluti (`usbtouch.rs`), raccolti dalle letture qui sopra.
        while let Some(e) = crate::usbhid::dito() {
            last_in = timer::now_us();
            d.dito(e);
            moved = true;
        }
        // Tasti dal terminale; Esc può essere l'inizio di una sequenza: si aspettano 5 ms di quiete.
        if fo.is_none() {
            while let Some(b) = console::serial_read() {
                keys.push(b);
                key_t = timer::now_us();
            }
            if !keys.is_empty() && timer::now_us() > key_t + 5_000 {
                for e in tasti(&core::mem::take(&mut keys)) {
                    d.event(e);
                }
                moved = true;
            }
        }
        match (d.take_external(), fo) {
            (Some(haiku_desk::app::AppKind::Studio), Some(f)) => {
                studio(f, &mut dec);
                moved = true;
            }
            (Some(haiku_desk::app::AppKind::Setup), Some(f)) => {
                install(f, &mut dec);
                d.invalidate();
                moved = true;
            }
            _ => {}
        }
        let on = d.active_app() == Some(haiku_desk::app::AppKind::Disks);
        if on != dischi {
            dischi = on;
            console::puts(if on { "[ok] dischi aperto dalla scrivania\n" } else { "[ok] dischi chiuso\n" });
        }
        let now = timer::now_us();
        if now < next {
            // Il tempo che avanza è dei programmi che hanno ancora da fare; ogni 2 ms si rilegge l'input.
            if !d.avanza((next - now).min(2_000) * 1000) {
                crate::unimem::idle();
                // Niente da disegnare: CPU ferma fino al prossimo tick (1 ms), poi si rilegge l'input.
                crate::apic::idle();
            }
            continue;
        }
        next = now + 16_000;
        let t = now_time();
        if t.sec != last_sec {
            // Batteria ogni 30 s (l'EC risponde in qualche ms).
            if last_sec == u32::MAX || t.sec % 30 == 0 {
                let b = crate::battery::status().first().map(|b| b.percent);
                if b != d.battery {
                    d.battery = b;
                    d.invalidate();
                }
                if let Some(on) = b.and_then(|_| crate::battery::ac()) {
                    crate::pstate::power(!on);
                }
            }
            last_sec = t.sec;
            crate::mac::lid();
            // Chiuso adesso (non: trovato chiuso): si dorme.
            let aperto = crate::battery::lid_open();
            if d.can_sleep && core::mem::replace(&mut coperchio, aperto) == Some(true) && aperto == Some(false) {
                d.ask_sleep();
            }
            d.set_time(t);
        }
        let dirty = d.tick((now / 1000) as u32);
        if locked != d.locked() {
            locked = !locked;
            if !locked {
                let name = d.user_name();
                console::puts("[ok] accesso: ");
                console::puts(&name);
                console::puts("\n");
                crate::kfs::casa_di(d.uid);
                // Utente nuovo: i documenti della sua casa al posto di quelli di prima.
                if name != who {
                    d.fs.cambia_persona(base, &samples, |fs, id| haiku_desk::pacchetti::di(fs, id).is_some());
                    load_docs(&mut d);
                    d.fs.rimetti_sigilli(&crate::kfs::library_read("Seals").unwrap_or_default());
                    load_photos(&mut d);
                    for (cartella, nome, testa, h, size) in crate::kfs::musica_files() {
                        let dir = d.fs.mkdirs(d.fs.music, &cartella, 0);
                        d.fs.add_casa(dir, &nome, testa, h, size, 0);
                    }
                    haiku_desk::custodia::carica(&mut d.fs, alloc::boxed::Box::new(crate::kfs::CasaDisco));
                    crate::usbvol::reset(&mut d.fs);
                    crate::usbadb::reset();
                    foto = Some(crate::usbptp::Import::new());
                    who = name;
                    d.siti = crate::kfs::siti();
                    // I suoi tavoli (nomi e fogli aperti) prendono il posto della sessione di prima.
                    let t = crate::kfs::library_read("Tables").and_then(|v| String::from_utf8(v).ok()).unwrap_or_default();
                    d.load_tables(&t);
                    console::puts(if t.is_empty() { "[tavoli] nuovi\n" } else { "[tavoli] ritrovati\n" });
                }
            }
        }
        // La rete di Messaggi va anche a scrivania ferma.
        crate::trama_net::tick();
        // Chiavette USB collegate o staccate: un passo per giro, a scrivania aperta.
        if !locked {
            let (gen, now_min) = (d.fs.gen, d.now_min());
            if let Some((title, body)) = crate::usbvol::step(&mut d.fs, now_min) {
                d.notify(haiku_desk::app::AppKind::Files, &title, &body);
                moved = true;
            }
            if d.fs.gen != gen {
                d.invalidate();
                moved = true;
            }
        }
        // Una foto per giro: tra una e l'altra la scrivania ridisegna e legge l'ingresso.
        if let Some(i) = foto.as_mut().filter(|_| !locked && now > last_in + 1_000_000) {
            let gen = d.fs.gen;
            let now_min = d.now_min();
            if let Some((name, n)) = i.step(&mut d.fs, now_min) {
                d.notify(haiku_desk::app::AppKind::Photos, "Foto dal dispositivo USB", &alloc::format!("{name}: {n} foto in Immagini"));
            }
            if d.fs.gen != gen {
                d.invalidate();
                moved = true;
            }
        }
        // Una miniatura per giro, a tastiera e mouse fermi: resta salvata per la prossima volta.
        if !locked && now > last_in + 500_000 {
            if let Some((id, h, riga, mini)) = d.miniatura_passo() {
                if let Some(size) = crate::kfs::foto_lunga(h).filter(|_| !mini.is_empty()) {
                    let salva = d.fs.da_ridurre.len() % 32 == 0;
                    if let Some(at) = crate::kfs::library_append("Thumbnails", &mini, false) {
                        let posto = (at, mini.len() as u32);
                        let mut v = Vec::new();
                        haiku_desk::foto_casa::accoda(&mut v, &crate::kfs::foto_voce(h, size), &riga, posto);
                        crate::kfs::library_append("Thumbnails.index", &v, salva);
                        haiku_desk::foto_casa::scritta(&mut d.fs, id, posto.0, posto.1);
                    }
                }
                moved = true;
            }
        }
        // Persone di Foto: accese o spente si salva subito; poi una foto per giro, finite le miniature.
        if core::mem::take(&mut d.fs.persone.cambiato) {
            crate::kfs::library_write("Faces", if d.fs.persone.acceso { &[1] } else { &[] });
        }
        if !locked && now > last_in + 2_000_000 && d.fs.da_ridurre.is_empty() {
            if let Some((h, dati)) = d.volti_passo() {
                if let Some(size) = (h & crate::kfs::DI_FOTO != 0).then(|| crate::kfs::foto_lunga(h)).flatten() {
                    let mut v = Vec::new();
                    haiku_desk::foto_casa::voce(&mut v, &crate::kfs::foto_voce(h, size), &dati);
                    crate::kfs::library_append("Faces", &v, d.fs.persone.da_fare.len() % 16 == 0);
                }
                moved = true;
            }
        }
        // Tavoli dell'utente: al massimo ogni 5 s, anche a scrivania ferma (un foglio che si lega
        // al suo documento dopo la pausa non ridisegna più), solo con la casa aperta.
        if !locked && now > last_tables + 5_000_000 {
            last_tables = now;
            if let Some(t) = d.take_tables_change() {
                console::puts(if crate::kfs::library_write("Tables", t.as_bytes()) { "[tavoli] salvati\n" } else { "[avviso] tavoli non salvati\n" });
            }
        }
        if dirty || moved {
            let t0 = timer::now_us();
            let zone = match fo {
                Some(f) => d.frame(f.back_px(), f.w as usize),
                None => d.frame(&mut px, w as usize),
            };
            let t1 = timer::now_us();
            match (fo, d.celle()) {
                (Some(f), _) => zone.iter().for_each(|r| f.flush_rect(r.x, r.y, r.w, r.h)),
                (None, Some(g)) => {
                    console::serial(&g.ansi(sent_grid.as_ref()));
                    sent_grid = Some(g.clone());
                }
                _ => {}
            }
            let sent = timer::now_us() - t1;
            if di_la && !crate::gpus::show_other(|px| d.altro(px)) {
                di_la = false;
                d.set_altro(None);
            }
            moved = false;
            frames += 1;
            if frames == 1 {
                console::puts("[desk] scrivania pronta a ");
                console::put_dec((timer::now_us() / 1000) as u32);
                console::puts(" ms dall'accensione, memoria usata ");
                console::put_dec((crate::mem::heap_used() >> 20) as u32);
                console::puts(" MB\n");
                if crate::update::started() {
                    d.notify(haiku_desk::app::AppKind::Settings, "Protezione dai dispositivi esterni spenta", "Due avvii di fila non sono riusciti. Per riaccenderla scegli dal menu di avvio «HaikuOS (riprova la protezione DMA)»");
                }
            }
            accounts_save(&mut d);
            server_save(&mut d);
            if let Some(v) = crate::system::files() {
                d.fs.sistema(&v);
            }
            setup_save();
            // Disegni nuovi (sfondo, miniature): la cache su disco si aggiorna, al massimo ogni 5 s.
            if d.cache_gen() != saved && timer::now_us() > last_save + 5_000_000 {
                saved = cache_save(&d);
                last_save = timer::now_us();
            }
            if frames % 30 == 1 {
                console::puts("[desk] fotogramma ");
                console::put_dec(((timer::now_us() - t0) / 1000) as u32);
                console::puts(" ms, flush ");
                console::put_dec(sent as u32);
                console::puts(" us");
                if let n @ 1.. = d.dalla_scheda() {
                    console::puts(", dalla scheda ");
                    console::put_dec(n);
                }
                console::puts("\n");
            }
        }
        // Dopo il disegno del blocco e i salvataggi del giro: ciò che cambia la persona è su disco.
        if d.take_sleep() {
            d.custodisci();
            accounts_save(&mut d);
            server_save(&mut d);
            setup_save();
            crate::kfs::library_write("Tables", d.tables_text().as_bytes());
            console::puts("[alim] sospensione\n");
            if crate::acpi::suspend() {
                console::puts("[alim] risveglio\n");
            } else {
                d.notify(haiku_desk::app::AppKind::Settings, "Sospensione non riuscita", "Il computer è rimasto acceso.");
            }
            d.invalidate();
            moved = true;
        }
    }
}

/// Documenti dell'utente della sessione (dalla sua casa) nella cartella Documenti.
fn load_docs(d: &mut Desk) {
    for (name, data) in crate::kfs::carta_files() {
        d.fs.documento(name, data);
    }
}

/// Il modello dei volti (SFace, `ia/scarica.sh`): senza, le persone non si accendono.
const MODELLO_VOLTI: &str = "volti-sface.onnx";

/// Persone di Foto accese da chi è entrato: `~/Library/Faces` è vuoto se spente, altrimenti un byte e le impronte.
fn persone_salvate(d: &mut Desk) {
    let dati = crate::kfs::library_read("Faces").unwrap_or_default();
    if dati.is_empty() || !haiku_desk::volti::accendi(&mut d.fs, true) {
        return;
    }
    d.fs.persone.cambiato = false;
    let voci = haiku_desk::foto_casa::voci(&dati[1..]);
    for id in d.fs.all_of(d.fs.pictures, |k| matches!(k, haiku_desk::fs::Kind::Image { .. })) {
        let Some(h) = d.fs.numero(id).filter(|h| h & crate::kfs::DI_FOTO != 0) else { continue };
        let Some(size) = crate::kfs::foto_lunga(h) else { continue };
        if let Some(v) = voci.get(crate::kfs::foto_voce(h, size).as_bytes()) {
            haiku_desk::volti::salvate(&mut d.fs, id, v);
        }
    }
    haiku_desk::volti::gia_viste(&mut d.fs);
}

/// Foto dell'utente (`Pictures` della sua casa) in Immagini; quelle già presenti per nome restano. Restano sul
/// disco: di quelle già viste si legge solo la riga dei dati, la miniatura quando si disegna (`haiku_desk::foto_casa`).
fn load_photos(d: &mut Desk) {
    use haiku_desk::foto_casa;
    let t0 = timer::now_us();
    d.fs.mini_leggi = Some(|at, n| crate::kfs::library_pezzo("Thumbnails", at, n as usize));
    let indice = crate::kfs::library_read("Thumbnails.index").unwrap_or_default();
    let mut voci = foto_casa::indice(&indice);
    let nomi: alloc::collections::BTreeSet<String> = d.fs.children(d.fs.pictures).into_iter().map(|i| d.fs.node(i).name.clone()).collect();
    let foto: Vec<_> = crate::kfs::photo_files().into_iter().filter(|f| !nomi.contains(&f.0)).map(|(name, h, size)| (crate::kfs::foto_voce(h, size), name, h, size)).collect();
    // Più della metà dei JPEG è di foto tolte o cambiate: si tengono solo quelli vivi. L'indice si svuota prima, così
    // se ci si ferma a metà le miniature si rifanno invece di puntare nel posto sbagliato.
    let vive: Vec<(u64, u32)> = foto.iter().filter_map(|f| voci.get(f.0.as_bytes()).map(|v| v.1)).collect();
    let (somma, lungo) = (vive.iter().map(|v| v.1 as u64).sum::<u64>(), voci.values().map(|v| v.1 .0 + v.1 .1 as u64).max().unwrap_or(0));
    if lungo > 2 * somma + (1 << 20) && crate::kfs::library_write("Thumbnails.index", &[]) && crate::kfs::library_tieni("Thumbnails", &vive) {
        let (mut nuovo, mut at) = (Vec::new(), 0);
        for f in &foto {
            if let Some(v) = voci.get_mut(f.0.as_bytes()) {
                v.1 .0 = at;
                at += v.1 .1 as u64;
                foto_casa::accoda(&mut nuovo, &f.0, v.0, v.1);
            }
        }
        crate::kfs::library_write("Thumbnails.index", &nuovo);
    }
    // Le persone sono di chi entra: si riparte da capo, col suo file (vuoto = spente; dentro, le impronte salvate).
    d.fs.persone = Default::default();
    d.fs.persone.modello = Some(|| crate::grandi::tutto(MODELLO_VOLTI));
    let (dir, mut n) = (d.fs.pictures, 0);
    for (chiave, name, h, size) in foto {
        match voci.get(chiave.as_bytes()) {
            Some(&(riga, jpeg)) if foto_casa::salvata(&mut d.fs, dir, &name, riga, jpeg, h, size) => {}
            _ => n += !foto_casa::nuova(&mut d.fs, dir, &name, &crate::kfs::foto_leggi(h, 192 << 10).unwrap_or_default(), h, size) as u32,
        }
    }
    persone_salvate(d);
    console::puts(&alloc::format!("[foto] indice di {} KB, {} salvate, {} da fare, {n} non lette, {} ms\n", indice.len() >> 10, d.fs.mini.len(), d.fs.da_ridurre.len(), (timer::now_us() - t0) / 1000));
}

/// File della cache dei disegni (docs/render-cache.md).
const CACHE: &str = "/sistema/cache-disegni";
/// Utenti e gruppi del sistema (solo hash delle password, mai in chiaro).
const ACCOUNTS: &str = "/Library/Accounts";
/// File di prima: letti solo finché `ACCOUNTS` non esiste, per non perdere utenti e password.
const PASSWORD: &str = "/sistema/password";
/// Condivisioni e servizi del Server.
const SERVER: &str = "/sistema/server";
/// VPN senza utenti con password; con loro sta nella casa cifrata (`vpn_file`).
const VPN: &str = "/Library/Vpn";
const WIFI: &str = "/Library/Wifi";
/// Chiavi di Trama e conversazioni di Messaggi (`haiku_desk::messaggi_dati`).
const MESSAGES: &str = "/Library/Messages";

fn salt() -> [u8; 16] {
    let mut s = [0u8; 16];
    s.copy_from_slice(&crate::rng::bytes32()[..16]);
    s
}

fn read_text(path: &str) -> Option<String> {
    crate::kfs::read(path).and_then(|v| String::from_utf8(v).ok()).filter(|t| !t.is_empty())
}

/// App installate (`/Applications/<id>.hpk`): la scrivania ne tiene la descrizione, i byte restano su disco.
fn apps_load(d: &mut Desk) {
    haiku_desk::pacchetti::set_disco(haiku_desk::pacchetti::Disco { fai: crate::kfs::app_op, leggi: crate::kfs::app_read, casa: crate::kfs::app_home, vecchia: crate::kfs::app_vecchia, seme: crate::kfs::app_seed });
    let mut n = [0; 2];
    for (id, len, cestino) in crate::kfs::apps() {
        n[cestino as usize] += d.carica_app(&id, len, cestino) as u32;
    }
    console::puts("[hpk] app installate: ");
    console::put_dec(n[0]);
    console::puts(", nel Cestino: ");
    console::put_dec(n[1]);
    console::puts("\n");
    #[cfg(feature = "hpk-test")]
    hpk_test(d);
    // Programmi Windows veri con le finestre, che non stanno nel repo: li dà chi prova.
    #[cfg(feature = "win-test")]
    for (nome, b) in crate::fwcfg::file("scaricati/") {
        let (dl, n) = (d.fs.downloads, b.len() as u64);
        d.fs.add(dl, &nome, haiku_desk::fs::Kind::Office(b), n, 0);
    }
    if cfg!(feature = "audio-test") {
        // Un brano vero da aprire (`test-musica.sh`): 12 secondi di nota a 1 kHz, AAC a 44,1 kHz.
        let b = include_bytes!("../../../prisma/tests/data/nota.m4a");
        d.fs.add(d.fs.downloads, "Collaudo.m4a", haiku_desk::fs::Kind::Office(b.to_vec()), b.len() as u64, 0);
        // Una nota sola tagliata in due file, lontano da uno zero: suonati di fila, il taglio non si deve sentire.
        let one: [i16; 441] = core::array::from_fn(|i| (haiku_desk::geom::sin1024((i as i32 * 10 % 441) * 1024 / 441) * 8) as i16);
        let taglio = 44_100 * 6 + 10;
        for (nome, da, a) in [("Riprova 1.flac", 0, taglio), ("Riprova 2.flac", taglio, 44_100 * 12)] {
            let pcm = prisma::Pcm { rate: 44_100, channels: 1, data: (da..a).map(|i| one[i % 441]).collect() };
            if let Ok(b) = prisma::audio::encode(&pcm, prisma::audio::Format::Flac) {
                let (dir, n) = (d.fs.music, b.len() as u64);
                d.fs.add(dir, nome, haiku_desk::fs::Kind::Office(b), n, 0);
            }
        }
    }
}

/// In Download un `.exe` e due pacchetti firmati con una radice di prova: un'app vera e una che dice di venire da Linux.
#[cfg(feature = "hpk-test")]
fn hpk_test(d: &mut Desk) {
    use haiku_pkg::{pack, public_key, sign_dev_key, EXEC};
    let (radice, dev) = ([1u8; 32], [2u8; 32]);
    haiku_desk::pacchetti::set_test_root(public_key(&radice));
    // Solo per vedere il segno sull'icona: dentro c'è un programma di HaikuOS.
    haiku_desk::pacchetti::set_strato(haiku_pkg::Origin::Linux);
    let chain = sign_dev_key(&radice, &public_key(&dev));
    let elf = include_bytes!("../../../apps/bin/calendario-x86_64.elf");
    for (id, name, ext, extra) in [("org.esempio.agenda", "Agenda", "hpk", "caps = [\"net\"]"), ("org.esempio.tratto", "Tratto", "hlw", "origin = \"linux\"")] {
        let m = alloc::format!("id = \"{id}\"\nname = \"{name}\"\nversion = \"1.0.0\"\narch = \"x86_64\"\nentry = \"bin/app\"\nwindow = \"760x560\"\n{extra}\n");
        if let Ok(b) = pack(&m, &[("bin/app", elf, EXEC)], &dev, &chain) {
            let (dl, n) = (d.fs.downloads, b.len() as u64);
            d.fs.add(dl, &alloc::format!("{}.{ext}", name.to_lowercase()), haiku_desk::fs::Kind::Office(b), n, 0);
        }
    }
    // E due programmi Windows com'è, da installare in un file solo: uno da terminale e uno con le finestre.
    let dl = d.fs.downloads;
    for (n, b) in [("ciao.exe", &include_bytes!("../../../apps/bin/win-ciao-x86_64.exe")[..]), ("finestra.exe", include_bytes!("../../../apps/bin/win-finestra-x86_64.exe"))] {
        d.fs.add(dl, n, haiku_desk::fs::Kind::Office(b.to_vec()), b.len() as u64, 0);
    }
}

fn accounts_load(d: &mut Desk) {
    d.set_entropy(salt());
    haiku_desk::messaggi_dati::set_random(crate::rng::bytes32());
    haiku_desk::password_dati::set_random(crate::rng::bytes32());
    // Prova a più macchine (`scripts/duo.py`): identità, appunti e relay li dà QEMU.
    #[cfg(feature = "duo-test")]
    for (nome, dati) in crate::fwcfg::file("duo-") {
        match nome.as_str() {
            "seme" => haiku_desk::messaggi_dati::set_random(core::array::from_fn(|i| dati[i % dati.len()])),
            _ => d.clip = String::from_utf8_lossy(&dati).into_owned(),
        }
        haiku_desk::messaggi_dati::set_relay([10, 0, 2, 2], 4651);
    }
    if !crate::kfs::ready() {
        return;
    }
    passwords_load();
    if let Some(t) = read_text(ACCOUNTS) {
        console::puts(if d.load_accounts(&t) { "[ok] utenti caricati da /Library/Accounts\n" } else { "[avviso] utenti illeggibili\n" });
    }
    if let Some(t) = read_text(SERVER) {
        d.load_server(&t);
        console::puts("[ok] condivisioni e servizi del Server caricati\n");
    }
    for v in &haiku_desk::salvate::VOCI {
        if let Some(t) = read_text(&alloc::format!("/Library/{}", v.nome)) {
            (v.carica)(&t);
            if v.nome == "NetworkPreferences" {
                console::puts("[ok] preferenze di rete per app caricate\n");
            }
        }
    }
    if let Some(t) = read_text(VPN) {
        haiku_desk::vpn::load(&t);
        console::puts("[ok] vpn: configurazione caricata\n");
    }
    if let Some(t) = read_text(WIFI) {
        haiku_desk::wifi::load(&t);
    }
    if let Some(t) = read_text(PASSWORD) {
        d.load_password(&t);
    }
    if let Some(t) = read_text(MESSAGES) {
        haiku_desk::messaggi_dati::load(&t);
    }
    // Nodi Fantasma: righe «chiave a.b.c.d:porta» in /Library/MessagesNodes.
    if let Some(t) = read_text("/Library/MessagesNodes") {
        haiku_desk::messaggi_dati::load_nodes(&t);
    }
    // Chi mette il file `/Library/MessagesServe` fa girare il relay su questo dispositivo (porta 4651).
    crate::trama_net::serve(crate::kfs::read("/Library/MessagesServe").is_some());
    // Relay: «a.b.c.d:porta» in /Library/MessagesRelay (se non c'è, solo tunnel diretti).
    if let Some((ip, port)) = read_text("/Library/MessagesRelay").and_then(|t| haiku_desk::messaggi_dati::parse_endpoint(t.trim())) {
        haiku_desk::messaggi_dati::set_relay(ip, port);
    }
}

fn accounts_save(d: &mut Desk) {
    if let Some(t) = d.take_accounts_change() {
        d.set_entropy(salt());
        let ok = crate::kfs::ready() && crate::kfs::write(ACCOUNTS, t.as_bytes());
        console::puts(if ok { "[ok] utenti salvati in /Library/Accounts\n" } else { "[avviso] utenti non salvati: disco non pronto\n" });
        if ok {
            crate::nasd::load();
        }
    }
}

/// Password: chiave della cassaforte (nasce a caso al primo avvio) e voci cifrate (`HPW1`).
const PASSWORDS: &str = "/Library/Passwords";
const PASSWORDS_KEY: &str = "/Library/PasswordsKey";

fn passwords_load() {
    let key = match crate::kfs::read(PASSWORDS_KEY).filter(|k| k.len() == 32) {
        Some(k) => k,
        None => {
            let k = crate::rng::bytes32().to_vec();
            if !crate::kfs::write(PASSWORDS_KEY, &k) {
                console::puts("[avviso] password: chiave non salvata, le voci restano solo in memoria\n");
                return;
            }
            k
        }
    };
    haiku_desk::password_dati::set_key(key[..].try_into().unwrap());
    haiku_desk::password_dati::set_home(passwords_home);
    if let Some(f) = crate::kfs::read(PASSWORDS) {
        haiku_desk::password_dati::load(&f);
        console::puts("[ok] password caricate da /Library/Passwords\n");
    }
}

/// Casa aperta: la cassaforte di Password di quell'utente, chiave compresa, sta nella sua casa cifrata
/// (`/Users/<nome>/Library`), che si apre solo con la sua password (docs/users.md).
fn passwords_home(user: &str) -> Option<([u8; 32], Vec<u8>)> {
    let dir = alloc::format!("/Users/{user}/Library");
    let kp = alloc::format!("{dir}/PasswordsKey");
    let key = match crate::kfs::read(&kp).filter(|k| k.len() == 32) {
        Some(k) => k,
        None => {
            let k = crate::rng::bytes32().to_vec();
            if !crate::kfs::write_in(&dir, &kp, &k) {
                return None;
            }
            k
        }
    };
    console::puts("[ok] password: cassaforte nella casa cifrata\n");
    Some((key[..].try_into().ok()?, crate::kfs::read(&alloc::format!("{dir}/Passwords")).unwrap_or_default()))
}

fn setup_save() {
    if let Some(f) = haiku_desk::password_dati::take_change() {
        let u = haiku_desk::password_dati::user();
        let path = if u.is_empty() { PASSWORDS.into() } else { alloc::format!("/Users/{u}/Library/Passwords") };
        let ok = crate::kfs::ready() && crate::kfs::write(&path, &f);
        console::puts(if ok { "[ok] password salvate\n" } else { "[avviso] password non salvate: disco non pronto\n" });
        // Le voci di prima dell'accesso sono passate nella casa: la cassaforte del sistema si toglie.
        if ok && haiku_desk::password_dati::take_migrated() {
            crate::kfs::unlink(PASSWORDS);
            crate::kfs::unlink(PASSWORDS_KEY);
        }
    }
    if let Some(t) = haiku_desk::messaggi_dati::take_change() {
        let ok = crate::kfs::ready() && crate::kfs::write(MESSAGES, t.as_bytes());
        #[cfg(feature = "duo-test")]
        for r in t.lines().filter(|l| l.starts_with("M\t") || l.starts_with("C\t") || l.starts_with("X\t")) {
            console::puts("[duo] ");
            console::puts(r);
            console::puts("\n");
        }
        console::puts(if ok { "[ok] messaggi salvati in /Library/Messages\n" } else { "[avviso] messaggi non salvati: disco non pronto\n" });
    }
}

/// Un file dell'utente entrato, nella sua casa cifrata (`/Users/<nome>/Library`); prima degli utenti con
/// password in `/Library`.
struct Suo {
    nome: &'static str,
    /// Per i messaggi sulla seriale.
    cosa: &'static str,
    /// Di chi è quello caricato (vuoto = del sistema).
    di: String,
    load: fn(&str),
    take: fn() -> Option<String>,
    file: fn() -> String,
}

/// La VPN ha dentro la chiave privata; la rete Wi-Fi dice dove si è stati; la rubrica, chi si conosce.
static mut SUOI: [Suo; 4] = [
    Suo { nome: "Contacts.photos", cosa: "contatti: foto", di: String::new(), load: haiku_desk::rubrica_dati::foto_load, take: haiku_desk::rubrica_dati::foto_change, file: haiku_desk::rubrica_dati::foto_file },
    Suo { nome: "Contacts.vcf", cosa: "contatti: rubrica", di: String::new(), load: haiku_desk::rubrica_dati::load, take: haiku_desk::rubrica_dati::take_change, file: haiku_desk::rubrica_dati::file },
    Suo { nome: "Vpn", cosa: "vpn: configurazione", di: String::new(), load: haiku_desk::vpn::load, take: haiku_desk::vpn::take_change, file: haiku_desk::vpn::file },
    Suo { nome: "Wifi", cosa: "wifi: rete", di: String::new(), load: haiku_desk::wifi::load, take: haiku_desk::wifi::take_change, file: haiku_desk::wifi::file },
];

/// Segue l'utente che entra e salva i cambi.
fn suoi_save() {
    // SAFETY: la scrivania gira su un solo thread.
    for s in unsafe { &mut *core::ptr::addr_of_mut!(SUOI) } {
        let u = haiku_desk::password_dati::user();
        let path = |u: &str| if u.is_empty() { alloc::format!("/Library/{}", s.nome) } else { alloc::format!("/Users/{u}/Library/{}", s.nome) };
        let mut migrata = false;
        if s.di != u {
            let nuovo = read_text(&path(u));
            // Primo utente con password e niente di suo: quello del sistema diventa il suo.
            migrata = s.di.is_empty() && nuovo.is_none() && !(s.file)().is_empty();
            s.di = u.into();
            if !migrata {
                let _ = (s.take)();
                (s.load)(nuovo.as_deref().unwrap_or(""));
            }
        }
        let Some(t) = (s.take)().or_else(|| migrata.then(s.file)) else { continue };
        let ok = crate::kfs::ready()
            && match (t.is_empty(), u.is_empty()) {
                (true, _) => crate::kfs::unlink(&path(u)),
                (_, true) => crate::kfs::write(&path(u), t.as_bytes()),
                _ => crate::kfs::write_in(&alloc::format!("/Users/{u}/Library"), &path(u), t.as_bytes()),
            };
        if ok && migrata {
            crate::kfs::unlink(&path(""));
        }
        console::puts(&if ok { alloc::format!("[ok] {} salvata\n", s.cosa) } else { alloc::format!("[avviso] {} non salvata\n", s.cosa) });
    }
}

fn server_save(d: &mut Desk) {
    suoi_save();
    for v in &haiku_desk::salvate::VOCI {
        if let Some(t) = (v.prendi)() {
            let ok = crate::kfs::ready() && crate::kfs::write(&alloc::format!("/Library/{}", v.nome), t.as_bytes());
            console::puts(&if ok { alloc::format!("[ok] {}\n", v.salvata) } else { alloc::format!("[avviso] {} non salvato: disco non pronto\n", v.nome) });
        }
    }
    if let Some(t) = d.take_server_change() {
        if !(crate::kfs::ready() && crate::kfs::write(SERVER, t.as_bytes())) {
            console::puts("[avviso] impostazioni del Server non salvate: disco non pronto\n");
        } else {
            crate::nasd::load();
        }
    }
}

/// Ricarica la cache dei disegni dal disco; restituisce il contatore dei disegni generati.
fn cache_load(d: &mut Desk) -> u32 {
    if !crate::kfs::ready() {
        console::puts("[cache] nessun disco: i disegni restano solo in memoria\n");
        return d.cache_gen();
    }
    let t0 = timer::now_us();
    match crate::kfs::read(CACHE) {
        Some(data) => {
            let n = d.cache_load(&data);
            console::puts("[cache] ");
            console::put_dec(n as u32);
            console::puts(" disegni ricaricati dal disco (");
            console::put_dec((data.len() / 1024) as u32);
            console::puts(" KB) in ");
            console::put_dec(((timer::now_us() - t0) / 1000) as u32);
            console::puts(" ms\n");
        }
        None => console::puts("[cache] vuota: primo avvio, i disegni si generano\n"),
    }
    d.cache_gen()
}

/// Salva la cache dei disegni; restituisce il contatore salvato.
fn cache_save(d: &Desk) -> u32 {
    let g = d.cache_gen();
    if !crate::kfs::ready() {
        return g;
    }
    let t0 = timer::now_us();
    let data = d.cache_save();
    let ok = crate::kfs::write(CACHE, &data);
    console::puts(if ok { "[cache] salvati " } else { "[cache] errore di scrittura: " });
    console::put_dec((data.len() / 1024) as u32);
    console::puts(" KB in ");
    console::put_dec(((timer::now_us() - t0) / 1000) as u32);
    console::puts(" ms\n");
    g
}

/// Giro delle app (F12): ognuna si apre, si disegna e si chiude, due volte. Il primo giro
/// misura la prima apertura, il secondo la riapertura con i disegni già in cache.
fn tour(f: &Fb, d: &mut Desk) {
    use haiku_desk::app::AppKind as A;
    const APPS: [(A, &str); 9] = [
        (A::Files, "File"),
        (A::Photos, "Foto"),
        (A::Music, "Musica"),
        (A::Preview, "Anteprima"),
        (A::Terminal, "Terminale"),
        (A::Settings, "Impostazioni"),
        (A::Editor, "Editor"),
        (A::Calculator, "Calcolatrice"),
        (A::About, "Informazioni"),
    ];
    for (pass, what) in [(0, "apertura"), (1, "riapertura")] {
        let mut total = 0u64;
        for (k, name) in APPS {
            let id = d.open(k, None);
            // Si aspetta la fine dell'animazione d'apertura (non misurata), poi si misura il
            // disegno della scrivania con la finestra completa.
            settle(d, 600);
            let t0 = timer::now_us();
            d.invalidate();
            d.frame(f.back_px(), f.w as usize).iter().for_each(|r| f.flush_rect(r.x, r.y, r.w, r.h));
            let ms = (timer::now_us() - t0) / 1000;
            total += ms;
            console::puts("[giro] ");
            console::puts(name);
            console::puts(": ");
            console::puts(what);
            console::puts(" ");
            console::put_dec(ms as u32);
            console::puts(" ms\n");
            if pass == 0 {
                settle(d, 1500); // la finestra resta visibile: c'è tempo per una schermata
            }
            d.close(id);
            settle(d, 600);
        }
        console::puts(if pass == 0 { "[giro] totale apertura " } else { "[giro] totale riapertura " });
        console::put_dec(total as u32);
        console::puts(" ms\n");
    }
    d.invalidate();
}

/// Fa passare `ms` millisecondi veri alle animazioni della scrivania, senza disegnare.
fn settle(d: &mut Desk, ms: u64) {
    let end = timer::now_us() + ms * 1000;
    while timer::now_us() < end {
        d.tick((timer::now_us() / 1000) as u32);
    }
}

/// Traduce un evento della scrivania nell'input delle app a schermo intero (studio, installer).
fn to_input(e: Event, left: &mut bool) -> Option<crate::input::Input> {
    use crate::input::Input;
    use haiku_desk::input::Key;
    use haiku_gui::Key as G;
    match e {
        Event::Key(k, m) => match k {
            Key::F(6) => Some(Input::Studio),
            Key::F(7) => Some(Input::Disks),
            Key::F(5) => Some(Input::Cards),
            Key::F(4) => Some(Input::Key { key: Some(G::B), ch: 0 }),
            Key::F(10) => Some(Input::Key { key: Some(G::Menu), ch: 0 }),
            Key::Up => Some(Input::Key { key: Some(G::Up), ch: 0 }),
            Key::Down => Some(Input::Key { key: Some(G::Down), ch: 0 }),
            Key::Left => Some(Input::Key { key: Some(G::Left), ch: 0 }),
            Key::Right => Some(Input::Key { key: Some(G::Right), ch: 0 }),
            Key::Home => Some(Input::Key { key: Some(G::Home), ch: 0 }),
            Key::End => Some(Input::Key { key: Some(G::End), ch: 0 }),
            Key::PgUp => Some(Input::Key { key: Some(G::PgUp), ch: 0 }),
            Key::PgDn => Some(Input::Key { key: Some(G::PgDn), ch: 0 }),
            Key::Enter => Some(Input::Key { key: None, ch: 0x0D }),
            Key::Esc => Some(Input::Key { key: None, ch: 0x1B }),
            Key::Tab => Some(Input::Key { key: Some(G::Select), ch: 0x09 }),
            Key::Backspace => Some(Input::Key { key: None, ch: 0x08 }),
            Key::Delete => Some(Input::Key { key: None, ch: 0x7F }),
            Key::Char(c) if m.ctrl && c.is_ascii_alphabetic() => Some(Input::Key { key: None, ch: (c.to_ascii_lowercase() as u8) & 0x1F }),
            Key::Char(c) if (c as u32) < 0x80 => Some(Input::Key { key: None, ch: c as u8 }),
            _ => None,
        },
        // La scrivania dà y verso il basso, le app a schermo intero la vogliono verso l'alto (PS/2).
        Event::Motion(dx, dy) => Some(Input::Mouse { dx, dy: -dy, left: *left }),
        Event::Button { left: l, .. } => {
            *left = l;
            Some(Input::Mouse { dx: 0, dy: 0, left: l })
        }
        _ => None,
    }
}

/// Legge gli eventi PS/2 in attesa e li passa a `f` già tradotti; `f` ritorna vero per chiudere.
fn pump(dec: &mut Ps2, left: &mut bool, f: &mut dyn FnMut(crate::input::Input) -> bool) -> bool {
    crate::cpumk::organize();
    for _ in 0..64 {
        let Some((b, mouse)) = crate::input::byte() else { break };
        let mut evs: [Option<Event>; 3] = [None; 3];
        if mouse {
            dec.mouse(b, &mut evs);
        } else {
            evs[0] = dec.key(b);
        }
        for e in evs.into_iter().flatten() {
            if let Some(i) = to_input(e, left) {
                if f(i) {
                    return true;
                }
            }
        }
    }
    false
}

/// Haiku Studio a schermo intero, aperto dal dock o dalle Attività. Lo stato resta tra
/// un'apertura e l'altra; F6 o "Esci" tornano alla scrivania.
fn studio(f: &Fb, dec: &mut Ps2) {
    use crate::studiomode::Studio;
    static mut STUDIO: Option<alloc::boxed::Box<Studio>> = None;
    // SAFETY: kernel a thread singolo, usato solo da qui.
    let slot = unsafe { &mut *core::ptr::addr_of_mut!(STUDIO) };
    let st = slot.get_or_insert_with(|| {
        console::puts("[ok] haiku studio aperto dalla scrivania\n");
        Studio::new(f.w, f.h)
    });
    let mut left = false;
    loop {
        if pump(dec, &mut left, &mut |i| st.input(i)) {
            console::puts("[ok] haiku studio chiuso\n");
            return;
        }
        st.frame(f);
    }
}

/// La password dei dischi cifrati, prima della scrivania: `open` la prova. Vero se si sono aperti, falso se la
/// persona preferisce andare avanti senza. `casa`: serve invece la password di questa persona (`Sblocco::casa`).
pub fn unlock(fo: Option<&Fb>, casa: Option<&str>, open: &mut dyn FnMut(&str) -> bool) -> bool {
    let Some(f) = fo.filter(|_| crate::mem::big_heap()) else { return unlock_serial(casa, open) };
    use haiku_desk::sblocco::{Sblocco, Scelta};
    let mut dec = Ps2::new();
    dec.wheel = init_ps2();
    crate::usbhid::set_wheel(dec.wheel);
    let mut s = Sblocco::new(f.w, f.h, if f.w >= 2560 { 512 } else { 256 });
    s.casa = casa.map(Into::into);
    let paint = |s: &mut Sblocco| {
        s.disegna(f.back_px(), f.w, f.h, f.w as usize);
        f.flush();
    };
    paint(&mut s);
    loop {
        crate::pcie::poll();
        crate::cpumk::organize();
        let (mut said, mut moved) = (None, false);
        while let (None, Some((b, mouse))) = (&said, crate::input::byte()) {
            let mut evs: [Option<Event>; 3] = [None; 3];
            if mouse {
                dec.mouse(b, &mut evs);
            } else {
                evs[0] = dec.key(b);
            }
            for e in evs.into_iter().flatten() {
                moved = true;
                said = said.or(s.evento(e));
            }
        }
        while let (None, Some(e)) = (&said, crate::usbhid::dito()) {
            moved = true;
            said = s.dito(e);
        }
        if moved {
            paint(&mut s);
        }
        match said {
            Some(Scelta::Prova(p)) => {
                if open(&p) {
                    return true;
                }
                s.sbagliata();
                paint(&mut s);
            }
            Some(Scelta::Senza) => return false,
            Some(Scelta::Spegni) => crate::acpi::poweroff(),
            None => core::hint::spin_loop(),
        }
    }
}

/// Senza schermo, o con troppo poca memoria per disegnare: una riga sulla seriale. Una riga vuota va avanti senza.
fn unlock_serial(casa: Option<&str>, open: &mut dyn FnMut(&str) -> bool) -> bool {
    loop {
        match casa {
            Some(n) => console::puts(&alloc::format!("Password di {n}, per recuperare i suoi file (vuota: salta): ")),
            None => console::puts("Password dei dischi (vuota: avvia senza): "),
        }
        let mut l = Vec::new();
        loop {
            match crate::console::serial_read() {
                Some(b'\r' | b'\n') => break,
                Some(8 | 0x7F) => {
                    // Un carattere intero, non un byte.
                    while l.pop().is_some_and(|b: u8| b & 0xC0 == 0x80) {}
                }
                Some(b) if l.len() < 512 => l.push(b),
                _ => core::hint::spin_loop(),
            }
        }
        console::puts("\n");
        match core::str::from_utf8(&l) {
            Ok("") => return false,
            Ok(p) if open(p) => return true,
            _ => {}
        }
    }
}

/// «Installa HaikuOS» a schermo intero: all'avvio dalla chiavetta e con F8.
fn install(f: &Fb, dec: &mut Ps2) {
    let mut app = crate::installmode::Installer::new(f.w, f.h);
    console::puts("[ok] installazione aperta\n");
    let mut left = false;
    loop {
        crate::pcie::poll();
        pump(dec, &mut left, &mut |i| app.input(i));
        if app.frame(f) {
            console::puts("[ok] installazione chiusa\n");
            return;
        }
    }
}
