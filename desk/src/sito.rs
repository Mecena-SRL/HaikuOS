//! Un sito come app (docs/package-format.md §6): dalla sua pagina si leggono nome, indirizzo di partenza e
//! icona (il manifest web, se no `apple-touch-icon` e l'icona della pagina) e se ne fa un `.hpk` di sola
//! descrizione, senza programma: lo apre il nostro Browser, senza barra dell'indirizzo.
use crate::apps::web::{libera, Net};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use web::http::{Client, Response};
use web::url::Url;

const NO: &str = "Il sito non risponde.";

/// Quante icone si provano prima di lasciare la tessera con l'iniziale.
const PROVE: usize = 4;

/// È l'indirizzo di un sito? Solo `https`, scritto per intero.
pub fn indirizzo(t: &str) -> bool {
    t.starts_with("https://") && t.len() < 1000 && t.bytes().all(|c| c.is_ascii_graphic() && c != b'"' && c != b'\\') && Url::parse(t).is_ok()
}

fn prendi(c: &mut Client<Net>, u: &Url) -> Option<Response> {
    c.get(u).ok().filter(|r| (200..300).contains(&r.status))
}

/// La parte di un indirizzo che il manifest del pacchetto sa tenere: senza `#` (lì comincia un commento).
fn pulito(u: &Url) -> Option<String> {
    let s = u.as_string();
    let s = s.split('#').next()?;
    indirizzo(s).then(|| s.into())
}

/// Sito di un indirizzo, senza porta: `open.spotify.com`.
pub fn host(u: &str) -> &str {
    let u = u.split_once("://").map_or(u, |p| p.1);
    u.split(['/', '?', '#', ':']).next().unwrap_or("")
}

/// Il nome dell'app: senza i segni che un file non può avere, al più 64 byte, mai quello di un'app del sistema.
fn nome(t: &str, host: &str) -> String {
    let t: String = t.chars().map(|c| if c.is_control() || matches!(c, '/' | '\\' | '"' | '#' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}') { ' ' } else { c }).collect();
    let mut t: String = t.split_whitespace().collect::<Vec<_>>().join(" ").trim_start_matches(['.', ' ']).into();
    while t.len() > 56 {
        t.pop();
    }
    let mut t: String = t.trim_end().into();
    if t.is_empty() {
        t = host.trim_start_matches("www.").into();
    }
    if crate::pacchetti::nomi_del_sistema().any(|a| a == crate::fs::lower(&t)) {
        t.push_str(" web");
    }
    t
}

/// Quanto conta un'icona: PNG grande (fino a 512) prima, poi SVG, poi le piccole.
fn voto(sizes: &str, src: &str) -> u32 {
    let lato = sizes.split_whitespace().filter_map(|s| s.split(['x', 'X']).next()?.parse::<u32>().ok()).filter(|&n| n <= 512).max();
    match lato {
        Some(n) if n >= 128 => 1000 + n,
        _ if src.split('?').next().is_some_and(|s| s.ends_with(".svg")) => 900,
        n => n.unwrap_or(1),
    }
}

/// Il pacchetto del sito `url`.
pub fn pacco(url: &str) -> Result<Vec<u8>, &'static str> {
    let u = Url::parse(url).ok().filter(|_| indirizzo(url)).ok_or("Serve un indirizzo che comincia per https://.")?;
    let mut c = Client::new(Net(crate::vie::BROWSER)).with_policies();
    let r = prendi(&mut c, &u).ok_or(NO)?;
    let pagina = r.url.clone();
    let doc = web::html::tree::parse_within(&String::from_utf8_lossy(&r.body), false, libera());
    let links = |rel: &str| -> Vec<(String, String)> {
        doc.find_all("link")
            .into_iter()
            .filter_map(|n| doc.element(n))
            .filter(|e| e.attr("rel").is_some_and(|r| r.split_whitespace().any(|r| r.eq_ignore_ascii_case(rel))))
            .filter_map(|e| Some((pagina.join(e.attr("href")?).ok()?.as_string(), e.attr("sizes").unwrap_or("").into())))
            .collect()
    };
    let manifest = links("manifest").first().and_then(|(m, _)| {
        let m = Url::parse(m).ok()?;
        let t = prendi(&mut c, &m)?;
        web::host::storage::parse_manifest(&String::from_utf8_lossy(&t.body), &m)
    });
    let titolo = doc.find_all("title").first().map(|&t| doc.text_content(t)).unwrap_or_default();
    let host = host(&pagina.as_string()).to_ascii_lowercase();
    let m = manifest.unwrap_or_default();
    // Del titolo basta il nome: «PyPI · The Python Package Index» → «PyPI».
    let titolo = titolo.split(['|', '·', '–', '—', ':', ',']).flat_map(|p| p.split(" - ")).find(|p| !p.trim().is_empty()).unwrap_or("");
    let scelto = [m.short_name.as_str(), m.name.as_str(), titolo].into_iter().find(|s| !s.trim().is_empty()).unwrap_or("");
    let nome = nome(scelto, &host);
    // Si parte da dove dice il manifest, se resta sullo stesso sito.
    let avvio = Url::parse(&m.start_url).ok().filter(|s| s.origin() == pagina.origin()).and_then(|s| pulito(&s));
    let avvio = avvio.or_else(|| pulito(&pagina)).ok_or("Questo indirizzo non si può installare.")?;
    let mut icone: Vec<(u32, String)> = m.icons.iter().map(|i| (voto(&i.sizes, &i.src), i.src.clone())).collect();
    for (rel, base) in [("apple-touch-icon", 1180), ("icon", 0)] {
        icone.extend(links(rel).into_iter().map(|(src, sizes)| (if base > 0 { base } else { voto(&sizes, &src) }, src)));
    }
    icone.sort_by_key(|i| core::cmp::Reverse(i.0));
    let icona = icone.iter().take(PROVE).find_map(|(_, src)| {
        let b = prendi(&mut c, &Url::parse(src).ok()?)?.body;
        crate::pacchetti::icona(&b).map(|_| b)
    });
    let id: String = host.split('.').map(|p| p.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect::<String>()).filter(|p| !p.is_empty()).collect::<Vec<_>>().join(".");
    let mut toml = format!("id = \"sito.{id}\"\nname = \"{nome}\"\nversion = \"1.0.0\"\narch = \"any\"\nentry = \"sito\"\nsite = \"{avvio}\"\n");
    let file: Vec<(&str, &[u8], u32)> = match &icona {
        Some(b) => {
            toml.push_str("icon = \"icona\"\n");
            alloc::vec![("icona", &b[..], 0)]
        }
        None => Vec::new(),
    };
    // Nessuno lo firma: dentro non c'è codice (`Package::sito`).
    haiku_pkg::pack(&toml, &file, &[7; 32], &[0; 64]).map_err(crate::pacchetti::perche)
}
