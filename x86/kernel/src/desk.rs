//! Avvio della scrivania configurata (`haiku-desk`): logo con barra di avanzamento (q100),
//! schermata di accesso (q102), poi barra, dock e app. Input PS/2 grezzo con modificatori e
//! rotella; si ridisegna solo quando la scena cambia, altrimenti si sposta solo il puntatore.
use crate::fb::Fb;
use crate::io::{inb, outb};
use crate::{console, rtc, timer};
use haiku_desk::input::{Event, Ps2};
use haiku_desk::{Desk, Time};

const DATA: u16 = 0x60;
const STATUS: u16 = 0x64;

fn wait_write() {
    for _ in 0..100_000 {
        if unsafe { inb(STATUS) } & 2 == 0 {
            return;
        }
    }
}

fn read_byte() -> Option<u8> {
    for _ in 0..200_000 {
        let st = unsafe { inb(STATUS) };
        if st & 1 != 0 {
            return Some(unsafe { inb(DATA) });
        }
    }
    None
}

/// Comando al mouse (porta ausiliaria); ritorna la risposta (0xFA = ACK).
fn mouse_cmd(b: u8) -> Option<u8> {
    wait_write();
    unsafe { outb(STATUS, 0xD4) };
    wait_write();
    unsafe { outb(DATA, b) };
    read_byte()
}

/// Attiva mouse e, se c'è, la rotella IntelliMouse (sequenza 200, 100, 80, poi ID = 3).
fn init_ps2() -> bool {
    unsafe {
        for _ in 0..32 {
            if inb(STATUS) & 1 == 0 {
                break;
            }
            inb(DATA);
        }
        wait_write();
        outb(STATUS, 0xA8);
    }
    let mut wheel = false;
    if mouse_cmd(0xF6) == Some(0xFA) {
        for r in [200u8, 100, 80] {
            mouse_cmd(0xF3);
            mouse_cmd(r);
        }
        if mouse_cmd(0xF2) == Some(0xFA) {
            wheel = read_byte() == Some(3);
        }
    }
    mouse_cmd(0xF4);
    wheel
}

fn now_time() -> Time {
    let (year, month, day, hour, min, sec) = rtc::datetime();
    Time { year, month, day, hour, min, sec }
}

/// Logo e barra di avanzamento direttamente sul framebuffer.
pub fn splash(f: &Fb, pct: i32) {
    let scale = if f.w >= 2560 { 512 } else { 256 };
    haiku_desk::desk::splash(f.back_px(), f.w, f.h, f.w as usize, scale, pct);
    f.flush();
}

pub fn run(f: &Fb) -> ! {
    let scale = if f.w >= 2560 { 512 } else { 256 };
    splash(f, 70);
    let wheel = init_ps2();
    let mut dec = Ps2::new();
    dec.wheel = wheel;
    let mut d = Desk::new(f.w, f.h, scale);
    d.set_time(now_time());
    d.lock();
    splash(f, 100);
    console::puts("[ok] scrivania configurata: ");
    console::put_dec(d.w as u32);
    console::puts("x");
    console::put_dec(d.h as u32);
    console::puts(if wheel { " punti, rotella attiva\n" } else { " punti\n" });
    let mut next = 0u64;
    let mut last_sec = u32::MAX;
    let mut moved = true;
    let mut frames = 0u32;
    loop {
        // Tutti i byte in attesa, poi un solo fotogramma.
        for _ in 0..64 {
            let st = unsafe { inb(STATUS) };
            if st & 1 == 0 {
                break;
            }
            let b = unsafe { inb(DATA) };
            if st & 0x20 != 0 {
                let mut out = [None; 3];
                dec.mouse(b, &mut out);
                for e in out.into_iter().flatten() {
                    d.event(e);
                    moved = true;
                }
            } else if let Some(e) = dec.key(b) {
                d.event(e);
                moved = true;
                if let Event::Key(..) = e {}
            }
        }
        let now = timer::now_us();
        if now < next {
            continue;
        }
        next = now + 16_000;
        let t = now_time();
        if t.sec != last_sec {
            last_sec = t.sec;
            d.set_time(t);
        }
        let dirty = d.tick((now / 1000) as u32);
        if dirty || moved {
            let t0 = timer::now_us();
            let r = d.frame(f.back_px(), f.w as usize);
            f.flush_rect(r.x, r.y, r.w, r.h);
            moved = false;
            frames += 1;
            if dirty && frames % 30 == 1 {
                console::puts("[desk] fotogramma ");
                console::put_dec(((timer::now_us() - t0) / 1000) as u32);
                console::puts(" ms\n");
            }
        }
    }
}
