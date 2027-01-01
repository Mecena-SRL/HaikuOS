//! Core secondari (SMP): INIT-SIPI-SIPI a tutti, trampolino a 0x6000, poi modo a 64 bit con le
//! stesse tabelle di pagina del core di avvio. Ogni core dorme con `hlt` e si sveglia con un IPI
//! (`wake`) per eseguire il lavoro della sua casella in `POOL` (haiku_sched::cores).
use core::arch::{asm, global_asm};
use core::sync::atomic::{AtomicU32, Ordering};

use haiku_sched::cores::{self, Cores, Job, Mask};

use crate::misure;

const BASE: usize = 0x6000; // vettore SIPI 0x06; pagina libera (mem.rs: tabelle 0x1000..0x5000)
const MAX_AP: usize = crate::idt::CPUS - 1;
const STACK: usize = 32 * 1024;

#[no_mangle]
static mut AP_CR0: u32 = 0;
#[no_mangle]
static mut AP_CR3: u32 = 0;
#[no_mangle]
static mut AP_CR4: u32 = 0;
#[no_mangle]
static mut AP_EFER: u32 = 0;
#[no_mangle]
static AP_TICKET: AtomicU32 = AtomicU32::new(0);
/// Core secondari arrivati al loro ciclo.
static READY: AtomicU32 = AtomicU32::new(0);
/// Core secondari in uso, numerati da 1 senza buchi: lo decide `sipi` quando chiude la porta.
static ONLINE: AtomicU32 = AtomicU32::new(0);
/// Una casella di lavoro per core (indice logico: 0 = core di avvio). Il lavoro resta sul conto di chi lo dà.
pub static POOL: Pool = Pool(Cores::new());
pub struct Pool(Cores<{ MAX_AP + 1 }>);

impl core::ops::Deref for Pool {
    type Target = Cores<{ MAX_AP + 1 }>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Pool {
    pub fn submit(&self, c: usize, job: Job, arg: usize) -> bool {
        misure::presta(c);
        self.0.submit(c, job, arg)
    }
    pub fn poll(&self, c: usize) -> bool {
        self.0.working(c) && {
            let _t = misure::preso();
            self.0.poll(c)
        }
    }
}
const WAKE_VEC: usize = 48;
/// Timer di prelazione dei core secondari (acceso solo mentre gira un thread di app).
pub const PREEMPT_VEC: usize = 49;
/// Richiesta di prelazione per core: il prossimo tick del timer ferma il thread di app in corso.
pub static PREEMPT: [core::sync::atomic::AtomicBool; MAX_AP + 1] = [const { core::sync::atomic::AtomicBool::new(false) }; MAX_AP + 1];
static mut APIC: u64 = 0;
#[repr(align(16))]
struct Stacks([[u8; STACK]; MAX_AP]);
#[no_mangle]
static mut AP_STACKS: Stacks = Stacks([[0; STACK]; MAX_AP]);

global_asm!(
    ".att_syntax",
    // Trampolino a 16 bit: copiato a 0x6000, eseguito in modo reale. Solo dati letti dopo il PG.
    ".section .rodata.ap_tramp, \"a\"",
    ".code16",
    ".global ap_tramp_start, ap_tramp_end",
    "ap_tramp_start:",
    "cli",
    "xorw %ax, %ax",
    "movw %ax, %ds",
    "lgdtl 0x6000 + (ap_gdtp - ap_tramp_start)",
    "movl %cr0, %eax",
    "orl $1, %eax",
    "movl %eax, %cr0",
    "ljmpl $0x18, $ap_entry32",
    ".p2align 3",
    // Stessi selettori della GDT del kernel (0x08 codice 64, 0x10 dati) + 0x18 codice 32.
    "ap_gdt: .quad 0, 0x00af9a000000ffff, 0x00cf92000000ffff, 0x00cf9a000000ffff",
    "ap_gdtp: .word 31",
    ".long 0x6000 + (ap_gdt - ap_tramp_start)",
    "ap_tramp_end:",
    // Modo protetto a 32 bit, nel testo del kernel (RX anche dopo il PG con NX).
    ".text",
    ".code32",
    "ap_entry32:",
    "movw $0x10, %ax",
    "movw %ax, %ds",
    "movw %ax, %es",
    "movw %ax, %ss",
    "movl AP_CR4, %eax",
    "movl %eax, %cr4",
    "movl AP_CR3, %eax",
    "movl %eax, %cr3",
    "movl $0xC0000080, %ecx",
    "rdmsr",
    "orl AP_EFER, %eax",
    "wrmsr",
    "movl AP_CR0, %eax",
    "movl %eax, %cr0",
    "ljmpl $0x08, $ap_entry64",
    ".code64",
    "ap_entry64:",
    // Risveglio da S3 (acpi.rs): il core di avvio rientra da qui con la sua pila salvata.
    "movq S3_RSP(%rip), %rsp",
    "testq %rsp, %rsp",
    "jnz s3_back",
    // Numero x2APIC da 255 in su: qui si usa l'APIC a 8 bit, che non saprebbe chiamarlo. Resta spento.
    "xorl %eax, %eax",
    "cpuid",
    "cmpl $0xB, %eax",
    "jb 1f",
    "movl $0xB, %eax",
    "xorl %ecx, %ecx",
    "cpuid",
    "testw %bx, %bx",
    "jz 1f",
    "cmpl $0xFF, %edx",
    "jae 2f",
    "1:",
    "movl $1, %edi",
    "lock xaddl %edi, AP_TICKET(%rip)",
    "cmpl ${max}, %edi",
    "jae 2f",
    "movl %edi, %eax",
    "incl %eax",
    "imulq ${stack}, %rax",
    "leaq AP_STACKS(%rip), %rsp",
    "addq %rax, %rsp",
    "call ap_main",
    "2: cli",
    "hlt",
    "jmp 2b",
    ".intel_syntax noprefix",
    max = const MAX_AP,
    stack = const STACK,
);

global_asm!(
    // Timer di prelazione dei core secondari: EOI; se ha interrotto un'app in ring 3 passa alla
    // prelazione comune (user.rs `user_preempt`, che si aspetta rax già sulla pila).
    ".global ap_slice_isr",
    "ap_slice_isr:",
    "push rax",
    "mov rax, [rip + APIC_EOI_ADDR]",
    "mov dword ptr [rax], 0",
    "test byte ptr [rsp + 16], 3",
    "jnz user_preempt",
    "pop rax",
    "iretq",
    // IPI di risveglio: solo EOI (APIC locale di questo core, stesso indirizzo MMIO).
    ".global ap_wake_isr",
    "ap_wake_isr:",
    "push rax",
    "mov rax, [rip + APIC_EOI_ADDR]",
    "mov dword ptr [rax], 0",
    "pop rax",
    "test byte ptr [rsp + 8], 3", "jnz to_user",
    "iretq",
);

extern "C" {
    fn ap_slice_isr();
    fn ap_wake_isr();
    static ap_tramp_start: u8;
    static ap_tramp_end: u8;
}

#[no_mangle]
extern "C" fn ap_main(id: u32) -> ! {
    crate::fpu::init();
    let me = id as usize + 1;
    crate::idt::init_ap(me);
    crate::microcode::cpu_init();
    crate::spectre::cpu_init();
    crate::pstate::cpu_init();
    crate::paging::pat_wc(); // PAT uguale su tutti i core (Intel SDM 11.12.4), anche su quelli con un lavoro fisso
    // SAFETY: MSR APIC_BASE e APIC locale di questo core (stessa base). Come `apic::init`: il firmware
    // può lasciare anche i core secondari in x2APIC (l'INIT non lo spegne) e allora l'MMIO tace:
    // SVR resta spento e l'IPI di risveglio non arriva mai. Si torna a xAPIC passando da APIC spento.
    unsafe {
        let (lo, hi): (u32, u32);
        asm!("rdmsr", in("ecx") 0x1Bu32, out("eax") lo, out("edx") hi, options(nomem, nostack));
        if lo & 1 << 10 != 0 {
            asm!("wrmsr", in("ecx") 0x1Bu32, in("eax") lo & !(3 << 10), in("edx") hi, options(nomem, nostack));
            asm!("wrmsr", in("ecx") 0x1Bu32, in("eax") lo & !(1 << 10), in("edx") hi, options(nomem, nostack));
        }
        // SVR: abilitato, vettore spurio 47.
        ((APIC + 0xF0) as *mut u32).write_volatile(0x100 | 47);
    }
    // ID APIC di questo core: sui PC veri non segue il numero logico (es. 0, 2, 4 con HT).
    APIC_IDS[me].store(unsafe { ((APIC + 0x20) as *const u32).read_volatile() } >> 24, Ordering::SeqCst);
    READY.fetch_add(1, Ordering::SeqCst);
    loop {
        // cli → controllo → sti; hlt: l'IPI arrivato dopo il controllo sveglia comunque `hlt`.
        unsafe { asm!("cli", options(nomem, nostack)) };
        if POOL.poll(me) {
            continue;
        }
        crate::pstate::poll();
        let _t = misure::riposo();
        unsafe { asm!("sti", "hlt", options(nomem, nostack)) };
    }
}

/// Timer APIC di questo core: `n` volte per millesimo sul vettore di prelazione, o mascherato (0).
pub fn slice_timer(n: u32) {
    // SAFETY: APIC locale di questo core; LVT timer 0x320, conteggio iniziale 0x380, divisore 0x3E0.
    unsafe {
        let r = |o: u64| (APIC + o) as *mut u32;
        if n > 0 {
            r(0x3E0).write_volatile(0b0011);
            r(0x320).write_volatile(PREEMPT_VEC as u32 | 1 << 17);
            r(0x380).write_volatile((crate::apic::per_tick() / n).max(1));
        } else {
            r(0x320).write_volatile(1 << 16);
            r(0x380).write_volatile(0);
        }
    }
}

/// Il vettore di prelazione su questo core, appena gli interrupt si riaccendono: come se il tick arrivasse adesso.
pub fn subito() -> bool {
    // SAFETY: solo lettura; la scrive `start` prima che esistano app.
    let apic = unsafe { APIC };
    if apic != 0 {
        icr(apic, 1 << 18 | 1 << 14 | PREEMPT_VEC as u32);
    }
    apic != 0
}

/// Chiede di fermare il thread di app sul core `c` al prossimo tick.
pub fn preempt(c: usize) {
    if let Some(f) = PREEMPT.get(c) {
        f.store(true, Ordering::SeqCst);
    }
}

/// Sveglia tutti i core secondari (IPI fisso, tutti tranne sé).
pub fn wake() {
    // SAFETY: APIC attivo (start ha avuto successo se ci sono core secondari).
    let apic = unsafe { APIC };
    if apic != 0 {
        icr(apic, 3 << 18 | 1 << 14 | WAKE_VEC as u32);
    }
}

/// Divide `job` su `len` elementi tra i core di `mask` (bit = core logico). `arg` = inizio << 32 | n.
/// Maschera vuota: tutto sul core di avvio. Restituisce la somma (wrapping) dei risultati.
pub fn run(mask: Mask, job: Job, len: usize) -> usize {
    let n = mask.count_ones() as usize;
    if n == 0 {
        return job(len);
    }
    let (part, mut at, mut k) = (len / n, 0, 0);
    for c in cores::each(mask) {
        k += 1;
        let l = if k == n { len - at } else { part };
        while !POOL.submit(c, job, at << 32 | l) {}
        at += l;
    }
    wake();
    // Il core di avvio esegue da sé la sua parte (con 1 core il dominio pesante è il core 0).
    POOL.poll(0);
    cores::each(mask).fold(0usize, |acc, c| loop {
        if let Some(v) = POOL.take(c) {
            break acc.wrapping_add(v);
        }
        core::hint::spin_loop();
    })
}

/// `f(0)`, …, `f(n - 1)` tra il core di avvio e quelli liberi: ognuno prende la prossima. Solo dal core di avvio; da un altro core, una dopo l'altra.
pub fn each(n: usize, f: &(dyn Fn(usize) + Sync)) {
    struct Work<'a>(&'a (dyn Fn(usize) + Sync), AtomicU32, usize);
    fn job(w: usize) -> usize {
        // SAFETY: `each` aspetta che ogni core abbia finito prima di lasciare `Work`.
        let w = unsafe { &*(w as *const Work) };
        loop {
            let i = w.1.fetch_add(1, Ordering::Relaxed) as usize;
            if i >= w.2 {
                return 0;
            }
            w.0(i);
        }
    }
    let w = Work(f, AtomicU32::new(0), n);
    let arg = &w as *const Work as usize;
    let mut mask = if crate::corelock::core_id() == APIC_IDS[0].load(Ordering::Relaxed) { others() } else { 0 };
    while mask.count_ones() as usize >= n.max(1) {
        mask &= mask - 1; // più core che lavori
    }
    let mask = cores::each(mask).filter(|&c| POOL.submit(c, job, arg)).fold(0, |m: Mask, c| m | 1 << c);
    if mask != 0 {
        wake();
    }
    job(arg);
    for c in cores::each(mask) {
        while POOL.take(c).is_none() {
            core::hint::spin_loop();
        }
    }
}

/// `job(1)`, `job(2)`, … su quanti core liberi ci sono, al più `max`, senza aspettarli: torna la maschera
/// di chi ha preso il lavoro, da passare a `attendi`. Solo dal core di avvio.
pub fn avvia(max: usize, job: Job) -> Mask {
    let mut n = 0;
    let mask = cores::each(others()).fold(0, |m: Mask, c| {
        if n < max && POOL.submit(c, job, n + 1) {
            n += 1;
            m | 1 << c
        } else {
            m
        }
    });
    if mask != 0 {
        wake();
    }
    mask
}

pub fn attendi(mask: Mask) {
    for c in cores::each(mask) {
        while POOL.take(c).is_none() {
            core::hint::spin_loop();
        }
    }
}

/// I processori per chi divide il lavoro: video e pittura (`hvideo::set_team`), programmi compilati (`jit::Prog`).
pub struct Squadra;

impl hvideo::Team for Squadra {
    fn cores(&self) -> usize {
        ONLINE.load(Ordering::Relaxed) as usize + 1
    }
    fn each(&self, n: usize, f: &(dyn Fn(usize) + Sync)) {
        each(n, f)
    }
}

// SAFETY: `paging::code` copia in pagine sue, che nessuno scrive fino a `uncode`.
unsafe impl haiku_gpu::jit::Casa for Squadra {
    fn code(&self, code: &[u8]) -> Option<*const u8> {
        crate::paging::code(code)
    }
    fn uncode(&self, at: *const u8) {
        crate::paging::uncode(at)
    }
    fn each(&self, n: usize, f: &(dyn Fn(usize) + Sync)) {
        each(n, f)
    }
}

/// ID APIC di ogni core logico (dal core stesso all'avvio); `NOBODY` finché non è pronto.
static APIC_IDS: [AtomicU32; MAX_AP + 1] = [const { AtomicU32::new(NOBODY) }; MAX_AP + 1];
const NOBODY: u32 = u32::MAX;

/// Sveglia solo il core logico `core` (`idt::cpu`, non l'ID APIC di `corelock::core_id`: non coincidono
/// se i core si accendono in un altro ordine, e sui PC con HT). Sicuro dentro un interrupt.
pub fn wake_one(core: u32) {
    let Some(dest) = APIC_IDS.get(core as usize).map(|a| a.load(Ordering::Relaxed)) else { return };
    // SAFETY: APIC attivo se ci sono core secondari.
    let apic = unsafe { APIC };
    if apic == 0 {
        return;
    }
    send(apic, dest, 1 << 14 | WAKE_VEC as u32);
}

/// Un IPI: destinazione e comando sono due scritture. Il timer del core 0 sveglia il core della rete
/// (`nic::kick_core`): se cadesse in mezzo, il nostro IPI andrebbe a quel core e quello giusto
/// resterebbe a dormire col suo lavoro in casella. Perciò a interrupt spenti.
fn send(apic: u64, dest: u32, lo: u32) {
    let r = |off: u64| (apic + off) as *mut u32;
    let flags: u64;
    // SAFETY: base APIC mappata (apic::init l'ha verificata); gli interrupt tornano com'erano.
    unsafe {
        asm!("pushfq", "pop {}", "cli", out(reg) flags);
        while r(0x300).read_volatile() & (1 << 12) != 0 {}
        r(0x310).write_volatile(dest << 24);
        r(0x300).write_volatile(lo);
        if flags & 1 << 9 != 0 {
            asm!("sti", options(nomem, nostack));
        }
    }
}

/// Manda un NMI al core logico `core` (memoria unificata: svuotare il TLB). A interrupt spenti.
pub fn nmi(core: usize) {
    // SAFETY: APIC attivo se ci sono core secondari.
    send(unsafe { APIC }, apic_id(core), 1 << 14 | 4 << 8);
}

/// INIT a tutti i core tranne sé (shorthand 0b11).
const INIT_OTHERS: u32 = 0x000C_4500;

fn icr(apic: u64, lo: u32) {
    send(apic, 0, lo);
    // SAFETY: base APIC mappata (apic::init l'ha verificata).
    while unsafe { ((apic + 0x300) as *const u32).read_volatile() } & (1 << 12) != 0 {}
}

fn wait_us(us: u64) {
    let t = crate::timer::now_us();
    while crate::timer::now_us() < t + us {}
}

/// Avvia i core secondari. Restituisce i core attivi, compreso quello di avvio (almeno 1).
pub fn start() -> u32 {
    let apic = crate::apic::base();
    if apic == 0 {
        return 1;
    }
    crate::idt::set_irq(WAKE_VEC, ap_wake_isr as *const () as u64);
    crate::idt::set_irq(PREEMPT_VEC, ap_slice_isr as *const () as u64);
    arm();
    // SAFETY: base APIC verificata da apic::init.
    unsafe {
        APIC = apic;
        APIC_IDS[0].store(((apic + 0x20) as *const u32).read_volatile() >> 24, Ordering::SeqCst);
    }
    let all = crate::acpi::table(b"APIC").map_or(0, |t| haiku_cpu::numa::madt_cpus(crate::acpi::bytes(t)));
    sipi(apic, all.saturating_sub(1))
}

/// Trampolino a 0x6000 con CR0, CR3, CR4 ed EFER di questo core: lo usano i core secondari e il
/// risveglio da S3 (vettore del firmware in FACS).
pub fn arm() {
    // SAFETY: pagina 0x6000 libera e mappata identica; registri letti dal core di avvio.
    unsafe {
        let (src, end) = (&ap_tramp_start as *const u8, &ap_tramp_end as *const u8);
        core::ptr::copy_nonoverlapping(src, BASE as *mut u8, end as usize - src as usize);
        let (cr0, cr3, cr4): (u64, u64, u64);
        asm!("mov {}, cr0", out(reg) cr0, options(nomem, nostack));
        asm!("mov {}, cr3", out(reg) cr3, options(nomem, nostack));
        asm!("mov {}, cr4", out(reg) cr4, options(nomem, nostack));
        let (lo, _hi): (u32, u32);
        asm!("rdmsr", in("ecx") 0xC000_0080u32, out("eax") lo, out("edx") _hi, options(nomem, nostack));
        AP_CR0 = cr0 as u32;
        AP_CR3 = cr3 as u32;
        AP_CR4 = cr4 as u32;
        AP_EFER = lo & !(1 << 10); // LMA è in sola lettura
    }
}

/// Prima di dormire: un core secondario che al risveglio parte da 0x10000 trova di che fermarsi. Lì SeaBIOS mette
/// per un attimo il suo avvio dei core, poi rimette ciò che c'era; un core che ci ripassa dopo eseguiva gli avanzi
/// del loader (stage2.asm, `LOAD`) e poteva cancellare il trampolino a 0x6000: il computer non si svegliava più.
pub fn park() {
    const CODE: [u8; 4] = [0xFA, 0xF4, 0xEB, 0xFD]; // cli; hlt; jmp hlt
    // SAFETY: sotto il kernel, fuori dall'allocatore (mem.rs, `first_free_page`); serviva solo al loader.
    unsafe { core::ptr::copy_nonoverlapping(CODE.as_ptr(), 0x1_0000 as *mut u8, CODE.len()) };
}

/// Appena svegli: ferma i core secondari dove il firmware li ha lasciati, in attesa di `restart`. SeaBIOS a volte li
/// avvia due volte, e chi arriva tardi gira a vuoto su un suo lucchetto: rallentava tutto il risveglio.
pub fn hush() {
    // SAFETY: APIC != 0 solo se `start` ha avviato i secondari.
    let apic = unsafe { APIC };
    if apic != 0 {
        icr(apic, INIT_OTHERS);
    }
}

/// Dopo S3 i core secondari sono spenti: si riavviano da capo, senza lavori: quello della
/// rete lo rimette `nic::start_core`. Restituisce i core attivi.
pub fn restart() -> u32 {
    // SAFETY: APIC != 0 solo se `start` ha avviato i secondari.
    let apic = unsafe { APIC };
    if apic == 0 {
        return 1;
    }
    let before = ONLINE.swap(0, Ordering::SeqCst) as usize;
    APIC_IDS[1..].iter().for_each(|a| a.store(NOBODY, Ordering::SeqCst));
    READY.store(0, Ordering::SeqCst);
    AP_TICKET.store(0, Ordering::SeqCst);
    sipi(apic, before)
}

/// Sveglia i core secondari; `goal` = quanti se ne aspettano (0 = non si sa).
fn sipi(apic: u64, goal: usize) -> u32 {
    // INIT a tutti, poi due SIPI (Intel MP spec).
    icr(apic, INIT_OTHERS);
    wait_us(10_000);
    for _ in 0..2 {
        icr(apic, 0x000C_4600 | (BASE >> 12) as u32);
        wait_us(200);
    }
    // Ci sono tutti: basta. Altrimenti si smette quando per un po' non arriva più nessuno.
    let now = crate::timer::now_us;
    let goal = goal.min(MAX_AP) as u32;
    let quiet = if goal > 0 || crate::microcode::active() { 100_000 } else { 20_000 };
    let (start, mut last, mut since) = (now(), 0, now());
    loop {
        let n = READY.load(Ordering::SeqCst);
        if n != last {
            (last, since) = (n, now());
        }
        let calm = now() - since;
        if goal > 0 && n >= goal || calm > if n == 0 { 100_000 } else { quiet } || now() - start > 5_000_000 {
            break;
        }
        core::hint::spin_loop();
    }
    // Porta chiusa: chi arriva adesso trova i numeri finiti e resta spento. Chi un numero l'ha già
    // preso si aspetta; se uno non si fa vivo si usano solo i core prima di lui, senza buchi.
    let taken = AP_TICKET.swap(MAX_AP as u32, Ordering::SeqCst).min(MAX_AP as u32);
    let t = now();
    while READY.load(Ordering::SeqCst) < taken && now() - t < 1_000_000 {
        core::hint::spin_loop();
    }
    let up = APIC_IDS[1..].iter().take_while(|a| a.load(Ordering::SeqCst) != NOBODY).count() as u32;
    ONLINE.store(up, Ordering::SeqCst);
    1 + up
}

/// Prova: ogni core secondario ha la sua GDT (con il suo TSS) e la riconosce come propria. Dopo S3 si
/// salta quello della rete (`nic::core_alive`).
pub fn selftest(cores: u32) -> bool {
    (1..cores as usize).filter(|&c| !POOL.busy(c)).all(|c| run(1 << c, |_| crate::idt::cpu(), 0) == c)
}

/// Allocazioni da tutti i core insieme (heap e pagine fisiche): con i lock i conti tornano.
pub fn heap_selftest(cores: u32) -> bool {
    fn churn(_: usize) -> usize {
        let mut sum = 0usize;
        for i in 0..3000usize {
            let v = alloc::vec![i as u8; 16 + i % 300];
            sum = sum.wrapping_add(v[v.len() - 1] as usize);
        }
        // Pagine fisiche: ogni core scrive il suo numero nella pagina avuta e lo rilegge.
        let me = crate::idt::cpu() as u64 + 1;
        for _ in 0..500 {
            let Some(p) = crate::mem::alloc_pages(0) else { return usize::MAX };
            // SAFETY: pagina appena data a questo core (mappa identità sotto 1 GB).
            let ok = unsafe {
                let q = p as *mut u64;
                q.write_volatile(me);
                (0..50).all(|_| q.read_volatile() == me)
            };
            crate::mem::free_pages(p, 0);
            if !ok {
                return usize::MAX;
            }
        }
        sum
    }
    let before = crate::mem::heap_used();
    let got = run(cores::first(cores as usize), churn, 0);
    got == churn(0).wrapping_mul(cores as usize) && crate::mem::heap_used() == before
}

/// Il core `c` è acceso (0 = avvio; i secondari hanno i numeri 1..=core partiti).
pub fn online(c: usize) -> bool {
    c == 0 || c <= ONLINE.load(Ordering::SeqCst) as usize
}

/// Quanti core, quello di avvio compreso.
pub fn count() -> u32 {
    ONLINE.load(Ordering::SeqCst) + 1
}

/// Aspetta che nessun core secondario abbia lavori a metà (fino a 1 s): dopo si possono spegnere.
pub fn settle() -> bool {
    let end = crate::timer::now_us() + 1_000_000;
    while cores::each(others()).any(|c| POOL.working(c)) {
        if crate::timer::now_us() > end {
            return false;
        }
        core::hint::spin_loop();
    }
    true
}

/// I core secondari accesi.
fn others() -> Mask {
    cores::first(ONLINE.load(Ordering::SeqCst) as usize + 1) & !1
}

/// Esecutore di Kintsugi sui core liberi (compressione, cifratura e impronte dei record in
/// parallelo). I lavori stanno in una tabella condivisa: ogni core prende il successivo con un
/// indice atomico, finché non finiscono. Solo dal core di avvio, un `run` alla volta.
pub struct FsExec;

static FS_JOBS: core::sync::atomic::AtomicPtr<Option<kintsugi::par::Job<'static>>> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());
static FS_LEN: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);
static FS_NEXT: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

fn fs_worker(_: usize) -> usize {
    let (base, len) = (FS_JOBS.load(Ordering::Acquire), FS_LEN.load(Ordering::Acquire));
    let mut done = 0;
    loop {
        let i = FS_NEXT.fetch_add(1, Ordering::AcqRel);
        if i >= len {
            break done;
        }
        // SAFETY: ogni indice è preso da un solo core (fetch_add); la tabella vive finché
        // `FsExec::run` aspetta tutti i core.
        if let Some(j) = unsafe { (*base.add(i)).take() } {
            j();
            done += 1;
        }
    }
}

impl kintsugi::par::Executor for FsExec {
    /// Al massimo un ottavo dell'heap libero: senza l'heap grande (poca RAM) sono pochi lavori per volta.
    fn batch(&self, each: usize) -> usize {
        (crate::mem::heap_free() / 8 / each).clamp(1, 256)
    }

    fn run<'a>(&self, jobs: alloc::vec::Vec<kintsugi::par::Job<'a>>) {
        // Core secondari accesi e senza un lavoro fisso (rete, thread di app).
        // Ognuno tiene l'appoggio della compressione e la copia del record: circa 1,4 MB con Zstd, 200 KB con LZ
        // (heap piccolo, vedi `par::set_small`). Al massimo un quarto dell'heap libero.
        let scratch = if crate::mem::big_heap() { 1536 << 10 } else { 256 << 10 };
        let room = (crate::mem::heap_free() / 4 / scratch).min(jobs.len().saturating_sub(1));
        let mask = cores::each(others()).filter(|&c| !POOL.busy(c)).take(room).fold(0, |m: Mask, c| m | 1 << c);
        if jobs.len() < 2 || mask == 0 || crate::corelock::core_id() != APIC_IDS[0].load(Ordering::Relaxed) {
            return kintsugi::par::Serial.run(jobs);
        }
        let mut table: alloc::vec::Vec<Option<kintsugi::par::Job<'a>>> = jobs.into_iter().map(Some).collect();
        // SAFETY: si cancella solo la durata; `run` qui sotto ritorna dopo che ogni core ha
        // finito, quindi nessun lavoro sopravvive alla tabella.
        let base = table.as_mut_ptr() as *mut Option<kintsugi::par::Job<'static>>;
        FS_NEXT.store(0, Ordering::SeqCst);
        FS_LEN.store(table.len(), Ordering::SeqCst);
        FS_JOBS.store(base, Ordering::SeqCst);
        let done = run(mask | 1, fs_worker, 0);
        FS_JOBS.store(core::ptr::null_mut(), Ordering::SeqCst);
        debug_assert_eq!(done, table.len());
        drop(table);
    }
}

/// ID APIC del core logico `c` (letto dal core stesso all'avvio).
pub fn apic_id(c: usize) -> u32 {
    APIC_IDS.get(c).map_or(0, |a| a.load(Ordering::Relaxed))
}
