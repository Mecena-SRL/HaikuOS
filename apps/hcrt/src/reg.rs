//! Il registro di Windows, tutto dentro al programma: ogni app ha il suo e non vede quello delle altre. Quello che un'app
//! installata ci scrive resta in `FILE`, nella sua cartella: una riga per ogni cambio, rilette in ordine all'avvio.
//! Un `.exe` aperto dal Terminale quella cartella non ce l'ha: il suo registro dura finché gira.
use crate::*;
use alloc::{collections::BTreeMap, format, string::ToString};

/// In `desk::linux::CASA`, che c'è solo per le app installate.
const FILE: &str = "C:\\home\\user\\.registro";
const ROOTS: [&str; 7] = ["HKLM\\Software\\Classes", "HKCU", "HKLM", "HKU", "HKPD", "HKCC", "HKDD"];
/// Quello che i programmi si aspettano di trovare: chiave, nome, valore.
const NT: &str = "HKLM\\Software\\Microsoft\\Windows NT\\CurrentVersion";
const WIN: &str = "HKLM\\Software\\Microsoft\\Windows\\CurrentVersion";
const TEXTS: [(&str, &str, &str); 8] = [
    (NT, "ProductName", "Windows 10 Pro"), (NT, "CurrentVersion", "6.3"), (NT, "CurrentBuild", "19045"), (NT, "CurrentBuildNumber", "19045"),
    (NT, "SystemRoot", "C:\\Windows"), (WIN, "ProgramFilesDir", "C:\\Program Files"), (WIN, "CommonFilesDir", "C:\\Program Files\\Common Files"),
    ("HKCU\\Control Panel\\International", "LocaleName", "it-IT"),
];
const NUMBERS: [(&str, &str, u32); 4] = [
    (NT, "CurrentMajorVersionNumber", 10), (NT, "CurrentMinorVersionNumber", 0),
    ("HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize", "AppsUseLightTheme", 1),
    ("HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize", "SystemUsesLightTheme", 1),
];

#[link(name = "kernel32")]
extern "system" {
    fn ExpandEnvironmentStringsW(p: *const u16, o: *mut u16, n: u32) -> u32;
}

struct Value { name: String, kind: u32, data: Vec<u8> }
#[derive(Default)]
struct Key { name: String, values: Vec<Value> }
/// Le chiavi per percorso intero, minuscolo; quelle aperte; il file dei cambi (0: non ancora aperto).
struct Reg { keys: BTreeMap<String, Key>, open: Vec<Option<String>>, file: Handle }
static mut REG: Option<Reg> = None;
static mut LOCK: Lock = Lock::new();
const TAG: usize = 0x5200_0000;

fn low(s: &str) -> String {
    s.to_lowercase()
}
fn data_of(kind: u32, d: &[u8]) -> bool {
    matches!(kind, 1 | 2 | 7) && d.len() % 2 == 0
}
/// Un nome in una riga: i segni di controllo e `%` in cifre.
fn safe(s: &str) -> String {
    s.chars().fold(String::new(), |mut o, c| { if c < ' ' || c == '%' { o += &format!("%{:02x}", c as u32) } else { o.push(c) } o })
}
fn plain(s: &str) -> String {
    let mut o = String::new();
    let mut p = s.split('%');
    o += p.next().unwrap_or("");
    for x in p {
        if let Some(c) = x.get(..2).and_then(|h| u8::from_str_radix(h, 16).ok()) { o.push(c as char); o += &x[2..]; }
    }
    o
}

impl Reg {
    unsafe fn load() -> Reg {
        let mut r = Reg { keys: BTreeMap::new(), open: Vec::new(), file: 0 };
        ROOTS.iter().for_each(|k| _ = r.make(k));
        for (k, n, v) in TEXTS { r.set(k, n, 1, &v.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect::<Vec<_>>()); }
        for (k, n, v) in NUMBERS { r.set(k, n, 4, &v.to_le_bytes()); }
        let path = wide(FILE.as_bytes());
        let h = CreateFileW(path.as_ptr(), 0x8000_0000, 7, 0, 3, 0, 0);
        if h == usize::MAX as Handle { return r; }
        let (mut b, mut got) = (Vec::new(), 1);
        while got != 0 {
            let n = b.len();
            b.resize(n + (1 << 16), 0);
            if ReadFile(h, b.as_mut_ptr().add(n), 1 << 16, &mut got, 0) == 0 { got = 0; }
            b.truncate(n + got as usize);
        }
        CloseHandle(h);
        let text = String::from_utf8_lossy(&b);
        let mut lines = 0;
        for l in text.lines() {
            lines += 1;
            let mut f = l.split('\t');
            let (what, key) = (f.next().unwrap_or(""), plain(f.next().unwrap_or("")));
            match (what, f.next(), f.next(), f.next()) {
                ("+", ..) => _ = r.make(&key),
                ("-", ..) => r.cut(&key),
                ("x", Some(n), ..) => r.unset(&key, &plain(n)),
                ("=", Some(n), Some(k), Some(d)) => {
                    let d: Vec<u8> = (0..d.len() / 2).filter_map(|i| d.get(2 * i..2 * i + 2).and_then(|h| u8::from_str_radix(h, 16).ok())).collect();
                    r.set(&key, &plain(n), k.parse().unwrap_or(0), &d);
                }
                _ => {}
            }
        }
        // Più cambi che cose: si riscrive solo quello che c'è.
        if lines > 64 + 2 * r.keys.values().map(|k| k.values.len() + 1).sum::<usize>() {
            let mut t = String::new();
            for (p, k) in &r.keys {
                t += &format!("+\t{}\n", safe(&r.full(p)));
                for v in &k.values { t += &line(&r.full(p), v); }
            }
            let new = wide(format!("{FILE}~").as_bytes());
            let h = CreateFileW(new.as_ptr(), 0x4000_0000, 0, 0, 2, 0, 0);
            if h != usize::MAX as Handle {
                let ok = WriteFile(h, t.as_ptr(), t.len() as u32, &mut got, 0) != 0 && got as usize == t.len();
                CloseHandle(h);
                if ok { MoveFileExW(new.as_ptr(), path.as_ptr(), 1); }
            }
        }
        r
    }
    /// Il percorso con le maiuscole di chi lo ha creato.
    fn full(&self, p: &str) -> String {
        let mut o = String::new();
        for (i, _) in p.match_indices('\\').chain([(p.len(), "")]) {
            if !o.is_empty() { o.push('\\'); }
            o += self.keys.get(&p[..i]).map_or(&p[p[..i].rfind('\\').map_or(0, |x| x + 1)..i], |k| &k.name);
        }
        o
    }
    /// Crea la chiave e quelle sopra; vero se non c'era.
    fn make(&mut self, k: &str) -> bool {
        let mut new = false;
        for (i, _) in k.match_indices('\\').chain([(k.len(), "")]) {
            new = !self.keys.contains_key(&low(&k[..i]));
            if new { self.keys.insert(low(&k[..i]), Key { name: k[k[..i].rfind('\\').map_or(0, |x| x + 1)..i].into(), values: Vec::new() }); }
        }
        new
    }
    fn set(&mut self, k: &str, n: &str, kind: u32, d: &[u8]) {
        self.make(k);
        let v = &mut self.keys.get_mut(&low(k)).unwrap().values;
        match v.iter_mut().find(|v| low(&v.name) == low(n)) {
            Some(v) => (v.kind, v.data) = (kind, d.into()),
            None => v.push(Value { name: n.into(), kind, data: d.into() }),
        }
    }
    fn unset(&mut self, k: &str, n: &str) {
        if let Some(k) = self.keys.get_mut(&low(k)) { k.values.retain(|v| low(&v.name) != low(n)); }
    }
    /// Toglie la chiave e tutto quello che c'è sotto.
    fn cut(&mut self, k: &str) {
        let (k, sub) = (low(k), low(k) + "\\");
        self.keys.retain(|p, _| *p != k && !p.starts_with(&sub));
    }
    /// I nomi delle chiavi subito sotto.
    fn subs<'a>(&'a self, k: &str) -> impl Iterator<Item = &'a str> {
        let pre = low(k) + "\\";
        let n = pre.len();
        self.keys.range(pre.clone()..).take_while(move |(p, _)| p.starts_with(&pre)).filter(move |(p, _)| !p[n..].contains('\\')).map(|(_, k)| &k.name[..])
    }
    /// Un cambio nel file, se c'è dove.
    unsafe fn log(&mut self, l: &str) {
        if self.file == 0 as Handle {
            self.file = CreateFileW(wide(FILE.as_bytes()).as_ptr(), 4, 3, 0, 4, 0, 0);
        }
        if self.file != usize::MAX as Handle { WriteFile(self.file, l.as_ptr(), l.len() as u32, &mut 0, 0); }
    }
    /// La chiave `sub` di `h`: percorso intero.
    fn path(&self, h: usize, sub: &str) -> Option<String> {
        let base = match h as u32 {
            r @ 0x8000_0000..=0x8000_0006 => ROOTS[(r & 7) as usize].to_string(),
            h => self.open.get((h as usize).checked_sub(TAG)? / 4)?.clone()?,
        };
        Some(sub.split('\\').filter(|p| !p.is_empty()).fold(base, |b, p| b + "\\" + p))
    }
    fn hold(&mut self, p: String) -> usize {
        let i = self.open.iter().position(Option::is_none).unwrap_or(self.open.len());
        if i == self.open.len() { self.open.push(None); }
        self.open[i] = Some(p);
        TAG + 4 * i
    }
    fn value(&self, k: &str, n: &str) -> Option<&Value> {
        self.keys.get(&low(k))?.values.iter().find(|v| low(&v.name) == low(n))
    }
}
fn line(k: &str, v: &Value) -> String {
    let mut l = format!("=\t{}\t{}\t{}\t", safe(k), safe(&v.name), v.kind);
    v.data.iter().for_each(|b| l += &format!("{b:02x}"));
    l + "\n"
}

/// Testo stretto o largo: chi chiama passa solo l'indirizzo.
trait Text: Copy + Default {
    unsafe fn text(p: usize) -> String;
    fn list(s: &str) -> Vec<Self>;
    /// I dati di un valore, dal programma a noi e da noi al programma: i testi qui sono sempre larghi.
    fn take(kind: u32, d: &[u8]) -> Vec<u8>;
    fn hand(kind: u32, d: &[u8]) -> Vec<u8>;
}
impl Text for u16 {
    unsafe fn text(p: usize) -> String { if p == 0 { String::new() } else { String::from_utf16_lossy(units(p as _)) } }
    fn list(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }
    fn take(_k: u32, d: &[u8]) -> Vec<u8> { d.into() }
    fn hand(_k: u32, d: &[u8]) -> Vec<u8> { d.into() }
}
impl Text for u8 {
    unsafe fn text(p: usize) -> String { if p == 0 { String::new() } else { String::from_utf8_lossy(bytes(p as _)).into_owned() } }
    fn list(s: &str) -> Vec<u8> { s.bytes().chain([0]).collect() }
    fn take(k: u32, d: &[u8]) -> Vec<u8> { if matches!(k, 1 | 2 | 7) { String::from_utf8_lossy(d).encode_utf16().flat_map(u16::to_le_bytes).collect() } else { d.into() } }
    fn hand(k: u32, d: &[u8]) -> Vec<u8> { if data_of(k, d) { narrow(&d.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()) } else { d.into() } }
}
/// `s` in `o`, che ha posto per `*n` lettere con lo zero; in `n` quante sono, senza.
unsafe fn name_out<T: Text>(s: &str, o: usize, n: *mut u32) -> i32 {
    let v = T::list(s);
    if n.is_null() { return 0; }
    let room = *n as usize;
    *n = v.len() as u32 - 1;
    if o == 0 { return 0; }
    if room < v.len() { return 234; }
    core::ptr::copy_nonoverlapping(v.as_ptr(), o as *mut T, v.len());
    0
}
unsafe fn data_out(d: &[u8], o: *mut u8, n: *mut u32) -> i32 {
    if n.is_null() { return if o.is_null() { 0 } else { 87 }; }
    let room = core::mem::replace(&mut *n, d.len() as u32) as usize;
    if o.is_null() { return 0; }
    if room < d.len() { return 234; }
    core::ptr::copy_nonoverlapping(d.as_ptr(), o, d.len());
    0
}
unsafe fn put32(p: *mut u32, v: usize) {
    if !p.is_null() { *p = v as u32; }
}

/// Uno alla volta sul registro; `f` ha anche il percorso di `sub` in `h`. 6: la maniglia non è buona.
unsafe fn with(h: usize, sub: &str, f: impl FnOnce(&mut Reg, String) -> i32) -> i32 {
    let lock = &mut *&raw mut LOCK;
    lock.take();
    let reg = (*&raw mut REG).get_or_insert_with(|| unsafe { Reg::load() });
    let r = match reg.path(h, sub) {
        Some(p) => f(reg, p),
        None => 6,
    };
    lock.leave();
    r
}
/// Come `with`, ma la chiave deve esserci.
unsafe fn has(h: usize, sub: &str, f: impl FnOnce(&mut Reg, String) -> i32) -> i32 {
    with(h, sub, |r, p| if r.keys.contains_key(&low(&p)) { f(r, p) } else { 2 })
}
unsafe fn open<T: Text>(h: usize, sub: usize, out: *mut usize) -> i32 {
    has(h, &T::text(sub), |r, p| { *out = r.hold(p); 0 })
}
unsafe fn create<T: Text>(h: usize, sub: usize, out: *mut usize, how: *mut u32) -> i32 {
    with(h, &T::text(sub), |r, p| {
        let new = r.make(&p);
        if new { r.log(&format!("+\t{}\n", safe(&p))); }
        put32(how, if new { 1 } else { 2 });
        if !out.is_null() { *out = r.hold(p); }
        0
    })
}
unsafe fn query<T: Text>(h: usize, sub: usize, n: usize, kind: *mut u32, o: *mut u8, size: *mut u32) -> i32 {
    has(h, &T::text(sub), |r, p| {
        let Some(v) = r.value(&p, &T::text(n)) else { return 2 };
        put32(kind, v.kind as usize);
        data_out(&T::hand(v.kind, &v.data), o, size)
    })
}
unsafe fn store<T: Text>(h: usize, sub: usize, n: usize, kind: u32, d: *const u8, size: u32) -> i32 {
    let d = if d.is_null() { Vec::new() } else { T::take(kind, core::slice::from_raw_parts(d, size as usize)) };
    with(h, &T::text(sub), |r, p| {
        let v = Value { name: T::text(n), kind, data: d };
        r.set(&p, &v.name, kind, &v.data);
        r.log(&line(&p, &v));
        0
    })
}
unsafe fn erase<T: Text>(h: usize, sub: usize, n: usize) -> i32 {
    has(h, &T::text(sub), |r, p| {
        let n = T::text(n);
        if r.value(&p, &n).is_none() { return 2; }
        r.unset(&p, &n);
        r.log(&format!("x\t{}\t{}\n", safe(&p), safe(&n)));
        0
    })
}
/// `all`: con quello che c'è sotto; altrimenti solo se è vuota.
unsafe fn delete<T: Text>(h: usize, sub: usize, all: bool) -> i32 {
    let sub = T::text(sub);
    has(h, &sub, |r, p| {
        if !all && r.subs(&p).next().is_some() { return 5; }
        r.cut(&p);
        r.log(&format!("-\t{}\n", safe(&p)));
        // Senza nome si svuota soltanto.
        if all && sub.is_empty() { r.make(&p); r.log(&format!("+\t{}\n", safe(&p))); }
        0
    })
}
unsafe fn get<T: Text>(h: usize, sub: usize, n: usize, want: u32, kind: *mut u32, o: *mut u8, size: *mut u32) -> i32 {
    has(h, &T::text(sub), |r, p| {
        let Some(v) = r.value(&p, &T::text(n)) else { return 2 };
        let (mut k, mut d) = (v.kind, v.data.clone());
        if matches!(k, 1 | 2 | 7) {
            // Con lo zero in fondo, sempre.
            for _ in 0..1 + (k == 7) as usize { if !d.ends_with(&[0, 0]) || (k == 7 && !d.ends_with(&[0; 4])) { d.extend([0, 0]); } }
        }
        if k == 2 && want & 0x1000_0000 == 0 {
            let s: Vec<u16> = d.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            let mut o = alloc::vec![0u16; ExpandEnvironmentStringsW(s.as_ptr(), core::ptr::null_mut(), 0) as usize];
            ExpandEnvironmentStringsW(s.as_ptr(), o.as_mut_ptr(), o.len() as u32);
            (k, d) = (1, o.into_iter().flat_map(u16::to_le_bytes).collect());
        }
        let bit = match k { 0 => 1, 1 => 2, 2 => 4, 3 => 8, 4 => 0x10, 7 => 0x20, 11 => 0x40, _ => 0 };
        if want & 0xFFFF & bit == 0 && want & 0xFFFF != 0xFFFF { return 1630; }
        put32(kind, k as usize);
        data_out(&T::hand(k, &d), o, size)
    })
}
unsafe fn enum_key<T: Text>(h: usize, i: u32, o: usize, n: *mut u32) -> i32 {
    has(h, "", |r, p| r.subs(&p).nth(i as usize).map_or(259, |s| name_out::<T>(s, o, n)))
}

/// Ogni funzione nelle due forme, larga e stretta (`T`). I testi sono indirizzi: quali, lo dice la forma.
macro_rules! two {
    ($($w:ident $a:ident ($($p:ident: $t:ty),*) $b:block)*) => { $(
        #[export_name = concat!("k_", stringify!($w))] pub unsafe extern "C" fn $w($($p: $t),*) -> i32 { type T = u16; $b }
        #[export_name = concat!("k_", stringify!($a))] pub unsafe extern "C" fn $a($($p: $t),*) -> i32 { type T = u8; $b }
    )* };
}
two! {
    RegOpenKeyExW RegOpenKeyExA(h: usize, sub: usize, _o: u32, _sam: u32, out: *mut usize) { open::<T>(h, sub, out) }
    RegOpenKeyW RegOpenKeyA(h: usize, sub: usize, out: *mut usize) { open::<T>(h, sub, out) }
    RegCreateKeyExW RegCreateKeyExA(h: usize, sub: usize, _r: u32, _class: usize, _o: u32, _sam: u32, _sa: usize, out: *mut usize, how: *mut u32) { create::<T>(h, sub, out, how) }
    RegCreateKeyW RegCreateKeyA(h: usize, sub: usize, out: *mut usize) { create::<T>(h, sub, out, core::ptr::null_mut()) }
    RegQueryValueExW RegQueryValueExA(h: usize, n: usize, _r: usize, kind: *mut u32, o: *mut u8, size: *mut u32) { query::<T>(h, 0, n, kind, o, size) }
    RegQueryValueW RegQueryValueA(h: usize, sub: usize, o: *mut u8, size: *mut u32) { query::<T>(h, sub, 0, core::ptr::null_mut(), o, size) }
    RegGetValueW RegGetValueA(h: usize, sub: usize, n: usize, want: u32, kind: *mut u32, o: *mut u8, size: *mut u32) { get::<T>(h, sub, n, want, kind, o, size) }
    RegSetValueExW RegSetValueExA(h: usize, n: usize, _r: u32, kind: u32, d: *const u8, size: u32) { store::<T>(h, 0, n, kind, d, size) }
    RegSetValueW RegSetValueA(h: usize, sub: usize, kind: u32, d: usize, _n: u32) { let v = T::list(&T::text(d)); store::<T>(h, sub, 0, kind, v.as_ptr() as _, core::mem::size_of_val(&v[..]) as u32) }
    RegSetKeyValueW RegSetKeyValueA(h: usize, sub: usize, n: usize, kind: u32, d: *const u8, size: u32) { store::<T>(h, sub, n, kind, d, size) }
    RegDeleteValueW RegDeleteValueA(h: usize, n: usize) { erase::<T>(h, 0, n) }
    RegDeleteKeyValueW RegDeleteKeyValueA(h: usize, sub: usize, n: usize) { erase::<T>(h, sub, n) }
    RegDeleteKeyW RegDeleteKeyA(h: usize, sub: usize) { delete::<T>(h, sub, false) }
    RegDeleteKeyExW RegDeleteKeyExA(h: usize, sub: usize, _sam: u32, _r: u32) { delete::<T>(h, sub, false) }
    RegDeleteTreeW RegDeleteTreeA(h: usize, sub: usize) { delete::<T>(h, sub, true) }
    RegEnumKeyExW RegEnumKeyExA(h: usize, i: u32, o: usize, n: *mut u32, _r: usize, class: usize, cn: *mut u32, t: *mut u64) {
        if !t.is_null() { *t = 0; }
        if !cn.is_null() { name_out::<T>("", class, cn); }
        enum_key::<T>(h, i, o, n)
    }
    RegEnumKeyW RegEnumKeyA(h: usize, i: u32, o: usize, n: u32) { enum_key::<T>(h, i, o, &mut { n }) }
    RegEnumValueW RegEnumValueA(h: usize, i: u32, o: usize, n: *mut u32, _r: usize, kind: *mut u32, d: *mut u8, size: *mut u32) {
        has(h, "", |r, p| {
            let Some(v) = r.keys[&low(&p)].values.get(i as usize) else { return 259 };
            put32(kind, v.kind as usize);
            let (a, b) = (name_out::<T>(&v.name, o, n), data_out(&T::hand(v.kind, &v.data), d, size));
            if a != 0 { a } else { b }
        })
    }
    RegQueryInfoKeyW RegQueryInfoKeyA(h: usize, class: usize, cn: *mut u32, _r: usize, keys: *mut u32, key_max: *mut u32, class_max: *mut u32, values: *mut u32, name_max: *mut u32, data_max: *mut u32, sec: *mut u32, t: *mut u64) {
        has(h, "", |r, p| {
            let v = &r.keys[&low(&p)].values;
            name_out::<T>("", class, cn);
            put32(keys, r.subs(&p).count());
            put32(key_max, r.subs(&p).map(|s| T::list(s).len() - 1).max().unwrap_or(0));
            put32(class_max, 0);
            put32(values, v.len());
            put32(name_max, v.iter().map(|v| T::list(&v.name).len() - 1).max().unwrap_or(0));
            put32(data_max, v.iter().map(|v| T::hand(v.kind, &v.data).len()).max().unwrap_or(0));
            put32(sec, 0);
            if !t.is_null() { *t = 0; }
            0
        })
    }
    RegConnectRegistryW RegConnectRegistryA(m: usize, h: usize, out: *mut usize) { if m == 0 { *out = h; 0 } else { 53 } }
    SHGetValueW SHGetValueA(h: usize, sub: usize, n: usize, kind: *mut u32, o: *mut u8, size: *mut u32) { get::<T>(h, sub, n, 0xFFFF, kind, o, size) }
    SHSetValueW SHSetValueA(h: usize, sub: usize, n: usize, kind: u32, d: *const u8, size: u32) { store::<T>(h, sub, n, kind, d, size) }
    SHDeleteValueW SHDeleteValueA(h: usize, sub: usize, n: usize) { erase::<T>(h, sub, n) }
    SHDeleteKeyW SHDeleteKeyA(h: usize, sub: usize) { delete::<T>(h, sub, true) }
    SHDeleteEmptyKeyW SHDeleteEmptyKeyA(h: usize, sub: usize) { delete::<T>(h, sub, false) }
}
k! {
    fn RegCloseKey(h: usize) -> i32 { with(h, "", |r, _| { if let Some(k) = h.checked_sub(TAG).and_then(|i| r.open.get_mut(i / 4)) { *k = None; } 0 }) }
    fn RegFlushKey(_h: usize) -> i32 { 0 }
    fn RegOpenCurrentUser(_sam: u32, out: *mut usize) -> i32 { *out = 0x8000_0001; 0 }
    fn RegNotifyChangeKeyValue(_h: usize, _sub: i32, _what: u32, _e: usize, _later: i32) -> i32 { 0 }
}
