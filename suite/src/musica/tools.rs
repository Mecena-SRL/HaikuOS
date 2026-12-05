//! Strumenti MCP di Musica: libreria, playlist (anche smart), coda, comandi di ascolto,
//! opzioni ed equalizzatore, conversione, sottotitoli, loudness. Lo stato è `State::music`.
use super::*;
use crate::json::Value;
use crate::mcp::{field, int, text, State, Tool};

fn flag(a: &Value, k: &str) -> Option<bool> {
    match a.get(k) {
        Value::Bool(b) => Some(*b),
        _ => None,
    }
}

fn strs(a: &Value, k: &str) -> Vec<String> {
    match a.get(k) {
        Value::Str(s) => vec![s.clone()],
        v => v.arr().unwrap_or(&[]).iter().filter_map(|x| x.str().map(String::from)).collect(),
    }
}

fn now(s: &State, a: &Value) -> u32 {
    int(a, "now").map(|n| n as u32).unwrap_or_else(|| s.music.lib.songs.iter().map(|x| x.added.max(x.last)).max().unwrap_or(0))
}

fn line(s: &Song) -> String {
    let mut o = format!("{}\t{}\t{}\t{}\t{}", s.path, s.title, s.artist(), s.album(), mmss(s.ms));
    for (on, t) in [(s.loved, "♥".into()), (s.plays > 0, format!("{} ascolti", s.plays)), (s.stars > 0, "★".repeat(s.stars as usize)), (s.video, "video".into())] {
        if on {
            o += &format!("\t{t}");
        }
    }
    o + "\n"
}

fn lines(s: &State, v: &[usize]) -> String {
    if v.is_empty() {
        return "nessun brano / no songs".into();
    }
    v.iter().map(|&i| line(&s.music.lib.songs[i])).collect()
}

fn song<'a>(s: &'a mut State, a: &Value) -> Result<&'a mut Song, String> {
    let p = text(a, "path")?;
    let i = s.music.lib.find(p).ok_or_else(|| format!("non in libreria / not in library: {p}"))?;
    Ok(&mut s.music.lib.songs[i])
}

fn open(s: &mut State, a: &Value) -> Result<String, String> {
    let path = text(a, "path")?;
    let b = (s.load)(path).ok_or("file illeggibile / cannot read file")?;
    s.music.lib = Library::from_text(core::str::from_utf8(&b).map_err(|_| "non è testo / not text")?)?;
    let l = &s.music.lib;
    Ok(format!("{} brani, {} playlist, {} smart", l.songs.len(), l.playlists.len(), l.smart.len()))
}

fn save(s: &mut State, a: &Value) -> Result<String, String> {
    let path = text(a, "path")?;
    let t = s.music.lib.to_text();
    (s.save)(path, t.as_bytes()).then(|| format!("{path}: {} byte", t.len())).ok_or_else(|| format!("scrittura fallita / cannot write {path}"))
}

fn import(s: &mut State, a: &Value) -> Result<String, String> {
    let t = now(s, a);
    let mut o = String::new();
    for p in strs(a, "paths").into_iter().chain(strs(a, "path")) {
        let mut x = Song::new(field(&p, "")?);
        x.added = t;
        let b = (s.load)(&p).ok_or_else(|| format!("file illeggibile / cannot read {p}"))?;
        x.read(&b);
        if prisma::probe::probe(&b).is_none() {
            return Err(format!("formato sconosciuto / unknown format: {p}"));
        }
        let i = s.music.lib.upsert(x);
        o += &line(&s.music.lib.songs[i]);
    }
    if o.is_empty() { Err("manca 'path' / missing 'path'".into()) } else { Ok(o) }
}

fn groups(g: &[Group], l: &Library) -> String {
    g.iter().map(|x| format!("{}\t{}\t{}\n", x.name, x.artist, summary(x.songs.len(), x.ms(l)))).collect()
}

fn list(s: &mut State, a: &Value) -> Result<String, String> {
    let l = &s.music.lib;
    let view = a.get("view").str().unwrap_or("songs");
    let name = a.get("name").str();
    let g = match view {
        "albums" | "album" => l.albums(),
        "artists" | "artisti" => l.artists(),
        "genres" | "generi" => l.genres(),
        "composers" | "compositori" => l.composers(),
        "recent" | "recenti" => l.recent(),
        "songs" | "brani" => return Ok(lines(s, &l.music())),
        "videos" | "video" => return Ok(lines(s, &l.videos())),
        "playlists" | "playlist" => {
            if let Some(n) = name {
                let v = l.list(n, now(s, a)).ok_or_else(|| format!("playlist sconosciuta / unknown playlist: {n}"))?;
                return Ok(lines(s, &v));
            }
            let mut o: String = l.playlists.iter().map(|p| format!("{}\t{}\n", p.name, summary(p.songs.len(), 0).split(',').next().unwrap_or(""))).collect();
            for p in &l.smart {
                let r: Vec<String> = p.rules.iter().map(Rule::text).collect();
                o += &format!("{}\tsmart\t{}\n", p.name, r.join(if p.all { " e " } else { " o " }));
            }
            return Ok(if o.is_empty() { "nessuna playlist / no playlists".into() } else { o });
        }
        v => return Err(format!("vista sconosciuta / unknown view: {v}")),
    };
    match name {
        Some(n) => Ok(lines(s, &g.iter().find(|x| x.name == n).ok_or_else(|| format!("non trovato / not found: {n}"))?.songs)),
        None if g.is_empty() => Ok("vuoto / empty".into()),
        None => Ok(groups(&g, l)),
    }
}

fn search(s: &mut State, a: &Value) -> Result<String, String> {
    Ok(lines(s, &s.music.lib.search(text(a, "query")?)))
}

fn edit(s: &mut State, a: &Value) -> Result<String, String> {
    let x = song(s, a)?;
    for (k, d) in [("title", &mut x.title), ("artist", &mut x.artist), ("album", &mut x.album), ("genre", &mut x.genre), ("composer", &mut x.composer)] {
        if let Some(v) = a.get(k).str() {
            *d = field(v, "")?.into();
        }
    }
    x.year = int(a, "year").map_or(x.year, |v| v as u32);
    x.track = int(a, "track").map_or(x.track, |v| v as u32);
    x.disc = int(a, "disc").map_or(x.disc, |v| v as u32);
    x.stars = int(a, "stars").map_or(x.stars, |v| v.clamp(0, 5) as u8);
    x.loved = flag(a, "loved").unwrap_or(x.loved);
    Ok(line(x))
}

fn status(s: &mut State, _a: &Value) -> Result<String, String> {
    let m = &s.music;
    let o = &m.opt;
    let cur = m.queue.current().and_then(|p| m.lib.find(p)).map(|i| &m.lib.songs[i]);
    let mut r = match cur {
        Some(c) => format!("{} {} / {}\t{}", if m.playing { "▶" } else { "❚❚" }, mmss(m.pos), mmss(c.ms), line(c)),
        None => "fermo / stopped\n".into(),
    };
    r += &format!(
        "casuale {}, ripeti {}, dissolvenza {} s, senza pause {}, Sound Check {}, velocità {}x, equalizzatore {} ({}), prossimi {}",
        if m.queue.shuffle { "sì" } else { "no" },
        m.queue.repeat.name(),
        o.crossfade,
        if o.gapless { "sì" } else { "no" },
        if o.sound_check { "sì" } else { "no" },
        o.speed,
        if o.eq_on { "acceso" } else { "spento" },
        o.preset_name().unwrap_or("manuale"),
        m.queue.upcoming().len()
    );
    if o.sleep > 0 || o.sleep_end {
        r += &(if o.sleep_end { ", spegnimento a fine brano".into() } else { format!(", spegnimento tra {} min", o.sleep) });
    }
    if let (Some(x), Some(y)) = (o.a, o.b) {
        r += &format!(", A-B {}–{}", mmss(x), mmss(y));
    }
    Ok(r)
}

fn play(s: &mut State, a: &Value) -> Result<String, String> {
    let t = now(s, a);
    let l = &s.music.lib;
    let pick = |g: Vec<Group>, n: &str| g.into_iter().find(|x| x.name == n).map(|x| x.songs).ok_or_else(|| format!("non trovato / not found: {n}"));
    let (v, start) = if let Some(n) = a.get("album").str() {
        (pick(l.albums(), n)?, 0)
    } else if let Some(n) = a.get("artist").str() {
        (pick(l.artists(), n)?, 0)
    } else if let Some(n) = a.get("genre").str() {
        (pick(l.genres(), n)?, 0)
    } else if let Some(n) = a.get("playlist").str() {
        (l.list(n, t).ok_or_else(|| format!("playlist sconosciuta / unknown playlist: {n}"))?, 0)
    } else if let Some(p) = a.get("path").str() {
        let i = l.find(p).ok_or_else(|| format!("non in libreria / not in library: {p}"))?;
        let v = if l.songs[i].video { l.videos() } else { l.music() };
        let k = v.iter().position(|&x| x == i).unwrap_or(0);
        (v, k)
    } else {
        (l.music(), 0)
    };
    if v.is_empty() {
        return Err("niente da suonare / nothing to play".into());
    }
    let paths: Vec<String> = v.iter().map(|&i| l.songs[i].path.clone()).collect();
    if let Some(sh) = flag(a, "shuffle") {
        s.music.queue.shuffle = sh;
    }
    s.music.queue.play(paths, start);
    (s.music.playing, s.music.pos) = (true, 0);
    let p = s.music.queue.current().unwrap().clone();
    s.music.lib.played(&p, t);
    status(s, a)
}

fn advance(s: &mut State, a: &Value, fwd: bool) {
    let p = if fwd { s.music.queue.next(false) } else { s.music.queue.prev() };
    s.music.pos = 0;
    match p {
        Some(p) => {
            let t = now(s, a);
            s.music.lib.played(&p, t);
        }
        None => s.music.playing = false,
    }
}

fn control(s: &mut State, a: &Value) -> Result<String, String> {
    if s.music.queue.current().is_none() {
        return Err("coda vuota: usa musica_play / empty queue".into());
    }
    match text(a, "action")? {
        "play" => s.music.playing = true,
        "pause" => s.music.playing = false,
        "toggle" => s.music.playing = !s.music.playing,
        "next" => advance(s, a, true),
        "prev" | "previous" if s.music.pos > 3000 => s.music.pos = 0,
        "prev" | "previous" => advance(s, a, false),
        "seek" => s.music.pos = int(a, "ms").ok_or("manca 'ms' / missing 'ms'")?.max(0) as u32,
        "stop" => (s.music.playing, s.music.pos) = (false, 0),
        x => return Err(format!("azione sconosciuta / unknown action: {x}")),
    }
    status(s, a)
}

fn queue(s: &mut State, a: &Value) -> Result<String, String> {
    let q = &mut s.music.queue;
    let idx = || int(a, "index").map(|v| v.max(0) as usize).ok_or("manca 'index' / missing 'index'");
    match a.get("action").str().unwrap_or("show") {
        "show" => {}
        "next" | "later" => {
            let p = text(a, "path")?;
            if s.music.lib.find(p).is_none() {
                return Err(format!("non in libreria / not in library: {p}"));
            }
            if a.get("action").str() == Some("next") { q.play_next(p.into()) } else { q.play_later(p.into()) }
        }
        "remove" => drop(q.remove(idx()?).ok_or("indice fuori coda / index out of range")?),
        "move" => {
            let to = int(a, "to").ok_or("manca 'to' / missing 'to'")?.max(0) as usize;
            if !q.move_item(idx()?, to) {
                return Err("indice fuori coda / index out of range".into());
            }
        }
        "jump" => {
            q.jump(idx()?);
            s.music.pos = 0;
        }
        "clear" => q.clear_upcoming(),
        x => return Err(format!("azione sconosciuta / unknown action: {x}")),
    }
    let q = &s.music.queue;
    let mut o = match q.current() {
        Some(c) => format!("in riproduzione / now playing: {c}\n"),
        None => "coda vuota / empty queue\n".into(),
    };
    for (i, p) in q.upcoming().iter().enumerate() {
        o += &format!("{i}\t{p}\n");
    }
    Ok(o)
}

fn options(s: &mut State, a: &Value) -> Result<String, String> {
    let m = &mut s.music;
    if let Some(v) = flag(a, "shuffle") {
        m.queue.set_shuffle(v);
    }
    if let Some(r) = a.get("repeat").str() {
        m.queue.repeat = match r {
            "off" | "no" => Repeat::Off,
            "all" | "tutto" => Repeat::All,
            "one" | "uno" => Repeat::One,
            x => return Err(format!("ripeti: off/all/one, non {x}")),
        };
    }
    let o = &mut m.opt;
    o.crossfade = int(a, "crossfade").map_or(o.crossfade, |v| v.clamp(0, 12) as u32);
    o.gapless = flag(a, "gapless").unwrap_or(o.gapless);
    o.sound_check = flag(a, "sound_check").unwrap_or(o.sound_check);
    if let Some(v) = a.get("speed").num() {
        o.speed = (v as f32).clamp(0.5, 2.0);
    }
    o.sleep = int(a, "sleep").map_or(o.sleep, |v| v.clamp(0, 600) as u32);
    o.sleep_end = flag(a, "sleep_end").unwrap_or(o.sleep_end);
    match a.get("ab").str() {
        Some("a") => (o.a, o.b) = (Some(int(a, "ms").unwrap_or(m.pos as i64).max(0) as u32), None),
        Some("b") => o.b = Some(int(a, "ms").unwrap_or(m.pos as i64).max(0) as u32).filter(|&b| o.a.is_some_and(|a| b > a)),
        Some("clear") => (o.a, o.b) = (None, None),
        Some(x) => return Err(format!("ab: a/b/clear, non {x}")),
        None => {}
    }
    status(s, a)
}

fn eq(s: &mut State, a: &Value) -> Result<String, String> {
    let o = &mut s.music.opt;
    if let Some(p) = a.get("preset").str() {
        if !o.preset(p) {
            let names: Vec<&str> = prisma::audio::dsp::PRESETS.iter().map(|p| p.0).collect();
            return Err(format!("preset sconosciuto / unknown preset; preset: {}", names.join(", ")));
        }
    }
    if let Some(b) = a.get("bands").arr() {
        for (i, v) in b.iter().take(10).enumerate() {
            o.eq[i] = v.num().unwrap_or(0.0).clamp(-12.0, 12.0) as f32;
        }
    }
    if let Some(v) = a.get("preamp").num() {
        o.preamp = (v as f32).clamp(-12.0, 12.0);
    }
    o.eq_on = flag(a, "on").unwrap_or(o.eq_on);
    let bands: Vec<String> = prisma::audio::dsp::GRAPHIC_HZ.iter().zip(&o.eq).map(|(f, g)| format!("{}{}: {g:+} dB", if *f >= 1000.0 { *f as u32 / 1000 } else { *f as u32 }, if *f >= 1000.0 { "k" } else { "" })).collect();
    Ok(format!("{} ({}), preamp {:+} dB\n{}", if o.eq_on { "acceso" } else { "spento" }, o.preset_name().unwrap_or("manuale"), o.preamp, bands.join("\n")))
}

fn playlist(s: &mut State, a: &Value) -> Result<String, String> {
    let l = &mut s.music.lib;
    let name = field(text(a, "name")?, "")?;
    let missing = || format!("playlist sconosciuta / unknown playlist: {name}");
    match text(a, "action")? {
        "create" => {
            let n = l.free_name(name);
            let songs = strs(a, "paths").into_iter().filter(|p| l.find(p).is_some()).collect();
            l.playlists.push(Playlist { name: n.clone(), songs });
            return Ok(format!("creata / created: {n}"));
        }
        "delete" => {
            let k = l.playlists.len() + l.smart.len();
            l.playlists.retain(|p| p.name != name);
            l.smart.retain(|p| p.name != name);
            if k == l.playlists.len() + l.smart.len() {
                return Err(missing());
            }
            return Ok(format!("eliminata / deleted: {name}"));
        }
        "rename" => {
            let to = field(text(a, "new_name")?, "")?.to_string();
            if l.playlists.iter().any(|p| p.name == to) {
                return Err(format!("esiste già / already exists: {to}"));
            }
            l.playlist_mut(name).ok_or_else(missing)?.name = to;
        }
        "add" => {
            let add: Vec<String> = strs(a, "paths").into_iter().chain(strs(a, "path")).collect();
            if let Some(p) = add.iter().find(|p| l.find(p).is_none()) {
                return Err(format!("non in libreria / not in library: {p}"));
            }
            l.playlist_mut(name).ok_or_else(missing)?.songs.extend(add);
        }
        "remove" => {
            let p = l.playlist_mut(name).ok_or_else(missing)?;
            let i = int(a, "index").ok_or("manca 'index' / missing 'index'")? as usize;
            (i < p.songs.len()).then(|| p.songs.remove(i)).ok_or("indice fuori lista / index out of range")?;
        }
        "move" => {
            let p = l.playlist_mut(name).ok_or_else(missing)?;
            let (i, to) = (int(a, "index").unwrap_or(-1), int(a, "to").unwrap_or(-1));
            if i < 0 || to < 0 || i as usize >= p.songs.len() || to as usize >= p.songs.len() {
                return Err("indice fuori lista / index out of range".into());
            }
            let x = p.songs.remove(i as usize);
            p.songs.insert(to as usize, x);
        }
        x => return Err(format!("azione sconosciuta / unknown action: {x}")),
    }
    let n = a.get("new_name").str().unwrap_or(name).to_string();
    let v = s.music.lib.list(&n, 0).unwrap_or_default();
    Ok(lines(s, &v))
}

fn smart(s: &mut State, a: &Value) -> Result<String, String> {
    let name = field(text(a, "name")?, "")?;
    let rules = strs(a, "rules").iter().map(|r| Rule::parse(r).ok_or_else(|| format!("regola non valida / bad rule: {r}"))).collect::<Result<Vec<_>, _>>()?;
    let order = match a.get("order").str() {
        Some(o) => Order::parse(o).ok_or_else(|| format!("ordine: titolo/ascolti/recenti/aggiunti, non {o}"))?,
        None => Order::Title,
    };
    let sm = Smart { name: name.into(), rules, all: a.get("match").str() != Some("any"), order, limit: int(a, "limit").unwrap_or(0).max(0) as usize };
    let l = &mut s.music.lib;
    match l.smart.iter_mut().find(|p| p.name == name) {
        Some(p) => *p = sm,
        None if l.playlists.iter().any(|p| p.name == name) => return Err(format!("esiste già / already exists: {name}")),
        None => l.smart.push(sm),
    }
    let t = now(s, a);
    let v = s.music.lib.list(name, t).unwrap_or_default();
    Ok(lines(s, &v))
}

fn load(s: &State, a: &Value) -> Result<Vec<u8>, String> {
    let p = text(a, "path")?;
    (s.load)(p).ok_or_else(|| format!("file illeggibile / cannot read {p}"))
}

fn convert_tool(s: &mut State, a: &Value) -> Result<String, String> {
    let b = load(s, a)?;
    let to = text(a, "format")?.to_lowercase();
    let out = convert(&b, &to)?;
    let p = text(a, "path")?;
    let dst = a.get("out").str().map(String::from).unwrap_or_else(|| format!("{}.{to}", p.rsplit_once('.').map_or(p, |x| x.0)));
    if dst == p {
        return Err("stesso file / same file".into());
    }
    (s.save)(&dst, &out).then(|| format!("{dst}: {} byte", out.len())).ok_or_else(|| format!("scrittura fallita / cannot write {dst}"))
}

fn subtitles(s: &mut State, a: &Value) -> Result<String, String> {
    let b = load(s, a)?;
    let t = String::from_utf8_lossy(&b);
    let c = if text(a, "path")?.to_lowercase().ends_with(".lrc") { lrc(&t) } else { srt(&t) };
    if c.is_empty() {
        return Err("nessun sottotitolo / no subtitles".into());
    }
    if let Some(ms) = int(a, "ms") {
        return Ok(cue_at(&c, ms.max(0) as u32).map_or("(nessuno / none)".into(), |c| c.text.clone()));
    }
    Ok(c.iter().map(|c| format!("{}–{}\t{}\n", mmss(c.from), mmss(c.to), c.text.replace('\n', " / "))).collect())
}

fn loud(s: &mut State, a: &Value) -> Result<String, String> {
    let src = engine::Src::open(load(s, a)?).ok_or("nessun audio decodificabile / no decodable audio")?;
    let l = engine::loudness(src);
    let g = engine::sound_check(l);
    Ok(format!("{l:.1} LUFS, Sound Check {:+.1} dB", 20.0 * prisma::audio::math::log10(g)))
}

fn info(s: &mut State, a: &Value) -> Result<String, String> {
    let b = load(s, a)?;
    let i = prisma::probe::probe(&b).ok_or("formato sconosciuto / unknown format")?;
    let mut x = Song::new(text(a, "path")?);
    x.read(&b);
    let t = prisma::audio::tags(&b);
    let mut o = format!("{} {}, {}", i.format, mmss(i.ms as u32), x.title);
    if i.w > 0 {
        o += &format!(", {}×{}", i.w, i.h);
    }
    if i.rate > 0 {
        o += &format!(", {} Hz, {} canali", i.rate, i.channels);
    }
    for (k, v) in [("artista", x.artist), ("album", x.album), ("genere", x.genre)] {
        if !v.is_empty() {
            o += &format!(", {k}: {v}");
        }
    }
    if let Some(c) = t.cover {
        o += &format!(", copertina {} byte", c.len());
    }
    Ok(o)
}

const PATH: &str = r#"{"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}"#;

/// Strumenti MCP di Musica.
pub fn tools() -> &'static [Tool] {
    &[
        Tool { name: "musica_open", desc: "Apre una libreria di Musica (file di testo) / Open a Musica library", schema: PATH, run: open },
        Tool { name: "musica_save", desc: "Salva la libreria / Save the library", schema: PATH, run: save },
        Tool { name: "musica_import", desc: "Aggiunge file audio o video alla libreria leggendo i tag (now: minuti dal 1/1/2026) / Import files", schema: r#"{"type":"object","properties":{"path":{"type":"string"},"paths":{"type":"array","items":{"type":"string"}},"now":{"type":"integer"}}}"#, run: import },
        Tool { name: "musica_list", desc: "Elenca brani, album, artisti, generi, compositori, video, aggiunti di recente o playlist; con 'name' il contenuto / List the library", schema: r#"{"type":"object","properties":{"view":{"type":"string","enum":["songs","albums","artists","genres","composers","videos","recent","playlists"]},"name":{"type":"string"}}}"#, run: list },
        Tool { name: "musica_search", desc: "Cerca per titolo, artista, album, genere, compositore / Search", schema: r#"{"type":"object","properties":{"query":{"type":"string"}},"required":["query"]}"#, run: search },
        Tool { name: "musica_edit", desc: "Modifica le informazioni di un brano, preferito e stelle / Edit song info, love, rating", schema: r#"{"type":"object","properties":{"path":{"type":"string"},"title":{"type":"string"},"artist":{"type":"string"},"album":{"type":"string"},"genre":{"type":"string"},"composer":{"type":"string"},"year":{"type":"integer"},"track":{"type":"integer"},"disc":{"type":"integer"},"stars":{"type":"integer"},"loved":{"type":"boolean"}},"required":["path"]}"#, run: edit },
        Tool { name: "musica_play", desc: "Suona un brano (path), un album, un artista, un genere o una playlist, anche in casuale / Play", schema: r#"{"type":"object","properties":{"path":{"type":"string"},"album":{"type":"string"},"artist":{"type":"string"},"genre":{"type":"string"},"playlist":{"type":"string"},"shuffle":{"type":"boolean"},"now":{"type":"integer"}}}"#, run: play },
        Tool { name: "musica_control", desc: "Comandi: play, pause, toggle, next, prev, seek (ms), stop / Transport", schema: r#"{"type":"object","properties":{"action":{"type":"string","enum":["play","pause","toggle","next","prev","seek","stop"]},"ms":{"type":"integer"}},"required":["action"]}"#, run: control },
        Tool { name: "musica_queue", desc: "Coda «Prossimi»: show, next (suona dopo), later (in fondo), remove, move, jump, clear / Up Next", schema: r#"{"type":"object","properties":{"action":{"type":"string","enum":["show","next","later","remove","move","jump","clear"]},"path":{"type":"string"},"index":{"type":"integer"},"to":{"type":"integer"}}}"#, run: queue },
        Tool { name: "musica_options", desc: "Casuale, ripeti (off/all/one), dissolvenza (s), senza pause, Sound Check, velocità (0.5-2), timer di spegnimento (min o a fine brano), ripetizione A-B / Playback options", schema: r#"{"type":"object","properties":{"shuffle":{"type":"boolean"},"repeat":{"type":"string","enum":["off","all","one"]},"crossfade":{"type":"integer"},"gapless":{"type":"boolean"},"sound_check":{"type":"boolean"},"speed":{"type":"number"},"sleep":{"type":"integer"},"sleep_end":{"type":"boolean"},"ab":{"type":"string","enum":["a","b","clear"]},"ms":{"type":"integer"}}}"#, run: options },
        Tool { name: "musica_eq", desc: "Equalizzatore a 10 bande (31 Hz-16 kHz, ±12 dB): acceso, preset, bande, preamplificazione / 10-band equalizer", schema: r#"{"type":"object","properties":{"on":{"type":"boolean"},"preset":{"type":"string"},"bands":{"type":"array","items":{"type":"number"}},"preamp":{"type":"number"}}}"#, run: eq },
        Tool { name: "musica_playlist", desc: "Playlist: create, rename, delete, add, remove, move / Manage playlists", schema: r#"{"type":"object","properties":{"action":{"type":"string","enum":["create","rename","delete","add","remove","move"]},"name":{"type":"string"},"new_name":{"type":"string"},"path":{"type":"string"},"paths":{"type":"array","items":{"type":"string"}},"index":{"type":"integer"},"to":{"type":"integer"}},"required":["action","name"]}"#, run: playlist },
        Tool { name: "musica_smart", desc: "Crea o cambia una playlist smart. Regole: genere=X, artista=X, testo=X, preferiti, video, audio, ascolti>=N, stelle>=N, aggiunti<=giorni, ascoltati<=giorni / Smart playlist", schema: r#"{"type":"object","properties":{"name":{"type":"string"},"rules":{"type":"array","items":{"type":"string"}},"match":{"type":"string","enum":["all","any"]},"order":{"type":"string","enum":["titolo","ascolti","recenti","aggiunti"]},"limit":{"type":"integer"}},"required":["name","rules"]}"#, run: smart },
        Tool { name: "musica_status", desc: "Cosa suona e con quali opzioni / Now playing and options", schema: r#"{"type":"object","properties":{}}"#, run: status },
        Tool { name: "musica_convert", desc: "Converte: audio in flac, wav, aiff; video in mkv, mp4, avi, ogg senza ricodificare / Convert", schema: r#"{"type":"object","properties":{"path":{"type":"string"},"format":{"type":"string","enum":["flac","wav","aiff","mkv","mp4","avi","ogg"]},"out":{"type":"string"}},"required":["path","format"]}"#, run: convert_tool },
        Tool { name: "musica_subtitles", desc: "Legge sottotitoli SRT o testi sincronizzati LRC; con 'ms' la riga in quel momento / Read SRT subtitles or LRC lyrics", schema: r#"{"type":"object","properties":{"path":{"type":"string"},"ms":{"type":"integer"}},"required":["path"]}"#, run: subtitles },
        Tool { name: "musica_loudness", desc: "Misura la loudness (LUFS) e il guadagno Sound Check / Measure loudness", schema: PATH, run: loud },
        Tool { name: "musica_info", desc: "Formato, durata, tag e copertina di un file / File info", schema: PATH, run: info },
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
    fn library_playlists_queue() {
        let mut s = State::default();
        s.load = |p| match p {
            "/a.wav" | "/b.wav" => Some(prisma::audio::encode(&prisma::Pcm { rate: 8000, channels: 1, data: alloc::vec![0; 8000] }, prisma::audio::Format::Wav).unwrap()),
            "/s.srt" => Some(b"1\n00:00:01,000 --> 00:00:02,000\nCiao\n".to_vec()),
            _ => None,
        };
        s.save = |_, _| true;
        call(&mut s, import, r#"{"paths":["/a.wav","/b.wav"],"now":10}"#).unwrap();
        assert!(call(&mut s, import, r#"{"path":"/x.wav"}"#).is_err());
        call(&mut s, edit, r#"{"path":"/a.wav","artist":"Io","album":"Primo","genre":"Jazz","loved":true}"#).unwrap();
        assert!(call(&mut s, list, r#"{"view":"albums"}"#).unwrap().contains("Primo"));
        assert!(call(&mut s, list, r#"{"view":"playlists","name":"Preferiti"}"#).is_err()); // State::default: niente smart di serie
        call(&mut s, smart, r#"{"name":"Amati","rules":["preferiti"]}"#).unwrap();
        assert!(call(&mut s, list, r#"{"view":"playlists","name":"Amati"}"#).unwrap().starts_with("/a.wav"));
        call(&mut s, playlist, r#"{"action":"create","name":"Sera","paths":["/b.wav","/a.wav"]}"#).unwrap();
        call(&mut s, playlist, r#"{"action":"move","name":"Sera","index":1,"to":0}"#).unwrap();
        assert_eq!(s.music.lib.playlists[0].songs[0], "/a.wav");
        call(&mut s, play, r#"{"playlist":"Sera"}"#).unwrap();
        assert_eq!(s.music.queue.current().map(String::as_str), Some("/a.wav"));
        call(&mut s, control, r#"{"action":"next"}"#).unwrap();
        assert_eq!(s.music.lib.songs[1].plays, 1);
        call(&mut s, queue, r#"{"action":"later","path":"/a.wav"}"#).unwrap();
        assert!(call(&mut s, queue, r#"{"action":"later","path":"/zz"}"#).is_err());
        call(&mut s, options, r#"{"repeat":"one","crossfade":5,"speed":1.5,"ab":"a","ms":100}"#).unwrap();
        assert!(call(&mut s, eq, r#"{"preset":"Rock"}"#).unwrap().starts_with("acceso (Rock)"));
        assert!(call(&mut s, eq, r#"{"preset":"Boh"}"#).is_err());
        assert!(call(&mut s, status, "{}").unwrap().contains("dissolvenza 5 s"));
        assert_eq!(call(&mut s, subtitles, r#"{"path":"/s.srt","ms":1500}"#).unwrap(), "Ciao");
        assert!(call(&mut s, convert_tool, r#"{"path":"/a.wav","format":"flac"}"#).unwrap().starts_with("/a.flac"));
        assert!(call(&mut s, loud, r#"{"path":"/a.wav"}"#).unwrap().contains("LUFS"));
        assert!(call(&mut s, save, r#"{"path":"/l.musica"}"#).is_ok());
    }
}
