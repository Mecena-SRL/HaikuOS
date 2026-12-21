//! Messaggi fissi tra monolite (endpoint 0), driver hardware e layer di app, sopra `bus.rs`.
//! Primo byte = tag, poi campi little-endian. Tutto entra in `MSG_BYTES` (64).
//! Il guasto (0xFF) segue il formato del supervisore dei driver: [0xFF, ep, motivo, riavvii].
//! Regole in docs/monolith-resources.md.

use crate::bus::MSG_BYTES;
use crate::ledger::Res;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Msg {
    /// App o driver → monolite: quota totale desiderata.
    Request { req: u32, app: u8, want: Res },
    /// Monolite → richiedente: quota ora concessa (anche parziale).
    Grant { req: u32, app: u8, got: Res },
    /// Monolite → app/driver: la quota scende a `to`. Il destinatario libera la differenza.
    Revoke { app: u8, to: Res },
    /// Driver/scheduler → monolite: uso misurato.
    Usage { app: u8, used: Res },
    /// App → monolite: chiude e libera tutto.
    Release { app: u8 },
    /// Monolite → richiedente: richiesta rifiutata (`reason` = codice `QuotaError`).
    Deny { req: u32, app: u8, reason: u8 },
    /// Supervisore → monolite: driver `ep` guasto.
    Fault { ep: u8, reason: u8, restarts: u8 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodeError {
    Short,
    UnknownTag(u8),
}

const RES_BYTES: usize = 11;

fn put_res(b: &mut [u8], r: Res) {
    b[0..2].copy_from_slice(&r.cpu_threads.to_le_bytes());
    b[2] = r.gpu_pct;
    b[3..7].copy_from_slice(&r.ram_kb.to_le_bytes());
    b[7..11].copy_from_slice(&r.vram_kb.to_le_bytes());
}

fn get_res(b: &[u8]) -> Res {
    let u32at = |i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    Res { cpu_threads: u16::from_le_bytes([b[0], b[1]]), gpu_pct: b[2], ram_kb: u32at(3), vram_kb: u32at(7) }
}

impl Msg {
    pub fn tag(&self) -> u8 {
        match self {
            Msg::Request { .. } => 0x01,
            Msg::Grant { .. } => 0x02,
            Msg::Revoke { .. } => 0x03,
            Msg::Usage { .. } => 0x04,
            Msg::Release { .. } => 0x05,
            Msg::Deny { .. } => 0x06,
            Msg::Fault { .. } => 0xFF,
        }
    }

    /// Scrive il messaggio in `out` e restituisce i byte usati (al massimo 17).
    pub fn encode(&self, out: &mut [u8; MSG_BYTES]) -> usize {
        out[0] = self.tag();
        let req = |o: &mut [u8; MSG_BYTES], r: u32, app: u8| {
            o[1..5].copy_from_slice(&r.to_le_bytes());
            o[5] = app;
        };
        match *self {
            Msg::Request { req: r, app, want: x } | Msg::Grant { req: r, app, got: x } => {
                req(out, r, app);
                put_res(&mut out[6..], x);
                6 + RES_BYTES
            }
            Msg::Revoke { app, to: x } | Msg::Usage { app, used: x } => {
                out[1] = app;
                put_res(&mut out[2..], x);
                2 + RES_BYTES
            }
            Msg::Release { app } => {
                out[1] = app;
                2
            }
            Msg::Deny { req: r, app, reason } => {
                req(out, r, app);
                out[6] = reason;
                7
            }
            Msg::Fault { ep, reason, restarts } => {
                out[1..4].copy_from_slice(&[ep, reason, restarts]);
                4
            }
        }
    }

    pub fn decode(b: &[u8]) -> Result<Self, DecodeError> {
        let need = |n: usize| if b.len() < n { Err(DecodeError::Short) } else { Ok(()) };
        need(1)?;
        let req = || u32::from_le_bytes([b[1], b[2], b[3], b[4]]);
        Ok(match b[0] {
            0x01 | 0x02 => {
                need(6 + RES_BYTES)?;
                let (r, app, x) = (req(), b[5], get_res(&b[6..]));
                if b[0] == 0x01 { Msg::Request { req: r, app, want: x } } else { Msg::Grant { req: r, app, got: x } }
            }
            0x03 | 0x04 => {
                need(2 + RES_BYTES)?;
                let (app, x) = (b[1], get_res(&b[2..]));
                if b[0] == 0x03 { Msg::Revoke { app, to: x } } else { Msg::Usage { app, used: x } }
            }
            0x05 => {
                need(2)?;
                Msg::Release { app: b[1] }
            }
            0x06 => {
                need(7)?;
                Msg::Deny { req: req(), app: b[5], reason: b[6] }
            }
            0xFF => {
                need(4)?;
                Msg::Fault { ep: b[1], reason: b[2], restarts: b[3] }
            }
            t => return Err(DecodeError::UnknownTag(t)),
        })
    }
}
