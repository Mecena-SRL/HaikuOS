//! `prisma`: un piccolo ffmpeg per l'host.
//!   prisma info FILE...
//!   prisma convert IN OUT [-q QUALITÀ]   (formato di uscita dall'estensione)
use prisma::{audio, image, probe};
use std::{env, fs, process::exit};

fn main() {
    let a: Vec<String> = env::args().skip(1).collect();
    let r = match a.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["info", ref files @ ..] if !files.is_empty() => files.iter().try_for_each(|f| info(f)),
        ["convert", i, o] => convert(i, o, 90),
        ["convert", i, o, "-q", q] => q.parse().map_err(|_| "qualità non valida".into()).and_then(|q| convert(i, o, q)),
        _ => Err("uso: prisma info FILE... | prisma convert IN OUT [-q 1..100]".into()),
    };
    if let Err(e) = r {
        eprintln!("prisma: {e}");
        exit(1);
    }
}

fn read(f: &str) -> Result<Vec<u8>, String> {
    fs::read(f).map_err(|e| format!("{f}: {e}"))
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
        s += &format!(" {}.{:03} s", i.ms / 1000, i.ms % 1000);
    }
    if let Ok(fr) = image::decode_frames(&b) {
        if fr.len() > 1 {
            s += &format!(" {} fotogrammi", fr.len());
        }
    }
    println!("{s} ({} byte)", b.len());
    Ok(())
}

fn convert(i: &str, o: &str, q: u8) -> Result<(), String> {
    let b = read(i)?;
    let ext = o.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    let err = |e: prisma::Error| format!("{i} → {o}: {e:?}");
    use image::Format as F;
    let img = match ext.as_str() {
        "png" => Some(F::Png),
        "jpg" | "jpeg" => Some(F::Jpeg),
        "gif" => Some(F::Gif),
        "bmp" => Some(F::Bmp),
        "qoi" => Some(F::Qoi),
        "tga" => Some(F::Tga),
        "ppm" => Some(F::Ppm),
        "pgm" => Some(F::Pgm),
        "pam" => Some(F::Pam),
        "ico" => Some(F::Ico),
        _ => None,
    };
    let snd = match ext.as_str() {
        "wav" => Some(audio::Format::Wav),
        "flac" => Some(audio::Format::Flac),
        "aif" | "aiff" => Some(audio::Format::Aiff),
        _ => None,
    };
    let out = if let Some(f) = img {
        let fr = image::decode_frames(&b).map_err(err)?;
        if fr.len() > 1 && matches!(f, F::Gif | F::Png) {
            image::encode_frames(&fr, f, q)
        } else {
            image::encode(&fr[0].img, f, q)
        }
        .map_err(err)?
    } else if let Some(f) = snd {
        audio::encode(&audio::decode(&b).map_err(err)?, f).map_err(err)?
    } else if matches!(ext.as_str(), "mp4" | "mkv" | "webm" | "avi" | "mov") {
        return Err(format!("{o}: demux/remux video non ancora disponibile in prisma"));
    } else {
        return Err(format!("{o}: estensione di uscita sconosciuta"));
    };
    fs::write(o, &out).map_err(|e| format!("{o}: {e}"))?;
    println!("{i} → {o} ({} byte)", out.len());
    Ok(())
}
