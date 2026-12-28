//! XML di Final Cut 7 (xmeml), quello che Premiere e Resolve leggono e scrivono. Il tempo è in fotogrammi; accanto a un
//! passaggio `start` o `end` valgono −1. I filtri che Moviola non ha restano come sigillo, con l'XML com'era.
use crate::cantiere::{base, leggi_tc, pezzo, Cantiere, MASSIMO};
use crate::xml::{apri, figlio, fuga, percorso, testo_di, url};
use crate::{Errore, Resoconto};
use alloc::{collections::BTreeMap, format, string::String, vec::Vec};
use core::fmt::Write;
use haiku_moviola::film::{Effetto, Passaggio, Pezzo, Ripresa, Segno, Serie, Titolo, Traccia, TITOLO};
use haiku_moviola::valori::{Come, Par, Punto, Valore};
use haiku_moviola::{Cadenza, Film, Id, Tempo};
use roxmltree::Node;

pub const SIGILLO: &str = "xmeml";

fn cadenza(n: Node) -> Option<Cadenza> {
    let b: u32 = testo_di(n, "rate/timebase").parse().ok().filter(|b| (1..=1000).contains(b))?;
    let ntsc = testo_di(n, "rate/ntsc").eq_ignore_ascii_case("true");
    Some(if ntsc { Cadenza { n: b * 1000, d: 1001 } } else { Cadenza { n: b, d: 1 } })
}
fn numero(n: Node, via: &str) -> Option<i64> {
    testo_di(n, via).parse::<f64>().ok().filter(|x| x.abs() < 1e10).map(|x| x as i64)
}
/// Il timecode di partenza, e se salta i numeri.
fn timecode(n: Node, c: Cadenza) -> (Tempo, bool) {
    let Some(t) = figlio(n, "timecode") else { return (0, false) };
    let c = cadenza(t).unwrap_or(c);
    let s = testo_di(t, "string");
    let df = testo_di(t, "displayformat") == "DF" || s.contains(';');
    (numero(t, "frame").map(|f| c.da(f)).or_else(|| leggi_tc(c, s)).unwrap_or(0), df)
}

struct Lettore<'a, 'i> {
    k: Cantiere,
    r: Resoconto,
    testo: &'i str,
    /// `file` e `sequence` si scrivono per intero una volta sola, poi si richiamano per `id`.
    file: BTreeMap<&'a str, Node<'a, 'i>>,
    sequenze: BTreeMap<&'a str, Id>,
    /// Dal `clipitem` al pezzo, per i legami.
    clip: BTreeMap<&'a str, Id>,
    legami: Vec<(Id, &'a str)>,
    pezzi: usize,
}

impl<'a, 'i> Lettore<'a, 'i> {
    fn ripresa(&mut self, f: Node<'a, 'i>, c: Cadenza) -> Id {
        let f = f.attribute("id").and_then(|id| self.file.get(id).copied()).unwrap_or(f);
        let chiave = f.attribute("id").unwrap_or_else(|| testo_di(f, "name"));
        self.k.ripresa(chiave, || {
            let fps = cadenza(f).unwrap_or(c);
            let via = percorso(testo_di(f, "pathurl"));
            let nome = testo_di(f, "name");
            Ripresa {
                nome: if nome.is_empty() { base(&via).into() } else { nome.into() },
                lunga: numero(f, "duration").map_or(0, |d| fps.da(d)),
                fps,
                larga: numero(f, "media/video/samplecharacteristics/width").unwrap_or(0) as u32,
                alta: numero(f, "media/video/samplecharacteristics/height").unwrap_or(0) as u32,
                canali: numero(f, "media/audio/channelcount").unwrap_or(0) as u32,
                hz: numero(f, "media/audio/samplecharacteristics/samplerate").unwrap_or(0) as u32,
                tc: timecode(f, fps).0,
                bobina: testo_di(f, "timecode/reel/name").into(),
                file: via,
                ..Default::default()
            }
        })
    }

    fn sequenza(&mut self, s: Node<'a, 'i>, id: Id, livello: u8) {
        let mut c = self.k.film.get::<Serie>(id).map_or_else(Cadenza::default, |x| x.fps);
        c = cadenza(s).unwrap_or(c);
        if let Some(media) = figlio(s, "media") {
            for (specie, tag) in [("v", "video"), ("a", "audio")] {
                let Some(m) = figlio(media, tag) else { continue };
                for (posto, t) in m.children().filter(|n| n.has_tag_name("track")).enumerate().take(64) {
                    self.traccia(t, id, specie, posto as i32, c, livello);
                }
            }
        }
        self.segni(s, id, c);
    }

    fn segni(&mut self, n: Node, su: Id, c: Cadenza) {
        for m in n.children().filter(|m| m.has_tag_name("marker")).take(10_000) {
            let (a, z) = (numero(m, "in").unwrap_or(0), numero(m, "out").unwrap_or(-1));
            let lungo = if z > a { c.da(z - a) } else { 0 };
            self.k.film.metti(Segno { su, a: c.da(a), lungo, nome: testo_di(m, "name").into(), nota: testo_di(m, "comment").into(), ..Default::default() });
        }
    }

    fn traccia(&mut self, t: Node<'a, 'i>, serie: Id, specie: &'static str, posto: i32, c: Cadenza, livello: u8) {
        let tr = self.k.traccia_di(serie, specie, posto);
        if testo_di(t, "enabled").eq_ignore_ascii_case("false") {
            if let Some(x) = self.k.film.cambia::<Traccia>(tr) {
                x.muta = true;
            }
        }
        // (inizio, taglio, fine, passaggio) del passaggio appena visto, e l'ultimo pezzo con la sua fine.
        let mut aperto: Option<(i64, i64, i64, Node)> = None;
        let mut ultimo: Option<(Id, i64)> = None;
        for n in t.children().filter(Node::is_element) {
            if self.pezzi >= MASSIMO {
                return self.r.perso("pezzi oltre il massimo", "");
            }
            if n.has_tag_name("transitionitem") {
                let (Some(a), Some(z)) = (numero(n, "start"), numero(n, "end")) else { continue };
                let taglio = match testo_di(n, "alignment") {
                    "start" | "start-black" => a,
                    "end" | "end-black" => z,
                    _ => a + (z - a) / 2,
                };
                aperto = Some((a, taglio, z, n));
                continue;
            }
            let genera = n.has_tag_name("generatoritem");
            if !genera && !n.has_tag_name("clipitem") {
                continue;
            }
            let nome = testo_di(n, "name");
            let (mut a, mut z) = (numero(n, "start").unwrap_or(-1), numero(n, "end").unwrap_or(-1));
            let mut dentro = numero(n, "in").unwrap_or(0);
            // Dopo un passaggio si entra sul taglio; prima di uno si esce sul taglio.
            let entra = (a < 0).then_some(aperto).flatten();
            if let Some((ta, taglio, ..)) = entra {
                (a, dentro) = (taglio, dentro + taglio - ta);
            }
            if z < 0 {
                // La fine la dice il passaggio che segue.
                z = n
                    .next_siblings()
                    .skip(1)
                    .find(|x| x.has_tag_name("transitionitem"))
                    .and_then(|x| {
                        let (ta, tz) = (numero(x, "start")?, numero(x, "end")?);
                        Some(match testo_di(x, "alignment") {
                            "start" | "start-black" => ta,
                            "end" | "end-black" => tz,
                            _ => ta + (tz - ta) / 2,
                        })
                    })
                    .unwrap_or(-1);
            }
            if a < 0 || z <= a {
                self.r.perso("pezzo senza posizione", nome);
                continue;
            }
            self.pezzi += 1;
            let lungo = c.da(z - a);
            let (mut fonte, mut velocita) = (0, 1.0f64);
            if let Some(f) = figlio(n, "file") {
                fonte = self.ripresa(f, c);
            } else if let Some(s) = figlio(n, "sequence") {
                fonte = self.annidata(s, c, livello);
                if fonte == 0 {
                    self.r.perso("sequenza dentro una sequenza", nome);
                }
            }
            let effetti: Vec<Node> = n.children().filter(|x| x.has_tag_name("filter")).collect();
            for f in &effetti {
                if testo_di(*f, "effect/effectid") == "timeremap" {
                    let v = valore_di(*f, "speed").and_then(|v| v.parse::<f64>().ok()).unwrap_or(100.0) / 100.0;
                    let indietro = valore_di(*f, "reverse").is_some_and(|v| v.eq_ignore_ascii_case("true"));
                    velocita = if indietro { -v.abs() } else { v };
                    if figlio(*f, "effect").is_some_and(|e| e.descendants().any(|d| d.has_tag_name("keyframe"))) {
                        self.r.vicino("velocità variabile resa costante", nome);
                    }
                }
            }
            // `in` è nel tempo già accelerato o rallentato.
            let corsa = (lungo as f64 * velocita) as Tempo;
            let mut da = (c.da(dentro) as f64 * velocita.abs()) as Tempo;
            if velocita < 0.0 {
                da = self.k.film.get::<Ripresa>(fonte).map_or(da - corsa, |x| (x.lunga - da).max(-corsa));
            }
            let mut p = pezzo(tr, c.da(a), lungo, da, corsa);
            p.fonte = fonte;
            p.nome = nome.into();
            p.spento = testo_di(n, "enabled").eq_ignore_ascii_case("false");
            if genera {
                p.genera = "titolo".into();
                p.testo = valore_di(n, "str").or_else(|| valore_di(n, "text")).unwrap_or_default().into();
                self.r.vicino("titolo: passa il testo, non l'aspetto", nome);
            }
            let larga = self.k.film.get::<Ripresa>(fonte).map_or(0, |x| x.larga);
            let alta = self.k.film.get::<Serie>(serie).map_or(1080, |x| x.alta.max(1));
            let mut sigilli = Vec::new();
            for f in effetti {
                match testo_di(f, "effect/effectid") {
                    "timeremap" => {}
                    "audiolevels" => self.valore(&mut p, f, "level", Par::Volume, c, |v| 20.0 * libm::log10f(v.max(1e-5))),
                    "audiopan" => self.valore(&mut p, f, "pan", Par::Pan, c, |v| v),
                    "opacity" => self.valore(&mut p, f, "opacity", Par::Opacita, c, |v| v / 100.0),
                    "basic" => {
                        self.valore(&mut p, f, "scale", Par::ScalaX, c, |v| v / 100.0);
                        self.valore(&mut p, f, "scale", Par::ScalaY, c, |v| v / 100.0);
                        self.valore(&mut p, f, "rotation", Par::Giro, c, |v| v);
                        // Il centro è in misure della ripresa.
                        if let Some(v) = parametro(f, "center").and_then(|x| figlio(x, "value")) {
                            let n = |q| testo_di(v, q).parse::<f32>().unwrap_or(0.0);
                            let (w, h) = (if larga > 0 { larga as f32 } else { alta as f32 * 16.0 / 9.0 }, alta as f32);
                            p.valori.fissa(Par::X, n("horiz") * w / h);
                            p.valori.fissa(Par::Y, n("vert"));
                        }
                    }
                    _ => sigilli.push(f),
                }
            }
            let id = self.k.film.metti(p);
            for (posto, f) in sigilli.into_iter().enumerate() {
                let nome = testo_di(f, "effect/name");
                self.r.vicino("effetto tenuto com'era, qui non si vede", nome);
                let e = Effetto {
                    su: id,
                    posto: posto as i32,
                    tipo: testo_di(f, "effect/effectid").into(),
                    nome: nome.into(),
                    sigillo: SIGILLO.into(),
                    dati: self.testo[f.range()].into(),
                    ..Default::default()
                };
                self.k.film.metti(e);
            }
            self.r.pezzi += 1;
            self.segni(n, id, c);
            if let Some(q) = n.attribute("id") {
                self.clip.insert(q, id);
                for l in n.children().filter(|x| x.has_tag_name("link")).take(64) {
                    self.legami.push((id, testo_di(l, "linkclipref")));
                }
            }
            if let Some((ta, taglio, tz, x)) = entra {
                let esce = ultimo.filter(|u| u.1 == taglio).map_or(0, |u| u.0);
                self.passaggio(x, esce, id, c.da(taglio - ta), c.da(tz - taglio));
                aperto = None;
            }
            ultimo = Some((id, z));
        }
        // Un passaggio senza chi entra: la coda dell'ultimo.
        if let (Some((ta, taglio, tz, x)), Some(u)) = (aperto, ultimo) {
            if u.1 == taglio {
                self.passaggio(x, u.0, 0, c.da(taglio - ta), c.da(tz - taglio));
            }
        }
    }

    fn passaggio(&mut self, x: Node, esce: Id, entra: Id, avanti: Tempo, dopo: Tempo) {
        let nome = testo_di(x, "effect/name");
        let basso = nome.to_ascii_lowercase();
        let tipo = if basso.contains("dissolve") || basso.contains("cross fade") {
            if basso.contains("dip") {
                "nero"
            } else {
                "dissolvenza"
            }
        } else if basso.contains("wipe") {
            "tendina"
        } else {
            self.r.vicino("passaggio che qui non c'è", nome);
            nome
        };
        self.k.film.metti(Passaggio { esce, entra, avanti, dopo, tipo: tipo.into(), ..Default::default() });
    }

    fn annidata(&mut self, s: Node<'a, 'i>, c: Cadenza, livello: u8) -> Id {
        let chiave = s.attribute("id").unwrap_or("");
        if let Some(&id) = self.sequenze.get(chiave) {
            return id;
        }
        if livello >= 4 || figlio(s, "media").is_none() {
            return 0;
        }
        let mut x = self.k.film.get::<Serie>(self.k.serie).cloned().unwrap_or_default();
        (x.nome, x.fps, x.tc) = (testo_di(s, "name").into(), cadenza(s).unwrap_or(c), 0);
        let id = self.k.film.metti(x);
        if !chiave.is_empty() {
            self.sequenze.insert(chiave, id);
        }
        self.sequenza(s, id, livello + 1);
        id
    }

    fn valore(&mut self, p: &mut Pezzo, f: Node, nome: &str, par: Par, c: Cadenza, conv: impl Fn(f32) -> f32) {
        let Some(x) = parametro(f, nome) else { return };
        let n = |s: &str| s.parse::<f32>().ok().filter(|v| v.is_finite()).map(&conv);
        let mut v = Valore { fisso: n(testo_di(x, "value")).unwrap_or(par.zero()), punti: Vec::new() };
        for k in x.children().filter(|k| k.has_tag_name("keyframe")).take(10_000) {
            let (Some(w), Some(y)) = (numero(k, "when"), n(testo_di(k, "value"))) else { continue };
            let t = c.da(w);
            if v.punti.last().is_none_or(|u| u.t < t) {
                v.punti.push(Punto { t, v: y, come: Come::Dritto });
            }
        }
        p.valori.metti(par, v);
    }
}

fn parametro<'a, 'i>(f: Node<'a, 'i>, nome: &str) -> Option<Node<'a, 'i>> {
    f.descendants().find(|p| p.has_tag_name("parameter") && testo_di(*p, "parameterid") == nome)
}
fn valore_di<'a>(f: Node<'a, '_>, nome: &str) -> Option<&'a str> {
    parametro(f, nome).map(|p| testo_di(p, "value"))
}

pub fn leggi(nome: &str, testo: &str) -> Result<(Film, Resoconto), Errore> {
    let testo = testo.trim_start_matches('\u{feff}');
    let doc = apri(testo)?;
    let radice = doc.root_element();
    // La sequenza da montare è la prima che non sta dentro un'altra.
    let sequenze: Vec<Node> = radice.descendants().filter(|n| n.has_tag_name("sequence") && figlio(*n, "media").is_some()).collect();
    let fuori = |n: &&Node| !n.ancestors().skip(1).any(|a| a.has_tag_name("sequence"));
    let Some(prima) = sequenze.iter().find(fuori) else {
        return Err(Errore::Rotto("nell'XML non c'è una sequenza".into()));
    };
    let serie = |s: Node| {
        let c = cadenza(s).unwrap_or_default();
        let (tc, df) = timecode(s, c);
        let f = "media/video/format/samplecharacteristics/";
        Serie {
            nome: testo_di(s, "name").into(),
            fps: c,
            larga: numero(s, &format!("{f}width")).unwrap_or(1920) as u32,
            alta: numero(s, &format!("{f}height")).unwrap_or(1080) as u32,
            hz: numero(s, "media/audio/format/samplecharacteristics/samplerate").unwrap_or(48000) as u32,
            tc,
            df,
            ..Default::default()
        }
    };
    let mut l = Lettore {
        k: Cantiere::nuovo(nome, serie(*prima)),
        r: Resoconto::default(),
        testo,
        file: radice.descendants().filter(|n| n.has_tag_name("file") && n.has_children()).filter_map(|n| Some((n.attribute("id")?, n))).collect(),
        sequenze: BTreeMap::new(),
        clip: BTreeMap::new(),
        legami: Vec::new(),
        pezzi: 0,
    };
    let principale = l.k.serie;
    l.sequenza(*prima, principale, 0);
    for s in sequenze.iter().filter(fuori).skip(1).take(100) {
        let id = l.k.film.metti(serie(*s));
        l.sequenza(*s, id, 0);
    }
    // Immagine e suono legati: stesso numero.
    for (id, ref_) in core::mem::take(&mut l.legami) {
        let Some(&altro) = l.clip.get(ref_) else { continue };
        let di = |f: &Film, i| f.get::<Pezzo>(i).map_or(0, |p| p.lega);
        let lega = match (di(&l.k.film, id), di(&l.k.film, altro)) {
            (0, 0) => id.min(altro),
            (0, x) | (x, _) => x,
        };
        if altro != id {
            for i in [id, altro] {
                if let Some(p) = l.k.film.cambia::<Pezzo>(i) {
                    p.lega = lega;
                }
            }
        }
    }
    Ok((l.k.chiudi(), l.r))
}

struct Scrittore<'a> {
    film: &'a Film,
    r: Resoconto,
    o: String,
    scritti: Vec<Id>,
}

fn rate(c: Cadenza) -> String {
    format!("<rate><timebase>{}</timebase><ntsc>{}</ntsc></rate>", c.base(), if c.d == 1001 { "TRUE" } else { "FALSE" })
}

impl Scrittore<'_> {
    fn file(&mut self, id: Id, x: &Ripresa) {
        if self.scritti.contains(&id) {
            let _ = write!(self.o, "<file id=\"file-{id}\"/>");
            return;
        }
        self.scritti.push(id);
        let c = x.fps;
        let _ = write!(
            self.o,
            "<file id=\"file-{id}\"><name>{}</name><pathurl>{}</pathurl>{}<duration>{}</duration>",
            fuga(&x.nome),
            fuga(&url(&x.file)),
            rate(c),
            c.a(x.lunga)
        );
        let _ = write!(
            self.o,
            "<timecode>{}<string>{}</string><frame>{}</frame><displayformat>{}</displayformat>",
            rate(c),
            c.timecode(x.tc, c.salta()),
            c.a(x.tc),
            if c.salta() { "DF" } else { "NDF" }
        );
        if !x.bobina.is_empty() {
            let _ = write!(self.o, "<reel><name>{}</name></reel>", fuga(&x.bobina));
        }
        self.o.push_str("</timecode><media>");
        if x.larga > 0 {
            let _ = write!(self.o, "<video><samplecharacteristics><width>{}</width><height>{}</height></samplecharacteristics></video>", x.larga, x.alta);
        }
        if x.canali > 0 {
            let _ = write!(self.o, "<audio><channelcount>{}</channelcount></audio>", x.canali);
        }
        self.o.push_str("</media></file>");
    }

    fn filtro(&mut self, id: &str, nome: &str, par: &[(&str, &Valore)], c: Cadenza, conv: impl Fn(f32) -> f32) {
        let _ = write!(self.o, "<filter><effect><name>{nome}</name><effectid>{id}</effectid>");
        for (p, v) in par {
            let _ = write!(self.o, "<parameter><parameterid>{p}</parameterid><name>{p}</name><value>{}</value>", conv(v.a(v.punti.first().map_or(0, |k| k.t))));
            for k in &v.punti {
                let _ = write!(self.o, "<keyframe><when>{}</when><value>{}</value></keyframe>", c.a(k.t), conv(k.v));
            }
            self.o.push_str("</parameter>");
        }
        self.o.push_str("</effect></filter>");
    }

    fn segni(&mut self, su: Id, c: Cadenza) {
        for (_, g) in self.film.tutti::<Segno>().filter(|(_, g)| g.su == su) {
            let z = if g.lungo > 0 { c.a(g.a + g.lungo) } else { -1 };
            let _ = write!(self.o, "<marker><name>{}</name><comment>{}</comment><in>{}</in><out>{z}</out></marker>", fuga(&g.nome), fuga(&g.nota), c.a(g.a));
        }
    }

    fn passaggio(&mut self, q: &Passaggio, taglio: Tempo, c: Cadenza, suono: bool) {
        let allinea = if q.avanti == 0 {
            "start"
        } else if q.dopo == 0 {
            "end"
        } else {
            // L'XML 7 sa dire solo inizio, centro o fine.
            if c.a(taglio) != (c.a(taglio - q.avanti) + c.a(taglio + q.dopo)) / 2 {
                self.r.vicino("dissolvenza non centrata: il taglio va al centro", &q.tipo);
            }
            "center"
        };
        let nome = match q.tipo.as_str() {
            "dissolvenza" if suono => "Cross Fade (+3dB)",
            "dissolvenza" => "Cross Dissolve",
            "nero" => "Dip to Color Dissolve",
            "tendina" => "Edge Wipe",
            altro => altro,
        };
        let _ = write!(
            self.o,
            "<transitionitem><start>{}</start><end>{}</end><alignment>{allinea}</alignment>{}<effect><name>{}</name><effectid>{}</effectid><effecttype>transition</effecttype><mediatype>{}</mediatype></effect></transitionitem>",
            c.a(taglio - q.avanti),
            c.a(taglio + q.dopo),
            rate(c),
            fuga(nome),
            fuga(nome),
            if suono { "audio" } else { "video" }
        );
    }

    fn sequenza(&mut self, serie: Id, livello: u8) {
        let film = self.film;
        let s = film.get::<Serie>(serie).cloned().unwrap_or_default();
        let c = s.fps;
        let nome = if s.nome.is_empty() { film.get::<Titolo>(TITOLO).map_or("", |t| &t.nome) } else { &s.nome };
        let _ = write!(self.o, "<sequence id=\"sequence-{serie}\"><name>{}</name><duration>{}</duration>{}", fuga(nome), c.a(film.lunga(serie)), rate(c));
        let _ = write!(
            self.o,
            "<timecode>{}<string>{}</string><frame>{}</frame><displayformat>{}</displayformat></timecode><media>",
            rate(c),
            c.timecode(s.tc, s.df),
            c.a(s.tc),
            if s.df { "DF" } else { "NDF" }
        );
        for specie in ["v", "a"] {
            let _ = if specie == "v" {
                write!(
                    self.o,
                    "<video><format><samplecharacteristics>{}<width>{}</width><height>{}</height></samplecharacteristics></format>",
                    rate(c),
                    s.larga,
                    s.alta
                )
            } else {
                write!(self.o, "<audio><format><samplecharacteristics><samplerate>{}</samplerate></samplecharacteristics></format>", s.hz)
            };
            let mut tracce: Vec<(Id, &Traccia)> = film.tracce(serie).into_iter().filter(|t| t.1.specie == specie).collect();
            tracce.sort_by_key(|t| (t.1.posto, t.0));
            for (tid, tr) in tracce {
                self.o.push_str("<track>");
                for (id, p) in film.fila(tid) {
                    self.pezzo(id, p, &s, specie == "a", livello);
                }
                if tr.muta {
                    self.o.push_str("<enabled>FALSE</enabled>");
                }
                self.o.push_str("</track>");
            }
            self.o.push_str(if specie == "v" { "</video>" } else { "</audio>" });
        }
        self.o.push_str("</media>");
        self.segni(serie, c);
        self.o.push_str("</sequence>");
    }

    fn pezzo(&mut self, id: Id, p: &Pezzo, s: &Serie, suono: bool, livello: u8) {
        let (film, c) = (self.film, s.fps);
        let entra = film.tutti::<Passaggio>().find(|(_, q)| q.entra == id).map(|x| x.1);
        let esce = film.tutti::<Passaggio>().find(|(_, q)| q.esce == id).map(|x| x.1);
        if let Some(q) = entra {
            self.passaggio(q, p.a, c, suono);
        }
        let ripresa = film.get::<Ripresa>(p.fonte);
        let annidata = film.get::<Serie>(p.fonte).filter(|_| livello < 4);
        if ripresa.is_none() && annidata.is_none() {
            self.r.perso("pezzo senza ripresa (titolo, colore, velo)", &p.nome);
        } else {
            self.r.pezzi += 1;
            let corsa = p.quando(p.fine()) - p.quando(p.a);
            let velocita = corsa as f64 / p.lungo.max(1) as f64;
            let v = velocita.abs().max(1e-6);
            let mut media = p.quando(p.a);
            if velocita < 0.0 {
                media = ripresa.map_or(media + corsa, |x| x.lunga - media);
            }
            let avanti = entra.map_or(0, |q| q.avanti);
            let dentro = (media as f64 / v) as Tempo - avanti;
            let fuori = dentro + avanti + p.lungo + esce.map_or(0, |q| q.dopo);
            let (a, z) = (if entra.is_some() { -1 } else { c.a(c.posa(p.a)) }, if esce.is_some() { -1 } else { c.a(c.posa(p.fine())) });
            let nome = if p.nome.is_empty() { ripresa.map_or("", |x| &x.nome) } else { &p.nome };
            if c.posa(dentro) != dentro {
                self.r.vicino("inizio spostato di meno di un fotogramma", nome);
            }
            let _ = write!(
                self.o,
                "<clipitem id=\"clipitem-{id}\"><name>{}</name><enabled>{}</enabled>{}",
                fuga(nome),
                if p.spento { "FALSE" } else { "TRUE" },
                rate(c)
            );
            let _ = write!(self.o, "<start>{a}</start><end>{z}</end><in>{}</in><out>{}</out>", c.a(c.posa(dentro)), c.a(c.posa(fuori)));
            match ripresa {
                Some(x) => self.file(p.fonte, x),
                None => self.sequenza(p.fonte, livello + 1),
            }
            if corsa != p.lungo {
                let (percento, indietro) = (Valore { fisso: (v * 100.0) as f32, punti: Vec::new() }, velocita < 0.0);
                let _ = write!(
                    self.o,
                    "<filter><effect><name>Time Remap</name><effectid>timeremap</effectid><parameter><parameterid>speed</parameterid><value>{}</value></parameter><parameter><parameterid>reverse</parameterid><value>{}</value></parameter></effect></filter>",
                    percento.fisso,
                    if indietro { "TRUE" } else { "FALSE" }
                );
            }
            let val = |q: Par| p.valori.di(q);
            if let Some(x) = val(Par::Volume) {
                self.filtro("audiolevels", "Audio Levels", &[("level", x)], c, |v| libm::powf(10.0, v / 20.0));
            }
            if let Some(x) = val(Par::Pan) {
                self.filtro("audiopan", "Audio Pan", &[("pan", x)], c, |v| v);
            }
            if let Some(x) = val(Par::Opacita) {
                self.filtro("opacity", "Opacity", &[("opacity", x)], c, |v| v * 100.0);
            }
            let moto: Vec<(&str, &Valore)> =
                [("scale", val(Par::ScalaX)), ("rotation", val(Par::Giro))].into_iter().filter_map(|x| Some((x.0, x.1?))).collect();
            // La scala va in percento, il giro resta in gradi.
            for m in &moto {
                let k = if m.0 == "scale" { 100.0 } else { 1.0 };
                self.filtro("basic", "Basic Motion", &[*m], c, |v| v * k);
            }
            if val(Par::X).is_some() || val(Par::Y).is_some() {
                let w = ripresa.map_or(0, |x| x.larga);
                let w = if w > 0 { w as f32 } else { s.larga as f32 };
                let (x, y) = (p.valori.a(Par::X, p.da) * s.alta as f32 / w, p.valori.a(Par::Y, p.da));
                let _ = write!(self.o, "<filter><effect><name>Basic Motion</name><effectid>basic</effectid><parameter><parameterid>center</parameterid><value><horiz>{x}</horiz><vert>{y}</vert></value></parameter></effect></filter>");
            }
            if [Par::ScalaY, Par::PernoX, Par::PernoY, Par::Sinistra, Par::Alto, Par::Destra, Par::Basso]
                .into_iter()
                .any(|q| val(q).is_some() && (q != Par::ScalaY || val(q) != val(Par::ScalaX)))
            {
                self.r.perso("ritaglio, perno o scala non uguale sui due lati", nome);
            }
            for (_, e) in film.tutti::<Effetto>().filter(|(_, e)| e.su == id) {
                if e.sigillo == SIGILLO {
                    self.o.push_str(&e.dati);
                } else {
                    self.r.perso("effetto", if e.nome.is_empty() { &e.tipo } else { &e.nome });
                }
            }
            if p.lega != 0 {
                for (altro, _) in film.tutti::<Pezzo>().filter(|(_, q)| q.lega == p.lega) {
                    let _ = write!(self.o, "<link><linkclipref>clipitem-{altro}</linkclipref></link>");
                }
            }
            self.segni(id, c);
            self.o.push_str("</clipitem>");
        }
        if let Some(q) = esce.filter(|q| q.entra == 0) {
            self.passaggio(q, p.fine(), c, suono);
        }
    }
}

pub fn scrivi(film: &Film, serie: Id) -> (String, Resoconto) {
    let mut s = Scrittore {
        film,
        r: Resoconto::default(),
        o: "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE xmeml>\n<xmeml version=\"4\">".into(),
        scritti: Vec::new(),
    };
    s.sequenza(serie, 0);
    s.o.push_str("</xmeml>\n");
    (s.o, s.r)
}
