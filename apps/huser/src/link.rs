//! I collegamenti (`IShellLink`): così un programma di installazione dice che cosa va nel menu Start. Si salvano come li scrive
//! Windows (`.lnk`, formato pubblico MS-SHLLINK), e chi raccoglie l'app li rilegge (`scarta/src/setup.rs`).
use crate::com::{Table, BAD};
use crate::common::given;
use crate::shell::{guid, hand, Guid, NOT_IMPL, NO_INTERFACE};
use crate::*;

#[link(name = "kernel32")]
extern "system" {
    fn CreateFileW(p: *const u16, a: u32, s: u32, sec: usize, how: u32, f: u32, t: usize) -> usize;
    fn ReadFile(h: usize, b: *mut u8, n: u32, got: *mut u32, o: usize) -> i32;
    fn WriteFile(h: usize, b: *const u8, n: u32, got: *mut u32, o: usize) -> i32;
    fn CloseHandle(h: usize) -> i32;
    fn GetLastError() -> u32;
}

pub const CLASS: Guid = guid(0x0002_1401, 0, 0, 0xC000_0000_0000_0046);
const WIDE: Guid = guid(0x0002_14F9, 0, 0, 0xC000_0000_0000_0046);
const NARROW: Guid = guid(0x0002_14EE, 0, 0, 0xC000_0000_0000_0046);
const PERSIST: Guid = guid(0x10C, 0, 0, 0xC000_0000_0000_0046);
const FILE: Guid = guid(0x10B, 0, 0, 0xC000_0000_0000_0046);
const UNKNOWN: Guid = guid(0, 0, 0, 0xC000_0000_0000_0046);

/// Quello che va dove porta, che cosa dice, da che cartella parte, con che parole, e la sua icona.
const PATH: usize = 0;
const NAME: usize = 1;
const DIR: usize = 2;
const ARGS: usize = 3;
const ICON: usize = 4;

/// Tre facce, ognuna con la sua tabella: larga, stretta e come file.
#[repr(C)]
struct Link { faces: [*const (); 3], refs: u32, text: [Vec<u16>; 5], icon: i32, show: i32, key: u16, file: Vec<u16> }
/// Quello che ha in mano il programma: la faccia numero `N`.
#[repr(transparent)]
#[derive(Clone, Copy)]
pub struct Face<const N: usize>(pub *mut *const ());
unsafe fn it<'a, const N: usize>(p: Face<N>) -> &'a mut Link { &mut *(p.0.sub(N) as *mut Link) }

pub unsafe fn new() -> Face<0> {
    let faces = [&LARGE as *const _ as *const (), &SMALL as *const _ as *const (), &DISK as *const _ as *const ()];
    Face(alloc::boxed::Box::into_raw(alloc::boxed::Box::new(Link { faces, refs: 1, text: Default::default(), icon: 0, show: 1, key: 0, file: Vec::new() })) as _)
}

pub unsafe extern "system" fn query<const N: usize>(p: Face<N>, id: *const Guid, out: *mut *mut *const ()) -> i32 {
    let n = match id.read_unaligned() { UNKNOWN | WIDE => 0, NARROW => 1, PERSIST | FILE => 2, _ => { *out = core::ptr::null_mut(); return NO_INTERFACE } };
    it(p).refs += 1;
    *out = p.0.sub(N).add(n);
    0
}
unsafe extern "system" fn add<const N: usize>(p: Face<N>) -> u32 { it(p).refs += 1; it(p).refs }
pub unsafe extern "system" fn release<const N: usize>(p: Face<N>) -> u32 {
    it(p).refs -= 1;
    let n = it(p).refs;
    if n == 0 { drop(alloc::boxed::Box::from_raw(p.0.sub(N) as *mut Link)); }
    n
}
unsafe extern "system" fn get<const N: usize, const F: usize>(p: Face<N>, o: usize, n: i32) -> i32 { comdlg::put(&it(p).text[F], o, n.max(0) as usize, N == 0); 0 }
unsafe extern "system" fn set<const N: usize, const F: usize>(p: Face<N>, t: usize) -> i32 { it(p).text[F] = given(t, N == 0).unwrap_or_default(); 0 }
unsafe extern "system" fn get_path<const N: usize>(p: Face<N>, o: usize, n: i32, find: *mut u8, _f: u32) -> i32 {
    if !find.is_null() { find.write_bytes(0, if N == 0 { 592 } else { 320 }); }
    get::<N, PATH>(p, o, n);
    it(p).text[PATH].is_empty() as i32
}
unsafe extern "system" fn get_list<const N: usize>(p: Face<N>, o: *mut *mut u8) -> i32 {
    let t: Vec<u16> = it(p).text[PATH].iter().copied().chain([0]).collect();
    *o = shell::ILCreateFromPathW(t.as_ptr());
    (*o).is_null() as i32
}
unsafe extern "system" fn set_list<const N: usize>(p: Face<N>, l: *const u16) -> i32 {
    let mut b = [0u16; 260];
    if shell::SHGetPathFromIDListW(l, b.as_mut_ptr()) == 0 { return BAD as i32; }
    it(p).text[PATH] = units(b.as_ptr()).to_vec();
    0
}
unsafe extern "system" fn get_key<const N: usize>(p: Face<N>, o: *mut u16) -> i32 { *o = it(p).key; 0 }
unsafe extern "system" fn set_key<const N: usize>(p: Face<N>, k: u16) -> i32 { it(p).key = k; 0 }
unsafe extern "system" fn get_show<const N: usize>(p: Face<N>, o: *mut i32) -> i32 { *o = it(p).show; 0 }
unsafe extern "system" fn set_show<const N: usize>(p: Face<N>, k: i32) -> i32 { it(p).show = k; 0 }
unsafe extern "system" fn get_icon<const N: usize>(p: Face<N>, o: usize, n: i32, i: *mut i32) -> i32 { *i = it(p).icon; get::<N, ICON>(p, o, n) }
unsafe extern "system" fn set_icon<const N: usize>(p: Face<N>, t: usize, i: i32) -> i32 { it(p).icon = i; set::<N, ICON>(p, t) }
unsafe extern "system" fn relative<const N: usize>(_p: Face<N>, _t: usize, _r: u32) -> i32 { 0 }
unsafe extern "system" fn resolve<const N: usize>(_p: Face<N>, _w: usize, _f: u32) -> i32 { 0 }

const fn face<const N: usize>() -> Table<21> {
    table!(query::<N> add::<N> release::<N> get_path::<N> get_list::<N> set_list::<N> get::<N, NAME> set::<N, NAME> get::<N, DIR> set::<N, DIR> get::<N, ARGS> set::<N, ARGS>
        get_key::<N> set_key::<N> get_show::<N> set_show::<N> get_icon::<N> set_icon::<N> relative::<N> resolve::<N> set::<N, PATH>)
}
static LARGE: Table<21> = face::<0>();
static SMALL: Table<21> = face::<1>();
static DISK: Table<9> = table!(query::<2> add::<2> release::<2> class dirty load save saved current);

com! {
    fn class(_p: Face<2>, o: *mut Guid) -> i32 { o.write_unaligned(CLASS); 0 }
    fn dirty(_p: Face<2>) -> i32 { 0 }
    fn saved(_p: Face<2>, _f: *const u16) -> i32 { 0 }
    fn current(p: Face<2>, o: *mut *mut u16) -> i32 { hand(&it(p).file, o) }
    fn save(p: Face<2>, f: *const u16, _keep: i32) -> i32 {
        let l = it(p);
        if !f.is_null() { l.file = units(f).to_vec(); }
        let to: Vec<u16> = l.file.iter().copied().chain([0]).collect();
        let h = CreateFileW(to.as_ptr(), 0x4000_0000, 0, 0, 2, 0x80, 0);
        if h == usize::MAX { return 0x8007_0000u32 as i32 | GetLastError() as i32; }
        let (b, mut n) = (l.write(), 0);
        let ok = WriteFile(h, b.as_ptr(), b.len() as u32, &mut n, 0);
        CloseHandle(h);
        if ok != 0 { 0 } else { 0x8007_0000u32 as i32 | GetLastError() as i32 }
    }
    fn load(p: Face<2>, f: *const u16, _how: u32) -> i32 {
        let h = CreateFileW(f, 0x8000_0000, 1, 0, 3, 0, 0);
        if h == usize::MAX { return 0x8007_0000u32 as i32 | GetLastError() as i32; }
        let (mut b, mut n) = (alloc::vec![0; 1 << 16], 0);
        ReadFile(h, b.as_mut_ptr(), b.len() as u32, &mut n, 0);
        CloseHandle(h);
        b.truncate(n as usize);
        it(p).file = units(f).to_vec();
        if it(p).read(&b).is_some() { 0 } else { NOT_IMPL }
    }
}

impl Link {
    fn write(&self) -> Vec<u8> {
        let (mut b, w) = (Vec::new(), |b: &mut Vec<u8>, v: &[u32]| b.extend(v.iter().flat_map(|x| x.to_le_bytes())));
        // Il posto, le quattro parole (quelle che ci sono), testi larghi.
        let flags = (1..5).filter(|&i| !self.text[i].is_empty()).fold(0x82, |f, i| f | [0, 4, 0x10, 0x20, 0x40][i]);
        w(&mut b, &[0x4C, 0x0002_1401, 0, 0xC0, 0x4600_0000, flags, 0x20, 0, 0, 0, 0, 0, 0, 0, self.icon as u32, self.show as u32, self.key as u32, 0, 0]);
        let small = String::from_utf16_lossy(&self.text[PATH]);
        let (at, large) = (0x24 + 0x11, 0x24 + 0x11 + small.len() as u32 + 2);
        w(&mut b, &[large + 2 * self.text[PATH].len() as u32 + 4, 0x24, 1, 0x24, at, 0, large - 1, large, large + 2 * self.text[PATH].len() as u32 + 2, 0x11, 3, 0, 0x10]);
        b.push(0);
        b.extend(small.bytes().chain([0, 0]));
        b.extend(self.text[PATH].iter().chain(&[0, 0]).flat_map(|c| c.to_le_bytes()));
        for t in self.text[1..].iter().filter(|t| !t.is_empty()) {
            b.extend([t.len() as u16].iter().chain(t).flat_map(|c| c.to_le_bytes()));
        }
        w(&mut b, &[0]);
        b
    }
    fn read(&mut self, b: &[u8]) -> Option<()> {
        let n16 = |p: usize| Some(u16::from_le_bytes(b.get(p..p + 2)?.try_into().ok()?) as usize);
        let n32 = |p: usize| Some(u32::from_le_bytes(b.get(p..p + 4)?.try_into().ok()?) as usize);
        let large = |p: usize, n: usize| Some(b.get(p..p + 2 * n)?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>());
        if n32(0)? != 0x4C || n32(4)? != 0x0002_1401 { return None; }
        let (flags, mut p) = (n32(20)?, 0x4C);
        (self.icon, self.show, self.key) = (n32(56)? as i32, n32(60)? as i32, n16(64)? as u16);
        if flags & 1 != 0 { p += 2 + n16(p)?; }
        if flags & 2 != 0 {
            let at = if n32(p + 4)? >= 0x24 { n32(p + 28)? } else { 0 };
            self.text[PATH] = if at != 0 { large(p + at, b.get(p + at..)?.chunks_exact(2).position(|c| c == [0, 0])?)? } else {
                let t = b.get(p + n32(p + 16)?..)?;
                testo(&t[..t.iter().position(|&c| c == 0)?])
            };
            p += n32(p)?;
        }
        // In mezzo c'è il percorso visto dal collegamento.
        for (bit, i) in [(4, NAME), (8, 5), (0x10, DIR), (0x20, ARGS), (0x40, ICON)] {
            if flags & bit == 0 { continue; }
            let n = n16(p)?;
            let t = if flags & 0x80 != 0 { large(p + 2, n)? } else { testo(b.get(p + 2..p + 2 + n)?) };
            p += 2 + if flags & 0x80 != 0 { 2 * n } else { n };
            if i < 5 { self.text[i] = t; }
        }
        Some(())
    }
}
