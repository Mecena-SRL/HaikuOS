//! Assemblatore x86-64 per il compilatore della lingua (`jit`): solo le istruzioni che servono.
//! Le stesse funzioni scrivono la forma a due operandi (SSE, 4 fili) o quella a tre (AVX2, 8 fili).
//!
//! Registri vettoriali: `T0`..`T2` d'appoggio (`T0` è anche la maschera di `blendvps`), `EXEC` i
//! fili accesi. `rbp` punta al quadro del lancio, `rdi` a quello del vettore, `rbx` alle costanti.

use alloc::vec::Vec;
use core::arch::x86_64::*;
use core::hint::black_box;
use core::sync::atomic::{AtomicU8, Ordering::Relaxed};

/// Registro vettoriale.
pub type X = u8;
pub const T0: X = 0;
pub const T1: X = 1;
pub const T2: X = 2;
/// Primo registro per il programma e primo dopo l'ultimo.
pub const FREE: X = 3;
pub const EXEC: X = 15;

/// Registri interi usati.
pub const RAX: u8 = 0;
pub const RCX: u8 = 1;
pub const RDX: u8 = 2;
pub const RBX: u8 = 3;
pub const RBP: u8 = 5;
pub const RSI: u8 = 6;
pub const RDI: u8 = 7;

/// Che cosa ha il processore.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd)]
pub enum Level {
    /// Ogni x86-64.
    Sse2,
    /// Dal 2008.
    Sse41,
    /// Dal 2013: 8 fili per volta, e `FMad` in un colpo solo (AVX2 e FMA).
    Avx2,
    /// E legge otto parole sparse più in fretta con un'istruzione che una per una.
    Gather,
}
impl Level {
    /// Fili di un vettore.
    pub fn lanes(self) -> usize {
        if self >= Level::Avx2 { 8 } else { 4 }
    }
    /// Quello di questa macchina: ciò che il processore ha e il sistema gli lascia usare. Si guarda una volta sola.
    pub fn here() -> Level {
        static SEEN: AtomicU8 = AtomicU8::new(0);
        let of = |n: u8| [Level::Sse2, Level::Sse41, Level::Avx2, Level::Gather][n as usize];
        if let Some(n) = SEEN.load(Relaxed).checked_sub(1) {
            return of(n);
        }
        let cpu = |leaf| __cpuid_count(leaf, 0);
        let one = cpu(1).ecx;
        // OSXSAVE, FMA e i mezzi float; poi AVX2; e i registri larghi li deve salvare il sistema.
        const NEED: u32 = 1 << 27 | 1 << 12 | 1 << 29;
        let wide = one & NEED == NEED && cpu(0).eax >= 7 && cpu(7).ebx & 1 << 5 != 0;
        // SAFETY: il processore ha XSAVE, poi AVX2.
        let n = if wide && unsafe { xcr0() } & 6 == 6 { 2 + unsafe { gathers() } as u8 } else { (one >> 19 & 1) as u8 };
        SEEN.store(n + 1, Relaxed);
        of(n)
    }
}
#[target_feature(enable = "xsave")]
fn xcr0() -> u64 {
    // SAFETY: XCR0 c'è sempre, con XSAVE.
    unsafe { _xgetbv(0) }
}
/// Il microcodice che chiude una falla (Downfall) ha reso lentissima la lettura sparsa di molti Intel dal 2015 al 2021; su certi AMD vale
/// quanto otto letture. Si fa una gara: otto giri per volta, il migliore di trentadue.
#[target_feature(enable = "avx2")]
fn gathers() -> bool {
    let words: [i32; 64] = core::array::from_fn(|i| i as i32 * 37 + 11 & 63);
    let start = _mm256_setr_epi32(0, 9, 18, 27, 36, 45, 54, 63);
    let time = |read: &dyn Fn(__m256i) -> __m256i| {
        let one = |_| {
            // SAFETY: legge l'orologio.
            let from = unsafe { _rdtsc() };
            black_box((0..8).fold(black_box(start), |at, _| read(at)));
            (unsafe { _rdtsc() }).wrapping_sub(from)
        };
        (0..32).map(one).min()
    };
    // SAFETY: gli indirizzi sono parole di `words`, tutte sotto 64.
    let together = time(&|at| unsafe { _mm256_i32gather_epi32::<4>(words.as_ptr(), at) });
    let each = time(&|at| {
        // SAFETY: stessi 32 byte.
        let at = black_box(unsafe { core::mem::transmute::<__m256i, [u32; 8]>(at) });
        let [a, b, c, d, e, f, g, h] = at.map(|i| words[i as usize & 63]);
        _mm256_setr_epi32(a, b, c, d, e, f, g, h)
    });
    together < each
}

/// Secondo operando: registro, o memoria a `base + spostamento`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rm {
    X(X),
    /// Registro intero di base e spostamento.
    M(u8, i32),
    /// Base + indice.
    I(u8, u8),
    /// Parola del filo `rdx` nel quadro del lancio: `rbp + rdx × 4 + spostamento`.
    L(i32),
}
use Rm::{I, L, M};

/// Codifica: prefisso (0, 66, F3, F2), mappa (0F, 0F38, 0F3A; con `W` per chi vuole quel bit), codice.
#[derive(Clone, Copy)]
pub struct Enc(pub u8, pub u8, pub u8);
const W: u8 = 0x80;

pub const MOVAPS: Enc = Enc(0, 1, 0x28);
pub const MOVAPS_ST: Enc = Enc(0, 1, 0x29);
pub const MOVUPS: Enc = Enc(0, 1, 0x10);
pub const MOVUPS_ST: Enc = Enc(0, 1, 0x11);
pub const MOVD: Enc = Enc(1, 1, 0x6e);
pub const MOVD_ST: Enc = Enc(1, 1, 0x7e);
pub const PSHUFD: Enc = Enc(1, 1, 0x70);
pub const VPBROADCASTD: Enc = Enc(1, 2, 0x58);
pub const PADDD: Enc = Enc(1, 1, 0xfe);
pub const PSUBD: Enc = Enc(1, 1, 0xfa);
pub const PMULLD: Enc = Enc(1, 2, 0x40);
pub const PMADDWD: Enc = Enc(1, 1, 0xf5);
pub const PMULUDQ: Enc = Enc(1, 1, 0xf4);
pub const PAND: Enc = Enc(1, 1, 0xdb);
pub const PANDN: Enc = Enc(1, 1, 0xdf);
pub const POR: Enc = Enc(1, 1, 0xeb);
pub const PXOR: Enc = Enc(1, 1, 0xef);
pub const PCMPEQD: Enc = Enc(1, 1, 0x76);
pub const PCMPGTD: Enc = Enc(1, 1, 0x66);
pub const PSLLD: Enc = Enc(1, 1, 0xf2);
pub const PSRLD: Enc = Enc(1, 1, 0xd2);
pub const PSRAD: Enc = Enc(1, 1, 0xe2);
pub const VPSLLVD: Enc = Enc(1, 2, 0x47);
pub const VPSRLVD: Enc = Enc(1, 2, 0x45);
pub const VPSRAVD: Enc = Enc(1, 2, 0x46);
pub const PMINUD: Enc = Enc(1, 2, 0x3b);
pub const PMAXUD: Enc = Enc(1, 2, 0x3f);
pub const PMINSD: Enc = Enc(1, 2, 0x39);
pub const PMAXSD: Enc = Enc(1, 2, 0x3d);
pub const ADDPS: Enc = Enc(0, 1, 0x58);
pub const MULPS: Enc = Enc(0, 1, 0x59);
pub const SUBPS: Enc = Enc(0, 1, 0x5c);
pub const MINPS: Enc = Enc(0, 1, 0x5d);
pub const DIVPS: Enc = Enc(0, 1, 0x5e);
pub const MAXPS: Enc = Enc(0, 1, 0x5f);
pub const SQRTPS: Enc = Enc(0, 1, 0x51);
pub const CMPPS: Enc = Enc(0, 1, 0xc2);
pub const CVTDQ2PS: Enc = Enc(0, 1, 0x5b);
pub const CVTTPS2DQ: Enc = Enc(2, 1, 0x5b);
pub const ROUNDPS: Enc = Enc(1, 3, 0x08);
pub const ROUNDPD: Enc = Enc(1, 3, 0x09);
pub const UNPCKLPS: Enc = Enc(0, 1, 0x14);
pub const UNPCKHPS: Enc = Enc(0, 1, 0x15);
pub const SHUFPS: Enc = Enc(0, 1, 0xc6);
pub const SUBPD: Enc = Enc(1, 1, 0x5c);
pub const ADDPD: Enc = Enc(1, 1, 0x58);
pub const DIVPD: Enc = Enc(1, 1, 0x5e);
pub const VINSERTI128: Enc = Enc(1, 3, 0x38);
pub const VPERMQ: Enc = Enc(1, 3 | W, 0x00);
pub const VPSHUFB: Enc = Enc(1, 2, 0x00);
pub const VPMOVZXWD: Enc = Enc(1, 2, 0x33);
pub const VCVTPH2PS: Enc = Enc(1, 2, 0x13);
pub const VCVTPS2PH_ST: Enc = Enc(1, 3, 0x1d);
const PINSRD: Enc = Enc(1, 3, 0x22);
const PINSRW: Enc = Enc(1, 1, 0xc4);
/// d = le parole a base + ogni filo dell'indice, dove `a` è acceso; poi `a` è spento.
pub const VPGATHERDD: Enc = Enc(1, 2, 0x90);
/// d = d × b + a, d = a × d + b, d = a × b + d.
pub const VFMADD132PS: Enc = Enc(1, 2, 0x98);
pub const VFMADD213PS: Enc = Enc(1, 2, 0xa8);
pub const VFMADD231PS: Enc = Enc(1, 2, 0xb8);
const BLENDVPS: Enc = Enc(1, 2, 0x14);
const VBLENDVPS: Enc = Enc(1, 3, 0x4a);
pub const MOVMSKPS: Enc = Enc(0, 1, 0x50);
pub const VPMASKMOVD_ST: Enc = Enc(1, 2, 0x8e);

/// Condizioni dei salti.
pub const JB: u8 = 2;
pub const JAE: u8 = 3;
pub const JE: u8 = 4;
pub const JNE: u8 = 5;

/// Punto del codice, anche non ancora scritto.
#[derive(Clone, Copy)]
pub struct Label(usize);

pub struct Asm {
    pub code: Vec<u8>,
    pub level: Level,
    /// Etichette: posto, se già scritto.
    at: Vec<Option<usize>>,
    /// Salti da completare: posto dei 4 byte, etichetta.
    fix: Vec<(usize, usize)>,
}

impl Asm {
    pub fn new(level: Level) -> Self {
        Asm { code: Vec::new(), level, at: Vec::new(), fix: Vec::new() }
    }
    pub fn avx(&self) -> bool {
        self.level >= Level::Avx2
    }
    pub fn bytes(&mut self, b: &[u8]) {
        self.code.extend_from_slice(b);
    }

    pub fn label(&mut self) -> Label {
        self.at.push(None);
        Label(self.at.len() - 1)
    }
    pub fn place(&mut self, l: Label) {
        self.at[l.0] = Some(self.code.len());
    }
    pub fn here(&mut self) -> Label {
        let l = self.label();
        self.place(l);
        l
    }
    fn rel(&mut self, l: Label) {
        self.fix.push((self.code.len(), l.0));
        self.bytes(&[0; 4]);
    }
    pub fn jmp(&mut self, l: Label) {
        self.bytes(&[0xe9]);
        self.rel(l);
    }
    pub fn jcc(&mut self, c: u8, l: Label) {
        self.bytes(&[0x0f, 0x80 | c]);
        self.rel(l);
    }
    pub fn call(&mut self, l: Label) {
        self.bytes(&[0xe8]);
        self.rel(l);
    }
    /// `lea r64, [etichetta]`.
    pub fn lea(&mut self, r: u8, l: Label) {
        self.bytes(&[0x48, 0x8d, 5 | r << 3]);
        self.rel(l);
    }
    /// Completa i salti.
    pub fn finish(mut self) -> Vec<u8> {
        for (at, l) in self.fix {
            let to = self.at[l].unwrap_or(0) as i32 - at as i32 - 4;
            self.code[at..at + 4].copy_from_slice(&to.to_le_bytes());
        }
        self.code
    }

    /// ModRM, SIB e spostamento.
    fn modrm(&mut self, reg: u8, rm: Rm) {
        let reg = (reg & 7) << 3;
        match rm {
            Rm::X(x) => self.bytes(&[0xc0 | reg | x & 7]),
            M(b, d) if (-128..128).contains(&d) => self.bytes(&[0x40 | reg | b, d as u8]),
            M(b, d) => {
                self.bytes(&[0x80 | reg | b]);
                self.bytes(&d.to_le_bytes());
            }
            I(b, i) => self.bytes(&[4 | reg, i << 3 | b]),
            L(d) => {
                self.bytes(&[0x84 | reg, 2 << 6 | RDX << 3 | RBP]);
                self.bytes(&d.to_le_bytes());
            }
        }
    }

    /// Istruzione intera a 32 o 64 bit con ModRM; `r` può essere un'estensione del codice.
    pub fn int(&mut self, wide: bool, op: &[u8], r: u8, rm: Rm) {
        if wide {
            self.bytes(&[0x48]);
        }
        self.bytes(op);
        self.modrm(r, rm);
    }
    pub fn load32(&mut self, r: u8, rm: Rm) {
        self.int(false, &[0x8b], r, rm);
    }
    pub fn store32(&mut self, rm: Rm, r: u8) {
        self.int(false, &[0x89], r, rm);
    }
    pub fn load64(&mut self, r: u8, rm: Rm) {
        self.int(true, &[0x8b], r, rm);
    }
    /// Somma, sottrazione o confronto (`/n`) con una costante.
    pub fn alu_i(&mut self, n: u8, rm: Rm, v: i32) {
        self.int(false, &[0x81], n, rm);
        self.bytes(&v.to_le_bytes());
    }
    pub fn store_i(&mut self, rm: Rm, v: i32) {
        self.int(false, &[0xc7], 0, rm);
        self.bytes(&v.to_le_bytes());
    }

    /// Prefissi, codice e ModRM; `a` è il primo operando nella forma a tre (0 se non c'è).
    fn enc(&mut self, e: Enc, wide: bool, d: X, a: X, b: Rm) {
        let Enc(pp, map, op) = e;
        let hi = if let Rm::X(x) = b { x >> 3 } else { 0 };
        if self.avx() {
            self.bytes(&[0xc4, (!d >> 3 & 1) << 7 | 1 << 6 | (hi ^ 1) << 5 | map & !W, map & W | (!a & 15) << 3 | (wide as u8) << 2 | pp, op]);
        } else {
            if pp > 0 {
                self.bytes(&[[0x66, 0xf3, 0xf2][pp as usize - 1]]);
            }
            let rex = (d >> 3) << 2 | hi;
            if rex > 0 {
                self.bytes(&[0x40 | rex]);
            }
            self.bytes(match map {
                1 => &[0x0f],
                2 => &[0x0f, 0x38],
                _ => &[0x0f, 0x3a],
            });
            self.bytes(&[op]);
        }
        self.modrm(d, b);
    }

    /// Un operando solo: d = f(b).
    pub fn un(&mut self, e: Enc, d: X, b: Rm) {
        self.enc(e, self.avx(), d, 0, b);
    }
    pub fn un_i(&mut self, e: Enc, d: X, b: Rm, i: u8) {
        self.un(e, d, b);
        self.bytes(&[i]);
    }
    /// Tra un registro vettoriale e uno intero, o una sola parola: sempre 128 bit.
    pub fn word(&mut self, e: Enc, d: X, b: Rm) {
        self.enc(e, false, d, 0, b);
    }
    pub fn mov(&mut self, d: X, b: Rm) {
        if b != Rm::X(d) {
            self.un(MOVAPS, d, b);
        }
    }
    pub fn save(&mut self, m: Rm, x: X) {
        self.un(MOVAPS_ST, x, m);
    }

    /// d = a op b. Nella forma a due operandi `d` prende prima `a`; se `d` è anche `b`, passa da `T0`.
    pub fn bin(&mut self, e: Enc, d: X, a: X, b: Rm) {
        if self.avx() {
            return self.enc(e, true, d, a, b);
        }
        let mut b = b;
        if b == Rm::X(d) && a != d {
            self.mov(T0, b);
            b = Rm::X(T0);
        }
        self.mov(d, Rm::X(a));
        self.enc(e, false, d, 0, b);
    }
    pub fn bin_i(&mut self, e: Enc, d: X, a: X, b: Rm, i: u8) {
        self.bin(e, d, a, b);
        self.bytes(&[i]);
    }

    /// Scorrimento di una costante: `n` = 6 a sinistra, 2 a destra, 4 col segno.
    pub fn shift(&mut self, n: u8, d: X, a: X, by: u8) {
        if self.avx() {
            self.enc(Enc(1, 1, 0x72), true, n, d, Rm::X(a));
        } else {
            self.mov(d, Rm::X(a));
            self.enc(Enc(1, 1, 0x72), false, n, 0, Rm::X(d));
        }
        self.bytes(&[by]);
    }

    /// d = maschera accesa ? new : old. `new` e `mask` non sono `T0` senza AVX; `d` ≠ `new`.
    pub fn blend(&mut self, d: X, old: X, new: Rm, mask: X) {
        match self.level {
            Level::Avx2 | Level::Gather => {
                self.enc(VBLENDVPS, true, d, old, new);
                self.bytes(&[mask << 4]);
            }
            Level::Sse41 => {
                self.mov(T0, Rm::X(mask));
                self.mov(d, Rm::X(old));
                self.enc(BLENDVPS, false, d, 0, new);
            }
            // old ^ ((old ^ new) & mask)
            Level::Sse2 => {
                self.mov(T0, Rm::X(old));
                self.enc(PXOR, false, T0, 0, new);
                self.enc(PAND, false, T0, 0, Rm::X(mask));
                self.mov(d, Rm::X(old));
                self.enc(PXOR, false, d, 0, Rm::X(T0));
            }
        }
    }

    /// Tutti i fili prendono la parola bassa di `x`, o quella in memoria.
    pub fn splat(&mut self, d: X, b: Rm) {
        if self.avx() {
            return self.un(VPBROADCASTD, d, b);
        }
        let b = if let Rm::X(_) = b {
            b
        } else {
            self.word(MOVD, d, b);
            Rm::X(d)
        };
        self.un_i(PSHUFD, d, b, 0);
    }

    /// La parola in memoria `b` va al posto `i` dei primi quattro di `d`; la prima azzera il resto. Senza SSE4.1 passa da `eax`.
    pub fn insert(&mut self, d: X, b: Rm, i: u8) {
        if i == 0 {
            return self.word(MOVD, d, b);
        }
        if self.level != Level::Sse2 {
            self.enc(PINSRD, false, d, d, b);
            return self.bytes(&[i]);
        }
        self.load32(RAX, b);
        for k in 0..2 {
            self.enc(PINSRW, false, d, 0, Rm::X(RAX));
            self.bytes(&[2 * i + k, 0xc1, 0xe8, 16]); // shr eax, 16
        }
    }

    /// Salta se nessun filo di `mask` è acceso (`none`) o se almeno uno lo è.
    pub fn jump_mask(&mut self, mask: X, none: bool, to: Label) {
        self.un(MOVMSKPS, RAX, Rm::X(mask));
        self.bytes(&[0x85, 0xc0]); // test eax, eax
        self.jcc(if none { JE } else { JNE }, to);
    }
}
