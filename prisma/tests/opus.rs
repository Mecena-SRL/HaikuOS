//! Opus contro libopus: i vettori opus_*.webm (gen_opus.py) decodificati e confrontati con i
//! riferimenti .ref (RMS per blocco di 10 ms e tre blocchi esatti).
use prisma::{audio::opus::OpusDecoder, container, Error};

const B: usize = 480;
const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/");

/// Intestazione e pacchetti della traccia Opus.
fn track(f: &str) -> (Vec<u8>, Vec<Vec<u8>>) {
    let d = container::demux(&std::fs::read(format!("{DIR}{f}")).unwrap()).unwrap();
    let t = d.tracks.iter().find(|t| t.codec_private.starts_with(b"OpusHead")).expect("traccia Opus");
    let ps = d.packets.iter().filter(|p| p.track == t.id).map(|p| p.data.clone()).collect();
    (t.codec_private.clone(), ps)
}

/// Decodifica tutto, a 16 bit, e toglie il pre-skip.
fn decode(head: &[u8], ps: &[Vec<u8>]) -> (u16, Vec<i16>) {
    let mut d = OpusDecoder::new(head).unwrap();
    let mut o = Vec::new();
    for p in ps {
        let n0 = o.len();
        let n = d.decode(p, &mut o).unwrap();
        assert_eq!(o.len() - n0, n * d.channels as usize);
    }
    o.drain(..(d.pre_skip as usize * d.channels as usize).min(o.len()));
    (d.channels, o.iter().map(|x: &i32| (x.saturating_add(1 << 15) >> 16) as i16).collect())
}

fn rms(x: impl Iterator<Item = i16>) -> f64 {
    (x.map(|v| v as f64 * v as f64).sum::<f64>() / B as f64).sqrt()
}

/// SNR in dB di `a` rispetto a `r`.
fn snr(a: &[i16], r: &[i16]) -> f64 {
    let (s, e) = a.iter().zip(r).fold((0f64, 0f64), |(s, e), (&a, &r)| (s + (r as f64).powi(2), e + (a as f64 - r as f64).powi(2)));
    10.0 * ((s + 1.0) / (e + 1e-9)).log10()
}

/// Riferimento: frame, canali, RMS[blocco][canale], tre blocchi esatti.
fn reference(n: &str) -> (usize, usize, Vec<u16>, Vec<i16>) {
    let r = std::fs::read(format!("{DIR}opus_{n}.ref")).unwrap();
    let frames = u32::from_le_bytes(r[..4].try_into().unwrap()) as usize;
    let ch = u16::from_le_bytes([r[4], r[5]]) as usize;
    let w: Vec<u16> = r[6..].chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    let nr = frames / B * ch;
    (frames, ch, w[..nr].to_vec(), w[nr..].iter().map(|&v| v as i16).collect())
}

#[test]
fn vectors() {
    for n in ["celt_st", "celt_lo_st", "celt_nb", "celt_2p5", "celt_5_st", "silk_nb", "silk_mb40", "silk_wb60_st", "silk_fec", "hybrid", "hybrid_st10", "switch"] {
        let (frames, ch, rm, ex) = reference(n);
        let (head, ps) = track(&format!("opus_{n}.webm"));
        let (c, o) = decode(&head, &ps);
        assert_eq!(c as usize, ch, "{n}");
        assert!(o.len() >= frames * ch, "{n}: {} < {}", o.len() / ch, frames);
        for (b, &r) in rm.iter().enumerate() {
            let (k, c) = (b / ch, b % ch);
            let v = rms(o[k * B * ch + c..(k + 1) * B * ch].iter().step_by(ch).copied());
            assert!((v - r as f64).abs() <= (r as f64 * 0.02).max(2.0), "{n}: blocco {k} canale {c}: {v} contro {r}");
        }
        for k in 1..4 {
            let o0 = frames * k / 4 / B * B * ch;
            let (a, r) = (&o[o0..o0 + B * ch], &ex[(k - 1) * B * ch..k * B * ch]);
            let md = a.iter().zip(r).map(|(&a, &r)| (a as i32 - r as i32).abs()).max().unwrap();
            let s = snr(a, r);
            assert!(md <= 2 && s > 60.0, "{n}: blocco esatto {k}: maxdiff {md}, SNR {s:.1}");
        }
    }
}

/// Intestazione mono su flusso stereo (media dei canali) e guadagno di uscita.
#[test]
fn downmix_gain() {
    let (frames, _, _, ex) = reference("celt_st");
    let (mut head, ps) = track("opus_celt_st.webm");
    head[9] = 1;
    let (_, o) = decode(&head, &ps);
    let o0 = frames / 2 / B * B;
    let r: Vec<i16> = ex[B * 2..B * 4].chunks(2).map(|c| ((c[0] as i32 + c[1] as i32) / 2) as i16).collect();
    assert!(snr(&o[o0..o0 + B], &r) > 25.0); // libopus mescola in frequenza: non è (L+R)/2 esatto
    // -6.02 dB (Q8): metà ampiezza
    let (mut head, _) = track("opus_celt_st.webm");
    head[16..18].copy_from_slice(&(-1541i16).to_le_bytes());
    let (_, g) = decode(&head, &ps);
    let r: Vec<i16> = ex[B * 2..B * 4].iter().map(|&v| v / 2).collect();
    assert!(snr(&g[o0 * 2..(o0 + B) * 2], &r) > 40.0);
}

/// Pacchetti persi (vuoti) e altri file con Opus: niente panic, lunghezze giuste.
#[test]
fn loss_and_files() {
    for n in ["opus_hybrid.webm", "opus_silk_wb60_st.webm", "opus_celt_lo_st.webm", "ct_vp8_opus.webm", "ct_opus.ogg"] {
        let (head, ps) = track(n);
        let mut d = OpusDecoder::new(&head).unwrap();
        let mut o = Vec::new();
        for (i, p) in ps.iter().enumerate() {
            let n = d.decode(if i % 5 == 3 { &[] } else { p }, &mut o).unwrap();
            assert!(n > 0 && n <= 5760);
        }
        assert!(o.iter().any(|&v| v != 0), "{n}");
    }
}

#[test]
fn heads() {
    let mut h = *b"OpusHead\x01\x02\x38\x01\x80\xbb\0\0\0\0\0";
    assert!(OpusDecoder::new(&h).is_ok());
    h[9] = 3;
    assert!(matches!(OpusDecoder::new(&h), Err(Error::Unsupported)));
    h[9] = 2;
    h[18] = 2;
    assert!(matches!(OpusDecoder::new(&h), Err(Error::Unsupported)));
    let mut f1 = h.to_vec();
    f1[18] = 1;
    f1.extend([1, 1, 0, 1]);
    assert!(OpusDecoder::new(&f1).is_ok());
    assert!(OpusDecoder::new(&h[..10]).is_err());
}
