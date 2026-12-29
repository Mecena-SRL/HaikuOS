//! Gruppi grandi con le chiavi del mittente (docs/messaggi-sicuri.md): ogni messaggio si cifra una
//! volta sola e va nella cassetta di gruppo del relay, che tutti i membri leggono senza svuotarla.
//! Il segreto del gruppo (che dà l'indirizzo della cassetta e la chiave per leggerla) e le catene
//! dei membri si danno una volta sola, ciascuno cifrato e a ciascuno (come un messaggio normale).
use super::*;
use alloc::string::ToString;
use cifra::{hex, unhex};
use haiku_trama::senderkey::{announce, read_announce, RecvChain, SendChain};
use haiku_trama::Identity;

/// Messaggio di servizio che porta il gruppo nuovo a un membro (cifrato a coppia): `␆G…`. Le catene dei
/// membri non viaggiano a coppie: ognuno le annuncia nella cassetta di gruppo (`senderkey::announce`).
pub const KTAG: char = '\u{6}';
/// Primo byte di una busta di gruppo (le buste normali cominciano con 1 o 2).
pub const GROUP_BLOB: u8 = 16;
/// Primo byte di un annuncio di catena nella cassetta di gruppo.
pub const ANNOUNCE: u8 = 17;

/// Da quanti membri un gruppo usa le chiavi del mittente.
pub const BIG_FROM: usize = 8;

pub struct Big {
    pub id: String,
    pub secret: [u8; 32],
    /// Da quale numero leggere nella cassetta di gruppo.
    pub since: u32,
    pub mine: Option<[u8; 36]>,
    /// Catena e chiave di firma di ogni membro che ha scritto.
    pub chains: Vec<(String, [u8; 36], [u8; 32])>,
}

impl Big {
    pub fn mailbox(&self) -> [u8; 32] {
        Identity::new(self.secret).public().address()
    }
}

impl Messaggi {
    fn big_at(&self, id: &str) -> Option<usize> {
        self.big.iter().position(|b| b.id == id)
    }

    pub(crate) fn wire_to(&mut self, to: &str, text: &str) {
        if let Some(w) = self.vault.as_mut().and_then(|v| v.seal(to, text)) {
            self.out.push((Chan::Trama, to.into(), w));
        }
    }

    /// Fa la mia catena e la annuncia nella cassetta di gruppo (cifrata col segreto del gruppo).
    pub(crate) fn share_chain(&mut self, id: &str) {
        let Some(i) = self.big_at(id) else { return };
        let Some(v) = self.vault.as_mut() else { return };
        let c = SendChain::new(v.fresh_key());
        let (mb, secret) = (self.big[i].mailbox(), self.big[i].secret);
        let ann = announce(v.identity(), &secret, &mb, &c.export());
        self.big[i].mine = Some(c.export());
        self.gout.push((mb, [&[ANNOUNCE][..], &mb, &ann].concat()));
    }

    /// Crea un gruppo grande (le persone sono chat Trama già accettate). Torna la chat.
    pub fn new_big_group(&mut self, name: &str, members: &[&str]) -> Option<u32> {
        let known = members.iter().all(|m| self.chats.iter().any(|c| c.peer == *m && c.chan == Chan::Trama));
        if members.len() < 2 || !known {
            return None;
        }
        let v = self.vault.as_mut()?;
        let (id, secret, me) = (v.random_id(), v.fresh_key(), v.address());
        let list: Vec<String> = members.iter().map(|m| m.to_string()).collect();
        let chat = self.add(Chan::Trama, name, &alloc::format!("g:{id}"));
        self.chat_mut(chat)?.members = list.clone();
        self.big.push(Big { id: id.clone(), secret, since: 0, mine: None, chains: Vec::new() });
        let all = alloc::format!("{me},{}", list.join(","));
        for m in &list {
            self.wire_to(m, &alloc::format!("{KTAG}G{id}{KTAG}{}{KTAG}{all}{KTAG}{}", name.replace(KTAG, " "), hex(&secret)));
        }
        self.share_chain(&id);
        self.open(chat);
        Some(chat)
    }

    /// Toglie un membro (indirizzo o inizio dell'indirizzo) dal gruppo grande della chat aperta:
    /// segreto nuovo a tutti gli altri (cassetta nuova, catene nuove), così chi esce non legge più.
    pub fn remove_member(&mut self, chat_id: u32, who: &str) -> bool {
        let Some(peer) = self.chat(chat_id).map(|c| c.peer.clone()) else { return false };
        let Some(i) = peer.strip_prefix("g:").and_then(|id| self.big_at(id)) else { return false };
        let Some(members) = self.chat(chat_id).map(|c| c.members.clone()) else { return false };
        let who = who.trim();
        let Some(gone) = members.iter().find(|m| !who.is_empty() && m.starts_with(who)).cloned() else { return false };
        let Some(v) = self.vault.as_mut() else { return false };
        let (secret, me, id) = (v.fresh_key(), v.address(), self.big[i].id.clone());
        let rest: Vec<String> = members.into_iter().filter(|m| *m != gone).collect();
        self.rekey(i, secret, &rest);
        if let Some(c) = self.chat_mut(chat_id) {
            c.members = rest.clone();
        }
        let all = alloc::format!("{me},{}", rest.join(","));
        for m in &rest {
            self.wire_to(m, &alloc::format!("{KTAG}R{id}{KTAG}{all}{KTAG}{}", hex(&secret)));
        }
        self.note = "Membro tolto: il gruppo ha una chiave nuova".into();
        true
    }

    /// Cassetta e catene nuove dopo un cambio di segreto.
    fn rekey(&mut self, i: usize, secret: [u8; 32], _members: &[String]) {
        let id = self.big[i].id.clone();
        self.big[i].secret = secret;
        self.big[i].since = 0;
        self.big[i].mine = None;
        self.big[i].chains.clear();
        self.share_chain(&id);
    }

    /// Scrive nel gruppo grande della chat `chat_id`: una busta sola per la cassetta di gruppo.
    pub(crate) fn send_big(&mut self, chat_id: u32, text: &str) -> bool {
        let Some(peer) = self.chat(chat_id).map(|c| c.peer.clone()) else { return false };
        let Some(i) = peer.strip_prefix("g:").and_then(|id| self.big_at(id)) else { return false };
        let (Some(mine), Some(v)) = (self.big[i].mine, self.vault.as_mut()) else { return false };
        let mut chain = SendChain::from_export(&mine).expect("36 byte");
        let mb = self.big[i].mailbox();
        let sender = v.mailbox();
        let m = chain.encrypt(&v.identity(), &mb, text.as_bytes());
        self.big[i].mine = Some(chain.export());
        self.gout.push((mb, [&[GROUP_BLOB][..], &mb, &sender, &m].concat()));
        let now = self.now;
        if let Some(c) = self.chat_mut(chat_id) {
            c.msgs.push(Msg { mine: true, text: text.to_string(), t: now, ..Msg::default() });
        }
        true
    }

    /// Una busta di gruppo arrivata dalla cassetta: si apre con la catena di chi l'ha scritta.
    pub fn receive_group_blob(&mut self, blob: &[u8]) -> bool {
        let (Some(mb), Some(sender), Some(msg)) = (blob.get(1..33), blob.get(33..65), blob.get(65..)) else { return false };
        let Some(i) = self.big.iter().position(|b| b.mailbox()[..] == *mb) else { return false };
        // Annuncio di catena (17): chi scrive si presenta con le sue chiavi.
        if blob[0] == ANNOUNCE {
            let (secret, gmb) = (self.big[i].secret, self.big[i].mailbox());
            let Some((who, chain)) = read_announce(&secret, &gmb, &blob[33..]) else { return false };
            let me = self.vault.as_ref().map(|v| v.address()).unwrap_or_default();
            let addr = hex(&who.address());
            if addr != me {
                self.big[i].chains.retain(|c| c.0 != addr);
                self.big[i].chains.push((addr, chain, who.sign));
            }
            return true;
        }
        let sender = hex(sender);
        let Some(j) = self.big[i].chains.iter().position(|c| c.0 == sender) else { return false };
        let sign = self.big[i].chains[j].2;
        let mut chain = RecvChain::from_export(&self.big[i].chains[j].1).expect("36 byte");
        let ad = self.big[i].mailbox();
        let Ok(pt) = chain.decrypt(&sign, &ad, msg).map_err(|_| ()) else { return false };
        self.big[i].chains[j].1 = chain.export();
        let Ok(text) = String::from_utf8(pt) else { return false };
        let peer = alloc::format!("g:{}", self.big[i].id);
        let from = self.chats.iter().find(|c| c.peer == sender).map_or_else(|| sender[..8].to_string(), |c| c.name.clone());
        let name = self.chats.iter().find(|c| c.peer == peer).map(|c| c.name.clone()).unwrap_or_default();
        self.receive(Chan::Trama, &peer, &name, &alloc::format!("{from}: {text}"));
        true
    }

    /// Cassetta di gruppo da leggere: (indirizzo, segreto, da quale numero) per ogni gruppo grande.
    pub fn group_boxes(&self) -> Vec<([u8; 32], [u8; 32], u32)> {
        self.big.iter().map(|b| (b.mailbox(), b.secret, b.since)).collect()
    }

    /// Il relay dice fin dove si è letto.
    pub fn group_read_to(&mut self, mb: &[u8; 32], next: u32) {
        if let Some(b) = self.big.iter_mut().find(|b| b.mailbox() == *mb) {
            b.since = b.since.max(next);
        }
    }

    /// Messaggi di servizio dei gruppi grandi arrivati da `from`.
    pub(crate) fn big_control(&mut self, from: &str, rest: &str) -> bool {
        let mut ch = rest.chars();
        let kind = ch.next();
        let body = ch.as_str();
        // Prechiavi (firmate da chi le possiede): si ricordano e basta, non aprono conversazioni.
        if kind == Some('B') {
            let Some(v) = self.vault.as_mut() else { return false };
            return body.split(' ').filter_map(|code| v.accept_invite(code)).count() > 0;
        }
        // Meglio non fidarsi di chi non è nell'elenco.
        if !self.chats.iter().any(|c| c.peer == from) {
            return false;
        }
        match kind {
            Some('G') => {
                let mut p = body.splitn(4, KTAG);
                let (Some(id), Some(name), Some(members), Some(sec)) = (p.next(), p.next(), p.next(), p.next()) else { return false };
                let Some(secret) = unhex(sec).and_then(|s| <[u8; 32]>::try_from(s).ok()) else { return false };
                if self.big_at(id).is_some() {
                    return true;
                }
                let me = self.vault.as_ref().map(|v| v.address()).unwrap_or_default();
                let others: Vec<String> = members.split(',').filter(|m| !m.is_empty() && *m != me).map(String::from).collect();
                let chat = self.add(Chan::Trama, name, &alloc::format!("g:{id}"));
                if let Some(c) = self.chat_mut(chat) {
                    c.members = others.clone();
                }
                self.big.push(Big { id: id.to_string(), secret, since: 0, mine: None, chains: Vec::new() });
                self.share_chain(id);
                true
            }
            Some('R') => {
                let mut p = body.splitn(3, KTAG);
                let (Some(id), Some(members), Some(sec)) = (p.next(), p.next(), p.next()) else { return false };
                let Some(secret) = unhex(sec).and_then(|s| <[u8; 32]>::try_from(s).ok()) else { return false };
                let Some(i) = self.big_at(id) else { return false };
                let me = self.vault.as_ref().map(|v| v.address()).unwrap_or_default();
                // Solo chi è nel gruppo lo cambia, e io devo essere ancora nell'elenco.
                let list: Vec<String> = members.split(',').filter(|m| !m.is_empty()).map(String::from).collect();
                let peer = alloc::format!("g:{id}");
                let Some(chat) = self.chats.iter().find(|c| c.peer == peer).map(|c| c.id) else { return false };
                if !list.contains(&me) || !list.iter().any(|m| m == from) || !self.chat(chat).is_some_and(|c| c.members.iter().any(|m| m == from)) {
                    return false;
                }
                let others: Vec<String> = list.into_iter().filter(|m| *m != me).collect();
                self.rekey(i, secret, &others);
                if let Some(c) = self.chat_mut(chat) {
                    c.members = others;
                }
                true
            }
            _ => false,
        }
    }
}
