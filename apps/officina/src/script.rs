//! Un programma che parte solo con un altro: un `.jar` vuole Java, un `.py` Python. Diventa un'app con dentro quello giusto e le
//! librerie che nomina. Il file della persona non si tocca: nell'app ce n'è una copia.
use crate::progetto::{indice, pulito, Progetto};
use crate::Res;
use haiku_pkg::EXEC;

/// Lingua, estensioni, comando, pacchetti. Python e Java hanno regole loro.
const LINGUE: &[(&[&str], &str, &str)] = &[(&["pl"], "perl", "perl"), (&["rb"], "ruby", "ruby"), (&["tcl"], "wish", "tk"), (&["lua"], "lua5.4", "lua5.4"), (&["php"], "php", "php-cli")];
/// Dove la libreria di Python non si chiama come il suo pacchetto.
const PACCHETTI: &[(&str, &str)] = &[
    ("tkinter", "tk"), ("turtle", "tk"), ("cv2", "opencv"), ("Crypto", "pycryptodome"), ("Cryptodome", "pycryptodome"), ("wx", "wxgtk4.0"), ("ImageTk", "pil.imagetk"), ("QtWebEngineWidgets", "pyqt5.qtwebengine"),
];
/// Le librerie che Python ha già.
const SUE: &str = "abc antigravity argparse array ast asyncio atexit base64 bdb binascii bisect builtins bz2 cProfile calendar cmath cmd code codecs codeop collections colorsys compileall concurrent configparser contextlib contextvars copy copyreg csv ctypes curses dataclasses datetime dbm decimal difflib dis doctest email encodings ensurepip enum errno faulthandler fcntl filecmp fileinput fnmatch fractions ftplib functools gc getopt getpass gettext glob graphlib grp gzip hashlib heapq hmac html http idlelib imaplib importlib inspect io ipaddress itertools json keyword linecache locale logging lzma mailbox marshal math mimetypes mmap modulefinder msvcrt multiprocessing netrc numbers opcode operator optparse os pathlib pdb pickle pickletools pkgutil platform plistlib poplib posix pprint profile pstats pty pwd py_compile pyclbr pydoc queue quopri random re readline reprlib resource rlcompleter runpy sched secrets select selectors shelve shlex shutil signal site smtplib socket socketserver sqlite3 ssl stat statistics string stringprep struct subprocess symtable sys sysconfig syslog tabnanny tarfile tempfile termios textwrap this threading time timeit token tokenize tomllib trace traceback tracemalloc tty types typing unicodedata unittest urllib uuid venv warnings wave weakref webbrowser winreg winsound wsgiref xml xmlrpc zipapp zipfile zipimport zlib zoneinfo __future__";

fn estensione(file: &str) -> String {
    file.rsplit_once('.').map_or(String::new(), |x| x.1.to_ascii_lowercase())
}

/// Comandi di shell che ci sono sempre, e parole della shell.
const SEMPRE: &str = "echo printf read cd exit return local export set unset shift trap source eval test let declare typeset readonly break continue wait kill jobs bg fg alias type hash ulimit umask getopts pushd popd true false case esac in for select function fi done shopt cat ls cp mv rm mkdir rmdir touch ln chmod chown head tail sort uniq cut tr wc tee date sleep basename dirname pwd seq expr mktemp realpath readlink stat du df md5sum sha1sum sha256sum base64 env nproc id whoami uname yes paste split join comm fold fmt nl od shuf tac truncate timeout install dd sync stty tty who sed grep egrep fgrep find xargs awk sh bash";
/// Parole che stanno davanti a un comando.
const DAVANTI: &str = "if then else elif while until do sudo exec time nohup command builtin";
/// Dove il comando non si chiama come il suo pacchetto.
const COMANDI: &[(&str, &str)] = &[
    ("convert", "imagemagick"), ("identify", "imagemagick"), ("mogrify", "imagemagick"), ("ffprobe", "ffmpeg"), ("ssh", "openssh-client"), ("scp", "openssh-client"), ("notify-send", "libnotify-bin"), ("play", "sox"), ("ping", "iputils-ping"), ("dig", "bind9-dnsutils"),
    ("7z", "p7zip-full"), ("ip", "iproute2"), ("ps", "procps"), ("free", "procps"), ("watch", "procps"), ("pgrep", "procps"), ("pkill", "procps"), ("killall", "psmisc"), ("tput", "ncurses-bin"), ("clear", "ncurses-bin"), ("reset", "ncurses-bin"),
    ("hexdump", "bsdextrautils"), ("column", "bsdextrautils"), ("cal", "ncal"), ("strings", "binutils"), ("uuidgen", "uuid-runtime"), ("python", "python3"),
];

/// Questo script di shell installa un programma, o fa solo una cosa? Chi installa scarica, scrive nelle cartelle di tutti, o si
/// porta dietro un archivio. Nel dubbio si prova: se poi non ha installato niente, è un programma lui.
pub fn installa(b: &[u8]) -> bool {
    const SEGNI: [&str; 14] = ["curl ", "wget ", "apt-get ", "apt install", "dnf ", "yum ", "pacman ", "/usr/local", "/usr/bin/install", "/opt/", "PREFIX", "DESTDIR", "base64 -d", "tar "];
    std::str::from_utf8(b).map_or(true, |t| SEGNI.iter().any(|s| t.contains(s)))
}

/// `file` è uno di questi?
pub fn suo(file: &str) -> bool {
    let e = estensione(file);
    ["jar", "py", "pyw"].contains(&&e[..]) || LINGUE.iter().any(|l| l.0.contains(&&e[..]))
}

/// L'app fatta con `b`, che si chiamava `file`.
pub fn apri(file: &str, b: Vec<u8>) -> Res<Progetto> {
    // Il nome finisce fra virgolette in un comando di shell.
    let base = &file.rsplit('/').next().unwrap_or(file).replace(['"', '$', '`', '\\', '\n'], "_");
    let (stelo, e) = (base.rsplit_once('.').map_or(&base[..], |x| x.0), estensione(base));
    let nome: String = pulito(stelo).to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let nome = nome.trim_matches('-').to_string();
    let mut p = Progetto { nome: if nome.is_empty() { "programma".into() } else { nome }, ..Default::default() };
    let cifre = stelo.find(|c: char| c.is_ascii_digit()).map_or("", |i| &stelo[i..]);
    p.versione = if cifre.contains('.') { cifre.into() } else { "1.0".into() };
    let qui = format!("opt/{}/{base}", p.nome);
    let (serve, comando) = match &e[..] {
        "jar" => java(&b, &mut p)?,
        "py" | "pyw" => {
            let t = String::from_utf8_lossy(&b);
            let v = python(&t);
            let ha = |l: &[&str]| v.iter().any(|s| l.iter().any(|l| s.strip_prefix("python3-").unwrap_or(s).starts_with(l)));
            p.finestre = Some(e == "pyw" || ha(&["tk", "pyqt", "gir1.2-gtk", "pygame", "wxgtk", "kivy", "pyglet"]) || t.contains(".imshow(") || ha(&["matplotlib"]) && t.contains(".show("));
            (v, "/usr/bin/python3".into())
        }
        "sh" | "run" => {
            let (chi, v) = shell(&String::from_utf8_lossy(&b));
            p.finestre = Some(v.iter().any(|c| ["zenity", "yad", "kdialog"].contains(&&c[..])));
            p.anche = v;
            (["bash", "coreutils", "sed", "grep", "findutils", "mawk", chi].map(String::from).to_vec(), chi.into())
        }
        _ => {
            let l = LINGUE.iter().find(|l| l.0.contains(&&e[..])).ok_or("")?;
            p.finestre = Some(e == "tcl");
            (vec![l.2.to_string()], l.1.to_string())
        }
    };
    p.librerie.extend(serve);
    p.pezzi.push((qui.clone(), b, 0));
    let avvia = format!("usr/bin/{}", p.nome);
    p.pezzi.push((avvia, format!("#!/bin/sh\nexec {comando} \"/{qui}\" \"$@\"\n").into(), EXEC));
    Ok(p)
}

/// Quale Java, e come si lancia: quello dei tempi in cui è stato scritto, perché i nuovi rifiutano certe scorciatoie di prima.
fn java(b: &[u8], p: &mut Progetto) -> Res<(Vec<String>, String)> {
    const ROTTO: &str = "Il file .jar è rovinato.";
    let v = indice(b).ok_or(ROTTO)?;
    let m = v.iter().find(|f| f.nome.eq_ignore_ascii_case("META-INF/MANIFEST.MF")).and_then(|f| f.apri(b)).unwrap_or_default();
    // Una riga lunga continua in quella dopo, che comincia con uno spazio.
    let m = String::from_utf8_lossy(&m).replace("\r\n", "\n").replace("\n ", "");
    let c = |k: &str| m.lines().find_map(|l| l.split_once(':').filter(|x| x.0.eq_ignore_ascii_case(k))).map_or("", |x| x.1.trim());
    let primo = c("Main-Class").replace('.', "/") + ".class";
    if primo == ".class" {
        let telefono = !c("MIDlet-1").is_empty();
        return Err(if telefono { "È un programma per i telefoni di una volta: qui non parte." } else { "Questo .jar è un pezzo per altri programmi Java: da solo non parte." }.into());
    }
    let classe = v.iter().find(|f| f.nome == primo).and_then(|f| f.apri(b)).ok_or(ROTTO)?;
    let era = classe.get(6..8).map_or(0, |x| u16::from_be_bytes([x[0], x[1]]));
    if c("Implementation-Version").starts_with(|c: char| c.is_ascii_digit()) {
        p.versione = c("Implementation-Version").into();
    }
    // Che cosa nominano le sue classi: finestre, disegno 3D, JavaFX.
    let segni = [&b"java/awt/"[..], b"javax/swing/", b"org/lwjgl/", b"com/jogamp/", b"javafx/"];
    let mut ha = [false; 5];
    for f in v.iter().filter(|f| f.nome.ends_with(".class")).take(20_000) {
        let Some(d) = f.apri(b) else { continue };
        for (h, s) in ha.iter_mut().zip(segni).filter(|x| !*x.0) {
            *h = d.windows(s.len()).any(|w| w == s);
        }
        if ha == [true; 5] {
            break;
        }
    }
    let fx = ha[4] && !v.iter().any(|f| f.nome.starts_with("javafx/"));
    let n = match era { 0..=52 if !fx => 8, 0..=55 => 11, 56..=61 => 17, 62..=65 => 21, _ => 25 };
    let finestre = ha.contains(&true);
    p.finestre = Some(finestre);
    let mut serve = vec![format!("openjdk-{n}-jre{}", if finestre { "" } else { "-headless" })];
    if ha[2] || ha[3] {
        serve.push("libgl1".into());
    }
    if fx {
        serve.push("openjfx".into());
    }
    if finestre {
        serve.extend([crate::app::XWAYLAND.into(), "fonts-dejavu-core".into()]);
    }
    // Lettere lisce, e niente ponte col lettore di schermo di GNOME, che qui non c'è.
    let mut avvia = format!("env GDK_BACKEND=x11 _JAVA_AWT_WM_NONREPARENTING=1 /usr/lib/jvm/java-{n}-openjdk-amd64/bin/java");
    if finestre {
        avvia += " -Dawt.useSystemAAFontSettings=on -Djavax.accessibility.assistive_technologies=";
    }
    if fx {
        avvia += " --module-path /usr/share/openjfx/lib --add-modules ALL-MODULE-PATH";
    }
    Ok((serve, avvia + " -jar"))
}

/// I pacchetti che servono a uno script di Python: dalle sue righe `import`.
fn python(t: &str) -> Vec<String> {
    let mut serve = vec!["python3".to_string()];
    let mut testo = None;
    for l in t.lines() {
        // Dentro un testo di più righe le parole non sono istruzioni.
        let mut r = l;
        let fuori = testo.is_none();
        while let Some(i) = match testo { Some(q) => r.find(q), None => ["\"\"\"", "'''"].iter().filter_map(|q| r.find(q)).min() } {
            testo = if testo.is_some() { None } else { Some(if r[i..].starts_with('"') { "\"\"\"" } else { "'''" }) };
            r = &r[i + 3..];
        }
        let l = l.trim_start();
        let (da, moduli) = match (l.strip_prefix("import "), l.strip_prefix("from ")) {
            (Some(m), _) if fuori => (false, m),
            (_, Some(m)) if fuori && m.contains(" import ") => (true, m),
            // `gi.require_version("Gtk", "4.0")`: quale versione delle librerie di GNOME.
            _ if fuori && l.starts_with("gi.require_version(") => {
                let v: Vec<&str> = l.split(['"', '\'']).collect();
                if let [_, n, _, ver, ..] = v[..] {
                    serve.push(format!("gir1.2-{}-{ver}", n.to_lowercase()));
                }
                continue;
            }
            _ => continue,
        };
        let moduli = moduli.split('#').next().unwrap_or("");
        let nomi: Vec<&str> = if da { vec![moduli.split(' ').next().unwrap_or("")] } else { moduli.split(',').map(|m| m.split_whitespace().next().unwrap_or("")).collect() };
        for n in nomi {
            let n = n.split('.').next().unwrap_or("");
            // `from . import`: un altro file suo.
            if n.is_empty() || !n.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_') || SUE.split(' ').any(|s| s == n) {
                continue;
            }
            serve.push(format!("python3-{}", PACCHETTI.iter().find(|p| p.0 == n).map_or(n.to_lowercase().replace('_', "-"), |p| p.1.into())));
        }
        serve.extend(PACCHETTI.iter().filter(|p| ["ImageTk", "QtWebEngineWidgets"].contains(&p.0) && moduli.contains(p.0)).map(|p| format!("python3-{}", p.1)));
    }
    serve
}

/// Quale shell vuole uno script, e i pacchetti dei comandi che chiama.
fn shell(t: &str) -> (&'static str, Vec<String>) {
    let chi = t.lines().next().filter(|l| l.starts_with("#!")).and_then(|l| ["zsh", "fish", "ksh"].into_iter().find(|s| l.trim_end().ends_with(s))).unwrap_or("bash");
    let (mut v, mut sue, mut fine) = (Vec::new(), Vec::new(), None);
    for l in t.lines().map(str::trim) {
        // Il testo fra `<<FINE` e `FINE` non è fatto di comandi.
        if let Some(f) = fine {
            fine = (l != f).then_some(f);
            continue;
        }
        if l.starts_with('#') {
            continue;
        }
        fine = l.split_once("<<").map(|x| x.1.trim_start_matches(['-', ' ']).split([' ', '|', '>', ';', ')']).next().unwrap_or("").trim_matches(['"', '\''])).filter(|f| !f.is_empty() && !f.starts_with('<'));
        if let Some((n, _)) = l.split_once("()") {
            sue.push(n.trim_start_matches("function ").trim());
        }
        for p in l.split(['|', ';', '&', '(', '`', '{', '!']) {
            let c = p.split_whitespace().find(|w| !w.contains('=') && !DAVANTI.split(' ').any(|d| d == *w)).unwrap_or("");
            if c.len() > 1 && c.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_+.".contains(&b)) && !SEMPRE.split(' ').any(|s| s == c) && !v.contains(&c) {
                v.push(c);
            }
        }
    }
    v.retain(|c| !sue.contains(c));
    (chi, v.iter().map(|c| COMANDI.iter().find(|x| x.0 == *c).map_or(*c, |x| x.1).to_string()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moduli_di_python() {
        let t = "#!/usr/bin/env python3\n\"\"\"Un gioco.\nfrom the menu import nothing\n\"\"\"\nimport sys, os.path as p, numpy as np  # conti\nfrom PIL import Image, ImageTk\nfrom . import mio\nfrom tkinter import *\nx = '''una riga'''\n    import cv2\ngi.require_version('Gtk', '4.0')\nfrom gi.repository import Gtk\n";
        assert_eq!(python(t), ["python3", "python3-numpy", "python3-pil", "python3-pil.imagetk", "python3-tk", "python3-opencv", "gir1.2-gtk-4.0", "python3-gi"]);
        let p = apri("/home/x/Il mio Gioco 2.py", b"print(1)".to_vec()).unwrap();
        assert_eq!((&p.nome[..], &p.pezzi[0].0[..]), ("il-mio-gioco-2", "opt/il-mio-gioco-2/Il mio Gioco 2.py"));
        let t = "#!/usr/bin/env zsh\n# prova; htop\nsaluta() { figlet -f big \"$1\"; }\nsaluta $(jq .a x) | lolcat && sudo convert a.png b.jpg\nif ping -c1 x; then echo si; fi\ncat <<FINE\nlynx dice; vim\nFINE\nX=3 bc <<< 2; case $1 in\nstart) ffprobe x;;\nesac";
        assert_eq!(shell(t), ("zsh", ["figlet", "jq", "lolcat", "imagemagick", "iputils-ping", "bc"].map(String::from).to_vec()));
        assert!(installa(b"wget x") && installa(b"\xff") && !installa(b"echo ciao"));
        assert!(suo("a/B.JAR") && suo("x.py") && !suo("x.sh") && !suo("py"));
    }
}
