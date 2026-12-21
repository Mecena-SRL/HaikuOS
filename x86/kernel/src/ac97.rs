//! Audio AC'97 (Intel ICH, PCI 8086:2415; in QEMU `-device AC97`): 48 kHz, stereo, 16 bit.
//! Uscita PCM con un anello di 32 descrittori (BDL) in memoria statica (indirizzi fisici =
//! virtuali). Niente interrupt: `pump` riempie i buffer liberi davanti al DMA a ogni
//! fotogramma. I buffer hanno lunghezza variabile: piccoli (poca latenza) quando i fotogrammi
//! sono rapidi, grandi quando un disegno lento lascia la scheda sola a lungo.
//! Se la scheda non c'è `probe` ritorna `None` e lo studio resta muto.

use alloc::boxed::Box;
use alloc::vec::Vec;

use crate::console;
use crate::io::{inb, inl, inw, outb, outl, outw};
use crate::pci;
use crate::timer;
use core::sync::atomic::{compiler_fence, Ordering};

pub const RATE: u32 = 48_000;
/// Descrittori nell'anello (massimo dell'AC'97).
const BUFS: usize = 32;
/// Fotogrammi stereo al massimo per buffer (43 ms); al minimo `MIN_FRAMES` (5 ms).
const FRAMES: usize = 2048;
const MIN_FRAMES: u32 = 256;
/// Anticipo minimo e massimo sul DMA, in fotogrammi audio (64 ms .. 1,1 s).
const MIN_LEAD: u32 = 3072;
const MAX_LEAD: u32 = 26 * FRAMES as u32;

#[derive(Clone, Copy)]
#[repr(C)]
struct Bd {
    addr: u32,
    /// Campioni da 16 bit (non fotogrammi).
    len: u16,
    flags: u16,
}

#[repr(C, align(4096))]
struct Dma {
    bdl: [Bd; BUFS],
    pcm: [[i16; FRAMES * 2]; BUFS],
}

static mut DMA: Dma = Dma { bdl: [Bd { addr: 0, len: 0, flags: 0 }; BUFS], pcm: [[0; FRAMES * 2]; BUFS] };

// Registri del bus master, blocco "PCM out" (PO).
const PO_BDBAR: u16 = 0x10;
const PO_CIV: u16 = 0x14;
const PO_LVI: u16 = 0x15;
const PO_SR: u16 = 0x16;
const PO_CR: u16 = 0x1B;
const GLOB_CNT: u16 = 0x2C;
const GLOB_STA: u16 = 0x30;
const SR_DCH: u16 = 1;
const CR_RPBM: u8 = 1;
const CR_RR: u8 = 2;

pub struct Ac97 {
    nabm: u16,
    /// Prossimo buffer da riempire e fotogrammi messi in ogni buffer.
    wr: u8,
    lens: [u16; BUFS],
    started: bool,
    last: u64,
    /// Pausa più lunga di recente tra due `pump` (cala piano): decide quanto stare avanti.
    worst: u64,
}

/// Cerca e prepara la scheda. `None` se non c'è (o non risponde): nessun errore.
fn probe_ac97() -> Option<Ac97> {
    let mut found = None;
    pci::scan(|d| {
        let id = pci::read(d.bus, d.dev, d.func, 0) >> 16;
        if found.is_none() && ((d.vendor == 0x8086 && id == 0x2415) || (d.class == 0x04 && d.sub == 0x01)) {
            found = Some(d);
        }
    });
    let d = found?;
    let nam = (pci::read(d.bus, d.dev, d.func, 0x10) & 0xFFFC) as u16;
    let nabm = (pci::read(d.bus, d.dev, d.func, 0x14) & 0xFFFC) as u16;
    if nam == 0 || nabm == 0 {
        console::puts("[audio] AC97 senza porte I/O\n");
        return None;
    }
    // Spazio I/O (bit 0) e bus master (bit 2).
    let cmd = pci::read(d.bus, d.dev, d.func, 0x04);
    pci::write(d.bus, d.dev, d.func, 0x04, cmd | 0b101);
    unsafe {
        // Fuori dal reset a freddo, poi si aspetta il codec (al massimo 200 ms).
        outl(nabm + GLOB_CNT, 0x2);
        let t0 = timer::now_us();
        while inl(nabm + GLOB_STA) & (1 << 8) == 0 {
            if timer::now_us() - t0 > 200_000 {
                console::puts("[audio] AC97: il codec non risponde\n");
                return None;
            }
        }
        // Mixer: reset, volume generale e PCM al massimo senza muto.
        outw(nam, 0);
        outw(nam + 0x02, 0x0000);
        outw(nam + 0x18, 0x0808);
        // Frequenza variabile se c'è: 48 kHz (è comunque quella predefinita).
        if inw(nam + 0x28) & 1 != 0 {
            outw(nam + 0x2A, inw(nam + 0x2A) | 1);
            outw(nam + 0x2C, RATE as u16);
        }
        // Reset del canale PCM out e anello di descrittori.
        outb(nabm + PO_CR, CR_RR);
        let t0 = timer::now_us();
        while inb(nabm + PO_CR) & CR_RR != 0 && timer::now_us() - t0 < 10_000 {}
        let dma = &mut *core::ptr::addr_of_mut!(DMA);
        for i in 0..BUFS {
            dma.bdl[i] = Bd { addr: dma.pcm[i].as_ptr() as u32, len: (FRAMES * 2) as u16, flags: 0 };
        }
        outl(nabm + PO_BDBAR, dma.bdl.as_ptr() as u32);
    }
    console::puts("[ok] audio AC97 48 kHz stereo\n");
    Some(Ac97 { nabm, wr: 0, lens: [0; BUFS], started: false, last: timer::now_us(), worst: 0 })
}

/// La scheda audio trovata: AC'97 (ICH, QEMU) o Intel HDA (PC veri).
pub enum Card {
    Ac97(Ac97),
    Hda(crate::hda::HdaCard),
}

/// Prima l'AC'97, poi l'HDA. `None` se non c'è niente (lo studio resta muto).
pub fn probe() -> Option<Card> {
    probe_ac97().map(Card::Ac97).or_else(|| crate::hda::probe().map(Card::Hda))
}

impl Card {
    pub fn pump(&mut self, avail: u32, fill: impl FnMut(&mut [i16])) {
        match self {
            Card::Ac97(c) => c.pump(avail, fill),
            Card::Hda(c) => c.pump(avail, fill),
        }
    }
}

impl Ac97 {
    /// Riempie con `fill` (coppie L,R) i buffer liberi, tenendo davanti al DMA il doppio della
    /// pausa più lunga recente tra due chiamate (da 64 ms a 1,1 s): un fotogramma lento (un
    /// disegno) non deve lasciare la scheda senza dati. Mette in coda al più `avail` fotogrammi:
    /// mai silenzio inventato davanti a un suono che sta arrivando.
    pub fn pump(&mut self, mut avail: u32, mut fill: impl FnMut(&mut [i16])) {
        let now = timer::now_us();
        let gap = now.saturating_sub(self.last).min(2_000_000);
        self.last = now;
        self.worst = gap.max(self.worst - self.worst / 64);
        let lead = (((self.worst * 2 + 30_000) * RATE as u64 / 1_000_000) as u32).clamp(MIN_LEAD, MAX_LEAD);
        // Una dozzina di buffer coprono l'anticipo voluto.
        let size = (lead / 12).clamp(MIN_FRAMES, FRAMES as u32) & !63;
        unsafe {
            let n = self.nabm;
            let halted = inw(n + PO_SR) & SR_DCH != 0;
            // Fermo (all'inizio o rimasto senza dati): riparte dal buffer che verrà letto per primo.
            let civ = if halted || !self.started { self.wr } else { inb(n + PO_CIV) };
            let mut bufs = self.wr.wrapping_sub(civ) as usize % BUFS;
            let mut queued: u32 = (0..bufs).map(|k| self.lens[(civ as usize + k) % BUFS] as u32).sum();
            let dma = &mut *core::ptr::addr_of_mut!(DMA);
            let mut any = false;
            while queued < lead && bufs < BUFS - 2 && avail > 0 {
                let (w, k) = (self.wr as usize, size.min(avail));
                fill(&mut dma.pcm[w][..k as usize * 2]);
                dma.bdl[w].len = (k * 2) as u16;
                self.lens[w] = k as u16;
                self.wr = ((w + 1) % BUFS) as u8;
                queued += k;
                avail -= k;
                bufs += 1;
                any = true;
            }
            if any {
                compiler_fence(Ordering::SeqCst);
                outb(n + PO_LVI, (self.wr + BUFS as u8 - 1) % BUFS as u8);
                // Azzera i bit di stato (scrivere 1 li spegne).
                outw(n + PO_SR, 0x1C);
                if !self.started {
                    outb(n + PO_CR, CR_RPBM);
                    self.started = true;
                }
            }
        }
    }
}

// ---------------------------------------------------------------- canale mk

/// Codici del canale audio: quanti campioni servono (con `arg` 1 prima butta la coda: suono nuovo),
/// poi i campioni (concessione in sola lettura; risponde quanti ne restano in coda).
const NEED: u8 = 1;
const PLAY: u8 = 2;
/// Coda software del driver: 8192 coppie L,R (~170 ms a 48 kHz). Latenza **da verificare**.
const FIFO: usize = 16384;

/// La scheda vera, lato driver: riceve solo campioni dal canale.
struct AudioDev {
    card: Card,
    fifo: [i16; FIFO],
    head: usize,
    len: usize,
}

impl haiku_mk::chan::Device for AudioDev {
    fn call(&mut self, code: u8, arg: u64, buf: &mut [u8], _: usize) -> Result<usize, u32> {
        if code != NEED {
            return Err(1);
        }
        if arg != 0 {
            self.len = 0;
        }
        buf[..4].copy_from_slice(&((FIFO - self.len) as u32).to_le_bytes());
        Ok(4)
    }
    fn call_ro(&mut self, code: u8, _: u64, pcm: &[u8]) -> Result<usize, u32> {
        if code != PLAY {
            return Err(1);
        }
        for c in pcm.chunks_exact(2).take(FIFO - self.len) {
            self.fifo[(self.head + self.len) % FIFO] = i16::from_le_bytes([c[0], c[1]]);
            self.len += 1;
        }
        let Self { card, fifo, head, len } = self;
        card.pump(*len as u32 / 2, |b| {
            for x in b {
                *x = fifo[*head];
                *head = (*head + 1) % FIFO;
                *len -= 1;
            }
        });
        Ok(*len)
    }
}

/// Scheda audio dietro il canale mk: chi suona non tocca la scheda né il suo DMA.
pub struct MkAudio {
    ch: Box<haiku_mk::chan::Chan<AudioDev, 8, 2>>,
    pcm: Vec<i16>,
}

impl MkAudio {
    pub fn new(card: Card) -> MkAudio {
        console::puts("[ok] audio: dietro il canale mk\n");
        MkAudio { ch: Box::new(haiku_mk::chan::Chan::new(AudioDev { card, fifo: [0; FIFO], head: 0, len: 0 })), pcm: Vec::new() }
    }

    /// Come `Ac97::pump`: `fill` riceve coppie L,R da riempire; `capo` (suono nuovo che ne
    /// interrompe un altro) butta prima quello che era ancora in coda.
    pub fn pump(&mut self, capo: bool, fill: impl FnOnce(&mut [i16])) {
        let mut o = [0u8; 4];
        let need = self.ch.call(NEED, capo as u64, &[], &mut o).map_or(0, |_| u32::from_le_bytes(o) as usize) & !1;
        self.pcm.resize(need, 0);
        if need > 0 {
            fill(&mut self.pcm);
        }
        // SAFETY: i16 senza buchi; x86-64 e ARM64 sono little endian come `from_le_bytes` nel driver.
        let bytes = unsafe { core::slice::from_raw_parts(self.pcm.as_ptr() as *const u8, self.pcm.len() * 2) };
        let _ = self.ch.call_ro(PLAY, 0, bytes);
    }

    /// Suono finito: fa uscire la coda senza aggiungere niente (se no la fine resterebbe lì e
    /// suonerebbe all'inizio del suono dopo). Risponde se c'è ancora qualcosa in coda.
    pub fn drain(&mut self) -> bool {
        self.ch.call_ro(PLAY, 0, &[]).is_ok_and(|n| n > 0)
    }
}
