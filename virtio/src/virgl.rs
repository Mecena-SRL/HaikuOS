//! Flusso di comandi virgl (Gallium serializzato) per i contesti 3D di virtio-gpu.
//!
//! Solo ciò che serve al calcolo: shader di calcolo in testo TGSI, costanti, buffer di shader,
//! lancio della griglia, barriera. Formato da `virgl_protocol.h` di virglrenderer 1.0.

/// Tipo di shader Gallium: calcolo.
pub const SHADER_COMPUTE: u32 = 5;
const CREATE_OBJECT: u32 = 1;
const DESTROY_OBJECT: u32 = 3;
const SET_CONSTANT_BUFFER: u32 = 12;
const RESOURCE_COPY_REGION: u32 = 17;
const BIND_SHADER: u32 = 31;
const SET_SHADER_BUFFERS: u32 = 34;
const MEMORY_BARRIER: u32 = 36;
const LAUNCH_GRID: u32 = 37;
const OBJECT_SHADER: u32 = 4;
/// Tutte le barriere Gallium (`PIPE_BARRIER_ALL`).
const BARRIER_ALL: u32 = (1 << 14) - 1;

/// Parole di costanti mandate a ogni lancio (`haiku_gpu::tgsi::CONSTS`): virglrenderer ne legge
/// sempre quante ne dichiara lo shader.
const CONSTS: usize = 36;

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

    /// Crea uno shader di calcolo dal testo TGSI (terminato da zero, a parole intere); `group` è la
    /// memoria del blocco di fili in byte.
    pub fn compute_shader(&mut self, handle: u32, tgsi: &str, group: u32) -> Option<&mut Self> {
        let len = tgsi.len() + 1;
        let words = len.div_ceil(4);
        // handle, tipo, lunghezza del testo, token stimati (mai più dei byte del testo), memoria locale.
        let tokens = (len as u32).max(4096);
        self.put(&[cmd0(CREATE_OBJECT, OBJECT_SHADER, 5 + words as u32), handle, SHADER_COMPUTE, len as u32, tokens, group])?;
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

    pub fn destroy_shader(&mut self, handle: u32) -> Option<&mut Self> {
        self.put(&[cmd0(DESTROY_OBJECT, OBJECT_SHADER, 1), handle])
    }

    /// Copia tra due buffer: risorsa e posto di arrivo, risorsa e posto di partenza, byte.
    pub fn copy(&mut self, dst: (u32, u32), src: (u32, u32), bytes: u32) -> Option<&mut Self> {
        self.put(&[cmd0(RESOURCE_COPY_REGION, 0, 13), dst.0, 0, dst.1, 0, 0, src.0, 0, src.1, 0, 0, bytes, 1, 1])
    }

    pub fn bind_shader(&mut self, handle: u32) -> Option<&mut Self> {
        self.put(&[cmd0(BIND_SHADER, 0, 2), handle, SHADER_COMPUTE])
    }

    /// Costanti `CONST[0]` dello shader di calcolo; quelle che mancano valgono zero.
    pub fn constants(&mut self, v: &[u32]) -> Option<&mut Self> {
        let mut w = [0u32; 3 + CONSTS];
        w[0] = cmd0(SET_CONSTANT_BUFFER, 0, 2 + CONSTS as u32);
        w[1] = SHADER_COMPUTE;
        w[3..].get_mut(..v.len())?.copy_from_slice(v);
        self.put(&w)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flusso_di_comandi() {
        let mut buf = [0u32; 96];
        let mut s = Stream::new(&mut buf);
        s.compute_shader(1, "COMP\nEND\n", 0).unwrap().bind_shader(1).unwrap();
        // "COMP\nEND\n" + zero = 10 byte = 3 parole.
        assert_eq!(s.bytes(), (6 + 3 + 3) * 4);
        s.constants(&[1, 2, 3]).unwrap().shader_buffer(0, 9, 0, 64).unwrap();
        s.launch([64, 1, 1], [4, 1, 1]).unwrap().barrier().unwrap();
        let n = s.bytes() as usize / 4;
        assert_eq!(buf[0], 1 | 4 << 8 | 8 << 16);
        assert_eq!(&buf[1..6], &[1, 5, 10, 4096, 0]);
        assert_eq!(buf[6], u32::from_le_bytes(*b"COMP"));
        assert_eq!(buf[9..12], [31 | 2 << 16, 1, 5]);
        assert_eq!(buf[12..19], [12 | 38 << 16, 5, 0, 1, 2, 3, 0]);
        let buf = &buf[15 + CONSTS..n];
        assert_eq!(buf[..6], [34 | 5 << 16, 5, 0, 0, 64, 9]);
        assert_eq!(buf[6..15], [37 | 8 << 16, 64, 1, 1, 4, 1, 1, 0, 0]);
        assert_eq!(buf[15..], [36 | 1 << 16, (1 << 14) - 1]);
        let mut buf = [0u32; 16];
        Stream::new(&mut buf).copy((7, 64), (8, 4), 32).unwrap().destroy_shader(5).unwrap();
        assert_eq!(buf, [17 | 13 << 16, 7, 0, 64, 0, 0, 8, 0, 4, 0, 0, 32, 1, 1, 3 | 4 << 8 | 1 << 16, 5]);
    }

    #[test]
    fn flusso_pieno() {
        let mut buf = [0u32; 8];
        let mut s = Stream::new(&mut buf);
        assert!(s.compute_shader(1, "COMP\nPROPERTY CS_FIXED_BLOCK_WIDTH 64\nEND\n", 0).is_none());
        assert!(s.launch([1, 1, 1], [1, 1, 1]).is_none());
        assert!(s.barrier().is_some());
        assert!(s.constants(&[0]).is_none());
        assert!(Stream::new(&mut [0; 64]).constants(&[0; CONSTS + 1]).is_none());
    }
}
