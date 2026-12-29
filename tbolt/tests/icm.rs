//! Firmware finto di un controller Thunderbolt per PC: risponde sugli anelli veri, e manda anche
//! messaggi corti, ripetuti e risposte per altri.
use haiku_tbolt::icm::*;
use haiku_tbolt::*;
use std::collections::HashMap;

const PHYS: u64 = 0x7_8000_0000;

#[repr(align(8))]
struct Mem([u8; 4096]);

struct Fw {
    mem: Box<Mem>,
    reg: HashMap<usize, u32>,
    tx: usize,
    rx: usize,
    t: u64,
    mails: Vec<u32>,
    sent: Vec<Vec<u32>>,
    /// Risposta a «ci sono»: parole, o niente se tace.
    ready: Option<Vec<u32>>,
}

impl Fw {
    fn new(ready: Option<Vec<u32>>) -> Fw {
        let reg = HashMap::from([(FW_STS, FW_ON | FW_READY), (OUTMAIL_CMD, 3 << 8)]);
        Fw { mem: Box::new(Mem([0; 4096])), reg, tx: 0, rx: 0, t: 0, mails: vec![], sent: vec![], ready }
    }
    fn r(&self, a: usize) -> u32 {
        *self.reg.get(&a).unwrap_or(&0)
    }
    fn at(&self, ring: usize, i: usize) -> (usize, usize) {
        let base = self.r(ring) as u64 | (self.r(ring + 4) as u64) << 32;
        let d = (base - PHYS) as usize + 16 * i;
        (d, (u64::from_le_bytes(self.mem.0[d..d + 8].try_into().unwrap()) - PHYS) as usize)
    }
    fn info(&self, d: usize) -> u32 {
        u32::from_le_bytes(self.mem.0[d + 8..d + 12].try_into().unwrap())
    }
    fn push(&mut self, kind: u8, w: &[u32]) {
        assert!(self.rx != self.r(RX_RING + 8) as usize, "anello pieno");
        let (d, b) = self.at(RX_RING, self.rx);
        let mut m: Vec<u8> = w.iter().flat_map(|w| w.to_be_bytes()).collect();
        m.extend([0xEE; 4]); // CRC sbagliato: su questi messaggi non conta
        self.mem.0[b..b + m.len()].copy_from_slice(&m);
        self.mem.0[d + 8..d + 12].copy_from_slice(&(m.len() as u32 | (kind as u32) << 12 | DONE << 20).to_le_bytes());
        self.rx = (self.rx + 1) % SLOTS;
    }
}

impl Bus for Fw {
    fn r32(&mut self, reg: usize) -> u32 {
        self.r(reg)
    }
    fn w32(&mut self, reg: usize, v: u32) {
        if v >> 31 != 0 && reg == TX_OPTIONS {
            assert_eq!(self.r(TX_RING + 8), 0, "anello acceso con gli indici di prima");
            self.tx = 0;
        }
        if v >> 31 != 0 && reg == RX_OPTIONS {
            assert_eq!(self.r(RX_RING + 8), 0, "anello acceso con gli indici di prima");
            self.rx = 0;
        }
        self.reg.insert(reg, v);
        if reg == INMAIL_CMD && v >> 31 != 0 {
            self.mails.push(v & 0xFF);
            self.reg.insert(reg, v & 0x7FFF_FFFF);
        }
        while reg == TX_RING + 8 && self.r(TX_OPTIONS) >> 31 != 0 && self.tx != (self.r(TX_RING + 8) >> 16) as usize {
            let (d, b) = self.at(TX_RING, self.tx);
            let info = self.info(d);
            let len = (info & 0xFFF) as usize;
            assert_eq!((info >> 12 & 0xF, info >> 16 & 0xF), (COMMAND as u32, COMMAND as u32));
            let m = &self.mem.0[b..b + len];
            assert_eq!(crc32c(&m[..len - 4]).to_be_bytes(), m[len - 4..]);
            let w: Vec<u32> = m[..len - 4].chunks(4).map(|c| u32::from_be_bytes(c.try_into().unwrap())).collect();
            self.tx = (self.tx + 1) % SLOTS;
            if w[0] == DRIVER_READY as u32 {
                if let Some(r) = self.ready.clone() {
                    self.push(ANSWER, &r);
                }
            }
            self.sent.push(w);
        }
    }
    fn mem(&mut self) -> &mut [u8] {
        &mut self.mem.0
    }
    fn phys(&self) -> u64 {
        PHYS
    }
    fn now_us(&mut self) -> u64 {
        self.t += 10;
        self.t
    }
}

fn level(v: u32) -> Option<Vec<u32>> {
    Some(vec![DRIVER_READY as u32 | 1 << 24, v << 16, 0, 0])
}

const U1: [u32; 4] = [1, 2, 3, 4];
const U2: [u32; 4] = [5, 6, 7, 8];

fn words(b: &[u8]) -> Vec<u32> {
    let mut b = b.to_vec();
    b.resize(b.len().next_multiple_of(4) + 4, 0);
    b.chunks(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())).collect()
}

fn titan(u: [u32; 4], route: u64, conn: u32, info: u32) -> Vec<u32> {
    let mut m = vec![CONNECTED as u32 | 1 << 11, u[0], u[1], u[2], u[3], (route >> 32) as u32, route as u32, conn | info << 16];
    m.extend(words(b"\x07\x01Acme\0\x09\x02Dock\x1b7\0"));
    m
}

/// `Icm` acceso con un firmware che risponde `r`.
fn on(f: Family, r: Option<Vec<u32>>) -> (Icm<Tap>, Tap) {
    let t = Tap(std::rc::Rc::new(std::cell::RefCell::new(Fw::new(r))));
    let mut i = Icm::new(t.clone(), f);
    i.poll();
    i.poll();
    (i, t)
}

/// Lo stesso firmware visto dal driver e dalla prova.
#[derive(Clone)]
struct Tap(std::rc::Rc<std::cell::RefCell<Fw>>);

impl Tap {
    fn say(&self, kind: u8, w: &[u32]) {
        self.0.borrow_mut().push(kind, w)
    }
    fn skip(&self, us: u64) {
        self.0.borrow_mut().t += us
    }
    fn last(&self) -> Vec<u32> {
        self.0.borrow().sent.last().unwrap().clone()
    }
}

impl Bus for Tap {
    fn r32(&mut self, r: usize) -> u32 {
        self.0.borrow_mut().r32(r)
    }
    fn w32(&mut self, r: usize, v: u32) {
        self.0.borrow_mut().w32(r, v)
    }
    fn mem(&mut self) -> &mut [u8] {
        let p = self.0.borrow_mut().mem() as *mut [u8];
        // SAFETY: la memoria sta in una scatola che non si sposta, e la prova ha un solo thread.
        unsafe { &mut *p }
    }
    fn phys(&self) -> u64 {
        PHYS
    }
    fn now_us(&mut self) -> u64 {
        self.0.borrow_mut().now_us()
    }
}

#[test]
fn chiede_e_apre_solo_col_permesso() {
    let (mut i, t) = on(Family::Titan, level(1));
    assert!(i.on() && i.level == Level::Ask);
    assert_eq!(t.0.borrow().mails, [0x23]);
    t.say(EVENT, &titan(U1, 0x3, 9, 0));
    assert!(i.poll());
    let d = *i.devices().next().unwrap();
    assert_eq!((d.name(), d.tunnel, d.place), ("Acme Dock?7", Tunnel::Waiting, 3));
    // Senza permesso il firmware non riceve niente.
    assert_eq!(t.0.borrow().sent.len(), 1);
    assert!(!i.approve(d.id + 1));
    assert!(i.approve(d.id));
    assert_eq!(t.last(), [APPROVE as u32, 1, 2, 3, 4, 0, 3, 9]);
    assert!(!i.approve(d.id), "uno alla volta");
    // La risposta per un altro non vale.
    t.say(ANSWER, &[APPROVE as u32, 5, 6, 7, 8, 0, 3, 9]);
    assert!(!i.poll());
    assert_eq!(i.devices().next().unwrap().tunnel, Tunnel::Opening);
    t.say(ANSWER, &[APPROVE as u32, 1, 2, 3, 4, 0, 3, 9]);
    assert!(i.poll());
    assert_eq!(i.devices().next().unwrap().tunnel, Tunnel::Open);
}

#[test]
fn rifiuto_scadenza_e_nuovo_tentativo() {
    let (mut i, t) = on(Family::Titan, level(2));
    t.say(EVENT, &titan(U1, 1, 1, 0));
    i.poll();
    let id = i.devices().next().unwrap().id;
    assert!(i.approve(id));
    t.say(ANSWER, &[APPROVE as u32 | 1 << 8, 1, 2, 3, 4, 0, 1, 1]);
    i.poll();
    assert_eq!(i.devices().next().unwrap().tunnel, Tunnel::Failed);
    assert!(i.approve(id));
    t.skip(11_000_000);
    assert!(i.poll());
    assert_eq!(i.devices().next().unwrap().tunnel, Tunnel::Failed);
    // Staccato a metà: il permesso in volo cade subito e non passa al prossimo.
    assert!(i.approve(id));
    t.say(EVENT, &[DISCONNECTED as u32, 0, 1]);
    t.say(EVENT, &titan(U2, 1, 2, 0));
    i.poll();
    let d = *i.devices().next().unwrap();
    assert!(d.id != id && d.tunnel == Tunnel::Waiting);
    assert!(i.approve(d.id));
}

#[test]
fn catena_staccata_e_dispositivo_scambiato() {
    let (mut i, t) = on(Family::Titan, level(1));
    t.say(EVENT, &titan(U1, 0x3, 1, 1 << 8));
    t.say(EVENT, &titan(U2, 0x0503, 2, 0));
    t.say(EVENT, &titan([9; 4], 0x4, 3, 0));
    i.poll();
    assert_eq!(i.devices().count(), 3);
    assert_eq!(i.devices().next().unwrap().tunnel, Tunnel::Open, "aperto dal BIOS");
    t.say(EVENT, &[DISCONNECTED as u32, 0, 3]);
    i.poll();
    assert_eq!(i.devices().map(|d| d.place).collect::<Vec<_>>(), [4]);
    // Un altro dispositivo nella stessa presa non eredita nulla.
    let old = i.devices().next().unwrap().id;
    t.say(EVENT, &titan(U1, 0x4, 3, 0));
    i.poll();
    let d = i.devices().next().unwrap();
    assert!(d.id != old && d.uuid == U1 && i.devices().count() == 1);
}

#[test]
fn alpine_coi_suoi_messaggi() {
    let (mut i, t) = on(Family::Alpine, level(1));
    let ev = |u: [u32; 4], link: u32, depth: u32| [vec![CONNECTED as u32, u[0], u[1], u[2], u[3], 0x0207 | (link | depth << 4) << 16], words(b"\x05\x02SSD")].concat();
    t.say(EVENT, &ev(U1, 1, 1));
    t.say(EVENT, &ev(U2, 1, 2));
    i.poll();
    let d = *i.devices().next().unwrap();
    assert_eq!(d.name(), "SSD");
    assert!(i.approve(d.id));
    assert_eq!(t.last(), [APPROVE as u32, 1, 2, 3, 4, 0x0207]);
    t.say(EVENT, &[DISCONNECTED as u32, (1 | 1 << 4) << 16]);
    i.poll();
    assert_eq!(i.devices().count(), 0);
}

#[test]
fn livelli_del_bios() {
    for (v, l) in [(0, Level::Open), (1, Level::Ask), (2, Level::Ask), (3, Level::NoPcie), (4, Level::NoPcie), (5, Level::NoPcie)] {
        let (mut i, t) = on(Family::Titan, level(v));
        assert_eq!(i.level, l);
        t.say(EVENT, &titan(U1, 1, 1, 0));
        i.poll();
        let id = i.devices().next().unwrap().id;
        assert_eq!(i.approve(id), l == Level::Ask);
    }
}

#[test]
fn firmware_assente_muto_o_in_un_altro_modo() {
    let spento = |set: &[(usize, u32)], f| {
        let t = Tap(std::rc::Rc::new(std::cell::RefCell::new(Fw::new(None))));
        t.0.borrow_mut().reg.extend(set.iter().copied());
        let mut i = Icm::new(t.clone(), f);
        for _ in 0..8 {
            i.poll();
            t.skip(5_100_000);
        }
        assert!(i.off() && !i.approve(1));
        let n = t.0.borrow().sent.len();
        n
    };
    assert_eq!(spento(&[], Family::Titan), 3, "tre tentativi, poi basta");
    assert_eq!(spento(&[(FW_STS, 0)], Family::Titan), 0);
    assert_eq!(spento(&[(FW_STS, u32::MAX)], Family::Integrated), 0);
    assert_eq!(spento(&[(OUTMAIL_CMD, 0)], Family::Alpine), 0, "modo di emergenza");
}

#[test]
fn messaggi_rotti_e_a_raffica() {
    let (mut i, t) = on(Family::Titan, level(1));
    for w in [&[CONNECTED as u32][..], &[CONNECTED as u32, 1, 2, 3, 4, 0, 1], &[DISCONNECTED as u32], &[0xFF], &[APPROVE as u32; 5]] {
        t.say(EVENT, w);
        t.say(ANSWER, w);
        i.poll();
    }
    assert_eq!(i.devices().count(), 0);
    // Nomi con lunghezze false: niente fuori dal messaggio.
    for n in [&b"\xff\x01AAAA"[..], b"\x01\x01\x01\x01", b"\x00", b"\x3f\x02", &[0xFF; 200]] {
        let mut m = titan(U1, 1, 1, 0);
        m.truncate(8);
        m.extend(words(n));
        t.say(EVENT, &m);
        i.poll();
        assert!(i.devices().next().unwrap().name().len() <= 48);
    }
    // Più dispositivi del posto che c'è: i primi restano, nessun errore.
    for r in 1..40u32 {
        t.say(EVENT, &titan([r + 100; 4], r as u64, r, 0));
        i.poll();
    }
    assert_eq!(i.devices().count(), MAX_DEVICES);
}

#[test]
fn congedo() {
    let (i, t) = on(Family::Integrated, level(0));
    i.stop();
    let f = t.0.borrow();
    assert_eq!((f.mails.as_slice(), f.r(TX_OPTIONS), f.r(RX_OPTIONS)), (&[0x07][..], 0, 0));
}

#[test]
fn riparte_dopo_la_sospensione() {
    let (mut i, t) = on(Family::Titan, level(1));
    t.say(EVENT, &titan(U1, 1, 1, 0));
    i.poll();
    let id = i.devices().next().unwrap().id;
    assert!(i.approve(id));
    let mut i = Icm::new(i.stop(), Family::Titan);
    i.poll();
    i.poll();
    assert!(i.on() && i.devices().count() == 0);
    t.say(EVENT, &titan(U1, 1, 1, 0));
    i.poll();
    let d = *i.devices().next().unwrap();
    assert_eq!(d.tunnel, Tunnel::Waiting);
    assert!(i.approve(d.id));
}
