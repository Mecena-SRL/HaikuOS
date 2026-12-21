//! Intel High Definition Audio (controller + codec), senza I/O. Uscita PCM 48 kHz, 16 bit,
//! stereo, con un anello DMA ciclico riempito a polling (niente interrupt).
//!
//! Registri, sequenza di CORB/RIRB e del flusso, verbi e campi dei widget letti da Linux v6.8
//! (`include/sound/hda_register.h`, `hda_verbs.h`, `sound/hda/hdac_controller.c`, `hdac_stream.c`,
//! `hdac_device.c`; GPL-2.0: solo fatti, codice nostro) il 21/12/2026, e dalla specifica Intel HDA 1.0a.
//!
//! Cosa fa il codec: trova l'Audio Function Group, legge i widget, cerca per ogni pin d'uscita fisico
//! (Line Out, Speaker, Headphone) un percorso fino a un convertitore (DAC) analogico, accende i
//! widget del percorso (potenza, volume a 0 dB senza muto, pin in uscita, EAPD) e manda a tutti lo
//! stesso flusso: casse e cuffie suonano insieme (niente rilevamento del jack). HDMI/SPDIF,
//! ingressi e i codec con regole proprie (Realtek, Conexant, CS8409 dei Mac T2: patch) non sono
//! gestiti oltre al percorso generico. Mai provato su scheda vera: **da verificare**.
#![cfg_attr(not(test), no_std)]

use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{fence, Ordering};

pub const RATE: u32 = 48_000;

mod reg {
    pub const GCAP: usize = 0x00;
    pub const GCTL: usize = 0x08;
    pub const STATESTS: usize = 0x0E;
    pub const INTCTL: usize = 0x20;
    pub const CORBLBASE: usize = 0x40;
    pub const CORBUBASE: usize = 0x44;
    pub const CORBWP: usize = 0x48;
    pub const CORBRP: usize = 0x4A;
    pub const CORBCTL: usize = 0x4C;
    pub const CORBSIZE: usize = 0x4E;
    pub const RIRBLBASE: usize = 0x50;
    pub const RIRBUBASE: usize = 0x54;
    pub const RIRBWP: usize = 0x58;
    pub const RINTCNT: usize = 0x5A;
    pub const RIRBCTL: usize = 0x5C;
    pub const RIRBSTS: usize = 0x5D;
    pub const RIRBSIZE: usize = 0x5E;
    pub const SD_BASE: usize = 0x80;
    pub const SD_STRIDE: usize = 0x20;
    // dentro lo stream descriptor
    pub const SD_CTL: usize = 0x00;
    pub const SD_LPIB: usize = 0x04;
    pub const SD_CBL: usize = 0x08;
    pub const SD_LVI: usize = 0x0C;
    pub const SD_FIFOSIZE: usize = 0x10;
    pub const SD_FORMAT: usize = 0x12;
    pub const SD_BDLPL: usize = 0x18;
    pub const SD_BDLPU: usize = 0x1C;
}

const GCTL_RESET: u32 = 1;
const GCTL_UNSOL: u32 = 1 << 8;
const CORBRP_RST: u16 = 1 << 15;
const RIRBWP_RST: u16 = 1 << 15;
const CORBCTL_RUN: u8 = 1 << 1;
const RIRB_DMA_EN: u8 = 1 << 1;
const RIRB_IRQ_EN: u8 = 1;
/// Bit di stato del RIRB (risposta, overrun): scrivere 1 li azzera.
const RIRB_ACK: u8 = 0x05;
const SD_RESET: u32 = 1;
const SD_RUN: u32 = 2;
const SD_TAG_SHIFT: u32 = 20;
const CORB_N: usize = 256;
const RIRB_N: usize = 256;

/// Formato del flusso: 48 kHz base, x1, /1, 16 bit, 2 canali (`HDA_RATE(48,1,1) | BITS_16 | 1`).
pub const FORMAT: u16 = 1 << 4 | 1;
/// Flusso 1 (i numeri 1..15 sono validi; 0 vuol dire "non collegato").
const TAG: u8 = 1;

pub const BDL_N: usize = 48;
pub const PERIOD: usize = 4096;
pub const RING: usize = BDL_N * PERIOD;
const CORB_OFF: usize = 0;
const RIRB_OFF: usize = 2048;
const BDL_OFF: usize = 4096;
const RING_OFF: usize = 8192;
/// Regione DMA da dare a `init`: 128 byte di allineamento, azzerata.
pub const REGION: usize = RING_OFF + RING;

pub trait Hw {
    fn r8(&mut self, o: usize) -> u8;
    fn r16(&mut self, o: usize) -> u16;
    fn r32(&mut self, o: usize) -> u32;
    fn w8(&mut self, o: usize, v: u8);
    fn w16(&mut self, o: usize, v: u16);
    fn w32(&mut self, o: usize, v: u32);
    fn delay_us(&mut self, us: u32);
    fn now_us(&mut self) -> u64;
}

#[derive(Clone, Copy)]
pub struct Mem {
    pub virt: *mut u8,
    pub phys: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Il controller non esce dal reset o un registro non risponde (nome).
    Timeout(&'static str),
    /// Nessun codec ha risposto (STATESTS vuoto).
    NoCodec,
    /// Nessun pin d'uscita analogico con un percorso fino a un DAC.
    NoOutput,
    /// Il DAC non fa 48 kHz a 16 bit.
    Unsupported,
    /// Regione DMA non allineata a 128 byte.
    Misaligned,
}

// ---- widget e verbi (hda_verbs.h) ----
const V_PARAM: u32 = 0xF00;
const V_GET_CONN_LIST: u32 = 0xF02;
const V_GET_CONFIG_DEFAULT: u32 = 0xF1C;
const V_SET_STREAM_FORMAT: u32 = 0x200;
const V_SET_AMP: u32 = 0x300;
const V_SET_CONN_SEL: u32 = 0x701;
const V_SET_POWER: u32 = 0x705;
const V_SET_STREAM_ID: u32 = 0x706;
const V_SET_PIN_CTL: u32 = 0x707;
const V_SET_EAPD: u32 = 0x70C;
const P_NODE_COUNT: u32 = 0x04;
const P_FUNC_TYPE: u32 = 0x05;
const P_WIDGET_CAP: u32 = 0x09;
const P_PCM: u32 = 0x0A;
const P_PIN_CAP: u32 = 0x0C;
const P_AMP_IN_CAP: u32 = 0x0D;
const P_CONN_LEN: u32 = 0x0E;
const P_AMP_OUT_CAP: u32 = 0x12;
const WCAP_IN_AMP: u32 = 1 << 1;
const WCAP_OUT_AMP: u32 = 1 << 2;
const WCAP_AMP_OVRD: u32 = 1 << 3;
const WCAP_FORMAT_OVRD: u32 = 1 << 4;
const WCAP_DIGITAL: u32 = 1 << 9;
const W_OUT: u8 = 0;
const W_MIX: u8 = 2;
const W_SEL: u8 = 3;
const W_PIN: u8 = 4;
const PINCAP_OUT: u32 = 1 << 4;
const PINCAP_EAPD: u32 = 1 << 16;
const PINCTL_OUT_EN: u32 = 1 << 6;
const PINCTL_HP_EN: u32 = 1 << 7;
const AMP_OUT: u32 = 1 << 15;
const AMP_IN: u32 = 1 << 14;
const AMP_LEFT: u32 = 1 << 13;
const AMP_RIGHT: u32 = 1 << 12;
/// PCM: bit 6 = 48 kHz, bit 17 = 16 bit (`rate_bits[]`, `AC_SUPPCM_BITS_16`).
const PCM_48K: u32 = 1 << 6;
const PCM_16BIT: u32 = 1 << 17;

const MAX_W: usize = 128;
const MAX_PATH: usize = 6;
const MAX_PATHS: usize = 8;

#[derive(Clone, Copy, Default)]
struct Widget {
    nid: u8,
    wtype: u8,
    caps: u32,
    pincap: u32,
    defcfg: u32,
    amp_in: u32,
    amp_out: u32,
    pcm: u32,
    conn: [u8; 16],
    nconn: u8,
}

/// Un percorso: dal pin al DAC, con l'indice di connessione scelto in ogni passo.
#[derive(Clone, Copy, Default)]
struct Path {
    nids: [u8; MAX_PATH],
    idx: [u8; MAX_PATH],
    len: u8,
}

pub struct Hda<H: Hw> {
    hw: H,
    mem: Mem,
    corb_wp: u16,
    rirb_rp: u16,
    sd: usize,
    /// Quanti pin d'uscita sono stati accesi.
    pub outputs: u8,
    // flusso
    wr: u64,
    played: u64,
    last_pos: u32,
    started: bool,
    last_us: u64,
    worst: u64,
}

fn amp_gain(caps: u32) -> u32 {
    // 0 dB = offset; non oltre i passi disponibili.
    let off = caps & 0x7F;
    let steps = (caps >> 8) & 0x7F;
    if steps == 0 { 0 } else { off.min(steps) }
}

impl<H: Hw> Hda<H> {
    pub fn hw(&mut self) -> &mut H {
        &mut self.hw
    }

    fn wait(&mut self, us: u32, step: u32, mut f: impl FnMut(&mut H) -> bool) -> bool {
        let mut t = 0;
        while t <= us {
            if f(&mut self.hw) {
                return true;
            }
            self.hw.delay_us(step);
            t += step;
        }
        false
    }

    fn rd32(&self, off: usize) -> u32 {
        unsafe { read_volatile(self.mem.virt.add(off) as *const u32) }
    }

    fn wr32(&self, off: usize, v: u32) {
        unsafe { write_volatile(self.mem.virt.add(off) as *mut u32, v) }
    }

    /// Manda un verbo e aspetta la risposta (polling del RIRB). `None` allo scadere o su errore.
    fn cmd(&mut self, codec: u8, nid: u8, verb: u32, parm: u32) -> Option<u32> {
        let word = (codec as u32) << 28 | (nid as u32) << 20 | verb << 8 | parm;
        let wp = (self.corb_wp as usize + 1) % CORB_N;
        let rp = self.hw.r16(reg::CORBRP) as usize & 0xFF;
        if wp == rp {
            return None;
        }
        self.wr32(CORB_OFF + wp * 4, word);
        fence(Ordering::SeqCst);
        self.corb_wp = wp as u16;
        self.hw.w8(reg::RIRBSTS, RIRB_ACK);
        self.hw.w16(reg::CORBWP, wp as u16);
        let t0 = self.hw.now_us();
        loop {
            let hw_wp = self.hw.r16(reg::RIRBWP) as usize & 0xFF;
            if self.rirb_rp as usize != hw_wp {
                // Conferma: libera il controller per la risposta dopo.
                self.hw.w8(reg::RIRBSTS, RIRB_ACK);
            }
            while self.rirb_rp as usize != hw_wp {
                self.rirb_rp = ((self.rirb_rp as usize + 1) % RIRB_N) as u16;
                let e = RIRB_OFF + self.rirb_rp as usize * 8;
                let (res, ex) = (self.rd32(e), self.rd32(e + 4));
                // Risposte non sollecitate (bit 4) e di altri codec si saltano.
                if ex & 0x10 == 0 && (ex & 0xF) as u8 == codec {
                    return Some(res);
                }
            }
            if self.hw.now_us() > t0 + 100_000 {
                return None;
            }
            core::hint::spin_loop();
        }
    }

    fn param(&mut self, c: u8, nid: u8, p: u32) -> u32 {
        self.cmd(c, nid, V_PARAM, p).unwrap_or(0)
    }

    /// Controller, codec, percorso d'uscita e flusso. Dopo `Ok` l'anello gira (silenzio).
    pub fn init(mut hw: H, mem: Mem) -> Result<Hda<H>, Error> {
        if mem.phys % 128 != 0 {
            return Err(Error::Misaligned);
        }
        let gcap = hw.r16(reg::GCAP);
        let iss = ((gcap >> 8) & 0xF) as usize;
        let mut h = Hda {
            hw,
            mem,
            corb_wp: 0,
            rirb_rp: 0,
            sd: reg::SD_BASE + reg::SD_STRIDE * iss,
            outputs: 0,
            wr: 0,
            played: 0,
            last_pos: 0,
            started: false,
            last_us: 0,
            worst: 0,
        };
        if (gcap >> 12) & 0xF == 0 {
            return Err(Error::Unsupported); // nessun flusso d'uscita
        }
        h.reset_link()?;
        let mask = h.hw.r16(reg::STATESTS) & 0x7FFF;
        if mask == 0 {
            return Err(Error::NoCodec);
        }
        h.init_cmd_io()?;
        let mut done = false;
        for c in 0..15u8 {
            if mask & 1 << c != 0 && h.setup_codec(c)? {
                done = true;
                break;
            }
        }
        if !done {
            return Err(Error::NoOutput);
        }
        h.setup_stream()?;
        h.last_us = h.hw.now_us();
        Ok(h)
    }

    /// `snd_hdac_bus_reset_link`: reset, >=100 us, uscita, >=540 us per i codec.
    fn reset_link(&mut self) -> Result<(), Error> {
        let v = self.hw.r32(reg::GCTL);
        self.hw.w32(reg::GCTL, v & !GCTL_RESET);
        if !self.wait(100_000, 500, |h| h.r32(reg::GCTL) & GCTL_RESET == 0) {
            return Err(Error::Timeout("reset"));
        }
        self.hw.delay_us(500);
        let v = self.hw.r32(reg::GCTL);
        self.hw.w32(reg::GCTL, v | GCTL_RESET);
        if !self.wait(100_000, 500, |h| h.r32(reg::GCTL) & GCTL_RESET != 0) {
            return Err(Error::Timeout("uscita dal reset"));
        }
        self.hw.delay_us(1200);
        Ok(())
    }

    /// `snd_hdac_bus_init_cmd_io`: CORB e RIRB da 256 voci nella stessa pagina (RIRB a +2048).
    fn init_cmd_io(&mut self) -> Result<(), Error> {
        let corb = self.mem.phys + CORB_OFF as u64;
        self.hw.w32(reg::CORBLBASE, corb as u32);
        self.hw.w32(reg::CORBUBASE, (corb >> 32) as u32);
        self.hw.w8(reg::CORBSIZE, 0x02);
        self.hw.w16(reg::CORBWP, 0);
        self.hw.w16(reg::CORBRP, CORBRP_RST);
        if !self.wait(10_000, 100, |h| h.r16(reg::CORBRP) & CORBRP_RST != 0) {
            return Err(Error::Timeout("CORB reset"));
        }
        self.hw.w16(reg::CORBRP, 0);
        if !self.wait(10_000, 100, |h| h.r16(reg::CORBRP) & CORBRP_RST == 0) {
            return Err(Error::Timeout("CORB reset (fine)"));
        }
        self.hw.w8(reg::CORBCTL, CORBCTL_RUN);
        let rirb = self.mem.phys + RIRB_OFF as u64;
        self.hw.w32(reg::RIRBLBASE, rirb as u32);
        self.hw.w32(reg::RIRBUBASE, (rirb >> 32) as u32);
        self.hw.w8(reg::RIRBSIZE, 0x02);
        self.hw.w16(reg::RIRBWP, RIRBWP_RST);
        self.hw.w16(reg::RINTCNT, 1);
        // Il bit IRQ serve anche in polling: dopo RINTCNT risposte il controller si ferma finché lo
        // stato non viene confermato (`cmd`). INTCTL = 0: alla CPU non arriva nessun interrupt.
        self.hw.w8(reg::RIRBCTL, RIRB_DMA_EN | RIRB_IRQ_EN);
        let v = self.hw.r32(reg::GCTL);
        self.hw.w32(reg::GCTL, v | GCTL_UNSOL);
        self.hw.w32(reg::INTCTL, 0);
        self.hw.w8(reg::RIRBSTS, RIRB_ACK);
        self.corb_wp = 0;
        self.rirb_rp = 0;
        Ok(())
    }

    fn setup_codec(&mut self, c: u8) -> Result<bool, Error> {
        // Il root risponde subito se il codec c'è.
        let root = match self.cmd(c, 0, V_PARAM, P_NODE_COUNT) {
            Some(v) => v,
            None => return Ok(false),
        };
        let (start, count) = ((root >> 16) & 0xFF, root & 0xFF);
        for fg in start..start + count {
            let fg = fg as u8;
            if self.param(c, fg, P_FUNC_TYPE) & 0xFF != 1 {
                continue; // non è l'Audio Function Group
            }
            if self.setup_afg(c, fg)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn read_widget(&mut self, c: u8, nid: u8, afg_in: u32, afg_out: u32, afg_pcm: u32) -> Widget {
        let caps = self.param(c, nid, P_WIDGET_CAP);
        let wtype = ((caps >> 20) & 0xF) as u8;
        let mut w = Widget { nid, wtype, caps, ..Default::default() };
        w.amp_in = if caps & WCAP_IN_AMP != 0 {
            if caps & WCAP_AMP_OVRD != 0 { self.param(c, nid, P_AMP_IN_CAP) } else { afg_in }
        } else {
            0
        };
        w.amp_out = if caps & WCAP_OUT_AMP != 0 {
            if caps & WCAP_AMP_OVRD != 0 { self.param(c, nid, P_AMP_OUT_CAP) } else { afg_out }
        } else {
            0
        };
        if wtype == W_OUT {
            w.pcm = if caps & WCAP_FORMAT_OVRD != 0 { self.param(c, nid, P_PCM) } else { afg_pcm };
        }
        if wtype == W_PIN {
            w.pincap = self.param(c, nid, P_PIN_CAP);
            w.defcfg = self.cmd(c, nid, V_GET_CONFIG_DEFAULT, 0).unwrap_or(0);
        }
        // Lista delle connessioni (corta: 4 da 8 bit; lunga: 2 da 16 bit), con intervalli.
        let len = self.param(c, nid, P_CONN_LEN);
        let (n, long) = ((len & 0x7F) as usize, len & 0x80 != 0);
        let (per, bits) = if long { (2, 16) } else { (4, 8) };
        let range = 1u32 << (bits - 1);
        let mut i = 0;
        let mut prev: Option<u32> = None;
        while i < n && (w.nconn as usize) < w.conn.len() {
            let r = self.cmd(c, nid, V_GET_CONN_LIST, i as u32).unwrap_or(0);
            for k in 0..per {
                if i + k >= n {
                    break;
                }
                let e = (r >> (bits * k)) & ((1 << bits) - 1);
                let (val, is_range) = (e & !range, e & range != 0);
                if is_range {
                    if let Some(p) = prev {
                        for x in p + 1..=val {
                            if (w.nconn as usize) < w.conn.len() {
                                w.conn[w.nconn as usize] = x as u8;
                                w.nconn += 1;
                            }
                        }
                    }
                } else if (w.nconn as usize) < w.conn.len() {
                    w.conn[w.nconn as usize] = val as u8;
                    w.nconn += 1;
                }
                prev = Some(val);
            }
            i += per;
        }
        w
    }

    fn setup_afg(&mut self, c: u8, afg: u8) -> Result<bool, Error> {
        self.cmd(c, afg, V_SET_POWER, 0);
        let afg_in = self.param(c, afg, P_AMP_IN_CAP);
        let afg_out = self.param(c, afg, P_AMP_OUT_CAP);
        let afg_pcm = self.param(c, afg, P_PCM);
        let sub = self.param(c, afg, P_NODE_COUNT);
        let (start, count) = ((sub >> 16) & 0xFF, (sub & 0xFF) as usize);
        let mut ws = [Widget::default(); MAX_W];
        let mut n = 0;
        for i in 0..count.min(MAX_W) {
            let nid = (start + i as u32) as u8;
            ws[n] = self.read_widget(c, nid, afg_in, afg_out, afg_pcm);
            n += 1;
        }
        let ws = &ws[..n];
        let find = |nid: u8| ws.iter().find(|w| w.nid == nid);

        // Percorsi dai pin d'uscita fisici ai DAC analogici.
        let mut paths = [Path::default(); MAX_PATHS];
        let mut np = 0;
        let mut unsupported = false;
        for pin in ws.iter().filter(|w| w.wtype == W_PIN) {
            let dev = (pin.defcfg >> 20) & 0xF;
            let conn = (pin.defcfg >> 30) & 3;
            if np == MAX_PATHS || conn == 1 || pin.caps & WCAP_DIGITAL != 0 || pin.pincap & PINCAP_OUT == 0 || dev > 2 {
                continue;
            }
            let mut p = Path::default();
            p.nids[0] = pin.nid;
            p.len = 1;
            if !Self::search(ws, &mut p) {
                continue;
            }
            let dac = find(p.nids[p.len as usize - 1]).unwrap();
            if dac.pcm & PCM_48K == 0 || dac.pcm & PCM_16BIT == 0 {
                unsupported = true;
                continue;
            }
            paths[np] = p;
            np += 1;
        }
        if np == 0 {
            return if unsupported { Err(Error::Unsupported) } else { Ok(false) };
        }
        for p in &paths[..np] {
            self.enable_path(c, ws, p);
        }
        self.outputs = np as u8;
        Ok(true)
    }

    /// Ricerca in profondità, al massimo `MAX_PATH` passi: dal pin al primo DAC analogico.
    fn search(ws: &[Widget], p: &mut Path) -> bool {
        let cur = p.nids[p.len as usize - 1];
        let w = match ws.iter().find(|w| w.nid == cur) {
            Some(w) => w,
            None => return false,
        };
        if w.wtype == W_OUT {
            return w.caps & WCAP_DIGITAL == 0;
        }
        if p.len as usize == MAX_PATH || !matches!(w.wtype, W_PIN | W_MIX | W_SEL) {
            return false;
        }
        for i in 0..w.nconn as usize {
            let next = w.conn[i];
            if p.nids[..p.len as usize].contains(&next) {
                continue;
            }
            let l = p.len as usize;
            p.idx[l - 1] = i as u8;
            p.nids[l] = next;
            p.len += 1;
            if Self::search(ws, p) {
                return true;
            }
            p.len -= 1;
        }
        false
    }

    fn enable_path(&mut self, c: u8, ws: &[Widget], p: &Path) {
        let len = p.len as usize;
        for k in 0..len {
            let nid = p.nids[k];
            let w = *ws.iter().find(|w| w.nid == nid).unwrap();
            self.cmd(c, nid, V_SET_POWER, 0);
            if k + 1 < len {
                let idx = p.idx[k] as u32;
                if w.wtype != W_MIX && w.nconn > 1 {
                    self.cmd(c, nid, V_SET_CONN_SEL, idx);
                }
                // Ingresso usato: amplificatore d'ingresso a 0 dB, senza muto.
                if w.amp_in != 0 {
                    self.cmd(c, nid, V_SET_AMP, AMP_IN | AMP_LEFT | AMP_RIGHT | idx << 8 | amp_gain(w.amp_in));
                }
            }
            if w.amp_out != 0 {
                self.cmd(c, nid, V_SET_AMP, AMP_OUT | AMP_LEFT | AMP_RIGHT | amp_gain(w.amp_out));
            }
            match w.wtype {
                W_PIN => {
                    let hp = if (w.defcfg >> 20) & 0xF == 2 { PINCTL_HP_EN } else { 0 };
                    self.cmd(c, nid, V_SET_PIN_CTL, PINCTL_OUT_EN | hp);
                    if w.pincap & PINCAP_EAPD != 0 {
                        self.cmd(c, nid, V_SET_EAPD, 0x02);
                    }
                }
                W_OUT => {
                    self.cmd(c, nid, V_SET_STREAM_ID, (TAG as u32) << 4);
                    self.cmd(c, nid, V_SET_STREAM_FORMAT, FORMAT as u32);
                }
                _ => {}
            }
        }
    }

    fn sd(&self, o: usize) -> usize {
        self.sd + o
    }

    /// Flusso d'uscita: reset, BDL con 48 pagine da 4 KB, formato, tag; poi avvio.
    fn setup_stream(&mut self) -> Result<(), Error> {
        let sd = self.sd;
        // reset del flusso
        let v = self.hw.r32(self.sd(reg::SD_CTL));
        self.hw.w32(sd + reg::SD_CTL, v | SD_RESET);
        if !self.wait(300, 3, |h| h.r32(sd + reg::SD_CTL) & SD_RESET != 0) {
            return Err(Error::Timeout("reset del flusso"));
        }
        let v = self.hw.r32(sd + reg::SD_CTL);
        self.hw.w32(sd + reg::SD_CTL, v & !SD_RESET);
        if !self.wait(300, 3, |h| h.r32(sd + reg::SD_CTL) & SD_RESET == 0) {
            return Err(Error::Timeout("uscita dal reset del flusso"));
        }
        for i in 0..BDL_N {
            let e = BDL_OFF + i * 16;
            let a = self.mem.phys + (RING_OFF + i * PERIOD) as u64;
            self.wr32(e, a as u32);
            self.wr32(e + 4, (a >> 32) as u32);
            self.wr32(e + 8, PERIOD as u32);
            self.wr32(e + 12, 0); // niente interrupt a fine periodo
        }
        fence(Ordering::SeqCst);
        let v = self.hw.r32(sd + reg::SD_CTL) & !(0xF << SD_TAG_SHIFT);
        self.hw.w32(sd + reg::SD_CTL, v | (TAG as u32) << SD_TAG_SHIFT);
        self.hw.w32(sd + reg::SD_CBL, RING as u32);
        self.hw.w16(sd + reg::SD_FORMAT, FORMAT);
        self.hw.w16(sd + reg::SD_LVI, (BDL_N - 1) as u16);
        let bdl = self.mem.phys + BDL_OFF as u64;
        self.hw.w32(sd + reg::SD_BDLPL, bdl as u32);
        self.hw.w32(sd + reg::SD_BDLPU, (bdl >> 32) as u32);
        // Il controller scrive la dimensione del FIFO dopo il formato.
        let _ = self.wait(300, 3, |h| h.r16(sd + reg::SD_FIFOSIZE) != 0);
        // Via: l'anello è tutto silenzio.
        let v = self.hw.r32(sd + reg::SD_CTL);
        self.hw.w32(sd + reg::SD_CTL, v | SD_RUN);
        self.started = true;
        Ok(())
    }

    pub fn stop(&mut self) {
        let sd = self.sd;
        let v = self.hw.r32(sd + reg::SD_CTL);
        self.hw.w32(sd + reg::SD_CTL, v & !SD_RUN);
        self.started = false;
    }

    fn ring(&self) -> *mut u8 {
        unsafe { self.mem.virt.add(RING_OFF) }
    }

    fn zero(&mut self, from: u64, to: u64) {
        let mut a = from;
        while a < to {
            let off = (a % RING as u64) as usize;
            let n = ((to - a) as usize).min(RING - off);
            unsafe { core::ptr::write_bytes(self.ring().add(off), 0, n) };
            a += n as u64;
        }
    }

    /// Come `Ac97::pump`: riempie con `fill` (coppie L,R) fino a `avail` fotogrammi, tenendo davanti
    /// al DMA il doppio della pausa più lunga recente tra due chiamate (64 ms .. 1 s). Dove non c'è
    /// niente da suonare l'anello resta a zero: mai un suono vecchio che si ripete.
    pub fn pump(&mut self, avail: u32, mut fill: impl FnMut(&mut [i16])) {
        if !self.started {
            return;
        }
        let now = self.hw.now_us();
        let gap = now.saturating_sub(self.last_us).min(2_000_000);
        self.last_us = now;
        self.worst = gap.max(self.worst - self.worst / 64);
        // Quanto il DMA ha consumato dall'ultima volta (byte, modulo l'anello).
        let pos = self.hw.r32(self.sd + reg::SD_LPIB) % RING as u32;
        let d = (pos + RING as u32 - self.last_pos) % RING as u32;
        self.last_pos = pos;
        let old_played = self.played;
        self.played += d as u64;
        // Ciò che è stato suonato torna silenzio davanti al DMA (invariante: [wr, played+RING) a zero).
        self.zero(old_played + RING as u64, self.played + RING as u64);
        // Sotto-esecuzione: si riparte un poco avanti alla posizione del DMA.
        const MARGIN: u64 = 256;
        if self.wr < self.played + MARGIN {
            self.wr = self.played + MARGIN;
        }
        let queued_frames = ((self.wr - self.played) / 4) as u32;
        let ring_frames = (RING / 4) as u32;
        let lead = (((self.worst * 2 + 30_000) * RATE as u64 / 1_000_000) as u32).clamp(3072, ring_frames - 2048);
        let room = (ring_frames - queued_frames).saturating_sub(MARGIN as u32 / 4);
        let mut n = lead.saturating_sub(queued_frames).min(avail).min(room);
        while n > 0 {
            let off = (self.wr % RING as u64) as usize;
            let k = n.min(((RING - off) / 4) as u32);
            let slice = unsafe { core::slice::from_raw_parts_mut(self.ring().add(off) as *mut i16, k as usize * 2) };
            fill(slice);
            self.wr += k as u64 * 4;
            n -= k;
        }
        fence(Ordering::SeqCst);
    }

    /// Fotogrammi ancora in coda al DMA.
    pub fn queued(&self) -> u32 {
        (self.wr.saturating_sub(self.played) / 4) as u32
    }
}

#[cfg(test)]
mod tests;
