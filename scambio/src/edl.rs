//! EDL CMX 3600, coi commenti di Avid, Premiere e Resolve (nomi, file, segni, CDL).
//! Un passaggio comincia sul taglio: chi esce finisce lì, chi entra parte da lì.
use crate::cantiere::{base, leggi_tc, pezzo, Cantiere, MASSIMO};
use crate::{Errore, Resoconto};
use alloc::{format, string::String, vec::Vec};
use core::fmt::Write;
use haiku_moviola::film::{Effetto, Passaggio, Pezzo, Ripresa, Segno, Serie, Titolo, Traccia, TITOLO};
use haiku_moviola::{Cadenza, Film, Id, Tempo};

#[derive(Default)]
struct Evento {
    numero: String,
    bobina: String,
    canali: String,
    /// `D` o `Wnnn`, con la durata in fotogrammi.
    passa: Option<(String, i64)>,
    /// Entra, esce (ripresa); entra, esce (film): come scritti.
    tc: [String; 4],
    velocita: Option<f32>,
    nome: String,
    nome_prima: String,
    file: String,
    segni: Vec<(String, String, String)>,
    cdl: [Option<String>; 2],
}

fn eventi(testo: &str, r: &mut Resoconto) -> (String, bool, Vec<Evento>) {
    let (mut titolo, mut df, mut v) = (String::new(), false, Vec::<Evento>::new());
    for riga in testo.lines() {
        let riga = riga.trim().trim_start_matches('\u{feff}');
        let mut p = riga.split_whitespace();
        let Some(primo) = p.next() else { continue };
        if let Some(t) = riga.strip_prefix("TITLE:") {
            titolo = t.trim().into();
        } else if let Some(f) = riga.strip_prefix("FCM:") {
            df |= f.contains("DROP") && !f.contains("NON");
        } else if primo == "M2" {
            // M2 bobina velocità(fps) entra
            let bobina = p.next();
            if let Some(e) = v.iter_mut().rev().take(2).find(|e| Some(e.bobina.as_str()) == bobina) {
                e.velocita = p.next().and_then(|x| x.parse().ok()).filter(|x: &f32| x.is_finite() && x.abs() < 100_000.0);
            }
        } else if primo.bytes().all(|b| b.is_ascii_digit()) {
            let p: Vec<&str> = p.collect();
            let tc: Vec<&str> = p.iter().rev().take(4).rev().copied().collect();
            if p.len() < 7 || !tc.iter().all(|t| t.matches([':', ';']).count() >= 2) || v.len() >= MASSIMO {
                r.perso("riga di taglio che non si capisce", primo);
                continue;
            }
            let passa = (p[2] != "C").then(|| (String::from(p[2]), p[3].parse().unwrap_or(0).clamp(0, 1_000_000)));
            v.push(Evento {
                numero: primo.into(),
                bobina: p[0].into(),
                canali: p[1].into(),
                passa,
                tc: [tc[0].into(), tc[1].into(), tc[2].into(), tc[3].into()],
                ..Default::default()
            });
        } else if let Some(e) = v.last_mut() {
            let c = riga.trim_start_matches('*').trim_start_matches([' ', '*']);
            let dopo = |capo: &str| c.strip_prefix(capo).map(|x| String::from(x.trim()));
            if let Some(n) = dopo("FROM CLIP NAME:") {
                if e.passa.is_some() {
                    e.nome_prima = n
                } else {
                    e.nome = n
                }
            } else if let Some(n) = dopo("TO CLIP NAME:") {
                e.nome = n;
            } else if let Some(f) = dopo("SOURCE FILE:").or_else(|| dopo("FROM CLIP:")).or_else(|| dopo("FROM FILE:")) {
                e.file = f;
            } else if let Some(l) = dopo("LOC:") {
                let mut p = l.splitn(3, char::is_whitespace);
                let (tc, colore, nome) = (p.next().unwrap_or(""), p.next().unwrap_or(""), p.next().unwrap_or("").trim());
                e.segni.push((tc.into(), colore.into(), nome.into()));
            } else if let Some(x) = dopo("ASC_SOP") {
                e.cdl[0] = Some(x);
            } else if let Some(x) = dopo("ASC_SAT") {
                e.cdl[1] = Some(x);
            } else if primo.starts_with('*') && c.contains("FREEZE") {
                e.velocita = Some(0.0);
            }
        }
    }
    (titolo, df, v)
}

/// La cadenza non è scritta: la più piccola che contiene tutti i numeri di fotogramma.
fn cadenza(v: &[Evento], df: bool) -> Cadenza {
    let max = v.iter().flat_map(|e| &e.tc).filter_map(|t| t.rsplit([':', ';']).next()?.parse::<u32>().ok()).max().unwrap_or(0);
    match (df, max) {
        (true, 30..) => Cadenza { n: 60000, d: 1001 },
        (true, _) => Cadenza { n: 30000, d: 1001 },
        (_, 0..=24) => Cadenza { n: 25, d: 1 },
        (_, 25..=29) => Cadenza { n: 30, d: 1 },
        (_, 30..=49) => Cadenza { n: 50, d: 1 },
        _ => Cadenza { n: 60, d: 1 },
    }
}

/// `V`, `A`, `A2`, `AA`, `B`, `A2/V`, `AA/V`: le tracce toccate.
fn tracce(canali: &str, r: &mut Resoconto, dove: &str) -> Vec<(&'static str, i32)> {
    let mut o = Vec::new();
    for c in canali.split('/') {
        match c {
            "V" => o.push(("v", 0)),
            "B" => o.extend([("v", 0), ("a", 0)]),
            "A" => o.push(("a", 0)),
            "AA" => o.extend([("a", 0), ("a", 1)]),
            "NONE" => {}
            _ => match c.strip_prefix(['A', 'V']).and_then(|n| n.parse::<i32>().ok()).filter(|n| (1..=64).contains(n)) {
                Some(n) => o.push((if c.starts_with('A') { "a" } else { "v" }, n - 1)),
                None => r.perso("canale sconosciuto", dove),
            },
        }
    }
    o
}

fn chiave(e: &Evento) -> String {
    let nome = if e.nome.is_empty() { base(&e.file) } else { &e.nome };
    format!("{}\t{nome}", e.bobina)
}

pub fn leggi(nome: &str, testo: &str, fps: Option<Cadenza>) -> Result<(Film, Resoconto), Errore> {
    let mut r = Resoconto::default();
    let (titolo, df, mut v) = eventi(testo, &mut r);
    if v.is_empty() && titolo.is_empty() {
        return Err(Errore::Rotto("nessun taglio nella EDL".into()));
    }
    let c = fps.unwrap_or_else(|| {
        let c = cadenza(&v, df);
        r.vicino("cadenza non scritta nella EDL: scelta dai numeri", &format!("{}/{}", c.n, c.d));
        c
    });
    let t = |s: &str| leggi_tc(c, s).unwrap_or(0);
    // In un passaggio il nome di chi esce sta nel commento del secondo evento.
    for i in 1..v.len() {
        if v[i].numero == v[i - 1].numero && v[i - 1].nome.is_empty() {
            v[i - 1].nome = core::mem::take(&mut v[i].nome_prima);
        }
    }
    // Il film comincia all'ora tonda, se il primo taglio è nei dieci minuti dopo; se no dal primo taglio.
    let primo = v.iter().map(|e| t(&e.tc[2])).min().unwrap_or(0);
    let ora = c.leggi("01:00:00:00").unwrap_or(1).max(1);
    let zero = if primo.rem_euclid(ora) < ora / 6 { primo - primo.rem_euclid(ora) } else { primo };
    let mut inizi = alloc::collections::BTreeMap::new();
    for e in &v {
        let x = inizi.entry(chiave(e)).or_insert(Tempo::MAX);
        *x = (*x).min(t(&e.tc[0]));
    }
    let nome = if titolo.is_empty() { nome } else { &titolo };
    let serie = Serie { nome: nome.into(), fps: c, larga: 1920, alta: 1080, hz: 48000, tc: zero, df, ..Default::default() };
    let mut k = Cantiere::nuovo(nome, serie);
    // L'ultimo pezzo messo su ogni traccia.
    let mut ultimo = alloc::collections::BTreeMap::<Id, (Id, Tempo)>::new();
    for e in &v {
        let [si, so, ri, ro] = [t(&e.tc[0]), t(&e.tc[1]), t(&e.tc[2]), t(&e.tc[3])];
        let dove = format!("evento {}", e.numero);
        let lungo = ro - ri;
        if lungo <= 0 {
            continue; // il lato che esce di un passaggio: non dura niente
        }
        let nero = matches!(e.bobina.as_str(), "BL" | "BLK" | "BLACK");
        let fonte = if nero {
            0
        } else {
            let ch = chiave(e);
            let tc = inizi[&ch];
            let id = k.ripresa(&ch, || Ripresa {
                nome: ch.split('\t').nth(1).filter(|n| !n.is_empty()).unwrap_or(&e.bobina).into(),
                file: e.file.clone(),
                bobina: if e.bobina == "AX" { String::new() } else { e.bobina.clone() },
                tc,
                fps: c,
                ..Default::default()
            });
            if let Some(x) = k.film.cambia::<Ripresa>(id) {
                x.lunga = x.lunga.max(so.max(si + lungo) - x.tc);
            }
            id
        };
        let corsa = match e.velocita {
            // La velocità è in fotogrammi al secondo.
            Some(fps) => {
                let q = fps as f64 * c.d as f64 / c.n as f64;
                (lungo as f64 * q) as Tempo
            }
            None => lungo,
        };
        let mut legati = Vec::new();
        for (specie, posto) in tracce(&e.canali, &mut r, &dove) {
            let tr = k.traccia(specie, posto);
            let prima = ultimo.get(&tr).copied();
            if nero {
                ultimo.remove(&tr);
                continue;
            }
            let da = k.film.get::<Ripresa>(fonte).map_or(0, |x| si - x.tc);
            let mut p = pezzo(tr, ri - zero, lungo, da, corsa);
            (p.fonte, p.nome) = (fonte, e.nome.clone());
            let id = k.film.metti(p);
            legati.push(id);
            r.pezzi += 1;
            if let Some((tipo, durata)) = &e.passa {
                let esce = prima.filter(|x| x.1 == ri - zero).map_or(0, |x| x.0);
                let (tipo, dati) = match tipo.as_str() {
                    "D" => ("dissolvenza", String::new()),
                    w => ("tendina", format!("edl={w}")),
                };
                let dopo = c.da(*durata).min(lungo);
                k.film.metti(Passaggio { esce, entra: id, dopo, tipo: tipo.into(), dati, ..Default::default() });
            }
            ultimo.insert(tr, (id, ri - zero + lungo));
            let [sop, sat] = &e.cdl;
            {
                if sop.is_some() || sat.is_some() {
                    k.film.metti(Effetto { su: id, tipo: "cdl".into(), dati: cdl(sop.as_deref(), sat.as_deref()), ..Default::default() });
                }
            }
        }
        if legati.len() > 1 {
            for &id in &legati {
                if let Some(p) = k.film.cambia::<Pezzo>(id) {
                    p.lega = legati[0];
                }
            }
        }
        for (tc, colore, testo) in &e.segni {
            let a = leggi_tc(c, tc).unwrap_or(si);
            // Il tempo del segno è quello della ripresa; Resolve scrive anche quello del film.
            let a = if (si..so.max(si + lungo)).contains(&a) { ri - zero + a - si } else { a - zero };
            let colore = colore.trim_start_matches("ResolveColor");
            k.film.metti(Segno { su: k.serie, a, nome: testo.clone(), colore: colore.into(), ..Default::default() });
        }
    }
    Ok((k.chiudi(), r))
}

/// `(p p p)(s s s)(g g g)` e la saturazione, nei nomi di Moviola.
fn cdl(sop: Option<&str>, sat: Option<&str>) -> String {
    let mut o = String::new();
    let parti = sop.into_iter().flat_map(|s| s.split(['(', ')'])).filter(|x| !x.trim().is_empty());
    for (nome, v) in ["pendenza", "spinta", "potenza"].into_iter().zip(parti) {
        let _ = writeln!(o, "{nome}={}", v.trim());
    }
    if let Some(s) = sat {
        let _ = writeln!(o, "sat={}", s.trim());
    }
    o
}

fn scrivi_cdl(o: &mut String, dati: &str) {
    let v = |n: &str| dati.lines().find_map(|l| l.strip_prefix(n)?.strip_prefix('='));
    let _ = writeln!(o, "*ASC_SOP ({})({})({})", v("pendenza").unwrap_or("1 1 1"), v("spinta").unwrap_or("0 0 0"), v("potenza").unwrap_or("1 1 1"));
    let _ = writeln!(o, "*ASC_SAT {}", v("sat").unwrap_or("1"));
}

struct Taglio<'a> {
    a: Tempo,
    specie: &'static str,
    posti: Vec<i32>,
    id: Id,
    p: &'a Pezzo,
}

pub fn scrivi(film: &Film, serie: Id) -> (String, Resoconto) {
    let mut r = Resoconto::default();
    let s = film.get::<Serie>(serie).cloned().unwrap_or_default();
    let c = s.fps;
    let nome = if s.nome.is_empty() { film.get::<Titolo>(TITOLO).map_or("", |t| &t.nome) } else { &s.nome };
    let mut o = format!("TITLE: {nome}\nFCM: {}\n", if s.df { "DROP FRAME" } else { "NON-DROP FRAME" });
    let mut tagli: Vec<Taglio> = Vec::new();
    let (mut video, mut audio) = (0, 0);
    for (tid, tr) in film.tracce(serie) {
        let fila = film.fila(tid);
        if fila.is_empty() {
            continue;
        }
        let (specie, posto, max, n) = match tr.specie.as_str() {
            "v" => ("v", tr.posto, 1, &mut video),
            "a" => ("a", audio, 4, &mut audio),
            _ => {
                r.perso("sottotitoli", &tr.nome);
                continue;
            }
        };
        // Le tracce vengono dall'alto: di immagini la EDL tiene solo la più bassa.
        let _: &Traccia = tr;
        *n += 1;
        if specie == "a" && posto >= max {
            r.perso("traccia audio oltre la quarta", &tr.nome);
            continue;
        }
        if specie == "v" && film.tracce(serie).iter().any(|(i, x)| x.specie == "v" && x.posto < tr.posto && !film.fila(*i).is_empty()) {
            r.perso("traccia video sopra la prima", &tr.nome);
            continue;
        }
        for (id, p) in fila {
            // Immagine e suono uguali diventano un evento solo.
            let passa = |id| film.tutti::<Passaggio>().find(|(_, q)| q.entra == id).map(|(_, q)| (q.avanti, q.dopo));
            let uguali = |t: &&mut Taglio| {
                t.p.lega != 0
                    && t.p.lega == p.lega
                    && (t.p.a, t.p.lungo, t.p.da, t.p.fonte, &t.p.velocita) == (p.a, p.lungo, p.da, p.fonte, &p.velocita)
                    && passa(t.id) == passa(id)
            };
            match tagli.iter_mut().find(uguali) {
                Some(t) if specie == "a" => t.posti.push(posto),
                _ => tagli.push(Taglio { a: p.a, specie, posti: if specie == "a" { alloc::vec![posto] } else { Vec::new() }, id, p }),
            }
        }
    }
    tagli.sort_by_key(|t| (t.a, t.specie != "v", t.posti.first().copied()));
    for (n, t) in tagli.iter().enumerate() {
        let p = t.p;
        let ripresa = film.get::<Ripresa>(p.fonte);
        if ripresa.is_none() {
            r.perso("titolo, colore o sequenza: resta un buco", &p.nome);
            continue;
        }
        let canali = match (t.specie, t.posti.as_slice()) {
            ("v", []) => String::from("V"),
            ("v", [0]) => "B".into(),
            ("v", [0, 1]) => "AA/V".into(),
            ("v", [1]) => "A2/V".into(),
            ("a", [0]) => "A".into(),
            ("a", [0, 1]) => "AA".into(),
            ("a", [x]) => format!("A{}", x + 1),
            _ => {
                r.vicino("canali riuniti in un evento", &p.nome);
                if t.specie == "v" { "AA/V" } else { "AA" }.into()
            }
        };
        let x = ripresa.cloned().unwrap_or_default();
        let bobina: String = if x.bobina.is_empty() { "AX".into() } else { x.bobina.split_whitespace().collect::<Vec<_>>().join("_") };
        // La EDL conta in fotogrammi interi.
        if c.posa(p.a) != p.a || c.posa(p.fine()) != p.fine() {
            r.vicino("tagli fra due fotogrammi, portati al più vicino", &p.nome);
        }
        let (si, a, lungo) = (x.tc + p.quando(p.a), s.tc + c.posa(p.a), c.posa(p.fine()) - c.posa(p.a));
        let corsa = if p.velocita.0.is_empty() { lungo } else { p.quando(p.fine()) - p.quando(p.a) };
        let tc = |t| c.timecode(t, s.df);
        let passa = film.tutti::<Passaggio>().find(|(_, q)| q.entra == t.id).map(|(_, q)| q);
        let nome = if p.nome.is_empty() { &x.nome } else { &p.nome };
        let num = format!("{:03}", n + 1);
        match passa {
            Some(q) => {
                if q.avanti != 0 {
                    r.vicino("passaggio a cavallo del taglio: comincia dal taglio", nome);
                }
                let tipo = match q.tipo.as_str() {
                    "dissolvenza" => "D".into(),
                    "tendina" => q.dati.strip_prefix("edl=").unwrap_or("W001").into(),
                    altro => {
                        r.vicino("passaggio reso come dissolvenza", altro);
                        String::from("D")
                    }
                };
                // Chi esce, fermo sul punto del taglio.
                let prima = film.get::<Pezzo>(q.esce);
                let (bp, sp) = prima.and_then(|p| Some((film.get::<Ripresa>(p.fonte)?, p))).map_or(("BL".into(), 0), |(x, p)| {
                    let b = if x.bobina.is_empty() { String::from("AX") } else { x.bobina.split_whitespace().collect::<Vec<_>>().join("_") };
                    (b, x.tc + p.quando(p.fine()))
                });
                let _ = writeln!(o, "{num}  {bp:<8} {canali:<5} C        {0} {0} {1} {1}", tc(sp), tc(a));
                let durata = c.a(q.avanti + q.dopo);
                let _ = writeln!(o, "{num}  {bobina:<8} {canali:<5} {tipo:<4} {durata:03} {} {} {} {}", tc(si), tc(si + lungo), tc(a), tc(a + lungo));
                if let Some(x) = prima {
                    let _ = writeln!(o, "* FROM CLIP NAME: {}", x.nome);
                }
                let _ = writeln!(o, "* TO CLIP NAME: {nome}");
            }
            None => {
                let _ = writeln!(o, "{num}  {bobina:<8} {canali:<5} C        {} {} {} {}", tc(si), tc(si + lungo), tc(a), tc(a + lungo));
            }
        }
        if corsa != lungo && lungo != 0 {
            let fps = corsa as f64 / lungo as f64 * c.n as f64 / c.d as f64;
            let _ = writeln!(o, "M2   {bobina:<8} {fps:05.1}                {}", tc(si));
        }
        if passa.is_none() {
            let _ = writeln!(o, "* FROM CLIP NAME: {nome}");
        }
        if !x.file.is_empty() {
            let _ = writeln!(o, "* SOURCE FILE: {}", x.file);
        }
        for (_, e) in film.tutti::<Effetto>().filter(|(_, e)| e.su == t.id) {
            match e.tipo.as_str() {
                "cdl" => scrivi_cdl(&mut o, &e.dati),
                _ => r.perso("effetto", if e.nome.is_empty() { &e.tipo } else { &e.nome }),
            }
        }
        if p.valori.iter().next().is_some() {
            r.perso("posizione, scala, opacità e volume", nome);
        }
        // I segni del film che cadono qui.
        let primo = tagli.iter().position(|y| y.a <= p.a && p.a < y.p.fine()).is_none_or(|i| i == n);
        for (_, g) in film.tutti::<Segno>().filter(|(_, g)| g.su == serie && primo && g.a >= p.a && g.a < p.fine()) {
            let colore = if g.colore.is_empty() { "RED" } else { &g.colore };
            let _ = writeln!(o, "* LOC: {} {colore} {}", tc(si + g.a - p.a), g.nome.replace(['\n', '\r'], " "));
        }
        r.pezzi += 1;
    }
    (o, r)
}
