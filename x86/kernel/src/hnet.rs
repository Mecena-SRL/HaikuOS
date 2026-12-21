//! HaikuNet nel kernel: il lato che risponde (porta 7777). Stretta di mano Noise XX con la chiave
//! fissa del NAS (`/sistema/haikunet.key`); chi non è nell'elenco (`/sistema/haikunet-peers`) resta
//! «in attesa di abbinamento»: il codice a 6 cifre si legge sul log e va confrontato con quello
//! dell'altro NAS, poi `approve` lo aggiunge. Chi è abbinato può fare ping e mandare un flusso
//! (replica), che qui si salva intero in `/sistema/replica-NOME` (al massimo 16 MB).
//! Non c'è ancora la schermata nell'app Server né l'invio verso altri NAS.
use alloc::string::String;
use alloc::vec::Vec;
use haiku_hnet::msg::{Assembler, Msg};
use haiku_hnet::peers::Peers;
use haiku_hnet::{pairing_code, public_of, Handshake, Transport, PROLOGUE};

use crate::console::puts;
use crate::{kfs, rng};

const KEY: &str = "/sistema/haikunet.key";
const PEERS: &str = "/sistema/haikunet-peers";
/// Un flusso di replica sta intero in memoria: oltre questa taglia si rifiuta.
const MAX_OFFER: u64 = 16 << 20;

pub struct Pending {
    pub name: String,
    pub key: [u8; 32],
    pub code: u32,
}

struct State {
    secret: [u8; 32],
    peers: Peers,
    pending: Option<Pending>,
}

static mut STATE: Option<State> = None;

fn st() -> Option<&'static mut State> {
    // SAFETY: stato usato solo dal ciclo della scrivania (un solo core per questo).
    let s = unsafe { &mut *core::ptr::addr_of_mut!(STATE) };
    if s.is_none() {
        let secret = match kfs::read(KEY).and_then(|v| <[u8; 32]>::try_from(v).ok()) {
            Some(k) => k,
            None => {
                let k = rng::bytes32();
                if !kfs::write(KEY, &k) {
                    puts("[hnet] chiave non salvata (disco non pronto)\n");
                    return None;
                }
                k
            }
        };
        let peers = kfs::read(PEERS).and_then(|v| String::from_utf8(v).ok()).and_then(|t| Peers::decode(&t)).unwrap_or_default();
        *s = Some(State { secret, peers, pending: None });
    }
    s.as_mut()
}

/// Chiave pubblica di questo NAS (la si legge sull'altro per l'abbinamento).
pub fn my_key() -> Option<[u8; 32]> {
    st().map(|s| public_of(&s.secret))
}

/// Chiave segreta del NAS e chiavi dei dispositivi abbinati: il VPN le usa come chiavi WireGuard
/// (stessa curva X25519), così un dispositivo abbinato con il codice può anche entrare nel tunnel.
pub fn vpn_keys() -> Option<([u8; 32], Vec<[u8; 32]>)> {
    let s = st()?;
    Some((s.secret, s.peers.list().iter().map(|p| p.key).collect()))
}

/// L'abbinamento in attesa: nome dichiarato e codice da confrontare.
pub fn pending() -> Option<(String, u32)> {
    st()?.pending.as_ref().map(|p| (p.name.clone(), p.code))
}

/// Il codice coincide sui due schermi: abbina. Falso se non c'è nulla in attesa o il codice è un altro.
pub fn approve(code: u32) -> bool {
    let Some(s) = st() else { return false };
    let Some(p) = s.pending.take_if(|p| p.code == code) else { return false };
    if !s.peers.add(&p.name, p.key) {
        return false;
    }
    kfs::write(PEERS, s.peers.encode().as_bytes())
}

/// Lascia perdere l'abbinamento in attesa.
pub fn reject() {
    if let Some(s) = st() {
        s.pending = None;
    }
}

/// I NAS abbinati (nomi).
pub fn peers() -> Vec<String> {
    st().map(|s| s.peers.list().iter().map(|p| p.name.clone()).collect()).unwrap_or_default()
}

/// Toglie un NAS abbinato: da quel momento la sua chiave non entra più.
pub fn remove(name: &str) -> bool {
    let Some(s) = st() else { return false };
    s.peers.remove(name) && kfs::write(PEERS, s.peers.encode().as_bytes())
}

/// Il collegamento con l'app Server (`haiku_desk::net::set_hnet`).
pub static HOOKS: haiku_desk::net::Hnet = haiku_desk::net::Hnet { pending, approve, reject, peers, remove };

/// Prova in QEMU: abbina subito una chiave nota.
#[cfg(feature = "nas-test")]
pub fn trust_test(name: &str, key: [u8; 32]) {
    if let Some(s) = st() {
        let _ = s.peers.add(name, key);
    }
}

fn clean(name: &[u8]) -> String {
    let n: String = String::from_utf8_lossy(name).chars().filter(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | ' ')).take(32).collect();
    if n.trim().is_empty() { "NAS".into() } else { n.trim().into() }
}

pub struct Hn {
    hs: Option<Handshake>,
    tr: Option<Transport>,
    rx: Vec<u8>,
    out: Vec<u8>,
    asm: Assembler,
    name: String,
    stage: u8,
    peer: Option<String>,
    closing: bool,
}

impl Hn {
    pub fn new() -> Option<Hn> {
        let s = st()?;
        Some(Hn { hs: Some(Handshake::new(false, s.secret, rng::bytes32(), PROLOGUE)), tr: None, rx: Vec::new(), out: Vec::new(), asm: Assembler::default(), name: String::new(), stage: 0, peer: None, closing: false })
    }

    pub fn feed(&mut self, b: &[u8]) {
        self.rx.extend_from_slice(b);
        while !self.closing && self.rx.len() >= 2 {
            let n = u16::from_be_bytes([self.rx[0], self.rx[1]]) as usize;
            if self.rx.len() < 2 + n {
                break;
            }
            let frame: Vec<u8> = self.rx[2..2 + n].to_vec();
            self.rx.drain(..2 + n);
            self.frame(&frame);
        }
    }

    pub fn take_out(&mut self) -> Vec<u8> {
        core::mem::take(&mut self.out)
    }

    /// Da chiudere (dopo aver spedito `take_out`).
    pub fn done(&self) -> bool {
        self.closing
    }

    fn push(&mut self, data: &[u8]) {
        self.out.extend_from_slice(&(data.len() as u16).to_be_bytes());
        self.out.extend_from_slice(data);
    }

    fn say(&mut self, m: Msg) {
        if let Some(Ok(ct)) = self.tr.as_mut().map(|t| t.encrypt(&m.encode())) {
            self.push(&ct);
        }
    }

    fn frame(&mut self, f: &[u8]) {
        if self.tr.is_some() {
            return self.talk(f);
        }
        let Some(hs) = self.hs.as_mut() else { return };
        let Ok(payload) = hs.read(f) else {
            self.closing = true;
            return;
        };
        if self.stage == 0 {
            // Il primo messaggio porta il nome dell'altro NAS.
            self.name = clean(&payload);
            match hs.write(b"") {
                Ok(m) => self.push(&m),
                Err(_) => self.closing = true,
            }
            self.stage = 1;
            return;
        }
        if !hs.finished() {
            self.closing = true;
            return;
        }
        let Some(hs) = self.hs.take() else { return };
        let Some(remote) = hs.remote_static() else { return self.closing = true };
        let Ok((tr, hash)) = hs.split() else { return self.closing = true };
        self.tr = Some(tr);
        let Some(s) = st() else { return self.closing = true };
        if let Some(p) = s.peers.by_key(&remote) {
            self.peer = Some(p.name.clone());
            puts("[hnet] NAS abbinato connesso\n");
        } else {
            let code = pairing_code(&hash);
            let name = self.name.clone();
            puts("[hnet] abbinamento in attesa: ");
            puts(&name);
            puts(&alloc::format!(" codice {:06}\n", code));
            s.pending = Some(Pending { name, key: remote, code });
            self.say(Msg::Done { ok: false, why: "abbinamento in attesa".into() });
            self.closing = true;
        }
    }

    fn talk(&mut self, f: &[u8]) {
        let Some(Ok(pt)) = self.tr.as_mut().map(|t| t.decrypt(f)) else { return self.closing = true };
        let Some(m) = Msg::decode(&pt) else { return self.closing = true };
        match m {
            Msg::Ping(n) => self.say(Msg::Pong(n)),
            Msg::Offer { len, .. } if len > MAX_OFFER => {
                self.say(Msg::Done { ok: false, why: "troppo grande".into() });
                self.closing = true;
            }
            m @ (Msg::Offer { .. } | Msg::Chunk(_) | Msg::End(_)) => match self.asm.push(m) {
                Ok(None) => {}
                Ok(Some((name, data))) => {
                    let path = alloc::format!("/sistema/replica-{}", clean(name.as_bytes()).replace(' ', "_"));
                    let ok = kfs::write(&path, &data);
                    self.say(Msg::Done { ok, why: if ok { String::new() } else { "non salvato".into() } });
                    puts("[hnet] flusso ricevuto e salvato\n");
                }
                Err(_) => {
                    self.say(Msg::Done { ok: false, why: "flusso rifiutato".into() });
                    self.closing = true;
                }
            },
            _ => self.closing = true,
        }
    }
}
