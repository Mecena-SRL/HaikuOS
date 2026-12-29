//! Officina (docs/costruttore.md §15): si disegna il davanti, il dietro si deduce. Dai nomi che la persona
//! scrive sulla schermata nascono tabelle e campi col tipo giusto; una riga ripetuta diventa una tabella
//! collegata; i totali diventano formule. Si chiede solo quando non si può sapere. Niente IA: parole scritte a mano.
use crate::{Base, Kind};
use alloc::{format, string::String, vec::Vec};

/// Domanda che il sistema non sa risolvere da solo: il campo e le scelte (la prima è quella già fatta).
#[derive(Clone, Debug, PartialEq)]
pub struct Domanda {
    pub tabella: String,
    pub campo: String,
    pub testo: String,
    pub scelte: [&'static str; 2],
}

fn has(n: &str, w: &[&str]) -> bool {
    w.iter().any(|w| n.contains(w))
}

/// Una parola del nome comincia con una di queste: «Saldata» non è una data, «Data incasso» sì.
fn word(n: &str, w: &[&str]) -> bool {
    n.split(|c: char| !c.is_alphanumeric() && c != '.').any(|p| w.iter().any(|w| p.starts_with(w)))
}

/// Tabella che un nome indica: «Cliente» → «Clienti», «Progetto» → «Progetti», «Fattura» → «Fatture».
pub fn tabella_di(b: &Base, nome: &str) -> Option<usize> {
    let n = nome.to_lowercase();
    let stem = n.trim_end_matches(['o', 'a', 'e', 'i']);
    b.tables.iter().position(|t| {
        let t = t.name.to_lowercase();
        t == n || (stem.len() > 3 && t.trim_end_matches(['o', 'a', 'e', 'i']) == stem)
    })
}

/// Il tipo che un nome suggerisce, e una domanda se è un nome di cosa che potrebbe avere un suo elenco.
pub fn tipo(b: &Base, tabella: &str, nome: &str) -> (Kind, Option<Domanda>) {
    let n = nome.to_lowercase();
    if let Some(t) = tabella_di(b, nome).filter(|&t| !b.tables[t].name.eq_ignore_ascii_case(tabella)) {
        return (Kind::Link(b.tables[t].name.clone()), None);
    }
    let k = match () {
        _ if n == "numero" || n == "n." || n == "n" || n.starts_with("numero fattura") || n == "progressivo" => Kind::Serial,
        _ if word(&n, &["data", "scadenz", "giorno", "nascita", "quando", "consegna", "inizio", "fine"]) => Kind::Date,
        _ if n.ends_with('?') || word(&n, &["pagat", "saldat", "fatto", "fatta", "letto", "letta", "attiv", "girat", "reso", "chius", "consegnat", "approvat"]) => Kind::Bool,
        _ if word(&n, &["totale", "importo", "prezzo", "costo", "quantit", "q.tà", "ore", "valore", "sconto", "pagine", "età", "budget", "saldo", "voto", "durata", "imponibile"]) => Kind::Num,
        _ if word(&n, &["note", "testo", "corpo", "messaggio", "descrizione lunga", "commento", "trama"]) => Kind::Long,
        _ if word(&n, &["stato", "tipo", "categoria", "fase", "priorità", "genere", "reparto", "ruolo"]) => Kind::Choice(Vec::new()),
        _ => Kind::Text,
    };
    // Un nome di persona o cosa (Cliente, Fornitore, Autore) senza tabella: elenco o testo? Lo si chiede.
    let cosa = k == Kind::Text && has(&n, &["client", "fornitor", "autor", "paziente", "socio", "dipendent", "progett", "prodott", "articol", "luogo", "sala", "risorsa"]);
    let d = cosa.then(|| Domanda { tabella: tabella.into(), campo: nome.into(), testo: format!("«{nome}» lo scegli da un elenco o lo scrivi ogni volta?"), scelte: ["Lo scrivo", "Da un elenco"] });
    (k, d)
}

/// Deduce il dietro di una schermata: `campi` sono i nomi scritti sulla schermata, `Righe[A, B]` una riga
/// ripetuta. Torna cosa ha fatto (per il Filo) e le domande.
pub fn deduci(b: &mut Base, tabella: &str, campi: &[&str]) -> (Vec<String>, Vec<Domanda>) {
    let (mut fatto, mut domande) = (Vec::new(), Vec::new());
    let t = match b.table(tabella) {
        Some(t) => t,
        None => {
            fatto.push(format!("nata la tabella {tabella} dalla schermata"));
            b.add_table(tabella)
        }
    };
    let tname = b.tables[t].name.clone();
    let mut figlie = Vec::new();
    for c in campi.iter().map(|c| c.trim()).filter(|c| !c.is_empty()) {
        if let Some((n, rest)) = c.split_once('[') {
            figlie.push((String::from(n.trim()), rest.trim_end_matches(']').split(',').map(|x| String::from(x.trim())).collect::<Vec<_>>()));
            continue;
        }
        if b.tables[t].field(c).is_some() {
            continue;
        }
        let (k, d) = tipo(b, &tname, c);
        fatto.push(format!("«{c}» è {}", nome_tipo(&k)));
        domande.extend(d);
        b.add_field(t, c, k);
    }
    for (n, sub) in figlie {
        let f = match b.table(&n) {
            Some(f) => f,
            None => {
                fatto.push(format!("nata la tabella {n} dalla riga ripetuta"));
                b.add_table(&n)
            }
        };
        if !b.tables[f].fields.iter().any(|x| x.kind == Kind::Link(tname.clone())) {
            b.add_field(f, &tname_singolare(&tname), Kind::Link(tname.clone()));
        }
        let subs: Vec<&str> = sub.iter().map(String::as_str).collect();
        let (fa, dom) = deduci(b, &n, &subs);
        fatto.extend(fa);
        domande.extend(dom);
        let tb = &b.tables[f];
        let (q, p) = (tb.fields.iter().find(|x| has(&x.name.to_lowercase(), &["quantit", "q.tà", "ore"])), tb.fields.iter().find(|x| has(&x.name.to_lowercase(), &["prezzo", "tariffa", "costo"])));
        if let (Some(q), Some(p), None) = (q, p, tb.field("Importo")) {
            let x = format!("{} * {}", q.name, p.name);
            b.add_field(f, "Importo", Kind::Formula(x.clone()));
            fatto.push(format!("Importo = {x}"));
        }
        let somma = if b.tables[f].field("Importo").is_some() { "Importo" } else { "count" };
        for (k, fld) in b.tables[t].fields.iter_mut().enumerate() {
            let low = fld.name.to_lowercase();
            if k > 0 && fld.kind == Kind::Num && has(&low, &["totale", "imponibile"]) {
                fld.kind = Kind::Rollup(format!("{n}.{somma}"));
                fatto.push(format!("{} = somma delle {n}", fld.name));
                break;
            }
        }
    }
    // Una tabella nata qui non tiene il «Nome» di serie che nessuno ha scritto: il primo campo fa da nome.
    let tb = &b.tables[t];
    if tb.rows.is_empty() && tb.fields.len() > 1 && tb.fields[0].name == "Nome" && !campi.iter().any(|c| c.trim() == "Nome") {
        b.remove_field(t, 0);
    }
    (fatto, domande)
}

/// Risponde a una domanda: «Da un elenco» fa nascere la tabella e collega il campo.
pub fn rispondi(b: &mut Base, d: &Domanda, scelta: usize) -> Option<String> {
    if scelta == 0 {
        return None;
    }
    let t = b.table(&d.tabella)?;
    let f = b.tables[t].field(&d.campo)?;
    let nome = plurale(&d.campo);
    if b.table(&nome).is_none() {
        b.add_table(&nome);
    }
    // I valori già scritti diventano righe dell'elenco.
    let vals: Vec<String> = b.tables[t].rows.iter().map(|r| r.cells[f].clone()).collect();
    b.tables[t].fields[f].kind = Kind::Link(nome.clone());
    for (r, v) in vals.iter().enumerate() {
        let _ = b.set(t, r, f, v);
    }
    Some(format!("deciso: {} da un elenco ({nome})", d.campo))
}

fn nome_tipo(k: &Kind) -> &'static str {
    match k {
        Kind::Text => "testo",
        Kind::Num => "numero",
        Kind::Money => "importo",
        Kind::File => "allegato",
        Kind::Date => "data",
        Kind::Bool => "sì/no",
        Kind::Choice(_) => "scelta",
        Kind::Link(_) => "collegamento",
        Kind::Formula(_) => "formula",
        Kind::Long => "testo lungo",
        Kind::Serial => "progressivo",
        Kind::Rollup(_) => "somma",
    }
}

/// Cliente → Clienti, Fattura → Fatture, Progetto → Progetti (l'italiano regolare basta qui).
pub fn plurale(s: &str) -> String {
    match s.chars().last() {
        Some('a') => format!("{}e", &s[..s.len() - 1]),
        Some('o' | 'e') => format!("{}i", &s[..s.len() - 1]),
        _ => s.into(),
    }
}

fn tname_singolare(s: &str) -> String {
    match s.chars().last() {
        Some('e') => format!("{}a", &s[..s.len() - 1]),
        Some('i') => format!("{}o", &s[..s.len() - 1]),
        _ => s.into(),
    }
}
