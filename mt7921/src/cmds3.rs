//! I comandi dell'MT7925 (802.11be), byte per byte: tutti in formato unificato, una testa e una fila di
//! campi (numero, lunghezza, contenuto). Formati dal driver mt76 di Linux (BSD-3-Clause-Clear, vedi
//! `LICENSE-BSD`), confrontati con quelli che Linux manda davvero (`tests/linux7925.txt`). Quello che è
//! uguale alle schede di prima resta in `cmds`.
use crate::cmds::{basic, he_map, he_new, ht_cap, row, vht_body, Buf, Cmd, Msg, Net, ALL, CHANNELS, PEER};
use haiku_wifi::he::He;
use haiku_wifi::ht::Mode;
use haiku_wifi::mac::Mac;

pub mod id {
    use super::Cmd::{self, *};
    pub const CONFIG: Cmd = Put(0x0e);
    pub const FACTORY_READ: Cmd = Get(0x2d);
    pub const FACTORY_MODE: Cmd = Uni(0x2d);
    pub const EDCA: Cmd = Uni(4);
    pub const BAND: Cmd = Uni(8);
    pub const CHANNELS: Cmd = Uni(0x15);
    pub const SCAN: Cmd = Uni(0x16);
    pub const POWER: Cmd = Uni(0x2c);
}

/// Che cosa sa fare la scheda.
pub fn capability() -> Msg {
    Buf::new(&[0; 4]).tlv(3, &[])
}
/// Sedici byte della memoria di fabbrica da `at`.
pub fn factory_read(at: u32) -> Msg {
    Buf::new(&[0; 4]).tlv(1, &Buf::<24>::new(&at.to_le_bytes()).to(24))
}
/// La memoria di fabbrica è quella della scheda.
pub fn factory_mode() -> Msg {
    Buf::new(&[0; 4]).tlv(2, &[0, 1, 0, 0])
}
/// Impostazione a parole.
pub fn config(text: &str) -> Buf<336> {
    let n = (text.len() as u16 + 1).to_le_bytes();
    Buf::new(&[0, 0, 0, 0, 2, 0, 0x4c, 1, 0, 0, 0, 0, n[0], n[1], 0, 0]).put(text.as_bytes()).to(336)
}

pub fn channels() -> Msg {
    // Fino a 40 MHz a 2.4 GHz, tutto a 5; quanti per banda.
    let mut m = Msg::new(&[b'0', b'0', 0, 0, 0, 3, 3, 0, 2, 0, 0x40, 1, 14, 25, 0, 0]);
    for (n, f) in CHANNELS {
        m = m.put(&[n, 0, 0, 0]).put(&f.to_le_bytes());
    }
    m
}

/// Regole di potenza di MediaTek per un paese (`rule`, dal file del firmware).
pub fn country(table: u8, ver: u8, code: [u8; 2], kind: [u8; 2], rule: &[u8]) -> Buf<2000> {
    let (n, len) = ((rule.len() as u16).to_le_bytes(), (80 + rule.len() as u16).to_le_bytes());
    Buf::new(&[0, 0, 0, 0, 3, 0, len[0], len[1], ver, 0, n[0], n[1], table, 0, 0, 0, code[0], code[1], kind[0], kind[1]]).to(84).put(rule)
}

const BAND_5: [u8; 46] = [
    36, 38, 40, 42, 44, 46, 48, 50, 52, 54, 56, 58, 60, 62, 64, 100, 102, 104, 106, 108, 110, 112, 114, 116, 118, 120, 122, 124, 126,
    128, 132, 134, 136, 138, 140, 142, 144, 149, 151, 153, 155, 157, 159, 161, 165, 167,
];
/// Canali per comando: di più non ci stanno.
const EACH: usize = 3;
/// Quanti comandi servono per i limiti di potenza: cinque a 2.4 GHz, sedici a 5.
pub const POWERS: usize = 21;
/// Velocità per canale, da 802.11b a be.
const RATES: usize = 449;

/// Potenza massima per canale e velocità, il comando `i` di `POWERS`: 20 dBm dove si può trasmettere,
/// come per le schede di prima (`cmds::powers`).
pub fn powers(i: usize) -> Buf<1408> {
    let low = i < 5;
    let all: [u8; 14] = core::array::from_fn(|c| c as u8 + 1);
    let (list, k) = if low { (&all[..], i) } else { (&BAND_5[..], i - 5) };
    let end = (k + 1) * EACH >= list.len();
    let list = &list[k * EACH..((k + 1) * EACH).min(list.len())];
    let len = (48 + list.len() as u16 * 450).to_le_bytes();
    let mut m = Buf::new(&[0, 0, 0, 0, 1, 0, len[0], len[1], 0, 0, 0, 0, list.len() as u8, 2 - low as u8, end as u8, 0, b'0', b'0']).to(52);
    for &c in list {
        let mut p = [0x7f; RATES];
        if CHANNELS.iter().any(|x| x.0 == c) {
            p.fill(40);
            // Posti che non corrispondono a nessuna velocità; a 5 GHz nemmeno quelli di 802.11b.
            p[12..44].fill(0x7f);
            for at in [71, 83, 95, 107] {
                p[at..at + 2].fill(0x7f);
            }
            if !low {
                p[..4].fill(0x7f);
            }
        }
        m = m.put(&[c]).put(&p);
    }
    m
}

/// Radio accesa: soglia (byte, trame) oltre cui chiedere il permesso di trasmettere.
pub fn protect() -> Msg {
    Buf::new(&[0; 4]).tlv(8, &[0x2b, 9, 0, 0, 2, 0, 0, 0])
}

/// Filtro della ricezione: di norma, e che cosa fare dei beacon della rete in uso.
pub fn rx_filter(mode: u8, kinds: u32, bits: u32, set: u8) -> Msg {
    let v = Buf::<64>::new(&[mode, 0, 0, 0]).put(&kinds.to_le_bytes()).put(&bits.to_le_bytes()).put(&[set]).to(64);
    Buf::new(&[0; 4]).tlv(12, &v)
}

/// Attese per priorità (normale, sfondo, video, voce) senza rete e con una rete.
pub fn edca(joined: bool) -> Msg {
    // Finestre in bit, trasmissione al più, attesa.
    const IDLE: [[u8; 4]; 4] = [[4, 10, 0, 2]; 4];
    const WMM: [[u8; 4]; 4] = [[4, 10, 0, 3], [4, 10, 0, 7], [3, 4, 94, 2], [2, 3, 47, 2]];
    let mut m = Msg::new(&[0, 0, 4, 0]);
    for (q, v) in (0..).zip(if joined { WMM } else { IDLE }) {
        m = m.tlv(0, &[q, 0x0f, v[0], v[1], v[2], 0, v[3], 0]);
    }
    m
}

/// Che cosa si sta facendo con la rete.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Ci si presenta all'AP.
    Meet,
    /// Collegati; poi anche con le chiavi.
    In { secure: bool },
    /// Via dalla rete, che si dimentica.
    Out,
}

/// La porta senza nessuna rete.
pub fn network_none(active: bool) -> Msg {
    let mut b = [0u8; 28];
    (b[0], b[3], b[8]) = (active as u8, 0xff, 1);
    b[4..8].copy_from_slice(&0x1_0001u32.to_le_bytes());
    (b[16], b[22]) = (ALL, ALL);
    Buf::new(&[0; 4]).tlv(0, &b)
}

/// Attesa fra le trame: più lunga a 2.4 GHz.
pub fn slot(five: bool) -> Msg {
    Buf::new(&[0; 4]).tlv(23, &slot_body(five))
}
fn slot_body(five: bool) -> [u8; 16] {
    let mut b = [0; 16];
    (b[0], b[4]) = (1, if five { 9 } else { 20 });
    b
}

/// La rete con tutto quello che la riguarda. `own`: noi; `band`: quale radio la serve, detto dal firmware
/// (0xff non si sa ancora).
pub fn network(n: &Net, own: Mac, band: u8, phase: Phase, streams: u8) -> Msg {
    let (five, joined) = (n.five(), matches!(phase, Phase::In { .. }));
    let secure = phase == Phase::In { secure: true };
    let h = n.plan.he.as_ref().filter(|_| joined && n.plan.mode == Mode::He);
    let mut b = [0u8; 28];
    (b[0], b[3], b[8]) = (1, band, !joined as u8);
    b[4..8].copy_from_slice(&0x1_0001u32.to_le_bytes());
    if phase != Phase::Out {
        b[10..16].copy_from_slice(&n.bssid);
    }
    // Riga delle trame a tutti, e dell'AP.
    (b[16], b[22]) = (ALL, PEER);
    b[18..20].copy_from_slice(&n.interval.to_le_bytes());
    b[20] = if phase == Phase::Meet { 0 } else { n.dtim };
    // A, AN, AC, AX a 5 GHz; B, G, GN, AX a 2.4; finché ci si presenta solo quelli vecchi.
    b[21] = match (five, phase == Phase::Meet) {
        (true, true) => 1,
        (true, false) => 0xb1,
        (false, true) => 6,
        (false, false) => 0x4e,
    };
    b[24] = if five { 3 } else { 1 };
    // Velocità delle trame a tutti: 6 Mbit/s o 1.
    let rate = if five { [0, 0, 0x40, 5, 0, 0, 0, 0, 0, 0x12, 0x12, 0] } else { [0, 0, 0x0f, 0, 0, 0, 0, 0, 1, 0x0e, 0x0e, 0] };
    let m = Msg::new(&[0, 0, 6 + h.is_some() as u8 * 2, 0])
        .tlv(0, &b)
        // Aperta, o WPA2 con AES-CCMP.
        .tlv(16, &if secure { [7, 6, 4, 0] } else { [0, 1, 0, 0] })
        .tlv(11, &rate)
        .tlv(15, &[(joined && n.fast()) as u8, 0, 0, 0])
        // Un collegamento solo.
        .tlv(26, &Buf::<16>::new(&[0xff, 0x20]).put(&own).put(&[0xff, 0xff]).to(16))
        .tlv(23, &slot_body(five));
    match h {
        Some(h) => network_he(m, h, streams),
        None => m,
    }
}

/// 802.11ax nella rete: soglia oltre cui chiedere il permesso, coda, velocità nostre, colore.
fn network_he(m: Msg, h: &He, streams: u8) -> Msg {
    let map = he_map([0xfff, if streams > 1 { 0xfff } else { 0 }]).to_le_bytes();
    let rts = if h.rts <= 0 { 1023 } else { h.rts }.to_le_bytes();
    m.tlv(5, &[rts[0], rts[1], if h.tail == 0 { 4 } else { h.tail }, 0, map[0], map[1], map[0], map[1], 0, 0, 0, 0])
        .tlv(4, &[(h.color != 0) as u8, h.color, 0, 0])
}

/// Canale della rete e larghezza.
pub fn place(channel: u8, center: u8, width: u8, streams: u8) -> Msg {
    let side = match channel.cmp(&center) {
        core::cmp::Ordering::Less => 1,
        core::cmp::Ordering::Greater => 3,
        _ => 0,
    };
    // Flussi in uscita e in arrivo; se è più largo di 20 MHz.
    let v = [channel, center, 0, width / 40, streams, streams, if width > 20 { 4 } else { 0 }, side, 1 + (channel > 14) as u8, 0, 0, 0];
    Buf::new(&[0; 4]).tlv(2, &v)
}

/// Il firmware segue da solo i beacon della rete e avvisa quando spariscono; o smette.
pub fn watch(n: Option<&Net>) -> Msg {
    let m = Buf::new(&[0; 4]);
    match n.map(|n| (n.interval.to_le_bytes(), n.dtim)) {
        Some((i, dtim)) => m.tlv(22, &[i[0], i[1], dtim, 0, 0, 0, 0, 0]),
        None => m.tlv(27, &[]),
    }
}

/// Le trame partono verso l'AP; quelle in arrivo restano 802.11 (`raw`) o diventano Ethernet.
fn translate(raw: bool) -> [u8; 4] {
    [0, 1, raw as u8, 0]
}

/// L'AP come stazione: prima dell'associazione (`aid` 0) senza velocità alte, poi con tutto.
pub fn station(n: &Net) -> Msg {
    let (p, ready) = (n.plan, n.aid > 0);
    let (fast, vht) = (ready && n.fast(), ready && n.vht());
    let he = p.he.as_ref().filter(|_| fast && p.mode == Mode::He);
    let top = 5 + ready as u8 + fast as u8 * 2 + vht as u8 + he.is_some() as u8;
    let (rates, legacy) = if n.five() { (0x15, 0x3fc0u16) } else { (0x0f, 0x3fcf) };
    let mut kinds = if n.five() { 8 } else { 3 };
    if fast {
        kinds |= 0x10 | (vht as u8) << 5 | (he.is_some() as u8) << 6;
    }
    let (group, most) = match (fast, vht) {
        (false, _) => (0, 0),
        (_, false) => (n.ht_group() | p.spacing << 2, n.ht_group()),
        _ => (n.ht_group() | p.spacing << 2, p.group.min(7)),
    };
    let m = Msg::new(&row(PEER, top)).tlv(0, &basic(2, fast, n.aid, n.bssid, !ready)).tlv(21, &[rates, 0, kinds, group, 0, 0, most, 0]);
    let m = if fast { m.tlv(9, &(ht_cap(p) as u32).to_le_bytes()) } else { m };
    let m = if vht { m.tlv(10, &vht_body(p)) } else { m };
    // La scheda può riunire fino a otto pacchetti in una trama, se l'AP accetta (vedi `Way::Data`).
    let m = if fast { m.tlv(15, &[8, if vht { p.big } else { 0 }, 1, 0]) } else { m };
    let m = match he {
        Some(h) => m.tlv(25, &he_new(h, he_map(p.mcs))),
        None => m,
    };
    let mut r = [0u8; 12];
    r[..2].copy_from_slice(&legacy.to_le_bytes());
    if fast {
        (r[2], r[3]) = (0xff, if p.streams() > 1 { 0xff } else { 0 });
    }
    let mode = if vht { p.width / 40 | p.streams() << 4 } else { 0 };
    let m = m.tlv(1, &r).tlv(7, &[if ready { 2 } else { 0 }, 0, 0, 0, 0, 0, 0, 0, mode, 0, 0, 0]);
    // Un collegamento solo: l'AP è l'altro capo, la sua riga è prima e ultima.
    let m = if ready { m.tlv(32, &Buf::<24>::new(&n.bssid).put(&[PEER, 0, 0, 0, PEER, 0, 1, 0, 0, 0, PEER]).to(24)) } else { m };
    m.tlv(43, &translate(true))
}

/// Dimentica l'AP.
pub fn station_gone() -> Msg {
    Msg::new(&row(PEER, 2)).tlv(37, &[0; 4]).tlv(35, &[])
}
/// Le trame dell'AP per noi arrivano già tradotte in Ethernet.
pub fn station_translate() -> Msg {
    Msg::new(&row(PEER, 1)).tlv(43, &translate(false))
}
/// La riga per le trame a tutti.
pub fn station_all() -> Msg {
    Msg::new(&row(ALL, 1)).tlv(43, &translate(true))
}

/// Finestra dei gruppi per `tid`: in arrivo dal numero `first`, o in partenza; larga 0 si chiude.
pub fn window(sending: bool, tid: u8, first: u16, size: u16, joined: bool) -> Msg {
    let (on, n, s) = (size > 0, size.to_le_bytes(), first.to_le_bytes());
    Msg::new(&row(PEER, 1)).tlv(6, &[tid, if sending { 1 } else { 2 }, joined as u8, (on as u8) << tid, s[0], s[1], n[0], n[1], 0, 0, 0, 0])
}

/// Chiave AES-CCMP `slot`: di coppia, o per le trame a tutti.
pub fn key(group: bool, slot: u8, bssid: Mac, k: &[u8; 16]) -> Msg {
    let (who, pair) = if group { (ALL, 0) } else { (PEER, 1) };
    let v = Buf::<64>::new(&[1, pair, pair, 0]).put(&bssid).put(&[0, 4, slot, 16, who, 1]).put(k).to(64);
    Msg::new(&row(who, 1)).tlv(39, &v)
}

/// Ricerca su tutti i canali: attiva, con sonde senza nome, a pezzi per non perdere la rete in uso.
/// `rates`: gli elementi delle sonde, per banda.
pub fn scan(seq: u8) -> Buf<720> {
    let mut list = [0u8; 132];
    list[0] = 4;
    let mut n = 0;
    for c in CHANNELS.iter().filter(|c| c.0 != 14) {
        list[4 + 2 * n..6 + 2 * n].copy_from_slice(&[1 + (c.0 > 14) as u8, c.0]);
        n += 1;
    }
    list[1] = n as u8;
    const LOW: [u8; 16] = [1, 8, 2, 4, 11, 22, 12, 18, 24, 36, 50, 4, 48, 72, 96, 108];
    const HIGH: [u8; 10] = [1, 8, 12, 18, 24, 36, 48, 72, 96, 108];
    // Quanti campi seguono.
    Buf::new(&[seq | 0x80, 0, 7, 0])
        .tlv(1, &Buf::<16>::new(&[1, 2, 0x20]).to(16))
        .tlv(10, &Buf::<364>::new(&[1]).to(364))
        // Da qualunque AP.
        .tlv(11, &[0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0, 0, 0, 0, 0, 0])
        .tlv(12, &list)
        .tlv(14, &[0; 8])
        .tlv(13, &Buf::<24>::new(&[LOW.len() as u8, 0, 1, 0]).put(&LOW))
        .tlv(13, &Buf::<24>::new(&[HIGH.len() as u8, 0, 2, 0]).put(&HIGH))
}
pub fn scan_cancel(seq: u8) -> Msg {
    Buf::new(&[seq | 0x80, 0, 0, 0]).tlv(2, &[0; 4])
}
