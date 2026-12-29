//! Da un `.exe` a un'app in un file solo (`.hwin`, docs/compat-layer.md §0.1): il programma con la sua cartella (o, se sta
//! fra le cose della persona, con le sole `.dll` che gli servono), il nome e l'icona scritti dentro. È lo stesso pacchetto delle app Linux (`officina::Banco` lo
//! mette in Applicazioni), fatto qui perché non c'è niente da scaricare. Un programma di installazione (`.msi`, NSIS, Inno Setup) non si
//! esegue: `scarta` ne prende i file. Lo stesso per il Mac: un `.dmg`, un `.pkg` o un programma da solo diventano un `.hmac`.
use crate::app::estensione;
use crate::fs::{Fs, Id, Kind, ROOT};
use crate::lang::tr;
use crate::linux::body;
use crate::pacchetti::{self, App};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use haiku_pkg::capo::{capo_len, Capo};
use haiku_scarta::app::*;
use haiku_scarta::mac;

/// Quanto può pesare la cartella di un programma: il pacchetto si fa in memoria.
const TUTTI_MAX: usize = 512 << 20;

/// Come lo dice `scarta` quando il pacchetto intero non ci sta.
pub const PIENA: &str = "Memoria finita.";

/// Il motivo di `scarta` o dell'officina, nella lingua della persona.
pub fn dice(e: String) -> String {
    match e.strip_prefix("Gli manca «").and_then(|r| r.split_once("»: ")) {
        Some((n, r)) => format!("{} «{n}»: {}", tr("Gli manca"), tr(r)),
        None => e,
    }
}

fn byte(fs: &Fs, f: Id) -> Option<&[u8]> {
    match &fs.get(f)?.kind {
        Kind::Office(b) => Some(b),
        _ => None,
    }
}

/// La cartella di `f`, se è tutta del programma: non una di quelle della persona (Download, Documenti…). Per chi sta in
/// `bin`, quella sopra.
pub fn sua(fs: &Fs, f: Id) -> Option<Id> {
    let libera = |d: Id| fs.is_within(d, fs.home) && ![ROOT, fs.home, fs.desktop, fs.docs, fs.downloads, fs.pictures, fs.music, fs.movies, fs.trash].contains(&d);
    let d = fs.node(f).parent;
    let su = fs.node(d).parent;
    Some(if fs.node(d).name.eq_ignore_ascii_case("bin") && libera(su) { su } else { d }).filter(|&d| libera(d))
}

/// I file sotto `d`, con il loro percorso da lì.
fn tutti(fs: &Fs, d: Id) -> Vec<(String, Id)> {
    let (mut v, mut da) = (Vec::new(), Vec::from([(d, String::new())]));
    while let Some((d, pre)) = da.pop() {
        for i in fs.children(d) {
            let p = format!("{pre}{}", fs.node(i).name);
            if fs.node(i).is_dir() { da.push((i, p + "/")) } else { v.push((p, i)) }
        }
    }
    v.sort();
    v
}

/// Le librerie nella cartella di `f`.
fn accanto(fs: &Fs, f: Id) -> Vec<(Id, (String, &[u8]))> {
    fs.children(fs.node(f).parent).into_iter().filter_map(|i| Some((i, (fs.node(i).name.to_lowercase(), byte(fs, i)?)))).filter(|x| x.1 .0.ends_with(".dll")).collect()
}

/// Come si tratta un programma: da solo, un programma di installazione di cui si prendono i file, o uno che si può solo avviare
/// (nella sandbox: quello che lascia lo prende `raccolta`).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Modo {
    Solo,
    Aperto,
    Avvia,
}

/// Il pacchetto fatto da `f`, non ancora firmato, o perché non si può.
pub fn pacco(fs: &Fs, f: Id) -> Result<Vec<u8>, String> {
    Ok(apri(fs, f)?.0)
}
pub fn apri(fs: &Fs, f: Id) -> Result<(Vec<u8>, Modo), String> {
    let h = crate::linux::hooks().ok_or(crate::linux::MANCA)?;
    let b = byte(fs, f).ok_or("Il file non si legge.")?;
    let max = TUTTI_MAX.min((h.free)().1 / 4);
    if haiku_cushion::is_mac(b) {
        return Ok((da_mac(mac_solo(&fs.node(f).name, b))?.intero()?, Modo::Solo));
    }
    let (del_mac, setup) = (mac::riconosci(b), haiku_scarta::riconosci(b));
    if (del_mac || setup) && b.len() > max {
        return Err(haiku_scarta::TROPPO.into());
    }
    if del_mac {
        return Ok((da_mac(mac::apri(b, max)?)?.intero()?, Modo::Aperto));
    }
    if setup {
        // Fra i file sciolti e il pacchetto serve circa tre volte lo spazio.
        match haiku_scarta::apri(b, max) {
            Ok(d) => return Ok((da_installare(&d)?.intero()?, Modo::Aperto)),
            Err(e) if [haiku_scarta::TROPPO, PIENA].contains(&e) || !b.starts_with(b"MZ") => return Err(e.into()),
            // Uno fatto in un modo che non si sa leggere: si prova ad avviarlo.
            Err(_) => {}
        }
    }
    let pe = Pe::apri(b).ok_or("Non è un programma Windows.")?;
    parte(&pe)?;
    let vicini = accanto(fs, f);
    let solo: Vec<_> = vicini.iter().map(|v| v.1.clone()).collect();
    let (dll, finestre) = (librerie(&pe, &solo)?, finestre(&pe, &solo)?);
    let (corto, dal_file) = dal_nome(&fs.node(f).name);
    let corto = if corto.is_empty() { "programma".into() } else { corto };
    let (nome, ver) = presenta(&pe);
    let mut prog = format!("{corto}.exe");
    let mut dati: Vec<(String, &[u8])> = Vec::new();
    if let Some(d) = sua(fs, f) {
        let v = tutti(fs, d);
        // Chi ha le finestre può cercare i suoi file col proprio nome, e lo tiene; nel Terminale si scrive quello corto.
        if let Some((p, _)) = v.iter().find(|x| x.1 == f) {
            let c = format!("{}{corto}.exe", p.rsplit_once('/').map_or(String::new(), |x| format!("{}/", x.0)));
            let corto_va = v.iter().all(|x| x.1 == f || !x.0.eq_ignore_ascii_case(&c));
            prog = if corto_va && (!finestre || p.contains(['"', ',', '#'])) { c } else { p.clone() };
        }
        dati.extend(v.into_iter().filter_map(|(p, i)| Some((if i == f { prog.clone() } else { p }, body(fs, i)?))));
        if dati.iter().map(|d| d.1.len()).sum::<usize>() > TUTTI_MAX {
            return Err("Nella cartella del programma c'è troppa roba: mettilo in una sua, da solo.".into());
        }
    } else {
        dati.push((prog.clone(), b));
        dati.extend(dll.iter().map(|&d| (fs.node(vicini[d].0).name.clone(), vicini[d].1 .1)));
    }
    let modo = if setup || finestre && installatore(&fs.node(f).name, Some(&pe)) { Modo::Avvia } else { Modo::Solo };
    Ok((impacca("windows", &corto, nome.as_deref().unwrap_or(&corto), ver.unwrap_or(dal_file), dati, &prog, &[&prog], finestre, icona(&pe), "")?.intero()?, modo))
}

/// L'app che un programma di installazione, finito, ha lasciato nella sua sandbox; `None` se non ha installato niente.
pub fn raccolta(r: &mut crate::linux::Run) -> Option<Result<Vec<u8>, String>> {
    let d = haiku_scarta::raccolto(r.lascia())?;
    if d.file.iter().map(|f| f.1.len()).sum::<usize>() > TUTTI_MAX { return Some(Err(haiku_scarta::TROPPO.into())); }
    Some(da_installare(&d).and_then(|p| p.intero()))
}

/// Il capo di un pacchetto ancora senza coda, e com'è l'app.
pub fn leggi(b: &[u8]) -> Option<(Capo, App)> {
    let n = capo_len(b)?.ok()?;
    let c = Capo::parse(b.get(..n)?, (b.len() + haiku_pkg::TAIL) as u64).ok()?;
    let a = pacchetti::app_del_capo(&c, |at, n| b.get(at as usize..at as usize + n).map(Into::into))?;
    Some((c, a))
}

/// `f` è un programma Windows con le finestre?
pub fn con_finestre(fs: &Fs, f: Id) -> bool {
    let vicini: Vec<_> = accanto(fs, f).into_iter().map(|v| v.1).collect();
    byte(fs, f).and_then(Pe::apri).is_some_and(|p| finestre(&p, &vicini) == Ok(true))
}

/// È la cartuccia di una console che `apps/console` sa far girare? I volumi la danno come documento.
pub fn is_console(k: &Kind, nome: &str) -> bool {
    matches!(k, Kind::Office(_) | Kind::Doc) && matches!(estensione(nome).as_str(), "gba" | "agb" | "gb" | "gbc" | "nes" | "sms" | "gg" | "gen" | "bin" | "sfc" | "smc")
}

/// È un programma del DOS o di Windows 3.1? Un `.com`, o un `.exe` senza le intestazioni dei sistemi a 32 bit (PE, LE).
pub fn is_dos(k: &Kind, nome: &str) -> bool {
    let Kind::Office(b) = k else { return false };
    match estensione(nome).as_str() {
        "com" => !b.is_empty() && b.len() < 0xff00,
        "exe" if b.starts_with(b"MZ") && b.len() >= 0x40 => {
            let at = u32::from_le_bytes([b[0x3c], b[0x3d], b[0x3e], b[0x3f]]) as usize;
            !matches!(b.get(at..at.saturating_add(2)), Some(b"PE" | b"LE"))
        }
        _ => false,
    }
}

/// È un programma Windows o del Mac, o il pacchetto di uno, dal nome e dai primi byte?
pub fn is_exe(k: &Kind, nome: &str) -> bool {
    matches!(k, Kind::Office(b) if match estensione(nome).as_str() { "exe" => b.starts_with(b"MZ"), "msi" => haiku_scarta::riconosci(b), e if haiku_scarta::MSIX.contains(&e) => haiku_scarta::riconosci(b), "dmg" | "pkg" => mac::riconosci(b), _ => haiku_cushion::is_mac(b) })
}
/// È un programma di installazione?
pub fn da_aprire(fs: &Fs, f: Id) -> bool {
    byte(fs, f).is_some_and(|b| haiku_scarta::riconosci(b) || mac::riconosci(b))
}

