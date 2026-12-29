//! IMAP4rev1 (RFC 3501, MOVE RFC 6851, SPECIAL-USE RFC 6154) senza rete: i byte arrivati entrano con `feed`, quelli
//! da mandare escono in `out`, i risultati in `eventi`. Un comando alla volta, in coda.
use super::mime::{b64, leggi, Parsed};
use alloc::collections::VecDeque;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// Una riga di risposta più lunga o un letterale più grande di così è un server guasto.
const MAX_RISPOSTA: usize = 24 << 20;

#[derive(Debug, PartialEq)]
pub enum V {
    A(String),
    S(Vec<u8>),
    L(Vec<V>),
}

impl V {
    fn testo(&self) -> String {
        match self {
            V::A(s) => s.clone(),
            V::S(s) => String::from_utf8_lossy(s).into_owned(),
            V::L(_) => String::new(),
        }
    }
    fn num(&self) -> u32 {
        self.testo().parse().unwrap_or(0)
    }
    fn lista(&self) -> &[V] {
        match self {
            V::L(v) => v,
            _ => &[],
        }
    }
    fn e(&self, s: &str) -> bool {
        matches!(self, V::A(a) if a.eq_ignore_ascii_case(s))
    }
}

/// Una risposta intera (letterali compresi) in testa a `b`: i valori e quanti byte occupa. `None`: non è finita.
pub fn risposta(b: &[u8]) -> Option<(Vec<V>, usize)> {
    let mut pila: Vec<Vec<V>> = alloc::vec![Vec::new()];
    let mut i = 0;
    loop {
        match *b.get(i)? {
            b'\n' => {
                while pila.len() > 1 {
                    let l = pila.pop()?;
                    pila.last_mut()?.push(V::L(l));
                }
                return Some((pila.pop()?, i + 1));
            }
            b' ' | b'\r' => i += 1,
            b'(' => {
                if pila.len() > 24 {
                    return Some((Vec::new(), b.len()));
                }
                pila.push(Vec::new());
                i += 1;
            }
            b')' => {
                if pila.len() > 1 {
                    let l = pila.pop()?;
                    pila.last_mut()?.push(V::L(l));
                }
                i += 1;
            }
            b'"' => {
                let mut s = Vec::new();
                i += 1;
                loop {
                    match *b.get(i)? {
                        b'"' => break,
                        b'\\' => {
                            i += 1;
                            s.push(*b.get(i)?);
                        }
                        b'\n' => return Some((Vec::new(), i + 1)),
                        c => s.push(c),
                    }
                    i += 1;
                }
                i += 1;
                pila.last_mut()?.push(V::S(s));
            }
            b'{' => {
                let z = i + b[i..].iter().position(|&c| c == b'}')?;
                let n: usize = core::str::from_utf8(&b[i + 1..z]).ok().and_then(|s| s.trim_end_matches('+').parse().ok()).unwrap_or(0).min(MAX_RISPOSTA);
                let a = z + b[z..].iter().position(|&c| c == b'\n')? + 1;
                pila.last_mut()?.push(V::S(b.get(a..a + n)?.to_vec()));
                i = a + n;
            }
            _ => {
                // Atomo; fra parentesi quadre stanno anche spazi e parentesi (`BODY[HEADER.FIELDS (TO)]`).
                let (a, mut q) = (i, 0);
                while let Some(&c) = b.get(i) {
                    match c {
                        b'[' => q += 1,
                        b']' => q -= (q > 0) as i32,
                        b'\r' | b'\n' => break,
                        b' ' | b'(' | b')' if q == 0 => break,
                        _ => {}
                    }
                    i += 1;
                }
                b.get(i)?;
                pila.last_mut()?.push(V::A(String::from_utf8_lossy(&b[a..i]).into_owned()));
            }
        }
    }
}

/// Nome di cartella: UTF-7 modificato (RFC 3501 §5.1.3) in testo.
pub fn utf7(s: &str) -> String {
    let (mut o, mut r) = (String::new(), s);
    while let Some(a) = r.find('&') {
        o.push_str(&r[..a]);
        let z = r[a..].find('-').map_or(r.len(), |p| a + p);
        if z == a + 1 {
            o.push('&');
        } else {
            let d = super::mime::unb64(r[a + 1..z].replace(',', "/").as_bytes());
            o.extend(char::decode_utf16(d.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]]))).map(|c| c.unwrap_or('?')));
        }
        r = &r[(z + 1).min(r.len())..];
    }
    o + r
}

/// Stringa fra virgolette per un comando. Niente a capo: non si possono infilare altri comandi.
fn q(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars().filter(|&c| c != '\r' && c != '\n' && c != '\0') {
        if c == '"' || c == '\\' {
            o.push('\\');
        }
        o.push(c);
    }
    o + "\""
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Uso {
    Arrivo,
    Inviata,
    Bozze,
    Cestino,
    Archivio,
    Spam,
    Altro,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Cartella {
    /// Come la chiama il server (per i comandi).
    pub server: String,
    pub nome: String,
    pub uso: Uso,
}

#[derive(Debug)]
pub struct Testata {
    pub uid: u32,
    pub letta: bool,
    pub stella: bool,
    pub p: Parsed,
}

const TESTATE: &str = "(UID FLAGS BODY.PEEK[HEADER.FIELDS (DATE FROM TO CC SUBJECT MESSAGE-ID)])";

#[derive(Debug)]
pub enum Lavoro {
    Cartelle,
    /// Le ultime `quante` della cartella (dalla più vecchia `salta` posti prima della fine).
    Elenco { cartella: String, salta: u32, quante: u32 },
    /// Al più i primi `max` byte del messaggio.
    Corpo { cartella: String, uid: u32, max: u32 },
    Segni { cartella: String, uids: Vec<u32>, segno: &'static str, metti: bool },
    Sposta { cartella: String, uids: Vec<u32>, in_: String },
    Elimina { cartella: String, uids: Vec<u32> },
    Aggiungi { cartella: String, segni: &'static str, dati: Vec<u8> },
    Cerca { cartella: String, parola: String },
    /// Le testate di messaggi precisi (quelli trovati dalla ricerca).
    Testate { cartella: String, uids: Vec<u32> },
    /// Via dalla cartella i messaggi con questo Message-ID (la copia di prima di una bozza).
    Scarta { cartella: String, mid: String },
}

#[derive(Debug)]
pub enum Evento {
    /// Il primo evento dopo l'accesso.
    Cartelle(Vec<Cartella>),
    /// Quanti messaggi ha la cartella, il suo UIDVALIDITY, le testate chieste.
    Elenco { cartella: String, totale: u32, validita: u32, testate: Vec<Testata> },
    /// `letti`: byte arrivati (quanti ne erano stati chiesti = messaggio tagliato).
    Corpo { cartella: String, uid: u32, p: Parsed, letti: u32 },
    Trovati { cartella: String, uids: Vec<u32> },
    Testate { cartella: String, testate: Vec<Testata> },
    Fatto,
    Errore(String),
    /// Password rifiutata: non si riprova da soli.
    Accesso(String),
}

#[derive(PartialEq)]
enum Fase {
    Saluto,
    Capacita,
    Accesso,
    Pronta,
    Morta,
}

pub struct Imap {
    fase: Fase,
    utente: String,
    segreto: String,
    oauth: bool,
    pub tz: i32,
    ent: Vec<u8>,
    n: u32,
    coda: VecDeque<Lavoro>,
    /// Lavoro in corso e a che passo è (0 = SELECT, poi il comando).
    ora: Option<(Lavoro, u8)>,
    scelta: String,
    totale: u32,
    validita: u32,
    ha_move: bool,
    ha_idle: bool,
    /// IDLE: 0 no, 1 chiesto, 2 il server ha detto avanti, 3 mandato DONE. `basta`: chiudere appena si può.
    idle: u8,
    basta: bool,
    /// Il server ha detto, durante IDLE, che la cartella è cambiata.
    pub novita: bool,
    cartelle: Vec<Cartella>,
    testate: Vec<Testata>,
    trovati: Vec<u32>,
    pub eventi: Vec<Evento>,
}

impl Imap {
    pub fn new(utente: &str, segreto: &str, oauth: bool, tz: i32) -> Imap {
        Imap { fase: Fase::Saluto, utente: utente.into(), segreto: segreto.into(), oauth, tz, ent: Vec::new(), n: 0, coda: VecDeque::new(), ora: None, scelta: String::new(), totale: 0, validita: 0, ha_move: false, ha_idle: false, idle: 0, basta: false, novita: false, cartelle: Vec::new(), testate: Vec::new(), trovati: Vec::new(), eventi: Vec::new() }
    }

    pub fn morta(&self) -> bool {
        self.fase == Fase::Morta
    }

    /// Niente in corso né in coda.
    pub fn fermo(&self) -> bool {
        self.fase == Fase::Pronta && self.ora.is_none() && self.coda.is_empty()
    }

    pub fn chiedi(&mut self, l: Lavoro, out: &mut Vec<u8>) {
        self.coda.push_back(l);
        self.smetti(out);
        self.avanti(out);
    }

    /// Se la cartella scelta è `c` e il server sa farlo, si resta in ascolto: la posta nuova arriva subito.
    pub fn attendi(&mut self, c: &str, out: &mut Vec<u8>) {
        if self.ha_idle && self.idle == 0 && self.scelta == c && self.fermo() {
            self.idle = 1;
            self.cmd(out, "IDLE");
        }
    }

    fn smetti(&mut self, out: &mut Vec<u8>) {
        self.basta |= self.idle > 0;
        if self.basta && self.idle == 2 {
            out.extend_from_slice(b"DONE\r\n");
            self.idle = 3;
        }
    }

    fn cmd(&mut self, out: &mut Vec<u8>, c: &str) {
        self.n += 1;
        out.extend_from_slice(format!("a{} {c}\r\n", self.n).as_bytes());
    }

    fn avanti(&mut self, out: &mut Vec<u8>) {
        if self.fase != Fase::Pronta || self.ora.is_some() || self.idle > 0 {
            return;
        }
        let Some(l) = self.coda.pop_front() else { return };
        let c = match &l {
            Lavoro::Cartelle | Lavoro::Aggiungi { .. } => None,
            // Sempre di nuovo: dice quanti messaggi ci sono adesso.
            Lavoro::Elenco { cartella, .. } => Some(cartella.clone()),
            Lavoro::Corpo { cartella, .. } | Lavoro::Segni { cartella, .. } | Lavoro::Sposta { cartella, .. } | Lavoro::Elimina { cartella, .. } | Lavoro::Cerca { cartella, .. } | Lavoro::Testate { cartella, .. } | Lavoro::Scarta { cartella, .. } => Some(cartella.clone()).filter(|c| *c != self.scelta),
        };
        self.ora = Some((l, 0));
        match c {
            Some(c) => {
                self.scelta = c.clone();
                self.cmd(out, &format!("SELECT {}", q(&c)));
            }
            None => self.passo(out),
        }
    }

    /// Il comando vero del lavoro in corso.
    fn passo(&mut self, out: &mut Vec<u8>) {
        let Some((l, p)) = self.ora.take() else { return };
        let lista = |v: &[u32]| v.iter().map(|u| format!("{u}")).collect::<Vec<_>>().join(",");
        let c = match (&l, p) {
            (Lavoro::Cartelle, _) => {
                self.cartelle.clear();
                String::from("LIST \"\" \"*\"")
            }
            (Lavoro::Elenco { salta, quante, .. }, _) => {
                self.testate.clear();
                let fine = self.totale.saturating_sub(*salta);
                if fine == 0 {
                    self.ora = Some((l, 1));
                    return self.chiuso(true, "", out);
                }
                format!("FETCH {}:{fine} {TESTATE}", fine.saturating_sub(*quante) + 1)
            }
            (Lavoro::Testate { uids, .. }, _) => {
                self.testate.clear();
                format!("UID FETCH {} {TESTATE}", lista(uids))
            }
            (Lavoro::Scarta { mid, .. }, 0) => {
                self.trovati.clear();
                format!("UID SEARCH HEADER Message-ID {}", q(mid))
            }
            (Lavoro::Scarta { .. }, 1) => format!("UID STORE {} +FLAGS.SILENT (\\Deleted)", lista(&self.trovati)),
            (Lavoro::Scarta { .. }, _) => String::from("EXPUNGE"),
            (Lavoro::Corpo { uid, max, .. }, _) => format!("UID FETCH {uid} (BODY.PEEK[]<0.{max}>)"),
            (Lavoro::Segni { uids, segno, metti, .. }, _) => format!("UID STORE {} {}FLAGS.SILENT ({segno})", lista(uids), if *metti { '+' } else { '-' }),
            (Lavoro::Sposta { uids, in_, .. }, 0) if self.ha_move => format!("UID MOVE {} {}", lista(uids), q(in_)),
            (Lavoro::Sposta { uids, in_, .. }, 0) => format!("UID COPY {} {}", lista(uids), q(in_)),
            (Lavoro::Sposta { uids, .. } | Lavoro::Elimina { uids, .. }, p) if p == 0 || p == 1 && matches!(l, Lavoro::Sposta { .. }) => format!("UID STORE {} +FLAGS.SILENT (\\Deleted)", lista(uids)),
            (Lavoro::Sposta { .. } | Lavoro::Elimina { .. }, _) => String::from("EXPUNGE"),
            (Lavoro::Aggiungi { cartella, segni, dati }, _) => format!("APPEND {} ({segni}) {{{}}}", q(cartella), dati.len()),
            (Lavoro::Cerca { parola, .. }, _) => {
                self.trovati.clear();
                if parola.is_ascii() {
                    format!("UID SEARCH TEXT {}", q(parola))
                } else {
                    // Il letterale non sincrono non c'è ovunque: la parola va come letterale normale.
                    format!("UID SEARCH CHARSET UTF-8 TEXT {{{}}}", parola.len())
                }
            }
        };
        self.ora = Some((l, p));
        self.cmd(out, &c);
    }

    /// Il server ha risposto con l'esito all'ultimo comando.
    fn chiuso(&mut self, ok: bool, testo: &str, out: &mut Vec<u8>) {
        let Some((l, p)) = self.ora.take() else { return };
        if !ok {
            if p == 0 && !matches!(l, Lavoro::Cartelle | Lavoro::Aggiungi { .. }) {
                self.scelta.clear();
            }
            self.eventi.push(Evento::Errore(testo.into()));
            return self.avanti(out);
        }
        // Il passo dopo di uno spostamento senza MOVE (copia, segna, togli) o di un'eliminazione.
        let ancora = match &l {
            Lavoro::Sposta { .. } => !self.ha_move && p < 2,
            Lavoro::Elimina { .. } => p < 1,
            Lavoro::Scarta { .. } => p < 2 && !self.trovati.is_empty(),
            _ => false,
        };
        if ancora {
            self.ora = Some((l, p + 1));
            return self.passo(out);
        }
        self.eventi.push(match l {
            Lavoro::Cartelle => Evento::Cartelle(core::mem::take(&mut self.cartelle)),
            Lavoro::Elenco { cartella, .. } => Evento::Elenco { cartella, totale: self.totale, validita: self.validita, testate: core::mem::take(&mut self.testate) },
            Lavoro::Testate { cartella, .. } => Evento::Testate { cartella, testate: core::mem::take(&mut self.testate) },
            Lavoro::Cerca { cartella, .. } => Evento::Trovati { cartella, uids: core::mem::take(&mut self.trovati) },
            _ => Evento::Fatto,
        });
        self.avanti(out);
    }

    pub fn feed(&mut self, d: &[u8], out: &mut Vec<u8>) {
        self.ent.extend_from_slice(d);
        let mut fatto = 0;
        while self.fase != Fase::Morta {
            let Some((v, n)) = risposta(&self.ent[fatto..]) else { break };
            fatto += n;
            self.una(v, out);
        }
        self.ent.drain(..fatto);
        if self.ent.len() > MAX_RISPOSTA {
            self.muore("Il server manda dati senza fine");
        }
    }

    fn muore(&mut self, s: &str) {
        self.fase = Fase::Morta;
        self.ent.clear();
        self.eventi.push(Evento::Errore(s.into()));
    }

    fn una(&mut self, v: Vec<V>, out: &mut Vec<u8>) {
        let Some(tag) = v.first().map(V::testo) else { return };
        let resto = |k: usize| v.iter().skip(k).map(V::testo).collect::<Vec<_>>().join(" ");
        if tag == "+" {
            if self.idle > 0 {
                self.idle = 2;
                if self.basta {
                    self.smetti(out);
                }
                return;
            }
            // Il server aspetta il letterale (o, con OAuth, ci dice perché rifiuta).
            match &self.ora {
                Some((Lavoro::Aggiungi { dati, .. }, _)) => {
                    out.extend_from_slice(dati);
                    out.extend_from_slice(b"\r\n");
                }
                Some((Lavoro::Cerca { parola, .. }, _)) => {
                    out.extend_from_slice(parola.as_bytes());
                    out.extend_from_slice(b"\r\n");
                }
                _ => out.extend_from_slice(b"\r\n"),
            }
            return;
        }
        let ok = v.get(1).is_some_and(|x| x.e("OK"));
        if tag == "*" {
            let Some(a) = v.get(1) else { return };
            if a.e("BYE") {
                return self.muore("Il server ha chiuso");
            }
            match self.fase {
                Fase::Saluto if a.e("OK") => {
                    self.fase = Fase::Capacita;
                    self.cmd(out, "CAPABILITY");
                }
                Fase::Saluto if a.e("PREAUTH") => self.fase = Fase::Pronta,
                _ => {}
            }
            if self.idle > 0 && v.get(2).is_some_and(|x| x.e("EXISTS") || x.e("EXPUNGE") || x.e("FETCH")) {
                self.novita = true;
                self.smetti(out);
                return;
            }
            if a.e("CAPABILITY") {
                self.ha_move |= v.iter().any(|x| x.e("MOVE"));
                self.ha_idle |= v.iter().any(|x| x.e("IDLE"));
            } else if a.e("LIST") {
                let segni: Vec<String> = v.get(2).map_or(&[][..], V::lista).iter().map(|x| x.testo().to_ascii_lowercase()).collect();
                let server = v.get(4).map(V::testo).unwrap_or_default();
                if server.is_empty() || segni.iter().any(|s| s == "\\noselect" || s == "\\nonexistent") {
                    return;
                }
                let delim = v.get(3).map(V::testo).unwrap_or_default();
                let nome = utf7(&server);
                let foglia = nome.rsplit(delim.chars().next().unwrap_or('/')).next().unwrap_or(&nome).to_ascii_lowercase();
                // SPECIAL-USE, altrimenti i nomi più comuni.
                const USI: [(Uso, &str, &[&str]); 5] = [
                    (Uso::Inviata, "\\sent", &["sent", "sent items", "sent messages", "inviata", "posta inviata"]),
                    (Uso::Bozze, "\\drafts", &["drafts", "bozze"]),
                    (Uso::Cestino, "\\trash", &["trash", "deleted items", "cestino", "bin"]),
                    (Uso::Archivio, "\\archive", &["archive", "archivio", "archives"]),
                    (Uso::Spam, "\\junk", &["junk", "spam", "junk e-mail", "posta indesiderata"]),
                ];
                let uso = if server.eq_ignore_ascii_case("inbox") {
                    Uso::Arrivo
                } else {
                    USI.iter().find(|u| segni.iter().any(|s| s == u.1)).or_else(|| USI.iter().find(|u| u.2.contains(&foglia.as_str()))).map_or(Uso::Altro, |u| u.0)
                };
                self.cartelle.push(Cartella { nome, server, uso });
            } else if a.e("SEARCH") {
                self.trovati.extend(v[2..].iter().map(V::num).filter(|&n| n > 0));
            } else if v.get(2).is_some_and(|x| x.e("EXISTS")) {
                self.totale = a.num();
            } else if v.get(2).is_some_and(|x| x.e("FETCH")) {
                self.fetch(v.get(3).map_or(&[][..], V::lista));
            } else if a.e("OK") {
                if let Some(n) = v.get(2).and_then(|x| x.testo().strip_prefix("[UIDVALIDITY ").and_then(|s| s.trim_end_matches(']').parse().ok())) {
                    self.validita = n;
                }
            }
            return;
        }
        if self.idle > 0 {
            (self.idle, self.basta) = (0, false);
            // Un server che rifiuta IDLE non lo si richiede.
            self.ha_idle &= ok;
            return self.avanti(out);
        }
        match self.fase {
            Fase::Capacita => {
                self.fase = Fase::Accesso;
                let c = if self.oauth {
                    format!("AUTHENTICATE XOAUTH2 {}", b64(format!("user={}\x01auth=Bearer {}\x01\x01", self.utente, self.segreto).as_bytes()))
                } else {
                    format!("LOGIN {} {}", q(&self.utente), q(&self.segreto))
                };
                self.cmd(out, &c);
            }
            Fase::Accesso if ok => {
                self.fase = Fase::Pronta;
                // Le capacità possono cambiare dopo l'accesso.
                self.cmd(out, "CAPABILITY");
                self.ora = Some((Lavoro::Cartelle, u8::MAX));
            }
            Fase::Accesso => {
                let s = resto(2);
                self.fase = Fase::Morta;
                self.eventi.push(Evento::Accesso(s));
            }
            Fase::Pronta if matches!(self.ora, Some((_, u8::MAX))) => {
                self.ora = None;
                self.coda.push_front(Lavoro::Cartelle);
                self.avanti(out);
            }
            Fase::Pronta => {
                // La risposta al SELECT precede il comando vero.
                let scelta = matches!(&self.ora, Some((l, 0)) if !matches!(l, Lavoro::Cartelle | Lavoro::Aggiungi { .. }));
                if scelta && v.iter().any(|x| x.testo().starts_with("[READ-")) {
                    self.passo(out);
                } else {
                    self.chiuso(ok, &resto(2), out);
                }
            }
            _ => {}
        }
    }

    fn fetch(&mut self, a: &[V]) {
        let (mut uid, mut letta, mut stella, mut testa, mut corpo) = (0, false, false, None, None);
        for c in a.chunks_exact(2) {
            let k = c[0].testo().to_ascii_uppercase();
            if k == "UID" {
                uid = c[1].num();
            } else if k == "FLAGS" {
                letta = c[1].lista().iter().any(|f| f.e("\\Seen"));
                stella = c[1].lista().iter().any(|f| f.e("\\Flagged"));
            } else if let V::S(d) = &c[1] {
                if k.starts_with("BODY[HEADER") {
                    testa = Some(d);
                } else if k.starts_with("BODY[]") {
                    corpo = Some(d);
                }
            }
        }
        match (&self.ora, testa, corpo) {
            (Some((Lavoro::Elenco { .. } | Lavoro::Testate { .. }, _)), Some(d), _) if uid > 0 => self.testate.push(Testata { uid, letta, stella, p: leggi(d, self.tz) }),
            (Some((Lavoro::Corpo { cartella, uid: u, .. }, _)), _, Some(d)) => {
                let e = Evento::Corpo { cartella: cartella.clone(), uid: *u, p: leggi(d, self.tz), letti: d.len() as u32 };
                self.eventi.push(e);
            }
            _ => {}
        }
    }
}
