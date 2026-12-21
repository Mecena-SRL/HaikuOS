//! Webcam USB, classe video (UVC 1.1, docs/fotocamera.md §6): legge i descrittori della
//! configurazione, elenca i modi (MJPEG e YUY2 con misure e fotogrammi), sceglie il modo e
//! l'impostazione alternativa giusta, scrive e legge la negoziazione Probe/Commit, prepara le
//! richieste dei controlli (esposizione, guadagno, bianco, fuoco) e ricompone i fotogrammi dal
//! flusso a pacchetti. Nessun accesso all'hardware: il trasporto lo fa il kernel (`xhci.rs`).
#![cfg_attr(not(test), no_std)]
extern crate alloc;

use alloc::vec::Vec;

pub const CLASSE_VIDEO: u8 = 0x0E;
const CS_INTERFACE: u8 = 0x24;
const VS_FORMAT_UNCOMPRESSED: u8 = 0x04;
const VS_FRAME_UNCOMPRESSED: u8 = 0x05;
const VS_FORMAT_MJPEG: u8 = 0x06;
const VS_FRAME_MJPEG: u8 = 0x07;
const VC_INPUT_TERMINAL: u8 = 0x02;
const VC_PROCESSING_UNIT: u8 = 0x05;
/// GUID del formato YUY2 (i primi 4 byte bastano: il resto è la coda fissa di Microsoft).
const YUY2: [u8; 4] = *b"YUY2";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Codifica {
    Mjpeg,
    Yuy2,
}

/// Un modo del sensore: formato e fotogramma (indici per Probe), misure e intervalli in 100 ns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Modo {
    pub codifica: Codifica,
    pub formato: u8,
    pub fotogramma: u8,
    pub w: u16,
    pub h: u16,
    pub intervalli: Vec<u32>,
    pub max_frame: u32,
}

impl Modo {
    /// Fotogrammi al secondo massimi (intervallo più corto).
    pub fn fps_max(&self) -> u32 {
        self.intervalli.iter().map(|&i| 10_000_000 / i.max(1)).max().unwrap_or(0)
    }
    /// L'intervallo più vicino ai fotogrammi voluti.
    pub fn intervallo(&self, fps: u32) -> u32 {
        let want = 10_000_000 / fps.max(1);
        self.intervalli.iter().copied().min_by_key(|&i| i.abs_diff(want)).unwrap_or(want)
    }
}

/// Un'impostazione alternativa dell'interfaccia di flusso con il suo endpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Alt {
    pub alt: u8,
    pub ep: u8,
    pub iso: bool,
    /// Byte per micro-frame: pacchetto × (1 + transazioni in più).
    pub banda: u32,
    pub mps: u16,
    pub intervallo: u8,
}

/// Una camera trovata nella configurazione.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Camera {
    pub vc: u8,
    pub vs: u8,
    pub modi: Vec<Modo>,
    pub alt: Vec<Alt>,
    /// Terminale della camera (id, controlli) e unità di elaborazione (id, controlli).
    pub ct: (u8, u32),
    pub pu: (u8, u32),
}

fn u16_at(d: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([d[i], d[i + 1]])
}
fn u32_at(d: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([d[i], d[i + 1], d[i + 2], d[i + 3]])
}
fn bits(d: &[u8]) -> u32 {
    d.iter().take(4).enumerate().fold(0, |m, (i, &b)| m | (b as u32) << (8 * i))
}

/// Legge il descrittore di configurazione: `None` se non c'è una camera UVC.
pub fn camera(cfg: &[u8]) -> Option<Camera> {
    let mut c = Camera::default();
    let (mut iface, mut alt, mut sub) = (0u8, 0u8, 0u8);
    let mut formato: Option<(Codifica, u8)> = None;
    let (mut trovato_vc, mut trovato_vs) = (false, false);
    let mut i = 0;
    while i + 2 <= cfg.len() {
        let n = cfg[i] as usize;
        if n < 2 || i + n > cfg.len() {
            break;
        }
        let d = &cfg[i..i + n];
        match d[1] {
            4 if n >= 9 => {
                (iface, alt) = (d[2], d[3]);
                sub = if d[5] == CLASSE_VIDEO { d[6] } else { 0 };
                if sub == 1 && !trovato_vc {
                    (c.vc, trovato_vc) = (iface, true);
                } else if sub == 2 && !trovato_vs {
                    (c.vs, trovato_vs) = (iface, true);
                }
            }
            5 if n >= 7 && sub == 2 && iface == c.vs && d[2] & 0x80 != 0 => {
                let w = u16_at(d, 4);
                let tipo = d[3] & 3;
                if tipo == 1 || tipo == 2 {
                    let banda = (w & 0x7FF) as u32 * (1 + (w >> 11 & 3) as u32);
                    c.alt.push(Alt { alt, ep: d[2], iso: tipo == 1, banda, mps: w, intervallo: d[6] });
                }
            }
            CS_INTERFACE if n >= 3 && sub == 1 && iface == c.vc => match d[2] {
                VC_INPUT_TERMINAL if n >= 15 && u16_at(d, 4) == 0x0201 => c.ct = (d[3], bits(&d[15..15 + (d[14] as usize).min(n - 15)])),
                VC_PROCESSING_UNIT if n >= 8 => c.pu = (d[3], bits(&d[8..8 + (d[7] as usize).min(n - 8)])),
                _ => {}
            },
            CS_INTERFACE if n >= 4 && sub == 2 && iface == c.vs => match d[2] {
                VS_FORMAT_MJPEG => formato = Some((Codifica::Mjpeg, d[3])),
                // Solo YUY2 fra i non compressi: è quello di quasi tutte le webcam.
                VS_FORMAT_UNCOMPRESSED if n >= 9 => formato = (d[5..9] == YUY2).then_some((Codifica::Yuy2, d[3])),
                VS_FRAME_MJPEG | VS_FRAME_UNCOMPRESSED if n >= 26 => {
                    let Some((codifica, f)) = formato else { i += n; continue };
                    if (d[2] == VS_FRAME_MJPEG) != (codifica == Codifica::Mjpeg) {
                        i += n;
                        continue;
                    }
                    let tipo = d[25] as usize;
                    let intervalli = if tipo == 0 && n >= 38 {
                        // Continuo: minimo, massimo, passo. Bastano gli estremi.
                        Vec::from([u32_at(d, 26), u32_at(d, 30)])
                    } else {
                        (0..tipo).filter(|k| 26 + 4 * k + 4 <= n).map(|k| u32_at(d, 26 + 4 * k)).collect()
                    };
                    c.modi.push(Modo { codifica, formato: f, fotogramma: d[3], w: u16_at(d, 5), h: u16_at(d, 7), intervalli, max_frame: u32_at(d, 17) });
                }
                _ => {}
            },
            _ => {}
        }
        i += n;
    }
    (trovato_vc && trovato_vs && !c.modi.is_empty()).then_some(c)
}

impl Camera {
    /// Il modo per misure e fotogrammi voluti: la misura esatta se c'è (se no la più grande che non
    /// la supera), poi quello che regge i fotogrammi; a parità, MJPEG (pesa meno sul bus).
    pub fn scegli(&self, w: u16, h: u16, fps: u32) -> Option<&Modo> {
        let entra = |m: &&Modo| m.w <= w && m.h <= h;
        let area = |m: &Modo| m.w as u32 * m.h as u32;
        let best = self.modi.iter().filter(entra).map(area).max().or_else(|| self.modi.iter().map(area).min())?;
        let pari: Vec<&Modo> = self.modi.iter().filter(|m| area(m) == best).collect();
        pari.iter().copied().filter(|m| m.fps_max() >= fps).min_by_key(|m| (m.codifica != Codifica::Mjpeg) as u8).or_else(|| pari.iter().copied().max_by_key(|m| m.fps_max()))
    }

    /// L'impostazione alternativa più piccola che porta `byte` per micro-frame (isocrono), o il bulk.
    pub fn alt_per(&self, byte: u32) -> Option<Alt> {
        let iso = self.alt.iter().filter(|a| a.iso);
        iso.clone().filter(|a| a.banda >= byte).min_by_key(|a| a.banda).or_else(|| iso.max_by_key(|a| a.banda)).or_else(|| self.alt.iter().find(|a| !a.iso)).copied()
    }

    /// Fotogrammi massimi per una misura (0 = non c'è): per le capacità della Fotocamera.
    pub fn fps_a(&self, w: u16, h: u16) -> u32 {
        self.modi.iter().filter(|m| m.w >= w && m.h >= h).map(Modo::fps_max).max().unwrap_or(0)
    }
}

// ------------------------------------------------------------------ richieste

/// Richiesta di controllo: bmRequestType, bRequest, wValue, wIndex, wLength.
pub type Richiesta = (u8, u8, u16, u16, u16);
pub const SET_CUR: u8 = 0x01;
pub const GET_CUR: u8 = 0x81;
pub const GET_MIN: u8 = 0x82;
pub const GET_MAX: u8 = 0x83;
const VS_PROBE: u8 = 1;
const VS_COMMIT: u8 = 2;
/// Lunghezza della negoziazione in UVC 1.1 (1.0 ne usa 26: si accettano entrambe).
pub const PROBE_LEN: usize = 34;

pub fn set_interfaccia(iface: u8, alt: u8) -> Richiesta {
    (0x01, 11, alt as u16, iface as u16, 0)
}

/// Probe/Commit in scrittura (`commit` = false: solo proposta) o in lettura (GET_CUR).
pub fn probe(vs: u8, commit: bool, leggi: bool) -> Richiesta {
    let cs = if commit { VS_COMMIT } else { VS_PROBE };
    if leggi { (0xA1, GET_CUR, (cs as u16) << 8, vs as u16, PROBE_LEN as u16) } else { (0x21, SET_CUR, (cs as u16) << 8, vs as u16, PROBE_LEN as u16) }
}

/// Dati della proposta: modo e intervallo; il resto lo riempie la camera.
pub fn proposta(m: &Modo, intervallo: u32) -> [u8; PROBE_LEN] {
    let mut p = [0u8; PROBE_LEN];
    p[0] = 1; // bmHint: tieni fisso l'intervallo
    p[2] = m.formato;
    p[3] = m.fotogramma;
    p[4..8].copy_from_slice(&intervallo.to_le_bytes());
    p
}

/// Ciò che la camera ha accettato: formato, fotogramma, intervallo, fotogramma massimo, carico per trasferimento.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Accordo {
    pub formato: u8,
    pub fotogramma: u8,
    pub intervallo: u32,
    pub max_frame: u32,
    pub max_payload: u32,
}

pub fn accordo(p: &[u8]) -> Option<Accordo> {
    (p.len() >= 26).then(|| Accordo { formato: p[2], fotogramma: p[3], intervallo: u32_at(p, 4), max_frame: u32_at(p, 18), max_payload: u32_at(p, 22) })
}

/// Controlli della camera per Pro. Terminale: esposizione automatica (modo), tempo (100 µs),
/// fuoco automatico e assoluto (mm). Elaborazione: guadagno, bianco automatico e temperatura (K).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Controllo {
    EsposizioneAuto,
    Tempo,
    FuocoAuto,
    Fuoco,
    Guadagno,
    BiancoAuto,
    Bianco,
}

impl Controllo {
    /// (dal terminale?, selettore, bit in bmControls, lunghezza).
    fn dati(self) -> (bool, u8, u8, u16) {
        match self {
            Controllo::EsposizioneAuto => (true, 0x02, 1, 1),
            Controllo::Tempo => (true, 0x04, 3, 4),
            Controllo::Fuoco => (true, 0x06, 5, 2),
            Controllo::FuocoAuto => (true, 0x08, 17, 1),
            Controllo::Guadagno => (false, 0x04, 9, 2),
            Controllo::Bianco => (false, 0x0A, 6, 2),
            Controllo::BiancoAuto => (false, 0x0B, 12, 1),
        }
    }
}

impl Camera {
    pub fn ha(&self, k: Controllo) -> bool {
        let (ct, _, bit, _) = k.dati();
        let (id, m) = if ct { self.ct } else { self.pu };
        id != 0 && m >> bit & 1 != 0
    }
    /// Richiesta per leggere (GET_CUR/MIN/MAX) o scrivere (SET_CUR) un controllo.
    pub fn controllo(&self, k: Controllo, req: u8) -> Option<Richiesta> {
        let (ct, sel, _, len) = k.dati();
        let id = if ct { self.ct.0 } else { self.pu.0 };
        self.ha(k).then_some((if req == SET_CUR { 0x21 } else { 0xA1 }, req, (sel as u16) << 8, (id as u16) << 8 | self.vc as u16, len))
    }
}

// ------------------------------------------------------------------ flusso

/// Ricompone i fotogrammi dai pacchetti: ogni pacchetto ha un'intestazione (lunghezza, bit FID che
/// cambia a ogni fotogramma, EOF alla fine, ERR se qualcosa è andato perso).
pub struct Flusso {
    buf: Vec<u8>,
    fid: Option<bool>,
    rotto: bool,
    pub max: usize,
    pub persi: u32,
}

impl Flusso {
    pub fn new(max: usize) -> Flusso {
        Flusso { buf: Vec::new(), fid: None, rotto: false, max, persi: 0 }
    }

    fn chiudi(&mut self) -> Option<Vec<u8>> {
        let f = core::mem::take(&mut self.buf);
        if core::mem::take(&mut self.rotto) || f.is_empty() {
            self.persi += !f.is_empty() as u32;
            None
        } else {
            Some(f)
        }
    }

    /// Un pacchetto ricevuto: il fotogramma intero quando finisce.
    pub fn pacchetto(&mut self, p: &[u8]) -> Option<Vec<u8>> {
        let hl = *p.first()? as usize;
        if hl < 2 || hl > p.len() {
            return None;
        }
        let info = p[1];
        let fid = info & 1 != 0;
        let mut fatto = None;
        // FID cambiato senza EOF: il fotogramma prima è finito (alcune camere non mettono EOF).
        if self.fid.is_some_and(|f| f != fid) && !self.buf.is_empty() {
            fatto = self.chiudi();
        }
        self.fid = Some(fid);
        if info & 0x40 != 0 {
            self.rotto = true;
        }
        let dati = &p[hl..];
        if self.buf.len() + dati.len() > self.max {
            self.rotto = true;
        } else {
            self.buf.extend_from_slice(dati);
        }
        if info & 2 != 0 {
            self.fid = Some(!fid);
            return self.chiudi().or(fatto);
        }
        fatto
    }
}

/// YUY2 (Y0 U Y1 V) in pixel 0xAARRGGBB, a interi (BT.601 ridotto).
pub fn yuy2_rgb(src: &[u8], out: &mut [u32]) {
    let px = |y: i32, u: i32, v: i32| {
        let c = y - 16;
        let r = (298 * c + 409 * v + 128) >> 8;
        let g = (298 * c - 100 * u - 208 * v + 128) >> 8;
        let b = (298 * c + 516 * u + 128) >> 8;
        0xFF00_0000 | (r.clamp(0, 255) as u32) << 16 | (g.clamp(0, 255) as u32) << 8 | b.clamp(0, 255) as u32
    };
    for (q, o) in src.chunks_exact(4).zip(out.chunks_mut(2)) {
        let (u, v) = (q[1] as i32 - 128, q[3] as i32 - 128);
        o[0] = px(q[0] as i32, u, v);
        if let Some(p) = o.get_mut(1) {
            *p = px(q[2] as i32, u, v);
        }
    }
}

#[cfg(test)]
mod tests;
