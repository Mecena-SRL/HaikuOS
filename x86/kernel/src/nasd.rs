//! Servizi di rete del NAS: WebDAV su HTTPS (porta del registro, 443 di serie).
//! Ogni giro del ciclo principale: accetta connessioni, le fa parlare TLS (`haiku-servertls`),
//! legge una richiesta HTTP (`haiku_server::http`), la passa a `webdav::handle` (che controlla
//! utenti e permessi) e rimanda la risposta. Mai bloccante: uno scambio lento non ferma la scrivania.
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;

use haiku_net::{Handle, TcpState};
use haiku_server::http::{self, Parser};
use haiku_server::{webdav, Accounts, Registry, Shares};
use haiku_servertls::Session;

use crate::console::puts;
use crate::{kfs, nic, tlsio};

const SERVICE: &str = "webdav";
/// Una connessione ferma per più di 60 s si chiude.
const IDLE_MS: i64 = 60_000;
/// Massimo di connessioni aperte insieme (memoria).
const MAX_CONNS: usize = 8;

struct Conn {
    idx: usize,
    h: Handle,
    tls: Session,
    parser: Parser,
    /// Byte cifrati da spedire che il socket non ha ancora preso.
    out: Vec<u8>,
    answered: bool,
    last_ms: i64,
}

struct Nasd {
    cfg: Arc<rustls::ServerConfig>,
    acc: Accounts,
    shares: Shares,
    reg: Registry,
    /// Un socket in ascolto per scheda.
    listen: Vec<(usize, Handle)>,
    conns: Vec<Conn>,
}

static mut NASD: Option<Nasd> = None;

fn st() -> Option<&'static mut Nasd> {
    // SAFETY: kernel a un solo core per questo stato; si usa solo dal ciclo della scrivania.
    unsafe { (*core::ptr::addr_of_mut!(NASD)).as_mut() }
}

fn text(path: &str) -> Option<String> {
    kfs::read(path).and_then(|v| String::from_utf8(v).ok())
}

/// (Ri)legge utenti, condivisioni e servizi dal disco. Da chiamare all'avvio e a ogni salvataggio.
pub fn reload(accounts: &str, server: &str) {
    let part = |name: &str| -> &str {
        let Some(i) = server.find(name) else { return "" };
        let rest = &server[i + name.len()..];
        if rest.starts_with('[') {
            return "";
        }
        rest.find("\n[").map_or(rest, |j| &rest[..j + 1])
    };
    let (Ok(acc), Ok(shares), Ok(reg)) = (Accounts::decode(accounts), Shares::decode(part("[condivisioni]\n")), Registry::decode(part("[servizi]\n"))) else {
        puts("[nasd] impostazioni illeggibili: servizi di rete spenti\n");
        return;
    };
    if let Some(n) = st() {
        n.acc = acc;
        n.shares = shares;
        n.reg = reg;
        return;
    }
    let Some(id) = tlsio::nas_identity() else {
        puts("[nasd] niente identità TLS (disco non pronto): servizi di rete spenti\n");
        return;
    };
    let Some(cfg) = tlsio::nas_config(&id) else { return };
    unsafe { *core::ptr::addr_of_mut!(NASD) = Some(Nasd { cfg, acc, shares, reg, listen: Vec::new(), conns: Vec::new() }) };
}

/// Carica dal disco (avvio).
pub fn load() {
    if let (Some(a), Some(s)) = (text("/Library/Accounts"), text("/sistema/server")) {
        reload(&a, &s);
    }
}

fn close_all(n: &mut Nasd) {
    for (idx, h) in n.listen.drain(..) {
        nic::with(idx, |i| i.link.tcp_remove(h));
    }
    for c in n.conns.drain(..) {
        nic::with(c.idx, |i| i.link.tcp_remove(c.h));
    }
}

/// Un giro: da chiamare dopo `nic::poll_all()`.
pub fn poll() {
    let Some(n) = st() else { return };
    if !n.reg.is_on(SERVICE) {
        if !n.listen.is_empty() || !n.conns.is_empty() {
            close_all(n);
        }
        return;
    }
    let now = nic::now_ms();
    let port = n.reg.port(SERVICE);
    // Un ascolto per scheda che ha un indirizzo.
    for idx in 0..nic::all().len() {
        let has_ip = nic::with(idx, |i| i.link.lease.is_some()).unwrap_or(false);
        if has_ip && !n.listen.iter().any(|(i, _)| *i == idx) {
            if let Some(Ok(h)) = nic::with(idx, |i| i.link.tcp_listen(port)) {
                n.listen.push((idx, h));
            }
        }
    }
    // Un ascolto che ha ricevuto un client diventa una connessione; ne nasce uno nuovo.
    let mut k = 0;
    while k < n.listen.len() {
        let (idx, h) = n.listen[k];
        let state = nic::with(idx, |i| i.link.tcp(h).state());
        match state {
            Some(TcpState::Listen) | Some(TcpState::SynReceived) => k += 1,
            Some(TcpState::Established) if n.conns.len() < MAX_CONNS => {
                match Session::new(n.cfg.clone()) {
                    Ok(tls) => n.conns.push(Conn { idx, h, tls, parser: Parser::new(), out: Vec::new(), answered: false, last_ms: now }),
                    Err(_) => {
                        nic::with(idx, |i| i.link.tcp_remove(h));
                    }
                }
                n.listen.remove(k);
            }
            _ => {
                // Troppe connessioni o socket morto: lo si butta, quello nuovo nasce al prossimo giro.
                nic::with(idx, |i| i.link.tcp_remove(h));
                n.listen.remove(k);
            }
        }
    }
    let mut c = 0;
    while c < n.conns.len() {
        if serve(n, c, now) {
            let conn = n.conns.remove(c);
            nic::with(conn.idx, |i| i.link.tcp_remove(conn.h));
        } else {
            c += 1;
        }
    }
}

/// Fa avanzare una connessione. Vero se è finita e va chiusa.
fn serve(n: &mut Nasd, c: usize, now: i64) -> bool {
    let Nasd { acc, shares, conns, .. } = n;
    let conn = &mut conns[c];
    let (idx, h) = (conn.idx, conn.h);
    // Byte dal socket.
    let mut buf = [0u8; 2048];
    loop {
        let got = nic::with(idx, |i| {
            let s = i.link.tcp(h);
            if s.can_recv() { s.recv_slice(&mut buf).ok() } else { None }
        })
        .flatten();
        match got {
            Some(len) if len > 0 => {
                conn.last_ms = now;
                conn.tls.feed(&buf[..len]);
            }
            _ => break,
        }
    }
    // Testo in chiaro → richiesta → risposta.
    if !conn.answered {
        let plain = conn.tls.take_plain();
        if !plain.is_empty() {
            conn.parser.push(&plain);
        }
        match conn.parser.next() {
            Ok(Some(req)) => {
                let mut store = kfs::PoolStore;
                let res = webdav::handle(acc, shares, &mut store, &req.request(), now as u32, true);
                conn.tls.send(&http::serialize(&res, req.method == "HEAD"));
                conn.tls.close();
                conn.answered = true;
            }
            Ok(None) => {}
            Err(bad) => {
                conn.tls.send(&http::bad_response(&bad));
                conn.tls.close();
                conn.answered = true;
            }
        }
    }
    // Byte cifrati verso il socket, quanti ne entrano.
    conn.out.extend(conn.tls.take_cipher());
    if !conn.out.is_empty() {
        let sent = nic::with(idx, |i| {
            let s = i.link.tcp(h);
            if s.can_send() { s.send_slice(&conn.out).unwrap_or(0) } else { 0 }
        })
        .unwrap_or(0);
        if sent > 0 {
            conn.out.drain(..sent);
            conn.last_ms = now;
        }
    }
    let dead = nic::with(idx, |i| matches!(i.link.tcp(h).state(), TcpState::Closed | TcpState::TimeWait | TcpState::LastAck)).unwrap_or(true);
    if conn.tls.done() && conn.out.is_empty() {
        // Chiude con calma (FIN dopo i dati ancora nel buffer); il socket si libera quando è chiuso.
        nic::with(idx, |i| i.link.tcp(h).close());
    }
    dead || now - conn.last_ms > IDLE_MS
}
