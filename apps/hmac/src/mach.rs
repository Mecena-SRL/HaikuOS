//! Quello che i programmi chiedono al nucleo del Mac: com'è fatta la macchina (`sysctl`), memoria, e poche cose di Mach.
use core::ptr::null_mut;
use core::sync::atomic::Ordering::SeqCst;
use crate::sys::fail;
use crate::thread::me;
use crate::*;
use alloc::string::String;
use alloc::vec::Vec;

pub const VERSION: &str = "26.0";
const DARWIN: &str = "25.0.0";

/// Chi prenota molto stack prima tocca le pagine in fila: qui ci sono già tutte. Non deve cambiare nessun registro.
#[unsafe(naked)]
pub unsafe extern "C" fn stack_ok() { core::arch::naked_asm!("ret") }
export!("___chkstk_darwin" => stack_ok);
export!("__chkstk_darwin" => stack_ok);

pub unsafe fn cores() -> i32 {
    let mut m = [0u64; 16];
    let n = raw!(204, 0, 128, m.as_mut_ptr());
    if n <= 0 { 1 } else { m.iter().map(|x| x.count_ones()).sum::<u32>().max(1) as i32 }
}
/// Memoria: tutta, e libera.
unsafe fn ram() -> (u64, u64) {
    let mut s = [0u64; 14];
    raw!(99, s.as_mut_ptr());
    let unit = (s[13] as u32).max(1) as u64;
    (s[4] * unit, s[5] * unit)
}
unsafe fn uname_of() -> [[u8; 65]; 6] {
    let mut u = [[0u8; 65]; 6];
    raw!(63, u.as_mut_ptr());
    u
}
unsafe fn host() -> String {
    text(uname_of()[1].as_ptr())
}
/// Il nome del processore, come lo dice lui.
fn brand() -> String {
    let b: Vec<u8> = (0x8000_0002..=0x8000_0004u32).flat_map(|l| { let r = core::arch::x86_64::__cpuid(l); [r.eax, r.ebx, r.ecx, r.edx] }).flat_map(u32::to_le_bytes).take_while(|&c| c != 0).collect();
    String::from_utf8_lossy(&b).into_owned()
}

/// Una risposta di `sysctl`: un numero a 32 o 64 bit, un testo, byte già pronti.
enum Say { I(i32), L(u64), T(String), B(Vec<u8>) }
unsafe fn ask(name: &str) -> Option<Say> {
    use Say::*;
    Some(match name {
        "hw.ncpu" | "hw.activecpu" | "hw.logicalcpu" | "hw.logicalcpu_max" | "hw.physicalcpu" | "hw.physicalcpu_max" | "hw.availcpu" | "machdep.cpu.core_count" | "machdep.cpu.thread_count" => I(cores()),
        "hw.packages" | "hw.nperflevels" | "hw.optional.x86_64" | "hw.cpu64bit_capable" | "hw.optional.floatingpoint" | "hw.optional.sse2" | "hw.optional.sse3" => I(1),
        "hw.optional.avx1_0" => I(is("avx")), "hw.optional.avx2_0" => I(is("avx2")), "hw.optional.sse4_1" => I(is("sse4.1")), "hw.optional.sse4_2" => I(is("sse4.2")), "hw.optional.supplementalsse3" => I(is("ssse3")),
        "sysctl.proc_translated" => I(0), "hw.optional.arm64" => I(arm::on() as i32),
        k if k.starts_with("hw.optional.") && arm::on() => I(SILICON.contains(&alloc::format!(" {} ", &k[12..])) as i32),
        "hw.byteorder" => I(1234), "hw.cputype" => I(cputype().0 as i32), "hw.cpusubtype" => I(cputype().1 as i32), "hw.cpufamily" => I(if arm::on() { 0x1B588BB3 } else { 0x37FC219F }), "kern.maxfilesperproc" | "kern.maxfiles" => I(10240), "kern.argmax" => I(1 << 20), "kern.maxproc" | "kern.maxprocperuid" => I(1000), "kern.ngroups" => I(16), "kern.osrevision" => I(199506), "kern.osreldate" => I(2600),
        "hw.memsize" | "hw.memsize_usable" => L(ram().0), "hw.pagesize" => L(page() as u64), "hw.cachelinesize" => L(64), "hw.l1dcachesize" | "hw.l1icachesize" => L(32 << 10), "hw.l2cachesize" => L(256 << 10), "hw.l3cachesize" => L(6 << 20), "hw.tbfrequency" => L(1_000_000_000), "hw.cpufrequency" | "hw.cpufrequency_max" => L(2_600_000_000),
        "hw.model" => T("HaikuOS".into()), "hw.machine" => T(machine().into()), "machdep.cpu.brand_string" => T(brand()), "machdep.cpu.vendor" => T("GenuineIntel".into()),
        "kern.ostype" => T("Darwin".into()), "kern.osrelease" => T(DARWIN.into()), "kern.osproductversion" => T(VERSION.into()), "kern.osversion" => T("25A354".into()), "kern.version" => T(version()), "kern.hostname" => T(host()), "kern.uuid" => return None,
        "kern.boottime" => { let t = (time::nanos(0) - time::nanos(1)) / 1000; B([(t / 1_000_000).to_le_bytes(), (t % 1_000_000).to_le_bytes()].concat()) }
        "vm.swapusage" => B(alloc::vec![0; 32]), "vm.loadavg" => B(alloc::vec![0; 24]),
        _ => return None,
    })
}
/// Il processore come lo chiama il Mac.
pub fn machine() -> &'static str { if arm::on() { "arm64" } else { "x86_64" } }
pub fn cputype() -> (u32, u32) { if arm::on() { (0x100_000C, 2) } else { (7, 8) } }
/// Le pagine: su Apple Silicon sono da 16 KB, e chi ci conta sopra le vuole allineate così.
pub fn page() -> usize { if arm::on() { 16384 } else { 4096 } }
/// Il programma è per Apple Silicon: i numeri che legge da sé.
pub unsafe fn silicon() { (vm_page_size, vm_kernel_page_size, vm_page_mask, vm_page_shift) = (16384, 16384, 16383, 14); }
fn version() -> String {
    alloc::format!("Darwin Kernel Version {DARWIN}: HaikuOS; root:hmac/RELEASE_{}", if arm::on() { "ARM64" } else { "X86_64" })
}
/// Quello che un Apple M1 sa fare, e il traduttore con lui.
const SILICON: &str = " neon neon_hpfp neon_fp16 AdvSIMD AdvSIMD_HPFPCvt armv8_crc32 armv8_1_atomics armv8_2_fhm armv8_2_sha512 armv8_2_sha3 armv8_3_compnum arm.AdvSIMD arm.AdvSIMD_HPFPCvt arm.FEAT_AES arm.FEAT_PMULL arm.FEAT_SHA1 arm.FEAT_SHA256 arm.FEAT_SHA512 arm.FEAT_SHA3 arm.FEAT_LSE arm.FEAT_LSE2 arm.FEAT_CRC32 arm.FEAT_DotProd arm.FEAT_FP16 arm.FEAT_FHM arm.FEAT_RDM arm.FEAT_JSCVT arm.FEAT_FCMA arm.FEAT_LRCPC arm.FEAT_LRCPC2 arm.FEAT_FlagM arm.FEAT_FlagM2 arm.FEAT_FRINTTS arm.FEAT_DPB arm.FEAT_DPB2 ";
fn is(f: &str) -> i32 {
    // SAFETY: solo `cpuid`.
    let (a, b) = (core::arch::x86_64::__cpuid(1).ecx, core::arch::x86_64::__cpuid_count(7, 0).ebx);
    (match f { "avx" => a >> 28, "sse4.1" => a >> 19, "sse4.2" => a >> 20, "ssse3" => a >> 9, _ => b >> 5 } & 1) as i32
}
/// La pagina che ogni processo del Mac trova sempre allo stesso indirizzo: che cosa sa fare la CPU, quanti nuclei, quanta memoria. Chi è
/// stato compilato con le librerie di Apple la legge da sé. Se il posto è preso (lo stack, raramente) si fa senza.
pub unsafe fn common_page() {
    #[allow(non_snake_case)]
    let AT: usize = if arm::on() { 0xF_FFFF_C000 } else { 0x7FFF_FFE0_0000 };
    if raw!(9, AT, 4096, 3, 0x10_0022, -1isize, 0) != AT as isize { return; }
    let (one, seven) = (core::arch::x86_64::__cpuid(1), core::arch::x86_64::__cpuid_count(7, 0));
    let bit = |r: u32, n: u32, to: u32| ((r >> n & 1) as u64) << to;
    let n = cores().clamp(1, 255) as u64;
    // MMX, SSE, SSE2, righe di cache da 64, thread, 64 bit; poi quello che c'è davvero.
    let can = 0x2A7 | n << 16 | bit(one.ecx, 0, 3) | bit(one.ecx, 9, 8) | bit(one.ecx, 19, 10) | bit(one.ecx, 20, 11) | bit(one.ecx, 25, 12) | bit(one.ecx, 28, 24) | bit(one.ecx, 30, 25) | bit(one.ecx, 29, 26) | bit(one.ecx, 12, 28)
        | bit(seven.ebx, 9, 27) | bit(seven.ebx, 5, 29) | bit(seven.ebx, 3, 30) | bit(seven.ebx, 8, 31) | bit(seven.ebx, 19, 34) | bit(seven.ebx, 18, 35);
    core::ptr::copy_nonoverlapping(b"commpage 64-bit".as_ptr(), AT as *mut u8, 15);
    *((AT + 0x10) as *mut u64) = can;
    *((AT + 0x1E) as *mut u16) = 14;
    *((AT + 0x20) as *mut u32) = can as u32;
    *((AT + 0x22) as *mut u8) = n as u8;
    if arm::on() { (*((AT + 0x10) as *mut u64), *((AT + 0x20) as *mut u32), *((AT + 0x24) as *mut u16), *((AT + 0x37) as *mut u8)) = (n << 16, (n << 16) as u32, 0x0E0E, 14); }
    *((AT + 0x26) as *mut u16) = 64;
    for i in 0x34..0x37 { *((AT + i) as *mut u8) = n as u8; }
    *((AT + 0x38) as *mut u64) = ram().0 as u64;
    raw!(10, AT, 4096, 1);
}
/// Le stesse chiamate per numero.
const NUMBERS: [(i32, i32, &str); 27] = [(1, 1, "kern.ostype"), (1, 2, "kern.osrelease"), (1, 3, "kern.osrevision"), (1, 4, "kern.version"), (1, 6, "kern.maxproc"), (1, 7, "kern.maxfiles"), (1, 8, "kern.argmax"), (1, 10, "kern.hostname"), (1, 18, "kern.ngroups"), (1, 21, "kern.boottime"), (1, 29, "kern.maxfilesperproc"),
    (1, 65, "kern.osversion"), (1, 134, "kern.osproductversion"), (2, 2, "vm.loadavg"), (2, 5, "vm.swapusage"), (6, 1, "hw.machine"), (6, 2, "hw.model"), (6, 3, "hw.ncpu"), (6, 4, "hw.byteorder"), (6, 7, "hw.pagesize"), (6, 15, "hw.cpufrequency"), (6, 16, "hw.cachelinesize"), (6, 17, "hw.l1icachesize"), (6, 21, "hw.l2cachesize"), (6, 24, "hw.memsize"), (6, 25, "hw.availcpu"), (6, 14, "hw.optional.floatingpoint")];

unsafe fn answer(s: Option<Say>, o: *mut u8, n: *mut usize) -> i32 {
    let Some(s) = s else { return fail(2) };
    if n.is_null() { return 0; }
    let b = match s {
        Say::I(v) => if !o.is_null() && *n == 8 { (v as i64).to_le_bytes().to_vec() } else { v.to_le_bytes().to_vec() },
        Say::L(v) => if !o.is_null() && *n == 4 { (v.min(i32::MAX as u64) as u32).to_le_bytes().to_vec() } else { v.to_le_bytes().to_vec() },
        Say::T(t) => (t + "\0").into_bytes(),
        Say::B(b) => b,
    };
    let room = core::mem::replace(&mut *n, b.len());
    if o.is_null() { return 0; }
    core::ptr::copy_nonoverlapping(b.as_ptr(), o, b.len().min(room));
    if room < b.len() { *n = room; return fail(12); }
    0
}

data! {
    vm_page_size: usize = 4096;
    vm_kernel_page_size: usize = 4096;
    vm_page_mask: usize = 4095;
    vm_page_shift: i32 = 12;
    mach_task_self_: u32 = 0x103;
    bootstrap_port: u32 = 0x707;
    NDR_record: u64 = 0x1_0000_0000;
}
#[repr(C)]
pub struct Names([[u8; 256]; 5]);

c! {
    fn sysctlbyname(k: *const u8, o: *mut u8, n: *mut usize, _new: usize, _m: usize) -> i32 { answer(ask(&text(k)), o, n) }
    fn sysctl(k: *const i32, c: u32, o: *mut u8, n: *mut usize, _new: usize, _m: usize) -> i32 {
        if c < 2 { return fail(22); }
        // Per numero, la pagina è a 32 bit.
        let s = NUMBERS.iter().find(|x| (x.0, x.1) == (*k, *k.add(1))).and_then(|x| ask(x.2));
        answer(match s { Some(Say::L(v)) if *k == 6 && *k.add(1) != 24 => Some(Say::I(v as i32)), s => s }, o, n)
    }
    fn sysctlnametomib(k: *const u8, o: *mut i32, n: *mut usize) -> i32 {
        let k = text(k);
        let Some(x) = NUMBERS.iter().find(|x| x.2 == k) else { return fail(2) };
        (*o, *o.add(1), *n) = (x.0, x.1, 2);
        0
    }
    fn sysconf(k: i32) -> i64 {
        match k {
            1 => 1 << 20, 2 => 1000, 3 => 100, 4 => 16, 5 => proc::getdtablesize() as i64, 6 | 7 => 1, 8 => 200112, 29 => page() as i64, 56 => 1024, 57 | 58 => cores() as i64, 70 | 71 => 4096, 72 | 73 => 255, 93 => 16384, 101 => 128, 120 => 32,
            200 => ram().0 as i64 / page() as i64, 9..=28 | 74..=92 => 200112, _ => fail(22) as i64,
        }
    }
    fn pathconf(_p: usize, k: i32) -> i64 { match k { 1 => 32767, 2 | 3 => 1024, 4 => 255, 5 => 1024, 6 => 512, 7 | 8 => 1, 18 => 64, 21 => 4096, _ => fail(22) as i64 } }
    fn fpathconf(_f: i32, k: i32) -> i64 { pathconf(0, k) }
    fn confstr(k: i32, b: *mut u8, n: usize) -> usize {
        // Cartelle dell'utente per i file provvisori (65537) e la dispensa (65538).
        let v: &[u8] = match k { 1 => b"/usr/bin:/bin:/usr/sbin:/sbin", 65536..=65538 => b"/tmp/", _ => { fail(22); return 0 } };
        if !b.is_null() { put(b, n, v); }
        v.len() + 1
    }
    fn uname(o: *mut Names) -> i32 {
        let v = ["Darwin".into(), host(), DARWIN.into(), version(), machine().into()];
        for (i, s) in v.iter().enumerate() { put((*o).0[i].as_mut_ptr(), 256, s.as_bytes()); }
        0
    }
    fn SCDynamicStoreCopyComputerName(_s: usize, e: *mut u32) -> usize { if !e.is_null() { *e = 0x0800_0100; } cf::new(&host()) }
    fn gethostname(b: *mut u8, n: usize) -> i32 { put(b, n, host().as_bytes()); 0 }
    fn getdomainname(b: *mut u8, n: i32) -> i32 { put(b, n as usize, b""); 0 }
    fn gethostuuid(b: *mut u8, _t: usize) -> i32 { core::ptr::write_bytes(b, 7, 16); 0 }
    fn getpagesize() -> i32 { page() as i32 }

    fn mach_host_self() -> u32 { 0x203 }
    fn mach_task_self() -> u32 { 0x103 }
    fn mach_thread_self() -> u32 { thread::me().tid as u32 }
    fn mach_port_deallocate(_t: u32, _p: u32) -> i32 { 0 }
    fn mach_error_string(_e: i32) -> *const u8 { c"(mach) error".as_ptr().cast() }
    fn host_page_size(_h: u32, o: *mut usize) -> i32 { *o = page(); 0 }
    fn host_get_clock_service(_h: u32, _c: i32, o: *mut u32) -> i32 { *o = 1; 0 }
    fn clock_get_time(_c: u32, o: *mut [i32; 2]) -> i32 { let n = time::nanos(1); *o = [(n / 1_000_000_000) as i32, (n % 1_000_000_000) as i32]; 0 }
    fn host_statistics64(_h: u32, k: i32, o: *mut u32, n: *mut u32) -> i32 {
        if k != 4 { return 5; }
        core::ptr::write_bytes(o, 0, *n as usize);
        *o = (ram().1 as usize / page()) as u32;
        0
    }
    fn host_info(_h: u32, k: i32, o: *mut u32, n: *mut u32) -> i32 {
        // 1: `HOST_BASIC_INFO`.
        if k != 1 || *n < 12 { return 5; }
        let (c, m) = (cores() as u32, ram().0);
        let v = [c, c, m.min(u32::MAX as u64) as u32, cputype().0, cputype().1, 0, c, c, c, c, m as u32, (m >> 32) as u32];
        core::ptr::copy_nonoverlapping(v.as_ptr(), o, 12);
        *n = 12;
        0
    }
    // Quanto lavora ogni processore: il layer non lo dice, e si risponde «tutti fermi».
    fn host_processor_info(_h: u32, k: i32, c: *mut u32, o: *mut *mut u8, n: *mut u32) -> i32 {
        if k != 2 { return 5; }
        let cpus = cores() as u32;
        (*c, *n, *o) = (cpus, cpus * 4, malloc::map(cpus as usize * 16));
        0
    }
    // I semafori sono quelli di Grand Central Dispatch, con un numero al posto del puntatore.
    fn mach_vm_read_overwrite(_t: u32, from: usize, n: usize, to: usize, got: *mut usize) -> i32 { core::ptr::copy(from as *const u8, to as *mut u8, n); *got = n; 0 }
    fn mach_vm_write(_t: u32, to: usize, from: usize, n: u32) -> i32 { core::ptr::copy(from as *const u8, to as *mut u8, n as usize); 0 }
    fn sethostname(_n: usize, _k: i32) -> i32 { fail(1) }
    fn semaphore_create(_t: u32, o: *mut u32, _p: i32, n: i32) -> i32 {
        SEMS_LOCK.take();
        let l = &mut *&raw mut SEMS;
        let s = thread::tally(n as u32);
        let i = l.iter().position(|s| s.is_null()).unwrap_or_else(|| { l.push(null_mut()); l.len() - 1 });
        l[i] = s;
        *o = SEM + i as u32;
        SEMS_LOCK.leave();
        0
    }
    fn semaphore_destroy(_t: u32, s: u32) -> i32 { let p = sem(s); if p.is_null() { return 15; } SEMS_LOCK.take(); SEMS[(s - SEM) as usize] = null_mut(); SEMS_LOCK.leave(); malloc::free(p.cast()); 0 }
    fn semaphore_signal(s: u32) -> i32 { let p = sem(s); if p.is_null() { return 15; } thread::up(p); 0 }
    fn semaphore_wait(s: u32) -> i32 { let p = sem(s); if p.is_null() { return 15; } thread::down(p, u64::MAX) as i32 }
    fn semaphore_timedwait(s: u32, t: [u32; 2]) -> i32 { let p = sem(s); if p.is_null() { return 15; } thread::down(p, thread::dispatch_time(0, t[0] as i64 * 1_000_000_000 + t[1] as i64)) as i32 }
    fn thread_info(_t: u32, _k: i32, o: *mut u32, n: *mut u32) -> i32 { core::ptr::write_bytes(o, 0, *n as usize); 0 }
    fn vm_allocate(_t: u32, a: *mut usize, n: usize, _f: i32) -> i32 { let p = file::mmap(0, n, 3, 0x1002, -1, 0); if p == usize::MAX { return 3; } *a = p; 0 }
    fn vm_deallocate(_t: u32, a: usize, n: usize) -> i32 { file::munmap(a, n.next_multiple_of(page())); 0 }
    fn vm_protect(_t: u32, a: usize, n: usize, _m: i32, p: i32) -> i32 { let e = me().errno; if file::mprotect(a, n.next_multiple_of(page()), p) < 0 { me().errno = e; 2 } else { 0 } }
    fn mach_vm_region(_t: u32, _a: usize, _n: usize, _f: i32, _i: usize, _c: usize, _o: usize) -> i32 { 1 }
    fn task_info(_t: u32, k: i32, o: *mut u64, n: *mut u32) -> i32 {
        // 20: `MACH_TASK_BASIC_INFO`, memoria virtuale, vera e massima.
        if k != 20 { return 4; }
        core::ptr::write_bytes(o as *mut u32, 0, *n as usize);
        let mut r = [0i64; 18];
        proc::getrusage(0, &mut r);
        (*o, *o.add(1), *o.add(2)) = (r[4] as u64, r[4] as u64, r[4] as u64);
        0
    }
    fn task_for_pid(_t: u32, _p: i32, _o: usize) -> i32 { 5 }
    fn task_threads(_t: u32, _o: usize, _n: usize) -> i32 { 5 }
    fn thread_policy_set(_t: u32, _k: i32, _p: usize, _n: u32) -> i32 { 0 }
    fn proc_pidpath(p: i32, b: *mut u8, n: u32) -> i32 { if p != proc::getpid() { return fail(3).max(0); } let e = &*&raw const dyld::EXE; put(b, n as usize, e); e.len() as i32 }
    fn proc_pidinfo(_p: i32, _k: i32, _a: u64, _b: usize, _n: i32) -> i32 { fail(1).max(0) }
    fn proc_listpids(_k: u32, _t: u32, _b: usize, _n: i32) -> i32 { 0 }
    fn proc_regionfilename(_p: i32, _a: u64, _b: usize, _n: u32) -> i32 { 0 }
    fn proc_name(_p: i32, _b: usize, _n: u32) -> i32 { 0 }

    // Avvisi e servizi di sistema del Mac: non ce ne sono, e si risponde nel modo più quieto.
    fn notify_is_valid_token(_t: i32) -> bool { false }
    fn notify_register_check(_n: usize, o: *mut i32) -> u32 { *o = -1; 1 }
    fn notify_check(_t: i32, o: *mut i32) -> u32 { *o = 0; 1 }
    fn notify_register_file_descriptor(_n: usize, fd: *mut i32, _f: i32, o: *mut i32) -> u32 { (*fd, *o) = (-1, -1); 1_000_000 }
    fn notify_cancel(_t: i32) -> u32 { 0 }
    fn notify_post(_n: usize) -> u32 { 0 }
    fn xpc_date_create_from_current() -> usize { 0 }
    fn os_log_type_enabled(_l: usize, _t: u8) -> bool { false }
    fn os_log_create(_s: usize, _c: usize) -> usize { notes::new(&desk::OS_os_log) }
    fn _os_log_impl(_d: usize, _l: usize) {} fn _os_log_debug_impl(_d: usize, _l: usize) {} fn _os_log_error_impl(_d: usize, _l: usize) {} fn _os_log_fault_impl(_d: usize, _l: usize) {}
    fn _os_activity_create(_d: usize, _t: usize, _a: usize, _f: u32) -> usize { 0 }
    fn _os_activity_current() {}
    fn _os_activity_none() {}
    fn os_activity_scope_enter(_a: usize, _s: usize) {}
    fn os_activity_scope_leave(_s: usize) {}
    fn os_retain(o: usize) -> usize { o }
    fn os_release(_o: usize) {}
    fn sandbox_init(_p: usize, _f: u64, e: *mut usize) -> i32 { if !e.is_null() { *e = 0; } 0 }
    // Una pagina o si scrive o si esegue, sempre: qui non c'è il cambio al volo.
    // Il testo di un programma tradotto invece è sempre da scrivere: a eseguirlo è la traduzione, che va rifatta quando cambia.
    fn pthread_jit_write_protect_supported_np() -> i32 { arm::on() as i32 }
    fn pthread_jit_write_protect_np(_on: i32) {}
    fn sys_icache_invalidate(a: usize, n: usize) { arm::changed(a, n); }
    fn __clear_cache(a: usize, b: usize) { arm::changed(a, b - a); }
    fn sys_cache_control(_k: i32, a: usize, n: usize) -> i32 { arm::changed(a, n); 0 }
    fn sys_dcache_flush(_a: usize, _n: usize) {}
    fn _availability_version_check(_n: u32, v: *const [u32; 2]) -> bool { (*v)[1] <= 26 << 16 }
    fn __isPlatformVersionAtLeast(_p: u32, a: u32, b: u32, _c: u32) -> i32 { ((a, b) <= (26, 0)) as i32 }
    fn __isOSVersionAtLeast(a: i32, b: i32, _c: i32) -> i32 { ((a, b) <= (26, 0)) as i32 }
}
// I conti in un colpo solo del Mac di una volta (`OSAtomic…`), con e senza barriera, e i suoi lucchetti.
c! {
    fn OSAtomicAdd32(n: i32, p: *const core::sync::atomic::AtomicI32) -> i32 { (*p).fetch_add(n, SeqCst).wrapping_add(n) }
    fn OSAtomicAdd64(n: i64, p: *const core::sync::atomic::AtomicI64) -> i64 { (*p).fetch_add(n, SeqCst).wrapping_add(n) }
    fn OSAtomicIncrement32(p: *const core::sync::atomic::AtomicI32) -> i32 { OSAtomicAdd32(1, p) }
    fn OSAtomicDecrement32(p: *const core::sync::atomic::AtomicI32) -> i32 { OSAtomicAdd32(-1, p) }
    fn OSAtomicIncrement64(p: *const core::sync::atomic::AtomicI64) -> i64 { OSAtomicAdd64(1, p) }
    fn OSAtomicDecrement64(p: *const core::sync::atomic::AtomicI64) -> i64 { OSAtomicAdd64(-1, p) }
    fn OSAtomicCompareAndSwap32(a: i32, b: i32, p: *const core::sync::atomic::AtomicI32) -> bool { (*p).compare_exchange(a, b, SeqCst, SeqCst).is_ok() }
    fn OSAtomicCompareAndSwap64(a: i64, b: i64, p: *const core::sync::atomic::AtomicI64) -> bool { (*p).compare_exchange(a, b, SeqCst, SeqCst).is_ok() }
    fn OSMemoryBarrier() { core::sync::atomic::fence(SeqCst) }
    fn OSSpinLockTry(p: *const core::sync::atomic::AtomicI32) -> bool { OSAtomicCompareAndSwap32(0, 1, p) }
    fn OSSpinLockLock(p: *const core::sync::atomic::AtomicI32) { while !OSSpinLockTry(p) { thread::sched_yield(); } }
    fn OSSpinLockUnlock(p: *const core::sync::atomic::AtomicI32) { (*p).store(0, SeqCst) }
}
also! {
    "OSAtomicAdd32Barrier" OSAtomicAdd32; "OSAtomicAdd64Barrier" OSAtomicAdd64; "OSAtomicIncrement32Barrier" OSAtomicIncrement32; "OSAtomicDecrement32Barrier" OSAtomicDecrement32;
    "OSAtomicIncrement64Barrier" OSAtomicIncrement64; "OSAtomicDecrement64Barrier" OSAtomicDecrement64; "OSAtomicCompareAndSwap32Barrier" OSAtomicCompareAndSwap32; "OSAtomicCompareAndSwap64Barrier" OSAtomicCompareAndSwap64;
    "OSAtomicCompareAndSwapInt" OSAtomicCompareAndSwap32; "OSAtomicCompareAndSwapIntBarrier" OSAtomicCompareAndSwap32; "OSAtomicCompareAndSwapLong" OSAtomicCompareAndSwap64; "OSAtomicCompareAndSwapLongBarrier" OSAtomicCompareAndSwap64;
    "OSAtomicCompareAndSwapPtr" OSAtomicCompareAndSwap64; "OSAtomicCompareAndSwapPtrBarrier" OSAtomicCompareAndSwap64;
}
also! { "host_statistics" host_statistics64; "mach_vm_allocate" vm_allocate; "mach_vm_deallocate" vm_deallocate; "mach_vm_protect" vm_protect; }

const SEM: u32 = 0x5000;
static mut SEMS: Vec<*mut core::sync::atomic::AtomicU32> = Vec::new();
static SEMS_LOCK: thread::Lock = thread::Lock::new();
unsafe fn sem(s: u32) -> *mut core::sync::atomic::AtomicU32 {
    SEMS_LOCK.take();
    let p = (&*&raw const SEMS).get(s.wrapping_sub(SEM) as usize).copied().unwrap_or(null_mut());
    SEMS_LOCK.leave();
    p
}
