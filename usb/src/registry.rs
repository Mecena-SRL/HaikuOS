//! Registro leggibile della scoperta, come il profilo macchina: un blocco di testo per dispositivo,
//! legato all'identità (VID, PID, numero di serie). Righe sconosciute si ignorano.
//!
//! ```text
//! haiku-usb-registro 1
//! usb 0627:0001 serie=42
//! nome "QEMU" "QEMU USB Keyboard"
//! usb 2.00 classe 00/00/00 ep0 8 configurazioni 1 stato 0000
//! if 0 03/01/01 tastiera pronto: controllo interrupt-in@81 descrittore-hid sottoclasse-boot hid-tastiera-boot
//! cap blocchi 2048x512
//! fine
//! ```

use core::fmt::Write;

use crate::atom;
use crate::compose::{Plan, Status};
use crate::discover::Found;

pub const HEADER: &str = "haiku-usb-registro 1";

struct W<'a> {
    out: &'a mut [u8],
    n: usize,
}

impl Write for W<'_> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let b = s.as_bytes();
        if self.n + b.len() > self.out.len() {
            return Err(core::fmt::Error);
        }
        self.out[self.n..self.n + b.len()].copy_from_slice(b);
        self.n += b.len();
        Ok(())
    }
}

/// Testo di uno stato del piano.
pub fn status(s: &Status) -> StatusText {
    StatusText(*s)
}

pub struct StatusText(Status);

impl core::fmt::Display for StatusText {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self.0 {
            Status::Ready => f.write_str("pronto"),
            Status::RecognizedOnly => f.write_str("riconosciuto, non attivo"),
            Status::Missing(c) => write!(f, "incompleto, manca {}", c.name()),
            Status::NotAvailable(a) => write!(f, "atomo {} non disponibile", atom::get(a).name),
            Status::Unsupported(w) => f.write_str(w),
        }
    }
}

/// Toglie le virgolette e i caratteri di controllo da un testo del dispositivo.
fn clean(s: &str) -> impl core::fmt::Display + '_ {
    struct C<'a>(&'a str);
    impl core::fmt::Display for C<'_> {
        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
            for ch in self.0.chars() {
                f.write_char(if ch == '"' || ch.is_control() { '_' } else { ch })?;
            }
            Ok(())
        }
    }
    C(s)
}

/// Il blocco di un dispositivo. `caps` = righe di capacità trovate dagli atomi (es. "blocchi 2048x512").
pub fn write(f: &Found, plan: &Plan, caps: &[&str], out: &mut [u8]) -> Option<usize> {
    let mut w = W { out, n: 0 };
    let d = &f.dev;
    let r = (|| -> core::fmt::Result {
        writeln!(w, "usb {:04x}:{:04x} serie={}", d.vendor, d.product, clean(f.serial.as_str()))?;
        writeln!(w, "nome \"{}\" \"{}\"", clean(f.manufacturer.as_str()), clean(f.product.as_str()))?;
        write!(w, "usb {:x}.{:02x} classe {:02x}/{:02x}/{:02x} ep0 {} configurazioni {}", d.usb >> 8, d.usb & 0xFF, d.class, d.sub, d.proto, d.mps0, d.configs)?;
        match f.status {
            Some(s) => writeln!(w, " stato {:04x}", s)?,
            None => writeln!(w, " stato -")?,
        }
        for o in f.others() {
            writeln!(w, "altra-config {} valore {} interfacce {} byte {}", o.index, o.value, o.ifaces, o.total)?;
        }
        if let Some(b) = &f.bos {
            write!(w, "bos lpm={} superspeed={} ssp={} capacita", b.lpm as u8, b.ss_speeds.is_some() as u8, b.ssp as u8)?;
            for k in b.kinds() {
                write!(w, " {:02x}", k)?;
            }
            writeln!(w)?;
        }
        for u in plan.units() {
            write!(w, "if {} {:02x}/{:02x}/{:02x} {} {}:", u.iface, u.class, u.sub, u.proto, u.function.name(), status(&u.status))?;
            for s in u.steps() {
                match s.ep {
                    Some(e) => write!(w, " {}@{:02x}", atom::get(s.atom).name, e.addr)?,
                    None => write!(w, " {}", atom::get(s.atom).name)?,
                }
            }
            writeln!(w)?;
        }
        for c in caps {
            writeln!(w, "cap {}", c)?;
        }
        writeln!(w, "fine")
    })();
    r.ok().map(|_| w.n)
}

/// Identità dalla prima riga di un blocco: (VID, PID, serie).
pub fn key(block: &str) -> Option<(u16, u16, &str)> {
    let line = block.lines().find(|l| l.starts_with("usb ") && l.contains(':'))?;
    let mut it = line[4..].split(' ');
    let (v, p) = it.next()?.split_once(':')?;
    let serial = it.next()?.strip_prefix("serie=")?;
    Some((u16::from_str_radix(v, 16).ok()?, u16::from_str_radix(p, 16).ok()?, serial))
}

/// Il blocco del dispositivo con questa identità, dentro un registro intero.
pub fn find<'a>(reg: &'a str, vid: u16, pid: u16, serial: &str) -> Option<&'a str> {
    let mut rest = reg.strip_prefix(HEADER)?;
    while let Some(start) = rest.find("\nusb ") {
        let b = &rest[start + 1..];
        let end = b.find("\nfine").map_or(b.len(), |e| e + 5);
        let block = &b[..end];
        if key(block) == Some((vid, pid, serial)) {
            return Some(block);
        }
        rest = &b[end..];
    }
    None
}
