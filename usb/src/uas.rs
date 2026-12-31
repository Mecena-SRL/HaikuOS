//! Atomo UAS (USB Attached SCSI): quattro tubi al posto di due, più comandi insieme. Su SuperSpeed ogni
//! comando ha il suo flusso (stream) sui tubi di stato e di dati; su high speed i flussi non ci sono e i
//! comandi vanno uno alla volta. Qui forme e regole; chi muove i byte è `Pipes::uas`.
//! Specifica: USB Attached SCSI Protocol 1.0 (UASP), SCSI UAS-2.

use crate::desc::{Config, Endpoint, Transfer};
use crate::msc::parse_sense;

/// Comandi insieme, quando ci sono i flussi.
pub const DEPTH: usize = 4;
/// Dati di un comando, al massimo.
pub const JOB_MAX: usize = 128 << 10;
pub const CMD_LEN: usize = 32;
/// Stato: 16 byte più 96 di dettagli.
pub const STATUS_LEN: usize = 112;

/// I quattro tubi di un'interfaccia UAS.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tubes {
    pub iface: u8,
    pub alt: u8,
    pub cmd: Endpoint,
    pub status: Endpoint,
    pub data_in: Endpoint,
    pub data_out: Endpoint,
}

impl Tubes {
    /// L'impostazione UAS dell'interfaccia `iface`, coi tubi nel verso giusto.
    pub fn find(cfg: &Config, iface: u8) -> Option<Tubes> {
        cfg.all().iter().filter(|i| i.number == iface && (i.class, i.sub, i.proto) == (0x08, 0x06, 0x62)).find_map(|i| {
            let pipe = |id: u8, input: bool| i.endpoints().iter().copied().find(|e| e.uas_pipe == id && e.is_in() == input && e.transfer() == Transfer::Bulk);
            Some(Tubes { iface, alt: i.alt, cmd: pipe(1, false)?, status: pipe(2, true)?, data_in: pipe(3, true)?, data_out: pipe(4, false)? })
        })
    }

    /// Quanti flussi reggono i tubi (0: nessuno), dal descrittore SuperSpeed.
    pub fn streams(&self) -> usize {
        [self.status, self.data_in, self.data_out].iter().map(|e| e.ss_attrs & 0x1F).min().filter(|&n| n > 0 && n <= 16).map_or(0, |n| 1 << n)
    }
}

/// I dati di un comando.
pub enum Move<'a> {
    None,
    In(&'a mut [u8]),
    Out(&'a [u8]),
}

/// Un comando con ciò che ne torna.
pub struct Job<'a> {
    pub cmd: [u8; CMD_LEN],
    pub data: Move<'a>,
    /// Byte di dati passati davvero.
    pub got: usize,
    pub status: [u8; STATUS_LEN],
    pub status_len: usize,
}

impl<'a> Job<'a> {
    /// `tag` da 1: è anche il numero del flusso.
    pub fn new(tag: u16, cb: &[u8], data: Move<'a>) -> Job<'a> {
        let mut c = [0u8; CMD_LEN];
        c[0] = 1; // Command IU
        c[2..4].copy_from_slice(&tag.to_be_bytes());
        let n = cb.len().min(16);
        c[16..16 + n].copy_from_slice(&cb[..n]);
        Job { cmd: c, data, got: 0, status: [0; STATUS_LEN], status_len: 0 }
    }

    pub fn tag(&self) -> u16 {
        u16::from_be_bytes([self.cmd[2], self.cmd[3]])
    }

    /// Quello che è arrivato sul tubo di stato è solo «pronto per i dati» (senza flussi): se ne aspetta
    /// un altro.
    pub fn ready_only(status: &[u8]) -> bool {
        matches!(status.first(), Some(6 | 7))
    }

    pub fn outcome(&self) -> Outcome {
        let s = &self.status[..self.status_len.min(STATUS_LEN)];
        if s.len() < 8 || s[2..4] != self.cmd[2..4] {
            return Outcome::Broken;
        }
        match s[0] {
            3 if s.len() >= 7 && s[6] == 0 => Outcome::Good,
            // CHECK CONDITION: i dettagli sono già qui, non si chiedono a parte.
            3 if s[6] == 2 => Outcome::Check(s.get(16..).and_then(parse_sense)),
            // Occupato o coda piena: si riprova.
            3 if matches!(s[6], 0x08 | 0x28) => Outcome::Busy,
            _ => Outcome::Broken,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Good,
    Check(Option<(u8, u8, u8)>),
    Busy,
    /// Risposta fuori protocollo, o comando rifiutato dal trasporto.
    Broken,
}
