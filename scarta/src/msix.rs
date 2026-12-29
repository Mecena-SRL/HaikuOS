//! Le app nuove di Windows (`.msix`, `.appx` e i loro gruppi `.msixbundle`, `.appxbundle`): uno ZIP con un manifesto, i file coi
//! posti dove il programma crede di averli (`VFS/`) e il registro già pronto (`Registry.dat`, `User.dat`). Formato pubblico
//! (AppxManifest, «MSIX package layout»). Girano i programmi di sempre messi in questa scatola; quelli del vecchio modello dello
//! Store (UWP) no, e quelli cifrati dallo Store non si aprono: si dice e basta.
use crate::setup::REGISTRO;
use crate::zip::{indice, Chiuso};
use crate::{n16, n32, testo, Dentro, Esito, ROTTO, TROPPO};
use alloc::borrow::Cow;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

const MANIFESTO: &str = "AppxManifest.xml";
const GRUPPO: &str = "AppxMetadata/AppxBundleManifest.xml";

/// Le cartelle di Windows, col nome che hanno sotto `VFS/` e, fra `[{` e `}]`, nel registro.
const POSTI: [(&str, &str); 14] = [
    ("ProgramFilesX64", "Program Files"), ("ProgramFilesX86", "Program Files (x86)"), ("ProgramFilesCommonX64", "Program Files/Common Files"),
    ("ProgramFilesCommonX86", "Program Files (x86)/Common Files"), ("SystemX64", "Windows/System32"), ("SystemX86", "Windows/SysWOW64"),
    ("System", "Windows/System32"), ("Windows", "Windows"), ("Fonts", "Windows/Fonts"), ("Common AppData", "ProgramData"),
    ("AppData", "home/user/AppData/Roaming"), ("Local AppData", "home/user/AppData/Local"), ("LocalAppDataLow", "home/user/AppData/LocalLow"),
    ("Profile", "home/user"),
];

/// Cifrati dallo Store: `EXPH` un'app, `EXBH` un gruppo.
fn cifrato(b: &[u8]) -> bool {
    b.starts_with(b"EXPH") || b.starts_with(b"EXBH")
}

pub fn riconosci(b: &[u8]) -> bool {
    cifrato(b) || b.starts_with(b"PK\x03\x04") && indice(b).is_some_and(|v| v.iter().any(|f| [MANIFESTO, GRUPPO].contains(&&*f.nome)))
}

/// I segni di un XML in fila: nome senza prefisso, attributi, e il testo che segue.
fn segni(x: &str) -> impl Iterator<Item = (&str, &str, &str)> {
    x.split('<').skip(1).filter_map(|s| {
        let (t, dopo) = s.split_once('>')?;
        let (n, a) = t.split_once(char::is_whitespace).unwrap_or((t.trim_end_matches('/'), ""));
        Some((n.rsplit(':').next()?, a, dopo.trim()))
    })
}
fn attr(a: &str, nome: &str) -> Option<String> {
    let mut r = a;
    while let Some((k, v)) = r.split_once('=') {
        let v = v.trim_start();
        let q = v.chars().next().filter(|c| "\"'".contains(*c))?;
        let (v, dopo) = v[1..].split_once(q)?;
        if k.trim().rsplit(':').next() == Some(nome) { return Some(piano(v)); }
        r = dopo;
    }
    None
}
fn piano(t: &str) -> String {
    t.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}
/// Nello ZIP i nomi hanno i caratteri strani come in un indirizzo (`%20`).
fn nome(t: &str) -> String {
    let (b, mut o, mut i) = (t.as_bytes(), Vec::new(), 0);
    while i < b.len() {
        match t.get(i + 1..i + 3).filter(|_| b[i] == b'%').and_then(|h| u8::from_str_radix(h, 16).ok()) {
            Some(c) => { o.push(c); i += 3 }
            None => { o.push(b[i]); i += 1 }
        }
    }
    testo(&o).replace('\\', "/")
}

/// Dove sta l'app di cui parla un `.appinstaller`.
pub fn rimando(b: &[u8]) -> Option<String> {
    let t = testo(b);
    let u = segni(&t).filter(|s| ["MainBundle", "MainPackage"].contains(&s.0)).find_map(|s| attr(s.1, "Uri"));
    u.filter(|u| u.starts_with("https://") && t.contains("<AppInstaller"))
}

pub fn apri(b: &[u8], max: usize) -> Esito<Dentro> {
    if cifrato(b) {
        return Err("È protetta dal Microsoft Store: si apre solo con l'account di chi l'ha presa, su Windows.");
    }
    let v = indice(b).ok_or(ROTTO)?;
    let leggi = |n: &str| v.iter().find(|f| f.nome == n).and_then(|f| f.apri(b)).map(|b| testo(b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&b)));
    if let Some(m) = leggi(GRUPPO) {
        // Un gruppo ha un pacchetto per ogni processore, più quelli delle lingue e delle misure dello schermo.
        let voto = |a: &str| ["x64", "neutral", "x86"].iter().position(|x| x == &a);
        let app = segni(&m).filter(|s| s.0 == "Package" && attr(s.1, "Type").as_deref() == Some("application"));
        let (_, f) = app.filter_map(|s| Some((voto(&attr(s.1, "Architecture").unwrap_or("neutral".into()).to_lowercase())?, attr(s.1, "FileName")?))).min().ok_or("È fatto per un altro processore.")?;
        let f = v.iter().find(|x| nome(&x.nome) == f).ok_or(ROTTO)?;
        if f.size > max { return Err(TROPPO); }
        return apri(&f.apri(b).ok_or(ROTTO)?, max);
    }
    let m = leggi(MANIFESTO).ok_or(ROTTO)?;
    let mut d = Dentro { radice: true, ..Dentro::default() };
    let (mut casa, mut logo, mut psf, mut winui, mut app) = (String::new(), String::new(), false, false, false);
    for (n, a, dopo) in segni(&m) {
        match n {
            "Identity" => {
                if !["x64", "x86", "neutral"].contains(&&*attr(a, "ProcessorArchitecture").unwrap_or("neutral".into()).to_lowercase()) { return Err("È fatto per un altro processore."); }
                let v = attr(a, "Version").unwrap_or_default();
                casa = format!("Program Files/WindowsApps/{}_{v}/", attr(a, "Name").unwrap_or_default());
                d.versione = v;
            }
            "DisplayName" if d.nome.is_empty() => d.nome = piano(dopo),
            "Logo" if logo.is_empty() => logo = nome(dopo),
            "Application" => {
                app = true;
                let e = |k| attr(a, k).unwrap_or_default();
                // Un programma di sempre, non uno del modello dello Store.
                if e("EntryPoint") == "Windows.FullTrustApplication" || e("TrustLevel") == "mediumIL" || ["win32App", "packagedClassicApp"].contains(&&*e("RuntimeBehavior")) {
                    d.menu.push(nome(&e("Executable")));
                }
            }
            "VisualElements" => {
                if d.nome.is_empty() || d.nome.starts_with("ms-resource:") { d.nome = attr(a, "DisplayName").unwrap_or_default(); }
                if let Some(l) = attr(a, "Square44x44Logo") { logo = nome(&l); }
            }
            "PackageDependency" if attr(a, "Name").is_some_and(|n| n.starts_with("Microsoft.WindowsAppRuntime") || n.starts_with("Microsoft.UI.Xaml")) => winui = true,
            "FileType" => d.apre.extend(dopo.strip_prefix('.').filter(|e| !e.is_empty() && e.bytes().all(|c| c.is_ascii_alphanumeric())).map(str::to_lowercase)),
            _ => {}
        }
    }
    if !app { return Err("Non è un'app: è un pezzo che serve ad altre."); }
    if winui { return Err("È fatta con WinUI, che HaikuOS non ha ancora."); }
    if d.menu.is_empty() { return Err("È un'app fatta solo per il Microsoft Store (UWP), che HaikuOS non sa ancora aprire."); }
    // Il nome vero può stare fra le risorse: allora lo dice il programma.
    if d.nome.starts_with("ms-resource:") { d.nome.clear(); }
    // Chi deve adattare un programma vecchio lo fa partire da un altro: quello vero è scritto accanto.
    if d.menu.iter().any(|m| m.to_lowercase().contains("psflauncher")) {
        psf = true;
        let c = leggi("config.json").unwrap_or_default();
        d.menu = c.split("\"executable\"").skip(1).filter_map(|r| Some(r.split('"').nth(1)?.replace("\\\\", "/").replace('\\', "/"))).collect();
    }
    let posto = |p: &str| match p.strip_prefix("VFS/").and_then(|r| r.split_once('/')) {
        Some((c, r)) => POSTI.iter().find(|x| x.0.eq_ignore_ascii_case(c)).map(|x| format!("{}/{r}", x.1)),
        None => Some(format!("{casa}{p}")),
    };
    let mut tot = 0;
    let mut icone: Vec<(usize, &Chiuso)> = Vec::new();
    let pancia = logo.rsplit_once('.').map_or(&*logo, |x| x.0).to_lowercase();
    let mut reg = String::new();
    for f in &v {
        let p = nome(&f.nome);
        if !pancia.is_empty() && p.to_lowercase().strip_prefix(&*pancia).is_some_and(|r| r.starts_with('.') && r.ends_with(".png") && !r.contains("contrast")) { icone.push((f.size, f)); }
        if ["AppxBlockMap.xml", "AppxSignature.p7x", "[Content_Types].xml"].contains(&&*p) || p.starts_with("AppxMetadata/") || psf && p.starts_with("Psf") { continue; }
        tot += f.size;
        if tot > max { return Err(TROPPO); }
        let b = f.apri(b).ok_or(ROTTO)?;
        match &*p {
            "Registry.dat" => chiavi(&b, "HKLM", &casa, &mut reg),
            "User.dat" => chiavi(&b, "HKCU", &casa, &mut reg),
            "UserClasses.dat" => chiavi(&b, "HKCU\\Software\\Classes", &casa, &mut reg),
            _ => d.file.extend(posto(&p).map(|p| (p, b))),
        }
    }
    if !reg.is_empty() { d.file.push((REGISTRO.into(), reg.into_bytes())); }
    d.menu = d.menu.iter().filter_map(|m| posto(m)).collect();
    d.icona = icone.into_iter().max_by_key(|i| i.0).and_then(|i| i.1.apri(b));
    Ok(d)
}

/// Le chiavi di un registro pronto (`regf`), nelle righe che rilegge `apps/hcrt/src/reg.rs`.
fn chiavi(b: &[u8], sotto: &str, casa: &str, o: &mut String) {
    let Some(r) = n32(b, 0x24).filter(|_| b.starts_with(b"regf")) else { return };
    let mut da = Vec::from([(r, String::new(), 0)]);
    let mut giri = 0;
    while let Some((k, su, fondo)) = da.pop() {
        giri += 1;
        // Un file rotto può girare in tondo.
        if giri > 200_000 || fondo > 64 { return; }
        let Some(_) = chiave(b, k, &su, fondo, sotto, casa, o, &mut da) else { continue };
    }
}

/// Una riga non può avere segni di controllo, e `%` li annuncia.
fn sicuro(t: &str) -> String {
    t.chars().fold(String::new(), |mut o, c| { if c < ' ' || c == '%' { o += &format!("%{:02x}", c as u32) } else { o.push(c) } o })
}

#[allow(clippy::too_many_arguments)]
fn chiave(b: &[u8], k: usize, su: &str, fondo: usize, sotto: &str, casa: &str, o: &mut String, da: &mut Vec<(usize, String, usize)>) -> Option<()> {
    let cella = |p: usize| b.get(p.checked_add(0x1004)?..);
    let lettere = |c: &[u8], at: usize, n: usize, strette: bool| Some(match c.get(at..at + n)? {
        t if strette => t.iter().map(|&c| c as char).collect::<String>(),
        t => largo(t),
    });
    let c = cella(k)?;
    if !c.starts_with(b"nk") { return None; }
    let qui = if fondo == 0 { String::new() } else {
        let n = lettere(c, 76, n16(c, 72)?, n16(c, 2)? & 0x20 != 0)?;
        if su.is_empty() { n } else { format!("{su}\\{n}") }
    };
    // I nomi che aveva nel registro di chi l'ha preparato, o già dalla radice della sua parte.
    let basso = qui.to_lowercase();
    let intera = if basso == "registry" || basso == "registry\\machine" || basso == "registry\\user" { String::new() } else if basso.starts_with("registry\\machine\\") {
        format!("HKLM\\{}", &qui[17..])
    } else if basso.starts_with("registry\\user\\") {
        let r = &qui[14..];
        let (chi, r) = r.split_once('\\').unwrap_or((r, ""));
        let cima = if chi.to_lowercase().ends_with("_classes") { "HKCU\\Software\\Classes" } else { "HKCU" };
        if r.is_empty() { String::new() } else { format!("{cima}\\{r}") }
    } else if qui.is_empty() { String::new() } else { format!("{sotto}\\{qui}") };
    if !intera.is_empty() {
        let nome = sicuro(&intera);
        *o += &format!("+\t{nome}\n");
        let l = n32(c, 40).and_then(cella);
        for i in 0..n32(c, 36)? {
            let Some(v) = l.and_then(|l| n32(l, 4 * i)).and_then(cella).filter(|v| v.starts_with(b"vk")) else { break };
            let (n, m, tipo) = (n16(v, 2)?, n32(v, 4)?, n32(v, 12)?);
            let dati: Cow<[u8]> = if m >> 31 != 0 { v.get(8..8 + (m & 7).min(4))?.into() } else { grande(b, n32(v, 8)?, m)? };
            let dati = if matches!(tipo, 1 | 2 | 7) { posti(&dati, casa).into() } else { dati };
            *o += &format!("=\t{nome}\t{}\t{tipo}\t", sicuro(&lettere(v, 20, n, n16(v, 16)? & 1 != 0)?));
            dati.iter().for_each(|b| *o += &format!("{b:02x}"));
            o.push('\n');
        }
    }
    if n32(c, 20)? > 0 {
        let mut liste = Vec::from([n32(c, 28)?]);
        while let Some(l) = liste.pop().and_then(cella) {
            let (n, passo) = (n16(l, 2)?, if l.starts_with(b"lf") || l.starts_with(b"lh") { 8 } else { 4 });
            for i in 0..n {
                let p = n32(l, 4 + passo * i)?;
                if l.starts_with(b"ri") { liste.push(p) } else { da.push((p, qui.clone(), fondo + 1)) }
            }
            if liste.len() > 4096 { return None; }
        }
    }
    Some(())
}

/// I dati di un valore; oltre i 16 KB sono a pezzi (`db`).
fn grande(b: &[u8], p: usize, m: usize) -> Option<Cow<'_, [u8]>> {
    let cella = |p: usize| b.get(p.checked_add(0x1004)?..);
    let c = cella(p)?;
    if m <= 16344 || !c.starts_with(b"db") { return c.get(..m).map(Into::into); }
    let (l, mut o) = (cella(n32(c, 4)?)?, Vec::new());
    for i in 0..n16(c, 2)? {
        o.extend(cella(n32(l, 4 * i)?)?.get(..(m - o.len()).min(16344))?);
    }
    Some(o.into())
}

fn largo(b: &[u8]) -> String {
    String::from_utf16_lossy(&b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>())
}

/// `[{ProgramFilesX64}]\X` diventa il percorso di qui.
fn posti(b: &[u8], casa: &str) -> Vec<u8> {
    let mut t = largo(b);
    if !t.contains("[{") { return b.into(); }
    for (n, p) in POSTI.iter().copied().chain([("AppVPackageRoot", casa.trim_end_matches('/')), ("PackageRoot", casa.trim_end_matches('/'))]) {
        t = t.replace(&format!("[{{{n}}}]"), &format!("C:\\{}", p.replace('/', "\\")));
    }
    t.encode_utf16().flat_map(u16::to_le_bytes).collect()
}
