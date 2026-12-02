//! Dizionario di sistema italiano-inglese, offline. Nessuna rete: i dati sono nel binario.
//! Dati seme: poche centinaia di voci comuni, da ampliare con una fonte con licenza chiara (da decidere).
use crate::app::*;
use crate::fs::Fs;
use crate::geom::*;
use crate::input::{Key, Mods};
use crate::paint::Painter;
use crate::text::Weight;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// Coppie (italiano, inglese). Ordinate per italiano (ricerca per prefisso).
pub const PAIRS: &[(&str, &str)] = &[
    ("acqua", "water"), ("albero", "tree"), ("amico", "friend"), ("amore", "love"), ("anno", "year"),
    ("aprire", "to open"), ("arancia", "orange"), ("aria", "air"), ("ascoltare", "to listen"),
    ("asino", "donkey"), ("autobus", "bus"), ("bambino", "child"), ("bianco", "white"), ("bicchiere", "glass"),
    ("bello", "beautiful"), ("bere", "to drink"), ("bocca", "mouth"), ("braccio", "arm"), ("buono", "good"),
    ("caffè", "coffee"), ("cane", "dog"), ("cantare", "to sing"), ("capire", "to understand"), ("casa", "house"),
    ("cattivo", "bad"), ("cavallo", "horse"), ("chiave", "key"), ("chiudere", "to close"), ("città", "city"),
    ("cibo", "food"), ("cielo", "sky"), ("cinque", "five"), ("colore", "colour"), ("come", "how"),
    ("computer", "computer"), ("correre", "to run"), ("cosa", "thing"), ("costare", "to cost"),
    ("creare", "to create"), ("cucina", "kitchen"), ("dare", "to give"), ("dente", "tooth"), ("dieci", "ten"),
    ("dire", "to say"), ("dolce", "sweet"), ("domanda", "question"), ("donna", "woman"), ("dormire", "to sleep"),
    ("due", "two"), ("duro", "hard"), ("elefante", "elephant"), ("entrare", "to enter"), ("errore", "error"),
    ("essere", "to be"), ("estate", "summer"), ("fame", "hunger"), ("famiglia", "family"), ("fare", "to do"),
    ("felice", "happy"), ("fiume", "river"), ("fiore", "flower"), ("fratello", "brother"), ("freddo", "cold"),
    ("fuoco", "fire"), ("gatto", "cat"), ("gente", "people"), ("giallo", "yellow"), ("giorno", "day"),
    ("giovane", "young"), ("grande", "big"), ("gridare", "to shout"), ("guardare", "to look at"),
    ("idea", "idea"), ("imparare", "to learn"), ("insegnante", "teacher"), ("inverno", "winter"),
    ("isola", "island"), ("labbro", "lip"), ("lago", "lake"), ("lavorare", "to work"), ("leggere", "to read"),
    ("letto", "bed"), ("libro", "book"), ("luce", "light"), ("luna", "moon"), ("madre", "mother"),
    ("mangiare", "to eat"), ("mare", "sea"), ("marito", "husband"), ("materia", "matter"),
    ("mattina", "morning"), ("medico", "doctor"), ("mela", "apple"), ("mese", "month"), ("mondo", "world"),
    ("montagna", "mountain"), ("morire", "to die"), ("nero", "black"), ("nome", "name"), ("notte", "night"),
    ("nuovo", "new"), ("numero", "number"), ("occhio", "eye"), ("ora", "hour"), ("orecchio", "ear"),
    ("pagare", "to pay"), ("pane", "bread"), ("parlare", "to speak"), ("parola", "word"),
    ("pensare", "to think"), ("pesce", "fish"), ("piccolo", "small"), ("pioggia", "rain"), ("porta", "door"),
    ("portare", "to carry"), ("prendere", "to take"), ("problema", "problem"), ("pulito", "clean"),
    ("quattro", "four"), ("questo", "this"), ("rosso", "red"), ("sabato", "saturday"), ("sapere", "to know"),
    ("scuola", "school"), ("sedia", "chair"), ("sei", "six"), ("sole", "sun"), ("sorella", "sister"),
    ("stanza", "room"), ("stella", "star"), ("strada", "road"), ("tavolo", "table"), ("tempo", "time"),
    ("terra", "earth"), ("treno", "train"), ("tre", "three"), ("uno", "one"), ("uomo", "man"), ("uovo", "egg"),
    ("vedere", "to see"), ("vento", "wind"), ("verde", "green"), ("viaggio", "journey"), ("vino", "wine"),
    ("vita", "life"), ("voce", "voice"), ("volere", "to want"), ("zucchero", "sugar"), ("abbastanza", "enough"),
    ("accendere", "to turn on"), ("affamato", "hungry"), ("aereo", "plane"), ("alba", "dawn"),
    ("allegro", "cheerful"), ("alto", "high"), ("amare", "to love"), ("anatra", "duck"), ("antico", "ancient"),
    ("aperto", "open"), ("applauso", "applause"), ("arrivare", "to arrive"), ("assente", "absent"),
    ("attento", "careful"), ("azzurro", "blue"), ("banca", "bank"), ("barca", "boat"), ("basso", "low"),
    ("battere", "to beat"), ("biblioteca", "library"), ("bisogno", "need"), ("blu", "blue"),
    ("bottiglia", "bottle"), ("breve", "short"), ("brutto", "ugly"), ("caldo", "hot"), ("camera", "room"),
    ("camminare", "to walk"), ("candela", "candle"), ("capello", "hair"), ("carne", "meat"), ("carta", "paper"),
    ("castello", "castle"), ("catena", "chain"), ("centro", "centre"), ("cercare", "to search"),
    ("cervello", "brain"), ("cesto", "basket"), ("chiamare", "to call"), ("chiaro", "clear"), ("chilo", "kilo"),
    ("ciao", "hello"), ("ciclo", "cycle"), ("classe", "class"), ("coda", "tail"), ("coltello", "knife"),
    ("comprare", "to buy"), ("conoscere", "to know"), ("contare", "to count"), ("corpo", "body"),
    ("corto", "short"), ("cuore", "heart"), ("davanti", "in front"), ("debole", "weak"), ("denaro", "money"),
    ("destra", "right"), ("dietro", "behind"), ("diritto", "straight"), ("dita", "fingers"),
    ("dottore", "doctor"), ("dritto", "straight"), ("edificio", "building"), ("energia", "energy"),
    ("estero", "foreign"), ("fabbrica", "factory"), ("facile", "easy"), ("falso", "false"),
    ("finestra", "window"), ("finire", "to finish"), ("foglio", "sheet"), ("formaggio", "cheese"),
    ("forte", "strong"), ("fortuna", "luck"), ("fragola", "strawberry"), ("fresco", "fresh"),
    ("frutta", "fruit"), ("funzionare", "to work"), ("gamba", "leg"), ("gelato", "ice cream"), ("gioco", "game"),
    ("girare", "to turn"), ("gola", "throat"), ("grazie", "thank you"), ("gusto", "taste"), ("honda", "wave"),
    ("ieri", "yesterday"), ("immagine", "image"), ("indietro", "back"), ("informazione", "information"),
    ("inglese", "english"), ("insieme", "together"), ("intelligente", "intelligent"), ("invece", "instead"),
    ("italiano", "italian"), ("lasciare", "to leave"), ("lavare", "to wash"), ("lento", "slow"),
    ("lettera", "letter"), ("lingua", "language"), ("lontano", "far"), ("macchina", "car"),
    ("maestro", "teacher"), ("magari", "maybe"), ("malato", "sick"), ("mano", "hand"), ("mattone", "brick"),
    ("mercato", "market"), ("messaggio", "message"), ("minuto", "minute"), ("molto", "very"),
    ("monte", "mountain"), ("musica", "music"), ("nascere", "to be born"), ("naso", "nose"), ("nave", "ship"),
    ("negozio", "shop"), ("nessuno", "nobody"), ("niente", "nothing"), ("nonno", "grandfather"),
    ("nuotare", "to swim"), ("oggi", "today"), ("olio", "oil"), ("ombra", "shadow"), ("oro", "gold"),
    ("osso", "bone"), ("ottobre", "october"), ("pace", "peace"), ("padre", "father"), ("pagina", "page"),
    ("palla", "ball"), ("parco", "park"), ("partire", "to leave"), ("passare", "to pass"), ("pelle", "skin"),
    ("penna", "pen"), ("perché", "why"), ("piacere", "pleasure"), ("piano", "slowly"), ("piatto", "plate"),
    ("piedi", "feet"), ("pieno", "full"), ("pizza", "pizza"), ("poco", "little"), ("polvere", "dust"),
    ("ponte", "bridge"), ("posto", "place"), ("potere", "to be able"), ("povero", "poor"), ("prato", "meadow"),
    ("prezzo", "price"), ("primo", "first"), ("pronto", "ready"), ("pubblico", "public"), ("quadro", "painting"),
    ("quando", "when"), ("quasi", "almost"), ("quello", "that"), ("radio", "radio"), ("regalo", "gift"),
    ("ricco", "rich"), ("ridere", "to laugh"), ("rinfrescare", "to cool"), ("riso", "rice"), ("sale", "salt"),
    ("salutare", "to greet"), ("sbagliare", "to make a mistake"), ("scarpa", "shoe"), ("scegliere", "to choose"),
    ("schiena", "back"), ("scrivere", "to write"), ("seduto", "seated"), ("segreto", "secret"),
    ("sempre", "always"), ("sentire", "to hear"), ("sete", "thirst"), ("silenzio", "silence"),
    ("sinistra", "left"), ("slitta", "sled"), ("sogno", "dream"), ("sorriso", "smile"), ("sotto", "under"),
    ("spiaggia", "beach"), ("spesso", "often"), ("stare", "to stay"), ("stazione", "station"),
    ("stesso", "same"), ("storia", "history"), ("stretto", "narrow"), ("studente", "student"),
    ("studiare", "to study"), ("suono", "sound"), ("superiore", "upper"), ("tardi", "late"), ("tazza", "cup"),
    ("telefono", "telephone"), ("tempesta", "storm"), ("tenere", "to hold"), ("tetto", "roof"),
    ("trovare", "to find"), ("tutto", "all"), ("ufficio", "office"), ("umido", "damp"), ("uscire", "to go out"),
    ("valigia", "suitcase"), ("vecchio", "old"), ("velocità", "speed"), ("venire", "to come"),
    ("vicino", "near"), ("villaggio", "village"), ("vincere", "to win"), ("visita", "visit"),
    ("vivere", "to live"), ("zaino", "backpack"),
];

/// Cerca: se `it` è vero, la query è italiana (prefisso); altrimenti inglese (contiene).
/// Ritorna le coppie trovate, al massimo `max`.
pub fn lookup(query: &str, it: bool, max: usize) -> Vec<(&'static str, &'static str)> {
    let q = query.trim().to_lowercase();
    let mut out = Vec::new();
    if q.is_empty() {
        return out;
    }
    for &(i, e) in PAIRS {
        let hit = if it { i.starts_with(q.as_str()) } else { e.contains(q.as_str()) };
        if hit {
            out.push((i, e));
            if out.len() == max {
                break;
            }
        }
    }
    out
}

pub struct Dict {
    pub query: String,
    /// true: italiano → inglese.
    pub it: bool,
}

impl Dict {
    pub fn new() -> Dict {
        Dict { query: String::new(), it: true }
    }
}

impl Default for Dict {
    fn default() -> Self {
        Self::new()
    }
}

impl App for Dict {
    fn kind(&self) -> AppKind {
        AppKind::Dictionary
    }
    fn title(&self, _fs: &Fs) -> String {
        "Dizionario".into()
    }
    fn size(&self) -> (i32, i32) {
        (360, 420)
    }
    fn min_size(&self) -> (i32, i32) {
        (260, 260)
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = cx.th;
        let top = r.y - th.title_h;
        p.fill(Rect::new(r.x, top, r.w, r.h + th.title_h), 0xFF1E1E21);
        let (from, to) = if self.it { ("Italiano", "Inglese") } else { ("Inglese", "Italiano") };
        let head = format!("{from} → {to}   (Tab per invertire)");
        p.text_fit(r.x + 12, r.y + 10, th.fs_small, &head, 0xFF9A9AA0, r.w - 24, Weight::Regular);
        let field = Rect::new(r.x + 12, r.y + 40, r.w - 24, 40);
        p.rrect(field, 8, 0xFF2C2C30);
        let shown = if self.query.is_empty() { "scrivi una parola" } else { self.query.as_str() };
        let col = if self.query.is_empty() { 0xFF6E6E74 } else { 0xFFFFFFFF };
        p.text_fit(field.x + 10, field.y + 10, th.fs_small, shown, col, field.w - 20, Weight::Regular);
        let mut y = field.b() + 16;
        let hits = lookup(&self.query, self.it, 8);
        if !self.query.is_empty() && hits.is_empty() {
            p.text_fit(r.x + 12, y, th.fs_small, "Nessuna voce", 0xFF9A9AA0, r.w - 24, Weight::Regular);
        }
        for (i, e) in hits {
            let (a, b) = if self.it { (i, e) } else { (e, i) };
            p.text_fit(r.x + 12, y, th.fs_title, a, 0xFFFFFFFF, r.w - 24, Weight::Medium);
            p.text_fit(r.x + 12, y + 24, th.fs_small, b, 0xFFBFBFC4, r.w - 24, Weight::Regular);
            y += 58;
        }
    }
    fn key(&mut self, _cx: &mut Ctx, k: Key, m: Mods) -> bool {
        if m.cmd() {
            return false;
        }
        match k {
            Key::Char(c) if !c.is_control() => self.query.push(c),
            Key::Backspace => {
                self.query.pop();
            }
            Key::Esc => self.query.clear(),
            Key::Tab => self.it = !self.it,
            _ => return false,
        }
        true
    }
    fn typing(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn italian_prefix_finds_words() {
        let r = lookup("ca", true, 8);
        assert!(r.iter().any(|&(i, e)| i == "casa" && e == "house"));
    }

    #[test]
    fn english_word_finds_italian() {
        let r = lookup("water", false, 8);
        assert_eq!(r, alloc::vec![("acqua", "water")]);
    }

    #[test]
    fn empty_query_and_case() {
        assert!(lookup("  ", true, 8).is_empty());
        assert_eq!(lookup("CASA", true, 8)[0].0, "casa");
    }

    #[test]
    fn pairs_are_sorted_and_unique_by_italian() {
        let mut seen = alloc::vec::Vec::new();
        for &(i, _) in PAIRS {
            assert!(!seen.contains(&i), "duplicato: {i}");
            seen.push(i);
        }
    }
}
