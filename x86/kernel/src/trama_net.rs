//! Rete di Messaggi (Trama): un socket UDP (porta 4650) per il tunnel diretto fra telefoni.
//! La scrivania (`haiku_desk::messaggi_dati`) decide cosa mandare e quando (finestre); qui si
//! portano solo i datagrammi. `test()` è la prova in QEMU (feature `trama-test`).
use crate::console::{put_dec, puts};
use crate::{nic, rtc, timer};
use alloc::collections::VecDeque;
use alloc::vec::Vec;
use haiku_net::Handle;

const PORT: u16 = 4650;

struct Sock {
    idx: usize,
    h: Handle,
}

static mut SOCK: Option<Sock> = None;

fn sock() -> &'static mut Option<Sock> {
    // SAFETY: la scrivania e le prove girano su un solo thread.
    unsafe { &mut *core::ptr::addr_of_mut!(SOCK) }
}

/// Messaggi ha un collegamento aperto.
pub fn accesa() -> bool {
    sock().is_some()
}

/// Lega il socket alla scheda predefinita (e lo sposta se la rete predefinita cambia).
fn bind() -> Option<(usize, Handle)> {
    let up = nic::uplink()?;
    if let Some(s) = sock() {
        if s.idx == up {
            return Some((s.idx, s.h));
        }
        let (old, h) = (s.idx, s.h);
        nic::with(old, |i| i.link.udp_remove(h));
    }
    // Una foto sono decine di pezzi in un colpo: con i 16 posti di `udp_bind` si perdevano.
    let h = nic::with(up, |i| i.link.udp_bind_n(PORT, 128))?.ok()?;
    *sock() = Some(Sock { idx: up, h });
    Some((up, h))
}

// --- Relay come servizio (porta 4651): tiene le cassette in memoria e risponde a «P» e «G» ---

const RELAY_PORT: u16 = 4651;
static mut RSOCK: Option<Sock> = None;
static mut RELAY: Option<haiku_trama::relay::Relay> = None;
static mut SERVING: bool = false;

/// Accende o spegne il servizio relay (la scrivania lo accende se c'è `/Library/MessagesServe`).
pub fn serve(on: bool) {
    // SAFETY: un solo thread.
    unsafe {
        *core::ptr::addr_of_mut!(SERVING) = on;
        let relay = &mut *core::ptr::addr_of_mut!(RELAY);
        if on && relay.is_none() {
            // Le cassette salvate prima dello spegnimento tornano (se il file è rovinato si riparte vuoti).
            let mut r = haiku_trama::relay::Relay::default();
            if let Some(b) = crate::kfs::read(RELAY_FILE) {
                r.load(&b);
            }
            *relay = Some(r);
        }
    }
}

const RELAY_FILE: &str = "/Library/MessagesRelayData";
/// Non si salva sopra i 4 MB.
const RELAY_MAX: usize = 4 << 20;
static mut LAST_SAVE_MS: u64 = 0;

fn serve_tick() {
    // SAFETY: un solo thread.
    let (on, rs, relay) = unsafe { (*core::ptr::addr_of!(SERVING), &mut *core::ptr::addr_of_mut!(RSOCK), &mut *core::ptr::addr_of_mut!(RELAY)) };
    let Some(up) = nic::uplink() else { return };
    if !on {
        return;
    }
    if rs.as_ref().is_none_or(|s| s.idx != up) {
        let Some(Ok(h)) = nic::with(up, |i| i.link.udp_bind_n(RELAY_PORT, 128)) else { return };
        *rs = Some(Sock { idx: up, h });
    }
    let h = rs.as_ref().map(|s| s.h).expect("legato");
    let relay = relay.get_or_insert_with(haiku_trama::relay::Relay::default);
    // Salvataggio: al più una volta al minuto, solo se è cambiato qualcosa.
    // SAFETY: un solo thread.
    let last = unsafe { &mut *core::ptr::addr_of_mut!(LAST_SAVE_MS) };
    if relay.dirty() && ms().saturating_sub(*last) > 60_000 && crate::kfs::ready() {
        *last = ms();
        if let Some(b) = relay.to_bytes(RELAY_MAX) {
            crate::kfs::write(RELAY_FILE, &b);
        }
    }
    let mut buf = [0u8; 2048];
    while let Some((n, ip, port)) = nic::with(up, |n| n.link.udp_recv(h, &mut buf)).flatten() {
        let src = u64::from(u32::from_be_bytes(ip)) << 16 | u64::from(port);
        let now_min = (now_s() / 60) as u32;
        for r in relay.serve(src, now_min, &buf[..n]) {
            let _ = nic::with(up, |n| n.link.udp_send(h, ip, port, &r));
        }
    }
}

/// Prova in QEMU del servizio: serve per 100 s e dice quante buste sono in cassetta.
pub fn serve_test() {
    serve(true);
    let t0 = ms();
    while ms() - t0 < 100_000 {
        nic::poll_all();
        serve_tick();
    }
    puts("[trama] relay: buste in cassetta alla fine: ");
    // SAFETY: un solo thread.
    let w = unsafe { (*core::ptr::addr_of!(RELAY)).as_ref().map_or(0, |r| r.waiting()) };
    put_dec(w as u32);
    puts("\n");
}

pub fn send(ip: [u8; 4], port: u16, d: &[u8]) -> bool {
    bind().is_some_and(|(i, h)| nic::with(i, |n| n.link.udp_send(h, ip, port, d).is_ok()) == Some(true))
}

/// Datagrammi in attesa di posto nel socket.
static mut CODA: VecDeque<([u8; 4], u16, Vec<u8>)> = VecDeque::new();

pub fn recv() -> Option<([u8; 4], u16, Vec<u8>)> {
    let (i, h) = bind()?;
    let mut buf = [0u8; 2048];
    let (n, ip, port) = nic::with(i, |n| n.link.udp_recv(h, &mut buf))??;
    Some((ip, port, buf[..n].to_vec()))
}

/// Un giro: i datagrammi che Messaggi vuole mandare partono, quelli arrivati vanno a Messaggi.
/// Senza scheda di rete non fa niente (e non lega il socket).
pub fn tick() {
    let _t = crate::misure::qui(crate::misure::MESSAGGI);
    haiku_desk::messaggi_dati::set_now(now_s());
    if nic::uplink().is_none() {
        return;
    }
    nic::poll_all();
    serve_tick();
    // SAFETY: un solo thread.
    let coda = unsafe { &mut *core::ptr::addr_of_mut!(CODA) };
    coda.extend(haiku_desk::messaggi_dati::take_net_out());
    while coda.front().is_some_and(|(ip, port, d)| send(*ip, *port, d)) {
        coda.pop_front();
    }
    while let Some((ip, port, d)) = recv() {
        haiku_desk::messaggi_dati::net_recv(ip, port, d);
    }
}

fn now_s() -> u64 {
    // Secondi dal 1° gennaio 2000, come l'orologio della scrivania.
    rtc::unix().saturating_sub(946_684_800)
}

fn ms() -> u64 {
    timer::now_us() / 1000
}

/// Prova in QEMU: Alice (questo kernel) scrive a Bob (peer sull'host, apps/messaggicore/examples/peer.rs):
/// il primo messaggio passa «dal relay» (qui un datagramma diretto), poi il secondo viaggia nel
/// tunnel WireGuard aperto alla finestra comune di 1 minuto.
pub fn test() {
    use haiku_desk::apps::messages::Messages;
    use haiku_desk::messaggi_dati as dati;
    use haiku_messaggi::cifra::{hex, Cassaforte};
    use haiku_messaggi::K_SYS;
    let (ip, port) = ([10, 0, 2, 2], 4650u16);
    let mut m = Messages::new();
    m.c.vault = Some(Cassaforte::new([1; 32]));
    m.c.key(K_SYS | 800 << 12 | 500);
    m.c.sync_min = 1;
    let bob = Cassaforte::new([2; 32]);
    let bb = bob.address();
    if !m.c.accept_invite(&bob.invite(), "Bob") {
        puts("[trama] invito di prova non valido\n");
        return;
    }
    m.c.sel = m.c.chats.last().map(|c| c.id);
    let say = |m: &mut Messages, t: &str| {
        for ch in t.chars() {
            m.send(ch as u32);
        }
        m.send(13);
    };
    // Il relay vero sta sull'host (trama/examples/relay.rs, porta 4651).
    dati::set_relay([10, 0, 2, 2], 4651);
    say(&mut m, "primo");
    puts("[trama] primo messaggio in cassetta: ");
    puts(&m.c.note);
    puts("\n");
    // Alice lascia la busta nella cassetta di Bob e ritira ogni 30 s; Bob risponde dal relay.
    let t0 = ms();
    let mut got = false;
    while ms() - t0 < 120_000 && !got {
        nic::poll_all();
        m.net(now_s());
        for (ip, port, d) in dati::take_net_out() {
            send(ip, port, &d);
        }
        while let Some((ip, port, d)) = recv() {
            dati::net_recv(ip, port, d);
        }
        m.net(now_s());
        for blob in dati::take_inbox() {
            got |= m.c.receive_wire(&hex(&blob));
        }
    }
    if !got {
        puts("[trama] nessuna risposta di Bob dal relay\n");
        return;
    }
    puts("[ok] trama: primo incontro dal relay vero, Bob ha risposto con una busta cifrata\n");
    m.c.seen_at(&bb, "10.0.2.2:4650", 1);
    say(&mut m, "ciao diretto");
    puts("[trama] in attesa: ");
    put_dec(m.waiting() as u32);
    puts("\n");
    // Il messaggio aspetta la finestra comune e poi passa dal tunnel (al massimo ~1 minuto).
    let t1 = ms();
    let mut dgs = 0;
    let mut sent_note = false;
    while ms() - t1 < 150_000 && dgs < 4 {
        nic::poll_all();
        m.net(now_s());
        if m.waiting() == 0 && !sent_note {
            sent_note = true;
            puts("[trama] busta passata al tunnel\n");
        }
        for (ip, port, d) in dati::take_net_out() {
            puts("[trama] invio datagramma tipo ");
            put_dec(d[0] as u32);
            puts(" lunghezza ");
            put_dec(d.len() as u32);
            puts("\n");
            send(ip, port, &d);
        }
        while let Some((ip, port, d)) = recv() {
            puts("[trama] ricevuto datagramma tipo ");
            put_dec(d[0] as u32);
            puts("\n");
            if (ip, port) != ([10, 0, 2, 2], 4651) {
                dgs += 1;
            }
            dati::net_recv(ip, port, d);
        }
    }
    m.net(now_s());
    for (ip, port, d) in dati::take_net_out() {
        send(ip, port, &d);
    }
    if dgs >= 2 {
        puts("[ok] trama: tunnel diretto aperto nella finestra (");
        put_dec(((ms() - t1) / 1000) as u32);
        puts(" s)\n");
    } else {
        puts("[trama] il tunnel diretto non si è aperto\n");
    }
}
