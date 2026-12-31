//! Shell del Terminale: i comandi Linux di tutti i giorni in Rust, sui file della scrivania. Uguale su
//! ogni macchina, senza processi; `./programma` avvia un programma Linux (`linux.rs`). Virgolette, `$NOME`, `$(...)`, `$((...))`, `* ? [a-z]`, `~`, `|`, `>`, `>>`,
//! `<`, `2>`, `2>&1`, `&&`, `||`, `;`. Un comando della catena parte quando il precedente ha finito.
//! Un'opzione che non c'è dà errore, mai un risultato sbagliato in silenzio.
use crate::app::*;
use crate::fs::{human_size, Fs, Id, Kind, Sort};
use crate::linux::{Root, Run};
use crate::officina::Officina;
use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use web::js::regex::Regex;

/// Nome e uso. È anche l'elenco di `help`, `man`, `which` e del completamento con Tab.
pub const CMDS: &[(&str, &str)] = &[
    ("adb", "adb devices | shell comando... | pull file-del-telefono [file] | push file percorso-del-telefono | install app.apk"),
    ("alias", "alias [nome=comando]"),
    ("apt", "apt install programma... (di Ubuntu o Flathub) | apt install https://github.com/chi/cosa | apt install ./file.deb (o .rpm, .AppImage, .sh, .jar, .py, .flatpakref) | apt remove programma..."),
    ("awk", "awk [-F sep] '[/re/] {print $1, $NF, NR, \"testo\"}' [file...]"),
    ("base64", "base64 [-d] [file]"),
    ("basename", "basename percorso [suffisso]"),
    ("bc", "echo '2+3*4' | bc"),
    ("bluetooth", "bluetooth [cerca | abbina NOME | annulla | collega NOME | scollega NOME | dimentica NOME | accendi | spegni]"),
    ("cal", "cal [mese] [anno]"),
    ("cat", "cat [-n] [file...]"),
    ("cd", "cd [cartella | -]"),
    ("clear", "clear"),
    ("cmp", "cmp file1 file2"),
    ("comm", "comm [-123] file1 file2 (ordinati)"),
    ("cp", "cp [-r] da... a"),
    ("crc32", "crc32 file..."),
    ("cut", "cut -d sep -f 1,3-5 | -c 1-10 [file...]"),
    ("date", "date [+%Y-%m-%d %H:%M:%S]"),
    ("diff", "diff file1 file2"),
    ("dirname", "dirname percorso"),
    ("du", "du [-sh] [percorso...]"),
    ("echo", "echo [-n] [-e] testo"),
    ("egrep", "come grep -E"),
    ("env", "env"),
    ("exit", "exit"),
    ("expand", "expand [file...]"),
    ("export", "export NOME=valore"),
    ("expr", "expr 2 + 3"),
    ("false", "false"),
    ("fgrep", "come grep -F"),
    ("file", "file percorso..."),
    ("find", "find [cartella] [-name '*.txt'] [-iname x] [-type f|d] [-maxdepth n] [-exec comando {} \\;]"),
    ("fold", "fold [-w 80] [file...]"),
    ("free", "free"),
    ("grep", "grep [-ivnclorEFwqhH] espressione [file...]"),
    ("groups", "groups"),
    ("gunzip", "gunzip file.gz..."),
    ("gzip", "gzip [-c] file..."),
    ("head", "head [-n 10] [-c byte] [file...]"),
    ("help", "help"),
    ("hexdump", "hexdump [file]"),
    ("history", "history"),
    ("ia", "ia <domanda> | ia leggi <foto> | ia ascolta <audio.wav> | ia detta"),
    ("hostname", "hostname"),
    ("id", "id"),
    ("ip", "ip"),
    ("kill", "kill finestra... (il numero lo dà ps; chiude subito, senza salvare)"),
    ("less", "less [file...]"),
    ("ls", "ls [-laA1RtSrdF] [percorso...]"),
    ("lscpu", "lscpu"),
    ("man", "man comando"),
    ("mkdir", "mkdir [-p] cartella..."),
    ("monitor", "monitor [app | dove | parti | richieste | tutto] [-s] (-s: anche sulla porta seriale)"),
    ("more", "more [file...]"),
    ("mv", "mv da... a"),
    ("nl", "nl [file...]"),
    ("nproc", "nproc"),
    ("open", "open file..."),
    ("paste", "paste [-d sep] file..."),
    ("printenv", "printenv [NOME]"),
    ("printf", "printf '%s %5d\\n' argomenti..."),
    ("ps", "ps"),
    ("pwd", "pwd"),
    ("realpath", "realpath percorso..."),
    ("rev", "rev [file...]"),
    ("rm", "rm [-rf] percorso... (va nel Cestino)"),
    ("rmdir", "rmdir cartella..."),
    ("sed", "sed [-nEi] 's/da/a/g; 3d; /re/p; 2,5p; $d' [file...]"),
    ("seq", "seq [da [passo]] a"),
    ("seriale", "seriale [apri PORTA [velocità] | leggi PORTA | scrivi PORTA testo... | chiudi PORTA]"),
    ("sh", "sh file.sh [argomenti]"),
    ("sha256sum", "sha256sum [file...]"),
    ("sha512sum", "sha512sum [file...]"),
    ("sort", "sort [-nrufh] [-t sep] [-k campo] [file...]"),
    ("source", "source file.sh"),
    ("stat", "stat percorso..."),
    ("strings", "strings [file...]"),
    ("tac", "tac [file...]"),
    ("tail", "tail [-n 10 | -n +5] [-c byte] [file...]"),
    ("tar", "tar -czf a.tar.gz file... | -xf a.tar[.gz] [-C cartella] | -tf a.tar"),
    ("tee", "tee [-a] file..."),
    ("test", "test -f file | test a = b | test 3 -gt 2"),
    ("top", "top"),
    ("thunderbolt", "thunderbolt [consenti [NUMERO]]"),
    ("touch", "touch file..."),
    ("tr", "tr [-cds] insieme1 [insieme2]"),
    ("tree", "tree [cartella]"),
    ("true", "true"),
    ("truncate", "truncate -s byte file..."),
    ("type", "type comando..."),
    ("unalias", "unalias nome"),
    ("uname", "uname [-asnrm]"),
    ("uniq", "uniq [-cdui] [file]"),
    ("unset", "unset NOME"),
    ("unzip", "unzip file.zip"),
    ("uptime", "uptime"),
    ("vpn", "vpn [su | giù | tutto | scelte | importa file.conf | togli]"),
    ("wc", "wc [-lwcm] [file...]"),
    ("which", "which comando..."),
    ("whoami", "whoami"),
    ("wifi", "wifi [collega NOME [password] | scollega | accendi | spegni]"),
    ("xargs", "... | xargs [-n 1] [-I {}] comando"),
    ("xxd", "xxd [file]"),
    ("yes", "yes [testo] (10000 righe)"),
    ("zcat", "zcat file.gz..."),
    ("zip", "zip percorso..."),
];

/// Comandi noti che qui non ci sono: si dice perché.
const NO: &[(&str, &str)] = &[
    ("dpkg snap flatpak yum dnf pacman", "qui i programmi Linux si installano con «apt install nome», o aprendo un file .deb, .rpm, .AppImage o .sh"),
    ("chmod chown chgrp umask ln", "i file della scrivania non hanno permessi Unix né collegamenti"),
    ("sudo su", "qui sei già tu: le cartelle di sistema le cambia solo un amministratore, dalle Impostazioni"),
    ("htop killall jobs bg fg nohup", "le app aperte si vedono con «ps» e si chiudono con «kill», o nel Monitor attività"),
    ("curl wget git python3 perl vim nano emacs make cmake", "non c'è: si installa con «apt install», seguito dal suo nome"),
    ("ping dig traceroute ssh scp nc python node vi gcc cc clang ld", "non c'è: si installa con «apt install», seguito dal nome del suo pacchetto Ubuntu"),
    ("reboot shutdown poweroff halt", "si spegne dal menu di sistema"),
    ("mount umount fdisk mkfs dd df lsblk", "i dischi si gestiscono nell'app Dischi"),
];

/// Ingresso, uscita ed errori di un comando. `tty`: l'uscita va sullo schermo.
struct Io {
    input: Option<Vec<u8>>,
    out: Vec<u8>,
    err: Vec<String>,
    tty: bool,
    /// Comando in corso, davanti ai suoi errori.
    name: String,
    /// La riga può fermarsi ad aspettare un programma Linux (non dentro `$(...)`, script e `xargs`).
    fore: bool,
}

impl Io {
    fn fail(&mut self, e: &str) {
        self.err.push(format!("{}: {e}", self.name));
    }
    fn say(&mut self, s: &str) {
        self.out.extend_from_slice(s.as_bytes());
        self.out.push(b'\n');
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Op(&'static str),
    /// Parola com'è scritta, virgolette comprese: si espande solo quando il comando parte.
    W(String),
}
/// Fine di una catena di comandi.
fn is_end(t: &Tok) -> bool {
    matches!(t, Tok::Op("&&" | "||" | ";" | "&"))
}
/// Dal più lungo: il primo che combacia vince.
const OPS: [&str; 12] = ["2>&1", "2>>", "2>", "&>", "&&", "||", ">>", ">", "<", "|", ";", "&"];

/// Dove vanno uscita ed errori di uno stadio; `last`: è l'ultimo della catena.
struct Red {
    to: Option<(String, bool)>,
    to_err: Option<(String, bool)>,
    merge: bool,
    last: bool,
}

/// Un programma Linux da avviare: un file, o quello di un'app installata (numero, percorso dentro l'app).
enum Prog {
    File(Id),
    App(u8, String),
}

/// Una riga ferma: aspetta che il programma Linux finisca, poi riprende da `stages` e `rest`.
pub struct Wait {
    pub run: Run,
    /// Il Terminale ha già chiesto se può usare la rete.
    pub told: bool,
    /// Ha preso tutto lo schermo, come un editor.
    pub pieno: bool,
    resto: Resto,
}

/// Quel che resta della riga ferma.
struct Resto {
    io: Io,
    red: Red,
    tty: bool,
    stages: Vec<Vec<Tok>>,
    rest: Vec<Tok>,
    end: &'static str,
}

/// `wifi` in corso: la radio lavora in secondo piano e la riga aspetta.
#[derive(Default)]
pub struct Radio {
    id: u32,
    /// Dopo la ricerca, la rete a cui collegarsi e la password scritta.
    poi: Option<(String, String)>,
    /// Cosa sta facendo, per la riga del Terminale.
    pub testo: String,
    /// Collegamento: il nome della rete.
    nome: Option<String>,
    /// È il Bluetooth: `poi` è il dispositivo da abbinare, `nome` quello che si sta abbinando.
    bt: bool,
    /// È un telefono sul cavo (`adb`), e che cosa fare quando ha finito.
    adb: Option<(crate::adb::Lavoro, Dopo)>,
    /// Sono le misure del sistema (`monitor`, `ps`).
    misure: Option<Misure>,
    resto: Option<Resto>,
}

/// Due letture fresche, a un secondo l'una dall'altra: le differenze dicono adesso.
struct Misure {
    cosa: String,
    seriale: bool,
    /// Quella che c'era già, e la prima fresca.
    vecchia: Option<Arc<str>>,
    prima: Option<Arc<str>>,
}

/// Dopo un lavoro di `adb`.
enum Dopo {
    /// Si scrive quello che ha detto.
    Mostra,
    /// Si salva nel file.
    Salva(String),
    /// Il pacchetto è arrivato: si installa. Vero: è già quello che si sta facendo.
    Installa(bool),
}

/// Dove passa un'app da installare.
const APK: &str = "/data/local/tmp/haikuos.apk";

/// Testo scritto e vero se è un errore.
pub type Shown = Vec<(String, bool)>;

pub struct Sh {
    pub cwd: Id,
    old: Id,
    vars: BTreeMap<String, String>,
    alias: BTreeMap<String, String>,
    status: i32,
    pub hist: Vec<String>,
    /// Script e `$(...)` annidati.
    depth: u8,
    /// Chiesto da `clear`.
    pub wipe: bool,
    /// Programma Linux in corso, e quello appena partito che `pipeline` deve ancora mettere lì.
    pub wait: Option<Wait>,
    /// `wifi` in corso.
    pub radio: Option<Radio>,
    /// L'IA sta rispondendo: la riga di stato, e se ha già scritto qualcosa.
    pub ia: Option<(String, bool)>,
    /// `ia detta`: il microfono aperto, prima della risposta.
    pub detta: Option<crate::ia::Dettatura>,
    /// `apt install` in corso, e gli altri nomi da installare dopo.
    pub officina: Option<Officina>,
    pub in_fila: Vec<String>,
    started: Option<Run>,
    /// Colonne e righe della vista.
    pub size: (u16, u16),
}

/// Opzioni lette da `opts`: lettere, valori, resto.
struct Opt {
    f: String,
    v: BTreeMap<char, String>,
    rest: Vec<String>,
}

impl Opt {
    fn has(&self, c: char) -> bool {
        self.f.contains(c)
    }
    fn num(&self, c: char, d: usize) -> Result<usize, String> {
        self.v.get(&c).map_or(Ok(d), |v| v.parse().map_err(|_| format!("numero non valido: {v}")))
    }
}

const LONG: &[(&str, char)] = &[
    ("all", 'a'), ("almost-all", 'A'), ("recursive", 'r'), ("force", 'f'), ("ignore-case", 'i'), ("invert-match", 'v'), ("line-number", 'n'),
    ("count", 'c'), ("human-readable", 'h'), ("reverse", 'r'), ("parents", 'p'), ("lines", 'n'), ("bytes", 'c'), ("number", 'n'), ("unique", 'u'),
    ("numeric-sort", 'n'), ("decode", 'd'), ("summarize", 's'), ("delimiter", 'd'), ("fields", 'f'), ("quiet", 'q'), ("append", 'a'),
    ("extended-regexp", 'E'), ("fixed-strings", 'F'), ("only-matching", 'o'), ("word-regexp", 'w'), ("in-place", 'i'), ("size", 's'), ("words", 'w'),
];

/// `flags`: lettere ammesse; `vals`: lettere con un valore (`-n 5`, `-n5`; `-5` vale `-n 5`).
fn opts(a: &[String], flags: &str, vals: &str) -> Result<Opt, String> {
    let mut o = Opt { f: String::new(), v: BTreeMap::new(), rest: Vec::new() };
    let mut it = a.iter();
    while let Some(x) = it.next() {
        if x == "--" {
            o.rest.extend(it.cloned());
            break;
        }
        let mut letters: Vec<char> = Vec::new();
        let mut given = None;
        if let Some(l) = x.strip_prefix("--") {
            let (n, v) = l.split_once('=').map_or((l, None), |(n, v)| (n, Some(v.to_string())));
            let c = LONG.iter().find(|e| e.0 == n && (flags.contains(e.1) || vals.contains(e.1))).ok_or(format!("opzione {x} non gestita"))?.1;
            letters.push(c);
            given = v;
        } else if x.len() > 1 && x.starts_with('-') {
            if vals.contains('n') && x[1..].bytes().all(|b| b.is_ascii_digit()) {
                o.v.insert('n', x[1..].into());
                continue;
            }
            letters = x[1..].chars().collect();
        } else {
            o.rest.push(x.clone());
            continue;
        }
        for (i, &c) in letters.iter().enumerate() {
            if vals.contains(c) {
                let tail: String = letters[i + 1..].iter().collect();
                let v = given.take().or((!tail.is_empty()).then_some(tail)).or_else(|| it.next().cloned()).ok_or(format!("-{c}: manca il valore"))?;
                o.v.insert(c, v);
                break;
            }
            if !flags.contains(c) {
                return Err(format!("opzione -{c} non gestita"));
            }
            o.f.push(c);
        }
    }
    Ok(o)
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

/// Posto dopo la parentesi che chiude quella in `i`.
fn paren(c: &[char], i: usize) -> Result<usize, String> {
    let mut n = 0;
    for (k, &x) in c.iter().enumerate().skip(i) {
        n += (x == '(') as i32 - (x == ')') as i32;
        if n == 0 {
            return Ok(k + 1);
        }
    }
    Err("parentesi non chiusa".into())
}

fn lex(line: &str) -> Result<Vec<Tok>, String> {
    let c: Vec<char> = line.chars().collect();
    let (mut v, mut i) = (Vec::new(), 0);
    while i < c.len() {
        if c[i].is_whitespace() {
            i += 1;
            continue;
        }
        if c[i] == '#' {
            break;
        }
        if let Some(op) = OPS.iter().find(|o| o.chars().enumerate().all(|(k, x)| c.get(i + k) == Some(&x))) {
            v.push(Tok::Op(op));
            i += op.len();
            continue;
        }
        let (s, mut q) = (i, None);
        while i < c.len() {
            match (q, c[i]) {
                (None | Some('"'), '\\') => i += 1,
                (_, '$') if c.get(i + 1) == Some(&'(') && q != Some('\'') => i = paren(&c, i + 1)? - 1,
                (None, x) if x.is_whitespace() || "|&;<>".contains(x) => break,
                (None, x @ ('"' | '\'')) => q = Some(x),
                (Some(a), x) if a == x => q = None,
                _ => {}
            }
            i += 1;
        }
        if q.is_some() {
            return Err("virgolette non chiuse".into());
        }
        v.push(Tok::W(c[s..i.min(c.len())].iter().collect()));
    }
    Ok(v)
}

/// Modello con `* ? [a-z] [!x]`: il segno vale solo se attivo (fuori dalle virgolette).
fn wild(p: &[(char, bool)], s: &[char]) -> bool {
    let Some(&(c, on)) = p.first() else { return s.is_empty() };
    if on && c == '*' {
        return (0..=s.len()).any(|k| wild(&p[1..], &s[k..]));
    }
    let Some(&x) = s.first() else { return false };
    if on && c == '[' {
        if let Some(e) = p.iter().skip(2).position(|q| q.0 == ']').map(|e| e + 2) {
            let neg = matches!(p[1].0, '!' | '^');
            let set: Vec<char> = p[1 + neg as usize..e].iter().map(|q| q.0).collect();
            let mut hit = false;
            let mut k = 0;
            while k < set.len() {
                let hi = if k + 2 < set.len() && set[k + 1] == '-' { set[k + 2] } else { set[k] };
                hit |= (set[k]..=hi).contains(&x);
                k += if hi != set[k] { 3 } else { 1 };
            }
            return hit != neg && wild(&p[e + 1..], &s[1..]);
        }
    }
    ((on && c == '?') || c == x) && wild(&p[1..], &s[1..])
}

fn wild_str(p: &str, s: &str, icase: bool) -> bool {
    let low = |s: &str| if icase { s.to_lowercase() } else { s.to_string() };
    wild(&low(p).chars().map(|c| (c, true)).collect::<Vec<_>>(), &low(s).chars().collect::<Vec<_>>())
}

/// Espressione regolare Unix (di base o estesa) come la vuole il motore del Browser.
fn regex(p: &str, ere: bool, icase: bool) -> Result<Regex, String> {
    let mut s = p.to_string();
    for (a, b) in [("[:alpha:]", "a-zA-Z"), ("[:digit:]", "0-9"), ("[:alnum:]", "a-zA-Z0-9"), ("[:space:]", " \\t\\r\\n"), ("[:upper:]", "A-Z"), ("[:lower:]", "a-z"), ("[:punct:]", "!-\\/:-@\\[-`{-~")] {
        s = s.replace(a, b);
    }
    if !ere {
        // Di base: `\( \) \{ \} \| \+ \?` sono gli operatori, senza barra sono caratteri.
        let (mut o, mut it, mut class) = (String::new(), s.chars().peekable(), false);
        while let Some(c) = it.next() {
            class = if class { c != ']' } else { c == '[' };
            match c {
                '\\' if it.peek().is_some_and(|n| "(){}|+?".contains(*n)) => o.extend(it.next()),
                '\\' => {
                    o.push(c);
                    o.extend(it.next());
                }
                '(' | ')' | '{' | '}' | '|' | '+' | '?' if !class => {
                    o.push('\\');
                    o.push(c);
                }
                _ => o.push(c),
            }
        }
        s = o;
    }
    // Un'emoji nel modello è un carattere solo.
    let far = s.contains(|c| c > '\u{ffff}');
    Regex::new(&s, match (icase, far) { (true, true) => "iu", (true, _) => "i", (_, true) => "u", _ => "" }, web::mem::Limit::new(0, super::web::libera())).map_err(|e| format!("espressione non valida: {e}"))
}

/// Conto intero di `$((...))` ed `expr`: + - * / % ( ) e confronti.
fn arith(s: &str) -> Result<i64, String> {
    fn atom(c: &[char], i: &mut usize) -> Option<i64> {
        while c.get(*i) == Some(&' ') {
            *i += 1;
        }
        match c.get(*i)? {
            '(' => {
                *i += 1;
                let v = level(c, i, 0)?;
                while c.get(*i) == Some(&' ') {
                    *i += 1;
                }
                (c.get(*i) == Some(&')')).then(|| *i += 1)?;
                Some(v)
            }
            '-' => {
                *i += 1;
                atom(c, i)?.checked_neg()
            }
            _ => {
                let s = *i;
                while c.get(*i).is_some_and(|x| x.is_ascii_digit()) {
                    *i += 1;
                }
                c[s..*i].iter().collect::<String>().parse().ok()
            }
        }
    }
    fn level(c: &[char], i: &mut usize, min: u8) -> Option<i64> {
        let mut a = atom(c, i)?;
        loop {
            while c.get(*i) == Some(&' ') {
                *i += 1;
            }
            let two: String = c[*i..].iter().take(2).collect();
            let op = ["==", "!=", "<=", ">=", "<", ">", "=", "+", "-", "*", "/", "%"].into_iter().find(|o| two.starts_with(o));
            let Some(op) = op else { return Some(a) };
            let p = match op {
                "+" | "-" => 2,
                "*" | "/" | "%" => 3,
                _ => 1,
            };
            if p <= min {
                return Some(a);
            }
            *i += op.len();
            let b = level(c, i, p)?;
            a = match op {
                "+" => a.checked_add(b)?,
                "-" => a.checked_sub(b)?,
                "*" => a.checked_mul(b)?,
                "/" => a.checked_div(b)?,
                "%" => a.checked_rem(b)?,
                "==" | "=" => (a == b) as i64,
                "!=" => (a != b) as i64,
                "<=" => (a <= b) as i64,
                ">=" => (a >= b) as i64,
                "<" => (a < b) as i64,
                _ => (a > b) as i64,
            };
        }
    }
    let (c, mut i) = (s.chars().collect::<Vec<_>>(), 0);
    level(&c, &mut i, 0).filter(|_| c[i..].iter().all(|x| x.is_whitespace())).ok_or(format!("conto non valido: {}", s.trim()))
}

/// Escape di `echo -e`, `printf` e `tr`.
fn unescape(s: &str) -> String {
    let (mut o, mut it) = (String::new(), s.chars());
    while let Some(c) = it.next() {
        let c = match (c, if c == '\\' { it.next() } else { None }) {
            ('\\', Some('n')) => '\n',
            ('\\', Some('t')) => '\t',
            ('\\', Some('r')) => '\r',
            ('\\', Some('0')) => '\0',
            ('\\', Some('e')) => '\x1b',
            ('\\', Some('\\')) => '\\',
            ('\\', Some(x)) => {
                o.push('\\');
                x
            }
            _ => c,
        };
        o.push(c);
    }
    o
}

/// «1,3-5,7-» come intervalli da 1.
fn ranges(s: &str) -> Result<Vec<(usize, usize)>, String> {
    s.split(',')
        .map(|r| {
            let n = |x: &str, d: usize| if x.is_empty() { Some(d) } else { x.parse().ok() };
            let (a, b) = r.split_once('-').map_or((n(r, 0), n(r, 0)), |(a, b)| (n(a, 1), n(b, usize::MAX)));
            a.zip(b).filter(|x| x.0 > 0).ok_or(format!("elenco non valido: {r}"))
        })
        .collect()
}

/// I byte di un file: solo quelli che ne hanno di veri.
pub fn bytes(fs: &Fs, f: Id) -> Option<Vec<u8>> {
    match &fs.node(f).kind {
        Kind::Text(t) | Kind::Code(t) | Kind::Rich(t) => Some(t.as_bytes().to_vec()),
        Kind::Office(_) | Kind::Audio { .. } => crate::pacchetti::byte(fs, f).map(|b| b.into_owned()),
        _ => None,
    }
}

pub fn kind_for(name: &str, data: Vec<u8>) -> Kind {
    let ext = name.rsplit_once('.').map_or("", |x| x.1);
    match String::from_utf8(data) {
        Ok(t) if ["rs", "c", "h", "py", "sh", "js", "css", "html", "toml", "json"].contains(&ext) => Kind::Code(t),
        Ok(t) => Kind::Text(t),
        Err(e) => Kind::Office(e.into_bytes()),
    }
}

/// `/System` non si tocca; `/Library` e `/Applications` solo da amministratore.
fn guard(cx: &Ctx, id: Id) -> Result<(), String> {
    match cx.fs.chain(id).get(1).map(|&t| cx.fs.node(t).name.as_str()) {
        Some("System") => Err(format!("{}: sola lettura", cx.fs.path(id))),
        Some("Library" | "Applications") if !cx.user.1 => Err(format!("{}: permesso negato", cx.fs.path(id))),
        _ => Ok(()),
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn sizes(n: u64, h: bool) -> String {
    if h { human_size(n) } else { n.to_string() }
}

/// Righe di un testo, senza la fine vuota.
fn lines(b: &[u8]) -> Vec<String> {
    text(b).lines().map(String::from).collect()
}

/// Le variabili che ogni programma trova.
pub fn ambiente(fs: &Fs, home: &str, cwd: &str) -> Vec<(String, String)> {
    let user = &fs.node(fs.home).name;
    // Il fuso con la sua regola: quello scelto nelle Impostazioni, e così nessuno deve cercare un archivio dei fusi.
    let tz = haiku_orologio::qui().posix();
    [("TZ", tz.as_str()), ("HOME", home), ("USER", user), ("PWD", cwd), ("PATH", "/usr/bin:/usr/sbin:/usr/games"), ("SHELL", "/bin/sh"), ("LANG", "C.UTF-8"), ("TERM", "xterm-256color"), ("PULSE_SERVER", "unix:/run/user/1000/pulse/native")].map(|(k, v)| (k.into(), v.into())).into()
}

impl Sh {
    pub fn new(cwd: Id) -> Sh {
        let alias = [("ll", "ls -l"), ("la", "ls -A")].map(|(a, b)| (a.to_string(), b.to_string()));
        Sh { cwd, old: cwd, vars: BTreeMap::new(), alias: alias.into(), status: 0, hist: Vec::new(), depth: 0, wipe: false, wait: None, radio: None, ia: None, detta: None, officina: None, in_fila: Vec::new(), started: None, size: (80, 24) }
    }

    /// Una riga scritta dalla persona. Se poi c'è `wait`, il resto arriva da `resume`.
    pub fn line(&mut self, cx: &mut Ctx, line: &str) -> Shown {
        let mut v = Vec::new();
        self.list(cx, line, true, true, &mut v);
        v
    }

    /// Il programma Linux ha finito: il resto della riga.
    pub fn resume(&mut self, cx: &mut Ctx) -> Shown {
        let mut v = Vec::new();
        let Some(mut w) = self.wait.take() else { return v };
        self.status = w.run.code().unwrap_or(1);
        let out = core::mem::take(&mut w.run.out);
        w.resto.io.out.extend(out);
        w.resto.io.err.extend(lines(&w.run.err));
        drop(w.run);
        // Ctrl+C ferma tutta la riga, non solo il programma.
        let stop = self.status == 130;
        self.riprendi(cx, w.resto, stop, &mut v);
        v
    }

    /// Il resto della riga; `stop`: solo quello che si è già scritto.
    fn riprendi(&mut self, cx: &mut Ctx, w: Resto, stop: bool, v: &mut Shown) {
        let r = self.finish(cx, w.io, w.red, v).and_then(|input| if stop || w.stages.is_empty() { Ok(false) } else { self.pipeline(cx, w.stages, input, w.tty, true, v) });
        match r {
            Ok(true) => {
                self.ferma(w.rest, w.end);
            }
            Ok(false) if stop => {}
            Ok(false) => {
                let go = self.go(w.end);
                self.toks(cx, &w.rest, go, w.tty, true, v);
            }
            Err(e) => {
                self.status = 2;
                v.push((e, true));
            }
        }
    }

    /// La riga si è fermata: `rest` viene dopo.
    fn ferma(&mut self, rest: Vec<Tok>, end: &'static str) {
        if let Some(r) = self.wait.as_mut().map(|w| &mut w.resto).or_else(|| self.radio.as_mut()?.resto.as_mut()) {
            (r.rest, r.end) = (rest, end);
        }
    }

    /// La radio ha finito? Allora riprende la riga.
    pub fn radio_tick(&mut self, cx: &mut Ctx) -> Option<Shown> {
        if self.radio.as_ref()?.bt {
            return self.bt_tick(cx);
        }
        if self.radio.as_ref()?.adb.is_some() {
            return self.adb_tick(cx);
        }
        if self.radio.as_ref()?.misure.is_some() {
            return self.misure_tick(cx);
        }
        let e = crate::wifi::esito(self.radio.as_ref()?.id)?;
        let mut w = self.radio.take()?;
        let mut r = w.resto.take()?;
        let fine = (|| {
            let v = e?;
            if let Some((nome, pw)) = w.poi.take() {
                let rete = v.iter().find(|x| x.nome == nome).ok_or("rete non trovata")?;
                let id = crate::wifi::collega(rete, &pw, crate::apps::passwords::unix(cx.time) * 1000)?;
                return Ok(Some(Radio { id, poi: None, testo: format!("Mi collego a {nome}…"), nome: Some(nome), ..Radio::default() }));
            }
            match w.nome {
                Some(n) => r.io.say(&format!("collegata a {n}")),
                None if v.is_empty() => r.io.say("nessuna rete trovata"),
                None => {
                    let ora = crate::wifi::stato().filter(|s| s.collegata).map(|s| s.rete);
                    for x in &v {
                        let come = if !x.ok { "non supportata" } else if x.protetta { "con password" } else { "aperta" };
                        r.io.say(&format!("{} {}  canale {}  {} dBm  {come}", if ora.as_ref() == Some(&x.nome) { "*" } else { " " }, x.nome, x.canale, x.segnale));
                    }
                }
            }
            Ok::<_, &str>(None)
        })();
        let mut v = Vec::new();
        self.status = match fine {
            Ok(Some(n)) => {
                self.radio = Some(Radio { resto: Some(r), ..n });
                return self.radio_tick(cx);
            }
            Ok(None) => 0,
            Err(e) => {
                r.io.name = "wifi".into();
                r.io.fail(e);
                1
            }
        };
        self.riprendi(cx, r, false, &mut v);
        Some(v)
    }

    /// Le misure del sistema (docs/monitor.md), le stesse del Monitor attività.
    fn misure(&mut self, a: &[String], io: &mut Io, fore: bool) -> Result<i32, String> {
        let o = opts(&a[1..], "s", "")?;
        let cosa = match (a[0].as_str(), o.rest.first().map(String::as_str)) {
            ("monitor", c @ (None | Some("app" | "dove" | "parti" | "richieste" | "tutto"))) => c.unwrap_or("top"),
            (c @ ("ps" | "top"), None) => c,
            (c, _) => return Err(format!("uso: {}", usage(c))),
        };
        crate::misure::ganci().ok_or("questo sistema non dà ancora le sue misure")?;
        if !fore || io.input.is_some() {
            return Err("si usa all'inizio di una riga di comando: misura per un secondo".into());
        }
        let m = Misure { cosa: cosa.into(), seriale: o.has('s'), vecchia: crate::misure::testo(), prima: None };
        self.radio = Some(Radio { testo: crate::lang::tr("Misuro per un secondo…").into(), misure: Some(m), ..Radio::default() });
        Ok(0)
    }

    fn misure_tick(&mut self, cx: &mut Ctx) -> Option<Shown> {
        use haiku_monitor::{foto::{Foto, Passo}, rapporto as r};
        let t = crate::misure::testo()?;
        let m = self.radio.as_mut()?.misure.as_mut()?;
        if [&m.vecchia, &m.prima].into_iter().flatten().any(|v| Arc::ptr_eq(v, &t)) {
            return None;
        }
        let Some(prima) = m.prima.take() else {
            m.prima = Some(t);
            return None;
        };
        let p = &Passo { ora: &Foto::leggi(&t), prima: &Foto::leggi(&prima) };
        let t = match m.cosa.as_str() {
            "ps" | "app" => r::app(p),
            "dove" => r::dove(p),
            "parti" => r::parti(p),
            "richieste" => r::richieste(p),
            "tutto" => r::intero(p, &Default::default()),
            _ => r::testa(p) + "\n" + &r::app(p),
        };
        if let Some(g) = crate::misure::ganci().filter(|_| m.seriale) {
            (g.seriale)(&t);
        }
        let mut w = self.radio.take()?.resto?;
        w.io.say(t.trim_end());
        let mut v = Vec::new();
        self.status = 0;
        self.riprendi(cx, w, false, &mut v);
        Some(v)
    }

    /// Il Bluetooth va avanti: la riga dice cosa fare, e finita riprende.
    fn bt_tick(&mut self, cx: &mut Ctx) -> Option<Shown> {
        use crate::bluetooth::{self as b, Cosa, Passo};
        let w = self.radio.as_mut()?;
        let s = b::stato().filter(|_| b::acceso());
        let fine: Result<Vec<String>, String> = match s {
            None => Err("il Bluetooth si è spento".into()),
            Some(s) => match (&w.nome, &w.poi) {
                (Some(n), _) => match s.abbina.map(|a| a.1) {
                    Some(Passo::Fatto) => Ok(alloc::vec![format!("{n}: abbinato")]),
                    Some(Passo::Fallito(e)) => Err(format!("{n}: {e}")),
                    Some(p) => {
                        w.testo = p.numero().map_or(crate::lang::tr(p.testo()).into(), |x| format!("{x}  {}", crate::lang::tr(p.testo())));
                        if matches!(p, Passo::Confronta(_)) {
                            w.testo.push_str(" (rispondi in Impostazioni › Bluetooth)");
                        }
                        return None;
                    }
                    None => Err("annullato".into()),
                },
                (_, Some((nome, _))) => match s.vicini.iter().find(|d| d.nome == *nome) {
                    Some(d) if d.cosa == Cosa::Altro => Err(format!("{nome}: non sappiamo ancora usarlo")),
                    Some(d) => {
                        b::abbina(&d.id);
                        w.nome = Some(nome.clone());
                        return None;
                    }
                    None if s.cerca => return None,
                    None => Err(format!("{nome}: non si fa trovare")),
                },
                _ if s.cerca => return None,
                _ if s.vicini.is_empty() => Ok(alloc::vec!["nessun dispositivo nuovo".into()]),
                _ => Ok(s.vicini.iter().map(|d| format!("{}  {}", if d.nome.is_empty() { "?" } else { &d.nome }, crate::lang::tr(d.cosa.nome()))).collect()),
            },
        };
        let mut w = self.radio.take()?;
        if w.nome.is_some() {
            b::rispondi(false);
        }
        let mut r = w.resto.take()?;
        self.status = match fine {
            Ok(v) => {
                v.iter().for_each(|l| r.io.say(l));
                0
            }
            Err(e) => {
                r.io.name = "bluetooth".into();
                r.io.fail(&e);
                1
            }
        };
        let mut v = Vec::new();
        self.riprendi(cx, r, false, &mut v);
        Some(v)
    }

    /// `bluetooth`: gli abbinati; `cerca` e `abbina` aspettano la radio come `wifi`.
    fn bluetooth(&mut self, a: &[String], io: &mut Io, fore: bool) -> Result<i32, String> {
        use crate::bluetooth as b;
        let a: Vec<&str> = a.iter().map(String::as_str).collect();
        let s = b::stato().ok_or("nessun controller Bluetooth")?;
        let (poi, testo) = match a[..] {
            [] => {
                io.say(if b::acceso() { "acceso" } else { "spento" });
                s.abbinati.iter().for_each(|d| io.say(&format!("{} {}  {}", if d.collegato { "*" } else { " " }, d.nome, d.testo())));
                return Ok(0);
            }
            ["accendi" | "spegni"] => {
                b::accendi(a[0] == "accendi");
                return Ok(0);
            }
            ["annulla"] => {
                b::rispondi(false);
                return Ok(0);
            }
            [fai @ ("collega" | "scollega" | "dimentica"), nome] => {
                let d = s.abbinati.iter().find(|d| d.nome == nome).ok_or(format!("{nome}: non è fra gli abbinati"))?;
                match fai {
                    "dimentica" => b::dimentica(&d.id),
                    _ if !b::acceso() => return Err("è spento: «bluetooth accendi»".into()),
                    _ => b::collega(&d.id, fai == "collega"),
                }
                return Ok(0);
            }
            ["cerca"] => (None, "Cerco…"),
            ["abbina", nome] => (Some((nome.into(), String::new())), "Lo cerco: tienilo in abbinamento…"),
            ["abbina" | "dimentica" | "collega" | "scollega"] => return Err("manca il nome del dispositivo".into()),
            _ => return Err(format!("uso: {}", usage("bluetooth"))),
        };
        if !fore {
            return Err("si usa solo dalla riga di comando: la radio ci mette qualche secondo".into());
        }
        if !b::acceso() {
            return Err("è spento: «bluetooth accendi»".into());
        }
        if s.abbina.is_some_and(|x| !x.1.finito()) {
            return Err("un abbinamento è già in corso: «bluetooth annulla»".into());
        }
        b::cerca();
        self.radio = Some(Radio { poi, testo: crate::lang::tr(testo).into(), bt: true, ..Radio::default() });
        Ok(0)
    }

    /// `adb`: un telefono Android sul cavo. La riga aspetta il telefono senza fermare la scrivania.
    fn adb(&mut self, cx: &mut Ctx, a: &[String], io: &mut Io, fore: bool) -> Result<i32, String> {
        use crate::adb::{telefoni, Job, Lavoro};
        let v = telefoni();
        let a: Vec<&str> = a.iter().map(String::as_str).collect();
        let nessuno = || String::from("nessun telefono: accendi «Debug USB» nelle Opzioni sviluppatore e collega il cavo");
        let (job, dopo) = match a[..] {
            ["devices"] => {
                if v.is_empty() {
                    return Err(nessuno());
                }
                v.iter().for_each(|t| io.say(&format!("{}  {}", t.nome, crate::lang::tr(if t.collegato { "collegato" } else if t.da_autorizzare { "da autorizzare sul telefono" } else { "pronto" }))));
                return Ok(0);
            }
            ["shell", ref c @ ..] if !c.is_empty() => (Job::Shell(c.join(" ")), Dopo::Mostra),
            ["pull", f] | ["pull", f, "."] => (Job::Pull(f.into()), Dopo::Salva(f.rsplit('/').next().unwrap_or(f).into())),
            ["pull", f, qui] => {
                let dir = cx.fs.resolve(self.cwd, qui).is_some_and(|i| cx.fs.node(i).is_dir());
                let nome = if dir { format!("{}/{}", qui.trim_end_matches('/'), f.rsplit('/').next().unwrap_or(f)) } else { qui.into() };
                (Job::Pull(f.into()), Dopo::Salva(nome))
            }
            ["push", f, la] => {
                let i = self.at(cx, f)?;
                let b = bytes(cx.fs, i).ok_or(format!("{f}: non si legge"))?;
                // Una cartella del telefono, scritta con la barra in fondo.
                let la = if la.ends_with('/') { format!("{la}{}", cx.fs.node(i).name) } else { la.into() };
                (Job::Push(la, b, 0o644, crate::apps::passwords::unix(cx.time) as u32), Dopo::Mostra)
            }
            ["install", f] => {
                let b = bytes(cx.fs, self.at(cx, f)?).filter(|b| b.starts_with(b"PK")).ok_or(format!("{f}: non è un pacchetto Android"))?;
                (Job::Push(APK.into(), b, 0o644, crate::apps::passwords::unix(cx.time) as u32), Dopo::Installa(false))
            }
            _ => return Err(format!("uso: {}", usage("adb"))),
        };
        let [t] = &v[..] else { return Err(if v.is_empty() { nessuno() } else { "più di un telefono: lasciane attaccato uno".into() }) };
        if !fore {
            return Err("si usa solo dalla riga di comando: il telefono ci mette un momento".into());
        }
        if io.input.is_some() {
            return Err("non legge da «|» né da «<»: usa «adb push»".into());
        }
        let l = Lavoro::nuovo(t.id, job).ok_or("il telefono è occupato, o non risponde: stacca e riattacca il cavo")?;
        self.radio = Some(Radio { adb: Some((l, dopo)), ..Radio::default() });
        Ok(0)
    }

    /// Il telefono lavora: la riga dice a che punto è, e finita riprende.
    fn adb_tick(&mut self, cx: &mut Ctx) -> Option<Shown> {
        use crate::adb::{Job, Lavoro, Passo};
        let tr = crate::lang::tr;
        let w = self.radio.as_mut()?;
        let (l, dopo) = w.adb.as_mut()?;
        let fine = match l.passo() {
            Passo::Chiave => {
                w.testo = tr("Preparo la chiave di questo computer, solo la prima volta…").into();
                return None;
            }
            Passo::Consenso => {
                w.testo = tr("Tocca «Consenti» sul telefono").into();
                return None;
            }
            Passo::Fa(n) => {
                w.testo = if matches!(dopo, Dopo::Installa(true)) { tr("Installo…").into() } else if n < 1 << 20 { String::new() } else { human_size(n as u64) };
                return None;
            }
            Passo::Fatto(r) => r,
        };
        let id = l.id();
        let mut w = self.radio.take()?;
        let (lavoro, dopo) = w.adb.take()?;
        // Prima si lascia questo, poi se ne può cominciare un altro.
        drop(lavoro);
        let mut r = w.resto.take()?;
        r.io.name = "adb".into();
        let e = match (fine, dopo) {
            (Ok(_), Dopo::Installa(false)) => match Lavoro::nuovo(id, Job::Shell(format!("pm install -r {APK}; e=$?; rm {APK}; exit $e"))) {
                Some(l) => {
                    self.radio = Some(Radio { adb: Some((l, Dopo::Installa(true))), resto: Some(r), ..w });
                    return None;
                }
                None => Err("il telefono non risponde".into()),
            },
            (Ok(o), Dopo::Salva(f)) => {
                r.io.say(&format!("{f}: {}", human_size(o.uscita.len() as u64)));
                self.save(cx, &f, o.uscita, false).map(|_| 0)
            }
            (Ok(o), _) => {
                // I telefoni vecchi finiscono le righe con \r\n.
                r.io.out.extend(o.uscita.into_iter().filter(|&c| c != b'\r'));
                r.io.err.extend(lines(&o.errori));
                Ok(o.codice as i32)
            }
            (Err(e), _) => Err(e),
        };
        self.status = e.unwrap_or_else(|e| {
            r.io.fail(&e);
            1
        });
        let mut v = Vec::new();
        self.riprendi(cx, r, false, &mut v);
        Some(v)
    }

    /// `wifi`: la riga aspetta la radio senza fermare la scrivania.
    fn wifi(&mut self, a: &[String], fore: bool) -> Result<i32, String> {
        let a: Vec<&str> = a.iter().map(String::as_str).collect();
        let (poi, testo) = match a[..] {
            ["scollega"] => {
                crate::wifi::scollega();
                return Ok(0);
            }
            ["accendi" | "spegni"] => {
                crate::wifi::accendi(a[0] == "accendi");
                return Ok(0);
            }
            [] => (None, "Cerco le reti vicine…"),
            ["collega"] => return Err("manca il nome della rete".into()),
            ["collega", nome] => (Some((nome.into(), String::new())), "Cerco la rete…"),
            ["collega", nome, pw] => (Some((nome.into(), pw.into())), "Cerco la rete…"),
            _ => return Err(format!("uso: {}", usage("wifi"))),
        };
        if !fore {
            return Err("si usa solo dalla riga di comando: la radio ci mette qualche secondo".into());
        }
        self.radio = Some(Radio { id: crate::wifi::cerca(), poi, testo: crate::lang::tr(testo).into(), ..Radio::default() });
        Ok(0)
    }

    fn go(&self, end: &str) -> bool {
        match end {
            "&&" => self.status == 0,
            "||" => self.status != 0,
            _ => true,
        }
    }

    /// `a | b && c ; d`: esegue e mette in `sink` quello che scrive.
    fn list(&mut self, cx: &mut Ctx, line: &str, tty: bool, fore: bool, sink: &mut Shown) {
        match lex(line) {
            Ok(t) => self.toks(cx, &t, true, tty, fore, sink),
            Err(e) => {
                self.status = 2;
                sink.push((e, true));
            }
        }
    }

    /// `go` falso: il primo comando si salta (`falso && a ; b`).
    fn toks(&mut self, cx: &mut Ctx, mut toks: &[Tok], mut go: bool, tty: bool, fore: bool, sink: &mut Shown) {
        while !toks.is_empty() {
            let k = toks.iter().position(is_end).unwrap_or(toks.len());
            let end = if let Some(Tok::Op(o)) = toks.get(k) { *o } else { ";" };
            let (cmd, rest) = (&toks[..k], toks.get(k + 1..).unwrap_or(&[]));
            if cmd.is_empty() {
                self.status = 2;
                return sink.push(("comando non completo".into(), true));
            }
            if go {
                let stages = cmd.split(|t| *t == Tok::Op("|")).map(<[Tok]>::to_vec).collect();
                match self.pipeline(cx, stages, None, tty, fore, sink) {
                    Ok(false) => {}
                    Ok(true) => {
                        return self.ferma(rest.to_vec(), end);
                    }
                    Err(e) => {
                        self.status = 2;
                        return sink.push((e, true));
                    }
                }
            }
            (go, toks) = (self.go(end), rest);
        }
    }

    /// Una catena `a | b | c`. Vero se si è fermata ad aspettare un programma Linux (`wait`).
    fn pipeline(&mut self, cx: &mut Ctx, stages: Vec<Vec<Tok>>, mut input: Option<Vec<u8>>, tty: bool, fore: bool, sink: &mut Shown) -> Result<bool, String> {
        for (k, st) in stages.iter().enumerate() {
            let (mut words, mut red) = (Vec::new(), Red { to: None, to_err: None, merge: false, last: k + 1 == stages.len() });
            // Alias solo sulla prima parola, una volta.
            let head = st.iter().find_map(|t| if let Tok::W(w) = t { self.alias.get(w) } else { None }).filter(|_| matches!(st.first(), Some(Tok::W(w)) if self.alias.contains_key(w)));
            let st: Vec<Tok> = match head {
                Some(a) => lex(a)?.into_iter().chain(st[1..].iter().cloned()).collect(),
                None => st.to_vec(),
            };
            let mut it = st.into_iter();
            while let Some(t) = it.next() {
                match t {
                    Tok::W(w) => words.push(w),
                    Tok::Op("2>&1") => red.merge = true,
                    Tok::Op(op) => {
                        let Some(Tok::W(w)) = it.next() else { return Err(format!("{op}: manca il file")) };
                        let f = self.expand(cx, &w)?.join(" ");
                        match op {
                            "<" => {
                                let id = self.at(cx, &f)?;
                                input = Some(bytes(cx.fs, id).ok_or(format!("{f}: non si legge come testo"))?);
                            }
                            "2>" | "2>>" => red.to_err = Some((f, op == "2>>")),
                            _ => {
                                red.merge |= op == "&>";
                                red.to = Some((f, op == ">>"));
                            }
                        }
                    }
                }
            }
            let mut io = Io { input: input.take(), out: Vec::new(), err: Vec::new(), tty: tty && red.last && red.to.is_none(), name: String::new(), fore };
            self.command(cx, &words, &mut io)?;
            let run = self.started.take();
            if run.is_some() || self.radio.as_ref().is_some_and(|r| r.resto.is_none()) {
                let resto = Resto { io, red, tty, stages: stages[k + 1..].to_vec(), rest: Vec::new(), end: ";" };
                match (run, &mut self.radio) {
                    (Some(run), _) => self.wait = Some(Wait { run, told: false, pieno: false, resto }),
                    (None, Some(r)) => r.resto = Some(resto),
                    (None, None) => {}
                }
                return Ok(true);
            }
            input = self.finish(cx, io, red, sink)?;
        }
        Ok(false)
    }

    /// Il programma principale dell'app `n`, per la sua finestra: vede solo le sue cose e i file `dati`.
    pub fn app(&mut self, cx: &mut Ctx, n: u8, dati: &[Id]) -> Result<(), String> {
        let a = crate::pacchetti::app(n).ok_or("l'app non c'è più")?;
        let nome = a.entry.rsplit('/').next().unwrap_or("").to_string();
        let args: Vec<String> = core::iter::once(nome.clone()).chain(dati.iter().map(|&i| cx.fs.path(i))).collect();
        let run = Run::app(cx.fs, n, &a.entry, dati, &args, &self.env(cx, crate::linux::CASA, crate::linux::CASA), crate::linux::CASA, Some(self.size), None)?;
        let io = Io { input: None, out: Vec::new(), err: Vec::new(), tty: true, name: nome, fore: true };
        self.wait = Some(Wait { run, told: false, pieno: false, resto: Resto { io, red: Red { to: None, to_err: None, merge: false, last: true }, tty: true, stages: Vec::new(), rest: Vec::new(), end: ";" } });
        Ok(())
    }

    /// Le variabili di un programma Linux.
    fn env(&self, cx: &Ctx, home: &str, cwd: &str) -> Vec<(String, String)> {
        let mut env = ambiente(cx.fs, home, cwd);
        for (k, v) in self.vars.iter().filter(|v| is_name(v.0)) {
            env.retain(|e| e.0 != *k);
            env.push((k.clone(), v.clone()));
        }
        env
    }

    /// Fine di uno stadio: redirezioni, e quello che resta va nel prossimo o in `sink`.
    fn finish(&mut self, cx: &mut Ctx, mut io: Io, red: Red, sink: &mut Shown) -> Result<Option<Vec<u8>>, String> {
        if red.merge {
            for e in core::mem::take(&mut io.err) {
                io.say(&e);
            }
        }
        if let Some((f, add)) = red.to_err {
            let e = io.err.drain(..).map(|e| e + "\n").collect::<String>();
            self.save(cx, &f, e.into_bytes(), add)?;
        }
        if let Some((f, add)) = red.to {
            self.save(cx, &f, core::mem::take(&mut io.out), add)?;
        }
        let mut next = None;
        if red.last {
            if !io.out.is_empty() {
                sink.push((text(&io.out), false));
            }
        } else {
            next = Some(io.out);
        }
        sink.extend(io.err.into_iter().map(|e| (e, true)));
        Ok(next)
    }

    /// Un comando: prima le assegnazioni `NOME=valore`, che senza comando restano.
    fn command(&mut self, cx: &mut Ctx, raw: &[String], io: &mut Io) -> Result<(), String> {
        let set = |w: &String| w.split_once('=').filter(|(n, _)| is_name(n)).map(|(n, v)| (n.to_string(), v.to_string()));
        let n = raw.iter().take_while(|w| set(w).is_some()).count();
        let keep = self.vars.clone();
        for (k, v) in raw[..n].iter().filter_map(set) {
            let v = self.expand(cx, &v)?.join(" ");
            self.vars.insert(k, v);
        }
        let mut a = Vec::new();
        for w in &raw[n..] {
            a.extend(self.expand(cx, w)?);
        }
        if a.is_empty() {
            self.status = 0;
            return Ok(());
        }
        self.simple(cx, &a, io);
        if n > 0 {
            self.vars = keep;
        }
        Ok(())
    }

    fn simple(&mut self, cx: &mut Ctx, a: &[String], io: &mut Io) {
        let outer = core::mem::replace(&mut io.name, a[0].clone());
        let fore = core::mem::take(&mut io.fore);
        let r = match self.program(cx, &a[0]) {
            Some(p) => self.launch(cx, p, a, io, fore),
            None if a[0] == "wifi" => self.wifi(&a[1..], fore),
            None if a[0] == "bluetooth" => self.bluetooth(&a[1..], io, fore),
            None if a[0] == "adb" => self.adb(cx, &a[1..], io, fore),
            None if a[0] == "thunderbolt" => thunderbolt(&a[1..], io),
            None if matches!(a[0].as_str(), "monitor" | "ps" | "top") => self.misure(a, io, fore),
            None => self.cmd(cx, &a[0], &a[1..], io),
        };
        self.status = r.unwrap_or_else(|e| {
            io.fail(&e);
            1
        });
        io.name = outer;
    }

    /// `./programma`, se è un programma Linux o Windows, o il comando di un'app installata. I comandi del Terminale
    /// vengono prima, a meno che l'app si chiami proprio così.
    fn program(&self, cx: &Ctx, name: &str) -> Option<Prog> {
        if name.contains('/') {
            let i = cx.fs.resolve(self.cwd, name)?;
            return matches!(&cx.fs.node(i).kind, Kind::Office(b) if b.starts_with(b"\x7fELF") || b.starts_with(b"MZ") || haiku_cushion::is_mac(b)).then_some(Prog::File(i));
        }
        let (n, p) = crate::pacchetti::comando(cx.fs, name)?;
        let suo = || crate::pacchetti::app(n).is_some_and(|a| a.entry == p);
        let fissi = ["cd", "exit", "alias", "unalias", "export", "unset", "history", "help", "clear", "apt"];
        (CMDS.iter().all(|c| c.0 != name) || suo() && !fissi.contains(&name)).then_some(Prog::App(n, p))
    }

    /// Avvia un programma Linux. Con `fore` la riga lo aspetta senza fermare la scrivania; altrimenti
    /// deve finire in fretta. Vede la cartella in cui si è e i file scritti nella riga, nient'altro.
    fn launch(&mut self, cx: &mut Ctx, p: Prog, a: &[String], io: &mut Io, fore: bool) -> Result<i32, String> {
        // Ha le finestre: si apre come dal dock, o come il suo file.
        if let Some(r) = match &p {
            Prog::App(n, _) if crate::pacchetti::app(*n).is_some_and(|a| a.window.is_some()) => {
                let (k, file) = (AppKind::Pkg(*n), |x: &String| cx.fs.resolve(self.cwd, x));
                Some(match &a[1..] {
                    [] => Req::Launch(k),
                    [x] if file(x).is_some() => Req::OpenWith(k, file(x).unwrap_or(0)),
                    // Opzioni e indirizzi com'erano scritti, i file col loro percorso intero.
                    v => Req::To(k, v.iter().map(|x| file(x).map_or(x.clone(), |f| cx.fs.path(f))).collect::<Vec<_>>().join("\0")),
                })
            }
            Prog::File(i) if crate::exe::con_finestre(cx.fs, *i) => Some(Req::Open(*i)),
            _ => None,
        } {
            cx.reqs.push(r);
            return Ok(0);
        }
        let (home, cwd) = (cx.fs.path(cx.fs.home), cx.fs.path(self.cwd));
        let monta: Vec<Id> = core::iter::once(self.cwd).chain(a[1..].iter().filter_map(|x| cx.fs.resolve(self.cwd, x))).collect();
        let tty = (io.tty && fore).then_some(self.size);
        // Senza tastiera e senza niente da leggere, l'ingresso è vuoto.
        let input = io.input.take().or_else(|| tty.is_none().then(Vec::new));
        let mut run = match p {
            Prog::App(n, path) => Run::app(cx.fs, n, &path, &monta, a, &self.env(cx, crate::linux::CASA, &cwd), &cwd, tty, input)?,
            Prog::File(p) => {
                let mut root = Root::new(&cx.fs.node(cx.fs.home).name, &home);
                monta.iter().chain([&p]).for_each(|&i| root.mount(cx.fs, i));
                let path = cx.fs.path(p);
                Run::start(cx.fs, root, crate::linux::TERMINALE, &path, a, &self.env(cx, &home, &cwd), &cwd, tty, input)?
            }
        };
        if fore {
            self.started = Some(run);
            return Ok(0);
        }
        // Di più bloccherebbe lo schermo.
        let c = run.finish(cx.fs, 2_000_000_000).ok_or("ci mette troppo: qui dentro un programma ha due secondi, da solo quanto vuole")?;
        io.out.append(&mut run.out);
        io.err.extend(lines(&run.err));
        Ok(c)
    }

    /// Uscita di `line`, per `$(...)`.
    fn capture(&mut self, cx: &mut Ctx, line: &str) -> Result<String, String> {
        if self.depth >= 8 {
            return Err("troppi comandi annidati".into());
        }
        self.depth += 1;
        let mut v = Vec::new();
        self.list(cx, line, false, false, &mut v);
        self.depth -= 1;
        match v.iter().find(|x| x.1) {
            Some(e) => Err(e.0.clone()),
            None => Ok(v.into_iter().map(|x| x.0).collect::<String>().trim_end_matches('\n').into()),
        }
    }

    fn var(&self, cx: &Ctx, n: &str) -> String {
        match n {
            "?" => self.status.to_string(),
            "HOME" => cx.fs.path(cx.fs.home),
            "PWD" => cx.fs.path(self.cwd),
            "USER" => cx.fs.node(cx.fs.home).name.clone(),
            "SHELL" => "haiku".into(),
            _ => self.vars.get(n).cloned().unwrap_or_default(),
        }
    }

    /// Una parola com'è scritta diventa zero, una o più parole.
    fn expand(&mut self, cx: &mut Ctx, raw: &str) -> Result<Vec<String>, String> {
        let c: Vec<char> = raw.chars().collect();
        let mut words: Vec<Vec<(char, bool)>> = Vec::new();
        let mut cur: Option<Vec<(char, bool)>> = None;
        let (mut i, mut dq) = (0, false);
        while i < c.len() {
            let x = c[i];
            i += 1;
            match x {
                '\'' if !dq => {
                    let e = i + c[i..].iter().position(|&k| k == '\'').unwrap_or(c.len() - i);
                    cur.get_or_insert_default().extend(c[i..e].iter().map(|&k| (k, false)));
                    i = e + 1;
                }
                '"' => {
                    dq = !dq;
                    cur.get_or_insert_default();
                }
                '\\' if i < c.len() && (!dq || "$`\"\\".contains(c[i])) => {
                    cur.get_or_insert_default().push((c[i], false));
                    i += 1;
                }
                '~' if i == 1 && matches!(c.get(1), None | Some('/')) => cur.get_or_insert_default().extend(cx.fs.path(cx.fs.home).chars().map(|k| (k, false))),
                '$' if c.get(i).is_some_and(|k| k.is_alphanumeric() || "_{(?#@".contains(*k)) => {
                    let v = if c[i] == '(' {
                        let e = paren(&c, i)?;
                        let inner: String = c[i + 1..e - 1].iter().collect();
                        i = e;
                        match inner.strip_prefix('(').and_then(|s| s.strip_suffix(')')) {
                            Some(m) => {
                                // Nei conti i nomi valgono anche senza `$`.
                                let mut s = String::new();
                                for w in split_names(m) {
                                    s.push_str(&if is_name(&w) { Some(self.var(cx, &w)).filter(|v| !v.is_empty()).unwrap_or("0".into()) } else { w.replace('$', "") });
                                }
                                arith(&s)?.to_string()
                            }
                            None => self.capture(cx, &inner)?,
                        }
                    } else {
                        let s = i + (c[i] == '{') as usize;
                        let mut e = s;
                        while e < c.len() && (c[e].is_alphanumeric() || c[e] == '_') {
                            e += 1;
                        }
                        e = e.max((s + 1).min(c.len()));
                        i = e + (c.get(e) == Some(&'}') && s != i) as usize;
                        let n: String = c[s..e].iter().collect();
                        self.var(cx, &n)
                    };
                    if dq {
                        cur.get_or_insert_default().extend(v.chars().map(|k| (k, false)));
                    } else {
                        for k in v.chars() {
                            if k.is_whitespace() {
                                words.extend(cur.take());
                            } else {
                                cur.get_or_insert_default().push((k, "*?[".contains(k)));
                            }
                        }
                    }
                }
                _ => cur.get_or_insert_default().push((x, !dq && "*?[]".contains(x))),
            }
        }
        words.extend(cur);
        let mut out = Vec::new();
        for w in words {
            let hits = if w.iter().any(|k| k.1) { self.glob(cx.fs, &w) } else { Vec::new() };
            if hits.is_empty() { out.push(w.iter().map(|k| k.0).collect()) } else { out.extend(hits) }
        }
        Ok(out)
    }

    /// I percorsi che combaciano col modello, in ordine.
    fn glob(&self, fs: &Fs, w: &[(char, bool)]) -> Vec<String> {
        let abs = w[0].0 == '/';
        let mut at = vec![(if abs { crate::fs::ROOT } else { self.cwd }, String::from(if abs { "/" } else { "" }))];
        for part in w.split(|k| k.0 == '/').filter(|p| !p.is_empty()) {
            let name: String = part.iter().map(|k| k.0).collect();
            let mut next = Vec::new();
            for (d, pre) in at {
                let sep = if pre.is_empty() || pre.ends_with('/') { "" } else { "/" };
                if !part.iter().any(|k| k.1) {
                    next.extend(fs.resolve(d, &name).map(|i| (i, format!("{pre}{sep}{name}"))));
                } else if fs.node(d).is_dir() {
                    for i in fs.sorted_ex(d, Sort::Name, false, name.starts_with('.')) {
                        let n = &fs.node(i).name;
                        if wild(part, &n.chars().collect::<Vec<_>>()) {
                            next.push((i, format!("{pre}{sep}{n}")));
                        }
                    }
                }
            }
            at = next;
        }
        at.into_iter().map(|x| x.1).collect()
    }

    fn at(&self, cx: &Ctx, p: &str) -> Result<Id, String> {
        cx.fs.resolve(self.cwd, p).ok_or(format!("{p}: file o cartella inesistente"))
    }

    /// Cartella e nome di un percorso da creare.
    fn place<'p>(&self, cx: &Ctx, p: &'p str) -> Result<(Id, &'p str), String> {
        let p = p.trim_end_matches('/');
        let (d, n) = p.rsplit_once('/').map_or((".", p), |(d, n)| (if d.is_empty() { "/" } else { d }, n));
        let dir = self.at(cx, d)?;
        if !cx.fs.node(dir).is_dir() || n.is_empty() || n == "." || n == ".." {
            return Err(format!("{p}: percorso non valido"));
        }
        guard(cx, dir)?;
        Ok((dir, n))
    }

    fn save(&self, cx: &mut Ctx, p: &str, data: Vec<u8>, append: bool) -> Result<(), String> {
        if p == "/dev/null" {
            return Ok(());
        }
        let now = cx.now_min;
        match cx.fs.resolve(self.cwd, p) {
            Some(i) if cx.fs.node(i).is_dir() => return Err(format!("{p}: è una cartella")),
            Some(i) => {
                guard(cx, i)?;
                let mut all = if append { bytes(cx.fs, i).ok_or(format!("{p}: non si legge come testo"))? } else { Vec::new() };
                all.extend(data);
                let n = cx.fs.node_mut(i);
                (n.size, n.mtime) = (all.len() as u64, now);
                n.kind = match (&n.kind, String::from_utf8(all)) {
                    (Kind::Rich(_), Ok(t)) => Kind::Rich(t),
                    (_, Ok(t)) => kind_for(&n.name.clone(), t.into_bytes()),
                    (_, Err(e)) => Kind::Office(e.into_bytes()),
                };
            }
            None => {
                let (d, n) = self.place(cx, p)?;
                let size = data.len() as u64;
                cx.fs.add(d, n, kind_for(n, data), size, now);
            }
        }
        Ok(())
    }

    /// I file dati, o l'ingresso se non ce ne sono (`-` vale l'ingresso). Quelli che mancano sono errori
    /// a parte: gli altri si leggono.
    fn read(&self, cx: &Ctx, rest: &[String], io: &mut Io) -> Result<Vec<(String, Vec<u8>)>, String> {
        if rest.is_empty() {
            return io.input.take().map(|i| vec![(String::new(), i)]).ok_or("manca il file".into());
        }
        let mut v = Vec::new();
        for p in rest {
            if p == "-" {
                v.push((p.clone(), io.input.take().unwrap_or_default()));
                continue;
            }
            match self.at(cx, p) {
                Ok(i) if cx.fs.node(i).is_dir() => io.fail(&format!("{p}: è una cartella")),
                Ok(i) => match bytes(cx.fs, i) {
                    Some(b) => v.push((p.clone(), b)),
                    None => io.fail(&format!("{p}: file senza contenuto leggibile")),
                },
                Err(e) => io.fail(&e),
            }
        }
        Ok(v)
    }

    /// Tutte le righe dei file, di seguito.
    fn all(&self, cx: &Ctx, rest: &[String], io: &mut Io) -> Result<Vec<String>, String> {
        Ok(self.read(cx, rest, io)?.iter().flat_map(|f| lines(&f.1)).collect())
    }

    /// `apt install` prepara l'app con l'officina: la riga finisce subito, il Terminale segue il lavoro.
    fn apt(&mut self, cx: &mut Ctx, a: &[String], io: &mut Io) -> Result<i32, String> {
        let nomi: Vec<String> = a.iter().skip(1).filter(|x| !x.starts_with('-')).cloned().collect();
        match a.first().map(|x| x.as_str()) {
            Some("install" | "reinstall") if !nomi.is_empty() => {
                if self.officina.is_some() || self.depth > 0 {
                    return Err("un'installazione alla volta, da sola".into());
                }
                self.in_fila = nomi;
                self.prossima(cx).map(|_| 0)
            }
            Some("remove" | "purge") if !nomi.is_empty() => {
                for n in nomi {
                    let (f, _) = ["linux", "windows", "mac"].iter().find_map(|o| crate::pacchetti::installata(cx.fs, &format!("{o}.{}", crate::officina::id(&n)))).ok_or(format!("{n}: non è installato"))?;
                    cx.fs.trash_it(f)?;
                    io.say(&format!("{n}: {}", crate::lang::tr("nel Cestino")));
                }
                Ok(0)
            }
            _ => Err(format!("uso: {}", usage("apt"))),
        }
    }

    /// Comincia a preparare il prossimo di `in_fila`. Falso se non ce ne sono più.
    pub fn prossima(&mut self, cx: &mut Ctx) -> Result<bool, String> {
        self.officina = None;
        if self.in_fila.is_empty() {
            return Ok(false);
        }
        let n = self.in_fila.remove(0);
        let file = if (crate::officina::pacchetto(&n) || crate::officina::archivio(&n)) && !crate::officina::link(&n) { Some(self.at(cx, &n)?) } else { None };
        self.officina = Some(Officina::nuova(cx.fs, &n, file)?);
        Ok(true)
    }

    fn script(&mut self, cx: &mut Ctx, a: &[String], io: &mut Io) -> Result<i32, String> {
        let src = self.read(cx, &a[..a.len().min(1)], io)?.pop().ok_or("manca il file")?.1;
        if self.depth >= 8 {
            return Err("troppi script annidati".into());
        }
        let keep = self.vars.clone();
        for (i, v) in a.iter().enumerate() {
            self.vars.insert(i.to_string(), v.clone());
        }
        self.vars.insert("#".into(), a.len().saturating_sub(1).to_string());
        self.vars.insert("@".into(), a.get(1..).unwrap_or(&[]).join(" "));
        self.depth += 1;
        let mut v = Vec::new();
        for l in lines(&src) {
            let w = l.split_whitespace().next().unwrap_or("");
            if ["if", "for", "while", "until", "case", "do", "done", "then", "else", "fi", "function"].contains(&w) {
                v.push((format!("{w}: gli script hanno solo comandi in fila"), true));
                self.status = 2;
                break;
            }
            self.list(cx, &l, false, false, &mut v);
        }
        self.depth -= 1;
        self.vars = keep;
        for (s, e) in v {
            if e { io.err.push(s) } else { io.out.extend(s.into_bytes()) }
        }
        Ok(self.status)
    }

    fn cmd(&mut self, cx: &mut Ctx, name: &str, a: &[String], io: &mut Io) -> Result<i32, String> {
        let now = cx.now_min;
        let need = |n: usize| if a.len() < n { Err(format!("uso: {}", usage(name))) } else { Ok(()) };
        match name {
            "true" | ":" => {}
            "false" => return Ok(1),
            "exit" | "logout" => cx.reqs.push(Req::CloseMe),
            "clear" => self.wipe = true,
            "help" => {
                let n: Vec<&str> = CMDS.iter().map(|c| c.0).collect();
                for r in n.chunks(9) {
                    io.say(&r.iter().map(|c| format!("{c:<10}")).collect::<String>());
                }
                io.say("man comando: come si usa. Catene: a | b, a > file, a && b, $(a), *.txt");
            }
            "apt" | "apt-get" => return self.apt(cx, a, io),
            "man" | "which" | "type" => {
                need(1)?;
                for c in a {
                    if let Some(Prog::App(n, _)) = self.program(cx, c) {
                        io.say(&format!("{c}: {} {}", crate::lang::tr("comando dell'app"), crate::pacchetti::nome(n)));
                        continue;
                    }
                    match CMDS.iter().find(|x| x.0 == c) {
                        Some(x) if name == "man" => io.say(x.1),
                        Some(_) => io.say(&format!("{c}: comando del Terminale")),
                        None => match self.alias.get(c) {
                            Some(v) => io.say(&format!("{c}: alias di «{v}»")),
                            None => return Err(format!("{c}: non c'è")),
                        },
                    }
                }
            }
            "history" => {
                for (i, l) in self.hist.iter().enumerate() {
                    io.say(&format!("{:4}  {l}", i + 1));
                }
            }
            "alias" | "export" | "unalias" | "unset" => {
                let al = name.ends_with("alias");
                let map = if al { &mut self.alias } else { &mut self.vars };
                if a.is_empty() {
                    for (k, v) in map.iter() {
                        io.say(&format!("{k}={v}"));
                    }
                }
                for x in a {
                    match x.split_once('=') {
                        Some((k, v)) if !name.starts_with("un") => drop(map.insert(k.into(), v.into())),
                        None if name.starts_with("un") => drop(map.remove(x)),
                        None if al => io.say(&format!("{x}={}", map.get(x).ok_or(format!("{x}: non c'è"))?)),
                        _ => {}
                    }
                }
            }
            "env" | "printenv" if a.is_empty() => {
                for k in ["HOME", "PWD", "SHELL", "USER"] {
                    io.say(&format!("{k}={}", self.var(cx, k)));
                }
                for (k, v) in self.vars.iter().filter(|x| is_name(x.0)) {
                    io.say(&format!("{k}={v}"));
                }
            }
            "printenv" => io.say(&self.var(cx, &a[0])),
            "env" => {
                self.command(cx, &a.iter().map(|x| quote(x)).collect::<Vec<_>>(), io)?;
                return Ok(self.status);
            }
            "sh" | "bash" if a.first().is_some_and(|x| x == "-c") => {
                need(2)?;
                let mut v = Vec::new();
                self.list(cx, &a[1], false, false, &mut v);
                for (s, e) in v {
                    if e { io.err.push(s) } else { io.out.extend(s.into_bytes()) }
                }
                return Ok(self.status);
            }
            "sh" | "bash" | "source" | "." => {
                need(1)?;
                return self.script(cx, a, io);
            }
            "pwd" => io.say(&cx.fs.path(self.cwd)),
            "cd" => {
                let t = a.first().map_or("~", |s| s.as_str());
                let d = if t == "-" { self.old } else { self.at(cx, t)? };
                if !cx.fs.exists(d) || !cx.fs.node(d).is_dir() {
                    return Err(format!("{t}: non è una cartella"));
                }
                (self.old, self.cwd) = (self.cwd, d);
                if t == "-" {
                    io.say(&cx.fs.path(d));
                }
            }
            "whoami" | "groups" | "id" | "hostname" => {
                let (u, adm) = (cx.fs.node(cx.fs.home).name.clone(), if cx.user.1 { "admin" } else { "users" });
                io.say(&match name {
                    "whoami" => u,
                    "groups" => adm.into(),
                    "hostname" => "haiku".into(),
                    _ => format!("utente={u} gruppo={adm}"),
                });
            }
            "uname" => {
                let o = opts(a, "asnrmpo", "")?;
                let arch = crate::sysinfo::get().map_or("", |h| h.arch).to_lowercase().replace("x86-64", "x86_64");
                let arch = if arch.is_empty() { "sconosciuta" } else { &arch };
                let all = [('s', "HaikuOS"), ('n', "haiku"), ('r', "0.4"), ('m', arch)];
                let v: Vec<&str> = all.iter().filter(|x| o.has('a') || o.has(x.0) || (o.f.is_empty() && x.0 == 's')).map(|x| x.1).collect();
                io.say(&v.join(" "));
            }
            "kill" => {
                need(1)?;
                use haiku_monitor::foto::{Foto, Tipo, APP_FIN};
                let f = crate::misure::testo().map(|t| Foto::leggi(&t));
                // I segnali di Unix qui sono uno solo: si ferma.
                for n in a.iter().filter(|n| !n.starts_with('-')) {
                    let id: u32 = n.parse().map_err(|_| format!("{n}: non è il numero di una finestra"))?;
                    if f.as_ref().is_some_and(|f| !f.di(Tipo::App).any(|x| x.n(APP_FIN) == Some(id as u64))) {
                        return Err(format!("{n}: nessuna app ha questo numero, li dice «ps»"));
                    }
                    cx.reqs.push(Req::Finestra(id, 1));
                }
            }
            "nproc" | "free" | "lscpu" => {
                let h = crate::sysinfo::get().ok_or("la macchina non si descrive")?;
                io.say(&match name {
                    "nproc" => h.cores.to_string(),
                    "free" => format!("Memoria: {} MB in tutto", h.ram_mb),
                    _ => format!("Architettura: {}\nProcessore:   {}\nDettagli:     {}\nCore:         {}", h.arch, h.cpu, h.cpu_detail, h.cores),
                });
            }
            "ip" | "ifconfig" => {
                let s = crate::net::schede();
                if s.is_empty() {
                    return Err("nessuna rete collegata".into());
                }
                for c in s {
                    io.say(&format!("{}  {}  router {}", c.nome, crate::net::ip(c.ip), c.router.map_or("-".into(), crate::net::ip)));
                }
            }
            "vpn" => {
                use crate::vpn;
                match a.first().map(String::as_str) {
                    Some("importa") => {
                        let f = self.read(cx, &a[1..], io)?;
                        let (nome, b) = f.first().ok_or("manca il file")?;
                        let t = core::str::from_utf8(b).map_err(|_| "non è una configurazione WireGuard")?;
                        vpn::importa(nome.rsplit('/').next().unwrap_or(nome), t)?;
                    }
                    Some("togli") => vpn::togli(),
                    Some("su") => vpn::accendi(true),
                    Some("giù" | "giu") => vpn::accendi(false),
                    Some("tutto") if vpn::get().is_some_and(|v| !v.conf.intera()) => return Err("questa VPN non porta a tutta internet".into()),
                    Some("tutto") => vpn::set_tutto(true),
                    Some("scelte") => vpn::set_tutto(false),
                    None => {}
                    Some(x) => return Err(format!("non conosco «{x}»: su, giù, tutto, scelte, importa, togli")),
                }
                match vpn::get() {
                    Some(v) => io.say(&format!("{}  {}:{}  {}\n{}\n{}", v.nome, v.conf.endpoint.0, v.conf.endpoint.1, vpn::descrivi(), vpn::dove(&v.conf), if vpn::tutto() { "per tutte le app" } else { "per le app che la scelgono e per le sue reti" })),
                    None => io.say("nessuna VPN: vpn importa file.conf"),
                }
            }
            "uptime" => {
                let m = cx.now_ms / 60_000;
                io.say(&format!("acceso da {} h {:02} min", m / 60, m % 60));
            }
            "date" => {
                let t = &cx.time;
                let wd = crate::desk::weekday(t.year, t.month, t.day);
                let (month, day) = (crate::fs::MONTHS_LONG[(t.month as usize).clamp(1, 12) - 1], crate::desk::WEEKDAYS_LONG[wd]);
                let Some(f) = a.first() else {
                    io.say(&format!("{day} {} {month} {}, {:02}:{:02}:{:02}", t.day, t.year, t.hour, t.min, t.sec));
                    return Ok(0);
                };
                let f = f.strip_prefix('+').ok_or("la data si cambia nelle Impostazioni")?;
                let (mut o, mut it) = (String::new(), f.chars());
                while let Some(c) = it.next() {
                    if c != '%' {
                        o.push(c);
                        continue;
                    }
                    let k = it.next().unwrap_or('%');
                    o.push_str(&match k {
                        'Y' => t.year.to_string(),
                        'y' => format!("{:02}", t.year % 100),
                        'm' => format!("{:02}", t.month),
                        'd' => format!("{:02}", t.day),
                        'H' => format!("{:02}", t.hour),
                        'M' => format!("{:02}", t.min),
                        'S' => format!("{:02}", t.sec),
                        'F' => format!("{}-{:02}-{:02}", t.year, t.month, t.day),
                        'T' => format!("{:02}:{:02}:{:02}", t.hour, t.min, t.sec),
                        'B' => month.into(),
                        'A' => day.into(),
                        'u' => if wd == 0 { 7 } else { wd }.to_string(),
                        // Secondi dal 1970: il 1/1/2026 è il giorno 20454.
                        's' => (20454 * 86400 + crate::fs::mins_of(t.day, t.month - 1, t.year, t.hour, t.min) as u64 * 60 + t.sec as u64).to_string(),
                        '%' => "%".into(),
                        _ => return Err(format!("%{k} non gestito")),
                    });
                }
                io.say(&o);
            }
            "cal" => {
                let n = |i: usize, d: u32| a.get(i).map_or(Ok(d), |x| x.parse().map_err(|_| format!("numero non valido: {x}")));
                let (m, y) = (n(0, cx.time.month)?, n(1, cx.time.year)?);
                if !(1..=12).contains(&m) || !(1..=9999).contains(&y) {
                    return Err("mese da 1 a 12, poi anno".into());
                }
                let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
                let days = [31, 28 + leap as u32, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31][m as usize - 1];
                io.say(&format!("{:^20}", format!("{} {y}", crate::fs::MONTHS_LONG[m as usize - 1])));
                io.say("lu ma me gi ve sa do");
                let first = (crate::desk::weekday(y, m, 1) + 6) % 7;
                let cells: Vec<String> = (0..first).map(|_| "  ".into()).chain((1..=days).map(|d| format!("{d:2}"))).collect();
                for w in cells.chunks(7) {
                    io.say(&w.join(" "));
                }
            }
            "echo" => {
                let k = a.iter().take_while(|x| matches!(x.as_str(), "-n" | "-e" | "-ne" | "-en")).count();
                let (f, s) = (a[..k].concat(), a[k..].join(" "));
                let s = if f.contains('e') { unescape(&s) } else { s };
                if f.contains('n') { io.out.extend(s.into_bytes()) } else { io.say(&s) }
            }
            "printf" => {
                need(1)?;
                printf(&unescape(&a[0]), &a[1..], &mut io.out)?;
            }
            "yes" => {
                let s = if a.is_empty() { "y".into() } else { a.join(" ") };
                (0..10_000).for_each(|_| io.say(&s));
            }
            "seriale" => {
                let v: Vec<&str> = a.iter().map(String::as_str).collect();
                io.out.extend(crate::seriali::comando(&v).ok_or_else(|| format!("uso: {}", usage(name)))??);
            }
            "seq" => {
                let n: Vec<i64> = a.iter().map(|x| x.parse().map_err(|_| format!("numero non valido: {x}"))).collect::<Result<_, _>>()?;
                let (s, st, e) = match n[..] {
                    [e] => (1, 1, e),
                    [s, e] => (s, 1, e),
                    [s, st, e] if st != 0 => (s, st, e),
                    _ => return Err(format!("uso: {}", usage(name))),
                };
                let (mut i, mut k) = (s, 0);
                while if st > 0 { i <= e } else { i >= e } {
                    io.say(&i.to_string());
                    (i, k) = (i.saturating_add(st), k + 1);
                    if k > 1_000_000 {
                        return Err("troppi numeri".into());
                    }
                }
            }
            "test" | "[" => {
                let a = if name == "[" { a.strip_suffix(&["]".to_string()]).ok_or("manca ]")? } else { a };
                let s: Vec<&str> = a.iter().map(|x| x.as_str()).collect();
                let (neg, s) = if s.first() == Some(&"!") { (true, &s[1..]) } else { (false, &s[..]) };
                let int = |x: &str| x.parse::<i64>().map_err(|_| format!("numero non valido: {x}"));
                let node = |p: &str| cx.fs.resolve(self.cwd, p).filter(|_| !p.is_empty());
                let r = match *s {
                    [] => false,
                    [x] => !x.is_empty(),
                    ["-n", x] => !x.is_empty(),
                    ["-z", x] => x.is_empty(),
                    ["-e", p] => node(p).is_some(),
                    ["-d", p] => node(p).is_some_and(|i| cx.fs.node(i).is_dir()),
                    ["-f", p] => node(p).is_some_and(|i| !cx.fs.node(i).is_dir()),
                    ["-s", p] => node(p).is_some_and(|i| cx.fs.size(i) > 0),
                    [x, "=" | "==", y] => x == y,
                    [x, "!=", y] => x != y,
                    [x, "-eq", y] => int(x)? == int(y)?,
                    [x, "-ne", y] => int(x)? != int(y)?,
                    [x, "-lt", y] => int(x)? < int(y)?,
                    [x, "-le", y] => int(x)? <= int(y)?,
                    [x, "-gt", y] => int(x)? > int(y)?,
                    [x, "-ge", y] => int(x)? >= int(y)?,
                    _ => return Err("condizione non gestita".into()),
                };
                return Ok((r == neg) as i32);
            }
            "expr" => {
                need(1)?;
                let v = arith(&a.join(" "))?;
                io.say(&v.to_string());
                return Ok((v == 0) as i32);
            }
            "bc" => {
                for l in self.all(cx, a, io)?.iter().filter(|l| !l.trim().is_empty()) {
                    let r = haiku_calcolatrice::calcola(l).or_else(|| l.trim().parse::<f64>().ok().map(|_| l.trim().into())).ok_or(format!("conto non valido: {l}"))?;
                    io.say(&r);
                }
            }
            "basename" | "dirname" => {
                need(1)?;
                let p = a[0].trim_end_matches('/');
                let (d, b) = p.rsplit_once('/').unwrap_or((".", p));
                let b = a.get(1).and_then(|s| b.strip_suffix(s.as_str())).filter(|s| !s.is_empty()).unwrap_or(b);
                io.say(if name == "basename" { b } else if d.is_empty() { "/" } else { d });
            }
            "realpath" | "readlink" => {
                need(1)?;
                for p in opts(a, "f", "")?.rest {
                    let i = self.at(cx, &p)?;
                    io.say(&cx.fs.path(i));
                }
            }
            "open" => {
                need(1)?;
                for p in a {
                    let i = self.at(cx, p)?;
                    cx.reqs.push(Req::Open(i));
                }
            }
            "ia" => {
                if a.is_empty() {
                    return Err("uso: ia <domanda> | ia leggi <foto> | ia ascolta <audio.wav> | ia detta".into());
                }
                // `ia leggi foto.jpg`: il testo che c'è nell'immagine. Senza un nome di file è una domanda.
                match a {
                    [verbo] if verbo == "detta" => self.detta = Some(crate::ia::Dettatura::new()?),
                    [verbo, p] if verbo == "leggi" && (p.contains(['/', '.']) || self.at(cx, p).is_ok()) => {
                        let i = self.at(cx, p)?;
                        let Kind::Image { cap, .. } = cx.fs.node(i).kind else { return Err("non è un'immagine".into()) };
                        let foto = crate::foto_casa::pixel(cx.fs, i, cap, 2048).ok_or("di quest'immagine non ci sono i punti")?;
                        crate::ia::leggi(&foto.px, foto.w as usize)?;
                    }
                    [verbo, p] if verbo == "ascolta" && (p.contains(['/', '.']) || self.at(cx, p).is_ok()) => {
                        let file = bytes(cx.fs, self.at(cx, p)?).ok_or("il file non si legge")?;
                        let (suono, hz) = crate::ia::wav(&file).ok_or("per ora solo WAV a 16 bit")?;
                        crate::ia::ascolta(&suono, hz)?;
                    }
                    _ => crate::ia::chiedi(&a.join(" "))?,
                }
                self.ia = Some((String::new(), false));
            }
            "ls" => self.ls(cx, a, io)?,
            "tree" => {
                let d = self.at(cx, a.first().map_or(".", |s| s.as_str()))?;
                io.say(&cx.fs.path(d));
                fn walk(fs: &Fs, d: Id, pre: &str, io: &mut Io) {
                    let v = fs.sorted(d, Sort::Name, false);
                    for (k, &i) in v.iter().enumerate() {
                        let last = k + 1 == v.len();
                        io.say(&format!("{pre}{}{}", if last { "└── " } else { "├── " }, fs.node(i).name));
                        if fs.node(i).is_dir() {
                            walk(fs, i, &format!("{pre}{}", if last { "    " } else { "│   " }), io);
                        }
                    }
                }
                walk(cx.fs, d, "", io);
            }
            "find" => return self.find(cx, a, io),
            "du" => {
                let o = opts(a, "sha", "")?;
                for p in if o.rest.is_empty() { vec![".".to_string()] } else { o.rest.clone() } {
                    let i = self.at(cx, &p)?;
                    fn walk(fs: &Fs, i: Id, p: &str, o: &Opt, io: &mut Io) {
                        if fs.node(i).is_dir() {
                            for c in fs.children(i) {
                                if fs.node(c).is_dir() || o.has('a') {
                                    walk(fs, c, &format!("{p}/{}", fs.node(c).name), o, io);
                                }
                            }
                        }
                        io.say(&format!("{}\t{p}", sizes(fs.size(i), o.has('h'))));
                    }
                    if o.has('s') { io.say(&format!("{}\t{p}", sizes(cx.fs.size(i), o.has('h')))) } else { walk(cx.fs, i, &p, &o, io) }
                }
            }
            "stat" | "file" => {
                need(1)?;
                for p in a {
                    let i = self.at(cx, p)?;
                    let n = cx.fs.node(i);
                    if name == "file" {
                        io.say(&format!("{p}: {}", magic(cx.fs, i)));
                    } else {
                        io.say(&format!("File: {}\nTipo: {}\nDimensione: {}\nModificato: {}", cx.fs.path(i), n.type_name(), cx.fs.size(i), stamp(n.mtime)));
                    }
                }
            }
            "touch" => {
                need(1)?;
                for p in a {
                    match cx.fs.resolve(self.cwd, p) {
                        Some(i) => {
                            guard(cx, i)?;
                            cx.fs.node_mut(i).mtime = now;
                        }
                        None => self.save(cx, p, Vec::new(), false)?,
                    }
                }
            }
            "truncate" => {
                let o = opts(a, "", "s")?;
                let n = o.v.contains_key(&'s').then(|| o.num('s', 0)).ok_or("manca -s")??;
                if n > 64 << 20 {
                    return Err("al massimo 64 MB".into());
                }
                for p in &o.rest {
                    let mut b = cx.fs.resolve(self.cwd, p).and_then(|i| bytes(cx.fs, i)).unwrap_or_default();
                    b.resize(n, 0);
                    self.save(cx, p, b, false)?;
                }
            }
            "mkdir" => {
                let o = opts(a, "p", "")?;
                if o.rest.is_empty() {
                    need(usize::MAX)?;
                }
                for p in &o.rest {
                    if o.has('p') {
                        let mut at = if p.starts_with('/') { crate::fs::ROOT } else { self.cwd };
                        for part in p.split('/').filter(|x| !x.is_empty()) {
                            at = match cx.fs.resolve(at, part) {
                                Some(d) if cx.fs.node(d).is_dir() => d,
                                Some(_) => return Err(format!("{p}: c'è già un file")),
                                None => {
                                    guard(cx, at)?;
                                    cx.fs.mkdir(at, part, now)
                                }
                            };
                        }
                    } else {
                        let (d, n) = self.place(cx, p)?;
                        if cx.fs.lookup(d, n).is_some() {
                            return Err(format!("{p}: esiste già"));
                        }
                        cx.fs.mkdir(d, n, now);
                    }
                }
            }
            "rm" | "rmdir" => {
                let o = opts(a, "rRfiv", "")?;
                for p in &o.rest {
                    let i = match self.at(cx, p) {
                        Ok(i) => i,
                        Err(_) if o.has('f') => continue,
                        Err(e) => return Err(e),
                    };
                    guard(cx, i)?;
                    let dir = cx.fs.node(i).is_dir();
                    if name == "rm" && dir && !o.has('r') && !o.has('R') {
                        return Err(format!("{p}: è una cartella (usa rm -r)"));
                    }
                    if name == "rmdir" && (!dir || !cx.fs.sorted_ex(i, Sort::Name, false, true).is_empty()) {
                        return Err(format!("{p}: {}", if dir { "la cartella non è vuota" } else { "non è una cartella" }));
                    }
                    if cx.fs.is_within(self.cwd, i) {
                        return Err(format!("{p}: ci sei dentro"));
                    }
                    if cx.fs.glyph(i).is_some() || i == crate::fs::ROOT {
                        return Err(format!("{p}: cartella di sistema"));
                    }
                    cx.fs.trash_it(i).map_err(|e| format!("{p}: {e}"))?;
                }
            }
            "mv" | "cp" => {
                let mut o = opts(a, "rRafiv", "")?;
                let to = o.rest.pop().filter(|_| !o.rest.is_empty()).ok_or(format!("uso: {}", usage(name)))?;
                let into = cx.fs.resolve(self.cwd, &to).filter(|&d| cx.fs.node(d).is_dir());
                if o.rest.len() > 1 && into.is_none() {
                    return Err(format!("{to}: non è una cartella"));
                }
                for p in &o.rest {
                    let src = self.at(cx, p)?;
                    if name == "cp" && cx.fs.node(src).is_dir() && !o.f.contains(['r', 'R', 'a']) {
                        return Err(format!("{p}: è una cartella (usa cp -r)"));
                    }
                    if name == "mv" {
                        guard(cx, src)?;
                    }
                    let (dir, n) = match into {
                        Some(d) => {
                            guard(cx, d)?;
                            (d, cx.fs.node(src).name.clone())
                        }
                        None => self.place(cx, &to).map(|(d, n)| (d, n.to_string()))?,
                    };
                    if name == "mv" && cx.fs.glyph(src).is_some() {
                        return Err(format!("{p}: cartella di sistema"));
                    }
                    if cx.fs.is_within(dir, src) {
                        return Err(format!("{p}: una cartella non può finire dentro se stessa"));
                    }
                    // Come Linux il file che c'era si sostituisce; qui il vecchio va nel Cestino.
                    if let Some(old) = cx.fs.lookup(dir, &n) {
                        if old == src {
                            return Err(format!("{p}: è lo stesso file"));
                        }
                        if cx.fs.node(old).is_dir() {
                            return Err(format!("{n}: esiste già una cartella"));
                        }
                        guard(cx, old)?;
                        cx.fs.trash_it(old).map_err(|e| format!("{n}: {e}"))?;
                    }
                    let e = |e: &str| format!("{p}: {e}");
                    if name == "mv" {
                        if cx.fs.node(src).parent == dir {
                            cx.fs.rename(src, &n).map_err(e)?;
                        } else {
                            cx.fs.move_to(src, dir).map_err(e)?;
                            cx.fs.node_mut(src).name = n;
                        }
                    } else {
                        let c = cx.fs.copy_to(src, dir, now).map_err(e)?;
                        cx.fs.node_mut(c).name = n;
                    }
                }
            }
            "zip" => {
                need(1)?;
                let v = a.iter().map(|p| self.at(cx, p)).collect::<Result<Vec<_>, _>>()?;
                guard(cx, cx.fs.node(v[0]).parent)?;
                let z = crate::archivi::comprimi(cx.fs, &v, now).ok_or("non riuscito")?;
                io.say(&cx.fs.path(z));
            }
            "unzip" => {
                need(1)?;
                let z = self.at(cx, &a[0])?;
                guard(cx, cx.fs.node(z).parent)?;
                let d = crate::archivi::estrai(cx.fs, z, now).ok_or(format!("{}: non è uno ZIP valido", a[0]))?;
                io.say(&cx.fs.path(d));
            }
            "gzip" | "gunzip" | "zcat" => {
                let o = opts(a, "cdk", "")?;
                let un = name != "gzip" || o.has('d');
                let files = self.read(cx, &o.rest, io)?;
                for (p, b) in files {
                    let r = if un { gunzip(&b)? } else { gzip(&b) };
                    if name == "zcat" || o.has('c') || p.is_empty() {
                        io.out.extend(r);
                        continue;
                    }
                    let to = if un { p.strip_suffix(".gz").ok_or(format!("{p}: non finisce in .gz"))?.to_string() } else { format!("{p}.gz") };
                    self.save(cx, &to, r, false)?;
                    if !o.has('k') {
                        let i = self.at(cx, &p)?;
                        cx.fs.trash_it(i).map_err(|e| format!("{p}: {e}"))?;
                    }
                }
            }
            "tar" => self.tar(cx, a, io)?,
            "tee" => {
                let o = opts(a, "a", "")?;
                let b = io.input.take().unwrap_or_default();
                for p in &o.rest {
                    self.save(cx, p, b.clone(), o.has('a'))?;
                }
                io.out = b;
            }
            "xargs" => {
                let o = opts_until_cmd(a, "n", "I")?;
                let words: Vec<String> = text(&io.input.take().unwrap_or_default()).split_whitespace().map(String::from).collect();
                let cmd = if o.rest.is_empty() { vec!["echo".to_string()] } else { o.rest.clone() };
                let size = if o.v.contains_key(&'I') { 1 } else { o.num('n', words.len())?.max(1) };
                for c in words.chunks(size) {
                    let full: Vec<String> = match o.v.get(&'I') {
                        Some(m) => cmd.iter().map(|x| x.replace(m.as_str(), &c[0])).collect(),
                        None => cmd.iter().chain(c).cloned().collect(),
                    };
                    self.simple(cx, &full, io);
                }
                return Ok(self.status);
            }
            "cat" | "less" | "more" => {
                let o = opts(a, "n", "")?;
                for (_, b) in self.read(cx, &o.rest, io)? {
                    if o.has('n') {
                        for (i, l) in lines(&b).iter().enumerate() {
                            io.say(&format!("{:6}  {l}", i + 1));
                        }
                    } else {
                        io.out.extend(b);
                    }
                }
            }
            "tac" | "nl" | "rev" | "expand" => {
                let mut v = self.all(cx, a, io)?;
                if name == "tac" {
                    v.reverse();
                }
                let mut k = 0;
                for l in v {
                    io.say(&match name {
                        "rev" => l.chars().rev().collect(),
                        "expand" => l.replace('\t', "        "),
                        "nl" if !l.is_empty() => {
                            k += 1;
                            format!("{k:6}  {l}")
                        }
                        _ => l,
                    });
                }
            }
            "head" | "tail" => {
                let o = opts(a, "", "nc")?;
                let files = self.read(cx, &o.rest, io)?;
                let many = files.len() > 1;
                for (p, b) in files {
                    if many {
                        io.say(&format!("==> {p} <=="));
                    }
                    if o.v.contains_key(&'c') {
                        let n = o.num('c', 0)?.min(b.len());
                        io.out.extend(if name == "head" { &b[..n] } else { &b[b.len() - n..] });
                        continue;
                    }
                    let v = lines(&b);
                    let plus = o.v.get(&'n').and_then(|x| x.strip_prefix('+'));
                    let r = match (name, plus) {
                        ("tail", Some(x)) => x.parse::<usize>().map_err(|_| format!("numero non valido: {x}"))?.saturating_sub(1).min(v.len())..v.len(),
                        ("tail", _) => v.len().saturating_sub(o.num('n', 10)?)..v.len(),
                        _ => 0..o.num('n', 10)?.min(v.len()),
                    };
                    v[r].iter().for_each(|l| io.say(l));
                }
            }
            "wc" => {
                let o = opts(a, "lwcm", "")?;
                let files = self.read(cx, &o.rest, io)?;
                let mut tot = [0usize; 4];
                let show = |n: [usize; 4], p: &str, io: &mut Io| {
                    let v: Vec<String> = ['l', 'w', 'c', 'm'].iter().zip(n).filter(|(c, _)| if o.f.is_empty() { **c != 'm' } else { o.has(**c) }).map(|x| x.1.to_string()).collect();
                    let v = if v.len() == 1 { v.concat() } else { v.iter().map(|x| format!("{x:>7}")).collect() };
                    io.say(format!("{v} {p}").trim_end());
                };
                for (p, b) in &files {
                    let t = text(b);
                    let n = [b.iter().filter(|&&x| x == b'\n').count(), t.split_whitespace().count(), b.len(), t.chars().count()];
                    (0..4).for_each(|i| tot[i] += n[i]);
                    show(n, p, io);
                }
                if files.len() > 1 {
                    show(tot, "totale", io);
                }
            }
            "sort" => {
                let o = opts(a, "nrufh", "tk")?;
                let mut v = self.all(cx, &o.rest, io)?;
                let sep = o.v.get(&'t').and_then(|s| s.chars().next());
                let k = match o.v.get(&'k') {
                    Some(s) => Some(s.split([',', '.']).next().and_then(|x| x.trim_end_matches(char::is_alphabetic).parse::<usize>().ok()).filter(|&n| n > 0).ok_or(format!("campo non valido: {s}"))?),
                    None => None,
                };
                // Il campo va da lì a fine riga, come per sort.
                let key = |l: &str| -> String {
                    let s: String = match (k, sep) {
                        (None, _) => l.into(),
                        (Some(k), Some(c)) => l.split(c).skip(k - 1).collect::<Vec<_>>().join(" "),
                        (Some(k), None) => l.split_whitespace().skip(k - 1).collect::<Vec<_>>().join(" "),
                    };
                    if o.has('f') { s.to_lowercase() } else { s }
                };
                if o.has('n') || o.has('h') {
                    v.sort_by(|a, b| leading(&key(a), o.has('h')).total_cmp(&leading(&key(b), o.has('h'))).then_with(|| a.cmp(b)));
                } else {
                    v.sort_by_cached_key(|l| (key(l), l.clone()));
                }
                if o.has('r') {
                    v.reverse();
                }
                if o.has('u') {
                    v.dedup_by(|a, b| key(a) == key(b));
                }
                v.iter().for_each(|l| io.say(l));
            }
            "uniq" => {
                let o = opts(a, "cdui", "")?;
                let v = self.all(cx, &o.rest, io)?;
                for g in v.chunk_by(|a, b| a == b || (o.has('i') && a.to_lowercase() == b.to_lowercase())) {
                    if (o.has('d') && g.len() < 2) || (o.has('u') && g.len() > 1) {
                        continue;
                    }
                    io.say(&if o.has('c') { format!("{:7} {}", g.len(), g[0]) } else { g[0].clone() });
                }
            }
            "cut" => {
                let o = opts(a, "s", "dfcb")?;
                let spec = o.v.get(&'f').or(o.v.get(&'c')).or(o.v.get(&'b')).ok_or("manca -f o -c")?;
                let r = ranges(spec)?;
                let hit = |i: usize| r.iter().any(|x| (x.0..=x.1).contains(&(i + 1)));
                let d = o.v.get(&'d').map_or("\t".into(), |d| unescape(d));
                for l in self.all(cx, &o.rest, io)? {
                    if !o.v.contains_key(&'f') {
                        io.say(&l.chars().enumerate().filter(|x| hit(x.0)).map(|x| x.1).collect::<String>());
                    } else if l.contains(&d) {
                        io.say(&l.split(&d).enumerate().filter(|x| hit(x.0)).map(|x| x.1).collect::<Vec<_>>().join(&d));
                    } else if !o.has('s') {
                        io.say(&l);
                    }
                }
            }
            "tr" => {
                let o = opts(a, "cds", "")?;
                let set = |i: usize| o.rest.get(i).map(|s| charset(s));
                let (from, to) = (set(0).ok_or("manca l'insieme")?, set(1).unwrap_or_default());
                if to.is_empty() && !o.has('d') && !o.has('s') {
                    return Err("manca il secondo insieme".into());
                }
                let mut s = String::new();
                for c in text(&io.input.take().ok_or("manca l'ingresso")?).chars() {
                    let at = if o.has('c') { (!from.contains(&c)).then_some(usize::MAX) } else { from.iter().position(|&x| x == c) };
                    let c = match at {
                        Some(_) if o.has('d') => continue,
                        Some(i) if !to.is_empty() => to[i.min(to.len() - 1)],
                        _ => c,
                    };
                    if o.has('s') && at.is_some() && s.ends_with(c) {
                        continue;
                    }
                    s.push(c);
                }
                io.out = s.into_bytes();
            }
            "fold" => {
                let o = opts(a, "s", "w")?;
                let w = o.num('w', 80)?.max(1);
                for l in self.all(cx, &o.rest, io)? {
                    let c: Vec<char> = l.chars().collect();
                    let mut i = 0;
                    loop {
                        let mut e = (i + w).min(c.len());
                        if o.has('s') && e < c.len() {
                            e = c[i..e].iter().rposition(|&x| x == ' ').map_or(e, |k| i + k + 1);
                        }
                        io.say(&c[i..e].iter().collect::<String>());
                        i = e;
                        if i >= c.len() {
                            break;
                        }
                    }
                }
            }
            "paste" => {
                let o = opts(a, "s", "d")?;
                let d = o.v.get(&'d').map_or("\t".into(), |d| unescape(d));
                let v: Vec<Vec<String>> = self.read(cx, &o.rest, io)?.iter().map(|f| lines(&f.1)).collect();
                if o.has('s') {
                    v.iter().for_each(|f| io.say(&f.join(&d)));
                } else {
                    for i in 0..v.iter().map(|f| f.len()).max().unwrap_or(0) {
                        io.say(&v.iter().map(|f| f.get(i).map_or("", |l| l.as_str())).collect::<Vec<_>>().join(&d));
                    }
                }
            }
            "cmp" | "diff" | "comm" => {
                let o = opts(a, "123u", "")?;
                let f = self.read(cx, &o.rest, io)?;
                let [(pa, x), (pb, y)] = &f[..] else { return Err("servono due file".into()) };
                if name == "cmp" {
                    if x == y {
                        return Ok(0);
                    }
                    let k = x.iter().zip(y).take_while(|p| p.0 == p.1).count();
                    io.say(&format!("{pa} {pb} differiscono: byte {}, riga {}", k + 1, x[..k].iter().filter(|&&b| b == b'\n').count() + 1));
                    return Ok(1);
                }
                let (x, y) = (lines(x), lines(y));
                if name == "comm" {
                    let (mut i, mut j) = (0, 0);
                    while i < x.len() || j < y.len() {
                        let c = if j == y.len() || (i < x.len() && x[i] < y[j]) { '1' } else if i == x.len() || y[j] < x[i] { '2' } else { '3' };
                        let l = if c == '2' { &y[j] } else { &x[i] };
                        if !o.has(c) {
                            let tabs = ('1'..c).filter(|&k| !o.has(k)).count();
                            io.say(&format!("{}{l}", "\t".repeat(tabs)));
                        }
                        (i, j) = (i + (c != '2') as usize, j + (c != '1') as usize);
                    }
                    return Ok(0);
                }
                return diff(&x, &y, io);
            }
            "strings" => {
                for (_, b) in self.read(cx, a, io)? {
                    b.split(|c| !(0x20..0x7f).contains(c)).filter(|s| s.len() >= 4).for_each(|s| io.say(&text(s)));
                }
            }
            "xxd" | "hexdump" | "od" => {
                for (_, b) in self.read(cx, a, io)? {
                    for (i, r) in b.chunks(16).enumerate() {
                        let h: String = r.chunks(2).map(|p| hex(p) + " ").collect();
                        io.say(&format!("{:08x}: {h:<40} {}", i * 16, r.iter().map(|&c| if (0x20..0x7f).contains(&c) { c as char } else { '.' }).collect::<String>()));
                    }
                }
            }
            "base64" => {
                let o = opts(a, "d", "")?;
                for (_, b) in self.read(cx, &o.rest, io)? {
                    if o.has('d') {
                        let (mut acc, mut n) = (0u32, 0);
                        for c in b.into_iter().filter(|c| !c.is_ascii_whitespace() && *c != b'=') {
                            let k = B64.iter().position(|&x| x == c).ok_or("ingresso non valido")? as u32;
                            (acc, n) = (acc << 6 | k, n + 6);
                            if n >= 8 {
                                n -= 8;
                                io.out.push((acc >> n) as u8);
                            }
                        }
                    } else {
                        let mut s = String::new();
                        for t in b.chunks(3) {
                            let v = (t[0] as u32) << 16 | (*t.get(1).unwrap_or(&0) as u32) << 8 | *t.get(2).unwrap_or(&0) as u32;
                            (0..4).for_each(|i| s.push(if i > t.len() { '=' } else { B64[(v >> (18 - 6 * i) & 63) as usize] as char }));
                        }
                        s.as_bytes().chunks(76).for_each(|l| io.say(&text(l)));
                    }
                }
            }
            "sha256sum" | "sha512sum" | "crc32" => {
                use sha2::Digest;
                for (p, b) in self.read(cx, a, io)? {
                    let h = match name {
                        "crc32" => format!("{:08x}", web::inflate::crc32(&b)),
                        "sha256sum" => hex(&sha2::Sha256::digest(&b)),
                        _ => hex(&sha2::Sha512::digest(&b)),
                    };
                    io.say(&format!("{h}  {}", if p.is_empty() { "-" } else { &p }));
                }
            }
            "grep" | "egrep" | "fgrep" => return self.grep(cx, name, a, io),
            "sed" => self.sed(cx, a, io)?,
            "awk" => self.awk(cx, a, io)?,
            _ if name.contains('/') => {
                let Some(i) = cx.fs.resolve(self.cwd, name) else {
                    io.fail("file o cartella inesistente");
                    return Ok(127);
                };
                if bytes(cx.fs, i).is_some_and(|b| b.starts_with(b"#!") && lines(&b).first().is_some_and(|l| l.trim_end().ends_with("sh"))) {
                    let a: Vec<String> = [&[name.to_string()], a].concat();
                    return self.script(cx, &a, io);
                }
                io.fail("non è un programma");
                return Ok(126);
            }
            _ => {
                let why = NO.iter().find(|n| n.0.split(' ').any(|c| c == name)).map_or("comando non trovato (help li elenca)", |n| n.1);
                io.fail(why);
                return Ok(127);
            }
        }
        Ok(!io.err.is_empty() as i32)
    }

    fn ls(&self, cx: &mut Ctx, a: &[String], io: &mut Io) -> Result<(), String> {
        let o = opts(a, "laAh1RtSrdF", "")?;
        let by = if o.has('t') { Sort::Date } else if o.has('S') { Sort::Size } else { Sort::Name };
        let dots = o.has('a') || o.has('A');
        let fs = &*cx.fs;
        let show = |v: &[(Id, String)], io: &mut Io| {
            if o.has('l') {
                for (i, n) in v {
                    let d = fs.node(*i).is_dir();
                    io.say(&format!("{}  {:>10}  {}  {n}{}", if d { "d" } else { "-" }, if d { "-".into() } else { human_size(fs.node(*i).size) }, stamp(fs.node(*i).mtime), if d { "/" } else { "" }));
                }
            } else {
                let v: Vec<String> = v.iter().map(|(i, n)| if fs.node(*i).is_dir() && (io.tty || o.has('F')) { format!("{n}/") } else { n.clone() }).collect();
                if !io.tty || o.has('1') {
                    v.iter().for_each(|n| io.say(n));
                } else if !v.is_empty() {
                    io.say(&v.join("   "));
                }
            }
        };
        let paths = if o.rest.is_empty() { vec![".".to_string()] } else { o.rest.clone() };
        let (mut dirs, mut files) = (Vec::new(), Vec::new());
        for p in &paths {
            match self.at(cx, p) {
                Ok(i) if fs.node(i).is_dir() && !o.has('d') => dirs.push((i, p.clone())),
                Ok(i) => files.push((i, p.clone())),
                Err(e) => io.fail(&e),
            }
        }
        show(&files, io);
        let heads = dirs.len() + files.len() > 1 || o.has('R');
        dirs.reverse();
        while let Some((d, p)) = dirs.pop() {
            if heads {
                io.say(&format!("{p}:"));
            }
            // Data e dimensione: prima i più nuovi e i più grandi, come ls.
            let v = fs.sorted_ex(d, by, (by != Sort::Name) != o.has('r'), dots);
            show(&v.iter().map(|&i| (i, fs.node(i).name.clone())).collect::<Vec<_>>(), io);
            if o.has('R') {
                dirs.extend(v.iter().rev().filter(|&&i| fs.node(i).is_dir()).map(|&i| (i, format!("{p}/{}", fs.node(i).name))));
            }
        }
        Ok(())
    }

    fn find(&mut self, cx: &mut Ctx, a: &[String], io: &mut Io) -> Result<i32, String> {
        let n = a.iter().take_while(|x| !x.starts_with('-')).count();
        let roots = if n == 0 { vec![".".to_string()] } else { a[..n].to_vec() };
        let (mut name, mut kind, mut depth, mut exec) = (None, None, usize::MAX, None);
        let mut it = a[n..].iter();
        while let Some(x) = it.next() {
            let mut val = || it.next().cloned().ok_or(format!("{x}: manca il valore"));
            match x.as_str() {
                "-name" => name = Some((val()?, false)),
                "-iname" => name = Some((val()?, true)),
                "-type" => kind = Some(val()?),
                "-maxdepth" => depth = val()?.parse().map_err(|_| "-maxdepth: numero non valido")?,
                "-print" => {}
                "-exec" => exec = Some(it.by_ref().take_while(|x| *x != ";").cloned().collect::<Vec<_>>()),
                _ => return Err(format!("{x} non gestito")),
            }
        }
        let mut hits = Vec::new();
        for r in roots {
            let mut st = vec![(self.at(cx, &r)?, r, 0)];
            while let Some((i, p, k)) = st.pop() {
                let node = cx.fs.node(i);
                let base = p.rsplit('/').next().unwrap_or(&p);
                if name.as_ref().is_none_or(|(m, ic)| wild_str(m, base, *ic)) && kind.as_ref().is_none_or(|t| (t == "d") == node.is_dir()) {
                    hits.push(p.clone());
                }
                if node.is_dir() && k < depth {
                    st.extend(cx.fs.sorted_ex(i, Sort::Name, true, true).into_iter().map(|c| (c, format!("{}/{}", p.trim_end_matches('/'), cx.fs.node(c).name), k + 1)));
                }
            }
        }
        for h in hits {
            match &exec {
                Some(c) if !c.is_empty() => self.simple(cx, &c.iter().map(|x| x.replace("{}", &h)).collect::<Vec<_>>(), io),
                Some(_) => return Err("-exec: manca il comando".into()),
                None => io.say(&h),
            }
        }
        Ok(0)
    }

    fn grep(&self, cx: &mut Ctx, name: &str, a: &[String], io: &mut Io) -> Result<i32, String> {
        let mut o = opts(a, "ivnclorREFwqhHs", "e")?;
        let pat = match o.v.get(&'e') {
            Some(p) => p.clone(),
            None if o.rest.is_empty() => return Err("manca l'espressione".into()),
            None => o.rest.remove(0),
        };
        let fixed = o.has('F') || name == "fgrep";
        let ere = o.has('E') || name == "egrep";
        let p = if fixed { pat.chars().flat_map(|c| (!c.is_alphanumeric() && c != ' ' && c.is_ascii()).then_some('\\').into_iter().chain([c])).collect() } else { pat };
        let mut re = regex(&p, ere || fixed, o.has('i'))?;
        if o.has('w') {
            re = regex(&format!("\\b(?:{})\\b", re.source), true, o.has('i'))?;
        }
        let deep = o.has('r') || o.has('R');
        if deep {
            let mut v = Vec::new();
            for p in if o.rest.is_empty() { vec![".".to_string()] } else { o.rest.clone() } {
                let mut st = vec![(self.at(cx, &p)?, p)];
                while let Some((i, p)) = st.pop() {
                    if cx.fs.node(i).is_dir() {
                        st.extend(cx.fs.sorted(i, Sort::Name, true).into_iter().map(|c| (c, format!("{p}/{}", cx.fs.node(c).name))));
                    } else if bytes(cx.fs, i).is_some() {
                        v.push(p);
                    }
                }
            }
            o.rest = v;
            if o.rest.is_empty() {
                return Ok(1);
            }
        }
        let files = self.read(cx, &o.rest, io)?;
        let named = !o.has('h') && (deep || files.len() > 1 || o.has('H'));
        let mut any = false;
        for (p, b) in files {
            let pre = if named { format!("{p}:") } else { String::new() };
            let mut n = 0;
            for (i, l) in lines(&b).iter().enumerate() {
                let c: Vec<char> = l.chars().collect();
                let m = re.search(&c, 0);
                if m.is_some() == o.has('v') {
                    continue;
                }
                n += 1;
                if o.has('q') || o.has('c') || o.has('l') {
                    continue;
                }
                let num = if o.has('n') { format!("{}:", i + 1) } else { String::new() };
                if !o.has('o') {
                    io.say(&format!("{pre}{num}{l}"));
                    continue;
                }
                let mut m = m;
                while let Some((s, e)) = m.and_then(|m| m[0]) {
                    if e > s {
                        io.say(&format!("{pre}{num}{}", c[s..e].iter().collect::<String>()));
                    }
                    m = if e < c.len() { re.search(&c, e.max(s + 1)) } else { None };
                }
            }
            any |= n > 0;
            if o.has('l') && n > 0 {
                io.say(&p);
            } else if o.has('c') {
                io.say(&format!("{pre}{n}"));
            }
        }
        Ok(!any as i32)
    }

    fn sed(&self, cx: &mut Ctx, a: &[String], io: &mut Io) -> Result<(), String> {
        enum Ad {
            N(usize),
            Last,
            Re(Regex),
        }
        let mut o = opts(a, "nEri", "e")?;
        let src = match o.v.get(&'e') {
            Some(s) => s.clone(),
            None if o.rest.is_empty() => return Err("manca il comando".into()),
            None => o.rest.remove(0),
        };
        let ere = o.has('E') || o.has('r');
        let c: Vec<char> = src.chars().collect();
        // Testo fino al separatore, che con la barra davanti è un carattere normale.
        let until = |i: &mut usize, d: char| -> Result<String, String> {
            let mut s = String::new();
            while *i < c.len() && c[*i] != d {
                if c[*i] == '\\' && *i + 1 < c.len() {
                    if c[*i + 1] != d {
                        s.push('\\');
                    }
                    *i += 1;
                }
                s.push(c[*i]);
                *i += 1;
            }
            if *i >= c.len() {
                return Err("comando non completo".into());
            }
            *i += 1;
            Ok(s)
        };
        let mut prog = Vec::new();
        let mut i = 0;
        while i < c.len() {
            if c[i].is_whitespace() || c[i] == ';' {
                i += 1;
                continue;
            }
            let mut ad = Vec::new();
            while !ad.is_empty() || matches!(c.get(i), Some('$' | '/' | '0'..='9')) {
                match c.get(i) {
                    Some('$') => {
                        i += 1;
                        ad.push(Ad::Last);
                    }
                    Some('/') => {
                        i += 1;
                        ad.push(Ad::Re(regex(&until(&mut i, '/')?, ere, false)?));
                    }
                    Some(d) if d.is_ascii_digit() => {
                        let s = i;
                        while c.get(i).is_some_and(|x| x.is_ascii_digit()) {
                            i += 1;
                        }
                        ad.push(Ad::N(c[s..i].iter().collect::<String>().parse().map_err(|_| "riga non valida")?));
                    }
                    _ => return Err("indirizzo non valido".into()),
                }
                if c.get(i) != Some(&',') {
                    break;
                }
                i += 1;
            }
            let op = *c.get(i).ok_or("comando non completo")?;
            i += 1;
            let mut sub = None;
            if op == 's' {
                let d = *c.get(i).ok_or("comando non completo")?;
                i += 1;
                let (re, to) = (until(&mut i, d)?, until(&mut i, d)?);
                let s = i;
                while c.get(i).is_some_and(|x| x.is_alphanumeric()) {
                    i += 1;
                }
                let fl: String = c[s..i].iter().collect();
                if let Some(x) = fl.chars().find(|x| !"giIp".contains(*x)) {
                    return Err(format!("s: {x} non gestito"));
                }
                sub = Some((regex(&re, ere, fl.contains(['i', 'I']))?, to, fl));
            } else if !"dpq".contains(op) {
                return Err(format!("comando {op} non gestito"));
            }
            prog.push((ad, op, sub, false));
        }
        let files = self.read(cx, &o.rest, io)?;
        for (p, b) in files {
            let (v, mut out) = (lines(&b), String::new());
            prog.iter_mut().for_each(|x| x.3 = false);
            'lines: for (k, l) in v.iter().enumerate() {
                let mut l = l.clone();
                let (mut del, mut quit) = (false, false);
                for (ad, op, sub, inside) in &mut prog {
                    let hit = |x: &Ad, l: &str| match x {
                        Ad::N(n) => k + 1 == *n,
                        Ad::Last => k + 1 == v.len(),
                        Ad::Re(r) => r.search(&l.chars().collect::<Vec<_>>(), 0).is_some(),
                    };
                    let on = match &ad[..] {
                        [] => true,
                        [x] => hit(x, &l),
                        [x, y, ..] => {
                            let was = *inside;
                            let on = was || hit(x, &l);
                            // La fine si guarda dalla riga dopo; un numero già passato chiude subito.
                            *inside = on && !(was && hit(y, &l)) && !matches!(y, Ad::N(n) if k + 1 >= *n);
                            on
                        }
                    };
                    if !on {
                        continue;
                    }
                    match (*op, sub) {
                        ('d', _) => {
                            del = true;
                            break;
                        }
                        ('p', _) => out += &format!("{l}\n"),
                        ('q', _) => quit = true,
                        (_, Some((re, to, fl))) => {
                            if let Some(n) = replace(re, &l, to, fl.contains('g')) {
                                l = n;
                                if fl.contains('p') {
                                    out += &format!("{l}\n");
                                }
                            }
                        }
                        _ => {}
                    }
                }
                if !del && !o.has('n') {
                    out += &format!("{l}\n");
                }
                if quit {
                    break 'lines;
                }
            }
            if o.has('i') && !p.is_empty() { self.save(cx, &p, out.into_bytes(), false)? } else { io.out.extend(out.into_bytes()) }
        }
        Ok(())
    }

    /// Il pezzo di awk che si usa davvero: `[/re/] {print ...}` con campi, NR, NF e testi.
    fn awk(&self, cx: &mut Ctx, a: &[String], io: &mut Io) -> Result<(), String> {
        let mut o = opts(a, "", "F")?;
        if o.rest.is_empty() {
            return Err("manca il programma".into());
        }
        let src = o.rest.remove(0);
        let bad = || String::from("solo '[/re/] {print ...}'");
        let (cond, act) = src.trim().split_once('{').map_or((src.trim(), "print"), |(c, r)| (c.trim(), r));
        let act = if src.contains('{') { act.trim_end().strip_suffix('}').ok_or_else(bad)?.trim() } else { act };
        let re = match cond {
            "" => None,
            c => Some(regex(c.strip_prefix('/').and_then(|c| c.strip_suffix('/')).ok_or_else(bad)?, true, false)?),
        };
        let args = act.strip_prefix("print").ok_or_else(bad)?.trim();
        // Pezzi: testo fra virgolette, `,` (uno spazio), $campo, NR, NF. Vicini si attaccano.
        let (c, mut i, mut items) = (args.chars().collect::<Vec<_>>(), 0, Vec::new());
        while i < c.len() {
            let s = i;
            i += 1;
            match c[s] {
                ' ' => continue,
                ',' => items.push(("t", " ".to_string())),
                '"' => {
                    while i < c.len() && c[i] != '"' {
                        i += 1 + (c[i] == '\\') as usize;
                    }
                    i = (i + 1).min(c.len());
                    items.push(("t", unescape(&c[s + 1..i - 1].iter().collect::<String>())));
                }
                x if x == '$' || x.is_alphabetic() => {
                    while c.get(i).is_some_and(|x| x.is_alphanumeric()) {
                        i += 1;
                    }
                    let w: String = c[s..i].iter().collect();
                    let ok = matches!(w.as_str(), "NR" | "NF" | "$NF") || w.strip_prefix('$').is_some_and(|n| n.parse::<usize>().is_ok());
                    items.push(("v", if ok { w } else { return Err(bad()) }));
                }
                _ => return Err(bad()),
            }
        }
        let sep = o.v.get(&'F').map(|s| unescape(s));
        for (n, l) in self.all(cx, &o.rest, io)?.iter().enumerate() {
            if re.as_ref().is_some_and(|r| r.search(&l.chars().collect::<Vec<_>>(), 0).is_none()) {
                continue;
            }
            let f: Vec<&str> = match &sep {
                Some(s) if s != " " => l.split(s.as_str()).collect(),
                _ => l.split_whitespace().collect(),
            };
            let mut s = if items.is_empty() { l.clone() } else { String::new() };
            for (t, w) in &items {
                match (*t, w.as_str()) {
                    ("t", w) => s.push_str(w),
                    (_, "NR") => s += &(n + 1).to_string(),
                    (_, "NF") => s += &f.len().to_string(),
                    (_, "$0") => s += l,
                    (_, "$NF") => s += f.last().unwrap_or(&""),
                    (_, w) => s += w[1..].parse::<usize>().ok().and_then(|k| f.get(k.checked_sub(1)?)).unwrap_or(&""),
                }
            }
            io.say(&s);
        }
        Ok(())
    }

    fn tar(&self, cx: &mut Ctx, a: &[String], io: &mut Io) -> Result<(), String> {
        // Anche senza trattino: `tar xzf a.tar.gz`.
        let mut a = a.to_vec();
        if let Some(f) = a.first_mut().filter(|f| !f.starts_with('-')) {
            f.insert(0, '-');
        }
        let o = opts(&a, "cxtzv", "fC")?;
        let file = o.v.get(&'f').ok_or("manca -f file")?;
        let base = o.v.get(&'C').map_or(Ok(self.cwd), |d| self.at(cx, d))?;
        if o.has('c') {
            fn put(fs: &Fs, i: Id, p: &str, out: &mut Vec<u8>) -> Result<(), String> {
                let (n, dir) = (fs.node(i), fs.node(i).is_dir());
                let b = if dir { Vec::new() } else { bytes(fs, i).ok_or(format!("{p}: file senza contenuto leggibile"))? };
                let name = if dir { format!("{p}/") } else { p.to_string() };
                if name.len() > 100 {
                    return Err(format!("{p}: percorso oltre 100 caratteri"));
                }
                let mut h = [0u8; 512];
                h[..name.len()].copy_from_slice(name.as_bytes());
                let t = 20454 * 86400 + n.mtime as u64 * 60;
                for (at, s) in [(100, format!("{:07o}", if dir { 0o755 } else { 0o644 })), (108, "0000000".into()), (116, "0000000".into()), (124, format!("{:011o}", b.len())), (136, format!("{t:011o}")), (148, "        ".into()), (156, if dir { "5" } else { "0" }.into()), (257, "ustar\x0000".into())] {
                    h[at..at + s.len()].copy_from_slice(s.as_bytes());
                }
                let sum: u32 = h.iter().map(|&x| x as u32).sum();
                h[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
                out.extend(h);
                out.extend(&b);
                out.resize(out.len().next_multiple_of(512), 0);
                for c in if dir { fs.sorted_ex(i, Sort::Name, false, true) } else { Vec::new() } {
                    put(fs, c, &format!("{p}/{}", fs.node(c).name), out)?;
                }
                Ok(())
            }
            let mut out = Vec::new();
            for p in &o.rest {
                put(cx.fs, cx.fs.resolve(base, p).ok_or(format!("{p}: inesistente"))?, p.trim_start_matches('/').trim_end_matches('/'), &mut out)?;
            }
            out.resize(out.len() + 1024, 0);
            let gz = o.has('z') || file.ends_with("gz");
            return self.save(cx, file, if gz { gzip(&out) } else { out }, false);
        }
        let b = self.read(cx, core::slice::from_ref(file), io)?.pop().ok_or("non si legge")?.1;
        let b = if b.starts_with(&[0x1f, 0x8b]) { gunzip(&b)? } else { b };
        let mut v = Vec::new();
        haiku_debpkg::tar_walk(&b, |e| {
            v.push(match e {
                haiku_debpkg::Entry::File(n, d) => (text(n), Some(d)),
                haiku_debpkg::Entry::Dir(n) => (text(n) + "/", None),
                haiku_debpkg::Entry::Link(n, _) | haiku_debpkg::Entry::Hard(n, _) => (format!("{} (collegamento, saltato)", text(n)), None),
            })
        })
        .map_err(|_| "archivio rovinato o con percorsi non ammessi")?;
        if o.has('x') {
            guard(cx, base)?;
        }
        for (n, d) in v {
            if o.has('t') || o.has('v') || n.ends_with("saltato)") {
                io.say(&n);
            }
            if o.has('x') && !n.ends_with("saltato)") {
                match d {
                    None => drop(cx.fs.mkdirs(base, &n, cx.now_min)),
                    Some(d) => {
                        let (dir, f) = n.rsplit_once('/').unwrap_or(("", &n));
                        let dir = cx.fs.mkdirs(base, dir, cx.now_min);
                        let p = format!("{}/{f}", cx.fs.path(dir).trim_end_matches('/'));
                        self.save(cx, &p, d.to_vec(), false)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// Completa la riga: il comando alla prima parola, poi i percorsi. Più scelte: l'elenco.
    /// Il file `w` scritto in un comando, da dove si è.
    pub fn file_at(&self, fs: &Fs, w: &str) -> Option<Id> {
        let (dir, p) = match w.strip_prefix("~/") {
            Some(p) => (fs.home, p),
            None => (self.cwd, w),
        };
        fs.resolve(dir, p)
    }

    /// Come si scrive `f` in un comando: il nome se sta qui, se no tutta la via; fra apici se serve.
    pub fn name_for(&self, fs: &Fs, f: Id) -> String {
        let s = if fs.node(f).parent == self.cwd { fs.node(f).name.clone() } else { fs.path(f) };
        if s.chars().all(|c| c.is_alphanumeric() || "-_./~".contains(c)) { s + " " } else { format!("'{}' ", s.replace('\'', "'\\''")) }
    }

    pub fn complete(&self, fs: &Fs, line: &str) -> Result<String, Vec<String>> {
        let (head, last) = line.rfind([' ', '|', ';', '&', '>', '<']).map_or(("", line), |i| line.split_at(i + 1));
        let (dir, pre) = last.rfind('/').map_or(("", last), |i| last.split_at(i + 1));
        let first = head.trim_end().is_empty() || head.trim_end().ends_with(['|', ';', '&']);
        let mut m: Vec<String> = Vec::new();
        if first && dir.is_empty() {
            let app: Vec<String> = crate::pacchetti::elenco(fs).into_iter().filter_map(crate::pacchetti::app).flat_map(|a| a.commands).map(|c| c.rsplit('/').next().unwrap_or("").into()).filter(|c: &String| CMDS.iter().all(|x| x.0 != c)).collect();
            m.extend(CMDS.iter().map(|c| c.0).chain(app.iter().map(|c| c.as_str())).chain(self.alias.keys().map(|k| k.as_str())).filter(|c| c.starts_with(pre)).map(|c| format!("{c} ")));
        } else if let Some(d) = fs.resolve(self.cwd, if dir.is_empty() { "." } else { dir }) {
            m.extend(fs.children(d).into_iter().map(|c| fs.node(c)).filter(|n| n.name.starts_with(pre)).map(|n| format!("{}{}", n.name.replace(' ', "\\ "), if n.is_dir() { "/" } else { "" })));
        }
        // Il pezzo comune a tutte le scelte.
        let mut common = m.first().cloned().unwrap_or_default();
        while !m.iter().all(|x| x.starts_with(&common)) {
            common.pop();
        }
        if m.len() > 1 && common.len() <= pre.len() { Err(m) } else if m.is_empty() { Ok(line.into()) } else { Ok(format!("{head}{dir}{common}")) }
    }
}

fn usage(name: &str) -> &'static str {
    CMDS.iter().find(|c| c.0 == name).map_or("", |c| c.1)
}

fn is_name(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Nomi e pezzi fra un nome e l'altro, in ordine.
fn split_names(s: &str) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for c in s.chars() {
        match v.last_mut() {
            Some(l) if is_name(l) && (c.is_ascii_alphanumeric() || c == '_') || !is_name(l) && !(c.is_ascii_alphabetic() || c == '_') => l.push(c),
            _ => v.push(c.into()),
        }
    }
    v
}

/// Una parola già espansa, da non espandere di nuovo.
fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Come `opts`, ma si ferma al primo argomento che non è un'opzione: il resto è un comando.
fn opts_until_cmd(a: &[String], flags_n: &str, vals: &str) -> Result<Opt, String> {
    let v = format!("{flags_n}{vals}");
    let mut n = 0;
    while n < a.len() && a[n].starts_with('-') {
        n += if a[n].len() == 2 { 2 } else { 1 };
    }
    let n = n.min(a.len());
    let mut o = opts(&a[..n], "", &v)?;
    o.rest = a[n..].to_vec();
    Ok(o)
}

/// Data come `ls -l`.
fn stamp(m: u32) -> String {
    let (d, mo, y, h, mi) = crate::fs::date_of(m);
    format!("{d:2} {} {y} {h:02}:{mi:02}", crate::fs::MONTHS[mo as usize])
}

/// Numero in testa, con K M G se `unit`.
fn leading(s: &str, unit: bool) -> f64 {
    let s = s.trim_start().replace(',', ".");
    let e = s.char_indices().take_while(|(i, c)| c.is_ascii_digit() || *c == '.' || (*i == 0 && *c == '-')).count();
    let n: f64 = s[..e].parse().unwrap_or(0.0);
    let k = match s[e..].trim_start().chars().next().filter(|_| unit) {
        Some('K' | 'k') => 1e3,
        Some('M') => 1e6,
        Some('G') => 1e9,
        Some('T') => 1e12,
        _ => 1.0,
    };
    n * k
}

/// Insieme di `tr`: intervalli, classi ed escape.
fn charset(s: &str) -> Vec<char> {
    let s = s.replace("[:lower:]", "a-z").replace("[:upper:]", "A-Z").replace("[:digit:]", "0-9").replace("[:alpha:]", "A-Za-z").replace("[:alnum:]", "A-Za-z0-9").replace("[:space:]", " \\t\\n\\r").replace("[:punct:]", "!-/:-@[-`{-~");
    let c: Vec<char> = unescape(&s).chars().collect();
    let (mut v, mut i) = (Vec::new(), 0);
    while i < c.len() {
        if i + 2 < c.len() && c[i + 1] == '-' && c[i] <= c[i + 2] {
            v.extend(c[i]..=c[i + 2]);
            i += 3;
        } else {
            v.push(c[i]);
            i += 1;
        }
    }
    v
}

/// Sostituisce le corrispondenze: `&` tutto, `\\1` il gruppo. `None` se non ce ne sono.
fn replace(re: &Regex, l: &str, to: &str, all: bool) -> Option<String> {
    let c: Vec<char> = l.chars().collect();
    let (mut out, mut at, mut any) = (String::new(), 0, false);
    while let Some(m) = re.search(&c, at) {
        let (s, e) = m[0]?;
        any = true;
        out.extend(&c[at..s]);
        let mut it = to.chars();
        while let Some(x) = it.next() {
            let k = match x {
                '&' => 0,
                '\\' => match it.next() {
                    Some(d) if d.is_ascii_digit() => d as usize - '0' as usize,
                    Some('n') => {
                        out.push('\n');
                        continue;
                    }
                    Some('t') => {
                        out.push('\t');
                        continue;
                    }
                    Some(o) => {
                        out.push(o);
                        continue;
                    }
                    None => continue,
                },
                _ => {
                    out.push(x);
                    continue;
                }
            };
            if let Some(Some((a, b))) = m.get(k) {
                out.extend(&c[*a..*b]);
            }
        }
        at = e;
        if e == s {
            // Corrispondenza vuota: si va avanti di un carattere.
            out.extend(c.get(at));
            at += 1;
        }
        if !all || at > c.len() {
            break;
        }
    }
    out.extend(c.get(at..).unwrap_or(&[]));
    any.then_some(out)
}

fn printf(f: &str, a: &[String], out: &mut Vec<u8>) -> Result<(), String> {
    let mut a = a.iter();
    loop {
        let (mut it, mut used) = (f.chars().peekable(), false);
        while let Some(c) = it.next() {
            if c != '%' {
                out.extend(c.to_string().into_bytes());
                continue;
            }
            let mut spec = String::new();
            while let Some(x) = it.next_if(|x| x.is_ascii_digit() || "-+ .".contains(*x)) {
                spec.push(x);
            }
            let k = it.next().ok_or("formato non completo")?;
            if k == '%' {
                out.push(b'%');
                continue;
            }
            used = true;
            let v = a.next().cloned().unwrap_or_default();
            let int = || if v.is_empty() { Ok(0) } else { v.parse::<i64>().map_err(|_| format!("numero non valido: {v}")) };
            let (w, prec) = spec.split_once('.').map_or((spec.as_str(), None), |(w, p)| (w, p.parse::<usize>().ok()));
            let s = match k {
                's' => v.chars().take(prec.unwrap_or(usize::MAX)).collect(),
                'b' => unescape(&v),
                'c' => v.chars().take(1).collect(),
                'd' | 'i' | 'u' => int()?.to_string(),
                'x' => format!("{:x}", int()?),
                'X' => format!("{:X}", int()?),
                'o' => format!("{:o}", int()?),
                'f' => format!("{:.*}", prec.unwrap_or(6), if v.is_empty() { 0.0 } else { v.parse::<f64>().map_err(|_| format!("numero non valido: {v}"))? }),
                _ => return Err(format!("%{k} non gestito")),
            };
            let n = w.trim_start_matches(['-', '+', '0', ' ']).parse::<usize>().unwrap_or(0).min(4096);
            let pad = n.saturating_sub(s.chars().count());
            let s = if w.starts_with('-') {
                s + &" ".repeat(pad)
            } else if w.starts_with('0') {
                let (sign, d) = s.strip_prefix('-').map_or(("", s.as_str()), |d| ("-", d));
                format!("{sign}{}{d}", "0".repeat(pad))
            } else {
                " ".repeat(pad) + &s
            };
            out.extend(s.into_bytes());
        }
        // Gli argomenti in più ripetono il formato.
        if !used || a.len() == 0 {
            return Ok(());
        }
    }
}

/// Differenze come `diff` classico: `2c2`, `<`, `>`.
fn diff(x: &[String], y: &[String], io: &mut Io) -> Result<i32, String> {
    let v = crate::diff::diff(x, y);
    let span = |s: usize, e: usize| if e - s <= 1 { format!("{e}") } else { format!("{},{e}", s + 1) };
    for &[i, a, j, b] in &v {
        io.say(&format!("{}{}{}", span(i, a), if i == a { 'a' } else if j == b { 'd' } else { 'c' }, span(j, b)));
        x[i..a].iter().for_each(|l| io.say(&format!("< {l}")));
        if a > i && b > j {
            io.say("---");
        }
        y[j..b].iter().for_each(|l| io.say(&format!("> {l}")));
    }
    Ok(!v.is_empty() as i32)
}

fn gzip(b: &[u8]) -> Vec<u8> {
    let mut v = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 255];
    v.extend(prisma::image::zlib::deflate(b, 6, false));
    v.extend(web::inflate::crc32(b).to_le_bytes());
    v.extend((b.len() as u32).to_le_bytes());
    v
}

fn gunzip(b: &[u8]) -> Result<Vec<u8>, String> {
    web::inflate::gzip_decompress(b, 64 << 20).map_err(|_| "non è un file gzip valido (o supera 64 MB)".into())
}

/// Che file è, dai primi byte.
fn magic(fs: &Fs, i: Id) -> String {
    let n = fs.node(i);
    let Some(b) = bytes(fs, i) else { return n.type_name().into() };
    let known: [(&[u8], &str); 10] = [
        (b"\x7fELF", "programma Linux (ELF)"),
        (b"MZ", "programma Windows (PE)"),
        (b"\xCF\xFA\xED\xFE", "programma del Mac (Mach-O)"),
        (b"HPK1", "app HaikuOS (.hpk, .hlw, .hwin, .hmac)"),
        (b"!<arch>\n", "pacchetto Debian o archivio ar"),
        (b"\x1f\x8b", "dati gzip"),
        (b"PK\x03\x04", "archivio ZIP"),
        (b"%PDF", "documento PDF"),
        (b"\x89PNG", "immagine PNG"),
        (b"#!", "script"),
    ];
    match known.iter().find(|k| b.starts_with(k.0)) {
        Some(k) => k.1.into(),
        None if b.is_empty() && !n.is_dir() => "vuoto".into(),
        None if core::str::from_utf8(&b).is_ok() => "testo UTF-8".into(),
        None => "dati".into(),
    }
}

/// `thunderbolt`: che cosa è attaccato, e il permesso a un dispositivo.
fn thunderbolt(a: &[String], io: &mut Io) -> Result<i32, String> {
    use crate::tbolt::{ganci, Stato};
    let tr = crate::lang::tr;
    let g = ganci().ok_or(tr("nessun controller Thunderbolt"))?;
    let v = (g.elenco)().map_err(tr)?;
    let a: Vec<&str> = a.iter().map(String::as_str).collect();
    let id = match a[..] {
        [] => {
            if v.is_empty() {
                io.say(tr("niente di collegato"));
            }
            v.iter().for_each(|d| io.say(&format!("{}  {}  {}", d.id, d.nome, tr(d.stato.testo()))));
            return Ok(0);
        }
        ["consenti"] => {
            let mut w = v.iter().filter(|d| matches!(d.stato, Stato::Aspetta | Stato::Fallito));
            match (w.next(), w.next()) {
                (Some(d), None) => d.id,
                (None, _) => return Err(tr("nessun dispositivo aspetta il permesso").into()),
                _ => return Err(tr("più di un dispositivo aspetta: scrivi il numero").into()),
            }
        }
        ["consenti", n] => n.parse().ok().filter(|n| v.iter().any(|d| d.id == *n)).ok_or(format!("{n}: {}", tr("non c'è")))?,
        _ => return Err(format!("uso: {}", usage("thunderbolt"))),
    };
    (g.consenti)(id).map_err(tr)?;
    io.say(tr("Permesso dato: tra poco il dispositivo compare."));
    Ok(0)
}
