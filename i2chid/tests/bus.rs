//! Il driver contro un controller DesignWare e dispositivi HID su I2C finti: il controller controlla
//! l'ordine dei registri e delle code, il touchpad quello del protocollo.
use haiku_i2chid::dw::{lpss, Clock, Dw, POLICY};
use haiku_i2chid::{ids, Bus, Dev, Event, Role};
use haiku_nicdrv::cage::Cage;
use haiku_nicdrv::{Hw, W};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

/// Touchpad: descrittore a 0x20, rapporti a 0x21, ingresso 0x24, comandi 0x22, dati 0x23.
#[derive(Default)]
struct Chip {
    desc: Vec<u8>,
    report: Vec<u8>,
    on: bool,
    reset_done: u64,
    /// Aspetta che si legga la fine del reset.
    ack: bool,
    precision: bool,
    switches: u8,
    queue: VecDeque<Vec<u8>>,
    /// Risposta quando non c'è niente.
    empty: [u8; 2],
    /// Rifiuta le prossime n volte.
    deaf: u32,
    log: Vec<&'static str>,
}

impl Chip {
    fn new(vendor: u16, report: Vec<u8>) -> Chip {
        let mut d = Vec::new();
        for w in [30, 0x0100, report.len() as u16, 0x21, 0x24, 32, 0x25, 0, 0x22, 0x23, vendor, 0x1234, 1, 0, 0] {
            d.extend(w.to_le_bytes());
        }
        Chip { desc: d, report, ..Chip::default() }
    }

    fn write(&mut self, b: &[u8], now: u64) {
        match b {
            [] | [0x20 | 0x21, 0] => {}
            [0x22, 0, 0x00, 0x08] => {
                self.on = true;
                self.log.push("acceso");
            }
            [0x22, 0, 0x00, 0x01] => {
                assert!(self.on, "reset da spento");
                (self.reset_done, self.ack, self.precision, self.switches) = (now + 130_000, true, false, 0);
                self.log.push("reset");
            }
            // SET_REPORT feature: 0x22, tipo 3 e id, 3, registro dati, lunghezza, id, valore.
            [0x22, 0, k, 3, 0x23, 0, 4, 0, id, v] if *k == 0x30 | *id => match id {
                3 => self.precision = *v == 3,
                5 => self.switches = *v,
                _ => panic!("feature {id}"),
            },
            _ => panic!("scrittura sconosciuta {b:02x?}"),
        }
    }

    fn read(&mut self, reg: Option<u16>, n: usize, now: u64) -> Vec<u8> {
        let mut r = match reg {
            Some(0x20) => self.desc.clone(),
            Some(0x21) => {
                assert!(self.on && !self.ack, "descrittore letto prima della fine del reset");
                self.report.clone()
            }
            None if self.ack && now >= self.reset_done => {
                self.ack = false;
                vec![0, 0]
            }
            None if self.ack => vec![0xFF, 0xFF],
            None => match self.queue.pop_front() {
                Some(q) => [&(q.len() as u16 + 2).to_le_bytes()[..], &q].concat(),
                None => self.empty.to_vec(),
            },
            r => panic!("lettura da {r:?}"),
        };
        r.resize(n, 0xEE);
        r
    }
}

struct Ctl {
    now: u64,
    regs: [u32; 192],
    fifo: usize,
    /// Comandi in coda, e quando il bus ha finito quello in corso.
    tx: VecDeque<u32>,
    rx: VecDeque<u8>,
    next: u64,
    /// Transazione in corso: byte scritti finora, byte letti finora e quelli pronti.
    wrote: Vec<u8>,
    ready: VecDeque<u8>,
    reading: bool,
    raw: u32,
    why: u32,
    chips: Vec<(u32, Rc<RefCell<Chip>>)>,
    most: usize,
    lpss: Vec<(u32, u32)>,
}

impl Ctl {
    /// Fa avanzare il bus fino ad adesso: 23 µs a byte.
    fn run(&mut self) {
        while self.regs[0x6C / 4] & 1 != 0 && self.next <= self.now {
            let Some(c) = self.tx.pop_front() else {
                self.next = self.now;
                assert!(self.wrote.is_empty() && !self.reading, "coda vuota a metà trasferimento");
                return;
            };
            self.next = self.next.max(1) + 23;
            let at = self.regs[1];
            let chip = self.chips.iter().find(|x| x.0 == at).map(|x| x.1.clone());
            let Some(chip) = chip.filter(|c| c.borrow().deaf == 0) else {
                if let Some(c) = self.chips.iter().find(|x| x.0 == at) {
                    c.1.borrow_mut().deaf -= 1;
                }
                (self.raw, self.why) = (self.raw | 1 << 6 | 1 << 9, 1);
                self.tx.clear();
                (self.wrote, self.reading) = (vec![], false);
                return;
            };
            if c & 0x100 != 0 {
                if !self.reading {
                    assert!(self.wrote.is_empty() || c & 0x400 != 0, "lettura senza ripartenza");
                    // Quanti byte: tutti i comandi di lettura fino allo STOP, che può non essere in coda.
                    let reg = (!self.wrote.is_empty()).then(|| u16::from_le_bytes([self.wrote[0], self.wrote[1]]));
                    if !self.wrote.is_empty() {
                        chip.borrow_mut().write(&self.wrote, self.next);
                    }
                    self.ready = chip.borrow_mut().read(reg, 4096, self.next).into();
                    self.reading = true;
                }
                self.rx.push_back(self.ready.pop_front().unwrap());
                assert!(self.rx.len() <= self.fifo, "coda di ricezione traboccata");
            } else {
                assert!(!self.reading);
                self.wrote.push(c as u8);
            }
            if c & 0x200 != 0 {
                if !self.reading {
                    chip.borrow_mut().write(&self.wrote, self.next);
                }
                (self.wrote, self.reading) = (vec![], false);
                self.raw |= 1 << 9;
            }
        }
    }
}

impl Hw for Ctl {
    fn read(&mut self, w: W, off: u32) -> u32 {
        assert_eq!(w, W::B32);
        self.now += 1;
        self.run();
        match off {
            0x10 => self.rx.pop_front().expect("lettura a coda vuota") as u32,
            0x34 => self.raw,
            0x40 => core::mem::take(&mut self.raw),
            0x54 => {
                (self.raw, self.why) = (self.raw & !(1 << 6), 0);
                0
            }
            0x60 => {
                self.raw &= !(1 << 9);
                0
            }
            0x70 => (self.tx.is_empty() as u32) << 2,
            0x74 => self.tx.len() as u32,
            0x78 => self.rx.len() as u32,
            0x80 => self.why,
            0x9C => self.regs[0x6C / 4] & 1,
            0xF4 => (self.fifo as u32 - 1) << 16 | (self.fifo as u32 - 1) << 8,
            0xF8 => 0x3230_322A,
            0xFC => 0x4457_0140,
            _ => self.regs[off as usize / 4],
        }
    }
    fn write(&mut self, w: W, off: u32, v: u32) {
        assert_eq!(w, W::B32);
        self.run();
        let on = self.regs[0x6C / 4] & 1 != 0;
        match off {
            0x10 => {
                assert!(on, "comando a controller spento");
                // Dopo un'interruzione la coda resta vuota finché non la si azzera.
                if self.raw & 1 << 6 != 0 {
                    return;
                }
                if self.tx.is_empty() && self.next < self.now {
                    self.next = self.now;
                }
                self.tx.push_back(v);
                self.most = self.most.max(self.tx.len());
                assert!(self.tx.len() <= self.fifo, "coda di trasmissione traboccata");
            }
            0x6C => {
                if v & 1 == 0 {
                    self.tx.clear();
                    self.rx.clear();
                    (self.wrote, self.reading) = (vec![], false);
                }
                self.regs[0x6C / 4] = v & 1;
            }
            0x00..=0x2C => {
                assert!(!on, "registro {off:#x} scritto ad acceso");
                self.regs[off as usize / 4] = v;
            }
            0x200.. => self.lpss.push((off, v)),
            _ => self.regs[off as usize / 4] = v,
        }
    }
    fn dma_base(&self) -> u64 {
        0
    }
    fn dma_len(&self) -> usize {
        0
    }
    fn dma_read(&mut self, _: usize, _: &mut [u8]) {}
    fn dma_write(&mut self, _: usize, _: &[u8]) {}
    fn now_us(&mut self) -> u64 {
        self.now += 1;
        self.run();
        self.now
    }
}

fn ctl(fifo: usize, chips: Vec<(u32, Rc<RefCell<Chip>>)>) -> Cage<Ctl> {
    let c = Ctl {
        now: 1000,
        regs: [0; 192],
        fifo,
        tx: VecDeque::new(),
        rx: VecDeque::new(),
        next: 0,
        wrote: vec![],
        ready: VecDeque::new(),
        reading: false,
        raw: 0,
        why: 0,
        chips,
        most: 0,
        lpss: vec![],
    };
    Cage::new(c, POLICY)
}

/// Touchpad di precisione: mouse nel rapporto 1, dita nel 4, modo nel 3, interruttori nel 5.
fn pad() -> Vec<u8> {
    let mut d = vec![
        0x05, 0x01, 0x09, 0x02, 0xA1, 0x01, 0x85, 0x01, 0x09, 0x01, 0xA1, 0x00, 0x05, 0x09, 0x19, 0x01, 0x29, 0x02, 0x15, 0x00, 0x25,
        0x01, 0x75, 0x01, 0x95, 0x02, 0x81, 0x02, 0x95, 0x06, 0x81, 0x03, 0x05, 0x01, 0x09, 0x30, 0x09, 0x31, 0x15, 0x81, 0x25, 0x7F,
        0x75, 0x08, 0x95, 0x02, 0x81, 0x06, 0xC0, 0xC0, 0x05, 0x0D, 0x09, 0x05, 0xA1, 0x01, 0x85, 0x04,
    ];
    for _ in 0..2 {
        d.extend([
            0x05, 0x0D, 0x09, 0x22, 0xA1, 0x02, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x02, 0x09, 0x47, 0x09, 0x42, 0x81, 0x02, 0x75,
            0x06, 0x95, 0x01, 0x09, 0x51, 0x25, 0x3F, 0x81, 0x02, 0x05, 0x01, 0x75, 0x10, 0x55, 0x0E, 0x65, 0x11, 0x26, 0xE8, 0x03, 0x46,
            0xE8, 0x03, 0x09, 0x30, 0x81, 0x02, 0x26, 0x58, 0x02, 0x46, 0x58, 0x02, 0x09, 0x31, 0x81, 0x02, 0xC0,
        ]);
    }
    d.extend([0x05, 0x0D, 0x75, 0x07, 0x95, 0x01, 0x25, 0x7F, 0x09, 0x54, 0x81, 0x02, 0x05, 0x09, 0x09, 0x01, 0x25, 0x01, 0x75, 0x01, 0x81, 0x02, 0xC0]);
    d.extend([
        0x05, 0x0D, 0x09, 0x0E, 0xA1, 0x01, 0x85, 0x03, 0x09, 0x22, 0xA1, 0x02, 0x09, 0x52, 0x25, 0x0A, 0x75, 0x08, 0x95, 0x01, 0xB1,
        0x02, 0xC0, 0x85, 0x05, 0x09, 0x22, 0xA1, 0x00, 0x09, 0x57, 0x09, 0x58, 0x75, 0x01, 0x95, 0x02, 0x25, 0x01, 0xB1, 0x02, 0x95,
        0x06, 0xB1, 0x03, 0xC0, 0xC0,
    ]);
    d
}

/// Rapporto 4: fino a due dita (id, x, y) e il pulsante.
fn touch(f: &[(u8, u16, u16)], button: bool) -> Vec<u8> {
    let mut r = vec![4];
    for i in 0..2 {
        let (t, x, y) = f.get(i).map_or((0, 0, 0), |f| (3 | f.0 << 2, f.1, f.2));
        r.push(t);
        r.extend(x.to_le_bytes());
        r.extend(y.to_le_bytes());
    }
    r.push(f.len() as u8 | (button as u8) << 7);
    r
}

struct T {
    b: Bus<Cage<Ctl>>,
    out: Vec<Event>,
    pin: Option<Rc<RefCell<Chip>>>,
}

impl T {
    fn new(fifo: usize, chips: Vec<(u32, Rc<RefCell<Chip>>)>) -> T {
        let addrs: Vec<u32> = chips.iter().map(|c| c.0).collect();
        let mut hw = ctl(fifo, chips);
        let dw = Dw::new(&mut hw, &Clock { hz: 400_000, ..ids::intel(0x51E8).unwrap() }).unwrap();
        let mut b = Bus::new(hw, dw);
        b.devs = addrs.iter().map(|&a| Dev::new(a as u16, 0x20)).collect();
        T { b, out: vec![], pin: None }
    }
    /// Giri da 1 ms, come la scrivania.
    fn run(&mut self, ms: u64) {
        for _ in 0..ms {
            self.b.hw.inner().now += 1000;
            let (out, pin) = (&mut self.out, &self.pin);
            self.b.poll(&mut |_| pin.as_ref().map(|c| !c.borrow().queue.is_empty()), &mut |e| out.push(e));
        }
        assert!(!self.b.hw.stopped(), "{:?}", self.b.hw.last_fault());
    }
    fn mice(&mut self) -> Vec<[u8; 4]> {
        core::mem::take(&mut self.out).into_iter().map(|e| if let Event::Mouse(m) = e { m } else { panic!("{e:?}") }).collect()
    }
}

fn one(vendor: u16, report: Vec<u8>) -> (T, Rc<RefCell<Chip>>) {
    let c = Rc::new(RefCell::new(Chip::new(vendor, report)));
    (T::new(64, vec![(0x2C, c.clone())]), c)
}

#[test]
fn tempi_del_bus() {
    // A 133 MHz: alto 600+171 ns, basso 1300+208 ns; tenuta 42 ns e 1 in ricezione.
    let (t, _) = one(1, pad());
    let mut t = t;
    t.run(3);
    let r = &t.b.hw.inner().regs;
    assert_eq!((r[0], r[0x1C / 4], r[0x20 / 4], r[0x7C / 4]), (0x65, 100, 200, 0x1_0006));
    // I conteggi del firmware vincono; a 100 kHz si usano gli altri due registri.
    let mut hw = ctl(64, vec![]);
    let mut d = Dw::new(&mut hw, &Clock { hz: 100_000, counts: Some((0x200, 0x240, 9)), ..Clock::default() }).unwrap();
    d.begin(&mut hw, 0x10, &[1], 0);
    let r = &hw.inner().regs;
    assert_eq!((r[0], r[1], r[0x14 / 4], r[0x18 / 4], r[0x7C / 4]), (0x63, 0x10, 0x200, 0x240, 0x1_0009));
    assert!(Dw::new(&mut hw, &Clock { hz: 400_000, ..Clock::default() }).is_err(), "senza orologio non si parte");
}

#[test]
fn blocco_lpss() {
    let mut hw = ctl(64, vec![]);
    assert!(lpss(&mut hw, 0x40_1234_5000));
    assert_eq!(hw.inner().lpss, [(0x204, 0), (0x204, 7), (0x240, 0x1234_5000), (0x244, 0x40)]);
    // Un UART nello stesso blocco non si tocca.
    let mut hw = ctl(64, vec![]);
    hw.inner().regs[0x2FC / 4] = 1 << 4;
    assert!(!lpss(&mut hw, 0) && hw.inner().lpss.is_empty() && !hw.stopped());
}

#[test]
fn touchpad_di_precisione() {
    for fifo in [8, 16, 64] {
        let c = Rc::new(RefCell::new(Chip::new(0x06CB, pad())));
        let mut t = T::new(fifo, vec![(0x2C, c.clone())]);
        t.run(400);
        assert_eq!(t.b.devs[0].role(), Some(Role::Touchpad), "{:?}", t.b.devs[0].error);
        assert!(t.b.devs[0].news && c.borrow().precision && c.borrow().switches == 3);
        assert_eq!(c.borrow().log, ["acceso", "reset", "acceso"]);
        // Un dito va a destra di 20 mm.
        for i in 0..=20 {
            c.borrow_mut().queue.push_back(touch(&[(1, 200 + 10 * i, 300)], false));
            t.run(8);
        }
        c.borrow_mut().queue.push_back(touch(&[], false));
        t.run(60);
        let m = t.mice();
        let dx: i32 = m.iter().map(|m| m[1] as i8 as i32).sum();
        assert!((300..900).contains(&dx) && m.iter().all(|m| m[0] == 0 && m[2] == 0), "{dx}");
        // Un tocco breve è un clic.
        for r in [touch(&[(2, 500, 300)], false), touch(&[], false)] {
            c.borrow_mut().queue.push_back(r);
            t.run(50);
        }
        t.run(300);
        assert_eq!(t.mice(), [[1, 0, 0, 0], [0, 0, 0, 0]]);
    }
}

#[test]
fn dito_che_sparisce() {
    let (mut t, c) = one(1, pad());
    t.run(400);
    c.borrow_mut().queue.push_back(touch(&[(1, 200, 300)], true));
    t.run(100);
    assert_eq!(t.mice(), [[1, 0, 0, 0]]);
    t.run(200);
    assert_eq!(t.mice(), [[0, 0, 0, 0]], "il pulsante non resta premuto");
}

#[test]
fn elan_e_risposte_vuote() {
    let (mut t, c) = one(0x04F3, pad());
    c.borrow_mut().empty = [0xFF, 0xFF];
    t.run(400);
    assert_eq!(c.borrow().log, ["acceso", "reset"], "dopo il reset un ELAN non si riaccende");
    assert_eq!(t.b.devs[0].role(), Some(Role::Touchpad));
    t.run(200);
    assert!(t.out.is_empty());
}

#[test]
fn piedino_dell_interrupt() {
    let (mut t, c) = one(1, pad());
    t.pin = Some(c.clone());
    t.run(400);
    // Otto rapporti tutti insieme si leggono di fila; a riposo si chiede dieci volte al secondo.
    (0..8).for_each(|i| c.borrow_mut().queue.push_back(touch(&[(1, 200 + 20 * i, 300)], false)));
    t.run(25);
    assert!(c.borrow().queue.is_empty());
}

#[test]
fn dispositivo_addormentato_sordo_o_assente() {
    // Non risponde ai primi due tentativi.
    let (mut t, c) = one(1, pad());
    c.borrow_mut().deaf = 2;
    t.run(500);
    assert_eq!(t.b.devs[0].role(), Some(Role::Touchpad));
    // Sparisce mentre lavora, col pulsante premuto: si lascia il pulsante e si riparte da capo.
    c.borrow_mut().queue.push_back(touch(&[(1, 200, 300)], true));
    t.run(30);
    c.borrow_mut().deaf = 6;
    t.run(900);
    assert_eq!(t.mice(), [[1, 0, 0, 0], [0, 0, 0, 0]]);
    assert_eq!(c.borrow().log.iter().filter(|l| **l == "reset").count(), 2);
    assert_eq!(t.b.devs[0].role(), Some(Role::Touchpad));
    // Un indirizzo vuoto si abbandona e non disturba chi sta sullo stesso bus.
    let c = Rc::new(RefCell::new(Chip::new(1, pad())));
    let mut t = T::new(64, vec![(0x2C, c.clone())]);
    t.b.devs.insert(0, Dev::new(0x15, 1));
    t.run(20_000);
    assert_eq!(t.b.devs[0].error, Some("nessuno risponde all'indirizzo"));
    assert_eq!(t.b.devs[1].role(), Some(Role::Touchpad));
}

#[test]
fn mouse_e_tastiera() {
    // Solo la parte mouse del descrittore (rapporto 1).
    let mouse = pad()[..48].to_vec();
    let (mut t, c) = one(1, mouse);
    t.run(400);
    assert_eq!(t.b.devs[0].role(), Some(Role::Mouse));
    c.borrow_mut().queue.push_back(vec![1, 1, 5, 0xFB]);
    c.borrow_mut().queue.push_back(vec![1, 0, 0, 0]);
    t.run(50);
    assert_eq!(t.mice(), [[1, 5, 0xFB, 0], [0, 0, 0, 0]]);

    let keys = vec![
        0x05, 0x01, 0x09, 0x06, 0xA1, 0x01, 0x85, 0x02, 0x05, 0x07, 0x19, 0xE0, 0x29, 0xE7, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x08,
        0x81, 0x02, 0x75, 0x08, 0x95, 0x01, 0x81, 0x03, 0x19, 0x00, 0x29, 0x65, 0x25, 0x65, 0x95, 0x06, 0x81, 0x00, 0xC0,
    ];
    let (mut t, c) = one(1, keys);
    t.run(400);
    assert_eq!(t.b.devs[0].role(), Some(Role::Keyboard));
    c.borrow_mut().queue.push_back(vec![2, 2, 0, 4, 0, 0, 0, 0, 0]);
    t.run(30);
    assert_eq!(t.out, [Event::Keys([2, 0, 4, 0, 0, 0, 0, 0])]);
    t.out.clear();
    let out = &mut t.out;
    t.b.restart(&mut |e| out.push(e));
    assert_eq!(t.out, [Event::Keys([0; 8])], "prima di ripartire i tasti si lasciano");
    t.run(400);
    assert_eq!(t.b.devs[0].role(), Some(Role::Keyboard));
}

#[test]
fn schermo_a_tocco() {
    // Lo stesso descrittore, ma l'applicazione delle dita è "Touch Screen".
    let mut d = pad();
    let at = d.windows(6).position(|w| w == [0x05, 0x0D, 0x09, 0x05, 0xA1, 0x01]).unwrap();
    d[at + 3] = 0x04;
    let (mut t, c) = one(1, d);
    t.run(400);
    assert_eq!(t.b.devs[0].role(), Some(Role::Touchscreen));
    assert!(!c.borrow().precision, "il modo è quello degli schermi");
    c.borrow_mut().queue.push_back(touch(&[(1, 500, 300)], false));
    t.run(40);
    c.borrow_mut().queue.push_back(touch(&[], false));
    t.run(40);
    let v: Vec<_> = t.out.iter().map(|e| if let Event::Touch(s) = e { *s } else { panic!("{e:?}") }).collect();
    use haiku_touch::Event::{Down, Up};
    let (id, x, y) = (1, 32767, 32767);
    assert_eq!(v, [Down { id, x, y }, Up { id, x, y }]);
    // Il dispositivo riparte con un dito giù: nessun tocco resta a metà.
    c.borrow_mut().queue.push_back(touch(&[(1, 500, 300)], false));
    t.run(40);
    t.out.clear();
    let out = &mut t.out;
    t.b.restart(&mut |e| out.push(e));
    assert_eq!(t.out, [Event::Gone]);
}

#[test]
fn descrittori_rovinati() {
    // Ogni byte del descrittore HID e di quello dei rapporti cambiato: mai un panico, mai fuori elenco.
    let n = pad().len();
    for k in 0..30 + n {
        for v in [0x00, 0xFF, 0x7F] {
            let mut c = Chip::new(1, pad());
            if k < 30 { c.desc[k] = v } else { c.report[k - 30] = v }
            // Gli indirizzi dei registri cambiati porterebbero il chip finto a rifiutare: si saltano.
            if (6..10).contains(&k) || (12..20).contains(&k) {
                continue;
            }
            let c = Rc::new(RefCell::new(c));
            let mut t = T::new(64, vec![(0x2C, c.clone())]);
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                t.run(400);
                c.borrow_mut().queue.push_back(touch(&[(1, 200, 300)], true));
                t.run(60);
            }));
            // Il chip finto si lamenta (panico suo) solo di scritture che non conosce.
            if let Err(e) = r {
                let m = e.downcast_ref::<String>().cloned().unwrap_or_default();
                assert!(m.starts_with("scrittura") || m.starts_with("feature"), "byte {k} = {v:#x}: {m}");
            }
        }
    }
}
