//! La rete USB4 finta dei test, fuori da una macchina QEMU (`x86/scripts/test-usb4.sh`): il kernel vero parla con
//! lei attraverso la memoria condivisa. L'SSD si inserisce davvero, ma solo quando il collegamento PCIe è intero.
//! Argomenti: registri, RAM, presa QMP, seriale, `con` o `senza` protezione DMA.
#[path = "../tests/rete/mod.rs"]
#[allow(dead_code)]
mod rete;
use haiku_tbolt::{TX_OPTIONS, TX_RING};
use rete::*;
use std::fs::{read, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::os::{fd::AsRawFd, unix::net::UnixStream};
use std::time::{Duration, Instant};

extern "C" {
    fn mmap(at: *mut u8, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut u8;
}

fn map(path: &str) -> (*mut u8, usize) {
    let f = OpenOptions::new().read(true).write(true).open(path).unwrap();
    let len = f.metadata().unwrap().len() as usize;
    // Lettura, scrittura, condivisa.
    let p = unsafe { mmap(std::ptr::null_mut(), len, 3, 1, f.as_raw_fd(), 0) };
    assert!(p as isize != -1);
    (p, len)
}

struct Qmp(BufReader<UnixStream>);

impl Qmp {
    fn ask(&mut self, c: &str) -> String {
        self.0.get_mut().write_all(format!("{c}\n").as_bytes()).unwrap();
        loop {
            let mut l = String::new();
            self.0.read_line(&mut l).unwrap();
            if l.contains("\"error\"") {
                println!("QMP {c}: {l}");
            }
            if l.contains("\"return\"") || l.contains("\"error\"") || l.is_empty() {
                return l;
            }
        }
    }
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let end = Instant::now() + Duration::from_secs(110);
    let sock = loop {
        match UnixStream::connect(&a[2]) {
            Ok(s) => break s,
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
        assert!(Instant::now() < end, "QEMU non parte");
    };
    let mut q = Qmp(BufReader::new(sock));
    q.ask(r#"{"execute":"qmp_capabilities"}"#);
    let ((regs, _), (ram, len)) = (map(&a[0]), map(&a[1]));
    let r = |at: usize| unsafe { (regs.add(at) as *const u32).read_volatile() };
    let log = || String::from_utf8_lossy(&read(&a[3]).unwrap_or_default()).into_owned();
    let mut f = Rete::new();
    let (mut live, mut stage, mut at, mut look) = (false, 0, Instant::now(), Instant::now());
    while Instant::now() < end {
        if r(TX_OPTIONS) != 0 && !live {
            let phys = r(TX_RING) as u64 | (r(TX_RING + 4) as u64) << 32;
            assert!(phys as usize + 4096 <= len);
            unsafe { f.live(regs as *mut u32, ram.add(phys as usize), phys) };
            at = Instant::now();
        }
        live = f.turn();
        std::thread::sleep(Duration::from_micros(20));
        if look.elapsed() < Duration::from_millis(100) {
            continue;
        }
        look = Instant::now();
        let text = log();
        let count = |s: &str| text.matches(s).count();
        let known = f.sw[&0].regs[3] >> 31 != 0;
        // Due giri uguali, con in mezzo la sospensione.
        let round = 1 + (stage >= 4) as usize;
        match stage {
            0 | 4 if live && known && at.elapsed() > Duration::from_secs(1) => {
                f.plug(1, dock());
                println!("rete: attaccato il dock");
                stage += 1;
            }
            1 | 5 if f.on(0, 6) && f.on(1, 5) => {
                assert!(f.follow(0, 6) == Some((1, 5)) && f.follow(0, 8) == Some((1, 7)));
                println!("rete: PCIe e USB 3 aperti");
                q.ask(r#"{"execute":"device_add","arguments":{"driver":"nvme","id":"ext0","serial":"esterno","drive":"nv","bus":"rp1"}}"#);
                stage += 1;
            }
            1 if a[4] == "senza" && text.contains("consenti Err") => {
                println!("rete: USB 3 {}, PCIe {}", f.on(0, 8), f.on(0, 6));
                break;
            }
            2 | 6 if count("[ok] disco esterno") >= round => {
                q.ask(r#"{"execute":"device_del","arguments":{"id":"ext0"}}"#);
                stage += 1;
            }
            3 | 7 if count("slot vuoto") >= round => {
                f.unplug(1);
                println!("rete: staccato il dock");
                stage += 1;
                if stage == 8 {
                    at = Instant::now();
                }
                if stage == 4 {
                    // Il kernel di prova sospende da solo quando l'elenco torna vuoto.
                    while !q.ask(r#"{"execute":"query-status"}"#).contains("suspended") && Instant::now() < end {
                        f.turn();
                        std::thread::sleep(Duration::from_micros(20));
                    }
                    // La corrente del controller è andata via: strade e percorsi si perdono.
                    f.sw.insert(0, host());
                    live = false;
                    std::thread::sleep(Duration::from_secs(1));
                    q.ask(r#"{"execute":"system_wakeup"}"#);
                    println!("rete: svegliato");
                }
            }
            8 if at.elapsed() > Duration::from_secs(1) => break,
            _ => {}
        }
        if text.contains("[PANIC]") {
            break;
        }
    }
    println!("rete: fase {stage}, errori {:?}, avvisi non confermati {}", f.bad, f.waiting.len());
    q.0.get_mut().write_all(b"{\"execute\":\"quit\"}\n").unwrap();
}

