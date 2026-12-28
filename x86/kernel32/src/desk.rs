//! La scrivania di sempre (`haiku-desk`) sul kernel a 32 bit: tastiera e mouse PS/2 in polling, orologio CMOS,
//! disegno in RAM e copia delle sole zone cambiate sullo schermo.
use crate::mouse::{init_ps2, DATA, STATUS};
use crate::{idt, inb, serial, Fb};
use alloc::vec;
use core::arch::asm;
use haiku_desk::input::{Event, Key, Ps2};
use haiku_desk::{Desk, Time};

fn now() -> Time {
    let (year, month, day, hour, min, sec) = crate::rtc::datetime();
    Time { year, month, day, hour, min, sec }
}

/// Gli eventi arrivati da tastiera e mouse PS/2.
pub fn ps2(dec: &mut Ps2, mut f: impl FnMut(Event)) {
    for _ in 0..64 {
        let st = inb(STATUS as u16);
        if st == 0xFF || st & 1 == 0 {
            break;
        }
        let b = inb(DATA as u16);
        if st & 0x20 != 0 {
            let mut out = [None; 3];
            dec.mouse(b, &mut out);
            out.into_iter().flatten().for_each(&mut f);
        } else if let Some(e) = dec.key(b) {
            f(e);
        }
    }
}

pub fn run(fb: Fb, salva: bool, inst: Option<crate::install::Live>) -> ! {
    let mut dec = Ps2::new();
    dec.wheel = init_ps2();
    // Chiavetta live: prima la proposta di installazione (come il 64 bit), poi la scrivania.
    if let Some(i) = &inst {
        crate::install::run(&fb, &mut dec, i);
    }
    let mut d = Desk::new(fb.w as i32, fb.h as i32, if fb.w >= 2560 { 512 } else { 256 });
    d.set_time(now());
    if salva {
        d.office_store = Some(crate::disco::write);
        for (name, data) in crate::disco::files() {
            d.fs.documento(name, data);
        }
    }
    let mut px = vec![0u32; fb.w * fb.h];
    serial("[ok] scrivania avviata\r\n");
    let (mut next, mut sec, mut shown) = (0u32, 60, false);
    loop {
        let (mut moved, mut f8) = (false, false);
        ps2(&mut dec, |e| {
            f8 |= matches!(e, Event::Key(Key::F(8), _));
            if let Event::Key(Key::Char(c), _) = e {
                crate::hex_line("[ok] tasto ", c as u32);
            }
            d.event(e);
            moved = true;
        });
        if let Some(i) = inst.as_ref().filter(|_| f8) {
            crate::install::run(&fb, &mut dec, i);
            d.invalidate();
            shown = false;
        }
        let t = idt::ticks();
        if t < next && !moved {
            unsafe { asm!("hlt") };
            continue;
        }
        next = t + 2; // 50 fotogrammi al secondo al massimo
        let time = now();
        if time.sec != sec {
            sec = time.sec;
            d.set_time(time);
        }
        if d.tick(t * 10) || moved || !shown {
            for r in d.frame(&mut px, fb.w) {
                for y in r.y.max(0) as usize..(r.y + r.h).max(0).min(fb.h as i32) as usize {
                    let (a, b) = (r.x.max(0) as usize, (r.x + r.w).max(0).min(fb.w as i32) as usize);
                    if a < b {
                        // SAFETY: dentro lo schermo (limiti appena applicati).
                        unsafe { core::ptr::copy_nonoverlapping(px.as_ptr().add(y * fb.w + a), fb.base.add(y * fb.pitch + a), b - a) };
                    }
                }
            }
            if !core::mem::replace(&mut shown, true) {
                serial("[ok] primo fotogramma\r\n");
            }
        }
    }
}
