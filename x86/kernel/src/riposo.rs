//! Il riposo (docs/power.md). Ogni risveglio del core di avvio interroga tutto il sistema, perciò a computer fermo ci
//! si sveglia di meno: si dorme l'1% del tempo passato dall'ultima cosa successa (`haiku_cpu::riposo`). Con un suono
//! aperto o un'app al lavoro si resta a 1 ms. Fermi da mezzo secondo, tutti i core dormono a fondo, se sanno farlo.
use core::arch::asm;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::{Relaxed, SeqCst}};

use haiku_cpu::riposo as r;

use crate::{apic, cpumk, misure, nic, smp, snd, timer, usersnd};

/// Da quando tutto è fermo (µs).
static DA: AtomicU64 = AtomicU64::new(0);
/// L'ultimo tocco, e fin quando la scrivania guarda più spesso se c'è da ridisegnare.
static TOCCO: AtomicU64 = AtomicU64::new(0);
static SCATTO: AtomicU64 = AtomicU64::new(0);
/// Pacchetti già visti, e quando è finito l'ultimo sonno.
static VISTI: AtomicU32 = AtomicU32::new(0);
static SVEGLIO: AtomicU64 = AtomicU64::new(0);
/// Cosa dire a `mwait` per dormire a fondo (0: qui c'è solo `hlt`), e se è il momento.
static FONDO: AtomicU32 = AtomicU32::new(0);
static ADESSO: AtomicBool = AtomicBool::new(false);
/// Il core di avvio dorme, e c'è del nuovo per lui.
static DORME: AtomicBool = AtomicBool::new(false);
static NOVITA: AtomicBool = AtomicBool::new(false);
/// Da quanti ms di sonno conviene quello profondo: a uscirne ci vogliono fino a 0,3 ms.
const LUNGO: u32 = 4;

/// All'avvio. «Grafica di base» nel menu di GRUB lo lascia leggero, per i computer che lì sotto si bloccano.
pub fn init() -> bool {
    if !crate::drivers::plain() {
        FONDO.store(r::fondo(&mut cpumk::cpuid).unwrap_or(0), Relaxed);
    }
    FONDO.load(Relaxed) != 0
}

/// Qualcuno ha toccato il computer: si riparte da zero. Dopo una pausa quello che cambia si vede appena c'è, senza
/// aspettare il turno. Torna i µs di adesso.
pub fn sveglia() -> u64 {
    let t = timer::now_us();
    DA.store(t, Relaxed);
    if t.saturating_sub(TOCCO.swap(t, Relaxed)) > 50_000 {
        SCATTO.store(t + 24_000, Relaxed);
    }
    t
}

/// È successo qualcosa: la quiete si dimezza, così un fatto solo non tiene sveglio nessuno.
pub fn qualcosa() {
    let t = timer::now_us();
    DA.store(t - r::dopo(t.saturating_sub(DA.load(Relaxed))), Relaxed);
}

/// Da un altro core: c'è del nuovo per il ciclo principale, che se dorme si sveglia ora.
pub fn chiama() {
    NOVITA.store(true, SeqCst);
    if DORME.load(SeqCst) {
        smp::wake_one(0);
    }
}

fn quiete() -> u64 {
    timer::now_us().saturating_sub(DA.load(Relaxed))
}

/// Ogni quanti µs la scrivania guarda se c'è da ridisegnare.
pub fn passo() -> u64 {
    if timer::now_us() < SCATTO.load(Relaxed) {
        return 4_000;
    }
    r::passo(if cpumk::al_lavoro() { 0 } else { quiete() })
}

/// Niente da fare, dal ciclo della scrivania: il core di avvio dorme quanto la quiete permette. Interrupt accesi.
pub fn dormi() {
    if !apic::acceso() {
        return core::hint::spin_loop();
    }
    let n = nic::ricevuti();
    let t = timer::now_us();
    if VISTI.swap(n, Relaxed) != n {
        // Un pacchetto: chi lo aspettava, in questo giro, può essere venuto prima di lui.
        return qualcosa();
    }
    // Anche un giro lungo è una cosa successa: sul disco, in un'app del sistema, dall'IA.
    if t.saturating_sub(SVEGLIO.load(Relaxed)) > 2_000 {
        qualcosa();
    }
    if snd::al_lavoro() || !usersnd::quiet() {
        DA.store(t, Relaxed);
    }
    // Una scheda di rete che non sa svegliare nessuno la si va a guardare più spesso.
    let ms = if cpumk::al_lavoro() { 1 } else { r::sonno(quiete()).min(if nic::da_sole() { 8 } else { 2 }) };
    let a_fondo = ms >= LUNGO && FONDO.load(Relaxed) != 0;
    if ADESSO.swap(a_fondo, Relaxed) != a_fondo && a_fondo {
        smp::wake(); // chi dorme già si rimette giù a fondo
    }
    // SAFETY: `ferma` li riaccende; niente cade fra gli ultimi controlli e il sonno.
    unsafe { asm!("cli", options(nomem, nostack)) };
    DORME.store(true, SeqCst);
    if NOVITA.swap(false, SeqCst) || nic::da_leggere() {
        DORME.store(false, SeqCst);
        // SAFETY: come sopra; c'è già da fare.
        return unsafe { asm!("sti", options(nomem, nostack)) };
    }
    if ms > 1 {
        apic::fra(ms);
    }
    ferma();
    DORME.store(false, SeqCst);
    if ms > 1 {
        apic::fra(1);
    }
    let ora = timer::now_us();
    SVEGLIO.store(ora, Relaxed);
    // Il timer non ha svegliato in tempo: qui il sonno profondo non è da usare.
    if a_fondo && ora - t > 40_000 && FONDO.swap(0, Relaxed) != 0 {
        crate::kprintln!("[avviso] sonno profondo spento: il timer si ferma");
    }
}

/// Ferma questo core fino al prossimo interrupt. Si chiama a interrupt spenti e torna con gli interrupt accesi: quello
/// arrivato nel frattempo sveglia subito, perché `sti` vale dopo l'istruzione che lo segue.
pub fn ferma() {
    let f = if ADESSO.load(Relaxed) { FONDO.load(Relaxed) } else { 0 };
    let _t = misure::riposo(f != 0);
    // `monitor` vuole un indirizzo: qui non scrive nessuno, nemmeno accanto, e a svegliare sono gli interrupt.
    #[repr(align(64))]
    struct Riga([u8; 64]);
    static NESSUNO: Riga = Riga([0; 64]);
    // SAFETY: `f` non è zero solo se la CPU ha `mwait` e quello stato (`r::fondo`).
    unsafe {
        if f == 0 {
            asm!("sti", "hlt", options(nomem, nostack));
        } else {
            asm!("monitor", "mov eax, {f:e}", "sti", "mwait", f = in(reg) f, inout("rax") NESSUNO.0.as_ptr() => _, in("ecx") 0, in("edx") 0, options(nostack));
        }
    }
}
