//! Rete di Messaggi (Trama): un socket UDP (porta 4650) per il tunnel diretto fra telefoni.
//! La scrivania (`haiku_desk::messaggi_dati`) decide cosa mandare e quando (finestre); qui si
//! portano solo i datagrammi. `test()` è la prova in QEMU (feature `trama-test`).
use crate::console::{put_dec, puts};
use crate::{nic, rtc, timer};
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
    let h = nic::with(up, |i| i.link.udp_bind(PORT))?.ok()?;
    *sock() = Some(Sock { idx: up, h });
    Some((up, h))
}

pub fn send(ip: [u8; 4], port: u16, d: &[u8]) {
    if let Some((i, h)) = bind() {
        let _ = nic::with(i, |n| n.link.udp_send(h, ip, port, d));
    }
}

pub fn recv() -> Option<([u8; 4], u16, Vec<u8>)> {
    let (i, h) = bind()?;
    let mut buf = [0u8; 2048];
    let (n, ip, port) = nic::with(i, |n| n.link.udp_recv(h, &mut buf))??;
    Some((ip, port, buf[..n].to_vec()))
}

/// Un giro: i datagrammi che Messaggi vuole mandare partono, quelli arrivati vanno a Messaggi.
/// Senza scheda di rete non fa niente (e non lega il socket).
pub fn tick() {
    if nic::uplink().is_none() {
        return;
    }
    nic::poll_all();
    for (ip, port, d) in haiku_desk::messaggi_dati::take_net_out() {
        send(ip, port, &d);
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
