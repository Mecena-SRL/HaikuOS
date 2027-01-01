//! La scheda sotto il protocollo: accensione, caricamento del firmware, anelli, comandi.
//! Tutto a interrogazione, senza interrupt: chi chiama gira già in un ciclo.
use haiku_nicdrv::Hw;

use crate::chip::Chip;
use crate::fw::{Image, Part, MAX_SECTIONS};
use crate::regs::*;
use crate::Error;

const PAGE: usize = 4096;
/// Voci degli anelli di ricezione.
const RX_RING: usize = 512;
/// I comandi vanno uno alla volta: bastano pochi buffer a rotazione.
const CMD_BUFS: usize = 4;
pub const MGMT: usize = 0;
pub const DATA: usize = 1;
/// Trame in volo per coda (gestione, dati): meno delle voci dell'anello nella generazione 3.
/// La coda dati tiene più gruppi da 64: mentre uno è in aria si prepara il seguente.
const TX_BUFS: [usize; 2] = [16, 256];
const SLOT_LEN: [usize; 2] = [1024, 2048];
/// Una scrittura di comando o di trama più lunga dei primi 20 byte va in un secondo pezzo.
const TB0: usize = 20;
const TFD: usize = 256;
/// Segno della scheda dopo l'ultimo pacchetto di un buffer.
const END: u32 = 0x5555_0000;

/// Zona DMA: pagine fisse, buffer di ricezione, poi il firmware.
struct Map {
    rx_free: usize,
    rx_used: usize,
    rx_status: usize,
    ctxt: usize,
    byte_count: [usize; 2],
    cmd_ring: usize,
    tx_ring: [usize; 2],
    cmd_buf: usize,
    tx_buf: [usize; 2],
    /// Trame ricevute che aspettano il loro turno: la scheda non le guarda.
    store: usize,
    rx_buf: usize,
    /// Buffer di ricezione concessi (multiplo di 8).
    rx_bufs: usize,
    /// Voci dell'anello dei comandi e delle code (gestione, dati).
    cmd_slots: usize,
    tx_slots: [usize; 2],
    /// Gli indici delle code girano qui.
    index: u16,
}

const GEN2: Map = Map {
    rx_free: 0,
    rx_used: PAGE,
    rx_status: 2 * PAGE,
    ctxt: 3 * PAGE,
    byte_count: [4 * PAGE, 5 * PAGE],
    cmd_ring: 6 * PAGE,
    tx_ring: [8 * PAGE, 9 * PAGE],
    cmd_buf: 25 * PAGE,
    tx_buf: [29 * PAGE, 33 * PAGE],
    store: 161 * PAGE,
    rx_buf: 236 * PAGE,
    rx_bufs: 256,
    cmd_slots: 32,
    tx_slots: TX_BUFS,
    index: 0xff,
};
/// Descrittori di ricezione più lunghi, anelli di almeno 128 voci, un solo pacchetto per buffer.
const GEN3: Map = Map {
    rx_free: 0,
    rx_used: 2 * PAGE,
    rx_status: 6 * PAGE,
    ctxt: 7 * PAGE,
    byte_count: [10 * PAGE, 11 * PAGE],
    cmd_ring: 12 * PAGE,
    tx_ring: [20 * PAGE, 28 * PAGE],
    cmd_buf: 44 * PAGE,
    tx_buf: [48 * PAGE, 52 * PAGE],
    store: 196 * PAGE,
    rx_buf: 271 * PAGE,
    rx_bufs: 256,
    cmd_slots: 128,
    tx_slots: [128, 256],
    index: 0xffff,
};
/// Solo generazione 3: configurazione, pagina che la scheda usa per sé, caricatore, dati della radio.
const SCRATCH: usize = 8 * PAGE;
const INFO: usize = 9 * PAGE;
const LOADER: usize = 180 * PAGE;
const PNVM: usize = 188 * PAGE;
const EXTRA_LEN: usize = 8 * PAGE;
/// Dati della radio a pezzi: in fondo al posto del caricatore la tabella degli indirizzi e il primo, a `PNVM` il secondo.
const PIECES: usize = LOADER + 4 * PAGE;
const PIECE: usize = PIECES + PAGE;
/// Capacità del firmware che li vuole così.
const CAP_PIECES: u32 = 32;

/// Posti in `store`, e byte di ognuno: basta una trama con un pacchetto solo.
pub const STORE: usize = 192;
pub const STORE_LEN: usize = 1600;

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
    write: u16,
    read: u16,
    /// Ultimo progresso (µs): una coda piena e ferma vuol dire firmware bloccato.
    moved: u64,
}

pub struct Card<'f, H: Hw> {
    pub hw: H,
    pub chip: Chip,
    fw: Image<'f>,
    pnvm: &'f [u8],
    m: &'static Map,
    pub mac: [u8; 6],
    /// Contenuto dell'ultimo pacchetto, senza intestazione.
    pub pkt: [u8; PAGE],
    rx_read: usize,
    rx_write: usize,
    /// Buffer aperto (numero, prossimo byte): può portare più pacchetti.
    open: Option<(u16, usize)>,
    /// Il prossimo buffer continua un pacchetto troppo lungo, da buttare.
    broken: bool,
    cmd_write: u16,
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
/// Registri interni: `at` da `window` o `window3`.
fn prph_read<H: Hw>(hw: &mut H, at: u32) -> u32 {
    hw.w32(PRPH_RADDR, at);
    hw.r32(PRPH_RDAT)
}
fn prph_write<H: Hw>(hw: &mut H, at: u32, v: u32) {
    hw.w32(PRPH_WADDR, at);
    hw.w32(PRPH_WDAT, v);
}

/// Tiene sveglio il MAC finché `f` usa i registri interni.
fn awake<H: Hw, R>(hw: &mut H, bz: bool, f: impl FnOnce(&mut H) -> R) -> Result<R, Error> {
    let (ask, mask, ready) = if bz { (BZ_ACCESS_REQ, BZ_READY, BZ_READY) } else { (GP_ACCESS_REQ, GP_CLOCK_READY | GP_SLEEPING, GP_CLOCK_READY) };
    set(hw, GP_CNTRL, ask);
    sleep(hw, 2);
    let ok = hw.wait(15_000, |h| h.r32(GP_CNTRL) & mask == ready);
    let r = ok.then(|| f(hw));
    clear(hw, GP_CNTRL, ask);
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

fn reset_only<H: Hw>(hw: &mut H, bz: bool) {
    if bz {
        set(hw, GP_CNTRL, BZ_RESET);
        sleep(hw, 10_000);
    } else {
        set(hw, RESET, RESET_SW);
        sleep(hw, 5500);
    }
}

fn reset<H: Hw>(hw: &mut H, bz: bool) -> Result<(), Error> {
    reset_only(hw, bz);
    prepare(hw)
}

fn clock_on<H: Hw>(hw: &mut H, bz: bool) -> Result<(), Error> {
    let (on, ready) = if bz { (BZ_INIT | BZ_ACCESS_REQ, BZ_READY) } else { (GP_INIT_DONE, GP_CLOCK_READY) };
    set(hw, GP_CNTRL, on);
    hw.wait(25_000, |h| h.r32(GP_CNTRL) & ready != 0).then_some(()).ok_or(Error::Silent)
}

fn apm_init<H: Hw>(hw: &mut H, bz: bool) -> Result<(), Error> {
    set(hw, GIO_CHICKEN, 0x0080_0000);
    set(hw, HPET_MEM, 0xffff_0000);
    set(hw, HW_IF_CONFIG, IF_HAP_WAKE);
    set(hw, GIO, 2);
    clock_on(hw, bz)
}

/// Ferma il DMA e spegne il MAC. Dopo, la zona DMA è di nuovo nostra.
fn stop<H: Hw>(hw: &mut H, bz: bool) {
    hw.w32(INT_MASK, 0);
    if bz {
        clear(hw, GP_CNTRL, BZ_ACCESS_REQ);
        set(hw, GP_CNTRL, BZ_STOP_MASTER);
        hw.wait(100, |h| h.r32(GP_CNTRL) & BZ_MASTER_OFF != 0);
        sleep(hw, 10_000);
    } else {
        set(hw, RESET, RESET_STOP_MASTER);
        hw.wait(100, |h| h.r32(RESET) & RESET_MASTER_OFF != 0);
    }
    reset_only(hw, bz);
    clear(hw, GP_CNTRL, if bz { BZ_INIT } else { GP_INIT_DONE });
}

/// Sveglia la scheda fino all'orologio acceso.
fn power_up<H: Hw>(hw: &mut H, chip: &Chip) -> Result<(), Error> {
    prepare(hw)?;
    if chip.gen3 {
        reset(hw, chip.bz)?;
        return apm_init(hw, chip.bz);
    }
    // Bit che farebbe sopravvivere il vecchio stato al reset.
    let hpm = prph_read(hw, window(prph::HPM_DEBUG));
    if hpm & 0xffff_fff0 != 0xa5a5_a5a0 && hpm & 1 << 12 != 0 {
        if prph_read(hw, window(prph::WPROT)) & 1 << 12 != 0 {
            return Err(Error::Busy);
        }
        prph_write(hw, window(prph::HPM_DEBUG), hpm & !(1 << 12));
    }
    reset(hw, false)?;
    if chip.integrated {
        clock_on(hw, false)?;
        awake(hw, false, |h| {
            let at = window(prph::HPM_GEN_CFG);
            let v = prph_read(h, at);
            prph_write(h, at, v | 1 << 10);
            sleep(h, 20);
            prph_write(h, at, v | 1 << 10 | 3);
            sleep(h, 20);
            prph_write(h, at, v & !(1 << 10) | 3);
        })?;
        reset(hw, false)?;
    }
    apm_init(hw, false)
}

/// Accende la scheda quanto basta per sapere che cos'è.
pub fn identify<H: Hw>(hw: &mut H, device: u16) -> Result<Chip, Error> {
    let rev = hw.r32(HW_REV);
    if rev == u32::MAX {
        return Err(Error::Silent);
    }
    let bz = crate::chip::is_bz(rev);
    prepare(hw)?;
    apm_init(hw, bz)?;
    let rf = awake(hw, bz, |h| h.r32(HW_RF_ID))?;
    Chip::detect(device, rev, rf).map_err(Error::Unsupported)
}

fn read_mac<H: Hw>(hw: &mut H, at: u32) -> Option<[u8; 6]> {
    [8, 0].into_iter().find_map(|o| {
        let (a, b) = (hw.r32(at + o).to_be_bytes(), hw.r32(at + o + 4).to_le_bytes());
        let m = [a[0], a[1], a[2], a[3], b[1], b[0]];
        // Nella BE200 il secondo registro del valore imposto è anche `GIO`, che scriviamo noi: da solo non conta.
        (a != [0; 4] && haiku_nicdrv::mac_ok(&m)).then_some(m)
    })
}

impl<'f, H: Hw> Card<'f, H> {
    pub fn new(hw: H, chip: Chip, fw: Image<'f>, pnvm: &'f [u8]) -> Result<Self, Error> {
        let m = if chip.gen3 { &GEN3 } else { &GEN2 };
        if hw.dma_len() < m.rx_buf + (m.rx_bufs + fw.pages) * PAGE || hw.dma_base() % PAGE as u64 != 0 {
            return Err(Error::Memory);
        }
        let room = if chip.bz { PIECES - LOADER } else { EXTRA_LEN - 1 };
        if chip.gen3 && !(1..=room).contains(&fw.loader.len()) {
            return Err(Error::Firmware);
        }
        Ok(Card { hw, chip, fw, pnvm, m, mac: [0; 6], pkt: [0; PAGE], rx_read: 0, rx_write: 0, open: None, broken: false, cmd_write: 0, q: Default::default(), dead: true, next_check: 0 })
    }

    pub fn version(&self, id: (u8, u8)) -> Option<u8> {
        self.fw.version(id)
    }

    fn at(&self, off: usize) -> u64 {
        self.hw.dma_base() + off as u64
    }

    /// Un indirizzo della zona in due registri, prima la parte bassa.
    fn point(&mut self, reg: u32, off: usize) {
        let a = self.at(off);
        self.hw.w32(reg, a as u32);
        self.hw.w32(reg + 4, (a >> 32) as u32);
    }

    fn zero(&mut self, off: usize, len: usize) {
        for o in (off..off + len).step_by(256) {
            self.hw.dma_write(o, &[0; 256]);
        }
    }

    /// Accende la scheda da qualunque stato, carica il firmware e aspetta che si dica vivo.
    pub fn boot(&mut self) -> Result<(), Error> {
        self.dead = true;
        stop(&mut self.hw, self.chip.bz);
        power_up(&mut self.hw, &self.chip)?;
        let (gen3, bz) = (self.chip.gen3, self.chip.bz);
        let umac = if gen3 { window3 } else { window };
        let hw = &mut self.hw;
        awake(hw, bz, |h| prph_write(h, umac(prph::CHICK), 1 << 24))?;
        self.mac = read_mac(hw, if bz { MAC_ADDR_BZ } else { MAC_ADDR }).ok_or(Error::Mac)?;
        if hw.r32(GP_CNTRL) & GP_RADIO_ON == 0 {
            return Err(Error::RadioOff);
        }
        hw.w32(INT, u32::MAX);
        hw.w32(INT_MASK, 0);
        hw.w32(DRV_GP1_CLR, 2);
        hw.w32(DRV_GP1_CLR, 4);
        hw.w32(INT, u32::MAX);
        if !gen3 {
            // Tipo, passo e variante della radio dal file; passo del MAC dalla scheda.
            let phy = self.fw.phy;
            let radio = hw.r32(HW_REV) & 0xf | (phy & 3) << 10 | (phy >> 2 & 3) << 14 | (phy >> 4 & 3) << 12;
            let v = hw.r32(HW_IF_CONFIG);
            hw.w32(HW_IF_CONFIG, v & !(0xf | 0xfc00 | 0x300) | radio);
        }
        hw.w32(INT_COALESCING, 0x40);
        set(hw, SHADOW_CTRL, 0x800f_ffff);

        self.zero(0, self.m.rx_buf);
        (self.rx_read, self.rx_write, self.open, self.broken, self.cmd_write, self.q) = (0, 0, None, false, 0, Default::default());
        for vid in 1..=self.m.rx_bufs {
            self.give(vid as u16);
        }
        if gen3 {
            self.context3()?;
            self.kick3()?;
        } else {
            self.context();
            self.kick()?;
        }
        let hw = &mut self.hw;
        if !hw.wait(2_000_000, |h| h.r32(INT) & (INT_ALIVE | INT_ERR) != 0) || hw.r32(INT) & INT_ERR != 0 {
            return Err(Error::NoAlive);
        }
        hw.w32(INT, INT_ALIVE);
        self.dead = false;
        self.next_check = 0;
        self.ring_rx();
        let r = self.alive();
        self.dead = r.is_err();
        r
    }

    /// L'avviso del firmware vivo; nella generazione 3 poi i dati della radio.
    fn alive(&mut self) -> Result<(), Error> {
        let p = self.wait_for(2_000_000, 1, 0).ok_or(Error::NoAlive)?;
        if p.len < 2 || le16(&self.pkt, 0) != 0xcafe {
            return Err(Error::NoAlive);
        }
        // Dotazione della scheda, dopo le versioni dei due processori. Zero: niente da caricare.
        let sku = [116, 120, 124].map(|o| le32(&self.pkt, o));
        if !self.chip.gen3 || p.len < 128 || sku == [0; 3] {
            return Ok(());
        }
        let (mac, rf) = (self.hw.r32(HW_REV) >> 4, self.hw.r32(HW_RF_ID) >> 12 & 0xfff);
        let parts = crate::fw::pnvm(self.pnvm, sku, mac as u16, rf as u16).filter(|[a, b]| a.len() + b.len() <= EXTRA_LEN);
        if let Some([a, b]) = parts {
            let (first, second, table) = if self.fw.capable(CAP_PIECES) { (PIECE, PNVM, PIECES) } else { (PNVM, PNVM + a.len(), PNVM) };
            if table == PIECES {
                if a.len() > PNVM - PIECE {
                    return Err(Error::Firmware);
                }
                for (i, p) in [first, second].into_iter().enumerate() {
                    let p = self.at(p);
                    self.hw.dma_w64(PIECES + 8 * i, p);
                }
            }
            self.hw.dma_write(first, a);
            self.hw.dma_write(second, b);
            let at = self.at(table);
            self.hw.dma_w64(SCRATCH + 16, at);
            self.hw.dma_w32(SCRATCH + 24, (a.len() + b.len()) as u32);
        }
        // Il campanello va suonato anche senza dati: il firmware lo aspetta per andare avanti.
        awake(&mut self.hw, self.chip.bz, |h| prph_write(h, window3(prph::DOORBELL), DOORBELL_PNVM))?;
        self.wait_for(500_000, 0xfe, 0xc).map(|_| ()).ok_or(Error::NoAlive)
    }

    /// Fa partire il firmware della generazione 2 dalle informazioni di contesto.
    fn kick(&mut self) -> Result<(), Error> {
        self.hw.w32(INT_MASK, INT_ALIVE | INT_FH_RX);
        self.point(CTXT_INFO_BA, self.m.ctxt);
        let hw = &mut self.hw;
        // Latenza dichiarata al bus durante l'avvio: 250 µs.
        const LTR: u32 = 0x8000_0000 | 2 << 26 | 250 << 16 | 0x8000 | 2 << 10 | 250;
        if self.chip.integrated {
            awake(hw, false, |h| {
                prph_write(h, window(prph::HPM_MAC_LTR), 0xf);
                prph_write(h, window(prph::HPM_UMAC_LTR), LTR);
            })?;
        } else {
            hw.w32(LTR_LONG, LTR);
        }
        awake(hw, false, |h| prph_write(h, window(prph::CPU_INIT_RUN), 1))
    }

    /// Generazione 3: la scheda copia ed esegue prima il caricatore, che carica il resto.
    fn kick3(&mut self) -> Result<(), Error> {
        self.hw.w32(INT_MASK, INT_ALIVE | INT_FH_RX);
        self.point(CTXT_ADDR, self.m.ctxt);
        self.point(LOADER_ADDR, LOADER);
        let hw = &mut self.hw;
        hw.w32(LOADER_SIZE, self.fw.loader.len() as u32);
        set(hw, HW_IF_CONFIG, IF_SELF_BOOT);
        if self.chip.bz {
            hw.w32(FUNC_SCRATCH, SCRATCH_START);
            set(hw, GP_CNTRL, BZ_START);
            return Ok(());
        }
        hw.w32(HW_CAUSES, CAUSE_LOADER);
        awake(hw, false, |h| {
            prph_write(h, window3(prph::CPU_INIT_RUN), 1);
            // La latenza dichiarata al bus qui non si può cambiare: finché il caricatore non è
            // copiato si tiene il bus occupato leggendo. Se non si vede la fine, decide l'avviso.
            h.wait(100_000, |h| {
                h.r32(LTR_LAST);
                h.r32(HW_CAUSES) & CAUSE_LOADER != 0
            });
        })
    }

    /// Informazioni di contesto: anelli e indirizzi del firmware, che la scheda carica da sé.
    fn context(&mut self) {
        let rev = self.hw.r32(HW_REV);
        const LEN: usize = 24 + 24 + 16 + 16 + 48 + 64 + 3 * 8 * MAX_SECTIONS + 64;
        const DRAM: usize = 192;
        let ctxt = self.m.ctxt;
        self.hw.dma_write(ctxt, &(rev as u16).to_le_bytes());
        self.hw.dma_write(ctxt + 4, &((LEN / 4) as u16).to_le_bytes());
        // Descrittori lunghi, anello da 512, buffer da 4 KB.
        self.hw.dma_w32(ctxt + 8, 0x100 | RX_RING.ilog2() << 4 | 4 << 9);
        for (o, a) in [(24, self.m.rx_free), (32, self.m.rx_used), (40, self.m.rx_status), (48, self.m.cmd_ring)] {
            let a = self.at(a);
            self.hw.dma_w64(ctxt + o, a);
        }
        self.hw.dma_write(ctxt + 56, &[(self.m.cmd_slots.ilog2() - 3) as u8]);
        self.sections(ctxt + DRAM);
    }

    /// Contesto della generazione 3: qui gli anelli, in `SCRATCH` il resto.
    fn context3(&mut self) -> Result<(), Error> {
        const DRAM: usize = 124;
        const LEN: usize = DRAM + 3 * 8 * MAX_SECTIONS;
        let mut rev = self.hw.r32(HW_REV);
        if self.chip.bz && self.chip.integrated {
            // Questo MAC non dice il suo passo: lo sa il chip di rete. Si vende dal passo B (1) in poi, anche
            // quando si dice A.
            let step = if rev >> 4 == 0x46 { awake(&mut self.hw, true, |h| prph_read(h, window_far(prph::CNVI_CHIP)))? >> 24 & 0xf } else { 1 };
            rev |= step.max(1);
        }
        self.hw.dma_write(SCRATCH, &(rev as u16).to_le_bytes());
        self.hw.dma_write(SCRATCH + 4, &((LEN / 4) as u16).to_le_bytes());
        // Buffer da 4 KB, comandi nell'anello, descrittori da 256 byte.
        self.hw.dma_w32(SCRATCH + 8, 1 << 16 | 1 << 17 | 3 << 18);
        let free = self.at(self.m.rx_free);
        self.hw.dma_w64(SCRATCH + 48, free);
        self.sections(SCRATCH + DRAM);

        let ctxt = self.m.ctxt;
        let tail = INFO + PAGE / 2;
        for (o, a) in [(8, INFO), (16, self.m.rx_status), (24, tail), (32, tail + PAGE / 4), (52, self.m.cmd_ring), (60, self.m.rx_used), (88, SCRATCH)] {
            let a = self.at(a);
            self.hw.dma_w64(ctxt + o, a);
        }
        self.hw.dma_write(ctxt + 68, &((self.m.cmd_slots.ilog2() - 3) as u16).to_le_bytes());
        self.hw.dma_write(ctxt + 70, &(RX_RING.ilog2() as u16).to_le_bytes());
        self.hw.dma_w32(ctxt + 96, LEN as u32);
        self.hw.dma_write(LOADER, self.fw.loader);
        Ok(())
    }

    /// Copia il firmware dopo i buffer di ricezione e ne scrive gli indirizzi in tabella a `table`.
    fn sections(&mut self, table: usize) {
        let (mut at, mut n, fw) = (self.m.rx_buf + self.m.rx_bufs * PAGE, [0usize; 3], self.fw);
        for (part, s) in fw.sections() {
            // Tabelle nell'ordine UMAC, LMAC, pagine.
            let k = match part {
                Part::Umac => 0,
                Part::Lmac => 1,
                Part::Paging => 2,
            };
            self.hw.dma_write(at, s);
            let a = self.at(at);
            self.hw.dma_w64(table + 8 * (k * MAX_SECTIONS + n[k]), a);
            n[k] += 1;
            at += s.len().next_multiple_of(PAGE);
        }
    }

    /// Rimette il buffer `vid` (da 1) tra i liberi.
    fn give(&mut self, vid: u16) {
        let a = self.at(self.m.rx_buf + (vid as usize - 1) * PAGE);
        if self.chip.gen3 {
            let d = self.m.rx_free + 16 * self.rx_write;
            self.hw.dma_w64(d, vid as u64);
            self.hw.dma_w64(d + 8, a);
        } else {
            self.hw.dma_w64(self.m.rx_free + 8 * self.rx_write, a | vid as u64);
        }
        self.rx_write = (self.rx_write + 1) % RX_RING;
    }

    /// Dice alla scheda i buffer liberi, a gruppi di otto.
    fn ring_rx(&mut self) {
        let w = self.rx_write as u32 & !7;
        if self.chip.bz {
            self.hw.w32(WRPTR, RX_QUEUE | w);
        } else {
            self.hw.w32(RX_WIDX, w);
        }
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
                    let closed = self.hw.dma_r32(self.m.rx_status) as usize & (RX_RING - 1);
                    if closed == self.rx_read {
                        self.check();
                        return None;
                    }
                    let (vid, more) = if self.chip.bz {
                        let v = self.hw.dma_r32(self.m.rx_used + 4 * self.rx_read);
                        (v as u16, v >> 16 & 1 != 0)
                    } else if self.chip.gen3 {
                        let d = self.m.rx_used + 32 * self.rx_read;
                        let v = self.hw.dma_r32(d + 4);
                        (v as u16, v >> 16 & 1 != 0)
                    } else {
                        ((self.hw.dma_r32(self.m.rx_used + 4 * self.rx_read) & 0xfff) as u16, false)
                    };
                    self.rx_read = (self.rx_read + 1) % RX_RING;
                    if vid == 0 || vid as usize > self.m.rx_bufs {
                        // La scheda parla di un buffer che non ha: stato perso.
                        self.dead = true;
                        return None;
                    }
                    // Un pacchetto su più buffer è più lungo di quelli che servono: via tutto.
                    let whole = !more && !self.broken;
                    self.broken = more;
                    (vid, if whole { 0 } else { PAGE })
                }
            };
            let base = self.m.rx_buf + (vid as usize - 1) * PAGE;
            let mut h = [0u8; 8];
            if off + 8 <= PAGE {
                self.hw.dma_read(base + off, &mut h);
            }
            // Lunghezza con i 4 byte dell'intestazione del comando.
            let (word, len) = (le32(&h, 0), le32(&h, 0) as usize & 0x3fff);
            if off + 8 > PAGE || word == END || len < 4 || off + 4 + len > PAGE {
                self.open = None;
                // Segno di fine: un buffer riusato non deve mostrare pacchetti vecchi.
                self.hw.dma_w32(base, END);
                self.give(vid);
                if self.rx_write % 8 == 0 {
                    self.ring_rx();
                }
                continue;
            }
            // Nella generazione 3 ogni buffer porta un pacchetto solo.
            self.open = Some((vid, if self.chip.gen3 { PAGE } else { (off + 4 + len).next_multiple_of(64) }));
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
    pub fn post(&mut self, (group, cmd): (u8, u8), body: &[u8]) -> u16 {
        let i = self.cmd_write;
        let buf = self.m.cmd_buf + (i as usize % CMD_BUFS) * PAGE;
        let mut h = [cmd, group.max(1), i as u8, 0, 0, 0, 0, 0];
        h[4..6].copy_from_slice(&(body.len() as u16).to_le_bytes());
        self.hw.dma_write(buf, &[0; TB0]);
        self.hw.dma_write(buf, &h);
        self.hw.dma_write(buf + 8, body);
        let total = 8 + body.len();
        let parts = [TB0, total.saturating_sub(TB0)];
        self.tfd(self.m.cmd_ring + TFD * (i as usize % self.m.cmd_slots), buf, &parts[..1 + (total > TB0) as usize]);
        self.cmd_write = i.wrapping_add(1) & self.m.index;
        self.hw.w32(WRPTR, self.cmd_write as u32);
        i & 0xff
    }

    // --- Code di trasmissione.

    /// Chiede al firmware una coda per la stazione 0. `None`: rifiutata.
    pub fn queue_request(&self, q: usize) -> [u8; 36] {
        let mut b = [0u8; 36];
        b[4] = 1; // stazione 0
        b[8] = if q == MGMT { 15 } else { 0 };
        b[16] = (self.m.tx_slots[q].ilog2() - 3) as u8;
        b[20..28].copy_from_slice(&self.at(self.m.byte_count[q]).to_le_bytes());
        b[28..36].copy_from_slice(&self.at(self.m.tx_ring[q]).to_le_bytes());
        b
    }

    /// Lo stesso nella forma dell'API 72.
    pub fn queue_request_old(&self, q: usize) -> [u8; 24] {
        let b = self.queue_request(q);
        let mut o = [0u8; 24];
        (o[1], o[2], o[4]) = (b[8], 1, b[16]);
        o[8..].copy_from_slice(&b[20..]);
        o
    }

    /// Risposta a `queue_request`: numero della coda e indice di partenza.
    pub fn queue_ready(&mut self, q: usize, len: usize) -> Result<(), Error> {
        let (id, start) = (le16(&self.pkt, 0), le16(&self.pkt, 4) & self.m.index);
        if len < 6 || !(1..512).contains(&id) {
            return Err(Error::Refused(0x17));
        }
        self.q[q] = TxQueue { id: Some(id), write: start, read: start, moved: self.hw.now_us() };
        Ok(())
    }

    /// Mette da parte una trama, e la riprende.
    pub fn save(&mut self, slot: usize, f: &[u8]) {
        assert!(slot < STORE && f.len() <= STORE_LEN);
        self.hw.dma_write(self.m.store + slot * STORE_LEN, f);
    }
    pub fn load(&mut self, slot: usize, f: &mut [u8]) {
        assert!(slot < STORE && f.len() <= STORE_LEN);
        self.hw.dma_read(self.m.store + slot * STORE_LEN, f);
    }

    /// Trama 802.11: intestazione (24 byte, o 26 con la priorità) e corpo in due pezzi.
    /// Falso: coda piena o assente, o trama troppo lunga.
    pub fn send(&mut self, q: usize, head: &[u8], body: [&[u8]; 2], flags: u32, rate: u32) -> bool {
        // Comando di trasmissione prima della trama: 24 o 32 byte.
        const LONG: usize = 32;
        let gen3 = self.chip.gen3;
        let cmd = if gen3 { LONG } else { 24 };
        let t = self.q[q];
        // L'intestazione finisce sempre su una parola: i byte in più la scheda li salta.
        let pad = head.len() % 4;
        let start = cmd + head.len() + pad;
        let len = head.len() + body[0].len() + body[1].len();
        let Some(id) = t.id.filter(|_| !self.dead) else { return false };
        if cmd + len + pad > SLOT_LEN[q] {
            return false;
        }
        let now = self.hw.now_us();
        if t.write == t.read {
            self.q[q].moved = now;
        } else if self.pending(q) >= TX_BUFS[q] - 2 {
            self.dead = now - t.moved > 10_000_000;
            return false;
        }
        let i = t.write as usize % self.m.tx_slots[q];
        let buf = self.m.tx_buf[q] + i % TX_BUFS[q] * SLOT_LEN[q];
        let mut c = [0u8; LONG];
        c[0] = 0x1c;
        c[2..4].copy_from_slice(&((id & 0x1f) << 8 | t.write & 0xff).to_le_bytes());
        c[4..6].copy_from_slice(&(len as u16).to_le_bytes());
        // Opzioni, e lunghezza dell'intestazione in parole da 2 byte: posti scambiati tra le due.
        let head_words = (head.len() as u32 / 2) << 8 | ((pad > 0) as u32) << 13;
        let (a, b) = if gen3 { (flags, head_words) } else { (head_words, flags) };
        c[6..8].copy_from_slice(&(a as u16).to_le_bytes());
        c[8..12].copy_from_slice(&b.to_le_bytes());
        c[20..24].copy_from_slice(&rate.to_le_bytes());
        self.hw.dma_write(buf, &c[..cmd]);
        self.hw.dma_write(buf + cmd, head);
        self.hw.dma_write(buf + start - pad, &[0; 4][..pad]);
        self.hw.dma_write(buf + start, body[0]);
        self.hw.dma_write(buf + start + body[0].len(), body[1]);
        let parts = [TB0, start - TB0, len - head.len()];
        let n = 2 + (parts[2] > 0) as usize;
        self.tfd(self.m.tx_ring[q] + TFD * i, buf, &parts[..n]);
        let chunks = (2 + 10 * n).div_ceil(64) as u16 - 1;
        // Lunghezza della trama: in byte nella generazione 3, prima in parole da 4.
        let count = if gen3 { len as u16 | chunks << 14 } else { len.div_ceil(4) as u16 | chunks << 12 };
        self.hw.dma_write(self.m.byte_count[q] + 2 * i, &count.to_le_bytes());
        self.q[q].write = t.write.wrapping_add(1) & self.m.index;
        self.hw.w32(WRPTR, (id as u32) << 16 | self.q[q].write as u32);
        true
    }

    /// Esito di trasmissione in `pkt`: libera i posti. Vero se l'AP ha confermato la trama.
    pub fn sent(&mut self, len: usize) -> Option<bool> {
        if len < 48 {
            return None;
        }
        let (id, status, ssn) = (le16(&self.pkt, 36), self.pkt[40], le16(&self.pkt, 44));
        self.free(id, ssn);
        Some(matches!(status, 1 | 2))
    }

    /// Conferma di un gruppo di trame in `pkt`: fin dove è arrivata ogni coda.
    pub fn confirmed(&mut self, len: usize) {
        let n = le16(&self.pkt, 32) as usize;
        if len >= 36 && 36 + 8 * n <= len {
            for o in (36..36 + 8 * n).step_by(8) {
                self.free(le16(&self.pkt, o), le16(&self.pkt, o + 2));
            }
        }
    }

    /// Libera i posti della coda `id` prima dell'indice `ssn`.
    fn free(&mut self, id: u16, ssn: u16) {
        let now = self.hw.now_us();
        let Some(i) = self.q.iter().position(|t| t.id == Some(id)) else { return };
        // Il numero porta solo i bit bassi dell'indice. Solo in avanti e mai oltre il mandato.
        let ahead = ssn.wrapping_sub(self.q[i].read) & (self.m.tx_slots[i] as u16 - 1);
        if ahead as usize <= self.pending(i) {
            self.q[i].read = self.q[i].read.wrapping_add(ahead) & self.m.index;
            self.q[i].moved = now;
        }
    }

    /// Trame ancora in mano alla scheda.
    pub fn pending(&self, q: usize) -> usize {
        (self.q[q].write.wrapping_sub(self.q[q].read) & self.m.index) as usize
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
        stop(&mut self.hw, self.chip.bz);
    }
}
