//! Il suono: AdLib (il sintetizzatore OPL2), Sound Blaster (campioni letti dalla memoria col DMA 1, IRQ 7) e
//! l'altoparlante del PC. Esce mono a `RATE` campioni al secondo.
//! L'AdLib è rifatto dal manuale dei registri, non campione per campione come il chip vero.
use alloc::collections::VecDeque;
use alloc::vec::Vec;

pub const RATE: u32 = 22_050;
/// Frequenza interna del chip OPL2.
const OPL_HZ: f32 = 49_716.0;
const SILENT: f32 = 96.0;
const MULTIPLE: [f32; 16] = [0.5, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 10.0, 12.0, 12.0, 15.0, 15.0];

/// Un operatore: a che punto è dell'onda e quanto è attenuato (in dB).
#[derive(Clone, Copy)]
struct Op { phase: f32, level: f32, stage: u8 }

pub(crate) struct Sound {
    pub out: Vec<i16>,
    /// Campioni fatti dall'accensione.
    pub done: u64,
    /// Il suono di Windows che sta uscendo, e da ripetere finché non lo si ferma.
    pub wave: VecDeque<i16>,
    pub repeat: Vec<i16>,
    sine: [f32; 1024],
    /// 10^(-dB/20) a passi di un quarto di dB.
    gain: [f32; 385],
    reg: [u8; 256],
    addr: u8,
    ops: [Op; 18],
    timer_end: [u64; 2],
    status: u8,
    // Sound Blaster
    pub replies: VecDeque<u8>,
    command: Vec<u8>,
    time_constant: u8,
    block: u32,
    /// Byte che mancano alla fine del blocco: 0 = fermo.
    left: u32,
    auto: bool,
    paused: bool,
    ended: bool,
    speaker_on: bool,
    sample: u8,
    step: u32,
    in_reset: bool,
    // DMA canale 1
    dma_at: [u16; 2],
    dma_count: [u16; 2],
    page: u8,
    high: bool,
    masked: bool,
    mode: u8,
    // altoparlante
    pub pit2: u32,
    pit2_low: Option<u8>,
    square: u32,
}

/// Seno con la serie di Taylor, su un giro intero: basta per una tabella e non serve la libreria matematica.
fn sine(i: usize) -> f32 {
    let mut x = i as f32 / 1024.0 * core::f32::consts::TAU;
    let sign = if x > core::f32::consts::PI { x -= core::f32::consts::PI; -1.0 } else { 1.0 };
    if x > core::f32::consts::FRAC_PI_2 { x = core::f32::consts::PI - x; }
    let x2 = x * x;
    sign * x * (1.0 - x2 / 6.0 * (1.0 - x2 / 20.0 * (1.0 - x2 / 42.0 * (1.0 - x2 / 72.0))))
}

/// I campioni di un `.WAV` PCM, mono a `RATE` al secondo.
fn wave(w: &[u8]) -> Option<Vec<i16>> {
    if w.get(..4)? != b"RIFF" || w.get(8..12)? != b"WAVE" { return None; }
    let (mut at, mut format) = (12, None);
    loop {
        let head = w.get(at..at + 8)?;
        let size = u32::from_le_bytes(head[4..].try_into().ok()?) as usize;
        let body = &w[at + 8..at.saturating_add(8).saturating_add(size).min(w.len())];
        let le = |i: usize| body.get(i..i + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]));
        match &head[..4] {
            b"fmt " => format = Some((le(0), le(2) as usize, le(4) as u32 | (le(6) as u32) << 16, le(14))),
            b"data" => {
                let (kind, channels, hz, bits) = format?;
                if kind != 1 || !(1..=2).contains(&channels) || !(1000..=96_000).contains(&hz) || !matches!(bits, 8 | 16) { return None; }
                let step = channels * bits as usize / 8;
                let frames = body.len() / step;
                // Del secondo canale si fa a meno: basta il primo.
                let one = |i: usize| if bits == 8 { (body[i * step] as i16 - 128) << 8 } else { i16::from_le_bytes([body[i * step], body[i * step + 1]]) };
                return Some((0..(frames as u64 * RATE as u64 / hz as u64) as usize).map(|i| one((i as u64 * hz as u64 / RATE as u64) as usize)).collect());
            }
            _ => {}
        }
        at = at.saturating_add(8 + size + (size & 1));
    }
}

impl Sound {
    pub fn new() -> Sound {
        let mut gain = [0.0; 385];
        let mut g = 1.0;
        for v in gain.iter_mut() { *v = g; g *= 0.971_627_96; }
        gain[384] = 0.0;
        Sound {
            out: Vec::new(), done: 0, wave: VecDeque::new(), repeat: Vec::new(), sine: core::array::from_fn(sine), gain, reg: [0; 256], addr: 0,
            ops: [Op { phase: 0.0, level: SILENT, stage: 3 }; 18], timer_end: [0; 2], status: 0,
            replies: VecDeque::new(), command: Vec::new(), time_constant: 165, block: 2048, left: 0, auto: false,
            paused: false, ended: false, speaker_on: true, sample: 128, step: 0, in_reset: false, dma_at: [0; 2], dma_count: [0; 2],
            page: 0, high: false, masked: true, mode: 0, pit2: 0x10000, pit2_low: None, square: 0,
        }
    }

    pub fn input(&mut self, port: u16, time: u64) -> u8 {
        match port {
            0x388 | 0x228 => {
                for k in 0..2 {
                    if self.timer_end[k] != 0 && time >= self.timer_end[k] { self.status |= 0x80 | 0x40 >> k; }
                }
                self.status
            }
            0x22a => self.replies.pop_front().unwrap_or(0),
            0x22c => 0,
            0x22e => if self.replies.is_empty() { 0x7f } else { 0xff },
            0x03 => { let v = self.dma_count[0]; self.byte(v) }
            0x02 => { let v = self.dma_at[0]; self.byte(v) }
            _ => 0xff,
        }
    }
    /// I registri a 16 bit del DMA si leggono e scrivono un byte alla volta.
    fn byte(&mut self, v: u16) -> u8 {
        self.high = !self.high;
        if self.high { v as u8 } else { (v >> 8) as u8 }
    }

    pub fn output(&mut self, port: u16, v: u8, time: u64) {
        match port {
            0x388 | 0x228 => self.addr = v,
            0x389 | 0x229 => self.opl(v, time),
            0x42 => match self.pit2_low.take() {
                None => self.pit2_low = Some(v),
                Some(low) => self.pit2 = (low as u32 | (v as u32) << 8).max(1),
            },
            0x02 | 0x03 => {
                self.high = !self.high;
                let shift = if self.high { 0 } else { 8 };
                for r in if port == 2 { &mut self.dma_at } else { &mut self.dma_count } {
                    *r = *r & !(0xff << shift) | (v as u16) << shift;
                }
            }
            0x0a if v & 3 == 1 => self.masked = v & 4 != 0,
            0x0b if v & 3 == 1 => self.mode = v,
            0x0c => self.high = false,
            0x83 => self.page = v,
            0x226 => {
                if v & 1 != 0 { self.in_reset = true; }
                else if core::mem::take(&mut self.in_reset) {
                    (self.left, self.auto, self.speaker_on) = (0, false, true);
                    self.command.clear();
                    self.replies.clear();
                    self.replies.push_back(0xaa);
                }
            }
            0x22c => self.dsp(v),
            _ => {}
        }
    }
    fn opl(&mut self, v: u8, time: u64) {
        let a = self.addr;
        if a == 4 {
            if v & 0x80 != 0 { self.status = 0; }
            else {
                for (k, unit) in [(0usize, 80u64), (1, 320)] {
                    self.timer_end[k] = if v >> k & 1 != 0 { time + (256 - self.reg[2 + k] as u64) * unit } else { 0 };
                }
            }
        }
        // Accendere o spegnere una nota (B0-B8) muove gli inviluppi dei suoi due operatori.
        if (0xb0..=0xb8).contains(&a) && (v ^ self.reg[a as usize]) & 0x20 != 0 {
            let c = (a - 0xb0) as usize;
            for op in [c / 3 * 6 + c % 3, c / 3 * 6 + c % 3 + 3] {
                if v & 0x20 != 0 { (self.ops[op].stage, self.ops[op].phase) = (0, 0.0); } else { self.ops[op].stage = 3; }
            }
        }
        self.reg[a as usize] = v;
    }
    fn dsp(&mut self, v: u8) {
        self.command.push(v);
        let c = self.command[0];
        let need = match c { 0x10 | 0x40 | 0xe0 | 0xe4 => 2, 0x14 | 0x16 | 0x17 | 0x48 | 0x74..=0x77 | 0x80 => 3, _ => 1 };
        if self.command.len() < need { return; }
        let word = |s: &Sound| (s.command[1] as u32 | (s.command[2] as u32) << 8) + 1;
        match c {
            0x10 => self.sample = self.command[1],
            0x40 => self.time_constant = self.command[1],
            0x48 => self.block = word(self),
            0x14 => (self.left, self.auto, self.paused) = (word(self), false, false),
            0x1c | 0x90 => (self.left, self.auto, self.paused) = (self.block, true, false),
            0x91 => (self.left, self.auto, self.paused) = (self.block, false, false),
            0xd0 => self.paused = true,
            0xd4 => self.paused = false,
            0xd1 => self.speaker_on = true,
            0xd3 => self.speaker_on = false,
            0xda => self.auto = false,
            0xe0 => self.replies.push_back(!self.command[1]),
            0xe1 => self.replies.extend([2, 1]),
            _ => {}
        }
        self.command.clear();
    }

    /// Un campione dell'operatore `op`, con la fase spostata di `shift` (in giri): è la modulazione di frequenza.
    fn voice(&mut self, op: usize, freq: f32, shift: f32, sustaining: bool) -> f32 {
        let slot = [0, 1, 2, 3, 4, 5, 8, 9, 10, 11, 12, 13, 16, 17, 18, 19, 20, 21][op];
        let [flags, level, ad, sr, wave] = [0x20, 0x40, 0x60, 0x80, 0xe0].map(|r| self.reg[r + slot]);
        let o = &mut self.ops[op];
        // Inviluppo: ogni 4 di «rate» la velocità raddoppia; con 15 l'attacco è immediato.
        let speed = |r: u8, full: f32| if r == 0 { 0.0 } else { full * (1u32 << r) as f32 / (RATE as f32 * 39.0) };
        let sustain = if sr >> 4 == 15 { 93.0 } else { (sr >> 4) as f32 * 3.0 };
        match o.stage {
            0 => {
                o.level -= if ad >> 4 == 15 { SILENT } else { speed(ad >> 4, 96.0 * 14.0) };
                if o.level <= 0.0 { (o.level, o.stage) = (0.0, 1); }
            }
            1 => {
                o.level += speed(ad & 15, 96.0);
                if o.level >= sustain { (o.level, o.stage) = (sustain, 2); }
            }
            // Tenuta: resta lì se l'operatore «sostiene», altrimenti continua a spegnersi.
            2 if sustaining => {}
            _ => o.level = (o.level + speed(sr & 15, 96.0)).min(SILENT),
        }
        o.phase += freq * MULTIPLE[(flags & 15) as usize] / RATE as f32;
        o.phase -= o.phase as i32 as f32;
        if o.level >= SILENT { return 0.0; }
        let at = ((o.phase + shift + 8.0) * 1024.0) as usize & 1023;
        let s = self.sine[at];
        let shape = match if self.reg[1] & 0x20 != 0 { wave & 3 } else { 0 } {
            1 => s.max(0.0),
            2 => s.max(-s),
            3 => if at & 256 == 0 { s.max(-s) } else { 0.0 },
            _ => s,
        };
        let db = o.level + (level & 63) as f32 * 0.75;
        shape * self.gain[((db * 4.0) as usize).min(384)]
    }

    fn fm(&mut self) -> f32 {
        let mut mix = 0.0;
        for c in 0..9 {
            let (op, hi, con) = (c / 3 * 6 + c % 3, self.reg[0xb0 + c], self.reg[0xc0 + c]);
            if self.ops[op].stage == 3 && self.ops[op + 3].level >= SILENT { continue; }
            let number = self.reg[0xa0 + c] as u32 | (hi as u32 & 3) << 8;
            let freq = (number << (hi >> 2 & 7)) as f32 * OPL_HZ / (1 << 20) as f32;
            let holds = |s: &Sound, o: usize| s.reg[0x20 + [0, 1, 2, 3, 4, 5, 8, 9, 10, 11, 12, 13, 16, 17, 18, 19, 20, 21][o]] & 0x20 != 0;
            let (h0, h1) = (holds(self, op), holds(self, op + 3));
            let m = self.voice(op, freq, 0.0, h0);
            mix += if con & 1 != 0 { m + self.voice(op + 3, freq, 0.0, h1) } else { self.voice(op + 3, freq, m * 2.0, h1) };
        }
        mix
    }

    /// Suona un file `.WAV` PCM (8 o 16 bit); quello di prima si ferma.
    pub fn play(&mut self, wav: &[u8], repeat: bool) -> bool {
        self.stop();
        let Some(samples) = wave(wav) else { return false };
        if repeat { self.repeat = samples; } else { self.wave = samples.into(); }
        true
    }
    pub fn stop(&mut self) {
        self.wave.clear();
        self.repeat.clear();
    }

    /// Fa il prossimo campione. Vero: la Sound Blaster ha finito un blocco (IRQ 7).
    pub fn tick(&mut self, ram: &[u8], port61: u8) -> bool {
        let mut irq = false;
        // Finito il blocco l'uscita torna a zero (sul chip vero la continua non passa).
        if core::mem::take(&mut self.ended) { self.sample = 128; }
        if self.left > 0 && !self.paused && !self.masked {
            let hz = 1_000_000 / (256 - self.time_constant as u32);
            self.step += hz;
            while self.step >= RATE && self.left > 0 {
                self.step -= RATE;
                let at = (self.page as usize) << 16 | self.dma_at[1] as usize;
                self.sample = ram[at & 0xf_ffff];
                self.dma_at[1] = self.dma_at[1].wrapping_add(1);
                if self.dma_count[1] == 0 {
                    // Fine del buffer del DMA: con l'auto-inizializzazione si ricomincia.
                    if self.mode & 0x10 != 0 { self.dma_at[1] = self.dma_at[0]; self.dma_count[1] = self.dma_count[0]; }
                    else { self.masked = true; }
                } else {
                    self.dma_count[1] -= 1;
                }
                self.left -= 1;
                if self.left == 0 {
                    irq = true;
                    if self.auto { self.left = self.block; } else { self.ended = true; }
                }
                if self.masked { break; }
            }
        }
        let mut s = self.fm() * 7000.0;
        if self.speaker_on { s += (self.sample as f32 - 128.0) * 160.0; }
        if port61 & 3 == 3 && self.pit2 > 100 {
            self.square = (self.square + 1_193_182 / self.pit2) % RATE;
            s += if self.square < RATE / 2 { 4000.0 } else { -4000.0 };
        }
        if self.wave.is_empty() { self.wave.extend(&self.repeat); }
        s += self.wave.pop_front().unwrap_or(0) as f32;
        // Se nessuno lo prende, si tiene al massimo un secondo.
        if self.out.len() < RATE as usize { self.out.push(s.clamp(-32768.0, 32767.0) as i16); }
        self.done += 1;
        irq
    }
}
