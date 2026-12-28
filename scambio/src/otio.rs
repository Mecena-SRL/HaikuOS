//! OpenTimelineIO (.otio): JSON a tracce, pezzi e buchi in fila. Tagli, tracce, velocità costante, passaggi e segni.
use crate::cantiere::{base, pezzo, Cantiere, MASSIMO};
use crate::xml::{percorso, url};
use crate::{Errore, Resoconto};
use alloc::{format, string::String, vec::Vec};
use haiku_moviola::film::{Passaggio, Pezzo, Ripresa, Segno, Serie, Titolo, Traccia, TITOLO};
use haiku_moviola::{Cadenza, Film, Id, Tempo, SECONDO};
use serde_json::{json, Value};

/// `{value, rate}` in tacche.
fn tempo(v: &Value) -> Option<Tempo> {
    let (n, r) = (v["value"].as_f64()?, v["rate"].as_f64()?);
    let c = cadenza(r)?;
    let t = n / (c.n as f64 / c.d as f64) * SECONDO as f64;
    (t.abs() < 1e19 / 2.0).then_some(libm::round(t) as Tempo)
}
fn cadenza(r: f64) -> Option<Cadenza> {
    if !(0.5..=200_000.0).contains(&r) {
        return None;
    }
    let intera = libm::round(r);
    Some(if (r - intera).abs() < 0.001 { Cadenza { n: intera as u32, d: 1 } } else { Cadenza { n: libm::round(r * 1001.0 / 1000.0) as u32 * 1000, d: 1001 } })
}
fn schema(v: &Value) -> &str {
    v["OTIO_SCHEMA"].as_str().unwrap_or("").split('.').next().unwrap_or("")
}
fn lista(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], |a| a)
}
fn stringa(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}
/// La cadenza più usata nel file: quella di un intervallo qualunque.
fn prima_cadenza(v: &Value) -> Option<Cadenza> {
    match v {
        Value::Object(o) => o.get("rate").and_then(Value::as_f64).filter(|r| *r < 1000.0).and_then(cadenza).or_else(|| o.values().find_map(prima_cadenza)),
        Value::Array(a) => a.iter().find_map(prima_cadenza),
        _ => None,
    }
}

struct Lettore {
    k: Cantiere,
    r: Resoconto,
    pezzi: usize,
}

impl Lettore {
    fn segni(&mut self, v: &Value, su: Id, sposta: Tempo) {
        for m in lista(&v["markers"]).iter().take(10_000) {
            let q = &m["marked_range"];
            let a = tempo(&q["start_time"]).unwrap_or(0) + sposta;
            let colore = stringa(&m["color"]).to_ascii_lowercase();
            let nota = m["comment"].as_str().unwrap_or("").into();
            self.k.film.metti(Segno { su, a, lungo: tempo(&q["duration"]).unwrap_or(0), nome: stringa(&m["name"]).into(), nota, colore, ..Default::default() });
        }
    }

    fn pila(&mut self, pila: &Value, serie: Id, livello: u8) {
        let (mut v, mut a) = (0, 0);
        for t in lista(&pila["children"]).iter().take(128) {
            let (specie, posto) = if t["kind"] == "Audio" { ("a", &mut a) } else { ("v", &mut v) };
            let tr = self.k.traccia_di(serie, specie, *posto);
            *posto += 1;
            if let Some(x) = self.k.film.cambia::<Traccia>(tr) {
                if !stringa(&t["name"]).is_empty() {
                    x.nome = stringa(&t["name"]).into();
                }
                x.muta = t["enabled"] == false;
            }
            self.fila(t, tr, serie, livello);
        }
        self.segni(pila, serie, 0);
    }

    fn fila(&mut self, t: &Value, tr: Id, serie: Id, livello: u8) {
        let mut a: Tempo = 0;
        let mut ultimo: Option<Id> = None;
        let mut aperto: Option<&Value> = None;
        for n in lista(&t["children"]) {
            if self.pezzi >= MASSIMO {
                return self.r.perso("pezzi oltre il massimo", "");
            }
            let nome = stringa(&n["name"]);
            let specie = schema(n);
            if specie == "Transition" {
                aperto = Some(n);
                continue;
            }
            let q = &n["source_range"];
            let media = riferimento(n);
            let lungo = tempo(&q["duration"]).or_else(|| tempo(&media["available_range"]["duration"])).unwrap_or(0);
            if lungo < 0 || a.checked_add(lungo).is_none_or(|x| x > 31_000_000 * SECONDO) {
                self.r.perso("durata impossibile", nome);
                continue;
            }
            let mut id = 0;
            if matches!(specie, "Clip" | "Stack") && lungo > 0 {
                let tc = tempo(&media["available_range"]["start_time"]).unwrap_or(0);
                let dentro = tempo(&q["start_time"]).map_or(0, |s| s - tc);
                let (mut fonte, mut genera) = (0, "");
                if specie == "Stack" && livello < 4 {
                    let mut x = self.k.film.get::<Serie>(serie).cloned().unwrap_or_default();
                    (x.nome, x.tc) = (nome.into(), 0);
                    fonte = self.k.film.metti(x);
                    self.pila(n, fonte, livello + 1);
                } else if schema(media) == "ExternalReference" || schema(media) == "ImageSequenceReference" {
                    let via = percorso(media["target_url"].as_str().or_else(|| media["target_url_base"].as_str()).unwrap_or(""));
                    let chiave = if via.is_empty() { nome } else { &via };
                    let fps = q["duration"]["rate"].as_f64().and_then(cadenza).unwrap_or_default();
                    let lunga = tempo(&media["available_range"]["duration"]).unwrap_or(0);
                    fonte = self.k.ripresa(chiave, || Ripresa {
                        nome: if stringa(&media["name"]).is_empty() {
                            if via.is_empty() {
                                nome.into()
                            } else {
                                base(&via).into()
                            }
                        } else {
                            stringa(&media["name"]).into()
                        },
                        file: via.clone(),
                        tc,
                        lunga,
                        fps,
                        ..Default::default()
                    });
                } else if schema(media) == "GeneratorReference" {
                    genera = if media["generator_kind"] == "haiku.titolo" { "titolo" } else { "colore" };
                    self.r.vicino("generatore: passa il posto e il testo, non l'aspetto", nome);
                } else {
                    // Un file che manca: resta la ripresa col nome.
                    let lunga = tempo(&media["available_range"]["duration"]).unwrap_or(0);
                    fonte = self.k.ripresa(nome, || Ripresa { nome: nome.into(), tc, lunga, ..Default::default() });
                }
                let mut corsa = lungo;
                for e in lista(&n["effects"]) {
                    match schema(e) {
                        "LinearTimeWarp" => corsa = (lungo as f64 * e["time_scalar"].as_f64().unwrap_or(1.0).clamp(-1000.0, 1000.0)) as Tempo,
                        "FreezeFrame" => corsa = 0,
                        _ => self.r.perso("effetto", stringa(&e["effect_name"])),
                    }
                }
                let mut p = pezzo(tr, a, lungo, dentro, corsa);
                (p.fonte, p.nome, p.spento, p.genera) = (fonte, nome.into(), n["enabled"] == false, genera.into());
                p.testo = stringa(&media["parameters"]["testo"]).into();
                // Il legame fra immagine e suono, se chi ha scritto lo dice.
                let lega = n["metadata"]["Resolve_OTIO"]["Link Group ID"].as_u64().or_else(|| n["metadata"]["haiku"]["lega"].as_u64());
                p.lega = lega.map_or(0, |x| x.min(u32::MAX as u64) as u32);
                id = self.k.film.metti(p);
                self.pezzi += 1;
                self.r.pezzi += 1;
                self.segni(n, id, -tc);
            } else if specie != "Gap" && specie != "Clip" {
                self.r.perso("elemento sconosciuto", specie);
            }
            if let Some(x) = aperto.take() {
                let tipo = match stringa(&x["transition_type"]) {
                    "SMPTE_Dissolve" => "dissolvenza",
                    altro => {
                        self.r.vicino("passaggio che qui non c'è", altro);
                        "dissolvenza"
                    }
                };
                let (avanti, dopo) = (tempo(&x["in_offset"]).unwrap_or(0).max(0), tempo(&x["out_offset"]).unwrap_or(0).max(0));
                if id != 0 || ultimo.is_some() {
                    self.k.film.metti(Passaggio { esce: ultimo.unwrap_or(0), entra: id, avanti, dopo, tipo: tipo.into(), ..Default::default() });
                }
            }
            ultimo = (id != 0).then_some(id);
            a += lungo;
        }
        if let (Some(x), Some(u)) = (aperto, ultimo) {
            let (avanti, dopo) = (tempo(&x["in_offset"]).unwrap_or(0).max(0), tempo(&x["out_offset"]).unwrap_or(0).max(0));
            self.k.film.metti(Passaggio { esce: u, avanti, dopo, tipo: "dissolvenza".into(), ..Default::default() });
        }
    }
}

fn riferimento(clip: &Value) -> &Value {
    let chiave = clip["active_media_reference_key"].as_str().unwrap_or("DEFAULT_MEDIA");
    match &clip["media_references"][chiave] {
        Value::Null => &clip["media_reference"],
        x => x,
    }
}

pub fn leggi(nome: &str, testo: &str) -> Result<(Film, Resoconto), Errore> {
    let v: Value = serde_json::from_str(testo.trim_start_matches('\u{feff}')).map_err(|e| Errore::Rotto(format!("JSON: {e}")))?;
    // Una raccolta: la prima linea del tempo.
    let t = if schema(&v) == "SerializableCollection" { lista(&v["children"]).iter().find(|c| schema(c) == "Timeline").unwrap_or(&v) } else { &v };
    if schema(t) != "Timeline" {
        return Err(Errore::Rotto("non c'è una Timeline di OpenTimelineIO".into()));
    }
    let c = t["global_start_time"]["rate"].as_f64().and_then(cadenza).or_else(|| prima_cadenza(t)).unwrap_or_default();
    let nome = if stringa(&t["name"]).is_empty() { nome } else { stringa(&t["name"]) };
    let serie = Serie {
        nome: nome.into(),
        fps: c,
        larga: 1920,
        alta: 1080,
        hz: 48000,
        tc: tempo(&t["global_start_time"]).unwrap_or(0),
        df: t["metadata"]["haiku"]["df"] == true,
        ..Default::default()
    };
    let mut l = Lettore { k: Cantiere::nuovo(nome, serie), r: Resoconto::default(), pezzi: 0 };
    let principale = l.k.serie;
    l.pila(&t["tracks"], principale, 0);
    Ok((l.k.chiudi(), l.r))
}

struct Scrittore<'a> {
    film: &'a Film,
    r: Resoconto,
    c: Cadenza,
}

impl Scrittore<'_> {
    fn t(&self, t: Tempo) -> Value {
        let r = self.c.n as f64 / self.c.d as f64;
        let n = t as f64 / self.c.fot() as f64;
        json!({"OTIO_SCHEMA": "RationalTime.1", "rate": r, "value": libm::round(n * 1000.0) / 1000.0})
    }
    fn q(&self, a: Tempo, lungo: Tempo) -> Value {
        json!({"OTIO_SCHEMA": "TimeRange.1", "start_time": self.t(a), "duration": self.t(lungo)})
    }
    fn segni(&self, su: Id, sposta: Tempo) -> Vec<Value> {
        self.film
            .tutti::<Segno>()
            .filter(|(_, g)| g.su == su)
            .map(|(_, g)| {
                let colore = g.colore.to_ascii_uppercase();
                let colore = if ["PINK", "RED", "ORANGE", "YELLOW", "GREEN", "CYAN", "BLUE", "PURPLE", "MAGENTA", "BLACK", "WHITE"].contains(&colore.as_str()) {
                    &colore
                } else {
                    "RED"
                };
                json!({"OTIO_SCHEMA": "Marker.2", "name": g.nome, "comment": g.nota, "color": colore, "marked_range": self.q(g.a + sposta, g.lungo)})
            })
            .collect()
    }
    fn pila(&mut self, serie: Id, livello: u8) -> Value {
        let film = self.film;
        let mut tracce: Vec<(Id, &Traccia)> = film.tracce(serie);
        // Dal basso le immagini, dall'alto i suoni.
        tracce.sort_by_key(|(i, t)| (t.specie != "v", t.posto, *i));
        let mut figli = Vec::new();
        for (tid, tr) in tracce {
            if tr.specie == "t" {
                self.r.perso("sottotitoli", &tr.nome);
                continue;
            }
            let mut fila = Vec::new();
            let mut a = 0;
            for (id, p) in film.fila(tid) {
                if p.a > a {
                    fila.push(json!({"OTIO_SCHEMA": "Gap.1", "name": "", "source_range": self.q(0, p.a - a), "effects": [], "markers": []}));
                }
                a = p.fine();
                let passa = |q: &Passaggio, s: &Self| json!({"OTIO_SCHEMA": "Transition.1", "name": q.tipo, "transition_type": if q.tipo == "dissolvenza" { "SMPTE_Dissolve" } else { "Custom_Transition" }, "in_offset": s.t(q.avanti), "out_offset": s.t(q.dopo)});
                if let Some((_, q)) = film.tutti::<Passaggio>().find(|(_, q)| q.entra == id) {
                    fila.push(passa(q, self));
                }
                fila.push(self.pezzo(id, p, livello));
                if let Some((_, q)) = film.tutti::<Passaggio>().find(|(_, q)| q.esce == id && q.entra == 0) {
                    fila.push(passa(q, self));
                }
            }
            figli.push(json!({"OTIO_SCHEMA": "Track.1", "name": tr.nome, "kind": if tr.specie == "v" { "Video" } else { "Audio" }, "enabled": !tr.muta, "effects": [], "markers": [], "source_range": null, "children": fila}));
        }
        json!({"OTIO_SCHEMA": "Stack.1", "name": "tracks", "children": figli, "effects": [], "markers": self.segni(serie, 0), "source_range": null})
    }
    fn pezzo(&mut self, id: Id, p: &Pezzo, livello: u8) -> Value {
        let film = self.film;
        let ripresa = film.get::<Ripresa>(p.fonte);
        let tc = ripresa.map_or(0, |x| x.tc);
        let corsa = p.quando(p.fine()) - p.quando(p.a);
        let mut effetti = Vec::new();
        if corsa != p.lungo {
            let q = corsa as f64 / p.lungo.max(1) as f64;
            effetti.push(if corsa == 0 {
                json!({"OTIO_SCHEMA": "FreezeFrame.1", "name": "", "effect_name": "FreezeFrame", "time_scalar": 0.0})
            } else {
                json!({"OTIO_SCHEMA": "LinearTimeWarp.1", "name": "", "effect_name": "LinearTimeWarp", "time_scalar": q})
            });
        }
        if p.velocita.0.len() > 2 {
            self.r.vicino("velocità variabile resa costante", &p.nome);
        }
        if p.valori.iter().next().is_some() || film.tutti::<haiku_moviola::film::Effetto>().any(|(_, e)| e.su == id) {
            self.r.perso("posizione, volume ed effetti", &p.nome);
        }
        self.r.pezzi += 1;
        let inizio = tc + p.quando(p.a);
        if film.get::<Serie>(p.fonte).is_some() && livello < 4 {
            let mut v = self.pila(p.fonte, livello + 1);
            v["name"] = json!(p.nome);
            v["source_range"] = self.q(inizio, p.lungo);
            v["effects"] = Value::Array(effetti);
            return v;
        }
        let media = match ripresa {
            Some(x) => json!({
                "OTIO_SCHEMA": "ExternalReference.1",
                "name": x.nome,
                "target_url": if x.file.is_empty() { String::new() } else { url(&x.file) },
                "available_range": if x.lunga > 0 { self.q(x.tc, x.lunga) } else { Value::Null },
            }),
            None => {
                self.r.vicino("titolo, colore o velo: passa il posto e il testo", &p.nome);
                json!({"OTIO_SCHEMA": "GeneratorReference.1", "name": "", "generator_kind": format!("haiku.{}", p.genera), "parameters": {"testo": p.testo}, "available_range": null})
            }
        };
        let nome = if p.nome.is_empty() { ripresa.map_or("", |x| &x.nome) } else { &p.nome };
        json!({
            "OTIO_SCHEMA": "Clip.2", "name": nome, "enabled": !p.spento, "effects": effetti, "markers": self.segni(id, tc),
            "source_range": self.q(inizio, p.lungo), "media_references": {"DEFAULT_MEDIA": media}, "active_media_reference_key": "DEFAULT_MEDIA",
            "metadata": if p.lega == 0 { json!({}) } else { json!({"haiku": {"lega": p.lega}}) },
        })
    }
}

pub fn scrivi(film: &Film, serie: Id) -> (String, Resoconto) {
    let x = film.get::<Serie>(serie).cloned().unwrap_or_default();
    let mut s = Scrittore { film, r: Resoconto::default(), c: x.fps };
    let nome = if x.nome.is_empty() { film.get::<Titolo>(TITOLO).map_or("", |t| &t.nome) } else { &x.nome };
    let v = json!({"OTIO_SCHEMA": "Timeline.1", "name": nome, "global_start_time": s.t(x.tc), "tracks": s.pila(serie, 0), "metadata": {"haiku": {"df": x.df}}});
    (format!("{v:#}\n"), s.r)
}
