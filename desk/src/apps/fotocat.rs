//! Catalogo automatico di Foto (come «Tipi di contenuto» di Apple Foto): le foto si mettono da sole in
//! Raccolte (Schermate, Video, Panorami, Verticali, Quadrate, Recenti), la ricerca capisce nome, mese,
//! anno, raccolta e nota (luoghi e persone si scrivono come nota in File › Informazioni), e «Proprietà» mostra tutti i dati del file. Solo regole sui dati già noti: niente
//! pixel da decodificare, quindi va bene anche sulle macchine deboli.
use crate::app::aspect;
use crate::fs::{date_of, human_size, lower, Fs, Id, Kind, MONTHS_LONG};
use crate::icons::Sym;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cat {
    Screens,
    Videos,
    Panos,
    Tall,
    Square,
    Recent,
    /// Foto con la posizione (GPS dell'EXIF).
    Places,
    People,
}

pub const CATS: [Cat; 8] = [Cat::Screens, Cat::Videos, Cat::Panos, Cat::Tall, Cat::Square, Cat::Recent, Cat::Places, Cat::People];

/// Giorni di «Recenti».
const RECENT_DAYS: u32 = 30;

impl Cat {
    pub fn name(self) -> &'static str {
        match self {
            Cat::Screens => "Schermate",
            Cat::Videos => "Video",
            Cat::Panos => "Panorami",
            Cat::Tall => "Verticali",
            Cat::Square => "Quadrate",
            Cat::Recent => "Recenti",
            Cat::Places => "Luoghi",
            Cat::People => "Persone",
        }
    }
    pub fn sym(self) -> Sym {
        match self {
            Cat::Screens => Sym::Display,
            Cat::Videos => Sym::Film,
            Cat::Panos => Sym::Gallery,
            Cat::Tall => Sym::Photo,
            Cat::Square => Sym::Crop,
            Cat::Recent => Sym::Clock,
            Cat::Places => Sym::Home,
            Cat::People => Sym::User,
        }
    }
}

/// Quando è stata scattata: dall'EXIF se c'è, altrimenti la data del file. (anno, mese 0-11, giorno, ore, minuti)
pub fn taken(fs: &Fs, id: Id) -> (u32, u32, u32, u32, u32) {
    match fs.meta.get(&id).and_then(|m| m.shot) {
        Some(t) => t,
        None => {
            let (d, m, y, h, mi) = date_of(fs.node(id).mtime);
            (y, m, d, h, mi)
        }
    }
}

/// Istantanea o registrazione dello schermo (o un file che si chiama così).
pub fn is_screen(fs: &Fs, id: Id) -> bool {
    let n = fs.node(id);
    let l = lower(&n.name);
    (matches!(n.kind, Kind::Image { cap: 1.., .. } | Kind::Video { cap: 1.., .. }) && !fs.meta.contains_key(&id)) || l.starts_with("schermata") || l.starts_with("screenshot")
}

/// La foto, o il video, è in questa raccolta? `now` = minuti dal 1/1/2026.
pub fn is_in(c: Cat, fs: &Fs, id: Id, now: u32) -> bool {
    let n = fs.node(id);
    let video = matches!(n.kind, Kind::Video { .. });
    let (w, h) = aspect(fs, id);
    let photo = !video && !is_screen(fs, id);
    match c {
        Cat::Screens => is_screen(fs, id),
        Cat::Videos => video && !is_screen(fs, id),
        Cat::Panos => photo && w * 10 >= h * 22,
        Cat::Tall => photo && h > w,
        Cat::Square => photo && (w - h).abs() * 20 <= w,
        Cat::Recent => now.saturating_sub(n.mtime) <= RECENT_DAYS * 1440,
        Cat::Places => fs.meta.get(&id).is_some_and(|m| m.gps.is_some()),
        Cat::People => fs.meta.get(&id).is_some_and(|m| m.faces.as_ref().is_some_and(|f| !f.is_empty())),
    }
}

/// Raccolte di una foto, per «Proprietà».
pub fn cats_of(fs: &Fs, id: Id, now: u32) -> Vec<Cat> {
    CATS.iter().copied().filter(|&c| is_in(c, fs, id, now)).collect()
}

/// Ricerca: ogni parola deve comparire nel nome, nel mese, nell'anno o nel nome di una raccolta.
pub fn matches(fs: &Fs, id: Id, q: &str, now: u32) -> bool {
    let n = fs.node(id);
    let (name, (y, m, _, _, _)) = (lower(&n.name), taken(fs, id));
    let (month, year) = (lower(MONTHS_LONG[m as usize]), format!("{}", y));
    let cats = cats_of(fs, id, now);
    let note = lower(&n.note);
    let cam = fs.meta.get(&id).map_or(String::new(), |m| lower(&format!("{} {} {}", m.make, m.model, m.gps.and_then(|(a, b)| place_of(a, b)).unwrap_or(""))));
    let (filtri, q) = haiku_testo::filtri(q);
    filtri.iter().all(|f| passa(fs, id, f, now)) && lower(q).split_whitespace().all(|t| {
        name.contains(t) || note.contains(t) || cam.contains(t) || month.starts_with(t) || year == t || (n.fav && t.len() >= 4 && ("preferit".starts_with(t) || t.starts_with("preferit"))) || cats.iter().any(|c| lower(c.name()).starts_with(t))
    })
}

/// I filtri della ricerca (`App::filtri`); mesi e luoghi si aggiungono da soli.
pub const FILTRI: [(&str, Sym); 5] = [("solo:preferiti", Sym::Heart), ("tipo:video", Sym::Film), ("con:persone", Sym::User), ("tipo:schermate", Sym::Display), ("tipo:panorami", Sym::Gallery)];

/// Il filtro del mese di una foto («mese:novembre 2026») e quello del luogo («dove:Roma»).
pub fn mese(fs: &Fs, id: Id) -> String {
    let (y, m, ..) = taken(fs, id);
    format!("mese:{}\u{a0}{y}", lower(MONTHS_LONG[m as usize]))
}
pub fn dove(fs: &Fs, id: Id) -> Option<String> {
    let (a, b) = fs.meta.get(&id)?.gps?;
    Some(format!("dove:{}", place_of(a, b)?.replace(' ', "\u{a0}")))
}

/// La foto risponde al filtro della ricerca?
pub fn passa(fs: &Fs, id: Id, f: &str, now: u32) -> bool {
    match haiku_testo::filtro(f) {
        ("solo", v) if v == "preferiti" => fs.node(id).fav,
        ("tipo" | "con", v) => CATS.iter().any(|&c| lower(c.name()) == v && is_in(c, fs, id, now)),
        ("mese", _) => mese(fs, id) == f,
        ("dove", _) => dove(fs, id).as_deref() == Some(f),
        _ => false,
    }
}

/// Città note (latitudine, longitudine in gradi per mille): il luogo di una foto è la più vicina entro 60 km.
const CITTA: [(&str, i32, i32); 40] = [
    ("Roma", 41_900, 12_496), ("Milano", 45_464, 9_190), ("Napoli", 40_852, 14_268), ("Torino", 45_070, 7_687), ("Palermo", 38_116, 13_361),
    ("Genova", 44_406, 8_946), ("Bologna", 44_494, 11_343), ("Firenze", 43_769, 11_256), ("Bari", 41_117, 16_872), ("Catania", 37_502, 15_087),
    ("Venezia", 45_440, 12_316), ("Verona", 45_438, 10_992), ("Trieste", 45_650, 13_777), ("Cagliari", 39_223, 9_122), ("Pisa", 43_716, 10_402),
    ("Perugia", 43_112, 12_389), ("Ancona", 43_617, 13_519), ("Pescara", 42_461, 14_216), ("Reggio Calabria", 38_110, 15_661), ("Bolzano", 46_498, 11_354),
    ("Como", 45_808, 9_085), ("Lecce", 40_352, 18_174), ("Siena", 43_318, 11_331), ("Parma", 44_801, 10_328), ("Sassari", 40_727, 8_555),
    ("Parigi", 48_857, 2_352), ("Londra", 51_507, -128), ("Berlino", 52_520, 13_405), ("Madrid", 40_417, -3_704), ("Barcellona", 41_385, 2_173),
    ("Vienna", 48_208, 16_374), ("Amsterdam", 52_368, 4_904), ("Lisbona", 38_722, -9_139), ("Atene", 37_984, 23_728), ("Zurigo", 47_377, 8_541),
    ("New York", 40_713, -74_006), ("Tokyo", 35_689, 139_692), ("Los Angeles", 34_052, -118_244), ("Dubai", 25_205, 55_271), ("Sydney", -33_869, 151_209),
];

/// Nome della città più vicina (entro 60 km) a una posizione in milionesimi di grado, se c'è.
pub fn place_of(lat: i32, lon: i32) -> Option<&'static str> {
    let (la, lo) = (lat as i64 / 1000, lon as i64 / 1000);
    let l = la.abs().min(90_000);
    let cos = 1_000_000 - l * l * 1_000_000 / (90_000 * 90_000); // ≈ 1 − (lat/90°)²
    CITTA
        .iter()
        .map(|&(n, a, b)| {
            let dy = (a as i64 - la) * 111;
            let dx = (((b as i64 - lo + 180_000).rem_euclid(360_000)) - 180_000) * 111 * cos / 1_000_000;
            (n, (dy * dy + dx * dx) / 1_000_000)
        })
        .filter(|&(_, d2)| d2 <= 60 * 60)
        .min_by_key(|&(_, d2)| d2)
        .map(|(n, _)| n)
}

/// Proporzioni come «4:3», o «2,67:1» se non si semplificano.
fn ratio(w: i32, h: i32) -> String {
    let (mut a, mut b) = (w.max(1), h.max(1));
    while b != 0 {
        (a, b) = (b, a % b);
    }
    let (x, y) = (w / a, h / a);
    if x <= 21 && y <= 21 {
        format!("{}:{}", x, y)
    } else {
        let k = w * 100 / h.max(1);
        format!("{},{:02}:1", k / 100, k % 100)
    }
}

/// Tutti i dati di un file per «Proprietà», in ordine di lettura.
pub fn details(fs: &Fs, id: Id, now: u32) -> Vec<(&'static str, String)> {
    let n = fs.node(id);
    let (w, h) = aspect(fs, id);
    let (yy, m, dd, hh, mi) = taken(fs, id);
    let mut v: Vec<(&'static str, String)> = Vec::new();
    let kind = match (&n.kind, is_screen(fs, id)) {
        (Kind::Video { .. }, true) => "Registrazione dello schermo",
        (Kind::Video { .. }, _) => "Video",
        (_, true) => "Schermata",
        _ => "Foto",
    };
    v.push(("Tipo", kind.into()));
    if let Kind::Video { secs, .. } = n.kind {
        v.push(("Durata", format!("{}:{:02}", secs / 60, secs % 60)));
    }
    v.push(("Dimensioni", format!("{} × {}", w, h)));
    let mp = (w as i64 * h as i64 + 50_000) / 100_000;
    if mp >= 1 {
        v.push(("Risoluzione", format!("{},{} Mpx · {}", mp / 10, mp % 10, ratio(w, h))));
    } else {
        v.push(("Proporzioni", ratio(w, h)));
    }
    v.push(("Formato", n.name.rsplit_once('.').map_or(String::new(), |(_, e)| e.to_ascii_uppercase())));
    v.push(("Dimensione del file", human_size(n.size)));
    v.push(("Data", format!("{} {} {}, {:02}:{:02}", dd, MONTHS_LONG[m as usize], yy, hh, mi)));
    v.push(("Cartella", fs.display_name(n.parent)));
    if let Some(e) = fs.meta.get(&id) {
        let cam = format!("{} {}", e.make, e.model);
        if !cam.trim().is_empty() {
            v.push(("Fotocamera", cam.trim().into()));
        }
        let mut lens = String::new();
        if let Some((a, b)) = e.exposure {
            lens += &if a >= b { format!("{} s", a / b.max(1)) } else { format!("{}/{} s", a, b) };
        }
        if let Some((a, b)) = e.fnumber {
            lens += &format!("{}f/{},{}", if lens.is_empty() { "" } else { " · " }, a / b.max(1), a * 10 / b.max(1) % 10);
        }
        if let Some(i) = e.iso {
            lens += &format!("{}ISO {}", if lens.is_empty() { "" } else { " · " }, i);
        }
        if let Some((a, b)) = e.focal {
            lens += &format!("{}{} mm", if lens.is_empty() { "" } else { " · " }, a / b.max(1));
        }
        if !lens.is_empty() {
            v.push(("Scatto", lens));
        }
        if let Some((la, lo)) = e.gps {
            let f = |x: i32, p: char, n: char| format!("{},{:04}° {}", x.abs() / 1_000_000, x.abs() % 1_000_000 / 100, if x >= 0 { p } else { n });
            let c = place_of(la, lo).map_or(String::new(), |c| format!("{c} · "));
            v.push(("Posizione", format!("{c}{} · {}", f(la, 'N', 'S'), f(lo, 'E', 'O'))));
        }
        if let Some(f) = &e.faces {
            v.push(("Volti", format!("{}", f.len())));
        }
        if let Some(a) = e.alt {
            v.push(("Altitudine", format!("{} m", a)));
        }
    }
    let cats = cats_of(fs, id, now);
    if !cats.is_empty() {
        v.push(("Raccolte", cats.iter().map(|c| c.name()).collect::<Vec<_>>().join(", ")));
    }
    if n.fav {
        v.push(("Preferita", "Sì".into()));
    }
    if !n.note.is_empty() {
        v.push(("Nota", n.note.clone()));
    }
    if n.rating > 0 {
        v.push(("Valutazione", format!("{} su 5 (tasti 0-5)", n.rating)));
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ratios() {
        assert_eq!(ratio(4032, 3024), "4:3");
        assert_eq!(ratio(1920, 1080), "16:9");
        assert_eq!(ratio(8000, 3000), "8:3");
        assert_eq!(ratio(8001, 3000), "2,66:1");
    }
}
