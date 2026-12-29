//! Le chiamate di sistema di Linux x86-64. Numeri e strutture vengono dalla documentazione pubblica
//! (`man 2`), nessun codice copiato. Chi deve aspettare risponde `Halt::Wait` e viene richiamato.
use super::*;

/// La persona: un solo utente, mai amministratore.
pub(crate) const UID: u64 = 1000;
pub(crate) const FOPEN: usize = 1024;
/// Un programma Windows ne tiene di più: anche eventi e thread.
pub(crate) const HANDLES: usize = 1 << 14;
/// Segnali che senza gestore non fanno niente: CHLD, CONT, STOP, TSTP, TTIN, TTOU, URG, WINCH.
const QUIET: u64 = 0b111111 << 16 | 1 << 22 | 1 << 27;
const NEVER: u64 = 1 << 8 | 1 << 18;
/// Ordine dei registri nel `sigcontext`.
const ORDER: [usize; 18] = [7, 6, 5, 4, 3, 2, 1, 0, 9, 10, 8, 13, 11, 14, 12, 18, 15, 17];
const USER: u64 = 1 << 47;
/// Sigilli di un file in memoria: niente altri sigilli, niente tagli, niente crescita, niente scritture.
const SEAL: u32 = 1;
const SEAL_SHRINK: u32 = 2;
const SEAL_GROW: u32 = 4;
const SEAL_WRITE: u32 = 8;

struct Meta {
    mode: u64,
    size: u64,
    ino: u64,
    dev: u64,
    time: u64,
    links: u64,
}

/// Numeri di larghezza diversa uno dopo l'altro, come le strutture del C.
pub(crate) fn pack(v: &[(u64, usize)]) -> Vec<u8> {
    v.iter().flat_map(|&(x, n)| x.to_le_bytes().into_iter().chain(core::iter::repeat(0)).take(n)).collect()
}

fn words(v: &[u64]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

/// `struct rusage` di chi ha girato per `ran`.
fn usage(ran: u64) -> Vec<u8> {
    let mut b = words(&[ran / 1_000_000_000, ran % 1_000_000_000 / 1000]);
    b.resize(144, 0);
    b
}

pub(crate) fn le(b: &[u8], o: usize, n: usize) -> u64 {
    b[o..o + n].iter().rev().fold(0, |a, &x| a << 8 | x as u64)
}

/// `[secondi, frazione]` in nanosecondi; `unit` è quanto vale la frazione. Indirizzo 0: niente.
pub(crate) fn time(m: &mut Mem, a: u64, unit: u64) -> Result<Option<u64>, i64> {
    if a == 0 {
        return Ok(None);
    }
    let (s, f) = (m.u64(a)?, m.u64(a + 8)?);
    if s >> 63 != 0 || f >= 1_000_000_000 / unit { Err(EINVAL) } else { Ok(Some(s.saturating_mul(1_000_000_000).saturating_add(f * unit))) }
}

impl Session {
    pub(crate) fn p(&mut self, t: usize) -> Result<&mut Proc, i64> {
        self.procs.get_mut(&self.tasks[t].pid).ok_or(ESRCH)
    }

    pub(crate) fn m(&mut self, t: usize) -> Result<&mut Mem, i64> {
        Ok(&mut self.p(t)?.mem)
    }

    // ---- Segnali ----

    /// Segnala un processo. Quelli che non farebbero niente si perdono, come su Linux.
    pub(crate) fn post(&mut self, pid: i32, sig: u64) {
        let blocked = self.tasks.iter().filter(|t| t.pid == pid).all(|t| t.mask >> (sig - 1) & 1 != 0);
        let Some(p) = self.procs.get_mut(&pid).filter(|p| p.zombie.is_none()) else { return };
        let h = p.act(sig)[0];
        if blocked || !(h == 1 || h == 0 && QUIET >> (sig - 1) & 1 != 0) {
            p.pending |= 1 << (sig - 1);
        }
    }

    /// Prima di ogni passo: sveglie e segnali in attesa. Vero se il processo è finito.
    pub(crate) fn signals(&mut self, w: &World, t: usize) -> bool {
        let Some(p) = self.procs.get_mut(&self.tasks[t].pid) else { return true };
        if let Some((at, every)) = p.alarm.filter(|a| (w.mono)() >= a.0) {
            p.alarm = (every > 0).then_some((at + every, every));
            p.pending |= 1 << 13;
        }
        let mut suoi = 0;
        for ([sig, tid, val, at, every], _) in p.timers.values_mut().filter(|x| x.0[3] != 0 && (w.mono)() >= x.0[3] && (x.0[1] == 0 || x.0[1] == self.tasks[t].tid as u64)) {
            *at = if *every > 0 { *at + every.saturating_mul(1 + ((w.mono)() - *at) / *every) } else { 0 };
            // Senza segnale (`SIGEV_NONE`) scatta e basta.
            if *sig != 0 {
                *(if *tid == 0 { &mut p.pending } else { &mut suoi }) |= 1u64 << (*sig - 1);
                p.fired.retain(|f| *f != (*sig, *val));
                p.fired.push((*sig, *val));
            }
        }
        let x = &mut self.tasks[t];
        x.pending |= suoi;
        let set = (x.pending | p.pending) & !x.mask;
        if set == 0 {
            return false;
        }
        let bit = set & set.wrapping_neg();
        // Chi l'ha mandato a questo thread (`SI_TKILL`): glibc non fa niente se non è un compagno (`setuid`, `pthread_cancel`).
        let (code, from) = if x.pending & x.sent.0 & bit != 0 { (-6i32 as u32 as u64, x.sent.1 as u64 | if p.root { 0 } else { 1000 << 32 }) } else { (0, 0) };
        x.sent.0 &= !bit;
        (x.pending, p.pending) = (x.pending & !bit, p.pending & !bit);
        p.fired.retain(|f| 1 << (f.0 - 1) != bit);
        self.deliver(t, bit.trailing_zeros() as u64 + 1, code, from)
    }

    /// Fa partire il gestore di `sig`, o quello che Linux fa senza. Vero se il processo è finito.
    pub(crate) fn deliver(&mut self, t: usize, sig: u64, code: u64, addr: u64) -> bool {
        let pid = self.tasks[t].pid;
        let Some(p) = self.procs.get_mut(&pid) else { return true };
        let [h, flags, back, mask] = p.act(sig);
        if h == 1 || h == 0 && QUIET >> (sig - 1) & 1 != 0 {
            return false;
        }
        if h == 0 {
            self.kill(pid, sig as i32);
            return true;
        }
        let x = &mut self.tasks[t];
        let r = &mut x.cpu.regs;
        let small = r[CS] == CODE32;
        if x.waiting {
            // SA_RESTART rifà la chiamata; attese e poll tornano sempre con EINTR.
            if flags & 0x1000_0000 == 0 || [7, 23, 34, 35, 128, 130, 230, 232, 270, 271, 281, 441].contains(&x.nr) {
                (r[RAX], r[RIP]) = (if small { -EINTR as u32 as u64 } else { -EINTR as u64 }, r[RIP] + 2);
            }
            (x.waiting, x.until, x.futex) = (false, None, None);
        }
        let alt = x.alt;
        let on = alt[2] > 0 && r[RSP].wrapping_sub(alt[0]) < alt[2];
        let top = if flags & 0x0800_0000 != 0 && alt[2] > 0 && !on { alt[0] + alt[2] } else { r[RSP].wrapping_sub(128) };
        let (state, old) = ([alt[0], if alt[2] == 0 { 2 } else { on as u64 }, alt[2]], x.held.take().unwrap_or(x.mask));
        let (sp, f) = if small {
            compat::frame(&mut x.cpu, top, [h, flags, back, mask], [sig, code, addr], state, old)
        } else {
            let sp = (top.wrapping_sub(440 + 512) & !15).wrapping_sub(8);
            let mut f = alloc::vec![back, 0, 0];
            f.extend(state);
            f.extend(ORDER.map(|i| r[i]));
            f.extend([0x33, 0, 0, 0, addr, sp + 440, 0, 0, 0, 0, 0, 0, 0, 0, old]);
            f.extend([sig, code, addr]);
            f.resize(55, 0);
            (r[RDI], r[RSI], r[RDX], r[RAX], r[RSP], r[RIP], r[RFLAGS]) = (sig, sp + 312, sp + 8, 0, sp, h, 0x202);
            let mut f = words(&f);
            f.extend(&x.cpu.fpu.0[..512]);
            (sp, f)
        };
        // Il programma può leggere i registri vettoriali, ma lo stato da rimettere resta qui: non può guastarlo e farlo ricaricare al kernel.
        x.saved.push((sp, Box::new(x.cpu.fpu.clone())));
        if x.saved.len() > 16 {
            x.saved.remove(0);
        }
        x.mask = (x.mask | mask | if flags & 0x4000_0000 == 0 { 1 << (sig - 1) } else { 0 }) & !NEVER;
        if flags & 0x8000_0000 != 0 {
            p.actions.remove(&sig);
        }
        if p.mem.write(sp, &f).is_err() {
            self.kill(pid, 11);
            return true;
        }
        false
    }

    fn sigreturn(&mut self, t: usize) -> Out {
        let sp = self.tasks[t].cpu.regs[RSP].wrapping_sub(8);
        let b = self.m(t)?.get(sp, 312)?;
        let x = &mut self.tasks[t];
        ORDER.iter().enumerate().for_each(|(k, &i)| x.cpu.regs[i] = le(&b, 48 + k * 8, 8));
        x.cpu.regs[RFLAGS] = x.cpu.regs[RFLAGS] & 0xCD5 | 0x202;
        x.mask = le(&b, 304, 8);
        self.back_to(t, sp)
    }

    /// La fine di un ritorno da un gestore: la sua cornice era a `sp`.
    pub(crate) fn back_to(&mut self, t: usize, sp: u64) -> Out {
        let x = &mut self.tasks[t];
        x.mask &= !NEVER;
        if let Some(i) = x.saved.iter().rposition(|s| s.0 == sp) {
            x.cpu.fpu = (*x.saved[i].1).clone();
            x.saved.truncate(i);
        }
        Err(Halt::Gone)
    }

    // ---- File ----

    pub(crate) fn open_of(&mut self, t: usize, fd: u64) -> Result<Rc<RefCell<Open>>, i64> {
        let v = &self.p(t)?.fds;
        let i = fd as u32 as usize;
        // Il numero lo sceglie il programma: maschera anche per l'esecuzione anticipata (Spectre v1).
        v.get(haiku_caps::nospec(i, v.len())).filter(|_| i < v.len()).and_then(|f| f.as_ref()).map(|f| f.open.clone()).ok_or(EBADF)
    }

    pub(crate) fn put_fd(&mut self, t: usize, open: Rc<RefCell<Open>>, cloexec: bool, from: usize) -> Out {
        let p = self.p(t)?;
        let max = if p.windows() { HANDLES } else { FOPEN };
        let v = &mut p.fds;
        let i = (from..max).find(|&i| v.get(i).is_none_or(|f| f.is_none())).ok_or(EMFILE)?;
        if v.len() <= i {
            v.resize(i + 1, None);
        }
        v[i] = Some(Fd { open, cloexec });
        Ok(i as u64)
    }

    pub(crate) fn add(&mut self, t: usize, obj: Obj, flags: u64) -> Out {
        // Un programma Windows passa a quelli che avvia solo le maniglie che dice lui.
        let own = flags & 0x80000 != 0 || self.p(t)?.windows();
        self.put_fd(t, Rc::new(RefCell::new(Open { obj, pos: 0, flags, list: Vec::new(), tries: 0 })), own, 0)
    }

    fn text(&mut self, t: usize, a: u64) -> Result<String, i64> {
        String::from_utf8(self.m(t)?.cstr(a, 4096)?).map_err(|_| EINVAL)
    }

    /// Cartella da cui parte un percorso relativo (`AT_FDCWD` o un descrittore).
    fn base(&mut self, t: usize, dir: u64, path: &str) -> Result<u64, i64> {
        if path.starts_with('/') || dir as i32 == -100 {
            return Ok(self.p(t)?.cwd);
        }
        match self.open_of(t, dir)?.borrow().obj {
            Obj::Dir(d) => Ok(d),
            _ => Err(ENOTDIR),
        }
    }

    /// Cartella e nome di qualcosa da creare o togliere.
    pub(crate) fn place(w: &World, from: u64, path: &str) -> Result<(u64, String), i64> {
        let p = path.trim_end_matches('/');
        let (d, n) = p.rsplit_once('/').map_or((".", p), |(d, n)| (if d.is_empty() { "/" } else { d }, n));
        match n {
            _ if path.is_empty() => Err(ENOENT),
            // Se poi la cartella non c'è, Qt vuole saperlo.
            "" | "." | ".." => Self::walk(w, from, d, true, 0).and(Err(EEXIST)),
            _ if n.len() > 255 => Err(ENAMETOOLONG),
            _ => Ok((Self::walk(w, from, d, true, 0)?, n.into())),
        }
    }

    pub(crate) fn full(w: &World, mut id: u64) -> String {
        let mut s = String::new();
        while id != w.files.root() {
            s = format!("/{}{s}", w.files.name(id));
            id = w.files.parent(id);
        }
        if s.is_empty() { "/".into() } else { s }
    }

    fn node(w: &World, id: u64) -> Result<Obj, i64> {
        Ok(if w.files.stat(id).ok_or(ENOENT)?.what == What::Dir { Obj::Dir(id) } else { Obj::File(id) })
    }

    /// I file che non stanno in nessun disco: `/dev` e `/proc`.
    fn special(&mut self, w: &World, t: usize, path: &str) -> Result<Option<Obj>, i64> {
        let txt = |s: String| Ok(Some(Obj::Text(Rc::new(s.into_bytes()))));
        let fd = |n: &str| n.parse::<u64>().map_err(|_| ENOENT);
        if let Some(d) = path.strip_prefix("/dev/") {
            return Ok(Some(match d {
                "null" => Obj::Null,
                "binder" | "binderfs/binder" => Obj::Binder(self.binder.open(0, self.tasks[t].pid)),
                "hwbinder" | "binderfs/hwbinder" => Obj::Binder(self.binder.open(1, self.tasks[t].pid)),
                "vndbinder" | "binderfs/vndbinder" => Obj::Binder(self.binder.open(2, self.tasks[t].pid)),
                "zero" => Obj::Zero,
                "random" | "urandom" => Obj::Random,
                "dsp" | "dsp0" => Obj::Dsp(Some(Rc::default())),
                "mixer" | "mixer0" => Obj::Dsp(None),
                "tty" => match self.p(t)?.own.clone() {
                    Some(p) => return Ok(Some(p.upgrade().and_then(|p| self.pty(&format!("pts/{}", p.n))).ok_or(ENXIO)?)),
                    None if self.term.tty.is_some() => Obj::Tty(false),
                    None => return Ok(None),
                },
                "ptmx" => self.pty(d).ok_or(EIO)?,
                _ if d.starts_with("pts/") => self.pty(d).ok_or(ENOENT)?,
                "input" | "input/" => Obj::Inputs,
                _ if d.starts_with("input/") => Obj::Input(d[6..].strip_prefix("event").and_then(|n| n.parse().ok()).and_then(|n| self.pads.open(n)).ok_or(ENOENT)?),
                "stdin" => self.open_of(t, 0)?.borrow().obj.clone(),
                "stdout" => self.open_of(t, 1)?.borrow().obj.clone(),
                "stderr" => self.open_of(t, 2)?.borrow().obj.clone(),
                _ => match d.strip_prefix("fd/") {
                    Some(n) => self.open_of(t, fd(n)?)?.borrow().obj.clone(),
                    None => return Ok(None),
                },
            }));
        }
        let Some(q) = path.strip_prefix("/proc").filter(|q| q.is_empty() || q.starts_with('/')) else { return Ok(None) };
        let q = &q.split('/').filter(|p| !p.is_empty() && *p != ".").collect::<Vec<_>>().join("/")[..];
        let now = (w.mono)();
        let up = now / 1_000_000_000;
        // Centesimi di secondo, l'unità di `/proc`.
        const TICK: u64 = 10_000_000;
        let ran: u64 = self.procs.values().map(|p| p.ran).sum();
        match q {
            "meminfo" => {
                let (all, used) = (w.ram_mb as usize * 1024, self.ram_kb());
                let free = all.saturating_sub(used);
                return txt(format!("MemTotal: {all:>15} kB\nMemFree: {free:>16} kB\nMemAvailable: {free:>11} kB\nBuffers: {0:>16} kB\nCached: {0:>17} kB\nSwapTotal: {0:>14} kB\nSwapFree: {0:>15} kB\nShmem: {0:>18} kB\nSlab: {0:>19} kB\nSReclaimable: {0:>11} kB\n", 0));
            }
            "cpuinfo" => return txt((0..w.cores).map(|c| format!("processor\t: {c}\nvendor_id\t: HaikuOS\ncpu family\t: 6\nmodel\t\t: 0\nmodel name\t: HaikuOS\nstepping\t: 0\ncpu MHz\t\t: 2000.000\ncache size\t: 4096 KB\nphysical id\t: 0\nsiblings\t: {0}\ncore id\t\t: {c}\ncpu cores\t: {0}\nflags\t\t: fpu tsc cx8 cmov mmx fxsr sse sse2 syscall nx lm\nbogomips\t: 4000.00\naddress sizes\t: 40 bits physical, 48 bits virtual\n\n", w.cores)).collect()),
            "" => return Ok(Some(Obj::Proc(String::new()))),
            "stat" => {
                let c = |n: &str| format!("cpu{n} {} 0 0 {} 0 0 0 0 0 0\n", ran / TICK, now.saturating_sub(ran) / TICK);
                return txt(format!("{}{}ctxt 0\nbtime {}\nprocesses {}\nprocs_running 1\nprocs_blocked 0\n", c(" "), c("0"), w.real / 1_000_000_000, self.next));
            }
            "mounts" => return txt("haiku / haiku rw 0 0\n".into()),
            "filesystems" => return txt("nodev\tproc\n\thaiku\n".into()),
            "uptime" => return txt(format!("{up}.00 0.00\n")),
            "loadavg" => return txt(format!("0.00 0.00 0.00 1/{} {}\n", self.tasks.len(), self.next)),
            "vmstat" => return txt("pgpgin 0\npgpgout 0\npswpin 0\npswpout 0\npgfault 0\npgmajfault 0\n".into()),
            "version" => return txt("Linux version 6.1.0 (HaikuOS)\n".into()),
            _ => {}
        }
        if let Some(k) = q.strip_prefix("sys/") {
            return txt(match k {
                "kernel/osrelease" => "6.1.0\n".into(),
                "kernel/ostype" => "Linux\n".into(),
                "kernel/hostname" => "haiku\n".into(),
                "kernel/overflowuid" | "kernel/overflowgid" => "65534\n".into(),
                "kernel/pid_max" | "kernel/threads-max" | "vm/max_map_count" => "65536\n".into(),
                "kernel/cap_last_cap" => "40\n".into(),
                "kernel/random/uuid" | "kernel/random/boot_id" => {
                    // Quello dell'avvio resta lo stesso finché il programma è aperto.
                    let n = if k.ends_with("uuid") { w.real + now } else { w.real } as u128;
                    let n = n.wrapping_mul(0x9E37_79B9_7F4A_7C15_F39C_C060_5CED_C835);
                    let s = format!("{:032x}", n & !(0xF << 76 | 3 << 62) | 4 << 76 | 2 << 62);
                    format!("{}-{}-{}-{}-{}\n", &s[..8], &s[8..12], &s[12..16], &s[16..20], &s[20..])
                }
                "fs/file-max" | "fs/nr_open" | "fs/inotify/max_user_watches" | "fs/inotify/max_queued_events" => "65536\n".into(),
                "fs/inotify/max_user_instances" => "128\n".into(),
                "vm/overcommit_memory" | "kernel/yama/ptrace_scope" => "0\n".into(),
                _ => return Err(ENOENT),
            });
        }
        if let Some(k) = q.strip_prefix("net").filter(|k| k.is_empty() || k.starts_with('/')) {
            return if k.is_empty() { Ok(Some(Obj::Proc(q.into()))) } else { txt(self.net_table(&k[1..], w.net.is_some()).ok_or(ENOENT)?) };
        }
        let (who, what) = q.split_once('/').unwrap_or((q, ""));
        let p = match who.parse::<i32>() {
            Ok(n) => n,
            Err(_) if who == "self" || who == "thread-self" => self.tasks[t].pid,
            Err(_) => return Err(ENOENT),
        };
        let p = self.procs.get(&p).ok_or(ENOENT)?;
        let n = self.tasks.iter().filter(|x| x.pid == p.pid).count();
        // `task/N/...` è come il processo: i thread si contano, non si distinguono.
        let (tid, what) = match what.strip_prefix("task/").map(|x| x.split_once('/').unwrap_or((x, ""))) {
            Some((i, x)) => (i.parse::<i32>().ok().filter(|i| self.tasks.iter().any(|x| x.tid == *i && x.pid == p.pid)).ok_or(ENOENT)?, x),
            None => (p.pid, what),
        };
        let fermo = self.tasks.iter().filter(|x| x.pid == p.pid).all(|x| x.waiting);
        let st = if p.zombie.is_some() { 'Z' } else if fermo { 'S' } else { 'R' };
        match what {
            "" | "fd" | "task" => Ok(Some(Obj::Proc(if tid == p.pid { format!("{}/{what}", p.pid) } else { format!("{}/task/{tid}/{what}", p.pid) }.trim_end_matches('/').into()))),
            "stat" => {
                let (tty, fg) = match p.own.as_ref().map(|o| o.upgrade()) {
                    Some(o) => o.map_or((0, -1), |o| (0x8801 + o.n, o.term.borrow().fg)),
                    None => (if self.term.tty.is_some() { 0x8800 } else { 0 }, self.term.fg),
                };
                txt(format!("{tid} ({}) {st} {} {} {} {tty} {} 0 0 0 0 0 {} 0 0 0 20 0 {n} 0 {} {} {} {} 0 0 {}{}\n", p.name, p.parent, p.group, p.group, fg, p.ran / TICK, p.born / TICK, p.mem.used() as u64 * PAGE, p.mem.used(), u64::MAX, p.mem.stack.saturating_sub(16), " 0".repeat(24)))
            }
            "statm" => txt(format!("{0} {0} 0 0 0 {0} 0\n", p.mem.used())),
            "exe" => Self::node(w, p.exe).map(Some),
            "cwd" => Ok(Some(Obj::Dir(p.cwd))),
            "mounts" => txt("haiku / haiku rw 0 0\n".into()),
            "mountinfo" => txt("1 0 0:1 / / rw - haiku haiku rw\n".into()),
            "cgroup" => txt("0::/\n".into()),
            "oom_score_adj" | "oom_score" | "loginuid" | "sessionid" => txt("0\n".into()),
            "setgroups" => txt("deny\n".into()),
            "limits" | "environ" | "smaps" | "io" => txt(String::new()),
            "comm" => txt(format!("{}\n", p.name)),
            "cmdline" => Ok(Some(Obj::Text(Rc::new(p.args.iter().flat_map(|a| a.iter().copied().chain([0])).collect())))),
            "status" => txt(format!("Name:\t{}\nState:\t{st}\nTgid:\t{}\nPid:\t{tid}\nPPid:\t{}\nUid:\t{UID}\t{UID}\t{UID}\t{UID}\nGid:\t{UID}\t{UID}\t{UID}\t{UID}\nVmSize:\t{3} kB\nVmRSS:\t{3} kB\nThreads:\t{n}\n", p.name, p.pid, p.parent, p.mem.used() * 4)),
            "maps" => {
                let top = p.mem.stack;
                // Il muro dei programmi a 32 bit non è roba loro (`compat.rs`).
                txt(p.mem.list().filter(|x| p.mem.long() == 8 || x.1 <= 1 << 32).map(|(s, e, r)| format!("{s:x}-{e:x} {}{}{}p 00000000 00:00 0 {}\n", if r & R != 0 { 'r' } else { '-' }, if r & W != 0 { 'w' } else { '-' }, if r & X != 0 { 'x' } else { '-' }, if e == top { "[stack]" } else { "" })).collect())
            }
            _ if what.starts_with("fdinfo/") => {
                let f = p.fds.get(fd(&what[7..])? as usize).and_then(|f| f.as_ref()).ok_or(ENOENT)?;
                let o = f.open.borrow();
                let chi = if let Obj::Child(n, _) = o.obj { format!("Pid:\t{n}\nNSpid:\t{n}\n") } else { String::new() };
                txt(format!("pos:\t{}\nflags:\t0{:o}\nmnt_id:\t15\nino:\t1\n{chi}", o.pos, o.flags | (f.cloexec as u64) << 19))
            }
            _ if what.starts_with("net/") => txt(self.net_table(&what[4..], w.net.is_some()).ok_or(ENOENT)?),
            _ => match what.strip_prefix("fd/") {
                Some(n) => Ok(Some(p.fds.get(fd(n)? as usize).and_then(|f| f.as_ref()).ok_or(ENOENT)?.open.borrow().obj.clone())),
                None => Err(ENOENT),
            },
        }
    }

    /// Un percorso che parte da una cartella di `/proc`, o dalla radice, intero.
    fn whole(&mut self, t: usize, dir: u64, path: &str) -> String {
        if dir as i32 == -100 && self.p(t).is_ok_and(|p| p.cwd == 0) && path.starts_with("proc") {
            return format!("/{path}");
        }
        match self.open_of(t, dir).as_ref().map(|o| o.borrow()) {
            Ok(o) if !path.starts_with('/') => match &o.obj {
                Obj::Proc(d) => format!("/proc/{d}/{path}"),
                Obj::Inputs => format!("/dev/input/{path}"),
                _ => path.into(),
            },
            _ => path.into(),
        }
    }

    /// Quello che c'è in una cartella di `/proc`: nome, numero, tipo.
    fn proc_list(&self, d: &str) -> Vec<(String, u64, u64)> {
        let v = |n: &[&str], ty| n.iter().map(|n| (String::from(*n), 1u64 << 41, ty)).collect::<Vec<_>>();
        let (who, what) = d.split_once('/').unwrap_or((d, ""));
        let mut out = v(&[".", ".."], 4);
        let pid = who.parse::<i32>().unwrap_or(0);
        match (who, what) {
            ("net", _) => out.extend(v(&["dev", "route", "tcp", "tcp6", "udp", "udp6", "unix"], 8)),
            ("", _) => {
                out.extend(v(&["net"], 4));
                out.extend(v(&["cpuinfo", "filesystems", "loadavg", "meminfo", "mounts", "stat", "uptime", "version"], 8));
                out.extend(self.procs.keys().map(|p| (format!("{p}"), 1 << 41 | *p as u64, 4)));
            }
            (_, "task") => out.extend(self.tasks.iter().filter(|x| x.pid == pid).map(|x| (format!("{}", x.tid), 1 << 41 | x.tid as u64, 4))),
            (_, "fd") => out.extend(self.procs.get(&pid).into_iter().flat_map(|p| p.fds.iter().enumerate().filter(|f| f.1.is_some())).map(|(i, _)| (format!("{i}"), 1 << 42 | i as u64, 10))),
            _ => {
                out.extend(v(&["fd"], 4));
                out.extend(v(&["task"], if what.is_empty() { 4 } else { 0 }).into_iter().filter(|x| x.2 != 0));
                out.extend(v(&["cmdline", "comm", "maps", "stat", "statm", "status"], 8));
                out.extend(v(&["cwd", "exe"], 10));
            }
        }
        out
    }

    /// Quello che c'è a `path`. Con `empty`, un percorso vuoto è il descrittore stesso.
    fn find(&mut self, w: &World, t: usize, dir: u64, path: &str, follow: bool, empty: bool) -> Result<Obj, i64> {
        if path.is_empty() && empty {
            return if dir as i32 == -100 { Ok(Obj::Dir(self.p(t)?.cwd)) } else { Ok(self.open_of(t, dir)?.borrow().obj.clone()) };
        }
        let path = &self.whole(t, dir, path);
        if let Some(o) = self.special(w, t, path)? {
            return Ok(o);
        }
        let from = self.base(t, dir, path)?;
        Self::node(w, Self::walk(w, from, path, follow, 0)?)
    }

    pub(crate) fn id(&mut self, w: &World, t: usize, dir: u64, path: &str, follow: bool) -> Result<u64, i64> {
        match self.find(w, t, dir, path, follow, false)? {
            Obj::File(i) | Obj::Dir(i) => Ok(i),
            _ => Err(EACCES),
        }
    }

    fn meta(&self, w: &World, o: &Obj) -> Result<Meta, i64> {
        let dev = |mode, dev| Meta { mode, size: 0, ino: 1 << 40 | dev, dev, time: 0, links: 1 };
        Ok(match o {
            Obj::File(i) | Obj::Dir(i) => {
                let s = w.files.stat(*i).ok_or(ENOENT)?;
                let mode = match s.what {
                    // Le cartelle della persona sono solo sue: chi ci tiene chiavi o canali privati (ssh, tmux) lo controlla.
                    What::Dir => if w.files.writable(*i) { 0o40700 } else { 0o40755 },
                    What::Link => 0o120777,
                    What::File if self.is_name(*i) => 0o140755,
                    What::File if self.fifos.contains_key(i) => 0o10644,
                    What::File => 0o100644 | if s.exec { 0o111 } else { 0 },
                };
                Meta { mode: if w.files.writable(*i) { mode } else { mode & !0o222 }, size: if s.what == What::Dir { PAGE } else { s.size }, ino: i + 1, dev: 0, time: s.mtime, links: 1 }
            }
            Obj::Tty(_) if self.term.tty.is_some() => dev(0o20620, 0x8800),
            Obj::Pty(_, _, true) => dev(0o20666, 0x502),
            Obj::Pty(p, ..) => Meta { ino: 1000 + p.n as u64, ..dev(0o20620, 0x8801 + p.n as u64) },
            Obj::Tty(_) => dev(0o10600, 0),
            Obj::Pipe(Some(End(p, _)), Some(End(q, _))) if !Rc::ptr_eq(p, q) => Meta { ino: Rc::as_ptr(p) as *const u8 as u64, ..dev(0o140777, 0) },
            // Ogni pipe ha il suo numero: `diff` lo usa per capire se sono lo stesso file.
            Obj::Pipe(Some(End(p, _)), _) | Obj::Pipe(_, Some(End(p, _))) => Meta { ino: Rc::as_ptr(p) as *const u8 as u64, ..dev(0o10600, 0) },
            Obj::Null => dev(0o20666, 0x103),
            Obj::Binder(_) => dev(0o20666, 0xA3D),
            Obj::Log | Obj::Props(..) => dev(0o140666, 0),
            Obj::Zero => dev(0o20666, 0x105),
            Obj::Random => dev(0o20666, 0x109),
            Obj::Dsp(d) => dev(0o20666, 0xE00 + 3 * d.is_some() as u64),
            Obj::Text(_) => dev(0o100444, 0),
            // Chi conta i suoi thread guarda quante cartelle ci sono dentro.
            Obj::Proc(d) => Meta { links: self.proc_list(d).iter().filter(|x| x.2 == 4).count() as u64, ..dev(0o40555, 0) },
            Obj::Inputs => Meta { time: w.real + self.pads.turns * 1_000_000_000, links: 2, ..dev(0o40755, 0) },
            Obj::Input(p) => dev(0o20660, 0xD00 | (64 + p.id as u64) & 0xFF),
            Obj::Unix(s) => Meta { ino: Rc::as_ptr(s) as *const u8 as u64, ..dev(0o140777, 0) },
            Obj::Sock(s) => Meta { ino: Rc::as_ptr(s) as *const u8 as u64, ..dev(0o140777, 0) },
            Obj::Event(..) | Obj::Timer(_) | Obj::Signals(_) | Obj::Child(..) | Obj::Watch(_) | Obj::Thread(_) | Obj::Area(..) | Obj::Port(_) | Obj::Pipe(..) => dev(0o600, 0),
        })
    }

    /// Di chi risultano i file: chi si crede amministratore li vede suoi.
    fn owner(&mut self, t: usize) -> Result<u64, i64> {
        Ok(if self.p(t)?.root { 0 } else { UID })
    }

    fn stat(&mut self, w: &World, t: usize, o: &Obj, a: u64) -> Out {
        let (s, u) = (self.meta(w, o)?, self.owner(t)?);
        let (sec, ns) = (s.time / 1_000_000_000, s.time % 1_000_000_000);
        let b = pack(&[(1, 8), (s.ino, 8), (s.links, 8), (s.mode, 4), (u, 4), (u, 4), (0, 4), (s.dev, 8), (s.size, 8), (4096, 8), (s.size.div_ceil(PAGE) * 8, 8), (sec, 8), (ns, 8), (sec, 8), (ns, 8), (sec, 8), (ns, 8), (0, 8), (0, 8), (0, 8)]);
        self.m(t)?.write(a, &b)?;
        Ok(0)
    }

    fn statx(&mut self, w: &World, t: usize, o: &Obj, a: u64) -> Out {
        let (s, u) = (self.meta(w, o)?, self.owner(t)?);
        let when = [(s.time / 1_000_000_000, 8), (s.time % 1_000_000_000, 8)];
        let mut b = pack(&[(0xFFF, 4), (4096, 4), (0, 8), (s.links, 4), (u, 4), (u, 4), (s.mode, 4), (s.ino, 8), (s.size, 8), (s.size.div_ceil(PAGE) * 8, 8), (0, 8)]);
        (0..4).for_each(|_| b.extend(pack(&when)));
        b.extend(pack(&[(s.dev >> 8, 4), (s.dev & 0xff, 4), (0, 4), (1, 4)]));
        b.resize(256, 0);
        self.m(t)?.write(a, &b)?;
        Ok(0)
    }

    /// Il contenuto di `id` è cambiato: le pagine già lette non valgono più.
    pub(crate) fn changed(&mut self, w: &mut World, id: u64) {
        let old: Vec<_> = self.cache.range((id, 0)..=(id, u64::MAX)).map(|x| *x.0).collect();
        old.iter().for_each(|k| drop(self.cache.remove(k)));
        w.files.touch(id, w.real + (w.mono)());
        self.stirred(w, w.files.parent(id), 0x1C);
    }

    // Un file che qualcuno tiene in memoria (`maps`): le sue pagine sono più nuove di quelle del file.

    pub(crate) fn read_file(&self, w: &World, id: u64, off: u64, b: &mut [u8]) -> usize {
        let Some(z) = self.maps.get(&id) else { return w.files.read(id, off, b) };
        let n = b.len().min(w.files.stat(id).map_or(0, |s| s.size).saturating_sub(off) as usize);
        let mut k = 0;
        while k < n {
            let (at, o) = (off + k as u64, (off as usize + k) % PAGE as usize);
            let to = &mut b[k..n.min(k + PAGE as usize - o)];
            match z.page(at - o as u64) {
                Some(p) => p.read(o, to),
                None => _ = w.files.read(id, at, to),
            }
            k += to.len();
        }
        n
    }

    pub(crate) fn write_file(&self, w: &mut World, id: u64, off: u64, b: &[u8]) -> Result<(), i64> {
        w.files.write(id, off, b)?;
        for (k, p) in self.maps.get(&id).into_iter().flat_map(|z| z.from(off & !(PAGE - 1))).take_while(|x| x.0 < off + b.len() as u64) {
            let (s, e) = (k.max(off), (k + PAGE).min(off + b.len() as u64));
            p.write((s - k) as usize, &b[(s - off) as usize..(e - off) as usize]);
        }
        Ok(())
    }

    /// Un descrittore per il processo `pid` (`pidfd`).
    pub(crate) fn pidfd(&mut self, t: usize, pid: i32, flags: u64) -> Out {
        let done = self.procs.get(&pid).ok_or(ESRCH)?.done.clone();
        self.add(t, Obj::Child(pid, done), 0x80002 | flags)
    }

    /// Si può fare `what` al file `id`? No, se un sigillo lo vieta.
    fn sealed(&self, id: u64, what: u32) -> Result<(), i64> {
        // Chi vieta le scritture future (0x10) vieta anche queste: le pagine già in mano restano.
        let s = self.seals.get(&id).map_or(0, |s| s | (s & 0x10) >> 1);
        if s & what != 0 { Err(EPERM) } else { Ok(()) }
    }

    pub(crate) fn resize_file(&self, w: &mut World, id: u64, len: u64) -> Result<(), i64> {
        let end = len.min(w.files.stat(id).map_or(0, |s| s.size));
        w.files.resize(id, len)?;
        for (k, p) in self.maps.get(&id).into_iter().flat_map(|z| z.from(end & !(PAGE - 1))) {
            let o = end.saturating_sub(k) as usize;
            p.write(o, &[0; PAGE as usize][o..]);
        }
        Ok(())
    }

    /// Le pagine in memoria di `f` tornano nel file, se sono cambiate.
    fn store(&mut self, w: &mut World, f: u64) {
        let Some(z) = self.maps.get(&f).filter(|z| z.wrote.get()) else { return };
        let size = w.files.stat(f).map_or(0, |s| s.size);
        let (mut old, mut new, mut hit) = (alloc::vec![0; PAGE as usize], alloc::vec![0; PAGE as usize], false);
        for (k, p) in z.from(0).into_iter().take_while(|x| x.0 < size) {
            let n = (size - k).min(PAGE) as usize;
            p.read(0, &mut new);
            if w.files.read(f, k, &mut old[..n]) != n || old[..n] != new[..n] {
                hit |= w.files.write(f, k, &new[..n]).is_ok();
            }
        }
        if hit {
            self.changed(w, f);
        }
    }

    /// Il file che si vede ad `a` si scrive adesso.
    pub(crate) fn flush(&mut self, w: &mut World, t: usize, a: u64) -> Result<(), i64> {
        let z = self.m(t)?.zone(a).map(|z| z.0.clone());
        if let Some(f) = z.and_then(|z| self.maps.iter().find(|x| Rc::ptr_eq(x.1, &z)).map(|x| *x.0)) {
            self.store(w, f);
        }
        Ok(())
    }

    /// I file che nessuno tiene più in memoria tornano file e basta.
    pub(crate) fn settle(&mut self, w: &mut World) {
        let idle: Vec<u64> = self.maps.iter().filter(|z| Rc::strong_count(z.1) == 1).map(|z| *z.0).collect();
        for f in idle {
            self.store(w, f);
            self.maps.remove(&f);
        }
    }

    pub(crate) fn open(&mut self, w: &mut World, t: usize, dir: u64, path: u64, flags: u64, mode: u64) -> Out {
        let path = self.text(t, path)?;
        if flags & 0x410000 == 0x410000 {
            return Err(Halt::E(EOPNOTSUPP));
        }
        let path = self.whole(t, dir, &path);
        if let Some(o) = self.special(w, t, &path)? {
            return self.open_tty(t, o, flags);
        }
        let from = self.base(t, dir, &path)?;
        let id = match Self::walk(w, from, &path, flags & 0x20000 == 0, 0) {
            Ok(_) if flags & 0xC0 == 0xC0 => return Err(Halt::E(EEXIST)),
            Err(ENOENT) if flags & 0x40 != 0 => {
                let (d, n) = Self::place(w, from, &path)?;
                let i = w.files.create(d, &n, What::File)?;
                w.files.set_exec(i, mode & !self.p(t)?.umask & 0o111 != 0);
                self.changed(w, i);
                i
            }
            r => r?,
        };
        let (what, write) = (w.files.stat(id).ok_or(ENOENT)?.what, flags & 3 != 0);
        let obj = match what {
            What::Dir if write || flags & 0x40 != 0 => return Err(Halt::E(EISDIR)),
            What::Dir => Obj::Dir(id),
            _ if flags & 0x10000 != 0 => return Err(Halt::E(ENOTDIR)),
            What::Link if flags & 0x200000 == 0 => return Err(Halt::E(ELOOP)),
            _ => {
                if write && !w.files.writable(id) {
                    return Err(Halt::E(EACCES));
                }
                if write && flags & 0x200 != 0 {
                    self.resize_file(w, id, 0)?;
                    self.changed(w, id);
                }
                self.fifo(id, flags)?.unwrap_or(Obj::File(id))
            }
        };
        self.add(t, obj, flags)
    }

    /// Fino a `n` byte, da `off` se dato (senza spostare la posizione).
    pub(crate) fn read(&mut self, w: &mut World, o: &Rc<RefCell<Open>>, n: u64, off: Option<u64>) -> Result<Vec<u8>, Halt> {
        let mut o = o.borrow_mut();
        let n = n.min(crate::CHUNK) as usize;
        let at = off.unwrap_or(o.pos);
        let wait = o.dry();
        if o.flags & 3 == 1 {
            return Err(Halt::E(EBADF));
        }
        if off.is_some() && !matches!(o.obj, Obj::File(_) | Obj::Text(_)) {
            return Err(Halt::E(ESPIPE));
        }
        let v = match &o.obj {
            Obj::File(i) => {
                let size = w.files.stat(*i).ok_or(EIO)?.size;
                let mut v = alloc::vec![0; n.min(size.saturating_sub(at) as usize)];
                let k = self.read_file(w, *i, at, &mut v);
                v.truncate(k);
                v
            }
            Obj::Text(x) => x.iter().skip(at as usize).take(n).copied().collect(),
            Obj::Dir(_) | Obj::Proc(_) | Obj::Inputs => return Err(Halt::E(EISDIR)),
            Obj::Input(p) => match p.read(n, w.real)? {
                Some(v) => v,
                None => return Err(wait),
            },
            Obj::Dsp(_) => return Err(Halt::E(EINVAL)),
            Obj::Null => Vec::new(),
            Obj::Zero => alloc::vec![0; n],
            Obj::Random => random(w, n),
            Obj::Tty(_) => match self.term.read(n) {
                Some(v) => v,
                None => return Err(wait),
            },
            Obj::Pty(p, _, show) => match p.read(*show, n)? {
                Some(v) => v,
                None => return Err(wait),
            },
            Obj::Pipe(Some(End(p, _)), _) => {
                let mut p = p.borrow_mut();
                if p.buf.is_empty() && p.writers.strong_count() > 0 && n > 0 {
                    // In una pipe con un nome, chi non vuole aspettare sa che non c'è ancora nessuno.
                    return if matches!(wait, Halt::E(_)) && p.held[1].is_some() { Ok(Vec::new()) } else { Err(wait) };
                }
                // Una lettura si ferma dove comincia o finisce un messaggio con descrittori: ognuno arriva coi suoi byte. Quelli
                // già passati, che nessuno ha voluto, si chiudono.
                let got = p.got;
                p.fds.retain(|f| f.0[0] >= got || f.0[1] > got);
                let end = p.fds.iter().flat_map(|f| f.0).filter(|&x| x > got).min().unwrap_or(u64::MAX);
                let k = n.min(p.buf.len()).min((end - got) as usize);
                let cut = p.cuts.as_mut().and_then(|c| c.pop_front());
                p.got += cut.map_or(k, |c| c.0) as u64;
                let Some((all, who)) = cut else { return Ok(p.buf.drain(..k).collect()) };
                p.who = who;
                // Quello che non ci sta di un messaggio si perde.
                let mut v: Vec<u8> = p.buf.drain(..all).collect();
                v.truncate(n);
                v
            }
            Obj::Event(_, _) if n < 8 => return Err(Halt::E(EINVAL)),
            Obj::Event(c, _) if c.get() == 0 => return Err(wait),
            Obj::Event(c, one) => {
                let v = if *one { 1 } else { c.get() };
                c.set(c.get() - v);
                v.to_le_bytes().to_vec()
            }
            Obj::Child(..) => return Err(Halt::E(EINVAL)),
            Obj::Signals(_) if n < 128 => return Err(Halt::E(EINVAL)),
            Obj::Signals(c) => {
                let ((mask, pid), mut v) = (c.get(), Vec::new());
                while v.len() + 128 <= n {
                    let got = self.caught(mask, pid);
                    if got == 0 {
                        break;
                    }
                    let bit = got & got.wrapping_neg();
                    self.tasks.iter_mut().filter(|x| x.pid == pid).for_each(|x| x.pending &= !bit);
                    self.procs.get_mut(&pid).ok_or(ESRCH)?.pending &= !bit;
                    v.extend(pack(&[(bit.trailing_zeros() as u64 + 1, 4)]));
                    v.resize(v.len().next_multiple_of(128), 0);
                }
                if v.is_empty() {
                    return Err(wait);
                }
                v
            }
            Obj::Timer(c) => {
                let ((at, every, real), now) = (c.get(), (w.mono)());
                if at == 0 || now < at {
                    return Err(wait);
                }
                let k = if every > 0 { 1 + (now - at) / every } else { 1 };
                c.set((if every > 0 { at + k * every } else { 0 }, every, real));
                k.to_le_bytes().to_vec()
            }
            Obj::Sock(s) => match s.borrow_mut().recv(w, n, false)? {
                Some((b, _)) => b,
                None => return Err(wait),
            },
            Obj::Pipe(..) | Obj::Watch(_) | Obj::Thread(_) | Obj::Area(..) | Obj::Port(_) | Obj::Unix(_) | Obj::Binder(_) | Obj::Log => return Err(Halt::E(EBADF)),
            // La risposta: `PROP_SUCCESS`, una volta.
            Obj::Props(_, done) if done.take() => alloc::vec![0; n.min(4)],
            Obj::Props(..) => return Err(wait),
        };
        if off.is_none() {
            o.pos += v.len() as u64;
        }
        Ok(v)
    }

    pub(crate) fn write(&mut self, w: &mut World, t: usize, o: &Rc<RefCell<Open>>, b: &[u8], off: Option<u64>) -> Out {
        let mut o = o.borrow_mut();
        let wait = o.dry();
        if o.flags & 3 == 0 {
            return Err(Halt::E(EBADF));
        }
        match &o.obj {
            Obj::File(i) => {
                let i = *i;
                let end = w.files.stat(i).ok_or(EIO)?.size;
                let at = off.unwrap_or(if o.flags & 0x400 != 0 { end } else { o.pos });
                self.sealed(i, SEAL_WRITE | if at + b.len() as u64 > end { SEAL_GROW } else { 0 })?;
                self.write_file(w, i, at, b)?;
                if off.is_none() {
                    o.pos = at + b.len() as u64;
                }
                self.changed(w, i);
            }
            // Testata di 11 byte, priorità (5: avviso), etichetta, zero, messaggio, zero.
            Obj::Props(msg, done) => {
                let mut msg = msg.borrow_mut();
                if msg.len() < 1 << 17 {
                    msg.extend(b);
                }
                if let Some(area) = crate::android::setprop(w.files, &msg) {
                    msg.clear();
                    done.set(true);
                    if let Some((id, a)) = area {
                        self.write_file(w, id, 0, &a)?;
                    }
                }
            }
            Obj::Log => if b.len() > 12 && b[11] >= 5 && (self.err.len() < 1 << 20 || cfg!(feature = "trace")) {
                let text = b[12..].split(|&c| c == 0).filter(|x| !x.is_empty()).collect::<Vec<_>>().join(&b": "[..]);
                self.err.extend(text);
                self.err.push(b'\n');
            }
            Obj::Tty(err) => {
                let alone = *err && self.term.tty.is_none();
                if (if alone { self.err.len() } else { self.term.out.len() }) > 1 << 20 && !cfg!(feature = "trace") {
                    return Err(wait);
                }
                if alone { self.err.extend(b) } else { self.term.write(b) }
            }
            Obj::Pty(p, _, true) => {
                let v = p.term.borrow_mut().type_in(b);
                let fg = p.term.borrow().fg;
                v.into_iter().for_each(|g| self.front(fg, g));
            }
            Obj::Pty(p, ..) => if !p.write(b)? {
                return Err(wait);
            },
            Obj::Pipe(_, Some(End(p, _))) => {
                let mut p = p.borrow_mut();
                if p.readers.strong_count() == 0 {
                    self.tasks[t].pending |= 1 << 12;
                    return Err(Halt::E(EPIPE));
                }
                if p.buf.len() >= 65536 {
                    return Err(wait);
                }
                p.buf.extend(b);
                let who = self.tasks[t].pid;
                match &mut p.cuts {
                    Some(c) if !b.is_empty() => c.push_back((b.len(), who)),
                    _ => p.who = who,
                }
            }
            Obj::Sock(s) => {
                let r = s.borrow_mut().send(w, b, None);
                self.tasks[t].pending |= (r == Err(EPIPE)) as u64 * (1 << 12);
                return r?.map(|k| k as u64).ok_or(wait);
            }
            Obj::Null | Obj::Zero | Obj::Random => {}
            Obj::Input(p) => p.write(b, (w.mono)(), &mut self.pads.rumble)?,
            Obj::Dsp(Some(d)) => {
                if !d.borrow().ready() {
                    return Err(wait);
                }
                self.oss_write(w, d, b);
            }
            Obj::Event(c, _) if b.len() == 8 => c.set(c.get().saturating_add(le(b, 0, 8))),
            _ => return Err(Halt::E(EBADF)),
        }
        Ok(b.len() as u64)
    }

    /// Pezzi di `readv`/`writev`.
    pub(crate) fn iov(&mut self, t: usize, a: u64, n: u64) -> Result<Vec<(u64, u64)>, i64> {
        if n > 1024 {
            return Err(EINVAL);
        }
        Ok(self.m(t)?.nums(a, n * 2)?.chunks(2).map(|c| (c[0], c[1])).collect())
    }

    /// I byte letti, sparsi nei pezzi chiesti.
    pub(crate) fn scatter(&mut self, t: usize, v: &[(u64, u64)], b: &[u8]) -> Result<(), i64> {
        let mut rest = b;
        for &(a, n) in v {
            let (x, y) = rest.split_at(rest.len().min(n as usize));
            self.m(t)?.write(a, x)?;
            rest = y;
        }
        Ok(())
    }

    /// I pezzi da scrivere, uniti. Scritture enormi si fermano a `CHUNK`: chi scrive riprova con quello che resta.
    pub(crate) fn gather(&mut self, t: usize, v: &[(u64, u64)]) -> Result<Vec<u8>, i64> {
        let mut b = Vec::new();
        for &(a, n) in v {
            let k = n.min(crate::CHUNK - b.len() as u64);
            b.extend(self.m(t)?.get(a, k)?);
            if k < n {
                break;
            }
        }
        Ok(b)
    }

    /// Un socket può avere una pazienza sua (`SO_RCVTIMEO`).
    fn patient(&mut self, w: &World, t: usize, fd: u64, side: usize, e: Halt) -> Halt {
        let Ok(o) = self.open_of(t, fd) else { return e };
        let ns = match &o.borrow().obj { Obj::Sock(s) => s.borrow().wait[side], _ => None };
        if matches!(e, Halt::Wait) && ns.is_some() { self.nap(w, t, ns).map_or_else(|e| e, |_| Halt::E(EAGAIN)) } else { e }
    }

    pub(crate) fn readv(&mut self, w: &mut World, t: usize, fd: u64, v: &[(u64, u64)], off: Option<u64>) -> Out {
        let o = self.open_of(t, fd)?;
        let b = self.read(w, &o, v.iter().fold(0u64, |a, x| a.saturating_add(x.1)), off).map_err(|e| self.patient(w, t, fd, 0, e))?;
        self.scatter(t, v, &b)?;
        Ok(b.len() as u64)
    }

    pub(crate) fn writev(&mut self, w: &mut World, t: usize, fd: u64, v: &[(u64, u64)], off: Option<u64>) -> Out {
        let o = self.open_of(t, fd)?;
        let b = self.gather(t, v)?;
        self.write(w, t, &o, &b, off).map_err(|e| self.patient(w, t, fd, 1, e))
    }

    fn dents(&mut self, w: &World, t: usize, fd: u64, a: u64, n: u64) -> Out {
        let o = self.open_of(t, fd)?;
        let mut o = o.borrow_mut();
        // La lista si fotografa all'inizio: chi cancella mentre legge non salta niente.
        if let Obj::Proc(d) = &o.obj {
            if o.pos == 0 {
                o.list = self.proc_list(d);
            }
        } else if let Obj::Inputs = o.obj {
            if o.pos == 0 {
                o.list = alloc::vec![(".".into(), 1 << 43, 4), ("..".into(), 1 << 43 | 1, 4)];
                o.list.extend(self.pads.names().map(|n| (format!("event{n}"), 1 << 43 | 64 + n as u64, 2)));
            }
        } else {
            let Obj::Dir(d) = o.obj else { return Err(Halt::E(ENOTDIR)) };
            if o.pos == 0 {
                o.list = alloc::vec![(".".into(), d, 4), ("..".into(), w.files.parent(d), 4)];
                o.list.extend(w.files.list(d).into_iter().map(|(n, i)| (n, i, w.files.stat(i).map_or(0, |s| match s.what { What::Dir => 4, What::File => 8, What::Link => 10 }))));
            }
        }
        let mut b = Vec::new();
        while let Some((name, i, ty)) = o.list.get(o.pos as usize) {
            let len = (19 + name.len() + 1).next_multiple_of(8);
            if b.len() + len > n as usize {
                if b.is_empty() {
                    return Err(Halt::E(EINVAL));
                }
                break;
            }
            let s = b.len();
            b.extend(pack(&[(i + 1, 8), (o.pos + 1, 8), (len as u64, 2), (*ty, 1)]));
            b.extend(name.as_bytes());
            b.resize(s + len, 0);
            o.pos += 1;
        }
        self.m(t)?.write(a, &b)?;
        Ok(b.len() as u64)
    }

    pub(crate) fn seek(&mut self, w: &World, t: usize, fd: u64, off: i64, how: u64) -> Out {
        let o = self.open_of(t, fd)?;
        let mut o = o.borrow_mut();
        let size = match &o.obj {
            Obj::File(i) => w.files.stat(*i).ok_or(EIO)?.size as i64,
            Obj::Text(x) => x.len() as i64,
            Obj::Dir(_) | Obj::Proc(_) | Obj::Inputs => o.list.len() as i64,
            Obj::Null | Obj::Zero | Obj::Random => return Ok(0),
            _ => return Err(Halt::E(ESPIPE)),
        };
        let to = match how {
            0 => Some(off),
            1 => off.checked_add(o.pos as i64),
            2 => off.checked_add(size),
            3 | 4 if off >= size => return Err(Halt::E(ENXIO)),
            3 => Some(off),
            4 => Some(size),
            _ => None,
        };
        o.pos = to.filter(|&x| x >= 0).ok_or(EINVAL)? as u64;
        Ok(o.pos)
    }

    fn rename(&mut self, w: &mut World, t: usize, a: [u64; 5]) -> Out {
        let (old, new) = (self.text(t, a[1])?, self.text(t, a[3])?);
        if a[4] & !1 != 0 {
            return Err(Halt::E(EINVAL));
        }
        let (f, g) = (self.base(t, a[0], &old)?, self.base(t, a[2], &new)?);
        let (d, n) = Self::place(w, f, &old)?;
        let id = w.files.child(d, &n).ok_or(ENOENT)?;
        let (d, n) = Self::place(w, g, &new)?;
        let dir = w.files.stat(id).ok_or(ENOENT)?.what == What::Dir;
        let (mut up, root) = (d, w.files.root());
        while dir && up != root {
            if up == id {
                return Err(Halt::E(EINVAL));
            }
            up = w.files.parent(up);
        }
        if let Some(o) = w.files.child(d, &n) {
            if o == id {
                return Ok(0);
            }
            match (dir, w.files.stat(o).is_some_and(|s| s.what == What::Dir)) {
                _ if a[4] & 1 != 0 => return Err(Halt::E(EEXIST)),
                (true, false) => return Err(Halt::E(ENOTDIR)),
                (false, true) => return Err(Halt::E(EISDIR)),
                _ => w.files.remove(o)?,
            }
            self.orphans.push(o);
        }
        w.files.rename(id, d, &n)?;
        self.moved(w, id, d, &n);
        Ok(0)
    }

    /// Spostato in un altro mondo un file cambia numero: quello di prima resta solo per chi l'ha aperto.
    pub(crate) fn moved(&mut self, w: &World, id: u64, d: u64, n: &str) {
        if w.files.child(d, n) != Some(id) {
            self.orphans.push(id);
        }
    }

    fn unlink(&mut self, w: &mut World, t: usize, dir: u64, path: u64, rmdir: bool) -> Out {
        let path = self.text(t, path)?;
        let from = self.base(t, dir, &path)?;
        let (d, n) = Self::place(w, from, &path).map_err(|e| if e == EEXIST { EINVAL } else { e })?;
        let id = w.files.child(d, &n).ok_or(ENOENT)?;
        match (rmdir, w.files.stat(id).ok_or(ENOENT)?.what == What::Dir) {
            (true, false) => Err(Halt::E(ENOTDIR)),
            (false, true) => Err(Halt::E(EISDIR)),
            _ => {
                w.files.remove(id)?;
                self.fifos.remove(&id);
                self.orphans.push(id);
                Ok(0)
            }
        }
    }

    fn make(&mut self, w: &mut World, t: usize, dir: u64, path: u64, what: What, to: &str) -> Out {
        let path = self.text(t, path)?;
        let from = self.base(t, dir, &path)?;
        let (d, n) = Self::place(w, from, &path)?;
        let i = w.files.create(d, &n, what)?;
        if what == What::Link {
            w.files.write(i, 0, to.as_bytes())?;
        }
        self.changed(w, i);
        Ok(i)
    }

    /// Un file o una pipe con un nome; i dispositivi li fa solo il sistema.
    fn mknod(&mut self, w: &mut World, t: usize, dir: u64, path: u64, mode: u64) -> Out {
        if !matches!(mode & 0o170000, 0 | 0o10000 | 0o100000) {
            return Err(Halt::E(EPERM));
        }
        let i = self.make(w, t, dir, path, What::File, "")?;
        if mode & 0o170000 == 0o10000 {
            self.fifos.insert(i, Default::default());
        }
        Ok(0)
    }

    fn readlink(&mut self, w: &World, t: usize, dir: u64, path: u64, a: u64, n: u64) -> Out {
        let path = self.text(t, path)?;
        let to = if let Some(o) = self.special(w, t, &path)? {
            // `/proc/self/exe` e simili portano al file vero.
            match o {
                Obj::File(i) | Obj::Dir(i) if path.starts_with("/proc/") => Self::full(w, i),
                Obj::Tty(_) if path.starts_with("/proc/") => "/dev/tty".into(),
                Obj::Pty(p, _, show) if path.starts_with("/proc/") => if show { "/dev/ptmx".into() } else { format!("/dev/pts/{}", p.n) },
                o if path.starts_with("/proc/") && path.contains("/fd/") => {
                    let m = self.meta(w, &o)?;
                    match o {
                        Obj::Null => "/dev/null".into(),
                        Obj::Binder(_) => "/dev/binder".into(),
                        Obj::Zero => "/dev/zero".into(),
                        Obj::Random => "/dev/urandom".into(),
                        Obj::Text(_) | Obj::Proc(_) => "/proc".into(),
                        Obj::Pipe(..) | Obj::Unix(_) | Obj::Sock(_) => format!("{}:[{}]", if m.mode & 0o170000 == 0o140000 { "socket" } else { "pipe" }, m.ino),
                        o => format!("anon_inode:[{}]", match o { Obj::Event(..) => "eventfd", Obj::Timer(_) => "timerfd", Obj::Signals(_) => "signalfd", Obj::Child(..) => "pidfd", _ => "eventpoll" }),
                    }
                }
                _ => return Err(Halt::E(EINVAL)),
            }
        } else {
            let from = self.base(t, dir, &path)?;
            w.files.link(Self::walk(w, from, &path, false, 0)?).ok_or(EINVAL)?
        };
        let k = to.len().min(n as usize);
        self.m(t)?.write(a, &to.as_bytes()[..k])?;
        Ok(k as u64)
    }

    /// I segnali di `mask` che aspettano nel processo `pid`.
    fn caught(&self, mask: u64, pid: i32) -> u64 {
        mask & self.tasks.iter().filter(|x| x.pid == pid).fold(self.procs.get(&pid).map_or(0, |p| p.pending), |s, x| s | x.pending)
    }

    /// Eventi pronti: 1 si legge, 4 si scrive, 8 errore, 16 l'altro capo ha chiuso.
    pub(crate) fn ready(&self, w: &World, o: &Open) -> u64 {
        match &o.obj {
            Obj::Tty(_) => 4 | self.term.typed() as u64,
            Obj::Pty(p, _, show) => p.ready(*show),
            Obj::Pipe(i, o) => {
                let i = i.as_ref().map_or(0, |End(p, _)| !p.borrow().buf.is_empty() as u64 | if p.borrow().writers.strong_count() == 0 { 1 | 16 } else { 0 });
                i | o.as_ref().map_or(0, |End(p, _)| if p.borrow().readers.strong_count() == 0 { if p.borrow().who < 0 { 4 } else { 4 | 8 } } else if p.borrow().buf.len() < 65536 { 4 } else { 0 })
            }
            Obj::Event(c, _) => 4 | (c.get() > 0) as u64,
            Obj::Signals(c) => (self.caught(c.get().0, c.get().1) != 0) as u64,
            Obj::Child(_, c) => (c.get() != 0) as u64,
            Obj::Timer(c) => (c.get().0 != 0 && (w.mono)() >= c.get().0) as u64,
            Obj::Sock(s) => s.borrow().ready(w),
            Obj::Input(p) => p.ready(),
            Obj::Unix(n) => n.borrow().ready(),
            Obj::Binder(id) => self.binder.ready(**id) as u64,
            Obj::Dsp(d) => d.as_ref().map_or(0, |d| 4 * d.borrow().ready() as u64),
            Obj::Watch(v) => v.borrow().values().any(|x| x.open.upgrade().is_some_and(|o| o.try_borrow().is_ok_and(|o| self.news(w, x, &o).1))) as u64,
            _ => 5,
        }
    }

    /// Che cosa c'è di pronto per chi guarda (gli eventi, quante volte ci si è provato, quanto è arrivato), e se va detto.
    fn news(&self, w: &World, x: &Watch, o: &Open) -> ((u64, u32, u64), bool) {
        let come = match &o.obj {
            Obj::Pipe(Some(End(p, _)), _) => p.borrow().got + p.borrow().buf.len() as u64,
            Obj::Event(c, _) => c.get(),
            Obj::Input(p) => p.waiting(),
            Obj::Pty(p, _, true) => p.term.borrow().out.len() as u64,
            Obj::Pty(p, ..) => p.term.borrow().input.len() as u64,
            _ => 0,
        };
        let now = (self.ready(w, o) & (x.events | 0x18), o.tries, come);
        (now, now.0 != 0 && !(x.events >> 31 & 1 != 0 && x.seen == now))
    }

    fn epoll_ctl(&mut self, t: usize, a: [u64; 6]) -> Out {
        let (e, o) = (self.open_of(t, a[0])?, self.open_of(t, a[2])?);
        let (e, fd) = (e.borrow(), a[2] as u32 as u64);
        let Obj::Watch(v) = &e.obj else { return Err(Halt::E(EINVAL)) };
        // I file veri sono sempre pronti: Linux li rifiuta e i programmi se lo aspettano.
        if matches!(o.try_borrow().map_err(|_| EINVAL)?.obj, Obj::File(_) | Obj::Dir(_)) {
            return Err(Halt::E(EPERM));
        }
        let mut v = v.borrow_mut();
        v.retain(|_, x| x.open.strong_count() > 0);
        let there = v.get(&fd).is_some_and(|x| x.open.as_ptr() == Rc::as_ptr(&o));
        match a[1] {
            1 if there => Err(Halt::E(EEXIST)),
            2 | 3 if !there => Err(Halt::E(ENOENT)),
            2 => {
                v.remove(&fd);
                Ok(0)
            }
            1 | 3 => {
                let b = self.m(t)?.get(a[3], 12)?;
                v.insert(fd, Watch { open: Rc::downgrade(&o), events: le(&b, 0, 4), data: le(&b, 4, 8), seen: (0, 0, 0) });
                Ok(0)
            }
            _ => Err(Halt::E(EINVAL)),
        }
    }

    fn epoll_wait(&mut self, w: &World, t: usize, fd: u64, a: u64, max: u64, ns: Option<u64>) -> Out {
        let e = self.open_of(t, fd)?;
        let e = e.borrow();
        let Obj::Watch(v) = &e.obj else { return Err(Halt::E(EINVAL)) };
        let mut b = Vec::new();
        for x in v.borrow_mut().values_mut() {
            let Some(o) = x.open.upgrade() else { continue };
            let Ok(o) = o.try_borrow() else { continue };
            let (now, tell) = self.news(w, x, &o);
            if tell && b.len() < max as usize * 12 {
                b.extend(pack(&[(now.0, 4), (x.data, 8)]));
                x.seen = now;
                if x.events >> 30 & 1 != 0 {
                    // EPOLLONESHOT: muto finché non lo si riarma.
                    (x.events, x.seen) = (1 << 31, (0x18, now.1, now.2));
                }
            } else if now.0 == 0 {
                x.seen = now;
            }
        }
        if b.is_empty() {
            self.nap(w, t, ns)?;
        }
        self.m(t)?.write(a, &b)?;
        Ok(b.len() as u64 / 12)
    }

    /// Aspetta fino a `ns` da adesso (sempre, se manca); poi torna.
    /// `itimerspec` ad `a`: quando scatta (0: mai) e ogni quanto.
    fn spec(&mut self, w: &World, t: usize, a: u64, abs: bool, real: bool) -> Result<(u64, u64), i64> {
        let (every, first) = (time(self.m(t)?, a, 1)?.ok_or(EFAULT)?, time(self.m(t)?, a + 16, 1)?.unwrap_or(0));
        let now = (w.mono)();
        Ok((if first == 0 { 0 } else if abs { first.saturating_sub(if real { w.real } else { 0 }).max(1) } else { now + first }, every))
    }

    /// Il contrario: quanto manca.
    fn put_spec(&mut self, w: &World, t: usize, a: u64, (at, every): (u64, u64)) -> Result<(), i64> {
        let left = if at == 0 { 0 } else { at.saturating_sub((w.mono)()).max(1) };
        if a == 0 { Ok(()) } else { self.m(t)?.write(a, &words(&[every / 1_000_000_000, every % 1_000_000_000, left / 1_000_000_000, left % 1_000_000_000])) }
    }

    pub(crate) fn nap(&mut self, w: &World, t: usize, ns: Option<u64>) -> Result<(), Halt> {
        let now = (w.mono)();
        let x = &mut self.tasks[t];
        if x.until.is_none() {
            x.until = ns.map(|n| now.saturating_add(n));
        }
        if x.until.is_some_and(|u| now >= u) { Ok(()) } else { Err(Halt::Wait) }
    }

    /// `ppoll` e `pselect` cambiano i segnali bloccati solo mentre aspettano.
    fn hold(&mut self, t: usize, a: u64) -> Result<(), i64> {
        if a != 0 && self.tasks[t].held.is_none() {
            let m = self.m(t)?.u64(a)?;
            let x = &mut self.tasks[t];
            x.held = Some(core::mem::replace(&mut x.mask, m & !NEVER));
        }
        Ok(())
    }

    fn poll(&mut self, w: &World, t: usize, a: u64, n: u64, ns: Option<u64>) -> Out {
        if n > FOPEN as u64 {
            return Err(Halt::E(EINVAL));
        }
        let mut b = self.m(t)?.get(a, n * 8)?;
        let mut count = 0;
        for c in b.chunks_mut(8) {
            let fd = le(c, 0, 4) as i32;
            let r = match self.open_of(t, fd as u64) {
                _ if fd < 0 => 0,
                Ok(o) => self.ready(w, &o.borrow()) & (le(c, 4, 2) | 0x18),
                Err(_) => 0x20,
            };
            c[6..].copy_from_slice(&(r as u16).to_le_bytes());
            count += (r != 0) as u64;
        }
        if count == 0 {
            self.nap(w, t, ns)?;
        }
        self.m(t)?.write(a, &b)?;
        Ok(count)
    }

    fn select(&mut self, w: &World, t: usize, n: u64, sets: [u64; 3], ns: Option<u64>) -> Out {
        if n > FOPEN as u64 {
            return Err(Halt::E(EINVAL));
        }
        let len = n.div_ceil(64) * 8;
        let mut out = Vec::new();
        let mut count = 0;
        for (a, want) in sets.into_iter().zip([1 | 16 | 8, 4 | 8, 0]).filter(|x| x.0 != 0) {
            let mut b = self.m(t)?.get(a, len)?;
            for fd in 0..n as usize {
                if b[fd / 8] >> (fd % 8) & 1 != 0 {
                    let o = self.open_of(t, fd as u64)?;
                    if self.ready(w, &o.borrow()) & want != 0 {
                        count += 1;
                    } else {
                        b[fd / 8] &= !(1 << (fd % 8));
                    }
                }
            }
            out.push((a, b));
        }
        if count == 0 {
            self.nap(w, t, ns)?;
        }
        for (a, b) in out {
            self.m(t)?.write(a, &b)?;
        }
        Ok(count)
    }

    // ---- Memoria ----

    fn mmap(&mut self, w: &mut World, t: usize, a: [u64; 6]) -> Out {
        let [at, len, prot, flags, fd, off] = a;
        let prot = self.m(t)?.wants(prot) as u8;
        let (mut binder, mut sound) = (None, None);
        let file = if flags & 0x20 != 0 {
            None
        } else {
            let o = self.open_of(t, fd)?;
            let o = o.borrow();
            match o.obj {
                Obj::File(i) if o.flags & 3 != 1 && off % PAGE == 0 => Some(i),
                Obj::Zero => None,
                // La zona di arrivo: memoria sua, che il programma può solo leggere.
                Obj::Binder(ref id) if prot & W == 0 && self.binder.owns(**id, self.tasks[t].pid) => {
                    binder = Some(**id);
                    None
                }
                Obj::Binder(_) => return Err(Halt::E(EPERM)),
                Obj::Dsp(Some(ref d)) => {
                    sound = Some(self.oss_ring(w, d, len)?);
                    None
                }
                Obj::File(_) => return Err(Halt::E(EACCES)),
                _ => return Err(Halt::E(ENODEV)),
            }
        };
        // Memoria in comune: chi tiene lo stesso file vede le stesse pagine, che tornano nel file quando non le tiene più
        // nessuno (`settle`).
        let shared = flags & 3 != 2;
        if file.is_some() && shared && prot & W != 0 && self.open_of(t, fd)?.borrow().flags & 3 != 2 {
            return Err(Halt::E(EACCES));
        }
        if let (Some(i), true, true) = (file, shared, prot & W != 0) {
            self.sealed(i, SEAL_WRITE)?;
        }
        let m = &mut self.procs.get_mut(&self.tasks[t].pid).ok_or(ESRCH)?.mem;
        let at = if flags & 0x100000 != 0 {
            if !m.is_free(at, len) {
                return Err(Halt::E(EEXIST));
            }
            at
        } else if flags & 0x10 != 0 || at != 0 && at % PAGE == 0 && m.is_free(at, len) {
            at
        } else {
            // `MAP_32BIT`: chi tiene i puntatori in 32 bit (ART) li vuole sotto i 2 GB.
            m.free(len, if flags & 0x40 != 0 { 1 << 31 } else { m.top })?
        };
        m.map(at, len, prot)?;
        match file {
            _ if shared => {
                if let Some(f) = file {
                    m.back(at, f, off);
                }
                m.share(at, file.map_or_else(|| sound.unwrap_or_default(), |f| self.maps.entry(f).or_default().clone()), off);
            }
            // Quello che si legge soltanto arriva dal file quando serve; il resto subito.
            Some(f) if prot & W == 0 => m.back(at, f, off),
            Some(f) => Self::map_file(&mut self.cache, &self.maps, w, m, at, len, f, off)?,
            None => {}
        }
        if let Some(id) = binder {
            self.binder.mapped(id, self.tasks[t].pid, at, len);
        }
        Ok(at)
    }

    // ---- Processi ----

    fn clone_task(&mut self, now: u64, t: usize, flags: u64, stack: u64, ptid: u64, ctid: u64, tls: u64) -> Out {
        let thread = flags & 0x10000 != 0;
        if thread && flags & 0x100 == 0 || flags & 0x80000 != 0 && tls >= USER {
            return Err(Halt::E(EINVAL));
        }
        if self.tasks.len() >= 256 {
            return Err(Halt::E(EAGAIN));
        }
        let tid = self.pid();
        // `CLONE_PIDFD`: il padre lo ha già in mano, il figlio non lo vede.
        let (fds, done) = (if thread { Vec::new() } else { self.p(t)?.fds.clone() }, Rc::new(Cell::new(0)));
        if flags & 0x1000 != 0 && !thread {
            let fd = self.add(t, Obj::Child(tid, done.clone()), 0x80002)?;
            self.m(t)?.write(ptid, &(fd as u32).to_le_bytes())?;
        }
        let mut x = self.tasks[t].clone();
        (x.tid, x.pending, x.sent, x.robust, x.clear_tid) = (tid, 0, (0, 0), 0, if flags & 0x200000 != 0 { ctid } else { 0 });
        let c = &mut x.cpu.regs;
        (c[RAX], c[RIP]) = (0, c[RIP] + 2);
        if stack != 0 {
            c[RSP] = stack;
        }
        if flags & 0x80000 != 0 {
            x.cpu.fs = tls;
        }
        let p = self.p(t)?;
        if flags & 0x100000 != 0 {
            p.mem.write(ptid, &(tid as u32).to_le_bytes())?;
        }
        let me = p.pid;
        if thread {
            x.alt = [0; 3];
            if flags & 0x1000000 != 0 {
                p.mem.write(ctid, &(tid as u32).to_le_bytes())?;
            }
        } else {
            // `vfork`: il padre è fermo, quindi la memoria si presta invece di copiarla.
            let lent = flags & 0x4100 == 0x4100;
            let (mem, space) = if lent { (core::mem::take(&mut p.mem), core::mem::replace(&mut p.space, u32::MAX)) } else { (p.mem.fork(), u32::MAX) };
            let mut q = Proc { win: None, pid: tid, parent: me, group: p.group, own: p.own.clone(), space, mem, fds, cwd: p.cwd, exe: p.exe, name: p.name.clone(), args: p.args.clone(), umask: p.umask, pending: 0, alarm: None, timers: BTreeMap::new(), fired: Vec::new(), actions: p.actions.clone(), done, zombie: None, vfork: (flags & 0x4000 != 0).then_some(me), lent, born: now, ran: 0, alone: p.alone, root: p.root };
            if flags & 0x1000000 != 0 {
                q.mem.write(ctid, &(tid as u32).to_le_bytes())?;
            }
            x.pid = tid;
            self.procs.insert(tid, q);
        }
        self.tasks.push(x);
        Ok(tid as u64)
    }

    fn exec(&mut self, w: &mut World, t: usize, path: u64, argv: u64, envp: u64) -> Out {
        let path = self.text(t, path)?;
        let mut lists = [Vec::new(), Vec::new()];
        for (v, a) in lists.iter_mut().zip([argv, envp]) {
            let m = self.m(t)?;
            while a != 0 && v.len() < 4096 {
                match m.nums(a + v.len() as u64 * m.long(), 1)?[0] {
                    0 => break,
                    s => v.push(m.cstr(s, 128 << 10)?),
                }
            }
        }
        let [args, env] = lists;
        let path = match self.special(w, t, &path)? {
            Some(Obj::File(i)) => Self::full(w, i),
            Some(_) => return Err(Halt::E(EACCES)),
            None => path,
        };
        let cwd = self.p(t)?.cwd;
        // I servizi che partono dopo (`dbus`) hanno l'ambiente dell'app, com'è dopo i suoi script.
        if self.tasks[t].pid == self.root {
            self.env = env.clone();
        }
        let img = self.load(w, cwd, &path, args, env, 0)?;
        let mut x = self.tasks.remove(t);
        self.tasks.retain(|y| y.pid != x.pid);
        self.give_back(x.pid);
        let p = self.procs.get_mut(&x.pid).ok_or(ESRCH)?;
        // Le tabelle con le pagine di prima si buttano: farne di nuove costa meno che svuotarle.
        if p.space != u32::MAX {
            self.gone.push(core::mem::replace(&mut p.space, u32::MAX));
        }
        (p.mem, p.exe, p.name, p.args, p.win) = (img.mem, img.exe, img.name, img.args, img.win);
        p.fds.iter_mut().for_each(|f| if f.as_ref().is_some_and(|f| f.cloexec) { *f = None });
        p.actions.retain(|_, a| a[0] == 1);
        p.timers.clear();
        (x.tid, x.cpu, x.clear_tid, x.robust, x.alt) = (x.pid, img.cpu, 0, 0, [0; 3]);
        x.saved.clear();
        self.tasks.insert(t.min(self.tasks.len()), x);
        Err(Halt::Gone)
    }

    /// Il processo di un `pidfd`.
    fn child(&mut self, t: usize, fd: u64) -> Result<i32, i64> {
        match self.open_of(t, fd)?.borrow().obj { Obj::Child(p, _) => Ok(p), _ => Err(EBADF) }
    }

    /// Un figlio finito e il suo stato; `None` se con `WNOHANG` non ce n'è. Con `WNOWAIT` resta lì.
    /// Chi è finito, come, e quanto ha girato.
    fn wait(&mut self, t: usize, who: i32, opts: u64) -> Result<Option<(i32, i32, u64)>, Halt> {
        let (me, group) = { let p = self.p(t)?; (p.pid, p.group) };
        let mut kids = self.procs.values().filter(|c| c.parent == me && match who { -1 => true, 0 => c.group == group, p if p > 0 => c.pid == p, g => c.group == -g }).peekable();
        if kids.peek().is_none() {
            return Err(Halt::E(ECHILD));
        }
        let Some((pid, z, ran)) = kids.find_map(|c| Some((c.pid, c.zombie?, c.ran))) else { return if opts & 1 != 0 { Ok(None) } else { Err(Halt::Wait) } };
        if opts & 0x1000000 == 0 {
            self.procs.remove(&pid);
        }
        Ok(Some((pid, z, ran)))
    }

    /// Sveglia fino a `n` thread fermi su `a`.
    pub(crate) fn wake(&mut self, pid: i32, a: u64, n: u64) -> u64 {
        self.move_futex(pid, a, n, None)
    }

    /// I primi `n` thread fermi su `a` si svegliano, o aspettano su `to`. In una memoria in comune lo stesso posto ha un
    /// indirizzo diverso in ogni programma: conta dove sta davvero.
    fn move_futex(&mut self, pid: i32, a: u64, n: u64, to: Option<u64>) -> u64 {
        let procs = &self.procs;
        let spot = |pid: i32, a: u64| procs.get(&pid).and_then(|p| p.mem.zone(a)).map_or((pid as usize, a), |(z, k)| (Rc::as_ptr(z) as usize, k));
        let here = spot(pid, a);
        self.tasks.iter_mut().filter(|x| x.futex.is_some_and(|b| b % PAGE == a % PAGE && spot(x.pid, b) == here)).take(n as usize).map(|x| x.futex = to).count() as u64
    }

    fn futex(&mut self, w: &World, t: usize, a: [u64; 6]) -> Out {
        let [at, op, val, tm, to, val3] = a;
        let pid = self.tasks[t].pid;
        let val = val as u32;
        match op & 0x7f {
            0 | 9 => {
                if !self.tasks[t].waiting {
                    if self.m(t)?.u32(at)? != val {
                        return Err(Halt::E(EAGAIN));
                    }
                    // WAIT dà un tempo da adesso, WAIT_BITSET un'ora precisa.
                    let mut end = time(self.m(t)?, tm, 1)?;
                    if op & 0x7f == 9 {
                        let now = (w.mono)() + if op & 256 != 0 { w.real } else { 0 };
                        end = end.map(|e| e.saturating_sub(now));
                    }
                    self.tasks[t].futex = Some(at);
                    return self.nap(w, t, end).map_or_else(Err, |_| Err(Halt::E(ETIMEDOUT)));
                }
                if self.tasks[t].futex.is_none() {
                    return Ok(0);
                }
                self.nap(w, t, None).map_or_else(Err, |_| Err(Halt::E(ETIMEDOUT)))
            }
            1 | 10 => Ok(self.wake(pid, at, val as u64)),
            k @ (3 | 4) => {
                if k == 4 && self.m(t)?.u32(at)? != val3 as u32 {
                    return Err(Halt::E(EAGAIN));
                }
                let n = self.wake(pid, at, val as u64);
                Ok(n + self.move_futex(pid, at, tm, Some(to)))
            }
            5 => {
                // WAKE_OP: cambia `to` e sveglia anche lì se il confronto riesce.
                let old = self.m(t)?.u32(to)?;
                let e = val3 as u32;
                let arg = |s: u32| ((e >> s & 0xfff) << 20) as i32 >> 20;
                let b = arg(12) as u32;
                let new = match e >> 28 & 7 { 0 => b, 1 => old.wrapping_add(b), 2 => old | b, 3 => old & !b, 4 => old ^ b, _ => return Err(Halt::E(ENOSYS)) };
                self.m(t)?.write(to, &new.to_le_bytes())?;
                let (x, y) = (old as i32, arg(0));
                let hit = match e >> 24 & 15 { 0 => x == y, 1 => x != y, 2 => x < y, 3 => x <= y, 4 => x > y, 5 => x >= y, _ => false };
                Ok(self.wake(pid, at, val as u64) + if hit { self.wake(pid, to, tm) } else { 0 })
            }
            _ => Err(Halt::E(ENOSYS)),
        }
    }

    /// I lucchetti di un thread che muore: ci si scrive che il padrone non c'è più, e il primo in fila si sveglia.
    pub(crate) fn unlock(&mut self, pid: i32, tid: i32, head: u64) -> Result<(), i64> {
        if head == 0 {
            return Ok(());
        }
        let m = &mut self.procs.get_mut(&pid).ok_or(ESRCH)?.mem;
        // Il primo della lista, quanto dista il lucchetto, e quello che stava prendendo.
        let (small, v) = (m.long() == 4, m.nums(head, 3)?);
        let (mut at, off, last, mut free) = (v[0], v[1], v[2], Vec::new());
        // Un elenco guasto può girare in tondo.
        for _ in 0..2048 {
            if at & !1 == head {
                break;
            }
            free.push(at);
            at = m.nums(at & !1, 1)?[0];
        }
        free.push(last);
        for e in free.into_iter().filter(|e| e & !1 != 0) {
            let a = (e & !1).wrapping_add(off) & if small { u32::MAX as u64 } else { u64::MAX };
            let m = &mut self.procs.get_mut(&pid).ok_or(ESRCH)?.mem;
            let v = m.u32(a)?;
            if v & 0x3FFF_FFFF == tid as u32 {
                m.write(a, &(v & 0x8000_0000 | 0x4000_0000).to_le_bytes())?;
                self.wake(pid, a, 1);
            }
        }
        Ok(())
    }

    /// Un thread finisce: chi lo aspetta (`pthread_join`) si sveglia. L'ultimo chiude il processo.
    pub(crate) fn leave(&mut self, t: usize, code: u64) -> Out {
        let x = self.tasks.remove(t);
        let _ = self.unlock(x.pid, x.tid, x.robust);
        if !self.tasks.iter().any(|y| y.pid == x.pid) {
            self.end(x.pid, (code as i32 & 0xff) << 8);
        } else if x.clear_tid != 0 {
            if let Some(p) = self.procs.get_mut(&x.pid) {
                let _ = p.mem.write(x.clear_tid, &[0; 4]);
            }
            self.wake(x.pid, x.clear_tid, 1);
        }
        Err(Halt::Gone)
    }

    fn send(&mut self, t: usize, who: i32, sig: u64) -> Out {
        let (me, group) = { let p = self.p(t)?; (p.pid, p.group) };
        if sig > 64 {
            return Err(Halt::E(EINVAL));
        }
        let to: Vec<i32> = self.procs.values().filter(|p| match who { -1 => p.pid != me, 0 => p.group == group, n if n > 0 => p.pid == n, g => p.group == -g }).map(|p| p.pid).collect();
        if to.is_empty() {
            return Err(Halt::E(ESRCH));
        }
        if sig != 0 {
            to.into_iter().for_each(|p| self.post(p, sig));
        }
        Ok(0)
    }

    fn spy(&mut self, t: usize, pid: i32, [to, n, from, k]: [u64; 4]) -> Out {
        let (to, from) = (self.iov(t, to, n)?, self.iov(t, from, k)?);
        let mem = &mut self.procs.get_mut(&pid).ok_or(ESRCH)?.mem;
        // Si ferma al primo pezzo che non c'è.
        let mut b = Vec::new();
        for (a, n) in from {
            match mem.get(a, n.min(crate::CHUNK - b.len() as u64)) {
                Ok(v) => b.extend(v),
                Err(_) => break,
            }
        }
        if b.is_empty() {
            return Err(Halt::E(EFAULT));
        }
        let mut done = 0;
        for (a, n) in to {
            let k = (n as usize).min(b.len() - done);
            self.m(t)?.write(a, &b[done..done + k])?;
            done += k;
        }
        Ok(done as u64)
    }

    fn send_task(&mut self, t: usize, tid: i32, sig: u64) -> Out {
        if sig > 64 {
            return Err(Halt::E(EINVAL));
        }
        let me = self.tasks[t].pid;
        let x = self.tasks.iter_mut().find(|x| x.tid == tid).ok_or(ESRCH)?;
        if sig != 0 {
            x.pending |= 1 << (sig - 1);
            x.sent = (x.sent.0 | 1 << (sig - 1), me);
        }
        Ok(0)
    }

    fn ioctl(&mut self, w: &World, t: usize, fd: u64, req: u64, a: u64) -> Out {
        let o = self.open_of(t, fd)?;
        let req = req as u32;
        let binder = if let Obj::Binder(ref id) = o.borrow().obj { Some(**id) } else { None };
        if let Some(id) = binder.filter(|_| req >> 8 & 0xff == b'b' as u32) {
            return self.binder_ctl(t, &o, id, req, a);
        }
        match (req, &o.borrow().obj) {
            (0x5421, _) => {}
            (0x5450 | 0x5451, _) => {
                if let Some(Some(f)) = self.p(t)?.fds.get_mut(fd as usize) {
                    f.cloexec = req == 0x5451;
                }
                return Ok(0);
            }
            (0x541B, Obj::Pipe(Some(End(p, _)), _)) => {
                let n = p.borrow().buf.len() as u32;
                return Ok(self.m(t)?.write(a, &n.to_le_bytes()).map(|_| 0)?);
            }
            (0x541B, Obj::Sock(s)) => {
                let n = s.borrow_mut().have(w) as u32;
                return Ok(self.m(t)?.write(a, &n.to_le_bytes()).map(|_| 0)?);
            }
            // Le richieste di evdev sono di tipo `E`; quanti byte ci stanno lo dice la richiesta.
            (_, Obj::Input(p)) if req >> 8 & 0xFF == 0x45 => {
                let arg = if req >> 31 == 0 && req & 0xFF != 0x81 { self.m(t)?.get(a, (req >> 16 & 0x3FFF).min(48) as u64)? } else { Vec::new() };
                let (b, r) = p.ctl(req, a, &arg, &mut self.pads.rumble)?;
                self.m(t)?.write(a, &b)?;
                return Ok(r);
            }
            (_, Obj::Pty(..)) => {}
            (_, Obj::Tty(_)) if self.term.tty.is_some() => {}
            (_, Obj::Dsp(d)) => {
                let d = d.clone();
                return self.oss_ctl(w, t, d.as_ref(), req, a);
            }
            _ => return Err(Halt::E(ENOTTY)),
        }
        if req == 0x5421 {
            let on = self.m(t)?.u32(a)? != 0;
            let mut o = o.borrow_mut();
            o.flags = o.flags & !0x800 | if on { 0x800 } else { 0 };
            return Ok(0);
        }
        let o = o.borrow().obj.clone();
        self.tty_ctl(t, &o, req, a)
    }

    fn fcntl(&mut self, t: usize, fd: u64, cmd: u64, a: u64) -> Out {
        let o = self.open_of(t, fd)?;
        let i = fd as u32 as usize;
        match cmd {
            0 | 1030 if a as usize >= FOPEN => Err(Halt::E(EINVAL)),
            0 | 1030 => self.put_fd(t, o, cmd == 1030, a as usize),
            1 => Ok(self.p(t)?.fds[i].as_ref().is_some_and(|f| f.cloexec) as u64),
            2 => {
                self.p(t)?.fds[i].iter_mut().for_each(|f| f.cloexec = a & 1 != 0);
                Ok(0)
            }
            3 => Ok(o.borrow().flags & !0x800C0 | 0x8000),
            4 => {
                let mut o = o.borrow_mut();
                o.flags = o.flags & !0xC00 | a & 0xC00;
                Ok(0)
            }
            // Blocchi sui file: nessun altro li usa, sono sempre liberi.
            5 => Ok(self.m(t)?.write(a, &2u16.to_le_bytes()).map(|_| 0)?),
            6 | 7 | 8 | 9 => Ok(0),
            1031 | 1032 => Ok(65536),
            1033 | 1034 => {
                let o = o.borrow();
                let s = match o.obj { Obj::File(i) => self.seals.get_mut(&i), _ => None }.ok_or(EINVAL)?;
                if cmd == 1034 {
                    return Ok(*s as u64);
                }
                if *s & SEAL != 0 || o.flags & 3 == 0 {
                    return Err(Halt::E(EPERM));
                }
                *s |= a as u32 & 0x3F;
                Ok(0)
            }
            _ => Err(Halt::E(EINVAL)),
        }
    }

    fn dup_to(&mut self, t: usize, from: u64, to: u64, cloexec: bool) -> Out {
        let open = self.open_of(t, from)?;
        let i = to as u32 as usize;
        if i >= FOPEN {
            return Err(Halt::E(EBADF));
        }
        let v = &mut self.p(t)?.fds;
        if v.len() <= i {
            v.resize(i + 1, None);
        }
        v[i] = Some(Fd { open, cloexec });
        Ok(to)
    }

    /// I due capi di un tubo nuovo: chi legge e chi scrive.
    pub(crate) fn pipe_two(&mut self, t: usize, flags: u64) -> Result<(u64, u64), Halt> {
        let (r, x) = tube();
        let i = self.add(t, Obj::Pipe(Some(r), None), flags & 0x80800)?;
        Ok((i, self.add(t, Obj::Pipe(None, Some(x)), flags & 0x80800 | 1)?))
    }

    fn pipe(&mut self, t: usize, a: u64, flags: u64) -> Out {
        let (i, o) = self.pipe_two(t, flags)?;
        self.m(t)?.write(a, &pack(&[(i, 4), (o, 4)]))?;
        Ok(0)
    }

    fn socketpair(&mut self, t: usize, a: [u64; 6]) -> Out {
        if a[0] != 1 {
            return Err(Halt::E(EAFNOSUPPORT));
        }
        let [(r, y), (s, x)] = socket(self.tasks[t].pid, a[1] & 0xf != 1);
        let i = self.add(t, Obj::Pipe(Some(r), Some(y)), a[1] & 0x80800 | 2)?;
        let o = self.add(t, Obj::Pipe(Some(s), Some(x)), a[1] & 0x80800 | 2)?;
        self.m(t)?.write(a[3], &pack(&[(i, 4), (o, 4)]))?;
        Ok(0)
    }

    fn uname(&mut self, t: usize, a: u64) -> Out {
        let mut b = [0u8; 390];
        let cpu = if self.m(t)?.long() == 4 { "i686" } else { "x86_64" };
        for (c, s) in b.chunks_mut(65).zip(["Linux", "haiku", "6.1.0", "#1 HaikuOS", cpu, "(none)"]) {
            c[..s.len()].copy_from_slice(s.as_bytes());
        }
        self.m(t)?.write(a, &b)?;
        Ok(0)
    }

    pub(crate) fn syscall(&mut self, w: &mut World, t: usize, nr: u64, a: [u64; 6]) -> Out {
        const HERE: u64 = -100i64 as u64;
        let now = (w.mono)();
        let zero = |r: Result<(), i64>| r.map(|_| 0).map_err(Halt::E);
        match nr {
            0 => self.readv(w, t, a[0], &[(a[1], a[2])], None),
            1 => self.writev(w, t, a[0], &[(a[1], a[2])], None),
            17 => self.readv(w, t, a[0], &[(a[1], a[2])], Some(a[3])),
            18 => self.writev(w, t, a[0], &[(a[1], a[2])], Some(a[3])),
            19 | 295 => {
                let v = self.iov(t, a[1], a[2])?;
                self.readv(w, t, a[0], &v, (nr == 295).then_some(a[3]))
            }
            20 | 296 => {
                let v = self.iov(t, a[1], a[2])?;
                self.writev(w, t, a[0], &v, (nr == 296).then_some(a[3]))
            }
            2 => self.open(w, t, HERE, a[0], a[1], a[2]),
            85 => self.open(w, t, HERE, a[0], 0x241, a[1]),
            257 => self.open(w, t, a[0], a[1], a[2], a[3]),
            3 => {
                let o = self.open_of(t, a[0])?;
                // Chi chiude il suono di una volta aspetta che finisca.
                if matches!(&o.borrow().obj, Obj::Dsp(Some(d)) if Rc::strong_count(&o) == 2 && !d.borrow_mut().drain()) {
                    return Err(Halt::Wait);
                }
                self.p(t)?.fds[a[0] as u32 as usize] = None;
                Ok(0)
            }
            436 => {
                let v = &mut self.p(t)?.fds;
                let (s, e) = (a[0] as u32 as usize, (a[1] as u32 as usize).saturating_add(1).min(v.len()));
                for f in v.iter_mut().take(e).skip(s) {
                    if a[2] & 4 == 0 { *f = None } else { f.iter_mut().for_each(|f| f.cloexec = true) }
                }
                Ok(0)
            }
            4 | 6 => {
                let p = self.text(t, a[0])?;
                let o = self.find(w, t, HERE, &p, nr == 4, false)?;
                self.stat(w, t, &o, a[1])
            }
            5 => {
                let o = self.open_of(t, a[0])?.borrow().obj.clone();
                self.stat(w, t, &o, a[1])
            }
            262 | 332 => {
                let p = if a[1] == 0 { String::new() } else { self.text(t, a[1])? };
                let flags = if nr == 262 { a[3] } else { a[2] };
                let o = self.find(w, t, a[0], &p, flags & 0x100 == 0, flags & 0x1000 != 0)?;
                if nr == 262 { self.stat(w, t, &o, a[2]) } else { self.statx(w, t, &o, a[4]) }
            }
            21 | 269 | 439 => {
                let (d, p, m) = if nr == 21 { (HERE, a[0], a[1]) } else { (a[0], a[1], a[2]) };
                let p = self.text(t, p)?;
                let o = self.find(w, t, d, &p, true, false)?;
                let mode = self.meta(w, &o)?.mode;
                if m & 1 != 0 && mode & 0o111 == 0 || m & 2 != 0 && mode & 0o222 == 0 { Err(Halt::E(EACCES)) } else { Ok(0) }
            }
            7 | 271 => {
                let ns = if nr == 7 { (a[2] as i32 >= 0).then_some(a[2] as u32 as u64 * 1_000_000) } else { time(self.m(t)?, a[2], 1)? };
                if nr == 271 {
                    self.hold(t, a[3])?;
                }
                self.poll(w, t, a[0], a[1], ns)
            }
            23 | 270 => {
                let ns = time(self.m(t)?, a[4], if nr == 23 { 1000 } else { 1 })?;
                if nr == 270 && a[5] != 0 {
                    let m = self.m(t)?.u64(a[5])?;
                    self.hold(t, m)?;
                }
                self.select(w, t, a[0], [a[1], a[2], a[3]], ns)
            }
            8 => self.seek(w, t, a[0], a[1] as i64, a[2]),
            9 => self.mmap(w, t, a),
            10 => {
                let p = self.m(t)?.wants(a[2]) as u8;
                if p & W != 0 && a[0] % PAGE == 0 {
                    let q = self.procs.get_mut(&self.tasks[t].pid).ok_or(ESRCH)?;
                    for x in q.mem.missing(a[0], a[1]) {
                        Self::fetch(&mut self.cache, &self.maps, w, &mut q.mem, x);
                    }
                }
                zero(if a[1] == 0 { Ok(()) } else { self.m(t)?.protect(a[0], a[1], p) })
            }
            11 => zero(self.m(t)?.unmap(a[0], a[1])),
            12 => Ok(self.m(t)?.set_brk(a[0])),
            25 => Ok(self.m(t)?.remap(a[0], a[1], a[2], a[3], a[4])?),
            26 => {
                // Solo chi vuole i dati al sicuro adesso (`MS_SYNC`).
                if a[2] & 4 != 0 {
                    self.flush(w, t, a[0])?;
                }
                Ok(0)
            }
            149..=152 => Ok(0),
            27 => {
                // `mincore`: chi la chiama vuole sapere se un puntatore è buono.
                let (m, n) = (self.m(t)?, a[1].div_ceil(PAGE));
                if a[0] % PAGE != 0 || n > 1 << 20 {
                    return Err(Halt::E(EINVAL));
                }
                if (0..n).any(|k| !m.has(a[0].wrapping_add(k * PAGE))) {
                    return Err(Halt::E(ENOMEM));
                }
                zero(m.write(a[2], &alloc::vec![1; n as usize]))
            }
            28 => {
                if a[2] == 4 && a[1] > 0 {
                    self.m(t)?.discard(a[0], a[1])?;
                }
                Ok(0)
            }
            13 => {
                if !(1..=64).contains(&a[0]) || a[1] != 0 && NEVER >> (a[0] - 1) & 1 != 0 {
                    return Err(Halt::E(EINVAL));
                }
                let p = self.p(t)?;
                let old = p.act(a[0]);
                if a[1] != 0 {
                    let b = p.mem.get(a[1], 32)?;
                    p.actions.insert(a[0], [0, 8, 16, 24].map(|o| le(&b, o, 8)));
                }
                if a[2] != 0 {
                    p.mem.write(a[2], &words(&old))?;
                }
                Ok(0)
            }
            14 => {
                let old = self.tasks[t].mask;
                if a[1] != 0 {
                    let s = self.m(t)?.u64(a[1])?;
                    self.tasks[t].mask = match a[0] { 0 => old | s, 1 => old & !s, 2 => s, _ => return Err(Halt::E(EINVAL)) } & !NEVER;
                }
                if a[2] != 0 {
                    self.m(t)?.write(a[2], &old.to_le_bytes())?;
                }
                Ok(0)
            }
            15 => self.sigreturn(t),
            127 => {
                let v = self.p(t)?.pending | self.tasks[t].pending;
                zero(self.m(t)?.write(a[0], &v.to_le_bytes()))
            }
            34 => Err(Halt::Wait),
            // Aspetta uno di questi segnali e lo prende, senza il suo gestore.
            128 => {
                let (set, ns) = (self.m(t)?.u64(a[0])?, time(self.m(t)?, a[2], 1)?);
                let (mine, p) = (self.tasks[t].pending, self.p(t)?);
                let got = set & (mine | p.pending);
                if got == 0 {
                    self.nap(w, t, ns)?;
                    return Err(Halt::E(EAGAIN));
                }
                let sig = got.trailing_zeros() as u64 + 1;
                let val = p.fired.iter().position(|f| f.0 == sig).map(|i| p.fired.remove(i).1);
                if !p.fired.iter().any(|f| f.0 == sig) {
                    p.pending &= !(1 << (sig - 1));
                    self.tasks[t].pending &= !(1 << (sig - 1));
                }
                if a[1] != 0 {
                    // Il codice dice se viene da un timer, che porta il suo valore.
                    let mut b = words(&[sig, val.map_or(0, |_| -2i32 as u32 as u64), 0, val.unwrap_or(0)]);
                    b.resize(128, 0);
                    self.m(t)?.write(a[1], &b)?;
                }
                Ok(sig)
            }
            222 => {
                let (mut sig, mut to, mut val) = (14, 0, 0);
                if a[1] != 0 {
                    let b = self.m(t)?.get(a[1], 24)?;
                    let how = le(&b, 12, 4);
                    (val, sig) = (le(&b, 0, 8), if how == 1 { 0 } else { le(&b, 8, 4) });
                    to = if how == 4 { le(&b, 16, 4) } else { 0 };
                }
                if sig > 64 {
                    return Err(Halt::E(EINVAL));
                }
                let p = self.p(t)?;
                let id = (0..256).find(|i| !p.timers.contains_key(i)).ok_or(EAGAIN)?;
                p.timers.insert(id, ([sig, to, if a[1] == 0 { id } else { val }, 0, 0], a[0] == 0));
                zero(self.m(t)?.write(a[2], &(id as u32).to_le_bytes()))
            }
            223 | 224 => {
                let old = *self.p(t)?.timers.get(&a[0]).ok_or(EINVAL)?;
                if nr == 224 {
                    return zero(self.put_spec(w, t, a[1], (old.0[3], old.0[4])));
                }
                let new = self.spec(w, t, a[2], a[1] & 1 != 0, old.1)?;
                self.put_spec(w, t, a[3], (old.0[3], old.0[4]))?;
                if let Some(x) = self.p(t)?.timers.get_mut(&a[0]) {
                    (x.0[3], x.0[4]) = new;
                }
                Ok(0)
            }
            225 => Ok(0),
            226 => self.p(t)?.timers.remove(&a[0]).map(|_| 0).ok_or(Halt::E(EINVAL)),
            283 => self.add(t, Obj::Timer(Rc::new(Cell::new((0, 0, a[0] == 0)))), 2 | a[1] & 0x80800),
            286 | 287 => {
                let o = self.open_of(t, a[0])?;
                let Obj::Timer(c) = o.borrow().obj.clone() else { return Err(Halt::E(EINVAL)) };
                let (at, every, real) = c.get();
                if nr == 287 {
                    return zero(self.put_spec(w, t, a[1], (at, every)));
                }
                let new = self.spec(w, t, a[2], a[1] & 1 != 0, real)?;
                self.put_spec(w, t, a[3], (at, every))?;
                c.set((new.0, new.1, real));
                Ok(0)
            }
            130 => {
                self.hold(t, a[0])?;
                Err(Halt::Wait)
            }
            213 | 291 => self.add(t, Obj::Watch(Rc::default()), 2 | if nr == 291 { a[0] & 0x80000 } else { 0 }),
            233 => self.epoll_ctl(t, a),
            232 | 281 | 441 => {
                let ns = if nr == 441 { time(self.m(t)?, a[3], 1)? } else { (a[3] as i32 >= 0).then_some(a[3] as u32 as u64 * 1_000_000) };
                if nr != 232 {
                    self.hold(t, a[4])?;
                }
                self.epoll_wait(w, t, a[0], a[1], a[2].min(1024), ns)
            }
            282 | 289 => {
                let (mask, f) = (self.m(t)?.u64(a[1])? & !NEVER, if nr == 289 { a[3] & 0x80800 } else { 0 });
                let to = (mask, self.tasks[t].pid);
                if a[0] as i32 == -1 {
                    return self.add(t, Obj::Signals(Rc::new(Cell::new(to))), 2 | f);
                }
                let o = self.open_of(t, a[0])?;
                let Obj::Signals(c) = &o.borrow().obj else { return Err(Halt::E(EINVAL)) };
                c.set(to);
                Ok(a[0])
            }
            284 | 290 => {
                let f = if nr == 290 { a[1] & 0xFFFF_FFFF } else { 0 };
                if f & !0x80801 != 0 {
                    return Err(Halt::E(EINVAL));
                }
                self.add(t, Obj::Event(Rc::new(Cell::new(a[0] as u32 as u64)), f & 1 != 0), 2 | f & 0x80800)
            }
            131 => {
                let old = self.tasks[t].alt;
                let new = if a[0] != 0 { Some(self.m(t)?.get(a[0], 24)?) } else { None };
                if a[1] != 0 {
                    self.m(t)?.write(a[1], &words(&[old[0], if old[2] == 0 { 2 } else { 0 }, old[2]]))?;
                }
                if let Some(b) = new {
                    let v = [le(&b, 0, 8), 0, le(&b, 16, 8)];
                    self.tasks[t].alt = if b[8] & 2 != 0 || v[0].checked_add(v[2]).is_none() { [0; 3] } else { v };
                }
                Ok(0)
            }
            16 => self.ioctl(w, t, a[0], a[1], a[2]),
            22 => self.pipe(t, a[0], 0),
            293 => self.pipe(t, a[0], a[1]),
            32 => {
                let o = self.open_of(t, a[0])?;
                self.put_fd(t, o, false, 0)
            }
            33 if a[0] as u32 == a[1] as u32 => self.open_of(t, a[0]).map(|_| a[1]).map_err(Halt::E),
            33 | 292 => self.dup_to(t, a[0], a[1], a[2] & 0x80000 != 0 && nr == 292),
            72 => self.fcntl(t, a[0], a[1], a[2]),
            24 | 73..=75 | 162 | 306 | 221 | 277 => Ok(0),
            29..=31 | 64..=67 | 220 => self.sysv(w, t, nr, a),
            35 | 230 => {
                let (clk, req, abs) = if nr == 35 { (1, a[0], false) } else { (a[0], a[2], a[1] & 1 != 0) };
                let mut d = time(self.m(t)?, req, 1)?.ok_or(EFAULT)?;
                if abs {
                    d = d.saturating_sub(now + if clk == 0 { w.real } else { 0 });
                }
                self.nap(w, t, Some(d)).map(|_| 0)
            }
            36 => zero(self.m(t)?.write(a[1], &[0; 32])),
            37 | 38 => {
                let p = self.p(t)?;
                let left = p.alarm.map_or(0, |x| x.0.saturating_sub(now).max(1));
                let (every, first) = if nr == 37 {
                    (0, a[0] as u32 as u64 * 1_000_000_000)
                } else if a[0] != 0 {
                    return Err(Halt::E(EINVAL));
                } else {
                    (time(&mut p.mem, a[1], 1000)?.unwrap_or(0), time(&mut p.mem, a[1] + 16, 1000)?.unwrap_or(0))
                };
                p.alarm = (first > 0).then_some((now + first, every));
                if nr == 37 {
                    return Ok(left.div_ceil(1_000_000_000));
                }
                if a[2] != 0 {
                    p.mem.write(a[2], &words(&[0, 0, left / 1_000_000_000, left % 1_000_000_000 / 1000]))?;
                }
                Ok(0)
            }
            39 => Ok(self.tasks[t].pid as u64),
            186 => Ok(self.tasks[t].tid as u64),
            // Il primo processo ha per padre chi lo ha avviato, che non è `init` (1): chi legge 1 si crede orfano e si chiude.
            110 => Ok(if self.tasks[t].pid == self.root { self.root - 1 } else { self.p(t)?.parent } as u64),
            102 | 104 | 107 | 108 | 122 | 123 => Ok(if self.p(t)?.root { 0 } else { UID }),
            118 | 120 => {
                let u = if self.p(t)?.root { 0 } else { UID as u32 };
                for x in &a[..3] {
                    self.m(t)?.write(*x, &u.to_le_bytes())?;
                }
                Ok(0)
            }
            105 | 106 | 113 | 114 | 116 | 117 | 119 => Ok(0),
            115 => Ok(0),
            // Nessun privilegio.
            125 => zero(if a[1] == 0 { Ok(()) } else { self.m(t)?.write(a[1], &[0; 24]) }),
            // `capset`: non c'è niente da togliere.
            126 => Ok(0),
            // `inotify`: si accetta tutto ma non arriva niente, e chi guarda una cartella si aggiorna quando glielo dicono.
            253 | 294 => self.add(t, Obj::Event(Rc::new(Cell::new(0)), false), if nr == 294 { a[0] & 0x80800 } else { 0 }),
            254 => {
                let p = self.text(t, a[1])?;
                Ok(self.id(w, t, HERE, &p, true)? & 0x7FFF_FFFF)
            }
            255 => Ok(0),
            // Niente rete: chi la chiede sa che il tipo di socket non c'è.
            53 => self.socketpair(t, a),
            41..=55 | 288 | 299 | 307 => self.net(w, t, nr, a),
            // `sendfile`, `splice`: chi le prova ripiega su `read` e `write`.
            40 | 275 => Err(Halt::E(EINVAL)),
            56 => self.clone_task(now, t, a[0], a[1], a[2], a[3], a[4]),
            57 => self.clone_task(now, t, 0, 0, 0, 0, 0),
            58 => self.clone_task(now, t, 0x4100, 0, 0, 0, 0),
            59 => self.exec(w, t, a[0], a[1], a[2]),
            60 => self.leave(t, a[0]),
            231 => {
                let p = self.tasks[t].pid;
                self.end(p, (a[0] as i32 & 0xff) << 8);
                Err(Halt::Gone)
            }
            61 => {
                let Some((pid, z, ran)) = self.wait(t, a[0] as i32, a[2])? else { return Ok(0) };
                if a[1] != 0 {
                    self.m(t)?.write(a[1], &z.to_le_bytes())?;
                }
                if a[3] != 0 {
                    self.m(t)?.write(a[3], &usage(ran))?;
                }
                Ok(pid as u64)
            }
            247 => {
                let who = match a[0] { 0 => -1, 1 if a[1] != 0 => a[1] as i32, 2 => -(a[1] as i32), 3 => self.child(t, a[1])?, _ => return Err(Halt::E(EINVAL)) };
                // `siginfo_t`: SIGCHLD, come è finito (uscito o ucciso), chi, e con che codice.
                let (pid, z, _) = self.wait(t, who, a[3])?.unwrap_or_default();
                let (how, code) = if z & 127 == 0 { (1, z >> 8 & 255) } else { (2, z & 127) };
                let i = if pid == 0 { [0; 7] } else { [17, 0, how, 0, pid, UID as i32, code] };
                if a[2] != 0 {
                    self.m(t)?.write(a[2], &i.map(i32::to_le_bytes).concat())?;
                }
                Ok(0)
            }
            62 => self.send(t, a[0] as i32, a[1]),
            424 => { let p = self.child(t, a[0])?; self.send(t, p, a[1]) }
            434 => self.pidfd(t, a[0] as i32, a[1] & 0x800),
            200 => self.send_task(t, a[0] as i32, a[1]),
            234 => self.send_task(t, a[1] as i32, a[2]),
            // `rt_tgsigqueueinfo`: così `bionic` si ferma quando dà un errore fatale.
            297 => self.send_task(t, a[1] as i32, a[2]),
            // `process_vm_readv`: ART legge così quello che non sa se c'è.
            310 => self.spy(t, a[0] as i32, [a[1], a[2], a[3], a[4]]),
            63 => self.uname(t, a[0]),
            76 | 77 => {
                let id = if nr == 76 {
                    let p = self.text(t, a[0])?;
                    self.id(w, t, HERE, &p, true)?
                } else {
                    match self.open_of(t, a[0])?.borrow().obj { Obj::File(i) => i, _ => return Err(Halt::E(EINVAL)) }
                };
                let size = w.files.stat(id).ok_or(EIO)?.size;
                self.sealed(id, if a[1] < size { SEAL_SHRINK } else if a[1] > size { SEAL_GROW } else { 0 })?;
                self.resize_file(w, id, a[1])?;
                self.changed(w, id);
                Ok(0)
            }
            217 => self.dents(w, t, a[0], a[1], a[2]),
            79 => {
                let mut b = Self::full(w, self.p(t)?.cwd).into_bytes();
                b.push(0);
                if b.len() > a[1] as usize {
                    return Err(Halt::E(ERANGE));
                }
                self.m(t)?.write(a[0], &b)?;
                Ok(b.len() as u64)
            }
            80 | 81 => {
                let o = if nr == 80 {
                    let p = self.text(t, a[0])?;
                    self.find(w, t, HERE, &p, true, false)?
                } else {
                    self.open_of(t, a[0])?.borrow().obj.clone()
                };
                let Obj::Dir(d) = o else { return Err(Halt::E(ENOTDIR)) };
                self.p(t)?.cwd = d;
                Ok(0)
            }
            82 => self.rename(w, t, [HERE, a[0], HERE, a[1], 0]),
            264 => self.rename(w, t, [a[0], a[1], a[2], a[3], 0]),
            316 => self.rename(w, t, [a[0], a[1], a[2], a[3], a[4]]),
            83 => self.make(w, t, HERE, a[0], What::Dir, "").map(|_| 0),
            258 => self.make(w, t, a[0], a[1], What::Dir, "").map(|_| 0),
            133 => self.mknod(w, t, HERE, a[0], a[1]),
            259 => self.mknod(w, t, a[0], a[1], a[2]),
            88 | 266 => {
                let to = self.text(t, a[0])?;
                let (d, p) = if nr == 88 { (HERE, a[1]) } else { (a[1], a[2]) };
                self.make(w, t, d, p, What::Link, &to).map(|_| 0)
            }
            84 => self.unlink(w, t, HERE, a[0], true),
            87 => self.unlink(w, t, HERE, a[0], false),
            263 => self.unlink(w, t, a[0], a[1], a[2] & 0x200 != 0),
            // Niente collegamenti fisici, ma chi scrive un file accanto e poi gli dà il nome vero (`link`, poi `unlink`) ci
            // riesce: il file prende il nome nuovo, e in quello vecchio resta un collegamento.
            86 | 265 => {
                let a = if nr == 86 { [HERE, a[0], HERE, a[1]] } else { [a[0], a[1], a[2], a[3]] };
                let (old, new) = (self.text(t, a[1])?, self.text(t, a[3])?);
                let id = self.id(w, t, a[0], &old, false)?;
                if w.files.stat(id).is_none_or(|s| s.what != What::File) {
                    return Err(Halt::E(EPERM));
                }
                self.rename(w, t, [a[0], a[1], a[2], a[3], 1])?;
                let (f, g) = (self.base(t, a[0], &old)?, self.base(t, a[2], &new)?);
                let to = Self::full(w, Self::walk(w, g, &new, false, 0)?);
                let (d, n) = Self::place(w, f, &old)?;
                let l = w.files.create(d, &n, What::Link)?;
                w.files.write(l, 0, to.as_bytes())?;
                self.changed(w, l);
                Ok(0)
            }
            89 => self.readlink(w, t, HERE, a[0], a[1], a[2]),
            267 => self.readlink(w, t, a[0], a[1], a[2], a[3]),
            90 | 268 | 452 => {
                let (d, p, m) = if nr == 90 { (HERE, a[0], a[1]) } else { (a[0], a[1], a[2]) };
                let p = self.text(t, p)?;
                let i = self.id(w, t, d, &p, true)?;
                w.files.set_exec(i, m & 0o111 != 0);
                Ok(0)
            }
            91 => {
                if let Obj::File(i) = self.open_of(t, a[0])?.borrow().obj {
                    w.files.set_exec(i, a[1] & 0o111 != 0);
                }
                Ok(0)
            }
            92..=94 | 260 => Ok(0),
            95 => Ok(core::mem::replace(&mut self.p(t)?.umask, a[0] & 0o777)),
            // `unshare`: una rete tutta sua, cioè nessuna, e utenti suoi, dove è l'amministratore.
            272 => {
                let p = self.p(t)?;
                (p.alone, p.root) = (p.alone || a[0] & 0x4000_0000 != 0, p.root || a[0] & 0x1000_0000 != 0);
                // L'amministratore (`zygote`) può anche il resto: i file sono già solo i suoi, non c'è niente da separare.
                if a[0] & !0x5000_0000 == 0 || p.root { Ok(0) } else { Err(Halt::E(EPERM)) }
            }
            // `ioprio_set`, `seccomp`.
            251 => Ok(0),
            317 if self.p(t)?.root => Ok(0),
            // `mount` e `umount` dell'amministratore: si accettano, l'albero è già come deve essere.
            165 | 166 => if self.p(t)?.root { Ok(0) } else { Err(Halt::E(EPERM)) },
            96 => {
                let n = w.real + now;
                zero(if a[0] == 0 { Ok(()) } else { self.m(t)?.write(a[0], &words(&[n / 1_000_000_000, n % 1_000_000_000 / 1000])) })
            }
            201 => {
                let s = (w.real + now) / 1_000_000_000;
                if a[0] != 0 {
                    self.m(t)?.write(a[0], &s.to_le_bytes())?;
                }
                Ok(s)
            }
            228 => {
                let n = match a[0] { 0 | 5 => w.real + now, 2 | 3 => self.p(t)?.ran, 1..=11 => now, _ if a[0] as i32 >= 0 => return Err(Halt::E(EINVAL)), _ => now };
                zero(self.m(t)?.write(a[1], &words(&[n / 1_000_000_000, n % 1_000_000_000])))
            }
            229 => zero(if a[1] == 0 { Ok(()) } else { self.m(t)?.write(a[1], &words(&[0, 1])) }),
            97 | 302 => {
                let (res, old) = if nr == 97 { (a[0], a[1]) } else { (a[1], a[3]) };
                let v = match res { 3 => [STACK, u64::MAX], 7 => [FOPEN as u64; 2], 4 => [0, 0], _ => [u64::MAX; 2] };
                zero(if old == 0 { Ok(()) } else { self.m(t)?.write(old, &words(&v)) })
            }
            160 => Ok(0),
            98 => {
                let ran = self.p(t)?.ran;
                zero(self.m(t)?.write(a[1], &usage(ran)))
            }
            99 => {
                let (all, used) = ((w.ram_mb as u64) << 20, self.ram_kb() as u64 * 1024);
                let b = [words(&[now / 1_000_000_000, 0, 0, 0, all, all.saturating_sub(used), 0, 0, 0, 0, self.procs.len() as u64, 0, 0]), pack(&[(1, 8)])].concat();
                zero(self.m(t)?.write(a[0], &b))
            }
            100 => {
                let n = now / 10_000_000;
                if a[0] != 0 {
                    let ran = self.p(t)?.ran / 10_000_000;
                    self.m(t)?.write(a[0], &words(&[ran, 0, 0, 0]))?;
                }
                Ok(n)
            }
            109 => {
                let me = self.tasks[t].pid;
                let pid = if a[0] == 0 { me } else { a[0] as i32 };
                let p = self.procs.get_mut(&pid).filter(|p| p.pid == me || p.parent == me).ok_or(ESRCH)?;
                p.group = if a[1] == 0 { pid } else { a[1] as i32 };
                Ok(0)
            }
            111 => Ok(self.p(t)?.group as u64),
            121 => {
                let pid = if a[0] == 0 { self.tasks[t].pid } else { a[0] as i32 };
                Ok(self.procs.get(&pid).ok_or(ESRCH)?.group as u64)
            }
            112 => {
                let p = self.p(t)?;
                if p.group == p.pid {
                    return Err(Halt::E(EPERM));
                }
                (p.group, p.own) = (p.pid, Some(Default::default()));
                Ok(p.pid as u64)
            }
            124 => Ok(self.root as u64),
            // Quanto posto c'è: Steam lo guarda prima di installare un gioco.
            137 | 138 => {
                let (free, all) = w.files.room().map_or((1 << 17, 1 << 18), |(f, a)| (f >> 12, a >> 12));
                zero(self.m(t)?.write(a[1], &words(&[0xEF53, 4096, all, free, free, 1 << 20, 1 << 19, 1, 255, 4096, 0, 0, 0, 0, 0])))
            }
            140 => Ok(20),
            141 | 142 | 144 | 145 | 203 => Ok(0),
            // Priorità di un thread: tutti uguali (`SCHED_OTHER`).
            143 => Ok(self.m(t)?.write(a[1], &[0; 4]).map(|_| 0)?),
            146 | 147 => Ok(if matches!(a[0], 1 | 2) { if nr == 146 { 99 } else { 1 } } else { 0 }),
            // In quale memoria stare: ce n'è una sola.
            237 | 238 => Ok(0),
            239 => {
                if a[0] != 0 {
                    self.m(t)?.write(a[0], &[0; 4])?;
                }
                Ok(0)
            }
            157 => match a[0] {
                15 => {
                    let n = self.m(t)?.cstr(a[1], 4096)?;
                    self.p(t)?.name = String::from_utf8_lossy(&n[..n.len().min(15)]).into_owned();
                    Ok(0)
                }
                16 => {
                    let mut n = self.p(t)?.name.clone().into_bytes();
                    n.resize(16, 0);
                    n[15] = 0;
                    zero(self.m(t)?.write(a[1], &n))
                }
                // Le capacità di Linux finiscono a 40: chi le lascia tutte conta finché non gli si dice che non ce ne sono più.
                23 | 24 if a[1] > 40 => Err(Halt::E(EINVAL)),
                1 | 3 | 4 | 23 | 38 | 39 => Ok(0),
                // Quello che l'amministratore fa prima di diventare un'app (`zygote`): privilegi da tenere o lasciare, filtri
                // sulle chiamate, precisione dei timer. Qui non ce ne sono da togliere.
                8 | 22 | 24 | 29 | 47 if self.p(t)?.root => Ok(0),
                _ => Err(Halt::E(EINVAL)),
            },
            158 => match a[0] {
                0x1001 if a[1] < USER => {
                    self.tasks[t].cpu.gs = a[1];
                    Ok(0)
                }
                0x1002 if a[1] < USER => {
                    self.tasks[t].cpu.fs = a[1];
                    Ok(0)
                }
                0x1003 => {
                    let f = self.tasks[t].cpu.fs;
                    zero(self.m(t)?.write(a[1], &f.to_le_bytes()))
                }
                _ => Err(Halt::E(EINVAL)),
            },
            202 => self.futex(w, t, a),
            204 => {
                let mask = (1u64 << w.cores.clamp(1, 63)) - 1;
                self.m(t)?.write(a[2], &mask.to_le_bytes())?;
                Ok(8)
            }
            218 => {
                self.tasks[t].clear_tid = a[0];
                Ok(self.tasks[t].tid as u64)
            }
            273 => {
                self.tasks[t].robust = a[0];
                Ok(0)
            }
            274 => {
                let x = if a[0] == 0 { Some(&self.tasks[t]) } else { self.tasks.iter().find(|x| x.tid as u64 == a[0]) };
                let r = x.ok_or(ESRCH)?.robust;
                self.m(t)?.write(a[1], &r.to_le_bytes())?;
                self.m(t)?.write(a[2], &24u64.to_le_bytes())?;
                Ok(0)
            }
            280 | 235 | 132 | 261 => {
                let (d, p) = match nr { 280 | 261 => (a[0], a[1]), _ => (HERE, a[0]) };
                let id = if p == 0 {
                    match self.open_of(t, d)?.borrow().obj { Obj::File(i) | Obj::Dir(i) => i, _ => return Ok(0) }
                } else {
                    let p = self.text(t, p)?;
                    match self.find(w, t, d, &p, nr != 280 || a[3] & 0x100 == 0, false)? { Obj::File(i) | Obj::Dir(i) => i, _ => return Ok(0) }
                };
                // Conta solo l'ora di modifica; UTIME_NOW e UTIME_OMIT hanno frazioni speciali.
                let at = match (nr, a[2]) { (280, x) if x != 0 => Some((self.m(t)?.u64(x + 16)?, self.m(t)?.u64(x + 24)?)), _ => None };
                match at {
                    Some((_, 0x3FFF_FFFE)) => {}
                    Some((s, n)) if n < 1_000_000_000 => w.files.touch(id, s.saturating_mul(1_000_000_000).saturating_add(n)),
                    _ => w.files.touch(id, w.real + now),
                }
                Ok(0)
            }
            319 => {
                // Chi prova con opzioni inventate vuole sapere se la chiamata c'è.
                if a[1] as u32 & 0x3FF_FFE0 != 0 {
                    return Err(Halt::E(EINVAL));
                }
                let o = self.memfd(w)?;
                if let Obj::File(i) = o.borrow().obj {
                    // Senza il permesso di sigillarlo (2) nasce già chiuso ai sigilli.
                    self.seals.insert(i, if a[1] & 2 != 0 { 0 } else { SEAL });
                }
                self.put_fd(t, o, a[1] & 1 != 0, 0)
            }
            285 => {
                let Obj::File(i) = self.open_of(t, a[0])?.borrow().obj else { return Err(Halt::E(ESPIPE)) };
                if a[1] != 0 {
                    return Err(Halt::E(EOPNOTSUPP));
                }
                let end = a[2].checked_add(a[3]).ok_or(EINVAL)?;
                if end > w.files.stat(i).ok_or(EIO)?.size {
                    self.sealed(i, SEAL_GROW)?;
                    self.resize_file(w, i, end)?;
                    self.changed(w, i);
                }
                Ok(0)
            }
            318 => {
                let n = a[1].min(1 << 20) as usize;
                let b = random(w, n);
                self.m(t)?.write(a[0], &b)?;
                Ok(n as u64)
            }
            // `getcpu`: un processore vale l'altro.
            309 => {
                for p in a[..2].iter().filter(|p| **p != 0) {
                    self.m(t)?.write(*p, &[0; 4])?;
                }
                Ok(0)
            }
            // Attributi estesi: non ce ne sono.
            188..=199 => Err(Halt::E(EOPNOTSUPP)),
            _ => {
                *self.unknown.entry(nr).or_default() += 1;
                Err(Halt::E(ENOSYS))
            }
        }
    }

    /// Processi e thread, con la chiamata in cui ognuno aspetta: per capire chi si è fermato.
    pub fn state(&self) -> String {
        self.tasks.iter().map(|t| format!("{} {} {} {:x?}\n", t.pid, t.tid, self.procs.get(&t.pid).map_or("", |p| &p.name), t.waiting.then_some([RAX, RDI, RSI, RDX].map(|r| t.cpu.regs[r])))).collect()
    }

    /// Quando si sveglia il primo che aspetta un'ora precisa.
    pub fn alarm(&self) -> Option<u64> {
        self.tasks.iter().filter(|t| t.waiting).filter_map(|t| t.until).min()
    }

    /// Le chiamate che mancavano al programma, da dire a chi lo ha avviato.
    pub fn missing(&self) -> String {
        self.unknown.iter().map(|(n, k)| format!("{n}×{k}")).collect::<Vec<_>>().join(" ").to_string()
    }
}

/// Una pipe nuova: capo che legge e capo che scrive.
pub(crate) fn tube() -> (End, End) {
    let (r, x) = (Rc::new(()), Rc::new(()));
    let p = Rc::new(RefCell::new(Pipe { readers: Rc::downgrade(&r), writers: Rc::downgrade(&x), ..Default::default() }));
    (End(p.clone(), r), End(p, x))
}

/// Un socket del processo `pid`: chi legge e chi scrive da una parte, e dall'altra. Con `packet` i messaggi restano interi.
pub(crate) fn socket(pid: i32, packet: bool) -> [(End, End); 2] {
    let ((r, x), (s, y)) = (tube(), tube());
    for e in [&r, &s] {
        let mut p = e.0.borrow_mut();
        (p.who, p.cuts) = (pid, packet.then(VecDeque::new));
    }
    [(r, y), (s, x)]
}

impl Open {
    /// Conta il tentativo; dà la risposta per quando non c'è niente da fare: `EAGAIN` a chi non vuole aspettare.
    pub(crate) fn dry(&mut self) -> Halt {
        self.tries = self.tries.wrapping_add(1);
        if self.flags & 0x800 != 0 { Halt::E(EAGAIN) } else { Halt::Wait }
    }
}

fn random(w: &mut World, n: usize) -> Vec<u8> {
    let mut v = Vec::with_capacity(n + 8);
    while v.len() < n {
        v.extend((w.random)().to_le_bytes());
    }
    v.truncate(n);
    v
}

impl Proc {
    /// Gestore di un segnale: `[funzione, opzioni, ritorno, segnali bloccati]`; funzione 0 = di fabbrica, 1 = ignora.
    fn act(&self, sig: u64) -> [u64; 4] {
        self.actions.get(&sig).copied().unwrap_or_default()
    }
}

// ---- Binder ----

impl Session {
    fn binder_ctl(&mut self, t: usize, o: &Rc<RefCell<Open>>, id: u32, req: u32, a: u64) -> Out {
        let (pid, tid) = (self.tasks[t].pid, self.tasks[t].tid);
        if !self.binder.owns(id, pid) {
            return Err(Halt::E(EINVAL));
        }
        match req {
            // `BINDER_WRITE_READ`: misura, consumati e indirizzo, per quello che si scrive e per quello che si legge.
            0xC030_6201 => {
                let mut h = self.m(t)?.get(a, 48)?;
                let [wn, wc, wp, rn, rc, rp]: [u64; 6] = core::array::from_fn(|i| le(&h, i * 8, 8));
                if wc < wn {
                    let cmds = self.m(t)?.get(wp.wrapping_add(wc), wn - wc)?;
                    let mut b = core::mem::take(&mut self.binder);
                    let (done, r) = b.write(self, id, tid, &cmds);
                    self.binder = b;
                    // Quello fatto si segna subito: se la chiamata si rifà, non si rifà da capo.
                    self.m(t)?.write(a + 8, &(wc + done as u64).to_le_bytes())?;
                    r?;
                    // Chi aspetta qualcosa riprovi.
                    self.moves += (done > 0) as u64;
                }
                if rc < rn {
                    match self.binder.read(id, tid, (rn - rc).min(4096) as usize) {
                        Some(v) => {
                            self.m(t)?.write(rp.wrapping_add(rc), &v)?;
                            h.copy_from_slice(&self.m(t)?.get(a, 48)?);
                            self.m(t)?.write(a + 32, &(rc + v.len() as u64).to_le_bytes())?;
                        }
                        None => return Err(o.borrow_mut().dry()),
                    }
                }
                Ok(0)
            }
            0xC004_6209 => Ok(self.m(t)?.write(a, &8u32.to_le_bytes()).map(|_| 0)?),
            0x4004_6205 => {
                let n = self.m(t)?.u32(a)?;
                self.binder.max_threads(id, n);
                Ok(0)
            }
            0x4004_6207 | 0x4018_620D => {
                let flags = if req == 0x4018_620D { le(&self.m(t)?.get(a, 24)?, 4, 4) as u32 } else { 0 };
                if self.binder.manage(id, flags) { Ok(0) } else { Err(Halt::E(EBUSY)) }
            }
            0x4004_6208 => {
                self.binder.exit(id, tid);
                Ok(0)
            }
            0xC018_620C => {
                let h = self.m(t)?.u32(a)?;
                let n = self.binder.holders(id, h).ok_or(EINVAL)?;
                Ok(self.m(t)?.write(a + 4, &pack(&[(n as u64, 4), (n as u64, 4)])).map(|_| 0)?)
            }
            // Avvisi sui troppi `oneway`: non li diamo.
            0x4004_6210 => Ok(0),
            _ => Err(Halt::E(EINVAL)),
        }
    }
}

impl crate::binder::Peers for Session {
    fn read(&mut self, pid: i32, at: u64, len: u64) -> Result<Vec<u8>, i64> {
        self.procs.get_mut(&pid).ok_or(ESRCH)?.mem.get(at, len)
    }

    fn put(&mut self, pid: i32, at: u64, b: &[u8]) -> Result<(), i64> {
        self.procs.get_mut(&pid).ok_or(ESRCH)?.mem.force(at, b)
    }

    fn dup(&mut self, from: i32, fd: u32, to: i32) -> Result<u32, i64> {
        let open = self.procs.get(&from).and_then(|p| p.fds.get(fd as usize)?.clone()).ok_or(EBADF)?.open;
        let v = &mut self.procs.get_mut(&to).ok_or(ESRCH)?.fds;
        let i = (0..FOPEN).find(|&i| v.get(i).is_none_or(|f| f.is_none())).ok_or(EMFILE)?;
        if v.len() <= i {
            v.resize(i + 1, None);
        }
        v[i] = Some(Fd { open, cloexec: true });
        Ok(i as u32)
    }
}
