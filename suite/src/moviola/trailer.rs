//! Trailer: modelli per genere. Ognuno è una sequenza di inquadrature da riempire
//! (segnaposto `shot:<tipo>` con durata fissa) e di cartelli animati su uno sfondo generato,
//! con i campi dello schema (`{titolo}`, `{studio}`...) sostituiti al momento del disegno.
use super::{Clip, Project, Trailer};
use alloc::{string::String, vec::Vec};

/// Campi dello schema: (segnaposto, etichetta).
pub const FIELDS: [(&str, &str); 5] = [("titolo", "Titolo del film"), ("studio", "Studio"), ("data", "Data di uscita"), ("protagonista", "Protagonista"), ("regia", "Regia")];
/// Tipi di inquadratura: (nome, etichetta).
pub const SHOTS: [(&str, &str); 6] = [("wide", "Campo lungo"), ("medium", "Piano medio"), ("close", "Primo piano"), ("group", "Gruppo"), ("action", "Azione"), ("landscape", "Paesaggio")];

#[derive(Clone, Copy)]
pub enum Seg {
    /// Inquadratura: tipo (indice in `SHOTS`) e durata in ms.
    Shot(u8, u32),
    /// Cartello: testo, stile del titolo (indice in `STYLES`), durata.
    Card(&'static str, u8, u32),
}
use Seg::{Card, Shot};

pub struct Template {
    pub key: &'static str,
    pub label: &'static str,
    pub desc: &'static str,
    /// Sfondo dei cartelli e musica.
    pub bg: &'static str,
    pub music: &'static str,
    pub segs: &'static [Seg],
}

pub const TEMPLATES: [Template; 6] = [
    Template {
        key: "adventure",
        label: "Avventura",
        desc: "Orizzonti lontani e un eroe in cammino",
        bg: "gen:bg-sunset",
        music: "music:epico",
        segs: &[
            Card("{studio} presenta", 0, 2200),
            Shot(5, 2000),
            Shot(0, 1600),
            Card("C'era una volta", 3, 1800),
            Shot(1, 1500),
            Shot(2, 1200),
            Card("un viaggio", 7, 1500),
            Shot(4, 900),
            Shot(4, 800),
            Shot(3, 1400),
            Card("che cambiò tutto", 3, 1800),
            Shot(2, 1000),
            Shot(4, 700),
            Card("{protagonista}", 2, 2000),
            Card("{titolo}", 2, 3200),
            Card("{data}", 5, 2200),
            Card("Regia di {regia}", 9, 3000),
        ],
    },
    Template {
        key: "romance",
        label: "Romantico",
        desc: "Sguardi, luce morbida, una promessa",
        bg: "gen:bg-mist",
        music: "music:sereno",
        segs: &[
            Card("{studio}", 0, 2000),
            Shot(0, 2200),
            Card("Lei non lo cercava", 6, 2000),
            Shot(2, 1800),
            Shot(1, 1600),
            Card("lui non lo sapeva", 6, 2000),
            Shot(2, 1600),
            Shot(3, 1800),
            Card("ma certe storie", 3, 1800),
            Shot(5, 2000),
            Card("si scrivono da sole", 3, 2000),
            Shot(2, 1800),
            Card("{titolo}", 2, 3400),
            Card("Al cinema dal {data}", 0, 2400),
        ],
    },
    Template {
        key: "travel",
        label: "Viaggio",
        desc: "Valigie, strade, posti nuovi",
        bg: "gen:bg-ocean",
        music: "music:allegro",
        segs: &[
            Card("{studio} presenta", 1, 2000),
            Shot(5, 1600),
            Card("Un biglietto", 7, 1300),
            Shot(0, 1200),
            Card("una valigia", 7, 1300),
            Shot(1, 1100),
            Shot(4, 900),
            Card("mille chilometri", 4, 1800),
            Shot(5, 1200),
            Shot(3, 1300),
            Shot(2, 1100),
            Card("{protagonista}", 8, 1800),
            Shot(4, 800),
            Card("{titolo}", 2, 3000),
            Card("{data}", 0, 2000),
        ],
    },
    Template {
        key: "family",
        label: "Famiglia",
        desc: "Risate, pranzi della domenica, abbracci",
        bg: "gen:bg-paper",
        music: "music:sereno",
        segs: &[
            Card("{studio} presenta", 0, 2000),
            Shot(3, 2000),
            Card("Una famiglia", 3, 1800),
            Shot(1, 1500),
            Shot(2, 1300),
            Card("un po' rumorosa", 6, 1800),
            Shot(4, 1200),
            Shot(3, 1500),
            Card("molto speciale", 7, 1800),
            Shot(2, 1500),
            Shot(0, 1600),
            Card("{titolo}", 2, 3200),
            Card("Con {protagonista}", 9, 2800),
        ],
    },
    Template {
        key: "scifi",
        label: "Fantascienza",
        desc: "Il futuro è già arrivato",
        bg: "gen:bg-night",
        music: "music:epico",
        segs: &[
            Card("{studio}", 5, 2200),
            Shot(5, 2000),
            Card("Nel 2099", 4, 2000),
            Shot(0, 1600),
            Shot(1, 1300),
            Card("un segnale", 3, 1700),
            Shot(2, 1200),
            Shot(4, 800),
            Shot(4, 700),
            Card("dallo spazio profondo", 3, 2000),
            Shot(3, 1300),
            Shot(2, 1100),
            Card("{protagonista}", 2, 2000),
            Card("{titolo}", 7, 3400),
            Card("{data}", 5, 2200),
        ],
    },
    Template {
        key: "noir",
        label: "Noir",
        desc: "Pioggia, segreti, una città che non dorme",
        bg: "gen:bg-ink",
        music: "music:notturno",
        segs: &[
            Card("{studio} presenta", 4, 2400),
            Shot(0, 2000),
            Card("Una città", 5, 1800),
            Shot(1, 1600),
            Card("un segreto", 5, 1800),
            Shot(2, 1500),
            Shot(4, 1000),
            Card("nessuno è innocente", 3, 2200),
            Shot(2, 1300),
            Shot(3, 1500),
            Card("{titolo}", 2, 3400),
            Card("Regia di {regia}", 9, 3000),
        ],
    },
];

pub fn find(key: &str) -> Option<u8> {
    TEMPLATES.iter().position(|t| t.key.eq_ignore_ascii_case(key) || t.label.eq_ignore_ascii_case(key)).map(|i| i as u8)
}

/// Nuovo trailer dal modello `t`: segnaposto e cartelli nella trama, musica del genere.
pub fn build(name: &str, t: u8, fields: Vec<String>) -> Project {
    let tpl = &TEMPLATES[t as usize % TEMPLATES.len()];
    let mut p = Project::new(name);
    let mut fields = fields;
    fields.resize(FIELDS.len(), String::new());
    if fields[0].is_empty() {
        fields[0] = name.into();
    }
    p.trailer = Some(Trailer { template: t, fields });
    p.music = tpl.music.into();
    p.music_vol = 90;
    for s in tpl.segs {
        match *s {
            Shot(k, ms) => {
                let mut c = Clip::new(&alloc::format!("shot:{}", SHOTS[k as usize].0), 0, ms);
                c.shot = k + 1;
                c.vol = 0;
                p.push(c);
            }
            Card(text, style, ms) => {
                let mut c = Clip::new(tpl.bg, 0, ms);
                c.tr = 2;
                c.trms = 400;
                let at = p.ms();
                p.push(c);
                p.title(at, ms, style, text, "");
            }
        }
    }
    p
}

/// Inquadrature del trailer (indici nella trama) e quante sono già riempite.
pub fn shots(p: &Project) -> (Vec<usize>, usize) {
    let v: Vec<usize> = p.clips.iter().enumerate().filter(|(_, c)| c.shot > 0).map(|(i, _)| i).collect();
    let done = v.iter().filter(|&&i| !p.clips[i].src.starts_with("shot:")).count();
    (v, done)
}

/// Riempie l'inquadratura `i` con una sorgente: la durata resta quella del modello.
pub fn fill(p: &mut Project, i: usize, src: &str, from: u32, photo: bool) -> Result<(), String> {
    let c = p.clips.get_mut(i).filter(|c| c.shot > 0).ok_or("non è un'inquadratura del trailer / not a trailer shot")?;
    let len = c.to - c.from;
    (c.src, c.from, c.to) = (src.into(), from, from + len);
    c.kb = photo.then_some([super::FULL, [80, 80, 840, 840]]);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_build() {
        for (i, t) in TEMPLATES.iter().enumerate() {
            let p = build("Prova", i as u8, alloc::vec!["".into(), "Haiku Film".into()]);
            let (v, done) = shots(&p);
            assert!(v.len() >= 6 && done == 0, "{}", t.key);
            assert!(p.ms() > 20_000 && p.ms() < 60_000, "{} {}", t.key, p.ms());
            assert!(p.titles.iter().any(|x| p.fill(&x.text) == "Prova"));
            assert_eq!(Project::from_text(&p.to_text()).unwrap(), p);
        }
        let mut p = build("X", 0, Vec::new());
        let (v, _) = shots(&p);
        fill(&mut p, v[0], "Onde.mp4", 1000, false).unwrap();
        assert_eq!(shots(&p).1, 1);
        assert!(fill(&mut p, 0, "a", 0, false).is_err());
        assert_eq!(p.fill("{studio} presenta"), " presenta");
    }
}
