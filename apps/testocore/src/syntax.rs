//! Colori del codice, riga per riga: commenti, stringhe, numeri, parole chiave; in Markdown i titoli e il
//! `codice`, nelle configurazioni chiavi e sezioni, in HTML e XML i nomi dei tag. Fra una riga e l'altra passa
//! solo lo stato (`Aperto`): un commento a blocco o una stringa su tre virgolette ancora aperti.
use alloc::vec::Vec;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    Plain,
    Markdown,
    Rust,
    /// C e le lingue con la stessa forma (C++, JavaScript, Go, Java…).
    C,
    Python,
    Shell,
    /// TOML, INI, YAML.
    Conf,
    Json,
    /// HTML, XML, SVG.
    Web,
    Css,
}

/// Che cosa resta aperto alla fine di una riga.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Aperto {
    #[default]
    No,
    Commento,
    /// Stringa Python fra tre virgolette, del segno dato.
    Tre(char),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tint {
    Plain,
    Comment,
    Str,
    Num,
    Key,
    Head,
    /// Sotto il cursore del terminale: colore della carta.
    Back,
    /// Sull'occorrenza dove sei: inchiostro, giorno e sera.
    Qui,
}

impl Tint {
    /// Colore del tema (come `apps/kit.rs`: testo, testo secondario, verde, rosso) e grassetto.
    pub fn style(self) -> (u8, bool) {
        match self {
            Tint::Plain => (1, false),
            Tint::Comment => (2, false),
            Tint::Str => (7, false),
            Tint::Num => (6, false),
            Tint::Key | Tint::Head => (1, true),
            Tint::Back => (0, false),
            Tint::Qui => (15, false),
        }
    }
}

impl Lang {
    /// Dal nome del file.
    pub fn of(name: &str) -> Lang {
        let e = name.rsplit_once('.').map_or("", |(_, e)| e);
        let is = |l: &str| l.split(' ').any(|x| x.eq_ignore_ascii_case(e));
        if e.is_empty() {
            Lang::Plain
        } else if is("rs") {
            Lang::Rust
        } else if is("c h cc cpp hpp cxx js mjs ts tsx jsx go java cs kt swift") {
            Lang::C
        } else if is("py") {
            Lang::Python
        } else if is("sh bash zsh") {
            Lang::Shell
        } else if is("toml ini cfg conf yaml yml") {
            Lang::Conf
        } else if is("json") {
            Lang::Json
        } else if is("html htm xhtml xml svg") {
            Lang::Web
        } else if is("css") {
            Lang::Css
        } else if is("md markdown") {
            Lang::Markdown
        } else {
            Lang::Plain
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Lang::Plain => "Testo semplice",
            Lang::Markdown => "Markdown",
            Lang::Rust => "Rust",
            Lang::C => "Codice",
            Lang::Python => "Python",
            Lang::Shell => "Shell",
            Lang::Conf => "Configurazione",
            Lang::Json => "JSON",
            Lang::Web => "HTML o XML",
            Lang::Css => "CSS",
        }
    }
    /// Inizio dei commenti di riga.
    pub fn comment(self) -> Option<&'static str> {
        match self {
            Lang::Rust | Lang::C => Some("//"),
            Lang::Python | Lang::Shell | Lang::Conf => Some("#"),
            _ => None,
        }
    }
    /// Codice: a spaziatura fissa e senza a capo automatico, come in Kate.
    pub fn code(self) -> bool {
        !matches!(self, Lang::Plain | Lang::Markdown)
    }
    fn words(self) -> &'static str {
        match self {
            Lang::Rust => "as async await break const continue crate dyn else enum extern false fn for if impl in let loop match mod move mut pub ref return self Self static struct super trait true type unsafe use where while",
            Lang::C => "auto break case char class const continue default delete do double else enum export extends extern false float for func function go if import int interface let long new null package private protected public return short signed sizeof static struct switch this throw true try type typedef union unsigned var void volatile while",
            Lang::Python => "and as assert async await break class continue def del elif else except False finally for from global if import in is lambda None nonlocal not or pass raise return True try while with yield",
            Lang::Shell => "case do done elif else esac export fi for function if in local return then until while",
            _ => "true false null yes no on off",
        }
    }
}

/// Generi dell'indice oltre ai livelli dei titoli (1-6).
pub const FUNZIONE: u8 = 10;
pub const TIPO: u8 = 11;

/// La riga `l` è una voce dell'indice: un titolo di Markdown col suo livello, una funzione o un tipo del codice.
pub fn voce(lang: Lang, l: &str) -> Option<(u8, &str)> {
    if lang == Lang::Markdown {
        let n = l.bytes().take_while(|&b| b == b'#').count();
        return l[n..].strip_prefix(' ').filter(|_| (1..=6).contains(&n)).map(|t| (n as u8, t.trim()));
    }
    if matches!(lang, Lang::Plain | Lang::Conf | Lang::Json) {
        return None;
    }
    let nome = |s: &'_ str| s.find(|c| !ident(c) && c != ':' && c != '~').unwrap_or(s.len());
    let mut t = l.trim_start();
    // Le parole prima del nome: visibilità e simili si saltano, la prima che dice che cos'è decide.
    while let Some((w, dopo)) = t.split_once(' ') {
        let g = match w.split('<').next().unwrap_or(w) {
            "fn" | "def" | "function" | "func" => FUNZIONE,
            "struct" | "enum" | "trait" | "class" | "interface" | "union" | "impl" | "protocol" => TIPO,
            _ if w.starts_with("pub") || matches!(w, "async" | "const" | "unsafe" | "static" | "export" | "default" | "abstract" | "public" | "private" | "protected" | "final" | "inline" | "typedef" | "extern" | "\"C\"") => {
                t = dopo.trim_start();
                continue;
            }
            _ => break,
        };
        let dopo = dopo.trim_start();
        // `impl X for Y` si legge intero; un `struct x y;` del C è una variabile.
        let e = if w.starts_with("impl") { dopo.find('{').unwrap_or(dopo.len()) } else { nome(dopo) };
        let resto = dopo[e..].trim_start();
        return (e > 0 && !(lang == Lang::C && g == TIPO && !resto.is_empty() && !resto.starts_with(['{', ':', '<', 'e', 'i']))).then(|| (g, dopo[..e].trim_end()));
    }
    // Shell `nome() {` e C `tipo nome(…) {`, solo a inizio riga.
    if matches!(lang, Lang::C | Lang::Shell) && l.starts_with(ident) && l.trim_end().ends_with('{') {
        let p = l.find('(')?;
        let a = l[..p].rfind(|c| !ident(c)).map_or(0, |i| i + l[i..].chars().next().map_or(1, char::len_utf8));
        let n = &l[a..p];
        return (!n.is_empty() && !lang.words().split(' ').any(|w| w == n)).then_some((FUNZIONE, n));
    }
    None
}

fn ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Le coppie che aprono e chiudono un commento su più righe.
fn blocco(lang: Lang) -> Option<(&'static str, &'static str)> {
    match lang {
        Lang::Rust | Lang::C | Lang::Css => Some(("/*", "*/")),
        Lang::Web => Some(("<!--", "-->")),
        _ => None,
    }
}

/// Il primo carattere dopo `fine`, cercando da `i`.
fn dopo(c: &[char], i: usize, fine: &str) -> Option<usize> {
    let f: Vec<char> = fine.chars().collect();
    (i..c.len()).find(|&j| c[j..].starts_with(&f)).map(|j| j + f.len())
}

/// Pezzi colorati della riga `l`: (inizio, fine, tinta) in caratteri, in ordine e senza
/// sovrapposizioni; il resto è testo semplice. `aperto` è quel che viene dalle righe sopra, e ne esce com'è in fondo.
pub fn spans(lang: Lang, l: &str, aperto: &mut Aperto) -> Vec<(usize, usize, Tint)> {
    let c: Vec<char> = l.chars().collect();
    let n = c.len();
    let mut v = Vec::new();
    // Il pezzo cominciato sopra: fin dove arriva.
    let mut da = 0;
    if *aperto != Aperto::No {
        let (fine, t) = match *aperto {
            Aperto::Tre(q) => (if q == '"' { "\"\"\"" } else { "'''" }, Tint::Str),
            _ => (blocco(lang).map_or("*/", |b| b.1), Tint::Comment),
        };
        let e = dopo(&c, 0, fine);
        v.push((0, e.unwrap_or(n), t));
        match e {
            Some(e) => (da, *aperto) = (e, Aperto::No),
            None => return v,
        }
    }
    match lang {
        Lang::Plain => {}
        Lang::Web => {
            let mut i = da;
            let mut tag = false;
            while i < n {
                if c[i..].starts_with(&['<', '!', '-', '-']) {
                    let e = dopo(&c, i + 4, "-->");
                    v.push((i, e.unwrap_or(n), Tint::Comment));
                    if e.is_none() {
                        *aperto = Aperto::Commento;
                    }
                    i = e.unwrap_or(n);
                } else if c[i] == '<' {
                    let mut j = i + 1;
                    while j < n && (ident(c[j]) || "/!?-:".contains(c[j])) {
                        j += 1;
                    }
                    v.push((i, j, Tint::Key));
                    (i, tag) = (j, true);
                } else if tag && (c[i] == '"' || c[i] == '\'') {
                    let e = dopo(&c, i + 1, if c[i] == '"' { "\"" } else { "'" }).unwrap_or(n);
                    v.push((i, e, Tint::Str));
                    i = e;
                } else if c[i] == '>' && tag {
                    v.push((i, i + 1, Tint::Key));
                    (i, tag) = (i + 1, false);
                } else {
                    i += 1;
                }
            }
        }
        Lang::Markdown => {
            if c.first() == Some(&'#') {
                v.push((0, n, Tint::Head));
                return v;
            }
            let mut i = 0;
            while i < n {
                if c[i] == '`' {
                    if let Some(j) = c[i + 1..].iter().position(|&x| x == '`') {
                        v.push((i, i + j + 2, Tint::Str));
                        i += j + 2;
                        continue;
                    }
                }
                i += 1;
            }
        }
        _ => {
            let t = l.trim_start();
            let ind = n - t.chars().count();
            // Configurazioni: [sezione] e chiave = valore / chiave: valore.
            if lang == Lang::Conf && !t.starts_with('#') {
                if t.starts_with('[') {
                    v.push((ind, n, Tint::Head));
                    return v;
                }
                if let Some(k) = c[ind..].iter().position(|&x| x == '=' || x == ':') {
                    v.push((ind, ind + k, Tint::Key));
                }
            }
            let (cm, kw) = (lang.comment().map(|s| s.chars().collect::<Vec<_>>()), lang.words());
            let mut i = v.last().map_or(da, |s| s.1);
            while i < n {
                let ch = c[i];
                let tre = lang == Lang::Python && (ch == '"' || ch == '\'') && c.get(i + 1) == Some(&ch) && c.get(i + 2) == Some(&ch);
                if tre || blocco(lang).is_some_and(|b| c[i..].starts_with(&['/', '*']) && b.0 == "/*") {
                    let (fine, resta, t) = if tre { (if ch == '"' { "\"\"\"" } else { "'''" }, Aperto::Tre(ch), Tint::Str) } else { ("*/", Aperto::Commento, Tint::Comment) };
                    let e = dopo(&c, i + if tre { 3 } else { 2 }, fine);
                    v.push((i, e.unwrap_or(n), t));
                    if e.is_none() {
                        *aperto = resta;
                    }
                    i = e.unwrap_or(n);
                } else if cm.as_ref().is_some_and(|p| c[i..].starts_with(p)) {
                    v.push((i, n, Tint::Comment));
                    break;
                }
                // In Rust 'a è una durata, non una stringa: solo 'x' e '\x'.
                let quote = ch == '"' || ch == '\'' && (lang != Lang::Rust || c.get(i + 2) == Some(&'\'') || c.get(i + 1) == Some(&'\\') && c.get(i + 3) == Some(&'\''));
                if quote {
                    let mut j = i + 1;
                    while j < n && c[j] != ch {
                        j += 1 + (c[j] == '\\') as usize;
                    }
                    let e = (j + 1).min(n);
                    v.push((i, e, Tint::Str));
                    i = e;
                } else if ch.is_ascii_digit() && (i == 0 || !ident(c[i - 1])) {
                    let mut j = i + 1;
                    while j < n && (ident(c[j]) || c[j] == '.') {
                        j += 1;
                    }
                    v.push((i, j, Tint::Num));
                    i = j;
                } else if ident(ch) {
                    let mut j = i + 1;
                    while j < n && ident(c[j]) {
                        j += 1;
                    }
                    let w: alloc::string::String = c[i..j].iter().collect();
                    if kw.split(' ').any(|k| k == w) {
                        v.push((i, j, Tint::Key));
                    }
                    i = j;
                } else {
                    i += 1;
                }
            }
        }
    }
    v
}
