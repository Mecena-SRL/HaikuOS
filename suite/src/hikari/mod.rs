//! Hikari (光): libreria foto. Documento: la raccolta, con modifiche non distruttive
//! (stelle, esposizione, rotazione, etichette) applicate solo all'esportazione.
use crate::json::Value;
use crate::mcp::{field, int, text, State, Tool};
use alloc::{format, string::String, vec::Vec};
use nagare::image::{self, ops, Format};
use nagare::Image;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Photo {
    pub path: String,
    /// 0..=5
    pub stars: u8,
    /// Esposizione in centesimi di stop (-300..=300).
    pub exposure: i32,
    /// Quarti di giro in senso orario (0..=3).
    pub turns: u8,
    pub tags: Vec<String>,
}

impl Photo {
    /// Applica le modifiche a una copia dell'immagine.
    pub fn develop(&self, img: &Image) -> Image {
        let mut o = match self.turns & 3 {
            1 => ops::rotate90(img),
            3 => ops::rotate270(img),
            t => {
                let mut o = img.clone();
                if t == 2 {
                    ops::rotate180(&mut o);
                }
                o
            }
        };
        if self.exposure != 0 {
            ops::adjust(&mut o, &ops::Adjust { exposure: self.exposure as f32 / 100.0, ..Default::default() });
        }
        o
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Library {
    pub photos: Vec<Photo>,
}

impl Library {
    pub fn find(&mut self, path: &str) -> Result<&mut Photo, String> {
        self.photos.iter_mut().find(|p| p.path == path).ok_or_else(|| format!("foto assente / not in library: {path}"))
    }

    /// Una riga per foto: percorso, stelle, esposizione, giri, etichette separate da virgole.
    pub fn to_text(&self) -> String {
        self.photos.iter().map(|p| format!("{}\t{}\t{}\t{}\t{}\n", p.path, p.stars, p.exposure, p.turns, p.tags.join(","))).collect()
    }
    pub fn from_text(s: &str) -> Result<Library, String> {
        let photo = |l: &str| {
            let f: Vec<&str> = l.split('\t').collect();
            let n = |i: usize| f.get(i).and_then(|x| x.parse::<i32>().ok()).ok_or_else(|| format!("riga rotta / bad line: {l}"));
            Ok(Photo { path: f[0].into(), stars: n(1)? as u8, exposure: n(2)?, turns: n(3)? as u8, tags: f.get(4).map_or(Vec::new(), |t| t.split(',').filter(|t| !t.is_empty()).map(String::from).collect()) })
        };
        Ok(Library { photos: s.lines().filter(|l| !l.is_empty()).map(photo).collect::<Result<_, String>>()? })
    }
}

fn add(s: &mut State, a: &Value) -> Result<String, String> {
    let path = field(text(a, "path")?, "")?;
    // solo le intestazioni: niente decodifica completa per stampare le dimensioni
    let info = (s.load)(path).and_then(|b| nagare::probe::probe(&b)).filter(|i| i.w > 0).map_or(String::new(), |i| format!(" ({}×{})", i.w, i.h));
    if s.library.photos.iter().all(|p| p.path != path) {
        s.library.photos.push(Photo { path: path.into(), ..Default::default() });
    }
    Ok(format!("aggiunta / added {path}{info}"))
}

fn edit(s: &mut State, a: &Value) -> Result<String, String> {
    let p = s.library.find(text(a, "path")?)?;
    if let Some(n) = int(a, "stars") {
        p.stars = n.clamp(0, 5) as u8;
    }
    if let Some(n) = int(a, "exposure") {
        p.exposure = n.clamp(-300, 300) as i32;
    }
    if let Some(n) = int(a, "rotate") {
        p.turns = ((p.turns as i64 + n / 90).rem_euclid(4)) as u8;
    }
    if let Some(t) = a.get("tag").str() {
        let t = field(t, ",")?;
        if !p.tags.iter().any(|x| x == t) {
            p.tags.push(t.into());
        }
    }
    Ok(format!("{}\t★{} exp {:+} rot {}° [{}]", p.path, p.stars, p.exposure, p.turns as u32 * 90, p.tags.join(",")))
}

fn list(s: &mut State, a: &Value) -> Result<String, String> {
    let tag = a.get("tag").str();
    let min = int(a, "stars").unwrap_or(0);
    let v: Vec<&Photo> = s.library.photos.iter().filter(|p| p.stars as i64 >= min && tag.is_none_or(|t| p.tags.iter().any(|x| x == t))).collect();
    Ok(if v.is_empty() { "nessuna foto / no photos".into() } else { v.iter().map(|p| format!("{}\t★{}\n", p.path, p.stars)).collect() })
}

fn export(s: &mut State, a: &Value) -> Result<String, String> {
    let (path, out) = (text(a, "path")?, text(a, "out")?);
    let p = s.library.find(path)?.clone();
    let img = (s.load)(path).ok_or("file illeggibile / cannot read file")?;
    let img = p.develop(&image::decode(&img).map_err(|e| format!("{e:?}"))?);
    let fmt = if out.ends_with(".jpg") || out.ends_with(".jpeg") { Format::Jpeg } else { Format::Png };
    let b = image::encode(&img, fmt, 90).map_err(|e| format!("{e:?}"))?;
    if !(s.save)(out, &b) {
        return Err(format!("scrittura fallita / cannot write {out}"));
    }
    Ok(format!("{out}: {}×{}, {} byte", img.w, img.h, b.len()))
}

fn remove(s: &mut State, a: &Value) -> Result<String, String> {
    let path = text(a, "path")?;
    s.library.find(path)?;
    s.library.photos.retain(|p| p.path != path);
    Ok(format!("tolta / removed {path}"))
}

/// Strumenti MCP di questa app.
pub fn tools() -> &'static [Tool] {
    &[
        Tool { name: "hikari_add", desc: "Aggiunge una foto alla libreria / Add a photo to the library", schema: r#"{"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}"#, run: add },
        Tool { name: "hikari_list", desc: "Elenca le foto, filtrabili per stelle minime ed etichetta / List photos", schema: r#"{"type":"object","properties":{"stars":{"type":"integer"},"tag":{"type":"string"}}}"#, run: list },
        Tool { name: "hikari_edit", desc: "Stelle (0-5), esposizione (centesimi di stop), rotazione (gradi, multipli di 90), etichetta / Rate, expose, rotate, tag", schema: r#"{"type":"object","properties":{"path":{"type":"string"},"stars":{"type":"integer"},"exposure":{"type":"integer"},"rotate":{"type":"integer"},"tag":{"type":"string"}},"required":["path"]}"#, run: edit },
        Tool { name: "hikari_export", desc: "Esporta la foto con le modifiche in PNG o JPEG / Export the edited photo", schema: r#"{"type":"object","properties":{"path":{"type":"string"},"out":{"type":"string"}},"required":["path","out"]}"#, run: export },
        Tool { name: "hikari_remove", desc: "Toglie una foto dalla libreria (il file resta) / Remove from library", schema: r#"{"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}"#, run: remove },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::parse;

    #[test]
    fn edit_roundtrip_and_develop() {
        let mut s = State::default();
        add(&mut s, &parse(r#"{"path":"a.png"}"#).unwrap()).unwrap();
        edit(&mut s, &parse(r#"{"path":"a.png","stars":4,"rotate":90,"exposure":100,"tag":"mare"}"#).unwrap()).unwrap();
        let t = s.library.to_text();
        assert_eq!(t, "a.png\t4\t100\t1\tmare\n");
        assert_eq!(Library::from_text(&t).unwrap(), s.library);
        assert!(list(&mut s, &parse(r#"{"stars":5}"#).unwrap()).unwrap().contains("nessuna"));
        let mut img = Image::new(4, 2);
        img.px[0] = 0xFF40_4040;
        let o = s.library.photos[0].develop(&img);
        assert_eq!((o.w, o.h), (2, 4));
        assert!(o.px[1] & 0xFF > 0x40, "più chiara");
        assert!(edit(&mut s, &parse(r#"{"path":"b.png"}"#).unwrap()).is_err());
    }
}
