//! Strumenti MCP di Proiettore: ispezione dei file, montaggio (taglia, dividi, ruota…),
//! esportazione, fotogramma. Il montaggio aperto sta in `State::cinema`; i file si leggono con
//! `State::load`, quindi gli strumenti funzionano senza finestra.
use super::edit::Edit;
use super::info::{codecs, inspect, Support};
use super::player::Player;
use super::{clock, export};
use crate::json::Value;
use crate::mcp::{int, text, State, Tool};
use alloc::format;
use alloc::string::String;

fn current(s: &State) -> Result<&Edit, String> {
    s.cinema.edit.as_ref().ok_or_else(|| "nessun filmato aperto: usa proiettore_open / nothing open".into())
}

fn player(s: &State) -> Result<Player, String> {
    Player::from_edit(current(s)?.clone(), &|p| (s.load)(p))
}

fn open(s: &mut State, a: &Value) -> Result<String, String> {
    let path = text(a, "path")?;
    let b = (s.load)(path).ok_or("file illeggibile / cannot read file")?;
    let p = Player::open(path, b)?;
    let o = format!("{path}: {}\n{}", p.info().summary(), if p.playable() { "si guarda e si ascolta / playable" } else { "non si decodifica: si può solo tagliare e unire senza ricodificare / cannot decode: trim and join only" });
    s.cinema.edit = Some(p.edit.clone());
    Ok(o)
}

fn info(s: &mut State, a: &Value) -> Result<String, String> {
    let path = text(a, "path")?;
    let b = (s.load)(path).ok_or("file illeggibile / cannot read file")?;
    let i = inspect(&b).ok_or("formato non riconosciuto / unknown format")?;
    let mut o = format!("{}\t{} byte\t{}\n", i.format, i.bytes, clock(i.ms));
    if i.has_video() {
        o += &format!("immagine {}×{} a {}.{:02} fotogrammi/s\n", i.w, i.h, i.fps100 / 100, i.fps100 % 100);
    }
    for t in &i.tracks {
        let how = if t.playable { "si decodifica" } else { "solo taglio" };
        if t.video {
            o += &format!("video #{}\t{}\t{}×{}\t{how}\n", t.id, t.codec, t.w, t.h);
        } else {
            o += &format!("audio #{}\t{}\t{} Hz\t{} canali\t{}\t{how}\n", t.id, t.codec, t.rate, t.channels, t.lang);
        }
    }
    for (k, v) in i.meta.fields() {
        if !v.is_empty() {
            o += &format!("{}: {v}\n", k.to_lowercase());
        }
    }
    Ok(o)
}

fn timeline(s: &mut State, _: &Value) -> Result<String, String> {
    let e = current(s)?;
    let mut o = format!("durata {} ({} ms), rotazione {}°, riflessi: orizzontale {}, verticale {}\n", clock(e.ms()), e.ms(), e.turns as u32 * 90, e.flip_h, e.flip_v);
    for (i, c) in e.clips.iter().enumerate() {
        o += &format!("{i}\t{}\t{}–{} ms\tnel montaggio da {}\n", e.sources[c.src].0, c.from, c.to, e.start(i));
    }
    Ok(o)
}

fn edit(s: &mut State, a: &Value) -> Result<String, String> {
    let action = text(a, "action")?;
    let need = |k: &str| int(a, k).filter(|&n| n >= 0).map(|n| n as u32).ok_or_else(|| format!("manca '{k}' / missing '{k}'"));
    let mut e = current(s)?.clone();
    match action {
        "trim" => e.trim(need("from")?, need("to")?)?,
        "split" => {
            if !e.split(need("ms")?) {
                return Err("nessun punto di taglio lì / no cut point there".into());
            }
        }
        "delete" => e.delete(need("index")? as usize)?,
        "move" => e.move_clip(need("index")? as usize, need("to")? as usize)?,
        "append" => {
            let p = text(a, "path")?;
            let b = (s.load)(p).ok_or("file illeggibile / cannot read file")?;
            let i = inspect(&b).ok_or("formato non riconosciuto / unknown format")?;
            e.append(p, i.ms.max(1));
        }
        "rotate_right" => e.rotate(true),
        "rotate_left" => e.rotate(false),
        "flip_horizontal" => e.flip_horizontal(),
        "flip_vertical" => e.flip_vertical(),
        "undo" => {
            if !e.undo() {
                return Err("niente da annullare / nothing to undo".into());
            }
        }
        "redo" => {
            if !e.redo() {
                return Err("niente da ripetere / nothing to redo".into());
            }
        }
        "reset" => e.reset(),
        _ => return Err(format!("azione sconosciuta / unknown action: {action}")),
    }
    let o = format!("{} clip, {} ({} ms)", e.clips.len(), clock(e.ms()), e.ms());
    s.cinema.edit = Some(e);
    Ok(o)
}

fn save_edit(s: &mut State, a: &Value) -> Result<String, String> {
    let path = text(a, "path")?;
    let t = current(s)?.to_text();
    (s.save)(path, t.as_bytes()).then(|| format!("{path}: {} byte", t.len())).ok_or_else(|| format!("scrittura fallita / cannot write {path}"))
}

fn load_edit(s: &mut State, a: &Value) -> Result<String, String> {
    let b = (s.load)(text(a, "path")?).ok_or("file illeggibile / cannot read file")?;
    let e = Edit::from_text(core::str::from_utf8(&b).map_err(|_| "non è testo / not text")?)?;
    let o = format!("{} clip, {}", e.clips.len(), clock(e.ms()));
    s.cinema.edit = Some(e);
    Ok(o)
}

fn export_tool(s: &mut State, a: &Value) -> Result<String, String> {
    let key = a.get("preset").str().unwrap_or("originale");
    let (ext, bytes) = export::export(&player(s)?, key)?;
    let out = match a.get("out").str() {
        Some(o) => String::from(o),
        None => export::out_name(&current(s)?.sources[0].0, ext),
    };
    (s.save)(&out, &bytes).then(|| format!("{out}: {} byte", bytes.len())).ok_or_else(|| format!("scrittura fallita / cannot write {out}"))
}

fn presets(_: &mut State, _: &Value) -> Result<String, String> {
    Ok(export::PRESETS.iter().map(|p| format!("{}\t{}\t{}\n", p.key, p.label, p.desc)).collect())
}

fn frame(s: &mut State, a: &Value) -> Result<String, String> {
    let out = text(a, "out")?;
    let mut p = player(s)?;
    p.seek(int(a, "ms").unwrap_or(0).max(0) as u32);
    let img = p.frame().ok_or("nessuna immagine: codec non decodificabile o solo audio / no picture")?.clone();
    let png = prisma::image::png::encode(&img, 90);
    (s.save)(out, &png).then(|| format!("{out}: {}×{}, {} byte", img.w, img.h, png.len())).ok_or_else(|| format!("scrittura fallita / cannot write {out}"))
}

fn codecs_tool(_: &mut State, _: &Value) -> Result<String, String> {
    let mut o = String::new();
    for (name, video, sup) in codecs() {
        let how = match sup {
            Support::Play => "si guarda o si ascolta / plays",
            Support::Remux => "solo taglio e unione senza ricodifica / trim and join only",
        };
        o += &format!("{}\t{name}\t{how}\n", if video { "video" } else { "audio" });
    }
    Ok(o)
}

const PATH: &str = r#"{"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}"#;

/// Strumenti MCP di Proiettore.
pub fn tools() -> &'static [Tool] {
    &[
        Tool { name: "proiettore_open", desc: "Apre un filmato o un file audio: formato, durata, tracce, se si decodifica / Open a movie", schema: PATH, run: open },
        Tool { name: "proiettore_info", desc: "Ispettore: formato, tracce e codec, fotogrammi al secondo, tag / Inspect a file", schema: PATH, run: info },
        Tool { name: "proiettore_timeline", desc: "Le clip del montaggio aperto, durata, rotazione / Show the current edit", schema: r#"{"type":"object","properties":{}}"#, run: timeline },
        Tool { name: "proiettore_edit", desc: "Monta: trim (from,to ms), split (ms), delete (index), move (index,to), append (path), rotate_left, rotate_right, flip_horizontal, flip_vertical, undo, redo, reset / Edit", schema: r#"{"type":"object","properties":{"action":{"type":"string","enum":["trim","split","delete","move","append","rotate_left","rotate_right","flip_horizontal","flip_vertical","undo","redo","reset"]},"from":{"type":"integer"},"to":{"type":"integer"},"ms":{"type":"integer"},"index":{"type":"integer"},"path":{"type":"string"}},"required":["action"]}"#, run: edit },
        Tool { name: "proiettore_save_edit", desc: "Salva il montaggio (testo, non il filmato) / Save the edit list", schema: PATH, run: save_edit },
        Tool { name: "proiettore_load_edit", desc: "Riapre un montaggio salvato / Load an edit list", schema: PATH, run: load_edit },
        Tool { name: "proiettore_export", desc: "Esporta il montaggio: originale (senza ricodificare, qualunque codec), 1080p, 720p, 480p, flac, wav / Export", schema: r#"{"type":"object","properties":{"preset":{"type":"string","enum":["originale","1080p","720p","480p","flac","wav"]},"out":{"type":"string"}}}"#, run: export_tool },
        Tool { name: "proiettore_presets", desc: "Le preimpostazioni di esportazione / Export presets", schema: r#"{"type":"object","properties":{}}"#, run: presets },
        Tool { name: "proiettore_frame", desc: "Salva come PNG il fotogramma del montaggio a 'ms' / Save a frame as PNG", schema: r#"{"type":"object","properties":{"ms":{"type":"integer"},"out":{"type":"string"}},"required":["out"]}"#, run: frame },
        Tool { name: "proiettore_codecs", desc: "Quali codec si decodificano e quali solo si tagliano / Codec support table", schema: r#"{"type":"object","properties":{}}"#, run: codecs_tool },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::parse;

    fn call(s: &mut State, f: fn(&mut State, &Value) -> Result<String, String>, a: &str) -> Result<String, String> {
        f(s, &parse(a).unwrap())
    }

    #[test]
    fn open_edit_export_frame() {
        let mut s = State::default();
        s.load = |p| match p {
            "/a.mkv" | "/b.mkv" => Some(super::super::tests::sample(1000, 10)),
            "/edit.txt" => Some(b"proiettore 1\nsrc\t/a.mkv\t900\nclip\t0\t100\t500\nturns\t0\nflip\t0\t0\n".to_vec()),
            _ => None,
        };
        // lo stato di prova accumula in un file solo: il minimo per verificare i byte
        s.save = |p, b| {
            assert!(p == "/a (montato).mkv" || p.ends_with(".png") || p == "/e.txt" || p == "/out.flac", "{p}");
            assert!(!b.is_empty());
            true
        };
        assert!(call(&mut s, timeline, "{}").is_err(), "niente aperto");
        let o = call(&mut s, open, r#"{"path":"/a.mkv"}"#).unwrap();
        assert!(o.contains("HKV") && o.contains("si guarda"), "{o}");
        assert!(call(&mut s, open, r#"{"path":"/zz"}"#).is_err());
        assert!(call(&mut s, info, r#"{"path":"/a.mkv"}"#).unwrap().contains("64×48 a 10."));
        call(&mut s, edit, r#"{"action":"trim","from":200,"to":800}"#).unwrap();
        call(&mut s, edit, r#"{"action":"split","ms":300}"#).unwrap();
        assert!(call(&mut s, edit, r#"{"action":"split","ms":300}"#).is_err());
        call(&mut s, edit, r#"{"action":"append","path":"/b.mkv"}"#).unwrap();
        call(&mut s, edit, r#"{"action":"rotate_right"}"#).unwrap();
        let t = call(&mut s, timeline, "{}").unwrap();
        assert!(t.contains("rotazione 90°") && t.matches('\n').count() >= 4, "{t}");
        call(&mut s, edit, r#"{"action":"undo"}"#).unwrap();
        call(&mut s, edit, r#"{"action":"move","index":2,"to":0}"#).unwrap();
        assert!(call(&mut s, edit, r#"{"action":"boh"}"#).is_err());
        assert!(call(&mut s, edit, r#"{"action":"trim","from":5}"#).is_err());
        assert!(call(&mut s, save_edit, r#"{"path":"/e.txt"}"#).is_ok());
        // esporta in originale (cuce due file uguali) e in solo audio
        assert!(call(&mut s, export_tool, r#"{"preset":"originale"}"#).unwrap().starts_with("/a (montato).mkv"));
        assert!(call(&mut s, export_tool, r#"{"preset":"flac","out":"/out.flac"}"#).is_ok());
        assert!(call(&mut s, export_tool, r#"{"preset":"zzz"}"#).is_err());
        assert!(call(&mut s, frame, r#"{"ms":100,"out":"/f.png"}"#).unwrap().contains("64×48"));
        // un montaggio salvato si riapre
        call(&mut s, load_edit, r#"{"path":"/edit.txt"}"#).unwrap();
        assert_eq!(current(&s).unwrap().ms(), 400);
        assert!(call(&mut s, presets, "{}").unwrap().contains("originale"));
        let c = call(&mut s, codecs_tool, "{}").unwrap();
        assert!(c.contains("video\tMPEG-4\tsolo taglio") && c.contains("video\tAV1\tsi guarda") && c.contains("video\tH.265\tsi guarda") && c.contains("video\tH.264\tsi guarda") && c.contains("video\tVP8\tsi guarda") && c.contains("audio\tMP3\tsi guarda"), "{c}");
    }
}
