//! La CPU per i programmi Linux (`haiku_cushion::Machine`): ring 3 in uno spazio di indirizzi tutto loro.
//!
//! Un programma Linux vuole la metà bassa della memoria intera (molti nascono a 0x400000, dove sta il
//! kernel). Perciò nelle sue tabelle il kernel non c'è proprio: resta solo una finestra di quattro pagine
//! nella parte alta, senza bit utente, con quello che serve alla CPU per tornare indietro: gli ingressi
//! delle trappole, GDT e TSS, una IDT e uno stack. L'ingresso salva i registri, rimette le tabelle del
//! kernel e torna a chi aveva chiamato `linux_enter`: da qui in poi è codice Rust normale.
//! Tutto sul core 0, dal ciclo della scrivania; il timer ferma il programma ogni millesimo.
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::arch::{asm, global_asm};
use core::ptr::{addr_of, addr_of_mut};
use haiku_cushion::files::{Files, Tree, What};
use haiku_cushion::mem::{Frame, Page, W, X};
use haiku_cushion::{Cpu, Fpu, Machine, Session, Trap, World};

use crate::fpu::{fpu_load, fpu_poison, fpu_save};
use crate::unimem::{phys, virt};
use crate::{idt, paging};

/// Indirizzo della finestra (voce 510 della PML4): codice, GDT e TSS, IDT, dati e stack.
pub const WIN: u64 = 0xFFFF_FF00_0000_0000;
const HEAD: u64 = WIN + 0x1000;
const TABLE: u64 = WIN + 0x2000;
const DATA: u64 = WIN + 0x3000;
/// Vettori con un ingresso nella finestra: eccezioni e interruzioni del kernel (32..50).
const VECTORS: usize = 64;
const USER_FLAGS: u64 = 0x24_4DD5;
const P: u64 = 1;
const RW: u64 = 2;
const U: u64 = 4;
const NX: u64 = 1 << 63;
const ADDR: u64 = 0x000F_FFFF_FFFF_F000;

global_asm!(
    ".balign 4096",
    "win_code:",
    ".set win_v, 0",
    ".rept 64",
    ".balign 16",
    // Chi non ha un codice d'errore ne riceve uno finto, così il frame è sempre `idt::Frame`.
    ".if (win_v == 8) || (win_v >= 10 && win_v <= 14) || (win_v == 17) || (win_v == 21) || (win_v == 29) || (win_v == 30)",
    ".else",
    ".byte 0x6a, 0",
    ".endif",
    ".byte 0x6a, win_v",
    "jmp win_trap",
    ".set win_v, win_v + 1",
    ".endr",
    // Dal ring 3, con le tabelle del programma: registri sullo stack della finestra, poi il kernel.
    "win_trap:",
    "push rax", "push rbx", "push rcx", "push rdx", "push rsi", "push rdi", "push rbp",
    "push r8", "push r9", "push r10", "push r11", "push r12", "push r13", "push r14", "push r15",
    "movabs rbx, {data}",
    "mov rax, [rbx]",
    "mov cr3, rax",
    "mov rsp, [rbx + 8]",
    // RFLAGS pulito: niente direzione, AC (che spegne SMAP) o interruzioni ancora accese.
    "push 2", "popfq",
    "pop rcx",
    fpu_save!("rcx"),
    "pop r15", "pop r14", "pop r13", "pop r12", "pop rbp", "pop rbx",
    "ret",
    // Verso il ring 3: r8 = tabelle del programma, rsp = i suoi 20 registri.
    "win_go:",
    // Buffer interni della CPU svuotati (MDS), come `to_user`.
    "movabs rbx, {data}",
    "verw word ptr [rbx + 16]",
    "mov cr3, r8",
    "pop r15", "pop r14", "pop r13", "pop r12", "pop r11", "pop r10", "pop r9", "pop r8",
    "pop rbp", "pop rdi", "pop rsi", "pop rdx", "pop rcx", "pop rbx", "pop rax",
    "iretq",
    ".balign 4096",
    // linux_enter(registri, cr3, vettoriali): torna alla trappola successiva. Interruzioni spente.
    ".global linux_enter",
    "linux_enter:",
    "push rbx", "push rbp", "push r12", "push r13", "push r14", "push r15",
    "push rdx",
    "movabs rbx, {data}",
    "mov [rbx + 8], rsp",
    "mov r8, rsi",
    "mov rsi, rdi",
    "lea rdi, [rbx + 4096 - 160]",
    "mov rsp, rdi",
    "mov ecx, 20",
    "cld",
    "rep movsq",
    "mov rcx, rdx",
    fpu_load!("rcx"),
    "lea rax, [rip + win_go]",
    "lea rcx, [rip + win_code]",
    "sub rax, rcx",
    "movabs rcx, {win}",
    "add rax, rcx",
    crate::spectre::retpoline_jmp!("rax"),
    win = const WIN,
    data = const DATA,
);

extern "C" {
    static win_code: u8;
    fn linux_enter(regs: *const u64, cr3: u64, fpu: *mut Fpu);
}

#[repr(C, align(4096))]
struct Table([[u64; 2]; 256]);
static mut IDT: Table = Table([[0; 2]; 256]);
/// `[0]` CR3 del kernel, `[1]` RSP del kernel, `[2]` selettore per `verw`; dalla fine in giù lo stack delle trappole.
#[repr(C, align(4096))]
struct Data([u64; 512]);
static mut SHARED: Data = Data([0; 512]);
/// Voce della PML4 con la finestra; 0 = i programmi Linux non possono girare.
static mut SLOT: u64 = 0;

/// Prepara la finestra. Dopo `paging::harden`, e di nuovo al risveglio dalla sospensione.
pub fn init() -> bool {
    // SAFETY: core 0, nessun programma Linux in corso; tabelle solo di questo modulo.
    unsafe {
        let code = addr_of!(win_code) as u64;
        idt::fill(&mut (*addr_of_mut!(IDT)).0, |v| (v < VECTORS).then_some(WIN + v as u64 * 16));
        let pages = [(code, false), (idt::head(), true), (addr_of!(IDT) as u64, false), (addr_of!(SHARED) as u64, true)];
        let Some(e) = paging::window(&pages) else { return false };
        (*addr_of_mut!(SHARED)).0[0] = paging::kernel_cr3();
        (*addr_of_mut!(SHARED)).0[2] = idt::KERNEL_DS as u64;
        idt::alias(HEAD);
        *addr_of_mut!(SLOT) = e;
        true
    }
}

/// Spazio di un processo: la PML4 e le tabelle sotto, una pagina ciascuna.
struct Space {
    top: Box<Frame>,
    tables: Vec<Box<Frame>>,
    /// Per la barriera tra programmi (`spectre::enter`).
    id: u64,
}

fn entries(f: &Frame) -> *mut u64 {
    f.0.as_ptr() as *mut u64
}

impl Space {
    /// Voce della tabella delle pagine per `va`; con `make` crea le tabelle che mancano.
    fn entry(&mut self, va: u64, make: bool) -> Option<*mut u64> {
        let mut t = entries(&self.top);
        for shift in [39, 30, 21] {
            // SAFETY: tabelle di questo spazio, indice sotto 512.
            unsafe {
                let e = t.add((va >> shift & 511) as usize);
                if *e & P == 0 {
                    if !make {
                        return None;
                    }
                    let f = Box::new(Frame([0; 4096]));
                    *e = phys(entries(&f) as u64) | P | RW | U;
                    self.tables.push(f);
                }
                t = virt(*e & ADDR) as *mut u64;
            }
        }
        // SAFETY: come sopra.
        Some(unsafe { t.add((va >> 12 & 511) as usize) })
    }

    /// Byte di memoria del programma, come li vede la CPU.
    fn byte(&mut self, va: u64) -> Option<u8> {
        // SAFETY: voce presente = pagina viva del processo.
        unsafe {
            let e = *self.entry(va, false)?;
            (e & P != 0).then(|| *((virt(e & ADDR) + (va & 4095)) as *const u8))
        }
    }
}

/// Gli spazi dei processi Linux. Uno solo nel sistema: vedi `machine`.
pub struct Cpu3 {
    spaces: Vec<Option<Space>>,
}
static mut CPU3: Cpu3 = Cpu3 { spaces: Vec::new() };

/// La macchina, se il sistema può far girare programmi Linux. Solo dal core 0.
pub fn machine() -> Option<&'static mut Cpu3> {
    // SAFETY: usata solo dal ciclo della scrivania sul core 0, mai da un'interruzione.
    unsafe { (*addr_of!(SLOT) != 0).then(|| &mut *addr_of_mut!(CPU3)) }
}

/// Rifà a mano la chiamata del gestore `h`, come se l'interruzione fosse arrivata qui nel kernel.
unsafe fn redeliver(h: u64) {
    asm!(
        "mov {t}, rsp",
        "and rsp, -16",
        "push {ss}", "push {t}", "pushfq", "push {cs}",
        "lea {t}, [rip + 2f]",
        "push {t}",
        crate::spectre::retpoline_jmp!("{h}"),
        "2:",
        t = out(reg) _,
        h = in(reg) h,
        ss = const idt::KERNEL_DS,
        cs = const idt::KERNEL_CS,
    );
}

impl Machine for Cpu3 {
    fn space(&mut self) -> Option<u32> {
        if crate::mem::frames_free() < 64 {
            return None;
        }
        let top = Box::new(Frame([0; 4096]));
        // SAFETY: pagina appena creata; la voce 510 è la finestra, senza bit utente.
        unsafe { *entries(&top).add(510) = *addr_of!(SLOT) };
        let s = Some(Space { top, tables: Vec::new(), id: crate::spectre::program() });
        let i = self.spaces.iter().position(|x| x.is_none()).unwrap_or(self.spaces.len());
        if i == self.spaces.len() { self.spaces.push(s) } else { self.spaces[i] = s }
        Some(i as u32)
    }

    fn free(&self) -> usize {
        crate::mem::frames_free()
    }

    fn tsc(&self) -> Option<(u64, u64)> {
        Some(crate::timer::tsc())
    }

    fn drop_space(&mut self, s: u32) {
        if let Some(x) = self.spaces.get_mut(s as usize) {
            *x = None;
        }
    }

    fn map(&mut self, s: u32, va: u64, p: Option<(&Page, u8)>) -> bool {
        let Some(Some(sp)) = self.spaces.get_mut(s as usize) else { return false };
        // Metà bassa soltanto: la finestra non si tocca.
        if va >> 47 != 0 || va & 4095 != 0 || p.is_some() && crate::mem::frames_free() < 16 {
            return false;
        }
        let Some(e) = sp.entry(va, p.is_some()) else { return true };
        let v = p.map_or(0, |(p, prot)| phys(entries(&p.0) as u64) | P | U | if prot & W != 0 { RW } else { 0 } | if prot & X == 0 { NX } else { 0 });
        // SAFETY: voce di questo spazio; il CR3 si ricarica a ogni ingresso, quindi niente `invlpg`.
        unsafe { *e = v };
        true
    }

    fn run(&mut self, s: u32, cpu: &mut Cpu) -> Trap {
        let Some(Some(sp)) = self.spaces.get_mut(s as usize) else { return Trap::Killed };
        let r = &mut cpu.regs;
        (r[16], r[17], r[19]) = (idt::USER_CS as u64, r[17] & USER_FLAGS | 0x202, idt::USER_DS as u64);
        // SAFETY: core 0; interruzioni spente finché la IDT del kernel non è tornata; `cpu.fs` e `rip`
        // sono indirizzi utente (li controlla il cuscinetto); i registri letti sono quelli della trappola.
        let (v, error, cr2) = unsafe {
            let flags: u64;
            asm!("pushfq", "pop {}", "cli", out(reg) flags);
            asm!("wrmsr", in("ecx") 0xC000_0100u32, in("eax") cpu.fs as u32, in("edx") (cpu.fs >> 32) as u32, options(nostack));
            // GS è di Windows (`TEB`); il kernel non lo usa.
            asm!("wrmsr", in("ecx") 0xC000_0101u32, in("eax") cpu.gs as u32, in("edx") (cpu.gs >> 32) as u32, options(nostack));
            idt::set_rsp0(DATA + 4096);
            crate::spectre::enter(sp.id);
            crate::unimem::away();
            idt::load_table(TABLE);
            linux_enter(cpu.regs.as_ptr(), phys(entries(&sp.top) as u64), &mut cpu.fpu);
            let cr2: u64;
            asm!("mov {}, cr2", out(reg) cr2, options(nomem, nostack));
            idt::load_idt();
            crate::unimem::back();
            // Il frame della trappola: 15 registri, vettore, errore, poi rip, cs, rflags, rsp, ss.
            let f: [u64; 22] = addr_of!(SHARED).cast::<u64>().add(512 - 22).cast::<[u64; 22]>().read_volatile();
            cpu.regs[..15].copy_from_slice(&f[..15]);
            cpu.regs[15..].copy_from_slice(&f[17..]);
            let (v, error) = (f[15], f[16]);
            if v >= 32 || v == 2 || v == 18 {
                redeliver(idt::handler(v as usize));
            }
            if flags & 0x200 != 0 {
                asm!("sti", options(nomem, nostack));
            }
            (v, error, cr2)
        };
        let rip = cpu.regs[15];
        match v {
            6 if sp.byte(rip) == Some(0x0F) && sp.byte(rip + 1) == Some(0x05) => Trap::Syscall,
            14 => Trap::Page(cr2, if error & 16 != 0 { X } else if error & 2 != 0 { W } else { haiku_cushion::mem::R }),
            0 | 16 | 19 => Trap::Signal(8),
            1 | 3 => Trap::Signal(5),
            6 => Trap::Signal(4),
            12 | 17 => Trap::Signal(7),
            4..=31 => Trap::Signal(11),
            _ => Trap::Slice,
        }
    }
}

/// Programmi senza libc (`apps/linux/*.s`): gli stessi file danno lo stesso risultato su Linux. Uscita e stato attesi.
static PROVE: [(&[u8], &[u8], i32); 4] = [
    (include_bytes!("../../../apps/bin/linux-ciao-x86_64.elf"), b"ciao da Linux\nENOSYS ok\n", 0),
    // `fork`, memoria copiata alla scrittura, lettura del kernel fermata da SIGSEGV, `wait`.
    (include_bytes!("../../../apps/bin/linux-muro-x86_64.elf"), b"kernel irraggiungibile, memoria del padre intatta\n", 0),
    // Due processi coi loro valori nei registri vettoriali, attraverso chiamate e turni del timer.
    (include_bytes!("../../../apps/bin/linux-vettori-x86_64.elf"), b"registri vettoriali intatti\n", 0),
    // `apps/win/ciao.c`, un `.exe`: heap, thread, serrature, file.
    (include_bytes!("../../../apps/bin/win-ciao-x86_64.exe"), b"ciao da Windows\n", 3),
];

/// Esegue `args[0]` fra i file dati, dalla cartella `/x`, al massimo per 30 secondi: uscita, errori, stato.
fn giro(m: &mut Cpu3, files: &mut Tree, args: Vec<Vec<u8>>, env: Vec<Vec<u8>>, max: usize) -> Result<(Vec<u8>, Vec<u8>, i32), i64> {
    let cwd = files.dirs("/x")?;
    let mono = || crate::timer::now_us() * 1000;
    let mut w = World { files, mono: &mono, real: 1_700_000_001_000_000_000, random: &mut crate::rng::u64, cores: 1, ram_mb: 256, net: None };
    let exe = alloc::string::String::from_utf8_lossy(&args[0]).into_owned();
    let mut s = Session::start(m, &mut w, &exe, args, env, cwd, None)?;
    s.limit(max);
    // `step` falso: tutti aspettano, magari solo un orologio.
    let end = mono() + 30_000_000_000;
    while s.code.is_none() && mono() < end {
        s.step(m, &mut w, 100_000_000);
    }
    let r = (core::mem::take(&mut s.out), core::mem::take(&mut s.err), s.code.unwrap_or(999));
    s.close(m);
    Ok(r)
}

/// Li esegue e controlla uscita, stato e che la memoria torni tutta.
pub fn selftest() -> bool {
    let Some(m) = machine() else { return false };
    let (before, free) = (crate::mem::frames_out(), crate::mem::frames_free());
    let ok = PROVE.iter().all(|(elf, want, code)| {
        let mut files = Tree::default();
        if files.dirs("/tmp").is_err() || files.put("/prova", What::File, elf.to_vec(), true).is_err() {
            return false;
        }
        match giro(m, &mut files, alloc::vec![b"/prova".to_vec()], Vec::new(), free / 4 * 3) {
            Ok((out, _, c)) if out == *want && c == *code => true,
            r => {
                crate::console::puts(&alloc::format!("[linux] {r:?}\n"));
                false
            }
        }
    });
    let after = crate::mem::frames_out();
    if after != before {
        crate::console::puts("[linux] pagine non tornate: ");
        crate::console::put_dec(before.abs_diff(after) as u32);
        crate::console::puts("\n");
    }
    ok && after == before
}

/// Prova in QEMU con programmi Windows veri, che non stanno nel repo (`scripts/test-win.sh`): la cartella `WIN_PROVA`
/// ha `a.exe.gz`, `b.exe.gz`, `c.exe.gz`, un file `dati` e `righe`, un comando per riga.
#[cfg(feature = "win-test")]
pub fn prova_win() {
    macro_rules! file { ($n:literal) => { include_bytes!(concat!(env!("WIN_PROVA"), "/", $n)).as_slice() }; }
    let Some(m) = machine() else { return };
    let mut files = Tree::default();
    let _ = (files.dirs("/tmp"), files.put("/x/dati", What::File, file!("dati").to_vec(), false));
    for (n, b) in [("a", file!("a.exe.gz")), ("b", file!("b.exe.gz")), ("c", file!("c.exe.gz"))] {
        let _ = files.put(&alloc::format!("/x/{n}.exe"), What::File, web::inflate::gzip_decompress(b, 32 << 20).unwrap_or_default(), true);
    }
    let (before, free) = (crate::mem::frames_out(), crate::mem::frames_free());
    for l in core::str::from_utf8(file!("righe")).unwrap_or("").lines() {
        let t = crate::timer::now_us();
        let args = l.split(' ').enumerate().map(|(i, a)| if i == 0 { alloc::format!("/x/{a}").into_bytes() } else { a.replace('~', " ").into_bytes() }).collect();
        let r = giro(m, &mut files, args, alloc::vec![b"PATH=/bin".to_vec(), b"HOME=/tmp".to_vec()], free / 4 * 3);
        let ms = (crate::timer::now_us() - t) / 1000;
        let (o, e, c) = match &r { Ok((o, e, c)) => (alloc::string::String::from_utf8_lossy(o), alloc::string::String::from_utf8_lossy(e), *c), Err(e) => ("".into(), "non parte".into(), *e as i32) };
        crate::console::puts(&alloc::format!("### {l}\n{o}{e}--- stato {c}, {ms} ms\n"));
    }
    crate::console::puts(&alloc::format!("[win] fine, pagine perse {}\n", before.abs_diff(crate::mem::frames_out())));
}
