//! 802.11 sopra la scheda, uguale per ogni chip: reti trovate (beacon e risposte alle sonde), frame
//! di gestione (sonda, autenticazione, associazione, deautenticazione) e il collegamento completo
//! `Link`: aperta, WPA2-Personal (4-way) o WPA3-Personal (SAE, poi 4-way). Sans-io: il driver passa
//! i frame ricevuti e trasmette quelli preparati qui.
use crate::ht::{self, Air, Caps, Plan};
use crate::sae::{self, Sae};
use crate::wpa::{self, Akm, Gtk, Install, Supplicant};

pub type Mac = [u8; 6];
pub const BROADCAST: Mac = [0xff; 6];

/// Sicurezza annunciata da una rete.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Security {
    Open,
    Wpa2,
    Wpa3,
    /// WEP, WPA1, 802.1X aziendale: non supportati.
    Other,
}

/// Una rete trovata.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bss {
    pub bssid: Mac,
    ssid: [u8; 32],
    ssid_len: u8,
    pub channel: u8,
    pub security: Security,
    /// Segnale in dBm (dal driver).
    pub rssi: i8,
    /// Oltre 802.11g, se l'AP lo offre.
    pub air: Air,
}

impl Bss {
    pub fn ssid(&self) -> &[u8] {
        &self.ssid[..self.ssid_len as usize]
    }
}

/// Elementi informativi (tipo, contenuto).
fn ies(mut b: &[u8]) -> impl Iterator<Item = (u8, &[u8])> {
    core::iter::from_fn(move || {
        let (&id, &len) = (b.first()?, b.get(1)?);
        let v = b.get(2..2 + len as usize)?;
        b = &b[2 + len as usize..];
        Some((id, v))
    })
}

fn rsn_security(rsn: &[u8]) -> Security {
    // versione 2, gruppo 4, coppie (2 + 4n), AKM (2 + 4m)
    let Some(&[pc, _]) = rsn.get(6..8).map(|s| <&[u8; 2]>::try_from(s).unwrap()) else { return Security::Other };
    let a = 8 + 4 * pc as usize;
    let Some(&[ac, _]) = rsn.get(a..a + 2).map(|s| <&[u8; 2]>::try_from(s).unwrap()) else { return Security::Other };
    let akms = (0..ac as usize).filter_map(|i| rsn.get(a + 2 + 4 * i..a + 6 + 4 * i));
    let (mut psk, mut sae) = (false, false);
    for s in akms {
        psk |= s == [0, 0x0f, 0xac, 2];
        sae |= s == [0, 0x0f, 0xac, 8];
    }
    if sae { Security::Wpa3 } else if psk { Security::Wpa2 } else { Security::Other }
}

/// Beacon o risposta a una sonda → rete. `rssi` dal driver.
pub fn parse_bss(f: &[u8], rssi: i8) -> Option<Bss> {
    parse_bss_on(f, rssi, 0)
}

/// Come `parse_bss`, sul canale `heard` dove la radio l'ha sentita: a 5 GHz il beacon di solito non lo dice.
pub fn parse_bss_on(f: &[u8], rssi: i8, heard: u8) -> Option<Bss> {
    if f.len() < 36 || f[0] & 0x0c != 0 || !matches!(f[0] >> 4, 5 | 8) {
        return None;
    }
    let mut b = Bss { bssid: f[16..22].try_into().ok()?, ssid: [0; 32], ssid_len: 0, channel: 0, security: Security::Open, rssi, air: Air::default() };
    if u16::from_le_bytes([f[34], f[35]]) & 0x10 != 0 {
        b.security = Security::Other; // privacy senza RSN: WEP o WPA1
    }
    for (id, v) in ies(&f[36..]) {
        match id {
            0 if v.len() <= 32 => {
                b.ssid[..v.len()].copy_from_slice(v);
                b.ssid_len = v.len() as u8;
            }
            3 if v.len() == 1 => b.channel = v[0],
            48 => b.security = rsn_security(v),
            _ => {}
        }
    }
    if b.channel == 0 || heard > 14 {
        b.channel = heard;
    }
    b.air = Air::parse(b.channel, ies(&f[36..]));
    Some(b)
}

/// Reti trovate, la più forte prima; al massimo `N`.
#[derive(Clone)]
pub struct Scan<const N: usize> {
    list: [Option<Bss>; N],
}

impl<const N: usize> Default for Scan<N> {
    fn default() -> Self {
        Scan { list: [None; N] }
    }
}

impl<const N: usize> Scan<N> {
    /// Aggiunge o aggiorna (stesso BSSID). Piena: sostituisce la più debole se questa è più forte.
    pub fn add(&mut self, b: Bss) {
        let slot = self.list.iter().position(|x| x.is_some_and(|x| x.bssid == b.bssid)).or_else(|| self.list.iter().position(Option::is_none));
        match slot {
            Some(i) => self.list[i] = Some(b),
            None => {
                if let Some(w) = self.list.iter_mut().min_by_key(|x| x.map_or(i8::MIN, |x| x.rssi)).filter(|w| w.is_some_and(|w| w.rssi < b.rssi)) {
                    *w = Some(b);
                }
            }
        }
        self.list.sort_unstable_by_key(|x| core::cmp::Reverse(x.map_or(i16::MIN, |x| x.rssi as i16)));
    }
    pub fn iter(&self) -> impl Iterator<Item = &Bss> {
        self.list.iter().flatten()
    }
}

/// Intestazione di gestione (tipo 0) con `sub`tipo, verso `da`.
fn mgmt(out: &mut [u8], sub: u8, own: Mac, da: Mac, bssid: Mac, seq: u16) -> usize {
    out[..24].fill(0);
    out[0] = sub << 4;
    out[4..10].copy_from_slice(&da);
    out[10..16].copy_from_slice(&own);
    out[16..22].copy_from_slice(&bssid);
    out[22..24].copy_from_slice(&(seq << 4).to_le_bytes());
    24
}

fn put(out: &mut [u8], at: usize, b: &[u8]) -> Option<usize> {
    out.get_mut(at..at + b.len())?.copy_from_slice(b);
    Some(at + b.len())
}

/// Velocità annunciate a 2,4 GHz (1, 2, 5.5, 11, 6, 9, 12, 18 Mbit/s) e, nell'elemento esteso,
/// 24, 36, 48 e 54.
const RATES: [u8; 10] = [1, 8, 0x82, 0x84, 0x8b, 0x96, 0x0c, 0x12, 0x18, 0x24];
const RATES_EXT: [u8; 6] = [50, 4, 0x30, 0x48, 0x60, 0x6c];
/// A 5 GHz niente CCK: 6, 12 e 24 di base, poi 9, 18, 36, 48, 54.
const RATES_5: [u8; 10] = [1, 8, 0x8c, 0x12, 0x98, 0x24, 0xb0, 0x48, 0x60, 0x6c];

/// Elementi delle velocità per il canale dato.
fn put_rates(out: &mut [u8], n: usize, channel: u8) -> Option<usize> {
    if channel > 14 {
        return put(out, n, &RATES_5);
    }
    let n = put(out, n, &RATES)?;
    put(out, n, &RATES_EXT)
}

/// Sonda: tutte le reti (`ssid` vuoto) o una per nome.
pub fn probe_request(out: &mut [u8], own: Mac, ssid: &[u8], seq: u16) -> Option<usize> {
    let n = mgmt(out, 4, own, BROADCAST, BROADCAST, seq);
    let n = put(out, n, &[0, ssid.len() as u8])?;
    let n = put(out, n, ssid)?;
    put(out, n, &RATES)
}

/// Autenticazione: `alg` 0 aperta, 3 SAE; `body` dopo i campi fissi.
pub fn auth(out: &mut [u8], own: Mac, bssid: Mac, alg: u16, seq_no: u16, body: &[u8], seq: u16) -> Option<usize> {
    let n = mgmt(out, 11, own, bssid, bssid, seq);
    let n = put(out, n, &alg.to_le_bytes())?;
    let n = put(out, n, &seq_no.to_le_bytes())?;
    let n = put(out, n, &[0, 0])?;
    put(out, n, body)
}

/// Richiesta di associazione; `rsn` vuoto per una rete aperta. Le velocità dipendono dal canale.
pub fn assoc_request(out: &mut [u8], own: Mac, bssid: Mac, ssid: &[u8], channel: u8, rsn: &[u8], seq: u16) -> Option<usize> {
    let n = mgmt(out, 0, own, bssid, bssid, seq);
    let cap: u16 = if rsn.is_empty() { 0x0001 } else { 0x0011 }; // ESS, privacy
    let n = put(out, n, &cap.to_le_bytes())?;
    let n = put(out, n, &10u16.to_le_bytes())?; // intervallo di ascolto
    let n = put(out, n, &[0, ssid.len() as u8])?;
    let n = put(out, n, ssid)?;
    let n = put_rates(out, n, channel)?;
    put(out, n, rsn)
}

/// Deautenticazione (motivo 3: il client se ne va).
pub fn deauth(out: &mut [u8], own: Mac, bssid: Mac, seq: u16) -> usize {
    let n = mgmt(out, 12, own, bssid, bssid, seq);
    out[n..n + 2].copy_from_slice(&3u16.to_le_bytes());
    n + 2
}

const SNAP_EAPOL: [u8; 8] = [0xaa, 0xaa, 3, 0, 0, 0, 0x88, 0x8e];

/// Frame dati verso l'AP con un EAPOL dentro.
fn eapol_out(out: &mut [u8], own: Mac, bssid: Mac, eapol: &[u8], seq: u16) -> Option<usize> {
    let n = mgmt(out, 0, own, bssid, bssid, seq);
    out[0] = 0x08; // dati
    out[1] = 0x01; // verso il sistema di distribuzione
    let n = put(out, n, &SNAP_EAPOL)?;
    put(out, n, eapol)
}

/// EAPOL dentro un frame dati dall'AP, se c'è.
fn eapol_in(f: &[u8]) -> Option<&[u8]> {
    (f.len() > 32 && f[0] == 0x08 && f[1] & 3 == 2 && f[24..32] == SNAP_EAPOL).then(|| &f[32..])
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fail {
    /// L'AP ha rifiutato autenticazione o associazione (codice di stato 802.11).
    Refused(u16),
    /// Password sbagliata (MIC o conferma SAE non valida).
    Password,
    Unsupported,
}

/// Esito di un passo del collegamento.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    Nothing,
    /// Trasmettere i primi `n` byte del buffer d'uscita.
    Send(usize),
    /// Collegato: chiave di coppia (vuota se aperta) e di gruppo; prima trasmettere `send` byte.
    Up { send: usize, tk: Option<[u8; 16]>, gtk: Option<Gtk> },
    /// Chiave di gruppo nuova, dopo aver trasmesso `send` byte.
    Group { send: usize, gtk: Gtk },
    Down(Fail),
}

enum State {
    Auth,
    Sae(Sae),
    Assoc,
    /// Chiavi: resta anche dopo, per i rinnovi della chiave di gruppo.
    Keys(Supplicant),
    /// Rete aperta collegata.
    Open,
}

/// Collegamento a una rete, dal primo frame alle chiavi installate.
pub struct Link {
    own: Mac,
    bss: Bss,
    pmk: Option<[u8; 32]>,
    snonce: [u8; 32],
    seq: u16,
    /// Numero di associazione dato dall'AP.
    aid: u16,
    /// 802.11n o ac: cosa si usa con l'AP e cosa sa fare la scheda.
    fast: Option<(Plan, Caps)>,
    state: State,
}

impl Link {
    /// Comincia: prepara il primo frame in `out`. `rnd`: 96 byte casuali (SNonce e SAE).
    pub fn start(bss: Bss, own: Mac, password: &[u8], rnd: [u8; 96], out: &mut [u8]) -> Result<(Link, Step), Fail> {
        let snonce = rnd[..32].try_into().unwrap();
        let mut l = Link { own, bss, pmk: None, snonce, seq: 0, aid: 0, fast: None, state: State::Auth };
        let n = match bss.security {
            Security::Open => auth(out, own, bss.bssid, 0, 1, &[], l.next()),
            Security::Wpa2 => {
                l.pmk = Some(wpa::pmk(password, bss.ssid()));
                auth(out, own, bss.bssid, 0, 1, &[], l.next())
            }
            Security::Wpa3 => {
                let pwe = sae::pwe_hnp(password, own, bss.bssid).ok_or(Fail::Password)?;
                let s = Sae::new(pwe, own, bss.bssid, false, rnd[32..64].try_into().unwrap(), rnd[64..].try_into().unwrap()).ok_or(Fail::Unsupported)?;
                let mut body = [0u8; 128];
                let k = s.commit(&[], &mut body).map_err(|_| Fail::Unsupported)?;
                l.state = State::Sae(s);
                auth(out, own, bss.bssid, 3, 1, &body[..k], l.next())
            }
            Security::Other => return Err(Fail::Unsupported),
        };
        Ok((l, Step::Send(n.ok_or(Fail::Unsupported)?)))
    }

    /// Chiede 802.11n o ac nell'associazione. Va detto prima della risposta dell'AP all'autenticazione.
    pub fn fast(&mut self, plan: Plan, caps: Caps) {
        self.fast = Some((plan, caps));
    }

    /// Numero di sequenza della prossima trama.
    pub(crate) fn next(&mut self) -> u16 {
        self.seq = (self.seq + 1) & 0xfff;
        self.seq
    }

    /// Rete e numero di associazione (validi dopo la risposta dell'AP).
    pub fn bss(&self) -> (Bss, u16) {
        (self.bss, self.aid)
    }

    pub fn own(&self) -> Mac {
        self.own
    }

    pub fn up(&self) -> bool {
        match &self.state {
            State::Open => true,
            State::Keys(s) => s.established(),
            _ => false,
        }
    }

    /// L'AP ci ha accettati e mancano le chiavi: se qui tace, di solito è la password.
    pub fn keying(&self) -> bool {
        matches!(&self.state, State::Keys(s) if !s.established())
    }

    fn rsn(&self) -> &'static [u8] {
        match self.bss.security {
            Security::Wpa2 => &wpa::RSN_IE,
            Security::Wpa3 => &wpa::RSN_IE_SAE,
            _ => &[],
        }
    }

    fn assoc(&mut self, out: &mut [u8]) -> Step {
        self.state = State::Assoc;
        let (own, b, rsn, seq) = (self.own, self.bss, self.rsn(), self.next());
        let Some(n) = assoc_request(out, own, b.bssid, b.ssid(), b.channel, rsn, seq) else { return Step::Down(Fail::Unsupported) };
        let more = self.fast.map_or(Some(0), |(p, c)| ht::elements(&p, &c, &mut out[n..]));
        more.map_or(Step::Down(Fail::Unsupported), |m| Step::Send(n + m))
    }

    /// Un frame ricevuto dalla scheda. Quelli di altre reti si ignorano.
    pub fn receive(&mut self, f: &[u8], out: &mut [u8]) -> Step {
        if f.len() < 24 || f[10..16] != self.bss.bssid || f[4..10] != self.own {
            return Step::Nothing;
        }
        let (ty, sub) = (f[0] >> 2 & 3, f[0] >> 4);
        let fixed = |i: usize| f.get(24 + i..26 + i).map_or(0xffff, |b| u16::from_le_bytes([b[0], b[1]]));
        match (&mut self.state, ty, sub) {
            // Un AP che non riconosce la firma tace, poi ci stacca: la password è sbagliata.
            (State::Keys(s), 0, 12 | 10) if !s.established() => Step::Down(Fail::Password),
            (_, 0, 12) | (_, 0, 10) => Step::Down(Fail::Refused(fixed(0))),
            (State::Auth, 0, 11) if fixed(0) == 0 && fixed(2) == 2 => match fixed(4) {
                0 => self.assoc(out),
                s => Step::Down(Fail::Refused(s)),
            },
            (State::Sae(s), 0, 11) if fixed(0) == 3 => {
                let Some((seq_no, status, body)) = sae::parse_auth(&f[24..]) else { return Step::Nothing };
                if status != 0 {
                    return Step::Down(Fail::Refused(status));
                }
                match seq_no {
                    1 => {
                        if s.process_commit(body).is_err() {
                            return Step::Down(Fail::Password);
                        }
                        let Ok(c) = s.confirm() else { return Step::Down(Fail::Password) };
                        let (own, bssid, seq) = (self.own, self.bss.bssid, self.next());
                        auth(out, own, bssid, 3, 2, &c, seq).map_or(Step::Down(Fail::Unsupported), Step::Send)
                    }
                    2 => match s.check_confirm(body) {
                        Ok(pmk) => {
                            self.pmk = Some(pmk);
                            self.assoc(out)
                        }
                        Err(_) => Step::Down(Fail::Password),
                    },
                    _ => Step::Nothing,
                }
            }
            (State::Assoc, 0, 1) => {
                self.aid = fixed(4) & 0x3fff;
                match fixed(2) {
                    0 => match self.pmk {
                        None => {
                            self.state = State::Open;
                            Step::Up { send: 0, tk: None, gtk: None }
                        }
                        Some(pmk) => {
                            let akm = if self.bss.security == Security::Wpa3 { Akm::Sae } else { Akm::Psk };
                            self.state = State::Keys(Supplicant::with_akm(akm, pmk, self.own, self.bss.bssid, self.snonce));
                            Step::Nothing
                        }
                    },
                    s => Step::Down(Fail::Refused(s)),
                }
            }
            (State::Keys(sup), 2, _) => {
                let Some(e) = eapol_in(f) else { return Step::Nothing };
                let mut reply = [0u8; 256];
                let r = sup.receive(e, &mut reply);
                let seq = self.next();
                let (own, bssid) = (self.own, self.bss.bssid);
                let mut send = |n: usize| eapol_out(out, own, bssid, &reply[..n], seq).unwrap_or(0);
                match r {
                    Ok(Install::Reply(n)) => Step::Send(send(n)),
                    Ok(Install::Keys { reply: n, tk, gtk, .. }) => {
                        let s = send(n);
                        Step::Up { send: s, tk: Some(tk), gtk: Some(gtk) }
                    }
                    Ok(Install::Group { reply: n, gtk, .. }) => Step::Group { send: send(n), gtk },
                    Err(wpa::WpaError::Mic) => Step::Down(Fail::Password),
                    Err(_) => Step::Nothing,
                }
            }
            _ => Step::Nothing,
        }
    }
}
