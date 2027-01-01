//! Comandi al firmware (API 72 e 77, e 92 e 93 per BE200 e BE201): solo la disposizione dei byte, provata nei test.
use haiku_wifi::he::He;
use haiku_wifi::ht::{Mode, Plan};
use haiku_wifi::mac::{Mac, BROADCAST};

/// Scrittore di campi little endian a posto fisso.
pub struct Buf<const N: usize>(pub [u8; N]);

impl<const N: usize> Buf<N> {
    pub fn new() -> Self {
        Buf([0; N])
    }
    pub fn b(&mut self, at: usize, v: &[u8]) -> &mut Self {
        self.0[at..at + v.len()].copy_from_slice(v);
        self
    }
    pub fn w8(&mut self, at: usize, v: u8) -> &mut Self {
        self.b(at, &[v])
    }
    pub fn w16(&mut self, at: usize, v: u16) -> &mut Self {
        self.b(at, &v.to_le_bytes())
    }
    pub fn w32(&mut self, at: usize, v: u32) -> &mut Self {
        self.b(at, &v.to_le_bytes())
    }
    pub fn w64(&mut self, at: usize, v: u64) -> &mut Self {
        self.b(at, &v.to_le_bytes())
    }
}

pub const ADD: u32 = 1;
pub const MODIFY: u32 = 2;

/// Gruppi e numeri dei comandi e degli avvisi usati.
pub mod id {
    pub const ALIVE: (u8, u8) = (0, 0x01);
    pub const ERROR: (u8, u8) = (0, 0x02);
    pub const INIT_COMPLETE: (u8, u8) = (0, 0x04);
    pub const PHY_CONTEXT: (u8, u8) = (0, 0x08);
    pub const SCAN_CFG: (u8, u8) = (0, 0x0c);
    pub const SCAN_REQ: (u8, u8) = (0, 0x0d);
    pub const SCAN_ABORT: (u8, u8) = (0, 0x0e);
    pub const SCAN_DONE: (u8, u8) = (0, 0x0f);
    pub const ADD_STA_KEY: (u8, u8) = (0, 0x17);
    pub const ADD_STA: (u8, u8) = (0, 0x18);
    pub const TX: (u8, u8) = (0, 0x1c);
    /// Come `QUEUE_CONFIG`, prima dell'API 77.
    pub const QUEUE_OLD: (u8, u8) = (0, 0x1d);
    pub const MAC_CONTEXT: (u8, u8) = (0, 0x28);
    pub const BINDING: (u8, u8) = (0, 0x2b);
    pub const POWER: (u8, u8) = (0, 0x77);
    pub const TX_ANT: (u8, u8) = (0, 0x98);
    pub const BT_CONFIG: (u8, u8) = (0, 0x9b);
    pub const MISSED_BEACONS: (u8, u8) = (0, 0xa2);
    pub const MAC_POWER: (u8, u8) = (0, 0xa9);
    pub const RX_MPDU: (u8, u8) = (0, 0xc1);
    pub const BAR_RELEASE: (u8, u8) = (0, 0xc2);
    pub const RELEASE: (u8, u8) = (0, 0xc3);
    pub const BA_NOTE: (u8, u8) = (0, 0xc5);
    pub const MCC_UPDATE: (u8, u8) = (0, 0xc8);
    pub const SF_CFG: (u8, u8) = (0, 0xd1);
    pub const SOC_CONFIG: (u8, u8) = (2, 0x01);
    pub const INIT_CFG: (u8, u8) = (2, 0x03);
    pub const SESSION: (u8, u8) = (3, 0x05);
    /// BE200 e BE201: MAC, legame con la radio e stazione, al posto di `MAC_CONTEXT`, `BINDING`, `ADD_STA` e `HE_STATION`.
    pub const MAC_CONFIG: (u8, u8) = (3, 0x08);
    pub const LINK_CONFIG: (u8, u8) = (3, 0x09);
    pub const STA_CONFIG: (u8, u8) = (3, 0x0a);
    pub const SESSION_NOTE: (u8, u8) = (3, 0xfb);
    pub const TEMP_THS: (u8, u8) = (4, 0x04);
    pub const HE_STATION: (u8, u8) = (5, 0x07);
    pub const RLC_CONFIG: (u8, u8) = (5, 0x08);
    pub const TLC_CONFIG: (u8, u8) = (5, 0x0f);
    pub const RX_GROUPS: (u8, u8) = (5, 0x16);
    pub const QUEUE_CONFIG: (u8, u8) = (5, 0x17);
    /// BE200 e BE201: chiavi, al posto di `ADD_STA_KEY`.
    pub const SEC_KEY: (u8, u8) = (5, 0x18);
    pub const NVM_COMPLETE: (u8, u8) = (0x0c, 0x00);
    pub const NVM_INFO: (u8, u8) = (0x0c, 0x02);
}

/// Un canale che le regole del paese permettono.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Channel {
    pub number: u8,
    /// Il firmware vi può mandare sonde.
    pub active: bool,
    /// Larghezza massima permessa partendo da qui, in MHz.
    pub width: u8,
}

/// Canali nell'ordine delle tabelle del firmware (2,4 e 5 GHz; i 6 GHz che seguono non servono).
const CHANNELS: [u8; 51] = [
    1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 36, 40, 44, 48, 52, 56, 60, 64, 68, 72, 76, 80, 84, 88, 92, 96, 100, 104, 108, 112, 116, 120, 124, 128, 132, 136,
    140, 144, 149, 153, 157, 161, 165, 169, 173, 177, 181,
];
pub const MAX_CHANNELS: usize = CHANNELS.len();

/// Tabella dei permessi (`u32` per canale) → canali usabili.
pub fn channels(table: &[u8]) -> ([Channel; MAX_CHANNELS], usize) {
    let (mut out, mut n) = ([Channel::default(); MAX_CHANNELS], 0);
    for (&number, f) in CHANNELS.iter().zip(table.chunks_exact(4)) {
        if f[0] & 1 != 0 {
            out[n] = Channel { number, active: f[0] & 8 != 0, width: if f[1] & 4 != 0 { 80 } else if f[1] & 2 != 0 { 40 } else { 20 } };
            n += 1;
        }
    }
    (out, n)
}

/// Banda per il firmware: 0 = 5 GHz, 1 = 2,4 GHz.
fn band(channel: u8) -> u8 {
    (channel <= 14) as u8
}

pub fn smart_fifo(associated: bool) -> Buf<92> {
    let mut b = Buf::new();
    b.w32(0, if associated { 1 } else { 3 }).w32(4, 4096).w32(8, if associated { 4096 } else { 8192 });
    for i in 0..10 {
        b.w32(12 + 4 * i, 1_000_000);
    }
    let full: [u32; 10] = if associated { [2016, 320, 2016, 320, 10016, 2016, 2016, 320, 2016, 320] } else { [400, 160, 400, 160, 400, 160, 400, 160, 400, 160] };
    for (i, v) in full.into_iter().enumerate() {
        b.w32(52 + 4 * i, v);
    }
    b
}

pub fn mcc_update() -> Buf<28> {
    let mut b = Buf::new();
    // "ZZ": il paese che la scheda sa già.
    b.w16(0, (b'Z' as u16) << 8 | b'Z' as u16).w8(2, 0x10);
    b
}

/// Lunghezza del comando di scansione.
pub const SCAN_LEN: usize = 1940;

/// Scansione di tutti i `chans` con una sonda a tutte le reti. `linked`: torna spesso sul canale
/// della rete in uso. `bz`: la forma di BE200 e BE201, con la banda tra le opzioni del canale.
pub fn scan(own: Mac, chans: &[Channel], linked: bool, bz: bool) -> Buf<SCAN_LEN> {
    const GEN: usize = 8;
    const CH: usize = 44;
    const PERIOD: usize = 584;
    const PROBE: usize = 596;
    const BUF: usize = PROBE + 20;
    let mut b = Buf::new();
    b.w32(4, 6);
    // Riferisci tutte le reti, permanenza adattiva.
    b.w16(GEN, 0x82).b(GEN + 4, &[10, 10, 2, 8, 10]).w16(GEN + 10, 300).w32(GEN + 28, 6).b(GEN + 32, &[110, 110]);
    if linked {
        // Fuori al massimo 120 unità, poi 30 a casa, per tutte e due le radio.
        b.w32(GEN + 12, 120).w32(GEN + 16, 120).w32(GEN + 20, 30).w32(GEN + 24, 30);
    }
    b.b(CH, &[0x20, chans.len() as u8, 10, 2]);
    for (i, c) in chans.iter().enumerate() {
        let at = CH + 4 + 8 * i;
        let band = band(c.number);
        let (high, low) = if bz { (band, 0) } else { (0, band) };
        b.w32(at, c.active as u32 | (high as u32) << 30).b(at + 4, &[c.number, low, 1, 0]);
    }
    b.w8(PERIOD + 2, 1);
    // Sonda: intestazione con nome vuoto, poi le velocità per banda; il firmware mette il canale.
    let head = 26;
    let mut h = [0u8; 26];
    h[0] = 0x40;
    h[4..10].copy_from_slice(&BROADCAST);
    h[10..16].copy_from_slice(&own);
    h[16..22].copy_from_slice(&BROADCAST);
    let low: [u8; 19] = [1, 8, 2, 4, 11, 22, 12, 18, 24, 36, 50, 4, 48, 72, 96, 108, 3, 1, 0];
    let high: [u8; 10] = [1, 8, 12, 18, 24, 36, 48, 72, 96, 108];
    b.b(BUF, &h).b(BUF + head, &low).b(BUF + head + low.len(), &high);
    b.w16(PROBE + 2, head as u16);
    b.w16(PROBE + 4, head as u16).w16(PROBE + 6, low.len() as u16);
    b.w16(PROBE + 8, (head + low.len()) as u16).w16(PROBE + 10, high.len() as u16);
    b
}

/// Interruzione della scansione 0.
pub fn scan_abort() -> Buf<8> {
    Buf::new()
}

pub fn phy_context(action: u32, channel: u8, p: &Plan) -> Buf<32> {
    let mut b = Buf::new();
    b.w32(4, action).w32(8, channel as u32).w8(12, band(channel));
    if p.width > 20 {
        // Posto del canale rispetto al centro: distanza (10 MHz, poi 30) e bit 2 se sta sopra.
        let far = (channel.abs_diff(p.center) * 5).saturating_sub(10) / 20;
        b.w8(13, p.width / 40).w8(14, far | ((channel > p.center) as u8) << 2);
    }
    b
}

/// Antenne di ricezione: tutte e due, per la diversità anche con un solo flusso.
pub fn rlc(rx_ant: u8) -> Buf<32> {
    let mut b = Buf::new();
    b.w32(4, (rx_ant as u32) << 1 | 2 << 10 | 2 << 12);
    b
}

pub fn binding() -> Buf<28> {
    let mut b = Buf::new();
    b.w32(4, ADD).w32(12, u32::MAX).w32(16, u32::MAX);
    b
}

/// Istante di un beacon dell'AP, per agganciarsi al suo orologio.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Beacon {
    /// Orologio dell'AP nel beacon e orologio della scheda all'arrivo.
    pub tsf: u64,
    pub local: u32,
    /// Intervallo (unità da 1024 µs), periodo e conto del DTIM.
    pub interval: u16,
    pub dtim_period: u8,
    pub dtim_count: u8,
    pub short_slot: bool,
}

impl Beacon {
    /// Da un beacon intero, se porta l'elemento TIM.
    pub fn parse(f: &[u8], local: u32) -> Option<Beacon> {
        if f.len() < 36 || f[0] != 0x80 {
            return None;
        }
        let mut b = Beacon { tsf: u64::from_le_bytes(f[24..32].try_into().ok()?), local, interval: u16::from_le_bytes([f[32], f[33]]), ..Default::default() };
        b.short_slot = f[35] & 4 != 0;
        let mut e = &f[36..];
        while let [id, len, rest @ ..] = e {
            let v = rest.get(..*len as usize)?;
            if *id == 5 && v.len() >= 2 {
                (b.dtim_count, b.dtim_period) = (v[0], v[1]);
                return (b.interval > 0 && b.dtim_period > 0).then_some(b);
            }
            e = &rest[*len as usize..];
        }
        None
    }
}

/// Velocità delle conferme: 1-11 a 2,4 GHz; 6, 12 e 24 ovunque.
fn basic(channel: u8) -> (u32, u32) {
    (if channel <= 14 { 0xf } else { 0 }, 0x15)
}

/// L'AP chiede di proteggersi dalle schede vecchie intorno.
fn guarded(p: &Plan) -> bool {
    p.mode != Mode::Legacy && (matches!(p.protect, 1 | 3) || p.protect == 2 && p.width > 20)
}

/// Turni per priorità (BK, BE, VI, VO) da `at`, 8 byte l'uno; `first`: coda di trasmissione del primo.
fn turns<const N: usize>(b: &mut Buf<N>, at: usize, first: u8) {
    for (i, (min, max, aifs, txop)) in [(15u16, 1023u16, 7u8, 0u16), (15, 1023, 3, 0), (7, 15, 2, 3008), (3, 7, 2, 1504)].into_iter().enumerate() {
        let at = at + 8 * i;
        b.w16(at, min).w16(at + 2, max).w8(at + 4, aifs).w8(at + 5, first << i).w16(at + 6, txop);
    }
}

/// Attese dopo una trasmissione su invito da `at`, nello stesso ordine.
fn waits<const N: usize>(b: &mut Buf<N>, at: usize, w: &[[u8; 3]; 4]) {
    for (i, w) in [w[1], w[0], w[2], w[3]].into_iter().enumerate() {
        let at = at + 8 * i;
        b.w16(at, w[1] as u16 & 0xf).w16(at + 2, w[1] as u16 >> 4).w16(at + 4, w[0] as u16 & 0xf).w16(at + 6, w[2] as u16);
    }
}

/// Contesto MAC di una stazione: `bss` = (BSSID, canale, modo), `joined` = (beacon, numero dato dall'AP).
pub fn mac_context(action: u32, own: Mac, bss: Option<(Mac, u8, Plan)>, joined: Option<(Beacon, u16)>) -> Buf<148> {
    let (bssid, channel, p) = bss.unwrap_or((BROADCAST, 1, Plan::default()));
    let mut b = Buf::new();
    b.w32(4, action).w32(8, 5).b(16, &own).b(24, &bssid);
    b.w32(32, basic(channel).0).w32(36, basic(channel).1);
    if channel > 14 || joined.is_some_and(|j| j.0.short_slot) {
        b.w32(48, 0x10);
    }
    let mut he = false;
    if p.mode != Mode::Legacy {
        // Priorità e 802.11n; protezione dalle schede vecchie se l'AP la chiede.
        b.w32(56, 1 | 2);
        he = p.he.is_some();
        if guarded(&p) {
            b.w32(40, 1 << 23 | 1 << 24);
        }
    }
    // Trame a tutti; i beacon solo finché non si è collegati.
    b.w32(52, if joined.is_some() { 4 } else { 0x44 } | (he as u32) << 14);
    turns(&mut b, 60, 2);
    const STA: usize = 100;
    b.w32(STA + 32, 10);
    if let Some((k, aid)) = joined {
        let wait = k.dtim_count as u64 * k.interval as u64 * 1024;
        b.w32(STA, 1).w32(STA + 4, k.local.wrapping_add(wait as u32)).w64(STA + 8, k.tsf.wrapping_add(wait));
        b.w32(STA + 16, k.interval as u32).w32(STA + 24, k.interval as u32 * k.dtim_period as u32);
        b.w32(STA + 36, aid as u32).w32(STA + 40, k.local);
    }
    b
}

/// L'AP come stazione 0; di nuovo con `aid` e il modo scelto dopo l'associazione.
pub fn station(ap: Mac, joined: Option<(u16, Plan)>) -> Buf<48> {
    let (aid, p) = (joined.map(|j| j.0), joined.map(|j| j.1).unwrap_or_default());
    let mut b = Buf::new();
    b.w8(0, aid.is_some() as u8).w16(2, 0xffff).b(8, &ap);
    // Larghezza e flussi si dicono sempre; i gruppi che l'AP accetta solo da 802.11n in su.
    let (mut flags, mut mask) = (0, 3 << 26 | 3 << 28 | 1 << 17);
    if p.mode != Mode::Legacy {
        flags = (p.width as u32 / 40) << 26 | (p.streams() as u32 - 1) << 28 | (p.group.min(9) as u32) << 19 | (p.spacing as u32) << 23;
        mask |= 0xf << 19 | 7 << 23;
    }
    b.w32(20, flags).w32(24, mask).w16(36, aid.unwrap_or(0));
    b
}

/// Radio riservata all'associazione per `ms`.
pub fn session(ms: u32) -> Buf<24> {
    let mut b = Buf::new();
    b.w32(4, ADD).w32(12, ms * 1000 / 1024);
    b
}

/// Chiusura fino all'API 72: per numero della finestra.
pub fn rx_groups_end(window: u8) -> Buf<16> {
    let mut b = Buf::new();
    b.w32(0, 2).w32(4, window as u32);
    b
}

/// Finestra di ricezione per i gruppi di una priorità: aperta da `first`, o chiusa.
pub fn rx_groups(tid: u8, open: Option<(u16, u16)>) -> Buf<16> {
    let mut b = Buf::new();
    b.w32(0, if open.is_some() { 0 } else { 2 }).w32(4, 1).w8(8, tid);
    if let Some((first, window)) = open {
        b.w16(12, first).w16(14, window);
    }
    b
}

/// Scelta della velocità al firmware tra quelle comuni con l'AP. Coi gruppi in uscita fa tutto lui.
pub fn rates(channel: u8, antennas: u8, p: &Plan) -> Buf<28> {
    let mut b = Buf::new();
    b.w8(6, antennas).w16(10, if channel <= 14 { 0xfff } else { 0xff0 });
    if p.mode != Mode::Legacy {
        b.w8(4, p.width / 40).w8(5, p.mode as u8).w8(7, if p.mode == Mode::He { 0 } else { p.short_gi }).w16(8, p.stbc as u16 | (p.ldpc as u16) << 1 | (p.he.is_some_and(|h| h.dcm()) as u16) << 3);
        b.w16(12, p.mcs[0]).w16(18, p.mcs[1]);
    }
    b
}

/// Come parlare con un AP 802.11ax. `radar`: canale dove le trasmissioni strette possono sembrare un
/// radar a chi non le conosce, quindi si vietano.
pub fn he_station(h: &He, radar: bool) -> Buf<88> {
    let mut b = Buf::new();
    // Code valide; niente conferme miste, che non dichiariamo.
    let mut flags = 1 << 8 | 1 << 13 | (radar as u32) << 14;
    flags |= ((h.mac[2] >> 5 & 1) as u32) << 7 | ((h.mac[2] >> 7) as u32) << 11;
    b.w8(1, 8);
    for (i, p) in h.pad.iter().flatten().enumerate() {
        b.b(24 + 2 * i, p);
    }
    b.w8(40, h.color).w8(41, h.tail).w16(42, h.rts);
    if let Some(w) = h.waits {
        flags |= 1 << 12;
        waits(&mut b, 48, &w);
    }
    b.w32(4, flags);
    b
}

/// Chiave CCMP nel posto `slot` della scheda.
pub fn key(slot: u8, keyid: u8, group: bool, mfp: bool, k: &[u8; 16]) -> Buf<76> {
    let mut b = Buf::new();
    let flags = 2 | 8 | (keyid as u16 & 3) << 8 | (group as u16) << 14 | (mfp as u16) << 15;
    b.w8(1, slot).w16(2, flags).b(4, k);
    b
}

/// BE200 e BE201: il MAC di una stazione, collegata col numero `aid` dato dall'AP.
pub fn mac_config(action: u32, own: Mac, he: bool, aid: Option<u16>) -> Buf<52> {
    let mut b = Buf::new();
    // Trame a tutti; i beacon solo finché non si è collegati.
    b.w32(4, action).w32(8, 5).b(12, &own).w32(20, if aid.is_some() { 4 } else { 4 | 8 });
    b.w16(24, he as u16).w32(32, 1).w8(36, aid.is_some() as u8).w16(40, aid.unwrap_or(0));
    b
}

/// Il legame tra MAC e radio, non ancora scelta.
pub fn link_add(own: Mac) -> Buf<208> {
    let mut b = Buf::new();
    b.w32(0, ADD).w32(12, u32::MAX).b(16, &own);
    b
}

/// Quali parti del legame cambiano.
pub const LINK_ACTIVE: u32 = 1;
pub const LINK_RATES: u32 = 2;
pub const LINK_SET: u32 = 4 | 8;
pub const LINK_BEACON: u32 = 0x10;
const LINK_HE: u32 = 0x20;

/// Il legame sulla radio 0. Con `beacon`, a MAC già collegato, anche 802.11ax: prima il firmware non lo vuole.
/// `radar` come in `he_station`.
pub fn link(own: Mac, channel: u8, p: &Plan, change: u32, active: bool, beacon: Option<Beacon>) -> Buf<208> {
    let mut b = Buf::new();
    let (cck, ofdm) = basic(channel);
    b.w32(0, MODIFY).b(16, &own).w32(28, active as u32).w32(36, cck).w32(40, ofdm);
    b.w32(48, (channel > 14 || beacon.is_some_and(|b| b.short_slot)) as u32);
    if p.mode != Mode::Legacy {
        b.w32(52, if guarded(p) { 2 | 4 } else { 0 }).w32(56, 1 | 2);
    }
    turns(&mut b, 60, 1);
    if let Some(k) = beacon {
        b.w32(136, k.interval as u32).w32(140, k.interval as u32 * k.dtim_period as u32);
    }
    let (mut flags, mut he) = (0, 0);
    if let Some(h) = p.he.filter(|_| beacon.is_some()) {
        he = LINK_HE;
        b.w8(100, h.tail).w16(146, h.rts).w8(165, h.color);
        flags = (h.color == 0) as u32 | (radar(channel) as u32) << 2;
        if let Some(w) = h.waits {
            flags |= 2;
            waits(&mut b, 104, &w);
        }
    }
    b.w32(24, change | he).w32(148, flags).w32(152, flags);
    b
}

/// Canale dove le trasmissioni strette possono sembrare un radar a chi non le conosce.
pub fn radar(channel: u8) -> bool {
    (52..=144).contains(&channel)
}

/// L'AP come stazione 0 per BE200 e BE201. `mfp`: gestione protetta, anche finché non si sa.
pub fn sta_config(ap: Mac, joined: Option<(u16, Plan)>, mfp: bool) -> Buf<96> {
    let (aid, p) = joined.unwrap_or_default();
    let mut b = Buf::new();
    b.b(8, &ap).b(16, &ap).w32(28, aid as u32).w32(36, mfp as u32).w32(40, (p.streams() > 1) as u32);
    if p.mode != Mode::Legacy {
        b.w32(56, p.spacing as u32).w32(60, p.group as u32).w32(64, 128);
    }
    if let Some(h) = &p.he {
        b.w32(48, (h.mac[2] >> 7) as u32);
        for (n, widths) in h.pad.iter().enumerate() {
            // I 320 MHz dopo le quattro larghezze note: niente code.
            for (w, q) in widths.iter().chain(&[[7, 7]]).enumerate() {
                b.b(72 + 10 * n + 2 * w, q);
            }
        }
    }
    b
}

/// Chiave CCMP della stazione 0 per BE200 e BE201: la scheda sa da sé dove metterla.
pub fn sec_key(keyid: u8, group: bool, mfp: bool, k: &[u8; 16]) -> Buf<80> {
    let mut b = Buf::new();
    b.w32(0, ADD).w32(4, 1).w32(8, keyid as u32).w32(12, 2 | (mfp as u32) << 5 | (group as u32) << 6).b(16, k);
    b
}

pub fn mac_power() -> Buf<40> {
    let mut b = Buf::new();
    b.w16(6, 25); // un frame vuoto ogni 25 s di silenzio
    b
}
