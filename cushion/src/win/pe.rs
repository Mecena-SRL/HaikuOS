//! Il caricatore: mette in memoria un `.exe` e le librerie che vuole, e collega le funzioni. Una libreria può
//! essere del programma (accanto all'`.exe`) o una delle nostre (`apps/hcrt`, `apps/huser`); quelle di sistema non sono
//! file: ogni loro funzione è un passaggio verso `win_fn`.
use super::*;

/// La libreria C di Windows, scritta da noi: gira nel programma, non nel sistema.
#[cfg(target_arch = "x86_64")]
static HCRT: &[u8] = include_bytes!("../../../apps/bin/hcrt-x86_64.dll");
/// Finestre e disegno, anche questi nostri (`apps/huser`).
#[cfg(target_arch = "x86_64")]
static HUSER: &[u8] = include_bytes!("../../../apps/bin/huser-x86_64.dll");
#[cfg(not(target_arch = "x86_64"))]
static HCRT: &[u8] = &[];
#[cfg(not(target_arch = "x86_64"))]
static HUSER: &[u8] = &[];
/// Tetti: librerie che un programma può portarsi dietro, quante una dentro l'altra, funzioni collegate in tutto, sezioni
/// (le stesse di Windows). Il file lo scrive chiunque, e qui lavora il sistema.
const MODULES: usize = 64;
const DEPTH: usize = 12;
const LINKS: usize = 1 << 17;
const SECTIONS: u64 = 96;

#[derive(Clone, Default)]
pub(crate) struct Module {
    /// Nome del file, minuscolo.
    pub name: String,
    pub base: u64,
    len: u64,
    entry: u64,
    /// Sezioni: inizio, lunghezza, permessi.
    segs: Vec<(u64, u64, u8)>,
    exports: (u64, u64),
    imports: u64,
}

/// Da dove si leggono i byte.
#[derive(Clone, Copy)]
enum Src {
    File(u64),
    Own(&'static [u8]),
}

impl Src {
    fn read(self, w: &World, at: u64, n: u64) -> Result<Vec<u8>, i64> {
        match self {
            Src::File(f) if at.checked_add(n).is_some_and(|e| w.files.stat(f).is_some_and(|s| e <= s.size)) => {
                let mut v = vec![0; n as usize];
                (w.files.read(f, at, &mut v) == v.len()).then_some(v).ok_or(ENOEXEC)
            }
            Src::File(_) => Err(ENOEXEC),
            Src::Own(b) => b.get(at as usize..(at + n) as usize).map(<[u8]>::to_vec).ok_or(ENOEXEC),
        }
    }
    fn size(self, w: &World) -> u64 {
        match self {
            Src::File(f) => w.files.stat(f).map_or(0, |s| s.size),
            Src::Own(b) => b.len() as u64,
        }
    }
}

/// Vero se `dll` è una delle tante forme della libreria C di Microsoft.
fn is_crt(dll: &str) -> bool {
    ["api-ms-win-crt-", "msvcrt", "ucrtbase", "vcruntime"].iter().any(|p| dll.starts_with(p))
}

/// Vero se `dll` è una di quelle delle finestre e del disegno.
fn is_gui(dll: &str) -> bool {
    ["user32", "gdi32", "msimg32", "comctl32", "comdlg32"].iter().any(|p| dll.starts_with(p))
}

/// Il nome del nostro file che fa la libreria `dll`, e i suoi byte.
fn ours(dll: &str) -> Option<(&'static str, &'static [u8])> {
    if is_crt(dll) { Some(("hcrt.dll", HCRT)) } else if is_gui(dll) { Some(("huser.dll", HUSER)) } else { None }
}

/// Una libreria di sistema: niente file, solo funzioni nostre.
fn is_system(dll: &str) -> bool {
    const S: [&str; 18] = ["kernel32", "kernelbase", "ntdll", "advapi32", "ws2_32", "bcrypt", "crypt32", "secur32", "winmm", "powrprof", "shell32", "shlwapi", "ole32", "userenv", "dbghelp", "psapi", "iphlpapi", "version"];
    dll.starts_with("api-ms-win-") || S.iter().any(|s| dll.starts_with(s))
}

/// Vero se un programma può contare su `dll` (minuscolo): c'è già, o al suo posto ce n'è una nostra.
pub fn known_dll(dll: &str) -> bool {
    ours(dll).is_some() || is_system(dll)
}

/// `C:\X\Foo` → `foo.dll`.
fn dll_name(s: &str) -> String {
    let n = s.rsplit(['\\', '/']).next().unwrap_or(s).to_lowercase();
    if n.contains('.') { n } else { n + ".dll" }
}

impl Win {
    pub(crate) fn module(&self, name: &str) -> Option<&Module> {
        let n = dll_name(name);
        let n = ours(&n).map_or(&n[..], |o| o.0);
        self.modules.iter().find(|m| m.name == n)
    }

    /// Maniglia di una libreria già caricata, o di una di sistema (che vale come il programma).
    pub(crate) fn handle(&self, name: &str) -> Option<u64> {
        self.module(name).map(|m| m.base).or_else(|| known_dll(&dll_name(name)).then_some(self.base))
    }

    /// Mette in memoria i byte: tutto scrivibile finché `seal` non dà a ogni sezione i suoi permessi.
    fn place(&mut self, w: &World, mem: &mut Mem, src: Src, name: String, exe: bool) -> Result<(usize, u64), i64> {
        let h = src.read(w, 0, src.size(w).min(PAGE))?;
        let get = |o: usize, n: usize| h.get(o..o + n).map(|b| le(b, 0, n)).ok_or(ENOEXEC);
        let pe = get(0x3C, 4)? as usize;
        let opt = pe + 24;
        // PE32+, AMD64.
        if get(pe, 4)? != 0x4550 || get(pe + 4, 2)? != 0x8664 || get(opt, 2)? != 0x20B || self.modules.len() >= MODULES {
            return Err(ENOEXEC);
        }
        // Finestre (2) o console (3).
        if exe && !matches!(get(opt + 68, 2)?, 2 | 3) {
            return Err(ENOSYS);
        }
        let (entry, want, len, heads) = (get(opt + 16, 4)?, get(opt + 24, 8)?, get(opt + 56, 4)?, get(opt + 60, 4)?);
        let dir = |i: usize| Ok::<_, i64>((get(opt + 112 + 8 * i, 4)?, get(opt + 116 + 8 * i, 4)?));
        let (exports, imports, relocs, tls) = (dir(0)?, dir(1)?.0, dir(5)?, dir(9)?.0);
        if len == 0 || len > 1 << 30 {
            return Err(ENOEXEC);
        }
        let len = mem::up(len).ok_or(ENOEXEC)?;
        let fits = want % PAGE == 0 && want.checked_add(len).is_some_and(|e| e <= 1 << 39) && mem.is_free(want, len);
        let base = if fits { want } else if relocs.0 != 0 { mem.free(len, 1 << 39)? } else { return Err(ENOEXEC) };
        mem.map(base, len, R | W)?;
        let mut segs = vec![(0, heads.min(PAGE), R)];
        mem.write(base, &h[..h.len().min(heads as usize)])?;
        let sections = opt + get(pe + 20, 2)? as usize;
        for i in 0..get(pe + 6, 2)?.min(SECTIONS) as usize {
            let s = sections + i * 40;
            let c = get(s + 36, 4)?;
            let (vlen, va, raw, off) = (get(s + 8, 4)?, get(s + 12, 4)?, get(s + 16, 4)?, get(s + 20, 4)?);
            if vlen == 0 {
                continue;
            }
            if va % PAGE != 0 || va + vlen > len {
                return Err(ENOEXEC);
            }
            // A pezzi: la copia passa dalla memoria del sistema.
            let n = raw.min(vlen);
            for o in (0..n).step_by(CHUNK as usize) {
                mem.write(base + va + o, &src.read(w, off + o, (n - o).min(CHUNK))?)?;
            }
            segs.push((va, vlen, Mem::prot((c >> 29 & 1) * X as u64 | R as u64 | (c >> 31) * W as u64)?));
        }
        // Spostata da dov'era pensata: si correggono gli indirizzi scritti dentro.
        let (mut at, end) = (relocs.0, relocs.0 + relocs.1);
        while base != want && at + 8 <= end {
            let (page, size) = (mem.u32(base + at)? as u64, mem.u32(base + at + 4)? as u64);
            if size < 8 || at + size > end {
                return Err(ENOEXEC);
            }
            for e in mem.get(base + at + 8, size - 8)?.chunks_exact(2) {
                let e = u16::from_le_bytes([e[0], e[1]]) as u64;
                match e >> 12 {
                    0 => {}
                    10 => {
                        let a = base + page + (e & 0xFFF);
                        let v = mem.u64(a)?.wrapping_sub(want).wrapping_add(base);
                        mem.write(a, &v.to_le_bytes())?;
                    }
                    _ => return Err(ENOEXEC),
                }
            }
            at += size;
        }
        // Dati per thread (`__declspec(thread)`, `thread_local!`): ogni modulo ha un posto.
        if tls != 0 {
            let t = mem.get(base + tls, 40)?;
            let (start, end, index, zeros) = (le(&t, 0, 8), le(&t, 8, 8), le(&t, 16, 8), le(&t, 32, 4));
            let n = end.checked_sub(start).filter(|&n| n < 1 << 24).ok_or(ENOEXEC)?;
            mem.write(index, &(self.tls.len() as u32).to_le_bytes())?;
            self.tls.push((start, n, zeros.min(1 << 24)));
        }
        self.modules.push(Module { name, base, len, entry, segs, exports, imports });
        Ok((self.modules.len() - 1, get(opt + 72, 8)?))
    }

    /// Indirizzo della funzione `name` (o del numero `ord`) che il modulo `m` offre.
    pub(crate) fn export(&mut self, mem: &mut Mem, m: usize, name: &str, ord: u64, depth: u8) -> Result<Option<u64>, i64> {
        let (base, (dir, size)) = (self.modules[m].base, self.modules[m].exports);
        if dir == 0 || depth > 4 {
            return Ok(None);
        }
        let d = mem.get(base + dir, 40)?;
        let f = |o| le(&d, o, 4);
        let i = if name.is_empty() {
            ord.wrapping_sub(f(16))
        } else {
            // I nomi sono in ordine.
            let (mut lo, mut hi) = (0, f(24));
            loop {
                if lo >= hi {
                    return Ok(None);
                }
                let mid = (lo + hi) / 2;
                let at = mem.u32(base + f(32) + 4 * mid)? as u64;
                match mem.cstr(base + at, 512)?.as_slice().cmp(name.as_bytes()) {
                    core::cmp::Ordering::Less => lo = mid + 1,
                    core::cmp::Ordering::Greater => hi = mid,
                    core::cmp::Ordering::Equal => {
                        let b = mem.get(base + f(36) + 2 * mid, 2)?;
                        break u16::from_le_bytes([b[0], b[1]]) as u64;
                    }
                }
            }
        };
        if i >= f(20) {
            return Ok(None);
        }
        let rva = mem.u32(base + f(28) + 4 * i)? as u64;
        if !(dir..dir + size).contains(&rva) {
            return Ok((rva != 0).then_some(base + rva));
        }
        // Rimando a un'altra libreria: `KERNEL32.Sleep`.
        let to = String::from_utf8_lossy(&mem.cstr(base + rva, 512)?).into_owned();
        let (dll, name) = to.rsplit_once('.').ok_or(ENOEXEC)?;
        let n = dll_name(&(dll.to_lowercase() + ".dll"));
        match self.modules.iter().position(|x| x.name == n) {
            Some(m) => self.export(mem, m, name, 0, depth + 1),
            None => self.stub(mem, name).map(Some),
        }
    }

    /// La libreria `dll`, caricata adesso se serve; `None`: è di sistema, o non si trova.
    fn need(&mut self, w: &World, mem: &mut Mem, folder: u64, dll: &str, order: &mut Vec<usize>, depth: usize) -> Result<Option<usize>, i64> {
        let mut n = dll_name(dll);
        let src = if let Some((name, b)) = ours(&n) {
            n = name.into();
            Src::Own(b)
        } else {
            match w.files.child(folder, dll).or_else(|| w.files.list(folder).into_iter().find(|x| x.0.to_lowercase() == n).map(|x| x.1)) {
                Some(f) if !is_system(&n) => Src::File(f),
                _ => return Ok(None),
            }
        };
        if let Some(i) = self.modules.iter().position(|m| m.name == n) {
            return Ok(Some(i));
        }
        let (i, _) = self.place(w, mem, src, n, false)?;
        self.link(w, mem, folder, i, order, depth)?;
        Ok(Some(i))
    }

    /// Collega le funzioni importate dal modulo `i` e ne chiude le pagine. In `order` prima chi serve agli altri.
    fn link(&mut self, w: &World, mem: &mut Mem, folder: u64, i: usize, order: &mut Vec<usize>, depth: usize) -> Result<(), i64> {
        if depth > DEPTH {
            return Err(ENOEXEC);
        }
        let (base, mut d) = (self.modules[i].base, self.modules[i].imports);
        while d != 0 {
            let e = mem.get(base + d, 20)?;
            let (names, first) = (le(&e, 0, 4), le(&e, 16, 4));
            if first == 0 {
                break;
            }
            let dll = String::from_utf8_lossy(&mem.cstr(base + le(&e, 12, 4), 256)?).into_owned();
            let from = self.need(w, mem, folder, &dll, order, depth + 1)?;
            self.links += 1;
            for k in 0.. {
                if self.links > LINKS {
                    return Err(ENOEXEC);
                }
                self.links += 1;
                let t = mem.u64(base + if names != 0 { names } else { first } + k * 8)?;
                if t == 0 {
                    break;
                }
                let (name, ord) = if t >> 63 != 0 { (String::new(), t & 0xFFFF) } else { (String::from_utf8_lossy(&mem.cstr(base + (t & 0x7FFF_FFFF) + 2, 512)?).into_owned(), 0) };
                // Di sistema, ma non la fa il kernel: forse la fa la nostra libreria C, come `k_Nome`.
                let ours = from.is_none() && !name.is_empty() && NAMES.binary_search(&&*name).is_err();
                let hit = match if ours { self.need(w, mem, folder, "msvcrt.dll", order, depth + 1)? } else { from } {
                    Some(m) if ours => self.export(mem, m, &format!("k_{name}"), 0, 0)?,
                    Some(m) => self.export(mem, m, &name, ord, 0)?,
                    None => None,
                };
                let to = match hit {
                    Some(a) => a,
                    None if name.is_empty() => self.stub(mem, &format!("{dll} n. {ord}"))?,
                    None => self.stub(mem, &name)?,
                };
                mem.write(base + first + k * 8, &to.to_le_bytes())?;
            }
            d += 20;
        }
        let m = &self.modules[i];
        mem.protect(m.base, m.len, R)?;
        for &(va, n, p) in &m.segs {
            mem.protect(m.base + va, mem::up(n).ok_or(ENOEXEC)?, p)?;
        }
        order.push(i);
        Ok(())
    }
}

impl Session {
    /// Un `.exe` pronto a partire, con le sue librerie.
    pub(crate) fn load_pe(&mut self, w: &mut World, exe: u64, path: &str, mut args: Vec<Vec<u8>>, env: Vec<Vec<u8>>) -> Result<Loaded, i64> {
        let mut mem = Mem::default();
        (mem.stack, mem.top, mem.max) = (mem::TOP - PAGE, mem::TOP - (1 << 30), self.max_pages);
        let mut win = Win { exe: to_win(&Self::full(w, exe)), ..Win::default() };
        win.stubs = mem.free(STUBS, mem.top)?;
        mem.map(win.stubs, STUBS, R | W)?;
        win.stub(&mut mem, "ExitThread")?;
        win.stub(&mut mem, "HaikuHold")?;
        let (_, stack) = win.place(w, &mut mem, Src::File(exe), dll_name(&win.exe.clone()), true)?;
        win.base = win.modules[0].base;
        let (folder, mut order) = (w.files.parent(exe), Vec::new());
        win.link(w, &mut mem, folder, 0, &mut order, 0)?;
        mem.map(SHARED, PAGE, R)?;
        mem.poke(SHARED + 0x260, &pack(&[(BUILD, 4), (1, 4), (1, 4), (10, 4), (0, 4)]));
        // PEB, parametri, riga di comando e ambiente.
        win.env = env.iter().filter_map(|e| core::str::from_utf8(e).ok()?.split_once('=')).map(|(k, v)| (k.into(), if v.starts_with('/') && k != "PATH" { to_win(v) } else { v.into() })).collect();
        let home = win.env.iter().find(|e| e.0 == "HOME").map_or("C:\\tmp".into(), |e| e.1.clone());
        let (roaming, local) = (format!("{home}\\AppData\\Roaming"), format!("{home}\\AppData\\Local"));
        let mie = [("USERPROFILE", &home[..]), ("APPDATA", &roaming), ("LOCALAPPDATA", &local), ("TEMP", "C:\\tmp"), ("TMP", "C:\\tmp"), ("OS", "Windows_NT"), ("PROCESSOR_ARCHITECTURE", "AMD64"), ("SystemDrive", "C:"), ("SystemRoot", "C:\\Windows")];
        win.env.extend(mie.map(|(k, v)| (k.into(), v.into())));
        if let Some(a) = args.first_mut() {
            *a = win.exe.clone().into_bytes();
        }
        let cmd = wide(&command_line(&args));
        let mut envs: Vec<u8> = win.env.iter().flat_map(|(k, v)| wide(&format!("{k}={v}"))).collect();
        envs.extend([0, 0]);
        let image = wide(&win.exe);
        let n = mem::up(4 * PAGE + (cmd.len() + envs.len() + image.len()) as u64).ok_or(E2BIG)?;
        let at = mem.free(n, mem.top)?;
        mem.map(at, n, R | W)?;
        let (params, list) = (at + PAGE, at + 3 * PAGE);
        (win.peb, win.cmd) = (at, at + 4 * PAGE);
        win.envs = win.cmd + cmd.len() as u64;
        let img = win.envs + envs.len() as u64;
        mem.write(win.cmd, &cmd)?;
        mem.write(win.envs, &envs)?;
        mem.write(img, &image)?;
        for (o, v) in [(0x10, win.base), (0x20, params), (0x30, 0x1000_0000), (0x118, 10), (0x120, BUILD | 2 << 32)] {
            mem.write(at + o, &v.to_le_bytes())?;
        }
        let text = |b: &[u8]| (b.len() as u64 - 2) | (b.len().min(0xFFFF) as u64) << 16;
        for (o, v) in [(0x20, 4u64), (0x28, 8), (0x30, 12), (0x60, text(&image)), (0x68, img), (0x70, text(&cmd)), (0x78, win.cmd), (0x80, win.envs)] {
            mem.write(params + o, &v.to_le_bytes())?;
        }
        let mut entry = win.modules[0].base + win.modules[0].entry;
        // Con delle librerie si parte da `haiku_start` (`apps/hcrt`), che le prepara in ordine e poi va all'ingresso.
        if order.len() > 1 {
            let crt = win.need(w, &mut mem, folder, "msvcrt.dll", &mut order, 0)?.ok_or(ENOEXEC)?;
            order.retain(|&i| i != 0);
            let mut b = pack(&[(entry, 8), (order.len() as u64, 8)]);
            for m in order.iter().map(|&i| &win.modules[i]) {
                b.extend(pack(&[(m.base, 8), (if m.entry != 0 { m.base + m.entry } else { 0 }, 8)]));
            }
            mem.write(list, &b)?;
            entry = win.export(&mut mem, crt, "haiku_start", 0, 0)?.ok_or(ENOEXEC)?;
        }
        mem.protect(win.stubs, STUBS, R | X)?;
        let pid = self.next;
        let mut cpu = win.thread(&mut mem, pid, pid, entry, at, stack)?;
        cpu.regs[RDX] = list;
        let name = path.rsplit('/').next().unwrap_or(path).into();
        Ok(Loaded { mem, cpu, exe, name, args, win: Some(Box::new(win)) })
    }
}
