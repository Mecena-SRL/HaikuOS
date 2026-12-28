//! Le app isolate: le esegue il kernel, la scrivania le chiede (chiamate 0x150-0x159).
use super::call;
use alloc::{vec, vec::Vec};
use haiku_desk::apps::iso::{Hooks, Pacco};

fn frame(prog: u8, allow: u32, bg: bool, px: &mut [u8]) -> bool {
    let a = [prog as u64, allow as u64, bg as u64, px.as_mut_ptr() as u64, px.len() as u64];
    call(0x150, a.as_ptr() as u64, 0) == 1
}

fn req(prog: u8) -> Option<(u8, u16, u32, Vec<u8>)> {
    let n = call(0x156, prog as u64, 0);
    if n == u64::MAX {
        return None;
    }
    let mut t = vec![0u8; n as usize];
    if call(0x157, t.as_mut_ptr() as u64, n) != 0 {
        return None;
    }
    let (testa, d) = t.split_first_chunk::<7>()?;
    Some((testa[0], u16::from_le_bytes([testa[1], testa[2]]), u32::from_le_bytes([testa[3], testa[4], testa[5], testa[6]]), d.to_vec()))
}

fn answer(prog: u8, r: Option<&[u8]>) {
    let (p, n) = r.map_or((0, 0), |r| (r.as_ptr() as u64, r.len() as u64));
    call(0x158, prog as u64 | n << 32, p);
}

fn surf(prog: u8, f: &mut dyn FnMut(&[u32], u16, u16, usize, u32)) -> bool {
    static mut PIXEL: Vec<u32> = Vec::new();
    // SAFETY: la scrivania gira su un thread solo.
    let px = unsafe { &mut *core::ptr::addr_of_mut!(PIXEL) };
    loop {
        let mut a = [prog as u64, px.as_mut_ptr() as u64, px.len() as u64, 0, 0, 0, 0];
        if call(0x159, a.as_mut_ptr() as u64, 0) != 1 {
            return false;
        }
        let [_, _, _, w, h, riga, seq] = core::hint::black_box(a);
        let n = (riga * h) as usize;
        if n <= px.len() {
            f(&px[..n], w as u16, h as u16, riga as usize, seq as u32);
            return true;
        }
        px.resize(n, 0);
    }
}

pub const HOOKS: Hooks = Hooks {
    load: |_: &Pacco| Err("I programmi installati non partono ancora fuori dal kernel."),
    frame,
    wants: |p| call(0x151, p as u64, 0) as u32,
    key: |p, k| call(0x152, p as u64, k as u64) == 1,
    close: |p| {
        call(0x153, p as u64, 0);
    },
    req,
    answer,
    sorda: |p| call(0x154, p as u64, 0) == 1,
    seq: |p| Some(call(0x155, p as u64, 0)).filter(|&s| s != u64::MAX).map(|s| s as u32),
    surf,
    big: || false,
};
