//! Strumenti MCP di Lumen: tutto quello che si fa nell'app, sul documento accanto alla
//! foto (`sidecar`). Ogni modifica è un passo della cronologia della versione attiva.
use super::*;
use crate::json::Value;
use crate::mcp::{int, text, State, Tool};

fn doc(s: &State, photo: &str) -> Result<Doc, String> {
    match (s.load)(&sidecar(photo)) {
        Some(b) => Doc::from_text(core::str::from_utf8(&b).map_err(|_| String::from("documento non UTF-8 / not UTF-8"))?),
        None => Ok(Doc::new(photo)),
    }
}

/// Carica il documento della foto `photo`, applica `f` e lo salva.
fn edit(s: &mut State, a: &Value, f: impl FnOnce(&State, &mut Doc) -> Result<String, String>) -> Result<String, String> {
    let photo = text(a, "photo")?;
    let mut d = doc(s, photo)?;
    let msg = f(s, &mut d)?;
    if !(s.save)(&sidecar(photo), d.to_text().as_bytes()) {
        return Err(format!("scrittura fallita / cannot write {}", sidecar(photo)));
    }
    Ok(msg)
}

/// Modifica la ricetta attiva come un passo `label`.
fn step(s: &mut State, a: &Value, label: &str, f: impl FnOnce(&State, &mut Recipe) -> Result<(), String>) -> Result<String, String> {
    edit(s, a, |s, d| {
        let mut r = d.recipe().clone();
        f(s, &mut r)?;
        d.version_mut().commit(label, r);
        Ok(summary(d))
    })
}

fn summary(d: &Doc) -> String {
    let v = d.version();
    let t = d.recipe().to_text();
    format!("{} — versione «{}» ({}/{}), passo {}/{}\n{}", d.photo, v.name, d.cur + 1, d.versions.len(), v.at + 1, v.steps.len(), if t.is_empty() { "(nessuna regolazione / no adjustments)\n".into() } else { t })
}

fn original(s: &State, photo: &str) -> Result<Image, String> {
    let b = (s.load)(photo).ok_or_else(|| format!("file illeggibile / cannot read {photo}"))?;
    image::decode(&b).map_err(|e| format!("immagine non valida / bad image: {e:?}"))
}

fn params(_: &mut State, _: &Value) -> Result<String, String> {
    let mut o = String::from("Regolazioni (chiave min..max, neutro):\n");
    for (k, label, r) in SECTIONS.iter() {
        o += &format!("[{k}] {label}\n");
        for p in &PARAMS[r.clone()] {
            o += &format!("  {} {}..{} ({})\n", p.key, p.min, p.max, p.def);
        }
    }
    o += &format!("Colore: tinte {}\nCurve: {}\nProporzioni: {}\nPreset: {}\n", HUES.join(", "), CURVES.join(", "), ASPECTS.map(|a| a.0).join(", "), PRESETS.map(|p| p.1).join(", "));
    Ok(o)
}

fn get(s: &mut State, a: &Value) -> Result<String, String> {
    let d = doc(s, text(a, "photo")?)?;
    let mut o = summary(&d);
    for (i, v) in d.versions.iter().enumerate() {
        o += &format!("{} versione {}: {}\n", if i == d.cur { "*" } else { " " }, i + 1, v.name);
    }
    Ok(o)
}

fn set(s: &mut State, a: &Value) -> Result<String, String> {
    let Value::Obj(kv) = a.get("settings").clone() else { return Err("manca 'settings' (oggetto chiave→numero) / missing settings".into()) };
    let label = match kv.as_slice() {
        [(k, _)] => PARAMS.iter().find(|p| p.key == k).map_or("Regolazioni", |p| p.label),
        _ => "Regolazioni",
    };
    step(s, a, label, |_, r| {
        for (k, v) in &kv {
            let i = PARAMS.iter().position(|p| p.key == k).ok_or_else(|| format!("regolazione sconosciuta / unknown key: {k}"))?;
            r.set(i, v.num().ok_or_else(|| format!("{k}: serve un numero / number expected"))? as i32);
        }
        Ok(())
    })
}

fn color(s: &mut State, a: &Value) -> Result<String, String> {
    let h = text(a, "color")?;
    let i = HUES.iter().position(|x| *x == h).ok_or_else(|| format!("tinta sconosciuta / unknown color: {h} ({})", HUES.join(", ")))?;
    step(s, a, "Colore", |_, r| {
        for (k, key) in ["hue", "saturation", "luminance"].iter().enumerate() {
            if let Some(v) = int(a, key) {
                r.hsl[i][k] = v.clamp(-100, 100) as i32;
            }
        }
        Ok(())
    })
}

fn curve(s: &mut State, a: &Value) -> Result<String, String> {
    let ch = a.get("channel").str().unwrap_or("rgb");
    let i = ["rgb", "rosso", "verde", "blu"].iter().position(|c| *c == ch).ok_or("canale: rgb, rosso, verde, blu / bad channel")?;
    let pts = text(a, "points")?;
    step(s, a, "Curva tonale", |_, r| {
        r.curves[i] = if pts.trim().is_empty() { Vec::new() } else { parse_points(pts).ok_or("punti: \"0,0 128,140 255,255\" / bad points")? };
        Ok(())
    })
}

fn crop(s: &mut State, a: &Value) -> Result<String, String> {
    step(s, a, "Ritaglio", |s, r| {
        if let Some(q) = int(a, "rotate") {
            r.v[ROTATE] = (r.v[ROTATE] as i64 + q / 90).rem_euclid(4) as i32;
        }
        match a.get("flip").str() {
            Some("h") => r.v[FLIP_H] ^= 1,
            Some("v") => r.v[FLIP_V] ^= 1,
            Some(f) => return Err(format!("flip: h o v / bad flip {f}")),
            None => {}
        }
        if let Some(d) = a.get("straighten").num() {
            r.set(STRAIGHTEN, (d * 10.0) as i32);
        }
        if let Some(name) = a.get("aspect").str() {
            let k = ASPECTS.iter().position(|x| x.0.eq_ignore_ascii_case(name)).ok_or_else(|| format!("proporzioni sconosciute / unknown aspect: {name}"))?;
            let img = original(s, text(a, "photo")?)?;
            let (w, h) = r.oriented(img.w, img.h);
            r.set_aspect(k, w, h);
        }
        for (k, key) in ["x", "y", "w", "h"].iter().enumerate() {
            if let Some(v) = a.get(key).num() {
                r.set(CROP + k, (v * 10000.0) as i32);
            }
        }
        Ok(())
    })
}

fn apply_preset(s: &mut State, a: &Value) -> Result<String, String> {
    let name = text(a, "name")?;
    let t = preset(name).ok_or_else(|| format!("preset sconosciuto / unknown preset: {name}"))?;
    step(s, a, &format!("Preset {name}"), |_, r| {
        r.apply_preset(t);
        Ok(())
    })
}

fn auto_tool(s: &mut State, a: &Value) -> Result<String, String> {
    step(s, a, "Auto", |s, r| {
        let img = original(s, text(a, "photo")?)?;
        auto(&geometry(&img, r), r);
        Ok(())
    })
}

fn eyedropper(s: &mut State, a: &Value) -> Result<String, String> {
    step(s, a, "Bilanciamento del bianco", |s, r| {
        let img = original(s, text(a, "photo")?)?;
        let k = |key: &str, n: u32| a.get(key).num().map(|v| ((v.clamp(0.0, 1.0) * n as f64) as u32).min(n - 1)).ok_or_else(|| format!("manca '{key}' (0..1) / missing {key}"));
        let (x, y) = (k("x", img.w)?, k("y", img.h)?);
        (r.v[TEMP], r.v[TINT]) = white_balance(img.px[(y * img.w + x) as usize]);
        Ok(())
    })
}

fn reset(s: &mut State, a: &Value) -> Result<String, String> {
    let sec = a.get("section").str().unwrap_or("tutto");
    step(s, a, "Ripristina", |_, r| r.reset(sec))
}

fn history(s: &mut State, a: &Value) -> Result<String, String> {
    let act = a.get("action").str().unwrap_or("list");
    edit(s, a, |_, d| {
        let v = d.version_mut();
        match act {
            "list" => {}
            "undo" => _ = v.undo() || return Err("niente da annullare / nothing to undo".into()),
            "redo" => _ = v.redo() || return Err("niente da ripetere / nothing to redo".into()),
            "goto" => v.at = (int(a, "step").ok_or("manca 'step' / missing step")? as usize).clamp(1, v.steps.len()) - 1,
            _ => return Err(format!("azione sconosciuta / unknown action: {act}")),
        }
        let l: String = v.steps.iter().enumerate().map(|(i, s)| format!("{} {}. {}\n", if i == v.at { "*" } else { " " }, i + 1, s.0)).collect();
        Ok(l + &summary(d))
    })
}

fn snapshot(s: &mut State, a: &Value) -> Result<String, String> {
    let act = a.get("action").str().unwrap_or("list");
    edit(s, a, |_, d| {
        let name = a.get("name").str();
        let v = d.version_mut();
        let find = |v: &Version| name.and_then(|n| v.snaps.iter().position(|s| s.0 == n)).ok_or(String::from("istantanea sconosciuta / unknown snapshot"));
        match act {
            "list" => {}
            "save" => {
                let n = name.map_or_else(|| format!("Istantanea {}", v.snaps.len() + 1), String::from);
                let r = v.recipe().clone();
                v.snaps.push((n, r));
            }
            "restore" => {
                let i = find(v)?;
                let (n, r) = v.snaps[i].clone();
                v.commit(&format!("Istantanea {n}"), r);
            }
            "delete" => {
                let i = find(v)?;
                v.snaps.remove(i);
            }
            _ => return Err(format!("azione sconosciuta / unknown action: {act}")),
        }
        Ok(v.snaps.iter().map(|s| format!("{}\n", s.0)).collect::<String>() + &summary(d))
    })
}

fn version(s: &mut State, a: &Value) -> Result<String, String> {
    let act = a.get("action").str().unwrap_or("list");
    edit(s, a, |_, d| {
        let idx = int(a, "index").map(|i| i as usize).filter(|&i| i >= 1 && i <= d.versions.len()).map(|i| i - 1);
        let need = || idx.ok_or(String::from("manca 'index' valido (da 1) / missing index"));
        match act {
            "list" => {}
            "duplicate" => {
                let n = a.get("name").str().map_or_else(|| d.free_name(), String::from);
                d.duplicate(&n);
            }
            "new" => {
                let n = a.get("name").str().map_or_else(|| d.free_name(), String::from);
                d.versions.push(Version::new(&n, Recipe::default()));
                d.cur = d.versions.len() - 1;
            }
            "select" => d.cur = need()?,
            "rename" => d.versions[idx.unwrap_or(d.cur)].name = text(a, "name")?.into(),
            "delete" => _ = d.remove(need()?) || return Err("resta almeno una versione / last version".into()),
            _ => return Err(format!("azione sconosciuta / unknown action: {act}")),
        }
        Ok(d.versions.iter().enumerate().map(|(i, v)| format!("{} {}. {}\n", if i == d.cur { "*" } else { " " }, i + 1, v.name)).collect::<String>() + &summary(d))
    })
}

fn copy(s: &mut State, a: &Value) -> Result<String, String> {
    let from = doc(s, text(a, "from")?)?.recipe().clone();
    let geo = a.get("geometry") == &Value::Bool(true);
    let to = a.get("to").arr().ok_or("manca 'to' (elenco di foto) / missing to")?;
    let mut o = String::new();
    for t in to {
        let t = t.str().ok_or("'to': percorsi / paths")?;
        let args = crate::json::obj([("photo", t.into())]);
        step(s, &args, "Incolla impostazioni", |_, r| {
            *r = if geo { from.clone() } else { r.look(&from) };
            Ok(())
        })?;
        o += &format!("{t}: incollate / pasted\n");
    }
    Ok(o)
}

fn export_tool(s: &mut State, a: &Value) -> Result<String, String> {
    let (photo, out) = (text(a, "photo")?, text(a, "out")?);
    let r = doc(s, photo)?.recipe().clone();
    let png = a.get("format").str().map_or(out.ends_with(".png"), |f| f == "png");
    let e = Export { jpeg: !png, quality: int(a, "quality").unwrap_or(90).clamp(1, 100) as u8, long_edge: int(a, "size").unwrap_or(0).max(0) as u32, sharpen: int(a, "sharpen").unwrap_or(0).clamp(0, 2) as u8 };
    let (img, b) = export(&original(s, photo)?, &r, &e)?;
    if !(s.save)(out, &b) {
        return Err(format!("scrittura fallita / cannot write {out}"));
    }
    Ok(format!("{out}: {}×{} {}, {} byte", img.w, img.h, if png { "PNG" } else { "JPEG" }, b.len()))
}

fn histogram(s: &mut State, a: &Value) -> Result<String, String> {
    let photo = text(a, "photo")?;
    let r = doc(s, photo)?.recipe().clone();
    let img = original(s, photo)?;
    let side = img.w.max(img.h);
    let k = (side / 800).max(1);
    let small = ops::resize(&img, (img.w / k).max(1), (img.h / k).max(1), Filter::Bilinear);
    let h = ops::histogram(&develop(&small, &r, 1.0 / k as f32));
    let n = h.luma.iter().sum::<u32>().max(1);
    let mean = |c: &[u32; 256]| c.iter().enumerate().map(|(i, &v)| i as u64 * v as u64).sum::<u64>() / n as u64;
    let pct = |v: u32| format!("{},{}%", v * 100 / n, v * 1000 / n % 10);
    Ok(format!(
        "medie / means R {} G {} B {} luma {}\npercentili luma 1% {} 50% {} 99% {}\nneri chiusi / clipped blacks {}, luci bruciate / clipped whites {}\n",
        mean(&h.r),
        mean(&h.g),
        mean(&h.b),
        mean(&h.luma),
        Histogram::percentile(&h.luma, 0.01),
        Histogram::percentile(&h.luma, 0.5),
        Histogram::percentile(&h.luma, 0.99),
        pct(h.luma[0]),
        pct(h.luma[255])
    ))
}

macro_rules! schema {
    ($($extra:literal),*) => { concat!(r#"{"type":"object","properties":{"photo":{"type":"string","description":"percorso della foto / photo path"}"#, $(",", $extra,)* r#"},"required":["photo"]}"#) };
}

/// Strumenti MCP di Lumen.
pub fn tools() -> &'static [Tool] {
    &[
        Tool { name: "lumen_params", desc: "Elenca regolazioni, intervalli, tinte, curve, proporzioni e preset / List adjustments and presets", schema: r#"{"type":"object","properties":{}}"#, run: params },
        Tool { name: "lumen_get", desc: "Ricetta della versione attiva e versioni della foto / Current recipe and versions", schema: schema!(), run: get },
        Tool { name: "lumen_set", desc: "Imposta regolazioni (chiavi di lumen_params) / Set adjustments, e.g. {\"esposizione\":30,\"contrasto\":10}", schema: schema!(r#""settings":{"type":"object","additionalProperties":{"type":"number"}}"#), run: set },
        Tool { name: "lumen_color", desc: "Miscelatore colore per tinta: hue, saturation, luminance -100..100 / HSL mixer", schema: schema!(r#""color":{"type":"string","enum":["rossi","arancioni","gialli","verdi","acqua","blu","viola","magenta"]}"#, r#""hue":{"type":"integer"}"#, r#""saturation":{"type":"integer"}"#, r#""luminance":{"type":"integer"}"#), run: color },
        Tool { name: "lumen_curve", desc: "Curva tonale per canale, punti \"in,out\" separati da spazi (vuoto = lineare) / Tone curve", schema: schema!(r#""channel":{"type":"string","enum":["rgb","rosso","verde","blu"]}"#, r#""points":{"type":"string"}"#), run: curve },
        Tool { name: "lumen_crop", desc: "Ritaglio e geometria: proporzioni, rotazione (±90), riflesso h/v, raddrizza (gradi), rettangolo x,y,w,h 0..1 / Crop, rotate, flip, straighten", schema: schema!(r#""aspect":{"type":"string"}"#, r#""rotate":{"type":"integer"}"#, r#""flip":{"type":"string","enum":["h","v"]}"#, r#""straighten":{"type":"number"}"#, r#""x":{"type":"number"}"#, r#""y":{"type":"number"}"#, r#""w":{"type":"number"}"#, r#""h":{"type":"number"}"#), run: crop },
        Tool { name: "lumen_preset", desc: "Applica un preset (aspetto; la geometria resta) / Apply a preset", schema: schema!(r#""name":{"type":"string"}"#), run: apply_preset },
        Tool { name: "lumen_auto", desc: "Regolazione automatica di esposizione, bianchi, neri / Auto tone", schema: schema!(), run: auto_tool },
        Tool { name: "lumen_white_balance", desc: "Contagocce: rende neutro il punto x,y (0..1) dell'originale / White balance eyedropper", schema: schema!(r#""x":{"type":"number"}"#, r#""y":{"type":"number"}"#), run: eyedropper },
        Tool { name: "lumen_reset", desc: "Ripristina una sezione (base, presenza, bianco, curva, colore, viraggio, dettaglio, effetti, bianconero, ritaglio) o tutto / Reset", schema: schema!(r#""section":{"type":"string"}"#), run: reset },
        Tool { name: "lumen_history", desc: "Cronologia: list, undo, redo, goto (step da 1) / History, undo, redo", schema: schema!(r#""action":{"type":"string","enum":["list","undo","redo","goto"]}"#, r#""step":{"type":"integer"}"#), run: history },
        Tool { name: "lumen_snapshot", desc: "Istantanee: list, save, restore, delete (per nome) / Snapshots", schema: schema!(r#""action":{"type":"string","enum":["list","save","restore","delete"]}"#, r#""name":{"type":"string"}"#), run: snapshot },
        Tool { name: "lumen_version", desc: "Versioni (copie virtuali): list, duplicate, new, select, rename, delete (index da 1) / Virtual copies", schema: schema!(r#""action":{"type":"string","enum":["list","duplicate","new","select","rename","delete"]}"#, r#""index":{"type":"integer"}"#, r#""name":{"type":"string"}"#), run: version },
        Tool { name: "lumen_copy", desc: "Copia le impostazioni di una foto su altre (geometry: anche il ritaglio) / Copy-paste settings", schema: r#"{"type":"object","properties":{"from":{"type":"string"},"to":{"type":"array","items":{"type":"string"}},"geometry":{"type":"boolean"}},"required":["from","to"]}"#, run: copy },
        Tool { name: "lumen_export", desc: "Esporta la foto sviluppata: format jpeg|png, quality 1-100, size lato lungo (0 = originale), sharpen 0-2 per lo schermo / Export", schema: schema!(r#""out":{"type":"string"}"#, r#""format":{"type":"string","enum":["jpeg","png"]}"#, r#""quality":{"type":"integer"}"#, r#""size":{"type":"integer"}"#, r#""sharpen":{"type":"integer"}"#), run: export_tool },
        Tool { name: "lumen_histogram", desc: "Istogramma della foto sviluppata: medie, percentili, tagli / Histogram summary", schema: schema!(), run: histogram },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp::Server;
    extern crate std;
    use std::{cell::RefCell, collections::BTreeMap, thread_local};

    thread_local! { static FILES: RefCell<BTreeMap<String, Vec<u8>>> = RefCell::new(BTreeMap::new()); }

    fn call(s: &mut Server, name: &str, args: &str) -> (bool, String) {
        let r = s.handle(&format!(r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"{name}","arguments":{args}}}}}"#)).unwrap();
        let res = r.get("result");
        (res.get("isError") != &Value::Bool(true), res.get("content").arr().unwrap()[0].get("text").str().unwrap().into())
    }

    #[test]
    fn tools_roundtrip() {
        let mut img = Image::new(8, 6);
        img.px.iter_mut().enumerate().for_each(|(i, p)| *p = 0xFF20_3040 + i as u32 * 0x0002_0102);
        FILES.with(|f| f.borrow_mut().insert("Foto/a.png".into(), image::encode(&img, Format::Png, 90).unwrap()));
        let mut s = Server::default();
        s.state.load = |p| FILES.with(|f| f.borrow().get(p).cloned());
        s.state.save = |p, b| FILES.with(|f| f.borrow_mut().insert(p.into(), b.to_vec()).is_none() || true);
        let ok = |s: &mut Server, n: &str, a: &str| {
            let (ok, t) = call(s, n, a);
            assert!(ok, "{n}: {t}");
            t
        };
        assert!(ok(&mut s, "lumen_params", "{}").contains("esposizione -500..500"));
        assert!(ok(&mut s, "lumen_set", r#"{"photo":"Foto/a.png","settings":{"esposizione":30,"contrasto":10}}"#).contains("esposizione 30\ncontrasto 10"));
        ok(&mut s, "lumen_color", r#"{"photo":"Foto/a.png","color":"blu","saturation":-40}"#);
        ok(&mut s, "lumen_curve", r#"{"photo":"Foto/a.png","channel":"rosso","points":"0,0 128,150 255,255"}"#);
        ok(&mut s, "lumen_crop", r#"{"photo":"Foto/a.png","aspect":"1:1","rotate":90,"straighten":1.5}"#);
        ok(&mut s, "lumen_preset", r#"{"photo":"Foto/a.png","name":"Portra"}"#);
        ok(&mut s, "lumen_auto", r#"{"photo":"Foto/a.png"}"#);
        ok(&mut s, "lumen_white_balance", r#"{"photo":"Foto/a.png","x":0.5,"y":0.5}"#);
        ok(&mut s, "lumen_snapshot", r#"{"photo":"Foto/a.png","action":"save","name":"Uno"}"#);
        assert!(ok(&mut s, "lumen_history", r#"{"photo":"Foto/a.png","action":"undo"}"#).contains("* 7. Auto"));
        ok(&mut s, "lumen_snapshot", r#"{"photo":"Foto/a.png","action":"restore","name":"Uno"}"#);
        ok(&mut s, "lumen_version", r#"{"photo":"Foto/a.png","action":"duplicate"}"#);
        assert!(ok(&mut s, "lumen_get", r#"{"photo":"Foto/a.png"}"#).contains("* versione 2: Copia 1"));
        ok(&mut s, "lumen_reset", r#"{"photo":"Foto/a.png","section":"colore"}"#);
        ok(&mut s, "lumen_copy", r#"{"from":"Foto/a.png","to":["Foto/b.png"]}"#);
        assert!(FILES.with(|f| f.borrow().contains_key("Foto/.b.png.lumen")));
        assert!(ok(&mut s, "lumen_export", r#"{"photo":"Foto/a.png","out":"Foto/a.jpg","size":4,"sharpen":1}"#).contains("4×4 JPEG"));
        assert!(ok(&mut s, "lumen_histogram", r#"{"photo":"Foto/a.png"}"#).contains("percentili"));
        assert!(!call(&mut s, "lumen_set", r#"{"photo":"Foto/a.png","settings":{"boh":1}}"#).0);
        assert!(!call(&mut s, "lumen_version", r#"{"photo":"Foto/a.png","action":"delete","index":9}"#).0);
        let d = Doc::from_text(core::str::from_utf8(&FILES.with(|f| f.borrow()["Foto/.a.png.lumen"].clone())).unwrap()).unwrap();
        assert_eq!((d.versions.len(), d.cur, d.versions[0].snaps.len()), (2, 1, 1));
    }
}
