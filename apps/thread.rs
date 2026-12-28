//! Più thread per un'app isolata: `insieme(n, f)` divide un calcolo tra i processori che il sistema dà
//! all'app. Si include con `#[path = "../../thread.rs"] mod thread;`. Se i thread non arrivano (quota,
//! manifest, ARM64) fa tutto il thread che chiama: il risultato è lo stesso.
//!
//! Le parti girano su thread diversi: niente dati in comune senza atomici, e chi usa `alloc` include
//! `heap.rs` con la funzione `heap-thread`. Messaggi al sistema (`Paint`, `File`…) solo dal primo thread:
//! passano tutti dalla stessa pagina dati. Servono per calcoli da qualche millisecondo in su: far partire
//! un thread costa circa un millisecondo.
#![allow(dead_code)]
use core::arch::asm;
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicUsize, Ordering::*};

/// Thread in più rispetto al primo (`haiku_mk::userland::MAX_THREADS` - 1).
pub const AIUTI: usize = 3;
/// Pila di ognuno: quella che dà il kernel è di una pagina sola. Più grande con la funzione `pila-grande` dell'app (i codec video).
#[allow(unexpected_cfgs)]
const PILA: usize = if cfg!(feature = "pila-grande") { 128 * 1024 } else { 32 * 1024 };
#[repr(C, align(16))]
struct Pile([[u8; PILA]; AIUTI]);
static mut PILE: Pile = Pile([[0; PILA]; AIUTI]);

struct Lavoro<'a> {
    f: &'a (dyn Fn(usize) + Sync),
    n: usize,
    next: AtomicUsize,
}

impl Lavoro<'_> {
    fn fai(&self) {
        loop {
            let i = self.next.fetch_add(1, Relaxed);
            if i >= self.n {
                return;
            }
            (self.f)(i);
        }
    }
}

static LAVORO: AtomicPtr<Lavoro<'static>> = AtomicPtr::new(core::ptr::null_mut());
/// Porta del lavoro: aperta (bit alto) e quanti aiuti sono dentro. Chi arriva a porta chiusa se ne va.
static PORTA: AtomicUsize = AtomicUsize::new(0);
const APERTA: usize = 1 << (usize::BITS - 1);
static OCCUPATO: AtomicBool = AtomicBool::new(false);

/// `f(0)`, …, `f(n - 1)`, ognuna una volta sola, su tutti i thread che il sistema concede; torna quando
/// sono finite tutte. Chiamata da dentro un'altra: in fila, sullo stesso thread.
pub fn insieme(n: usize, f: &(dyn Fn(usize) + Sync)) {
    if n < 2 || OCCUPATO.swap(true, Acquire) {
        return (0..n).for_each(f);
    }
    let l = Lavoro { f, n, next: AtomicUsize::new(0) };
    LAVORO.store(&l as *const Lavoro as *mut Lavoro<'static>, Release);
    PORTA.store(APERTA, Release);
    for _ in 0..AIUTI.min(n - 1) {
        if avvia(ingresso()).is_none() {
            break;
        }
    }
    l.fai();
    PORTA.fetch_and(!APERTA, AcqRel);
    // Chi è dentro finisce la sua parte: breve attesa sul posto, poi il core è suo.
    let mut giri = 0u32;
    while PORTA.load(Acquire) != 0 {
        giri += 1;
        if giri < 2000 { core::hint::spin_loop() } else { fermo() }
    }
    OCCUPATO.store(false, Release);
}

extern "C" fn aiuto() {
    if PORTA.try_update(AcqRel, Acquire, |p| (p & APERTA != 0).then_some(p + 1)).is_ok() {
        // SAFETY: `insieme` non lascia `l` finché la porta conta qualcuno.
        unsafe { (*LAVORO.load(Acquire)).fai() };
        PORTA.fetch_sub(1, Release);
    }
}

/// Numero di questo thread: 0 il primo, poi 1..=`AIUTI`. Per tenere da parte i dati di ognuno.
pub fn chi() -> usize {
    let p = 0u8;
    let (a, b) = (core::ptr::addr_of!(p) as usize, core::ptr::addr_of!(PILE) as usize);
    a.checked_sub(b).map_or(0, |o| if o < PILA * AIUTI { o / PILA + 1 } else { 0 })
}

/// Fa partire un thread da `entry` (indirizzo nel codice dell'app). Il suo numero, o `None`.
pub fn avvia(entry: u64) -> Option<usize> {
    let r: u64;
    // SAFETY: `SYS_THREAD_START`: il kernel controlla l'indirizzo.
    #[cfg(target_arch = "x86_64")]
    unsafe {
        asm!("int 0x80", inlateout("rax") 2u64 => r, in("rdi") entry, in("rsi") 0, options(nostack))
    };
    #[cfg(target_arch = "aarch64")]
    unsafe {
        asm!("svc #0", inlateout("x0") entry => r, in("x1") 0, in("x8") 2u64, options(nostack))
    };
    (1..=AIUTI as u64).contains(&r).then_some(r as usize)
}

/// Questo thread non ha nulla da fare: il core va a chi lavora.
fn fermo() {
    let (m, mut r) = ([2u8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], [0u8; 16]);
    // SAFETY: `Idle`; il kernel controlla i puntatori.
    #[cfg(target_arch = "x86_64")]
    unsafe {
        asm!("int 0x80", inlateout("rax") 0u64 => _, in("rdi") m.as_ptr(), in("rsi") r.as_mut_ptr(), options(nostack))
    };
    #[cfg(target_arch = "aarch64")]
    unsafe {
        asm!("svc #0", inlateout("x0") m.as_ptr() => _, in("x1") r.as_mut_ptr(), in("x8") 0u64, options(nostack))
    };
}

// Il kernel dà il numero del thread nel primo argomento: da lì la sua pila, poi `aiuto` e fine del thread.
#[cfg(target_arch = "x86_64")]
core::arch::global_asm!(
    ".global thread_in", "thread_in:", "endbr64",
    "imul rdi, rdi, {pila}", "lea rsp, [rip + {pile}]", "add rsp, rdi", "xor ebp, ebp",
    "call {go}", "mov eax, 1", "int 0x80", "ud2",
    pila = const PILA, pile = sym PILE, go = sym aiuto,
);
#[cfg(target_arch = "x86_64")]
fn ingresso() -> u64 {
    extern "C" {
        fn thread_in();
    }
    thread_in as *const () as u64
}
/// ARM64 non ha ancora la chiamata: `avvia` risponde `None`.
#[cfg(target_arch = "aarch64")]
fn ingresso() -> u64 {
    0
}
