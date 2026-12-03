//! Strumenti MCP di Moviola: tutto quello che si fa dalla finestra.
use super::render::{self, Library};
use super::*;
use crate::json::Value;
use crate::mcp::{field, int, text, State, Tool};

fn as_text(v: &Value) -> Option<String> {
    match v {
        Value::Str(s) => Some(s.clone()),
        Value::Num(n) if *n == (*n as i64) as f64 => Some(format!("{}", *n as i64)),
        Value::Num(n) => Some(format!("{n}")),
        Value::Bool(b) => Some(String::from(if *b { "1" } else { "0" })),
        Value::Arr(a) => Some(a.iter().filter_map(as_text).collect::<Vec<_>>().join(",")),
        _ => None,
    }
}
fn ms(a: &Value, k: &str) -> Option<u32> {
    int(a, k).map(|v| v.clamp(0, u32::MAX as i64) as u32)
}
fn idx(len: usize, a: &Value, k: &str) -> Result<usize, String> {
    let i = int(a, k).ok_or_else(|| format!("manca '{k}' / missing '{k}'"))?;
    (0..len as i64).contains(&i).then_some(i as usize).ok_or_else(|| format!("{k} {i} fuori intervallo / out of range"))
}
fn lib(s: &State) -> Library {
    Library::new(s.load)
}
/// Durata utile di una sorgente: quella del file, o 4 s per foto e sfondi.
fn span(s: &State, src: &str, from: Option<u32>, to: Option<u32>) -> Result<(u32, u32, bool), String> {
    let len = render::length(&mut lib(s), src).ok_or_else(|| format!("sorgente introvabile / source not found: {src}"))?;
    let still = len == 0;
    let from = from.unwrap_or(0);
    let to = to.unwrap_or(if still { from + 4000 } else { len });
    if to <= from {
        return Err("intervallo vuoto / empty range".into());
    }
    Ok((from, to, still && !src.starts_with("gen:")))
}

fn new(s: &mut State, a: &Value) -> Result<String, String> {
    let name = field(a.get("name").str().unwrap_or("Il mio film"), "")?;
    s.project = match a.get("template").str() {
        Some(t) => trailer::build(name, trailer::find(t).ok_or_else(|| format!("modello sconosciuto / unknown template: {t}"))?, Vec::new()),
        None => Project::new(name),
    };
    Ok(format!("nuovo progetto / new project: {name}"))
}
fn open(s: &mut State, a: &Value) -> Result<String, String> {
    let p = text(a, "path")?;
    let b = (s.load)(p).ok_or_else(|| format!("non leggo / cannot read {p}"))?;
    s.project = Project::from_text(core::str::from_utf8(&b).map_err(|_| "non è testo / not text")?)?;
    show(s, a)
}
fn save(s: &mut State, a: &Value) -> Result<String, String> {
    let p = text(a, "path")?;
    (s.save)(p, s.project.to_text().as_bytes()).then(|| format!("salvato / saved {p}")).ok_or_else(|| format!("non scrivo / cannot write {p}"))
}

fn show(s: &mut State, _: &Value) -> Result<String, String> {
    let p = &s.project;
    let st = p.starts();
    let mut o = format!("{} — {} clip, {}\n", if p.name.is_empty() { "Senza titolo" } else { &p.name }, p.clips.len(), mmss(p.ms()));
    if let Some(t) = &p.trailer {
        let (v, done) = trailer::shots(p);
        o += &format!("trailer {} ({}/{} inquadrature)\n", trailer::TEMPLATES[t.template as usize].label, done, v.len());
        for (i, (k, l)) in trailer::FIELDS.iter().enumerate() {
            o += &format!("  {k} ({l}): {}\n", t.fields.get(i).map_or("", |s| s.as_str()));
        }
    }
    for (i, c) in p.clips.iter().enumerate() {
        o += &format!("clip {i}\t@{}\t{}\t{}–{} ms\t{}\n", st[i], c.src, c.from, c.to, c.line().split('\t').skip(4).collect::<Vec<_>>().join(" "));
    }
    for (i, v) in p.overs.iter().enumerate() {
        o += &format!("over {i}\t@{}\t{}\t{}\t{}–{} ms\n", p.abs(v.anchor, v.off), MODES[v.mode as usize].0, v.src, v.from, v.to);
    }
    for (i, t) in p.titles.iter().enumerate() {
        o += &format!("title {i}\t@{}\t{} ms\t{}\t{}\t{}\n", p.abs(t.anchor, t.off), t.len, STYLES[t.style as usize].0, p.fill(&t.text), p.fill(&t.sub));
    }
    for (i, v) in p.sounds.iter().enumerate() {
        o += &format!("sound {i}\t@{}\t{}\t{}\t{}–{} ms\tvol {}{}\n", p.abs(v.anchor, v.off), SOUNDS[v.kind as usize].0, v.src, v.from, v.to, v.vol, if v.duck { " duck" } else { "" });
    }
    if !p.music.is_empty() {
        o += &format!("music\t{}\tvol {}\n", p.music, p.music_vol);
    }
    Ok(o)
}

fn catalog(_: &mut State, _: &Value) -> Result<String, String> {
    let list = |l: &[(&str, &str)]| l.iter().map(|(k, v)| format!("{k} ({v})")).collect::<Vec<_>>().join(", ");
    let tpl: Vec<String> = trailer::TEMPLATES.iter().map(|t| format!("{} ({}: {})", t.key, t.label, t.desc)).collect();
    Ok(format!(
        "transitions: {}\nmodes: {}\ntitle styles: {}\nfilters: {}\nsound kinds: {}\ngenerated clips (gen:): {}\nsound effects (sfx:): {}\nmusic (music:): {}\ntrailer templates: {}\ntrailer fields: {}\nclip keys: from to speed freeze rev vol fin fout mute stab exp con sat temp tint auto filter kb tr trms\nover keys: off from to mode vol pip; title keys: off len style text sub; sound keys: off from to vol fin fout duck kind; project keys: name music music_vol duck",
        list(&TRANSITIONS),
        list(&MODES),
        list(&STYLES),
        list(&FILTERS),
        list(&SOUNDS),
        list(&gen::CLIPS),
        list(&gen::SFX),
        list(&gen::MUSIC),
        tpl.join(", "),
        list(&trailer::FIELDS)
    ))
}

fn add(s: &mut State, a: &Value) -> Result<String, String> {
    let src = field(text(a, "src").or_else(|_| text(a, "path"))?, "")?;
    let (from, to, photo) = span(s, src, ms(a, "from"), ms(a, "to"))?;
    let mut c = Clip::new(src, from, to);
    if photo {
        c.kb = Some([FULL, [80, 80, 840, 840]]);
    }
    s.project.snap();
    let i = s.project.insert(int(a, "at").map_or(usize::MAX, |v| v.max(0) as usize), c);
    Ok(format!("clip {i}: {src} {from}–{to} ms"))
}
fn trim(s: &mut State, a: &Value) -> Result<String, String> {
    let i = idx(s.project.clips.len(), a, "index")?;
    s.project.snap();
    let c = &mut s.project.clips[i];
    if let Some(v) = ms(a, "to") {
        c.set("to", &format!("{v}"))?;
    }
    if let Some(v) = ms(a, "from") {
        c.set("from", &format!("{v}"))?;
    }
    Ok(format!("clip {i}: {}–{} ms", c.from, c.to))
}
fn moveto(s: &mut State, a: &Value) -> Result<String, String> {
    let i = idx(s.project.clips.len(), a, "index")?;
    let to = int(a, "to").ok_or("manca 'to' / missing 'to'")?.max(0) as usize;
    s.project.snap();
    s.project.move_clip(i, to);
    Ok(format!("clip {i} → {}", to.min(s.project.clips.len() - 1)))
}
fn remove(s: &mut State, a: &Value) -> Result<String, String> {
    let i = idx(s.project.clips.len(), a, "index")?;
    s.project.snap();
    Ok(format!("tolta / removed {}", s.project.remove(i).src))
}
fn split(s: &mut State, a: &Value) -> Result<String, String> {
    let t = ms(a, "t").ok_or("manca 't' / missing 't'")?;
    let before = s.project.clone();
    s.project.snap();
    s.project.split(t).map(|j| format!("divisa: nuova clip {j} / split")).inspect_err(|_| s.project = before)
}
fn detach(s: &mut State, a: &Value) -> Result<String, String> {
    let i = idx(s.project.clips.len(), a, "index")?;
    let before = s.project.clone();
    s.project.snap();
    s.project.detach(i).map(|k| format!("audio staccato: sound {k} / detached")).inspect_err(|_| s.project = before)
}

fn set(s: &mut State, a: &Value) -> Result<String, String> {
    let what = text(a, "what")?;
    let Value::Obj(props) = a.get("props") else {
        return Err("manca 'props' (oggetto) / missing 'props' object".into());
    };
    let mut p = s.project.clone();
    for (k, v) in props {
        let v = as_text(v).ok_or_else(|| format!("{k}: valore non valido / bad value"))?;
        match what {
            "project" => p.set(k, &v)?,
            "clip" => {
                let i = idx(p.clips.len(), a, "index")?;
                p.clips[i].set(k, &v)?
            }
            "over" => {
                let i = idx(p.overs.len(), a, "index")?;
                p.overs[i].set(k, &v)?
            }
            "title" => {
                let i = idx(p.titles.len(), a, "index")?;
                p.titles[i].set(k, &v)?
            }
            "sound" => {
                let i = idx(p.sounds.len(), a, "index")?;
                p.sounds[i].set(k, &v)?
            }
            _ => return Err(format!("'what' sconosciuto / unknown: {what}")),
        }
    }
    s.project.snap();
    p.hist = core::mem::take(&mut s.project.hist);
    s.project = p;
    Ok(format!("{what}: {} proprietà / properties set", props.len()))
}

fn connect(s: &mut State, a: &Value) -> Result<String, String> {
    let src = field(text(a, "src")?, "")?;
    let mode = pick(&MODES, a.get("mode").str().unwrap_or("cutaway"))?;
    let (from, to, _) = span(s, src, ms(a, "from"), ms(a, "to"))?;
    s.project.snap();
    let i = s.project.connect(ms(a, "t").unwrap_or(0), src, from, to, mode);
    Ok(format!("over {i}: {} {src}", MODES[mode as usize].1))
}
fn title(s: &mut State, a: &Value) -> Result<String, String> {
    let style = pick(&STYLES, a.get("style").str().unwrap_or("center"))?;
    let (t, sub) = (field(text(a, "text")?, "")?, field(a.get("sub").str().unwrap_or(""), "")?);
    s.project.snap();
    let i = s.project.title(ms(a, "t").unwrap_or(0), ms(a, "len").unwrap_or(3000), style, t, sub);
    Ok(format!("title {i}: {} «{t}»", STYLES[style as usize].1))
}
fn sound(s: &mut State, a: &Value) -> Result<String, String> {
    let src = field(text(a, "src")?, "")?;
    let kind = pick(&SOUNDS, a.get("kind").str().unwrap_or(if src.starts_with("sfx:") { "sfx" } else { "music" }))?;
    let (from, to, _) = span(s, src, ms(a, "from"), ms(a, "to"))?;
    s.project.snap();
    let i = s.project.sound(ms(a, "t").unwrap_or(0), src, from, to, kind);
    Ok(format!("sound {i}: {} {src}", SOUNDS[kind as usize].1))
}
fn delete(s: &mut State, a: &Value) -> Result<String, String> {
    let what = text(a, "what")?;
    let p = &mut s.project;
    let n = match what {
        "over" => p.overs.len(),
        "title" => p.titles.len(),
        "sound" => p.sounds.len(),
        _ => return Err(format!("'what' sconosciuto / unknown: {what}")),
    };
    let i = idx(n, a, "index")?;
    p.snap();
    match what {
        "over" => _ = p.overs.remove(i),
        "title" => _ = p.titles.remove(i),
        _ => _ = p.sounds.remove(i),
    }
    Ok(format!("tolto / removed {what} {i}"))
}
fn music(s: &mut State, a: &Value) -> Result<String, String> {
    let src = field(text(a, "src")?, "")?;
    if src != "none" && render::length(&mut lib(s), src).is_none() {
        return Err(format!("sorgente introvabile / source not found: {src}"));
    }
    s.project.snap();
    s.project.set("music", src)?;
    if let Some(v) = int(a, "volume") {
        s.project.set("music_vol", &format!("{v}"))?;
    }
    Ok(format!("musica / music: {src}"))
}

fn make_trailer(s: &mut State, a: &Value) -> Result<String, String> {
    let t = text(a, "template")?;
    let k = trailer::find(t).ok_or_else(|| format!("modello sconosciuto / unknown template: {t}"))?;
    let fields = trailer::FIELDS.iter().map(|(f, _)| a.get("fields").get(f).str().map_or(Ok(String::new()), |v| field(v, "").map(String::from))).collect::<Result<Vec<_>, _>>()?;
    let name = field(a.get("name").str().unwrap_or(trailer::TEMPLATES[k as usize].label), "")?;
    s.project = trailer::build(name, k, fields);
    show(s, a)
}
fn outline(s: &mut State, a: &Value) -> Result<String, String> {
    let f = text(a, "field")?;
    let i = trailer::FIELDS.iter().position(|(k, l)| *k == f || l.eq_ignore_ascii_case(f)).ok_or_else(|| format!("campo sconosciuto / unknown field: {f}"))?;
    let v = field(text(a, "value")?, "")?;
    s.project.snap();
    let t = s.project.trailer.as_mut().ok_or("non è un trailer / not a trailer")?;
    t.fields.resize(trailer::FIELDS.len(), String::new());
    t.fields[i] = v.into();
    Ok(format!("{}: {v}", trailer::FIELDS[i].1))
}
fn fill_shot(s: &mut State, a: &Value) -> Result<String, String> {
    let (v, _) = trailer::shots(&s.project);
    let n = idx(v.len(), a, "shot")?;
    let src = field(text(a, "src")?, "")?;
    let (from, _, photo) = span(s, src, ms(a, "from"), None)?;
    s.project.snap();
    trailer::fill(&mut s.project, v[n], src, from, photo)?;
    Ok(format!("inquadratura {n}: {src}"))
}
fn undo(s: &mut State, a: &Value) -> Result<String, String> {
    let redo = matches!(a.get("redo"), Value::Bool(true));
    s.project.undo(!redo).then(|| String::from(if redo { "ripetuto / redone" } else { "annullato / undone" })).ok_or_else(|| "niente da fare / nothing to do".into())
}

fn frame(s: &mut State, a: &Value) -> Result<String, String> {
    let out = text(a, "out")?;
    let (w, h) = (ms(a, "w").unwrap_or(640).clamp(16, 3840), ms(a, "h").unwrap_or(360).clamp(16, 2160));
    let img = render::frame(&s.project, ms(a, "t").unwrap_or(0), w, h, &mut lib(s));
    let fmt = if out.to_ascii_lowercase().ends_with(".jpg") || out.to_ascii_lowercase().ends_with(".jpeg") { prisma::image::Format::Jpeg } else { prisma::image::Format::Png };
    let b = prisma::image::encode(&img, fmt, 90).map_err(|e| format!("{e:?}"))?;
    (s.save)(out, &b).then(|| format!("fotogramma / frame → {out}")).ok_or_else(|| format!("non scrivo / cannot write {out}"))
}
fn export(s: &mut State, a: &Value) -> Result<String, String> {
    let out = text(a, "out")?;
    if s.project.clips.is_empty() {
        return Err("progetto vuoto / empty project".into());
    }
    let d = super::export::Options::default();
    let o = super::export::Options {
        w: ms(a, "w").unwrap_or(d.w),
        h: ms(a, "h").unwrap_or(d.h),
        fps: ms(a, "fps").unwrap_or(d.fps),
        quality: int(a, "quality").map_or(d.quality, |q| q.clamp(1, 100) as u8),
        mp4: out.to_ascii_lowercase().ends_with(".mp4"),
        flac: a.get("audio").str() != Some("pcm"),
    };
    let b = super::export::export(&s.project, &mut lib(s), o)?;
    (s.save)(out, &b).then(|| format!("esportato / exported {out}: {} KB, {}", b.len() / 1024, mmss(s.project.ms()))).ok_or_else(|| format!("non scrivo / cannot write {out}"))
}

const NONE: &str = r#"{"type":"object","properties":{}}"#;

pub fn tools() -> &'static [Tool] {
    &[
        Tool { name: "moviola_new", desc: "Nuovo progetto vuoto (o trailer con 'template') / New project", schema: r#"{"type":"object","properties":{"name":{"type":"string"},"template":{"type":"string"}}}"#, run: new },
        Tool { name: "moviola_open", desc: "Apre un file .moviola / Open a project", schema: r#"{"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}"#, run: open },
        Tool { name: "moviola_save", desc: "Salva il progetto in .moviola / Save the project", schema: r#"{"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}"#, run: save },
        Tool { name: "moviola_show", desc: "Mostra trama, elementi collegati, musica, trailer / Show the project", schema: NONE, run: show },
        Tool { name: "moviola_catalog", desc: "Elenca transizioni, modi, stili dei titoli, filtri, clip ed effetti generati, modelli di trailer, chiavi delle proprietà / List everything available", schema: NONE, run: catalog },
        Tool { name: "moviola_add", desc: "Aggiunge una clip alla trama (file, foto con Ken Burns, o gen:<nome>); 'at' = posizione / Add a clip", schema: r#"{"type":"object","properties":{"src":{"type":"string"},"from":{"type":"integer"},"to":{"type":"integer"},"at":{"type":"integer"}},"required":["src"]}"#, run: add },
        Tool { name: "moviola_trim", desc: "Cambia inizio e fine (ms della sorgente) di una clip / Trim a clip", schema: r#"{"type":"object","properties":{"index":{"type":"integer"},"from":{"type":"integer"},"to":{"type":"integer"}},"required":["index"]}"#, run: trim },
        Tool { name: "moviola_move", desc: "Sposta una clip nella trama (gli elementi collegati la seguono) / Reorder a clip", schema: r#"{"type":"object","properties":{"index":{"type":"integer"},"to":{"type":"integer"}},"required":["index","to"]}"#, run: moveto },
        Tool { name: "moviola_remove", desc: "Toglie una clip della trama e i suoi elementi collegati / Remove a clip", schema: r#"{"type":"object","properties":{"index":{"type":"integer"}},"required":["index"]}"#, run: remove },
        Tool { name: "moviola_split", desc: "Divide la clip sotto l'istante t (ms) / Split at t", schema: r#"{"type":"object","properties":{"t":{"type":"integer"}},"required":["t"]}"#, run: split },
        Tool { name: "moviola_detach", desc: "Stacca l'audio di una clip in un suono collegato / Detach audio", schema: r#"{"type":"object","properties":{"index":{"type":"integer"}},"required":["index"]}"#, run: detach },
        Tool { name: "moviola_set", desc: "Cambia proprietà (stesse chiavi del file, vedi moviola_catalog) di clip, over, title, sound o project: velocità, al contrario, fermo immagine, volume, dissolvenze, colore, filtro, Ken Burns, transizione, stabilizzazione... / Set properties", schema: r#"{"type":"object","properties":{"what":{"type":"string","enum":["clip","over","title","sound","project"]},"index":{"type":"integer"},"props":{"type":"object"}},"required":["what","props"]}"#, run: set },
        Tool { name: "moviola_connect", desc: "Collega un video sopra la trama all'istante t: cutaway, pip, split, side, green, blue / Connect an overlay clip", schema: r#"{"type":"object","properties":{"src":{"type":"string"},"t":{"type":"integer"},"from":{"type":"integer"},"to":{"type":"integer"},"mode":{"type":"string"}},"required":["src"]}"#, run: connect },
        Tool { name: "moviola_title", desc: "Aggiunge un titolo animato all'istante t (stile, testo, sottotitolo; '|' va a capo nei titoli di coda) / Add a title", schema: r#"{"type":"object","properties":{"t":{"type":"integer"},"len":{"type":"integer"},"style":{"type":"string"},"text":{"type":"string"},"sub":{"type":"string"}},"required":["text"]}"#, run: title },
        Tool { name: "moviola_sound", desc: "Aggiunge un suono all'istante t: file, sfx:<nome>, music:<nome>; kind audio|music|sfx|voice / Add a sound", schema: r#"{"type":"object","properties":{"src":{"type":"string"},"t":{"type":"integer"},"from":{"type":"integer"},"to":{"type":"integer"},"kind":{"type":"string"}},"required":["src"]}"#, run: sound },
        Tool { name: "moviola_delete", desc: "Toglie un over, title o sound / Delete a connected item", schema: r#"{"type":"object","properties":{"what":{"type":"string","enum":["over","title","sound"]},"index":{"type":"integer"}},"required":["what","index"]}"#, run: delete },
        Tool { name: "moviola_music", desc: "Musica di sottofondo (file, music:<nome> o none) e volume / Background music", schema: r#"{"type":"object","properties":{"src":{"type":"string"},"volume":{"type":"integer"}},"required":["src"]}"#, run: music },
        Tool { name: "moviola_trailer", desc: "Nuovo trailer da un modello, con i campi dello schema (titolo, studio, data, protagonista, regia) / New trailer", schema: r#"{"type":"object","properties":{"template":{"type":"string"},"name":{"type":"string"},"fields":{"type":"object"}},"required":["template"]}"#, run: make_trailer },
        Tool { name: "moviola_outline", desc: "Cambia un campo dello schema del trailer / Edit a trailer outline field", schema: r#"{"type":"object","properties":{"field":{"type":"string"},"value":{"type":"string"}},"required":["field","value"]}"#, run: outline },
        Tool { name: "moviola_fill", desc: "Riempie l'inquadratura n del trailer con un file / Fill a trailer shot", schema: r#"{"type":"object","properties":{"shot":{"type":"integer"},"src":{"type":"string"},"from":{"type":"integer"}},"required":["shot","src"]}"#, run: fill_shot },
        Tool { name: "moviola_undo", desc: "Annulla l'ultima modifica (redo: true per ripetere) / Undo or redo", schema: r#"{"type":"object","properties":{"redo":{"type":"boolean"}}}"#, run: undo },
        Tool { name: "moviola_frame", desc: "Salva in PNG o JPEG il fotogramma all'istante t / Render a frame to an image", schema: r#"{"type":"object","properties":{"t":{"type":"integer"},"out":{"type":"string"},"w":{"type":"integer"},"h":{"type":"integer"}},"required":["out"]}"#, run: frame },
        Tool { name: "moviola_export", desc: "Esporta il filmato in MKV o MP4 (video HKV, audio FLAC o PCM) / Export the movie", schema: r#"{"type":"object","properties":{"out":{"type":"string"},"w":{"type":"integer"},"h":{"type":"integer"},"fps":{"type":"integer"},"quality":{"type":"integer"},"audio":{"type":"string","enum":["flac","pcm"]}},"required":["out"]}"#, run: export },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::parse;

    fn call(s: &mut State, f: fn(&mut State, &Value) -> Result<String, String>, j: &str) -> Result<String, String> {
        f(s, &parse(j).unwrap())
    }

    #[test]
    fn editing_by_tools() {
        let mut s = State::default();
        call(&mut s, new, r#"{"name":"Gita"}"#).unwrap();
        assert!(call(&mut s, add, r#"{"src":"nessuno.mp4"}"#).is_err());
        call(&mut s, add, r#"{"src":"gen:bars","to":3000}"#).unwrap();
        call(&mut s, add, r#"{"src":"gen:countdown"}"#).unwrap();
        assert_eq!(s.project.clips[1].to, 5000);
        call(&mut s, moveto, r#"{"index":1,"to":0}"#).unwrap();
        call(&mut s, split, r#"{"t":1000}"#).unwrap();
        assert_eq!(s.project.clips.len(), 3);
        call(&mut s, set, r#"{"what":"clip","index":2,"props":{"speed":50,"filter":"sepia","tr":"wipe","rev":true}}"#).unwrap();
        assert!(call(&mut s, set, r#"{"what":"clip","index":2,"props":{"boh":1}}"#).is_err());
        assert_eq!(s.project.clips[2].dur(), 6000);
        call(&mut s, title, r#"{"text":"Ciao","style":"lower","t":500}"#).unwrap();
        call(&mut s, connect, r#"{"src":"gen:green","t":2000,"to":1000,"mode":"green"}"#).unwrap();
        call(&mut s, sound, r#"{"src":"sfx:ding","t":100}"#).unwrap();
        call(&mut s, music, r#"{"src":"music:sereno","volume":40}"#).unwrap();
        call(&mut s, set, r#"{"what":"sound","index":0,"props":{"duck":true}}"#).unwrap();
        let shown = call(&mut s, show, "{}").unwrap();
        assert!(shown.contains("lower") && shown.contains("green") && shown.contains("sfx:ding"), "{shown}");
        call(&mut s, delete, r#"{"what":"title","index":0}"#).unwrap();
        assert!(s.project.titles.is_empty());
        call(&mut s, undo, "{}").unwrap();
        assert_eq!(s.project.titles.len(), 1);
        call(&mut s, undo, r#"{"redo":true}"#).unwrap();
        assert!(s.project.titles.is_empty());
        assert!(call(&mut s, catalog, "{}").unwrap().contains("blockbuster"));
        assert!(call(&mut s, detach, r#"{"index":0}"#).is_ok());
    }

    #[test]
    fn trailer_by_tools() {
        let mut s = State::default();
        call(&mut s, make_trailer, r#"{"template":"noir","fields":{"studio":"Haiku Film","titolo":"La pioggia"}}"#).unwrap();
        call(&mut s, outline, r#"{"field":"regia","value":"M. Rossi"}"#).unwrap();
        call(&mut s, fill_shot, r#"{"shot":0,"src":"gen:sky"}"#).unwrap();
        let o = call(&mut s, show, "{}").unwrap();
        assert!(o.contains("1/") && o.contains("M. Rossi") && o.contains("La pioggia"), "{o}");
        assert!(call(&mut s, outline, r#"{"field":"boh","value":"x"}"#).is_err());
    }
}
