//! Strumenti MCP di Kairos: tutto quel che si fa dall'app, sulla libreria in memoria
//! (`kairos_open` / `kairos_save` la leggono e la scrivono come file di testo).
use super::*;
use crate::json::Value;
use crate::mcp::{field, int, text, State, Tool};
use alloc::vec;
use prisma::image::{self, Format};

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

/// "Adesso" per le eliminazioni: `now` (AAAAMMGGhhmm) o la data più recente della libreria.
fn now(s: &State, a: &Value) -> u64 {
    int(a, "now").map(|n| n as u64).unwrap_or_else(|| s.library.photos.iter().map(|p| p.date.max(p.import)).max().unwrap_or(stamp(2026, 1, 1, 0, 0)))
}

fn line(p: &Photo) -> String {
    let mut s = format!("{}\t{}", p.path, if p.date > 0 { fmt_day(p.date) } else { "senza data".into() });
    if p.stars > 0 {
        s.push_str(&format!("\t{}", "★".repeat(p.stars as usize)));
    }
    for (on, t) in [(p.fav, "♥"), (p.video, "video"), (p.hidden, "nascosta"), (p.deleted > 0, "eliminata")] {
        if on {
            s.push_str(&format!("\t{t}"));
        }
    }
    if !p.place.is_empty() {
        s.push_str(&format!("\t{}", p.place));
    }
    s.push('\n');
    s
}

fn lines(s: &State, v: &[usize]) -> String {
    if v.is_empty() {
        return "nessuna foto / no photos".into();
    }
    v.iter().map(|&i| line(&s.library.photos[i])).collect()
}

fn open(s: &mut State, a: &Value) -> Result<String, String> {
    let path = text(a, "path")?;
    let b = (s.load)(path).ok_or("file illeggibile / cannot read file")?;
    s.library = Library::from_text(core::str::from_utf8(&b).map_err(|_| "non è testo / not text")?)?;
    Ok(format!("{} foto, {} album, {} album smart", s.library.photos.len(), s.library.albums.len(), s.library.smart.len()))
}

fn save(s: &mut State, a: &Value) -> Result<String, String> {
    let path = text(a, "path")?;
    let t = s.library.to_text();
    (s.save)(path, t.as_bytes()).then(|| format!("{path}: {} byte", t.len())).ok_or_else(|| format!("scrittura fallita / cannot write {path}"))
}

/// Importa: data, luogo e fotocamera dall'EXIF, video dal contenitore.
fn add(s: &mut State, a: &Value) -> Result<String, String> {
    let path = field(text(a, "path")?, "")?;
    let mut p = Photo::new(path);
    p.import = now(s, a);
    let mut info = String::new();
    if let Some(b) = (s.load)(path) {
        if let Some(i) = prisma::probe::probe(&b) {
            p.video = i.kind == prisma::probe::Kind::Video;
            info = format!(" ({}×{} {})", i.w, i.h, i.format);
        }
        p.read_exif(&b);
    }
    if let Some(d) = int(a, "date") {
        p.date = d as u64;
    }
    if p.date == 0 {
        p.date = p.import;
    }
    let i = s.library.add(p);
    Ok(format!("aggiunta / added{info}\n{}", line(&s.library.photos[i])))
}

/// Elenca una sezione: libreria, preferite, video, nascoste, eliminate, importazioni,
/// album, smart, luogo, persona (gli ultimi quattro con `name`).
fn list(s: &mut State, a: &Value) -> Result<String, String> {
    let l = &s.library;
    let name = a.get("name").str().unwrap_or("");
    let mut v = match a.get("view").str().unwrap_or("libreria") {
        "libreria" | "library" => l.matching(|_| true),
        "preferite" | "favorites" => l.matching(|p| p.fav),
        "video" | "videos" => l.matching(|p| p.video),
        "nascoste" | "hidden" => (0..l.photos.len()).filter(|&i| l.photos[i].hidden && l.photos[i].deleted == 0).collect(),
        "eliminate" | "deleted" => (0..l.photos.len()).filter(|&i| l.photos[i].deleted > 0).collect(),
        "importazioni" | "imports" => {
            let mut v = l.matching(|_| true);
            v.sort_by_key(|&i| core::cmp::Reverse(l.photos[i].import));
            v
        }
        "album" => l.album_items(l.albums.iter().find(|x| x.name == name).ok_or_else(|| format!("album assente / no such album: {name}"))?),
        "smart" => l.smart_items(l.smart.iter().find(|x| x.name == name).ok_or_else(|| format!("album smart assente / no such smart album: {name}"))?),
        "luogo" | "place" => l.matching(|p| p.place.eq_ignore_ascii_case(name)),
        "persona" | "person" => l.matching(|p| p.people.iter().any(|x| x.eq_ignore_ascii_case(name))),
        x => return Err(format!("vista sconosciuta / unknown view: {x}")),
    };
    let min = int(a, "stars").unwrap_or(0);
    v.retain(|&i| l.photos[i].stars as i64 >= min);
    if let Some(n) = int(a, "limit") {
        v.truncate(n.max(0) as usize);
    }
    Ok(lines(s, &v))
}

fn search(s: &mut State, a: &Value) -> Result<String, String> {
    let q = text(a, "query")?;
    let sug: String = s.library.suggest(q).iter().map(|(c, t, n)| format!("{c}: {t} ({n})\n")).collect();
    Ok(format!("{sug}{}", lines(s, &s.library.search(q))))
}

/// Tutti i metadati, più l'EXIF e l'istogramma del file se leggibile.
fn info(s: &mut State, a: &Value) -> Result<String, String> {
    let path = text(a, "path")?;
    let p = s.library.find(path)?.clone();
    let mut o = String::from(p.to_line().trim_end());
    o = o.replace('\t', "\n");
    if let Some(b) = (s.load)(path) {
        if let Some(e) = prisma::image::jpeg::exif(&b) {
            let r = |x: Option<(u32, u32)>| x.filter(|v| v.1 > 0).map(|(a, b)| a as f32 / b as f32);
            o.push_str(&format!("\nexif: {} {} f/{:.1} {:.4}s ISO {} {:.0}mm", e.make, e.model, r(e.fnumber).unwrap_or(0.0), r(e.exposure).unwrap_or(0.0), e.iso.unwrap_or(0), r(e.focal).unwrap_or(0.0)));
        }
        if let Ok(img) = image::decode(&b) {
            let h = image::ops::histogram(&img);
            let pc = |f| image::ops::Histogram::percentile(&h.luma, f);
            o.push_str(&format!("\n{}×{}, luminanza 1%/50%/99%: {}/{}/{}", img.w, img.h, pc(0.01), pc(0.5), pc(0.99)));
        }
    }
    Ok(o)
}

fn edit(s: &mut State, a: &Value) -> Result<String, String> {
    let p = s.library.find(text(a, "path")?)?;
    if flag(a, "reset") == Some(true) {
        p.reset();
    }
    if let Some(n) = int(a, "stars") {
        p.stars = n.clamp(0, 5) as u8;
    }
    if let Some(n) = int(a, "exposure") {
        p.exposure = n.clamp(-200, 200) as i32;
    }
    if let Some(n) = int(a, "saturation") {
        p.saturation = n.clamp(-100, 100) as i32;
    }
    if let Some(n) = int(a, "warmth") {
        p.warmth = n.clamp(-100, 100) as i32;
    }
    if let Some(n) = int(a, "rotate") {
        p.turns = ((p.turns as i64 + n / 90).rem_euclid(4)) as u8;
    }
    if let Some(n) = int(a, "date") {
        p.date = n as u64;
    }
    let pick = |k: &str, names: &[&str]| -> Result<Option<u8>, String> {
        let Some(v) = a.get(k).str() else { return Ok(None) };
        names.iter().position(|n| n.eq_ignore_ascii_case(v)).map(|i| Some(i as u8)).ok_or_else(|| format!("{k} sconosciuto / unknown {k}: {v}"))
    };
    if let Some(i) = pick("crop", &CROPS.map(|c| c.0))? {
        p.crop = i;
    }
    if let Some(i) = pick("filter", &FILTERS)? {
        p.look = i;
    }
    for (k, f) in [("auto", &mut p.auto), ("fav", &mut p.fav), ("hidden", &mut p.hidden)] {
        if let Some(b) = flag(a, k) {
            *f = b;
        }
    }
    if let Some(t) = a.get("caption").str() {
        p.caption = clean(t, "");
    }
    if let Some(t) = a.get("place").str() {
        p.place = clean(t, "");
        p.gps = place_gps(&p.place);
    }
    for (add, del, l) in [("tag", "untag", &mut p.tags), ("person", "unperson", &mut p.people)] {
        for t in strs(a, add) {
            let t = clean(&t, ",");
            if !t.is_empty() && !l.contains(&t) {
                l.push(t);
            }
        }
        let gone = strs(a, del);
        l.retain(|x| !gone.contains(x));
    }
    Ok(p.to_line().replace('\t', "  "))
}

fn delete(s: &mut State, a: &Value) -> Result<String, String> {
    let t = now(s, a);
    let p = s.library.find(text(a, "path")?)?;
    p.deleted = t;
    Ok(format!("in Eliminati di recente per {KEEP_DAYS} giorni / moved to Recently Deleted: {}", p.path))
}

fn restore(s: &mut State, a: &Value) -> Result<String, String> {
    let p = s.library.find(text(a, "path")?)?;
    p.deleted = 0;
    Ok(format!("ripristinata / restored {}", p.path))
}

/// Svuota «Eliminati di recente» (o toglie una foto sola, `path`): i file restano.
fn purge(s: &mut State, a: &Value) -> Result<String, String> {
    let one = a.get("path").str();
    let gone = s.library.purge(|p| one.map_or(p.deleted > 0, |x| p.path == x));
    Ok(format!("tolte / removed {}", gone.len()))
}

fn album(s: &mut State, a: &Value) -> Result<String, String> {
    let name = field(text(a, "name")?, "")?;
    let l = &mut s.library;
    if flag(a, "delete") == Some(true) {
        l.album(name)?;
        l.albums.retain(|x| x.name != name);
        return Ok(format!("album eliminato / deleted {name}"));
    }
    if l.album(name).is_err() {
        l.albums.push(Album { name: name.into(), photos: Vec::new() });
    }
    let add: Vec<String> = strs(a, "add").into_iter().filter(|p| l.index(p).is_some()).collect();
    let del = strs(a, "remove");
    let al = l.album(name)?;
    for p in add {
        if !al.photos.contains(&p) {
            al.photos.push(p);
        }
    }
    al.photos.retain(|p| !del.contains(p));
    if let Some(n) = a.get("rename").str() {
        al.name = clean(n, "");
    }
    let al = al.clone();
    Ok(format!("{}: {} foto\n{}", al.name, al.photos.len(), lines(s, &s.library.album_items(&al))))
}

fn smart(s: &mut State, a: &Value) -> Result<String, String> {
    let name = field(text(a, "name")?, "")?;
    let l = &mut s.library;
    if flag(a, "delete") == Some(true) {
        l.smart.retain(|x| x.name != name);
        return Ok(format!("album smart eliminato / deleted {name}"));
    }
    let rules: Vec<String> = strs(a, "rules").iter().map(|r| clean(r, "")).collect();
    let probe = Photo::default();
    if let Some(r) = rules.iter().find(|r| rule(&probe, r).is_none()) {
        return Err(format!("regola non valida / bad rule: {r}"));
    }
    let sm = Smart { name: name.into(), any: flag(a, "any").unwrap_or(false), rules };
    match l.smart.iter_mut().find(|x| x.name == name) {
        Some(x) => *x = sm.clone(),
        None => l.smart.push(sm.clone()),
    }
    Ok(format!("{}: {}\n{}", sm.name, sm.rules.join(if sm.any { " o " } else { " e " }), lines(s, &s.library.smart_items(&sm))))
}

fn memory_style(s: &mut State, a: &Value) -> Result<String, String> {
    let title = text(a, "title")?;
    let l = &mut s.library;
    if !l.memories().iter().any(|m| m.title == title) {
        return Err(format!("ricordo sconosciuto / unknown memory: {title}"));
    }
    let mut st = l.style(title);
    if let Some(t) = a.get("transition").str() {
        st.fx = TRANSITIONS.iter().position(|x| x.eq_ignore_ascii_case(t)).ok_or_else(|| format!("transizioni: {} / transitions", TRANSITIONS.join(", ")))? as u8;
    }
    if let Some(m) = a.get("music").str() {
        st.song = match m {
            "tema" | "theme" => String::new(),
            "nessuna" | "none" => "-".into(),
            p => p.into(),
        };
    }
    l.set_style(title, st.clone());
    Ok(format!("{title}: {} · {}", TRANSITIONS[st.fx as usize], match st.song.as_str() { "" => "Tema di Kairos", "-" => "senza musica", p => p }))
}

fn memories(s: &mut State, _: &Value) -> Result<String, String> {
    let m = s.library.memories();
    Ok(if m.is_empty() { "nessun ricordo / no memories".into() } else { m.iter().map(|m| format!("{} — {} ({} foto)\n", m.title, m.sub, m.items.len())).collect() })
}

fn places(s: &mut State, _: &Value) -> Result<String, String> {
    let v = s.library.places();
    Ok(if v.is_empty() { "nessun luogo / no places".into() } else { v.iter().map(|p| format!("{}\t{} foto{}\n", p.name, p.items.len(), p.gps.map_or(String::new(), |(a, b)| format!("\t{:.4},{:.4}", a as f32 / 1e6, b as f32 / 1e6)))).collect() })
}

fn people(s: &mut State, _: &Value) -> Result<String, String> {
    let v = s.library.people();
    Ok(if v.is_empty() { "nessuna persona / no people".into() } else { v.iter().map(|(n, i)| format!("{n}\t{} foto\n", i.len())).collect() })
}

/// Formato d'uscita dall'estensione.
pub fn format_of(out: &str) -> Option<Format> {
    let ext = out.rsplit_once('.')?.1.to_ascii_lowercase();
    Some(match ext.as_str() {
        "jpg" | "jpeg" => Format::Jpeg,
        "png" => Format::Png,
        "gif" => Format::Gif,
        "bmp" => Format::Bmp,
        "qoi" => Format::Qoi,
        "tga" => Format::Tga,
        "ppm" => Format::Ppm,
        _ => return None,
    })
}

/// Sviluppa e codifica: lato lungo massimo `max` (0 = originale).
pub fn render(p: &Photo, img: &Image, f: Format, quality: u8, max: u32) -> Result<Vec<u8>, String> {
    let mut img = p.develop(img);
    let long = img.w.max(img.h);
    if max > 0 && long > max {
        img = image::ops::resize(&img, (img.w * max / long).max(1), (img.h * max / long).max(1), image::ops::Filter::Lanczos3);
    }
    image::encode(&img, f, quality).map_err(|e| format!("{e:?}"))
}

fn export(s: &mut State, a: &Value) -> Result<String, String> {
    let (path, out) = (text(a, "path")?, text(a, "out")?);
    let p = s.library.find(path)?.clone();
    let f = format_of(out).ok_or("formato d'uscita: jpg, png, gif, bmp, qoi, tga, ppm / unsupported output format")?;
    let b = (s.load)(path).ok_or("file illeggibile / cannot read file")?;
    let img = image::decode(&b).map_err(|e| format!("{e:?}"))?;
    let q = int(a, "quality").unwrap_or(90).clamp(1, 100) as u8;
    let b = render(&p, &img, f, q, int(a, "max").unwrap_or(0).max(0) as u32)?;
    if !(s.save)(out, &b) {
        return Err(format!("scrittura fallita / cannot write {out}"));
    }
    Ok(format!("{out}: {} byte", b.len()))
}

fn remove(s: &mut State, a: &Value) -> Result<String, String> {
    let path = text(a, "path")?;
    s.library.find(path)?;
    s.library.purge(|p| p.path == path);
    Ok(format!("tolta / removed {path}"))
}

/// Strumenti MCP di questa app.
pub fn tools() -> &'static [Tool] {
    &[
        Tool { name: "kairos_open", desc: "Apre una libreria salvata (file di testo) / Load a library file", schema: r#"{"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}"#, run: open },
        Tool { name: "kairos_save", desc: "Salva la libreria in un file di testo / Save the library", schema: r#"{"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}"#, run: save },
        Tool { name: "kairos_add", desc: "Importa una foto o un video: data, luogo e fotocamera dall'EXIF / Import a photo or video", schema: r#"{"type":"object","properties":{"path":{"type":"string"},"date":{"type":"integer","description":"AAAAMMGGhhmm se manca l'EXIF"},"now":{"type":"integer"}},"required":["path"]}"#, run: add },
        Tool { name: "kairos_list", desc: "Elenca una sezione: libreria, preferite, video, nascoste, eliminate, importazioni, album, smart, luogo, persona / List a section", schema: r#"{"type":"object","properties":{"view":{"type":"string"},"name":{"type":"string"},"stars":{"type":"integer"},"limit":{"type":"integer"}}}"#, run: list },
        Tool { name: "kairos_search", desc: "Cerca per nome, data, luogo, parola chiave, persona, fotocamera, con suggerimenti / Search", schema: r#"{"type":"object","properties":{"query":{"type":"string"}},"required":["query"]}"#, run: search },
        Tool { name: "kairos_info", desc: "Metadati, EXIF e istogramma di una foto / Photo details", schema: r#"{"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}"#, run: info },
        Tool {
            name: "kairos_edit",
            desc: "Stelle, preferita, nascosta, didascalia, luogo, data, parole chiave, persone e ritocchi veloci (esposizione, saturazione, calore, rotazione, ritaglio, filtro, auto) / Rate, tag, caption and quick-edit",
            schema: r#"{"type":"object","properties":{"path":{"type":"string"},"stars":{"type":"integer"},"fav":{"type":"boolean"},"hidden":{"type":"boolean"},"caption":{"type":"string"},"place":{"type":"string"},"date":{"type":"integer"},"tag":{"type":"array","items":{"type":"string"}},"untag":{"type":"array","items":{"type":"string"}},"person":{"type":"array","items":{"type":"string"}},"unperson":{"type":"array","items":{"type":"string"}},"exposure":{"type":"integer","description":"centesimi di stop, -200..200"},"saturation":{"type":"integer"},"warmth":{"type":"integer"},"rotate":{"type":"integer","description":"gradi, multipli di 90"},"crop":{"type":"string","enum":["Originale","Quadrato","4:3","3:2","16:9","4:5"]},"filter":{"type":"string","description":"un preset di Lumen (lumen_params) o Originale"},"auto":{"type":"boolean"},"reset":{"type":"boolean"}},"required":["path"]}"#,
            run: edit,
        },
        Tool { name: "kairos_delete", desc: "Sposta in Eliminati di recente (30 giorni) / Move to Recently Deleted", schema: r#"{"type":"object","properties":{"path":{"type":"string"},"now":{"type":"integer"}},"required":["path"]}"#, run: delete },
        Tool { name: "kairos_restore", desc: "Ripristina da Eliminati di recente / Restore", schema: r#"{"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}"#, run: restore },
        Tool { name: "kairos_purge", desc: "Svuota Eliminati di recente, o toglie una foto (i file restano) / Empty Recently Deleted", schema: r#"{"type":"object","properties":{"path":{"type":"string"}}}"#, run: purge },
        Tool { name: "kairos_album", desc: "Crea, riempie, svuota, rinomina o elimina un album / Manage an album", schema: r#"{"type":"object","properties":{"name":{"type":"string"},"add":{"type":"array","items":{"type":"string"}},"remove":{"type":"array","items":{"type":"string"}},"rename":{"type":"string"},"delete":{"type":"boolean"}},"required":["name"]}"#, run: album },
        Tool {
            name: "kairos_smart",
            desc: "Crea o cambia un album smart a regole (stelle>=4, anno=2026, mese=8, luogo~cortina, persona=Anna, parola=mare, fotocamera~fuji, testo~rifugio, preferita, video, foto, ritoccata, didascalia) / Smart album",
            schema: r#"{"type":"object","properties":{"name":{"type":"string"},"rules":{"type":"array","items":{"type":"string"}},"any":{"type":"boolean"},"delete":{"type":"boolean"}},"required":["name"]}"#,
            run: smart,
        },
        Tool { name: "kairos_memories", desc: "Ricordi generati per luogo, persona, mese e preferite / Generated memories", schema: r#"{"type":"object","properties":{}}"#, run: memories },
        Tool { name: "kairos_memory_style", desc: "Film di un ricordo: transition (Ken Burns, Dissolvenza, Scorrimento, Zoom) e music (tema, nessuna o percorso di un brano) / Memory movie style", schema: r#"{"type":"object","properties":{"title":{"type":"string"},"transition":{"type":"string"},"music":{"type":"string"}},"required":["title"]}"#, run: memory_style },
        Tool { name: "kairos_places", desc: "Luoghi con foto e coordinate / Places", schema: r#"{"type":"object","properties":{}}"#, run: places },
        Tool { name: "kairos_people", desc: "Persone e animali con foto / People and pets", schema: r#"{"type":"object","properties":{}}"#, run: people },
        Tool { name: "kairos_export", desc: "Esporta con i ritocchi (jpg, png, gif, bmp, qoi, tga, ppm), lato lungo massimo opzionale / Export the edited photo", schema: r#"{"type":"object","properties":{"path":{"type":"string"},"out":{"type":"string"},"quality":{"type":"integer"},"max":{"type":"integer"}},"required":["path","out"]}"#, run: export },
        Tool { name: "kairos_remove", desc: "Toglie subito una foto dalla libreria (il file resta) / Remove from library", schema: r#"{"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}"#, run: remove },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::parse;

    fn call(s: &mut State, name: &str, a: &str) -> Result<String, String> {
        (tools().iter().find(|t| t.name == name).unwrap().run)(s, &parse(a).unwrap())
    }

    #[test]
    fn every_tool_end_to_end() {
        let mut s = State::default();
        s.load = |p| match p {
            "/f/exif.jpg" => Some(include_bytes!("../../../prisma/tests/data/exif.jpg").to_vec()),
            "/f/a.png" => image::encode(&Image::new(6, 4), Format::Png, 90).ok(),
            _ => None,
        };
        s.save = |p, b| p.starts_with("/out/") && !b.is_empty();
        assert!(call(&mut s, "kairos_add", r#"{"path":"/f/exif.jpg"}"#).unwrap().contains("6 maggio 2024"));
        call(&mut s, "kairos_add", r#"{"path":"/f/a.png","date":202610121030}"#).unwrap();
        let e = call(&mut s, "kairos_edit", r#"{"path":"/f/a.png","stars":4,"fav":true,"caption":"Rifugio\tall'alba","place":"Cortina d'Ampezzo","tag":["neve","sci"],"person":"Anna","filter":"B&N Noir","crop":"Quadrato","rotate":90}"#).unwrap();
        assert!(e.contains("didascalia=Rifugio all'alba") && e.contains("filtro=B&N Noir") && e.contains("persone=Anna"), "{e}");
        assert!(call(&mut s, "kairos_edit", r#"{"path":"/f/a.png","filter":"Lomo"}"#).is_err());
        call(&mut s, "kairos_edit", r#"{"path":"/f/a.png","untag":["sci"]}"#).unwrap();
        assert_eq!(s.library.photos[1].tags, vec![String::from("neve")]);
        assert!(call(&mut s, "kairos_list", r#"{"view":"preferite"}"#).unwrap().contains("a.png"));
        assert!(call(&mut s, "kairos_list", r#"{"view":"luogo","name":"cortina d'ampezzo"}"#).unwrap().contains("a.png"));
        assert!(call(&mut s, "kairos_search", r#"{"query":"cort"}"#).unwrap().starts_with("Luoghi: Cortina d'Ampezzo (1)"));
        assert!(call(&mut s, "kairos_info", r#"{"path":"/f/exif.jpg"}"#).unwrap().contains("ISO 400"));
        call(&mut s, "kairos_album", r#"{"name":"Neve","add":["/f/a.png","/nope"]}"#).unwrap();
        assert_eq!(s.library.albums[0].photos.len(), 1);
        call(&mut s, "kairos_album", r#"{"name":"Neve","rename":"Inverno"}"#).unwrap();
        assert!(call(&mut s, "kairos_smart", r#"{"name":"Belle","rules":["stelle>=4"]}"#).unwrap().contains("a.png"));
        assert!(call(&mut s, "kairos_smart", r#"{"name":"X","rules":["colore=blu"]}"#).is_err());
        assert!(call(&mut s, "kairos_people", "{}").unwrap().starts_with("Anna"));
        assert!(call(&mut s, "kairos_places", "{}").unwrap().contains("Cortina"));
        call(&mut s, "kairos_memories", "{}").unwrap();
        assert!(call(&mut s, "kairos_memory_style", r#"{"title":"Boh"}"#).is_err());
        assert!(call(&mut s, "kairos_export", r#"{"path":"/f/a.png","out":"/out/a.jpg","max":2}"#).unwrap().contains("byte"));
        assert!(call(&mut s, "kairos_export", r#"{"path":"/f/a.png","out":"/out/a.webp"}"#).is_err());
        call(&mut s, "kairos_delete", r#"{"path":"/f/a.png"}"#).unwrap();
        assert!(call(&mut s, "kairos_list", "{}").unwrap().contains("exif.jpg") && !call(&mut s, "kairos_list", "{}").unwrap().contains("a.png"));
        call(&mut s, "kairos_restore", r#"{"path":"/f/a.png"}"#).unwrap();
        call(&mut s, "kairos_delete", r#"{"path":"/f/exif.jpg"}"#).unwrap();
        assert!(call(&mut s, "kairos_purge", "{}").unwrap().contains('1'));
        assert!(call(&mut s, "kairos_save", r#"{"path":"/out/lib.txt"}"#).is_ok());
        call(&mut s, "kairos_remove", r#"{"path":"/f/a.png"}"#).unwrap();
        assert!(s.library.photos.is_empty() && s.library.albums[0].photos.is_empty());
        assert!(call(&mut s, "kairos_open", r#"{"path":"/f/x.txt"}"#).is_err());
    }
}
