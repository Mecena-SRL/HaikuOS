//! Il firmware del produttore, coi file veri (`firmware/bluetooth`) e un controller finto severo per marca: tiene
//! quello che riceve, rifiuta ciò che nel suo stato non capirebbe, e parte solo se il programma c'è tutto.
use blake2::{Blake2s256, Digest};
use haiku_bt::vendor::{Ask, Done, Loader, Setup, INTEL};
use std::collections::VecDeque;

/// Un archivio aperto, come fa il kernel.
fn files(name: &str) -> Vec<(String, Vec<u8>)> {
    let read = |d: &str| std::fs::read(format!("../firmware/bluetooth/{d}{name}.tar.lzma")).ok();
    let Some(b) = read("").or_else(|| read("pacco/")) else { return vec![] };
    let t = haiku_scarta::lzma::apri(&[&b[..5], &b[13..]].concat(), 16 << 20).unwrap();
    let (mut at, mut v) = (0, vec![]);
    while t.get(at).is_some_and(|c| *c != 0) {
        let text = |r: std::ops::Range<usize>| String::from_utf8(t[at + r.start..at + r.end].iter().copied().take_while(|c| *c != 0).collect()).unwrap();
        let n = usize::from_str_radix(text(124..135).trim(), 8).unwrap();
        v.push((text(0..100), t[at + 512..at + 512 + n].to_vec()));
        at += 512 + n.div_ceil(512) * 512;
    }
    v
}

fn file(archive: &str, name: &str) -> Vec<u8> {
    files(archive).into_iter().find(|f| f.0 == name).unwrap_or_else(|| panic!("manca {name}")).1
}

fn complete(room: u8, op: u16, ret: &[u8]) -> Vec<u8> {
    [&[0x0E, 3 + ret.len() as u8, room][..], &op.to_le_bytes(), ret].concat()
}

/// Un controller: a comandi e pacchetti risponde con eventi, a ogni richiesta sua coi byte o rifiutando.
trait Chip {
    fn command(&mut self, op: u16, p: &[u8]) -> Vec<Vec<u8>>;
    fn bulk(&mut self, _: &[u8]) -> Vec<Vec<u8>> {
        panic!("dati non attesi")
    }
    fn read(&mut self, _: Setup, _: usize) -> Option<Vec<u8>> {
        None
    }
    fn write(&mut self, s: Setup, _: &[u8]) -> bool {
        panic!("richiesta non attesa {s:x?}")
    }
    fn at(&mut self, _: u64) {}
}

/// Fa parlare i due: ogni giro 50 µs, e un evento arriva due giri dopo.
fn play(c: &mut dyn Chip, vid: u16, pid: u16) -> (Done, u64) {
    let (mut l, mut events, mut now) = (Loader::new(vid, pid, files), VecDeque::new(), 0u64);
    loop {
        c.at(now);
        while let Some(a) = l.ask(|_| true) {
            let e = match a {
                Ask::Command(m) => {
                    assert_eq!(m.len(), 3 + m[2] as usize);
                    c.command(u16::from_le_bytes([m[0], m[1]]), &m[3..])
                }
                Ask::Bulk(m) => c.bulk(&m),
                Ask::Read(s, n) => (l.answer(c.read(s, n)), vec![]).1,
                Ask::Write(s, d) => (l.answer(c.write(s, &d).then(Vec::new)), vec![]).1,
            };
            events.extend(e.into_iter().map(|e| (now + 100, e)));
        }
        while events.front().is_some_and(|e| e.0 <= now) {
            l.event(&events.pop_front().unwrap().1);
        }
        if let Some(r) = l.turn(now) {
            assert!(l.ask(|_| true).is_none() || r.is_err(), "ha finito con qualcosa ancora da mandare");
            return (r, now);
        }
        now += 50;
        assert!(now < 60_000_000, "non finisce");
    }
}

/// Un Intel dagli 8260 in poi, acceso senza programma.
struct Intel {
    version: Vec<u8>,
    boot: Vec<u8>,
    sfi: Vec<u8>,
    ddc: Vec<u8>,
    /// Intestazione, chiave e firma nel file, e dove comincia il programma.
    head: Vec<std::ops::Range<usize>>,
    body: usize,
    /// Quanti pezzi insieme, e quanti ne ha senza averli ancora riscontrati.
    room: u8,
    held: usize,
    got: [Vec<u8>; 6],
    order: Vec<u8>,
    told: bool,
    up: bool,
    conf: Vec<u8>,
    /// Guasto: il programma arriva rovinato.
    bad: bool,
}

impl Intel {
    fn new(version: Vec<u8>, revision: u16, archive: &str, name: &str, ecdsa: bool) -> Intel {
        let old = version.len() == 9;
        let r = revision.to_le_bytes();
        Intel {
            version,
            boot: [&[0, 0, 0, r[0], r[1]][..], &[0; 17]].concat(),
            sfi: file(archive, &format!("{name}.sfi")),
            ddc: if name.ends_with("-iml") { vec![] } else { file(archive, &format!("{name}.ddc")) },
            // Gli Scorpius hanno due firme.
            head: if name.contains("02a2") {
                vec![0..128, 128..224, 224..320, 320..372, 372..2116]
            } else if ecdsa {
                vec![644..772, 772..868, 868..964]
            } else {
                vec![0..128, 128..384, 388..644]
            },
            body: if name.contains("02a2") { 2116 } else if old { 644 } else { 964 },
            room: 1,
            held: 0,
            got: Default::default(),
            order: vec![],
            told: false,
            up: false,
            conf: vec![],
            bad: false,
        }
    }

    fn whole(&self) -> bool {
        // Tipo 0 intestazione, 3 chiave, 2 firma, 5 e 4 l'altra chiave e l'altra firma, 1 programma: in
        // quest'ordine, e tutti interi.
        let kinds = &[0, 3, 2, 5, 4][..self.head.len()];
        self.order[..] == [kinds, &[1]].concat()[..] && kinds.iter().zip(&self.head).all(|(k, r)| self.got[*k as usize] == self.sfi[r.clone()]) && self.got[1] == self.sfi[self.body..]
    }
}

impl Chip for Intel {
    fn command(&mut self, op: u16, p: &[u8]) -> Vec<Vec<u8>> {
        match (op, self.up) {
            (0xFC05, _) => {
                assert_eq!(p, [0xFF]);
                vec![complete(1, op, &[&[0], &self.version[..]].concat())]
            }
            (0xFC0D, false) => vec![complete(1, op, &[&[0], &self.boot[..]].concat())],
            (0xFC01, false) => {
                assert!(self.told, "riparte prima di avere tutto");
                // Da dove si parte: l'unico comando 0xFC0E del programma, cercato qui per conto suo.
                let mut at = self.body;
                while self.sfi[at..at + 2] != [0x0E, 0xFC] {
                    at += 3 + self.sfi[at + 2] as usize;
                }
                assert_eq!(p, [&[0, 1, 0, 1], &self.sfi[at + 3..at + 7]].concat());
                self.up = true;
                // Poi altri eventi, che non sono quello.
                vec![vec![0xFF, 2, 0x17, 0], vec![0xFF, 7, 2, 0, 0, 0, 0, 0, 0]]
            }
            (0xFC8B, true) => {
                assert_eq!(p.len(), 1 + p[0] as usize);
                self.conf.extend(p);
                vec![complete(1, op, &[0])]
            }
            _ => vec![complete(1, op, &[1])],
        }
    }

    fn bulk(&mut self, b: &[u8]) -> Vec<Vec<u8>> {
        assert_eq!(b[..2], [0x09, 0xFC]);
        assert_eq!(b.len(), 3 + b[2] as usize);
        let (kind, d) = (b[3], &b[4..]);
        assert!(!self.up && kind < 6 && (kind != 1 || d.len() % 4 == 0));
        if self.order.last() != Some(&kind) {
            self.order.push(kind);
        }
        self.got[kind as usize].extend(d);
        self.held += 1;
        assert!(self.held <= self.room as usize, "{} pezzi insieme", self.held);
        vec![]
    }

    fn at(&mut self, _: u64) {}
}

/// Chi tiene i pezzi e li riscontra al giro dopo: così si vede quanti ne arrivano insieme.
struct Late(Intel);

impl Chip for Late {
    fn command(&mut self, op: u16, p: &[u8]) -> Vec<Vec<u8>> {
        self.0.command(op, p)
    }
    fn bulk(&mut self, b: &[u8]) -> Vec<Vec<u8>> {
        let c = &mut self.0;
        c.bulk(b);
        // Riscontrati tutti insieme quando ha le mani piene, o all'ultimo pezzo.
        let end = c.got[1].len() == c.sfi.len() - c.body;
        let full = c.held == c.room as usize || end || c.got[1].is_empty();
        let mut v = vec![];
        if full {
            let n = std::mem::take(&mut c.held);
            // Da qui ne prende di più.
            c.room = 4;
            v = vec![complete(c.room, 0xFC09, &[0]); n];
        }
        if end {
            c.told = c.whole() && !c.bad;
            // A volte lo dice prima di riscontrare l'ultimo.
            v.insert(0, vec![0xFF, 5, 6, !c.told as u8, 0x09, 0xFC, 0]);
        }
        v
    }
}

fn old(variant: u8, revision: u8, fw: u8) -> Vec<u8> {
    vec![0x37, variant, revision, 6, fw, 0, 1, 20, 0]
}

/// La versione degli AX210 e dopo: campi (tipo, lunghezza, valore), anche alcuni che non ci servono.
fn new(cnvi: u32, cnvr: u32, ecdsa: u8, image: u8) -> Vec<u8> {
    variant(0x17, cnvi, cnvr, ecdsa, image, "")
}

fn variant(v: u32, cnvi: u32, cnvr: u32, ecdsa: u8, image: u8, id: &str) -> Vec<u8> {
    let field = |t: u8, v: &[u8]| [&[t, v.len() as u8], v].concat();
    [field(0x10, &cnvi.to_le_bytes()), field(0x11, &cnvr.to_le_bytes()), field(0x12, &(v << 16 | 0x3700).to_le_bytes()), field(0x1C, &[image]), field(0x2F, &[ecdsa]), field(0x30, &[1, 2, 3, 4, 5, 6]), field(0x50, id.as_bytes())].concat()
}

/// Il numero di un pezzo Intel dal nome del suo file: 0x0041 viene da 0x0..0410.
fn top(name: u32) -> u32 {
    (name >> 12 & 0xF) | (name & 0xFF) << 4 | (name >> 8 & 0xF) << 24
}

#[test]
fn intel() {
    let models = [
        (old(0x0B, 0, 0), 5, "intel-8", "ibt-11-5", false),
        (old(0x0C, 0, 0), 16, "intel-8", "ibt-12-16", false),
        (old(0x11, 0, 1), 0, "intel-9", "ibt-17-0-1", false),
        (old(0x12, 16, 1), 0, "intel-9", "ibt-17-16-1", false),
        (old(0x13, 0, 4), 0, "intel-ax200", "ibt-19-0-4", false),
        (old(0x13, 240, 4), 0, "intel-ax200", "ibt-19-0-4", false),
        (old(0x14, 1, 3), 0, "intel-ax200", "ibt-20-1-3", false),
        (old(0x14, 1, 4), 0, "intel-ax200", "ibt-20-1-4", false),
        (new(top(0x0041), top(0x0041), 1, 1), 0, "intel-ax210", "ibt-0041-0041", true),
        (new(top(0x1040), top(0x4150), 1, 1), 0, "intel-ax210", "ibt-0040-0041", true),
        (new(top(0x0040), top(0x0041), 0, 1), 0, "intel-ax210", "ibt-0040-0041", false),
        (new(top(0x0180), top(0x0041), 1, 1), 0, "intel-ax210", "ibt-0180-0041", true),
        (new(top(0x0291), top(0x0291), 1, 1), 0, "intel-be200", "ibt-0291-0291", true),
        (variant(0x1D, top(0x0093), top(0x4150), 1, 1, ""), 0, "intel-ax211", "ibt-0093-0041", true),
        (variant(0x18, top(0x1040), top(0x1020), 1, 1, ""), 0, "intel-ax211", "ibt-0040-1020", true),
        (variant(0x1D, top(0x0093), top(0x0291), 1, 1, ""), 0, "intel-be201", "ibt-0093-0291", true),
    ];
    for (version, revision, archive, name, ecdsa) in models {
        let mut c = Late(Intel::new(version, revision, archive, name, ecdsa));
        let (r, us) = play(&mut c, INTEL, 0x0032);
        assert_eq!(r, Ok(Some(format!("{name}.sfi"))));
        assert!(c.0.up && c.0.conf == c.0.ddc, "{name}: regolazioni");
        println!("{name}: {} byte in {} ms", c.0.sfi.len(), us / 1000);
    }
    // Già in piedi (riavvio senza spegnere): non si tocca.
    for v in [vec![0x37, 0x14, 1, 0x23, 3, 0, 1, 20, 0], new(top(0x0041), top(0x0041), 1, 3)] {
        let mut c = Late(Intel::new(v, 0, "intel-9", "ibt-17-0-1", false));
        assert_eq!(play(&mut c, INTEL, 0x0029).0, Ok(None));
        assert!(c.0.order.is_empty());
    }
    // Un programma rovinato lo rifiuta lui; uno che non abbiamo lo diciamo noi.
    let mut c = Late(Intel { bad: true, ..Intel::new(old(0x14, 1, 3), 0, "intel-ax200", "ibt-20-1-3", false) });
    assert!(play(&mut c, INTEL, 0x0029).0.unwrap_err().contains("rifiutato"));
    let mut c = Late(Intel::new(new(top(0x00A0), top(0x0291), 1, 1), 0, "intel-9", "ibt-17-0-1", false));
    assert_eq!(play(&mut c, INTEL, 0x0037).0, Err("manca ibt-00a0-0291".into()));
}

/// Un Intel in due tempi: col primo programma riparte, dice come è collegato e ne vuole un altro.
struct Halves(Late, Option<Intel>);

impl Chip for Halves {
    fn command(&mut self, op: u16, p: &[u8]) -> Vec<Vec<u8>> {
        let r = self.0.command(op, p);
        if op == 0xFC01 {
            if let Some(next) = self.1.take() {
                self.0 .0 = next;
            }
        }
        r
    }
    fn bulk(&mut self, b: &[u8]) -> Vec<Vec<u8>> {
        self.0.bulk(b)
    }
}

#[test]
fn intel_due_tempi() {
    for (v, a, b, id, name) in [
        (0x1E, 0x0190, 0x0291, "usb\0\0", "ibt-0190-0291"),
        // Uno che non dice come è collegato: qui è sempre USB.
        (0x1E, 0x0190, 0x0291, "", "ibt-0190-0291"),
        (0x22, 0x0190, 0x0041, "usb", "ibt-0190-0041"),
        (0x22, 0x1190, 0x0041, "usb", "ibt-0190-0041"),
        (0x20, 0x02A2, 0x01A1, "usb", "ibt-02a2-01a1"),
        (0x20, 0x02A2, 0x01A1, "", "ibt-02a2-01a1"),
    ] {
        let (archive, last) = if a == 0x02A2 { ("intel-02a2", name.to_string()) } else { ("intel-0190", format!("{name}-usb")) };
        let stage = |image, id, name: &str| Intel::new(variant(v, top(a), top(b), 1, image, id), 0, archive, name, true);
        let first = || Late(stage(1, "", &format!("{name}-iml")));
        let mut c = Halves(first(), Some(stage(2, id, &last)));
        let (r, us) = play(&mut c, INTEL, 0x0037);
        assert_eq!(r, Ok(Some(format!("{last}.sfi"))));
        assert!(c.1.is_none() && c.0 .0.up && c.0 .0.conf == c.0 .0.ddc && !c.0 .0.ddc.is_empty(), "{last}");
        println!("{last}: {} byte in {} ms", c.0 .0.sfi.len(), us / 1000);
        // Il primo c'è già (riavvio a metà); il secondo arriva rovinato; dopo il primo torna da capo.
        let mut c = Late(stage(2, id, &last));
        assert_eq!(play(&mut c, INTEL, 0x0037).0, Ok(Some(format!("{last}.sfi"))));
        let mut c = Halves(first(), Some(Intel { bad: true, ..stage(2, id, &last) }));
        assert!(play(&mut c, INTEL, 0x0037).0.unwrap_err().contains("rifiutato"));
        let mut c = Halves(first(), Some(stage(1, "", &last)));
        assert_eq!(play(&mut c, INTEL, 0x0037).0, Err("il controller non è partito".into()));
    }
}

/// Un Intel 7260 o 7265: il file dice comandi e risposte, lui le dà solo se i comandi sono quelli, in fila.
struct Old {
    version: Vec<u8>,
    script: Vec<u8>,
    at: usize,
    maker: bool,
    on: Option<u8>,
    /// Guasto: dal byte `.0` in poi risponde altro.
    lies: usize,
}

impl Chip for Old {
    fn command(&mut self, op: u16, p: &[u8]) -> Vec<Vec<u8>> {
        let (b, c) = (&self.script, [&[1][..], &op.to_le_bytes(), &[p.len() as u8], p].concat());
        // Il file può contenere anche l'uscita dal modo del produttore: allora è un comando come gli altri.
        if !b[self.at..].starts_with(&c) {
            return match op {
                0x0C03 => vec![complete(1, op, &[0])],
                0xFC05 => vec![complete(1, op, &[&[0], &self.version[..]].concat())],
                0xFC11 => {
                    (self.maker, self.on) = (p[0] == 1, (p[0] == 0).then_some(p[1]));
                    vec![complete(1, op, &[0])]
                }
                _ => panic!("{op:04x} fuori posto"),
            };
        }
        assert!(self.maker);
        self.at += c.len();
        let mut v = vec![];
        while b.get(self.at) == Some(&2) {
            let n = 2 + b[self.at + 2] as usize;
            let mut e = b[self.at + 1..self.at + 1 + n].to_vec();
            if self.at >= self.lies {
                e[n - 1] ^= 1;
            }
            v.push(e);
            self.at += 1 + n;
        }
        v
    }
}

#[test]
fn intel_7260() {
    for (v, name) in [
        (vec![0x37, 7, 0x10, 1, 0x80, 2, 3, 0xD, 0], "ibt-hw-37.7.10-fw-1.80.2.3.d.bseq"),
        (vec![0x37, 8, 0x10, 0x22, 0x50, 0x19, 0x14, 0xF, 0], "ibt-hw-37.8.10-fw-22.50.19.14.f.bseq"),
        // Una versione di cui non c'è il file suo: quello di tutti.
        (vec![0x37, 7, 0x10, 1, 9, 9, 9, 0xD, 0], "ibt-hw-37.7.bseq"),
        (vec![0x37, 8, 0x10, 1, 9, 9, 9, 0xD, 0], "ibt-hw-37.8.bseq"),
    ] {
        let script = file("intel-7", name);
        let patch = script.windows(3).any(|w| w == [1, 0x8E, 0xFC]);
        let mut c = Old { version: v.clone(), script, at: 0, maker: false, on: None, lies: usize::MAX };
        assert_eq!(play(&mut c, INTEL, 0x0A2A).0, Ok(Some(name.into())));
        assert_eq!((c.at, c.on), (c.script.len(), Some(if patch { 2 } else { 0 })), "{name}");
        // Una risposta diversa: si esce buttando la correzione.
        let mut c = Old { at: 0, maker: false, on: None, lies: c.script.len() / 2, ..c };
        assert!(play(&mut c, INTEL, 0x0A2A).0.is_err());
        assert_eq!((c.maker, c.on), (false, Some(1)));
        // Corretto da prima.
        let mut c = Old { version: [&v[..8], &[0x2F]].concat(), at: 0, on: None, ..c };
        assert_eq!((play(&mut c, INTEL, 0x0A2A).0, c.on), (Ok(None), None));
    }
}

/// Un Realtek: la ROM dice chi è, e dopo il programma dice altri numeri.
struct Realtek {
    who: (u16, u16, u8),
    rom: u8,
    key: u8,
    got: Vec<u8>,
    n: usize,
    done: bool,
}

impl Chip for Realtek {
    fn command(&mut self, op: u16, p: &[u8]) -> Vec<Vec<u8>> {
        let (lmp, rev, ver) = self.who;
        let ret = match op {
            0x0C03 => vec![0],
            0x1001 => [&[0, ver][..], &rev.to_le_bytes(), &[ver, 0x5D, 0], &lmp.to_le_bytes()].concat(),
            0xFC6D => vec![0, self.rom],
            0xFC61 => (assert_eq!(p, [0x10, 0xA4, 0x0D, 0, 0xB0]), vec![0, self.key, 0]).1,
            0xFC20 => {
                assert!(!self.done && p.len() <= 253);
                let last = p[0] & 0x80 != 0;
                // 0, 1..127, e poi di nuovo da 1.
                let want = if self.n < 128 { self.n } else { (self.n - 128) % 127 + 1 };
                assert_eq!((p[0] & 0x7F) as usize, want);
                assert!(last || p.len() == 253);
                self.got.extend(&p[1..]);
                (self.n, self.done) = (self.n + 1, last);
                vec![0, p[0]]
            }
            _ => vec![1],
        };
        vec![complete(1, op, &ret)]
    }
}

/// Ciò che arriva al chip è quello che gli manderebbe `rtlbtfw` di FreeBSD: byte e impronta (BLAKE2s, i primi 8
/// byte) presi dal suo codice C con gli stessi file, programma e regolazioni insieme.
#[test]
fn realtek() {
    for (who, rom, name, bytes, print) in ORIGINAL {
        let mut c = Realtek { who, rom, key: 0, got: vec![], n: 0, done: false };
        assert_eq!(play(&mut c, 0x0BDA, 0).0, Ok(Some(name.to_string())), "{who:x?}");
        let d = Blake2s256::digest(&c.got);
        assert!(c.done);
        assert_eq!((c.got.len(), format!("{:x}", d)[..16].to_string()), (bytes, print.to_string()), "{name} ROM {rom}");
    }
    // Una ROM che il file non conosce, e un chip già a posto.
    let mut c = Realtek { who: (0x8852, 0x0B, 0x0B), rom: 9, key: 0, got: vec![], n: 0, done: false };
    assert!(play(&mut c, 0x13D3, 0).0.unwrap_err().contains("ROM"));
    let mut c = Realtek { who: (0x9A6B, 0xDFC6, 0x0B), ..c };
    assert_eq!(play(&mut c, 0x0BDA, 0).0, Ok(None));
    assert!(c.got.is_empty());
}

include!("realtek.in");

/// Un MediaTek: senza programma non capisce HCI, e la risposta ai comandi suoi la tiene finché non la si prende.
struct Mediatek {
    id: u32,
    small: bool,
    fw: Vec<u8>,
    /// Le sezioni che ha già, e quante volte dice di aspettare.
    has: Vec<usize>,
    wait: usize,
    now: u64,
    ready: Option<(u64, Vec<u8>)>,
    section: Option<(usize, usize)>,
    pipes: bool,
    on: bool,
}

impl Mediatek {
    fn u32(&self, at: usize) -> usize {
        u32::from_le_bytes(self.fw[at..at + 4].try_into().unwrap()) as usize
    }
    /// Le sezioni che hanno qualcosa: dove e quanto.
    fn sections(&self) -> Vec<(usize, usize, usize)> {
        (0..self.u32(44)).map(|k| (k, self.u32(100 + 64 * k), self.u32(112 + 64 * k))).filter(|s| s.2 > 0).collect()
    }
}

impl Chip for Mediatek {
    fn at(&mut self, now: u64) {
        self.now = now;
    }
    fn command(&mut self, op: u16, p: &[u8]) -> Vec<Vec<u8>> {
        assert_eq!(op, 0xFC6F, "non lo capisce ancora");
        assert!(self.ready.is_none(), "la risposta di prima non è stata presa");
        assert_eq!((p[0], u16::from_le_bytes([p[2], p[3]]) as usize), (1, p.len() - 4));
        let (flag, d) = (p[4], &p[5..]);
        let r = match (p[1], flag) {
            (1, 0) => {
                let (k, ..) = *self.sections().iter().find(|s| self.fw[108 + 64 * s.0..160 + 64 * s.0] == d[1..]).expect("sezione sconosciuta");
                assert_eq!(d[0], 0);
                assert!(self.section.is_none());
                if self.wait > 0 {
                    self.wait -= 1;
                    1
                } else if self.has.contains(&k) {
                    2
                } else {
                    self.section = Some((k, 0));
                    0
                }
            }
            (1, _) => {
                let (k, at) = self.section.expect("dati senza sezione");
                let (_, from, len) = *self.sections().iter().find(|s| s.0 == k).unwrap();
                assert_eq!(flag, if at == 0 { 1 } else if at + d.len() == len { 3 } else { 2 });
                assert_eq!(self.fw[from + at..from + at + d.len()], *d, "byte sbagliati");
                self.section = Some((k, at + d.len()));
                if at + d.len() == len {
                    self.section = None;
                    self.has.push(k);
                }
                0
            }
            (6, 0) => {
                assert!(d == [1] && self.pipes && self.has.len() == self.sections().len());
                self.on = true;
                0
            }
            x => panic!("passo sconosciuto {x:?}"),
        };
        self.ready = Some((self.now + 200, vec![0xE4, 5, 2, p[1], 1, 0, r]));
        vec![]
    }
    fn read(&mut self, s: Setup, n: usize) -> Option<Vec<u8>> {
        let reg = |v: u32| Some(v.to_le_bytes().to_vec());
        match s {
            (0xC0, 0x63, 0x7001, 0x0200) => reg(self.id),
            (0xC0, 0x63, 0x8002, 0x1004) => reg(if self.id == 0x7961 { 0x8A00_0001 } else { 0 }),
            (0xC0, 0x63, 0x7001, 0x0020) => reg(if self.small { 0x80 } else { 0 }),
            (0xC0, 1, 48, 0) => {
                assert_eq!(n, 64);
                // Prima che ci sia: niente byte.
                Some(self.ready.take_if(|r| r.0 <= self.now).map(|r| r.1).unwrap_or_default())
            }
            _ => None,
        }
    }
    fn write(&mut self, s: Setup, d: &[u8]) -> bool {
        self.pipes = s == (0x5E, 2, 0x7401, 0x1890) && d == [1, 0, 1, 0];
        self.pipes
    }
}

#[test]
fn mediatek() {
    for (id, archive, name) in [
        (0x7961, "mt7961", "BT_RAM_CODE_MT7961_1_2_hdr.bin"),
        (0x7961, "mt7920", "BT_RAM_CODE_MT7961_1a_2_hdr.bin"),
        (0x7902, "mt7902", "BT_RAM_CODE_MT7902_1_1_hdr.bin"),
        (0x7922, "mt7922", "BT_RAM_CODE_MT7922_1_1_hdr.bin"),
        (0x7925, "mt7925", "BT_RAM_CODE_MT7925_1_1_hdr.bin"),
    ] {
        let fw = file(archive, name);
        let new = || Mediatek { id, small: archive == "mt7920", fw: fw.clone(), has: vec![], wait: 0, now: 0, ready: None, section: None, pipes: false, on: false };
        let mut c = new();
        let (r, us) = play(&mut c, 0x0489, 0);
        assert_eq!((r, c.on), (Ok(Some(name.into())), true));
        println!("{name}: {} byte in {} ms", fw.len(), us / 1000);
        // Una sezione l'ha già messa il Wi-Fi, e sull'altra sta ancora lavorando.
        let mut c = Mediatek { has: vec![0], wait: 3, ..new() };
        assert_eq!((play(&mut c, 0x0E8D, 0).0, c.on), (Ok(Some(name.into())), true));
        let mut c = Mediatek { has: c.has, ..new() };
        assert_eq!((play(&mut c, 0x13D3, 0).0, c.on), (Ok(None), true));
        let mut c = Mediatek { wait: 99, ..new() };
        assert_eq!((play(&mut c, 0x13D3, 0).0, c.on), (Err("il chip è occupato".into()), false));
    }
}

/// Un MT7663 o MT7668: la memoria va accesa prima di scriverci, e dopo il programma ci mette un po'.
struct Vecchio {
    id: u32,
    /// Dove dice chi è: nel posto dei primi o in quello di tutti.
    early: bool,
    fw: Vec<u8>,
    got: usize,
    power: bool,
    loaded: bool,
    /// Quante volte dice che si sta accendendo.
    slow: usize,
    on: bool,
    sleep: bool,
    reply: Option<Vec<u8>>,
}

impl Chip for Vecchio {
    fn command(&mut self, op: u16, p: &[u8]) -> Vec<Vec<u8>> {
        if op == 0xFC7A {
            assert!(self.on && p == [5, 0x40, 6, 0x40, 6, 0, 0]);
            self.sleep = true;
            return vec![complete(1, op, &[0])];
        }
        assert_eq!((op, p[0], u16::from_le_bytes([p[2], p[3]]) as usize), (0xFC6F, 1, p.len() - 4));
        assert!(self.reply.is_none());
        let d = &p[5..];
        let r: &[u8] = match (p[1], p[4]) {
            (0x17, 1) => &[if self.loaded { 0 } else { 2 }],
            (6, 3) => (self.power = d == [1], &[0]).1,
            (1, place) => {
                let left = self.fw.len() - 30 - self.got;
                assert!(self.power && place == if self.got == 0 { 1 } else if left <= 250 { 3 } else { 2 });
                assert_eq!(self.fw[30 + self.got..][..d.len()], *d, "byte sbagliati");
                self.got += d.len();
                &[0]
            }
            (7, 4) => {
                assert_eq!(self.got, self.fw.len() - 30, "riparte prima di avere tutto");
                self.loaded = true;
                &[0]
            }
            (6, 4) if self.on => &[0, 4, 4],
            (6, 4) if self.slow > 0 => {
                self.slow -= 1;
                &[0, 4, 0x20]
            }
            (6, 4) => &[0, 0, 0],
            (6, 0) => {
                assert!(self.loaded && d == [1]);
                self.on = true;
                &[0]
            }
            x => panic!("passo sconosciuto {x:?}"),
        };
        self.reply = Some([&[0xE4, 5, 2, p[1], 1, 0], r].concat());
        vec![]
    }
    fn read(&mut self, s: Setup, _: usize) -> Option<Vec<u8>> {
        match s {
            (0xC0, 0x63, 0x8000, 0x0008) => Some(if self.early { self.id } else { 0 }.to_le_bytes().into()),
            (0xC0, 0x63, 0x7001, 0x0200) if !self.early => Some(self.id.to_le_bytes().into()),
            (0xC0, 1, 48, 0) => Some(self.reply.take().unwrap_or_default()),
            _ => None,
        }
    }
}

#[test]
fn mediatek_vecchi() {
    for (id, early) in [(0x7663, true), (0x7668, true), (0x7668, false)] {
        let name = format!("mt{id:x}pr2h.bin");
        let new = || Vecchio { id, early, fw: file("mt7668", &name), got: 0, power: false, loaded: false, slow: 3, on: false, sleep: false, reply: None };
        let mut c = new();
        let (r, us) = play(&mut c, 0x0E8D, 0x7668);
        assert_eq!((r, c.on, c.sleep), (Ok(Some(name.clone())), true, true));
        println!("{name}: {} byte in {} ms", c.fw.len(), us / 1000);
        // Già caricato, e già acceso; e uno che non finisce mai.
        let mut c = Vecchio { loaded: true, ..new() };
        assert_eq!((play(&mut c, 0x0489, 0).0, c.on, c.got), (Ok(None), true, 0));
        let mut c = Vecchio { loaded: true, on: true, ..new() };
        assert_eq!((play(&mut c, 0x0489, 0).0, c.got), (Ok(None), 0));
        let mut c = Vecchio { slow: usize::MAX, ..new() };
        assert!(play(&mut c, 0x0489, 0).0.unwrap_err().contains("accendersi"));
    }
}

/// Un Qualcomm: HCI lo capisce già, ma vuole il programma e poi le regolazioni.
struct Qualcomm {
    rom: u32,
    ram: u32,
    board: Option<u16>,
    mute: bool,
    /// Il file che si aspetta, quanto di testa va nella richiesta, quanto ne ha.
    want: Vec<(&'static str, usize)>,
    /// Il primo di quei file.
    file: Vec<u8>,
    got: Vec<u8>,
    body_from: u64,
    now: u64,
    state: u8,
    build: u32,
}

impl Qualcomm {
    fn check(&mut self) {
        if self.got.len() == self.want[0].1 {
            self.file = file(if self.rom < 0x302 { "qualcomm-2" } else { "qualcomm" }, self.want[0].0);
        }
        assert!(self.file.starts_with(&self.got), "{}: byte sbagliati", self.want[0].0);
        if self.file == self.got {
            self.state |= if self.want.len() == 2 { 0x80 } else { 0x40 };
            self.want.remove(0);
            self.got.clear();
        }
    }
}

impl Chip for Qualcomm {
    fn at(&mut self, now: u64) {
        self.now = now;
    }
    fn command(&mut self, op: u16, _: &[u8]) -> Vec<Vec<u8>> {
        match op {
            _ if self.mute => vec![],
            0x0C03 => vec![complete(1, op, &[0])],
            _ => vec![complete(1, op, &[0, 12, 0, 0, 12, 0x1D, 0, 0, 0])],
        }
    }
    fn read(&mut self, s: Setup, _: usize) -> Option<Vec<u8>> {
        assert!(self.got.is_empty(), "a metà di un file");
        let (chip, machine) = self.board.map_or((0, 0), |b| ((b >> 8) as u8, b as u8));
        match s {
            (0xC0, 9, 0, 0) => Some([&self.rom.to_le_bytes()[..], &self.build.to_le_bytes(), &self.ram.to_le_bytes(), &[chip, machine, 0, if self.board.is_some() { 0x80 } else { 0 }], &[0; 4]].concat()),
            (0xC0, 5, 0, 0) => Some(vec![self.state]),
            _ => None,
        }
    }
    fn write(&mut self, s: Setup, d: &[u8]) -> bool {
        assert_eq!((s, d.len()), ((0x40, 1, 0, 0), self.want[0].1));
        self.got.extend(d);
        self.body_from = self.now + 20_000;
        self.check();
        true
    }
    fn bulk(&mut self, d: &[u8]) -> Vec<Vec<u8>> {
        assert!(!self.got.is_empty() && self.now >= self.body_from, "la pipe non è pronta");
        self.got.extend(d);
        self.check();
        vec![]
    }
}

#[test]
fn qualcomm() {
    for (rom, ram, board, program, conf) in [
        (0x200, 0, None, ("rampatch_usb_00000200.bin", 28), "nvm_usb_00000200.bin"),
        (0x201, 0, None, ("rampatch_usb_00000200.bin", 28), "nvm_usb_00000200.bin"),
        (0x300, 0, None, ("rampatch_usb_00000300.bin", 28), "nvm_usb_00000300.bin"),
        (0x302, 0, None, ("rampatch_usb_00000302.bin", 28), "nvm_usb_00000302.bin"),
        (0x13_0200, 0, None, ("rampatch_usb_00130200.bin", 40), "nvm_usb_00130200.bin"),
        (0x13_0200, 0, Some(0x107), ("rampatch_usb_00130200.bin", 40), "nvm_usb_00130200_0107.bin"),
        (0x13_0200, 0, Some(0x110), ("rampatch_usb_00130200.bin", 40), "nvm_usb_00130200_0104.bin"),
        (0x13_0201, 0x400C_1211, Some(0x10A), ("rampatch_usb_00130201.bin", 40), "nvm_usb_00130201_gf.bin"),
        (0x13_0201, 0, Some(0x303), ("rampatch_usb_00130201.bin", 40), "nvm_usb_00130201.bin"),
        (0x19_0200, 0, Some(0x10C), ("rampatch_usb_00190200.bin", 40), "nvm_usb_00190200_0104.bin"),
        (0x19_0200, 0, Some(0x111), ("rampatch_usb_00190200.bin", 40), "nvm_usb_00190200_0111.bin"),
        (0x19_0200, 0, Some(0x777), ("rampatch_usb_00190200.bin", 40), "nvm_usb_00190200.bin"),
    ] {
        for mute in [false, true] {
            let new = || Qualcomm { rom, ram, board, mute, want: vec![program, (conf, 4)], file: vec![], got: vec![], body_from: 0, now: 0, state: 0, build: 0 };
            let mut c = new();
            assert_eq!((play(&mut c, 0x0CF3, 0).0, c.state), (Ok(Some(program.0.into())), 0xC0));
            // Con tutto a posto, e con un programma più nuovo del nostro in ROM.
            let mut c = Qualcomm { state: 0xC0, ..new() };
            assert_eq!((play(&mut c, 0x0CF3, 0).0, c.want.len()), (Ok(None), 2));
            let mut c = Qualcomm { build: 0xFFFF, want: vec![(conf, 4)], ..new() };
            assert_eq!((play(&mut c, 0x0CF3, 0).0, c.state), (Ok(Some(conf.into())), 0x40));
        }
    }
}

/// Chi non è di queste marche, e chi non risponde a niente: si prova l'avvio di sempre.
#[test]
fn altri() {
    struct Plain(bool);
    impl Chip for Plain {
        fn command(&mut self, op: u16, _: &[u8]) -> Vec<Vec<u8>> {
            let ret: &[u8] = if op == 0x1001 { &[0, 6, 0, 0, 6, 0x0A, 0, 0, 0] } else { &[0] };
            if self.0 { vec![] } else { vec![complete(1, op, ret)] }
        }
    }
    for vid in [0x0A12, 0x0489] {
        assert_eq!(play(&mut Plain(false), vid, 1).0, Ok(None));
        assert_eq!(play(&mut Plain(true), vid, 1).0, Ok(None));
    }
}

/// Gli archivi sono quelli dell'elenco del kernel, che ne controlla misura e impronta.
#[test]
fn elenco() {
    let list = include_str!("../../x86/kernel/src/fwbox.rs");
    let all = ["", "/pacco"].into_iter().flat_map(|d| std::fs::read_dir(format!("../firmware/bluetooth{d}")).unwrap()).map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|x| x == "lzma"));
    let n = all.inspect(|p| {
        let b = std::fs::read(p).unwrap();
        let line = format!("(BLUETOOTH, {:?}, {}, \"{:x}\")", p.file_name().unwrap(), b.len(), Blake2s256::digest(&b));
        assert!(list.contains(&line), "{line}");
    });
    assert_eq!(n.count(), list.matches("(BLUETOOTH, ").count());
}

/// Risposte a caso, tronche o fuori posto, da un controller che dice di essere di una marca: si finisce sempre, e
/// senza panico.
#[test]
fn guasti() {
    struct Mad(u32, usize);
    impl Mad {
        fn below(&mut self, n: u32) -> u32 {
            self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (self.0 >> 8) % n
        }
        fn cut(&mut self, mut v: Vec<u8>) -> Vec<u8> {
            match self.below(6) {
                0 => v.truncate(self.below(v.len() as u32 + 1) as usize),
                1 if !v.is_empty() => {
                    let k = self.below(v.len() as u32) as usize;
                    v[k] = self.below(256) as u8;
                }
                2 => v = (0..self.below(40)).map(|_| self.below(256) as u8).collect(),
                _ => {}
            }
            v
        }
    }
    impl Chip for Mad {
        fn command(&mut self, op: u16, p: &[u8]) -> Vec<Vec<u8>> {
            let who = [(0x8761u16, 0x0Bu16, 0x0Au8), (0x1200, 0x0B, 6), (0x8852, 0x0C, 0x0C), (0x8922, 0x0A, 0x0C)][self.1 % 4];
            let ret = match op {
                0xFC05 => [vec![0], [old(0x14, 1, 3), old(7, 0x10, 1), old(0x0B, 0, 0), new(top(0x0041), top(0x0041), 1, 1), variant(0x1E, top(0x0190), top(0x0291), 1, 1 + (self.0 >> 9) as u8 % 3, "usb"), variant(0x20, top(0x02A2), top(0x01A1), 1, 1, "")][self.1 % 6].clone()].concat(),
                0x1001 if self.1 % 3 == 0 => vec![0, 12, 0, 0, 12, 0x1D, 0, 0, 0],
                0x1001 => [&[0, who.2][..], &who.1.to_le_bytes(), &[who.2, 0x5D, 0], &who.0.to_le_bytes()].concat(),
                0xFC20 => vec![0, p[0]],
                _ => vec![0, 1, 0, 5, 0],
            };
            let room = self.below(4) as u8;
            let e = complete(room, op, &ret);
            vec![self.cut(e)]
        }
        fn bulk(&mut self, _: &[u8]) -> Vec<Vec<u8>> {
            vec![if self.below(500) == 0 { self.cut(vec![0xFF, 5, 6, 0, 9, 0xFC, 0]) } else { complete(4, 0xFC09, &[0]) }]
        }
        fn read(&mut self, s: Setup, _: usize) -> Option<Vec<u8>> {
            let v = match s.1 {
                0x63 if s.3 == 0x0200 => [0x7961u32, 0x7922, 0x7925, 0x7668, 0x7902][self.1 % 5].to_le_bytes().to_vec(),
                1 => vec![0xE4, 5, 2, [1, 6, 7, 0x17][self.below(4) as usize], 1, 0, 0],
                9 => [&[0x13_0200u32, 0x19_0200, 0x302, 0x200][self.1 % 4].to_le_bytes()[..], &[0; 16]].concat(),
                _ => vec![0],
            };
            (self.below(9) > 0).then(|| self.cut(v))
        }
        fn write(&mut self, _: Setup, _: &[u8]) -> bool {
            self.below(9) > 0
        }
    }
    let mut good = [0; 3];
    for k in 0..240 {
        let r = play(&mut Mad(k as u32, k / 3), [INTEL, 0x0BDA, 0x0489][k % 3], 0x0A2A * (k as u16 % 2)).0;
        good[k % 3] += r.is_ok() as usize;
    }
    println!("riusciti lo stesso: {good:?}");
}
