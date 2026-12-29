//! Il gestore della macchina virtuale, in ring 3 (docs/macchina-virtuale.md): finge l'hardware
//! (`haiku_vm`), il kernel fa solo entrare e uscire dall'ospite.
#![no_std]
#![no_main]

use core::arch::{asm, x86_64::__cpuid_count};
use core::ptr::addr_of_mut;

use haiku_vm::abi::*;
use haiku_vm::{carica, iso, Casa, Macchina};

fn call(nr: u64, a: u64, b: u64) -> u64 {
    let r;
    // SAFETY: trappola verso il kernel, che salva e rimette tutti gli altri registri.
    unsafe { asm!("int 0x80", inlateout("rax") nr => r, in("rdi") a, in("rsi") b) };
    r
}

/// Un giro dura al massimo tanto: poi la scrivania riprende la parola.
const GIRO_US: u64 = 10_000;

struct Kernel {
    riga: [u8; 160],
    n: usize,
}

impl Kernel {
    fn manda(&mut self) {
        if self.n > 0 {
            call(SCRIVI, self.riga.as_ptr() as u64, self.n as u64);
            self.n = 0;
        }
    }
}

impl Casa for Kernel {
    fn ora_us(&mut self) -> u64 {
        call(ORA_US, 0, 0)
    }
    fn scrive(&mut self, b: u8) {
        if b == b'\r' || !b.is_ascii() {
            return;
        }
        self.riga[self.n] = b;
        self.n += 1;
        if b == b'\n' || self.n == self.riga.len() {
            self.manda();
        }
    }
    fn cpuid(&mut self, foglia: u32, sotto: u32) -> [u32; 4] {
        let r = __cpuid_count(foglia, sotto);
        [r.eax, r.ebx, r.ecx, r.edx]
    }
}

static mut MACCHINA: Macchina = Macchina::new();
static mut STATO: Option<Stato> = None;
static mut KERNEL: Kernel = Kernel { riga: [0; 160], n: 0 };

/// Byte concessi dal kernel.
///
/// # Safety
/// `z` viene dalla concessione.
unsafe fn zona<'a>(z: (u64, u64)) -> &'a mut [u8] {
    core::slice::from_raw_parts_mut(z.0 as *mut u8, z.1 as usize)
}

fn passo(c: &Concessione) -> u64 {
    // SAFETY: un filo solo; le zone sono della concessione.
    let (m, stato, k) = unsafe { (&mut *addr_of_mut!(MACCHINA), &mut *addr_of_mut!(STATO), &mut *addr_of_mut!(KERNEL)) };
    // SAFETY: come sopra.
    let (ram, mut disco): (_, &[u8]) = unsafe { (zona(c.ram), &*zona(c.disco)) };
    if c.op == 0 {
        let avvio = iso::avvio(&mut disco).ok_or("nessun Linux da avviare in questa immagine");
        return match avvio.and_then(|a| carica::linux(ram, &mut disco, &a)) {
            Ok(s) => {
                *stato = Some(s);
                ANCORA
            }
            Err(e) => {
                e.bytes().chain(*b"\n").for_each(|b| k.scrive(if b.is_ascii() { b } else { b'e' }));
                SPENTO
            }
        };
    }
    let Some(s) = stato else { return SPENTO };
    let t = c.tasto;
    if t < SERIALE {
        m.d.tasto(t as u8);
    } else if t < TOPO {
        m.d.digita(t as u8);
    } else if t != u64::MAX {
        m.d.topo(t as u8, (t >> 16) as i8, (t >> 24) as i8);
    }
    let fine = k.ora_us() + GIRO_US;
    loop {
        m.prepara(s, k);
        if call(GIRA, s as *mut Stato as u64, 0) == 0 {
            return SPENTO;
        }
        let guasto = s.uscita == U_GUASTO;
        if let Some(e) = m.esce(s, k, ram, &mut disco) {
            if guasto {
                b"[ospite fermato: guasto]\n".iter().for_each(|&b| k.scrive(b));
            }
            // Il resto di una riga aspetta la sua fine, se l'ospite non si è fermato.
            k.manda();
            return e;
        }
        if k.ora_us() >= fine {
            return ANCORA;
        }
    }
}

#[no_mangle]
pub extern "C" fn _start(c: &Concessione) -> ! {
    call(RITORNA, passo(c), 0);
    loop {}
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
