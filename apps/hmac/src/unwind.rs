//! Risalire la pila: le eccezioni del C++, i `panic` di Rust, le tracce di un errore. Ogni funzione di un Mach-O dice come
//! tornare a chi l'ha chiamata in `__unwind_info` (una parola per funzione) o, se il caso è complicato, in `__eh_frame` (DWARF).
use crate::dyld::module;
use alloc::vec::Vec;
use crate::*;

/// Registri coi numeri di DWARF: 3 rbx, 6 rbp, 7 rsp, 12-15, 16 l'indirizzo dove si torna.
pub type Regs = [usize; 17];
/// Quello che le funzioni di C++ e Rust chiamano `_Unwind_Context`: una chiamata nella pila.
pub struct Frame { r: Regs, start: usize, lsda: usize, personality: usize, how: How, sharp: bool }
#[derive(Clone, Copy)]
enum How { Short(u32), Long(usize) }
/// La testa di un'eccezione; quello che segue è di chi l'ha lanciata.
#[repr(C)]
pub struct Thrown { pub class: u64, pub clean: Option<unsafe extern "C" fn(i32, *mut Thrown)>, stop: usize, mark: usize }
type Judge = unsafe extern "C" fn(i32, i32, u64, *mut Thrown, *mut Frame) -> i32;
type Stop = unsafe extern "C" fn(i32, i32, u64, *mut Thrown, *mut Frame, usize) -> i32;

pub unsafe fn rd<T: Copy>(p: usize) -> T { (p as *const T).read_unaligned() }
pub unsafe fn uleb(p: &mut usize) -> usize {
    let (mut v, mut s) = (0, 0);
    loop { let b: u8 = rd(*p); *p += 1; if s < 64 { v |= (b as usize & 127) << s; } s += 7; if b < 128 { return v; } }
}
pub unsafe fn sleb(p: &mut usize) -> isize {
    let a = *p;
    let v = uleb(p);
    let s = (*p - a) * 7;
    if s < 64 && rd::<u8>(*p - 1) & 64 != 0 { (v | usize::MAX << s) as isize } else { v as isize }
}
/// Un indirizzo scritto in uno dei modi di DWARF.
pub unsafe fn pointer(p: &mut usize, how: u8) -> usize {
    if how == 0xFF { return 0; }
    let at = *p;
    let v = match how & 15 { 1 => uleb(p), 9 => sleb(p) as usize, 2 => { *p += 2; rd::<u16>(at) as usize } 10 => { *p += 2; rd::<i16>(at) as usize } 3 => { *p += 4; rd::<u32>(at) as usize } 11 => { *p += 4; rd::<i32>(at) as usize } _ => { *p += 8; rd(at) } };
    if v == 0 { return 0; }
    let v = if how & 0x70 == 0x10 { v.wrapping_add(at) } else { v };
    if how & 0x80 != 0 { rd(v) } else { v }
}

/// Una voce di `__eh_frame` letta: dove comincia e quanto è lunga la funzione, e le istruzioni per risalire.
struct Entry { start: usize, len: usize, lsda: usize, personality: usize, code: usize, data: isize, first: (usize, usize), then: (usize, usize), signal: bool }
unsafe fn entry(at: usize) -> Option<Entry> {
    let head = |at: usize| { let n: u32 = rd(at); if n == u32::MAX { (at + 12, at + 12 + rd::<usize>(at + 4)) } else { (at + 4, at + 4 + n as usize) } };
    let (mut p, end) = head(at);
    let back: u32 = rd(p);
    if back == 0 { return None; }
    let (mut c, cend) = head(p - back as usize);
    p += 4;
    let version: u8 = rd(c + 4);
    c += 5;
    let extra = bytes(c as *const u8);
    c += extra.len() + 1;
    let (code, data) = (uleb(&mut c), sleb(&mut c));
    if version == 1 { c += 1; } else { uleb(&mut c); }
    let (mut personality, mut fp, mut lp, mut signal) = (0, 0u8, 0xFFu8, false);
    if extra.first() == Some(&b'z') {
        let n = uleb(&mut c);
        let next = c + n;
        for k in &extra[1..] { match k { b'P' => { let how = rd(c); c += 1; personality = pointer(&mut c, how); } b'L' => { lp = rd(c); c += 1; } b'R' => { fp = rd(c); c += 1; } b'S' => signal = true, _ => break } }
        c = next;
    }
    let start = pointer(&mut p, fp);
    let len = pointer(&mut p, fp & 15);
    let mut lsda = 0;
    if extra.first() == Some(&b'z') { let n = uleb(&mut p); let next = p + n; lsda = pointer(&mut p, lp); p = next; }
    Some(Entry { start, len, lsda, personality, code, data, first: (c, cend), then: (p, end), signal })
}

/// Dove sta ogni registro di chi ha chiamato.
#[derive(Clone, Copy)]
enum Rule { Same, At(isize), Is(isize), Reg(usize) }
type Row = ([Rule; 17], usize, isize);
/// Esegue le istruzioni fino al punto `pc`. Le espressioni DWARF non ci sono: chi le usa ferma la risalita.
unsafe fn table(e: &Entry, pc: usize) -> Option<Row> {
    let mut row: Row = ([Rule::Same; 17], 7, 8);
    let mut base = row;
    let mut kept: [Row; 8] = [row; 8];
    let mut deep = 0;
    for (part, (from, to)) in [e.first, e.then].into_iter().enumerate() {
        if part == 1 { base = row; }
        let (mut p, mut at) = (from, e.start);
        while p < to {
            let b: u8 = rd(p);
            p += 1;
            let low = b as usize & 63;
            match (b >> 6, b & 63) {
                (1, _) => at += low * e.code,
                (2, _) => row.0[low.min(16)] = Rule::At(uleb(&mut p) as isize * e.data),
                (3, _) => row.0[low.min(16)] = base.0[low.min(16)],
                (_, 0) => {}
                (_, 1) => { at = rd(p); p += 8; }
                (_, 2) => { at += rd::<u8>(p) as usize * e.code; p += 1; }
                (_, 3) => { at += rd::<u16>(p) as usize * e.code; p += 2; }
                (_, 4) => { at += rd::<u32>(p) as usize * e.code; p += 4; }
                (_, k @ (5 | 0x11 | 0x14 | 0x15 | 0x2F)) => {
                    let r = uleb(&mut p).min(16);
                    let v = match k { 0x11 | 0x15 => sleb(&mut p), 0x2F => -(uleb(&mut p) as isize), _ => uleb(&mut p) as isize } * e.data;
                    row.0[r] = if matches!(k, 0x14 | 0x15) { Rule::Is(v) } else { Rule::At(v) };
                }
                (_, 6) => { let r = uleb(&mut p).min(16); row.0[r] = base.0[r]; }
                (_, 7 | 8) => { let r = uleb(&mut p).min(16); row.0[r] = Rule::Same; }
                (_, 9) => { let r = uleb(&mut p).min(16); row.0[r] = Rule::Reg(uleb(&mut p).min(16)); }
                (_, 10) => { *kept.get_mut(deep)? = row; deep += 1; }
                (_, 11) => { deep = deep.checked_sub(1)?; row = kept[deep]; }
                (_, 12) => { row.1 = uleb(&mut p).min(16); row.2 = uleb(&mut p) as isize; }
                (_, 0x12) => { row.1 = uleb(&mut p).min(16); row.2 = sleb(&mut p) * e.data; }
                (_, 13) => row.1 = uleb(&mut p).min(16),
                (_, 14) => row.2 = uleb(&mut p) as isize,
                (_, 0x13) => row.2 = sleb(&mut p) * e.data,
                (_, 0x2E) => { uleb(&mut p); }
                _ => return None,
            }
            // Quel che viene dopo vale da un punto più avanti.
            if part == 1 && at > pc { return Some(row); }
        }
    }
    Some(row)
}
/// L'ultimo `i` sotto `n` per cui vale `f`, che è vero fino a un certo punto e poi falso.
unsafe fn last(n: usize, f: impl Fn(usize) -> bool) -> Option<usize> {
    let (mut a, mut b) = (0, n);
    while a < b { let m = (a + b) / 2; if f(m) { a = m + 1; } else { b = m; } }
    a.checked_sub(1)
}

impl Frame {
    fn new(r: Regs) -> Self { Frame { r, start: 0, lsda: 0, personality: 0, how: How::Short(0), sharp: false } }
    /// Trova la funzione dove siamo. Nessuna: la pila del programma è finita (sopra ci siamo noi).
    unsafe fn find(&mut self) -> bool {
        let pc = self.r[16].wrapping_sub(!self.sharp as usize);
        (self.start, self.lsda, self.personality) = (0, 0, 0);
        let Some((head, u, n)) = module(pc, "__TEXT,__unwind_info") else {
            // Le nostre funzioni non hanno niente da lasciare: si passa oltre.
            if (&raw const __ehdr_start as usize..&raw const _etext as usize).contains(&pc) {
                self.how = own(pc).map_or(How::Short(0x100_0000), How::Long);
                return !matches!(self.how, How::Short(_)) || self.r[6] > 4096;
            }
            let Some((at, e)) = made(pc).and_then(|a| Some((a, entry(a)?))) else { return false };
            (self.how, self.start, self.lsda, self.personality) = (How::Long(at), e.start, e.lsda, e.personality);
            return true;
        };
        let mut enc = 0;
        if n > 0 {
            let off = (pc - head) as u32;
            let word = |o: usize| rd::<u32>(u + o) as usize;
            let (common, commons, people, index, count) = (word(4), word(8), word(12), word(20), word(24));
            if let Some(i) = last(count, |i| rd::<u32>(u + index + i * 12) <= off).filter(|i| i + 1 < count) {
                let (base, page) = (word(index + i * 12), word(index + i * 12 + 4));
                let (first, many) = (page + rd::<u16>(u + page + 4) as usize, rd::<u16>(u + page + 6) as usize);
                let mut start = 0;
                if page != 0 && word(page) == 2 {
                    if let Some(k) = last(many, |k| rd::<u32>(u + first + k * 8) <= off) { (start, enc) = (word(first + k * 8), word(first + k * 8 + 4) as u32); }
                } else if page != 0 {
                    if let Some(k) = last(many, |k| base + (word(first + k * 4) & 0xFF_FFFF) <= off as usize) {
                        let e = word(first + k * 4);
                        start = base + (e & 0xFF_FFFF);
                        let c = e >> 24;
                        enc = word(if c < commons { common + c * 4 } else { page + rd::<u16>(u + page + 8) as usize + (c - commons) * 4 }) as u32;
                    }
                }
                self.start = head + start;
                if enc & 0x4000_0000 != 0 {
                    let (a, b) = (word(index + i * 12 + 8), word(index + i * 12 + 20));
                    if let Some(k) = last((b - a) / 8, |k| word(a + k * 8) <= start).filter(|k| word(a + k * 8) == start) { self.lsda = head + word(a + k * 8 + 4); }
                }
                let k = enc as usize >> 28 & 3;
                if k > 0 { self.personality = rd(head + word(people + (k - 1) * 4)); }
            }
        }
        self.how = How::Short(enc);
        if enc & 0x0F00_0000 == 0x0400_0000 || enc & 0x0F00_0000 == 0 {
            let Some((_, eh, len)) = module(pc, "__TEXT,__eh_frame") else { return false };
            let hint = enc as usize & 0xFF_FFFF;
            let at = if enc & 0x0F00_0000 != 0 && hint != 0 { Some(eh + hint) } else { scan(eh, len, pc) };
            let Some((at, e)) = at.and_then(|a| Some((a, entry(a)?))) else { return enc & 0x0F00_0000 == 0 && self.start != 0 };
            (self.how, self.start) = (How::Long(at), e.start);
            if e.lsda != 0 { self.lsda = e.lsda; }
            if e.personality != 0 { self.personality = e.personality; }
        }
        true
    }
    /// Passa a chi ha chiamato.
    unsafe fn up(&mut self) -> bool {
        let r = &mut self.r;
        const SAVED: [usize; 8] = [16, 3, 12, 13, 14, 15, 6, 16];
        match self.how {
            How::Short(e) => match e >> 24 & 15 {
                1 => {
                    let bp = r[6];
                    let at = bp - 8 * (e as usize >> 16 & 255);
                    for i in 0..5 { let k = e as usize >> (i * 3) & 7; if k != 0 { r[SAVED[k]] = rd(at + i * 8); } }
                    (r[6], r[16], r[7]) = (rd(bp), rd(bp + 8), bp + 16);
                }
                m @ (2 | 3) => {
                    let k = e as usize >> 16 & 255;
                    let size = if m == 2 { k * 8 } else { rd::<u32>(self.start + k) as usize + 8 * (e as usize >> 13 & 7) };
                    let (n, mut p) = (e as usize >> 10 & 7, e as usize & 1023);
                    // Quali registri e in che ordine: il numero della permutazione.
                    let fact = |n: usize| (1..=n).product::<usize>();
                    let (mut free, mut left) = ([1, 2, 3, 4, 5, 6], 6);
                    for i in 0..n.min(6) {
                        let f = fact(5 - i) / fact(6 - n.min(6));
                        let d = (p / f.max(1)).min(left - 1);
                        p -= d * f;
                        r[SAVED[free[d]]] = rd(r[7] + size - 8 - 8 * (n - i));
                        free.copy_within(d + 1..left, d);
                        left -= 1;
                    }
                    (r[16], r[7]) = (rd(r[7] + size - 8), r[7] + size);
                }
                // Una funzione senza notizie: una foglia, che non ha toccato la pila.
                _ => (r[16], r[7]) = (rd(r[7]), r[7] + 8),
            },
            How::Long(at) => {
                let Some(e) = entry(at) else { return false };
                let Some((rules, reg, off)) = table(&e, r[16].wrapping_sub(!self.sharp as usize)) else { return false };
                let cfa = r[reg].wrapping_add_signed(off);
                let old = *r;
                for (i, k) in rules.iter().enumerate() { match *k { Rule::Same => {} Rule::At(o) => r[i] = rd(cfa.wrapping_add_signed(o)), Rule::Is(o) => r[i] = cfa.wrapping_add_signed(o), Rule::Reg(k) => r[i] = old[k] } }
                if matches!(rules[7], Rule::Same) { r[7] = cfa; }
                self.sharp = e.signal;
                return r[16] != 0;
            }
        }
        self.sharp = false;
        self.r[16] != 0
    }
}
/// Funzioni scritte dal programma mentre gira (LuaJIT): inizio, fine e la loro voce. Il Mac ne prende una alla volta.
static mut MADE: Vec<[usize; 3]> = Vec::new();
static LOCK: thread::Lock = thread::Lock::new();
unsafe fn made(pc: usize) -> Option<usize> {
    if (*&raw const MADE).is_empty() { return None; }
    LOCK.take();
    let r = (*&raw const MADE).iter().rfind(|m| (m[0]..m[1]).contains(&pc)).map(|m| m[2]);
    LOCK.leave();
    r
}
extern "C" { static __ehdr_start: u8; static _etext: u8; }
/// La voce di una funzione nostra, dall'indice in ordine che il linker mette accanto (`.eh_frame_hdr`). Quelle scritte in assembly non ce
/// l'hanno, ma tengono `rbp`.
unsafe fn own(pc: usize) -> Option<usize> {
    let base = &raw const __ehdr_start as usize;
    let (at, n) = (base + rd::<usize>(base + 32), rd::<u16>(base + 56) as usize);
    let h = base + (0..n).map(|i| at + i * 56).find(|&p| rd::<u32>(p) == 0x6474_E550).map(|p| rd::<usize>(p + 16))?;
    let spot = |i: usize| h.wrapping_add_signed(rd::<i32>(h + 12 + i * 8) as isize);
    let i = last(rd::<u32>(h + 8) as usize, |i| spot(i) <= pc)?;
    let a = h.wrapping_add_signed(rd::<i32>(h + 16 + i * 8) as isize);
    entry(a).filter(|e| (e.start..e.start + e.len).contains(&pc)).map(|_| a)
}
unsafe fn scan(eh: usize, len: usize, pc: usize) -> Option<usize> {
    let mut p = eh;
    while p + 8 < eh + len {
        let n: u32 = rd(p);
        if n == 0 { break; }
        if rd::<u32>(p + 4) != 0 { if let Some(e) = entry(p) { if (e.start..e.start + e.len).contains(&pc) { return Some(p); } } }
        p += if n == u32::MAX { 12 + rd::<usize>(p + 4) } else { 4 + n as usize };
    }
    None
}

/// Rimette i registri e va: il programma riprende nella funzione che ha accettato l'eccezione.
#[unsafe(naked)]
unsafe extern "C" fn jump(_r: *const Regs) -> ! {
    core::arch::naked_asm!(
        "mov rcx, [rdi+56]", "sub rcx, 8", "mov rax, [rdi+128]", "mov [rcx], rax", "mov rax, [rdi]", "mov rdx, [rdi+8]", "mov rbx, [rdi+24]", "mov rsi, [rdi+32]", "mov rbp, [rdi+48]",
        "mov r12, [rdi+96]", "mov r13, [rdi+104]", "mov r14, [rdi+112]", "mov r15, [rdi+120]", "mov rsp, rcx", "ret")
}
/// Entra in una funzione che risale: i registri di chi chiama diventano il suo ultimo argomento (`$to`).
macro_rules! climb { ($($n:ident $k:literal $to:path;)*) => { $(
    #[unsafe(naked)] pub unsafe extern "C" fn $n() {
        core::arch::naked_asm!("sub rsp, 152", "mov [rsp+24], rbx", "mov [rsp+48], rbp", "mov [rsp+96], r12", "mov [rsp+104], r13", "mov [rsp+112], r14", "mov [rsp+120], r15",
            "lea rax, [rsp+160]", "mov [rsp+56], rax", "mov rax, [rsp+152]", "mov [rsp+128], rax", concat!("mov ", $k, ", rsp"), "call {}", "add rsp, 152", "ret", sym $to)
    }
    export!($n);
)* } }
climb! { _Unwind_RaiseException "rsi" raise; _Unwind_Resume_or_Rethrow "rsi" again; _Unwind_Resume "rsi" resume; _Unwind_ForcedUnwind "rcx" forced; _Unwind_Backtrace "rdx" trace; }

pub unsafe extern "C" fn raise(e: *mut Thrown, r: *const Regs) -> i32 {
    // Primo giro: chi la vuole? La pila resta com'è, così se nessuno la vuole si ferma dove è nata.
    let mut f = Frame::new(*r);
    loop {
        if !f.find() { return 5; }
        if f.personality != 0 {
            match core::mem::transmute::<usize, Judge>(f.personality)(1, 1, (*e).class, e, &mut f) { 6 => break, 8 => {} _ => return 3 }
        }
        if !f.up() { return 5; }
    }
    ((*e).stop, (*e).mark) = (0, f.r[7]);
    land(e, r)
}
/// Secondo giro: ogni funzione in mezzo pulisce le sue cose, fino a quella che la prende.
unsafe fn land(e: *mut Thrown, r: *const Regs) -> i32 {
    let mut f = Frame::new(*r);
    loop {
        if !f.find() { return 2; }
        if f.personality != 0 {
            let mine = if f.r[7] == (*e).mark { 4 } else { 0 };
            match core::mem::transmute::<usize, Judge>(f.personality)(1, 2 | mine, (*e).class, e, &mut f) { 7 => jump(&f.r), 8 if mine == 0 => {} _ => return 2 }
        }
        if !f.up() { return 2; }
    }
}
unsafe extern "C" fn forced(e: *mut Thrown, stop: Stop, arg: usize, r: *const Regs) -> i32 {
    ((*e).stop, (*e).mark) = (stop as usize, arg);
    let mut f = Frame::new(*r);
    loop {
        let more = f.find();
        if stop(1, 10 | if more { 0 } else { 16 }, (*e).class, e, &mut f, arg) != 0 { return 2; }
        if !more { return 5; }
        if f.personality != 0 { match core::mem::transmute::<usize, Judge>(f.personality)(1, 10, (*e).class, e, &mut f) { 7 => jump(&f.r), 8 => {} _ => return 2 } }
        if !f.up() { f.r[16] = 0; }
    }
}
unsafe extern "C" fn resume(e: *mut Thrown, r: *const Regs) -> ! {
    if (*e).stop != 0 { forced(e, core::mem::transmute::<usize, Stop>((*e).stop), (*e).mark, r); } else { land(e, r); }
    say!("un'eccezione non ha trovato la strada\n");
    sys::abort()
}
pub unsafe extern "C" fn again(e: *mut Thrown, r: *const Regs) -> i32 {
    if (*e).stop == 0 { raise(e, r) } else { resume(e, r) }
}
unsafe extern "C" fn trace(f: unsafe extern "C" fn(*mut Frame, usize) -> i32, arg: usize, r: *const Regs) -> i32 {
    let mut k = Frame::new(*r);
    while k.find() { if f(&mut k, arg) != 0 { return 3; } if !k.up() { break; } }
    5
}

c! {
    fn __register_frame(at: usize) { if let Some(e) = entry(at) { LOCK.take(); (*&raw mut MADE).push([e.start, e.start + e.len, at]); LOCK.leave(); } }
    fn __deregister_frame(at: usize) { LOCK.take(); (*&raw mut MADE).retain(|m| m[2] != at); LOCK.leave(); }
    fn _Unwind_DeleteException(e: *mut Thrown) { if let Some(f) = (*e).clean { f(1, e); } }
    fn _Unwind_GetIP(f: *const Frame) -> usize { (*f).r[16] }
    fn _Unwind_GetIPInfo(f: *const Frame, before: *mut i32) -> usize { *before = (*f).sharp as i32; (*f).r[16] }
    fn _Unwind_SetIP(f: *mut Frame, v: usize) { (*f).r[16] = v; }
    fn _Unwind_GetGR(f: *const Frame, k: i32) -> usize { (*f).r[k as usize & 15] }
    fn _Unwind_SetGR(f: *mut Frame, k: i32, v: usize) { (*f).r[k as usize & 15] = v; }
    fn _Unwind_GetCFA(f: *const Frame) -> usize { (*f).r[7] }
    fn _Unwind_GetLanguageSpecificData(f: *const Frame) -> usize { (*f).lsda }
    fn _Unwind_GetRegionStart(f: *const Frame) -> usize { (*f).start }
    fn _Unwind_GetTextRelBase(_f: usize) -> usize { 0 }
    fn _Unwind_GetDataRelBase(_f: usize) -> usize { 0 }
    fn _Unwind_FindEnclosingFunction(a: usize) -> usize { let mut f = Frame::new([0; 17]); (f.r[16], f.sharp) = (a, true); if f.find() { f.start } else { 0 } }
}
