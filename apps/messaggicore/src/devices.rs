//! Più dispositivi per persona. Ogni dispositivo ha le sue chiavi (un indirizzo suo); la persona è
//! il dispositivo principale, che firma un certificato per ciascun altro. I contatti ricevono i
//! certificati e scrivono a tutti i dispositivi (un messaggio cifrato per ciascuno, come nei
//! gruppi); chi scrive da un dispositivo manda una copia (`S`) agli altri miei, così la chat è la
//! stessa ovunque. Il collegamento lo accetta a mano chi sta sul nuovo dispositivo.
//! Non c'è (ancora) lo storico: il nuovo dispositivo vede i messaggi da quando è collegato.
use super::*;
use alloc::string::ToString;
use cifra::{hex, unhex, Cassaforte};

/// Messaggi di servizio fra dispositivi: `␄` + tipo (K collegamento, R pronto, I contatto, A annuncio, S copia).
pub const DTAG: char = '\u{4}';

impl Messaggi {
    fn push_wire(&mut self, to: &str, text: &str) -> bool {
        match self.vault.as_mut().and_then(|v| v.seal(to, text)) {
            Some(w) => {
                self.out.push((Chan::Trama, to.into(), w));
                true
            }
            None => false,
        }
    }

    /// I miei altri dispositivi.
    pub fn own_others(&self) -> Vec<String> {
        if self.main.is_empty() { self.devices.clone() } else { alloc::vec![self.main.clone()] }
    }

    /// Le buste in più per un messaggio che ho spedito a `peer`: ai suoi altri dispositivi e la copia ai miei.
    pub(crate) fn fan(&mut self, peer: &str, text: &str) -> Vec<(String, String)> {
        let mut to: Vec<String> = self.alts.iter().filter(|a| a.0 == peer).map(|a| a.1.clone()).collect();
        let mut out = Vec::new();
        for d in core::mem::take(&mut to) {
            out.extend(self.vault.as_mut().and_then(|v| v.seal(&d, text)).map(|w| (d, w)));
        }
        let sync = alloc::format!("{DTAG}S{peer}{DTAG}{text}");
        for d in self.own_others() {
            out.extend(self.vault.as_mut().and_then(|v| v.seal(&d, &sync)).map(|w| (d, w)));
        }
        out
    }

    /// Collega un mio nuovo dispositivo dal suo invito. Si fa dal principale. Il nuovo dispositivo deve accettare.
    pub fn link_device(&mut self, invite: &str) -> bool {
        if !self.main.is_empty() {
            self.note = "Un dispositivo collegato non ne collega altri".into();
            return false;
        }
        let Some(b) = Cassaforte::parse_invite(invite) else { return false };
        let Some(v) = self.vault.as_mut() else { return false };
        let cert = hex(&v.device_cert(&b));
        let Some(dev) = v.know(b) else { return false };
        if !self.devices.contains(&dev) {
            self.devices.push(dev.clone());
        }
        let ok = self.push_wire(&dev, &alloc::format!("{DTAG}K{cert}"));
        // Ai contatti: «questo è un mio dispositivo».
        let peers: Vec<String> = self.chats.iter().filter(|c| c.chan == Chan::Trama && c.members.is_empty()).map(|c| c.peer.clone()).collect();
        for p in peers {
            self.push_wire(&p, &alloc::format!("{DTAG}A{cert}"));
        }
        self.note = if ok { "Dispositivo collegato: accettalo sul nuovo".into() } else { "Collegamento non partito".into() };
        ok
    }

    /// Sul nuovo dispositivo: accetta il collegamento arrivato e chiede i contatti al principale.
    pub fn accept_link(&mut self) -> bool {
        let Some((main, cert)) = self.link_req.take() else { return false };
        (self.main, self.cert) = (main.clone(), cert);
        self.push_wire(&main, &alloc::format!("{DTAG}R"));
        self.note = "Collegato: i tuoi contatti stanno arrivando".into();
        true
    }

    pub fn reject_link(&mut self) {
        self.link_req = None;
    }

    /// Un messaggio di servizio arrivato da `from` (indirizzo del dispositivo che l'ha spedito).
    pub(crate) fn control(&mut self, from: &str, rest: &str) -> bool {
        let mut ch = rest.chars();
        let kind = ch.next();
        let body = ch.as_str();
        match kind {
            // Collegamento: il certificato dice che sono un dispositivo di chi scrive.
            Some('K') => {
                let Some((root, dev)) = unhex(body).and_then(|c| Cassaforte::read_cert(&c)) else { return false };
                let me = self.vault.as_ref().map(|v| v.address()).unwrap_or_default();
                if root != from || hex(&dev.id.address()) != me || !self.main.is_empty() {
                    return false;
                }
                self.link_req = Some((from.to_string(), body.to_string()));
                self.note = "Un dispositivo chiede di collegarti: accetta dal menu".into();
                true
            }
            // Il nuovo dispositivo è pronto: gli mando i contatti (nome e invito).
            Some('R') if self.devices.iter().any(|d| d == from) => {
                let list: Vec<(String, String)> = self.chats.iter().filter(|c| c.chan == Chan::Trama && c.members.is_empty()).map(|c| (c.name.clone(), c.peer.clone())).collect();
                for (name, peer) in list {
                    if let Some(inv) = self.vault.as_ref().and_then(|v| v.invite_of(&peer)) {
                        self.push_wire(from, &alloc::format!("{DTAG}I{}{DTAG}{inv}", name.replace(DTAG, " ")));
                    }
                }
                true
            }
            Some('I') if self.main == from => {
                let Some((name, inv)) = body.split_once(DTAG) else { return false };
                let Some(addr) = self.vault.as_mut().and_then(|v| v.accept_invite(inv)) else { return false };
                if !self.chats.iter().any(|c| c.peer == addr) {
                    self.add(Chan::Trama, name, &addr);
                }
                true
            }
            // Un contatto mi dice quale dispositivo è suo.
            Some('A') => {
                let Some((root, dev)) = unhex(body).and_then(|c| Cassaforte::read_cert(&c)) else { return false };
                if root != from || !self.chats.iter().any(|c| c.peer == from) {
                    return false;
                }
                let Some(d) = self.vault.as_mut().and_then(|v| v.know(dev)) else { return false };
                if !self.alts.iter().any(|a| a.1 == d) {
                    self.alts.push((from.to_string(), d));
                }
                true
            }
            // Copia di un messaggio spedito da un mio altro dispositivo.
            Some('S') if self.own_others().iter().any(|d| d == from) => {
                let Some((peer, text)) = body.split_once(DTAG) else { return false };
                let now = self.now;
                match self.chats.iter_mut().find(|c| c.peer == peer) {
                    Some(c) => c.msgs.push(Msg { mine: true, text: text.to_string(), t: now, seen: true, att: 0 }),
                    None => return false,
                }
                self.refresh();
                true
            }
            _ => false,
        }
    }
}
