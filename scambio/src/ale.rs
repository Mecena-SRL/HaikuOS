//! ALE (Avid Log Exchange): l'elenco delle riprese coi loro dati, a tabulazioni. Il montaggio non c'è.
use crate::cantiere::{leggi_tc, Cantiere, MASSIMO};
use crate::{Errore, Resoconto};
use alloc::{format, string::String, vec::Vec};
use core::fmt::Write;
use haiku_moviola::film::{Ripresa, Serie};
use haiku_moviola::{Cadenza, Film};

/// Le colonne che hanno un campo nella ripresa.
const NOTE: [&str; 9] = ["Name", "Tape", "Start", "End", "Duration", "Source File", "Scene", "Take", "Comments"];

fn cadenza(s: &str) -> Option<Cadenza> {
    Some(match s.trim() {
        "23.976" | "23.98" => Cadenza { n: 24000, d: 1001 },
        "29.97" => Cadenza { n: 30000, d: 1001 },
        "59.94" => Cadenza { n: 60000, d: 1001 },
        x => Cadenza { n: x.parse().ok().filter(|n| (1..=1000).contains(n))?, d: 1 },
    })
}

pub fn leggi(nome: &str, testo: &str, fps: Option<Cadenza>) -> Result<(Film, Resoconto), Errore> {
    let mut r = Resoconto::default();
    let mut righe = testo.lines().map(|l| l.trim_end_matches('\r'));
    let mut c = None;
    for l in righe.by_ref() {
        if let Some(v) = l.strip_prefix("FPS\t") {
            c = cadenza(v);
        }
        if l.trim() == "Column" {
            break;
        }
    }
    let c = c.or(fps).unwrap_or_default();
    let colonne: Vec<&str> = righe.by_ref().find(|l| !l.trim().is_empty()).map(|l| l.split('\t').collect()).unwrap_or_default();
    if !colonne.contains(&"Name") {
        return Err(Errore::Rotto("ALE senza la colonna Name".into()));
    }
    let serie = Serie { nome: nome.into(), fps: c, larga: 1920, alta: 1080, hz: 48000, ..Default::default() };
    let mut k = Cantiere::nuovo(nome, serie);
    let dati = righe.skip_while(|l| l.trim() != "Data").skip(1).filter(|l| !l.trim().is_empty());
    for (n, riga) in dati.take(MASSIMO).enumerate() {
        let campi: Vec<&str> = riga.split('\t').collect();
        let v = |q: &str| colonne.iter().position(|c| *c == q).and_then(|i| campi.get(i)).map_or("", |x| x.trim());
        let (inizio, fine) = (leggi_tc(c, v("Start")).unwrap_or(0), leggi_tc(c, v("End")).unwrap_or(0));
        let lunga = if fine > inizio { fine - inizio } else { leggi_tc(c, v("Duration")).unwrap_or(0) };
        let mut x = Ripresa {
            nome: v("Name").into(),
            file: v("Source File").into(),
            bobina: v("Tape").into(),
            scena: v("Scene").into(),
            ciak: v("Take").into(),
            nota: v("Comments").into(),
            tc: inizio,
            lunga,
            fps: c,
            ..Default::default()
        };
        // Le altre colonne si tengono per riscriverle.
        for (col, val) in colonne.iter().zip(&campi) {
            if !val.is_empty() && !col.is_empty() && !NOTE.contains(col) {
                x.altro.push((format!("ale:{}", col.replace(['=', '\t'], " ")), (*val).into()));
            }
        }
        k.ripresa(&format!("{n}"), || x);
    }
    r.vicino("un ALE ha le riprese, non il montaggio", nome);
    Ok((k.chiudi(), r))
}

pub fn scrivi(film: &Film) -> (String, Resoconto) {
    let riprese: Vec<&Ripresa> = film.tutti::<Ripresa>().map(|x| x.1).collect();
    let c = riprese.first().map_or_else(Cadenza::default, |x| x.fps);
    let mut colonne: Vec<String> = NOTE.iter().map(|s| (*s).into()).collect();
    for (k, _) in riprese.iter().flat_map(|x| &x.altro) {
        if let Some(k) = k.strip_prefix("ale:") {
            if !colonne.iter().any(|c| c == k) {
                colonne.push(k.into());
            }
        }
    }
    let fps = if c.d == 1001 { format!("{:.3}", c.n as f64 / 1001.0) } else { format!("{}", c.n / c.d.max(1)) };
    let mut o = format!("Heading\nFIELD_DELIM\tTABS\nFPS\t{fps}\n\nColumn\n{}\n\nData\n", colonne.join("\t"));
    for x in &riprese {
        let tc = |t| x.fps.timecode(t, x.fps.salta());
        let v = colonne.iter().map(|col| match col.as_str() {
            "Name" => x.nome.clone(),
            "Tape" => x.bobina.clone(),
            "Start" => tc(x.tc),
            "End" => tc(x.tc + x.lunga),
            "Duration" => tc(x.lunga),
            "Source File" => x.file.clone(),
            "Scene" => x.scena.clone(),
            "Take" => x.ciak.clone(),
            "Comments" => x.nota.clone(),
            k => x.altro.iter().find(|(a, _)| a.strip_prefix("ale:") == Some(k)).map_or_else(String::new, |a| a.1.clone()),
        });
        let v: Vec<String> = v.map(|s| s.replace(['\t', '\n', '\r'], " ")).collect();
        let _ = writeln!(o, "{}", v.join("\t"));
    }
    (o, Resoconto::default())
}
