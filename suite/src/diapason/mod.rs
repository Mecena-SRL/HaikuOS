//! Diapason: composizione musicale. Documento: il brano (tempo e note su una griglia
//! di sedicesimi). `render` lo suona con un sintetizzatore a onda triangolare; il risultato
//! va a un `audio::Sink` (vedi `audio::Feeder`) o in un WAV.
use crate::json::Value;
use crate::mcp::{int, text, State, Tool};
use alloc::{format, string::String, vec, vec::Vec};
use prisma::Pcm;

/// Lunghezza massima del brano in sedicesimi (256 battute): tiene `render` e la
/// griglia entro limiti sensati qualunque cosa arrivi da file o da MCP.
pub const MAX_STEPS: u32 = 1 << 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Note {
    /// Inizio e durata in sedicesimi.
    pub at: u32,
    pub len: u32,
    /// Altezza MIDI (60 = Do centrale) e intensità 1..=127.
    pub key: u8,
    pub vel: u8,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Song {
    pub bpm: u32,
    pub notes: Vec<Note>,
}

impl Note {
    /// Nota con inizio, durata, altezza e intensità riportati nei limiti.
    pub fn new(at: i64, len: i64, key: i64, vel: i64) -> Note {
        let at = at.clamp(0, MAX_STEPS as i64 - 1);
        Note { at: at as u32, len: len.clamp(1, MAX_STEPS as i64 - at) as u32, key: key.clamp(0, 127) as u8, vel: vel.clamp(1, 127) as u8 }
    }
    pub fn end(&self) -> u32 {
        self.at + self.len
    }
}

impl Default for Song {
    fn default() -> Song {
        Song { bpm: 120, notes: Vec::new() }
    }
}

const NAMES: [&str; 12] = ["Do", "Do#", "Re", "Re#", "Mi", "Fa", "Fa#", "Sol", "Sol#", "La", "La#", "Si"];

/// Nome italiano della nota MIDI, con l'ottava (60 → "Do4").
pub fn name(key: u8) -> String {
    format!("{}{}", NAMES[key as usize % 12], key as i32 / 12 - 1)
}

/// Frequenza in millesimi di Hz (temperamento equabile, La4 = 440 Hz).
fn mhz(key: u8) -> u64 {
    const SEMI: [u64; 12] = [261_626, 277_183, 293_665, 311_127, 329_628, 349_228, 369_994, 391_995, 415_305, 440_000, 466_164, 493_883];
    let o = key as i32 / 12 - 5;
    let f = SEMI[key as usize % 12];
    if o >= 0 { f << o } else { f >> -o }
}

impl Song {
    /// Durata di un sedicesimo in fotogrammi.
    fn step(&self, rate: u32) -> u64 {
        rate as u64 * 15 / self.bpm.max(1) as u64
    }
    /// Fine dell'ultima nota, in sedicesimi.
    pub fn end(&self) -> u32 {
        self.notes.iter().map(Note::end).max().unwrap_or(0)
    }
    pub fn ms(&self) -> u32 {
        (self.end() as u64 * 15_000 / self.bpm.max(1) as u64) as u32
    }

    /// Sintesi mono (l'uscita audio duplica i canali): triangolo con attacco e
    /// rilascio brevi, note sommate e limitate.
    pub fn render(&self, rate: u32) -> Pcm {
        let st = self.step(rate);
        let mut mix = vec![0i16; (self.end() as u64 * st) as usize];
        let ramp = rate as u64 / 200;
        for n in &self.notes {
            let (a, len) = (n.at as u64 * st, n.len as u64 * st);
            let inc = ((mhz(n.key) << 32) / (rate as u64 * 1000)) as u32;
            let mut ph = 0u32;
            for i in 0..len {
                let tri = ((ph >> 15) as i32 - 65536).abs() - 32768; // -32768..32768
                let env = (i.min(len - i).min(ramp) * 1024 / ramp.max(1)) as i32;
                let m = &mut mix[(a + i) as usize];
                *m = (*m as i32 + tri * n.vel as i32 / 512 * env / 1024).clamp(-32767, 32767) as i16;
                ph = ph.wrapping_add(inc);
            }
        }
        Pcm { rate, channels: 1, data: mix }
    }

    /// `bpm N`, poi una riga per nota: inizio, durata, altezza, intensità.
    pub fn to_text(&self) -> String {
        let mut s = format!("bpm {}\n", self.bpm);
        for n in &self.notes {
            s += &format!("{} {} {} {}\n", n.at, n.len, n.key, n.vel);
        }
        s
    }
    pub fn from_text(s: &str) -> Result<Song, String> {
        let mut song = Song::default();
        for l in s.lines().filter(|l| !l.trim().is_empty()) {
            let v: Vec<u32> = l.trim_start_matches("bpm").split_whitespace().map(|x| x.parse().map_err(|_| format!("riga rotta / bad line: {l}"))).collect::<Result<_, _>>()?;
            match v[..] {
                [b] if l.starts_with("bpm") => song.bpm = b.clamp(20, 400),
                [at, len, key, vel] => song.notes.push(Note::new(at as i64, len as i64, key as i64, vel as i64)),
                _ => return Err(format!("riga rotta / bad line: {l}")),
            }
        }
        Ok(song)
    }
}

fn tempo(s: &mut State, a: &Value) -> Result<String, String> {
    s.song.bpm = int(a, "bpm").ok_or("manca 'bpm' / missing 'bpm'")?.clamp(20, 400) as u32;
    Ok(format!("{} bpm", s.song.bpm))
}

fn note(s: &mut State, a: &Value) -> Result<String, String> {
    let need = |k: &str| int(a, k).ok_or_else(|| format!("manca '{k}' / missing '{k}'"));
    let n = Note::new(need("at")?, need("len")?, need("key")?, int(a, "vel").unwrap_or(100));
    s.song.notes.push(n);
    s.song.notes.sort_by_key(|n| (n.at, n.key));
    Ok(format!("{} a {} per {} sedicesimi / added", name(n.key), n.at, n.len))
}

fn show(s: &mut State, _: &Value) -> Result<String, String> {
    let mut o = format!("{} bpm, {} note, {} ms\n", s.song.bpm, s.song.notes.len(), s.song.ms());
    for n in &s.song.notes {
        o += &format!("{}\t{}+{}\tvel {}\n", name(n.key), n.at, n.len, n.vel);
    }
    Ok(o)
}

fn clear(s: &mut State, _: &Value) -> Result<String, String> {
    s.song.notes.clear();
    Ok("brano vuoto / song cleared".into())
}

fn export(s: &mut State, a: &Value) -> Result<String, String> {
    let out = text(a, "out")?;
    let b = prisma::audio::encode(&s.song.render(44100), prisma::audio::Format::Wav).map_err(|e| format!("{e:?}"))?;
    if !(s.save)(out, &b) {
        return Err(format!("scrittura fallita / cannot write {out}"));
    }
    Ok(format!("{out}: {} ms, {} byte", s.song.ms(), b.len()))
}

/// Strumenti MCP di questa app.
pub fn tools() -> &'static [Tool] {
    &[
        Tool { name: "diapason_tempo", desc: "Imposta il tempo in battiti al minuto / Set tempo (bpm)", schema: r#"{"type":"object","properties":{"bpm":{"type":"integer"}},"required":["bpm"]}"#, run: tempo },
        Tool { name: "diapason_note", desc: "Aggiunge una nota: inizio e durata in sedicesimi, altezza MIDI, intensità / Add a note", schema: r#"{"type":"object","properties":{"at":{"type":"integer"},"len":{"type":"integer"},"key":{"type":"integer"},"vel":{"type":"integer"}},"required":["at","len","key"]}"#, run: note },
        Tool { name: "diapason_show", desc: "Mostra il brano / Show the song", schema: r#"{"type":"object","properties":{}}"#, run: show },
        Tool { name: "diapason_clear", desc: "Cancella tutte le note / Remove all notes", schema: r#"{"type":"object","properties":{}}"#, run: clear },
        Tool { name: "diapason_export", desc: "Suona il brano e lo salva in WAV / Render the song to WAV", schema: r#"{"type":"object","properties":{"out":{"type":"string"}},"required":["out"]}"#, run: export },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::parse;

    #[test]
    fn notes_text_and_render() {
        let mut s = State::default();
        note(&mut s, &parse(r#"{"at":4,"len":4,"key":69}"#).unwrap()).unwrap();
        note(&mut s, &parse(r#"{"at":0,"len":4,"key":60,"vel":80}"#).unwrap()).unwrap();
        assert_eq!(s.song.notes[0].key, 60);
        assert_eq!(s.song.ms(), 1000);
        assert_eq!(Song::from_text(&s.song.to_text()).unwrap(), s.song);
        assert_eq!(name(69), "La4");
        let p = s.song.render(48000);
        assert_eq!(p.frames(), 48000);
        // Il La a 440 Hz: ~440 passaggi per lo zero verso l'alto in mezzo secondo × 2.
        let up = p.data[24000..48000].windows(2).filter(|w| w[0] < 0 && w[1] >= 0).count();
        assert!((218..=222).contains(&up), "{up}");
        assert!(Song::from_text("1 2").is_err());
        // inizi e durate enormi restano nel brano massimo, senza overflow
        let big = Song::from_text("bpm 120\n4294967290 16 60 100\n").unwrap();
        assert_eq!(big.end(), MAX_STEPS);
        assert_eq!(big.render(8000).frames(), MAX_STEPS as usize * 1000);
    }
}
