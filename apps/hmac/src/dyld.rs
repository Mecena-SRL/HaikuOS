//! Il caricatore: mette in memoria un Mach-O a 64 bit e le librerie che vuole, collega i nomi, e lo avvia.
//! Dalla descrizione pubblica del formato (`mach-o/loader.h`, `mach-o/fixup-chains.h`). Le librerie di sistema (`/usr/lib`,
//! `/System/Library`) non sono file: le loro funzioni sono in questo programma, nell'elenco di `export!`.
use crate::thread::{me, VARS};
use crate::*;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::ptr::{null, null_mut};

/// Il processore, come lo scrive il file.
const INTEL: usize = 0x100_0007;
const ARM: usize = 0x100_000C;
/// Da dove vengono i nomi di una libreria.
#[derive(Clone, Copy, PartialEq)]
enum Lib { Ours, Image(usize), Missing }

#[derive(Clone)]
struct Section { name: String, kind: u32, at: usize, len: usize }

struct Image {
    path: String,
    install: String,
    head: usize,
    slide: usize,
    end: usize,
    libs: Vec<Lib>,
    reexports: Vec<Lib>,
    rpaths: Vec<String>,
    sections: Vec<Section>,
    /// Zone da chiudere in lettura dopo aver collegato.
    lock: Vec<(usize, usize)>,
    trie: (usize, usize),
    symbols: [usize; 4],
    ready: bool,
}

static mut IMAGES: Vec<Image> = Vec::new();
static mut TABLE: Vec<(&'static str, usize)> = Vec::new();
/// Funzioni che mancano: chi le chiama passa da `gap` col loro numero.
static mut GAPS: Vec<String> = Vec::new();
static mut ERROR: Option<String> = None;
pub static mut EXE: Vec<u8> = Vec::new();
pub static mut ARGC: i32 = 0;
pub static mut ARGV: *mut *mut u8 = null_mut();
static mut APPLE: [*const u8; 2] = [null(); 2];
static mut ADDED: Vec<usize> = Vec::new();

const HOLES: usize = 4096;
#[unsafe(naked)]
unsafe extern "C" fn gap() {
    naked_asm!(".set buco, 0", ".rept 4096", ".byte 0x68", ".long buco", ".byte 0xE9", ".long 9f - . - 4", ".set buco, buco + 1", ".endr", "9:", "pop rdi", "and rsp, -16", "call {}", sym absent)
}
/// `pc` è una funzione che manca: quale.
pub fn missing(pc: usize) -> Option<usize> { let i = pc.wrapping_sub(gap as *const () as usize) / 10; (i < HOLES).then_some(i) }
pub unsafe extern "C" fn absent(i: usize) -> ! {
    say!("{}: il programma ha bisogno di «{}», che qui non c'è ancora\n", core::str::from_utf8(&*&raw const EXE).unwrap_or("").rsplit('/').next().unwrap_or(""), (&*&raw const GAPS)[i]);
    sys::quit(127)
}

unsafe fn images() -> &'static mut Vec<Image> {
    &mut *&raw mut IMAGES
}
unsafe fn rd<T: Copy>(at: usize) -> T {
    (at as *const T).read_unaligned()
}
unsafe fn cstr<'a>(at: usize) -> &'a str {
    core::str::from_utf8(bytes(at as *const u8)).unwrap_or("")
}
unsafe fn uleb(p: &mut usize) -> usize {
    let (mut v, mut s) = (0usize, 0);
    loop {
        let b: u8 = rd(*p);
        *p += 1;
        if s < 64 { v |= ((b & 127) as usize) << s; }
        s += 7;
        if b & 128 == 0 { return v; }
    }
}
unsafe fn sleb(p: &mut usize) -> isize {
    let a = *p;
    let v = uleb(p);
    let bits = 7 * (*p - a) as u32;
    if bits < 64 && v >> (bits - 1) & 1 != 0 { (v | !0 << bits) as isize } else { v as isize }
}

/// Una delle nostre funzioni. Il nome arriva col trattino basso davanti e può finire con `$INODE64`, `$NOCANCEL`…: le
/// nostre sono già quelle di oggi. Le quattro `$32` sono le forme corte di prima di `$INODE64`.
unsafe fn ours(name: &str) -> Option<usize> {
    let t = &*&raw const TABLE;
    let n = name.strip_prefix('_')?;
    let get = |n: &str| t.binary_search_by(|e| e.0.cmp(n)).ok().map(|i| t[i].1);
    match n { "ffi_type_longdouble" if arm::on() => get("ffi_type_double"), "stat" | "lstat" | "fstat" | "readdir" if !arm::on() => get(&alloc::format!("{n}$32")), _ => get(n).or_else(|| get(n.split_once('$')?.0)).or_else(|| arm::named(n)) }
}
pub unsafe fn exports() -> &'static [Export] {
    #[allow(improper_ctypes)]
    extern "C" { static __start_elenco: Export; static __stop_elenco: Export; }
    let (a, b) = (&raw const __start_elenco, &raw const __stop_elenco);
    core::slice::from_raw_parts(a, b.offset_from(a) as usize)
}
unsafe fn table() {
    let t = &mut *&raw mut TABLE;
    *t = exports().iter().map(|e| (e.0, e.1 as usize)).collect();
    t.sort_unstable();
}

impl Image {
    /// Cerca fra i nomi che la libreria offre (un albero di prefissi).
    unsafe fn export(&self, name: &str, depth: u8) -> Option<usize> {
        let (start, len) = self.trie;
        if len == 0 { return self.symbol(name).or_else(|| self.beyond(name, depth)); }
        let (mut p, mut rest) = (start, name.as_bytes());
        loop {
            let size = uleb(&mut p);
            // Un nome che comincia come un altro può stare qui, o dietro un ramo vuoto (che si prende solo se non ce n'è di migliori).
            if rest.is_empty() && size != 0 {
                let flags = uleb(&mut p);
                if flags & 8 != 0 {
                    let (lib, other) = (uleb(&mut p), cstr(p));
                    return if depth > 8 { None } else { look(*self.libs.get(lib.wrapping_sub(1))?, if other.is_empty() { name } else { other }, depth + 1) };
                }
                let v = uleb(&mut p);
                if flags & 0x10 != 0 {
                    // Il programma sceglie da sé quale versione usare.
                    let f: extern "C" fn() -> usize = core::mem::transmute(arm::to(self.head + uleb(&mut p)));
                    return Some(f());
                }
                return Some(if flags & 3 == 2 { v } else { self.head + v });
            }
            let mut q = p + size;
            let kids: u8 = rd(q);
            q += 1;
            let mut next = None;
            for _ in 0..kids {
                let e = bytes(q as *const u8);
                q += e.len() + 1;
                let to = uleb(&mut q);
                if rest.starts_with(e) { next = Some((start + to, &rest[e.len()..])); if !e.is_empty() { break; } }
            }
            let Some(n) = next.filter(|n| n.0 < start + len) else { break };
            (p, rest) = n;
        }
        self.beyond(name, depth)
    }
    unsafe fn beyond(&self, name: &str, depth: u8) -> Option<usize> {
        if depth > 8 { return None; }
        self.reexports.iter().find_map(|&l| look(l, name, depth + 1))
    }
    /// Lo stesso nella tabella dei simboli, per le librerie vecchie.
    unsafe fn symbol(&self, name: &str) -> Option<usize> {
        let [at, n, strs, _] = self.symbols;
        (0..n).map(|i| at + i * 16).find(|&s| { let t: u8 = rd(s + 4); t & 0xE0 == 0 && t & 1 != 0 && t & 14 == 14 && cstr(strs + rd::<u32>(s) as usize) == name }).map(|s| rd::<usize>(s + 8).wrapping_add(self.slide))
    }
    fn holds(&self, a: usize) -> bool {
        (self.head..self.end).contains(&a)
    }
}

unsafe fn look(lib: Lib, name: &str, depth: u8) -> Option<usize> {
    match lib { Lib::Ours => ours(name), Lib::Image(i) => images().get(i)?.export(name, depth), Lib::Missing => None }
}
/// In tutte le librerie, nell'ordine in cui sono state caricate.
unsafe fn anywhere(name: &str) -> Option<usize> {
    images().iter().find_map(|i| i.export(name, 9)).or_else(|| ours(name))
}

/// Le parole fisse di Apple (`kC…`, `NS…Key`): un testo che i programmi confrontano solo con sé stesso. Se non è fra i nostri, dice il suo nome.
unsafe fn word(name: &str) -> Option<usize> {
    // Non testi ma oggetti: il registro di sempre e quello spento, i tipi di file.
    if matches!(name, "_os_log_default" | "_os_log_disabled") { return Some(notes::new(&desk::OS_os_log)); }
    if let Some(t) = name.strip_prefix("UTType") { return Some(give(&[desk::kind(desk::known(t))]) as usize); }
    let k = name.strip_prefix('k').is_some_and(|r| r.starts_with(|c: char| c.is_ascii_uppercase()));
    let n = name.starts_with("NS") && ["Name", "Key", "Notification", "Attribute", "Role", "Subrole", "Action", "Domain", "Type", "Mode", "Identifier", "Description", "ColorSpace", "Option", "Error", "Appearance", "Language", "Scheme", "Code", "Item", "Operation"].iter().any(|e| name.ends_with(e)) || name.starts_with("NSPasteboardType") || name.starts_with("NSProgressKind");
    // I nomi che finiscono in un altro modo, e quello che un lettore racconta al sistema.
    let n = n || ["NSAppearanceName", "NSImageName", "MPMediaItemProperty", "MPNowPlayingInfoProperty"].iter().any(|p| name.starts_with(p));
    // Di masterizzare non si parla, ma i nomi delle voci servono.
    let n = n || name == "NSImageCompressionFactor" || name.strip_prefix("DR").is_some_and(|r| r.starts_with(|c: char| c.is_ascii_uppercase()) && ["Key", "CDSAO", "Free", "Data"].iter().any(|e| r.ends_with(e)));
    if !k && !n { return None; }
    static mut WORDS: Vec<(String, usize)> = Vec::new();
    let w = &mut *&raw mut WORDS;
    if let Some(e) = w.iter().find(|e| e.0 == name) { return Some(e.1); }
    let f = give(&[cf::Fixed { class: cf::CLASS, form: 0x7C8, at: give(&[name.as_bytes(), b"\0"].concat()), n: name.len() }]);
    w.push((name.to_string(), give(&[f as usize]) as usize));
    w.last().map(|e| e.1)
}

/// Un nome che il modulo `me` vuole dalla libreria numero `lib`.
unsafe fn resolve(who: usize, lib: isize, name: &str, weak: bool) -> usize {
    let found = match lib {
        0 => images()[who].export(name, 0),
        -1 => images()[0].export(name, 0),
        -3 | -2 => anywhere(name),
        n => {
            let l = images()[who].libs.get(n as usize - 1).copied().unwrap_or(Lib::Missing);
            // Una libreria libera può non avere più nomi che quella di Apple tiene per i programmi vecchi.
            look(l, name, 0).or_else(|| ours(name))
        }
    };
    if let Some(a) = found { return a; }
    let name = name.strip_prefix('_').unwrap_or(name);
    if weak {
        #[cfg(feature = "spia")] if word(name).is_none() { say!("spia: senza «{}» (facoltativo)\n", name); }
        return word(name).unwrap_or(0);
    }
    // Una classe che non c'è ancora: al suo posto una vuota, che dice il suo nome quando le si chiede qualcosa.
    if let Some(n) = name.strip_prefix("OBJC_CLASS_$_") { return objc::absent(n) as usize; }
    if let Some(n) = name.strip_prefix("OBJC_METACLASS_$_") { return (*objc::absent(n)).isa as usize; }
    if let Some(a) = word(name) { return a; }
    let g = &mut *&raw mut GAPS;
    let i = g.iter().position(|x| x == name).unwrap_or_else(|| { #[cfg(feature = "spia")] say!("spia: senza «{}»\n", name); g.push(name.to_string()); g.len() - 1 });
    gap as *const () as usize + i.min(HOLES - 1) * 10
}

/// Le istruzioni compatte con cui il file dice quali indirizzi spostare.
unsafe fn rebase(segs: &[(usize, usize)], slide: usize, mut p: usize, end: usize) {
    let mut at = 0usize;
    let fix = |at: &mut usize, n: usize, skip: usize| for _ in 0..n {
        let q = *at as *mut usize;
        q.write_unaligned(q.read_unaligned().wrapping_add(slide));
        *at = at.wrapping_add(8 + skip);
    };
    while p < end {
        let b: u8 = rd(p);
        p += 1;
        let imm = (b & 15) as usize;
        match b >> 4 {
            0 => break,
            2 => at = segs[imm].0 + uleb(&mut p),
            3 => at = at.wrapping_add(uleb(&mut p)),
            4 => at += imm * 8,
            5 => fix(&mut at, imm, 0),
            6 => { let n = uleb(&mut p); fix(&mut at, n, 0) }
            7 => { let s = uleb(&mut p); fix(&mut at, 1, s) }
            8 => { let (n, s) = (uleb(&mut p), uleb(&mut p)); fix(&mut at, n, s) }
            _ => {}
        }
    }
}

/// E quelle con cui dice dove scrivere gli indirizzi dei nomi. `kind`: 0 normali, 1 alla prima chiamata (noi subito), 2 in comune.
unsafe fn bind(who: usize, segs: &[(usize, usize)], mut p: usize, end: usize, kind: u8) {
    let (mut at, mut lib, mut name, mut weak, mut add) = (0usize, 0isize, "", false, 0isize);
    let mut last: Option<usize> = None;
    while p < end {
        let b: u8 = rd(p);
        p += 1;
        let imm = (b & 15) as usize;
        let (mut n, mut skip) = (0, 0);
        match b >> 4 {
            0 if kind != 1 => break,
            1 => (lib, last) = (imm as isize, None),
            2 => (lib, last) = (uleb(&mut p) as isize, None),
            3 => (lib, last) = (if imm == 0 { 0 } else { imm as isize - 16 }, None),
            4 => { (name, weak, last) = (cstr(p), imm & 1 != 0, None); p += name.len() + 1; }
            6 => add = sleb(&mut p),
            7 => at = segs[imm].0 + uleb(&mut p),
            8 => at = at.wrapping_add(uleb(&mut p)),
            9 => n = 1,
            10 => (n, skip) = (1, uleb(&mut p)),
            11 => (n, skip) = (1, imm * 8),
            12 => (n, skip) = (uleb(&mut p), uleb(&mut p)),
            _ => {}
        }
        for _ in 0..n {
            let v = match last {
                Some(v) => v,
                // Una definizione in comune vale solo se c'è: se no resta quella del modulo.
                None => if kind == 2 { anywhere(name).unwrap_or(0) } else { resolve(who, lib, name, weak) },
            };
            last = Some(v);
            if kind != 2 || v != 0 { (at as *mut usize).write_unaligned(if v == 0 { 0 } else { v.wrapping_add_signed(add) }); }
            at = at.wrapping_add(8 + skip);
        }
    }
}

/// La forma nuova: gli indirizzi da sistemare sono in catena, e ognuno dice dov'è il prossimo.
unsafe fn chains(who: usize, h: usize) {
    let (head, slide) = (images()[who].head, images()[who].slide);
    let (starts, imports, syms) = (h + rd::<u32>(h + 4) as usize, h + rd::<u32>(h + 8) as usize, h + rd::<u32>(h + 12) as usize);
    let (count, format) = (rd::<u32>(h + 16) as usize, rd::<u32>(h + 20));
    let mut to = Vec::with_capacity(count);
    for i in 0..count {
        let (lib, weak, name, add) = match format {
            1 | 2 => {
                let step = if format == 1 { 4 } else { 8 };
                let v: u32 = rd(imports + i * step);
                (v as u8 as i8 as isize, v >> 8 & 1, v >> 9, if format == 1 { 0 } else { rd::<i32>(imports + i * step + 4) as isize })
            }
            _ => { let v: u64 = rd(imports + i * 16); (v as u16 as i16 as isize, (v >> 16 & 1) as u32, (v >> 32) as u32, rd::<isize>(imports + i * 16 + 8)) }
        };
        let a = resolve(who, lib, cstr(syms + name as usize), weak != 0);
        to.push(if a == 0 { 0 } else { a.wrapping_add_signed(add) });
    }
    for s in 0..rd::<u32>(starts) as usize {
        let off = rd::<u32>(starts + 4 + s * 4) as usize;
        if off == 0 { continue; }
        let t = starts + off;
        let (page, form, seg, pages) = (rd::<u16>(t + 4) as usize, rd::<u16>(t + 6), rd::<u64>(t + 8) as usize, rd::<u16>(t + 20) as usize);
        for k in 0..pages {
            let first = rd::<u16>(t + 22 + k * 2) as usize;
            if first == 0xFFFF { continue; }
            let mut at = head + seg + k * page + first;
            loop {
                let v: u64 = rd(at);
                let new = if v >> 63 != 0 {
                    to.get(v as usize & 0xFF_FFFF).map_or(0, |&a| if a == 0 { 0 } else { a + (v >> 24 & 0xFF) as usize })
                } else {
                    // 2: indirizzo com'è nel file; 6: distanza dall'inizio.
                    ((v as usize & 0xF_FFFF_FFFF) + if form == 2 { slide } else { head }) | (v >> 36 & 0xFF) as usize * (1 << 56)
                };
                (at as *mut usize).write_unaligned(new);
                let next = (v >> 51 & 0xFFF) as usize;
                if next == 0 { break; }
                at += next * 4;
            }
        }
    }
}

fn dir(p: &str) -> &str {
    match p.rfind('/') { Some(0) => "/", Some(i) => &p[..i], None => "." }
}
unsafe fn exists(p: &str) -> bool {
    raw!(21, [p, "\0"].concat().as_ptr(), 0) == 0
}

/// Trova la libreria `name` voluta da chi sta in `from`, e se serve la carica.
unsafe fn find(name: &str, from: &str, rpaths: &[(String, String)]) -> Result<Lib, String> {
    let exe = dir(core::str::from_utf8(&*&raw const EXE).unwrap_or("")).to_string();
    let open = |p: &str, from: &str| -> String {
        if let Some(r) = p.strip_prefix("@loader_path") { [from, r].concat() } else if let Some(r) = p.strip_prefix("@executable_path") { [exe.as_str(), r].concat() } else { p.to_string() }
    };
    let list: Vec<String> = match name.strip_prefix("@rpath/") {
        Some(r) => rpaths.iter().map(|(p, from)| [&open(p, from), "/", r].concat()).collect(),
        None => alloc::vec![open(name, dir(from))],
    };
    if let Some(i) = images().iter().position(|i| i.install == name && name.starts_with('/') || list.contains(&i.path)) { return Ok(Lib::Image(i)); }
    for p in &list {
        if exists(p) { return load(p, rpaths); }
    }
    let base = name.rsplit('/').next().unwrap_or(name);
    if let Some(l) = FREE.iter().find(|l| l.0 == base) { return load(l.1, rpaths); }
    if name.starts_with("/usr/lib/") || name.starts_with("/System/Library/") || matches!(base, "libSystem.B.dylib" | "libc++abi.1.dylib" | "libc++abi.dylib") { return Ok(Lib::Ours); }
    Err(alloc::format!("manca la libreria «{name}»"))
}

/// Le librerie libere che il Mac ha in `/usr/lib`, portate dentro di noi così come sono (`libere/LEGGIMI.md`): si aprono come un file.
/// Una per Intel e una per Apple Silicon.
type Free = (&'static str, &'static str, [&'static [u8]; 2]);
const CXX: [&[u8]; 2] = [include_bytes!("../libere/libc++.1.dylib"), include_bytes!("../libere/libc++.1.arm64.dylib")];
const ZLIB: [&[u8]; 2] = [include_bytes!("../libere/libz.1.dylib"), include_bytes!("../libere/libz.1.arm64.dylib")];
static FREE: [Free; 4] = [
    ("libc++.1.dylib", "/usr/lib/libc++.1.dylib", CXX), ("libc++.dylib", "/usr/lib/libc++.1.dylib", CXX),
    ("libz.1.dylib", "/usr/lib/libz.1.dylib", ZLIB), ("libz.dylib", "/usr/lib/libz.1.dylib", ZLIB),
];
/// Mette in memoria il file `path` con tutte le sue librerie, e collega tutto.
unsafe fn load(path: &str, above: &[(String, String)]) -> Result<Lib, String> {
    let bad = |w: &str| Err(alloc::format!("«{path}» {w}"));
    let real = file::canon(path).unwrap_or(path.to_string());
    if let Some(i) = images().iter().position(|i| i.path == real) { return Ok(Lib::Image(i)); }
    let fd = if let Some(l) = FREE.iter().find(|l| l.1 == path) { let f = raw!(319, c"libera".as_ptr(), 1); let b = l.2[arm::on() as usize]; raw!(1, f, b.as_ptr(), b.len()); f } else { raw!(2, [path, "\0"].concat().as_ptr(), 0x80000, 0) };
    if fd < 0 { return bad("non si apre"); }
    let done = |r| { raw!(3, fd); r };
    let mut h = [0u8; 4096];
    let n = raw!(17, fd, h.as_mut_ptr(), 4096, 0);
    // Universale: più programmi in un file, uno per processore. I numeri sono al contrario.
    let mut off = 0usize;
    let be = |h: &[u8], at: usize| u32::from_be_bytes([h[at], h[at + 1], h[at + 2], h[at + 3]]) as usize;
    if n > 8 && be(&h, 0) & !1 == 0xCAFE_BABE {
        let step = if h[3] == 0xBF { 32 } else { 20 };
        // La parte per Intel se c'è; se no quella per Apple Silicon, e da lì in poi solo quella.
        let part = |k: usize| (0..be(&h, 4).min(20)).map(|i| 8 + i * step).find(|&e| be(&h, e) == k);
        let Some(e) = (if arm::on() || cfg!(feature = "spia") && !stdlib::getenv(c"SOLO_ARM".as_ptr().cast()).is_null() { None } else { part(INTEL) }).or_else(|| part(ARM)) else { return done(bad("non è per questo computer")) };
        off = if step == 20 { be(&h, e + 8) } else { be(&h, e + 8) << 32 | be(&h, e + 12) };
        raw!(17, fd, h.as_mut_ptr(), 4096, off);
    }
    let magic: u32 = rd(h.as_ptr() as usize);
    if magic != 0xFEED_FACF { return done(bad(if magic == 0xFEED_FACE { "è a 32 bit" } else { "non è un programma del Mac" })); }
    match rd::<u32>(h.as_ptr() as usize + 4) as usize {
        ARM if !arm::on() && images().is_empty() => { arm::start(exports().iter().map(|e| (e.1 as usize, e.2)).chain(objc::typed())); mach::silicon(); }
        k if k == if arm::on() { ARM } else { INTEL } => {}
        _ => return done(bad("è per un altro processore")),
    }
    let (ncmds, size, flags) = (rd::<u32>(h.as_ptr() as usize + 16), rd::<u32>(h.as_ptr() as usize + 20) as usize + 32, rd::<u32>(h.as_ptr() as usize + 24));
    let kind = rd::<u32>(h.as_ptr() as usize + 12);
    if size > 1 << 20 { return done(bad("è rovinato")); }
    let mut cmds = alloc::vec![0u8; size];
    if raw!(17, fd, cmds.as_mut_ptr(), size, off) != size as isize { return done(bad("è troncato")); }
    let base = cmds.as_ptr() as usize;
    let mut list = Vec::new();
    let mut p = base + 32;
    for _ in 0..ncmds {
        if p + 8 > base + size { break; }
        list.push((rd::<u32>(p), p));
        p += (rd::<u32>(p + 4) as usize).max(8);
    }
    let segs: Vec<[usize; 7]> = list.iter().filter(|c| c.0 == 0x19).map(|&(_, p)| [rd(p + 24), rd(p + 32), rd(p + 40), rd(p + 48), rd::<u32>(p + 60) as usize, p, rd::<u32>(p + 68) as usize]).collect();
    // Tutto lo spazio in una volta, senza `__PAGEZERO`; poi ogni pezzo al suo posto.
    let real_segs = || segs.iter().filter(|s| s[1] > 0 && (s[4] != 0 || s[3] > 0));
    let (Some(lo), Some(hi)) = (real_segs().map(|s| s[0]).min(), real_segs().map(|s| s[0].saturating_add(s[1])).max()) else { return done(bad("è vuoto")) };
    let fixed = kind == 2 && flags & 0x20_0000 == 0;
    let at = raw!(9, if fixed { lo } else { 0 }, hi - lo, 0, 0x4022 | if fixed { 0x10 } else { 0 }, -1isize, 0);
    if at < 0 { return done(bad("non entra in memoria")); }
    let slide = (at as usize).wrapping_sub(lo);
    let mut lock = Vec::new();
    let (mut head, mut link) = (0, 0);
    for &[va, len, foff, flen, prot, p, _] in real_segs() {
        let a = va.wrapping_add(slide);
        let whole = (flen + 4095) & !4095;
        // Dove si collega si deve poter scrivere; dopo si richiude. Mai scrivere ed eseguire insieme.
        if prot & 6 == 6 { return done(bad("vuole memoria da scrivere ed eseguire insieme")); }
        // Il codice Arm si legge e basta: lo esegue il traduttore.
        let prot = if arm::on() && prot & 4 != 0 { a64::jit::add(a as u64, (len + 3 & !3) as u64); prot & !4 } else { prot };
        if flen > 0 && raw!(9, a, whole, prot, 0x12, fd, off + foff) < 0 { return done(bad("non entra in memoria")); }
        if len > whole && raw!(9, a + whole, (len + 4095 & !4095) - whole, prot, 0x32, -1isize, 0) < 0 { return done(bad("non entra in memoria")); }
        if prot & 2 != 0 && len > flen && whole > flen { core::ptr::write_bytes((a + flen) as *mut u8, 0, whole - flen); }
        if rd::<u32>(p + 68) & 0x10 != 0 { lock.push((a, len + 4095 & !4095)); }
        if foff == 0 && flen > 0 { head = a; }
        if bytes((p + 8) as *const u8).starts_with(b"__LINKEDIT") { link = a.wrapping_sub(foff); }
    }
    raw!(3, fd);
    let mut sections = Vec::new();
    for s in &segs {
        for k in 0..rd::<u32>(s[5] + 64) as usize {
            let q = s[5] + 72 + k * 80;
            let two = |a: usize| { let b = core::slice::from_raw_parts(a as *const u8, 16); String::from_utf8_lossy(&b[..b.iter().position(|&c| c == 0).unwrap_or(16)]).into_owned() };
            sections.push(Section { name: [two(q + 16), ",".into(), two(q)].concat(), kind: rd::<u32>(q + 64) & 0xFF, at: rd::<usize>(q + 32).wrapping_add(slide), len: rd(q + 40) });
        }
    }
    let str_at = |p: usize, k: usize| cstr(p + rd::<u32>(p + k) as usize).to_string();
    let rpaths: Vec<String> = list.iter().filter(|c| c.0 == 0x8000_001C).map(|c| str_at(c.1, 8)).collect();
    let install = list.iter().find(|c| c.0 == 0xD).map_or(String::new(), |c| str_at(c.1, 8));
    let trie = list.iter().find_map(|&(c, p)| match c { 0x8000_0033 => Some((rd::<u32>(p + 8), rd::<u32>(p + 12))), 0x22 | 0x8000_0022 => Some((rd::<u32>(p + 40), rd::<u32>(p + 44))), _ => None }).unwrap_or((0, 0));
    let symbols = list.iter().find(|c| c.0 == 2).map_or([0; 4], |&(_, p)| [link + rd::<u32>(p + 8) as usize, rd::<u32>(p + 12) as usize, link + rd::<u32>(p + 16) as usize, 0]);
    let who = images().len();
    images().push(Image { path: real.clone(), install, head, slide, end: hi.wrapping_add(slide), libs: Vec::new(), reexports: Vec::new(), rpaths, sections, lock, trie: (link + trie.0 as usize, trie.1 as usize), symbols, ready: false });
    // Le librerie: prima tutte in memoria, poi i nomi.
    let mut paths: Vec<(String, String)> = images()[who].rpaths.iter().map(|p| (p.clone(), dir(&real).to_string())).collect();
    paths.extend_from_slice(above);
    for &(c, p) in &list {
        if !matches!(c, 0xC | 0x8000_0018 | 0x8000_001F | 0x20 | 0x8000_0023) { continue; }
        let l = match find(&str_at(p, 8), &real, &paths) { Ok(l) => l, Err(_) if c == 0x8000_0018 => Lib::Missing, Err(e) => return Err(e) };
        images()[who].libs.push(l);
        if c == 0x8000_001F { images()[who].reexports.push(l); }
    }
    let segs: Vec<(usize, usize)> = segs.iter().map(|s| (s[0].wrapping_add(slide), s[1])).collect();
    for &(c, p) in &list {
        let part = |k: usize| { let (o, n) = (rd::<u32>(p + k) as usize, rd::<u32>(p + k + 4) as usize); (link + o, link + o + n) };
        if c & 0xFF == 0x22 {
            if slide != 0 { let (a, b) = part(8); rebase(&segs, slide, a, b); }
            for (k, kind) in [(16, 0), (32, 1), (24, 2)] { let (a, b) = part(k); bind(who, &segs, a, b, kind); }
        } else if c == 0x8000_0034 {
            chains(who, link + rd::<u32>(p + 8) as usize);
        }
    }
    variables(who);
    objc::arrive(&parts(who));
    for &(a, n) in &images()[who].lock { raw!(10, a, n, 1); }
    (*&raw mut ADDED).push(who);
    Ok(Lib::Image(who))
}

/// Le variabili `thread_local` del modulo: ogni descrittore riceve la nostra funzione e il posto del modulo.
unsafe fn variables(who: usize) {
    let i = &images()[who];
    for s in i.sections.iter().filter(|s| s.kind == 0x13) {
        for d in (s.at..s.at + s.len).step_by(24) {
            *(d as *mut usize) = variable as *const () as usize;
            *((d + 8) as *mut usize) = (VARS + who.min(255)) * 8;
        }
    }
}
/// Dà l'indirizzo della variabile descritta da `rdi`. Chi chiama si aspetta tutti gli altri registri come li ha lasciati.
#[unsafe(naked)]
pub unsafe extern "C" fn variable() {
    naked_asm!("mov rax, [rdi+8]", "mov rax, gs:[rax]", "test rax, rax", "jz 2f", "add rax, [rdi+16]", "ret",
        "2:", "push rbp", "mov rbp, rsp", "push rdi", "push rsi", "push rdx", "push rcx", "push r8", "push r9", "push r10", "push r11",
        "sub rsp, 528", "and rsp, -16", "fxsave [rsp]", "mov rdi, [rdi+8]", "call {}", "fxrstor [rsp]",
        "lea rsp, [rbp-64]", "pop r11", "pop r10", "pop r9", "pop r8", "pop rcx", "pop rdx", "pop rsi", "pop rdi", "pop rbp",
        "add rax, [rdi+16]", "ret", sym own)
}
/// La copia di questo thread: i valori di partenza, poi zeri.
pub unsafe extern "C" fn own(slot: usize) -> usize {
    let i = &images()[slot / 8 - VARS];
    let of = |k: u32| i.sections.iter().filter(move |s| s.kind == k && s.len > 0);
    let a = of(0x11).chain(of(0x12)).map(|s| s.at).min().unwrap_or(0);
    let full = of(0x11).map(|s| s.at + s.len).max().unwrap_or(a);
    let b = of(0x12).map(|s| s.at + s.len).max().unwrap_or(full);
    let mut p = null_mut();
    malloc::posix_memalign(&mut p, 64, b - a + 1);
    core::ptr::write_bytes(p, 0, b - a);
    core::ptr::copy_nonoverlapping(a as *const u8, p, full - a);
    me().slots[slot / 8] = p as usize;
    p as usize
}

/// Nome, posto e lunghezza delle sezioni di un modulo.
unsafe fn parts(who: usize) -> Vec<(String, usize, usize)> { images()[who].sections.iter().map(|s| (s.name.clone(), s.at, s.len)).collect() }
/// Funzioni da chiamare prima del programma, le librerie per prime.
unsafe fn start(who: usize) {
    if core::mem::replace(&mut images()[who].ready, true) { return; }
    for l in images()[who].libs.clone() { if let Lib::Image(i) = l { start(i); } }
    let (head, s) = (images()[who].head, images()[who].sections.clone());
    objc::loads(&parts(who));
    type Init = extern "C" fn(i32, *mut *mut u8, *mut *mut u8, *const *const u8);
    let go = |f: usize| core::mem::transmute::<usize, Init>(arm::to(f))(ARGC, ARGV, stdlib::environ, &raw const APPLE as *const *const u8);
    for s in &s {
        match s.kind {
            9 => (0..s.len / 8).for_each(|k| go(rd(s.at + k * 8))),
            0x16 => (0..s.len / 4).for_each(|k| go(head + rd::<u32>(s.at + k * 4) as usize)),
            _ => {}
        }
    }
}

pub unsafe fn run(name: *const u8, argc: usize, argv: *mut *mut u8, envp: *mut *mut u8) -> ! {
    table();
    cf::voids();
    let (mut name, mut argc, mut argv) = (name, argc, argv);
    // Avviato per nome da Linux: il programma è il primo argomento.
    let mut h = [0u8; 4];
    let fd = raw!(2, name, 0, 0);
    raw!(0, fd, h.as_mut_ptr(), 4);
    raw!(3, fd);
    if h == *b"\x7fELF" {
        if argc < 2 { say!("hmac PROGRAMMA [ARGOMENTI]\n"); sys::quit(2); }
        (argc, argv) = (argc - 1, argv.add(1));
        name = *argv;
    }
    stdlib::first(envp);
    let path = text(name);
    EXE = file::canon(&path).unwrap_or(path.clone()).into_bytes();
    (ARGC, ARGV) = (argc as i32, argv);
    APPLE[0] = give(&[b"executable_path=", &(&*&raw const EXE)[..], b"\0"].concat());
    if let Err(e) = load(&path, &[]) {
        say!("{}\n", e);
        sys::quit(126);
    }
    mach::common_page();
    // L'ingresso: `main`, o per Go un indirizzo che trova tutto sullo stack.
    let i = &images()[0];
    let (mut p, mut main, mut raw_start) = (i.head + 32, 0, 0);
    for _ in 0..rd::<u32>(i.head + 16) {
        match rd::<u32>(p) { 0x8000_0028 => main = i.head + rd::<usize>(p + 8), 5 => raw_start = rd::<usize>(p + 16 + if arm::on() { 32 } else { 16 } * 8).wrapping_add(i.slide), _ => {} }
        p += rd::<u32>(p + 4) as usize;
    }
    (*&raw mut ADDED).clear();
    start(0);
    let mut s: Vec<usize> = alloc::vec![argc];
    s.extend((0..=argc).map(|i| *argv.add(i) as usize));
    let mut e = stdlib::environ;
    while !(*e).is_null() { s.push(*e as usize); e = e.add(1); }
    s.extend([0, APPLE[0] as usize, 0, 0]);
    if main != 0 {
        // Tutto in fila come lo mette il Mac: Go va a cercare quello che viene dopo gli argomenti.
        let (f, v): (extern "C" fn(i32, *mut *mut u8, *mut *mut u8, *mut *mut u8) -> i32, _) = (core::mem::transmute(arm::to(main)), s.leak().as_mut_ptr() as *mut *mut u8);
        proc::exit(f(ARGC, v.add(1), v.add(argc + 2), v.add(e.offset_from(stdlib::environ) as usize + argc + 3)))
    }
    // Sotto a noi sullo stack, che è quello che il programma si aspetta di usare.
    asm!("sub rsp, {n}", "and rsp, -16", "mov rdi, rsp", "rep movsb", "xor ebp, ebp", "jmp {f}", n = in(reg) s.len() * 8, f = in(reg) raw_start, in("rcx") s.len() * 8, in("rsi") s.as_ptr(), options(noreturn))
}

pub fn ours_from() -> usize { extern "C" { static __ehdr_start: u8; } &raw const __ehdr_start as usize }
/// Il nome della funzione che sta a `a`, per chi cerca un difetto.
pub unsafe fn where_is(a: usize) -> String {
    let Some(i) = images().iter().find(|i| i.holds(a)) else { return alloc::format!("{a:x}") };
    let [at, n, strs, _] = i.symbols;
    let s = (0..n).map(|k| at + k * 16).filter(|&s| rd::<u8>(s + 4) & 0xEE == 14).map(|s| (rd::<usize>(s + 8).wrapping_add(i.slide), s)).filter(|s| s.0 <= a).max();
    alloc::format!("{}+{:x} {}", i.path.rsplit('/').next().unwrap_or(""), a - i.head, s.map_or("", |s| cstr(strs + rd::<u32>(s.1) as usize)))
}

unsafe fn note(e: String) -> usize {
    ERROR = Some(e + "\0");
    0
}
#[repr(C)]
pub struct Info { pub file: *const u8, base: usize, name: *const u8, at: usize }

/// `NXArchInfo`: nome, processore, tipo, ordine dei byte, descrizione.
#[repr(C)] pub struct Arch(*const core::ffi::c_char, i32, i32, i32, *const core::ffi::c_char);
unsafe impl Sync for Arch {}
c! {
    fn dlopen(p: *const u8, how: i32) -> usize {
        if p.is_null() { return usize::MAX - 1; }
        let p = text(p);
        let from = if p.contains('/') { p.clone() } else { ["/usr/lib/", &p].concat() };
        let l = match find(&from, "", &images()[0].rpaths.iter().map(|r| (r.clone(), dir(&images()[0].path).to_string())).collect::<Vec<_>>()) { Ok(l) => l, Err(e) => return note(e) };
        match l {
            Lib::Image(i) => { if how & 0x10 == 0 { for k in core::mem::take(&mut *&raw mut ADDED) { start(k); } } i + 1 }
            // Una libreria di sistema c'è se ne sappiamo fare qualcosa.
            _ => usize::MAX - 5,
        }
    }
    fn dlsym(h: isize, n: *const u8) -> usize {
        let name = ["_", &text(n)].concat();
        let a = match h { -5 | -6 => ours(&name), 1..=0xFFFF => images().get(h as usize - 1).and_then(|i| i.export(&name, 0)), _ => anywhere(&name) };
        a.unwrap_or_else(|| note(alloc::format!("dlsym: manca {}", &name[1..])))
    }
    fn _dyld_shared_cache_contains_path(_p: usize) -> bool { false }
    fn NXGetLocalArchInfo() -> *const Arch { static A: [Arch; 2] = [Arch(c"x86_64h".as_ptr(), 0x100_0007, 8, 1, c"Intel x86-64h".as_ptr()), Arch(c"arm64e".as_ptr(), 0x100_000C, 2, 1, c"ARM64E".as_ptr())]; &A[arm::on() as usize] }
    fn dlclose(_h: usize) -> i32 { 0 }
    fn dlerror() -> *const u8 { match (*&raw mut ERROR).take() { Some(e) => { let t = me(); put(t.text.as_mut_ptr(), 256, e.trim_end_matches('\0').as_bytes()); t.text.as_ptr() } None => null() } }
    fn dladdr(a: usize, o: *mut Info) -> i32 {
        let Some(i) = images().iter().find(|i| i.holds(a)) else { return 0 };
        let [at, n, strs, _] = i.symbols;
        let best = (0..n).map(|k| at + k * 16).filter(|&s| rd::<u8>(s + 4) & 0xEE == 0xE).map(|s| (rd::<usize>(s + 8).wrapping_add(i.slide), s)).filter(|s| s.0 <= a).max();
        let (v, name) = best.map_or((0, null()), |(v, s)| (v, (strs + rd::<u32>(s) as usize + 1) as *const u8));
        *o = Info { file: give(&[i.path.as_bytes(), b"\0"].concat()), base: i.head, name, at: v };
        1
    }
    fn _dyld_image_count() -> u32 { images().len() as u32 }
    fn _dyld_get_image_header(i: u32) -> usize { images().get(i as usize).map_or(0, |i| i.head) }
    fn _dyld_get_image_vmaddr_slide(i: u32) -> usize { images().get(i as usize).map_or(0, |i| i.slide) }
    fn _dyld_get_image_name(i: u32) -> *const u8 { images().get(i as usize).map_or(null(), |i| give(&[i.path.as_bytes(), b"\0"].concat())) }
    fn _dyld_register_func_for_add_image(f: extern "C" fn(usize, usize)) { let f = arm::fun(f); for k in 0..images().len() { f(images()[k].head, images()[k].slide); } }
    fn _dyld_register_func_for_remove_image(_f: usize) {}
    fn _NSGetExecutablePath(b: *mut u8, n: *mut u32) -> i32 {
        let e = &*&raw const EXE;
        let need = e.len() as u32 + 1;
        if *n < need { *n = need; return -1; }
        put(b, *n as usize, e);
        0
    }
    fn _NSGetArgc() -> *mut i32 { &raw mut ARGC }
    fn _NSGetArgv() -> *mut *mut *mut u8 { &raw mut ARGV }
    fn _NSGetEnviron() -> *mut *mut *mut u8 { &raw mut stdlib::environ }
    fn _NSGetProgname() -> *mut *mut u8 { &raw mut NAME }
    fn getprogname() -> *const u8 { if NAME.is_null() { NAME = give(&[(&*&raw const EXE).rsplit(|&c| c == b'/').next().unwrap_or(b""), b"\0"].concat()); } NAME }
    fn setprogname(n: *mut u8) { NAME = n; }
    fn getsectiondata(h: usize, seg: *const u8, sec: *const u8, n: *mut usize) -> usize {
        let want = [text(seg), ",".into(), text(sec)].concat();
        let s = images().iter().find(|i| i.head == h).and_then(|i| i.sections.iter().find(|s| s.name == want));
        *n = s.map_or(0, |s| s.len);
        s.map_or(0, |s| s.at)
    }
    fn dyld_stub_binder() {}
    fn _tlv_bootstrap() {}
}
static mut NAME: *mut u8 = null_mut();

/// Il file da cui viene il codice a quell'indirizzo; vuoto se non è di un programma.
pub fn home_of(a: usize) -> String { unsafe { images() }.iter().find(|i| i.holds(a)).map_or(String::new(), |i| i.path.clone()) }
/// Il modulo che contiene `a`: inizio, e la sezione `name` (indirizzo e lunghezza).
pub unsafe fn module(a: usize, name: &str) -> Option<(usize, usize, usize)> {
    let i = images().iter().find(|i| i.holds(a))?;
    let s = i.sections.iter().find(|s| s.name == name);
    Some((i.head, s.map_or(0, |s| s.at), s.map_or(0, |s| s.len)))
}

/// Per la spia: che cosa c'era in quel pezzo, e gli indirizzi di codice che si trovano sullo stack.
#[cfg(feature = "spia")]
pub unsafe fn trace(p: *mut u8) {
    let me = trace as *const () as usize;
    let sp: *const usize;
    core::arch::asm!("mov {}, rsp", out(reg) sp);
    say!("spia: pezzo {:x?}\nspia: io {me:x} filo principale {}\n", core::slice::from_raw_parts(p.cast::<usize>().sub(2), 10), thread::pthread_main_np());
    for i in 0..600 {
        let a = *sp.add(i);
        if let Some(m) = images().iter().find(|m| m.holds(a)) { say!("spia: {} {:x}\n", m.path.rsplit('/').next().unwrap_or(""), a - m.head); } else if a.abs_diff(me) < 6 << 20 { say!("spia: hmac {:x}\n", a.wrapping_sub(me) as isize); }
    }
}
