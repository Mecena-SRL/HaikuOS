//! La CPU delle prove: un processo Linux vero per ogni spazio, guidato con `ptrace`. Il programma gira
//! davvero sul processore, ma ogni sua `syscall` si ferma da noi (`PTRACE_SYSEMU`) e non arriva mai a Linux.
use haiku_cushion::files::{Files, Stat, Tree, What};
use haiku_cushion::mem::{Page, R, W, X};
use haiku_cushion::net::Net;
use haiku_cushion::{Cpu, Machine, Session, Trap, World, CODE32, CS, ENOENT, RAX, RIP};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::{FileExt, MetadataExt, PermissionsExt};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Instant;

/// Le pagine stanno in un file di memoria, così il processo guidato può vedere le stesse.
struct Pages;
static POOL: Mutex<(i32, usize, usize, usize)> = Mutex::new((0, 0, 0, 0));
const POOL_LEN: usize = 8 << 30;
#[global_allocator]
static ALLOC: Pages = Pages;

unsafe impl GlobalAlloc for Pages {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if l.align() != 4096 {
            return System.alloc(l);
        }
        let mut p = POOL.lock().unwrap();
        if p.1 == 0 {
            p.0 = libc::memfd_create(c"pagine".as_ptr(), 0);
            assert_eq!(libc::ftruncate(p.0, POOL_LEN as i64), 0);
            p.1 = libc::mmap(std::ptr::null_mut(), POOL_LEN, 3, libc::MAP_SHARED | libc::MAP_NORESERVE, p.0, 0) as usize;
        }
        if p.3 != 0 {
            let a = p.3;
            p.3 = *(a as *const usize);
            return a as *mut u8;
        }
        p.2 += 4096;
        assert!(p.2 <= POOL_LEN);
        (p.1 + p.2 - 4096) as *mut u8
    }
    unsafe fn dealloc(&self, a: *mut u8, l: Layout) {
        if l.align() != 4096 {
            return System.dealloc(a, l);
        }
        let mut p = POOL.lock().unwrap();
        *(a as *mut usize) = p.3;
        p.3 = a as usize;
    }
}

// Fa `r13` syscall in fila (numero e sei argomenti ciascuna, da `r12`), poi si ferma; se una fallisce, si ferma lì.
std::arch::global_asm!(
    ".globl tante", "tante:", "2: test r13, r13", "jz 3f", "mov rax, [r12]", "mov rdi, [r12 + 8]", "mov rsi, [r12 + 16]", "mov rdx, [r12 + 24]", "mov r10, [r12 + 32]", "mov r8, [r12 + 40]",
    "mov r9, [r12 + 48]", "syscall", "cmp rax, -4096", "ja 3f", "add r12, 56", "dec r13", "jmp 2b", "3: int3"
);
extern "C" {
    fn tante();
}
/// Quante `mmap` in un colpo solo.
const FILA: usize = 1024;

/// `user_regs_struct` per ogni nostro registro.
const HOST: [usize; 20] = [0, 1, 2, 3, 6, 7, 8, 9, 4, 14, 13, 12, 11, 5, 10, 16, 17, 18, 19, 20];

struct Space {
    pid: i32,
    /// Permessi, e il posto nel file di memoria.
    pages: BTreeMap<u64, (u8, u64)>,
    /// `mmap` ancora da fare, e la memoria divisa dove il processo guidato le legge.
    fila: Vec<[u64; 7]>,
    tavola: *mut [u64; 7],
    /// La FPU intera di ogni thread, con quello che `Cpu` non tiene (AVX-512, che qui i programmi vedono): li distingue `fs`; 0 è quella di partenza.
    fili: Fili,
    chi: u64,
    tls: [u64; 3],
    /// Lo stesso programma in altri processi, per i thread che girano insieme.
    altri: Vec<Space>,
}
type Fili = std::rc::Rc<RefCell<BTreeMap<u64, Vec<u8>>>>;

impl Space {
    unsafe fn metti(&mut self) {
        let v = std::mem::take(&mut self.fila);
        let mut da = 0;
        while da < v.len() {
            let n = (v.len() - da).min(FILA);
            std::ptr::copy_nonoverlapping(v[da..].as_ptr(), self.tavola, n);
            let mut r = regs(self.pid);
            (r[2], r[3], r[15], r[16], r[17]) = (n as u64, self.tavola as u64, u64::MAX, tante as *const () as u64, 0x33);
            r[18] &= !0x100; // Mai un passo alla volta (`TF`), qui.
            libc::ptrace(libc::PTRACE_SETREGS, self.pid, 0, r.as_ptr());
            loop {
                libc::ptrace(libc::PTRACE_CONT, self.pid, 0, 0);
                let st = wait(self.pid);
                assert!(libc::WIFSTOPPED(st), "processo guidato morto: {st:#x}");
                if libc::WSTOPSIG(st) == libc::SIGTRAP {
                    break;
                }
            }
            r = regs(self.pid);
            da += n - r[2] as usize;
            if r[2] > 0 {
                // Linux non tiene più di 65530 zone: si ricomincia, le pagine tornano coi guasti.
                assert_eq!(r[10] as i64, -12, "mmap {:#x?}", v[da]);
                self.fila = vec![[11, 1 << 16, haiku_cushion::mem::TOP - (1 << 16), 0, 0, 0, 0]];
                self.pages.retain(|&a, _| a >= haiku_cushion::mem::TOP || v[da..].iter().any(|m| (m[1]..m[1] + m[2]).contains(&a)));
                self.metti();
            }
        }
    }
    unsafe fn new(come: Option<&Space>) -> Space {
        let tavola = libc::mmap(std::ptr::null_mut(), FILA * 56, 3, libc::MAP_SHARED | libc::MAP_ANONYMOUS, -1, 0).cast();
        let pid = libc::fork();
        if pid == 0 {
            libc::ptrace(libc::PTRACE_TRACEME, 0, 0, 0);
            // Il turno finisce ogni 5 ms.
            let t = libc::timeval { tv_sec: 0, tv_usec: 5000 };
            libc::setitimer(libc::ITIMER_REAL, &libc::itimerval { it_interval: t, it_value: t }, std::ptr::null_mut());
            libc::raise(libc::SIGSTOP);
            libc::_exit(1);
        }
        let st = wait(pid);
        assert!(libc::WIFSTOPPED(st));
        libc::ptrace(libc::PTRACE_SETOPTIONS, pid, 0, libc::PTRACE_O_TRACESYSGOOD | libc::PTRACE_O_EXITKILL);
        let mut s = Space { pid, pages: BTreeMap::new(), fila: Vec::new(), tavola, fili: Fili::default(), chi: 0, tls: [0; 3], altri: Vec::new() };
        if let Some(c) = come {
            s.fili = c.fili.clone();
            c.pages.iter().for_each(|(&va, &p)| s.pagina(va, Some(p)));
        } else {
            let mut fpu = vec![0u8; 16384];
            let mut v = libc::iovec { iov_base: fpu.as_mut_ptr().cast(), iov_len: fpu.len() };
            assert_eq!(libc::ptrace(libc::PTRACE_GETREGSET, pid, 0x202, &mut v), 0);
            fpu.truncate(v.iov_len);
            s.fili.borrow_mut().insert(0, fpu);
        }
        s
    }
    fn pagina(&mut self, va: u64, p: Option<(u8, u64)>) {
        match p {
            Some((prot, off)) => {
                assert!(prot & (W | X) != W | X, "pagina scrivibile ed eseguibile");
                self.pages.insert(va, (prot, off));
                let (l, hw) = (POOL.lock().unwrap(), (prot & (R | W | X)) as u64);
                match self.fila.last_mut() {
                    Some(m) if m[0] == 9 && m[1] + m[2] == va && m[3] == hw && m[6] + m[2] == off => m[2] += 4096,
                    _ => self.fila.push([9, va, 4096, hw, (libc::MAP_SHARED | libc::MAP_FIXED) as u64, l.0 as u64, off]),
                }
            }
            None => {
                self.pages.remove(&va);
                match self.fila.last_mut() {
                    Some(m) if m[0] == 11 && m[1] + m[2] == va => m[2] += 4096,
                    _ => self.fila.push([11, va, 4096, 0, 0, 0, 0]),
                }
            }
        }
    }
    /// Mette memoria e registri, e lo lascia andare.
    unsafe fn parti(&mut self, cpu: &mut Cpu) {
        self.metti();
        let mut r = regs(self.pid);
        let ss = r[20];
        HOST.iter().enumerate().for_each(|(i, &h)| r[h] = cpu.regs[i]);
        cpu.tidy();
        (r[15], r[17], r[20]) = (u64::MAX, if cpu.regs[CS] == CODE32 { CODE32 } else { 0x33 }, ss);
        // I segmenti del thread: Linux vuole ogni voce scomposta, e la base di chi ha un selettore.
        for (i, d) in cpu.tls.into_iter().enumerate() {
            if self.tls[i] == d {
                continue;
            }
            let base = |d: u64| (d >> 16 & 0xFF_FFFF | d >> 56 << 24) as u32;
            let bit = |n: u64| (d >> n & 1) as u32;
            let v = if d == 0 { [12 + i as u32, 0, 0, 0x28] } else { [12 + i as u32, base(d), (d & 0xFFFF | d >> 32 & 0xF_0000) as u32, bit(54) | bit(42) << 1 | (bit(41) ^ 1) << 3 | bit(55) << 4 | bit(52) << 6] };
            assert_eq!(libc::ptrace(26, self.pid, 12 + i, v.as_ptr()), 0, "set_thread_area");
            self.tls[i] = d;
        }
        for (i, base) in [cpu.fs, cpu.gs].into_iter().enumerate() {
            let sel = cpu.seg[i] as u64;
            let d = cpu.tls.get((sel as usize >> 3).wrapping_sub(12)).copied().unwrap_or(0);
            (r[21 + i], r[25 + i]) = (if sel == 0 { base } else { d >> 16 & 0xFF_FFFF | d >> 56 << 24 }, sel);
        }
        (r[23], r[24]) = (0x2B, 0x2B);
        libc::ptrace(libc::PTRACE_SETREGS, self.pid, 0, r.as_ptr());
        // I programmi Linux tengono i dati del thread in `fs`, quelli di Windows e del Mac in `gs`.
        self.chi = cpu.fs ^ cpu.gs ^ cpu.tls[0];
        let mut f = self.fili.borrow_mut();
        let pulita = f[&0].clone();
        let fpu = f.entry(self.chi).or_insert(pulita);
        let high = fpu[512] & !7;
        fpu[..832].copy_from_slice(&cpu.fpu.0);
        fpu[512] = cpu.fpu.0[512] & 7 | high;
        let v = libc::iovec { iov_base: fpu.as_mut_ptr().cast(), iov_len: fpu.len() };
        assert_eq!(libc::ptrace(libc::PTRACE_SETREGSET, self.pid, 0x202, &v), 0);
        libc::ptrace(libc::PTRACE_SYSEMU, self.pid, 0, 0);
    }
    /// Si è fermato: i registri, e perché.
    unsafe fn torna(&mut self, cpu: &mut Cpu, st: i32) -> Trap {
        assert!(libc::WIFSTOPPED(st), "processo guidato morto: {st:#x}");
        let r = regs(self.pid);
        HOST.iter().enumerate().for_each(|(i, &h)| cpu.regs[i] = r[h]);
        let (chi, mut f) = (self.chi, self.fili.borrow_mut());
        let fpu = f.get_mut(&chi).unwrap();
        let mut v = libc::iovec { iov_base: fpu.as_mut_ptr().cast(), iov_len: fpu.len() };
        cpu.seg = [r[25] as u16, r[26] as u16];
        if cpu.seg[0] == 0 {
            cpu.fs = r[21];
        }
        assert_eq!(libc::ptrace(libc::PTRACE_GETREGSET, self.pid, 0x202, &mut v), 0);
        cpu.fpu.0.copy_from_slice(&fpu[..832]);
        match libc::WSTOPSIG(st) {
            0x85 => {
                (cpu.regs[RAX], cpu.regs[RIP]) = (r[15], r[16] - 2);
                Trap::Syscall
            }
            libc::SIGALRM => Trap::Slice,
            libc::SIGSEGV => {
                let mut i: libc::siginfo_t = std::mem::zeroed();
                libc::ptrace(libc::PTRACE_GETSIGINFO, self.pid, 0, &mut i);
                let a = i.si_addr() as u64;
                if i.si_code == 0x80 {
                    return Trap::Signal(11);
                }
                // Linux non dice se era lettura o scrittura: si capisce dalla pagina.
                let have = self.pages.get(&(a & !4095)).map_or(0, |p| p.0);
                let code = a >= r[16] && a < r[16] + 15 && (a == r[16] || a % 4096 == 0);
                Trap::Page(a, if code && have & X == 0 { X } else if have & R == 0 { R } else { W })
            }
            n => Trap::Signal(n as u8),
        }
    }
}
impl Drop for Space {
    fn drop(&mut self) {
        unsafe {
            libc::kill(self.pid, libc::SIGKILL);
            wait(self.pid);
            libc::munmap(self.tavola.cast(), FILA * 56);
        }
    }
}

#[derive(Default)]
pub struct Host {
    spaces: BTreeMap<u32, Space>,
    next: u32,
    pub maps: usize,
    pub runs: usize,
}

unsafe fn regs(pid: i32) -> [u64; 27] {
    let mut r = [0u64; 27];
    assert_eq!(libc::ptrace(libc::PTRACE_GETREGS, pid, 0, r.as_mut_ptr()), 0);
    r
}

unsafe fn wait(pid: i32) -> i32 {
    let mut st = 0;
    assert_eq!(libc::waitpid(pid, &mut st, 0), pid);
    st
}

fn tsc() -> u64 {
    unsafe { std::arch::x86_64::_rdtsc() }
}

/// Cicli al secondo, misurati una volta.
fn hz() -> u64 {
    static HZ: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *HZ.get_or_init(|| {
        let (t, a) = (Instant::now(), tsc());
        std::thread::sleep(std::time::Duration::from_millis(20));
        ((tsc() - a) as u128 * 1_000_000_000 / t.elapsed().as_nanos()) as u64
    })
}

/// Nanosecondi, come li conta chi legge la pagina dell'ora.
pub fn mono() -> u64 {
    (tsc() as u128 * ((1_000_000_000u128 << 32) / hz() as u128) >> 32) as u64
}

impl Machine for Host {
    fn tsc(&self) -> Option<(u64, u64)> {
        Some((0, hz()))
    }
    fn crew(&self) -> usize {
        3
    }
    fn space(&mut self) -> Option<u32> {
        self.next += 1;
        self.spaces.insert(self.next, unsafe { Space::new(None) });
        Some(self.next)
    }
    fn drop_space(&mut self, s: u32) {
        self.spaces.remove(&s).unwrap();
    }
    fn map(&mut self, s: u32, va: u64, p: Option<(&Page, u8)>) -> bool {
        self.maps += 1;
        let s = self.spaces.get_mut(&s).unwrap();
        let p = p.map(|(p, prot)| (prot, (&*p.0 as *const _ as usize - POOL.lock().unwrap().1) as u64));
        s.altri.iter_mut().for_each(|s| s.pagina(va, p));
        s.pagina(va, p);
        true
    }
    fn run(&mut self, s: u32, cpu: &mut Cpu) -> Trap {
        self.runs += 1;
        let s = self.spaces.get_mut(&s).unwrap();
        unsafe {
            s.parti(cpu);
            let st = wait(s.pid);
            s.torna(cpu, st)
        }
    }
    /// Insieme davvero, un processo per thread. Il primo che si ferma ferma gli altri.
    fn together(&mut self, jobs: &mut [(u32, &mut Cpu, Trap)]) {
        self.runs += jobs.len();
        unsafe {
            let mut via: Vec<(i32, usize)> = Vec::new();
            for j in 0..jobs.len() {
                let k = jobs[..j].iter().filter(|x| x.0 == jobs[j].0).count();
                let s = self.spaces.get_mut(&jobs[j].0).unwrap();
                if k > s.altri.len() {
                    let n = Space::new(Some(s));
                    s.altri.push(n);
                }
                let s = if k == 0 { s } else { &mut s.altri[k - 1] };
                s.parti(jobs[j].1);
                via.push((s.pid, k));
            }
            for n in 0..via.len() {
                let mut st = 0;
                let pid = libc::waitpid(-1, &mut st, libc::__WNOTHREAD);
                let j = via.iter().position(|x| x.0 == pid).unwrap();
                if n == 0 {
                    via.iter().filter(|x| x.0 != pid).for_each(|x| { libc::kill(x.0, libc::SIGALRM); });
                }
                let s = self.spaces.get_mut(&jobs[j].0).unwrap();
                let s = if via[j].1 == 0 { s } else { &mut s.altri[via[j].1 - 1] };
                jobs[j].2 = s.torna(jobs[j].1, st);
            }
        }
    }
}

/// I file di questa macchina, letti quando servono. Quello che il programma scrive resta in memoria.
#[derive(Default)]
pub struct Real {
    pub tree: RefCell<Tree>,
    from: RefCell<BTreeMap<u64, PathBuf>>,
    /// File non ancora letti, con la grandezza.
    cold: RefCell<BTreeMap<u64, u64>>,
    gone: BTreeSet<(u64, String)>,
}

impl Real {
    pub fn new() -> Real {
        let r = Real::default();
        // `RADICE=cartella`: il programma vede quella come tutto il disco (un'app già spacchettata).
        r.from.borrow_mut().insert(0, std::env::var("RADICE").unwrap_or("/".into()).into());
        r.tree.borrow_mut().max = 3 << 30;
        r
    }
    fn warm(&self, id: u64) {
        if self.cold.borrow_mut().remove(&id).is_some() {
            let d = std::fs::read(&self.from.borrow()[&id]).unwrap_or_default();
            self.tree.borrow_mut().write(id, 0, &d).unwrap();
        }
    }
}

impl Files for Real {
    fn root(&self) -> u64 {
        0
    }
    fn parent(&self, id: u64) -> u64 {
        self.tree.borrow().parent(id)
    }
    fn child(&self, dir: u64, name: &str) -> Option<u64> {
        if let Some(i) = self.tree.borrow().child(dir, name) {
            return Some(i);
        }
        if self.gone.contains(&(dir, name.into())) || name.contains('/') {
            return None;
        }
        let p = self.from.borrow().get(&dir)?.join(name);
        let m = std::fs::symlink_metadata(&p).ok()?;
        let what = if m.is_dir() { What::Dir } else if m.is_symlink() { What::Link } else if m.is_file() { What::File } else { return None };
        let mut t = self.tree.borrow_mut();
        let i = t.create(dir, name, what).ok()?;
        t.set_exec(i, m.permissions().mode() & 0o111 != 0);
        if what == What::Link {
            t.write(i, 0, std::fs::read_link(&p).ok()?.to_str()?.as_bytes()).ok()?;
        }
        t.touch(i, m.mtime() as u64 * 1_000_000_000 + m.mtime_nsec() as u64);
        if what == What::File {
            self.cold.borrow_mut().insert(i, m.len());
        }
        self.from.borrow_mut().insert(i, p);
        Some(i)
    }
    fn name(&self, id: u64) -> String {
        self.tree.borrow().name(id)
    }
    fn stat(&self, id: u64) -> Option<Stat> {
        let mut s = self.tree.borrow().stat(id)?;
        s.size = self.cold.borrow().get(&id).copied().unwrap_or(s.size);
        Some(s)
    }
    fn list(&self, dir: u64) -> Vec<(String, u64)> {
        let p = self.from.borrow().get(&dir).cloned();
        for e in p.and_then(|p| std::fs::read_dir(p).ok()).into_iter().flatten().flatten() {
            e.file_name().to_str().and_then(|n| self.child(dir, n));
        }
        self.tree.borrow().list(dir)
    }
    fn link(&self, id: u64) -> Option<String> {
        self.tree.borrow().link(id)
    }
    fn read(&self, id: u64, off: u64, buf: &mut [u8]) -> usize {
        // Quelli enormi si leggono dal disco ogni volta.
        if self.cold.borrow().get(&id).is_some_and(|n| *n > 256 << 20) {
            return std::fs::File::open(&self.from.borrow()[&id]).and_then(|f| f.read_at(buf, off)).unwrap_or(0);
        }
        self.warm(id);
        self.tree.borrow().read(id, off, buf)
    }
    fn write(&mut self, id: u64, off: u64, data: &[u8]) -> Result<(), i64> {
        self.warm(id);
        self.tree.get_mut().write(id, off, data)
    }
    fn resize(&mut self, id: u64, len: u64) -> Result<(), i64> {
        self.warm(id);
        self.tree.get_mut().resize(id, len)
    }
    fn create(&mut self, dir: u64, name: &str, what: What) -> Result<u64, i64> {
        self.child(dir, name);
        self.tree.get_mut().create(dir, name, what)
    }
    fn remove(&mut self, id: u64) -> Result<(), i64> {
        self.list(id);
        self.warm(id);
        self.gone.insert((self.parent(id), self.name(id)));
        self.tree.get_mut().remove(id)
    }
    fn rename(&mut self, id: u64, dir: u64, name: &str) -> Result<(), i64> {
        self.gone.insert((self.parent(id), self.name(id)));
        self.tree.get_mut().rename(id, dir, name)
    }
    fn set_exec(&mut self, id: u64, on: bool) {
        self.tree.get_mut().set_exec(id, on)
    }
    fn touch(&mut self, id: u64, ns: u64) {
        self.tree.get_mut().touch(id, ns)
    }
}

/// Rete di prova: ogni indirizzo porta al server `port` di questa macchina; il solo nome che esiste è `prova.test`.
/// Con `port` 0 è la rete vera, per le prove che si lanciano a mano; lì `github.prova` è il GitHub finto
/// (`x86/scripts/github-finto.py`), alla porta $GITHUB_FINTO di questa macchina. Se la rete ha un proxy ($https_proxy) si passa
/// di lì: i nomi li sa lui, e qui hanno un indirizzo inventato (198.18.0.0/16, RFC 2544).
#[derive(Default)]
pub struct Wire {
    port: u16,
    nomi: RefCell<Vec<String>>,
    c: RefCell<BTreeMap<u32, TcpStream>>,
    next: Cell<u32>,
}

/// Un indirizzo che in rete non c'è (RFC 5737).
const PROVA: std::net::Ipv4Addr = std::net::Ipv4Addr::new(192, 0, 2, 1);

impl Wire {
    pub fn new(port: u16) -> Wire {
        Wire { port, ..Wire::default() }
    }
    fn proxy(&self) -> Option<String> {
        let p = std::env::var("https_proxy").ok().filter(|_| self.port == 0)?;
        Some(p.trim_start_matches("http://").trim_end_matches('/').to_string())
    }
    fn dal_proxy(&self, via: &str, to: SocketAddr) -> std::io::Result<TcpStream> {
        let nome = match to.ip() { IpAddr::V4(a) if a.octets()[..2] == [198, 18] => self.nomi.borrow()[u16::from_be_bytes([a.octets()[2], a.octets()[3]]) as usize].clone(), a => a.to_string() };
        let mut c = TcpStream::connect(via)?;
        c.write_all(format!("CONNECT {nome}:{p} HTTP/1.1\r\nHost: {nome}:{p}\r\n\r\n", p = to.port()).as_bytes())?;
        let (mut r, mut b) = (Vec::new(), [0]);
        while !r.ends_with(b"\r\n\r\n") {
            c.read_exact(&mut b)?;
            r.push(b[0]);
        }
        c.set_nonblocking(true)?;
        if r.get(9..12) == Some(b"200") { Ok(c) } else { Err(std::io::ErrorKind::ConnectionRefused.into()) }
    }
}

impl Net for Wire {
    fn connect(&self, to: SocketAddr) -> Result<u32, i64> {
        if let Some(via) = self.proxy().filter(|_| to.ip() != PROVA) {
            let s = self.dal_proxy(&via, to).map_err(|_| 111)?;
            self.next.set(self.next.get() + 1);
            self.c.borrow_mut().insert(self.next.get(), s);
            return Ok(self.next.get());
        }
        let (port, ip) = match to {
            SocketAddr::V4(a) if self.port == 0 && *a.ip() == PROVA => (std::env::var("GITHUB_FINTO").map_or(1, |p| p.parse().unwrap()), [127, 0, 0, 1]),
            SocketAddr::V4(a) if self.port == 0 => (a.port(), a.ip().octets()),
            _ => (if to.port() == 80 { self.port } else { 1 }, [127, 0, 0, 1]),
        };
        // SAFETY: socket nuovo, dato subito a `TcpStream`; indirizzo valido per la durata della chiamata.
        let s = unsafe {
            let fd = libc::socket(libc::AF_INET, libc::SOCK_STREAM | libc::SOCK_NONBLOCK, 0);
            let a = libc::sockaddr_in { sin_family: 2, sin_port: port.to_be(), sin_addr: libc::in_addr { s_addr: u32::from_ne_bytes(ip) }, sin_zero: [0; 8] };
            libc::connect(fd, (&a as *const libc::sockaddr_in).cast(), 16);
            TcpStream::from_raw_fd(fd)
        };
        self.next.set(self.next.get() + 1);
        self.c.borrow_mut().insert(self.next.get(), s);
        Ok(self.next.get())
    }
    fn ready(&self, c: u32) -> u64 {
        let mut p = libc::pollfd { fd: self.c.borrow()[&c].as_raw_fd(), events: 0x2005, revents: 0 };
        // SAFETY: una sola voce, viva.
        unsafe { libc::poll(&mut p, 1, 0) };
        p.revents as u64
    }
    fn recv(&self, c: u32, b: &mut [u8]) -> Option<usize> {
        match (&self.c.borrow()[&c]).read(b) {
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => None,
            r => Some(r.unwrap_or(0)),
        }
    }
    fn send(&self, c: u32, b: &[u8]) -> Option<usize> {
        (&self.c.borrow()[&c]).write(b).ok()
    }
    fn shut(&self, c: u32) {
        let _ = self.c.borrow()[&c].shutdown(std::net::Shutdown::Write);
    }
    fn close(&self, c: u32) {
        self.c.borrow_mut().remove(&c).expect("chiusa due volte");
    }
    fn resolve(&self, name: &str, v6: bool) -> Option<Vec<IpAddr>> {
        if self.port == 0 {
            if name == "github.prova" {
                return Some(if v6 { vec![] } else { vec![PROVA.into()] });
            }
            if self.proxy().is_some() {
                let mut n = self.nomi.borrow_mut();
                let k = n.iter().position(|x| x == name).unwrap_or_else(|| { n.push(name.into()); n.len() - 1 }) as u16;
                return Some(if v6 { vec![] } else { vec![[198, 18, (k >> 8) as u8, k as u8].into()] });
            }
            use std::net::ToSocketAddrs;
            return Some((name, 80).to_socket_addrs().ok()?.map(|a| a.ip()).filter(|a| a.is_ipv6() == v6).collect());
        }
        Some(if name == "prova.test" && !v6 { vec![[10, 1, 2, 3].into()] } else { vec![] })
    }
}

pub struct Done {
    pub out: String,
    pub err: String,
    pub code: i32,
    pub missing: String,
    pub ms: u128,
}

/// Avvia e segue un programma fino alla fine; `input` è quello che legge.
pub fn run(files: &mut dyn Files, cwd: &str, args: &[&str], input: &str, tty: Option<(u16, u16)>, mut each: impl FnMut(&mut Session)) -> Done {
    run_net(files, cwd, args, input, tty, None, |s, _| each(s))
}

pub fn run_net(files: &mut dyn Files, cwd: &str, args: &[&str], input: &str, tty: Option<(u16, u16)>, net: Option<&dyn Net>, mut each: impl FnMut(&mut Session, &mut World)) -> Done {
    let t0 = Instant::now();
    let limit = std::env::var("LIMITE").map_or(60, |l| l.parse().unwrap());
    let real = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos() as u64 - mono();
    let mut x = 0x9E37_79B9_7F4A_7C15u64 ^ real;
    let mut random = move || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    let at = cwd.split('/').filter(|p| !p.is_empty()).try_fold(0, |d, p| files.child(d, p)).expect("cartella di partenza");
    let mut w = World { files, mono: &mono, real, random: &mut random, cores: 2, ram_mb: 1024, net, audio: std::env::var_os("SUONO").is_some().then_some(&nastro) };
    let mut m = Host::default();
    let env = env().iter().map(|(k, v)| format!("{k}={v}").into_bytes()).collect();
    let path = if args[0].contains('/') { args[0].to_string() } else { format!("/usr/bin/{}", args[0]) };
    let mut s = match Session::start(&mut m, &mut w, &path, args.iter().map(|a| a.as_bytes().to_vec()).collect(), env, at, tty) {
        Ok(s) => s,
        Err(e) => return Done { out: String::new(), err: format!("non parte: {e}"), code: if e == ENOENT { 127 } else { 126 }, missing: String::new(), ms: 0 },
    };
    s.limit(std::env::var("PAGINE").map_or(1 << 18, |p| p.parse().unwrap()));
    s.screen.size = (1280, 800);
    if std::env::var_os("ADMIN").is_some() {
        s.admin();
    }
    if tty.is_some() {
        s.type_in(input.as_bytes());
    } else {
        s.feed(input.into());
    }
    while s.code.is_none() {
        if !s.step(&mut m, &mut w, 20_000_000) {
            std::thread::sleep(std::time::Duration::from_micros(500));
        }
        each(&mut s, &mut w);
        if t0.elapsed().as_secs() > limit {
            s.err.extend(format!("[troppo lento: chiuso]\n{}", s.state()).bytes());
            s.close(&mut m);
        }
    }
    assert!(m.spaces.is_empty(), "spazi non liberati");
    if std::env::var_os("CONTI").is_some() {
        eprintln!("turni {}, pagine {}", m.runs, m.maps);
    }
    Done { out: String::from_utf8_lossy(&s.term.out).into(), err: String::from_utf8_lossy(&s.err).into(), code: s.code.unwrap(), missing: s.missing(), ms: t0.elapsed().as_millis() }
}

pub fn env() -> [(&'static str, &'static str); 5] {
    // Niente AVX-512: il sistema salva solo fino ad AVX.
    [("PATH", "/usr/bin:/bin"), ("HOME", "/tmp"), ("LANG", "C.UTF-8"), ("TERM", "xterm"), ("GLIBC_TUNABLES", "glibc.cpu.hwcaps=-AVX512F,-AVX512VL,-AVX512BW")]
}

/// Una scheda audio finta: suona al passo dell'orologio e scrive quello che sente nel file `SUONO` (32 bit, canali uniti).
fn nastro(hz: u32, ch: u8) -> Option<Box<dyn haiku_cushion::Voice>> {
    struct Nastro(u32, u8, std::fs::File, std::collections::VecDeque<i32>, u64, Option<std::time::Instant>);
    impl Nastro {
        fn go(&mut self) {
            let Some(t) = self.5 else { return };
            let n = (t.elapsed().as_micros() as u64 * self.0 as u64 / 1_000_000) as usize;
            let n = n.min(self.3.len() / self.1 as usize);
            if n > 0 {
                let b: Vec<u8> = self.3.drain(..n * self.1 as usize).flat_map(|x| x.to_le_bytes()).collect();
                std::io::Write::write_all(&mut self.2, &b).unwrap();
                self.4 += n as u64;
                self.5 = Some(std::time::Instant::now());
            } else if self.3.is_empty() {
                self.5 = Some(std::time::Instant::now());
            }
        }
    }
    impl haiku_cushion::Voice for Nastro {
        fn room(&self) -> usize {
            (self.0 as usize).saturating_sub(self.3.len() / self.1 as usize)
        }
        fn write(&mut self, q: &[i32]) {
            self.3.extend(q);
        }
        fn ms(&mut self) -> u32 {
            self.go();
            (self.4 * 1000 / self.0 as u64) as u32
        }
        fn flush(&mut self) {
            self.3.clear();
            self.4 = 0;
        }
        fn play(&mut self, on: bool) {
            self.go();
            self.5 = on.then(std::time::Instant::now);
        }
    }
    let f = std::fs::File::options().create(true).append(true).open(std::env::var("SUONO").ok()?).ok()?;
    eprintln!("suono: {hz} Hz, {ch} canali");
    Some(Box::new(Nastro(hz, ch, f, Default::default(), 0, None)))
}
