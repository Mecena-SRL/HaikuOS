//! Il lato PCI: anelli di descrittori, comandi al firmware e loro risposte, pacchetti ricevuti.
//! Formati dal driver rtw89 di Linux (BSD-3-Clause, vedi `LICENSE-BSD`).
use crate::file::Image;
use crate::io::{Io, Model, Op::*};
use crate::mac_tbl;
use crate::Error;
use haiku_nicdrv::Hw;

/// Canali di trasmissione: dati, gestione, comandi al firmware.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Ch {
    Data,
    Mgmt,
    Fw,
}

/// Registri di un anello: indice, quanti posti, indirizzo, spazio nella memoria della scheda.
struct Ring {
    index: u32,
    count: u32,
    base: u32,
    room: (u32, u32),
}
const fn ring(index: u32, count: u32, base: u32, room: (u32, u32)) -> Ring {
    Ring { index, count, base, room }
}
/// La scheda vuole tutti gli anelli montati, anche quelli che non si usano.
const TX: [Ring; 7] = [
    ring(0x1058, 0x1024, 0x1110, (0x1200, 0x2_0500)),
    ring(0x105c, 0x1026, 0x1118, (0x1204, 0x2_0505)),
    ring(0x1060, 0x1028, 0x1120, (0x1208, 0x2_050a)),
    ring(0x1064, 0x102a, 0x1128, (0x120c, 0x2_050f)),
    ring(0x1078, 0x1034, 0x1150, (0x1220, 0x1_0414)),
    ring(0x107c, 0x1036, 0x1158, (0x1224, 0x1_0418)),
    ring(0x1080, 0x1038, 0x1160, (0x1228, 0x1_041c)),
];
const RX: Ring = ring(0x1050, 0x1020, 0x1100, (0, 0));
/// Rapporti di fine trasmissione.
const RP: Ring = ring(0x1054, 0x1022, 0x1108, (0, 0));

/// Posti per canale: i dati ne hanno di più, per riempire i gruppi.
const TX_N: [usize; 3] = [128, 32, 32];
pub const RX_N: usize = 128;
const RP_N: usize = 64;
/// Un pacchetto in uscita: descrittore (fino a 128 byte) e dati, o un comando.
const TX_BUF: usize = 2048;
const TX_HEAD: usize = 128;
/// Il più lungo contenuto di un comando (una pagina di registri della radio) più le intestazioni.
pub const H2C_MAX: usize = 2000;
const RX_BUF: usize = 4096;
const RP_BUF: usize = 1024;

const RX_BD: usize = 0x800;
const RP_BD: usize = 0xc00;
/// Descrittori dell'anello dei dati; gli altri sei, più corti, stanno prima di `RX_BD`.
const DATA_BD: usize = 0x1000;
const TX_DATA: usize = 0x2000;
const RX_DATA: usize = TX_DATA + (TX_N[0] + TX_N[1] + TX_N[2]) * TX_BUF;
const RP_DATA: usize = RX_DATA + RX_N * RX_BUF;
/// Memoria DMA che serve al driver.
pub const DMA_LEN: usize = STORE_AT + STORE * STORE_LEN;

/// Trame ricevute messe da parte, nella stessa zona: la scheda non ne conosce l'indirizzo.
const STORE_AT: usize = RP_DATA + RP_N * RP_BUF;
pub const STORE: usize = 192;
pub const STORE_LEN: usize = 1600;

impl Ch {
    fn ring(self) -> usize {
        [0, 4, 6][self as usize]
    }
    fn buf(self, i: usize) -> usize {
        TX_DATA + (TX_N[..self as usize].iter().sum::<usize>() + i) * TX_BUF
    }
}

/// Dove stanno i descrittori dell'anello `r`.
fn bd(r: usize) -> usize {
    if r == 0 { DATA_BD } else { r * 0x100 }
}

/// Come mandare una trama.
#[derive(Clone, Copy, Default)]
pub struct Way {
    /// Velocità fissa; altrimenti la sceglie il firmware, da `lowest` in su.
    pub rate: Option<u16>,
    pub lowest: u16,
    /// Intestazione col campo di priorità.
    pub qos: bool,
    pub ldpc: bool,
    pub stbc: bool,
    /// In gruppo: quante trame al massimo e quanto distanti.
    pub group: Option<(u8, u8)>,
}

/// Contenuto di un pacchetto ricevuto.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Frame,
    /// Rapporto della banda base sulla trama appena arrivata.
    Report,
    /// Messaggio del firmware: categoria, classe, funzione.
    Fw(u8, u8, u8),
    Other,
}

/// Pacchetto in `Card::pkt`.
#[derive(Clone, Copy)]
pub struct Pkt {
    pub kind: Kind,
    /// Inizio e fine del contenuto in `Card::pkt`.
    pub at: usize,
    pub end: usize,
    /// Numero della trama in aria (3 bit): lega le trame al loro rapporto.
    pub air: u8,
}

pub struct Card<H: Hw> {
    pub io: Io<H>,
    base: u32,
    /// Prossimo posto da riempire per canale e comandi già spediti.
    write: [usize; 3],
    /// Posti ancora in mano alla scheda (un bit ciascuno).
    held: [u128; 3],
    read: [usize; 2],
    tag: [u16; 2],
    /// Giri a vuoto in attesa di un pacchetto annunciato.
    late: u16,
    h2c_seq: u8,
    reg_seq: [u8; 2],
    pub pkt: [u8; RX_BUF],
    /// Il firmware è caduto, o non risponde.
    pub dead: bool,
}

impl<H: Hw> Card<H> {
    pub fn new(hw: H, model: Model) -> Result<Self, Error> {
        let base = hw.dma_base();
        if hw.dma_len() < DMA_LEN || base & 0xfff != 0 || base > u32::MAX as u64 - DMA_LEN as u64 {
            return Err(Error::Memory);
        }
        Ok(Card {
            io: Io { hw, model, rfe: 0, cut: None },
            base: base as u32,
            write: [0; 3],
            held: [0; 3],
            read: [0; 2],
            tag: [1; 2],
            late: 0,
            h2c_seq: 0,
            reg_seq: [0; 2],
            pkt: [0; RX_BUF],
            dead: false,
        })
    }

    /// Prepara il lato PCI e accende il DMA per i soli comandi.
    pub fn pci_up(&mut self) -> Result<(), Error> {
        let e = Error::Step;
        self.io.run(&mac_tbl::PCI_PHY).map_err(e)?;
        self.io.mdio(0x1b, |v| v | 0x1000).map_err(e)?;
        self.io.mdio(0x1d, |v| v | 0xc).map_err(e)?;
        self.io.mdio(0x30, |v| v & !0x2000).map_err(e)?;
        self.io.run(&mac_tbl::PCI_SET).map_err(e)?;
        self.rings();
        self.io.run(&[S32(0x1000, 8), Until(0x1000, 8, 0, 100)]).map_err(e)?;
        self.io.run(&mac_tbl::PCI_RUN).map_err(e)
    }

    /// Ferma il DMA e dimentica i pacchetti in volo.
    pub fn pci_down(&mut self) {
        self.io.set32(0x1010, 0x18_0000);
        self.io.clr32(0x1000, 0x2800);
        let _ = self.io.poll(0x101c, 0x70_0000, 0, 1000);
        self.io.set32(0x1014, 0x70f);
        self.io.set32(0x1018, 3);
    }

    fn rings(&mut self) {
        (self.write, self.held, self.read, self.tag) = ([0; 3], [0; 3], [0; 2], [1; 2]);
        (self.late, self.h2c_seq, self.reg_seq, self.dead) = (0, 0, [0; 2], false);
        for (i, r) in TX.iter().enumerate() {
            self.io.w16(r.count, if i == 0 { TX_N[0] } else { 32 } as u16);
            self.io.w32(r.room.0, r.room.1);
            self.io.w32(r.base, self.base + bd(i) as u32);
            self.io.w32(r.base + 4, 0);
        }
        for (r, n, bd, size, data) in
            [(&RX, RX_N, RX_BD, RX_BUF, RX_DATA), (&RP, RP_N, RP_BD, RP_BUF, RP_DATA)]
        {
            for i in 0..n {
                self.io.hw.dma_w32(data + i * size, 0);
                self.io.hw.dma_w32(bd + 8 * i, size as u32);
                self.io.hw.dma_w32(bd + 8 * i + 4, self.base + (data + i * size) as u32);
            }
            self.io.w16(r.count, n as u16);
            self.io.w32(r.base, self.base + bd as u32);
            self.io.w32(r.base + 4, 0);
        }
    }

    /// Un posto libero nel canale, o niente se è pieno.
    fn slot(&mut self, ch: Ch) -> Option<usize> {
        let c = ch as usize;
        let i = self.write[c];
        // I comandi non hanno rapporto di fine: li libera l'indice della scheda.
        let done = (self.io.r32(TX[ch.ring()].index) >> 16) as usize & 0x3ff;
        let full = (i + 1) % TX_N[c] == done;
        (!full && self.held[c] >> i & 1 == 0).then_some(i)
    }

    fn kick(&mut self, ch: Ch, i: usize, len: usize) {
        let r = ch.ring();
        let bd = bd(r) + 8 * i;
        self.io.hw.dma_w32(bd, len as u32 | 0x4000_0000);
        self.io.hw.dma_w32(bd + 4, self.base + ch.buf(i) as u32);
        self.write[ch as usize] = (i + 1) % TX_N[ch as usize];
        self.io.w16(TX[r].index, self.write[ch as usize] as u16);
    }

    /// Spedisce un comando intero (`head`, poi `body`) sul canale del firmware.
    fn fw_packet(&mut self, download: bool, head: &[u8], body: &[u8]) -> Result<(), Error> {
        let len = head.len() + body.len();
        let end = self.io.hw.now_us() + 100_000;
        let i = loop {
            match self.slot(Ch::Fw) {
                Some(i) => break i,
                None if self.io.hw.now_us() > end => {
                    self.dead = true;
                    return Err(Error::Dead);
                }
                None => {}
            }
        };
        let at = Ch::Fw.buf(i);
        let mut wd = [0u8; 24];
        wd[..4].copy_from_slice(&(0xc_0000u32 | (download as u32) << 20).to_le_bytes());
        wd[8..12].copy_from_slice(&(len as u32).to_le_bytes());
        self.io.hw.dma_write(at, &wd);
        self.io.hw.dma_write(at + 24, head);
        self.io.hw.dma_write(at + 24 + head.len(), body);
        self.kick(Ch::Fw, i, 24 + len);
        Ok(())
    }

    /// Comando al firmware. `receipt`: chiede la ricevuta d'arrivo; `done`: l'esito.
    pub fn h2c(&mut self, (cat, class, func): (u8, u8, u8), receipt: bool, done: bool, body: &[u8]) -> Result<(), Error> {
        if self.dead {
            return Err(Error::Dead);
        }
        let seq = self.h2c_seq;
        self.h2c_seq = seq.wrapping_add(1);
        // Una ricevuta ogni quattro: senza, il firmware non libera la sua coda.
        let receipt = receipt || seq % 4 == 0;
        let w0 = cat as u32 | (class as u32) << 2 | (func as u32) << 8 | (seq as u32) << 24;
        let w1 = body.len() as u32 + 8 | (receipt as u32) << 14 | (done as u32) << 15;
        let mut head = [0u8; 8];
        head[..4].copy_from_slice(&w0.to_le_bytes());
        head[4..].copy_from_slice(&w1.to_le_bytes());
        self.fw_packet(false, &head, body)
    }

    /// Comando per registri, che il firmware esegue subito.
    fn quick(&mut self, words: [u32; 4]) -> bool {
        for (i, w) in words.into_iter().enumerate() {
            self.io.w32(0x8140 + 4 * i as u32, w);
        }
        self.reg_seq[0] = self.reg_seq[0] + 1 & 0xf;
        self.io.mask8(0x1f5, 0xf, self.reg_seq[0]);
        self.io.w8(0x8160, 1);
        let ok = self.io.hw.wait(100_000, |h| h.r8(0x8164) != 0);
        self.io.w8(0x8164, 0);
        self.reg_seq[1] = self.reg_seq[1] + 1 & 0xf;
        self.io.mask8(0x1f5, 0xf0, self.reg_seq[1]);
        ok
    }

    /// Ferma i trasmettitori; ritorna come stavano, per `resume`.
    pub fn stop_tx(&mut self) -> u16 {
        let was = self.io.r16(0xc348);
        self.dead |= !self.quick([0x205, 0xffff, 0, 0]);
        was
    }

    pub fn resume_tx(&mut self, was: u16) {
        self.dead |= !self.quick([0x205 | (was as u32) << 16, 0xffff, 0, 0]);
    }

    /// Carica l'immagine e aspetta che parta.
    pub fn download(&mut self, img: &Image) -> Result<(), Error> {
        let e = Error::Step;
        self.io.run(&mac_tbl::CPU_OFF).map_err(e)?;
        if self.io.r32(0x88) & 2 != 0 {
            return Err(Error::Step(0x88));
        }
        self.io.run(&mac_tbl::CPU_ON).map_err(e)?;
        self.io.run(&[Until(0x1e0, 2, 2, 400_000)]).map_err(e)?;
        // L'intestazione è un comando (categoria 1, classe 3): dichiara quanto è grande un pezzo.
        let mut head = [0u8; 8 + 32 + 160];
        let n = 8 + img.head.len();
        head[8..n].copy_from_slice(img.head);
        head[8 + 28..8 + 30].copy_from_slice(&(Image::PART as u16).to_le_bytes());
        head[..4].copy_from_slice(&(1u32 | 3 << 2).to_le_bytes());
        head[4..8].copy_from_slice(&(n as u32).to_le_bytes());
        self.fw_packet(true, &head[..8], &head[8..n])?;
        self.io.run(&[Until(0x1e0, 4, 4, 400_000), W32(0x160, 0), W32(0x164, 0)]).map_err(e)?;
        for p in img.parts() {
            self.fw_packet(true, &[], p)?;
        }
        (self.h2c_seq, self.reg_seq) = (0, [0; 2]);
        self.io.us(5000);
        let state = |v: u32| v >> 5 & 7;
        if self.io.hw.wait(400_000, |h| state(h.r32(0x1e0)) == 7) {
            return Ok(());
        }
        Err(Error::NoAlive(state(self.io.r32(0x1e0)) as u8))
    }

    /// Trama 802.11 (`parts` in fila) sul canale `ch`. Falso: coda piena.
    pub fn send(&mut self, ch: Ch, parts: &[&[u8]], seq: u16, how: Way) -> bool {
        let len: usize = parts.iter().map(|p| p.len()).sum();
        if self.dead || len > TX_BUF - TX_HEAD || ch == Ch::Fw {
            return false;
        }
        self.collect();
        let Some(i) = self.slot(ch) else { return false };
        let at = ch.buf(i);
        let mut wd = [0u32; 16];
        // Pagina di descrittori con informazioni; la gestione numera le trame da sola.
        wd[0] = 0x40_0080 | if ch == Ch::Mgmt { 0x8_0005 } else { (12 + how.qos as u32) << 11 };
        wd[2] = len as u32 | if ch == Ch::Mgmt { 0x12 << 17 } else { 0 };
        wd[3] = if ch == Ch::Mgmt { 0 } else { seq as u32 & 0xfff };
        wd[6] = (how.ldpc as u32) << 11 | (how.stbc as u32) << 12;
        wd[7] = (how.lowest as u32) << 16;
        if let Some((n, space)) = how.group {
            wd[3] |= 1 << 12;
            wd[7] |= n as u32;
            wd[8] = (space as u32) << 18;
        }
        if let Some(r) = how.rate {
            // Velocità fissa, senza scendere; il minimo per i tentativi è la stessa.
            wd[6] = 1 << 30 | (r as u32) << 16 | 0x400;
            wd[7] = (r as u32) << 16;
        }
        wd[10] = 0x8800_0000;
        wd[12] = i as u32 | 0x8000;
        wd[14] = len as u32 | 0x8001_0000;
        wd[15] = self.base + (at + TX_HEAD) as u32;
        for (k, w) in wd.into_iter().enumerate() {
            self.io.hw.dma_w32(at + 4 * k, w);
        }
        let mut o = at + TX_HEAD;
        for p in parts {
            self.io.hw.dma_write(o, p);
            o += p.len();
        }
        self.held[ch as usize] |= 1 << i;
        self.kick(ch, i, 64);
        true
    }

    /// Trame non ancora trasmesse.
    pub fn pending(&mut self, ch: Ch) -> u32 {
        self.collect();
        self.held[ch as usize].count_ones()
    }

    pub fn save(&mut self, slot: usize, f: &[u8]) {
        assert!(slot < STORE && f.len() <= STORE_LEN);
        self.io.hw.dma_write(STORE_AT + slot * STORE_LEN, f);
    }
    pub fn load(&mut self, slot: usize, f: &mut [u8]) {
        assert!(slot < STORE && f.len() <= STORE_LEN);
        self.io.hw.dma_read(STORE_AT + slot * STORE_LEN, f);
    }

    /// Prossimo pacchetto pronto dell'anello `q` (0 ricezione, 1 rapporti): dove comincia, quanto
    /// è lungo. L'intestazione può arrivare dopo l'indice: il numero progressivo dice se c'è.
    fn ready(&mut self, q: usize) -> Option<(usize, usize)> {
        let (r, data, size, n) = [(&RX, RX_DATA, RX_BUF, RX_N), (&RP, RP_DATA, RP_BUF, RP_N)][q];
        loop {
            let i = self.read[q];
            let there = (self.io.r32(r.index) >> 16) as usize & 0x3ff;
            if there == i || there >= n {
                return None;
            }
            let at = data + i * size;
            let info = self.io.hw.dma_r32(at);
            let tag = (info >> 16 & 0x1fff) as u16;
            if tag != self.tag[q] && self.late < 1000 {
                self.late += 1;
                return None;
            }
            self.late = 0;
            self.tag[q] = if tag == 0x1fff { 1 } else { tag + 1 };
            let len = (info & 0x3fff) as usize;
            // Un pacchetto sta in un posto solo; i pezzi di uno più grande si scartano.
            if info & 0xc000 == 0xc000 && (4..=size).contains(&len) {
                return Some((at, len));
            }
            self.next(q);
        }
    }

    fn next(&mut self, q: usize) {
        let (r, n) = [(&RX, RX_N), (&RP, RP_N)][q];
        self.read[q] = (self.read[q] + 1) % n;
        self.io.w16(r.index, self.read[q] as u16);
    }

    /// Libera i posti delle trame trasmesse (o abbandonate) dalla scheda.
    fn collect(&mut self) {
        while let Some((at, len)) = self.ready(1) {
            let mut b = [0u8; RP_BUF];
            self.io.hw.dma_read(at, &mut b[..len]);
            self.next(1);
            let Some((start, _)) = body(&b[..len]) else { continue };
            for r in b[start.min(len)..len].chunks_exact(4) {
                let r = u32::from_le_bytes([r[0], r[1], r[2], r[3]]);
                let ch = if r >> 8 & 0x1f == 0x12 { Ch::Mgmt } else { Ch::Data };
                self.held[ch as usize] &= !(1u128.checked_shl(r >> 16 & 0x1ff).unwrap_or(0));
            }
        }
    }

    /// Prossimo pacchetto ricevuto, copiato in `pkt`.
    pub fn poll(&mut self) -> Option<Pkt> {
        self.collect();
        loop {
            let Some((at, len)) = self.ready(0) else {
                // Il firmware avvisa qui quando cade.
                self.dead |= self.io.r32(0x164) != 0;
                return None;
            };
            self.io.hw.dma_read(at, &mut self.pkt[..len]);
            self.next(0);
            let b = &self.pkt[..len];
            let Some((start, size)) = body(b).filter(|(s, n)| s + n <= len) else { continue };
            let word = |i: usize| u32::from_le_bytes([b[4 + 4 * i], b[5 + 4 * i], b[6 + 4 * i], b[7 + 4 * i]]);
            let kind = match word(0) >> 24 & 0xf {
                // Trama rovinata, o cifrata con una chiave che la scheda non ha: la prima si scarta.
                0 if word(3) & 0x200 != 0 => continue,
                0 => Kind::Frame,
                1 => Kind::Report,
                10 if size >= 8 => Kind::Fw(b[start] & 3, b[start] >> 2, b[start + 1]),
                _ => Kind::Other,
            };
            return Some(Pkt { kind, at: start, end: start + size, air: (word(1) >> 4 & 7) as u8 });
        }
    }
}

/// Dove sta il contenuto dopo il descrittore di ricezione, e quanto è lungo.
fn body(b: &[u8]) -> Option<(usize, usize)> {
    let w0 = u32::from_le_bytes(b.get(4..8)?.try_into().ok()?);
    let desc = if w0 >> 31 != 0 { 32 } else { 16 };
    let extra = (w0 >> 28 & 7) as usize * 8 + (w0 >> 14 & 3) as usize * 2;
    (4 + desc + extra <= b.len()).then_some((4 + desc + extra, (w0 & 0x3fff) as usize))
}
