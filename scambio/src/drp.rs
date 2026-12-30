//! Il progetto di DaVinci Resolve (.drp, .drt), in sola lettura: uno zip di XML, non documentato da Blackmagic. I campi
//! sono quelli visti nei progetti veri e nelle note di drpkit (MIT). Posizioni e durate sono in fotogrammi del
//! montaggio; l'ora di partenza è in secondi, i numeri con la virgola in esadecimale.
use crate::cantiere::{base, pezzo, principale, Cantiere, MASSIMO};
use crate::xml::{apri, figlio, testo_di};
use crate::{Errore, Resoconto};
use alloc::{borrow::Cow, collections::BTreeMap, string::String, vec::Vec};
use haiku_moviola::film::{Passaggio, Ripresa, Serie, Titolo, Traccia, TITOLO};
use haiku_moviola::{Cadenza, Film, Id, Tempo};
use roxmltree::{Document, Node};

/// Quanto può diventare il progetto scompresso.
const GRANDE: usize = 256 << 20;

/// I file dello zip che interessano: gli XML.
fn apri_zip(b: &[u8]) -> Option<Vec<(String, String)>> {
    let u16_a = |a: usize| Some(u16::from_le_bytes(b.get(a..a.checked_add(2)?)?.try_into().ok()?) as usize);
    let u32_a = |a: usize| Some(u32::from_le_bytes(b.get(a..a.checked_add(4)?)?.try_into().ok()?) as usize);
    // L'indice è in fondo; dopo può esserci un commento.
    let fine = (0..=b.len().checked_sub(22)?).rev().take(65_558).find(|&a| b[a..].starts_with(b"PK\x05\x06"))?;
    let (quanti, mut a) = (u16_a(fine + 10)?, u32_a(fine + 16)?);
    let (mut file, mut totale) = (Vec::new(), 0);
    for _ in 0..quanti {
        if !b.get(a..)?.starts_with(b"PK\x01\x02") {
            return None;
        }
        let (metodo, lungo, n, locale) = (u16_a(a + 10)?, u32_a(a + 20)?, u16_a(a + 28)?, u32_a(a + 42)?);
        let nome = String::from_utf8_lossy(b.get(a + 46..a + 46 + n)?).into_owned();
        a += 46 + n + u16_a(a + 30)? + u16_a(a + 32)?;
        if !nome.ends_with(".xml") {
            continue;
        }
        let da = locale.checked_add(30)?.checked_add(u16_a(locale + 26)? + u16_a(locale + 28)?)?;
        let dati = b.get(da..da.checked_add(lungo)?)?;
        let dati = match metodo {
            0 => dati.to_vec(),
            8 => miniz_oxide::inflate::decompress_to_vec_with_limit(dati, GRANDE - totale).ok()?,
            _ => return None,
        };
        totale += dati.len();
        if totale >= GRANDE {
            return None;
        }
        file.push((nome, xml_vero(&String::from_utf8_lossy(&dati)).into_owned()));
    }
    Some(file)
}

/// Resolve scrive nomi come `ListMgt::LmVersion`, che in XML non valgono: i due punti diventano trattini.
fn xml_vero(t: &str) -> Cow<'_, str> {
    if !t.contains("::") {
        return t.into();
    }
    let mut o = String::with_capacity(t.len());
    for (i, pezzo) in t.split('<').enumerate() {
        if i > 0 {
            o.push('<');
        }
        let nome = pezzo.find(|c: char| c.is_whitespace() || c == '>').unwrap_or(pezzo.len());
        o.push_str(&pezzo[..nome].replace("::", "--"));
        o.push_str(&pezzo[nome..]);
    }
    o.into()
}

/// Gli otto byte scritti in esadecimale all'inizio di `s`.
fn otto(s: &str) -> Option<[u8; 8]> {
    Some(u64::from_str_radix(s.get(..16)?, 16).ok()?.to_be_bytes())
}
fn virgola(s: &str) -> Option<f64> {
    otto(s).map(f64::from_le_bytes).filter(|x| x.is_finite())
}
/// `240`, oppure `240|frazione`.
fn fotogrammi(n: Node, nome: &str) -> i64 {
    testo_di(n, nome).split('|').next().unwrap_or("").parse::<i64>().unwrap_or(0).clamp(-10_000_000, 10_000_000)
}
fn cadenza(v: f64) -> Option<Cadenza> {
    (1.0..=1000.0).contains(&v).then(|| {
        if (v - libm::round(v)).abs() < 1e-6 {
            Cadenza { n: libm::round(v) as u32, d: 1 }
        } else {
            Cadenza { n: libm::round(v * 1.001) as u32 * 1000, d: 1001 }
        }
    })
}

struct Lettore<'a, 'i> {
    k: Cantiere,
    r: Resoconto,
    /// Sm2Sequence di ogni voce del contenitore che è un montaggio, col nome.
    montaggi: BTreeMap<&'a str, (Node<'a, 'i>, &'a str)>,
    tracce: BTreeMap<&'a str, Node<'a, 'i>>,
    /// Le tracce di ogni sequenza, nell'ordine in cui stanno.
    di_sequenza: BTreeMap<&'a str, Vec<&'a str>>,
    fatte: BTreeMap<&'a str, Id>,
}

impl<'a> Lettore<'a, '_> {
    /// Il montaggio della voce `voce` del contenitore.
    fn serie(&mut self, voce: &'a str, livello: u8) -> Id {
        if let Some(&s) = self.fatte.get(voce) {
            return s;
        }
        let Some(&(seq, nome)) = self.montaggi.get(voce) else { return 0 };
        if livello >= 6 {
            return 0;
        }
        let id = if self.fatte.is_empty() { self.k.serie } else { self.k.film.metti(Serie::default()) };
        self.fatte.insert(voce, id);
        let c = cadenza(virgola(testo_di(seq, "FrameRate")).unwrap_or(0.0)).unwrap_or_default();
        let ora = virgola(testo_di(seq, "MediaExtents")).filter(|s| (0.0..1e6).contains(s)).unwrap_or(0.0);
        let zero = libm::round(ora * c.n as f64 / c.d as f64) as i64;
        // Larghezza e altezza, in quest'ordine.
        let misure = otto(testo_di(seq, "Resolution")).zip(testo_di(seq, "Resolution").get(16..).and_then(otto));
        let (larga, alta) = misure.map_or((1920, 1080), |(l, a)| (u64::from_be_bytes(l).min(100_000) as u32, u64::from_be_bytes(a).min(100_000) as u32));
        if let Some(x) = self.k.film.cambia::<Serie>(id) {
            *x = Serie { nome: nome.into(), fps: c, larga, alta, hz: 48000, tc: c.da(zero), ..Default::default() };
        }
        let tracce = self.di_sequenza.get(seq.attribute("DbId").unwrap_or("")).cloned().unwrap_or_default();
        let (mut nv, mut na) = (0, 0);
        for t in tracce.into_iter().take(128) {
            let Some(&t) = self.tracce.get(t) else { continue };
            let (specie, conta) = if testo_di(t, "Type") == "1" { ("a", &mut na) } else { ("v", &mut nv) };
            let posto = *conta;
            *conta += 1;
            self.traccia(t, id, specie, posto, c, zero, livello);
        }
        id
    }

    #[allow(clippy::too_many_arguments)]
    fn traccia(&mut self, t: Node<'a, '_>, serie: Id, specie: &'static str, posto: i32, c: Cadenza, zero: i64, livello: u8) {
        let tr = self.k.traccia_di(serie, specie, posto);
        let spenta = |n: Node| testo_di(n, "Flags").parse::<i64>().is_ok_and(|f| f & 2 != 0);
        if spenta(t) {
            if let Some(x) = self.k.film.cambia::<Traccia>(tr) {
                x.muta = true;
            }
        }
        let (mut comincia, mut finisce) = (BTreeMap::<Tempo, Id>::new(), BTreeMap::<Tempo, Id>::new());
        let voci = figlio(t, "Items").into_iter().flat_map(|i| i.children()).filter_map(|e| e.first_element_child());
        let (passaggi, pezzi): (Vec<_>, Vec<_>) = voci.take(MASSIMO).partition(|v| v.tag_name().name() == "Sm2TiTransition");
        for x in pezzi {
            if self.r.pezzi as usize >= MASSIMO {
                return self.r.perso("pezzi oltre il massimo", "");
            }
            let (a, lungo) = (fotogrammi(x, "Start") - zero, fotogrammi(x, "Duration"));
            let nome = testo_di(x, "Name");
            if a < 0 || lungo <= 0 {
                self.r.perso("pezzo senza posizione", nome);
                continue;
            }
            let (riferimento, file) = (testo_di(x, "MediaRef"), testo_di(x, "MediaFilePath"));
            let mappa = testo_di(x, "MediaTimemapBA");
            let mut fonte = self.serie(riferimento, livello + 1);
            if fonte == 0 && !(riferimento.is_empty() && file.is_empty()) {
                let fps = cadenza(virgola(testo_di(x, "MediaFrameRate")).unwrap_or(0.0)).unwrap_or(c);
                // `02` e la durata del file meno un fotogramma, in secondi.
                let durata = mappa.strip_prefix("02").and_then(otto).map(f64::from_be_bytes);
                let durata = durata.filter(|s| (0.0..1e6).contains(s)).map_or(0, |s| fps.da(libm::round(s * fps.n as f64 / fps.d as f64) as i64 + 1));
                let inizio = testo_di(x, "MediaStartTime").parse::<f64>().ok().filter(|s| (0.0..1e6).contains(s)).unwrap_or(0.0);
                let chiave = if riferimento.is_empty() { file } else { riferimento };
                fonte = self.k.ripresa(chiave, || Ripresa {
                    nome: if nome.is_empty() { base(file).into() } else { nome.into() },
                    file: file.into(),
                    lunga: durata,
                    fps,
                    tc: fps.da(libm::round(inizio * fps.n as f64 / fps.d as f64) as i64),
                    bobina: testo_di(x, "MediaReelNumber").into(),
                    ..Default::default()
                });
            }
            // Una mappa che non comincia con `02` è una curva di velocità, che non si sa leggere.
            if !mappa.is_empty() && !mappa.starts_with("02") {
                self.r.perso("velocità cambiata: il pezzo va a velocità normale", nome);
            }
            if figlio(x, "EffectFiltersBA").is_some_and(|e| e.text().is_some()) {
                self.r.vicino("volume, inquadratura ed effetti del pezzo non si leggono", "");
            }
            let dentro = fotogrammi(x, "In");
            let mut p = pezzo(tr, c.da(a), c.da(lungo), c.da(dentro), c.da(lungo));
            (p.fonte, p.nome, p.spento) = (fonte, nome.into(), spenta(x));
            if fonte == 0 {
                p.genera = "titolo".into();
                self.r.vicino("titolo o grafica: passa il posto, non l'aspetto", nome);
            }
            let id = self.k.film.metti(p);
            self.r.pezzi += 1;
            comincia.insert(c.da(a), id);
            finisce.insert(c.da(a + lungo), id);
        }
        for x in passaggi {
            let (a, lungo) = (fotogrammi(x, "Start") - zero, fotogrammi(x, "Duration"));
            if a < 0 || lungo <= 0 {
                continue;
            }
            // 1 comincia sul taglio, 2 centrato, 3 finisce sul taglio.
            let avanti = match testo_di(x, "AlignmentType") {
                "1" => 0,
                "3" => lungo,
                _ => lungo / 2,
            };
            let vicino = |m: &BTreeMap<Tempo, Id>| m.range(c.da(a)..=c.da(a + lungo)).next().map_or(0, |x| *x.1);
            let (esce, entra) = (vicino(&finisce), vicino(&comincia));
            if esce == 0 && entra == 0 {
                continue;
            }
            let (tipo, mio) = (testo_di(x, "PrettyType"), testo_di(x, "Name"));
            let nome = if tipo.is_empty() || tipo.starts_with("Fusion") { mio } else { tipo };
            let basso = nome.to_ascii_lowercase();
            let tipo = if basso.contains("dip") {
                "nero"
            } else if basso.is_empty() || basso.contains("dissolve") || basso.contains("cross fade") {
                "dissolvenza"
            } else if basso.contains("wipe") {
                "tendina"
            } else {
                self.r.vicino("passaggio che qui non c'è", nome);
                nome
            };
            self.k.film.metti(Passaggio { esce, entra, avanti: c.da(avanti), dopo: c.da(lungo - avanti), tipo: tipo.into(), ..Default::default() });
        }
    }
}

pub fn leggi(nome: &str, byte: &[u8]) -> Result<(Film, Resoconto), Errore> {
    let rotto = |s: &str| Errore::Rotto(s.into());
    let file = apri_zip(byte).ok_or_else(|| rotto("lo zip del progetto non si apre"))?;
    let doc: Vec<Document> = file.iter().filter_map(|f| apri(&f.1).ok()).collect();
    let mut l = Lettore {
        k: Cantiere::nuovo(nome, Serie::default()),
        r: Resoconto::default(),
        montaggi: BTreeMap::new(),
        tracce: BTreeMap::new(),
        di_sequenza: BTreeMap::new(),
        fatte: BTreeMap::new(),
    };
    let tutti = || doc.iter().flat_map(|d| d.descendants()).filter(Node::is_element);
    let per = |tag: &'static str| tutti().filter(move |n| n.tag_name().name() == tag);
    for t in per("Sm2TiTrack") {
        let id = t.attribute("DbId").unwrap_or("");
        l.tracce.insert(id, t);
        l.di_sequenza.entry(testo_di(t, "Sequence")).or_default().push(id);
    }
    // Sm2Timeline lega la voce del contenitore alla sua sequenza, che gli sta dentro o lo nomina come padre.
    let sequenze: BTreeMap<&str, Node> = per("Sm2Sequence").map(|s| (testo_di(s, "Parent"), s)).collect();
    for t in per("Sm2Timeline") {
        let dentro = t.descendants().find(|n| n.tag_name().name() == "Sm2Sequence");
        if let Some(s) = dentro.or_else(|| sequenze.get(t.attribute("DbId").unwrap_or("")).copied()) {
            l.montaggi.insert(testo_di(t, "MpTimelineClip"), (s, testo_di(t, "Name")));
        }
    }
    let voci: Vec<&str> = l.montaggi.keys().copied().take(1000).collect();
    // Le clip composte sono montaggi anche loro, ma si aprono solo da dove sono usate.
    for x in per("Sm2MpCompoundClip") {
        let id = x.attribute("DbId").unwrap_or("");
        let dentro = x.descendants().find(|n| n.tag_name().name() == "Sm2Sequence");
        if let Some(s) = dentro.or_else(|| sequenze.get(id).copied()) {
            l.montaggi.insert(id, (s, testo_di(x, "Name")));
        }
    }
    if voci.is_empty() {
        return Err(rotto("nel progetto non ci sono montaggi"));
    }
    for v in voci {
        l.serie(v, 0);
    }
    let serie = principale(&l.k.film, l.fatte.values().copied()).unwrap_or(l.k.serie);
    if let Some(t) = l.k.film.cambia::<Titolo>(TITOLO) {
        t.serie = serie;
    }
    l.r.vicino("segni e colori di Resolve non si leggono", "");
    Ok((l.k.chiudi(), l.r))
}
