//! `prisma`: un piccolo ffmpeg per l'host.
//!   prisma info FILE...                  formato, tracce e tag
//!   prisma convert IN OUT [-q QUALITÀ]   immagini, audio (→ wav/flac/aiff), remux video
//!                                        (mkv/webm, mp4/mov, avi, ogg, ivf, y4m); uscita dall'estensione
//!   prisma transcode IN OUT [-q QUALITÀ] video (VP8, MJPEG, PNG, I420) in HKV, audio copiato
//!   prisma frame IN OUT [-t SECONDI]     un fotogramma come immagine (PNG, JPEG...)
use prisma::container::{self as ct, Codec, Demuxed, Packet, Track};
use prisma::video::{Decoder, HkvEncoder, Movie};
use prisma::{audio, image, probe};
use std::{env, fs, process::exit};

const USO: &str = "uso: prisma info FILE... | convert IN OUT [-q 1..100] | transcode IN OUT [-q 1..100] | frame IN OUT [-t SECONDI]";

fn main() {
    let mut a: Vec<String> = env::args().skip(1).collect();
    let r = (|| {
        let q = opt(&mut a, "-q")?.map_or(Ok(None), |q| q.parse::<u8>().map(Some).map_err(|_| "qualità non valida".to_string()))?;
        let t = opt(&mut a, "-t")?.map_or(Ok(0.0), |t| t.parse::<f64>().map_err(|_| "tempo non valido".to_string()))?;
        match a.iter().map(String::as_str).collect::<Vec<_>>()[..] {
            ["info", ref files @ ..] if !files.is_empty() => files.iter().try_for_each(|f| info(f)),
            ["convert", i, o] => convert(i, o, q.unwrap_or(90)),
            ["transcode", i, o] => transcode(i, o, q.unwrap_or(prisma::video::hkv::DEFAULT_QUALITY)),
            ["frame", i, o] => frame(i, o, (t.max(0.0) * 1000.0) as u64),
            _ => Err(USO.into()),
        }
    })();
    if let Err(e) = r {
        eprintln!("prisma: {e}");
        exit(1);
    }
}

/// Toglie `-x VALORE` dagli argomenti.
fn opt(a: &mut Vec<String>, k: &str) -> Result<Option<String>, String> {
    let Some(i) = a.iter().position(|x| x == k) else { return Ok(None) };
    if i + 1 >= a.len() {
        return Err(format!("{k}: manca il valore"));
    }
    a.remove(i);
    Ok(Some(a.remove(i)))
}

fn read(f: &str) -> Result<Vec<u8>, String> {
    fs::read(f).map_err(|e| format!("{f}: {e}"))
}

fn write(i: &str, o: &str, b: &[u8]) -> Result<(), String> {
    fs::write(o, b).map_err(|e| format!("{o}: {e}"))?;
    println!("{i} → {o} ({} byte)", b.len());
    Ok(())
}

fn ext(f: &str) -> String {
    f.rsplit('.').next().unwrap_or("").to_ascii_lowercase()
}

fn ms(ms: u64) -> String {
    format!("{}:{:02}.{:03}", ms / 60_000, ms / 1000 % 60, ms % 1000)
}

fn info(f: &str) -> Result<(), String> {
    let b = read(f)?;
    let i = probe::probe(&b).ok_or(format!("{f}: formato sconosciuto"))?;
    let mut s = format!("{f}: {:?} {}", i.kind, i.format);
    if i.w > 0 {
        s += &format!(" {}x{}", i.w, i.h);
    }
    if i.rate > 0 {
        s += &format!(" {} Hz {} canali", i.rate, i.channels);
    }
    if i.ms > 0 {
        s += &format!(" {}", ms(i.ms));
    }
    if let Ok(fr) = image::decode_frames(&b) {
        if fr.len() > 1 {
            s += &format!(" {} fotogrammi", fr.len());
        }
    }
    println!("{s} ({} byte)", b.len());
    if let Ok(d) = ct::demux(&b) {
        for t in &d.tracks {
            let n = d.packets.iter().filter(|p| p.track == t.id).count();
            let mut s = format!("  traccia {}: {:?}", t.id, t.codec);
            if t.video {
                s += &format!(" {}x{}", t.w, t.h);
            } else {
                s += &format!(" {} Hz {} canali", t.rate, t.channels);
            }
            if t.duration_ms > 0 {
                s += &format!(" {}", ms(t.duration_ms));
            }
            if !t.lang.is_empty() {
                s += &format!(" [{}]", t.lang);
            }
            println!("{s}, {n} pacchetti");
        }
        let names = ["titolo", "artista", "album", "data", "commento", "genere"];
        for (k, (_, v)) in names.iter().zip(d.meta.fields()).filter(|(_, (_, v))| !v.is_empty()) {
            println!("  {k}: {v}");
        }
    }
    let t = audio::tags(&b);
    for (k, v) in [("titolo", &t.title), ("artista", &t.artist), ("album", &t.album), ("genere", &t.genre)] {
        if !v.is_empty() {
            println!("  {k}: {v}");
        }
    }
    for (k, v) in [("anno", t.year), ("traccia", t.track)] {
        if v > 0 {
            println!("  {k}: {v}");
        }
    }
    if let Some(c) = &t.cover {
        println!("  copertina: {} byte", c.len());
    }
    Ok(())
}

fn image_format(ext: &str) -> Option<image::Format> {
    use image::Format as F;
    Some(match ext {
        "png" => F::Png,
        "jpg" | "jpeg" => F::Jpeg,
        "gif" => F::Gif,
        "bmp" => F::Bmp,
        "qoi" => F::Qoi,
        "tga" => F::Tga,
        "ppm" => F::Ppm,
        "pgm" => F::Pgm,
        "pam" => F::Pam,
        "ico" => F::Ico,
        _ => return None,
    })
}

/// Unisce tracce e pacchetti nel contenitore dell'estensione.
fn mux(ext: &str, d: &Demuxed) -> Option<prisma::Result<Vec<u8>>> {
    let f = match ext {
        "mkv" | "webm" | "mka" => ct::mux_mkv,
        "mp4" | "mov" | "m4a" | "m4v" => ct::mux_mp4,
        "avi" => ct::mux_avi,
        "ogg" | "ogv" | "oga" | "opus" => ct::mux_ogg,
        "ivf" => ct::mux_ivf,
        "y4m" => ct::mux_y4m,
        _ => return None,
    };
    Some(f(&d.tracks, &d.packets, &d.meta))
}

fn convert(i: &str, o: &str, q: u8) -> Result<(), String> {
    let b = read(i)?;
    let ext = ext(o);
    let err = |e: prisma::Error| format!("{i} → {o}: {e:?}");
    let snd = match ext.as_str() {
        "wav" => Some(audio::Format::Wav),
        "flac" => Some(audio::Format::Flac),
        "aif" | "aiff" => Some(audio::Format::Aiff),
        _ => None,
    };
    let out = if let Some(f) = image_format(&ext) {
        let fr = image::decode_frames(&b).map_err(err)?;
        if fr.len() > 1 && matches!(f, image::Format::Gif | image::Format::Png) {
            image::encode_frames(&fr, f, q)
        } else {
            image::encode(&fr[0].img, f, q)
        }
        .map_err(err)?
    } else if let Some(f) = snd {
        audio::encode(&audio::decode(&b).map_err(err)?, f).map_err(err)?
    } else {
        mux(&ext, &ct::demux(&b).map_err(err)?).ok_or(format!("{o}: estensione di uscita sconosciuta"))?.map_err(err)?
    };
    write(i, o, &out)
}

/// Le tracce video che sappiamo decodificare diventano HKV; le altre si copiano.
fn transcode(i: &str, o: &str, q: u8) -> Result<(), String> {
    let b = read(i)?;
    let err = |e: prisma::Error| format!("{i} → {o}: {e:?}");
    let mut d = ct::demux(&b).map_err(err)?;
    let mut done = 0;
    for t in d.tracks.iter_mut().filter(|t| t.video) {
        let Ok(mut dec) = Decoder::new(t) else { continue };
        let mut enc = HkvEncoder::new(q);
        let mut ps: Vec<Packet> = Vec::new();
        for p in d.packets.iter().filter(|p| p.track == t.id) {
            if let Some(f) = dec.decode(&p.data).map_err(err)? {
                let data = enc.encode(&f.frame()).map_err(err)?;
                ps.push(Packet { key: data[0] & 1 == 0, data, ..p.clone() });
            }
        }
        // i pacchetti delle altre tracce restano dove sono, quelli video si sostituiscono in ordine
        let mut it = ps.into_iter();
        d.packets.retain_mut(|p| p.track != t.id || it.next().map(|n| *p = n).is_some());
        *t = Track { codec: Codec::Hkv, tag: *b"HKV1", codec_private: Vec::new(), ..t.clone() };
        done += 1;
    }
    if done == 0 {
        return Err(format!("{i}: nessuna traccia video da ricodificare"));
    }
    let ext = ext(o);
    let out = mux(&ext, &d).ok_or(format!("{o}: estensione di uscita sconosciuta"))?.map_err(err)?;
    write(i, o, &out)
}

fn frame(i: &str, o: &str, t: u64) -> Result<(), String> {
    let b = read(i)?;
    let err = |e: prisma::Error| format!("{i} → {o}: {e:?}");
    let f = image_format(&ext(o)).ok_or(format!("{o}: estensione d'immagine sconosciuta"))?;
    let mut m = Movie::open(&b).map_err(err)?;
    let img = m.frame(t).ok_or(format!("{i}: nessun fotogramma a {}", ms(t)))?;
    write(i, o, &image::encode(img, f, 90).map_err(err)?)
}
