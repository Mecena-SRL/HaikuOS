//! La scrivania di sempre (`haiku-desk`) sul kernel a 32 bit: tastiera e mouse PS/2 in polling, orologio CMOS,
//! disegno in RAM e copia delle sole zone cambiate sullo schermo.
use crate::mouse::{init_ps2, DATA, STATUS};
use crate::{idt, inb, serial, Fb};
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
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
        crate::rng::stir(b as u64);
        if st & 0x20 != 0 {
            let mut out = [None; 3];
            dec.mouse(b, &mut out);
            out.into_iter().flatten().for_each(&mut f);
        } else if let Some(e) = dec.key(b) {
            f(e);
        }
    }
}

fn salt() -> [u8; 16] {
    let mut s = [0u8; 16];
    s.copy_from_slice(&crate::rng::bytes32()[..16]);
    s
}

fn load_docs(d: &mut Desk) {
    for (name, data) in crate::disco::files() {
        d.fs.documento(name, data);
    }
}

pub fn run(fb: Fb, salva: bool, inst: Option<crate::install::Live>) -> ! {
    let mut dec = Ps2::new();
    dec.wheel = init_ps2();
    // Chiavetta live: prima la proposta di installazione (come il 64 bit), poi la scrivania.
    if let Some(i) = &inst {
        crate::install::run(&fb, &mut dec, i);
    }
    crate::nic::init();
    haiku_desk::apps::web::set_net(crate::netio::desk_connect);
    haiku_desk::net::set_stato(crate::netio::desk_stato);
    haiku_desk::net::set_fusione(crate::netio::desk_fusione, crate::nicpci::senza_driver);
    crate::snd::init();
    haiku_desk::suono::set_apri(crate::snd::open);
    haiku_desk::porte::set(&crate::snd::PORTS);
    let mut voce: Option<crate::snd::Out> = None;
    let mut d = Desk::new(fb.w as i32, fb.h as i32, if fb.w >= 2560 { 512 } else { 256 });
    d.set_time(now());
    d.set_entropy(salt());
    // Ciò che nasce dopo è di chi entra (vedi `Fs::cambia_persona`).
    let base = d.fs.len();
    let samples: Vec<_> = d.fs.children(d.fs.docs).into_iter().map(|id| (id, d.fs.node(id).clone())).collect();
    let mut chi = String::new();
    if salva {
        d.office_store = Some(crate::disco::write);
        d.home = Some(crate::disco::home);
        // Con degli utenti si chiede la password, e i documenti arrivano dopo l'accesso.
        if crate::disco::utenti().is_some_and(|t| d.load_accounts(&t)) {
            d.lock();
            serial("[ok] accesso richiesto\r\n");
        } else {
            load_docs(&mut d);
        }
    }
    let mut bloccata = d.locked();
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
        crate::nic::poll_all();
        crate::netio::poll();
        crate::snd::tick();
        crate::snd::poll();
        crate::snd::volume(d.volume_uscita());
        if d.voce_attiva() {
            voce = voce.or_else(crate::snd::Out::new);
            if let Some(c) = voce.as_mut() {
                c.pump(d.voce_da_capo(), |b| d.voce_pcm(b));
            }
        } else if voce.as_ref().is_some_and(|c| !c.busy()) {
            voce = None;
        }
        let time = now();
        if time.sec != sec {
            sec = time.sec;
            d.set_time(time);
        }
        let dirty = d.tick(t * 10);
        if bloccata != d.locked() {
            bloccata = d.locked();
            let nome = d.user_name();
            if !bloccata && nome != chi {
                serial("[ok] accesso\r\n");
                d.fs.cambia_persona(base, &samples, |_, _| false);
                load_docs(&mut d);
                chi = nome;
            }
        }
        if let Some(t) = d.take_accounts_change() {
            d.set_entropy(salt());
            crate::disco::salva_utenti(&t);
        }
        if dirty || moved || !shown {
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
