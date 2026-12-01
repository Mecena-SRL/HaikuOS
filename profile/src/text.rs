//! Il profilo come file di testo leggibile (docs/machine-profile.md §3, regole 6 e 7).
//!
//! ```text
//! haiku-profilo 1
//! impronta=1a2b3c4d
//! congela=0
//! blit=1,0
//! ```
//!
//! Una riga per manopola: `nome=scelta,scartate` (scartate = maschera di bit in decimale).
//! Righe sconosciute o valori non validi si ignorano: quella manopola resta sulla base.
//! Impronta diversa: il profilo non vale e si ricalibra. Cancellare il file = valori di base.

use crate::tune::Tuner;

pub const HEADER: &str = "haiku-profilo 1";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadError {
    /// Intestazione mancante o testo non leggibile.
    Format,
    /// Profilo di un'altra macchina (o hardware cambiato).
    Stale,
}

/// Scrive il profilo in `out`. `None` se non c'è spazio.
pub fn write(t: &Tuner, fp: u32, out: &mut [u8]) -> Option<usize> {
    let mut w = W { out, n: 0 };
    w.s(HEADER)?;
    w.s("\nimpronta=")?;
    w.hex(fp)?;
    w.s("\ncongela=")?;
    w.s(if t.frozen() { "1" } else { "0" })?;
    w.s("\n")?;
    for id in t.ids() {
        w.s(t.name(id))?;
        w.s("=")?;
        w.dec(t.chosen(id) as u32)?;
        w.s(",")?;
        w.dec(t.dead(id) as u32)?;
        w.s("\n")?;
    }
    Some(w.n)
}

/// Carica il profilo nelle manopole già registrate. Torna quante manopole sono state ripristinate.
/// Con un errore il `Tuner` non cambia.
pub fn load(t: &mut Tuner, fp: u32, text: &[u8]) -> Result<u8, LoadError> {
    let text = core::str::from_utf8(text).map_err(|_| LoadError::Format)?;
    let mut lines = text.lines();
    if lines.next().map(str::trim) != Some(HEADER) {
        return Err(LoadError::Format);
    }
    let mut seen_fp = None;
    let mut frozen = false;
    for l in text.lines().skip(1) {
        match l.trim().split_once('=') {
            Some(("impronta", v)) => seen_fp = u32::from_str_radix(v.trim(), 16).ok(),
            Some(("congela", v)) => frozen = v.trim() == "1",
            _ => {}
        }
    }
    match seen_fp {
        None => return Err(LoadError::Format),
        Some(f) if f != fp => return Err(LoadError::Stale),
        _ => {}
    }
    let mut n = 0;
    for l in lines {
        let Some((name, v)) = l.trim().split_once('=') else { continue };
        let Some(id) = t.find(name) else { continue };
        let Some((c, d)) = v.split_once(',') else { continue };
        let (Ok(c), Ok(d)) = (c.trim().parse::<u8>(), d.trim().parse::<u8>()) else { continue };
        if t.restore(id, c, d) {
            n += 1;
        }
    }
    t.freeze(frozen);
    Ok(n)
}

struct W<'a> {
    out: &'a mut [u8],
    n: usize,
}

impl W<'_> {
    fn s(&mut self, s: &str) -> Option<()> {
        let end = self.n + s.len();
        self.out.get_mut(self.n..end)?.copy_from_slice(s.as_bytes());
        self.n = end;
        Some(())
    }

    fn dec(&mut self, mut v: u32) -> Option<()> {
        let mut b = [0u8; 10];
        let mut i = b.len();
        loop {
            i -= 1;
            b[i] = b'0' + (v % 10) as u8;
            v /= 10;
            if v == 0 {
                break;
            }
        }
        self.s(core::str::from_utf8(&b[i..]).ok()?)
    }

    fn hex(&mut self, v: u32) -> Option<()> {
        let mut b = [0u8; 8];
        for (i, c) in b.iter_mut().enumerate() {
            *c = b"0123456789abcdef"[(v >> (28 - 4 * i) & 0xF) as usize];
        }
        self.s(core::str::from_utf8(&b).ok()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tuner() -> (Tuner, crate::tune::KnobId, crate::tune::KnobId) {
        let mut t = Tuner::new(16);
        let a = t.add("blit", 3).unwrap();
        let b = t.add("fill", 2).unwrap();
        (t, a, b)
    }

    #[test]
    fn scrive_e_rilegge() {
        let (mut t, a, b) = tuner();
        assert!(t.restore(a, 2, 0b010));
        assert!(t.restore(b, 1, 0));
        let mut buf = [0u8; 128];
        let n = write(&t, 0x1a2b_3c4d, &mut buf).unwrap();
        let s = core::str::from_utf8(&buf[..n]).unwrap();
        assert_eq!(s, "haiku-profilo 1\nimpronta=1a2b3c4d\ncongela=0\nblit=2,2\nfill=1,0\n");
        let (mut u, ua, ub) = tuner();
        assert_eq!(load(&mut u, 0x1a2b_3c4d, s.as_bytes()), Ok(2));
        assert_eq!((u.chosen(ua), u.dead(ua), u.chosen(ub)), (2, 0b010, 1));
    }

    #[test]
    fn hardware_cambiato() {
        let (mut t, a, _) = tuner();
        let txt = b"haiku-profilo 1\nimpronta=00000001\nblit=1,0\n";
        assert_eq!(load(&mut t, 2, txt), Err(LoadError::Stale));
        assert_eq!(t.chosen(a), 0);
    }

    #[test]
    fn testo_non_valido() {
        let (mut t, _, _) = tuner();
        assert_eq!(load(&mut t, 1, b"ciao"), Err(LoadError::Format));
        assert_eq!(load(&mut t, 1, b"haiku-profilo 1\nblit=1,0\n"), Err(LoadError::Format));
        assert_eq!(load(&mut t, 1, &[0xFF, 0xFE]), Err(LoadError::Format));
    }

    #[test]
    fn valori_sbagliati_restano_sulla_base() {
        let (mut t, a, b) = tuner();
        let txt = b"haiku-profilo 1\nimpronta=1\nblit=9,0\nfill=x\nignota=1,0\ncongela=1\n";
        assert_eq!(load(&mut t, 1, txt), Ok(0));
        assert_eq!((t.chosen(a), t.chosen(b)), (0, 0));
        assert!(t.frozen());
    }

    #[test]
    fn spazio_insufficiente() {
        let (t, _, _) = tuner();
        assert_eq!(write(&t, 0, &mut [0u8; 10]), None);
    }
}
