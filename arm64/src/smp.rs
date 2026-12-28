//! Core secondari (SMP) con PSCI CPU_ON (`hvc` su QEMU virt a EL1, `smc` se partiti da EL2). Ogni
//! core entra a EL1 (o ci scende da EL2) con MMU spenta, prende stack e vettori, accende la MMU con
//! i registri del core di avvio, poi si conta ed esegue il lavoro della sua casella in `POOL`
//! (haiku_sched::cores); dorme con `wfe`, si sveglia con `sev`.
use core::arch::{asm, global_asm};
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// Core logici al massimo, quello di avvio compreso: quanti ne stanno in una maschera di core.
pub const CPUS: usize = haiku_sched::cores::MASK_BITS;
const MAX_AP: usize = CPUS - 1;
/// Il brano che suona si decodifica qui (`snd::cook`).
const STACK: usize = 64 * 1024;
const CPU_ON: u64 = 0xC400_0003;

/// MAIR, TCR, TTBR0, SCTLR del core di avvio. Letti dai core secondari a MMU spenta.
#[no_mangle]
static mut AP_REGS: [u64; 4] = [0; 4];
#[repr(align(16))]
struct Stacks([[u8; STACK]; MAX_AP]);
#[no_mangle]
static mut AP_STACKS: Stacks = Stacks([[0; STACK]; MAX_AP]);
/// Core secondari arrivati al loro ciclo, per indice.
static UP: [AtomicBool; MAX_AP] = [const { AtomicBool::new(false) }; MAX_AP];
/// Una casella di lavoro per core (indice logico: 0 = core di avvio).
pub static POOL: haiku_sched::cores::Cores<{ MAX_AP + 1 }> = haiku_sched::cores::Cores::new();

global_asm!(
    ".text",
    ".global ap_entry",
    "ap_entry:",
    // x0 = indice del core secondario (0..), contesto di CPU_ON. Niente stack prima della MMU.
    // Il firmware (TF-A) accende i core a EL2 se c'è: si scende a EL1 come il core di avvio.
    "bl el2_to_el1",
    "add x1, x0, #1",
    "msr tpidr_el1, x1", // numero logico (`core_id`)
    "adrp x1, AP_STACKS",
    "add x1, x1, :lo12:AP_STACKS",
    "mov x3, #{stack}",
    "add x2, x0, #1",
    "madd x1, x2, x3, x1",
    "mov sp, x1",
    "mov x4, #(3 << 20)",
    "msr cpacr_el1, x4",
    "adrp x4, vectors",
    "add x4, x4, :lo12:vectors",
    "msr vbar_el1, x4",
    "adrp x5, AP_REGS",
    "add x5, x5, :lo12:AP_REGS",
    "ldp x6, x7, [x5]",
    "ldp x8, x9, [x5, #16]",
    "msr mair_el1, x6",
    "msr tcr_el1, x7",
    "msr ttbr0_el1, x8",
    "dsb ish",
    "tlbi vmalle1",
    "dsb ish",
    "ic iallu",
    "dsb sy",
    "isb",
    "msr sctlr_el1, x9",
    "isb",
    "bl ap_main",
    "1: wfe",
    "b 1b",
    stack = const STACK,
);

extern "C" {
    fn ap_entry();
}

#[no_mangle]
extern "C" fn ap_main(id: u64) -> ! {
    let me = id as usize + 1;
    // Timer di questo core verso il GIC: interrompe le app in EL0 (il kernel resta con IRQ mascherati).
    crate::gic::cpu_init(crate::timer::irq());
    crate::mmu::cfi_init(crate::cfi_key());
    UP[id as usize].store(true, Ordering::SeqCst);
    loop {
        if !POOL.poll(me) {
            // SAFETY: `wfe` non perde un `sev` arrivato dopo il controllo (registro di evento).
            unsafe { asm!("wfe", options(nomem, nostack)) };
        }
    }
}

/// Il monolite rivuole il core: lo legge il thread di app al suo prossimo tick (`user::run_until_asked`).
pub static PREEMPT: [AtomicBool; MAX_AP + 1] = [const { AtomicBool::new(false) }; MAX_AP + 1];

/// Chiede di fermare il thread di app sul core `c` al prossimo tick.
pub fn preempt(c: usize) {
    if let Some(f) = PREEMPT.get(c) {
        f.store(true, Ordering::SeqCst);
    }
}

/// Divide `job` su `len` elementi tra i core di `mask`. Vedi x86/kernel/src/smp.rs `run`.
pub fn run(mask: haiku_sched::cores::Mask, job: haiku_sched::cores::Job, len: usize) -> usize {
    let n = mask.count_ones() as usize;
    if n == 0 {
        return job(len);
    }
    let (part, mut at, mut k) = (len / n, 0, 0);
    for c in haiku_sched::cores::each(mask) {
        k += 1;
        let l = if k == n { len - at } else { part };
        while !POOL.submit(c, job, at << 32 | l) {}
        at += l;
    }
    // SAFETY: barriera, poi evento a tutti i core.
    unsafe { asm!("dsb ish", "sev", options(nostack)) };
    // Il core di avvio esegue da sé la sua parte (con 1 core il dominio pesante è il core 0).
    POOL.poll(0);
    haiku_sched::cores::each(mask).fold(0usize, |acc, c| loop {
        if let Some(v) = POOL.take(c) {
            break acc.wrapping_add(v);
        }
        core::hint::spin_loop();
    })
}

/// Core accesi oltre a quello di avvio: numeri senza buchi.
static ONLINE: AtomicU32 = AtomicU32::new(0);

/// Il core `c` lavora.
#[cfg(feature = "desk")]
pub fn online(c: usize) -> bool {
    c <= ONLINE.load(Ordering::SeqCst) as usize
}

/// Sveglia il core `c`, se dorme (`wfe`: li sveglia tutti, e chi non ha lavoro ci torna).
#[cfg(feature = "desk")]
pub fn wake_one(_: u32) {
    // SAFETY: barriera, poi evento a tutti i core.
    unsafe { asm!("dsb ish", "sev", options(nostack)) };
}

/// Ogni quanto `nap` si sveglia da sé su un core (µs; 0: solo con `wake_one`).
#[cfg(feature = "desk")]
static PACE: [AtomicU32; CPUS] = [const { AtomicU32::new(0) }; CPUS];

/// Il timer di questo core, `n` volte al millesimo; 0 lo spegne.
#[cfg(feature = "desk")]
pub fn slice_timer(n: u32) {
    PACE[crate::core_id() as usize].store(if n > 0 { 1000 / n } else { 0 }, Ordering::Relaxed);
    if n == 0 {
        crate::timer::stop();
    }
}

/// Un core secondario dorme fino a `wake_one`, o al suo timer. A interrupt spenti: `wfi` si sveglia lo
/// stesso, e riarmare il timer basta a farlo tacere.
#[cfg(feature = "desk")]
pub fn nap() {
    let us = PACE[crate::core_id() as usize].load(Ordering::Relaxed);
    // SAFETY: solo attese; `wfe` non perde un `sev` arrivato prima (registro di evento).
    unsafe {
        if us > 0 {
            crate::timer::arm_next(us as u64);
            asm!("wfi", options(nomem, nostack));
        } else {
            asm!("wfe", options(nomem, nostack));
        }
    }
}

/// PSCI con `smc` (kernel partito da EL2: risponde il firmware); altrimenti `hvc` (QEMU virt a EL1).
pub static PSCI_SMC: AtomicBool = AtomicBool::new(false);

fn psci(f: u64, a: u64, b: u64, c: u64) -> i64 {
    let r: i64;
    // SAFETY: chiamata PSCI al firmware o all'hypervisor.
    unsafe {
        if PSCI_SMC.load(Ordering::Relaxed) {
            asm!("smc #0", inout("x0") f as i64 => r, in("x1") a, in("x2") b, in("x3") c, options(nostack));
        } else {
            asm!("hvc #0", inout("x0") f as i64 => r, in("x1") a, in("x2") b, in("x3") c, options(nostack));
        }
    }
    r
}

/// Accende i core secondari. Restituisce i core attivi, compreso quello di avvio. Dopo `mmu::enable`.
pub fn start() -> u32 {
    // SAFETY: registri di sistema del core di avvio; AP_REGS pulito dalla cache per chi legge a MMU spenta.
    unsafe {
        let r = &mut *core::ptr::addr_of_mut!(AP_REGS);
        asm!("mrs {}, mair_el1", out(reg) r[0]);
        asm!("mrs {}, tcr_el1", out(reg) r[1]);
        asm!("mrs {}, ttbr0_el1", out(reg) r[2]);
        asm!("mrs {}, sctlr_el1", out(reg) r[3]);
        asm!("dc civac, {}", "dsb sy", in(reg) r.as_ptr());
    }
    // MPIDR degli altri core dal device tree; senza, i primi otto di un cluster solo.
    let (me, mut ids) = (crate::gic::affinity(), alloc::vec::Vec::new());
    ids.extend(crate::cpumk::dt_cpus().iter().map(|d| d.reg));
    if ids.is_empty() {
        ids.extend(0..8);
    }
    let mut asked = 0;
    for id in ids.into_iter().filter(|&id| id != me) {
        // Una CPU che non parte (assente, spenta dal firmware) si salta: i numeri restano senza buchi.
        if asked < MAX_AP && psci(CPU_ON, id, ap_entry as usize as u64, asked as u64) == 0 {
            asked += 1;
        }
    }
    // Finché ne arrivano, in qualunque ordine; ci si ferma dopo 3 s senza nessuno di nuovo.
    let up = || UP[..asked].iter().filter(|u| u.load(Ordering::SeqCst)).count();
    let (mut n, mut t0, limit) = (0, crate::timer::count(), 3 * crate::timer::freq());
    while n < asked && crate::timer::count() - t0 < limit {
        let now = up();
        if now != n {
            (n, t0) = (now, crate::timer::count());
        }
        core::hint::spin_loop();
    }
    // I numeri devono essere senza buchi: si usano i core prima del primo assente.
    ONLINE.store(UP[..asked].iter().take_while(|u| u.load(Ordering::SeqCst)).count() as u32, Ordering::SeqCst);
    1 + ONLINE.load(Ordering::SeqCst)
}
