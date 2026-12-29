//! Telefonate SIP (RFC 3261) su UDP: registrazione con password, chiamate fatte e ricevute, chiudi,
//! rifiuta, occupato. Solo messaggi: chi lo usa passa quelli arrivati (`ricevi`), il tempo (`tick`) e
//! spedisce quelli di `fuori`. La voce è in `rtp`. Non c'è ancora la cifratura (TLS, SRTP): come un
//! telefono fisso, chi sta sulla linea può ascoltare.
#![cfg_attr(not(test), no_std)]
extern crate alloc;

mod md5;
pub mod rtp;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// Account: server (dominio), utente, password.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Conto {
    pub server: String,
    pub utente: String,
    pub password: String,
}

/// Dove mandare la voce e come.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Media {
    pub ip: [u8; 4],
    pub porta: u16,
    /// A-law, se no µ-law.
    pub a: bool,
    /// Tipo RTP dei toni, se l'altro li accetta.
    pub toni: Option<u8>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Evento {
    Registrato,
    /// Registrazione rifiutata, o il server non risponde.
    Fallito(&'static str),
    Squilla(String),
    Risposto(Media),
    Chiuso(&'static str),
}

/// La chiamata in corso.
#[derive(Default)]
struct Dialogo {
    id: String,
    /// Intestazioni `From` e `To` come vanno nelle nostre richieste, etichette comprese.
    da: String,
    a: String,
    /// Dove mandare le richieste (il `Contact` dell'altro) e la strada (`Route`).
    meta: String,
    strada: Vec<String>,
    cseq: u32,
    entrante: bool,
    su: bool,
    /// Ricevuta una risposta provvisoria: ora si può annullare.
    squilla: bool,
    annulla: bool,
    /// L'abbiamo messa in attesa.
    ferma: bool,
    /// Entrante: la richiesta a cui si risponde, e la sua voce.
    invito: String,
    media: Option<Media>,
    /// Il ramo del nostro INVITE: serve per CANCEL e per l'ACK di un rifiuto.
    ramo: String,
}

/// Un messaggio da ripetere finché non arriva risposta (UDP perde).
struct Attesa {
    testo: String,
    cseq: String,
    id: String,
    prossimo: u64,
    passo: u64,
    fine: u64,
}

pub struct Sip {
    pub conto: Conto,
    /// Il nostro indirizzo, come lo vede il server appena lo dice.
    locale: (String, u16),
    porta_voce: u16,
    ora: u64,
    seme: u64,
    reg_id: String,
    reg_cseq: u32,
    pub registrato: bool,
    rinnova: u64,
    dlg: Option<Dialogo>,
    attese: Vec<Attesa>,
    /// Messaggi da spedire al server.
    pub fuori: Vec<String>,
    pub eventi: Vec<Evento>,
}

/// Il valore della prima intestazione `nome` (o della sua forma corta).
fn testa<'a>(m: &'a str, nome: &'static str) -> Option<&'a str> {
    teste(m, nome).next()
}

fn teste<'a>(m: &'a str, nome: &'static str) -> impl Iterator<Item = &'a str> {
    let corta = match nome {
        "Via" => "v",
        "From" => "f",
        "To" => "t",
        "Call-ID" => "i",
        "Contact" => "m",
        "Content-Length" => "l",
        _ => nome,
    };
    m.lines().skip(1).take_while(|l| !l.is_empty()).filter_map(move |l| {
        let (k, v) = l.split_once(':')?;
        (k.trim().eq_ignore_ascii_case(nome) || k.trim().eq_ignore_ascii_case(corta)).then_some(v.trim())
    })
}

/// Parametro `nome=valore` di un'intestazione, con o senza virgolette.
fn parametro<'a>(v: &'a str, nome: &str) -> Option<&'a str> {
    let mut da = 0;
    loop {
        let i = da + v[da..].find(nome)?;
        da = i + nome.len();
        let prima = v[..i].chars().next_back();
        if let Some(r) = v[da..].strip_prefix('=').filter(|_| matches!(prima, None | Some(';' | ',' | ' '))) {
            return match r.strip_prefix('"') {
                Some(r) => r.split('"').next(),
                None => r.split([';', ',', ' ', '>']).next(),
            };
        }
    }
}

/// L'indirizzo fra `<>`, o tutto fino al primo `;`.
fn uri(v: &str) -> &str {
    match v.split_once('<') {
        Some((_, r)) => r.split('>').next().unwrap_or(r),
        None => v.split(';').next().unwrap_or(v).trim(),
    }
}

/// Chi chiama: la parte prima della `@`.
fn numero(v: &str) -> String {
    let u = uri(v);
    let u = u.split_once(':').map_or(u, |x| x.1);
    u.split(['@', ';']).next().unwrap_or(u).into()
}

fn ipv4(s: &str) -> Option<[u8; 4]> {
    let mut o = [0; 4];
    let mut it = s.trim().split('.');
    for b in &mut o {
        *b = it.next()?.parse().ok()?;
    }
    it.next().is_none().then_some(o)
}

/// La voce offerta in un SDP: indirizzo, porta e il primo G.711 nell'ordine dell'altro.
fn media(m: &str) -> Option<Media> {
    let corpo = m.split_once("\r\n\r\n")?.1;
    let ip = ipv4(corpo.lines().find_map(|l| l.strip_prefix("c=IN IP4 "))?.split('/').next()?)?;
    let mut riga = corpo.lines().find_map(|l| l.strip_prefix("m=audio "))?.split(' ');
    let porta = riga.next()?.parse().ok()?;
    let a = riga.skip(1).find_map(|t| match t {
        "8" => Some(true),
        "0" => Some(false),
        _ => None,
    })?;
    let toni = corpo.lines().find_map(|l| {
        let (tipo, nome) = l.strip_prefix("a=rtpmap:")?.split_once(' ')?;
        nome.starts_with("telephone-event/8000").then(|| tipo.parse().ok())?
    });
    Some(Media { ip, porta, a, toni })
}

impl Sip {
    /// `locale`: il nostro indirizzo in rete; `porta_voce`: dove si ascolta l'RTP; `seme` a caso.
    pub fn new(conto: Conto, locale: ([u8; 4], u16), porta_voce: u16, seme: u64) -> Sip {
        let [a, b, c, d] = locale.0;
        let mut s = Sip {
            conto,
            locale: (format!("{a}.{b}.{c}.{d}"), locale.1),
            porta_voce,
            ora: 0,
            seme: seme | 1,
            reg_id: String::new(),
            reg_cseq: 0,
            registrato: false,
            rinnova: 0,
            dlg: None,
            attese: Vec::new(),
            fuori: Vec::new(),
            eventi: Vec::new(),
        };
        s.reg_id = s.caso();
        s
    }

    /// Lettere a caso per etichette e identificativi (xorshift).
    fn caso(&mut self) -> String {
        self.seme ^= self.seme << 13;
        self.seme ^= self.seme >> 7;
        self.seme ^= self.seme << 17;
        format!("{:016x}", self.seme)
    }

    fn contatto(&self) -> String {
        format!("<sip:{}@{}:{}>", self.conto.utente, self.locale.0, self.locale.1)
    }

    fn io(&self) -> String {
        format!("<sip:{}@{}>", self.conto.utente, self.conto.server)
    }

    fn via(&self, ramo: &str) -> String {
        format!("SIP/2.0/UDP {}:{};rport;branch={ramo}", self.locale.0, self.locale.1)
    }

    /// Spedisce una richiesta e la tiene da ripetere.
    fn manda(&mut self, testo: String) {
        let (cseq, id) = (testa(&testo, "CSeq").unwrap_or("").into(), testa(&testo, "Call-ID").unwrap_or("").into());
        self.fuori.push(testo.clone());
        self.attese.push(Attesa { testo, cseq, id, prossimo: self.ora + 500, passo: 500, fine: self.ora + 32_000 });
    }

    #[allow(clippy::too_many_arguments)]
    fn richiesta(&mut self, metodo: &str, meta: &str, da: &str, a: &str, id: &str, cseq: u32, ramo: &str, extra: &str, corpo: &str) -> String {
        let tipo = if corpo.is_empty() { "" } else { "Content-Type: application/sdp\r\n" };
        format!(
            "{metodo} {meta} SIP/2.0\r\nVia: {}\r\nMax-Forwards: 70\r\nFrom: {da}\r\nTo: {a}\r\nCall-ID: {id}\r\nCSeq: {cseq} {metodo}\r\nUser-Agent: HaikuOS\r\n{extra}{tipo}Content-Length: {}\r\n\r\n{corpo}",
            self.via(ramo),
            corpo.len()
        )
    }

    fn ramo(&mut self) -> String {
        format!("z9hG4bK{}", self.caso())
    }

    /// Ci si presenta al server (e si ripete prima che scada).
    pub fn registra(&mut self) {
        self.reg_cseq += 1;
        let (ramo, tag) = (self.ramo(), self.caso());
        let (io, meta, id) = (self.io(), format!("sip:{}", self.conto.server), self.reg_id.clone());
        let extra = format!("Contact: {}\r\nExpires: 300\r\n", self.contatto());
        let m = self.richiesta("REGISTER", &meta, &format!("{io};tag={tag}"), &io, &id, self.reg_cseq, &ramo, &extra, "");
        self.rinnova = self.ora + 60_000;
        self.manda(m);
    }

    fn sdp(&self) -> String {
        let ip = &self.locale.0;
        // La versione cresce a ogni nuova offerta; in attesa la voce va solo in là.
        let (versione, verso) = self.dlg.as_ref().map_or((1, "sendrecv"), |d| (d.cseq + 1, if d.ferma { "sendonly" } else { "sendrecv" }));
        format!("v=0\r\no=haiku 1 {versione} IN IP4 {ip}\r\ns=-\r\nc=IN IP4 {ip}\r\nt=0 0\r\nm=audio {} RTP/AVP 8 0 101\r\na=rtpmap:8 PCMA/8000\r\na=rtpmap:0 PCMU/8000\r\na=rtpmap:101 telephone-event/8000\r\na=fmtp:101 0-15\r\na=ptime:20\r\na={verso}\r\n", self.porta_voce)
    }

    pub fn in_chiamata(&self) -> bool {
        self.dlg.is_some()
    }

    pub fn chiama(&mut self, num: &str) -> bool {
        if self.dlg.is_some() || num.is_empty() {
            return false;
        }
        // `#` in un indirizzo va scritto in codice.
        let meta = format!("sip:{}@{}", num.replace('#', "%23"), self.conto.server);
        let (tag, id, ramo) = (self.caso(), self.caso(), self.ramo());
        let d = Dialogo { id, da: format!("{};tag={tag}", self.io()), a: format!("<{meta}>"), meta, cseq: 1, ramo, ..Dialogo::default() };
        let m = self.richiesta("INVITE", &d.meta, &d.da, &d.a, &d.id, 1, &d.ramo, &format!("Contact: {}\r\n", self.contatto()), &self.sdp());
        self.dlg = Some(d);
        self.manda(m);
        true
    }

    /// Mette in attesa la chiamata in piedi, o la riprende: si rifà l'offerta, così l'altro (o il centralino) lo sa.
    pub fn attesa(&mut self, si: bool) {
        let ramo = self.ramo();
        let contatto = self.contatto();
        let Some(d) = self.dlg.as_mut().filter(|d| d.su && d.ferma != si) else { return };
        (d.ferma, d.cseq, d.ramo) = (si, d.cseq + 1, ramo.clone());
        let strada: String = d.strada.iter().map(|r| format!("Route: {r}\r\n")).collect();
        let (meta, da, a, id, c) = (d.meta.clone(), d.da.clone(), d.a.clone(), d.id.clone(), d.cseq);
        let m = self.richiesta("INVITE", &meta, &da, &a, &id, c, &ramo, &format!("{strada}Contact: {contatto}\r\n"), &self.sdp());
        self.manda(m);
    }

    /// Risposta a una richiesta arrivata.
    fn risposta(&self, req: &str, stato: &str, tag: &str, extra: &str, corpo: &str) -> String {
        let mut r = format!("SIP/2.0 {stato}\r\n");
        for h in ["Via", "Record-Route", "From", "To", "Call-ID", "CSeq"] {
            for v in teste(req, h) {
                let t = if h == "To" && !tag.is_empty() && parametro(v, "tag").is_none() { format!(";tag={tag}") } else { String::new() };
                r += &format!("{h}: {v}{t}\r\n");
            }
        }
        let tipo = if corpo.is_empty() { "" } else { "Content-Type: application/sdp\r\n" };
        r + &format!("{extra}{tipo}Content-Length: {}\r\n\r\n{corpo}", corpo.len())
    }

    /// Nostra etichetta nella chiamata entrante.
    fn mia_tag(&self) -> String {
        self.dlg.as_ref().and_then(|d| parametro(&d.da, "tag")).unwrap_or("").into()
    }

    pub fn rispondi(&mut self) {
        let Some(d) = self.dlg.as_ref().filter(|d| d.entrante && !d.su) else { return };
        let Some(media) = d.media else { return };
        let (invito, tag) = (d.invito.clone(), self.mia_tag());
        let r = self.risposta(&invito, "200 OK", &tag, &format!("Contact: {}\r\n", self.contatto()), &self.sdp());
        // La risposta si ripete finché non arriva l'ACK.
        self.manda(r);
        if let Some(d) = &mut self.dlg {
            d.su = true;
        }
        self.eventi.push(Evento::Risposto(media));
    }

    /// Una richiesta dentro la chiamata in piedi (ACK, BYE).
    fn dentro(&mut self, metodo: &str, cseq: u32) -> Option<String> {
        let ramo = self.ramo();
        let d = self.dlg.as_ref()?;
        let (meta, da, a, id) = (d.meta.clone(), d.da.clone(), d.a.clone(), d.id.clone());
        let strada: String = d.strada.iter().map(|r| format!("Route: {r}\r\n")).collect();
        Some(self.richiesta(metodo, &meta, &da, &a, &id, cseq, &ramo, &strada, ""))
    }

    /// Chiude, rifiuta o annulla, secondo dove siamo. Non genera eventi: l'ha deciso chi chiama.
    pub fn chiudi(&mut self) {
        let Some(d) = self.dlg.as_mut() else { return };
        if d.su {
            d.cseq += 1;
            let c = d.cseq;
            if let Some(m) = self.dentro("BYE", c) {
                self.manda(m);
            }
            self.dlg = None;
        } else if d.entrante {
            let (invito, tag) = (d.invito.clone(), self.mia_tag());
            let r = self.risposta(&invito, "603 Decline", &tag, "", "");
            self.fuori.push(r);
            self.dlg = None;
        } else {
            d.annulla = true;
            if d.squilla {
                self.cancel();
            }
        }
    }

    fn cancel(&mut self) {
        let Some(d) = self.dlg.as_ref() else { return };
        let a = format!("<{}>", d.meta);
        let (meta, da, id, c, ramo) = (d.meta.clone(), d.da.clone(), d.id.clone(), d.cseq, d.ramo.clone());
        let m = self.richiesta("CANCEL", &meta, &da, &a, &id, c, &ramo, "", "");
        self.manda(m);
    }

    /// L'intestazione di autorizzazione per la sfida di `r` (401 o 407).
    fn autorizza(&mut self, r: &str, metodo: &str, meta: &str) -> Option<String> {
        let (sfida, nome) = match testa(r, "WWW-Authenticate") {
            Some(s) => (s, "Authorization"),
            None => (testa(r, "Proxy-Authenticate")?, "Proxy-Authorization"),
        };
        let sfida = sfida.strip_prefix("Digest ")?;
        if parametro(sfida, "algorithm").is_some_and(|a| !a.eq_ignore_ascii_case("MD5")) {
            return None;
        }
        let (realm, nonce) = (parametro(sfida, "realm")?, parametro(sfida, "nonce")?);
        let c = &self.conto;
        let ha1 = md5::hex(format!("{}:{realm}:{}", c.utente, c.password).as_bytes());
        let ha2 = md5::hex(format!("{metodo}:{meta}").as_bytes());
        let utente = c.utente.clone();
        let (resp, qop) = match parametro(sfida, "qop") {
            Some(q) if q.split(',').any(|q| q.trim() == "auth") => {
                let cn = self.caso();
                (md5::hex(format!("{ha1}:{nonce}:00000001:{cn}:auth:{ha2}").as_bytes()), format!(", qop=auth, nc=00000001, cnonce=\"{cn}\""))
            }
            _ => (md5::hex(format!("{ha1}:{nonce}:{ha2}").as_bytes()), String::new()),
        };
        let opaco = parametro(sfida, "opaque").map_or(String::new(), |o| format!(", opaque=\"{o}\""));
        Some(format!("{nome}: Digest username=\"{utente}\", realm=\"{realm}\", nonce=\"{nonce}\", uri=\"{meta}\", response=\"{resp}\", algorithm=MD5{qop}{opaco}\r\n"))
    }

    /// La stessa richiesta con la password, col numero successivo.
    fn con_password(&mut self, req: &str, r: &str) -> Option<(String, u32, String)> {
        let mut riga = req.split(' ');
        let (metodo, meta) = (riga.next()?, riga.next()?);
        let auth = self.autorizza(r, metodo, meta)?;
        let cseq: u32 = testa(req, "CSeq")?.split(' ').next()?.parse::<u32>().ok()? + 1;
        let ramo = self.ramo();
        let (inizio, corpo) = req.split_once("\r\n\r\n")?;
        let mut m = String::new();
        for l in inizio.split("\r\n") {
            if l.starts_with("Via:") {
                m += &format!("Via: {}\r\n", self.via(&ramo));
            } else if l.starts_with("CSeq:") {
                m += &format!("CSeq: {cseq} {metodo}\r\n{auth}");
            } else {
                m += l;
                m += "\r\n";
            }
        }
        m += "\r\n";
        m += corpo;
        Some((m, cseq, ramo))
    }

    /// Il server ci dice da dove ci vede (dietro un router): da lì in poi ci presentiamo così.
    fn impara(&mut self, r: &str) -> bool {
        let Some(via) = testa(r, "Via") else { return false };
        let ip = parametro(via, "received").unwrap_or(&self.locale.0);
        let porta = parametro(via, "rport").and_then(|p| p.parse().ok()).unwrap_or(self.locale.1);
        let nuovo = (String::from(ip), porta);
        let cambia = nuovo != self.locale;
        self.locale = nuovo;
        cambia
    }

    /// Un messaggio arrivato dal server.
    pub fn ricevi(&mut self, m: &str) {
        match m.strip_prefix("SIP/2.0 ") {
            Some(r) => self.arrivata_risposta(m, r.get(..3).and_then(|c| c.parse().ok()).unwrap_or(0)),
            None => self.arrivata_richiesta(m),
        }
    }

    fn arrivata_risposta(&mut self, r: &str, stato: u16) {
        let (Some(cseq), Some(id)) = (testa(r, "CSeq"), testa(r, "Call-ID")) else { return };
        let metodo = cseq.split(' ').nth(1).unwrap_or("");
        let qui = self.attese.iter().position(|a| a.cseq == cseq && a.id == id);
        if stato < 200 {
            // Provvisoria: basta ripetere.
            if let Some(i) = qui {
                self.attese[i].prossimo = u64::MAX;
                self.attese[i].fine = self.ora + 180_000;
            }
            let mut annulla = false;
            if let Some(d) = self.dlg.as_mut().filter(|d| d.id == id && metodo == "INVITE") {
                annulla = d.annulla && !d.squilla;
                d.squilla = true;
            }
            if annulla {
                self.cancel();
            }
            return;
        }
        let req = qui.map(|i| self.attese.remove(i).testo);
        match metodo {
            "REGISTER" => {
                let Some(req) = req else { return };
                if stato / 100 == 2 {
                    if self.impara(r) {
                        return self.registra();
                    }
                    let dura: u64 = testa(r, "Expires").or_else(|| testa(r, "Contact").and_then(|c| parametro(c, "expires"))).and_then(|v| v.parse().ok()).unwrap_or(300);
                    self.rinnova = self.ora + dura.clamp(20, 600) * 800;
                    if !core::mem::replace(&mut self.registrato, true) {
                        self.eventi.push(Evento::Registrato);
                    }
                } else if matches!(stato, 401 | 407) && !req.contains("Authorization:") {
                    if let Some((m, cseq, _)) = self.con_password(&req, r) {
                        self.reg_cseq = cseq;
                        self.manda(m);
                    }
                } else {
                    self.registrato = false;
                    self.eventi.push(Evento::Fallito(if matches!(stato, 401 | 403 | 407) { "Utente o password non accettati" } else { "Il server ha rifiutato" }));
                }
            }
            "INVITE" => self.risposta_invito(r, stato, id, req),
            "BYE" if matches!(stato, 401 | 407) => {
                if let Some(req) = req.filter(|q| !q.contains("Authorization:")) {
                    if let Some((m, ..)) = self.con_password(&req, r) {
                        self.manda(m);
                    }
                }
            }
            _ => {}
        }
    }

    fn risposta_invito(&mut self, r: &str, stato: u16, id: &str, req: Option<String>) {
        let Some(d) = self.dlg.as_mut().filter(|d| d.id == id && (!d.entrante || d.su)) else { return };
        let a: String = testa(r, "To").unwrap_or("").into();
        if stato < 300 {
            // Alla prima risposta si impara dove stare; quella a un'attesa non cambia la strada.
            if !d.su {
                d.a = a;
                d.meta = testa(r, "Contact").map(uri).map_or_else(|| d.meta.clone(), String::from);
                d.strada = teste(r, "Record-Route").map(String::from).collect();
                d.strada.reverse();
            }
            let (c, primo, annulla) = (d.cseq, !d.su, d.annulla);
            d.su = true;
            // L'ACK a ogni 200 ricevuto, anche ripetuto.
            if let Some(m) = self.dentro("ACK", c) {
                self.fuori.push(m);
            }
            if annulla {
                return self.chiudi();
            }
            if primo {
                match media(r) {
                    Some(m) => self.eventi.push(Evento::Risposto(m)),
                    None => {
                        self.chiudi();
                        self.eventi.push(Evento::Chiuso("Nessuna voce in comune"));
                    }
                }
            }
            return;
        }
        // Un rifiuto si conferma con lo stesso ramo dell'invito.
        let Some(req) = req else { return };
        let (meta, da, id, c, ramo, annulla, su) = (d.meta.clone(), d.da.clone(), d.id.clone(), d.cseq, d.ramo.clone(), d.annulla, d.su);
        let ack = self.richiesta("ACK", &meta, &da, &a, &id, c, &ramo, "", "");
        self.fuori.push(ack);
        if matches!(stato, 401 | 407) && !annulla && !req.contains("Authorization:") {
            if let Some((m, cseq, ramo)) = self.con_password(&req, r) {
                if let Some(d) = &mut self.dlg {
                    (d.cseq, d.ramo, d.squilla) = (cseq, ramo, false);
                }
                return self.manda(m);
            }
        }
        // Un'attesa rifiutata lascia la chiamata com'era.
        if su {
            return;
        }
        self.dlg = None;
        if !annulla {
            self.eventi.push(Evento::Chiuso(match stato {
                486 | 600 => "Occupato",
                404 | 484 => "Numero inesistente",
                408 | 480 => "Non risponde",
                603 => "Rifiutata",
                402 => "Credito esaurito",
                401 | 403 | 407 => "Chiamata non permessa dal server",
                _ => "Chiamata non riuscita",
            }));
        }
    }

    fn arrivata_richiesta(&mut self, m: &str) {
        let metodo = m.split(' ').next().unwrap_or("");
        let id = testa(m, "Call-ID").unwrap_or("");
        let nostra = self.dlg.as_ref().is_some_and(|d| d.id == id);
        let (stato, extra) = match metodo {
            "ACK" => {
                self.attese.retain(|a| !(a.id == id && a.testo.starts_with("SIP/2.0 ")));
                return;
            }
            "OPTIONS" | "NOTIFY" => ("200 OK", ""),
            "BYE" if nostra => {
                self.dlg = None;
                self.attese.retain(|a| a.id != id);
                self.eventi.push(Evento::Chiuso(""));
                ("200 OK", "")
            }
            "CANCEL" if nostra && self.dlg.as_ref().is_some_and(|d| d.entrante && !d.su) => {
                let (invito, tag) = (self.dlg.as_ref().map(|d| d.invito.clone()).unwrap_or_default(), self.mia_tag());
                let r = self.risposta(&invito, "487 Request Terminated", &tag, "", "");
                self.fuori.push(r);
                self.dlg = None;
                self.eventi.push(Evento::Chiuso(""));
                ("200 OK", "")
            }
            "INVITE" if nostra => {
                // Ripetuto, o un cambio a metà chiamata (l'attesa dell'altro): stessa risposta di prima.
                let su = self.dlg.as_ref().is_some_and(|d| d.su && d.entrante);
                let tag = self.mia_tag();
                let r = if su || self.dlg.as_ref().is_some_and(|d| d.su) {
                    self.risposta(m, "200 OK", &tag, &format!("Contact: {}\r\n", self.contatto()), &self.sdp())
                } else {
                    self.risposta(m, "180 Ringing", &tag, "", "")
                };
                if let (Some(media), Some(true)) = (media(m), self.dlg.as_ref().map(|d| d.su)) {
                    self.eventi.push(Evento::Risposto(media));
                }
                self.fuori.push(r);
                return;
            }
            "INVITE" => {
                let (da, a) = (testa(m, "From").unwrap_or(""), testa(m, "To").unwrap_or(""));
                let tag = self.caso();
                match media(m) {
                    _ if self.dlg.is_some() => ("486 Busy Here", ""),
                    None => ("488 Not Acceptable Here", ""),
                    Some(media) => {
                        self.dlg = Some(Dialogo {
                            id: id.into(),
                            da: format!("{a};tag={tag}"),
                            a: da.into(),
                            meta: testa(m, "Contact").map_or(uri(da), uri).into(),
                            strada: teste(m, "Record-Route").map(String::from).collect(),
                            entrante: true,
                            invito: m.into(),
                            media: Some(media),
                            ..Dialogo::default()
                        });
                        let r = self.risposta(m, "180 Ringing", &tag, "", "");
                        self.fuori.push(r);
                        self.eventi.push(Evento::Squilla(numero(da)));
                        return;
                    }
                }
            }
            "BYE" | "CANCEL" => ("481 Call/Transaction Does Not Exist", ""),
            _ => ("501 Not Implemented", ""),
        };
        let tag = self.caso();
        let r = self.risposta(m, stato, &tag, extra, "");
        self.fuori.push(r);
    }

    /// Il tempo in millisecondi: ripetizioni, scadenze, rinnovo della registrazione.
    pub fn tick(&mut self, ora: u64) {
        self.ora = ora;
        let mut scaduti = Vec::new();
        for a in &mut self.attese {
            if ora >= a.fine {
                scaduti.push(a.cseq.clone());
            } else if ora >= a.prossimo {
                self.fuori.push(a.testo.clone());
                a.passo = (a.passo * 2).min(4_000);
                a.prossimo = ora + a.passo;
            }
        }
        self.attese.retain(|a| ora < a.fine);
        for c in scaduti {
            if c.ends_with("REGISTER") {
                self.registrato = false;
                self.eventi.push(Evento::Fallito("Il server non risponde"));
            } else if c.ends_with("INVITE") && self.dlg.take().is_some() {
                self.eventi.push(Evento::Chiuso("Il server non risponde"));
            }
        }
        if self.reg_cseq > 0 && ora >= self.rinnova {
            self.registra();
        }
    }
}

#[cfg(test)]
mod tests;
