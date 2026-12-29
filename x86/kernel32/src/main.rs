//! Kernel x86 a 32 bit (i686) di HaikuOS, primo passo: paging PAE con NX (W^X come il 64 bit),
//! seriale COM1 e scritta sul framebuffer dato da GRUB. Lo avvia `x86/boot/loader.asm`
//! sulle CPU senza long mode ma con PAE, NX e SSE2 (docs/architecture.md §8, punto 7).
#![no_std]
#![no_main]

#[macro_use]
mod console {
    macro_rules! kprintln {
        ($s:expr) => {{
            $crate::console::puts($s);
            $crate::console::puts("\n");
        }};
    }
    pub fn puts(s: &str) {
        for part in s.split_inclusive('\n') {
            crate::serial(part.strip_suffix('\n').unwrap_or(part));
            if part.ends_with('\n') {
                crate::serial("\r\n");
            }
        }
    }
    pub fn put_dec(n: u32) {
        crate::serial(crate::dec(n, &mut [0; 10]));
    }
}
mod idt;
mod mem;
mod paging;
mod user;
mod desk;
mod disco;
mod install;
#[path = "../../kernel/src/ata.rs"]
#[allow(dead_code)]
mod ata;
#[path = "../../kernel/src/atadisk.rs"]
mod atadisk;
#[path = "../../kernel/src/carta.rs"]
mod carta;
#[path = "../../kernel/src/ahci.rs"]
#[allow(dead_code)]
mod ahci;
#[path = "../../kernel/src/pci.rs"]
#[allow(dead_code)]
mod pci;
mod blkdev;
mod nic;
#[path = "../../kernel/src/snd.rs"]
#[allow(dead_code)]
mod snd;
#[path = "../../kernel/src/sndpci.rs"]
mod sndpci;
mod sndhw;
#[path = "../../kernel/src/synth.rs"]
#[allow(dead_code)]
mod synth;
// Il suono chiede i core in più: a 32 bit ce n'è uno, e il lavoro lo fa chi chiama.
mod smp {
    pub struct Pool;
    pub static POOL: Pool = Pool;
    impl Pool {
        pub fn submit(&self, _: usize, _: fn(usize) -> usize, _: usize) -> bool {
            false
        }
        pub fn take(&self, _: usize) -> Option<usize> {
            None
        }
        pub fn busy(&self, _: usize) -> bool {
            false
        }
    }
    pub fn online(_: usize) -> bool {
        false
    }
    pub fn wake_one(_: u32) {}
    pub fn slice_timer(_: u32) {}
}
mod cpumk {
    pub fn lend(_: usize, _: bool) {}
}
mod libc;
#[path = "../../kernel/src/e1000.rs"]
#[allow(dead_code)]
mod e1000;
#[path = "../../kernel/src/nicpci.rs"]
#[allow(dead_code)]
mod nicpci;
#[path = "../../kernel/src/netio.rs"]
#[allow(dead_code)]
mod netio;
#[path = "../../kernel/src/tlsio.rs"]
mod tlsio;
// Ciò che `netio` chiede e a 32 bit non c'è ancora: Wi-Fi, VPN, misure.
mod wifi {
    pub fn settle(_: usize) {}
    pub fn present(_: (u16, u16)) -> bool {
        false
    }
}
/// Nessun driver gira su una pila sua.
mod fibra {
    pub fn pass(_: u64) {}
}
mod vpn {
    use haiku_router::fuse::Prefer;
    pub fn dns() -> Option<usize> {
        None
    }
    pub fn porta(_: [u8; 4]) -> bool {
        false
    }
    pub fn via(_: Prefer, _: [u8; 4]) -> Option<usize> {
        None
    }
}
mod misure {
    pub const RETE: usize = 0;
    pub fn qui(_: usize) {}
}
#[path = "../../kernel/src/rng.rs"]
mod rng;
mod timer {
    /// Contatore dei cicli, per `rng`.
    pub fn cycles() -> u64 {
        // SAFETY: ogni CPU con SSE2 ha RDTSC.
        unsafe { core::arch::x86::_rdtsc() }
    }

    /// Microsecondi dall'avvio, a passi di 10 ms: basta per le scadenze dei dischi.
    pub fn now_us() -> u64 {
        crate::idt::ticks() as u64 * 10_000
    }
    pub fn now_ns() -> u64 {
        now_us() * 1000
    }
}
#[path = "../../kernel/src/io.rs"]
#[allow(dead_code)]
mod io;
#[path = "../../kernel/src/rtc.rs"]
#[allow(dead_code)]
mod rtc;
#[path = "../../kernel/src/mouse.rs"]
#[allow(dead_code)]
mod mouse;
#[path = "../../kernel/src/e820.rs"]
mod e820;
#[path = "../../kernel/src/font.rs"]
mod font;

extern crate alloc;

use core::arch::{asm, global_asm};
use core::sync::atomic::Ordering::Relaxed;

// Il loader salta qui in modo protetto, paging spento, segmenti piatti.
// Azzera la BSS (non è nel file), accende SSE (il codice per pentium4 lo usa), chiama kmain.
global_asm!(
    ".section .text.boot, \"ax\"",
    ".global _start",
    "_start:",
    "cli",
    "lea esp, [__stack_top]",
    "lea edi, [__bss_start]",
    "lea ecx, [__bss_end]",
    "sub ecx, edi",
    "xor eax, eax",
    "cld",
    "rep stosb",
    "mov eax, cr0",
    "and eax, 0xFFFFFFFB", // EM = 0
    "or eax, 2",           // MP = 1
    "mov cr0, eax",
    "mov eax, cr4",
    "or eax, 0x600", // OSFXSR + OSXMMEXCPT
    "mov cr4, eax",
    "call {kmain}",
    "2: hlt",
    "jmp 2b",
    kmain = sym kmain,
);

fn outb(port: u16, v: u8) {
    unsafe { asm!("out dx, al", in("dx") port, in("al") v, options(nomem, nostack)) }
}
fn inb(port: u16) -> u8 {
    let v: u8;
    unsafe { asm!("in al, dx", out("al") v, in("dx") port, options(nomem, nostack)) }
    v
}

fn serial(s: &str) {
    for b in s.bytes() {
        while inb(0x3FD) & 0x20 == 0 {}
        outb(0x3F8, b);
    }
}

/// Numero in decimale senza allocare.
fn dec(mut n: u32, buf: &mut [u8; 10]) -> &str {
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    core::str::from_utf8(&buf[i..]).unwrap_or("?")
}

fn hex(n: u32) {
    let mut b = [0u8; 8];
    for (i, c) in b.iter_mut().enumerate() {
        *c = b"0123456789abcdef"[(n >> (28 - 4 * i) & 15) as usize];
    }
    serial(core::str::from_utf8(&b).unwrap_or("?"));
}

/// Prove d'avvio: le eccezioni tornano, W^X e pagina 0 tengono, il heap dà memoria.
fn selftest() {
    use idt::Access::{Exec, Read, Write};
    unsafe { asm!("int3") };
    static DATA: [u8; 1] = [0xC3]; // ret
    if idt::faults(0x10_0000, Write) && idt::faults(0, Read) && idt::faults(DATA.as_ptr() as u32, Exec) && !idt::faults(0x10_0000, Read) {
        serial("[ok] eccezioni: codice non scrivibile, dati non eseguibili, pagina 0 assente\r\n");
    }
    let v: alloc::vec::Vec<u32> = (0..1_000_000).collect();
    if v.iter().sum::<u32>() == 1_783_293_664 {
        serial("[ok] heap\r\n");
    }
}

/// Framebuffer lineare a 32 bit scritto dal loader a 0x600 (stesso formato di x86/kernel/src/fb.rs).
struct Fb {
    base: *mut u32,
    w: usize,
    h: usize,
    pitch: usize, // in pixel
}

impl Fb {
    fn from_loader() -> Option<Fb> {
        let r = |o: usize| unsafe { core::ptr::read_volatile((0x600 + o) as *const u32) };
        // magic VBE, tipo RGB, 32 bit, sotto i 4 GB (la mappa in identità arriva a 4 GB)
        let ok = r(0) == 0x5642_4531 && unsafe { *(0x622 as *const u8) } == 1 && r(0x18) == 32 && r(0x24) == 0;
        ok.then(|| Fb { base: r(8) as *mut u32, w: r(0xC) as usize, h: r(0x10) as usize, pitch: r(0x14) as usize / 4 })
    }

    fn rect(&self, x: usize, y: usize, w: usize, h: usize, c: u32) {
        for yy in y..(y + h).min(self.h) {
            for xx in x..(x + w).min(self.w) {
                unsafe { self.base.add(yy * self.pitch + xx).write_volatile(c) }
            }
        }
    }

    fn text(&self, mut x: usize, y: usize, s: &str, scale: usize, c: u32) {
        for ch in s.bytes() {
            for (row, bits) in font::glyph(ch).iter().enumerate() {
                for col in 0..font::GLYPH_W {
                    if bits & (0x10 >> col) != 0 {
                        self.rect(x + col * scale, y + row * scale, scale, scale, c);
                    }
                }
            }
            x += font::ADVANCE * scale;
        }
    }
}

const TITLE: &str = "HaikuOS 0.1 - kernel i686 (PAE + NX)";

#[no_mangle]
extern "C" fn kmain() -> ! {
    outb(0x3F9, 0); // COM1: niente interruzioni
    serial("HaikuOS 0.1 - kernel i686 avviato in modo protetto\r\n");
    idt::init();
    let fb = Fb::from_loader(); // info a 0x600 e mappa memoria a 0x0A00: pagina 0, assente dopo il paging
    // SAFETY: come sopra, ciò che il loader ha lasciato in memoria bassa.
    let inst = unsafe { install::Live::read() };
    let live = inst.is_some();
    // Sulla chiavetta i moduli stanno sotto i 160 MB: il heap sta sopra, se la RAM c'è.
    let (mb, kept) = mem::init(if live { 160 << 20 } else { 0 });
    let inst = inst.filter(|_| kept);
    paging::init();
    serial("[ok] paging PAE con NX: testo RX, dati RW+NX, pagina 0 assente\r\n");
    let mut n = [0u8; 10];
    serial("[ok] memoria libera MB ");
    serial(dec(mb as u32, &mut n));
    serial("\r\n");
    selftest();
    let screen = match fb {
        Some(fb) => {
            fb.rect(0, 0, fb.w, fb.h, 0x0010_1820);
            let s = (fb.w / 480).max(1);
            fb.text(16 * s, 16 * s, TITLE, s * 2, 0x00F0_F0F0);
            fb.text(16 * s, 40 * s, "CPU a 32 bit con PAE e NX, W^X attivo", s, 0x0080_C0FF);
            let (mut a, mut b) = ([0u8; 10], [0u8; 10]);
            serial("[ok] framebuffer ");
            serial(dec(fb.w as u32, &mut a));
            serial("x");
            serial(dec(fb.h as u32, &mut b));
            serial("\r\n");
            Some(fb)
        }
        None => {
            // modo testo VGA (BIOS senza framebuffer grafico)
            for (i, b) in TITLE.bytes().enumerate() {
                unsafe { ((0xB8000 + i * 2) as *mut u16).write_volatile(0x1F00 | b as u16) }
            }
            serial("[ok] schermo VGA testo\r\n");
            None
        }
    };
    // Il nucleo comune: le stesse quote del monolite a 64 bit.
    let total = haiku_mk::ledger::Res { cpu_threads: 1, gpu_pct: 100, ram_kb: (mb as u32) << 10, vram_kb: 0 };
    if haiku_mk::ledger::selftest(total) {
        serial("[ok] monolite: quote, riserva 10%, revoca\r\n");
    }
    unsafe { asm!("sti") };
    while idt::TICKS.load(Relaxed) < 10 {
        unsafe { asm!("hlt") };
    }
    serial("[ok] timer 100 Hz\r\n");
    user::selftest(total);
    let salva = disco::init(live);
    serial("pronto\r\n");
    match screen {
        Some(fb) => desk::run(fb, salva, inst),
        None => loop {
            unsafe { asm!("hlt") };
        },
    }
}

fn hex_line(what: &str, n: u32) {
    serial(what);
    hex(n);
    serial("\r\n");
}

// `alloc` e `core` già pronti nominano lo srotolamento, che con `panic = abort` non avviene mai.
#[no_mangle]
extern "C" fn rust_eh_personality() {}
#[no_mangle]
extern "C" fn _Unwind_Resume() -> ! {
    loop {}
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    serial("PANIC kernel i686\r\n");
    loop {
        unsafe { asm!("cli; hlt", options(nomem, nostack)) }
    }
}

// Senza libc: le funzioni di memoria che il compilatore può chiamare.
#[no_mangle]
unsafe extern "C" fn memcpy(d: *mut u8, s: *const u8, n: usize) -> *mut u8 {
    // esi è riservato da LLVM su i686: si scambia con un registro libero.
    asm!("xchg esi, {s}", "rep movsb", "xchg esi, {s}", s = inout(reg) s => _,
         inout("edi") d => _, inout("ecx") n => _, options(nostack));
    d
}
#[no_mangle]
unsafe extern "C" fn memmove(d: *mut u8, s: *const u8, n: usize) -> *mut u8 {
    if (d as usize) <= (s as usize) || (d as usize) >= (s as usize) + n {
        return memcpy(d, s, n);
    }
    asm!("xchg esi, {s}", "std", "rep movsb", "cld", "xchg esi, {s}", s = inout(reg) s.add(n - 1) => _,
         inout("edi") d.add(n - 1) => _, inout("ecx") n => _, options(nostack));
    d
}
#[no_mangle]
unsafe extern "C" fn memset(d: *mut u8, c: i32, n: usize) -> *mut u8 {
    asm!("rep stosb", inout("edi") d => _, inout("ecx") n => _, in("al") c as u8, options(nostack));
    d
}
#[no_mangle]
unsafe extern "C" fn memcmp(a: *const u8, b: *const u8, n: usize) -> i32 {
    for i in 0..n {
        let (x, y) = (*a.add(i), *b.add(i));
        if x != y {
            return x as i32 - y as i32;
        }
    }
    0
}
#[no_mangle]
unsafe extern "C" fn bcmp(a: *const u8, b: *const u8, n: usize) -> i32 {
    memcmp(a, b, n)
}
