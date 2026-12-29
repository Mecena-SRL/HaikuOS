//! Programmi Windows (PE) a 64 e a 32 bit (`win/x86.rs`), senza Wine e senza passare dalle chiamate di Linux:
//! il caricatore (`win/pe.rs`) mette al posto di ogni funzione importata da una DLL di sistema un passaggio di quattro istruzioni,
//! e la funzione è scritta qui, sopra gli stessi processi, memoria, file e terminale del cuscinetto.
//! Comportamento preso dalla documentazione pubblica di Windows: nessun codice di Wine o di Microsoft.
//!
//! La libreria C (`msvcrt`, `ucrtbase`) e quella delle finestre (`user32`, `gdi32`) sono DLL nostre, `apps/hcrt` e
//! `apps/huser`, e girano nel programma.
//!
//! Una funzione che manca ferma il programma e dice il suo nome.
pub(crate) mod image;
mod pe;
pub(crate) mod pipe;
mod x86;
pub use pe::known_dll;

use super::*;
use crate::sys::{le, pack};
use alloc::collections::BTreeSet;
use alloc::vec;
use core::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Indirizzi e stato di un processo Windows.
#[derive(Clone, Default)]
pub(crate) struct Win {
    /// Quanto è lungo un puntatore: 4 o 8.
    ptr: u64,
    /// Gli argomenti della chiamata in corso.
    args: [u64; 9],
    /// Nomi delle funzioni importate: il posto è il numero nel passaggio.
    names: Vec<String>,
    stubs: u64,
    base: u64,
    peb: u64,
    /// Il programma e le sue librerie.
    modules: Vec<pe::Module>,
    /// Quelle che anche gli altri processi tengono in memoria.
    images: image::Pool,
    /// Le librerie di sistema chieste per nome, con la loro maniglia.
    system: Vec<(String, u64)>,
    /// Funzioni collegate finora: c'è un tetto.
    links: usize,
    /// Modelli dei dati per thread, uno per modulo che ne ha: indirizzo dei byte, quanti, zeri dopo.
    tls: Vec<(u64, u64, u64)>,
    /// Dove si cercano le librerie: la cartella del programma, e quelle che ha aggiunto lui.
    dirs: Vec<u64>,
    cmd: u64,
    /// La stessa in UTF-8, fatta alla prima richiesta.
    cmd_a: u64,
    envs: u64,
    env: Vec<(String, String)>,
    exe: String,
    /// Heap: pezzi liberi, per indirizzo e per misura. Quelli in uso hanno la misura scritta davanti (`HEAD`).
    holes: BTreeMap<u64, u64>,
    sizes: BTreeSet<(u64, u64)>,
    /// Zone di `VirtualAlloc` e viste di file: inizio e lunghezza.
    areas: BTreeMap<u64, u64>,
    slots: u64,
    /// Dove il programma riceve gli errori della CPU (`haiku_fault` in `apps/hcrt`); 0: non è pronto.
    fault: u64,
    /// Thread nati fermi (`CREATE_SUSPENDED`), con ingresso e argomento: aspettano `ResumeThread`.
    frozen: BTreeMap<i32, (u64, u64)>,
    /// Com'è finito ogni thread, finché si ricorda (`ENDED`).
    ended: BTreeMap<i32, u32>,
    /// Chiamate in coda per un thread (`QueueUserAPC`): le fa lui, alla prima attesa che le lascia passare.
    apc: BTreeMap<i32, Vec<[u64; 2]>>,
}

/// Le funzioni che ci sono, in ordine (`build.rs`).
static NAMES: &[&str] = include!(concat!(env!("OUT_DIR"), "/win_names.rs"));
/// Funzione che il passaggio di uscita chiama quando un thread ritorna.
const EXIT: usize = 0;
/// Passaggio in cui aspetta un thread nato fermo.
const HOLD: usize = 1;
/// Byte davanti a ogni pezzo di heap: misura, e un segno che dipende dal posto.
const HEAD: u64 = 16;
const MARK: u64 = 0x6861_696B_7520_6865;
/// Pezzi liberi che si ricordano al massimo: stanno nella memoria del sistema, non del programma.
const HOLES: usize = 1 << 19;
const ENDED: usize = 1 << 12;
/// Un indirizzo del web da aprire.
const LINK: u64 = 2048;
/// Un PDF stampato, col suo nome: di più non lo apre nemmeno Anteprima.
const PRINT: u64 = 16 << 20;
/// Byte di un passaggio, e di tutti.
const STUB: u64 = 64;
const STUBS: u64 = 4096 * STUB;

/// Istruzioni che un passaggio esegue prima di fermarsi da noi. Le funzioni più chiamate finiscono qui (`ret`), senza
/// disturbare il sistema; le serrature ci arrivano solo se occupate.
fn fast(name: &str) -> &'static [u8] {
    match name {
        // and ecx, 63 ; mov rax, gs:[rcx*8 + 0x1480] ; mov dword gs:[LAST], 0 ; ret
        "TlsGetValue" | "FlsGetValue" => b"\x83\xE1\x3F\x65\x48\x8B\x04\xCD\x80\x14\0\0\x65\xC7\x04\x25\x68\0\0\0\0\0\0\0\xC3",
        // and ecx, 63 ; mov gs:[rcx*8 + 0x1480], rdx ; mov eax, 1 ; ret
        "TlsSetValue" | "FlsSetValue" => b"\x83\xE1\x3F\x65\x48\x89\x14\xCD\x80\x14\0\0\xB8\x01\0\0\0\xC3",
        // mov eax, gs:[LAST] ; ret
        "GetLastError" => b"\x65\x8B\x04\x25\x68\0\0\0\xC3",
        // mov gs:[LAST], ecx ; ret
        "SetLastError" => b"\x65\x89\x0C\x25\x68\0\0\0\xC3",
        // mov eax, gs:[0x48] ; ret
        "GetCurrentThreadId" => b"\x65\x8B\x04\x25\x48\0\0\0\xC3",
        // mov eax, gs:[0x40] ; ret
        "GetCurrentProcessId" => b"\x65\x8B\x04\x25\x40\0\0\0\xC3",
        // mov eax, HEAP ; ret
        "GetProcessHeap" => b"\xB8\0\0\0\x10\xC3",
        // mov eax, gs:[0x48] ; cmp [rcx+16], rax ; je mia ; mov rdx, rax ; xor eax, eax ; lock cmpxchg [rcx+16], rdx ;
        // jne fuori ; mia: inc dword [rcx+12] ; ret ; fuori:
        "EnterCriticalSection" => b"\x65\x8B\x04\x25\x48\0\0\0\x48\x39\x41\x10\x74\x0D\x48\x89\xC2\x31\xC0\xF0\x48\x0F\xB1\x51\x10\x75\x04\xFF\x41\x0C\xC3",
        // dec dword [rcx+12] ; jne fine ; mov qword [rcx+16], 0 ; fine: ret
        "LeaveCriticalSection" => b"\xFF\x49\x0C\x75\x08\x48\xC7\x41\x10\0\0\0\0\xC3",
        // xor eax, eax ; mov edx, 1 ; lock cmpxchg [rcx], rdx ; jne fuori ; ret ; fuori:
        "AcquireSRWLockExclusive" => b"\x31\xC0\xBA\x01\0\0\0\xF0\x48\x0F\xB1\x11\x75\x01\xC3",
        // xor eax, eax ; mov edx, 1 ; lock cmpxchg [rcx], rdx ; sete al ; movzx eax, al ; ret
        "TryAcquireSRWLockExclusive" => b"\x31\xC0\xBA\x01\0\0\0\xF0\x48\x0F\xB1\x11\x0F\x94\xC0\x0F\xB6\xC0\xC3",
        // Già fatta: mov rax, [rcx] ; test al, 2 ; jz fuori ; and rax, -4 ; test r9, r9 ; jz via ; mov [r9], rax ; via:
        // mov dword [r8], 0 ; mov eax, 1 ; ret ; fuori:
        "InitOnceBeginInitialize" => b"\x48\x8B\x01\xA8\x02\x74\x19\x48\x83\xE0\xFC\x4D\x85\xC9\x74\x03\x49\x89\x01\x41\xC7\0\0\0\0\0\xB8\x01\0\0\0\xC3",
        // rdtsc ; shl rdx, 32 ; or rax, rdx ; mov rdx, [TSC] ; test rdx, rdx ; jz fuori ; add rax, [TSC + 8] ; mul rdx ;
        // shrd rax, rdx, 44 ; mov [rcx], rax ; mov eax, 1 ; ret ; fuori:
        "QueryPerformanceCounter" => b"\x0F\x31\x48\xC1\xE2\x20\x48\x09\xD0\x48\x8B\x14\x25\0\x08\xFE\x7F\x48\x85\xD2\x74\x19\x48\x03\x04\x25\x08\x08\xFE\x7F\x48\xF7\xE2\x48\x0F\xAC\xD0\x2C\x48\x89\x01\xB8\x01\0\0\0\xC3",
        // mov qword [rcx], 10000000 ; mov eax, 1 ; ret
        "QueryPerformanceFrequency" => b"\x48\xC7\x01\x80\x96\x98\0\xB8\x01\0\0\0\xC3",
        // mov qword [rcx], 0 ; ret
        "ReleaseSRWLockExclusive" => b"\x48\xC7\x01\0\0\0\0\xC3",
        _ => b"",
    }
}
/// Maniglia sbagliata, e anche «questo processo»; `THIS` è «questo thread».
const BAD: u64 = u64::MAX;
const THIS: u64 = u64::MAX - 1;
/// `TEB`: ultimo errore.
const LAST: u64 = 0x68;
/// Oltre la fine del `TEB`: dove finisce la memoria del thread.
const END: u64 = 2 * PAGE - 8;
/// Pagina che Windows mostra a tutti i programmi: ore e versione. Alcuni (Go) la leggono da soli.
const SHARED: u64 = 0x7FFE_0000;
/// Lì dentro, dove Windows non mette niente: decimi di microsecondo per ciclo del TSC (per 2^44) e cicli da aggiungere.
const TSC: u64 = SHARED + 0x800;
/// Versione che si dichiara: Windows 10 22H2.
const BUILD: u64 = 19045;
/// Secondi fra il 1601 e il 1970, in decimi di microsecondo.
const EPOCH: u64 = 116_444_736_000_000_000;

/// Gli errori che `code` può dare, a parole.
const MESSAGES: [(u32, &str); 23] = [
    (2, "The system cannot find the file specified."),
    (3, "The system cannot find the path specified."),
    (4, "The system cannot open the file."),
    (5, "Access is denied."),
    (6, "The handle is invalid."),
    (8, "Not enough memory resources are available to process this command."),
    (18, "There are no more files."),
    (80, "The file exists."),
    (87, "The parameter is incorrect."),
    (109, "The pipe has been ended."),
    (112, "There is not enough space on the disk."),
    (145, "The directory is not empty."),
    (183, "Cannot create a file when that file already exists."),
    (10050, "A socket operation encountered a dead network."),
    (126, "The specified module could not be found."),
    (127, "The specified procedure could not be found."),
    (995, "The operation was cancelled."),
    (1225, "The remote computer refused the connection."),
    (10013, "Network access is not allowed."),
    (10054, "The connection was closed by the remote computer."),
    (10060, "The connection timed out."),
    (10061, "The remote computer refused the connection."),
    (11001, "The host was not found."),
];

fn filetime(ns: u64) -> u64 {
    ns / 100 + EPOCH
}

fn wide(s: &str) -> Vec<u8> {
    s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

fn utf16(b: &[u8]) -> String {
    char::decode_utf16(b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]]))).map(|c| c.unwrap_or('\u{FFFD}')).collect()
}

/// Errore di Windows per un errore del cuscinetto.
fn code(e: i64) -> u64 {
    match e {
        ENOENT => 2,
        ENOTDIR => 3,
        EMFILE => 4,
        EACCES | EPERM => 5,
        EBADF => 6,
        ENOMEM => 8,
        EEXIST => 80,
        EPIPE => 109,
        ENOSPC => 112,
        ENOTEMPTY => 145,
        _ => 87,
    }
}

/// La riga di comando come la rilegge un programma Windows.
fn command_line(args: &[Vec<u8>]) -> String {
    let mut out = String::new();
    for a in args {
        let a = String::from_utf8_lossy(a);
        if !out.is_empty() {
            out.push(' ');
        }
        if !a.is_empty() && !a.contains([' ', '\t', '"']) {
            out += &a;
            continue;
        }
        out.push('"');
        let mut back = 0;
        for c in a.chars() {
            if c == '"' {
                (0..=back).for_each(|_| out.push('\\'));
            }
            back = if c == '\\' { back + 1 } else { 0 };
            out.push(c);
        }
        (0..back).for_each(|_| out.push('\\'));
        out.push('"');
    }
    out
}

/// Il solo carattere di `i`, se è uno solo.
fn one(mut i: impl Iterator<Item = char>) -> Option<char> {
    i.next().filter(|_| i.next().is_none())
}

fn to_win(p: &str) -> String {
    format!("C:{}", p.replace('/', "\\"))
}

/// Percorso di Windows → percorso del cuscinetto, assoluto. Le maiuscole non contano.
fn to_unix(w: &World, cwd: u64, path: &str) -> String {
    let p = path.replace('\\', "/");
    let p = p.strip_prefix("//?/").unwrap_or(&p);
    let p = if p.as_bytes().get(1) == Some(&b':') { &p[2..] } else { p };
    let from = if p.starts_with('/') { String::new() } else { Session::full(w, cwd) };
    let mut v: Vec<&str> = Vec::new();
    for c in from.split('/').chain(p.split('/')) {
        match c {
            "" | "." => {}
            ".." => _ = v.pop(),
            c => v.push(c),
        }
    }
    let (mut at, mut out) = (Some(w.files.root()), String::new());
    for c in v {
        let hit = at.and_then(|d| match w.files.child(d, c) {
            Some(i) => Some((c.to_string(), i)),
            None => w.files.list(d).into_iter().find(|(n, _)| n.to_lowercase() == c.to_lowercase()),
        });
        out.push('/');
        out += hit.as_ref().map_or(c, |h| &h.0);
        at = hit.map(|h| h.1);
    }
    if out.is_empty() { "/".into() } else { out }
}

/// `*` e `?`, senza badare alle maiuscole. Tempo lineare per ogni `*`: il modello lo scrive il programma.
fn glob(p: &str, s: &str) -> bool {
    let (p, s): (Vec<char>, Vec<char>) = (p.to_lowercase().chars().collect(), s.to_lowercase().chars().collect());
    let (mut i, mut k, mut star) = (0, 0, None);
    while k < s.len() {
        if p.get(i) == Some(&'*') {
            star = Some((i, k));
            i += 1;
        } else if p.get(i).is_some_and(|&c| c == '?' || c == s[k]) {
            (i, k) = (i + 1, k + 1);
        } else if let Some((a, b)) = star {
            star = Some((a, b + 1));
            (i, k) = (a + 1, b + 1);
        } else {
            return false;
        }
    }
    p[i..].iter().all(|&c| c == '*')
}

/// Attributi, ora, grandezza, numero.
fn info(w: &World, id: u64) -> (u64, u64, u64) {
    let s = w.files.stat(id);
    let attr = if s.is_some_and(|s| s.what == What::Dir) { 0x10 } else { 0x20 } | !w.files.writable(id) as u64;
    (attr, filetime(s.map_or(0, |s| s.mtime)), s.map_or(0, |s| if s.what == What::Dir { 0 } else { s.size }))
}

fn prot(p: u64) -> Option<u8> {
    match p & 0xFF {
        1 => Some(0),
        2 => Some(R),
        4 | 8 => Some(R | W),
        0x10 | 0x20 => Some(R | X),
        // Chi si scrive il codice mentre gira: ogni pagina è comunque una cosa per volta (`Mem::fault`).
        0x40 | 0x80 => Some(R | W | X),
        _ => None,
    }
}

/// Lo stesso, al contrario.
fn shown(p: u8) -> u64 {
    match (p & W != 0, p & X != 0) { _ if p == 0 => 1, (true, true) => 0x40, (_, true) => 0x20, (true, _) => 4, _ => 2 }
}

impl Win {
    /// Le ore nella pagina condivisa, prima di ogni turno: parte bassa, alta, e ancora alta.
    pub(crate) fn tick(mem: &mut Mem, w: &World, tsc: Option<(u64, u64)>) {
        let now = (w.mono)();
        if let Some((off, hz)) = tsc.filter(|t| t.1 > 0) {
            mem.poke(TSC, &pack(&[(((10_000_000u128 << 44) / hz as u128) as u64, 8), (off, 8)]));
        }
        for (at, v) in [(0x08, now / 100), (0x14, filetime(w.real + now))] {
            mem.poke(SHARED + at, &pack(&[(v, 8), (v >> 32, 4)]));
        }
    }

    fn stub(&mut self, mem: &mut Mem, name: &str) -> Result<u64, i64> {
        if let Some(i) = self.names.iter().position(|x| x == name) {
            return Ok(self.stubs + i as u64 * STUB);
        }
        let n = self.names.len();
        let at = self.stubs + n as u64 * STUB;
        if n as u64 >= STUBS / STUB {
            return Err(ENOEXEC);
        }
        let b = if self.ptr == 4 {
            x86::stub(name, n)
        } else {
            // mov r10, rcx | rax (al ritorno di un thread) ; mov eax, n ; syscall ; ret
            let mut b = fast(name).to_vec();
            b.extend([0x49, 0x89, if n == EXIT { 0xC2 } else { 0xCA }, 0xB8]);
            b.extend((n as u32).to_le_bytes());
            b.extend([0x0F, 0x05, 0xC3]);
            b
        };
        mem.write(at, &b)?;
        self.names.push(name.into());
        Ok(at)
    }

    fn hole(&mut self, a: u64, n: u64) {
        self.holes.insert(a, n);
        self.sizes.insert((n, a));
    }

    fn unhole(&mut self, a: u64) -> u64 {
        let n = self.holes.remove(&a).unwrap_or(0);
        self.sizes.remove(&(n, a));
        n
    }

    /// Quanto posto ha il pezzo che comincia ad `a`, se è davvero un pezzo di heap in uso, e quanto ne aveva chiesto il programma
    /// (c'è chi ci conta: `HeapSize` dice quello).
    fn size(mem: &mut Mem, a: u64) -> Option<(u64, u64)> {
        let h = a.checked_sub(HEAD)?;
        (mem.u64(h + 8).ok()? == h ^ MARK).then(|| mem.u64(h).ok()).flatten().map(|v| (v & 0xFFFF_FFFF, v >> 32))
    }

    fn alloc(&mut self, mem: &mut Mem, want: u64, zero: bool) -> Option<u64> {
        let n = (want.checked_add(HEAD + 15).filter(|&n| n < 1 << 32)? & !15).max(2 * HEAD);
        let (size, a) = match self.sizes.range((n, 0)..).next() {
            Some(&(_, a)) => (self.unhole(a), a),
            None => {
                let size = mem::up(n.max(1 << 20))?;
                let a = mem.free(size, mem.top).ok()?;
                mem.map(a, size, R | W).ok()?;
                (size, a)
            }
        };
        if size > n {
            self.hole(a + n, size - n);
        }
        // Le pagine mai toccate nascono già a zero: si scrive solo dove qualcuno c'è stato.
        if zero {
            for p in (a & !(PAGE - 1)..a + n).step_by(PAGE as usize) {
                if mem.entry(p).is_some() {
                    let from = p.max(a);
                    mem.write(from, &vec![0; ((p + PAGE).min(a + n) - from) as usize]).ok()?;
                }
            }
        }
        mem.write(a, &pack(&[(n - HEAD, 4), (want, 4), (a ^ MARK, 8)])).ok()?;
        Some(a + HEAD)
    }

    fn release(&mut self, mem: &mut Mem, a: u64) -> bool {
        let Some((n, _)) = Self::size(mem, a) else { return a == 0 };
        let (mut a, mut n) = (a - HEAD, n.saturating_add(HEAD));
        if mem.write(a + 8, &[0; 8]).is_err() || self.holes.len() >= HOLES {
            return true;
        }
        if self.holes.contains_key(&a.wrapping_add(n)) {
            n = n.saturating_add(self.unhole(a + n));
        }
        if let Some((&b, &m)) = self.holes.range(..a).next_back().filter(|(&b, &m)| b.checked_add(m) == Some(a)) {
            self.unhole(b);
            (a, n) = (b, n.saturating_add(m));
        }
        self.hole(a, n);
        true
    }

    fn tls_len(&self) -> u64 {
        mem::up(self.tls.iter().map(|t| (t.1 + t.2 + 63) & !63).sum::<u64>().max(1)).unwrap_or(PAGE)
    }

    /// I dati per thread del modulo numero `i`, in `to`, per il thread di `teb`.
    fn tls_fill(&self, mem: &mut Mem, teb: u64, i: usize, to: u64) -> Result<(), i64> {
        let (at, n, _) = self.tls[i];
        for o in (0..n).step_by(CHUNK as usize) {
            let bytes = mem.get(at + o, (n - o).min(CHUNK))?;
            mem.write(to + o, &bytes)?;
        }
        mem.write(teb + 2 * PAGE + self.ptr * i as u64, &to.to_le_bytes()[..self.ptr as usize])
    }

    /// Stack, `TEB` e dati per thread; dà la CPU pronta a chiamare `entry(arg)`.
    fn thread(&mut self, mem: &mut Mem, pid: i32, tid: i32, entry: u64, arg: u64, stack: u64) -> Result<Cpu, i64> {
        let stack = mem::up(stack.clamp(1 << 20, 64 << 20)).ok_or(ENOMEM)?;
        let len = stack + 3 * PAGE + self.tls_len();
        let low = mem.free(len + PAGE, mem.top)? + PAGE;
        mem.map(low, len, R | W)?;
        let (top, teb, mut data) = (low + stack, low + stack, low + stack + 3 * PAGE);
        for i in 0..self.tls.len() {
            self.tls_fill(mem, teb, i, data)?;
            data += (self.tls[i].1 + self.tls[i].2 + 63) & !63;
        }
        if self.ptr == 4 {
            return x86::thread(mem, teb, (low, top, low + len), (pid, tid, self.peb), [entry, arg, self.stubs]);
        }
        for (o, v) in [(8, top), (0x10, low), (0x30, teb), (0x40, pid as u64), (0x48, tid as u64), (0x58, teb + 2 * PAGE), (0x60, self.peb), (END, low + len)] {
            mem.write(teb + o, &v.to_le_bytes())?;
        }
        // All'ingresso di una funzione rsp + 8 è multiplo di 16.
        let sp = top - 0x48;
        mem.write(sp, &self.stubs.to_le_bytes())?;
        let mut cpu = Cpu::new(entry, sp);
        cpu.gs = teb;
        cpu.regs[RCX] = arg;
        Ok(cpu)
    }
}

/// Un nome senza la parte che dice per chi vale: qui i programmi sono tutti della stessa persona.
fn bare(n: &str) -> &str {
    n.strip_prefix("Global\\").or(n.strip_prefix("Local\\")).unwrap_or(n)
}

impl Session {
    /// Quello che ha questo nome, se qualcuno lo tiene ancora.
    fn named(&self, n: &str) -> Option<Obj> {
        match self.known.get(bare(n))? {
            Named::Event(c, auto) => Some(Obj::Event(c.upgrade()?, *auto)),
            Named::Area(z, n) => Some(Obj::Area(z.upgrade()?, *n)),
        }
    }
    /// Nella cartella `dir` sono cambiati i nomi (3) o il contenuto (0x1C) dei file.
    pub(crate) fn stirred(&mut self, w: &World, dir: u64, what: u32) {
        self.eyes.retain(|e| {
            let Some(c) = e.3.upgrade() else { return false };
            let mut d = dir;
            while e.1 && d != e.0 && d != w.files.root() {
                d = w.files.parent(d);
            }
            if d == e.0 && e.2 & what != 0 {
                c.set(1);
            }
            true
        });
    }
    fn label(&mut self, n: &str, o: &Obj) {
        self.known.retain(|_, x| match x {
            Named::Event(c, _) => c.strong_count() > 0,
            Named::Area(z, _) => z.strong_count() > 0,
        });
        let x = match o {
            Obj::Event(c, auto) => Named::Event(Rc::downgrade(c), *auto),
            Obj::Area(z, n) => Named::Area(Rc::downgrade(z), *n),
            _ => return,
        };
        self.known.insert(bare(n).into(), x);
    }

    /// Un errore della CPU in un programma Windows: lo riceve la sua libreria C (`haiku_fault`), coi registri di adesso
    /// e l'eccezione sullo stack. Vero se il programma finisce qui; `None` se non è pronto a riceverlo.
    pub(crate) fn win_fault(&mut self, t: usize, sig: u64, at: u64, need: u8) -> Option<bool> {
        let (pid, r) = (self.tasks[t].pid, self.tasks[t].cpu.regs);
        let win = self.procs.get(&pid)?.win.as_ref()?;
        let (to, small) = (win.fault, win.ptr == 4);
        let (code, n, info) = match sig {
            _ if to == 0 => return None,
            11 if self.m(t).ok()?.get(r[RIP], 2).is_ok_and(|b| b == [0xCD, 0x29]) => {
                self.say(pid, &format!("si è chiuso da solo per un errore suo (codice {})", r[RCX] as u32));
                self.end(pid, 3 << 8);
                return Some(true);
            }
            11 if need == 0 => (0xC000_0005u64, 2, [0, u64::MAX]),
            11 => (0xC000_0005, 2, [if need & X != 0 { 8 } else { (need & W != 0) as u64 }, at]),
            8 => (0xC000_0094, 0, [0; 2]),
            5 => (0x8000_0003 + (r[RFLAGS] >> 8 & 1), 0, [0; 2]),
            7 => (0x8000_0002, 0, [0; 2]),
            _ => (0xC000_001D, 0, [0; 2]),
        };
        // `int3` lascia il programma all'istruzione dopo; Windows dice quella.
        let rip = r[RIP] - (code == 0x8000_0003) as u64;
        let fpu = self.tasks[t].cpu.fpu.0;
        let mut b = if small { x86::trap(&r, &fpu, rip, (code, n, info)) } else { vec![0u8; 0x5B0] };
        let mut put = |o: usize, v: u64| b[o..o + 8].copy_from_slice(&v.to_le_bytes());
        if !small {
        // Nell'ordine di Windows; i numeri sono rbx, rbp e r12..r15 (`Regs`).
        for (i, k) in [RAX, RCX, RDX, 13, RSP, 8, RSI, RDI, R8, R9, R10, crate::R11, 3, 2, 1, 0].into_iter().enumerate() {
            put(0x20 + 0x78 + 8 * i, r[k]);
        }
        put(0x20 + 0xF8, rip);
        put(0x20 + 0x38, 0x2B_0033 | 0x2B << 32);
        put(0x20 + 0x40, 0x2B << 16 | r[RFLAGS] << 32);
        for (o, v) in [(0, code), (16, rip), (24, n), (32, info[0]), (40, info[1])] {
            put(0x4F0 + o, v);
        }
        for (i, v) in [rip, 0x33, r[RFLAGS], r[RSP], 0x2B].into_iter().enumerate() {
            put(0x588 + 8 * i, v);
        }
        b[0x20 + 0x100..0x20 + 0x300].copy_from_slice(&fpu[..512]);
        let mx: [u8; 4] = fpu[24..28].try_into().unwrap_or_default();
        b[0x20 + 0x30..0x20 + 0x38].copy_from_slice(&[&[0x0F, 0, 0x10, 0][..], &mx].concat());
        }
        let sp = r[RSP].wrapping_sub(b.len() as u64) & !15;
        if self.m(t).ok()?.write(sp, &b).is_err() {
            self.say(pid, "ha finito lo stack");
            self.end(pid, 3 << 8);
            return Some(true);
        }
        let c = &mut self.tasks[t].cpu.regs;
        (c[RIP], c[RSP], c[RFLAGS]) = (to, sp, 0x202);
        Some(false)
    }

    /// La funzione Windows chiamata dal thread `t`: argomenti in r10, rdx, r8, r9 e poi sullo stack; a 32 bit tutti lì.
    pub(crate) fn win_call(&mut self, w: &mut World, t: usize) -> Out {
        let pid = self.tasks[t].pid;
        let mut win = self.procs.get_mut(&pid).and_then(|p| p.win.take()).ok_or(Halt::Gone)?;
        let out = self.win_fn(w, t, &mut win);
        // Un risultato di 8 byte, a 32 bit, sta in due registri.
        if let (4, Ok(v)) = (win.ptr, &out) {
            self.tasks[t].cpu.regs[RDX] = v >> 32;
        }
        // Un puntatore sbagliato: su Windows il programma finirebbe qui, non riceverebbe un errore.
        if let Err(Halt::E(e)) = &out {
            if *e != mem::LATER {
                let n = win.names.get(self.tasks[t].cpu.regs[RAX] as usize).map_or("", |n| n);
                self.say(pid, &format!("indirizzo sbagliato dato a «{n}»"));
                self.end(pid, 5 << 8);
                return Err(Halt::Gone);
            }
        }
        if let Ok(h @ 1..=0xFFFF_FFFE) = out {
            self.inherit(t, win.names.get(self.tasks[t].cpu.regs[RAX] as usize).map_or("", |n| n), win.ptr, win.args, h);
        }
        if let Some(p) = self.procs.get_mut(&pid) {
            p.win = Some(win);
        }
        out
    }

    /// Dopo una chiamata riuscita: quali maniglie il programma può passare a quelli che avvia (`bInheritHandle`).
    fn inherit(&mut self, t: usize, name: &str, p: u64, a: [u64; 9], h: u64) {
        let at = |s: &mut Self, at: u64| if at == 0 { 0 } else { s.m(t).and_then(|m| m.u32(at)).unwrap_or(0) as u64 };
        let (sa, who) = match name {
            "CreateFileW" => (a[3], [h, 0]),
            "CreateEventW" | "CreateMutexW" | "CreateSemaphoreW" => (a[0], [h, 0]),
            "CreateFileMappingW" => (a[1], [h, 0]),
            "CreatePipe" => (a[2], [at(self, a[0]), at(self, a[1])]),
            "OpenProcess" => (0, [h, 0]),
            "SetHandleInformation" if a[1] & 1 != 0 => (0, [a[0], 0]),
            _ => return,
        };
        let yes = match name {
            "OpenProcess" => a[1] as u32 != 0,
            "SetHandleInformation" => a[2] & 1 != 0,
            _ => sa != 0 && at(self, sa + 2 * p) != 0,
        };
        for h in who {
            if let Some(Some(f)) = self.p(t).ok().and_then(|p| p.fds.get_mut((h / 4).wrapping_sub(1) as usize)) {
                f.cloexec = !yes;
            }
        }
    }

    /// Apre o crea un file (`how` come in `CreateFileW`): la maniglia, o l'errore di Windows. `dirs`: vanno bene le cartelle.
    /// Il file o la cartella, e dove metterne uno nuovo. Se manca già la cartella che lo contiene Windows lo dice con un altro
    /// errore (3, non 2): chi crea un percorso intero va a ritroso finché lo vede.
    fn sought(w: &World, cwd: u64, path: &str, follow: bool) -> Result<u64, i64> {
        Self::walk(w, cwd, path, follow, 0).or_else(|e| if e == ENOENT { Self::spot(w, cwd, path).and(Err(e)) } else { Err(e) })
    }
    fn spot(w: &World, cwd: u64, path: &str) -> Result<(u64, String), i64> {
        Self::place(w, cwd, path).map_err(|e| if e == ENOENT { ENOTDIR } else { e })
    }

    fn open_win(&mut self, w: &mut World, t: usize, cwd: u64, raw: &str, access: u32, how: u32, dirs: bool) -> Result<u64, u64> {
        let write = access & 0x5000_0006 != 0;
        let flags = if write { 2 } else { 0 } | if access & 0xC000_0007 == 4 { 0x400 } else { 0 };
        let obj = match raw.to_ascii_uppercase().as_str() {
            "NUL" | "\\\\.\\NUL" => Obj::Null,
            "CONOUT$" | "CONIN$" => Obj::Tty(false),
            _ => {
                let path = to_unix(w, cwd, raw);
                // `nome:altro` è un secondo contenuto dello stesso file: non ne abbiamo, come una chiavetta.
                if path.contains(':') {
                    return Err(123);
                }
                let id = match Self::sought(w, cwd, &path, true) {
                    Ok(_) if how == 1 => return Err(80),
                    Err(ENOENT) if matches!(how, 1 | 2 | 4) => {
                        let (d, n) = Self::place(w, cwd, &path).map_err(code)?;
                        let i = w.files.create(d, &n, What::File).map_err(code)?;
                        self.changed(w, i);
                        self.stirred(w, d, 3);
                        i
                    }
                    r => r.map_err(code)?,
                };
                match w.files.stat(id).map(|s| s.what) {
                    Some(What::Dir) if dirs => Obj::Dir(id),
                    Some(What::Dir) => return Err(5),
                    _ => {
                        if (write || how == 2 || how == 5) && !w.files.writable(id) {
                            return Err(5);
                        }
                        if how == 2 || how == 5 {
                            w.files.resize(id, 0).map_err(code)?;
                            self.changed(w, id);
                        }
                        Obj::File(id)
                    }
                }
            }
        };
        self.add(t, obj, flags).map(|fd| (fd + 1) * 4).map_err(|_| code(EMFILE))
    }

    fn win_fn(&mut self, w: &mut World, t: usize, win: &mut Win) -> Out {
        let (pid, tid) = (self.tasks[t].pid, self.tasks[t].tid);
        let r = self.tasks[t].cpu.regs;
        let teb = self.tasks[t].cpu.gs;
        let name = win.names.get(r[RAX] as usize).ok_or(Halt::Gone)?.clone();
        // Quanto è lungo un puntatore del programma, e dove sta il suo ultimo errore.
        let p = win.ptr;
        let last = teb + if p == 4 { x86::LAST } else { LAST };
        let a = if p == 4 {
            x86::args(&name, &self.m(t)?.get(r[RSP] + 4, 36).unwrap_or_else(|_| vec![0; 36]))
        } else {
            let mut a = [r[R10], r[RDX], r[R8], r[R9], 0, 0, 0, 0, 0];
            for (i, a) in a.iter_mut().enumerate().skip(4) {
                *a = self.m(t)?.u64(r[RSP].wrapping_add(8 + 8 * i as u64)).unwrap_or(0);
            }
            a
        };
        win.args = a;
        let fd = |h: u64| (h / 4).wrapping_sub(1) & 0xFFFF_FFFF;
        let handle = |fd: u64| (fd + 1) * 4;

        // Uno schermo che non accetta più niente non è un errore del programma.
        let quiet = |h| if let Halt::E(e) = h { if e == mem::LATER { Err(h) } else { Ok(0) } } else { Err(h) };
        macro_rules! put {
            ($at:expr, $b:expr) => {
                if $at != 0 {
                    self.m(t)?.write($at, $b)?
                }
            };
        }
        macro_rules! put32 {
            ($at:expr, $v:expr) => {
                put!($at, &($v as u32).to_le_bytes())
            };
        }
        macro_rules! put64 {
            ($at:expr, $v:expr) => {
                put!($at, &($v as u64).to_le_bytes())
            };
        }
        // Un numero lungo quanto un puntatore.
        macro_rules! putp {
            ($at:expr, $v:expr) => {
                put!($at, &($v as u64).to_le_bytes()[..p as usize])
            };
        }
        macro_rules! fail {
            ($e:expr, $v:expr) => {{
                put32!(last, $e);
                return Ok($v);
            }};
        }
        /// Un risultato del cuscinetto: l'errore diventa `GetLastError` e il valore di fallimento.
        macro_rules! or {
            ($x:expr, $v:expr) => {
                match $x {
                    Ok(x) => x,
                    Err(e) => fail!(code(e), $v),
                }
            };
        }
        // Stringa UTF-16 finita da zero.
        macro_rules! wstr {
            ($at:expr) => {{
                let (mut b, mut at) = (Vec::new(), $at);
                while at != 0 && b.len() < 65536 {
                    let c = self.m(t)?.get(at, 2)?;
                    if c == [0, 0] {
                        break;
                    }
                    b.extend(c);
                    at += 2;
                }
                utf16(&b)
            }};
        }
        // Una cosa che può avere un nome: se c'è già si dà quella, e `GetLastError` lo dice.
        macro_rules! made {
            ($o:expr, $name:expr) => {{
                let n = wstr!($name);
                let (code, o) = match self.named(&n) {
                    Some(o) => (183, o),
                    None => (0, $o),
                };
                // Una zona con un nome vuoto («Local\\») vale come senza.
                if code == 0 && !bare(&n).is_empty() {
                    self.label(&n, &o);
                }
                let h = handle(or!(self.add(t, o, 2).map_err(|_| EMFILE), 0));
                fail!(code, h)
            }};
        }
        // Byte del programma con un tetto: finiscono nella memoria del sistema.
        macro_rules! bytes {
            ($at:expr, $n:expr) => {{
                if $n > CHUNK {
                    fail!(8, 0);
                }
                self.m(t)?.get($at, $n)?
            }};
        }
        // Testo in un buffer di `cap` caratteri: quanti ne ha scritti, o quanti ne servono.
        macro_rules! wput {
            ($at:expr, $cap:expr, $s:expr) => {{
                let b = wide(&$s);
                let n = b.len() as u64 / 2;
                if $at == 0 || ($cap & 0xFFFF_FFFF) < n {
                    n
                } else {
                    put!($at, &b);
                    n - 1
                }
            }};
        }
        macro_rules! unix {
            ($at:expr) => {{
                let s = wstr!($at);
                let cwd = self.p(t)?.cwd;
                to_unix(w, cwd, &s)
            }};
        }
        macro_rules! obj {
            ($h:expr) => {
                self.open_of(t, fd($h)).ok().map(|o| o.borrow().obj.clone())
            };
        }
        macro_rules! wait {
            ($ms:expr) => {{
                let ms = $ms as u32;
                self.nap(w, t, (ms != u32::MAX).then_some(ms as u64 * 1_000_000))
            }};
        }

        Ok(match name.as_str() {
            "ExitThread" | "HaikuEnd" => {
                // Stack, `TEB` e dati del thread tornano liberi (gli ultimi li libera la fine del processo).
                let low = self.m(t)?.ptr(teb + 2 * p)?;
                let end = self.m(t)?.u64(teb + END)?;
                let _ = self.m(t)?.unmap(low, end.saturating_sub(low));
                if a[0] as u32 != 0 {
                    win.ended.insert(tid, a[0] as u32);
                }
                win.apc.remove(&tid);
                if win.ended.len() > ENDED {
                    win.ended.pop_first();
                }
                return self.leave(t, a[0]);
            }
            "TerminateProcess" if a[0] < THIS => {
                let Some(Obj::Event(c, false)) = obj!(a[0]) else { fail!(6, 0) };
                let who = self.procs.values().find(|p| Rc::ptr_eq(&p.done, &c)).map(|p| p.pid);
                if let Some(q) = who.filter(|_| c.get() == 0) {
                    c.set(1 << 32 | a[1] & 0xFFFF_FFFF);
                    self.post(q, 9);
                }
                1
            }
            "ExitProcess" | "TerminateProcess" | "FatalExit" => {
                let c = if name == "TerminateProcess" { a[1] } else { a[0] };
                self.p(t)?.done.set(1 << 32 | c & 0xFFFF_FFFF);
                self.end(pid, (c as i32 & 0xFF) << 8);
                return Err(Halt::Gone);
            }
            // ---- Finestre (`apps/huser`) ----
            "HaikuWindow" => {
                let id = self.screen.id_of(pid, a[0] as u32);
                let two = |v: u64| (v as i32, (v >> 32) as i32);
                if a[1] == 0 {
                    // Aperta: l'evento che sveglia il suo thread, a chi appartiene, com'è.
                    let wake = match obj!(a[2]) { Some(Obj::Event(c, _)) => Some(c), _ => None };
                    if self.screen.full() || id != 0 {
                        return Ok(0);
                    }
                    let f = (a[3] >> 32) as u32;
                    self.screen.last += 1;
                    let id = self.screen.last;
                    // Può essere di un altro suo processo.
                    let owner = match self.screen.id_of(pid, a[3] as u32) { 0 => self.screen.windows.iter().find(|x| x.own == a[3] as u32).map_or(0, |x| x.id), o => o };
                    self.screen.windows.push(screen::Window { id, own: a[0] as u32, pid, tid, owner, sizable: f & 1 != 0, popup: f & 2 != 0, cursor: 32512, wake, ..Default::default() });
                    return Ok(1);
                }
                if a[1] == 9 {
                    return Ok(self.screen.size.0 as u64 | (self.screen.size.1 as u64) << 16);
                }
                // Gli appunti: 6 un testo del programma, 7 quello che c'è (quanto è lungo, e le sue lettere fino a `b`).
                // Windows va a capo con due caratteri.
                if a[1] == 6 {
                    self.screen.clip = utf16(&self.m(t)?.get(a[2], a[3].min(1 << 20) * 2)?).replace("\r\n", "\n");
                    self.screen.copied = true;
                    return Ok(1);
                }
                if a[1] == 7 {
                    let v: Vec<u8> = self.screen.clip.replace("\r\n", "\n").replace('\n', "\r\n").encode_utf16().flat_map(u16::to_le_bytes).collect();
                    let n = v.len().min(a[3].min(1 << 20) as usize * 2);
                    if n > 0 {
                        self.m(t)?.write(a[2], &v[..n])?;
                    }
                    return Ok(v.len() as u64 / 2);
                }
                // I file che la persona ha scelto, o lasciato su una finestra (18), uno per riga.
                if matches!(a[1], 12 | 18) {
                    let v = wide(&if a[1] == 12 { &self.screen.picked } else { &self.screen.dropped }.iter().map(|p| to_win(p)).collect::<Vec<_>>().join("\n"));
                    let n = v.len().min(a[3].min(1 << 20) as usize * 2);
                    self.m(t)?.write(a[2], &v[..n])?;
                    return Ok(v.len() as u64 / 2);
                }
                if a[1] == 13 {
                    let s = utf16(&self.m(t)?.get(a[2], a[3].min(LINK) * 2)?);
                    let web = a[3] < LINK && ["http://", "https://"].iter().any(|p| s.get(..p.len()).is_some_and(|x| x.eq_ignore_ascii_case(p)));
                    // Un documento: lo apre la scrivania, se è della persona. I programmi li avvia chi chiede.
                    let s = if web {
                        Some(s).filter(|s| !s.contains(|c: char| c.is_control() || c.is_whitespace()))
                    } else {
                        let p = to_unix(w, self.p(t)?.cwd, &s);
                        let suo = Self::walk(w, 0, &p, true, 0).ok().and_then(|i| w.files.stat(i)).is_some_and(|f| f.what == What::File);
                        let e = p.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
                        (suo && a[3] < LINK && !["exe", "com", "bat", "cmd"].contains(&&e[..])).then_some(p)
                    };
                    let Some(s) = s else { return Ok(0) };
                    self.screen.link = Some(s);
                    return Ok(1);
                }
                // Quello che ha stampato: il nome, un a capo, il PDF.
                if a[1] == 19 {
                    let mut v = if a[3] > PRINT || self.screen.print.is_some() { Vec::new() } else { self.m(t)?.get(a[2], a[3])? };
                    let Some(at) = v.iter().position(|&c| c == 10) else { return Ok(0) };
                    let pdf = v.split_off(at + 1);
                    self.screen.print = Some((String::from_utf8_lossy(&v[..at]).into_owned(), pdf));
                    return Ok(1);
                }
                // Un titolo, le voci di un menu, o che file vuole.
                let title = if matches!(a[1], 2 | 8 | 10 | 11 | 15) { utf16(&self.m(t)?.get(a[2], a[3].min(if a[1] == 2 { 1024 } else { 1 << 17 }) * 2)?) } else { String::new() };
                let room = self.screen.room(id);
                let Some(x) = self.screen.get(id).filter(|x| x.pid == pid) else { return Ok(0) };
                match a[1] {
                    1 => self.screen.windows.retain(|x| x.id != id),
                    2 => x.title = screen::Screen::title(&title),
                    3 => {
                        let (p, s) = (two(a[2]), two(a[3]));
                        (x.x, x.y) = p;
                        if (x.w, x.h) != s && !x.resize(s.0, s.1, room) {
                            self.say(pid, "le sue finestre sono troppo grandi");
                            self.end(pid, 1 << 8);
                            return Err(Halt::Gone);
                        }
                    }
                    4 => self.screen.front = id,
                    5 => x.cursor = a[2] as u16,
                    8 => (x.menu, x.shown) = (screen::Item::all(&title), x.shown.wrapping_add(1)),
                    10 => {
                        let (at, v) = title.split_once('\n').unwrap_or_default();
                        let (x, y) = at.split_once(' ').unwrap_or_default();
                        self.screen.ask = Some((id, x.parse().unwrap_or(0), y.parse().unwrap_or(0), screen::Item::all(v)));
                    }
                    11 => {
                        let mut p = screen::Pick::new(&title);
                        let cwd = self.p(t)?.cwd;
                        // Il nome può avere davanti la cartella.
                        let (dir, name) = p.name.rsplit_once(['\\', '/']).unwrap_or((&p.dir, &p.name));
                        (p.dir, p.name) = (if dir.is_empty() { String::new() } else { to_unix(w, cwd, dir) }, name.into());
                        // Chi non si vede chiede dalla finestra di cui è, e la risposta torna a lui.
                        let host = self.screen.get(id).filter(|x| x.w == 0 && x.owner != 0).map_or(id, |x| x.owner);
                        (self.screen.pick, self.screen.asker) = (Some((host, p)), id);
                    }
                    14 => self.screen.zoom = Some((id, a[2] != 0)),
                    15 => (x.head, x.shown) = (screen::Head::new(&title), x.shown.wrapping_add(1)),
                    16 => x.full = a[2] != 0,
                    17 => x.drops = a[2] != 0,
                    _ => {}
                }
                1
            }
            // Il suono: `a[1]` fotogrammi stereo da mettere in fila, e quanti ne mancano da sentire (`mix.rs` di `apps/huser`).
            "HaikuSound" => {
                let rate = a[2] as u32;
                let s = self.screen.sound.get_or_insert_default();
                if a[3] != 0 || s.rate != rate {
                    *s = screen::Sound { rate, fresh: true, ..Default::default() };
                }
                // Mai più di un secondo in fila.
                let n = a[1].min((rate as u64).saturating_sub(s.left()));
                let b = if (4000..=192_000).contains(&rate) { bytes!(a[0], n * 8) } else { Vec::new() };
                let Some(s) = &mut self.screen.sound else { return Ok(0) };
                s.q.extend(b.chunks_exact(4).map(|c| i32::from_le_bytes([c[0], c[1], c[2], c[3]])));
                s.left()
            }
            "HaikuShow" => {
                let b = self.m(t)?.get(a[3], 16)?;
                let [l, u, r, d] = [0, 4, 8, 12].map(|o| le(&b, o, 4) as i32);
                let Some(i) = self.screen.windows.iter().position(|x| x.own == a[0] as u32 && x.pid == pid) else { return Ok(0) };
                let x = &mut self.screen.windows[i];
                let (w, h) = (x.w, x.h);
                let mut px = core::mem::take(&mut x.px);
                x.shown = x.shown.wrapping_add(1);
                let (l, r) = (l.clamp(0, w), r.clamp(0, w));
                let mut row = vec![0; (r - l).max(0) as usize * 4];
                let mut ok = Ok(());
                for y in u.max(0)..d.min(h) {
                    let from = a[1].wrapping_add(4 * (y as u64 * (a[2] & 0xFFFF_FFFF) + l as u64));
                    ok = self.m(t).and_then(|m| m.read(from, &mut row));
                    if ok.is_err() || row.is_empty() {
                        break;
                    }
                    let to = &mut px[(y * w + l) as usize..(y * w + r) as usize];
                    to.iter_mut().zip(row.chunks_exact(4)).for_each(|(p, c)| *p = u32::from_le_bytes([c[0], c[1], c[2], 0xFF]));
                }
                self.screen.windows[i].px = px;
                ok?;
                1
            }
            "HaikuEvent" => match self.screen.take(tid) {
                Some(e) => {
                    put!(a[0], &e.map(i32::to_le_bytes).concat());
                    1
                }
                None => 0,
            },
            // La libreria C è pronta a ricevere gli errori della CPU.
            "HaikuFault" => {
                win.fault = a[0];
                0
            }
            "HaikuDie" => {
                let what = match a[0] as u32 {
                    0xC000_0005 => format!("ha usato un indirizzo sbagliato ({:#x})", a[3] & u64::MAX >> (64 - 8 * p)),
                    0xC000_00FD => "ha finito lo stack".into(),
                    0xC000_0094 => "ha diviso per zero".into(),
                    0xE06D_7363 | 0x2047_4343 => "si è chiuso per un errore che non aspettava (eccezione C++)".into(),
                    c => format!("si è chiuso per un errore (eccezione {c:#x})"),
                };
                self.say(pid, &format!("{what}, istruzione {:#x}", a[1] & u64::MAX >> (64 - 8 * p)));
                self.end(pid, 3 << 8);
                return Err(Halt::Gone);
            }
            "RtlNtStatusToDosError" => match a[0] as u32 {
                0 => 0,
                0xC000_0011 => 38,
                s if s >> 16 == 0xC007 => s as u64 & 0xFFFF,
                _ => 317,
            },
            "GetCurrentProcess" => BAD,
            "GetCurrentThread" => THIS,

            // ---- Memoria ----
            // I pezzi piccoli non passano di qui (`apps/hcrt/src/heap.rs`).
            "HaikuAlloc" => win.alloc(self.m(t)?, a[1], a[0] & 8 != 0).unwrap_or(0),
            "HaikuFree" => win.release(self.m(t)?, a[0]) as u64,
            "VirtualAlloc" => {
                let Some(p) = prot(a[3]) else { fail!(87, 0) };
                let (at, len) = (a[0] & !(PAGE - 1), or!(mem::up(a[1].saturating_add(a[0] & (PAGE - 1))).ok_or(ENOMEM), 0));
                let mem = self.m(t)?;
                if a[2] & 0x2000 != 0 || at == 0 {
                    let at = if at != 0 { at } else { or!(mem.free(len, mem.top), 0) };
                    if !mem.is_free(at, len) {
                        fail!(487, 0);
                    }
                    or!(mem.map(at, len, p), 0);
                    win.areas.insert(at, len);
                    at
                } else {
                    or!(mem.protect(at, len, p), 0);
                    at
                }
            }
            "VirtualFree" | "UnmapViewOfFile" => {
                if name == "VirtualFree" && a[2] & 0x4000 != 0 {
                    or!(self.m(t)?.discard(a[0], a[1]), 0);
                } else {
                    let Some(n) = win.areas.remove(&a[0]) else { fail!(487, 0) };
                    or!(self.m(t)?.unmap(a[0], n), 0);
                }
                1
            }
            "FlushViewOfFile" => {
                let _ = self.flush(w, t, a[0]);
                1
            }
            "VirtualProtect" => {
                let at = a[0] & !(PAGE - 1);
                // I programmi di MinGW aprono così i loro dati, per aggiustarli all'avvio: scrivibili sì, eseguibili no.
                let data = a[2] & 0xFF == 0x40 && win.modules.iter().any(|m| (m.base..m.base + m.len).contains(&at))
                    && self.m(t)?.list().any(|x| (x.0..x.1).contains(&at) && x.2 & X == 0);
                let Some(p) = prot(if data { 4 } else { a[2] }) else { fail!(87, 0) };
                let old = self.m(t)?.list().find(|x| (x.0..x.1).contains(&at)).map_or(1, |x| shown(x.2));
                or!(self.m(t)?.protect(at, (a[0] - at).saturating_add(a[1]), p), 0);
                put32!(a[3], old);
                1
            }
            "VirtualQuery" => {
                let at = a[0] & !(PAGE - 1);
                let end = if p == 4 { x86::TOP } else { HIGH };
                if at >= end {
                    fail!(87, 0);
                }
                // Chi comincia da qui: una libreria (c'è chi trova così la sua maniglia), un pezzo chiesto dal programma, o la zona.
                let whole = win.modules.iter().map(|m| (m.base, m.len, 0x100_0000)).chain(win.areas.iter().map(|(&a, &n)| (a, n, 0x20000))).find(|x| (x.0..x.0 + x.1).contains(&at));
                let hit = self.m(t)?.list().find(|x| x.1 > at);
                let (base, n, state, prot, kind) = match hit {
                    Some((s, e, q)) if s <= at => (whole.map_or(s, |x| x.0), e - at, 0x1000, shown(q), whole.map_or(0x20000, |x| x.2)),
                    x => (0, x.map_or(end, |x| x.0).min(end) - at, 0x10000, 1, 0),
                };
                put!(a[1], &pack(&[(at, p as usize), (base, p as usize), (4, p as usize), (n, p as usize), (state, 4), (prot, 4), (kind, p as usize)]));
                4 * p + 8 + p
            }
            // Senza un file: memoria che possono vedere anche gli altri programmi, se ne sanno il nome.
            "CreateFileMappingW" if a[0] as i32 == -1 => {
                let n = or!(mem::up((a[3] & 0xFFFF_FFFF) << 32 | a[4] & 0xFFFF_FFFF).filter(|&n| n > 0).ok_or(EINVAL), 0);
                made!(Obj::Area(Rc::default(), n), a[5])
            }
            "CreateFileMappingW" => {
                let Some(Obj::File(i)) = obj!(a[0]) else { fail!(6, 0) };
                // Per scriverci (`PAGE_READWRITE`) il file dev'essere aperto così, e diventa lungo quanto si chiede.
                let (rw, n) = (a[2] & 0xFF == 4, (a[3] & 0xFFFF_FFFF) << 32 | a[4] & 0xFFFF_FFFF);
                if rw && self.open_of(t, fd(a[0]))?.borrow().flags & 3 == 0 {
                    fail!(5, 0);
                }
                if rw && n > w.files.stat(i).map_or(0, |s| s.size) {
                    or!(w.files.resize(i, n), 0);
                }
                handle(self.add(t, Obj::File(i), 2 * rw as u64).map_err(|_| Halt::E(EMFILE))?)
            }
            "MapViewOfFile" | "MapViewOfFileEx" => {
                if let Some(Obj::Area(z, n)) = obj!(a[0]) {
                    let off = a[2] << 32 | a[3] & 0xFFFF_FFFF;
                    let write = a[1] & 2 != 0;
                    if off % PAGE != 0 || off >= n || a[4] > n - off || write && self.open_of(t, fd(a[0]))?.borrow().flags & 2 == 0 {
                        fail!(5, 0);
                    }
                    let n = or!(mem::up(if a[4] == 0 { n - off } else { a[4] }).ok_or(EINVAL), 0);
                    let mem = self.m(t)?;
                    // `MapViewOfFileEx` può volere un posto preciso: quello, o niente.
                    let here = if name == "MapViewOfFileEx" { a[5] } else { 0 };
                    let at = if here == 0 { or!(mem.free(n, mem.top), 0) } else { here };
                    if here % PAGE != 0 || here != 0 && mem.list().any(|x| x.0 < here.saturating_add(n) && here < x.1) {
                        fail!(487, 0);
                    }
                    or!(mem.map(at, n, if write { R | W } else { R }), 0);
                    mem.share(at, z, off);
                    win.areas.insert(at, n);
                    return Ok(at);
                }
                let Some(Obj::File(i)) = obj!(a[0]) else { fail!(6, 0) };
                let (off, size) = (a[2] << 32 | a[3] & 0xFFFF_FFFF, w.files.stat(i).map_or(0, |s| s.size));
                let len = if a[4] != 0 { a[4] } else { size.saturating_sub(off) };
                let n = or!(mem::up(len).filter(|&n| n > 0).ok_or(EINVAL), 0);
                // Una vista in cui si scrive è il file (`Session::maps`); se è una copia (1) no.
                let (into, copy) = (a[1] & 2 != 0, a[1] & 7 == 1);
                if into && self.open_of(t, fd(a[0]))?.borrow().flags & 3 != 2 {
                    fail!(5, 0);
                }
                let p = self.procs.get_mut(&pid).ok_or(ESRCH)?;
                let at = or!(p.mem.free(n, p.mem.top), 0);
                or!(p.mem.map(at, n, if into || copy { R | W } else { R }), 0);
                if copy {
                    Self::map_file(&mut self.cache, &self.maps, w, &mut p.mem, at, n, i, off)?;
                } else {
                    p.mem.back(at, i, off);
                }
                if into {
                    p.mem.share(at, self.maps.entry(i).or_default().clone(), off);
                }
                win.areas.insert(at, n);
                at
            }

            // ---- Thread, attese, serrature ----
            "CreateThread" => {
                let id = self.pid();
                let p = self.p(t)?;
                let mut cpu = or!(win.thread(&mut p.mem, pid, id, a[2], a[3], a[1]), 0);
                if a[4] & 4 != 0 {
                    win.frozen.insert(id, (a[2], a[3]));
                    cpu.regs[RIP] = win.stubs + HOLD as u64 * STUB;
                }
                self.tasks.push(Task::new(id, pid, cpu));
                put32!(a[5], id);
                handle(or!(self.add(t, Obj::Thread(id), 0).map_err(|_| EMFILE), 0))
            }
            "ResumeThread" => {
                let Some(Obj::Thread(id)) = obj!(a[0]) else { fail!(6, 0xFFFF_FFFF) };
                let (Some((entry, arg)), Some(x)) = (win.frozen.remove(&id), self.tasks.iter_mut().find(|x| x.tid == id)) else { return Ok(0) };
                (x.cpu.regs[RIP], x.cpu.regs[RCX], x.waiting) = (entry, arg, false);
                1
            }
            "GetExitCodeThread" => {
                let id = match (a[0], obj!(a[0])) {
                    (THIS, _) => tid,
                    (_, Some(Obj::Thread(id))) => id,
                    _ => fail!(6, 0),
                };
                let code = if self.tasks.iter().any(|x| x.tid == id) { 259 } else { win.ended.get(&id).copied().unwrap_or(0) };
                put32!(a[1], code);
                1
            }
            "HaikuHold" => return wait!(u32::MAX).map(|_| 0),
            "CreateSemaphoreW" => made!(Obj::Event(Rc::new(Cell::new((a[1] as i32).max(0) as u64)), true), a[3]),
            "ReleaseSemaphore" => {
                let Some(Obj::Event(c, _)) = obj!(a[0]) else { fail!(6, 0) };
                let n = c.get() + a[1] as u32 as u64;
                if n > i32::MAX as u64 {
                    fail!(298, 0);
                }
                put32!(a[2], c.get());
                c.set(n);
                1
            }
            "CreateEventW" => made!(Obj::Event(Rc::new(Cell::new(a[2] & 1)), a[1] as u32 == 0), a[3]),
            // `OpenEvent`, `OpenMutex`, `OpenSemaphore` (0) e `OpenFileMapping` (1).
            // `FindFirstChangeNotification`: un evento che scatta quando la cartella cambia.
            "HaikuEye" => {
                let p = unix!(a[0]);
                let cwd = self.p(t)?.cwd;
                let d = or!(Self::walk(w, cwd, &p, true, 0), BAD);
                let c = Rc::new(Cell::new(0));
                self.eyes.push((d, a[1] as u32 != 0, a[2] as u32, Rc::downgrade(&c)));
                handle(or!(self.add(t, Obj::Event(c, true), 2).map_err(|_| EMFILE), BAD))
            }
            "HaikuOpen" => {
                let n = wstr!(a[1]);
                match self.named(&n) {
                    Some(o) if matches!(o, Obj::Area(..)) == (a[0] != 0) => handle(or!(self.add(t, o, 2).map_err(|_| EMFILE), 0)),
                    Some(_) => fail!(6, 0),
                    None => fail!(2, 0),
                }
            }
            "GetHandleInformation" => {
                let f = self.p(t)?.fds.get(fd(a[0]) as usize).cloned().flatten();
                put32!(a[1], f.as_ref().is_some_and(|f| !f.cloexec) as u32);
                f.is_some() as u64
            }
            // ---- Altri programmi, nella stessa sandbox ----
            // Percorso, riga di comando, ambiente (0: il suo), cartella (0: la sua), i tre canali; dove dire chi è.
            "HaikuSpawn" => {
                if self.tasks.len() >= 256 {
                    fail!(8, 0);
                }
                let cwd = self.p(t)?.cwd;
                let path = unix!(a[0]);
                let exe = or!(Self::walk(w, cwd, &path, true, 0), 0);
                let mut mz = [0; 2];
                if w.files.read(exe, 0, &mut mz) < 2 || mz != *b"MZ" {
                    fail!(193, 0);
                }
                let dir = if a[3] == 0 { cwd } else { let d = unix!(a[3]); or!(Self::walk(w, cwd, &d, true, 0), 0) };
                if w.files.stat(dir).is_none_or(|s| s.what != What::Dir) {
                    fail!(267, 0);
                }
                let (mut env, mut at) = (Vec::new(), a[2]);
                while at != 0 && env.len() < 4096 {
                    let s = wstr!(at);
                    if s.is_empty() {
                        break;
                    }
                    at += 2 * s.encode_utf16().count() as u64 + 2;
                    env.push(s.into_bytes());
                }
                if a[2] == 0 {
                    env = win.env.iter().map(|(k, v)| format!("{k}={v}").into_bytes()).collect();
                }
                let std = self.m(t)?.nums(a[4], 3)?;
                let std = [0, 1, 2].map(|i| self.open_of(t, fd(std[i])).unwrap_or_else(|_| Rc::new(RefCell::new(Open { obj: Obj::Null, pos: 0, flags: 2, list: Vec::new(), tries: 0 }))));
                let cmd = wstr!(a[1]);
                let path = Self::full(w, exe);
                let img = or!(self.load_pe(w, exe, &path, Vec::new(), env, Some(&cmd)), 0);
                // Le altre maniglie che gli passa, allo stesso posto: quelle dette, o tutte quelle che si possono passare.
                let all = self.p(t)?.fds.iter().enumerate().filter(|(_, f)| f.as_ref().is_some_and(|f| !f.cloexec)).map(|(i, _)| i).collect();
                let also: Vec<usize> = if a[7] == u64::MAX { all } else { self.m(t)?.nums(a[6], a[7].min(256))?.into_iter().map(|h| fd(h) as usize).collect() };
                let mut fds: Vec<_> = std.map(|open| Some(Fd { open, cloexec: false })).into();
                for i in also.into_iter().filter(|i| *i > 2) {
                    let Ok(open) = self.open_of(t, i as u64) else { continue };
                    if fds.len() <= i {
                        fds.resize(i + 1, None);
                    }
                    fds[i] = Some(Fd { open, cloexec: false });
                }
                let q = self.born(img, Some(pid), fds, dir, (w.mono)());
                let done = self.procs.get(&q).map(|p| p.done.clone()).unwrap_or_default();
                let (h, x) = (or!(self.add(t, Obj::Event(done, false), 0).map_err(|_| EMFILE), 0), or!(self.add(t, Obj::Thread(q), 0).map_err(|_| EMFILE), 0));
                put!(a[5], &pack(&[(handle(h), p as usize), (handle(x), p as usize), (q as u64, 4), (q as u64, 4)]));
                1
            }
            // Che cos'è una memoria condivisa: indirizzo, tipo e lunghezza.
            "NtQuerySection" => {
                let (kind, n) = match obj!(a[0]) {
                    Some(Obj::Area(_, n)) => (0x800_0000, n),
                    Some(Obj::File(i)) => (0x80_0000, w.files.stat(i).map_or(0, |s| s.size)),
                    _ => return Ok(0xC000_0008),
                };
                put!(a[2], &pack(&[(0, p as usize), (kind, p as usize), (n, 8)]));
                putp!(a[4], 8 + 2 * p);
                0
            }
            // Che cos'è una maniglia (2, `ObjectTypeInformation`). Il nome (1) non lo diciamo: vuoto.
            "NtQueryObject" => {
                let what = match obj!(a[0]) {
                    None => return Ok(0xC000_0008),
                    Some(Obj::Event(c, _)) if self.procs.values().any(|p| Rc::ptr_eq(&p.done, &c)) => "Process",
                    Some(Obj::Event(..)) => "Event",
                    Some(Obj::Thread(_)) => "Thread",
                    Some(Obj::Area(..)) => "Section",
                    Some(Obj::Port(_)) => "IoCompletion",
                    Some(_) => "File",
                };
                // Le cose di base: gli attributi, che cosa si può fare con questa maniglia, quante ce ne sono.
                if a[1] as u32 == 0 {
                    if a[3] as u32 != 56 {
                        return Ok(0xC000_0004);
                    }
                    let write = self.open_of(t, fd(a[0]))?.borrow().flags & 2 != 0;
                    let can = match what { "Section" => 5 | 2 * write as u64, "File" => 0x12_0089 | 0x116 * write as u64, _ => 0x1F_FFFF };
                    let mut o = pack(&[(0, 4), (can, 4), (1, 4), (1, 4)]);
                    o.resize(56, 0);
                    put!(a[2], &o);
                    put32!(a[4], 56);
                    return Ok(0);
                }
                let (head, text) = match a[1] as u32 { 1 => (2 * p, vec![0; 2]), 2 => (0x58 + 2 * p, wide(what)), _ => return Ok(0xC000_0003) };
                let need = head + text.len() as u64;
                put32!(a[4], need);
                if (a[3] as u32 as u64) < need {
                    return Ok(0xC000_0004);
                }
                let mut o = pack(&[(text.len() as u64 - 2, 2), (text.len() as u64, 2), (0, p as usize - 4), (a[2] + head, p as usize)]);
                o.resize(head as usize, 0);
                o.extend(text);
                put!(a[2], &o);
                0
            }
            "OpenProcess" => {
                let Some(d) = self.procs.get(&(a[2] as i32)).filter(|p| p.pid == pid || p.win.is_some()).map(|p| p.done.clone()) else { fail!(87, 0) };
                handle(or!(self.add(t, Obj::Event(d, false), 0).map_err(|_| EMFILE), 0))
            }
            "GetProcessId" | "GetExitCodeProcess" => {
                let done = match obj!(a[0]) {
                    _ if a[0] >= THIS => self.p(t)?.done.clone(),
                    Some(Obj::Event(c, false)) => c,
                    _ => fail!(6, 0),
                };
                if name == "GetProcessId" {
                    return Ok(self.procs.values().find(|p| Rc::ptr_eq(&p.done, &done)).map_or(0, |p| p.pid as u64));
                }
                put32!(a[1], if done.get() == 0 { 259 } else { done.get() });
                1
            }
            "GetThreadContext" | "SetThreadContext" => fail!(5, 0),
            // Inizializzazione una volta sola: 0 da fare, 1 in corso, 2 fatta (col dato negli altri bit).
            "InitOnceBeginInitialize" => {
                let v = self.m(t)?.ptr(a[0])?;
                match v & 3 {
                    2 => putp!(a[3], v & !3),
                    _ if a[1] & 1 != 0 => fail!(31, 0),
                    1 => return Err(Halt::Wait),
                    _ => putp!(a[0], 1),
                }
                put32!(a[2], v & 3 == 0);
                1
            }
            "InitOnceComplete" => {
                putp!(a[0], if a[1] & 4 != 0 { 0 } else { a[2] | 2 });
                1
            }
            // I processi degli altri non si vedono.
            "CreateToolhelp32Snapshot" => fail!(5, BAD),
            // La rete è quella dei programmi Linux, coi suoi numeri: il resto di Winsock sta in `hcrt/src/ws.rs`.
            "HaikuSock" => {
                let v = [if a[0] == 41 { a[1] } else { fd(a[1]) }, a[2], a[3], a[4], a[5], a[6]];
                let r = match a[0] {
                    41 | 42 | 44 | 45 | 48..=52 | 54 | 55 => self.net(w, t, a[0], v),
                    // Chi non vuole aspettare (`FIONBIO`).
                    72 => self.open_of(t, v[0]).map_err(Halt::E).map(|o| { let mut o = o.borrow_mut(); o.flags = o.flags & !0x800 | if v[1] == 0 { 0x800 } else { 0 }; 0 }),
                    _ => Err(Halt::E(EINVAL)),
                };
                match r {
                    Ok(n) if a[0] == 41 => handle(n),
                    Ok(n) => n,
                    Err(Halt::E(e)) if e != mem::LATER => -e as u64,
                    Err(h) => return Err(h),
                }
            }
            "HaikuPipe" => match a[0] {
                // Un canale nuovo: nome, com'è aperto, che tipo.
                0 => {
                    let Some(n) = pipe::name(&wstr!(a[1])) else { fail!(123, BAD) };
                    match self.pipe_make(t, n, 2 | a[2] & pipe::LATE, a[3] & 4 != 0, a[2] & 0x8_0000 != 0) {
                        Ok(h) => handle(h),
                        Err(e) => fail!(e, BAD),
                    }
                }
                1 => match pipe::name(&wstr!(a[1])).map_or(2, |n| self.pipe_free(&n)) {
                    0 => 1,
                    e => fail!(e, 0),
                },
                2 | 3 => {
                    let o = or!(self.open_of(t, fd(a[1])), 0);
                    if a[0] == 2 { self.pipe_up(&o).map_or(2, |u| u as u64) } else { self.pipe_drop(&o, pid) as u64 }
                }
                _ => 0,
            },
            // La coda delle risposte di una maniglia, o niente risposta per quello che riesce subito.
            "HaikuBind" => {
                let o = or!(self.open_of(t, fd(a[0])), 0);
                let q = match obj!(a[1]) {
                    Some(Obj::Port(q)) if a[1] != 0 => Some((q, a[2])),
                    _ => None,
                };
                self.bind(&o, q, a[3] as u32 != 0);
                1
            }
            "HaikuDone" => {
                if let Ok(o) = self.open_of(t, fd(a[0])) {
                    self.done(&o, a[1], a[2], a[3] as u32 != 0);
                }
                1
            }
            "HaikuPoll" => {
                let n = a[1].min(4096);
                let list = self.m(t)?.get(a[0], n * 16)?;
                let mut had = 0;
                for (i, c) in list.chunks(16).enumerate() {
                    let e = match obj!(le(c, 0, 8)) {
                        // 16: non è collegato a niente.
                        Some(Obj::Sock(s)) => Some(s.borrow().ready(w)).map_or(0, |e| (e | (e & 16) >> 1) & (le(c, 8, 4) | 8)),
                        Some(Obj::Event(c, _)) => (c.get() != 0) as u64,
                        // Un canale che nessuno ha ancora aperto non è pronto a niente.
                        Some(Obj::Pipe(..)) => {
                            let o = self.open_of(t, fd(le(c, 0, 8)))?;
                            let e = if self.pipe_up(&o) == Some(false) { 0 } else { self.ready(w, &o.borrow()) };
                            (e | (e & 16) >> 1) & (le(c, 8, 4) | 8)
                        }
                        Some(_) => 0,
                        None => 32,
                    };
                    had += (e != 0) as u64;
                    put32!(a[0] + 16 * i as u64 + 12, e);
                }
                if had == 0 {
                    wait!(a[2])?;
                }
                had
            }
            "HaikuName" => {
                if let Err(h) = self.may_net(w, t) {
                    return if matches!(h, Halt::E(_)) { Ok(-1i64 as u64) } else { Err(h) };
                }
                let name = self.m(t)?.get(a[0], a[1].min(255))?;
                let (v6, name) = (a[2] as u32 != 0, String::from_utf8_lossy(&name).into_owned());
                match if name == "localhost" { Some(vec![if v6 { IpAddr::from(Ipv6Addr::LOCALHOST) } else { IpAddr::from(Ipv4Addr::LOCALHOST) }]) } else { w.net.and_then(|n| n.resolve(&name, v6)) } {
                    Some(v) => {
                        let b: Vec<Vec<u8>> = v.into_iter().filter(|i| i.is_ipv6() == v6).take(8).map(|i| match i { IpAddr::V4(i) => i.octets().to_vec(), IpAddr::V6(i) => i.octets().to_vec() }).collect();
                        put!(a[3], &b.concat());
                        b.len() as u64
                    }
                    None => -1i64 as u64,
                }
            }
            // Serve solo a interrompere un altro thread a metà: chi lo chiede (Go) sa farne a meno.
            "SuspendThread" => fail!(5, 0xFFFF_FFFF),
            "GetThreadId" => match obj!(a[0]) {
                Some(Obj::Thread(id)) => id as u64,
                _ if a[0] == BAD - 1 => tid as u64,
                _ => fail!(6, 0),
            },
            "HaikuPort" => handle(or!(self.add(t, Obj::Port(Rc::default()), 2).map_err(|_| EMFILE), 0)),
            "PostQueuedCompletionStatus" => {
                let Some(Obj::Port(q)) = obj!(a[0]) else { fail!(6, 0) };
                if q.borrow().len() >= 4096 {
                    fail!(8, 0);
                }
                q.borrow_mut().push_back([a[2], a[3], a[1] & 0xFFFF_FFFF]);
                1
            }
            "GetQueuedCompletionStatusEx" => {
                let Some(Obj::Port(q)) = obj!(a[0]) else { fail!(6, 0) };
                if q.borrow().is_empty() {
                    wait!(a[4])?;
                    fail!(258, 0);
                }
                let n = q.borrow().len().min(a[2] as u32 as usize);
                for (i, [key, over, bytes]) in q.borrow_mut().drain(..n).enumerate() {
                    put!(a[1] + 4 * p * i as u64, &[key, over, 0, bytes].map(|v| v.to_le_bytes()).iter().flat_map(|b| &b[..p as usize]).copied().collect::<Vec<u8>>());
                }
                put32!(a[3], n);
                1
            }
            "SetEvent" | "ResetEvent" | "ReleaseMutex" => {
                let Some(Obj::Event(c, _)) = obj!(a[0]) else { fail!(6, 0) };
                c.set((name != "ResetEvent") as u64);
                1
            }
            // Una serratura è un evento che si consuma da solo: chi la prende due volte di fila si ferma.
            "CreateMutexW" => made!(Obj::Event(Rc::new(Cell::new((a[1] as u32 == 0) as u64)), true), a[2]),
            "QueueUserAPC" => {
                let id = match obj!(a[1]) {
                    Some(Obj::Thread(id)) => id,
                    _ if a[1] == BAD - 1 => tid,
                    _ => fail!(6, 0),
                };
                let q = win.apc.entry(id).or_default();
                if q.len() < 4096 { q.push([a[0], a[2]]); }
                1
            }
            "HaikuApc" => match win.apc.get_mut(&tid).map(|q| q.remove(0)) {
                Some([f, x]) => {
                    win.apc.retain(|_, q| !q.is_empty());
                    putp!(a[0], f);
                    putp!(a[0] + p, x);
                    1
                }
                None => 0,
            },
            "HaikuWaitOne" if a[2] as u32 != 0 && win.apc.contains_key(&tid) => 0xC0,
            "HaikuWaitMany" if a[4] as u32 != 0 && win.apc.contains_key(&tid) => 0xC0,
            "HaikuSleep" if a[1] as u32 != 0 && win.apc.contains_key(&tid) => 0xC0,
            "WaitForSingleObject" | "HaikuWaitOne" | "WaitForMultipleObjects" | "HaikuWaitMany" => {
                let many = matches!(name.as_str(), "WaitForMultipleObjects" | "HaikuWaitMany");
                let (list, all, ms) = if many {
                    let n = (a[0] as u32 as u64).min(64);
                    (self.m(t)?.nums(a[1], n)?.into_iter().map(|h| if p == 4 { h as i32 as u64 } else { h }).collect(), a[2] as u32 != 0, a[3])
                } else {
                    (vec![a[0]], false, a[1])
                };
                let mut ready = Vec::new();
                for (i, &h) in list.iter().enumerate() {
                    match obj!(h) {
                        _ if h >= THIS => {} // sé stesso: aspetta e basta
                        Some(Obj::Thread(id)) if self.tasks.iter().any(|x| x.tid == id) => {}
                        Some(Obj::Event(c, _)) if c.get() == 0 => {}
                        Some(Obj::Tty(_)) if fd(h) == 0 && self.term.input.is_empty() && !self.term.eof => {}
                        Some(_) => ready.push(i),
                        None => fail!(6, 0xFFFF_FFFF),
                    }
                }
                if ready.is_empty() || all && ready.len() < list.len() {
                    return wait!(ms).map(|_| 0x102);
                }
                for &i in if all { &ready[..] } else { &ready[..1] } {
                    if let Some(Obj::Event(c, true)) = obj!(list[i]) {
                        c.set(c.get().saturating_sub(1));
                    }
                }
                ready[0] as u64
            }
            "Sleep" | "HaikuSleep" if a[0] as u32 != 0 => wait!(a[0]).map(|_| 0)?,
            "Sleep" | "HaikuSleep" | "SwitchToThread" => {
                self.pass = true;
                (name == "SwitchToThread") as u64
            }
            "WaitOnAddress" => {
                let n = a[2].min(8);
                if !self.tasks[t].waiting {
                    let (x, y) = (self.m(t)?.get(a[0], n)?, self.m(t)?.get(a[1], n)?);
                    if x != y {
                        return Ok(1);
                    }
                    self.tasks[t].futex = Some(a[0]);
                } else if self.tasks[t].futex.is_none() {
                    return Ok(1);
                }
                wait!(a[3])?;
                fail!(1460, 0)
            }
            "WakeByAddressSingle" | "WakeByAddressAll" => {
                self.wake(pid, a[0], if name.ends_with("All") { u64::MAX } else { 1 });
                0
            }
            "InitializeCriticalSection" | "InitializeCriticalSectionAndSpinCount" | "InitializeCriticalSectionEx" | "DeleteCriticalSection" => {
                put!(a[0], &[0; 40][..if p == 4 { 24 } else { 40 }]);
                1
            }
            "EnterCriticalSection" | "TryEnterCriticalSection" => {
                let owner = self.m(t)?.ptr(a[0] + p + 8)?;
                if owner != 0 && owner != tid as u64 {
                    if name == "TryEnterCriticalSection" {
                        return Ok(0);
                    }
                    return Err(Halt::Wait);
                }
                let n = self.m(t)?.u32(a[0] + p + 4)?;
                put32!(a[0] + p + 4, n.wrapping_add(1));
                putp!(a[0] + p + 8, tid);
                1
            }
            "InitializeSRWLock" => {
                putp!(a[0], 0);
                0
            }
            "AcquireSRWLockExclusive" | "AcquireSRWLockShared" | "TryAcquireSRWLockShared" => {
                let v = self.m(t)?.ptr(a[0])?;
                let shared = name.ends_with("Shared");
                if if shared { v & 1 != 0 } else { v != 0 } {
                    if name.starts_with("Try") {
                        return Ok(0);
                    }
                    return Err(Halt::Wait);
                }
                putp!(a[0], if shared { v + 2 } else { 1 });
                1
            }
            "ReleaseSRWLockShared" => {
                let v = self.m(t)?.ptr(a[0])?;
                putp!(a[0], v.saturating_sub(2));
                0
            }
            "TlsAlloc" | "FlsAlloc" => {
                if win.slots >= 64 {
                    fail!(8, 0xFFFF_FFFF);
                }
                win.slots += 1;
                win.slots - 1
            }
            "TlsFree" | "FlsFree" => 1,
            // Qui arriva solo chi le cerca per nome: le esegue `fast`.
            "TlsGetValue" | "FlsGetValue" | "TlsSetValue" | "FlsSetValue" | "GetLastError" | "SetLastError" | "GetCurrentThreadId" | "GetCurrentProcessId" | "GetProcessHeap" | "LeaveCriticalSection" | "ReleaseSRWLockExclusive" | "TryAcquireSRWLockExclusive" | "QueryPerformanceFrequency" => 0,

            // ---- Console e file ----
            "GetStdHandle" => match a[0] as i32 {
                -10 => 4,
                -11 => 8,
                -12 => 12,
                _ => BAD,
            },
            "SetStdHandle" => {
                let n = (-10i32).wrapping_sub(a[0] as i32) as u32 as usize;
                let Ok(o) = self.open_of(t, fd(a[1])) else { fail!(6, 0) };
                if let Some(f) = self.p(t)?.fds.get_mut(n).filter(|_| n < 3) {
                    *f = Some(Fd { open: o, cloexec: false });
                }
                1
            }
            "CloseHandle" | "FindClose" => {
                if a[0] < THIS {
                    let f = self.p(t)?.fds.get_mut(fd(a[0]) as usize).and_then(Option::take);
                    if f.is_none() {
                        fail!(6, 0);
                    }
                }
                1
            }
            // Una maniglia passa anche da un programma all'altro della stessa app: chi la dà e chi la riceve sono processi.
            "DuplicateHandle" => {
                let who = |s: &mut Self, h: u64| -> Option<i32> {
                    if h >= THIS || h == 0 {
                        return Some(pid);
                    }
                    let Ok(Obj::Event(d, false)) = s.open_of(t, fd(h)).map(|o| o.borrow().obj.clone()) else { return None };
                    s.procs.values().find(|p| Rc::ptr_eq(&p.done, &d)).map(|p| p.pid)
                };
                let (Some(from), Some(to)) = (who(self, a[0]), who(self, a[2])) else { fail!(6, 0) };
                // Senza un posto per quella nuova si vuole solo chiudere la vecchia.
                if a[3] != 0 {
                    let open = |obj| Some(Rc::new(RefCell::new(Open { obj, pos: 0, flags: 0, list: Vec::new(), tries: 0 })));
                    let o = match a[1] {
                        BAD => self.procs.get(&from).and_then(|p| open(Obj::Event(p.done.clone(), false))),
                        THIS => open(Obj::Thread(tid)),
                        h => self.procs.get(&from).and_then(|p| p.fds.get(fd(h) as usize)?.as_ref()).map(|f| f.open.clone()),
                    };
                    let (Some(mut o), Some(p)) = (o, self.procs.get_mut(&to)) else { fail!(6, 0) };
                    // Un file o una memoria in comune si può dare solo da leggere, e chi l'ha così non lo può dare per scriverci.
                    let bits = match o.borrow().obj { Obj::Area(..) => 0x5000_0002, Obj::File(_) => 0x5000_0006, _ => 0 };
                    if bits != 0 && a[6] & 2 == 0 {
                        let (write, had) = (a[4] & bits != 0, o.borrow().flags);
                        if write && had & 2 == 0 {
                            fail!(5, 0);
                        }
                        let (obj, pos) = (o.borrow().obj.clone(), o.borrow().pos);
                        o = Rc::new(RefCell::new(Open { obj, pos, flags: if write { had } else { had & !0x402 }, list: Vec::new(), tries: 0 }));
                    }
                    let i = p.fds.iter().position(Option::is_none).unwrap_or(p.fds.len());
                    if i >= crate::sys::HANDLES {
                        fail!(4, 0);
                    }
                    if i == p.fds.len() {
                        p.fds.push(None);
                    }
                    p.fds[i] = Some(Fd { open: o, cloexec: a[5] as u32 == 0 });
                    putp!(a[3], handle(i as u64));
                }
                if a[6] & 1 != 0 && a[1] < THIS {
                    self.procs.get_mut(&from).and_then(|p| p.fds.get_mut(fd(a[1]) as usize)).map(Option::take);
                }
                1
            }
            "CreatePipe" => {
                let (r, x) = self.pipe_two(t, 0)?;
                putp!(a[0], handle(r));
                putp!(a[1], handle(x));
                1
            }
            "PeekNamedPipe" => {
                let Some(Obj::Pipe(Some(End(p, _)), _)) = obj!(a[0]) else { fail!(6, 0) };
                let (v, open) = { let p = p.borrow(); (p.buf.iter().copied().take(a[2] as u32 as usize).collect::<Vec<u8>>(), (p.buf.len() as u32, p.writers.strong_count())) };
                if open.0 == 0 && open.1 == 0 {
                    fail!(109, 0);
                }
                if a[1] != 0 { self.m(t)?.write(a[1], &v)?; }
                for (to, n) in [(a[3], if a[1] != 0 { v.len() as u32 } else { 0 }), (a[4], open.0), (a[5], 0)] {
                    if to != 0 { self.m(t)?.write(to, &n.to_le_bytes())?; }
                }
                1
            }
            "GetFileType" => match obj!(a[0]) {
                Some(Obj::Tty(_)) if self.term.tty.is_none() => 3,
                Some(Obj::Tty(_) | Obj::Null) => 2,
                Some(Obj::Pipe(..)) => 3,
                Some(Obj::File(_) | Obj::Dir(_)) => 1,
                _ => fail!(6, 0),
            },
            "GetConsoleMode" => {
                let Some(Obj::Tty(_)) = obj!(a[0]).filter(|_| self.term.tty.is_some()) else { fail!(6, 0) };
                // A chi scrive: 7. A chi legge: Ctrl+C, a righe, con l'eco, e il resto acceso.
                let l = self.term.termios[12] as u32;
                put32!(a[1], if fd(a[0]) == 0 { 0x1F0 | l & 3 | l >> 1 & 4 } else { 7 });
                1
            }
            "SetConsoleMode" => {
                if fd(a[0]) == 0 && matches!(obj!(a[0]), Some(Obj::Tty(_))) {
                    let m = a[1] as u8;
                    self.term.termios[12] = self.term.termios[12] & !11 | m & 3 | (m & 4) << 1;
                    // Invio è `\r` per chi prende i tasti, `\n` per chi legge le righe.
                    self.term.termios[1] = self.term.termios[1] & !1 | m >> 1 & 1;
                }
                1
            }
            "SetConsoleCtrlHandler" | "SetConsoleOutputCP" | "SetConsoleCP" | "FlushFileBuffers" | "SetThreadStackGuarantee" | "FreeEnvironmentStringsW" | "SetThreadDescription" | "SetProcessPriorityBoost" | "SetHandleInformation" | "SetFileAttributesW" | "SetThreadPriority" | "SetProcessAffinityMask" | "OutputDebugStringA" | "OutputDebugStringW" | "AreFileApisANSI" => 1,
            "GetConsoleOutputCP" | "GetConsoleCP" | "GetACP" | "GetOEMCP" => 65001,
            "GetConsoleScreenBufferInfo" => {
                let Some(Obj::Tty(_)) = obj!(a[0]) else { fail!(6, 0) };
                let Some((c, l)) = self.term.tty else { fail!(6, 0) };
                let b = pack(&[(c as u64, 2), (l as u64, 2), (0, 4), (7, 2), (0, 4), (c as u64 - 1, 2), (l as u64 - 1, 2), (c as u64, 2), (l as u64, 2)]);
                put!(a[1], &b);
                1
            }
            "SetConsoleTextAttribute" => {
                // I colori di Windows (blu 1, verde 2, rosso 4) diventano sequenze ANSI.
                let c = a[1] & 15;
                let s = if c & 7 == 7 && c < 8 { "\x1b[0m".into() } else { format!("\x1b[0;{}m", if c & 8 != 0 { 90 } else { 30 } + (c >> 2 & 1 | c & 2 | (c & 1) << 2)) };
                if self.term.tty.is_some() {
                    let Ok(o) = self.open_of(t, fd(a[0])) else { fail!(6, 0) };
                    self.write(w, t, &o, s.as_bytes(), None).or_else(quiet)?;
                }
                1
            }
            "WriteConsoleW" => {
                let n = (a[2] & 0xFFFF_FFFF).min(CHUNK / 2);
                let s = utf16(&self.m(t)?.get(a[1], n * 2)?);
                let Ok(o) = self.open_of(t, fd(a[0])) else { fail!(6, 0) };
                self.write(w, t, &o, s.as_bytes(), None).or_else(quiet)?;
                put32!(a[3], n);
                1
            }
            "ReadConsoleW" => {
                let Ok(o) = self.open_of(t, fd(a[0])) else { fail!(6, 0) };
                let max = (a[2] & 0xFFFF) / 2;
                let b = match self.read(w, &o, max.max(1), None) {
                    Ok(b) => b,
                    Err(Halt::E(e)) if e != mem::LATER => fail!(code(e), 0),
                    Err(h) => return Err(h),
                };
                let s: Vec<u8> = String::from_utf8_lossy(&b).replace('\n', "\r\n").encode_utf16().flat_map(u16::to_le_bytes).collect();
                put!(a[1], &s);
                put32!(a[3], s.len() / 2);
                1
            }
            // `ReadFile` e `WriteFile` (`hcrt/src/ws.rs`). 2: è un canale aperto per non aspettare, l'attesa la fa chi chiama.
            "HaikuRead" | "HaikuWrite" => {
                let name = if name == "HaikuRead" { "ReadFile" } else { "WriteFile" };
                let open = or!(self.open_of(t, fd(a[0])), 0);
                if a[4] != 0 && open.borrow().flags & pipe::LATE != 0 && matches!(open.borrow().obj, Obj::Pipe(..)) {
                    return Ok(2);
                }
                let v = [(a[1], a[2] & 0xFFFF_FFFF)];
                // Con `OVERLAPPED` la posizione sta lì dentro (e l'operazione finisce subito).
                let pipe = matches!(obj!(a[0]), Some(Obj::Pipe(..) | Obj::Tty(_)));
                let off = if a[4] != 0 && !pipe { Some(self.m(t)?.u64(a[4] + 2 * p)?) } else { None };
                let done = if name == "ReadFile" { self.readv(w, t, fd(a[0]), &v, off) } else { self.writev(w, t, fd(a[0]), &v, off) };
                match done {
                    // La fine: di una pipe (109), o oltre l'ultimo byte chiesto con la sua posizione (38).
                    Ok(0) if name == "ReadFile" && v[0].1 > 0 && (matches!(obj!(a[0]), Some(Obj::Pipe(..))) || off.is_some()) => {
                        put32!(a[3], 0);
                        fail!(if off.is_some() { 38 } else { 109 }, 0)
                    }
                    Ok(n) => {
                        put32!(a[3], n);
                        if a[4] != 0 {
                            putp!(a[4], 0);
                            putp!(a[4] + p, n);
                            // Finita subito, ma chi la aspetta lo vuole sapere lo stesso: l'evento, la coda.
                            let e = self.m(t)?.ptr(a[4] + 2 * p + 8)?;
                            if let Some(Obj::Event(c, _)) = obj!(e & !1) {
                                c.set(1);
                            }
                            if e & 1 == 0 {
                                self.done(&open, n, a[4], true);
                            }
                        }
                        1
                    }
                    // La maniglia c'è, ma non per questo.
                    Err(Halt::E(EBADF)) => fail!(5, 0),
                    Err(Halt::E(e)) if e != mem::LATER => fail!(code(e), 0),
                    Err(h) => return Err(h),
                }
            }
            "NtReadFile" | "NtWriteFile" => {
                let v = [(a[5], a[6] & 0xFFFF_FFFF)];
                let off = if a[7] != 0 { Some(self.m(t)?.u64(a[7])?).filter(|&o| o >> 63 == 0) } else { None };
                let read = name == "NtReadFile";
                let done = if read { self.readv(w, t, fd(a[0]), &v, off) } else { self.writev(w, t, fd(a[0]), &v, off) };
                let (status, n): (u64, u64) = match done {
                    Ok(0) if read && v[0].1 > 0 => (0xC000_0011, 0),
                    Ok(n) => (0, n),
                    Err(Halt::E(e)) if e != mem::LATER => (if e == EPIPE { 0xC000_014B } else { 0xC000_0022 }, 0),
                    Err(h) => return Err(h),
                };
                putp!(a[4], status);
                putp!(a[4] + p, n);
                status
            }
            "SetFilePointerEx" | "SetFilePointer" => {
                // Quella vecchia ha la parte alta altrove, e la ridà lì.
                let ex = name == "SetFilePointerEx";
                let dist = if ex { a[1] as i64 } else if a[2] == 0 { a[1] as i32 as i64 } else { (self.m(t)?.u32(a[2])? as i64) << 32 | a[1] as u32 as i64 };
                let at = match self.seek(w, t, fd(a[0]), dist, a[3] & 3) {
                    Ok(at) => at,
                    Err(Halt::E(e)) => fail!(code(e), if ex { 0 } else { 0xFFFF_FFFF }),
                    Err(h) => return Err(h),
                };
                if ex {
                    put64!(a[2], at);
                    1
                } else {
                    put32!(a[2], at >> 32);
                    fail!(0, at & 0xFFFF_FFFF)
                }
            }
            "CreateFileW" => {
                let raw = wstr!(a[0]);
                let cwd = self.p(t)?.cwd;
                let r = match pipe::name(&raw) {
                    Some(n) => self.pipe_join(t, &n, 2 | a[5] & pipe::LATE).map(handle),
                    None => self.open_win(w, t, cwd, &raw, a[1] as u32, a[4] as u32, a[5] & 0x0200_0000 != 0),
                };
                match r {
                    Ok(h) => {
                        put32!(last, 0);
                        h
                    }
                    Err(e) => fail!(e, BAD),
                }
            }
            // La forma interna: il nome può partire da una cartella aperta. L'esito è uno `NTSTATUS`.
            "NtCreateFile" | "NtOpenFile" => {
                let (o, new) = (self.m(t)?.nums(a[2], 3)?, name == "NtCreateFile");
                let text = self.m(t)?.nums(o[2], 2)?;
                let raw = utf16(&self.m(t)?.get(text[1], text[0] & 0xFFFF)?);
                let from = match obj!(o[1]) {
                    Some(Obj::Dir(d)) => d,
                    _ => self.p(t)?.cwd,
                };
                let how = if new { [2, 3, 1, 4, 5, 2].get(a[7] as usize).copied().unwrap_or(3) } else { 3 };
                let options = if new { a[8] } else { a[5] };
                match self.open_win(w, t, from, raw.strip_prefix("\\??\\").unwrap_or(&raw), a[1] as u32, how, options & 0x40 == 0) {
                    Ok(h) => {
                        putp!(a[0], h);
                        put!(a[3], &pack(&[(0, p as usize), (1, p as usize)]));
                        0
                    }
                    Err(e) => 0xC007_0000 | e,
                }
            }
            // 16, come si usa la maniglia: sempre aspettando che finisca.
            "NtQueryInformationFile" => match a[4] as u32 {
                16 if a[3] as u32 >= 4 => {
                    put32!(a[2], 0x20);
                    put!(a[1], &pack(&[(0, p as usize), (4, p as usize)]));
                    0
                }
                _ => 0xC000_0003,
            },
            "GetFileAttributesW" => {
                let p = unix!(a[0]);
                let cwd = self.p(t)?.cwd;
                info(w, or!(Self::sought(w, cwd, &p, true), 0xFFFF_FFFF)).0
            }
            "GetFileAttributesExW" => {
                let p = unix!(a[0]);
                let cwd = self.p(t)?.cwd;
                let (attr, time, size) = info(w, or!(Self::sought(w, cwd, &p, true), 0));
                put!(a[2], &pack(&[(attr, 4), (time, 8), (time, 8), (time, 8), (size >> 32, 4), (size, 4)]));
                1
            }
            "SetFileTime" => {
                let Some(Obj::File(id) | Obj::Dir(id)) = obj!(a[0]) else { fail!(6, 0) };
                if a[3] != 0 {
                    let ns = self.m(t)?.u64(a[3])?.saturating_sub(EPOCH).saturating_mul(100);
                    w.files.touch(id, ns);
                }
                1
            }
            "GetVolumeInformationByHandleW" => {
                put32!(a[3], 1);
                put32!(a[4], 255);
                put32!(a[5], 3);
                put!(a[1], &[0; 2]);
                1
            }
            // Il contenuto di una cartella, a pezzi: struttura con l'`id` del file (10, 11) o senza (14, 15).
            "GetFileInformationByHandleEx" if matches!(a[1] as u32, 10 | 11 | 14 | 15) => {
                let Ok(o) = self.open_of(t, fd(a[0])) else { fail!(6, 0) };
                let mut o = o.borrow_mut();
                let Obj::Dir(d) = o.obj else { fail!(267, 0) };
                if o.list.is_empty() || matches!(a[1] as u32, 11 | 15) {
                    o.list = vec![(".".into(), d, 0), ("..".into(), w.files.parent(d), 0)];
                    o.list.extend(w.files.list(d).into_iter().map(|e| (e.0, e.1, 0)));
                    o.pos = 0;
                }
                let head = if (a[1] as u32) < 14 { 104 } else { 68 };
                let (mut out, mut last) = (Vec::new(), 0);
                while let Some((n, id, _)) = o.list.get(o.pos as usize) {
                    let (attr, time, size) = info(w, *id);
                    let n: Vec<u8> = n.encode_utf16().flat_map(u16::to_le_bytes).collect();
                    let at = (out.len() + 7) & !7;
                    if (at + head + n.len()) as u64 > (a[3] & 0xFFFF_FFFF).min(CHUNK) {
                        break;
                    }
                    if at > 0 {
                        out[last..last + 4].copy_from_slice(&((at - last) as u32).to_le_bytes());
                    }
                    out.resize(at, 0);
                    out.extend(pack(&[(0, 8), (time, 8), (time, 8), (time, 8), (time, 8), (size, 8), (size, 8), (attr, 4), (n.len() as u64, 4), (0, 4)]));
                    if head == 104 {
                        out.extend(pack(&[(0, 8), (0, 8), (0, 8), (0, 4), (*id, 8)]));
                    }
                    out.extend(n);
                    last = at;
                    o.pos += 1;
                }
                if out.is_empty() {
                    fail!(if (o.pos as usize) < o.list.len() { 234 } else { 18 }, 0);
                }
                put!(a[2], &out);
                1
            }
            "GetFileInformationByHandle" | "GetFileInformationByHandleEx" => {
                let Some(Obj::File(id) | Obj::Dir(id)) = obj!(a[0]) else { fail!(6, 0) };
                let (attr, time, size) = info(w, id);
                let dir = (attr >> 4) & 1;
                let b = match (name.ends_with("Ex"), a[1] & 0xFFFF_FFFF) {
                    (false, _) => pack(&[(attr, 4), (time, 8), (time, 8), (time, 8), (1, 4), (size >> 32, 4), (size, 4), (1, 4), (id >> 32, 4), (id, 4)]),
                    (true, 0) => pack(&[(time, 8), (time, 8), (time, 8), (time, 8), (attr, 8)]),
                    (true, 1) => pack(&[(size, 8), (size, 8), (1, 4), (dir << 8, 4)]),
                    (true, 9) => pack(&[(attr, 4), (0, 4)]),
                    _ => fail!(87, 0),
                };
                put!(if name.ends_with("Ex") { a[2] } else { a[1] }, &b);
                1
            }
            "SetFileInformationByHandle" => {
                let Some(Obj::File(id) | Obj::Dir(id)) = obj!(a[0]) else { fail!(6, 0) };
                match a[1] & 0xFFFF_FFFF {
                    4 | 21 if self.m(t)?.get(a[2], 1)?[0] & 1 != 0 => {
                        let d = w.files.parent(id);
                        or!(w.files.remove(id), 0);
                        self.orphans.push(id);
                        self.stirred(w, d, 3);
                    }
                    6 => {
                        let n = self.m(t)?.u64(a[2])?;
                        or!(w.files.resize(id, n), 0);
                        self.changed(w, id);
                    }
                    _ => {}
                }
                1
            }
            "FindFirstFileW" | "FindFirstFileExW" | "FindNextFileW" => {
                let next = name == "FindNextFileW";
                let data = if name == "FindFirstFileExW" { a[2] } else { a[1] };
                let h = if next {
                    a[0]
                } else {
                    let p = unix!(a[0]);
                    let cwd = self.p(t)?.cwd;
                    let (dir, pat) = p.rsplit_once('/').unwrap_or(("", &p));
                    let Ok(d) = Self::walk(w, cwd, if dir.is_empty() { "/" } else { dir }, true, 0) else { fail!(3, BAD) };
                    // `*.*` è tutto, anche i nomi senza punto; `nome.*` prende anche `nome`.
                    let pat = if pat == "*.*" { "*" } else { pat };
                    let mut list: Vec<(String, u64, u64)> = w.files.list(d).into_iter().filter(|e| glob(pat, &e.0) || pat.strip_suffix(".*").is_some_and(|p| glob(p, &e.0))).map(|e| (e.0, e.1, 0)).collect();
                    if d == w.files.root() {
                        // Le cartelle che servono solo alle app Linux.
                        list.retain(|e| !["bin", "dev", "etc", "lib", "lib64", "proc", "run", "sbin", "sys", "usr", "var"].contains(&&*e.0));
                    } else if pat == "*" {
                        list.splice(0..0, [(".".into(), d, 0), ("..".into(), w.files.parent(d), 0)]);
                    }
                    if list.is_empty() {
                        fail!(2, BAD);
                    }
                    let h = handle(or!(self.add(t, Obj::Dir(d), 0).map_err(|_| EMFILE), BAD));
                    self.open_of(t, fd(h))?.borrow_mut().list = list;
                    h
                };
                let Ok(o) = self.open_of(t, fd(h)) else { fail!(6, 0) };
                let found = {
                    let mut o = o.borrow_mut();
                    let e = o.list.get(o.pos as usize).cloned();
                    o.pos += 1;
                    e
                };
                let Some((n, id, _)) = found else { fail!(18, 0) };
                let (attr, time, size) = info(w, id);
                let mut b = pack(&[(attr, 4), (time, 8), (time, 8), (time, 8), (size >> 32, 4), (size, 4), (0, 8)]);
                b.extend(wide(&n));
                b.resize(592, 0);
                put!(data, &b);
                if next { 1 } else { h }
            }
            "DeleteFileW" | "RemoveDirectoryW" => {
                let p = unix!(a[0]);
                let cwd = self.p(t)?.cwd;
                let id = or!(Self::sought(w, cwd, &p, false), 0);
                let dir = w.files.stat(id).is_some_and(|s| s.what == What::Dir);
                if dir != (name == "RemoveDirectoryW") {
                    fail!(5, 0);
                }
                let d = w.files.parent(id);
                or!(w.files.remove(id), 0);
                self.orphans.push(id);
                self.stirred(w, d, 3);
                1
            }
            "CreateDirectoryW" => {
                let p = unix!(a[0]);
                let cwd = self.p(t)?.cwd;
                if Self::walk(w, cwd, &p, true, 0).is_ok() {
                    fail!(183, 0);
                }
                let (d, n) = or!(Self::spot(w, cwd, &p), 0);
                or!(w.files.create(d, &n, What::Dir), 0);
                self.stirred(w, d, 3);
                1
            }
            // Al prossimo avvio del computer (`MOVEFILE_DELAY_UNTIL_REBOOT`): qui i file in uso non bloccano, si fa subito.
            "MoveFileExW" if a[1] == 0 => {
                if a[2] & 4 == 0 { fail!(87, 0); }
                let (p, cwd) = (unix!(a[0]), self.p(t)?.cwd);
                if let Ok(id) = Self::sought(w, cwd, &p, false) {
                    if w.files.remove(id).is_ok() { self.orphans.push(id); }
                }
                1
            }
            "MoveFileExW" | "MoveFileW" => {
                let (from, to) = (unix!(a[0]), unix!(a[1]));
                let cwd = self.p(t)?.cwd;
                let id = or!(Self::sought(w, cwd, &from, false), 0);
                let (d, n) = or!(Self::spot(w, cwd, &to), 0);
                if let Some(old) = w.files.child(d, &n).filter(|&o| o != id) {
                    if name == "MoveFileW" || a[2] & 5 == 0 {
                        fail!(183, 0);
                    }
                    or!(w.files.remove(old), 0);
                    self.orphans.push(old);
                }
                let from = w.files.parent(id);
                or!(w.files.rename(id, d, &n), 0);
                self.moved(w, id, d, &n);
                self.stirred(w, from, 3);
                self.stirred(w, d, 3);
                1
            }

            // ---- Percorsi, ambiente, moduli ----
            "GetCurrentDirectoryW" => {
                let cwd = self.p(t)?.cwd;
                wput!(a[1], a[0], to_win(&Self::full(w, cwd)))
            }
            "SetCurrentDirectoryW" => {
                let p = unix!(a[0]);
                let cwd = self.p(t)?.cwd;
                let d = or!(Self::walk(w, cwd, &p, true, 0), 0);
                if w.files.stat(d).is_none_or(|s| s.what != What::Dir) {
                    fail!(267, 0);
                }
                self.p(t)?.cwd = d;
                1
            }
            "GetFullPathNameW" => {
                let s = to_win(&unix!(a[0]));
                let n = wput!(a[2], a[1], s);
                if a[3] != 0 && n < a[1] & 0xFFFF_FFFF {
                    let last = s.rsplit_once('\\').map_or(0, |(d, _)| d.encode_utf16().count() as u64 + 1);
                    putp!(a[3], a[2] + 2 * last);
                }
                n
            }
            "PathIsRelativeA" | "PathIsRelativeW" => {
                let s = if name.ends_with('W') { wstr!(a[0]).into_bytes() } else { self.m(t)?.cstr(a[0], 4096)? };
                !(matches!(s.first(), Some(b'\\' | b'/')) || s.get(1) == Some(&b':')) as u64
            }
            "GetFinalPathNameByHandleW" => {
                let Some(Obj::File(id) | Obj::Dir(id)) = obj!(a[0]) else { fail!(6, 0) };
                wput!(a[1], a[2], format!("\\\\?\\{}", to_win(&Self::full(w, id))))
            }
            "GetModuleFileNameW" => {
                let sys = win.system.iter().find(|d| d.1 == a[0]).map(|d| format!("C:\\Windows\\System32\\{}", d.0));
                wput!(a[1], a[2], sys.unwrap_or_else(|| win.modules.iter().find(|m| m.base == a[0]).map_or(&win.exe, |m| &m.path).clone()))
            }
            "GetTempPathW" => wput!(a[1], a[0], String::from("C:\\tmp\\")),
            "GetLongPathNameW" => wput!(a[1], a[2], to_win(&unix!(a[0]))),
            "GetWindowsDirectoryW" => wput!(a[0], a[1], String::from("C:\\Windows")),
            "GetSystemDirectoryW" => wput!(a[0], a[1], String::from("C:\\Windows\\System32")),
            "GetSystemDirectoryA" => {
                let b = b"C:\\Windows\\System32\0";
                if a[1] as u32 as usize >= b.len() {
                    put!(a[0], b);
                }
                b.len() as u64 - 1
            }
            "GetUserProfileDirectoryW" => {
                let home = win.env.iter().find(|e| e.0 == "USERPROFILE").map_or(String::new(), |e| e.1.clone());
                let cap = self.m(t)?.u32(a[2])? as u64;
                put32!(a[2], home.encode_utf16().count() + 1);
                let n = wput!(a[1], cap, home);
                if n >= cap {
                    fail!(122, 0);
                }
                1
            }
            "GetComputerNameExW" => {
                let cap = self.m(t)?.u32(a[2])? as u64;
                let n = wput!(a[1], cap, String::from("haiku"));
                put32!(a[2], n);
                (n < cap) as u64
            }
            "GetCommandLineW" => win.cmd,
            "GetCommandLineA" => {
                if win.cmd_a == 0 {
                    let mut s = wstr!(win.cmd).into_bytes();
                    s.push(0);
                    win.cmd_a = win.alloc(self.m(t)?, s.len() as u64, false).ok_or(Halt::E(ENOMEM))?;
                    put!(win.cmd_a, &s);
                }
                win.cmd_a
            }
            "GetEnvironmentStringsW" => win.envs,
            "GetEnvironmentVariableW" => {
                let k = wstr!(a[0]);
                let Some(v) = win.env.iter().find(|e| e.0.eq_ignore_ascii_case(&k)).map(|e| e.1.clone()) else { fail!(203, 0) };
                put32!(last, 0);
                wput!(a[1], a[2], v)
            }
            "SetEnvironmentVariableW" => {
                let k = wstr!(a[0]);
                win.env.retain(|e| !e.0.eq_ignore_ascii_case(&k));
                if a[1] != 0 {
                    if win.env.iter().map(|e| e.0.len() + e.1.len()).sum::<usize>() > 1 << 20 {
                        fail!(8, 0);
                    }
                    win.env.push((k, wstr!(a[1])));
                }
                1
            }
            "GetModuleHandleW" | "GetModuleHandleA" => {
                if a[0] == 0 {
                    return Ok(win.base);
                }
                let n = if name.ends_with('W') { wstr!(a[0]) } else { String::from_utf8_lossy(&self.m(t)?.cstr(a[0], 4096)?).into_owned() };
                match win.handle(w, self.m(t)?, &n) {
                    Some(h) => h,
                    None => fail!(126, 0),
                }
            }
            // Di chi è un indirizzo (4), o una libreria per nome.
            "GetModuleHandleExW" => {
                let h = match a[1] {
                    0 => Some(win.base),
                    p if a[0] & 4 != 0 => win.modules.iter().find(|m| (m.base..m.base + m.len).contains(&p)).map(|m| m.base),
                    p => {
                        let n = wstr!(p);
                        win.handle(w, self.m(t)?, &n)
                    }
                };
                putp!(a[2], h.unwrap_or(0));
                if h.is_none() {
                    fail!(126, 0);
                }
                1
            }
            // `LoadLibrary` (`apps/hcrt`): nome, modo, e dove scrivere quante librerie nuove ci sono, con base e avvio di ognuna.
            // Senza nome: quella a `modo` non è partita, e chi la richiede non deve trovarla.
            "HaikuLoad" => {
                if a[0] == 0 {
                    win.modules.iter_mut().filter(|m| m.base == a[1]).for_each(|m| (m.name, m.path) = Default::default());
                    return Ok(0);
                }
                let (n, cwd, had, mut order) = (wstr!(a[0]), self.p(t)?.cwd, win.tls.len(), Vec::new());
                let (mem, at) = (self.m(t)?, win.stubs);
                mem.protect(at, STUBS, R | W)?;
                let r = win.load(w, mem, cwd, &n, a[1] & 0x62 != 0, &mut order);
                mem.protect(at, STUBS, R | X)?;
                let h = match r {
                    Ok(h) => h,
                    Err(e) => fail!(e, 0),
                };
                // I thread che ci sono già non hanno ancora i dati per thread delle librerie nuove.
                for i in had..win.tls.len() {
                    for gs in self.tasks.iter().filter(|x| x.pid == pid).map(|x| x.cpu.gs).collect::<Vec<_>>() {
                        let mem = self.m(t)?;
                        let (_, n, zeros) = win.tls[i];
                        let len = mem::up((n + zeros).max(1)).ok_or(ENOMEM)?;
                        let to = mem.free(len, mem.top)?;
                        mem.map(to, len, R | W)?;
                        win.tls_fill(mem, gs, i, to)?;
                    }
                }
                let mut b = pack(&[(order.len() as u64, p as usize)]);
                b.extend(win.starts(&order));
                put!(a[2], &b);
                h
            }
            "FreeLibrary" => {
                win.free_lib(self.m(t)?, a[0]);
                1
            }
            // Cartelle in più dove cercare le librerie.
            "SetDllDirectoryW" | "AddDllDirectory" => {
                if a[0] != 0 {
                    let path = unix!(a[0]);
                    match Self::walk(w, self.p(t)?.cwd, &path, true, 0) {
                        Ok(d) if win.dirs.contains(&d) => {}
                        Ok(d) if win.dirs.len() < 64 => win.dirs.push(d),
                        _ => fail!(2, 0),
                    }
                }
                1
            }
            "GetProcAddress" => {
                // Un indirizzo piccolo è un numero (ordinale), non un nome.
                let n = match win.system.iter().find(|d| d.1 == a[0]) {
                    _ if a[1] >= LOW => String::from_utf8_lossy(&self.m(t)?.cstr(a[1], 256)?).into_owned(),
                    Some(d) => match pe::by_number(&d.0, a[1]) {
                        Some(n) => n.into(),
                        None => fail!(127, 0),
                    },
                    None => String::new(),
                };
                // Queste `kernel32` non le ha, stanno solo in `api-ms-win-core-synch`: c'è chi (VLC) se le trova prende una strada che
                // su Windows nessuno ha mai provato.
                if matches!(n.as_str(), "WaitOnAddress" | "WakeByAddressSingle" | "WakeByAddressAll") && win.system.iter().any(|d| d.1 == a[0] && d.0.starts_with("kernel32")) {
                    fail!(127, 0);
                }
                let (mem, at) = (self.m(t)?, win.stubs);
                mem.protect(at, STUBS, R | W)?;
                let it = win.modules.iter().position(|m| m.base == a[0] && m.base != win.base);
                let gui = it.is_some_and(|m| win.modules[m].name == "huser.dll");
                let r = match it {
                    Some(m) if n.is_empty() && gui => pe::by_number("comctl32", a[1]).map_or(Ok(None), |n| win.export(w, mem, m, n, 0, 0)),
                    // Le nostre due librerie si dividono quelle di Windows: se non ce l'ha una si guarda nell'altra.
                    Some(m) if !gui || matches!(win.export(w, mem, m, &n, a[1], 0), Ok(Some(_))) => win.export(w, mem, m, &n, a[1], 0),
                    _ if n.is_empty() => Ok(None),
                    _ if NAMES.binary_search(&n.as_str()).is_ok() => win.stub(mem, &n).map(Some),
                    _ => match win.modules.iter().position(|m| m.name == "hcrt.dll").map_or(Ok(None), |m| win.export(w, mem, m, &format!("k_{n}"), 0, 0)) {
                        // Le finestre, se ci sono; e quello che offre il programma stesso.
                        Ok(None) => match win.modules.iter().position(|m| m.name == "huser.dll").map_or(Ok(None), |m| win.export(w, mem, m, &n, 0, 0)) {
                            Ok(None) => win.export(w, mem, 0, &n, a[1], 0),
                            r => r,
                        },
                        r => r,
                    },
                };
                mem.protect(at, STUBS, R | X)?;
                match or!(r, 0) {
                    Some(f) => f,
                    None => fail!(127, 0),
                }
            }
            "GetStartupInfoW" => {
                let n = if p == 4 { 68 } else { 104 };
                let mut b = vec![0; n];
                b[0] = n as u8;
                put!(a[0], &b);
                0
            }

            // ---- Ora, caso, sistema ----
            "GetSystemTimeAsFileTime" | "GetSystemTimePreciseAsFileTime" => {
                put64!(a[0], filetime(w.real + (w.mono)()));
                0
            }
            // L'ora del layer è quella universale: `TIME_ZONE_INFORMATION` coi soli nomi.
            "GetTimeZoneInformation" => {
                let mut b = vec![0; 172];
                for at in [4, 88] {
                    b[at..at + 8].copy_from_slice(&wide("UTC"));
                }
                put!(a[0], &b);
                0
            }
            "QueryPerformanceCounter" => {
                put64!(a[0], (w.mono)() / 100);
                1
            }
            // Controller di gioco: 1167 è `ERROR_DEVICE_NOT_CONNECTED`.
            "XInputGetState" | "XInputGetStateEx" => match self.pads.state(a[0] & 0xFFFF_FFFF, name.ends_with("Ex")) {
                Some(b) => {
                    put!(a[1], &b);
                    0
                }
                None => 1167,
            },
            "XInputGetCapabilities" => match self.pads.caps(a[0] & 0xFFFF_FFFF) {
                Some(b) => {
                    put!(a[2], &b);
                    0
                }
                None => 1167,
            },
            "XInputSetState" => {
                let b = self.m(t)?.get(a[1], 4)?;
                if self.pads.shake(a[0] & 0xFFFF_FFFF, le(&b, 0, 2) as u16, le(&b, 2, 2) as u16) { 0 } else { 1167 }
            }
            "XInputGetBatteryInformation" => match self.pads.caps(a[0] & 0xFFFF_FFFF) {
                // Col filo, carico.
                Some(_) => {
                    put!(a[2], &[1, 3]);
                    0
                }
                None => 1167,
            },
            "XInputGetKeystroke" => {
                // 255 è «chiunque». 4306: nessun tasto nuovo.
                let who = a[0] & 0xFF;
                let mut r = 1167;
                for k in if who == 255 { 0..4 } else { who..who + 1 } {
                    match self.pads.stroke(k) {
                        Some(Some((code, down))) => {
                            put!(a[2], &pack(&[(code as u64, 2), (0, 2), (if down { 1 } else { 2 }, 2), (k, 1), (0, 1)]));
                            return Ok(0);
                        }
                        Some(None) => r = 4306,
                        None => {}
                    }
                }
                r
            }
            "XInputEnable" => 0,
            // Gli stessi, per i programmi più vecchi. 167: staccato.
            "joyGetNumDevs" => 16,
            "joyGetPos" => match self.pads.joy(a[0]) {
                Some(j) => {
                    put!(a[1], &pack(&[(j[0] as u64, 4), (j[1] as u64, 4), (j[2] as u64, 4), (j[6] as u64 & 15, 4)]));
                    0
                }
                None => 167,
            },
            "joyGetPosEx" => match self.pads.joy(a[0]) {
                Some(j) => {
                    let v = j[..6].iter().chain([&j[6], &j[6].count_ones(), &j[7], &0, &0]).flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>();
                    put!(a[1] + 8, &v);
                    0
                }
                None => 167,
            },
            "joyGetDevCapsA" | "joyGetDevCapsW" => match self.pads.joy(a[0]) {
                Some(_) => {
                    let wide = name.ends_with('W') as usize + 1;
                    let mut b = pack(&[(0x045E, 2), (0x028E, 2)]);
                    haiku_gamepad::evdev::NAME.bytes().for_each(|c| b.extend(&[c, 0][..wide]));
                    b.resize(4 + 32 * wide, 0);
                    // Da dove a dove va ogni asse, 10 pulsanti, ogni quanto si legge; e che cosa c'è: Z, R, U, croce.
                    let m = 65535;
                    b.extend(pack(&[0, m, 0, m, 0, m, 10, 10, 1000, 0, m, 0, m, 0, 0, 0x37, 6, 5, 32].map(|v| (v, 4))));
                    b.resize(b.len() + (32 + 260) * wide, 0);
                    b.truncate(a[2] as u32 as usize);
                    put!(a[1], &b);
                    0
                }
                None => 167,
            },
            "GetTickCount" | "GetTickCount64" => (w.mono)() / 1_000_000,
            "ProcessPrng" | "BCryptGenRandom" | "SystemFunction036" => {
                let bcrypt = name == "BCryptGenRandom";
                let (at, n) = if bcrypt { (a[1], a[2] & 0xFFFF_FFFF) } else { (a[0], a[1]) };
                for o in (0..n).step_by(8) {
                    let v = (w.random)().to_le_bytes();
                    put!(at + o, &v[..(n - o).min(8) as usize]);
                }
                !bcrypt as u64
            }
            "GetProcessAffinityMask" => {
                let m = (1u64 << w.cores.min(63)) - 1;
                putp!(a[1], m);
                putp!(a[2], m);
                1
            }
            "RtlGetCurrentPeb" => win.peb,
            "RtlGetVersion" | "GetVersionExW" => {
                let size = self.m(t)?.u32(a[0])?;
                put!(a[0].wrapping_add(4), &pack(&[(10, 4), (0, 4), (BUILD, 4), (2, 4)]));
                // Nessun Service Pack; `VER_SUITE_SINGLEUSERTS`, `VER_NT_WORKSTATION`.
                if size >= 276 { put!(a[0].wrapping_add(20), &[0; 256]); }
                if size >= 284 { put!(a[0].wrapping_add(276), &pack(&[(0, 4), (0x100, 2), (1, 2)])); }
                (name != "RtlGetVersion") as u64
            }
            "GetSystemInfo" | "GetNativeSystemInfo" => {
                // A 32 bit si vede un Pentium, tranne a chiedere del computer vero.
                let (q, end, m) = if p == 4 { (4, x86::TOP - 1, (1u64 << w.cores.min(31)) - 1) } else { (8, HIGH - LOW, 1) };
                let (cpu, kind) = if p == 4 && name == "GetSystemInfo" { (0, 586) } else { (9, 8664) };
                put!(a[0], &pack(&[(cpu, 4), (PAGE, 4), (LOW, q), (end, q), (m, q), (w.cores as u64, 4), (kind, 4), (LOW, 4), (6, 4)]));
                0
            }
            "GetErrorMode" | "SetErrorMode" | "WerGetFlags" | "WerSetFlags" | "timeBeginPeriod" | "timeEndPeriod" | "IsDebuggerPresent" | "CreateWaitableTimerExW" | "GetThreadPriority" | "IsDBCSLeadByteEx" | "IsDBCSLeadByte" => 0,
            "IsProcessorFeaturePresent" => matches!(a[0] as u32, 6 | 10 | 12) as u64,
            "EncodePointer" | "DecodePointer" => a[0],
            "InitializeSListHead" => {
                put!(a[0], &[0; 16][..2 * p as usize]);
                0
            }

            // ---- Testo ----
            // Il testo di un errore di sistema: il resto lo fa `FormatMessage` in `apps/hcrt`.
            "HaikuMessage" => {
                let Some(m) = MESSAGES.iter().find(|m| m.0 == a[0] as u32) else { fail!(317, 0) };
                wput!(a[1], a[2], format!("{}\r\n", m.1))
            }
            "GlobalMemoryStatusEx" => {
                let (all, page) = ((w.ram_mb as u64) << 20, self.max_pages as u64 * PAGE);
                put!(a[0], &pack(&[(64, 4), (50, 4), (all, 8), (page.min(all), 8), (all, 8), (page.min(all), 8), (if p == 4 { x86::TOP } else { 1 << 47 }, 8), (if p == 4 { x86::TOP / 2 } else { 1 << 46 }, 8), (0, 8)]));
                1
            }
            "GetCPInfo" => {
                put!(a[1], &pack(&[(if matches!(a[0] as u32, 1252 | 28591 | 20127) { 1 } else { 4 }, 4), (0x3F, 4), (0, 8), (0, 4)]));
                1
            }
            "IsValidCodePage" => matches!(a[0] as u32, 65001 | 1252 | 28591 | 20127) as u64,
            "GetStringTypeW" => {
                // `CT_CTYPE1`: maiuscola 1, minuscola 2, cifra 4, spazio 8, punteggiatura 16, controllo 32, bianco 64, esadecimale 128, lettera 256.
                let s = if a[2] as i32 >= 0 { bytes!(a[1], a[2] & 0x7FFF_FFFF) } else { vec![] };
                let s = if s.is_empty() { wide(&wstr!(a[1])) } else { bytes!(a[1], s.len() as u64 * 2) };
                let out: Vec<u8> = s.chunks_exact(2).flat_map(|c| {
                    let c = char::from_u32(u16::from_le_bytes([c[0], c[1]]) as u32).unwrap_or(' ');
                    let bits = [c.is_uppercase(), c.is_lowercase(), c.is_ascii_digit(), c.is_whitespace(), c.is_ascii_punctuation(), c.is_control(), c == ' ' || c == '\t', c.is_ascii_hexdigit(), c.is_alphabetic()];
                    bits.iter().enumerate().fold(0u16, |a, (i, &b)| a | (b as u16) << i).to_le_bytes()
                }).collect();
                put!(a[3], &out);
                1
            }
            "LCMapStringW" | "LCMapStringEx" => {
                let n = a[3] as i32;
                let mut s = if n < 0 { wide(&wstr!(a[2])) } else { bytes!(a[2], n as u64 * 2) };
                for c in s.chunks_exact_mut(2) {
                    let x = char::from_u32(u16::from_le_bytes([c[0], c[1]]) as u32).unwrap_or('\0');
                    // Un carattere per uno: chi ne diventerebbe due (`ß`) resta com'è.
                    let y = match a[1] & 0x300 { 0x100 => one(x.to_lowercase()), 0x200 => one(x.to_uppercase()), _ => None };
                    if let Some(y) = y.filter(|&y| x != '\0' && (y as u32) < 0x1_0000) {
                        c.copy_from_slice(&(y as u16).to_le_bytes());
                    }
                }
                let len = s.len() as u64 / 2;
                if a[5] as u32 != 0 {
                    if (a[5] as u32 as u64) < len {
                        fail!(122, 0);
                    }
                    put!(a[4], &s);
                }
                len
            }
            "lstrlenW" => wstr!(a[0]).encode_utf16().count() as u64,
            "CompareStringOrdinal" | "CompareStringW" => {
                let i = if name == "CompareStringW" { 2 } else { 0 };
                let fold = if name == "CompareStringW" { a[1] & 1 != 0 } else { a[4] & 1 != 0 };
                let mut s = [String::new(), String::new()];
                for (k, s) in s.iter_mut().enumerate() {
                    let (at, n) = (a[i + 2 * k], a[i + 2 * k + 1] as i32);
                    *s = if n < 0 { wstr!(at) } else { utf16(&bytes!(at, n as u64 * 2)) };
                    if fold {
                        *s = s.to_uppercase();
                    }
                }
                (s[0].encode_utf16().cmp(s[1].encode_utf16()) as i64 + 2) as u64
            }
            _ => {
                self.say(pid, &format!("usa «{name}», una funzione di Windows che HaikuOS non ha ancora"));
                self.end(pid, 127 << 8);
                return Err(Halt::Gone);
            }
        })
    }
}
