//! Con `WL_BLOB=/percorso/wlc_hybrid.o_shipped_x86_64` (non sta nel repo) esegue il driver vero contro una
//! scheda finta che conosce solo il numero del chip. Senza, prova i nomi e i formati.
#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use haiku_elfload::rel::{load, Import};
use haiku_wlhost::{attach, import, Dev};
use std::cell::RefCell;
use std::rc::Rc;

extern "C" {
    fn mmap(a: *mut u8, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut u8;
}

const BAR0: usize = 0x1000_0000;

#[derive(Default)]
struct Trace {
    log: String,
    reads: Vec<usize>,
    cfg: Vec<u32>,
}

/// Traccia, orologio, finestra del BAR0.
struct Fake(Rc<RefCell<Trace>>, u64, u32);

const EROM: u32 = 0x1810_0000;

impl Dev for Fake {
    fn cfg_read(&mut self, off: u32, _: u32) -> u32 {
        self.0.borrow_mut().cfg.push(off);
        match off {
            0 => 0x43A0_14E4,
            0x80 => 0x1800_0000,
            _ => 0,
        }
    }
    fn cfg_write(&mut self, off: u32, _: u32, val: u32) {
        if off == 0x80 {
            self.2 = val;
        }
    }
    fn read(&mut self, addr: usize, size: u32) -> u32 {
        let mut t = self.0.borrow_mut();
        if t.reads.len() == 100_000 {
            eprintln!("troppe letture, ultime {:x?}\nchip cfg {:x?}\n{}", &t.reads[99_990..], &t.cfg[..t.cfg.len().min(20)], t.log);
            std::process::exit(1);
        }
        t.reads.push(addr);
        drop(t);
        // ChipCommon: chip 0x4360, rev 3, bus AI; l'elenco dei core è vuoto (solo la fine). Il resto a zero.
        let v: u32 = match addr - BAR0 {
            _ if self.2 == EROM => 0xF,
            0 => 0x1003_4360,
            0xFC => EROM,
            _ => 0,
        };
        v & (u32::MAX >> (32 - 8 * size))
    }
    fn write(&mut self, _: usize, _: u32, _: u32) {}
    fn map(&mut self, _: u64, _: u32) -> usize {
        BAR0
    }
    fn dma_alloc(&mut self, _: usize) -> Option<(*mut u8, u64)> {
        None
    }
    fn dma_free(&mut self, _: *mut u8, _: usize) {}
    fn dma_map(&mut self, _: *mut u8, _: usize, _: bool) -> u64 {
        0
    }
    fn dma_unmap(&mut self, _: u64, _: usize, _: bool) {}
    fn now_us(&mut self) -> u64 {
        self.1 += 10;
        self.1
    }
    fn log(&mut self, text: &[u8]) {
        self.0.borrow_mut().log += &String::from_utf8_lossy(text);
    }
}

fn address(name: &str) -> u64 {
    match import(name) {
        Some(Import::Func(a)) => a,
        _ => panic!("{name}"),
    }
}

#[test]
fn formati() {
    type Snprintf = unsafe extern "C" fn(*mut u8, usize, *const u8, ...) -> i32;
    let f: Snprintf = unsafe { core::mem::transmute(address("osl_snprintf") as usize) };
    let mut b = [0u8; 80];
    let n = unsafe {
        f(b.as_mut_ptr(), b.len(), b"%s|%04x|%-3d|%c|%lu|%5.2s|%d %d %d\0".as_ptr(), b"wl\0".as_ptr(), 0x2au32, -7i32, 65i32, 1u64 << 40, b"abc\0".as_ptr(), 1i32, 2i32, 3i32)
    };
    assert_eq!(&b[..n as usize], b"wl|002a|-7 |A|1099511627776|   ab|1 2 3");
    assert!(import("osl_nulla").is_none());
}

#[test]
fn driver_vero() {
    let Ok(path) = std::env::var("WL_BLOB") else { return };
    let obj = std::fs::read(path).unwrap();
    let trace = Rc::new(RefCell::new(Trace::default()));
    attach(Box::new(Fake(trace.clone(), 0, 0x1800_0000)));
    let len = 16 << 20;
    // Sotto i 2 GB, solo per la prova tutta leggibile, scrivibile ed eseguibile.
    let p = unsafe { mmap(core::ptr::null_mut(), len, 7, 0x02 | 0x20 | 0x40, -1, 0) };
    assert!(p as isize > 0);
    let mem = unsafe { core::slice::from_raw_parts_mut(p, len) };
    let l = load(&obj, p as u64, mem, import).unwrap();
    for n in ["wlc_reset", "wlc_init", "wlc_intrson", "wlc_intrsoff", "wlc_intrsrestore", "wlc_attach"] {
        assert!(l.symbol(n).is_some(), "{n}");
    }
    type Attach = unsafe extern "C" fn(usize, u16, u16, u32, bool, usize, usize, u32, usize, *mut u32) -> usize;
    let wlc_attach: Attach = unsafe { core::mem::transmute(l.symbol("wlc_attach").unwrap() as usize) };
    let mut err = 0;
    let wlc = unsafe { wlc_attach(1, 0x14E4, 0x43A0, 0, false, 1, BAR0, 1, 0, &mut err) };
    let t = trace.borrow();
    println!("wlc={wlc:#x} err={err} letture={} cfg={:?}\n{}", t.reads.len(), &t.cfg[..t.cfg.len().min(20)], t.log);
    // Una scheda finta così povera non basta: il driver deve arrendersi con un errore, non cadere.
    assert!(wlc == 0 && err != 0);
    assert!(!t.cfg.is_empty() || !t.reads.is_empty());
}
