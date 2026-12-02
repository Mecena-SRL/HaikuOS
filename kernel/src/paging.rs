//! Prova di paginazione in QEMU: identità del kernel (0..4 MiB) più una pagina utente
//! a 0x0040_0000 che punta a uno slot fisico. Accende CR0.PG e verifica che una
//! scrittura utente arrivi allo slot. Non esegue programmi.

use core::arch::asm;
use core::ptr::{addr_of, addr_of_mut, read_volatile, write_volatile};
use haiku_memiso::{self as memiso, Table, PAGE};

const USER_VIRT: u32 = 0x0040_0000;
const IDENTITY_SPAN: u32 = 4 << 20;

static mut PD: Table = Table::new();
static mut PT_KERN: Table = Table::new();
static mut PT_USER: Table = Table::new();

#[repr(C, align(4096))]
struct Slot([u8; 4096]);
static mut SLOT: Slot = Slot([0; 4096]);

/// Accende la paginazione e verifica la mappa utente. `true` se la prova riesce.
pub fn self_test() -> bool {
    // SAFETY: le tabelle sono statiche e usate solo qui, prima di qualsiasi altro codice.
    unsafe {
        let slot = addr_of_mut!(SLOT) as u32;
        if slot % PAGE != 0 || slot + PAGE > IDENTITY_SPAN {
            return false; // lo slot deve stare nella regione identità
        }
        let pk = &mut *addr_of_mut!(PT_KERN);
        for (i, e) in pk.entries.iter_mut().enumerate() {
            *e = (i as u32) * PAGE | 0b011; // presente, scrivibile, solo supervisore
        }
        let pu = &mut *addr_of_mut!(PT_USER);
        if memiso::map_user(pu, USER_VIRT, USER_VIRT, slot, PAGE, true).is_err() {
            return false;
        }
        let pd = &mut *addr_of_mut!(PD);
        pd.entries[0] = addr_of!(PT_KERN) as u32 | 0b011;
        pd.entries[1] = addr_of!(PT_USER) as u32 | 0b111; // utente: serve U/S anche sulla PDE
        let pd_addr = addr_of!(PD) as u32;

        let t: u32;
        asm!(
            "mov cr3, {pd}",
            "mov {t}, cr0",
            "or {t}, 0x80000000",
            "mov cr0, {t}",
            pd = in(reg) pd_addr,
            t = out(reg) t,
            options(nostack),
        );
        let _ = t;

        write_volatile(USER_VIRT as *mut u8, 0x5a);
        read_volatile(slot as *const u8) == 0x5a
    }
}

static PROGRAM: &[u8] = include_bytes!("../../programs/marker/marker.elf");
const PROGRAM_MARK: usize = 0xff0;

/// Carica `programs/marker/marker.elf` nella pagina utente ed esegue la sua entry.
/// Richiede che `self_test` sia riuscito (paginazione attiva).
/// Nota: l'esecuzione avviene a ring 0: è isolamento di indirizzi, non di privilegi.
pub fn run_program() -> bool {
    let Ok(img) = haiku_elfload::parse(PROGRAM) else { return false };
    // SAFETY: lo slot è usato solo qui, a paginazione già attiva; la mappa è quella di self_test.
    unsafe {
        let mem: &mut [u8] = &mut (*addr_of_mut!(SLOT)).0;
        let Ok(entry) = haiku_elfload::load(&img, USER_VIRT as u64, mem) else { return false };
        let f: extern "C" fn() = core::mem::transmute(entry as usize);
        f();
        read_volatile((addr_of!(SLOT) as *const u8).add(PROGRAM_MARK)) == 0x42
    }
}
