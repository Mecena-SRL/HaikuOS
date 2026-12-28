//! Ogg: pagine con CRC, pacchetti spezzati fra pagine, più flussi intrecciati.
//! Lettura di Vorbis, Opus, FLAC e Theora (gli header finiscono in `codec_private`, i
//! commenti in `Meta`); scrittura di Vorbis, Opus e FLAC.
//! I tempi dei pacchetti vengono dalla granule position della pagina e dalla durata di
//! ciascun pacchetto (TOC Opus, intestazione FLAC, modi Vorbis): esatti, non interpolati.
use super::*;
use alloc::vec;

static CRC: [u32; 256] = {
    let mut t = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = (i as u32) << 24;
        let mut k = 0;
        while k < 8 {
            c = if c & 0x8000_0000 != 0 { c << 1 ^ 0x04C1_1DB7 } else { c << 1 };
            k += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
};

/// CRC Ogg (polinomio 0x04C11DB7, senza riflessione); lo usa anche il TS.
pub(crate) fn crc(init: u32, d: &[u8]) -> u32 {
    d.iter().fold(init, |c, &b| c << 8 ^ CRC[((c >> 24) as u8 ^ b) as usize])
}

/// Stato di un flusso in lettura.
#[derive(Default)]
struct St {
    t: Track,
    buf: Vec<u8>,
    /// Il pacchetto in corso è monco (inizio perso): scartarlo.
    broken: bool,
    heads: Vec<Vec<u8>>,
    /// Header ancora attesi.
    need: usize,
    /// Pacchetti completi in attesa della granule della loro pagina, con la durata.
    wait: Vec<(Packet, Option<i64>)>,
    /// Fine dell'ultimo pacchetto con tempo noto.
    end: Option<i64>,
    vorbis: Option<Vorbis>,
    preskip: i64,
    /// Theora: bit della granule per il numero di fotogrammi dall'ultimo chiave, e se è 1-based.
    shift: u32,
    one: bool,
}

pub(crate) fn demux(b: &[u8], free: Free) -> Result<(Vec<Track>, Vec<Packet>, Meta)> {
    let mut ss: Vec<St> = Vec::new();
    let (mut out, mut meta) = (Vec::new(), Meta::default());
    let (mut p, mut waste) = (0, 0);
    while p + 27 <= b.len() {
        if &b[p..p + 4] != b"OggS" {
            p += 1;
            continue;
        }
        let n = b[p + 26] as usize;
        let lace = &b[(p + 27).min(b.len())..(p + 27 + n).min(b.len())];
        let size = 27 + n + lace.iter().map(|&x| x as usize).sum::<usize>();
        let Some(pg) = b.get(p..p + size) else { break };
        let mut h = pg.to_vec();
        h[22..26].fill(0);
        if crc(0, &h) != le(pg, 22, 4) as u32 {
            // pagine finte una sull'altra: non si rifà lo stesso conto all'infinito
            waste += size;
            if waste > 4 * b.len() + (1 << 20) {
                return Err(Error::Corrupt);
            }
            p += 1;
            continue;
        }
        let (flags, gran, serial) = (pg[5], le(pg, 6, 8) as i64, le(pg, 14, 4) as u32);
        let k = match ss.iter().position(|s| s.t.id == serial) {
            Some(k) => k,
            None if ss.len() == MOST => {
                p += size;
                continue;
            }
            None => {
                ss.push(St { t: Track { id: serial, ..Default::default() }, need: 1, ..Default::default() });
                ss.len() - 1
            }
        };
        let s = &mut ss[k];
        if flags & 1 == 0 && !s.buf.is_empty() {
            s.buf.clear(); // pagina persa: il pacchetto a metà non si può finire
        }
        s.broken |= flags & 1 != 0 && s.buf.is_empty();
        let mut d = 27 + n;
        for &l in lace {
            free.grow(&s.buf, l as usize)?;
            s.buf.extend_from_slice(&pg[d..d + l as usize]);
            d += l as usize;
            if l < 255 {
                let pk = core::mem::take(&mut s.buf);
                if !core::mem::take(&mut s.broken) {
                    packet(s, pk, &mut meta, free)?;
                }
            }
        }
        if gran != -1 {
            stamp(s, gran, &mut out, free)?;
        }
        p += size;
    }
    for s in &mut ss {
        // pacchetti dopo l'ultima granule (file troncato): tempi in avanti
        let e = s.end.unwrap_or(0);
        stamp(s, i64::MIN, &mut out, free)?;
        s.t.end = s.end.replace(e).filter(|&x| x == e && s.t.codec == Codec::Opus);
    }
    let tracks = ss.into_iter().filter(|s| s.t.codec != Codec::Unknown || !s.heads.is_empty()).map(|s| s.t).collect();
    Ok((tracks, out, meta))
}

/// Un pacchetto completo: header (che riconoscono il codec) o dati.
fn packet(s: &mut St, pk: Vec<u8>, meta: &mut Meta, free: Free) -> Result<()> {
    let t = &mut s.t;
    if s.heads.is_empty() {
        // il primo pacchetto dice il codec e quanti header seguono
        if pk.starts_with(b"\x01vorbis") {
            (t.codec, t.channels, t.rate, s.need) = (Codec::Vorbis, be(&pk, 11, 1) as u16, le(&pk, 12, 4) as u32, 3);
        } else if pk.starts_with(b"OpusHead") {
            (t.codec, t.channels, t.rate, s.need, s.preskip) = (Codec::Opus, be(&pk, 9, 1) as u16, 48000, 2, le(&pk, 10, 2) as i64);
            t.codec_private = pk.clone();
        } else if pk.starts_with(b"\x7fFLAC") && pk.get(9..13) == Some(b"fLaC") {
            let si = &pk[17..];
            t.codec = Codec::Flac;
            t.rate = be(si, 10, 3) as u32 >> 4;
            t.channels = (be(si, 12, 1) as u16 >> 1 & 7) + 1;
            t.bits = ((be(si, 12, 2) as u16 >> 4) & 31) + 1;
            s.need = 1 + be(&pk, 7, 2) as usize;
            t.codec_private = pk[9..].to_vec();
        } else if pk.starts_with(b"\x80theora") {
            (t.codec, t.video, s.need) = (Codec::Theora, true, 3);
            (t.w, t.h) = (be(&pk, 14, 3) as u32, be(&pk, 17, 3) as u32);
            t.timescale = be(&pk, 22, 4) as u32;
            s.shift = (be(&pk, 40, 2) as u32 >> 5) & 31;
            s.one = be(&pk, 7, 3) >= 0x030201;
        }
        t.timescale = if t.video { t.timescale } else { t.rate };
    }
    if s.heads.len() < s.need {
        match t.codec {
            Codec::Vorbis | Codec::Opus if s.heads.len() == 1 => read_comments(&pk[if t.codec == Codec::Opus { 8 } else { 7 }..], meta),
            Codec::Flac if !s.heads.is_empty() => {
                if pk.first().map(|x| x & 0x7F) == Some(4) {
                    read_comments(&pk[4..], meta);
                }
                free.grow(&t.codec_private, pk.len())?;
                t.codec_private.extend_from_slice(&pk);
            }
            _ => {}
        }
        free.push(&mut s.heads, pk)?;
        if s.heads.len() == s.need && matches!(t.codec, Codec::Vorbis | Codec::Theora) {
            let h: Vec<&[u8]> = s.heads.iter().map(|v| &v[..]).collect();
            free.need(3 * h.iter().map(|v| v.len()).sum::<usize>())?;
            t.codec_private = xiph_join(&h);
            if t.codec == Codec::Vorbis {
                s.vorbis = Vorbis::new(&s.heads[0], &s.heads[2]);
            }
        }
        return Ok(());
    }
    let dur = match t.codec {
        Codec::Opus => Some(opus_samples(&pk) as i64),
        Codec::Flac => Some(flac_samples(&pk) as i64).filter(|&d| d > 0),
        Codec::Vorbis => s.vorbis.as_mut().map(|v| v.samples(&pk) as i64),
        Codec::Theora => Some(be(&s.heads[0], 26, 4) as i64),
        _ => None,
    };
    let key = !t.video || pk.first().is_some_and(|x| x & 0x40 == 0);
    free.push(&mut s.wait, (Packet { track: t.id, key, data: pk, ..Default::default() }, dur))
}

/// Dà il tempo ai pacchetti in attesa sapendo che l'ultimo finisce a `gran`
/// (`i64::MIN`: granule ignota, si va avanti dalle durate).
fn stamp(s: &mut St, gran: i64, out: &mut Vec<Packet>, free: Free) -> Result<()> {
    let end = match s.t.codec {
        _ if gran == i64::MIN => None,
        Codec::Opus => Some(gran.wrapping_sub(s.preskip)),
        Codec::Theora => {
            let f = (gran >> s.shift).wrapping_add(gran & ((1 << s.shift) - 1)).wrapping_add(!s.one as i64);
            Some(f.wrapping_mul(be(&s.heads[0], 26, 4) as i64))
        }
        _ => Some(gran),
    };
    let w = core::mem::take(&mut s.wait);
    let known = w.iter().all(|x| x.1.is_some());
    let total: i64 = w.iter().map(|x| x.1.unwrap_or(0)).sum();
    // in avanti dalla fine precedente; altrimenti all'indietro dalla granule
    let mut t = match (s.end, end) {
        (Some(e), _) if known || end.is_none() => e,
        (_, Some(g)) if known => g.wrapping_sub(total),
        (Some(e), _) => e,
        (None, g) => g.unwrap_or(0),
    };
    let step = match (known, end) {
        (false, Some(g)) if !w.is_empty() => g.wrapping_sub(t) / w.len() as i64,
        _ => 0,
    };
    for (mut p, d) in w {
        (p.pts, p.dts) = (t, t);
        t = t.wrapping_add(d.unwrap_or(step));
        free.push(out, p)?;
    }
    s.end = end.or(Some(t));
    Ok(())
}

/// Per `probe`: (frequenza, canali, durata in ms) dal primo pacchetto e dall'ultima granule.
pub(crate) fn info(b: &[u8]) -> Option<(u32, u16, u64)> {
    let n = *b.get(26)? as usize;
    let pk = b.get(27 + n..)?;
    let serial = le(b, 14, 4);
    let (rate, ch, skip) = if pk.starts_with(b"\x01vorbis") {
        (le(pk, 12, 4) as u32, be(pk, 11, 1) as u16, 0)
    } else if pk.starts_with(b"OpusHead") {
        (48000, be(pk, 9, 1) as u16, le(pk, 10, 2) as i64)
    } else if pk.starts_with(b"\x7fFLAC") {
        let si = pk.get(17..)?;
        (be(si, 10, 3) as u32 >> 4, (be(si, 12, 1) as u16 >> 1 & 7) + 1, 0)
    } else {
        return None;
    };
    let tail = b.len().saturating_sub(1 << 16);
    let gran = (tail..b.len().saturating_sub(27)).rev().filter(|&p| &b[p..p + 4] == b"OggS" && le(b, p + 14, 4) == serial).map(|p| le(b, p + 6, 8) as i64).find(|&g| g != -1);
    let ms = gran.map_or(0, |g| (g.saturating_sub(skip).max(0) as u64).saturating_mul(1000).checked_div(rate as u64).unwrap_or(0));
    Some((rate, ch, ms))
}

// ---------------------------------------------------------------- scrittura

struct Out {
    serial: u32,
    seq: u32,
    segs: Vec<u8>,
    data: Vec<u8>,
    gran: i64,
    /// La pagina corrente comincia con il seguito di un pacchetto.
    cont: bool,
    bos: bool,
}

impl Out {
    fn flush(&mut self, v: &mut Vec<u8>, eos: bool) {
        if self.segs.is_empty() && !eos {
            return;
        }
        let at = v.len();
        v.extend(b"OggS\0");
        v.push(self.cont as u8 | (self.bos as u8) << 1 | (eos as u8) << 2);
        v.extend(self.gran.to_le_bytes());
        v.extend(self.serial.to_le_bytes());
        v.extend(self.seq.to_le_bytes());
        v.extend([0; 4]);
        v.push(self.segs.len() as u8);
        v.append(&mut self.segs);
        v.append(&mut self.data);
        let c = crc(0, &v[at..]);
        v[at + 22..at + 26].copy_from_slice(&c.to_le_bytes());
        (self.seq, self.gran, self.cont, self.bos) = (self.seq + 1, -1, false, false);
    }

    /// Aggiunge un pacchetto che finisce alla granule `gran`, girando pagina a 255 segmenti.
    fn put(&mut self, v: &mut Vec<u8>, p: &[u8], gran: i64) {
        let n = p.len() / 255 + 1;
        for i in 0..n {
            let last = i + 1 == n;
            let c = &p[i * 255..p.len().min(i * 255 + 255)];
            self.segs.push(c.len() as u8);
            self.data.extend_from_slice(c);
            if last {
                self.gran = gran;
            }
            if self.segs.len() == 255 {
                self.flush(v, false);
                self.cont = !last;
            }
        }
    }
}

/// Ogg con tracce Vorbis, Opus o FLAC; i `Meta` diventano commenti Vorbis.
pub fn mux(tracks: &[Track], packets: &[Packet], meta: &Meta) -> Result<Vec<u8>> {
    let com = write_comments(meta);
    let mut heads = Vec::new();
    for t in tracks {
        let cp = &t.codec_private;
        heads.push(match t.codec {
            Codec::Vorbis => {
                let h = xiph_split(cp).filter(|h| h.len() == 3).ok_or(Error::Corrupt)?;
                vec![h[0].to_vec(), [b"\x03vorbis", &com[..], &[1]].concat(), h[2].to_vec()]
            }
            Codec::Opus if cp.starts_with(b"OpusHead") => vec![cp.clone(), [b"OpusTags", &com[..]].concat()],
            Codec::Flac if cp.starts_with(b"fLaC") => {
                // STREAMINFO e gli altri blocchi, tranne commenti e padding; poi i nostri commenti
                let mut bl = Vec::new();
                let mut p = 4;
                while p + 4 <= cp.len() {
                    let n = be(cp, p + 1, 3) as usize;
                    let Some(d) = cp.get(p..p + 4 + n) else { break };
                    if !matches!(d[0] & 0x7F, 1 | 4) {
                        bl.push(d.to_vec());
                    }
                    p += 4 + n;
                }
                bl.push([&[4], &(com.len() as u32).to_be_bytes()[1..], &com[..]].concat());
                let last = bl.len() - 1;
                bl.iter_mut().for_each(|b| b[0] &= 0x7F);
                bl[last][0] |= 0x80;
                if bl[0][0] != 0 {
                    return Err(Error::Corrupt);
                }
                let mut first = b"\x7fFLAC\x01\x00".to_vec();
                first.extend((last as u16).to_be_bytes());
                first.extend(b"fLaC");
                first.extend(&bl[0]);
                bl[0] = first;
                bl
            }
            _ => return Err(Error::Unsupported),
        });
    }
    let mut v = Vec::new();
    let mut os: Vec<Out> = tracks.iter().map(|t| Out { serial: t.id, seq: 0, segs: vec![], data: vec![], gran: 0, cont: false, bos: true }).collect();
    for (o, h) in os.iter_mut().zip(&heads) {
        o.put(&mut v, &h[0], 0);
        o.flush(&mut v, false);
    }
    for (o, h) in os.iter_mut().zip(&heads) {
        h[1..].iter().for_each(|x| o.put(&mut v, x, 0));
        o.flush(&mut v, false);
        o.gran = -1;
    }
    let mut vorb: Vec<Option<Vorbis>> = tracks.iter().zip(&heads).map(|(t, h)| (t.codec == Codec::Vorbis).then(|| Vorbis::new(&h[0], &h[2])).flatten()).collect();
    for i in interleave(tracks, packets)? {
        let p = &packets[i];
        let k = find(tracks, p.track)?;
        let t = &tracks[k];
        let end = p.pts
            + match t.codec {
                Codec::Opus => opus_samples(&p.data) as i64 + le(&t.codec_private, 10, 2) as i64,
                Codec::Flac => flac_samples(&p.data) as i64,
                _ => vorb[k].as_mut().map_or(0, |x| x.samples(&p.data) as i64),
            };
        os[k].put(&mut v, &p.data, end);
        if os[k].data.len() >= 4096 {
            os[k].flush(&mut v, false);
        }
    }
    os.iter_mut().for_each(|o| o.flush(&mut v, true));
    Ok(v)
}
