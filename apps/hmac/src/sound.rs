//! Il suono (CoreAudio): un'uscita sola, quella del sistema. Chi suona dà una funzione che riempie dei campioni; un thread la chiama e manda
//! tutto alla presa di PulseAudio, da dove passa al nostro motore. Senza presa il tempo passa lo stesso, muto.
use crate::cf::new;
use crate::objc::*;
use crate::*;
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicBool, AtomicI32, Ordering::SeqCst};

/// Una sigla di quattro lettere.
const fn q(s: &[u8; 4]) -> u32 { u32::from_be_bytes(*s) }
const UNKNOWN: i32 = q(b"who?") as i32;
const HZ: f64 = 48000.0;
/// L'uscita e il suo flusso; 1 è il sistema stesso.
const OUT: u32 = 2;
const FLOW: u32 = 3;
/// Campioni per volta, e quanto li sente dopo chi ascolta (motore del sistema).
const TURN: usize = 512;
const LATE: i64 = 80_000_000;

/// `AudioStreamBasicDescription`.
#[repr(C)] #[derive(Clone, Copy)]
struct Form { hz: f64, kind: u32, flags: u32, packet: u32, frames: u32, frame: u32, ch: u32, bits: u32, _z: u32 }
/// Numeri con la virgola, uno accanto all'altro: il formato dell'uscita.
const OURS: Form = Form { hz: HZ, kind: q(b"lpcm"), flags: 9, packet: 8, frames: 1, frame: 8, ch: 2, bits: 32, _z: 0 };
/// `AudioTimeStamp`.
#[repr(C)] pub struct Stamp { sample: f64, host: u64, rate: f64, _word: u64, _smpte: [u32; 6], flags: u32, _z: u32 }
/// `AudioBufferList`, con posto per tutti i canali.
#[repr(C)] pub struct Bufs { n: u32, _z: u32, b: [Buf; 8] }
#[repr(C)] #[derive(Clone, Copy)]
struct Buf { ch: u32, bytes: u32, at: *mut u8 }

type Render = unsafe extern "C" fn(usize, *mut u32, *const Stamp, u32, u32, *mut Bufs) -> i32;
type Proc = unsafe extern "C" fn(u32, *const Stamp, *const Bufs, *const Stamp, *mut Bufs, *const Stamp, usize) -> i32;
/// Un pezzo che suona (`AudioUnit`), o una funzione appesa all'uscita (`AudioDeviceIOProcID`).
struct Unit { form: Form, render: Option<Render>, proc: Option<Proc>, with: usize, vol: f32, run: AtomicBool, fd: AtomicI32, thread: *mut thread::Thread, at: f64 }
unsafe fn unit<'a>(u: usize) -> &'a mut Unit { &mut *(u as *mut Unit) }
fn fresh() -> Unit { Unit { form: OURS, render: None, proc: None, with: 0, vol: 1.0, run: AtomicBool::new(false), fd: AtomicI32::new(-1), thread: null_mut(), at: 0.0 } }

/// Un campione di quel formato, fra -1 e 1.
unsafe fn one(f: &Form, p: *const u8) -> f32 {
    let n = (f.bits as usize).div_ceil(8);
    let mut b = [0u8; 8];
    core::ptr::copy_nonoverlapping(p, b.as_mut_ptr(), n.min(8));
    if f.flags & 2 != 0 { b[..n].reverse(); }
    match (f.flags & 1, n) {
        (1, 8) => f64::from_le_bytes(b) as f32,
        (1, _) => f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
        (_, 1) if f.flags & 4 == 0 => (b[0] as f32 - 128.0) / 128.0,
        _ => ((i64::from_le_bytes(b) << (64 - 8 * n)) >> 32) as f32 / 2147483648.0,
    }
}
impl Unit {
    /// I prossimi `n` campioni, chiesti al programma, uno accanto all'altro.
    unsafe fn pull(&mut self, n: usize, when: u64, room: &mut Vec<u8>) -> Vec<f32> {
        let f = self.form;
        let (ch, apart) = (f.ch as usize, f.flags & 32 != 0);
        // Con i canali separati `frame` è la misura di un campione solo.
        let (lists, wide) = (if apart { ch } else { 1 }, f.frame as usize * n);
        room.clear(); room.resize(lists * wide + 16, 0);
        let base = room.as_mut_ptr().add(room.as_ptr().align_offset(16));
        let mut b = Bufs { n: lists as u32, _z: 0, b: [Buf { ch: 0, bytes: 0, at: null_mut() }; 8] };
        for i in 0..lists { b.b[i] = Buf { ch: if apart { 1 } else { f.ch }, bytes: wide as u32, at: base.add(i * wide) }; }
        let t = Stamp { sample: self.at, host: when, rate: 1.0, _word: 0, _smpte: [0; 6], flags: 7, _z: 0 };
        self.at += n as f64;
        let (mut flags, mut ok) = (0u32, false);
        if let Some(r) = self.render { ok = r(self.with, &mut flags, &t, 0, n as u32, &mut b) == 0; }
        if let Some(p) = arm::fun(self.proc) { ok = p(OUT, &t, &Bufs { n: 0, ..core::ptr::read(&b) }, &t, &mut b, &t, self.with) == 0; }
        // `kAudioUnitRenderAction_OutputIsSilence`.
        if !ok || flags & 16 != 0 { return alloc::vec![0.0; n * ch]; }
        let step = f.frame as usize / if apart { 1 } else { ch };
        (0..n * ch).map(|i| { let (k, c) = (i / ch, i % ch); let x = &b.b[if apart { c } else { 0 }]; let o = if apart { k * step } else { i * step }; if x.at.is_null() || o + step > x.bytes as usize { 0.0 } else { one(&f, x.at.add(o)) * self.vol } }).collect()
    }
}

/// Un comando, o dei campioni, nella presa. Falso se dall'altra parte non c'è più nessuno.
unsafe fn give(fd: i32, to: u32, b: &[u8]) -> bool {
    let mut m = Vec::with_capacity(20 + b.len());
    for v in [b.len() as u32, to, 0, 0, 0] { m.extend(v.to_be_bytes()); }
    m.extend_from_slice(b);
    let mut at = 0;
    while at < m.len() { match raw!(44, fd, m.as_ptr().add(at), m.len() - at, 0x4000, 0, 0) { n if n > 0 => at += n as usize, -4 => {} _ => return false } }
    true
}
/// La presa si è chiusa, o il suono non c'è più.
const CLOSED: u32 = 64;
/// Quello che è arrivato; se non c'è niente aspetta fino a `ms`.
unsafe fn hear(fd: i32, buf: &mut Vec<u8>, ms: i32) -> Option<(u32, u32, Vec<u32>)> {
    loop {
        if buf.len() >= 20 {
            let be = |i: usize| u32::from_be_bytes([buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]);
            let n = 20 + be(0) as usize;
            if buf.len() >= n {
                let v: Vec<u32> = buf[20..n].chunks(5).take_while(|c| c[0] == b'L' && c.len() == 5).map(|c| u32::from_be_bytes([c[1], c[2], c[3], c[4]])).collect();
                buf.drain(..n);
                if v.len() < 2 { continue; }
                return Some((v[0], v[1], v[2..].to_vec()));
            }
        }
        let mut p = [fd as u32, 1];
        if raw!(7, p.as_mut_ptr(), 1, ms) <= 0 { return None; }
        let mut b = [0u8; 4096];
        let n = raw!(0, fd, b.as_mut_ptr(), b.len());
        if n <= 0 { return Some((CLOSED, 0, Vec::new())); }
        buf.extend_from_slice(&b[..n as usize]);
    }
}
/// Un valore col suo tipo davanti.
fn u(m: &mut Vec<u8>, v: &[u32]) { for v in v { m.push(b'L'); m.extend(v.to_be_bytes()); } }
/// Apre un suono: la presa, il suo numero e quanti byte vuole subito.
unsafe fn dial(hz: u32, ch: u8, buf: &mut Vec<u8>) -> Option<(i32, u32, usize)> {
    let fd = way::dial("/run/user/1000/pulse/native");
    if fd < 0 { return None; }
    let mut go = || {
        const NO: u32 = u32::MAX;
        let mut m = Vec::new();
        u(&mut m, &[8, 0, 21]); m.push(b'x'); m.extend(256u32.to_be_bytes()); m.extend([0; 256]);
        if !give(fd, NO, &m) || hear(fd, buf, 2000)?.0 != 2 { return None; }
        m.clear(); u(&mut m, &[9, 1]); m.extend(b"PN");
        if !give(fd, NO, &m) || hear(fd, buf, 2000)?.0 != 2 { return None; }
        // Numeri con la virgola; un decimo di secondo in coda; parte subito e non si ferma se manca qualcosa.
        let tenth = hz / 10 * ch as u32 * 4;
        let map: &[u8] = [&[0][..], &[1, 2], &[1, 2, 3], &[1, 2, 5, 6], &[1, 2, 3, 5, 6], &[1, 2, 3, 7, 5, 6], &[1, 2, 3, 7, 4, 5, 6], &[1, 2, 3, 7, 5, 6, 10, 11]][ch as usize - 1];
        m.clear(); u(&mut m, &[3, 2]); m.extend([b'a', 5, ch]); m.extend(hz.to_be_bytes()); m.extend([b'm', ch]); m.extend(map);
        u(&mut m, &[NO]); m.push(b'N'); u(&mut m, &[NO]); m.push(b'0'); u(&mut m, &[tenth, 0, tenth / 8, 0]);
        m.extend([b'v', ch]); for _ in 0..ch { m.extend(0x10000u32.to_be_bytes()); }
        m.extend(b"000000001PN000000"); m.extend(b"0"); m.extend([b'B', 0]);
        if !give(fd, NO, &m) { return None; }
        loop { let (c, t, v) = hear(fd, buf, 2000)?; if t == 2 { return if c == 2 { Some((fd, *v.first()?, *v.get(2)? as usize)) } else { None }; } }
    };
    let r = go();
    if r.is_none() { raw!(3, fd); }
    r
}
/// Il thread che suona, finché non lo si ferma.
unsafe extern "C" fn play(o: usize) -> usize {
    let me = unit(o);
    let (hz, ch) = (me.form.hz, me.form.ch as usize);
    let (mut buf, mut room) = (Vec::new(), Vec::new());
    let line = dial(hz as u32, ch as u8, &mut buf);
    me.fd.store(line.map_or(-1, |l| l.0), SeqCst);
    let ns = |frames: usize| (frames as f64 * 1e9 / hz) as i64;
    // Campioni dati e campioni chiesti; il campione 0 si sente a `zero`.
    let (first, mut sent) = (line.map_or(0, |l| l.2 / ch / 4), 0);
    let (mut asked, mut zero, mut live) = (first, time::nanos(1) as i64 + LATE, line);
    while me.run.load(SeqCst) {
        if let Some((fd, id, _)) = live {
            if asked < sent + TURN {
                match hear(fd, &mut buf, 200) {
                    Some((61, _, v)) if v.first() == Some(&id) => {
                        asked += v.get(1).map_or(0, |b| *b as usize) / ch / 4;
                        // Quello che ha già preso si sente fra poco: così il nostro orologio segue il suo, senza scatti.
                        let is = time::nanos(1) as i64 + LATE - ns(asked - first);
                        zero = if (is - zero).abs() > 40_000_000 { is } else { zero + (is - zero) / 16 };
                    }
                    Some((CLOSED | 0, ..)) => { raw!(3, me.fd.swap(-1, SeqCst)); (live, zero) = (None, time::nanos(1) as i64 - ns(sent)); }
                    _ => {}
                }
                continue;
            }
            let b: Vec<u8> = me.pull(TURN, (zero + ns(sent)) as u64, &mut room).iter().flat_map(|v| v.to_le_bytes()).collect();
            if me.run.load(SeqCst) { give(fd, id, &b); }
        } else {
            let wait = zero + ns(sent) - 20_000_000 - time::nanos(1) as i64;
            if wait > 0 { time::usleep((wait / 1000) as u32); continue; }
            me.pull(TURN, (zero + ns(sent)) as u64, &mut room);
        }
        sent += TURN;
    }
    0
}
unsafe fn begin(o: usize) -> i32 {
    if unit(o).run.load(SeqCst) { return 0; }
    end(o);
    unit(o).run.store(true, SeqCst);
    thread::pthread_create(&mut unit(o).thread, core::ptr::null(), play as usize, o)
}
/// Quando torna, la funzione del programma non gira più (se non è lei a fermarsi: allora il thread si aspetta la prossima volta).
unsafe fn end(o: usize) -> i32 {
    let me = unit(o);
    me.run.store(false, SeqCst);
    let fd = me.fd.load(SeqCst);
    if fd >= 0 { raw!(48, fd, 2); }
    if me.thread.is_null() || thread::pthread_self() == me.thread { return 0; }
    thread::pthread_join(core::mem::replace(&mut me.thread, null_mut()), null_mut());
    let fd = me.fd.swap(-1, SeqCst);
    if fd >= 0 { raw!(3, fd); }
    0
}

fn raw_of<T>(v: &T) -> Vec<u8> { unsafe { core::slice::from_raw_parts(v as *const T as *const u8, size_of::<T>()).to_vec() } }
/// Due casse, sinistra e destra (`AudioChannelLayout`).
fn layout() -> Vec<u8> { let mut v = raw_of(&[0u32, 0, 2]); for c in [1u32, 2] { v.extend(raw_of(&[c, 0, 0, 0, 0])); } v }
/// Quello che si sa di un oggetto dell'audio.
unsafe fn about(o: u32, what: u32, side: u32) -> Option<Vec<u8>> {
    let input = side == q(b"inpt");
    let w = what.to_be_bytes();
    let name = |s: &str| Some(raw_of(&new(s)));
    let range = [HZ, HZ];
    Some(match (o, &w) {
        (1, b"dev#") => raw_of(&OUT), (1, b"dOut" | b"sOut" | b"uidd") => raw_of(&OUT), (1, b"dIn ") => raw_of(&0u32),
        (_, b"clas") => raw_of(&q(match o { 1 => b"asys", OUT => b"adev", _ => b"astr" })),
        (OUT, b"lnam" | b"muid") => return name("HaikuOS"), (OUT, b"uid ") => return name("haiku-out"), (OUT, b"lmak") => return name("HaikuOS"), (OUT, b"name") => b"HaikuOS\0".to_vec(),
        (OUT, b"stm#" | b"ownd") => if input { Vec::new() } else { raw_of(&FLOW) },
        (OUT, b"slay") => raw_of(&[if input { 0u32 } else { 1 }, 0, 2, 0, 0, 0]),
        (OUT, b"livn") => raw_of(&1u32), (OUT, b"dflt" | b"sflt") => raw_of(&(!input as u32)), (OUT, b"tran") => raw_of(&q(b"bltn")), (OUT, b"oink") => raw_of(&-1i32),
        (OUT | FLOW, b"ltnc") | (OUT, b"saft" | b"goin" | b"gone" | b"hidn") => raw_of(&0u32),
        (OUT, b"fsiz") => raw_of(&(TURN as u32)), (OUT, b"fsz#") => raw_of(&[TURN as f64; 2]), (OUT, b"nsrt") => raw_of(&HZ), (OUT, b"nsr#") => raw_of(&range),
        (OUT, b"dch2") => raw_of(&[1u32, 2]), (OUT, b"srnd") => layout(), (OUT, b"mix?") => raw_of(&1u32),
        (OUT, b"sfmt") | (FLOW, b"sfmt" | b"pft ") => raw_of(&OURS), (FLOW, b"sdir") => raw_of(&0u32), (FLOW, b"schn") => raw_of(&1u32), (FLOW, b"term") => raw_of(&q(b"spkr")),
        (FLOW, b"sfma" | b"pfta") => { let mut v = raw_of(&OURS); v.extend(raw_of(&range)); v }
        _ => return None,
    })
}
/// Dà quello che ci sta e dice quanto era.
unsafe fn hand(v: Option<Vec<u8>>, n: *mut u32, to: *mut u8) -> i32 {
    let Some(v) = v else { return UNKNOWN };
    let k = v.len().min(*n as usize);
    core::ptr::copy_nonoverlapping(v.as_ptr(), to, k); *n = k as u32; 0
}
/// Una proprietà di un pezzo che suona.
unsafe fn trait_of(o: usize, what: u32, side: u32) -> Option<Vec<u8>> {
    Some(match what {
        8 => raw_of(if side == 1 { &unit(o).form } else { &OURS }), 12 => raw_of(&0f64), 14 => raw_of(&4096u32), 19 => layout(), 2000 => raw_of(&OUT),
        2001 => raw_of(&(unit(o).run.load(SeqCst) as u32)), 2003 | 2006 => raw_of(&((side == 2) as u32)), w => return about(OUT, w, 0),
    })
}

// SAFETY (tutto il modulo): i puntatori li dà il programma, come sul Mac; un `Unit` vive finché non lo si butta, e il suo thread finisce prima.
c! {
    fn AudioObjectHasProperty(o: u32, a: *const [u32; 3]) -> bool { about(o, (*a)[0], (*a)[1]).is_some() }
    fn AudioObjectIsPropertySettable(o: u32, a: *const [u32; 3], out: *mut u8) -> i32 { *out = 0; if AudioObjectHasProperty(o, a) { 0 } else { UNKNOWN } }
    fn AudioObjectGetPropertyDataSize(o: u32, a: *const [u32; 3], _n: u32, _q: usize, out: *mut u32) -> i32 { let Some(v) = about(o, (*a)[0], (*a)[1]) else { return UNKNOWN }; *out = v.len() as u32; 0 }
    fn AudioObjectGetPropertyData(o: u32, a: *const [u32; 3], _n: u32, _q: usize, n: *mut u32, to: *mut u8) -> i32 { hand(about(o, (*a)[0], (*a)[1]), n, to) }
    fn AudioObjectSetPropertyData(o: u32, a: *const [u32; 3], _n: u32, _q: usize, _m: u32, _v: usize) -> i32 { if (*a)[0] == q(b"rnlp") || AudioObjectHasProperty(o, a) { 0 } else { UNKNOWN } }
    fn AudioDeviceCreateIOProcID(_d: u32, p: Option<Proc>, with: usize, out: *mut usize) -> i32 { *out = Box::into_raw(Box::new(Unit { proc: p, with, ..fresh() })) as usize; 0 }
    fn AudioDeviceDestroyIOProcID(_d: u32, o: usize) -> i32 { AudioComponentInstanceDispose(o) }
    fn AudioDeviceStart(_d: u32, o: usize) -> i32 { begin(o) }
    fn AudioDeviceStop(_d: u32, o: usize) -> i32 { end(o) }

    // Di pezzi ce n'è uno: l'uscita, coi suoi tre nomi.
    fn AudioComponentFindNext(after: usize, d: *const [u32; 5]) -> usize { let d = &*d; (after == 0 && [0, q(b"auou")].contains(&d[0]) && [0, q(b"def "), q(b"ahal"), q(b"sys ")].contains(&d[1])) as usize }
    fn AudioComponentCount(d: *const [u32; 5]) -> u32 { AudioComponentFindNext(0, d) as u32 }
    fn AudioComponentGetDescription(_c: usize, d: *mut [u32; 5]) -> i32 { *d = [q(b"auou"), q(b"ahal"), q(b"appl"), 0, 0]; 0 }
    fn AudioComponentCopyName(_c: usize, out: *mut Ref) -> i32 { *out = new("HaikuOS: AudioOutput"); 0 }
    fn AudioComponentInstanceNew(c: usize, out: *mut usize) -> i32 { if c == 0 { return -3000; } *out = Box::into_raw(Box::new(fresh())) as usize; 0 }
    fn AudioComponentInstanceDispose(o: usize) -> i32 { if o != 0 { end(o); drop(Box::from_raw(o as *mut Unit)); } 0 }
    fn AudioUnitGetPropertyInfo(o: usize, w: u32, side: u32, _e: u32, n: *mut u32, can: *mut u8) -> i32 { let Some(v) = trait_of(o, w, side) else { return -10879 }; if !n.is_null() { *n = v.len() as u32; } if !can.is_null() { *can = (w == 8) as u8; } 0 }
    fn AudioUnitGetProperty(o: usize, w: u32, side: u32, _e: u32, to: *mut u8, n: *mut u32) -> i32 { if hand(trait_of(o, w, side), n, to) == 0 { 0 } else { -10879 } }
    fn AudioUnitSetProperty(o: usize, w: u32, side: u32, _e: u32, v: *const u8, n: u32) -> i32 {
        let me = unit(o);
        match w {
            8 if side == 1 && n >= 40 => { let f = *(v as *const Form); if f.kind != q(b"lpcm") || !(1..=8).contains(&f.ch) || !(1000.0..=768000.0).contains(&f.hz) || !(1..=64).contains(&f.bits) || f.frame == 0 { return -10868; } me.form = f; }
            23 if n >= 16 => { let p = v as *const usize; (me.render, me.with) = (core::mem::transmute::<usize, Option<Render>>(arm::to(*p)), *p.add(1)); }
            _ => {}
        }
        0
    }
    fn AudioUnitSetParameter(o: usize, w: u32, _s: u32, _e: u32, v: f32, _at: u32) -> i32 { if w == 14 { unit(o).vol = v.clamp(0.0, 1.0); } 0 }
    fn AudioUnitGetParameter(o: usize, w: u32, _s: u32, _e: u32, v: *mut f32) -> i32 { *v = if w == 14 { unit(o).vol } else { 0.0 }; 0 }
    fn AudioOutputUnitStart(o: usize) -> i32 { begin(o) }
    fn AudioOutputUnitStop(o: usize) -> i32 { end(o) }
    fn AudioGetCurrentHostTime() -> u64 { time::nanos(1) }
    fn AudioGetHostClockFrequency() -> f64 { 1e9 }
    fn AudioConvertHostTimeToNanos(t: u64) -> u64 { t }
    fn AudioConvertNanosToHostTime(t: u64) -> u64 { t }
}
none! {
    0: AudioObjectAddPropertyListener AudioObjectRemovePropertyListener AudioObjectAddPropertyListenerBlock AudioObjectRemovePropertyListenerBlock AudioUnitInitialize AudioUnitUninitialize AudioUnitReset AudioUnitAddRenderNotify AudioUnitRemoveRenderNotify AudioUnitAddPropertyListener AudioUnitRemovePropertyListener AudioUnitRemovePropertyListenerWithUserData;
    -10879: AudioUnitRender AudioFormatGetProperty AudioFormatGetPropertyInfo;
}
