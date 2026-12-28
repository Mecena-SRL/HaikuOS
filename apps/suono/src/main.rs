//! App di prova per il suono (x86-64): un secondo di nota a 600 Hz da un tubo di venti millisecondi, un decimo di secondo
//! dal microfono se ne ha il permesso, e più suoni di quanti ne può avere. Il kernel legge gli esiti nella pagina dati
//! (`haiku_mk::userland::SUONO`).
#![no_std]
#![no_main]

#[path = "../../kit.rs"]
mod kit;
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};
use kit::{Suono, CASSE, IDLE, MICROFONO, S16};

const HZ: u32 = 48_000;

#[repr(C)]
struct Out {
    pcm: [u8; 16384],
    /// Fase, fotogrammi suonati, ritardo, tubo vuoto, registrati, quota giusta.
    esiti: [AtomicU64; 6],
}
#[link_section = ".bss.app"]
static mut OUT: Out = Out { pcm: [0; 16384], esiti: [const { AtomicU64::new(0) }; 6] };

/// La nota al fotogramma `t`: un'onda di 80, da parabole.
fn onda(t: u32) -> i16 {
    let k = (t % 40) as i32;
    let v = k * (40 - k) * 16;
    (if t % 80 < 40 { v } else { -v }) as i16
}

fn aspetta() {
    kit::call(&IDLE, &mut [0; 16]);
}

fn prova(pcm: &mut [u8], esiti: &[AtomicU64; 6]) -> Option<()> {
    let segna = |i: usize, v: u64| esiti[i].store(v, Relaxed);
    let casse = Suono::apri(CASSE, HZ, 2, S16, 20)?;
    segna(0, 1);
    let mut fatti = 0;
    while fatti < HZ {
        let n = (HZ - fatti).min(1024);
        for i in 0..n {
            let b = onda(fatti + i).to_le_bytes();
            pcm[4 * i as usize..][..4].copy_from_slice(&[b[0], b[1], b[0], b[1]]);
        }
        let (passati, resta, ritardo) = casse.dati(4 * n as usize)?;
        if fatti > 0 && passati > 0 && resta as usize == passati {
            esiti[3].fetch_add(1, Relaxed);
        }
        fatti += passati as u32 / 4;
        segna(1, fatti as u64);
        esiti[2].fetch_max(ritardo as u64, Relaxed);
        if passati < 4 * n as usize {
            aspetta();
        }
    }
    segna(0, 2);
    if let Some(mic) = Suono::apri(MICROFONO, HZ, 1, S16, 40) {
        let mut presi = 0;
        while presi < HZ as usize / 10 {
            let (n, _, _) = mic.dati(4096)?;
            presi += n / 2;
            if n == 0 {
                aspetta();
            }
        }
        segna(4, presi as u64);
    }
    segna(0, 3);
    // Chi dopo `IDLE` apre un suono ha da fare: il sistema non lo addormenta, neanche se poi calcola a lungo. Prima si
    // consuma la sveglia che arriva dal tubo quasi vuoto, se no lo sveglierebbe lei.
    let calcola = || (0..200_000).for_each(|_| core::hint::spin_loop());
    pcm[..4].fill(0);
    casse.dati(4)?;
    calcola();
    aspetta();
    calcola();
    aspetta();
    // Quattro suoni insieme: con quello aperto, altri tre. Il microfono di prima è già chiuso.
    let altri = [(); 4].map(|_| Suono::apri(CASSE, HZ, 2, S16, 20));
    calcola();
    segna(5, (altri.iter().flatten().count() == 3 && altri[3].is_none()) as u64);
    drop(altri);
    segna(0, 4);
    while casse.dati(0)?.1 > 0 {
        aspetta();
    }
    segna(0, 9);
    Some(())
}

#[no_mangle]
#[link_section = ".text._start"]
extern "C" fn _start() -> ! {
    // SAFETY: un solo thread; `OUT` è nelle pagine dati dell'app.
    let out = unsafe { &mut *core::ptr::addr_of_mut!(OUT) };
    prova(&mut out.pcm, &out.esiti);
    kit::call(&[3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], &mut [0; 16]);
    loop {}
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
