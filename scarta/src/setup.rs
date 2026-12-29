//! Un programma di installazione che non si sa leggere gira nella sandbox: qui si guarda che cosa ha messo al suo posto, e se
//! ne fa un'app come le altre. Il programma da aprire lo dicono i collegamenti del menu Start e della scrivania (`.lnk`, formato pubblico
//! MS-SHLLINK; li scrive `apps/huser/src/link.rs`), nome e versione il registro (`apps/hcrt/src/reg.rs`).
use crate::app::{est, installatore, Pe};
use crate::{n16, n32, testo, Dentro};
use alloc::string::String;
use alloc::vec::Vec;

/// Dove le nostre librerie tengono il registro dell'app.
pub const REGISTRO: &str = "home/user/.registro";

/// Dentro al pacchetto ma non da aprire: pezzi di Windows, programmi che installano o tolgono.
pub(crate) fn di_servizio(p: &str) -> bool {
    let p = p.to_lowercase();
    let nome = p.rsplit('/').next().unwrap_or(&p);
    p.starts_with("windows/") || p.contains("/common files/") || p.contains("installshield") || nome.starts_with("unins") || installatore(nome, None)
}

/// Dove porta un collegamento, dalla radice.
fn porta(b: &[u8]) -> Option<String> {
    let (segni, p) = (n32(b, 20).filter(|_| n32(b, 0) == Some(0x4C))?, 0x4C);
    let p = if segni & 1 != 0 { p + 2 + n16(b, p)? } else { p };
    if segni & 2 == 0 { return None; }
    let largo = if n32(b, p + 4)? >= 0x24 { n32(b, p + 28)? } else { 0 };
    let t = if largo != 0 {
        String::from_utf16_lossy(&b.get(p + largo..)?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect::<Vec<_>>())
    } else {
        testo(b.get(p + n32(b, p + 16)?..)?.split(|&c| c == 0).next()?)
    };
    Some(t.get(3..)?.replace('\\', "/"))
}

/// I valori scritti sotto le chiavi `Uninstall`: chiave, nome, testo.
fn tolti(b: &[u8]) -> Vec<(String, String, String)> {
    testo(b).lines().filter_map(|l| {
        let mut c = l.split('\t');
        let (Some("="), k, n, _, d) = (c.next(), c.next()?, c.next()?, c.next()?, c.next()?) else { return None };
        let d: Vec<u16> = (0..d.len() / 4).filter_map(|i| u16::from_str_radix(d.get(4 * i..4 * i + 4)?, 16).ok().map(u16::swap_bytes)).take_while(|&c| c != 0).collect();
        k.to_lowercase().contains("\\uninstall\\").then(|| (k.into(), n.into(), String::from_utf16_lossy(&d)))
    }).collect()
}

/// La cartella da cui il programma di installazione è partito.
const ACCANTO: &str = "app/";

/// I file lasciati da un programma di installazione, coi percorsi dalla radice. `None` se fra loro non c'è un programma nuovo.
pub fn raccolto(file: Vec<(String, Vec<u8>)>) -> Option<Dentro> {
    let mut d = Dentro { radice: true, ..Dentro::default() };
    let (mut menu, mut reg) = (Vec::new(), Vec::new());
    for (p, b) in file {
        match (est(&p).as_str(), &p) {
            ("lnk", p) => {
                // Prima quelli sulla scrivania, poi quelli che si chiamano come la loro cartella.
                let mut v = p.rsplit('/').map(|n| n.to_lowercase());
                let (nome, sopra) = (v.next().unwrap_or_default(), v.next().unwrap_or_default());
                menu.extend(porta(&b).map(|t| (if sopra == "desktop" { 0 } else if nome.trim_end_matches(".lnk") == sopra { 1 } else { 2 }, t)));
            }
            (_, p) if p == REGISTRO => { reg = tolti(&b); d.file.push((p.clone(), b)) }
            _ if p.to_lowercase().starts_with("windows/temp/") => {}
            _ => d.file.push((p, b)),
        }
    }
    // Quel che sta accanto al programma di installazione conta solo se non c'è altro: è l'app portatile, scompattata lì.
    let (accanto, fuori): (Vec<_>, Vec<_>) = d.file.into_iter().partition(|f| f.0.starts_with(ACCANTO));
    let solo = !fuori.iter().any(|f| est(&f.0) == "exe");
    d.file = fuori;
    d.file.extend(accanto.into_iter().filter(|_| solo).map(|(p, b)| (p[ACCANTO.len()..].into(), b)));
    let programmi: Vec<&String> = d.file.iter().filter(|f| est(&f.0) == "exe" && !di_servizio(&f.0) && Pe::apri(&f.1).is_some()).map(|f| &f.0).collect();
    menu.sort_by_key(|m| m.0);
    d.menu = menu.into_iter().filter_map(|m| programmi.iter().find(|p| p.eq_ignore_ascii_case(&m.1)).map(|p| String::from(&***p))).collect();
    // La chiave del registro che parla della sua cartella, se no l'ultima: prima può esserci quella di una libreria.
    let casa = d.menu.first().or(programmi.first().copied())?.rsplit_once('/')?.0.replace('/', "\\").to_lowercase();
    let nome = |x: &&(String, String, String)| x.1.eq_ignore_ascii_case("DisplayName") && !x.2.is_empty();
    let chiave = reg.iter().filter(nome).rfind(|n| reg.iter().any(|x| x.0 == n.0 && x.2.to_lowercase().contains(&casa))).or(reg.iter().rfind(nome));
    if let Some((k, _, n)) = chiave {
        d.nome = n.clone();
        d.versione = reg.iter().find(|x| x.0 == *k && x.1.eq_ignore_ascii_case("DisplayVersion")).map_or(String::new(), |x| x.2.clone());
    }
    Some(d)
}
