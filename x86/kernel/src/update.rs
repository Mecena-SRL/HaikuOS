//! Aggiornamenti atomici (docs/aggiornamenti.md): servizi per `haiku_desk::updates`.
//! Manifest firmato da GitHub Releases, `slot.tar` verificato (SHA-256) prima di toccare il
//! disco, scrittura dello slot libero, prova unica al prossimo avvio (`grubenv`), conferma
//! dopo un avvio sano. Ogni passo va nel diario `/Library/Logs/Aggiornamenti.log`.
use alloc::format;
use alloc::string::String;
use haiku_desk::updates::{self, Hooks};
use haiku_disks::sector::Dev;
use haiku_disks::slots;
use haiku_updfetch::{fetch, manifest, release_key, signed_manifest, Manifest, IMAGE_MAX};
use alloc::boxed::Box;
use alloc::vec::Vec;
use web::http::{Client, Connector, HttpError, Request, Stream, With};
use web::net::Context;
use web::url::Url;

/// Batteria minima senza alimentatore.
const BATT_MIN: u8 = 40;

pub static HOOKS: Hooks = Hooks { slots: info, check, install, rollback, reboot: || crate::acpi::reboot() };

/// Disco di sistema: il primo con gli slot e uno stato d'avvio. Il primo disco IDE (quello di
/// avvio) Kintsugi non lo registra fuori dalla chiavetta: lo si guarda qui, in sola lettura finché
/// non serve scrivere.
fn disk() -> Option<Dev> {
    static mut IDE0: Option<Option<Dev>> = None;
    let ide0 = || {
        // SAFETY: kernel a thread singolo.
        unsafe { &mut *core::ptr::addr_of_mut!(IDE0) }
            .get_or_insert_with(|| crate::atadisk::AtaDisk::probe(false).map(|d| haiku_disks::sector::share(Box::new(d))))
            .clone()
    };
    let has = |d: &Dev| slots::read(d).is_some();
    // Mai un disco collegato da fuori, che potrebbe fingersi quello di sistema; tranne quello da cui si è partiti.
    crate::kfs::disks().iter().filter(|e| !e.external || e.system).map(|e| e.dev.clone()).find(has).or_else(|| ide0().filter(has))
}

/// Slot avviato ora (`haiku_boot`, scritto da GRUB) e quello libero.
fn now(d: &Dev) -> Option<(u8, u8)> {
    let e = slots::read(d)?;
    let s = e.boot.unwrap_or(e.slot);
    Some((s, slots::other(s)))
}

/// Slot avviato: disco e partizione con i file di questa build (per il volume sigillato).
pub fn slot() -> Option<(Dev, haiku_disks::gpt::Part)> {
    let d = disk()?;
    let (s, _) = now(&d)?;
    // `haiku_boot` può mentire se GRUB non ha potuto scriverlo: conta la build.
    (slots::build(&d, s)? == updates::build()).then_some(())?;
    let p = slots::parts(&d)?[if s == b'b' { 2 } else { 1 }].clone();
    Some((d, p))
}

/// Kintsugi può scrivere i record Zstd: nessuna copia del sistema a cui si può tornare è troppo vecchia.
/// Senza slot (chiavetta live, immagine di prova) c'è un sistema solo.
pub fn zstd_ok() -> bool {
    disk().is_none_or(|d| slots::all_read(&d, 1))
}

/// Kintsugi può tenere i salvataggi nel registro: un sistema che non lo conosce li perderebbe.
pub fn registro_ok() -> bool {
    disk().is_none_or(|d| slots::all_read(&d, 2))
}

/// Il pool si può cifrare: un sistema che non lo sa fare non lo aprirebbe più.
pub fn velo_ok() -> bool {
    disk().is_none_or(|d| slots::all_read(&d, 3))
}

/// Diario: una riga con data e ora, anche sulla seriale.
pub fn log(msg: &str) {
    let (y, mo, d, h, mi, _) = crate::rtc::datetime();
    let line = format!("{y}-{mo:02}-{d:02} {h:02}:{mi:02} {msg}\n");
    crate::console::puts(&format!("[aggiornamenti] {msg}\n"));
    const F: &str = "/Library/Logs/Aggiornamenti.log";
    let mut all = crate::kfs::read(F).unwrap_or_default();
    all.extend_from_slice(line.as_bytes());
    let keep = all.len().saturating_sub(32 * 1024);
    crate::kfs::write(F, &all[keep..]);
}

fn info() -> Option<(u8, Option<u32>)> {
    let d = disk()?;
    let (s, o) = now(&d)?;
    Some((s, slots::build(&d, o)))
}

pub fn key() -> Result<[u8; 32], String> {
    if cfg!(any(feature = "net-test", feature = "update-test")) {
        return Ok(haiku_updfetch::test_key());
    }
    release_key().ok_or_else(|| String::from("questo sistema non ha la chiave degli aggiornamenti"))
}

/// Base del canale: in prova (`HAIKU_UPDATE_BASE` a compilazione) un server locale.
fn base(anteprima: bool) -> &'static str {
    option_env!("HAIKU_UPDATE_BASE").unwrap_or_else(|| updates::base(anteprima))
}

fn check(anteprima: bool) -> Result<u32, String> {
    crate::nic::uplink().ok_or("nessuna rete")?;
    let m = manifest(&mut crate::netio::client(), &format!("{}/manifest.txt", base(anteprima)), &key()?).map_err(|e| format!("{e:?}"))?;
    Ok(found(&m))
}

fn found(m: &Manifest) -> u32 {
    log(&format!("controllo: pubblicata la build {} (in uso {})", m.build, updates::build()));
    m.build
}

fn power_ok() -> bool {
    let b = crate::battery::status();
    b.is_empty() || crate::battery::ac() == Some(true) || b.iter().all(|b| b.percent >= BATT_MIN)
}

fn install(anteprima: bool) -> Result<u32, String> {
    let r = try_install(anteprima);
    match &r {
        Ok(b) => log(&format!("build {b} scritta e verificata: si prova al prossimo avvio")),
        Err(e) => log(&format!("installazione non riuscita: {e}")),
    }
    r
}

/// Schermo della scrivania (vive quanto il kernel: `desk::run` non ritorna).
static mut FB: *const crate::fb::Fb = core::ptr::null();
/// Byte ricevuti e le righe in fondo allo schermo coperte dalla barra (da rimettere a posto).
static mut GOT: usize = 0;
static mut UNDER: Vec<u32> = Vec::new();
const BAR: i32 = 4;

pub fn set_fb(f: &crate::fb::Fb) {
    // SAFETY: lo schermo dura per sempre; kernel a thread singolo.
    unsafe { FB = f };
}

/// Durante lo scaricamento la scrivania è ferma: una barra in fondo allo schermo si muove a ogni
/// 64 KB ricevuti (grigi neutri, giusti in ogni ordine dei canali). `done` rimette i pixel di prima.
fn bar(done: bool) {
    // SAFETY: vedi `set_fb`.
    let (Some(f), got, under) = (unsafe { FB.as_ref() }, unsafe { GOT }, unsafe { &mut *core::ptr::addr_of_mut!(UNDER) }) else { return };
    let (w, h) = (f.w as usize, f.h as usize);
    let rows = &mut f.back_px()[(h - BAR as usize) * w..];
    if done {
        if under.len() == rows.len() {
            rows.copy_from_slice(under);
        }
        under.clear();
    } else {
        if under.is_empty() {
            under.extend_from_slice(rows);
        }
        let x0 = (got / 65536 * 24) % w;
        for (i, p) in rows.iter_mut().enumerate() {
            *p = if (i % w + w - x0) % w < w / 5 { 0x0020_2020 } else { 0x0080_8080 };
        }
    }
    f.flush_rect(0, f.h - BAR, f.w, BAR);
}

/// Connettore del kernel che conta i byte ricevuti per la barra.
struct Counted<C>(C);
struct Count(Box<dyn Stream>);

impl Stream for Count {
    fn ready(&mut self) -> Result<bool, HttpError> {
        self.0.ready()
    }
    fn send(&mut self, data: &[u8]) -> Result<usize, HttpError> {
        self.0.send(data)
    }
    fn recv(&mut self, buf: &mut [u8]) -> Result<Option<usize>, HttpError> {
        let r = self.0.recv(buf)?;
        // SAFETY: kernel a thread singolo.
        let before = unsafe { GOT };
        let now = before + r.unwrap_or(0);
        unsafe { GOT = now };
        if before / 65536 != now / 65536 {
            bar(false);
        }
        Ok(r)
    }
    fn quiet(&mut self) -> bool {
        self.0.quiet()
    }
    fn alpn(&self) -> Option<&[u8]> {
        self.0.alpn()
    }
}

impl<C: Connector> Connector for Counted<C> {
    fn connect(&mut self, host: &str, port: u16, tls: bool) -> Result<Box<dyn Stream>, HttpError> {
        Ok(Box::new(Count(self.0.connect(host, port, tls)?)))
    }
}

fn try_install(anteprima: bool) -> Result<u32, String> {
    unsafe { GOT = 0 };
    let r = try_install_(anteprima);
    bar(true);
    r
}

fn try_install_(anteprima: bool) -> Result<u32, String> {
    let d = disk().ok_or("disco senza slot")?;
    let (_, free) = now(&d).ok_or("stato d'avvio illeggibile")?;
    crate::nic::uplink().ok_or("nessuna rete")?;
    if !power_ok() {
        return Err(format!("collega l'alimentatore o carica la batteria oltre il {BATT_MIN} %"));
    }
    let b = base(anteprima);
    let mut client = Client::new(Counted(crate::netio::connector()));
    let (m, tar) = fetch(&mut client, &format!("{b}/manifest.txt"), &format!("{b}/slot.tar"), &key()?, updates::build())
        .map_err(|e| format!("{e:?}"))?;
    debug_assert!(tar.len() <= IMAGE_MAX);
    let files = haiku_disks::install::untar(&tar);
    if !files.iter().any(|(n, _)| *n == "boot/kernel.bin") {
        return Err(String::from("archivio senza kernel"));
    }
    // Il microcodice non sta nell'archivio (mkrelease.sh): passa com'è dallo slot avviato, con la sua firma.
    let kept: Vec<(&str, Vec<u8>)> = ["boot/ucode.tar", "boot/ucode.tar.sig"]
        .into_iter()
        .filter(|n| !files.iter().any(|f| f.0 == *n))
        .filter_map(|n| Some((n, slots::file(&d, slots::other(free), n)?)))
        .collect();
    let files: Vec<(&str, &[u8])> = files.into_iter().chain(kept.iter().map(|(n, b)| (*n, &b[..]))).collect();
    let id = crate::timer::now_us() as u32;
    slots::stage(&d, free, &files, m.build, id)?;
    slots::arm(&d, free).map_err(|_| String::from("stato d'avvio non scritto"))?;
    Ok(m.build)
}

fn rollback() -> bool {
    let ok = disk().and_then(|d| {
        let (_, o) = now(&d)?;
        slots::build(&d, o)?;
        slots::arm(&d, o).ok()
    });
    log(if ok.is_some() { "ritorno alla versione precedente al prossimo avvio" } else { "ritorno non possibile: l'altra copia è vuota" });
    ok.is_some()
}

/// La scrivania c'è: la protezione DMA, se accesa, ha funzionato. Vero se l'ha spenta GRUB, dopo due avvii che
/// non ci sono arrivati.
pub fn started() -> bool {
    // Dalla chiavetta live non si scrive sui dischi del computer.
    let off = !crate::mem::live() && disk().is_some_and(|d| slots::started(&d, crate::iommu::wanted()));
    if off {
        crate::console::puts("[avviso] protezione DMA spenta: due avvii di fila non sono arrivati alla scrivania\n");
    }
    off
}

/// Avvio sano (scrivania in piedi da un minuto): lo slot avviato diventa quello buono.
/// Se l'ultima prova non è partita, dà la build rimasta indietro (per l'avviso).
pub fn confirm() -> Option<u32> {
    let _t = crate::misure::qui(crate::misure::AGGIORNA);
    let d = disk()?;
    match slots::confirm(&d).ok()? {
        slots::Confirm::Promoted => log(&format!("build {} confermata dopo un avvio sano", updates::build())),
        slots::Confirm::RolledBack(t) => {
            let b = slots::build(&d, t).unwrap_or(0);
            log(&format!("la build {b} non è partita: si è tornati alla build {}", updates::build()));
            return Some(b);
        }
        slots::Confirm::Same => {}
    }
    None
}

/// Controllo automatico, che non ferma la scrivania: `start` lo comincia (solo su disco con gli slot), e un giro dopo l'altro si
/// sa se è uscita una build più nuova.
pub fn auto(start: Option<bool>) -> Option<u32> {
    let _t = crate::misure::qui(crate::misure::AGGIORNA);
    static mut C: Option<Client<crate::netio::KConnector>> = None;
    // SAFETY: kernel a thread singolo.
    let c = unsafe { &mut *core::ptr::addr_of_mut!(C) };
    if let Some(anteprima) = start.filter(|_| info().is_some()) {
        let url = Url::parse(&format!("{}/manifest.txt", base(anteprima))).ok()?;
        let with = With { cookies: None, cache: None, context: Context::SameSite, route: 0 };
        c.insert(Client::new(crate::netio::connector().svelto())).start(Request::get(url), 0, with);
    }
    let (_, r) = c.as_mut()?.poll().pop()?;
    *c = None;
    let r = r.ok().filter(|r| r.status == 200)?;
    let b = found(&signed_manifest(&r.body, &key().ok()?).ok()?);
    (b > updates::build()).then_some(b)
}
