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

/// Allocatore di pagine fisiche: 64K pagine (256 MB), blocchi fino a 2^16 pagine.
type Phys = haiku_memcore::Buddy<1024, 17>;
static mut PHYS: Phys = Phys::new();

extern "C" {
    /// Fine dell'immagine del kernel (testo, dati, bss con heap, stack): dal linker.
    static __stack_top: u8;
}

/// Prima pagina che l'allocatore può dare. Sotto restano, in uso:
/// - 0..1 MB: IVT/BIOS, mappa E820 a 0x0A00, tabelle di pagina attive a 0x1000..0x5000,
///   stage 2 e il suo stack a 0x90000, memoria video;
/// - 1 MB..`__stack_top`: l'immagine del kernel, heap da 2 MB compreso.
/// Senza questo limite la mappa BIOS li dichiara "utilizzabili" e il primo `alloc_pages`
/// potrebbe restituire la PML4 o il codice del kernel.
fn first_free_page() -> usize {
    let end = core::ptr::addr_of!(__stack_top) as usize;
    end.max(0x10_0000).div_ceil(4096)
}

/// Archivio firmware (modulo GRUB "nvfw", solo ISO): il loader lo copia a 48 MB e lascia a
/// 0x630 'NVFW', indirizzo e byte. Le sue pagine restano fuori dall'allocatore.
const FW_BASE: usize = 0x0300_0000;
const FW_MAX: usize = 0x0040_0000;

/// (indirizzo, byte) dell'archivio firmware, se il loader l'ha lasciato.
pub fn fw_module() -> Option<(usize, usize)> {
    // SAFETY: memoria bassa in identità, scritta solo dal loader (o mai toccata).
    let rd = |o: usize| unsafe { core::ptr::read_volatile(o as *const u32) } as usize;
    let len = rd(0x638);
    (rd(0x630) == 0x5746_564e && rd(0x634) == FW_BASE && len > 0 && len <= FW_MAX).then_some((FW_BASE, len))
}

/// Archivio d'installazione (modulo GRUB "inst", solo chiavetta live): il loader lo copia a
/// 100 MB, sopra `PHYS_TOP` e sotto l'heap grande, e lascia a 0x680 'INST', indirizzo e byte.
pub fn inst_module() -> Option<&'static [u8]> {
    const BASE: usize = 0x0640_0000;
    // SAFETY: memoria bassa in identità, scritta solo dal loader (o mai toccata).
    let rd = |o: usize| unsafe { core::ptr::read_volatile(o as *const u32) } as usize;
    let len = rd(0x688);
    let ok = rd(0x680) == 0x5453_4e49 && rd(0x684) == BASE && len > 0 && len <= 0x0180_0000;
    // SAFETY: zona in identità che nessuno usa (vedi `PHYS_TOP` e `BIG_HEAP`), verificata in RAM.
    (ok && ram_covers(BASE, BASE + len)).then(|| unsafe { core::slice::from_raw_parts(BASE as *const u8, len) })
}

/// Avvio dalla chiavetta live (c'è l'archivio d'installazione): niente si scrive sui dischi
/// finché non lo chiede «Installa HaikuOS».
pub fn live() -> bool {
    inst_module().is_some()
}

/// Riempie l'allocatore con le regioni utili della mappa BIOS (pagine da 4 KB), escluse le
/// pagine in uso (vedi `first_free_page`) e l'archivio firmware. Solo la RAM sotto 256 MB.
pub fn init_phys() -> usize {
    let mut pages = 0usize;
    let low = first_free_page();
    let (hole_lo, hole_hi) = fw_module().map_or((0, 0), |(b, n)| (b / 4096, (b + n).div_ceil(4096)));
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
            // Sopra 64 MB: buffer di lavoro del framebuffer e heap grande della scrivania.
            let end = ((base + len) as usize / 4096).min(Phys::PAGES).min(PHYS_TOP / 4096);
            // Sotto e sopra l'archivio firmware (senza archivio il buco è (0, 0)).
            for (a, b) in [(first, end.min(hole_lo)), (first.max(hole_hi), end)] {
                if b > a {
                    phys.release(a, b - a);
                    pages += b - a;
                }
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

/// Heap del kernel: 2 MB in .bss, gestito da `haiku_memcore::Heap` (first-fit, con fusione).
const HEAP_SIZE: usize = 2 << 20;
#[repr(align(16))]
struct HeapMem([u8; HEAP_SIZE]);
static mut HEAP_MEM: HeapMem = HeapMem([0; HEAP_SIZE]);
static mut HEAP: haiku_memcore::Heap = haiku_memcore::Heap::new();

/// Le pagine fisiche date dall'allocatore restano sotto questo limite: da 64 MB in su ci sono
/// il buffer di lavoro del framebuffer (64..97 MB) e l'heap grande (128 MB in su).
const PHYS_TOP: usize = 0x0400_0000;
/// Heap grande della scrivania (compositore, sfondo, miniature): 160 MB da 128 MB,
/// usato solo se la mappa BIOS dichiara quella RAM utilizzabile (QEMU: `-m 512M`).
const BIG_HEAP: usize = 0x0800_0000;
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
    unsafe {
        let (start, size) = if ram_covers(BIG_HEAP, BIG_HEAP + BIG_HEAP_SIZE) {
            (BIG_HEAP, BIG_HEAP_SIZE)
        } else {
            (core::ptr::addr_of_mut!(HEAP_MEM) as usize, HEAP_SIZE)
        };
        (*core::ptr::addr_of_mut!(HEAP)).init(start, size);
        HEAP_TOTAL = size;
        // Quanto è lunga la RAM dopo il heap grande, a passi di 1 MB.
        let end = (1..=736).map(|m| FRAMES_BASE + (m << 20)).take_while(|&e| ram_covers(BIG_HEAP, e)).last().unwrap_or(FRAMES_BASE);
        (*core::ptr::addr_of_mut!(FRAMES)).add(FRAMES_BASE, end);
    }
}

/// Aggiunge alla riserva dei programmi Linux la RAM sopra 1 GB. Dopo `paging::harden` e `init_heap`. Dà i MB in tutto.
pub fn more_frames() -> usize {
    const MB2: usize = 2 << 20;
    // SAFETY: core 0 all'avvio, nessun programma in corso; le voci della mappa BIOS non cambiano più.
    unsafe {
        let n = core::ptr::read_volatile(COUNT as *const u32) as usize;
        for i in 0..n.min(MAX_ENTRIES) {
            let rd = |o: usize| core::ptr::read_volatile((ENTRIES + i * 24 + o) as *const u64) as usize;
            let (a, b) = (rd(0).max(1 << 30).next_multiple_of(MB2), rd(0).saturating_add(rd(8)).min(1 << 39) & !(MB2 - 1));
            if big_heap() && rd(16) as u32 == 1 && b > a && crate::paging::map_ram(a as u64, (b - a) as u64) {
                (*core::ptr::addr_of_mut!(FRAMES)).add(a, b);
            }
        }
        (*core::ptr::addr_of!(FRAMES)).all / 256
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

/// Byte liberi nel heap del kernel.
pub fn heap_free() -> usize {
    unsafe { (*core::ptr::addr_of!(HEAP)).free_bytes() }
}

/// Riserva di pagine da 4 KB per i programmi Linux e i loro file: tutta la RAM sopra il heap grande. Lista delle
/// libere dentro le pagine stesse, sotto il lock del heap.
struct Frames {
    /// Tratti di RAM mai dati (inizio, fine): si parte dall'ultimo aggiunto. Vuoti in fondo.
    new: [(usize, usize); 8],
    free: usize,
    /// Pagine libere, e in tutto.
    count: usize,
    all: usize,
}
static mut FRAMES: Frames = Frames { new: [(0, 0); 8], free: 0, count: 0, all: 0 };
const FRAMES_BASE: usize = BIG_HEAP + BIG_HEAP_SIZE;

impl Frames {
    fn add(&mut self, a: usize, b: usize) {
        if b > a && self.new[7].1 == 0 {
            self.new.rotate_right(1);
            self.new[0] = (a, b);
            (self.count, self.all) = (self.count + (b - a) / 4096, self.all + (b - a) / 4096);
        }
    }

    unsafe fn alloc(&mut self) -> Option<usize> {
        let a = if self.free != 0 {
            let a = self.free;
            // SAFETY: pagina libera, scritta da `dealloc`.
            self.free = unsafe { *(a as *const usize) };
            a
        } else {
            let (a, b) = self.new[0];
            if b == 0 {
                return None;
            }
            self.new[0].0 += 4096;
            if a + 4096 == b {
                self.new[0] = (0, 0);
                self.new.rotate_left(1);
            }
            a
        };
        self.count -= 1;
        Some(a)
    }
}

/// Pagine che i programmi Linux possono ancora prendere: la riserva o, con poca RAM, metà del heap libero.
pub fn frames_free() -> usize {
    let f = unsafe { &*core::ptr::addr_of!(FRAMES) };
    if f.all != 0 { f.count } else { heap_free() / 8192 }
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
        let frame = if l.size() == 4096 && l.align() == 4096 { unsafe { (*core::ptr::addr_of_mut!(FRAMES)).alloc() } } else { None };
        let p = frame.or_else(|| heap.alloc(l.size(), l.align())).map_or(core::ptr::null_mut(), |a| a as *mut u8);
        heap_unlock();
        p
    }

    unsafe fn dealloc(&self, p: *mut u8, l: core::alloc::Layout) {
        heap_lock();
        let heap = unsafe { &mut *core::ptr::addr_of_mut!(HEAP) };
        let f = unsafe { &mut *core::ptr::addr_of_mut!(FRAMES) };
        // Sopra il heap grande ci sono solo queste.
        if p as usize >= FRAMES_BASE {
            unsafe { *(p as *mut usize) = f.free };
            (f.free, f.count) = (p as usize, f.count + 1);
        } else {
            unsafe { heap.dealloc(p as usize, l.size()) };
        }
        heap_unlock();
    }
}

#[global_allocator]
static KALLOC: KHeap = KHeap;
