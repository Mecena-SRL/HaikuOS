//! Il lato PCI: accensione, anelli di descrittori, comandi al firmware e loro risposte, trame.
//! Formati dal driver mt76 di Linux (BSD-3-Clause-Clear, vedi `LICENSE-BSD`).
use crate::cmds::{id, Cmd};
use crate::regs::{self, *};
use crate::{fw, Error};
use haiku_nicdrv::Hw;

/// Un anello: registri, descrittori, posti.
#[derive(Clone, Copy)]
struct Ring {
    reg: u32,
    bd: usize,
    n: usize,
}
/// Trame, pezzi del firmware, comandi.
const TX: Ring = Ring { reg: TX_RING, bd: 0, n: 256 };
const LOAD: Ring = Ring { reg: TX_RING + 0x100, bd: 0x1000, n: 16 };
const CMDS: Ring = Ring { reg: TX_RING + 0x110, bd: 0x1100, n: 16 };
/// Avvisi prima dell'avvio del firmware, avvisi dopo, trame.
const RX: [Ring; 3] = [
    Ring { reg: RX_RING, bd: 0x1200, n: 32 },
    Ring { reg: RX_RING + 0x40, bd: 0x1400, n: 32 },
    Ring { reg: RX_RING + 0x20, bd: 0x1800, n: FRAMES },
];
/// L'MT7902 ha i comandi su un'altra coda, e gli avvisi tutti in un anello solo: il primo, che prende anche
/// il posto del secondo.
const CMDS_7902: Ring = Ring { reg: TX_RING + 0xf0, ..CMDS };
const RX_7902: [Ring; 3] = [Ring { n: 64, ..RX[0] }, Ring { n: 0, ..RX[1] }, RX[2]];
const FRAMES: usize = 384;

/// Un pezzo di firmware, un comando, una trama in uscita (descrittori in testa), una in arrivo.
const PART: usize = 4096;
const CMD: usize = 2048;
const TX_BUF: usize = 2048;
const TX_HEAD: usize = 128;
pub const RX_BUF: usize = 2048;

const LOAD_DATA: usize = 0x4000;
const CMD_DATA: usize = LOAD_DATA + LOAD.n * PART;
const TX_DATA: usize = CMD_DATA + CMDS.n * CMD;
const RX_DATA: usize = TX_DATA + TX.n * TX_BUF;
/// Trame ricevute messe da parte, nella stessa zona: la scheda non ne conosce l'indirizzo.
const STORE_AT: usize = RX_DATA + (32 + 32 + FRAMES) * RX_BUF;
pub const STORE: usize = 192;
pub const STORE_LEN: usize = 1600;
/// Memoria DMA che serve al driver.
pub const DMA_LEN: usize = STORE_AT + STORE * STORE_LEN;

/// Descrittore: pieno (o vuoto e consegnato) dalla scheda; ultimo pezzo.
const DONE: u32 = 1 << 31;
const LAST: u32 = 1 << 30;

/// Intestazione di un comando normale e di uno unificato.
const HEAD: usize = 64;
const HEAD_UNI: usize = 48;
/// Intestazione di un avviso; la descrizione che ha in testa (come le trame).
const EVENT: usize = 36;
const HEAD_RX: usize = 24;
/// Nell'MT7925 la descrizione è più lunga di otto byte.
const MORE_7925: usize = 8;

/// Come mandare una trama.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// Ethernet: la scheda mette l'intestazione 802.11, sceglie la velocità, riunisce e raggruppa.
    /// `more`: può riunire più pacchetti in una trama.
    Data { qos: bool, more: bool },
    /// 802.11 pronta (24 byte d'intestazione), alla velocità più bassa della banda.
    Plain { five: bool },
    /// Richiesta di gruppi: il numero di partenza lo scrive la scheda.
    Grouping { five: bool },
}

/// Pacchetto in `Card::pkt`, lungo `len`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Frame,
    /// Avviso o risposta del firmware: numero, numero esteso, a quale comando risponde (0 nessuno).
    Event { eid: u8, ext: u8, seq: u8, own: bool },
}
#[derive(Clone, Copy, Debug)]
pub struct Pkt {
    pub kind: Kind,
    /// Inizio del contenuto e fine.
    pub at: usize,
    pub end: usize,
}

pub struct Card<H: Hw> {
    pub hw: H,
    base: u32,
    /// Prossimo posto per anello in uscita, e quanti posti la scheda ha già letto (per risparmiare
    /// letture dei registri).
    write: [usize; 3],
    done: [usize; 3],
    read: [usize; 3],
    /// Posti ridati alla scheda ma non ancora annunciati, per l'anello delle trame.
    owed: usize,
    /// L'ultimo pezzo arrivato chiudeva un pacchetto.
    read_whole: bool,
    /// Buffer delle trame ancora in mano alla scheda.
    held: [u128; 2],
    next: usize,
    seq: u8,
    pub pkt: [u8; RX_BUF],
    /// Il firmware è caduto, o non risponde.
    pub dead: bool,
    pub chip: u32,
    /// È un MT7925: comandi, trame e registri della generazione dopo.
    pub new: bool,
    /// Coda dei comandi e anelli in arrivo di questo chip.
    cmds: Ring,
    rx: [Ring; 3],
}

fn le16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn le32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

impl<H: Hw> Card<H> {
    pub fn new(hw: H, new: bool) -> Result<Self, Error> {
        let base = hw.dma_base();
        if hw.dma_len() < DMA_LEN || base & 0xfff != 0 || base > u32::MAX as u64 - DMA_LEN as u64 {
            return Err(Error::Memory);
        }
        Ok(Card {
            hw,
            base: base as u32,
            write: [0; 3],
            done: [0; 3],
            read: [0; 3],
            owed: 0,
            read_whole: true,
            held: [0; 2],
            next: 0,
            seq: 0,
            pkt: [0; RX_BUF],
            dead: true,
            chip: 0,
            new,
            cmds: if new { CMDS_7902 } else { CMDS },
            rx: if new { RX_7902 } else { RX },
        })
    }

    pub fn set(&mut self, r: u32, bits: u32) {
        let v = self.hw.r32(r);
        self.hw.w32(r, v | bits);
    }
    fn clear(&mut self, r: u32, bits: u32) {
        let v = self.hw.r32(r);
        self.hw.w32(r, v & !bits);
    }
    fn until(&mut self, r: u32, mask: u32, want: u32, us: u64) -> Result<(), Error> {
        self.hw.wait(us, |h| h.r32(r) & mask == want).then_some(()).ok_or(Error::Step(r))
    }
    pub fn pause(&mut self, us: u64) {
        self.hw.wait(us, |_| false);
    }
    /// Punta la finestra mobile su un indirizzo interno: ritorna dove si vede.
    fn far(&mut self, addr: u32) -> u32 {
        if self.new {
            let v = self.hw.r32(WINDOW_SEL_7925);
            self.hw.w32(WINDOW_SEL_7925, v & 0xffff | addr & 0xffff_0000);
            self.hw.r32(WINDOW_SEL_7925);
            return WINDOW_7925 + (addr & 0xffff);
        }
        let v = self.hw.r32(WINDOW_SEL);
        self.hw.w32(WINDOW_SEL, v & !0xffff | addr >> 16);
        // La lettura fa arrivare la scrittura prima dell'accesso che segue.
        self.hw.r32(WINDOW_SEL);
        WINDOW + (addr & 0xffff)
    }

    /// Sveglia la scheda, la riconosce, la riporta da capo e prepara gli anelli.
    pub fn power_on(&mut self) -> Result<(), Error> {
        self.own()?;
        let r = self.far(CHIP);
        self.chip = self.hw.r32(r);
        if self.chip == u32::MAX {
            return Err(Error::Step(r));
        }
        if self.chip & 0xffff == 0x7902 {
            (self.cmds, self.rx) = (CMDS_7902, RX_7902);
        }
        if self.new {
            let r = self.far(MEMORY_CTL);
            self.set(r, 2);
        }
        self.reset()?;
        self.hw.w32(INT_ENABLE, 0);
        self.hw.w32(PCIE_INT, 0xff);
        self.dma_off(true)?;
        self.rings();
        self.dma_on();
        if self.new {
            self.own()?;
        } else {
            self.hw.w32(SWDEF_MODE, 0);
            // Il driver governa la scheda.
            let r = self.far(regs::DRIVER_OWN);
            self.hw.w32(r, 2);
            self.until(r, 1, 0, 500_000)?;
        }
        // Mai a riposo nel mezzo di un trasferimento.
        self.set(PCIE_PM, 1 << 8);
        self.dead = false;
        Ok(())
    }

    /// Toglie la scheda al suo firmware: prima gliela si lascia tutta, così parte da uno stato noto.
    fn own(&mut self) -> Result<(), Error> {
        for (want, owner) in [(1, 4), (2, 0)] {
            let mut ok = false;
            for _ in 0..10 {
                self.hw.w32(OWN, want);
                ok = self.hw.wait(50_000, |h| h.r32(OWN) & 4 == owner);
                if ok {
                    break;
                }
            }
            if !ok {
                return Err(Error::Step(OWN));
            }
        }
        Ok(())
    }

    fn subsystem(&mut self) -> u32 {
        if self.new { SUBSYS_RESET_7925 } else { self.far(SUBSYS_RESET) }
    }
    /// Il sottosistema Wi-Fi da capo.
    fn reset(&mut self) -> Result<(), Error> {
        let r = self.subsystem();
        self.clear(r, 1);
        self.pause(50_000);
        self.set(r, 1);
        self.until(r, 1 << 4, 1 << 4, 500_000)
    }

    fn dma_off(&mut self, force: bool) -> Result<(), Error> {
        self.clear(DMA_CFG, 1 | 1 << 2 | 1 << 15 | 1 << 21 | 1 << 27 | 1 << 28);
        self.until(DMA_CFG, 1 << 1 | 1 << 3, 0, 100_000)?;
        self.clear(DMA_EXT0, 1 << 6);
        self.set(SCHEDULER, 1 << 28);
        if force {
            self.clear(DMA_RST, 0x30);
            self.set(DMA_RST, 0x30);
        }
        Ok(())
    }

    fn rings(&mut self) {
        (self.write, self.done, self.read) = ([0; 3], [0; 3], [0; 3]);
        (self.owed, self.held, self.next, self.seq, self.read_whole) = (0, [0; 2], 0, 0, true);
        for r in [TX, self.cmds, LOAD] {
            for i in 0..r.n {
                self.hw.dma_write(r.bd + 16 * i, &[0; 16]);
                self.hw.dma_w32(r.bd + 16 * i + 4, DONE);
            }
            self.ring(r);
            if r.reg == TX.reg {
                self.hw.w32(TX_PREFETCH, 4);
            }
        }
        for q in 0..self.rx.len() {
            let r = self.rx[q];
            for i in 0..r.n {
                self.arm(q, i);
            }
            if r.n > 0 {
                self.ring(r);
            }
        }
    }
    fn ring(&mut self, r: Ring) {
        self.hw.w32(r.reg + 8, 0);
        self.hw.w32(r.reg + 12, 0);
        self.hw.w32(r.reg + 4, r.n as u32);
        self.hw.w32(r.reg, self.base + r.bd as u32);
    }

    /// Dà alla scheda il posto `i` dell'anello in arrivo `q`.
    fn arm(&mut self, q: usize, i: usize) {
        let bd = self.rx[q].bd + 16 * i;
        self.hw.dma_w32(bd, self.base + rx_buf(q, i) as u32);
        self.hw.dma_w32(bd + 8, 0);
        self.hw.dma_w32(bd + 12, 0);
        self.hw.dma_w32(bd + 4, (RX_BUF as u32) << 16);
    }

    fn dma_on(&mut self) {
        // Quanti descrittori la scheda legge in anticipo, e dove li tiene.
        let (rx, tx): (&[(u32, u32)], [(u32, u32); 2]) = if self.cmds.reg != CMDS.reg {
            (&[(0, 0), (1, 0x40), (2, 0x80), (3, 0xc0)], [(15, 0x2c0), (16, 0x300)])
        } else {
            (&[(0, 0), (2, 0x40), (3, 0x80), (4, 0xc0), (5, 0x100)], [(16, 0x340), (17, 0x380)])
        };
        for &(i, at) in rx {
            self.hw.w32(RX_PREFETCH + 4 * i, at << 16 | 4);
        }
        let first = rx.len() as u32 * 0x40;
        if self.new {
            for (i, at, n) in [(0, 0x100, 16), (1, 0x200, 16), (2, 0x300, 16), (3, 0x400, 16), (15, 0x500, 4), (16, 0x540, 4)] {
                self.hw.w32(TX_PREFETCH + 4 * i, at << 16 | n);
            }
        } else {
            for (i, at) in (0..7).map(|i| (i, first + 0x40 * i)).chain(tx) {
                self.hw.w32(TX_PREFETCH + 4 * i, at << 16 | 4);
            }
        }
        self.hw.w32(DMA_RST_TX, u32::MAX);
        if self.new {
            self.hw.w32(DMA_RST_RX, u32::MAX);
        }
        self.hw.w32(DMA_DELAY, 0);
        self.set(DMA_CFG, 0x5020_b870);
        self.set(DMA_CFG, 1 | 1 << 2);
        if self.new {
            self.set(DMA_EXT1, 1 << 28);
            self.set(DMA_PAUSE, 0xf00);
            self.set(DMA_PAUSE + 4, 0x7f00);
        }
        self.set(REINIT, 2);
        self.set(TO_HOST, 1);
        // Tutto letto dalla scheda: da qui tutti i posti in arrivo sono suoi.
        for r in self.rx.into_iter().filter(|r| r.n > 0) {
            self.hw.w32(r.reg + 8, r.n as u32 - 1);
        }
    }

    /// Spegne: niente più DMA, il sottosistema fermo.
    pub fn power_off(&mut self) {
        self.dead = true;
        let _ = self.dma_off(true);
        let r = self.subsystem();
        self.clear(r, 1);
        self.pause(1000);
        self.set(r, 1);
    }

    /// Aspetta un posto libero nell'anello in uscita `q` (1 pezzi, 2 comandi).
    fn slot(&mut self, q: usize, r: Ring) -> Result<usize, Error> {
        let i = self.write[q];
        let next = (i + 1) % r.n;
        if next == self.done[q] && !self.hw.wait(100_000, |h| h.r32(r.reg + 12) as usize % r.n != next) {
            self.dead = true;
            return Err(Error::Dead);
        }
        self.done[q] = self.hw.r32(r.reg + 12) as usize % r.n;
        Ok(i)
    }
    fn kick(&mut self, q: usize, r: Ring, i: usize, at: usize, len: usize) {
        let bd = r.bd + 16 * i;
        self.hw.dma_w32(bd, self.base + at as u32);
        self.hw.dma_w32(bd + 8, 0);
        self.hw.dma_w32(bd + 12, 0);
        self.hw.dma_w32(bd + 4, (len as u32) << 16 | LAST);
        self.write[q] = (i + 1) % r.n;
        self.hw.w32(r.reg + 8, self.write[q] as u32);
    }

    /// Spedisce un comando; ritorna il numero che la risposta porterà.
    pub fn post(&mut self, c: Cmd, body: &[u8]) -> Result<u8, Error> {
        if self.dead {
            return Err(Error::Dead);
        }
        let i = self.slot(2, self.cmds)?;
        self.seq = self.seq % 15 + 1;
        let seq = self.seq;
        let mut h = [0u8; HEAD];
        let n = if let Cmd::Uni(_) | Cmd::Put(_) | Cmd::Get(_) = c { HEAD_UNI } else { HEAD };
        let len = n + body.len();
        if len > CMD {
            return Err(Error::Memory);
        }
        // Descrittore di trasmissione: comando, coda del firmware.
        h[..4].copy_from_slice(&(len as u32 | 2 << 23 | 0x20 << 25).to_le_bytes());
        h[4..8].copy_from_slice(&if self.new { 0x4000 } else { 0x8001_0000u32 }.to_le_bytes());
        h[32..34].copy_from_slice(&(len as u16 - 32).to_le_bytes());
        if let Cmd::Uni(cid) | Cmd::Put(cid) | Cmd::Get(cid) = c {
            h[34] = cid;
            (h[37], h[39]) = (0xa0, seq);
            // Bit: con risposta, formato unificato, scrive.
            h[43] = match c {
                Cmd::Put(_) => 6,
                Cmd::Get(_) => 3,
                _ => 7,
            };
        } else {
            // Primo numero, secondo, domanda (0), ordine (1) o niente dei due (3), risposta estesa.
            let (cid, ext, set, ack) = match c {
                Cmd::Boot(c) => (c, 0, 3, 0),
                Cmd::Set(c) => (c, 0, 1, 0),
                Cmd::Ask(c) => (c, 0, 0, 0),
                Cmd::Ext(c) => (0xed, c, 1, 1),
                Cmd::ExtAsk(c) => (0xed, c, 0, 1),
                Cmd::Uni(_) | Cmd::Put(_) | Cmd::Get(_) => (0, 0, 0, 0),
            };
            h[35] = 0x80;
            (h[36], h[37], h[38], h[39]) = (cid, 0xa0, set, seq);
            (h[41], h[43]) = (ext, ack);
        }
        let at = CMD_DATA + i * CMD;
        self.hw.dma_write(at, &h[..n]);
        self.hw.dma_write(at + n, body);
        self.kick(2, self.cmds, i, at, len);
        Ok(seq)
    }

    /// Pezzo di firmware, così com'è.
    fn load(&mut self, data: &[u8]) -> Result<(), Error> {
        for p in data.chunks(PART) {
            let i = self.slot(1, LOAD)?;
            let at = LOAD_DATA + i * PART;
            self.hw.dma_write(at, p);
            self.kick(1, LOAD, i, at, p.len());
        }
        Ok(())
    }

    /// Comando durante il caricamento, con risposta in `pkt`: il byte che dice com'è andata.
    fn ask(&mut self, c: Cmd, body: &[u8]) -> Result<u8, Error> {
        let n = self.post(c, body)?;
        let end = self.hw.now_us() + 3_000_000;
        while self.hw.now_us() < end {
            if let Some(Pkt { kind: Kind::Event { ext, seq, .. }, .. }) = self.poll() {
                if seq == n {
                    return Ok(ext);
                }
            }
        }
        self.dead = true;
        Err(Error::Dead)
    }

    fn part(&mut self, p: fw::Part) -> Result<(), Error> {
        let mut b = [0u8; 12];
        b[..4].copy_from_slice(&p.addr.to_le_bytes());
        b[4..8].copy_from_slice(&(p.data.len() as u32).to_le_bytes());
        b[8..].copy_from_slice(&p.mode.to_le_bytes());
        // Gli indirizzi della memoria fissa si correggono, gli altri si riempiono.
        let c = if matches!(p.addr, 0x90_0000 | 0x20_0000) { id::PATCH_START } else { id::ADDRESS_LEN };
        self.ask(c, &b)?;
        self.load(p.data)
    }

    /// Carica i due file e fa partire il firmware.
    pub fn download(&mut self, patch: &[u8], image: &fw::Image) -> Result<(), Error> {
        self.post(id::POWER_CTRL, &[1, 0, 0, 0])?;
        self.until(FW_STATE, 7, 1, 1_000_000)?;
        // La correzione può essere già lì: il semaforo dice 1.
        match self.ask(id::PATCH_LOCK, &[1, 0, 0, 0])? {
            1 => {}
            2 => {
                let mut r = Ok(());
                for p in (0..).map_while(|i| fw::patch(patch, i)) {
                    r = r.and_then(|_| self.part(p));
                }
                r = r.and_then(|_| self.ask(id::PATCH_FINISH, &[0; 4]).map(|_| ()));
                r?;
                if self.ask(id::PATCH_LOCK, &[0; 4])? != 3 {
                    return Err(Error::Step(FW_STATE));
                }
            }
            _ => return Err(Error::Step(FW_STATE)),
        }
        for p in image.parts() {
            self.part(p)?;
        }
        let entry = image.entry();
        let mut b = [0u8; 8];
        b[0] = entry.is_some() as u8;
        b[4..].copy_from_slice(&entry.unwrap_or(0).to_le_bytes());
        self.ask(id::FW_START, &b)?;
        self.until(FW_STATE, 3, 3, 1_500_000).map_err(|_| Error::NoAlive)
    }

    /// Manda una trama per la riga `who` della tabella (`parts` in fila). Falso: coda piena.
    pub fn send(&mut self, way: Way, secure: bool, parts: &[&[u8]]) -> bool {
        let len: usize = parts.iter().map(|p| p.len()).sum();
        if self.dead || !(24..=TX_BUF - TX_HEAD).contains(&len) && !matches!(way, Way::Data { .. }) || len > TX_BUF - TX_HEAD {
            return false;
        }
        let i = self.write[0];
        let full = (i + 1) % TX.n;
        if full == self.done[0] {
            self.done[0] = self.hw.r32(TX.reg + 12) as usize % TX.n;
            if full == self.done[0] {
                return false;
            }
        }
        // Il buffer torna libero quando la scheda ha trasmesso, non quando ha letto.
        let Some(k) = (0..TX.n).map(|k| (self.next + k) % TX.n).find(|k| self.held[k / 128] >> (k % 128) & 1 == 0) else { return false };
        let at = TX_DATA + k * TX_BUF;
        let mut d = [0u32; 16];
        let head = parts[0];
        // Fino a 15 tentativi.
        d[3] = 15 << 11 | (secure as u32) << 1;
        d[5] = 1;
        let kind = |sub: u32, frame: u32| (frame << 4 | sub, frame << 20 | sub << 16);
        // La coda: 1 traffico normale, 16 gestione.
        match way {
            Way::Data { qos, more } => {
                d[0] = 1 << 25;
                d[1] = 1 << 15;
                let (a, b) = kind(if qos { 8 } else { 0 }, 2);
                (d[2], d[7]) = (a, b | (more as u32) << 10);
            }
            Way::Plain { five } | Way::Grouping { five } => {
                let (frame, sub) = (head[0] as u32 >> 2 & 3, head[0] as u32 >> 4);
                let ask = matches!(way, Way::Grouping { .. });
                d[0] = if frame == 0 { 16 } else { 1 } << 25;
                // 802.11, 24 byte d'intestazione, priorità 7 per la gestione.
                d[1] = 12 << 11 | 2 << 16 | if frame == 0 && !ask { 7 } else { 0 } << 20;
                let (a, b) = kind(sub, frame);
                d[2] = a | 1 << 31 | 1 << 13 | ((head[4] & 1) as u32) << 10;
                d[3] |= 1 << 28;
                d[5] |= (ask as u32) << 14;
                // 1 Mbit/s o 6, a 20 MHz; tutte le antenne.
                d[6] = 1 << 2 | if five { 0x4b << 16 } else { 0 };
                d[7] = b | 24 << 11;
            }
        }
        if self.new {
            d = describe(way, secure, head);
        } else {
            d[1] |= 1 << 31;
        }
        d[0] |= len as u32 + 32;
        d[1] |= crate::cmds::PEER as u32;
        // Numero del buffer (bit 15: valido), poi dove sta la trama.
        d[8] = k as u32 | 1 << 15;
        d[10] = self.base + (at + TX_HEAD) as u32;
        d[11] = len as u32 | 1 << 15;
        let mut b = [0u8; 64];
        for (o, w) in b.chunks_exact_mut(4).zip(d) {
            o.copy_from_slice(&w.to_le_bytes());
        }
        self.hw.dma_write(at, &b);
        let mut o = at + TX_HEAD;
        for p in parts {
            self.hw.dma_write(o, p);
            o += p.len();
        }
        self.held[k / 128] |= 1 << (k % 128);
        self.next = (k + 1) % TX.n;
        self.kick(0, TX, i, at, 64);
        true
    }

    /// Trame non ancora trasmesse.
    pub fn pending(&self) -> u32 {
        self.held.iter().map(|h| h.count_ones()).sum()
    }

    pub fn save(&mut self, slot: usize, f: &[u8]) {
        assert!(slot < STORE && f.len() <= STORE_LEN);
        self.hw.dma_write(STORE_AT + slot * STORE_LEN, f);
    }
    pub fn fetch(&mut self, slot: usize, f: &mut [u8]) {
        assert!(slot < STORE && f.len() <= STORE_LEN);
        self.hw.dma_read(STORE_AT + slot * STORE_LEN, f);
    }

    /// Copia in `pkt` il prossimo pacchetto dell'anello `q` e ridà il posto: quanto è lungo.
    fn take(&mut self, q: usize) -> Option<usize> {
        let (r, i) = (self.rx[q], self.read[q]);
        if r.n == 0 {
            return None;
        }
        let info = self.hw.dma_r32(r.bd + 16 * i + 4);
        if info & DONE == 0 {
            // Niente in arrivo: si dice alla scheda dei posti già liberi.
            if q == 2 && self.owed > 0 {
                self.owed = 0;
                self.hw.w32(r.reg + 8, ((i + r.n - 1) % r.n) as u32);
            }
            return None;
        }
        // Un pacchetto sta in un posto solo; i pezzi di uno più grande si scartano.
        let whole = info & LAST != 0 && self.read_whole;
        self.read_whole = info & LAST != 0;
        let len = (info >> 16 & 0x3fff) as usize;
        let len = if whole && len <= RX_BUF { len } else { 0 };
        self.hw.dma_read(rx_buf(q, i), &mut self.pkt[..len]);
        self.arm(q, i);
        self.read[q] = (i + 1) % r.n;
        self.owed += (q == 2) as usize;
        if q != 2 || self.owed >= 16 {
            if q == 2 {
                self.owed = 0;
            }
            self.hw.w32(r.reg + 8, i as u32);
        }
        Some(len)
    }

    /// Prossima trama o avviso, in `pkt`. Le conferme di trasmissione si sbrigano qui.
    pub fn poll(&mut self) -> Option<Pkt> {
        loop {
            let len = (0..self.rx.len()).find_map(|q| self.take(q))?;
            if len < 8 {
                continue;
            }
            let d = le32(&self.pkt, 0);
            let end = (d as usize & 0xffff).min(len);
            let o = if self.new { MORE_7925 } else { 0 };
            let kind = match (d >> 27, d >> 16 & 0xf) {
                (2 | 8, _) | (7, 1) if end >= HEAD_RX + o => Kind::Frame,
                (7, _) if end >= EVENT + o => {
                    let p = &self.pkt[o..];
                    Kind::Event { eid: p[28], ext: p[32], seq: p[29], own: p[30] & 4 != 0 }
                }
                (6, _) => {
                    self.freed(end);
                    continue;
                }
                _ => continue,
            };
            return Some(Pkt { kind, at: if kind == Kind::Frame { 0 } else { EVENT + o }, end });
        }
    }

    /// La scheda ha finito con queste trame, trasmesse o abbandonate.
    fn freed(&mut self, end: usize) {
        let mut left = le16(&self.pkt, 2) & 0x3ff;
        for w in self.pkt[8.min(end)..end].chunks_exact(4) {
            if left == 0 {
                break;
            }
            let w = le32(w, 0);
            // Bit 31: per quale stazione sono le seguenti. Nell'MT7925 il bit 30 dice com'è andata, e gli
            // altri sono per due trame (0x7fff: nessuna).
            let pair = match (w >> 31, self.new, w >> 30 & 1) {
                (0, false, _) => [w >> 16 & 0x7fff, 0x7fff],
                (0, true, 0) => [w & 0x7fff, w >> 15 & 0x7fff],
                _ => continue,
            };
            for k in pair.into_iter().filter(|&k| k != 0x7fff) {
                left = left.saturating_sub(1);
                let k = k as usize;
                if k < TX.n {
                    self.held[k / 128] &= !(1 << (k % 128));
                }
            }
        }
    }
}

/// Come partono le trame nell'MT7925 (`head`: l'inizio della trama 802.11).
fn describe(way: Way, secure: bool, head: &[u8]) -> [u32; 16] {
    let mut d = [0u32; 16];
    // Fino a 15 tentativi; un pacchetto solo per descrittore, via dal collegamento della riga.
    d[3] = 15 << 11 | (secure as u32) << 1;
    d[5] = 1;
    d[6] = 0x1c;
    match way {
        Way::Data { qos, more } => {
            d[0] = 1 << 25;
            d[1] = 1 << 20;
            d[2] = 2 << 4 | if qos { 8 } else { 0 };
            d[3] |= (more as u32) << 5;
        }
        Way::Plain { five } | Way::Grouping { five } => {
            let (frame, sub) = (head[0] as u32 >> 2 & 3, head[0] as u32 >> 4);
            d[0] = if frame == 0 { 16 } else { 1 } << 25;
            // Velocità fissa, 802.11 con 24 byte d'intestazione; la richiesta di gruppi si riconosce da qui.
            let ask = if let Way::Grouping { .. } = way { 2 << 21 } else { 0 };
            d[1] = 1 << 31 | 12 << 16 | 2 << 14 | ask;
            d[2] = frame << 4 | sub;
            // Mai in un gruppo; a tutti.
            d[3] |= 1 << 28 | ((head[4] & 1) as u32) << 4;
            // Dalla tabella delle velocità: 1 Mbit/s o 6.
            d[6] |= if five { 0x12 } else { 0x0e } << 16;
        }
    }
    d
}

fn rx_buf(q: usize, i: usize) -> usize {
    RX_DATA + ([0, 32, 64][q] + i) * RX_BUF
}
