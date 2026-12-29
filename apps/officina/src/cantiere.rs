//! Il cantiere: un progetto senza un programma pronto si compila qui, dai suoi sorgenti. Gli attrezzi (compilatore,
//! `make`, intestazioni) arrivano al momento e stanno solo nella memoria di questa officina: finita lei, spariti.
//! Quello che scarica lo scaricano attrezzi fidati; il codice del progetto gira dopo, senza rete (`unshare`).
use crate::app::{sgonfia, Fabbrica};
use crate::catalogo::{self, Catalogo};
use crate::progetto::{archivio, elf, elfi, zip, Pezzo, Progetto};
use crate::{passo, Res};
use haiku_pkg::{EXEC, LINK};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader};
use std::os::unix::fs::{symlink, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Come {
    Rust,
    Go,
    CMake,
    Meson,
    Configure,
    Qmake,
    Make,
    /// Un installer `.sh`: non si compila niente, si vede cosa installa.
    Script,
}

const LAVORO: &str = "/var/tmp/cantiere";
/// Dove il progetto «installa» i suoi file.
const PACCO: &str = "/var/tmp/pacco";
/// Quello che uno script di compilazione dà per scontato, e il compilatore C.
const BASE: &str = "bash,dash,coreutils,sed,grep,mawk,findutils,diffutils,tar,gzip,xz-utils,patch,make,file,ca-certificates";
const C: &str = "gcc,g++,libc6-dev,pkg-config";
/// E quello che dà per scontato un installer, più gli attrezzi che nomina.
const DI_SCRIPT: &str = "bash,dash,coreutils,sed,grep,mawk,findutils,diffutils,tar,gzip,xz-utils,bzip2,curl,file,hostname,ncurses-bin,ca-certificates";
const NOMINATI: &[(&str, &str)] = &[("git clone", "git"), ("python3", "python3"), ("perl", "perl-base"), ("unzip", "unzip"), ("zstd", "zstd"), ("wget", "wget"), ("gpg", "gpg"), ("make ", "make,gcc,libc6-dev"), ("jq", "jq")];

/// Pacchetti `-dev` che non si chiamano come la libreria.
const DEV: &[(&str, &str)] = &[
    ("ncurses", "libncurses-dev"), ("ncursesw", "libncurses-dev"), ("curses", "libncurses-dev"), ("tinfo", "libncurses-dev"), ("panel", "libncurses-dev"), ("panelw", "libncurses-dev"), ("form", "libncurses-dev"), ("menu", "libncurses-dev"),
    ("z", "zlib1g-dev"), ("zlib", "zlib1g-dev"), ("ssl", "libssl-dev"), ("crypto", "libssl-dev"), ("openssl", "libssl-dev"), ("curl", "libcurl4-openssl-dev"), ("libcurl", "libcurl4-openssl-dev"),
    ("sqlite", "libsqlite3-dev"), ("bz2", "libbz2-dev"), ("bzip2", "libbz2-dev"), ("lzma", "liblzma-dev"), ("liblzma", "liblzma-dev"), ("boost", "libboost-all-dev"), ("git2", "libgit2-dev"), ("ssh2", "libssh2-1-dev"), ("ssh", "libssh-dev"),
    ("event", "libevent-dev"), ("event_core", "libevent-dev"), ("uuid", "uuid-dev"), ("pcre", "libpcre3-dev"), ("yaml", "libyaml-dev"), ("dbus", "libdbus-1-dev"), ("udev", "libudev-dev"), ("asound", "libasound2-dev"), ("alsa", "libasound2-dev"),
    ("onig", "libonig-dev"), ("lua", "liblua5.4-dev"), ("magic", "libmagic-dev"), ("jansson", "libjansson-dev"), ("sensors", "libsensors-dev"), ("nl", "libnl-3-dev"), ("hwloc", "libhwloc-dev"), ("cap", "libcap-dev"), ("gettext", "gettext"),
    ("gtk+-3.0", "libgtk-3-dev"), ("gtk3", "libgtk-3-dev"), ("gtk4", "libgtk-4-dev"), ("gobject-2.0", "libglib2.0-dev"), ("gio-2.0", "libglib2.0-dev"), ("gio-unix-2.0", "libglib2.0-dev"), ("gmodule-2.0", "libglib2.0-dev"), ("gmodule-export-2.0", "libglib2.0-dev"), ("gthread-2.0", "libglib2.0-dev"),
    ("pango", "libpango1.0-dev"), ("pangocairo", "libpango1.0-dev"), ("wayland-client", "libwayland-dev"), ("wayland-cursor", "libwayland-dev"), ("wayland-scanner", "libwayland-dev"),
];
/// I moduli di Qt che un progetto nomina, col pacchetto per Qt 6 e per Qt 5.
const QT: &[(&str, &str, &str)] = &[
    ("", "qt6-base-dev", "qtbase5-dev"), ("svg", "qt6-svg-dev", "libqt5svg5-dev"), ("lrelease", "qt6-l10n-tools", "qttools5-dev-tools"), ("linguisttools", "qt6-tools-dev,qt6-tools-dev-tools,qt6-l10n-tools", "qttools5-dev,qttools5-dev-tools"),
    ("qml", "qt6-declarative-dev", "qtdeclarative5-dev"), ("quick", "qt6-declarative-dev", "qtdeclarative5-dev"), ("multimedia", "qt6-multimedia-dev", "qtmultimedia5-dev"), ("x11extras", "", "libqt5x11extras5-dev"),
];
/// Attrezzi che i file nominano.
const ATTREZZI: &[(&str, &str)] = &[
    ("BISON", "bison"), ("bison", "bison"), ("YACC", "bison"), ("AM_PROG_LEX", "flex"), ("flex", "flex"), ("FLEX", "flex"), ("python3", "python3"), ("Python3", "python3"), ("import('python')", "python3"), ("perl", "perl"), ("scdoc", "scdoc"), ("msgfmt", "gettext"), ("GETTEXT", "gettext"), ("i18n", "gettext"), ("ninja", "ninja-build"), ("help2man", "help2man"),
    ("intltool", "intltool"), ("INTLTOOL", "intltool"), ("vala", "valac"), ("yelp", "yelp-tools"), ("itstool", "itstool"), ("appstream-util", "appstream-util"), ("desktop-file-", "desktop-file-utils"), ("gtk-update-icon-cache", "gtk-update-icon-cache"), ("extra-cmake-modules", "extra-cmake-modules"), ("ECM", "extra-cmake-modules"), ("GLIB_", "libglib2.0-dev"), ("gtk+-3.0", "libgtk-3-dev"),
];
/// Pezzi del C di base, o cose che un programma da terminale può perdere.
const NON_SERVE: &[&str] = &["m", "c", "dl", "rt", "pthread", "threads", "util", "socket", "nsl", "resolv", "gcc", "stdc++", "git", "doxygen", "python3", "python", "perl", "pkgconfig", "check", "cmocka", "gtest", "systemd", "libsystemd", "bash-completion", "intl", "iconv", "openmp"];

/// Un progetto da compilare: sorgenti, come si fa, e cosa serve per farlo.
pub struct Cantiere {
    pub p: Progetto,
    pub come: Come,
    src: Vec<Pezzo>,
    debs: Vec<String>,
    /// Compilatore di Rust o di Go: indirizzo e impronta di ogni pezzo.
    altro: Vec<(String, String)>,
}

/// Come si compila, da quello che c'è nella cartella principale.
pub fn guarda(src: &[Pezzo]) -> Option<Come> {
    let c = |n: &str| src.iter().any(|f| f.0 == n);
    Some(match () {
        _ if c("Cargo.toml") => Come::Rust,
        _ if c("go.mod") => Come::Go,
        _ if c("meson.build") => Come::Meson,
        _ if c("configure") || c("configure.ac") || c("autogen.sh") => Come::Configure,
        _ if c("CMakeLists.txt") => Come::CMake,
        _ if src.iter().any(|f| f.0.ends_with(".pro") && !f.0.contains('/')) => Come::Qmake,
        _ if c("Makefile") || c("makefile") || c("GNUmakefile") => Come::Make,
        _ => return None,
    })
}

/// I file che dicono come si compila, uno dopo l'altro.
fn ricette(src: &[Pezzo]) -> String {
    let e = |n: &str| {
        let f = n.rsplit('/').next().unwrap_or("");
        n.split('/').count() < 4 && (matches!(f, "configure.ac" | "configure.in" | "CMakeLists.txt" | "meson.build" | "autogen.sh") || f.to_lowercase().contains("makefile") || [".mk", ".cmake", ".m4", ".pro", ".pri"].iter().any(|x| f.ends_with(x)))
    };
    src.iter().filter(|f| e(&f.0)).map(|f| String::from_utf8_lossy(&f.1).replace(" (", "(") + "\n").collect()
}

/// Un progetto in Qt: se nomina il 6 e se nomina il 5 (chi non lo dice usa il 5).
fn qt(t: &str) -> Option<(bool, bool)> {
    let c = |n: &[&str]| n.iter().any(|n| t.contains(n));
    let sei = c(&["Qt6", "qt6", "QT_MAJOR_VERSION, 5"]);
    c(&["Qt6", "qt6", "Qt5", "qt5", "\nQT ", "\nQT\t", "\nQT+", "QtWidgets"]).then(|| (sei, !sei || c(&["Qt5", "qt5"])))
}

/// Le librerie che i file del progetto nominano: `pkg-config`, `find_package`, `AC_CHECK_LIB`, `-lx`.
fn nominate(t: &str) -> BTreeSet<String> {
    let mut v = BTreeSet::new();
    // Gli argomenti di una chiamata, senza virgolette, versioni e opzioni.
    let mut dopo = |chi: &str, salta: usize, quanti: usize| {
        for (i, _) in t.match_indices(chi) {
            let r = &t[i + chi.len()..];
            let r = &r[..r.find(')').unwrap_or(r.len()).min(400)];
            let w = r.split([' ', ',', '\n', '\t', '[', ']', '(', '\'', '"', '`']).filter(|w| !w.is_empty());
            v.extend(w.skip(salta).take(quanti).filter(|w| w.starts_with(|c: char| c.is_ascii_alphabetic()) && !w.contains(['$', '{', '/', '='])).filter(|w| !["REQUIRED", "QUIET", "IMPORTED_TARGET", "GLOBAL", "COMPONENTS", "CONFIG", "required", "version", "true", "false"].contains(w)).map(|w| w.to_ascii_lowercase()));
        }
    };
    for (chi, salta, quanti) in [("PKG_CHECK_MODULES(", 1, 6), ("PKG_CHECK_EXISTS(", 0, 4), ("pkg_check_modules(", 1, 6), ("pkg_search_module(", 1, 6), ("find_package(", 0, 1), ("find_library(", 1, 3), ("dependency(", 0, 1), ("AC_CHECK_LIB(", 0, 1), ("AC_SEARCH_LIBS(", 1, 6), ("--libs ", 0, 1), ("--cflags ", 0, 1), ("pkg-config --exists ", 0, 1)] {
        dopo(chi, salta, quanti);
    }
    v.extend(t.split_whitespace().filter_map(|w| w.trim_matches(['"', '\'']).strip_prefix("-l")).filter(|w| w.len() < 30 && w.bytes().all(|c| c.is_ascii_alphanumeric() || b"_-+.".contains(&c))).map(|w| w.to_ascii_lowercase()));
    v
}

/// Il pacchetto con le intestazioni di `n`, se Ubuntu ce l'ha.
fn dev(cat: &Catalogo, n: &str) -> Option<String> {
    let senza = n.strip_prefix("lib").unwrap_or(n);
    if NON_SERVE.contains(&n) || NON_SERVE.contains(&senza) {
        return None;
    }
    if let Some(d) = DEV.iter().find(|d| d.0 == n || d.0 == senza) {
        return Some(d.1.into());
    }
    let s = senza.replace('_', "-");
    // `glib-2.0` è `libglib2.0-dev`, `pcre2-8` è `libpcre2-dev`.
    let corto = s.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.').trim_end_matches('-').to_string();
    [format!("lib{s}-dev"), format!("{s}-dev"), format!("lib{}-dev", s.replacen('-', "", 1)), format!("lib{corto}-dev"), format!("lib{corto}2-dev"), format!("lib{corto}3-dev"), format!("lib{corto}1-dev")].into_iter().find(|x| cat.p.contains_key(x))
}

/// Pacchetti di sistema che una libreria di Rust (`…-sys`) cerca, se il progetto non se la porta dentro.
const SYS: &[(&str, &str)] = &[("openssl-sys", "libssl-dev"), ("libdbus-sys", "libdbus-1-dev"), ("alsa-sys", "libasound2-dev"), ("libudev-sys", "libudev-dev"), ("libsqlite3-sys", "libsqlite3-dev"), ("bindgen", "libclang-dev"), ("cmake", "cmake"), ("ncurses", "libncurses-dev"), ("protobuf-src", "protobuf-compiler"), ("prost-build", "protobuf-compiler"), ("pcap", "libpcap-dev"), ("libseccomp-sys", "libseccomp-dev"), ("autotools", "autoconf"), ("libz-ng-sys", "cmake")];

fn testo<'a>(src: &'a [Pezzo], n: &str) -> std::borrow::Cow<'a, str> {
    String::from_utf8_lossy(src.iter().find(|f| f.0 == n).map_or(&[], |f| &f.1[..]))
}

impl Cantiere {
    /// Decide gli attrezzi. Legge i cataloghi, non scarica altro.
    pub fn nuovo(cat: &mut Catalogo, p: Progetto, src: Vec<Pezzo>, come: Come) -> Res<Cantiere> {
        let t = ricette(&src);
        let liberi = std::fs::read_to_string("/proc/meminfo").ok().and_then(|t| t.lines().find_map(|l| l.strip_prefix("MemAvailable:")?.trim().split(' ').next()?.parse::<u64>().ok())).unwrap_or(0) >> 10;
        let servono = match come { Come::Rust => 3000, Come::Go => 2000, Come::Script => 500, _ if qt(&t).is_some() || t.contains("gtk") => 2000, _ => 1000 };
        if liberi < servono {
            return Err(format!("Va preparato qui, e per farlo servono {},{} GB di memoria liberi: adesso ce ne sono {},{}.", servono / 1000, servono % 1000 / 100, liberi / 1000, liberi % 1000 / 100));
        }
        let c = |n: &str| src.iter().any(|f| f.0 == n);
        let mut serve = BASE.to_string();
        let mut altro = Vec::new();
        if come == Come::Go {
            // Il Go ufficiale sta anche fra i moduli, come uno di loro.
            let b = cat.rete.prendi("https://proxy.golang.org/golang.org/toolchain/@v/list", None, |_| {}).map_err(|_| "Il sito di Go non risponde.")?;
            let num = |v: &str| v.split('.').map(|x| x.parse::<u32>().ok()).collect::<Option<Vec<_>>>();
            let t = String::from_utf8_lossy(&b).into_owned();
            let v = t.lines().filter_map(|l| num(l.strip_prefix("v0.0.1-go")?.strip_suffix(".linux-amd64")?)).max().ok_or("Il sito di Go ha risposto in modo strano.")?;
            let v = v.iter().map(u32::to_string).collect::<Vec<_>>().join(".");
            altro.push((format!("https://proxy.golang.org/golang.org/toolchain/@v/v0.0.1-go{v}.linux-amd64.zip"), String::new()));
            if src.iter().any(|f| f.0.ends_with(".go") && !f.0.ends_with("_test.go") && String::from_utf8_lossy(&f.1).contains("import \"C\"")) {
                serve = format!("{serve},{C}");
            }
        } else if come == Come::Script {
            let t = testo(&src, INSTALLER);
            serve = NOMINATI.iter().filter(|n| t.contains(n.0)).fold(DI_SCRIPT.into(), |s, n| format!("{s},{}", n.1));
        } else {
            serve = format!("{serve},{C}");
        }
        if come == Come::Rust {
            let b = cat.rete.prendi("https://static.rust-lang.org/dist/channel-rust-stable.toml", None, |_| {}).map_err(|_| "Il sito di Rust non risponde.")?;
            let t = String::from_utf8_lossy(&b).into_owned();
            for k in ["rustc", "cargo", "rust-std"] {
                let s = t.split_once(&format!("\n[pkg.{k}.target.x86_64-unknown-linux-gnu]\n")).map_or("", |x| x.1);
                let v = |n: &str| s.lines().take_while(|l| !l.starts_with('[')).find_map(|l| l.strip_prefix(n)?.strip_prefix(" = \"")?.strip_suffix('"')).map(String::from);
                altro.push(v("xz_url").zip(v("xz_hash")).ok_or("Il sito di Rust ha risposto in modo strano.")?);
            }
            let l = testo(&src, "Cargo.lock");
            for (k, d) in SYS.iter().filter(|s| l.contains(&format!("name = \"{}\"\n", s.0))) {
                if !(*k == "openssl-sys" && l.contains("name = \"openssl-src\"\n")) {
                    serve += &format!(",{d}");
                }
            }
        }
        match come {
            Come::CMake => serve += ",cmake",
            Come::Meson => serve += ",meson,ninja-build",
            Come::Configure if !c("configure") => serve += ",autoconf,automake,libtool,autopoint,gettext",
            _ => {}
        }
        cat.leggi("universe")?;
        if !matches!(come, Come::Rust | Come::Go | Come::Script) {
            for (k, d) in ATTREZZI {
                if t.contains(k) && !serve.contains(d) {
                    serve += &format!(",{d}");
                }
            }
            if let Some((sei, cinque)) = qt(&t) {
                let t = t.to_lowercase();
                for (_, a, b) in QT.iter().filter(|q| t.contains(q.0)) {
                    for d in [(sei, a), (cinque, b)].into_iter().filter(|d| d.0 && !d.1.is_empty()) {
                        serve += &format!(",{}", d.1);
                    }
                }
            }
            for d in nominate(&t).iter().filter_map(|n| dev(cat, n)).collect::<BTreeSet<_>>() {
                serve += &format!(",{d}");
            }
        }
        // Per compilare non servono né i driver della scheda video né le icone.
        let debs = cat.dipendenze(&[], &serve, &["openssl", "libgl1-mesa-dri", "libegl-mesa0", "libglx-mesa0", "humanity-icon-theme"].map(String::from))?;
        Ok(Cantiere { p, come, src, debs, altro })
    }

    /// Pezzi e byte da scaricare, all'incirca.
    pub fn peso(&self, cat: &Catalogo) -> (usize, u64) {
        let c = match self.come { Come::Rust => 128 << 20, Come::Go => 76 << 20, _ => 0 };
        (self.debs.len() + self.altro.len(), c + self.debs.iter().map(|d| cat.p[d].byte).sum::<u64>())
    }

    /// Scarica gli attrezzi, compila, e dà il progetto coi file pronti.
    pub fn costruisci(self, cat: &mut Catalogo) -> Res<Progetto> {
        let (mut p, peso) = (self.p, Cantiere::peso(&Cantiere { p: Progetto::default(), come: self.come, src: Vec::new(), debs: self.debs.clone(), altro: Vec::new() }, cat).1);
        if !in_haiku() {
            return Err("Si compila solo dentro HaikuOS.".into());
        }
        let (mut fatti, mut alt, mut librerie) = (0u64, Vec::new(), BTreeMap::new());
        let tot = self.debs.len() + self.altro.len();
        for (i, (url, sha)) in self.altro.iter().enumerate() {
            let testo = format!("Scarico {} ({} di {tot})", if self.come == Come::Go { "Go" } else { "Rust" }, i + 1);
            let b = cat.rete.prendi(url, None, |n| {
                fatti = fatti.wrapping_add(n);
                passo(10 + fatti * 20 / peso.max(1), &testo);
            }).map_err(|_| "Il compilatore non si scarica: riprova più tardi.")?;
            if !sha.is_empty() {
                catalogo::controlla(&b, sha)?;
            }
            passo(10 + fatti * 20 / peso.max(1), "Preparo il compilatore");
            let rotto = "Il compilatore scaricato è rovinato.";
            if self.come == Come::Go {
                let tieni = |n: &str| n.split_once("linux-amd64/").map(|x| x.1).filter(|n| !["test/", "doc/", "api/"].iter().any(|d| n.starts_with(d)) && !n.contains("/testdata/") && !n.ends_with("_test.go")).map(|n| format!("/usr/local/go/{n}"));
                for (n, b) in zip(&b, tieni).ok_or(rotto)? {
                    scrivi(&n, &b, eseguibile(&b))?;
                }
            } else {
                let mut e = Ok(());
                archivio(&sgonfia(&b, "xz").ok_or(rotto)?, |n, d, f| {
                    // `rustc-1.90.0-…/rustc/bin/rustc`: via le prime due cartelle, e i manuali.
                    if let Some(n) = n.splitn(3, '/').nth(2).filter(|n| (n.starts_with("bin/") || n.starts_with("lib/")) && !n.contains("/share/")) {
                        e = e.clone().and_then(|_| if f == LINK { lega(&format!("/usr/local/{n}"), &String::from_utf8_lossy(d)) } else { scrivi(&format!("/usr/local/{n}"), d, eseguibile(d)) });
                    }
                }).ok_or(rotto)?;
                e?;
            }
        }
        for (i, d) in self.debs.iter().enumerate() {
            let (file, byte, sha) = { let x = &cat.p[d]; (x.file.clone(), x.byte, x.sha.clone()) };
            let testo = format!("Scarico gli attrezzi: {d} ({} di {tot})", self.altro.len() + i + 1);
            let b = cat.ubuntu(&file, Some(byte), |n| {
                fatti = fatti.wrapping_add(n);
                passo(10 + fatti * 20 / peso.max(1), &testo);
            })?;
            catalogo::controlla(&b, &sha)?;
            Fabbrica::stendi(&b, &mut alt, &mut librerie, |n, d, f| if f == LINK { lega(&format!("/{n}"), &String::from_utf8_lossy(d)) } else { scrivi(&format!("/{n}"), d, f == EXEC) })?;
        }
        for (l, a) in alt.into_iter().chain([("usr/bin/sh".into(), "usr/bin/dash".into())]) {
            if Path::new(&format!("/{a}")).exists() && !Path::new(&format!("/{l}")).exists() {
                lega(&format!("/{l}"), &format!("/{a}"))?;
            }
        }
        // I certificati, per chi scarica le librerie del progetto.
        let mut ca = Vec::new();
        raccogli(Path::new("/usr/share/ca-certificates"), "", &mut ca)?;
        let ca = ca.iter().map(|f| String::from_utf8_lossy(&f.1) + "\n").collect::<String>() + &crate::rete::di_prova();
        scrivi("/etc/ssl/certs/ca-certificates.crt", ca.as_bytes(), false)?;
        for (n, b, f) in &self.src {
            let n = format!("{LAVORO}/{n}");
            if *f == LINK { lega(&n, &String::from_utf8_lossy(b))? } else { scrivi(&n, b, *f == EXEC)? }
        }
        std::fs::create_dir_all(format!("{PACCO}/usr/bin")).map_err(|e| e.to_string())?;
        if self.come == Come::Script {
            return installa(p, &testo(&self.src, INSTALLER), &librerie);
        }

        let (prima, poi) = self.come.fa(&self.src);
        // Quanti pezzi si compileranno, più o meno: serve solo alla barra.
        let quanti = match self.come {
            Come::Rust => testo(&self.src, "Cargo.lock").matches("[[package]]").count().max(20) * 7 / 10,
            Come::Go => 250,
            _ => self.src.iter().filter(|f| [".c", ".cc", ".cpp", ".cxx"].iter().any(|e| f.0.ends_with(e))).count().max(5) * 2,
        };
        if !prima.is_empty() {
            esegui(&prima, true, None, |_| passo(31, "Scarico le librerie del progetto"))?;
        }
        let mut n = 0;
        esegui(&poi, false, None, |l| {
            if let Some(c) = cosa(l) {
                n += 1;
                passo(33 + (27 * n / quanti as u64).min(26), &format!("Compilo {c}"));
            }
        })?;
        passo(60, "Compilato");
        let mut v = Vec::new();
        raccogli(Path::new(PACCO), "", &mut v)?;
        // Chi non sa «installarsi» lascia il programma accanto ai sorgenti.
        if !v.iter().any(|f| f.2 == EXEC) {
            let mut w = Vec::new();
            raccogli(Path::new(LAVORO), "", &mut w)?;
            let suoi: BTreeSet<&String> = self.src.iter().map(|f| &f.0).collect();
            w.retain(|f| f.2 == EXEC && !suoi.contains(&f.0) && !f.0.contains("test") && !f.0.contains("CMakeFiles") && elf(&f.1).is_some_and(|e| e.programma));
            v.extend(w.into_iter().map(|f| (format!("usr/bin/{}", f.0.rsplit('/').next().unwrap_or("")), f.1, EXEC)));
        }
        if !v.iter().any(|f| f.2 == EXEC && f.0.contains("bin/")) {
            return Err("Si compila, ma non ne esce un programma da avviare: è una libreria.".into());
        }
        let sue: BTreeSet<&str> = v.iter().map(|f| f.0.rsplit('/').next().unwrap_or("")).collect();
        for l in v.iter().filter_map(|f| elf(&f.1)).flat_map(|e| e.serve).filter(|l| !sue.contains(l.as_str())) {
            p.librerie.insert(librerie.get(&l).cloned().unwrap_or(l));
        }
        p.pezzi = v;
        let _ = (std::fs::remove_dir_all(LAVORO), std::fs::remove_dir_all(PACCO), std::fs::remove_dir_all("/usr/local"));
        Ok(p)
    }
}

impl Come {
    pub fn nome(self) -> &'static str {
        match self {
            Come::Rust => "Rust",
            Come::Go => "Go",
            Come::Script => "sh",
            _ => "C",
        }
    }

    /// Due script: quello che scarica (attrezzi fidati), e quello che compila, senza rete.
    fn fa(self, src: &[Pezzo]) -> (String, String) {
        let c = |n: &str| src.iter().any(|f| f.0 == n);
        match self {
            Come::Rust => (
                format!("cargo fetch --target x86_64-unknown-linux-gnu {}", if c("Cargo.lock") { "--locked" } else { "" }),
                "cargo build --release --offline --bins\nfor f in target/release/*; do if [ -f \"$f\" ] && [ -x \"$f\" ]; then case \"$f\" in *.so) ;; *) cp \"$f\" $DESTDIR/usr/bin/ ;; esac; fi; done".into(),
            ),
            Come::Go => (
                if c("vendor/modules.txt") { String::new() } else { "go mod download".into() },
                "go list -f '{{if eq .Name \"main\"}}{{.ImportPath}} {{.Dir}}{{end}}' ./... > /var/tmp/main\n\
                 grep -vE '/(examples?|_?tests?|testing|testdata|internal|hack|scripts?|tools?|benchmarks?|docs?)(/| )' /var/tmp/main > /var/tmp/buoni || true\n\
                 v=$(awk -v d=\"$PWD\" '$2 == d { print $1 }' /var/tmp/buoni)\n\
                 [ -n \"$v\" ] || v=$(cut -d' ' -f1 /var/tmp/buoni)\n\
                 [ -n \"$v\" ] || { echo 'error: è una libreria, non un programma'; exit 1; }\n\
                 go build -v -trimpath -ldflags '-s -w' -o $DESTDIR/usr/bin/ $v"
                    .into(),
            ),
            Come::CMake => (String::new(), "cmake -S . -B _b -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX=/usr -DBUILD_TESTING=OFF\ncmake --build _b\ncmake --install _b --strip || cmake --install _b".into()),
            Come::Meson => (String::new(), "meson setup _b --prefix=/usr --buildtype=release --wrap-mode=nodownload\nmeson compile -C _b\nmeson install -C _b --no-rebuild".into()),
            Come::Configure => (
                String::new(),
                // `-fcommon`: i progetti di prima del 2020 contano sul C di allora.
                format!("{}CFLAGS='-O2 -fcommon' ./configure --prefix=/usr --sysconfdir=/etc\nmake\nmake install", if c("configure") { "" } else if c("autogen.sh") { "NOCONFIGURE=1 ./autogen.sh || autoreconf -fi\n[ -f configure ] || autoreconf -fi\n" } else { "autoreconf -fi\n" }),
            ),
            Come::Qmake => (String::new(), format!("{} PREFIX=/usr\nmake\nmake install INSTALL_ROOT=$DESTDIR", if qt(&ricette(src)).is_some_and(|q| q.0) { "qmake6" } else { "qmake" })),
            Come::Script => Default::default(),
            Come::Make => (String::new(), "make PREFIX=/usr prefix=/usr\nmake install PREFIX=/usr prefix=/usr MANDIR=/usr/share/man || true".into()),
        }
    }
}

/// Cosa si sta compilando, se la riga lo dice: `Compiling serde v1.0`, `gcc … -c foo.c`, `CC foo.o`.
fn cosa(l: &str) -> Option<String> {
    let l = l.trim();
    if let Some(r) = l.strip_prefix("Compiling ") {
        return Some(r.split(' ').next()?.into());
    }
    let w = l.split_whitespace().rfind(|w| [".c", ".cc", ".cpp", ".cxx", ".o"].iter().any(|e| w.ends_with(e)));
    // `go build -v`: un pacchetto per riga.
    w.map(|w| w.rsplit('/').next().unwrap_or(w).to_string()).or_else(|| (!l.contains(' ') && l.len() < 80 && l.bytes().all(|c| c.is_ascii_alphanumeric() || b"/._-".contains(&c)) && !l.is_empty()).then(|| l.into()))
}

/// Fa girare `script` nella cartella dei sorgenti; con `rete` falso il progetto non può uscire. `vede` riceve ogni riga.
/// Con `casa` è un installer: gira lì dentro, da amministratore.
fn esegui(script: &str, rete: bool, casa: Option<&str>, mut vede: impl FnMut(&str)) -> Res<()> {
    extern "C" {
        fn unshare(flags: i32) -> i32;
    }
    let mut c = Command::new("/bin/sh");
    c.args(["-c", &format!("exec 2>&1\nset -e\n{script}\n")]).current_dir(LAVORO).stdin(Stdio::null()).stdout(Stdio::piped()).env_clear().envs([
        ("PATH", "/usr/local/bin:/usr/local/go/bin:/usr/bin:/usr/sbin"), ("HOME", "/var/tmp"), ("DESTDIR", PACCO), ("TERM", "dumb"), ("CI", "1"),
        ("CARGO_HOME", "/var/tmp/cargo"), ("CARGO_INCREMENTAL", "0"), ("CARGO_PROFILE_RELEASE_LTO", "off"), ("CARGO_PROFILE_RELEASE_CODEGEN_UNITS", "16"), ("CARGO_PROFILE_RELEASE_DEBUG", "0"), ("CARGO_PROFILE_RELEASE_STRIP", "symbols"),
        ("SSL_CERT_FILE", "/etc/ssl/certs/ca-certificates.crt"), ("GOTOOLCHAIN", "local"), ("GOPATH", "/var/tmp/go"), ("GOFLAGS", "-buildvcs=false"), ("CGO_ENABLED", if Path::new("/usr/bin/gcc").exists() { "1" } else { "0" }), ("LDFLAGS", "-s"),
    ]);
    if let Some(casa) = casa {
        c.current_dir(casa).env_remove("DESTDIR").envs([("HOME", casa), ("USER", "root"), ("LOGNAME", "root"), ("SHELL", "/bin/bash"), ("LANG", "C.UTF-8"), ("NONINTERACTIVE", "1"), ("DEBIAN_FRONTEND", "noninteractive")]);
        c.env("PATH", format!("/usr/local/bin:/usr/bin:/usr/sbin:{casa}/.local/bin:{casa}/bin"));
    }
    // Utenti propri (dove si è amministratori), rete propria (cioè nessuna).
    let mondo = if casa.is_some() { 0x1000_0000 } else { 0 } | if rete { 0 } else { 0x4000_0000 };
    if mondo != 0 {
        // SAFETY: una sola chiamata di sistema fra `fork` ed `exec`.
        unsafe { c.pre_exec(move || if unshare(mondo) == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) }) };
    }
    let mut f = c.spawn().map_err(|e| format!("Il cantiere non parte ({e})."))?;
    let (mut errore, mut ultima, mut viste) = (None, String::new(), BTreeMap::new());
    for l in BufReader::new(f.stdout.take().ok_or("Il cantiere non parte.")?).split(b'\n').map_while(Result::ok) {
        let l = String::from_utf8_lossy(&l).trim_end().to_string();
        eprintln!("|{l}");
        let basso = l.to_lowercase();
        if errore.is_none() && (["error", "curl: (", "wget: "].iter().any(|e| basso.starts_with(e)) || basso.contains(" error:") || basso.contains("error: ") || basso.contains("*** ") || basso.contains("not found")) && !basso.contains("warning") {
            errore = Some(l.clone());
        }
        vede(&l);
        if !l.is_empty() {
            // Chi aspetta una risposta che non può arrivare ripete la domanda per sempre.
            let n = viste.entry(ultima).and_modify(|n| *n += 1).or_insert(0);
            if casa.is_some() && *n > 200 {
                let _ = (f.kill(), f.wait());
                return Err("L'installer fa delle domande, e qui non può rispondergli nessuno.".into());
            }
            ultima = l;
        }
    }
    if f.wait().is_ok_and(|s| s.success()) {
        return Ok(());
    }
    let e: String = errore.unwrap_or(ultima).chars().take(160).collect();
    Err(format!("{}: {}", if casa.is_some() { "L'installer si è fermato" } else { "La compilazione non è riuscita" }, e.trim()))
}

fn eseguibile(b: &[u8]) -> bool {
    b.starts_with(b"\x7fELF") || b.starts_with(b"#!")
}

fn scrivi(n: &str, b: &[u8], exec: bool) -> Res<()> {
    let e = |e: std::io::Error| if e.raw_os_error() == Some(28) { "La memoria non basta per compilare questo progetto.".to_string() } else { format!("{n}: {e}") };
    let p = Path::new(n);
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(e)?;
    }
    std::fs::write(p, b).map_err(e)?;
    if exec { std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).map_err(e) } else { Ok(()) }
}

fn lega(n: &str, a: &str) -> Res<()> {
    let p = Path::new(n);
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("{n}: {e}"))?;
    }
    let _ = std::fs::remove_file(p);
    symlink(a, p).map_err(|e| format!("{n}: {e}"))
}

pub const INSTALLER: &str = "installer.sh";
/// Lo script è finito bene, ma di programmi non ne ha lasciati.
pub const NIENTE: &str = "Questo script non installa un programma.";
/// Dove l'installer crede di essere amministratore. `sudo` non serve; `apt` segna cosa gli chiedono, e finisce nell'app.
const FINTI: &[(&str, &str)] = &[
    ("sudo", "while :; do case \"$1\" in -u|-g) shift 2;; -*) shift;; *=*) export \"$1\"; shift;; *) break;; esac; done\n[ $# = 0 ] || exec \"$@\""),
    ("apt-get", "for a; do case \"$a\" in install) i=1;; -*|*/*) ;; *) [ -z \"$i\" ] || echo \"${a%%=*}\" >> /var/tmp/chiesti;; esac; done"),
];

/// L'opzione con cui un installer smette di fare domande, se la spiega o la riconosce.
fn zitto(t: &str) -> &'static str {
    let ha = |o: &str| t.lines().any(|l| l.trim().trim_start_matches('(').strip_prefix(o).is_some_and(|r| r.starts_with([')', '|', ',', ' ', '\t'])) || l.contains(&format!("|{o})")) || l.contains(&format!("| {o})")));
    ["--unattended", "--batch", "--yes", "--accept", "-y"].into_iter().find(|o| ha(o)).unwrap_or(if ha("-b") && t.contains("batch") { "-b" } else { "" })
}

/// Tutto quello che c'è sul disco adesso, tranne ciò che non resta: quanto è lungo e quando è cambiato.
fn adesso(d: &Path, v: &mut BTreeMap<String, (u64, i64, i64)>) {
    use std::os::unix::fs::MetadataExt;
    for f in std::fs::read_dir(d).into_iter().flatten().flatten() {
        let p = f.path().to_string_lossy()[1..].to_string();
        match f.metadata() {
            Ok(m) if m.is_dir() => if !["proc", "dev", "sys", "tmp", "var", "run"].contains(&&p[..]) { adesso(&f.path(), v) },
            Ok(m) => _ = v.insert(p, (m.len(), m.mtime(), m.mtime_nsec())),
            _ => {}
        }
    }
}

/// Lancia l'installer in questo sistema vuoto e raccoglie quello che ha messo sul disco.
fn installa(mut p: Progetto, script: &str, librerie: &BTreeMap<String, String>) -> Res<Progetto> {
    let casa = format!("/opt/{}", if p.nome.is_empty() { "app" } else { &p.nome });
    for (n, s) in FINTI {
        scrivi(&format!("/usr/bin/{n}"), format!("#!/bin/sh\n{s}\n").as_bytes(), true)?;
    }
    lega("/usr/bin/apt", "apt-get")?;
    // Gli attrezzi sono quelli di Ubuntu: chi guarda dove si trova deve trovare quella.
    scrivi("/etc/os-release", b"NAME=\"Ubuntu\"\nID=ubuntu\nID_LIKE=debian\nVERSION_ID=\"24.04\"\nVERSION_CODENAME=noble\nPRETTY_NAME=\"Ubuntu 24.04 LTS\"\n", false)?;
    std::fs::create_dir_all(&casa).map_err(|e| e.to_string())?;
    std::fs::create_dir_all("/usr/local/bin").map_err(|e| e.to_string())?;
    let (mut prima, mut poi) = (BTreeMap::new(), BTreeMap::new());
    adesso(Path::new("/"), &mut prima);
    let mut n = 0u64;
    passo(33, "Eseguo l'installer");
    esegui(&format!("exec {}{LAVORO}/{INSTALLER} {}", if script.starts_with("#!") { "" } else { "sh " }, zitto(script)), true, Some(&casa), |_| {
        n += 1;
        passo(33 + 26 * n / (n + 40), "Eseguo l'installer");
    })?;
    passo(60, "Raccolgo quello che ha installato");
    adesso(Path::new("/"), &mut poi);
    let di_casa = |n: &str| n.strip_prefix(&casa[1..]).is_some_and(|n| ["/.cache/", "/.npm/", "/.bash", "/.profile", "/.zsh", "/.config/fish/"].iter().any(|v| n.starts_with(v)));
    for n in poi.iter().filter(|(n, x)| prima.get(*n) != Some(x) && !di_casa(n)).map(|x| x.0.clone()) {
        let f = format!("/{n}");
        let e = |e: std::io::Error| format!("{f}: {e}");
        if let Ok(a) = std::fs::read_link(&f) {
            p.pezzi.push((n, a.to_string_lossy().as_bytes().to_vec(), LINK));
        } else {
            let b = std::fs::read(&f).map_err(e)?;
            let _ = std::fs::remove_file(&f);
            let x = eseguibile(&b) as u32 * EXEC;
            p.pezzi.push((n, b, x));
        }
    }
    // I comandi: i programmi nelle cartelle `bin`, o se non ce ne sono quelli più in superficie.
    let vero = |n: &str| p.pezzi.iter().find(|f| f.0 == n).is_some_and(|f| f.2 == EXEC && !n.contains(".so") && elf(&f.1).is_none_or(|e| e.programma));
    let arriva = |n: &str| (0..5).try_fold(n.to_string(), |n, _| match p.pezzi.iter().find(|f| f.0 == n && f.2 == LINK) {
        Some(f) => { let a = String::from_utf8_lossy(&f.1); if let Some(a) = a.strip_prefix('/') { Some(a.into()) } else { Some(format!("{}/{a}", n.rsplit_once('/')?.0)) } }
        None => Some(n),
    }).is_some_and(|n| vero(&n));
    let cartella = |n: &str| n.rsplit('/').nth(1).unwrap_or("").to_string();
    let mut k: Vec<&str> = p.pezzi.iter().map(|f| &f.0[..]).filter(|n| ["bin", "sbin"].contains(&&cartella(n)[..]) && arriva(n)).collect();
    if k.is_empty() {
        let su = p.pezzi.iter().filter(|f| vero(&f.0)).map(|f| f.0.matches('/').count()).min().unwrap_or(0);
        k = p.pezzi.iter().filter(|f| vero(&f.0) && f.0.matches('/').count() == su).map(|f| &f.0[..]).collect();
    }
    // Prima quelli messi dove tutti li trovano.
    k.sort_by_key(|n| !n.starts_with("usr/"));
    let nome = |n: &str| n.rsplit('/').next().unwrap_or(n).to_string();
    p.comandi = k.iter().filter(|n| !nome(n).contains("uninstall")).map(|n| (nome(n), n.to_string())).collect();
    if p.nome.is_empty() {
        p.nome = p.comandi.first().map_or(String::new(), |c| c.0.to_ascii_lowercase());
    }
    if p.comandi.is_empty() {
        return Err(NIENTE.into());
    }
    let sue: BTreeSet<String> = p.pezzi.iter().map(|f| nome(&f.0)).collect();
    // Quelle a 32 bit qui non ci sono: si cercano per nome.
    p.librerie = elfi(&p.pezzi).into_iter().flat_map(|e| { let p = e.piccolo; e.serve.into_iter().map(move |l| (l, p)) }).filter(|l| !sue.contains(&l.0)).map(|(l, p)| librerie.get(&l).filter(|_| !p).cloned().unwrap_or(l)).collect();
    p.librerie.extend(std::fs::read_to_string("/var/tmp/chiesti").unwrap_or_default().lines().map(String::from));
    let _ = (std::fs::remove_dir_all(LAVORO), std::fs::remove_dir_all("/opt"), std::fs::remove_dir_all("/usr/local"));
    Ok(p)
}

/// Un'app di Flathub che prende il suo programma da un altro sito: `pezzi` sono quello che ha scaricato e gli attrezzi per
/// aprirlo. Lo apre il suo `apply_extra`, senza rete; dà quello che ne esce.
pub fn extra(pezzi: Vec<Pezzo>) -> Res<Vec<Pezzo>> {
    if !in_haiku() {
        return Err("Quest'app si prepara solo dentro HaikuOS.".into());
    }
    for (n, b, f) in pezzi {
        let n = format!("/{n}");
        if f == LINK { lega(&n, &String::from_utf8_lossy(&b))? } else { scrivi(&n, &b, f == EXEC)? }
    }
    esegui("PATH=/app/bin:$PATH LD_LIBRARY_PATH=/app/lib exec /app/bin/apply_extra", false, Some("/app/extra"), |_| {})?;
    let mut v = Vec::new();
    raccogli(Path::new("/app/extra"), "app/extra/", &mut v)?;
    let _ = std::fs::remove_dir_all("/app");
    Ok(v)
}

/// Un errore qui non deve toccare un computer vero: il cantiere scrive in `/usr`.
fn in_haiku() -> bool {
    std::fs::read_to_string("/etc/os-release").is_ok_and(|t| t.contains("ID=haikuos"))
}

/// Un installer dal suo nome e dal suo testo: che app è, se si capisce, e da dove dice di scaricare.
pub fn installer(file: &str, b: Vec<u8>) -> (Progetto, Vec<Pezzo>) {
    let t = String::from_utf8_lossy(&b[..b.len().min(1 << 20)]).into_owned();
    let nome = crate::progetto::pulito(file.trim_end_matches(".sh").trim_end_matches(".run")).to_ascii_lowercase();
    let nome = nome.split(['-', '_', '.', ' ']).filter(|p| p.contains(char::is_alphabetic) && !["install", "installer", "setup", "get", "run", "bootstrap", "init", "latest", "script"].contains(p)).collect::<Vec<_>>().join("-");
    let nome: String = nome.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
    let mut siti: Vec<&str> = t.split("https://").skip(1).filter_map(|r| r.split(|c: char| !c.is_ascii_alphanumeric() && !".-".contains(c)).next()).filter(|s| s.contains('.')).collect();
    siti.sort_unstable();
    siti.dedup();
    let cosa = if siti.is_empty() { "Un installer con tutto dentro".into() } else { format!("Un installer che usa {}{}", siti[..siti.len().min(3)].join(", "), if siti.len() > 3 { "…" } else { "" }) };
    (Progetto { nome, cosa, ..Progetto::default() }, vec![(INSTALLER.into(), b, EXEC)])
}

/// Tutti i file sotto `d`, tranne quelli che nell'app non vanno.
fn raccogli(d: &Path, pre: &str, v: &mut Vec<Pezzo>) -> Res<()> {
    let e = |e: std::io::Error| format!("{pre}: {e}");
    for f in std::fs::read_dir(d).map_err(e)?.map_while(Result::ok) {
        let n = format!("{pre}{}", f.file_name().to_string_lossy());
        let t = f.file_type().map_err(e)?;
        if t.is_dir() {
            raccogli(&f.path(), &format!("{n}/"), v)?;
        } else if t.is_symlink() {
            v.push((n, std::fs::read_link(f.path()).map_err(e)?.to_string_lossy().as_bytes().to_vec(), LINK));
        } else {
            let b = std::fs::read(f.path()).map_err(e)?;
            let x = eseguibile(&b);
            v.push((n, b, x as u32 * EXEC));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installer_sh() {
        let i = |f: &str, t: &str| { let (p, s) = installer(f, t.into()); assert_eq!(s[0].0, INSTALLER); (p.nome, p.cosa) };
        for (f, n) in [("install.sh", ""), ("get-docker.sh", "docker"), ("Miniconda3-latest-Linux-x86_64.sh", "miniconda3"), ("rustup-init.sh", "rustup"), ("a\"b..sh", "ab"), ("Figlet 2.2.5 (1).sh", "figlet")] {
            assert_eq!(i(f, "").0, n, "{f}");
        }
        assert_eq!(i("x.sh", "curl https://b.org/y | sh; # https://a.com https://b.org/z https:// https://$v/").1, "Un installer che usa a.com, b.org");
        for (t, o) in [
            ("apt-get install -y curl", ""),
            ("case $1 in\n  -y|--yes) y=1;;\nesac", "--yes"),
            ("  --unattended   no questions", "--unattended"),
            ("-b           run install in batch mode", "-b"),
            ("-b dir", ""),
            ("while getopts; do case a in q|--batch) ;; esac", "--batch"),
        ] {
            assert_eq!(zitto(t), o, "{t}");
        }
    }

    #[test]
    fn capisce_come_si_compila() {
        let f = |v: &[&str]| v.iter().map(|n| (n.to_string(), Vec::new(), 0)).collect::<Vec<Pezzo>>();
        assert_eq!(guarda(&f(&["Cargo.toml", "Makefile"])), Some(Come::Rust));
        assert_eq!(guarda(&f(&["go.mod", "Makefile"])), Some(Come::Go));
        assert_eq!(guarda(&f(&["configure.ac", "Makefile.am"])), Some(Come::Configure));
        assert_eq!(guarda(&f(&["src/Makefile"])), None);
        let v: Vec<Pezzo> = vec![
            ("configure.ac".into(), b"PKG_CHECK_MODULES([NC], [ncursesw >= 6.0])\nAC_CHECK_LIB([m], [cos])\nPKG_CHECK_MODULES(EV, libevent_core >= 2 libevent >= 2)".to_vec(), 0),
            ("CMakeLists.txt".into(), b"find_package(OpenSSL 3 REQUIRED)\npkg_check_modules(GLIB REQUIRED glib-2.0)".to_vec(), 0),
            ("src/Makefile".into(), b"LIBS = -lz $(shell pkg-config --libs libpcre2-8)".to_vec(), 0),
        ];
        let n = nominate(&ricette(&v));
        assert_eq!((qt("QT += widgets"), qt("\nQT += svg"), qt("find_package(Qt6 COMPONENTS Svg)"), qt("NAMES Qt6 Qt5")), (None, Some((false, true)), Some((true, false)), Some((true, true))));
        assert!(["ncursesw", "m", "libevent_core", "libevent", "openssl", "glib-2.0", "z", "libpcre2-8"].iter().all(|x| n.contains(*x)), "{n:?}");
        for (l, c) in [("   Compiling serde v1.0.2", Some("serde")), ("gcc -O2 -c -o src/a.o src/a.c", Some("a.c")), ("  CC       foo.o", Some("foo.o")), ("golang.org/x/sys/unix", Some("golang.org/x/sys/unix")), ("checking for gcc... yes", None), ("", None)] {
            assert_eq!(cosa(l).as_deref(), c, "{l}");
        }
    }
}
