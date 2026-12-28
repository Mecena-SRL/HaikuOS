//! Il suono chiesto al kernel (chiamate 0x130-0x135): solo campioni, cioè brani, filmati e la voce.
use super::call;
use alloc::{boxed::Box, vec::Vec};
use haiku_desk::porte::{Motore, Porta, Scelta};
use haiku_desk::suono::{Cosa, Voce};

struct Remota(u64);

impl Remota {
    fn chiedi(&self, cosa: u64, x: u32) -> u64 {
        call(0x132, self.0, cosa | (x as u64) << 8)
    }
}

impl Voce for Remota {
    fn posto(&self) -> usize {
        self.chiedi(0, 0) as usize
    }
    fn scrivi(&mut self, q31: &[i32]) {
        call(0x131, self.0 | (q31.len() as u64) << 32, q31.as_ptr() as u64);
    }
    fn ms(&mut self) -> u32 {
        self.chiedi(1, 0) as u32
    }
    fn vai(&mut self, ms: u32) {
        self.chiedi(2, ms);
    }
    fn suona(&mut self, si: bool) {
        self.chiedi(3, si as u32);
    }
    fn vuota(&self) -> bool {
        self.chiedi(4, 0) != 0
    }
}

impl Drop for Remota {
    fn drop(&mut self) {
        self.chiedi(5, 0);
    }
}

pub fn apri(c: Cosa) -> Option<Box<dyn Voce>> {
    let Cosa::Campioni(hz, ch) = c else { return None };
    let h = call(0x130, hz as u64, ch as u64);
    (h != u64::MAX).then(|| Box::new(Remota(h)) as Box<dyn Voce>)
}

pub static PORTE: Motore = Motore {
    porte: || {
        let mut buf = alloc::vec![0u8; 4096];
        let n = call(0x134, buf.as_mut_ptr() as u64, buf.len() as u64) as usize;
        buf.get(..n).and_then(|b| core::str::from_utf8(b).ok()).map_or_else(Vec::new, haiku_desk::porte::da_testo)
    },
    scegli: |ingresso, p: Option<&Scelta>| {
        let t = p.map_or_else(Default::default, |(s, n)| alloc::format!("{n}\t{s}"));
        call(0x135, t.as_ptr() as u64, t.len() as u64 | (ingresso as u64) << 32);
    },
};
