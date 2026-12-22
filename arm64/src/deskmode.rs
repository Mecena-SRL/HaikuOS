//! La scrivania di HaikuOS su ARM64 (feature `desk`): lo stesso `haiku-desk` dell'x86-64,
//! disegnato nel framebuffer ramfb e comandato dal tablet virtio-input (tocco = puntatore col
//! pulsante sinistro). Non c'è ancora la tastiera, né rete, disco o orologio vero: l'ora parte da
//! una data fissa e avanza col timer. Provata in QEMU ARM64 (parte, disegna, risponde al tocco, ma lenta:
//! un fotogramma impiega secondi nell emulatore); su una macchina vera non è mai stata provata.
use crate::multitouch::Contact;
use crate::{fb, timer, vinput};
use haiku_desk::input::Event;
use haiku_desk::{Desk, Time};

fn clock(secs: u64) -> Time {
    // 14/12/2026 09:00:00 più i secondi trascorsi (solo ore, minuti e secondi: il giorno non cambia).
    let t = 9 * 3600 + secs;
    Time { year: 2026, month: 12, day: 14 + (t / 86_400) as u32, hour: ((t / 3600) % 24) as u32, min: ((t / 60) % 60) as u32, sec: (t % 60) as u32 }
}

pub fn run(mut tablet: vinput::VInput) -> ! {
    haiku_desk::sysinfo::set(crate::sysinfo);
    let mut d = Desk::new(fb::W as i32, fb::H as i32, 256);
    d.set_time(clock(0));
    // Si dipinge in RAM: sullo schermo si vedrebbero i disegni a metà.
    let (screen, mut px) = (fb::pixels(), alloc::vec![0u32; fb::W * fb::H]);
    let freq = timer::freq().max(1);
    let t0 = timer::count();
    let mut next = 0u32;
    let mut last_sec = u64::MAX;
    let mut moved = true;
    loop {
        crate::cpumk::organize();
        tablet.poll(&mut |c| {
            moved = true;
            match *c {
                Contact::Down { x, y, .. } => {
                    d.pointer(x, y);
                    d.event(Event::Button { left: true, right: false, middle: false });
                }
                Contact::Move { x, y, .. } => d.pointer(x, y),
                Contact::Up { .. } => d.event(Event::Button { left: false, right: false, middle: false }),
            }
        });
        let ticks = timer::count() - t0;
        let ms = (ticks.saturating_mul(1000) / freq) as u32;
        if ms < next {
            continue;
        }
        next = ms + 16;
        let sec = ticks / freq;
        if sec != last_sec {
            last_sec = sec;
            d.set_time(clock(sec));
        }
        let dirty = d.tick(ms);
        if dirty || moved {
            for r in d.frame(&mut px, fb::W) {
                for a in (r.y..r.b()).map(|y| y as usize * fb::W + r.x as usize) {
                    screen[a..a + r.w as usize].copy_from_slice(&px[a..a + r.w as usize]);
                }
            }
            moved = false;
        }
    }
}
