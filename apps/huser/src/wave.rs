//! `waveOut…` (`winmm`): un programma dà pezzi di suono, e quando si sono sentiti li riprende. Li suona `mix.rs`.
use crate::*;
use mix::{Piece, Shape};

/// `WAVEHDR`.
#[repr(C)]
pub struct Header { data: *const u8, len: u32, done: u32, user: usize, flags: u32, loops: u32, next: usize, own: usize }

/// Le uscite aperte: il numero, chi avvisare e come (`CALLBACK_…`), e i fotogrammi dei pezzi già finiti.
#[derive(Clone, Copy)]
struct Out { id: usize, to: usize, arg: usize, kind: u32, played: u64 }
static mut OUTS: Vec<Out> = Vec::new();

unsafe fn out(id: usize) -> Option<Out> { st(|_| OUTS.iter().find(|o| o.id == id).copied()) }

/// `WOM_OPEN` 0x3BB, `WOM_CLOSE` 0x3BC, `WOM_DONE` 0x3BD.
unsafe fn tell(o: Out, m: u32, header: usize) {
    match o.kind >> 16 {
        1 => { msg::PostMessageW(o.to, m, o.id, header as isize); }
        2 => { msg::PostThreadMessageW(o.to as u32, m, o.id, header as isize); }
        3 => core::mem::transmute::<usize, extern "system" fn(usize, u32, usize, usize, usize)>(o.to)(o.id, m, o.arg, header, 0),
        5 => { SetEvent(o.to); }
        _ => {}
    }
}
/// Il pezzo `h` si è sentito tutto, o non serve più.
pub unsafe fn done(id: usize, h: usize) {
    let (h, size) = (h as *mut Header, mix::with(id, |v| v.shape.frame()).unwrap_or(1));
    (*h).flags = (*h).flags & !16 | 1;
    let n = ((*h).len / size) as u64;
    if let Some(o) = st(|_| OUTS.iter_mut().find(|o| o.id == id).map(|o| { o.played += n; *o })) { tell(o, 0x3BD, h as usize); }
}

w! {
    fn waveOutGetNumDevs() -> u32 { 1 }
    fn waveOutGetDevCapsW(_i: usize, p: *mut u8, n: u32) -> u32 {
        // `WAVEOUTCAPSW`: nome a 8, forme (tutte) a 72, canali a 76, volume e posizione esatta a 80.
        let mut b = [0u8; 84];
        "HaikuOS".encode_utf16().enumerate().for_each(|(i, c)| b[8 + 2 * i..10 + 2 * i].copy_from_slice(&c.to_le_bytes()));
        b[72..76].copy_from_slice(&0xF_FFFFu32.to_le_bytes());
        (b[76], b[80]) = (2, 0x2C);
        core::ptr::copy_nonoverlapping(b.as_ptr(), p, (n as usize).min(84));
        0
    }
    fn waveOutOpen(to: *mut usize, _dev: u32, f: *const u8, who: usize, arg: usize, kind: u32) -> u32 {
        let Some(s) = Shape::read(f) else { return 32 };
        if kind & 1 != 0 { return 0; }
        let o = Out { id: mix::open(s, None), to: who, arg, kind, played: 0 };
        st(|_| OUTS.push(o));
        if !to.is_null() { *to = o.id; }
        tell(o, 0x3BB, 0);
        0
    }
    fn waveOutPrepareHeader(_h: usize, p: *mut Header, _n: u32) -> u32 { (*p).flags |= 2; 0 }
    fn waveOutUnprepareHeader(_h: usize, p: *mut Header, _n: u32) -> u32 { if (*p).flags & 16 != 0 { return 33; } (*p).flags &= !2; 0 }
    fn waveOutWrite(h: usize, p: *mut Header, _n: u32) -> u32 {
        let ok = mix::with(h, |v| {
            (*p).flags = (*p).flags & !1 | 16;
            // Un pezzo vuoto è già finito.
            let n = (*p).len / v.shape.frame();
            v.queue.push(Piece { head: p as usize, p: (*p).data, n, end: (n == 0) as u64 });
        });
        mix::wake();
        if ok.is_some() { 0 } else { 5 }
    }
    fn waveOutReset(h: usize) -> u32 {
        let Some(v) = mix::with(h, |v| { (v.at, v.on) = (0, true); core::mem::take(&mut v.queue) }) else { return 5 };
        mix::cut(h);
        v.into_iter().for_each(|x| done(h, x.head));
        st(|_| OUTS.iter_mut().filter(|o| o.id == h).for_each(|o| o.played = 0));
        0
    }
    fn waveOutPause(h: usize) -> u32 { mix::with(h, |v| v.on = false).map_or(5, |_| 0) }
    fn waveOutRestart(h: usize) -> u32 { let r = mix::with(h, |v| v.on = true).map_or(5, |_| 0); mix::wake(); r }
    fn waveOutClose(h: usize) -> u32 {
        let Some(o) = out(h) else { return 5 };
        if mix::with(h, |v| !v.queue.is_empty()) == Some(true) { return 33; }
        mix::close(h);
        st(|_| OUTS.retain(|o| o.id != h));
        tell(o, 0x3BC, 0);
        0
    }
    /// `MMTIME` in campioni (2), millesimi (1) o byte (4), come chiede.
    fn waveOutGetPosition(h: usize, p: *mut [u32; 2], _n: u32) -> u32 {
        let Some(o) = out(h) else { return 5 };
        let (now, s) = mix::with(h, |v| (if v.queue.is_empty() { 0 } else { v.at >> 32 }, v.shape)).unwrap_or_default();
        let n = (o.played + now) as u32;
        (*p)[1] = match (*p)[0] { 2 => n, 1 => (n as u64 * 1000 / s.rate.max(1) as u64) as u32, _ => { (*p)[0] = 4; n.wrapping_mul(s.frame()) } };
        0
    }
    fn waveOutGetVolume(h: usize, v: *mut u32) -> u32 {
        let g = mix::with(h, |v| v.gain).unwrap_or([1.0; 2]);
        *v = (g[0] * 65535.0) as u32 | ((g[1] * 65535.0) as u32) << 16;
        0
    }
    fn waveOutSetVolume(h: usize, g: u32) -> u32 { mix::with(h, |v| v.gain = [(g & 0xFFFF) as f32 / 65535.0, (g >> 16) as f32 / 65535.0]); 0 }
    fn waveOutGetErrorTextW(_e: u32, p: *mut u16, n: u32) -> u32 { if n > 0 { *p = 0; } 0 }
    fn waveOutGetErrorTextA(_e: u32, p: *mut u8, n: u32) -> u32 { if n > 0 { *p = 0; } 0 }

    // Microfono: nessuno, finché la persona non può dire di sì.
    fn waveInGetNumDevs() -> u32 { 0 }
    fn waveInGetDevCapsW(_i: usize, _p: usize, _n: u32) -> u32 { 2 }
    fn waveInOpen(_o: usize, _d: u32, _f: usize, _t: usize, _a: usize, _k: u32) -> u32 { 2 }
    fn waveInClose(_h: usize) -> u32 { 5 }
    fn waveInStart(_h: usize) -> u32 { 5 }
    fn waveInReset(_h: usize) -> u32 { 5 }
    fn waveInAddBuffer(_h: usize, _p: usize, _n: u32) -> u32 { 5 }
    fn waveInPrepareHeader(_h: usize, _p: usize, _n: u32) -> u32 { 5 }
    fn waveInUnprepareHeader(_h: usize, _p: usize, _n: u32) -> u32 { 5 }

    fn timeGetTime() -> u32 { GetTickCount64() as u32 }
}
