//! Volume sigillato del sistema (docs/kintsugi.md): all'avvio si controlla la firma; se manca, è di un'altra
//! build o non torna, si rifà dai file dello slot avviato, a pezzi e a sistema fermo.
use alloc::format;
use haiku_disks::pool::Seal;
use haiku_disks::system::{self, Job, NAME, STEP};
use alloc::string::String;
use alloc::vec::Vec;
use kintsugi::{DsId, Error, FileType, Pool};

/// Dopo un avvio sano, come la conferma dello slot.
const AFTER_US: u64 = 75_000_000;
const IDLE_US: u64 = 3_000_000;

enum State {
    /// Da controllare quando il sistema è in piedi.
    Wait,
    Copy(haiku_disks::sector::Dev, Job),
    Done,
}

static mut STATE: State = State::Wait;
/// Build firmata del volume, se la firma è buona.
static mut BUILD: Option<u32> = None;
/// Ciò che la scrivania mostra ora in `/System`.
static mut SHOWN: Option<Option<u32>> = None;

/// Vero (e la build si ricorda) se la firma vale per la chiave di chi pubblica HaikuOS.
fn signed(sum: &[u8; 32], sig: &[u8]) -> bool {
    let b = crate::update::key().ok().and_then(|k| haiku_updfetch::verify_system(sum, sig, &k));
    // SAFETY: kernel a thread singolo.
    unsafe { BUILD = b };
    b.is_some()
}

/// Com'è un volume sigillato, per Dischi.
pub fn seal(p: &Pool, ds: DsId) -> Seal {
    // SAFETY: kernel a thread singolo.
    match unsafe { BUILD } {
        Some(b) if p.seal_checked(ds) => Seal::Good(b),
        _ => Seal::Bad,
    }
}

/// I file del volume firmato per `/System` in File, a ogni cambiamento; vuoto se la firma non è buona.
pub fn files() -> Option<Vec<(String, u64, u32)>> {
    // SAFETY: kernel a thread singolo, usato solo dal ciclo della scrivania.
    let shown = unsafe { &mut *core::ptr::addr_of_mut!(SHOWN) };
    // SAFETY: come sopra.
    let build = unsafe { BUILD };
    if *shown == Some(build) {
        return None;
    }
    *shown = Some(build);
    let mut out = Vec::new();
    if let Some(p) = crate::kfs::pool() {
        if let Some(fs) = p.find(NAME).filter(|&f| build.is_some() && p.seal_checked(f)) {
            list(p, fs, "", &mut out);
        }
    }
    kprintln!(&format!("[ok] /System in File: {} file firmati", out.len()));
    Some(out)
}

fn list(p: &mut Pool, fs: DsId, dir: &str, out: &mut Vec<(String, u64, u32)>) {
    for e in p.readdir(fs, if dir.is_empty() { "/" } else { dir }).unwrap_or_default() {
        let path = format!("{dir}/{}", e.name);
        match e.ftype {
            FileType::Dir => list(p, fs, &path, out),
            FileType::File => {
                if let Ok(s) = p.stat(fs, e.ino) {
                    // Minuti dal 1/1/2026, come la scrivania.
                    out.push((path, s.size, ((s.mtime - 1_767_225_600).max(0) / 60) as u32));
                }
            }
            _ => {}
        }
    }
}

/// All'avvio: il volume si apre solo se la firma è buona e contiene ciò che è stato firmato.
pub fn check() {
    let Some(p) = crate::kfs::pool() else { return };
    let Some(fs) = p.find(NAME) else { return };
    if !p.info(fs).is_ok_and(|i| i.sealed) {
        // Sigillo tolto a mano, o un volume qualunque con questo nome: non è il sistema.
        kprintln!("[avviso] Kintsugi: il volume System non è sigillato: non lo uso");
        return;
    }
    let t0 = crate::timer::now_us();
    match p.check_seal(fs, &signed) {
        // SAFETY: kernel a thread singolo.
        Ok(_) => kprintln!(&format!("[ok] Kintsugi: sistema sigillato, build {}, firma valida ({} us)", unsafe { BUILD }.unwrap_or(0), crate::timer::now_us() - t0)),
        Err(e) => {
            kprintln!(&format!("[errore] Kintsugi: il sigillo del sistema non torna ({:?}): il volume resta chiuso", e));
            crate::kfs::alert("Il sistema firmato è stato modificato", "La copia sul disco non corrisponde alla firma: resta chiusa e si rifà da sola".into());
        }
    }
}

/// Un passo della copia, dal ciclo della scrivania.
pub fn step(now_us: u64, idle_us: u64) {
    // SAFETY: kernel a thread singolo, usato solo da qui.
    let s = unsafe { &mut *core::ptr::addr_of_mut!(STATE) };
    if matches!(s, State::Done) || now_us < AFTER_US || idle_us < IDLE_US {
        return;
    }
    let Some(p) = crate::kfs::pool() else { return };
    let r = match s {
        State::Wait => begin(p).map(|j| match j {
            Some((d, j)) => State::Copy(d, j),
            None => State::Done,
        }),
        State::Copy(d, j) => match j.step(p, d) {
            Ok(false) => return,
            Ok(true) => {
                let State::Copy(_, j) = core::mem::replace(s, State::Done) else { return };
                // SAFETY: kernel a thread singolo.
                let before = unsafe { BUILD };
                j.finish(p, &|sum, sig| signed(sum, sig) && unsafe { BUILD } == Some(haiku_desk::updates::build())).map(|_| {
                    kprintln!(&format!("[ok] Kintsugi: sistema sigillato con la build {}", haiku_desk::updates::build()));
                    State::Done
                }).inspect_err(|_| unsafe { BUILD = before })
            }
            Err(e) => Err(e),
        },
        State::Done => return,
    };
    *s = r.unwrap_or_else(|e| {
        let _ = system::clean(p);
        kprintln!(&format!("[errore] Kintsugi: sistema non sigillato ({:?})", e));
        if e == Error::BadSeal {
            crate::kfs::alert("I file di avvio non sono quelli firmati", "Reinstalla HaikuOS o torna alla versione precedente da Impostazioni › Sistema".into());
        }
        State::Done
    });
}

/// Serve una copia nuova? Se sì la comincia.
fn begin(p: &mut Pool) -> Result<Option<(haiku_disks::sector::Dev, Job)>, Error> {
    system::clean(p)?;
    if let Some(fs) = p.find(NAME) {
        // SAFETY: kernel a thread singolo.
        let good = p.seal_checked(fs) && unsafe { BUILD } == Some(haiku_desk::updates::build());
        if good || !p.info(fs).is_ok_and(|i| i.sealed) {
            return Ok(None);
        }
    }
    if crate::update::key().is_err() {
        return Ok(None);
    }
    let Some((d, part)) = crate::update::slot() else { return Ok(None) };
    // Ci devono stare due copie: quella vecchia va via solo quando la nuova è pronta.
    if p.space().0 < part.bytes() + 64 * STEP as u64 {
        kprintln!("[avviso] Kintsugi: poco spazio per la copia sigillata del sistema");
        return Ok(None);
    }
    let (copies, parity) = crate::kfs::root_protection();
    Ok(Job::start(p, &d, &part, copies, parity)?.map(|j| (d, j)))
}
