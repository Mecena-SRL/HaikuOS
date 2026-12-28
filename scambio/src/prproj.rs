//! Il progetto di Premiere (.prproj), in sola lettura: XML compresso con gzip, non documentato da Adobe. Gli oggetti
//! stanno tutti in cima e si richiamano per numero (`ObjectRef`) o per nome unico (`ObjectURef`). I percorsi nell'XML
//! sono quelli che legge py-premiere (MIT). Il tempo è nelle stesse tacche del film.
use crate::cantiere::{base, pezzo, Cantiere, MASSIMO};
use crate::xml::{apri, figlio, testo_di};
use crate::{Errore, Resoconto};
use alloc::{collections::BTreeMap, string::String, vec::Vec};
use haiku_moviola::film::{Effetto, Passaggio, Ripresa, Segno, Serie, Titolo, Traccia, TITOLO};
use haiku_moviola::{Cadenza, Film, Id, Tempo, SECONDO};
use roxmltree::Node;

/// Quanto può diventare il progetto scompresso.
const GRANDE: usize = 256 << 20;
const IMMAGINI: &str = "228cda18-3625-4d2d-951e-348879e4ed93";
const SUONO: &str = "80b8e3d5-6dca-4195-aefb-cb5f407ab009";

pub fn scomprimi(byte: &[u8]) -> Result<Vec<u8>, Errore> {
    let rotto = || Errore::Rotto("gzip".into());
    let flag = *byte.get(3).ok_or_else(rotto)?;
    let mut a = 10;
    if flag & 4 != 0 {
        a += 2 + u16::from_le_bytes([*byte.get(10).ok_or_else(rotto)?, *byte.get(11).ok_or_else(rotto)?]) as usize;
    }
    // Nome e commento finiscono con uno zero.
    for bit in [8, 16] {
        if flag & bit != 0 {
            a += byte.get(a..).and_then(|b| b.iter().position(|&c| c == 0)).ok_or_else(rotto)? + 1;
        }
    }
    a += if flag & 2 != 0 { 2 } else { 0 };
    miniz_oxide::inflate::decompress_to_vec_with_limit(byte.get(a..).ok_or_else(rotto)?, GRANDE).map_err(|_| rotto())
}

struct Lettore<'a, 'i> {
    numeri: BTreeMap<&'a str, Node<'a, 'i>>,
    nomi: BTreeMap<&'a str, Node<'a, 'i>>,
    testo: &'i str,
    k: Cantiere,
    r: Resoconto,
    sequenze: BTreeMap<&'a str, Id>,
}

/// Il nodo in fondo a `a/b/c`.
fn via<'a, 'i>(mut n: Node<'a, 'i>, percorso: &str) -> Option<Node<'a, 'i>> {
    for p in percorso.split('/') {
        n = figlio(n, p)?;
    }
    Some(n)
}
fn tacche(n: Node, percorso: &str) -> Option<i64> {
    testo_di(n, percorso).parse::<i64>().ok().filter(|t| t.unsigned_abs() < 31_000_000 * SECONDO as u64)
}
fn cadenza(durata: i64) -> Option<Cadenza> {
    (durata > SECONDO / 1001).then(|| {
        if SECONDO % durata == 0 {
            Cadenza { n: (SECONDO / durata) as u32, d: 1 }
        } else {
            Cadenza { n: ((SECONDO as i128 * 1001 + durata as i128 / 2) / durata as i128) as u32, d: 1001 }
        }
    })
}
/// `0,0,1920,1080`.
fn misure(s: &str) -> Option<(u32, u32)> {
    let mut v = s.split(',').skip(2).map(|x| x.trim().parse::<u32>().ok());
    Some((v.next()??, v.next()??))
}

impl<'a, 'i> Lettore<'a, 'i> {
    /// L'oggetto a cui rimanda l'elemento in fondo al percorso.
    fn segui(&self, n: Node<'a, 'i>, percorso: &str) -> Option<Node<'a, 'i>> {
        self.oggetto(via(n, percorso)?)
    }
    fn oggetto(&self, rimando: Node<'a, 'i>) -> Option<Node<'a, 'i>> {
        rimando.attribute("ObjectRef").and_then(|i| self.numeri.get(i)).or_else(|| rimando.attribute("ObjectURef").and_then(|u| self.nomi.get(u))).copied()
    }
    /// I rimandi dentro un elenco.
    fn elenco(&self, n: Node<'a, 'i>, percorso: &str) -> Vec<Node<'a, 'i>> {
        via(n, percorso).map_or_else(Vec::new, |x| x.children().filter(Node::is_element).take(MASSIMO).filter_map(|c| self.oggetto(c)).collect())
    }
    /// Il gruppo di tracce di una sequenza, per le immagini o il suono.
    fn gruppo(&self, s: Node<'a, 'i>, specie: &str) -> Option<Node<'a, 'i>> {
        let coppia = via(s, "TrackGroups")?.children().find(|c| testo_di(*c, "First") == specie)?;
        self.segui(coppia, "Second")
    }

    fn ripresa(&mut self, media: Node<'a, 'i>) -> Id {
        let chiave = media.attribute("ObjectUID").or_else(|| media.attribute("ObjectID")).unwrap_or("");
        let file = [testo_di(media, "ActualMediaFilePath"), testo_di(media, "FilePath")].into_iter().find(|s| !s.is_empty()).unwrap_or("");
        let video = self.segui(media, "VideoStream");
        let audio = self.segui(media, "AudioStream");
        let durata = video.and_then(|v| tacche(v, "Duration")).or_else(|| audio.and_then(|a| tacche(a, "Duration")));
        let fps = video.and_then(|v| tacche(v, "FrameRate")).and_then(cadenza);
        let (larga, alta) = video.and_then(|v| misure(testo_di(v, "FrameRect"))).unwrap_or((0, 0));
        // Per il suono `FrameRate` è la durata di un campione.
        let hz = audio.and_then(|a| tacche(a, "FrameRate")).filter(|t| *t > 0).map_or(0, |t| (SECONDO / t) as u32);
        let titolo = testo_di(media, "Title");
        self.k.ripresa(chiave, || Ripresa {
            nome: if titolo.is_empty() { base(file).into() } else { titolo.into() },
            file: file.into(),
            lunga: durata.unwrap_or(0),
            fps: fps.unwrap_or_default(),
            larga,
            alta,
            hz,
            ..Default::default()
        })
    }

    fn segni(&mut self, proprietario: Node<'a, 'i>, su: Id) {
        let Some(m) = self.segui(proprietario, "MarkerOwner/Markers") else { return };
        for x in self.elenco(m, "Markers").into_iter().take(10_000) {
            let Ok(v) = serde_json::from_str::<serde_json::Value>(testo_di(x, "DVAMarker")) else { continue };
            let v = &v["DVAMarker"];
            let s = |k: &str| String::from(v[k].as_str().unwrap_or(""));
            let t = |k: &str| v[k]["ticks"].as_i64().filter(|t| t.unsigned_abs() < 31_000_000 * SECONDO as u64).unwrap_or(0);
            self.k.film.metti(Segno { su, a: t("mStartTime"), lungo: t("mDuration"), nome: s("mName"), nota: s("mComment"), ..Default::default() });
        }
    }

    fn sequenza(&mut self, s: Node<'a, 'i>, id: Id, livello: u8) {
        let video = self.gruppo(s, IMMAGINI);
        let fps = video.and_then(|g| tacche(g, "TrackGroup/FrameRate")).and_then(cadenza).unwrap_or_default();
        let proprieta = |q: &str| via(s, "Node/Properties").map_or("", |p| testo_di(p, q));
        let n = |q: &str| proprieta(q).parse::<u32>().ok();
        let (larga, alta) = video
            .and_then(|g| misure(testo_di(g, "FrameRect")))
            .or_else(|| Some((n("MZ.Sequence.PreviewFrameSizeWidth")?, n("MZ.Sequence.PreviewFrameSizeHeight")?)))
            .unwrap_or((1920, 1080));
        let tc = proprieta("MZ.ZeroPoint").parse::<i64>().ok().filter(|t| t.unsigned_abs() < 31_000_000 * SECONDO as u64).unwrap_or(0);
        if let Some(x) = self.k.film.cambia::<Serie>(id) {
            // 102 e 106 sono i timecode che saltano i numeri.
            let df = matches!(n("MZ.Sequence.VideoTimeDisplayFormat"), Some(102 | 106));
            *x = Serie { nome: testo_di(s, "Name").into(), fps, larga, alta, hz: 48000, tc, df, ..Default::default() };
        }
        for (specie, lettera) in [(IMMAGINI, "v"), (SUONO, "a")] {
            let Some(g) = self.gruppo(s, specie) else { continue };
            for (posto, t) in self.elenco(g, "TrackGroup/Tracks").into_iter().take(99).enumerate() {
                self.traccia(t, id, lettera, posto as i32, livello);
            }
        }
        self.segni(s, id);
    }

    fn traccia(&mut self, t: Node<'a, 'i>, serie: Id, specie: &'static str, posto: i32, livello: u8) {
        let tr = self.k.traccia_di(serie, specie, posto);
        if testo_di(t, "ClipTrack/Track/IsMuted") == "true" {
            if let Some(x) = self.k.film.cambia::<Traccia>(tr) {
                x.muta = true;
            }
        }
        // Il pezzo che comincia e quello che finisce in un punto, per i passaggi.
        let (mut comincia, mut finisce) = (BTreeMap::<Tempo, Id>::new(), BTreeMap::<Tempo, Id>::new());
        for item in self.elenco(t, "ClipTrack/ClipItems/TrackItems") {
            if self.r.pezzi as usize >= MASSIMO {
                return self.r.perso("pezzi oltre il massimo", "");
            }
            let Some(x) = figlio(item, "ClipTrackItem") else { continue };
            let (a, z) = (tacche(x, "TrackItem/Start").unwrap_or(0), tacche(x, "TrackItem/End").unwrap_or(0));
            let sub = self.segui(x, "SubClip");
            let nome = sub.map_or("", |s| testo_di(s, "Name"));
            let Some(core) = sub.and_then(|s| self.segui(s, "Clip")).and_then(|c| figlio(c, "Clip")) else {
                self.r.perso("pezzo senza clip", nome);
                continue;
            };
            if a < 0 || z <= a {
                self.r.perso("pezzo senza posizione", nome);
                continue;
            }
            let sorgente = self.segui(core, "Source");
            let (mut fonte, mut genera) = (0, "");
            if let Some(m) = sorgente.and_then(|s| self.segui(s, "MediaSource/Media")) {
                fonte = self.ripresa(m);
            } else if let Some(q) = sorgente.and_then(|s| self.segui(s, "SequenceSource/Sequence")) {
                fonte = self.annidata(q, livello);
            }
            if fonte == 0 {
                genera = "titolo";
                self.r.vicino("titolo o grafica: passa il posto, non l'aspetto", nome);
            }
            let velocita = testo_di(core, "PlaybackSpeed").parse::<f64>().ok().filter(|v| v.abs() <= 1000.0).unwrap_or(1.0);
            let indietro = testo_di(core, "PlayBackwards") == "true";
            // `InPoint` è nel tempo già accelerato o rallentato.
            let dentro = (tacche(core, "InPoint").unwrap_or(0) as f64 * velocita.abs()) as Tempo;
            let lungo = z - a;
            let corsa = if velocita == 1.0 && !indietro { lungo } else { (lungo as f64 * velocita.abs()) as Tempo * if indietro { -1 } else { 1 } };
            let da = match self.k.film.get::<Ripresa>(fonte) {
                Some(r) if indietro => r.lunga - dentro,
                _ => dentro,
            };
            let mut p = pezzo(tr, a, lungo, da, corsa);
            (p.fonte, p.nome, p.genera, p.spento) = (fonte, nome.into(), genera.into(), testo_di(x, "IsMuted") == "true");
            let id = self.k.film.metti(p);
            self.r.pezzi += 1;
            comincia.insert(a, id);
            finisce.insert(z, id);
            self.segni(core, id);
            self.effetti(x, id);
        }
        for q in self.elenco(t, "ClipTrack/TransitionItems/TrackItems") {
            let Some(x) = figlio(q, "TransitionTrackItem") else { continue };
            let (a, z) = (tacche(x, "TrackItem/Start").unwrap_or(0), tacche(x, "TrackItem/End").unwrap_or(0));
            if a < 0 || z <= a {
                self.r.perso("passaggio senza posizione", "");
                continue;
            }
            // `Alignment` è quanto sta prima del taglio.
            let taglio = a.saturating_add(tacche(x, "Alignment").unwrap_or(0)).clamp(a, z);
            let (esce, entra) = (finisce.range(a..=z).next().map_or(0, |x| *x.1), comincia.range(a..=z).next().map_or(0, |x| *x.1));
            if esce == 0 && entra == 0 {
                continue;
            }
            let nome = testo_di(x, "MatchName");
            let basso = nome.to_ascii_lowercase();
            let tipo = if basso.contains("dip") {
                "nero"
            } else if basso.contains("dissolve") || basso.contains("fade") || basso.contains("crossfade") || basso.contains("constant") {
                "dissolvenza"
            } else if basso.contains("wipe") {
                "tendina"
            } else {
                self.r.vicino("passaggio che qui non c'è", nome);
                nome
            };
            self.k.film.metti(Passaggio { esce, entra, avanti: taglio - a, dopo: z - taglio, tipo: tipo.into(), ..Default::default() });
        }
    }

    /// Gli effetti aggiunti restano col loro nome e l'XML del componente.
    fn effetti(&mut self, item: Node<'a, 'i>, su: Id) {
        let Some(catena) = self.segui(item, "ComponentOwner/Components") else { return };
        for c in self.elenco(catena, "ComponentChain/Components").into_iter().take(64) {
            let nome = match testo_di(c, "MatchName") {
                "" => testo_di(c, "Component/DisplayName"),
                n => n,
            };
            // Movimento, opacità e volume di partenza ci sono sempre.
            if nome.is_empty()
                || nome.starts_with("AE.ADBE Motion")
                || nome.starts_with("AE.ADBE Opacity")
                || nome.contains("Volume")
                || nome.contains("Channel")
            {
                continue;
            }
            self.r.vicino("effetto tenuto col suo nome, qui non si vede", nome);
            self.k.film.metti(Effetto {
                su,
                tipo: nome.into(),
                nome: nome.into(),
                sigillo: "Premiere".into(),
                dati: self.testo[c.range()].into(),
                ..Default::default()
            });
        }
    }

    fn annidata(&mut self, q: Node<'a, 'i>, livello: u8) -> Id {
        let chiave = q.attribute("ObjectUID").unwrap_or("");
        if let Some(&id) = self.sequenze.get(chiave) {
            return id;
        }
        if livello >= 6 {
            return 0;
        }
        let id = self.k.film.metti(Serie::default());
        self.sequenze.insert(chiave, id);
        self.sequenza(q, id, livello + 1);
        id
    }
}

pub fn leggi(nome: &str, byte: &[u8]) -> Result<(Film, Resoconto), Errore> {
    // I progetti vecchi sono XML in chiaro.
    let xml = if byte.starts_with(&[0x1f, 0x8b]) { scomprimi(byte)? } else { byte.to_vec() };
    let testo = core::str::from_utf8(&xml).map_err(|_| Errore::Rotto("il progetto non è testo".into()))?;
    let doc = apri(testo)?;
    let radice = doc.root_element();
    if !radice.has_tag_name("PremiereData") {
        return Err(Errore::Rotto("non è un progetto di Premiere".into()));
    }
    let per = |a: &'static str| radice.children().filter_map(move |n| Some((n.attribute(a)?, n))).collect::<BTreeMap<_, _>>();
    let mut l = Lettore {
        numeri: per("ObjectID"),
        nomi: per("ObjectUID"),
        testo,
        k: Cantiere::nuovo(nome, Serie::default()),
        r: Resoconto::default(),
        sequenze: BTreeMap::new(),
    };
    let sequenze: Vec<Node> = radice.children().filter(|n| n.has_tag_name("Sequence") && figlio(*n, "TrackGroups").is_some()).take(1000).collect();
    if sequenze.is_empty() {
        return Err(Errore::Rotto("nel progetto non ci sono sequenze".into()));
    }
    for s in sequenze {
        let chiave = s.attribute("ObjectUID").unwrap_or("");
        if !l.sequenze.contains_key(chiave) {
            let id = if l.sequenze.is_empty() { l.k.serie } else { l.k.film.metti(Serie::default()) };
            l.sequenze.insert(chiave, id);
            l.sequenza(s, id, 0);
        }
    }
    let serie = crate::cantiere::principale(&l.k.film, l.sequenze.values().copied()).unwrap_or(l.k.serie);
    if let Some(t) = l.k.film.cambia::<Titolo>(TITOLO) {
        t.serie = serie;
    }
    Ok((l.k.chiudi(), l.r))
}
