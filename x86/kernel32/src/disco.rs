//! I documenti salvati: Kintsugi sui dischi ATA (lo stesso del 64 bit, in `/carta`). Si scrive solo su un pool
//! già nostro o su un disco vuoto; dalla chiavetta live nessun disco viene montato né scritto.
use crate::atadisk::{classify, AtaDisk, BlkDisk, Role};
use core::cell::RefCell;
use alloc::rc::Rc;
use crate::{carta, serial};
use alloc::boxed::Box;
use alloc::format;
use haiku_desk::app::{Home, HomeOp};
use alloc::string::String;
use alloc::vec::Vec;
use kintsugi::{part, BlockDevice, DsId, Pool};

/// I dischi: IDE del canale primario e SATA in modalità AHCI. Si cercano una volta sola.
pub fn disks() -> Vec<(String, part::Shared)> {
    static mut FOUND: Option<Vec<(String, part::Shared)>> = None;
    // SAFETY: un solo filo.
    unsafe { &mut *core::ptr::addr_of_mut!(FOUND) }
        .get_or_insert_with(|| {
            let shared = |d: Box<dyn BlockDevice>| Rc::new(RefCell::new(d));
            let mut v: Vec<_> = [("ide0", false), ("ide1", true)].into_iter().filter_map(|(n, slave)| Some((String::from(n), shared(Box::new(AtaDisk::probe(slave)?))))).collect();
            crate::ahci::probe();
            for (i, d) in crate::blkdev::take().into_iter().filter_map(BlkDisk::new).enumerate() {
                v.push((format!("sata{i}"), shared(Box::new(d))));
            }
            v
        })
        .clone()
}

static mut POOL: Option<(Pool, DsId)> = None;

fn pool() -> Option<&'static mut (Pool, DsId)> {
    // SAFETY: un solo filo, nessuna interruzione usa questo stato.
    unsafe { (*core::ptr::addr_of_mut!(POOL)).as_mut() }
}

/// Monta il pool dei dischi, o lo crea sul primo disco vuoto. Vero se i documenti si possono salvare.
pub fn init(live: bool) -> bool {
    if live {
        serial("[ok] chiavetta live: nessun disco montato né scritto\r\n");
        return false;
    }
    // Dischi interi o partizioni Kintsugi (disco installato), come il 64 bit.
    let mut roles = Vec::new();
    for (i, (name, d)) in disks().into_iter().enumerate() {
        classify(i, &name, &d, &mut roles);
    }
    let (mut members, mut empty) = (Vec::new(), None);
    for (_, _, role) in roles {
        match role {
            Role::Member(d) => members.push(Some(d)),
            Role::Blank(d) if empty.is_none() => empty = Some(d),
            _ => {}
        }
    }
    let seed = crate::rng::bytes32();
    let (opened, fresh) = match empty {
        _ if !members.is_empty() => (Pool::mount(members, &seed), false),
        Some(d) => (Pool::format(alloc::vec![d], &seed), true),
        None => {
            serial("[avviso] nessun disco per i documenti\r\n");
            return false;
        }
    };
    let ready = opened.and_then(|mut p| {
        let fs = p.find("root").ok_or(kintsugi::Error::NotFound)?;
        // Come il 64 bit finché non sa che cosa legge l'altra copia del sistema.
        p.set_log(false)?;
        // La RAM è poca: solo i nodi degli alberi.
        p.set_cache(0, 256 << 10);
        p.mkdir_all(fs, carta::CARTA)?;
        p.sync()?;
        Ok((p, fs))
    });
    match ready {
        Ok(v) => {
            serial(if fresh { "[ok] disco: file system creato\r\n" } else { "[ok] disco: file system montato\r\n" });
            // SAFETY: come sopra.
            unsafe { *core::ptr::addr_of_mut!(POOL) = Some(v) };
            true
        }
        Err(kintsugi::Error::Locked) => {
            serial("[avviso] disco: è cifrato, si apre solo dal sistema a 64 bit\r\n");
            false
        }
        Err(_) => {
            serial("[errore] disco: file system non apribile\r\n");
            false
        }
    }
}

/// La casa di chi è entrato; prima dell'accesso (o senza utenti) i documenti stanno in `/carta`.
static mut CASA: Option<String> = None;

fn radice() -> String {
    // SAFETY: un solo filo.
    unsafe { (*core::ptr::addr_of!(CASA)).as_ref() }.map_or_else(|| carta::CARTA.into(), |h| format!("{h}/Documents"))
}

pub fn files() -> Vec<(String, Vec<u8>)> {
    let root = radice();
    pool().map_or_else(Vec::new, |(p, fs)| carta::files(p, *fs, &root))
}

/// `Ctx::office_store` della scrivania.
pub fn write(name: &str, data: &[u8], replace: bool) -> bool {
    let root = radice();
    let ok = pool().is_some_and(|(p, fs)| carta::write(p, *fs, &root, name, data, replace));
    serial(if ok { "[ok] documento salvato " } else { "[avviso] documento non salvato " });
    serial(name);
    serial("\r\n");
    ok
}

/// Utenti del sistema (solo hash delle password), come il 64 bit.
const UTENTI: &str = "/Library/Accounts";

pub fn utenti() -> Option<String> {
    let (p, fs) = pool()?;
    String::from_utf8(p.read_file(*fs, UTENTI).ok()?).ok()
}

pub fn salva_utenti(t: &str) {
    let ok = pool().is_some_and(|(p, fs)| p.mkdir_all(*fs, "/Library").and_then(|_| p.write_file(*fs, UTENTI, t.as_bytes())).and_then(|_| p.save()).is_ok());
    serial(if ok { "[ok] utenti salvati\r\n" } else { "[avviso] utenti non salvati\r\n" });
}

/// `Desk::home`: la casa cifrata di chi entra (`/Users/<nome>`), come il 64 bit.
pub fn home(name: &str, op: HomeOp) -> Home {
    let Some((p, fs)) = pool() else { return Home::Opened };
    let dir = format!("/Users/{name}");
    match carta::casa(p, *fs, &dir, op) {
        Ok(k) => {
            serial("[ok] casa aperta\r\n");
            // SAFETY: un solo filo. La casa di prima si richiude.
            if let Some(old) = unsafe { (*core::ptr::addr_of_mut!(CASA)).replace(dir.clone()) }.filter(|o| *o != dir) {
                let _ = p.lock(*fs, &old);
            }
            k.map_or(Home::Opened, Home::Recovery)
        }
        Err(_) => {
            serial("[avviso] casa non aperta\r\n");
            Home::Refused
        }
    }
}
