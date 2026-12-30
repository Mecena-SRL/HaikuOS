//! Interprete AML (ACPI) piccolo: carica DSDT e SSDT, valuta i metodi. Basta per la batteria
//! (`_BST`, `_BIF`, `_BIX`), l'alimentatore (`_PSR`), l'EC (`_CRS`, `_REG`) e `_STA`. Niente
//! notifiche, GPE, `Load` a runtime. Sans-io: l'hardware passa da [`Host`].
#![no_std]
extern crate alloc;

pub mod crs;

use alloc::{boxed::Box, collections::BTreeMap, format, string::String, vec, vec::Vec};

pub type Error = &'static str;
type R<T> = Result<T, Error>;

/// Spazi delle OperationRegion che il chiamante serve.
pub const MEM: u8 = 0;
pub const IO: u8 = 1;
/// PCI: `addr` = `_ADR` del dispositivo (dev << 16 | funzione) << 32 | registro (bus 0).
pub const PCI: u8 = 2;
pub const EC: u8 = 3;
pub const CMOS: u8 = 5;

/// Accesso all'hardware: `width` in byte (1, 2, 4, 8).
pub trait Host {
    fn read(&mut self, space: u8, addr: u64, width: u8) -> R<u64>;
    fn write(&mut self, space: u8, addr: u64, width: u8, v: u64) -> R<()>;
    fn sleep(&mut self, _ms: u64) {}
}

#[derive(Clone, Debug, PartialEq)]
pub enum Obj {
    None,
    Int(u64),
    Str(String),
    Buf(Vec<u8>),
    Pkg(Vec<Obj>),
    Method { t: usize, start: usize, end: usize, argc: u8 },
    Region { space: u8, base: u64 },
    Field(Box<Field>),
    BufField { src: Box<Target>, bit: usize, len: usize },
    Device,
    Mutex,
    Event,
    Ref(Box<Target>),
    /// Nome dentro un pacchetto (riferimento a un oggetto).
    Name(Vec<u8>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Null,
    Debug,
    Local(usize),
    Arg(usize),
    Name(Vec<u8>),
    Index(Box<Target>, usize),
    Value(Obj),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Region(Vec<u8>),
    Index(Vec<u8>, Vec<u8>),
    Bank(Vec<u8>, Vec<u8>, u64),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub kind: Kind,
    pub bit: u64,
    pub len: u64,
    /// Larghezza d'accesso in byte e regola di scrittura (0 conserva, 1 uni, 2 zeri).
    pub acc: u8,
    pub rule: u8,
}

/// Stato di una batteria (`_BST` e capacità piena da `_BIF`/`_BIX`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Battery {
    pub percent: u8,
    /// Bit 0 in scarica, bit 1 in carica, bit 2 critica.
    pub state: u8,
    pub rate: u32,
    pub remaining: u32,
    pub full: u32,
}

struct Frame {
    locals: [Obj; 8],
    args: [Obj; 7],
    scope: Vec<u8>,
}

pub struct Aml<H: Host> {
    pub host: H,
    pub ns: BTreeMap<Vec<u8>, Obj>,
    tabs: Vec<Vec<u8>>,
    t: usize,
    pc: usize,
    ones: u64,
    /// 0 normale, 1 Return, 2 Break, 3 Continue.
    flow: u8,
    ret: Obj,
    depth: u32,
    loading: bool,
    /// Blocchi saltati durante il caricamento per un errore.
    pub skipped: u32,
    /// Dove è fallito l'ultimo metodo: percorso e posizione nella tabella.
    pub err_at: Option<(Vec<u8>, usize)>,
    timer: u64,
    /// Dispositivi il cui `_INI` è già stato eseguito.
    begun: Vec<Vec<u8>>,
}

/// `EISAID("PNP0C0A")` → intero come lo scrive iasl.
pub fn eisa(id: &str) -> u32 {
    let b = id.as_bytes();
    let c = |i: usize| b[i].wrapping_sub(0x40) as u32 & 0x1F;
    let hex = u32::from_str_radix(&id[3..7], 16).unwrap_or(0);
    (c(0) << 26 | c(1) << 21 | c(2) << 16 | hex).swap_bytes()
}

/// Percorso "\_SB.BAT0._BST" → segmenti da 4 byte (completati con '_').
pub fn path(s: &str) -> Vec<u8> {
    let mut p = Vec::new();
    for seg in s.trim_start_matches('\\').split('.').filter(|s| !s.is_empty()) {
        let mut b = [b'_'; 4];
        b[..seg.len().min(4)].copy_from_slice(&seg.as_bytes()[..seg.len().min(4)]);
        p.extend_from_slice(&b);
    }
    p
}

fn name_start(b: u8) -> bool {
    matches!(b, b'A'..=b'Z' | b'_' | b'\\' | b'^' | 0x2E | 0x2F)
}

impl<H: Host> Aml<H> {
    pub fn new(host: H) -> Self {
        let mut ns = BTreeMap::new();
        for p in ["\\_SB", "\\_GPE", "\\_PR", "\\_TZ", "\\_SI"] {
            ns.insert(path(p), Obj::Device);
        }
        ns.insert(path("\\_OS"), Obj::Str("Microsoft Windows NT".into()));
        ns.insert(path("\\_REV"), Obj::Int(2));
        ns.insert(path("\\_GL"), Obj::Mutex);
        Aml { host, ns, tabs: Vec::new(), t: 0, pc: 0, ones: u64::MAX, flow: 0, ret: Obj::None, depth: 0, loading: false, skipped: 0, err_at: None, timer: 0, begun: Vec::new() }
    }

    /// Carica una tabella intera (DSDT o SSDT, intestazione compresa).
    pub fn load(&mut self, table: &[u8]) -> R<()> {
        if table.len() < 36 {
            return Err("tabella corta");
        }
        if &table[..4] == b"DSDT" && table[8] < 2 {
            self.ones = u32::MAX as u64;
        }
        let end = (u32::from_le_bytes([table[4], table[5], table[6], table[7]]) as usize).min(table.len());
        self.tabs.push(table[..end].to_vec());
        let (t, pc) = (self.t, self.pc);
        self.t = self.tabs.len() - 1;
        self.pc = 36;
        self.loading = true;
        let mut f = Frame::new(Vec::new(), [const { Obj::None }; 7]);
        let r = self.block(end, &mut f);
        self.loading = false;
        self.flow = 0;
        (self.t, self.pc) = (t, pc);
        r
    }

    /// Valuta l'oggetto `p` (metodo con `args`, oppure valore).
    pub fn eval(&mut self, p: &[u8], args: Vec<Obj>) -> R<Obj> {
        let o = self.ns.get(p).cloned().ok_or("nome assente")?;
        let mut a = [const { Obj::None }; 7];
        for (d, s) in a.iter_mut().zip(args) {
            *d = s;
        }
        match o {
            Obj::Method { .. } => self.call(p, &o, &mut a),
            _ => {
                let mut f = Frame::new(Vec::new(), a);
                self.load_t(&Target::Name(p.to_vec()), &mut f)
            }
        }
    }

    /// Come `eval` ma per un oggetto figlio di `dev`; `None` se manca.
    pub fn child(&mut self, dev: &[u8], name: &str, args: Vec<Obj>) -> Option<R<Obj>> {
        let mut p = dev.to_vec();
        p.extend_from_slice(&path(name));
        self.ns.contains_key(&p).then(|| self.eval(&p, args))
    }

    /// Dispositivi con `_HID` uguale a `hid` (EISAID o stringa) e `_STA` presente.
    pub fn devices(&mut self, hid: &str) -> Vec<Vec<u8>> {
        let (n, s) = (eisa(hid) as u64, hid.as_bytes());
        let keys: Vec<Vec<u8>> = self.ns.keys().filter(|k| k.ends_with(b"_HID")).map(|k| k[..k.len() - 4].to_vec()).collect();
        keys.into_iter()
            .filter(|d| {
                let hit = match self.child(d, "_HID", vec![]) {
                    Some(Ok(Obj::Int(v))) => v == n,
                    Some(Ok(Obj::Str(v))) => v.as_bytes() == s,
                    _ => false,
                };
                hit && !matches!(self.child(d, "_STA", vec![]), Some(Ok(Obj::Int(v))) if v & 1 == 0)
            })
            .collect()
    }

    /// Tutti i dispositivi il cui `_CID` contiene `cid`, senza guardare `_STA`: certi portatili danno
    /// `_HID` e `_STA` giusti solo dopo `_INI` ([`Self::prepare`]).
    pub fn compatible(&mut self, cid: &str) -> Vec<Vec<u8>> {
        let (n, s) = (eisa(cid) as u64, cid.as_bytes());
        let keys: Vec<Vec<u8>> = self.ns.keys().filter(|k| k.ends_with(b"_CID")).map(|k| k[..k.len() - 4].to_vec()).collect();
        let hit = |o: &Obj| match o {
            Obj::Int(v) => *v == n,
            Obj::Str(v) => v.as_bytes() == s,
            _ => false,
        };
        keys.into_iter()
            .filter(|d| match self.child(d, "_CID", vec![]) {
                Some(Ok(Obj::Pkg(p))) => p.iter().any(hit),
                Some(Ok(o)) => hit(&o),
                _ => false,
            })
            .collect()
    }

    /// `_HID` come testo (gli EISAID si traducono), se c'è.
    pub fn hid(&mut self, dev: &[u8]) -> Option<String> {
        match self.child(dev, "_HID", vec![])? {
            Ok(Obj::Str(s)) => Some(s),
            Ok(Obj::Int(v)) => {
                let v = (v as u32).swap_bytes();
                let c = |s: u32| (0x40 + (v >> s & 0x1F) as u8) as char;
                Some(format!("{}{}{}{:04X}", c(26), c(21), c(16), v & 0xFFFF))
            }
            _ => None,
        }
    }

    /// `_STA` dice che c'è (manca = c'è).
    pub fn present(&mut self, dev: &[u8]) -> bool {
        !matches!(self.child(dev, "_STA", vec![]), Some(Ok(Obj::Int(v))) if v & 1 == 0)
    }

    /// Prima di usare `dev`: `_INI` dei dispositivi che lo contengono (sotto `\_SB`, già fatto da
    /// [`Self::init`]) e il suo. Un antenato assente ferma la discesa. Vero se il dispositivo c'è.
    pub fn prepare(&mut self, dev: &[u8]) -> bool {
        for n in (8..=dev.len()).step_by(4) {
            let d = &dev[..n];
            if !matches!(self.ns.get(d), Some(Obj::Device)) {
                continue;
            }
            if n < dev.len() && !self.present(d) {
                return false;
            }
            if !self.begun.iter().any(|x| x == d) {
                self.begun.push(d.to_vec());
                let _ = self.child(d, "_INI", vec![]);
            }
        }
        self.present(dev)
    }

    /// Accende `dev`: le risorse di `_PR0` che non sono già accese, poi `_PS0`.
    pub fn power_on(&mut self, dev: &[u8]) {
        if let Some(Ok(Obj::Pkg(p))) = self.child(dev, "_PR0", vec![]) {
            for o in p {
                let n = match o {
                    Obj::Name(n) => n,
                    Obj::Ref(t) => match *t {
                        Target::Name(n) => n,
                        _ => continue,
                    },
                    _ => continue,
                };
                if !matches!(self.child(&n, "_STA", vec![]), Some(Ok(Obj::Int(1)))) {
                    let _ = self.child(&n, "_ON", vec![]);
                }
            }
        }
        let _ = self.child(dev, "_PS0", vec![]);
    }

    /// `_CRS` di `dev`, già letto.
    pub fn resources(&mut self, dev: &[u8]) -> Vec<crs::Res> {
        match self.child(dev, "_CRS", vec![]) {
            Some(Ok(Obj::Buf(b))) => crs::parse(&b),
            _ => Vec::new(),
        }
    }

    /// `_DSM(uuid, revisione, funzione)` con un pacchetto vuoto. `uuid` come si scrive.
    pub fn dsm(&mut self, dev: &[u8], uuid: &str, rev: u64, func: u64) -> Option<R<Obj>> {
        let hex: Vec<u8> = uuid.bytes().filter(|&c| c != b'-').map(|c| (c as char).to_digit(16).unwrap_or(0) as u8).collect();
        let b: Vec<u8> = hex.chunks(2).map(|c| c[0] << 4 | c.get(1).copied().unwrap_or(0)).collect();
        if b.len() != 16 {
            return Some(Err("uuid"));
        }
        // I primi tre gruppi sono little-endian (ACPI, ToUUID).
        let le = [3, 2, 1, 0, 5, 4, 7, 6, 8, 9, 10, 11, 12, 13, 14, 15].map(|i: usize| b[i]).to_vec();
        self.child(dev, "_DSM", vec![Obj::Buf(le), Obj::Int(rev), Obj::Int(func), Obj::Pkg(vec![])])
    }

    /// Percorso assoluto di `name` visto da `dev` (`\...`, `^...` o relativo).
    pub fn locate(&self, name: &str, dev: &[u8]) -> Option<Vec<u8>> {
        let up = name.bytes().take_while(|&c| c == b'^').count();
        let abs = name.starts_with('\\');
        self.find(&(abs, up, path(name.trim_start_matches('^'))), dev)
    }

    /// `\_INI`, `\_SB._INI`, poi `_REG(EC, 1)` sui controller EC: l'AML sa che l'EC risponde.
    pub fn init(&mut self) {
        for p in ["\\_INI", "\\_SB._INI"] {
            if self.ns.contains_key(&path(p)) {
                let _ = self.eval(&path(p), vec![]);
            }
        }
        for d in self.devices("PNP0C09") {
            let _ = self.child(&d, "_REG", vec![Obj::Int(EC as u64), Obj::Int(1)]);
        }
    }

    /// Porte dati e comando del primo EC (`_CRS`: due descrittori IO).
    pub fn ec_ports(&mut self) -> Option<(u16, u16)> {
        let d = self.devices("PNP0C09").into_iter().next()?;
        let Some(Ok(Obj::Buf(b))) = self.child(&d, "_CRS", vec![]) else { return None };
        let io: Vec<u16> = b.windows(8).filter(|w| w[0] == 0x47).map(|w| u16::from_le_bytes([w[2], w[3]])).collect();
        Some((*io.first()?, *io.get(1)?))
    }

    /// Batterie presenti (`PNP0C0A` con `_STA` bit 4).
    pub fn batteries(&mut self) -> Vec<Battery> {
        let mut out = Vec::new();
        for d in self.devices("PNP0C0A") {
            if matches!(self.child(&d, "_STA", vec![]), Some(Ok(Obj::Int(v))) if v & 0x10 == 0) {
                continue;
            }
            let full = match self.child(&d, "_BIX", vec![]) {
                Some(Ok(Obj::Pkg(p))) => p.get(3).cloned(),
                _ => match self.child(&d, "_BIF", vec![]) {
                    Some(Ok(Obj::Pkg(p))) => p.get(2).cloned(),
                    _ => None,
                },
            };
            let Some(Ok(Obj::Pkg(s))) = self.child(&d, "_BST", vec![]) else { continue };
            let mut f = Frame::new(Vec::new(), [const { Obj::None }; 7]);
            let mut n = |o: Option<Obj>| o.and_then(|o| self.int(o, &mut f).ok()).unwrap_or(u32::MAX as u64) as u32;
            let full = n(full);
            let (state, rate, remaining) = (n(s.first().cloned()), n(s.get(1).cloned()), n(s.get(2).cloned()));
            let percent = if full == 0 || full == u32::MAX || remaining == u32::MAX { 0 } else { (remaining as u64 * 100 / full as u64).min(100) as u8 };
            out.push(Battery { percent, state: state as u8, rate, remaining, full });
        }
        out
    }

    /// Alimentatore collegato (`ACPI0003._PSR`), se c'è.
    pub fn ac_online(&mut self) -> Option<bool> {
        let d = self.devices("ACPI0003").into_iter().next()?;
        match self.child(&d, "_PSR", vec![])? {
            Ok(Obj::Int(v)) => Some(v != 0),
            _ => None,
        }
    }

    /// Coperchio aperto (`PNP0C0D._LID`), se c'è.
    pub fn lid_open(&mut self) -> Option<bool> {
        let d = self.devices("PNP0C0D").into_iter().next()?;
        match self.child(&d, "_LID", vec![])? {
            Ok(Obj::Int(v)) => Some(v != 0),
            _ => None,
        }
    }

    /// Le descrizioni in più di un dispositivo (`_DSD`, o un oggetto fatto allo stesso modo): i valori, oppure i nomi degli oggetti
    /// che ne contengono altre.
    fn extra(&mut self, o: Obj, names: bool) -> Vec<(String, Obj)> {
        const UUID: [[u8; 16]; 2] = [
            [0x14, 0xD8, 0xFF, 0xDA, 0xBA, 0x6E, 0x8C, 0x4D, 0x8A, 0x91, 0xBC, 0x9B, 0xBF, 0x4A, 0xA3, 0x01],
            [0xE6, 0xE3, 0xB8, 0xDB, 0x86, 0x58, 0xA6, 0x4B, 0x87, 0x95, 0x13, 0x19, 0xF5, 0x2A, 0x96, 0x6B],
        ];
        self.told(o, &UUID[names as usize])
    }

    /// Le righe nome e valore che `o` tiene sotto l'identificativo `uuid`.
    fn told(&mut self, o: Obj, uuid: &[u8; 16]) -> Vec<(String, Obj)> {
        let Obj::Pkg(all) = self.solid(o) else { return vec![] };
        let mut out = vec![];
        for two in all.chunks_exact(2).filter(|t| matches!(&t[0], Obj::Buf(b) if b[..] == uuid[..])) {
            let Obj::Pkg(rows) = self.solid(two[1].clone()) else { continue };
            for row in rows {
                if let Obj::Pkg(mut row) = self.solid(row) {
                    if let (2, Some(v), Some(Obj::Str(k))) = (row.len(), row.pop(), row.pop()) {
                        out.push((k, self.solid(v)));
                    }
                }
            }
        }
        out
    }

    /// Un nome diventa ciò che contiene.
    fn solid(&mut self, o: Obj) -> Obj {
        match o {
            Obj::Name(p) => self.eval(&p, vec![]).unwrap_or(Obj::None),
            o => o,
        }
    }

    /// Le porte PCIe che il firmware dichiara rivolte all'esterno (`ExternalFacingPort`: prese Thunderbolt e USB4): il bus
    /// di partenza, e i passi (dispositivo, funzione) da lì alla porta. Solo segmento 0.
    pub fn external_ports(&mut self) -> Vec<(u8, Vec<(u8, u8)>)> {
        // efcc06cc-73ac-4bc3-bff0-76143807c389
        const UUID: [u8; 16] = [0xCC, 0x06, 0xCC, 0xEF, 0xAC, 0x73, 0xC3, 0x4B, 0xBF, 0xF0, 0x76, 0x14, 0x38, 0x07, 0xC3, 0x89];
        let mut roots = self.devices("PNP0A08");
        roots.extend(self.devices("PNP0A03"));
        let all: Vec<Vec<u8>> = self.ns.keys().filter(|k| k.ends_with(b"_DSD")).map(|k| k[..k.len() - 4].to_vec()).collect();
        let mut out = vec![];
        for port in all {
            let Some(Ok(o)) = self.child(&port, "_DSD", vec![]) else { continue };
            if !self.told(o, &UUID).iter().any(|(k, v)| k == "ExternalFacingPort" && matches!(v, Obj::Int(1..))) {
                continue;
            }
            let mut int = |d: &[u8], name: &str| match self.child(d, name, vec![]) {
                Some(Ok(Obj::Int(v))) => Some(v),
                _ => None,
            };
            let (mut at, mut steps) = (&port[..], vec![]);
            while !at.is_empty() && !roots.iter().any(|r| r == at) {
                let Some(a) = int(at, "_ADR") else { break };
                steps.insert(0, ((a >> 16) as u8 & 31, a as u8 & 7));
                at = &at[..at.len() - 4];
            }
            if roots.iter().any(|r| r == at) && !steps.is_empty() && int(at, "_SEG").unwrap_or(0) == 0 {
                out.push((int(at, "_BBN").unwrap_or(0) as u8, steps));
            }
        }
        out
    }

    /// Chiede al firmware il comando dell'USB4 (`_OSC` di `\\_SB`): prima dice che lo sappiamo fare, poi chiede `want`
    /// (1 USB 3, 2 DisplayPort, 4 PCIe, 8 fra computer). Torna ciò che concede; `None` se non ne sa niente.
    pub fn usb4_control(&mut self, want: u32) -> Option<u32> {
        // 0811b06e-4a27-44f9-8d60-3cbbc22e7b48: il sistema intero. 23a0d13a-26ab-486c-9c5f-0ffa525a575a: l'USB4.
        const SYSTEM: [u8; 16] = [0x6E, 0xB0, 0x11, 0x08, 0x27, 0x4A, 0xF9, 0x44, 0x8D, 0x60, 0x3C, 0xBB, 0xC2, 0x2E, 0x7B, 0x48];
        const USB4: [u8; 16] = [0x3A, 0xD1, 0xA0, 0x23, 0xAB, 0x26, 0x6C, 0x48, 0x9C, 0x5F, 0x0F, 0xFA, 0x52, 0x5A, 0x57, 0x5A];
        const NATIVE: u32 = 1 << 18;
        let mut ask = |id: &[u8; 16], words: &[u32]| {
            let buf = words.iter().flat_map(|w| w.to_le_bytes()).collect();
            let args = vec![Obj::Buf(id.to_vec()), Obj::Int(1), Obj::Int(words.len() as u64), Obj::Buf(buf)];
            let Some(Ok(Obj::Buf(b))) = self.child(&path("\\_SB"), "_OSC", args) else { return None };
            let w: Vec<u32> = b.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
            // Errore, identificativo o versione sconosciuti (bit 1-3). Il 4, «meno di quanto chiesto», va bene.
            (w.len() == words.len() && w[0] & 0xE == 0).then(|| w[w.len() - 1])
        };
        if ask(&SYSTEM, &[0, NATIVE])? & NATIVE == 0 {
            return None;
        }
        ask(&USB4, &[0, 0, want])
    }

    /// I microfoni attaccati ai processori AMD: se il firmware li ha descritti, e che cosa risponde il metodo `_WOV`, se c'è.
    pub fn amd_mics(&mut self) -> (bool, Option<bool>) {
        let owners = |ns: &BTreeMap<Vec<u8>, Obj>, name: &[u8]| -> Vec<Vec<u8>> { ns.keys().filter(|k| k.ends_with(name)).map(|k| k[..k.len() - 4].to_vec()).collect() };
        let wov = owners(&self.ns, b"_WOV").iter().find_map(|d| match self.child(d, "_WOV", vec![]) {
            Some(Ok(Obj::Int(v))) => Some(v != 0),
            _ => None,
        });
        let told = owners(&self.ns, b"_DSD").iter().any(|d| {
            let Some(Ok(o)) = self.child(d, "_DSD", vec![]) else { return false };
            self.extra(o, false).iter().any(|(k, v)| match (k.as_str(), v) {
                // Fino al 2022 lo dice il dispositivo stesso, poi un suo figlio col numero dei microfoni.
                ("AcpDmicConnected", Obj::Int(1)) => true,
                ("acp-audio-device-type", Obj::Int(n @ 2..=3)) => {
                    matches!(self.child(d, "_ADR", vec![]), Some(Ok(Obj::Int(a))) if a == *n) && !matches!(self.child(d, "_STA", vec![]), Some(Ok(Obj::Int(v))) if v & 1 == 0)
                }
                _ => false,
            })
        });
        (told, wov)
    }

    /// I collegamenti SoundWire del controller audio Intel: il numero di ognuno, e i valori che lo descrivono. Vuoto se il computer
    /// non ha niente di attaccato (molti dichiarano il controller e basta).
    pub fn soundwire(&mut self) -> Vec<(u8, BTreeMap<String, u64>)> {
        let all: Vec<Vec<u8>> = self.ns.keys().filter(|k| k.ends_with(b"_DSD")).map(|k| k[..k.len() - 4].to_vec()).collect();
        for d in all {
            if !matches!(self.child(&d, "_ADR", vec![]), Some(Ok(Obj::Int(0x4000_0000)))) {
                continue;
            }
            // Il firmware può sistemare la descrizione all'avvio, secondo ciò che trova.
            let up = d[..d.len() - 4].to_vec();
            for d in [&up, &d] {
                let _ = self.child(d, "_INI", vec![]);
            }
            let kids: Vec<Vec<u8>> = self.ns.range(d.clone()..).take_while(|(k, _)| k.starts_with(&d)).filter(|(k, _)| k.len() == d.len() + 8 && k.ends_with(b"_ADR")).map(|(k, _)| k[..k.len() - 4].to_vec()).collect();
            let chip = |a: &mut Self, k: &[u8]| {
                matches!(a.child(k, "_ADR", vec![]), Some(Ok(Obj::Int(v))) if v >> 32 != 0) && !matches!(a.child(k, "_STA", vec![]), Some(Ok(Obj::Int(v))) if v & 1 == 0)
            };
            let Some(Ok(o)) = self.child(&d, "_DSD", vec![]).filter(|_| kids.iter().any(|k| chip(self, k))) else { continue };
            let own = self.extra(o.clone(), false);
            let get = |name: &str| own.iter().find(|p| p.0 == name).and_then(|p| if let Obj::Int(v) = p.1 { Some(v) } else { None });
            let list = get("mipi-sdw-manager-list").or_else(|| get("mipi-sdw-master-count").map(|n| (1 << n.min(4)) - 1)).unwrap_or(0);
            let parts = self.extra(o, true);
            let mut out = vec![];
            for n in (0..4u8).filter(|n| list >> n & 1 == 1) {
                let name = format!("mipi-sdw-link-{n}-subproperties");
                let part = match parts.iter().find(|p| p.0 == name) {
                    Some((_, Obj::Str(s))) => self.child(&d, s, vec![]),
                    Some((_, o)) => Some(Ok(o.clone())),
                    None => None,
                };
                if let Some(Ok(o)) = part {
                    out.push((n, self.extra(o, false).into_iter().filter_map(|(k, v)| if let Obj::Int(v) = v { Some((k, v)) } else { None }).collect()));
                }
            }
            return out;
        }
        vec![]
    }

    // --- lettura del flusso ---

    fn byte(&mut self) -> R<u8> {
        let b = *self.tabs[self.t].get(self.pc).ok_or("fine della tabella")?;
        self.pc += 1;
        Ok(b)
    }
    fn peek(&self) -> R<u8> {
        self.tabs[self.t].get(self.pc).copied().ok_or("fine della tabella")
    }
    fn le(&mut self, n: usize) -> R<u64> {
        (0..n).try_fold(0u64, |v, i| Ok(v | (self.byte()? as u64) << (8 * i)))
    }
    /// PkgLength: restituisce la posizione di fine.
    fn pkg(&mut self) -> R<usize> {
        let at = self.pc;
        let b = self.byte()?;
        let n = (b >> 6) as usize;
        let len = if n == 0 { (b & 0x3F) as usize } else { (b & 0x0F) as usize | (self.le(n)? as usize) << 4 };
        Ok(at + len)
    }
    fn plen(&mut self) -> R<u64> {
        let at = self.pc;
        Ok((self.pkg()? - at) as u64)
    }
    /// NameString: (assoluto, quanti '^', segmenti).
    fn name(&mut self) -> R<(bool, usize, Vec<u8>)> {
        let (mut abs, mut up) = (false, 0);
        loop {
            match self.peek()? {
                b'\\' => abs = true,
                b'^' => up += 1,
                _ => break,
            }
            self.pc += 1;
        }
        let n = match self.byte()? {
            0 => 0,
            0x2E => 2,
            0x2F => self.byte()? as usize,
            _ => {
                self.pc -= 1;
                1
            }
        };
        let s = self.tabs[self.t].get(self.pc..self.pc + 4 * n).ok_or("nome tronco")?.to_vec();
        self.pc += 4 * n;
        Ok((abs, up, s))
    }
    fn resolve(n: &(bool, usize, Vec<u8>), scope: &[u8]) -> Vec<u8> {
        let mut p = if n.0 { Vec::new() } else { scope[..scope.len().saturating_sub(4 * n.1)].to_vec() };
        p.extend_from_slice(&n.2);
        p
    }
    /// Cerca un nome con le regole ACPI (un solo segmento: si sale verso la radice).
    fn find(&self, n: &(bool, usize, Vec<u8>), scope: &[u8]) -> Option<Vec<u8>> {
        if !n.0 && n.1 == 0 && n.2.len() == 4 {
            let mut s = scope.len();
            loop {
                let mut p = scope[..s].to_vec();
                p.extend_from_slice(&n.2);
                if self.ns.contains_key(&p) {
                    return Some(p);
                }
                if s == 0 {
                    return None;
                }
                s -= 4;
            }
        }
        let p = Self::resolve(n, scope);
        self.ns.contains_key(&p).then_some(p)
    }

    // --- esecuzione ---

    fn block(&mut self, end: usize, f: &mut Frame) -> R<()> {
        while self.pc < end && self.flow == 0 {
            if let Err(e) = self.term(f) {
                self.pc = end;
                if !self.loading {
                    return Err(e);
                }
                self.skipped += 1;
                break;
            }
        }
        self.pc = end;
        Ok(())
    }

    fn call(&mut self, p: &[u8], m: &Obj, args: &mut [Obj; 7]) -> R<Obj> {
        let Obj::Method { t, start, end, .. } = *m else { return Err("non è un metodo") };
        if self.depth > 48 {
            return Err("chiamate troppo profonde");
        }
        let (st, sp, sl) = (self.t, self.pc, self.loading);
        (self.t, self.pc, self.loading) = (t, start, false);
        self.depth += 1;
        let mut f = Frame::new(p.to_vec(), core::mem::replace(args, [const { Obj::None }; 7]));
        let r = self.block(end, &mut f);
        *args = f.args;
        if r.is_err() && self.err_at.is_none() {
            self.err_at = Some((p.to_vec(), self.pc));
        }
        self.depth -= 1;
        let out = if self.flow == 1 { core::mem::replace(&mut self.ret, Obj::None) } else { Obj::Int(0) };
        self.flow = 0;
        (self.t, self.pc, self.loading) = (st, sp, sl);
        r.map(|_| out)
    }

    fn mask(&self, v: u64) -> Obj {
        Obj::Int(v & self.ones)
    }

    fn int(&mut self, o: Obj, f: &mut Frame) -> R<u64> {
        Ok(match o {
            Obj::Int(v) => v,
            Obj::Buf(b) => b.iter().take(if self.ones == u64::MAX { 8 } else { 4 }).rev().fold(0, |v, x| v << 8 | *x as u64),
            Obj::Str(s) => {
                let s = s.trim_start_matches("0x").trim_start_matches("0X");
                s.bytes().take_while(|c| c.is_ascii_hexdigit()).fold(0u64, |v, c| v << 4 | (c as char).to_digit(16).unwrap_or(0) as u64)
            }
            Obj::Ref(t) => {
                let v = self.load_t(&t, f)?;
                self.int(v, f)?
            }
            Obj::Name(p) => {
                let v = self.load_t(&Target::Name(p), f)?;
                self.int(v, f)?
            }
            _ => return Err("non è un intero"),
        })
    }
    fn bytes(&mut self, o: Obj, f: &mut Frame) -> R<Vec<u8>> {
        Ok(match o {
            Obj::Buf(b) => b,
            Obj::Str(s) => s.into_bytes(),
            o => {
                let v = self.int(o, f)?;
                v.to_le_bytes()[..if self.ones == u64::MAX { 8 } else { 4 }].to_vec()
            }
        })
    }
    fn text(&mut self, o: Obj, f: &mut Frame) -> R<String> {
        Ok(match o {
            Obj::Str(s) => s,
            Obj::Buf(b) => b.iter().map(|x| format!("{:02X}", x)).collect::<Vec<_>>().join(" "),
            o => {
                let v = self.int(o, f)?;
                if self.ones == u64::MAX { format!("{:016X}", v) } else { format!("{:08X}", v) }
            }
        })
    }

    fn arg(&mut self, f: &mut Frame) -> R<u64> {
        let v = self.term(f)?;
        self.int(v, f)
    }

    /// SuperName / Target: dove si scrive.
    fn target(&mut self, f: &mut Frame) -> R<Target> {
        Ok(match self.peek()? {
            0 => {
                self.pc += 1;
                Target::Null
            }
            0x60..=0x67 => Target::Local((self.byte()? - 0x60) as usize),
            0x68..=0x6E => Target::Arg((self.byte()? - 0x68) as usize),
            0x5B if self.tabs[self.t].get(self.pc + 1) == Some(&0x31) => {
                self.pc += 2;
                Target::Debug
            }
            b if name_start(b) => {
                let n = self.name()?;
                let p = self.find(&n, &f.scope).unwrap_or_else(|| Self::resolve(&n, &f.scope));
                if let Some(m @ Obj::Method { .. }) = self.ns.get(&p).cloned() {
                    Target::Value(self.invoke(&p, &m, f)?)
                } else {
                    Target::Name(p)
                }
            }
            _ => match self.term(f)? {
                Obj::Ref(t) => *t,
                o => Target::Value(o),
            },
        })
    }

    /// Ciò che sta dietro il riferimento di un `DerefOf`.
    fn behind(&mut self, f: &mut Frame) -> R<Target> {
        Ok(match self.term(f)? {
            Obj::Ref(t) => *t,
            Obj::Str(s) => Target::Name(self.find(&(s.starts_with('\\'), 0, path(&s)), &f.scope).ok_or("DerefOf: nome assente")?),
            o => Target::Value(o),
        })
    }

    fn invoke(&mut self, p: &[u8], m: &Obj, f: &mut Frame) -> R<Obj> {
        let Obj::Method { argc, .. } = *m else { return Err("non è un metodo") };
        let mut a = [const { Obj::None }; 7];
        // RefOf(LocalX/ArgX) del chiamante: il chiamato scrive in una copia, poi la si riporta.
        let mut back = [const { None }; 7];
        for i in 0..argc as usize {
            a[i] = match self.term(f)? {
                Obj::Ref(t) if matches!(*t, Target::Local(_) | Target::Arg(_)) => {
                    let v = self.load_t(&t, f)?;
                    back[i] = Some(*t);
                    Obj::Ref(Box::new(Target::Value(v)))
                }
                v => v,
            };
        }
        let r = self.call(p, m, &mut a);
        for (t, v) in back.iter().zip(a) {
            if let (Some(t), Obj::Ref(v)) = (t, v) {
                if let Target::Value(v) = *v {
                    self.put(t, v, f)?;
                }
            }
        }
        r
    }

    fn load_t(&mut self, t: &Target, f: &mut Frame) -> R<Obj> {
        Ok(match t {
            Target::Null | Target::Debug => Obj::None,
            Target::Local(i) => f.locals[*i].clone(),
            Target::Arg(i) => f.args[*i].clone(),
            Target::Value(o) => o.clone(),
            Target::Name(p) => match self.ns.get(p).cloned().ok_or("nome assente")? {
                Obj::Field(fl) => self.read_field(&fl, f)?,
                Obj::BufField { src, bit, len } => {
                    let b = self.load_t(&src, f)?;
                    let b = self.bytes(b, f)?;
                    let v = getbits(&b, bit, len);
                    if len > 64 { Obj::Buf(v) } else { Obj::Int(le(&v)) }
                }
                m @ Obj::Method { .. } => self.call(p, &m, &mut [const { Obj::None }; 7])?,
                o => o,
            },
            Target::Index(base, i) => {
                let o = match self.load_t(base, f)? {
                    Obj::Ref(t) => self.load_t(&t, f)?,
                    o => o,
                };
                match o {
                    Obj::Pkg(v) => match v.get(*i).cloned().ok_or("indice oltre il pacchetto")? {
                        Obj::Name(p) => self.load_t(&Target::Name(p), f)?,
                        o => o,
                    },
                    Obj::Buf(b) => Obj::Int(*b.get(*i).ok_or("indice oltre il buffer")? as u64),
                    Obj::Str(s) => Obj::Int(*s.as_bytes().get(*i).ok_or("indice oltre la stringa")? as u64),
                    _ => return Err("Index su un oggetto sbagliato"),
                }
            }
        })
    }

    /// Scrive senza conversioni (CopyObject, elementi di pacchetti).
    fn put(&mut self, t: &Target, v: Obj, f: &mut Frame) -> R<()> {
        match t {
            Target::Null | Target::Debug | Target::Value(_) => {}
            Target::Local(i) => f.locals[*i] = v,
            Target::Arg(i) => match &f.args[*i] {
                Obj::Ref(r) if matches!(**r, Target::Value(_)) => f.args[*i] = Obj::Ref(Box::new(Target::Value(v))),
                Obj::Ref(r) => {
                    let r = (**r).clone();
                    self.store(&r, v, f)?
                }
                _ => f.args[*i] = v,
            },
            Target::Name(p) => {
                self.ns.insert(p.clone(), v);
            }
            Target::Index(base, i) => {
                let base = match self.load_t(base, f)? {
                    Obj::Ref(t) => *t,
                    _ => (**base).clone(),
                };
                let mut c = self.load_t(&base, f)?;
                match &mut c {
                    Obj::Pkg(p) => *p.get_mut(*i).ok_or("indice oltre il pacchetto")? = v,
                    Obj::Buf(b) => {
                        let x = self.int(v, f)? as u8;
                        *b.get_mut(*i).ok_or("indice oltre il buffer")? = x
                    }
                    _ => return Err("Index su un oggetto sbagliato"),
                }
                self.put(&base, c, f)?;
            }
        }
        Ok(())
    }

    /// Store: conversione al tipo del nome già esistente, campi scritti sull'hardware.
    fn store(&mut self, t: &Target, v: Obj, f: &mut Frame) -> R<()> {
        let v = match v {
            Obj::Ref(r) if !matches!(t, Target::Local(_) | Target::Arg(_)) => self.load_t(&r, f)?,
            v => v,
        };
        if let Target::Name(p) = t {
            match self.ns.get(p).cloned() {
                Some(Obj::Field(fl)) => return self.write_field(&fl, v, f),
                Some(Obj::BufField { src, bit, len }) => {
                    let b = self.load_t(&src, f)?;
                    let mut b = self.bytes(b, f)?;
                    let x = self.bytes(v, f)?;
                    setbits(&mut b, bit, len, &x);
                    return self.store(&src, Obj::Buf(b), f);
                }
                Some(Obj::Int(_)) => {
                    let x = self.int(v, f)?;
                    return self.put(t, Obj::Int(x), f);
                }
                Some(Obj::Buf(old)) => {
                    let mut x = self.bytes(v, f)?;
                    x.resize(old.len(), 0);
                    return self.put(t, Obj::Buf(x), f);
                }
                Some(Obj::Str(_)) => {
                    let x = self.text(v, f)?;
                    return self.put(t, Obj::Str(x), f);
                }
                _ => {}
            }
        }
        self.put(t, v, f)
    }

    // --- campi ---

    fn unit(&mut self, k: &Kind, off: u64, w: u8, val: Option<u64>, f: &mut Frame) -> R<u64> {
        let (rp, off) = match k {
            Kind::Region(r) => (r.clone(), off),
            Kind::Index(i, d) => {
                self.store(&Target::Name(i.clone()), Obj::Int(off), f)?;
                let d = Target::Name(d.clone());
                return match val {
                    Some(v) => self.store(&d, Obj::Int(v), f).map(|_| 0),
                    None => {
                        let v = self.load_t(&d, f)?;
                        self.int(v, f)
                    }
                };
            }
            Kind::Bank(r, b, v) => {
                self.store(&Target::Name(b.clone()), Obj::Int(*v), f)?;
                (r.clone(), off)
            }
        };
        let Some(Obj::Region { space, base }) = self.ns.get(&rp).cloned() else { return Err("regione assente") };
        let mut addr = base + off;
        if space == PCI {
            let mut a = rp[..rp.len() - 4].to_vec();
            a.extend_from_slice(b"_ADR");
            let adr = if self.ns.contains_key(&a) { self.eval(&a, vec![]).and_then(|o| self.int(o, f)).unwrap_or(0) } else { 0 };
            addr |= adr << 32;
        }
        match val {
            Some(v) => self.host.write(space, addr, w, v).map(|_| 0),
            None => self.host.read(space, addr, w),
        }
    }

    fn read_field(&mut self, fl: &Field, f: &mut Frame) -> R<Obj> {
        let w = fl.acc as u64;
        let mut out = vec![0u8; fl.len.div_ceil(8) as usize];
        let (first, last) = (fl.bit / (8 * w), (fl.bit + fl.len - 1) / (8 * w));
        for u in first..=last {
            let v = self.unit(&fl.kind, u * w, fl.acc, None, f)?;
            for b in 0..8 * w {
                let at = u * 8 * w + b;
                if at >= fl.bit && at < fl.bit + fl.len && v >> b & 1 != 0 {
                    let o = (at - fl.bit) as usize;
                    out[o / 8] |= 1 << (o % 8);
                }
            }
        }
        Ok(if fl.len > 64 { Obj::Buf(out) } else { Obj::Int(le(&out)) })
    }

    fn write_field(&mut self, fl: &Field, v: Obj, f: &mut Frame) -> R<()> {
        let src = self.bytes(v, f)?;
        let w = fl.acc as u64;
        let (first, last) = (fl.bit / (8 * w), (fl.bit + fl.len - 1) / (8 * w));
        for u in first..=last {
            let (lo, hi) = (u * 8 * w, (u + 1) * 8 * w);
            let full = fl.bit <= lo && fl.bit + fl.len >= hi;
            let mut x = match (full, fl.rule) {
                (true, _) | (false, 2) => 0,
                (false, 1) => u64::MAX,
                _ => self.unit(&fl.kind, u * w, fl.acc, None, f)?,
            };
            for b in 0..8 * w {
                let at = lo + b;
                if at >= fl.bit && at < fl.bit + fl.len {
                    let o = (at - fl.bit) as usize;
                    let bit = src.get(o / 8).map_or(0, |s| s >> (o % 8) & 1) as u64;
                    x = x & !(1 << b) | bit << b;
                }
            }
            self.unit(&fl.kind, u * w, fl.acc, Some(x), f)?;
        }
        Ok(())
    }

    fn fields(&mut self, end: usize, kind: Kind, flags: u8, scope: &[u8]) -> R<()> {
        let mut acc = match flags & 0xF {
            2 => 2,
            3 => 4,
            4 => 8,
            _ => 1,
        };
        let rule = flags >> 5 & 3;
        let mut bit = 0;
        while self.pc < end {
            match self.peek()? {
                0 => {
                    self.pc += 1;
                    bit += self.plen()?;
                }
                1 => {
                    self.pc += 1;
                    acc = match self.byte()? & 0xF {
                        2 => 2,
                        3 => 4,
                        4 => 8,
                        _ => 1,
                    };
                    self.byte()?;
                }
                2 => {
                    self.pc += 1;
                    let mut f = Frame::new(scope.to_vec(), [const { Obj::None }; 7]);
                    if self.peek()? == 0x11 { self.term(&mut f).map(|_| ()) } else { self.name().map(|_| ()) }?;
                }
                3 => self.pc += 4,
                _ => {
                    let mut p = scope.to_vec();
                    p.extend_from_slice(self.tabs[self.t].get(self.pc..self.pc + 4).ok_or("campo tronco")?);
                    self.pc += 4;
                    let len = self.plen()?;
                    self.ns.insert(p, Obj::Field(Box::new(Field { kind: kind.clone(), bit, len, acc, rule })));
                    bit += len;
                }
            }
        }
        Ok(())
    }

    /// Un termine AML: istruzione o espressione (il valore delle istruzioni è ignorato).
    fn term(&mut self, f: &mut Frame) -> R<Obj> {
        let op = self.byte()?;
        Ok(match op {
            0x00 => Obj::Int(0),
            0x01 => Obj::Int(1),
            0xFF => Obj::Int(self.ones),
            0x0A => Obj::Int(self.le(1)?),
            0x0B => Obj::Int(self.le(2)?),
            0x0C => Obj::Int(self.le(4)?),
            0x0E => Obj::Int(self.le(8)?),
            0x0D => {
                let code = &self.tabs[self.t];
                let n = code[self.pc..].iter().position(|&b| b == 0).ok_or("stringa tronca")?;
                let s = String::from_utf8_lossy(&code[self.pc..self.pc + n]).into_owned();
                self.pc += n + 1;
                Obj::Str(s)
            }
            0x11 => {
                let end = self.pkg()?;
                let n = self.arg(f)? as usize;
                let init = self.tabs[self.t].get(self.pc..end).ok_or("buffer tronco")?;
                let mut b = vec![0u8; n.max(init.len()).min(1 << 20)];
                b[..init.len()].copy_from_slice(init);
                self.pc = end;
                Obj::Buf(b)
            }
            0x12 | 0x13 => {
                let end = self.pkg()?;
                let n = if op == 0x12 { self.byte()? as usize } else { self.arg(f)? as usize };
                let mut v = Vec::new();
                while self.pc < end {
                    if name_start(self.peek()?) {
                        let nm = self.name()?;
                        v.push(Obj::Name(self.find(&nm, &f.scope).unwrap_or_else(|| Self::resolve(&nm, &f.scope))));
                    } else {
                        v.push(self.term(f)?);
                    }
                }
                if v.len() < n.min(4096) {
                    v.resize(n.min(4096), Obj::None);
                }
                Obj::Pkg(v)
            }
            0x06 => {
                let a = self.name()?;
                let b = self.name()?;
                if let Some(p) = self.find(&a, &f.scope) {
                    let o = self.ns[&p].clone();
                    self.ns.insert(Self::resolve(&b, &f.scope), o);
                }
                Obj::None
            }
            0x08 => {
                let n = self.name()?;
                let p = Self::resolve(&n, &f.scope);
                let v = self.term(f)?;
                self.ns.insert(p, v);
                Obj::None
            }
            0x10 => {
                let end = self.pkg()?;
                let n = self.name()?;
                let p = self.find(&n, &f.scope).unwrap_or_else(|| Self::resolve(&n, &f.scope));
                self.ns.entry(p.clone()).or_insert(Obj::Device);
                self.scoped(p, end, f)?;
                Obj::None
            }
            0x14 => {
                let end = self.pkg()?;
                let n = self.name()?;
                let flags = self.byte()?;
                let m = Obj::Method { t: self.t, start: self.pc, end, argc: flags & 7 };
                self.ns.insert(Self::resolve(&n, &f.scope), m);
                self.pc = end;
                Obj::None
            }
            0x15 => {
                self.name()?;
                self.le(2)?;
                Obj::None
            }
            0x5B => self.ext(f)?,
            0x60..=0x67 => f.locals[(op - 0x60) as usize].clone(),
            0x68..=0x6E => f.args[(op - 0x68) as usize].clone(),
            0x70 => {
                let v = self.term(f)?;
                let t = self.target(f)?;
                self.store(&t, v.clone(), f)?;
                v
            }
            0x71 => Obj::Ref(Box::new(self.target(f)?)),
            0x72 | 0x74 | 0x77 | 0x79 | 0x7A | 0x7B | 0x7C | 0x7D | 0x7E | 0x7F | 0x85 => {
                let (a, b) = (self.arg(f)?, self.arg(f)?);
                let r = match op {
                    0x72 => a.wrapping_add(b),
                    0x74 => a.wrapping_sub(b),
                    0x77 => a.wrapping_mul(b),
                    0x79 => a.checked_shl(b as u32).unwrap_or(0),
                    0x7A => a.checked_shr(b as u32).unwrap_or(0),
                    0x7B => a & b,
                    0x7C => !(a & b),
                    0x7D => a | b,
                    0x7E => !(a | b),
                    0x7F => a ^ b,
                    _ => a.checked_rem(b).ok_or("modulo per zero")?,
                };
                let r = self.mask(r);
                let t = self.target(f)?;
                self.store(&t, r.clone(), f)?;
                r
            }
            0x73 | 0x84 => {
                let a = self.term(f)?;
                let b = self.term(f)?;
                let r = match a {
                    Obj::Str(s) => Obj::Str(s + &self.text(b, f)?),
                    a => {
                        let mut x = self.bytes(a, f)?;
                        if op == 0x84 {
                            x.truncate(x.len().saturating_sub(2));
                        }
                        x.extend(self.bytes(b, f)?);
                        Obj::Buf(x)
                    }
                };
                let t = self.target(f)?;
                self.store(&t, r.clone(), f)?;
                r
            }
            0x75 | 0x76 => {
                let t = self.target(f)?;
                let v = self.load_t(&t, f)?;
                let v = self.int(v, f)?;
                let r = self.mask(if op == 0x75 { v.wrapping_add(1) } else { v.wrapping_sub(1) });
                self.store(&t, r.clone(), f)?;
                r
            }
            0x78 => {
                let (a, b) = (self.arg(f)?, self.arg(f)?);
                if b == 0 {
                    return Err("divisione per zero");
                }
                let (rt, qt) = (self.target(f)?, self.target(f)?);
                self.store(&rt, Obj::Int(a % b), f)?;
                self.store(&qt, Obj::Int(a / b), f)?;
                Obj::Int(a / b)
            }
            0x80 | 0x81 | 0x82 | 0x99 => {
                let a = self.arg(f)?;
                let r = match op {
                    0x80 => self.mask(!a),
                    0x81 => Obj::Int(if a == 0 { 0 } else { 64 - a.leading_zeros() as u64 }),
                    0x82 => Obj::Int(if a == 0 { 0 } else { a.trailing_zeros() as u64 + 1 }),
                    _ => Obj::Int(a),
                };
                let t = self.target(f)?;
                self.store(&t, r.clone(), f)?;
                r
            }
            0x83 => {
                let t = self.behind(f)?;
                self.load_t(&t, f)?
            }
            0x86 => {
                self.target(f)?;
                self.term(f)?;
                Obj::None
            }
            0x87 => {
                let t = self.target(f)?;
                Obj::Int(match self.load_t(&t, f)? {
                    Obj::Buf(b) => b.len(),
                    Obj::Str(s) => s.len(),
                    Obj::Pkg(p) => p.len(),
                    _ => return Err("SizeOf su un oggetto sbagliato"),
                } as u64)
            }
            0x88 => {
                // Un pacchetto dentro un altro si cambia dov'è, non in una copia: `DerefOf (A [1]) [3] = x`.
                let base = if self.peek()? == 0x83 {
                    self.pc += 1;
                    self.behind(f)?
                } else {
                    self.target(f)?
                };
                let i = self.arg(f)? as usize;
                let r = Obj::Ref(Box::new(Target::Index(Box::new(base), i)));
                let t = self.target(f)?;
                self.put(&t, r.clone(), f)?;
                r
            }
            0x89 => {
                let p = self.term(f)?;
                let (o1, v1) = (self.byte()?, self.arg(f)?);
                let (o2, v2) = (self.byte()?, self.arg(f)?);
                let start = self.arg(f)? as usize;
                let Obj::Pkg(p) = p else { return Err("Match senza pacchetto") };
                let ok = |o: u8, x: u64, v: u64| match o {
                    0 => true,
                    1 => x == v,
                    2 => x <= v,
                    3 => x < v,
                    4 => x >= v,
                    _ => x > v,
                };
                let mut r = self.ones;
                for (i, e) in p.into_iter().enumerate().skip(start) {
                    if let Ok(x) = self.int(e, f) {
                        if ok(o1, x, v1) && ok(o2, x, v2) {
                            r = i as u64;
                            break;
                        }
                    }
                }
                Obj::Int(r)
            }
            0x8A | 0x8B | 0x8C | 0x8D | 0x8F => {
                let src = self.target(f)?;
                let i = self.arg(f)? as usize;
                let (bit, len) = match op {
                    0x8A => (i * 8, 32),
                    0x8B => (i * 8, 16),
                    0x8C => (i * 8, 8),
                    0x8D => (i, 1),
                    _ => (i * 8, 64),
                };
                let n = self.name()?;
                self.ns.insert(Self::resolve(&n, &f.scope), Obj::BufField { src: Box::new(src), bit, len });
                Obj::None
            }
            0x8E => {
                let t = self.target(f)?;
                let o = match &t {
                    Target::Name(p) => self.ns.get(p).cloned().unwrap_or(Obj::None),
                    t => self.load_t(t, f)?,
                };
                Obj::Int(match o {
                    Obj::Int(_) => 1,
                    Obj::Str(_) => 2,
                    Obj::Buf(_) => 3,
                    Obj::Pkg(_) => 4,
                    Obj::Field(_) => 5,
                    Obj::Device => 6,
                    Obj::Event => 7,
                    Obj::Method { .. } => 8,
                    Obj::Mutex => 9,
                    Obj::Region { .. } => 10,
                    Obj::BufField { .. } => 14,
                    _ => 0,
                })
            }
            0x90 | 0x91 => {
                let (a, b) = (self.arg(f)?, self.arg(f)?);
                let r = if op == 0x90 { a != 0 && b != 0 } else { a != 0 || b != 0 };
                Obj::Int(if r { self.ones } else { 0 })
            }
            0x92 => {
                let a = self.arg(f)?;
                Obj::Int(if a == 0 { self.ones } else { 0 })
            }
            0x93 | 0x94 | 0x95 => {
                let a = self.term(f)?;
                let b = self.term(f)?;
                let c = match a {
                    Obj::Str(_) | Obj::Buf(_) => {
                        let x = self.bytes(a, f)?;
                        let y = match b {
                            Obj::Str(_) | Obj::Buf(_) => self.bytes(b, f)?,
                            b => self.text(b, f)?.into_bytes(),
                        };
                        x.cmp(&y)
                    }
                    a => {
                        let x = self.int(a, f)?;
                        x.cmp(&self.int(b, f)?)
                    }
                };
                let r = match op {
                    0x93 => c.is_eq(),
                    0x94 => c.is_gt(),
                    _ => c.is_lt(),
                };
                Obj::Int(if r { self.ones } else { 0 })
            }
            0x96 | 0x97 | 0x98 | 0x9C => {
                let a = self.term(f)?;
                let r = match op {
                    0x96 => Obj::Buf(self.bytes(a, f)?),
                    0x97 => Obj::Str(match a {
                        Obj::Buf(b) => b.iter().map(|x| format!("{}", x)).collect::<Vec<_>>().join(","),
                        a => format!("{}", self.int(a, f)?),
                    }),
                    0x98 => Obj::Str(match a {
                        Obj::Buf(b) => b.iter().map(|x| format!("0x{:02X}", x)).collect::<Vec<_>>().join(","),
                        a => format!("0x{:X}", self.int(a, f)?),
                    }),
                    _ => {
                        let n = self.arg(f)? as usize;
                        let b = self.bytes(a, f)?;
                        let b: Vec<u8> = b.into_iter().take(n).take_while(|&c| c != 0).collect();
                        Obj::Str(String::from_utf8_lossy(&b).into_owned())
                    }
                };
                let t = self.target(f)?;
                self.store(&t, r.clone(), f)?;
                r
            }
            0x9D => {
                let v = self.term(f)?;
                let t = self.target(f)?;
                self.put(&t, v.clone(), f)?;
                v
            }
            0x9E => {
                let s = self.term(f)?;
                let (i, n) = (self.arg(f)? as usize, self.arg(f)? as usize);
                let r = match s {
                    Obj::Str(s) => Obj::Str(s.chars().skip(i).take(n).collect()),
                    s => Obj::Buf(self.bytes(s, f)?.into_iter().skip(i).take(n).collect()),
                };
                let t = self.target(f)?;
                self.store(&t, r.clone(), f)?;
                r
            }
            0x9F => {
                self.flow = 3;
                Obj::None
            }
            0xA0 => {
                let end = self.pkg()?;
                let c = self.arg(f)?;
                if c != 0 {
                    self.block(end, f)?;
                    if self.peek() == Ok(0xA1) {
                        self.pc += 1;
                        self.pc = self.pkg()?;
                    }
                } else {
                    self.pc = end;
                    if self.peek() == Ok(0xA1) {
                        self.pc += 1;
                        let e = self.pkg()?;
                        self.block(e, f)?;
                    }
                }
                Obj::None
            }
            0xA1 => {
                self.pc = self.pkg()?;
                Obj::None
            }
            0xA2 => {
                let end = self.pkg()?;
                let start = self.pc;
                for i in 0.. {
                    if i > 100_000 {
                        return Err("While senza fine");
                    }
                    self.pc = start;
                    if self.arg(f)? == 0 {
                        break;
                    }
                    self.block(end, f)?;
                    match self.flow {
                        1 => break,
                        2 => {
                            self.flow = 0;
                            break;
                        }
                        _ => self.flow = 0,
                    }
                }
                self.pc = end;
                Obj::None
            }
            0xA3 | 0xCC => Obj::None,
            0xA4 => {
                let v = self.term(f)?;
                self.ret = match v {
                    Obj::Name(p) => self.load_t(&Target::Name(p), f)?,
                    v => v,
                };
                self.flow = 1;
                Obj::None
            }
            0xA5 => {
                self.flow = 2;
                Obj::None
            }
            b if name_start(b) => {
                self.pc -= 1;
                let n = self.name()?;
                let p = match self.find(&n, &f.scope) {
                    Some(p) => p,
                    None if n.2 == *b"_OSI" => return self.osi(f),
                    None => return Err("nome non trovato"),
                };
                match self.ns.get(&p).cloned() {
                    Some(m @ Obj::Method { .. }) => self.invoke(&p, &m, f)?,
                    _ => self.load_t(&Target::Name(p), f)?,
                }
            }
            _ => return Err("codice AML sconosciuto"),
        })
    }

    /// `_OSI`: come Linux, sì alle versioni di Windows.
    fn osi(&mut self, f: &mut Frame) -> R<Obj> {
        let s = self.term(f)?;
        let s = self.text(s, f)?;
        Ok(Obj::Int(if s.starts_with("Windows") || s == "Module Device" || s == "Processor Device" { self.ones } else { 0 }))
    }

    fn scoped(&mut self, p: Vec<u8>, end: usize, f: &mut Frame) -> R<()> {
        let old = core::mem::replace(&mut f.scope, p);
        let r = self.block(end, f);
        f.scope = old;
        r
    }

    fn ext(&mut self, f: &mut Frame) -> R<Obj> {
        let op = self.byte()?;
        Ok(match op {
            0x01 | 0x02 => {
                let n = self.name()?;
                if op == 0x01 {
                    self.byte()?;
                }
                self.ns.insert(Self::resolve(&n, &f.scope), if op == 1 { Obj::Mutex } else { Obj::Event });
                Obj::None
            }
            0x12 => {
                let found = if name_start(self.peek()?) {
                    let n = self.name()?;
                    // `_OSI` lo dà l'interprete, non le tabelle: le condizioni sul sistema passano da qui.
                    if n.2 == *b"_OSI" {
                        self.target(f)?;
                        return Ok(Obj::Int(self.ones));
                    }
                    self.find(&n, &f.scope).map(Target::Name)
                } else {
                    Some(self.target(f)?)
                };
                let t = self.target(f)?;
                match found {
                    Some(r) => {
                        self.put(&t, Obj::Ref(Box::new(r)), f)?;
                        Obj::Int(self.ones)
                    }
                    None => Obj::Int(0),
                }
            }
            0x13 => {
                let src = self.target(f)?;
                let (bit, len) = (self.arg(f)? as usize, self.arg(f)? as usize);
                let n = self.name()?;
                self.ns.insert(Self::resolve(&n, &f.scope), Obj::BufField { src: Box::new(src), bit, len });
                Obj::None
            }
            0x21 | 0x22 => {
                let v = self.arg(f)?;
                self.host.sleep(if op == 0x22 { v } else { 0 });
                Obj::None
            }
            0x23 => {
                self.target(f)?;
                self.le(2)?;
                Obj::Int(0)
            }
            0x24 | 0x26 | 0x27 => {
                self.target(f)?;
                Obj::None
            }
            0x25 => {
                self.target(f)?;
                self.term(f)?;
                Obj::Int(0)
            }
            0x28 | 0x29 => {
                let a = self.arg(f)?;
                let mut r = 0u64;
                for i in 0..16 {
                    r += if op == 0x29 { (a / 10u64.pow(i) % 10) << (4 * i) } else { (a >> (4 * i) & 0xF) * 10u64.pow(i) };
                }
                let t = self.target(f)?;
                self.store(&t, Obj::Int(r), f)?;
                Obj::Int(r)
            }
            0x30 => Obj::Int(2),
            0x31 => Obj::None,
            0x32 => return Err("Fatal dall'AML"),
            0x33 => {
                self.timer += 1;
                Obj::Int(self.timer * 10)
            }
            0x80 => {
                let n = self.name()?;
                let space = self.byte()?;
                let base = self.arg(f)?;
                self.arg(f)?;
                self.ns.insert(Self::resolve(&n, &f.scope), Obj::Region { space, base });
                Obj::None
            }
            0x81 | 0x86 | 0x87 => {
                let end = self.pkg()?;
                let k = match op {
                    0x81 => {
                        let n = self.name()?;
                        Kind::Region(self.find(&n, &f.scope).ok_or("regione assente")?)
                    }
                    0x86 => {
                        let (i, d) = (self.name()?, self.name()?);
                        Kind::Index(self.find(&i, &f.scope).ok_or("indice assente")?, self.find(&d, &f.scope).ok_or("dati assenti")?)
                    }
                    _ => {
                        let (r, b) = (self.name()?, self.name()?);
                        let (r, b) = (self.find(&r, &f.scope).ok_or("regione assente")?, self.find(&b, &f.scope).ok_or("banco assente")?);
                        Kind::Bank(r, b, self.arg(f)?)
                    }
                };
                let flags = self.byte()?;
                let scope = f.scope.clone();
                self.fields(end, k, flags, &scope)?;
                Obj::None
            }
            0x82 | 0x83 | 0x84 | 0x85 => {
                let end = self.pkg()?;
                let n = self.name()?;
                self.pc += [0, 6, 3, 0][(op - 0x82) as usize];
                let p = Self::resolve(&n, &f.scope);
                self.ns.insert(p.clone(), Obj::Device);
                self.scoped(p, end, f)?;
                Obj::None
            }
            0x88 => {
                let n = self.name()?;
                for _ in 0..3 {
                    self.term(f)?;
                }
                self.ns.insert(Self::resolve(&n, &f.scope), Obj::Region { space: 0xFF, base: 0 });
                Obj::None
            }
            _ => return Err("codice AML esteso non gestito"),
        })
    }
}

impl Frame {
    fn new(scope: Vec<u8>, args: [Obj; 7]) -> Self {
        Frame { locals: [const { Obj::None }; 8], args, scope }
    }
}

fn le(b: &[u8]) -> u64 {
    b.iter().take(8).rev().fold(0, |v, x| v << 8 | *x as u64)
}
fn getbits(b: &[u8], bit: usize, len: usize) -> Vec<u8> {
    let mut o = vec![0u8; len.div_ceil(8)];
    for i in 0..len {
        if b.get((bit + i) / 8).is_some_and(|x| x >> ((bit + i) % 8) & 1 != 0) {
            o[i / 8] |= 1 << (i % 8);
        }
    }
    o
}
fn setbits(b: &mut [u8], bit: usize, len: usize, v: &[u8]) {
    for i in 0..len {
        let s = v.get(i / 8).map_or(0, |x| x >> (i % 8) & 1);
        if let Some(d) = b.get_mut((bit + i) / 8) {
            *d = *d & !(1 << ((bit + i) % 8)) | s << ((bit + i) % 8);
        }
    }
}
