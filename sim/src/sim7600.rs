//! Livello AT del SIM7600G-H, confinato: è un `Link` verso `baseband.rs`. Il sistema non vede mai
//! un comando AT: dal modulo escono solo frame tipizzati. Comandi AT standard (3GPP TS 27.007),
//! **da verificare** sul manuale SIMCom. Nessun heap.

use crate::baseband::Link;
use crate::radio::RadioError;

/// Porta a byte verso il modulo (UART o USB, da scegliere sulla scheda).
pub trait AtPort {
    fn write(&mut self, bytes: &[u8]) -> Result<(), RadioError>;
    /// Copia i byte disponibili in `buf`; 0 se nulla.
    fn read(&mut self, buf: &mut [u8]) -> usize;
}

// Frame verso il livello radio (vedi baseband.rs).
const EV_POWER_ON: u8 = 0x10;
const EV_POWER_OFF: u8 = 0x11;
const EV_SIM_READY: u8 = 0x12;
const EV_SIM_MISSING: u8 = 0x13;
const EV_FOUND: u8 = 0x14;
const EV_ATTACHED: u8 = 0x15;
const EV_REJECTED: u8 = 0x16;
const EV_LOST: u8 = 0x17;
const CMD_OFF: u8 = 0x00;
const CMD_ON: u8 = 0x01;

const LINE: usize = 96;
const OUT: usize = 32;

pub struct Sim7600<P: AtPort> {
    port: P,
    /// Riga in costruzione dalla porta.
    line: [u8; LINE],
    len: usize,
    /// Frame pronti per il livello radio (2 byte ciascuno).
    out: [u8; OUT],
    out_len: usize,
    /// Ultimo stato SIM comunicato: `true` se mancava.
    sim_missing: bool,
    /// Attesa della risposta a AT+CFUN=1 / 0: quale frame emettere dopo `OK`.
    power_cmd: Option<u8>,
}

impl<P: AtPort> Sim7600<P> {
    pub fn new(port: P) -> Self {
        Sim7600 { port, line: [0; LINE], len: 0, out: [0; OUT], out_len: 0, sim_missing: false, power_cmd: None }
    }

    pub fn port_mut(&mut self) -> &mut P {
        &mut self.port
    }

    fn push_frame(&mut self, code: u8, arg: u8) {
        if self.out_len + 2 <= OUT {
            self.out[self.out_len] = code;
            self.out[self.out_len + 1] = arg;
            self.out_len += 2;
        }
    }

    /// Una riga completa dal modulo (senza CR/LF). Solo le risposte che servono al radio.
    fn on_line(&mut self, riga: &[u8]) {
        if riga == b"OK" {
            match self.power_cmd.take() {
                Some(CMD_ON) => {
                    // Modulo acceso: abilita le notifiche di registrazione e di SIM.
                    self.push_frame(EV_POWER_ON, 0);
                    let _ = self.port.write(b"AT+CREG=1\r");
                }
                Some(_) => self.push_frame(EV_POWER_OFF, 0),
                None => {}
            }
        } else if riga == b"+CPIN: READY" {
            if self.sim_missing {
                self.sim_missing = false;
                self.push_frame(EV_SIM_READY, 0);
            }
        } else if riga == b"+CPIN: NOT INSERTED" || riga == b"+CPIN: SIM PIN" {
            if !self.sim_missing {
                self.sim_missing = true;
                self.push_frame(EV_SIM_MISSING, 0);
            }
        } else if let Some(stat) = riga.strip_prefix(b"+CREG: ") {
            // +CREG: <stat>  (con AT+CREG=1). 1 casa, 5 roaming, 2 cerca, 3 rifiutato, 0 o 4 non registrato.
            match stat {
                b"2" => self.push_frame(EV_FOUND, 0),
                b"1" => self.push_frame(EV_ATTACHED, 0),
                b"5" => self.push_frame(EV_ATTACHED, 1),
                b"3" => self.push_frame(EV_REJECTED, 0),
                b"0" => self.push_frame(EV_LOST, 0),
                _ => {}
            }
        }
    }

    /// Legge la porta, spezza le righe e le traduce in frame.
    fn pump(&mut self) {
        let mut tmp = [0u8; 32];
        loop {
            let n = self.port.read(&mut tmp);
            if n == 0 || self.out_len + 2 > OUT {
                break;
            }
            for &b in &tmp[..n] {
                if b == b'\n' {
                    let riga = self.line;
                    let k = self.len;
                    self.on_line(&riga[..k]);
                    self.len = 0;
                } else if b != b'\r' && self.len < LINE {
                    self.line[self.len] = b;
                    self.len += 1;
                }
            }
        }
    }
}

impl<P: AtPort> Link for Sim7600<P> {
    fn send(&mut self, bytes: &[u8]) -> Result<(), RadioError> {
        match bytes {
            [CMD_ON, _] => {
                self.power_cmd = Some(CMD_ON);
                self.port.write(b"AT+CFUN=1\r")
            }
            [CMD_OFF, _] => {
                self.power_cmd = Some(CMD_OFF);
                self.port.write(b"AT+CFUN=0\r")
            }
            _ => Err(RadioError::Backend),
        }
    }

    fn recv(&mut self, buf: &mut [u8]) -> usize {
        self.pump();
        let n = self.out_len.min(buf.len());
        buf[..n].copy_from_slice(&self.out[..n]);
        self.out.copy_within(n..self.out_len, 0);
        self.out_len -= n;
        n
    }
}
