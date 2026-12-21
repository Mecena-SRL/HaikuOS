//! SoundFont 2 (`.sf2`): lettura del RIFF `sfbk`, dei campioni a 16 bit e della
//! gerarchia preset → strumento → zone. Ogni zona diventa una `synth::Sample` pronta per
//! il campionatore: estensione di tastiera e d'intensità, nota radice, accordatura,
//! attenuazione, panorama, loop e inviluppo di volume (attacco, decadimento, sostegno,
//! rilascio). I generatori di preset si sommano a quelli di strumento come da specifica;
//! modulatori e filtri non sono letti.
use super::synth::{Adsr, Sample};
use crate::{Error, Pcm, Result};
use alloc::{string::String, sync::Arc, vec, vec::Vec};

/// Un suono del banco: nome, banco e programma (come il MIDI), zone.
#[derive(Clone)]
pub struct Preset {
    pub name: String,
    pub bank: u16,
    pub program: u16,
    pub zones: Vec<Sample>,
}

fn u16_at(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}
fn u32_at(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}
fn name(b: &[u8]) -> String {
    let n = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..n]).trim().into()
}

/// Sotto-blocchi di un blocco RIFF (o di una LIST dopo il tipo): (etichetta, dati).
fn chunks(mut b: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut v = Vec::new();
    while b.len() >= 8 {
        let tag = [b[0], b[1], b[2], b[3]];
        let n = u32_at(b, 4) as usize;
        let end = (8 + n).min(b.len());
        v.push((tag, &b[8..end]));
        b = &b[(end + (n & 1)).min(b.len())..];
    }
    v
}

/// Generatori di una zona: valore per operatore (0..61), `None` se assente.
type Gens = [Option<i16>; 61];

const KEYS: usize = 43;
const VELS: usize = 44;

fn tc(v: i16) -> f32 {
    // timecent → secondi (-12000 ≈ 1 ms, il minimo della specifica)
    super::math::exp2(v.max(-12000) as f32 / 1200.0)
}

/// Zone con i loro generatori: la prima, se non chiude con `term`, è globale.
fn zones(bag: &[u8], gen: &[u8], from: usize, to: usize, term: usize) -> (Gens, Vec<Gens>) {
    let read = |k: usize| -> Gens {
        let mut g: Gens = [None; 61];
        let (a, b) = (u16_at(bag, k * 4) as usize, u16_at(bag, k * 4 + 4) as usize);
        for i in a..b.min(gen.len() / 4) {
            let op = u16_at(gen, i * 4) as usize;
            if op < 61 {
                g[op] = Some(u16_at(gen, i * 4 + 2) as i16);
            }
        }
        g
    };
    let mut global: Gens = [None; 61];
    let mut v = Vec::new();
    for k in from..to.min(bag.len() / 4 - 1) {
        let g = read(k);
        if g[term].is_none() {
            if k == from {
                global = g;
            }
            continue;
        }
        v.push(g);
    }
    (global, v)
}

fn range(g: &Gens, op: usize) -> (u8, u8) {
    g[op].map_or((0, 127), |v| ((v as u16 & 0xFF) as u8, (v as u16 >> 8) as u8))
}

/// Legge un banco SoundFont 2: tutti i preset, ordinati per banco e programma.
pub fn load(b: &[u8]) -> Result<Vec<Preset>> {
    if b.len() < 12 || &b[..4] != b"RIFF" || &b[8..12] != b"sfbk" {
        return Err(Error::Format);
    }
    let (mut smpl, mut pd) = (&[][..], Vec::new());
    for (tag, d) in chunks(&b[12..]) {
        if &tag == b"LIST" && d.len() >= 4 {
            for (t, c) in chunks(&d[4..]) {
                match &d[..4] {
                    b"sdta" if &t == b"smpl" => smpl = c,
                    b"pdta" => pd.push((t, c)),
                    _ => {}
                }
            }
        }
    }
    let get = |t: &[u8; 4]| pd.iter().find(|x| &x.0 == t).map(|x| x.1).ok_or(Error::Corrupt);
    let (phdr, pbag, pgen, inst, ibag, igen, shdr) = (get(b"phdr")?, get(b"pbag")?, get(b"pgen")?, get(b"inst")?, get(b"ibag")?, get(b"igen")?, get(b"shdr")?);
    let frames = smpl.len() / 2;
    let nsh = shdr.len() / 46;
    let mut pcm: Vec<Option<Arc<Pcm>>> = vec![None; nsh];
    let mut out = Vec::new();
    let np = phdr.len() / 38;
    for p in 0..np.saturating_sub(1) {
        let h = &phdr[p * 38..];
        let (pb0, pb1) = (u16_at(h, 24) as usize, u16_at(&phdr[(p + 1) * 38..], 24) as usize);
        let (pglob, pz) = zones(pbag, pgen, pb0, pb1, 41);
        let mut zs = Vec::new();
        for pzg in &pz {
            let i = pzg[41].unwrap_or(0) as u16 as usize;
            if (i + 1) * 22 > inst.len() {
                continue;
            }
            let (ib0, ib1) = (u16_at(inst, i * 22 + 20) as usize, u16_at(inst, (i + 1) * 22 + 20) as usize);
            let (iglob, iz) = zones(ibag, igen, ib0, if (i + 2) * 22 <= inst.len() { ib1 } else { ib0 }, 53);
            for izg in &iz {
                // strumento: locale sopra globale; preset: globale più locale (sommati)
                let ig = |op: usize| izg[op].or(iglob[op]);
                let pg = |op: usize| pzg[op].or(pglob[op]).unwrap_or(0) as i32;
                let (pk, pv) = (range(&if pzg[KEYS].is_some() { *pzg } else { pglob }, KEYS), range(&if pzg[VELS].is_some() { *pzg } else { pglob }, VELS));
                let (ik, iv) = (range(&if izg[KEYS].is_some() { *izg } else { iglob }, KEYS), range(&if izg[VELS].is_some() { *izg } else { iglob }, VELS));
                let (lo, hi, vlo, vhi) = (ik.0.max(pk.0), ik.1.min(pk.1), iv.0.max(pv.0), iv.1.min(pv.1));
                let si = ig(53).unwrap_or(0) as u16 as usize;
                if lo > hi || vlo > vhi || si + 1 >= nsh.max(1) {
                    continue;
                }
                let sh = &shdr[si * 46..];
                let off = |a: usize, c: usize| ig(a).unwrap_or(0) as i64 + ig(c).unwrap_or(0) as i64 * 32768;
                let start = (u32_at(sh, 20) as i64 + off(0, 4)).clamp(0, frames as i64) as usize;
                let end = (u32_at(sh, 24) as i64 + off(1, 12)).clamp(start as i64, frames as i64) as usize;
                let (ls, le) = (u32_at(sh, 28) as i64 + off(2, 45), u32_at(sh, 32) as i64 + off(3, 50));
                let rate = u32_at(sh, 36).clamp(400, 192_000);
                if end <= start {
                    continue;
                }
                let data = pcm[si].get_or_insert_with(|| Arc::new(Pcm { rate, channels: 1, data: (start..end).map(|k| u16_at(smpl, k * 2) as i16).collect() })).clone();
                let root = ig(58).map_or(sh[40], |r| r as u8).min(127);
                let mut s = Sample::new(data, root);
                (s.lo, s.hi, s.vlo, s.vhi) = (lo, hi, vlo, vhi);
                let cents = (ig(51).unwrap_or(0) as i32 + pg(51)) * 100 + ig(52).unwrap_or(0) as i32 + pg(52) + sh[41] as i8 as i32;
                s.tune = cents as f32 / 100.0;
                // attenuazione in centibel (con il fattore 0,4 dei lettori più diffusi)
                let att = (ig(48).unwrap_or(0) as i32 + pg(48)).clamp(0, 1440) as f32;
                s.gain = super::math::db(-att * 0.04);
                s.pan = ((ig(17).unwrap_or(0) as i32 + pg(17)) as f32 / 500.0).clamp(-1.0, 1.0);
                let mode = ig(54).unwrap_or(0) & 3;
                if mode == 1 || mode == 3 {
                    let (a, b) = ((ls - start as i64).max(0) as u64, (le - start as i64).max(0) as u64);
                    if b > a + 1 && b as usize <= end - start {
                        s.looped = Some((a, b));
                    }
                }
                let env = |op: usize| tc((ig(op).unwrap_or(-12000) as i32 + pg(op)).clamp(-12000, 8000) as i16);
                let sus = (ig(37).unwrap_or(0) as i32 + pg(37)).clamp(0, 1440) as f32;
                s.adsr = Adsr { a: env(34), d: env(36) + env(35), s: super::math::db(-sus / 10.0), r: env(38).max(0.01) };
                zs.push(s);
            }
        }
        out.push(Preset { name: name(&h[..20]), bank: u16_at(h, 22), program: u16_at(h, 20), zones: zs });
    }
    out.sort_by_key(|p| (p.bank, p.program));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::synth::{sampler, Instrument};

    const TINY: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/tiny.sf2"));

    #[test]
    fn reads_presets_zones_loops_and_envelopes() {
        let p = load(TINY).unwrap();
        assert_eq!(p.len(), 2);
        assert_eq!((p[0].name.as_str(), p[0].program, p[1].name.as_str(), p[1].program), ("Tono", 0, "Acuto", 1));
        let z = &p[0].zones;
        assert_eq!(z.len(), 2);
        assert_eq!((z[0].lo, z[0].hi, z[0].root, z[1].lo, z[1].root), (0, 63, 57, 64, 69));
        assert_eq!(z[0].looped, Some((1000, 2000)));
        assert!(z[1].looped.is_none());
        assert_eq!(z[0].pcm.rate, 22050);
        assert_eq!(z[0].pcm.data.len(), 4410);
        // inviluppo: attacco 10 ms, sostegno -6 dB, rilascio globale 0,5 s
        assert!((z[0].adsr.a - 0.01).abs() < 0.001 && (z[0].adsr.s - 0.501).abs() < 0.01 && (z[0].adsr.r - 0.5).abs() < 0.01);
        assert!((z[1].tune - 0.1).abs() < 1e-4 && (z[1].pan - 0.5).abs() < 1e-4 && z[1].gain < 1.0);
        // preset con estensione propria: le zone sono intersecate
        assert!(p[1].zones.iter().all(|z| z.lo >= 70) && p[1].zones.len() == 1);
        // suona
        let mut s = sampler(22050.0, p[0].zones.clone(), 4);
        s.note_on(57, 100);
        let (mut l, mut r) = (vec![0.0; 22050], vec![0.0; 22050]);
        s.render(&mut l, &mut r);
        assert!(l[10000..].iter().any(|x| x.abs() > 0.1), "il loop tiene la nota");
        assert!(load(b"RIFF\0\0\0\0WAVE").is_err());
        assert!(load(&TINY[..300]).is_err());
    }
}
