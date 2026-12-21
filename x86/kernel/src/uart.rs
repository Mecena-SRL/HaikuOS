//! Porte seriali legacy (COM1-4): scoperta con registro scratch, prova di loopback e
//! identificazione della FIFO. Qui solo `inb`/`outb`; la logica è nel crate `haiku-serial`,
//! dietro la stessa interfaccia `Serial` dell'atomo CDC-ACM USB (docs/atomic-protocols.md, §6).
//! COM1 è la console: la prova avviene sotto il lucchetto della console e la porta torna come prima.
use core::fmt::Write;

use haiku_serial::uart::{self, PortIo, Uart, COM_BASES};
use haiku_serial::Serial;

struct Io(u16);

impl PortIo for Io {
    fn inb(&mut self, off: u8) -> u8 {
        unsafe { crate::io::inb(self.0 + off as u16) }
    }
    fn outb(&mut self, off: u8, v: u8) {
        unsafe { crate::io::outb(self.0 + off as u16, v) }
    }
}

struct Out;

impl Write for Out {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        crate::console::puts(s);
        Ok(())
    }
}

const NAMES: [&str; 4] = ["COM1", "COM2", "COM3", "COM4"];

/// Scopre le quattro porte e stampa cosa ha trovato. Numero di porte presenti.
/// Con la feature `usb-test` scrive una riga su ogni porta presente oltre COM1, attraverso
/// `Serial`: sui PC veri non si manda nulla a dispositivi sconosciuti.
pub fn boot() -> u32 {
    let mut found = 0;
    for (k, &base) in COM_BASES.iter().enumerate() {
        let probe = if k == 0 { crate::console::exclusive(|| uart::probe(&mut Io(base))) } else { uart::probe(&mut Io(base)) };
        let Some(p) = probe else {
            let _ = writeln!(Out, "[seriale] {} ({:#x}): assente", NAMES[k], base);
            continue;
        };
        found += 1;
        let _ = writeln!(
            Out,
            "[seriale] {} ({:#x}): {}, loopback {}, linee modem {}",
            NAMES[k],
            base,
            p.chip.name(),
            if p.loopback { "ok" } else { "FALLITO" },
            if p.modem_lines { "ok" } else { "diverse" }
        );
        if k > 0 && p.loopback && cfg!(feature = "usb-test") {
            if let Some((mut u, _)) = Uart::open(Io(base), NAMES[k]) {
                let s: &mut dyn Serial = &mut u;
                let ok = s.set_line(haiku_serial::Line::DEFAULT).is_ok()
                    && haiku_serial::write_all(s, b"HaikuOS: riga di prova via Serial (16550)\r\n", 100_000).is_ok();
                let _ = writeln!(Out, "[seriale] {}: riga di prova {}", NAMES[k], if ok { "scritta" } else { "NON scritta" });
            }
        }
    }
    found
}
