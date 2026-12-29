//! Un programma per Windows o per Mac. Per Mac: un `.dmg`, un `.pkg` o uno `.zip`. Per Windows: un programma di installazione, che non si esegue (`scarta` ne prende i file), uno `.zip` coi suoi
//! file, o l'`.exe` da solo. Quello che si fa con loro è lo stesso della scrivania (`scarta/src/app.rs`): qui c'è più memoria.
use crate::app::presenta;
use crate::rete::Rete;
use crate::{no, passo, Res};
use haiku_scarta::mac::{self, Cosa};
use haiku_scarta::{app, Dentro};
use std::io::Write;

/// Quanto può uscirne.
pub const MAX: usize = 3 << 30;

/// Un file, o un indirizzo, di un programma per Windows o per Mac?
pub fn suo(cosa: &str) -> bool {
    let c = cosa.split(['?', '#']).next().unwrap_or("").to_ascii_lowercase();
    [".exe", ".msi", ".zip", ".dmg", ".pkg", ".appinstaller"].iter().any(|e| c.ends_with(e)) || c.rsplit_once('.').is_some_and(|x| haiku_scarta::MSIX.contains(&x.1))
}

pub fn fai(cosa: &str, chiedi: bool) -> Res<()> {
    let nome = cosa.split(['?', '#']).next().and_then(|c| c.rsplit('/').next()).unwrap_or(cosa);
    let (mut link, mut cosa) = (cosa.starts_with("https://"), cosa.to_string());
    let mut b = if link {
        scarica(&mut Rete::default(), &cosa)?
    } else {
        std::fs::read(&cosa).map_err(no("Il file non si legge."))?
    };
    // Un `.appinstaller` dice solo dove sta l'app.
    if let Some(u) = haiku_scarta::rimando(&b) {
        b = scarica(&mut Rete::default(), &u)?;
        (link, cosa) = (true, u);
    }
    passo(50, "Prendo i suoi file");
    let (mut d, mut dal_mac) = (Dentro::default(), None);
    if mac::riconosci(&b) {
        dal_mac = Some(mac::apri(&b, MAX)?);
    } else if b.starts_with(b"PK") && !haiku_scarta::riconosci(&b) {
        d = sciolto(&b, nome)?;
        if !d.file.iter().any(|f| f.0.to_lowercase().ends_with(".exe")) && d.file.iter().any(|f| haiku_scarta::is_mac(&f.1)) {
            let roba = d.file.drain(..).map(|f| (f.0, Cosa::File { byte: f.1, segni: 0 })).collect();
            dal_mac = Some(mac::Aperto { nome: app::dal_nome(nome).0, roba, ..Default::default() });
        }
    } else if haiku_scarta::riconosci(&b) {
        d = haiku_scarta::apri(&b, MAX)?;
        drop(b);
    } else {
        d.file.push((nome.into(), b));
    }
    passo(60, "Metto insieme l'app");
    let p = match dal_mac {
        Some(a) => app::da_mac(a)?,
        None => app::da_installare(&d)?,
    };
    let v = p.versione.map(|n| n.to_string()).join(".");
    let da = if link { cosa["https://".len()..].split('/').next().unwrap_or("") } else { "" };
    if !presenta(chiedi, format!("{}\t{}\t0\t{}\t{da}\t\t", p.nome, if v == "0.0.0" { "" } else { &v }, p.lungo))? {
        return Ok(());
    }
    scrivi(p)
}

pub fn scarica(rete: &mut Rete, url: &str) -> Res<Vec<u8>> {
    let mut fatti = 0u64;
    passo(1, "Scarico il programma");
    let r = rete.prendi(url, None, |n| {
        fatti = fatti.wrapping_add(n);
        passo((fatti >> 21).min(48) + 1, "Scarico il programma");
    });
    r.map_err(|e| e.map_or_else(|e| e, |n| format!("Il sito dice di no (risposta {n}).")))
}

/// Il pacchetto, sull'uscita.
pub fn scrivi(p: app::Pacco) -> Res<()> {
    let (mut o, mut qui) = (std::io::BufWriter::with_capacity(1 << 18, std::io::stdout().lock()), 0);
    p.scrivi(|b| {
        for b in b.chunks(1 << 20) {
            o.write_all(b)?;
            qui += b.len() as u64;
            passo(70 + 30 * qui / p.lungo.max(1), "Metto insieme l'app");
        }
        Ok(())
    }).and_then(|_| o.flush()).map_err(|_: std::io::Error| "L'app non si è potuta scrivere.".into())
}

/// Uno `.zip` col programma dentro, senza la cartella che tiene insieme tutto. Se ne ha più d'uno, quello che si chiama come lui.
fn sciolto(b: &[u8], nome: &str) -> Res<Dentro> {
    let mut file = crate::progetto::zip(b, |n| Some(n.replace('\\', "/"))).ok_or("L'archivio è rovinato.")?;
    let cima = file.first().and_then(|f| f.0.split_once('/')).map(|x| format!("{}/", x.0)).filter(|c| file.iter().all(|f| f.0.starts_with(c.as_str())));
    if let Some(c) = &cima {
        file.iter_mut().for_each(|f| _ = f.0.drain(..c.len()));
    }
    let come = format!("{nome}{}", cima.unwrap_or_default()).to_lowercase();
    let menu = file.iter().filter_map(|f| f.0.to_lowercase().strip_suffix(".exe").filter(|n| come.contains(n)).map(|_| f.0.clone())).collect();
    Ok(Dentro { file, menu, ..Dentro::default() })
}
