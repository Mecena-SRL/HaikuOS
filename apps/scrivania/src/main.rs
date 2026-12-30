#![no_std]
#![no_main]
//! La scrivania fuori dal kernel (docs/scrivania-fuori.md): gira in ring 3, disegna nel buffer di
//! schermo che il kernel le mappa e chiede il resto con `int 0x80` (`x86/kernel/src/scrivania.rs`).
extern crate alloc;
mod casa;
mod iso;
mod rete;
mod suono;
use core::alloc::{GlobalAlloc, Layout};
use core::arch::asm;
use haiku_desk::input::Ps2;
use haiku_desk::{Desk, Time};
use haiku_memcore::heap::Heap;

// Numeri delle chiamate: gli stessi del kernel.
const INPUT: u64 = 0x100;
const NOW_US: u64 = 0x101;
const RTC: u64 = 0x102;
const FLUSH: u64 = 0x103;
const IDLE: u64 = 0x104;
const LOG: u64 = 0x105;
const BATTERIA: u64 = 0x106;
const ALIMENTA: u64 = 0x107;
const DOCS: u64 = 0x110;
const OPEN: u64 = 0x120;
const WRITE: u64 = 0x122;
const CLOSE: u64 = 0x123;
const SIZE: u64 = 0x124;
const READ: u64 = 0x121;
/// Dove il kernel mappa il buffer di schermo.
const FB: usize = 0x80_2000_0000;

fn call(nr: u64, a: u64, b: u64) -> u64 {
    let r;
    // SAFETY: la trappola salva i registri che usa; il kernel controlla i puntatori.
    unsafe { asm!("int 0x80", inlateout("rax") nr => r, in("rdi") a, in("rsi") b) };
    r
}

fn log(s: &str) {
    call(LOG, s.as_ptr() as u64, s.len() as u64);
}

// Il kernel tiene insieme la copia del programma e il processo nei suoi 160 MB di heap: di più non ci sta.
const ARENA_LEN: usize = 64 << 20;
static mut ARENA: [u8; ARENA_LEN] = [0; ARENA_LEN];
static mut H: Heap = Heap::new();

// Un thread solo.
struct A;
unsafe impl GlobalAlloc for A {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        (*core::ptr::addr_of_mut!(H)).alloc(l.size(), l.align()).map_or(core::ptr::null_mut(), |a| a as *mut u8)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        (*core::ptr::addr_of_mut!(H)).dealloc(p as usize, l.size())
    }
}
#[global_allocator]
static GLOBAL: A = A;

#[panic_handler]
fn panic(i: &core::panic::PanicInfo) -> ! {
    log(&alloc::format!("[scrivania] panico: {i}\n"));
    loop {
        call(IDLE, 0, 0);
    }
}

fn time() -> Time {
    let t = call(RTC, 0, 0);
    let byte = |n: u32| (t >> n) as u32 & 0xff;
    Time { year: (t >> 40) as u32, month: byte(32), day: byte(24), hour: byte(16), min: byte(8), sec: byte(0) }
}

/// I documenti salvati (`Desk::office_store` li riscrive).
fn docs(d: &mut Desk) {
    let need = call(DOCS, 0, 0);
    let mut buf = alloc::vec![0u8; need as usize];
    if call(DOCS, buf.as_mut_ptr() as u64, need) != need {
        return;
    }
    let mut m = &buf[..];
    while let Some((head, rest)) = m.split_first_chunk::<8>() {
        let n = u32::from_le_bytes([head[0], head[1], head[2], head[3]]) as usize;
        let len = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
        let Some((name, rest)) = rest.split_at_checked(n) else { return };
        let Some((data, rest)) = rest.split_at_checked(len) else { return };
        d.fs.documento(alloc::string::String::from_utf8_lossy(name).into_owned(), data.to_vec());
        m = rest;
    }
}

/// Un documento (`Desk::office_store`).
fn salva(name: &str, data: &[u8], replace: bool) -> bool {
    scrivi(&alloc::format!("casa:/Documents/{name}"), data, replace)
}

/// Salva a pezzi col servizio dei file: il vecchio resta finché il nuovo non è intero.
fn scrivi(percorso: &str, data: &[u8], replace: bool) -> bool {
    let Some(h) = apri(1 + replace as u8, percorso) else { return false };
    let ok = data.chunks(1 << 20).enumerate().all(|(i, c)| {
        let args = [(i << 20) as u64, c.as_ptr() as u64, c.len() as u64];
        call(WRITE, h, args.as_ptr() as u64) == c.len() as u64
    });
    let ok = call(CLOSE, h, ok as u64) == 1 && ok;
    log(if ok { "[scrivania] salvato\n" } else { "[avviso] scrivania: non salvato\n" });
    ok
}

fn apri(modo: u8, percorso: &str) -> Option<u64> {
    let m = [&[modo][..], percorso.as_bytes()].concat();
    Some(call(OPEN, m.as_ptr() as u64, m.len() as u64)).filter(|&h| h != u64::MAX)
}

/// I tavoli (nomi e fogli aperti), come quelli interni.
const TAVOLI: &str = "casa:/Library/Tables";

/// Un testo salvato (al più 1 MB).
fn leggi(percorso: &str) -> Option<alloc::string::String> {
    let h = apri(0, percorso)?;
    let mut buf = alloc::vec![0u8; call(SIZE, h, 0).min(1 << 20) as usize];
    let args = [0, buf.as_mut_ptr() as u64, buf.len() as u64];
    let n = call(READ, h, args.as_ptr() as u64);
    call(CLOSE, h, 0);
    (n == buf.len() as u64).then(|| alloc::string::String::from_utf8(buf).ok()).flatten()
}

/// Le impostazioni salvate.
fn impostazioni() {
    for v in &haiku_desk::salvate::VOCI {
        if let Some(t) = leggi(&alloc::format!("impostazioni:/{}", v.nome)) {
            (v.carica)(&t);
        }
    }
}

/// Spegnimento e riavvio dal menu: prima i tavoli.
fn spegni(riavvia: bool, tavoli: &str) {
    scrivi(TAVOLI, tavoli.as_bytes(), true);
    call(ALIMENTA, riavvia as u64, 0);
}

/// Riscrive quelle cambiate.
fn salva_impostazioni() {
    for v in &haiku_desk::salvate::VOCI {
        if let Some(t) = (v.prendi)() {
            scrivi(&alloc::format!("impostazioni:/{}", v.nome), t.as_bytes(), true);
        }
    }
}

/// `arg`: larghezza, altezza (16 bit), riga del buffer (16 bit), rotella.
#[no_mangle]
pub extern "C" fn _start(arg: u64) -> ! {
    // SAFETY: prima di ogni allocazione, un thread solo.
    unsafe { (*core::ptr::addr_of_mut!(H)).init(core::ptr::addr_of!(ARENA) as usize, ARENA_LEN) };
    let (w, h, stride) = ((arg & 0xffff) as i32, (arg >> 16 & 0xffff) as i32, (arg >> 32 & 0xffff) as usize);
    // SAFETY: il kernel mappa `stride * h` pixel a `FB`.
    let px = unsafe { core::slice::from_raw_parts_mut(FB as *mut u32, stride * h as usize) };
    log("[scrivania] avviata fuori dal kernel\n");
    let mut d = Desk::new(w, h, if w >= 2560 { 512 } else { 256 });
    // Prima delle impostazioni: la porta scelta va detta al motore.
    haiku_desk::porte::set(&suono::PORTE);
    haiku_desk::suono::set_apri(suono::apri);
    impostazioni();
    haiku_desk::apps::web::set_net(rete::apri);
    rete::collega();
    haiku_desk::apps::iso::set_hooks(iso::HOOKS);
    docs(&mut d);
    casa::carica(&mut d.fs);
    if let Some(t) = leggi(TAVOLI) {
        d.load_tables(&t);
    }
    d.power = Some(spegni);
    d.can_sleep = call(BATTERIA, 0, 0) & 0x100 != 0;
    let mut coperchio = false;
    d.office_store = Some(salva);
    let mut dec = Ps2::new();
    dec.wheel = arg >> 48 & 1 != 0;
    d.set_time(time());
    let (mut next, mut sec, mut moved, mut first) = (0u64, u32::MAX, true, true);
    loop {
        for _ in 0..64 {
            let b = call(INPUT, 0, 0);
            if b == u64::MAX {
                break;
            }
            if b & 0x100 != 0 {
                let mut out = [None; 3];
                dec.mouse(b as u8, &mut out);
                for e in out.into_iter().flatten() {
                    d.event(e);
                    moved = true;
                }
            } else if let Some(e) = dec.key(b as u8) {
                d.event(e);
                moved = true;
            }
        }
        let now = call(NOW_US, 0, 0);
        if now < next {
            call(IDLE, 0, 0);
            continue;
        }
        next = now + 16_000;
        let t = time();
        if t.sec != sec {
            sec = t.sec;
            d.set_time(t);
            salva_impostazioni();
            let b = call(BATTERIA, 0, 0);
            let carica = Some(b as u8).filter(|&c| c != 255);
            if carica != d.battery {
                d.battery = carica;
                d.invalidate();
            }
            // Coperchio chiuso adesso (non trovato chiuso): si dorme.
            let chiuso = b & 0x600 == 0x200;
            if d.can_sleep && chiuso && !coperchio {
                d.ask_sleep();
            }
            coperchio = chiuso;
            if sec % 5 == 0 {
                if let Some(t) = d.take_tables_change() {
                    scrivi(TAVOLI, t.as_bytes(), true);
                }
            }
            call(0x133, d.media.volume as u64, 0);
        }
        if d.tick((now / 1000) as u32) || moved {
            moved = false;
            for r in d.frame(px, stride) {
                let q = |v: i32| v.clamp(0, 0xffff) as u64;
                call(FLUSH, q(r.x) | q(r.y) << 16 | q(r.w) << 32 | q(r.h) << 48, 0);
            }
            if first {
                first = false;
                log("[scrivania] primo fotogramma\n");
            }
        }
        if d.take_sleep() {
            d.custodisci();
            salva_impostazioni();
            scrivi(TAVOLI, d.tables_text().as_bytes(), true);
            call(ALIMENTA, 2, 0);
            d.invalidate();
            moved = true;
        }
    }
}
