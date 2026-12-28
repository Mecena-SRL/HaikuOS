//! Mappa memoria BIOS (E820) lasciata da stage2 a 0x0A00: conteggio, poi voci da 24 byte.
const COUNT: usize = 0x0A00;
const ENTRIES: usize = 0x0A10;

/// Voci della mappa lette (il loader ne copia al massimo 63, fino a 0x1000).
const MAX_ENTRIES: usize = 63;

/// Byte di RAM utilizzabile (tipo 1, voci della mappa BIOS).
pub fn usable() -> u64 {
    let mut usable = 0u64;
    unsafe {
        let n = core::ptr::read_volatile(COUNT as *const u32) as usize;
        for i in 0..n.min(MAX_ENTRIES) {
            let e = ENTRIES + i * 24;
            let len = core::ptr::read_volatile((e + 8) as *const u64);
            let kind = core::ptr::read_volatile((e + 16) as *const u32);
            if kind == 1 {
                usable += len;
            }
        }
    }
    usable
}

/// Ogni pezzo di RAM utilizzabile della mappa BIOS: (inizio, byte).
pub fn each_ram(mut f: impl FnMut(u64, u64)) {
    // SAFETY: mappa lasciata dal loader, in identità.
    unsafe {
        let n = core::ptr::read_volatile(COUNT as *const u32) as usize;
        for e in (0..n.min(MAX_ENTRIES)).map(|i| ENTRIES + i * 24) {
            if core::ptr::read_volatile((e + 16) as *const u32) == 1 {
                f(core::ptr::read_volatile(e as *const u64), core::ptr::read_volatile((e + 8) as *const u64));
            }
        }
    }
}

/// Prima RAM che nessun altro usa: sopra l'heap grande e la riserva dei programmi Linux. Tutta alla
/// memoria unificata (`unimem.rs`). Dopo `init_heap`.
pub fn high_start() -> usize {
    // SAFETY: `end` si scrive una volta, in `init_heap`.
    unsafe { (*core::ptr::addr_of!(FRAMES)).end }
}

/// Allocatore di pagine fisiche: 64K pagine (256 MB), blocchi fino a 2^16 pagine.
type Phys = haiku_memcore::Buddy<1024, 17>;
static mut PHYS: Phys = Phys::new();

extern "C" {
    /// Fine dell'immagine del kernel (testo, dati, bss con heap, stack): dal linker.
    static __stack_top: u8;
}

/// Prima pagina che l'allocatore può dare. Sotto restano, in uso:
/// - 0..1 MB: IVT/BIOS, mappa E820 a 0x0A00, tabelle di pagina attive a 0x1000..0x5000,
///   lo stack di chi avvia (loader sotto 0x8F000, stage 2 sotto 0x90000), memoria video;
/// - 1 MB..`__stack_top`: l'immagine del kernel, heap da 2 MB compreso.
/// Senza questo limite la mappa BIOS li dichiara "utilizzabili" e il primo `alloc_pages`
/// potrebbe restituire la PML4 o il codice del kernel.
fn first_free_page() -> usize {
    let end = core::ptr::addr_of!(__stack_top) as usize;
    end.max(0x10_0000).div_ceil(4096)
}

/// Archivio firmware (modulo GRUB "nvfw"): il loader lo copia a 80 MB e lascia a
/// 0x630 'NVFW', indirizzo e byte. Le sue pagine restano fuori dall'allocatore.
const FW_BASE: usize = 0x0500_0000;
const FW_MAX: usize = 0x00f0_0000;

/// L'archivio firmware, se il loader l'ha lasciato.
pub fn fw_module() -> Option<&'static [u8]> {
    // SAFETY: memoria bassa in identità, scritta solo dal loader (o mai toccata).
    let rd = |o: usize| unsafe { core::ptr::read_volatile(o as *const u32) } as usize;
    let len = rd(0x638);
    let ok = rd(0x630) == 0x5746_564e && rd(0x634) == FW_BASE && len > 0 && len <= FW_MAX;
    // SAFETY: zona copiata dal loader e tolta all'allocatore (`init_phys`): nessuno ci scrive.
    ok.then(|| unsafe { core::slice::from_raw_parts(FW_BASE as *const u8, len) })
}

/// Microcodice (modulo GRUB "ucod", docs/microcode.md): il loader copia l'archivio a 96 MB e lascia a 0x6A0
/// 'UCOD', indirizzo e byte. Lì poi sta il buffer di lavoro dello schermo: `init_heap` lo toglie.
const UC_BASE: usize = 0x0600_0000;
const UC_MAX: usize = 0x0080_0000;

pub fn ucode_module() -> Option<&'static [u8]> {
    // SAFETY: memoria bassa in identità, scritta solo dal loader (o mai toccata).
    let rd = |o: usize| unsafe { core::ptr::read_volatile(o as *const u32) } as usize;
    let len = rd(0x6A8);
    let at = rd(0x6A4);
    let ok = rd(0x6A0) == 0x444f_4355 && (at == UC_BASE || at == FRAMES_BASE) && len > 0 && len <= UC_MAX && ram_covers(at, at + len);
    // SAFETY: zona in identità verificata in RAM, che nessuno usa finché il segno c'è (vedi `settle_ucode`).
    ok.then(|| unsafe { core::slice::from_raw_parts(at as *const u8, len) })
}

/// Il posto dell'archivio del microcodice serve allo schermo. Sulla chiavetta live si sposta dietro l'heap grande
/// (prima di `init_heap`, che ne tiene conto), perché l'installer lo scrive sul disco; altrove non serve più.
fn settle_ucode() {
    let moved = ucode_module().filter(|u| live() && ram_covers(BIG_HEAP, FRAMES_BASE + u.len()));
    // SAFETY: memoria bassa del loader e zona dopo l'heap grande, non ancora data a nessuno; un solo core.
    unsafe {
        if let Some(u) = moved {
            core::ptr::copy_nonoverlapping(u.as_ptr(), FRAMES_BASE as *mut u8, u.len());
            core::ptr::write_volatile(0x6A4 as *mut u32, FRAMES_BASE as u32);
        } else {
            core::ptr::write_volatile(0x6A0 as *mut u32, 0);
        }
    }
}

/// L'aggiornamento scelto, copiato dopo i firmware, da tenere sempre (serve a ogni risveglio): (inizio, fine).
static mut UC_KEEP: (usize, usize) = (0, 0);

/// Copia `u` in un posto suo, allineato a una pagina, e ne dà l'indirizzo. Prima di `init_phys`.
pub fn keep_ucode(u: &[u8]) -> Option<usize> {
    let to = (FW_BASE + fw_module().map_or(0, |m| m.len())).next_multiple_of(4096);
    let end = to + u.len();
    if end > PHYS_TOP || !ram_covers(to, end) {
        return None;
    }
    // SAFETY: RAM oltre i firmware, non ancora data all'allocatore; un solo core.
    unsafe {
        core::ptr::copy_nonoverlapping(u.as_ptr(), to as *mut u8, u.len());
        UC_KEEP = (to, end);
    }
    Some(to)
}

/// Archivio d'installazione (modulo GRUB "inst", solo chiavetta live): il loader lo copia a
/// 132 MB, sopra `PHYS_TOP` e sotto l'heap grande, e lascia a 0x680 'INST', indirizzo e byte.
const IN_BASE: usize = 0x0840_0000;

pub fn inst_module() -> Option<&'static [u8]> {
    // SAFETY: memoria bassa in identità, scritta solo dal loader (o mai toccata).
    let rd = |o: usize| unsafe { core::ptr::read_volatile(o as *const u32) } as usize;
    let len = rd(0x688);
    let ok = rd(0x680) == 0x5453_4e49 && rd(0x684) == IN_BASE && len > 0 && IN_BASE + len <= BIG_HEAP;
    // SAFETY: zona in identità che nessuno usa (vedi `PHYS_TOP` e `BIG_HEAP`), verificata in RAM.
    (ok && ram_covers(IN_BASE, IN_BASE + len)).then(|| unsafe { core::slice::from_raw_parts(IN_BASE as *const u8, len) })
}

/// Avvio dalla chiavetta live (c'è l'archivio d'installazione): niente si scrive sui dischi
/// finché non lo chiede «Installa HaikuOS».
pub fn live() -> bool {
    inst_module().is_some()
}

/// Riempie l'allocatore con le regioni utili della mappa BIOS (pagine da 4 KB), escluse le
/// pagine in uso (vedi `first_free_page`), l'archivio firmware e il microcodice. Solo la RAM sotto 256 MB.
pub fn init_phys() -> usize {
    let mut pages = 0usize;
    let low = first_free_page();
    // Buchi in ordine di indirizzo.
    let holes = [fw_module().map_or((0, 0), |m| (FW_BASE, FW_BASE + m.len())), unsafe { UC_KEEP }].map(|(a, b)| (a / 4096, b.div_ceil(4096)));
    unsafe {
        let n = core::ptr::read_volatile(COUNT as *const u32) as usize;
        let phys = &mut *core::ptr::addr_of_mut!(PHYS);
        for i in 0..n.min(MAX_ENTRIES) {
            let e = ENTRIES + i * 24;
            let base = core::ptr::read_volatile(e as *const u64);
            let len = core::ptr::read_volatile((e + 8) as *const u64);
            let kind = core::ptr::read_volatile((e + 16) as *const u32);
            if kind != 1 {
                continue;
            }
            let first = (base as usize).div_ceil(4096).max(low);
            // Sopra 96 MB: buffer di lavoro del framebuffer e heap grande della scrivania.
            let end = ((base + len) as usize / 4096).min(Phys::PAGES).min(PHYS_TOP / 4096);
            // Tra un buco e l'altro (quello che manca è (0, 0)).
            let mut a = first;
            for (lo, hi) in holes.into_iter().filter(|h| h.1 > 0).chain([(end, end)]) {
                let b = end.min(lo);
                if b > a {
                    phys.release(a, b - a);
                    pages += b - a;
                }
                a = a.max(hi);
            }
        }
    }
    pages
}

/// Lock delle pagine fisiche, condiviso tra i core (spin). Mai preso in un interrupt.
static PHYS_LOCK: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

fn with_phys<R>(f: impl FnOnce(&mut Phys) -> R) -> R {
    use core::sync::atomic::Ordering::{Acquire, Relaxed, Release};
    while PHYS_LOCK.compare_exchange_weak(false, true, Acquire, Relaxed).is_err() {
        core::hint::spin_loop();
    }
    // SAFETY: accesso esclusivo grazie a PHYS_LOCK.
    let r = f(unsafe { &mut *core::ptr::addr_of_mut!(PHYS) });
    PHYS_LOCK.store(false, Release);
    r
}

/// Alloca 2^order pagine fisiche; restituisce l'indirizzo fisico della prima.
pub fn alloc_pages(order: usize) -> Option<u64> {
    with_phys(|p| p.alloc(order).map(|p| (p as u64) << 12))
}

/// Libera 2^order pagine partendo dall'indirizzo fisico `addr` (allineato a 4 KB).
pub fn free_pages(addr: u64, order: usize) {
    with_phys(|p| p.free((addr >> 12) as usize, order));
}

/// Heap del kernel: 2 MB in .bss, gestito da `haiku_memcore::Arena`.
const HEAP_SIZE: usize = 2 << 20;
#[repr(align(16))]
struct HeapMem([u8; HEAP_SIZE]);
static mut HEAP_MEM: HeapMem = HeapMem([0; HEAP_SIZE]);
static mut HEAP: haiku_memcore::Arena = haiku_memcore::Arena::new();

/// Le pagine fisiche date dall'allocatore restano sotto questo limite: da 96 MB in su ci sono
/// il buffer di lavoro del framebuffer (96..129 MB) e l'heap grande (160 MB in su).
const PHYS_TOP: usize = 0x0600_0000;
/// Heap grande della scrivania (compositore, sfondo, miniature): 160 MB da 160 MB,
/// usato solo se la mappa BIOS dichiara quella RAM utilizzabile (QEMU: `-m 512M`).
const BIG_HEAP: usize = 0x0a00_0000;
const BIG_HEAP_SIZE: usize = 160 << 20;

/// True se la RAM tra `a` e `b` è tutta in una voce utilizzabile della mappa BIOS.
fn ram_covers(a: usize, b: usize) -> bool {
    unsafe {
        let n = core::ptr::read_volatile(COUNT as *const u32) as usize;
        (0..n.min(MAX_ENTRIES)).any(|i| {
            let e = ENTRIES + i * 24;
            let base = core::ptr::read_volatile(e as *const u64) as usize;
            let len = core::ptr::read_volatile((e + 8) as *const u64) as usize;
            let kind = core::ptr::read_volatile((e + 16) as *const u32);
            kind == 1 && base <= a && base + len >= b
        })
    }
}

/// Vero se il firmware non tiene niente di suo dove il kernel si mette a indirizzi fissi, da 1 MB all'heap grande.
/// Se no si lavora lo stesso, ma dopo S3 il firmware trova il kernel al posto del proprio codice (OVMF, a 8 MB).
pub fn firmware_intact() -> bool {
    ram_covers(0x10_0000, BIG_HEAP)
}

/// Memoria per le superfici del compositore della scrivania classica (`comp.rs`): la zona
/// dell'heap grande, libera quando l'heap grande non c'è (poca RAM). La misura più grande fra
/// 128, 96, 64, 48 e 32 MB coperta dalla RAM; `None` se nessuna.
pub fn surface_pool() -> Option<(usize, usize)> {
    if big_heap() {
        return None;
    }
    [128usize, 96, 64, 48, 32].iter().map(|mb| mb << 20).find(|&n| ram_covers(BIG_HEAP, BIG_HEAP + n)).map(|n| (BIG_HEAP, n))
}

/// Inizializza il heap globale. Va chiamata una volta, prima di qualsiasi `alloc`.
/// Con abbastanza RAM usa l'heap grande (scrivania a colori), altrimenti i 2 MB in .bss.
pub fn init_heap() {
    settle_ucode();
    unsafe {
        let (start, size) = if ram_covers(BIG_HEAP, BIG_HEAP + BIG_HEAP_SIZE) {
            (BIG_HEAP, BIG_HEAP_SIZE)
        } else {
            (core::ptr::addr_of_mut!(HEAP_MEM) as usize, HEAP_SIZE)
        };
        (*core::ptr::addr_of_mut!(HEAP)).init(start, size);
        HEAP_TOTAL = size;
        // Quanto è lunga la RAM dopo il heap grande, a passi di 1 MB.
        let first = ucode_module().filter(|u| u.as_ptr() as usize == FRAMES_BASE).map_or(FRAMES_BASE, |u| (FRAMES_BASE + u.len()).next_multiple_of(2 << 20));
        let mut end = (1..=736).map(|m| FRAMES_BASE + (m << 20)).take_while(|&e| ram_covers(BIG_HEAP, e)).last().unwrap_or(FRAMES_BASE).max(first);
        // La RAM dopo questa riserva è della memoria unificata (`unimem.rs`): se è poca, le si lascia
        // l'ultimo quarto. Le due zone non si toccano mai.
        let mut above = 0;
        each_ram(|b, n| above += (b + n).saturating_sub(b.max(end as u64)));
        if above < 64 << 20 {
            end -= ((end - first) / 4).next_multiple_of(2 << 20).min(end - first);
        }
        *core::ptr::addr_of_mut!(FRAMES) = Frames { next: first, end, free: 0, count: (end - first) / 4096 };
    }
}

static mut HEAP_TOTAL: usize = 0;

/// Byte occupati nel heap del kernel.
pub fn heap_used() -> usize {
    unsafe { HEAP_TOTAL }.saturating_sub(heap_free())
}

/// True se è attivo l'heap grande.
pub fn big_heap() -> bool {
    ram_covers(BIG_HEAP, BIG_HEAP + BIG_HEAP_SIZE)
}

/// Quanti byte del heap del kernel può chiedere chi ne lascia sempre `KEEP` (`Arena::room`).
pub fn heap_counter() -> &'static core::sync::atomic::AtomicUsize {
    // SAFETY: un atomico in memoria statica, scritto solo come tale.
    unsafe { &*core::ptr::addr_of!(HEAP.room) }
}

/// Byte liberi nel heap del kernel.
pub fn heap_free() -> usize {
    // SAFETY: come sopra.
    unsafe { &*core::ptr::addr_of!(HEAP.free) }.load(core::sync::atomic::Ordering::Relaxed)
}

/// Riserva di pagine da 4 KB per i programmi Linux: la RAM sopra il heap grande, fino a 1 GB (oltre, le
/// tabelle del kernel hanno solo registri). Lista delle libere dentro le pagine stesse, sotto il lock del heap.
struct Frames {
    /// Prima pagina mai data e fine della riserva.
    next: usize,
    end: usize,
    free: usize,
    count: usize,
}
static mut FRAMES: Frames = Frames { next: 0, end: 0, free: 0, count: 0 };
const FRAMES_BASE: usize = BIG_HEAP + BIG_HEAP_SIZE;

impl Frames {
    unsafe fn alloc(&mut self) -> Option<usize> {
        let a = if self.free != 0 {
            let a = self.free;
            // SAFETY: pagina libera, scritta da `dealloc`.
            self.free = unsafe { *(a as *const usize) };
            a
        } else if self.next < self.end {
            self.next += 4096;
            self.next - 4096
        } else {
            return None;
        };
        self.count -= 1;
        Some(a)
    }
}

/// Pagine che i programmi Linux possono ancora prendere: la riserva e quelle che la memoria unificata può
/// prestare o, con poca RAM, metà del heap libero.
pub fn frames_free() -> usize {
    let f = unsafe { &*core::ptr::addr_of!(FRAMES) };
    if f.end != 0 && f.end != FRAMES_BASE { f.count + crate::unimem::spare() } else { heap_free() / 8192 }
}

/// Pagine fuori dalla riserva e in prestito, a meno di una costante: conta solo chi le prende e le rende. `frames_free`
/// no, si muove anche quando la memoria unificata comprime o sposta le sue.
pub fn frames_out() -> usize {
    crate::unimem::lent().wrapping_sub(unsafe { (*core::ptr::addr_of!(FRAMES)).count })
}

struct KHeap;

/// Lock del heap, condiviso tra i core (spin). Vero anche mentre il heap è a metà di
/// un'operazione: il lavoro in interrupt (rete in sottofondo) non deve allocare in quel momento,
/// altrimenti sullo stesso core aspetterebbe sé stesso.
static HEAP_BUSY: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

pub fn heap_busy() -> bool {
    HEAP_BUSY.load(core::sync::atomic::Ordering::Relaxed)
}

fn heap_lock() {
    use core::sync::atomic::Ordering::{Acquire, Relaxed};
    while HEAP_BUSY.compare_exchange_weak(false, true, Acquire, Relaxed).is_err() {
        core::hint::spin_loop();
    }
}

fn heap_unlock() {
    HEAP_BUSY.store(false, core::sync::atomic::Ordering::Release);
}

unsafe impl core::alloc::GlobalAlloc for KHeap {
    unsafe fn alloc(&self, l: core::alloc::Layout) -> *mut u8 {
        heap_lock();
        let heap = unsafe { &mut *core::ptr::addr_of_mut!(HEAP) };
        let page = l.size() == 4096 && l.align() == 4096;
        let mut frame = if page { unsafe { (*core::ptr::addr_of_mut!(FRAMES)).alloc() } } else { None };
        if page && frame.is_none() {
            // La memoria unificata ha il suo lucchetto: mai con questo in mano.
            heap_unlock();
            frame = crate::unimem::lend().map(|p| p as usize);
            heap_lock();
        }
        let p = frame.or_else(|| heap.alloc(l.size(), l.align())).map_or(core::ptr::null_mut(), |a| a as *mut u8);
        heap_unlock();
        p
    }

    unsafe fn dealloc(&self, p: *mut u8, l: core::alloc::Layout) {
        if crate::unimem::unlend(p) {
            return;
        }
        heap_lock();
        let heap = unsafe { &mut *core::ptr::addr_of_mut!(HEAP) };
        let f = unsafe { &mut *core::ptr::addr_of_mut!(FRAMES) };
        if (FRAMES_BASE..f.end).contains(&(p as usize)) {
            unsafe { *(p as *mut usize) = f.free };
            (f.free, f.count) = (p as usize, f.count + 1);
        } else {
            unsafe { heap.dealloc(p as usize, l.size(), l.align()) };
        }
        heap_unlock();
    }

    /// Se le pagine dopo sono libere il blocco cresce dov'è: chi raddoppia una tabella grande non ne tiene due.
    unsafe fn realloc(&self, p: *mut u8, l: core::alloc::Layout, size: usize) -> *mut u8 {
        heap_lock();
        let heap = unsafe { &mut *core::ptr::addr_of_mut!(HEAP) };
        let done = heap.contains(p as usize) && unsafe { heap.resize(p as usize, l.size(), size, l.align()) };
        heap_unlock();
        if done {
            return p;
        }
        // SAFETY: come nella versione di serie.
        unsafe {
            let new = self.alloc(core::alloc::Layout::from_size_align_unchecked(size, l.align()));
            if !new.is_null() {
                core::ptr::copy_nonoverlapping(p, new, size.min(l.size()));
                self.dealloc(p, l);
            }
            new
        }
    }
}

#[global_allocator]
static KALLOC: KHeap = KHeap;

/// Le funzioni che il compilatore chiama da sé per copiare e riempire: le nostre, al posto delle sue.
mod builtins {
    use haiku_memcore::bytes::{cmp, copy, set};

    #[no_mangle]
    unsafe extern "C" fn memcpy(d: *mut u8, s: *const u8, n: usize) -> *mut u8 {
        copy(d, s, n);
        d
    }
    #[no_mangle]
    unsafe extern "C" fn memmove(d: *mut u8, s: *const u8, n: usize) -> *mut u8 {
        copy(d, s, n);
        d
    }
    #[no_mangle]
    unsafe extern "C" fn memset(d: *mut u8, c: i32, n: usize) -> *mut u8 {
        set(d, c as u8, n);
        d
    }
    #[no_mangle]
    unsafe extern "C" fn memcmp(a: *const u8, b: *const u8, n: usize) -> i32 {
        cmp(a, b, n)
    }
    #[no_mangle]
    unsafe extern "C" fn bcmp(a: *const u8, b: *const u8, n: usize) -> i32 {
        cmp(a, b, n)
    }
}
