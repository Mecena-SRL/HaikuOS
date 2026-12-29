//! Il traduttore contro l'interprete, su blocchi di istruzioni a caso. Il codice ARM64 si può eseguire solo su ARM64:
//! `CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_RUNNER=qemu-aarch64 \
//! cargo test --release --target aarch64-unknown-linux-musl`
#![cfg(target_arch = "aarch64")]

use x64::*;

const BASE: u64 = 0x10000;
const CODE: u64 = 0x1000;
const LEN: usize = 4096;

struct Ram {
    code: Vec<u8>,
    data: Vec<u8>,
    fault: Option<u64>,
}

impl Bus for Ram {
    fn load(&mut self, a: u64, n: u32) -> u64 {
        let (m, at) = if a >= BASE { (&self.data, a - BASE) } else { (&self.code, a.wrapping_sub(CODE)) };
        if at.checked_add(n as u64).is_none_or(|e| e > m.len() as u64) {
            self.fault.get_or_insert(a);
            return 0;
        }
        (0..n as usize).rev().fold(0, |v, i| v << 8 | m[at as usize + i] as u64)
    }
    fn store(&mut self, a: u64, n: u32, v: u64) {
        let at = a.wrapping_sub(BASE);
        if at.checked_add(n as u64).is_none_or(|e| e > self.data.len() as u64) {
            self.fault.get_or_insert(a);
            return;
        }
        (0..n as usize).for_each(|i| self.data[at as usize + i] = (v >> (8 * i)) as u8);
    }
    fn stopped(&self) -> bool {
        self.fault.is_some()
    }
}

struct Dice(u64);
impl Dice {
    fn next(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
}

/// Un'istruzione a caso fra quelle tradotte. La memoria è `[r15+d]`; RSP e R15 non si scrivono.
fn instruction(d: &mut Dice, out: &mut Vec<u8>, last: bool) {
    let reg = |d: &mut Dice| [0, 1, 2, 3, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14][d.next(14) as usize];
    let (g, r) = (reg(d), reg(d));
    let wide = d.next(2) as u8;
    let mem = d.next(3) == 0;
    // Uno ogni tanto fuori dalla memoria, per i guasti.
    let disp: i32 = if d.next(40) == 0 { 0x10000 } else { d.next(240) as i32 - 120 };
    let modrm = |out: &mut Vec<u8>, op: &[u8], g: u8, two: bool| {
        let rm: u8 = if mem { 15 } else { r };
        out.push(0x40 | wide << 3 | (g >> 3) << 2 | rm >> 3);
        if two {
            out.push(0x0F);
        }
        out.extend(op);
        if mem {
            out.push(0x80 | (g & 7) << 3 | 7);
            out.extend(disp.to_le_bytes());
        } else {
            out.push(0xC0 | (g & 7) << 3 | (rm & 7));
        }
    };
    let imm = d.next(u64::MAX) as u32;
    if last {
        match d.next(5) {
            0 => out.extend([0x70 + d.next(16) as u8, d.next(100) as u8]),
            1 => {
                out.extend([0x0F, 0x80 + d.next(16) as u8]);
                out.extend(imm.to_le_bytes());
            }
            2 => {
                out.push(0xE8);
                out.extend(imm.to_le_bytes());
            }
            3 => out.push(0xC3),
            _ => out.extend([0xEB, d.next(100) as u8]),
        }
        return;
    }
    let alu = [0u8, 1, 2, 3, 4, 5, 6, 7][d.next(8) as usize];
    match d.next(16) {
        0 => modrm(out, &[alu << 3 | 1], g, false),
        1 => modrm(out, &[alu << 3 | 3], g, false),
        2 => modrm(out, &[alu << 3], g, false),
        3 => {
            modrm(out, &[0x83], alu, false);
            out.push(imm as u8);
        }
        4 => {
            modrm(out, &[0x81], alu, false);
            out.extend(imm.to_le_bytes());
        }
        5 => modrm(out, &[[0x88, 0x89, 0x8A, 0x8B][d.next(4) as usize]], g, false),
        6 => {
            modrm(out, &[0xC7], 0, false);
            out.extend(imm.to_le_bytes());
        }
        7 => modrm(out, &[[0xB6, 0xB7, 0xBE, 0xBF][d.next(4) as usize]], g, true),
        8 => modrm(out, &[0xAF], g, true),
        9 => {
            modrm(out, &[0xC1], [0, 1, 4, 5, 7][d.next(5) as usize], false);
            out.push(imm as u8);
        }
        10 => modrm(out, &[0xD3], [4, 5, 7][d.next(3) as usize], false),
        11 => modrm(out, &[0xFF], d.next(2) as u8, false),
        12 => {
            // LEA con base, indice e scala.
            out.extend([0x48 | (g >> 3) << 2 | (r >> 3) << 1 | 1, 0x8D, 0x84 | (g & 7) << 3, (imm as u8 & 0xC0) | (r & 7) << 3 | 7]);
            out.extend(imm.to_le_bytes());
        }
        13 => {
            if r >= 8 {
                out.push(0x41);
            }
            out.push(0x50 | r & 7);
        }
        14 => {
            if r >= 8 {
                out.push(0x41);
            }
            out.push(0x58 | r & 7);
        }
        _ => {
            modrm(out, &[0x63], g, false);
        }
    }
}

/// Il codice appena scritto, visto da chi legge le istruzioni.
fn fresh(at: usize, len: usize) {
    for a in (at & !63..at + len).step_by(64) {
        // SAFETY: manutenzione della cache su memoria nostra.
        unsafe { core::arch::asm!("dc cvau, {a}", "dsb ish", "ic ivau, {a}", a = in(reg) a) };
    }
    // SAFETY: solo barriere.
    unsafe { core::arch::asm!("dsb ish", "isb") };
}

#[test]
fn come_l_interprete() {
    let size = 1 << 16;
    // SAFETY: memoria nostra, scrivibile ed eseguibile solo in questa prova.
    let buf = unsafe { libc::mmap(core::ptr::null_mut(), size, libc::PROT_READ | libc::PROT_WRITE | libc::PROT_EXEC, libc::MAP_PRIVATE | libc::MAP_ANONYMOUS, -1, 0) };
    assert_ne!(buf, libc::MAP_FAILED);
    let words = unsafe { core::slice::from_raw_parts_mut(buf as *mut u32, size / 4) };
    let mut d = Dice(0x9E37_79B9_7F4A_7C15);
    let (mut blocks, mut faults, mut all) = (0, 0, 0);
    for round in 0..20_000 {
        let mut code = Vec::new();
        let n = 1 + d.next(12);
        (0..n).for_each(|k| instruction(&mut d, &mut code, k + 1 == n));
        code.resize(code.len() + 16, 0xF4);
        let mut start = Cpu { ip: CODE, flags: 2 | d.next(2) | d.next(2) << 6 | d.next(2) << 7 | d.next(2) << 11, ..Default::default() };
        for r in &mut start.r {
            *r = match d.next(4) {
                0 => d.next(3).wrapping_sub(1),
                1 => 1 << d.next(64),
                _ => d.next(u64::MAX),
            };
        }
        start.r[RSP] = BASE + 2048;
        start.r[15] = BASE + 1024;
        let data: Vec<u8> = (0..LEN).map(|_| d.next(256) as u8).collect();
        let ram = || Ram { code: code.clone(), data: data.clone(), fault: None };

        let mut jr = ram();
        let mut j = start;
        let Some((len, count)) = jit::translate(&mut ram(), CODE, words) else { continue };
        // SAFETY: le parole appena scritte.
        let failed = unsafe {
            fresh(buf as usize, len * 4);
            jit::run(buf as *const u32, &mut j, &mut jr)
        };
        let mut ir = ram();
        let mut i = start;
        let mut fault = false;
        for _ in 0..count {
            let before = i;
            i.step(&mut ir).unwrap_or_else(|e| panic!("giro {round}: {e:?} {code:02x?}"));
            if ir.fault.is_some() {
                (i, fault) = (before, true);
                break;
            }
        }
        assert_eq!((failed, jr.fault), (fault, ir.fault), "giro {round}: {code:02x?}");
        assert_eq!((j.r, j.ip), (i.r, i.ip), "giro {round}: {code:02x?} da {:x?}", start.r);
        // Dopo un guasto i flag di un conto subito prima possono mancare: nessuno li legge.
        if !fault {
            assert_eq!(j.flags, i.flags, "giro {round}: {code:02x?}");
        }
        assert!(jr.data == ir.data, "giro {round}: memoria, {code:02x?}");
        blocks += 1;
        all += count;
        faults += fault as u32;
    }
    println!("{blocks} blocchi uguali, {all} istruzioni, {faults} con un guasto");
    assert!(all > 100_000 && faults > 100);
}
