//! FCPXML di Final Cut. I tempi sono frazioni di secondo; chi è attaccato a un altro (`lane`) conta nel tempo di lui.
//! La riga principale è la traccia 1, chi le sta sopra o sotto va nella prima traccia libera. La `timeMap` è la nostra.
use crate::cantiere::{base, pezzo, Cantiere, MASSIMO};
use crate::xml::{apri, figlio, fuga, percorso, url};
use crate::{Errore, Resoconto};
use alloc::{
    collections::BTreeMap,
    format,
    string::{String, ToString},
    vec::Vec,
};
use core::fmt::Write;
use haiku_moviola::film::{Effetto, Passaggio, Pezzo, Ripresa, Segno, Serie, Titolo, TITOLO};
use haiku_moviola::valori::{Come, Mappa, Par, Punto, Valore};
use haiku_moviola::{Cadenza, Film, Id, Tempo, SECONDO};
use roxmltree::Node;

pub const SIGILLO: &str = "fcpxml";

/// `1001/30000s`, `5s`, `0s`.
fn tempo(s: &str) -> Option<Tempo> {
    let s = s.trim().strip_suffix('s')?;
    let (n, d) = s.split_once('/').unwrap_or((s, "1"));
    let (n, d): (i64, i64) = (n.parse().ok()?, d.parse().ok()?);
    let t = (d > 0).then(|| n as i128 * SECONDO as i128 / d as i128)?;
    // Oltre un anno è rotto: così le somme non traboccano.
    (t.unsigned_abs() < 31_000_000 * SECONDO as u128).then_some(t as Tempo)
}
fn di(n: Node, nome: &str) -> Option<Tempo> {
    n.attribute(nome).and_then(tempo)
}
fn scrivi_tempo(t: Tempo) -> String {
    let (mut a, mut b) = (t.unsigned_abs(), SECONDO as u64);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    let g = a.max(1) as i64;
    let (n, d) = (t / g, SECONDO / g);
    if d == 1 {
        format!("{n}s")
    } else {
        format!("{n}/{d}s")
    }
}

fn formato(f: Node) -> (Cadenza, u32, u32) {
    let c = di(f, "frameDuration").filter(|t| *t > SECONDO / 1001).map(|t| {
        let n = SECONDO / t;
        if SECONDO % t == 0 {
            Cadenza { n: n as u32, d: 1 }
        } else {
            Cadenza { n: ((SECONDO as i128 * 1001 + t as i128 / 2) / t as i128) as u32, d: 1001 }
        }
    });
    let n = |q| f.attribute(q).and_then(|x| x.parse().ok()).unwrap_or(0);
    (c.unwrap_or_default(), n("width"), n("height"))
}

struct Lettore<'a, 'i> {
    k: Cantiere,
    r: Resoconto,
    testo: &'i str,
    risorse: BTreeMap<&'a str, Node<'a, 'i>>,
    sequenze: BTreeMap<&'a str, Id>,
    pezzi: usize,
}

/// Dove si sta mettendo: la sequenza, il punto del film che corrisponde a `zero` del tempo del genitore, e il piano.
#[derive(Clone, Copy)]
struct Dove {
    serie: Id,
    base: Tempo,
    zero: Tempo,
    piano: i32,
    livello: u8,
}

impl<'a, 'i> Lettore<'a, 'i> {
    fn ripresa(&mut self, id: &str) -> Id {
        let Some(a) = self.risorse.get(id).copied() else { return 0 };
        let f = a.attribute("format").and_then(|f| self.risorse.get(f).copied());
        let (fps, larga, alta) = f.map_or((Cadenza::default(), 0, 0), formato);
        let src = figlio(a, "media-rep").and_then(|m| m.attribute("src")).or_else(|| a.attribute("src")).unwrap_or("");
        let chiave = a.attribute("id").unwrap_or("");
        let n = |q| a.attribute(q).and_then(|x| x.parse::<u32>().ok()).unwrap_or(0);
        self.k.ripresa(chiave, || {
            let via = percorso(src);
            let video = a.attribute("hasVideo") != Some("0");
            Ripresa {
                nome: a.attribute("name").map_or_else(|| base(&via).into(), Into::into),
                lunga: di(a, "duration").unwrap_or(0).max(0),
                tc: di(a, "start").unwrap_or(0),
                fps,
                larga: if video { larga } else { 0 },
                alta: if video { alta } else { 0 },
                canali: if a.attribute("hasAudio") == Some("1") { n("audioChannels").max(1) } else { 0 },
                hz: n("audioRate"),
                file: via,
                ..Default::default()
            }
        })
    }

    /// Gli elementi di una riga (`spine`) o quelli attaccati a un pezzo.
    fn riga(&mut self, padre: Node<'a, 'i>, d: Dove) {
        let mut ultimo: Option<(Id, Tempo)> = None;
        let mut aperto: Option<(Node, Tempo, Tempo)> = None;
        let mut fine = 0;
        for n in padre.children().filter(Node::is_element) {
            let tag = n.tag_name().name();
            if !matches!(
                tag,
                "asset-clip"
                    | "video"
                    | "audio"
                    | "clip"
                    | "gap"
                    | "title"
                    | "ref-clip"
                    | "mc-clip"
                    | "sync-clip"
                    | "audition"
                    | "transition"
                    | "spine"
                    | "live-drawing"
            ) {
                continue;
            }
            if self.pezzi >= MASSIMO {
                return self.r.perso("pezzi oltre il massimo", "");
            }
            let posto = di(n, "offset").map_or(fine, |o| d.base + o - d.zero);
            let lungo = di(n, "duration").unwrap_or(0);
            let piano = n.attribute("lane").and_then(|l| l.parse().ok()).map_or(d.piano, |l: i32| d.piano.saturating_add(l).clamp(-60, 60));
            let d = Dove { piano, ..d };
            match tag {
                "transition" => {
                    aperto = Some((n, posto, posto + lungo.max(0)));
                    continue;
                }
                "spine" => {
                    self.riga(n, Dove { base: posto, zero: 0, ..d });
                    continue;
                }
                _ => {}
            }
            fine = posto + lungo;
            // La scelta attiva di un provino è la prima; le altre stanno pronte.
            let (cosa, altre) = if tag == "audition" {
                let mut f = n.children().filter(Node::is_element);
                let Some(prima) = f.next() else { continue };
                (prima, f.take(16).collect())
            } else {
                (n, Vec::new())
            };
            let lungo = di(cosa, "duration").unwrap_or(lungo);
            fine = posto + lungo;
            let ids = self.elemento(cosa, posto, lungo, d);
            for a in altre {
                for id in self.elemento(a, posto, lungo, d) {
                    if let (Some(p), Some(&scelto)) = (self.k.film.cambia::<Pezzo>(id), ids.first()) {
                        p.alternativa = scelto;
                    }
                }
            }
            let primo = ids.first().copied().unwrap_or(0);
            if let Some((t, a, z)) = aperto.take() {
                let taglio = ultimo.map_or(posto, |u| u.1);
                let esce = ultimo.filter(|u| u.1 == posto).map_or(0, |u| u.0);
                self.passaggio(t, esce, primo, (taglio - a).max(0), (z - taglio).max(0));
            }
            ultimo = (primo != 0).then_some((primo, fine));
        }
        if let (Some((t, a, z)), Some(u)) = (aperto, ultimo) {
            self.passaggio(t, u.0, 0, (u.1 - a).max(0), (z - u.1).max(0));
        }
    }

    fn passaggio(&mut self, x: Node, esce: Id, entra: Id, avanti: Tempo, dopo: Tempo) {
        let nome = x.attribute("name").unwrap_or("");
        let basso = nome.to_ascii_lowercase();
        let tipo = if basso.contains("dissolve") {
            "dissolvenza"
        } else if basso.contains("wipe") {
            "tendina"
        } else {
            self.r.vicino("passaggio che qui non c'è", nome);
            nome
        };
        self.k.film.metti(Passaggio { esce, entra, avanti, dopo, tipo: tipo.into(), ..Default::default() });
    }

    /// Un elemento della riga: i pezzi che mette (immagine prima).
    fn elemento(&mut self, n: Node<'a, 'i>, a: Tempo, lungo: Tempo, d: Dove) -> Vec<Id> {
        let tag = n.tag_name().name();
        let nome = n.attribute("name").unwrap_or("");
        let inizio = di(n, "start");
        let rif = n.attribute("ref").unwrap_or("");
        let mut fatti = Vec::new();
        let (mut fonte, mut tc, mut genera, mut testo) = (0, 0, "", String::new());
        // Che cosa mette: immagine, suono.
        let mut specie = (false, false);
        match tag {
            "asset-clip" | "video" | "audio" => {
                fonte = self.ripresa(rif);
                let x = self.k.film.get::<Ripresa>(fonte);
                tc = x.map_or(0, |x| x.tc);
                specie = match (tag, x) {
                    ("video", _) => (true, false),
                    ("audio", _) => (false, true),
                    (_, Some(x)) => (x.larga > 0 && n.attribute("srcEnable") != Some("audio"), x.canali > 0 && n.attribute("srcEnable") != Some("video")),
                    _ => (true, false),
                };
                if fonte == 0 && tag == "video" {
                    // Un generatore di Final Cut.
                    genera = "nero";
                    self.r.perso("generatore", nome);
                }
            }
            "title" => {
                genera = "titolo";
                specie.0 = true;
                testo = figlio(n, "text").map(|t| t.descendants().filter(|x| x.is_text()).filter_map(|x| x.text()).collect()).unwrap_or_default();
                self.r.vicino("titolo: passa il testo, non l'aspetto", nome);
            }
            "ref-clip" | "mc-clip" => {
                fonte = self.composto(rif, d.livello);
                specie = (true, true);
                if fonte == 0 {
                    self.r.perso("clip composta o a più camere che non si apre", nome);
                }
            }
            _ => {}
        }
        let mappa = figlio(n, "timeMap").map(|m| {
            let mut v: Vec<(Tempo, Tempo)> = m.children().filter_map(|p| Some((di(p, "time")?, di(p, "value")? - tc))).take(10_000).collect();
            v.sort_by_key(|x| x.0);
            v.dedup_by_key(|x| x.0);
            Mappa(v)
        });
        // Con la `timeMap` lo `start` è già nel suo tempo.
        let da = inizio.map_or(0, |s| if mappa.is_some() { s } else { s - tc });
        if lungo <= 0 || a < 0 {
            self.r.perso("pezzo senza posizione o durata", nome);
        } else if fonte != 0 || !genera.is_empty() {
            self.pezzi += 1;
            for (si, lettera) in [(specie.0, "v"), (specie.1, "a")] {
                if !si {
                    continue;
                }
                let posto = if lettera == "v" { d.piano.max(0) } else { d.piano.saturating_abs().saturating_sub(1).max(0) };
                let tr = self.k.libera(d.serie, lettera, posto, a, a + lungo);
                let mut p = pezzo(tr, a, lungo, da, lungo);
                p.velocita = mappa.clone().unwrap_or_default();
                (p.fonte, p.nome, p.spento) = (fonte, nome.into(), n.attribute("enabled") == Some("0"));
                (p.genera, p.testo) = (genera.into(), testo.clone());
                self.valori(&mut p, n, lettera);
                let id = self.k.film.metti(p);
                fatti.push(id);
                self.r.pezzi += 1;
            }
            if fatti.len() > 1 {
                for &id in &fatti {
                    if let Some(p) = self.k.film.cambia::<Pezzo>(id) {
                        p.lega = fatti[0];
                    }
                }
            }
        }
        // Ciò che è attaccato conta dal nostro `start`.
        let dentro = Dove { base: a, zero: inizio.unwrap_or(0), ..d };
        if matches!(tag, "clip" | "sync-clip" | "gap") || !fatti.is_empty() {
            self.riga(n, dentro);
        }
        let primo = fatti.first().copied();
        for x in n.children().filter(Node::is_element) {
            let t = x.tag_name().name();
            if matches!(t, "marker" | "chapter-marker") {
                let quando = di(x, "start").unwrap_or(0);
                let (su, q) = match primo {
                    // Il tempo del segno di un pezzo è quello della sua ripresa.
                    Some(id) => (id, quando - tc),
                    None => (d.serie, a + quando - inizio.unwrap_or(0)),
                };
                let q_nome = x.attribute("value").unwrap_or("");
                let lungo = di(x, "duration").unwrap_or(0);
                let nota = x.attribute("note").unwrap_or("");
                self.k.film.metti(Segno {
                    su,
                    a: q,
                    lungo,
                    nome: q_nome.into(),
                    nota: nota.into(),
                    fatto: x.attribute("completed") == Some("1"),
                    ..Default::default()
                });
            } else if t.starts_with("filter-") {
                let Some(su) = primo else { continue };
                let e = x.attribute("ref").and_then(|r| self.risorse.get(r).copied());
                let nome = x.attribute("name").or_else(|| e.and_then(|e| e.attribute("name"))).unwrap_or("");
                self.r.vicino("effetto tenuto com'era, qui non si vede", nome);
                // La risorsa su una riga, poi l'elemento com'era.
                let testa = e.map_or_else(String::new, |e| self.testo[e.range()].replace('\n', " "));
                let dati = format!("{testa}\n{}", &self.testo[x.range()]);
                self.k.film.metti(Effetto { su, tipo: t.into(), nome: nome.into(), sigillo: SIGILLO.into(), dati, ..Default::default() });
            }
        }
        fatti
    }

    fn valori(&mut self, p: &mut Pezzo, n: Node, specie: &str) {
        let num = |s: &str| s.trim().trim_end_matches("dB").parse::<f32>().ok().filter(|v| v.is_finite());
        let mut leggi = |x: Node, attr: &str, quale: usize, par: Par, k: f32| {
            let v = |s: &str| s.split_whitespace().nth(quale).and_then(num).map(|v| v * k);
            let mut val = Valore { fisso: x.attribute(attr).and_then(v).unwrap_or(par.zero()), punti: Vec::new() };
            let anim = x.children().find(|c| c.has_tag_name("param") && c.attribute("name") == Some(attr));
            for q in anim.iter().flat_map(|a| a.descendants()).filter(|q| q.has_tag_name("keyframe")).take(10_000) {
                let (Some(t), Some(y)) = (di(q, "time"), q.attribute("value").and_then(v)) else { continue };
                if val.punti.last().is_none_or(|u| u.t < t) {
                    val.punti.push(Punto { t, v: y, come: if q.attribute("interp") == Some("linear") { Come::Dritto } else { Come::Piano } });
                }
            }
            p.valori.metti(par, val);
        };
        for x in n.children() {
            match (x.tag_name().name(), specie) {
                ("adjust-volume", "a") => leggi(x, "amount", 0, Par::Volume, 1.0),
                ("adjust-panner", "a") => leggi(x, "amount", 0, Par::Pan, 0.01),
                ("adjust-blend", "v") => leggi(x, "amount", 0, Par::Opacita, 1.0),
                ("adjust-transform", "v") => {
                    // La posizione è in centesimi di altezza, in su positiva.
                    leggi(x, "position", 0, Par::X, 0.01);
                    leggi(x, "position", 1, Par::Y, -0.01);
                    leggi(x, "scale", 0, Par::ScalaX, 1.0);
                    leggi(x, "scale", 1, Par::ScalaY, 1.0);
                    leggi(x, "rotation", 0, Par::Giro, -1.0);
                }
                ("adjust-crop", "v") => {
                    if let Some(t) = figlio(x, "trim-rect") {
                        for (attr, par) in [("left", Par::Sinistra), ("top", Par::Alto), ("right", Par::Destra), ("bottom", Par::Basso)] {
                            leggi(t, attr, 0, par, 0.01);
                        }
                    }
                }
                (t, _)
                    if t.starts_with("adjust-")
                        && !matches!(t, "adjust-volume" | "adjust-panner" | "adjust-blend" | "adjust-transform" | "adjust-crop" | "adjust-conform") =>
                {
                    self.r.perso("regolazione di Final Cut", t)
                }
                _ => {}
            }
        }
    }

    fn composto(&mut self, rif: &str, livello: u8) -> Id {
        let Some((&chiave, &m)) = self.risorse.get_key_value(rif) else { return 0 };
        if let Some(&id) = self.sequenze.get(chiave) {
            return id;
        }
        if livello >= 4 {
            return 0;
        }
        let Some(dentro) = figlio(m, "sequence").or_else(|| figlio(m, "multicam")) else { return 0 };
        let mut x = self.serie(dentro, m.attribute("name").unwrap_or(""));
        x.camere = dentro.has_tag_name("multicam");
        let camere = x.camere;
        let id = self.k.film.metti(x);
        self.sequenze.insert(chiave, id);
        let d = Dove { serie: id, base: 0, zero: 0, piano: 0, livello: livello + 1 };
        if camere {
            for (i, angolo) in dentro.children().filter(|n| n.has_tag_name("mc-angle")).enumerate().take(60) {
                self.riga(angolo, Dove { piano: i as i32, ..d });
            }
        } else if let Some(spina) = figlio(dentro, "spine") {
            self.riga(spina, Dove { zero: di(dentro, "tcStart").unwrap_or(0), ..d });
        }
        id
    }

    fn serie(&self, s: Node, nome: &str) -> Serie {
        let f = s.attribute("format").and_then(|f| self.risorse.get(f).copied());
        let (fps, larga, alta) = f.map_or((Cadenza::default(), 1920, 1080), formato);
        let hz = match s.attribute("audioRate") {
            Some("44.1k") => 44100,
            Some("96k") => 96000,
            _ => 48000,
        };
        Serie { nome: nome.into(), fps, larga, alta, hz, tc: di(s, "tcStart").unwrap_or(0), df: s.attribute("tcFormat") == Some("DF"), ..Default::default() }
    }
}

pub fn leggi(nome: &str, testo: &str) -> Result<(Film, Resoconto), Errore> {
    let testo = testo.trim_start_matches('\u{feff}');
    let doc = apri(testo)?;
    let radice = doc.root_element();
    let risorse: BTreeMap<&str, Node> =
        figlio(radice, "resources").into_iter().flat_map(|r| r.children()).filter_map(|n| Some((n.attribute("id")?, n))).collect();
    // I progetti; senza, le clip sciolte di un evento.
    let fuori = |n: &Node| !n.ancestors().any(|a| a.has_tag_name("resources"));
    let sequenze: Vec<Node> = radice.descendants().filter(|n| n.has_tag_name("sequence") && fuori(n)).take(100).collect();
    let nome_di = |s: Node| s.parent().and_then(|p| p.attribute("name")).unwrap_or(nome).to_string();
    let mut l = Lettore { k: Cantiere::nuovo(nome, Serie::default()), r: Resoconto::default(), testo, risorse, sequenze: BTreeMap::new(), pezzi: 0 };
    let principale = l.k.serie;
    for (i, s) in sequenze.iter().enumerate() {
        let x = l.serie(*s, &nome_di(*s));
        let id = if i == 0 {
            if let Some(q) = l.k.film.cambia::<Serie>(principale) {
                *q = x;
            }
            principale
        } else {
            l.k.film.metti(x)
        };
        if let Some(spina) = figlio(*s, "spine") {
            let zero = di(*s, "tcStart").unwrap_or(0);
            l.riga(spina, Dove { serie: id, base: 0, zero, piano: 0, livello: 0 });
        }
    }
    if sequenze.is_empty() {
        // Niente progetto: le clip una dopo l'altra.
        let clip: Vec<Node> = radice
            .descendants()
            .filter(|n| matches!(n.tag_name().name(), "asset-clip" | "clip" | "mc-clip" | "ref-clip" | "sync-clip") && fuori(n))
            .filter(|n| !n.ancestors().skip(1).any(|a| a.has_tag_name("clip")))
            .take(MASSIMO)
            .collect();
        if clip.is_empty() {
            return Err(Errore::Rotto("nell'FCPXML non c'è né un progetto né una clip".into()));
        }
        l.r.vicino("nessun progetto: le clip in fila", nome);
        let mut a = 0;
        for c in clip {
            let lungo = di(c, "duration").unwrap_or(0);
            l.elemento(c, a, lungo, Dove { serie: principale, base: a, zero: 0, piano: 0, livello: 0 });
            a += lungo.max(0);
        }
    }
    Ok((l.k.chiudi(), l.r))
}

struct Scrittore<'a> {
    film: &'a Film,
    r: Resoconto,
    /// Le risorse già scritte: formati, riprese e sigilli.
    risorse: String,
    fatte: Vec<String>,
}

impl Scrittore<'_> {
    fn formato(&mut self, c: Cadenza, larga: u32, alta: u32) -> String {
        let id = format!("f{}_{}_{larga}_{alta}", c.n, c.d);
        if !self.fatte.contains(&id) {
            let _ = writeln!(self.risorse, "<format id=\"{id}\" frameDuration=\"{}\" width=\"{larga}\" height=\"{alta}\"/>", scrivi_tempo(c.fot()));
            self.fatte.push(id.clone());
        }
        id
    }

    fn asset(&mut self, id: Id, x: &Ripresa, c: Cadenza, s: &Serie) -> String {
        let a = format!("r{id}");
        if !self.fatte.contains(&a) {
            self.fatte.push(a.clone());
            let video = x.larga > 0;
            let f = if video { self.formato(if x.fps.n == 0 { c } else { x.fps }, x.larga, x.alta.max(1)) } else { self.formato(c, s.larga, s.alta) };
            let _ = write!(
                self.risorse,
                "<asset id=\"{a}\" name=\"{}\" start=\"{}\" duration=\"{}\" format=\"{f}\"",
                fuga(&x.nome),
                scrivi_tempo(x.tc),
                scrivi_tempo(x.lunga)
            );
            let _ = write!(self.risorse, " hasVideo=\"{}\" hasAudio=\"{}\"", video as u8, (x.canali > 0) as u8);
            if x.canali > 0 {
                let _ = write!(self.risorse, " audioChannels=\"{}\" audioRate=\"{}\"", x.canali, if x.hz == 0 { s.hz } else { x.hz });
            }
            let _ = writeln!(self.risorse, "><media-rep kind=\"original-media\" src=\"{}\"/></asset>", fuga(&url(&x.file)));
        }
        a
    }

    /// Una sequenza dentro un'altra, fra le risorse.
    fn composto(&mut self, serie: Id, livello: u8) -> String {
        let id = format!("m{serie}");
        if !self.fatte.contains(&id) {
            self.fatte.push(id.clone());
            let x = self.film.get::<Serie>(serie).cloned().unwrap_or_default();
            let f = self.formato(x.fps, x.larga, x.alta);
            let riga = self.spina(serie, &x, livello);
            let _ = writeln!(
                self.risorse,
                "<media id=\"{id}\" name=\"{}\"><sequence format=\"{f}\" tcStart=\"{}\"><spine>\n{riga}</spine></sequence></media>",
                fuga(&x.nome),
                scrivi_tempo(x.tc)
            );
        }
        id
    }

    fn valori(&self, o: &mut String, p: &Pezzo, video: bool, audio: bool) {
        let v = |q: Par| p.valori.di(q);
        // Un elemento con uno o due numeri per attributo, fermo o coi punti.
        let mut uno = |tag: &str, attr: &str, pp: &[(Par, f32)], unita: &str| {
            if pp.iter().all(|(q, _)| v(*q).is_none()) {
                return;
            }
            let testo = |t: Option<Tempo>| {
                pp.iter()
                    .map(|(q, k)| format!("{}{unita}", t.map_or_else(|| v(*q).map_or(q.zero(), |x| x.fisso), |t| p.valori.a(*q, t)) * k))
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            let mut quando: Vec<(Tempo, Come)> = pp.iter().filter_map(|(q, _)| v(*q)).flat_map(|x| x.punti.iter().map(|k| (k.t, k.come))).collect();
            quando.sort_by_key(|x| x.0);
            quando.dedup_by_key(|x| x.0);
            let _ = write!(o, "<{tag} {attr}=\"{}\"", testo(None));
            if quando.is_empty() {
                o.push_str("/>");
                return;
            }
            let _ = write!(o, "><param name=\"{attr}\"><keyframeAnimation>");
            for (t, come) in quando {
                let come = if come == Come::Dritto { " interp=\"linear\"" } else { "" };
                let _ = write!(o, "<keyframe time=\"{}\" value=\"{}\"{come}/>", scrivi_tempo(t), testo(Some(t)));
            }
            let _ = write!(o, "</keyframeAnimation></param></{tag}>");
        };
        if audio {
            uno("adjust-volume", "amount", &[(Par::Volume, 1.0)], "dB");
            uno("adjust-panner", "amount", &[(Par::Pan, 100.0)], "");
        }
        if video {
            uno("adjust-blend", "amount", &[(Par::Opacita, 1.0)], "");
            // Gli attributi insieme, fermi: i punti si scrivono solo se è uno.
            let moto = [
                ("position", &[(Par::X, 100.0), (Par::Y, -100.0)][..]),
                ("scale", &[(Par::ScalaX, 1.0), (Par::ScalaY, 1.0)]),
                ("rotation", &[(Par::Giro, -1.0)]),
            ];
            if moto.iter().any(|m| m.1.iter().any(|(q, _)| v(*q).is_some())) {
                o.push_str("<adjust-transform");
                for (attr, pp) in moto {
                    let t: Vec<String> = pp.iter().map(|(q, k)| format!("{}", v(*q).map_or(q.zero(), |x| x.a(p.da)) * k)).collect();
                    let _ = write!(o, " {attr}=\"{}\"", t.join(" "));
                }
                o.push('>');
                for (attr, pp) in moto {
                    let mut quando: Vec<Tempo> = pp.iter().filter_map(|(q, _)| v(*q)).flat_map(|x| x.punti.iter().map(|k| k.t)).collect();
                    quando.sort_unstable();
                    quando.dedup();
                    if quando.is_empty() {
                        continue;
                    }
                    let _ = write!(o, "<param name=\"{attr}\"><keyframeAnimation>");
                    for t in quando {
                        let val: Vec<String> = pp.iter().map(|(q, k)| format!("{}", p.valori.a(*q, t) * k)).collect();
                        let _ = write!(o, "<keyframe time=\"{}\" value=\"{}\"/>", scrivi_tempo(t), val.join(" "));
                    }
                    o.push_str("</keyframeAnimation></param>");
                }
                o.push_str("</adjust-transform>");
            }
            let tagli = [("left", Par::Sinistra), ("top", Par::Alto), ("right", Par::Destra), ("bottom", Par::Basso)];
            if tagli.iter().any(|(_, q)| v(*q).is_some()) {
                o.push_str("<adjust-crop mode=\"trim\"><trim-rect");
                for (attr, q) in tagli {
                    let _ = write!(o, " {attr}=\"{}\"", p.valori.a(q, p.da) * 100.0);
                }
                o.push_str("/></adjust-crop>");
            }
        }
    }
}

/// Un elemento da scrivere: un pezzo (col suo suono, se è legato e uguale) o un buco.
#[derive(Clone, Copy)]
struct Elemento<'a> {
    a: Tempo,
    lungo: Tempo,
    piano: i32,
    id: Id,
    p: Option<&'a Pezzo>,
    video: bool,
    audio: bool,
}

impl Scrittore<'_> {
    /// Il tempo dell'elemento nel suo genitore, `dentro` è ciò che gli sta attaccato.
    fn elemento(&mut self, o: &mut String, e: &Elemento, offset: Tempo, dentro: &str, s: &Serie, livello: u8) {
        let film = self.film;
        let lane = if e.piano != 0 { format!(" lane=\"{}\"", e.piano) } else { String::new() };
        let Some(p) = e.p else {
            let _ = writeln!(o, "<gap name=\"Gap\" offset=\"{}\" duration=\"{}\" start=\"0s\">{dentro}</gap>", scrivi_tempo(offset), scrivi_tempo(e.lungo));
            return;
        };
        let ripresa = film.get::<Ripresa>(p.fonte);
        let tc = ripresa.map_or(0, |x| x.tc);
        let (tag, rif, extra) = match ripresa {
            Some(x) => {
                let r = self.asset(p.fonte, x, s.fps, s);
                let solo = match (e.video, e.audio) {
                    (true, false) if x.canali > 0 => " srcEnable=\"video\"",
                    (false, true) if x.larga > 0 => " srcEnable=\"audio\"",
                    _ => "",
                };
                ("asset-clip", format!(" ref=\"{r}\""), String::from(solo))
            }
            None if p.genera == "titolo" => ("title", " ref=\"titolo\"".into(), String::new()),
            None if livello < 4 && film.get::<Serie>(p.fonte).is_some() => {
                let solo = match (e.video, e.audio) {
                    (true, false) => " srcEnable=\"video\"",
                    (false, true) => " srcEnable=\"audio\"",
                    _ => "",
                };
                ("ref-clip", format!(" ref=\"{}\"", self.composto(p.fonte, livello + 1)), solo.into())
            }
            None => {
                self.r.perso("colore, barre o velo: resta un buco", &p.nome);
                let _ = writeln!(
                    o,
                    "<gap name=\"{}\"{lane} offset=\"{}\" duration=\"{}\" start=\"0s\">{dentro}</gap>",
                    fuga(&p.nome),
                    scrivi_tempo(offset),
                    scrivi_tempo(e.lungo)
                );
                return;
            }
        };
        if tag == "title" && !self.fatte.iter().any(|x| x == "titolo") {
            self.fatte.push("titolo".into());
            self.risorse.push_str(
                "<effect id=\"titolo\" name=\"Basic Title\" uid=\".../Titles.localized/Bumper:Opener.localized/Basic Title.localized/Basic Title.moti\"/>\n",
            );
        }
        self.r.pezzi += 1;
        let start = inizio(p, tc);
        let nome = if p.nome.is_empty() { ripresa.map_or("", |x| &x.nome) } else { &p.nome };
        let acceso = if p.spento { " enabled=\"0\"" } else { "" };
        let _ = write!(
            o,
            "<{tag}{rif}{lane} name=\"{}\" offset=\"{}\" duration=\"{}\" start=\"{}\"{extra}{acceso}>",
            fuga(nome),
            scrivi_tempo(offset),
            scrivi_tempo(e.lungo),
            scrivi_tempo(start)
        );
        if tag == "title" {
            let _ = write!(o, "<text><text-style ref=\"ts{}\">{}</text-style></text><text-style-def id=\"ts{}\"><text-style font=\"Helvetica\" fontSize=\"63\"/></text-style-def>", e.id, fuga(&p.testo), e.id);
        }
        // Velocità: la timeMap, in tempo della ripresa.
        let corsa = p.quando(p.fine()) - p.quando(p.a);
        if !p.velocita.0.is_empty() && (corsa != p.lungo || p.velocita.0.len() > 2 || p.quando(p.a) != p.da) {
            o.push_str("<timeMap>");
            for (t, v) in &p.velocita.0 {
                let _ = write!(o, "<timept time=\"{}\" value=\"{}\" interp=\"linear\"/>", scrivi_tempo(*t), scrivi_tempo(v + tc));
            }
            o.push_str("</timeMap>");
        }
        // Il suono legato ha i suoi valori.
        self.valori(o, p, e.video, false);
        let suono = film.tutti::<Pezzo>().find(|(i, q)| e.video && e.audio && *i != e.id && q.lega == p.lega && p.lega != 0).map(|x| x.1);
        if e.audio {
            self.valori(o, suono.unwrap_or(p), false, true);
        }
        o.push_str(dentro);
        for (_, g) in film.tutti::<Segno>().filter(|(_, g)| g.su == e.id) {
            let fatto = if g.fatto { " completed=\"1\"" } else { "" };
            let _ = write!(
                o,
                "<marker start=\"{}\" duration=\"{}\" value=\"{}\" note=\"{}\"{fatto}/>",
                scrivi_tempo(g.a + tc),
                scrivi_tempo(g.lungo.max(s.fps.fot())),
                fuga(&g.nome),
                fuga(&g.nota)
            );
        }
        for (_, f) in film.tutti::<Effetto>().filter(|(_, f)| f.su == e.id) {
            match f.dati.split_once('\n') {
                Some((risorsa, el)) if f.sigillo == SIGILLO => {
                    if !risorsa.is_empty() && !self.fatte.iter().any(|x| x == risorsa) {
                        self.fatte.push(risorsa.into());
                        self.risorse.push_str(risorsa);
                        self.risorse.push('\n');
                    }
                    o.push_str(el);
                }
                _ => self.r.perso("effetto", if f.nome.is_empty() { &f.tipo } else { &f.nome }),
            }
        }
        let _ = writeln!(o, "</{tag}>");
    }
}

/// Lo `start` che si scrive: con la velocità cambiata è il tempo prima della `timeMap`.
fn inizio(p: &Pezzo, tc: Tempo) -> Tempo {
    let corsa = p.quando(p.fine()) - p.quando(p.a);
    if !p.velocita.0.is_empty() && (corsa != p.lungo || p.velocita.0.len() > 2 || p.quando(p.a) != p.da) {
        p.da
    } else {
        p.da + tc
    }
}

impl Scrittore<'_> {
    /// La riga di una sequenza: la prima traccia video, coi buchi; tutto il resto le si attacca.
    fn spina(&mut self, serie: Id, x: &Serie, livello: u8) -> String {
        let film = self.film;
        let (mut spina, mut altri): (Vec<Elemento>, Vec<Elemento>) = (Vec::new(), Vec::new());
        let tracce = film.tracce(serie);
        let prima = tracce.iter().filter(|t| t.1.specie == "v").min_by_key(|t| (t.1.posto, t.0)).map(|t| t.0);
        let mut suoni = tracce.iter().filter(|t| t.1.specie == "a").collect::<Vec<_>>();
        suoni.sort_by_key(|t| (t.1.posto, t.0));
        let mut video = tracce.iter().filter(|t| t.1.specie == "v").collect::<Vec<_>>();
        video.sort_by_key(|t| (t.1.posto, t.0));
        for (tid, tr) in video {
            let principale = Some(*tid) == prima;
            for (id, p) in film.fila(*tid) {
                let e = Elemento { a: p.a, lungo: p.lungo, piano: if principale { 0 } else { tr.posto.max(1) }, id, p: Some(p), video: true, audio: false };
                if principale {
                    spina.push(e)
                } else {
                    altri.push(e)
                }
            }
        }
        for (tid, tr) in suoni {
            for (id, p) in film.fila(*tid) {
                // Il suono uguale alla sua immagine sta nello stesso elemento.
                let gemello = spina.iter_mut().chain(&mut altri).find(|e| {
                    e.video
                        && !e.audio
                        && p.lega != 0
                        && e.piano == if e.piano == 0 { -tr.posto } else { tr.posto + 1 }
                        && e.p.is_some_and(|q| q.lega == p.lega && (q.a, q.lungo, q.da, q.fonte, &q.velocita) == (p.a, p.lungo, p.da, p.fonte, &p.velocita))
                });
                match gemello {
                    Some(e) => e.audio = true,
                    None => altri.push(Elemento { a: p.a, lungo: p.lungo, piano: -(tr.posto.max(0) + 1), id, p: Some(p), video: false, audio: true }),
                }
            }
        }
        let nome = x.nome.as_str();
        if tracce.iter().any(|t| t.1.specie == "t" && !film.fila(t.0).is_empty()) {
            self.r.perso("sottotitoli", nome);
        }
        // I buchi della riga principale, fino in fondo.
        spina.sort_by_key(|e| e.a);
        let fine = film.lunga(serie);
        let mut piena = Vec::new();
        let mut t = 0;
        let buco = |a: Tempo, z: Tempo| Elemento { a, lungo: z - a, piano: 0, id: 0, p: None, video: false, audio: false };
        for e in spina {
            if e.a > t {
                piena.push(buco(t, e.a));
            }
            t = e.a + e.lungo;
            piena.push(e);
        }
        if fine > t {
            piena.push(buco(t, fine));
        }
        let mut riga = String::new();
        // Chi è unito da un passaggio va insieme, in una riga sua.
        let entra = |id| film.tutti::<Passaggio>().find(|(_, q)| q.entra == id && id != 0).map(|x| x.1);
        let esce = |id| film.tutti::<Passaggio>().find(|(_, q)| q.esce == id && q.entra == 0 && id != 0).map(|x| x.1);
        let passa = |o: &mut String, q: &Passaggio, taglio: Tempo| {
            let nome = match q.tipo.as_str() {
                "dissolvenza" => "Cross Dissolve",
                "tendina" => "Wipe",
                altro => altro,
            };
            let _ = writeln!(
                o,
                "<transition name=\"{}\" offset=\"{}\" duration=\"{}\"/>",
                fuga(nome),
                scrivi_tempo(taglio - q.avanti),
                scrivi_tempo(q.avanti + q.dopo)
            );
        };
        let mut catene: Vec<Vec<&Elemento>> = Vec::new();
        for e in &altri {
            let prima = entra(e.id).map(|q| q.esce);
            match catene.iter_mut().find(|c| c.last().is_some_and(|u| Some(u.id) == prima)) {
                Some(c) => c.push(e),
                None => catene.push(alloc::vec![e]),
            }
        }
        for e in &piena {
            // Gli attaccati stanno nel tempo di chi li porta.
            let inizio_e =
                e.p.filter(|p| film.get::<Ripresa>(p.fonte).is_some() || p.genera == "titolo" || film.get::<Serie>(p.fonte).is_some())
                    .map_or(0, |p| inizio(p, film.get::<Ripresa>(p.fonte).map_or(0, |r| r.tc)));
            let mut dentro = String::new();
            for c in catene.iter().filter(|c| e.a <= c[0].a && c[0].a < e.a + e.lungo) {
                let (testa, offset) = (c[0], inizio_e + c[0].a - e.a);
                if c.len() == 1 && entra(testa.id).is_none() && esce(testa.id).is_none() {
                    self.elemento(&mut dentro, testa, offset, "", x, livello);
                    continue;
                }
                let _ = writeln!(dentro, "<spine lane=\"{}\" offset=\"{}\">", testa.piano, scrivi_tempo(offset));
                let mut t = testa.a;
                for a in c {
                    if a.a > t {
                        let _ = writeln!(dentro, "<gap name=\"Gap\" offset=\"{}\" duration=\"{}\"/>", scrivi_tempo(t - testa.a), scrivi_tempo(a.a - t));
                    }
                    t = a.a + a.lungo;
                    if let Some(q) = entra(a.id) {
                        passa(&mut dentro, q, a.a - testa.a);
                    }
                    self.elemento(&mut dentro, &Elemento { piano: 0, ..**a }, a.a - testa.a, "", x, livello);
                    if let Some(q) = esce(a.id) {
                        passa(&mut dentro, q, t - testa.a);
                    }
                }
                dentro.push_str("</spine>\n");
            }
            if let Some(q) = entra(e.id) {
                passa(&mut riga, q, x.tc + e.a);
            }
            self.elemento(&mut riga, e, x.tc + e.a, &dentro, x, livello);
            if let Some(q) = esce(e.id) {
                passa(&mut riga, q, x.tc + e.a + e.lungo);
            }
        }
        if film.tutti::<Segno>().any(|(_, g)| g.su == serie) {
            self.r.vicino("segni della sequenza attaccati al primo elemento", nome);
            if let Some(primo) = piena.first() {
                // Nel tempo del primo elemento.
                let zero = primo.p.map_or(0, |p| inizio(p, film.get::<Ripresa>(p.fonte).map_or(0, |r| r.tc)));
                let m: String = film
                    .tutti::<Segno>()
                    .filter(|(_, g)| g.su == serie)
                    .map(|(_, g)| {
                        format!(
                            "<marker start=\"{}\" duration=\"{}\" value=\"{}\" note=\"{}\"/>",
                            scrivi_tempo(zero + g.a - primo.a),
                            scrivi_tempo(g.lungo.max(x.fps.fot())),
                            fuga(&g.nome),
                            fuga(&g.nota)
                        )
                    })
                    .collect();
                let chiuso = match primo.p {
                    Some(p) if film.get::<Ripresa>(p.fonte).is_some() => "</asset-clip>",
                    Some(p) if p.genera == "titolo" => "</title>",
                    Some(_) => "</ref-clip>",
                    None => "</gap>",
                };
                if let Some(i) = riga.find(chiuso) {
                    riga.insert_str(i, &m);
                }
            }
        }
        riga
    }
}

pub fn scrivi(film: &Film, serie: Id) -> (String, Resoconto) {
    let mut s = Scrittore { film, r: Resoconto::default(), risorse: String::new(), fatte: Vec::new() };
    let x = film.get::<Serie>(serie).cloned().unwrap_or_default();
    let nome = if x.nome.is_empty() { film.get::<Titolo>(TITOLO).map_or("", |t| &t.nome) } else { &x.nome };
    let formato = s.formato(x.fps, x.larga, x.alta);
    let riga = s.spina(serie, &x, 0);
    let fine = film.lunga(serie);
    let o = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE fcpxml>\n<fcpxml version=\"1.10\">\n<resources>\n{}</resources>\n<library><event name=\"{n}\"><project name=\"{n}\">\n<sequence format=\"{formato}\" duration=\"{}\" tcStart=\"{}\" tcFormat=\"{}\" audioLayout=\"stereo\" audioRate=\"{}\">\n<spine>\n{riga}</spine>\n</sequence></project></event></library>\n</fcpxml>\n",
        s.risorse,
        scrivi_tempo(fine),
        scrivi_tempo(x.tc),
        if x.df { "DF" } else { "NDF" },
        if x.hz == 44100 { "44.1k" } else { "48k" },
        n = fuga(nome),
    );
    (o, s.r)
}
