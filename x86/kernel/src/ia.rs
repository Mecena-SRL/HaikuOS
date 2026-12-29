//! Il servizio IA (docs/ia-locale.md): `apps/ia` in un processo suo, che vede solo il modello e la sua
//! memoria di lavoro. Il programma viaggia nel pacco, il modello è un file grande (`grandi.rs`) letto a
//! pezzi la prima volta che serve; poi ogni passo è una chiamata breve sul core 0, con i core liberi che si dividono i conti.
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr::{addr_of, addr_of_mut};
use core::sync::atomic::Ordering::Relaxed;

use haiku_desk::ia::{Hooks, Passo};
use haiku_sistema::grandi::PEZZO;

use crate::grandi::{self, File};
use crate::processo::Processo;
use crate::{paging, smp, unimem, user};

#[path = "../../../apps/ia/abi.rs"]
mod abi;

const MODELLO: &str = "qwen3.5-0.8b-q4.gguf";
/// Più capace, se c'è ed entra in memoria (l'installer lo copia solo se scelto).
pub const MEDIO: &str = "qwen3.5-2b-q4.gguf";
/// Memoria di lavoro: 4096 token di contesto con un modello piccolo stanno larghi.
const MEMORIA: usize = 384 << 20;
const PAGE: usize = 4096;

/// I file dell'OCR, tra i file grandi (`ia/scarica.sh`).
const OCR: [&str; 3] = ["ocr-trova-v6.onnx", "ocr-leggi-v6.onnx", "ocr-caratteri-v6.yml"];
/// I file dell'ascolto (Whisper base).
const ORECCHIE: [&str; 3] = ["ascolto-codifica-base.onnx", "ascolto-scrivi-base.onnx", "ascolto-vocabolario-base.json"];
/// Il posto per il suono da trascrivere (un quarto d'ora a 44,1 kHz) e la memoria in più per le reti.
const SUONO: usize = 80 << 20;
const MEMORIA_ASCOLTO: usize = 768 << 20;
/// Il posto per l'immagine da leggere: uno schermo 4K ci sta.
const IMMAGINE: usize = 40 << 20;

/// Pagine in prestito, restituite alla fine.
#[derive(Default)]
struct Pagine(Vec<*mut u8>);

impl Drop for Pagine {
    fn drop(&mut self) {
        self.0.iter().for_each(|&p| {
            unimem::unlend(p);
        });
    }
}

impl Pagine {
    /// `n` pagine azzerate, mappate a `va` nel servizio.
    fn mappa(&mut self, va: u64, n: usize, scrive: bool, tabelle: &mut Vec<Box<paging::Table>>) -> Result<(), &'static str> {
        let memoria = "serve più memoria per l'IA";
        self.0.try_reserve_exact(n).map_err(|_| memoria)?;
        for _ in 0..n {
            let pg = unimem::lend().ok_or(memoria)?;
            // SAFETY: una pagina appena prestata, solo nostra.
            unsafe { core::ptr::write_bytes(pg, 0, PAGE) };
            self.0.push(pg);
        }
        let phys: Vec<u64> = self.0.iter().map(|&p| unimem::phys(p as u64)).collect();
        tabelle.extend(paging::big_lent(2, ((va - paging::USER_BASE) >> 30) as usize, &phys, scrive).ok_or(memoria)?);
        Ok(())
    }
    /// Scrive da `at`, che comincia su una pagina.
    fn scrivi(&mut self, at: usize, dati: &[u8]) {
        for (i, c) in dati.chunks(PAGE).enumerate() {
            // SAFETY: fette di una pagina, ognuna in una pagina nostra.
            unsafe { core::ptr::copy_nonoverlapping(c.as_ptr(), self.0[at / PAGE + i], c.len()) };
        }
    }
}

/// Il modello di lingua, letto un pezzo a passo.
struct Modello {
    file: File,
    byte: usize,
    letti: usize,
    pronto: bool,
    pagine: Pagine,
}

/// Le reti dell'OCR o dell'ascolto, e l'immagine (o il suono) in corso.
struct Reti {
    lunghi: [u64; 3],
    /// Dove comincia l'immagine nella zona.
    dati: usize,
    larga: usize,
    alta: usize,
    pagine: Pagine,
}

struct Servizio {
    p: Processo,
    memoria: Pagine,
    modello: Option<Modello>,
    occhi: Option<Reti>,
    orecchie: Option<Reti>,
    /// La memoria in più dell'ascolto.
    extra: Pagine,
    tabelle: Vec<Box<paging::Table>>,
}

/// Cosa resta da fare.
enum Lavoro {
    Domanda(String),
    Risposta,
    Immagine,
    Righe,
    Suono,
    Parole,
}

static mut S: Option<Servizio> = None;
/// Cosa serve agli aiutanti del passo in corso: il processo e la richiesta del primo.
static mut AIUTO: Option<(*const Processo, u64)> = None;
static mut GIRO: u64 = 0;
static mut LAVORO: Option<Lavoro> = None;

/// Un modello di `byte` sta in memoria lasciandone abbastanza al resto?
pub fn ci_sta(byte: u64) -> bool {
    unimem::capacity() as u64 >= (byte + MEMORIA as u64 + (3 << 29)) / PAGE as u64
}

pub const HOOKS: Hooks = Hooks { chiedi, leggi, ascolta, passo, ferma };

fn avvia() -> Result<Servizio, &'static str> {
    let elf = haiku_sistema::grande!("../../../apps/bin/ia-x86_64.elf");
    let p = Processo::carica(2, elf, (0, 0), &[], &[]).ok_or("il motore non si carica")?;
    let mut s = Servizio { p, memoria: Pagine::default(), modello: None, occhi: None, orecchie: None, extra: Pagine::default(), tabelle: Vec::new() };
    s.memoria.mappa(abi::MEMORIA, MEMORIA / PAGE, true, &mut s.tabelle)?;
    Ok(s)
}

fn apri_modello(s: &mut Servizio) -> Result<(), &'static str> {
    if s.modello.is_some() {
        return Ok(());
    }
    let medio = grandi::apri(MEDIO).filter(|f| ci_sta(f.len()));
    let file = medio.or_else(|| grandi::apri(MODELLO)).ok_or("manca il modello dell'IA")?;
    let byte = file.len() as usize;
    let mut pagine = Pagine::default();
    pagine.mappa(abi::MODELLO, byte.div_ceil(PAGE), false, &mut s.tabelle)?;
    s.modello = Some(Modello { file, byte, letti: 0, pronto: false, pagine });
    Ok(())
}

/// Legge i tre file `nomi` (in un colpo) a `va`, con dopo `posto` byte per l'immagine o il suono.
fn apri_reti(nomi: [&str; 3], va: u64, posto: usize, tabelle: &mut Vec<Box<paging::Table>>) -> Result<Reti, &'static str> {
    let manca = "mancano i modelli dell'IA";
    let [a, b, c] = nomi.map(grandi::apri);
    let parti = [a.ok_or(manca)?, b.ok_or(manca)?, c.ok_or(manca)?];
    let lunghi = [0, 1, 2].map(|i| parti[i].len() as usize);
    let dati: usize = lunghi.iter().map(|n| n.next_multiple_of(PAGE)).sum();
    let mut pagine = Pagine::default();
    pagine.mappa(va, (dati + posto) / PAGE, false, tabelle)?;
    // Un pezzo per volta: l'heap del kernel è piccolo.
    let mut buf = alloc::vec![0; PEZZO];
    let mut at = 0;
    for (f, lungo) in parti.iter().zip(lunghi) {
        for n in 0..f.pezzi() {
            let letti = f.leggi(n, &mut buf).ok_or("i modelli dell'IA non si leggono")?;
            pagine.scrivi(at + n * PEZZO, &buf[..letti]);
        }
        at += lungo.next_multiple_of(PAGE);
    }
    Ok(Reti { lunghi: lunghi.map(|n| n as u64), dati, larga: 0, alta: 0, pagine })
}

/// Millisecondi per chiamata: l'OCR su un processore emulato è lento; il tetto ferma solo un servizio impazzito.
const TETTO: u32 = 600_000;

/// L'aiutante `k`: entra nel servizio su questo core con lo stack numero `k`.
fn aiutante(k: usize) -> usize {
    // SAFETY: scritto dal core 0 prima di dare il lavoro, fermo finché gli aiutanti non tornano.
    let Some((p, primo)) = (unsafe { (*addr_of!(AIUTO)).map(|(p, primo)| (&*p, primo)) }) else { return 0 };
    let at = primo - k as u64 * abi::PILA;
    user::run_aiutante(k, p, at - 8, at, TETTO);
    0
}

/// Una chiamata al servizio: scrive la richiesta in cima allo stack, lo fa girare, rilegge.
fn chiama(s: &Servizio, op: u64, testo: &str, out: &mut String) -> u64 {
    let _t = crate::misure::qui(crate::misure::IA);
    let size = core::mem::size_of::<abi::Richiesta>() as u64;
    let at = (s.p.rsp + 8 - size) & !15;
    // SAFETY: come in `chiedi`.
    let giro = unsafe {
        GIRO += 1;
        GIRO
    };
    let scrivi = |at: u64, op: u64, aiutanti: u64| {
        let r = s.p.bytes(at, size)?.as_ptr() as *mut abi::Richiesta;
        let n = testo.len().min(abi::TESTO);
        // SAFETY: lo stack del processo, fermo; `size` byte controllati.
        unsafe {
            (*r).op = op;
            (*r).modello = s.modello.as_ref().map_or(0, |m| m.byte as u64);
            let reti = if matches!(op, abi::ASCOLTA | abi::ASCOLTA_PASSO) { &s.orecchie } else { &s.occhi };
            (*r).parti = reti.as_ref().map_or([0; 3], |o| o.lunghi);
            (*r).larga = reti.as_ref().map_or(0, |o| o.larga as u64);
            (*r).alta = reti.as_ref().map_or(0, |o| o.alta as u64);
            (*r).extra = MEMORIA_ASCOLTO as u64;
            (*r).memoria = MEMORIA as u64;
            (*r).len = n as u64;
            (*r).giro = giro;
            (*r).aiutanti = aiutanti;
            (&mut (*r).testo)[..n].copy_from_slice(&testo.as_bytes()[..n]);
        }
        Some(r)
    };
    // Solo i passi fanno conti lunghi.
    let mut mask = 0;
    if matches!(op, abi::PASSO | abi::OCR | abi::OCR_RIGA | abi::ASCOLTA_PASSO) && (1..=abi::AIUTANTI as u64).all(|k| scrivi(at - k * abi::PILA, abi::AIUTA, 0).is_some()) {
        // SAFETY: nessun aiutante è in giro.
        unsafe { *addr_of_mut!(AIUTO) = Some((&s.p, at)) };
        mask = smp::avvia(abi::AIUTANTI, aiutante);
    }
    let Some(r) = scrivi(at, op, mask.count_ones() as u64) else { return abi::ROTTO };
    let esito = user::run_driver(&s.p, at - 8, at, TETTO);
    if esito.is_none() {
        user::BASTA.store(true, Relaxed);
    }
    smp::attendi(mask);
    if user::BASTA.swap(false, Relaxed) {
        return abi::ROTTO;
    }
    let Some(esito) = esito else { return abi::ROTTO };
    if matches!(op, abi::PASSO | abi::OCR_RIGA | abi::ASCOLTA_PASSO) {
        // SAFETY: come sopra, il processo è di nuovo fermo.
        let (testo, len) = unsafe { (&(*r).testo, (*r).len as usize) };
        out.push_str(&String::from_utf8_lossy(&testo[..len.min(abi::TESTO)]));
    }
    esito
}

/// Il servizio è in memoria.
pub fn accesa() -> bool {
    // SAFETY: come in `chiedi`.
    unsafe { (*core::ptr::addr_of!(S)).is_some() }
}

/// Il servizio, avviato se serve, con quello che `prepara` gli apre; poi `lavoro`.
fn comincia(prepara: impl FnOnce(&mut Servizio) -> Result<(), &'static str>, lavoro: Lavoro) -> Result<(), &'static str> {
    // SAFETY: come il driver isolato, tutto sul core 0 e mai rientrante.
    unsafe {
        let slot = &mut *addr_of_mut!(S);
        if slot.is_none() {
            *slot = Some(avvia()?);
        }
        if let Some(s) = slot {
            // Un servizio a metà (memoria finita) si butta: le tabelle non sono più buone.
            prepara(s).inspect_err(|_| *slot = None)?;
        }
        *addr_of_mut!(LAVORO) = Some(lavoro);
    }
    Ok(())
}

fn chiedi(domanda: &str) -> Result<(), &'static str> {
    comincia(apri_modello, Lavoro::Domanda(domanda.into()))
}

fn leggi(px: &[u32], larga: usize) -> Result<(), &'static str> {
    let alta = px.len().checked_div(larga).unwrap_or(0);
    if alta == 0 || px.len() != larga * alta || px.len() > IMMAGINE / 4 {
        return Err("immagine troppo grande");
    }
    // SAFETY: gli stessi punti, visti come byte.
    let byte = unsafe { core::slice::from_raw_parts(px.as_ptr().cast::<u8>(), px.len() * 4) };
    let copia = |s: &mut Servizio| {
        if s.occhi.is_none() {
            s.occhi = Some(apri_reti(OCR, abi::OCR_DATI, IMMAGINE, &mut s.tabelle)?);
        }
        if let Some(o) = &mut s.occhi {
            o.pagine.scrivi(o.dati, byte);
            (o.larga, o.alta) = (larga, alta);
        }
        Ok(())
    };
    comincia(copia, Lavoro::Immagine)
}

fn ascolta(campioni: &[i16], hz: u32) -> Result<(), &'static str> {
    if campioni.len() > SUONO / 2 {
        return Err("registrazione troppo lunga");
    }
    // SAFETY: gli stessi campioni, visti come byte.
    let byte = unsafe { core::slice::from_raw_parts(campioni.as_ptr().cast::<u8>(), campioni.len() * 2) };
    let copia = |s: &mut Servizio| {
        if s.orecchie.is_none() {
            s.extra.mappa(abi::ASCOLTO_MEMORIA, MEMORIA_ASCOLTO / PAGE, true, &mut s.tabelle)?;
            s.orecchie = Some(apri_reti(ORECCHIE, abi::ASCOLTO_DATI, SUONO, &mut s.tabelle)?);
        }
        if let Some(o) = &mut s.orecchie {
            o.pagine.scrivi(o.dati, byte);
            (o.larga, o.alta) = (campioni.len(), hz as usize);
        }
        Ok(())
    };
    comincia(copia, Lavoro::Suono)
}

fn ferma() {
    // SAFETY: come in `chiedi`. La risposta a metà la butta il servizio alla domanda dopo.
    unsafe { *addr_of_mut!(LAVORO) = None };
}

fn passo(out: &mut String) -> Passo {
    // SAFETY: come in `chiedi`.
    let (slot, lavoro) = unsafe { (&mut *addr_of_mut!(S), &mut *addr_of_mut!(LAVORO)) };
    let Some(s) = slot else { return Passo::Finito };
    let errore = |slot: &mut Option<Servizio>, e| {
        *slot = None;
        Passo::Errore(e)
    };
    let fermo = "l'IA si è fermata";
    let Some(da_fare) = lavoro.take() else { return Passo::Finito };
    if matches!(da_fare, Lavoro::Domanda(_) | Lavoro::Risposta) {
        let Some(m) = &mut s.modello else { return Passo::Finito };
        if m.letti < m.byte {
            let mut buf = alloc::vec![0; PEZZO];
            let Some(n) = m.file.leggi(m.letti / PEZZO, &mut buf) else { return errore(slot, "il modello non si legge") };
            m.pagine.scrivi(m.letti, &buf[..n]);
            m.letti += n;
            *lavoro = Some(da_fare);
            return Passo::Carica((m.letti as u64 * 100) / m.byte as u64);
        }
        if !m.pronto {
            m.pronto = true;
            if chiama(s, abi::PREPARA, "", out) != abi::FINE {
                return errore(slot, "il modello non è leggibile");
            }
            *lavoro = Some(da_fare);
            return Passo::Scrive;
        }
    }
    let (op, testo, poi) = match &da_fare {
        Lavoro::Domanda(d) => (abi::CHIEDI, d.as_str(), Lavoro::Risposta),
        Lavoro::Risposta => (abi::PASSO, "", Lavoro::Risposta),
        Lavoro::Immagine => (abi::OCR, "", Lavoro::Righe),
        Lavoro::Righe => (abi::OCR_RIGA, "", Lavoro::Righe),
        Lavoro::Suono => (abi::ASCOLTA, "", Lavoro::Parole),
        Lavoro::Parole => (abi::ASCOLTA_PASSO, "", Lavoro::Parole),
    };
    match chiama(s, op, testo, out) {
        abi::ALTRO => {
            *lavoro = Some(poi);
            Passo::Scrive
        }
        abi::FINE => Passo::Finito,
        abi::LUNGO => Passo::Errore("domanda troppo lunga"),
        _ => errore(slot, fermo),
    }
}
