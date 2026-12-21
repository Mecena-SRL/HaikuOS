//! Campanello tra core: driver `eco` sul core 1, monolite sul core 0, coda condivisa `mk::ring`.
//! Misura l'andata e ritorno in tre modi: driver sempre a vuoto (polling, core al 100%), driver che
//! dorme subito (`hlt` + IPI), adattivo (gira a vuoto un poco, poi dorme; IPI solo se dorme).
//! Valori di QEMU senza KVM: **da verificare** su hardware vero.

use core::arch::asm;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering::*};

use haiku_mk::ring::{Link, Rx, Tx};

use crate::{smp, timer};

const N: usize = 2000;
static mut LINK: Link<16> = Link::new();
static mut DRV: Option<(Rx<'static, 16>, Tx<'static, 16>)> = None;
/// Giri a vuoto prima di dormire (`usize::MAX` = mai, 0 = subito).
static SPIN: AtomicUsize = AtomicUsize::new(0);
/// Il driver dorme: il monolite manda l'IPI solo in questo caso.
static ASLEEP: AtomicBool = AtomicBool::new(false);
/// Giri a vuoto del modo adattivo: circa qualche microsecondo. **da verificare** su hardware.
const ADAPT: usize = 2000;

/// Lavoro del core 1: risponde a `n` richieste, poi restituisce il driver.
fn eco(arg: usize) -> usize {
    let n = arg & 0xFFFF_FFFF;
    // SAFETY: il monolite non tocca `DRV` mentre il lavoro gira; lo riprende dopo `take`.
    let (rx, tx) = unsafe { (*core::ptr::addr_of_mut!(DRV)).as_mut().unwrap() };
    let (spin, mut done, mut idle) = (SPIN.load(Relaxed), 0, 0);
    while done < n {
        if let Some(m) = rx.recv() {
            while tx.send(m.payload()).is_err() {}
            done += 1;
            idle = 0;
        } else if idle < spin {
            idle += 1;
            core::hint::spin_loop();
        } else {
            // cli → annuncio → ricontrollo → sti; hlt: l'IPI dopo il ricontrollo sveglia `hlt`.
            unsafe { asm!("cli", options(nomem, nostack)) };
            ASLEEP.store(true, SeqCst);
            if rx.recv_ready() {
                unsafe { asm!("sti", options(nomem, nostack)) };
            } else {
                unsafe { asm!("sti", "hlt", options(nomem, nostack)) };
            }
            ASLEEP.store(false, SeqCst);
        }
    }
    done
}

/// Nanosecondi per andata e ritorno: (polling, IPI a ogni messaggio, adattivo). `None` con un solo core.
pub fn bench(cores: u32) -> Option<(u64, u64, u64)> {
    // Primo core secondario libero: con 8 o più core il core 1 può avere già il lavoro fisso della
    // rete (`nic::start_core`), e aspettarlo bloccherebbe l'avvio.
    let c = (1..cores.min(32) as usize).find(|&c| !smp::POOL.busy(c))?;
    // SAFETY: un solo `split`; la metà del driver va al core `c`, l'altra resta qui.
    let ((mut tx, mut rx), drv) = unsafe { (*core::ptr::addr_of_mut!(LINK)).split() };
    unsafe { DRV = Some(drv) };
    let mut run = |spin: usize| {
        SPIN.store(spin, SeqCst);
        while !smp::POOL.submit(c, eco, N) {}
        smp::wake();
        let t0 = timer::now_us();
        for i in 0..N {
            while tx.send(&(i as u32).to_le_bytes()).is_err() {}
            // Barriera piena: l'invio deve essere visibile prima di leggere `ASLEEP` (x86 riordina
            // scrittura→lettura); il driver fa lo stesso dall'altra parte (Dekker).
            core::sync::atomic::fence(SeqCst);
            if ASLEEP.load(SeqCst) {
                smp::wake();
            }
            while rx.recv().is_none() {
                core::hint::spin_loop();
            }
        }
        let t = timer::now_us() - t0;
        while smp::POOL.take(c).is_none() {}
        t * 1000 / N as u64
    };
    Some((run(usize::MAX), run(0), run(ADAPT)))
}
