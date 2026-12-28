//! MPEG-TS (anche M2TS a 192 byte) e AAC con ADTS, solo lettura: PAT, PMT, PES con PTS/DTS a 90 kHz.
//! H.264/H.265 passano da Annex B a lunghezze di 4 byte con avcC/hvcC costruiti dai
//! parametri in banda; l'AAC perde l'ADTS (un pacchetto per frame, AudioSpecificConfig
//! ricavata), Dolby Digital un pacchetto per pezzo. MP2/MP3 e MPEG-2 video restano un pacchetto per PES.
//! Non gestiti: sezioni PSI su più pacchetti, Opus/LATM/sottotitoli, CRC delle sezioni.
use super::*;
use crate::audio::ac3;
use alloc::vec;

/// Misura dei pacchetti (188 o 192) e posizione del primo byte di sincronia.
pub(crate) fn sync(b: &[u8]) -> Option<(usize, usize)> {
    [(188, 0), (192, 4)].into_iter().find(|&(n, o)| (0..3).all(|k| b.get(o + k * n).is_none_or(|&x| x == 0x47)) && b.get(o + n) == Some(&0x47))
}

#[derive(Default)]
struct Es {
    t: Track,
    buf: Vec<u8>,
    pts: Option<i64>,
    dts: Option<i64>,
    rai: bool,
    last: Option<i64>,
    /// Parametri H.264/H.265 visti (VPS, SPS, PPS).
    ps: [Vec<u8>; 3],
    /// Dolby Digital: il pezzo cominciato e non finito.
    rest: Vec<u8>,
}

pub(crate) fn demux(b: &[u8], free: Free) -> Result<(Vec<Track>, Vec<Packet>, Meta)> {
    let (n, o) = sync(b).ok_or(Error::Format)?;
    let (mut pmts, mut es, mut out) = (Vec::new(), Vec::<Es>::new(), Vec::new());
    for p in b[o..].chunks_exact(n).map(|c| &c[..188]) {
        if p[0] != 0x47 {
            continue;
        }
        let pid = (be(p, 1, 2) & 0x1FFF) as u16;
        let pusi = p[1] & 0x40 != 0;
        let afc = p[3] >> 4 & 3;
        let mut at = 4;
        let mut rai = false;
        if afc & 2 != 0 {
            rai = p[4] > 0 && p[5] & 0x40 != 0;
            at += 1 + p[4] as usize;
        }
        if afc & 1 == 0 || at >= 188 {
            continue;
        }
        let pay = &p[at..];
        if pid == 0 && pusi {
            let s = section(pay);
            for e in s.chunks_exact(4) {
                if be(e, 0, 2) != 0 {
                    let pm = (be(e, 2, 2) & 0x1FFF) as u16;
                    if !pmts.contains(&pm) {
                        pmts.push(pm);
                    }
                }
            }
        } else if pmts.contains(&pid) && pusi {
            pmt(section(pay), &mut es);
        } else if let Some(e) = es.iter_mut().find(|e| e.t.id == pid as u32) {
            if pusi {
                flush(e, &mut out, free)?;
                // intestazione PES
                if pay.len() >= 9 && pay[..3] == [0, 0, 1] {
                    let f = pay[7];
                    let ts = |k: usize| ((be(pay, k, 1) as i64 >> 1) & 7) << 30 | (be(pay, k + 1, 2) as i64 >> 1) << 15 | be(pay, k + 3, 2) as i64 >> 1;
                    e.pts = (f & 0x80 != 0).then(|| ts(9));
                    e.dts = if f & 0x40 != 0 { Some(ts(14)) } else { e.pts };
                    e.rai = rai;
                    free.grow(&e.buf, pay.len())?;
                    e.buf.extend(pay.get(9 + pay[8] as usize..).unwrap_or(&[]));
                }
            } else if e.pts.is_some() || !e.buf.is_empty() {
                free.grow(&e.buf, pay.len())?;
                e.buf.extend(pay);
                e.rai |= rai;
            }
        }
    }
    for e in &mut es {
        flush(e, &mut out, free)?;
    }
    let tracks = es.into_iter().map(|e| e.t).filter(|t| t.codec != Codec::Unknown).collect::<Vec<_>>();
    out.retain(|p| tracks.iter().any(|t| t.id == p.track));
    Ok((tracks, out, Meta::default()))
}

/// Corpo di una sezione PSI dopo l'intestazione lunga (8 byte), senza CRC.
fn section(pay: &[u8]) -> &[u8] {
    let s = pay.get(1 + pay[0] as usize..).unwrap_or(&[]);
    let len = (be(s, 1, 2) & 0xFFF) as usize;
    s.get(8..(3 + len).saturating_sub(4).min(s.len())).unwrap_or(&[])
}

/// PMT: un flusso elementare per voce, con il codec dal tipo e dai descrittori.
fn pmt(s: &[u8], es: &mut Vec<Es>) {
    // PCR_PID, poi i descrittori del programma
    let mut p = 4 + (be(s, 2, 2) & 0xFFF) as usize;
    while p + 5 <= s.len() {
        let (st, pid, il) = (s[p], (be(s, p + 1, 2) & 0x1FFF) as u32, (be(s, p + 3, 2) & 0xFFF) as usize);
        let d = s.get(p + 5..(p + 5 + il).min(s.len())).unwrap_or(&[]);
        p += 5 + il;
        if es.len() == MOST || es.iter().any(|e| e.t.id == pid) {
            continue;
        }
        let (mut reg, mut lang, mut q) = ([0; 4], String::new(), 0);
        while q + 2 <= d.len() {
            let body = d.get(q + 2..(q + 2 + d[q + 1] as usize).min(d.len())).unwrap_or(&[]);
            match d[q] {
                0x05 => reg = tag4(body, 0),
                0x0A => lang = text(body.get(..3).unwrap_or(&[])),
                0x6A => reg = *b"AC-3",
                0x7A => reg = *b"EAC3",
                _ => {}
            }
            q += 2 + d[q + 1] as usize;
        }
        use Codec::*;
        let codec = match (st, &reg) {
            (0x1B, _) => H264,
            (0x24, _) => H265,
            (0x01 | 0x02, _) => Mpeg2,
            (0x0F, _) => Aac,
            (0x03 | 0x04, _) => Mp3,
            (0x81, _) | (0x06, b"AC-3") => Ac3,
            (0x84 | 0x87, _) | (0x06, b"EAC3") => Eac3,
            (0x06, b"HEVC") => H265,
            _ => Unknown,
        };
        let video = matches!(codec, H264 | H265 | Mpeg2);
        es.push(Es { t: Track { id: pid, codec, video, timescale: 90000, lang, ..Default::default() }, ..Default::default() });
    }
}

/// PES completo → pacchetti.
fn flush(e: &mut Es, out: &mut Vec<Packet>, free: Free) -> Result<()> {
    let d = core::mem::take(&mut e.buf);
    let Some(pts) = e.pts.take() else { return Ok(()) };
    if d.is_empty() {
        return Ok(());
    }
    // 33 bit che si riavvolgono: il valore più vicino al precedente
    let wrap = |v: i64, last: i64| v + ((last - v + (1 << 32)) >> 33 << 33);
    let pts = wrap(pts, e.last.unwrap_or(pts));
    let dts = wrap(e.dts.unwrap_or(pts), pts);
    e.last = Some(dts);
    let id = e.t.id;
    let t = &mut e.t;
    match t.codec {
        Codec::Aac => split(&d, t, pts, out, free)?,
        Codec::Ac3 | Codec::Eac3 => {
            let begun = !e.rest.is_empty();
            free.grow(&e.rest, d.len())?;
            e.rest.extend(d);
            let n = split_ac3(&e.rest, t, pts, begun, false, out, free)?;
            e.rest.drain(..n);
        }
        Codec::H264 | Codec::H265 => {
            free.need(2 * d.len())?;
            let (data, key) = nal::from_annexb(t, &mut e.ps, &d);
            free.push(out, Packet { track: id, pts, dts, key: key || e.rai, data })?;
        }
        c => {
            if c == Codec::Mp3 && t.rate == 0 && d.len() > 3 && d[0] == 0xFF {
                let v = d[1] >> 3 & 3;
                t.codec = if d[1] >> 1 & 3 == 2 { Codec::Mp2 } else { Codec::Mp3 };
                t.rate = [44100, 48000, 32000, 0][(d[2] >> 2 & 3) as usize] >> [2, 0, 1, 0][v as usize];
                t.channels = if d[3] >> 6 == 3 { 1 } else { 2 };
            }
            let key = !t.video || e.rai || nal::split(&d).iter().any(|n| n[0] == 0xB3);
            free.push(out, Packet { track: id, pts, dts, key, data: d })?;
        }
    }
    Ok(())
}

/// Lunghezza dell'intestazione ADTS all'inizio di `d`, e del pacchetto con lei.
pub(crate) fn adts(d: &[u8]) -> Option<(usize, usize)> {
    let &[0xFF, x, ..] = d.get(..7)? else { return None };
    let (h, n) = (if x & 1 == 0 { 9 } else { 7 }, (be(d, 3, 3) as usize >> 5) & 0x1FFF);
    (x & 0xF6 == 0xF0 && n >= h).then_some((h, n))
}

/// I pacchetti AAC di `d`, senza ADTS, dal tempo `pts`.
fn split(mut d: &[u8], t: &mut Track, pts: i64, out: &mut Vec<Packet>, free: Free) -> Result<()> {
    let mut k = 0;
    while let Some((h, data)) = adts(d).and_then(|(h, n)| Some((h, d.get(h..n)?))) {
        if t.codec_private.is_empty() {
            let (obj, sfi, ch) = ((d[2] >> 6) + 1, d[2] >> 2 & 15, (d[2] & 1) << 2 | d[3] >> 6);
            t.rate = *crate::audio::aac::RATES.get(sfi as usize).unwrap_or(&0);
            t.channels = ch as u16;
            t.codec_private = vec![obj << 3 | sfi >> 1, (sfi & 1) << 7 | ch << 3];
            if t.timescale == 0 {
                t.timescale = t.rate;
            }
        }
        let at = pts + (k * 1024 * t.timescale as i64) / t.rate.max(1) as i64;
        add(out, free, Packet { track: t.id, pts: at, dts: at, key: true, ..Default::default() }, data)?;
        (d, k) = (&d[h + data.len()..], k + 1);
    }
    Ok(())
}

/// I pacchetti Dolby Digital di `d`: un programma coi suoi canali in più. `pts` è il tempo del primo che comincia qui
/// (`begun`: prima ce n'è uno cominciato già). Ritorna i byte usati: il resto continua nel pezzo dopo, se non è `end`.
fn split_ac3(d: &[u8], t: &mut Track, mut pts: i64, mut begun: bool, end: bool, out: &mut Vec<Packet>, free: Free) -> Result<usize> {
    let mut at = 0;
    while at + 1 < d.len() {
        let Some((n, samples, rate, ch)) = ac3::unit(&d[at..]) else {
            if !end && d.len() - at < 1 << 14 {
                break; // forse è solo tagliato
            }
            at += 1 + d[at + 1..].windows(2).position(|w| w == [0x0B, 0x77]).unwrap_or(d.len() - at - 2);
            continue;
        };
        if t.rate == 0 {
            (t.rate, t.channels) = (rate, ch);
            if t.timescale == 0 {
                t.timescale = rate;
            }
        }
        let long = samples as i64 * t.timescale as i64 / rate as i64;
        pts -= if core::mem::take(&mut begun) { long } else { 0 };
        add(out, free, Packet { track: t.id, pts, dts: pts, key: true, ..Default::default() }, &d[at..at + n])?;
        (at, pts) = (at + n, pts + long);
    }
    Ok(at)
}

/// Dolby Digital da solo.
pub(crate) fn demux_ac3(b: &[u8], free: Free) -> Result<(Vec<Track>, Vec<Packet>, Meta)> {
    let codec = if b.get(5).is_some_and(|v| v >> 3 > 10) { Codec::Eac3 } else { Codec::Ac3 };
    let (mut t, mut out) = (Track { id: 1, codec, ..Default::default() }, Vec::new());
    split_ac3(b, &mut t, 0, false, true, &mut out, free)?;
    Ok((vec![t], out, Meta::default()))
}

pub(crate) fn demux_adts(b: &[u8], free: Free) -> Result<(Vec<Track>, Vec<Packet>, Meta)> {
    let (mut t, mut out) = (Track { id: 1, codec: Codec::Aac, ..Default::default() }, Vec::new());
    split(b, &mut t, 0, &mut out, free)?;
    Ok((vec![t], out, Meta::default()))
}
