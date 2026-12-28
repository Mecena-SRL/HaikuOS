//! Il traduttore. Il testo di un programma (`Area`) si traduce a pezzi, quando ci si arriva la prima volta, e ogni istruzione
//! Arm ha nella tabella l'indirizzo della sua traduzione: un salto è una lettura. Il codice già scritto non si ritocca mai,
//! quindi le pagine sono prima da scrivere e poi da eseguire, e i thread non si aspettano.
//!
//! Registri: quelli che i compilatori usano di più stanno in registri Intel fissi (`MAP`, `VMAP`), gli altri in `Cpu`, a cui
//! punta rbp. rax, rcx, rdx e xmm12-15 sono di passaggio. La pila di Arm è r15; rsp è un'altra pila, nostra, dove ogni
//! chiamata lascia l'indirizzo a cui tornare: se il ritorno è quello giusto basta un `ret`.
use crate::x86::{Code, Hole, Rm, Rm::*, AX, BP, CX, DX};
use crate::{bits, int, sext, step, Cpu, Stop, C, N, NEAR, V, Z};
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::vec::Vec;
use core::arch::{asm, naked_asm};
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicUsize, Ordering::*};

const NOT: u8 = 255;
const MAP: [u8; 32] = [7, 6, 8, 9, NOT, NOT, NOT, NOT, 10, 11, NOT, NOT, NOT, NOT, NOT, NOT, NOT, NOT, NOT, 3, 12, 13, 14, NOT, NOT, NOT, NOT, NOT, NOT, NOT, NOT, 15];
const VMAP: [u8; 32] = [0, 1, 2, 3, 4, 5, 6, 7, NOT, NOT, NOT, NOT, NOT, NOT, NOT, NOT, 8, 9, 10, 11, NOT, NOT, NOT, NOT, NOT, NOT, NOT, NOT, NOT, NOT, NOT, NOT];
/// rbp sta 128 byte dentro `Cpu`: così i registri interi si raggiungono con un byte solo.
const MID: i32 = 128;
/// Istruzioni tradotte per volta: di un file, e di codice scritto mentre il programma gira, che cambia a pezzetti.
const PART: usize = 1024;
const FRESH: usize = 256;
const RET: u32 = 0xD65F_03C0;
/// Un indirizzo che non esiste: chi ci torna ha finito, e si torna a chi aveva chiamato `enter`.
pub const EXIT: u64 = 0x7FFF_FFFF_F000;

/// Il testo di un programma o di una libreria, e la sua traduzione. Sta in testa alla sua memoria, vicino al codice.
#[repr(C, align(16))]
pub struct Area {
    start: u64,
    len: u64,
    /// Le tre strade per tornare in Rust, e la lista degli indirizzi già trovati altrove.
    ways: [usize; 3],
    pub consts: [u128; 24],
    /// Dove vanno i prossimi byte, e dove finisce il posto.
    next: u64,
    end: u64,
    /// Pezzetti comuni: `leap` va a rax, `step` esegue eax, `walk` ed `far` partono dall'istruzione numero ecx.
    leap: u64,
    step: u64,
    walk: u64,
    far: u64,
    table: u64,
    part: usize,
    done: Vec<AtomicBool>,
    /// Le strade per ritradurre un pezzo cambiato, dieci byte per istruzione.
    again: BTreeMap<usize, u64>,
    /// I `ret` di cui qualcuno legge i segni.
    loud: BTreeSet<usize>,
    /// Quanto era lungo il testo, se non c'è più.
    size: u64,
}

static AREAS: [AtomicPtr<Area>; 4096] = [const { AtomicPtr::new(core::ptr::null_mut()) }; 4096];
static MANY: AtomicUsize = AtomicUsize::new(0);
static BUSY: AtomicBool = AtomicBool::new(false);

unsafe fn system(n: usize, a: usize, b: usize, c: usize, d: usize) -> isize {
    let r;
    asm!("syscall", inout("rax") n => r, in("rdi") a, in("rsi") b, in("rdx") c, in("r10") d, in("r8") -1isize, in("r9") 0, out("rcx") _, out("r11") _);
    r
}

macro_rules! spill { () => { concat!(
    "mov [rbp-128], rdi\n mov [rbp-120], rsi\n mov [rbp-112], r8\n mov [rbp-104], r9\n mov [rbp-64], r10\n mov [rbp-56], r11\n",
    "mov [rbp+24], rbx\n mov [rbp+32], r12\n mov [rbp+40], r13\n mov [rbp+48], r14\n mov [rbp+120], r15\n",
    "movaps [rbp+128], xmm0\n movaps [rbp+144], xmm1\n movaps [rbp+160], xmm2\n movaps [rbp+176], xmm3\n",
    "movaps [rbp+192], xmm4\n movaps [rbp+208], xmm5\n movaps [rbp+224], xmm6\n movaps [rbp+240], xmm7\n",
    "movaps [rbp+384], xmm8\n movaps [rbp+400], xmm9\n movaps [rbp+416], xmm10\n movaps [rbp+432], xmm11\n") } }
macro_rules! fetch { () => { concat!(
    "mov rdi, [rbp-128]\n mov rsi, [rbp-120]\n mov r8, [rbp-112]\n mov r9, [rbp-104]\n mov r10, [rbp-64]\n mov r11, [rbp-56]\n",
    "mov rbx, [rbp+24]\n mov r12, [rbp+32]\n mov r13, [rbp+40]\n mov r14, [rbp+48]\n mov r15, [rbp+120]\n",
    "movaps xmm0, [rbp+128]\n movaps xmm1, [rbp+144]\n movaps xmm2, [rbp+160]\n movaps xmm3, [rbp+176]\n",
    "movaps xmm4, [rbp+192]\n movaps xmm5, [rbp+208]\n movaps xmm6, [rbp+224]\n movaps xmm7, [rbp+240]\n",
    "movaps xmm8, [rbp+384]\n movaps xmm9, [rbp+400]\n movaps xmm10, [rbp+416]\n movaps xmm11, [rbp+432]\n") } }
const PC: i32 = core::mem::offset_of!(Cpu, pc) as i32 - MID;
const FLAGS: i32 = core::mem::offset_of!(Cpu, flags) as i32 - MID;
const BASE: usize = core::mem::offset_of!(Cpu, base);
const TOP: i32 = core::mem::offset_of!(Cpu, top) as i32 - MID;
/// Da `Cpu` + 128: dove sta x30.
pub const X30: i32 = 30 * 8 - MID;

/// Esegue il programma da `c.pc` finché non torna a `EXIT` (che `c.x[30]` deve già avere).
#[unsafe(naked)]
pub unsafe extern "C" fn enter(c: *mut Cpu) {
    naked_asm!(
        "push rbp", "push rbx", "push r12", "push r13", "push r14", "push r15",
        "lea rbp, [rdi+128]", "push qword ptr [rdi+{base}]",
        "mov rax, {exit}", "push rax", "lea rax, [rip+{leave}]", "push rax",
        "mov [rdi+{base}], rsp", "jmp {resume}",
        base = const BASE, exit = const EXIT, leave = sym leave, resume = sym resume)
}
#[unsafe(naked)]
unsafe extern "C" fn leave() {
    naked_asm!(spill!(), "add rsp, 8", "pop qword ptr [rbp-128+{base}]", "pop r15", "pop r14", "pop r13", "pop r12", "pop rbx", "pop rbp", "ret", base = const BASE)
}
/// rax è un indirizzo che la tabella non sa.
#[unsafe(naked)]
#[unsafe(link_section = "guest")]
unsafe extern "C" fn miss() { naked_asm!("mov [rbp+{pc}], rax", spill!(), "jmp {r}", pc = const PC, r = sym resume) }
#[unsafe(naked)]
unsafe extern "C" fn resume() {
    naked_asm!("lea rdi, [rbp-128]", "mov rsi, rsp", "call {find}", "mov rsp, rdx", "mov rcx, rax", "mov rax, [rbp+{pc}]", fetch!(), "jmp rcx", find = sym find, pc = const PC)
}
/// Esegue eax con `step`, da rcx.
#[unsafe(naked)]
#[unsafe(link_section = "guest")]
unsafe extern "C" fn once() {
    naked_asm!("mov [rbp+{pc}], rcx", spill!(), "sub rsp, 8", "lea rdi, [rbp-128]", "mov esi, eax", "call {one}", "add rsp, 8", "test al, al", "jz 2f", fetch!(), "ret",
        "2:", "add rsp, 8", "jmp {r}", pc = const PC, one = sym one, r = sym resume)
}
/// Da rcx con `step` finché non si trova la strada.
#[unsafe(naked)]
#[unsafe(link_section = "guest")]
unsafe extern "C" fn walk() {
    naked_asm!("mov [rbp+{pc}], rcx", spill!(), "lea rdi, [rbp-128]", "call {one}", "jmp {r}", pc = const PC, one = sym here, r = sym resume)
}
/// Quante volte è servito `step`, per forma dell'istruzione: dice che cosa conviene tradurre.
#[cfg(feature = "conta")]
pub static SLOW: [core::sync::atomic::AtomicU32; 1 << 22] = [const { core::sync::atomic::AtomicU32::new(0) }; 1 << 22];
unsafe extern "C" fn one(c: &mut Cpu, i: u32) -> bool {
    #[cfg(feature = "conta")]
    SLOW[i as usize >> 10].fetch_add(1, Relaxed);
    let next = c.pc + 4;
    c.busy = c.pc;
    // `ic ivau`: il programma ha riscritto una riga del suo testo.
    if i & !31 == 0xD50B_7520 { let a = if i & 31 == 31 { 0 } else { c.x[i as usize & 31] } & !63; forget(c, a, 64); }
    if let Err(s) = step(c, i) { (c.trouble)(c, s); }
    c.busy = 0;
    c.pc == next
}
unsafe extern "C" fn here(c: &mut Cpu) { let i = *(c.pc as *const u32); one(c, i); }

#[repr(C)]
struct To(u64, u64);
/// Dove sta la traduzione di `c.pc`, e la pila con cui andarci. Quello che non è testo di un programma lo fa `c.call`.
unsafe extern "C" fn find(p: *mut Cpu, sp: u64) -> To {
    let c = &mut *p;
    c.top = sp;
    loop {
        let sp = c.top as *const u64;
        if c.pc == *sp.add(1) { return To(*sp, sp.add(1) as u64); }
        if c.pc == EXIT { return To(*(c.base as *const u64), c.base + 8); }
        let pc = c.pc;
        let (slot, to) = if let Some(a) = area(pc) { let Some(to) = (*a).entry(c) else { continue }; (&raw const *(*a).slot((pc - (*a).start) as usize / 4) as u64, to) } else {
            let s = (c.call)(c);
            if s.is_null() { continue; }
            (s as u64, *s as u64)
        };
        c.near[(pc as u32 >> 4 ^ pc as u32) as usize % NEAR] = [pc, slot];
        return To(to, c.top);
    }
}
/// Riprende il programma com'è scritto in `c`, dovunque siamo arrivati: quello che stava sulla nostra pila si butta.
#[unsafe(naked)]
pub unsafe extern "C" fn jump(c: *mut Cpu) -> ! { naked_asm!("lea rbp, [rdi+128]", "mov rsp, [rbp+{top}]", "jmp {r}", top = const TOP, r = sym resume) }
fn area(pc: u64) -> Option<*mut Area> {
    // SAFETY: le aree restano per sempre.
    AREAS[..MANY.load(Acquire)].iter().map(|a| a.load(Relaxed)).find(|&a| unsafe { pc.wrapping_sub((*a).start) < (*a).len })
}
pub fn holds(pc: u64) -> bool { area(pc).is_some() }
/// `rip` è in codice che gira coi registri del programma? Chi arriva con un segnale trova la sua pila in r15, se no in `Cpu`.
pub fn guest(rip: u64) -> bool {
    extern "C" { static __start_guest: u8; static __stop_guest: u8; }
    // SAFETY: le aree restano per sempre.
    AREAS[..MANY.load(Acquire)].iter().map(|a| a.load(Relaxed)).any(|a| rip >= a as u64 && rip < unsafe { (*a).end })
        || (&raw const __start_guest as u64..&raw const __stop_guest as u64).contains(&rip)
        || core::iter::once(&SPARE.leap).chain(&SPARE.thunks).map(|p| p.load(Relaxed) as u64).any(|p| p != 0 && (p..p + 4096).contains(&rip))
}

/// Quale istruzione del programma sta eseguendo chi è a `rip`: serve dopo un errore, non deve essere svelta.
pub fn origin(rip: u64) -> Option<u64> {
    // SAFETY: le aree restano per sempre.
    let a = AREAS[..MANY.load(Acquire)].iter().map(|a| unsafe { &*a.load(Relaxed) }).find(|a| (*a as *const Area as u64..a.end).contains(&rip))?;
    let (at, k) = (0..a.len as usize / 4).map(|k| (unsafe { a.slot(k) }.load(Relaxed) as u64, k)).filter(|s| s.0 <= rip).max()?;
    (at != 0).then_some(a.start + k as u64 * 4)
}

/// Pezzi di codice che non sono la traduzione di niente: i ponti, e il salto a rax per chi non ha una tabella sua.
struct Spare { leap: AtomicUsize, back: AtomicUsize, thunks: [AtomicUsize; 49] }
static SPARE: Spare = Spare { leap: AtomicUsize::new(0), back: AtomicUsize::new(0), thunks: [const { AtomicUsize::new(0) }; 49] };
/// Codice Intel scritto da `f`, pronto da eseguire.
pub unsafe fn piece(f: impl FnOnce(&mut Code)) -> usize {
    let p = system(9, 0, 4096, 3, 0x22) as usize;
    let mut c = Code { buf: Vec::new(), base: p as u64 };
    f(&mut c);
    assert!(c.buf.len() <= 4096 && (p as isize) > 0);
    core::ptr::copy_nonoverlapping(c.buf.as_ptr(), p as *mut u8, c.buf.len());
    system(10, p, 4096, 5, 0);
    p
}
/// Va a rax cercandolo fra gli indirizzi già trovati.
fn near(c: &mut Code, miss: Rm) {
    c.load(false, CX, R(AX));
    c.shift(false, 5, CX, 4);
    c.op(0, false, &[0x33], CX, R(AX), 0);
    c.alu(false, 4, R(CX), NEAR as i32 - 1);
    c.shift(false, 4, CX, 4);
    let at = core::mem::offset_of!(Cpu, near) as i32 - MID;
    c.op(0, true, &[0x3B], AX, X(BP, CX, 0, at), 0);
    let no = c.jump_if(5);
    c.load(true, CX, X(BP, CX, 0, at + 8));
    c.load(true, CX, M(CX, 0));
    c.op(0, true, &[0x85], CX, R(CX), 0);
    let none = c.jump_if(4);
    c.op(0, false, &[0xFF], 4, R(CX), 0);
    c.land(no);
    c.land(none);
    c.op(0, false, &[0xFF], 4, miss, 0);
}
/// Il salto a rax (`leap`) e il ritorno a x30 (`back`), per il codice scritto fuori da qui che gira coi registri del programma.
pub fn ways() -> [usize; 2] {
    if SPARE.leap.load(Acquire) == 0 {
        let mut back = 0;
        // SAFETY: due thread insieme scrivono la stessa cosa due volte.
        let p = unsafe { piece(|c| {
            let k = c.jump();
            let at = c.base + c.here() as u64;
            c.b(&(miss as *const () as u64).to_le_bytes());
            c.land(k);
            near(c, P(at));
            back = c.here();
            c.load(true, AX, M(BP, X30));
            c.op(0, true, &[0x3B], AX, M(4, 8), 0);
            let no = c.jump_if(5);
            c.b(&[0xC3]);
            c.land(no);
            let to = c.base;
            c.go(to);
        }) };
        SPARE.back.store(p + back, Release);
        SPARE.leap.store(p, Release);
    }
    [SPARE.leap.load(Acquire), SPARE.back.load(Acquire)]
}
/// Il ponte verso una funzione Intel (il cui indirizzo è in rax) con `ints` interi, al massimo sei, e i decimali nei loro
/// registri. `ret`: 0 niente o decimali, 1 un intero, 2 due interi, poi quelli che Arm vuole allargati a 32 bit e Intel no: 3 e 4 un
/// byte senza e con segno, 5 e 6 due byte. Dà il posto dove sta il suo indirizzo.
pub fn thunk(ints: usize, ret: usize) -> *const usize {
    let s = &SPARE.thunks[ints * 7 + ret];
    if s.load(Acquire) == 0 {
        let [leap, _] = ways();
        // SAFETY: come sopra.
        let p = unsafe { piece(|c| {
            // Dove siamo, per chi richiama il programma o risale le sue chiamate.
            c.store(true, 15, M(BP, 31 * 8 - MID));
            for (k, r) in [(19, 3), (20, 12), (21, 13), (22, 14)] { c.store(true, r, M(BP, k * 8 - MID)); }
            c.store(true, 4, M(BP, TOP));
            for (k, r, m) in [(2, DX, R(8)), (3, CX, R(9)), (4, 8, M(BP, 32 - MID)), (5, 9, M(BP, 40 - MID))] { if ints > k { c.load(true, r, m); } }
            c.op(0, false, &[0xFF], 6, M(BP, X30), 0);
            c.lea(true, 4, M(4, -8));
            c.op(0, false, &[0xFF], 2, R(AX), 0);
            match ret { 0 => {} 1 | 2 => c.load(true, 7, R(AX)), _ => c.b(&[0x0F, [0xB6, 0xBE, 0xB7, 0xBF][ret - 3], 0xF8]) }
            if ret == 2 { c.load(true, 6, R(DX)); }
            c.load(true, AX, M(4, 8));
            c.lea(true, 4, M(4, 16));
            c.op(0, true, &[0x3B], AX, M(4, 8), 0);
            let no = c.jump_if(5);
            c.b(&[0xC3]);
            c.land(no);
            c.go(leap as u64);
        }) };
        s.store(p, Release);
    }
    s.as_ptr()
}

/// Prepara la traduzione del testo fra `start` e `start + len`.
pub unsafe fn add(start: u64, len: u64) { let _g = Turn::take(); lay(start, len, PART); }
/// Il programma vuole eseguire questa memoria, che si scrive da sé: quello che non è già di un'area ne prende una.
pub unsafe fn cover(start: u64, len: u64) {
    let _g = Turn::take();
    let (mut at, end) = (start, start + len);
    while at < end {
        if let Some(a) = area(at) { at = (*a).start + (*a).len; continue; }
        let to = areas().map(|a| (*a).start).filter(|s| *s > at && area(*s).is_some()).min().unwrap_or(end).min(end);
        match areas().find(|a| (**a).size != 0 && ((**a).start, (**a).size) == (at, to - at)) { Some(a) => (*a).len = core::mem::take(&mut (*a).size), _ => lay(at, to - at, FRESH) }
        at = to;
    }
}
/// Quella memoria non c'è più.
pub unsafe fn gone(c: *mut Cpu, start: u64, len: u64) {
    forget(c, start, len);
    let _g = Turn::take();
    for a in areas().map(|a| &mut *a).filter(|a| a.len != 0 && a.start >= start && a.start + a.len <= start + len) { a.size = core::mem::take(&mut a.len); }
}
unsafe fn lay(start: u64, len: u64, part: usize) {
    let table = (size_of::<Area>() + 4095) & !4095;
    let room = table + (len as usize * 2 + 4095 & !4095);
    // Da una fine all'altra si salta con 32 bit. Il testo che cambia lascia dietro di sé le traduzioni vecchie.
    let all = (room + (len as usize * if part == PART { 9 } else { 64 } + 65536 & !4095)).min(0x7FF0_0000);
    let p = system(9, 0, all, 0, 0x4022);
    assert!(p > 0, "a64: memoria finita");
    system(10, p as usize, room, 3, 0);
    let a = p as *mut Area;
    let code = p as u64 + room as u64;
    a.write(Area { start, len, ways: [miss as *const () as usize, once as *const () as usize, walk as *const () as usize], consts: crate::vec::CONSTS, next: code, end: p as u64 + all as u64, leap: 0, step: 0, walk: 0, far: 0, table: p as u64 + table as u64, part, done: (0..(len as usize / 4).div_ceil(part)).map(|_| AtomicBool::new(false)).collect(), again: BTreeMap::new(), loud: BTreeSet::new(), size: 0 });
    let a = &mut *a;
    let mut c = Code { buf: Vec::new(), base: code };
    let way = |k: usize| P(&a.ways[k] as *const usize as u64);
    let start = P(&a.start as *const u64 as u64);
    a.leap = code;
    c.load(true, CX, R(AX));
    c.op(0, true, &[0x2B], CX, start, 0);
    c.op(0, true, &[0x3B], CX, P(&a.len as *const u64 as u64), 0);
    let out = c.jump_if(3);
    c.lea(true, DX, P(a.table));
    c.load(true, CX, X(DX, CX, 1, 0));
    c.op(0, true, &[0x85], CX, R(CX), 0);
    let none = c.jump_if(4);
    c.op(0, false, &[0xFF], 4, R(CX), 0);
    c.land(out);
    c.land(none);
    near(&mut c, way(0));
    for (k, r, at) in [(1, CX, &mut a.step), (2, CX, &mut a.walk), (0, AX, &mut a.far)] {
        *at = code + c.here() as u64;
        // lea r, [rcx*4]
        c.b(&[0x48, 0x8D, 0x04 | r << 3, 0x8D, 0, 0, 0, 0]);
        c.op(0, true, &[0x03], r, start, 0);
        c.op(0, false, &[0xFF], 4, way(k), 0);
    }
    a.put(&c.buf);
    let k = MANY.load(Relaxed);
    AREAS[k].store(a, Release);
    MANY.store(k + 1, Release);
}
/// Il testo è cambiato: si traduce di nuovo quando ci si torna.
pub unsafe fn forget(c: *mut Cpu, start: u64, len: u64) {
    let _g = Turn::take();
    for a in areas().map(|a| &mut *a) {
        let (lo, hi) = (start.max(a.start), (start + len).min(a.start + a.len));
        if lo < hi { a.lose((lo - a.start) as usize / 4 / a.part..(hi - 1 - a.start) as usize / 4 / a.part + 1); }
    }
    // Anche chi deve ancora tornare lì ci troverà il testo nuovo.
    if c.is_null() || (*c).base == 0 { return; }
    let mut p = (*c).top as *mut u64;
    while (p as u64) < (*c).base {
        let to = *p.add(1);
        if to.wrapping_sub(start) < len { if let Some(a) = area(to) { *p = (*a).slot((to - (*a).start) as usize / 4).load(Relaxed) as u64; } }
        p = p.add(2);
    }
}
fn areas() -> impl Iterator<Item = *mut Area> { AREAS[..MANY.load(Acquire)].iter().map(|a| a.load(Relaxed)) }

/// Traduce uno per volta, e senza segnali: chi arriva con uno può aver bisogno di tradurre.
struct Turn(u64);
impl Turn {
    fn take() -> Turn {
        let mut old = 0u64;
        // SAFETY: due chiamate al sistema; la seconda lascia il posto agli altri thread.
        unsafe { system(14, 0, &raw const ALL as usize, &raw mut old as usize, 8); }
        while BUSY.swap(true, Acquire) { unsafe { system(24, 0, 0, 0, 0); } }
        Turn(old)
    }
}
static ALL: u64 = !0;
impl Drop for Turn { fn drop(&mut self) { BUSY.store(false, Release); unsafe { system(14, 2, &raw const self.0 as usize, 0, 8); } } }

impl Area {
    /// Dimentica dei pezzi: chi ci salta trova la strada per farli tradurre di nuovo.
    unsafe fn lose(&mut self, parts: core::ops::Range<usize>) {
        for k in parts {
            if !self.done[k].swap(false, AcqRel) { continue; }
            let all = k * self.part..((k + 1) * self.part).min(self.done.len() * self.part);
            let stubs = match self.again.get(&k) { Some(&p) => p, _ => {
                let mut c = Code { buf: Vec::new(), base: self.next };
                for j in all.clone() { c.b(&[0xB9]); c.d(j as u32); c.go(self.far); }
                self.put(&c.buf);
                self.again.insert(k, c.base);
                c.base
            } };
            for j in all { if j < (self.len.max(self.size) / 4) as usize { self.slot(j).store(stubs as usize + (j - k * self.part) * 10, Release); } }
        }
    }
    /// Mette del codice finito in pagine sue, poi le chiude in scrittura.
    unsafe fn put(&mut self, v: &[u8]) {
        let n = v.len() + 4095 & !4095;
        assert!(self.next + n as u64 <= self.end, "a64: troppo codice");
        system(10, self.next as usize, n, 3, 0);
        core::ptr::copy_nonoverlapping(v.as_ptr(), self.next as *mut u8, v.len());
        system(10, self.next as usize, n, 5, 0);
        self.next += n as u64;
    }
    unsafe fn slot(&self, k: usize) -> &AtomicUsize { &*(self.table as *const AtomicUsize).add(k) }
    /// Niente se il testo ha cambiato area.
    unsafe fn entry(&mut self, c: &mut Cpu) -> Option<u64> {
        if c.pc & 3 != 0 { (c.trouble)(c, Stop::Undefined); }
        let k = (c.pc - self.start) as usize / 4;
        let p = k / self.part;
        if !self.done[p].load(Acquire) {
            let _g = Turn::take();
            // Il posto è finito, ma nelle traduzioni vecchie qualcuno può essere ancora dentro: se ne comincia un'altra.
            if self.next + (self.part * 200) as u64 + self.len * 5 > self.end && self.part == FRESH {
                self.lose(0..self.done.len());
                let len = core::mem::take(&mut self.len);
                lay(self.start, len, FRESH);
                return None;
            }
            if !self.done[p].load(Relaxed) { self.translate(p); self.done[p].store(true, Release); }
        }
        Some(self.slot(k).load(Acquire) as u64)
    }
    unsafe fn translate(&mut self, part: usize) {
        let text = core::slice::from_raw_parts(self.start as *const u32, self.len as usize / 4);
        let from = part * self.part;
        let to = (from + self.part).min(text.len());
        let mut g = Gen { a: self, text, from, to, x: Code { buf: Vec::with_capacity(self.part * 12), base: self.next }, at: Vec::with_capacity(self.part), join: alloc::vec![false; self.part + 1], fix: Vec::new(), later: Vec::new(), hot: None, until: 0, skip: 0, k: 0 };
        g.listen();
        g.run();
        let Gen { x, at, .. } = g;
        let base = self.next;
        self.put(&x.buf);
        for (j, &o) in at.iter().enumerate() { self.slot(from + j).store((base + o as u64) as usize, Release); }
    }
}

/// Che cosa vogliono dire i segni di Intel in questo momento: dopo una differenza il riporto è rovesciato; dopo un
/// confronto fra decimali hanno un significato tutto loro.
#[derive(Clone, Copy, PartialEq)]
pub enum Kind { Minus, Plus, Float }

/// Cose da scrivere in fondo, fuori dalla strada.
enum Later {
    /// `step` su un caso difficile, poi indietro.
    Hard(Vec<Hole>, usize, usize),
    /// Un salto a un'istruzione di un altro pezzo.
    Away(Hole, usize),
    /// Un posto vuoto nella tabella: una strada che fa tradurre quel pezzo.
    Blank(usize),
    /// L'ingresso di un'istruzione che da sola non si può cominciare: la fa `walk`.
    Lost(usize),
}

pub struct Gen<'a> {
    a: *mut Area,
    text: &'a [u32],
    from: usize,
    to: usize,
    pub x: Code,
    at: Vec<u32>,
    join: Vec<bool>,
    fix: Vec<(Hole, usize)>,
    later: Vec<Later>,
    hot: Option<Kind>,
    /// Ultima istruzione che legge i segni ancora caldi; prima istruzione non già fatta insieme a una precedente.
    until: usize,
    skip: usize,
    /// L'istruzione di adesso.
    pub k: usize,
}

#[derive(PartialEq)]
enum Use { No, Reads, Writes, Ends }
/// Che cosa fa un'istruzione coi segni.
fn use_of(i: u32) -> Use {
    use Use::*;
    if i & 0x1F00_0000 == 0x1100_0000 || i & 0x1F00_0000 == 0x0B00_0000 { return if i >> 29 & 1 != 0 { Writes } else { No }; }
    if i & 0x1F80_0000 == 0x1200_0000 || i & 0x1F00_0000 == 0x0A00_0000 { return if i >> 29 & 3 == 3 { Writes } else { No }; }
    if i & 0xFF00_0000 == 0x5400_0000 || matches!(i & 0x1FE0_0000, 0x1A80_0000 | 0x1A00_0000 | 0x1A40_0000) || i & 0xFF20_0400 == 0x1E20_0400 { return Reads; }
    if i & 0xFF20_FC00 == 0x1E20_2000 { return Writes; }
    if i & 0xFF00_0000 == 0xD400_0000 || i & 0xFFF0_0000 == 0xD500_0000 && i & 0xFFFF_F000 != 0xD503_2000 && i & 0xFFFF_F000 != 0xD503_3000 || i & 0xFFC0_0000 == 0xD500_0000 && i >> 20 & 3 != 0 { return Reads; }
    if i >> 26 == 0x25 || i & 0xFE00_0000 == 0xD600_0000 { return Ends; }
    No
}

impl Gen<'_> {
    pub fn rm(&self, n: u32) -> Rm { let r = MAP[n as usize]; if r != NOT { R(r) } else { M(BP, n as i32 * 8 - MID) } }
    /// Il valore di xN (31 è zero) in un registro: il suo, o `t`.
    pub fn src(&mut self, n: u32, t: u8) -> u8 {
        if n == 31 { self.x.set(t, 0); return t; }
        match self.rm(n) { R(r) => r, m => { self.x.load(true, t, m); t } }
    }
    pub fn base(&mut self, n: u32, t: u8) -> u8 { if n == 31 { MAP[31] } else { self.src(n, t) } }
    /// Dove scrivere xN: il suo registro, o `t` che poi `put` porta a posto.
    pub fn dst(&self, n: u32, t: u8) -> u8 { if n != 31 && MAP[n as usize] != NOT { MAP[n as usize] } else { t } }
    pub fn put(&mut self, n: u32, r: u8) { if n != 31 && self.rm(n) != R(r) { let m = self.rm(n); self.x.store(true, r, m); } }
    fn put_sp(&mut self, n: u32, r: u8) { if n == 31 { self.x.load(true, 15, R(r)); } else { self.put(n, r); } }
    /// Copia xN (31 è zero) in `r`, senza toccare i segni.
    fn copy(&mut self, w: bool, r: u8, n: u32) { if n == 31 { self.x.set(r, 0); } else { let m = self.rm(n); self.x.load(w, r, m); } }
    pub fn vrm(&self, n: u32) -> Rm { let r = VMAP[n as usize]; if r != NOT { R(r) } else { M(BP, 256 + n as i32 * 16 - MID) } }
    pub fn fixed(&self, k: usize) -> Rm { unsafe { P(&(*self.a).consts[k] as *const u128 as u64) } }

    fn pc(&self, k: usize) -> u64 { unsafe { (*self.a).start + 4 * k as u64 } }
    /// Un indirizzo del programma in un registro.
    fn address(&mut self, r: u8, v: u64) {
        let near = v.wrapping_sub(self.x.base + self.x.here() as u64) as i64;
        if v >> 32 != 0 && near.unsigned_abs() < 0x7000_0000 { self.x.lea(true, r, P(v)); } else { self.x.set(r, v); }
    }

    fn run(&mut self) {
        for k in self.from..self.to { if let Some(t) = self.target(k) { if (self.from..self.to).contains(&t) { self.join[t - self.from] = true; } } }
        for k in self.from..self.to {
            self.k = k;
            if self.hot.is_some() && k > self.until { self.hot = None; }
            if self.hot.is_some() || k < self.skip { self.at.push(u32::MAX); self.later.push(Later::Lost(k)); } else { self.at.push(self.x.here() as u32); }
            if k < self.skip { continue; }
            let i = self.text[k];
            let was = self.x.here();
            if !self.one(i) {
                assert!(self.hot.is_none(), "a64: {i:08x} legge segni che non ci sono");
                self.x.buf.truncate(was);
                self.call_step(k);
            }
        }
        // Chi arriva in fondo va avanti nel pezzo dopo.
        self.go(self.to);
        for (h, t) in core::mem::take(&mut self.fix) { let o = self.at[t - self.from]; debug_assert!(o != u32::MAX); self.x.fill(h, o as usize); }
        while let Some(l) = self.later.pop() {
            match l {
                Later::Blank(t) => {
                    // SAFETY: si traduce uno per volta.
                    let (s, far) = unsafe { ((*self.a).slot(t), (*self.a).far) };
                    if s.load(Relaxed) != 0 { continue; }
                    s.store((self.x.base + self.x.here() as u64) as usize, Release);
                    self.x.set(CX, t as u64);
                    self.x.go(far);
                }
                Later::Hard(from, k, back) => {
                    for h in from { self.x.land(h); }
                    self.call_step(k);
                    let h = self.x.jump();
                    self.x.fill(h, back);
                }
                Later::Away(h, t) => { self.x.land(h); self.go(t); }
                Later::Lost(k) => { self.at[k - self.from] = self.x.here() as u32; self.x.set(CX, k as u64); let to = unsafe { (*self.a).walk }; self.x.go(to); }
            }
        }
    }
    fn call_step(&mut self, k: usize) {
        self.x.set(AX, self.text[k] as u64);
        self.x.set(CX, k as u64);
        let to = unsafe { (*self.a).step };
        self.x.call(to);
    }
    /// Un caso che la strada veloce non sa fare: chi salta a questi buchi passa da `step` e torna qui, all'istruzione dopo.
    pub fn hard(&mut self, from: Vec<Hole>) { let back = self.x.here(); self.later.push(Later::Hard(from, self.k, back)); }

    /// La meta di un salto scritto nell'istruzione, se è in questo testo.
    fn target(&self, k: usize) -> Option<usize> {
        let i = self.text[k];
        let off = if i >> 26 & 31 == 5 { sext((i & 0x3FF_FFFF) as u64, 26) } else if i & 0x7E00_0000 == 0x3400_0000 || i & 0xFF00_0000 == 0x5400_0000 { sext(bits(i, 5, 19) as u64, 19) } else if i & 0x7E00_0000 == 0x3600_0000 { sext(bits(i, 5, 14) as u64, 14) } else { return None };
        Some((k as u64).wrapping_add(off) as usize).filter(|&t| t < self.text.len())
    }
    /// I segni servono ancora a chi comincia da `k`?
    /// Un compilatore che accorcia fa funzioni di due istruzioni che prendono o danno i segni: `fresh` dice che nessuno li ha
    /// ancora letti, e allora chi torna li sta portando a chi l'ha chiamato; gli altri casi li sa `loud`.
    fn live(&self, mut k: usize, fuel: u32, fresh: bool) -> bool {
        for f in (0..fuel).rev() {
            let Some(&i) = self.text.get(k) else { return true };
            match use_of(i) {
                Use::Reads => return true,
                Use::Ends if i == RET => return fresh || unsafe { (*self.a).loud.contains(&k) },
                // Chi è chiamato li legge?
                Use::Ends if i >> 26 == 0x25 && f > 0 => return self.target(k).is_some_and(|t| self.touch(t) == Some(Use::Reads)),
                Use::Writes | Use::Ends => return false,
                Use::No => {}
            }
            match self.target(k) {
                Some(t) if i >> 26 == 5 => { k = t; continue; }
                Some(t) => if self.live(t, f / 2, fresh) { return true; },
                None if i >> 26 == 5 => return false,
                None => {}
            }
            k += 1;
        }
        true
    }
    /// Chi tocca per primo i segni in una fila di istruzioni senza salti.
    fn touch(&self, k: usize) -> Option<Use> { self.text.get(k..)?.iter().take(16).take_while(|i| *i >> 26 != 5).map(|i| use_of(*i)).find(|u| *u != Use::No) }
    /// Chi in questo pezzo legge i segni appena tornato da una chiamata: il ritorno di quella funzione li deve portare.
    fn listen(&mut self) {
        for k in self.from..self.to {
            if self.text[k] >> 26 != 0x25 || self.touch(k + 1) != Some(Use::Reads) { continue; }
            let Some(mut t) = self.target(k) else { continue };
            for _ in 0..48 {
                match self.text.get(t) {
                    // SAFETY: si traduce uno per volta.
                    Some(&RET) => unsafe { let a = &mut *self.a; if a.loud.insert(t) { a.lose(t / a.part..t / a.part + 1); self.x.base = a.next; } break },
                    Some(i) if i >> 26 == 5 => match self.target(t) { Some(to) => t = to, None => break },
                    Some(_) => t += 1,
                    None => break,
                }
            }
        }
    }
    /// L'istruzione di adesso ha lasciato i suoi segni nel processore. Chi li legge subito dopo li trova lì; se servono
    /// anche a qualcun altro si salvano.
    pub fn flags(&mut self, kind: Kind) {
        let mut j = self.k + 1;
        let mut need = false;
        while j < self.to && !self.join[j - self.from] {
            let i = self.text[j];
            let jump = i & 0xFF00_0000 == 0x5400_0000;
            let known = bits(i, 12, 4) < 14;
            let pick = known && (i & 0x3FE0_0800 == 0x1A80_0000 && i & 31 != 31 || i & 0xFFA0_0C00 == 0x1E20_0C00);
            let last = known && i & 0x3FE0_0410 == 0x3A40_0000 || i & 0x1FE0_FC00 == 0x1A00_0000;
            let jump = jump && self.target(j).is_some();
            if last && kind != Kind::Float { j += 1; if i & 0x1FE0_FC00 == 0x1A00_0000 && i >> 29 & 1 == 0 { need |= self.live(j, 40, false); } self.keep(kind, need, j); return; }
            if !jump && !pick { break; }
            if jump { need |= self.target(j).is_none_or(|t| self.live(t, 24, false)); }
            j += 1;
        }
        need |= self.live(j, 40, j == self.k + 1);
        self.keep(kind, need, j);
    }
    fn keep(&mut self, kind: Kind, need: bool, j: usize) {
        let mut kind = kind;
        if need { kind = self.save(kind); }
        if j > self.k + 1 { self.hot = Some(kind); self.until = j - 1; } else { self.hot = None; }
    }
    /// Porta i segni in `Cpu`, come li vuole Arm, e li lascia anche dove sono.
    fn save(&mut self, kind: Kind) -> Kind {
        if kind == Kind::Float {
            // Nell'ordine: non si confrontano, maggiore, minore, uguale.
            self.x.set(AX, C | V);
            let a = self.x.jump_if(10);
            self.x.set(AX, C);
            let b = self.x.jump_if(7);
            self.x.set(AX, N);
            let c = self.x.jump_if(2);
            self.x.set(AX, Z | C);
            for h in [a, b, c] { self.x.land(h); }
            self.x.store(true, AX, M(BP, FLAGS));
            return kind;
        }
        // `cmc` rimette il riporto dalla parte di Arm; `lahf`, `seto al`.
        if kind == Kind::Minus { self.x.b(&[0xF5]); }
        self.x.b(&[0x9F, 0x0F, 0x90, 0xC0]);
        self.x.op(0x66, false, &[0x89], AX, M(BP, FLAGS), 0);
        Kind::Plus
    }
    /// I segni nel processore: caldi, o presi da `Cpu`. Usa rax.
    fn warm(&mut self) -> Kind {
        if let Some(k) = self.hot { return k; }
        self.x.op(0, false, &[0x0F, 0xB7], AX, M(BP, FLAGS), 0);
        self.x.b(&[0x04, 0x7F, 0x9E]);
        Kind::Plus
    }
    /// La condizione `c` di Arm con i segni di adesso: il codice Intel, e che cosa decide prima la parità (dopo un confronto
    /// fra decimali): vero, falso o niente.
    fn when(&mut self, c: u32, kind: &mut Kind) -> (Option<bool>, u8) {
        const MINUS: [u8; 14] = [4, 5, 3, 2, 8, 9, 0, 1, 7, 6, 13, 12, 15, 14];
        let c = c as usize;
        match *kind {
            Kind::Float => match c { 0 => (Some(false), 4), 1 => (Some(true), 5), 2 | 5 => (Some(true), 3), 3 | 4 => (Some(false), 2), 6 => (None, 10), 7 => (None, 11), 8 => (Some(true), 7), 9 => (Some(false), 6), 10 => (None, 3), 11 => (None, 2), 12 => (None, 7), _ => (None, 6) },
            Kind::Plus if c == 8 || c == 9 => { self.x.b(&[0xF5]); *kind = Kind::Minus; if self.hot.is_some() { self.hot = Some(Kind::Minus); } (None, MINUS[c]) }
            Kind::Plus if c == 2 || c == 3 => (None, MINUS[c] ^ 1),
            _ => (None, MINUS[c]),
        }
    }
    /// La condizione, coi segni caldi o ripresi da `Cpu`.
    pub fn ask(&mut self, c: u32) -> (Option<bool>, u8) { let mut k = self.warm(); self.when(c, &mut k) }
    /// Salta se è vero: i buchi da riempire con la meta.
    pub fn jump_when(&mut self, (parity, cc): (Option<bool>, u8)) -> Vec<Hole> {
        let mut v = Vec::new();
        let mut over = None;
        match parity { Some(true) => v.push(self.x.jump_if(10)), Some(false) => over = Some(self.x.jump_if(10)), None => {} }
        v.push(self.x.jump_if(cc));
        if let Some(h) = over { self.x.land(h); }
        v
    }

    /// Va all'istruzione numero `t` del testo.
    fn go(&mut self, t: usize) {
        if (self.from..self.to).contains(&t) && t != self.to { let h = self.x.jump(); self.fix.push((h, t)); return; }
        let s = self.slot(t);
        self.x.op(0, false, &[0xFF], 4, s, 0);
    }
    /// Il posto nella tabella di un'istruzione di un altro pezzo; se è vuoto ci si mette una strada che la fa tradurre.
    fn slot(&mut self, t: usize) -> Rm {
        if t >= self.text.len() { return P(unsafe { &(*self.a).ways[0] } as *const usize as u64); }
        // SAFETY: si traduce uno per volta.
        let s = unsafe { (*self.a).slot(t) };
        if s.load(Relaxed) == 0 { self.later.push(Later::Blank(t)); }
        P(s as *const AtomicUsize as u64)
    }
    fn branch_if(&mut self, how: (Option<bool>, u8), t: usize) {
        for h in self.jump_when(how) { if (self.from..self.to).contains(&t) { self.fix.push((h, t)); } else { self.later.push(Later::Away(h, t)); } }
    }
    /// Mette in x30 dove tornare, e lo lascia anche sulla nostra pila.
    fn link(&mut self, r: u8) {
        let to = self.pc(self.k + 1);
        self.address(r, to);
        self.x.store(true, r, M(BP, 30 * 8 - MID));
        self.x.b(&[0x50 | r]);
    }
    fn unlink(&mut self) { self.x.lea(true, 4, M(4, 8)); }

    /// Traduce un'istruzione; falso se la deve fare `step`.
    fn one(&mut self, i: u32) -> bool {
        match i >> 25 & 15 {
            8 | 9 => self.immediate(i),
            10 | 11 => self.branch(i),
            5 | 13 => self.register(i),
            4 | 6 | 12 | 14 => self.memory(i),
            7 | 15 => self.vector(i),
            _ => false,
        }
    }

    /// r = a op b. `k`: 0 add, 1 or, 4 and, 5 sub, 6 xor. `a` è il numero di un registro Arm (31 è zero, o la pila con `sp`).
    fn three(&mut self, w: bool, k: u8, r: u8, a: u32, sp: bool, b: Rm) {
        let a = if a == 31 && !sp { None } else { Some(self.rm(a)) };
        let mut b = b;
        if b == R(r) && a != Some(R(r)) {
            if let (Some(a), true) = (a, k != 5) { self.x.op(0, w, &[3 | k << 3], r, a, 0); return; }
            self.x.load(w, CX, b);
            b = R(CX);
        }
        match a { Some(a) => if a != R(r) { self.x.load(w, r, a); }, None => self.x.set(r, 0) }
        self.x.op(0, w, &[3 | k << 3], r, b, 0);
    }

    fn immediate(&mut self, i: u32) -> bool {
        let (w, d, n) = (i >> 31 != 0, bits(i, 0, 5), bits(i, 5, 5));
        match i >> 23 & 7 {
            0 | 1 => {
                let off = sext((bits(i, 5, 19) << 2 | bits(i, 29, 2)) as u64, 21);
                let at = self.pc(self.k);
                let v = if w { (at & !4095).wrapping_add(off << 12) } else { at.wrapping_add(off) };
                if d != 31 { let r = self.dst(d, AX); self.address(r, v); self.put(d, r); }
            }
            2 => {
                let v = (bits(i, 10, 12) << (12 * bits(i, 22, 1))) as i32;
                let (minus, keep) = (i >> 30 & 1 != 0, i >> 29 & 1 != 0);
                let from = self.rm(n);
                let k = if minus { 5 } else { 0 };
                if keep {
                    if d == 31 && minus { self.x.alu(w, 7, from, v); } else {
                        let r = self.dst(d, AX);
                        if from != R(r) { self.x.load(w, r, from); }
                        self.x.alu(w, k, R(r), v);
                        // `mov` non tocca i segni.
                        self.put(d, r);
                    }
                    self.flags(if minus { Kind::Minus } else { Kind::Plus });
                    return true;
                }
                if d == n && w && from == self.rm(d) { self.x.alu(true, k, from, v); return true; }
                let r = if d == 31 { 15 } else { self.dst(d, AX) };
                match from {
                    R(b) => if v == 0 { self.x.load(w, r, R(b)); } else { self.x.lea(w, r, M(b, if minus { -v } else { v })); },
                    m => { self.x.load(w, r, m); self.x.alu(w, k, R(r), v); }
                }
                if d != 31 { self.put(d, r); }
            }
            4 => {
                let op = bits(i, 29, 2);
                if !w && i >> 22 & 1 != 0 { return false; }
                let Some((m, _)) = int::mask(bits(i, 22, 1), bits(i, 10, 6), bits(i, 16, 6), true) else { return false };
                let m = if w { m } else { m as u32 as u64 };
                let k = [4, 1, 6, 4][op as usize];
                // Un numero corto basta se allargato col segno è lo stesso, o se la metà alta va comunque a zero.
                let half = !w || k == 4 && m >> 32 == 0;
                let short = half || m as i32 as i64 as u64 == m;
                if op == 3 && d == 31 {
                    if short && !(w && half && m >> 31 != 0) { let a = self.rm(n); if n == 31 { return false; } self.x.op(0, !half, &[0xF7], 0, a, 4); self.x.d(m as u32); } else { if n == 31 { return false; } self.x.set(CX, m); let a = self.rm(n); self.x.op(0, w, &[0x85], CX, a, 0); }
                    self.flags(Kind::Plus);
                    return true;
                }
                if op == 3 && w && half && m >> 31 != 0 { self.x.set(CX, m); let r = self.dst(d, AX); self.three(true, 4, r, n, false, R(CX)); self.put(d, r); self.flags(Kind::Plus); return true; }
                let r = if d == 31 { AX } else { self.dst(d, AX) };
                if n == 31 { self.x.set(r, if k == 4 { 0 } else { m }); if op == 3 { return false; } } else if short {
                    let a = self.rm(n);
                    if a != R(r) { self.x.load(!half, r, a); }
                    self.x.alu(!half, k, R(r), m as i32);
                } else {
                    self.x.set(CX, m);
                    self.three(true, k, r, n, false, R(CX));
                }
                if op == 3 { self.put(d, r); self.flags(Kind::Plus); } else { self.put_sp(d, r); }
            }
            5 => {
                if d == 31 { return true; }
                let by = 16 * bits(i, 21, 2);
                if !w && by > 16 { return false; }
                let part = (bits(i, 5, 16) as u64) << by;
                match bits(i, 29, 2) {
                    3 => {
                        let r = self.dst(d, AX);
                        self.copy(w, r, d);
                        self.x.set(CX, !(0xFFFF << by) & if w { !0 } else { 0xFFFF_FFFF });
                        self.x.op(0, w, &[0x23], r, R(CX), 0);
                        if part != 0 { self.x.set(CX, part); self.x.op(0, w, &[0x0B], r, R(CX), 0); }
                        self.put(d, r);
                    }
                    1 => return false,
                    o => {
                        // Un numero lungo si scrive in più istruzioni: qui in una.
                        let mut v = if o == 0 { !part } else { part };
                        let mut j = self.k + 1;
                        while j < self.to && !self.join[j - self.from] && self.text[j] & 0xFF80_001F == (i & 0x8000_0000 | 0x7280_0000 | d) {
                            let m = self.text[j];
                            let by = 16 * bits(m, 21, 2);
                            v = v & !(0xFFFF << by) | (bits(m, 5, 16) as u64) << by;
                            j += 1;
                        }
                        self.skip = j;
                        let r = self.dst(d, AX);
                        self.x.set(r, if w { v } else { v as u32 as u64 });
                        self.put(d, r);
                    }
                }
            }
            6 => return self.field(i, w, d, n),
            7 => {
                let (m, s) = (bits(i, 16, 5), bits(i, 10, 6));
                if bits(i, 29, 2) != 0 || bits(i, 21, 2) != w as u32 * 2 || !w && s > 31 || d == 31 { return false; }
                self.copy(w, AX, m);
                if m == n { self.x.shift(w, 1, AX, s); } else if s != 0 { let h = self.src(n, CX); self.x.op(0, w, &[0x0F, 0xAC], h, R(AX), 1); self.x.b(&[s as u8]); }
                self.give(d, AX);
            }
            _ => return false,
        }
        true
    }
    /// Porta `r` in xD.
    fn give(&mut self, d: u32, r: u8) { if d != 31 { match self.rm(d) { R(t) => self.x.load(true, t, R(r)), m => self.x.store(true, r, m) } } }

    /// Pezzi di registro: spostamenti, allargamenti, `ubfx`, `bfi`…
    fn field(&mut self, i: u32, w: bool, d: u32, n: u32) -> bool {
        let (op, r, s, top) = (bits(i, 29, 2), bits(i, 16, 6), bits(i, 10, 6), if w { 63 } else { 31 });
        if (i >> 22 & 1 != 0) != w || !w && (r | s) > 31 || op == 3 || d == 31 { return false; }
        if op == 1 {
            // Un pezzo di xN dentro xD.
            let Some((a, t)) = int::mask(w as u32, s, r, false) else { return false };
            let m = a & t & if w { !0 } else { 0xFFFF_FFFF };
            self.copy(w, AX, n);
            self.x.shift(w, 1, AX, r);
            if m as u32 as u64 == m { self.x.alu(false, 4, R(AX), m as i32); } else { self.x.set(CX, m); self.x.op(0, true, &[0x23], AX, R(CX), 0); }
            let to = self.dst(d, DX);
            self.copy(w, to, d);
            let keep = !m & if w { !0 } else { 0xFFFF_FFFF };
            if !w || keep as i32 as i64 as u64 == keep { self.x.alu(w, 4, R(to), keep as i32); } else { self.x.set(CX, keep); self.x.op(0, true, &[0x23], to, R(CX), 0); }
            self.x.op(0, w, &[0x0B], to, R(AX), 0);
            self.put(d, to);
            return true;
        }
        let to = self.dst(d, AX);
        let from = if n == 31 { self.x.set(CX, 0); R(CX) } else { self.rm(n) };
        let signed = op == 0;
        match (r, s) {
            (0, 7) => { let f = self.low(from); self.x.op(0, signed && w, &[0x0F, if signed { 0xBE } else { 0xB6 }], to, f, 0); }
            (0, 15) => self.x.op(0, signed && w, &[0x0F, if signed { 0xBF } else { 0xB7 }], to, from, 0),
            (0, 31) if w => if signed { self.x.op(0, true, &[0x63], to, from, 0) } else { self.x.load(false, to, from) },
            _ => {
                self.x.load(w, to, from);
                let right = if signed { 7 } else { 5 };
                if s == top { self.x.shift(w, right, to, r); } else if !signed && r == s + 1 { self.x.shift(w, 4, to, top - s); } else if !signed && r <= s && s - r < 31 {
                    self.x.shift(w, 5, to, r);
                    self.x.alu(false, 4, R(to), ((1u32 << (s - r + 1)) - 1) as i32);
                } else {
                    self.x.shift(w, 4, to, top - s);
                    self.x.shift(w, right, to, if r <= s { top - s + r } else { top - s - (top + 1 - r) });
                }
            }
        }
        self.put(d, to);
        true
    }
    /// Il byte basso di un registro: per rsi e rdi serve un prefisso.
    fn low(&mut self, m: Rm) -> Rm { if let R(r @ 4..=7) = m { self.x.load(false, CX, R(r)); R(CX) } else { m } }

    fn register(&mut self, i: u32) -> bool {
        let (w, d, n, m) = (i >> 31 != 0, bits(i, 0, 5), bits(i, 5, 5), bits(i, 16, 5));
        let (minus, keep) = (i >> 30 & 1 != 0, i >> 29 & 1 != 0);
        if i >> 28 & 1 == 0 {
            let (kind, by) = (bits(i, 22, 2), bits(i, 10, 6));
            let logic = i >> 24 & 1 == 0;
            let long = !logic && i >> 21 & 1 != 0;
            if !long && !w && by > 31 || !logic && kind == 3 || long && (kind != 0 || by & 7 > 4) { return false; }
            let k = if logic { [4, 1, 6, 4][bits(i, 29, 2) as usize] } else if minus { 5 } else { 0 };
            let not = logic && i >> 21 & 1 != 0;
            let quiet = if logic { k != 4 || bits(i, 29, 2) != 3 } else { !keep };
            // `mov`.
            if logic && k == 1 && n == 31 && by == 0 && !not {
                if d != 31 { let r = self.dst(d, AX); self.copy(w, r, m); self.put(d, r); }
                return true;
            }
            // Somma senza segni: `lea`, che non ha bisogno di copie.
            if quiet && !logic && !minus && (!long && kind == 0 && by < 4 || long && by >> 3 & 3 == 3 && by & 7 < 4) && m != 31 && (long || n != 31) {
                let a = self.base(n, AX);
                let b = self.src(m, CX);
                let r = if d == 31 { if long { 15 } else { AX } } else { self.dst(d, AX) };
                self.x.lea(w, r, X(a, b, (by & 7) as u8, 0));
                if d != 31 { self.put(d, r); }
                return true;
            }
            let b = if long || by != 0 || not || m == 31 {
                self.copy(w || long, CX, m);
                if long { self.stretch(by >> 3); self.x.shift(true, 4, CX, by & 7); } else if by != 0 { self.x.shift(w, [4, 5, 7, 1][kind as usize], CX, by); }
                if not { self.x.op(0, w, &[0xF7], 2, R(CX), 0); }
                R(CX)
            } else { self.rm(m) };
            if d == 31 && !quiet && (minus || logic) {
                let a = if long { self.base(n, AX) } else { self.src(n, AX) };
                if logic { let R(b) = (match b { R(b) => R(b), m => { self.x.load(w, DX, m); R(DX) } }) else { return false }; self.x.op(0, w, &[0x85], b, R(a), 0); } else { self.x.op(0, w, &[0x3B], a, b, 0); }
            } else {
                let r = if d == 31 { if long && quiet { 15 } else { AX } } else { self.dst(d, AX) };
                if d == 31 && quiet && !long { return true; }
                self.three(w, k, r, n, long, b);
                if d != 31 { self.put(d, r); }
            }
            if !quiet { self.flags(if k == 5 { Kind::Minus } else { Kind::Plus }); }
            return true;
        }
        match i >> 21 & 15 {
            // `adc`, `sbc`.
            0 if bits(i, 10, 6) == 0 => {
                let kind = self.warm();
                let r = self.dst(d, AX);
                let safe = m != 31 && self.rm(m) != R(r);
                if !safe { self.copy(w, CX, m); }
                let b = if safe { self.rm(m) } else { R(CX) };
                self.copy(w, r, n);
                if (kind == Kind::Minus) != minus { self.x.b(&[0xF5]); }
                self.x.op(0, w, &[if minus { 0x1B } else { 0x13 }], r, b, 0);
                if d != 31 { self.put(d, r); }
                self.hot = None;
                if keep { self.flags(if minus { Kind::Minus } else { Kind::Plus }); }
            }
            // `ccmp`, `ccmn`.
            2 if keep && i & 0x410 == 0 => {
                let cond = bits(i, 12, 4);
                if cond > 13 { return false; }
                let mut kind = self.warm();
                // Il confronto parte dai registri: si preparano prima, i segni restano.
                let a = self.src(n, DX);
                let b = if i >> 11 & 1 != 0 { None } else if m == 31 { self.x.set(CX, 0); Some(R(CX)) } else { Some(self.rm(m)) };
                let how = self.when(cond, &mut kind);
                let yes = self.jump_when(how);
                let f = i & 15;
                // I segni scritti nell'istruzione, col riporto dalla parte della differenza (o della somma).
                let c = (f >> 1 & 1) ^ minus as u32;
                self.x.set(AX, ((f >> 3 & 1) << 15 | (f >> 2 & 1) << 14 | c << 8 | f & 1) as u64);
                self.x.b(&[0x04, 0x7F, 0x9E]);
                let end = self.x.jump();
                for h in yes { self.x.land(h); }
                if minus {
                    match b { None => self.x.alu(w, 7, R(a), m as i32), Some(b) => self.x.op(0, w, &[0x3B], a, b, 0) }
                } else {
                    self.x.load(w, AX, R(a));
                    match b { None => self.x.alu(w, 0, R(AX), m as i32), Some(b) => self.x.op(0, w, &[0x03], AX, b, 0) }
                }
                self.x.land(end);
                self.hot = None;
                self.flags(if minus { Kind::Minus } else { Kind::Plus });
            }
            // `csel`, `csinc`, `csinv`, `csneg`.
            4 if !keep && i >> 11 & 1 == 0 => {
                let (cond, inc) = (bits(i, 12, 4), i >> 10 & 1 != 0);
                if cond > 13 || d == 31 { return false; }
                let how = self.ask(cond);
                if n == 31 && m == 31 && (inc != minus) && how.0.is_none() {
                    // `cset`, `csetm`.
                    self.x.op(0, false, &[0x0F, 0x90 | how.1 ^ 1], 0, R(AX), 0);
                    let r = self.dst(d, AX);
                    self.x.op(0, false, &[0x0F, 0xB6], r, R(AX), 0);
                    if minus { self.x.op(0, w, &[0xF7], 2, R(r), 0); self.x.lea(w, r, M(r, 1)); }
                    self.put(d, r);
                    return true;
                }
                // In rcx il secondo, cambiato; poi il primo se è vero. `not` e `lea` non toccano i segni.
                self.copy(w, CX, m);
                if minus { self.x.op(0, w, &[0xF7], 2, R(CX), 0); }
                if inc { self.x.lea(w, CX, M(CX, 1)); }
                if how.0.is_none() {
                    let a = if n == 31 { self.x.set(DX, 0); R(DX) } else { self.rm(n) };
                    self.x.op(0, w, &[0x0F, 0x40 | how.1], CX, a, 0);
                } else {
                    let no = { let t = self.jump_when(how); let h = self.x.jump(); for t in t { self.x.land(t); } h };
                    self.copy(w, CX, n);
                    self.x.land(no);
                }
                self.give(d, CX);
            }
            6 if !keep && !minus && d != 31 => {
                match bits(i, 10, 6) {
                    8..=11 => {
                        self.copy(true, CX, m);
                        let r = self.dst(d, AX);
                        self.copy(w, r, n);
                        self.x.op(0, w, &[0xD3], [4, 5, 7, 1][bits(i, 10, 2) as usize], R(r), 0);
                        self.put(d, r);
                    }
                    k @ (2 | 3) => {
                        self.copy(w, CX, m);
                        self.copy(w, AX, n);
                        self.x.op(0, w, &[0x85], CX, R(CX), 0);
                        let zero = self.x.jump_if(4);
                        let mut end = Vec::new();
                        if k == 2 { self.x.b(&[0x31, 0xD2]); self.x.op(0, w, &[0xF7], 6, R(CX), 0); } else {
                            // Il più piccolo diviso -1 non ci sta e Intel si ferma: -1 cambia solo il segno.
                            self.x.alu(w, 7, R(CX), -1);
                            let fine = self.x.jump_if(5);
                            self.x.op(0, w, &[0xF7], 3, R(AX), 0);
                            end.push(self.x.jump());
                            self.x.land(fine);
                            if w { self.x.b(&[0x48]); }
                            self.x.b(&[0x99]);
                            self.x.op(0, w, &[0xF7], 7, R(CX), 0);
                        }
                        end.push(self.x.jump());
                        self.x.land(zero);
                        self.x.set(AX, 0);
                        for h in end { self.x.land(h); }
                        if !w { self.x.load(false, AX, R(AX)); }
                        self.give(d, AX);
                    }
                    _ => return false,
                }
            }
            6 if !keep && d != 31 => match (m, bits(i, 10, 6)) {
                (0, 0) => {
                    // `rbit`: si girano i byte, poi i mezzi byte, le coppie e i bit.
                    self.copy(w, AX, n);
                    if w { self.x.b(&[0x48]); }
                    self.x.b(&[0x0F, 0xC8]);
                    for (s, k) in [(4, 0x0F0F_0F0F_0F0F_0F0Fu64), (2, 0x3333_3333_3333_3333), (1, 0x5555_5555_5555_5555)] {
                        let k = if w { k } else { k as u32 as u64 };
                        self.x.load(w, DX, R(AX));
                        self.x.set(CX, k);
                        self.x.shift(w, 5, DX, s);
                        self.x.op(0, w, &[0x23], AX, R(CX), 0);
                        self.x.op(0, w, &[0x23], DX, R(CX), 0);
                        self.x.shift(w, 4, AX, s);
                        self.x.op(0, w, &[0x0B], AX, R(DX), 0);
                    }
                    self.give(d, AX);
                }
                (0, 2 | 3) => {
                    self.copy(w, AX, n);
                    if w { self.x.b(&[0x48]); }
                    self.x.b(&[0x0F, 0xC8]);
                    if w && bits(i, 10, 6) == 2 { self.x.shift(true, 1, AX, 32); }
                    self.give(d, AX);
                }
                (0, 4) => {
                    let a = self.src(n, CX);
                    let top = if w { 63 } else { 31 };
                    self.x.set(DX, 2 * top + 1);
                    self.x.op(0, w, &[0x0F, 0xBD], AX, R(a), 0);
                    self.x.op(0, false, &[0x0F, 0x44], AX, R(DX), 0);
                    self.x.alu(false, 6, R(AX), top as i32);
                    self.give(d, AX);
                }
                (1, 0..=17) => {}
                _ => return false,
            },
            8..=15 if !minus && !keep && d != 31 => {
                let (e, less) = (bits(i, 10, 5), i >> 15 & 1 != 0);
                match (i >> 21 & 7, w) {
                    (0, _) => { self.copy(w, AX, n); let b = if m == 31 { return false } else { self.rm(m) }; self.x.op(0, w, &[0x0F, 0xAF], AX, b, 0); }
                    (1 | 5, true) if n != 31 && m != 31 => {
                        let (a, b) = (self.rm(n), self.rm(m));
                        if i >> 23 & 1 == 0 { self.x.op(0, true, &[0x63], AX, a, 0); self.x.op(0, true, &[0x63], CX, b, 0); } else { self.x.load(false, AX, a); self.x.load(false, CX, b); }
                        self.x.op(0, true, &[0x0F, 0xAF], AX, R(CX), 0);
                    }
                    (2 | 6, true) if !less && m != 31 => {
                        self.copy(true, AX, n);
                        let b = self.rm(m);
                        self.x.op(0, true, &[0xF7], if i >> 23 & 1 == 0 { 5 } else { 4 }, b, 0);
                        self.give(d, DX);
                        return true;
                    }
                    _ => return false,
                }
                if e == 31 {
                    if less { self.x.op(0, w, &[0xF7], 3, R(AX), 0); }
                    self.give(d, AX);
                } else if less {
                    self.copy(w, CX, e);
                    self.x.op(0, w, &[0x2B], CX, R(AX), 0);
                    self.give(d, CX);
                } else {
                    let e = self.rm(e);
                    self.x.op(0, w, &[0x03], AX, e, 0);
                    self.give(d, AX);
                }
            }
            _ => return false,
        }
        true
    }
    /// rcx allargato come dice `how` (`uxtb`…`sxtx`).
    fn stretch(&mut self, how: u32) {
        match how {
            0 => self.x.op(0, false, &[0x0F, 0xB6], CX, R(CX), 0),
            1 => self.x.op(0, false, &[0x0F, 0xB7], CX, R(CX), 0),
            2 => self.x.load(false, CX, R(CX)),
            4 => self.x.op(0, true, &[0x0F, 0xBE], CX, R(CX), 0),
            5 => self.x.op(0, true, &[0x0F, 0xBF], CX, R(CX), 0),
            6 => self.x.op(0, true, &[0x63], CX, R(CX), 0),
            _ => {}
        }
    }

    fn branch(&mut self, i: u32) -> bool {
        let t = bits(i, 0, 5);
        let to = self.target(self.k);
        match i >> 29 {
            0 | 4 => {
                let Some(to) = to else {
                    // Fuori dal testo.
                    let v = self.pc(self.k).wrapping_add(sext((i & 0x3FF_FFFF) as u64, 26) << 2);
                    if i >> 31 != 0 { self.link(CX); }
                    self.x.set(AX, v);
                    let leap = unsafe { (*self.a).leap };
                    self.x.go(leap);
                    if i >> 31 != 0 { let at = self.x.here() - 5; self.x.buf[at] = 0xE8; self.unlink(); }
                    return true;
                };
                if i >> 31 == 0 { self.go(to); return true; }
                let away = if (self.from..self.to).contains(&to) { None } else { Some(self.slot(to)) };
                self.link(AX);
                match away {
                    None => { self.x.b(&[0xE8]); self.x.d(0); let h = Hole(self.x.here() - 4); self.fix.push((h, to)); }
                    Some(s) => self.x.op(0, false, &[0xFF], 2, s, 0),
                }
                self.unlink();
            }
            1 | 5 => {
                let Some(to) = to else { return false };
                if i >> 25 & 1 == 0 {
                    if t == 31 { return false; }
                    let a = self.rm(t);
                    if let R(r) = a { self.x.op(0, i >> 31 != 0, &[0x85], r, a, 0); } else { self.x.alu(i >> 31 != 0, 7, a, 0); }
                    self.branch_if((None, 4 | (i >> 24 & 1) as u8), to);
                } else {
                    if t == 31 { return false; }
                    let k = i >> 31 << 5 | bits(i, 19, 5);
                    let a = self.rm(t);
                    // `bt`: il bit finisce nel riporto.
                    self.x.op(0, k > 31, &[0x0F, 0xBA], 4, a, 1);
                    self.x.b(&[k as u8]);
                    self.branch_if((None, 3 ^ (i >> 24 & 1) as u8), to);
                }
            }
            2 if i >> 24 & 1 == 0 => {
                let Some(to) = to else { return false };
                if i & 15 > 13 { self.go(to); return true; }
                let how = self.ask(i & 15);
                self.branch_if(how, to);
            }
            6 if i >> 25 & 1 != 0 => {
                let (op, k) = (i >> 21 & 15, bits(i, 10, 6));
                if bits(i, 16, 5) != 31 || !(k == 0 && i & 31 == 0 && op < 3 || k & !1 == 2 && matches!(op, 0 | 1 | 2 | 8 | 9)) { return false; }
                let n = if op == 2 && k != 0 { 30 } else { bits(i, 5, 5) };
                let leap = unsafe { (*self.a).leap };
                if n == 31 { self.x.load(true, AX, R(15)); } else { self.copy(true, AX, n); }
                if op & 7 == 1 { self.link(CX); self.x.call(leap); self.unlink(); return true; }
                if op == 2 {
                    self.x.op(0, true, &[0x3B], AX, M(4, 8), 0);
                    let no = self.x.jump_if(5);
                    self.x.b(&[0xC3]);
                    self.x.land(no);
                }
                self.x.go(leap);
            }
            // Suggerimenti; le barriere fra letture, e fra scritture, Intel le fa già.
            6 if i & 0xFFFF_F01F == 0xD503_201F || i & 0xFFFF_F0DF == 0xD503_309F && i & 0x300 != 0x300 => {}
            6 if i & 0xFFFF_F0DF == 0xD503_309F => self.x.b(&[0x0F, 0xAE, 0xF0]),
            // Le variabili del thread.
            6 if i & 0xFFFF_FFC0 == 0xD53B_D040 && t != 31 => {
                let r = self.dst(t, AX);
                let at = core::mem::offset_of!(Cpu, tls) as i32 - MID + (i >> 5 & 1) as i32 * 8;
                self.x.load(true, r, M(BP, at));
                self.put(t, r);
            }
            _ => return false,
        }
        true
    }

    fn memory(&mut self, i: u32) -> bool {
        let (size, t, n, fp) = (bits(i, 30, 2) as u8, bits(i, 0, 5), bits(i, 5, 5), i >> 26 & 1 != 0);
        match (i >> 27 & 7, i >> 24 & 3) {
            (7, h) => {
                let op = bits(i, 22, 2);
                let s = if fp { (op as u8 & 2) << 1 | size } else { size };
                if s > 4 { return false; }
                if h == 1 {
                    let b = self.base(n, AX);
                    return self.one_mem(fp, s, op, t, M(b, (bits(i, 10, 12) << s) as i32));
                }
                if h != 0 { return false; }
                if i >> 21 & 1 == 0 {
                    let (off, how) = (sext(bits(i, 12, 9) as u64, 9) as i32, i >> 10 & 3);
                    if how & 1 != 0 && !fp && (t == n && n != 31 || size == 3 && op == 2) || how == 2 && fp { return false; }
                    let b = self.base(n, AX);
                    if !self.one_mem(fp, s, op, t, M(b, if how == 1 { 0 } else { off })) { return false; }
                    if how & 1 != 0 { let at = self.rm(n); self.x.alu(true, 0, at, off); }
                    return true;
                }
                if i >> 10 & 3 == 2 {
                    let (how, m, by) = (bits(i, 13, 3), bits(i, 16, 5), if i >> 12 & 1 != 0 { s } else { 0 });
                    if how & 2 == 0 || m == 31 { return false; }
                    let mut x = CX;
                    if how & 3 == 3 && by < 4 { x = self.src(m, CX); } else { let a = self.rm(m); if how == 6 { self.x.op(0, true, &[0x63], CX, a, 0); } else { self.x.load(how & 3 == 3, CX, a); } }
                    let mut by = by;
                    if by == 4 { self.x.shift(true, 4, CX, 4); by = 0; }
                    let b = self.base(n, AX);
                    return self.one_mem(fp, s, op, t, X(b, x, by, 0));
                }
                i >> 10 & 3 == 0 && !fp && self.atomic(i, size, t, n)
            }
            (5, h) => {
                let (get, u, how) = (i >> 22 & 1 != 0, bits(i, 10, 5), (h << 1 | i >> 23 & 1) & 3);
                if size == 3 || !fp && size == 1 { return false; }
                let s = if fp { 2 + size } else { 2 + (size >> 1) };
                let off = (sext(bits(i, 15, 7) as u64, 7) << s) as i32;
                if how & 1 != 0 && !fp && n != 31 && (t == n || u == n) { return false; }
                let b = self.base(n, AX);
                let a = if how == 1 { 0 } else { off };
                if get && !fp && self.dst(t, DX) == b {
                    // Il primo copre l'indirizzo: per ultimo.
                    self.x.load(s == 3, AX, M(b, a));
                    if !self.one_mem(false, s, 1, u, M(b, a + (1 << s))) { return false; }
                    self.give(t, AX);
                    return true;
                }
                let op = if fp && s == 4 { 2 } else { 0 } | get as u32;
                if !self.one_mem(fp, s, op, t, M(b, a)) || !self.one_mem(fp, s, op, u, M(b, a + (1 << s))) { return false; }
                if how & 1 != 0 { let at = self.rm(n); self.x.alu(true, 0, at, off); }
                true
            }
            (3, 0) => {
                let at = self.pc(self.k).wrapping_add(sext(bits(i, 5, 19) as u64, 19) << 2);
                if size == 3 && !fp { return true; }
                if size == 3 { return false; }
                self.address(AX, at);
                if fp { self.one_mem(true, 2 + size, 1, t, M(AX, 0)) } else { self.one_mem(false, if size == 1 { 3 } else { 2 }, if size == 2 { 2 } else { 1 }, t, M(AX, 0)) }
            }
            (1, 0 | 1) if fp => self.lists(i),
            // `ldxr`, `stxr`: quello che c'era si ricorda, e si scrive solo se c'è ancora.
            (1, 0) if !fp && i >> 23 & 1 == 0 && i >> 21 & 1 == 0 => {
                let (at, was) = (M(BP, core::mem::offset_of!(Cpu, hold.0) as i32 - MID), M(BP, core::mem::offset_of!(Cpu, hold.1) as i32 - MID));
                let b = self.base(n, CX);
                if i >> 22 & 1 != 0 {
                    self.x.store(true, b, at);
                    let code: &[u8] = [&[0x0F, 0xB6][..], &[0x0F, 0xB7], &[0x8B], &[0x8B]][size as usize];
                    self.x.op(0, size == 3, code, AX, M(b, 0), 0);
                    self.x.store(true, AX, was);
                    self.give(t, AX);
                    return true;
                }
                self.x.load(true, AX, was);
                self.x.op(0, true, &[0x3B], b, at, 0);
                let no = self.x.jump_if(5);
                self.copy(true, DX, t);
                self.x.b(&[0xF0]);
                self.sized(&[0x0F, 0xB1], size, DX, M(b, 0));
                self.x.land(no);
                self.x.op(0, false, &[0x0F, 0x95], 0, R(AX), 0);
                self.x.op(0, false, &[0x0F, 0xB6], AX, R(AX), 0);
                self.x.op(0, true, &[0xC7], 0, at, 4);
                self.x.d(0);
                self.give(bits(i, 16, 5), AX);
                true
            }
            // `ldar`, `stlr`, `cas`.
            (1, 0) if !fp && i >> 23 & 1 != 0 => {
                let (get, m) = (i >> 22 & 1 != 0, bits(i, 16, 5));
                if i >> 21 & 1 == 0 {
                    let b = self.base(n, AX);
                    if get { return self.one_mem(false, size, 1, t, M(b, 0)); }
                    self.copy(true, DX, t);
                    self.sized(&[0x87], size, DX, M(b, 0));
                    return true;
                }
                if m == 31 { return false; }
                self.copy(true, DX, t);
                let b = self.base(n, CX);
                self.copy(size == 3, AX, m);
                self.x.b(&[0xF0]);
                self.sized(&[0x0F, 0xB1], size, DX, M(b, 0));
                self.widen(size, AX);
                self.give(m, AX);
                true
            }
            _ => false,
        }
    }
    /// Un'operazione di 2^s byte fra un registro e la memoria: il codice dato è quello a 32 bit, quello a 8 bit è uno meno.
    fn sized(&mut self, code: &[u8], s: u8, r: u8, m: Rm) {
        let mut c = [0u8; 2];
        c[..code.len()].copy_from_slice(code);
        if s == 0 { c[code.len() - 1] -= 1; }
        self.x.op(if s == 1 { 0x66 } else { 0 }, s == 3, &c[..code.len()], if s == 0 && r > 3 && r < 8 { r | 0x80 } else { r }, m, 0);
    }
    fn widen(&mut self, s: u8, r: u8) { match s { 0 => self.x.op(0, false, &[0x0F, 0xB6], r, R(r), 0), 1 => self.x.op(0, false, &[0x0F, 0xB7], r, R(r), 0), 2 => self.x.load(false, r, R(r)), _ => {} } }
    fn atomic(&mut self, i: u32, s: u8, t: u32, n: u32) -> bool {
        let (m, op) = (bits(i, 16, 5), bits(i, 12, 4));
        if op == 12 && i >> 22 & 3 == 2 && m == 31 { let b = self.base(n, AX); return self.one_mem(false, s, 1, t, M(b, 0)); }
        if op != 0 && op != 8 && !(t == 31 && matches!(op, 1..=3)) { return false; }
        self.copy(true, DX, m);
        let b = self.base(n, AX);
        match op {
            0 => { self.x.b(&[0xF0]); self.sized(&[0x0F, 0xC1], s, DX, M(b, 0)); }
            8 => self.sized(&[0x87], s, DX, M(b, 0)),
            k => {
                if k == 1 { self.x.op(0, true, &[0xF7], 2, R(DX), 0); }
                self.x.b(&[0xF0]);
                self.sized(&[[0x21, 0x31, 0x09][k as usize - 1]], s, DX, M(b, 0));
                return true;
            }
        }
        if t != 31 { self.widen(s, DX); self.give(t, DX); }
        true
    }
    /// Un registro da o verso la memoria. Usa rdx (e per i decimali rdx e xmm12).
    fn one_mem(&mut self, fp: bool, s: u8, op: u32, t: u32, m: Rm) -> bool {
        if fp { return self.vector_mem(s, op & 1 != 0, t, m); }
        if op == 0 {
            if t == 31 {
                let (pre, code) = (if s == 1 { 0x66 } else { 0 }, if s == 0 { 0xC6 } else { 0xC7 });
                let n = [1, 2, 4, 4][s as usize];
                self.x.op(pre, s == 3, &[code], 0, m, n);
                self.x.b(&[0; 4][..n as usize]);
                return true;
            }
            let r = self.src(t, DX);
            self.sized(&[0x89], s, r, m);
            return true;
        }
        // `prfm`.
        if op == 2 && s == 3 { return true; }
        if op == 3 && s > 1 { return false; }
        let r = self.dst(t, DX);
        match (op, s) {
            (1, 0) => self.x.op(0, false, &[0x0F, 0xB6], r, m, 0),
            (1, 1) => self.x.op(0, false, &[0x0F, 0xB7], r, m, 0),
            (1, _) => self.x.load(s == 3, r, m),
            (_, 0) => self.x.op(0, op == 2, &[0x0F, 0xBE], r, m, 0),
            (_, 1) => self.x.op(0, op == 2, &[0x0F, 0xBF], r, m, 0),
            _ => self.x.op(0, true, &[0x63], r, m, 0),
        }
        self.put(t, r);
        true
    }
}
