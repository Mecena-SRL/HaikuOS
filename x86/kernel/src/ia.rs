//! Il servizio IA (docs/ia-locale.md): `apps/ia` in un processo suo, che vede solo il modello e la sua
//! memoria di lavoro. Il programma viaggia nel pacco, il modello è un file grande (`grandi.rs`) letto a
//! pezzi la prima volta che serve; poi ogni passo è una chiamata breve sul core 0.
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr::addr_of_mut;

use haiku_desk::ia::{Hooks, Passo};
use haiku_sistema::grandi::PEZZO;

use crate::grandi::{self, File};
use crate::processo::Processo;
use crate::{paging, unimem, user};

#[path = "../../../apps/ia/abi.rs"]
mod abi;

const MODELLO: &str = "qwen3.5-0.8b-q4.gguf";
/// Memoria di lavoro: 4096 token di contesto con un modello piccolo stanno larghi.
const MEMORIA: usize = 384 << 20;
const PAGE: usize = 4096;

struct Servizio {
    p: Processo,
    /// Pagine in prestito: modello poi memoria di lavoro.
    pagine: Vec<*mut u8>,
    modello: usize,
    letti: usize,
    file: File,
    pronto: bool,
    _tabelle: Vec<Box<paging::Table>>,
}

impl Drop for Servizio {
    fn drop(&mut self) {
        self.pagine.iter().for_each(|&p| {
            unimem::unlend(p);
        });
    }
}

static mut S: Option<Servizio> = None;
static mut DOMANDA: Option<String> = None;

pub const HOOKS: Hooks = Hooks { chiedi, passo, ferma };

fn avvia() -> Result<Servizio, &'static str> {
    let file = grandi::apri(MODELLO).ok_or("manca il modello dell'IA")?;
    let elf = haiku_sistema::grande!("../../../apps/bin/ia-x86_64.elf");
    let p = Processo::carica(2, elf, (0, 0), &[], &[]).ok_or("il motore non si carica")?;
    let modello = file.len() as usize;
    let mut s = Servizio { p, pagine: Vec::new(), modello, letti: 0, file, pronto: false, _tabelle: Vec::new() };
    let del_modello = s.modello.div_ceil(PAGE);
    let tutte = del_modello + MEMORIA / PAGE;
    let memoria = "serve più memoria per l'IA";
    s.pagine.try_reserve_exact(tutte).map_err(|_| memoria)?;
    for _ in 0..tutte {
        let pg = unimem::lend().ok_or(memoria)?;
        // SAFETY: una pagina appena prestata, solo nostra.
        unsafe { core::ptr::write_bytes(pg, 0, PAGE) };
        s.pagine.push(pg);
    }
    let phys: Vec<u64> = s.pagine.iter().map(|&p| unimem::phys(p as u64)).collect();
    let gb = |va: u64| ((va - paging::USER_BASE) >> 30) as usize;
    s._tabelle = paging::big_lent(2, gb(abi::MODELLO), &phys[..del_modello], false).ok_or(memoria)?;
    s._tabelle.extend(paging::big_lent(2, gb(abi::MEMORIA), &phys[del_modello..], true).ok_or(memoria)?);
    Ok(s)
}

/// Una chiamata al servizio: scrive la richiesta in cima allo stack, lo fa girare, rilegge.
fn chiama(s: &Servizio, op: u64, testo: &str, out: &mut String) -> u64 {
    let _t = crate::misure::qui(crate::misure::IA);
    let size = core::mem::size_of::<abi::Richiesta>() as u64;
    let at = (s.p.rsp + 8 - size) & !15;
    let Some(dst) = s.p.bytes(at, size) else { return abi::ROTTO };
    let r = dst.as_ptr() as *mut abi::Richiesta;
    let n = testo.len().min(abi::TESTO);
    // SAFETY: lo stack del processo, fermo; `size` byte controllati.
    unsafe {
        (*r).op = op;
        (*r).modello = s.modello as u64;
        (*r).memoria = MEMORIA as u64;
        (*r).len = n as u64;
        (&mut (*r).testo)[..n].copy_from_slice(&testo.as_bytes()[..n]);
    }
    // Aprire il modello o leggere una domanda lunga può durare: il tetto ferma solo un servizio impazzito.
    let Some(esito) = user::run_driver(s.p.cr3, s.p.entry, at - 8, at, 60_000) else { return abi::ROTTO };
    if op == abi::PASSO {
        // SAFETY: come sopra, il processo è di nuovo fermo.
        let (testo, len) = unsafe { (&(*r).testo, (*r).len as usize) };
        out.push_str(&String::from_utf8_lossy(&testo[..len.min(abi::TESTO)]));
    }
    esito
}

/// Il modello è in memoria.
pub fn accesa() -> bool {
    // SAFETY: come in `chiedi`.
    unsafe { (*core::ptr::addr_of!(S)).is_some() }
}

fn chiedi(domanda: &str) -> Result<(), &'static str> {
    // SAFETY: come il driver isolato, tutto sul core 0 e mai rientrante.
    unsafe {
        let s = &mut *addr_of_mut!(S);
        if s.is_none() {
            *s = Some(avvia()?);
        }
        *addr_of_mut!(DOMANDA) = Some(domanda.into());
    }
    Ok(())
}

fn ferma() {
    // SAFETY: come in `chiedi`. La risposta a metà la butta il servizio alla domanda dopo.
    unsafe { *addr_of_mut!(DOMANDA) = None };
}

fn passo(out: &mut String) -> Passo {
    // SAFETY: come in `chiedi`.
    let (slot, domanda) = unsafe { (&mut *addr_of_mut!(S), &mut *addr_of_mut!(DOMANDA)) };
    let Some(s) = slot else { return Passo::Finito };
    let errore = |slot: &mut Option<Servizio>, e| {
        *slot = None;
        Passo::Errore(e)
    };
    if s.letti < s.modello {
        let mut buf = alloc::vec![0; PEZZO];
        let Some(n) = s.file.leggi(s.letti / PEZZO, &mut buf) else { return errore(slot, "il modello non si legge") };
        buf.truncate(n);
        for (i, c) in buf.chunks(PAGE).enumerate() {
            // SAFETY: `PEZZO` è un multiplo di pagina: ogni fetta comincia su una pagina nostra.
            unsafe { core::ptr::copy_nonoverlapping(c.as_ptr(), s.pagine[s.letti / PAGE + i], c.len()) };
        }
        s.letti += buf.len();
        return Passo::Carica((s.letti as u64 * 100) / s.modello as u64);
    }
    if !s.pronto {
        if chiama(s, abi::PREPARA, "", out) != abi::FINE {
            return errore(slot, "il modello non è leggibile");
        }
        s.pronto = true;
        return Passo::Scrive;
    }
    if let Some(d) = domanda.take() {
        return match chiama(s, abi::CHIEDI, &d, out) {
            abi::ALTRO => Passo::Scrive,
            abi::LUNGO => Passo::Errore("domanda troppo lunga"),
            _ => errore(slot, "l'IA si è fermata"),
        };
    }
    match chiama(s, abi::PASSO, "", out) {
        abi::ALTRO => Passo::Scrive,
        abi::FINE => Passo::Finito,
        _ => errore(slot, "l'IA si è fermata"),
    }
}
