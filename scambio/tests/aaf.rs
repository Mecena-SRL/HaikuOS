//! L'AAF che si scrive: riletto da noi, e nei campioni che porta. Resta in `target/tmp`, per aprirlo anche altrove.
use haiku_moviola::film::{Passaggio, Pezzo, Ripresa, Segno, Serie, Traccia};
use haiku_moviola::valori::{Mappa, Par, Punto, Valore};
use haiku_moviola::{Cadenza, Film, Id, SECONDO};
use haiku_scambio::aaf_scrive::{chiudi, suoni};
use haiku_scambio::{cfb, leggi, Letto};

const F: i64 = SECONDO / 25;

/// Un'intervista con un canale, che comincia piano, passa in un'altra e finisce piano, sopra una musica che si abbassa.
fn film() -> (Film, Id) {
    let mut f = Film::nuovo("Prova", Serie { nome: "Prova".into(), fps: Cadenza { n: 25, d: 1 }, larga: 1920, alta: 1080, hz: 48000, tc: 3600 * SECONDO, ..Default::default() });
    let serie = f.titolo().serie;
    let mut traccia = |specie: &str, posto, nome: &str| f.metti(Traccia { serie, specie: specie.into(), posto, nome: nome.into(), ..Default::default() });
    let (video, voce, musica) = (traccia("v", 1, "Filmato"), traccia("a", 1, "Voce"), traccia("a", 2, "Musica"));
    f.cambia::<Traccia>(musica).unwrap().valori.fissa(Par::Volume, -3.0);
    let ripresa = |nome: &str, lunga: i64, larga, canali, tc: i64| Ripresa {
        nome: nome.into(),
        file: format!("/Volumi/Girato/{nome}.mov"),
        lunga: lunga * SECONDO,
        fps: if larga > 0 { Cadenza { n: 25, d: 1 } } else { Default::default() },
        larga,
        alta: larga * 9 / 16,
        canali,
        hz: 48000,
        tc: tc * SECONDO,
        ..Default::default()
    };
    let parla = f.metti(Ripresa { bobina: "A001".into(), scena: "12".into(), ciak: "3".into(), nota: "buona, l'ultima".into(), ..ripresa("Intervista", 60, 1920, 1, 36000) });
    let mare = f.metti(ripresa("Mare d'inverno", 20, 0, 2, 0));
    let uno = f.metti(Pezzo { traccia: voce, a: 25 * F, lungo: 100 * F, fonte: parla, da: 250 * F, entra: 10 * F, ..Default::default() });
    f.cambia::<Pezzo>(uno).unwrap().valori.fissa(Par::Volume, -6.0);
    let due = f.metti(Pezzo { traccia: voce, a: 125 * F, lungo: 75 * F, fonte: parla, da: 750 * F, esce: 25 * F, esce_come: 0.5, ..Default::default() });
    f.metti(Passaggio { esce: uno, entra: due, avanti: 10 * F, dopo: 15 * F, tipo: "dissolvenza".into(), ..Default::default() });
    let mut volume = Valore::default();
    volume.punti = vec![Punto { t: 100 * F, v: 0.0, come: Default::default() }, Punto { t: 125 * F, v: -20.0, come: Default::default() }];
    let sotto = f.metti(Pezzo { traccia: musica, a: 0, lungo: 225 * F, fonte: mare, da: 50 * F, ..Default::default() });
    f.cambia::<Pezzo>(sotto).unwrap().valori.metti(Par::Volume, volume);
    let vede = f.metti(Pezzo { traccia: video, a: 25 * F, lungo: 100 * F, fonte: parla, da: 250 * F, entra: 10 * F, ..Default::default() });
    let poi = f.metti(Pezzo { traccia: video, a: 125 * F, lungo: 75 * F, fonte: parla, da: 750 * F, ..Default::default() });
    f.metti(Passaggio { esce: vede, entra: poi, avanti: 12 * F, dopo: 12 * F, tipo: "dissolvenza".into(), ..Default::default() });
    f.metti(Segno { su: serie, a: 60 * F, nome: "Qui".into(), nota: "manca un rumore".into(), ..Default::default() });
    (f, serie)
}

/// Al posto del suono, il suo numero di campione nella ripresa: così si vede se è al posto giusto.
fn campione(canale: u32, n: i64) -> i64 {
    (canale as i64) << 20 | (n & 0xf_ffff)
}

fn pieno(f: &Film, serie: Id) -> Vec<u8> {
    let tratto = (0, f.lunga(serie));
    let mut n = cfb::Nastro::default();
    let dentro = suoni(f, serie, tratto)
        .iter()
        .map(|s| {
            n.dai(&s.testa());
            let da = f.get::<Pezzo>(s.pezzo).unwrap().quando(s.da) / (SECONDO / 48000);
            let v: Vec<u8> = (0..s.campioni as i64).flat_map(|i| campione(s.canale, da + i).to_le_bytes().into_iter().take(3)).collect();
            n.dai(&v);
            n.finisci()
        })
        .collect();
    let (mut testa, r) = chiudi(f, serie, tratto, 1_798_500_000, &mut n, Some(dentro));
    assert!(r.voci.is_empty(), "{r:?}");
    testa.append(&mut n.esce);
    testa
}

fn riletto(nome: &str, b: &[u8]) -> Film {
    std::fs::write(format!("{}/{nome}", env!("CARGO_TARGET_TMPDIR")), b).unwrap();
    let Letto { film, resoconto, .. } = leggi(nome, b, None).map_err(|e| format!("{e:?}")).unwrap();
    assert!(resoconto.voci.is_empty(), "{resoconto:?}");
    film
}

/// Che cosa si sente e si vede ogni quarto di secondo: da che ripresa, a che timecode, quanto forte a sinistra e a destra.
fn momenti(f: &Film, serie: Id) -> Vec<String> {
    let mut o = Vec::new();
    for t in (0..f.lunga(serie)).step_by((SECONDO / 4) as usize) {
        let mut v = std::collections::BTreeMap::<_, [f32; 2]>::new();
        for s in f.tratti(serie, 0, "a", t, t + 1) {
            let p = f.get::<Pezzo>(s.pezzo).unwrap();
            let r = f.get::<Ripresa>(p.fonte).unwrap();
            let c = f.forza(s.pezzo, t);
            let canali: Vec<u32> = if p.canali.is_empty() { (1..=r.canali.max(1)).collect() } else { p.canali.split(',').map(|c| c.parse().unwrap()).collect() };
            for k in &canali {
                let e = v.entry(((r.tc + p.quando(t)) / F, *k)).or_default();
                // Un canale solo va da tutte e due le parti, due vanno uno per parte.
                e[0] += if canali.len() == 1 || *k == 1 { c[0] } else { 0.0 };
                e[1] += if canali.len() == 1 || *k == 2 { c[1] } else { 0.0 };
            }
        }
        o.push(format!("{:.2} {:?}", t as f64 / SECONDO as f64, v.iter().map(|(k, v)| (k, v.map(|x| (x * 50.0).round() as i32))).collect::<Vec<_>>()));
    }
    o
}

#[test]
fn coi_suoni_dentro() {
    let (f, serie) = film();
    let g = riletto("pieno.aaf", &pieno(&f, serie));
    assert_eq!(momenti(&g, g.titolo().serie), momenti(&f, serie));
}

#[test]
fn coi_rimandi() {
    let (f, serie) = film();
    let (b, r) = haiku_scambio::scrivi(&f, serie, haiku_scambio::Formato::Aaf, 1_798_500_000).unwrap();
    assert!(r.voci.is_empty(), "{r:?}");
    let g = riletto("rimandi.aaf", &b);
    assert_eq!(momenti(&g, g.titolo().serie), momenti(&f, serie));
    let s = g.titolo().serie;
    assert_eq!(g.get::<Serie>(s).unwrap().tc, 3600 * SECONDO);
    let (_, p) = g.tutti::<Ripresa>().find(|x| x.1.larga > 0).unwrap();
    assert_eq!((&p.file[..], &p.bobina[..], p.canali), ("/Volumi/Girato/Intervista.mov", "A001", 1));
    assert_eq!(g.tutti::<Segno>().map(|(_, s)| (s.a, &s.nome[..])).collect::<Vec<_>>(), [(60 * F, "Qui manca un rumore")]);
}

/// Velocità, un fermo immagine, un suono che va da sinistra a destra e un taglio fra due fotogrammi, a 29,97.
#[test]
fn casi_difficili() {
    let c = Cadenza { n: 30000, d: 1001 };
    let q = c.fot();
    let mut f = Film::nuovo("Difficile", Serie { fps: c, larga: 1920, alta: 1080, hz: 48000, tc: c.da(107_892), df: true, ..Default::default() });
    let serie = f.titolo().serie;
    let mut traccia = |specie: &str, nome: &str| f.metti(Traccia { serie, specie: specie.into(), nome: nome.into(), ..Default::default() });
    let (video, voce) = (traccia("v", ""), traccia("a", ""));
    let fonte = f.metti(Ripresa { nome: "Corsa".into(), file: "Corsa.mov".into(), lunga: 3000 * q, fps: c, larga: 1920, alta: 1080, canali: 1, hz: 48000, tc: c.da(1000), ..Default::default() });
    let mut a = 0;
    for v in [Mappa::costante(2, 1), Mappa::costante(-1, 1), Mappa::costante(1, 4), Mappa(vec![(0, 700 * q), (1, 700 * q)])] {
        // All'indietro il tempo del pezzo è prima di zero.
        let da = if v.a(q) < v.a(0) { -500 * q } else { 40 * q };
        f.metti(Pezzo { traccia: video, a, lungo: 60 * q, fonte, da, velocita: v, ..Default::default() });
        a += 60 * q;
    }
    let mut pan = Valore::default();
    pan.punti = vec![Punto { t: 10 * q, v: -1.0, come: Default::default() }, Punto { t: 100 * q, v: 1.0, come: Default::default() }];
    let gira = f.metti(Pezzo { traccia: voce, a: 0, lungo: 120 * q + q / 3, fonte, ..Default::default() });
    f.cambia::<Pezzo>(gira).unwrap().valori.metti(Par::Pan, pan);
    f.metti(Pezzo { traccia: voce, a: 120 * q + q / 3, lungo: 80 * q, fonte, da: 900 * q, ..Default::default() });

    let g = riletto("difficile.aaf", &haiku_scambio::scrivi(&f, serie, haiku_scambio::Formato::Aaf, 0).unwrap().0);
    let vede = |f: &Film, t| f.strati(f.titolo().serie, 0, t).iter().map(|s| c.a(s.quando + q / 100)).collect::<Vec<_>>();
    for t in 0..240 {
        let (x, y) = (vede(&g, t * q), vede(&f, t * q));
        assert!(x.len() == 1 && (x[0] - y[0]).abs() <= 1, "fotogramma {t}: {x:?} invece di {y:?}");
    }
    let g = riletto("difficile_pieno.aaf", &pieno(&f, serie));
    let s = g.titolo().serie;
    let forte = |f: &Film, s, t| f.tratti(s, 0, "a", t, t + 1).iter().map(|x| f.forza(x.pezzo, t)).fold([0.0; 2], |a, b| [a[0] + b[0], a[1] + b[1]]);
    for t in (0..200 * q).step_by((SECONDO / 50) as usize) {
        let (x, y) = (forte(&g, s, t), forte(&f, serie, t));
        assert!((0..2).all(|i| (x[i] - y[i]).abs() < 0.01), "a {:.2}: {x:?} invece di {y:?}", t as f64 / SECONDO as f64);
    }
}
