//! GarageBand (primo passo): sequencer a passi con 4 canali e sintesi a onda quadra.
//! Dati a dimensione fissa, senza heap. L'uscita è PCM i16: la piattaforma la riproduce.

use crate::input::{Keys, A, B, DOWN, LEFT, RIGHT, START, UP};

pub const STEPS: usize = 16;
pub const CHANNELS: usize = 4;

/// Pattern: `notes[passo][canale]`. 0 = silenzio, 1..=24 = nota (1 = Do4, 13 = Do5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pattern {
    pub notes: [[u8; CHANNELS]; STEPS],
}

impl Default for Pattern {
    fn default() -> Self {
        Self { notes: [[0; CHANNELS]; STEPS] }
    }
}

/// Frequenza in Hz di una nota (scala cromatica da Do4). 0 per il silenzio.
pub fn freq(note: u8) -> u32 {
    const F: [u32; 12] = [262, 277, 294, 311, 330, 349, 370, 392, 415, 440, 466, 494];
    if note == 0 || note > 24 {
        return 0;
    }
    let i = (note - 1) as usize;
    F[i % 12] << (i / 12)
}

/// Stato del sequencer: cursore di modifica, testina di riproduzione, play/stop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seq {
    pub pat: Pattern,
    pub cur_step: usize,
    pub cur_ch: usize,
    pub head: usize,
    pub playing: bool,
}

impl Default for Seq {
    fn default() -> Self {
        Self { pat: Pattern::default(), cur_step: 0, cur_ch: 0, head: 0, playing: false }
    }
}

impl Seq {
    /// Sposta il cursore di (dx, dy), senza uscire dalla griglia.
    pub fn move_cursor(&mut self, dx: i8, dy: i8) {
        self.cur_step = (self.cur_step as i32 + dx as i32).clamp(0, STEPS as i32 - 1) as usize;
        self.cur_ch = (self.cur_ch as i32 + dy as i32).clamp(0, CHANNELS as i32 - 1) as usize;
    }

    /// Mette o toglie una nota (Do4 di default) sotto il cursore.
    pub fn toggle_note(&mut self) {
        let n = &mut self.pat.notes[self.cur_step][self.cur_ch];
        *n = if *n == 0 { 1 } else { 0 };
    }

    /// Avanza la testina di un passo quando la riproduzione è attiva.
    pub fn advance(&mut self) {
        if self.playing {
            self.head = (self.head + 1) % STEPS;
        }
    }

    pub fn toggle_play(&mut self) {
        self.playing = !self.playing;
    }

    /// Tasti: frecce spostano il cursore, A mette/toglie la nota, START play/stop, B avanza la testina.
    pub fn on_keys(&mut self, k: &Keys) {
        if k.pressed(UP) { self.move_cursor(0, -1); }
        if k.pressed(DOWN) { self.move_cursor(0, 1); }
        if k.pressed(LEFT) { self.move_cursor(-1, 0); }
        if k.pressed(RIGHT) { self.move_cursor(1, 0); }
        if k.pressed(A) { self.toggle_note(); }
        if k.pressed(START) { self.toggle_play(); }
        if k.pressed(B) { self.advance(); }
    }
}

/// Riempie `out` con il mix dei canali. Ogni passo dura `step_len` campioni a `rate` Hz.
pub fn render(p: &Pattern, rate: u32, step_len: usize, out: &mut [i16]) {
    const AMP: i32 = 2000;
    for (i, s) in out.iter_mut().enumerate() {
        let step = (i / step_len.max(1)) % STEPS;
        let mut sum = 0i32;
        for &n in &p.notes[step] {
            let f = freq(n) as u64;
            if f != 0 && rate != 0 {
                // onda quadra: semiperiodo alternato
                let half = (i as u64 * f * 2 / rate as u64) % 2;
                sum += if half == 0 { AMP } else { -AMP };
            }
        }
        *s = sum.clamp(i16::MIN as i32, i16::MAX as i32) as i16;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_map_to_frequencies() {
        assert_eq!(freq(0), 0);
        assert_eq!(freq(1), 262);
        assert_eq!(freq(10), 440); // La4
        assert_eq!(freq(13), 524); // Do5
    }

    #[test]
    fn sequencer_edits_and_plays() {
        let mut s = Seq::default();
        s.move_cursor(-1, 9);
        assert_eq!((s.cur_step, s.cur_ch), (0, CHANNELS - 1));
        s.toggle_note();
        assert_eq!(s.pat.notes[0][CHANNELS - 1], 1);
        s.toggle_note();
        assert_eq!(s.pat.notes[0][CHANNELS - 1], 0);
        s.advance(); // fermo: la testina non si muove
        assert_eq!(s.head, 0);
        s.toggle_play();
        for _ in 0..STEPS + 1 {
            s.advance();
        }
        assert_eq!(s.head, 1); // giro completo, poi di nuovo al passo 1
    }

    #[test]
    fn keys_drive_sequencer() {
        let mut s = Seq::default();
        let mut k = Keys::default();
        k.set(RIGHT, true);
        s.on_keys(&k);
        k.end_frame();
        k.set(RIGHT, false);
        assert_eq!(s.cur_step, 1);
        k.set(A, true);
        s.on_keys(&k);
        assert_eq!(s.pat.notes[1][0], 1);
    }

    #[test]
    fn silence_and_notes() {
        let mut out = [1i16; 64];
        render(&Pattern::default(), 8000, 16, &mut out);
        assert!(out.iter().all(|&s| s == 0));
        let mut p = Pattern::default();
        p.notes[0][0] = 10;
        render(&p, 8000, 16, &mut out);
        assert!(out.iter().any(|&s| s != 0));
    }
}
