//! Andata e ritorno in ogni formato, coi file fatti da altri programmi (tests/campioni) e con file rovinati.
use haiku_moviola::film::{Film, Passaggio, Pezzo, Ripresa, Segno, Serie, Titolo, Traccia};
use haiku_moviola::Cadenza;
use haiku_scambio::{leggi, scrivi, Formato, Id};

const MONTAGGI: [(Formato, &str); 4] = [(Formato::Edl, "edl"), (Formato::Xmeml, "xml"), (Formato::Fcpxml, "fcpxml"), (Formato::Otio, "otio")];

fn serie(f: &Film) -> u32 {
    f.get::<Titolo>(1).unwrap().serie
}

/// Ciò che deve restare al fotogramma: dove sta ogni pezzo, che cosa prende, e i passaggi.
fn quadro(f: &Film, solo_prima: bool) -> Vec<String> {
    let s = f.get::<Serie>(serie(f)).unwrap();
    let c = s.fps;
    let mut o = Vec::new();
    for (tid, t) in f.tracce(serie(f)) {
        if solo_prima && t.specie == "v" && t.posto > 0 {
            continue;
        }
        for (id, p) in f.fila(tid) {
            let x = f.get::<Ripresa>(p.fonte);
            if x.is_none() {
                continue;
            }
            let da = x.unwrap().tc + p.quando(p.a);
            let corsa = p.quando(p.fine()) - p.quando(p.a);
            let q = f.tutti::<Passaggio>().find(|(_, q)| q.entra == id).map(|(_, q)| (c.a(q.avanti), c.a(q.dopo)));
            let f = |t| c.a(c.posa(t));
            o.push(format!("{}{} a={} l={} da={} corsa={} {q:?}", t.specie, t.posto, f(p.a), f(p.fine()) - f(p.a), c.timecode(da, s.df), c.a(c.posa(corsa))));
        }
    }
    o.sort();
    o
}

fn segni(f: &Film) -> Vec<String> {
    let mut v: Vec<String> = f.tutti::<Segno>().map(|(_, g)| g.nome.clone()).collect();
    v.sort();
    v
}

/// Un montaggio con tutto ciò che deve passare.
fn prova(c: Cadenza, df: bool) -> Film {
    let s = Serie { nome: "Montaggio «1» & prova".into(), fps: c, larga: 1920, alta: 1080, hz: 48000, tc: c.da(c.base() * 3600), df, ..Default::default() };
    let mut f = Film::default();
    f.metti(Titolo { nome: "Film".into(), ..Default::default() });
    let s = f.metti(s);
    f.cambia::<Titolo>(1).unwrap().serie = s;
    let traccia = |f: &mut Film, specie: &str, posto| f.metti(Traccia { serie: s, specie: specie.into(), posto, ..Default::default() });
    let (v, a, m) = (traccia(&mut f, "v", 0), traccia(&mut f, "a", 0), traccia(&mut f, "a", 1));
    let ripresa = |f: &mut Film, n: &str, ore: i64, canali| {
        f.metti(Ripresa {
            nome: n.into(),
            file: format!("/Volumi/Disco uno/{n}.mov"),
            bobina: n.into(),
            tc: c.da(c.base() * 3600 * ore),
            lunga: c.da(9000),
            fps: c,
            larga: if canali == 0 { 0 } else { 1920 },
            alta: 1080,
            canali: 2,
            hz: 48000,
            ..Default::default()
        })
    };
    let (uno, due, musica) = (ripresa(&mut f, "A001", 1, 2), ripresa(&mut f, "B002", 10, 2), ripresa(&mut f, "musica", 0, 0));
    let mut ids = Vec::new();
    for (fonte, a0, lungo, da) in [(uno, 0, 100, 50), (due, 100, 75, 300), (uno, 200, 50, 1000)] {
        let lega = 500 + ids.len() as u32;
        for tr in [v, a] {
            ids.push(f.metti(Pezzo {
                traccia: tr,
                a: c.da(a0),
                lungo: c.da(lungo),
                fonte,
                da: c.da(da),
                lega,
                nome: format!("pezzo {a0}"),
                ..Default::default()
            }));
        }
    }
    f.metti(Pezzo { traccia: m, a: c.da(10), lungo: c.da(400), fonte: musica, da: c.da(0), nome: "musica".into(), ..Default::default() });
    f.metti(Passaggio { esce: ids[0], entra: ids[2], dopo: c.da(12), tipo: "dissolvenza".into(), ..Default::default() });
    f.metti(Segno { su: s, a: c.da(40), nome: "Attacco".into(), colore: "RED".into(), ..Default::default() });
    f.gesto();
    f
}

fn giro(f: &Film, fo: Formato, est: &str, fps: Cadenza) -> (Film, Vec<u8>) {
    let (byte, _) = scrivi(f, serie(f), fo, 0).unwrap();
    let l = leggi(&format!("giro.{est}"), &byte, Some(fps)).unwrap_or_else(|e| panic!("{fo:?}: {e:?}\n{}", String::from_utf8_lossy(&byte)));
    assert_eq!(l.formato, fo);
    (l.film, byte)
}

#[test]
fn andata_e_ritorno_al_fotogramma() {
    for (n, d, df) in [(25, 1, false), (24000, 1001, false), (30000, 1001, true), (60000, 1001, true)] {
        let c = Cadenza { n, d };
        let f = prova(c, df);
        for (fo, est) in MONTAGGI {
            let (g, byte) = giro(&f, fo, est, c);
            assert_eq!(quadro(&g, false), quadro(&f, false), "{fo:?} {n}/{d}\n{}", String::from_utf8_lossy(&byte));
            assert_eq!(segni(&g), segni(&f), "{fo:?}");
        }
    }
}

#[test]
fn velocita() {
    let c = Cadenza { n: 25, d: 1 };
    let mut f = prova(c, false);
    let id = f.tutti::<Pezzo>().next().unwrap().0;
    let p = f.cambia::<Pezzo>(id).unwrap();
    p.velocita = haiku_moviola::valori::Mappa(vec![(p.da, p.da), (p.da + p.lungo, p.da + p.lungo * 2)]);
    for (fo, est) in MONTAGGI {
        let (g, byte) = giro(&f, fo, est, c);
        assert_eq!(quadro(&g, false), quadro(&f, false), "{fo:?}\n{}", String::from_utf8_lossy(&byte));
    }
}

fn campioni() -> Vec<(String, Vec<u8>)> {
    let d = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/campioni");
    let mut v: Vec<_> = std::fs::read_dir(d)
        .unwrap()
        .map(|e| e.unwrap().path())
        .map(|p| {
            let (nome, byte) = (p.file_name().unwrap().to_string_lossy().into_owned(), std::fs::read(&p).unwrap());
            match nome.strip_suffix(".gz") {
                // Gli AAF stanno compressi; `gzip -n` ha una testa di 10 byte.
                Some(n) => (n.into(), miniz_oxide::inflate::decompress_to_vec(&byte[10..byte.len() - 8]).unwrap()),
                None => (nome, byte),
            }
        })
        .filter(|x| !x.0.ends_with(".md"))
        .collect();
    v.sort();
    v
}

/// Un pezzo spento in un AAF non va.
fn accesi(f: &mut Film) {
    let spenti: Vec<Id> = f.tutti::<Pezzo>().filter(|x| x.1.spento).map(|x| x.0).collect();
    spenti.into_iter().for_each(|i| f.togli(i));
}

/// Un file di un altro programma, riscritto nel suo formato e riletto, resta quello.
#[test]
fn file_di_altri() {
    for (nome, byte) in campioni() {
        let mut l = leggi(&nome, &byte, None).unwrap_or_else(|e| panic!("{nome}: {e:?}"));
        let c = l.film.get::<Serie>(serie(&l.film)).unwrap().fps;
        let Some((_, est)) = MONTAGGI.iter().find(|x| x.0 == l.formato) else {
            let (b, _) = match scrivi(&l.film, serie(&l.film), l.formato, 0) {
                Some(x) => x,
                None => continue,
            };
            let g = leggi(&nome, &b, None).unwrap().film;
            accesi(&mut l.film);
            assert_eq!(quadro(&g, false), quadro(&l.film, false), "{nome}");
            continue;
        };
        let edl = l.formato == Formato::Edl;
        let (g, _) = giro(&l.film, l.formato, est, c);
        assert_eq!(quadro(&g, edl), quadro(&l.film, edl), "{nome}");
    }
}

/// Niente panico: troncati e coi byte cambiati.
#[test]
fn file_rovinati() {
    let mut x = 0x9e37_79b9_7f4a_7c15u64;
    let mut caso = move |n: usize| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x % n.max(1) as u64) as usize
    };
    for (nome, byte) in campioni() {
        // L'indice di un AAF sta in fondo: si tiene intero.
        // Come quello di uno zip.
        let aaf = nome.ends_with(".aaf") || nome.ends_with(".drp");
        let byte = &byte[..byte.len().min(if aaf { usize::MAX } else { 8000 })];
        for _ in 0..if aaf { 60 } else { 600 } {
            let mut b = byte[..caso(byte.len()) + 1].to_vec();
            if caso(2) == 0 {
                b = byte.to_vec();
            }
            for _ in 0..=caso(6) {
                let i = caso(b.len());
                match caso(4) {
                    0 => b[i] = b"0123456789-/\"<>:;{}s"[caso(20)],
                    1 => b[i] = caso(256) as u8,
                    2 => drop(b.splice(i..i, *b"99999999999999")),
                    _ => drop(b.drain(i..(i + caso(20)).min(b.len()))),
                }
                if b.is_empty() {
                    break;
                }
            }
            if let Ok(l) = leggi(&nome, &b, None) {
                for fo in MONTAGGI.map(|x| x.0).into_iter().chain((caso(10) == 0).then_some(Formato::Aaf)) {
                    scrivi(&l.film, serie(&l.film), fo, 0);
                }
            }
        }
    }
}

/// Da un programma a un altro: la prima traccia video e il suo suono arrivano al fotogramma.
#[test]
fn da_un_formato_all_altro() {
    let primi =
        |f: &Film| -> Vec<String> { quadro(f, true).into_iter().filter(|r| r.starts_with("v0")).map(|r| r.split(" corsa").next().unwrap().into()).collect() };
    for (nome, byte) in campioni() {
        let mut l = leggi(&nome, &byte, None).unwrap();
        let c = l.film.get::<Serie>(serie(&l.film)).unwrap().fps;
        for (fo, est) in MONTAGGI.into_iter().chain([(Formato::Aaf, "aaf")]) {
            // La dissolvenza del contenitore di prova non è centrata, e l'XML 7 non la sa dire: si avvisa e basta.
            if fo == Formato::Xmeml && nome.starts_with("pyavb") {
                assert!(scrivi(&l.film, serie(&l.film), fo, 0).unwrap().1.voci.iter().any(|v| v.cosa.starts_with("dissolvenza non centrata")));
                continue;
            }
            // Il nero e i buchi della EDL non hanno ripresa: si confrontano solo i pezzi veri.
            let (g, _) = giro(&l.film, fo, est, c);
            if fo == Formato::Aaf {
                accesi(&mut l.film);
            }
            assert_eq!(primi(&g), primi(&l.film), "{nome} → {fo:?}");
        }
    }
}

/// Gli AAF di Avid: i conti tornano con quelli di OpenTimelineIO (specie, inizio e durata in fotogrammi).
#[test]
fn aaf_di_avid() {
    for (nome, atteso) in ATTESI {
        let (_, byte) = campioni().into_iter().find(|x| x.0 == nome).unwrap();
        let l = leggi(nome, &byte, None).unwrap();
        let f = &l.film;
        let c = f.get::<Serie>(serie(f)).unwrap().fps;
        let mut v = Vec::new();
        for (tid, t) in f.tracce(serie(f)) {
            v.extend(f.fila(tid).iter().map(|(_, p)| format!("{}{}+{}", t.specie, c.a(c.posa(p.a)), c.a(c.posa(p.lungo)))));
        }
        v.sort();
        assert_eq!(v.join(" "), atteso, "{nome}");
    }
}
const ATTESI: [(&str, &str); 4] = [
    ("2997fps-DFTC.aaf", "a0+2989 a0+2989 a0+2989 a0+2989 a0+2989 a0+2989 v0+2989"),
    ("trims.aaf", "a0+720 a0+720 a1079+400 a1079+400 a1479+559 a1479+559 a2146+651 a2146+651 a720+359 a720+359 v0+720 v1079+400 v1479+559 v2146+651 v720+359"),
    ("transitions.aaf", "a0+117 a0+117 a117+77 a117+77 a247+144 a247+144 a391+130 a391+130 v0+117 v117+77 v247+144 v391+130"),
    ("utf8.aaf", "a0+10 v0+10"),
];
