//! Wi-Fi Intel AX200, AX201 (famiglia 22000), AX210, AX211 (generazione 3), BE200 e BE201, sans-io. Il driver accende la scheda, le dà il
//! firmware chiuso di Intel (non modificato, API 72, 77, 92 o 93) e gli parla a comandi: scansione, collegamento
//! a reti aperte, WPA2 e WPA3 (`haiku_wifi::mac::Link`), dati Ethernet cifrati dalla scheda.
//!
//! Scritto dai fatti del driver iwlwifi di Linux (formati, ordine dei comandi), non dal suo
//! codice. Velocità fino a 802.11ax a 80 MHz e due flussi (1201 Mbit/s), a gruppi di trame nei due
//! versi. Limiti voluti: niente 160 MHz, un pacchetto per trama, una coda dati, niente risparmio energetico, niente
//! 6 GHz, niente Wi-Fi 7 (BE200 e BE201 vanno come schede Wi-Fi 6). Mai provato su una scheda vera: i test usano una scheda finta.
#![no_std]

pub mod card;
pub mod chip;
pub mod cmds;
pub mod fw;
pub mod regs;

use card::{Card, Pkt, DATA, MGMT, STORE, STORE_LEN};
use cmds::{id, Beacon, Channel, MAX_CHANNELS};
use haiku_nicdrv::cage::Cage;
use haiku_nicdrv::Hw;
use haiku_wifi::he;
use haiku_wifi::ht::{self, Ask, BlockAck, Caps, Held, Mode, Plan, Put, POOL};
use haiku_wifi::mac::{self, parse_bss_on, Bss, Fail, Link, Mac, Scan, Security, Step};
use haiku_wifi::wpa::Gtk;

pub use card::identify;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// La scheda non risponde.
    Silent,
    /// La tiene il firmware di gestione della macchina (Intel ME).
    Busy,
    Unsupported(chip::Unsupported),
    /// Zona DMA piccola o non allineata.
    Memory,
    /// File del firmware non valido.
    Firmware,
    Mac,
    /// Interruttore della radio spento.
    RadioOff,
    /// Il firmware non è partito.
    NoAlive,
    /// Il firmware è caduto o non risponde al comando.
    Dead,
    /// Comando rifiutato (numero).
    Refused(u8),
    /// Collegamento: rete non trovata nella scansione.
    NotFound,
    Join(Fail),
    /// L'AP non risponde.
    Timeout,
}

impl Error {
    pub fn text(self) -> &'static str {
        match self {
            Error::Silent => "la scheda non risponde",
            Error::Busy => "scheda occupata dal firmware della macchina",
            Error::Unsupported(chip::Unsupported::Radio(_)) => "radio non supportata",
            Error::Unsupported(chip::Unsupported::Mac(_)) => "modello non supportato",
            Error::Memory => "memoria DMA non adatta",
            Error::Firmware => "firmware non valido",
            Error::Mac => "MAC non valido",
            Error::RadioOff => "radio spenta dall'interruttore",
            Error::NoAlive => "il firmware non parte",
            Error::Dead => "il firmware non risponde",
            Error::Refused(_) => "comando rifiutato dal firmware",
            Error::NotFound => "rete non trovata",
            Error::Join(Fail::Password) => "password sbagliata",
            Error::Join(Fail::Refused(_)) => "rifiutato dall'AP",
            Error::Join(Fail::Unsupported) => "sicurezza non supportata",
            Error::Timeout => "nessuna risposta dall'AP",
        }
    }
}

/// Reti tenute dopo una scansione.
pub const NETS: usize = 32;

const TX_FIXED_RATE: u32 = 1;
const TX_CLEAR: u32 = 2;
const TX_URGENT: u32 = 4;
/// Tempo massimo di un collegamento.
const JOIN_US: u64 = 6_000_000;
/// Beacon persi di fila (dall'ultima trama ricevuta) oltre cui la rete è persa.
const LOST_BEACONS: u32 = 20;
/// Trame per noi arrivate mentre si aspettava la risposta a un comando.
const STASH: usize = STORE - POOL;

/// Contatori dei numeri di pacchetto: chiave di coppia per priorità (0-7), dati senza priorità,
/// gestione, poi le chiavi di gruppo.
const PN_PLAIN: u8 = 8;
const PN_MGMT: u8 = 9;
const PN_GROUP: u8 = 10;
const PNS: usize = 14;

/// Dati della trama appena letta, dal descrittore.
#[derive(Clone, Copy)]
struct Frame {
    len: usize,
    rssi: i8,
    channel: u8,
    local: u32,
    /// Era cifrata, e la scheda l'ha decifrata.
    secure: bool,
    /// Numero di pacchetto e contatore a cui appartiene.
    pn: u64,
    key: u8,
    /// Diretta a noi con una priorità: quale, numero di sequenza, e fin dove è arrivata la finestra.
    turn: Option<(u8, u16, Option<u16>)>,
}

/// Rete in uso.
struct Join {
    link: Link,
    bss: Bss,
    plan: Plan,
    /// La stazione conosce il numero dato dall'AP.
    numbered: bool,
    /// Il MAC è agganciato al beacon: collegamento attivo.
    synced: bool,
    tk: Option<[u8; 16]>,
    gtk: [Option<[u8; 16]>; 4],
    /// Posto della prossima chiave di gruppo (1 o 2).
    slot: u8,
    /// Ultimo numero di pacchetto accettato, per contatore.
    pn: [u64; PNS],
    /// Il collegamento può passare dati.
    up: bool,
}

pub struct Iwl<'f, H: Hw> {
    card: Card<'f, H>,
    channels: ([Channel; MAX_CHANNELS], usize),
    /// Antenne in uso (trasmissione, ricezione).
    ants: (u8, u8),
    beacon: Option<Beacon>,
    nets: Option<Scan<NETS>>,
    /// Reti dell'ultima scansione e quando è finita: chi si collega non la rifà.
    last: Option<(u64, Scan<NETS>)>,
    scan_done: Option<bool>,
    /// Radio riservata al collegamento in corso.
    session: bool,
    join: Option<Join>,
    /// Trama corrente ripulita (intestazione, corpo).
    frame: [u8; 4096],
    /// Finestre aperte dall'AP, e la priorità di quelle numerate dal firmware.
    ba: BlockAck,
    windows: [Option<u8>; 32],
    /// La scheda può usare 802.11ax qui.
    ax: bool,
    stashed: [Option<Frame>; STASH],
    stash_first: usize,
    out: [u8; 1024],
    seq: u16,
    /// Il firmware ha stato di un collegamento: per il prossimo si riparte da capo.
    used: bool,
}

const SNAP: [u8; 6] = [0xaa, 0xaa, 3, 0, 0, 0];
/// Come `SNAP`, per IPX e AppleTalk (802.1H).
const SNAP_BRIDGE: [u8; 6] = [0xaa, 0xaa, 3, 0, 0, 0xf8];
const EAPOL: [u8; 2] = [0x88, 0x8e];

impl<'f, H: Hw> Iwl<'f, H> {
    /// Carica `file` nella scheda e la porta pronta a cercare reti. `hw`: dentro la corazza.
    /// `pnvm`: contenuto del file `chip.pnvm`, vuoto se la scheda non lo vuole.
    pub fn start(hw: H, chip: chip::Chip, file: &'f [u8], pnvm: &'f [u8]) -> Result<Self, Error> {
        let image = fw::Image::parse(file).ok_or(Error::Firmware)?;
        let mut w = Iwl {
            card: Card::new(hw, chip, image, pnvm)?,
            channels: ([Channel::default(); MAX_CHANNELS], 0),
            ants: (1, 1),
            beacon: None,
            nets: None,
            last: None,
            scan_done: None,
            session: false,
            join: None,
            frame: [0; 4096],
            ba: BlockAck::default(),
            windows: [None; 32],
            ax: false,
            stashed: [None; STASH],
            stash_first: 0,
            out: [0; 1024],
            seq: 0,
            used: false,
        };
        let r = w.boot();
        if r.is_err() {
            w.card.stop();
        }
        r.map(|_| w)
    }

    pub fn chip(&self) -> chip::Chip {
        self.card.chip
    }
    pub fn mac(&self) -> Mac {
        self.card.mac
    }
    pub fn hw(&mut self) -> &mut H {
        &mut self.card.hw
    }
    /// Canali permessi alla scheda.
    pub fn channels(&self) -> &[Channel] {
        &self.channels.0[..self.channels.1]
    }
    /// Come si parla con l'AP della rete in uso.
    pub fn plan(&self) -> Option<&Plan> {
        self.join.as_ref().filter(|j| j.up).map(|j| &j.plan)
    }
    /// Cosa sanno fare insieme scheda e antenne.
    pub fn caps(&self, channel: u8) -> Caps {
        let two = self.ants.0.count_ones().min(self.ants.1.count_ones()) > 1;
        Caps { streams: 1 + two as u8, width: 80, vht: true, ldpc: true, stbc: true, he: self.ax.then(|| self.he(channel, two)) }
    }
    /// 802.11ax come lo dichiara Linux per queste schede, meno quello che qui non si fa: campo di
    /// controllo nelle trame, orari concordati, più priorità in un gruppo, 160 MHz.
    fn he(&self, channel: u8, two: bool) -> he::Base {
        let (high, gen3, gf) = (channel > 14, self.card.chip.gen3, self.card.chip.pnvm.is_some());
        let mut b = [0, 8, 0x20, 0x80 | if high { 1 } else { 3 } << 3, 0, 0, (high as u8) << 2, 0x33, 0x0a, 9, 0x1d, 0, 0x0c, 6 | 8, 0, 0xb0, 1];
        if two {
            b[8] |= 4;
            b[11] = 1;
            b[13] = 6 | 0x10;
        }
        b[8] |= (gen3 as u8) << 6;
        b[15] |= (gf as u8) * 0x0c;
        b
    }
    /// Rete in uso e pronta.
    pub fn joined(&self) -> Option<&Bss> {
        self.join.as_ref().filter(|j| j.up && !self.card.dead).map(|j| &j.bss)
    }
    /// Ferma la scheda (niente più DMA).
    pub fn stop(&mut self) {
        self.join = None;
        self.card.stop();
    }

    /// Un comando e la sua risposta (byte in `card.pkt`). Il resto che arriva intanto si smista.
    fn cmd(&mut self, c: (u8, u8), body: &[u8]) -> Result<usize, Error> {
        if self.card.dead {
            return Err(Error::Dead);
        }
        let seq = self.card.post(c, body);
        let end = self.card.hw.now_us() + 2_000_000;
        while !self.card.dead && self.card.hw.now_us() < end {
            let Some(p) = self.card.poll() else { continue };
            if p.seq == seq && (p.group, p.cmd) == c {
                return Ok(p.len);
            }
            if (p.group, p.cmd) == id::ERROR {
                self.card.dead = true;
                return Err(Error::Refused(c.1));
            }
            self.sort(p);
        }
        self.card.dead = true;
        Err(Error::Dead)
    }

    /// Comando la cui risposta è uno stato: `ok` nel byte basso.
    fn cmd_status(&mut self, c: (u8, u8), body: &[u8], ok: u8) -> Result<(), Error> {
        let n = self.cmd(c, body)?;
        (n >= 4 && self.card.pkt[0] == ok).then_some(()).ok_or(Error::Refused(c.1))
    }

    fn boot(&mut self) -> Result<(), Error> {
        (self.join, self.beacon, self.used) = (None, None, false);
        (self.stashed, self.stash_first) = ([None; STASH], 0);
        self.card.boot()?;
        self.cmd(id::INIT_CFG, &2u32.to_le_bytes())?;
        // L'avviso di fine può arrivare prima della risposta, che non dice altro: si aspetta quello.
        self.card.post(id::NVM_COMPLETE, &[0; 4]);
        self.card.wait_for(2_000_000, id::INIT_COMPLETE.1, id::INIT_COMPLETE.0).ok_or(Error::Dead)?;

        let n = self.cmd(id::NVM_INFO, &[0; 4])?;
        // generale 8, dotazione 4, antenne 8, regole: attive, quanti canali, tabella.
        let (tx, rx) = (self.card.u32(12) as u8, self.card.u32(16) as u8);
        let (fw_tx, fw_rx) = self.card.antennas();
        self.ants = (pick(tx, fw_tx), pick(rx, fw_rx));
        let (tx, rx) = self.ants;
        let count = (self.card.u32(24) as usize).min(110);
        // 802.11ax: nella dotazione della scheda, e permesso dalle regole del paese (sotto).
        self.ax = self.card.u32(8) & 1 << 4 != 0;
        self.channels = cmds::channels(self.card.pkt[..n].get(28..28 + 4 * count).unwrap_or(&[]));

        self.cmd(id::SF_CFG, &cmds::smart_fifo(false).0)?;
        self.cmd(id::TX_ANT, &(tx as u32).to_le_bytes())?;
        // Convivenza col Bluetooth: di rete, con la banda alta libera.
        self.cmd(id::BT_CONFIG, &[1, 0, 0, 0, 0x10, 0, 0, 0])?;
        let (c, bz) = (self.card.chip, self.card.chip.bz);
        let flags = !c.integrated as u32 | (c.low_latency as u32) << 1 | c.ltr << 2;
        self.cmd(id::SOC_CONFIG, &cmds::Buf::<8>::new().w32(0, flags).w32(4, c.xtal).0)?;
        self.cmd(id::TEMP_THS, &[0; 20])?;
        self.cmd(id::POWER, &[0; 4])?;
        // Regole del paese: se la scheda risponde coi canali, valgono quelli.
        let n = self.cmd(id::MCC_UPDATE, &cmds::mcc_update().0)?;
        if n >= 20 {
            // Il campo delle capacità si è allargato, e il resto è sceso di 4 byte.
            let (no_ax, at) = if bz { (self.card.u32(8) & 1 << 13, 24) } else { (self.card.u32(4) & 1 << 26, 20) };
            self.ax &= no_ax == 0;
            let count = (self.card.u32(at - 4) as usize).min(110);
            let t = cmds::channels(self.card.pkt[..n].get(at..at + 4 * count).unwrap_or(&[]));
            if t.1 > 0 {
                self.channels = t;
            }
        }
        self.cmd(id::SCAN_CFG, &cmds::Buf::<12>::new().w32(4, tx as u32).w32(8, rx as u32).0)?;
        let own = self.card.mac;
        if bz {
            self.cmd(id::MAC_CONFIG, &cmds::mac_config(cmds::ADD, own, false, None).0)?;
            self.cmd(id::LINK_CONFIG, &cmds::link_add(own).0)?;
        } else {
            self.cmd(id::MAC_CONTEXT, &cmds::mac_context(cmds::ADD, own, None, None).0)?;
        }
        Ok(())
    }

    /// Smista un pacchetto che non è una risposta attesa.
    fn sort(&mut self, p: Pkt) {
        match (p.group, p.cmd) {
            id::RX_MPDU => {
                if let Some(f) = self.mpdu(p.len) {
                    self.keep(f);
                }
            }
            _ => self.notice(p),
        }
    }

    fn notice(&mut self, p: Pkt) {
        match (p.group, p.cmd) {
            id::TX => {
                self.card.sent(p.len);
            }
            id::BA_NOTE => self.card.confirmed(p.len),
            id::RELEASE if p.len >= 4 => self.release(self.card.pkt[0], self.card.u16(2)),
            id::BAR_RELEASE if p.len >= 8 => self.release(self.card.pkt[7] & 0x3f, self.card.u16(4)),
            id::SCAN_DONE => self.scan_done = Some(p.len >= 8 && self.card.pkt[6] == 1),
            id::MISSED_BEACONS if p.len >= 20 && self.card.u32(4) >= LOST_BEACONS => {
                if let Some(j) = &mut self.join {
                    j.up = false;
                }
            }
            id::SESSION_NOTE if p.len >= 12 && self.card.u32(8) == 0 => self.session = false,
            id::ERROR => self.card.dead = true,
            _ => {}
        }
    }

    /// La finestra `n` del firmware è arrivata a `to`: le trame prima non verranno più.
    fn release(&mut self, n: u8, to: u16) {
        if let Some(tid) = self.windows.get(n as usize).copied().flatten() {
            self.ba.release(tid, to & 0xfff);
        }
    }

    /// Mette da parte una trama per noi (in `frame`); a posti finiti si perdono le nuove.
    fn keep(&mut self, f: Frame) {
        let used = self.stashed.iter().flatten().count();
        if self.join.is_none() || used == STASH || f.len > STORE_LEN || self.frame[4..10] != self.card.mac {
            return;
        }
        let i = (self.stash_first + used) % STASH;
        self.card.save(POOL + i, &self.frame[..f.len]);
        self.stashed[i] = Some(f);
    }

    /// Prossima trama buona in `frame`, nell'ordine in cui l'AP le ha numerate. `None`: niente in arrivo.
    fn next_frame(&mut self) -> Option<Frame> {
        let mut empty = false;
        loop {
            let now = self.card.hw.now_us() / 1000;
            if let Some(h) = self.ba.pop(now) {
                let len = h.len as usize;
                self.card.load(h.store as usize, &mut self.frame[..len]);
                let f = Frame { len, rssi: 0, channel: 0, local: 0, secure: h.pn > 0, pn: h.pn, key: h.tid, turn: None };
                if self.fresh_number(f) {
                    return Some(f);
                }
                continue;
            }
            let Some(f) = self.arrival() else {
                // Un avviso può aver liberato trame in attesa: un ultimo giro.
                if empty {
                    return None;
                }
                empty = true;
                continue;
            };
            let Some((tid, sn, to)) = f.turn else {
                if self.fresh_number(f) {
                    return Some(f);
                }
                continue;
            };
            let put = if f.len > STORE_LEN { Put::Drop } else { self.ba.put(Held { tid, sn, store: 0, len: f.len as u16, pn: f.pn }, now) };
            if let Put::Store(i) = put {
                self.card.save(i as usize, &self.frame[..f.len]);
            }
            if let Some(to) = to {
                self.ba.release(tid, to);
            }
            if put == Put::Pass && self.fresh_number(f) {
                return Some(f);
            }
        }
    }

    /// Le trame ripetute si riconoscono dal numero di pacchetto, che va controllato nell'ordine giusto.
    fn fresh_number(&mut self, f: Frame) -> bool {
        if !f.secure {
            return true;
        }
        let Some(last) = self.join.as_mut().and_then(|j| j.pn.get_mut(f.key as usize)) else { return false };
        let ok = f.pn > *last;
        *last = f.pn.max(*last);
        ok
    }

    /// Prossima trama come arriva dalla scheda, prima quelle messe da parte.
    fn arrival(&mut self) -> Option<Frame> {
        if let Some(f) = self.stashed[self.stash_first].take() {
            self.card.load(POOL + self.stash_first, &mut self.frame[..f.len]);
            self.stash_first = (self.stash_first + 1) % STASH;
            return Some(f);
        }
        loop {
            let p = self.card.poll()?;
            if (p.group, p.cmd) != id::RX_MPDU {
                self.notice(p);
            } else if let Some(f) = self.mpdu(p.len) {
                return Some(f);
            }
        }
    }

    /// Controlla la trama 802.11 in `card.pkt` e la copia ripulita in `frame`: senza riempimento,
    /// vettore di cifratura, codici di controllo e campo QoS. Beacon e reti si annotano qui.
    fn mpdu(&mut self, plen: usize) -> Option<Frame> {
        // Lunghezza del descrittore e inizio di livelli, canale e orologio.
        let (desc, air) = if self.card.chip.gen3 { (64, 40) } else { (48, 32) };
        let d = self.card.pkt.get(..desc).filter(|_| plen >= desc)?;
        let mut len = u16::from_le_bytes([d[0], d[1]]) as usize;
        let status = u32::from_le_bytes(d[12..16].try_into().ok()?);
        let (pad, tail) = (if d[3] & 0x20 != 0 { 2 } else { 0 }, (d[2] as usize >> 4) * 2);
        let level = |e: u8| if e == 0 { i8::MIN } else { -(e.min(127) as i8) };
        let (rssi, channel) = (level(d[air]).max(level(d[air + 1])), d[air + 2]);
        let local = u32::from_le_bytes(d[air + 4..air + 8].try_into().ok()?);
        if status & 3 != 3 || desc + len > plen || len < 24 + pad + tail {
            return None;
        }
        len -= pad + tail;
        let p = &self.card.pkt[desc..plen];
        let (fc0, fc1) = (p[0], p[1]);
        let data = fc0 & 0x0c == 0x08;
        let qos = data && fc0 & 0x80 != 0;
        let mut head = 24 + if qos { 2 } else { 0 };
        // Frammenti, quattro indirizzi e trame di controllo: non servono e non si accettano.
        if fc0 & 3 != 0 || fc0 & 0x0c > 0x08 || fc0 & 0x0c == 0x04 || fc1 & 4 != 0 || p[22] & 0xf != 0 || fc1 & 3 == 3 {
            return None;
        }
        // Più pacchetti in una trama: mai negoziati.
        if len < head || qos && p[24] & 0x80 != 0 {
            return None;
        }
        self.frame[..24].copy_from_slice(&p[..24]);
        let secure = fc1 & 0x40 != 0;
        let ours = p[4] & 1 == 0;
        let tid = if qos { p[24] & 7 } else { 0 };
        // Con le chiavi una trama in chiaro è falsa, o un messaggio 3 ripetuto: non sposta la finestra.
        let fair = secure || self.join.as_ref().is_none_or(|j| j.tk.is_none());
        // Le trame vuote (bit 0x40) hanno una numerazione loro.
        let turn = (qos && ours && fair && fc0 & 0x40 == 0).then(|| {
            let r = u32::from_le_bytes([d[16], d[17], d[18], d[19]]);
            let known = self.windows.get((r >> 24 & 0x7f) as usize).is_some_and(|w| *w == Some(tid));
            (tid, u16::from_le_bytes([p[22], p[23]]) >> 4, known.then_some(r as u16 & 0xfff))
        });
        let (mut pn, mut key) = (0, 0);
        if secure {
            // Solo CCMP, decifrata, con MIC buono e numero mai visto.
            if status >> 8 & 7 != 2 || status & 1 << 6 == 0 || len < head + 8 {
                return None;
            }
            let v = &p[head..head + 8];
            pn = u64::from_le_bytes([v[0], v[1], v[4], v[5], v[6], v[7], 0, 0]);
            key = match (ours, data, qos) {
                (false, ..) => PN_GROUP + (v[3] >> 6),
                (_, false, _) => PN_MGMT,
                (_, _, false) => PN_PLAIN,
                _ => tid,
            };
            if pn == 0 || p[10..16] != self.join.as_ref()?.bss.bssid {
                return None;
            }
            head += 8;
            self.frame[1] &= !0x40;
        }
        let body = &p[head + pad..len + pad];
        self.frame[24..24 + body.len()].copy_from_slice(body);
        self.frame[0] &= if data { !0x80 } else { 0xff };
        let f = Frame { len: 24 + body.len(), rssi, channel, local, secure, pn, key, turn };
        self.note(f);
        Some(f)
    }

    /// Annota reti (durante la scansione) e beacon della rete in uso.
    fn note(&mut self, f: Frame) {
        let b = &self.frame[..f.len];
        if b[0] & 0x0c != 0 {
            return;
        }
        if let Some(n) = &mut self.nets {
            if let Some(x) = parse_bss_on(b, f.rssi, f.channel) {
                n.add(x);
            }
        }
        if self.join.as_ref().is_some_and(|j| b[16..22] == j.bss.bssid) {
            if let Some(k) = Beacon::parse(b, f.local) {
                self.beacon = Some(k);
            }
        }
    }

    /// Rimette in piedi il firmware se è caduto o porta i resti di un collegamento.
    fn fresh(&mut self) -> Result<(), Error> {
        if self.card.dead || self.used {
            if let Err(e) = self.boot() {
                self.card.stop();
                return Err(e);
            }
        }
        Ok(())
    }

    /// Reti intorno, la più forte prima (alcuni secondi). Non scioglie il collegamento in corso.
    pub fn scan(&mut self) -> Result<Scan<NETS>, Error> {
        if self.card.dead {
            self.fresh()?;
        }
        let (chans, n) = self.channels;
        (self.nets, self.scan_done) = (Some(Scan::default()), None);
        let r = self.cmd(id::SCAN_REQ, &cmds::scan(self.card.mac, &chans[..n], self.join.is_some(), self.card.chip.bz).0);
        let end = self.card.hw.now_us() + 15_000_000;
        while r.is_ok() && self.scan_done.is_none() && !self.card.dead && self.card.hw.now_us() < end {
            if let Some(p) = self.card.poll() {
                self.sort(p);
            }
        }
        let nets = self.nets.take().unwrap_or_default();
        r?;
        if self.card.dead {
            return Err(Error::Dead);
        }
        if self.scan_done.is_none() {
            let _ = self.cmd(id::SCAN_ABORT, &cmds::scan_abort().0);
            return Err(Error::Timeout);
        }
        self.last = Some((self.card.hw.now_us(), nets));
        Ok(self.last.as_ref().map(|l| l.1.clone()).unwrap_or_default())
    }

    /// Si collega a `ssid` (`password` vuota se aperta). `rnd`: byte casuali per le chiavi.
    /// Alla fine la rete è pronta per i dati, o la scheda è libera per un altro tentativo.
    pub fn connect(&mut self, ssid: &[u8], password: &[u8], rnd: [u8; 96]) -> Result<Bss, Error> {
        self.leave();
        self.fresh()?;
        let now = self.card.hw.now_us();
        // Con una password non si entra in una rete aperta con lo stesso nome: può averla messa chiunque.
        let fits = |b: &&Bss| b.security != Security::Other && password.is_empty() == (b.security == Security::Open);
        let find = |n: &Scan<NETS>| n.iter().find(|b| b.ssid() == ssid && fits(b)).copied();
        let recent = self.last.as_ref().filter(|l| now - l.0 < 60_000_000).and_then(|l| find(&l.1));
        let bss = match recent {
            Some(b) => b,
            None => find(&self.scan()?).ok_or(Error::NotFound)?,
        };
        self.used = true;
        let r = self.join(bss, password, rnd);
        if r.is_err() {
            self.leave();
        }
        r.map(|_| bss)
    }

    /// Lascia la rete avvisando l'AP.
    pub fn leave(&mut self) {
        let Some(j) = self.join.take() else { return };
        if !self.card.dead && j.numbered {
            let mut f = [0u8; 26];
            let n = mac::deauth(&mut f, self.card.mac, j.bss.bssid, 0);
            // Con le trame di gestione protette l'AP ignora un addio in chiaro.
            let protect = j.tk.is_some() && j.bss.security == Security::Wpa3;
            self.manage(&f[..n], j.bss.channel, protect);
            let end = self.card.hw.now_us() + 100_000;
            while self.card.pending(MGMT) > 0 && !self.card.dead && self.card.hw.now_us() < end {
                if let Some(p) = self.card.poll() {
                    self.notice(p);
                }
            }
        }
        self.stashed = [None; STASH];
        (self.ba, self.windows) = (BlockAck::default(), [None; 32]);
    }

    fn join(&mut self, bss: Bss, password: &[u8], rnd: [u8; 96]) -> Result<(), Error> {
        let own = self.card.mac;
        let (mut link, first) = Link::start(bss, own, password, rnd, &mut self.out).map_err(Error::Join)?;
        let caps = self.caps(bss.channel);
        let width = self.channels().iter().find(|c| c.number == bss.channel).map_or(20, |c| c.width);
        let plan = bss.air.plan(&caps, bss.channel, width);
        link.fast(plan, caps);
        let (_, rx) = self.ants;
        self.beacon = None;
        self.join = Some(Join { link, bss, plan, numbered: false, synced: false, tk: None, gtk: [None; 4], slot: 1, pn: [0; PNS], up: false });
        // Radio sul canale, poi MAC, AP come stazione e code.
        self.cmd(id::PHY_CONTEXT, &cmds::phy_context(cmds::ADD, bss.channel, &plan).0)?;
        self.cmd(id::RLC_CONFIG, &cmds::rlc(rx).0)?;
        if self.card.chip.bz {
            // Prima la radio, che a legame acceso non si cambia più.
            self.link(0, false, None)?;
            self.link(cmds::LINK_ACTIVE | cmds::LINK_RATES, true, None)?;
            self.cmd(id::STA_CONFIG, &cmds::sta_config(bss.bssid, None, true).0)?;
        } else {
            self.cmd_status(id::BINDING, &cmds::binding().0, 0)?;
            self.cmd(id::MAC_CONTEXT, &cmds::mac_context(cmds::MODIFY, own, Some((bss.bssid, bss.channel, plan)), None).0)?;
            self.cmd_status(id::ADD_STA, &cmds::station(bss.bssid, None).0, 1)?;
        }
        for q in [MGMT, DATA] {
            let n = if self.card.version(id::QUEUE_CONFIG).is_some() {
                self.cmd(id::QUEUE_CONFIG, &self.card.queue_request(q))?
            } else {
                self.cmd(id::QUEUE_OLD, &self.card.queue_request_old(q))?
            };
            self.card.queue_ready(q, n)?;
        }
        if self.card.chip.bz {
            // Qui la velocità la sceglie il firmware anche per la gestione: intanto le più vecchie.
            self.cmd(id::TLC_CONFIG, &cmds::rates(bss.channel, self.ants.0, &Plan::default()).0)?;
        }
        self.session = false;

        let Step::Send(n) = first else { return Err(Error::Join(Fail::Unsupported)) };
        let mut last = n;
        self.reserve()?;
        self.answer(n, true);
        let start = self.card.hw.now_us();
        let mut again = start + 500_000;
        loop {
            let now = self.card.hw.now_us();
            if self.card.dead {
                return Err(Error::Dead);
            }
            if now > start + JOIN_US {
                return Err(Error::Timeout);
            }
            self.reserve()?;
            // Prima dell'associazione la risposta persa si richiede.
            if now > again && last > 0 {
                self.answer(last, true);
                again = now + 500_000;
            }
            if let Some(f) = self.next_frame() {
                if let Some(n) = self.step(f)? {
                    last = n;
                    again = now + 500_000;
                }
            }
            self.associate()?;
            let Some(j) = &mut self.join else { return Err(Error::Timeout) };
            if j.numbered {
                last = 0;
            }
            if j.synced && j.link.up() && (j.bss.security == Security::Open || j.tk.is_some()) {
                j.up = true;
                let (bss, plan, aid) = (j.bss, j.plan, j.link.bss().1);
                if self.card.chip.bz && bss.security != Security::Wpa3 {
                    // Ora si sa che l'AP non protegge la gestione.
                    self.cmd(id::STA_CONFIG, &cmds::sta_config(bss.bssid, Some((aid, plan)), false).0)?;
                }
                return Ok(());
            }
        }
    }

    /// BE200 e BE201: aggiorna `change` del legame con la radio.
    fn link(&mut self, change: u32, active: bool, beacon: Option<Beacon>) -> Result<(), Error> {
        let Some((channel, plan)) = self.join.as_ref().map(|j| (j.bss.channel, j.plan)) else { return Ok(()) };
        self.cmd(id::LINK_CONFIG, &cmds::link(self.card.mac, channel, &plan, change, active, beacon).0).map(|_| ())
    }

    /// Tiene la radio sul canale finché il MAC non è agganciato ai beacon.
    fn reserve(&mut self) -> Result<(), Error> {
        if !self.session && self.join.as_ref().is_some_and(|j| !j.synced) {
            self.session = true;
            self.cmd(id::SESSION, &cmds::session(900).0)?;
        }
        Ok(())
    }

    /// Dopo la risposta di associazione: numero dell'AP, velocità, aggancio al beacon.
    fn associate(&mut self) -> Result<(), Error> {
        let Some(j) = &self.join else { return Ok(()) };
        let (bss, plan, aid, bz) = (j.bss, j.plan, j.link.bss().1, self.card.chip.bz);
        if aid == 0 || j.synced {
            return Ok(());
        }
        if !j.numbered {
            let (tx, _) = self.ants;
            if bz {
                self.link(cmds::LINK_RATES | cmds::LINK_SET, true, None)?;
                self.cmd(id::STA_CONFIG, &cmds::sta_config(bss.bssid, Some((aid, plan)), true).0)?;
            } else {
                self.cmd_status(id::ADD_STA, &cmds::station(bss.bssid, Some((aid, plan))).0, 1)?;
                if let Some(h) = &plan.he {
                    self.cmd(id::HE_STATION, &cmds::he_station(h, cmds::radar(bss.channel)).0)?;
                }
            }
            self.cmd(id::TLC_CONFIG, &cmds::rates(bss.channel, tx, &plan).0)?;
            if let Some(j) = &mut self.join {
                j.numbered = true;
            }
        }
        if let Some(b) = self.beacon {
            let own = self.card.mac;
            if bz {
                self.cmd(id::MAC_CONFIG, &cmds::mac_config(cmds::MODIFY, own, plan.he.is_some(), Some(aid)).0)?;
                self.link(cmds::LINK_RATES | cmds::LINK_SET | cmds::LINK_BEACON, true, Some(b))?;
            } else {
                self.cmd(id::MAC_CONTEXT, &cmds::mac_context(cmds::MODIFY, own, Some((bss.bssid, bss.channel, plan)), Some((b, aid))).0)?;
            }
            self.cmd(id::SF_CFG, &cmds::smart_fifo(true).0)?;
            self.cmd(id::MAC_POWER, &cmds::mac_power().0)?;
            if let Some(j) = &mut self.join {
                j.synced = true;
            }
        }
        Ok(())
    }

    /// Passa la trama in `frame` al collegamento e fa quello che chiede. Ritorna i byte della
    /// risposta mandata, se è una trama di gestione.
    fn step(&mut self, f: Frame) -> Result<Option<usize>, Error> {
        let Some(j) = &mut self.join else { return Ok(None) };
        let b = &self.frame[..f.len];
        let mgmt = b[0] & 0x0c == 0;
        // WPA3 protegge le trame di gestione: dopo le chiavi un addio in chiaro è un falso.
        if mgmt && j.tk.is_some() && j.bss.security == Security::Wpa3 && !f.secure {
            return Ok(None);
        }
        if b[0] == 0xd0 && j.plan.mode != Mode::Legacy && b[4..10] == self.card.mac && b[10..16] == j.bss.bssid {
            if let Some(a) = ht::ask(&b[24..]) {
                self.groups(a, f.secure)?;
            }
            return Ok(None);
        }
        // Con le chiavi, in chiaro vale solo il messaggio 3 ripetuto, che non porta novità.
        match j.link.receive(b, &mut self.out) {
            Step::Nothing => Ok(None),
            Step::Send(n) => {
                self.answer(n, !f.secure);
                Ok((self.out[0] & 0x0c == 0).then_some(n))
            }
            Step::Up { send, tk, gtk } => {
                if send > 0 {
                    self.answer(send, !f.secure);
                }
                // Una chiave già installata non si rimette: azzererebbe i contatori (KRACK).
                if let Some(k) = tk.filter(|k| j_tk(&self.join) != Some(*k)) {
                    self.install(0, 0, false, &k)?;
                    if let Some(j) = &mut self.join {
                        j.tk = Some(k);
                        j.pn[..PN_GROUP as usize].fill(0);
                    }
                    // Quello che è arrivato con la chiave di prima porta numeri che non valgono più.
                    self.ba.drop_held();
                    for f in self.stashed.iter_mut().flatten().filter(|f| f.secure && f.key < PN_GROUP) {
                        (f.turn, f.pn) = (None, 0);
                    }
                }
                gtk.map_or(Ok(()), |g| self.group(g))?;
                Ok(None)
            }
            Step::Group { send, gtk } => {
                self.answer(send, !f.secure);
                self.group(gtk)?;
                Ok(None)
            }
            Step::Down(e) => Err(Error::Join(e)),
        }
    }

    /// L'AP vuole mandare trame a gruppi, o smette.
    fn groups(&mut self, a: Ask, secure: bool) -> Result<(), Error> {
        let old = |w: &Option<u8>, tid| *w == Some(tid);
        // I gruppi verso l'AP li contratta il firmware.
        let (Ask::Open { tid, .. } | Ask::Close { tid }) = a else { return Ok(()) };
        if let Some(i) = self.windows.iter().position(|w| old(w, tid)) {
            self.windows[i] = None;
            self.ba.close(tid);
            let old = self.card.version(id::RX_GROUPS) == Some(1);
            self.cmd(id::RX_GROUPS, &if old { cmds::rx_groups_end(i as u8) } else { cmds::rx_groups(tid, None) }.0)?;
        }
        let Ask::Open { first, token, params, .. } = a else { return Ok(()) };
        let mut granted = self.ba.grant(tid, params);
        if let Some(w) = granted {
            let n = self.cmd(id::RX_GROUPS, &cmds::rx_groups(tid, Some((first, w))).0)?;
            // Il firmware risponde col numero della finestra, o rifiuta.
            match self.windows.get_mut(self.card.u32(0) as usize).filter(|_| n >= 4) {
                Some(x) => {
                    *x = Some(tid);
                    self.ba.open(tid, first);
                }
                None => granted = None,
            }
        }
        let Some(j) = &self.join else { return Ok(()) };
        let (mut f, channel) = ([0u8; 33], j.bss.channel);
        f[0] = 0xd0;
        f[4..10].copy_from_slice(&j.bss.bssid);
        f[10..16].copy_from_slice(&self.card.mac);
        f[16..22].copy_from_slice(&j.bss.bssid);
        f[24..].copy_from_slice(&BlockAck::answer(token, params, granted));
        self.manage(&f, channel, secure);
        Ok(())
    }

    fn install(&mut self, slot: u8, keyid: u8, group: bool, k: &[u8; 16]) -> Result<(), Error> {
        let mfp = self.join.as_ref().is_some_and(|j| j.bss.security == Security::Wpa3) && !group;
        if self.card.chip.bz {
            return self.cmd(id::SEC_KEY, &cmds::sec_key(keyid, group, mfp, k).0).map(|_| ());
        }
        self.cmd_status(id::ADD_STA_KEY, &cmds::key(slot, keyid, group, mfp, k).0, 1)
    }

    fn group(&mut self, g: Gtk) -> Result<(), Error> {
        let i = g.id as usize & 3;
        let Some(j) = &mut self.join else { return Ok(()) };
        if j.gtk[i] == Some(g.key) {
            return Ok(());
        }
        let slot = j.slot;
        j.slot = 3 - slot;
        self.install(slot, g.id, true, &g.key)?;
        if let Some(j) = &mut self.join {
            (j.gtk[i], j.pn[PN_GROUP as usize + i]) = (Some(g.key), g.rsc);
        }
        Ok(())
    }

    /// Manda i primi `n` byte di `out`: gestione, o un EAPOL sulla coda dati.
    fn answer(&mut self, n: usize, clear: bool) {
        let Some(channel) = self.join.as_ref().map(|j| j.bss.channel) else { return };
        let out = self.out;
        if out[0] & 0x0c == 0 {
            self.manage(&out[..n], channel, false);
        } else {
            self.transmit(DATA, &out[..n], &[], TX_URGENT | if clear { TX_CLEAR } else { 0 }, 0);
        }
    }

    /// Trama di gestione alla velocità più bassa della banda (BE200 e BE201: la sceglie il firmware).
    fn manage(&mut self, f: &[u8], channel: u8, protect: bool) {
        let ant = 1u32 << (14 + self.ants.0.trailing_zeros().min(1));
        let rate = ant | if channel <= 14 { 0 } else { 1 << 8 };
        let (fixed, rate) = if self.card.chip.bz { (0, 0) } else { (TX_FIXED_RATE, rate) };
        self.transmit(MGMT, f, &[], TX_URGENT | fixed | if protect { 0 } else { TX_CLEAR }, rate);
    }

    /// Trama con i 24 byte d'intestazione in testa a `f`, poi `more`. Falso: coda piena.
    fn transmit(&mut self, q: usize, f: &[u8], more: &[u8], flags: u32, rate: u32) -> bool {
        let mut h = [0u8; 26];
        h[..24].copy_from_slice(&f[..24]);
        // Con 802.11n i dati portano la priorità (0): senza, niente gruppi.
        let qos = q == DATA && self.join.as_ref().is_some_and(|j| j.plan.mode != Mode::Legacy);
        h[0] |= (qos as u8) << 7;
        h[22..24].copy_from_slice(&(self.seq << 4).to_le_bytes());
        if flags & TX_CLEAR == 0 {
            h[1] |= 0x40;
        }
        let ok = self.card.send(q, &h[..24 + 2 * qos as usize], [&f[24..], more], flags, rate);
        if ok {
            self.seq = (self.seq + 1) & 0xfff;
        }
        ok
    }
}

fn j_tk(j: &Option<Join>) -> Option<[u8; 16]> {
    j.as_ref().and_then(|j| j.tk)
}

/// Antenne della scheda, limitate a quelle del firmware; se una delle due non dice niente, l'altra.
fn pick(card: u8, fw: u8) -> u8 {
    match (card & 3, fw & 3) {
        (0, 0) => 1,
        (0, f) => f,
        (c, 0) => c,
        (c, f) => if c & f != 0 { c & f } else { c },
    }
}

impl<H: Hw> haiku_nicdrv::Nic for Iwl<'_, H> {
    fn name(&self) -> &'static str {
        "wifi"
    }
    fn mac(&self) -> Mac {
        self.card.mac
    }
    /// Frame Ethernet verso l'AP, cifrato dalla scheda.
    fn send(&mut self, e: &[u8]) -> bool {
        let Some(j) = self.join.as_ref().filter(|j| j.up) else { return false };
        if !(14..=haiku_nicdrv::FRAME_MAX).contains(&e.len()) {
            return false;
        }
        let clear = j.tk.is_none();
        let mut h = [0u8; 32];
        h[0] = 0x08;
        h[1] = 0x01;
        h[4..10].copy_from_slice(&j.bss.bssid);
        h[10..16].copy_from_slice(&self.card.mac);
        h[16..22].copy_from_slice(&e[..6]);
        h[24..30].copy_from_slice(&SNAP);
        h[30..32].copy_from_slice(&e[12..14]);
        self.transmit(DATA, &h, &e[14..], if clear { TX_CLEAR } else { 0 }, 0)
    }
    fn recv(&mut self, out: &mut [u8]) -> Option<usize> {
        loop {
            if self.join.is_none() {
                return None;
            }
            let f = self.next_frame()?;
            let b = &self.frame[..f.len];
            let j = self.join.as_ref()?;
            if b[0] & 0x0c == 0 || b[24..].starts_with(&SNAP) && b.get(30..32) == Some(&EAPOL) {
                // Rinnovo delle chiavi, addio dell'AP.
                if self.step(f).is_err() {
                    self.join = None;
                    return None;
                }
                continue;
            }
            // Dati dall'AP, cifrati se la rete lo è; niente trame vuote né le nostre di ritorno.
            let mine = b[4..10] == self.card.mac || b[4] & 1 != 0;
            if !j.up || b[0] != 0x08 || b[1] & 3 != 2 || b[10..16] != j.bss.bssid || !mine || b[16..22] == self.card.mac || f.secure != j.tk.is_some() {
                continue;
            }
            let body = &b[24..];
            let ether = body.starts_with(&SNAP) || body.starts_with(&SNAP_BRIDGE);
            if !ether || body.len() < 8 || 12 + body.len() - 6 > out.len() {
                continue;
            }
            let n = 12 + body.len() - 6;
            out[..6].copy_from_slice(&b[4..10]);
            out[6..12].copy_from_slice(&b[16..22]);
            out[12..n].copy_from_slice(&body[6..]);
            return Some(n);
        }
    }
    fn link(&mut self) -> bool {
        self.joined().is_some()
    }
}

impl<H: Hw> Iwl<'_, Cage<H>> {
    /// La corazza della scheda, per il supervisore.
    pub fn cage(&mut self) -> &mut Cage<H> {
        &mut self.card.hw
    }
}
