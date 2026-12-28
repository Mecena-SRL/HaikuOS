//! Le note del brano in un file MIDI, che ogni altro programma sa aprire, e un file MIDI che diventa un brano.
use super::{gen, plugin, sound::{Patch, Voice, PATCHES}, Body, Kind, Marker, Note, Region, Song, Track, MAX_BARS, TPQ};
use alloc::{string::String, vec, vec::Vec};
use haudio::smf;

/// Il suono General MIDI di ognuno dei `PATCHES`, nel loro ordine; per una batteria è il kit.
static GM: [u8; PATCHES.len()] = [
    0, 0, 1, 4, 4, 17, 16, 18, 19, 38, 81, 89, 62, 84, 50, 25, 24, 27, 29, 30, 26, 33, 36, 34, 33, 39, 48, 48, 42, 45, 46, 73, 71, 61, 57, 60, 66,
    0, 40, 24, 25, 26, 0, 0, 0, 52, 53, 54, 0, 0, 0, 0,
];
/// Per i suoni General MIDI che non abbiamo: il nostro (indice in `PATCHES`) più vicino a ogni famiglia di otto.
const FAMIGLIE: [u8; 16] = [0, 3, 5, 17, 21, 26, 26, 33, 36, 31, 10, 11, 11, 15, 13, 11];

const TITOLO: u8 = 3;
const SEZIONE: u8 = 6;
const TEMPO: u8 = 0x51;
const MISURA: u8 = 0x58;
const TONO: u8 = 0x59;

fn batteria(p: &Patch) -> bool {
    matches!(p.voice, Voice::Drums(_) | Voice::Kit)
}
fn suono(gm: u8, tamburi: bool) -> u16 {
    let uguale = |(p, g): (&Patch, &u8)| *g == gm && batteria(p) == tamburi && !matches!(p.voice, Voice::Audio);
    let vicino = if tamburi { 37 } else { FAMIGLIE[gm as usize / 8 % 16] };
    PATCHES.iter().zip(&GM).position(uguale).unwrap_or(vicino as usize) as u16
}

/// Le parole nel file: quelle di una volta erano Latin-1; un alfabeto che non si riconosce non si mostra.
fn parole(b: &[u8]) -> String {
    let latine = || if b.iter().any(|x| (0x80..0xC0).contains(x)) { String::new() } else { b.iter().map(|&x| x as char).collect() };
    let s = core::str::from_utf8(b).map_or_else(|_| latine(), String::from);
    s.trim_matches(|c: char| c.is_whitespace() || c.is_control()).into()
}

/// Un numero scritto sette bit per volta.
fn var(v: u32, o: &mut Vec<u8>) {
    o.extend((1..4).rev().filter(|k| v >> (7 * k) > 0).map(|k| (v >> (7 * k)) as u8 | 128));
    o.push(v as u8 & 127);
}
fn notizia(kind: u8, d: &[u8]) -> Vec<u8> {
    let mut v = vec![0xFF, kind];
    var(d.len() as u32, &mut v);
    v.extend(d);
    v
}
fn scrivi(mut v: Vec<(u32, Vec<u8>)>, o: &mut Vec<u8>) {
    // Nello stesso istante una nota finisce prima che la nuova cominci.
    v.sort_by_key(|e| (e.0, e.1[0] >> 4 == 9));
    o.extend(b"MTrk\0\0\0\0");
    let (da, mut ora) = (o.len(), 0);
    for (t, e) in v {
        var(t - ora, o);
        o.extend(e);
        ora = t;
    }
    o.extend([0, 0xFF, 0x2F, 0]);
    let n = (o.len() - da) as u32;
    o[da - 4..da].copy_from_slice(&n.to_be_bytes());
}

/// Le note di una traccia fra `da` e `a`, come le sente chi ascolta, dal tick `da`.
fn suonate(s: &Song, t: &Track, (da, a): (u32, u32)) -> Vec<Note> {
    let di = |r| plugin::midi(&t.fxs, s, gen::notes(s, r)).into_iter().filter(|n| n.at < r.len).map(|n| (r.at + n.at, r.at + n.end().min(r.len), n));
    let v = t.regions.iter().flat_map(di).filter(|n| (da..a).contains(&n.0));
    let mut v: Vec<Note> = v.map(|(x, y, n)| Note { at: x - da, len: y.min(a) - x, ..n }).collect();
    // Lo stesso tasto non può essere premuto due volte: la nota di prima finisce dove ricomincia.
    v.sort_by_key(|n| (n.key, n.at));
    for i in 1..v.len() {
        if v[i].key == v[i - 1].key {
            v[i - 1].len = v[i - 1].len.min(v[i].at - v[i - 1].at);
        }
    }
    v.retain(|n| n.len > 0);
    v
}

impl Song {
    /// Le note da `parte.0` a `parte.1` (in tick) in un file MIDI: tempo, tonalità e sezioni, poi una traccia per
    /// strumento col suo nome.
    pub fn midi(&self, parte: (u32, u32)) -> Vec<u8> {
        let mut v = vec![
            (0, notizia(TITOLO, self.titolo.as_bytes())),
            (0, notizia(TEMPO, &(60_000_000 / self.bpm.max(1)).to_be_bytes()[1..])),
            (0, notizia(MISURA, &[self.sig.0, self.sig.1.trailing_zeros() as u8, 24, 8])),
            // Quanti diesis (o bemolli, sotto zero) ha la tonalità.
            (0, notizia(TONO, &[(((self.key as i32 + if self.minor { 3 } else { 0 }) * 7 + 5).rem_euclid(12) - 5) as u8, self.minor as u8])),
        ];
        let sezioni = self.markers.iter().map(|m| (m.at * self.bar(), m)).filter(|m| (parte.0..parte.1).contains(&m.0));
        v.extend(sezioni.map(|(at, m)| (at - parte.0, notizia(SEZIONE, m.name.as_bytes()))));
        let mut tracce = Vec::new();
        scrivi(v, &mut tracce);
        let (mut quante, mut canale) = (1u16, 0);
        for t in self.tracks.iter().filter(|t| !t.mute) {
            let note = suonate(self, t, parte);
            if note.is_empty() {
                continue;
            }
            // Il decimo canale è della batteria.
            let c = if batteria(t.patch()) { 9 } else { canale };
            if c != 9 {
                canale = (canale + 1 + (canale == 8) as u8) % 16;
            }
            let mut v = vec![(0, notizia(TITOLO, t.name.as_bytes())), (0, vec![0xC0 | c, GM[t.patch as usize % GM.len()]])];
            let pan = (64 + (t.pan as i32 * 63 + 25).div_euclid(50)) as u8;
            v.extend([(7, (t.vol as u32 * 127 / 100) as u8), (10, pan)].map(|(k, x)| (0, vec![0xB0 | c, k, x])));
            v.extend(note.iter().flat_map(|n| [(n.at, vec![0x90 | c, n.key, n.vel]), (n.end(), vec![0x80 | c, n.key, 0])]));
            scrivi(v, &mut tracce);
            quante += 1;
        }
        [b"MThd\0\0\0\x06\0\x01", &quante.to_be_bytes()[..], &(TPQ as u16).to_be_bytes(), &tracce].concat()
    }

    /// Un file MIDI come brano nuovo, coi nostri suoni al posto dei suoi. `None` se non ha note.
    pub fn da_midi(b: &[u8]) -> Option<Song> {
        let (div, tracce) = smf::tracks(b)?;
        if !(1..0x8000).contains(&div) {
            return None;
        }
        let mut s = Song::default();
        let tetto = MAX_BARS * 4 * TPQ;
        let tick = |t: u64| (t * TPQ as u64 / div as u64).min(tetto as u64) as u32;
        // Il brano ha un tempo, una misura e una tonalità sole: quelli con cui comincia.
        let mut detto = [false; 3];
        let mut primo = |k: usize| !core::mem::replace(&mut detto[k], true);
        let mut sezioni = Vec::new();
        for eventi in &tracce {
            let mut nome = String::new();
            // Di ogni canale: suono, volume, posto, pedale, note finite; e quelle ancora giù, vere se le tiene il pedale.
            let mut canali = vec![(0u8, 100u8, 64u8, false, Vec::<Note>::new()); 16];
            let mut giu: Vec<(usize, Note, bool)> = Vec::new();
            let fine = eventi.last().map_or(0, |e| tick(e.0));
            for &(t, stato, d) in eventi {
                let (at, c) = (tick(t), (stato & 15) as usize);
                let alza = |giu: &mut Vec<(usize, Note, bool)>, canali: &mut Vec<(u8, u8, u8, bool, Vec<Note>)>, i: usize| {
                    let (c, n, _) = giu.remove(i);
                    canali[c].4.push(Note { len: (at - n.at).max(1), ..n });
                };
                match (if stato < 128 { stato } else { stato & 0xF0 }, d) {
                    (TITOLO, d) if nome.is_empty() => nome = parole(d),
                    (SEZIONE, d) => sezioni.push((at, parole(d))),
                    (TEMPO, &[a, b, c]) if primo(0) => s.bpm = (60_000_000.0 / u32::from_be_bytes([0, a, b, c]).max(1) as f32 + 0.5).clamp(30.0, 300.0) as u32,
                    (MISURA, &[n, p, ..]) if primo(1) => {
                        // Due metà sono quattro quarti; il resto che non sappiamo battere va a quattro.
                        let sig = if p == 1 { (n.saturating_mul(2), 4) } else { (n, 1u8.checked_shl(p as u32).unwrap_or(0)) };
                        s.sig = if (1..=12).contains(&sig.0) && matches!(sig.1, 4 | 8) { sig } else { (4, 4) };
                    }
                    (TONO, &[diesis, modo]) if primo(2) => {
                        s.minor = modo == 1;
                        s.key = (diesis as i8 as i32 * 7 + if s.minor { 9 } else { 0 }).rem_euclid(12) as u8;
                    }
                    (0x90, &[k, v]) if v > 0 && at < tetto => {
                        while let Some(i) = giu.iter().position(|g| (g.0, g.1.key) == (c, k)) {
                            alza(&mut giu, &mut canali, i);
                        }
                        giu.push((c, Note { at, len: 0, key: k & 127, vel: v & 127 }, false));
                    }
                    (0x80 | 0x90, &[k, _]) => {
                        if let Some(i) = giu.iter().position(|g| (g.0, g.1.key, g.2) == (c, k, false)) {
                            giu[i].2 = true;
                            if !canali[c].3 {
                                alza(&mut giu, &mut canali, i);
                            }
                        }
                    }
                    (0xC0, &[p]) if canali[c].4.is_empty() => canali[c].0 = p & 127,
                    (0xB0, &[7, v]) if canali[c].4.is_empty() => canali[c].1 = v & 127,
                    (0xB0, &[10, v]) if canali[c].4.is_empty() => canali[c].2 = v & 127,
                    (0xB0, &[64, v]) => {
                        canali[c].3 = v >= 64;
                        while let Some(i) = giu.iter().position(|g| v < 64 && g.0 == c && g.2) {
                            alza(&mut giu, &mut canali, i);
                        }
                    }
                    _ => {}
                }
            }
            for (c, n, _) in giu {
                canali[c].4.push(Note { len: (fine - n.at).max(1), ..n });
            }
            let piene = canali.iter().filter(|c| !c.4.is_empty()).count();
            for (c, (gm, vol, pan, _, mut note)) in canali.into_iter().enumerate().filter(|c| !c.1 .4.is_empty()) {
                note.sort_by_key(|n| (n.at, n.key));
                let mut t = Track::new(Kind::Inst, suono(gm, c == 9));
                if piene == 1 && !nome.is_empty() {
                    t.name = nome.clone();
                }
                (t.vol, t.pan) = ((vol as u32 * 100).div_ceil(127) as u8, ((pan as i32 - 64) * 50 + 31).div_euclid(63) as i8);
                t.regions.push(Region::new(0, 1, &t.name, Body::Midi(note)));
                s.tracks.push(t);
            }
            if s.titolo.is_empty() && piene == 0 {
                s.titolo = nome;
            }
        }
        // Chi sta più forte sta a zero dB: gli altri programmi non hanno niente sopra.
        let forte = s.tracks.iter().map(|t| t.vol).max()?.max(80) as u32;
        s.tracks.iter_mut().for_each(|t| t.vol = (t.vol as u32 * 80 / forte) as u8);
        // Una regione per traccia, a battute intere.
        let bar = s.bar();
        for r in s.tracks.iter_mut().flat_map(|t| &mut t.regions) {
            let Body::Midi(note) = &mut r.body else { continue };
            r.at = note[0].at / bar * bar;
            note.iter_mut().for_each(|n| n.at -= r.at);
            r.len = note.iter().map(Note::end).max()?.next_multiple_of(bar);
        }
        sezioni.sort_by_key(|m: &(u32, String)| m.0);
        for (i, (at, name)) in sezioni.iter().enumerate() {
            let (da, a) = (at / bar, sezioni.get(i + 1).map_or(s.end(), |m| m.0) / bar);
            if a > da {
                s.markers.push(Marker { at: da, len: a - da, name: name.clone() });
            }
        }
        (!s.tracks.is_empty()).then_some(s)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{sound, vento};
    use super::*;

    #[test]
    fn le_note_vanno_e_tornano() {
        let mut s = vento::brano();
        s.titolo = "Vento di mare".into();
        let tutto = (0, s.end());
        let b = s.midi(tutto);
        let q = Song::da_midi(&b).unwrap();
        assert_eq!((q.bpm, q.key, q.minor, q.sig, &q.titolo, &q.markers), (s.bpm, s.key, s.minor, s.sig, &s.titolo, &s.markers));
        let con_note: Vec<&Track> = s.tracks.iter().filter(|t| !suonate(&s, t, tutto).is_empty()).collect();
        assert_eq!(q.tracks.len(), con_note.len());
        for (a, b) in con_note.iter().zip(&q.tracks) {
            let ordina = |mut v: Vec<Note>| {
                v.sort_by_key(|n| (n.at, n.key));
                v
            };
            assert_eq!((&a.name, a.vol, a.pan, GM[a.patch as usize]), (&b.name, b.vol, b.pan, GM[b.patch as usize]));
            assert_eq!(ordina(suonate(&s, a, tutto)), ordina(suonate(&q, b, tutto)));
            assert_eq!((b.regions[0].at % s.bar(), b.regions[0].len % s.bar()), (0, 0));
        }
        // Una sezione da sola comincia da zero e non porta con sé altro.
        let m = &s.markers[2];
        let q = Song::da_midi(&s.midi((m.at * s.bar(), (m.at + m.len) * s.bar()))).unwrap();
        assert_eq!((q.end(), &*q.markers[0].name, q.markers.len()), (m.len * s.bar(), &*m.name, 1));
        for (key, minor) in (0..12).flat_map(|k| [(k, false), (k, true)]) {
            let q = Song::da_midi(&Song { key, minor, ..s.clone() }.midi(tutto)).unwrap();
            assert_eq!((q.key, q.minor), (key, minor));
        }
        assert_eq!((GM[sound::patch("Violoncello") as usize], GM[sound::patch("Batteria Lo-fi") as usize], GM[sound::patch("Coro aah") as usize]), (42, 0, 52));
        assert_eq!(FAMIGLIE.map(|p| batteria(&PATCHES[p as usize])), [false; 16]);
    }

    #[test]
    fn un_file_di_altri() {
        // Una traccia sola con due canali, senza ripetere lo stato, forza zero per alzare, il pedale, due metà.
        let eventi: &[&[u8]] = &[
            &[0, 0xFF, 0x58, 4, 2, 1, 24, 8], &[0, 0xB9, 7, 127], &[0, 0xC0, 40], &[0, 0xB0, 64, 127], &[0, 0x90, 60, 100], &[48, 60, 0], &[0, 64, 90],
            &[0, 0x99, 36, 80], &[48, 0x90, 64, 0], &[0, 0xB0, 64, 0], &[0, 0x89, 36, 0], &[0, 0xFF, 0x2F, 0],
        ];
        let corpo = eventi.concat();
        let b = [b"MThd\0\0\0\x06\0\0\0\x01\0\x60MTrk\0\0\0", &[corpo.len() as u8][..], &corpo].concat();
        let s = Song::da_midi(&b).unwrap();
        let mezzo = TPQ / 2;
        let n = |at, len, key, vel| Note { at, len, key, vel };
        assert_eq!((s.sig, s.bpm, s.tracks.len()), ((4, 4), 120, 2));
        assert_eq!(s.tracks[0].regions[0].notes(), [n(0, 2 * mezzo, 60, 100), n(mezzo, mezzo, 64, 90)]);
        assert_eq!((s.tracks[1].regions[0].notes(), &*s.tracks[1].name), (&[n(mezzo, mezzo, 36, 80)][..], "Batteria Studio"));
        assert_eq!((s.tracks[0].vol, s.tracks[1].vol, parole(b"Perch\xE8 "), parole(b"\x89\xB9")), (63, 80, "Perchè".into(), "".into()));
        assert_eq!(s.tracks[0].patch().name, "Archi");
        // Rotto o tagliato: niente, o quel che si legge; mai un guaio.
        for i in 0..b.len() {
            let _ = Song::da_midi(&b[..i]);
            let mut c = b.clone();
            c[i] ^= 0xFF;
            let _ = Song::da_midi(&c);
        }
    }
}
