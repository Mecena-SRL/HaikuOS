//! Scheda RTL8852BE finta: registri, memoria di fabbrica, radio, anelli e firmware, con due access
//! point dietro. Risponde come quella usata per registrare il driver di Linux, così le scritture
//! dei due si possono confrontare una per una.
#![allow(dead_code)]
use haiku_nicdrv::{Hw, W};
use haiku_rtw89::Model;
use haiku_wifi::ccmp;
use haiku_wifi::sae::{self, Sae};
use haiku_wifi::wpa::{self, ap, Akm, Gtk, Igtk};
use std::collections::VecDeque;

pub const OWN: [u8; 6] = [0x02, 0xe0, 0x4c, 0x88, 0x52, 0xbe];
pub const BASE: u64 = 0x0140_0000;
pub const FIRMWARE: &[u8] = include_bytes!("../../../firmware/rtw89/rtw8852b_fw-2.bin");
pub const FIRMWARE_BT: &[u8] = include_bytes!("../../../firmware/rtw89/rtw8852bt_fw.bin");
pub const FIRMWARE_S: &[u8] = include_bytes!("../../../firmware/rtw89/rtw8851b_fw-1.bin");

/// Un access point, aperto se la password è vuota.
pub struct Ap {
    pub ssid: &'static [u8],
    pub bssid: [u8; 6],
    pub channel: u8,
    pub password: &'static [u8],
    pub gtk: Gtk,
    pub ptk: Option<wpa::Ptk>,
    pub wpa3: bool,
    pub sae: Option<Sae>,
    pub pmk: [u8; 32],
    /// Quante volte ripetere il messaggio 3.
    pub repeat_m3: u32,
    pub mute: bool,
    /// Elementi 802.11n/ac e priorità, nel beacon e nella risposta di associazione.
    pub fast: Vec<u8>,
    /// Trame al massimo nei gruppi che accetta; 0: rifiuta, `None`: tace.
    pub window: Option<u16>,
    pub authed: bool,
    /// Trame per lui, decifrate.
    pub got: Vec<Vec<u8>>,
    /// Numeri di pacchetto visti e usati.
    pub seen: u64,
    pub pn: u64,
    pub pn_group: u64,
}

impl Ap {
    fn new(ssid: &'static [u8], last: u8, channel: u8) -> Ap {
        Ap {
            ssid,
            bssid: [2, 0xaa, 0xbb, 0xcc, 0, last],
            channel,
            password: b"",
            gtk: Gtk { id: 1, key: [0x77; 16], rsc: 0 },
            ptk: None,
            wpa3: false,
            sae: None,
            pmk: [0; 32],
            repeat_m3: 1,
            mute: false,
            fast: vec![],
            window: Some(64),
            authed: false,
            got: vec![],
            seen: 0,
            pn: 0,
            pn_group: 0,
        }
    }
    fn akm(&self) -> Akm {
        if self.wpa3 { Akm::Sae } else { Akm::Psk }
    }
}

const TX: [(u32, u32, u32); 7] = [
    (0x1058, 0x1024, 0x1110),
    (0x105c, 0x1026, 0x1118),
    (0x1060, 0x1028, 0x1120),
    (0x1064, 0x102a, 0x1128),
    (0x1078, 0x1034, 0x1150),
    (0x107c, 0x1036, 0x1158),
    (0x1080, 0x1038, 0x1160),
];
/// Bit che la scheda vera tiene alti e che il driver aspetta.
const STUCK: [(u32, u32); 21] = [
    (0x1c180, 4),
    (0x1c15c, 4),
    (0x1c164, 1 << 31),
    (0x1c140, 1 << 31),
    (0x1c080, 4),
    (0x1c05c, 4),
    (0x1c064, 1 << 31),
    (0x1c040, 1 << 31),
    (0x8d00, 3),
    (0x9100, 3),
    (0x9e10, 1 << 31),
    (0xdaf0, 1 << 29),
    (0x9804, 0x8000_0012),
    (0x981c, 1 << 31),
    (0x983c, 1 << 31),
    (0x1bff8, 0x55),
    (0x1c0d0, 8),
    (0x1c0c8, 8),
    (0x1c0fc, 1),
    (0x1c1fc, 1),
    (0x8a9c, 0x1be),
];

pub struct Fake {
    pub mem: Vec<u8>,
    pub dma: Vec<u8>,
    pub now: u64,
    /// Scritture del driver: larghezza, registro, valore.
    pub log: Vec<(u8, u32, u32)>,
    /// Comandi al firmware: categoria, classe, funzione, ricevuta, esito, contenuto.
    pub cmds: Vec<(u8, u8, u8, bool, bool, Vec<u8>)>,
    /// Trame spedite: anello, descrittore, contenuto.
    pub sent: Vec<(usize, Vec<u8>, Vec<u8>)>,
    pub efuse: Vec<u8>,
    pub model: Model,
    xtal: [u8; 256],
    mdio: [u16; 256],
    pub rf: [[u32; 256]; 2],
    /// Firmware: aspetta l'intestazione, byte mancanti, in funzione.
    head: bool,
    left: usize,
    pub alive: bool,
    pub image: Vec<u8>,
    tag: [u16; 2],
    air: u8,
    pub aps: Vec<Ap>,
    list: Vec<u8>,
    /// Avvisi e trame programmati: quando, cosa.
    later: VecDeque<(u64, Event)>,
    /// Guasti da provare.
    pub hold_tx: bool,
    /// La scheda non prende niente dagli anelli.
    pub stalled: bool,
    pub late_tag: u32,
    pub deaf: bool,
    pub bad_crc: bool,
    pub no_boot: bool,
    pub signal: u8,
    /// Prova di predistorsione: in corso, sul secondo percorso; che segnale torna
    /// (0 buono, 1 niente, 2 troppo forte e senza perdite, 3 troppo debole e schiacciato).
    test: (bool, usize),
    pub echo: u8,
}

enum Event {
    News(u8, u8),
    Beacon(u8),
}

fn le32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn le16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes(b[o..o + 2].try_into().unwrap())
}

/// Memoria di fabbrica: blocchi con i dati, poi le tarature sciolte.
pub fn efuse() -> Vec<u8> {
    let mut log = vec![0xffu8; 2048];
    for (at, b) in [
        (0x210, &[2u8, 3, 4, 0xfd, 0xfe, 1][..]),
        (0x216, &[5, 6, 0xfa, 0xfb, 2]),
        (0x222, &[1, 2, 3, 4, 5, 6, 7, 0xf9, 0xfa, 0xfb, 0xfc, 0xfd, 0xfe, 8]),
        (0x23a, &[5, 1, 0xff, 2, 0xfc, 3]),
        (0x240, &[1, 0xff, 3, 4, 0xf5]),
        (0x24c, &[0xf1, 2, 0xf3, 4, 5, 0xf6, 7, 8, 9, 0xfa, 0xb, 0xfc, 0xd, 0xe]),
        (0x2b8, &[0x7f, 0x3c]),
        (0x2c1, &[0x41, 0xff, 9]),
        (0x2ca, &[1, b'I', b'T']),
        (0x2d0, &[0x26, 0x28]),
        (0x2d4, &[0x12]),
        (0x2d6, &[0xe1]),
        (0x2d8, &[0x21]),
        (0x2da, &[0x0f]),
        (0x2dc, &[0x33]),
        (0x400, &OWN),
    ] {
        log[at..at + b.len()].copy_from_slice(b);
    }
    pack(&log)
}

pub fn pack(log: &[u8]) -> Vec<u8> {
    let mut phy = vec![0xffu8; 2048];
    let mut p = 4;
    for (b, blk) in log.chunks(8).enumerate() {
        let on = |i: usize| blk[2 * i..2 * i + 2] != [0xff, 0xff];
        if !(0..4).any(on) {
            continue;
        }
        let missing = (0..4).filter(|&i| !on(i)).fold(0u8, |a, i| a | 1 << i);
        phy[p] = 0x30 | (b >> 4) as u8;
        phy[p + 1] = (b as u8) << 4 | missing;
        p += 2;
        for i in (0..4).filter(|&i| on(i)) {
            phy[p..p + 2].copy_from_slice(&blk[2 * i..2 * i + 2]);
            p += 2;
        }
    }
    for j in 0..8 {
        phy[0x5d6 - j] = (j * 3) as u8;
        phy[0x5ab - j] = 0xf0 + j as u8;
    }
    for (a, v) in [
        (0x5df, 0x0b),
        (0x5dc, 0x0d),
        (0x5de, 0x67),
        (0x5db, 0x58),
        (0x5bb, 0x12),
        (0x5ba, 0x2e),
        (0x5b9, 0xf1),
        (0x5b8, 0x21),
        (0x590, 0x1f),
        (0x58f, 0x22),
        (0x58e, 0x31),
        (0x58d, 0x0f),
    ] {
        phy[a] = v;
    }
    phy
}

impl Fake {
    pub fn new() -> Fake {
        let mut f = Fake {
            mem: vec![0; 0x5_0000],
            dma: vec![0; haiku_rtw89::DMA_LEN],
            now: 0,
            log: vec![],
            cmds: vec![],
            sent: vec![],
            efuse: efuse(),
            model: Model::B,
            xtal: [0; 256],
            mdio: [0; 256],
            rf: [[0; 256]; 2],
            head: false,
            left: 0,
            alive: false,
            image: vec![],
            tag: [1; 2],
            air: 0,
            aps: vec![Ap::new(b"prova24", 1, 6), Ap::new(b"prova50", 5, 36)],
            list: vec![],
            later: VecDeque::new(),
            hold_tx: false,
            stalled: false,
            late_tag: 0,
            deaf: false,
            bad_crc: false,
            no_boot: false,
            signal: 110,
            test: (false, 0),
            echo: 0,
        };
        f.set(4, 1 << 17);
        f.set(0xf0, 1 << 12);
        f.set(8, 1 << 21);
        f.set(0xfc, 0x50);
        (f.xtal[0x63], f.xtal[0x41]) = (0x20, 1);
        f
    }

    pub fn get(&self, a: u32) -> u32 {
        le32(&self.mem, a as usize)
    }
    pub fn set(&mut self, a: u32, v: u32) {
        self.mem[a as usize..a as usize + 4].copy_from_slice(&v.to_le_bytes());
    }
    fn get16(&self, a: u32) -> usize {
        le16(&self.mem, a as usize) as usize
    }
    fn set16(&mut self, a: u32, v: usize) {
        self.mem[a as usize..a as usize + 2].copy_from_slice(&(v as u16).to_le_bytes());
    }
    fn off(&self, a: u32, n: usize) -> usize {
        let o = (a as u64).checked_sub(BASE).expect("indirizzo della zona DMA") as usize;
        assert!(o + n <= self.dma.len(), "dentro la zona DMA");
        o
    }

    /// Pacchetto verso il driver: anello 0 ricezione, 1 rapporti di trasmissione.
    pub fn rx(&mut self, q: usize, p: &[u8]) {
        let (index, count, base) = [(0x1050, 0x1020, 0x1100), (0x1054, 0x1022, 0x1108)][q];
        let (n, hw, sw) = (self.get16(count), self.get16(index + 2), self.get16(index));
        if n == 0 || self.get(0x1000) & 0x2000 == 0 || (hw + 1) % n == sw {
            return;
        }
        let bd = self.off(self.get(base), 8 * n) + 8 * hw;
        let (size, at) = (le16(&self.dma, bd) as usize, le32(&self.dma, bd + 4));
        assert!(p.len() + 4 <= size, "la scheda finta non spezza");
        let at = self.off(at, size);
        let info = 0xc000 | (p.len() + 4) as u32 | (self.tag[q] as u32) << 16;
        self.tag[q] = self.tag[q] % 0x1fff + 1;
        self.dma[at..at + 4].copy_from_slice(&info.to_le_bytes());
        self.dma[at + 4..at + 4 + p.len()].copy_from_slice(p);
        self.set16(index + 2, (hw + 1) % n);
    }

    pub fn news(&mut self, cat: u8, class: u8, func: u8, body: &[u8]) {
        let mut p = vec![0u8; 16];
        p[..4].copy_from_slice(&((body.len() + 8) as u32 | 10 << 24).to_le_bytes());
        p.extend([cat | class << 2, func, 0, 0]);
        p.extend(((body.len() + 8) as u32).to_le_bytes());
        p.extend(body);
        self.rx(0, &p);
    }

    /// Trama in aria, col suo rapporto.
    pub fn frame(&mut self, f: &[u8]) {
        self.air = (self.air + 1) & 7;
        let mine = f[4] & 1 == 0;
        let mut p = vec![0u8; 32];
        p[..4].copy_from_slice(&((f.len() + 4) as u32 | 1 << 31).to_le_bytes());
        p[4] = self.air << 4;
        p[12] = mine as u8 | if f[1] & 0x40 != 0 { 2 } else { 0 };
        p[13] = if self.bad_crc { 2 } else { 0 };
        p.extend(f);
        p.extend([0xc5; 4]);
        self.rx(0, &p);
        // Rapporto: informazioni del controllore per una stazione, poi la banda base.
        let mut p = vec![0u8; 16];
        p[..4].copy_from_slice(&(56u32 | 1 << 24 | 1 << 23).to_le_bytes());
        p[4] = self.air << 4;
        p.extend([1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]);
        p.extend([0x87, 5, 0, self.signal, 112, 108, 0, 0]);
        p.extend([0; 32]);
        self.rx(0, &p);
    }

    pub fn build(&self, i: usize, fc: [u8; 2], to: [u8; 6], from: [u8; 6], body: &[u8]) -> Vec<u8> {
        [&fc[..], &[0, 0], &to, &self.aps[i].bssid, &from, &[0x10, 0], body].concat()
    }

    fn beacon(&self, i: usize) -> Vec<u8> {
        let a = &self.aps[i];
        let mut b = self.now.to_le_bytes().to_vec();
        b.extend([100, 0, if a.password.is_empty() { 1 } else { 0x11 }, 0]);
        b.extend([0, a.ssid.len() as u8]);
        b.extend(a.ssid);
        if a.channel <= 14 {
            b.extend([3, 1, a.channel]);
        }
        if !a.password.is_empty() {
            b.extend(a.akm().rsn_ie());
        }
        b.extend(&a.fast);
        self.build(i, [0x80, 0], [0xff; 6], a.bssid, &b)
    }

    /// Dati dell'AP `i`, cifrati se ha una password.
    pub fn data(&mut self, i: usize, to: [u8; 6], from: [u8; 6], body: &[u8]) {
        let f = self.build(i, [0x08, 2], to, from, body);
        let f = self.seal(i, f);
        self.frame(&f);
    }

    /// Cifra una trama dell'AP col prossimo numero.
    pub fn seal(&mut self, i: usize, f: Vec<u8>) -> Vec<u8> {
        let a = &mut self.aps[i];
        let Some(p) = &a.ptk else { return f };
        let (key, id, pn) = if f[4] & 1 == 0 {
            a.pn += 1;
            (p.tk, 0, a.pn)
        } else {
            a.pn_group += 1;
            (a.gtk.key, a.gtk.id, a.pn_group)
        };
        seal(&key, id, pn, &f)
    }

    fn hear(&mut self, d: &[u8]) {
        let Some(i) = self.aps.iter().position(|a| a.bssid == d[4..10]) else { return };
        let mut f = d.to_vec();
        if f[1] & 0x40 != 0 {
            let tk = self.aps[i].ptk.as_ref().expect("cifrata senza chiavi").tk;
            let ((a, b), pn) = ccmp::decrypt(&tk, Some(self.aps[i].seen), &mut f).expect("trama cifrata male");
            self.aps[i].seen = pn;
            f = [&d[..a - 8], &f[a..b]].concat();
        }
        self.aps[i].got.push(f.clone());
        if self.aps[i].mute {
            return;
        }
        let bssid = self.aps[i].bssid;
        let e = |b: &[u8]| [&[0xaa, 0xaa, 3, 0, 0, 0, 0x88, 0x8e], b].concat();
        let mut m = [0u8; 256];
        match f[0] {
            0xb0 if self.aps[i].wpa3 => {
                let (seq, _, b) = sae::parse_auth(&f[24..]).unwrap();
                let mut c = [0u8; 98];
                let ap = &mut self.aps[i];
                if seq == 1 {
                    let mut a = Sae::new(sae::pwe_hnp(ap.password, bssid, OWN).unwrap(), bssid, OWN, false, [3; 32], [4; 32]).unwrap();
                    a.process_commit(b).unwrap();
                    a.commit(&[], &mut c).unwrap();
                    ap.sae = Some(a);
                } else {
                    ap.pmk = ap.sae.as_mut().unwrap().check_confirm(b).unwrap();
                    ap.authed = true;
                }
                let k = ap.sae.as_mut().unwrap().confirm();
                let body: &[u8] = if seq == 1 { &c } else { &k.unwrap() };
                let r = self.build(i, [0xb0, 0], OWN, bssid, &[&[3, 0, seq as u8, 0, 0, 0], body].concat());
                self.frame(&r);
            }
            0xb0 => {
                self.aps[i].authed = true;
                let r = self.build(i, [0xb0, 0], OWN, bssid, &[0, 0, 2, 0, 0, 0]);
                self.frame(&r);
            }
            0x00 => {
                assert!(self.aps[i].authed);
                let r = self.build(i, [0x10, 0], OWN, bssid, &[&[1, 0, 0, 0, 1, 0xc0][..], &self.aps[i].fast].concat());
                self.frame(&r);
                if !self.aps[i].password.is_empty() {
                    // Subito il messaggio 1, mentre il driver manda ancora comandi.
                    let k = ap::msg1_for(self.aps[i].akm(), &mut m, 1, &[0xa7; 32]);
                    let r = self.build(i, [0x08, 2], OWN, bssid, &e(&m[..k]));
                    self.frame(&r);
                }
            }
            0x08 if f[24..32] == [0xaa, 0xaa, 3, 0, 0, 0, 0x88, 0x8e] => {
                let ap = &mut self.aps[i];
                if ap.ptk.is_none() {
                    let nonce: [u8; 32] = f[32 + 17..32 + 49].try_into().unwrap();
                    let pmk = if ap.wpa3 { ap.pmk } else { wpa::pmk(ap.password, ap.ssid) };
                    let p = wpa::ptk_for(ap.akm(), &pmk, bssid, OWN, &[0xa7; 32], &nonce);
                    if ap::verify(&f[32..], &p).is_none() {
                        return; // password sbagliata: l'AP tace
                    }
                    ap.ptk = Some(p);
                }
                let p = ap.ptk.clone().unwrap();
                if ap.repeat_m3 > 0 {
                    ap.repeat_m3 -= 1;
                    let igtk = Igtk { id: 4, ipn: 7, key: [0x22; 16] };
                    let k = ap::msg3_igtk(&mut m, 5 - ap.repeat_m3 as u64, &[0xa7; 32], &p, &ap.gtk, ap.wpa3.then_some(&igtk));
                    let r = self.build(i, [0x08, 2], OWN, bssid, &e(&m[..k]));
                    self.frame(&r);
                }
            }
            // Vogliamo mandargli gruppi.
            0xd0 if f[24..26] == [3, 0] => {
                assert_eq!(d[1] & 0x40 != 0, self.aps[i].wpa3, "protetta solo con WPA3");
                if let Some(w) = self.aps[i].window {
                    let p = (2 | w << 6).to_le_bytes();
                    let r = self.build(i, [0xd0, 0], OWN, bssid, &[3, 1, f[26], if w == 0 { 37 } else { 0 }, 0, p[0], p[1], 0, 0]);
                    let r = if self.aps[i].wpa3 { self.seal(i, r) } else { r };
                    self.frame(&r);
                }
            }
            _ => {}
        }
    }

    fn command(&mut self, p: &[u8]) {
        let (h0, h1) = (le32(p, 0), le32(p, 4));
        let (cat, class, func, seq) = (p[0] & 3, p[0] >> 2, p[1], p[3]);
        assert_eq!(h1 as usize & 0x3fff, p.len(), "lunghezza del comando");
        let (receipt, done) = (h1 >> 14 & 1 != 0, h1 >> 15 & 1 != 0);
        let b = p[8..].to_vec();
        self.cmds.push((cat, class, func, receipt, done, b.clone()));
        if self.deaf {
            return;
        }
        if receipt {
            self.news(1, 0, 0, &(h0 & 0xffff | (seq as u32) << 16).to_le_bytes());
        }
        if done {
            self.news(1, 0, 1, &(h0 & 0xffff | (seq as u32) << 24).to_le_bytes());
        }
        match (cat, class, func) {
            (1, 9, 1) => self.news(1, 1, 2, &b[..4]),
            (1, 9, 22) => self.list.extend(b[4..].chunks(b[1] as usize * 4).map(|e| e[3])),
            (1, 9, 23) => {
                let mut t = self.now;
                for ch in std::mem::take(&mut self.list) {
                    for (dt, e) in [(100, Event::News(ch, 3)), (20_000, Event::Beacon(ch)), (25_000, Event::News(ch, 4))] {
                        t += dt;
                        self.later.push_back((t, e));
                    }
                }
                self.later.push_back((t + 100, Event::News(0, 5)));
            }
            _ => {}
        }
    }

    fn transmit(&mut self, q: usize, p: Vec<u8>) {
        let w0 = le32(&p, 0);
        if q == 6 {
            assert_eq!(w0 >> 16 & 0xf, 12, "canale dei comandi");
            assert_eq!(le32(&p, 8) as usize, p.len() - 24);
            assert_eq!(w0 >> 20 & 1 != 0, !self.alive, "segno di caricamento");
            let p = &p[24..];
            if self.alive {
                self.command(p);
            } else if self.head {
                assert_eq!(p[..2], [1 | 3 << 2, 0]);
                let h = &p[8..];
                assert_eq!(le32(h, 28) & 0xffff, 2020, "misura dei pezzi");
                let n = h[25] as usize;
                self.left = (0..n).map(|i| le32(h, 32 + 16 * i + 4)).map(|w| (w & 0xff_ffff) as usize + if w >> 28 & 1 != 0 { 8 } else { 0 }).sum();
                self.head = false;
                self.set(0x1e0, self.get(0x1e0) | 4);
            } else {
                assert!(p.len() <= self.left && (p.len() == 2020 || p.len() < 2020), "pezzi");
                self.image.extend(p);
                self.left -= p.len();
                if self.left == 0 && !self.no_boot {
                    self.alive = true;
                    self.set(0x1e0, self.get(0x1e0) | 7 << 5);
                }
            }
            return;
        }
        let seq = le16(&p, 48);
        assert_eq!(seq >> 15, 1);
        let len = le16(&p, 56) as usize;
        assert_eq!(le16(&p, 58), 0x8001);
        assert_eq!(le32(&p, 8) as usize & 0x3fff, len);
        let at = self.off(le32(&p, 60), len);
        let d = self.dma[at..at + len].to_vec();
        self.sent.push((q, p.clone(), d.clone()));
        self.hear(&d);
        let r = ((seq & 0x7fff) as u32) << 16 | (le32(&p, 8) >> 17 & 0x1f) << 8;
        if !self.hold_tx {
            self.report(r);
        }
    }

    /// Rapporto di fine trasmissione.
    pub fn report(&mut self, r: u32) {
        let mut b = vec![0u8; 16];
        b[..4].copy_from_slice(&(4u32 | 7 << 24).to_le_bytes());
        b.extend(r.to_le_bytes());
        self.rx(1, &b);
    }

    fn kick(&mut self, q: usize) {
        let (index, count, base) = TX[q];
        let n = self.get16(count);
        while !self.stalled && n > 0 && self.get16(index) != self.get16(index + 2) {
            let hw = self.get16(index + 2);
            let bd = self.off(self.get(base), 8 * n) + 8 * hw;
            assert_eq!(le16(&self.dma, bd + 2), 0x4000, "un pezzo solo, sotto i 4 GB");
            let len = le16(&self.dma, bd) as usize;
            let at = self.off(le32(&self.dma, bd + 4), len);
            let p = self.dma[at..at + len].to_vec();
            self.transmit(q, p);
            self.set16(index + 2, (hw + 1) % n);
        }
    }

    fn effects(&mut self, a: u32) {
        let w = a & !3;
        let v = self.get(w);
        match w {
            4 => self.set(4, v & !0x300 | 1 << 17),
            0x270 if v >> 31 != 0 => {
                let (r, d, m) = (v as u8 as usize, (v >> 8) as u8, (v >> 16) as u8);
                if v >> 24 & 3 == 0 {
                    self.xtal[r] = self.xtal[r] & !m | d & m;
                    self.set(w, v & !(1 << 31));
                } else {
                    self.set(w, v & !(1 << 31) & !0xff00 | (self.xtal[r] as u32) << 8);
                }
            }
            0x30 => {
                let x = (v >> 16 & 0x7ff) as usize;
                self.set(w, v & !0xffff | 1 << 29 | self.efuse[x] as u32);
            }
            0x8160 if self.mem[0x8160] != 0 && self.alive && !self.deaf => {
                self.mem[0x8160] = 0;
                assert_eq!(self.mem[0x8140], 5, "solo la pausa dei trasmettitori");
                self.set(0x8150, 0x204);
                self.mem[0x8164] = 1;
            }
            0x1000 => self.set(w, v & !0x1008),
            0x1014 => {
                for (i, ..) in TX {
                    self.set(i, 0);
                }
            }
            0x1018 => {
                self.set(0x1050, 0);
                self.set(0x1054, 0);
                self.tag = [1; 2];
            }
            0x10a0 | 0x10a4 if self.get16(0x10a0) & 0x300 != 0 => {
                let c = self.get16(0x10a0);
                let r = c & 0x1f | (c >> 12 & 3) << 5;
                if c & 0x100 != 0 {
                    self.mdio[r] = self.get16(0x10a4) as u16;
                } else {
                    self.set16(0x10a6, self.mdio[r] as usize);
                }
                self.set16(0x10a0, c & !0x300);
            }
            0x88 if v & 2 == 0 => {
                (self.alive, self.head) = (false, false);
                self.image.clear();
                self.set(0x1e0, self.get(0x1e0) & !0xe7);
            }
            0x88 if self.get(0x1e0) & 3 == 1 && !self.alive => {
                self.set(0x1e0, self.get(0x1e0) | 2);
                self.head = true;
            }
            0xce34 => self.set(w, v & !0x100),
            0xce3c => self.set(w, v & !3),
            0x1_8000 => self.test = (true, (v >> 5 & 1) as usize),
            0x1_8010 => self.test.0 = false,
            0x1_0370 => {
                let (p, r) = ((v >> 28 & 1) as usize, (v >> 20 & 0xff) as usize);
                let k = if v >> 31 != 0 { self.get(0x1_0374) & 0xf_ffff } else { 0xf_ffff };
                self.rf[p][r] = self.rf[p][r] & !k | v & k & 0xf_ffff;
                match r {
                    0xb7 => self.rf[p][r] &= !0x100,
                    0x1b | 0x1c => self.rf[p][0x1c] |= 8,
                    _ => {}
                }
            }
            0x1_0378 => {
                // La corrente dell'oscillatore è sempre pronta.
                let ready = if v & 0x1ff == 0xd0 { 1 << 16 } else { 0 };
                let r = self.rf[(v >> 8 & 1) as usize][v as usize & 0xff] | ready;
                self.set(0x1_174c, 1 << 26 | r);
            }
            _ => {}
        }
        if let Some(q) = TX.iter().position(|t| t.0 == a) {
            self.kick(q);
        }
    }

    /// Rapporto del motore di calibrazione; come cambia la perdita con la potenza, si può seguire.
    fn echo(&self) -> u32 {
        let (busy, p) = self.test;
        if busy {
            return 0x8000;
        }
        match self.get(0x1_80d4) >> 16 & 0x3f {
            0 if self.echo > 0 => [0x500_4012, 0x800_b412, 0x230_b412][self.echo as usize - 1],
            // Ampiezza: giusta solo con un certo guadagno di ricezione.
            0 => [0x580, [0x500, 0x200][p]][(self.rf[p][0] >> 5 & 0x1f == 0x11) as usize] << 16 | 0xb412,
            9 => 0x10_0fe0,
            6 if self.get(0x1_80bc) >> 14 & 1 == 0 => match self.get(0x1_80c0) >> 24 {
                0 => 0x200_0f00,
                _ if self.echo == 2 => 0x700_0000,
                _ => 0x1e0_0000,
            },
            6 if self.echo > 1 => [0, 0x80][self.echo as usize - 2],
            6 if self.model == Model::S => match self.get(0x1_56cc) >> 21 & 0x7f { 17.. => 7 << 4, 16 => 3 << 4, _ => 0 },
            6 => match self.get(0x1_e004 + ((p as u32) << 12)) & 0x3f { 0x38.. => 8 << 4, 0x36.. => 3 << 4, _ => 0 },
            _ => 0,
        }
    }

    fn tick(&mut self) {
        self.now += 1;
        while self.later.front().is_some_and(|e| e.0 <= self.now) {
            match self.later.pop_front().unwrap().1 {
                Event::News(ch, why) => {
                    let mut b = [0u8; 28];
                    (b[0], b[2]) = (ch, why);
                    self.news(1, 1, 9, &b);
                }
                Event::Beacon(ch) => {
                    for i in 0..self.aps.len() {
                        if self.aps[i].channel == ch {
                            let b = self.beacon(i);
                            self.frame(&b);
                        }
                    }
                }
            }
        }
    }
}

pub fn seal(key: &[u8; 16], id: u8, pn: u64, f: &[u8]) -> Vec<u8> {
    let head = if f[0] == 0x88 { 26 } else { 24 };
    let mut b = [&f[..head], &[0; 8], &f[head..], &[0; 8]].concat();
    let n = b.len() - 8;
    ccmp::encrypt(key, id, pn, &mut b, n).unwrap();
    b
}

impl Hw for Fake {
    fn read(&mut self, w: W, off: u32) -> u32 {
        // Pagine libere: la RTL8852BT ha più memoria.
        let pages = if off & !3 == 0x8a9c && self.model == Model::Bt { 0x3be } else { 0 };
        let stuck = match (self.model, off & !3) {
            // Le pagine di memoria sono divise in altro modo.
            (Model::S, 0x8a9c) => 0x1c0,
            (_, 0x1_80fc) => self.echo(),
            // Gruppo dei risultati che tocca alla potenza in uso.
            (_, 0x1_81fc) if self.get(0x1_81d4) >> 16 & 0x3f == 0x10 => 0x4000_0000,
            (_, a) => STUCK.iter().find(|s| s.0 == a).map_or(0, |s| s.1),
        };
        let v = self.get(off & !3) | pages | stuck;
        let v = v >> (8 * (off & 3));
        match w {
            W::B8 => v & 0xff,
            W::B16 => v & 0xffff,
            W::B32 => v,
        }
    }
    fn write(&mut self, w: W, off: u32, v: u32) {
        let n = w.bytes();
        assert_eq!(off % n, 0, "accesso allineato");
        self.log.push((n as u8, off, v));
        let a = off as usize;
        self.mem[a..a + n as usize].copy_from_slice(&v.to_le_bytes()[..n as usize]);
        self.effects(off);
    }
    fn dma_base(&self) -> u64 {
        BASE
    }
    fn dma_len(&self) -> usize {
        self.dma.len()
    }
    fn dma_read(&mut self, off: usize, out: &mut [u8]) {
        out.copy_from_slice(&self.dma[off..off + out.len()]);
        // L'indice arriva prima dell'intestazione: le prime letture vedono quella vecchia.
        if self.late_tag > 0 && out.len() == 4 {
            self.late_tag -= 1;
            out.fill(0);
        }
    }
    fn dma_write(&mut self, off: usize, data: &[u8]) {
        self.dma[off..off + data.len()].copy_from_slice(data);
    }
    fn now_us(&mut self) -> u64 {
        self.tick();
        self.now
    }
}
