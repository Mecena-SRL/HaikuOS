//! Server SSH 2 con SFTP. Una connessione = una `Session`: i byte del socket entrano con `feed`,
//! quelli da rispondere escono con `take_out`. Niente rete e niente blocchi qui dentro.
//!
//! Scelte (poche, tutte solide e comuni a ogni client): scambio di chiavi `curve25519-sha256`,
//! chiave dell'host `ssh-ed25519`, cifratura `aes128-ctr`, controllo `hmac-sha2-256`, nessuna
//! compressione, accesso con password. Un solo canale (sessione) con il sottosistema `sftp`.
#![no_std]
extern crate alloc;

pub mod backend;
pub mod sftp;
pub mod wire;

use aes::cipher::{KeyIvInit, StreamCipher};
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use backend::{AuthErr, Backend};
use ed25519_dalek::{Signer, SigningKey};
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};
use wire::{has, R, W};

type Aes = ctr::Ctr128BE<aes::Aes128>;
type HmacSha = Hmac<Sha256>;

const IDENT: &str = "SSH-2.0-HaikuNAS_1";
const KEX: &str = "curve25519-sha256";
const KEX_ALT: &str = "curve25519-sha256@libssh.org";
const HOSTKEY: &str = "ssh-ed25519";
const CIPHER: &str = "aes128-ctr";
const MAC: &str = "hmac-sha2-256";
const MAX_PACKET: usize = 35_000;
const WINDOW: u32 = 2 * 1024 * 1024;
/// Dopo questi tentativi falliti si chiude.
const MAX_FAILS: u32 = 6;

mod msg {
    pub const DISCONNECT: u8 = 1;
    pub const IGNORE: u8 = 2;
    pub const UNIMPLEMENTED: u8 = 3;
    pub const DEBUG: u8 = 4;
    pub const SERVICE_REQUEST: u8 = 5;
    pub const SERVICE_ACCEPT: u8 = 6;
    pub const KEXINIT: u8 = 20;
    pub const NEWKEYS: u8 = 21;
    pub const KEX_INIT: u8 = 30;
    pub const KEX_REPLY: u8 = 31;
    pub const AUTH_REQUEST: u8 = 50;
    pub const AUTH_FAILURE: u8 = 51;
    pub const AUTH_SUCCESS: u8 = 52;
    pub const OPEN: u8 = 90;
    pub const OPEN_OK: u8 = 91;
    pub const OPEN_FAIL: u8 = 92;
    pub const WINDOW_ADJUST: u8 = 93;
    pub const DATA: u8 = 94;
    pub const EOF: u8 = 96;
    pub const CLOSE: u8 = 97;
    pub const REQUEST: u8 = 98;
    pub const REQ_SUCCESS: u8 = 99;
    pub const REQ_FAILURE: u8 = 100;
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Phase {
    /// Aspetta la riga di versione del client.
    Ident,
    /// Scambio di chiavi: aspetta KEXINIT, poi KEX_INIT.
    Kex,
    /// Aspetta NEWKEYS del client.
    NewKeys,
    /// Cifrato: aspetta SERVICE_REQUEST.
    Service,
    Auth,
    Open,
    Closed,
}

struct Dir {
    enc: Option<Aes>,
    mac_key: [u8; 32],
    seq: u32,
}

impl Dir {
    fn plain() -> Dir {
        Dir { enc: None, mac_key: [0; 32], seq: 0 }
    }
}

/// Numeri casuali dalla stessa fonte (ChaCha20 sul seme del kernel).
struct Rng(chacha20::ChaCha20);

impl Rng {
    fn new(seed: &[u8; 32]) -> Rng {
        use chacha20::cipher::KeyIvInit as _;
        Rng(chacha20::ChaCha20::new(seed.into(), &[0u8; 12].into()))
    }
    fn fill(&mut self, out: &mut [u8]) {
        use chacha20::cipher::StreamCipher as _;
        out.fill(0);
        self.0.apply_keystream(out);
    }
}

pub struct Session {
    phase: Phase,
    inbuf: Vec<u8>,
    out: Vec<u8>,
    rx: Dir,
    tx: Dir,
    /// Primo blocco già decifrato del pacchetto in arrivo.
    partial: Option<Vec<u8>>,
    host: SigningKey,
    rng: Rng,
    v_c: String,
    i_c: Vec<u8>,
    i_s: Vec<u8>,
    session_id: Option<[u8; 32]>,
    pending_keys: Option<Keys>,
    fails: u32,
    // canale
    chan: Option<Chan>,
    sftp: sftp::Sftp,
}

struct Keys {
    iv_c2s: [u8; 32],
    iv_s2c: [u8; 32],
    key_c2s: [u8; 32],
    key_s2c: [u8; 32],
    mac_c2s: [u8; 32],
    mac_s2c: [u8; 32],
}

struct Chan {
    peer: u32,
    /// Quanti byte possiamo ancora mandare e quanto grande può essere un pezzo.
    window: u32,
    max_packet: u32,
    sftp: bool,
    out: Vec<u8>,
}

fn hash(parts: &[&[u8]]) -> [u8; 32] {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p);
    }
    h.finalize().into()
}

fn derive(k_mpint: &[u8], h: &[u8; 32], letter: u8, sid: &[u8; 32]) -> [u8; 32] {
    hash(&[k_mpint, h, &[letter], sid])
}

impl Session {
    /// `host_seed`: seme della chiave dell'host (fisso, resta nel pool); `entropy`: byte casuali freschi.
    pub fn new(host_seed: [u8; 32], entropy: [u8; 32]) -> Session {
        let mut s = Session {
            phase: Phase::Ident,
            inbuf: Vec::new(),
            out: Vec::new(),
            rx: Dir::plain(),
            tx: Dir::plain(),
            partial: None,
            host: SigningKey::from_bytes(&host_seed),
            rng: Rng::new(&entropy),
            v_c: String::new(),
            i_c: Vec::new(),
            i_s: Vec::new(),
            session_id: None,
            pending_keys: None,
            fails: 0,
            chan: None,
            sftp: sftp::Sftp::default(),
        };
        s.out.extend_from_slice(IDENT.as_bytes());
        s.out.extend_from_slice(b"\r\n");
        s.send_kexinit();
        s
    }

    /// Chiave pubblica dell'host (per mostrare l'impronta all'amministratore).
    pub fn host_public(&self) -> [u8; 32] {
        self.host.verifying_key().to_bytes()
    }

    pub fn take_out(&mut self) -> Vec<u8> {
        core::mem::take(&mut self.out)
    }

    pub fn done(&self) -> bool {
        self.phase == Phase::Closed
    }

    pub fn feed(&mut self, data: &[u8], be: &mut dyn Backend) {
        if self.phase == Phase::Closed {
            return;
        }
        self.inbuf.extend_from_slice(data);
        if self.phase == Phase::Ident && !self.read_ident() {
            return;
        }
        while self.phase != Phase::Closed {
            match self.read_packet() {
                Ok(Some(p)) => self.dispatch(&p, be),
                Ok(None) => break,
                Err(()) => {
                    self.disconnect(2, "errore di protocollo");
                    break;
                }
            }
        }
        self.pump_channel();
    }

    // ------------------------------------------------------------------ pacchetti

    fn read_ident(&mut self) -> bool {
        // Righe prima della versione si ignorano (RFC 4253 4.2).
        loop {
            let Some(end) = self.inbuf.iter().position(|b| *b == b'\n') else {
                if self.inbuf.len() > 4096 {
                    self.phase = Phase::Closed;
                }
                return false;
            };
            let line: Vec<u8> = self.inbuf.drain(..=end).collect();
            let line = String::from_utf8_lossy(&line).trim_end().to_string();
            if line.starts_with("SSH-") {
                if !(line.starts_with("SSH-2.0-") || line.starts_with("SSH-1.99-")) {
                    self.phase = Phase::Closed;
                    return false;
                }
                self.v_c = line;
                self.phase = Phase::Kex;
                return true;
            }
        }
    }

    /// Un pacchetto intero (solo il contenuto), o `None` se ne servono altri byte.
    fn read_packet(&mut self) -> Result<Option<Vec<u8>>, ()> {
        let bs = if self.rx.enc.is_some() { 16 } else { 8 };
        if self.partial.is_none() {
            if self.inbuf.len() < bs.max(5) {
                return Ok(None);
            }
            let mut first = self.inbuf[..bs].to_vec();
            if let Some(c) = self.rx.enc.as_mut() {
                c.apply_keystream(&mut first);
            }
            self.partial = Some(first);
        }
        let first = self.partial.as_ref().unwrap();
        let len = u32::from_be_bytes(first[..4].try_into().unwrap()) as usize;
        if !(5..=MAX_PACKET).contains(&len) || (len + 4) % bs != 0 {
            return Err(());
        }
        let total = 4 + len;
        let mac_len = if self.rx.enc.is_some() { 32 } else { 0 };
        if self.inbuf.len() < total + mac_len {
            return Ok(None);
        }
        let mut pkt = self.partial.take().unwrap();
        let mut rest = self.inbuf[bs..total].to_vec();
        if let Some(c) = self.rx.enc.as_mut() {
            c.apply_keystream(&mut rest);
        }
        pkt.extend_from_slice(&rest);
        if mac_len > 0 {
            let mut m = <HmacSha as Mac>::new_from_slice(&self.rx.mac_key).map_err(|_| ())?;
            m.update(&self.rx.seq.to_be_bytes());
            m.update(&pkt);
            // Confronto a tempo costante.
            m.verify_slice(&self.inbuf[total..total + 32]).map_err(|_| ())?;
        }
        self.inbuf.drain(..total + mac_len);
        self.rx.seq = self.rx.seq.wrapping_add(1);
        let pad = pkt[4] as usize;
        if pad < 4 || 5 + pad > pkt.len() {
            return Err(());
        }
        Ok(Some(pkt[5..pkt.len() - pad].to_vec()))
    }

    fn send(&mut self, payload: &[u8]) {
        let bs = if self.tx.enc.is_some() { 16 } else { 8 };
        let mut pad = bs - (5 + payload.len()) % bs;
        if pad < 4 {
            pad += bs;
        }
        let mut pkt = Vec::with_capacity(5 + payload.len() + pad);
        pkt.extend_from_slice(&((1 + payload.len() + pad) as u32).to_be_bytes());
        pkt.push(pad as u8);
        pkt.extend_from_slice(payload);
        let at = pkt.len();
        pkt.resize(at + pad, 0);
        if self.tx.enc.is_some() {
            self.rng.fill(&mut pkt[at..]);
        }
        let mut mac = None;
        if self.tx.enc.is_some() {
            let mut m = <HmacSha as Mac>::new_from_slice(&self.tx.mac_key).unwrap();
            m.update(&self.tx.seq.to_be_bytes());
            m.update(&pkt);
            mac = Some(m.finalize().into_bytes());
        }
        if let Some(c) = self.tx.enc.as_mut() {
            c.apply_keystream(&mut pkt);
        }
        self.out.extend_from_slice(&pkt);
        if let Some(m) = mac {
            self.out.extend_from_slice(&m);
        }
        self.tx.seq = self.tx.seq.wrapping_add(1);
    }

    fn disconnect(&mut self, reason: u32, text: &str) {
        let mut w = W::default();
        w.u8(msg::DISCONNECT).u32(reason).str(text).str("");
        self.send(&w.0);
        self.phase = Phase::Closed;
    }

    // ------------------------------------------------------------------ scambio di chiavi

    fn send_kexinit(&mut self) {
        let mut cookie = [0u8; 16];
        self.rng.fill(&mut cookie);
        let mut w = W::default();
        w.u8(msg::KEXINIT);
        w.0.extend_from_slice(&cookie);
        let kex = alloc::format!("{KEX},{KEX_ALT}");
        for list in [kex.as_str(), HOSTKEY, CIPHER, CIPHER, MAC, MAC, "none", "none", "", ""] {
            w.str(list);
        }
        w.u8(0).u32(0);
        self.i_s = w.0.clone();
        self.send(&w.0);
    }

    fn on_kexinit(&mut self, p: &[u8]) -> Result<(), ()> {
        let mut r = R::new(p);
        r.u8().ok_or(())?;
        r.skip(16).ok_or(())?;
        let mut l = [""; 10];
        for slot in l.iter_mut() {
            *slot = r.str().ok_or(())?;
        }
        let ok = (has(l[0], KEX) || has(l[0], KEX_ALT)) && has(l[1], HOSTKEY) && has(l[2], CIPHER) && has(l[3], CIPHER) && has(l[4], MAC) && has(l[5], MAC) && has(l[6], "none") && has(l[7], "none");
        if !ok {
            return Err(());
        }
        // Un client che indovina l'algoritmo e manda subito il suo scambio (first_kex_follows)
        // è raro; se non è il nostro, lo scartiamo.
        if r.u8().ok_or(())? != 0 && !(l[0].split(',').next().is_some_and(|k| k == KEX || k == KEX_ALT)) {
            return Err(());
        }
        self.i_c = p.to_vec();
        Ok(())
    }

    fn on_kex_init(&mut self, p: &[u8]) -> Result<(), ()> {
        let mut r = R::new(p);
        r.u8().ok_or(())?;
        let q_c: [u8; 32] = r.bytes().ok_or(())?.try_into().map_err(|_| ())?;
        let mut sec = [0u8; 32];
        self.rng.fill(&mut sec);
        let q_s = x25519_dalek::x25519(sec, x25519_dalek::X25519_BASEPOINT_BYTES);
        let k = x25519_dalek::x25519(sec, q_c);
        if k == [0u8; 32] {
            return Err(());
        }
        let mut hk = W::default();
        hk.str(HOSTKEY).bytes(&self.host_public());
        let mut kmp = W::default();
        kmp.mpint(&k);
        let mut hw = W::default();
        hw.str(&self.v_c).str(IDENT).bytes(&self.i_c).bytes(&self.i_s).bytes(&hk.0).bytes(&q_c).bytes(&q_s).mpint(&k);
        let h = hash(&[&hw.0]);
        let sid = *self.session_id.get_or_insert(h);
        let sig = self.host.sign(&h).to_bytes();
        let mut sb = W::default();
        sb.str(HOSTKEY).bytes(&sig);
        let mut w = W::default();
        w.u8(msg::KEX_REPLY).bytes(&hk.0).bytes(&q_s).bytes(&sb.0);
        self.send(&w.0);
        self.pending_keys = Some(Keys {
            iv_c2s: derive(&kmp.0, &h, b'A', &sid),
            iv_s2c: derive(&kmp.0, &h, b'B', &sid),
            key_c2s: derive(&kmp.0, &h, b'C', &sid),
            key_s2c: derive(&kmp.0, &h, b'D', &sid),
            mac_c2s: derive(&kmp.0, &h, b'E', &sid),
            mac_s2c: derive(&kmp.0, &h, b'F', &sid),
        });
        // NEWKEYS nostro in chiaro; da qui in poi si manda cifrato.
        self.send(&[msg::NEWKEYS]);
        let k = self.pending_keys.as_ref().unwrap();
        self.tx = Dir { enc: Some(Aes::new(k.key_s2c[..16].into(), k.iv_s2c[..16].into())), mac_key: k.mac_s2c, seq: self.tx.seq };
        Ok(())
    }

    // ------------------------------------------------------------------ smistamento

    fn dispatch(&mut self, p: &[u8], be: &mut dyn Backend) {
        let Some(&ty) = p.first() else { return };
        match ty {
            msg::DISCONNECT => {
                self.phase = Phase::Closed;
                return;
            }
            msg::IGNORE | msg::DEBUG | msg::UNIMPLEMENTED => return,
            _ => {}
        }
        match (self.phase, ty) {
            (Phase::Kex, msg::KEXINIT) => {
                if self.on_kexinit(p).is_err() {
                    self.disconnect(3, "algoritmi non compatibili");
                }
            }
            (Phase::Kex, msg::KEX_INIT) => {
                if self.i_c.is_empty() || self.on_kex_init(p).is_err() {
                    self.disconnect(3, "scambio di chiavi non riuscito");
                } else {
                    self.phase = Phase::NewKeys;
                }
            }
            (Phase::NewKeys, msg::NEWKEYS) => {
                let k = self.pending_keys.take().unwrap();
                self.rx = Dir { enc: Some(Aes::new(k.key_c2s[..16].into(), k.iv_c2s[..16].into())), mac_key: k.mac_c2s, seq: self.rx.seq };
                self.phase = Phase::Service;
            }
            (Phase::Service, msg::SERVICE_REQUEST) => {
                let mut r = R::new(p);
                r.u8();
                if r.str() == Some("ssh-userauth") {
                    let mut w = W::default();
                    w.u8(msg::SERVICE_ACCEPT).str("ssh-userauth");
                    self.send(&w.0);
                    self.phase = Phase::Auth;
                } else {
                    self.disconnect(7, "servizio non disponibile");
                }
            }
            (Phase::Auth, msg::AUTH_REQUEST) => self.on_auth(p, be),
            (Phase::Open, _) => self.on_channel(p, be),
            _ => self.disconnect(2, "messaggio inatteso"),
        }
    }

    fn auth_fail(&mut self) {
        let mut w = W::default();
        w.u8(msg::AUTH_FAILURE).str("password").u8(0);
        self.send(&w.0);
    }

    fn on_auth(&mut self, p: &[u8], be: &mut dyn Backend) {
        let mut r = R::new(p);
        r.u8();
        let (Some(user), Some(service), Some(method)) = (r.str(), r.str(), r.str()) else { return self.disconnect(2, "richiesta malformata") };
        if service != "ssh-connection" {
            return self.auth_fail();
        }
        if method != "password" {
            // «none» e le altre servono solo a scoprire i metodi.
            return self.auth_fail();
        }
        let _change = r.u8();
        let Some(pw) = r.str() else { return self.disconnect(2, "richiesta malformata") };
        match be.login(user, pw) {
            Ok(()) => {
                self.send(&[msg::AUTH_SUCCESS]);
                self.phase = Phase::Open;
            }
            Err(e) => {
                self.fails += 1;
                let _ = matches!(e, AuthErr::Wait);
                if self.fails >= MAX_FAILS {
                    self.disconnect(14, "troppi tentativi");
                } else {
                    self.auth_fail();
                }
            }
        }
    }

    fn on_channel(&mut self, p: &[u8], be: &mut dyn Backend) {
        let mut r = R::new(p);
        let ty = r.u8().unwrap_or(0);
        match ty {
            msg::OPEN => {
                let (Some(kind), Some(sender), Some(window), Some(maxp)) = (r.str(), r.u32(), r.u32(), r.u32()) else { return };
                let mut w = W::default();
                if kind == "session" && self.chan.is_none() {
                    self.chan = Some(Chan { peer: sender, window, max_packet: maxp.clamp(512, 32_000), sftp: false, out: Vec::new() });
                    w.u8(msg::OPEN_OK).u32(sender).u32(0).u32(WINDOW).u32(32_000);
                } else {
                    w.u8(msg::OPEN_FAIL).u32(sender).u32(if kind == "session" { 4 } else { 3 }).str("canale non disponibile").str("");
                }
                self.send(&w.0);
            }
            msg::REQUEST => {
                let (Some(_), Some(kind), Some(want)) = (r.u32(), r.str(), r.u8()) else { return };
                let Some(peer) = self.chan.as_ref().map(|c| c.peer) else { return };
                let ok = kind == "subsystem" && r.str() == Some("sftp");
                if ok {
                    if let Some(c) = self.chan.as_mut() {
                        c.sftp = true;
                    }
                }
                if want != 0 {
                    let mut w = W::default();
                    w.u8(if ok { msg::REQ_SUCCESS } else { msg::REQ_FAILURE }).u32(peer);
                    self.send(&w.0);
                }
            }
            msg::DATA => {
                let (Some(_), Some(data)) = (r.u32(), r.bytes()) else { return };
                let Some(c) = self.chan.as_ref() else { return };
                if !c.sftp {
                    return;
                }
                let peer = c.peer;
                let reply = self.sftp.feed(data, be);
                if let Some(c) = self.chan.as_mut() {
                    c.out.extend(reply);
                }
                // Abbiamo consumato i byte: si rida finestra al client.
                let mut w = W::default();
                w.u8(msg::WINDOW_ADJUST).u32(peer).u32(data.len() as u32);
                self.send(&w.0);
            }
            msg::WINDOW_ADJUST => {
                let (Some(_), Some(n)) = (r.u32(), r.u32()) else { return };
                if let Some(c) = self.chan.as_mut() {
                    c.window = c.window.saturating_add(n);
                }
            }
            msg::EOF => {}
            msg::CLOSE => {
                if let Some(c) = self.chan.take() {
                    let mut w = W::default();
                    w.u8(msg::CLOSE).u32(c.peer);
                    self.send(&w.0);
                }
                self.disconnect(11, "arrivederci");
            }
            _ => {
                let mut w = W::default();
                w.u8(msg::UNIMPLEMENTED).u32(self.rx.seq.wrapping_sub(1));
                self.send(&w.0);
            }
        }
    }

    /// Spedisce i dati del canale che stanno nella finestra del client.
    fn pump_channel(&mut self) {
        loop {
            let Some(c) = self.chan.as_mut() else { return };
            let n = c.out.len().min(c.window as usize).min(c.max_packet as usize);
            if n == 0 {
                return;
            }
            let chunk: Vec<u8> = c.out.drain(..n).collect();
            c.window -= n as u32;
            let mut w = W::default();
            w.u8(msg::DATA).u32(c.peer).bytes(&chunk);
            self.send(&w.0);
        }
    }
}
