//! I programmi a 32 bit (PE32, da Windows XP in poi). Fanno le stesse chiamate degli altri e le fa lo stesso codice (`win.rs`): qui
//! c'è solo quello che per loro è diverso, cioè come si passano gli argomenti, il `TEB`, lo stack e gli errori della CPU.
use super::*;

/// Tetto della loro memoria: 2 GB, meno l'ultimo pezzo, dove sta `SHARED`.
pub(crate) const TOP: u64 = 0x7FFD_0000;
/// `TEB`: ultimo errore.
pub(crate) const LAST: u64 = 0x34;
/// Selettore dei dati del thread: `fs`, il primo dei tre di `Cpu::tls`.
const FS: u16 = 0x63;

/// Come `fast`, con gli argomenti sullo stack.
fn fast(name: &str) -> &'static [u8] {
    match name {
        // mov eax, [esp+4] ; and eax, 63 ; mov dword fs:[LAST], 0 ; mov eax, fs:[eax*4 + 0xE10] ; ret 4
        "TlsGetValue" | "FlsGetValue" => b"\x8B\x44\x24\x04\x83\xE0\x3F\x64\xC7\x05\x34\0\0\0\0\0\0\0\x64\x8B\x04\x85\x10\x0E\0\0\xC2\x04\0",
        // mov eax, [esp+4] ; and eax, 63 ; mov ecx, [esp+8] ; mov fs:[eax*4 + 0xE10], ecx ; mov eax, 1 ; ret 8
        "TlsSetValue" | "FlsSetValue" => b"\x8B\x44\x24\x04\x83\xE0\x3F\x8B\x4C\x24\x08\x64\x89\x0C\x85\x10\x0E\0\0\xB8\x01\0\0\0\xC2\x08\0",
        // mov eax, fs:[LAST] ; ret
        "GetLastError" => b"\x64\xA1\x34\0\0\0\xC3",
        // mov eax, [esp+4] ; mov fs:[LAST], eax ; ret 4
        "SetLastError" => b"\x8B\x44\x24\x04\x64\xA3\x34\0\0\0\xC2\x04\0",
        // mov eax, fs:[0x24] ; ret
        "GetCurrentThreadId" => b"\x64\xA1\x24\0\0\0\xC3",
        // mov eax, fs:[0x20] ; ret
        "GetCurrentProcessId" => b"\x64\xA1\x20\0\0\0\xC3",
        // mov eax, HEAP ; ret
        "GetProcessHeap" => b"\xB8\0\0\0\x10\xC3",
        // mov ecx, [esp+4] ; mov edx, fs:[0x24] ; cmp [ecx+12], edx ; je mia ; xor eax, eax ; lock cmpxchg [ecx+12], edx ; jne fuori ;
        // mia: inc dword [ecx+8] ; ret 4 ; fuori:
        "EnterCriticalSection" => b"\x8B\x4C\x24\x04\x64\x8B\x15\x24\0\0\0\x39\x51\x0C\x74\x09\x31\xC0\xF0\x0F\xB1\x51\x0C\x75\x06\xFF\x41\x08\xC2\x04\0",
        // mov ecx, [esp+4] ; dec dword [ecx+8] ; jne fine ; mov dword [ecx+12], 0 ; fine: ret 4
        "LeaveCriticalSection" => b"\x8B\x4C\x24\x04\xFF\x49\x08\x75\x07\xC7\x41\x0C\0\0\0\0\xC2\x04\0",
        // mov ecx, [esp+4] ; xor eax, eax ; mov edx, 1 ; lock cmpxchg [ecx], edx ; jne fuori ; ret 4 ; fuori:
        "AcquireSRWLockExclusive" => b"\x8B\x4C\x24\x04\x31\xC0\xBA\x01\0\0\0\xF0\x0F\xB1\x11\x75\x03\xC2\x04\0",
        // Lo stesso, e poi: sete al ; movzx eax, al ; ret 4
        "TryAcquireSRWLockExclusive" => b"\x8B\x4C\x24\x04\x31\xC0\xBA\x01\0\0\0\xF0\x0F\xB1\x11\x0F\x94\xC0\x0F\xB6\xC0\xC2\x04\0",
        // mov eax, [esp+4] ; mov dword [eax], 0 ; ret 4
        "ReleaseSRWLockExclusive" => b"\x8B\x44\x24\x04\xC7\0\0\0\0\0\xC2\x04\0",
        // Già fatta: mov ecx, [esp+4] ; mov eax, [ecx] ; test al, 2 ; jz fuori ; and eax, -4 ; mov edx, [esp+16] ; test edx, edx ;
        // jz via ; mov [edx], eax ; via: mov edx, [esp+12] ; mov dword [edx], 0 ; mov eax, 1 ; ret 16 ; fuori:
        "InitOnceBeginInitialize" => b"\x8B\x4C\x24\x04\x8B\x01\xA8\x02\x74\x1F\x83\xE0\xFC\x8B\x54\x24\x10\x85\xD2\x74\x02\x89\x02\x8B\x54\x24\x0C\xC7\x02\0\0\0\0\xB8\x01\0\0\0\xC2\x10\0",
        // mov eax, [esp+4] ; mov dword [eax], 10000000 ; mov dword [eax+4], 0 ; mov eax, 1 ; ret 4
        "QueryPerformanceFrequency" => b"\x8B\x44\x24\x04\xC7\0\x80\x96\x98\0\xC7\x40\x04\0\0\0\0\xB8\x01\0\0\0\xC2\x04\0",
        _ => b"",
    }
}

/// Quante parole di 4 byte ha sullo stack chi chiama `name`: le toglie chi è chiamato.
fn words(name: &str) -> u16 {
    match name {
        "AreFileApisANSI" | "GetACP" | "GetCommandLineA" | "GetCommandLineW" | "GetConsoleCP" | "GetConsoleOutputCP" | "GetCurrentProcess"
        | "GetCurrentProcessId" | "GetCurrentThread" | "GetCurrentThreadId" | "GetEnvironmentStringsW" | "GetErrorMode" | "GetLastError" | "GetOEMCP"
        | "GetProcessHeap" | "GetTickCount" | "GetTickCount64" | "HaikuEnd" | "HaikuHold" | "HaikuPort" | "IsDebuggerPresent" | "RtlGetCurrentPeb"
        | "SwitchToThread" | "TlsAlloc" => 0,
        "AcquireSRWLockExclusive" | "AcquireSRWLockShared" | "AddDllDirectory" | "CloseHandle" | "DecodePointer" | "DeleteCriticalSection"
        | "DeleteFileW" | "EncodePointer" | "EnterCriticalSection" | "ExitProcess" | "ExitThread" | "FatalExit" | "FindClose" | "FlsAlloc" | "FlsFree"
        | "FlsGetValue" | "FlushFileBuffers" | "FreeEnvironmentStringsW" | "FreeLibrary" | "GetFileAttributesW" | "GetFileType" | "GetModuleHandleA"
        | "GetModuleHandleW" | "GetNativeSystemInfo" | "GetProcessId" | "GetStartupInfoW" | "GetStdHandle" | "GetSystemInfo"
        | "GetSystemTimeAsFileTime" | "GetSystemTimePreciseAsFileTime" | "GetThreadId" | "GetThreadPriority" | "GetTimeZoneInformation"
        | "GetVersionExW" | "GlobalMemoryStatusEx" | "HaikuApc" | "HaikuEvent" | "HaikuFault" | "HaikuFree" | "InitializeCriticalSection"
        | "InitializeSListHead" | "InitializeSRWLock" | "IsDBCSLeadByte" | "IsProcessorFeaturePresent" | "IsValidCodePage" | "LeaveCriticalSection"
        | "OutputDebugStringA" | "OutputDebugStringW" | "PathIsRelativeA" | "PathIsRelativeW" | "QueryPerformanceCounter"
        | "QueryPerformanceFrequency" | "ReleaseMutex" | "ReleaseSRWLockExclusive" | "ReleaseSRWLockShared" | "RemoveDirectoryW" | "ResetEvent"
        | "ResumeThread" | "RtlGetVersion" | "RtlNtStatusToDosError" | "SetConsoleCP" | "SetConsoleOutputCP" | "SetCurrentDirectoryW"
        | "SetDllDirectoryW" | "SetErrorMode" | "SetEvent" | "SetLastError" | "SetThreadStackGuarantee" | "Sleep" | "SuspendThread" | "TlsFree"
        | "TlsGetValue" | "TryAcquireSRWLockExclusive" | "TryAcquireSRWLockShared" | "TryEnterCriticalSection" | "UnmapViewOfFile"
        | "WakeByAddressAll" | "WakeByAddressSingle" | "WerSetFlags" | "lstrlenW" | "timeBeginPeriod" | "timeEndPeriod" => 1,
        "CreateDirectoryW" | "CreateToolhelp32Snapshot" | "FindFirstFileW" | "FindNextFileW" | "FlsSetValue" | "FlushViewOfFile" | "GetCPInfo"
        | "GetConsoleMode" | "GetConsoleScreenBufferInfo" | "GetCurrentDirectoryW" | "GetExitCodeProcess" | "GetExitCodeThread"
        | "GetFileInformationByHandle" | "GetHandleInformation" | "GetProcAddress" | "GetSystemDirectoryA" | "GetSystemDirectoryW" | "GetTempPathW"
        | "GetThreadContext" | "GetWindowsDirectoryW" | "HaikuAlloc" | "HaikuOpen" | "HaikuSleep" | "InitializeCriticalSectionAndSpinCount"
        | "IsDBCSLeadByteEx" | "MoveFileW" | "ProcessPrng" | "SetConsoleCtrlHandler" | "SetConsoleMode" | "SetConsoleTextAttribute"
        | "SetEnvironmentVariableW" | "SetFileAttributesW" | "SetProcessAffinityMask" | "SetProcessPriorityBoost" | "SetStdHandle"
        | "SetThreadContext" | "SetThreadDescription" | "SetThreadPriority" | "SystemFunction036" | "TerminateProcess" | "TlsSetValue"
        | "WaitForSingleObject" | "WerGetFlags" => 2,
        "CreateMutexW" | "GetComputerNameExW" | "GetEnvironmentVariableW" | "GetFileAttributesExW" | "GetLongPathNameW" | "GetModuleFileNameW"
        | "GetModuleHandleExW" | "GetProcessAffinityMask" | "GetUserProfileDirectoryW" | "HaikuEye" | "HaikuLoad" | "HaikuMessage" | "HaikuPoll"
        | "HaikuWaitOne" | "InitOnceComplete" | "InitializeCriticalSectionEx" | "MoveFileExW" | "OpenProcess" | "QueueUserAPC" | "ReleaseSemaphore"
        | "SetHandleInformation" | "VirtualFree" | "VirtualQuery" => 3,
        "BCryptGenRandom" | "CreateEventW" | "CreatePipe" | "CreateSemaphoreW" | "CreateWaitableTimerExW" | "GetFileInformationByHandleEx"
        | "GetFinalPathNameByHandleW" | "GetFullPathNameW" | "GetStringTypeW" | "HaikuBind" | "HaikuDie" | "HaikuDone" | "HaikuName" | "HaikuPipe"
        | "HaikuShow" | "HaikuSound" | "InitOnceBeginInitialize" | "PostQueuedCompletionStatus" | "SetFileInformationByHandle" | "SetFilePointer"
        | "SetFileTime" | "VirtualAlloc" | "VirtualProtect" | "WaitForMultipleObjects" | "WaitOnAddress" => 4,
        "CompareStringOrdinal" | "HaikuRead" | "HaikuWaitMany" | "HaikuWrite" | "MapViewOfFile" | "NtQueryInformationFile" | "NtQueryObject"
        | "NtQuerySection" | "ReadConsoleW" | "SetFilePointerEx" | "WriteConsoleW" => 5,
        "CompareStringW" | "CreateFileMappingW" | "CreateThread" | "FindFirstFileExW" | "GetQueuedCompletionStatusEx" | "HaikuWindow" | "LCMapStringW"
        | "MapViewOfFileEx" | "NtOpenFile" | "PeekNamedPipe" => 6,
        "CreateFileW" | "DuplicateHandle" | "HaikuSock" => 7,
        "GetVolumeInformationByHandleW" | "HaikuSpawn" => 8,
        "LCMapStringEx" | "NtReadFile" | "NtWriteFile" => 9,
        "NtCreateFile" => 11,
        // Chi non c'è ferma il programma.
        _ => 0,
    }
}

/// Il passaggio verso la funzione numero `n`.
pub(crate) fn stub(name: &str, n: usize) -> Vec<u8> {
    // Al ritorno di un thread: il suo esito (`eax`) come argomento, e un posto per l'indirizzo di ritorno.
    let mut b = if n == EXIT { vec![0x50, 0x50] } else { fast(name).to_vec() };
    b.push(0xB8);
    b.extend((n as u32).to_le_bytes());
    // int 0x80 ; ret 4 * parole
    b.extend([0xCD, 0x80, 0xC2]);
    b.extend((4 * words(name)).to_le_bytes());
    b
}

/// Gli argomenti di una chiamata, larghi come gli altri: col segno, così -1 resta -1. `b`: lo stack dopo il ritorno.
pub(crate) fn args(name: &str, b: &[u8]) -> [u64; 9] {
    let s = |i: usize| le(b, 4 * i, 4) as i32 as i64 as u64;
    let two = |i: usize| le(b, 4 * i, 8);
    match name {
        "SetFilePointerEx" => [s(0), two(1), s(3), s(4), 0, 0, 0, 0, 0],
        "HaikuWindow" => [s(0), s(1), two(2), two(4), 0, 0, 0, 0, 0],
        _ => core::array::from_fn(s),
    }
}

/// `TEB` e CPU di un thread nuovo, pronto a chiamare `entry(arg)`; `exit` è dove torna.
pub(crate) fn thread(mem: &mut Mem, teb: u64, (low, top, end): (u64, u64, u64), (pid, tid, peb): (i32, i32, u64), [entry, arg, exit]: [u64; 3]) -> Result<Cpu, i64> {
    // In fondo alla lista di chi gestisce le eccezioni c'è -1.
    for (o, v) in [(0, 0xFFFF_FFFF), (4, top), (8, low), (0x18, teb), (0x20, pid as u64), (0x24, tid as u64), (0x2C, teb + 2 * PAGE), (0x30, peb)] {
        mem.write(teb + o, &(v as u32).to_le_bytes())?;
    }
    mem.write(teb + END, &end.to_le_bytes())?;
    let sp = top - 0x48;
    mem.write(sp, &pack(&[(exit, 4), (arg, 4)]))?;
    let mut cpu = Cpu::new(entry, sp);
    cpu.regs[CS] = CODE32;
    (cpu.gs, cpu.seg, cpu.tls[0]) = (teb, [FS, 0], segment(teb as u32, 0xFFFFF, 2, 0xC));
    Ok(cpu)
}

/// Quello che `haiku_fault` trova sullo stack: 4 byte, i registri (`CONTEXT`) e l'errore (`EXCEPTION_RECORD`).
pub(crate) fn trap(r: &Regs, fpu: &[u8], rip: u64, (code, n, info): (u64, u64, [u64; 2])) -> Vec<u8> {
    let mut b = vec![0u8; 0x320];
    let mut put = |o: usize, v: u64| b[o..o + 4].copy_from_slice(&(v as u32).to_le_bytes());
    put(4, 0x1_003F);
    // Dopo i registri di controllo e quelli della vecchia FPU: gs, fs, es, ds, edi, esi, ebx, edx, ecx, eax, ebp, eip, cs, eflags, esp, ss.
    let regs = [0, FS as u64, 0x2B, 0x2B, r[RDI], r[RSI], r[13], r[RDX], r[RCX], r[RAX], r[8], rip, CODE32, r[RFLAGS], r[RSP], 0x2B];
    for (i, v) in regs.into_iter().enumerate() {
        put(4 + 0x8C + 4 * i, v);
    }
    for (i, v) in [code, 0, 0, rip, n, info[0], info[1]].into_iter().enumerate() {
        put(4 + 0x2CC + 4 * i, v);
    }
    b[4 + 0xCC..4 + 0x2CC].copy_from_slice(&fpu[..512]);
    b
}
