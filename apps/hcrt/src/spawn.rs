//! Programmi che ne avviano altri: `CreateProcess` e quello che la libreria C ci mette sopra. Il figlio gira nella stessa
//! sandbox (`HaikuSpawn` in `cushion/src/win.rs`) e riceve i tre canali e le maniglie che gli si danno. `cmd.exe` non c'è: `system` avvia il programma
//! da sé, e di quella finestra sa fare solo le cose che i programmi chiedono di più.
use crate::k32::{err, w, SearchPathW};
use crate::*;
use alloc::vec;
use core::ptr::{null, null_mut};

#[link(name = "ntdll", kind = "raw-dylib")]
extern "system" {
    fn HaikuSpawn(path: *const u16, cmd: *const u16, env: *const u16, dir: *const u16, std: *const [Handle; 3], out: *mut Born, also: *const Handle, n: usize) -> i32;
}
#[link(name = "kernel32")]
extern "system" {
    pub fn CreatePipe(r: *mut Handle, w: *mut Handle, s: usize, n: u32) -> i32;
    fn GetExitCodeProcess(h: Handle, o: *mut u32) -> i32;
}

/// `PROCESS_INFORMATION`: le maniglie del processo e del thread, e i loro numeri.
#[repr(C)]
#[derive(Default)]
pub struct Born(Handle, Handle, u32, u32);
/// `STARTUPINFO`: quanto è lungo, dove sono i segni e i tre canali. In fondo, chi ne ha, ha l'elenco delle aggiunte.
pub const INFO: usize = if SMALL { 68 } else { 104 };
const FLAGS: usize = if SMALL { 44 } else { 60 };
const STD: usize = INFO - 3 * P;

const EXE: [u16; 5] = [46, 101, 120, 101, 0];
/// I file di `_popen`, col processo dall'altra parte.
static mut PIPES: Vec<(*mut io::File, Handle)> = Vec::new();
static mut LOCK: Lock = Lock::new();

/// Il file del programma (vuoto: non c'è): quello detto, o come comincia la riga di comando. Senza virgolette può avere spazi.
unsafe fn find(app: *const u16, cmd: &[u16]) -> Vec<u16> {
    let look = |n: &[u16], ext: *const u16| {
        let (n, mut b): (Vec<u16>, _) = (n.iter().copied().chain([0]).collect(), vec![0; 1024]);
        let k = SearchPathW(null(), n.as_ptr(), ext, 1024, b.as_mut_ptr(), null_mut()) as usize;
        b.truncate(if k < 1024 { k } else { 0 });
        (k > 0).then_some(b)
    };
    let cmd = &cmd[cmd.iter().take_while(|c| matches!(**c, 32 | 9)).count()..];
    if !app.is_null() {
        look(units(app), null())
    } else if cmd.first() == Some(&34) {
        look(cmd[1..].split(|c| *c == 34).next().unwrap_or(&[]), EXE.as_ptr())
    } else {
        (1..=cmd.len()).filter(|&i| i == cmd.len() || matches!(cmd[i], 32 | 9)).take(64).find_map(|i| look(&cmd[..i], EXE.as_ptr()))
    }.unwrap_or_default()
}
/// Avvia `cmd` con questi canali.
unsafe fn spawn(app: *const u16, cmd: &[u16], env: *const u16, dir: *const u16, std: [Handle; 3], also: (*const Handle, usize)) -> Option<Born> {
    let (mut path, cmd, mut o) = (find(app, cmd), cmd.iter().copied().chain([0]).collect::<Vec<_>>(), Born::default());
    if path.is_empty() { err(2); return None; }
    path.push(0);
    (HaikuSpawn(path.as_ptr(), cmd.as_ptr(), env, dir, &std, &mut o, also.0, also.1) != 0).then_some(o)
}
unsafe fn start(cmd: &[u16], std: [Handle; 3]) -> Option<Handle> {
    io::fflush(null_mut());
    let o = spawn(null(), cmd, null(), null(), std, (null(), 0))?;
    CloseHandle(o.1);
    Some(o.0)
}
/// Aspetta che finisca: il suo codice.
unsafe fn done(h: Handle) -> i32 {
    let mut c = 0;
    WaitForSingleObject(h, u32::MAX);
    GetExitCodeProcess(h, &mut c);
    CloseHandle(h);
    c as i32
}
unsafe fn run(cmd: &[u16]) -> i32 {
    let s = String::from_utf16_lossy(cmd);
    match s.trim().split([' ', '>']).next().unwrap_or("").to_ascii_lowercase().as_str() {
        "pause" => { io::fflush(null_mut()); conio::_cputs(c"Press any key to continue . . . ".as_ptr().cast()); conio::_getch(); conio::_cputs(c"\n".as_ptr().cast()) }
        "cls" => { io::fflush(null_mut()); conio::_cputs(c"\x1b[2J\x1b[H".as_ptr().cast()) }
        "color" | "title" | "chcp" | "" => 0,
        // Come dice `cmd` di un comando che non c'è.
        _ => start(cmd, [4, 8, 12]).map_or(1, |h| done(h)),
    }
}
/// `argv` in fila con gli spazi: le virgolette, se servono, le ha messe chi chiama.
unsafe fn args<T: Copy>(mut v: *const *const T, text: unsafe fn(*const T) -> Vec<u16>) -> Vec<u16> {
    let mut o = Vec::new();
    while !v.is_null() && !(*v).is_null() {
        if !o.is_empty() { o.push(32); }
        o.extend(text(*v));
        v = v.add(1);
    }
    o
}
unsafe fn spawnv(how: i32, app: Vec<u16>, cmd: Vec<u16>) -> isize {
    let app: Vec<u16> = app.into_iter().chain([0]).collect();
    io::fflush(null_mut());
    // Il nome può non avere `.exe`: si cerca come in una riga di comando.
    let quoted: Vec<u16> = [34].into_iter().chain(app[..app.len() - 1].iter().copied()).chain([34, 0]).collect();
    let path = find(null(), &quoted[..quoted.len() - 1]);
    if path.is_empty() { return fail(2) as isize; }
    let path: Vec<u16> = path.into_iter().chain([0]).collect();
    let Some(o) = spawn(path.as_ptr(), &cmd, null(), null(), [4, 8, 12], (null(), 0)) else { return fail(8) as isize };
    CloseHandle(o.1);
    match how { 0 => done(o.0) as isize, 2 => { let c = done(o.0); start::exit(c) } _ => o.0 as isize }
}
unsafe fn narrow_text(p: *const u8) -> Vec<u16> { wide(bytes(p)).into_iter().take_while(|c| *c != 0).collect() }
unsafe fn wide_text(p: *const u16) -> Vec<u16> { units(p).to_vec() }
unsafe fn popen(cmd: &[u16], mode: *const u8) -> *mut io::File {
    let (mut r, mut o) = (0, 0);
    if CreatePipe(&mut r, &mut o, 0, 0) == 0 { fail(24); return null_mut(); }
    let read = *mode == b'r';
    let (mine, his) = if read { (r, o) } else { (o, r) };
    let h = start(cmd, if read { [4, his, 12] } else { [his, 8, 12] });
    CloseHandle(his);
    let Some(h) = h else { CloseHandle(mine); fail(2); return null_mut() };
    let f = io::_fdopen(low::_open_osfhandle(mine, if bytes(mode).contains(&b'b') { 0x8000 } else { 0x4000 }), mode);
    LOCK.take();
    (*&raw mut PIPES).push((f, h));
    LOCK.leave();
    f
}

k! {
    fn CreateProcessW(app: *const u16, cmd: *const u16, _p: usize, _t: usize, give: i32, how: u32, env: *const u16, dir: *const u16, si: *const u8, o: *mut Born) -> i32 {
        let line: Vec<u16> = if cmd.is_null() { [34].iter().chain(units(app)).chain(&[34]).copied().collect() } else { units(cmd).to_vec() };
        let mut e: Vec<u16> = Vec::new();
        if !env.is_null() && how & 0x400 == 0 {
            let mut p = env as *const u8;
            while *p != 0 { let b = bytes(p); e.extend(narrow_text(p)); e.push(0); p = p.add(b.len() + 1); }
            e.extend([0, 0]);
        }
        let std = if !si.is_null() && *(si.add(FLAGS) as *const u32) & 0x100 != 0 { *(si.add(STD) as *const [Handle; 3]) } else { [4, 8, 12] };
        // Oltre ai tre canali, le maniglie che il programma vuole dargli: là valgono gli stessi numeri.
        let list = if how & 0x8_0000 != 0 && !si.is_null() { *(si.add(INFO) as *const *const [usize; 3]) } else { core::ptr::null() };
        let also = if list.is_null() { None } else { (1..=(*list)[0]).map(|i| *list.add(i)).find(|x| x[0] == 0x2_0002) };
        let also = also.map_or((null(), if give != 0 { usize::MAX } else { 0 }), |x| (x[1] as *const Handle, x[2] / P));
        let Some(x) = spawn(app, &line, if e.is_empty() { env } else { e.as_ptr() }, dir, std, also) else { return 0 };
        *o = x;
        1
    }
    /// Le aggiunte a `STARTUPINFO` (quali maniglie passare): quante, poi che cosa, dove e quanto è lungo.
    fn InitializeProcThreadAttributeList(p: *mut [usize; 3], n: u32, _f: u32, size: *mut usize) -> i32 {
        let need = 3 * P * (1 + n as usize);
        let had = core::mem::replace(&mut *size, need);
        if p.is_null() || had < need { return err(122) as i32; }
        *p = [0, n as usize, 0];
        1
    }
    fn UpdateProcThreadAttribute(p: *mut [usize; 3], _f: u32, k: usize, v: usize, n: usize, _o: usize, _r: usize) -> i32 {
        if (*p)[0] >= (*p)[1] { return err(87) as i32; }
        (*p)[0] += 1;
        *p.add((*p)[0]) = [k, v, n];
        1
    }
    fn DeleteProcThreadAttributeList(_p: usize) {}
    fn CreateProcessA(app: *const u8, cmd: *const u8, p: usize, t: usize, i: i32, how: u32, env: *const u16, dir: *const u8, si: *const u8, o: *mut Born) -> i32 {
        CreateProcessW(w(app).p(), w(cmd).p(), p, t, i, how, env, w(dir).p(), si, o)
    }
}

variadic! {
    _spawnl 2 _spawnv;
    _spawnlp 2 _spawnv;
    _wspawnl 2 _wspawnv;
    _wspawnlp 2 _wspawnv;
}
c! {
    fn system(c: *const u8) -> i32 { if c.is_null() { 0 } else { run(&narrow_text(c)) } }
    fn _wsystem(c: *const u16) -> i32 { if c.is_null() { 0 } else { run(units(c)) } }
    fn _popen(c: *const u8, m: *const u8) -> *mut io::File { popen(&narrow_text(c), m) }
    fn _wpopen(c: *const u16, m: *const u16) -> *mut io::File { let mut m = narrow(units(m)); m.push(0); popen(units(c), m.as_ptr()) }
    fn _pclose(f: *mut io::File) -> i32 {
        LOCK.take();
        let v = &mut *&raw mut PIPES;
        let h = v.iter().position(|x| x.0 == f).map(|i| v.remove(i).1);
        LOCK.leave();
        io::fclose(f);
        h.map_or(-1, |h| done(h))
    }
    fn _spawnv(how: i32, p: *const u8, v: *const *const u8) -> isize { spawnv(how, narrow_text(p), args(v, narrow_text)) }
    fn _spawnvp(how: i32, p: *const u8, v: *const *const u8) -> isize { _spawnv(how, p, v) }
    fn _wspawnv(how: i32, p: *const u16, v: *const *const u16) -> isize { spawnv(how, wide_text(p), args(v, wide_text)) }
    fn _wspawnvp(how: i32, p: *const u16, v: *const *const u16) -> isize { _wspawnv(how, p, v) }
    fn _cwait(o: *mut i32, h: Handle, _how: i32) -> isize { let c = done(h); if !o.is_null() { *o = c; } h as isize }
}
