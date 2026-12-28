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

pub fn run(fb: Fb, salva: bool) -> ! {
    let mut dec = Ps2::new();
    dec.wheel = init_ps2();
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
        let mut moved = false;
        for _ in 0..64 {
            let st = inb(STATUS as u16);
            if st == 0xFF || st & 1 == 0 {
                break;
            }
            let b = inb(DATA as u16);
            if st & 0x20 != 0 {
                let mut out = [None; 3];
                dec.mouse(b, &mut out);
                for e in out.into_iter().flatten() {
                    d.event(e);
                    moved = true;
                }
            } else if let Some(e) = dec.key(b) {
                if let Event::Key(Key::Char(c), _) = e {
                    crate::hex_line("[ok] tasto ", c as u32);
                }
                d.event(e);
                moved = true;
            }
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
