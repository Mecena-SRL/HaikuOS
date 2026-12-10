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
        "transitions: {}\nmodes: {}\ntitle styles: {}\nfilters: {}\nsound kinds: {}\ngenerated clips (gen:): {}\nsound effects (sfx:): {}\nmusic (music:): {}\ntrailer templates: {}\ntrailer fields: {}\nclip keys: from to speed freeze rev vol fin fout mute stab exp con sat temp tint auto filter kb tr trms ramp keys node ain aout\nover keys: off from to mode vol pip lane keys; title keys: off len style text sub; sound keys: off from to vol fin fout duck kind lane; project keys: name music music_vol duck\nkeyframe params: {}; curves: {}; marker colours: {}\nLUTs: {}\nscopes: {}\nmixer buses: {}\nexport presets: {}",
        list(&TRANSITIONS),
        list(&MODES),
        list(&STYLES),
        list(&FILTERS),
        list(&SOUNDS),
        list(&gen::CLIPS),
        list(&gen::SFX),
        list(&gen::MUSIC),
        tpl.join(", "),
        list(&trailer::FIELDS),
        list(&pro::PARAMS.map(|p| (p.0, p.1))),
        list(&pro::CURVES),
        list(&pro::COLORS.map(|c| (c.0, c.1))),
        list(&super::grade::BUILTIN.map(|b| (b.0, b.1))),
        list(&super::grade::SCOPES),
        list(&super::mixer::BUSES),
        super::export::PRESETS.iter().map(|p| format!("{} ({}: {})", p.key, p.label, p.desc)).collect::<Vec<_>>().join(", ")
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
    use super::export::{preset, Exporter, Options, Out};
    let out = text(a, "out")?;
    if s.project.clips.is_empty() {
        return Err("progetto vuoto / empty project".into());
    }
    let low = out.to_ascii_lowercase();
    let d = match a.get("preset").str() {
        Some(k) => preset(k).ok_or_else(|| format!("preimpostazione sconosciuta / unknown preset: {k}"))?.options(),
        None if low.ends_with(".wav") => Options { out: Out::Wav, ..Options::default() },
        None if low.ends_with(".flac") => Options { out: Out::Flac, ..Options::default() },
        None => Options { mp4: low.ends_with(".mp4"), flac: a.get("audio").str() != Some("pcm"), ..Options::default() },
    };
    let o = Options {
        w: ms(a, "w").unwrap_or(d.w),
        h: ms(a, "h").unwrap_or(d.h),
        fps: ms(a, "fps").unwrap_or(d.fps),
        quality: int(a, "quality").map_or(d.quality, |q| q.clamp(1, 100) as u8),
        from: ms(a, "from").unwrap_or(0),
        to: ms(a, "to").unwrap_or(0),
        ..d
    };
    let files = Exporter::new(&s.project, o).output(&s.project, &mut lib(s))?;
    let mut kb = 0;
    for (name, b) in &files {
        // la sequenza PNG: out è la cartella, un file per fotogramma
        let path = if o.out == Out::Png { format!("{}/{name}", out.trim_end_matches('/')) } else { out.into() };
        if !(s.save)(&path, b) {
            return Err(format!("non scrivo / cannot write {path}"));
        }
        kb += b.len() / 1024;
    }
    Ok(format!("esportato / exported {out}: {} file, {kb} KB, {}", files.len(), mmss(s.project.ms())))
}

// ---------------------------------------------------------------- Pro

fn edit3(s: &mut State, a: &Value) -> Result<String, String> {
    let src = field(text(a, "src")?, "")?;
    let len = render::length(&mut lib(s), src).ok_or_else(|| format!("sorgente introvabile / source not found: {src}"))?;
    let how = pro::How::from(pick(&pro::HOWS, a.get("how").str().unwrap_or("overwrite"))?);
    let rin = ms(a, "rec_in").unwrap_or(s.project.ms());
    let (from, to, speed) = pro::points(ms(a, "src_in").unwrap_or(0), ms(a, "src_out"), rin, ms(a, "rec_out"), len);
    let mut c = Clip::new(src, from, to);
    c.speed = speed;
    if len == 0 && !src.starts_with("gen:") {
        c.kb = Some([FULL, [80, 80, 840, 840]]);
    }
    s.project.snap();
    let i = s.project.edit3(c, rin, how);
    Ok(format!("{} → clip {i} @{} ({}–{} ms, {}%)", pro::HOWS[how as usize].1, s.project.starts()[i], from, to, speed))
}
fn tweak(s: &mut State, a: &Value) -> Result<String, String> {
    let op = text(a, "op")?;
    let i = idx(s.project.clips.len(), a, "index")?;
    let d = int(a, "delta").ok_or("manca 'delta' (ms) / missing 'delta'")?.clamp(-3_600_000, 3_600_000) as i32;
    let max = |s: &State, i: usize| render::length(&mut lib(s), &s.project.clips[i].src).unwrap_or(0);
    let before = s.project.clone();
    s.project.snap();
    let r = match op {
        "ripple" => s.project.ripple(i, a.get("end").str() != Some("start") && !matches!(a.get("end"), Value::Bool(false)), d, max(s, i)),
        "roll" => s.project.roll(i, d, if i > 0 { max(s, i - 1) } else { 0 }),
        "slip" => s.project.slip(i, d, max(s, i)),
        "slide" => s.project.slide(i, d, if i > 0 { max(s, i - 1) } else { 0 }),
        "blade" => s.project.split(s.project.starts()[i] + d.max(0) as u32).map(|_| ()),
        _ => Err(format!("op sconosciuta / unknown op: {op} (ripple, roll, slip, slide, blade)")),
    };
    r.map(|_| format!("{op}: clip {i} {d:+} ms, durata / length {}", mmss(s.project.ms()))).inspect_err(|_| s.project = before)
}
fn range(s: &mut State, a: &Value) -> Result<String, String> {
    let (t0, t1) = (ms(a, "from").ok_or("manca 'from'")?, ms(a, "to").ok_or("manca 'to'")?);
    let ripple = a.get("mode").str() != Some("lift");
    s.project.snap();
    s.project.remove_range(t0, t1, ripple);
    Ok(format!("{} {}–{} ms", if ripple { "estratto / extracted" } else { "sollevato / lifted" }, t0, t1))
}
fn keyframe(s: &mut State, a: &Value) -> Result<String, String> {
    let what = a.get("what").str().unwrap_or("clip");
    let p = pick(&pro::PARAMS.map(|x| (x.0, x.1)), text(a, "param")?)?;
    let t = ms(a, "t").unwrap_or(0);
    let curve = pick(&pro::CURVES, a.get("curve").str().unwrap_or("linear"))?;
    let n = if what == "over" { s.project.overs.len() } else { s.project.clips.len() };
    let i = idx(n, a, "index")?;
    s.project.snap();
    let keys = if what == "over" { &mut s.project.overs[i].keys } else { &mut s.project.clips[i].keys };
    if matches!(a.get("remove"), Value::Bool(true)) {
        keys.retain(|k| !(k.p == p && k.t == t));
        return Ok(format!("chiave tolta / key removed: {} @{t}", pro::PARAMS[p as usize].0));
    }
    let v = int(a, "value").ok_or("manca 'value' / missing 'value'")?.clamp(-10_000, 10_000) as i32;
    pro::set_key(keys, pro::Keyf { p, t, v, curve });
    Ok(format!("{what} {i}: {} = {v} @{t} ms ({})", pro::PARAMS[p as usize].1, pro::CURVES[curve as usize].1))
}
fn marker(s: &mut State, a: &Value) -> Result<String, String> {
    let t = ms(a, "t").ok_or("manca 't' / missing 't'")?;
    s.project.snap();
    if matches!(a.get("remove"), Value::Bool(true)) {
        s.project.markers.retain(|m| m.t != t);
        return Ok(format!("marcatore tolto / marker removed @{t}"));
    }
    let c = pick(&pro::COLORS.map(|c| (c.0, c.1)), a.get("color").str().unwrap_or("blue"))?;
    let note = field(a.get("note").str().unwrap_or(""), "")?;
    s.project.marker(t, c, note);
    Ok(format!("marcatore / marker {} @{} {}", pro::COLORS[c as usize].1, pro::tc(t), note))
}
fn media(s: &mut State, a: &Value) -> Result<String, String> {
    if let Some(src) = a.get("src").str() {
        let src = field(src, "")?;
        let mut p = s.project.clone();
        if let Value::Obj(props) = a.get("props") {
            for (k, v) in props {
                p.asset_mut(src).set(k, &as_text(v).ok_or_else(|| format!("{k}: valore non valido / bad value"))?)?;
            }
        }
        if let Some(b) = p.asset(src).map(|x| x.bin.clone()).filter(|b| !b.is_empty() && !p.bins.contains(b)) {
            p.bins.push(b);
        }
        s.project.snap();
        p.hist = core::mem::take(&mut s.project.hist);
        s.project = p;
    }
    if let Some(b) = a.get("bin").str() {
        let b = field(b, ",")?;
        if !s.project.bins.iter().any(|x| x == b) {
            s.project.snap();
            s.project.bins.push(b.into());
        }
    }
    let p = &s.project;
    let mut o = format!("raccoglitori / bins: {}\nparole chiave / keywords: {}\n", p.bins.join(", "), p.keywords().join(", "));
    for x in &p.assets {
        o += &format!("{}\t{}\t[{}]\t{}\tin {} out {}\t{}\n", x.src, x.bin, x.kw.join(","), ["scartato", "", "preferito"][(x.fav + 1) as usize], x.inp, x.out, x.note);
    }
    Ok(o)
}
fn grade(s: &mut State, a: &Value) -> Result<String, String> {
    let i = idx(s.project.clips.len(), a, "index")?;
    let mut c = s.project.clips[i].clone();
    if matches!(a.get("reset"), Value::Bool(true)) {
        c.grade.clear();
    }
    let n = match int(a, "node") {
        Some(k) if (0..c.grade.len() as i64).contains(&k) => k as usize,
        _ => {
            c.grade.push(super::grade::Node::default());
            c.grade.len() - 1
        }
    };
    if matches!(a.get("remove"), Value::Bool(true)) {
        c.grade.remove(n);
    } else if let Value::Obj(props) = a.get("props") {
        for (k, v) in props {
            c.grade[n].set(k, &as_text(v).ok_or_else(|| format!("{k}: valore non valido / bad value"))?)?;
        }
    }
    s.project.snap();
    s.project.clips[i] = c;
    let g = &s.project.clips[i].grade;
    Ok(format!("clip {i}: {} nodi / nodes\n{}", g.len(), g.iter().enumerate().map(|(k, n)| format!("{:02} {}", k + 1, n.text())).collect::<Vec<_>>().join("\n")))
}
fn scope(s: &mut State, a: &Value) -> Result<String, String> {
    use super::grade::{histogram_image, vectorscope, waveform, SCOPES};
    let out = text(a, "out")?;
    let k = pick(&SCOPES, a.get("kind").str().unwrap_or("waveform"))?;
    let img = render::frame(&s.project, ms(a, "t").unwrap_or(0), 640, 360, &mut lib(s));
    let sc = match k {
        0 | 1 => waveform(&img, 512, 256, k == 1),
        2 => vectorscope(&img, 320),
        _ => histogram_image(&img, 512, 200),
    };
    (s.save)(out, &prisma::image::png::encode(&sc, 90)).then(|| format!("{} → {out}", SCOPES[k as usize].1)).ok_or_else(|| format!("non scrivo / cannot write {out}"))
}
fn mixer(s: &mut State, a: &Value) -> Result<String, String> {
    if let (Some(t), Value::Obj(props)) = (a.get("target").str(), a.get("props")) {
        let mut m = s.project.mixer;
        for (k, v) in props {
            m.set(t, k, &as_text(v).ok_or_else(|| format!("{k}: valore non valido / bad value"))?)?;
        }
        s.project.snap();
        s.project.mixer = m;
    }
    let mx = render::mix(&s.project.clone(), &mut lib(s));
    let p = &s.project;
    let mut o = String::new();
    for (b, (k, l)) in p.mixer.bus.iter().zip(super::mixer::BUSES) {
        o += &format!("{k} ({l}): {:+.1} dB pan {} eq {:?} comp {} nr {}{}{}\n", b.gain as f32 / 10.0, b.pan, b.eq, b.comp, b.nr, if b.mute { " muto" } else { "" }, if b.solo { " solo" } else { "" });
    }
    o += &format!("master: {:+.1} dB, obiettivo / target {} LUFS\nloudness integrata / integrated: {:.1} LUFS, picco / peak {:.1} dBFS", p.mixer.gain as f32 / 10.0, p.mixer.lufs, mx.lufs, mx.peak);
    Ok(o)
}
fn track(s: &mut State, a: &Value) -> Result<String, String> {
    let t = text(a, "track")?;
    if !(t == "T" || t == "M" || (t.len() >= 2 && t.starts_with(['V', 'A']) && t[1..].parse::<u8>().is_ok())) {
        return Err(format!("traccia sconosciuta / unknown track: {t} (V1.., A1.., T, M)"));
    }
    s.project.snap();
    for (k, bit) in [("lock", pro::LOCK), ("mute", pro::MUTE), ("solo", pro::SOLO)] {
        if let Value::Bool(on) = a.get(k) {
            s.project.set_flag(t, bit, *on);
        }
    }
    let f = s.project.flags(t);
    Ok(format!("{t}:{}{}{}", if f & pro::LOCK != 0 { " bloccata" } else { "" }, if f & pro::MUTE != 0 { " muta" } else { "" }, if f & pro::SOLO != 0 { " solo" } else { "" }))
}
fn compound(s: &mut State, a: &Value) -> Result<String, String> {
    let i = idx(s.project.clips.len(), a, "from")?;
    let j = idx(s.project.clips.len(), a, "to")?;
    let before = s.project.clone();
    s.project.snap();
    s.project.compound(i, j, a.get("name").str().unwrap_or("Clip composta")).map(|k| format!("clip composta / compound clip {k}: {}", s.project.clips[k].src)).inspect_err(|_| s.project = before)
}
fn multicam(s: &mut State, a: &Value) -> Result<String, String> {
    if let Some(t) = ms(a, "t") {
        let ang = int(a, "angle").ok_or("manca 'angle' / missing 'angle'")?.max(0) as usize;
        let before = s.project.clone();
        s.project.snap();
        return s.project.switch(t, ang).map(|j| format!("angolo / angle {} da / from {}: clip {j}", ang + 1, pro::tc(t))).inspect_err(|_| s.project = before);
    }
    let Value::Arr(v) = a.get("angles") else { return Err("manca 'angles' (elenco di file) / missing 'angles'".into()) };
    let angles: Vec<String> = v.iter().filter_map(|x| x.str().map(String::from)).collect();
    let mut len = u32::MAX;
    for x in &angles {
        len = len.min(render::length(&mut lib(s), x).filter(|&l| l > 0).ok_or_else(|| format!("angolo senza durata / angle without length: {x}"))?);
    }
    s.project.snap();
    let i = s.project.multicam(field(a.get("name").str().unwrap_or("Multicamera"), "")?, angles, len)?;
    Ok(format!("clip multicamera / multicam clip {i}, {}", mmss(len)))
}
fn proxy(s: &mut State, a: &Value) -> Result<String, String> {
    use super::export::{proxy_name, proxy_options, proxy_project, Exporter};
    let src = field(text(a, "src")?, "")?;
    let len = render::length(&mut lib(s), src).filter(|&l| l > 0).ok_or_else(|| format!("non è un filmato / not a movie: {src}"))?;
    let p = proxy_project(src, len);
    let b = Exporter::new(&p, proxy_options()).finish(&p, &mut lib(s))?;
    let out = a.get("out").str().map_or_else(|| proxy_name(src), String::from);
    (s.save)(&out, &b).then(|| format!("proxy 480×270 → {out} ({} KB)", b.len() / 1024)).ok_or_else(|| format!("non scrivo / cannot write {out}"))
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
        Tool { name: "moviola_export", desc: "Esporta: filmato MKV o MP4 (video HKV, audio FLAC o PCM), sequenza PNG (out = cartella) o solo audio WAV/FLAC; 'preset' web|hd|uhd|master|preview|png|wav|flac, 'from'/'to' per un intervallo / Export", schema: r#"{"type":"object","properties":{"out":{"type":"string"},"preset":{"type":"string"},"w":{"type":"integer"},"h":{"type":"integer"},"fps":{"type":"integer"},"quality":{"type":"integer"},"audio":{"type":"string","enum":["flac","pcm"]},"from":{"type":"integer"},"to":{"type":"integer"}},"required":["out"]}"#, run: export },
        Tool { name: "moviola_edit", desc: "Montaggio a tre o quattro punti dal visore sorgente: src_in/src_out della sorgente, rec_in/rec_out sulla linea del tempo (tutti e quattro = adatta la velocità); how insert|overwrite|replace|append / Three/four-point edit", schema: r#"{"type":"object","properties":{"src":{"type":"string"},"src_in":{"type":"integer"},"src_out":{"type":"integer"},"rec_in":{"type":"integer"},"rec_out":{"type":"integer"},"how":{"type":"string","enum":["insert","overwrite","replace","append"]}},"required":["src"]}"#, run: edit3 },
        Tool { name: "moviola_tweak", desc: "Ritocca la trama: ripple (end start|end), roll (taglio prima della clip index), slip, slide, blade; delta in ms / Ripple, roll, slip, slide, blade", schema: r#"{"type":"object","properties":{"op":{"type":"string","enum":["ripple","roll","slip","slide","blade"]},"index":{"type":"integer"},"delta":{"type":"integer"},"end":{"type":"string","enum":["start","end"]}},"required":["op","index","delta"]}"#, run: tweak },
        Tool { name: "moviola_range", desc: "Toglie l'intervallo from–to (ms): mode extract chiude il buco, lift lascia uno spazio vuoto / Extract or lift a range", schema: r#"{"type":"object","properties":{"from":{"type":"integer"},"to":{"type":"integer"},"mode":{"type":"string","enum":["extract","lift"]}},"required":["from","to"]}"#, run: range },
        Tool { name: "moviola_keyframe", desc: "Fotogramma chiave su clip o over: param opacity|x|y|scale|rot|vol, t (ms dall'inizio), value, curve linear|ease|hold; remove: true per toglierlo / Set a keyframe", schema: r#"{"type":"object","properties":{"what":{"type":"string","enum":["clip","over"]},"index":{"type":"integer"},"param":{"type":"string"},"t":{"type":"integer"},"value":{"type":"integer"},"curve":{"type":"string"},"remove":{"type":"boolean"}},"required":["index","param"]}"#, run: keyframe },
        Tool { name: "moviola_marker", desc: "Marcatore colorato con nota all'istante t (remove: true per toglierlo) / Add a marker", schema: r#"{"type":"object","properties":{"t":{"type":"integer"},"color":{"type":"string"},"note":{"type":"string"},"remove":{"type":"boolean"}},"required":["t"]}"#, run: marker },
        Tool { name: "moviola_media", desc: "Catalogo dei media: per una sorgente props bin, kw (parole chiave separate da virgole), fav (1 preferito, -1 scartato), in, out, note; 'bin' crea un raccoglitore; senza argomenti elenca / Media pool", schema: r#"{"type":"object","properties":{"src":{"type":"string"},"props":{"type":"object"},"bin":{"type":"string"}}}"#, run: media },
        Tool { name: "moviola_grade", desc: "Pagina Colore: nodo 'node' (nuovo se manca) della clip 'index'; props lift/gamma/gain (r,g,b,generale -100..100), sat, curve (x/y,...), qual (tinta,larghezza,sat,luce da,a,morbidezza,Δtinta,Δsat,Δesposizione), lut (builtin:teal-orange|bleach|film|night|mono o file .cube), off; remove, reset / Colour grade", schema: r#"{"type":"object","properties":{"index":{"type":"integer"},"node":{"type":"integer"},"props":{"type":"object"},"remove":{"type":"boolean"},"reset":{"type":"boolean"}},"required":["index"]}"#, run: grade },
        Tool { name: "moviola_scope", desc: "Salva in PNG uno strumento di misura del fotogramma a t: waveform, parade, vector, histogram / Render a video scope", schema: r#"{"type":"object","properties":{"t":{"type":"integer"},"kind":{"type":"string","enum":["waveform","parade","vector","histogram"]},"out":{"type":"string"}},"required":["out"]}"#, run: scope },
        Tool { name: "moviola_mixer", desc: "Mixer: target dialog|music|effects|voice|master; props gain (decimi di dB), pan, mute, solo, eq (bassi,medi,alti dB), comp, nr (riduzione rumore) 0..100, lufs (master: obiettivo, 0 spento); risponde con la loudness misurata / Mixer and loudness", schema: r#"{"type":"object","properties":{"target":{"type":"string"},"props":{"type":"object"}}}"#, run: mixer },
        Tool { name: "moviola_track", desc: "Blocca, rende muta o in solo una traccia: V1 (trama), V2.., A1 (audio trama), A2.., T (titoli), M (musica) / Track lock, mute, solo", schema: r#"{"type":"object","properties":{"track":{"type":"string"},"lock":{"type":"boolean"},"mute":{"type":"boolean"},"solo":{"type":"boolean"}},"required":["track"]}"#, run: track },
        Tool { name: "moviola_compound", desc: "Clip composta: le clip from..to diventano una sequenza annidata / Make a compound clip", schema: r#"{"type":"object","properties":{"from":{"type":"integer"},"to":{"type":"integer"},"name":{"type":"string"}},"required":["from","to"]}"#, run: compound },
        Tool { name: "moviola_multicam", desc: "Clip multicamera da 'angles' (file in sincrono); oppure con t e angle taglia passando a quell'angolo (da 0) / Multicam clip and angle switching", schema: r#"{"type":"object","properties":{"name":{"type":"string"},"angles":{"type":"array","items":{"type":"string"}},"t":{"type":"integer"},"angle":{"type":"integer"}}}"#, run: multicam },
        Tool { name: "moviola_proxy", desc: "Crea il proxy 480×270 di un filmato (per montare più in fretta) / Make a proxy file", schema: r#"{"type":"object","properties":{"src":{"type":"string"},"out":{"type":"string"}},"required":["src"]}"#, run: proxy },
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
    fn pro_by_tools() {
        let mut s = State::default();
        call(&mut s, new, r#"{"name":"Pro"}"#).unwrap();
        call(&mut s, add, r#"{"src":"gen:bars","to":3000}"#).unwrap();
        call(&mut s, add, r#"{"src":"gen:sky","to":3000}"#).unwrap();
        call(&mut s, edit3, r#"{"src":"gen:countdown","src_in":1000,"src_out":3000,"rec_in":1000,"how":"insert"}"#).unwrap();
        assert_eq!(s.project.ms(), 8000);
        call(&mut s, edit3, r#"{"src":"gen:countdown","src_in":0,"src_out":4000,"rec_in":0,"rec_out":2000,"how":"overwrite"}"#).unwrap();
        assert_eq!((s.project.clips[0].speed, s.project.ms()), (200, 8000));
        call(&mut s, tweak, r#"{"op":"ripple","index":0,"delta":-500}"#).unwrap();
        assert_eq!(s.project.ms(), 7500);
        assert!(call(&mut s, tweak, r#"{"op":"roll","index":0,"delta":100}"#).is_err());
        call(&mut s, range, r#"{"from":0,"to":500}"#).unwrap();
        assert_eq!(s.project.ms(), 7000);
        call(&mut s, keyframe, r#"{"index":0,"param":"opacity","t":0,"value":0,"curve":"ease"}"#).unwrap();
        call(&mut s, keyframe, r#"{"index":0,"param":"opacity","t":800,"value":100}"#).unwrap();
        assert_eq!(s.project.clips[0].keys.len(), 2);
        call(&mut s, marker, r#"{"t":1200,"color":"green","note":"qui"}"#).unwrap();
        let m = call(&mut s, media, r#"{"src":"gen:sky","props":{"kw":"cielo,blu","fav":1,"bin":"Esterni"}}"#).unwrap();
        assert!(m.contains("Esterni") && m.contains("cielo"), "{m}");
        call(&mut s, grade, r#"{"index":1,"props":{"gain":"20,0,-10,0","lut":"builtin:teal-orange"}}"#).unwrap();
        assert!(call(&mut s, grade, r#"{"index":1,"props":{"qual":"1,2"}}"#).is_err());
        let r = call(&mut s, mixer, r#"{"target":"master","props":{"lufs":-16}}"#).unwrap();
        assert!(r.contains("LUFS"), "{r}");
        call(&mut s, track, r#"{"track":"V1","mute":true}"#).unwrap();
        assert!(call(&mut s, track, r#"{"track":"X9"}"#).is_err());
        call(&mut s, compound, r#"{"from":0,"to":1,"name":"Apertura"}"#).unwrap();
        assert!(s.project.clips[0].src.starts_with("seq:"));
        assert!(call(&mut s, catalog, "{}").is_ok());
        let back = Project::from_text(&s.project.to_text()).unwrap();
        assert_eq!(back.to_text(), s.project.to_text());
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
