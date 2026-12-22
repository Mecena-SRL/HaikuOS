//! DirectSound: memorie di suono che il programma riempie mentre girano, quante ne vuole. Le suona `mix.rs`.
use crate::*;
use alloc::boxed::Box;
use core::sync::atomic::AtomicU32;
use mix::Shape;

type Guid = [u8; 16];
/// Il primo numero basta a distinguerli: `IUnknown`, `IDirectSound` 1 e 8, il suono 1 e 8, gli avvisi.
const UNKNOWN: u32 = 0;
const DEVICE: [u32; 2] = [0x279A_FA83, 0xC50A_7E93];
const BUFFER: [u32; 2] = [0x279A_FA85, 0x6825_A449];
const NOTIFY: u32 = 0xB021_0783;
/// Non c'è, argomenti sbagliati, forma che non si suona, non è il momento.
const NO_FACE: u32 = 0x8000_4002;
const BAD: u32 = 0x8007_0057;
const SHAPE: u32 = 0x8878_0064;

const STATE: u32 = 0x8878_0032;

/// Una tabella di funzioni di COM.
struct Table<const N: usize>([*const (); N]);
// SAFETY: solo indirizzi di funzioni.
unsafe impl<const N: usize> Sync for Table<N> {}

#[repr(C)]
struct Device { table: &'static Table<12>, refs: AtomicU32 }
#[repr(C)]
struct Buffer { table: &'static Table<24>, note: &'static Table<4>, refs: AtomicU32, voice: usize, data: Vec<u8>, form: Vec<u8>, shape: Shape, flags: u32, volume: i32, pan: i32 }

unsafe fn first(g: *const Guid) -> u32 { (g as *const u32).read_unaligned() }
unsafe fn set<T>(p: *mut T, v: T) { if !p.is_null() { p.write_unaligned(v); } }

macro_rules! table {
    ($($f:ident)*) => { Table([$($f as *const ()),*]) };
}
macro_rules! com {
    ($($(#[$m:meta])* fn $n:ident($($a:ident: $t:ty),*) -> $r:ty $b:block)*) => { $($(#[$m])* unsafe extern "system" fn $n($($a: $t),*) -> $r $b)* };
}

static DEVICE_TABLE: Table<12> = table!(dev_ask dev_add dev_release dev_buffer dev_caps dev_twin dev_level fine fine_out dev_say fine_out dev_true);
static BUFFER_TABLE: Table<24> = table!(buf_ask buf_add buf_release buf_caps buf_where buf_form buf_volume buf_pan buf_rate buf_state fine_3 buf_lock buf_play buf_go
    buf_shape buf_set_volume buf_set_pan buf_set_rate buf_stop buf_unlock fine none_4 fine_3 none_5);
static NOTE_TABLE: Table<4> = table!(note_ask note_add note_release note_set);

/// Il formato di `form`, o quello di sempre se non c'è.
unsafe fn form_of(f: *const u8) -> Option<(Shape, Vec<u8>)> {
    if f.is_null() {
        let mut v = alloc::vec![0u8; 18];
        for (o, x) in [(0, 1u16), (2, 2), (4, 48_000), (8, 0xEE00), (10, 2), (12, 4), (14, 16)] { v[o..o + 2].copy_from_slice(&x.to_le_bytes()); }
        return Some((Shape { ch: 2, rate: 48_000, bits: 16, float: false }, v));
    }
    let more = if (f as *const u16).read_unaligned() == 1 { 0 } else { (f.add(16) as *const u16).read_unaligned() as usize };
    let mut v = core::slice::from_raw_parts(f, 16).to_vec();
    v.extend((more as u16).to_le_bytes());
    v.extend_from_slice(core::slice::from_raw_parts(f.add(18), more));
    Some((Shape::read(f)?, v))
}
/// Volume e bilanciamento, in centesimi di decibel.
unsafe fn gains(b: &Buffer) {
    let g = |v: i32| if v <= -10_000 { 0.0 } else { libm::powf(10.0, v as f32 / 2000.0) };
    let g = [g(b.volume - b.pan.max(0)), g(b.volume + b.pan.min(0))];
    mix::with(b.voice, |v| v.gain = g);
}
unsafe fn device(out: *mut *mut Device, from: usize) -> u32 {
    if out.is_null() || from != 0 { return BAD; }
    *out = Box::into_raw(Box::new(Device { table: &DEVICE_TABLE, refs: AtomicU32::new(1) }));
    0
}

com! {
    fn fine(_t: usize) -> u32 { 0 }
    fn fine_3(_t: usize, _a: usize, _b: usize) -> u32 { 0 }
    fn fine_out(_t: usize, _a: usize) -> u32 { 0 }
    fn none_4(_t: usize, _a: usize, _b: usize, _c: usize) -> u32 { NO_FACE }
    fn none_5(_t: usize, _a: usize, _b: usize, _c: usize, _d: usize) -> u32 { NO_FACE }

    fn dev_ask(t: *mut Device, g: *const Guid, out: *mut usize) -> u32 {
        let ok = first(g) == UNKNOWN || DEVICE.contains(&first(g));
        *out = if ok { dev_add(t); t as usize } else { 0 };
        if ok { 0 } else { NO_FACE }
    }
    fn dev_add(t: *mut Device) -> u32 { (*t).refs.fetch_add(1, Ordering::Relaxed) + 1 }
    fn dev_release(t: *mut Device) -> u32 {
        let n = (*t).refs.fetch_sub(1, Ordering::AcqRel) - 1;
        if n == 0 { drop(Box::from_raw(t)); }
        n
    }
    /// `DSBUFFERDESC`: come (1: il suono principale, che qui è finto), quanti byte, la forma.
    fn dev_buffer(_t: *mut Device, d: *const u8, out: *mut *mut Buffer, _o: usize) -> u32 {
        let at = |o: usize| (d.add(o) as *const u32).read_unaligned();
        let (flags, n, f) = (at(4), at(8), (d.add(16) as *const usize).read_unaligned() as *const u8);
        let main = flags & 1 != 0;
        if out.is_null() || main != f.is_null() || !main && !(4..=0x0FFF_FFFF).contains(&n) { return BAD; }
        let Some((shape, form)) = form_of(f) else { return SHAPE };
        let quiet = if shape.bits == 8 { 128 } else { 0 };
        let data = if main { Vec::new() } else { alloc::vec![quiet; (n / shape.frame() * shape.frame()) as usize] };
        let voice = if main { 0 } else { mix::open(shape, Some((data.as_ptr(), data.len() as u32 / shape.frame(), false))) };
        *out = Box::into_raw(Box::new(Buffer { table: &BUFFER_TABLE, note: &NOTE_TABLE, refs: AtomicU32::new(1), voice, data, form, shape, flags, volume: 0, pan: 0 }));
        0
    }
    /// `DSCAPS`: tutte le forme, un suono principale.
    fn dev_caps(_t: *mut Device, p: *mut u32) -> u32 {
        let n = (*p as usize / 4).min(24);
        (1..n).for_each(|i| *p.add(i) = 0);
        for (i, v) in [(1, 0xF5F), (2, 4000), (3, 192_000), (4, 1)] { if i < n { *p.add(i) = v; } }
        0
    }
    /// Lo stesso suono, che si suona a parte.
    fn dev_twin(_t: *mut Device, b: *const Buffer, out: *mut *mut Buffer) -> u32 {
        let (b, data) = (&*b, (*b).data.clone());
        let voice = mix::open(b.shape, Some((data.as_ptr(), data.len() as u32 / b.shape.frame(), false)));
        let new = Box::new(Buffer { table: b.table, note: b.note, refs: AtomicU32::new(1), voice, data, form: b.form.clone(), shape: b.shape, flags: b.flags, volume: b.volume, pan: b.pan });
        gains(&new);
        *out = Box::into_raw(new);
        0
    }
    fn dev_level(_t: usize, _h: Hwnd, _l: u32) -> u32 { 0 }
    /// Due casse.
    fn dev_say(_t: usize, p: *mut u32) -> u32 { *p = 0x14_0004; 0 }
    fn dev_true(_t: usize, p: *mut u32) -> u32 { *p = 0; 0 }

    fn buf_ask(t: *mut Buffer, g: *const Guid, out: *mut usize) -> u32 {
        let k = first(g);
        *out = if k == UNKNOWN || BUFFER.contains(&k) { t as usize } else if k == NOTIFY && (*t).voice != 0 { &raw mut (*t).note as usize } else { 0 };
        if *out == 0 { return NO_FACE; }
        buf_add(t);
        0
    }
    fn buf_add(t: *mut Buffer) -> u32 { (*t).refs.fetch_add(1, Ordering::Relaxed) + 1 }
    fn buf_release(t: *mut Buffer) -> u32 {
        let n = (*t).refs.fetch_sub(1, Ordering::AcqRel) - 1;
        if n == 0 {
            mix::close((*t).voice);
            drop(Box::from_raw(t));
        }
        n
    }
    fn buf_caps(t: *mut Buffer, p: *mut [u32; 5]) -> u32 { *p = [20, (*t).flags, (*t).data.len() as u32, 0, 0]; 0 }
    fn buf_where(t: *mut Buffer, play: *mut u32, write: *mut u32) -> u32 {
        let (b, (a, w)) = (&*t, mix::cursor((*t).voice));
        let n = (b.data.len() as u64 / b.shape.frame() as u64).max(1);
        set(play, (a % n) as u32 * b.shape.frame());
        set(write, (w % n) as u32 * b.shape.frame());
        0
    }
    fn buf_form(t: *mut Buffer, p: *mut u8, n: u32, need: *mut u32) -> u32 {
        let f = &(*t).form;
        if !p.is_null() { core::ptr::copy_nonoverlapping(f.as_ptr(), p, f.len().min(n as usize)); }
        set(need, f.len() as u32);
        0
    }
    fn buf_volume(t: *mut Buffer, p: *mut i32) -> u32 { *p = (*t).volume; 0 }
    fn buf_pan(t: *mut Buffer, p: *mut i32) -> u32 { *p = (*t).pan; 0 }
    fn buf_rate(t: *mut Buffer, p: *mut u32) -> u32 { *p = mix::with((*t).voice, |v| v.shape.rate).unwrap_or((*t).shape.rate); 0 }
    /// 1 suona, 4 ricomincia da sé.
    fn buf_state(t: *mut Buffer, p: *mut u32) -> u32 {
        *p = mix::with((*t).voice, |v| v.on as u32 * if v.ring.is_some_and(|r| r.2) { 5 } else { 1 }).unwrap_or(0);
        0
    }
    /// I byte da riempire, in uno o due pezzi se si passa dalla fine: 1 da dove si suona, 2 tutto.
    fn buf_lock(t: *mut Buffer, from: u32, n: u32, a: *mut *mut u8, an: *mut u32, b: *mut *mut u8, bn: *mut u32, how: u32) -> u32 {
        let all = (*t).data.len() as u32;
        let mut from = from;
        if how & 1 != 0 { buf_where(t, core::ptr::null_mut(), &mut from); }
        let n = if how & 2 != 0 { all } else { n };
        if (*t).voice == 0 { return STATE; }
        if from >= all || n > all || a.is_null() || an.is_null() { return BAD; }
        let (p, one) = ((*t).data.as_mut_ptr(), n.min(all - from));
        (*a, *an) = (p.add(from as usize), one);
        set(b, if one < n && !b.is_null() { p } else { core::ptr::null_mut() });
        set(bn, n - one);
        0
    }
    fn buf_unlock(_t: usize, _a: usize, _n: u32, _b: usize, _m: u32) -> u32 { 0 }
    fn buf_play(t: *mut Buffer, _r: u32, _p: u32, how: u32) -> u32 {
        mix::with((*t).voice, |v| {
            let Some(r) = &mut v.ring else { return };
            r.2 = how & 1 != 0;
            // Finito, si riparte dall'inizio.
            if v.at >> 32 >= r.1 as u64 && !v.on { v.at %= (r.1 as u64) << 32; }
            v.start();
        });
        mix::wake();
        0
    }
    fn buf_stop(t: *mut Buffer) -> u32 { mix::with((*t).voice, |v| v.on = false); 0 }
    fn buf_go(t: *mut Buffer, at: u32) -> u32 {
        if at >= (*t).data.len() as u32 { return BAD; }
        let at = (at / (*t).shape.frame()) as u64;
        mix::with((*t).voice, |v| { v.at = at << 32; v.start_at(at) });
        0
    }
    /// Solo del suono principale: qui non cambia niente, ognuno suona alla sua frequenza.
    fn buf_shape(t: *mut Buffer, f: *const u8) -> u32 {
        if (*t).voice != 0 { return STATE; }
        let Some((shape, form)) = form_of(f) else { return SHAPE };
        ((*t).shape, (*t).form) = (shape, form);
        0
    }
    fn buf_set_volume(t: *mut Buffer, v: i32) -> u32 { (*t).volume = v.clamp(-10_000, 0); gains(&*t); 0 }
    fn buf_set_pan(t: *mut Buffer, v: i32) -> u32 { (*t).pan = v.clamp(-10_000, 10_000); gains(&*t); 0 }
    fn buf_set_rate(t: *mut Buffer, r: u32) -> u32 {
        let r = if r == 0 { (*t).shape.rate } else { r.clamp(100, 200_000) };
        mix::with((*t).voice, |v| v.shape.rate = r);
        0
    }

    fn note_ask(t: *mut u8, g: *const Guid, out: *mut usize) -> u32 { buf_ask(owner(t), g, out) }
    fn note_add(t: *mut u8) -> u32 { buf_add(owner(t)) }
    fn note_release(t: *mut u8) -> u32 { buf_release(owner(t)) }
    /// `DSBPOSITIONNOTIFY`: a che byte, che evento.
    fn note_set(t: *mut u8, n: u32, p: *const (u64, usize)) -> u32 {
        let b = owner(t);
        let size = (*b).shape.frame();
        let v: Vec<(u32, usize)> = (0..n as usize).map(|i| *p.add(i)).map(|(o, e)| (if o as u32 == u32::MAX { u32::MAX } else { o as u32 / size }, e)).collect();
        mix::with((*b).voice, |x| x.marks = v);
        0
    }
}
/// Il suono di cui `t` è la faccia per gli avvisi.
unsafe fn owner(t: *mut u8) -> *mut Buffer { t.sub(core::mem::offset_of!(Buffer, note)) as *mut Buffer }

w! {
    fn DirectSoundCreate(_g: usize, out: *mut *mut Device, from: usize) -> u32 { device(out, from) }
    fn DirectSoundCreate8(_g: usize, out: *mut *mut Device, from: usize) -> u32 { device(out, from) }
    /// L'uscita è una, quella di sempre.
    fn DirectSoundEnumerateA(f: extern "system" fn(usize, *const u8, *const u8, usize) -> i32, arg: usize) -> u32 { f(0, c"HaikuOS".as_ptr() as *const u8, c"".as_ptr() as *const u8, arg); 0 }
    fn DirectSoundEnumerateW(f: extern "system" fn(usize, *const u16, *const u16, usize) -> i32, arg: usize) -> u32 {
        let t: Vec<u16> = "HaikuOS\0".encode_utf16().collect();
        f(0, t.as_ptr(), t.as_ptr().add(7), arg);
        0
    }
    fn DirectSoundCaptureCreate(_g: usize, _o: usize, _u: usize) -> u32 { 0x8878_0078 }
    fn DirectSoundCaptureCreate8(_g: usize, _o: usize, _u: usize) -> u32 { 0x8878_0078 }
    fn DirectSoundCaptureEnumerateA(_f: usize, _a: usize) -> u32 { 0 }
    fn DirectSoundCaptureEnumerateW(_f: usize, _a: usize) -> u32 { 0 }
}
