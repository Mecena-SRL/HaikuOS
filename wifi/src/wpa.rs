//! 4-way handshake e group handshake (IEEE 802.11 §12.7), lato client (supplicant) e AP.
//! - WPA2-Personal (AKM 2): PMK da PBKDF2, PTK con PRF-SHA1, MIC HMAC-SHA1 (descrittore versione 2).
//! - WPA3-Personal (AKM 8): PMK da SAE (`sae`), PTK con KDF-SHA256, MIC AES-128-CMAC (versione 0),
//!   protezione dei frame di gestione obbligatoria: chiave IGTK nel messaggio 3.
//!
//! Chiavi di gruppo sempre con AES key wrap.
use aes::Aes128;
use aes_kw::KekAes128;
use cmac::Cmac;
use hmac::{Hmac, Mac};
use sha1::Sha1;

type HmacSha1 = Hmac<Sha1>;

/// Elemento RSN che annunciamo: WPA2, gruppo CCMP, coppia CCMP, AKM PSK, nessuna capacità extra.
pub const RSN_IE: [u8; 22] = [0x30, 20, 1, 0, 0, 0x0f, 0xac, 4, 1, 0, 0, 0x0f, 0xac, 4, 1, 0, 0, 0x0f, 0xac, 2, 0, 0];
/// WPA3: AKM SAE, protezione dei frame di gestione richiesta (MFPR | MFPC).
pub const RSN_IE_SAE: [u8; 22] = [0x30, 20, 1, 0, 0, 0x0f, 0xac, 4, 1, 0, 0, 0x0f, 0xac, 4, 1, 0, 0, 0x0f, 0xac, 8, 0xc0, 0];

/// Metodo di autenticazione e gestione chiavi.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Akm {
    /// WPA2-Personal.
    Psk,
    /// WPA3-Personal.
    Sae,
}

impl Akm {
    fn version(self) -> u16 {
        match self {
            Akm::Psk => INFO_VERSION2,
            Akm::Sae => 0,
        }
    }
    pub fn rsn_ie(self) -> &'static [u8; 22] {
        match self {
            Akm::Psk => &RSN_IE,
            Akm::Sae => &RSN_IE_SAE,
        }
    }
}

const INFO_VERSION2: u16 = 2;
const INFO_PAIRWISE: u16 = 1 << 3;
const INFO_INSTALL: u16 = 1 << 6;
const INFO_ACK: u16 = 1 << 7;
const INFO_MIC: u16 = 1 << 8;
const INFO_SECURE: u16 = 1 << 9;
const INFO_ENCRYPTED: u16 = 1 << 12;

/// Lunghezza fissa di un frame EAPOL-Key prima dei dati chiave.
pub const HDR: usize = 99;
const MIC_AT: usize = 81;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WpaError {
    Malformed,
    /// MIC sbagliato: password errata o frame manomesso.
    Mic,
    /// Contatore di replay non crescente.
    Replay,
    /// Messaggio fuori sequenza.
    State,
    /// Dati chiave cifrati non decifrabili o senza chiave di gruppo.
    KeyData,
    Buffer,
}

/// PMK da password e nome della rete: PBKDF2-HMAC-SHA1, 4096 giri, 32 byte.
pub fn pmk(passphrase: &[u8], ssid: &[u8]) -> [u8; 32] {
    let mut out = [0u8; 32];
    pbkdf2::pbkdf2_hmac::<Sha1>(passphrase, ssid, 4096, &mut out);
    out
}

/// PRF-n di 802.11 (HMAC-SHA1): `out.len()` byte da chiave, etichetta e dati.
pub fn prf(key: &[u8], label: &[u8], data: &[u8], out: &mut [u8]) {
    for (i, chunk) in out.chunks_mut(20).enumerate() {
        let mut m = <HmacSha1 as Mac>::new_from_slice(key).expect("HMAC accetta ogni chiave");
        m.update(label);
        m.update(&[0]);
        m.update(data);
        m.update(&[i as u8]);
        let h = m.finalize().into_bytes();
        chunk.copy_from_slice(&h[..chunk.len()]);
    }
}

/// Chiavi di sessione: KCK (firma dei messaggi), KEK (cifra le chiavi), TK (cifra i dati).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ptk {
    pub kck: [u8; 16],
    pub kek: [u8; 16],
    pub tk: [u8; 16],
    pub akm: Akm,
}

/// PTK per WPA2 (AKM 2).
pub fn ptk(pmk: &[u8; 32], aa: [u8; 6], spa: [u8; 6], anonce: &[u8; 32], snonce: &[u8; 32]) -> Ptk {
    ptk_for(Akm::Psk, pmk, aa, spa, anonce, snonce)
}

pub fn ptk_for(akm: Akm, pmk: &[u8; 32], aa: [u8; 6], spa: [u8; 6], anonce: &[u8; 32], snonce: &[u8; 32]) -> Ptk {
    let mut d = [0u8; 76];
    let (a1, a2) = if aa < spa { (aa, spa) } else { (spa, aa) };
    let (n1, n2) = if anonce < snonce { (anonce, snonce) } else { (snonce, anonce) };
    d[..6].copy_from_slice(&a1);
    d[6..12].copy_from_slice(&a2);
    d[12..44].copy_from_slice(n1);
    d[44..].copy_from_slice(n2);
    let mut k = [0u8; 48];
    match akm {
        Akm::Psk => prf(pmk, b"Pairwise key expansion", &d, &mut k),
        Akm::Sae => crate::sae::kdf_sha256(pmk, b"Pairwise key expansion", &d, &mut k),
    }
    Ptk { kck: k[..16].try_into().unwrap(), kek: k[16..32].try_into().unwrap(), tk: k[32..].try_into().unwrap(), akm }
}

fn mic(akm: Akm, kck: &[u8; 16], frame: &[u8]) -> [u8; 16] {
    match akm {
        Akm::Psk => {
            let mut m = <HmacSha1 as Mac>::new_from_slice(kck).expect("chiave da 16 byte");
            m.update(frame);
            m.finalize().into_bytes()[..16].try_into().unwrap()
        }
        Akm::Sae => {
            let mut m = <Cmac<Aes128> as Mac>::new_from_slice(kck).expect("chiave da 16 byte");
            m.update(frame);
            m.finalize().into_bytes().into()
        }
    }
}

/// Vista su un frame EAPOL-Key (intestazione EAPOL compresa).
pub struct Key<'a>(pub &'a [u8]);

impl<'a> Key<'a> {
    pub fn parse(f: &'a [u8]) -> Result<Key<'a>, WpaError> {
        if f.len() < HDR || f[1] != 3 || f[4] != 2 {
            return Err(WpaError::Malformed);
        }
        let body = u16::from_be_bytes([f[2], f[3]]) as usize;
        let k = Key(f);
        if 4 + body > f.len() || HDR + k.data_len() > 4 + body {
            return Err(WpaError::Malformed);
        }
        Ok(Key(&f[..4 + body]))
    }
    pub fn info(&self) -> u16 {
        u16::from_be_bytes([self.0[5], self.0[6]])
    }
    pub fn replay(&self) -> u64 {
        u64::from_be_bytes(self.0[9..17].try_into().unwrap())
    }
    pub fn nonce(&self) -> [u8; 32] {
        self.0[17..49].try_into().unwrap()
    }
    /// Contatore della chiave di gruppo.
    fn rsc(&self) -> u64 {
        let mut b = [0u8; 8];
        b[..6].copy_from_slice(&self.0[65..71]);
        u64::from_le_bytes(b)
    }
    fn data_len(&self) -> usize {
        u16::from_be_bytes([self.0[97], self.0[98]]) as usize
    }
    pub fn data(&self) -> &[u8] {
        &self.0[HDR..HDR + self.data_len()]
    }
    fn mic_ok(&self, p: &Ptk) -> bool {
        let mut buf = [0u8; 512];
        let f = self.0;
        if f.len() > buf.len() {
            return false;
        }
        buf[..f.len()].copy_from_slice(f);
        buf[MIC_AT..MIC_AT + 16].fill(0);
        // Confronto in tempo costante.
        mic(p.akm, &p.kck, &buf[..f.len()]).iter().zip(&f[MIC_AT..MIC_AT + 16]).fold(0, |a, (x, y)| a | (x ^ y)) == 0
    }
}

/// Scrive un frame EAPOL-Key in `out` e lo firma con `kck`. Ritorna la lunghezza.
fn build(out: &mut [u8], info: u16, replay: u64, nonce: &[u8; 32], rsc: u64, data: &[u8], p: &Ptk) -> Result<usize, WpaError> {
    let info = info | p.akm.version();
    let n = HDR + data.len();
    if out.len() < n {
        return Err(WpaError::Buffer);
    }
    let f = &mut out[..n];
    f.fill(0);
    f[0] = 2; // 802.1X-2004
    f[1] = 3;
    f[2..4].copy_from_slice(&((n - 4) as u16).to_be_bytes());
    f[4] = 2;
    f[5..7].copy_from_slice(&info.to_be_bytes());
    f[9..17].copy_from_slice(&replay.to_be_bytes());
    f[17..49].copy_from_slice(nonce);
    f[65..71].copy_from_slice(&rsc.to_le_bytes()[..6]);
    f[97..99].copy_from_slice(&(data.len() as u16).to_be_bytes());
    f[HDR..].copy_from_slice(data);
    let m = mic(p.akm, &p.kck, f);
    f[MIC_AT..MIC_AT + 16].copy_from_slice(&m);
    Ok(n)
}

/// Chiave di gruppo (broadcast e multicast).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gtk {
    pub id: u8,
    pub key: [u8; 16],
    /// Ultimo numero di pacchetto già usato dall'AP con questa chiave (contro il replay).
    pub rsc: u64,
}

/// Chiave di integrità dei frame di gestione broadcast (BIP-CMAC-128, WPA3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Igtk {
    pub id: u16,
    /// Numero di pacchetto iniziale (contro il replay).
    pub ipn: u64,
    pub key: [u8; 16],
}

/// Cerca il KDE con selettore `kind` (00-0f-ac-kind) nei dati chiave decifrati.
fn find_kde(d: &[u8], kind: u8) -> Option<&[u8]> {
    let mut i = 0;
    while i + 2 <= d.len() {
        let (t, l) = (d[i], d[i + 1] as usize);
        if t == 0xdd && l == 0 {
            break; // riempimento
        }
        let v = d.get(i + 2..i + 2 + l)?;
        if t == 0xdd && l >= 4 && v[..4] == [0x00, 0x0f, 0xac, kind] {
            return Some(&v[4..]);
        }
        i += 2 + l;
    }
    None
}

fn find_gtk(d: &[u8], rsc: u64) -> Option<Gtk> {
    let v = find_kde(d, 1).filter(|v| v.len() >= 2 + 16)?;
    Some(Gtk { id: v[0] & 3, key: v[2..18].try_into().ok()?, rsc })
}

fn find_igtk(d: &[u8]) -> Option<Igtk> {
    let v = find_kde(d, 9).filter(|v| v.len() >= 2 + 6 + 16)?;
    let mut ipn = [0u8; 8];
    ipn[..6].copy_from_slice(&v[2..8]);
    Some(Igtk { id: u16::from_le_bytes([v[0], v[1]]), ipn: u64::from_le_bytes(ipn), key: v[8..24].try_into().ok()? })
}

/// Cosa installare dopo un messaggio.
#[derive(Debug, PartialEq, Eq)]
pub enum Install {
    /// Da mandare all'access point, nessuna chiave nuova.
    Reply(usize),
    /// Handshake completo: risposta, chiave di coppia e di gruppo.
    /// Con WPA3 c'è anche la chiave IGTK (obbligatoria: senza, il messaggio 3 è rifiutato).
    Keys { reply: usize, tk: [u8; 16], gtk: Gtk, igtk: Option<Igtk> },
    /// Nuova chiave di gruppo.
    Group { reply: usize, gtk: Gtk, igtk: Option<Igtk> },
}

/// Il client di una rete WPA2 o WPA3-Personal.
pub struct Supplicant {
    pub akm: Akm,
    pub pmk: [u8; 32],
    pub own: [u8; 6],
    pub ap: [u8; 6],
    snonce: [u8; 32],
    anonce: Option<[u8; 32]>,
    ptk: Option<Ptk>,
    replay: Option<u64>,
    done: bool,
}

impl Supplicant {
    /// WPA2. `snonce`: 32 byte casuali dal generatore del sistema.
    pub fn new(pmk: [u8; 32], own: [u8; 6], ap: [u8; 6], snonce: [u8; 32]) -> Supplicant {
        Supplicant::with_akm(Akm::Psk, pmk, own, ap, snonce)
    }

    /// WPA3: `pmk` viene da `sae::Sae::check_confirm`.
    pub fn with_akm(akm: Akm, pmk: [u8; 32], own: [u8; 6], ap: [u8; 6], snonce: [u8; 32]) -> Supplicant {
        Supplicant { akm, pmk, own, ap, snonce, anonce: None, ptk: None, replay: None, done: false }
    }

    pub fn established(&self) -> bool {
        self.done
    }

    fn check_replay(&mut self, r: u64) -> Result<(), WpaError> {
        if self.replay.is_some_and(|last| r <= last) {
            return Err(WpaError::Replay);
        }
        Ok(())
    }

    fn unwrap_gtk(&self, k: &Key, ptk: &Ptk) -> Result<(Gtk, Option<Igtk>), WpaError> {
        let d = k.data();
        let mut plain = [0u8; 256];
        if d.len() < 24 || d.len() % 8 != 0 || d.len() - 8 > plain.len() {
            return Err(WpaError::KeyData);
        }
        let n = d.len() - 8;
        KekAes128::from(ptk.kek).unwrap(d, &mut plain[..n]).map_err(|_| WpaError::KeyData)?;
        let gtk = find_gtk(&plain[..n], k.rsc()).ok_or(WpaError::KeyData)?;
        let igtk = find_igtk(&plain[..n]);
        if self.akm == Akm::Sae && igtk.is_none() {
            return Err(WpaError::KeyData);
        }
        Ok((gtk, igtk))
    }

    /// Elabora un frame EAPOL-Key dall'access point e prepara la risposta in `out`.
    pub fn receive(&mut self, frame: &[u8], out: &mut [u8]) -> Result<Install, WpaError> {
        let k = Key::parse(frame)?;
        let info = k.info();
        if info & 7 != self.akm.version() {
            return Err(WpaError::Malformed);
        }
        let pairwise = info & INFO_PAIRWISE != 0;
        match (pairwise, info & INFO_MIC != 0) {
            // Messaggio 1: ANonce. Si può ricevere di nuovo (l'AP ritrasmette o rinnova).
            (true, false) => {
                if info & INFO_ACK == 0 {
                    return Err(WpaError::State);
                }
                self.check_replay(k.replay())?;
                let anonce = k.nonce();
                let p = ptk_for(self.akm, &self.pmk, self.ap, self.own, &anonce, &self.snonce);
                self.anonce = Some(anonce);
                self.ptk = Some(p);
                let n = build(out, INFO_PAIRWISE | INFO_MIC, k.replay(), &self.snonce, 0, self.akm.rsn_ie(), &p)?;
                Ok(Install::Reply(n))
            }
            // Messaggio 3: firma, stesso ANonce, chiave di gruppo cifrata.
            (true, true) => {
                let p = self.ptk.ok_or(WpaError::State)?;
                if !k.mic_ok(&p) {
                    return Err(WpaError::Mic);
                }
                self.check_replay(k.replay())?;
                let need = INFO_ACK | INFO_INSTALL | INFO_SECURE | INFO_ENCRYPTED;
                if info & need != need || Some(k.nonce()) != self.anonce {
                    return Err(WpaError::State);
                }
                // L'RSN dell'AP nel messaggio 3 andrebbe confrontato con quello del beacon: lo fa il chiamante.
                let (gtk, igtk) = self.unwrap_gtk(&k, &p)?;
                self.replay = Some(k.replay());
                let reply = build(out, INFO_PAIRWISE | INFO_MIC | INFO_SECURE, k.replay(), &[0; 32], 0, &[], &p)?;
                self.done = true;
                Ok(Install::Keys { reply, tk: p.tk, gtk, igtk })
            }
            // Chiave di gruppo nuova.
            (false, true) => {
                let p = self.ptk.filter(|_| self.done).ok_or(WpaError::State)?;
                if !k.mic_ok(&p) {
                    return Err(WpaError::Mic);
                }
                self.check_replay(k.replay())?;
                if info & (INFO_ACK | INFO_SECURE | INFO_ENCRYPTED) != INFO_ACK | INFO_SECURE | INFO_ENCRYPTED {
                    return Err(WpaError::State);
                }
                let (gtk, igtk) = self.unwrap_gtk(&k, &p)?;
                self.replay = Some(k.replay());
                let reply = build(out, INFO_MIC | INFO_SECURE, k.replay(), &[0; 32], 0, &[], &p)?;
                Ok(Install::Group { reply, gtk, igtk })
            }
            (false, false) => Err(WpaError::State),
        }
    }
}

/// Lato access point, per i test e per l'hotspot Wi-Fi futuro: costruisce i messaggi 1 e 3.
pub mod ap {
    use super::*;

    /// Messaggio 1 per WPA2.
    pub fn msg1(out: &mut [u8], replay: u64, anonce: &[u8; 32]) -> usize {
        msg1_for(Akm::Psk, out, replay, anonce)
    }

    pub fn msg1_for(akm: Akm, out: &mut [u8], replay: u64, anonce: &[u8; 32]) -> usize {
        let n = HDR;
        let f = &mut out[..n];
        f.fill(0);
        f[0] = 2;
        f[1] = 3;
        f[2..4].copy_from_slice(&((n - 4) as u16).to_be_bytes());
        f[4] = 2;
        f[5..7].copy_from_slice(&(akm.version() | INFO_PAIRWISE | INFO_ACK).to_be_bytes());
        f[7..9].copy_from_slice(&16u16.to_be_bytes());
        f[9..17].copy_from_slice(&replay.to_be_bytes());
        f[17..49].copy_from_slice(anonce);
        n
    }

    /// Dati chiave: RSN (solo messaggio 3), KDE della chiave di gruppo, KDE IGTK; cifrati con KEK.
    fn key_data(ptk: &Ptk, gtk: &Gtk, igtk: Option<&Igtk>, rsn: bool, out: &mut [u8; 96]) -> usize {
        let mut plain = [0u8; 88];
        let mut n = 0;
        if rsn {
            plain[..22].copy_from_slice(ptk.akm.rsn_ie());
            n = 22;
        }
        plain[n..n + 8].copy_from_slice(&[0xdd, 22, 0x00, 0x0f, 0xac, 1, gtk.id, 0]);
        plain[n + 8..n + 24].copy_from_slice(&gtk.key);
        n += 24;
        if let Some(i) = igtk {
            plain[n..n + 6].copy_from_slice(&[0xdd, 28, 0x00, 0x0f, 0xac, 9]);
            plain[n + 6..n + 8].copy_from_slice(&i.id.to_le_bytes());
            plain[n + 8..n + 14].copy_from_slice(&i.ipn.to_le_bytes()[..6]);
            plain[n + 14..n + 30].copy_from_slice(&i.key);
            n += 30;
        }
        // Riempimento a multipli di 8 (almeno 16 byte).
        if n % 8 != 0 {
            plain[n] = 0xdd;
            n = (n + 7) / 8 * 8;
        }
        KekAes128::from(ptk.kek).wrap(&plain[..n], &mut out[..n + 8]).expect("lunghezza valida");
        n + 8
    }

    pub fn msg3(out: &mut [u8], replay: u64, anonce: &[u8; 32], ptk: &Ptk, gtk: &Gtk) -> usize {
        msg3_igtk(out, replay, anonce, ptk, gtk, None)
    }

    pub fn msg3_igtk(out: &mut [u8], replay: u64, anonce: &[u8; 32], ptk: &Ptk, gtk: &Gtk, igtk: Option<&Igtk>) -> usize {
        let mut d = [0u8; 96];
        let n = key_data(ptk, gtk, igtk, true, &mut d);
        let info = INFO_PAIRWISE | INFO_INSTALL | INFO_ACK | INFO_MIC | INFO_SECURE | INFO_ENCRYPTED;
        build(out, info, replay, anonce, gtk.rsc, &d[..n], ptk).expect("buffer")
    }

    pub fn group1(out: &mut [u8], replay: u64, ptk: &Ptk, gtk: &Gtk) -> usize {
        group1_igtk(out, replay, ptk, gtk, None)
    }

    pub fn group1_igtk(out: &mut [u8], replay: u64, ptk: &Ptk, gtk: &Gtk, igtk: Option<&Igtk>) -> usize {
        let mut d = [0u8; 96];
        let n = key_data(ptk, gtk, igtk, false, &mut d);
        build(out, INFO_ACK | INFO_MIC | INFO_SECURE | INFO_ENCRYPTED, replay, &[0; 32], gtk.rsc, &d[..n], ptk).expect("buffer")
    }

    /// Verifica un messaggio del client (2 o 4) e ne restituisce lo SNonce.
    pub fn verify(frame: &[u8], ptk: &Ptk) -> Option<[u8; 32]> {
        let k = Key::parse(frame).ok()?;
        (k.info() & 7 == ptk.akm.version() && k.mic_ok(ptk)).then(|| k.nonce())
    }
}
