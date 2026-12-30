//! Thunderbolt 1 e 2 nei Mac (Cactus Ridge, Falcon Ridge): il sistema fa da «connection manager».
//! Parla col controller (NHI) sull'anello 0, riconosce i router collegati e apre il collegamento
//! PCIe verso di loro. Sui PC Intel quel lavoro è del firmware del controller: [`icm`]; con l'USB4 di
//! AMD e degli Intel recenti è del sistema: [`usb4`]. Fatti su registri e pacchetti studiati in Linux (`drivers/thunderbolt`, GPL,
//! non copiato); codice nostro. Sans-io: il kernel dà l'hardware con [`Bus`]. docs/thunderbolt.md
#![no_std]

extern crate alloc;

pub mod icm;
pub mod pci;
pub mod usb4;

/// Registri del NHI e 4 KB di memoria che il controller legge e scrive (DMA).
pub trait Bus {
    fn r32(&mut self, reg: usize) -> u32;
    fn w32(&mut self, reg: usize, v: u32);
    fn mem(&mut self) -> &mut [u8];
    /// Indirizzo di `mem()` come lo vede il controller.
    fn phys(&self) -> u64;
    fn now_us(&mut self) -> u64;
}

pub const TX_RING: usize = 0x0_0000;
pub const RX_RING: usize = 0x0_8000;
pub const TX_OPTIONS: usize = 0x1_9800;
pub const RX_OPTIONS: usize = 0x2_9800;
/// Opzioni dell'anello: acceso, pacchetti interi (rimette EOF e SOF).
pub const RING_ENABLE: u32 = 1 << 31;
pub const RING_RAW: u32 = 1 << 30;
/// Stato di un descrittore.
pub const DONE: u32 = 2;
pub const POSTED: u32 = 4;
const INTERRUPT: u32 = 8;

/// Tipi di pacchetto del canale di controllo.
pub const READ: u8 = 1;
pub const WRITE: u8 = 2;
pub const ERROR: u8 = 3;
pub const NOTICE_ACK: u8 = 4;
/// Attaccato o staccato qualcosa a una porta.
pub const PLUG: u8 = 5;
/// Spazi di configurazione.
pub const HOPS: u8 = 0;
pub const PORT: u8 = 1;
pub const SWITCH: u8 = 2;
/// Tipi di porta.
pub const LANE: u32 = 0x00_0001;
pub const PCIE_DOWN: u32 = 0x10_0101;
pub const PCIE_UP: u32 = 0x10_0102;

pub const SLOTS: usize = 8;
pub const FRAME: usize = 256;
pub const TX_DESC: usize = 0x000;
pub const RX_DESC: usize = 0x100;
const TX_BUF: usize = 0x200;
pub const RX_BUF: usize = 0x800;
/// HopID dei percorsi PCIe.
const HOP: u32 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Nessuna risposta: di solito non c'è niente collegato.
    Timeout,
    /// Il router ha risposto con un errore.
    Remote(u8),
}

/// CRC32C (Castagnoli), come lo vuole il canale di controllo.
pub fn crc32c(data: &[u8]) -> u32 {
    !data.iter().fold(!0u32, |c, &b| (0..8).fold(c ^ b as u32, |c, _| c >> 1 ^ 0x82F6_3B78 & (c & 1).wrapping_neg()))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Router {
    /// Porte attraversate, 8 bit per livello; 0 è il controller del Mac.
    pub route: u64,
    pub vendor: u16,
    pub device: u16,
    /// Porta verso il Mac, e numero dell'ultima porta.
    pub up: u8,
    pub max: u8,
    /// Porta PCIe: verso il basso libera (nel Mac) o verso l'alto (nel dispositivo); 0 se manca.
    pub pcie: u8,
}

pub struct Nhi<B: Bus> {
    pub bus: B,
    tx: usize,
    rx: usize,
    seq: u32,
    /// Avvisi arrivati mentre si aspettava altro: strada, porta, staccato.
    plugs: alloc::vec::Vec<(u64, u8, bool)>,
}

/// Avvisi tenuti al massimo: un dispositivo che ne manda senza fine non riempie la memoria.
const PLUGS: usize = 64;

impl<B: Bus> Nhi<B> {
    /// Accende l'anello 0 nei due versi.
    pub fn new(bus: B) -> Self {
        let mut n = Nhi { bus, tx: 0, rx: 0, seq: 0, plugs: alloc::vec::Vec::new() };
        n.start();
        n
    }

    /// Anelli da capo, anche dopo un azzeramento del controller.
    fn start(&mut self) {
        let bus = &mut self.bus;
        // Il firmware può aver lasciato gli anelli accesi.
        bus.w32(TX_OPTIONS, 0);
        bus.w32(RX_OPTIONS, 0);
        bus.mem().fill(0);
        let base = bus.phys();
        for (ring, desc) in [(TX_RING, TX_DESC), (RX_RING, RX_DESC)] {
            bus.w32(ring, (base + desc as u64) as u32);
            bus.w32(ring + 4, ((base + desc as u64) >> 32) as u32);
            // Con gli indici di prima il controller manderebbe subito descrittori mai scritti.
            bus.w32(ring + 8, 0);
        }
        bus.w32(TX_RING + 12, SLOTS as u32);
        bus.w32(RX_RING + 12, (FRAME as u32) << 16 | SLOTS as u32);
        bus.w32(TX_OPTIONS + 4, 0);
        bus.w32(TX_OPTIONS, RING_ENABLE | RING_RAW);
        bus.w32(RX_OPTIONS + 4, 0xFFFF_FFFF); // tutti i SOF ed EOF
        bus.w32(RX_OPTIONS, RING_ENABLE);
        (self.tx, self.rx) = (0, 0);
        for i in 0..SLOTS {
            self.desc(RX_DESC, i, RX_BUF + i * FRAME, POSTED | INTERRUPT, 0);
        }
        // Un posto resta vuoto: se no anello pieno e vuoto si confondono.
        self.bus.w32(RX_RING + 8, SLOTS as u32 - 1);
    }

    fn desc(&mut self, ring: usize, i: usize, buf: usize, flags: u32, info: u32) {
        let at = self.bus.phys() + buf as u64;
        let d = &mut self.bus.mem()[ring + 16 * i..][..16];
        d[..8].copy_from_slice(&at.to_le_bytes());
        d[8..12].copy_from_slice(&(info | flags << 20).to_le_bytes());
        d[12..].fill(0);
    }

    fn word(&mut self, at: usize) -> u32 {
        // Lettura volatile: la scrive il controller.
        let p = &self.bus.mem()[at];
        u32::from_le(unsafe { core::ptr::read_volatile(p as *const u8 as *const u32) })
    }

    fn send(&mut self, kind: u8, words: &[u32]) {
        let (i, len) = (self.tx, words.len() * 4 + 4);
        let at = TX_BUF + 64 * i;
        let m = &mut self.bus.mem()[at..at + len];
        for (k, w) in words.iter().enumerate() {
            m[4 * k..4 * k + 4].copy_from_slice(&w.to_be_bytes());
        }
        let crc = crc32c(&m[..len - 4]);
        m[len - 4..].copy_from_slice(&crc.to_be_bytes());
        self.desc(TX_DESC, i, at, POSTED | INTERRUPT, len as u32 | (kind as u32) << 12 | (kind as u32) << 16);
        core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
        self.tx = (i + 1) % SLOTS;
        self.bus.w32(TX_RING + 8, (self.tx as u32) << 16);
    }

    /// Il prossimo pacchetto arrivato con CRC giusto: tipo, parole in `out`, quante.
    fn recv(&mut self, out: &mut [u32; 64]) -> Option<(u8, usize)> {
        let i = self.rx;
        let info = self.word(RX_DESC + 16 * i + 8);
        if info >> 20 & DONE == 0 {
            return None;
        }
        let (len, kind) = ((info & 0xFFF) as usize, (info >> 12 & 0xF) as u8);
        let at = RX_BUF + i * FRAME;
        let good = (8..=FRAME).contains(&len) && len % 4 == 0 && {
            let m = &self.bus.mem()[at..at + len];
            for (w, c) in out.iter_mut().zip(m[..len - 4].chunks_exact(4)) {
                *w = u32::from_be_bytes([c[0], c[1], c[2], c[3]]);
            }
            // Il firmware non promette il CRC sui messaggi suoi: non attraversano il cavo.
            matches!(kind, icm::EVENT | icm::ANSWER) || crc32c(&m[..len - 4]).to_be_bytes() == m[len - 4..]
        };
        self.desc(RX_DESC, i, at, POSTED | INTERRUPT, 0);
        self.rx = (i + 1) % SLOTS;
        // Il posto vuoto si sposta su quello appena letto.
        self.bus.w32(RX_RING + 8, i as u32);
        Some(if good { (kind, len / 4 - 1) } else { (0, 0) })
    }

    /// Un pacchetto che non risponde a nessuno: gli avvisi vanno confermati, se no il router li ripete.
    /// Vero se lo era.
    fn notice(&mut self, kind: u8, r: &[u32; 64], len: usize) -> bool {
        if len < 3 {
            return false;
        }
        let from = ((r[0] & 0x7FFF_FFFF) as u64) << 32 | r[1] as u64;
        let head = [r[0] & 0x7FFF_FFFF, r[1]];
        match (kind, r[2] as u8) {
            (PLUG, _) => {
                let (port, gone) = (r[2] as u8 & 0x3F, r[2] >> 31 != 0);
                self.send(ERROR, &[head[0], head[1], 7 | (port as u32) << 8 | (2 + gone as u32) << 30]);
                if self.plugs.len() < PLUGS {
                    self.plugs.push((from, port, gone));
                }
            }
            // Avvisi di schermi e di risveglio: qui non interessano a nessuno.
            (ERROR, 32 | 35..=37) => self.send(NOTICE_ACK, &head),
            // Errori di passaggio sul cavo.
            (ERROR, 1 | 12 | 13 | 33 | 34 | 38 | 39) => {}
            _ => return false,
        }
        true
    }

    /// Una richiesta e la sua risposta. Ritorna la porta scritta nella risposta.
    fn ask(&mut self, kind: u8, route: u64, space: u8, port: u8, offset: u16, data: &mut [u32]) -> Result<u8, Error> {
        let addr = offset as u32 | (data.len() as u32) << 13 | (port as u32) << 19 | (space as u32) << 25 | self.seq << 27;
        self.seq = (self.seq + 1) & 3;
        let mut req = [(route >> 32) as u32, route as u32, addr, 0, 0, 0, 0, 0];
        let n = if kind == WRITE { 3 + data.len() } else { 3 };
        if kind == WRITE {
            req[3..n].copy_from_slice(data);
        }
        self.send(kind, &req[..n]);
        // Un router presente risponde in pochi ms.
        let end = self.bus.now_us() + 20_000;
        let mut r = [0; 64];
        while self.bus.now_us() < end {
            let Some((got, len)) = self.recv(&mut r) else { continue };
            if self.notice(got, &r, len) {
                continue;
            }
            // Solo le risposte (bit alto) di chi abbiamo chiamato; gli avvisi si ignorano.
            let from = ((r[0] & 0x7FFF_FFFF) as u64) << 32 | r[1] as u64;
            if len < 3 || r[0] >> 31 == 0 || from != route {
                continue;
            }
            if got == ERROR {
                return Err(Error::Remote(r[2] as u8));
            }
            let want = if kind == READ { 3 + data.len() } else { 3 };
            if got != kind || len != want || r[2] & 0x1FFF != offset as u32 || r[2] >> 27 != addr >> 27 {
                continue;
            }
            if kind == READ {
                data.copy_from_slice(&r[3..want]);
            }
            return Ok((r[2] >> 19 & 0x3F) as u8);
        }
        Err(Error::Timeout)
    }

    pub fn read(&mut self, route: u64, space: u8, port: u8, offset: u16, data: &mut [u32]) -> Result<u8, Error> {
        self.ask(READ, route, space, port, offset, data)
    }

    pub fn write(&mut self, route: u64, space: u8, port: u8, offset: u16, data: &[u32]) -> Result<(), Error> {
        let mut d = [0; 4];
        d[..data.len()].copy_from_slice(data);
        self.ask(WRITE, route, space, port, offset, &mut d[..data.len()]).map(|_| ())
    }

    /// Posizione della capacità `id` nello spazio di una porta.
    fn cap(&mut self, route: u64, port: u8, first: u32, id: u32) -> Option<u16> {
        let mut at = first as u16;
        // Al massimo 16: una lista rotta non ci tiene qui.
        for _ in 0..16 {
            let mut w = [0];
            if at == 0 {
                break;
            }
            self.read(route, PORT, port, at, &mut w).ok()?;
            if w[0] >> 8 & 0xFF == id {
                return Some(at);
            }
            at = (w[0] & 0xFF) as u16;
        }
        None
    }

    /// Il router in fondo a `route`: lo si configura e si cerca la sua porta PCIe.
    pub fn router(&mut self, route: u64) -> Result<Router, Error> {
        let mut h = [0; 5];
        let up = self.read(route, SWITCH, 0, 0, &mut h)?;
        let max = (h[1] >> 14 & 0x3F) as u8;
        let depth = (64 - route.leading_zeros()).div_ceil(8);
        // Porta a monte, profondità, strada, «configurato», avvisi ogni 255 ms.
        h[1] = h[1] & !(0x3F << 8 | 7 << 20) | (up as u32) << 8 | depth << 20;
        h[2] = route as u32;
        h[3] = (route >> 32) as u32 & 0x7FFF_FFFF | 1 << 31;
        h[4] = h[4] & !0xFF | 0xFF;
        self.write(route, SWITCH, 0, 1, &h[1..5])?;
        let mut r = Router { route, vendor: h[0] as u16, device: (h[0] >> 16) as u16, up, max, pcie: 0 };
        let want = if route == 0 { PCIE_DOWN } else { PCIE_UP };
        for p in 1..=max {
            let mut c = [0; 3];
            if self.read(route, PORT, p, 0, &mut c).is_ok() && c[2] & 0xFF_FFFF == want {
                // Nel Mac ce n'è una per dispositivo: si salta quella già in uso.
                if route != 0 || self.pcie_on(route, p) == Some(false) {
                    r.pcie = p;
                    break;
                }
            }
        }
        Ok(r)
    }

    /// Posizione di `ADP_PCIE_CS_0` nella porta `p`.
    fn pcie_cs(&mut self, route: u64, p: u8) -> Option<u16> {
        let mut c = [0; 2];
        self.read(route, PORT, p, 0, &mut c).ok()?;
        self.cap(route, p, c[1] & 0xFF, 4)
    }

    fn pcie_on(&mut self, route: u64, p: u8) -> Option<bool> {
        let at = self.pcie_cs(route, p)?;
        let mut w = [0];
        self.read(route, PORT, p, at, &mut w).ok()?;
        Some(w[0] >> 31 != 0)
    }

    /// Voce di percorso nella porta d'ingresso `port`: avanti su `out` con l'HopID 8.
    fn hop(&mut self, route: u64, port: u8, out: u8, credits: u32) -> Result<(), Error> {
        let first = HOP | (out as u32) << 11 | credits << 17 | 1 << 31;
        // Peso 1, priorità 3, controllo di flusso in ingresso, e in uscita solo al primo passo.
        let second = 1 | 3 << 8 | 1 << 24 | if route == 0 { 1 << 25 } else { 0 };
        self.write(route, HOPS, port, 2 * HOP as u16, &[first, second])
    }

    /// Collegamento PCIe tra il controller `host` e il dispositivo `dev` attaccato direttamente.
    /// Falso se uno dei due non ha la porta PCIe libera.
    pub fn tunnel(&mut self, host: &Router, dev: &Router) -> Result<bool, Error> {
        if host.pcie == 0 || dev.pcie == 0 || dev.route > 0x3F || self.pcie_on(dev.route, dev.pcie) != Some(false) {
            return Ok(false);
        }
        let lane = dev.route as u8;
        // Dall'ultimo passo al primo, poi si accendono le porte.
        self.hop(dev.route, dev.up, dev.pcie, 16)?;
        self.hop(0, host.pcie, lane, 7)?;
        self.hop(0, lane, host.pcie, 16)?;
        self.hop(dev.route, dev.pcie, dev.up, 7)?;
        for (route, p) in [(dev.route, dev.pcie), (0, host.pcie)] {
            let Some(at) = self.pcie_cs(route, p) else { return Ok(false) };
            self.write(route, PORT, p, at, &[1 << 31])?;
        }
        Ok(true)
    }

    /// Il controller del Mac e ciò che gli è attaccato (primo livello): apre i collegamenti che
    /// mancano. `found` riceve ogni dispositivo e se è stato collegato adesso.
    pub fn scan(&mut self, mut found: impl FnMut(Router, bool)) -> Result<(), Error> {
        let mut host = self.router(0)?;
        for p in 1..=host.max {
            let mut c = [0; 3];
            if p == host.up || self.read(0, PORT, p, 0, &mut c).is_err() || c[2] & 0xFF_FFFF != LANE {
                continue;
            }
            let Ok(dev) = self.router(p as u64) else { continue };
            let new = self.tunnel(&host, &dev)?;
            found(dev, new);
            if new {
                host = self.router(0)?; // la prossima porta PCIe libera
            }
        }
        Ok(())
    }
}
