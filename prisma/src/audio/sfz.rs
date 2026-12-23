//! SFZ: strumenti a campioni descritti in testo. Intestazioni `<control>`, `<global>`,
//! `<master>`, `<group>`, `<region>` con ereditarietà; opcode letti: `sample`, `key`,
//! `lokey`/`hikey`, `pitch_keycenter`, `lovel`/`hivel`, `tune`, `transpose`, `volume`,
//! `pan`, `loop_mode`, `loop_start`/`loop_end`, `ampeg_attack/decay/sustain/release`,
//! `seq_length`/`seq_position` (round robin), `pitch_random`, `amp_random`, il filtro `lpf_1p`
//! (`cutoff`, `fil_veltrack`, `fil_random`), `default_path`. Le note si scrivono anche
//! per nome (`c4` = 60). I file audio li carica chi chiama (`load`): il percorso è
//! relativo al file `.sfz`.
use super::synth::{Adsr, Sample};
use crate::{Error, Pcm, Result};
use alloc::{collections::BTreeMap, string::String, sync::Arc, vec::Vec};

/// Nota da numero o nome (`c4`, `f#3`, `eb2`; Do4 = 60 come nell'SFZ).
pub fn note(s: &str) -> Option<u8> {
    if let Ok(n) = s.parse::<i32>() {
        return Some(n.clamp(0, 127) as u8);
    }
    let b = s.to_ascii_lowercase();
    let b = b.as_bytes();
    let base = [9, 11, 0, 2, 4, 5, 7][(*b.first()? as char).to_digit(36)?.checked_sub(10)? as usize % 7];
    let (acc, rest) = match b.get(1) {
        Some(b'#') => (1, &s[2..]),
        Some(b'b') if b.len() > 2 => (-1, &s[2..]),
        _ => (0, &s[1..]),
    };
    let oct: i32 = rest.parse().ok()?;
    Some((base + acc + (oct + 1) * 12).clamp(0, 127) as u8)
}

/// Coppie `opcode=valore` di una riga di testo (il valore di `sample` può avere spazi).
fn opcodes(text: &str) -> Vec<(String, String)> {
    let mut v = Vec::new();
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut i = 0;
    while i < words.len() {
        if let Some((k, val)) = words[i].split_once('=') {
            let mut val = String::from(val);
            // continua finché la parola dopo non è un altro opcode
            while i + 1 < words.len() && !words[i + 1].contains('=') && !words[i + 1].starts_with('<') {
                i += 1;
                val.push(' ');
                val.push_str(words[i]);
            }
            v.push((k.into(), val));
        }
        i += 1;
    }
    v
}

/// Legge un SFZ; `load(percorso)` restituisce l'audio di un campione.
pub fn parse(text: &str, load: &mut dyn FnMut(&str) -> Option<Pcm>) -> Result<Vec<Sample>> {
    let mut cache: BTreeMap<String, Option<Arc<Pcm>>> = BTreeMap::new();
    let v: Vec<Sample> = zones(text)?.into_iter().filter_map(|(mut s, path)| {
        s.fill(cache.entry(path).or_insert_with_key(|p| load(p).map(Arc::new)).clone()?);
        Some(s)
    }).collect();
    if v.is_empty() { Err(Error::Format) } else { Ok(v) }
}

/// Le zone di un SFZ ancora senza audio (`Sample::fill`), ognuna col percorso del suo campione:
/// di uno strumento grande si legge solo ciò che un brano suona.
pub fn zones(text: &str) -> Result<Vec<(Sample, String)>> {
    // livelli: 0 control, 1 global, 2 master, 3 group, 4 region
    let mut lv: [BTreeMap<String, String>; 5] = Default::default();
    let mut cur = usize::MAX;
    let mut regions: Vec<BTreeMap<String, String>> = Vec::new();
    let flush = |lv: &[BTreeMap<String, String>; 5], cur: usize, out: &mut Vec<BTreeMap<String, String>>| {
        if cur == 4 {
            let mut m = BTreeMap::new();
            for l in lv.iter().skip(1) {
                m.extend(l.iter().map(|(k, v)| (k.clone(), v.clone())));
            }
            out.push(m);
        }
    };
    for line in text.lines() {
        let line = line.split("//").next().unwrap_or("");
        let mut rest = line;
        while !rest.trim().is_empty() {
            let r = rest.trim_start();
            if let Some(h) = r.strip_prefix('<') {
                let (tag, after) = h.split_once('>').ok_or(Error::Corrupt)?;
                flush(&lv, cur, &mut regions);
                cur = match tag.trim() {
                    "control" => 0,
                    "global" => 1,
                    "master" => 2,
                    "group" => 3,
                    "region" => 4,
                    _ => usize::MAX,
                };
                if cur < 5 {
                    lv.iter_mut().skip(cur).for_each(BTreeMap::clear);
                }
                rest = after;
            } else {
                let end = r.find('<').unwrap_or(r.len());
                if cur < 5 {
                    for (k, v) in opcodes(&r[..end]) {
                        lv[cur].insert(k, v);
                    }
                }
                rest = &r[end..];
            }
        }
    }
    flush(&lv, cur, &mut regions);
    let dir = lv[0].get("default_path").map(|s| s.replace('\\', "/")).unwrap_or_default();
    let none = Arc::new(Pcm { rate: 48_000, channels: 2, data: Vec::new() });
    let mut out = Vec::new();
    for m in regions {
        let Some(path) = m.get("sample") else { continue };
        let path = alloc::format!("{dir}{}", path.replace('\\', "/"));
        let f = |k: &str, d: f32| m.get(k).and_then(|v| v.parse::<f32>().ok()).unwrap_or(d);
        let n = |k: &str| m.get(k).and_then(|v| note(v));
        let key = n("key");
        let root = n("pitch_keycenter").or(key).unwrap_or(60);
        let mut s = Sample::new(none.clone(), root);
        (s.lo, s.hi) = (n("lokey").or(key).unwrap_or(0), n("hikey").or(key).unwrap_or(127));
        (s.vlo, s.vhi) = (f("lovel", 0.0).clamp(0.0, 127.0) as u8, f("hivel", 127.0).clamp(0.0, 127.0) as u8);
        s.tune = f("tune", 0.0) / 100.0 - f("transpose", 0.0);
        s.gain = super::math::db(f("volume", 0.0).clamp(-144.0, 12.0));
        s.pan = (f("pan", 0.0) / 100.0).clamp(-1.0, 1.0);
        let len = f("seq_length", 1.0).clamp(1.0, 64.0) as u8;
        if len > 1 {
            s.seq = (f("seq_position", 1.0).clamp(1.0, len as f32) as u8, len);
        }
        let mode = m.get("loop_mode").or(m.get("loopmode")).map_or("no_loop", |s| s.as_str());
        if mode == "loop_continuous" || mode == "loop_sustain" {
            // Senza fine il giro arriva in fondo al campione: la mette `fill`.
            let at = |k: &str, old: &str| m.get(k).or(m.get(old)).and_then(|v| v.parse::<u64>().ok());
            s.looped = Some((at("loop_start", "loopstart").unwrap_or(0), at("loop_end", "loopend").map_or(u64::MAX, |b| b.saturating_add(1))));
        }
        let one_shot = mode == "one_shot";
        s.adsr = Adsr { a: f("ampeg_attack", 0.001).max(0.0005), d: f("ampeg_decay", 0.1).max(0.001), s: (f("ampeg_sustain", 100.0) / 100.0).clamp(0.0, 1.0), r: if one_shot { 30.0 } else { f("ampeg_release", 0.05).max(0.005) } };
        s.random = [f("pitch_random", 0.0) / 100.0, f("amp_random", 0.0), f("fil_random", 0.0) / 1200.0];
        if m.get("fil_type").is_some_and(|t| t == "lpf_1p") {
            s.dark = (f("cutoff", 0.0).max(0.0), f("fil_veltrack", 0.0) / 1200.0);
        }
        out.push((s, path));
    }
    if out.is_empty() {
        return Err(Error::Format);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::audio::synth::{sampler, Instrument};

    fn dir() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/sfz")
    }

    #[test]
    fn note_names() {
        assert_eq!((note("c4"), note("a4"), note("C#3"), note("eb2"), note("61"), note("x")), (Some(60), Some(69), Some(49), Some(39), Some(61), None));
    }

    #[test]
    fn reads_groups_layers_round_robin_and_loops() {
        let text = std::fs::read_to_string(dir().join("tiny.sfz")).unwrap();
        let mut asked = Vec::new();
        let z = parse(&text, &mut |p| {
            asked.push(String::from(p));
            crate::audio::decode(&std::fs::read(dir().join(p)).ok()?).ok()
        })
        .unwrap();
        assert_eq!(asked, ["./low.wav", "./high.wav"], "ogni file si carica una volta");
        assert_eq!(z.len(), 4);
        assert_eq!((z[0].lo, z[0].hi, z[0].root, z[0].vhi, z[0].seq), (36, 59, 57, 64, (1, 2)));
        assert_eq!((z[1].seq, z[1].tune), ((2, 2), -0.1));
        assert_eq!((z[2].vlo, z[2].pan), (65, -0.5));
        assert!((z[2].gain - 0.501).abs() < 0.01);
        assert_eq!((z[3].lo, z[3].hi, z[3].root, z[3].looped), (60, 60, 69, Some((100, 1101))));
        assert!((z[3].adsr.s - 0.5).abs() < 1e-6 && (z[0].adsr.r - 0.3).abs() < 1e-6);
        // il giro alterna le due zone piano, il forte prende la terza
        let mut s = sampler(22050.0, z, 4);
        let mut hit = |v: u8| {
            let (mut l, mut r) = (std::vec![0.0; 512], std::vec![0.0; 512]);
            s.note_on(57, v);
            s.render(&mut l, &mut r);
            s.all_off();
            let (mut a, mut b) = (std::vec![0.0; 512], std::vec![0.0; 512]);
            for _ in 0..100 {
                s.render(&mut a, &mut b);
            }
            (l, r)
        };
        let (a, _) = hit(40);
        let (b, _) = hit(40);
        let (_, loud_r) = hit(120);
        assert!(a.iter().zip(&b).any(|(x, y)| (x - y).abs() > 1e-4), "round robin");
        assert!(loud_r.iter().any(|x| x.abs() > 0.01));
        assert!(parse("<region> sample=nope.wav", &mut |_| None).is_err());
    }

    /// Lo stesso tasto due volte non dà due suoni uguali, piano è più scuro di forte, e un brano rifatto è identico.
    #[test]
    fn every_hit_is_a_little_different() {
        let noise = || Some(Pcm { rate: 48_000, channels: 1, data: std::iter::successors(Some(1u32), |x| Some(x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223))).take(9_600).map(|x| (x >> 16) as i16 / 4).collect() });
        let text = "<region> sample=a key=60 pitch_random=20 amp_random=1 fil_type=lpf_1p cutoff=800 fil_veltrack=4800 fil_random=200";
        let play = |v: u8| {
            let mut s = sampler(48_000.0, parse(text, &mut |_| noise()).unwrap(), 4);
            [0; 2].map(|_| {
                let (mut l, mut r) = (std::vec![0.0f32; 4_800], std::vec![0.0; 4_800]);
                s.note_on(60, v);
                s.render(&mut l, &mut r);
                s.all_off();
                s.render(&mut [0.0; 4_800], &mut r);
                l
            })
        };
        let ([a, b], [c, _], [loud, _]) = (play(40), play(40), play(127));
        assert!(a == c && a != b);
        // Quanto è chiaro: la differenza fra un campione e il prossimo, sul volume.
        let edge = |x: &[f32]| x.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum::<f32>() / x.iter().map(|x| x * x).sum::<f32>();
        assert!(edge(&loud) > 3.0 * edge(&a), "{} {}", edge(&loud), edge(&a));
    }
}
