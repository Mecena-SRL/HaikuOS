//! W^X e NX per il kernel x86-64 (docs/kernel-audit.md, passo 5). Lo stage 2 mappa 0..1 GB e
//! 3..4 GB con pagine da 2 MB tutte scrivibili ed eseguibili. Qui si rifanno le tabelle:
//! l'immagine del kernel a pagine da 4 KB (testo RX, rodata R, dati/bss/stack RW+NX), il resto
//! RW+NX a pagine da 2 MB, e in più 1..3 GB (finestra MMIO). CR0.WP fa valere la sola lettura anche
//! in ring 0. Identità fisico = virtuale; `blkdev::mapped` segue la mappa attiva (`low4g`).
use core::arch::asm;
use core::ptr::addr_of_mut;

use haiku_gpu::hal::Space;

const P: u64 = 1;
const W: u64 = 2;
const PS: u64 = 0x80;
const NX: u64 = 1 << 63;
const MB2: u64 = 2 << 20;
/// Pagine da 4 KB per i primi 76 MB: coprono l'immagine del kernel con bss e stack (`ASSERT` in `linker.ld`);
/// da 76 in su la ISO tiene il suo caricatore.
const NPT: usize = 38;

#[repr(C, align(4096))]
pub struct Table([u64; 512]);

const EMPTY: Table = Table([0; 512]);
static mut PML4: Table = EMPTY;
static mut PDPT: Table = EMPTY;
/// Secondo blocco da 512 GB del kernel (PML4[1] nelle tabelle del kernel): framebuffer a 512 GB+ (QEMU/UTM).
static mut PDPT_HI: Table = EMPTY;
static mut PD0: Table = EMPTY;
/// 1..2 e 2..3 GB: finestra MMIO a 32 bit dei PC con tanta RAM (BAR di rete, USB, dischi, ACPI),
/// a cache disattivata. Il kernel non usa la RAM che sta qui.
static mut PD12: [Table; 2] = [EMPTY; 2];
static mut PD3: Table = EMPTY;
static mut PT: [Table; NPT] = [EMPTY; NPT];
/// Tabelle per il framebuffer sopra 4 GB: 2 GB al massimo.
static mut FBPD: [Table; 2] = [EMPTY; 2];
static mut FBPD_USED: usize = 0;
/// Zona delle app (ring 3): PML4[1], 512 GB, solo nelle tabelle di ogni app. Le app sovrascrivono
/// PML4[1] con la loro zona: il blocco alto del kernel non è visibile alle app.
const MAX_APPS: usize = haiku_mk::userland::MAX_APPS;
static mut APML4: [Table; MAX_APPS] = [EMPTY; MAX_APPS];
static mut AUPDPT: [Table; MAX_APPS] = [EMPTY; MAX_APPS];
static mut AUPD: [Table; MAX_APPS] = [EMPTY; MAX_APPS];
/// Tabelle delle pagine di ogni app: `PTS` da 2 MB. Un'app ha al massimo `MAX_SPACE` pagine e parte
/// da una pagina a caso della prima tabella (ASLR): dunque `PTS` copre `MAX_SPACE + 511` pagine.
pub const PTS: usize = (haiku_mk::userland::MAX_SPACE + 511).div_ceil(512);
static mut AUPT: [[Table; PTS]; MAX_APPS] = [const { [EMPTY; PTS] }; MAX_APPS];
/// Pagina di partenza dell'app nella sua prima tabella e pagine di codice (`app_pte`, `app_flags`).
static mut APP_AT: [(usize, usize); MAX_APPS] = [(0, 0); MAX_APPS];
/// Codice scritto dal kernel (`code`): PDPT, PD e una tabella da 2 MB. Voce 509 della PML4.
static mut CODE: [Table; 3] = [EMPTY; 3];
/// Pagine di `CODE` prese.
static mut CODE_USED: Space<64> = Space::new(512);
const CODE_BASE: u64 = 0xFFFF_FE80_0000_0000;
/// Registri dei dispositivi sopra 4 GB (`map_mmio`): PDPT e una tabella da 1 GB. Voce 508 della PML4,
/// uguale in quelle delle app: i driver lavorano anche negli interrupt.
static mut REGS: [Table; 2] = [EMPTY; 2];
/// Pagine da 2 MB di `REGS` prese.
static mut REGS_USED: usize = 0;
const REGS_BASE: u64 = 0xFFFF_FE00_0000_0000;
static mut ACTIVE_NX: Option<u64> = None;
const U: u64 = 4;
/// Inizio della zona delle app.
pub const USER_BASE: u64 = 1 << 39;

extern "C" {
    static __text_end: u8;
    static __rodata_end: u8;
    static __stack_top: u8;
}

/// Permessi della pagina da 4 KB all'indirizzo `a`.
fn flags(a: u64, text_end: u64, ro_end: u64, nx: u64) -> u64 {
    match a {
        0x10_0000.. if a < text_end => P,
        0x10_0000.. if a < ro_end => P | nx,
        _ => P | W | nx,
    }
}

/// Attiva le nuove tabelle. `Ok(true)` con NX, `Ok(false)` su CPU senza NX (solo W^X sul codice).
pub fn harden() -> Result<bool, &'static str> {
    let (text_end, ro_end, img_end) =
        unsafe { (&__text_end as *const u8 as u64, &__rodata_end as *const u8 as u64, &__stack_top as *const u8 as u64) };
    if img_end > NPT as u64 * MB2 {
        return Err("immagine del kernel oltre 76 MB");
    }
    // CPUID 0x80000001, EDX bit 20: NX disponibile.
    let has_nx = core::arch::x86_64::__cpuid(0x8000_0001).edx & (1 << 20) != 0;
    let nx = if has_nx { NX } else { 0 };
    // SAFETY: un solo core, nessun altro usa queste tabelle prima del caricamento di CR3.
    unsafe {
        let (pml4, pdpt, pd0, pd3, pt) =
            (&mut *addr_of_mut!(PML4), &mut *addr_of_mut!(PDPT), &mut *addr_of_mut!(PD0), &mut *addr_of_mut!(PD3), &mut *addr_of_mut!(PT));
        for (i, t) in pt.iter_mut().enumerate() {
            for (j, e) in t.0.iter_mut().enumerate() {
                let a = i as u64 * MB2 + j as u64 * 4096;
                *e = a | flags(a, text_end, ro_end, nx);
            }
            pd0.0[i] = t as *const Table as u64 | P | W;
        }
        for i in NPT..512 {
            pd0.0[i] = i as u64 * MB2 | P | W | PS | nx;
        }
        for (i, e) in pd3.0.iter_mut().enumerate() {
            *e = (3u64 << 30) + i as u64 * MB2 | P | W | PS | nx;
        }
        for (g, pd) in (*addr_of_mut!(PD12)).iter_mut().enumerate() {
            for (i, e) in pd.0.iter_mut().enumerate() {
                *e = ((g as u64 + 1) << 30) + i as u64 * MB2 | P | W | PS | PCD | PWT | nx;
            }
            pdpt.0[g + 1] = pd as *const Table as u64 | P | W;
        }
        pdpt.0[0] = pd0 as *const Table as u64 | P | W;
        pdpt.0[3] = pd3 as *const Table as u64 | P | W;
        pml4.0[0] = pdpt as *const Table as u64 | P | W;
        let code = &mut *addr_of_mut!(CODE);
        pml4.0[509] = &code[0] as *const Table as u64 | P | W;
        code[0].0[0] = &code[1] as *const Table as u64 | P | W;
        code[1].0[0] = &code[2] as *const Table as u64 | P | W;
        let regs = &mut *addr_of_mut!(REGS);
        pml4.0[508] = &regs[0] as *const Table as u64 | P | W;
        regs[0].0[0] = &regs[1] as *const Table as u64 | P | W;
        if has_nx {
            // EFER.NXE (bit 11), prima di usare tabelle con il bit 63.
            let (lo, hi): (u32, u32);
            asm!("rdmsr", in("ecx") 0xC000_0080u32, out("eax") lo, out("edx") hi, options(nomem, nostack));
            asm!("wrmsr", in("ecx") 0xC000_0080u32, in("eax") lo | 1 << 11, in("edx") hi, options(nomem, nostack));
        }
        asm!("mov cr3, {}", in(reg) pml4 as *const Table as u64, options(nostack));
        let mut cr0: u64;
        asm!("mov {}, cr0", out(reg) cr0, options(nomem, nostack));
        asm!("mov cr0, {}", in(reg) cr0 | 1 << 16, options(nostack)); // WP
        // SMEP, SMAP, UMIP se ci sono (CPUID 7: EBX 7 e 20, ECX 2): il kernel non esegue né legge le
        // pagine delle app (le tocca dalla sua mappa), il ring 3 non legge GDT e IDT. I core secondari
        // copiano CR4. Un'app che alza RFLAGS.AC spegne SMAP solo durante la sua trappola.
        if core::arch::x86_64::__cpuid(0).eax >= 7 {
            let l7 = core::arch::x86_64::__cpuid_count(7, 0);
            let bits = (l7.ebx >> 7 & 1) << 20 | (l7.ebx >> 20 & 1) << 21 | (l7.ecx >> 2 & 1) << 11;
            let mut cr4: u64;
            asm!("mov {}, cr4", out(reg) cr4, options(nomem, nostack));
            asm!("mov cr4, {}", in(reg) cr4 | bits as u64, options(nostack));
        }
    }
    pat_wc(); // stessa PAT dei core secondari (`smp::ap_main`), con o senza schermo
    // SAFETY: un solo core.
    unsafe { *addr_of_mut!(ACTIVE_NX) = Some(nx) };
    Ok(has_nx)
}

/// Spazio dell'app `app`: `pages[..code]` codice (sola lettura, eseguibile), il resto dati e stack
/// (scrivibili, non eseguibili), da `USER_BASE`. Il kernel resta senza bit utente: il ring 3 non lo
/// tocca. Pagine fisiche = memoria del kernel (identità). Restituisce il CR3 dell'app. Dopo `harden`.
/// Base casuale per un'app di `n` pagine (ASLR): 1 GB, 2 MB e pagina a caso nei 512 GB utente,
/// circa 27 bit. L'app può attraversare più tabelle delle pagine (2 MB ciascuna): il 2 MB di partenza
/// lascia posto a quante servono dentro lo stesso GB. Senza RDRAND/RDSEED il caso viene dai
/// contatori della CPU (`rng`).
pub fn aslr_base(n: usize) -> u64 {
    let r = crate::rng::u64();
    let o = (r >> 18 & 511) as usize;
    let pts = (o + n).div_ceil(512).clamp(1, 512);
    USER_BASE + (r & 511) * (1 << 30) + ((r >> 9) as usize % (513 - pts)) as u64 * (1 << 21) + o as u64 * 4096
}

/// `phys(i)`: indirizzo fisico della pagina `i`; `None` = arriverà al primo uso (`unimem.rs`).
pub fn app_space(app: usize, n: usize, base: u64, code: usize, phys: impl Fn(usize) -> Option<u64>) -> Result<u64, &'static str> {
    // SAFETY: tabelle dell'app `app`, mai in uso mentre si riscrivono (l'app non gira).
    unsafe {
        let nx = (*addr_of_mut!(ACTIVE_NX)).ok_or("W^X non attivo")?;
        let (j, k, o) = ((base >> 30) as usize & 511, (base >> 21) as usize & 511, (base >> 12) as usize & 511);
        let pts = (o + n).div_ceil(512); // tabelle da 2 MB che l'app attraversa
        if app >= MAX_APPS || base >> 39 != 1 || base & 0xfff != 0 || n == 0 || pts > PTS || k + pts > 512 || (0..n).any(|i| phys(i).is_some_and(|a| a & 0xfff != 0)) {
            return Err("spazio utente non valido");
        }
        let (pml4, updpt, upd, upts) = (
            &mut (*addr_of_mut!(APML4))[app],
            &mut (*addr_of_mut!(AUPDPT))[app],
            &mut (*addr_of_mut!(AUPD))[app],
            &mut (*addr_of_mut!(AUPT))[app],
        );
        for upt in &mut upts[..pts] {
            upt.0 = [0; 512];
        }
        (*addr_of_mut!(APP_AT))[app] = (o, code);
        for i in 0..n {
            if let Some(a) = phys(i) {
                upts[(o + i) / 512].0[(o + i) % 512] = a | app_flags(app, i);
            }
        }
        upd.0 = [0; 512];
        for (t, upt) in upts[..pts].iter().enumerate() {
            upd.0[k + t] = upt as *const Table as u64 | P | W | U;
        }
        updpt.0 = [0; 512];
        updpt.0[j] = upd as *const Table as u64 | P | W | U;
        if crate::kpti::on() {
            // CPU vulnerabile a Meltdown: del kernel resta solo la finestra d'ingresso.
            pml4.0 = [0; 512];
            pml4.0[510] = (*addr_of_mut!(PML4)).0[510];
        } else {
            pml4.0 = (*addr_of_mut!(PML4)).0;
        }
        pml4.0[1] = updpt as *const Table as u64 | P | W | U;
        Ok(pml4 as *const Table as u64)
    }
}

/// Tabelle dei processi grandi (la scrivania fuori dal kernel, un driver isolato): PML4, PDPT, PD e
/// quattro PT per le finestre a pagine da 4 KB.
static mut GRANDI: [[Table; 7]; 4] = [const { [EMPTY; 7] }; 4];
/// PDPT e PD degli ultimi 2 GB di un processo grande (PML4[511], PDPT[510]).
static mut ALTE: [[Table; 2]; 2] = [const { [EMPTY; 2] }; 2];
/// Byte che le finestre a 4 KB di un processo grande possono coprire in tutto.
pub const FINESTRE: usize = 4 * 512 * 4096;

/// Spazio del processo grande `quale` (0 scrivania, 1 driver, 2 IA, 3 macchina virtuale), entro 1 GB da `USER_BASE`. `parti`:
/// (scostamento, fisico, byte, scrivibile) a pagine da 2 MB; le scrivibili non si eseguono.
/// `registri`: (fisico, byte) dei registri di una scheda, a pagine da 4 KB senza cache, in fila da
/// `registri_a`.
pub fn big_space(quale: usize, parti: &[(usize, u64, usize, bool)], registri_a: usize, registri: &[(u64, usize)]) -> Result<u64, &'static str> {
    const MB2: usize = 2 << 20;
    // SAFETY: tabelle di `quale`, scritte mentre il suo processo è fermo.
    unsafe {
        let nx = (*addr_of_mut!(ACTIVE_NX)).ok_or("W^X non attivo")?;
        let [pml4, updpt, upd, pt @ ..] = &mut (*addr_of_mut!(GRANDI))[quale];
        upd.0 = [0; 512];
        for &(off, phys, len, w) in parti {
            if off % MB2 != 0 || phys % MB2 as u64 != 0 || off + len > 512 * MB2 {
                return Err("zona non valida");
            }
            for i in 0..len.div_ceil(MB2) {
                upd.0[off / MB2 + i] = (phys + (i * MB2) as u64) | P | U | PS | if w { W | nx } else { 0 };
            }
        }
        pt.iter_mut().for_each(|t| t.0 = [0; 512]);
        let mut n = 0;
        for &(phys, len) in registri {
            for i in 0..len.div_ceil(4096) {
                if phys % 4096 != 0 || n >= 4 * 512 {
                    return Err("registri non validi");
                }
                pt[n / 512].0[n % 512] = (phys + (i * 4096) as u64) | P | W | U | PCD | PWT | nx;
                n += 1;
            }
        }
        if n > 0 {
            if registri_a % MB2 != 0 || registri_a / MB2 + 4 > 512 {
                return Err("registri non validi");
            }
            for (i, t) in pt.iter().enumerate() {
                upd.0[registri_a / MB2 + i] = t as *const Table as u64 | P | W | U;
            }
        }
        updpt.0 = [0; 512];
        updpt.0[0] = upd as *const Table as u64 | P | W | U;
        if crate::kpti::on() {
            pml4.0 = [0; 512];
            pml4.0[510] = (*addr_of_mut!(PML4)).0[510];
        } else {
            pml4.0 = (*addr_of_mut!(PML4)).0;
        }
        pml4.0[1] = updpt as *const Table as u64 | P | W | U;
        pml4.0[511] = 0;
        Ok(pml4 as *const Table as u64)
    }
}

/// Aggiunge al processo grande `quale`, `gb` GB dopo `USER_BASE`, le pagine sparse `phys` (4 KB, scrivibili se `w`,
/// mai eseguibili). Torna le tabelle, da tenere finché il processo vive. Dopo `big_space`, a processo fermo.
pub fn big_lent(quale: usize, gb: usize, phys: &[u64], w: bool) -> Option<alloc::vec::Vec<alloc::boxed::Box<Table>>> {
    const PER: usize = 512 * 512;
    if gb == 0 || gb + phys.len().div_ceil(PER) > 512 {
        return None;
    }
    // SAFETY: tabelle di `quale`, scritte mentre il suo processo è fermo; quelle nuove stanno nel heap del
    // kernel, in identità.
    unsafe {
        let nx = (*addr_of_mut!(ACTIVE_NX))?;
        let updpt = &mut (*addr_of_mut!(GRANDI))[quale][1];
        let flags = P | U | nx | if w { W } else { 0 };
        let mut tables = alloc::vec::Vec::new();
        for (g, chunk) in phys.chunks(PER).enumerate() {
            let mut pd = alloc::boxed::Box::new(EMPTY);
            for (i, pages) in chunk.chunks(512).enumerate() {
                let mut pt = alloc::boxed::Box::new(EMPTY);
                pt.0.iter_mut().zip(pages).for_each(|(e, &p)| *e = p | flags);
                pd.0[i] = &*pt as *const Table as u64 | P | W | U;
                tables.push(pt);
            }
            updpt.0[gb + g] = &*pd as *const Table as u64 | P | W | U;
            tables.push(pd);
        }
        Some(tables)
    }
}

/// Aggiunge al processo grande `quale` la memoria a `drv::ALTO`: scrivibile, non eseguibile.
pub fn big_high(quale: usize, phys: u64, len: usize) -> bool {
    const MB2: usize = 2 << 20;
    // SAFETY: tabelle di `quale`, col processo fermo.
    unsafe {
        let Some(nx) = *addr_of_mut!(ACTIVE_NX) else { return false };
        if phys % MB2 as u64 != 0 || len % MB2 != 0 || len > 512 * MB2 {
            return false;
        }
        let [pdpt, pd] = &mut (*addr_of_mut!(ALTE))[quale];
        pd.0 = [0; 512];
        for i in 0..len / MB2 {
            pd.0[i] = (phys + (i * MB2) as u64) | P | W | U | PS | nx;
        }
        pdpt.0 = [0; 512];
        pdpt.0[510] = pd as *const Table as u64 | P | W | U;
        (*addr_of_mut!(GRANDI))[quale][0].0[511] = pdpt as *const Table as u64 | P | W | U;
        true
    }
}

/// Le prime `code` pagine da 2 MB di `ALTO` diventano codice, le `ro` dopo sola lettura. Chi chiama
/// ricarica CR3 (il ritorno dalla trappola può non farlo).
pub fn big_seal(quale: usize, code: usize, ro: usize) {
    // SAFETY: tabelle di `quale`; il suo unico thread è fermo nella trappola.
    unsafe {
        let nx = (*addr_of_mut!(ACTIVE_NX)).unwrap_or(0);
        let pd = &mut (*addr_of_mut!(ALTE))[quale][1].0;
        for (i, e) in pd.iter_mut().enumerate().take(code + ro) {
            if *e != 0 {
                *e &= !(W | if i < code { nx } else { 0 });
            }
        }
        asm!("mov {0}, cr3", "mov cr3, {0}", out(reg) _, options(nostack));
    }
}

/// Voce della pagina `i` dell'app `app`, nelle tabelle preparate da `app_space`.
pub fn app_pte(app: usize, i: usize) -> &'static core::sync::atomic::AtomicU64 {
    // SAFETY: tabelle statiche; le voci si toccano solo in modo atomico mentre l'app gira.
    unsafe {
        let at = (*addr_of_mut!(APP_AT))[app].0 + i;
        core::sync::atomic::AtomicU64::from_ptr(addr_of_mut!((*addr_of_mut!(AUPT))[app][at / 512].0[at % 512]))
    }
}

/// Permessi della pagina `i` dell'app: codice in sola lettura, il resto scrivibile e non eseguibile.
pub fn app_flags(app: usize, i: usize) -> u64 {
    // SAFETY: scritti da `app_space` con l'app ferma.
    let (code, nx) = unsafe { ((*addr_of_mut!(APP_AT))[app].1, (*addr_of_mut!(ACTIVE_NX)).unwrap_or(0)) };
    P | U | if i < code { 0 } else { W | nx }
}

/// Bit "non eseguibile" (0 su CPU senza NX). `None` se `harden` non è riuscita.
pub fn nx() -> Option<u64> {
    // SAFETY: scritta una volta da `harden`.
    unsafe { *addr_of_mut!(ACTIVE_NX) }
}

/// Collega la tabella `pdpt` alla voce `i` (2 o 3) del PML4 del kernel, visibile a tutti i core e,
/// senza bit utente, dalle tabelle delle app caricate dopo.
///
/// # Safety
/// `pdpt` è una tabella valida che resta per sempre.
pub unsafe fn set_top(i: usize, pdpt: u64) {
    assert!(matches!(i, 2 | 3));
    (*addr_of_mut!(PML4)).0[i] = pdpt | P | W;
    asm!("mov {0}, cr3", "mov cr3, {0}", out(reg) _, options(nostack));
}

static mut WINDOW: [Table; 3] = [EMPTY; 3];

/// Mette `pages` nella finestra dalla pagina `first` in poi. Falso su CPU senza NX.
pub fn window_add(first: usize, pages: &[(u64, bool)]) -> bool {
    // SAFETY: un solo core all'avvio; tabelle solo della finestra.
    unsafe {
        let Some(nx) = (*addr_of_mut!(ACTIVE_NX)).filter(|&n| n != 0) else { return false };
        let pt = &mut (*addr_of_mut!(WINDOW))[2].0;
        for (e, &(a, w)) in pt[first..].iter_mut().zip(pages) {
            *e = a | P | if w { W | nx } else { 0 };
        }
        asm!("mov {0}, cr3", "mov cr3, {0}", out(reg) _, options(nostack));
    }
    true
}

/// Indirizzi fisici delle pagine della finestra.
pub fn window_pages() -> alloc::vec::Vec<u64> {
    // SAFETY: tabella scritta solo all'avvio.
    unsafe { (*addr_of_mut!(WINDOW))[2].0.iter().filter(|e| **e & P != 0).map(|e| e & 0x000F_FFFF_FFFF_F000).collect() }
}

/// Finestra del kernel nella parte alta degli indirizzi, per le trappole dei programmi Linux: pagina `i`
/// = fisica `pages[i].0`, scrivibile o eseguibile. Dà la voce 510 della PML4. Dopo `harden`, prima che
/// parta un'app.
pub fn window(pages: &[(u64, bool)]) -> Option<u64> {
    if !window_add(0, pages) {
        return None;
    }
    // SAFETY: un solo core all'avvio; tabelle solo della finestra.
    unsafe {
        let [pdpt, pd, pt] = &mut *addr_of_mut!(WINDOW);
        pd.0[0] = pt as *const Table as u64 | P | W;
        pdpt.0[0] = pd as *const Table as u64 | P | W;
        let e = pdpt as *const Table as u64 | P | W;
        (*addr_of_mut!(PML4)).0[510] = e;
        asm!("mov {0}, cr3", "mov cr3, {0}", out(reg) _, options(nostack));
        Some(e)
    }
}

/// Copia istruzioni scritte dal kernel (`jit::Prog`) in pagine che si possono eseguire e non scrivere, e
/// dà il loro indirizzo: al massimo 2 MB. Solo dal core di avvio, dopo `harden`.
pub fn code(bytes: &[u8]) -> Option<*const u8> {
    if !low4g() {
        return None;
    }
    // SAFETY: tabelle solo di questa funzione. Una pagina nata qui resta al suo posto, quindi nessun
    // core ne ha in cache un'altra; si riscrive solo dopo `uncode`, dalla mappa in identità.
    unsafe {
        let (pt, used) = (&mut (*addr_of_mut!(CODE))[2].0, &mut *addr_of_mut!(CODE_USED));
        let at = used.alloc(bytes.len().div_ceil(4096) as u64, 1)?;
        for (e, part) in pt[at as usize..].iter_mut().zip(bytes.chunks(4096)) {
            if *e == 0 {
                let Some(page) = crate::mem::alloc_pages(0) else {
                    used.free(at);
                    return None;
                };
                *e = page | P;
            }
            // Senza i bit bassi: la CPU ci segna le pagine già usate.
            core::ptr::copy_nonoverlapping(part.as_ptr(), (*e & !0xFFF) as *mut u8, part.len());
        }
        Some((CODE_BASE + at * 4096) as *const u8)
    }
}

/// Restituisce le pagine date da `code`: nessun core le sta eseguendo. Solo dal core di avvio.
pub fn uncode(at: *const u8) {
    // SAFETY: come `code`.
    unsafe { (*addr_of_mut!(CODE_USED)).free((at as u64 - CODE_BASE) / 4096) }
}

/// PAT con la voce 1 = write-combining (PWT=1 sulle pagine la sceglie). Le altre restano come
/// all'accensione. Va scritto uguale su ogni core.
pub fn pat_wc() {
    // SAFETY: MSR IA32_PAT (0x277), presente su ogni x86-64; la voce 1 non è usata da altre mappe.
    unsafe {
        let (lo, hi): (u32, u32);
        asm!("rdmsr", in("ecx") 0x277u32, out("eax") lo, out("edx") hi, options(nomem, nostack));
        asm!("wrmsr", in("ecx") 0x277u32, in("eax") (lo & !0xFF00) | 0x0100, in("edx") hi, options(nomem, nostack));
    }
}

/// Mappa il framebuffer `[base, base+len)` in write-combining, ovunque sia sotto 512 GB: le copie
/// verso lo schermo vanno 10-20 volte più veloci che non in cache disattivata (PC veri). Dopo `harden`.
pub fn map_fb(base: u64, len: u64) -> bool {
    pat_wc();
    map(base, len)
}

/// Mappa registri che stanno sopra 4 GB, ovunque siano, a cache disattivata, e dice dove si vedono.
/// Dopo `harden`, prima di `smp::start`.
pub fn map_mmio(base: u64, len: u64) -> Option<usize> {
    let start = base & !(MB2 - 1);
    let n = (base.checked_add(len)? - start).div_ceil(MB2) as usize;
    // SAFETY: un solo core; tabella del kernel, le voci già date non cambiano.
    unsafe {
        let bits = P | W | PS | PCD | PWT | nx()?;
        let (pd, used) = (&mut (*addr_of_mut!(REGS))[1].0, &mut *addr_of_mut!(REGS_USED));
        let page = |k: usize| start + k as u64 * MB2 | bits;
        // Chi chiede di nuovo la stessa zona riceve lo stesso posto.
        let at = (0..*used).find(|&i| (0..n).all(|k| pd.get(i + k).is_some_and(|e| *e & !(1 << 5 | 1 << 6) == page(k)))).unwrap_or(*used);
        for (k, e) in pd.get_mut(at..at + n)?.iter_mut().enumerate() {
            *e = page(k);
        }
        *used = (*used).max(at + n);
        asm!("mov {0}, cr3", "mov cr3, {0}", out(reg) _, options(nostack));
        Some((REGS_BASE + at as u64 * MB2 + (base - start)) as usize)
    }
}

const PWT: u64 = 1 << 3;
const PCD: u64 = 1 << 4;

/// Mappa `[base, base+len)` a pagine da 2 MB in write-combining, in uno dei due blocchi da 512 GB del
/// kernel (0..512 GB, poi 512..1024 GB).
fn map(base: u64, len: u64) -> bool {
    // SAFETY: un solo core (prima di `smp::start`); tabelle del kernel, identità fisico = virtuale.
    unsafe {
        let Some(nx) = *addr_of_mut!(ACTIVE_NX) else { return false };
        let (start, end) = (base & !(MB2 - 1), base.saturating_add(len));
        if len == 0 || end > 1 << 40 || start >> 39 != (end - 1) >> 39 {
            return false;
        }
        let hi = start >> 39 == 1;
        let pdpt = if hi { &mut *addr_of_mut!(PDPT_HI) } else { &mut *addr_of_mut!(PDPT) };
        if hi && (*addr_of_mut!(PML4)).0[1] & P == 0 {
            (*addr_of_mut!(PML4)).0[1] = pdpt as *const Table as u64 | P | W;
        }
        let fbpd = &mut *addr_of_mut!(FBPD);
        let used = &mut *addr_of_mut!(FBPD_USED);
        let mut a = start;
        while a < end {
            let gb = ((a >> 30) & 511) as usize;
            if pdpt.0[gb] & P == 0 {
                let Some(t) = fbpd.get_mut(*used) else { return false };
                *used += 1;
                pdpt.0[gb] = t as *const Table as u64 | P | W;
            }
            let pd = (pdpt.0[gb] & 0x000F_FFFF_FFFF_F000) as *mut Table;
            let i = ((a >> 21) & 511) as usize;
            if !hi && gb == 0 && i < NPT {
                return false; // dentro l'immagine del kernel
            }
            (*pd).0[i] = a | P | W | PS | PWT | nx;
            a += MB2;
        }
        asm!("mov {0}, cr3", "mov cr3, {0}", out(reg) _, options(nostack));
    }
    true
}

/// Vero dopo `harden`: tutti i primi 4 GB sono mappati (prima solo 0..1 e 3..4 GB dello stage 2).
pub fn low4g() -> bool {
    // SAFETY: scritta una volta da `harden`, prima dei driver.
    unsafe { (*addr_of_mut!(ACTIVE_NX)).is_some() }
}

/// CR3 del kernel (senza zona delle app).
pub fn kernel_cr3() -> u64 {
    addr_of_mut!(PML4) as u64
}
