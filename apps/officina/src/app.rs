//! Da un pacchetto Debian e dalle sue dipendenze, un'app sola: si tengono i file che servono a farla girare,
//! al loro posto di Linux (`usr/bin`, `usr/lib`...). Gli script d'installazione non si eseguono: quel che
//! fanno di utile (nomi alternativi, certificati) si rifà qui.
use crate::catalogo::{self, Catalogo, Pacchetto};
use crate::cantiere::{Cantiere, Come};
use crate::progetto::{self, Progetto, Trovato};
use crate::{no, passo, Res};
use haiku_debpkg::{ar_find, tar_walk, Entry};
use haiku_pkg::capo::{Capo, Voce};
use haiku_pkg::{EXEC, LINK};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};

/// Un archivio non compresso più grande di così si rifiuta.
pub const TAR_MAX: u64 = 1 << 30;
/// Comandi che un'app dichiara al massimo.
const COMANDI: usize = 250;
/// Quello che in Ubuntu c'è sempre e nessuno dichiara: una shell coi comandi di base, solo dove manca quello
/// vero, e come sono fatti i terminali.
const SEMPRE: &str = "busybox-static, ncurses-base";
/// Di `libc-bin` serve solo questa cartella: senza, un programma non sa che i caratteri sono UTF-8.
const LINGUA: &str = "usr/lib/locale/C.utf8/";
/// Lo stesso, ma solo per chi ha degli script che li vogliono.
const INTERPRETI: &[(&str, &str)] = &[("bash", "bash"), ("perl", "perl-base"), ("python3", "python3")];
const BASE: &str = "sh ash awk basename cat chmod cp cut date dirname echo env expr false find grep egrep gunzip gzip head hostname id kill less ln ls mkdir mktemp more mv nproc od printf ps pwd readlink realpath rm rmdir sed seq sleep sort stat stty tail tar tee test [ timeout touch tr true tty uname uniq wc which xargs yes";
/// Chi disegna finestre: qui non c'è ancora niente che le mostri.
const FINESTRE: &[&str] = &["libx11-6", "libxcb1", "libwayland-client0"];

/// Un file dell'app: byte già pronti, o dove trovarli.
enum Da {
    /// Pacchetto, percorso nel suo archivio.
    Deb(usize, Vec<u8>),
    Byte(Vec<u8>),
}

struct File {
    da: Da,
    size: u64,
    sha256: [u8; 32],
    flags: u32,
}

fn pronto(b: Vec<u8>, flags: u32) -> File {
    File { size: b.len() as u64, sha256: Sha256::digest(&b).into(), flags, da: Da::Byte(b) }
}

/// Un membro del `.deb` (`control.tar.*`, `data.tar.*`), decompresso.
fn membro(deb: &[u8], nome: &[u8]) -> Res<Vec<u8>> {
    let rotto = "Il pacchetto è rovinato, o non è un pacchetto Debian.";
    let (n, b) = ar_find(deb, |n| n.starts_with(nome)).map_err(no(rotto))?;
    sgonfia(b, n.rsplit(|&c| c == b'.').next().and_then(|f| std::str::from_utf8(f).ok()).unwrap_or("")).ok_or(rotto.into())
}

/// Decomprime `b`; `forma` è come finisce il nome del file.
pub fn sgonfia(b: &[u8], forma: &str) -> Option<Vec<u8>> {
    let mut v = Vec::new();
    match forma {
        "xz" => _ = lzma_rust2::XzReader::new(b, true).take(TAR_MAX).read_to_end(&mut v).ok()?,
        "zst" => _ = ruzstd::decoding::StreamingDecoder::new(b).ok()?.take(TAR_MAX).read_to_end(&mut v).ok()?,
        "gz" => {
            // Intestazione gzip: 10 byte, e il nome se c'è.
            let h = b.get(..10).filter(|h| h.starts_with(b"\x1f\x8b") && h[3] & !8 == 0)?;
            let k = if h[3] & 8 != 0 { b[10..].iter().position(|&c| c == 0)? + 1 } else { 0 };
            v = miniz_oxide::inflate::decompress_to_vec_with_limit(&b[10 + k..], TAR_MAX as usize).ok()?;
        }
        "tar" => v = b.to_vec(),
        _ => return None,
    }
    Some(v)
}

/// Dove sta `p` nell'app, o niente se non serve a farla girare: manuali, traduzioni, servizi di sistema.
fn posto(p: &str) -> Option<String> {
    let p = if ["bin/", "sbin/", "lib/", "lib64/"].iter().any(|d| p.starts_with(d)) { format!("usr/{p}") } else { p.into() };
    const VIA: &[&str] = &[
        "usr/share/doc/", "usr/share/doc-base/", "usr/share/man/", "usr/share/info/", "usr/share/lintian/", "usr/share/bug/", "usr/share/menu/", "usr/share/help/", "usr/share/gtk-doc/", "usr/share/i18n/",
        "usr/share/bash-completion/", "usr/share/zsh/", "usr/share/fish/", "usr/share/icons/", "usr/share/pixmaps/", "usr/share/applications/", "usr/share/metainfo/", "usr/share/appdata/", "usr/share/polkit-1/",
        "usr/share/apport/", "usr/share/initramfs-tools/", "usr/lib/systemd/", "usr/lib/udev/", "usr/lib/tmpfiles.d/", "usr/lib/sysusers.d/", "usr/lib/debug/", "etc/init.d/", "etc/cron", "etc/logrotate.d/", "var/", "boot/",
    ];
    // Un percorso con un a capo o una barra al contrario non è di un pacchetto sano: il formato non lo ammette.
    if VIA.iter().any(|v| p.starts_with(v)) || p.contains('\\') || p.chars().any(char::is_control) {
        return None;
    }
    if let Some(l) = p.strip_prefix("usr/share/locale/") {
        return l.starts_with("it/").then_some(p);
    }
    // Tabelle dei vecchi alfabeti: restano quelle che si incontrano ancora.
    if let Some((_, g)) = p.split_once("/gconv/") {
        return ["gconv-modules", "ISO8859-1.", "ISO8859-15.", "CP1252.", "CP437.", "CP850.", "UTF-16.", "UTF-32.", "UTF-7."].iter().any(|k| g.starts_with(k)).then_some(p);
    }
    Some(p)
}

/// Un file che dice com'è l'app: scheda o icona.
fn da_scheda(n: &str, d: &[u8]) -> bool {
    n.starts_with("usr/share/applications/") || n.ends_with(".png") && d.len() <= 1 << 20
}

#[derive(Default)]
pub struct Fabbrica {
    file: BTreeMap<String, File>,
    debs: Vec<Vec<u8>>,
    /// Interpreti chiamati dagli script.
    script: BTreeSet<&'static str>,
    /// Nomi alternativi chiesti dagli script: collegamento, file.
    alt: Vec<(String, String)>,
}

impl Fabbrica {
    /// Aggiunge i file di un `.deb`, tutti o `solo` quelli di una cartella. Dà quelli lasciati fuori che dicono com'è
    /// l'app (icona, scheda).
    fn metti(&mut self, deb: Vec<u8>, solo: &str) -> Res<Vec<(String, Vec<u8>)>> {
        let posto = |p: &str| posto(p).filter(|p| p.starts_with(solo));
        let (k, tar, mut fuori) = (self.debs.len(), membro(&deb, b"data.tar")?, Vec::new());
        let s = |b: &[u8]| String::from_utf8(b.to_vec()).ok();
        let mut hard = Vec::new();
        tar_walk(&tar, |e| match e {
            Entry::Dir(_) => {}
            Entry::File(p, d) => {
                let Some(n) = s(p) else { return };
                if let Some(n) = posto(&n) {
                    let exec = d.starts_with(b"\x7fELF") || d.starts_with(b"#!");
                    self.interpreti(d, 2); // chi vuole Python in un pacchetto Debian lo dichiara
                    self.file.insert(n, File { da: Da::Deb(k, p.into()), size: d.len() as u64, sha256: Sha256::digest(d).into(), flags: if exec { EXEC } else { 0 } });
                } else if da_scheda(&n, d) {
                    fuori.push((n, d.to_vec()));
                }
            }
            Entry::Link(p, to) => {
                if let Some(n) = s(p).and_then(|n| posto(&n)) {
                    self.file.insert(n, pronto(to.into(), LINK));
                }
            }
            Entry::Hard(p, to) => hard.extend(s(p).and_then(|n| posto(&n)).zip(s(to).and_then(|n| posto(&n)))),
        })
        .map_err(no("Il pacchetto è rovinato: l'archivio dentro non si legge."))?;
        for (n, to) in hard {
            if let Some(File { da: Da::Deb(k, p), size, sha256, flags }) = self.file.get(&to) {
                let f = File { da: Da::Deb(*k, p.clone()), size: *size, sha256: *sha256, flags: *flags };
                self.file.insert(n, f);
            }
        }
        let _ = tar_walk(&membro(&deb, b"control.tar")?, |e| {
            if let Entry::File(b"postinst", d) = e {
                self.alternative(&String::from_utf8_lossy(d));
            }
        });
        self.debs.push(deb);
        Ok(fuori)
    }

    /// I file di un progetto: valgono come il primo pacchetto. I comandi sono collegamenti in `usr/bin`. Dà quelli
    /// lasciati fuori, come `metti`.
    fn progetto(&mut self, p: Progetto) -> Vec<(String, Vec<u8>)> {
        let mut fuori = Vec::new();
        for (n, b, f) in p.pezzi {
            if let Some(n) = posto(&n) {
                self.interpreti(&b, 3);
                self.file.insert(n, pronto(b, f));
            } else if da_scheda(&n, &b) {
                fuori.push((n, b));
            }
        }
        p.comandi.iter().for_each(|(c, a)| self.link(&format!("usr/bin/{c}"), &format!("/{a}")));
        self.alternative(&p.dopo);
        self.debs.push(Vec::new());
        fuori
    }

    /// I file di un `.deb`, uno alla volta, per usarlo adesso (`cantiere`); in `alt` i nomi alternativi, in
    /// `librerie` che pacchetto porta ogni libreria.
    pub fn stendi(deb: &[u8], alt: &mut Vec<(String, String)>, librerie: &mut BTreeMap<String, String>, mut f: impl FnMut(&str, &[u8], u32) -> Res<()>) -> Res<()> {
        let mut e = Ok(());
        progetto::archivio(&membro(deb, b"data.tar")?, |n, d, k| {
            if let (Some(p), Ok(())) = (posto(n), &e) {
                e = f(&p, d, if k == LINK { LINK } else if d.starts_with(b"\x7fELF") || d.starts_with(b"#!") { EXEC } else { 0 });
            }
        }).ok_or("Il pacchetto è rovinato.")?;
        e?;
        let mut io = Fabbrica::default();
        progetto::archivio(&membro(deb, b"control.tar")?, |n, d, _| match n {
            "postinst" => io.alternative(&String::from_utf8_lossy(d)),
            // `libncursesw 6 libncursesw6 (>= 6)`
            "shlibs" => librerie.extend(String::from_utf8_lossy(d).lines().filter(|l| !l.starts_with("udeb:")).filter_map(|l| {
                let w: Vec<&str> = l.split_whitespace().filter(|w| !w.ends_with(':')).collect();
                Some((format!("{}.so.{}", w.first()?, w.get(1)?), w.get(2)?.to_string()))
            })),
            _ => {}
        }).ok_or("Il pacchetto è rovinato.")?;
        alt.extend(io.alt);
        Ok(())
    }

    /// Segna gli interpreti, fra i primi `n`, che servono allo script `d`.
    fn interpreti(&mut self, d: &[u8], n: usize) {
        if d.starts_with(b"#!") {
            let riga = String::from_utf8_lossy(&d[..d.len().min(80)]).lines().next().unwrap_or("").to_string();
            self.script.extend(INTERPRETI.iter().take(n).map(|i| i.0).filter(|i| riga.split(['/', ' ']).any(|w| w == *i)));
        }
    }

    /// `update-alternatives --install /usr/bin/vi vi /usr/bin/vim.tiny 15 --slave ...`: quelli scritti per esteso o con variabili semplici (`ver=1.16`).
    fn alternative(&mut self, script: &str) {
        let script = script.replace("\\\n", " ");
        let var: Vec<(&str, &str)> = script.lines().filter_map(|l| l.trim().split_once('=')).filter(|(k, v)| !v.is_empty() && k.bytes().chain(v.bytes()).all(|c| c.is_ascii_alphanumeric() || b"_.-/".contains(&c))).collect();
        for l in script.lines().filter(|l| l.contains("alternatives")) {
            let l = var.iter().fold(l.to_string(), |l, (k, v)| l.replace(&format!("${{{k}}}"), v).replace(&format!("${k}"), v));
            let w: Vec<&str> = l.split_whitespace().collect();
            for (i, _) in w.iter().enumerate().filter(|x| matches!(*x.1, "--install" | "--slave")) {
                if let Some([link, _, to]) = w.get(i + 1..i + 4) {
                    if link.starts_with('/') && to.starts_with('/') && !l.contains('$') {
                        self.alt.push((link[1..].into(), to[1..].into()));
                    }
                }
            }
        }
    }

    fn link(&mut self, da: &str, a: &str) {
        if let (Some(da), true) = (posto(da), haiku_pkg::safe_path(da.as_bytes()).is_ok()) {
            self.file.entry(da).or_insert_with(|| pronto(a.into(), LINK));
        }
    }

    /// Quello che gli script d'installazione avrebbero fatto.
    fn rifinisci(&mut self) {
        for (l, a) in std::mem::take(&mut self.alt) {
            if self.file.contains_key(&a) {
                self.link(&l, &format!("/{a}"));
            }
        }
        if self.file.contains_key("usr/bin/busybox") {
            BASE.split(' ').for_each(|c| self.link(&format!("usr/bin/{c}"), "busybox"));
        }
        // Tutti i certificati in un file, dove li cercano curl, OpenSSL e gli altri.
        let mut ca = Vec::new();
        for (k, deb) in self.debs.iter().enumerate() {
            if self.file.iter().any(|f| f.0.starts_with("usr/share/ca-certificates/") && matches!(&f.1.da, Da::Deb(i, _) if *i == k)) {
                let tar = membro(deb, b"data.tar").unwrap_or_default();
                let _ = tar_walk(&tar, |e| match e {
                    Entry::File(p, d) if p.starts_with(b"usr/share/ca-certificates/") => ca.extend([d, b"\n"].concat()),
                    _ => {}
                });
            }
        }
        if !ca.is_empty() {
            self.file.retain(|n, _| !n.starts_with("usr/share/ca-certificates/"));
            self.file.insert("etc/ssl/certs/ca-certificates.crt".into(), pronto(ca, 0));
            self.link("usr/lib/ssl/cert.pem", "/etc/ssl/certs/ca-certificates.crt");
        }
    }

    /// Comandi che `k` (il numero di un pacchetto) porta.
    fn comandi(&self, k: usize) -> BTreeSet<String> {
        // I file di un progetto sono già pronti, e contano come il primo pacchetto.
        let suo = |n: &str| self.file.get(n).is_some_and(|f| f.flags == EXEC && match f.da { Da::Deb(i, _) => i == k, Da::Byte(_) => k == 0 });
        self.file.iter().filter_map(|(n, f)| {
            let (d, c) = n.rsplit_once('/')?;
            // Un collegamento conta se porta, qui dentro, a un programma dello stesso pacchetto.
            let mut to = n.clone();
            for _ in 0..4 {
                if let Some(File { da: Da::Byte(b), flags: LINK, .. }) = self.file.get(&to) {
                    let b = String::from_utf8_lossy(b);
                    to = b.strip_prefix('/').map_or_else(|| format!("{}/{b}", to.rsplit_once('/').map_or("", |x| x.0)), String::from);
                }
            }
            let ok = ["usr/bin", "usr/sbin", "usr/games"].contains(&d) && f.flags != 0 && suo(&to) && !c.contains(['"', ',', ' ', '#']);
            ok.then(|| n.strip_prefix("usr/bin/").unwrap_or(n).to_string())
        }).collect()
    }

    /// Scrive l'app sull'uscita: prima il capo, poi i file, ogni pacchetto decompresso una volta sola.
    fn scrivi(mut self, manifest: &str) -> Res<()> {
        let ordine = |f: &File| match &f.da { Da::Byte(_) => 0, Da::Deb(k, _) => k + 1 };
        let mut nomi: Vec<String> = self.file.keys().cloned().collect();
        // I piccoli vicini, poi i grandi: gli spazi vuoti per allineare sono pochi.
        nomi.sort_by_key(|n| (ordine(&self.file[n]), self.file[n].size));
        let mut voci: Vec<Voce> = nomi.iter().map(|n| { let f = &self.file[n]; Voce { path: n.clone(), at: 0, size: f.size, sha256: f.sha256, flags: f.flags } }).collect();
        let (capo, fine) = Capo::build(manifest, &mut voci).map_err(no("L'app è troppo grande."))?;
        let mut o = std::io::BufWriter::with_capacity(1 << 18, std::io::stdout().lock());
        let e = |_| "L'app non si è potuta scrivere.".to_string();
        o.write_all(&capo).map_err(e)?;
        let (mut qui, mut aperto) = (capo.len() as u64, (usize::MAX, Vec::new(), BTreeMap::new()));
        for v in &voci {
            if v.size == 0 {
                continue;
            }
            let f = &self.file[&v.path];
            std::io::copy(&mut std::io::repeat(0).take(v.at - qui), &mut o).map_err(e)?;
            match &f.da {
                Da::Byte(b) => o.write_all(b).map_err(e)?,
                Da::Deb(k, p) => {
                    if aperto.0 != *k {
                        aperto = (*k, Vec::new(), BTreeMap::new());
                        aperto.1 = membro(&self.debs[*k], b"data.tar")?;
                        self.debs[*k] = Vec::new();
                        let base = aperto.1.as_ptr() as usize;
                        let m = &mut aperto.2;
                        let _ = tar_walk(&aperto.1, |e| if let Entry::File(p, d) = e {
                            m.insert(p.to_vec(), d.as_ptr() as usize - base..d.as_ptr() as usize - base + d.len());
                        });
                    }
                    let r = aperto.2.get(p).cloned().ok_or("Il pacchetto è rovinato.")?;
                    o.write_all(&aperto.1[r]).map_err(e)?;
                }
            }
            qui = v.at + v.size;
            passo(70 + 30 * qui / fine.max(1), "Metto insieme l'app");
        }
        o.flush().map_err(e)
    }
}

/// Tre numeri dalla versione Debian: `1:3.4.2-4build1` è `3.4.2`.
fn versione(v: &str) -> String {
    let v = v.split_once(':').map_or(v, |x| x.1);
    let v = v.split(['-', '+', '~']).next().unwrap_or("");
    let mut n = v.split(|c: char| !c.is_ascii_digit()).filter(|x| !x.is_empty()).map(|x| x.parse::<u64>().unwrap_or(0).min(65535));
    format!("{}.{}.{}", n.next().unwrap_or(0), n.next().unwrap_or(0), n.next().unwrap_or(0))
}

/// Lato di una PNG quadrata.
fn lato(b: &[u8]) -> Option<u32> {
    let n = |o: usize| Some(u32::from_be_bytes(b.get(o..o + 4)?.try_into().ok()?));
    (b.starts_with(b"\x89PNG")).then(|| n(16))?.filter(|w| Some(*w) == n(20) && (16..=512).contains(w))
}

/// Dice cosa installerebbe; falso se la persona non vuole.
fn presenta(chiedi: bool, riga: String) -> Res<bool> {
    let _ = writeln!(std::io::stderr(), "#{riga}");
    let mut r = String::new();
    if chiedi {
        std::io::stdin().read_line(&mut r).map_err(no("Nessuna risposta."))?;
    }
    Ok(!chiedi || r.trim() == "s")
}

pub fn fai(cosa: &str, chiedi: bool) -> Res<()> {
    let mut cat = Catalogo::default();
    // Il link di un progetto, un file della persona, o un nome da cercare in Ubuntu.
    let link = progetto::link(cosa);
    let file = |est: &str| cosa.to_ascii_lowercase().ends_with(est);
    let suo = link.is_none() && [".deb", ".rpm", ".sh"].iter().any(|e| file(e));
    let base = cosa.rsplit('/').next().unwrap_or(cosa);
    let da_dove = link.as_ref().map_or(if suo { base.into() } else { String::new() }, |l| format!("github.com/{}/{}", l.0, l.1));
    let mut presentata = false;
    let leggi = || std::fs::read(cosa).map_err(no("Il file non si legge."));
    let trovato = match link {
        Some(l) => Some(progetto::prendi(&mut cat.rete, l)?),
        None if file(".rpm") => Some(Trovato::Pronto(crate::rpm::apri(&leggi()?)?)),
        None if file(".sh") => {
            let (p, src) = crate::cantiere::installer(base, leggi()?);
            Some(Trovato::Sorgenti(p, src, Come::Script))
        }
        None => None,
    };
    let mut prog = match trovato {
        None => None,
        Some(Trovato::Pronto(p)) => Some(p),
        Some(Trovato::Sorgenti(p, src, come)) => {
            cat.leggi("main")?;
            let c = Cantiere::nuovo(&mut cat, p, src, come)?;
            let (pezzi, peso) = c.peso(&cat);
            if !presenta(chiedi, format!("{}\t{}\t{pezzi}\t{peso}\t{da_dove}\t{}\t{}", if c.p.nome.is_empty() { base } else { &c.p.nome }, c.p.versione, come.nome(), c.p.cosa))? {
                return Ok(());
            }
            presentata = true;
            let p = c.costruisci(&mut cat)?;
            crate::GIA.store(60, std::sync::atomic::Ordering::Relaxed);
            Some(p)
        }
    };
    let locale = match prog.as_mut().and_then(|p| p.deb.take()) {
        None if prog.is_none() && file(".deb") => Some(leggi()?),
        d => d,
    };
    let (mut fab, mut fuori, progetto) = (Fabbrica::default(), Vec::new(), prog.is_some());
    let (nome, p): (String, Pacchetto) = match (&locale, prog) {
        (None, Some(p)) => {
            cat.leggi("main")?;
            // Le librerie che nei suoi file non ci sono.
            let mut serve = String::new();
            for l in &p.librerie {
                let v = if cat.p.contains_key(l) { vec![l.clone()] } else { progetto::di_ubuntu(l) };
                if !v.iter().any(|n| cat.p.contains_key(n)) {
                    cat.leggi("universe")?;
                }
                let n = v.iter().find(|n| cat.p.contains_key(*n)).ok_or_else(|| format!("Le serve la libreria {l}, che in Ubuntu 24.04 non c'è."))?;
                serve += &format!("{n},");
            }
            p.anche.iter().filter(|n| cat.p.contains_key(*n)).for_each(|n| serve += &format!("{n},"));
            let (nome, versione, cosa) = (p.nome.clone(), p.versione.clone(), p.cosa.clone());
            fuori = fab.progetto(p);
            (nome, Pacchetto { versione, serve, offre: String::new(), file: String::new(), byte: 0, sha: String::new(), cosa })
        }
        (Some(b), _) => {
            let t = membro(b, b"control.tar")?;
            let mut c = None;
            tar_walk(&t, |e| if let Entry::File(b"control", d) = e {
                c = Some(String::from_utf8_lossy(d).lines().map(String::from).collect::<Vec<_>>());
            }).map_err(no("Il pacchetto è rovinato."))?;
            let c = c.ok_or("Nel pacchetto manca la scheda.")?;
            let arch = c.iter().find_map(|l| l.strip_prefix("Architecture: ")).unwrap_or("").trim();
            if !matches!(arch, "amd64" | "all") {
                return Err(format!("È per un altro tipo di computer ({arch}): ne serve uno per amd64."));
            }
            cat.leggi("main")?;
            catalogo::scheda(&c).ok_or("Nel pacchetto manca il nome.")?
        }
        (None, None) => {
            cat.leggi("main")?;
            if !cat.p.contains_key(cosa) {
                cat.leggi("universe")?;
            }
            let p = cat.p.remove(cosa).ok_or_else(|| format!("«{cosa}» non c'è fra i programmi di Ubuntu 24.04."))?;
            (cosa.into(), p)
        }
    };
    passo(16, "Guardo di cosa ha bisogno");
    let mut resto = cat.dipendenze(&[], &p.serve, &[nome.clone()])?;
    let gia = |r: &[String]| [r, &[nome.clone()]].concat();
    resto.extend(cat.dipendenze(&[], SEMPRE, &gia(&resto))?);
    if resto.iter().any(|r| r == "libc6") {
        resto.push("libc-bin".into());
    }
    if progetto {
        // Un progetto non dice se va in rete: i certificati ci vogliono (`openssl` serve solo a gestirli).
        resto.extend(cat.dipendenze(&[], "ca-certificates", &[gia(&resto), vec!["openssl".into()]].concat())?);
    }
    let lib = |n: &str| resto.iter().any(|r| r.strip_suffix("t64").unwrap_or(r) == n);
    let finestre = FINESTRE.iter().any(|f| lib(f));

    // Da scaricare: il pacchetto, se non è già qui, poi le dipendenze.
    let qui = locale.is_some() || !fab.debs.is_empty();
    let tutti: Vec<&Pacchetto> = (!qui).then_some(&p).into_iter().chain(resto.iter().map(|r| &cat.p[r])).collect();
    let peso: u64 = tutti.iter().map(|p| p.byte).sum();
    let scheda = |p: &Pacchetto| (p.file.clone(), p.byte, p.sha.clone());
    let mut da: Vec<(String, u64, String)> = tutti.into_iter().map(scheda).collect();
    if !presentata && !presenta(chiedi, format!("{nome}\t{}\t{}\t{peso}\t{da_dove}\t\t{}", p.versione, resto.len() + 1, p.cosa))? {
        return Ok(());
    }

    if let Some(b) = locale {
        fuori = fab.metti(b, "")?;
    }
    let mut fatti = 0u64;
    let mut k = 0;
    while let Some((file, byte, sha)) = da.get(k).cloned() {
        let testo = format!("Scarico {} ({} di {})", file.rsplit('/').next().unwrap_or("").split('_').next().unwrap_or(""), k + 1, da.len());
        let b = cat.ubuntu(&file, Some(byte), |n| {
            fatti = fatti.wrapping_add(n);
            passo(18 + fatti * 47 / peso.max(1), &testo);
        })?;
        catalogo::controlla(&b, &sha)?;
        let f = fab.metti(b, if file.contains("/libc-bin_") { LINGUA } else { "" })?;
        if fab.debs.len() == 1 {
            fuori = f; // icona e scheda contano solo dal pacchetto scelto
        }
        // Una scheda che non vive nel Terminale, e le librerie delle finestre.
        if fab.debs.len() == 1 && finestre && scheda_app(&fuori).is_some_and(|d| !d.2) {
            return Err(FINESTRA.into());
        }
        k += 1;
        if k == da.len() {
            for (_, p) in INTERPRETI.iter().filter(|i| fab.script.contains(i.0) && !fab.file.contains_key(&format!("usr/bin/{}", i.0))) {
                let v = cat.dipendenze(&[], p, &gia(&resto))?;
                da.extend(v.iter().map(|n| scheda(&cat.p[n])));
                resto.extend(v);
            }
            fab.script.clear();
        }
    }
    let desk = scheda_app(&fuori);
    if finestre && desk.as_ref().is_some_and(|d| !d.2) {
        return Err(FINESTRA.into());
    }
    fab.rifinisci();

    // `vim` è `vim.basic`, `nc` è `nc.openbsd`.
    if !fab.file.contains_key(&format!("usr/bin/{nome}")) {
        if let Some(t) = ["basic", "openbsd", "traditional", "tiny"].iter().map(|s| format!("{nome}.{s}")).find(|t| fab.file.contains_key(&format!("usr/bin/{t}"))) {
            fab.link(&format!("usr/bin/{nome}"), &t);
        }
    }
    let mut cmd = fab.comandi(0);
    if !cmd.contains(&nome) {
        // Un pacchetto che ne raccoglie altri: i comandi sono di quelli.
        let altri: Vec<_> = (1..=resto.len()).filter(|&k| k < fab.debs.len() && resto[k - 1].starts_with(&nome)).map(|k| fab.comandi(k)).collect();
        if cmd.is_empty() || altri.iter().any(|c| c.contains(&nome)) {
            altri.into_iter().for_each(|c| cmd.extend(c));
        }
    }
    let primo = desk.as_ref().map(|d| d.1.clone()).filter(|e| cmd.contains(e)).or_else(|| cmd.get(&nome).cloned()).or_else(|| cmd.iter().min_by_key(|c| (c.contains('/'), c.len())).cloned());
    let primo = primo.ok_or_else(|| format!("«{nome}» non è un programma: è una libreria o una raccolta di dati."))?;

    let mut icona = "";
    if let Some((_, b)) = fuori.iter().filter_map(|(n, b)| Some((lato(b).filter(|_| n.contains("/apps/") || n.contains("/pixmaps/"))?, b))).min_by_key(|x| x.0.abs_diff(256)) {
        fab.file.insert("icona.png".into(), pronto(b.clone(), 0));
        icona = "icon = \"icona.png\"\n";
    }
    // Il nome della scheda, se si può scrivere; quello di un'app del sistema (`HAIKU_NOMI`) no.
    let sistema = std::env::var("HAIKU_NOMI").unwrap_or_default();
    let mut come = desk.map(|d| d.0).filter(|n| !n.is_empty() && n.len() < 50 && !n.contains(['"', '\\', '/', '#']) && !n.starts_with('.')).unwrap_or_else(|| nome[..1].to_uppercase() + &nome[1..]);
    if sistema.split(';').any(|s| s == come.to_lowercase()) {
        come += " per Linux";
    }
    let id: String = nome.chars().map(|c| match c { 'a'..='z' | '0'..='9' | '-' => c, '+' => 'p', _ => '-' }).collect();
    let cmd: Vec<String> = std::iter::once(primo.clone()).chain(cmd.into_iter().filter(|c| *c != primo)).take(COMANDI).collect();
    let entry = if primo.contains('/') { primo } else { format!("usr/bin/{primo}") };
    let m = format!("id = \"linux.{id}\"\nname = \"{come}\"\nversion = \"{}\"\narch = \"x86_64\"\nentry = \"{entry}\"\norigin = \"linux\"\ncommands = \"{}\"\n{icona}", versione(&p.versione), cmd.join(","));
    haiku_pkg::Manifest::parse(&m).map_err(no("Il pacchetto ha un nome che qui non va bene."))?;
    fab.scrivi(&m)
}

const FINESTRA: &str = "È un'app con le finestre: per ora partono solo i programmi che vivono nel Terminale.";

/// Nome, comando e «vive nel Terminale» dalla scheda `.desktop`.
fn scheda_app(fuori: &[(String, Vec<u8>)]) -> Option<(String, String, bool)> {
    let t = String::from_utf8_lossy(&fuori.iter().find(|f| f.0.ends_with(".desktop"))?.1).into_owned();
    let t = t.split_once("[Desktop Entry]")?.1.split("\n[").next()?.to_string();
    let c = |k: &str| t.lines().find_map(|l| l.strip_prefix(k)?.trim_start().strip_prefix('=')).unwrap_or("").trim().to_string();
    let exec = c("Exec");
    let exec = exec.split_whitespace().next().unwrap_or("").rsplit('/').next().unwrap_or("").to_string();
    Some((c("Name"), exec, c("Terminal") == "true"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn posti_versioni_e_schede() {
        for (a, b) in [("bin/ls", Some("usr/bin/ls")), ("usr/share/doc/x/y", None), ("lib/x86_64-linux-gnu/libc.so.6", Some("usr/lib/x86_64-linux-gnu/libc.so.6")), ("usr/share/locale/de/x", None), ("usr/share/locale/it/x", Some("usr/share/locale/it/x")), ("usr/lib/x86_64-linux-gnu/gconv/IBM037.so", None), ("etc/ssl/openssl.cnf", Some("etc/ssl/openssl.cnf")), ("usr/x\ny", None)] {
            assert_eq!(posto(a).as_deref(), b, "{a}");
        }
        for (a, b) in [("3.3.0-4build1", "3.3.0"), ("1:9.6p1-3ubuntu13", "9.6.1"), ("2:8.2", "8.2.0"), ("20240203-1", "65535.0.0"), ("7.2+dfsg-1", "7.2.0")] {
            assert_eq!(versione(a), b);
        }
        let d = b"[Desktop Entry]\nName=Htop\nName[it]=Atop\nExec=/usr/bin/htop %F\nTerminal=true\n[Desktop Action x]\nExec=no\n".to_vec();
        assert_eq!(scheda_app(&[("a.desktop".into(), d)]), Some(("Htop".into(), "htop".into(), true)));
        let mut f = Fabbrica::default();
        f.alternative("if x; then\n  update-alternatives --quiet --install /usr/bin/awk awk /usr/bin/mawk 5 \\\n    --slave /usr/share/man/man1/awk.1.gz awk.1.gz /usr/share/man/man1/mawk.1.gz\nupdate-alternatives --install /usr/bin/$i $i /usr/bin/v 3\nfi\nver=1.16\nupdate-alternatives --install /usr/bin/automake automake \\\n\t/usr/bin/automake-$ver 34");
        assert_eq!(f.alt[0], ("usr/bin/awk".into(), "usr/bin/mawk".into()));
        assert_eq!(f.alt[2].1, "usr/bin/automake-1.16");
        assert_eq!(f.alt.len(), 3);
    }
}
