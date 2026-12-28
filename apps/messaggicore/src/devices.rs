//! Più dispositivi per persona. Ogni dispositivo ha le sue chiavi (un indirizzo suo); la persona è
//! il dispositivo principale, che firma un certificato per ciascun altro. I contatti ricevono i
//! certificati e scrivono a tutti i dispositivi (un messaggio cifrato per ciascuno, come nei
//! gruppi); chi scrive da un dispositivo manda una copia (`S`) agli altri miei, così la chat è la
//! stessa ovunque. Il collegamento lo accetta a mano chi sta sul nuovo dispositivo.
//! Non c'è (ancora) lo storico: il nuovo dispositivo vede i messaggi da quando è collegato.
use super::*;
use alloc::string::ToString;
use cifra::{hex, unhex, Cassaforte};

/// Quanti messaggi di storico per chat e in tutto vanno a un dispositivo nuovo.
pub const HISTORY_PER_CHAT: usize = 30;
pub const HISTORY_TOTAL: usize = 200;

/// Messaggi di servizio fra dispositivi: `␄` + tipo (K collegamento, R pronto, I contatto, A annuncio, S copia, H storico, X revoca, P password, G cassetto condiviso).
pub const DTAG: char = '\u{4}';

impl Messaggi {
    pub(crate) fn push_wire(&mut self, to: &str, text: &str) -> bool {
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

    /// Toglie un mio dispositivo (l'indirizzo, o l'inizio): non riceve più niente e i contatti lo dimenticano.
    pub fn unlink_device(&mut self, which: &str) -> bool {
        let Some(dev) = self.devices.iter().find(|d| !which.is_empty() && d.starts_with(which)).cloned() else {
            self.note = "Dispositivo non trovato".into();
            return false;
        };
        self.devices.retain(|d| *d != dev);
        let peers: Vec<String> = self.chats.iter().filter(|c| c.chan == Chan::Trama && c.members.is_empty()).map(|c| c.peer.clone()).collect();
        for p in peers {
            self.push_wire(&p, &alloc::format!("{DTAG}X{dev}"));
        }
        self.push_wire(&dev, &alloc::format!("{DTAG}X{dev}"));
        if let Some(v) = self.vault.as_mut() {
            v.forget(&dev);
        }
        self.note = "Dispositivo scollegato".into();
        true
    }

    /// Manda le voci di Password (`vault::encode`, in chiaro dentro la busta Trama) ai miei altri
    /// dispositivi. Falso se non ce ne sono.
    pub fn sync_vault(&mut self, items: &[u8]) -> bool {
        let text = alloc::format!("{DTAG}P{}", hex(items));
        let mut sent = false;
        for d in self.own_others() {
            sent |= self.push_wire(&d, &text);
        }
        sent
    }

    /// Manda un cassetto condiviso di Password a un contatto (e ai suoi altri dispositivi).
    pub fn send_shared(&mut self, peer: &str, items: &[u8]) -> bool {
        let text = alloc::format!("{DTAG}G{}", hex(items));
        let mut to = alloc::vec![peer.to_string()];
        to.extend(self.alts.iter().filter(|a| a.0 == peer).map(|a| a.1.clone()));
        let mut sent = false;
        for d in to {
            sent |= self.push_wire(&d, &text);
        }
        sent
    }

    /// Sul nuovo dispositivo: accetta il collegamento arrivato e chiede i contatti al principale.
    pub fn accept_link(&mut self) -> bool {
        let Some((main, cert)) = self.link_req.take() else { return false };
        (self.main, self.cert) = (main.clone(), cert);
        self.push_wire(&main, &alloc::format!("{DTAG}R"));
        self.vault_want = true;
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
                for (name, peer) in &list {
                    if let Some(inv) = self.vault.as_ref().and_then(|v| v.invite_of(peer)) {
                        self.push_wire(from, &alloc::format!("{DTAG}I{}{DTAG}{inv}", name.replace(DTAG, " ")));
                    }
                }
                // Lo storico: gli ultimi messaggi di ogni chat (non tutto: ognuno è una busta cifrata).
                self.vault_want = true;
                let mut left = HISTORY_TOTAL;
                for (_, peer) in &list {
                    let Some(c) = self.chats.iter().find(|c| c.peer == *peer) else { continue };
                    let skip = c.msgs.len().saturating_sub(HISTORY_PER_CHAT.min(left));
                    let lines: Vec<String> = c.msgs[skip..].iter().map(|m| alloc::format!("{DTAG}H{peer}{DTAG}{}{DTAG}{}{DTAG}{}", m.mine as u8, m.t, m.text)).collect();
                    left = left.saturating_sub(lines.len());
                    for l in lines {
                        self.push_wire(from, &l);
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
            // Un messaggio di storico dal principale.
            Some('H') if self.main == from => {
                let mut p = body.splitn(4, DTAG);
                let (Some(peer), Some(mine), Some(t), Some(text)) = (p.next(), p.next(), p.next(), p.next()) else { return false };
                let t: u32 = t.parse().unwrap_or(0);
                let Some(c) = self.chats.iter_mut().find(|c| c.peer == peer) else { return false };
                if c.msgs.iter().any(|m| m.t == t && m.text == text && m.mine == (mine == "1")) {
                    return true;
                }
                c.msgs.push(Msg { mine: mine == "1", text: text.to_string(), t, seen: true, ..Msg::default() });
                c.msgs.sort_by_key(|m| m.t);
                self.refresh();
                true
            }
            // Revoca: «questo dispositivo non è più suo». Da me (principale) a un mio dispositivo o da un contatto.
            Some('X') => {
                if self.main == from && body == self.vault.as_ref().map(|v| v.address()).unwrap_or_default() {
                    // Mi hanno scollegato: torno a essere un dispositivo da solo.
                    (self.main, self.cert) = (String::new(), String::new());
                    self.note = "Questo dispositivo è stato scollegato".into();
                    return true;
                }
                let before = self.alts.len();
                self.alts.retain(|a| !(a.0 == from && a.1 == body));
                if self.alts.len() != before {
                    if let Some(v) = self.vault.as_mut() {
                        v.forget(body);
                    }
                }
                true
            }
            // Password da un mio altro dispositivo: le fonde chi ospita il cuore.
            Some('P') if self.own_others().iter().any(|d| d == from) => {
                let Some(b) = unhex(body) else { return false };
                self.vault_in.push(b);
                true
            }
            // Cassetto condiviso da un contatto (o da un suo dispositivo): conta la persona.
            Some('G') => {
                let who = self.alts.iter().find(|a| a.1 == from).map(|a| a.0.clone()).unwrap_or_else(|| from.to_string());
                let Some(b) = unhex(body).filter(|_| self.chats.iter().any(|c| c.peer == who)) else { return false };
                self.shared_in.push((who, b));
                true
            }
            // Copia di un messaggio spedito da un mio altro dispositivo.
            Some('S') if self.own_others().iter().any(|d| d == from) => {
                let Some((peer, text)) = body.split_once(DTAG) else { return false };
                let now = self.now;
                let (id, reply, text) = atti::unframe(text);
                match self.chats.iter_mut().find(|c| c.peer == peer) {
                    Some(c) => c.msgs.push(Msg { mine: true, text: text.to_string(), t: now, seen: true, id, reply, ..Msg::default() }),
                    None => return false,
                }
                self.refresh();
                true
            }
            _ => false,
        }
    }
}
