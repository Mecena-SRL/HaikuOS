//! Wi-Fi Realtek RTL8851BE, RTL8852BE e RTL8852BTE (famiglia rtw89), sans-io. Il driver accende la scheda, le
//! dà il firmware chiuso di Realtek (non modificato, vedi `Model::firmware`), tara la radio e gli parla a
//! comandi: scansione, collegamento a reti aperte, WPA2 e WPA3 (`haiku_wifi::mac::Link`), dati
//! Ethernet cifrati qui, in software (`haiku_wifi::ccmp`).
//!
//! Registri, tabelle e sequenze vengono dal driver rtw89 di Linux, preso con la sua licenza
//! BSD-3-Clause (`LICENSE-BSD`), riscritto e confrontato scrittura per scrittura con l'originale su
//! una scheda finta. Velocità 802.11a/b/g/n/ac/ax con due flussi (uno la RTL8851BE) e canali fino a 80 MHz (`haiku_wifi::ht`).
//! Limiti voluti: niente risparmio energetico, niente convivenza col Bluetooth.
//! Mai provato su una scheda vera.
#![no_std]

pub mod bb;
pub mod cal;
mod cal_bt;
mod cal_s;
pub mod card;
mod dpk;
pub mod efuse;
pub mod file;
pub mod io;
pub mod mac;
mod mac_tbl;
pub mod pwr;
pub mod regs;
mod rfk_tbl;
mod tbl_bt;
mod tbl_s;

use bb::{Chan, Gains};
use card::{Card, Ch, Kind, Pkt, Way, H2C_MAX, STORE, STORE_LEN};
use dpk::Dpk;
use efuse::Efuse;
use file::File;
use haiku_nicdrv::cage::Cage;
use haiku_nicdrv::Hw;
use haiku_wifi::ccmp;
use haiku_wifi::he::He;
use haiku_wifi::ht::{self, Ask, BlockAck, Caps, Held, Mode, Plan, Put, POOL, WINDOW};
use haiku_wifi::mac::{self as wlan, parse_bss_on, Bss, Fail, Link, Mac, Scan, Security, Step};
use haiku_wifi::wpa::Gtk;
use pwr::Power;

pub use card::DMA_LEN;
pub use io::Model;

impl Model {
    /// Le schede che questo driver riconosce.
    pub fn of(vendor: u16, device: u16) -> Option<Model> {
        match (vendor, device) {
            (0x10ec, 0xb852 | 0xb85b) => Some(Model::B),
            (0x10ec, 0xb520) => Some(Model::Bt),
            (0x10ec, 0xb851) => Some(Model::S),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        self.pick("RTL8852BE", "RTL8852BTE", "RTL8851BE")
    }
    /// Il file del firmware che le serve.
    pub fn firmware(self) -> &'static str {
        self.pick("rtw8852b_fw-2.bin", "rtw8852bt_fw.bin", "rtw8851b_fw-1.bin")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Zona DMA piccola o non allineata.
    Memory,
    /// Un passo dell'accensione non finisce (registro).
    Step(u32),
    /// Memoria di fabbrica illeggibile o senza MAC.
    Efuse,
    /// Avvio bloccato dal produttore: vuole un firmware firmato che non esiste fra quelli pubblici.
    Locked,
    /// Versione del silicio o modello di radio che il firmware non prevede.
    Unsupported(u8, u8),
    /// File del firmware non valido.
    Firmware,
    /// Il firmware non parte (stato: 2 controllo, 3 firma, 4 versione).
    NoAlive(u8),
    /// Il firmware è caduto o non risponde.
    Dead,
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
            Error::Efuse => "memoria di fabbrica illeggibile",
            Error::Locked => "la scheda accetta solo un firmware firmato",
            Error::Unsupported(..) => "versione della scheda non supportata",
            Error::Firmware => "firmware non valido",
            Error::NoAlive(_) => "il firmware non parte",
            Error::Dead => "il firmware non risponde",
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

/// Comandi al firmware: categoria, classe, funzione.
mod id {
    pub const OFFLOAD: (u8, u8, u8) = (1, 9, 20);
    pub const RADIO_A: (u8, u8, u8) = (2, 8, 0);
    pub const RADIO_B: (u8, u8, u8) = (2, 9, 0);
    pub const PAUSE: (u8, u8, u8) = (1, 9, 8);
    pub const ROLE: (u8, u8, u8) = (1, 8, 4);
    pub const JOIN: (u8, u8, u8) = (1, 8, 0);
    pub const ADDRESS: (u8, u8, u8) = (1, 6, 0);
    pub const CONTROL: (u8, u8, u8) = (1, 5, 2);
    pub const ACCESS: (u8, u8, u8) = (1, 9, 15);
    pub const PACKET: (u8, u8, u8) = (1, 9, 1);
    pub const SCAN_LIST: (u8, u8, u8) = (1, 9, 22);
    pub const SCAN: (u8, u8, u8) = (1, 9, 23);
    pub const RATES: (u8, u8, u8) = (2, 1, 0);
    pub const RADIO_CHANNEL: (u8, u8, u8) = (2, 10, 2);
    /// Finestra delle trame a gruppi che l'AP ci manda.
    pub const WINDOWS: (u8, u8, u8) = (1, 12, 0);
    /// Messaggi del firmware.
    pub const DONE: (u8, u8, u8) = (1, 0, 1);
    pub const PACKET_DONE: (u8, u8, u8) = (1, 1, 2);
    pub const SCAN_NEWS: (u8, u8, u8) = (1, 1, 9);
}

/// Filtro di ricezione: di norma, e durante una scansione (beacon di tutte le reti).
const FILTER: u32 = 0x300_44be;
const FILTER_SCAN: u32 = 0x300_4438;
/// Tempo massimo di un collegamento.
const JOIN_US: u64 = 6_000_000;
/// Senza niente dall'AP per questo tempo, la rete è persa.
const LOST_US: u64 = 5_000_000;
/// Trame per noi arrivate mentre si aspettava la risposta a un comando.
const STASH: usize = STORE - POOL;
/// La trama più lunga che ha senso ricevere: niente pacchetti riuniti.
const FRAME: usize = 2048;

const SNAP: [u8; 6] = [0xaa, 0xaa, 3, 0, 0, 0];
const SNAP_BRIDGE: [u8; 6] = [0xaa, 0xaa, 3, 0, 0, 0xf8];
const EAPOL: [u8; 2] = [0x88, 0x8e];

/// Cosa sa fare la scheda.
const CAPS: Caps = Caps { streams: 2, width: 80, vht: true, ldpc: true, stbc: true, he: None };

/// `CAPS` più 802.11ax come lo dichiara Linux, meno quello che qui non si fa: campo di controllo nelle
/// trame, pacchetti riuniti, risposte per puntare le antenne.
fn caps(model: Model, channel: u8) -> Caps {
    let wide = if channel > 14 { 4 } else { 2 };
    Caps { he: Some([0, 8, 2, 0x10, 0, 0x80, wide, 0x70, 0x1c, 0x1f, 0, 0, 0x20, 6, 0x91, 0xbd, 0]), streams: model.paths() as u8, ..CAPS }
}
/// Quante volte si chiede all'AP di ricevere gruppi, e quanto si aspetta la risposta.
const ASKS: u8 = 3;
const ASK_US: u64 = 1_000_000;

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
    /// Era cifrata, ed è stata decifrata qui.
    secure: bool,
    /// Numero di pacchetto e contatore a cui appartiene.
    pn: u64,
    key: u8,
    /// Diretta a noi con una priorità: quale, e numero di sequenza.
    turn: Option<(u8, u16)>,
}

/// Gruppi verso l'AP (una priorità sola, quella normale).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Groups {
    /// Quante volte si è già chiesto.
    Off(u8),
    Asked { tries: u8, since: u64 },
    /// Trame al massimo in un gruppo.
    On(u16),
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
    /// Ultimo numero usato in trasmissione.
    sent: u64,
    /// Prossimo numero di sequenza delle trame con priorità, che hanno una numerazione loro.
    turn: u16,
    groups: Groups,
    /// Ultimo segno di vita dell'AP.
    heard: u64,
    /// Il collegamento può passare dati.
    up: bool,
}

pub struct Rtw<'f, H: Hw> {
    card: Card<H>,
    file: File<'f>,
    efuse: Efuse,
    /// Versione del silicio.
    cv: u8,
    power: Power,
    gains: Gains,
    channel: Chan,
    dpk: Dpk,
    /// Canale su cui sta ascoltando il firmware durante una scansione.
    scan_channel: u8,
    scan_done: bool,
    nets: Option<Scan<NETS>>,
    /// Rete appena vista che aspetta la misura del segnale (numero della trama).
    fresh: Option<(u8, Bss)>,
    /// Reti dell'ultima scansione e quando è finita: chi si collega non la rifà.
    last: Option<(u64, Scan<NETS>)>,
    join: Option<Join>,
    frame: [u8; FRAME],
    /// Finestre aperte dall'AP, e la priorità di quelle montate nella scheda.
    ba: BlockAck,
    windows: [Option<u8>; 2],
    stashed: [Option<Frame>; STASH],
    stash_first: usize,
    out: [u8; 1024],
    seq: u16,
}

impl<'f, H: Hw> Rtw<'f, H> {
    /// Accende la scheda e la lascia pronta a cercare reti.
    pub fn start(hw: H, model: Model, firmware: &'f [u8]) -> Result<Self, Error> {
        let file = File::parse(firmware).ok_or(Error::Firmware)?;
        let mut card = Card::new(hw, model)?;
        // La memoria di fabbrica si legge a scheda accesa, e serve per riaccenderla bene.
        card.io.power_on(None).map_err(Error::Step)?;
        let cv = card.io.version();
        let efuse = Efuse::read(&mut card.io);
        let off = card.io.power_off().map_err(Error::Step);
        let efuse = efuse.ok_or(Error::Efuse)?;
        off?;
        if efuse.locked {
            return Err(Error::Locked);
        }
        if file.image(cv).is_none() || !bb::known(&file, efuse.rfe, cv, model.paths()) {
            return Err(Error::Unsupported(cv, efuse.rfe));
        }
        card.io.rfe = efuse.rfe;
        let power = file.power(efuse.rfe, efuse.country, model.paths());
        let mut w = Rtw {
            card,
            file,
            efuse,
            cv,
            power,
            gains: Gains::default(),
            channel: Chan::narrow(1),
            dpk: Dpk::default(),
            scan_channel: 0,
            scan_done: false,
            nets: None,
            fresh: None,
            last: None,
            join: None,
            frame: [0; FRAME],
            ba: BlockAck::default(),
            windows: [None; 2],
            stashed: [None; STASH],
            stash_first: 0,
            out: [0; 1024],
            seq: 0,
        };
        let r = w.boot();
        if r.is_err() {
            w.stop();
        }
        r.map(|_| w)
    }

    pub fn mac(&self) -> Mac {
        self.efuse.mac
    }
    pub fn model(&self) -> Model {
        self.card.io.model
    }
    /// Versione del silicio, modello di radio, paese.
    pub fn about(&self) -> (u8, u8, [u8; 2]) {
        (self.cv, self.efuse.rfe, self.efuse.country)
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
        self.card.pci_down();
        let _ = self.card.io.power_off();
        self.card.dead = true;
    }

    /// Dall'accensione alla porta pronta. Vale anche per ripartire dopo una caduta.
    fn boot(&mut self) -> Result<(), Error> {
        let e = Error::Step;
        let (rfe, cv) = (self.efuse.rfe, self.cv);
        self.dpk = Dpk::default();
        let img = self.file.image(cv).ok_or(Error::Firmware)?;
        let c = &mut self.card;
        c.io.power_on(Some(&self.efuse)).map_err(e)?;
        // I due versi del traffico col computer.
        c.io.set32(0x8380, 3);
        let model = c.io.model;
        c.io.run_or(&mac_tbl::LOAD, model.pick(&[], &tbl_bt::LOAD, &tbl_s::LOAD)).map_err(e)?;
        c.pci_up()?;
        c.download(&img)?;

        // Controllore, banda base e radio.
        let bt = model == Model::Bt;
        c.io.bb_on().map_err(e)?;
        c.io.run_or(&mac_tbl::TRX, model.pick(&[], &tbl_bt::TRX, &tbl_s::TRX)).map_err(e)?;
        c.h2c(id::OFFLOAD, false, true, &[9, 0, 0, 0, 0x5e, 0, 0, 0])?;
        c.io.clr32(0x2f0, 0x2_0000);
        c.io.clr8(2, 3);
        for r in [0x80, 0x81] {
            let v = c.io.xtal_read(r).ok_or(Error::Step(0x270))?;
            if !c.io.xtal(r, 0xff, v & !7) {
                return Err(Error::Step(0x270));
            }
        }
        c.io.bb_on().map_err(e)?;
        let bad = Error::Unsupported(cv, rfe);
        c.io.table(&self.file.bb, rfe, cv).then_some(()).ok_or(bad)?;
        c.io.w32(0xd248, 0x776_3333);
        c.io.w32(0xd220, 0x1eb_f000);
        c.io.w32(0xd240, 0x2_f8ff);
        c.io.set32(0xd288, 1 << 31);
        c.io.mask32(0xd28c, 0x1f, 0);
        c.io.mask32(0xd290, 0x1f, 0x1d);
        self.gains = Gains::read(&self.file.gain, rfe, cv).ok_or(bad)?;
        c.io.run(model.pick(&mac_tbl::BB_RESET, &tbl_bt::BB_RESET, &tbl_s::BB_RESET)).map_err(e)?;
        for (path, cmd) in [id::RADIO_A, id::RADIO_B].into_iter().enumerate().take(model.paths()) {
            // Il firmware tiene una copia dei registri della seconda pagina: li riscrive quando
            // cambia canale da solo, in una scansione.
            let mut page = [0u8; H2C_MAX];
            let mut n = 0;
            let ok = c.io.radio_table(path, &self.file.radio[path], rfe, cv, |v| {
                if let Some(p) = page.get_mut(n..n + 4) {
                    p.copy_from_slice(&v.to_le_bytes());
                }
                n += 4;
            });
            if !ok || n > page.len() {
                return Err(bad);
            }
            c.h2c(cmd, false, false, &page[..n])?;
        }

        // L'arbitro col Bluetooth dà tutto alla Wi-Fi.
        c.io.run_or(&mac_tbl::COEX, model.pick(&[], &tbl_bt::COEX, &tbl_bt::COEX)).map_err(e)?;
        let v = c.io.lte_read(0x3c);
        c.io.lte_write(0x3c, v & 0x100);
        c.io.run(&mac_tbl::COEX_WL).map_err(e)?;
        c.io.wifi_only();
        if model == Model::S {
            c.io.masks_s();
        } else {
            // L'ultimo gruppo, la ricezione del Bluetooth, c'è solo sulla RTL8852BT.
            let masks = [(0, 0, 0x5ff), (1, 0, 0x5ff), (0, 2, 0x5ff), (1, 2, 0x55f), (0, 3, 0x5df), (1, 3, 0x5df)];
            for (path, group, v) in masks.into_iter().take(if bt { 6 } else { 4 }) {
                for (a, v) in [(0xef, 0x2_0000), (0x33, group), (0x3f, v), (0xef, 0)] {
                    c.io.rfw(path, a, io::RF, v);
                }
            }
            c.io.rfw(0, 2, io::RF, 0);
            c.io.rfw(1, 2, io::RF, 0);
        }
        c.io.set8(0xda30, 8);
        c.io.set32(0xda10, 0x100);
        c.io.w32(0xda2c, 0xf0ff_ffff);

        // Banda base: guadagni, misure, frequenza del quarzo.
        if model == Model::S {
            c.io.shared_antenna(true);
        } else {
            c.io.run(&mac_tbl::NO_PREAGC).map_err(e)?;
        }
        c.io.bb_ready(&mut self.gains);
        if model == Model::S {
            c.io.switch_s();
        }
        c.io.run(&mac_tbl::MONITOR).map_err(e)?;
        let cap = self.efuse.xtal;
        if model == Model::S {
            c.io.mask32(0x28c, 0x7f00, cap as u32);
            c.io.mask32(0x28c, 0x7f, cap as u32);
        } else if !c.io.xtal(5, 0xff, cap) || !c.io.xtal(4, 0xff, cap) {
            return Err(Error::Step(0x270));
        }
        c.io.run(&mac_tbl::CFO).map_err(e)?;

        // Calibrazioni che valgono per tutti i canali.
        c.io.run(&mac_tbl::NCTL_ON).map_err(e)?;
        let ready = (0..100).any(|_| {
            c.io.pw32(0x8080, 4);
            c.io.us(1);
            c.io.p(0x8080, io::ALL) == 4
        });
        if !ready {
            return Err(Error::Step(0x1_8080));
        }
        c.io.table(&self.file.nctl, rfe, cv).then_some(()).ok_or(bad)?;
        if model == Model::S {
            c.io.put(&tbl_s::NCTL_POST);
            c.io.aack();
        }
        c.io.dpk_off();
        c.io.rck();
        c.io.dac();
        c.io.rx_dck(false);
        c.io.power_ref();
        c.io.trim(&self.efuse);
        c.io.rx_paths(1, &self.gains, &self.efuse);
        c.io.ppdu(true);
        c.io.mask16(0xc614, 0xff00, 2);
        c.io.mask16(0xc614, 0xff, 0xff);

        // Porta e stazione.
        c.io.port(false, 100);
        c.io.station_tables();
        let mut pause = [0; 32];
        pause[16] = 1;
        c.h2c(id::PAUSE, true, false, &pause)?;
        c.h2c(id::ROLE, false, true, &[0, 0x20, 0, 0])?;
        c.h2c(id::JOIN, false, true, &[0, 1, 0, 4])?;
        self.address(None, None)?;
        self.control(None, Plan::default())?;
        self.access(false)?;
        self.card.io.filter(FILTER);
        self.tune(Chan::narrow(1))?;
        self.calibrate(false)
    }

    /// Passa al canale `at`.
    fn tune(&mut self, at: Chan) -> Result<(), Error> {
        let ch = at.ch;
        let c = &mut self.card;
        let was = c.stop_tx();
        c.io.channel_guard(false, ch);
        c.io.bb_channel(at, &self.gains, &self.efuse);
        c.io.rf_channel(at);
        self.power.apply(&mut c.io, at);
        c.io.bb_power(ch);
        c.io.channel_guard(true, ch);
        // Il Bluetooth non è in uso: la seconda antenna non gli lascia margine.
        c.io.shared_antenna(ch <= 14);
        if c.io.model != Model::S {
            c.io.put(&mac_tbl::NO_PREAGC);
        }
        c.resume_tx(was);
        self.channel = at;
        if c.dead { Err(Error::Dead) } else { Ok(()) }
    }

    /// Taratura per il canale in uso: la potenza sempre; `full`, anche la radio (un decimo di
    /// secondo), che serve per collegarsi.
    fn calibrate(&mut self, full: bool) -> Result<(), Error> {
        let (at, ch) = (self.channel, self.channel.center);
        let delta = [0, 1].map(|p| self.file.track.delta(p, ch));
        let c = &mut self.card;
        if full {
            let was = c.stop_tx();
            c.io.wait_rx_mode();
            c.io.rx_dck(true);
            c.resume_tx(was);
            let was = c.stop_tx();
            c.io.wait_rx_mode();
            c.io.iqk(at, 0);
            c.resume_tx(was);
        }
        c.io.tssi(at, &self.efuse.tssi, &delta, full);
        if full {
            let was = c.stop_tx();
            c.io.wait_rx_mode();
            c.io.dpk(at, &mut self.dpk);
            c.resume_tx(was);
            let mut b = [0; 20];
            for i in [0, 4, 16] {
                b[i] = ch;
            }
            c.h2c(id::RADIO_CHANNEL, false, false, &b)?;
        }
        if c.dead { Err(Error::Dead) } else { Ok(()) }
    }

    /// Dice alla scheda chi siamo e, con una rete, chi è l'AP e che numero ci ha dato (0: nessuno).
    fn address(&mut self, ap: Option<(Mac, u16)>, he: Option<He>) -> Result<(), Error> {
        let mut b = [0u8; 60];
        let own = self.efuse.mac;
        let (bssid, aid) = ap.unwrap_or(([0; 6], 0));
        b[6] = 0x40;
        // Voce valida; tipo di rete 2 (stazione) quando c'è il numero.
        b[8] = 1 | if aid != 0 { 4 } else { 0 };
        // Impronte degli indirizzi: la scheda cerca prima per quelle.
        b[10] = own.iter().fold(0, |a, v| a ^ v);
        b[11] = bssid.iter().fold(0, |a, v| a ^ v);
        b[16..22].copy_from_slice(&own);
        b[22..28].copy_from_slice(&bssid);
        // Una volta dentro, si risponde agli inviti 802.11ax a trasmettere.
        b[33] = ((aid != 0 && he.is_some()) as u8) << 6;
        b[36..38].copy_from_slice(&aid.to_le_bytes());
        b[38] = 2;
        b[50] = 8;
        b[52] = 0xfd;
        b[53] = he.map_or(0, |h| h.color);
        b[54..60].copy_from_slice(&bssid);
        self.card.h2c(id::ADDRESS, false, true, &b)
    }

    /// Regole di trasmissione della stazione; `Some(cinque)`: collegata, a 5 GHz o no.
    fn control(&mut self, linked: Option<bool>, plan: Plan) -> Result<(), Error> {
        let mut b = [0u8; 68];
        b[0] = 0x80;
        // Prima i valori, dalla parola 9 in poi le maschere dei campi scritti.
        let set: &[(usize, u8)] = match linked {
            None => &[(38, 0x20), (53, 0xe), (58, 0xff), (59, 0xff), (62, 0xc), (63, 0xf)],
            Some(_) => &[
                (7, 6),
                (30, 2),
                (39, 6),
                (41, 8),
                (43, 0xf0),
                (44, 0x40),
                (52, 7),
                (57, 0x20),
                (62, 0xf2),
                (63, 0xc0),
                (67, 0x30),
            ],
        };
        for &(i, v) in set {
            b[i] = v;
        }
        if linked.is_none() {
            // Da quali percorsi si trasmette: tutti e due, il secondo coi segnali suoi; o il solo primo.
            b[26] = self.card.io.model.pick(0x43, 0x43, 1);
        }
        if linked == Some(true) {
            // La velocità minima a 5 GHz è 6 Mbit/s: il CCK non esiste.
            b[11] = 0x40;
        }
        if let Some(h) = plan.he {
            // Code di 802.11ax per 20, 40, 80 e 160 MHz (0, 8 o 16 µs), e code d'attesa contate alla sua maniera.
            let p = h.pad[plan.streams() as usize - 1].map(|[short, long]| if long != 7 && short == 7 { 2 } else { (short != 7) as u8 });
            b[25] = 0x20;
            b[30] |= p[0] << 4 | p[1] << 6;
            b[31] = p[2] << 6;
            b[35] = p[3] << 4;
        }
        self.card.h2c(id::CONTROL, false, true, &b)
    }

    /// Precedenze d'accesso all'aria delle quattro code (voce, video, normale, sfondo).
    fn access(&mut self, linked: bool) -> Result<(), Error> {
        // Un intervallo breve (10 microsecondi, 16 a 5 GHz) più alcuni posti da 20, o da 9 a 5 GHz.
        let values = match (linked, self.channel.five()) {
            (false, _) => [0xa432u32; 4],
            (true, false) => [0x2f_3232, 0x5e_4332, 0xa446, 0xa496],
            (true, true) => [0x2f_3222, 0x5e_4322, 0xa42b, 0xa44f],
        };
        for (ac, v) in [3u8, 2, 0, 1].into_iter().zip(values) {
            let mut b = [0u8; 12];
            b[0] = ac << 5;
            b[4..8].copy_from_slice(&v.to_le_bytes());
            self.card.h2c(id::ACCESS, false, true, &b)?;
        }
        Ok(())
    }

    /// 802.11ax: colore della rete e attese dopo aver trasmesso su invito.
    fn invited(&mut self, he: Option<He>, aid: u16, five: bool) {
        let io = &mut self.card.io;
        let Some(h) = he else { return };
        io.mask32(0xc6a0, 0x3f, h.color as u32);
        let own = 1 << 28 | (h.color as u32) << 22 | (aid as u32 & 0x7ff) << 11;
        let v = io.r32(0x1_43b0) & !0x1fff_f800 | own;
        io.w32(0x1_43b0, v);
        let (slot, sifs) = if five { (9, 16) } else { (20, 10) };
        for (i, w) in h.waits.iter().flatten().enumerate() {
            let n = (w[0] & 0xf) as u32;
            io.w32(0xc350 + 4 * i as u32, (w[2] as u32) << 24 | (w[1] as u32) << 8 | if n == 0 { 0 } else { n * slot + sifs });
            io.w16(0xc370, 0x11);
        }
    }

    /// Smista un pacchetto che non è per chi sta aspettando.
    fn sort(&mut self, p: Pkt) {
        match p.kind {
            Kind::Frame => {
                if let Some(f) = self.mpdu(p) {
                    self.keep(f);
                }
            }
            _ => self.notice(p),
        }
    }

    /// Messaggi del firmware e misure del segnale.
    fn notice(&mut self, p: Pkt) {
        let b = &self.card.pkt[p.at..p.end];
        match p.kind {
            Kind::Fw(cat, class, func) if (cat, class, func) == id::SCAN_NEWS => {
                let Some(b) = b.get(8..12) else { return };
                match b[2] & 0xf {
                    3 => self.scan_channel = b[0],
                    5 => self.scan_done = true,
                    _ => {}
                }
            }
            Kind::Report => {
                let level = level(b).unwrap_or(UNKNOWN);
                if let Some((air, mut bss)) = self.fresh.take() {
                    if air == p.air {
                        bss.rssi = level;
                    }
                    self.add(bss);
                }
            }
            _ => {}
        }
    }

    fn add(&mut self, b: Bss) {
        if let Some(n) = &mut self.nets {
            n.add(b);
        }
    }

    /// Mette da parte una trama per noi arrivata nel momento sbagliato.
    fn keep(&mut self, f: Frame) {
        let used = self.stashed.iter().flatten().count();
        if self.join.is_none() || used == STASH || f.len > STORE_LEN || self.frame[4..10] != self.efuse.mac {
            return;
        }
        let i = (self.stash_first + used) % STASH;
        self.card.save(POOL + i, &self.frame[..f.len]);
        self.stashed[i] = Some(f);
    }

    /// Prossima trama buona in `frame`, nell'ordine in cui l'AP le ha numerate. `None`: niente in arrivo.
    fn next_frame(&mut self) -> Option<Frame> {
        loop {
            let now = self.card.io.hw.now_us() / 1000;
            if let Some(h) = self.ba.pop(now) {
                let len = h.len as usize;
                self.card.load(h.store as usize, &mut self.frame[..len]);
                let f = Frame { len, secure: h.pn > 0, pn: h.pn, key: h.tid, turn: None };
                if self.fresh_number(f) {
                    return Some(f);
                }
                continue;
            }
            let f = self.arrival()?;
            if let Some((tid, sn)) = f.turn {
                let h = Held { tid, sn, store: 0, len: f.len as u16, pn: f.pn };
                match if f.len > STORE_LEN { Put::Drop } else { self.ba.put(h, now) } {
                    Put::Pass => {}
                    Put::Store(i) => {
                        self.card.save(i as usize, &self.frame[..f.len]);
                        continue;
                    }
                    Put::Drop => continue,
                }
            }
            if self.fresh_number(f) {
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
            if p.kind != Kind::Frame {
                self.notice(p);
            } else if let Some(f) = self.mpdu(p) {
                return Some(f);
            }
        }
    }

    /// Controlla la trama 802.11 ricevuta e la copia in `frame` decifrata, senza codici di
    /// controllo e campo QoS. Reti e segni di vita dell'AP si annotano qui.
    fn mpdu(&mut self, p: Pkt) -> Option<Frame> {
        // In coda c'è il controllo della trama, già verificato dalla scheda.
        let b = self.card.pkt.get(p.at..p.end.checked_sub(4)?)?;
        if b.len() < 24 || b.len() > FRAME {
            return None;
        }
        let (fc0, fc1) = (b[0], b[1]);
        let data = fc0 & 0x0c == 0x08;
        let qos = data && fc0 & 0x80 != 0;
        // Frammenti, quattro indirizzi e trame di controllo: non servono e non si accettano.
        if fc0 & 3 != 0 || fc0 & 0x0c > 0x08 || fc0 & 0x0c == 0x04 || fc1 & 4 != 0 || b[22] & 0xf != 0 || fc1 & 3 == 3 {
            return None;
        }
        // Più pacchetti in una trama: mai negoziati.
        if qos && b.get(24)? & 0x80 != 0 {
            return None;
        }
        let head = if qos { 26 } else { 24 };
        let mut len = b.len();
        self.frame[..len].copy_from_slice(b);
        if self.join.as_ref().is_some_and(|j| self.frame[10..16] == j.bss.bssid) {
            let now = self.card.io.hw.now_us();
            if let Some(j) = &mut self.join {
                j.heard = now;
            }
        }
        let secure = fc1 & 0x40 != 0;
        let ours = self.frame[4] & 1 == 0;
        let tid = if qos { self.frame[24] & 7 } else { 0 };
        // Con le chiavi una trama in chiaro è falsa, o un messaggio 3 ripetuto: non sposta la finestra.
        let fair = secure || self.join.as_ref().is_none_or(|j| j.tk.is_none());
        // Le trame vuote (bit 0x40) hanno una numerazione loro.
        let turn = (qos && ours && fair && fc0 & 0x40 == 0).then(|| (tid, u16::from_le_bytes([self.frame[22], self.frame[23]]) >> 4));
        let (mut pn, mut key) = (0, 0);
        let (from, to) = if secure {
            let j = self.join.as_ref().filter(|j| self.frame[10..16] == j.bss.bssid)?;
            let id = (self.frame[..len].get(head + 3)? >> 6) as usize;
            let k = match (ours, data) {
                (false, true) => j.gtk[id]?,
                (true, _) if id == 0 => j.tk?,
                _ => return None,
            };
            key = match (ours, data, qos) {
                (false, ..) => PN_GROUP + id as u8,
                (_, false, _) => PN_MGMT,
                (_, _, false) => PN_PLAIN,
                _ => tid,
            };
            // Il numero si controlla dopo il riordino (`fresh_number`): qui conta solo che sia autentico.
            let range;
            (range, pn) = ccmp::decrypt(&k, None, &mut self.frame[..len]).ok().filter(|r| r.1 > 0)?;
            self.frame[1] &= !0x40;
            range
        } else {
            (head.min(len), len)
        };
        self.frame.copy_within(from..to, 24);
        len = 24 + to - from;
        if data {
            self.frame[0] &= !0x80;
        }
        self.note(p.air, len);
        Some(Frame { len, secure, pn, key, turn })
    }

    /// Durante la scansione annota le reti; la forza del segnale arriva col rapporto che segue.
    fn note(&mut self, air: u8, len: usize) {
        if self.nets.is_none() || self.frame[0] & 0x0c != 0 {
            return;
        }
        let Some(x) = parse_bss_on(&self.frame[..len], UNKNOWN, self.scan_channel) else { return };
        if let Some((_, b)) = self.fresh.replace((air, x)) {
            self.add(b);
        }
    }

    /// Aspetta un messaggio del firmware per al massimo `us`.
    fn expect(&mut self, us: u64, want: impl Fn((u8, u8, u8), &[u8]) -> bool) -> Result<(), Error> {
        let end = self.card.io.hw.now_us() + us;
        while !self.card.dead && self.card.io.hw.now_us() < end {
            let Some(p) = self.card.poll() else { continue };
            if let Kind::Fw(a, b, c) = p.kind {
                if want((a, b, c), &self.card.pkt[p.at + 8..p.end]) {
                    return Ok(());
                }
            }
            self.sort(p);
        }
        self.card.dead = true;
        Err(Error::Dead)
    }

    /// Comando con esito: aspetta che il firmware l'abbia eseguito.
    fn command(&mut self, cmd: (u8, u8, u8), body: &[u8]) -> Result<(), Error> {
        self.card.h2c(cmd, true, true, body)?;
        self.expect(500_000, |m, b| m == id::DONE && b.starts_with(&[cmd.0 | cmd.1 << 2, cmd.2]))
    }

    /// Trama che il firmware tiene in memoria e manda da solo (`f` vuota: la dimentica).
    fn stored(&mut self, slot: u8, f: &[u8]) -> Result<(), Error> {
        let mut b = [0u8; 4 + 256];
        let n = 4 + f.len();
        b[0] = slot;
        // Operazione: 0 aggiunge, 1 toglie.
        b[1] = f.is_empty() as u8;
        b[2..4].copy_from_slice(&(f.len() as u16).to_le_bytes());
        b.get_mut(4..n).ok_or(Error::Memory)?.copy_from_slice(f);
        self.card.h2c(id::PACKET, true, true, &b[..n])?;
        self.expect(500_000, |m, b| m == id::PACKET_DONE && b.first() == Some(&slot))
    }

    /// Rimette in piedi la scheda se è caduta.
    fn revive(&mut self) -> Result<(), Error> {
        if !self.card.dead {
            return Ok(());
        }
        self.stop();
        self.boot().inspect_err(|_| self.stop())
    }

    /// Reti intorno, la più forte prima (tre o quattro secondi). Un collegamento in corso resta, ma
    /// intanto non passa dati.
    pub fn scan(&mut self) -> Result<Scan<NETS>, Error> {
        if self.card.dead {
            self.join = None;
            self.revive()?;
        }
        (self.nets, self.fresh, self.scan_done) = (Some(Scan::default()), None, false);
        let r = self.sweep();
        if let Some((_, b)) = self.fresh.take() {
            self.add(b);
        }
        let nets = self.nets.take().unwrap_or_default();
        // Si torna sul canale di prima, coi filtri di prima.
        let back = self.channel;
        self.card.io.filter(FILTER);
        r.and_then(|_| self.tune(back))?;
        let now = self.card.io.hw.now_us();
        if let Some(j) = &mut self.join {
            j.heard = now;
        }
        let out = nets.clone();
        self.last = Some((now, nets));
        Ok(out)
    }

    fn sweep(&mut self) -> Result<(), Error> {
        self.calibrate(false)?;
        let mut f = [0u8; 256];
        let n = wlan::probe_request(&mut f, self.efuse.mac, &[], 0).ok_or(Error::Memory)?;
        self.stored(0, &f[..n])?;
        let mut b = [0u8; 4 + 28 * 38];
        let mut n = 0;
        // A 2.4 GHz si chiede sui canali permessi ovunque; sugli altri, e a 5 GHz, si ascolta.
        for ch in (1..=13).chain((36..=64).step_by(4)).chain((100..=144).step_by(4)).chain((149..=165).step_by(4)) {
            let e = &mut b[4 + 28 * n..][..28];
            let ask = ch <= 11;
            e[..4].copy_from_slice(&[if ask { 45 } else { 105 }, 0, ch, ch]);
            // Avvisi di ogni passo; una sonda pronta; dati fermi; banda.
            e[4] = 0xf8;
            e[5] = 0x20 | if ask { 0x11 } else { 0 } | if ch > 14 { 0x40 } else { 0 };
            e[6] = 0xff;
            n += 1;
        }
        (b[0], b[1]) = (n as u8, 7);
        self.command(id::SCAN_LIST, &b[..4 + 28 * n])?;
        self.card.io.filter(FILTER_SCAN);
        let mut b = [0u8; 28];
        (b[2], b[4]) = (0x10, 1);
        self.command(id::SCAN, &b)?;
        let end = self.card.io.hw.now_us() + 15_000_000;
        while !self.scan_done {
            if self.card.dead {
                return Err(Error::Dead);
            }
            if self.card.io.hw.now_us() > end {
                self.card.dead = true;
                return Err(Error::Timeout);
            }
            if let Some(p) = self.card.poll() {
                self.sort(p);
            }
        }
        self.stored(0, &[])
    }

    /// Si collega a `ssid` (`password` vuota se aperta). `rnd`: byte casuali per le chiavi.
    /// Alla fine la rete è pronta per i dati, o la scheda è libera per un altro tentativo.
    pub fn connect(&mut self, ssid: &[u8], password: &[u8], rnd: [u8; 96]) -> Result<Bss, Error> {
        self.leave();
        self.revive()?;
        let now = self.card.io.hw.now_us();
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

    /// Lascia la rete avvisando l'AP.
    pub fn leave(&mut self) {
        let Some(j) = &self.join else { return };
        let (bssid, numbered) = (j.bss.bssid, j.numbered);
        if !self.card.dead {
            let mut f = [0u8; 26];
            let n = wlan::deauth(&mut f, self.efuse.mac, bssid, 0);
            // Con le trame di gestione protette l'AP ignora un addio in chiaro.
            let protect = j.tk.is_some() && j.bss.security == Security::Wpa3;
            if numbered {
                self.manage(&f[..n], protect);
            }
            let end = self.card.io.hw.now_us() + 100_000;
            while self.card.pending(Ch::Mgmt) > 0 && self.card.io.hw.now_us() < end {}
            let _ = self.unlink();
        }
        self.join = None;
        self.stashed = [None; STASH];
        self.ba = BlockAck::default();
        self.windows = [None; 2];
    }

    /// Riporta la scheda a stazione senza rete.
    fn unlink(&mut self) -> Result<(), Error> {
        for i in 0..self.windows.len() {
            if self.windows[i].take().is_some() {
                self.window(i, None)?;
            }
        }
        self.card.h2c(id::JOIN, false, true, &[0, 1, 0, 4])?;
        self.address(None, None)?;
        self.control(None, Plan::default())?;
        self.access(false)?;
        self.card.io.port(false, 100);
        // Le attese su invito erano di quella rete.
        self.card.io.w16(0xc370, 0);
        Ok(())
    }

    fn join(&mut self, bss: Bss, password: &[u8], rnd: [u8; 96]) -> Result<(), Error> {
        let (mut link, first) = Link::start(bss, self.efuse.mac, password, rnd, &mut self.out).map_err(Error::Join)?;
        let model = self.model();
        let mut at = Chan::narrow(bss.channel);
        let mut plan = Plan::default();
        // Il più largo che l'AP, la scheda e i limiti di potenza del paese permettono.
        for width in [80, 40, 20] {
            plan = bss.air.plan(&caps(model, bss.channel), bss.channel, width);
            if plan.mode != Mode::Legacy {
                at = Chan { ch: bss.channel, center: plan.center, width: plan.width };
            }
            if self.power.allows(at) {
                break;
            }
        }
        link.fast(plan, caps(model, bss.channel));
        let heard = self.card.io.hw.now_us();
        self.join = Some(Join {
            link,
            bss,
            plan,
            numbered: false,
            tk: None,
            gtk: [None; 4],
            pn: [0; PNS],
            sent: 0,
            turn: 0,
            groups: Groups::Off(0),
            heard,
            up: false,
        });
        self.tune(at)?;
        self.address(Some((bss.bssid, 0)), plan.he)?;
        self.calibrate(true)?;

        let Step::Send(n) = first else { return Err(Error::Join(Fail::Unsupported)) };
        let mut last = n;
        self.answer(n, true);
        let start = self.card.io.hw.now_us();
        let mut again = start + 500_000;
        loop {
            let now = self.card.io.hw.now_us();
            if self.card.dead {
                return Err(Error::Dead);
            }
            if now > start + JOIN_US {
                return Err(Error::Timeout);
            }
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

    /// Dopo la risposta di associazione: numero dell'AP, velocità, orologio della rete.
    fn associate(&mut self) -> Result<(), Error> {
        let Some(j) = &mut self.join else { return Ok(()) };
        let (bss, plan, aid) = (j.bss, j.plan, j.link.bss().1);
        if aid == 0 || j.numbered {
            return Ok(());
        }
        j.numbered = true;
        let five = bss.channel > 14;
        self.access(true)?;
        self.control(Some(five), plan)?;
        self.card.h2c(id::JOIN, false, true, &[0, (plan.he.is_some() as u8) << 4, 0, 6])?;
        self.address(Some((bss.bssid, aid)), plan.he)?;
        // Il firmware sceglie fra CCK e OFDM a 2.4 GHz, solo OFDM a 5.
        let mut b = [0u8; 16];
        b[..4].copy_from_slice(&[if five { 4 } else { 6 }, 0, 0x14, 0]);
        let mut rates = if five { 0xff0u64 } else { 0xfff };
        if plan.mode != Mode::Legacy {
            let bw = (plan.width / 40) as u32;
            b[0] |= match plan.mode { Mode::He => 32, Mode::Vht => 16, _ => 8 } | (bw as u8) << 6;
            b[2] |= (plan.short_gi >> bw & 1) << 5 | (plan.ldpc as u8) << 6 | (plan.stbc as u8) << 7;
            b[3] = plan.streams() - 1;
            if let Some(h) = &plan.he {
                b[2] |= h.dcm() as u8 | (h.far as u8) << 1;
                // Sempre 0,8 µs fra i simboli.
                b[13] = 0x38;
            }
            // Delle velocità vecchie restano le più basse, come ripiego: 1 e 5,5 Mbit/s CCK, 6 OFDM.
            self.card.io.mask8(0xc612, 0xff, WINDOW as u8 - 1);
            rates = rates & 0x15 | (plan.mcs[0] as u64) << 12 | (plan.mcs[1] as u64) << 24;
        }
        b[4..12].copy_from_slice(&rates.to_le_bytes());
        self.card.h2c(id::RATES, false, false, &b)?;
        self.card.io.port(true, 100);
        self.invited(plan.he, aid, five);
        self.card.io.filter(FILTER);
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
        if b[0] == 0xd0 && j.plan.mode != Mode::Legacy && b[4..10] == self.efuse.mac && b[10..16] == j.bss.bssid {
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
                if let Some(j) = &mut self.join {
                    // Una chiave già installata non si rimette: azzererebbe i contatori (KRACK).
                    if tk.is_some() && tk != j.tk {
                        (j.tk, j.sent) = (tk, 0);
                        j.pn[..PN_GROUP as usize].fill(0);
                        // Quello che è arrivato con la chiave di prima porta numeri che non valgono più.
                        self.ba.drop_held();
                        for f in self.stashed.iter_mut().flatten().filter(|f| f.secure && f.key < PN_GROUP) {
                            (f.turn, f.pn) = (None, 0);
                        }
                    }
                }
                if let Some(g) = gtk {
                    self.group(g);
                }
                Ok(None)
            }
            Step::Group { send, gtk } => {
                self.answer(send, !f.secure);
                self.group(gtk);
                Ok(None)
            }
            Step::Down(e) => Err(Error::Join(e)),
        }
    }

    fn group(&mut self, g: Gtk) {
        let i = g.id as usize & 3;
        if let Some(j) = &mut self.join {
            if j.gtk[i] != Some(g.key) {
                (j.gtk[i], j.pn[PN_GROUP as usize + i]) = (Some(g.key), g.rsc);
            }
        }
    }

    /// L'AP vuole mandare trame a gruppi, o smette; o risponde sulle nostre.
    fn groups(&mut self, a: Ask, secure: bool) -> Result<(), Error> {
        let Some(j) = &mut self.join else { return Ok(()) };
        let (tid, open) = match a {
            Ask::Open { tid, first, token, params } => (tid, Some((first, token, params))),
            Ask::Close { tid } => (tid, None),
            Ask::Granted { tid: 0, token, window, .. } => {
                let window = window.min(WINDOW);
                if let Groups::Asked { tries, .. } = j.groups {
                    if token == tries {
                        j.groups = if window > 1 { Groups::On(window) } else { Groups::Off(ASKS) };
                        self.card.io.mask8(0xc612, 0xff, window.max(1) as u8 - 1);
                    }
                }
                return Ok(());
            }
            Ask::Stop { tid: 0 } => {
                j.groups = Groups::Off(ASKS);
                return Ok(());
            }
            _ => return Ok(()),
        };
        let bssid = j.bss.bssid;
        if let Some(i) = self.windows.iter().position(|w| *w == Some(tid)) {
            self.windows[i] = None;
            self.ba.close(tid);
            self.window(i, None)?;
        }
        let Some((first, token, params)) = open else { return Ok(()) };
        let free = self.windows.iter().position(|w| w.is_none());
        let granted = self.ba.grant(tid, params).filter(|_| free.is_some());
        if let (Some(i), Some(_)) = (free, granted) {
            self.window(i, Some((tid, first)))?;
            self.windows[i] = Some(tid);
            self.ba.open(tid, first);
        }
        self.action(bssid, BlockAck::answer(token, params, granted), secure);
        Ok(())
    }

    /// Monta (o smonta) nella scheda la finestra `i`: conferma da sola le trame dei gruppi.
    fn window(&mut self, i: usize, w: Option<(u8, u16)>) -> Result<(), Error> {
        let mut b = [0u8; 8];
        let w = w.map_or(0, |(tid, first)| 3 | (tid as u32) << 4 | (first as u32) << 20);
        b[..4].copy_from_slice(&(w | (i as u32) << 2).to_le_bytes());
        self.card.h2c(id::WINDOWS, false, true, &b)
    }

    /// Trama di azione per l'AP.
    fn action(&mut self, bssid: Mac, body: [u8; 9], secure: bool) {
        let mut f = [0u8; 33];
        f[0] = 0xd0;
        f[4..10].copy_from_slice(&bssid);
        f[10..16].copy_from_slice(&self.efuse.mac);
        f[16..22].copy_from_slice(&bssid);
        f[24..].copy_from_slice(&body);
        self.manage(&f, secure);
    }

    /// Le trame normali possono andare a gruppi? Se no, e si può, lo si chiede all'AP.
    fn grouping(&mut self) -> Option<(u8, u8)> {
        let now = self.card.io.hw.now_us();
        let j = self.join.as_mut()?;
        let tries = match j.groups {
            Groups::On(n) => return Some((n.min(WINDOW) as u8 - 1, j.plan.spacing)),
            Groups::Asked { since, .. } if now < since + ASK_US => return None,
            Groups::Asked { tries, .. } | Groups::Off(tries) => tries,
        };
        if tries >= ASKS {
            j.groups = Groups::Off(ASKS);
            return None;
        }
        j.groups = Groups::Asked { tries: tries + 1, since: now };
        let (bssid, first) = (j.bss.bssid, j.turn);
        let protect = j.tk.is_some() && j.bss.security == Security::Wpa3;
        self.action(bssid, ht::request(tries + 1, 0, first, WINDOW, false), protect);
        None
    }

    /// Manda i primi `n` byte di `out`: gestione, o un EAPOL sulla coda dati.
    fn answer(&mut self, n: usize, clear: bool) {
        let out = self.out;
        if out[0] & 0x0c == 0 {
            self.manage(&out[..n], false);
        } else {
            let slow = Way { rate: Some(self.lowest()), ..Way::default() };
            self.transmit(Ch::Data, &out[..n], &[], !clear, slow);
        }
    }

    /// La velocità più bassa della banda: 1 Mbit/s CCK o 6 OFDM.
    fn lowest(&self) -> u16 {
        if self.channel.five() { 4 } else { 0 }
    }

    fn manage(&mut self, f: &[u8], protect: bool) {
        let slow = Way { rate: Some(self.lowest()), ..Way::default() };
        self.transmit(Ch::Mgmt, f, &[], protect, slow);
    }

    /// Trama con i 24 byte d'intestazione in testa a `f`, poi `more`. Falso: coda piena.
    fn transmit(&mut self, ch: Ch, f: &[u8], more: &[u8], protect: bool, how: Way) -> bool {
        let mut b = [0u8; 1700];
        // Il campo di priorità resta 0: traffico normale.
        let at = 24 + if how.qos { 2 } else { 0 } + if protect { ccmp::HDR } else { 0 };
        let seq = match &self.join {
            Some(j) if how.qos => j.turn,
            _ => self.seq,
        };
        let mut n = at + f.len() - 24 + more.len();
        if n + ccmp::MIC > b.len() {
            return false;
        }
        b[..24].copy_from_slice(&f[..24]);
        b[22..24].copy_from_slice(&(seq << 4).to_le_bytes());
        b[at..at + f.len() - 24].copy_from_slice(&f[24..]);
        b[n - more.len()..n].copy_from_slice(more);
        if protect {
            let Some((j, tk)) = self.join.as_mut().and_then(|j| j.tk.map(|k| (j, k))) else { return false };
            // Il numero si consuma anche se la coda è piena: mai due volte lo stesso.
            j.sent += 1;
            let Ok(len) = ccmp::encrypt(&tk, 0, j.sent, &mut b, n) else { return false };
            n = len;
        }
        let ok = self.card.send(ch, &[&b[..n]], seq, how);
        if ok {
            match &mut self.join {
                Some(j) if how.qos => j.turn = (seq + 1) & 0xfff,
                _ => self.seq = (seq + 1) & 0xfff,
            }
        }
        ok
    }
}

/// Segnale senza misura: sta in fondo all'elenco.
const UNKNOWN: i8 = -110;

/// Forza del segnale in dBm dal rapporto della banda base (`b`: informazioni del controllore, poi
/// quelle della banda base).
fn level(b: &[u8]) -> Option<i8> {
    let w = |i: usize| Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?));
    let (w0, w1) = (w(0)?, w(4)?);
    let users = (w0 & 0xf) as usize;
    let at = 8 + users.next_multiple_of(2) * 4 + if w0 >> 29 & 1 != 0 { 96 } else { 0 } + (w1 >> 16 & 0xff) as usize * 8;
    let raw = w(at)? >> 24;
    // Mezzi dB sopra -110 dBm.
    (raw != 0).then_some((raw as i32 / 2 - 110) as i8)
}

impl<H: Hw> haiku_nicdrv::Nic for Rtw<'_, H> {
    fn name(&self) -> &'static str {
        "wifi"
    }
    fn mac(&self) -> Mac {
        self.efuse.mac
    }
    /// Frame Ethernet verso l'AP, cifrato qui se la rete lo è.
    fn send(&mut self, e: &[u8]) -> bool {
        let Some(j) = self.join.as_ref().filter(|j| j.up) else { return false };
        if !(14..=haiku_nicdrv::FRAME_MAX).contains(&e.len()) {
            return false;
        }
        let (secure, plan) = (j.tk.is_some(), j.plan);
        let mut h = [0u8; 32];
        let mut how = Way { lowest: self.lowest(), ..Way::default() };
        h[0] = 0x08;
        h[1] = 0x01;
        h[4..10].copy_from_slice(&j.bss.bssid);
        h[10..16].copy_from_slice(&self.efuse.mac);
        h[16..22].copy_from_slice(&e[..6]);
        h[24..30].copy_from_slice(&SNAP);
        h[30..32].copy_from_slice(&e[12..14]);
        if plan.mode != Mode::Legacy {
            h[0] = 0x88;
            (how.qos, how.ldpc, how.stbc) = (true, plan.ldpc, plan.stbc);
            how.group = self.grouping();
        }
        self.transmit(Ch::Data, &h, &e[14..], secure, how)
    }
    fn recv(&mut self, out: &mut [u8]) -> Option<usize> {
        loop {
            self.join.as_ref()?;
            let Some(f) = self.next_frame() else {
                let now = self.card.io.hw.now_us();
                if self.card.dead || self.join.as_ref().is_some_and(|j| now > j.heard + LOST_US) {
                    self.leave();
                } else if now - self.dpk.last > dpk::TRACK_US {
                    self.dpk.last = now;
                    self.card.io.dpk_track(&mut self.dpk, self.channel.five());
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
            let own = self.efuse.mac;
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

impl<H: Hw> Rtw<'_, Cage<H>> {
    /// La corazza della scheda, per il supervisore.
    pub fn cage(&mut self) -> &mut Cage<H> {
        &mut self.card.io.hw
    }
}
