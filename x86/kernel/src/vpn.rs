//! VPN client: un tunnel WireGuard come scheda in più della rete unica (docs/rete-fusione.md). La
//! configurazione e le scelte stanno in `haiku_desk::vpn`; crittografia e stretta di mano in `haiku-wg`.
//!
//! La scheda (`WgPort`) cifra e decifra da sé, sopra un socket UDP della rete in uscita: funziona anche
//! quando chi legge tiene il lock della rete (connessioni bloccanti) e dal core di rete. `poll`, dal
//! ciclo principale, accende, spegne, cerca il nome del server e segue la rete in uscita che cambia.
use alloc::boxed::Box;
use alloc::string::String;
use core::net::IpAddr;

use haiku_desk::vpn::{self as scelta, Stato};
use haiku_net::{Handle, MTU};
use haiku_router::fuse::{Class, Medium, Prefer};
use haiku_wg::conf::Conf;
use haiku_wg::{tai64n, Peer, Recv};

use crate::console::puts;
use crate::nic::{self, Port};
use crate::{rng, rtc, timer};

/// Datagrammi in attesa per verso: una finestra TCP intera (64 KB) sta in 46 pacchetti.
const CODA: usize = 64;
/// Tempi di WireGuard: chiavi nuove, attesa fra due avvii, risposta che manca, conferma di ricezione.
const REKEY_MS: u64 = 120_000;
const RETRY_MS: u64 = 5000;
const SILENCE_MS: u64 = 15_000;
const PASSIVE_MS: u64 = 10_000;
/// Il server non risponde da tanto: si ricomincia (il nome può puntare a un altro indirizzo).
const RESTART_MS: u64 = 60_000;

struct Client {
    peer: Peer,
    conf: Conf,
    ep: ([u8; 4], u16),
    /// Scheda in uscita e socket UDP.
    under: Option<(usize, Handle)>,
    port: u16,
    last_init: Option<u64>,
    /// Quando è nata la sessione in uso.
    born: u64,
    last_tx: u64,
    /// Primo pacchetto mandato e non ancora seguito da una risposta; primo ricevuto e non confermato.
    unanswered: Option<u64>,
    unconfirmed: Option<u64>,
    rx: u64,
    tx: u64,
    /// Microsecondi Unix all'accensione: l'ora delle strette di mano deve sempre crescere.
    epoch_us: u64,
}

/// Il tunnel acceso. Si tocca solo sotto il lock della rete (`nic::locked`, `nic::with`, giro delle schede).
static mut CLIENT: Option<Client> = None;

fn client() -> Option<&'static mut Client> {
    // SAFETY: vedi `CLIENT`.
    unsafe { (*core::ptr::addr_of_mut!(CLIENT)).as_mut() }
}

fn now() -> u64 {
    timer::now_us() / 1000
}

impl Client {
    fn send(&mut self, t: u64, d: &[u8]) {
        let Some((idx, h)) = self.under else { return };
        let (ip, port) = self.ep;
        self.last_tx = t;
        self.unconfirmed = None;
        self.tx += d.len() as u64;
        nic::under(idx, |i| {
            if i.link.udp_send(h, ip, port, d).is_err() {
                // Coda piena: si svuota e si riprova.
                i.link.poll(t as i64);
                let _ = i.link.udp_send(h, ip, port, d);
            }
            i.link.poll(t as i64);
        });
    }

    fn ready(&self, t: u64) -> bool {
        self.peer.established(t) && self.unanswered.is_none_or(|u| t.saturating_sub(u) < SILENCE_MS + RETRY_MS)
    }

    /// Stretta di mano quando serve, e i pacchetti vuoti che tengono viva la strada.
    fn timers(&mut self, t: u64) {
        if self.under.is_none() {
            return;
        }
        let mut out = [0u8; 256];
        let up = self.peer.established(t);
        let old = t.saturating_sub(self.born) >= REKEY_MS;
        let silent = self.unanswered.is_some_and(|u| t.saturating_sub(u) >= SILENCE_MS);
        if (!up || old || silent) && self.last_init.is_none_or(|l| t.saturating_sub(l) >= RETRY_MS) {
            self.last_init = Some(t);
            let us = self.epoch_us + timer::now_us();
            if let Ok(n) = self.peer.initiate(rng::bytes32(), tai64n(us / 1_000_000, (us % 1_000_000) as u32 * 1000), &mut out) {
                self.send(t, &out[..n]);
            }
        }
        let ka = self.conf.keepalive as u64 * 1000;
        let due = ka > 0 && t.saturating_sub(self.last_tx) >= ka || self.unconfirmed.is_some_and(|u| t.saturating_sub(u) >= PASSIVE_MS);
        if up && due {
            if let Ok(n) = self.peer.encrypt(t, &[], &mut out) {
                self.send(t, &out[..n]);
            }
        }
    }

    /// Il prossimo pacchetto IP dal tunnel.
    fn recv(&mut self, t: u64, out: &mut [u8; MTU]) -> Option<usize> {
        let (idx, h) = self.under?;
        let (mut buf, mut plain) = ([0u8; 2048], [0u8; 2048]);
        let mut polled = false;
        loop {
            let Some((n, _, _)) = nic::under(idx, |i| i.link.udp_recv(h, &mut buf)).flatten() else {
                if polled {
                    return None;
                }
                polled = true;
                nic::under(idx, |i| i.link.poll(t as i64));
                continue;
            };
            let r = self.peer.receive(rng::bytes32(), t, &buf[..n], &mut plain);
            if r.is_err() {
                continue;
            }
            self.rx += n as u64;
            self.unanswered = None;
            match r {
                Ok(Recv::Reply(d)) => {
                    // Avvio (tipo 1) o risposta (tipo 2) del server: in tutti e due i casi le chiavi sono nuove.
                    self.born = t;
                    let mut m = [0u8; 256];
                    let n = d.len().min(256);
                    m[..n].copy_from_slice(&d[..n]);
                    self.send(t, &m[..n]);
                }
                Ok(Recv::Packet(p)) => {
                    self.unconfirmed.get_or_insert(t);
                    // Dal tunnel passa solo ciò che viene dalle sue reti ed è per noi.
                    let ok = p.len() >= 20 && p.len() <= MTU && p[0] >> 4 == 4 && p[16..20] == self.conf.ip && self.conf.allows([p[12], p[13], p[14], p[15]]);
                    if ok {
                        out[..p.len()].copy_from_slice(p);
                        return Some(p.len());
                    }
                }
                _ => {}
            }
        }
    }
}

struct WgPort;

impl Port for WgPort {
    fn name(&self) -> &'static str {
        "wireguard"
    }
    fn mac(&self) -> [u8; 6] {
        [0; 6]
    }
    fn tx(&mut self, p: &[u8]) -> bool {
        let Some(c) = client() else { return true };
        if p.len() < 20 || !c.conf.allows([p[16], p[17], p[18], p[19]]) {
            return true;
        }
        let (t, mut out) = (now(), [0u8; 2048]);
        if let Ok(n) = c.peer.encrypt(t, p, &mut out) {
            c.unanswered.get_or_insert(t);
            c.send(t, &out[..n]);
        }
        true
    }
    fn rx(&mut self, out: &mut [u8; MTU], _: u64) -> Option<usize> {
        let (c, t) = (client()?, now());
        // Dall'interrupt del timer niente strette di mano: sono lunghe, le fa il prossimo giro normale.
        if !nic::in_background() {
            c.timers(t);
        }
        c.recv(t, out)
    }
    fn ip_only(&self) -> bool {
        true
    }
    fn ready(&self) -> bool {
        client().is_some_and(|c| c.ready(now()))
    }
}

struct Giro {
    iface: Option<usize>,
    /// Ultima scelta vista (`haiku_desk::vpn::gen`).
    gen: u32,
    /// Acceso alle (ms); non prima di (nome non trovato); l'ultima volta che il server ha risposto.
    since: u64,
    wait: u64,
    ok_at: u64,
    was_up: bool,
    stato: Stato,
}

static mut GIRO: Giro = Giro { iface: None, gen: 0, since: 0, wait: 0, ok_at: 0, was_up: false, stato: Stato::Spenta };

fn giro() -> &'static mut Giro {
    // SAFETY: solo dal ciclo principale.
    unsafe { &mut *core::ptr::addr_of_mut!(GIRO) }
}

/// La scheda della VPN client, se c'è: i servizi del NAS non ci ascoltano.
pub fn iface() -> Option<usize> {
    giro().iface
}

fn spegni(g: &mut Giro) {
    nic::locked(|| {
        if let Some((idx, h)) = client().and_then(|c| c.under) {
            nic::under(idx, |i| i.link.udp_remove(h));
        }
        // SAFETY: sotto il lock della rete.
        unsafe { *core::ptr::addr_of_mut!(CLIENT) = None };
        if let Some(n) = g.iface {
            nic::under(n, |i| i.link.set_tunnel(None));
        }
    });
    if g.was_up {
        puts("[rete] vpn: scollegata\n");
    }
    g.was_up = false;
}

fn accendi(g: &mut Giro, conf: &Conf) -> Stato {
    let t = now();
    if nic::uplink().is_none() {
        return Stato::SenzaRete;
    }
    if t < g.wait {
        return g.stato;
    }
    // Il nome del server si cerca fuori dal tunnel, che ancora non c'è.
    let ip = match nic::con(Prefer::Any, || crate::netio::find(&conf.endpoint.0, false)) {
        None => return Stato::Collego,
        Some(Some((IpAddr::V4(ip), _))) => ip.octets(),
        _ => {
            g.wait = now() + 30_000;
            return Stato::SenzaServer;
        }
    };
    let c = Client {
        peer: Peer::new(conf.private, conf.public, conf.psk, rng::u64() as u32),
        conf: conf.clone(),
        ep: (ip, conf.endpoint.1),
        under: None,
        // Lontana dalla 51820 del server VPN di questo computer.
        port: 52_000 + (rng::u64() % 8000) as u16,
        last_init: None,
        born: 0,
        last_tx: 0,
        unanswered: None,
        unconfirmed: None,
        rx: 0,
        tx: 0,
        epoch_us: (rtc::unix() * 1_000_000).saturating_sub(timer::now_us()),
    };
    let n = *g.iface.get_or_insert_with(|| nic::add_tunnel("wireguard", Box::new(WgPort), conf.ip, 32, true));
    nic::locked(|| {
        // SAFETY: sotto il lock della rete.
        unsafe { *core::ptr::addr_of_mut!(CLIENT) = Some(c) };
        nic::under(n, |i| i.link.set_tunnel(Some((conf.ip, conf.dns))));
    });
    (g.since, g.ok_at) = (now(), now());
    Stato::Collego
}

pub fn accesa() -> bool {
    scelta::get().is_some_and(|v| v.accesa)
}

/// Un giro, dal ciclo principale dopo `nic::poll_all`.
pub fn poll() {
    let _t = crate::misure::qui(crate::misure::VPN);
    let g = giro();
    if scelta::gen() != g.gen {
        g.gen = scelta::gen();
        g.wait = 0;
        spegni(g);
    }
    let Some(v) = scelta::get().filter(|v| v.accesa) else {
        g.stato = Stato::Spenta;
        return;
    };
    let acceso = nic::locked(|| client().is_some());
    if !acceso {
        g.stato = accendi(g, &v.conf);
        return;
    }
    let up = nic::uplink();
    let t = now();
    let (ready, rx, tx) = nic::locked(|| {
        let c = client().unwrap();
        // Il socket segue la rete in uscita; il server impara il nuovo indirizzo dal primo pacchetto.
        if let Some(n) = up.filter(|&n| c.under.is_none_or(|u| u.0 != n)) {
            if let Some((old, h)) = c.under.take() {
                nic::under(old, |i| i.link.udp_remove(h));
            }
            let port = c.port;
            c.under = nic::under(n, |i| i.link.udp_bind_n(port, CODA)).and_then(Result::ok).map(|h| (n, h));
            let mut out = [0u8; 64];
            if let Ok(k) = c.peer.encrypt(t, &[], &mut out) {
                c.send(t, &out[..k]);
            }
        }
        (c.ready(t), c.rx, c.tx)
    });
    if ready != g.was_up {
        g.was_up = ready;
        puts(&if ready { alloc::format!("[ok] vpn: collegata a {} in {} ms\n", v.conf.endpoint.0, t - g.since) } else { String::from("[rete] vpn: il server non risponde\n") });
    }
    if ready {
        g.ok_at = t;
    } else if t - g.ok_at > RESTART_MS {
        spegni(g);
    }
    g.stato = if ready { Stato::Attiva(rx, tx) } else if up.is_none() { Stato::SenzaRete } else { Stato::Collego };
}

/// Stato per le Impostazioni e il comando `vpn`.
pub fn stato() -> Stato {
    giro().stato
}

/// Una connessione verso `ip` deve passare dal tunnel anche se l'app non l'ha chiesto? Sì se `ip` sta in
/// una rete precisa della VPN (casa, ufficio) e non in quella di una scheda vera.
pub fn via(prefer: Prefer, ip: [u8; 4]) -> Option<usize> {
    if !matches!(prefer, Prefer::Any | Prefer::NoModem) {
        return None;
    }
    let n = giro().iface?;
    let sua = nic::locked(|| client().is_some_and(|c| c.conf.precisa(ip)));
    (sua && !nic::on_link(ip)).then_some(n)
}

/// Il tunnel porta a `ip`?
pub fn porta(ip: [u8; 4]) -> bool {
    nic::locked(|| client().is_some_and(|c| c.conf.allows(ip)))
}

/// Il DNS del file `.conf`, per i nomi chiesti da chi esce solo dalla VPN: scheda, se c'è.
pub fn dns() -> Option<usize> {
    let c = nic::locked(|| client().is_some_and(|c| c.conf.dns.is_some()));
    giro().iface.filter(|_| c && nic::preferito() == Prefer::Only(Medium::Tunnel))
}

/// Prova in QEMU (`test-vpn.sh`): il peer sull'host ha nel tunnel un server web e un DNS. Le
/// connessioni sono quelle del Browser.
pub fn test() {
    use haiku_desk::vie::{self, Via};
    use web::http::Connector;
    if crate::kfs::read("/Library/Vpn").is_some() {
        return; // secondo avvio: la configurazione arriva dal disco
    }
    const CONF: &str = "[Interface]\nPrivateKey = AgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgI=\nAddress = 10.9.0.2/24\nDNS = 10.9.0.1\n[Peer]\nPublicKey = pOCSkrZRwni5dyxWn1+puxPZBrRqtoyd+dwrRAn4ogk=\nPresharedKey = CQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQk=\nAllowedIPs = 10.9.0.0/24\nEndpoint = 10.0.2.2:51820\n";
    let gira = |ms: u64, fino: &dyn Fn() -> bool| {
        let end = now() + ms;
        while now() < end && !fino() {
            nic::poll_all();
            poll();
        }
    };
    let attiva = || matches!(stato(), Stato::Attiva(..));
    let pagina = |cosa: &str, v: Via, host: &str| {
        vie::set(vie::BROWSER, v);
        let (t, mut n, mut buf) = (now(), 0usize, [0u8; 8192]);
        let r = crate::netio::KConnector::new(Class::Normal, vie::BROWSER).connect(host, 80, false).and_then(|mut s| {
            s.write_all(b"GET / HTTP/1.1\r\n\r\n")?;
            loop {
                match s.read(&mut buf)? {
                    0 => return Ok(()),
                    k => n += k,
                }
            }
        });
        puts(&match r {
            Ok(()) => alloc::format!("[ok] vpn {cosa}: {} KB in {} ms\n", n / 1024, now() - t),
            Err(e) => alloc::format!("[ok] vpn {cosa}: errore dopo {} KB {e:?}\n", n / 1024),
        });
    };
    scelta::importa("prova.conf", CONF).unwrap();
    gira(20_000, &attiva);
    pagina("rete precisa, app su tutte", Via::Tutte, "10.9.0.1");
    pagina("app su cavo", Via::Cavo, "10.9.0.1");
    pagina("app su vpn, nome dal suo dns", Via::Vpn, "nas.casa");
    pagina("app su vpn, fuori dalle sue reti", Via::Vpn, "10.0.2.2");
    scelta::importa("prova.conf", &CONF.replace("10.9.0.0/24", "0.0.0.0/0")).unwrap();
    scelta::set_tutto(true);
    poll(); // il tunnel di prima si spegne, il nuovo non c'è ancora
    pagina("tutto, non ancora collegata", Via::Tutte, "nas.casa");
    gira(20_000, &attiva);
    pagina("tutto", Via::Tutte, "nas.casa");
    scelta::accendi(false);
    gira(100, &|| false);
    pagina("spenta, app su vpn", Via::Vpn, "10.9.0.1");
    scelta::accendi(true);
    gira(20_000, &attiva);
    // A questa domanda il peer smette di rispondere per 30 s.
    pagina("server muto", Via::Vpn, "zitto.casa");
    gira(30_000, &|| !attiva());
    pagina("server perso", Via::Vpn, "nas.casa");
    gira(40_000, &attiva);
    pagina("server tornato", Via::Vpn, "nas.casa");
    vie::set(vie::BROWSER, Via::Tutte);
}
