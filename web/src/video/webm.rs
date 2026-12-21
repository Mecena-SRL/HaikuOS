//! Contenitore WebM (Matroska ridotto): traccia video VP8 o VP9 e i suoi fotogrammi.

use crate::image::{ImageError, ImageError::*};
use alloc::vec::Vec;

/// Fotogramma: istante in ms, chiave, posizione e lunghezza nei dati.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    pub ms: u32,
    pub key: bool,
    pub at: usize,
    pub len: usize,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Webm {
    pub width: u32,
    pub height: u32,
    /// Codec VP9 (altrimenti VP8).
    pub vp9: bool,
    pub frames: Vec<Frame>,
}

/// Numero a lunghezza variabile EBML; `mask` toglie il bit di lunghezza (dimensioni, numeri di
/// traccia) o lo lascia (identificatori). Restituisce valore e byte letti.
fn vint(d: &[u8], i: usize, mask: bool) -> Result<(u64, usize), ImageError> {
    let b = *d.get(i).ok_or(Truncated)?;
    let n = b.leading_zeros() as usize + 1;
    if n > 8 {
        return Err(Corrupt);
    }
    let mut v = if mask { (b as u64) & (0xff >> n) } else { b as u64 };
    for k in 1..n {
        v = v << 8 | *d.get(i + k).ok_or(Truncated)? as u64;
    }
    // Tutti uno: dimensione sconosciuta (dirette), vale fino alla fine.
    if mask && v == (1u64 << (7 * n)) - 1 {
        v = u64::MAX;
    }
    Ok((v, n))
}

fn uint(d: &[u8]) -> u64 {
    d.iter().take(8).fold(0, |v, &b| v << 8 | b as u64)
}

const SEGMENT: u64 = 0x1853_8067;
const CLUSTER: u64 = 0x1F43_B675;
/// Elementi in cui si scende: Segment, Info, Tracks, TrackEntry, Video, Cluster, BlockGroup.
const MASTER: [u64; 7] = [SEGMENT, 0x1549_A966, 0x1654_AE6B, 0xAE, 0xE0, CLUSTER, 0xA0];

/// Legge i fotogrammi della prima traccia VP8 o VP9 (`Unsupported` se non c'è).
pub fn parse(d: &[u8]) -> Result<Webm, ImageError> {
    let mut w = Webm::default();
    let (mut scale, mut track, mut cur, mut vp8, mut cluster) = (1_000_000u64, 0u64, 0u64, false, 0i64);
    // Pila delle fini degli elementi aperti.
    let mut ends: Vec<usize> = Vec::new();
    let mut i = 0;
    while i < d.len() {
        while ends.last().is_some_and(|&e| i >= e) {
            ends.pop();
        }
        let (id, a) = vint(d, i, false)?;
        let (size, b) = vint(d, i + a, true)?;
        let start = i + a + b;
        let end = if size == u64::MAX { d.len() } else { start.saturating_add(size as usize).min(d.len()) };
        if MASTER.contains(&id) {
            if id == 0xAE {
                // Nuova traccia: numero e codec vengono dentro.
                (cur, vp8) = (0, false);
            }
            ends.push(end);
            i = start;
            continue;
        }
        let v = &d[start.min(d.len())..end];
        match id {
            0x2A_D7B1 => scale = uint(v).max(1),
            0xD7 => cur = uint(v),
            0x86 => {
                vp8 = v == b"V_VP8" || v == b"V_VP9";
                if vp8 && track == 0 {
                    (track, w.vp9) = (cur, v == b"V_VP9");
                }
            }
            0xB0 if vp8 || track == 0 => w.width = uint(v) as u32,
            0xBA if vp8 || track == 0 => w.height = uint(v) as u32,
            0xE7 => cluster = uint(v) as i64,
            0xA3 | 0xA1 if track != 0 => {
                let (t, n) = vint(v, 0, true)?;
                if t == track && v.len() >= n + 3 {
                    let rel = i16::from_be_bytes([v[n], v[n + 1]]) as i64;
                    let flags = v[n + 2];
                    // Senza lacing (il video WebM non lo usa); SimpleBlock dice se è chiave.
                    if flags & 0x06 == 0 {
                        let ms = ((cluster + rel).max(0) as u64 * scale / 1_000_000).min(u32::MAX as u64) as u32;
                        let key = id == 0xA3 && flags & 0x80 != 0;
                        w.frames.push(Frame { ms, key, at: start + n + 3, len: v.len() - n - 3 });
                    }
                }
            }
            _ => {}
        }
        i = end.max(i + 1);
    }
    if track == 0 || w.frames.is_empty() {
        return Err(Unsupported);
    }
    Ok(w)
}
