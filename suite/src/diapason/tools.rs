//! Strumenti MCP di Diapason: tutto quello che si fa nell'app (modelli, tracce, suoni,
//! Smart Controls, effetti, automazione, regioni, note, batterista, loop, marcatori,
//! ciclo, metronomo, esportazione). Tracce e regioni si indicano per indice da 0; il
//! master è la traccia -1. Le posizioni sono in battute, le note in tick (24 = 1/4).
use super::gen::{self, loop_at, loops, template, TEMPLATES};
use super::sound::{render_song, CATS, PATCHES};
use super::{drummers, key_name, name, parse_key, Amp, Body, Groove, Kind, Marker, Note, Region, Song, Track, AMPS, EQ_NAMES, HATS, KICK, MAX_BARS, PERC, TOMS};
use crate::json::Value;
use crate::mcp::{field, int, text, State, Tool};
use alloc::{format, string::String, vec::Vec};

fn flag(a: &Value, k: &str) -> Option<bool> {
    match a.get(k) {
        Value::Bool(b) => Some(*b),
        Value::Num(n) => Some(*n != 0.0),
        _ => None,
    }
}

fn need(a: &Value, k: &str) -> Result<i64, String> {
    int(a, k).ok_or_else(|| format!("manca '{k}' / missing '{k}'"))
}

fn track<'a>(s: &'a mut Song, a: &Value) -> Result<&'a mut Track, String> {
    let i = need(a, "track")?;
    if i < 0 {
        return Ok(&mut s.master);
    }
    s.tracks.get_mut(i as usize).ok_or_else(|| format!("traccia {i} inesistente / no such track"))
}

fn region<'a>(s: &'a mut Song, a: &Value) -> Result<&'a mut Region, String> {
    let r = need(a, "region")?;
    track(s, a)?.regions.get_mut(r.max(0) as usize).ok_or_else(|| format!("regione {r} inesistente / no such region"))
}

fn kind(k: &str) -> Kind {
    match k {
        "batterista" | "drummer" => Kind::Drummer,
        "audio" => Kind::Audio,
        _ => Kind::Inst,
    }
}

fn patch_arg(a: &Value) -> Result<Option<u16>, String> {
    match a.get("patch").str() {
        Some(p) => PATCHES.iter().position(|x| x.name.eq_ignore_ascii_case(p)).map(|i| Some(i as u16)).ok_or_else(|| format!("suono sconosciuto / unknown patch: {p}")),
        None => Ok(None),
    }
}

fn new(s: &mut State, a: &Value) -> Result<String, String> {
    let t = a.get("template").str().unwrap_or("Progetto vuoto");
    if !TEMPLATES.iter().any(|x| x.name.eq_ignore_ascii_case(t)) {
        return Err(format!("modello sconosciuto / unknown template: {t}"));
    }
    s.song = template(t);
    show(s, a)
}

fn show(s: &mut State, _: &Value) -> Result<String, String> {
    let g = &s.song;
    let ms = g.len_ms();
    let mut o = format!(
        "{} bpm, {}, {}/{}, {} battute, {}:{:02}; ciclo {}-{} {}; metronomo {}, conteggio {}\n",
        g.bpm, key_name(g.key, g.minor), g.sig.0, g.sig.1, g.bars(), ms / 60000, ms / 1000 % 60, g.cycle.0 + 1, g.cycle.1, if g.cycle_on { "attivo" } else { "spento" }, g.click as u8, g.count_in as u8
    );
    for m in &g.markers {
        o += &format!("[{} battuta {} per {}] ", m.name, m.at + 1, m.len);
    }
    o += "\n";
    for (i, t) in g.tracks.iter().enumerate().map(|(i, t)| (i as i64, t)).chain(core::iter::once((-1, &g.master))) {
        let k = ["strumento", "batterista", "audio", "master"][t.kind as usize];
        o += &format!("{i}: {} ({k}, {}) vol {} pan {}{}{}{}\n", t.name, t.patch().name, t.vol, t.pan, if t.mute { " muto" } else { "" }, if t.solo { " solo" } else { "" }, if t.arm { " rec" } else { "" });
        for (j, r) in t.regions.iter().enumerate() {
            let what = match &r.body {
                Body::Midi(n) => format!("MIDI, {} note", n.len()),
                Body::Drums(d) => format!("batterista {} x{} y{}", drummers()[d.who as usize % drummers().len()].name, d.x, d.y),
                Body::Loop(id) => format!("loop {} ({})", loop_at(*id).name, if loop_at(*id).audio { "audio" } else { "MIDI" }),
            };
            o += &format!("   {j}: {} battuta {} per {} — {what}\n", r.name, r.at / g.bar() + 1, r.len.div_ceil(g.bar()));
        }
    }
    Ok(o)
}

fn song(s: &mut State, a: &Value) -> Result<String, String> {
    let g = &mut s.song;
    if let Some(b) = int(a, "bpm") {
        g.bpm = b.clamp(30, 300) as u32;
    }
    if let Some(k) = a.get("key").str() {
        g.key = parse_key(k).ok_or_else(|| format!("tonalità sconosciuta / unknown key: {k}"))?;
    }
    if let Some(m) = a.get("mode").str() {
        g.minor = m.starts_with("min");
    }
    if let (Some(n), d) = (int(a, "beats"), int(a, "unit").unwrap_or(4)) {
        g.sig = (n.clamp(1, 12) as u8, if d == 8 { 8 } else { 4 });
    }
    if let (Some(f), Some(t)) = (int(a, "cycle_from"), int(a, "cycle_to")) {
        let f = (f - 1).clamp(0, MAX_BARS as i64 - 1) as u32;
        g.cycle = (f, ((t as u32).min(MAX_BARS)).max(f + 1));
    }
    if let Some(c) = flag(a, "cycle") {
        g.cycle_on = c;
    }
    if let Some(c) = flag(a, "click") {
        g.click = c;
    }
    if let Some(c) = flag(a, "count_in") {
        g.count_in = c;
    }
    if let Some(v) = int(a, "master_vol") {
        g.master.vol = v.clamp(0, 100) as u8;
    }
    if let Some(v) = int(a, "echo_time") {
        g.echo_time = v.clamp(1, 16) as u8;
    }
    Ok(format!("{} bpm, {}, {}/{}", g.bpm, key_name(g.key, g.minor), g.sig.0, g.sig.1))
}

fn track_add(s: &mut State, a: &Value) -> Result<String, String> {
    if s.song.tracks.len() >= 64 {
        return Err("troppe tracce / too many tracks".into());
    }
    let p = patch_arg(a)?;
    let i = s.song.add_track(kind(a.get("kind").str().unwrap_or("strumento")), p);
    if let Some(n) = a.get("name").str() {
        s.song.tracks[i].name = field(n, "|")?.into();
    }
    Ok(format!("traccia {i}: {} / track added", s.song.tracks[i].name))
}

fn track_set(s: &mut State, a: &Value) -> Result<String, String> {
    let p = patch_arg(a)?;
    let t = track(&mut s.song, a)?;
    if let Some(p) = p {
        t.set_patch(p);
    }
    if let Some(n) = a.get("name").str() {
        t.name = field(n, "|")?.into();
    }
    if let Some(v) = int(a, "vol") {
        t.vol = v.clamp(0, 100) as u8;
    }
    if let Some(v) = int(a, "pan") {
        t.pan = v.clamp(-50, 50) as i8;
    }
    for (k, f) in [("mute", &mut t.mute), ("solo", &mut t.solo), ("arm", &mut t.arm)] {
        if let Some(b) = flag(a, k) {
            *f = b;
        }
    }
    Ok(format!("{}: {} vol {} pan {}", t.name, t.patch().name, t.vol, t.pan))
}

fn track_remove(s: &mut State, a: &Value) -> Result<String, String> {
    let i = need(a, "track")?;
    if i < 0 || i as usize >= s.song.tracks.len() {
        return Err(format!("traccia {i} inesistente / no such track"));
    }
    let t = s.song.tracks.remove(i as usize);
    Ok(format!("{} tolta / removed", t.name))
}

fn knob(s: &mut State, a: &Value) -> Result<String, String> {
    let (k, v) = (need(a, "knob")?.clamp(0, 3) as usize, need(a, "value")?.clamp(0, 100) as u8);
    let t = track(&mut s.song, a)?;
    t.set_knob(k, v);
    Ok(format!("{}: {} = {v}", t.name, t.patch().knobs[k].label()))
}

fn fx(s: &mut State, a: &Value) -> Result<String, String> {
    let t = track(&mut s.song, a)?;
    let f = &mut t.fx;
    if let Some(b) = flag(a, "eq_on") {
        f.eq_on = b;
    }
    if let Some(v) = a.get("eq").arr() {
        for (i, x) in v.iter().take(4).enumerate() {
            f.eq[i] = x.num().unwrap_or(0.0).clamp(-24.0, 24.0) as i8;
        }
        f.eq_on = true;
    }
    for (k, x) in [("comp", &mut f.comp), ("reverb", &mut f.reverb), ("echo", &mut f.echo)] {
        if let Some(v) = int(a, k) {
            *x = v.clamp(0, 100) as u8;
        }
    }
    if let Some(m) = int(a, "amp") {
        f.amp = (m >= 0).then(|| f.amp.filter(|x| x.model as i64 == m).unwrap_or(Amp::new(m.min(3) as u8)));
    }
    if let Some(amp) = f.amp.as_mut() {
        for (k, x) in [("gain", &mut amp.gain), ("bass", &mut amp.bass), ("mid", &mut amp.mid), ("treble", &mut amp.treble), ("presence", &mut amp.presence), ("master", &mut amp.master)] {
            if let Some(v) = int(a, k) {
                *x = v.clamp(0, 100) as u8;
            }
        }
    }
    let eq = (0..4).map(|i| format!("{} {:+}", EQ_NAMES[i], f.eq[i])).collect::<Vec<_>>().join(", ");
    Ok(format!("{}: EQ {} ({eq}), compressore {}, riverbero {}, eco {}, amp {}", t.name, if f.eq_on { "attivo" } else { "spento" }, f.comp, f.reverb, f.echo, f.amp.map_or("nessuno", |x| AMPS[x.model as usize])))
}

fn automation(s: &mut State, a: &Value) -> Result<String, String> {
    let pan = a.get("what").str() == Some("pan");
    let bar = s.song.bar();
    let mut pts: Vec<(u32, i32)> = Vec::new();
    for p in a.get("points").arr().unwrap_or(&[]) {
        let v = p.arr().filter(|v| v.len() == 2).ok_or("punto: [battuta, valore] / point: [bar, value]")?;
        let at = ((v[0].num().unwrap_or(1.0) - 1.0).max(0.0) * bar as f64) as u32;
        pts.push((at.min(MAX_BARS * bar), v[1].num().unwrap_or(0.0) as i32));
    }
    pts.sort_by_key(|p| p.0);
    let t = track(&mut s.song, a)?;
    if pan {
        t.auto_pan = pts.iter().map(|p| (p.0, p.1.clamp(-50, 50) as i8)).collect();
    } else {
        t.auto_vol = pts.iter().map(|p| (p.0, p.1.clamp(0, 100) as u8)).collect();
    }
    t.show_auto = !pts.is_empty();
    Ok(format!("{}: {} punti di {} / points", t.name, pts.len(), if pan { "panorama" } else { "volume" }))
}

fn region_add(s: &mut State, a: &Value) -> Result<String, String> {
    let bar = s.song.bar();
    let at = (need(a, "at")? - 1).clamp(0, MAX_BARS as i64 - 1) as u32 * bar;
    let ty = a.get("type").str().unwrap_or("midi");
    let body = match ty {
        "batterista" | "drummer" => Body::Drums(Groove::default()),
        "loop" => {
            let id = need(a, "loop")?;
            Body::Loop(id.clamp(0, gen::LOOPS as i64 - 1) as u16)
        }
        _ => Body::Midi(Vec::new()),
    };
    let bars = int(a, "bars").unwrap_or(match &body {
        Body::Loop(id) => loop_at(*id).bars as i64,
        _ => 4,
    });
    let len = (bars.clamp(1, MAX_BARS as i64) as u32 * bar).min(MAX_BARS * bar - at);
    let nm = match &body {
        Body::Loop(id) => loop_at(*id).name,
        Body::Drums(_) => drummers()[0].name.into(),
        _ => "Regione MIDI".into(),
    };
    let nm = a.get("name").str().map_or(Ok(nm), |n| field(n, "|").map(String::from))?;
    let t = track(&mut s.song, a)?;
    if t.kind == Kind::Master {
        return Err("il master non ha regioni / master has no regions".into());
    }
    t.regions.push(Region::new(at, len, &nm, body));
    t.regions.sort_by_key(|r| r.at);
    let j = t.regions.iter().position(|r| r.at == at && r.name == nm).unwrap_or(0);
    Ok(format!("regione {j} su {}: {nm}", t.name))
}

fn region_set(s: &mut State, a: &Value) -> Result<String, String> {
    let bar = s.song.bar();
    let r = region(&mut s.song, a)?;
    if let Some(v) = int(a, "at") {
        r.at = (v - 1).clamp(0, MAX_BARS as i64 - 1) as u32 * bar;
    }
    if let Some(v) = int(a, "bars") {
        r.len = v.clamp(1, MAX_BARS as i64) as u32 * bar;
    }
    r.len = r.len.min(MAX_BARS * bar - r.at);
    if let Some(n) = a.get("name").str() {
        r.name = field(n, "|")?.into();
    }
    if let Some(v) = int(a, "gain") {
        r.gain = v.clamp(-24, 12) as i8;
    }
    if let Some(v) = int(a, "fade_in") {
        r.fade_in = (v.max(0) as u32).min(r.len);
    }
    if let Some(v) = int(a, "fade_out") {
        r.fade_out = (v.max(0) as u32).min(r.len);
    }
    Ok(format!("{}: battuta {} per {}", r.name, r.at / bar + 1, r.len / bar))
}

fn region_remove(s: &mut State, a: &Value) -> Result<String, String> {
    let i = need(a, "region")?;
    let t = track(&mut s.song, a)?;
    if i < 0 || i as usize >= t.regions.len() {
        return Err(format!("regione {i} inesistente / no such region"));
    }
    Ok(format!("{} tolta / removed", t.regions.remove(i as usize).name))
}

fn notes(s: &mut State, a: &Value) -> Result<String, String> {
    let mut add = Vec::new();
    for n in a.get("notes").arr().ok_or("manca 'notes' / missing 'notes'")? {
        let v: Vec<i64> = n.arr().unwrap_or(&[]).iter().map(|x| x.num().unwrap_or(0.0) as i64).collect();
        if v.len() < 3 {
            return Err("nota: [inizio, durata, altezza, intensità] / note: [at, len, key, vel]".into());
        }
        add.push(Note::new(v[0], v[1], v[2], v.get(3).copied().unwrap_or(100)));
    }
    let replace = flag(a, "replace").unwrap_or(false);
    let r = region(&mut s.song, a)?;
    let Body::Midi(n) = &mut r.body else { return Err("non è una regione MIDI / not a MIDI region".into()) };
    if replace {
        n.clear();
    }
    n.extend(add);
    n.truncate(4096);
    n.sort_by_key(|n| (n.at, n.key));
    let list = n.iter().take(64).map(|n| format!("{} {}+{} v{}", name(n.key), n.at, n.len, n.vel)).collect::<Vec<_>>().join(", ");
    Ok(format!("{}: {} note — {list}", r.name, n.len()))
}

fn quantize(s: &mut State, a: &Value) -> Result<String, String> {
    let grid = need(a, "grid")?.clamp(1, 96) as u32;
    let (t, r) = (need(a, "track")?.max(0) as usize, need(a, "region")?.max(0) as usize);
    region(&mut s.song, a)?;
    s.song.quantize(t, r, grid, int(a, "strength").unwrap_or(100).clamp(0, 100) as u8);
    Ok(format!("quantizzato a {grid} tick / quantized"))
}

fn transpose(s: &mut State, a: &Value) -> Result<String, String> {
    let d = need(a, "semitones")?.clamp(-48, 48) as i32;
    let (t, r) = (need(a, "track")?.max(0) as usize, need(a, "region")?.max(0) as usize);
    region(&mut s.song, a)?;
    s.song.transpose(t, r, d);
    Ok(format!("trasposto di {d:+} / transposed"))
}

fn drummer(s: &mut State, a: &Value) -> Result<String, String> {
    let r = region(&mut s.song, a)?;
    let Body::Drums(g) = &mut r.body else { return Err("non è una regione del batterista / not a drummer region".into()) };
    if let Some(w) = a.get("who").str() {
        g.who = drummers().iter().position(|d| d.name.eq_ignore_ascii_case(w)).ok_or_else(|| format!("batterista sconosciuto / unknown drummer: {w}"))? as u8;
        r.name = drummers()[g.who as usize].name.into();
    }
    for (k, x) in [("x", &mut g.x), ("y", &mut g.y), ("fill", &mut g.fill), ("swing", &mut g.swing)] {
        if let Some(v) = int(a, k) {
            *x = v.clamp(0, 100) as u8;
        }
    }
    if let Some(p) = a.get("parts").arr() {
        g.parts = p.iter().filter_map(Value::str).map(|x| match x {
            "cassa" | "kick" | "rullante" | "snare" => KICK,
            "charleston" | "hats" | "piatti" | "cymbals" => HATS,
            "tom" | "toms" => TOMS,
            _ => PERC,
        }).fold(0, |a, b| a | b);
    }
    let d = &drummers()[g.who as usize];
    Ok(format!("{} ({}): complessità {}, intensità {}, rullate {}, swing {}, pezzi {:04b}", d.name, d.genre, g.x, g.y, g.fill, g.swing, g.parts))
}

fn library(_: &mut State, a: &Value) -> Result<String, String> {
    let mut o = String::new();
    match a.get("what").str().unwrap_or("suoni") {
        "batteristi" | "drummers" => drummers().iter().for_each(|d| o += &format!("{} — {}: {}\n", d.name, d.genre, d.desc)),
        "modelli" | "templates" => TEMPLATES.iter().for_each(|t| o += &format!("{} — {}\n", t.name, t.desc)),
        _ => {
            for (c, cat) in CATS.iter().enumerate() {
                o += &format!("{cat}: ");
                o += &PATCHES.iter().filter(|p| p.cat as usize == c).map(|p| p.name).collect::<Vec<_>>().join(", ");
                o += "\n";
            }
        }
    }
    Ok(o)
}

fn find_loops(_: &mut State, a: &Value) -> Result<String, String> {
    let q = a.get("query").str().unwrap_or("").to_lowercase();
    let mut o = String::new();
    for l in loops() {
        let text = format!("{} {} {}", l.name, gen::GENRES[l.genre as usize], gen::INSTS[l.inst as usize]).to_lowercase();
        if q.split_whitespace().all(|w| text.contains(w)) {
            let key = l.key.map_or(String::from("—"), |k| key_name(k, l.minor));
            o += &format!("{}: {} — {}, {}, {key}, {} bpm, {} battute, {}\n", l.id, l.name, gen::GENRES[l.genre as usize], gen::INSTS[l.inst as usize], l.bpm, l.bars, if l.audio { "audio" } else { "MIDI" });
        }
    }
    Ok(if o.is_empty() { "nessun loop / no loops".into() } else { o })
}

/// Aggiunge un loop come fa il browser: sulla traccia data o su una nuova adatta.
fn add_loop(s: &mut State, a: &Value) -> Result<String, String> {
    let id = need(a, "loop")?.clamp(0, gen::LOOPS as i64 - 1) as u16;
    let l = loop_at(id);
    let t = match int(a, "track") {
        Some(t) if t >= 0 && (t as usize) < s.song.tracks.len() => t as usize,
        _ => {
            let i = s.song.add_track(gen::loop_track(&l), Some(l.patch));
            s.song.tracks[i].name = gen::INSTS[l.inst as usize].into();
            i
        }
    };
    let bar = s.song.bar();
    let at = (int(a, "at").unwrap_or(1) - 1).clamp(0, MAX_BARS as i64 - 1) as u32 * bar;
    let len = int(a, "bars").map_or(l.bars, |b| b.clamp(1, MAX_BARS as i64) as u32) * bar;
    s.song.tracks[t].regions.push(Region::new(at, len.min(MAX_BARS * bar - at), &l.name, Body::Loop(id)));
    s.song.tracks[t].regions.sort_by_key(|r| r.at);
    Ok(format!("{} sulla traccia {t} / loop added", l.name))
}

fn marker(s: &mut State, a: &Value) -> Result<String, String> {
    let g = &mut s.song;
    let i = int(a, "marker");
    match a.get("action").str().unwrap_or("add") {
        "move" => g.move_marker(i.unwrap_or(0).max(0) as usize, (need(a, "at")? - 1).max(0) as u32),
        "remove" => {
            if let Some(i) = i.filter(|&i| i >= 0 && (i as usize) < g.markers.len()) {
                g.markers.remove(i as usize);
            }
        }
        "rename" => {
            let m = g.markers.get_mut(i.unwrap_or(0).max(0) as usize).ok_or("marcatore inesistente / no such marker")?;
            m.name = field(text(a, "name")?, "")?.into();
        }
        _ => {
            let at = (need(a, "at")? - 1).clamp(0, MAX_BARS as i64 - 1) as u32;
            g.markers.push(Marker { at, len: int(a, "bars").unwrap_or(4).clamp(1, MAX_BARS as i64) as u32, name: field(a.get("name").str().unwrap_or("Strofa"), "")?.into() });
            g.markers.sort_by_key(|m| m.at);
        }
    }
    Ok(g.markers.iter().map(|m| format!("{} {}+{}", m.name, m.at + 1, m.len)).collect::<Vec<_>>().join(", "))
}

fn export(s: &mut State, a: &Value) -> Result<String, String> {
    let out = text(a, "out")?;
    let f = match a.get("format").str().unwrap_or_else(|| out.rsplit('.').next().unwrap_or("wav")) {
        "flac" => prisma::audio::Format::Flac,
        "aiff" | "aif" => prisma::audio::Format::Aiff,
        _ => prisma::audio::Format::Wav,
    };
    let b = prisma::audio::encode(&render_song(&s.song), f).map_err(|e| format!("{e:?}"))?;
    if !(s.save)(out, &b) {
        return Err(format!("scrittura fallita / cannot write {out}"));
    }
    Ok(format!("{out}: {} ms, {} byte", s.song.len_ms(), b.len()))
}

fn save(s: &mut State, a: &Value) -> Result<String, String> {
    let out = text(a, "out")?;
    if !(s.save)(out, s.song.to_text().as_bytes()) {
        return Err(format!("scrittura fallita / cannot write {out}"));
    }
    Ok(format!("{out} salvato / saved"))
}

fn open(s: &mut State, a: &Value) -> Result<String, String> {
    let p = text(a, "path")?;
    let b = (s.load)(p).ok_or_else(|| format!("non trovo / cannot read {p}"))?;
    s.song = Song::from_text(core::str::from_utf8(&b).map_err(|_| "non è testo / not text")?)?;
    show(s, a)
}

/// Strumenti MCP di questa app.
pub fn tools() -> &'static [Tool] {
    &[
        Tool { name: "diapason_new", desc: "Nuovo brano da un modello: Progetto vuoto, Collezione tastiere, Amp, Voce, Hip hop, Elettronica, Songwriter / New song from template", schema: r#"{"type":"object","properties":{"template":{"type":"string"}}}"#, run: new },
        Tool { name: "diapason_show", desc: "Mostra brano, tracce, regioni e marcatori / Show the song", schema: r#"{"type":"object","properties":{}}"#, run: show },
        Tool { name: "diapason_song", desc: "Impostazioni del brano: bpm, key (Do..Si), mode (magg/min), beats+unit (metrica), cycle_from/cycle_to (battute), cycle, click (metronomo), count_in, master_vol, echo_time (sedicesimi) / Song settings", schema: r#"{"type":"object","properties":{"bpm":{"type":"integer"},"key":{"type":"string"},"mode":{"type":"string"},"beats":{"type":"integer"},"unit":{"type":"integer"},"cycle_from":{"type":"integer"},"cycle_to":{"type":"integer"},"cycle":{"type":"boolean"},"click":{"type":"boolean"},"count_in":{"type":"boolean"},"master_vol":{"type":"integer"},"echo_time":{"type":"integer"}}}"#, run: song },
        Tool { name: "diapason_track_add", desc: "Nuova traccia: kind strumento|batterista|audio, patch (suono), name / Add a track", schema: r#"{"type":"object","properties":{"kind":{"type":"string"},"patch":{"type":"string"},"name":{"type":"string"}}}"#, run: track_add },
        Tool { name: "diapason_track_set", desc: "Cambia traccia: name, patch, vol 0-100 (80 = 0 dB), pan -50..50, mute, solo, arm / Edit a track", schema: r#"{"type":"object","properties":{"track":{"type":"integer"},"name":{"type":"string"},"patch":{"type":"string"},"vol":{"type":"integer"},"pan":{"type":"integer"},"mute":{"type":"boolean"},"solo":{"type":"boolean"},"arm":{"type":"boolean"}},"required":["track"]}"#, run: track_set },
        Tool { name: "diapason_track_remove", desc: "Toglie una traccia / Remove a track", schema: r#"{"type":"object","properties":{"track":{"type":"integer"}},"required":["track"]}"#, run: track_remove },
        Tool { name: "diapason_knob", desc: "Smart Controls: manopola 0-3 del suono della traccia a value 0-100 / Set a smart control", schema: r#"{"type":"object","properties":{"track":{"type":"integer"},"knob":{"type":"integer"},"value":{"type":"integer"}},"required":["track","knob","value"]}"#, run: knob },
        Tool { name: "diapason_fx", desc: "Effetti della traccia (-1 = master): eq_on, eq [bassi, medio-bassi, medio-alti, alti] dB, comp, reverb, echo 0-100, amp -1 (nessuno) 0 pulito 1 crunch 2 solista 3 basso, gain/bass/mid/treble/presence/master 0-100 / Track effects", schema: r#"{"type":"object","properties":{"track":{"type":"integer"},"eq_on":{"type":"boolean"},"eq":{"type":"array","items":{"type":"number"}},"comp":{"type":"integer"},"reverb":{"type":"integer"},"echo":{"type":"integer"},"amp":{"type":"integer"},"gain":{"type":"integer"},"bass":{"type":"integer"},"mid":{"type":"integer"},"treble":{"type":"integer"},"presence":{"type":"integer"},"master":{"type":"integer"}},"required":["track"]}"#, run: fx },
        Tool { name: "diapason_automation", desc: "Automazione: what volume|pan, points [[battuta (anche frazionaria), valore], ...]; vuoto la toglie / Volume or pan automation", schema: r#"{"type":"object","properties":{"track":{"type":"integer"},"what":{"type":"string"},"points":{"type":"array","items":{"type":"array","items":{"type":"number"}}}},"required":["track","points"]}"#, run: automation },
        Tool { name: "diapason_region_add", desc: "Nuova regione: at (battuta da 1), bars, type midi|batterista|loop, loop (id), name / Add a region", schema: r#"{"type":"object","properties":{"track":{"type":"integer"},"at":{"type":"integer"},"bars":{"type":"integer"},"type":{"type":"string"},"loop":{"type":"integer"},"name":{"type":"string"}},"required":["track","at"]}"#, run: region_add },
        Tool { name: "diapason_region_set", desc: "Cambia regione: at, bars, name, gain dB, fade_in/fade_out (tick) / Edit a region", schema: r#"{"type":"object","properties":{"track":{"type":"integer"},"region":{"type":"integer"},"at":{"type":"integer"},"bars":{"type":"integer"},"name":{"type":"string"},"gain":{"type":"integer"},"fade_in":{"type":"integer"},"fade_out":{"type":"integer"}},"required":["track","region"]}"#, run: region_set },
        Tool { name: "diapason_region_remove", desc: "Toglie una regione / Remove a region", schema: r#"{"type":"object","properties":{"track":{"type":"integer"},"region":{"type":"integer"}},"required":["track","region"]}"#, run: region_remove },
        Tool { name: "diapason_notes", desc: "Note in una regione MIDI: notes [[inizio, durata (tick, 24 = 1/4), altezza MIDI, intensità], ...], replace / Add notes", schema: r#"{"type":"object","properties":{"track":{"type":"integer"},"region":{"type":"integer"},"notes":{"type":"array","items":{"type":"array","items":{"type":"integer"}}},"replace":{"type":"boolean"}},"required":["track","region","notes"]}"#, run: notes },
        Tool { name: "diapason_quantize", desc: "Quantizza una regione MIDI: grid in tick (6 = 1/16, 12 = 1/8, 8 = terzina), strength 0-100 / Quantize", schema: r#"{"type":"object","properties":{"track":{"type":"integer"},"region":{"type":"integer"},"grid":{"type":"integer"},"strength":{"type":"integer"}},"required":["track","region","grid"]}"#, run: quantize },
        Tool { name: "diapason_transpose", desc: "Traspone una regione di semitones / Transpose a region", schema: r#"{"type":"object","properties":{"track":{"type":"integer"},"region":{"type":"integer"},"semitones":{"type":"integer"}},"required":["track","region","semitones"]}"#, run: transpose },
        Tool { name: "diapason_drummer", desc: "Batterista della regione: who (nome), x semplice→complesso, y piano→forte, fill, swing 0-100, parts [cassa, charleston, tom, percussioni] / Drummer settings", schema: r#"{"type":"object","properties":{"track":{"type":"integer"},"region":{"type":"integer"},"who":{"type":"string"},"x":{"type":"integer"},"y":{"type":"integer"},"fill":{"type":"integer"},"swing":{"type":"integer"},"parts":{"type":"array","items":{"type":"string"}}},"required":["track","region"]}"#, run: drummer },
        Tool { name: "diapason_library", desc: "Elenca what: suoni (per categoria), batteristi, modelli / List patches, drummers, templates", schema: r#"{"type":"object","properties":{"what":{"type":"string"}}}"#, run: library },
        Tool { name: "diapason_loops", desc: "Cerca nella libreria dei loop (query: genere, strumento, nome) / Search loops", schema: r#"{"type":"object","properties":{"query":{"type":"string"}}}"#, run: find_loops },
        Tool { name: "diapason_loop_add", desc: "Mette un loop nel brano: loop (id), at (battuta), bars, track (facoltativa: se manca ne crea una) / Add a loop", schema: r#"{"type":"object","properties":{"loop":{"type":"integer"},"at":{"type":"integer"},"bars":{"type":"integer"},"track":{"type":"integer"}},"required":["loop"]}"#, run: add_loop },
        Tool { name: "diapason_marker", desc: "Marcatori di arrangiamento: action add|move|remove|rename, marker (indice), at (battuta), bars, name (Intro, Strofa, Ritornello, Bridge, Finale) / Arrangement markers", schema: r#"{"type":"object","properties":{"action":{"type":"string"},"marker":{"type":"integer"},"at":{"type":"integer"},"bars":{"type":"integer"},"name":{"type":"string"}}}"#, run: marker },
        Tool { name: "diapason_export", desc: "Mixdown del brano su disco: out, format wav|flac|aiff / Bounce to WAV, FLAC or AIFF", schema: r#"{"type":"object","properties":{"out":{"type":"string"},"format":{"type":"string"}},"required":["out"]}"#, run: export },
        Tool { name: "diapason_save", desc: "Salva il progetto .diapason / Save the project", schema: r#"{"type":"object","properties":{"out":{"type":"string"}},"required":["out"]}"#, run: save },
        Tool { name: "diapason_open", desc: "Apre un progetto .diapason / Open a project", schema: r#"{"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}"#, run: open },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::parse;

    fn call(s: &mut State, n: &str, a: &str) -> Result<String, String> {
        let t = tools().iter().find(|t| t.name == n).unwrap();
        (t.run)(s, &parse(a).unwrap())
    }

    #[test]
    fn agent_builds_a_song() {
        let mut s = State::default();
        call(&mut s, "diapason_new", r#"{"template":"Hip hop"}"#).unwrap();
        assert!(s.song.tracks.len() >= 4);
        assert!(call(&mut s, "diapason_new", r#"{"template":"Polka"}"#).is_err());
        call(&mut s, "diapason_new", r#"{}"#).unwrap();
        call(&mut s, "diapason_song", r#"{"bpm":100,"key":"Re","mode":"min","beats":3,"cycle_from":1,"cycle_to":2,"cycle":true,"click":true}"#).unwrap();
        assert_eq!((s.song.bpm, s.song.key, s.song.minor, s.song.sig, s.song.cycle, s.song.cycle_on), (100, 2, true, (3, 4), (0, 2), true));
        call(&mut s, "diapason_track_add", r#"{"kind":"batterista"}"#).unwrap();
        call(&mut s, "diapason_region_add", r#"{"track":1,"at":1,"bars":2,"type":"batterista"}"#).unwrap();
        call(&mut s, "diapason_drummer", r#"{"track":1,"region":0,"who":"Theo","x":80,"y":30,"parts":["cassa","percussioni"]}"#).unwrap();
        assert_eq!(s.song.tracks[1].regions[0].body, Body::Drums(Groove { who: 4, x: 80, y: 30, parts: KICK | PERC, fill: 40, swing: 0 }));
        call(&mut s, "diapason_region_add", r#"{"track":0,"at":1}"#).unwrap();
        call(&mut s, "diapason_notes", r#"{"track":0,"region":0,"notes":[[7,12,60,90],[25,12,64]]}"#).unwrap();
        call(&mut s, "diapason_quantize", r#"{"track":0,"region":0,"grid":6}"#).unwrap();
        call(&mut s, "diapason_transpose", r#"{"track":0,"region":0,"semitones":-12}"#).unwrap();
        assert_eq!(s.song.tracks[0].regions[0].notes()[0], Note { at: 6, len: 12, key: 48, vel: 90 });
        call(&mut s, "diapason_track_set", r#"{"track":0,"patch":"Organo rock","vol":70,"pan":-10,"solo":true}"#).unwrap();
        assert_eq!(s.song.tracks[0].patch().name, "Organo rock");
        assert!(call(&mut s, "diapason_track_set", r#"{"track":0,"patch":"Kazoo"}"#).is_err());
        call(&mut s, "diapason_knob", r#"{"track":0,"knob":3,"value":70}"#).unwrap();
        assert_eq!(s.song.tracks[0].fx.reverb, 70, "la manopola Ambiente è la mandata del riverbero");
        call(&mut s, "diapason_fx", r#"{"track":-1,"eq":[2,0,0,3],"comp":30,"amp":1,"gain":80}"#).unwrap();
        assert_eq!(s.song.master.fx.amp.unwrap().gain, 80);
        call(&mut s, "diapason_automation", r#"{"track":0,"what":"volume","points":[[1,0],[2,80]]}"#).unwrap();
        assert_eq!(s.song.tracks[0].auto_vol, [(0, 0), (72, 80)]);
        let found = call(&mut s, "diapason_loops", r#"{"query":"elettronica basso"}"#).unwrap();
        let id: i64 = found.split(':').next().unwrap().parse().unwrap();
        call(&mut s, "diapason_loop_add", &format!(r#"{{"loop":{id},"at":2}}"#)).unwrap();
        assert_eq!(s.song.tracks.len(), 3);
        call(&mut s, "diapason_marker", r#"{"name":"Intro","at":1,"bars":1}"#).unwrap();
        call(&mut s, "diapason_marker", r#"{"action":"rename","marker":0,"name":"Strofa"}"#).unwrap();
        call(&mut s, "diapason_marker", r#"{"action":"move","marker":0,"at":3}"#).unwrap();
        assert_eq!(s.song.markers[0], Marker { at: 2, len: 1, name: "Strofa".into() });
        let txt = call(&mut s, "diapason_show", "{}").unwrap();
        assert!(txt.contains("Theo") && txt.contains("Strofa"), "{txt}");
        assert!(call(&mut s, "diapason_library", r#"{"what":"batteristi"}"#).unwrap().contains("Nina"));
        call(&mut s, "diapason_region_remove", r#"{"track":1,"region":0}"#).unwrap();
        call(&mut s, "diapason_track_remove", r#"{"track":2}"#).unwrap();
        assert!(call(&mut s, "diapason_export", r#"{"out":"x.wav"}"#).is_err(), "senza disco non scrive");
    }
}
