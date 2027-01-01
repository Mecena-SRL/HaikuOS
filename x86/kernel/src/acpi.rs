//! ACPI minimo: tabelle, spegnimento (S5), sospensione (S3) e riavvio. RSDP dal loader Multiboot2 (0x648, anche
//! con UEFI) o cercata nell'area del BIOS (0xE0000-0xFFFFF).
use crate::io::{inw, outb, outw};
use core::arch::{asm, global_asm};

fn rd(a: usize, n: usize) -> &'static [u8] {
    unsafe { core::slice::from_raw_parts(a as *const u8, n) }
}
fn u32at(a: usize) -> usize {
    u32::from_le_bytes(rd(a, 4).try_into().unwrap()) as usize
}

/// Tabella ACPI `sig` (indirizzo fisico, mappato 1:1).
pub fn table(sig: &[u8; 4]) -> Option<usize> {
    tables().find(|h| rd(*h, 4) == sig)
}

/// Tutte le tabelle dell'XSDT (o RSDT), più il DSDT del FADT.
pub fn tables() -> impl Iterator<Item = usize> {
    let from_loader = (rd(0x640, 4) == b"RSDP" && rd(0x648, 8) == b"RSD PTR ").then_some(0x648);
    let rsdp = from_loader.or_else(|| (0xE0000..0x100000).step_by(16).find(|a| rd(*a, 8) == b"RSD PTR "));
    let (t, w) = match rsdp {
        Some(r) => {
            let xsdt = u64::from_le_bytes(rd(r + 24, 8).try_into().unwrap()) as usize;
            if rd(r + 15, 1)[0] >= 2 && xsdt != 0 { (xsdt, 8) } else { (u32at(r + 16), 4) }
        }
        None => (0, 4),
    };
    let n = if t == 0 { 0 } else { (u32at(t + 4) - 36) / w };
    let list = (0..n).map(move |i| t + 36 + i * w).map(move |e| if w == 8 { u32at(e) | u32at(e + 4) << 32 } else { u32at(e) });
    let dsdt = list.clone().find(|h| rd(*h, 4) == b"FACP").map(|f| u32at(f + 40));
    list.chain(dsdt)
}

/// Byte di una tabella intera (intestazione compresa).
pub fn bytes(t: usize) -> &'static [u8] {
    rd(t, u32at(t + 4))
}

/// SLP_TYPa e SLP_TYPb dal pacchetto `name` (`_S3_`, `_S5_`) del DSDT (AML: Name, Package, due interi).
fn sx(dsdt: usize, name: &[u8; 4]) -> Option<(u16, u16)> {
    let d = rd(dsdt, u32at(dsdt + 4));
    let mut p = d.windows(4).position(|w| w == name)? + 4;
    if d.get(p)? != &0x12 {
        return None;
    }
    p += 1 + (d[p + 1] >> 6) as usize + 1 + 1; // PackageOp, PkgLength, NumElements
    let mut int = || {
        p += (d[p] == 0x0A) as usize; // BytePrefix
        p += 1;
        d[p - 1] as u16
    };
    Some((int(), int()))
}

/// Entra nello stato `name`. Torna solo se ACPI manca o rifiuta.
fn sleep(name: &[u8; 4]) {
    let Some(f) = table(b"FACP") else { return };
    let (pm1a, pm1b) = (u32at(f + 64) as u16, u32at(f + 68) as u16);
    let Some((a, b)) = sx(u32at(f + 40), name) else { return };
    unsafe {
        let (smi, on) = (u32at(f + 48) as u16, rd(f + 52, 1)[0]);
        if inw(pm1a) & 1 == 0 && smi != 0 {
            outb(smi, on); // passa da SMM ad ACPI (SCI_EN)
            for _ in 0..1_000_000 {
                if inw(pm1a) & 1 != 0 {
                    break;
                }
            }
        }
        outw(u32at(f + 56) as u16, 1 << 15); // azzera WAK_STS
        asm!("wbinvd", options(nostack));
        outw(pm1a, a << 10 | 1 << 13);
        if pm1b != 0 {
            outw(pm1b, b << 10 | 1 << 13);
        }
    }
    for _ in 0..100_000_000 {
        core::hint::spin_loop(); // la macchina si spegne mentre aspettiamo
    }
}

/// Spegne la macchina (stato S5). Torna solo se ACPI manca o rifiuta.
pub fn poweroff() {
    crate::blkdev::sleep();
    sleep(b"_S5_");
}

/// Pila del core di avvio mentre dorme; il trampolino di smp.rs la riprende al risveglio.
#[no_mangle]
static mut S3_RSP: u64 = 0;

global_asm!(
    // s3_save(entra): salva i registri da conservare e chiama `entra`. 1 = risvegliato, 0 = non dorme.
    ".global s3_save, s3_back",
    "s3_save:",
    "push rbx",
    "push rbp",
    "push r12",
    "push r13",
    "push r14",
    "push r15",
    "push rdi", // pila allineata a 16 per la chiamata
    "cli",
    "mov [rip + S3_RSP], rsp",
    crate::spectre::retpoline_call!("rdi"),
    "xor eax, eax",
    "jmp 2f",
    "s3_back:",
    "mov eax, 1",
    "2: mov qword ptr [rip + S3_RSP], 0",
    "pop rdi",
    "pop r15",
    "pop r14",
    "pop r13",
    "pop r12",
    "pop rbp",
    "pop rbx",
    "ret",
);

extern "C" {
    fn s3_save(enter: extern "C" fn()) -> u32;
}

extern "C" fn enter_s3() {
    sleep(b"_S3_");
}

/// Dove il firmware vuole l'indirizzo del risveglio (FACS), se questo computer sa sospendersi in RAM e poi
/// riaccendere lo schermo.
pub fn can_suspend() -> Option<usize> {
    let f = table(b"FACP")?;
    let x = if u32at(f + 4) >= 140 { u32at(f + 132) | u32at(f + 136) << 32 } else { 0 };
    let facs = if x != 0 { x } else { u32at(f + 36) };
    let wakes = crate::gpus::wakes() && crate::mem::firmware_intact();
    (facs != 0 && rd(facs, 4) == b"FACS" && sx(u32at(f + 40), b"_S3_").is_some() && wakes).then_some(facs)
}

/// Sospende in RAM (S3). Vero dopo il risveglio, falso se non si può (`can_suspend`) o qualcuno rifiuta.
/// Al risveglio si rifanno CPU, seriale, tempo, APIC, core secondari e schermo; gli altri dispositivi no.
pub fn suspend() -> bool {
    // Ciò che il loader ha lasciato in basso (mappa della memoria a 0x0A00, moduli, partizione di avvio): il kernel lo
    // rilegge anche dopo, ma al risveglio il firmware può averci scritto sopra.
    const LOW: (usize, usize) = (0x600, 0xA00);
    // SAFETY: memoria bassa in identità, sotto le tabelle di pagina; i dati del BIOS (0x400..0x600) restano fuori.
    let low = || unsafe { core::slice::from_raw_parts_mut(LOW.0 as *mut u8, LOW.1) };
    let Some(facs) = can_suspend() else { return false };
    // I thread delle app lasciano i core secondari (che si spengono) col contesto salvato.
    // Poi la rete.
    let ready = crate::cpumk::hold() && crate::nic::sleep();
    if !ready {
        crate::nic::start_core(crate::smp::count());
        crate::cpumk::resume();
        return false;
    }
    crate::fusione::sleep();
    if !crate::unimem::sleep() {
        crate::console::puts("[acpi] sospensione rifiutata: la VRAM non si può svuotare\n");
        crate::nic::start_core(crate::smp::count());
        crate::cpumk::resume();
        return false;
    }
    crate::pcie::sleep();
    crate::tbolt::sleep();
    crate::usbhid::sleep();
    crate::wifi::sleep();
    crate::snd::sleep();
    // Dopo unimem, che può ancora scrivere sul disco di scambio. Al risveglio ripartono al primo uso.
    crate::blkdev::sleep();
    crate::gpus::sleep();
    let ps2 = crate::input::sleep();
    crate::smp::arm();
    crate::smp::park();
    // SAFETY: FACS è RAM del firmware; il vettore a 32 bit porta in modo reale al trampolino.
    unsafe {
        ((facs + 12) as *mut u32).write_volatile(0x6000);
        if u32at(facs + 4) >= 32 {
            ((facs + 24) as *mut u64).write_volatile(0);
        }
    }
    let kept = low().to_vec();
    let t = crate::timer::cycles();
    // Il suono ha già lasciato i suoi core: restano al più lavori brevi già cominciati.
    if !crate::smp::settle() || unsafe { s3_save(enter_s3) } == 0 {
        unsafe { asm!("sti", options(nomem, nostack)) };
        crate::pcie::wake(false);
        crate::tbolt::wake();
        crate::gpus::wake();
        crate::snd::wake();
        crate::wifi::wake();
        crate::usbhid::wake();
        crate::unimem::wake();
        crate::nic::start_core(crate::smp::count());
        crate::cpumk::resume();
        return false;
    }
    crate::fpu::init();
    crate::idt::init();
    let spoiled = low() != &kept[..];
    low().copy_from_slice(&kept);
    crate::microcode::wake();
    crate::spectre::cpu_init();
    crate::pstate::cpu_init();
    crate::linux::init();
    crate::kpti::cpu_init(0);
    crate::paging::pat_wc();
    crate::console::init();
    crate::timer::resume(t);
    crate::apic::init();
    crate::smp::hush();
    if spoiled {
        crate::console::puts("[acpi] memoria bassa cambiata dal firmware durante S3: rimessa com'era\n");
    }
    // Prima dei driver: l'IOMMU è spenta, e i loro dispositivi stanno per fare DMA.
    crate::pcie::wake(true);
    crate::tbolt::wake();
    crate::gpus::wake();
    crate::snd::wake();
    crate::usbhid::wake();
    crate::input::wake(ps2);
    crate::i2chid::wake();
    crate::wifi::wake();
    crate::smp::restart();
    crate::unimem::wake();
    crate::nic::start_core(crate::smp::count());
    crate::cpumk::resume();
    true
}

/// Riavvio: reset del chipset (0xCF9), poi controller della tastiera.
pub fn reboot() {
    crate::wifi::halt();
    crate::blkdev::sleep();
    unsafe {
        outb(0xCF9, 0x06);
        outb(0x64, 0xFE);
    }
}

