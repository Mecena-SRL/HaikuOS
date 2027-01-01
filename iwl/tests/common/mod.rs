//! Scheda AX200, AX210 o BE200 finta: registri, anelli e firmware (API 77 o 92), con un access point dietro.
//! Controlla quello che il driver scrive; la cifratura vera non c'è, solo i suoi segni.
#![allow(dead_code)]
use haiku_iwl::regs::*;
use haiku_nicdrv::{Hw, W};
use haiku_wifi::sae::{self, Sae};
use haiku_wifi::wpa::{self, ap, Akm, Gtk, Igtk};
use std::collections::VecDeque;

pub const OWN: [u8; 6] = [0x02, 0x11, 0x22, 0x33, 0x44, 0x55];
pub const AP: [u8; 6] = [0x0a, 1, 2, 3, 4, 5];
pub const BASE: u64 = 0x0140_0000;

pub struct Ap {
    pub ssid: &'static [u8],
    pub channel: u8,
    /// Password (WPA2); vuota: rete aperta.
    pub password: &'static [u8],
    pub gtk: Gtk,
    pub ptk: Option<wpa::Ptk>,
    /// WPA3 al posto di WPA2, col suo stato e la chiave concordata.
    pub wpa3: bool,
    pub sae: Option<Sae>,
    pub pmk: [u8; 32],
    /// Quante volte ripetere il messaggio 3.
    pub repeat_m3: u32,
    /// Messaggio 1 subito dopo l'associazione, prima che il driver finisca i comandi.
    pub mute: bool,
    pub authed: bool,
    pub got: Vec<Vec<u8>>,
    /// Elementi 802.11n e ac del beacon; vuoto: rete vecchia.
    pub fast: Vec<u8>,
}

#[derive(Default)]
pub struct Queue {
    ring: usize,
    counts: usize,
    size: usize,
    write: u16,
    pub read: u16,
}

pub struct Fake {
    /// AX210: generazione 3.
    pub gen3: bool,
    /// BE200 e BE201, con `gen3`.
    pub bz: bool,
    /// Il legame con la radio è acceso, e la stazione ha le sue velocità.
    pub ready: [bool; 2],
    /// Regole del paese che vietano 802.11ax.
    pub no_ax: bool,
    /// Firmware API 72: code e chiusura dei gruppi nella forma vecchia.
    pub old: bool,
    /// Dotazione detta nell'avviso di avvio, e dati della radio arrivati col campanello.
    pub sku: [u32; 3],
    pub radio: Option<Vec<u8>>,
    /// Indice di partenza delle code nuove.
    pub first: u16,
    pub regs: std::collections::HashMap<u32, u32>,
    pub prph: std::collections::HashMap<u32, u32>,
    pub dma: Vec<u8>,
    pub now: u64,
    pub running: bool,
    pub boots: u32,
    ctxt: usize,
    cmd_ring: usize,
    cmd_read: u16,
    rx: [usize; 3],
    rx_free: usize,
    rx_used: usize,
    /// Buffer aperto: indirizzo, id, byte scritti.
    rb: Option<(usize, u32, usize)>,
    pub queues: Vec<Queue>,
    pub cmds: Vec<(u8, u8, Vec<u8>)>,
    pub ap: Ap,
    pub keys: Vec<(u8, u16, [u8; 16])>,
    pub pn: u64,
    pub pn_group: u64,
    /// Consegne da fare: (quando, avviso già composto).
    later: VecDeque<(u64, u8, u8, u16, Vec<u8>)>,
    pub associated: bool,
    next_beacon: u64,
    pub tuned: u8,
    /// Difetti da simulare.
    pub refuse: Option<u8>,
    pub no_alive: bool,
    pub wrong_vid: bool,
    pub fw_sections: usize,
    pub hold_tx: bool,
    pub bad_mic: bool,
    /// Finestre di ricezione aperte (priorità) e campo di riordino della prossima trama.
    pub windows: Vec<u8>,
    pub reorder: u32,
    /// Esiti a gruppi al posto di quelli singoli.
    pub group_acks: bool,
}

pub fn le16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
pub fn le32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
pub fn le64(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}

/// File `.ucode` finto: 2 sezioni LMAC, 3 UMAC, 2 di pagine.
pub fn firmware() -> Vec<u8> {
    build(false, &[])
}
/// Lo stesso per la AX210, col caricatore.
pub fn firmware3() -> Vec<u8> {
    build(true, &[])
}
/// Lo stesso per la BE200: dichiara le capacità 32 (dati della radio a pezzi) e 114.
pub fn firmware4() -> Vec<u8> {
    build(true, &[(1, 1), (3, 1 << 18)])
}
pub fn loader() -> Vec<u8> {
    (0..13944).map(|i| (i % 251) as u8).collect()
}
/// File `.pnvm` finto: una dotazione per un'altra radio, poi due buone.
pub fn pnvm() -> Vec<u8> {
    let mut f = vec![];
    let mut tlv = |t: u32, d: &[u8]| {
        f.extend(t.to_le_bytes());
        f.extend((d.len() as u32).to_le_bytes());
        f.extend(d);
        f.resize(f.len().next_multiple_of(4), 0);
    };
    let sku = |a: u32| [a.to_le_bytes(), [0; 4], [0; 4]].concat();
    for (s, rf, k) in [(7, 0x10c, 1u8), (7, 0x10d, 2), (8, 0x10d, 3), (7, 0x112, 4)] {
        tlv(64, &sku(s));
        for mac in [0x42, 0x37, 0x47, 0x46, 0x4b] {
            tlv(58, &[mac, 0, rf as u8, (rf >> 8) as u8, 0, 0, 0, 0, 0, 0, 0, 0]);
        }
        tlv(62, &[1, 2, 3, 4]);
        tlv(19, &0xdddd_eeeeu32.to_le_bytes());
        tlv(19, &[&[0; 4][..], &[k; 1657]].concat());
        tlv(19, &[&[9; 4][..], &[k + 0x10; 12000]].concat());
    }
    f
}
pub fn firmware72() -> Vec<u8> {
    let mut f = build(true, &[]);
    // Ultimo campo: le versioni. Manca il comando nuovo delle code.
    let at = f.len() - 8;
    f[at..].copy_from_slice(&[0x16, 5, 1, 1, 0x1d, 1, 2, 2]);
    f
}
fn build(gen3: bool, capable: &[(u32, u32)]) -> Vec<u8> {
    let mut f = vec![0u8; 88];
    f[4..8].copy_from_slice(&0x0a4c_5749u32.to_le_bytes());
    f[72..76].copy_from_slice(&77u32.to_le_bytes());
    let mut tlv = |t: u32, d: &[u8]| {
        f.extend(t.to_le_bytes());
        f.extend((d.len() as u32).to_le_bytes());
        f.extend(d);
        f.resize(f.len().next_multiple_of(4), 0);
    };
    if gen3 {
        tlv(52, &loader());
    }
    for (set, bits) in capable {
        tlv(30, &[set.to_le_bytes(), bits.to_le_bytes()].concat());
    }
    tlv(23, &0x0033_0024u32.to_le_bytes());
    let sec = |at: u32, n: usize| [at.to_le_bytes().to_vec(), (0..n).map(|i| (i as u32 ^ at) as u8).collect()].concat();
    tlv(19, &sec(0x43_3000, 1656));
    tlv(19, &sec(0x80_0000, 5001));
    tlv(19, &sec(0xffff_cccc, 0));
    for i in 0..3 {
        tlv(19, &sec(0xc008_0000 + i, 4096));
    }
    tlv(19, &sec(0xaaaa_bbbb, 0));
    tlv(19, &sec(0, 100));
    tlv(19, &sec(0x0100_0000, 8192));
    tlv(48, &[0x16, 5, 2, 1, 0x17, 5, 3, 2]);
    f
}

impl Ap {
    fn akm(&self) -> Akm {
        if self.wpa3 { Akm::Sae } else { Akm::Psk }
    }
}

impl Fake {
    pub fn new() -> Fake {
        let mut f = Fake {
            gen3: false,
            bz: false,
            ready: [false; 2],
            old: false,
            no_ax: false,
            sku: [0; 3],
            radio: None,
            first: 0,
            regs: Default::default(),
            prph: Default::default(),
            dma: vec![0xEE; haiku_iwl::chip::dma_len(0x2723)],
            now: 0,
            running: false,
            boots: 0,
            ctxt: 0,
            cmd_ring: 0,
            cmd_read: 0,
            rx: [0; 3],
            rx_free: 0,
            rx_used: 0,
            rb: None,
            queues: vec![],
            cmds: vec![],
            ap: Ap { ssid: b"Casa", channel: 36, password: b"una password", gtk: Gtk { id: 1, key: [0x77; 16], rsc: 0 }, ptk: None, wpa3: false, sae: None, pmk: [0; 32], repeat_m3: 1, mute: false, authed: false, got: vec![], fast: vec![] },
            keys: vec![],
            pn: 0,
            pn_group: 0,
            later: VecDeque::new(),
            associated: false,
            next_beacon: 0,
            tuned: 0,
            refuse: None,
            no_alive: false,
            wrong_vid: false,
            fw_sections: 0,
            hold_tx: false,
            bad_mic: false,
            windows: vec![],
            reorder: 0x7f << 24,
            group_acks: false,
        };
        f.regs.insert(HW_REV, 0x340);
        f.regs.insert(HW_RF_ID, 0x10a << 12);
        f.regs.insert(GP_CNTRL, GP_RADIO_ON);
        // MAC nell'OTP, niente valore imposto.
        f.regs.insert(MAC_ADDR, u32::from_be_bytes([OWN[0], OWN[1], OWN[2], OWN[3]]));
        f.regs.insert(MAC_ADDR + 4, (OWN[4] as u32) << 8 | OWN[5] as u32);
        f
    }

    /// Una AX210 con la dotazione 7 e le code che partono vicino al giro degli indici.
    pub fn new3() -> Fake {
        let mut f = Fake::new();
        (f.gen3, f.sku, f.first) = (true, [7, 0, 0], 0xfff0);
        f.dma.resize(haiku_iwl::chip::dma_len(0x2725), 0xEE);
        f.regs.insert(HW_REV, 0x420);
        f.regs.insert(HW_RF_ID, 0x10d << 12);
        f
    }
    /// Una AX211: stesso protocollo, firmware API 72.
    pub fn new_so() -> Fake {
        let mut f = Fake::new3();
        f.old = true;
        f.regs.insert(HW_REV, 0x370);
        f
    }
    /// Una BE200: stesse trame della AX210, altra accensione e altri comandi.
    pub fn new4() -> Fake {
        let mut f = Fake::new3();
        f.bz = true;
        f.regs.insert(HW_REV, 0x472);
        f.regs.insert(HW_RF_ID, 0x112 << 12);
        for i in [0, 4] {
            let v = f.regs.remove(&(MAC_ADDR + i)).unwrap();
            f.regs.insert(MAC_ADDR_BZ + i, v);
        }
        f
    }
    /// Una BE201, il cui passo lo dice il chip di rete.
    pub fn new_bz() -> Fake {
        let mut f = Fake::new4();
        f.regs.insert(HW_REV, 0x460);
        f.prph.insert(window_far(prph::CNVI_CHIP), 2 << 24 | 0x930);
        f
    }
    fn index(&self) -> u16 {
        if self.gen3 { 0xffff } else { 0xff }
    }

    fn off(&self, a: u64) -> usize {
        assert!(a >= BASE && a < BASE + self.dma.len() as u64, "indirizzo {a:#x} fuori dalla zona");
        (a - BASE) as usize
    }
    fn mem(&self, a: u64, n: usize) -> Vec<u8> {
        let o = self.off(a);
        self.dma[o..o + n].to_vec()
    }

    fn start_cpu(&mut self) {
        assert!(!self.running);
        if self.bz {
            assert_eq!((self.regs[&GP_CNTRL] & BZ_INIT, self.regs[&FUNC_SCRATCH]), (BZ_INIT, SCRATCH_START));
        } else {
            assert_eq!(self.regs[&GP_CNTRL] & 0xc, 0xc, "orologio acceso e MAC sveglio");
        }
        let table = if self.gen3 { self.context3() } else { self.context() };
        // Il firmware arrivato è quello del file, nelle tabelle giuste.
        let fw = firmware();
        let im = haiku_iwl::fw::Image::parse(&fw).unwrap();
        let mut n = [0; 3];
        for (p, s) in im.sections() {
            let k = [1, 0, 2][p as usize];
            let a = le64(&self.dma, table + 8 * (64 * k + n[k]));
            assert_eq!(a % 4096, 0);
            assert_eq!(self.mem(a, s.len()), s);
            n[k] += 1;
        }
        self.fw_sections = n.iter().sum();
        assert_eq!(n, [3, 2, 2]);
        (self.rx_free, self.rx_used, self.rb, self.cmd_read) = (0, 0, None, 0);
        self.radio = None;
        self.ready = [false; 2];
        self.queues.clear();
        self.keys.clear();
        self.later.clear();
        (self.ap.authed, self.associated, self.tuned) = (false, false, 0);
        if self.no_alive {
            return;
        }
        self.running = true;
        self.boots += 1;
        *self.regs.entry(INT).or_default() |= 1;
        let mut a = vec![0u8; 200];
        a[..2].copy_from_slice(&0xcafeu16.to_le_bytes());
        for i in 0..3 {
            a[116 + 4 * i..120 + 4 * i].copy_from_slice(&self.sku[i].to_le_bytes());
        }
        self.later.push_back((0, 1, 1, 0x8000, a));
    }

    fn context3(&mut self) -> usize {
        assert_ne!(self.regs[&HW_IF_CONFIG] & 2, 0, "avvio da sé");
        let c = self.off(self.regs[&CTXT_ADDR] as u64);
        let l = self.regs[&LOADER_ADDR] as u64;
        assert_eq!(self.mem(l, self.regs[&LOADER_SIZE] as usize), loader());
        self.regs.insert(HW_CAUSES, CAUSE_LOADER);
        let d = &self.dma;
        let s = self.off(le64(d, c + 88));
        self.ctxt = s;
        assert_eq!((le16(d, s), le16(d, s + 4), le32(d, s + 8), le32(d, c + 96)), (if self.regs[&HW_REV] == 0x460 { 0x462 } else { self.regs[&HW_REV] as u16 }, 415, 0xf_0000, 1660));
        self.rx = [s + 48, c + 60, c + 16].map(|o| self.off(le64(d, o)));
        self.cmd_ring = self.off(le64(d, c + 52));
        assert_eq!((le16(d, c + 68), le16(d, c + 70)), (4, 9), "128 comandi, 512 buffer");
        // Pagine che la scheda scrive per conto suo: fuori da tutto il resto.
        let own = self.off(le64(d, c + 8));
        assert_eq!([24, 32].map(|o| self.off(le64(d, c + o))), [own + 2048, own + 3072]);
        self.dma[own..own + 4096].fill(0xA5);
        s + 124
    }

    fn doorbell_radio(&mut self) {
        let (a, n) = (le64(&self.dma, self.ctxt + 16), le32(&self.dma, self.ctxt + 24) as usize);
        self.radio = (n > 0).then(|| {
            if !self.bz {
                return self.mem(a, n);
            }
            // Una tabella di 64 indirizzi, un pezzo del file ciascuno.
            let t: Vec<u64> = self.mem(a, 512).chunks(8).map(|c| le64(c, 0)).collect();
            assert!(t[0] % 4096 == 0 && t[1] % 4096 == 0 && t[2..].iter().all(|a| *a == 0));
            [self.mem(t[0], 1657), self.mem(t[1], n - 1657)].concat()
        });
        self.later.push_back((self.now + 1000, 0xc, 0xfe, 0x8000, vec![0; 4]));
    }

    fn context(&mut self) -> usize {
        let c = self.off(self.regs[&CTXT_INFO_BA] as u64);
        self.ctxt = c;
        assert_eq!((le16(&self.dma, c), le16(&self.dma, c + 4)), (0x340, 448));
        assert_eq!(le32(&self.dma, c + 8), 0x100 | 9 << 4 | 4 << 9);
        self.rx = [24, 32, 40].map(|o| self.off(le64(&self.dma, c + o)));
        self.cmd_ring = self.off(le64(&self.dma, c + 48));
        assert_eq!(self.dma[c + 56], 2, "32 comandi");
        c + 192
    }

    /// Scrive un pacchetto nei buffer liberi; due pacchetti piccoli stanno nello stesso.
    fn rx(&mut self, group: u8, cmd: u8, seq: u16, body: &[u8]) {
        let need = 8 + body.len() + 64;
        if self.rb.is_some_and(|r| self.gen3 || r.2 + need > 4096) {
            self.close();
        }
        let (at, id, fill) = self.rb.take().unwrap_or_else(|| {
            let w = self.regs.get(&RX_WIDX).copied().unwrap_or(0) as usize;
            assert_ne!(self.rx_free, w, "buffer finiti");
            let f = self.rx_free;
            self.rx_free = (f + 1) % 512;
            if self.gen3 {
                let d = self.rx[0] + 16 * f;
                return (self.off(le64(&self.dma, d + 8)), le16(&self.dma, d) as u32, 0);
            }
            let d = le64(&self.dma, self.rx[0] + 8 * f);
            (self.off(d & !0xfff), (d & 0xfff) as u32, 0)
        });
        let p = at + fill;
        self.dma[p..p + 4].copy_from_slice(&(4 + body.len() as u32).to_le_bytes());
        self.dma[p + 4..p + 8].copy_from_slice(&[cmd, group, seq as u8, (seq >> 8) as u8]);
        self.dma[p + 8..p + 8 + body.len()].copy_from_slice(body);
        let fill = (fill + 8 + body.len()).next_multiple_of(64);
        if self.gen3 {
            // Un solo pacchetto per buffer: dopo restano byte vecchi, qui un falso "rete persa".
            let old = [&[24, 0, 0, 0, 0xa2, 1, 0, 0x80][..], &[25; 20]].concat();
            self.dma[at + fill..at + fill + 28].copy_from_slice(&old);
        } else {
            self.dma[at + fill..at + fill + 4].copy_from_slice(&0x5555_0000u32.to_le_bytes());
        }
        self.rb = Some((at, id, fill));
    }
    fn close(&mut self) {
        self.close_as(false);
    }
    /// `more`: il pacchetto continua nel buffer dopo.
    fn close_as(&mut self, more: bool) {
        let Some((_, id, _)) = self.rb.take() else { return };
        let id = if self.wrong_vid { 999 } else { id };
        if self.bz {
            let u = self.rx[1] + 4 * self.rx_used;
            self.dma[u..u + 4].copy_from_slice(&[id as u8, (id >> 8) as u8, 0xEE | more as u8, 0xEE]);
        } else if self.gen3 {
            let u = self.rx[1] + 32 * self.rx_used;
            self.dma[u..u + 32].fill(0xEE);
            self.dma[u + 4..u + 8].copy_from_slice(&[id as u8, (id >> 8) as u8, 0xEE | more as u8, 0xEE]);
        } else {
            let u = self.rx[1] + 4 * self.rx_used;
            self.dma[u..u + 4].copy_from_slice(&(id | 0x7000_0000).to_le_bytes());
        }
        self.rx_used = (self.rx_used + 1) % 512;
        let s = self.rx[2];
        self.dma[s..s + 2].copy_from_slice(&(self.rx_used as u16).to_le_bytes());
    }

    /// Una trama 802.11 dall'aria, col descrittore; `key`: cifrata (0 coppia, 1.. gruppo).
    pub fn air(&mut self, f: &[u8], key: Option<(u8, u64)>) {
        let at = if self.gen3 { 40 } else { 32 };
        let mut d = vec![0u8; at * 2 - 16];
        let head = if f[0] & 0x8c == 0x88 { 26 } else { 24 };
        let mut m = f[..head].to_vec();
        d[16..20].copy_from_slice(&self.reorder.to_le_bytes());
        let mut status = 3u32;
        if let Some((k, pn)) = key {
            m[1] |= 0x40;
            let p = pn.to_le_bytes();
            m.extend([p[0], p[1], 0, 0x20 | k << 6, p[2], p[3], p[4], p[5]]);
            status |= 2 << 8 | (!self.bad_mic as u32) << 6 | 1 << 11;
        }
        if head == 24 {
            m.extend([0xDD; 2]); // riempimento dopo intestazione e vettore
        }
        m.extend(&f[head..]);
        m.extend([0xFC; 4]); // codice di controllo
        d[..2].copy_from_slice(&(m.len() as u16).to_le_bytes());
        d[2] = 2 << 4;
        d[3] = head as u8 / 2 | if head == 24 { 0x20 } else { 0 };
        d[12..16].copy_from_slice(&status.to_le_bytes());
        (d[at], d[at + 1], d[at + 2]) = (0, 50, self.ap.channel);
        d[at + 4..at + 8].copy_from_slice(&(self.now as u32).to_le_bytes());
        d.extend(m);
        self.rx(0, 0xc1, 0x8000, &d);
    }

    pub fn frame(&self, fc: [u8; 2], a1: [u8; 6], a3: [u8; 6], body: &[u8]) -> Vec<u8> {
        [&fc[..], &[0, 0], &a1, &AP, &a3, &[0x10, 0], body].concat()
    }

    fn beacon(&self) -> Vec<u8> {
        let mut b = self.now.to_le_bytes().to_vec();
        b.extend([100, 0, if self.ap.password.is_empty() { 1 } else { 0x11 }, 0]);
        b.extend([0, self.ap.ssid.len() as u8]);
        b.extend(self.ap.ssid);
        b.extend([5, 4, 1, 3, 0, 0]);
        if self.ap.channel <= 14 {
            b.extend([3, 1, self.ap.channel]);
        }
        if !self.ap.password.is_empty() {
            b.extend(self.ap.akm().rsn_ie());
        }
        b.extend(&self.ap.fast);
        self.frame([0x80, 0], [0xff; 6], AP, &b)
    }

    fn command(&mut self, group: u8, cmd: u8, seq: u16, body: Vec<u8>) {
        self.cmds.push((group, cmd, body.clone()));
        let g = if group == 1 { 0 } else { group };
        let (add, modify) = (1, 2);
        let action = if body.len() >= 8 { le32(&body, 4) } else { 0 };
        let size = |n: usize| assert_eq!(body.len(), n, "comando {g}/{cmd:#x}");
        let mut reply = vec![0u8; 4];
        let old = [(0, 0x28), (0, 0x2b), (0, 0x18), (0, 0x17), (5, 7)].contains(&(g, cmd));
        assert!(!(self.bz && old), "{g}/{cmd:#x}: la BE200 non lo conosce più");
        match (g, cmd) {
            (3, 8) if self.bz => {
                size(52);
                let on = body[36] == 1;
                assert_eq!((le32(&body, 8), &body[12..18], body[32]), (5, &OWN[..], 1));
                assert_eq!((le32(&body, 20), le16(&body, 40)), if on { (4, 5) } else { (12, 0) });
                assert!(!on || action == modify && self.ready == [true; 2]);
                self.associated = on;
            }
            (3, 9) if self.bz => {
                size(208);
                let (what, mask, active) = (le32(&body, 0), le32(&body, 24), le32(&body, 28) == 1);
                assert_eq!((le32(&body, 4), le32(&body, 8), &body[16..22]), (0, 0, &OWN[..]));
                assert_eq!(le32(&body, 12), if what == add { u32::MAX } else { 0 }, "radio scelta dopo");
                if what == modify {
                    assert!(self.tuned != 0);
                    assert_eq!((le32(&body, 36), le32(&body, 40)), (if self.tuned > 14 { 0 } else { 0xf }, 0x15));
                    assert_eq!([65, 73, 81, 89].map(|o| body[o]), [1, 2, 4, 8], "code di trasmissione della famiglia");
                    assert_eq!(mask & 1 != 0, active && !self.ready[0], "acceso una volta sola");
                    assert!(active || mask == 0);
                    self.ready[0] = active;
                }
                assert!(mask & 0x20 == 0 || self.associated, "802.11ax solo a MAC collegato");
                if mask & 0x10 != 0 {
                    assert!(self.associated);
                    assert_eq!((le32(&body, 136), le32(&body, 140)), (100, 300));
                }
            }
            (3, 10) if self.bz => {
                size(96);
                assert!(self.ready[0], "stazione su un legame acceso");
                assert_eq!((le32(&body, 0), le32(&body, 4), &body[8..14], &body[16..22]), (0, 0, &AP[..], &AP[..]));
                assert!([0, 5].contains(&le32(&body, 28)));
            }
            (5, 0x18) if self.bz => {
                size(80);
                assert_eq!((le32(&body, 0), le32(&body, 4)), (add, 1));
                assert!(body[32..].iter().all(|b| *b == 0));
                self.keys.push((body[8], le16(&body, 12), body[16..32].try_into().unwrap()));
            }
            (2, 3) | (0x77, _) => size(4),
            (0x0c, 0) => {
                size(4);
                self.later.push_back((self.now + 300, 1, 4, 0x8000, vec![0; 4]));
            }
            (0x0c, 2) => {
                size(4);
                reply = vec![0u8; 28 + 440];
                (reply[8], reply[12], reply[16], reply[24]) = (0x1f, 3, 3, 110);
                reply[28] = 1;
            }
            (0, 0xd1) => size(92),
            (0, 0x98) => assert_eq!(body, [3, 0, 0, 0], "due antenne"),
            (0, 0x9b) => size(8),
            (2, 1) => assert_eq!(body, if self.bz && self.regs[&HW_REV] >> 4 == 0x47 { [3, 0, 0, 0, 0xe0, 0x2e, 0, 0] } else if self.old || self.bz { [10, 0, 0, 0, 0xe0, 0x2e, 0, 0] } else if self.gen3 { [4, 0, 0, 0, 0xf4, 1, 0, 0] } else { [1, 0, 0, 0, 0, 0, 0, 0] }, "AX200 fuori dal chipset"),
            (4, 4) => size(20),
            (0, 0x77) => size(4),
            (0, 0xc8) => {
                size(28);
                reply = vec![0u8; 20 + 4 * 51];
                reply[7] = (self.no_ax as u8) << 2;
                reply[16] = 51;
                for i in 0..51 {
                    reply[21 + 4 * i] = 7; // fino a 80 MHz
                    // 1-13 e 36-48 liberi, 52-144 solo ascolto (radar), il resto vietato.
                    reply[20 + 4 * i] = match i {
                        0..=12 | 14..=17 => 9,
                        18..=41 => 0x11,
                        _ => 0,
                    };
                }
                if self.bz {
                    // Capacità in 4 byte e divieto più su.
                    reply.splice(6..8, [0, 0, 0, (self.no_ax as u8) << 5, 0, 0]);
                }
            }
            (0, 0x0c) => assert_eq!((body.len(), body[4], body[8]), (12, 3, 3)),
            (0, 0x28) => {
                size(148);
                assert_eq!(body[16..22], OWN);
                assert_eq!((le32(&body, 32), le32(&body, 36)), (if self.tuned > 14 { 0 } else { 0xf }, 0x15));
                if action == modify && le32(&body, 100) == 1 {
                    assert_eq!(body[24..30], AP);
                    assert_eq!((le32(&body, 116), le32(&body, 124), le32(&body, 136)), (100, 300, 5));
                    let ahead = le32(&body, 104).wrapping_sub(le32(&body, 140));
                    assert_eq!(ahead, 102_400, "prossimo DTIM tra un beacon");
                    assert_eq!(le32(&body, 52) & !(1 << 14), 4, "beacon non più inoltrati");
                    self.associated = true;
                }
            }
            (0, 0x0d) => {
                size(1940);
                let n = body[45] as usize;
                let list: Vec<_> = (0..n)
                    .map(|i| {
                        let (flags, low) = (le32(&body, 48 + 8 * i), body[53 + 8 * i]);
                        let band = if self.bz { (flags >> 30) as u8 } else { low };
                        assert!(if self.bz { low == 0 } else { flags < 2 });
                        (body[52 + 8 * i], band, flags as u8)
                    })
                    .collect();
                assert_eq!(n, 41);
                assert!(list.contains(&(13, 1, 1)) && list.contains(&(36, 0, 1)) && list.contains(&(100, 0, 0)));
                assert!(!list.iter().any(|c| c.0 == 14 || c.0 > 144));
                let b = self.beacon();
                self.air(&b, None);
                let mut other = b.clone();
                (other[10], other[16]) = (0x1a, 0x1a);
                other[38] = b'X';
                self.air(&other, None);
                self.later.push_back((self.now + 1000, 1, 0x0f, 0x8000, vec![0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0]));
            }
            (0, 8) => {
                size(32);
                self.tuned = body[8];
                assert_eq!(body[12], (body[8] <= 14) as u8);
            }
            (5, 7) => size(88),
            (5, 8) => assert_eq!((body.len(), le32(&body, 4)), (32, 3 << 1 | 2 << 10 | 2 << 12)),
            (0, 0x2b) => {
                size(28);
                assert!(self.tuned != 0 && action == add);
                assert_eq!(body[8..20], [0, 0, 0, 0, 255, 255, 255, 255, 255, 255, 255, 255]);
            }
            (0, 0x18) => {
                size(48);
                assert_eq!(body[8..14], AP);
                assert_eq!(le16(&body, 36), if body[0] == 1 { 5 } else { 0 });
                reply[0] = 1;
            }
            (5, 0x16) => {
                size(16);
                match le32(&body, 0) {
                    2 if self.old => {
                        let w = (body[4] - 5, body[5..].iter().all(|b| *b == 0));
                        assert!(w.1 && self.windows.contains(&w.0), "chiusa per numero");
                        self.windows.retain(|x| *x != w.0);
                    }
                    _ if le32(&body, 4) != 1 => panic!("stazione 0"),
                    0 => {
                        assert!(!self.windows.contains(&body[8]) && le16(&body, 14) <= 64);
                        self.windows.push(body[8]);
                        reply[0] = 5 + body[8];
                    }
                    2 => self.windows.retain(|w| *w != body[8]),
                    a => panic!("azione {a}"),
                }
            }
            (5, 0x17) | (0, 0x1d) => {
                assert_eq!(self.old, cmd == 0x1d, "forma del comando secondo il firmware");
                let body = if self.old {
                    size(24);
                    assert_eq!((body[0], le16(&body, 2)), (0, 1), "stazione 0, coda accesa");
                    [&[0, 0, 0, 0, 1, 0, 0, 0, body[1], 0, 0, 0, 0, 0, 0, 0][..], &body[4..]].concat()
                } else {
                    size(36);
                    body.clone()
                };
                assert_eq!(le32(&body, 4), 1);
                let id = self.queues.len() + 1;
                assert_eq!(body[8], [15, 0][id - 1], "prima gestione, poi dati");
                let q = Queue { counts: self.off(le64(&body, 20)), ring: self.off(le64(&body, 28)), size: 8 << body[16], write: self.first, read: self.first };
                let sizes = if self.gen3 { [128, 256] } else { [16, 256] };
                assert_eq!((q.size, q.ring % 256, q.counts % 256), (sizes[id - 1], 0, 0));
                self.queues.push(q);
                reply = vec![id as u8, 0, 0, 0, self.first as u8, (self.first >> 8) as u8, 0, 0];
            }
            (3, 5) => {
                size(24);
                self.later.push_back((self.now + 900_000, 3, 0xfb, 0x8000, vec![0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
            }
            (5, 0x0f) => {
                assert_eq!((body.len(), body[6], le16(&body, 10)), (28, 3, if self.tuned <= 14 { 0xfff } else { 0xff0 }));
                self.ready[1] = true;
            }
            (0, 0xa9) => size(40),
            (0, 0x17) => {
                size(76);
                self.keys.push((body[1], le16(&body, 2), body[4..20].try_into().unwrap()));
                reply[0] = 1;
            }
            _ => panic!("comando sconosciuto {group}/{cmd:#x}"),
        }
        if self.refuse == Some(cmd) {
            reply[0] = 9;
        }
        self.rx(group, cmd, seq, &reply);
    }

    /// Una trama mandata dal driver: la riceve l'AP.
    fn sent(&mut self, q: usize, seq: u16, cmd: Vec<u8>, frame: Vec<u8>) {
        let (len, rate) = (le16(&cmd, 4) as usize, le32(&cmd, 20));
        let (head, flags) = if self.gen3 { (le32(&cmd, 8), le16(&cmd, 6) as u32) } else { (le16(&cmd, 6) as u32, le32(&cmd, 8)) };
        assert_eq!(len, frame.len());
        let qos = frame[0] == 0x88;
        assert_eq!(head, if qos { 13 << 8 | 1 << 13 } else { 12 << 8 });
        assert_eq!(qos, frame[0] & 0xc == 8 && !self.ap.fast.is_empty(), "priorità solo con 802.11n");
        let mgmt = frame[0] & 0xc == 0;
        assert_eq!(mgmt, q == 0);
        assert_eq!(flags & 1 != 0, mgmt && !self.bz, "velocità fissa solo alla gestione");
        if self.bz {
            assert!(rate == 0 && self.ready == [true; 2], "la velocità la sceglie il firmware");
        } else if mgmt {
            assert_eq!(rate, if self.tuned > 14 { 1 << 14 | 1 << 8 } else { 1 << 14 });
        }
        assert_eq!(frame[1] & 0x40 != 0, flags & 2 == 0, "bit protetto e cifratura insieme");
        assert!(flags & 2 != 0 || self.keys.iter().any(|k| k.0 == 0), "cifrata senza chiave");
        let queue = &mut self.queues[q];
        if !self.hold_tx {
            queue.read = queue.read.wrapping_add(1);
            if self.group_acks && q == 1 {
                let mut r = vec![0u8; 44];
                (r[32], r[36]) = (1, 2);
                r[38..40].copy_from_slice(&queue.read.to_le_bytes());
                self.rx(1, 0xc5, 0x8000, &r);
                return self.ap_receive(frame, flags);
            }
            let mut r = vec![0u8; 48];
            (r[36], r[40]) = (q as u8 + 1, 1);
            // Dodici bit dell'indice.
            r[44..46].copy_from_slice(&(queue.read & 0xfff).to_le_bytes());
            self.rx(1, 0x1c, seq, &r);
        }
        self.ap_receive(frame, flags);
    }

    fn ap_receive(&mut self, mut f: Vec<u8>, flags: u32) {
        if f[0] == 0x88 {
            // L'AP della prova ragiona su trame senza priorità.
            f.drain(24..26);
            f[0] = 0x08;
        }
        self.ap.got.push(f.clone());
        if self.ap.mute {
            return;
        }
        let e = |b: &[u8]| [&[0xaa, 0xaa, 3, 0, 0, 0, 0x88, 0x8e], b].concat();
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
                let r = self.frame([0x10, 0], OWN, AP, &[1, 0, 0, 0, 5, 0xc0]);
                self.air(&r, None);
                // Subito il messaggio 1: arriva mentre il driver manda ancora comandi.
                if !self.ap.password.is_empty() {
                    let k = ap::msg1_for(self.ap.akm(), &mut m, 1, &[0xa7; 32]);
                    let r = self.frame([0x08, 2], OWN, AP, &e(&m[..k]));
                    self.air(&r, None);
                }
            }
            0x08 if f[24..32] == [0xaa, 0xaa, 3, 0, 0, 0, 0x88, 0x8e] => {
                assert_ne!(flags & 4, 0, "EAPOL urgente");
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
                    let k = ap::msg3_igtk(&mut m, 5 - self.ap.repeat_m3 as u64, &[0xa7; 32], &p, &self.ap.gtk, self.ap.wpa3.then_some(&Igtk { id: 4, ipn: 7, key: [0x22; 16] }));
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
        self.close();
    }

    /// Un avviso che non sta in un buffer: due buffer col segno di pezzo.
    pub fn long(&mut self) {
        self.rx(1, 0xa2, 0x8000, &[1; 2000]);
        self.close_as(true);
        self.rx(1, 0xa2, 0x8000, &[1; 2000]);
        self.close();
    }

    pub fn notify(&mut self, group: u8, cmd: u8, body: &[u8]) {
        self.rx(group, cmd, 0x8000, body);
        self.close();
    }

    fn pull(&mut self, tfd: usize) -> Vec<Vec<u8>> {
        (0..le16(&self.dma, tfd) as usize & 0x1f)
            .map(|i| {
                let t = tfd + 2 + 10 * i;
                assert!(le16(&self.dma, t) > 0);
                self.mem(le64(&self.dma, t + 2), le16(&self.dma, t) as usize)
            })
            .collect()
    }

    fn doorbell(&mut self, v: u32) {
        let (q, w) = ((v >> 16) as usize, v as u16);
        if q == 512 {
            assert!(self.bz && v % 8 == 0);
            self.regs.insert(RX_WIDX, w as u32);
            return;
        }
        assert!(self.running);
        assert!(w <= self.index());
        if q == 0 {
            while self.cmd_read != w {
                let i = self.cmd_read;
                let tb = self.pull(self.cmd_ring + 256 * (i as usize % if self.gen3 { 128 } else { 32 }));
                assert_eq!(tb[0].len(), 20);
                let c = tb.concat();
                let len = le16(&c, 4) as usize;
                assert_eq!(c.len(), (8 + len).max(20));
                assert_eq!((c[2], c[3]), (i as u8, 0));
                self.command(c[1], c[0], i & 0xff, c[8..8 + len].to_vec());
                self.cmd_read = i.wrapping_add(1) & self.index();
            }
        } else {
            let (ring, counts, size) = (self.queues[q - 1].ring, self.queues[q - 1].counts, self.queues[q - 1].size);
            let i = w.wrapping_sub(1) & self.index();
            assert_eq!(self.queues[q - 1].write, i, "un posto alla volta");
            self.queues[q - 1].write = w;
            let slot = i as usize % size;
            let tb = self.pull(ring + 256 * slot);
            let head = if self.gen3 { 32 } else { 24 };
            let mut c = tb.concat();
            let h = if c[head] == 0x88 { 26 } else { 24 };
            assert_eq!((tb[0].len(), tb[1].len()), (20, head + h + h % 4 - 20));
            c.drain(head + h..head + h + h % 4);
            let len = (c.len() - head) as u16;
            assert_eq!(le16(&self.dma, counts + 2 * slot), if self.gen3 { len } else { len.div_ceil(4) }, "conto dei byte");
            assert_eq!((c[0], c[2], c[3] as usize), (0x1c, i as u8, q));
            self.sent(q - 1, i & 0xff | (q as u16) << 8, c[..head].to_vec(), c[head..].to_vec());
        }
        self.close();
    }

    fn tick(&mut self) {
        self.now += 5;
        // Come la scheda: gli avvisi aspettano i primi buffer concessi.
        if !self.running || self.regs.get(&RX_WIDX).copied().unwrap_or(0) == 0 {
            return;
        }
        while self.later.iter().any(|l| l.0 <= self.now) {
            let i = self.later.iter().position(|l| l.0 <= self.now).unwrap();
            let (_, g, c, s, b) = self.later.remove(i).unwrap();
            self.rx(g, c, s, &b);
            self.close();
        }
        if self.tuned == self.ap.channel && !self.associated && self.now >= self.next_beacon {
            self.next_beacon = self.now + 102_400;
            let b = self.beacon();
            self.air(&b, None);
            self.close();
        }
    }
}

impl Hw for Fake {
    fn read(&mut self, w: W, off: u32) -> u32 {
        assert_eq!(w, W::B32);
        match off {
            PRPH_RDAT => {
                let a = self.regs[&PRPH_RADDR];
                self.prph.get(&a).copied().unwrap_or(0)
            }
            _ => self.regs.get(&off).copied().unwrap_or(0),
        }
    }
    fn write(&mut self, w: W, off: u32, v: u32) {
        assert_eq!(w, W::B32);
        match off {
            HW_CAUSES => *self.regs.entry(HW_CAUSES).or_default() &= !v,
            INT => *self.regs.entry(INT).or_default() &= !v,
            RESET => {
                assert!(!self.bz);
                if v & RESET_SW != 0 {
                    self.running = false;
                    self.regs.insert(RESET, 0);
                    self.regs.entry(GP_CNTRL).and_modify(|g| *g &= GP_RADIO_ON);
                    self.regs.insert(HW_IF_CONFIG, 0);
                    self.regs.insert(RX_WIDX, 0);
                } else {
                    self.regs.insert(RESET, v | RESET_MASTER_OFF);
                }
            }
            RX_WIDX if self.bz => panic!("campanello della generazione 3"),
            GP_CNTRL if self.bz => {
                assert_eq!(v & (GP_INIT_DONE | GP_ACCESS_REQ), 0, "bit di altre schede");
                let was = self.regs[&GP_CNTRL];
                let mut n = v & !BZ_READY;
                if v & BZ_RESET != 0 {
                    self.running = false;
                    n &= GP_RADIO_ON;
                    for r in [HW_IF_CONFIG, RX_WIDX, FUNC_SCRATCH] {
                        self.regs.insert(r, 0);
                    }
                } else if v & BZ_STOP_MASTER != 0 {
                    n |= BZ_MASTER_OFF;
                }
                if n & BZ_INIT != 0 && n & BZ_ACCESS_REQ != 0 {
                    n |= BZ_READY;
                }
                self.regs.insert(off, n);
                if n & !was & BZ_START != 0 {
                    self.start_cpu();
                }
            }
            GP_CNTRL => {
                let ready = (v & GP_INIT_DONE != 0) as u32;
                self.regs.insert(off, v & !1 | ready);
            }
            PRPH_WDAT => {
                let a = self.regs[&PRPH_WADDR];
                self.prph.insert(a, v);
                let at = if self.gen3 { window3 } else { window };
                if a == at(prph::CPU_INIT_RUN) {
                    assert!(!self.bz);
                    self.start_cpu();
                } else if a == window3(prph::DOORBELL) {
                    assert!(self.gen3 && self.running && v == DOORBELL_PNVM);
                    self.doorbell_radio();
                } else if a == at(prph::CHICK) {
                    assert_eq!(v, 1 << 24);
                } else {
                    assert!(!self.gen3, "registro della generazione 2");
                }
            }
            WRPTR => self.doorbell(v),
            _ => {
                self.regs.insert(off, v);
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
