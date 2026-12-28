//! Il `wl` di Broadcom dentro il processo dei driver: il kernel dà la scheda e il file del driver (`dati`),
//! qui si carica in `alto`, si sigilla e si chiama. Op 1: `arg` = produttore << 16 | dispositivo; l'esito è
//! 0 se `wlc_attach` riesce, il suo errore, o `ERR_CARICA`.
#![no_std]
#![no_main]

extern crate alloc;

use alloc::boxed::Box;
use core::alloc::{GlobalAlloc, Layout};
use core::arch::asm;
use core::ptr::{addr_of, addr_of_mut, read_volatile, write_volatile};
use haiku_elfload::rel::load_aligned;
use haiku_memcore::heap::Heap;

#[path = "../../../drv/abi.rs"]
mod abi;
use abi::{Concessione, Zona};

const ERR_CARICA: u64 = 1000;

fn call(nr: u64, a: u64, b: u64) -> u64 {
    let r;
    // SAFETY: trappola verso il kernel, che salva e rimette tutti gli altri registri.
    unsafe { asm!("int 0x80", inlateout("rax") nr => r, in("rdi") a, in("rsi") b, options(nostack)) };
    r
}

fn log(s: &[u8]) {
    call(abi::SCRIVI, s.as_ptr() as u64, s.len() as u64);
}

// Un thread solo.
const ARENA_LEN: usize = 16 << 20;
static mut ARENA: [u8; ARENA_LEN] = [0; ARENA_LEN];
static mut H: Heap = Heap::new();
struct A;
// SAFETY: un thread solo.
unsafe impl GlobalAlloc for A {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        (*addr_of_mut!(H)).alloc(l.size(), l.align()).map_or(core::ptr::null_mut(), |a| a as *mut u8)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        (*addr_of_mut!(H)).dealloc(p as usize, l.size())
    }
}
#[global_allocator]
static GLOBAL: A = A;

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    log(b"[wl] panico\n");
    call(abi::RITORNA, u64::MAX, 0);
    loop {}
}

/// La scheda concessa, vista da `wlhost`.
struct Scheda {
    bar: [Zona; 6],
    dma: Zona,
    /// Byte della memoria DMA già dati (non tornano indietro: si riusa al prossimo avvio).
    usati: usize,
}

impl Scheda {
    /// L'indirizzo, se l'accesso sta in una BAR concessa: il resto non si tocca.
    fn registro(&self, addr: usize, size: u32) -> Option<usize> {
        let (a, n) = (addr as u64, size as u64);
        self.bar.iter().any(|z| a >= z.va && a + n <= z.va + z.len && a % n == 0).then_some(addr)
    }
}

impl haiku_wlhost::Dev for Scheda {
    fn cfg_read(&mut self, off: u32, size: u32) -> u32 {
        let v = call(abi::CFG_LEGGI, off as u64, 0) as u32 >> (8 * (off & 3));
        v & (u32::MAX >> (32 - 8 * size.clamp(1, 4)))
    }
    fn cfg_write(&mut self, off: u32, size: u32, val: u32) {
        let v = if size >= 4 {
            val
        } else {
            let (s, m) = (8 * (off & 3), u32::MAX >> (32 - 8 * size.max(1)));
            (call(abi::CFG_LEGGI, off as u64, 0) as u32 & !(m << s)) | (val & m) << s
        };
        call(abi::CFG_SCRIVI, off as u64, v as u64);
    }
    fn read(&mut self, addr: usize, size: u32) -> u32 {
        let Some(a) = self.registro(addr, size) else { return u32::MAX };
        // SAFETY: dentro una BAR mappata, allineato.
        unsafe {
            match size {
                1 => read_volatile(a as *const u8) as u32,
                2 => read_volatile(a as *const u16) as u32,
                _ => read_volatile(a as *const u32),
            }
        }
    }
    fn write(&mut self, addr: usize, size: u32, val: u32) {
        let Some(a) = self.registro(addr, size) else { return };
        // SAFETY: come sopra.
        unsafe {
            match size {
                1 => write_volatile(a as *mut u8, val as u8),
                2 => write_volatile(a as *mut u16, val as u16),
                _ => write_volatile(a as *mut u32, val),
            }
        }
    }
    fn map(&mut self, pa: u64, len: u32) -> usize {
        self.bar.iter().find(|z| pa >= z.pa && pa + len as u64 <= z.pa + z.len).map_or(0, |z| (z.va + pa - z.pa) as usize)
    }
    fn dma_alloc(&mut self, len: usize) -> Option<(*mut u8, u64)> {
        let at = self.usati;
        let end = at.checked_add(len.checked_next_multiple_of(4096)?).filter(|&e| e as u64 <= self.dma.len)?;
        self.usati = end;
        Some(((self.dma.va + at as u64) as *mut u8, self.dma.pa + at as u64))
    }
    fn dma_free(&mut self, _: *mut u8, _: usize) {}
    fn dma_map(&mut self, va: *mut u8, len: usize, _: bool) -> u64 {
        // Solo memoria già DMA. I pacchetti stanno ancora nell'heap: serviranno quando si trasmette.
        let a = va as u64;
        (a >= self.dma.va && a + len as u64 <= self.dma.va + self.dma.len).then(|| self.dma.pa + a - self.dma.va).unwrap_or(0)
    }
    fn dma_unmap(&mut self, _: u64, _: usize, _: bool) {}
    fn now_us(&mut self) -> u64 {
        call(abi::ORA_US, 0, 0)
    }
    fn log(&mut self, text: &[u8]) {
        log(text);
    }
}

type Attach = unsafe extern "C" fn(usize, u16, u16, u32, bool, usize, usize, u32, usize, *mut u32) -> usize;

fn attach(c: &Concessione) -> Option<u64> {
    let (vendor, device) = ((c.arg >> 16) as u16, c.arg as u16);
    if c.dati.len == 0 || c.bar[0].len == 0 {
        return None;
    }
    // SAFETY: le zone sono mappate dal kernel, `dati` in lettura e `alto` in scrittura.
    let (obj, mem) = unsafe {
        (core::slice::from_raw_parts(c.dati.va as *const u8, c.dati.len as usize), core::slice::from_raw_parts_mut(c.alto.va as *mut u8, c.alto.len as usize))
    };
    haiku_wlhost::attach(Box::new(Scheda { bar: c.bar, dma: c.dma, usati: 0 }));
    let l = match load_aligned(obj, c.alto.va, mem, 2 << 20, haiku_wlhost::import) {
        Ok(l) => l,
        Err(e) => {
            log(alloc::format!("[wl] non si carica: {e:?}, {} byte\n", obj.len()).as_bytes());
            return None;
        }
    };
    let entry = l.symbol("wlc_attach")?;
    if call(abi::SIGILLA, l.code.end as u64, (l.rw.start - l.code.end) as u64) != 1 {
        return None;
    }
    log(b"[wl] driver caricato e sigillato\n");
    let mut err = 0;
    // SAFETY: il codice è caricato, legato e ora eseguibile; la firma è quella di `wlc_pub.h`.
    let wlc = unsafe {
        let f: Attach = core::mem::transmute(entry as usize);
        f(1, vendor, device, 0, false, 1, c.bar[0].va as usize, 1, 0, &mut err)
    };
    Some(if wlc == 0 { (err as u64).max(1) } else { 0 })
}

#[no_mangle]
pub extern "C" fn _start(c: &Concessione) -> ! {
    static mut PRONTO: bool = false;
    // SAFETY: un thread solo; l'arena si prepara una volta.
    unsafe {
        if !*addr_of!(PRONTO) {
            (*addr_of_mut!(H)).init(addr_of!(ARENA) as usize, ARENA_LEN);
            *addr_of_mut!(PRONTO) = true;
        }
    }
    let esito = if c.op == 1 { attach(c).unwrap_or(ERR_CARICA) } else { u64::MAX };
    call(abi::RITORNA, esito, 0);
    loop {}
}
