//! Aggiornamenti atomici (docs/aggiornamenti.md): servizi per `haiku_desk::updates`.
//! Manifest firmato da GitHub Releases, `slot.tar` verificato (SHA-256) prima di toccare il
//! disco, scrittura dello slot libero, prova unica al prossimo avvio (`grubenv`), conferma
//! dopo un avvio sano. Ogni passo va nel diario `/Library/Logs/Aggiornamenti.log`.
use alloc::format;
use alloc::string::String;
use haiku_desk::updates::{self, Hooks};
use haiku_disks::sector::Dev;
use haiku_disks::slots;
use haiku_updfetch::{fetch, manifest, release_key, IMAGE_MAX};

/// Batteria minima senza alimentatore.
const BATT_MIN: u8 = 40;

pub static HOOKS: Hooks = Hooks { slots: info, check, install, rollback, reboot: || crate::acpi::reboot() };

/// Disco di sistema: il primo con gli slot e uno stato d'avvio.
fn disk() -> Option<Dev> {
    crate::kfs::disks().iter().map(|e| e.dev.clone()).find(|d| slots::read(d).is_some())
}

/// Slot avviato ora (`haiku_boot`, scritto da GRUB) e quello libero.
fn now(d: &Dev) -> Option<(u8, u8)> {
    let e = slots::read(d)?;
    let s = e.boot.unwrap_or(e.slot);
    Some((s, slots::other(s)))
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

fn key() -> Result<[u8; 32], String> {
    if cfg!(feature = "net-test") {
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
    log(&format!("controllo: pubblicata la build {} (in uso {})", m.build, updates::build()));
    Ok(m.build)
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

fn try_install(anteprima: bool) -> Result<u32, String> {
    let d = disk().ok_or("disco senza slot")?;
    let (_, free) = now(&d).ok_or("stato d'avvio illeggibile")?;
    crate::nic::uplink().ok_or("nessuna rete")?;
    if !power_ok() {
        return Err(format!("collega l'alimentatore o carica la batteria oltre il {BATT_MIN} %"));
    }
    let b = base(anteprima);
    let (m, tar) = fetch(&mut crate::netio::client(), &format!("{b}/manifest.txt"), &format!("{b}/slot.tar"), &key()?, updates::build())
        .map_err(|e| format!("{e:?}"))?;
    debug_assert!(tar.len() <= IMAGE_MAX);
    let files = haiku_disks::install::untar(&tar);
    if !files.iter().any(|(n, _)| *n == "boot/kernel.bin") {
        return Err(String::from("archivio senza kernel"));
    }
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

/// Avvio sano (scrivania in piedi da un minuto): lo slot avviato diventa quello buono.
pub fn confirm() {
    let Some(d) = disk() else { return };
    if let Ok(true) = slots::confirm(&d) {
        log(&format!("build {} confermata dopo un avvio sano", updates::build()));
    }
}

/// Controllo automatico: build più nuova pubblicata, solo su disco con gli slot.
pub fn auto(anteprima: bool) -> Option<u32> {
    info()?;
    check(anteprima).ok().filter(|b| *b > updates::build())
}
