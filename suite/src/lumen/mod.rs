//! Lumen: sviluppo fotografico professionale (alla Aperture/Lightroom). Documento: la
//! ricetta di una foto, cioè il file d'origine e le regolazioni; l'originale non si tocca,
//! le regolazioni si applicano all'esportazione. Strumenti MCP: non ancora.
use crate::mcp::Tool;
use alloc::{format, string::String};
use prisma::image::ops::{self, Adjust};
use prisma::Image;

/// Nomi delle regolazioni, nell'ordine di `Recipe::adj`.
pub const KEYS: [&str; 8] = ["esposizione", "contrasto", "luci", "ombre", "saturazione", "vividezza", "temperatura", "tinta"];

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Recipe {
    pub path: String,
    /// Regolazioni in centesimi (l'esposizione in centesimi di stop), -500..=500.
    pub adj: [i32; 8],
}

impl Recipe {
    /// Applica la ricetta a una copia dell'immagine.
    pub fn develop(&self, img: &Image) -> Image {
        let mut o = img.clone();
        if self.adj != [0; 8] {
            let a = self.adj.map(|v| v as f32 / 100.0);
            ops::adjust(&mut o, &Adjust { exposure: a[0], contrast: a[1], highlights: a[2], shadows: a[3], saturation: a[4], vibrance: a[5], temperature: a[6], tint: a[7] });
        }
        o
    }
    /// Prima riga il file, poi `chiave valore` per ogni regolazione diversa da zero.
    pub fn to_text(&self) -> String {
        let adj: String = KEYS.iter().zip(self.adj).filter(|e| e.1 != 0).map(|(k, v)| format!("{k} {v}\n")).collect();
        format!("{}\n{adj}", self.path)
    }
    pub fn from_text(s: &str) -> Result<Recipe, String> {
        let mut l = s.lines();
        let mut r = Recipe { path: l.next().unwrap_or("").into(), ..Default::default() };
        for line in l.filter(|l| !l.is_empty()) {
            let bad = || format!("riga rotta / bad line: {line}");
            let (k, v) = line.split_once(' ').ok_or_else(bad)?;
            let i = KEYS.iter().position(|x| *x == k).ok_or_else(bad)?;
            r.adj[i] = v.parse::<i32>().map_err(|_| bad())?.clamp(-500, 500);
        }
        Ok(r)
    }
}

/// Strumenti MCP di Lumen: ancora nessuno.
pub fn tools() -> &'static [Tool] {
    &[]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recipe_roundtrip_and_develop() {
        let mut r = Recipe { path: "Immagini/mare.png".into(), ..Default::default() };
        r.adj[0] = 100;
        r.adj[6] = -20;
        let t = r.to_text();
        assert_eq!(t, "Immagini/mare.png\nesposizione 100\ntemperatura -20\n");
        assert_eq!(Recipe::from_text(&t).unwrap(), r);
        assert!(Recipe::from_text("a.png\nboh 3").is_err());
        let mut img = Image::new(2, 1);
        img.px[0] = 0xFF40_4040;
        assert!(r.develop(&img).px[0] & 0xFF00 > 0x4000, "più chiara");
    }
}
