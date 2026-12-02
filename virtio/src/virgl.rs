//! Flusso di comandi virgl (Gallium serializzato) per i contesti 3D di virtio-gpu.
//!
//! Solo ciò che serve al calcolo: shader di calcolo in testo TGSI, costanti, buffer di shader,
//! lancio della griglia, barriera. Formato da `virgl_protocol.h` di virglrenderer 1.0.

/// Tipo di shader Gallium: calcolo.
pub const SHADER_COMPUTE: u32 = 5;
const CREATE_OBJECT: u32 = 1;
const SET_CONSTANT_BUFFER: u32 = 12;
const BIND_SHADER: u32 = 31;
const SET_SHADER_BUFFERS: u32 = 34;
const MEMORY_BARRIER: u32 = 36;
const LAUNCH_GRID: u32 = 37;
const OBJECT_SHADER: u32 = 4;
/// Tutte le barriere Gallium (`PIPE_BARRIER_ALL`).
const BARRIER_ALL: u32 = (1 << 14) - 1;

const fn cmd0(cmd: u32, obj: u32, len: u32) -> u32 {
    cmd | obj << 8 | len << 16
}

/// Scrittore di comandi in un buffer fisso di parole a 32 bit. `None` se non c'è spazio.
pub struct Stream<'a> {
    buf: &'a mut [u32],
    n: usize,
}

impl<'a> Stream<'a> {
    pub fn new(buf: &'a mut [u32]) -> Stream<'a> {
        Stream { buf, n: 0 }
    }

    /// Byte scritti (per SUBMIT_3D).
    pub fn bytes(&self) -> u32 {
        self.n as u32 * 4
    }

    fn put(&mut self, words: &[u32]) -> Option<&mut Self> {
        let end = self.n.checked_add(words.len())?;
        self.buf.get_mut(self.n..end)?.copy_from_slice(words);
        self.n = end;
        Some(self)
    }

    /// Crea uno shader di calcolo dal testo TGSI (terminato da zero, a parole intere).
    pub fn compute_shader(&mut self, handle: u32, tgsi: &str) -> Option<&mut Self> {
        let len = tgsi.len() + 1;
        let words = len.div_ceil(4);
        // handle, tipo, lunghezza del testo, token stimati (per il parser dell'host), memoria locale.
        self.put(&[cmd0(CREATE_OBJECT, OBJECT_SHADER, 5 + words as u32), handle, SHADER_COMPUTE, len as u32, 4096, 0])?;
        let start = self.n;
        let end = start.checked_add(words)?;
        let dst = self.buf.get_mut(start..end)?;
        dst.fill(0);
        for (i, b) in tgsi.bytes().enumerate() {
            dst[i / 4] |= (b as u32) << (8 * (i % 4));
        }
        self.n = end;
        Some(self)
    }

    pub fn bind_shader(&mut self, handle: u32) -> Option<&mut Self> {
        self.put(&[cmd0(BIND_SHADER, 0, 2), handle, SHADER_COMPUTE])
    }

    /// Costanti `CONST[0]` dello shader di calcolo (al massimo 16 parole).
    pub fn constants(&mut self, v: &[u32]) -> Option<&mut Self> {
        if v.len() > 16 {
            return None;
        }
        let mut w = [0u32; 19];
        w[0] = cmd0(SET_CONSTANT_BUFFER, 0, 2 + v.len() as u32);
        w[1] = SHADER_COMPUTE;
        w[3..3 + v.len()].copy_from_slice(v);
        self.put(&w[..3 + v.len()])
    }

    /// Buffer di shader nello slot `slot`: risorsa, offset, lunghezza in byte.
    pub fn shader_buffer(&mut self, slot: u32, res: u32, offset: u32, len: u32) -> Option<&mut Self> {
        self.put(&[cmd0(SET_SHADER_BUFFERS, 0, 5), SHADER_COMPUTE, slot, offset, len, res])
    }

    pub fn launch(&mut self, block: [u32; 3], grid: [u32; 3]) -> Option<&mut Self> {
        self.put(&[cmd0(LAUNCH_GRID, 0, 8), block[0], block[1], block[2], grid[0], grid[1], grid[2], 0, 0])
    }

    pub fn barrier(&mut self) -> Option<&mut Self> {
        self.put(&[cmd0(MEMORY_BARRIER, 0, 1), BARRIER_ALL])
    }
}

/// Fili per blocco dello shader `SUM_TGSI`.
pub const SUM_BLOCK: u32 = 64;

/// Shader di calcolo: ogni filo fa `K` unità del lavoro di prova di fusion (splitmix64,
/// `haiku_fusion::unit_value`) e scrive la somma a 64 bit nel buffer 0, all'indirizzo filo × 8.
/// TGSI non ha interi a 64 bit in virgl: prodotti e scorrimenti sono fatti a metà da 32 bit
/// (stesso algoritmo di `sum_mirror`, provato sull'host).
/// Costanti: `CONST[0][0]` = (seme basso, seme alto, prima unità, K), `CONST[0][1].x` = fine.
pub const SUM_TGSI: &str = "COMP
PROPERTY CS_FIXED_BLOCK_WIDTH 64
PROPERTY CS_FIXED_BLOCK_HEIGHT 1
PROPERTY CS_FIXED_BLOCK_DEPTH 1
DCL SV[0], THREAD_ID
DCL SV[1], BLOCK_ID
DCL BUFFER[0]
DCL CONST[0][0..1]
DCL TEMP[0..4]
IMM[0] UINT32 {64, 8, 1, 0}
IMM[1] UINT32 {2135587861, 2654435769, 484763065, 3210233709}
IMM[2] UINT32 {321982955, 2496678331, 0, 0}
IMM[3] UINT32 {30, 2, 27, 5}
IMM[4] UINT32 {31, 1, 0, 0}
UMAD TEMP[0].x, SV[1].xxxx, IMM[0].xxxx, SV[0].xxxx
UMAD TEMP[0].y, TEMP[0].xxxx, CONST[0][0].wwww, CONST[0][0].zzzz
MOV TEMP[0].z, IMM[0].wwww
MOV TEMP[3].xy, IMM[0].wwww
BGNLOOP
USGE TEMP[0].w, TEMP[0].zzzz, CONST[0][0].wwww
UIF TEMP[0].wwww
BRK
ENDIF
USGE TEMP[0].w, TEMP[0].yyyy, CONST[0][1].xxxx
UIF TEMP[0].wwww
BRK
ENDIF
UMUL TEMP[1].x, TEMP[0].yyyy, IMM[1].xxxx
UMUL_HI TEMP[1].y, TEMP[0].yyyy, IMM[1].xxxx
UMUL TEMP[2].x, TEMP[0].yyyy, IMM[1].yyyy
UADD TEMP[1].y, TEMP[1].yyyy, TEMP[2].xxxx
XOR TEMP[1].xy, TEMP[1].xyxy, CONST[0][0].xyxy
USHR TEMP[2].x, TEMP[1].xxxx, IMM[3].xxxx
SHL TEMP[2].z, TEMP[1].yyyy, IMM[3].yyyy
OR TEMP[2].x, TEMP[2].xxxx, TEMP[2].zzzz
USHR TEMP[2].y, TEMP[1].yyyy, IMM[3].xxxx
XOR TEMP[1].xy, TEMP[1].xyxy, TEMP[2].xyxy
UMUL TEMP[2].x, TEMP[1].xxxx, IMM[1].zzzz
UMUL_HI TEMP[2].y, TEMP[1].xxxx, IMM[1].zzzz
UMUL TEMP[2].z, TEMP[1].xxxx, IMM[1].wwww
UMUL TEMP[2].w, TEMP[1].yyyy, IMM[1].zzzz
UADD TEMP[2].y, TEMP[2].yyyy, TEMP[2].zzzz
UADD TEMP[1].y, TEMP[2].yyyy, TEMP[2].wwww
MOV TEMP[1].x, TEMP[2].xxxx
USHR TEMP[2].x, TEMP[1].xxxx, IMM[3].zzzz
SHL TEMP[2].z, TEMP[1].yyyy, IMM[3].wwww
OR TEMP[2].x, TEMP[2].xxxx, TEMP[2].zzzz
USHR TEMP[2].y, TEMP[1].yyyy, IMM[3].zzzz
XOR TEMP[1].xy, TEMP[1].xyxy, TEMP[2].xyxy
UMUL TEMP[2].x, TEMP[1].xxxx, IMM[2].xxxx
UMUL_HI TEMP[2].y, TEMP[1].xxxx, IMM[2].xxxx
UMUL TEMP[2].z, TEMP[1].xxxx, IMM[2].yyyy
UMUL TEMP[2].w, TEMP[1].yyyy, IMM[2].xxxx
UADD TEMP[2].y, TEMP[2].yyyy, TEMP[2].zzzz
UADD TEMP[1].y, TEMP[2].yyyy, TEMP[2].wwww
MOV TEMP[1].x, TEMP[2].xxxx
USHR TEMP[2].x, TEMP[1].xxxx, IMM[4].xxxx
SHL TEMP[2].z, TEMP[1].yyyy, IMM[4].yyyy
OR TEMP[2].x, TEMP[2].xxxx, TEMP[2].zzzz
USHR TEMP[2].y, TEMP[1].yyyy, IMM[4].xxxx
XOR TEMP[1].xy, TEMP[1].xyxy, TEMP[2].xyxy
UADD TEMP[4].x, TEMP[3].xxxx, TEMP[1].xxxx
USLT TEMP[4].y, TEMP[4].xxxx, TEMP[3].xxxx
AND TEMP[4].y, TEMP[4].yyyy, IMM[0].zzzz
UADD TEMP[3].y, TEMP[3].yyyy, TEMP[1].yyyy
UADD TEMP[3].y, TEMP[3].yyyy, TEMP[4].yyyy
MOV TEMP[3].x, TEMP[4].xxxx
UADD TEMP[0].y, TEMP[0].yyyy, IMM[0].zzzz
UADD TEMP[0].z, TEMP[0].zzzz, IMM[0].zzzz
ENDLOOP
UMUL TEMP[0].x, TEMP[0].xxxx, IMM[0].yyyy
STORE BUFFER[0].xy, TEMP[0].xxxx, TEMP[3].xyxy
END
";

/// Lo stesso algoritmo dello shader, a metà da 32 bit: unità `u` (a 32 bit) col seme `seed`.
pub fn unit_mirror(seed: u64, u: u32) -> u64 {
    let (sl, sh) = (seed as u32, (seed >> 32) as u32);
    let mul = |l: u32, h: u32, cl: u32, ch: u32| {
        let lo = l.wrapping_mul(cl);
        let hi = ((l as u64 * cl as u64) >> 32) as u32;
        (lo, hi.wrapping_add(l.wrapping_mul(ch)).wrapping_add(h.wrapping_mul(cl)))
    };
    let shx = |(l, h): (u32, u32), s: u32| (l ^ (l >> s | h << (32 - s)), h ^ (h >> s));
    let (l, h) = mul(u, 0, 2135587861, 2654435769);
    let z = shx((l ^ sl, h ^ sh), 30);
    let z = shx(mul(z.0, z.1, 484763065, 3210233709), 27);
    let z = shx(mul(z.0, z.1, 321982955, 2496678331), 31);
    z.0 as u64 | (z.1 as u64) << 32
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Copia di `haiku_fusion::unit_value` (il crate non dipende da fusion).
    fn unit_value(seed: u64, u: u64) -> u64 {
        let mut z = seed ^ u.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    #[test]
    fn algoritmo_a_32_bit_uguale_a_64() {
        for seed in [0u64, 7, 42, u64::MAX, 0x1234_5678_9abc_def0] {
            for u in [0u32, 1, 2, 1000, 65535, 1 << 20, u32::MAX] {
                assert_eq!(unit_mirror(seed, u), unit_value(seed, u as u64), "seme {seed} unità {u}");
            }
        }
    }

    #[test]
    fn costanti_dello_shader() {
        // Le costanti decimali del testo TGSI sono le metà di quelle di splitmix64.
        for (lo, hi, v) in [(2135587861u32, 2654435769u32, 0x9e37_79b9_7f4a_7c15u64), (484763065, 3210233709, 0xbf58_476d_1ce4_e5b9), (321982955, 2496678331, 0x94d0_49bb_1331_11eb)] {
            assert_eq!(lo as u64 | (hi as u64) << 32, v);
            assert!(SUM_TGSI.contains(&alloc_fmt(lo)) && SUM_TGSI.contains(&alloc_fmt(hi)));
        }
    }

    fn alloc_fmt(v: u32) -> String {
        v.to_string()
    }

    #[test]
    fn flusso_di_comandi() {
        let mut buf = [0u32; 64];
        let mut s = Stream::new(&mut buf);
        s.compute_shader(1, "COMP\nEND\n").unwrap().bind_shader(1).unwrap();
        // "COMP\nEND\n" + zero = 10 byte = 3 parole.
        assert_eq!(s.bytes(), (6 + 3 + 3) * 4);
        s.constants(&[1, 2, 3]).unwrap().shader_buffer(0, 9, 0, 64).unwrap();
        s.launch([64, 1, 1], [4, 1, 1]).unwrap().barrier().unwrap();
        let n = s.bytes() as usize / 4;
        assert_eq!(buf[0], 1 | 4 << 8 | 8 << 16);
        assert_eq!(&buf[1..6], &[1, 5, 10, 4096, 0]);
        assert_eq!(buf[6], u32::from_le_bytes(*b"COMP"));
        assert_eq!(buf[9..12], [31 | 2 << 16, 1, 5]);
        assert_eq!(buf[12..18], [12 | 5 << 16, 5, 0, 1, 2, 3]);
        assert_eq!(buf[18..24], [34 | 5 << 16, 5, 0, 0, 64, 9]);
        assert_eq!(buf[24..33], [37 | 8 << 16, 64, 1, 1, 4, 1, 1, 0, 0]);
        assert_eq!(buf[33..n], [36 | 1 << 16, (1 << 14) - 1]);
    }

    #[test]
    fn flusso_pieno() {
        let mut buf = [0u32; 8];
        let mut s = Stream::new(&mut buf);
        assert!(s.compute_shader(1, SUM_TGSI).is_none());
        assert!(s.launch([1, 1, 1], [1, 1, 1]).is_none());
        assert!(s.barrier().is_some());
        assert!(s.constants(&[0; 17]).is_none());
    }
}
