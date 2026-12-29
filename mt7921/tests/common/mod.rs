//! Scheda MT7921, MT7922, MT7902 o MT7925 finta: registri, anelli e firmware, con un access point dietro.
//! Controlla quello che il driver scrive; la cifratura vera non c'è, solo i suoi segni.
#![allow(dead_code)]
use haiku_mt7921::regs::*;
use haiku_nicdrv::{Hw, W};
use haiku_wifi::sae::{self, Sae};
use haiku_wifi::wpa::{self, ap, Akm, Gtk, Igtk};
use std::collections::{HashMap, VecDeque};

pub const OWN: [u8; 6] = [0x02, 0x11, 0x22, 0x33, 0x44, 0x55];
pub const AP: [u8; 6] = [0x0a, 1, 2, 3, 4, 5];
pub const BASE: u64 = 0x0140_0000;
pub const SNAP: [u8; 6] = [0xaa, 0xaa, 3, 0, 0, 0];

pub struct Ap {
    pub ssid: &'static [u8],
    pub channel: u8,
    /// Password (WPA2); vuota: rete aperta.
    pub password: &'static [u8],
    pub gtk: Gtk,
    pub ptk: Option<wpa::Ptk>,
    pub wpa3: bool,
    pub sae: Option<Sae>,
    pub pmk: [u8; 32],
    /// Quante volte ripetere il messaggio 3.
    pub repeat_m3: u32,
    pub mute: bool,
    pub authed: bool,
    /// Trame arrivate, come 802.11 senza QoS.
    pub got: Vec<Vec<u8>>,
    /// Elementi 802.11n/ac/ax del beacon.
    pub fast: Vec<u8>,
    /// Risposta alle richieste di gruppi: esito e parametri.
    pub groups: Option<(u8, u16)>,
    /// Periodo dei beacon per chi dorme, numero che l'AP ci dà, segnale (2 per dB da -110).
    pub dtim: u8,
    pub aid: u8,
    pub level: u8,
}

#[derive(Clone, Copy, Default)]
struct Ring {
    base: usize,
    n: usize,
    cpu: usize,
    dma: usize,
}

/// Un comando arrivato: tipo (`K` normale, `U` unificato), numero, numero esteso, scrive o legge, corpo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Got {
    pub kind: char,
    pub cid: u8,
    pub ext: u8,
    pub set: u8,
    pub body: Vec<u8>,
}

pub struct Fake {
    pub chip: u32,
    pub regs: HashMap<u32, u32>,
    pub far: HashMap<u32, u32>,
    pub dma: Vec<u8>,
    pub now: u64,
    pub boots: u32,
    pub running: bool,
    /// Memoria caricata: indirizzo, modo, byte.
    pub loaded: Vec<(u32, u32, Vec<u8>)>,
    locked: bool,
    tx: [Ring; 3],
    rx: [Ring; 3],
    pub cmds: Vec<Got>,
    pub ap: Ap,
    /// Chiavi: riga, posto, chiave.
    pub keys: Vec<(u8, u8, [u8; 16])>,
    pub pn: u64,
    pub pn_group: u64,
    later: VecDeque<(u64, usize, Vec<u8>)>,
    pub associated: bool,
    /// Le trame dell'AP diventano Ethernet.
    pub translate: bool,
    next_beacon: u64,
    /// Radio sul canale (riservata o della rete), e numero della richiesta.
    pub tuned: u8,
    pub sn: u16,
    /// Anelli pieni: pacchetti persi.
    pub lost: usize,
    // Difetti da simulare.
    pub refuse: Option<u8>,
    pub no_start: bool,
    pub silent: bool,
    pub hold_tx: bool,
    pub held: Vec<u16>,
    /// Bit in più nei descrittori ricevuti.
    pub flaw: [u32; 5],
    /// Finestre aperte nella tabella del controllore: (verso, priorità, larghezza).
    pub windows: Vec<(u8, u8, u16)>,
    /// Ultimo d7 e d5 dei dati.
    pub last_tx: [u32; 8],
    /// Registri scritti, con gli indirizzi veri dietro la finestra mobile.
    pub trace: Vec<(u32, u32)>,
}

pub fn le16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
pub fn le32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}

fn fill(at: u32, n: usize) -> Vec<u8> {
    (0..n).map(|i| (i as u32 ^ at >> 8 ^ at) as u8).collect()
}

/// Correzione finta: due pezzi, cifrati in due modi.
pub fn patch() -> Vec<u8> {
    let mut f = vec![0u8; 96 + 128];
    f[44..48].copy_from_slice(&2u32.to_be_bytes());
    for (i, (addr, n, info)) in [(0x90_0000u32, 5000usize, 0x0200_0000u32), (0x1234_0000, 100, 0x0100_0001)].into_iter().enumerate() {
        let at = f.len() as u32;
        let s = 96 + i * 64;
        for (o, v) in [(0, 2), (4, at), (8, n as u32), (12, addr), (16, n as u32), (20, info)] {
            f[s + o..s + o + 4].copy_from_slice(&v.to_be_bytes());
        }
        f.extend(fill(addr, n));
    }
    f
}

/// Limiti di potenza come nel file dell'MT7925: tre tabelle, con le regole che puntano ai pezzi.
fn rules_new() -> Vec<u8> {
    let table = |idx: u8, kind: u8, rules: &[(&[u8; 2], u8)], parts: &[&[u8]]| {
        let first = 16 * parts.len() + 8 * rules.len();
        let mut d = vec![];
        let mut at = first;
        for (i, p) in parts.iter().enumerate() {
            d.extend([i as u8 + 1, 0, 0, 0]);
            d.extend((at as u32).to_le_bytes());
            d.extend((p.len() as u32).to_le_bytes());
            d.extend([0; 4]);
            at += p.len();
        }
        for (c, k) in rules {
            d.extend(*c);
            d.extend([b'0', b'D', *k, 0, 0, 0]);
        }
        d.extend(parts.concat());
        let mut t = vec![0u8; 16];
        t[..4].copy_from_slice(&(16 + d.len() as u32).to_le_bytes());
        (t[4], t[5], t[7], t[8]) = (idx, 2, kind, parts.len() as u8);
        t.extend(d);
        t
    };
    [
        table(0, 0, &[(b"00", 1)], &[&[2; 30]]),
        table(0, 1, &[(b"IT", 1), (b"00", 2), (b"00", 1)], &[&[1; 20], &[3; 31]]),
        table(1, 1, &[(b"00", 1)], &[&[4; 12]]),
        table(2, 1, &[(b"00", 1)], &[&[5; 12]]),
        // Pezzo che non esiste, e fuori dalla tabella.
        table(4, 1, &[(b"00", 9)], &[&[5; 12]]),
    ]
    .concat()
}

/// Programma finto: due pezzi, uno solo descritto (limiti di potenza), uno da cui si parte.
pub fn ram_for(chip: u32) -> Vec<u8> {
    let mut rules = vec![];
    let mut table = |idx: u8, kind: u8, list: &[(&[u8; 2], &[u8])]| {
        let mut t = vec![0u8; 16];
        (t[4], t[7]) = (idx, kind);
        for (c, d) in list {
            t.extend(*c);
            t.extend(b"0-");
            t.extend((d.len() as u16).to_le_bytes());
            t.extend(*d);
        }
        let n = t.len() as u32;
        t[..4].copy_from_slice(&n.to_le_bytes());
        rules.extend(t);
    };
    table(0, 0, &[(b"IT", &[1; 20]), (b"00", &[2; 30])]);
    table(0, 1, &[(b"00", &[3; 31])]);
    table(1, 0, &[(b"00", &[4; 12])]);
    table(3, 0, &[(b"00", &[5; 12])]);
    if chip == 0x7925 {
        rules = rules_new();
    }
    let parts: [(u32, Vec<u8>, u8, u8); 3] =
        [(0x91b000, fill(0x91b000, 9000), 0x31, 0), (0, rules, 0x40, 2), (0x2_0000, fill(0x2_0000, 4096), 0x01, 0)];
    let mut f: Vec<u8> = parts.iter().flat_map(|p| p.1.clone()).collect();
    for (addr, d, bits, kind) in &parts {
        let mut r = [0u8; 40];
        r[16..20].copy_from_slice(&addr.to_le_bytes());
        r[20..24].copy_from_slice(&(d.len() as u32).to_le_bytes());
        (r[24], r[25]) = (*bits, *kind);
        f.extend(r);
    }
    let mut t = [0u8; 36];
    t[2] = 3;
    t[17..20].copy_from_slice(b"1.0");
    f.extend(t);
    f
}

pub fn ram() -> Vec<u8> {
    ram_for(0x7922)
}

impl Ap {
    fn akm(&self) -> Akm {
        if self.wpa3 { Akm::Sae } else { Akm::Psk }
    }
}

const RX_AT: [u32; 3] = [RX_RING, RX_RING + 0x40, RX_RING + 0x20];

impl Fake {
    /// Code in uscita: l'MT7902 prende i comandi su un'altra.
    fn tx_at(&self) -> [u32; 3] {
        [TX_RING, TX_RING + 0x100, TX_RING + if self.small() { 0xf0 } else { 0x110 }]
    }
    /// Ha un solo anello di avvisi, il primo.
    fn small(&self) -> bool {
        matches!(self.chip, 0x7902 | 0x7925)
    }
    /// La generazione dopo: comandi, trame e registri diversi.
    pub fn new_kind(&self) -> bool {
        self.chip == 0x7925
    }
    /// Indirizzo interno visto dalla finestra mobile, se `off` ci cade.
    fn inner(&self, off: u32) -> Option<u32> {
        let (at, sel) = if self.new_kind() { (WINDOW_7925, WINDOW_SEL_7925) } else { (WINDOW, WINDOW_SEL) };
        if !(at..at + 0x1_0000).contains(&off) {
            return None;
        }
        let v = self.regs[&sel];
        Some(if self.new_kind() { v & 0xffff_0000 } else { v << 16 } | (off - at))
    }
    pub fn new(chip: u32) -> Fake {
        Fake {
            chip,
            regs: Default::default(),
            far: Default::default(),
            dma: vec![0xEE; haiku_mt7921::DMA_LEN],
            now: 0,
            boots: 0,
            running: false,
            loaded: vec![],
            locked: false,
            tx: Default::default(),
            rx: Default::default(),
            cmds: vec![],
            ap: Ap {
                ssid: b"Casa",
                channel: 36,
                password: b"una password",
                gtk: Gtk { id: 1, key: [0x77; 16], rsc: 0 },
                ptk: None,
                wpa3: false,
                sae: None,
                pmk: [0; 32],
                repeat_m3: 1,
                mute: false,
                authed: false,
                got: vec![],
                fast: vec![],
                groups: None,
                dtim: 3,
                aid: 5,
                level: 120,
            },
            keys: vec![],
            pn: 0,
            pn_group: 0,
            later: VecDeque::new(),
            associated: false,
            translate: false,
            next_beacon: 0,
            tuned: 0,
            sn: 0,
            lost: 0,
            refuse: None,
            no_start: false,
            silent: false,
            hold_tx: false,
            held: vec![],
            flaw: [0; 5],
            windows: vec![],
            last_tx: [0; 8],
            trace: vec![],
        }
    }

    fn off(&self, a: u32) -> usize {
        assert!(a as u64 >= BASE && (a as u64) < BASE + self.dma.len() as u64, "indirizzo {a:#x} fuori dalla zona");
        (a as u64 - BASE) as usize
    }

    /// Un pacchetto nell'anello `q` (0 avvisi d'avvio, 1 avvisi, 2 trame), diviso se non sta in un posto.
    pub fn put(&mut self, q: usize, p: &[u8]) {
        let q = if self.small() && q == 1 { 0 } else { q };
        let r = self.rx[q];
        let size = 2048;
        for (i, part) in p.chunks(size).enumerate() {
            let r = Ring { dma: (r.dma + i) % r.n, ..r };
            if r.dma == r.cpu {
                self.lost += 1;
                return;
            }
            let d = r.base + 16 * r.dma;
            assert_eq!(le32(&self.dma, d + 4), 2048 << 16, "posto ridato alla scheda");
            let at = self.off(le32(&self.dma, d));
            self.dma[at..at + part.len()].copy_from_slice(part);
            let last = (i + 1) * size >= p.len();
            self.dma[d + 4..d + 8].copy_from_slice(&((part.len() as u32) << 16 | (last as u32) << 30 | 1 << 31).to_le_bytes());
            self.rx[q].dma = (r.dma + 1) % r.n;
        }
    }

    /// Un avviso del firmware.
    pub fn event(&mut self, eid: u8, ext: u8, seq: u8, option: u8, body: &[u8]) {
        let p = self.packet(eid, ext, seq, option, body);
        self.put(self.running as usize, &p);
    }
    fn packet(&self, eid: u8, ext: u8, seq: u8, option: u8, body: &[u8]) -> Vec<u8> {
        let o = if self.new_kind() { 8 } else { 0 };
        let mut p = vec![0u8; 36 + o];
        let n = 36 + o + body.len();
        p[..4].copy_from_slice(&(7 << 27 | n as u32).to_le_bytes());
        p[24 + o..26 + o].copy_from_slice(&((n - 24 - o) as u16).to_le_bytes());
        (p[28 + o], p[29 + o], p[30 + o], p[32 + o]) = (eid, seq, option, ext);
        p.extend(body);
        p
    }

    /// Una trama 802.11 dall'aria; `key`: cifrata (posto, numero). `subs`: posizione in una trama che
    /// porta più pacchetti (0 da sola). Diventa Ethernet se lo si è chiesto ed è un dato.
    pub fn air_as(&mut self, f: &[u8], key: Option<(u8, u64)>, sub: u32) {
        let data = f[0] & 0x0c == 8;
        let qos = f[0] & 0x8c == 0x88;
        let head = if qos { 26 } else { 24 };
        if self.new_kind() {
            return self.air_new(f, key, sub);
        }
        let ether = self.translate && data && f[0] & 0x40 == 0 && f.len() >= head + 8 && f[head..head + 6] == SNAP && f[1] & 4 == 0;
        let mut d = [0u32; 6];
        d[1] = 1 << 14 | 1 << 13 | 1 << 15 | 1;
        d[3] = (self.ap.channel as u32) << 8;
        d[4] = sub;
        let mut groups = vec![];
        let mut h = [0u8; 16];
        h[..2].copy_from_slice(&f[..2]);
        h[8..10].copy_from_slice(&f[22..24]);
        if qos {
            h[10..12].copy_from_slice(&f[24..26]);
        }
        groups.extend(h);
        if let Some((k, pn)) = key {
            d[1] |= 1 << 11 | 4 << 16 | (k as u32) << 21;
            groups.extend(&pn.to_le_bytes()[..6]);
            groups.extend([0; 10]);
        }
        // Misure: una antenna a -50, l'altra a -60; poi il blocco lungo, dove vale quella di dentro.
        groups.extend([0, 0, 0, 0, 100, 90, 0, 0]);
        let mut long = [0u8; 72];
        long[24..28].copy_from_slice(&[self.ap.level, 100, 0, 0]);
        groups.extend(long);
        let mut body = vec![];
        if ether {
            d[2] |= 1 << 13 | 1 << 14;
            body.extend([0xDD; 2]);
            body.extend(&f[4..10]);
            body.extend(&f[16..22]);
            body.extend(&f[head + 6..]);
        } else {
            let mut m = f.to_vec();
            m[1] |= (key.is_some() as u8) << 6;
            if sub != 0 {
                m.splice(head..head, [0, 0]);
            }
            if head == 26 {
                d[2] |= 1 << 14;
                body.extend([0xDD; 2]);
            }
            body.extend(m);
        }
        for i in 1..5 {
            d[i] ^= self.flaw[i];
        }
        let n = 24 + groups.len() + body.len();
        d[0] = 2 << 27 | n as u32;
        let mut p: Vec<u8> = d.iter().flat_map(|w| w.to_le_bytes()).collect();
        p.extend(groups);
        p.extend(body);
        self.put(2, &p);
    }
    /// Lo stesso come lo consegna l'MT7925.
    fn air_new(&mut self, f: &[u8], key: Option<(u8, u64)>, sub: u32) {
        let qos = f[0] & 0x8c == 0x88;
        let head = if qos { 26 } else { 24 };
        let ether = self.translate && f[0] & 0x4c == 8 && f.len() >= head + 8 && f[head..head + 6] == SNAP && f[1] & 4 == 0;
        let mut d = [0u32; 8];
        // Intestazione originale, orologio, misure e misure lunghe.
        d[1] = 1 << 19 | 1 << 17 | 1 << 18 | 1 << 20 | 1;
        (d[3], d[4]) = ((self.ap.channel as u32) << 8, sub);
        let mut groups = vec![0u8; 16];
        groups[..2].copy_from_slice(&f[..2]);
        groups[8..10].copy_from_slice(&f[22..24]);
        if qos {
            groups[10..12].copy_from_slice(&f[24..26]);
        }
        if let Some((k, pn)) = key {
            d[1] |= 1 << 16 | (k as u32) << 21;
            d[2] |= 4 << 16;
            groups.extend(&pn.to_le_bytes()[..6]);
            groups.extend([0; 10]);
        }
        groups.extend([0; 16 + 12]);
        groups.extend([self.ap.level, 100, 0, 0]);
        groups.extend([0; 96]);
        let mut body = vec![];
        if ether {
            d[2] |= 1 << 7 | 1 << 13;
            body.extend([0xDD; 2]);
            body.extend(&f[4..10]);
            body.extend(&f[16..22]);
            body.extend(&f[head + 6..]);
        } else {
            let mut m = f.to_vec();
            m[1] |= (key.is_some() as u8) << 6;
            if sub != 0 {
                m.splice(head..head, [0, 0]);
            }
            if head == 26 {
                d[2] |= 1 << 13;
                body.extend([0xDD; 2]);
            }
            body.extend(m);
        }
        for i in 1..5 {
            d[i] ^= self.flaw[i];
        }
        let n = 32 + groups.len() + body.len();
        d[0] = 2 << 27 | n as u32;
        let mut p: Vec<u8> = d.iter().flat_map(|w| w.to_le_bytes()).collect();
        p.extend(groups);
        p.extend(body);
        self.put(2, &p);
    }
    pub fn air(&mut self, f: &[u8], key: Option<(u8, u64)>) {
        self.air_as(f, key, 0);
    }

    pub fn frame(&self, fc: [u8; 2], a1: [u8; 6], a3: [u8; 6], body: &[u8]) -> Vec<u8> {
        [&fc[..], &[0, 0], &a1, &AP, &a3, &[0x10, 0], body].concat()
    }

    fn beacon(&self) -> Vec<u8> {
        let mut b = self.now.to_le_bytes().to_vec();
        b.extend([100, 0, if self.ap.password.is_empty() { 1 } else { 0x11 }, 0]);
        b.extend([0, self.ap.ssid.len() as u8]);
        b.extend(self.ap.ssid);
        b.extend([5, 4, 1, self.ap.dtim, 0, 0]);
        if self.ap.channel <= 14 {
            b.extend([3, 1, self.ap.channel]);
        }
        if !self.ap.password.is_empty() {
            b.extend(self.ap.akm().rsn_ie());
        }
        b.extend(&self.ap.fast);
        self.frame([0x80, 0], [0xff; 6], AP, &b)
    }

    fn command(&mut self, c: Vec<u8>) {
        let (d0, d1) = (le32(&c, 0), le32(&c, 4));
        assert_eq!((d0, d1), (c.len() as u32 | 2 << 23 | 0x20 << 25, if self.new_kind() { 0x4000 } else { 0x8001_0000 }));
        assert_eq!(le16(&c, 32) as usize, c.len() - 32);
        assert_eq!(c[37], 0xa0);
        let seq = c[39];
        assert!((1..=15).contains(&seq));
        if c[35] == 0 && c[36] == 0 {
            assert!(self.running);
            let (cid, body) = (c[34], c[48..].to_vec());
            self.cmds.push(Got { kind: 'U', cid, ext: 0, set: 1, body: body.clone() });
            if self.new_kind() {
                return self.unified_new(cid, seq, c[43], &body);
            }
            assert_eq!(c[43], 7);
            return self.unified(cid, seq, &body);
        }
        assert_eq!(c[34..36], [0, 0x80]);
        let (cid, set, ext) = (c[36], c[38], c[41]);
        assert_eq!((c[43] != 0, ext != 0), (cid == 0xed, cid == 0xed));
        let b = c[64..].to_vec();
        self.cmds.push(Got { kind: 'K', cid, ext, set, body: b.clone() });
        let size = |n: usize| assert_eq!(b.len(), n, "comando {cid:#x}/{ext:#x}");
        if !self.running {
            assert_eq!(set, 3);
            let mut res = 0;
            match cid {
                4 => {
                    self.regs.insert(FW_STATE, 1);
                    return;
                }
                0x10 => {
                    res = match (b[0], self.locked) {
                        (1, false) => 2,
                        (1, true) => 1,
                        _ => 3,
                    }
                }
                1 | 5 => {
                    let addr = le32(&b, 0);
                    assert_eq!(cid == 5, addr == 0x90_0000);
                    self.loaded.push((addr, le32(&b, 8), vec![]));
                }
                7 => self.locked = true,
                2 => {
                    assert_eq!((le32(&b, 0), le32(&b, 4)), (1, 0x91b000));
                    self.event(2, 0, seq, 0, &[]);
                    if !self.no_start {
                        self.regs.insert(FW_STATE, 3);
                        (self.running, self.locked) = (true, false);
                        self.boots += 1;
                    }
                    return;
                }
                _ => panic!("comando {cid:#x} prima dell'avvio"),
            }
            return self.event(cid, res, seq, 0, &[]);
        }
        match (cid, ext) {
            (0x8a, 0) => {
                let mut r = vec![2, 0, 0, 0];
                r.extend([7, 0, 0, 0, 8, 0, 0, 0]);
                r.extend(OWN);
                r.extend([0, 0]);
                r.extend([8, 0, 0, 0, 12, 0, 0, 0, 1, 1, 1, 2, 2, 0, 1, 1, 1, 1, 0, 1]);
                self.event(0x8a, 0, seq, 0, &r);
            }
            (0xed, 1) => {
                assert_eq!((set, le32(&b, 0)), (0, 0x550));
                let mut r = vec![0x50, 5, 0, 0, 1, 0, 0, 0];
                r.extend([0; 16]);
                r[8 + 11] = (self.chip == 0x7922) as u8;
                self.event(0xed, 1, seq, 0, &r);
            }
            (0xed, 0x21 | 0x3e | 0x46 | 0x4e) => {
                // L'esito arriva dopo un po'.
                let p = self.packet(0xed, ext, seq, 0, &[0; 4]);
                self.later.push_back((self.now + 200, 1, p));
            }
            (0xed, 5) | (0x1b, 0) => size(4),
            (0xca, 0) => size(328),
            (0x5c, 0) => assert_eq!((le16(&b, 2) as usize, &b[8..10]), (b.len(), &b"00"[..])),
            (0x0f, 0) => size(12 + 39 * 8),
            (0x5d, 0) => size(44 + b[4] as usize * 162),
            (0x1d, 0) => size(44),
            (0xb0, 0) => size(72),
            (0x0a, 0) => size(68),
            (0x03, 0) => {
                size(1186);
                self.answers();
                self.later.push_back((self.now + 1000, 1, self.packet(0x0d, 0, 0, 0, &[b[0], 0, 0, 0])));
            }
            _ => panic!("comando sconosciuto {cid:#x}/{ext:#x}"),
        }
    }

    /// Le reti che si sentono: quella dell'AP e un'altra.
    fn answers(&mut self) {
        let f = self.beacon();
        self.air(&f, None);
        let mut other = f.clone();
        (other[10], other[16]) = (0x1a, 0x1a);
        other[38] = b'X';
        self.air(&other, None);
    }

    /// I comandi dell'MT7925.
    fn unified_new(&mut self, cid: u8, seq: u8, option: u8, b: &[u8]) {
        let mut t = vec![];
        let mut o = if matches!(cid, 3 | 0x15) { 8 } else { 4 };
        while o < b.len() {
            let n = le16(b, o + 2) as usize;
            t.push((le16(b, o), &b[o + 4..o + n]));
            o += n;
        }
        assert_eq!(o, b.len(), "campi interi");
        let size = |n: usize| assert_eq!((t.len(), t[0].1.len()), (1, n), "comando {cid:#x}");
        let first = t[0];
        match (cid, first.0) {
            (0x0e, 3) => {
                assert_eq!((option, b), (6, &[0, 0, 0, 0, 3, 0, 4, 0][..]));
                let mut r = vec![4, 0, 0, 0, 7, 0, 12, 0];
                r.extend(OWN);
                r.extend([0, 0, 8, 0, 20, 0, 1, 1, 1, 3, 2, 0, 1, 1, 1, 1, 3, 1, 0, 0, 0, 0]);
                return self.event(0x0e, 0, seq, 0, &r);
            }
            (0x0e, 2) => {
                size(328);
                assert_eq!((option, first.1[8 + le16(first.1, 4) as usize - 1]), (6, 0));
                return;
            }
            (0x2d, 1) => {
                size(24);
                assert_eq!((option, le32(first.1, 0)), (3, 0xa70));
                let mut r = vec![0, 0, 0, 0, 1, 0, 0x4c, 0, 0, 0, 0, 0, 0x70, 10, 0, 0, 1, 0, 0, 0, 0xf0, 0xfd];
                r.resize(80, 0);
                return self.event(0x2d, 0, seq, 0, &r);
            }
            _ => assert_eq!(option, 7),
        }
        match cid {
            0x2d => size(4),
            0x2c if first.0 == 3 => assert_eq!((t.len(), le16(first.1, 2) as usize + 76, &first.1[8..10]), (1, first.1.len(), &b"00"[..])),
            0x2c => size(44 + b[12] as usize * 450),
            0x15 => size(4 + 39 * 8),
            4 => assert_eq!((t.len(), b[2]), (4, 4)),
            8 => assert!(matches!((first.0, first.1.len()), (8, 8) | (12, 64))),
            1 => assert_eq!((t.len(), b[1], &first.1[2..8]), (1, 0xff, &OWN[..])),
            0x16 => {
                assert!(b[0] & 0x80 != 0 && t.iter().map(|x| x.0).eq([1, 10, 11, 12, 14, 13, 13]));
                self.answers();
                let done = self.packet(0x0e, 0, 0, 6, &[0, 0, 0, 0, 0, 0, 12, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
                let info = self.packet(0x0e, 0, 0, 6, &[0, 0, 0, 0, 2, 0, 8, 0, 0, 0, 0, 0]);
                self.later.push_back((self.now + 500, 1, info));
                self.later.push_back((self.now + 1000, 1, done));
            }
            2 => {
                assert!(b[2] == 0 || b[2] as usize == t.len());
                for (tag, v) in &t {
                    match tag {
                        0 => {
                            self.associated = v[8] == 0;
                            assert!(!self.associated || v[10..16] == AP && v[3] == 0, "radio detta dal firmware");
                        }
                        2 => {
                            assert_eq!((v[0], v[8]), (self.ap.channel, 1 + (v[0] > 14) as u8));
                            self.tuned = v[0];
                        }
                        16 => assert!(matches!(v[..3], [0, 1, 0] | [7, 6, 4])),
                        26 => assert_eq!(v[2..8], OWN),
                        4 | 5 | 11 | 15 | 22 | 23 | 27 => {}
                        _ => panic!("campo {tag} della rete"),
                    }
                }
            }
            3 => {
                assert_eq!(b[2] as usize, t.len());
                assert!(matches!((b[1], b[5]), (1, 0) | (19, 14)));
                for (tag, v) in &t {
                    match tag {
                        0 => assert_eq!(v[8..14], AP),
                        6 => {
                            let w = (v[1], v[0], le16(v, 6));
                            assert_eq!((v.len(), v[3]), (12, if w.2 > 0 { 1 << v[0] } else { 0 }));
                            self.windows.retain(|x| (x.0, x.1) != (w.0, w.1));
                            if w.2 > 0 {
                                self.windows.push(w);
                            }
                        }
                        39 => {
                            let pair = (b[1] == 1) as u8;
                            assert_eq!((v.len(), &v[..4], &v[4..10]), (64, &[1, pair, pair, 0][..], &AP[..]));
                            assert_eq!(v[10..16], [0, 4, v[12], 16, b[1], 1]);
                            self.keys.push((b[1], v[12], v[16..32].try_into().unwrap()));
                        }
                        43 if b[1] == 1 => self.translate = v[2] == 0,
                        1 | 7 | 9 | 10 | 15 | 21 | 25 | 32 | 35 | 37 | 43 => {}
                        _ => panic!("campo {tag} della stazione"),
                    }
                }
            }
            0x27 => match b[4] {
                0 => {
                    self.tuned = b[10];
                    let r = [0, 0, 0, 0, 0, 0, 20, 0, 0, b[9], 0, b[10], 0, b[12], 0, b[10], 0, 0, 0, 0, 0xe8, 3, 0, 0];
                    self.later.push_back((self.now + 3000, 1, self.packet(0x27, 0, 0, 6, &r)));
                }
                _ if self.associated => {}
                _ => self.tuned = 0,
            },
            _ => panic!("comando {cid:#x}"),
        }
        let bad = self.refuse == Some(cid);
        self.event(1, 0, seq, 0, &[cid, 0, 0, 0, bad as u8, 0, 0, 0]);
    }

    fn unified(&mut self, cid: u8, seq: u8, b: &[u8]) {
        // Campi dopo l'intestazione: 4 byte, 8 per le stazioni.
        let head = if cid == 3 { 8 } else { 4 };
        let mut t = vec![];
        let mut o = head;
        while o < b.len() {
            let n = le16(b, o + 2) as usize;
            // La chiave dichiara meno di quello che manda.
            let n = if cid == 3 && b[o] == 17 { 80 } else { n };
            t.push((le16(b, o), &b[o + 4..o + n]));
            o += n;
        }
        assert_eq!(o, b.len(), "campi interi");
        match cid {
            1 => assert_eq!((t.len(), &t[0].1[2..8]), (1, &OWN[..])),
            2 => {
                for (tag, v) in &t {
                    match tag {
                        0 => {
                            self.associated = v[8] == 0;
                            assert!(!self.associated || v[10..16] == AP);
                        }
                        2 => {
                            assert_eq!(v[0], self.ap.channel);
                            self.tuned = v[0];
                        }
                        4 | 5 | 15 | 22 => {}
                        _ => panic!("campo {tag} della rete"),
                    }
                }
            }
            3 => {
                assert_eq!(b[2] as usize, t.len());
                assert!(matches!((b[1], b[5]), (1, 0) | (19, 14)));
                for (tag, v) in &t {
                    match tag {
                        0 => assert_eq!(v[8..14], AP),
                        6 => {
                            let w = (v[1], v[0], le16(v, 6));
                            assert_eq!(v[3], if w.2 > 0 { 1 << v[0] } else { 0 });
                            assert!(self.windows.contains(&w) || w.2 == 0, "prima il controllore");
                        }
                        13 => {
                            assert_eq!(v[0], b[1]);
                            let mut s = &v[8..];
                            let mut n = 0;
                            while !s.is_empty() {
                                let len = le16(s, 2) as usize;
                                let w = &s[4..len];
                                match s[0] {
                                    6 if b[1] == 1 => self.translate = w[2] == 0,
                                    8 => {
                                        self.windows.retain(|x| (x.0, x.1) != (w[1], w[0]));
                                        if le16(w, 8) > 0 {
                                            self.windows.push((w[1], w[0], le16(w, 8)));
                                        }
                                    }
                                    _ => {}
                                }
                                n += 1;
                                s = &s[len..];
                            }
                            assert_eq!(n, v[2]);
                        }
                        17 => {
                            assert_eq!(v[..8], [0, 1, 0, 0, 5, 36, v[6], 16]);
                            self.keys.push((b[1], v[6], v[8..24].try_into().unwrap()));
                        }
                        _ => {}
                    }
                }
            }
            0x27 => match b[4] {
                0 => {
                    self.tuned = b[10];
                    let band = 1 + (b[10] > 14) as u8;
                    assert_eq!((b[12], b[14]), (band, b[10]));
                    // Concessa dopo un po'.
                    let r = [0, 0, 0, 0, 0, 0, 20, 0, 0, b[9], 1, 0, 0, 0, 0, 0, 0, 0, 0, 0];
                    self.later.push_back((self.now + 3000, 1, self.packet(0x27, 0, 0, 4, &r)));
                }
                _ => {
                    if !self.associated {
                        self.tuned = 0;
                    }
                }
            },
            _ => panic!("comando unificato {cid:#x}"),
        }
        let bad = self.refuse == Some(cid);
        self.event(1, 0, seq, 0, &[cid, 0, 0, 0, bad as u8, 0, 0, 0]);
    }

    /// La scheda ha finito con la trama `k`.
    pub fn free(&mut self, k: &[u16]) {
        let mut p = vec![0u8; 8];
        p[2..4].copy_from_slice(&(k.len() as u16).to_le_bytes());
        p.extend((1u32 << 31 | 1 << 14).to_le_bytes());
        if self.new_kind() {
            // Com'è andata, poi due trame per parola.
            p.extend((1u32 << 30 | 5).to_le_bytes());
            for k in k.chunks(2) {
                p.extend((k[0] as u32 | (k.get(1).map_or(0x7fff, |k| *k as u32)) << 15).to_le_bytes());
            }
        } else {
            for k in k {
                p.extend(((*k as u32) << 16).to_le_bytes());
            }
        }
        let n = p.len() as u32;
        p[..2].copy_from_slice(&(n as u16).to_le_bytes());
        p[3] |= 6 << 3;
        self.put(2, &p);
    }

    /// Una trama mandata dal driver: la riceve l'AP.
    fn sent(&mut self, d: usize) {
        let w: [u32; 16] = std::array::from_fn(|i| le32(&self.dma, d + 4 * i));
        let len = (w[11] & 0xfff) as usize;
        assert_eq!((w[0] & 0xffff, w[11] >> 12), (len as u32 + 32, 8));
        assert_eq!((w[1] & 0x3ff, w[1] >> 31 | self.new_kind() as u32), (1, 1), "riga dell'AP");
        assert_eq!(w[8] >> 15 & 1, 1);
        let k = (w[8] & 0x7fff) as u16;
        assert!(!self.held.contains(&k), "buffer ancora in mano alla scheda");
        let at = self.off(w[10]);
        let b = self.dma[at..at + len].to_vec();
        self.last_tx = w[..8].try_into().unwrap();
        let secure = w[3] & 2 != 0;
        assert!(!secure || self.keys.iter().any(|k| k.0 == 1), "cifrata senza chiave");
        let f = if self.new_kind() {
            assert_eq!((w[5], w[7], w[3] & !(0x1000_0032)), (1, 0, 0x7800));
            if w[1] >> 14 & 3 == 0 {
                assert_eq!((w[0] >> 25, w[1], w[6]), (1, 0x0010_0001, 0x1c));
                assert!(self.translate && self.associated);
                assert_eq!(w[2], if self.ap.fast.is_empty() { 0x20 } else { 0x28 });
                // Come le altre dicono che si può riunire.
                self.last_tx[7] = (w[3] >> 5 & 1) << 10;
                [&[8, 1 | (secure as u8) << 6, 0, 0][..], &AP, &b[6..12], &b[..6], &[0, 0], &SNAP, &b[12..]].concat()
            } else {
                let mgmt = b[0] & 0xc == 0;
                let ask = b[0] == 0xd0 && b[24..26] == [3, 0];
                assert_eq!((w[0] >> 25, w[1]), (if mgmt { 16 } else { 1 }, 0x800c_8001 | if ask { 2 << 21 } else { 0 }));
                assert_eq!(w[6], 0x1c | if self.tuned > 14 { 0x12 } else { 0x0e } << 16);
                assert_eq!((w[2], w[3] >> 28), (b[0] as u32 >> 4 | (b[0] as u32 >> 2 & 3) << 4, 1));
                assert_ne!(self.tuned, 0, "radio non riservata");
                let mut b = b;
                assert_eq!(b[1] & 0x40, 0, "il segno della cifratura lo mette la scheda");
                b[1] |= (secure as u8) << 6;
                b
            }
        } else if w[1] >> 16 & 3 == 0 {
            // Ethernet.
            assert_eq!((w[0] >> 25, w[1]), (1, 0x8000_8001));
            assert!(self.translate && self.associated);
            let qos = w[2] & 0xf == 8;
            assert_eq!(qos, !self.ap.fast.is_empty());
            assert_eq!(w[7] & !(1 << 10), if qos { 0x28_0000 } else { 0x20_0000 });
            [&[8, 1 | (secure as u8) << 6, 0, 0][..], &AP, &b[6..12], &b[..6], &[0, 0], &SNAP, &b[12..]].concat()
        } else {
            let mgmt = b[0] & 0xc == 0;
            assert_eq!(w[0] >> 25, if mgmt && w[5] >> 14 & 1 == 0 { 16 } else if mgmt { 16 } else { 1 });
            assert_eq!((w[1] >> 11 & 0x1f, w[1] >> 16 & 3), (12, 2));
            assert_eq!(w[6], if self.tuned > 14 { 0x4b_0004 } else { 4 });
            assert_eq!((w[2] & 0xf, w[2] >> 4 & 3), (b[0] as u32 >> 4, b[0] as u32 >> 2 & 3));
            assert_ne!(self.tuned, 0, "radio non riservata");
            let mut b = b;
            assert_eq!(b[1] & 0x40, 0, "il segno della cifratura lo mette la scheda");
            b[1] |= (secure as u8) << 6;
            b
        };
        if self.hold_tx {
            self.held.push(k);
        } else {
            self.free(&[k]);
        }
        self.ap_receive(f);
    }

    fn ap_receive(&mut self, f: Vec<u8>) {
        self.ap.got.push(f.clone());
        if self.ap.mute {
            return;
        }
        let e = |b: &[u8]| [&SNAP[..], &[0x88, 0x8e], b].concat();
        let mut m = [0u8; 256];
        match f[0] {
            0xb0 if self.ap.wpa3 => {
                let (seq, _, b) = sae::parse_auth(&f[24..]).unwrap();
                let mut c = [0u8; 98];
                if seq == 1 {
                    let mut a = Sae::new(sae::pwe_hnp(self.ap.password, AP, OWN).unwrap(), AP, OWN, false, [3; 32], [4; 32]).unwrap();
                    a.process_commit(b).unwrap();
                    a.commit(&[], &mut c).unwrap();
                    self.ap.sae = Some(a);
                } else {
                    let a = self.ap.sae.as_mut().unwrap();
                    self.ap.pmk = a.check_confirm(b).unwrap();
                    self.ap.authed = true;
                }
                let k = self.ap.sae.as_mut().unwrap().confirm();
                let body: &[u8] = if seq == 1 { &c } else { &k.unwrap() };
                let r = self.frame([0xb0, 0], OWN, AP, &[&[3, 0, seq as u8, 0, 0, 0], body].concat());
                self.air(&r, None);
            }
            0xb0 => {
                assert_eq!(self.tuned, self.ap.channel);
                self.ap.authed = true;
                let r = self.frame([0xb0, 0], OWN, AP, &[0, 0, 2, 0, 0, 0]);
                self.air(&r, None);
            }
            0x00 => {
                assert!(self.ap.authed);
                let r = self.frame([0x10, 0], OWN, AP, &[1, 0, 0, 0, self.ap.aid, 0xc0]);
                self.air(&r, None);
                // Subito il messaggio 1: arriva mentre il driver manda ancora comandi.
                if !self.ap.password.is_empty() {
                    let k = ap::msg1_for(self.ap.akm(), &mut m, 1, &[0xa7; 32]);
                    let r = self.frame([0x08, 2], OWN, AP, &e(&m[..k]));
                    self.air(&r, None);
                }
            }
            0xd0 if f[24..26] == [3, 0] => {
                if let Some((status, p)) = self.ap.groups {
                    let p = p.to_le_bytes();
                    let r = self.frame([0xd0, 0], OWN, AP, &[3, 1, f[26], status, 0, p[0], p[1], 0, 0]);
                    let key = (f[1] & 0x40 != 0).then_some((0, 800 + f[26] as u64));
                    self.air(&r, key);
                }
            }
            0x08 if f[24..32] == [0xaa, 0xaa, 3, 0, 0, 0, 0x88, 0x8e] => {
                if self.ap.ptk.is_none() {
                    let nonce: [u8; 32] = f[32 + 17..32 + 49].try_into().unwrap();
                    let pmk = if self.ap.wpa3 { self.ap.pmk } else { wpa::pmk(self.ap.password, self.ap.ssid) };
                    let p = wpa::ptk_for(self.ap.akm(), &pmk, AP, OWN, &[0xa7; 32], &nonce);
                    if ap::verify(&f[32..], &p).is_none() {
                        return; // password sbagliata: l'AP tace
                    }
                    self.ap.ptk = Some(p);
                }
                let p = self.ap.ptk.clone().unwrap();
                if self.ap.repeat_m3 > 0 {
                    self.ap.repeat_m3 -= 1;
                    let igtk = Igtk { id: 4, ipn: 7, key: [0x22; 16] };
                    let k = ap::msg3_igtk(&mut m, 5 - self.ap.repeat_m3 as u64, &[0xa7; 32], &p, &self.ap.gtk, self.ap.wpa3.then_some(&igtk));
                    let r = self.frame([0x08, 2], OWN, AP, &e(&m[..k]));
                    self.air(&r, None);
                }
            }
            _ => {}
        }
    }

    /// Dati dell'AP cifrati con la chiave di coppia o di gruppo.
    pub fn data(&mut self, to: [u8; 6], from: [u8; 6], body: &[u8]) {
        let f = self.frame([0x08, 2], to, from, body);
        let key = if to[0] & 1 == 0 {
            self.pn += 1;
            (0, self.pn)
        } else {
            self.pn_group += 1;
            (self.ap.gtk.id, self.pn_group)
        };
        self.air(&f, Some(key));
    }

    fn doorbell(&mut self, q: usize) {
        while self.tx[q].dma != self.tx[q].cpu {
            let r = self.tx[q];
            let d = r.base + 16 * r.dma;
            let info = le32(&self.dma, d + 4);
            assert_eq!(info >> 30, 1, "un pezzo solo, non ancora letto");
            let (at, n) = (self.off(le32(&self.dma, d)), (info >> 16 & 0x3fff) as usize);
            self.dma[d + 4..d + 8].copy_from_slice(&(info | 1 << 31).to_le_bytes());
            self.tx[q].dma = (r.dma + 1) % r.n;
            if self.silent {
                continue;
            }
            match q {
                0 => {
                    assert_eq!(n, 64);
                    self.sent(at);
                }
                1 => {
                    let b = self.dma[at..at + n].to_vec();
                    self.loaded.last_mut().unwrap().2.extend(b);
                }
                _ => {
                    let c = self.dma[at..at + n].to_vec();
                    self.command(c);
                }
            }
        }
    }

    fn reset(&mut self) {
        (self.running, self.locked) = (false, false);
        self.regs.insert(FW_STATE, 0);
        self.loaded.clear();
        self.keys.clear();
        self.later.clear();
        self.windows.clear();
        self.held.clear();
        (self.ap.authed, self.associated, self.tuned, self.translate) = (false, false, 0, false);
    }

    fn tick(&mut self) {
        self.now += 5;
        if !self.running {
            return;
        }
        while let Some(i) = self.later.iter().position(|l| l.0 <= self.now) {
            let (_, q, p) = self.later.remove(i).unwrap();
            self.put(q, &p);
        }
        if self.tuned == self.ap.channel && !self.associated && self.now >= self.next_beacon {
            self.next_beacon = self.now + 102_400;
            let b = self.beacon();
            self.air(&b, None);
        }
    }
}

impl Hw for Fake {
    fn read(&mut self, w: W, off: u32) -> u32 {
        assert_eq!(w, W::B32);
        if let Some(a) = self.inner(off) {
            return match a {
                CHIP => self.chip,
                _ => self.far.get(&a).copied().unwrap_or(0),
            };
        }
        for (i, at) in self.tx_at().iter().enumerate() {
            if off == at + 12 {
                return self.tx[i].dma as u32;
            }
        }
        self.regs.get(&off).copied().unwrap_or(0)
    }
    fn write(&mut self, w: W, off: u32, v: u32) {
        assert_eq!(w, W::B32);
        let inner = self.inner(off);
        self.trace.push((inner.unwrap_or(off), v));
        self.regs.insert(off, v);
        if let Some(a) = inner {
            let v = match a {
                SUBSYS_RESET => {
                    if v & 1 == 0 {
                        self.reset();
                    }
                    v & !0x10 | (v & 1) << 4
                }
                DRIVER_OWN => 0,
                MEMORY_CTL if self.new_kind() => v,
                _ => panic!("indirizzo interno {a:#x}"),
            };
            self.far.insert(a, v);
            return;
        }
        match off {
            OWN_REG => {
                self.regs.insert(off, if v == 1 { 4 } else { 0 });
            }
            SUBSYS_RESET_7925 if self.new_kind() => {
                if v & 1 == 0 {
                    self.reset();
                }
                self.regs.insert(off, v & !0x10 | (v & 1) << 4);
            }
            TABLE_7925 if self.new_kind() => {
                self.regs.insert(off, v & !(1 << 14));
            }
            RATE_GO if self.new_kind() => {
                self.regs.insert(off, 0);
            }
            TABLE => {
                self.regs.insert(off, v & !(1 << 12));
            }
            _ => {}
        }
        for (i, at) in self.tx_at().iter().chain(&RX_AT).enumerate() {
            let (q, tx) = (i % 3, i < 3);
            let a = if off == *at { self.off(v) } else { 0 };
            let r = if tx { &mut self.tx[q] } else { &mut self.rx[q] };
            match off.wrapping_sub(*at) {
                0 => r.base = a,
                4 => r.n = v as usize,
                8 => {
                    r.cpu = v as usize;
                    if tx && self.regs.get(&DMA_CFG).is_some_and(|c| c & 5 == 5) {
                        self.doorbell(q);
                    }
                }
                12 => r.dma = v as usize,
                _ => {}
            }
        }
    }
    fn dma_base(&self) -> u64 {
        BASE
    }
    fn dma_len(&self) -> usize {
        self.dma.len()
    }
    fn dma_read(&mut self, off: usize, out: &mut [u8]) {
        out.copy_from_slice(&self.dma[off..off + out.len()]);
    }
    fn dma_write(&mut self, off: usize, data: &[u8]) {
        self.dma[off..off + data.len()].copy_from_slice(data);
    }
    fn now_us(&mut self) -> u64 {
        self.tick();
        self.now
    }
}
const OWN_REG: u32 = haiku_mt7921::regs::OWN;
