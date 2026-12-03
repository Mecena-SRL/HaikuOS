//! Kanade (奏): composizione musicale. Documento: il brano (tempo e note su una griglia
//! di sedicesimi). `render` lo suona con un sintetizzatore a onda triangolare; il risultato
//! va a un `audio::Sink` (vedi `audio::Feeder`) o in un WAV.
use crate::json::Value;
use crate::mcp::{int, text, State, Tool};
use alloc::{format, string::String, vec, vec::Vec};
use nagare::Pcm;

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
    pub fn ms(&self) -> u32 {
        let end = self.notes.iter().map(|n| n.at + n.len).max().unwrap_or(0) as u64;
        (end * 15_000 / self.bpm.max(1) as u64) as u32
    }

    /// Sintesi stereo: triangolo con attacco e rilascio brevi, note sommate e limitate.
    pub fn render(&self, rate: u32) -> Pcm {
        let st = self.step(rate);
        let end = self.notes.iter().map(|n| n.at + n.len).max().unwrap_or(0) as u64 * st;
        let mut mix = vec![0i32; end as usize];
        let ramp = rate as u64 / 200;
        for n in &self.notes {
            let (a, len) = (n.at as u64 * st, n.len as u64 * st);
            let inc = ((mhz(n.key) << 32) / (rate as u64 * 1000)) as u32;
            let mut ph = 0u32;
            for i in 0..len {
                let tri = ((ph >> 15) as i32 - 65536).abs() - 32768; // -32768..32768
                let env = (i.min(len - i).min(ramp) * 1024 / ramp.max(1)) as i32;
                mix[(a + i) as usize] += tri * n.vel as i32 / 512 * env / 1024;
                ph = ph.wrapping_add(inc);
            }
        }
        let data = mix.iter().flat_map(|&s| [s.clamp(-32767, 32767) as i16; 2]).collect();
        Pcm { rate, channels: 2, data }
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
                [at, len, key, vel] => song.notes.push(Note { at, len: len.max(1), key: key.min(127) as u8, vel: vel.clamp(1, 127) as u8 }),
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
    let n = Note { at: need("at")?.max(0) as u32, len: need("len")?.max(1) as u32, key: need("key")?.clamp(0, 127) as u8, vel: int(a, "vel").unwrap_or(100).clamp(1, 127) as u8 };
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
    let b = nagare::audio::encode(&s.song.render(44100), nagare::audio::Format::Wav).map_err(|e| format!("{e:?}"))?;
    if !(s.save)(out, &b) {
        return Err(format!("scrittura fallita / cannot write {out}"));
    }
    Ok(format!("{out}: {} ms, {} byte", s.song.ms(), b.len()))
}

/// Strumenti MCP di questa app.
pub fn tools() -> &'static [Tool] {
    &[
        Tool { name: "kanade_tempo", desc: "Imposta il tempo in battiti al minuto / Set tempo (bpm)", schema: r#"{"type":"object","properties":{"bpm":{"type":"integer"}},"required":["bpm"]}"#, run: tempo },
        Tool { name: "kanade_note", desc: "Aggiunge una nota: inizio e durata in sedicesimi, altezza MIDI, intensità / Add a note", schema: r#"{"type":"object","properties":{"at":{"type":"integer"},"len":{"type":"integer"},"key":{"type":"integer"},"vel":{"type":"integer"}},"required":["at","len","key"]}"#, run: note },
        Tool { name: "kanade_show", desc: "Mostra il brano / Show the song", schema: r#"{"type":"object","properties":{}}"#, run: show },
        Tool { name: "kanade_clear", desc: "Cancella tutte le note / Remove all notes", schema: r#"{"type":"object","properties":{}}"#, run: clear },
        Tool { name: "kanade_export", desc: "Suona il brano e lo salva in WAV / Render the song to WAV", schema: r#"{"type":"object","properties":{"out":{"type":"string"}},"required":["out"]}"#, run: export },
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
        let up = p.data[48000..96000].chunks(2).zip(p.data[48002..].chunks(2)).filter(|(a, b)| a[0] < 0 && b[0] >= 0).count();
        assert!((218..=222).contains(&up), "{up}");
        assert!(Song::from_text("1 2").is_err());
    }
}
