//! La scheda sotto il protocollo: accensione, caricamento del firmware, anelli, comandi.
//! Tutto a interrogazione, senza interrupt: chi chiama gira già in un ciclo.
use haiku_nicdrv::Hw;

use crate::chip::Chip;
use crate::fw::{Image, Part, MAX_SECTIONS};
use crate::regs::*;
use crate::Error;

const PAGE: usize = 4096;
/// Voci degli anelli di ricezione e buffer concessi davvero (multiplo di 8).
const RX_RING: usize = 512;
pub const RX_BUFS: usize = 96;
/// Code: comandi, gestione, dati.
const CMD_SLOTS: usize = 32;
/// I comandi vanno uno alla volta: bastano pochi buffer a rotazione.
const CMD_BUFS: usize = 4;
pub const MGMT: usize = 0;
pub const DATA: usize = 1;
const SLOTS: [usize; 2] = [16, 64];
const SLOT_LEN: [usize; 2] = [1024, 2048];
/// Una scrittura di comando o di trama più lunga dei primi 20 byte va in un secondo pezzo.
const TB0: usize = 20;
const TFD: usize = 256;

/// Zona DMA: pagine fisse, poi il firmware.
const RX_FREE: usize = 0;
const RX_USED: usize = PAGE;
const RX_STATUS: usize = 2 * PAGE;
const CTXT: usize = 3 * PAGE;
const BYTE_COUNT: [usize; 2] = [4 * PAGE, 5 * PAGE];
const CMD_RING: usize = 6 * PAGE;
const TX_RING: [usize; 2] = [8 * PAGE, 9 * PAGE];
const CMD_BUF: usize = 13 * PAGE;
const TX_BUF: [usize; 2] = [17 * PAGE, 21 * PAGE];
const RX_BUF: usize = 53 * PAGE;
const FW: usize = RX_BUF + RX_BUFS * PAGE;
/// Zona DMA richiesta: contigua, 2 MB.
pub const DMA_LEN: usize = 512 * PAGE;

/// Intestazione di un pacchetto ricevuto (risposta, avviso o trama).
#[derive(Clone, Copy, Debug)]
pub struct Pkt {
    pub cmd: u8,
    /// 0 per i comandi storici, che il firmware marca 0 o 1.
    pub group: u8,
    pub seq: u16,
    /// Byte in `Card::pkt`.
    pub len: usize,
}

#[derive(Clone, Copy, Default)]
struct TxQueue {
    /// Numero dato dal firmware.
    id: Option<u16>,
    write: u8,
    read: u8,
    /// Ultimo progresso (µs): una coda piena e ferma vuol dire firmware bloccato.
    moved: u64,
}

pub struct Card<'f, H: Hw> {
    pub hw: H,
    pub chip: Chip,
    fw: Image<'f>,
    pub mac: [u8; 6],
    /// Contenuto dell'ultimo pacchetto, senza intestazione.
    pub pkt: [u8; PAGE],
    rx_read: usize,
    rx_write: usize,
    /// Buffer aperto (numero, prossimo byte): può portare più pacchetti.
    open: Option<(u16, usize)>,
    cmd_write: u8,
    q: [TxQueue; 2],
    /// Firmware caduto: serve un riavvio.
    pub dead: bool,
    next_check: u64,
}

fn le16(b: &[u8], o: usize) -> u16 {
    b.get(o..o + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]))
}
fn le32(b: &[u8], o: usize) -> u32 {
    b.get(o..o + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

pub fn sleep<H: Hw>(hw: &mut H, us: u64) {
    hw.wait(us, |_| false);
}

fn set<H: Hw>(hw: &mut H, off: u32, bits: u32) {
    let v = hw.r32(off);
    hw.w32(off, v | bits);
}
fn clear<H: Hw>(hw: &mut H, off: u32, bits: u32) {
    let v = hw.r32(off);
    hw.w32(off, v & !bits);
}
fn prph_read<H: Hw>(hw: &mut H, a: u32) -> u32 {
    hw.w32(PRPH_RADDR, window(a));
    hw.r32(PRPH_RDAT)
}
fn prph_write<H: Hw>(hw: &mut H, a: u32, v: u32) {
    hw.w32(PRPH_WADDR, window(a));
    hw.w32(PRPH_WDAT, v);
}

/// Tiene sveglio il MAC finché `f` usa i registri interni.
fn awake<H: Hw, R>(hw: &mut H, f: impl FnOnce(&mut H) -> R) -> Result<R, Error> {
    set(hw, GP_CNTRL, GP_ACCESS_REQ);
    sleep(hw, 2);
    let ok = hw.wait(15_000, |h| h.r32(GP_CNTRL) & (GP_CLOCK_READY | GP_SLEEPING) == GP_CLOCK_READY);
    let r = ok.then(|| f(hw));
    clear(hw, GP_CNTRL, GP_ACCESS_REQ);
    r.ok_or(Error::Silent)
}

/// Chiede la scheda al firmware di gestione della macchina.
fn prepare<H: Hw>(hw: &mut H) -> Result<(), Error> {
    fn ready<H: Hw>(hw: &mut H) -> bool {
        set(hw, HW_IF_CONFIG, IF_NIC_READY);
        let ok = hw.wait(50, |h| h.r32(HW_IF_CONFIG) & IF_NIC_READY != 0);
        if ok {
            set(hw, MBOX_SET, 0x20);
        }
        ok
    }
    if hw.r32(HW_REV) == u32::MAX {
        return Err(Error::Silent);
    }
    if ready(hw) {
        return Ok(());
    }
    set(hw, LINK_PWR, 0x8000_0000);
    sleep(hw, 1000);
    for _ in 0..10 {
        set(hw, HW_IF_CONFIG, IF_PREPARE);
        let end = hw.now_us() + 150_000;
        while hw.now_us() < end {
            if ready(hw) {
                return Ok(());
            }
            sleep(hw, 200);
        }
        sleep(hw, 25_000);
    }
    Err(Error::Busy)
}

fn reset<H: Hw>(hw: &mut H) -> Result<(), Error> {
    set(hw, RESET, RESET_SW);
    sleep(hw, 5500);
    prepare(hw)
}

fn clock_on<H: Hw>(hw: &mut H) -> Result<(), Error> {
    set(hw, GP_CNTRL, GP_INIT_DONE);
    hw.wait(25_000, |h| h.r32(GP_CNTRL) & GP_CLOCK_READY != 0).then_some(()).ok_or(Error::Silent)
}

fn apm_init<H: Hw>(hw: &mut H) -> Result<(), Error> {
    set(hw, GIO_CHICKEN, 0x0080_0000);
    set(hw, HPET_MEM, 0xffff_0000);
    set(hw, HW_IF_CONFIG, IF_HAP_WAKE);
    set(hw, GIO, 2);
    clock_on(hw)
}

/// Ferma il DMA e spegne il MAC. Dopo, la zona DMA è di nuovo nostra.
fn stop<H: Hw>(hw: &mut H) {
    hw.w32(INT_MASK, 0);
    set(hw, RESET, RESET_STOP_MASTER);
    hw.wait(100, |h| h.r32(RESET) & RESET_MASTER_OFF != 0);
    set(hw, RESET, RESET_SW);
    sleep(hw, 5500);
    clear(hw, GP_CNTRL, GP_INIT_DONE);
}

/// Sveglia la scheda fino all'orologio acceso.
fn power_up<H: Hw>(hw: &mut H, integrated: bool) -> Result<(), Error> {
    prepare(hw)?;
    // Bit che farebbe sopravvivere il vecchio stato al reset.
    let hpm = prph_read(hw, prph::HPM_DEBUG);
    if hpm & 0xffff_fff0 != 0xa5a5_a5a0 && hpm & 1 << 12 != 0 {
        if prph_read(hw, prph::WPROT) & 1 << 12 != 0 {
            return Err(Error::Busy);
        }
        prph_write(hw, prph::HPM_DEBUG, hpm & !(1 << 12));
    }
    reset(hw)?;
    if integrated {
        clock_on(hw)?;
        awake(hw, |h| {
            let v = prph_read(h, prph::HPM_GEN_CFG);
            prph_write(h, prph::HPM_GEN_CFG, v | 1 << 10);
            sleep(h, 20);
            prph_write(h, prph::HPM_GEN_CFG, v | 1 << 10 | 3);
            sleep(h, 20);
            prph_write(h, prph::HPM_GEN_CFG, v & !(1 << 10) | 3);
        })?;
        reset(hw)?;
    }
    apm_init(hw)
}

/// Accende la scheda quanto basta per sapere che cos'è.
pub fn identify<H: Hw>(hw: &mut H, device: u16) -> Result<Chip, Error> {
    if hw.r32(HW_REV) == u32::MAX {
        return Err(Error::Silent);
    }
    prepare(hw)?;
    apm_init(hw)?;
    let (rev, rf) = (hw.r32(HW_REV), awake(hw, |h| h.r32(HW_RF_ID))?);
    Chip::detect(device, rev, rf).map_err(Error::Unsupported)
}

fn read_mac<H: Hw>(hw: &mut H) -> Option<[u8; 6]> {
    [8, 0].into_iter().find_map(|o| {
        let (a, b) = (hw.r32(MAC_ADDR + o).to_be_bytes(), hw.r32(MAC_ADDR + o + 4).to_le_bytes());
        let m = [a[0], a[1], a[2], a[3], b[1], b[0]];
        haiku_nicdrv::mac_ok(&m).then_some(m)
    })
}

impl<'f, H: Hw> Card<'f, H> {
    pub fn new(hw: H, chip: Chip, fw: Image<'f>) -> Result<Self, Error> {
        if hw.dma_len() < FW + fw.pages * PAGE || hw.dma_base() % PAGE as u64 != 0 {
            return Err(Error::Memory);
        }
        Ok(Card { hw, chip, fw, mac: [0; 6], pkt: [0; PAGE], rx_read: 0, rx_write: 0, open: None, cmd_write: 0, q: Default::default(), dead: true, next_check: 0 })
    }

    fn at(&self, off: usize) -> u64 {
        self.hw.dma_base() + off as u64
    }

    fn zero(&mut self, off: usize, len: usize) {
        for o in (off..off + len).step_by(256) {
            self.hw.dma_write(o, &[0; 256]);
        }
    }

    /// Accende la scheda da qualunque stato, carica il firmware e aspetta che si dica vivo.
    pub fn boot(&mut self) -> Result<(), Error> {
        self.dead = true;
        stop(&mut self.hw);
        power_up(&mut self.hw, self.chip.integrated)?;
        let hw = &mut self.hw;
        awake(hw, |h| prph_write(h, prph::CHICK, 1 << 24))?;
        self.mac = read_mac(hw).ok_or(Error::Mac)?;
        if hw.r32(GP_CNTRL) & GP_RADIO_ON == 0 {
            return Err(Error::RadioOff);
        }
        hw.w32(INT, u32::MAX);
        hw.w32(INT_MASK, 0);
        hw.w32(DRV_GP1_CLR, 2);
        hw.w32(DRV_GP1_CLR, 4);
        hw.w32(INT, u32::MAX);
        // Tipo, passo e variante della radio dal file; passo del MAC dalla scheda.
        let phy = self.fw.phy;
        let radio = hw.r32(HW_REV) & 0xf | (phy & 3) << 10 | (phy >> 2 & 3) << 14 | (phy >> 4 & 3) << 12;
        let v = hw.r32(HW_IF_CONFIG);
        hw.w32(HW_IF_CONFIG, v & !(0xf | 0xfc00 | 0x300) | radio);
        hw.w32(INT_COALESCING, 0x40);
        set(hw, SHADOW_CTRL, 0x800f_ffff);

        self.zero(0, RX_BUF);
        (self.rx_read, self.rx_write, self.open, self.cmd_write, self.q) = (0, 0, None, 0, Default::default());
        for vid in 1..=RX_BUFS {
            self.give(vid as u16);
        }
        self.context()?;

        let hw = &mut self.hw;
        hw.w32(INT_MASK, INT_ALIVE | INT_FH_RX);
        let ctxt = hw.dma_base() + CTXT as u64;
        hw.w32(CTXT_INFO_BA, ctxt as u32);
        hw.w32(CTXT_INFO_BA + 4, (ctxt >> 32) as u32);
        // Latenza dichiarata al bus durante l'avvio: 250 µs.
        const LTR: u32 = 0x8000_0000 | 2 << 26 | 250 << 16 | 0x8000 | 2 << 10 | 250;
        if self.chip.integrated {
            awake(hw, |h| {
                prph_write(h, prph::HPM_MAC_LTR, 0xf);
                prph_write(h, prph::HPM_UMAC_LTR, LTR);
            })?;
        } else {
            hw.w32(LTR_LONG, LTR);
        }
        awake(hw, |h| prph_write(h, prph::CPU_INIT_RUN, 1))?;
        if !hw.wait(2_000_000, |h| h.r32(INT) & (INT_ALIVE | INT_ERR) != 0) || hw.r32(INT) & INT_ERR != 0 {
            return Err(Error::NoAlive);
        }
        hw.w32(INT, INT_ALIVE);
        self.dead = false;
        self.next_check = 0;
        self.ring_rx();
        let p = self.wait_for(2_000_000, 1, 0).ok_or(Error::NoAlive)?;
        if p.len < 2 || le16(&self.pkt, 0) != 0xcafe {
            self.dead = true;
            return Err(Error::NoAlive);
        }
        Ok(())
    }

    /// Informazioni di contesto: anelli e indirizzi del firmware, che la scheda carica da sé.
    fn context(&mut self) -> Result<(), Error> {
        let rev = self.hw.r32(HW_REV);
        const LEN: usize = 24 + 24 + 16 + 16 + 48 + 64 + 3 * 8 * MAX_SECTIONS + 64;
        const DRAM: usize = 192;
        self.hw.dma_write(CTXT, &(rev as u16).to_le_bytes());
        self.hw.dma_write(CTXT + 4, &((LEN / 4) as u16).to_le_bytes());
        // Descrittori lunghi, anello da 512, buffer da 4 KB.
        self.hw.dma_w32(CTXT + 8, 0x100 | RX_RING.ilog2() << 4 | 4 << 9);
        for (o, a) in [(24, RX_FREE), (32, RX_USED), (40, RX_STATUS), (48, CMD_RING)] {
            let a = self.at(a);
            self.hw.dma_w64(CTXT + o, a);
        }
        self.hw.dma_write(CTXT + 56, &[(CMD_SLOTS.ilog2() - 3) as u8]);
        let (mut at, mut n, fw) = (FW, [0usize; 3], self.fw);
        for (part, s) in fw.sections() {
            // Tabelle nell'ordine UMAC, LMAC, pagine.
            let k = match part {
                Part::Umac => 0,
                Part::Lmac => 1,
                Part::Paging => 2,
            };
            self.hw.dma_write(at, s);
            let a = self.at(at);
            self.hw.dma_w64(CTXT + DRAM + 8 * (k * MAX_SECTIONS + n[k]), a);
            n[k] += 1;
            at += s.len().next_multiple_of(PAGE);
        }
        Ok(())
    }

    /// Rimette il buffer `vid` (da 1) tra i liberi.
    fn give(&mut self, vid: u16) {
        let a = self.at(RX_BUF + (vid as usize - 1) * PAGE) | vid as u64;
        self.hw.dma_w64(RX_FREE + 8 * self.rx_write, a);
        self.rx_write = (self.rx_write + 1) % RX_RING;
    }

    /// Dice alla scheda i buffer liberi, a gruppi di otto.
    fn ring_rx(&mut self) {
        self.hw.w32(RX_WIDX, self.rx_write as u32 & !7);
    }

    /// Prossimo pacchetto, copiato in `pkt`.
    pub fn poll(&mut self) -> Option<Pkt> {
        if self.dead {
            return None;
        }
        loop {
            let (vid, off) = match self.open {
                Some(o) => o,
                None => {
                    let closed = self.hw.dma_r32(RX_STATUS) as usize & 0xfff & (RX_RING - 1);
                    if closed == self.rx_read {
                        self.check();
                        return None;
                    }
                    let vid = (self.hw.dma_r32(RX_USED + 4 * self.rx_read) & 0xfff) as u16;
                    self.rx_read = (self.rx_read + 1) % RX_RING;
                    if vid == 0 || vid as usize > RX_BUFS {
                        // La scheda parla di un buffer che non ha: stato perso.
                        self.dead = true;
                        return None;
                    }
                    (vid, 0)
                }
            };
            let base = RX_BUF + (vid as usize - 1) * PAGE;
            let mut h = [0u8; 8];
            if off + 8 <= PAGE {
                self.hw.dma_read(base + off, &mut h);
            }
            // Lunghezza con i 4 byte dell'intestazione del comando.
            let (word, len) = (le32(&h, 0), le32(&h, 0) as usize & 0x3fff);
            if off + 8 > PAGE || word == 0x5555_0000 || len < 4 || off + 4 + len > PAGE {
                self.open = None;
                // Segno di fine: un buffer riusato non deve mostrare pacchetti vecchi.
                self.hw.dma_w32(base, 0x5555_0000);
                self.give(vid);
                if self.rx_write % 8 == 0 {
                    self.ring_rx();
                }
                continue;
            }
            self.open = Some((vid, (off + 4 + len).next_multiple_of(64)));
            let n = len - 4;
            self.hw.dma_read(base + off + 8, &mut self.pkt[..n]);
            return Some(Pkt { cmd: h[4], group: if h[5] == 1 { 0 } else { h[5] }, seq: le16(&h, 6), len: n });
        }
    }

    /// Ogni 100 ms a vuoto: il firmware è ancora in piedi?
    fn check(&mut self) {
        let now = self.hw.now_us();
        if now < self.next_check {
            return;
        }
        self.next_check = now + 100_000;
        let i = self.hw.r32(INT);
        if i == u32::MAX || i & INT_ERR != 0 {
            self.dead = true;
        } else if i != 0 {
            self.hw.w32(INT, i);
            let f = self.hw.r32(FH_INT);
            self.hw.w32(FH_INT, f);
        }
    }

    /// Aspetta un avviso, buttando il resto (solo durante l'avvio).
    pub fn wait_for(&mut self, us: u64, cmd: u8, group: u8) -> Option<Pkt> {
        let end = self.hw.now_us() + us;
        while !self.dead && self.hw.now_us() < end {
            if let Some(p) = self.poll() {
                if (p.cmd, p.group) == (cmd, group) {
                    return Some(p);
                }
            }
        }
        None
    }

    fn tfd(&mut self, at: usize, buf: usize, parts: &[usize]) {
        let mut t = [0u8; 2 + 10 * 3];
        t[0] = parts.len() as u8;
        let mut a = self.at(buf);
        for (i, &n) in parts.iter().enumerate() {
            t[2 + 10 * i..4 + 10 * i].copy_from_slice(&(n as u16).to_le_bytes());
            t[4 + 10 * i..12 + 10 * i].copy_from_slice(&a.to_le_bytes());
            a += n as u64;
        }
        self.hw.dma_write(at, &t);
    }

    /// Mette in coda un comando; ritorna il numero che avrà la risposta.
    pub fn post(&mut self, group: u8, cmd: u8, version: u8, body: &[u8]) -> u16 {
        let i = self.cmd_write;
        let buf = CMD_BUF + (i as usize % CMD_BUFS) * PAGE;
        let mut h = [cmd, group.max(1), i, 0, 0, 0, 0, version];
        h[4..6].copy_from_slice(&(body.len() as u16).to_le_bytes());
        self.hw.dma_write(buf, &[0; TB0]);
        self.hw.dma_write(buf, &h);
        self.hw.dma_write(buf + 8, body);
        let total = 8 + body.len();
        let parts = [TB0, total.saturating_sub(TB0)];
        self.tfd(CMD_RING + TFD * (i as usize % CMD_SLOTS), buf, &parts[..1 + (total > TB0) as usize]);
        self.cmd_write = i.wrapping_add(1);
        self.hw.w32(WRPTR, self.cmd_write as u32);
        i as u16
    }

    // --- Code di trasmissione.

    /// Chiede al firmware una coda per la stazione 0. `None`: rifiutata.
    pub fn queue_request(&self, q: usize) -> [u8; 36] {
        let mut b = [0u8; 36];
        b[4] = 1; // stazione 0
        b[8] = if q == MGMT { 15 } else { 0 };
        b[16] = (SLOTS[q].ilog2() - 3) as u8;
        b[20..28].copy_from_slice(&self.at(BYTE_COUNT[q]).to_le_bytes());
        b[28..36].copy_from_slice(&self.at(TX_RING[q]).to_le_bytes());
        b
    }

    /// Risposta a `queue_request`: numero della coda e indice di partenza.
    pub fn queue_ready(&mut self, q: usize, len: usize) -> Result<(), Error> {
        let (id, start) = (le16(&self.pkt, 0), le16(&self.pkt, 4) as u8);
        if len < 6 || !(1..512).contains(&id) {
            return Err(Error::Refused(0x17));
        }
        self.q[q] = TxQueue { id: Some(id), write: start, read: start, moved: self.hw.now_us() };
        Ok(())
    }

    /// Trama 802.11: intestazione e corpo in due pezzi.
    /// Falso: coda piena o assente, o trama troppo lunga.
    pub fn send(&mut self, q: usize, head: &[u8; 24], body: [&[u8]; 2], flags: u32, rate: u32) -> bool {
        const CMD: usize = 24;
        let t = self.q[q];
        let len = 24 + body[0].len() + body[1].len();
        let Some(id) = t.id.filter(|_| !self.dead) else { return false };
        if CMD + len > SLOT_LEN[q] {
            return false;
        }
        let now = self.hw.now_us();
        if t.write == t.read {
            self.q[q].moved = now;
        } else if self.pending(q) >= SLOTS[q] - 2 {
            self.dead = now - t.moved > 10_000_000;
            return false;
        }
        let i = t.write as usize % SLOTS[q];
        let buf = TX_BUF[q] + i * SLOT_LEN[q];
        let mut c = [0u8; CMD];
        c[0] = 0x1c;
        c[2..4].copy_from_slice(&((id & 0x1f) << 8 | t.write as u16).to_le_bytes());
        c[4..6].copy_from_slice(&(len as u16).to_le_bytes());
        c[6..8].copy_from_slice(&(12u16 << 8).to_le_bytes()); // intestazione in parole da 2 byte
        c[8..12].copy_from_slice(&flags.to_le_bytes());
        c[20..24].copy_from_slice(&rate.to_le_bytes());
        self.hw.dma_write(buf, &c);
        self.hw.dma_write(buf + CMD, head);
        self.hw.dma_write(buf + CMD + 24, body[0]);
        self.hw.dma_write(buf + CMD + 24 + body[0].len(), body[1]);
        let parts = [TB0, 28, len - 24];
        let n = 2 + (len > 24) as usize;
        self.tfd(TX_RING[q] + TFD * i, buf, &parts[..n]);
        let chunks = (2 + 10 * n).div_ceil(64) as u16 - 1;
        self.hw.dma_write(BYTE_COUNT[q] + 2 * i, &(len.div_ceil(4) as u16 | chunks << 12).to_le_bytes());
        self.q[q].write = t.write.wrapping_add(1);
        self.hw.w32(WRPTR, (id as u32) << 16 | self.q[q].write as u32);
        true
    }

    /// Esito di trasmissione in `pkt`: libera i posti. Vero se l'AP ha confermato la trama.
    pub fn sent(&mut self, len: usize) -> Option<bool> {
        if len < 48 {
            return None;
        }
        let (id, status, ssn) = (le16(&self.pkt, 36), self.pkt[40], self.pkt[44]);
        let now = self.hw.now_us();
        let t = self.q.iter_mut().find(|t| t.id == Some(id))?;
        // Solo in avanti e mai oltre quello che si è mandato.
        if ssn.wrapping_sub(t.read) <= t.write.wrapping_sub(t.read) {
            (t.read, t.moved) = (ssn, now);
        }
        Some(matches!(status, 1 | 2))
    }

    /// Trame ancora in mano alla scheda.
    pub fn pending(&self, q: usize) -> usize {
        self.q[q].write.wrapping_sub(self.q[q].read) as usize
    }

    pub fn u16(&self, o: usize) -> u16 {
        le16(&self.pkt, o)
    }
    pub fn u32(&self, o: usize) -> u32 {
        le32(&self.pkt, o)
    }
    /// Antenne valide dal file del firmware (trasmissione, ricezione).
    pub fn antennas(&self) -> (u8, u8) {
        ((self.fw.phy >> 16 & 0xf) as u8, (self.fw.phy >> 20 & 0xf) as u8)
    }
    /// Ferma la scheda: dopo, niente DMA.
    pub fn stop(&mut self) {
        self.dead = true;
        stop(&mut self.hw);
    }
}
