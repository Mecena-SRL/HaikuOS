//! Quello che chiede chi parla quasi direttamente col sistema (`ntdll`, processi, lavori, misure): i browser fatti con Chromium,
//! soprattutto. Il registro è quello di `reg.rs`, con i nomi e gli errori di `ntdll`.
use crate::k32::{err, GetModuleFileNameA, LocalAlloc};
use crate::reg;
use crate::stdlib::{free, malloc};
use crate::*;
use alloc::{format, vec};
use core::ptr::copy_nonoverlapping as copy;

#[link(name = "kernel32")]
extern "system" {
    #[allow(clashing_extern_declarations)]
    fn CreateEventW(s: usize, manual: i32, on: i32, n: *const u16) -> usize;
    fn CreateThread(s: usize, stack: usize, f: usize, a: usize, how: u32, id: *mut u32) -> usize;
    fn VirtualAlloc(p: usize, n: usize, how: u32, prot: u32) -> usize;
    fn VirtualFree(p: usize, n: usize, how: u32) -> i32;
    fn VirtualProtect(p: usize, n: usize, prot: u32, old: *mut u32) -> i32;
    fn VirtualQuery(p: usize, o: *mut u8, n: usize) -> usize;
    #[allow(clashing_extern_declarations)]
    fn GetModuleFileNameW(m: usize, o: *mut u16, n: u32) -> u32;
    #[allow(clashing_extern_declarations)]
    fn GetModuleHandleW(p: *const u16) -> usize;
    fn GetSystemInfo(o: *mut u32);
    fn GetProcessId(p: usize) -> u32;
    fn GetCurrentProcessId() -> u32;
    fn GetTimeZoneInformation(o: *mut u16) -> u32;
}

const NOME: &str = "S-1-5-21-1000-1000-1000-1000";
const NON_C_E: i32 = 0xC000_0034u32 as i32;
const POCO: i32 = 0xC000_0023u32 as i32;
const NO: i32 = 0xC000_0002u32 as i32;

/// `UNICODE_STRING`.
#[repr(C)]
pub struct Us { len: u16, max: u16, p: *mut u16 }
unsafe fn us(s: *const Us) -> String {
    if s.is_null() || (*s).p.is_null() { return String::new(); }
    String::from_utf16_lossy(core::slice::from_raw_parts((*s).p, (*s).len as usize / 2))
}
/// Radice e percorso di `OBJECT_ATTRIBUTES`, come li vuole `reg.rs`.
unsafe fn dove(o: *const usize) -> (usize, Vec<u16>) {
    let (h, n) = (*o.add(1), us(*o.add(2) as _));
    if h != 0 { return (h, wide(n.as_bytes())); }
    let cima = |k: &str, h| n.get(..k.len()).filter(|p| p.eq_ignore_ascii_case(k)).map(|_| (h, wide(n[k.len()..].as_bytes())));
    cima(&format!("\\Registry\\User\\{NOME}"), 0x8000_0001).or_else(|| cima("\\Registry\\Machine", 0x8000_0002)).or_else(|| cima("\\Registry\\User", 0x8000_0003)).unwrap_or((0, vec![0]))
}
fn stato(e: i32) -> i32 {
    match e { 0 => 0, 2 => NON_C_E, 6 => 0xC000_0008u32 as i32, 5 => 0xC000_0022u32 as i32, 234 => POCO, _ => 0xC000_000Du32 as i32 }
}
unsafe fn io(h: usize) -> bool { h == usize::MAX || GetProcessId(h) == GetCurrentProcessId() }
unsafe fn cpu() -> u32 { let mut b = [0u32; 12]; GetSystemInfo(b.as_mut_ptr()); b[8].max(1) }
unsafe fn zero(p: *mut u8, n: usize) -> i32 { core::ptr::write_bytes(p, 0, n); 1 }
unsafe fn testo(s: &str, o: *mut u16, n: u32) -> u32 {
    let v = wide(s.as_bytes());
    if (n as usize) < v.len() || o.is_null() { err(122); return v.len() as u32; }
    copy(v.as_ptr(), o, v.len());
    v.len() as u32 - 1
}

k! {
    // ---- ntdll ----
    fn RtlInitAnsiString(o: *mut Us, s: *mut u8) { let n = if s.is_null() { 0 } else { bytes(s).len() as u16 }; *o = Us { len: n, max: if s.is_null() { 0 } else { n + 1 }, p: s as _ }; }
    fn RtlAnsiStringToUnicodeString(o: *mut Us, s: *const Us, new: u8) -> i32 {
        let v: Vec<u16> = wide(core::slice::from_raw_parts((*s).p as *const u8, (*s).len as usize));
        let n = 2 * v.len();
        if new != 0 { *o = Us { len: 0, max: n as u16, p: malloc(n) as _ }; }
        if ((*o).max as usize) < n { return 0x8000_0005u32 as i32; }
        copy(v.as_ptr(), (*o).p, v.len());
        (*o).len = n as u16 - 2;
        0
    }
    fn LdrRegisterDllNotification(_f: u32, _to: usize, _x: usize, o: *mut usize) -> i32 { *o = 1; 0 }
    fn RtlInitUnicodeString(o: *mut Us, s: *mut u16) { let n = if s.is_null() { 0 } else { units(s).len() as u16 * 2 }; *o = Us { len: n, max: if s.is_null() { 0 } else { n + 2 }, p: s }; }
    fn RtlFreeUnicodeString(o: *mut Us) { if !(*o).p.is_null() { free((*o).p as _); } *o = Us { len: 0, max: 0, p: core::ptr::null_mut() }; }
    fn RtlFormatCurrentUserKeyPath(o: *mut Us) -> i32 {
        let v = wide(format!("\\Registry\\User\\{NOME}").as_bytes());
        let p = malloc(v.len() * 2) as *mut u16;
        copy(v.as_ptr(), p, v.len());
        *o = Us { len: v.len() as u16 * 2 - 2, max: v.len() as u16 * 2, p };
        0
    }
    fn RtlGetLastNtStatus() -> i32 { 0 }
    fn NtClose(h: usize) -> i32 { if h >> 24 == 0x52 { reg::RegCloseKey(h); } else { CloseHandle(h as _); } 0 }
    fn NtOpenKey(o: *mut usize, _a: u32, at: *const usize) -> i32 { let (h, n) = dove(at); stato(reg::RegOpenKeyExW(h, n.as_ptr() as _, 0, 0, o)) }
    fn NtOpenKeyEx(o: *mut usize, _a: u32, at: *const usize, _how: u32) -> i32 { let (h, n) = dove(at); stato(reg::RegOpenKeyExW(h, n.as_ptr() as _, 0, 0, o)) }
    fn NtCreateKey(o: *mut usize, _a: u32, at: *const usize, _i: u32, _class: usize, _how: u32, new: *mut u32) -> i32 { let (h, n) = dove(at); stato(reg::RegCreateKeyExW(h, n.as_ptr() as _, 0, 0, 0, 0, 0, o, new)) }
    fn NtDeleteKey(h: usize) -> i32 { stato(reg::RegDeleteTreeW(h, 0)) }
    fn NtSetValueKey(h: usize, n: *const Us, _i: u32, kind: u32, d: *const u8, size: u32) -> i32 { stato(reg::RegSetValueExW(h, wide(us(n).as_bytes()).as_ptr() as _, 0, kind, d, size)) }
    fn NtDeleteValueKey(h: usize, n: *const Us) -> i32 { stato(reg::RegDeleteValueW(h, wide(us(n).as_bytes()).as_ptr() as _)) }
    fn NtQueryValueKey(h: usize, n: *const Us, class: u32, o: *mut u32, size: u32, need: *mut u32) -> i32 {
        // Solo `KeyValuePartialInformation`: indice, tipo, quanti byte, i byte.
        if class != 2 { return NO; }
        let (n, mut kind, mut len) = (wide(us(n).as_bytes()), 0, 0);
        let e = reg::RegQueryValueExW(h, n.as_ptr() as _, 0, &mut kind, core::ptr::null_mut(), &mut len);
        if e != 0 { return stato(e); }
        *need = 12 + len;
        if size < 12 { return POCO; }
        (*o, *o.add(1), *o.add(2)) = (0, kind, len);
        if size < 12 + len { return 0x8000_0005u32 as i32; }
        stato(reg::RegQueryValueExW(h, n.as_ptr() as _, 0, &mut kind, o.add(3) as _, &mut len))
    }
    fn NtQueryInformationProcess(p: usize, class: u32, o: *mut usize, n: u32, need: *mut u32) -> i32 {
        if !need.is_null() { *need = n; }
        if class != 0 || !io(p) { return NO; }
        let peb: usize;
        core::arch::asm!("mov {}, gs:[0x60]", out(reg) peb);
        for (i, v) in [0, peb, (1 << cpu()) - 1, 8, GetCurrentProcessId() as usize, 0].into_iter().enumerate() { *o.add(i) = v; }
        0
    }
    fn NtQuerySystemInformation(_class: u32, _o: usize, _n: u32, _need: usize) -> i32 { NO }
    fn NtQueryVolumeInformationFile(_h: usize, _io: usize, _o: usize, _n: u32, _class: u32) -> i32 { NO }

    // ---- Processi: di un altro non si legge né si scrive niente ----
    fn VirtualAllocEx(h: usize, p: usize, n: usize, how: u32, prot: u32) -> usize { if io(h) { VirtualAlloc(p, n, how, prot) } else { err(5) as usize } }
    fn VirtualFreeEx(h: usize, p: usize, n: usize, how: u32) -> i32 { if io(h) { VirtualFree(p, n, how) } else { err(5) as i32 } }
    fn VirtualProtectEx(h: usize, p: usize, n: usize, prot: u32, old: *mut u32) -> i32 { if io(h) { VirtualProtect(p, n, prot, old) } else { err(5) as i32 } }
    fn VirtualQueryEx(h: usize, p: usize, o: *mut u8, n: usize) -> usize { if io(h) { VirtualQuery(p, o, n) } else { err(5) as usize } }
    fn ReadProcessMemory(h: usize, p: *const u8, o: *mut u8, n: usize, got: *mut usize) -> i32 {
        let mut b = [0u32; 12];
        if !io(h) || VirtualQuery(p as _, b.as_mut_ptr() as _, 48) == 0 || b[8] != 0x1000 || b[9] == 1 { return err(299) as i32; }
        copy(p, o, n);
        if !got.is_null() { *got = n; }
        1
    }
    fn WriteProcessMemory(h: usize, p: *mut u8, d: *const u8, n: usize, got: *mut usize) -> i32 {
        if !io(h) { return err(5) as i32; }
        copy(d, p, n);
        if !got.is_null() { *got = n; }
        1
    }
    fn CreateRemoteThread(h: usize, s: usize, stack: usize, f: usize, a: usize, how: u32, id: *mut u32) -> usize { if io(h) { CreateThread(s, stack, f, a, how, id) } else { err(5) as usize } }
    fn OpenThread(_a: u32, _i: i32, _id: u32) -> usize { err(5) as usize }
    fn Wow64GetThreadContext(_h: usize, _c: usize) -> i32 { err(5) as i32 }
    fn ProcessIdToSessionId(_id: u32, o: *mut u32) -> i32 { *o = 1; 1 }
    fn QueryFullProcessImageNameW(h: usize, _f: u32, o: *mut u16, n: *mut u32) -> i32 { if !io(h) { return err(5) as i32; } *n = GetModuleFileNameW(0, o, *n); (*n != 0) as i32 }
    fn GetProcessMitigationPolicy(_h: usize, _k: u32, o: *mut u8, n: usize) -> i32 { zero(o, n) }
    fn SetProcessMitigationPolicy(_k: u32, _p: usize, _n: usize) -> i32 { 1 }
    fn GetProcessInformation(_h: usize, _k: u32, o: *mut u8, n: u32) -> i32 { zero(o, n as usize) }
    fn SetProcessInformation(_h: usize, _k: u32, _p: usize, _n: u32) -> i32 { 1 }
    fn GetProcessHandleCount(_h: usize, o: *mut u32) -> i32 { *o = 64; 1 }
    fn GetProcessHeaps(n: u32, o: *mut usize) -> u32 { if n > 0 { *o = GetProcessHeap() as _; } 1 }
    fn HeapWalk(_h: usize, _e: usize) -> i32 { err(259) as i32 }
    // I lavori (gruppi di processi con dei limiti): i limiti veri li mette la sandbox.
    fn CreateJobObjectW(_s: usize, _n: usize) -> usize { CreateEventW(0, 1, 0, core::ptr::null()) }
    fn AssignProcessToJobObject(_j: usize, _p: usize) -> i32 { 1 }
    fn SetInformationJobObject(_j: usize, _k: u32, _p: usize, _n: u32) -> i32 { 1 }
    fn QueryInformationJobObject(_j: usize, _k: u32, o: *mut u8, n: u32, need: *mut u32) -> i32 { if !need.is_null() { *need = n; } zero(o, n as usize) }
    fn TerminateJobObject(_j: usize, _c: u32) -> i32 { 1 }
    fn WerRegisterRuntimeExceptionModule(_p: usize, _c: usize) -> i32 { 0 }

    // ---- Moduli ----
    fn K32GetModuleInformation(_p: usize, m: *const u8, o: *mut usize, _n: u32) -> i32 {
        let m = if m.is_null() { GetModuleHandleW(core::ptr::null()) as *const u8 } else { m };
        let pe = m.add(*(m.add(0x3C) as *const u32) as usize);
        (*o, *o.add(1), *o.add(2)) = (m as usize, *(pe.add(0x50) as *const u32) as usize, m as usize + *(pe.add(0x28) as *const u32) as usize);
        1
    }
    fn K32EnumProcessModulesEx(p: usize, o: *mut usize, n: u32, need: *mut u32, _f: u32) -> i32 { K32EnumProcessModules(p, o, n, need) }
    fn K32EnumProcesses(o: *mut u32, n: u32, need: *mut u32) -> i32 { *need = 4; if n >= 4 { *o = GetCurrentProcessId(); } 1 }
    fn K32GetModuleBaseNameW(_p: usize, m: usize, o: *mut u16, n: u32) -> u32 {
        let mut b = [0; 1024];
        let k = GetModuleFileNameW(m, b.as_mut_ptr(), 1024) as usize;
        let v = &b[..k];
        let v = v.rsplit(|&c| c == 92).next().unwrap_or(v);
        let k = v.len().min((n as usize).saturating_sub(1));
        copy(v.as_ptr(), o, k);
        *o.add(k) = 0;
        k as u32
    }
    fn K32GetProcessImageFileNameA(_p: usize, o: *mut u8, n: u32) -> u32 { GetModuleFileNameA(0, o, n) }
    fn K32GetProcessImageFileNameW(_p: usize, o: *mut u16, n: u32) -> u32 { GetModuleFileNameW(0, o, n) }
    fn K32EnumProcessModules(_p: usize, o: *mut usize, n: u32, need: *mut u32) -> i32 { *need = 8; if n >= 8 { *o = GetModuleHandleW(core::ptr::null()); } 1 }
    fn K32GetMappedFileNameW(_p: usize, _a: usize, _o: usize, _n: u32) -> u32 { err(487) }
    fn Module32FirstW(_h: usize, _e: usize) -> i32 { err(18) as i32 }
    fn Module32NextW(_h: usize, _e: usize) -> i32 { err(18) as i32 }

    // ---- Misure ----
    fn K32GetPerformanceInfo(o: *mut u32, n: u32) -> i32 { zero(o as _, n as usize); *o = n; *(o as *mut usize).add(10) = 4096; 1 }
    fn K32GetProcessMemoryInfo(_p: usize, o: *mut u32, n: u32) -> i32 { zero(o as _, n as usize); *o = n; (*(o as *mut usize).add(1), *(o as *mut usize).add(2)) = (64 << 20, 64 << 20); 1 }
    /// Pagina per pagina: tutte in memoria.
    fn K32QueryWorkingSetEx(_p: usize, o: *mut [usize; 2], n: u32) -> i32 { for i in 0..n as usize / 16 { (*o.add(i))[1] = 0x41; } 1 }
    fn PrefetchVirtualMemory(_p: usize, _n: usize, _v: usize, _f: u32) -> i32 { 1 }
    fn DiscardVirtualMemory(_p: usize, _n: usize) -> u32 { 0 }
    fn QueryThreadCycleTime(_h: usize, o: *mut u64) -> i32 { *o = core::arch::x86_64::_rdtsc(); 1 }
    fn QueryProcessCycleTime(_h: usize, o: *mut u64) -> i32 { *o = core::arch::x86_64::_rdtsc(); 1 }
    fn GetCurrentThreadStackLimits(low: *mut usize, high: *mut usize) {
        core::arch::asm!("mov {}, gs:[8]", "mov {}, gs:[16]", out(reg) *high, out(reg) *low);
    }
    fn GetCurrentProcessorNumber() -> u32 { 0 }
    fn GetActiveProcessorCount(_g: u16) -> u32 { cpu() }
    fn GetMaximumProcessorCount(_g: u16) -> u32 { cpu() }
    fn GetMaximumProcessorGroupCount() -> u16 { 1 }
    fn GetThreadGroupAffinity(_h: usize, o: *mut usize) -> i32 { (*o, *o.add(1)) = ((1 << cpu()) - 1, 0); 1 }
    fn GetLogicalProcessorInformation(o: *mut usize, n: *mut u32) -> i32 {
        let c = cpu() as usize;
        if (core::mem::replace(&mut *n, 32 * c as u32) as usize) < 32 * c { return err(122) as i32; }
        for i in 0..c { zero(o.add(4 * i) as _, 32); *o.add(4 * i) = 1 << i; *(o.add(4 * i + 2) as *mut u8) = 0; }
        1
    }
    fn GetLogicalProcessorInformationEx(_k: u32, _o: usize, n: *mut u32) -> i32 { *n = 0; err(50) as i32 }
    fn GetThreadPriorityBoost(_h: usize, o: *mut i32) -> i32 { *o = 0; 1 }
    fn SetThreadPriorityBoost(_h: usize, _v: i32) -> i32 { 1 }
    fn SetThreadInformation(_h: usize, _k: u32, _p: usize, _n: u32) -> i32 { 1 }
    fn IsThreadAFiber() -> i32 { 0 }
    fn PowerCreateRequest(_c: usize) -> usize { CreateEventW(0, 1, 0, core::ptr::null()) }
    fn PowerSetRequest(_h: usize, _k: u32) -> i32 { 1 }
    fn PowerClearRequest(_h: usize, _k: u32) -> i32 { 1 }
    fn GetFirmwareType(o: *mut u32) -> i32 { *o = 2; 1 }

    // ---- Tubi con un nome ----
    fn SetNamedPipeHandleState(_h: usize, _m: usize, _n: usize, _t: usize) -> i32 { 1 }
    fn GetNamedPipeInfo(_h: usize, f: *mut u32, a: *mut u32, b: *mut u32, m: *mut u32) -> i32 { for (p, v) in [(f, 0), (a, 65536), (b, 65536), (m, 1)] { if !p.is_null() { *p = v; } } 1 }
    fn GetNamedPipeClientProcessId(_h: usize, o: *mut u32) -> i32 { *o = GetCurrentProcessId(); 1 }
    fn GetNamedPipeServerProcessId(_h: usize, o: *mut u32) -> i32 { *o = GetCurrentProcessId(); 1 }

    // ---- Porte seriali e dischi ----
    fn ClearCommError(_h: usize, _e: usize, _s: usize) -> i32 { err(6) as i32 }
    fn EscapeCommFunction(_h: usize, _f: u32) -> i32 { err(6) as i32 }
    fn GetCommModemStatus(_h: usize, _o: usize) -> i32 { err(6) as i32 }
    fn PurgeComm(_h: usize, _f: u32) -> i32 { err(6) as i32 }
    fn FindFirstVolumeW(_o: usize, _n: u32) -> isize { err(18); -1 }
    fn FindNextVolumeW(_h: usize, _o: usize, _n: u32) -> i32 { err(18) as i32 }
    fn FindVolumeClose(_h: usize) -> i32 { 1 }
    fn GetVolumePathNameW(_p: usize, o: *mut u16, n: u32) -> i32 { (testo("C:\\", o, n) == 3) as i32 }
    fn GetVolumeNameForVolumeMountPointW(_p: usize, o: *mut u16, n: u32) -> i32 { (testo("\\\\?\\Volume{00000000-0000-0000-0000-000000000001}\\", o, n) == 49) as i32 }
    fn QueryDosDeviceW(_p: usize, o: *mut u16, n: u32) -> u32 { testo("\\Device\\HarddiskVolume1", o, n) + 2 }

    // ---- Lingue e pacchetti ----
    fn EnumSystemLocalesEx(f: extern "system" fn(*const u16, u32, isize) -> i32, _k: u32, a: isize, _r: usize) -> i32 {
        for l in ["it-IT", "en-US"] { if f(wide(l.as_bytes()).as_ptr(), 0x22, a) == 0 { break; } }
        1
    }
    fn ResolveLocaleName(p: *const u16, o: *mut u16, n: i32) -> i32 { let s = if p.is_null() { "it-IT".into() } else { String::from_utf16_lossy(units(p)) }; testo(&s, o, n as u32) as i32 + 1 }
    fn FoldStringW(_f: u32, s: *const u16, n: i32, o: *mut u16, m: i32) -> i32 {
        let n = if n < 0 { units(s).len() as i32 + 1 } else { n };
        if m >= n { copy(s, o, n as usize); } else if m != 0 { return err(122) as i32; }
        n
    }
    fn GetPackagePathByFullName(_n: usize, _l: usize, _o: usize) -> i32 { 1168 }
    fn GetPackagesByPackageFamily(_f: usize, n: *mut u32, _v: usize, len: *mut u32, _b: usize) -> u32 { (*n, *len) = (0, 0); 0 }
    fn GetConsoleDisplayMode(o: *mut u32) -> i32 { *o = 0; 1 }
    fn GetDynamicTimeZoneInformation(o: *mut u16) -> u32 {
        zero(o as _, 432);
        let r = GetTimeZoneInformation(o);
        // Il nome della zona è quello che ha già, in inglese.
        copy(wide(b"W. Europe Standard Time").as_ptr(), o.add(86), 24);
        r
    }

    // ---- Suonatori MIDI: nessuno ----
    fn midiInGetNumDevs() -> u32 { 0 }
    fn midiOutGetNumDevs() -> u32 { 0 }

    // ---- Segreti: stanno già nella sandbox dell'app, che nessun'altra legge ----
    fn CryptProtectData(i: *const usize, _d: usize, _e: usize, _r: usize, _p: usize, _f: u32, o: *mut usize) -> i32 {
        let n = *(i as *const u32) as usize;
        let p = LocalAlloc(0, n + 4);
        copy(b"HKOS".as_ptr(), p, 4);
        copy(*i.add(1) as *const u8, p.add(4), n);
        *(o as *mut u32) = n as u32 + 4;
        *o.add(1) = p as usize;
        1
    }
    fn CryptUnprotectData(i: *const usize, d: *mut usize, _e: usize, _r: usize, _p: usize, _f: u32, o: *mut usize) -> i32 {
        let (n, b) = (*(i as *const u32) as usize, *i.add(1) as *const u8);
        if !d.is_null() { *d = 0; }
        if n < 4 || core::slice::from_raw_parts(b, 4) != b"HKOS" { return err(13) as i32; }
        let p = LocalAlloc(0, n - 3);
        copy(b.add(4), p, n - 4);
        *(o as *mut u32) = n as u32 - 4;
        *o.add(1) = p as usize;
        1
    }
    fn CryptProtectMemory(_p: usize, _n: u32, _f: u32) -> i32 { 1 }
    fn CryptUnprotectMemory(_p: usize, _n: u32, _f: u32) -> i32 { 1 }
}
