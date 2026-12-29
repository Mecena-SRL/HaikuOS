//! Da quello che c'è in un pacchetto del Mac a un'app: qual è il programma, come si chiama, che icona ha, che comandi dà.
//! I file restano ai percorsi che avrebbero sul Mac (`Applications/Nome.app/…`, `usr/local/…`), perché i programmi se li aspettano lì.
use super::plist::{self, Valore};
use super::*;
use alloc::borrow::ToOwned;
use haiku_pkg::EXEC;

/// Comandi che un'app dichiara al massimo.
const COMANDI: usize = 64;

#[derive(Debug, Default)]
pub struct Programma {
    pub nome: String,
    pub versione: String,
    pub roba: Roba,
    /// Il file che si apre, e quelli che si chiamano dal Terminale.
    pub prog: String,
    pub comandi: Vec<String>,
    pub finestre: bool,
    /// In PNG.
    pub icona: Option<Vec<u8>>,
}

/// Un Mach-O, letto per quello che serve qui.
struct Mach { tipo: usize, librerie: Vec<String> }

/// Le parti di un Mach-O che girano qui: per Intel a 64 bit, e per Apple Silicon, che si traduce. Se non ce n'è, perché.
/// `None`: non è un Mach-O.
fn parti(b: &[u8]) -> Option<Result<[Option<&[u8]>; 2], &'static str>> {
    const VECCHIO: &str = "È per i Mac di una volta: a 32 bit, o con processore PowerPC.";
    let uno = |b: &[u8]| match (b.get(..4)?, l32(b, 4)?) {
        (b"\xCF\xFA\xED\xFE", 0x100_0007) => Some(Some(0)),
        (b"\xCF\xFA\xED\xFE", 0x100_000C) => Some(Some(1)),
        (b"\xCF\xFA\xED\xFE" | b"\xCE\xFA\xED\xFE" | b"\xFE\xED\xFA\xCE" | b"\xFE\xED\xFA\xCF", _) => Some(None),
        _ => None,
    };
    let mut r = [None; 2];
    let lungo = match b.get(..4)? {
        b"\xCA\xFE\xBA\xBE" => false,
        b"\xCA\xFE\xBA\xBF" => true,
        _ => return Some(match uno(b)? { Some(k) => { r[k] = Some(b); Ok(r) } None => Err(VECCHIO) }),
    };
    // Anche i programmi Java cominciano così: ma lì il numero dopo è una versione, più alta.
    let n = b32(b, 4).filter(|n| (1..20).contains(n))?;
    for i in 0..n {
        let q = 8 + i * if lungo { 32 } else { 20 };
        let (at, k) = if lungo { (b64(b, q + 8)?, b64(b, q + 16)?) } else { (b32(b, q + 8)?, b32(b, q + 12)?) };
        let p = b.get(at..at.checked_add(k)?)?;
        if let Some(k) = uno(p)? { r[k] = r[k].or(Some(p)); }
    }
    Some(if r == [None; 2] { Err(VECCHIO) } else { Ok(r) })
}
fn mach(b: &[u8]) -> Option<Mach> {
    let mut m = Mach { tipo: l32(b, 12)?, librerie: Vec::new() };
    let mut at = 32;
    for _ in 0..l32(b, 16)?.min(4096) {
        let (c, k) = (l32(b, at)?, l32(b, at + 4)?);
        // Le librerie che vuole: normali, facoltative, ridate ad altri.
        if matches!(c, 0xC | 0x8000_0018 | 0x8000_001F) {
            let t = b.get(at + l32(b, at + 8)?..at + k)?;
            m.librerie.push(String::from_utf8_lossy(t.split(|&c| c == 0).next()?).into_owned());
        }
        at = at.checked_add(k.max(8))?;
    }
    Some(m)
}
/// Apre finestre: usa le librerie grafiche di Apple, da sé o con una di quelle che porta con sé.
fn grafica(m: &Mach) -> bool {
    m.librerie.iter().any(|l| ["AppKit", "Cocoa", "SwiftUI", "UIKit", "Carbon", "QtGui", "QtWidgets", "SDL", "Tk"].iter().any(|g| l.contains(&[*g, ".framework/"].concat())) || l.contains("libSDL") || l.contains("libgtk") || l.contains("libglfw"))
}

fn nome_di(p: &str) -> &str { p.rsplit('/').next().unwrap_or(p) }

/// Sceglie il programma fra i file di `a`.
pub fn programma(a: Aperto) -> Esito<Programma> {
    // Quello che non serve a farlo girare, e che in un pacchetto dà solo fastidio.
    let via = |p: &str| p.split('/').any(|x| x.starts_with("._") || matches!(x, ".DS_Store" | "_CodeSignature" | "__MACOSX") || x.ends_with(".dSYM")) || ["usr/local/share/man/", "usr/share/man/", "usr/local/share/doc/"].iter().any(|d| p.starts_with(d));
    let mut p = Programma { nome: a.nome, versione: a.versione, ..Programma::default() };
    let mut perche = "Non contiene nessun programma da aprire.";
    // I programmi che vanno bene: percorso, peso.
    let mut buoni: Vec<(String, usize, bool)> = Vec::new();
    // Un processore per tutta l'app, che non può mescolarli: Intel, se il suo programma più grosso ce l'ha.
    let quale = a.roba.iter().filter(|r| !via(&r.0)).filter_map(|r| match &r.1 { Cosa::File { byte, .. } => parti(byte)?.ok(), _ => None })
        .filter(|p| p[0].or(p[1]).and_then(|b| l32(b, 12)) == Some(2)).max_by_key(|p| p[0].or(p[1]).map_or(0, <[u8]>::len)).map_or(0, |p| p[0].is_none() as usize);
    for (q, c) in a.roba {
        let q = q.strip_prefix("private/").map_or(q.clone(), Into::into);
        if via(&q) { continue; }
        let c = match c {
            Cosa::File { byte, segni } => match parti(&byte) {
                None => Cosa::File { byte, segni },
                Some(Err(e)) => { if segni & EXEC != 0 { perche = e; } continue; }
                Some(Ok(b)) => {
                    let Some(b) = b[quale] else { continue };
                    if let Some(m) = mach(b).filter(|m| m.tipo == 2) { buoni.push((q.clone(), b.len(), grafica(&m))); }
                    // Di un programma per più processori basta la parte che gira qui.
                    let byte = if b.len() < byte.len() { b.to_vec() } else { byte };
                    Cosa::File { byte, segni: segni | EXEC }
                }
            },
            l => l,
        };
        p.roba.push((q, c));
    }
    if buoni.is_empty() { return Err(perche); }
    let leggi = |roba: &Roba, q: &str| roba.iter().find(|r| r.0 == q).and_then(|r| match &r.1 { Cosa::File { byte, .. } => Some(byte.clone()), _ => None });
    // Le app: cartelle col nome che finisce in `.app`, non dentro un'altra. Si tiene la più grossa.
    let casa = |q: &str| { let k = q.find(".app/Contents/")? + 4; Some(q[..k].to_owned()) };
    let mut app: Vec<(usize, String)> = Vec::new();
    for (q, n, _) in &buoni { if let Some(c) = casa(q) { match app.iter_mut().find(|a| a.1 == c) { Some(a) => a.0 += n, None => app.push((*n, c)) } } }
    app.sort();
    if let Some((_, c)) = app.pop() {
        let info = leggi(&p.roba, &[&c, "/Contents/Info.plist"].concat()).and_then(|b| plist::leggi(&b)).unwrap_or(Valore::Mappa(Vec::new()));
        let nome = nome_di(&c).trim_end_matches(".app");
        let scritto = |k: &str| info.testo(k).filter(|t| !t.is_empty());
        let exe = [&c, "/Contents/MacOS/", scritto("CFBundleExecutable").unwrap_or(nome)].concat();
        // Se lì c'è uno script che ne avvia un altro, si apre quello: il più grosso.
        let b = buoni.iter().filter(|b| b.0.starts_with(&*c)).max_by_key(|b| (b.0 == exe, b.1)).ok_or(perche)?;
        (p.prog, p.finestre, p.nome) = (b.0.clone(), b.2, nome.into());
        // Certe scrivono «Nome 2.6»: basta il numero.
        let numero = |t: &str| t.rsplit(' ').next().filter(|t| t.starts_with(|c: char| c.is_ascii_digit())).map(String::from);
        if let Some(v) = ["CFBundleShortVersionString", "CFBundleVersion"].iter().find_map(|k| scritto(k).and_then(numero)) { p.versione = v; }
        p.icona = scritto("CFBundleIconFile").and_then(|i| leggi(&p.roba, &[&c, "/Contents/Resources/", i.trim_end_matches(".icns"), ".icns"].concat())).and_then(|b| icona(&b));
        // In un disco intorno all'app ci sono i «leggimi»: non servono. Un pacchetto da installare invece porta quello che ha.
        if !p.roba.iter().any(|r| r.0.starts_with("usr/") || r.0.starts_with("Library/")) { p.roba.retain(|r| r.0.starts_with(&[&c, "/"].concat())); }
        buoni.retain(|b| !b.0.contains(".app/"));
        // Il Mac le tiene in Applications.
        if !c.starts_with("Applications/") && !c.contains('/') {
            let su = |q: &str| ["Applications/", q].concat();
            p.roba.iter_mut().filter(|r| r.0.starts_with(&*c)).for_each(|r| r.0 = su(&r.0));
            p.prog = su(&p.prog);
        }
    } else {
        // Da terminale. Prima chi si chiama come il pacchetto, poi chi sta in una cartella `bin`, poi il più grosso.
        let piatto = |t: &str| t.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
        let titolo = piatto(&p.nome);
        let bin = |q: &str| q.contains("bin/");
        buoni.sort_by_key(|b| (!titolo.starts_with(&piatto(nome_di(&b.0))), !bin(&b.0), usize::MAX - b.1));
        let b = &buoni[0];
        (p.prog, p.finestre) = (b.0.clone(), b.2);
        if buoni.iter().any(|b| bin(&b.0)) { buoni.retain(|b| bin(&b.0)); }
        // Un comando solo: l'app è lui. Il titolo di un pacchetto è scritto per le persone, e spesso con la versione.
        if buoni.len() == 1 || p.nome.is_empty() { p.nome = nome_di(&p.prog).into(); }
    }
    p.comandi = buoni.into_iter().filter(|b| !b.2).map(|b| b.0).take(COMANDI).collect();
    Ok(p)
}

/// L'icona più grande fino a 256 punti, in PNG; se no la più piccola fra le altre.
fn icona(b: &[u8]) -> Option<Vec<u8>> {
    let mut at = 8;
    let (mut o, mut meglio) = (None, 0);
    while let (Some(t), Some(n)) = (b.get(at..at + 4), b32(b, at + 4).filter(|&n| n > 8)) {
        let d = b.get(at + 8..at.checked_add(n)?)?;
        let lato = match t { b"icp4" => 16, b"icp5" | b"ic11" => 32, b"icp6" | b"ic12" => 64, b"ic07" => 128, b"ic08" | b"ic13" => 256, b"ic14" | b"ic09" => 512, b"ic10" => 1024, _ => 0 };
        let voto = if lato > 256 { 1100 - lato } else { lato * 16 };
        if voto > meglio && d.starts_with(b"\x89PNG") { (o, meglio) = (Some(d.to_vec()), voto); }
        at += n;
    }
    o
}
