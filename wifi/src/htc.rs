//! Chiavette USB Atheros AR9271 (ath9k_htc), sans-io: caricamento del firmware aperto
//! (open-ath9k-htc-firmware), HTC (canali verso il firmware) e WMI (comandi, letture e scritture
//! dei registri). Il driver USB del kernel sposta i byte; qui solo il protocollo, come in Linux
//! `drivers/net/wireless/ath/ath9k/{hif_usb,htc_hst,wmi}.c`. Valori da Linux, **da verificare** su
//! una chiavetta vera.

/// Identificativi USB delle chiavette AR9271 più comuni (TP-Link TL-WN722N v1, Alfa AWUS036NHA...).
pub const USB_IDS: [(u16, u16); 4] = [(0x0cf3, 0x9271), (0x0cf3, 0x1006), (0x13d3, 0x3327), (0x0846, 0x9030)];

/// Pipe USB: dati verso la chiavetta, dati in arrivo, risposte WMI (interrupt), comandi WMI.
pub const PIPE_TX: u8 = 0x01;
pub const PIPE_RX: u8 = 0x82;
pub const PIPE_REG_IN: u8 = 0x83;
pub const PIPE_REG_OUT: u8 = 0x04;

/// Richieste di controllo (vendor, verso il dispositivo, `bmRequestType` 0x40).
pub const FW_DOWNLOAD: u8 = 0x30;
pub const FW_DOWNLOAD_COMP: u8 = 0x31;
const FW_ADDR: u32 = 0x501000;
const FW_TEXT: u32 = 0x903000;
const FW_CHUNK: usize = 4096;

/// Passi di caricamento del firmware: (richiesta, `wValue`, dati). Dopo l'ultimo la chiavetta
/// avvia il firmware e manda HTC READY sulla pipe `PIPE_REG_IN`.
pub fn firmware_steps(fw: &[u8]) -> impl Iterator<Item = (u8, u16, &[u8])> {
    let parts = fw.chunks(FW_CHUNK).enumerate().map(|(i, c)| (FW_DOWNLOAD, ((FW_ADDR + (i * FW_CHUNK) as u32) >> 8) as u16, c));
    parts.chain(core::iter::once((FW_DOWNLOAD_COMP, (FW_TEXT >> 8) as u16, &[][..])))
}

/// Intestazione HTC: canale, flag, lunghezza (big endian), 4 byte di controllo.
pub const HTC_HDR: usize = 8;

/// Messaggio HTC per il canale `ep` con `body` (al massimo `out.len() - 8`).
pub fn htc(out: &mut [u8], ep: u8, body: &[u8]) -> Option<usize> {
    let n = HTC_HDR + body.len();
    let o = out.get_mut(..n)?;
    o[..HTC_HDR].fill(0);
    o[0] = ep;
    o[2..4].copy_from_slice(&(body.len() as u16).to_be_bytes());
    o[HTC_HDR..].copy_from_slice(body);
    Some(n)
}

/// (canale, contenuto) di un messaggio HTC.
pub fn htc_parse(f: &[u8]) -> Option<(u8, &[u8])> {
    let len = u16::from_be_bytes([*f.get(2)?, *f.get(3)?]) as usize;
    Some((f[0], f.get(HTC_HDR..HTC_HDR + len)?))
}

/// Servizi del firmware, nell'ordine in cui Linux li collega.
pub const SERVICES: [u16; 9] = [0x0100, 0x0101, 0x0102, 0x0103, 0x0104, 0x0107, 0x0108, 0x0106, 0x0105];
/// Controllo WMI, beacon, CAB, UAPSD, gestione, dati BE, BK, VI, VO.
pub const SVC_WMI: usize = 0;
pub const SVC_MGMT: usize = 4;
pub const SVC_DATA_BE: usize = 5;

const MSG_READY: u16 = 1;
const MSG_CONNECT: u16 = 2;
const MSG_CONNECT_RSP: u16 = 3;
const MSG_SETUP_DONE: u16 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HtcError {
    Malformed,
    /// Il firmware ha rifiutato un servizio (stato HTC).
    Refused(u8),
    State,
}

/// Avvio di HTC: READY dal firmware, poi un CONNECT per servizio, poi SETUP COMPLETE.
pub struct Htc {
    next: usize,
    /// Canale assegnato a ogni servizio di `SERVICES`.
    pub ep: [u8; SERVICES.len()],
    pub credits: u16,
    ready: bool,
}

impl Default for Htc {
    fn default() -> Self {
        Htc { next: 0, ep: [0; SERVICES.len()], credits: 0, ready: false }
    }
}

impl Htc {
    fn connect(&self, out: &mut [u8]) -> Option<usize> {
        let svc = SERVICES[self.next];
        // Comandi WMI su REG_OUT/REG_IN, il resto su TX/RX.
        let (dl, ul) = if self.next == SVC_WMI { (PIPE_REG_IN & 0x7f, PIPE_REG_OUT) } else { (PIPE_RX & 0x7f, PIPE_TX) };
        let mut m = [0u8; 10];
        m[..2].copy_from_slice(&MSG_CONNECT.to_be_bytes());
        m[2..4].copy_from_slice(&svc.to_be_bytes());
        m[6] = dl;
        m[7] = ul;
        htc(out, 0, &m)
    }

    /// Un messaggio del canale 0 (controllo). Risposta da mandare su `PIPE_REG_OUT`, se c'è.
    pub fn receive(&mut self, f: &[u8], out: &mut [u8]) -> Result<Option<usize>, HtcError> {
        let (ep, b) = htc_parse(f).ok_or(HtcError::Malformed)?;
        if ep != 0 || b.len() < 2 {
            return Err(HtcError::Malformed);
        }
        match u16::from_be_bytes([b[0], b[1]]) {
            MSG_READY if !self.ready && b.len() >= 6 => {
                self.ready = true;
                self.credits = u16::from_be_bytes([b[2], b[3]]);
                Ok(self.connect(out))
            }
            MSG_CONNECT_RSP if self.ready && self.next < SERVICES.len() && b.len() >= 8 => {
                if u16::from_be_bytes([b[2], b[3]]) != SERVICES[self.next] {
                    return Err(HtcError::State);
                }
                if b[4] != 0 {
                    return Err(HtcError::Refused(b[4]));
                }
                self.ep[self.next] = b[5];
                self.next += 1;
                if self.next < SERVICES.len() {
                    return Ok(self.connect(out));
                }
                Ok(htc(out, 0, &MSG_SETUP_DONE.to_be_bytes()))
            }
            _ => Err(HtcError::State),
        }
    }

    /// Tutti i servizi collegati: si possono mandare comandi WMI.
    pub fn done(&self) -> bool {
        self.next == SERVICES.len()
    }
}

/// Comandi WMI usati qui.
pub const WMI_ECHO: u16 = 0x0001;
pub const WMI_GET_FW_VERSION: u16 = 0x0003;
pub const WMI_REG_READ: u16 = 0x0014;
pub const WMI_REG_WRITE: u16 = 0x0015;
/// Bit degli eventi (non risposte) del firmware.
const WMI_EVENT: u16 = 0x1000;
const WMI_HDR: usize = 4;

/// Comandi WMI numerati: la risposta porta lo stesso numero.
#[derive(Default)]
pub struct Wmi {
    seq: u16,
}

impl Wmi {
    /// Comando `cmd` con `body` per il canale WMI `ep`. Restituisce (byte, numero atteso).
    pub fn command(&mut self, out: &mut [u8], ep: u8, cmd: u16, body: &[u8]) -> Option<(usize, u16)> {
        self.seq = self.seq.wrapping_add(1);
        let mut m = [0u8; 4 + 8 * 32];
        let m = m.get_mut(..WMI_HDR + body.len())?;
        m[..2].copy_from_slice(&cmd.to_be_bytes());
        m[2..4].copy_from_slice(&self.seq.to_be_bytes());
        m[WMI_HDR..].copy_from_slice(body);
        Some((htc(out, ep, m)?, self.seq))
    }

    /// Letture di registri (al più 32): indirizzi a 32 bit big endian.
    pub fn reg_read(&mut self, out: &mut [u8], ep: u8, regs: &[u32]) -> Option<(usize, u16)> {
        let mut b = [0u8; 4 * 32];
        let b = b.get_mut(..4 * regs.len())?;
        for (c, r) in b.chunks_mut(4).zip(regs) {
            c.copy_from_slice(&r.to_be_bytes());
        }
        self.command(out, ep, WMI_REG_READ, b)
    }

    /// Scritture di registri (al più 32 coppie indirizzo, valore).
    pub fn reg_write(&mut self, out: &mut [u8], ep: u8, w: &[(u32, u32)]) -> Option<(usize, u16)> {
        let mut b = [0u8; 8 * 32];
        let b = b.get_mut(..8 * w.len())?;
        for (c, (r, v)) in b.chunks_mut(8).zip(w) {
            c[..4].copy_from_slice(&r.to_be_bytes());
            c[4..].copy_from_slice(&v.to_be_bytes());
        }
        self.command(out, ep, WMI_REG_WRITE, b)
    }
}

/// Messaggio WMI dal firmware.
#[derive(Debug, PartialEq, Eq)]
pub enum WmiIn<'a> {
    /// Risposta al comando numero `seq`.
    Reply { cmd: u16, seq: u16, body: &'a [u8] },
    Event { id: u16, body: &'a [u8] },
}

pub fn wmi_parse(f: &[u8]) -> Option<WmiIn<'_>> {
    let (_, b) = htc_parse(f)?;
    let (id, seq) = (u16::from_be_bytes([*b.first()?, *b.get(1)?]), u16::from_be_bytes([*b.get(2)?, *b.get(3)?]));
    let body = &b[WMI_HDR..];
    Some(if id & WMI_EVENT != 0 { WmiIn::Event { id, body } } else { WmiIn::Reply { cmd: id, seq, body } })
}

/// Valori di una risposta a `reg_read`.
pub fn reg_values(body: &[u8]) -> impl Iterator<Item = u32> + '_ {
    body.chunks_exact(4).map(|c| u32::from_be_bytes([c[0], c[1], c[2], c[3]]))
}

/// Flusso USB verso la chiavetta (pipe TX): ogni pacchetto con lunghezza e marca 0x697e.
pub fn tx_stream(out: &mut [u8], pkt: &[u8]) -> Option<usize> {
    let o = out.get_mut(..4 + pkt.len())?;
    o[..2].copy_from_slice(&(pkt.len() as u16).to_le_bytes());
    o[2..4].copy_from_slice(&0x697eu16.to_le_bytes());
    o[4..].copy_from_slice(pkt);
    Some(4 + pkt.len())
}

/// Flusso USB dalla chiavetta (pipe RX): più pacchetti per trasferimento, marca 0x4e00, allineati a 4.
pub fn rx_stream(b: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut at = 0;
    core::iter::from_fn(move || rx_next(b, &mut at).map(|r| &b[r]))
}

/// Prossimo pacchetto del flusso RX `b` da `at`, che avanza. `None`: manca il resto, che arriva col
/// trasferimento dopo (`at` resta lì o oltre la fine, sul riempimento); un flusso rotto si salta tutto.
pub fn rx_next(b: &[u8], at: &mut usize) -> Option<core::ops::Range<usize>> {
    let h = b.get(*at..*at + 4)?;
    let n = u16::from_le_bytes([h[0], h[1]]) as usize;
    if u16::from_le_bytes([h[2], h[3]]) != 0x4e00 || n > RX_PKT_MAX {
        *at = b.len();
        return None;
    }
    let p = *at + 4..*at + 4 + n;
    b.get(p.clone())?;
    *at = (p.end + 3) & !3;
    Some(p)
}

/// Pacchetto più lungo creduto: oltre una trama 802.11 con le sue intestazioni il flusso è rotto.
const RX_PKT_MAX: usize = 4096;
