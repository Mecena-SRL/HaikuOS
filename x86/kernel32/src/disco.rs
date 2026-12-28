//! I documenti salvati: Kintsugi sui dischi ATA (lo stesso del 64 bit, in `/carta`). Si scrive solo su un pool
//! già nostro o su un disco vuoto; dalla chiavetta live nessun disco viene montato né scritto.
use crate::atadisk::{blank, AtaDisk};
use crate::{carta, serial};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use kintsugi::{part, BlockDevice, DsId, Pool};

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
    let (mut members, mut empty) = (Vec::new(), None);
    for mut d in [false, true].into_iter().filter_map(AtaDisk::probe) {
        if part::has_pool(&mut d) {
            members.push(Some(Box::new(d) as Box<dyn BlockDevice>));
        } else if empty.is_none() && blank(&mut d) {
            empty = Some(Box::new(d) as Box<dyn BlockDevice>);
        }
    }
    let (y, mo, d, h, mi, s) = crate::rtc::datetime();
    let seed = [y as u8, mo as u8, d as u8, h as u8, mi as u8, s as u8];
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
        Err(_) => {
            serial("[errore] disco: file system non apribile\r\n");
            false
        }
    }
}

pub fn files() -> Vec<(String, Vec<u8>)> {
    pool().map_or_else(Vec::new, |(p, fs)| carta::files(p, *fs, carta::CARTA))
}

/// `Ctx::office_store` della scrivania.
pub fn write(name: &str, data: &[u8], replace: bool) -> bool {
    let ok = pool().is_some_and(|(p, fs)| carta::write(p, *fs, carta::CARTA, name, data, replace));
    serial(if ok { "[ok] documento salvato " } else { "[avviso] documento non salvato " });
    serial(name);
    serial("\r\n");
    ok
}
