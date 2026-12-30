//! Segnalazioni sulla riga (bibbia, «Scrivere»): gli sbagli noti e, se c'è il filtro di `parole`, le parole che non esistono. Nella prosa
//! accenti, apostrofi, parole doppie e spazi; nel codice la prima parentesi che non torna.
use super::syntax::Lang;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// Uno sbaglio: da dove a dove nella riga (in caratteri), che cos'è, come si scrive (`None` se non si sa).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Nota {
    pub da: usize,
    pub a: usize,
    pub frase: &'static str,
    pub giusto: Option<String>,
}

const ACCENTO: &str = "Accento sbagliato";
const SENZA: &str = "Senza accento";
const APOSTROFO: &str = "Con l'apostrofo";
const VIA: &str = "Senza apostrofo";
const COSI: &str = "Si scrive così";
const MANCA: &str = "Manca l'accento";

/// Parole sbagliate e giuste, in minuscolo.
const PAROLE: &[(&str, &str, &str)] = &[
    ("nè", "né", ACCENTO), ("sè", "sé", ACCENTO), ("é", "è", ACCENTO), ("cioé", "cioè", ACCENTO), ("caffé", "caffè", ACCENTO), ("té", "tè", ACCENTO),
    ("fà", "fa", SENZA), ("stà", "sta", SENZA), ("và", "va", SENZA), ("sà", "sa", SENZA), ("quà", "qua", SENZA), ("quì", "qui", SENZA),
    ("sò", "so", SENZA), ("stò", "sto", SENZA), ("nò", "no", SENZA), ("trè", "tre", SENZA), ("blù", "blu", SENZA), ("mà", "ma", SENZA), ("rè", "re", SENZA),
    ("pò", "po'", APOSTROFO), ("daccordo", "d'accordo", APOSTROFO),
    ("qual'è", "qual è", VIA), ("un'altro", "un altro", VIA), ("qualcun'altro", "qualcun altro", VIA), ("nessun'altro", "nessun altro", VIA),
    ("e'", "è", COSI),
    ("propio", "proprio", COSI), ("aereoporto", "aeroporto", COSI), ("pultroppo", "purtroppo", COSI), ("coscenza", "coscienza", COSI), ("conoscienza", "conoscenza", COSI), ("scenza", "scienza", COSI), ("eccezzione", "eccezione", COSI), ("eccezzionale", "eccezionale", COSI), ("metereologia", "meteorologia", COSI), ("accellerare", "accelerare", COSI), ("entusiasto", "entusiasta", COSI),
];
/// Parole con l'accento in fondo che senza non vogliono dire altro («pero» e «sara» sì): «perche», «piu'».
const TRONCHE: &str = "perché poiché finché benché affinché purché nonché anziché sicché più può così già cioè caffè città università qualità attività realtà verità libertà società possibilità necessità novità lunedì martedì mercoledì giovedì venerdì";
/// Parole che due volte di fila sono sempre una svista («piano piano» no).
const DOPPIE: &str = " il lo i gli le un una di del dello dei degli delle da dal dalla in nel nella nei nelle con sul sulla per tra fra e o che al allo alla ai alle the of to and an is ";

/// Come `giusto`, con le maiuscole che aveva: la prima lettera, o tutte.
fn come(w: &str, giusto: &str) -> String {
    if w.chars().filter(|c| c.is_uppercase()).count() > 1 {
        return giusto.to_uppercase();
    }
    let mut c = giusto.chars();
    match c.next() {
        Some(p) if w.chars().next().is_some_and(char::is_uppercase) => p.to_uppercase().chain(c).collect(),
        _ => giusto.into(),
    }
}

fn parola(w: &str) -> Option<(&'static str, String)> {
    let l = w.to_lowercase().replace('’', "'");
    if let Some(&(_, g, f)) = PAROLE.iter().find(|p| p.0 == l) {
        return Some((f, come(w, g)));
    }
    let (nuda, ap) = l.strip_suffix('\'').map_or((l.as_str(), false), |n| (n, true));
    let tronca = |g: &&str| {
        let (i, c) = g.char_indices().last().unwrap_or_default();
        let base = match c { 'à' => "a", 'è' | 'é' => "e", 'ì' => "i", 'ò' => "o", _ => "u" };
        nuda.strip_suffix(base) == Some(&g[..i])
    };
    if let Some(g) = TRONCHE.split(' ').find(tronca) {
        return Some((if ap { COSI } else { MANCA }, come(w, g)));
    }
    // Perchè, poichè, benchè, affinchè, ventitrè: acuto in tutte.
    let t = l.strip_suffix("chè").or(l.strip_suffix("trè")).filter(|t| t.chars().count() > 1)?;
    let n = t.chars().count() + 2;
    Some((ACCENTO, w.chars().take(n).chain(['é']).collect()))
}

const IGNOTA: &str = "Non è nel dizionario";

/// Gli sbagli di una riga di prosa.
pub fn prosa(l: &str) -> Vec<Nota> {
    let (c, mut v) = (l.chars().collect::<Vec<char>>(), Vec::new());
    if l.starts_with("    ") || l.starts_with("```") || l.starts_with('|') {
        return v;
    }
    let lettera = |c: char| c.is_alphabetic() || c == '\'' || c == '’';
    let (mut i, mut codice, mut prima) = (0, false, (String::new(), 0));
    while i < c.len() {
        if c[i] == '`' {
            codice = !codice;
        }
        if codice {
            i += 1;
            continue;
        }
        if lettera(c[i]) {
            let da = i;
            while i < c.len() && lettera(c[i]) {
                i += 1;
            }
            // Le virgolette semplici intorno non sono apostrofi; un indirizzo non è prosa.
            let s = da + (c[da] == '\'' || c[da] == '’') as usize;
            let w: String = c[s..i].iter().collect();
            let indirizzo = c.get(i).is_some_and(|&x| x == '@' || x == '/' || x == '_' || x == ':' && c.get(i + 1) == Some(&'/')) || da > 0 && (matches!(c[da - 1], '@' | '/' | '_' | '.') || c[da - 1].is_ascii_digit());
            if indirizzo {
                while i < c.len() && c[i] != ' ' {
                    i += 1;
                }
                prima.0.clear();
                continue;
            }
            if let Some((frase, g)) = parola(&w) {
                v.push(Nota { da: s, a: i, frase, giusto: Some(g) });
            } else if let Some((salta, giusto)) = super::parole::sconosciuta(&w) {
                v.push(Nota { da: s + salta, a: s + w.trim_end_matches(['\'', '’']).chars().count(), frase: IGNOTA, giusto });
            }
            let basso = w.to_lowercase();
            if basso == prima.0 && c[prima.1..da].iter().all(|&x| x == ' ') && DOPPIE.split(' ').any(|d| d == basso) {
                v.push(Nota { da: prima.1, a: i, frase: "Parola ripetuta", giusto: Some(String::new()) });
            }
            prima = (basso, i);
            continue;
        }
        let dopo = |k: usize| c.get(i + k).copied();
        if c[i] == ' ' && i > 0 && c[i - 1] != ' ' {
            if dopo(1) == Some(' ') && dopo(2).is_some_and(char::is_alphanumeric) && (c[i - 1].is_alphanumeric() || c[i - 1] == ',') {
                v.push(Nota { da: i, a: i + 2, frase: "Uno spazio di troppo", giusto: Some(" ".into()) });
            } else if let (Some(s @ (',' | '.' | ';')), true) = (dopo(1), c[i - 1].is_alphanumeric()) {
                // «lunedì ,poi»: lo spazio va dall'altra parte.
                if dopo(2).is_none_or(|x| x == ' ') {
                    v.push(Nota { da: i, a: i + 2, frase: "Uno spazio di troppo", giusto: Some(s.into()) });
                } else if s != '.' && dopo(2).is_some_and(char::is_alphabetic) {
                    v.push(Nota { da: i, a: i + 2, frase: "Lo spazio va dopo", giusto: Some(format!("{s} ")) });
                }
            }
        } else if matches!(c[i], ',' | ';') && i > 0 && c[i - 1].is_alphabetic() && dopo(1).is_some_and(char::is_alphabetic) {
            v.push(Nota { da: i, a: i + 1, frase: "Manca uno spazio", giusto: Some(format!("{} ", c[i])) });
        }
        i += 1;
    }
    // Una riga in gran parte sconosciuta è in un'altra lingua: non si segna.
    let ignote = v.iter().filter(|n| n.frase == IGNOTA).count();
    if ignote >= 3 && ignote * 5 > l.split_whitespace().count() * 2 {
        v.retain(|n| n.frase != IGNOTA);
    }
    v
}

/// La prima parentesi del codice che non torna, con la sua riga. Una ancora aperta in fondo non ha rimedio.
pub fn parentesi(righe: &[String], lang: Lang) -> Option<(usize, Nota)> {
    if !matches!(lang, Lang::Rust | Lang::C | Lang::Json) {
        return None;
    }
    let mut aperte: Vec<(usize, usize, char)> = Vec::new();
    // Dentro un commento lungo o una stringa che continua sulla riga dopo.
    let mut dentro: Option<char> = None;
    for (r, l) in righe.iter().enumerate().take(5000) {
        let c: Vec<char> = l.chars().collect();
        let mut i = 0;
        // L'ultima lettera vera, per distinguere una divisione da un'espressione fra due barre.
        let mut ultima = '(';
        while i < c.len() {
            let (x, y) = (c[i], c.get(i + 1).copied());
            if let Some(q) = dentro {
                match (q, x) {
                    ('*', '*') if y == Some('/') => (dentro, i) = (None, i + 1),
                    ('*', _) => {}
                    (_, '\\') => i += 1,
                    _ if x == q => dentro = None,
                    _ => {}
                }
                i += 1;
                continue;
            }
            match x {
                '/' if y == Some('/') && lang != Lang::Json => break,
                '/' if y == Some('*') && lang != Lang::Json => (dentro, i) = (Some('*'), i + 1),
                '/' if lang == Lang::C && "(=,:[!&|?{;".contains(ultima) => dentro = Some('/'),
                '"' => dentro = Some('"'),
                '`' if lang == Lang::C => dentro = Some('`'),
                // In Rust può essere una durata ('a): una lettera sola è chiusa subito.
                '\'' if lang == Lang::C || lang == Lang::Rust && (y == Some('\\') || c.get(i + 2) == Some(&'\'')) => dentro = Some('\''),
                '(' | '[' | '{' => aperte.push((r, i, x)),
                ')' | ']' | '}' => {
                    let giusta = aperte.pop().map(|a| match a.2 { '(' => ')', '[' => ']', _ => '}' });
                    if giusta != Some(x) {
                        let (frase, giusto) = if giusta.is_none() { ("Non chiude niente", Some(String::new())) } else { ("Qui si chiude un'altra parentesi", giusta.map(String::from)) };
                        return Some((r, Nota { da: i, a: i + 1, frase, giusto }));
                    }
                }
                _ => {}
            }
            if x != ' ' {
                ultima = x;
            }
            i += 1;
        }
        // Le stringhe semplici e le espressioni finiscono con la riga.
        if matches!(dentro, Some('\'' | '/')) || dentro == Some('"') && lang != Lang::Rust {
            dentro = None;
        }
    }
    let (r, da, _) = aperte.pop()?;
    Some((r, Nota { da, a: da + 1, frase: "Resta aperta", giusto: None }))
}
