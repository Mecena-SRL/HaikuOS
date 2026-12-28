//! Strumenti MCP di Diapason: tutto quello che si fa nell'app (modelli, tracce, suoni,
//! Smart Controls, effetti, automazione, regioni, note, batterista, loop, marcatori,
//! ciclo, metronomo, esportazione). Tracce e regioni si indicano per indice da 0; il
//! master è la traccia -1. Le posizioni sono in battute, le note in tick (24 = 1/4).
use super::studio;
use super::gen::{self, loop_at, loops, template, TEMPLATES};
use super::plugin::{self, Preset, Slot, PLUGINS};
use super::sound::{Bank, CATS, PATCHES};
use super::studio::{Cell, Live, Sampler, Steps};
use super::{drummers, key_name, name, parse_key, Amp, Body, Groove, Kind, Marker, Note, Region, Song, Track, AMPS, EQ_NAMES, HATS, KICK, MAX_BARS, PERC, TOMS, TPQ};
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
                Body::Session(p) => format!("session {} stile {}", studio::PLAYERS[p.kind as usize % studio::PLAYERS.len()], studio::STYLES[p.style as usize % studio::STYLES.len()].1),
                Body::Steps(st) => format!("sequencer a passi, {} passi", st.len),
                Body::Audio(a) => format!("file audio {} ({} bpm)", a.path, a.bpm),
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
        g.set_eco("ogni", v.clamp(1, 16) as u8);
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
    let grid = need(a, "grid")?.clamp(1, 4 * TPQ as i64) as u32;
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
    let (pcm, missing) = mixdown(s, 44_100);
    let b = prisma::audio::encode(&pcm, f).map_err(|e| format!("{e:?}"))?;
    if !(s.save)(out, &b) {
        return Err(format!("scrittura fallita / cannot write {out}"));
    }
    let warn = if missing.is_empty() { String::new() } else { format!(" (file mancanti / missing: {})", missing.join(", ")) };
    Ok(format!("{out}: {} ms, {} byte{warn}", s.song.len_ms(), b.len()))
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

// ------------------------------------------------------------ plugin, preset, campionatori

/// Mixdown con i file del brano (campionatori e regioni audio) letti dal disco.
fn mixdown(s: &State, rate: u32) -> (prisma::Pcm, Vec<String>) {
    let mut bank = Bank::new();
    let load = s.load;
    bank.prepare(&s.song, &mut |p| load(p));
    (super::sound::render_with(&s.song, rate, &mut bank), bank.missing)
}

fn plugins(_: &mut State, _: &Value) -> Result<String, String> {
    let mut o = String::from("Plugin Diapason (VST/AU non girano su HaikuOS: plugin nativi) / native plugins\n");
    for p in PLUGINS.iter() {
        let kind = ["effetto", "pedale", "MIDI", "strumento"][p.kind as usize];
        let ps: Vec<String> = p.params.iter().map(|x| format!("{}={}..{}{}", x.id, x.min, x.max, x.unit)).collect();
        o += &format!("{} — {} ({kind}, {}): {} [{}]\n", p.id, p.name, p.cat, p.desc, ps.join(" "));
    }
    o += "\nPreset di fabbrica / factory presets: ";
    o += &plugin::factory().iter().map(|p| p.name.clone()).collect::<Vec<_>>().join(", ");
    Ok(o)
}

fn chain_text(t: &Track) -> String {
    if t.fxs.is_empty() {
        return format!("{}: catena vuota / empty chain", t.name);
    }
    format!("{}: {}", t.name, t.fxs.iter().enumerate().map(|(i, x)| format!("[{i}] {}", x.to_text())).collect::<Vec<_>>().join(" | "))
}

/// Imposta i parametri passati come oggetto {id: valore}.
fn set_params(sl: &mut Slot, a: &Value) -> Result<(), String> {
    if let Value::Obj(kv) = a.get("params") {
        let info = sl.info().ok_or("plugin sconosciuto / unknown plugin")?;
        for (k, v) in kv {
            let i = info.params.iter().position(|p| p.id == k).ok_or_else(|| format!("parametro sconosciuto / unknown param: {k}"))?;
            sl.set(i, v.num().ok_or_else(|| format!("{k}: serve un numero / number expected"))? as f32);
        }
    }
    Ok(())
}

fn plugin_tool(s: &mut State, a: &Value) -> Result<String, String> {
    let t = track(&mut s.song, a)?;
    let slot = int(a, "slot");
    match a.get("action").str().unwrap_or("add") {
        "add" => {
            let id = text(a, "plugin")?;
            let mut sl = Slot::new(id).ok_or_else(|| format!("plugin sconosciuto / unknown plugin: {id}"))?;
            set_params(&mut sl, a)?;
            if t.fxs.len() >= 8 {
                return Err("al massimo 8 plugin per traccia / at most 8 plugins".into());
            }
            let at = slot.map_or(t.fxs.len(), |i| (i.max(0) as usize).min(t.fxs.len()));
            t.fxs.insert(at, sl);
        }
        "set" | "on" | "off" | "remove" | "move" => {
            let i = slot.ok_or("manca 'slot' / missing 'slot'")?.max(0) as usize;
            if i >= t.fxs.len() {
                return Err(format!("slot {i} vuoto / empty slot"));
            }
            match a.get("action").str() {
                Some("remove") => {
                    t.fxs.remove(i);
                }
                Some("on") => t.fxs[i].on = true,
                Some("off") => t.fxs[i].on = false,
                Some("move") => {
                    let sl = t.fxs.remove(i);
                    let to = (need(a, "to")?.max(0) as usize).min(t.fxs.len());
                    t.fxs.insert(to, sl);
                }
                _ => set_params(&mut t.fxs[i], a)?,
            }
        }
        x => return Err(format!("azione sconosciuta / unknown action: {x}")),
    }
    Ok(chain_text(t))
}

fn preset(s: &mut State, a: &Value) -> Result<String, String> {
    let i = need(a, "track")?;
    match a.get("action").str().unwrap_or("load") {
        "save" => {
            let out = text(a, "out")?;
            let t = track(&mut s.song, a)?;
            let p = Preset { name: a.get("name").str().unwrap_or(&t.name).into(), instrument: flag(a, "instrument") == Some(true), patch: Some(t.patch().name.into()), chain: t.fxs.clone() };
            if !(s.save)(out, p.to_text().as_bytes()) {
                return Err(format!("scrittura fallita / cannot write {out}"));
            }
            Ok(format!("{out}: {} plugin salvati / saved", p.chain.len()))
        }
        _ => {
            let p = match (a.get("path").str(), a.get("name").str()) {
                (Some(path), _) => Preset::from_text(core::str::from_utf8(&(s.load)(path).ok_or_else(|| format!("non trovo / cannot read {path}"))?).map_err(|_| "non è testo / not text")?)?,
                (_, Some(n)) => plugin::factory().into_iter().find(|p| p.name.eq_ignore_ascii_case(n)).ok_or_else(|| format!("preset sconosciuto / unknown preset: {n}"))?,
                _ => return Err("serve 'path' o 'name' / need 'path' or 'name'".into()),
            };
            let t = track(&mut s.song, a)?;
            if let Some(pi) = p.patch.as_deref().and_then(|n| PATCHES.iter().position(|x| x.name.eq_ignore_ascii_case(n))) {
                if i >= 0 && p.instrument {
                    t.patch = pi as u16;
                }
            }
            t.fxs = p.chain;
            Ok(format!("{} → {}", p.name, chain_text(t)))
        }
    }
}

fn sampler(s: &mut State, a: &Value) -> Result<String, String> {
    let path = field(text(a, "path")?, "|")?;
    let name = field(a.get("name").str().unwrap_or_else(|| path.rsplit('/').next().unwrap_or(path).rsplit_once('.').map_or(path, |x| x.0)), "|")?;
    let sm = Sampler { name: name.into(), path: path.into(), preset: int(a, "preset").unwrap_or(0).clamp(0, 65535) as u16, root: int(a, "root").unwrap_or(0).clamp(0, 127) as u8, looped: flag(a, "loop").unwrap_or(false) };
    let load = s.load;
    let zones = super::sound::load_sampler(&sm, &mut |p| load(p)).ok_or_else(|| format!("non riesco a leggere / cannot load {path}"))?;
    let mut info = format!("{} \"{name}\": {} zone", sm.kind(), zones.len());
    if path.to_lowercase().ends_with(".sf2") {
        if let Some(b) = load(path) {
            if let Ok(ps) = prisma::audio::sf2::load(&b) {
                info += &format!("; preset: {}", ps.iter().enumerate().map(|(i, p)| format!("{i} {}", p.name)).collect::<Vec<_>>().join(", "));
            }
        }
    }
    s.song.samplers.retain(|x| x.name != name);
    s.song.samplers.push(sm);
    let t = match int(a, "track") {
        Some(t) if t >= 0 && (t as usize) < s.song.tracks.len() => t as usize,
        _ => s.song.add_track(Kind::Inst, None),
    };
    s.song.tracks[t].sampler = Some(name.into());
    s.song.tracks[t].name = name.into();
    Ok(format!("{info}; sulla traccia {t} / on track {t}"))
}

// ------------------------------------------------------------ accordi, session, passi

fn chords(s: &mut State, a: &Value) -> Result<String, String> {
    if let Some(list) = a.get("chords").str() {
        s.song.chords = studio::parse_chords(&s.song, list)?;
    }
    let d = studio::diatonic(s.song.key, s.song.minor);
    let strip: Vec<String> = d.iter().map(|c| format!("{} ({})", c.name(), studio::roman(s.song.key, s.song.minor, c).unwrap_or_default())).collect();
    let bar = s.song.bar();
    let track: Vec<String> = s.song.chords.iter().map(|c| format!("{}:{}", c.at / bar + 1, c.name())).collect();
    Ok(format!("Traccia accordi / chord track: {}\nStriscia della tonalità / chord strip: {}", if track.is_empty() { "— (I-V-vi-IV)".into() } else { track.join(" ") }, strip.join(", ")))
}

fn session(s: &mut State, a: &Value) -> Result<String, String> {
    let kind = match a.get("player").str().unwrap_or("basso") {
        "tastiere" | "keys" | "piano" => 1,
        "chitarra" | "guitar" => 2,
        _ => 0,
    };
    let (t, r) = match (int(a, "track"), int(a, "region")) {
        (Some(t), Some(r)) => (t.max(0) as usize, r.max(0) as usize),
        _ => (studio::add_session(&mut s.song, kind), 0),
    };
    let reg = s.song.tracks.get_mut(t).and_then(|t| t.regions.get_mut(r)).ok_or("regione inesistente / no such region")?;
    let Body::Session(p) = &mut reg.body else { return Err("non è una regione session / not a session region".into()) };
    if let Some(st) = a.get("style").str() {
        p.style = studio::STYLES.iter().position(|x| x.0 == p.kind && x.1.eq_ignore_ascii_case(st)).ok_or_else(|| format!("stile sconosciuto / unknown style: {st}"))? as u8;
    }
    if let Some(x) = int(a, "x") {
        p.x = x.clamp(0, 100) as u8;
    }
    if let Some(y) = int(a, "y") {
        p.y = y.clamp(0, 100) as u8;
    }
    reg.name = p.style_name().into();
    Ok(format!("traccia {t}, regione {r}: {} {} x{} y{}", studio::PLAYERS[p.kind as usize], p.style_name(), p.x, p.y))
}

fn steps(s: &mut State, a: &Value) -> Result<String, String> {
    let r = region(&mut s.song, a)?;
    let mut st = match &r.body {
        Body::Steps(st) => st.clone(),
        _ => Steps::drums(),
    };
    if let Some(g) = int(a, "grid") {
        st.grid = g.clamp(1, 96) as u8;
    }
    if let Some(rows) = a.get("rows").arr() {
        st.rows.clear();
        for row in rows {
            let v = row.arr().filter(|v| v.len() == 2).ok_or("riga: [nota, \"X.x.\"] / row: [note, pattern]")?;
            let key = v[0].num().unwrap_or(36.0).clamp(0.0, 127.0) as u8;
            let pat = v[1].str().unwrap_or("");
            st.rows.push((key, pat.bytes().take(64).map(|c| match c {
                b'X' => 115,
                b'x' => 80,
                b'o' => 45,
                _ => 0,
            }).collect()));
        }
        st.len = st.rows.iter().map(|r| r.1.len()).max().unwrap_or(16).max(1) as u8;
    }
    if let Some(l) = int(a, "len") {
        st.len = l.clamp(1, 64) as u8;
        st.rows.iter_mut().for_each(|r| r.1.resize(st.len as usize, 0));
    }
    let n = st.notes(r.len).len();
    r.body = Body::Steps(st);
    Ok(format!("{}: sequencer a passi, {n} note / notes", r.name))
}

// ------------------------------------------------------------ Live Loops, gruppi

fn live(s: &mut State, a: &Value) -> Result<String, String> {
    let g = &mut s.song;
    match a.get("action").str().unwrap_or("show") {
        "fill" => g.live = Live::from_song(g),
        "quant" => g.live.quant = match a.get("quant").str().unwrap_or("bar") {
            "beat" | "battito" => 1,
            "now" | "subito" => 2,
            _ => 0,
        },
        "cell" => {
            let (t, sc) = (need(a, "track")?.max(0) as usize, need(a, "scene")?.clamp(0, 15) as u8);
            let src = g.tracks.get(t).and_then(|x| x.regions.get(int(a, "region").unwrap_or(0).max(0) as usize)).cloned().ok_or("regione inesistente / no such region")?;
            g.live.cells.retain(|c| !(c.track as usize == t && c.scene == sc));
            let mut r = src;
            r.at = 0;
            g.live.cells.push(Cell { track: t as u8, scene: sc, region: r });
            g.live.scenes = g.live.scenes.max(sc + 1);
        }
        "perform" => {
            let mut order = Vec::new();
            for o in a.get("order").arr().unwrap_or(&[]) {
                let v = o.arr().filter(|v| v.len() == 2).ok_or("ordine: [[scena, battute], ...] / order: [[scene, bars]]")?;
                order.push((v[0].num().unwrap_or(0.0).clamp(0.0, 15.0) as u8, v[1].num().unwrap_or(4.0).clamp(1.0, MAX_BARS as f64) as u32));
            }
            if order.is_empty() {
                return Err("manca 'order' / missing 'order'".into());
            }
            studio::perform(g, &order);
        }
        _ => {}
    }
    let mut o = format!("Live Loops: {} scene, avvio {} / launch\n", g.live.scenes, ["a battuta", "a battito", "subito"][g.live.quant as usize % 3]);
    for c in &g.live.cells {
        o += &format!("  traccia {} scena {}: {} ({} battute)\n", c.track, c.scene, c.region.name, c.region.len.div_ceil(g.bar()));
    }
    Ok(o)
}

fn stack_tool(s: &mut State, a: &Value) -> Result<String, String> {
    if let Some(ids) = a.get("tracks").arr() {
        let ids: Vec<usize> = ids.iter().filter_map(|v| v.num()).map(|n| n.max(0.0) as usize).filter(|&i| i < s.song.tracks.len()).collect();
        if ids.is_empty() {
            return Err("nessuna traccia valida / no valid tracks".into());
        }
        studio::stack(&mut s.song, &ids, field(a.get("name").str().unwrap_or("Gruppo"), "")?);
    }
    if let (Some(id), Some(v)) = (int(a, "stack"), int(a, "vol")) {
        let st = s.song.stacks.iter_mut().find(|x| x.id as i64 == id).ok_or("gruppo inesistente / no such stack")?;
        st.vol = v.clamp(0, 100) as u8;
    }
    Ok(s.song.stacks.iter().map(|st| format!("{} {} vol {}: tracce {:?}", st.id, st.name, st.vol, s.song.tracks.iter().enumerate().filter(|t| t.1.stack == st.id).map(|t| t.0).collect::<Vec<_>>())).collect::<Vec<_>>().join("\n"))
}

// ------------------------------------------------------------ audio, mastering, suoneria

fn audio_add(s: &mut State, a: &Value) -> Result<String, String> {
    let path = field(text(a, "path")?, "|")?;
    let b = (s.load)(path).ok_or_else(|| format!("non trovo / cannot read {path}"))?;
    let pcm = prisma::audio::decode(&b).map_err(|e| format!("{e:?}"))?;
    let found = prisma::audio::tune::tempo(&pcm);
    let bpm = int(a, "bpm").map(|b| b as f32).or(found).unwrap_or(s.song.bpm as f32).clamp(40.0, 240.0);
    let secs = pcm.data.len() as f32 / pcm.channels.max(1) as f32 / pcm.rate.max(1) as f32;
    let flex = flag(a, "flex").unwrap_or(found.is_some());
    // durata in battute al tempo del brano (con Flex) o al tempo proprio
    let beats = secs * if flex { bpm } else { s.song.bpm as f32 } / 60.0;
    let bar = s.song.bar();
    let len = ((beats * s.song.beat() as f32) as u32).max(1);
    let at = (int(a, "at").unwrap_or(1) - 1).clamp(0, MAX_BARS as i64 - 1) as u32 * bar;
    let t = match int(a, "track") {
        Some(t) if t >= 0 && (t as usize) < s.song.tracks.len() => t as usize,
        _ => s.song.add_track(Kind::Audio, None),
    };
    let r = super::AudioRef { path: path.into(), bpm: (bpm + 0.5) as u16, tune: int(a, "tune").unwrap_or(0).clamp(0, 100) as u8, flex };
    let name = path.rsplit('/').next().unwrap_or(path);
    s.song.tracks[t].regions.push(Region::new(at, len.min(MAX_BARS * bar - at), name, Body::Audio(r)));
    s.song.tracks[t].regions.sort_by_key(|r| r.at);
    Ok(format!("{name} sulla traccia {t}: {secs:.1} s, tempo {} ({bpm:.0} bpm), Flex {} / added", if found.is_some() { "rilevato" } else { "dato" }, if flex { "sì" } else { "no" }))
}

fn scale_q(s: &mut State, a: &Value) -> Result<String, String> {
    let (t, r) = (need(a, "track")?.max(0) as usize, need(a, "region")?.max(0) as usize);
    if s.song.tracks.get(t).and_then(|x| x.regions.get(r)).is_none() {
        return Err("regione inesistente / no such region".into());
    }
    studio::scale_quantize(&mut s.song, t, r);
    Ok(format!("note nella scala di {} / notes snapped to the scale", key_name(s.song.key, s.song.minor)))
}

fn master_tool(s: &mut State, a: &Value) -> Result<String, String> {
    let style = a.get("style").str().and_then(|n| studio::MASTER_STYLES.iter().position(|x| x.0.eq_ignore_ascii_case(n))).unwrap_or(0);
    let mut bank = Bank::new();
    let load = s.load;
    bank.prepare(&s.song, &mut |p| load(p));
    let r = studio::master(&mut s.song, &mut bank, style);
    Ok(format!("Mastering {}: {:.1} → {:.1} LUFS, picco {:.1} dBFS, EQ gravi/medi/acuti {:+.1}/{:+.1}/{:+.1} dB, guadagno {:+.1} dB", studio::MASTER_STYLES[style].0, r.before, r.after, r.peak_db, r.eq[0], r.eq[1], r.eq[2], r.gain))
}

fn ringtone(s: &mut State, a: &Value) -> Result<String, String> {
    let out = text(a, "out")?;
    let mut bank = Bank::new();
    let load = s.load;
    bank.prepare(&s.song, &mut |p| load(p));
    let p = studio::ringtone(&s.song, &mut bank, 44_100);
    let f = if out.ends_with(".aif") || out.ends_with(".aiff") { prisma::audio::Format::Aiff } else { prisma::audio::Format::Wav };
    let b = prisma::audio::encode(&p, f).map_err(|e| format!("{e:?}"))?;
    if !(s.save)(out, &b) {
        return Err(format!("scrittura fallita / cannot write {out}"));
    }
    Ok(format!("{out}: suoneria di {:.1} s / ringtone", p.data.len() as f32 / 2.0 / 44_100.0))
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
        Tool { name: "diapason_notes", desc: "Note in una regione MIDI: notes [[inizio, durata (tick, 960 = 1/4), altezza MIDI, intensità], ...], replace / Add notes", schema: r#"{"type":"object","properties":{"track":{"type":"integer"},"region":{"type":"integer"},"notes":{"type":"array","items":{"type":"array","items":{"type":"integer"}}},"replace":{"type":"boolean"}},"required":["track","region","notes"]}"#, run: notes },
        Tool { name: "diapason_quantize", desc: "Quantizza una regione MIDI: grid in tick (240 = 1/16, 480 = 1/8, 320 = terzina), strength 0-100 / Quantize", schema: r#"{"type":"object","properties":{"track":{"type":"integer"},"region":{"type":"integer"},"grid":{"type":"integer"},"strength":{"type":"integer"}},"required":["track","region","grid"]}"#, run: quantize },
        Tool { name: "diapason_transpose", desc: "Traspone una regione di semitones / Transpose a region", schema: r#"{"type":"object","properties":{"track":{"type":"integer"},"region":{"type":"integer"},"semitones":{"type":"integer"}},"required":["track","region","semitones"]}"#, run: transpose },
        Tool { name: "diapason_drummer", desc: "Batterista della regione: who (nome), x semplice→complesso, y piano→forte, fill, swing 0-100, parts [cassa, charleston, tom, percussioni] / Drummer settings", schema: r#"{"type":"object","properties":{"track":{"type":"integer"},"region":{"type":"integer"},"who":{"type":"string"},"x":{"type":"integer"},"y":{"type":"integer"},"fill":{"type":"integer"},"swing":{"type":"integer"},"parts":{"type":"array","items":{"type":"string"}}},"required":["track","region"]}"#, run: drummer },
        Tool { name: "diapason_library", desc: "Elenca what: suoni (per categoria), batteristi, modelli / List patches, drummers, templates", schema: r#"{"type":"object","properties":{"what":{"type":"string"}}}"#, run: library },
        Tool { name: "diapason_loops", desc: "Cerca nella libreria dei loop (query: genere, strumento, nome) / Search loops", schema: r#"{"type":"object","properties":{"query":{"type":"string"}}}"#, run: find_loops },
        Tool { name: "diapason_loop_add", desc: "Mette un loop nel brano: loop (id), at (battuta), bars, track (facoltativa: se manca ne crea una) / Add a loop", schema: r#"{"type":"object","properties":{"loop":{"type":"integer"},"at":{"type":"integer"},"bars":{"type":"integer"},"track":{"type":"integer"}},"required":["loop"]}"#, run: add_loop },
        Tool { name: "diapason_marker", desc: "Marcatori di arrangiamento: action add|move|remove|rename, marker (indice), at (battuta), bars, name (Intro, Strofa, Ritornello, Bridge, Finale) / Arrangement markers", schema: r#"{"type":"object","properties":{"action":{"type":"string"},"marker":{"type":"integer"},"at":{"type":"integer"},"bars":{"type":"integer"},"name":{"type":"string"}}}"#, run: marker },
        Tool { name: "diapason_export", desc: "Mixdown del brano su disco: out, format wav|flac|aiff / Bounce to WAV, FLAC or AIFF", schema: r#"{"type":"object","properties":{"out":{"type":"string"},"format":{"type":"string"}},"required":["out"]}"#, run: export },
        Tool { name: "diapason_save", desc: "Salva il progetto .diapason / Save the project", schema: r#"{"type":"object","properties":{"out":{"type":"string"}},"required":["out"]}"#, run: save },
        Tool { name: "diapason_open", desc: "Apre un progetto .diapason / Open a project", schema: r#"{"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}"#, run: open },
        Tool { name: "diapason_plugins", desc: "Elenca i plugin nativi di Diapason (effetti, pedali, MIDI, strumento) con i parametri, e i preset di fabbrica. VST/AU non sono supportati su HaikuOS / List native plugins", schema: r#"{"type":"object","properties":{}}"#, run: plugins },
        Tool { name: "diapason_plugin", desc: "Catena plugin di una traccia (-1 = master): action add|set|on|off|remove|move, plugin (id), slot (indice), to, params {id: valore} / Edit a track's plugin chain", schema: r#"{"type":"object","properties":{"track":{"type":"integer"},"action":{"type":"string"},"plugin":{"type":"string"},"slot":{"type":"integer"},"to":{"type":"integer"},"params":{"type":"object"}},"required":["track"]}"#, run: plugin_tool },
        Tool { name: "diapason_preset", desc: "Preset .dpreset: action load (path o name di fabbrica) applica alla traccia; save scrive out con la catena della traccia (instrument: anche il suono) / Load or save a .dpreset", schema: r#"{"type":"object","properties":{"track":{"type":"integer"},"action":{"type":"string"},"path":{"type":"string"},"name":{"type":"string"},"out":{"type":"string"},"instrument":{"type":"boolean"}},"required":["track"]}"#, run: preset },
        Tool { name: "diapason_sampler", desc: "Strumento a campioni da file: path .sf2 (preset n), .sfz o audio (Quick Sampler: root nota, loop); lo mette su track o su una traccia nuova / Load SF2, SFZ or a sample", schema: r#"{"type":"object","properties":{"path":{"type":"string"},"name":{"type":"string"},"preset":{"type":"integer"},"root":{"type":"integer"},"loop":{"type":"boolean"},"track":{"type":"integer"}},"required":["path"]}"#, run: sampler },
        Tool { name: "diapason_chords", desc: "Traccia accordi: chords \"Do Lam Fa Sol\" (uno per battuta, '-' ripete) e striscia degli accordi della tonalità / Chord track and chord strip", schema: r#"{"type":"object","properties":{"chords":{"type":"string"}}}"#, run: chords },
        Tool { name: "diapason_session", desc: "Session Player che segue gli accordi: player basso|tastiere|chitarra (nuova traccia) o track+region; style, x semplice→complesso, y piano→forte / Session players", schema: r#"{"type":"object","properties":{"player":{"type":"string"},"track":{"type":"integer"},"region":{"type":"integer"},"style":{"type":"string"},"x":{"type":"integer"},"y":{"type":"integer"}}}"#, run: session },
        Tool { name: "diapason_steps", desc: "Sequencer a passi nella regione: rows [[nota, \"X.x.o...\"]] (X forte, x medio, o piano), grid ventiquattresimi di movimento per passo (6 = 1/16), len passi / Step sequencer", schema: r#"{"type":"object","properties":{"track":{"type":"integer"},"region":{"type":"integer"},"rows":{"type":"array"},"grid":{"type":"integer"},"len":{"type":"integer"}},"required":["track","region"]}"#, run: steps },
        Tool { name: "diapason_live", desc: "Live Loops: action show|fill (dal brano)|cell (track, scene, region)|quant (bar|beat|now)|perform (order [[scena, battute]] → arrangiamento) / Live Loops grid", schema: r#"{"type":"object","properties":{"action":{"type":"string"},"track":{"type":"integer"},"scene":{"type":"integer"},"region":{"type":"integer"},"quant":{"type":"string"},"order":{"type":"array"}}}"#, run: live },
        Tool { name: "diapason_stack", desc: "Gruppi di tracce (Track Stack): tracks [indici] + name crea; stack + vol cambia il volume / Track stacks", schema: r#"{"type":"object","properties":{"tracks":{"type":"array","items":{"type":"integer"}},"name":{"type":"string"},"stack":{"type":"integer"},"vol":{"type":"integer"}}}"#, run: stack_tool },
        Tool { name: "diapason_audio_add", desc: "Importa un file audio come regione: path, at, track; Smart Tempo trova il bpm (o bpm), flex adatta al tempo del brano, tune 0-100 correzione d'intonazione / Import audio with Smart Tempo, Flex and pitch correction", schema: r#"{"type":"object","properties":{"path":{"type":"string"},"at":{"type":"integer"},"track":{"type":"integer"},"bpm":{"type":"integer"},"flex":{"type":"boolean"},"tune":{"type":"integer"}},"required":["path"]}"#, run: audio_add },
        Tool { name: "diapason_scale_quantize", desc: "Porta le note di una regione MIDI nella scala del brano / Scale quantize", schema: r#"{"type":"object","properties":{"track":{"type":"integer"},"region":{"type":"integer"}},"required":["track","region"]}"#, run: scale_q },
        Tool { name: "diapason_master", desc: "Assistente di mastering: style Bilanciato|Caldo|Brillante|Potente; misura, corregge EQ, comprime e porta alla loudness obiettivo / Mastering assistant", schema: r#"{"type":"object","properties":{"style":{"type":"string"}}}"#, run: master_tool },
        Tool { name: "diapason_ringtone", desc: "Suoneria: 30 secondi dal ritornello con dissolvenze, out .wav o .aiff / Ringtone export", schema: r#"{"type":"object","properties":{"out":{"type":"string"}},"required":["out"]}"#, run: ringtone },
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
        assert_eq!(s.song.tracks[1].regions[0].body, Body::Drums(Groove { who: 4, x: 80, y: 30, parts: KICK | PERC, fill: 40, swing: 0, ..Default::default() }));
        call(&mut s, "diapason_region_add", r#"{"track":0,"at":1}"#).unwrap();
        call(&mut s, "diapason_notes", r#"{"track":0,"region":0,"notes":[[280,480,60,90],[1000,480,64]]}"#).unwrap();
        call(&mut s, "diapason_quantize", r#"{"track":0,"region":0,"grid":240}"#).unwrap();
        call(&mut s, "diapason_transpose", r#"{"track":0,"region":0,"semitones":-12}"#).unwrap();
        assert_eq!(s.song.tracks[0].regions[0].notes()[0], Note { at: 240, len: 480, key: 48, vel: 90 });
        call(&mut s, "diapason_track_set", r#"{"track":0,"patch":"Organo rock","vol":70,"pan":-10,"solo":true}"#).unwrap();
        assert_eq!(s.song.tracks[0].patch().name, "Organo rock");
        assert!(call(&mut s, "diapason_track_set", r#"{"track":0,"patch":"Kazoo"}"#).is_err());
        call(&mut s, "diapason_knob", r#"{"track":0,"knob":3,"value":70}"#).unwrap();
        assert_eq!(s.song.tracks[0].fx.reverb, 70, "la manopola Ambiente è la mandata del riverbero");
        call(&mut s, "diapason_fx", r#"{"track":-1,"eq":[2,0,0,3],"comp":30,"amp":1,"gain":80}"#).unwrap();
        assert_eq!(s.song.master.fx.amp.unwrap().gain, 80);
        call(&mut s, "diapason_automation", r#"{"track":0,"what":"volume","points":[[1,0],[2,80]]}"#).unwrap();
        assert_eq!(s.song.tracks[0].auto_vol, [(0, 0), (3 * TPQ, 80)]);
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

    #[test]
    fn plugins_samplers_and_studio_tools() {
        extern crate std;
        let mut s = State { load: |p| std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../prisma/tests").join(p)).ok(), ..State::default() };
        call(&mut s, "diapason_new", r#"{}"#).unwrap();
        assert!(call(&mut s, "diapason_plugins", "{}").unwrap().contains("arp"));
        call(&mut s, "diapason_plugin", r#"{"track":0,"plugin":"chorus","params":{"mix":70}}"#).unwrap();
        call(&mut s, "diapason_plugin", r#"{"track":0,"plugin":"drive","slot":0}"#).unwrap();
        assert!(call(&mut s, "diapason_plugin", r#"{"track":0,"plugin":"vst"}"#).is_err());
        assert!(call(&mut s, "diapason_plugin", r#"{"track":0,"action":"set","slot":1,"params":{"nope":1}}"#).is_err());
        call(&mut s, "diapason_plugin", r#"{"track":0,"action":"off","slot":1}"#).unwrap();
        assert_eq!((s.song.tracks[0].fxs[0].id.as_str(), s.song.tracks[0].fxs[1].on), ("drive", false));
        call(&mut s, "diapason_preset", r#"{"track":0,"name":"Lo-fi"}"#).unwrap();
        assert_eq!(s.song.tracks[0].fxs.len(), 3);
        let out = call(&mut s, "diapason_sampler", r#"{"path":"data/tiny.sf2","preset":1}"#).unwrap();
        assert!(out.contains("Acuto"), "{out}");
        call(&mut s, "diapason_sampler", r#"{"path":"sfz/tiny.sfz","track":0}"#).unwrap();
        assert_eq!(s.song.tracks[0].sampler.as_deref(), Some("tiny"));
        assert!(call(&mut s, "diapason_sampler", r#"{"path":"nope.sfz"}"#).is_err());
        call(&mut s, "diapason_chords", r#"{"chords":"Do Lam Fa Sol"}"#).unwrap();
        assert_eq!(s.song.chords.len(), 4);
        let o = call(&mut s, "diapason_session", r#"{"player":"basso","style":"Walking","x":70}"#).unwrap();
        assert!(o.contains("Walking"), "{o}");
        let t = s.song.tracks.len() - 1;
        call(&mut s, "diapason_region_add", &format!(r#"{{"track":{t},"at":9,"bars":1}}"#)).unwrap();
        call(&mut s, "diapason_steps", &format!(r#"{{"track":{t},"region":1,"rows":[[36,"X...x..."],[38,"....X..."]]}}"#)).unwrap();
        call(&mut s, "diapason_stack", r#"{"tracks":[0,1],"name":"Ritmica"}"#).unwrap();
        call(&mut s, "diapason_live", &format!(r#"{{"action":"cell","track":{t},"scene":0}}"#)).unwrap();
        call(&mut s, "diapason_live", r#"{"action":"perform","order":[[0,2]]}"#).unwrap();
        assert_eq!(s.song.markers.len(), 1);
        let back = Song::from_text(&s.song.to_text()).unwrap();
        assert_eq!(back, s.song, "tutto si salva nel .diapason");
        call(&mut s, "diapason_audio_add", r#"{"path":"sfz/low.wav","bpm":120,"tune":50}"#).unwrap();
        assert!(matches!(s.song.tracks.last().unwrap().regions[0].body, Body::Audio(_)));
    }
}
