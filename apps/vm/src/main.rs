//! Il gestore della macchina virtuale, in ring 3 (docs/macchina-virtuale.md): finge l'hardware
//! (`haiku_vm`), il kernel fa solo entrare e uscire dall'ospite.
#![no_std]
#![no_main]

extern crate alloc;

use core::arch::{asm, x86_64::__cpuid_count};
use core::alloc::{GlobalAlloc, Layout};
use core::ptr::addr_of_mut;

use haiku_memcore::heap::Heap;

use haiku_vm::abi::*;
use haiku_vm::rete::{Fuori, Uscita};
use haiku_vm::{carica, iso, Casa, Macchina};

/// La memoria del router finto: connessioni e pacchetti.
struct Mucchio;
static mut HEAP: Heap = Heap::new();
static mut ZONA: [u8; 2 << 20] = [0; 2 << 20];

/// Lo heap del gestore, preparato al primo uso.
///
/// # Safety
/// Un filo solo.
unsafe fn heap() -> &'static mut Heap {
    static mut PRONTO: bool = false;
    let h = &mut *addr_of_mut!(HEAP);
    if !core::mem::replace(&mut *addr_of_mut!(PRONTO), true) {
        h.init(addr_of_mut!(ZONA) as usize, 2 << 20);
    }
    h
}

// SAFETY: un filo solo; `Heap` dà blocchi dentro `ZONA`.
unsafe impl GlobalAlloc for Mucchio {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        heap().alloc(l.size(), l.align()).map_or(core::ptr::null_mut(), |a| a as *mut u8)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        heap().dealloc(p as usize, l.size());
    }
}

#[global_allocator]
static MUCCHIO: Mucchio = Mucchio;

/// Il router finto nasce col primo pacchetto dell'ospite.
static mut USCITA: Option<Uscita> = None;

/// Le connessioni vere: le fa il kernel.
struct Ponte;

impl Fuori for Ponte {
    fn apri(&mut self, ip: [u8; 4], porta: u16) -> Option<u32> {
        let c = call(RETE_APRI, u64::from(u32::from_be_bytes(ip)) | u64::from(porta) << 32, 0);
        (c != NIENTE).then_some(c as u32)
    }
    fn stato(&mut self, c: u32) -> u64 {
        call(RETE_STATO, c.into(), 0)
    }
    fn leggi(&mut self, c: u32, buf: &mut [u8]) -> Option<usize> {
        let n = call(RETE_LEGGI, u64::from(c) | (buf.len() as u64) << 32, buf.as_mut_ptr() as u64);
        (n != NIENTE).then_some(n as usize)
    }
    fn scrivi(&mut self, c: u32, dati: &[u8]) -> usize {
        call(RETE_SCRIVI, u64::from(c) | (dati.len() as u64) << 32, dati.as_ptr() as u64) as usize
    }
    fn fine(&mut self, c: u32) {
        call(RETE_CHIUDI, c.into(), 1);
    }
    fn chiudi(&mut self, c: u32) {
        call(RETE_CHIUDI, c.into(), 0);
    }
    fn risolvi(&mut self, nome: &str) -> Option<[u8; 4]> {
        let ip = call(RETE_NOME, nome.as_ptr() as u64, nome.len() as u64);
        (ip != NIENTE).then(|| (ip as u32).to_be_bytes())
    }
}

/// L'immagine, letta a tratti dal kernel: che stia in memoria o sul disco non importa.
struct Immagine(u64);

impl haiku_vm::Disco for Immagine {
    fn leggi(&mut self, da: u64, buf: &mut [u8]) -> bool {
        if da.checked_add(buf.len() as u64).is_none_or(|f| f > self.0) {
            return false;
        }
        buf.chunks_mut(TRATTO).enumerate().all(|(i, b)| call(DISCO_LEGGI, (da + (i * TRATTO) as u64) | (b.len() as u64) << 40, b.as_mut_ptr() as u64) != 0)
    }
    fn lungo(&self) -> u64 {
        self.0
    }
}

/// Muove la rete: dati dalle connessioni e pacchetti in attesa all'ospite.
fn rete(m: &mut Macchina, ram: &mut [u8], ms: u64) {
    // SAFETY: un filo solo.
    let Some(r) = (unsafe { &mut *addr_of_mut!(USCITA) }) else { return };
    r.giro(ms, &mut Ponte);
    while let Some(irq) = r.per_ospite().and_then(|p| m.scheda.ricevi(ram, p)) {
        m.d.pic.alza(irq);
        r.preso();
    }
}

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
    fn trasmesso(&mut self, pacchetto: &[u8]) {
        let ms = self.ora_us() / 1000;
        // SAFETY: un filo solo.
        let r = unsafe { &mut *addr_of_mut!(USCITA) };
        r.get_or_insert_with(|| Uscita::new(ms)).dal_ospite(pacchetto, ms, &mut Ponte);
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
    let (ram, mut disco) = (unsafe { zona(c.ram) }, Immagine(c.disco));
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
    let mut ora = k.ora_us();
    let fine = ora + GIRO_US;
    let mut rete_a = ora;
    loop {
        // La rete a ogni millisecondo, non a ogni uscita.
        if ora >= rete_a {
            rete(m, ram, ora / 1000);
            rete_a = ora + 1000;
        }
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
        ora = k.ora_us();
        if ora >= fine {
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
