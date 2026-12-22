//! File MIDI (`.mid`): letti in una lista di messaggi già a tempo, e suonati dal sintetizzatore al
//! fotogramma esatto.

use alloc::vec::Vec;

use crate::engine::Play;
use crate::midi::Msg;
use crate::synth::{Synth, DRUMS, RATE};

/// Un brano: messaggi in ordine, col fotogramma (a `synth::RATE`) in cui partono, e quanto dura.
#[derive(Clone, Debug, Default)]
pub struct Song {
    pub events: Vec<(u64, Msg)>,
    pub len: u64,
}

/// Numero a lunghezza variabile: sette bit per byte, al massimo quattro.
fn var(b: &mut &[u8]) -> Option<u32> {
    let mut v = 0;
    for _ in 0..4 {
        let (&x, rest) = b.split_first()?;
        *b = rest;
        v = v << 7 | (x & 127) as u32;
        if x < 128 {
            return Some(v);
        }
    }
    None
}

fn take<'a>(b: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
    let (a, rest) = b.split_at_checked(n)?;
    *b = rest;
    Some(a)
}

/// Un pezzo del file: nome e contenuto. Una lunghezza sbagliata in fondo: si legge quel che c'è.
fn chunk<'a>(b: &mut &'a [u8]) -> Option<(&'a [u8], &'a [u8])> {
    let (id, n) = take(b, 8)?.split_at(4);
    let n = u32::from_be_bytes([n[0], n[1], n[2], n[3]]) as usize;
    Some((id, take(b, n.min(b.len()))?))
}

enum Event {
    Say(Msg),
    /// Microsecondi per quarto.
    Tempo(u32),
    End,
}

/// Gli eventi di una traccia, col loro tick. Una traccia rotta vale fin dove si legge.
fn track(mut b: &[u8], out: &mut Vec<(u64, Event)>) {
    let (mut tick, mut status) = (0u64, 0u8);
    let mut next = || -> Option<bool> {
        tick += var(&mut b)? as u64;
        // Senza un byte di stato vale quello di prima.
        if *b.first()? >= 128 {
            status = take(&mut b, 1)?[0];
        }
        match status {
            0x80..=0xEF => {
                let d = take(&mut b, if matches!(status >> 4, 12 | 13) { 1 } else { 2 })?;
                out.push((tick, Event::Say(Msg::new(&[&[status], d].concat()))));
            }
            0xF0 | 0xF7 => {
                let n = var(&mut b)? as usize;
                take(&mut b, n)?;
            }
            0xFF => {
                let kind = take(&mut b, 1)?[0];
                let n = var(&mut b)? as usize;
                let d = take(&mut b, n)?;
                match (kind, d) {
                    (0x51, &[a, b, c]) => out.push((tick, Event::Tempo((a as u32) << 16 | (b as u32) << 8 | c as u32))),
                    (0x2F, _) => {
                        out.push((tick, Event::End));
                        return None;
                    }
                    _ => {}
                }
            }
            _ => return None,
        }
        Some(true)
    };
    while next().is_some() {}
}

impl Song {
    /// Formati 0, 1 e 2 (le tracce del 2 suonano insieme). `None`: non è un file MIDI.
    pub fn parse(mut b: &[u8]) -> Option<Song> {
        let u16_at = |h: &[u8], i: usize| u16::from_be_bytes([h[i], h[i + 1]]);
        let (b"MThd", head) = chunk(&mut b)? else { return None };
        if head.len() < 6 {
            return None;
        }
        let div = u16_at(head, 4);
        let mut all = Vec::new();
        while let Some((id, body)) = chunk(&mut b) {
            if id == b"MTrk" {
                track(body, &mut all);
            }
        }
        // Stesso istante: resta l'ordine delle tracce.
        all.sort_by_key(|e| e.0);
        // Un tick in nanosecondi: `num / den`. Con la divisione a fotogrammi (SMPTE) il tempo non conta.
        let (mut num, den) = match div {
            0x8000.. => (1_000_000_000, (256 - (div >> 8) as u64) * (div & 255).max(1) as u64),
            _ => (500_000_000, div.max(1) as u64),
        };
        let (mut from, mut ns) = (0, 0u128);
        let mut song = Song::default();
        for (tick, e) in all {
            ns += (tick - from) as u128 * num as u128 / den as u128;
            from = tick;
            song.len = (ns * RATE as u128 / 1_000_000_000) as u64;
            match e {
                Event::Say(m) => song.events.push((song.len, m)),
                Event::Tempo(us) if div < 0x8000 => num = us as u64 * 1000,
                _ => {}
            }
        }
        Some(song)
    }

    /// I suoni che servono (`Synth::add`): si preparano prima di partire.
    pub fn sounds(&self) -> Vec<u16> {
        let mut prog = [0u16; 16];
        prog[9] = DRUMS;
        let mut v = Vec::new();
        for (_, m) in &self.events {
            let c = (m.b[0] & 15) as usize;
            match m.b[0] >> 4 {
                12 => prog[c] = prog[c] & DRUMS | (m.b[1] & 127) as u16,
                9 if m.b[2] > 0 && !v.contains(&prog[c]) => v.push(prog[c]),
                _ => {}
            }
        }
        v
    }
}

/// Un brano che suona nel motore, col suo sintetizzatore.
pub struct Player {
    pub synth: Synth,
    song: Song,
    next: usize,
    at: u64,
    run: bool,
}

impl Player {
    pub fn new(song: Song) -> Player {
        Player { synth: Synth::new(), song, next: 0, at: 0, run: false }
    }

    pub fn run(&mut self, on: bool) {
        self.run = on;
        if !on {
            self.hush();
        }
    }

    fn hush(&mut self) {
        (0..16).for_each(|c| self.synth.midi(Msg::hush(c)));
    }

    /// Fotogrammi suonati e durata.
    pub fn at(&self) -> (u64, u64) {
        (self.at, self.song.len)
    }

    /// Finito: anche l'ultima nota si è spenta.
    pub fn done(&self) -> bool {
        self.next == self.song.events.len() && self.at >= self.song.len && self.synth.playing() == 0
    }

    /// Salta a un punto: strumenti, volumi e pedali tornano com'erano lì.
    pub fn seek(&mut self, to: u64) {
        self.synth.midi(Msg::new(&[0xFF]));
        self.next = self.song.events.partition_point(|e| e.0 < to);
        self.at = to.min(self.song.len);
        for (_, m) in self.song.events[..self.next].iter().filter(|e| e.1.b[0] >= 0xB0) {
            self.synth.midi(*m);
        }
    }
}

impl Play for Player {
    fn play(&mut self, out: &mut [i32], ch: usize) -> bool {
        let mut rest = out;
        while !rest.is_empty() {
            let mut n = rest.len() / ch;
            if self.run {
                while let Some(&(_, m)) = self.song.events.get(self.next).filter(|e| e.0 <= self.at) {
                    self.synth.midi(m);
                    self.next += 1;
                }
                if let Some(e) = self.song.events.get(self.next) {
                    n = n.min((e.0 - self.at) as usize);
                }
                self.at += n as u64;
            }
            let (now, next) = rest.split_at_mut(n * ch);
            self.synth.play(now, ch);
            rest = next;
        }
        true
    }

    fn midi(&mut self, m: Msg) {
        self.synth.midi(m);
    }
}
