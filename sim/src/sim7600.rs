//! Livello AT del SIM7600G-H, confinato: è un `Link` verso `baseband.rs`. Il sistema non vede mai
//! un comando AT: dal modulo escono solo frame ed eventi tipizzati (`Voce`); numeri e testi
//! sono validati prima di entrare in una riga AT. Comandi AT standard (3GPP TS 27.007),
//! **da verificare** sul manuale SIMCom. Nessun heap.

use crate::baseband::Link;
use crate::gnss::{cgpsinfo, Fix};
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

const LINE: usize = 200;
const OUT: usize = 32;
/// Numero di telefono: cifre, `+`, `*`, `#`.
pub const NUM: usize = 24;
/// SMS in un solo segmento, testo ASCII stampabile.
pub const SMS: usize = 160;
const EVQ: usize = 8;

/// Eventi di chiamate e SMS, tipizzati: il sistema non vede le righe AT.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Voce {
    /// Chiamata in arrivo dal numero (vuoto se nascosto).
    Squillo(Testo<NUM>),
    /// Chiamata iniziata (in uscita o risposta).
    InCorso,
    /// Chiamata finita, rifiutata, occupato o senza risposta.
    Fine,
    SmsInviato,
    SmsFallito,
    Sms { da: Testo<NUM>, testo: Testo<SMS> },
    /// `CONNECT` alla chiamata dati: da qui la porta parla PPP (`net/src/ppp.rs`), non più AT.
    Dati,
    DatiFallito,
    /// Fix GPS (con `gps(true)` arriva ogni 2 s).
    Posizione(Fix),
    /// Una rete visibile, da `operatori()`. `stato`: 1 disponibile, 2 in uso, 3 vietata.
    /// `tecnologia`: 0 GSM, 2 UMTS, 7 LTE (3GPP TS 27.007).
    Operatore { nome: Testo<NUM>, codice: Testo<8>, stato: u8, tecnologia: u8 },
}

/// Testo a lunghezza fissa, senza heap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Testo<const N: usize> {
    buf: [u8; N],
    len: usize,
}

impl<const N: usize> Testo<N> {
    fn da(b: &[u8]) -> Self {
        let len = b.len().min(N);
        let mut buf = [0; N];
        buf[..len].copy_from_slice(&b[..len]);
        Testo { buf, len }
    }
    pub fn as_bytes(&self) -> &[u8] {
        &self.buf[..self.len]
    }
}

/// Numero valido: 1..NUM caratteri tra cifre, `+` (solo in testa), `*`, `#`.
fn numero_ok(n: &[u8]) -> bool {
    !n.is_empty()
        && n.len() <= NUM
        && n.iter().enumerate().all(|(i, &c)| c.is_ascii_digit() || c == b'*' || c == b'#' || (c == b'+' && i == 0))
}

/// Testo SMS valido: 1..SMS caratteri ASCII stampabili (niente Ctrl-Z, ESC o a capo AT).
fn testo_ok(t: &[u8]) -> bool {
    !t.is_empty() && t.len() <= SMS && t.iter().all(|&c| (0x20..0x7f).contains(&c))
}

/// Primo campo tra virgolette: `+CLIP: "123",145` -> `123`.
fn tra_virgolette(r: &[u8]) -> &[u8] {
    let mut p = r.splitn(3, |&c| c == b'"');
    p.next();
    p.next().unwrap_or(&[])
}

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
    /// Eventi di voce e SMS in coda.
    voce: [Option<Voce>; EVQ],
    /// Squillo già segnalato per la chiamata in arrivo.
    squilla: bool,
    /// SMS in uscita: testo da spedire al prompt `> `.
    sms_out: Option<Testo<SMS>>,
    /// AT+CMGS spedito: attesa di `+CMGS` o errore.
    sms_attesa: bool,
    /// Mittente di un `+CMT:`: la riga seguente è il testo.
    sms_da: Option<Testo<NUM>>,
    /// Chiamata dati: 1 = attesa OK di CGDCONT, 2 = attesa CONNECT, 3 = PPP (porta non letta).
    dati: u8,
}

impl<P: AtPort> Sim7600<P> {
    pub fn new(port: P) -> Self {
        Sim7600 { port, line: [0; LINE], len: 0, out: [0; OUT], out_len: 0, sim_missing: false, power_cmd: None,
            voce: [None; EVQ], squilla: false, sms_out: None, sms_attesa: false, sms_da: None, dati: 0 }
    }

    pub fn port_mut(&mut self) -> &mut P {
        &mut self.port
    }

    /// Riga di comando libera? Mentre un SMS aspetta il prompt `> `, ogni byte diventerebbe testo.
    fn libera(&self) -> Result<(), RadioError> {
        if self.sms_out.is_some() {
            Err(RadioError::Full)
        } else {
            Ok(())
        }
    }

    /// Chiama un numero.
    pub fn dial(&mut self, numero: &[u8]) -> Result<(), RadioError> {
        if !numero_ok(numero) {
            return Err(RadioError::Transition);
        }
        self.libera()?;
        self.port.write(b"ATD")?;
        self.port.write(numero)?;
        self.port.write(b";\r")
    }

    pub fn answer(&mut self) -> Result<(), RadioError> {
        self.libera()?;
        self.port.write(b"ATA\r")
    }

    pub fn hangup(&mut self) -> Result<(), RadioError> {
        self.libera()?;
        self.squilla = false;
        self.port.write(b"AT+CHUP\r")
    }

    /// Spedisce un SMS (modo testo). L'esito arriva come `SmsInviato` o `SmsFallito`.
    pub fn send_sms(&mut self, a: &[u8], testo: &[u8]) -> Result<(), RadioError> {
        if !numero_ok(a) || !testo_ok(testo) {
            return Err(RadioError::Transition);
        }
        if self.sms_out.is_some() || self.sms_attesa {
            return Err(RadioError::Full);
        }
        self.port.write(b"AT+CMGS=\"")?;
        self.port.write(a)?;
        self.port.write(b"\"\r")?;
        self.sms_out = Some(Testo::da(testo));
        Ok(())
    }

    /// Apre la connessione dati sull'APN dell'operatore (es. `web`, `ibox.tim.it`).
    /// Dopo `Voce::Dati` la porta va al client PPP (`port_mut`) e qui non viene più letta,
    /// fino a `fine_dati`.
    pub fn dati(&mut self, apn: &[u8]) -> Result<(), RadioError> {
        let ok = |c: &u8| c.is_ascii_alphanumeric() || b".-_".contains(c);
        if apn.is_empty() || apn.len() > 63 || !apn.iter().all(ok) {
            return Err(RadioError::Transition);
        }
        self.libera()?;
        self.port.write(b"AT+CGDCONT=1,\"IP\",\"")?;
        self.port.write(apn)?;
        self.port.write(b"\"\r")?;
        self.dati = 1;
        Ok(())
    }

    /// Audio della chiamata sul jack del modulo: `vivavoce` (altoparlante) o cuffie/cornetta,
    /// volume 0-5. Comandi SIMCom `AT+CSDVC` e `AT+CLVL` (da verificare sulla scheda).
    pub fn audio(&mut self, vivavoce: bool, volume: u8) -> Result<(), RadioError> {
        self.libera()?;
        self.port.write(if vivavoce { b"AT+CSDVC=3;+CLVL=" } else { b"AT+CSDVC=1;+CLVL=" })?;
        self.port.write(&[b'0' + volume.min(5), b'\r'])
    }

    /// Microfono muto durante la chiamata (`AT+CMUT`, 3GPP).
    pub fn microfono_muto(&mut self, muto: bool) -> Result<(), RadioError> {
        self.libera()?;
        self.port.write(if muto { b"AT+CMUT=1\r" } else { b"AT+CMUT=0\r" })
    }

    /// GPS del modulo (antenna GNSS sul connettore dedicato): acceso con un fix ogni 2 s.
    pub fn gps(&mut self, acceso: bool) -> Result<(), RadioError> {
        self.libera()?;
        self.port.write(if acceso { b"AT+CGPS=1;+CGPSINFO=2\r" } else { b"AT+CGPSINFO=0;+CGPS=0\r" })
    }

    /// Elenco delle reti visibili (come la scelta manuale dell'operatore). Lento: fino a 3 minuti.
    pub fn operatori(&mut self) -> Result<(), RadioError> {
        self.libera()?;
        self.port.write(b"AT+COPS=?\r")
    }

    /// Fine del PPP (Terminate fatto): la porta torna ai comandi AT.
    pub fn fine_dati(&mut self) {
        self.dati = 0;
    }

    /// Prossimo evento di voce o SMS.
    pub fn poll_voce(&mut self) -> Option<Voce> {
        self.pump();
        let e = self.voce[0].take();
        self.voce.rotate_left(1);
        e
    }

    fn push_voce(&mut self, e: Voce) {
        if let Some(slot) = self.voce.iter_mut().find(|s| s.is_none()) {
            *slot = Some(e);
        }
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
        if let Some(da) = self.sms_da.take() {
            self.push_voce(Voce::Sms { da, testo: Testo::da(riga) });
            return;
        }
        if riga.is_empty() {
            return;
        }
        if self.dati == 1 && riga == b"OK" {
            self.dati = 2;
            let _ = self.port.write(b"ATD*99#\r");
        } else if self.dati > 0 && (riga.starts_with(b"CONNECT") || riga == b"ERROR" || riga == b"NO CARRIER") {
            let ok = riga.starts_with(b"CONNECT");
            self.dati = if ok { 3 } else { 0 };
            self.push_voce(if ok { Voce::Dati } else { Voce::DatiFallito });
        } else if let Some(r) = riga.strip_prefix(b"+CLIP: ") {
            if !self.squilla {
                self.squilla = true;
                self.push_voce(Voce::Squillo(Testo::da(tra_virgolette(r))));
            }
        } else if let Some(r) = riga.strip_prefix(b"VOICE CALL:") {
            let r = r.trim_ascii_start();
            if r.starts_with(b"BEGIN") {
                self.push_voce(Voce::InCorso);
            } else if r.starts_with(b"END") {
                self.squilla = false;
                self.push_voce(Voce::Fine);
            }
        } else if riga == b"NO CARRIER" || riga == b"BUSY" || riga == b"NO ANSWER" {
            self.squilla = false;
            self.push_voce(Voce::Fine);
        } else if riga.starts_with(b"+CMGS: ") && self.sms_attesa {
            self.sms_attesa = false;
            self.push_voce(Voce::SmsInviato);
        } else if (riga == b"ERROR" || riga.starts_with(b"+CMS ERROR")) && (self.sms_attesa || self.sms_out.is_some()) {
            self.sms_attesa = false;
            self.sms_out = None;
            self.push_voce(Voce::SmsFallito);
        } else if let Some(r) = riga.strip_prefix(b"+CGPSINFO: ") {
            if let Some(f) = cgpsinfo(r) {
                self.push_voce(Voce::Posizione(f));
            }
        } else if let Some(r) = riga.strip_prefix(b"+COPS: (") {
            // (stato,"nome lungo","nome corto","22201",tecnologia),(...),,(modi),(formati)
            for g in r.split(|&c| c == b'(') {
                let mut f = g.split(|&c| c == b',');
                let stato = f.next().and_then(|x| x.first()).map(|c| c.wrapping_sub(b'0'));
                let nome = f.next().unwrap_or(&[]);
                let _corto = f.next();
                let codice = f.next().unwrap_or(&[]);
                let tec = f.next().and_then(|x| x.first()).map(|c| c.wrapping_sub(b'0'));
                if let (Some(stato @ 0..=3), Some(tec @ 0..=9), Some(b'"')) = (stato, tec, nome.first()) {
                    let (nome, codice) = (Testo::da(tra_virgolette(nome)), Testo::da(tra_virgolette(codice)));
                    self.push_voce(Voce::Operatore { nome, codice, stato, tecnologia: tec });
                }
            }
        } else if let Some(r) = riga.strip_prefix(b"+CMT: ") {
            self.sms_da = Some(Testo::da(tra_virgolette(r)));
        } else if riga == b"OK" {
            match self.power_cmd.take() {
                Some(CMD_ON) => {
                    // Modulo acceso: notifiche di registrazione, numero chiamante, SMS di testo
                    // consegnati subito (+CMT), fine chiamata con AT+CHUP.
                    self.push_frame(EV_POWER_ON, 0);
                    let _ = self.port.write(b"AT+CREG=1;+CLIP=1;+CMGF=1;+CNMI=1,2,0,0,0\r");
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
        if self.dati == 3 {
            return; // La porta appartiene al PPP.
        }
        let mut tmp = [0u8; 32];
        loop {
            let n = self.port.read(&mut tmp);
            if n == 0 || self.out_len + 2 > OUT {
                break;
            }
            for &b in &tmp[..n] {
                if self.len == 1 && b == b' ' && self.line[0] == b'>' && self.sms_out.is_some() {
                    // Prompt dell'SMS: testo e Ctrl-Z.
                    if let Some(t) = self.sms_out.take() {
                        let _ = self.port.write(t.as_bytes());
                        let _ = self.port.write(&[0x1A]);
                        self.sms_attesa = true;
                    }
                    self.len = 0;
                } else if b == b'\n' {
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
