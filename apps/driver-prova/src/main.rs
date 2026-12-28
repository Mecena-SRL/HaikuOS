//! Driver di prova del processo isolato: il dispositivo `edu` di QEMU (1234:11e8). Op 1: registri,
//! configurazione PCI e DMA avanti e indietro, un bit per prova. Op 2: legge fuori dal suo spazio e
//! dev'essere fermato. Op 3: DMA dalla scheda a `arg`, fuori dalla sua memoria: l'IOMMU deve fermarlo.
#![no_std]
#![no_main]

use core::arch::asm;
use core::ptr::{read_volatile, write_volatile};

#[path = "../../../drv/abi.rs"]
mod abi;

fn call(nr: u64, a: u64, b: u64) -> u64 {
    let r;
    // SAFETY: trappola verso il kernel, che salva e rimette tutti gli altri registri.
    unsafe { asm!("int 0x80", inlateout("rax") nr => r, in("rdi") a, in("rsi") b, options(nostack)) };
    r
}

fn prova(c: &abi::Concessione) -> u64 {
    let bar = c.bar[0].va as usize;
    let r32 = |o: usize| unsafe { read_volatile((bar + o) as *const u32) };
    let w64 = |o: usize, v: u64| unsafe { write_volatile((bar + o) as *mut u64, v) };
    let mut ok = 0;
    // SAFETY (tutto): BAR0 e la memoria DMA sono mappate dal kernel.
    unsafe {
        if r32(0) & 0xffff == 0x00ed {
            write_volatile((bar + 4) as *mut u32, 0x1234);
            ok |= (r32(4) == !0x1234) as u64;
        }
        ok |= ((call(abi::CFG_LEGGI, 0, 0) == 0x11e8_1234) as u64) << 1;
        // Spostare una BAR è vietato.
        ok |= ((call(abi::CFG_SCRIVI, 0x10, 0) == 0) as u64) << 2;
        let ram = c.dma.va as *mut u32;
        for i in 0..64 {
            write_volatile(ram.add(i), 0xabcd_0000 + i as u32);
        }
        // Memoria -> scheda, poi scheda -> un altro punto della memoria. 0x40000 è il suo buffer.
        for (src, dst, cmd) in [(c.dma.pa, 0x40000, 1), (0x40000, c.dma.pa + 4096, 3)] {
            w64(0x80, src);
            w64(0x88, dst);
            w64(0x90, 256);
            w64(0x98, cmd);
            let t = call(abi::ORA_US, 0, 0);
            while read_volatile((bar + 0x98) as *const u32) & 1 != 0 && call(abi::ORA_US, 0, 0) - t < 500_000 {}
        }
        ok |= (((0..64).all(|i| read_volatile(ram.add(1024 + i)) == 0xabcd_0000 + i as u32)) as u64) << 3;
    }
    ok
}

#[no_mangle]
pub extern "C" fn _start(c: &abi::Concessione) -> ! {
    let esito = if c.op == 3 {
        let bar = c.bar[0].va as usize;
        // SAFETY: registri della scheda.
        unsafe {
            for (o, v) in [(0x80, 0x40000), (0x88, c.arg), (0x90, 64), (0x98, 3)] {
                write_volatile((bar + o) as *mut u64, v);
            }
            let t = call(abi::ORA_US, 0, 0);
            while read_volatile((bar + 0x98) as *const u32) & 1 != 0 && call(abi::ORA_US, 0, 0) - t < 500_000 {}
        }
        0
    } else if c.op == 2 {
        // SAFETY: indirizzo del kernel: il guasto è la prova.
        unsafe { read_volatile(0x10_0000 as *const u64) }
    } else {
        prova(c)
    };
    call(abi::RITORNA, esito, 0);
    loop {}
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
