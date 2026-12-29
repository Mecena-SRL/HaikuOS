//! I comandi al firmware, byte per byte. Formati dal driver mt76 di Linux (BSD-3-Clause-Clear, vedi
//! `LICENSE-BSD`), confrontati con quelli che Linux manda davvero (`tests/`).
use haiku_wifi::he::{self, He};
use haiku_wifi::ht::{Mode, Plan};
use haiku_wifi::mac::Mac;

/// Un comando: a chi, e come si riconosce la sua risposta.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    /// Al caricatore, prima che il firmware parta.
    Boot(u8),
    /// Al firmware, che risponde solo se si chiede (`Ask`) o a certi comandi.
    Set(u8),
    Ask(u8),
    /// Comandi estesi.
    Ext(u8),
    ExtAsk(u8),
    /// Formato unificato: risposta con un esito.
    Uni(u8),
    /// Lo stesso nell'MT7925: scrive senza risposta, o legge (la risposta porta il numero del comando).
    Put(u8),
    Get(u8),
}

pub mod id {
    use super::Cmd::{self, *};
    pub const ADDRESS_LEN: Cmd = Boot(1);
    pub const FW_START: Cmd = Boot(2);
    pub const POWER_CTRL: Cmd = Boot(4);
    pub const PATCH_START: Cmd = Boot(5);
    pub const PATCH_FINISH: Cmd = Boot(7);
    pub const PATCH_LOCK: Cmd = Boot(0x10);

    pub const SCAN: Cmd = Set(0x03);
    pub const RX_FILTER: Cmd = Set(0x0a);
    pub const CHANNELS: Cmd = Set(0x0f);
    pub const SCAN_CANCEL: Cmd = Set(0x1b);
    pub const EDCA: Cmd = Set(0x1d);
    pub const COUNTRY: Cmd = Set(0x5c);
    pub const POWER: Cmd = Set(0x5d);
    pub const CAPABILITY: Cmd = Set(0x8a);
    pub const MU_EDCA: Cmd = Set(0xb0);
    pub const CONFIG: Cmd = Set(0xca);

    pub const FACTORY_READ: Cmd = ExtAsk(0x01);
    pub const RADIO: Cmd = Ext(0x05);
    pub const FACTORY_MODE: Cmd = Ext(0x21);
    pub const PROTECT: Cmd = Ext(0x3e);
    pub const MAC_ON: Cmd = Ext(0x46);
    pub const RX_PATH: Cmd = Ext(0x4e);

    pub const DEVICE: Cmd = Uni(1);
    pub const NETWORK: Cmd = Uni(2);
    pub const STATION: Cmd = Uni(3);
    pub const RESERVE: Cmd = Uni(0x27);
}

/// Corpo di un comando che si compone in fila.
pub struct Buf<const N: usize> {
    b: [u8; N],
    n: usize,
}

impl<const N: usize> Buf<N> {
    pub fn new(head: &[u8]) -> Self {
        Buf { b: [0; N], n: 0 }.put(head)
    }
    pub fn put(mut self, v: &[u8]) -> Self {
        self.b[self.n..self.n + v.len()].copy_from_slice(v);
        self.n += v.len();
        self
    }
    /// Un campo (numero, lunghezza, contenuto).
    pub fn tlv(self, tag: u16, v: &[u8]) -> Self {
        self.put(&tag.to_le_bytes()).put(&(v.len() as u16 + 4).to_le_bytes()).put(v)
    }
    /// Corregge un byte già scritto.
    pub fn set(&mut self, at: usize, v: u8) {
        self.b[at] = v;
    }
    pub fn to(mut self, n: usize) -> Self {
        self.n = n;
        self
    }
}
impl<const N: usize> core::ops::Deref for Buf<N> {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        &self.b[..self.n]
    }
}

/// L'AP nella tabella delle stazioni, e la riga per le trame a tutti.
pub const PEER: u8 = 1;
pub const ALL: u8 = 19;

/// La rete in uso, com'è detta al firmware.
#[derive(Clone, Copy)]
pub struct Net<'a> {
    pub bssid: Mac,
    pub channel: u8,
    pub plan: &'a Plan,
    pub aid: u16,
    /// Forza del segnale, dBm.
    pub rssi: i8,
    /// Intervallo fra i beacon (1024 µs) e ogni quanti c'è quello per chi dorme.
    pub interval: u16,
    pub dtim: u8,
}

impl Net<'_> {
    pub fn five(&self) -> bool {
        self.channel > 14
    }
    pub fn fast(&self) -> bool {
        self.plan.mode != Mode::Legacy
    }
    pub fn vht(&self) -> bool {
        self.fast() && self.five() && self.plan.mode != Mode::Ht
    }
    /// Densità e misura dei gruppi: quello che 802.11n sa dire, e il totale.
    pub fn ht_group(&self) -> u8 {
        self.plan.group.min(3)
    }
}

pub type Msg = Buf<512>;

pub fn device(on: bool, mac: Mac) -> Msg {
    Buf::new(&[0; 4]).tlv(0, &Buf::<8>::new(&[on as u8, 0]).put(&mac))
}

/// Le capacità radio della scheda per banda, come il firmware le vuole nella rete.
fn modes(five: bool) -> (u8, u8) {
    // A, AN, AC, AX a 5 GHz; B, G, GN, AX a 2.4. Poi le velocità di base.
    if five { (0xb1, 0x78) } else { (0x4e, 0x53) }
}

/// La rete: `net` vuota la spegne ma tiene la porta; `active` falso toglie anche quella.
pub fn network(active: bool, net: Option<&Net>) -> Msg {
    let mut b = [0u8; 28];
    b[0] = active as u8;
    b[4..8].copy_from_slice(&0x1_0001u32.to_le_bytes());
    // Collegata (0) o no (1).
    b[8] = net.is_none() as u8;
    if let Some(n) = net {
        b[10..16].copy_from_slice(&n.bssid);
        // La riga delle trame a tutti, due volte.
        (b[16], b[22]) = (ALL, ALL);
        b[18..20].copy_from_slice(&n.interval.to_le_bytes());
        b[20] = n.dtim;
        (b[21], b[24]) = modes(n.five());
    }
    Msg::new(&[0; 4]).tlv(0, &b).tlv(15, &[net.is_some_and(|n| n.fast()) as u8, 0, 0, 0])
}

/// 802.11ax nella rete: soglia oltre cui chiedere il permesso, coda, velocità nostre, colore.
pub fn network_he(h: Option<&He>, streams: u8) -> Msg {
    let map = he_map([0xfff, if streams > 1 { 0xfff } else { 0 }]).to_le_bytes();
    let rts = h.map_or(0, |h| h.rts).max(0);
    let rts = if rts == 0 { 1023 } else { rts }.to_le_bytes();
    let tail = h.map_or(0, |h| h.tail);
    let color = h.map_or(0, |h| h.color);
    Buf::new(&[0; 4])
        .tlv(5, &[rts[0], rts[1], if tail == 0 { 4 } else { tail }, 0, map[0], map[1], 0, 0, 0, 0, 0, 0])
        .tlv(4, &[(color != 0) as u8, color, 0, 0])
}

/// Canale della rete e larghezza.
pub fn network_channel(channel: u8, center: u8, width: u8, streams: u8) -> Msg {
    let side = match channel.cmp(&center) {
        core::cmp::Ordering::Less => 1,
        core::cmp::Ordering::Greater => 3,
        _ => 0,
    };
    let wide = if width > 20 { 4 } else { 0 };
    // Flussi in uscita, antenne in ascolto, spazio breve fra le trame.
    let v = [channel, center, 0, width / 40, streams, (1 << streams) - 1, 1, wide, side, (channel > 14) as u8, 0, 0];
    Buf::new(&[0; 4]).tlv(2, &v)
}

/// Il firmware segue da solo i beacon della rete e avvisa quando spariscono.
pub fn watch(n: &Net) -> Msg {
    let i = n.interval.to_le_bytes();
    Buf::new(&[0; 4]).tlv(22, &[i[0], i[1], n.dtim, 0])
}

/// Mappa a 2 bit per flusso delle MCS di 802.11ax.
pub(crate) fn he_map(mcs: [u16; 2]) -> u16 {
    let one = |m: u16| match m {
        0 => 3,
        m if m & 0xc00 == 0xc00 => 2,
        m if m & 0x300 == 0x300 => 1,
        _ => 0,
    };
    0xfff0 | one(mcs[0]) | one(mcs[1]) << 2
}

pub(crate) fn ht_cap(p: &Plan) -> u16 {
    // Niente risparmio sulle antenne; intervallo breve a 20 e 40 MHz; un flusso con due antenne.
    p.ldpc as u16 | ((p.width > 20) as u16) << 1 | 3 << 2 | ((p.short_gi & 3) as u16) << 5 | (p.stbc as u16) << 8
}

pub(crate) fn vht_body(p: &Plan) -> [u8; 12] {
    let cap = (p.ldpc as u32) << 4 | ((p.short_gi >> 2 & 1) as u32) << 5 | (p.stbc as u32) << 8 | (p.group.min(7) as u32) << 23;
    let one = |m: u16| match m {
        0 => 3,
        m if p.mode == Mode::He || m & 0x200 != 0 => 2,
        m if m & 0x100 != 0 => 1,
        _ => 0,
    };
    let map = (0xfff0u16 | one(p.mcs[0]) | one(p.mcs[1]) << 2).to_le_bytes();
    let c = cap.to_le_bytes();
    [c[0], c[1], c[2], c[3], map[0], map[1], map[0], map[1], 0, 0, 0, 0]
}

fn he_old(h: &He, map: u16) -> [u8; 24] {
    let (m, p) = (&h.mac, &h.phy);
    let bits = [
        (m[0] & 1 != 0, 0),
        (m[4] & 0x02 != 0, 1),
        (m[2] & 0x08 != 0, 2),
        (m[3] & 0x02 != 0, 3),
        (m[4] & 0x40 != 0, 4),
        (p[1] & 0x20 != 0, 6),
        (p[9] & 0x04 != 0, 7),
        (p[6] & 0x20 != 0, 8),
        (p[2] & 0x04 != 0, 9),
        (p[2] & 0x08 != 0, 10),
        (p[7] & 0x10 != 0, 11),
        (p[7] & 0x20 != 0, 12),
        (p[1] & 0x40 != 0, 13),
        (p[7] & 0x04 != 0, 14),
        (p[8] & 0x04 != 0, 15),
        (p[8] & 0x02 != 0, 16),
        (p[2] & 0x02 != 0, 17),
        (p[0] & 0x60 != 0, 18),
        (p[9] & 0x08 != 0, 19),
        (p[9] & 0x10 != 0, 20),
    ];
    let cap = bits.iter().fold(0u32, |c, (on, i)| c | (*on as u32) << i);
    let mut b = [0u8; 24];
    b[..4].copy_from_slice(&cap.to_le_bytes());
    b[4] = m[1] >> 2 & 3;
    b[5] = h.group();
    b[6] = p[0] >> 1 & 3;
    b[7] = p[1] >> 4 & 1;
    // Due portanti uguali: in uscita, in arrivo, per quanti flussi, quanto larghe.
    (b[8], b[9], b[10], b[11]) = (p[3] & 3, p[3] >> 2 & 1, p[3] >> 3 & 3, p[3] >> 5 & 1);
    b[12] = p[8] >> 6;
    b[13] = p[1] & 0xf;
    b[14] = 2;
    b[16..18].copy_from_slice(&map.to_le_bytes());
    b
}

pub(crate) fn he_new(h: &He, map: u16) -> [u8; 24] {
    let mut b = [0u8; 24];
    b[..6].copy_from_slice(&h.mac);
    b[6..17].copy_from_slice(&h.phy);
    // Niente 160 MHz.
    b[6] &= !0x18;
    b[17] = 2;
    b[18..20].copy_from_slice(&map.to_le_bytes());
    b
}

/// Intestazione della riga `who` nella tabella del firmware, con `n` campi, e della sua copia nella
/// tabella del controllore.
pub(crate) fn row(who: u8, n: u8) -> [u8; 8] {
    [0, who, n, 0, 1, if who == ALL { 0x0e } else { 0 }, 0, 0]
}
fn table(who: u8, op: u8, n: u8) -> [u8; 8] {
    [who, op, n, 0, 0, 0, 0, 0]
}
/// Operazioni sulla tabella: da capo, da capo e scrivi, scrivi.
const RESET: u8 = 1;
const WRITE: u8 = 2;

/// Chi è: un AP di una rete normale. `state`: 0 via, 2 in uso; `new`: riga nuova.
pub(crate) fn basic(state: u8, qos: bool, aid: u16, addr: Mac, new: bool) -> [u8; 16] {
    let mut b = [0u8; 16];
    b[..4].copy_from_slice(&0x1_0002u32.to_le_bytes());
    (b[4], b[5]) = (state, qos as u8);
    b[6..8].copy_from_slice(&aid.to_le_bytes());
    b[8..14].copy_from_slice(&addr);
    b[14] = 1 | (new as u8) << 1;
    b
}

fn generic(addr: Mac, own: u8, qos: bool, aid: u16) -> [u8; 16] {
    let mut b = [0u8; 16];
    b[..6].copy_from_slice(&addr);
    (b[6], b[9]) = (own, qos as u8);
    b[12..14].copy_from_slice(&aid.to_le_bytes());
    b
}
/// Riconosce le trame dai due indirizzi e tiene le misure della radio.
const RX: [u8; 8] = [0, 1, 1, 1, 0, 0, 0, 0];
/// Le trame partono verso l'AP; quelle in arrivo restano 802.11 (`raw`) o diventano Ethernet.
fn translate(raw: bool) -> [u8; 4] {
    [1, 0, raw as u8, 0]
}

/// L'AP come stazione: prima dell'associazione (`aid` 0) senza velocità alte, poi con tutto.
pub fn station(n: &Net) -> Msg {
    let (p, ready) = (n.plan, n.aid > 0);
    let (fast, vht) = (ready && n.fast(), ready && n.vht());
    let he = p.he.as_ref().filter(|_| fast && p.mode == Mode::He);
    let map = he_map(p.mcs);
    let top = 5 + fast as u8 * 2 + vht as u8 + he.is_some() as u8 * 2;
    let m = Msg::new(&row(PEER, top)).tlv(0, &basic(2, fast, n.aid, n.bssid, !ready));
    let m = if fast { m.tlv(9, &(ht_cap(p) as u32).to_le_bytes()) } else { m };
    let m = if vht { m.tlv(10, &vht_body(p)) } else { m };
    // La scheda può riunire fino a otto pacchetti in una trama, se l'AP accetta (vedi `sending`).
    let m = if fast { m.tlv(15, &[8, (vht && p.big > 0) as u8, 1, 0]) } else { m };
    let m = match he {
        Some(h) => m.tlv(14, &he_old(h, map)).tlv(25, &he_new(h, map)),
        None => m,
    };
    let (basic_rates, legacy) = if n.five() { (0x15, 0x3fc0u16) } else { (0x0f, 0x3fcf) };
    let mut kinds = if n.five() { 8 } else { 3 };
    if fast {
        kinds |= 0x10 | (vht as u8) << 5 | (he.is_some() as u8) << 6;
    }
    let group = if fast { n.ht_group() | p.spacing << 2 } else { 0 };
    let level = if ready { (2 * (n.rssi as i32 + 110)).clamp(0, 255) as u8 } else { 0xdc };
    let m = m.tlv(21, &[basic_rates, 0, kinds, group, 0, level, 0, 0]);
    let mut r = [0u8; 12];
    r[..2].copy_from_slice(&legacy.to_le_bytes());
    if fast {
        (r[2], r[3]) = (0xff, if p.streams() > 1 { 0xff } else { 0 });
    }
    let m = m.tlv(1, &r);
    let mode = if vht { p.width / 40 | (p.streams() - 1) << 4 } else { 0 };
    let m = m.tlv(7, &[0, 0, 0, 0, if ready { 2 } else { 0 }, mode, 0, 0]);
    // La stessa riga per il controllore.
    let w = Buf::<128>::new(&table(PEER, RESET, 4 + fast as u8 + vht as u8))
        .tlv(0, &generic(n.bssid, 0, fast, n.aid))
        .tlv(1, &RX)
        .tlv(6, &translate(true));
    let w = if fast { w.tlv(2, &[1, p.ldpc as u8, if vht { p.group.min(7) } else { n.ht_group() }, p.spacing, 0, 0, 0, 0]) } else { w };
    let w = if vht { w.tlv(3, &[p.ldpc as u8, 0, 1, 0, 0, 0, 0, 0]) } else { w };
    m.tlv(13, &w.tlv(13, &[0; 4]))
}

/// Dimentica l'AP.
pub fn station_gone(n: &Net) -> Msg {
    Msg::new(&row(PEER, 2)).tlv(0, &basic(0, n.fast(), n.aid, n.bssid, false)).tlv(13, &table(PEER, RESET, 0))
}

/// Le trame dell'AP per noi arrivano già tradotte in Ethernet.
pub fn station_translate() -> Msg {
    Msg::new(&row(PEER, 1)).tlv(13, &Buf::<32>::new(&table(PEER, WRITE, 1)).tlv(6, &translate(false)))
}

/// La riga per le trame a tutti della rete (o nessuna).
pub fn station_all(bssid: Option<Mac>) -> Msg {
    let w = Buf::<64>::new(&table(ALL, RESET, 3))
        .tlv(0, &generic(bssid.unwrap_or([0; 6]), 0x0e, false, 0))
        .tlv(1, &RX)
        .tlv(6, &translate(true));
    Msg::new(&row(ALL, 1)).tlv(13, &w)
}

/// Finestra dei gruppi per `tid`: in arrivo dal numero `first`, o in partenza; larga 0 si chiude.
/// Un comando per il controllore, uno per il firmware.
pub fn window(sending: bool, tid: u8, first: u16, size: u16, joined: bool, bssid: Mac) -> [Msg; 2] {
    let (on, n, s) = (size > 0, size.to_le_bytes(), first.to_le_bytes());
    let kind = if sending { 1 } else { 2 };
    let mut b = [0u8; 24];
    (b[0], b[1]) = (tid, kind);
    b[8..10].copy_from_slice(&n);
    if sending {
        b[4..6].copy_from_slice(&s);
        b[6] = on as u8;
    } else {
        b[10..16].copy_from_slice(&bssid);
        (b[16], b[18]) = (tid, 1);
    }
    [
        Msg::new(&row(PEER, 1)).tlv(13, &Buf::<48>::new(&table(PEER, WRITE, 1)).tlv(8, &b)),
        Msg::new(&row(PEER, 1)).tlv(6, &[tid, kind, joined as u8, (on as u8) << tid, s[0], s[1], n[0], n[1]]),
    ]
}

/// Chiave AES-CCMP `slot`: di coppia, o per le trame a tutti.
pub fn key(group: bool, slot: u8, k: &[u8; 16]) -> Msg {
    let m = Msg::new(&row(if group { ALL } else { PEER }, 1));
    // La lunghezza dichiarata copre una chiave sola; il posto della seconda va mandato lo stesso.
    let m = m.put(&[17, 0, 44, 0, 0, 1, 0, 0, 5, 36, slot, 16]).put(k);
    let n = m.len() + 16 + 36;
    m.to(n)
}

/// Tiene la radio su `channel` (20 MHz) per collegarsi, al massimo `ms`.
pub fn reserve(token: u8, channel: u8, ms: u32) -> Msg {
    let t = ms.to_le_bytes();
    let band = 1 + (channel > 14) as u8;
    Buf::new(&[0; 4]).tlv(0, &[0, token, channel, 0, band, 0, channel, 0, 0, channel, 0, 0, t[0], t[1], t[2], t[3], 0xff, 0, 0, 0])
}
pub fn release(token: u8) -> Msg {
    Buf::new(&[0; 4]).tlv(1, &[0, token, 0xff, 0, 0, 0, 0, 0])
}

/// Canali che si usano, con le regole che Linux dà al firmware per il mondo intero (`00`): dove si può
/// trasmettere per primi (bit 1), dove ci sono radar (bit 3), da che lato si può allargare.
pub const CHANNELS: [(u8, u32); 39] = [
    (1, 0x801a0), (2, 0x801a0), (3, 0x801a0), (4, 0x801a0), (5, 0x80180), (6, 0x80180),
    (7, 0x80180), (8, 0x80180), (9, 0x80180), (10, 0x80190), (11, 0x80190), (12, 0x80112),
    (13, 0x80112), (14, 0x801f2), (36, 0x80022), (40, 0x80002), (44, 0x80002), (48, 0x80002),
    (52, 0x8000a), (56, 0x8000a), (60, 0x8000a), (64, 0x8001a), (100, 0x8002a), (104, 0x8000a),
    (108, 0x8000a), (112, 0x8000a), (116, 0x8000a), (120, 0x8000a), (124, 0x8000a), (128, 0x8000a),
    (132, 0x8000a), (136, 0x8000a), (140, 0x8000a), (144, 0x8001a), (149, 0x80122), (153, 0x80102),
    (157, 0x80102), (161, 0x80102), (165, 0x80112),
];

pub fn channels() -> Msg {
    // Fino a 40 MHz a 2.4 GHz, tutto a 5; quanti per banda.
    let mut m = Msg::new(&[b'0', b'0', 0, 0, 0, 3, 3, 0, 14, 25, 0, 0]);
    for (n, f) in CHANNELS {
        m = m.put(&[n, 0, 0, 0]).put(&f.to_le_bytes());
    }
    m
}

const BAND_5: [u8; 48] = [
    36, 38, 40, 42, 44, 46, 48, 50, 52, 54, 56, 58, 60, 62, 64, 100, 102, 104, 106, 108, 110, 112, 114, 116, 118, 120, 122, 124, 126,
    128, 132, 134, 136, 138, 140, 142, 144, 149, 151, 153, 155, 157, 159, 161, 165, 169, 173, 177,
];
/// Quanti comandi servono per i limiti di potenza.
pub const POWERS: usize = 8;

/// Potenza massima per canale e velocità, il comando `i` di `POWERS`: 20 dBm dove si può trasmettere,
/// come chiede il regolamento per il mondo intero. Quella vera la sceglie il firmware, più bassa, coi
/// limiti di MediaTek (`country`) e la memoria di fabbrica.
pub fn powers(i: usize) -> Buf<1344> {
    let low = i < 2;
    let mut all = [0u8; 48];
    let list = if low {
        (1..=14).for_each(|c| all[c - 1] = c as u8);
        &all[..14]
    } else {
        &BAND_5[..]
    };
    let k = if low { i } else { i - 2 };
    let list = &list[k * 8..(k * 8 + 8).min(list.len())];
    let mut m = Buf::new(&[0, 0, 0, 0, list.len() as u8, 2 - low as u8, (i == POWERS - 1) as u8, 0, b'0', b'0']).to(44);
    for &c in list {
        let mut p = [0x7f; 161];
        if CHANNELS.iter().any(|x| x.0 == c) {
            p.fill(40);
            // Posti che non corrispondono a nessuna velocità; a 5 GHz nemmeno quelli di 802.11b.
            for at in [39, 51, 63, 75] {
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

/// Regole di potenza di MediaTek per un paese (`rule`, dal file del firmware).
pub fn country(table: u8, code: [u8; 2], kind: [u8; 2], rule: &[u8]) -> Buf<2048> {
    let len = (76 + rule.len() as u16).to_le_bytes();
    Buf::new(&[1, 0, len[0], len[1], table, 0, 0, 0, code[0], code[1], kind[0], kind[1], 0, 0xff]).to(76).put(rule)
}

/// Impostazione a parole.
pub fn config(text: &str) -> Buf<328> {
    Buf::new(&[0; 8]).put(text.as_bytes()).to(328)
}

/// Filtro della ricezione: di norma, e che cosa fare dei beacon della rete in uso.
pub fn rx_filter(mode: u8, kinds: u32, bits: u32, set: u8) -> Buf<68> {
    Buf::new(&[0, 0, 0, 0, mode, 0, 0, 0]).put(&kinds.to_le_bytes()).put(&bits.to_le_bytes()).put(&[set]).to(68)
}

/// Attese per priorità (normale, sfondo, video, voce) senza rete e con una rete.
pub fn edca(joined: bool) -> Msg {
    const IDLE: [[u16; 4]; 4] = [[15, 1023, 0, 2]; 4];
    const WMM: [[u16; 4]; 4] = [[15, 1023, 0, 3], [15, 1023, 0, 7], [7, 15, 94, 2], [3, 7, 47, 2]];
    let mut m = Msg::new(&[]);
    for q in if joined { WMM } else { IDLE } {
        for v in q {
            m = m.put(&v.to_le_bytes());
        }
        m = m.put(&[0, 0]);
    }
    m.put(&[0, joined as u8, 0, 0])
}

/// Attese dopo una trasmissione su invito, dall'AP (per BE, BK, VI, VO).
pub fn mu_edca(w: Option<&[[u8; 3]; 4]>) -> Msg {
    let mut m = Msg::new(&[0, 0, 0, 0, 0, w.is_some() as u8, 0, 0]);
    let none = [[0; 3]; 4];
    let w = w.unwrap_or(&none);
    for q in w {
        m = m.put(&[q[1] & 0xf, q[1] >> 4, q[0], 0, q[2], 0, 0, 0]);
    }
    m.to(72)
}

/// Canale di partenza e antenne in ascolto.
pub fn rx_path(streams: u8) -> Msg {
    let mut b = [0u8; 76];
    (b[0], b[1], b[3], b[4]) = (36, 36, streams, (1 << streams) - 1);
    b[10] = 1;
    Msg::new(&b)
}

/// Ricerca su tutti i canali. `rates`: gli elementi delle sonde.
pub fn scan(seq: u8) -> Buf<1186> {
    // Attiva con sonde senza nome, due per canale; a pezzi, per non perdere la rete in uso.
    let m = Buf::<1186>::new(&[seq, 0, 1, 1, 0, 2, 0x20, 1]).to(8 + 144 + 6);
    // Fino a 32 canali qui, gli altri in fondo.
    let m = m.put(&[4, 32]);
    let entry = |c: u8| [1 + (c > 14) as u8, c];
    let mut list = CHANNELS.iter().filter(|c| c.0 != 14);
    let mut m = m;
    for c in list.by_ref().take(32) {
        m = m.put(&entry(c.0));
    }
    const RATES: [u8; 26] =
        [1, 8, 2, 4, 11, 22, 12, 18, 24, 36, 50, 4, 48, 72, 96, 108, 1, 8, 12, 18, 24, 36, 48, 72, 96, 108];
    let m = m.put(&(RATES.len() as u16).to_le_bytes()).put(&RATES).to(224 + 600);
    let m = m.put(&[(CHANNELS.len() - 1 - 32) as u8, 0, 0, 0]);
    let mut m = m;
    for c in list {
        m = m.put(&entry(c.0));
    }
    m.to(828 + 64 + 216).put(&[0xff; 6]).to(1186)
}

/// 802.11ax come lo dichiara Linux per queste schede, meno quello che qui non si fa: campo di
/// controllo nelle trame, pacchetti riuniti nei gruppi in arrivo, 160 MHz, tabella delle code (si
/// chiede sempre la più lunga).
pub fn he_caps(big: bool, channel: u8) -> he::Base {
    let width = if channel > 14 { 0x44 } else { 0x22 };
    let (feedback, far) = if big { (0x6d, 0x4e) } else { (0x0d, 0x42) };
    [0, 8, 0, 0x18, 0, 0, width, 0x70, 0xce, 0x12, feedback, 0xc0, 0x33, 6, far, 0xbf, 0]
}
