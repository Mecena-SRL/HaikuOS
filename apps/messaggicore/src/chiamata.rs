//! Chiamate: qui solo i messaggi di servizio, cifrati come gli altri (`␇v␈…`): invito
//! (`i␈ora␈chiave␈ip:porta`), accetto (`a␈ip:porta`), chiudi (`c`). La voce la porta il Telefono
//! con la chiave dell'invito, nuova ogni volta.
use super::*;

const CTAG_V: &str = "\u{7}v\u{8}";
/// Un invito più vecchio (rimasto nel relay) non squilla: è una chiamata persa.
const FRESH_S: u64 = 120;
/// Quanto aspetto la risposta.
const WAIT_S: u64 = 60;

type Addr = ([u8; 4], u16);

pub struct Call {
    pub peer: String,
    pub key: [u8; 32],
    /// Dove sta l'altro (noto a chi riceve dall'invito, a chi chiama dall'accetto).
    remote: Option<Addr>,
    mine: bool,
    /// Invito o accetto già partito.
    sent: bool,
    since: u64,
}

/// Cosa deve fare chi ospita il cuore.
#[derive(Debug, PartialEq, Eq)]
pub enum Voce {
    Prepara(String),
    Squilla(String),
    Avvia([u8; 32], Addr),
    Chiudi,
}

fn addr(s: &str) -> Option<Addr> {
    let (ip, port) = s.split_once(':')?;
    let mut p = ip.split('.').map(|x| x.parse::<u8>().ok());
    let ip = [p.next()??, p.next()??, p.next()??, p.next()??];
    Some((ip, port.parse().ok()?))
}

fn text(a: Addr) -> String {
    let [b, c, d, e] = a.0;
    format!("{b}.{c}.{d}.{e}:{}", a.1)
}

impl Messaggi {
    /// Si può chiamare la conversazione aperta?
    pub fn can_call(&self) -> bool {
        self.cur().is_some_and(|c| c.chan == Chan::Trama && c.members.is_empty() && !c.peer.starts_with("g:") && c.quiet != 2)
    }

    pub(crate) fn start_call(&mut self) {
        if !self.can_call() {
            return;
        }
        if self.call.is_some() {
            self.note = "C'è già una chiamata".into();
            return;
        }
        let Some(c) = self.cur() else { return };
        let (peer, name) = (c.peer.clone(), c.name.clone());
        let Some(key) = self.vault.as_mut().map(|v| v.fresh_key()) else { return };
        self.call = Some(Call { peer, key, remote: None, mine: true, sent: false, since: 0 });
        self.voce.push(Voce::Prepara(name));
        self.note = "Chiamata in partenza".into();
    }

    fn signal(&mut self, to: &str, body: &str) -> bool {
        let Some(w) = self.vault.as_mut().and_then(|v| v.seal(to, &format!("{CTAG_V}{body}"))) else { return false };
        self.ring.push((to.into(), w));
        true
    }

    /// Il Telefono ha la porta aperta (per chi riceve: ha risposto).
    pub fn call_ready(&mut self, me: Addr, now_s: u64) {
        let Some(c) = self.call.as_mut().filter(|c| !c.sent) else { return };
        (c.sent, c.since) = (true, now_s);
        let (to, key, remote, mine) = (c.peer.clone(), c.key, c.remote, c.mine);
        if mine {
            let body = format!("i\u{8}{now_s}\u{8}{}\u{8}{}", cifra::hex(&key), text(me));
            if !self.signal(&to, &body) {
                self.note = "Mancano le chiavi: la chiamata non parte".into();
                self.end_call();
            }
        } else if let Some(r) = remote {
            self.signal(&to, &format!("a\u{8}{}", text(me)));
            self.voce.push(Voce::Avvia(key, r));
        }
    }

    /// Chiude da questa parte e lo dice all'altro, se sapeva della chiamata.
    pub fn call_closed(&mut self) {
        let Some(c) = self.call.take() else { return };
        if c.sent || !c.mine {
            self.signal(&c.peer, "c");
        }
    }

    fn end_call(&mut self) {
        self.call = None;
        self.voce.push(Voce::Chiudi);
    }

    /// Nessuna risposta: si smette.
    pub fn call_tick(&mut self, now_s: u64) {
        if self.call.as_ref().is_some_and(|c| c.mine && c.sent && c.remote.is_none() && now_s > c.since + WAIT_S) {
            self.note = "Nessuna risposta".into();
            self.call_closed();
            self.voce.push(Voce::Chiudi);
        }
    }

    pub(crate) fn call_wire(&mut self, from: &str, rest: &str, now_s: u64) {
        // Solo da chi è già nell'elenco: uno sconosciuto non fa squillare niente.
        let Some(name) = self.chats.iter().find(|c| c.peer == from && c.chan == Chan::Trama).map(|c| c.name.clone()) else { return };
        let f: Vec<&str> = rest.split('\u{8}').collect();
        let same = self.call.as_ref().is_some_and(|c| c.peer == from);
        match f[..] {
            ["i", when, key, at] => {
                let (Ok(when), Some(key), Some(remote)) = (when.parse::<u64>(), cifra::unhex(key).and_then(|k| <[u8; 32]>::try_from(k).ok()), addr(at)) else { return };
                if now_s.abs_diff(when) > FRESH_S {
                    self.receive(Chan::Trama, from, &name, "Chiamata persa");
                } else if self.call.is_some() {
                    self.signal(from, "c");
                } else {
                    self.call = Some(Call { peer: from.into(), key, remote: Some(remote), mine: false, sent: false, since: now_s });
                    self.voce.push(Voce::Squilla(name));
                }
            }
            ["a", at] if same => {
                if let (Some(c), Some(r)) = (self.call.as_mut().filter(|c| c.mine && c.remote.is_none()), addr(at)) {
                    c.remote = Some(r);
                    let key = c.key;
                    self.voce.push(Voce::Avvia(key, r));
                }
            }
            ["c"] if same => self.end_call(),
            _ => {}
        }
    }
}
