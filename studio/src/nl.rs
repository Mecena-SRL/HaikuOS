//! Programmazione in italiano: frasi semplici → testo `.hgame`. Solo regole, nessuna IA.
//!
//! Due livelli:
//! - comandi di evento: «l'anziano dice 'Ciao'», «se ha la chiave dai 50 monete altrimenti ...»;
//! - progetto: «crea un nemico drago con 80 pv», «metti un png anziano in villaggio 5 4 che dice ...».
//!
//! `run` ritorna il testo da applicare con `format::merge` su una copia (`apply` lo fa e
//! rifiuta errori nuovi). Tollerante: articoli, maiuscole, accenti, sinonimi, numeri in lettere.
//! Gli oggetti del progetto si cercano per id o per nome («l'anziano» trova `name="Anziano"`).
//! `describe` fa il contrario: un comando in italiano semplice.

use crate::format::{self, q};
use crate::model::*;
use crate::presets;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

// ------------------------------------------------------------------ contesto e risultato

/// Dove si trova l'utente: evento aperto, mappa e cella del cursore, chi parla per primo.
#[derive(Clone, Debug, Default)]
pub struct Ctx {
    /// Evento a cui aggiungere i comandi (vuoto = evento nuovo).
    pub event: String,
    pub map: String,
    pub x: u16,
    pub y: u16,
    /// Chi parla quando la frase non lo dice (es. il png dell'evento).
    pub who: String,
}

/// Testo `.hgame` prodotto e riassunto in italiano (una riga per azione).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Done {
    pub text: String,
    pub summary: Vec<String>,
}

/// Frasi d'esempio: per l'aiuto e per suggerire la frase più simile.
pub const EXAMPLES: &[&str] = &[
    "l'anziano dice 'Benvenuto!'",
    "chiede 'Vieni con me?' sì o no",
    "se risponde sì dice 'Andiamo!' altrimenti dice 'Peccato.'",
    "se ha la chiave dice 'Entra pure' altrimenti dice 'Serve una chiave'",
    "dai 3 pozioni",
    "togli la chiave",
    "accendi l'interruttore faro",
    "aggiungi 50 monete",
    "porta il giocatore al faro 3 4",
    "cura il gruppo",
    "combatti contro gli slime",
    "aspetta 2 secondi",
    "suona la musica battaglia",
    "Lia si unisce al gruppo",
    "trema lo schermo",
    "fine del gioco",
    "crea un nemico drago con 80 pv e attacco 12",
    "aggiungi una pozione che cura 30 e costa 15",
    "crea un personaggio Marco guerriero",
    "nuova mappa foresta di 30 per 20",
    "metti un png anziano in villaggio 5 4 che dice 'Benvenuto'",
    "metti una porta in villaggio 10 2 verso casa 4 5",
    "metti un forziere con 2 pozioni in grotta 4 4",
    "metti un cartello in villaggio 3 3 che dice 'Pozzo'",
    "quando entro nella grotta trema lo schermo",
    "lo stile del gioco è 16 bit",
    "il gioco inizia nel villaggio 5 5",
];

// ------------------------------------------------------------------ parole

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum K {
    W,
    Q,
    N(i32),
    Comma,
    Sep,
}

#[derive(Clone, Debug)]
struct Tok {
    k: K,
    /// Minuscolo senza accenti (per W); testo (per Q).
    w: String,
    /// Come l'ha scritto l'utente.
    raw: String,
}

impl Tok {
    fn is(&self, s: &str) -> bool {
        self.k == K::W && self.w == s
    }
    fn any(&self, v: &[&str]) -> bool {
        self.k == K::W && v.contains(&self.w.as_str())
    }
    fn n(&self) -> Option<i32> {
        match self.k {
            K::N(n) => Some(n),
            _ => None,
        }
    }
}

/// Minuscolo e senza accenti.
pub fn fold(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        o.push(match c {
            'à' | 'á' | 'â' | 'ä' | 'ã' => 'a',
            'è' | 'é' | 'ê' | 'ë' => 'e',
            'ì' | 'í' | 'î' | 'ï' => 'i',
            'ò' | 'ó' | 'ô' | 'ö' | 'õ' => 'o',
            'ù' | 'ú' | 'û' | 'ü' => 'u',
            c => c,
        });
    }
    o
}

const NUMS: &[(&str, i32)] = &[
    ("zero", 0),
    ("due", 2),
    ("tre", 3),
    ("quattro", 4),
    ("cinque", 5),
    ("sei", 6),
    ("sette", 7),
    ("otto", 8),
    ("nove", 9),
    ("dieci", 10),
    ("undici", 11),
    ("dodici", 12),
    ("tredici", 13),
    ("quattordici", 14),
    ("quindici", 15),
    ("sedici", 16),
    ("diciassette", 17),
    ("diciotto", 18),
    ("diciannove", 19),
    ("venti", 20),
    ("trenta", 30),
    ("quaranta", 40),
    ("cinquanta", 50),
    ("sessanta", 60),
    ("settanta", 70),
    ("ottanta", 80),
    ("novanta", 90),
    ("cento", 100),
    ("duecento", 200),
    ("trecento", 300),
    ("cinquecento", 500),
    ("mille", 1000),
];

/// Parole che non contano (articoli, preposizioni semplici).
const STOP: &[&str] = &[
    "il", "lo", "la", "i", "gli", "le", "l", "un", "uno", "una", "del", "dello", "della", "dei", "degli", "delle", "dell", "di", "d", "dal", "dallo", "dalla", "dagli",
    "dalle", "dall", "con", "col", "coi", "su", "sul", "sulla", "sullo", "sui", "sugli", "sulle", "sull", "tra", "fra", "suo", "sua", "suoi", "sue", "questo", "questa",
    "quel", "quella", "contro", "c", "per", "piu",
];

/// Preposizioni di luogo: diventano tutte `in`.
const LOC: &[&str] = &["in", "nel", "nella", "nello", "nei", "negli", "nelle", "nell", "al", "alla", "allo", "all", "ai", "agli", "alle", "a", "ad", "presso"];

fn opener(c: char) -> Option<&'static [char]> {
    Some(match c {
        '"' => &['"', '”'],
        '«' => &['»'],
        '“' => &['”', '"'],
        '\'' | '‘' | '’' => &['\'', '’'],
        _ => return None,
    })
}

/// Divide il testo in parole, numeri, citazioni e separatori di frase.
fn lex(s: &str) -> Vec<Tok> {
    let cs: Vec<char> = s.chars().collect();
    let mut out: Vec<Tok> = Vec::new();
    let mut i = 0;
    let push = |out: &mut Vec<Tok>, k: K, w: String, raw: String| {
        if matches!(k, K::Sep) && matches!(out.last(), None | Some(Tok { k: K::Sep, .. })) {
            return;
        }
        out.push(Tok { k, w, raw });
    };
    while i < cs.len() {
        let c = cs[i];
        let apos = matches!(c, '\'' | '‘' | '’');
        if let Some(close) = opener(c).filter(|_| !apos || i == 0 || !cs[i - 1].is_alphanumeric()) {
            let mut j = i + 1;
            while j < cs.len() {
                if close.contains(&cs[j]) && (!apos || j + 1 >= cs.len() || !cs[j + 1].is_alphabetic()) {
                    break;
                }
                j += 1;
            }
            let t: String = cs[i + 1..j.min(cs.len())].iter().collect();
            let t = t.trim().to_string();
            push(&mut out, K::Q, t.clone(), t);
            i = j + 1;
            continue;
        }
        if c.is_alphabetic() || c == '_' {
            let mut j = i;
            while j < cs.len() && (cs[j].is_alphabetic() || cs[j] == '_' || cs[j].is_ascii_digit() && cs[i..j].contains(&'_')) {
                j += 1;
            }
            let raw: String = cs[i..j].iter().collect();
            let w = fold(&raw);
            i = j;
            if let Some((_, n)) = NUMS.iter().find(|(s, _)| *s == w) {
                push(&mut out, K::N(*n), w, raw);
            } else if w == "ne" && out.last().map(|t| t.is("se")) == Some(true) {
                out.last_mut().unwrap().w = "sene".into();
            } else if w == "ed" {
                push(&mut out, K::W, "e".into(), raw);
            } else if LOC.contains(&w.as_str()) {
                push(&mut out, K::W, "in".into(), raw);
            } else if !STOP.contains(&w.as_str()) {
                push(&mut out, K::W, w, raw);
            }
            continue;
        }
        if c.is_ascii_digit() || (c == '-' && cs.get(i + 1).map(|d| d.is_ascii_digit()) == Some(true) && (i == 0 || cs[i - 1] == ' ')) {
            let mut j = i + 1;
            while j < cs.len() && cs[j].is_ascii_digit() {
                j += 1;
            }
            let raw: String = cs[i..j].iter().collect();
            let n = raw.parse::<i64>().unwrap_or(0).clamp(-1_000_000, 1_000_000) as i32;
            push(&mut out, K::N(n), raw.clone(), raw);
            i = j;
            continue;
        }
        match c {
            '.' | ';' | '!' | '?' | '\n' => push(&mut out, K::Sep, String::new(), String::new()),
            ',' | ':' => push(&mut out, K::Comma, String::new(), String::new()),
            _ => {}
        }
        i += 1;
    }
    out
}

/// Frasi (divise da punto o a capo).
fn sentences(t: Vec<Tok>) -> Vec<Vec<Tok>> {
    let mut out = Vec::new();
    let mut cur = Vec::new();
    for x in t {
        if x.k == K::Sep {
            if !cur.is_empty() {
                out.push(core::mem::take(&mut cur));
            }
        } else {
            cur.push(x);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn joint(t: &Tok) -> bool {
    t.k == K::Comma || t.k == K::Q || t.any(&["e", "poi", "quindi", "infine", "dopo", "allora", "o"])
}

/// Radice per confronti tolleranti: senza `s` finale e senza vocale finale.
fn stem(w: &str) -> &str {
    let w = if w.len() > 3 { w.strip_suffix('s').unwrap_or(w) } else { w };
    if w.len() > 3 && w.ends_with(['a', 'e', 'i', 'o']) {
        &w[..w.len() - 1]
    } else {
        w
    }
}

/// Parole significative di un nome o id (`slime_blu`, "Chiave di runa").
fn name_words(s: &str) -> Vec<String> {
    fold(s).split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty() && !STOP.contains(w) && !LOC.contains(w)).map(|w| stem(w).to_string()).collect()
}

/// Identificatore dalle parole: minuscolo, senza accenti, `_` al posto degli spazi.
pub fn slug(s: &str) -> String {
    let mut o = String::new();
    for c in fold(s).chars() {
        if c.is_ascii_alphanumeric() {
            o.push(c);
        } else if !o.is_empty() && !o.ends_with('_') {
            o.push('_');
        }
    }
    while o.ends_with('_') {
        o.pop();
    }
    o.truncate(24);
    o
}

/// Prima lettera maiuscola.
pub fn cap(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

fn raws(t: &[Tok]) -> String {
    t.iter().filter(|x| x.k == K::W || matches!(x.k, K::N(_))).map(|x| x.raw.as_str()).collect::<Vec<_>>().join(" ")
}

fn first_q(t: &[Tok]) -> Option<String> {
    t.iter().find(|x| x.k == K::Q).map(|x| x.w.clone())
}

fn pos(t: &[Tok], v: &[&str]) -> Option<usize> {
    t.iter().position(|x| x.any(v))
}

fn has(t: &[Tok], v: &[&str]) -> bool {
    pos(t, v).is_some()
}

/// Unità di misura: il numero sta prima («80 pv», «50 monete»); per gli altri dopo («attacco 12»).
const UNITS: &[&str] = &["pv", "hp", "pm", "mp", "monete", "moneta", "oro", "soldi", "denaro", "gold", "denari", "spiccioli", "danni", "danno", "xp", "exp", "punti", "secondi", "secondo"];

/// Numero accanto a una parola chiave: prima per le unità, dopo per le altre.
fn num_near(t: &[Tok], kw: &[&str]) -> Option<i32> {
    let i = pos(t, kw)?;
    let before = i.checked_sub(1).and_then(|j| t[j].n());
    let after = t.get(i + 1).and_then(|x| x.n());
    if t[i].any(UNITS) {
        before.or(after)
    } else {
        after.or(before)
    }
}

// ------------------------------------------------------------------ ricerca nel progetto

/// Voci candidate: (id, nome).
type Cands = Vec<(String, String)>;

fn cands<T: Named>(v: &[T], name: impl Fn(&T) -> &str) -> Cands {
    v.iter().map(|e| (e.id().to_string(), name(e).to_string())).collect()
}

/// Cerca una voce nelle parole `t[from..]`: ritorna (indice candidato, inizio, lunghezza).
/// Prova frasi di 3, 2, 1 parole; vince la prima posizione con il punteggio migliore.
fn lookup(c: &Cands, t: &[Tok], from: usize) -> Option<(usize, usize, usize)> {
    let keys: Vec<(Vec<String>, Vec<String>)> = c.iter().map(|(id, n)| (name_words(id), name_words(n))).collect();
    for i in from..t.len() {
        if t[i].k != K::W {
            continue;
        }
        let mut best: Option<(u8, usize, usize)> = None;
        for k in (1..=3).rev() {
            if i + k > t.len() || t[i..i + k].iter().any(|x| x.k != K::W || x.is("in") || x.is("e")) {
                continue;
            }
            let ph: Vec<String> = t[i..i + k].iter().flat_map(|x| name_words(&x.w)).collect();
            for (ci, (idw, nw)) in keys.iter().enumerate() {
                let eq = |v: &Vec<String>| v.len() == ph.len() && v.iter().zip(&ph).all(|(a, b)| a == b);
                if ph.is_empty() {
                    continue;
                }
                let s = if eq(idw) || eq(nw) {
                    4
                } else if nw.len() > ph.len() && nw.iter().zip(&ph).all(|(a, b)| a == b) {
                    3
                } else if ph.iter().all(|w| nw.iter().any(|x| x == w) || idw.iter().any(|x| x == w)) {
                    2
                } else {
                    0
                };
                if s > 0 && best.map(|b| s > b.0).unwrap_or(true) {
                    best = Some((s, ci, k));
                }
            }
            if best.map(|b| b.0 >= 3).unwrap_or(false) {
                break;
            }
        }
        if let Some((_, ci, k)) = best {
            return Some((ci, i, k));
        }
    }
    None
}

fn preset_db() -> Project {
    format::parse(presets::DATABASE).unwrap_or_default()
}

/// Npc di tutte le mappe: (mappa, indice, nome).
fn npcs(p: &Project) -> Vec<(usize, usize, String)> {
    let mut v = Vec::new();
    for (mi, m) in p.maps.iter().enumerate() {
        for (ti, t) in m.things.iter().enumerate() {
            if let ThingKind::Npc { name, .. } = &t.kind {
                v.push((mi, ti, name.clone()));
            }
        }
    }
    v
}

/// Interruttori usati nel progetto (comandi `set`, condizioni, `if=`/`unless=`).
fn switches(p: &Project) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    let mut add = |s: &str| {
        if !s.is_empty() && !v.iter().any(|x| x == s) {
            v.push(s.into());
        }
    };
    for s in p.events.iter().chain(&p.cutscenes) {
        for c in &s.cmds {
            match c {
                Cmd::Set { sw, .. } => add(sw),
                Cmd::If { cond: Cond::Sw(sw), .. } => add(sw),
                _ => {}
            }
        }
    }
    for m in &p.maps {
        for t in &m.things {
            add(&t.if_sw);
            add(&t.unless_sw);
        }
    }
    v
}

fn list_names(c: &Cands, max: usize) -> String {
    let mut s: Vec<&str> = c.iter().take(max).map(|x| x.1.as_str()).collect();
    if c.len() > max {
        s.push("…");
    }
    if s.is_empty() {
        "nessuno".into()
    } else {
        s.join(", ")
    }
}

/// Primo id libero per un tipo di voce.
pub fn fresh(p: &Project, kind: &str, base: &str) -> String {
    let mut base = slug(base);
    if base.is_empty() || base.as_bytes()[0].is_ascii_digit() {
        base = format!("{}{base}", if kind.is_empty() { "voce" } else { kind });
    }
    let taken = |s: &str| match kind {
        "item" => p.item(s).is_some(),
        "enemy" => p.enemy(s).is_some(),
        "troop" => p.troop(s).is_some(),
        "actor" => p.actor(s).is_some(),
        "class" => p.class(s).is_some(),
        "skill" => p.skill(s).is_some(),
        "map" => p.map(s).is_some(),
        "event" => p.event(s).is_some(),
        "cutscene" => p.cutscene(s).is_some(),
        "song" => p.song(s).is_some(),
        "sound" => p.sound(s).is_some(),
        "block" => get(&p.pieces, s).is_some(),
        "look" => get(&p.looks, s).is_some(),
        _ => false,
    };
    if !taken(&base) {
        return base;
    }
    (2..).map(|i| format!("{base}{i}")).find(|s| !taken(s)).unwrap_or(base)
}

/// Cella calpestabile e libera più vicina al centro della mappa (o all'inizio del gioco).
pub fn spot(p: &Project, m: &Map) -> (u16, u16) {
    if p.game.start.map == m.id {
        return (p.game.start.x, p.game.start.y);
    }
    let (cx, cy) = (m.w as i32 / 2, m.h as i32 / 2);
    let mut best = (0u16, 0u16, i32::MAX);
    for y in 0..m.h as i32 {
        for x in 0..m.w as i32 {
            let ok = m.tile(x, y).map(|c| !p.solid(c)).unwrap_or(false) && m.thing_at(x as u16, y as u16).is_none();
            let d = (x - cx).abs() + (y - cy).abs();
            if ok && d < best.2 {
                best = (x as u16, y as u16, d);
            }
        }
    }
    (best.0, best.1)
}

/// Aspetto preset per una parola (anziano → vecchio, orco → goblin...).
pub fn look_for(p: &Project, w: &str) -> Option<String> {
    let w = fold(w);
    let syn: &[(&str, &str)] = &[
        ("anziano", "vecchio"),
        ("anziana", "vecchio"),
        ("nonno", "vecchio"),
        ("nonna", "vecchio"),
        ("saggio", "vecchio"),
        ("soldato", "guardia"),
        ("cavaliere", "guardia"),
        ("bimbo", "bambino"),
        ("bimba", "bambino"),
        ("bambina", "bambino"),
        ("ragazzo", "bambino"),
        ("regina", "re"),
        ("principe", "re"),
        ("principessa", "eroina"),
        ("pescatore", "marinaio"),
        ("capitano", "marinaio"),
        ("contadina", "contadino"),
        ("oste", "mercante"),
        ("venditore", "mercante"),
        ("negoziante", "mercante"),
        ("prete", "chierico"),
        ("sacerdote", "chierico"),
        ("strega", "mago"),
        ("maga", "mago"),
        ("ladra", "ladro"),
        ("orco", "goblin"),
        ("zombi", "scheletro"),
        ("zombie", "scheletro"),
        ("spettro", "fantasma"),
        ("cane", "lupo"),
        ("pipistrelli", "pipistrello"),
        ("ragno", "pipistrello"),
        ("gatta", "gatto"),
        ("eroe", "eroe"),
    ];
    if let Some(l) = p.looks.iter().find(|l| l.id == w) {
        return Some(l.id.clone());
    }
    if let Some(l) = presets::LOOKS.iter().find(|l| l.id == w || stem(l.id) == stem(&w)) {
        return Some(l.id.into());
    }
    syn.iter().find(|(a, _)| *a == w).map(|(_, b)| (*b).into())
}

// ------------------------------------------------------------------ verbi dei comandi

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum V {
    Say,
    Ask,
    Give,
    Take,
    On,
    Off,
    Add,
    Warp,
    Heal,
    Battle,
    Wait,
    Music,
    Sound,
    Join,
    Leave,
    Win,
    Lose,
    Shake,
    FadeOut,
    FadeIn,
    Shop,
    Hide,
    Show,
    Play,
    Var,
    View,
    Move,
}

fn verb(w: &str) -> Option<V> {
    Some(match w {
        "dice" | "dici" | "dire" | "parla" | "esclama" | "grida" | "urla" | "sussurra" | "racconta" | "risponde" | "scrivi" | "scrive" | "messaggio" | "narra"
        | "narratore" | "pensa" | "annuncia" => V::Say,
        "chiede" | "chiedi" | "domanda" | "domandi" | "chiedere" => V::Ask,
        "dai" | "da" | "dare" | "dona" | "regala" | "consegna" | "riceve" | "ricevi" | "ottiene" | "ottieni" | "trova" | "trovi" | "prende" | "prendi"
        | "raccoglie" | "raccogli" | "guadagna" | "guadagni" => V::Give,
        "togli" | "toglie" | "rimuovi" | "rimuove" | "perde" | "perdi" | "consuma" | "cede" | "ruba" | "paga" | "paghi" | "spende" | "spendi" => V::Take,
        "accendi" | "accende" | "attiva" | "attivi" | "accendere" => V::On,
        "spegni" | "spegne" | "disattiva" | "disattivi" => V::Off,
        "aggiungi" | "aggiunge" => V::Add,
        "porta" | "teletrasporta" | "trasporta" | "manda" | "vai" | "torna" | "teletrasporto" => V::Warp,
        "cura" | "curi" | "guarisci" | "guarisce" | "ripristina" | "riposa" | "riposo" | "rianima" => V::Heal,
        "combatti" | "combatte" | "battaglia" | "lotta" | "affronta" | "affronti" | "attacca" | "attaccano" | "scontro" | "combattimento" => V::Battle,
        "aspetta" | "attendi" | "attende" | "pausa" | "aspettare" => V::Wait,
        "suona" | "musica" | "canzone" => V::Music,
        "suono" | "effetto" => V::Sound,
        "unisce" | "unirsi" | "unisci" => V::Join,
        "lascia" | "abbandona" | "sene" | "esce" => V::Leave,
        "vittoria" | "vince" | "vinci" | "vinto" | "finisce" => V::Win,
        "sconfitta" | "perso" => V::Lose,
        "trema" | "tremare" | "scuoti" | "scuote" | "terremoto" => V::Shake,
        "dissolvenza" | "oscura" | "buio" => V::FadeOut,
        "schiarisci" | "illumina" => V::FadeIn,
        "negozio" | "vende" | "vendi" | "bottega" | "compra" | "compri" => V::Shop,
        "nascondi" | "nasconde" | "scompare" | "sparisce" | "svanisce" => V::Hide,
        "mostra" | "appare" | "compare" | "ricompare" | "riappare" => V::Show,
        "scena" | "cutscene" | "filmato" | "avvia" => V::Play,
        "aumenta" | "incrementa" | "diminuisci" | "diminuisce" | "imposta" | "variabile" | "contatore" => V::Var,
        "vista" | "visuale" | "inquadratura" => V::View,
        "cammina" | "va" | "muovi" | "muove" | "sposta" | "spostati" | "corre" => V::Move,
        _ => return None,
    })
}

fn is_verb(t: &Tok) -> bool {
    t.k == K::W && verb(&t.w).is_some()
}

/// Divide una frase in comandi: «dice 'Ciao' e dà una pozione» → due.
fn clauses(t: &[Tok]) -> Vec<&[Tok]> {
    let mut out = Vec::new();
    let (mut start, mut has_verb) = (0, false);
    for i in 0..t.len() {
        if !is_verb(&t[i]) {
            continue;
        }
        if has_verb {
            // Chi parla può stare prima del verbo: «e l'anziano dice».
            let mut k = i;
            while k > start + 1 && i - k < 3 && t[k - 1].k == K::W && !joint(&t[k - 1]) && !is_verb(&t[k - 1]) {
                k -= 1;
            }
            if k > start && joint(&t[k - 1]) {
                out.push(&t[start..k]);
                start = k;
            }
        }
        has_verb = true;
    }
    if start < t.len() {
        out.push(&t[start..]);
    }
    out
}

const MONEY: &[&str] = &["monete", "moneta", "oro", "soldi", "denaro", "gold", "denari", "spiccioli"];

// ------------------------------------------------------------------ comandi

#[derive(Clone, Copy)]
struct Frame {
    inline: bool,
    chained: bool,
}

/// Traduttore dei comandi: produce righe `.hgame` di un evento.
struct Gen<'a> {
    p: &'a Project,
    db: Project,
    ctx: &'a Ctx,
    out: Vec<String>,
    /// Voci da aggiungere prima dell'evento (preset del database, gruppi nuovi, mappe ritoccate).
    extra: Vec<String>,
    stack: Vec<Frame>,
    /// L'ultimo `end` chiuso a fine frase: «Altrimenti ...» nella frase dopo lo riapre.
    closed: Option<usize>,
    ask: Vec<String>,
}

impl<'a> Gen<'a> {
    fn new(p: &'a Project, ctx: &'a Ctx) -> Gen<'a> {
        Gen { p, db: Project::default(), ctx, out: Vec::new(), extra: Vec::new(), stack: Vec::new(), closed: None, ask: Vec::new() }
    }

    fn db(&mut self) -> &Project {
        if self.db.items.is_empty() {
            self.db = preset_db();
        }
        &self.db
    }

    fn line(&mut self, s: String) {
        self.out.push(s);
    }

    fn run(&mut self, sents: &[Vec<Tok>]) -> Result<(), String> {
        for s in sents {
            for part in split_sentence(s) {
                self.sentence(part)?;
            }
        }
        while self.stack.pop().is_some() {
            self.line("end".into());
        }
        Ok(())
    }

    fn sentence(&mut self, t: &[Tok]) -> Result<(), String> {
        let mut t = t;
        let mut close = false;
        while let Some(x) = t.first() {
            if x.any(&["poi", "allora", "e", "quindi", "infine"]) || x.k == K::Comma {
                t = &t[1..];
            } else {
                break;
            }
        }
        if t.len() > 1 && t[t.len() - 1].any(&["fine", "basta"]) && !game_end(t) {
            t = &t[..t.len() - 1];
            close = true;
        }
        if t.is_empty() {
            return Ok(());
        }
        let f = &t[0];
        if f.any(&["fine", "basta", "finese"]) && (t.len() == 1 || t[1..].iter().all(|x| x.any(&["se", "blocco", "condizione"]))) {
            return self.end_block();
        }
        if f.any(&["altrimenti", "senno", "invece"]) {
            self.else_()?;
            let rest = &t[1..];
            if !rest.is_empty() {
                if rest[0].is("se") {
                    self.if_(rest, true)?;
                } else {
                    self.body(rest)?;
                }
            }
        } else if f.is("se") {
            self.if_(t, false)?;
        } else {
            self.body(t)?;
        }
        // Fine frase: chiude i blocchi scritti tutti in una frase.
        while self.stack.last().map(|f| f.inline) == Some(true) {
            let fr = self.stack.pop().unwrap();
            self.line("end".into());
            self.closed = Some(self.out.len() - 1);
            if !fr.chained {
                break;
            }
        }
        if close {
            self.end_block()?;
        }
        Ok(())
    }

    fn end_block(&mut self) -> Result<(), String> {
        loop {
            let Some(f) = self.stack.pop() else { return Err("«fine» senza un «se» aperto".into()) };
            self.line("end".into());
            self.closed = None;
            if !f.chained {
                return Ok(());
            }
        }
    }

    fn else_(&mut self) -> Result<(), String> {
        if self.stack.is_empty() {
            match self.closed {
                Some(i) if i + 1 == self.out.len() => {
                    self.out.pop();
                    self.stack.push(Frame { inline: true, chained: false });
                }
                _ => return Err("«altrimenti» senza un «se» prima".into()),
            }
        }
        self.closed = None;
        self.line("else".into());
        Ok(())
    }

    fn if_(&mut self, t: &[Tok], chained: bool) -> Result<(), String> {
        // Condizione: fino ad «allora», a una virgola o al primo verbo (con chi parla).
        let mut j = 2.min(t.len());
        while j < t.len() && !t[j].is("allora") && t[j].k != K::Comma && !is_verb(&t[j]) {
            j += 1;
        }
        if j < t.len() && is_verb(&t[j]) {
            // Il soggetto del verbo appartiene al comando: «se ... Teo si unisce».
            let mut end = j;
            if end > 2 && t[end - 1].is("si") && matches!(verb(&t[j].w), Some(V::Join | V::Move | V::Leave)) {
                end -= 1;
            }
            let mut k = end;
            while k > 2 && t[k - 1].k == K::W && self.speaker(&t[k - 1..end]).is_some() {
                k -= 1;
            }
            if k < end {
                j = k;
            }
        }
        let line = self.cond(&t[1..j])?;
        self.line(line);
        let mut rest = &t[j..];
        while rest.first().map(|x| x.is("allora") || x.k == K::Comma) == Some(true) {
            rest = &rest[1..];
        }
        self.stack.push(Frame { inline: !rest.is_empty(), chained });
        if let Some(a) = pos(rest, &["altrimenti", "senno"]) {
            self.body(&rest[..a])?;
            self.line("else".into());
            let r2 = &rest[a + 1..];
            if r2.first().map(|x| x.is("se")) == Some(true) {
                return self.if_(r2, true);
            }
            return self.body(r2);
        }
        self.body(rest)
    }

    fn cond(&mut self, t: &[Tok]) -> Result<String, String> {
        let mut not = t.iter().any(|x| x.is("non"));
        let t: Vec<Tok> = t.iter().filter(|x| !x.any(&["non", "ha", "hai", "possiede", "possiedi", "giocatore", "gia", "stato", "sono", "e", "almeno"])).cloned().collect();
        let t = &t[..];
        let n = |not: bool| if not { "not " } else { "" };
        if t.is_empty() {
            return Err("manca la condizione dopo «se»".into());
        }
        // Risposta a una domanda.
        if has(t, &["risponde", "risposto", "sceglie", "scelto", "scegli", "rispondi", "dice", "detto"]) {
            let ans = first_q(t).map(|s| fold(&s)).or_else(|| t.iter().rev().find(|x| x.k == K::W).map(|x| x.w.clone())).unwrap_or_default();
            let ord = match ans.as_str() {
                "prima" | "primo" => Some(0),
                "seconda" | "secondo" => Some(1),
                "terza" | "terzo" => Some(2),
                "quarta" | "quarto" => Some(3),
                _ => t.iter().find_map(|x| x.n()).map(|n| (n - 1).max(0) as usize),
            };
            let i = self.ask.iter().position(|o| fold(o) == ans).or(ord).or(match ans.as_str() {
                "si" | "ok" | "certo" => Some(0),
                "no" => Some(1),
                _ => None,
            });
            return match i {
                Some(i) => Ok(format!("if {}choice {i}", n(not))),
                None => Err(format!("non trovo la risposta «{ans}» nella domanda prima")),
            };
        }
        // Interruttore.
        const ON: &[&str] = &["acceso", "accesa", "attivo", "attiva", "vero"];
        const OFF: &[&str] = &["spento", "spenta", "disattivo", "disattiva", "falso"];
        if has(t, &["interruttore", "flag"]) || has(t, ON) || has(t, OFF) {
            if has(t, OFF) {
                not = !not;
            }
            let rest: Vec<Tok> = t.iter().filter(|x| !x.any(&["interruttore", "flag"]) && !x.any(ON) && !x.any(OFF)).cloned().collect();
            let id = self.switch(&rest)?;
            return Ok(format!("if {}sw {id}", n(not)));
        }
        if has(t, &["gruppo", "squadra"]) {
            let c = cands(&self.p.actors, |a| &a.name);
            let (ci, ..) = lookup(&c, t, 0).ok_or_else(|| format!("chi deve essere nel gruppo? Personaggi: {}", list_names(&c, 8)))?;
            return Ok(format!("if {}party {}", n(not), c[ci].0));
        }
        if has(t, &["variabile", "contatore"]) {
            let i = pos(t, &["variabile", "contatore"]).unwrap();
            let name = t.get(i + 1).filter(|x| x.k == K::W).map(|x| slug(&x.w)).ok_or("quale variabile?")?;
            let v = t.iter().find_map(|x| x.n()).ok_or("con che numero confronto la variabile?")?;
            let op = if has(t, &["maggiore", "sopra", "oltre"]) {
                ">"
            } else if has(t, &["minore", "sotto", "meno"]) {
                "<"
            } else if has(t, &["diversa", "diverso"]) {
                "!="
            } else if t.iter().any(|x| x.is("almeno")) {
                ">="
            } else {
                "=="
            };
            return Ok(format!("if {}var {name} {op} {v}", n(not)));
        }
        if has(t, MONEY) {
            let g = num_near(t, MONEY).or_else(|| t.iter().find_map(|x| x.n())).ok_or("quante monete?")?;
            return Ok(format!("if {}gold {}", n(not), g.max(0)));
        }
        if let Some((id, k, _)) = self.item_at(t, 0) {
            let cnt = t.iter().find_map(|x| x.n()).unwrap_or(1).max(1);
            let _ = k;
            return Ok(if cnt > 1 { format!("if {}item {id} {cnt}", n(not)) } else { format!("if {}item {id}", n(not)) });
        }
        let sw: Cands = switches(self.p).into_iter().map(|s| (s.clone(), s)).collect();
        if let Some((ci, ..)) = lookup(&sw, t, 0) {
            return Ok(format!("if {}sw {}", n(not), sw[ci].0));
        }
        Err(format!(
            "non capisco la condizione «{}». Esempi: se ha la chiave · se l'interruttore faro è acceso · se risponde sì · se ha 50 monete · se Lia è nel gruppo",
            raws(t)
        ))
    }

    /// Id di un interruttore: uno già usato se le parole lo trovano, altrimenti nuovo.
    fn switch(&self, t: &[Tok]) -> Result<String, String> {
        let sw: Cands = switches(self.p).into_iter().map(|s| (s.clone(), s)).collect();
        if let Some((ci, ..)) = lookup(&sw, t, 0) {
            return Ok(sw[ci].0.clone());
        }
        let s = slug(&t.iter().filter(|x| x.k == K::W && !x.is("in")).map(|x| x.w.as_str()).collect::<Vec<_>>().join(" "));
        if s.is_empty() {
            Err("quale interruttore? Es.: accendi l'interruttore faro".into())
        } else {
            Ok(s)
        }
    }

    /// Oggetto nelle parole da `from`: (id, indice, lunghezza). Cerca anche nel database pronto.
    fn item_at(&mut self, t: &[Tok], from: usize) -> Option<(String, usize, usize)> {
        let c = cands(&self.p.items, |i| &i.name);
        if let Some((ci, i, k)) = lookup(&c, t, from) {
            return Some((c[ci].0.clone(), i, k));
        }
        let db = self.db().clone();
        let c = cands(&db.items, |i| &i.name);
        let (ci, i, k) = lookup(&c, t, from)?;
        let id = c[ci].0.clone();
        let mut o = String::new();
        format::write_item(&mut o, db.item(&id)?);
        if !self.extra.contains(&o) {
            self.extra.push(o);
        }
        Some((id, i, k))
    }

    /// Nome di chi parla: png o personaggio trovato nelle parole, o le parole stesse.
    fn speaker(&self, t: &[Tok]) -> Option<String> {
        if t.is_empty() || t.iter().any(|x| x.k != K::W) {
            return None;
        }
        let mut c: Cands = npcs(self.p).into_iter().map(|(_, _, n)| (slug(&n), n)).collect();
        c.extend(cands(&self.p.actors, |a| &a.name).into_iter().map(|(_, n)| (slug(&n), n)));
        let (ci, i, k) = lookup(&c, t, 0)?;
        (i == 0 && k == t.len()).then(|| c[ci].1.clone())
    }

    /// Un comando (o una lista di oggetti) da una parte di frase.
    fn body(&mut self, t: &[Tok]) -> Result<(), String> {
        for c in clauses(t) {
            self.clause(c)?;
        }
        Ok(())
    }

    fn clause(&mut self, t: &[Tok]) -> Result<(), String> {
        let t: Vec<Tok> = {
            let mut v = t.to_vec();
            while v.last().map(joint).unwrap_or(false) && v.last().map(|x| x.k != K::Q).unwrap_or(false) {
                v.pop();
            }
            while v.first().map(|x| x.any(&["e", "poi", "quindi", "infine", "dopo", "allora"]) || x.k == K::Comma).unwrap_or(false) {
                v.remove(0);
            }
            v
        };
        let t = &t[..];
        if t.is_empty() {
            return Ok(());
        }
        let vi = t.iter().position(is_verb);
        let mut v = vi.and_then(|i| verb(&t[i].w));
        // Parole chiave che decidono da sole.
        if game_end(t) || has(t, &["vittoria"]) {
            v = Some(V::Win);
        } else if has(t, &["over", "sconfitta"]) || has(t, &["perde", "perso"]) && has(t, &["partita", "gioco"]) {
            v = Some(V::Lose);
        } else if has(t, &["musica", "canzone", "brano"]) {
            v = Some(V::Music);
        } else if has(t, &["suono", "effetto"]) {
            v = Some(V::Sound);
        } else if has(t, &["variabile", "contatore"]) {
            v = Some(V::Var);
        } else if has(t, &["scena", "cutscene", "filmato"]) {
            v = Some(V::Play);
        } else if has(t, &["gruppo", "squadra"]) && has(t, &["unisce", "unirsi", "unisci", "entra", "aggiungi", "aggiunge"]) {
            v = Some(V::Join);
        } else if has(t, &["sene"]) || has(t, &["gruppo", "squadra"]) && has(t, &["lascia", "esce", "abbandona", "via"]) {
            v = Some(V::Leave);
        } else if has(t, &["schermo"]) && has(t, &["nero", "buio", "scuro"]) {
            v = Some(V::FadeOut);
        } else if has(t, &["luce"]) && has(t, &["torna", "ritorna"]) {
            v = Some(V::FadeIn);
        } else if v == Some(V::Move) && has(t, &["giocatore", "gruppo", "eroe"]) {
            v = Some(V::Warp);
        } else if v == Some(V::Leave) && !has(t, &["gruppo", "squadra"]) {
            v = Some(V::Take);
        }
        let Some(v) = v else {
            // Solo testo tra virgolette: è una battuta.
            if let Some(q) = first_q(t) {
                let who = self.speaker(&t[..t.iter().position(|x| x.k == K::Q).unwrap()]).unwrap_or_else(|| self.ctx.who.clone());
                self.line(format!("say {} {}", q_(&who), q_(&q)));
                return Ok(());
            }
            return Err(suggest(&raws(t)));
        };
        let vi = vi.unwrap_or(0);
        let after = &t[(vi + 1).min(t.len())..];
        match v {
            V::Say => {
                let before = &t[..vi];
                let who = if before.is_empty() {
                    // «dice l'anziano 'Ciao'»
                    let qi = after.iter().position(|x| x.k == K::Q).unwrap_or(after.len());
                    self.speaker(&after[..qi]).unwrap_or_else(|| self.ctx.who.clone())
                } else {
                    self.speaker(before).unwrap_or_else(|| if before.iter().any(|x| x.any(&["narratore", "voce"])) { String::new() } else { cap(&raws(before)) })
                };
                let who = if t[vi].any(&["narratore", "narra", "scrivi", "scrive", "messaggio", "annuncia"]) && before.is_empty() { String::new() } else { who };
                let text = match first_q(after) {
                    Some(q) => q,
                    None => {
                        let s = raws(after);
                        if s.is_empty() {
                            return Err("cosa dice? Scrivi la frase tra virgolette: dice 'Ciao!'".into());
                        }
                        cap(&s)
                    }
                };
                self.line(format!("say {} {}", q_(&who), q_(&text)));
            }
            V::Ask => {
                let qs: Vec<String> = after.iter().filter(|x| x.k == K::Q).map(|x| x.w.clone()).collect();
                let Some(question) = qs.first().cloned() else { return Err("cosa chiede? Es.: chiede 'Vieni?' sì o no".into()) };
                let mut opts: Vec<String> = qs[1..].to_vec();
                if opts.is_empty() {
                    let qi = after.iter().position(|x| x.k == K::Q).unwrap_or(0);
                    for x in &after[qi + 1..] {
                        if x.k == K::W && !x.any(&["o", "oppure", "e", "risposte", "risposta", "scelte"]) {
                            opts.push(if x.w == "si" { "Sì".into() } else { cap(&x.raw) });
                        }
                    }
                }
                if opts.is_empty() {
                    opts = vec!["Sì".into(), "No".into()];
                }
                let mut s = format!("ask {}", q(&question));
                for o in &opts {
                    s.push(' ');
                    s.push_str(&q(o));
                }
                self.ask = opts;
                self.line(s);
            }
            V::Give | V::Take | V::Add => {
                let sign = if v == V::Take { -1 } else { 1 };
                if v == V::Add && has(t, &["gruppo", "squadra"]) {
                    return self.join(t, true);
                }
                if has(t, MONEY) {
                    let g = num_near(t, MONEY).or_else(|| t.iter().find_map(|x| x.n())).ok_or("quante monete?")?;
                    self.line(format!("gold {}", sign * g));
                    // Altri oggetti nella stessa frase («dai 50 monete e 2 pozioni»).
                }
                let mut from = vi + 1;
                let mut any = has(t, MONEY);
                while let Some((id, i, k)) = self.item_at(t, from) {
                    let n = (i > 0).then(|| t[i - 1].n()).flatten().unwrap_or(1).clamp(1, 999);
                    let kw = if sign < 0 { "take" } else { "give" };
                    self.line(if n > 1 { format!("{kw} {id} {n}") } else { format!("{kw} {id}") });
                    from = i + k;
                    any = true;
                }
                if !any {
                    let c = cands(&self.p.items, |i| &i.name);
                    return Err(format!("quale oggetto? «{}» non lo trovo. Oggetti: {}", raws(after), list_names(&c, 10)));
                }
            }
            V::On | V::Off => {
                let rest: Vec<Tok> = after.iter().filter(|x| !x.any(&["interruttore", "flag"])).cloned().collect();
                let id = self.switch(&rest)?;
                self.line(format!("set {id} {}", if v == V::On { "on" } else { "off" }));
            }
            V::Warp => {
                let c = cands(&self.p.maps, |m| &m.name);
                let skip = t.iter().position(|x| x.any(&["giocatore", "gruppo", "eroe", "eroi"])).map(|i| i + 1).unwrap_or(vi + 1);
                let (ci, i, k) = lookup(&c, t, skip).or_else(|| lookup(&c, t, vi + 1)).ok_or_else(|| format!("dove lo porto? Mappe: {}", list_names(&c, 10)))?;
                let m = &self.p.maps[find(&self.p.maps, &c[ci].0).unwrap()];
                let ns: Vec<i32> = t[i + k..].iter().filter_map(|x| x.n()).collect();
                let (x, y) = if ns.len() >= 2 { (ns[0].max(0) as u16, ns[1].max(0) as u16) } else { spot(self.p, m) };
                self.line(format!("warp {} {x} {y}", m.id));
            }
            V::Heal => self.line("heal".into()),
            V::Battle => {
                let c = cands(&self.p.troops, |t| &t.id);
                let id = match lookup(&c, t, vi + 1) {
                    Some((ci, ..)) => c[ci].0.clone(),
                    None => {
                        let e = cands(&self.p.enemies, |e| &e.name);
                        if let Some((ei, ..)) = lookup(&e, t, vi + 1) {
                            let eid = e[ei].0.clone();
                            match self.p.troops.iter().find(|tr| tr.enemies.iter().all(|x| *x == eid)) {
                                Some(tr) => tr.id.clone(),
                                None => {
                                    let tid = fresh(self.p, "troop", &eid);
                                    self.extra.push(format!("troop {tid} {eid}\n"));
                                    tid
                                }
                            }
                        } else {
                            let db = self.db().clone();
                            let dc = cands(&db.troops, |t| &t.id);
                            let (ci, ..) = lookup(&dc, t, vi + 1).ok_or_else(|| format!("contro chi? Gruppi: {} · Nemici: {}", list_names(&c, 8), list_names(&e, 8)))?;
                            let tr = db.troop(&dc[ci].0).unwrap();
                            for en in &tr.enemies {
                                if self.p.enemy(en).is_none() {
                                    let mut o = String::new();
                                    format::write_enemy(&mut o, db.enemy(en).unwrap());
                                    if !self.extra.contains(&o) {
                                        self.extra.push(o);
                                    }
                                }
                            }
                            let mut o = String::new();
                            format::write_troop(&mut o, tr);
                            self.extra.push(o);
                            tr.id.clone()
                        }
                    }
                };
                self.line(format!("battle {id}"));
            }
            V::Wait => {
                let n = t.iter().find_map(|x| x.n());
                let frames = if has(t, &["mezzo"]) {
                    30
                } else if has(t, &["attimo", "momento", "poco"]) && n.is_none() {
                    30
                } else if has(t, &["minuto", "minuti"]) {
                    n.unwrap_or(1) * 3600
                } else if has(t, &["fotogrammi", "tick", "frame"]) {
                    n.unwrap_or(30)
                } else {
                    n.unwrap_or(1) * 60
                };
                self.line(format!("wait {}", frames.clamp(1, 65535)));
            }
            V::Music => {
                if has(t, &["ferma", "fermare", "stop", "silenzio", "spegni", "togli", "basta"]) {
                    self.line("music stop".into());
                } else {
                    let id = self.song(t)?;
                    self.line(format!("music {id}"));
                }
            }
            V::Sound => {
                let c = cands(&self.p.sounds, |s| &s.id);
                let i = pos(t, &["suono", "effetto"]).unwrap_or(vi);
                let id = match lookup(&c, t, i + 1) {
                    Some((ci, ..)) => c[ci].0.clone(),
                    None => t[i + 1..].iter().find(|x| x.k == K::W && !x.is("in")).map(|x| slug(&x.w)).ok_or("quale suono? Es.: suona il suono passo")?,
                };
                self.line(format!("sound {id}"));
            }
            V::Join => self.join(t, true)?,
            V::Leave => self.join(t, false)?,
            V::Win => self.line("win".into()),
            V::Lose => self.line("lose".into()),
            V::Shake => {
                let n = t.iter().find_map(|x| x.n()).map(|s| s * 60).unwrap_or(20);
                self.line(format!("shake {}", n.clamp(1, 65535)));
            }
            V::FadeOut => self.line("fade out".into()),
            V::FadeIn => self.line("fade in".into()),
            V::Shop => {
                let mut ids: Vec<String> = Vec::new();
                let mut from = vi + 1;
                while let Some((id, i, k)) = self.item_at(t, from) {
                    if !ids.contains(&id) {
                        ids.push(id);
                    }
                    from = i + k;
                }
                if ids.is_empty() {
                    ids = self.p.items.iter().filter(|i| i.kind != ItemKind::Key && i.price > 0).take(6).map(|i| i.id.clone()).collect();
                }
                if ids.is_empty() {
                    return Err("cosa vende? Es.: vende pozioni ed eteri".into());
                }
                self.line(format!("shop {}", ids.join(" ")));
            }
            V::Hide | V::Show => {
                let who = self.thing_id(&t[..vi]).or_else(|| self.thing_id(after)).unwrap_or_default();
                let kw = if v == V::Hide { "hide" } else { "show" };
                self.line(if who.is_empty() { kw.into() } else { format!("{kw} {who}") });
            }
            V::Play => {
                let c = cands(&self.p.cutscenes, |c| &c.id);
                let (ci, ..) = lookup(&c, t, 0).ok_or_else(|| format!("quale scena? Cutscene: {}", list_names(&c, 10)))?;
                self.line(format!("play {}", c[ci].0));
            }
            V::Var => {
                let i = pos(t, &["variabile", "contatore"]).ok_or("quale variabile? Es.: aumenta la variabile punti di 1")?;
                let name = t.get(i + 1).filter(|x| x.k == K::W).map(|x| slug(&x.w)).ok_or("quale variabile? Es.: aumenta la variabile punti di 1")?;
                let n = t.iter().find_map(|x| x.n()).unwrap_or(1);
                let op = if has(t, &["aumenta", "incrementa", "aggiungi", "aggiunge", "somma"]) {
                    "+="
                } else if has(t, &["diminuisci", "diminuisce", "togli", "toglie", "sottrai"]) {
                    "-="
                } else {
                    "="
                };
                self.line(format!("var {name} {op} {n}"));
            }
            V::View => {
                let vw = if has(t, &["isometrica", "isometrico", "iso"]) {
                    "iso"
                } else if has(t, &["alto", "piatta", "normale"]) || t.iter().any(|x| x.n() == Some(2)) {
                    "flat"
                } else {
                    "mode7"
                };
                self.line(format!("view {vw}"));
            }
            V::Move => {
                let who = self.thing_id(&t[..vi]).or_else(|| self.thing_id(after)).ok_or("chi si muove? Es.: l'anziano va a destra di 2")?;
                let d = if has(t, &["su", "sopra", "nord", "alto", "avanti"]) {
                    "up"
                } else if has(t, &["giu", "sotto", "sud", "basso", "indietro"]) {
                    "down"
                } else if has(t, &["sinistra", "ovest"]) {
                    "left"
                } else if has(t, &["destra", "est"]) {
                    "right"
                } else {
                    return Err("in che direzione? su, giù, sinistra, destra".into());
                };
                let n = t.iter().find_map(|x| x.n()).unwrap_or(1).clamp(1, 99);
                self.line(if n > 1 { format!("move {who} {d} {n}") } else { format!("move {who} {d}") });
            }
        }
        Ok(())
    }

    fn join(&mut self, t: &[Tok], join: bool) -> Result<(), String> {
        let c = cands(&self.p.actors, |a| &a.name);
        let (ci, ..) = lookup(&c, t, 0).ok_or_else(|| format!("chi? Personaggi: {}", list_names(&c, 8)))?;
        self.line(format!("{} {}", if join { "join" } else { "leave" }, c[ci].0));
        Ok(())
    }

    fn song(&self, t: &[Tok]) -> Result<String, String> {
        let c = cands(&self.p.songs, |s| &s.name);
        if let Some((ci, ..)) = lookup(&c, t, 0) {
            return Ok(c[ci].0.clone());
        }
        let i = pos(t, &["musica", "canzone", "brano"]).unwrap_or(0);
        t[i + 1..].iter().find(|x| x.k == K::W && !x.is("in")).map(|x| slug(&x.w)).ok_or_else(|| "quale musica? Es.: suona la musica battaglia".into())
    }

    /// Id dell'oggetto di mappa nominato (png per nome o per id); se il png non ha id gliene
    /// dà uno (la mappa ritoccata va in `extra`).
    fn thing_id(&mut self, t: &[Tok]) -> Option<String> {
        if t.is_empty() {
            return None;
        }
        let all = npcs(self.p);
        let mut c: Cands = Vec::new();
        let mut at = Vec::new();
        for (mi, ti, n) in &all {
            let th = &self.p.maps[*mi].things[*ti];
            c.push((if th.id.is_empty() { slug(n) } else { th.id.clone() }, n.clone()));
            at.push((*mi, *ti));
        }
        for (mi, m) in self.p.maps.iter().enumerate() {
            for (ti, th) in m.things.iter().enumerate() {
                if !th.id.is_empty() && !matches!(th.kind, ThingKind::Npc { .. }) {
                    c.push((th.id.clone(), th.id.clone()));
                    at.push((mi, ti));
                }
            }
        }
        // Prima i png della mappa corrente.
        let (ci, ..) = lookup(&c, t, 0)?;
        let (mi, ti) = at[ci];
        let th = &self.p.maps[mi].things[ti];
        if th.id.is_empty() {
            let mut m = self.p.maps[mi].clone();
            m.things[ti].id = c[ci].0.clone();
            let mut o = String::new();
            format::write_map(&mut o, &m);
            self.extra.push(o);
        }
        Some(c[ci].0.clone())
    }
}

/// «fine del gioco», «fine della partita».
fn game_end(t: &[Tok]) -> bool {
    pos(t, &["fine", "finale"]).map(|i| t[i + 1..].iter().take(2).any(|x| x.any(&["gioco", "partita", "storia", "avventura"]))).unwrap_or(false)
        || has(t, &["vince", "vinci", "vinto", "vittoria"])
        || has(t, &["finisce", "termina"]) && has(t, &["gioco", "partita", "storia", "avventura"])
}

/// Spezza una frase ai «se» e «altrimenti» interni: «dice 'Ciao', se ha la chiave ...».
fn split_sentence(t: &[Tok]) -> Vec<&[Tok]> {
    let mut out = Vec::new();
    let mut start = 0;
    let in_if = t.first().map(|x| x.any(&["se", "altrimenti", "senno"])).unwrap_or(false);
    for i in 1..t.len() {
        let cut = (t[i].is("se") && joint(&t[i - 1]) && !in_if) || (t[i].any(&["altrimenti", "senno"]) && !in_if);
        if cut && i > start {
            out.push(&t[start..i]);
            start = i;
        }
    }
    out.push(&t[start..]);
    out
}

fn q_(s: &str) -> String {
    q(s)
}

// ------------------------------------------------------------------ comandi: interfaccia

/// Traduce frasi di comandi in righe `.hgame` (senza `event`/`end`) e voci da aggiungere prima.
pub fn commands(p: &Project, ctx: &Ctx, input: &str) -> Result<(Vec<String>, Vec<String>), String> {
    let sents = sentences(lex(input));
    let mut g = Gen::new(p, ctx);
    g.run(&sents)?;
    Ok((g.out, g.extra))
}

/// Comandi già interpretati (per anteprime e `describe`).
pub fn to_cmds(lines: &[String]) -> Result<Vec<Cmd>, String> {
    let mut src = String::from("event _\n");
    for l in lines {
        src.push_str(l);
        src.push('\n');
    }
    src.push_str("end\n");
    let p = format::parse(&src).map_err(|e| e.msg)?;
    Ok(p.events.into_iter().next().map(|e| e.cmds).unwrap_or_default())
}

/// Testo di un evento con i comandi in più (quelli che c'erano restano prima).
fn event_text(p: &Project, kw: &str, id: &str, lines: &[String]) -> String {
    let mut s = format::entry(p, kw, id).unwrap_or_else(|| format!("{kw} {id}\nend\n"));
    if s.ends_with("end\n") {
        s.truncate(s.len() - 4);
    }
    for l in lines {
        s.push_str("  ");
        s.push_str(l);
        s.push('\n');
    }
    s.push_str("end\n");
    s
}

// ------------------------------------------------------------------ progetto

/// Risultato di una frase sul progetto.
struct Piece {
    text: String,
    say: String,
}

/// Tipo di voce nominato nella frase di creazione.
fn kind_word(t: &[Tok]) -> Option<(&'static str, usize)> {
    const K: &[(&str, &[&str])] = &[
        ("troop", &["gruppo", "squadra", "orda", "branco"]),
        ("enemy", &["nemico", "nemica", "nemici", "mostro", "mostri", "boss"]),
        ("actor", &["personaggio", "eroe", "eroina", "protagonista", "compagno", "compagna", "alleato"]),
        ("class", &["classe", "mestiere", "professione"]),
        ("skill", &["abilita", "magia", "incantesimo", "tecnica", "mossa"]),
        ("map", &["mappa", "livello", "luogo"]),
        ("song", &["canzone", "musica", "brano", "melodia"]),
        ("sound", &["suono", "effetto"]),
        ("cutscene", &["cutscene", "scena", "filmato"]),
        ("event", &["evento"]),
        ("item", &["oggetto", "pozione", "arma", "armatura", "spada", "scudo", "chiave", "ascia", "elmo", "anello", "amuleto", "bastone", "arco", "erba", "cibo", "pane", "elisir", "pugnale", "mantello", "gemma", "pietra", "libro", "lettera", "mappa_tesoro"]),
    ];
    for (i, x) in t.iter().enumerate().take(4) {
        for (k, ws) in K {
            if x.any(ws) {
                // «gruppo» da solo può essere il gruppo del giocatore: serve «di nemici».
                if *k == "troop" && !t.iter().any(|y| y.any(&["nemici", "mostri", "nemico"])) {
                    continue;
                }
                return Some((k, i));
            }
        }
    }
    None
}

/// Nome dopo la parola del tipo: virgolette, «chiamato X», o parole fino a numeri e proprietà.
fn entity_name(t: &[Tok], after: usize, stop: &[&str]) -> String {
    if let Some(i) = pos(t, &["chiamato", "chiamata", "nome", "chiama"]) {
        if let Some(x) = t.get(i + 1) {
            return if x.k == K::Q { x.w.clone() } else { cap(&x.raw) };
        }
    }
    if let Some(x) = t.get(after + 1).filter(|x| x.k == K::Q) {
        return x.w.clone();
    }
    let mut v = Vec::new();
    for x in t.iter().skip(after + 1) {
        if x.k != K::W || x.any(stop) || x.any(&["che", "in", "e", "dentro", "verso", "aspetto", "classe", "tipo"]) {
            break;
        }
        v.push(x.raw.as_str());
        if v.len() == 3 {
            break;
        }
    }
    cap(&v.join(" "))
}

/// Statistiche: «80 pv», «attacco 12», «pv 80».
fn stats(t: &[Tok]) -> Vec<(&'static str, i32)> {
    const S: &[(&str, &[&str])] = &[
        ("hp", &["pv", "hp", "vita", "salute", "punti_vita"]),
        ("mp", &["pm", "mp", "mana"]),
        ("atk", &["attacco", "forza", "atk", "danno", "danni"]),
        ("def", &["difesa", "def", "armatura", "resistenza"]),
        ("mag", &["magia", "mag", "intelligenza"]),
        ("spd", &["velocita", "spd", "agilita", "rapidita"]),
        ("xp", &["esperienza", "xp", "exp"]),
        ("gold", &["oro", "monete", "soldi", "gold"]),
        ("price", &["costa", "prezzo", "costo", "vale"]),
        ("power", &["cura", "potenza", "ripristina", "ridà", "rida", "ricarica", "bonus", "potere"]),
    ];
    let mut v = Vec::new();
    for (k, ws) in S {
        if let Some(n) = num_near(t, ws) {
            v.push((*k, n));
        }
    }
    v
}

fn stat(v: &[(&str, i32)], k: &str) -> Option<i32> {
    v.iter().find(|x| x.0 == k).map(|x| x.1)
}

/// Mappa e cella di un oggetto da posare: «in villaggio 5 4», altrimenti il cursore.
fn place_at(p: &Project, ctx: &Ctx, t: &[Tok], from: usize) -> Result<(usize, u16, u16, usize), String> {
    let c = cands(&p.maps, |m| &m.name);
    let after_in = t.iter().enumerate().skip(from).find(|(_, x)| x.is("in")).map(|(i, _)| i + 1);
    let hit = after_in.and_then(|i| lookup(&c, t, i).filter(|h| h.1 == i)).or_else(|| lookup(&c, t, from));
    let (mi, end) = match hit {
        Some((ci, i, k)) => (find(&p.maps, &c[ci].0).unwrap(), i + k),
        None => match find(&p.maps, &ctx.map) {
            Some(mi) => (mi, from),
            None => return Err(format!("in quale mappa? Mappe: {}", list_names(&c, 10))),
        },
    };
    let m = &p.maps[mi];
    let ns: Vec<i32> = t[end..].iter().take(3).filter_map(|x| x.n()).collect();
    let (x, y) = if ns.len() >= 2 {
        (ns[0], ns[1])
    } else if (hit.is_none() || m.id == ctx.map) && ctx.x < m.w && ctx.y < m.h {
        (ctx.x as i32, ctx.y as i32)
    } else {
        let s = spot(p, m);
        (s.0 as i32, s.1 as i32)
    };
    if x < 0 || y < 0 || x >= m.w as i32 || y >= m.h as i32 {
        return Err(format!("{x},{y} è fuori dalla mappa «{}» ({}x{})", m.name, m.w, m.h));
    }
    Ok((mi, x as u16, y as u16, end))
}

/// Mappa con un oggetto in più (sostituisce quello sulla stessa cella).
fn map_with(p: &Project, mi: usize, th: Thing) -> String {
    let mut m = p.maps[mi].clone();
    m.things.retain(|t| t.x != th.x || t.y != th.y);
    m.things.push(th);
    let mut o = String::new();
    format::write_map(&mut o, &m);
    o
}

/// Frasi «che ...» dopo un oggetto: comandi del suo evento.
fn tail_cmds(p: &Project, ctx: &Ctx, t: &[Tok], who: &str) -> Result<(Vec<String>, Vec<String>), String> {
    let Some(i) = pos(t, &["che"]) else { return Ok((Vec::new(), Vec::new())) };
    let c = Ctx { who: who.into(), ..ctx.clone() };
    let mut g = Gen::new(p, &c);
    g.run(&[t[i + 1..].to_vec()])?;
    Ok((g.out, g.extra))
}

fn new_event(id: &str, lines: &[String], extra: &[String]) -> String {
    let mut s: String = extra.concat();
    s.push_str(&format!("event {id}\n"));
    for l in lines {
        s.push_str("  ");
        s.push_str(l);
        s.push('\n');
    }
    s.push_str("end\n");
    s
}

/// Prova a leggere la frase come modifica del progetto. `None` = è un comando di evento.
fn project(p: &Project, ctx: &Ctx, t: &[Tok]) -> Result<Option<Piece>, String> {
    let Some(f) = t.first() else { return Ok(None) };
    let w0 = f.w.as_str();
    // Impostazioni del gioco.
    if has(t, &["stile", "grafica"]) && !has(t, &["quando"]) {
        return style(t).map(Some);
    }
    if has(t, &["gioco", "partita", "avventura"]) && has(t, &["inizia", "comincia", "parte", "partenza", "inizio"]) && !has(t, MONEY) && !has(t, &["quando"]) {
        let (mi, x, y, _) = place_at(p, ctx, t, 0)?;
        let m = &p.maps[mi];
        return Ok(Some(Piece { text: format!("game start={}:{x},{y}\n", m.id), say: format!("Il gioco inizia in «{}» ({x}, {y})", m.name) }));
    }
    if has(t, &["gioco", "titolo"]) && has(t, &["chiama", "titolo", "intitola"]) {
        let name = first_q(t).unwrap_or_else(|| {
            let i = pos(t, &["chiama", "titolo", "intitola"]).unwrap();
            cap(&raws(&t[i + 1..]))
        });
        if name.is_empty() {
            return Err("come si chiama il gioco? Es.: il gioco si chiama 'La torre'".into());
        }
        return Ok(Some(Piece { text: format!("game {}\n", q(&name)), say: format!("Titolo: «{name}»") }));
    }
    if has(t, &["battaglie", "battaglia", "combattimento", "combattimenti"]) && has(t, &["turni", "atb", "tempo", "attivo"]) {
        let b = if has(t, &["turni"]) { "turni" } else { "atb" };
        return Ok(Some(Piece { text: format!("game battle={b}\n"), say: format!("Battaglie: {}", if b == "turni" { "a turni" } else { "a tempo attivo" }) }));
    }
    if has(t, &["gioco", "parte", "inizia", "comincia", "partenza", "iniziali"]) && has(t, MONEY) && !has(t, &["se", "quando"]) {
        let g = num_near(t, MONEY).or_else(|| t.iter().find_map(|x| x.n())).ok_or("quante monete?")?.max(0);
        return Ok(Some(Piece { text: format!("game gold={g}\n"), say: format!("Si parte con {g} monete") }));
    }
    if has(t, &["gruppo", "squadra"]) && has(t, &["iniziale", "inizio", "partenza"]) {
        let c = cands(&p.actors, |a| &a.name);
        let mut ids = Vec::new();
        let mut from = 0;
        while let Some((ci, i, k)) = lookup(&c, t, from) {
            if !ids.contains(&c[ci].0) {
                ids.push(c[ci].0.clone());
            }
            from = i + k;
        }
        if ids.is_empty() {
            return Err(format!("chi c'è nel gruppo? Personaggi: {}", list_names(&c, 8)));
        }
        return Ok(Some(Piece { text: format!("game party={}\n", ids.join(",")), say: format!("Gruppo iniziale: {}", ids.join(", ")) }));
    }
    // «quando entro nella grotta ...», «quando parlo con l'anziano ...», «all'inizio del gioco ...».
    if w0 == "quando" || w0 == "entrando" || (w0 == "in" && t.get(1).map(|x| x.any(&["inizio"])) == Some(true)) {
        return when(p, ctx, t).map(Some);
    }
    let creating = t.iter().take(2).any(|x| x.any(&["crea", "creare", "nuovo", "nuova", "aggiungi", "aggiunge", "inventa", "fai", "fammi", "voglio", "modifica", "cambia"]));
    let placing = t.iter().take(2).any(|x| x.any(&["metti", "mettere", "posiziona", "piazza", "colloca", "aggiungi", "disegna"]));
    if placing {
        if let Some(r) = place(p, ctx, t)? {
            return Ok(Some(r));
        }
    }
    if creating {
        if let Some((k, at)) = kind_word(t) {
            // «aggiungi una pozione» senza proprietà è un comando (dai), non un oggetto nuovo.
            let props = has(t, &["che", "costa", "prezzo", "cura", "potenza", "chiamato", "chiamata", "nome", "tipo"]) || t.iter().take(2).any(|x| !x.any(&["aggiungi", "aggiunge"]));
            if k != "item" || props {
                return create(p, ctx, t, k, at).map(Some);
            }
        }
    }
    // «nel villaggio suona la musica festa», «la musica del villaggio è festa».
    if has(t, &["musica", "canzone"]) && !has(t, &["ferma", "stop", "silenzio", "se"]) {
        let c = cands(&p.maps, |m| &m.name);
        if let Some(ip) = pos(t, &["in"]).filter(|&i| i < pos(t, &["musica", "canzone"]).unwrap_or(0)).or_else(|| pos(t, &["musica", "canzone"])) {
            if let Some((ci, i, _)) = lookup(&c, t, ip) {
                let mi = find(&p.maps, &c[ci].0).unwrap();
                let rest: Vec<Tok> = t.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, x)| x.clone()).collect();
                let g = Gen::new(p, ctx);
                if let Ok(song) = g.song(&rest) {
                    let mut m = p.maps[mi].clone();
                    m.music = song.clone();
                    let mut o = String::new();
                    format::write_map(&mut o, &m);
                    return Ok(Some(Piece { text: o, say: format!("Musica di «{}»: {song}", m.name) }));
                }
            }
        }
    }
    // «nella foresta ci sono i lupi», «niente mostri nella grotta».
    if has(t, &["incontri", "compaiono", "appaiono", "ci", "sono", "girano", "mostri", "nemici"]) && pos(t, &["in"]).is_some() && !has(t, &["se", "quando"]) {
        let c = cands(&p.maps, |m| &m.name);
        if let Some((ci, i, k)) = lookup(&c, t, pos(t, &["in"]).unwrap()) {
            let mut m = p.maps[find(&p.maps, &c[ci].0).unwrap()].clone();
            if has(t, &["niente", "nessun", "nessuno", "senza", "zero"]) {
                m.rate = 0;
                m.troop.clear();
            } else {
                let rest: Vec<Tok> = t.iter().enumerate().filter(|(j, _)| *j < i || *j >= i + k).map(|(_, x)| x.clone()).collect();
                let tc = cands(&p.troops, |t| &t.id);
                let ec = cands(&p.enemies, |e| &e.name);
                let tid = match lookup(&tc, &rest, 0) {
                    Some((ti, ..)) => tc[ti].0.clone(),
                    None => {
                        let (ei, ..) = lookup(&ec, &rest, 0).ok_or_else(|| format!("quali nemici? Gruppi: {}", list_names(&tc, 8)))?;
                        let eid = ec[ei].0.clone();
                        p.troops.iter().find(|tr| tr.enemies.iter().all(|x| *x == eid)).map(|tr| tr.id.clone()).ok_or_else(|| format!("crea prima un gruppo con {eid}: crea un gruppo di nemici con 2 {eid}"))?
                    }
                };
                m.troop = tid;
                m.rate = rest.iter().find_map(|x| x.n()).map(|n| n.clamp(1, 255) as u8).unwrap_or(if m.rate == 0 { 12 } else { m.rate });
            }
            let mut o = String::new();
            format::write_map(&mut o, &m);
            let say = if m.rate == 0 { format!("Niente incontri in «{}»", m.name) } else { format!("Incontri in «{}»: {} (probabilità {})", m.name, m.troop, m.rate) };
            return Ok(Some(Piece { text: o, say }));
        }
    }
    Ok(None)
}

fn style(t: &[Tok]) -> Result<Piece, String> {
    let n = t.iter().find_map(|x| x.n());
    let s = if has(t, &["vettoriale", "moderno", "moderna", "liscio", "normale", "hd"]) {
        "vettoriale"
    } else if has(t, &["crpg", "pc", "isometrico", "isometrica", "novanta", "computer"]) || n == Some(90) {
        "crpg"
    } else if has(t, &["portatile", "tascabile", "monocromo", "monocromatico", "verde", "verdi"]) {
        if n == Some(32) {
            "gba"
        } else if has(t, &["colori", "colore", "pastello"]) {
            "gbc"
        } else {
            "gb"
        }
    } else if n == Some(8) {
        "8bit"
    } else if n == Some(16) {
        "16bit"
    } else if n == Some(32) || has(t, &["poligoni", "poligonale"]) {
        "32bit"
    } else {
        return Err("quale stile? vettoriale, 8 bit, 16 bit, 32 bit, portatile, portatile a colori, portatile 32 bit, crpg".into());
    };
    Ok(Piece { text: format!("game style={s}\n"), say: format!("Stile del gioco: {s}") })
}

/// «quando ...»: aggiunge comandi a un evento esistente o nuovo e lo collega.
fn when(p: &Project, ctx: &Ctx, t: &[Tok]) -> Result<Piece, String> {
    // Inizio del gioco: cutscene iniziale.
    if has(t, &["inizio", "inizia", "comincia"]) && has(t, &["gioco", "partita", "avventura"]) {
        let end = pos(t, &["gioco", "partita", "avventura"]).unwrap() + 1;
        let (lines, extra) = run_lines(p, ctx, &t[end..])?;
        let (id, link) = if p.game.intro.is_empty() { (fresh(p, "cutscene", "intro"), true) } else { (p.game.intro.clone(), false) };
        let mut s = extra.concat();
        s.push_str(&event_text(p, "cutscene", &id, &lines));
        if link {
            s.push_str(&format!("game intro={id}\n"));
        }
        return Ok(Piece { text: s, say: format!("All'inizio del gioco (cutscene «{id}»):{}", listed(&lines)) });
    }
    // Entrata in una mappa.
    if has(t, &["entro", "entra", "entri", "entrando", "arriva", "arrivo", "arrivi", "arriviamo", "entriamo", "giunge"]) {
        let c = cands(&p.maps, |m| &m.name);
        let (ci, i, k) = lookup(&c, t, 1).ok_or_else(|| format!("in quale mappa? Mappe: {}", list_names(&c, 10)))?;
        let mut m = p.maps[find(&p.maps, &c[ci].0).unwrap()].clone();
        let (lines, extra) = run_lines(p, ctx, &t[i + k..])?;
        let mut s = extra.concat();
        let id = if m.on_enter.is_empty() { fresh(p, "event", &format!("entra_{}", m.id)) } else { m.on_enter.clone() };
        s.push_str(&event_text(p, "event", &id, &lines));
        if m.on_enter.is_empty() {
            m.on_enter = id.clone();
            format::write_map(&mut s, &m);
        }
        return Ok(Piece { text: s, say: format!("Entrando in «{}» (evento «{id}»):{}", m.name, listed(&lines)) });
    }
    // Parlando con un png.
    if has(t, &["parlo", "parla", "parli", "parliamo", "parlando", "tocco", "esamino", "guardo", "leggo", "apro"]) {
        let all = npcs(p);
        let c: Cands = all.iter().map(|(_, _, n)| (slug(n), n.clone())).collect();
        let (ci, i, k) = lookup(&c, t, 1).ok_or_else(|| format!("con chi? Png: {}", list_names(&c, 10)))?;
        let (mi, ti, ref name) = all[ci];
        let mut m = p.maps[mi].clone();
        let ctx2 = Ctx { who: name.clone(), ..ctx.clone() };
        let (lines, extra) = run_lines(p, &ctx2, &t[i + k..])?;
        let mut s = extra.concat();
        let ThingKind::Npc { event, .. } = &mut m.things[ti].kind else { unreachable!() };
        let id = if event.is_empty() { fresh(p, "event", name) } else { event.clone() };
        s.push_str(&event_text(p, "event", &id, &lines));
        if event.is_empty() {
            *event = id.clone();
            format::write_map(&mut s, &m);
        }
        return Ok(Piece { text: s, say: format!("Parlando con {name} (evento «{id}»):{}", listed(&lines)) });
    }
    // Calpestando una cella: zona invisibile.
    if has(t, &["passo", "passa", "calpesto", "calpesta", "cammino", "cammina", "pesto"]) {
        let (mi, x, y, end) = place_at(p, ctx, t, 1)?;
        let (lines, extra) = run_lines(p, ctx, &t[(end + 2).min(t.len())..])?;
        let id = fresh(p, "event", &format!("zona_{}", p.maps[mi].id));
        let mut s = new_event(&id, &lines, &extra);
        s.push_str(&map_with(p, mi, Thing::new(x, y, ThingKind::Trigger { event: id.clone() })));
        return Ok(Piece { text: s, say: format!("Zona in «{}» {x},{y} (evento «{id}»):{}", p.maps[mi].name, listed(&lines)) });
    }
    Err("non capisco «quando ...». Prova: quando entro nella grotta trema lo schermo · quando parlo con l'anziano dice 'Ciao' · quando passo in villaggio 3 4 dai una pozione".into())
}

/// Comandi descritti, uno per riga (per i riassunti).
fn listed(lines: &[String]) -> String {
    let mut s = String::new();
    for d in describe_script(&to_cmds(lines).unwrap_or_default()).iter().take(8) {
        s.push_str("\n  ");
        s.push_str(d);
    }
    s
}

fn run_lines(p: &Project, ctx: &Ctx, t: &[Tok]) -> Result<(Vec<String>, Vec<String>), String> {
    let mut g = Gen::new(p, ctx);
    g.run(&[t.to_vec()])?;
    if g.out.is_empty() {
        return Err("cosa deve succedere? Es.: ... trema lo schermo".into());
    }
    Ok((g.out, g.extra))
}

/// «metti un png/una porta/un forziere/un cartello/una zona ...».
fn place(p: &Project, ctx: &Ctx, t: &[Tok]) -> Result<Option<Piece>, String> {
    const NPC: &[&str] = &[
        "png", "npc", "abitante", "persona", "personaggio", "mercante", "guardia", "anziano", "anziana", "vecchio", "vecchia", "bambino", "bambina", "contadino", "contadina",
        "marinaio", "pescatore", "re", "regina", "mago", "maga", "gatto", "oste", "soldato", "nonno", "nonna", "ragazzo", "ragazza", "uomo", "donna", "saggio", "prete",
        "venditore", "negoziante", "cavaliere", "principessa", "principe", "strega",
    ];
    let lim = t.len().min(4);
    let head = &t[..lim];
    if let Some(k) = pos(head, &["porta", "passaggio", "uscita", "ingresso", "scala", "scale"]) {
        let v = pos(&t[k + 1..], &["verso", "porta", "conduce", "va", "collegata", "fino"]).map(|i| i + k + 1).or_else(|| t.iter().rposition(|x| x.is("in")).filter(|&i| i > k + 1));
        let Some(v) = v else { return Err("dove porta la porta? Es.: metti una porta in villaggio 10 2 verso casa 3 6".into()) };
        let (mi, x, y, _) = place_at(p, ctx, &t[..v], k + 1)?;
        let c = cands(&p.maps, |m| &m.name);
        let (ci, i, n) = lookup(&c, t, v + 1).ok_or_else(|| format!("verso quale mappa? Mappe: {}", list_names(&c, 10)))?;
        let to = &p.maps[find(&p.maps, &c[ci].0).unwrap()];
        let ns: Vec<i32> = t[i + n..].iter().filter_map(|x| x.n()).collect();
        let (tx, ty) = if ns.len() >= 2 { (ns[0].max(0) as u16, ns[1].max(0) as u16) } else { spot(p, to) };
        let th = Thing::new(x, y, ThingKind::Door { to: Loc { map: to.id.clone(), x: tx, y: ty } });
        return Ok(Some(Piece { text: map_with(p, mi, th), say: format!("Porta in «{}» {x},{y} verso «{}» {tx},{ty}", p.maps[mi].name, to.name) }));
    }
    if let Some(k) = pos(head, &["forziere", "baule", "cassa", "scrigno", "tesoro"]) {
        let ctx0 = Ctx::default();
        let mut g = Gen::new(p, &ctx0);
        let (id, ii, _) = g.item_at(t, k + 1).ok_or_else(|| {
            let c = cands(&p.items, |i| &i.name);
            format!("cosa c'è nel forziere? Oggetti: {}", list_names(&c, 10))
        })?;
        let n = (ii > 0).then(|| t[ii - 1].n()).flatten().unwrap_or(1).clamp(1, 999) as u16;
        let rest: Vec<Tok> = t.iter().enumerate().filter(|(j, _)| *j < ii.saturating_sub(1) || *j > ii).map(|(_, x)| x.clone()).collect();
        let (mi, x, y, _) = place_at(p, ctx, &rest, k + 1)?;
        let mut s = g.extra.concat();
        s.push_str(&map_with(p, mi, Thing::new(x, y, ThingKind::Chest { item: id.clone(), n })));
        return Ok(Some(Piece { text: s, say: format!("Forziere in «{}» {x},{y} con {n} {id}", p.maps[mi].name) }));
    }
    let sign = pos(head, &["cartello", "insegna", "targa", "lapide", "statua", "libro"]);
    let zone = pos(head, &["zona", "trappola", "trigger", "sensore"]);
    if let Some(k) = sign.or(zone) {
        let ci = pos(t, &["che"]).unwrap_or(t.len());
        let (mi, x, y, _) = place_at(p, ctx, &t[..ci], k + 1)?;
        let (mut lines, extra) = tail_cmds(p, ctx, t, "")?;
        if lines.is_empty() {
            if let Some(q) = first_q(t) {
                lines.push(format!("say \"\" {}", format::q(&q)));
            } else {
                return Err("cosa succede? Es.: metti un cartello in villaggio 3 3 che dice 'Pozzo'".into());
            }
        }
        let base = if sign.is_some() { "cartello" } else { "zona" };
        let id = fresh(p, "event", &format!("{base}_{}", p.maps[mi].id));
        let mut s = new_event(&id, &lines, &extra);
        let kind = if sign.is_some() { ThingKind::Sign { event: id.clone() } } else { ThingKind::Trigger { event: id.clone() } };
        s.push_str(&map_with(p, mi, Thing::new(x, y, kind)));
        return Ok(Some(Piece { text: s, say: format!("{} in «{}» {x},{y} (evento «{id}»):{}", cap(base), p.maps[mi].name, listed(&lines)) }));
    }
    if let Some(k) = pos(head, NPC) {
        let generic = t[k].any(&["png", "npc", "abitante", "persona", "personaggio"]);
        let ci = pos(t, &["che"]).unwrap_or(t.len());
        let mut name = entity_name(&t[..ci], k, &[]);
        // Il nome non deve mangiarsi la mappa.
        if p.maps.iter().any(|m| m.id == slug(&name) || fold(&m.name) == fold(&name)) {
            name.clear();
        }
        if name.is_empty() {
            name = if generic { "Abitante".into() } else { cap(&t[k].raw) };
        }
        let look = pos(t, &["aspetto"]).and_then(|i| t.get(i + 1)).and_then(|x| look_for(p, &x.w)).or_else(|| look_for(p, &t[k].w)).or_else(|| look_for(p, &name)).unwrap_or_else(|| "contadino".into());
        let (mi, x, y, _) = place_at(p, ctx, &t[..ci], k + 1)?;
        let (lines, extra) = tail_cmds(p, ctx, t, &name)?;
        let lines = if lines.is_empty() { vec![format!("say {} {}", q(&name), q("Ciao!"))] } else { lines };
        let id = fresh(p, "event", &name);
        let mut s = new_event(&id, &lines, &extra);
        s.push_str(&map_with(p, mi, Thing::new(x, y, ThingKind::Npc { look: look.clone(), name: name.clone(), event: id.clone() })));
        return Ok(Some(Piece { text: s, say: format!("{name} ({look}) in «{}» {x},{y} (evento «{id}»):{}", p.maps[mi].name, listed(&lines)) }));
    }
    Ok(None)
}

/// «crea un nemico ...», «aggiungi una pozione che cura 30», «nuova mappa ...».
fn create(p: &Project, ctx: &Ctx, t: &[Tok], kind: &str, at: usize) -> Result<Piece, String> {
    let st = stats(t);
    let stop: &[&str] = &["pv", "hp", "pm", "mp", "attacco", "difesa", "velocita", "magia", "esperienza", "costa", "cura", "prezzo", "potenza", "vita", "per", "x", "con"];
    // Il nome: dopo la parola del tipo; per gli oggetti la parola stessa (pozione, spada).
    let named = entity_name(t, at, stop);
    let modify = t.iter().take(2).any(|x| x.any(&["modifica", "cambia"]));
    let mut o = String::new();
    match kind {
        "enemy" => {
            let c = cands(&p.enemies, |e| &e.name);
            let old = if modify { lookup(&c, t, at + 1).and_then(|(ci, ..)| p.enemy(&c[ci].0).cloned()) } else { None };
            let name = if named.is_empty() { old.as_ref().map(|e| e.name.clone()).unwrap_or_default() } else { named };
            if name.is_empty() {
                return Err("come si chiama il nemico? Es.: crea un nemico drago con 80 pv e attacco 12".into());
            }
            let mut e = old.clone().unwrap_or(Enemy { id: fresh(p, "enemy", &name), name: name.clone(), hp: 20, atk: 6, def: 2, mag: 0, spd: 3, xp: 5, gold: 4, ..Default::default() });
            let mut look = pos(t, &["aspetto"]).and_then(|i| t.get(i + 1)).and_then(|x| look_for(p, &x.w));
            if look.is_none() && old.is_none() {
                look = name.split(' ').find_map(|w| look_for(p, w));
            }
            if let Some(l) = look {
                e.look = l;
            } else if e.look.is_empty() {
                e.look = "slime".into();
            }
            for (k, v) in &st {
                let v = (*v).max(0);
                match *k {
                    "hp" => e.hp = v.max(1),
                    "atk" => e.atk = v,
                    "def" => e.def = v,
                    "mag" => e.mag = v,
                    "spd" => e.spd = v,
                    "xp" => e.xp = v as u32,
                    "gold" => e.gold = v as u32,
                    _ => {}
                }
            }
            if old.is_none() && stat(&st, "xp").is_none() {
                e.xp = (e.hp / 3 + e.atk).max(1) as u32;
            }
            if let Some(i) = pos(t, &["lascia", "rilascia", "droppa"]) {
                let mut g = Gen::new(p, ctx);
                if let Some((id, ..)) = g.item_at(t, i + 1) {
                    o.push_str(&g.extra.concat());
                    e.drop = id;
                }
            }
            format::write_enemy(&mut o, &e);
            Ok(Piece { text: o, say: format!("{} il nemico «{}» ({}): {} PV, attacco {}", if old.is_some() { "Modificato" } else { "Nuovo" }, e.name, e.id, e.hp, e.atk) })
        }
        "item" => {
            let c = cands(&p.items, |i| &i.name);
            let old = if modify { lookup(&c, t, at).and_then(|(ci, ..)| p.item(&c[ci].0).cloned()) } else { None };
            let name = if !named.is_empty() && t[at].is("oggetto") {
                named
            } else if t[at].is("oggetto") {
                String::new()
            } else {
                let extra = entity_name(t, at, stop);
                let base = cap(&t[at].raw);
                if extra.is_empty() { base } else { format!("{base} {}", fold(&extra)) }
            };
            let name = if name.is_empty() { old.as_ref().map(|i| i.name.clone()).unwrap_or_default() } else { name };
            if name.is_empty() {
                return Err("come si chiama l'oggetto? Es.: aggiungi una pozione che cura 30 e costa 15".into());
            }
            let mut it = old.clone().unwrap_or(Item { id: fresh(p, "item", &name), name: name.clone(), ..Default::default() });
            let w = fold(&name);
            if old.is_none() {
                it.kind = if has(t, &["chiave"]) || w.contains("chiave") || has(t, &["importante", "trama"]) {
                    ItemKind::Key
                } else if has(t, &["rianima", "resuscita", "rialza", "fenice"]) {
                    ItemKind::Revive
                } else if has(t, &["pm", "mana", "ricarica", "etere"]) {
                    ItemKind::Mana
                } else if has(t, &["arma", "spada", "ascia", "pugnale", "bastone", "arco", "lancia", "martello"]) {
                    ItemKind::Weapon
                } else if has(t, &["armatura", "scudo", "elmo", "corazza", "mantello", "difesa", "cotta"]) {
                    ItemKind::Armor
                } else {
                    ItemKind::Heal
                };
            }
            if let Some(n) = stat(&st, "power").or_else(|| stat(&st, "atk")).or_else(|| stat(&st, "def")).or_else(|| stat(&st, "hp")).or_else(|| stat(&st, "mp")) {
                it.power = n.max(0);
            } else if old.is_none() {
                it.power = match it.kind {
                    ItemKind::Heal => 30,
                    ItemKind::Mana => 15,
                    ItemKind::Revive => 50,
                    ItemKind::Weapon => 5,
                    ItemKind::Armor => 4,
                    ItemKind::Key | ItemKind::Cure => 0,
                    ItemKind::Catch => 10,
                };
            }
            if let Some(n) = stat(&st, "price").or_else(|| stat(&st, "gold")) {
                it.price = n.max(0) as u32;
            } else if old.is_none() && it.kind != ItemKind::Key {
                it.price = (it.power as u32 * 2).max(5);
            }
            if let Some(d) = first_q(t).filter(|d| *d != it.name) {
                it.desc = d;
            } else if old.is_none() {
                it.desc = match it.kind {
                    ItemKind::Heal => format!("Cura {} PV.", it.power),
                    ItemKind::Mana => format!("Ridà {} PM.", it.power),
                    ItemKind::Revive => "Rialza un alleato a terra.".into(),
                    ItemKind::Weapon => format!("+{} attacco.", it.power),
                    ItemKind::Armor => format!("+{} difesa.", it.power),
                    ItemKind::Key => "Un oggetto importante.".into(),
                    ItemKind::Catch => "Cattura una creatura selvatica.".into(),
                    ItemKind::Cure => "Cura gli stati alterati.".into(),
                };
            }
            format::write_item(&mut o, &it);
            Ok(Piece { text: o, say: format!("{} l'oggetto «{}» ({}): {}", if old.is_some() { "Modificato" } else { "Nuovo" }, it.name, it.id, it.desc) })
        }
        "actor" => {
            // «Marco guerriero»: la classe non fa parte del nome.
            let named = {
                let cls: Vec<String> = p.classes.iter().flat_map(|c| name_words(&c.id).into_iter().chain(name_words(&c.name))).collect();
                let ws: Vec<&str> = named.split(' ').take_while(|w| !cls.iter().any(|c| *c == stem(&fold(w)))).collect();
                if ws.is_empty() { named.clone() } else { ws.join(" ") }
            };
            if named.is_empty() {
                return Err("come si chiama il personaggio? Es.: crea un personaggio Marco guerriero".into());
            }
            let cc = cands(&p.classes, |c| &c.name);
            let class = lookup(&cc, t, at + 1).map(|(ci, ..)| cc[ci].0.clone()).or_else(|| p.classes.first().map(|c| c.id.clone())).unwrap_or_default();
            let look = pos(t, &["aspetto"]).and_then(|i| t.get(i + 1)).and_then(|x| look_for(p, &x.w)).or_else(|| look_for(p, &class)).unwrap_or_else(|| "eroe".into());
            let a = Actor { id: fresh(p, "actor", &named), name: named.clone(), class: class.clone(), look, level: 1, notes: first_q(t).map(|b| vec![("bio".to_string(), b)]).unwrap_or_default() };
            format::write_actor(&mut o, &a);
            if has(t, &["gruppo", "squadra"]) {
                let mut party = p.game.party.clone();
                party.push(a.id.clone());
                o.push_str(&format!("game party={}\n", party.join(",")));
            }
            Ok(Piece { text: o, say: format!("Nuovo personaggio «{}» ({}), classe {class}", a.name, a.id) })
        }
        "class" => {
            if named.is_empty() {
                return Err("come si chiama la classe? Es.: crea una classe cavaliere con 40 pv e attacco 9".into());
            }
            let mut c = Class { id: fresh(p, "class", &named), name: named.clone(), hp: 26, mp: 8, atk: 6, def: 4, mag: 3, spd: 4, skills: Vec::new() };
            for (k, v) in &st {
                match *k {
                    "hp" => c.hp = (*v).max(1),
                    "mp" => c.mp = *v,
                    "atk" => c.atk = *v,
                    "def" => c.def = *v,
                    "mag" => c.mag = *v,
                    "spd" => c.spd = *v,
                    _ => {}
                }
            }
            let sc = cands(&p.skills, |s| &s.name);
            let mut from = at + 1;
            while let Some((si, i, k)) = lookup(&sc, t, from) {
                if !c.skills.contains(&sc[si].0) {
                    c.skills.push(sc[si].0.clone());
                }
                from = i + k;
            }
            format::write_class(&mut o, &c);
            Ok(Piece { text: o, say: format!("Nuova classe «{}» ({}): {} PV", c.name, c.id, c.hp) })
        }
        "skill" => {
            if named.is_empty() {
                return Err("come si chiama l'abilità? Es.: crea un'abilità fulmine che costa 6 pm e fa 20 danni".into());
            }
            let kind = if has(t, &["cura", "guarisce", "curare"]) {
                "heal"
            } else if has(t, &["magia", "magica", "magico", "magici", "incantesimo", "fuoco", "fulmine", "ghiaccio", "gelo", "tuono"]) || t[at].any(&["magia", "incantesimo"]) {
                "magic"
            } else {
                "physical"
            };
            let mp = num_near(t, &["pm", "mp", "mana"]).unwrap_or(4).max(0);
            let power = num_near(t, &["danni", "danno", "potenza", "cura", "forza"]).unwrap_or(16).max(0);
            let all = has(t, &["tutti", "gruppo", "tutto", "area"]);
            let s = Skill {
                id: fresh(p, "skill", &named),
                name: named.clone(),
                kind: match kind {
                    "heal" => SkillKind::Heal,
                    "magic" => SkillKind::Magic,
                    _ => SkillKind::Physical,
                },
                mp,
                power,
                all,
                ..Default::default()
            };
            format::write_skill(&mut o, &s);
            Ok(Piece { text: o, say: format!("Nuova abilità «{}» ({}): {kind}, {mp} PM, potenza {power}", s.name, s.id) })
        }
        "troop" => {
            let ec = cands(&p.enemies, |e| &e.name);
            let mut list = Vec::new();
            let mut from = at + 1;
            while let Some((ei, i, k)) = lookup(&ec, t, from) {
                let n = (i > 0).then(|| t[i - 1].n()).flatten().unwrap_or(1).clamp(1, 8);
                for _ in 0..n {
                    list.push(ec[ei].0.clone());
                }
                from = i + k;
            }
            if list.is_empty() {
                return Err(format!("quali nemici? Es.: crea un gruppo di nemici con 2 slime e un lupo. Nemici: {}", list_names(&ec, 8)));
            }
            list.truncate(8);
            let name = first_q(t).unwrap_or_default();
            let id = fresh(p, "troop", if name.is_empty() { &list[0] } else { &name });
            let flee = !has(t, &["boss", "obbligatorio", "fuggire", "scappare"]) || has(t, &["puo"]);
            o.push_str(&format!("troop {id} {}{}\n", list.join(" "), if flee { "" } else { " flee=no" }));
            Ok(Piece { text: o, say: format!("Nuovo gruppo «{id}»: {}", list.join(", ")) })
        }
        "map" => {
            let tpl = presets::MAPS.iter().map(|(n, _)| *n).find(|n| t.iter().any(|x| stem(&x.w) == stem(n)));
            let name = if named.is_empty() { tpl.map(cap).unwrap_or_else(|| "Mappa".into()) } else { named };
            let id = fresh(p, "map", &name);
            let ns: Vec<i32> = t.iter().filter_map(|x| x.n()).collect();
            let size = (ns.len() >= 2).then(|| (ns[0].clamp(4, 256) as u16, ns[1].clamp(4, 256) as u16));
            let mut m = match tpl.and_then(|n| presets::map_template(n, &id)).and_then(|s| format::parse(&s).ok()).and_then(|mut q| q.maps.pop()) {
                Some(m) => m,
                None => Map::new(&id, 20, 15, b'.'),
            };
            m.name = name.clone();
            if let Some((w, h)) = size {
                let fill = if m.tile(1, 1).map(|c| c == b'g' || c == b'=' || c == b'w').unwrap_or(false) { m.tile(1, 1).unwrap() } else { b'.' };
                m.resize(w, h, fill);
            }
            let kc = [("mondo", MapKind::Mondo), ("regione", MapKind::Regione), ("citta", MapKind::Citta), ("villaggio", MapKind::Citta), ("dungeon", MapKind::Dungeon), ("sotterraneo", MapKind::Dungeon), ("edificio", MapKind::Edificio), ("casa", MapKind::Edificio), ("stanza", MapKind::Stanza)];
            if let Some((_, k)) = kc.iter().find(|(w, _)| has(t, &[w])) {
                if tpl.is_none() {
                    m.kind = *k;
                }
            }
            if let Some(i) = pos(t, &["dentro", "parte", "sotto"]) {
                let c = cands(&p.maps, |m| &m.name);
                if let Some((ci, ..)) = lookup(&c, t, i + 1) {
                    m.parent = c[ci].0.clone();
                }
            } else if let Some(cur) = p.map(&ctx.map) {
                if m.parent.is_empty() && cur.id != m.id {
                    m.parent = cur.parent.clone();
                }
            }
            format::write_map(&mut o, &m);
            Ok(Piece { text: o, say: format!("Nuova mappa «{}» ({}) {}x{}", m.name, m.id, m.w, m.h) })
        }
        "song" | "sound" | "cutscene" | "event" => {
            let name = if named.is_empty() { kind.to_string() } else { named };
            match kind {
                "song" => {
                    let mood = crate::wizard::MOODS.iter().map(|m| m.0).find(|m| has(t, &[m])).unwrap_or("allegra");
                    let bpm = t.iter().find_map(|x| x.n()).unwrap_or(0);
                    let id = fresh(p, "song", &name);
                    o = crate::wizard::song_text(&id, &name, mood, bpm);
                    Ok(Piece { text: o, say: format!("Nuova canzone «{name}» ({id}), {mood}") })
                }
                "sound" => {
                    let kind = crate::wizard::SOUNDS.iter().map(|s| s.0).find(|s| has(t, &[s])).unwrap_or("colpo");
                    let id = fresh(p, "sound", &name);
                    o = crate::wizard::sound_text(&id, kind, 10);
                    Ok(Piece { text: o, say: format!("Nuovo suono «{id}» ({kind})") })
                }
                _ => {
                    let kw = if kind == "cutscene" { "cutscene" } else { "event" };
                    let id = fresh(p, kw, &name);
                    let (lines, extra) = tail_cmds(p, ctx, t, "")?;
                    o.push_str(&extra.concat());
                    o.push_str(&event_text(p, kw, &id, &lines));
                    Ok(Piece { text: o, say: format!("{} «{id}»:{}", if kw == "event" { "Nuovo evento" } else { "Nuova cutscene" }, listed(&lines)) })
                }
            }
        }
        _ => Err(suggest(&raws(t))),
    }
}

// ------------------------------------------------------------------ interfaccia

/// Traduce `input` (una o più frasi) in testo `.hgame`. I comandi senza un «dove» vanno
/// nell'evento del contesto, se c'è, o in un evento nuovo.
pub fn run(p: &Project, ctx: &Ctx, input: &str) -> Result<Done, String> {
    let sents = sentences(lex(input));
    if sents.is_empty() {
        return Err("scrivi una frase, per esempio: l'anziano dice 'Ciao'".into());
    }
    let mut w = p.clone();
    let mut done = Done::default();
    let mut pending: Vec<Vec<Tok>> = Vec::new();
    let mut ctx = ctx.clone();
    let flush = |w: &mut Project, done: &mut Done, pending: &mut Vec<Vec<Tok>>, ctx: &mut Ctx| -> Result<(), String> {
        if pending.is_empty() {
            return Ok(());
        }
        let mut g = Gen::new(w, ctx);
        g.run(pending)?;
        pending.clear();
        let (lines, extra) = (g.out, g.extra);
        if lines.is_empty() {
            return Ok(());
        }
        let (kw, id, new) = if w.event(&ctx.event).is_some() {
            ("event", ctx.event.clone(), false)
        } else if w.cutscene(&ctx.event).is_some() {
            ("cutscene", ctx.event.clone(), false)
        } else {
            ("event", fresh(w, "event", if ctx.event.is_empty() { "evento" } else { &ctx.event }), true)
        };
        let mut s = extra.concat();
        s.push_str(&event_text(w, kw, &id, &lines));
        format::merge(w, &s).map_err(|e| format!("errore interno ({}): {}", e.line, e.msg))?;
        done.text.push_str(&s);
        let cmds = to_cmds(&lines).unwrap_or_default();
        done.summary.push(if new { format!("Nuovo evento «{id}» (collegalo a un png, un cartello o una mappa):") } else { format!("Aggiunto a «{id}»:") });
        for (i, d) in describe_script(&cmds).into_iter().enumerate() {
            if i < 12 {
                done.summary.push(format!("  {d}"));
            }
        }
        ctx.event = id;
        Ok(())
    };
    for s in sents {
        // Una frase che continua un «se» aperto è sempre un comando.
        let open = !pending.is_empty();
        match if open && s.first().map(|x| x.any(&["altrimenti", "fine", "senno"])) == Some(true) { Ok(None) } else { project(&w, &ctx, &s) } {
            Ok(Some(pc)) => {
                flush(&mut w, &mut done, &mut pending, &mut ctx)?;
                format::merge(&mut w, &pc.text).map_err(|e| format!("errore interno ({}): {}", e.line, e.msg))?;
                done.text.push_str(&pc.text);
                done.summary.extend(pc.say.lines().map(String::from));
                // Le frasi di comando che seguono continuano l'evento appena toccato.
                if let Some(id) = pc.text.lines().filter_map(|l| l.strip_prefix("event ").or_else(|| l.strip_prefix("cutscene "))).next_back() {
                    ctx.event = id.trim().to_string();
                }
            }
            Ok(None) => pending.push(s),
            Err(e) => return Err(e),
        }
    }
    flush(&mut w, &mut done, &mut pending, &mut ctx)?;
    if done.text.is_empty() {
        return Err(suggest(input));
    }
    Ok(done)
}

/// Applica il testo a una copia: rifiuta se non si legge o se aggiunge errori.
pub fn apply(p: &Project, text: &str) -> Result<Project, String> {
    let mut c = p.clone();
    format::merge(&mut c, text).map_err(|e| format!("riga {}: {}", e.line, e.msg))?;
    let before: Vec<crate::check::Issue> = crate::check::check(p).into_iter().filter(|i| i.is_error()).collect();
    let new: Vec<String> = crate::check::check(&c).into_iter().filter(|i| i.is_error() && !before.contains(i)).map(|i| format!("{i}")).collect();
    if !new.is_empty() {
        return Err(format!("non lo applico, creerebbe errori: {}", new.join("; ")));
    }
    Ok(c)
}

/// Errore con la frase d'esempio più simile.
pub fn suggest(input: &str) -> String {
    let words = |s: &str| -> Vec<String> { name_words(s).into_iter().filter(|w| !w.chars().all(|c| c.is_ascii_digit())).collect() };
    let ws = words(input);
    let score = |e: &str| {
        let ew = words(e);
        let first = (!ws.is_empty() && ws.first() == ew.first()) as usize;
        (ws.iter().filter(|w| ew.contains(w)).count() + first) * 100 / (ew.len() + 4)
    };
    // A parità vince il primo esempio.
    let best = EXAMPLES.iter().rev().max_by_key(|e| score(e)).copied().unwrap_or(EXAMPLES[0]);
    let s = input.trim();
    let s: String = s.chars().take(60).collect();
    format!("Non ho capito «{s}». Prova così: «{best}»")
}

// ------------------------------------------------------------------ descrizione

/// Un comando in italiano semplice.
pub fn describe(c: &Cmd) -> String {
    let n = |k: u16, s: &str| if k > 1 { format!("{s} ×{k}") } else { s.to_string() };
    match c {
        Cmd::Say { who, text } if who.is_empty() => format!("Messaggio: «{text}»"),
        Cmd::Say { who, text } => format!("{who} dice: «{text}»"),
        Cmd::Ask { q, opts } => format!("Chiede «{q}» ({})", opts.join(" / ")),
        Cmd::If { cond, not, .. } => {
            let neg = if *not { "non " } else { "" };
            match cond {
                Cond::Sw(s) => format!("Se l'interruttore {s} {}:", if *not { "è spento" } else { "è acceso" }),
                Cond::Var(v, op, x) => {
                    let o = match op {
                        Cmp::Eq => "vale",
                        Cmp::Ne => "non vale",
                        Cmp::Lt => "è minore di",
                        Cmp::Le => "è al massimo",
                        Cmp::Gt => "è maggiore di",
                        Cmp::Ge => "è almeno",
                    };
                    format!("Se {neg}la variabile {v} {o} {x}:")
                }
                Cond::Item(i, k) => format!("Se {neg}ha {}:", n(*k, i)),
                Cond::Choice(k) => format!("Se {neg}sceglie la risposta {}:", k + 1),
                Cond::Gold(g) => format!("Se {neg}ha almeno {g} monete:"),
                Cond::Party(a) => format!("Se {a} {neg}è nel gruppo:"),
                Cond::Mon(m) => format!("Se {neg}ha la creatura {m}:"),
                Cond::Caught(k) => format!("Se {neg}ha catturato almeno {k} specie:"),
            }
        }
        Cmd::Else { .. } => "Altrimenti:".into(),
        Cmd::End => "Fine del se".into(),
        Cmd::Set { sw, on } => format!("{} l'interruttore {sw}", if *on { "Accende" } else { "Spegne" }),
        Cmd::Var { name, op, n } => match op {
            VarOp::Set => format!("La variabile {name} diventa {n}"),
            VarOp::Add => format!("Aumenta la variabile {name} di {n}"),
            VarOp::Sub => format!("Diminuisce la variabile {name} di {n}"),
        },
        Cmd::Give { item, n: k } => format!("Dà {}", n(*k, item)),
        Cmd::Take { item, n: k } => format!("Toglie {}", n(*k, item)),
        Cmd::Gold(g) if *g >= 0 => format!("Dà {g} monete"),
        Cmd::Gold(g) => format!("Toglie {} monete", -g),
        Cmd::Join(a) => format!("{a} si unisce al gruppo"),
        Cmd::Leave(a) => format!("{a} lascia il gruppo"),
        Cmd::Battle(t) => format!("Battaglia contro {t}"),
        Cmd::Warp(l) => format!("Porta il giocatore in {} ({}, {})", l.map, l.x, l.y),
        Cmd::Heal => "Cura tutto il gruppo".into(),
        Cmd::Shop(v) => format!("Apre il negozio: {}", v.join(", ")),
        Cmd::Wait(t) if *t % 60 == 0 => format!("Aspetta {} {}", t / 60, if *t == 60 { "secondo" } else { "secondi" }),
        Cmd::Wait(t) => format!("Aspetta {:.1} secondi", *t as f32 / 60.0),
        Cmd::Fade(true) => "Lo schermo torna visibile".into(),
        Cmd::Fade(false) => "Lo schermo diventa nero".into(),
        Cmd::Shake(_) => "Lo schermo trema".into(),
        Cmd::Cam { x, y } => format!("La telecamera va a {x}, {y}"),
        Cmd::View(View::Mode7) => "Vista in 3D (Mode 7)".into(),
        Cmd::View(View::Iso) => "Vista isometrica".into(),
        Cmd::View(View::Flat) => "Vista dall'alto".into(),
        Cmd::Move { who, dir, n: k } => {
            let d = match dir {
                Dir::Up => "su",
                Dir::Down => "giù",
                Dir::Left => "a sinistra",
                Dir::Right => "a destra",
            };
            format!("{who} va {d} di {k}")
        }
        Cmd::Hide(w) if w.is_empty() => "Scompare".into(),
        Cmd::Hide(w) => format!("{w} scompare"),
        Cmd::Show(w) if w.is_empty() => "Ricompare".into(),
        Cmd::Show(w) => format!("{w} compare"),
        Cmd::Play(c) => format!("Mostra la scena {c}"),
        Cmd::Win => "Fine del gioco: vittoria!".into(),
        Cmd::Lose => "Fine del gioco: sconfitta".into(),
        Cmd::Trainer(t) => format!("Sfida dell'allenatore {t}"),
        Cmd::GiveMon(m, lv) => format!("Riceve la creatura {m} al livello {lv}"),
        Cmd::Depot => "Apre il deposito delle creature".into(),
        Cmd::Sim(id) => format!("Avvia lo scenario di strategia {id}"),
        Cmd::Race(r) => format!("Corsa di kart: {r}"),
        Cmd::Music(m) if m.is_empty() => "Ferma la musica".into(),
        Cmd::Music(m) => format!("Suona la musica {m}"),
        Cmd::Sound(s) => format!("Suona l'effetto {s}"),
    }
}

/// Tutti i comandi, rientrati dentro i «se».
pub fn describe_script(cmds: &[Cmd]) -> Vec<String> {
    let mut out = Vec::with_capacity(cmds.len());
    let mut depth = 0usize;
    for c in cmds {
        if matches!(c, Cmd::Else { .. } | Cmd::End) {
            depth = depth.saturating_sub(1);
        }
        if *c != Cmd::End {
            out.push(format!("{}{}", "  ".repeat(depth), describe(c)));
        }
        if matches!(c, Cmd::If { .. } | Cmd::Else { .. }) {
            depth += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn faro() -> Project {
        format::parse(include_str!("../games/faro.hgame")).unwrap()
    }

    fn cmds(p: &Project, s: &str) -> Vec<String> {
        commands(p, &Ctx::default(), s).unwrap_or_else(|e| panic!("{s}: {e}")).0
    }

    fn one(p: &Project, s: &str) -> String {
        let v = cmds(p, s);
        assert_eq!(v.len(), 1, "{s}: {v:?}");
        v[0].clone()
    }

    #[test]
    fn lex_and_fold() {
        let t = lex("L'anziano dice 'Non c'è nessuno!' e dà tre pozioni.");
        let ws: Vec<&str> = t.iter().map(|x| x.w.as_str()).collect();
        assert_eq!(ws, ["anziano", "dice", "Non c'è nessuno!", "e", "da", "tre", "pozioni", ""]);
        assert_eq!(t[5].n(), Some(3));
        assert_eq!(slug("Città del Sole"), "citta_del_sole");
        assert_eq!(fold("PERCHÉ È così"), "perche e cosi");
    }

    #[test]
    fn event_commands() {
        let p = faro();
        assert_eq!(one(&p, "dice 'Ciao'"), "say \"\" \"Ciao\"");
        assert_eq!(one(&p, "l'anziano dice \"Il faro è spento\""), "say \"Anziano\" \"Il faro è spento\"");
        assert_eq!(one(&p, "nonno ettore dice 'Ciao'"), "say \"Nonno Ettore\" \"Ciao\"");
        assert_eq!(one(&p, "Il Pescatore dice «Buona pesca»"), "say \"Pescatore\" \"Buona pesca\"");
        assert_eq!(one(&p, "il mercante dice 'Benvenuto'"), "say \"Mercante\" \"Benvenuto\"");
        assert_eq!(one(&p, "Lia dice 'Andiamo!'"), "say \"Lia\" \"Andiamo!\"");
        assert_eq!(one(&p, "un forestiero dice 'Salve'"), "say \"Forestiero\" \"Salve\"");
        assert_eq!(one(&p, "chiede 'Vieni?' sì o no"), "ask \"Vieni?\" \"Sì\" \"No\"");
        assert_eq!(one(&p, "chiede 'Che colore?' 'Rosso' 'Blu'"), "ask \"Che colore?\" \"Rosso\" \"Blu\"");
        assert_eq!(one(&p, "dai 3 pozioni"), "give pozione 3");
        assert_eq!(one(&p, "Dai tre Pozioni"), "give pozione 3");
        assert_eq!(one(&p, "dà una pozione"), "give pozione");
        assert_eq!(one(&p, "togli la chiave"), "take runa");
        assert_eq!(one(&p, "accendi l'interruttore faro"), "set faro on");
        assert_eq!(one(&p, "spegni l'interruttore faro"), "set faro off");
        assert_eq!(one(&p, "aggiungi 50 monete"), "gold 50");
        assert_eq!(one(&p, "paga 20 monete"), "gold -20");
        assert_eq!(one(&p, "porta il giocatore al faro 3 4"), "warp faro 3 4");
        assert_eq!(one(&p, "teletrasporta il giocatore nella Grotta Azzurra 2 5"), "warp grotta 2 5");
        assert_eq!(one(&p, "cura il gruppo"), "heal");
        assert_eq!(one(&p, "combatti contro gli slime"), "battle slimes");
        assert_eq!(one(&p, "combatti contro il golem"), "battle guardiano");
        assert_eq!(one(&p, "aspetta 2 secondi"), "wait 120");
        assert_eq!(one(&p, "aspetta un attimo"), "wait 30");
        assert_eq!(one(&p, "suona la musica battaglia"), "music battaglia");
        assert_eq!(one(&p, "ferma la musica"), "music stop");
        assert_eq!(one(&p, "Teo si unisce al gruppo"), "join teo");
        assert_eq!(one(&p, "Teo lascia il gruppo"), "leave teo");
        assert_eq!(one(&p, "Teo se ne va"), "leave teo");
        assert_eq!(one(&p, "fine del gioco"), "win");
        assert_eq!(one(&p, "game over"), "lose");
        assert_eq!(one(&p, "trema lo schermo"), "shake 20");
        assert_eq!(one(&p, "lo schermo diventa nero"), "fade out");
        assert_eq!(one(&p, "apri il negozio con pozioni ed eteri"), "shop pozione etere");
        assert_eq!(one(&p, "mostra la scena finale"), "play finale");
        assert_eq!(one(&p, "aumenta la variabile punti di 2"), "var punti += 2");
        assert_eq!(one(&p, "la guardia scompare"), "hide guardia");
        assert_eq!(one(&p, "la guardia va a destra di 3"), "move guardia right 3");
        assert_eq!(one(&p, "suona il suono passo"), "sound passo");
    }

    #[test]
    fn several_and_conditions() {
        let p = faro();
        assert_eq!(cmds(&p, "dice 'Ciao'. Dai 2 pozioni\nfine del gioco"), ["say \"\" \"Ciao\"", "give pozione 2", "win"]);
        assert_eq!(cmds(&p, "l'oste dice 'Ecco' e ti dà 50 monete"), ["say \"Oste\" \"Ecco\"", "gold 50"]);
        assert_eq!(cmds(&p, "dai 50 monete e 2 pozioni"), ["gold 50", "give pozione 2"]);
        assert_eq!(
            cmds(&p, "se ha la chiave dice 'Entra' altrimenti dice 'Chiuso'"),
            ["if item runa", "say \"\" \"Entra\"", "else", "say \"\" \"Chiuso\"", "end"]
        );
        assert_eq!(cmds(&p, "Se ha la chiave dice 'Entra'. Altrimenti dice 'Chiuso'."), ["if item runa", "say \"\" \"Entra\"", "else", "say \"\" \"Chiuso\"", "end"]);
        assert_eq!(
            cmds(&p, "se ha la chiave allora\ndice 'Entra'\ndai 2 pozioni\naltrimenti\ndice 'No'\nfine\ncura il gruppo"),
            ["if item runa", "say \"\" \"Entra\"", "give pozione 2", "else", "say \"\" \"No\"", "end", "heal"]
        );
        assert_eq!(
            cmds(&p, "chiede 'Vieni?' sì o no. Se risponde sì Teo si unisce al gruppo, altrimenti dice 'Peccato'"),
            ["ask \"Vieni?\" \"Sì\" \"No\"", "if choice 0", "join teo", "else", "say \"\" \"Peccato\"", "end"]
        );
        assert_eq!(cmds(&p, "chiede 'Colore?' 'Rosso' 'Blu'. se sceglie 'Blu' dice 'Bello'"), ["ask \"Colore?\" \"Rosso\" \"Blu\"", "if choice 1", "say \"\" \"Bello\"", "end"]);
        assert_eq!(cmds(&p, "se l'interruttore faro è acceso dice 'Luce!'")[0], "if sw faro");
        assert_eq!(cmds(&p, "se l'interruttore faro è spento dice 'Buio'")[0], "if not sw faro");
        assert_eq!(cmds(&p, "se non ha la chiave dice 'Serve la chiave'")[0], "if not item runa");
        assert_eq!(cmds(&p, "se ha 50 monete paga 50 monete")[..2], ["if gold 50", "gold -50"]);
        assert_eq!(cmds(&p, "se Teo è nel gruppo dice 'Ciao Teo'")[0], "if party teo");
        assert_eq!(cmds(&p, "se ha la chiave nonno Ettore dice 'Grazie'")[..2], ["if item runa", "say \"Nonno Ettore\" \"Grazie\""]);
        assert_eq!(
            cmds(&p, "se ha la chiave dice 'A' altrimenti se ha 10 monete dice 'B' altrimenti dice 'C'"),
            ["if item runa", "say \"\" \"A\"", "else", "if gold 10", "say \"\" \"B\"", "else", "say \"\" \"C\"", "end", "end"]
        );
        // Tutto si rilegge.
        let v = cmds(&p, "se ha la chiave allora. dice 'x'. altrimenti se ha 3 pozioni allora. dice 'y'. fine. dice 'z'");
        assert!(to_cmds(&v).is_ok(), "{v:?}");
        assert_eq!(v.last().unwrap(), "say \"\" \"z\"");
    }

    #[test]
    fn errors_suggest() {
        let p = faro();
        let e = commands(&p, &Ctx::default(), "fai una capriola").unwrap_err();
        assert!(e.starts_with("Non ho capito"), "{e}");
        let e = run(&p, &Ctx::default(), "dai tre banane").unwrap_err();
        assert!(e.contains("banane") && e.contains("Pozione"), "{e}");
        let e = run(&p, &Ctx::default(), "aggiungi monete al conto").unwrap_err();
        assert!(e.contains("monete"), "{e}");
        let e = run(&p, &Ctx::default(), "porta il giocatore sulla luna").unwrap_err();
        assert!(e.contains("Mappe"), "{e}");
        assert!(suggest("metti un tizio nel villaggio").contains("metti un"));
    }

    fn ok(p: &mut Project, s: &str) -> Done {
        let d = run(p, &Ctx { map: "villaggio".into(), x: 3, y: 3, ..Default::default() }, s).unwrap_or_else(|e| panic!("{s}: {e}"));
        *p = apply(p, &d.text).unwrap_or_else(|e| panic!("{s}: {e}\n{}", d.text));
        d
    }

    #[test]
    fn project_phrases() {
        let mut p = faro();
        ok(&mut p, "crea un nemico drago con 80 pv e attacco 12");
        let e = p.enemies.iter().find(|e| e.name == "Drago").unwrap();
        assert_eq!((e.hp, e.atk, e.look.as_str()), (80, 12, "drago"));
        ok(&mut p, "aggiungi una pozione che cura 30 e costa 15");
        let it = p.items.iter().find(|i| i.id == "pozione2").unwrap();
        assert_eq!((it.power, it.price, it.kind), (30, 15, ItemKind::Heal));
        ok(&mut p, "crea una spada di cristallo con attacco 9 che costa 200");
        assert!(p.items.iter().any(|i| i.kind == ItemKind::Weapon && i.power == 9 && i.price == 200));
        ok(&mut p, "nuova mappa foresta di 30 per 20");
        let m = p.map("foresta2").unwrap();
        assert_eq!((m.w, m.h), (30, 20));
        ok(&mut p, "nuova mappa Cantina di 12 x 8 dentro casa_lia");
        assert_eq!(p.map("cantina").map(|m| (m.w, m.parent.as_str())), Some((12, "casa_lia")));
        ok(&mut p, "metti un png anziano in villaggio 5 4 che dice 'Benvenuto'");
        let v = p.map("villaggio").unwrap();
        let t = &v.things[v.thing_at(5, 4).unwrap()];
        assert!(matches!(&t.kind, ThingKind::Npc { .. }), "{t:?}");
        assert!(matches!(&t.kind, ThingKind::Npc { look, name, event } if look == "vecchio" && name == "Anziano" && p.event(event).is_some()));
        ok(&mut p, "metti un mercante in villaggio 6 4 che dice 'Guarda qui' e vende pozioni ed eteri");
        let v = p.map("villaggio").unwrap();
        let ThingKind::Npc { event, .. } = &v.things[v.thing_at(6, 4).unwrap()].kind else { panic!() };
        assert_eq!(p.event(event).unwrap().cmds[1], Cmd::Shop(vec!["pozione".into(), "etere".into()]));
        ok(&mut p, "metti una porta in villaggio 10 2 verso casa_lia 3 5");
        let v = p.map("villaggio").unwrap();
        assert!(matches!(&v.things[v.thing_at(10, 2).unwrap()].kind, ThingKind::Door { to } if to.map == "casa_lia" && to.y == 5));
        ok(&mut p, "metti un forziere con 2 pozioni in grotta 4 1");
        let g = p.map("grotta").unwrap();
        assert!(matches!(&g.things[g.thing_at(4, 1).unwrap()].kind, ThingKind::Chest { item, n: 2 } if item == "pozione"));
        ok(&mut p, "metti un cartello che dice 'Pozzo dei desideri'");
        assert!(p.map("villaggio").unwrap().thing_at(3, 3).is_some());
        ok(&mut p, "quando entro nella grotta trema lo schermo");
        let g = p.map("grotta").unwrap();
        assert_eq!(p.event(&g.on_enter).unwrap().cmds, [Cmd::Shake(20)]);
        ok(&mut p, "quando entro nella grotta aspetta un secondo");
        assert_eq!(p.event(&p.map("grotta").unwrap().on_enter).unwrap().cmds.len(), 2);
        ok(&mut p, "quando parlo con il pescatore dai una pozione");
        assert_eq!(p.event("pescatore").unwrap().cmds.last(), Some(&Cmd::Give { item: "pozione".into(), n: 1 }));
        // Le frasi dopo continuano lo stesso evento.
        let n = p.events.len();
        ok(&mut p, "quando parlo con Pino chiede 'Giochi?' sì o no. Se risponde sì dice 'Evviva' altrimenti dice 'Uffa'");
        assert_eq!(p.events.len(), n);
        assert!(matches!(p.event("pino").unwrap().cmds.last(), Some(Cmd::End)));
        ok(&mut p, "lo stile del gioco è 16 bit");
        assert_eq!(p.game.style, Style::Bit16);
        ok(&mut p, "usa la grafica portatile a colori");
        assert_eq!(p.game.style, Style::Gbc);
        ok(&mut p, "il gioco inizia nel villaggio 5 5");
        assert_eq!(p.game.start, Loc { map: "villaggio".into(), x: 5, y: 5 });
        ok(&mut p, "il gioco si chiama 'La lanterna'");
        assert_eq!(p.game.title, "La lanterna");
        ok(&mut p, "crea un personaggio Marco guerriero nel gruppo");
        assert!(p.actor("marco").is_some() && p.game.party.contains(&"marco".to_string()));
        ok(&mut p, "crea un gruppo di nemici con 2 slime e un lupo");
        assert!(p.troops.iter().any(|t| t.enemies == ["slime", "slime", "lupo"]));
        ok(&mut p, "crea una classe cavaliere con 40 pv e attacco 9");
        assert_eq!(p.class("cavaliere").map(|c| (c.hp, c.atk)), Some((40, 9)));
        ok(&mut p, "crea un'abilità fulmine che costa 6 pm e fa 20 danni a tutti");
        assert!(matches!(p.skill("fulmine"), Some(s) if s.kind == SkillKind::Magic && s.mp == 6 && s.power == 20 && s.all));
        ok(&mut p, "modifica il nemico lupo con 40 pv");
        assert_eq!(p.enemy("lupo").map(|e| (e.hp, e.atk)), Some((40, 9)));
        ok(&mut p, "nella foresta ci sono gli slime");
        assert_eq!(p.map("foresta").unwrap().troop, "slimes");
        ok(&mut p, "crea una canzone allegra");
        assert!(!p.songs.is_empty());
        ok(&mut p, "nel villaggio suona la musica canzone");
        assert_eq!(p.map("villaggio").unwrap().music, "canzone");
        // Comandi senza «dove» in un evento nuovo, poi nell'evento del contesto.
        let d = ok(&mut p, "dice 'Ciao'. Dai 2 pozioni");
        assert!(d.summary[0].starts_with("Nuovo evento"), "{:?}", d.summary);
        let d = run(&p, &Ctx { event: "pino".into(), ..Default::default() }, "dai una pozione").unwrap();
        assert!(d.text.starts_with("event pino") && d.text.contains("give pozione\nend"), "{}", d.text);
        // Il progetto resta senza errori e si rilegge.
        assert!(crate::check::check(&p).iter().all(|i| !i.is_error()));
        assert_eq!(format::parse(&format::write(&p)).unwrap(), p);
    }

    #[test]
    fn describe_reads_well() {
        let p = faro();
        let v = to_cmds(&cmds(&p, "chiede 'Vieni?' sì o no. se risponde sì dai 2 pozioni altrimenti dice 'Peccato'")).unwrap();
        let d = describe_script(&v);
        assert_eq!(d, ["Chiede «Vieni?» (Sì / No)", "Se sceglie la risposta 1:", "  Dà pozione ×2", "Altrimenti:", "  Messaggio: «Peccato»"]);
        assert_eq!(describe(&Cmd::Wait(120)), "Aspetta 2 secondi");
        for e in &p.events {
            for c in &e.cmds {
                assert!(!describe(c).is_empty());
            }
        }
    }

    #[test]
    fn all_examples_work() {
        let mut p = faro();
        // Esempi che usano nomi di questo progetto: la grotta, la casa.
        merge_map(&mut p);
        for e in EXAMPLES {
            let ctx = Ctx { map: "villaggio".into(), x: 4, y: 4, ..Default::default() };
            let d = run(&p, &ctx, e).unwrap_or_else(|err| panic!("{e}: {err}"));
            apply(&p, &d.text).unwrap_or_else(|err| panic!("{e}: {err}\n{}", d.text));
        }
    }

    fn merge_map(p: &mut Project) {
        format::merge(p, &presets::map_template("casa", "casa").unwrap()).unwrap();
        format::merge(p, "song battaglia \"Battaglia\"\n  track square vol=8 \"C4 E4\"\nend\n").unwrap();
    }
}
