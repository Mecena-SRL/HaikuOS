//! Wi-Fi MediaTek MT7921, MT7922 (anche come RZ608 e RZ616 di AMD), MT7920, MT7902 e MT7925 (anche come
//! RZ717), sans-io. Il driver accende la scheda, le dà il firmware chiuso di MediaTek (non modificato) e gli parla a
//! comandi: scansione, collegamento a reti aperte, WPA2 e WPA3 (`haiku_wifi::mac::Link`), dati
//! Ethernet. Cifra la scheda, con le chiavi date dal driver; lei mette e toglie anche le
//! intestazioni 802.11, riunisce i pacchetti e li raggruppa.
//!
//! Registri, formati e sequenze vengono dal driver mt76 di Linux, preso con la sua licenza
//! BSD-3-Clause-Clear (`LICENSE-BSD`), riscritto e confrontato comando per comando con l'originale su
//! una scheda finta. Velocità 802.11a/b/g/n/ac/ax con due flussi e canali fino a 80 MHz.
//! L'MT7925 è della generazione dopo: ha comandi, trame e registri suoi (`new`, `cmds3`).
//! Limiti voluti: niente 802.11be, niente 6 GHz, niente 160 MHz, niente risparmio energetico. Mai provato su una
//! scheda vera.
#![no_std]

pub mod card;
pub mod cmds;
pub mod cmds3;
pub mod fw;
mod new;
pub mod regs;

use card::{Card, Kind, Pkt, Way, STORE, STORE_LEN};
use cmds::{id, Cmd, Net, PEER, POWERS};
use fw::Image;
use haiku_nicdrv::cage::Cage;
use haiku_nicdrv::Hw;
use haiku_wifi::ht::{self, Ask, BlockAck, Caps, Held, Mode, Plan, Put, POOL};
use haiku_wifi::mac::{self as wlan, parse_bss_on, Bss, Fail, Link, Mac, Scan, Security, Step};
use haiku_wifi::wpa::Gtk;

pub use card::DMA_LEN;

/// Quale firmware vuole la scheda.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    Mt7921,
    Mt7922,
    Mt7920,
    Mt7902,
    Mt7925,
}

/// Le schede che questo driver riconosce.
pub fn known(vendor: u16, device: u16) -> Option<Model> {
    match (vendor, device) {
        (0x14c3, 0x7961 | 0x0608) => Some(Model::Mt7921),
        (0x14c3, 0x7922 | 0x0616) | (0x0b48, 0x7922) => Some(Model::Mt7922),
        (0x14c3, 0x7920) => Some(Model::Mt7920),
        (0x14c3, 0x7902) => Some(Model::Mt7902),
        (0x14c3, 0x7925 | 0x0717) => Some(Model::Mt7925),
        _ => None,
    }
}

impl Model {
    pub fn name(self) -> &'static str {
        match self {
            Model::Mt7921 => "MT7921",
            Model::Mt7922 => "MT7922",
            Model::Mt7920 => "MT7920",
            Model::Mt7902 => "MT7902",
            Model::Mt7925 => "MT7925",
        }
    }
    /// Correzione e programma, nella cartella `mediatek/` di linux-firmware.
    pub fn files(self) -> [&'static str; 2] {
        match self {
            Model::Mt7921 => ["WIFI_MT7961_patch_mcu_1_2_hdr.bin", "WIFI_RAM_CODE_MT7961_1.bin"],
            Model::Mt7922 => ["WIFI_MT7922_patch_mcu_1_1_hdr.bin", "WIFI_RAM_CODE_MT7922_1.bin"],
            Model::Mt7920 => ["WIFI_MT7961_patch_mcu_1a_2_hdr.bin", "WIFI_RAM_CODE_MT7961_1a.bin"],
            Model::Mt7902 => ["WIFI_MT7902_patch_mcu_1_1_hdr.bin", "WIFI_RAM_CODE_MT7902_1.bin"],
            Model::Mt7925 => ["WIFI_MT7925_PATCH_MCU_1_1_hdr.bin", "WIFI_RAM_CODE_MT7925_1_1.bin"],
        }
    }
    fn chip(self) -> u32 {
        match self {
            // L'MT7920 dice di essere un MT7921.
            Model::Mt7921 | Model::Mt7920 => 0x7961,
            Model::Mt7922 => 0x7922,
            Model::Mt7902 => 0x7902,
            Model::Mt7925 => 0x7925,
        }
    }
    /// Registri che servono, e quali: per chi prepara la scheda.
    pub fn registers(self) -> (u32, haiku_nicdrv::cage::Policy) {
        match self {
            Model::Mt7925 => (regs::BAR_LEN_7925, regs::POLICY_7925),
            _ => (regs::BAR_LEN, regs::POLICY),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Zona DMA piccola o non allineata.
    Memory,
    /// Un passo dell'accensione non finisce (registro).
    Step(u32),
    /// Un chip diverso da quello che il numero PCI promette.
    Unsupported(u32),
    /// File del firmware non valido.
    Firmware,
    /// Il firmware non parte.
    NoAlive,
    /// Il firmware è caduto o non risponde.
    Dead,
    /// Il firmware rifiuta un comando.
    Refused(u8),
    NotFound,
    Join(Fail),
    /// L'AP non risponde.
    Timeout,
}

impl Error {
    pub fn text(self) -> &'static str {
        match self {
            Error::Memory => "memoria DMA non adatta",
            Error::Step(_) => "la scheda non risponde",
            Error::Unsupported(_) => "versione della scheda non supportata",
            Error::Firmware => "firmware non valido",
            Error::NoAlive => "il firmware non parte",
            Error::Dead => "il firmware non risponde",
            Error::Refused(_) => "il firmware rifiuta un comando",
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
/// Tempo massimo di un collegamento.
const JOIN_US: u64 = 6_000_000;
/// Per quanto si chiede la radio sul canale, e quando si richiede.
const RESERVE_MS: u32 = 1000;
const RENEW_US: u64 = 900_000;
/// Trame per noi arrivate mentre si aspettava la risposta a un comando.
const STASH: usize = STORE - POOL;
/// Avvisi del firmware: rete persa, ricerca finita, caduta; radio riservata (formato unificato).
const LOST: u8 = 0x13;
const SCAN_DONE: u8 = 0x0d;
const CRASH: u8 = 0xf0;
const RESERVED: u8 = 0x27;
/// Gli stessi nell'MT7925.
const LOST_NEW: u8 = 0x0c;
const SCAN_DONE_NEW: u8 = 0x0e;
const CRASH_NEW: u8 = 0x0a;
/// Cifrario AES-CCMP nei descrittori delle trame ricevute.
const CCMP: u32 = 4;
/// Quante volte si chiede all'AP di ricevere gruppi, quanto si aspetta la risposta, quante trame per
/// gruppo (802.11n e ac, 802.11ax).
const ASKS: u8 = 3;
const ASK_US: u64 = 1_000_000;
const GROUP: u16 = 64;
const GROUP_HE: u16 = 256;

const SNAP: [u8; 6] = [0xaa, 0xaa, 3, 0, 0, 0];
const SNAP_BRIDGE: [u8; 6] = [0xaa, 0xaa, 3, 0, 0, 0xf8];
const EAPOL: [u8; 2] = [0x88, 0x8e];

/// Contatori dei numeri di pacchetto: chiave di coppia per priorità (0-7), dati senza priorità,
/// gestione, poi le chiavi di gruppo.
const PN_PLAIN: u8 = 8;
const PN_MGMT: u8 = 9;
const PN_GROUP: u8 = 10;
const PNS: usize = 14;

/// Dati della trama corrente.
#[derive(Clone, Copy)]
struct Frame {
    len: usize,
    rssi: i8,
    channel: u8,
    /// Era cifrata, e la scheda l'ha decifrata.
    secure: bool,
    /// Numero di pacchetto e contatore a cui appartiene. `rest`: non è il primo pacchetto della sua
    /// trama, e ha lo stesso numero di quello prima.
    pn: u64,
    key: u8,
    rest: bool,
    /// Diretta a noi con una priorità: quale, e numero di sequenza.
    turn: Option<(u8, u16)>,
}

/// Gruppi verso l'AP (una priorità sola, quella normale). Li fa la scheda; qui si contrattano.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Groups {
    /// Quante volte si è già chiesto.
    Off(u8),
    Asked { tries: u8, since: u64 },
    /// Accettati; anche con più pacchetti riuniti in una trama.
    On { joined: bool },
}

/// Rete in uso.
struct Join {
    link: Link,
    bss: Bss,
    plan: Plan,
    /// L'AP ci ha dato un numero: la scheda lavora da stazione.
    numbered: bool,
    tk: Option<[u8; 16]>,
    gtk: [Option<[u8; 16]>; 4],
    /// Ultimo numero di pacchetto accettato, per contatore.
    pn: [u64; PNS],
    groups: Groups,
    /// Finestre in arrivo aperte nella scheda, un bit per priorità.
    windows: u8,
    /// Il collegamento può passare dati.
    up: bool,
}

pub struct Mt<'f, H: Hw> {
    card: Card<H>,
    model: Model,
    patch: &'f [u8],
    image: Image<'f>,
    mac: Mac,
    streams: u8,
    nets: Option<Scan<NETS>>,
    scan_seq: u8,
    scan_done: bool,
    /// Reti dell'ultima scansione e quando è finita: chi si collega non la rifà.
    last: Option<(u64, Scan<NETS>)>,
    /// Radio riservata al collegamento: numero della richiesta, e da quando.
    token: u8,
    session: Option<u64>,
    join: Option<Join>,
    /// Beacon della rete in uso: intervallo e periodo per chi dorme.
    beat: Option<(u16, u8)>,
    /// Quale delle radio dell'MT7925 serve la rete: lo dice quando la riserva.
    band: u8,
    frame: [u8; card::RX_BUF + 32],
    ba: BlockAck,
    stashed: [Option<Frame>; STASH],
    stash_first: usize,
    out: [u8; 1024],
}

fn le16(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(o..o + 2)?.try_into().ok()?))
}
fn le32(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}

impl<'f, H: Hw> Mt<'f, H> {
    /// Accende la scheda e la lascia pronta a cercare reti. `patch` e `ram`: i due file di `model`.
    pub fn start(hw: H, model: Model, patch: &'f [u8], ram: &'f [u8]) -> Result<Self, Error> {
        let image = Image::parse(ram).filter(|_| fw::patch_ok(patch)).ok_or(Error::Firmware)?;
        let mut w = Mt {
            card: Card::new(hw, model == Model::Mt7925)?,
            model,
            patch,
            image,
            mac: [0; 6],
            streams: 1,
            nets: None,
            scan_seq: 0,
            scan_done: false,
            last: None,
            token: 0,
            session: None,
            join: None,
            beat: None,
            band: 0xff,
            frame: [0; card::RX_BUF + 32],
            ba: BlockAck::default(),
            stashed: [None; STASH],
            stash_first: 0,
            out: [0; 1024],
        };
        let r = w.boot();
        if r.is_err() {
            w.stop();
        }
        r.map(|_| w)
    }

    pub fn mac(&self) -> Mac {
        self.mac
    }
    pub fn about(&self) -> (Model, u8) {
        (self.model, self.streams)
    }
    /// Rete in uso e pronta.
    pub fn joined(&self) -> Option<&Bss> {
        self.join.as_ref().filter(|j| j.up && !self.card.dead).map(|j| &j.bss)
    }
    /// Come si parla con la rete in uso.
    pub fn plan(&self) -> Plan {
        self.join.as_ref().map_or(Plan::default(), |j| j.plan)
    }
    /// Ferma la scheda e la spegne (niente più DMA).
    pub fn stop(&mut self) {
        self.join = None;
        self.card.power_off();
    }
    fn caps(&self, channel: u8) -> Caps {
        let he = Some(cmds::he_caps(matches!(self.model, Model::Mt7922 | Model::Mt7925), channel));
        Caps { streams: self.streams, width: 80, vht: true, ldpc: true, stbc: true, he }
    }

    /// Un comando senza risposta.
    fn tell(&mut self, c: Cmd, body: &[u8]) -> Result<(), Error> {
        self.card.post(c, body).map(|_| ())
    }

    /// Un comando e la sua risposta (in `card.pkt`). Il resto che arriva intanto si smista.
    fn ask(&mut self, c: Cmd, body: &[u8]) -> Result<Pkt, Error> {
        let n = self.card.post(c, body)?;
        let end = self.card.hw.now_us() + 3_000_000;
        while !self.card.dead && self.card.hw.now_us() < end {
            let Some(p) = self.card.poll() else { continue };
            match p.kind {
                Kind::Event { seq, eid, own, .. } if seq == n && !(if self.card.new { own } else { matches!(eid, LOST | SCAN_DONE | CRASH) }) => {
                    if let Cmd::Put(cid) | Cmd::Get(cid) = c {
                        if eid != cid {
                            continue;
                        }
                    }
                    if let Cmd::Uni(cid) = c {
                        let b = &self.card.pkt[p.at..p.end];
                        // Con lo stesso numero può arrivare la coda di un comando vecchio.
                        if b.first() != Some(&cid) {
                            continue;
                        }
                        if le32(b, 4) != Some(0) {
                            return Err(Error::Refused(cid));
                        }
                    }
                    return Ok(p);
                }
                _ => self.sort(p),
            }
        }
        self.card.dead = true;
        Err(Error::Dead)
    }

    /// Dall'accensione alla porta pronta. Vale anche per ripartire dopo una caduta.
    fn boot(&mut self) -> Result<(), Error> {
        (self.join, self.session, self.beat) = (None, None, None);
        (self.stashed, self.stash_first, self.band) = ([None; STASH], 0, 0xff);
        self.card.power_on()?;
        if self.card.chip & 0xffff != self.model.chip() {
            return Err(Error::Unsupported(self.card.chip));
        }
        self.card.download(self.patch, &self.image)?;
        if self.card.new {
            return self.setup_new();
        }

        // Dotazione: elenco di (campo, lunghezza, contenuto).
        let p = self.ask(id::CAPABILITY, &[0])?;
        let mut b = self.card.pkt[p.at..p.end].get(4..).unwrap_or(&[]);
        let mut kit = Kit::default();
        while let (Some(tag), Some(len)) = (le32(b, 0), le32(b, 4)) {
            let Some(v) = b.get(8..8usize.saturating_add(len as usize)) else { break };
            kit.note(tag, v);
            b = &b[8 + v.len()..];
        }
        (self.mac, self.streams) = kit.take()?;

        // Memoria di fabbrica: nel blocco 0x550 il byte 11 dice com'è montata la scheda.
        let mut q = [0u8; 24];
        q[..2].copy_from_slice(&0x550u16.to_le_bytes());
        let p = self.ask(id::FACTORY_READ, &q)?;
        let variant = self.card.pkt[p.at..p.end].get(8 + 11).map_or(0, |b| b & 1);

        // Dove il firmware passa a un flusso solo per il calore e dove torna a due, °C.
        self.tell(id::CONFIG, &cmds::config("DowngradeTxStreamTemp 105 115"))?;
        self.ask(id::FACTORY_MODE, &[0, 1, 0, 0])?;
        self.controller();
        self.ask(id::PROTECT, &[1, 0, 0, 0, 0x2b, 9, 0, 0, 2, 0, 0, 0])?;
        // Limiti di potenza: quelli di MediaTek per il mondo intero, poi i nostri.
        let (image, card) = (self.image, &mut self.card);
        let mut r = Ok(());
        image.limits(*b"00", variant, |table, kind, rule| {
            if rule.len() <= 1900 && r.is_ok() {
                r = card.post(id::COUNTRY, &cmds::country(table, *b"00", kind, rule)).map(|_| ());
            }
        });
        r?;
        self.ask(id::MAC_ON, &[1, 0, 0, 0])?;
        self.tell(id::CHANNELS, &cmds::channels())?;
        self.ask(id::RX_PATH, &cmds::rx_path(self.streams))?;
        for i in 0..POWERS {
            self.tell(id::POWER, &cmds::powers(i))?;
        }
        // Radio e spia accese; mai a riposo da sola.
        self.tell(id::RADIO, &[1, 0, 0, 0])?;
        self.tell(id::RADIO, &[2, 0, 0, 0])?;
        self.tell(id::CONFIG, &cmds::config("KeepFullPwr 1"))?;
        self.ask(id::DEVICE, &cmds::device(true, self.mac))?;
        self.ask(id::NETWORK, &cmds::network(true, None))?;
        self.timing(false);
        self.tell(id::EDCA, &cmds::edca(false))?;
        self.tell(id::RX_FILTER, &cmds::rx_filter(1, 0x8000_0000, 0, 0))
    }

    /// Il controllore: trame lunghe al più 1536 byte, pacchetti riuniti separati dalla scheda, trame
    /// tradotte in Ethernet, tabella delle stazioni pulita, misure sulle due bande.
    fn controller(&mut self) {
        let c = &mut self.card;
        let v = c.hw.r32(regs::DCR1);
        c.hw.w32(regs::DCR1, v & !0xfff8 | 1536 << 3);
        c.set(regs::DCR0, 1 << 15);
        c.set(regs::DCR0, 1 << 19);
        for i in 0..20 {
            self.clear_row(i);
        }
        self.measures();
    }
    fn measures(&mut self) {
        let c = &mut self.card;
        for band in [0x2_0000, 0xa_0000] {
            // Conteggi per stazione, qualità di trama, tempi d'aria, misura del segnale.
            for (r, clear, set) in [
                (0x10f4, 0x3f, 0x3f),
                (0x10f4, 0x3f_0000, 0x6_0000),
                (0x17c4, 0, 1 << 30),
                (0x1780, 0, 1 << 30),
                (0x4804, 0, 1 << 8),
                (0x4804, 0, 1 << 9),
                (0x1e00, 0, 0x3000),
                (0x1e00, 0, 0x3000),
                (0x3408, 0x700_0000, 0x300_0000),
            ] {
                let v = c.hw.r32(band + r);
                c.hw.w32(band + r, v & !clear | set);
            }
        }
    }

    /// Azzera i contatori della riga `i` della tabella.
    fn clear_row(&mut self, i: u8) {
        if self.card.new {
            let v = self.card.hw.r32(regs::TABLE_7925);
            self.card.hw.w32(regs::TABLE_7925, v & !0xfff | i as u32 | 1 << 14);
            self.card.hw.wait(5000, |h| h.r32(regs::TABLE_7925) >> 31 == 0);
            return;
        }
        let v = self.card.hw.r32(regs::TABLE);
        self.card.hw.w32(regs::TABLE, v & !0x3ff | i as u32 | 1 << 12);
        self.card.hw.wait(5000, |h| h.r32(regs::TABLE) >> 31 == 0);
    }

    /// Tempi dell'aria: attesa fra le trame e passo, più lungo a 2.4 GHz.
    fn timing(&mut self, five: bool) {
        let c = &mut self.card;
        c.set(0x20c80, 0x300);
        c.hw.w32(0x21090, 0x30_00e7);
        c.hw.w32(0x21094, 0x1c_003c);
        c.hw.w32(0x210a4, 0x0010_0968 | if five { 9 } else { 20 } << 24);
        let v = c.hw.r32(0x20884);
        c.hw.w32(0x20884, v & !0xff | 0x49);
        let v = c.hw.r32(0x20c80);
        c.hw.w32(0x20c80, v & !0x300);
    }

    /// Smista un pacchetto che non è una risposta attesa.
    fn sort(&mut self, p: Pkt) {
        if p.kind == Kind::Frame {
            if let Some(f) = self.mpdu(p.end) {
                self.keep(f);
            }
        } else {
            self.notice(p);
        }
    }

    fn notice(&mut self, p: Pkt) {
        let Kind::Event { eid, own, .. } = p.kind else { return };
        if self.card.new {
            return self.notice_new(eid, own, p);
        }
        let b = &self.card.pkt[p.at..p.end];
        match eid {
            RESERVED if own => {
                // Radio concessa: porta il numero della richiesta.
                if b.get(4..6) == Some(&[0, 0]) && b.get(9) == Some(&self.token) {
                    self.session = Some(self.card.hw.now_us());
                }
            }
            LOST if !own => {
                if let Some(j) = &mut self.join {
                    j.up = false;
                }
            }
            SCAN_DONE if !own => self.scan_done |= b.first() == Some(&self.scan_seq),
            CRASH if !own => self.card.dead = true,
            _ => {}
        }
    }

    /// Mette da parte una trama per noi (in `frame`); a posti finiti si perdono le nuove.
    fn keep(&mut self, f: Frame) {
        let used = self.stashed.iter().flatten().count();
        if self.join.is_none() || used == STASH || f.len > STORE_LEN || self.frame[4..10] != self.mac {
            return;
        }
        let i = (self.stash_first + used) % STASH;
        self.card.save(POOL + i, &self.frame[..f.len]);
        self.stashed[i] = Some(f);
    }

    /// Prossima trama buona in `frame`, nell'ordine in cui l'AP le ha numerate. `None`: niente in arrivo.
    fn next_frame(&mut self) -> Option<Frame> {
        loop {
            let now = self.card.hw.now_us() / 1000;
            if let Some(h) = self.ba.pop(now) {
                let len = h.len as usize;
                self.card.fetch(h.store as usize, &mut self.frame[..len]);
                let f = Frame { len, rssi: 0, channel: 0, secure: h.pn > 0, pn: h.pn, key: h.tid, rest: false, turn: None };
                if self.fresh_number(f) {
                    return Some(f);
                }
                continue;
            }
            let f = self.arrival()?;
            let Some((tid, sn)) = f.turn else {
                if self.fresh_number(f) {
                    return Some(f);
                }
                continue;
            };
            let put = if f.len > STORE_LEN { Put::Drop } else { self.ba.put(Held { tid, sn, store: 0, len: f.len as u16, pn: f.pn }, now) };
            if let Put::Store(i) = put {
                self.card.save(i as usize, &self.frame[..f.len]);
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
        let ok = f.pn > *last || f.rest && f.pn == *last;
        *last = f.pn.max(*last);
        ok
    }

    /// Prossima trama come arriva dalla scheda, prima quelle messe da parte.
    fn arrival(&mut self) -> Option<Frame> {
        if let Some(f) = self.stashed[self.stash_first].take() {
            self.card.fetch(POOL + self.stash_first, &mut self.frame[..f.len]);
            self.stash_first = (self.stash_first + 1) % STASH;
            return Some(f);
        }
        loop {
            let p = self.card.poll()?;
            if p.kind != Kind::Frame {
                self.notice(p);
            } else if let Some(f) = self.mpdu(p.end) {
                return Some(f);
            }
        }
    }

    /// Controlla la trama in `card.pkt` (lunga `end`, descrittore in testa) e la copia in `frame` come
    /// 802.11 senza campo QoS né cifratura: 24 byte d'intestazione, poi il corpo. La scheda la dà
    /// così com'era in aria o già Ethernet.
    fn mpdu(&mut self, end: usize) -> Option<Frame> {
        if self.card.new {
            let h = self.head_new(end)?;
            return self.body(end, h);
        }
        let h = self.head_old(end)?;
        self.body(end, h)
    }

    /// Descrizione di una trama ricevuta.
    fn head_old(&self, end: usize) -> Option<Head> {
        let p = &self.card.pkt[..end];
        let (d1, d2, d3, d4) = (le32(p, 4)?, le32(p, 8)?, le32(p, 12)?, le32(p, 16)?);
        let ether = d2 >> 13 & 1 != 0;
        // Altra banda, codice di controllo o firma sbagliati; pacchetti riuniti rovinati, trama troppo
        // lunga, traduzione fallita, frammento; cifrario diverso da quello atteso.
        let odd = d1 & (1 << 23 | 1 << 24) != 0;
        if d1 & (0xe << 24 | 1 << 28) != 0 || d2 & (0b111 << 23 | 1 << 27) != 0 || ether && odd {
            return None;
        }
        let secure = d1 >> 16 & 0x1f != 0 && !odd;
        if secure && d1 >> 16 & 0x1f != CCMP {
            return None;
        }
        // Dopo i primi 24 byte, i gruppi di informazioni presenti: intestazione originale, numero di
        // pacchetto, orologio, misure (brevi, e lunghe solo se ci sono le brevi).
        let mut at = 24;
        let mut group = |bit: u32, len: usize| {
            let here = d1 >> bit & 1 != 0;
            at += if here { len } else { 0 };
            here.then_some(at - len * here as usize)
        };
        let (head, number) = (group(14, 16), group(11, 16));
        group(12, 8);
        let short = group(13, 8);
        let long = short.and_then(|_| group(15, 72));
        let level = le32(p, long.map_or(short.map_or(end, |s| s + 4), |l| l + 24));
        at += 2 * (d2 >> 14 & 3) as usize;
        Some(Head { at, level, channel: (d3 >> 8) as u8, place: d4 as u8 & 3, slot: (d1 >> 21 & 3) as u8, head, number, ether, secure })
    }

    /// Il resto, uguale per tutte.
    fn body(&mut self, end: usize, h: Head) -> Option<Frame> {
        let Head { at, level, channel, place, slot, head, number, ether, secure } = h;
        let p = &self.card.pkt[..end];
        // Mezzi dB da -110 dBm, un byte per antenna.
        let one = |v: u32| if v & 0xff == 0 { UNKNOWN } else { ((v as i32 & 0xff) - 220) / 2 };
        let rssi = level.map_or(UNKNOWN, |v| one(v).max(if self.streams > 1 { one(v >> 8) } else { UNKNOWN })).max(-128) as i8;
        // 3 primo, 2 in mezzo, 1 ultimo pacchetto di una trama che ne porta più d'uno.
        let rest = matches!(place, 1 | 2);
        let pn = match number {
            Some(n) if secure => u64::from_le_bytes([p[n], p[n + 1], p[n + 2], p[n + 3], p[n + 4], p[n + 5], 0, 0]),
            _ => 0,
        };
        if secure && pn == 0 {
            return None;
        }
        let body = p.get(at..)?;
        let (fc, seq, qos, len);
        if ether {
            let h = head?;
            (fc, seq, qos) = (le16(p, h)?, le16(p, h + 8)?, le16(p, h + 10)?);
            // Solo dati dall'AP alla stazione, con un tipo Ethernet; un indirizzo che è un'intestazione
            // SNAP è un attacco ai pacchetti riuniti.
            if body.len() < 14 || body[12] < 6 || body[..6] == SNAP || fc & 0x0c != 8 {
                return None;
            }
            let own = self.join.as_ref()?.bss.bssid;
            self.frame[..4].copy_from_slice(&[8, 2, 0, 0]);
            self.frame[4..10].copy_from_slice(&body[..6]);
            self.frame[10..16].copy_from_slice(&own);
            self.frame[16..22].copy_from_slice(&body[6..12]);
            self.frame[22..24].copy_from_slice(&seq.to_le_bytes());
            self.frame[24..30].copy_from_slice(&SNAP);
            self.frame[30..18 + body.len()].copy_from_slice(&body[12..]);
            len = 18 + body.len();
        } else {
            if body.len() < 24 {
                return None;
            }
            (fc, seq) = (le16(body, 0)?, le16(body, 22)?);
            // Frammenti, quattro indirizzi e trame di controllo: non servono e non si accettano.
            if fc & 3 != 0 || fc & 0x0c > 0x08 || fc & 0x0c == 0x04 || fc & 0x300 == 0x300 {
                return None;
            }
            let tagged = fc & 0x8c == 0x88;
            qos = if tagged { le16(body, 24)? } else { 0 };
            // Campo QoS, campo di controllo, e due byte in più davanti a un pacchetto riunito.
            let skip = 24 + if tagged { 2 + (fc >> 15) as usize * 4 } else { 0 } + if place != 0 { 2 } else { 0 };
            let rest = body.get(skip..)?;
            self.frame[..24].copy_from_slice(&body[..24]);
            self.frame[24..24 + rest.len()].copy_from_slice(rest);
            len = 24 + rest.len();
            if fc & 0x0c == 8 {
                self.frame[0] &= !0x80;
            }
            // Cifrata in aria, e la scheda non l'ha aperta.
            if fc & 0x4000 != 0 && !secure {
                return None;
            }
            self.frame[1] &= !0x40;
        }
        if fc & 0x400 != 0 || seq & 0xf != 0 {
            return None;
        }
        let (data, ours) = (fc & 0x0c == 8, self.frame[4] & 1 == 0);
        let tagged = fc & 0x8c == 0x88;
        let tid = if tagged { qos as u8 & 7 } else { 0 };
        if secure && self.frame[10..16] != self.join.as_ref()?.bss.bssid {
            return None;
        }
        let key = match (ours, data, tagged) {
            (false, ..) => PN_GROUP + slot,
            (_, false, _) => PN_MGMT,
            (_, _, false) => PN_PLAIN,
            _ => tid,
        };
        // Con le chiavi una trama in chiaro è falsa, o un messaggio 3 ripetuto: non sposta la finestra.
        let fair = secure || self.join.as_ref().is_none_or(|j| j.tk.is_none());
        // Le trame vuote (bit 0x40) hanno una numerazione loro; dei pacchetti riuniti conta il primo.
        let turn = (tagged && ours && fair && fc & 0x40 == 0 && !rest).then_some((tid, seq >> 4));
        let f = Frame { len, rssi, channel, secure, pn, key, rest, turn };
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
        if b[0] == 0x80 && self.join.as_ref().is_some_and(|j| b[16..22] == j.bss.bssid) {
            // Elemento 5: conto e periodo dei beacon per chi dorme.
            let mut e = b.get(36..).unwrap_or(&[]);
            while let [n, len, rest @ ..] = e {
                let Some(v) = rest.get(..*len as usize) else { break };
                if let (5, Some(&period), Some(every)) = (*n, v.get(1), le16(b, 32)) {
                    if period > 0 && every > 0 {
                        self.beat = Some((every, period));
                    }
                }
                e = &rest[v.len()..];
            }
        }
    }

    /// Rimette in piedi la scheda se è caduta.
    fn revive(&mut self) -> Result<(), Error> {
        if !self.card.dead {
            return Ok(());
        }
        self.stop();
        self.boot().inspect_err(|_| self.stop())
    }

    /// Reti intorno, la più forte prima (alcuni secondi). Non scioglie il collegamento in corso.
    pub fn scan(&mut self) -> Result<Scan<NETS>, Error> {
        self.revive()?;
        self.scan_seq = self.scan_seq % 127 + 1;
        (self.nets, self.scan_done) = (Some(Scan::default()), false);
        let r = if self.card.new { self.ask(cmds3::id::SCAN, &cmds3::scan(self.scan_seq)).map(|_| ()) } else { self.tell(id::SCAN, &cmds::scan(self.scan_seq)) };
        let end = self.card.hw.now_us() + 15_000_000;
        while r.is_ok() && !self.scan_done && !self.card.dead && self.card.hw.now_us() < end {
            if let Some(p) = self.card.poll() {
                self.sort(p);
            }
        }
        let nets = self.nets.take().unwrap_or_default();
        r?;
        if self.card.dead {
            return Err(Error::Dead);
        }
        if !self.scan_done {
            let _ = if self.card.new {
                self.ask(cmds3::id::SCAN, &cmds3::scan_cancel(self.scan_seq)).map(|_| ())
            } else {
                self.tell(id::SCAN_CANCEL, &[self.scan_seq, 0, 0, 0])
            };
            return Err(Error::Timeout);
        }
        self.last = Some((self.card.hw.now_us(), nets.clone()));
        Ok(nets)
    }

    /// Si collega a `ssid` (`password` vuota se aperta). `rnd`: byte casuali per le chiavi.
    /// Alla fine la rete è pronta per i dati, o la scheda è libera per un altro tentativo.
    pub fn connect(&mut self, ssid: &[u8], password: &[u8], rnd: [u8; 96]) -> Result<Bss, Error> {
        self.leave();
        self.revive()?;
        let now = self.card.hw.now_us();
        // Con una password non si entra in una rete aperta con lo stesso nome: può averla messa chiunque.
        let fits = |b: &&Bss| b.security != Security::Other && password.is_empty() == (b.security == Security::Open);
        let find = |n: &Scan<NETS>| n.iter().find(|b| b.ssid() == ssid && fits(b)).copied();
        let recent = self.last.as_ref().filter(|l| now - l.0 < 60_000_000).and_then(|l| find(&l.1));
        let bss = match recent {
            Some(b) => b,
            None => find(&self.scan()?).ok_or(Error::NotFound)?,
        };
        let r = self.join(bss, password, rnd);
        if r.is_err() {
            self.leave();
        }
        r.map(|_| bss)
    }

    fn net<'a>(j: &'a Join, beat: Option<(u16, u8)>) -> Net<'a> {
        let (interval, dtim) = beat.unwrap_or((100, 1));
        let aid = if j.numbered { j.link.bss().1 } else { 0 };
        Net { bssid: j.bss.bssid, channel: j.bss.channel, plan: &j.plan, aid, rssi: j.bss.rssi, interval, dtim }
    }

    /// Lascia la rete avvisando l'AP.
    pub fn leave(&mut self) {
        let Some(j) = &self.join else { return };
        let (bssid, numbered) = (j.bss.bssid, j.numbered);
        if !self.card.dead {
            // Con le trame di gestione protette l'AP ignora un addio in chiaro.
            let protect = j.tk.is_some() && j.bss.security == Security::Wpa3;
            if numbered {
                let mut f = [0u8; 26];
                let n = wlan::deauth(&mut f, self.mac, bssid, 0);
                self.manage(&f[..n], protect, false);
            }
            let end = self.card.hw.now_us() + 100_000;
            while self.card.pending() > 0 && !self.card.dead && self.card.hw.now_us() < end {
                if let Some(p) = self.card.poll() {
                    self.notice(p);
                }
            }
            if self.unlink().is_err() {
                self.card.dead = true;
            }
        }
        (self.join, self.beat) = (None, None);
        self.stashed = [None; STASH];
        self.ba = BlockAck::default();
    }

    /// Riporta la scheda a stazione senza rete.
    fn unlink(&mut self) -> Result<(), Error> {
        self.free()?;
        if self.card.new {
            return self.unlink_new();
        }
        let Some(j) = &self.join else { return Ok(()) };
        let gone = cmds::station_gone(&Self::net(j, self.beat));
        self.tell(id::RX_FILTER, &cmds::rx_filter(2, 0, 1 << 11, 2))?;
        self.ask(id::STATION, &gone)?;
        self.ask(id::STATION, &cmds::station_all(None))?;
        self.ask(id::NETWORK, &cmds::network(true, None))?;
        self.tell(id::EDCA, &cmds::edca(false))
    }

    /// Tiene la radio sul canale dell'AP finché non ci ha dato un numero.
    fn reserve(&mut self) -> Result<(), Error> {
        let Some(j) = self.join.as_ref().filter(|j| !j.numbered) else { return Ok(()) };
        let channel = j.bss.channel;
        let now = self.card.hw.now_us();
        if self.session.is_some_and(|t| now < t + RENEW_US) {
            return Ok(());
        }
        self.free()?;
        self.token = self.token % 127 + 1;
        self.ask(id::RESERVE, &cmds::reserve(self.token, channel, RESERVE_MS))?;
        let end = self.card.hw.now_us() + 4_000_000;
        while self.session.is_none() {
            if self.card.dead || self.card.hw.now_us() > end {
                return Err(Error::Dead);
            }
            if let Some(p) = self.card.poll() {
                self.sort(p);
            }
        }
        Ok(())
    }
    fn free(&mut self) -> Result<(), Error> {
        if self.session.take().is_some() {
            self.ask(id::RESERVE, &cmds::release(self.token))?;
        }
        Ok(())
    }

    fn join(&mut self, bss: Bss, password: &[u8], rnd: [u8; 96]) -> Result<(), Error> {
        let (mut link, first) = Link::start(bss, self.mac, password, rnd, &mut self.out).map_err(Error::Join)?;
        let caps = self.caps(bss.channel);
        let plan = bss.air.plan(&caps, bss.channel, 80);
        link.fast(plan, caps);
        self.beat = None;
        let j = Join {
            link,
            bss,
            plan,
            numbered: false,
            tk: None,
            gtk: [None; 4],
            pn: [0; PNS],
            groups: Groups::Off(0),
            windows: 0,
            up: false,
        };
        let peer = cmds::station(&Self::net(&j, None));
        self.join = Some(j);
        self.clear_row(PEER);
        if self.card.new {
            self.meet_new()?;
        } else {
            self.ask(id::STATION, &peer)?;
        }
        self.reserve()?;

        let Step::Send(n) = first else { return Err(Error::Join(Fail::Unsupported)) };
        let mut last = n;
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
                if j.link.up() && (j.bss.security == Security::Open || j.tk.is_some()) {
                    j.up = true;
                    return Ok(());
                }
            }
        }
    }

    /// Dopo la risposta di associazione: la rete e l'AP con tutto quello che sanno fare.
    fn associate(&mut self) -> Result<(), Error> {
        let Some(j) = &mut self.join else { return Ok(()) };
        if j.link.bss().1 == 0 || j.numbered {
            return Ok(());
        }
        j.numbered = true;
        if self.card.new {
            return self.associate_new();
        }
        let (bss, plan) = (j.bss, j.plan);
        let n = Self::net(j, self.beat);
        let (net, peer, watch) = (cmds::network(true, Some(&n)), cmds::station(&n), cmds::watch(&n));
        self.ask(id::NETWORK, &net)?;
        let he = plan.he.as_ref();
        if he.is_some() {
            self.ask(id::NETWORK, &cmds::network_he(he, self.streams))?;
        }
        let (center, width) = if plan.mode == Mode::Legacy { (bss.channel, 20) } else { (plan.center, plan.width) };
        let place = cmds::network_channel(bss.channel, center, width, self.streams);
        self.ask(id::NETWORK, &place)?;
        self.clear_row(PEER);
        self.ask(id::STATION, &peer)?;
        self.ask(id::STATION, &cmds::station_translate())?;
        self.timing(bss.channel > 14);
        self.tell(id::EDCA, &cmds::edca(true))?;
        if let Some(h) = he {
            self.tell(id::MU_EDCA, &cmds::mu_edca(h.waits.as_ref()))?;
        }
        self.ask(id::STATION, &cmds::station_all(Some(bss.bssid)))?;
        self.ask(id::NETWORK, &watch)?;
        // Dei beacon si occupa il firmware: gli altri non arrivano più fin qui.
        self.tell(id::RX_FILTER, &cmds::rx_filter(2, 0, 1 << 11, 1))?;
        self.ask(id::NETWORK, &place)?;
        self.free()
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
        if b[0] == 0xd0 && j.plan.mode != Mode::Legacy && b[4..10] == self.mac && b[10..16] == j.bss.bssid {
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
                if let Some(k) = tk.filter(|k| self.join.as_ref().and_then(|j| j.tk) != Some(*k)) {
                    self.key(false, 0, &k)?;
                    if let Some(j) = &mut self.join {
                        j.tk = Some(k);
                        j.pn[..PN_GROUP as usize].fill(0);
                    }
                    // Quello che è arrivato con la chiave di prima porta numeri che non valgono più.
                    self.ba.drop_held();
                    for f in self.stashed.iter_mut().flatten().filter(|f| f.secure && f.key < PN_GROUP) {
                        (f.turn, f.pn, f.rest) = (None, 0, false);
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

    fn key(&mut self, group: bool, slot: u8, k: &[u8; 16]) -> Result<(), Error> {
        let bssid = self.join.as_ref().map_or([0; 6], |j| j.bss.bssid);
        let m = if self.card.new {
            if !group {
                self.network_new(cmds3::Phase::In { secure: true })?;
            }
            cmds3::key(group, slot, bssid, k)
        } else {
            cmds::key(group, slot, k)
        };
        self.ask(id::STATION, &m).map(|_| ())
    }

    fn group(&mut self, g: Gtk) -> Result<(), Error> {
        let i = g.id & 3;
        if self.join.as_ref().is_none_or(|j| j.gtk[i as usize] == Some(g.key)) {
            return Ok(());
        }
        self.key(true, i, &g.key)?;
        if let Some(j) = &mut self.join {
            (j.gtk[i as usize], j.pn[PN_GROUP as usize + i as usize]) = (Some(g.key), g.rsc);
        }
        Ok(())
    }

    /// Apre o chiude nella scheda una finestra di gruppi.
    fn window(&mut self, sending: bool, tid: u8, first: u16, size: u16, joined: bool) -> Result<(), Error> {
        if self.card.new {
            return self.ask(id::STATION, &cmds3::window(sending, tid, first, size, joined)).map(|_| ());
        }
        let Some(j) = &self.join else { return Ok(()) };
        for m in cmds::window(sending, tid, first, size, joined, j.bss.bssid) {
            self.ask(id::STATION, &m)?;
        }
        Ok(())
    }

    /// L'AP vuole mandare trame a gruppi, o smette; o risponde sulle nostre.
    fn groups(&mut self, a: Ask, secure: bool) -> Result<(), Error> {
        let Some(j) = &mut self.join else { return Ok(()) };
        let bssid = j.bss.bssid;
        match a {
            Ask::Open { tid, .. } | Ask::Close { tid } => {
                if tid < 8 && j.windows >> tid & 1 != 0 {
                    j.windows &= !(1 << tid);
                    self.ba.close(tid);
                    self.window(false, tid, 0, 0, false)?;
                }
                let Ask::Open { first, token, params, .. } = a else { return Ok(()) };
                let granted = self.ba.grant(tid, params).filter(|_| tid < 8);
                if let Some(w) = granted {
                    self.window(false, tid, first, w, false)?;
                    self.ba.open(tid, first);
                    if let Some(j) = &mut self.join {
                        j.windows |= 1 << tid;
                    }
                }
                self.action(bssid, BlockAck::answer(token, params, granted), secure, false);
            }
            Ask::Granted { tid: 0, token, window, joined } => {
                let Groups::Asked { tries, .. } = j.groups else { return Ok(()) };
                if token != tries {
                    return Ok(());
                }
                let window = window.min(if j.plan.mode == Mode::He { GROUP_HE } else { GROUP });
                j.groups = if window > 1 { Groups::On { joined } } else { Groups::Off(ASKS) };
                if window > 1 {
                    self.window(true, 0, 0, window, joined)?;
                }
            }
            Ask::Stop { tid: 0 } => {
                let on = matches!(j.groups, Groups::On { .. });
                j.groups = Groups::Off(ASKS);
                if on {
                    self.window(true, 0, 0, 0, false)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Trama di azione per l'AP.
    fn action(&mut self, bssid: Mac, body: [u8; 9], secure: bool, ask: bool) {
        let mut f = [0u8; 33];
        f[0] = 0xd0;
        f[4..10].copy_from_slice(&bssid);
        f[10..16].copy_from_slice(&self.mac);
        f[16..22].copy_from_slice(&bssid);
        f[24..].copy_from_slice(&body);
        self.manage(&f, secure, ask);
    }

    /// Si può riunire più pacchetti in una trama? Se i gruppi non ci sono ancora, li si chiede all'AP.
    fn grouping(&mut self) -> bool {
        let now = self.card.hw.now_us();
        let Some(j) = &mut self.join else { return false };
        let tries = match j.groups {
            Groups::On { joined } => return joined,
            Groups::Asked { since, .. } if now < since + ASK_US => return false,
            Groups::Asked { tries, .. } | Groups::Off(tries) => tries,
        };
        if tries >= ASKS {
            j.groups = Groups::Off(ASKS);
            return false;
        }
        j.groups = Groups::Asked { tries: tries + 1, since: now };
        let bssid = j.bss.bssid;
        let protect = j.tk.is_some() && j.bss.security == Security::Wpa3;
        let most = if j.plan.mode == Mode::He { GROUP_HE } else { GROUP };
        self.action(bssid, ht::request(tries + 1, 0, 0, most, true), protect, true);
        false
    }

    fn five(&self) -> bool {
        self.join.as_ref().is_some_and(|j| j.bss.channel > 14)
    }

    /// Manda i primi `n` byte di `out`: gestione, o un EAPOL.
    fn answer(&mut self, n: usize, clear: bool) {
        let way = Way::Plain { five: self.five() };
        self.card.send(way, !clear && self.out[0] & 0x0c != 0, &[&self.out[..n]]);
    }

    /// Trama di gestione. `ask`: richiesta di gruppi.
    fn manage(&mut self, f: &[u8], protect: bool, ask: bool) {
        let five = self.five();
        self.card.send(if ask { Way::Grouping { five } } else { Way::Plain { five } }, protect, &[f]);
    }
}

/// Quello che c'è scritto davanti a una trama ricevuta.
struct Head {
    /// Dove comincia la trama.
    at: usize,
    level: Option<u32>,
    channel: u8,
    /// Posizione in una trama che porta più pacchetti, posto della chiave.
    place: u8,
    slot: u8,
    /// Dove stanno l'intestazione originale e il numero di pacchetto.
    head: Option<usize>,
    number: Option<usize>,
    /// Già Ethernet; decifrata dalla scheda.
    ether: bool,
    secure: bool,
}

/// Dotazione della scheda, detta dal firmware a campi.
#[derive(Default)]
struct Kit {
    mac: Option<Mac>,
    streams: u8,
}
impl Kit {
    fn note(&mut self, tag: u32, v: &[u8]) {
        match tag {
            7 if v.len() >= 6 => self.mac = v[..6].try_into().ok(),
            8 if v.len() >= 5 => self.streams = v[4].min(2),
            _ => {}
        }
    }
    /// Un MAC vero: non di gruppo, non vuoto.
    fn take(self) -> Result<(Mac, u8), Error> {
        let mac = self.mac.filter(|m| m[0] & 1 == 0 && *m != [0; 6]).ok_or(Error::Firmware)?;
        Ok((mac, self.streams.max(1)))
    }
}

/// Segnale senza misura: sta in fondo all'elenco.
const UNKNOWN: i32 = -110;

impl<H: Hw> haiku_nicdrv::Nic for Mt<'_, H> {
    fn name(&self) -> &'static str {
        "wifi"
    }
    fn mac(&self) -> Mac {
        self.mac
    }
    /// Frame Ethernet verso l'AP: intestazione e cifratura le mette la scheda.
    fn send(&mut self, e: &[u8]) -> bool {
        let Some(j) = self.join.as_ref().filter(|j| j.up) else { return false };
        if !(14..=haiku_nicdrv::FRAME_MAX).contains(&e.len()) {
            return false;
        }
        let (secure, qos) = (j.tk.is_some(), j.plan.mode != Mode::Legacy);
        let more = qos && self.grouping();
        self.card.send(Way::Data { qos, more }, secure, &[e])
    }
    fn recv(&mut self, out: &mut [u8]) -> Option<usize> {
        loop {
            self.join.as_ref()?;
            let Some(f) = self.next_frame() else {
                // Rete persa: lo dice il firmware, che ascolta i beacon.
                if self.card.dead || self.join.as_ref().is_some_and(|j| !j.up) {
                    self.leave();
                }
                return None;
            };
            let b = &self.frame[..f.len];
            let j = self.join.as_ref()?;
            if b[0] & 0x0c == 0 || b[24..].starts_with(&SNAP) && b.get(30..32) == Some(&EAPOL) {
                // Rinnovo delle chiavi, addio dell'AP.
                if self.step(f).is_err() {
                    self.leave();
                    return None;
                }
                continue;
            }
            // Dati dall'AP, cifrati se la rete lo è; niente trame vuote né le nostre di ritorno.
            let own = self.mac;
            let mine = b[4..10] == own || b[4] & 1 != 0;
            if !j.up || b[0] != 0x08 || b[1] & 3 != 2 || b[10..16] != j.bss.bssid || !mine || b[16..22] == own || f.secure != j.tk.is_some() {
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

impl<H: Hw> Mt<'_, Cage<H>> {
    /// La corazza della scheda, per il supervisore.
    pub fn cage(&mut self) -> &mut Cage<H> {
        &mut self.card.hw
    }
}
