//! Comandi del terminale sul file system in memoria (`vfs`): cartella corrente, `cd`, `ls`,
//! `mkdir`, `rm`, `mv`, `cp`... Gli altri comandi passano a `shell::exec` con la vista della
//! cartella corrente, così `cat`, `run` e `browse` accettano percorsi. Completamento con Tab.

use crate::shell::{self, ShellError};
use crate::vfs::{FsError, Id, View, Vfs, NAME_MAX, ROOT};

/// Comandi noti, per `help` e per il completamento.
pub const COMMANDS: &[&str] = &[
    "apps", "browse", "cat", "cd", "clear", "cp", "echo", "help", "history", "ls", "mkdir", "mv", "pwd", "rm", "run", "touch",
    "uname",
];

/// Effetto che il terminale deve applicare dopo il comando.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Done {
    Ok,
    /// `clear`: svuota lo schermo.
    Clear,
    /// `history`: il terminale stampa la propria cronologia.
    History,
}

/// Cartella di partenza: `/home` se c'è, altrimenti la radice.
pub fn home<const N: usize>(fs: &Vfs<N>) -> Id {
    fs.lookup(ROOT, "home").filter(|&h| fs.is_dir(h)).unwrap_or(ROOT)
}

fn shell_msg(e: ShellError) -> &'static str {
    match e {
        ShellError::Unknown => "comando sconosciuto: scrivi help",
        ShellError::MissingArg => "manca l'argomento",
        ShellError::NotFound => "file non trovato",
        ShellError::NestedRun => "run non ammesso in uno script",
    }
}

/// Divide `a/b/c` in (`a/b`, `c`); `c` in (`.`, `c`); `/c` in (`/`, `c`).
fn split_parent(path: &str) -> (&str, &str) {
    let p = path.trim_end_matches('/');
    match p.rfind('/') {
        Some(0) => ("/", &p[1..]),
        Some(i) => (&p[..i], &p[i + 1..]),
        None => (".", p),
    }
}

/// Primo argomento e resto della riga.
fn arg2(arg: &str) -> (&str, &str) {
    match arg.find(' ') {
        Some(i) => (&arg[..i], arg[i + 1..].trim()),
        None => (arg, ""),
    }
}

/// Copia `name` in un buffer locale: serve quando il nome è preso da `fs` che poi viene modificato.
fn own(name: &str, buf: &mut [u8; NAME_MAX]) -> usize {
    let n = name.len().min(NAME_MAX);
    buf[..n].copy_from_slice(&name.as_bytes()[..n]);
    n
}

/// Esegue una riga. `cwd` cambia con `cd`. Gli errori sono messaggi per l'utente.
pub fn exec<const N: usize>(line: &str, fs: &mut Vfs<N>, cwd: &mut Id, out: &mut dyn FnMut(&str)) -> Result<Done, &'static str> {
    let line = line.trim();
    let (cmd, arg) = arg2(line);
    let e = |e: FsError| e.message();
    match cmd {
        "help" => {
            out("cd ls pwd cat mkdir touch rm mv cp");
            out("echo run browse apps uname clear history");
        }
        "clear" => return Ok(Done::Clear),
        "history" => return Ok(Done::History),
        "pwd" => {
            let mut b = [0u8; 64];
            out(fs.path(*cwd, &mut b));
        }
        "cd" => {
            let to = if arg.is_empty() { home(fs) } else { fs.resolve(*cwd, arg).ok_or("cartella non trovata")? };
            if !fs.is_dir(to) {
                return Err(FsError::NotDir.message());
            }
            *cwd = to;
        }
        "ls" => {
            let dir = if arg.is_empty() { *cwd } else { fs.resolve(*cwd, arg).ok_or("non trovato")? };
            if fs.is_dir(dir) {
                View { fs, cwd: dir }.names_into(out);
            } else {
                out(fs.name(dir));
            }
        }
        "cat" => {
            let id = fs.resolve(*cwd, arg).ok_or(if arg.is_empty() { "manca l'argomento" } else { "file non trovato" })?;
            if fs.is_dir(id) {
                return Err(FsError::IsDir.message());
            }
            for l in fs.body(id).lines() {
                out(l);
            }
        }
        "mkdir" | "touch" => {
            if arg.is_empty() {
                return Err("manca il nome");
            }
            let (dir, name) = split_parent(arg);
            let d = fs.resolve(*cwd, dir).ok_or("cartella non trovata")?;
            if cmd == "mkdir" {
                fs.mkdir(d, name).map_err(e)?;
            } else if fs.lookup(d, name).is_none() {
                fs.add_file(d, name, "").map_err(e)?;
            }
        }
        "rm" => {
            let (flag, rest) = arg2(arg);
            let (rec, path) = if flag == "-r" { (true, rest) } else { (false, arg) };
            let id = fs.resolve(*cwd, path).filter(|_| !path.is_empty()).ok_or("non trovato")?;
            if fs.is_dir(id) && !rec {
                return Err("e' una cartella: usa rm -r");
            }
            if fs.is_within(*cwd, id) {
                return Err("non si cancella la cartella corrente");
            }
            fs.remove(id).map_err(e)?;
        }
        "mv" | "cp" => {
            let (src, dst) = arg2(arg);
            if src.is_empty() || dst.is_empty() {
                return Err("uso: mv|cp origine destinazione");
            }
            let s = fs.resolve(*cwd, src).ok_or("origine non trovata")?;
            // Destinazione: cartella esistente (stesso nome) o percorso con nome nuovo.
            let (dir, name) = match fs.resolve(*cwd, dst) {
                Some(d) if fs.is_dir(d) => (d, None),
                Some(_) => return Err(FsError::Exists.message()),
                None => {
                    let (dp, nm) = split_parent(dst);
                    (fs.resolve(*cwd, dp).ok_or("cartella non trovata")?, Some(nm))
                }
            };
            if !fs.is_dir(dir) {
                return Err(FsError::NotDir.message());
            }
            let mut nb = [0u8; NAME_MAX];
            let nlen = name.map_or(0, |n| own(n, &mut nb));
            let name = name.map(|_| core::str::from_utf8(&nb[..nlen]).unwrap_or(""));
            if cmd == "mv" {
                if let Some(n) = name {
                    if fs.lookup(dir, n).is_some() {
                        return Err(FsError::Exists.message());
                    }
                    // Prima il nome nuovo (controllato), poi lo spostamento.
                    let mut ob = [0u8; NAME_MAX];
                    let ol = own(fs.name(s), &mut ob);
                    fs.rename(s, n).map_err(e)?;
                    if let Err(err) = fs.move_to(s, dir) {
                        let _ = fs.rename(s, core::str::from_utf8(&ob[..ol]).unwrap_or(""));
                        return Err(err.message());
                    }
                } else {
                    fs.move_to(s, dir).map_err(e)?;
                }
            } else {
                let c = fs.copy_to(s, dir).map_err(e)?;
                if let Some(n) = name {
                    if let Err(err) = fs.rename(c, n) {
                        let _ = fs.remove(c);
                        return Err(err.message());
                    }
                }
            }
        }
        _ => {
            let view = View { fs, cwd: *cwd };
            shell::exec(line, &view, out, 0).map_err(shell_msg)?;
        }
    }
    Ok(Done::Ok)
}

impl<const N: usize> View<'_, N> {
    fn names_into(&self, out: &mut dyn FnMut(&str)) {
        crate::Store::names(self, out)
    }
}

/// Esito del completamento: testo da aggiungere alla riga e numero di candidati.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Completion {
    pub add: [u8; NAME_MAX + 2],
    pub len: usize,
    pub count: usize,
}

impl Completion {
    pub fn text(&self) -> &str {
        core::str::from_utf8(&self.add[..self.len]).unwrap_or("")
    }
}

/// Completa l'ultima parola di `line`: comando (prima parola) o percorso (le altre).
/// Ogni candidato passa a `each` (le cartelle con `/` finale). Con un solo candidato
/// aggiunge anche lo spazio (non dopo una cartella); con più candidati aggiunge il prefisso comune.
pub fn complete<const N: usize>(line: &str, fs: &Vfs<N>, cwd: Id, each: &mut dyn FnMut(&str)) -> Completion {
    let mut c = Completion { add: [0; NAME_MAX + 2], len: 0, count: 0 };
    let mut common = [0u8; NAME_MAX + 1];
    let mut clen = 0usize;
    let mut last_dir = false;
    let mut take = |cand: &str, is_dir: bool, prefix: &str| {
        each(cand);
        let tail = &cand.as_bytes()[prefix.len()..];
        if c.count == 0 {
            clen = tail.len().min(common.len());
            common[..clen].copy_from_slice(&tail[..clen]);
        } else {
            clen = common[..clen].iter().zip(tail).take_while(|(a, b)| a == b).count();
        }
        c.count += 1;
        last_dir = is_dir;
    };
    let word_start = line.rfind(' ').map_or(0, |i| i + 1);
    let word = &line[word_start..];
    if word_start == 0 {
        for cmd in COMMANDS.iter().filter(|c| c.starts_with(word)) {
            take(cmd, false, word);
        }
    } else {
        let (dir, prefix) = match word.rfind('/') {
            Some(i) => (if i == 0 { "/" } else { &word[..i] }, &word[i + 1..]),
            None => (".", word),
        };
        if let Some(d) = fs.resolve(cwd, dir).filter(|&d| fs.is_dir(d)) {
            let mut ids = [ROOT; 64];
            let n = fs.list(d, &mut ids);
            for &id in &ids[..n] {
                let name = fs.name(id);
                if !name.starts_with(prefix) {
                    continue;
                }
                if fs.is_dir(id) {
                    let mut b = [0u8; NAME_MAX + 1];
                    b[..name.len()].copy_from_slice(name.as_bytes());
                    b[name.len()] = b'/';
                    take(core::str::from_utf8(&b[..name.len() + 1]).unwrap_or(name), true, prefix);
                } else {
                    take(name, false, prefix);
                }
            }
        }
    }
    c.len = clen;
    c.add[..clen].copy_from_slice(&common[..clen]);
    if c.count == 1 && !last_dir && c.len < c.add.len() {
        c.add[c.len] = b' ';
        c.len += 1;
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::string::String;
    use std::vec::Vec;

    fn fs() -> (Vfs<32>, Id) {
        let mut fs = Vfs::<32>::new();
        let home = fs.mkdir(ROOT, "home").unwrap();
        fs.mkdir(home, "documenti").unwrap();
        fs.mkdir(home, "download").unwrap();
        fs.add_file(home, "note.txt", "riga 1\nriga 2").unwrap();
        fs.add_file(home, "script.txt", "echo ciao").unwrap();
        (fs, home)
    }

    fn run(fs: &mut Vfs<32>, cwd: &mut Id, line: &str) -> (Result<Done, &'static str>, Vec<String>) {
        let mut out = Vec::new();
        let r = exec(line, fs, cwd, &mut |s: &str| out.push(s.into()));
        (r, out)
    }

    #[test]
    fn cd_pwd_ls() {
        let (mut f, home) = fs();
        let mut cwd = ROOT;
        assert_eq!(run(&mut f, &mut cwd, "cd home").0, Ok(Done::Ok));
        assert_eq!(cwd, home);
        assert_eq!(run(&mut f, &mut cwd, "pwd").1, ["/home"]);
        assert_eq!(run(&mut f, &mut cwd, "ls").1, ["documenti/", "download/", "note.txt", "script.txt"]);
        assert_eq!(run(&mut f, &mut cwd, "cd note.txt").0, Err("non e' una cartella"));
        assert_eq!(run(&mut f, &mut cwd, "cd /").0, Ok(Done::Ok));
        assert_eq!(run(&mut f, &mut cwd, "cd").0, Ok(Done::Ok));
        assert_eq!(cwd, home, "cd senza argomenti torna a /home");
        assert_eq!(run(&mut f, &mut cwd, "cd nessuna").0, Err("cartella non trovata"));
    }

    #[test]
    fn mkdir_touch_rm() {
        let (mut f, home) = fs();
        let mut cwd = home;
        run(&mut f, &mut cwd, "mkdir prova");
        run(&mut f, &mut cwd, "touch prova/vuoto.txt");
        assert_eq!(run(&mut f, &mut cwd, "ls prova").1, ["vuoto.txt"]);
        assert_eq!(run(&mut f, &mut cwd, "rm prova").0, Err("e' una cartella: usa rm -r"));
        assert_eq!(run(&mut f, &mut cwd, "rm -r prova").0, Ok(Done::Ok));
        assert!(f.lookup(home, "prova").is_none());
        assert_eq!(run(&mut f, &mut cwd, "rm -r /home").0, Err("non si cancella la cartella corrente"));
        assert_eq!(run(&mut f, &mut cwd, "mkdir note.txt").0, Err("esiste gia'"));
    }

    #[test]
    fn mv_and_cp() {
        let (mut f, home) = fs();
        let mut cwd = home;
        assert_eq!(run(&mut f, &mut cwd, "mv note.txt documenti").0, Ok(Done::Ok));
        assert_eq!(run(&mut f, &mut cwd, "cat documenti/note.txt").1, ["riga 1", "riga 2"]);
        assert_eq!(run(&mut f, &mut cwd, "mv documenti/note.txt appunti.txt").0, Ok(Done::Ok));
        assert!(f.lookup(home, "appunti.txt").is_some());
        assert_eq!(run(&mut f, &mut cwd, "cp appunti.txt download/copia.txt").0, Ok(Done::Ok));
        assert_eq!(run(&mut f, &mut cwd, "cat download/copia.txt").1, ["riga 1", "riga 2"]);
        assert_eq!(run(&mut f, &mut cwd, "cp documenti download").0, Ok(Done::Ok));
        assert_eq!(run(&mut f, &mut cwd, "ls download").1, ["documenti/", "copia.txt"]);
        assert_eq!(run(&mut f, &mut cwd, "mv /home download").0, Err("cartella dentro se stessa"));
        assert_eq!(run(&mut f, &mut cwd, "mv script.txt appunti.txt").0, Err("esiste gia'"));
    }

    #[test]
    fn shell_commands_see_cwd() {
        let (mut f, home) = fs();
        let mut cwd = home;
        assert_eq!(run(&mut f, &mut cwd, "run script.txt").1, ["ciao"]);
        assert_eq!(run(&mut f, &mut cwd, "echo a b").1, ["a b"]);
        assert_eq!(run(&mut f, &mut cwd, "boh").0, Err("comando sconosciuto: scrivi help"));
        assert_eq!(run(&mut f, &mut cwd, "clear").0, Ok(Done::Clear));
        assert_eq!(run(&mut f, &mut cwd, "cat documenti").0, Err("e' una cartella"));
    }

    fn comp(f: &Vfs<32>, cwd: Id, line: &str) -> (String, usize, Vec<String>) {
        let mut all = Vec::new();
        let c = complete(line, f, cwd, &mut |s: &str| all.push(s.into()));
        (c.text().into(), c.count, all)
    }

    #[test]
    fn complete_commands_and_paths() {
        let (f, home) = fs();
        assert_eq!(comp(&f, home, "mk"), ("dir ".into(), 1, vec!["mkdir".into()]));
        assert_eq!(comp(&f, home, "c").1, 4, "cat cd clear cp: nessuna aggiunta comune");
        assert_eq!(comp(&f, home, "c").0, "");
        assert_eq!(comp(&f, home, "cd do"), ("".into(), 2, vec!["documenti/".into(), "download/".into()]));
        assert_eq!(comp(&f, home, "cd doc").0, "umenti/");
        assert_eq!(comp(&f, home, "cat no").0, "te.txt ");
        assert_eq!(comp(&f, home, "ls /ho").0, "me/");
        assert_eq!(comp(&f, ROOT, "ls home/s").0, "cript.txt ");
        assert_eq!(comp(&f, home, "cat zz").1, 0);
    }
}
