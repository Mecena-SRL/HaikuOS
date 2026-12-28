//! WhatsApp. Su Windows è la sua pagina web dentro Edge, e qui è uguale: un `.hwin` con l'Edge di Microsoft che apre solo quel sito.
//! Nome e icona li dice il sito; Edge si prende da chi lo fa, con la sua impronta.
use crate::catalogo::controlla;
use crate::progetto::J;
use crate::rete::Rete;
use crate::{no, passo, windows, Res};

const SITO: &str = "https://web.whatsapp.com/";
const EDGE: &str = "https://edgeupdates.microsoft.com/api/products?view=enterprise";

/// `whatsapp`, o un indirizzo di whatsapp.com.
pub fn suo(cosa: &str) -> bool {
    let c = cosa.to_ascii_lowercase();
    let h = c.trim_start_matches("https://").split(['/', '?', '#']).next().unwrap_or("");
    h == "whatsapp" || h == "whatsapp.com" || h.ends_with(".whatsapp.com")
}

/// Nome e icona dal manifest del sito: come app non è più «Web». Si prende il disegno, se no il PNG più grande fino a 512 punti.
fn scheda(j: &J) -> Option<(String, String)> {
    let nome = Some(j.di("short_name").str()).filter(|n| !n.is_empty()).unwrap_or(j.di("name").str()).trim_end_matches(" Web");
    let misura = |i: &J| i.di("sizes").str().split('x').next().and_then(|n| n.parse().ok()).unwrap_or(0u32);
    let vale = |i: &J| match i.di("src").str() { s if s.ends_with(".svg") => 1000, s if s.ends_with(".png") && misura(i) <= 512 => misura(i), _ => 0 };
    let icona = j.di("icons").lista().iter().max_by_key(|i| vale(i)).filter(|i| vale(i) > 0)?;
    (!nome.is_empty()).then(|| (nome.into(), icona.di("src").str().into()))
}

/// L'Edge di adesso, a 64 bit: versione, indirizzo, byte, impronta.
fn edge(j: &J) -> Option<(String, String, u64, String)> {
    let v = j.lista().iter().find(|p| p.di("Product").str() == "Stable")?.di("Releases").lista().iter();
    let v = v.filter(|r| r.di("Platform").str() == "Windows" && r.di("Architecture").str() == "x64");
    let r = v.max_by_key(|r| r.di("ProductVersion").str().split('.').map(|n| n.parse().unwrap_or(0)).collect::<Vec<u32>>())?;
    let f = r.di("Artifacts").lista().iter().find(|a| a.di("ArtifactName").str() == "msi" && a.di("Location").str().starts_with("https://"))?;
    let byte = match f.di("SizeInBytes") { J::Num(n) => *n as u64, J::Str(s) => s.parse().ok()?, _ => return None };
    Some((r.di("ProductVersion").str().into(), f.di("Location").str().into(), byte, f.di("Hash").str().to_lowercase()))
}

pub fn fai(chiedi: bool) -> Res<()> {
    let mut rete = Rete::default();
    let mut prendi = |url: &str, chi: &str| rete.prendi(url, None, |_| {}).map_err(|e| e.map_or_else(|e| e, |n| format!("Il sito di {chi} ha risposto {n}.")));
    passo(0, "Cerco");
    let mut json = |url: &str, chi: &str| J::leggi(&String::from_utf8_lossy(&prendi(url, chi)?)).ok_or(format!("Il sito di {chi} ha risposto in modo strano."));
    let (nome, icona) = scheda(&json(&format!("{SITO}data/manifest.json"), "WhatsApp")?).ok_or("Il sito di WhatsApp ha risposto in modo strano.")?;
    let (versione, url, byte, sha) = edge(&json(EDGE, "Microsoft")?).ok_or("Il sito di Microsoft ha risposto in modo strano.")?;
    let icona = prendi(&icona, "WhatsApp")?;
    if !crate::app::presenta(chiedi, format!("{nome}\t\t1\t{byte}\tweb.whatsapp.com\t\tIl suo sito, in una finestra sua, con Microsoft Edge"))? {
        return Ok(());
    }
    let b = windows::scarica(&mut rete, &url)?;
    controlla(&b, &sha)?;
    passo(50, "Prendo i suoi file");
    let mut d = haiku_scarta::apri(&b, windows::MAX).map_err(no("Il setup di Edge è cambiato: qui non si apre ancora."))?;
    drop(b);
    (d.nome, d.versione, d.sito) = (nome, versione, Some((SITO.into(), icona)));
    passo(60, "Metto insieme l'app");
    windows::scrivi(haiku_scarta::app::da_installare(&d)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whatsapp() {
        assert!(["whatsapp", "WhatsApp", "https://web.whatsapp.com/", "https://www.whatsapp.com/download?x=1", "whatsapp.com"].iter().all(|c| suo(c)));
        assert!(!["whatsapp-linux", "https://finto.org/whatsapp.com", "https://nonwhatsapp.com", "htop"].iter().any(|c| suo(c)));
        let m = J::leggi(r#"{"short_name":"WhatsApp Web","icons":[{"src":"https:\/\/a\/1.webp","sizes":"512x512"},{"src":"https:\/\/a\/2.png","sizes":"192x192"},{"src":"https:\/\/a\/3.svg","sizes":"512x512"},{"src":"https:\/\/a\/4.png","sizes":"1024x1024"}]}"#).unwrap();
        assert_eq!(scheda(&m), Some(("WhatsApp".into(), "https://a/3.svg".into())));
        let e = |p: &str, a: &str, v: &str| format!(r#"{{"Platform":"{p}","Architecture":"{a}","ProductVersion":"{v}","Artifacts":[{{"ArtifactName":"msi","Location":"https://m/{v}.msi","Hash":"AB","SizeInBytes":"5"}}]}}"#);
        let j = format!(r#"[{{"Product":"Beta","Releases":[{}]}},{{"Product":"Stable","Releases":[{},{},{},{},{}]}}]"#, e("Windows", "x64", "200.0.1.1"), e("Windows", "x64", "99.0.1.1"), e("Windows", "arm64", "159.0.1.1"), e("Windows", "x64", "158.0.4402.78"), e("Windows", "x64", "158.0.4402.9"), e("MacOS", "x64", "159.0.1.1"));
        assert_eq!(edge(&J::leggi(&j).unwrap()), Some(("158.0.4402.78".into(), "https://m/158.0.4402.78.msi".into(), 5, "ab".into())));
    }
}
