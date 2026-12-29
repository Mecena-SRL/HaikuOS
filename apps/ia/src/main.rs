//! Il servizio IA: il motore `ia/` in un processo suo, che vede solo i modelli, l'immagine da leggere e la sua memoria.
//! Il kernel lo chiama e lui torna (`abi.rs`); ciò che sta nelle variabili statiche resta. A ogni passo il kernel
//! può farlo entrare anche su altri core (`AIUTA`), che si dividono i conti.
#![no_std]
#![no_main]
extern crate alloc;

use alloc::boxed::Box;
use alloc::vec::Vec;
use core::alloc::{GlobalAlloc, Layout};
use core::arch::asm;
use core::ptr::addr_of_mut;
use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::SeqCst};
use haiku_ia::ascolto::{self, Ascolto, Finestra};
use haiku_ia::ocr::{Immagine, Ocr, Riquadro};
use haiku_ia::{chat::Da, gguf::Gguf, Chat, Model, Team, Tokenizer};
use haiku_memcore::heap::Heap;

#[path = "../abi.rs"]
mod abi;

static mut H: Heap = Heap::new();
static mut CHAT: Option<Chat<'static, 'static>> = None;

// Più core: lo mette in fila un lucchetto.
static LUCCHETTO: AtomicBool = AtomicBool::new(false);
fn solo_io<T>(f: impl FnOnce(&mut Heap) -> T) -> T {
    while LUCCHETTO.swap(true, SeqCst) {
        core::hint::spin_loop();
    }
    // SAFETY: il lucchetto è nostro.
    let t = f(unsafe { &mut *addr_of_mut!(H) });
    LUCCHETTO.store(false, SeqCst);
    t
}
struct A;
unsafe impl GlobalAlloc for A {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        solo_io(|h| h.alloc(l.size(), l.align())).map_or(core::ptr::null_mut(), |a| a as *mut u8)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        solo_io(|h| h.dealloc(p as usize, l.size()))
    }
}
#[global_allocator]
static GLOBAL: A = A;

fn ritorna(esito: u64) -> ! {
    // SAFETY: la trappola verso il kernel, da cui non si torna.
    unsafe { asm!("int 0x80", in("rax") abi::RITORNA, in("rdi") esito, in("rsi") 0, options(noreturn)) }
}

// La squadra. `PROSSIMO` = lavoro << 32 | indice: chi prende un indice con lo scambio sa di quale lavoro è, e
// chi lo dà non cambia `LAVORO` finché non sono tutti `FATTI`.
static PROSSIMO: AtomicU64 = AtomicU64::new(0);
static QUANTI: AtomicUsize = AtomicUsize::new(0);
static FATTI: AtomicUsize = AtomicUsize::new(0);
static LAVORO: AtomicUsize = AtomicUsize::new(0);
/// Ultimo passo concluso.
static FINITO: AtomicU64 = AtomicU64::new(0);

/// Prende un indice del lavoro in corso, se ce n'è, e lo fa.
fn uno() -> bool {
    let w = PROSSIMO.load(SeqCst);
    let i = w as u32 as usize;
    if i >= QUANTI.load(SeqCst) || PROSSIMO.compare_exchange(w, w + 1, SeqCst, SeqCst).is_err() {
        return false;
    }
    // SAFETY: `each` non torna (e la chiusura resta viva) finché questo indice non è contato in `FATTI`.
    let f = unsafe { *(LAVORO.load(SeqCst) as *const &(dyn Fn(usize) + Sync)) };
    f(i);
    FATTI.fetch_add(1, SeqCst);
    true
}

struct Squadra(usize);
impl Team for Squadra {
    fn cores(&self) -> usize {
        self.0
    }
    fn each(&self, n: usize, f: &(dyn Fn(usize) + Sync)) {
        QUANTI.store(0, SeqCst);
        PROSSIMO.store(((PROSSIMO.load(SeqCst) >> 32) + 1) << 32, SeqCst);
        FATTI.store(0, SeqCst);
        LAVORO.store(&f as *const _ as usize, SeqCst);
        QUANTI.store(n, SeqCst);
        while uno() {}
        while FATTI.load(SeqCst) < n {
            core::hint::spin_loop();
        }
        QUANTI.store(0, SeqCst);
    }
}

static mut OCCHI: Option<Ocr<'static>> = None;
static mut RIGHE: Vec<Riquadro> = Vec::new();
static mut ORECCHIE: Option<Ascolto<'static>> = None;
/// Il suono da trascrivere, dove si è arrivati e la finestra in corso.
static mut SUONO: (Vec<f32>, usize, Option<Finestra>) = (Vec::new(), 0, None);

/// La memoria di lavoro, data all'allocatore la prima volta.
fn memoria(r: &abi::Richiesta) {
    static FATTA: AtomicBool = AtomicBool::new(false);
    if !FATTA.swap(true, SeqCst) {
        // SAFETY: la zona che il kernel ha mappato, prima di ogni allocazione.
        solo_io(|h| unsafe { h.init(abi::MEMORIA as usize, r.memoria as usize) })
    }
}

/// I tre file di una zona che comincia a `at`, e dove comincia ciò che li segue.
fn parti(r: &abi::Richiesta, mut at: u64) -> ([&'static [u8]; 3], u64) {
    let parti = r.parti.map(|len| {
        // SAFETY: il kernel l'ha mappata, lunga quanto dice, e resta finché il processo vive.
        let p = unsafe { core::slice::from_raw_parts(at as *const u8, len as usize) };
        at += len.next_multiple_of(4096);
        p
    });
    (parti, at)
}

/// I pezzi della zona dell'OCR: le due reti, i caratteri, l'immagine.
fn zona(r: &abi::Richiesta) -> ([&'static [u8]; 3], Immagine<'static>) {
    let (parti, at) = parti(r, abi::OCR_DATI);
    let (w, h) = (r.larga as usize, r.alta as usize);
    // SAFETY: come sopra; allineata alla pagina.
    (parti, Immagine { px: unsafe { core::slice::from_raw_parts(at as *const u32, w * h) }, larga: w })
}

/// Un passo dell'ascolto: apre la finestra che viene o scrive il prossimo pezzo di testo.
fn ascolta(r: &mut abi::Richiesta) -> Option<u64> {
    // SAFETY: come per `CHAT`.
    let (orecchie, (suono, at, finestra)) = unsafe { ((*addr_of_mut!(ORECCHIE)).as_ref()?, &mut *addr_of_mut!(SUONO)) };
    let squadra = Squadra(1 + r.aiutanti as usize);
    let mut testo = alloc::string::String::new();
    r.len = 0;
    match finestra {
        Some(f) => {
            if !orecchie.passo(f, &mut testo, &squadra)? {
                *finestra = None;
                testo.push('\n');
            }
        }
        None => {
            // ponytail: finestre da 30 s tagliate di netto; si taglia sulle pause se le parole spezzate danno noia.
            let pezzo = &suono[*at..suono.len().min(*at + ascolto::FINESTRA)];
            if pezzo.is_empty() {
                return Some(abi::FINE);
            }
            *at += pezzo.len();
            // Sul silenzio il modello inventa: si salta.
            if pezzo.iter().any(|v| v.abs() > 0.02) {
                *finestra = Some(orecchie.finestra(pezzo, &squadra)?);
            }
        }
    }
    // Un passo scrive un pezzo di parola: sta sempre nel buffer.
    let n = testo.len().min(abi::TESTO);
    r.testo[..n].copy_from_slice(&testo.as_bytes()[..n]);
    r.len = n as u64;
    Some(abi::ALTRO)
}

fn prepara(r: &abi::Richiesta) -> Option<Chat<'static, 'static>> {
    memoria(r);
    // SAFETY: la zona del modello, mappata dal kernel.
    let file: &'static [u8] = unsafe { core::slice::from_raw_parts(abi::MODELLO as *const u8, r.modello as usize) };
    let g: &'static Gguf = Box::leak(Box::new(Gguf::parse(file)?));
    let model: &'static Model = Box::leak(Box::new(Model::new(g)?));
    let tok: &'static Tokenizer = Box::leak(Box::new(Tokenizer::new(g)?));
    let mut chat = Chat::new(model, tok, "Sei l'assistente di HaikuOS. Rispondi nella lingua di chi scrive, in breve. Se non sai una cosa, dillo.", &[]);
    // ponytail: contesto fisso finché la memoria data al servizio è fissa.
    (chat.limite, chat.blocco) = (4096, 4);
    Some(chat)
}

#[no_mangle]
pub extern "C" fn _start(r: &mut abi::Richiesta) -> ! {
    if r.op == abi::AIUTA {
        while FINITO.load(SeqCst) < r.giro {
            if !uno() {
                core::hint::spin_loop();
            }
        }
        ritorna(abi::FINE)
    }
    // SAFETY: gli aiutanti non toccano la conversazione: la usa una chiamata alla volta.
    let chat = unsafe { &mut *addr_of_mut!(CHAT) };
    let esito = match r.op {
        abi::PREPARA => {
            *chat = prepara(r);
            if chat.is_some() { abi::FINE } else { abi::ROTTO }
        }
        abi::CHIEDI => match (chat, core::str::from_utf8(&r.testo[..(r.len as usize).min(abi::TESTO)])) {
            (Some(c), Ok(t)) => if c.inizia(Da::Utente, t).is_ok() { abi::ALTRO } else { abi::LUNGO },
            _ => abi::ROTTO,
        },
        abi::PASSO => match chat {
            Some(c) => {
                let mut n = 0;
                let fine = c.passo(&Squadra(1 + r.aiutanti as usize), &mut |s| {
                    // Un passo scrive un token: sta sempre nel buffer.
                    let fit = s.len().min(abi::TESTO - n);
                    r.testo[n..n + fit].copy_from_slice(&s.as_bytes()[..fit]);
                    n += fit;
                });
                r.len = n as u64;
                if fine.is_some() { abi::FINE } else { abi::ALTRO }
            }
            None => abi::ROTTO,
        },
        abi::OCR => {
            memoria(r);
            let ([trova, leggi, yml], img) = zona(r);
            // SAFETY: come per `CHAT`.
            let (occhi, righe) = unsafe { (&mut *addr_of_mut!(OCCHI), &mut *addr_of_mut!(RIGHE)) };
            if occhi.is_none() {
                *occhi = core::str::from_utf8(yml).ok().and_then(|y| Ocr::new(trova, leggi, y));
            }
            match occhi.as_ref().and_then(|o| o.trova(img, &Squadra(1 + r.aiutanti as usize))) {
                Some(mut v) => {
                    // Si leggono dalla coda.
                    v.reverse();
                    *righe = v;
                    r.len = 0;
                    if righe.is_empty() { abi::FINE } else { abi::ALTRO }
                }
                None => abi::ROTTO,
            }
        }
        abi::OCR_RIGA => {
            // SAFETY: come per `CHAT`.
            let (occhi, righe) = unsafe { (&*addr_of_mut!(OCCHI), &mut *addr_of_mut!(RIGHE)) };
            let testo = occhi.as_ref().zip(righe.pop()).and_then(|(o, q)| o.riga(zona(r).1, q, &Squadra(1 + r.aiutanti as usize)));
            match testo {
                Some(mut t) => {
                    if !t.is_empty() {
                        t.push('\n');
                    }
                    let mut n = t.len().min(abi::TESTO);
                    while !t.is_char_boundary(n) {
                        n -= 1;
                    }
                    r.testo[..n].copy_from_slice(&t.as_bytes()[..n]);
                    r.len = n as u64;
                    if righe.is_empty() { abi::FINE } else { abi::ALTRO }
                }
                None => abi::ROTTO,
            }
        }
        abi::ASCOLTA => {
            memoria(r);
            static PIU: AtomicBool = AtomicBool::new(false);
            if !PIU.swap(true, SeqCst) {
                // SAFETY: la zona in più che il kernel ha mappato, sopra la memoria di lavoro.
                solo_io(|h| unsafe { h.extend(abi::ASCOLTO_MEMORIA as usize, r.extra as usize) })
            }
            let ([codifica, scrivi, vocabolario], at) = parti(r, abi::ASCOLTO_DATI);
            // SAFETY: come per `CHAT`.
            let (orecchie, suono) = unsafe { (&mut *addr_of_mut!(ORECCHIE), &mut *addr_of_mut!(SUONO)) };
            if orecchie.is_none() {
                *orecchie = core::str::from_utf8(vocabolario).ok().and_then(|v| Ascolto::new(codifica, scrivi, v));
            }
            // SAFETY: i campioni che il kernel ha copiato, allineati alla pagina.
            let campioni = unsafe { core::slice::from_raw_parts(at as *const i16, r.larga as usize) };
            let campioni: Vec<f32> = campioni.iter().map(|&v| v as f32 / 32768.0).collect();
            *suono = (ascolto::a_16k(&campioni, r.alta as usize), 0, None);
            r.len = 0;
            if orecchie.is_some() { abi::ALTRO } else { abi::ROTTO }
        }
        abi::ASCOLTA_PASSO => ascolta(r).unwrap_or(abi::ROTTO),
        _ => abi::ROTTO,
    };
    FINITO.store(r.giro, SeqCst);
    ritorna(esito)
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    FINITO.store(u64::MAX, SeqCst);
    ritorna(abi::ROTTO)
}
