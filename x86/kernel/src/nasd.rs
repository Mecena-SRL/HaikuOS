//! Servizi di rete del NAS: WebDAV su HTTPS (443 di serie) e SFTP su SSH (22 di serie).
//! Ogni giro del ciclo principale: accetta connessioni e le fa avanzare.
//! WebDAV: TLS (`haiku-servertls`), una richiesta HTTP (`haiku_server::http`), `webdav::handle`.
//! SFTP: `haiku-sshd` (SSH 2 con password), file sempre tramite `Gate` (utenti e permessi).
//! Mai bloccante: uno scambio lento non ferma la scrivania.
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;

use haiku_net::{Handle, TcpState};
use haiku_server::http::{self, Parser};
use haiku_server::{webdav, Accounts, Registry, Shares};
use haiku_servertls::Session;

use crate::console::puts;
use crate::{kfs, nic, tlsio};

const DAV: &str = "webdav";
const SFTP: &str = "sftp";
const HNET: &str = "haikunet";
/// Una connessione ferma per più di 60 s si chiude.
const IDLE_MS: i64 = 60_000;
/// Massimo di connessioni aperte insieme (memoria).
const MAX_CONNS: usize = 8;

enum Proto {
    Dav { tls: Session, parser: Parser, answered: bool },
    Ssh { ssh: haiku_sshd::Session, who: Option<haiku_server::Uid> },
    Net(crate::hnet::Hn),
}

struct Conn {
    idx: usize,
    h: Handle,
    proto: Proto,
    /// Byte da spedire che il socket non ha ancora preso.
    out: Vec<u8>,
    last_ms: i64,
}

struct Nasd {
    cfg: Arc<rustls::ServerConfig>,
    acc: Accounts,
    shares: Shares,
    reg: Registry,
    /// Seme della chiave SSH dell'host (resta nel pool).
    ssh_seed: [u8; 32],
    /// Un socket in ascolto per scheda e servizio (0 = WebDAV, 1 = SFTP, 2 = HaikuNet).
    listen: Vec<(usize, Handle, u8)>,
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
        // Una porta cambiata vale subito: si chiudono gli ascolti sulla vecchia, `poll` li riapre sulla nuova.
        if [DAV, SFTP].iter().any(|&id| n.reg.port(id) != reg.port(id)) {
            close_all(n);
        }
        n.acc = acc;
        n.shares = shares;
        n.reg = reg;
        return;
    }
    let Some(id) = nas_identity() else {
        puts("[nasd] niente identità TLS (disco non pronto): servizi di rete spenti\n");
        return;
    };
    let Some(cfg) = nas_config(&id) else { return };
    let ssh_seed = match kfs::read("/sistema/ssh-host.seed").and_then(|v| <[u8; 32]>::try_from(v).ok()) {
        Some(s) => s,
        None => {
            let s = crate::rng::bytes32();
            if !kfs::write("/sistema/ssh-host.seed", &s) {
                puts("[nasd] chiave SSH non salvata: SFTP spento\n");
            }
            s
        }
    };
    unsafe { *core::ptr::addr_of_mut!(NASD) = Some(Nasd { cfg, acc, shares, reg, ssh_seed, listen: Vec::new(), conns: Vec::new() }) };
}

/// Prova in QEMU (feature `nas-test`): utente anna/uno, volume e condivisione «Prova», WebDAV e SFTP accesi.
#[cfg(feature = "nas-test")]
pub fn load() {
    use haiku_server::Access;
    if kfs::PoolStore::volume("Prova").is_none() {
        kfs::create_volume("Prova", 1, 0, None);
    }
    let mut acc = Accounts::new();
    let anna = acc.add_user("anna", "uno", &[7; 16], true).unwrap();
    let mut shares = Shares::default();
    let _ = shares.add(&acc, anna, "Prova", "/volumi/Prova", false);
    let mut reg = Registry::default();
    let _ = reg.set_enabled(&acc, anna, "webdav", true);
    let _ = reg.set_enabled(&acc, anna, "sftp", true);
    let _ = reg.set_enabled(&acc, anna, "haikunet", true);
    let _ = reg.set_enabled(&acc, anna, "firewall", true);
    let _ = reg.set_enabled(&acc, anna, "vpn", true);
    // Chiave del NAS fissa, così il client di prova (wg/examples/client.rs) conosce la pubblica.
    let _ = kfs::write("/sistema/haikunet.key", &[5u8; 32]);
    // Bruno ha password ma non può usare WebDAV e SFTP: prova di «chi può usare».
    let _ = acc.add_user("bruno", "due", &[8; 16], false);
    // Carla può scrivere nella condivisione, ma una cartella è solo di anna e una lei la legge e basta.
    let carla = acc.add_user("carla", "tre", &[9; 16], false).unwrap();
    let _ = shares.set_access(&acc, anna, "Prova", haiku_server::services::Who::User(carla), Access::ReadWrite);
    let mut st = kfs::PoolStore;
    for (d, who) in [("Solo-anna", alloc::vec![(anna, Access::ReadWrite)]), ("Lettura", alloc::vec![(anna, Access::ReadWrite), (carla, Access::Read)])] {
        let d = alloc::format!("/volumi/Prova/{d}");
        let _ = haiku_server::vfs::Store::mkdir(&mut st, &d, Some(anna));
        let _ = haiku_server::vfs::Store::write(&mut st, &alloc::format!("{d}/f.txt"), b"dentro", Some(anna));
        kfs::set_folder_rules(&d, Some(who));
    }
    // Una cartella e un utente con un limite: chi lo supera riceve 507.
    let _ = haiku_server::vfs::Store::mkdir(&mut st, "/volumi/Prova/Stretta", Some(anna));
    kfs::set_space_limit("/volumi/Prova/Stretta", None, 1000);
    kfs::set_space_limit("/volumi/Prova", Some(carla), 3000);
    kfs::prova_cancellati();
    let _ = reg.set_only(&acc, anna, "webdav", alloc::vec![haiku_server::services::Who::User(anna), haiku_server::services::Who::User(carla)]);
    let _ = reg.set_only(&acc, anna, "sftp", alloc::vec![haiku_server::services::Who::User(anna)]);
    // Un NAS già abbinato (chiave segreta [1; 32]); chi ha [3; 32] no.
    crate::hnet::trust_test("Prova", haiku_hnet::public_of(&[1u8; 32]));
    let text = alloc::format!("[condivisioni]\n{}[servizi]\n{}", shares.encode(), reg.encode());
    reload(&acc.encode(), &text);
    puts("[nasd] prova: anna/uno, condivisione Prova, WebDAV e SFTP accesi\n");
}

/// Carica dal disco (avvio).
#[cfg(not(feature = "nas-test"))]
pub fn load() {
    if let (Some(a), Some(s)) = (text("/Library/Accounts"), text("/sistema/server")) {
        reload(&a, &s);
    }
}

fn close_all(n: &mut Nasd) {
    for (idx, h, _) in n.listen.drain(..) {
        nic::with(idx, |i| i.link.tcp_remove(h));
    }
    for c in n.conns.drain(..) {
        nic::with(c.idx, |i| i.link.tcp_remove(c.h));
    }
}

/// Uno dei servizi per gli altri computer è acceso.
pub fn acceso() -> bool {
    st().is_some_and(|n| [DAV, SFTP, HNET].iter().any(|s| n.reg.is_on(s)))
}

/// Un giro: da chiamare dopo `nic::poll_all()`.
pub fn poll() {
    let _t = crate::misure::qui(crate::misure::NAS);
    let Some(n) = st() else { return };
    crate::hotspot::apply(n.reg.is_on("hotspot"), n.reg.is_on("dhcp"));
    let open: Vec<(u8, u16)> = [(DAV, 6u8), (SFTP, 6), (HNET, 6), ("vpn", 17), ("dhcp", 17)].iter().filter(|(id, _)| n.reg.is_on(id)).map(|&(id, p)| (p, n.reg.port(id))).collect();
    crate::vpns::poll(n.reg.is_on("vpn"), n.reg.port("vpn"));
    nic::firewall(n.reg.is_on("firewall"), &open);
    let (dav, sftp, hnet) = (n.reg.is_on(DAV), n.reg.is_on(SFTP), n.reg.is_on(HNET));
    if !dav && !sftp && !hnet {
        if !n.listen.is_empty() || !n.conns.is_empty() {
            close_all(n);
        }
        return;
    }
    let now = nic::now_ms();
    // Un ascolto per scheda con indirizzo e per servizio acceso.
    for idx in 0..nic::all().len() {
        // Dalla VPN client si esce soltanto: chi sta dall'altra parte non vede i servizi di questo NAS.
        if crate::vpn::iface() == Some(idx) {
            continue;
        }
        let has_ip = nic::with(idx, |i| i.link.lease.is_some()).unwrap_or(false);
        for (kind, on, id) in [(0u8, dav, DAV), (1, sftp, SFTP), (2, hnet, HNET)] {
            if has_ip && on && !n.listen.iter().any(|(i, _, k)| *i == idx && *k == kind) {
                let port = n.reg.port(id);
                if let Some(Ok(h)) = nic::with(idx, |i| i.link.tcp_listen(port)) {
                    n.listen.push((idx, h, kind));
                }
            }
        }
    }
    // Un servizio spento chiude il suo ascolto.
    n.listen.retain(|&(idx, h, k)| {
        let keep = [dav, sftp, hnet][k as usize];
        if !keep {
            nic::with(idx, |i| i.link.tcp_remove(h));
        }
        keep
    });
    // Un ascolto che ha ricevuto un client diventa una connessione; ne nasce uno nuovo.
    let mut k = 0;
    while k < n.listen.len() {
        let (idx, h, kind) = n.listen[k];
        let state = nic::with(idx, |i| i.link.tcp(h).state());
        match state {
            Some(TcpState::Listen) | Some(TcpState::SynReceived) => k += 1,
            Some(TcpState::Established) if n.conns.len() < MAX_CONNS => {
                let proto = if kind == 1 {
                    Some(Proto::Ssh { ssh: haiku_sshd::Session::new(n.ssh_seed, crate::rng::bytes32()), who: None })
                } else if kind == 2 {
                    crate::hnet::Hn::new().map(Proto::Net)
                } else {
                    Session::new(n.cfg.clone()).ok().map(|tls| Proto::Dav { tls, parser: Parser::new(), answered: false })
                };
                match proto {
                    Some(mut proto) => {
                        // L'SSH parla per primo (versione e KEXINIT).
                        let out = if let Proto::Ssh { ssh, .. } = &mut proto { ssh.take_out() } else { Vec::new() };
                        n.conns.push(Conn { idx, h, proto, out, last_ms: now });
                    }
                    None => {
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
    let Nasd { acc, shares, conns, reg, .. } = n;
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
        let Some(len) = got.filter(|l| *l > 0) else { break };
        conn.last_ms = now;
        match &mut conn.proto {
            Proto::Dav { tls, .. } => tls.feed(&buf[..len]),
            Proto::Net(hn) => hn.feed(&buf[..len]),
            Proto::Ssh { ssh, who } => {
                let mut store = kfs::PoolStore;
                let mut be = haiku_sshd::backend::GateBackend { acc, shares, store: &mut store, now: now as u32, who: *who, reg: Some(reg) };
                ssh.feed(&buf[..len], &mut be);
                *who = be.who;
            }
        }
    }
    let finished = match &mut conn.proto {
        Proto::Dav { tls, parser, answered } => {
            // Testo in chiaro → richiesta → risposta.
            if !*answered {
                let plain = tls.take_plain();
                if !plain.is_empty() {
                    parser.push(&plain);
                }
                match parser.next() {
                    Ok(Some(req)) => {
                        let mut store = kfs::PoolStore;
                        let res = webdav::handle(acc, shares, &mut store, &req.request(), now as u32, true, Some(reg));
                        tls.send(&http::serialize(&res, req.method == "HEAD"));
                        tls.close();
                        *answered = true;
                    }
                    Ok(None) => {}
                    Err(bad) => {
                        tls.send(&http::bad_response(&bad));
                        tls.close();
                        *answered = true;
                    }
                }
            }
            conn.out.extend(tls.take_cipher());
            tls.done()
        }
        Proto::Ssh { ssh, .. } => {
            conn.out.extend(ssh.take_out());
            ssh.done()
        }
        Proto::Net(hn) => {
            conn.out.extend(hn.take_out());
            hn.done()
        }
    };
    // Byte verso il socket, quanti ne entrano.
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
    if finished && conn.out.is_empty() {
        // Chiude con calma (FIN dopo i dati ancora nel buffer); il socket si libera quando è chiuso.
        nic::with(idx, |i| i.link.tcp(h).close());
    }
    dead || now - conn.last_ms > IDLE_MS
}

/// Identità TLS del NAS: il seme resta nel pool (creato al primo uso), il certificato è
/// autofirmato e vale fino al 2049. I client devono fidarsi dell'impronta, come con SSH.
pub fn nas_identity() -> Option<haiku_servertls::Identity> {
    const FILE: &str = "/nas-tls.seed";
    let seed: [u8; 32] = match crate::kfs::read(FILE).and_then(|v| v.try_into().ok()) {
        Some(s) => s,
        None => {
            let s = crate::rng::bytes32();
            if !crate::kfs::write(FILE, &s) {
                return None;
            }
            s
        }
    };
    Some(haiku_servertls::Identity::new(seed, "haiku-server.local", 1, "261201000000Z", "491201000000Z"))
}

/// Configurazione rustls del server con l'ora dell'RTC.
pub fn nas_config(id: &haiku_servertls::Identity) -> Option<Arc<rustls::ServerConfig>> {
    id.config(Arc::new(tlsio::RtcTime)).ok()
}
