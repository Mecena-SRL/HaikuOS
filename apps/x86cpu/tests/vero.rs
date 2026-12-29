//! Confronto col processore di questo computer: le istruzioni su registri sono uguali anche in 64 bit,
//! quindi si eseguono a caso dalle due parti e si guardano registri e indicatori (solo quelli definiti da Intel).
#![cfg(all(target_arch = "x86_64", target_os = "linux"))]
use x86cpu::*;

struct Ram(Vec<u8>);
impl Bus for Ram {
    fn read(&mut self, a: u32) -> u8 { self.0[a as usize] }
    fn write(&mut self, a: u32, v: u8) { self.0[a as usize] = v; }
}

/// Carica registri e indicatori, esegue `code`, li rilegge.
unsafe fn native(page: *mut u8, code: &[u8], r: &mut [u32; 8], flags: &mut u64) {
    let mut s: Vec<u8> = vec![0x53, 0x55, 0x56, 0x57, 0x48, 0x8b, 0x06, 0x50, 0x9d];
    for (op, d) in [(0x47, 0), (0x4f, 4), (0x57, 8), (0x5f, 12), (0x6f, 20), (0x77, 24), (0x7f, 28)] { s.extend([0x8b, op, d]); }
    s.extend(code);
    s.extend([0x57, 0x48, 0x8b, 0x7c, 0x24, 0x08]); // push rdi; mov rdi,[rsp+8]
    for (op, d) in [(0x47, 0), (0x4f, 4), (0x57, 8), (0x5f, 12), (0x6f, 20), (0x77, 24)] { s.extend([0x89, op, d]); }
    s.extend([0x58, 0x89, 0x47, 28, 0x9c, 0x58, 0x48, 0x8b, 0x74, 0x24, 0x08, 0x48, 0x89, 0x06]);
    s.extend([0x48, 0x83, 0xc4, 0x10, 0x5d, 0x5b, 0xc3]);
    core::ptr::copy_nonoverlapping(s.as_ptr(), page, s.len());
    let f: extern "sysv64" fn(*mut u32, *mut u64) = core::mem::transmute(page);
    f(r.as_mut_ptr(), flags);
}

#[test]
fn a_caso_come_il_processore_vero() {
    let page = unsafe { libc::mmap(core::ptr::null_mut(), 4096, 7, libc::MAP_PRIVATE | libc::MAP_ANONYMOUS, -1, 0) } as *mut u8;
    let mut seed = 0x2545f4914f6cdd1du64;
    let mut rnd = move || { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; seed };
    let all = CF | PF | AF | ZF | SF | OF;
    let mut done = 0;
    let mut ram = Ram(vec![0; 64]);
    while done < 400_000 {
        let mut word = || { let x = rnd(); match x >> 61 { 0 => 0, 1 => u32::MAX, 2 => 0x8000_0000, 3 => (x & 0xff) as u32, 4 => 0x7fff, _ => x as u32 } };
        let mut r: [u32; 8] = core::array::from_fn(|_| word());
        r[SP] = 0;
        let flags = 2 | rnd() as u32 & all;
        let op16 = rnd() % 2 == 0;
        // registri senza SP
        let mut reg = || [0, 1, 2, 3, 5, 6, 7][(rnd() % 7) as usize] as u8;
        let (g, m) = (reg(), reg());
        let x = rnd();
        let mrm = |g: u8| 0xc0 | g << 3 | m;
        let byte = x & 1 == 0;
        let w = !byte as u8;
        let ext = (x >> 8 & 7) as u8;
        let imm = (x >> 16) as u8;
        let size = if byte { 1 } else if op16 { 2 } else { 4 };
        // (byte dell'istruzione, indicatori da non guardare)
        let (mut code, undefined): (Vec<u8>, u32) = match x >> 40 & 15 {
            0 | 1 => (vec![ext << 3 | (imm & 2) | w, mrm(g)], if matches!(ext, 1 | 4 | 6) { AF } else { 0 }),
            2 => (vec![if byte { 0x80 } else { 0x83 }, mrm(ext), imm], if matches!(ext, 1 | 4 | 6) { AF } else { 0 }),
            3 | 4 => {
                let kind = x >> 48 & 3;
                let cl = if kind >= 2 { r[CX] as u8 } else if kind == 1 { 1 } else { imm };
                let n = (cl & 31) as u32;
                let mut u = if n > 1 { OF } else { 0 };
                if ext >= 4 && n != 0 { u |= AF; }
                if ext >= 4 && n >= 8 * size { u |= CF; }
                (match kind { 0 => vec![0xc0 | w, mrm(ext), imm], 1 => vec![0xd0 | w, mrm(ext)], _ => vec![0xd2 | w, mrm(ext)] }, u)
            }
            5 => (vec![0xf6 | w, mrm(ext.max(2))], match ext.max(2) { 4 | 5 => SF | ZF | AF | PF, 6 | 7 => all, _ => 0 }),
            6 => (vec![if byte { 0xfe } else { 0xff }, mrm(ext & 1)], 0),
            7 => (vec![0x0f, 0xaf, mrm(g)], SF | ZF | AF | PF),
            8 => (vec![0x6b, mrm(g), imm], SF | ZF | AF | PF),
            9 => (vec![0x0f, [0xa3, 0xab, 0xb3, 0xbb][(ext & 3) as usize], mrm(g)], PF | AF | SF | OF),
            10 => (vec![0x0f, 0xba, mrm(4 | ext), imm], PF | AF | SF | OF),
            11 => {
                let by_cl = ext & 1;
                let n = if by_cl == 1 { r[CX] as u8 } else { imm } & 31;
                if op16 && n > 16 { continue; }
                let mut code = vec![0x0f, if ext & 2 == 0 { 0xa4 } else { 0xac } | by_cl, mrm(g)];
                if by_cl == 0 { code.push(imm); }
                (code, if n == 0 { 0 } else if n == 1 { AF } else { AF | OF })
            }
            12 => (vec![0x0f, 0xbc | ext & 1, mrm(g)], CF | PF | AF | SF | OF),
            13 => (vec![0x0f, [0xb6, 0xb7, 0xbe, 0xbf][(ext & 3) as usize], mrm(g)], 0),
            14 => (vec![[0x98, 0x99, 0xf5, 0xf8, 0xf9, 0x90 | g, 0x9f, 0x9e][ext as usize]], 0),
            _ => (vec![0x0f, 0x90 | imm & 15, mrm(0)], 0),
        };
        // BSF/BSR di zero lascia la destinazione non definita.
        if code.starts_with(&[0x0f]) && code[1] & 0xfe == 0xbc {
            let v = r[m as usize] & if op16 { 0xffff } else { u32::MAX };
            if v == 0 { continue; }
        }
        if op16 { code.insert(0, 0x66); }
        let mut c = Cpu::default();
        c.seg[CS].big = true;
        c.r = r;
        c.flags = flags;
        ram.0[..code.len()].copy_from_slice(&code);
        match c.step(&mut ram) {
            Ok(()) => {}
            Err(Stop::Fault(0)) => continue,
            Err(e) => panic!("{code:02x?}: {e:?}"),
        }
        let mut n = r;
        let mut nf = flags as u64;
        unsafe { native(page, &code, &mut n, &mut nf) };
        let look = all & !undefined;
        assert!(c.r == n && c.flags & look == nf as u32 & look,
            "{code:02x?}\nprima {r:08x?} {flags:x}\nnoi   {:08x?} {:x}\nvero  {n:08x?} {:x}", c.r, c.flags & look, nf as u32 & look);
        done += 1;
    }
}
