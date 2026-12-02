//! W^X e NX per il kernel x86-64 (docs/kernel-audit.md, passo 5). Lo stage 2 mappa 0..1 GB e
//! 3..4 GB con pagine da 2 MB tutte scrivibili ed eseguibili. Qui si rifanno le tabelle:
//! l'immagine del kernel a pagine da 4 KB (testo RX, rodata R, dati/bss/stack RW+NX), il resto
//! RW+NX a pagine da 2 MB. CR0.WP fa valere la sola lettura anche in ring 0. Stesse zone mappate
//! di prima (`blkdev::mapped` resta vero), identità fisico = virtuale.
use core::arch::asm;
use core::ptr::addr_of_mut;

const P: u64 = 1;
const W: u64 = 2;
const PS: u64 = 0x80;
const NX: u64 = 1 << 63;
const MB2: u64 = 2 << 20;
/// Pagine da 4 KB per i primi 16 MB: copre l'immagine del kernel (oggi ~10 MB).
const NPT: usize = 8;

#[repr(C, align(4096))]
struct Table([u64; 512]);

const EMPTY: Table = Table([0; 512]);
static mut PML4: Table = EMPTY;
static mut PDPT: Table = EMPTY;
static mut PD0: Table = EMPTY;
static mut PD3: Table = EMPTY;
static mut PT: [Table; NPT] = [EMPTY; NPT];
/// Zona delle app (ring 3): PML4[1], 512 GB, solo nelle tabelle di ogni app. Le tabelle del
/// kernel non la mappano: ogni app ha il suo CR3 (copia del kernel senza bit utente + la sua zona).
const MAX_APPS: usize = haiku_mk::userland::MAX_APPS;
static mut APML4: [Table; MAX_APPS] = [EMPTY; MAX_APPS];
static mut AUPDPT: [Table; MAX_APPS] = [EMPTY; MAX_APPS];
static mut AUPD: [Table; MAX_APPS] = [EMPTY; MAX_APPS];
static mut AUPT: [Table; MAX_APPS] = [EMPTY; MAX_APPS];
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
        return Err("immagine del kernel oltre 16 MB");
    }
    // CPUID 0x80000001, EDX bit 20: NX disponibile.
    let has_nx = unsafe { core::arch::x86_64::__cpuid(0x8000_0001).edx } & (1 << 20) != 0;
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
        pdpt.0[0] = pd0 as *const Table as u64 | P | W;
        pdpt.0[3] = pd3 as *const Table as u64 | P | W;
        pml4.0[0] = pdpt as *const Table as u64 | P | W;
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
    }
    // SAFETY: un solo core.
    unsafe { *addr_of_mut!(ACTIVE_NX) = Some(nx) };
    Ok(has_nx)
}

/// Spazio dell'app `app`: `pages[0]` codice (sola lettura, eseguibile), il resto dati e stack
/// (scrivibili, non eseguibili), da `USER_BASE`. Il kernel resta senza bit utente: il ring 3 non lo
/// tocca. Pagine fisiche = memoria del kernel (identità). Restituisce il CR3 dell'app. Dopo `harden`.
pub fn app_space(app: usize, pages: &[u64]) -> Result<u64, &'static str> {
    // SAFETY: tabelle dell'app `app`, mai in uso mentre si riscrivono (l'app non gira).
    unsafe {
        let nx = (*addr_of_mut!(ACTIVE_NX)).ok_or("W^X non attivo")?;
        if app >= MAX_APPS || pages.is_empty() || pages.len() > 512 || pages.iter().any(|&a| a & 0xfff != 0) {
            return Err("spazio utente non valido");
        }
        let (pml4, updpt, upd, upt) = (
            &mut (*addr_of_mut!(APML4))[app],
            &mut (*addr_of_mut!(AUPDPT))[app],
            &mut (*addr_of_mut!(AUPD))[app],
            &mut (*addr_of_mut!(AUPT))[app],
        );
        upt.0 = [0; 512];
        for (i, &a) in pages.iter().enumerate() {
            upt.0[i] = a | P | U | if i == 0 { 0 } else { W | nx };
        }
        upd.0 = [0; 512];
        upd.0[0] = upt as *const Table as u64 | P | W | U;
        updpt.0 = [0; 512];
        updpt.0[0] = upd as *const Table as u64 | P | W | U;
        pml4.0 = (*addr_of_mut!(PML4)).0;
        pml4.0[1] = updpt as *const Table as u64 | P | W | U;
        Ok(pml4 as *const Table as u64)
    }
}

/// CR3 del kernel (senza zona delle app).
pub fn kernel_cr3() -> u64 {
    addr_of_mut!(PML4) as u64
}
