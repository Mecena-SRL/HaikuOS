//! Comandi virtio-gpu (virtio 1.x §5.7): codifica in byte little-endian, lettura risposte.
//!
//! Schermi 2D e contesti 3D virgl (docs/virtio-gpu.md); niente venus.

use crate::Error;

pub const GET_DISPLAY_INFO: u32 = 0x0100;
pub const RESOURCE_CREATE_2D: u32 = 0x0101;
pub const RESOURCE_UNREF: u32 = 0x0102;
pub const SET_SCANOUT: u32 = 0x0103;
pub const RESOURCE_FLUSH: u32 = 0x0104;
pub const TRANSFER_TO_HOST_2D: u32 = 0x0105;
pub const RESOURCE_ATTACH_BACKING: u32 = 0x0106;
pub const RESOURCE_DETACH_BACKING: u32 = 0x0107;
pub const CTX_CREATE: u32 = 0x0200;
pub const CTX_ATTACH_RESOURCE: u32 = 0x0202;
pub const RESOURCE_CREATE_3D: u32 = 0x0204;
pub const TRANSFER_TO_HOST_3D: u32 = 0x0205;
pub const TRANSFER_FROM_HOST_3D: u32 = 0x0206;
pub const SUBMIT_3D: u32 = 0x0207;
/// Feature: contesti 3D virgl.
pub const F_VIRGL: u64 = 1;
pub const OK_NODATA: u32 = 0x1100;
pub const OK_DISPLAY_INFO: u32 = 0x1101;
/// Il comando porta una fence: il dispositivo risponde solo a lavoro finito.
pub const FLAG_FENCE: u32 = 1;
/// Pixel a 32 bit come il buffer di lavoro del kernel (0x00RRGGBB in memoria: B, G, R, X).
pub const FORMAT_B8G8R8X8: u32 = 2;
/// Intestazione di comandi e risposte.
pub const HDR: usize = 24;
/// Risposta di GET_DISPLAY_INFO: intestazione e 16 schermi da 24 byte.
pub const DISPLAY_INFO_LEN: usize = HDR + 16 * 24;
/// Comando più lungo (TRANSFER_TO_HOST_2D).
pub const CMD_MAX: usize = 96;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl Rect {
    /// Ritaglio dentro una risorsa `rw`×`rh`; `None` se resta vuoto.
    pub fn clip(x: i32, y: i32, w: i32, h: i32, rw: u32, rh: u32) -> Option<Rect> {
        let c = |v: i32, max: u32| v.clamp(0, max as i32) as u32;
        let (x0, y0, x1, y1) = (c(x, rw), c(y, rh), c(x.saturating_add(w), rw), c(y.saturating_add(h), rh));
        (x0 < x1 && y0 < y1).then_some(Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 })
    }

    /// Offset del primo pixel nella memoria di appoggio (righe da `pitch` byte, 4 byte a pixel).
    pub fn offset(&self, pitch: u32) -> u64 {
        self.y as u64 * pitch as u64 + self.x as u64 * 4
    }
}

/// Un comando.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    DisplayInfo,
    Create2d { id: u32, w: u32, h: u32 },
    /// Memoria di appoggio contigua: un solo pezzo.
    Attach { id: u32, addr: u64, len: u32 },
    Detach { id: u32 },
    Scanout { scanout: u32, id: u32, r: Rect },
    Transfer { id: u32, r: Rect, offset: u64 },
    Flush { id: u32, r: Rect },
    Unref { id: u32 },
    /// Contesto 3D virgl (`ctx` da 1).
    CtxCreate { ctx: u32 },
    CtxAttach { ctx: u32, id: u32 },
    /// Buffer 3D di `bytes` byte, usabile come buffer di shader (SSBO).
    Buffer3d { id: u32, bytes: u32 },
    /// Porta sull'host `bytes` byte di un buffer 3D, da `off` della memoria di appoggio.
    ToHost3d { ctx: u32, id: u32, off: u32, bytes: u32 },
    /// Il contrario: dall'host alla memoria di appoggio.
    FromHost3d { ctx: u32, id: u32, off: u32, bytes: u32 },
    /// Esegue `bytes` byte di comandi virgl (in un pezzo a parte della catena).
    Submit { ctx: u32, bytes: u32 },
}

struct W<'a> {
    b: &'a mut [u8],
    n: usize,
}

impl W<'_> {
    fn u32(&mut self, v: u32) {
        self.b[self.n..self.n + 4].copy_from_slice(&v.to_le_bytes());
        self.n += 4;
    }
    fn u64(&mut self, v: u64) {
        self.b[self.n..self.n + 8].copy_from_slice(&v.to_le_bytes());
        self.n += 8;
    }
    fn rect(&mut self, r: Rect) {
        for v in [r.x, r.y, r.w, r.h] {
            self.u32(v);
        }
    }
}

/// Byte di `attach` con `n` pezzi.
pub const fn attach_len(n: usize) -> usize {
    HDR + 8 + 16 * n
}

/// Come `Cmd::Attach`, con la memoria a pezzi (indirizzo e byte). `out` ha `attach_len` byte, a zero.
pub fn attach(id: u32, runs: &[(u64, u32)], out: &mut [u8]) -> usize {
    let mut w = W { b: out, n: 0 };
    w.u32(RESOURCE_ATTACH_BACKING);
    w.n = HDR;
    w.u32(id);
    w.u32(runs.len() as u32);
    for &(addr, len) in runs {
        w.u64(addr);
        w.u32(len);
        w.u32(0);
    }
    w.n
}

impl Cmd {
    fn code(&self) -> u32 {
        match self {
            Cmd::DisplayInfo => GET_DISPLAY_INFO,
            Cmd::Create2d { .. } => RESOURCE_CREATE_2D,
            Cmd::Attach { .. } => RESOURCE_ATTACH_BACKING,
            Cmd::Detach { .. } => RESOURCE_DETACH_BACKING,
            Cmd::Scanout { .. } => SET_SCANOUT,
            Cmd::Transfer { .. } => TRANSFER_TO_HOST_2D,
            Cmd::Flush { .. } => RESOURCE_FLUSH,
            Cmd::Unref { .. } => RESOURCE_UNREF,
            Cmd::CtxCreate { .. } => CTX_CREATE,
            Cmd::CtxAttach { .. } => CTX_ATTACH_RESOURCE,
            Cmd::Buffer3d { .. } => RESOURCE_CREATE_3D,
            Cmd::ToHost3d { .. } => TRANSFER_TO_HOST_3D,
            Cmd::FromHost3d { .. } => TRANSFER_FROM_HOST_3D,
            Cmd::Submit { .. } => SUBMIT_3D,
        }
    }

    /// Contesto 3D del comando (0 = nessuno).
    fn ctx(&self) -> u32 {
        match *self {
            Cmd::CtxCreate { ctx } | Cmd::CtxAttach { ctx, .. } | Cmd::ToHost3d { ctx, .. } | Cmd::FromHost3d { ctx, .. } | Cmd::Submit { ctx, .. } => ctx,
            _ => 0,
        }
    }

    /// Scrive il comando in `out` (almeno `CMD_MAX` byte). `fence` = 0: senza fence.
    /// Ritorna i byte scritti.
    pub fn encode(&self, fence: u64, out: &mut [u8]) -> usize {
        let mut w = W { b: out, n: 0 };
        w.u32(self.code());
        w.u32(if fence != 0 { FLAG_FENCE } else { 0 });
        w.u64(fence);
        w.u32(self.ctx());
        w.u32(0); // ring_idx, riempimento
        match *self {
            Cmd::DisplayInfo => {}
            Cmd::Create2d { id, w: rw, h } => {
                for v in [id, FORMAT_B8G8R8X8, rw, h] {
                    w.u32(v);
                }
            }
            Cmd::Attach { id, addr, len } => {
                w.u32(id);
                w.u32(1);
                w.u64(addr);
                w.u32(len);
                w.u32(0);
            }
            Cmd::Scanout { scanout, id, r } => {
                w.rect(r);
                w.u32(scanout);
                w.u32(id);
            }
            Cmd::Transfer { id, r, offset } => {
                w.rect(r);
                w.u64(offset);
                w.u32(id);
                w.u32(0);
            }
            Cmd::Flush { id, r } => {
                w.rect(r);
                w.u32(id);
                w.u32(0);
            }
            Cmd::Unref { id } | Cmd::Detach { id } | Cmd::CtxAttach { id, .. } => {
                w.u32(id);
                w.u32(0);
            }
            Cmd::CtxCreate { .. } => {
                // nlen, context_init (0 = virgl), nome vuoto da 64 byte.
                for _ in 0..18 {
                    w.u32(0);
                }
            }
            Cmd::Buffer3d { id, bytes } => {
                // target PIPE_BUFFER, formato R8_UNORM, bind SHADER_BUFFER, larghezza in byte.
                for v in [id, 0, 64, 1 << 14, bytes, 1, 1, 1, 0, 0, 0, 0] {
                    w.u32(v);
                }
            }
            Cmd::ToHost3d { id, off, bytes, .. } | Cmd::FromHost3d { id, off, bytes, .. } => {
                for v in [off, 0, 0, bytes, 1, 1] {
                    w.u32(v); // box x, y, z, w, h, d
                }
                w.u64(off as u64);
                for v in [id, 0, 0, 0] {
                    w.u32(v); // risorsa, livello, stride, layer_stride
                }
            }
            Cmd::Submit { bytes, .. } => {
                w.u32(bytes);
                w.u32(0);
            }
        }
        w.n
    }

    /// Byte che il dispositivo scrive in risposta.
    pub fn reply_len(&self) -> usize {
        if *self == Cmd::DisplayInfo { DISPLAY_INFO_LEN } else { HDR }
    }

    /// Risposta attesa.
    fn ok(&self) -> u32 {
        if *self == Cmd::DisplayInfo { OK_DISPLAY_INFO } else { OK_NODATA }
    }

    /// Controlla la risposta: tipo giusto e, se il comando aveva una fence, la stessa fence.
    pub fn check(&self, fence: u64, reply: &[u8]) -> Result<(), Error> {
        if reply.len() < HDR {
            return Err(Error::Reply(0));
        }
        let ty = u32::from_le_bytes([reply[0], reply[1], reply[2], reply[3]]);
        if ty != self.ok() {
            return Err(Error::Reply(ty));
        }
        let got = u64::from_le_bytes(reply[8..16].try_into().unwrap_or([0; 8]));
        if fence != 0 && got != fence {
            return Err(Error::Reply(ty));
        }
        Ok(())
    }
}

/// Schermi attivi nella risposta di GET_DISPLAY_INFO: (indice, rettangolo).
pub fn displays(reply: &[u8]) -> impl Iterator<Item = (u32, Rect)> + '_ {
    let rd = |b: &[u8], o: usize| u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
    let modes = reply.get(HDR..DISPLAY_INFO_LEN).unwrap_or(&[]).chunks_exact(24).enumerate();
    modes.filter(move |(_, b)| rd(b, 16) != 0 && rd(b, 8) != 0 && rd(b, 12) != 0).map(
        move |(i, b)| (i as u32, Rect { x: rd(b, 0), y: rd(b, 4), w: rd(b, 8), h: rd(b, 12) }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn enc(c: Cmd, fence: u64) -> Vec<u8> {
        let mut b = [0u8; CMD_MAX];
        let n = c.encode(fence, &mut b);
        b[..n].to_vec()
    }

    fn u32_at(b: &[u8], o: usize) -> u32 {
        u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
    }

    #[test]
    fn memoria_a_pezzi() {
        let (mut a, mut b) = ([0u8; 64], [0u8; 64]);
        let n = Cmd::Attach { id: 3, addr: 0x1_2345_6000, len: 4096 }.encode(0, &mut a);
        assert_eq!((attach(3, &[(0x1_2345_6000, 4096)], &mut b), attach_len(1), a), (n, n, b));
        assert_eq!(attach(3, &[(0, 4), (8, 4)], &mut b), attach_len(2));
    }

    #[test]
    fn lunghezze_della_specifica() {
        let r = Rect { x: 1, y: 2, w: 3, h: 4 };
        assert_eq!(enc(Cmd::DisplayInfo, 0).len(), 24);
        assert_eq!(enc(Cmd::Create2d { id: 1, w: 8, h: 8 }, 0).len(), 40);
        assert_eq!(enc(Cmd::Attach { id: 1, addr: 0, len: 0 }, 0).len(), 48);
        assert_eq!(enc(Cmd::Scanout { scanout: 0, id: 1, r }, 0).len(), 48);
        assert_eq!(enc(Cmd::Transfer { id: 1, r, offset: 0 }, 0).len(), 56);
        assert_eq!(enc(Cmd::Flush { id: 1, r }, 0).len(), 48);
        assert_eq!(enc(Cmd::Unref { id: 1 }, 0).len(), 32);
        assert_eq!(enc(Cmd::CtxCreate { ctx: 1 }, 0).len(), 96);
        assert_eq!(enc(Cmd::CtxAttach { ctx: 1, id: 2 }, 0).len(), 32);
        assert_eq!(enc(Cmd::Buffer3d { id: 1, bytes: 8 }, 0).len(), 72);
        assert_eq!(enc(Cmd::Detach { id: 1 }, 0).len(), 32);
        assert_eq!(enc(Cmd::FromHost3d { ctx: 1, id: 1, off: 0, bytes: 8 }, 0).len(), 72);
        assert_eq!(enc(Cmd::Submit { ctx: 1, bytes: 8 }, 0).len(), 32);
        let b = enc(Cmd::Submit { ctx: 3, bytes: 40 }, 0);
        assert_eq!([u32_at(&b, 0), u32_at(&b, 16), u32_at(&b, 24)], [SUBMIT_3D, 3, 40]);
    }

    #[test]
    fn campi_al_posto_giusto() {
        let b = enc(Cmd::Transfer { id: 7, r: Rect { x: 10, y: 20, w: 30, h: 40 }, offset: 0x1_0000_0004 }, 9);
        assert_eq!(u32_at(&b, 0), TRANSFER_TO_HOST_2D);
        assert_eq!(u32_at(&b, 4), FLAG_FENCE);
        assert_eq!(u64::from_le_bytes(b[8..16].try_into().unwrap()), 9);
        assert_eq!([u32_at(&b, 24), u32_at(&b, 28), u32_at(&b, 32), u32_at(&b, 36)], [10, 20, 30, 40]);
        assert_eq!(u64::from_le_bytes(b[40..48].try_into().unwrap()), 0x1_0000_0004);
        assert_eq!(u32_at(&b, 48), 7);
        let b = enc(Cmd::Create2d { id: 3, w: 640, h: 480 }, 0);
        assert_eq!([u32_at(&b, 4), u32_at(&b, 24), u32_at(&b, 28), u32_at(&b, 32), u32_at(&b, 36)], [0, 3, 2, 640, 480]);
        let b = enc(Cmd::Attach { id: 3, addr: 0x400_0000, len: 1228800 }, 0);
        assert_eq!([u32_at(&b, 24), u32_at(&b, 28), u32_at(&b, 32), u32_at(&b, 40)], [3, 1, 0x400_0000, 1228800]);
    }

    #[test]
    fn upload_3d_mantiene_contesto_fence_box_e_risorsa() {
        let c = Cmd::ToHost3d { ctx: 5, id: 9, off: 0x40, bytes: 0x200 };
        let b = enc(c, 17);
        assert_eq!(b.len(), 72);
        assert_eq!([u32_at(&b, 0), u32_at(&b, 4), u32_at(&b, 8), u32_at(&b, 16)],
                   [TRANSFER_TO_HOST_3D, FLAG_FENCE, 17, 5]);
        assert_eq!((24..72).step_by(4).map(|i| u32_at(&b, i)).collect::<Vec<_>>(),
                   [0x40, 0, 0, 0x200, 1, 1, 0x40, 0, 9, 0, 0, 0]);
        let back = enc(Cmd::FromHost3d { ctx: 5, id: 9, off: 0x40, bytes: 0x200 }, 17);
        assert_eq!(u32_at(&back, 0), TRANSFER_FROM_HOST_3D);
        assert_eq!(&b[4..], &back[4..]);
    }

    #[test]
    fn risposte() {
        let mut r = [0u8; DISPLAY_INFO_LEN];
        r[0..4].copy_from_slice(&OK_NODATA.to_le_bytes());
        r[8..16].copy_from_slice(&5u64.to_le_bytes());
        let c = Cmd::Flush { id: 1, r: Rect::default() };
        assert_eq!(c.check(5, &r), Ok(()));
        assert_eq!(c.check(6, &r), Err(Error::Reply(OK_NODATA)));
        assert_eq!(c.check(0, &r[..10]), Err(Error::Reply(0)));
        assert_eq!(Cmd::DisplayInfo.check(0, &r), Err(Error::Reply(OK_NODATA)));
        r[0..4].copy_from_slice(&0x1200u32.to_le_bytes()); // ERR_UNSPEC
        assert_eq!(c.check(0, &r), Err(Error::Reply(0x1200)));
    }

    #[test]
    fn schermi_attivi() {
        let mut r = [0u8; DISPLAY_INFO_LEN];
        assert_eq!(displays(&r).count(), 0);
        let o = HDR + 2 * 24;
        for (k, v) in [0u32, 0, 1280, 800, 1].iter().enumerate() {
            r[o + 4 * k..o + 4 * k + 4].copy_from_slice(&v.to_le_bytes());
        }
        assert!(displays(&r).eq([(2, Rect { x: 0, y: 0, w: 1280, h: 800 })]));
        assert_eq!(displays(&r[..100]).count(), 0);
    }

    #[test]
    fn ritaglio_e_offset() {
        assert_eq!(Rect::clip(-5, -5, 10, 10, 100, 100), Some(Rect { x: 0, y: 0, w: 5, h: 5 }));
        assert_eq!(Rect::clip(95, 98, 10, 10, 100, 100), Some(Rect { x: 95, y: 98, w: 5, h: 2 }));
        assert_eq!(Rect::clip(100, 0, 10, 10, 100, 100), None);
        assert_eq!(Rect::clip(0, 0, 0, 10, 100, 100), None);
        assert_eq!(Rect::clip(i32::MAX, 0, i32::MAX, 1, 100, 100), None);
        assert_eq!(Rect { x: 3, y: 2, w: 1, h: 1 }.offset(400), 812);
    }
}
