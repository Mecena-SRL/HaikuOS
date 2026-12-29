//! Scrivere MXF OP1a (SMPTE ST 377-1) con video DNxHR a fotogramma (ST 2019-4), suono PCM a 24 bit e timecode:
//! quello che chiedono le consegne televisive e che aprono Resolve, Premiere e Avid. Sola scrittura.

use super::{Codec, Packet, Track};
use crate::timecode::Timecode;
use crate::{Error, Result};
use alloc::{vec, vec::Vec};

// Etichette locali → UL (registro SMPTE), per il «primer pack».
#[rustfmt::skip]
const TAGS: [(u16, u128); 75] = [
    (0x3c0a, 0x060e2b34010101010101150200000000), (0x3b02, 0x060e2b34010101020702011002040000), (0x3b05, 0x060e2b34010101020301020105000000),
    (0x3b07, 0x060e2b34010101020301020104000000), (0x3b06, 0x060e2b34010101020601010406040000), (0x3b03, 0x060e2b34010101020601010402010000),
    (0x3b09, 0x060e2b34010101050102020300000000), (0x3b0a, 0x060e2b34010101050102021002010000), (0x3b0b, 0x060e2b34010101050102021002020000),
    (0x3c09, 0x060e2b34010101020520070101000000), (0x3c01, 0x060e2b34010101020520070102010000), (0x3c02, 0x060e2b34010101020520070103010000),
    (0x3c04, 0x060e2b34010101020520070105010000), (0x3c05, 0x060e2b34010101020520070107000000), (0x3c06, 0x060e2b34010101020702011002030000),
    (0x1901, 0x060e2b34010101020601010405010000), (0x1902, 0x060e2b34010101020601010405020000), (0x2701, 0x060e2b34010101020601010601000000),
    (0x3f07, 0x060e2b34010101040103040400000000), (0x3f06, 0x060e2b34010101040103040500000000), (0x4401, 0x060e2b34010101010101151000000000),
    (0x4405, 0x060e2b34010101020702011001030000), (0x4404, 0x060e2b34010101020702011002050000), (0x4403, 0x060e2b34010101020601010406050000),
    (0x4701, 0x060e2b34010101020601010402030000), (0x4801, 0x060e2b34010101020107010100000000), (0x4804, 0x060e2b34010101020104010300000000),
    (0x4b01, 0x060e2b34010101020530040500000000), (0x4b02, 0x060e2b34010101020702010301030000), (0x4803, 0x060e2b34010101020601010402040000),
    (0x0201, 0x060e2b34010101020407010000000000), (0x0202, 0x060e2b34010101020702020101030000), (0x1001, 0x060e2b34010101020601010406090000),
    (0x1501, 0x060e2b34010101020702010301050000), (0x1502, 0x060e2b34010101020404010102060000), (0x1503, 0x060e2b34010101010404010105000000),
    (0x1201, 0x060e2b34010101020702010301040000), (0x1101, 0x060e2b34010101020601010301000000), (0x1102, 0x060e2b34010101020601010302000000),
    (0x3001, 0x060e2b34010101010406010100000000), (0x3004, 0x060e2b34010101020601010401020000), (0x3f01, 0x060e2b340101010406010104060b0000),
    (0x3006, 0x060e2b34010101050601010305000000), (0x3203, 0x060e2b34010101010401050202000000), (0x3202, 0x060e2b34010101010401050201000000),
    (0x3205, 0x060e2b34010101010401050108000000), (0x3204, 0x060e2b34010101010401050107000000), (0x3209, 0x060e2b3401010101040105010c000000),
    (0x3208, 0x060e2b3401010101040105010b000000), (0x3301, 0x060e2b3401010102040105030a000000), (0x3302, 0x060e2b34010101010401050105000000),
    (0x3308, 0x060e2b34010101020401050110000000), (0x3304, 0x060e2b34010101010401050303000000), (0x3305, 0x060e2b34010101010401050304000000),
    (0x3306, 0x060e2b34010101020401050305000000), (0x320c, 0x060e2b34010101010401030104000000), (0x320d, 0x060e2b34010101020401030205000000),
    (0x320e, 0x060e2b34010101010401010101000000), (0x3201, 0x060e2b34010101020401060100000000), (0x3d02, 0x060e2b34010101040402030104000000),
    (0x3d03, 0x060e2b34010101050402030101010000), (0x3d07, 0x060e2b34010101050402010104000000), (0x3d01, 0x060e2b34010101040402030304000000),
    (0x3d0a, 0x060e2b34010101050402030201000000), (0x3d09, 0x060e2b34010101050402030305000000), (0x3f0b, 0x060e2b34010101050530040600000000),
    (0x3f0c, 0x060e2b340101010507020103010a0000), (0x3f0d, 0x060e2b34010101050702020101020000), (0x3f05, 0x060e2b34010101040406020100000000),
    (0x3f08, 0x060e2b34010101040404040101000000), (0x3f09, 0x060e2b34010101050404040106000000), (0x3f0a, 0x060e2b34010101050404040205000000),
    (0x3210, 0x060e2b34010101020401020101010200), (0x321a, 0x060e2b34010101020401020101030100), (0x3219, 0x060e2b34010101090401020101060100),
];

/// Valori nei campi degli insiemi.
struct Val;

impl Val {
    fn u8(x: u8) -> Vec<u8> {
        vec![x]
    }
    fn u16(x: u16) -> Vec<u8> {
        x.to_be_bytes().to_vec()
    }
    fn u32(x: u32) -> Vec<u8> {
        x.to_be_bytes().to_vec()
    }
    fn u64(x: u64) -> Vec<u8> {
        x.to_be_bytes().to_vec()
    }
    fn ul(x: u128) -> Vec<u8> {
        x.to_be_bytes().to_vec()
    }
    fn ratio(n: u32, d: u32) -> Vec<u8> {
        [n.to_be_bytes(), d.to_be_bytes()].concat()
    }
    fn text(s: &str) -> Vec<u8> {
        s.encode_utf16().flat_map(u16::to_be_bytes).collect()
    }
    /// Elenco: numero, lunghezza di un elemento, elementi.
    fn batch(items: &[Vec<u8>]) -> Vec<u8> {
        let mut v = [Val::u32(items.len() as u32), Val::u32(items.first().map_or(16, |i| i.len() as u32))].concat();
        items.iter().for_each(|i| v.extend(i));
        v
    }
}

/// Chiave, lunghezza BER su 3 byte, valore.
fn klv(out: &mut Vec<u8>, key: u128, value: &[u8]) {
    out.extend(key.to_be_bytes());
    out.push(0x83);
    out.extend(&(value.len() as u32).to_be_bytes()[1..]);
    out.extend(value);
}

/// Byte di chiave e lunghezza.
const KL: usize = 20;

const SET: u128 = 0x060e2b34_02530101_0d010101_01010000;
const INDEX: u128 = 0x060e2b34_02530101_0d010201_01100100;
const PARTITION: u128 = 0x060e2b34_02050101_0d010201_01000000;
const PRIMER: u128 = 0x060e2b34_02050101_0d010201_01050100;
const RIP: u128 = 0x060e2b34_02050101_0d010201_01110100;
const PICTURE: u128 = 0x060e2b34_01020101_0d010301_15010c00;
const SOUND: u128 = 0x060e2b34_01020101_0d010301_16010100;
const OP1A: u128 = 0x060e2b34_04010101_0d010201_01010900;
const VC3_FRAMES: u128 = 0x060e2b34_0401010a_0d010301_02110100;
const BWF_FRAMES: u128 = 0x060e2b34_04010101_0d010301_02060100;
const MULTIPLE: u128 = 0x060e2b34_04010103_0d010301_027f0100;
const D_TIMECODE: u128 = 0x060e2b34_04010101_01030201_01000000;
const D_PICTURE: u128 = 0x060e2b34_04010101_01030202_01000000;
const D_SOUND: u128 = 0x060e2b34_04010101_01030202_02000000;

/// Identificativo di un oggetto dentro il file.
fn uid(n: u32) -> Vec<u8> {
    Val::ul(0x4861696b_754f5300_00000000_00000000 | n as u128)
}

/// Gli insiemi dell'intestazione: ognuno prende un numero suo.
#[derive(Default)]
struct Sets {
    out: Vec<u8>,
    next: u32,
}

impl Sets {
    /// Aggiunge un insieme e ne ridà l'identificativo.
    fn add(&mut self, kind: u16, items: &[(u16, Vec<u8>)]) -> Vec<u8> {
        self.next += 1;
        let id = uid(self.next);
        let mut v = Vec::new();
        for (tag, val) in core::iter::once(&(0x3c0a, id.clone())).chain(items) {
            v.extend(tag.to_be_bytes());
            v.extend((val.len() as u16).to_be_bytes());
            v.extend(val);
        }
        klv(&mut self.out, SET | (kind as u128) << 8, &v);
        id
    }

    /// Una traccia con la sua sequenza di un pezzo solo.
    fn track(&mut self, id: u32, number: u32, rate: (u32, u32), def: u128, dur: u64, kind: u16, mut clip: Vec<(u16, Vec<u8>)>) -> Vec<u8> {
        clip.extend([(0x0201, Val::ul(def)), (0x0202, Val::u64(dur))]);
        let c = self.add(kind, &clip);
        let s = self.add(0x0f, &[(0x0201, Val::ul(def)), (0x0202, Val::u64(dur)), (0x1001, Val::batch(&[c]))]);
        self.add(0x3b, &[(0x4801, Val::u32(id)), (0x4804, Val::u32(number)), (0x4b01, Val::ratio(rate.0, rate.1)), (0x4b02, Val::u64(0)), (0x4803, s)])
    }
}

/// MXF OP1a da una traccia DNxHR (un pacchetto per fotogramma) e, se c'è, una traccia `Codec::Pcm` a 24 bit (i pacchetti
/// sono un unico flusso, tagliato qui fotogramma per fotogramma). `rate` sono i fotogrammi al secondo (es. 30000/1001).
/// `id` deve essere diverso per ogni file: i montaggi riconoscono il materiale da lì.
pub fn mux(tracks: &[Track], packets: &[Packet], rate: (u32, u32), time: Timecode, id: [u8; 16]) -> Result<Vec<u8>> {
    let video = tracks.iter().find(|t| t.video && t.codec == Codec::Dnx).ok_or(Error::Unsupported)?;
    let audio = tracks.iter().find(|t| !t.video);
    let frames: Vec<&[u8]> = packets.iter().filter(|p| p.track == video.id).map(|p| &p.data[..]).collect();
    let first = frames.first().ok_or(Error::Unsupported)?;
    if frames.iter().any(|f| f.len() != first.len()) {
        return Err(Error::Unsupported);
    }
    let (mut out, foot) = ends(video, audio, first, frames.len() as u64, rate, time, id)?;
    let pcm: Vec<u8> = audio.map_or(Vec::new(), |a| packets.iter().filter(|p| p.track == a.id).flat_map(|p| p.data.iter().copied()).collect());
    let block = audio.map_or(0, |a| a.channels as usize * 3);
    out.reserve(frames.len() * (first.len() + 2 * KL) + pcm.len() + foot.len());
    for (i, f) in (0..).zip(&frames) {
        let sound = audio.map(|a| {
            // il suono che manca in fondo è silenzio
            let (a, b) = (samples(i, a.rate, rate) as usize * block, samples(i + 1, a.rate, rate) as usize * block);
            let mut s = pcm.get(a.min(pcm.len())..b.min(pcm.len())).unwrap_or(&[]).to_vec();
            s.resize(b - a, 0);
            s
        });
        out.extend(frame(f, sound.as_deref()));
    }
    out.extend(foot);
    Ok(out)
}

/// I campioni di suono prima del fotogramma `i`: con 29,97 i pezzi alternano 1601 e 1602.
pub fn samples(i: u64, hz: u32, rate: (u32, u32)) -> u64 {
    i * hz as u64 * rate.1 as u64 / rate.0.max(1) as u64
}

/// Un fotogramma col suo suono (da `samples(i)` a `samples(i + 1)`), come sta nel file.
pub fn frame(picture: &[u8], sound: Option<&[u8]>) -> Vec<u8> {
    let mut v = Vec::with_capacity(picture.len() + sound.map_or(0, <[u8]>::len) + 2 * KL);
    klv(&mut v, PICTURE, picture);
    if let Some(s) = sound {
        klv(&mut v, SOUND, s);
    }
    v
}

/// Ciò che sta prima e dopo gli `n` fotogrammi ([`frame`]), tutti lunghi come `first`: chi esporta un film lungo li scrive
/// man mano, senza tenerli in memoria.
pub fn ends(video: &Track, audio: Option<&Track>, first: &[u8], n: u64, rate: (u32, u32), time: Timecode, id: [u8; 16]) -> Result<(Vec<u8>, Vec<u8>)> {
    if audio.is_some_and(|a| a.codec != Codec::Pcm || a.bits != 24 || a.channels == 0 || a.rate == 0) || rate.0 == 0 || rate.1 == 0 {
        return Err(Error::Unsupported);
    }
    let size = first.len();
    if !(0x30..1 << 24).contains(&size) {
        return Err(Error::Unsupported);
    }
    let cid = u32::from_be_bytes(first[0x28..0x2c].try_into().unwrap());
    if !(1270..=1274).contains(&cid) {
        return Err(Error::Unsupported);
    }
    let block = audio.map_or(0, |a| a.channels as usize * 3);
    // dove comincia ogni fotogramma
    let at = |i: u64| i * (size + KL) as u64 + audio.map_or(0, |a| i * KL as u64 + samples(i, a.rate, rate) * block as u64);
    let starts: Vec<u64> = (0..n).map(at).collect();

    // data «ignota»: la norma lo permette e qui non c'è un orologio
    let date = Val::u64(0);
    let umid = |k: u8| {
        let mut u = [Val::ul(0x060a2b34_01010105_01010d00_13000000), id.to_vec()].concat();
        u[31] = k;
        u
    };
    let containers: Vec<Vec<u8>> = match audio {
        Some(_) => vec![Val::ul(VC3_FRAMES), Val::ul(BWF_FRAMES), Val::ul(MULTIPLE)],
        None => vec![Val::ul(VC3_FRAMES)],
    };
    let mut s = Sets::default();
    let tc = |_: ()| vec![(0x1501, Val::u64(time.frame as u64)), (0x1502, Val::u16(time.base() as u16)), (0x1503, Val::u8(time.drop as u8))];
    let clip = |package: Vec<u8>, track: u32| vec![(0x1201, Val::u64(0)), (0x1101, package), (0x1102, Val::u32(track))];
    // il materiale (quello che si monta) punta al file (quello che sta sul disco)
    let mut material = vec![s.track(1, 0, rate, D_TIMECODE, n, 0x14, tc(()))];
    let mut file = vec![s.track(1, 0, rate, D_TIMECODE, n, 0x14, tc(()))];
    material.push(s.track(2, 0, rate, D_PICTURE, n, 0x11, clip(umid(2), 2)));
    file.push(s.track(2, PICTURE as u32, rate, D_PICTURE, n, 0x11, clip(vec![0; 32], 0)));
    if audio.is_some() {
        material.push(s.track(3, 0, rate, D_SOUND, n, 0x11, clip(umid(2), 3)));
        file.push(s.track(3, SOUND as u32, rate, D_SOUND, n, 0x11, clip(vec![0; 32], 0)));
    }
    let (mut a, mut b) = (video.w, video.h);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    let coding = 0x060e2b34_0401010a_04010202_71240000 + (((cid - 1270) as u128) << 16);
    let picture = s.add(
        0x28,
        &[
            (0x3006, Val::u32(2)),
            (0x3001, Val::ratio(rate.0, rate.1)),
            (0x3002, Val::u64(n)),
            (0x3004, Val::ul(VC3_FRAMES)),
            (0x3201, Val::ul(coding)),
            (0x3203, Val::u32(video.w)),
            (0x3202, Val::u32(video.h)),
            (0x3205, Val::u32(video.w)),
            (0x3204, Val::u32(video.h)),
            (0x3209, Val::u32(video.w)),
            (0x3208, Val::u32(video.h)),
            (0x320c, Val::u8(0)),
            (0x320d, Val::batch(&[Val::u32(42), Val::u32(0)])),
            (0x320e, Val::ratio(video.w / a, video.h / a)),
            (0x3301, Val::u32(8)),
            (0x3302, Val::u32(2)),
            (0x3308, Val::u32(1)),
            (0x3304, Val::u32(16)),
            (0x3305, Val::u32(235)),
            (0x3306, Val::u32(225)),
            // BT.709: curva, matrice, primari
            (0x3210, Val::ul(0x060e2b34_04010101_04010101_01020000)),
            (0x321a, Val::ul(0x060e2b34_04010101_04010101_02020000)),
            (0x3219, Val::ul(0x060e2b34_04010106_04010101_03030000)),
        ],
    );
    let descriptor = match audio {
        None => picture,
        Some(au) => {
            let sound = s.add(
                0x48,
                &[
                    (0x3006, Val::u32(3)),
                    (0x3001, Val::ratio(rate.0, rate.1)),
                    (0x3004, Val::ul(BWF_FRAMES)),
                    (0x3d03, Val::ratio(au.rate, 1)),
                    (0x3d02, Val::u8(1)),
                    (0x3d07, Val::u32(au.channels as u32)),
                    (0x3d01, Val::u32(24)),
                    (0x3d0a, Val::u16(block as u16)),
                    (0x3d09, Val::u32(au.rate * block as u32)),
                ],
            );
            s.add(0x44, &[(0x3001, Val::ratio(rate.0, rate.1)), (0x3004, Val::ul(MULTIPLE)), (0x3f01, Val::batch(&[picture, sound]))])
        }
    };
    let package = |umid: Vec<u8>, tracks: &[Vec<u8>]| vec![(0x4401, umid), (0x4405, date.clone()), (0x4404, date.clone()), (0x4403, Val::batch(tracks))];
    let material = s.add(0x36, &package(umid(1), &material));
    let mut p = package(umid(2), &file);
    p.push((0x4701, descriptor));
    let file = s.add(0x37, &p);
    let data = s.add(0x23, &[(0x2701, umid(2)), (0x3f06, Val::u32(2)), (0x3f07, Val::u32(1))]);
    let storage = s.add(0x18, &[(0x1901, Val::batch(&[material, file])), (0x1902, Val::batch(&[data]))]);
    let ident = s.add(
        0x30,
        &[
            (0x3c09, uid(0xffff)),
            (0x3c01, Val::text("HaikuOS")),
            (0x3c02, Val::text("prisma")),
            (0x3c04, Val::text(env!("CARGO_PKG_VERSION"))),
            (0x3c05, uid(0xfffe)),
            (0x3c06, date.clone()),
        ],
    );
    s.add(
        0x2f,
        &[
            (0x3b02, date.clone()),
            (0x3b05, Val::u16(0x0103)),
            (0x3b07, Val::u32(1)),
            (0x3b06, Val::batch(&[ident])),
            (0x3b03, storage),
            (0x3b09, Val::ul(OP1A)),
            (0x3b0a, Val::batch(&containers)),
            (0x3b0b, Val::batch(&[])),
        ],
    );
    let mut header = Vec::new();
    let mut primer = [Val::u32(TAGS.len() as u32 + 1), Val::u32(18)].concat();
    for &(tag, ul) in TAGS.iter().chain(&[(0x3002, 0x060e2b34_01010101_04060102_00000000)]) {
        primer.extend(tag.to_be_bytes());
        primer.extend(ul.to_be_bytes());
    }
    klv(&mut header, PRIMER, &primer);
    header.append(&mut s.out);

    // indice: un punto per fotogramma, a pezzi perché un campo sta in 64 KB
    let mut index = Vec::new();
    for (k, part) in starts.chunks(5000).enumerate() {
        let points: Vec<Vec<u8>> = part.iter().map(|&at| [vec![0, 0, 0x80], Val::u64(at)].concat()).collect();
        // il suono sta dopo il video, a distanza fissa
        let mut delta = vec![[vec![0, 0], Val::u32(0)].concat()];
        if audio.is_some() {
            delta.push([vec![0, 0], Val::u32((size + KL) as u32)].concat());
        }
        let items: [(u16, Vec<u8>); 10] = [
            (0x3c0a, uid(0x10000 + k as u32)),
            (0x3f0b, Val::ratio(rate.0, rate.1)),
            (0x3f0c, Val::u64(k as u64 * 5000)),
            (0x3f0d, Val::u64(part.len() as u64)),
            (0x3f05, Val::u32(0)),
            (0x3f06, Val::u32(2)),
            (0x3f07, Val::u32(1)),
            (0x3f08, Val::u8(0)),
            (0x3f09, Val::batch(&delta)),
            (0x3f0a, Val::batch(&points)),
        ];
        let mut v = Vec::new();
        for (tag, val) in items {
            v.extend(tag.to_be_bytes());
            v.extend((val.len() as u16).to_be_bytes());
            v.extend(val);
        }
        klv(&mut index, INDEX, &v);
    }

    // partizioni: intestazione (metadati ed essenza), piede (indice), elenco finale
    let partition = |kind: u128, this: u64, footer: u64, header: usize, index: usize, sid: u32| {
        let mut v = [Val::u16(1), Val::u16(3), Val::u32(1), Val::u64(this), Val::u64(0), Val::u64(footer), Val::u64(header as u64), Val::u64(index as u64)].concat();
        v.extend([Val::u32(if index > 0 { 2 } else { 0 }), Val::u64(0), Val::u32(sid), Val::ul(OP1A), Val::batch(&containers)].concat());
        let mut o = Vec::new();
        klv(&mut o, PARTITION | kind << 8, &v);
        o
    };
    let first = partition(0x0204, 0, 0, 0, 0, 1).len();
    let footer = (first + header.len()) as u64 + at(n);
    let mut head = partition(0x0204, 0, footer, header.len(), 0, 1);
    head.append(&mut header);
    let mut foot = partition(0x0404, footer, footer, 0, index.len(), 0);
    foot.append(&mut index);
    let mut rip = [Val::u32(1), Val::u64(0), Val::u32(0), Val::u64(footer)].concat();
    // l'ultimo campo è la lunghezza di tutto l'elenco
    rip.extend(Val::u32((KL + rip.len() + 4) as u32));
    klv(&mut foot, RIP, &rip);
    Ok((head, foot))
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::video::{dnx, Frame};
    use std::{process::Command, string::String};

    /// Con `ffmpeg` installato: fotogrammi, suono e timecode tornano com'erano, anche a 29,97.
    #[test]
    fn ffmpeg_reads_it() {
        if Command::new("ffmpeg").arg("-version").output().is_err() {
            return;
        }
        let mut e = dnx::DnxEncoder::new(320, 180, dnx::Profile::Lb).unwrap();
        let data = e.encode(&Frame::new(320, 180)).unwrap();
        let mut packets: Vec<Packet> = (0..7).map(|_| Packet { track: 1, data: data.clone(), ..Default::default() }).collect();
        let pcm: Vec<u8> = (0..11211 * 6).map(|i| (i * 7 % 251) as u8).collect();
        packets.push(Packet { track: 2, data: pcm.clone(), ..Default::default() });
        let tracks = [e.track(30000), Track { id: 2, codec: Codec::Pcm, rate: 48000, channels: 2, bits: 24, ..Default::default() }];
        let time = Timecode { frame: 36000 * 30, rate: (30000, 1001), drop: false };
        let dir = std::env::temp_dir().join("prisma_mxf");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.mxf");
        std::fs::write(&file, mux(&tracks, &packets, (30000, 1001), time, [7; 16]).unwrap()).unwrap();
        let run = |name: &str, args: &[&str]| {
            let o = Command::new(name).args(["-v", "error", "-i"]).arg(&file).args(args).output().unwrap();
            assert!(o.status.success() && o.stderr.is_empty(), "{}", String::from_utf8_lossy(&o.stderr));
            o.stdout
        };
        let info = String::from_utf8(run("ffprobe", &["-show_entries", "format_tags=timecode:stream=codec_name,r_frame_rate", "-of", "csv=p=0"])).unwrap();
        for want in ["dnxhd,30000/1001", "pcm_s24le", "10:00:00:00"] {
            assert!(info.contains(want), "{info}");
        }
        assert_eq!(run("ffmpeg", &["-map", "0:v", "-c", "copy", "-f", "rawvideo", "-"]), data.repeat(7));
        let got = run("ffmpeg", &["-map", "0:a", "-c", "copy", "-f", "s24le", "-"]);
        // 7 fotogrammi a 29,97 sono 11211 campioni
        assert_eq!(got.len(), 11211 * 6);
        assert_eq!(got, pcm[..got.len()]);
    }
}
