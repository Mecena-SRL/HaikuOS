//! Cosa si fa con un messaggio: consegna (ricevute e rinvio finché non arriva), «letto», risposta,
//! reazione, modifica, cancellazione, inoltro. Sul filo, dentro la busta cifrata:
//! `␇tipo␈numero␈…` (m messaggio, d consegnato, r letto, e modificato, x cancellato, z reazione).
use super::*;

pub const MTAG: char = '\u{7}';
const SEP: char = '\u{8}';
/// Reazioni pronte (a parole: il sistema non ha ancora le emoji).
pub const REACTIONS: [&str; 5] = ["Mi piace", "Cuore", "Ah ah", "Oh", "Grazie"];
/// Attese fra un rinvio e l'altro (minuti), e dopo quanto si smette (quanto il relay tiene le buste).
const RETRY: [u32; 5] = [1, 5, 30, 120, 360];
const GIVE_UP: u32 = 14 * 1440;

pub(crate) fn frame(id: u64, reply: u64, text: &str) -> String {
    format!("{MTAG}m{SEP}{id:x}{SEP}{reply:x}{SEP}{text}")
}

/// (numero, risposta a, testo); un testo senza intestazione ha numero 0.
pub(crate) fn unframe(s: &str) -> (u64, u64, &str) {
    let hex = |x: &str| u64::from_str_radix(x, 16).unwrap_or(0);
    let Some(rest) = s.strip_prefix(MTAG).and_then(|r| r.strip_prefix('m')).and_then(|r| r.strip_prefix(SEP)) else { return (0, 0, s) };
    let mut p = rest.splitn(3, SEP);
    match (p.next(), p.next(), p.next()) {
        (Some(i), Some(r), Some(t)) => (hex(i), hex(r), t),
        _ => (0, 0, s),
    }
}

impl Messaggi {
    pub(crate) fn new_msg_id(&mut self) -> u64 {
        self.vault.as_mut().and_then(|v| u64::from_str_radix(&v.random_id(), 16).ok()).unwrap_or(0)
    }

    pub(crate) fn event_to(&mut self, to: &str, kind: char, id: u64, more: &str) {
        self.push_wire(to, &format!("{MTAG}{kind}{SEP}{id:x}{SEP}{more}"));
    }

    /// Un messaggio di una persona nella chat `peer` (sua o di un gruppo, col nome davanti).
    pub(crate) fn arrive(&mut self, peer: &str, name: &str, from: &str, prefix: &str, framed: &str) {
        let (id, reply, text) = unframe(framed);
        let known = id != 0 && self.chats.iter().any(|c| c.peer == peer && c.msgs.iter().any(|m| m.id == id && !m.mine));
        if !known {
            self.receive(Chan::Trama, peer, name, &format!("{prefix}{text}"));
            let open = self.page;
            let Some(c) = self.chats.iter_mut().find(|c| c.peer == peer) else { return };
            let chat = c.id;
            if let Some(m) = c.msgs.last_mut() {
                (m.id, m.reply, m.by) = (id, reply, from.into());
            }
            if open && self.sel == Some(chat) {
                if id != 0 {
                    self.event_to(from, 'd', id, "");
                }
                self.mark_read();
                return;
            }
        }
        // Anche un doppione si conferma: vuol dire che la prima conferma si è persa.
        if id != 0 {
            self.event_to(from, 'd', id, "");
        }
    }

    /// «Ho letto»: per i messaggi arrivati nella conversazione aperta, se le conferme sono accese.
    pub(crate) fn mark_read(&mut self) {
        let Some(id) = self.sel else { return };
        let mut tell = Vec::new();
        if let Some(c) = self.chats.iter_mut().find(|c| c.id == id && c.chan == Chan::Trama) {
            for m in c.msgs.iter_mut().filter(|m| !m.mine && !m.seen && m.id != 0) {
                m.seen = true;
                tell.push((m.by.clone(), m.id));
            }
        }
        if self.receipts {
            for (to, id) in tell {
                self.event_to(&to, 'r', id, "");
            }
        }
    }

    /// Ricevute, modifiche, cancellazioni e reazioni arrivate da `from`.
    pub(crate) fn event(&mut self, from: &str, rest: &str) -> bool {
        let mut ch = rest.chars();
        let kind = ch.next();
        let mut p = ch.as_str().strip_prefix(SEP).unwrap_or("").splitn(2, SEP);
        let id = u64::from_str_radix(p.next().unwrap_or(""), 16).unwrap_or(0);
        let more = p.next().unwrap_or("");
        if id == 0 {
            return false;
        }
        for c in self.chats.iter_mut().filter(|c| c.peer == from || c.members.iter().any(|m| m == from)) {
            let Some(i) = c.msgs.iter().position(|m| m.id == id) else { continue };
            let m = &mut c.msgs[i];
            match kind {
                Some('d' | 'r') if m.mine => {
                    m.wait.retain(|w| w != from);
                    m.seen |= kind == Some('r') && c.members.is_empty();
                }
                // Si modifica o si cancella solo quello che si è scritto.
                Some('e') if !m.mine && m.by == from && !more.is_empty() => {
                    let prefix = m.text.find(": ").filter(|_| !c.members.is_empty()).map_or(0, |k| k + 2);
                    m.text.truncate(prefix);
                    m.text += more;
                    m.edited = true;
                }
                Some('x') if !m.mine && m.by == from => {
                    c.msgs.remove(i);
                    self.picked = None;
                }
                Some('z') => {
                    m.reacts.retain(|r| r.0 != from);
                    if REACTIONS.contains(&more) {
                        m.reacts.push((from.into(), more.into()));
                    }
                }
                _ => return false,
            }
            self.refresh();
            return true;
        }
        false
    }

    /// Rimanda i messaggi senza conferma di consegna, con attese crescenti. Vero se ne è partito uno.
    pub(crate) fn resend(&mut self) -> bool {
        let now = self.now;
        let mut due: Vec<(String, String)> = Vec::new();
        for c in self.chats.iter_mut().filter(|c| c.chan == Chan::Trama) {
            let head = c.peer.strip_prefix("g:").map(|g| (g.to_string_(), c.name.clone(), c.members.clone()));
            for m in c.msgs.iter_mut().filter(|m| m.mine && !m.wait.is_empty() && now >= m.next && now.saturating_sub(m.t) < GIVE_UP) {
                let bodies = if m.att == 0 {
                    let mut body = frame(m.id, m.reply, &m.text);
                    if let Some((g, name, members)) = &head {
                        body = group_head(g, name, self.vault.as_ref().map(|v| v.address()).unwrap_or_default(), members) + &body;
                    }
                    vec![body]
                } else {
                    self.att_out.iter().find(|a| a.0 == m.id).map(|a| a.1.clone()).unwrap_or_default()
                };
                due.extend(m.wait.iter().flat_map(|w| bodies.iter().map(move |b| (w.clone(), b.clone()))));
                m.next = now + RETRY[usize::from(m.tries).min(RETRY.len() - 1)];
                m.tries = m.tries.saturating_add(1);
            }
        }
        let sent = !due.is_empty();
        for (to, body) in due {
            self.push_wire(&to, &body);
        }
        sent
    }

    fn picked_msg(&self) -> Option<&Msg> {
        self.cur()?.msgs.get(self.picked?)
    }

    /// Voci 100..: quello che si fa col messaggio scelto.
    pub(crate) fn act(&mut self, what: u16) {
        let (Some(i), Some(chat)) = (self.picked, self.sel) else { return };
        let Some(m) = self.picked_msg() else { return };
        let (id, mine, text, scritto) = (m.id, m.mine, plain(&m.text), m.att == 0);
        let Some(c) = self.chat(chat) else { return };
        let to: Vec<String> = if c.members.is_empty() { vec![c.peer.clone()] } else { c.members.clone() };
        match what {
            100 if id != 0 => (self.replying, self.editing) = (Some(id), None),
            101 => self.copy = Some(text),
            102 => {
                self.carry = Some(text);
                (self.sel, self.page) = (None, false);
                self.note = "Scegli a chi inoltrarlo".into();
            }
            103 if mine && id != 0 && scritto => {
                (self.editing, self.replying) = (Some(id), None);
                self.compose = text;
                self.punto = usize::MAX;
            }
            104 if mine && id != 0 => {
                for p in &to {
                    self.event_to(p, 'x', id, "");
                }
                self.drop_msg(chat, i);
            }
            105 => self.drop_msg(chat, i),
            110..=114 if id != 0 => {
                let label = REACTIONS[usize::from(what - 110)];
                let Some(m) = self.chats.iter_mut().find(|c| c.id == chat).and_then(|c| c.msgs.get_mut(i)) else { return };
                let same = m.reacts.iter().any(|r| r.0.is_empty() && r.1 == label);
                m.reacts.retain(|r| !r.0.is_empty());
                if !same {
                    m.reacts.push((String::new(), label.into()));
                }
                for p in &to {
                    self.event_to(p, 'z', id, if same { "" } else { label });
                }
            }
            _ => return,
        }
        self.picked = None;
    }

    fn drop_msg(&mut self, chat: u32, i: usize) {
        if let Some(c) = self.chats.iter_mut().find(|c| c.id == chat).filter(|c| i < c.msgs.len()) {
            c.msgs.remove(i);
        }
    }

    /// Spedisce il testo nuovo del messaggio che si sta modificando.
    pub(crate) fn send_edit(&mut self, id: u64, text: &str) {
        let Some(chat) = self.sel else { return };
        let Some(c) = self.chats.iter_mut().find(|c| c.id == chat) else { return };
        let to: Vec<String> = if c.members.is_empty() { vec![c.peer.clone()] } else { c.members.clone() };
        let Some(m) = c.msgs.iter_mut().find(|m| m.id == id && m.mine) else { return };
        if m.text != text {
            (m.text, m.edited) = (text.into(), true);
            for p in to {
                self.event_to(&p, 'e', id, text);
            }
        }
    }
}

pub(crate) fn group_head(g: &str, name: &str, me: String, members: &[String]) -> String {
    format!("{GTAG}G{g}{GTAG}{name}{GTAG}{me},{}{GTAG}", members.join(","))
}
