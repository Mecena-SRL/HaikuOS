//! Bluetooth sans-io: HCI su USB (Core spec 5.x, vol. 4). Comandi, eventi, avvio del controller
//! (`Init`) e ricerca dei dispositivi vicini, classici (inquiry estesa) e LE (annunci).
//! Nessun accesso all'hardware: il driver USB manda i byte e passa quelli ricevuti.
//! Su USB: comandi con richiesta di controllo (`USB_CMD`), eventi dalla pipe interrupt IN,
//! dati ACL sulle pipe bulk. Sopra: `host` (collegamenti, ingressi LE), `smp` (abbinamento LE), `classic` (cuffie,
//! casse, tastiere, mouse e gamepad classici: L2CAP, SDP, A2DP, AVRCP, HID), `input` (rapporti HID).
#![cfg_attr(not(test), no_std)]
extern crate alloc;

mod classic;
pub mod host;
pub mod input;
mod sdp;
pub mod smp;
pub mod vendor;
mod voice;

/// Classe, sottoclasse e protocollo USB di un controller Bluetooth.
pub const USB_CLASS: (u8, u8, u8) = (0xE0, 0x01, 0x01);
/// Comando HCI su USB: `bmRequestType` e `bRequest` (classe, interfaccia 0).
pub const USB_CMD: (u8, u8) = (0x20, 0x00);

/// Codici dei comandi (OGF << 10 | OCF).
pub mod op {
    pub const INQUIRY: u16 = 0x0401;
    pub const INQUIRY_CANCEL: u16 = 0x0402;
    pub const CREATE_CONNECTION: u16 = 0x0405;
    pub const DISCONNECT: u16 = 0x0406;
    pub const CREATE_CONNECTION_CANCEL: u16 = 0x0408;
    pub const ACCEPT_CONNECTION: u16 = 0x0409;
    pub const REJECT_CONNECTION: u16 = 0x040A;
    pub const LINK_KEY_REPLY: u16 = 0x040B;
    pub const LINK_KEY_NONE: u16 = 0x040C;
    pub const PIN_REPLY: u16 = 0x040D;
    pub const PIN_NONE: u16 = 0x040E;
    pub const AUTHENTICATE: u16 = 0x0411;
    pub const ENCRYPT: u16 = 0x0413;
    pub const REMOTE_NAME: u16 = 0x0419;
    pub const SETUP_SYNC: u16 = 0x0428;
    pub const REJECT_SYNC: u16 = 0x042A;
    pub const IO_REPLY: u16 = 0x042B;
    pub const CONFIRM: u16 = 0x042C;
    pub const CONFIRM_NONE: u16 = 0x042D;
    pub const PASSKEY_NONE: u16 = 0x042F;
    pub const IO_NONE: u16 = 0x0434;
    pub const LINK_POLICY: u16 = 0x080F;
    pub const SET_EVENT_MASK: u16 = 0x0C01;
    pub const RESET: u16 = 0x0C03;
    pub const WRITE_LOCAL_NAME: u16 = 0x0C13;
    pub const WRITE_SCAN_ENABLE: u16 = 0x0C1A;
    pub const WRITE_CLASS: u16 = 0x0C24;
    pub const WRITE_INQUIRY_MODE: u16 = 0x0C45;
    pub const WRITE_SIMPLE_PAIRING: u16 = 0x0C56;
    pub const WRITE_SECURE_CONNECTIONS: u16 = 0x0C7A;
    pub const READ_LOCAL_VERSION: u16 = 0x1001;
    pub const READ_BUFFER_SIZE: u16 = 0x1005;
    pub const READ_BD_ADDR: u16 = 0x1009;
    pub const READ_KEY_SIZE: u16 = 0x1408;
    pub const LE_SET_EVENT_MASK: u16 = 0x2001;
    pub const LE_READ_BUFFER_SIZE: u16 = 0x2002;
    pub const LE_SET_SCAN_PARAMS: u16 = 0x200B;
    pub const LE_SET_SCAN_ENABLE: u16 = 0x200C;
    pub const LE_CREATE_CONNECTION: u16 = 0x200D;
    pub const LE_CREATE_CANCEL: u16 = 0x200E;
    pub const LE_CONNECTION_UPDATE: u16 = 0x2013;
    pub const LE_START_ENCRYPTION: u16 = 0x2019;
}

/// Pacchetto di comando: codice (little endian), lunghezza, parametri. Byte scritti.
pub fn command(out: &mut [u8], op: u16, params: &[u8]) -> Option<usize> {
    let n = 3 + params.len();
    let o = out.get_mut(..n)?;
    o[..2].copy_from_slice(&op.to_le_bytes());
    o[2] = u8::try_from(params.len()).ok()?;
    o[3..].copy_from_slice(params);
    Some(n)
}

/// Dispositivo trovato: indirizzo (come in aria, little endian), LE o classico, potenza, dati
/// (EIR o annuncio LE: campi lunghezza-tipo-valore, vedi `name`).
#[derive(Debug, PartialEq, Eq)]
pub struct Found<'a> {
    pub addr: [u8; 6],
    pub le: bool,
    /// LE: tipo d'indirizzo (0 pubblico, 1 casuale) e d'annuncio (0 e 1 ci si può collegare, 4 risposta).
    pub kind: u8,
    pub adv: u8,
    pub rssi: i8,
    /// Classico: che cos'è (servizi, categoria, tipo).
    pub class: u32,
    pub data: &'a [u8],
}

#[derive(Debug, PartialEq, Eq)]
pub enum Event<'a> {
    /// Comando finito: stato e parametri di ritorno dopo lo stato.
    Complete { op: u16, status: u8, ret: &'a [u8] },
    /// Comando accettato (o rifiutato) e in corso.
    Status { op: u16, status: u8 },
    InquiryComplete(u8),
    /// Risultato d'inquiry esteso (un dispositivo classico), e quelli di chi non dice il nome: leggerli con
    /// `inquiry_results`.
    Extended(Found<'a>),
    Results(&'a [u8]),
    /// Il nome di un classico, chiesto con `REMOTE_NAME`.
    Name { addr: [u8; 6], name: &'a [u8] },
    /// Un classico chiede di collegarsi, o di aprire lui la voce; collegamento classico fatto, o no; e della voce.
    Call([u8; 6]),
    VoiceCall([u8; 6]),
    Connected { status: u8, handle: u16, addr: [u8; 6] },
    Voice { status: u8, handle: u16, addr: [u8; 6] },
    /// Chiavi e abbinamento classici: codice dell'evento, chi, il resto.
    Secure { code: u8, addr: [u8; 6], data: &'a [u8] },
    Authenticated { status: u8, handle: u16 },
    /// Annunci LE: leggerli con `le_reports`.
    LeAdvertising(&'a [u8]),
    /// Collegamento LE: stato, numero, tipo d'indirizzo e indirizzo dell'altro.
    LeConnected { status: u8, handle: u16, kind: u8, addr: [u8; 6] },
    Disconnected { handle: u16, reason: u8 },
    /// Cifratura: stato (0 = accesa).
    Encrypted { status: u8, handle: u16 },
    /// Pacchetti ACL usciti: coppie (numero, quanti).
    Sent(&'a [u8]),
    Other(u8),
}

/// Evento HCI: codice, lunghezza, parametri.
pub fn event(f: &[u8]) -> Option<Event<'_>> {
    let (&code, rest) = f.split_first()?;
    let (&len, p) = rest.split_first()?;
    let p = p.get(..len as usize)?;
    let u16at = |i: usize| Some(u16::from_le_bytes([*p.get(i)?, *p.get(i + 1)?]));
    Some(match code {
        0x0E => Event::Complete { op: u16at(1)?, status: *p.get(3).unwrap_or(&0), ret: p.get(4..).unwrap_or(&[]) },
        0x0F => Event::Status { op: u16at(2)?, status: *p.first()? },
        0x01 => Event::InquiryComplete(*p.first()?),
        // Un risultato, poi i suoi dati (EIR, 240).
        0x2F if p.len() >= 15 && p[0] == 1 => Event::Extended(result(&p[1..15], &p[15..])?),
        // I più vecchi: senza potenza, e la classe un posto più in là. Uno per evento, come fanno tutti.
        0x02 if p.len() >= 15 && p[0] == 1 => Event::Extended(Found { rssi: -70, class: u32::from_le_bytes([p[10], p[11], p[12], 0]), ..result(&p[1..15], &[])? }),
        0x22 => Event::Results(p.get(1..1 + 14 * *p.first()? as usize)?),
        0x07 => Event::Name { addr: p.get(1..7)?.try_into().ok()?, name: if p[0] == 0 { p[7..].split(|b| *b == 0).next()? } else { &[] } },
        0x04 if p.get(9) == Some(&1) => Event::Call(p[..6].try_into().ok()?),
        0x04 => Event::VoiceCall(p.get(..6)?.try_into().ok()?),
        0x2C if p.len() >= 9 => Event::Voice { status: p[0], handle: u16at(1)? & 0xFFF, addr: p[3..9].try_into().ok()? },
        0x03 if p.len() >= 10 && (p[9] == 1 || p[0] != 0) => Event::Connected { status: p[0], handle: u16at(1)? & 0xFFF, addr: p[3..9].try_into().ok()? },
        0x16..=0x18 | 0x31..=0x34 | 0x3B => Event::Secure { code, addr: p.get(..6)?.try_into().ok()?, data: &p[6..] },
        0x06 => Event::Authenticated { status: *p.first()?, handle: u16at(1)? & 0xFFF },
        0x05 if *p.first()? == 0 => Event::Disconnected { handle: u16at(1)? & 0xFFF, reason: *p.get(3)? },
        // Cifratura cambiata (anche v2) o chiave rinnovata: spenta vale come rifiutata.
        0x08 | 0x59 => Event::Encrypted { status: if p[0] == 0 && *p.get(3)? == 0 { 0xFF } else { p[0] }, handle: u16at(1)? & 0xFFF },
        0x30 => Event::Encrypted { status: *p.first()?, handle: u16at(1)? & 0xFFF },
        0x13 => Event::Sent(p.get(1..1 + 4 * *p.first()? as usize)?),
        0x3E if p.first() == Some(&0x01) => Event::LeConnected { status: *p.get(1)?, handle: u16at(2)? & 0xFFF, kind: *p.get(5)?, addr: p.get(6..12)?.try_into().ok()? },
        0x3E if p.first() == Some(&0x02) => Event::LeAdvertising(&p[1..]),
        c => Event::Other(c),
    })
}

/// Un classico trovato: indirizzo, come ascolta (2), classe (3), orologio (2), potenza.
fn result<'a>(p: &[u8], data: &'a [u8]) -> Option<Found<'a>> {
    Some(Found { addr: p[..6].try_into().ok()?, le: false, kind: 0, adv: 0, rssi: p[13] as i8, class: u32::from_le_bytes([p[8], p[9], p[10], 0]), data })
}

/// I dispositivi di un evento `Results`.
pub fn inquiry_results(b: &[u8]) -> impl Iterator<Item = Found<'_>> {
    b.chunks_exact(14).filter_map(|p| result(p, &[]))
}

/// Annunci di un evento `LeAdvertising`: per ognuno tipo, tipo d'indirizzo, indirizzo, dati, potenza.
pub fn le_reports(b: &[u8]) -> impl Iterator<Item = Found<'_>> {
    let n = b.first().copied().unwrap_or(0) as usize;
    let mut at = 1;
    (0..n).map_while(move |_| {
        let r = b.get(at..at + 9)?;
        let len = r[8] as usize;
        let data = b.get(at + 9..at + 9 + len)?;
        let rssi = *b.get(at + 9 + len)? as i8;
        at += 10 + len;
        Some(Found { addr: r[2..8].try_into().ok()?, le: true, kind: r[1], adv: r[0], rssi, class: 0, data })
    })
}

/// Il primo campo di tipo `t` nei dati EIR/annuncio.
pub fn field(mut d: &[u8], t: u8) -> Option<&[u8]> {
    while let [len, rest @ ..] = d {
        let len = *len as usize;
        if len == 0 || rest.len() < len {
            break;
        }
        if rest[0] == t {
            return Some(&rest[1..len]);
        }
        d = &rest[len..];
    }
    None
}

/// Nome del dispositivo dai dati EIR/annuncio (completo 0x09, altrimenti abbreviato 0x08).
pub fn name(d: &[u8]) -> Option<&[u8]> {
    field(d, 0x09).or_else(|| field(d, 0x08))
}

/// Inquiry classica per `units` × 1,28 s (accesso generale GIAC), risultati senza limite.
pub fn inquiry(out: &mut [u8], units: u8) -> Option<usize> {
    command(out, op::INQUIRY, &[0x33, 0x8B, 0x9E, units.clamp(1, 0x30), 0])
}

/// Ricerca LE attiva (10 ms ogni 10 ms): parametri, poi `le_scan_enable`.
pub fn le_scan_params(out: &mut [u8]) -> Option<usize> {
    command(out, op::LE_SET_SCAN_PARAMS, &[1, 0x10, 0, 0x10, 0, 0, 0])
}

/// Ricerca LE che ascolta e basta, un decimo del tempo (30 ms ogni 300): aspetta i dispositivi abbinati.
pub fn le_listen_params(out: &mut [u8]) -> Option<usize> {
    command(out, op::LE_SET_SCAN_PARAMS, &[0, 0xE0, 1, 0x30, 0, 0, 0])
}

pub fn le_scan_enable(out: &mut [u8], on: bool) -> Option<usize> {
    command(out, op::LE_SET_SCAN_ENABLE, &[on as u8, 1])
}

/// Passi dell'avvio: comando, parametri, facoltativo (un controller solo LE rifiuta l'inquiry).
const STEPS: [(u16, &[u8], bool); 13] = [
    (op::RESET, &[], false),
    (op::READ_LOCAL_VERSION, &[], false),
    (op::READ_BD_ADDR, &[], false),
    // Eventi base più LE meta (bit 61), come Linux.
    (op::SET_EVENT_MASK, &[0xFF, 0xFF, 0xFB, 0xFF, 0x07, 0xF8, 0xBF, 0x3D], false),
    // Risultati d'inquiry estesi (con nome).
    (op::WRITE_INQUIRY_MODE, &[2], true),
    // Classici: abbinamento col numero, chiavi più forti se le sa fare, chi siamo (un computer che suona), e chi si
    // collega può riposare o scambiare i ruoli. Il nome è di 248 byte: chi manda aggiunge gli zeri.
    (op::WRITE_SIMPLE_PAIRING, &[1], true),
    (op::WRITE_SECURE_CONNECTIONS, &[1], true),
    (op::WRITE_CLASS, &[0x04, 0x01, 0x28], true),
    (op::LINK_POLICY, &[5, 0], true),
    (op::WRITE_LOCAL_NAME, b"HaikuOS", true),
    // Annunci LE.
    (op::LE_SET_EVENT_MASK, &[0x1F, 0, 0, 0, 0, 0, 0, 0], true),
    // Quanto e quanti dati ACL tiene il controller; per LE può avere un posto suo.
    (op::READ_BUFFER_SIZE, &[], true),
    (op::LE_READ_BUFFER_SIZE, &[], true),
];

/// Il comando più lungo dell'avvio.
pub const CMD: usize = 3 + 248;

/// Avvio del controller: reset, versione, indirizzo, eventi. Un comando alla volta.
#[derive(Default)]
pub struct Init {
    step: usize,
    /// Versione HCI (9 = 5.0, 12 = 5.3) e produttore.
    pub version: u8,
    pub manufacturer: u16,
    pub addr: [u8; 6],
    /// Pacchetti ACL: byte di dati per uno, e quanti insieme. Se LE ha un posto suo è `le_acl`.
    pub acl: (u16, u16),
    pub le_acl: Option<(u16, u16)>,
    /// Sa parlare LE.
    pub le: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InitError {
    /// Il controller ha rifiutato un comando obbligatorio: (comando, stato).
    Refused(u16, u8),
    Malformed,
}

impl Init {
    /// Primo comando da mandare.
    pub fn start(&mut self, out: &mut [u8]) -> Option<usize> {
        self.step = 0;
        Self::send(0, out)
    }

    /// Il comando del passo `k`, se `out` lo contiene (basta `CMD`).
    fn send(k: usize, out: &mut [u8]) -> Option<usize> {
        let (op, p, _) = *STEPS.get(k)?;
        let n = command(out, op, p)?;
        if op != op::WRITE_LOCAL_NAME {
            return Some(n);
        }
        out.get_mut(n..CMD)?.fill(0);
        out[2] = (CMD - 3) as u8;
        Some(CMD)
    }

    /// Un evento ricevuto. Prossimo comando, se ce n'è uno; gli eventi d'altro tipo si ignorano.
    pub fn receive(&mut self, f: &[u8], out: &mut [u8]) -> Result<Option<usize>, InitError> {
        let Some((cmd, _, optional)) = STEPS.get(self.step).copied() else { return Ok(None) };
        let (status, ret) = match event(f).ok_or(InitError::Malformed)? {
            Event::Complete { op, status, ret } if op == cmd => (status, ret),
            Event::Status { op, status } if op == cmd && status != 0 => (status, &[][..]),
            _ => return Ok(None),
        };
        if status != 0 && !optional {
            return Err(InitError::Refused(cmd, status));
        }
        match cmd {
            op::READ_LOCAL_VERSION if ret.len() >= 6 => {
                self.version = ret[0];
                self.manufacturer = u16::from_le_bytes([ret[4], ret[5]]);
            }
            op::READ_BD_ADDR if ret.len() >= 6 => self.addr.copy_from_slice(&ret[..6]),
            op::READ_BUFFER_SIZE if status == 0 && ret.len() >= 7 => {
                self.acl = (u16::from_le_bytes([ret[0], ret[1]]), u16::from_le_bytes([ret[3], ret[4]]));
            }
            op::LE_READ_BUFFER_SIZE if status == 0 && ret.len() >= 3 => {
                self.le = true;
                if ret[0] | ret[1] != 0 && ret[2] != 0 {
                    self.le_acl = Some((u16::from_le_bytes([ret[0], ret[1]]), ret[2] as u16));
                }
            }
            op::READ_LOCAL_VERSION | op::READ_BD_ADDR => return Err(InitError::Malformed),
            _ => {}
        }
        self.step += 1;
        Ok(Self::send(self.step, out))
    }

    pub fn done(&self) -> bool {
        self.step == STEPS.len()
    }
}

/// Quanti pacchetti ACL può ancora prendere il controller, collegamento per collegamento. Tiene il conto chi
/// manda (vede passare ogni evento), senza chiedere memoria: può stare in un interrupt.
pub struct Flow {
    /// Posti liberi: dei classici, e di LE se ha i suoi.
    free: [u16; 2],
    split: bool,
    /// Collegamento, quale posto usa, pacchetti dentro.
    links: [Option<(u16, usize, u16)>; 16],
}

impl Flow {
    pub fn new(i: &Init) -> Flow {
        Flow { free: [i.acl.1.max(1), i.le_acl.map_or(0, |a| a.1)], split: i.le_acl.is_some(), links: [None; 16] }
    }

    /// Un evento appena arrivato. Vero se diceva solo dei pacchetti usciti: a nessun altro serve.
    pub fn event(&mut self, f: &[u8]) -> bool {
        let (new, le) = match event(f) {
            Some(Event::Sent(v)) => {
                for x in v.chunks_exact(4) {
                    let (h, n) = (u16::from_le_bytes([x[0], x[1]]) & 0xFFF, u16::from_le_bytes([x[2], x[3]]));
                    if let Some(l) = self.links.iter_mut().flatten().find(|l| l.0 == h) {
                        let n = n.min(l.2);
                        l.2 -= n;
                        self.free[l.1] += n;
                    }
                }
                return true;
            }
            // Ciò che aveva dentro un collegamento chiuso è andato.
            Some(Event::Disconnected { handle, .. }) => {
                if let Some(l) = self.links.iter_mut().find(|l| l.is_some_and(|l| l.0 == handle)).and_then(Option::take) {
                    self.free[l.1] += l.2;
                }
                return false;
            }
            Some(Event::Connected { status: 0, handle, .. }) => (handle, false),
            Some(Event::LeConnected { status: 0, handle, .. }) => (handle, true),
            _ => return false,
        };
        if let Some(l) = self.links.iter_mut().find(|l| l.is_none()) {
            *l = Some((new, (le && self.split) as usize, 0));
        }
        false
    }

    /// Si può mandare questo pacchetto? Se sì è contato. `None`: il suo collegamento non c'è più, va buttato.
    pub fn take(&mut self, packet: &[u8]) -> Option<bool> {
        let h = u16::from_le_bytes([*packet.first()?, *packet.get(1)?]) & 0xFFF;
        let l = self.links.iter_mut().flatten().find(|l| l.0 == h)?;
        let ok = self.free[l.1] > 0;
        (l.2, self.free[l.1]) = (l.2 + ok as u16, self.free[l.1] - ok as u16);
        Some(ok)
    }
}
