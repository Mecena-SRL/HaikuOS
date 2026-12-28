//! Caricatore UEFI del kernel ARM64 (`EFI/BOOT/BOOTAA64.EFI`): legge `haikuos/kernel.img` dallo stesso
//! disco, prende il device tree del firmware o lo ricava da ACPI, lascia il firmware e salta al
//! kernel col protocollo d'avvio di Linux. Vedi docs/arm64-avvio.md.
#![no_std]
#![no_main]

extern crate alloc;

use alloc::vec::Vec;
use core::arch::global_asm;
use core::ffi::c_void;
use core::panic::PanicInfo;
use core::ptr::{addr_of, addr_of_mut, null_mut};

use haiku_avvio::acpi::{self, Firmware, Pci, Tables};
use haiku_avvio::fdt::{self, Screen};

type Status = usize;
type Handle = *mut c_void;

/// GUID come sta in memoria.
type Guid = [u8; 16];
const fn guid(a: u32, b: u16, c: u16, d: [u8; 8]) -> Guid {
    let (a, b, c) = (a.to_le_bytes(), b.to_le_bytes(), c.to_le_bytes());
    [a[0], a[1], a[2], a[3], b[0], b[1], c[0], c[1], d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]]
}
const DTB: Guid = guid(0xb1b6_21d5, 0xf19c, 0x41a5, [0x83, 0x0b, 0xd9, 0x15, 0x2c, 0x69, 0xaa, 0xe0]);
const ACPI2: Guid = guid(0x8868_e871, 0xe4f1, 0x11d3, [0xbc, 0x22, 0x00, 0x80, 0xc7, 0x3c, 0x88, 0x81]);
const LOADED_IMAGE: Guid = guid(0x5b1b_31a1, 0x9562, 0x11d2, [0x8e, 0x3f, 0x00, 0xa0, 0xc9, 0x69, 0x72, 0x3b]);
const FILE_SYSTEM: Guid = guid(0x964e_5b22, 0x6459, 0x11d2, [0x8e, 0x39, 0x00, 0xa0, 0xc9, 0x69, 0x72, 0x3b]);
const GRAPHICS: Guid = guid(0x9042_a9de, 0x23dc, 0x4a38, [0x96, 0xfb, 0x7a, 0xde, 0xd0, 0x80, 0x51, 0x6a]);
const ROOT_BRIDGE: Guid = guid(0x2f70_7ebb, 0x4a1a, 0x11d4, [0x9a, 0x38, 0x00, 0x90, 0x27, 0x3f, 0xc1, 0x4d]);

const MB2: u64 = 2 << 20;
const PAGE: u64 = 4096;
/// Il kernel non usa la RAM da qui in su: ci sta la zona delle app (`arm64/src/mmu.rs`, `USER_BASE`).
const TOP: u64 = 0x60_0000_0000;
/// Posto per il device tree, dopo il kernel.
const DT_MAX: usize = 2 << 20;
/// Un kernel più grande di così è un file sbagliato.
const KERNEL_MAX: u64 = 1 << 30;

static mut ST: *const u8 = core::ptr::null();

/// Campo a 64 bit di una struttura del firmware.
unsafe fn field(p: *const u8, off: usize) -> usize {
    (p.add(off) as *const usize).read()
}

fn boot_services() -> *const u8 {
    // SAFETY: tabella di sistema data dal firmware all'ingresso.
    unsafe { field(ST, 96) as *const u8 }
}

/// Chiama la funzione a `off` nella struttura `t`: gli argomenti in più non danno fastidio.
macro_rules! call {
    ($t:expr, $off:expr, ($($ty:ty),*), $($a:expr),*) => {{
        let f: extern "efiapi" fn($($ty),*) -> Status = core::mem::transmute(field($t as *const u8, $off));
        f($($a),*)
    }};
}

fn print(s: &str) {
    // SAFETY: ConOut del firmware (OutputString a 8): solo prima di `leave`.
    unsafe {
        let out = field(ST, 64);
        for c in s.encode_utf16() {
            if c == b'\n' as u16 {
                call!(out, 8, (usize, *const u16), out, [b'\r' as u16, 0].as_ptr());
            }
            call!(out, 8, (usize, *const u16), out, [c, 0].as_ptr());
        }
    }
}

/// Memoria per `Vec`, senza chiedere al firmware: dopo la mappa della memoria non si può più.
struct Bump;
const HEAP: usize = 8 << 20;
#[repr(align(16))]
struct Mem(#[allow(dead_code)] [u8; HEAP]);
static mut MEM: Mem = Mem([0; HEAP]);
static mut NEXT: usize = 0;

// SAFETY: un core solo; i pezzi non si sovrappongono e non si riusano.
unsafe impl core::alloc::GlobalAlloc for Bump {
    unsafe fn alloc(&self, l: core::alloc::Layout) -> *mut u8 {
        let at = (NEXT + l.align() - 1) & !(l.align() - 1);
        if l.align() > 16 || at + l.size() > HEAP {
            return null_mut();
        }
        NEXT = at + l.size();
        (addr_of_mut!(MEM) as *mut u8).add(at)
    }
    unsafe fn dealloc(&self, _: *mut u8, _: core::alloc::Layout) {}
}
#[global_allocator]
static ALLOC: Bump = Bump;

/// Pagine per `size` byte, sotto `TOP`, con l'inizio multiplo di 2 MB.
fn pages(size: u64) -> Option<u64> {
    let mut at = TOP - 1;
    // SAFETY: AllocatePages (40): fino a un indirizzo massimo (1), dati del caricatore (2).
    let r = unsafe { call!(boot_services(), 40, (u32, u32, usize, *mut u64), 1, 2, ((size + MB2).div_ceil(PAGE)) as usize, &mut at) };
    (r == 0).then_some(at.div_ceil(MB2) * MB2)
}

/// Copia il file del kernel in memoria nuova. Restituisce l'indirizzo e quanto occupa col device tree
/// in fondo: (kernel, device tree).
fn load(image: Handle) -> Result<(u64, u64), &'static str> {
    let bs = boot_services();
    // SAFETY: protocolli UEFI, ai posti fissati dalla specifica; puntatori controllati dagli esiti.
    unsafe {
        let (mut li, mut fs): (*const u8, *const u8) = (core::ptr::null(), core::ptr::null());
        if call!(bs, 152, (Handle, *const Guid, *mut *const u8), image, &LOADED_IMAGE, &mut li) != 0 {
            return Err("il firmware non dice da che disco siamo partiti");
        }
        if call!(bs, 152, (usize, *const Guid, *mut *const u8), field(li, 24), &FILE_SYSTEM, &mut fs) != 0 {
            return Err("disco d'avvio senza file system");
        }
        let (mut root, mut file) = (core::ptr::null::<u8>(), core::ptr::null::<u8>());
        if call!(fs, 8, (*const u8, *mut *const u8), fs, &mut root) != 0 {
            return Err("disco d'avvio non leggibile");
        }
        let path: Vec<u16> = "\\haikuos\\kernel.img\0".encode_utf16().collect();
        if call!(root, 8, (*const u8, *mut *const u8, *const u16, u64, u64), root, &mut file, path.as_ptr(), 1, 0) != 0 {
            return Err("manca haikuos/kernel.img");
        }
        // Lunghezza: ci si mette in fondo e si chiede dove si è.
        let mut len = 0u64;
        call!(file, 56, (*const u8, u64), file, u64::MAX);
        call!(file, 48, (*const u8, *mut u64), file, &mut len);
        call!(file, 56, (*const u8, u64), file, 0);
        let read = |to: *mut u8, n: u64| {
            let mut done = 0;
            while done < n {
                let mut k = (n - done) as usize;
                if call!(file, 32, (*const u8, *mut usize, *mut u8), file, &mut k, to.add(done as usize)) != 0 || k == 0 {
                    return false;
                }
                done += k as u64;
            }
            true
        };
        let mut head = [0u8; 64];
        if len < 64 || !read(head.as_mut_ptr(), 64) || head[56..60] != *b"ARM\x64" {
            return Err("haikuos/kernel.img non e' un'immagine ARM64");
        }
        let size = u64::from_le_bytes(head[16..24].try_into().unwrap_or([0; 8]));
        if size < len || size > KERNEL_MAX {
            return Err("haikuos/kernel.img ha un'intestazione sbagliata");
        }
        let dt = size.div_ceil(MB2) * MB2;
        let at = pages(dt + DT_MAX as u64).ok_or("memoria insufficiente")?;
        (at as *mut u8).copy_from_nonoverlapping(head.as_ptr(), 64);
        if !read((at as *mut u8).add(64), len - 64) {
            return Err("haikuos/kernel.img non si legge fino in fondo");
        }
        Ok((at, at + dt))
    }
}

/// Tabella di configurazione del firmware col GUID `g`.
fn config(g: &Guid) -> Option<*const u8> {
    // SAFETY: vettore di (GUID, puntatore) lungo quanto dice la tabella di sistema.
    unsafe {
        let (n, t) = (field(ST, 104), field(ST, 112) as *const u8);
        (0..n).map(|i| t.add(i * 24)).find(|e| *(*e as *const Guid) == *g).map(|e| field(e, 16) as *const u8)
    }
}

/// Il device tree del firmware, se c'è.
fn firmware_dt() -> Option<&'static [u8]> {
    let p = config(&DTB)?;
    // SAFETY: intestazione FDT: firma e lunghezza.
    unsafe {
        let len = u32::from_be((p as *const u32).add(1).read_unaligned()) as usize;
        (u32::from_be((p as *const u32).read_unaligned()) == 0xD00D_FEED && len <= DT_MAX).then(|| core::slice::from_raw_parts(p, len))
    }
}

/// Le tabelle ACPI che servono, dalla XSDT.
fn acpi_tables() -> Tables<'static> {
    let mut t = Tables::default();
    let Some(rsdp) = config(&ACPI2) else { return t };
    // SAFETY: tabelle ACPI, mappate dal firmware; la lunghezza sta a 4 nell'intestazione da 36 byte.
    unsafe {
        let table = |p: *const u8| core::slice::from_raw_parts(p, ((p.add(4) as *const u32).read_unaligned() as usize).clamp(36, 16 << 20));
        let xsdt = (rsdp.add(24) as *const u64).read_unaligned() as *const u8;
        if xsdt.is_null() || !acpi::checksum_ok(table(xsdt)) {
            return t;
        }
        for e in table(xsdt)[36..].chunks_exact(8) {
            let p = u64::from_le_bytes([e[0], e[1], e[2], e[3], e[4], e[5], e[6], e[7]]) as *const u8;
            if !p.is_null() {
                t.add(table(p));
            }
        }
    }
    t
}

/// I protocolli `g` di tutto il firmware.
fn protocols(g: &Guid) -> Vec<*const u8> {
    let bs = boot_services();
    let (mut n, mut h) = (0usize, core::ptr::null::<Handle>());
    // SAFETY: LocateHandleBuffer (312) per protocollo (2), poi HandleProtocol (152) su ognuno.
    unsafe {
        if call!(bs, 312, (u32, *const Guid, usize, *mut usize, *mut *const Handle), 2, g, 0, &mut n, &mut h) != 0 {
            return Vec::new();
        }
        (0..n)
            .filter_map(|i| {
                let mut p = core::ptr::null::<u8>();
                (call!(bs, 152, (Handle, *const Guid, *mut *const u8), *h.add(i), g, &mut p) == 0 && !p.is_null()).then_some(p)
            })
            .collect()
    }
}

/// Lo schermo che il firmware ha acceso, se si può scrivere direttamente e ha 32 bit per punto.
fn screen() -> Option<Screen> {
    protocols(&GRAPHICS).into_iter().find_map(|p| {
        // SAFETY: EFI_GRAPHICS_OUTPUT_PROTOCOL: modo a 24; dentro, descrizione a 8 e memoria a 24 e 32.
        unsafe {
            let mode = field(p, 24) as *const u8;
            if mode.is_null() || field(mode, 8) == 0 {
                return None;
            }
            let info = field(mode, 8) as *const u32;
            let (w, h, format, line) = (info.add(1).read(), info.add(2).read(), info.add(3).read(), info.add(8).read());
            let (base, size) = (field(mode, 24) as u64, field(mode, 32) as u64);
            let s = Screen { base, w, h, stride: line.checked_mul(4)?, rgb: format == 0 };
            // 0 = rosso, verde, blu; 1 = blu, verde, rosso; gli altri non servono o non hanno memoria.
            (format <= 1 && base != 0 && w > 0 && h > 0 && line >= w && s.stride as u64 * h as u64 <= size).then_some(s)
        }
    })
}

/// I bus PCI, con le finestre che il firmware ha dato alle schede.
fn pci() -> Vec<Pci> {
    let one = |p: *const u8| {
        let mut res = core::ptr::null::<u8>();
        // SAFETY: EFI_PCI_ROOT_BRIDGE_IO_PROTOCOL: Configuration a 136, segmento a 144. La lista finisce
        // con un'etichetta diversa da 0x8A.
        unsafe {
            if call!(p, 136, (*const u8, *mut *const u8), p, &mut res) != 0 || res.is_null() {
                return None;
            }
            let mut n = 0;
            while *res.add(n) == 0x8A && n < 4096 {
                n += 3 + (res.add(n + 1) as *const u16).read_unaligned() as usize;
            }
            Some(Pci { segment: field(p, 144) as u32, mem: acpi::windows(core::slice::from_raw_parts(res, n)) })
        }
    };
    protocols(&ROOT_BRIDGE).into_iter().filter_map(one).collect()
}

const MAP: usize = 256 << 10;
#[repr(align(8))]
struct Map(#[allow(dead_code)] [u8; MAP]);
static mut MAPPA: Map = Map([0; MAP]);

/// La mappa della memoria: (chiave per ExitBootServices, zone di RAM libera dopo il firmware).
fn memory() -> Option<(usize, Vec<(u64, u64)>)> {
    let (mut size, mut key, mut step, mut ver) = (MAP, 0usize, 0usize, 0u32);
    // SAFETY: GetMemoryMap (56) in una statica nostra; i descrittori sono lunghi `step`.
    unsafe {
        let m = addr_of_mut!(MAPPA) as *mut u8;
        if call!(boot_services(), 56, (*mut usize, *mut u8, *mut usize, *mut usize, *mut u32), &mut size, m, &mut key, &mut step, &mut ver) != 0 {
            return None;
        }
        let mut d: Vec<(u32, u64, u64)> = (0..size / step.max(1))
            .map(|i| m.add(i * step))
            .map(|d| ((d as *const u32).read(), field(d, 8) as u64, field(d, 24) as u64 * PAGE))
            .collect();
        d.sort_unstable_by_key(|d| d.1);
        let mut v = Vec::new();
        d.iter().filter(|d| acpi::is_ram(d.0)).for_each(|d| acpi::add_ram(&mut v, d.1, d.2));
        Some((key, v))
    }
}

global_asm!(
    ".balign 2048", // il salto sta in poche righe di cache, dentro una pagina
    ".global go", ".global go_end",
    // go(kernel, device tree): spegne MMU e cache al livello in cui ci si trova e salta.
    "go:",
    "mov x9, x0",
    "mov x0, x1",
    "mov x1, xzr", "mov x2, xzr", "mov x3, xzr",
    "mov x11, #0x1005", // M, C, I
    "mrs x10, CurrentEL",
    "cmp x10, #8",
    "b.eq 2f",
    "mrs x10, sctlr_el1", "bic x10, x10, x11", "msr sctlr_el1, x10",
    "isb",
    "tlbi vmalle1",
    "b 3f",
    "2:",
    "mrs x10, sctlr_el2", "bic x10, x10, x11", "msr sctlr_el2, x10",
    "isb",
    "tlbi alle2",
    "3:",
    "dsb sy",
    "ic iallu",
    "dsb sy",
    "isb",
    "br x9",
    "go_end:",
);

extern "C" {
    fn go(kernel: u64, dt: u64) -> !;
    static go_end: u8;
}

/// Porta in memoria (fuori da ogni cache) i byte di `[a, a + len)`: il kernel parte a cache spente.
fn flush(a: u64, len: u64) {
    // SAFETY: solo manutenzione della cache su memoria nostra.
    unsafe {
        let ctr: u64;
        core::arch::asm!("mrs {}, ctr_el0", out(reg) ctr);
        let line = 4u64 << (ctr >> 16 & 0xF);
        let mut p = a / line * line;
        while p < a + len {
            core::arch::asm!("dc civac, {}", in(reg) p);
            p += line;
        }
        core::arch::asm!("dsb sy");
    }
}

fn run(image: Handle) -> Result<core::convert::Infallible, &'static str> {
    let (kernel, dt_at) = load(image)?;
    print("[avvio] kernel letto\n");
    let (ready, tables) = (firmware_dt(), acpi_tables());
    print(if ready.is_some() { "[avvio] device tree dal firmware\n" } else { "[avvio] device tree ricavato da ACPI\n" });
    // Prova generale prima di lasciare il firmware: dopo non si può più dire che cosa non va.
    let mut fw = Firmware { pci: pci(), screen: screen(), ..Default::default() };
    print(if fw.screen.is_some() { "[avvio] schermo del firmware trovato\n" } else { "[avvio] nessuno schermo dal firmware\n" });
    let mut build = |ram: Vec<(u64, u64)>| {
        fw.ram = ram;
        match (ready, &fw.screen) {
            (Some(d), Some(s)) => Some(fdt::extend(d, |f| f.screen(s)).unwrap_or_else(|| d.to_vec())),
            (Some(d), None) => Some(d.to_vec()),
            (None, _) => acpi::device_tree(&tables, &fw),
        }
    };
    let (_, ram) = memory().ok_or("mappa della memoria non leggibile")?;
    build(ram).filter(|d| d.len() <= DT_MAX).ok_or("ne' device tree ne' tabelle ACPI con CPU e GIC")?;
    // Qualcosa può cambiare la mappa tra la lettura e l'uscita: si rilegge e si riprova.
    for _ in 0..8 {
        let Some((key, ram)) = memory() else { continue };
        let Some(dt) = build(ram) else { continue };
        // SAFETY: ExitBootServices (232), poi solo memoria nostra; `dt_at` ha posto per DT_MAX byte.
        unsafe {
            if call!(boot_services(), 232, (Handle, usize), image, key) != 0 {
                continue;
            }
            // Da qui il firmware non c'è più: interrupt chiusi, timer fermi.
            core::arch::asm!("msr daifset, #0xf", "msr cntv_ctl_el0, xzr", "msr cntp_ctl_el0, xzr", "isb");
            (dt_at as *mut u8).copy_from_nonoverlapping(dt.as_ptr(), dt.len());
            flush(kernel, dt_at + dt.len() as u64 - kernel);
            let code = go as *const () as u64;
            flush(code, addr_of!(go_end) as u64 - code);
            go(kernel, dt_at)
        }
    }
    Err("il firmware non lascia il controllo")
}

#[no_mangle]
extern "efiapi" fn efi_main(image: Handle, st: *const u8) -> Status {
    // SAFETY: primo e unico scrittore. Il cane da guardia del firmware (256) spegnerebbe dopo 5 minuti.
    unsafe {
        ST = st;
        call!(boot_services(), 256, (usize, u64, usize, usize), 0, 0, 0, 0);
    }
    print("HaikuOS: caricatore ARM64\n");
    let Err(e) = run(image);
    print("[avvio] ERRORE: ");
    print(e);
    print("\n");
    1 << 63 | 1 // EFI_LOAD_ERROR: il firmware passa alla voce d'avvio dopo
}

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    loop {
        // SAFETY: attesa.
        unsafe { core::arch::asm!("wfi") }
    }
}
