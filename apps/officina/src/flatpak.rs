//! App di Flathub. Lì ogni app è un albero di file con un'impronta sola in cima, firmata (OSTree): si scarica a pezzi già
//! compressi (`deltas`), ogni file si controlla, e insieme all'app si prende la base su cui è fatta (`org.gnome.Platform`).
//! L'app finisce in `app/`, la base in `usr/`, come se lo aspettano tutte e due.

use crate::anteprime;
use crate::app::{self, pronto, sgonfia, Da, Fabbrica, File};
use crate::catalogo::{controlla, verifica, Catalogo};
use crate::progetto::{elf, Pezzo};
use crate::{cantiere, no, passo, Res};
use haiku_pkg::{EXEC, LINK};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

const ROTTO: &str = "Quello che arriva da Flathub è rovinato.";
/// Parole che stanno dentro chi disegna in 3D, e dentro chi parla X11.
const TRE_D: &[&[u8]] = &[b"libGL.so.1\0", b"libEGL.so.1\0", b"libvulkan.so.1\0", b"SDL_GL_CreateContext\0"];
const X11: &[&[u8]] = &[b"libX11.so.6\0", b"libxcb.so.1\0", b"QT_QPA_PLATFORM\0"];
/// Moduli RSA delle due chiavi di Flathub: quella con cui firma (impronta 54A6CDDD8919FB204200D8AC562702E9E3ED7EE8) e la sua
/// principale (6E5C05D979C76DAF93C081354184DD4D907A7CAE). Presi da `flathub.flatpakrepo` nel pacchetto `flatpak` di Ubuntu.
const CHIAVI: &[u8; 1024] = include_bytes!("flathub.key");

/// Dove si chiede, e se si guarda la firma: il server finto delle prove non ce l'ha.
fn sito() -> (String, bool) {
    std::env::var("HAIKU_GITHUB").map_or(("https://dl.flathub.org/repo".into(), true), |s| (s + "/flathub", false))
}

// ---- GVariant, il formato di tutto quello che c'è qui dentro ----

type Dato<'a> = (&'a [u8], &'a [u8]);

/// Quanto è lungo il primo tipo di `t`.
fn tipo(t: &[u8]) -> usize {
    match t.first() {
        Some(b'a') => 1 + tipo(&t[1..]),
        Some(b'(' | b'{') => {
            let mut i = 1;
            while i < t.len() && !matches!(t[i], b')' | b'}') {
                i += tipo(&t[i..]);
            }
            (i + 1).min(t.len())
        }
        Some(_) => 1,
        None => 0,
    }
}

/// A che multiplo comincia, e quanto è lungo se è sempre uguale.
fn misura(t: &[u8]) -> (usize, Option<usize>) {
    match t[0] {
        b'y' | b'b' => (1, Some(1)),
        b'n' | b'q' => (2, Some(2)),
        b'i' | b'u' => (4, Some(4)),
        b'x' | b't' | b'd' => (8, Some(8)),
        b'v' => (8, None),
        b'a' => (misura(&t[1..]).0, None),
        b'(' | b'{' => {
            let (mut i, mut al, mut n) = (1, 1, Some(0usize));
            while i + 1 < t.len() {
                let (a, k) = misura(&t[i..]);
                (al, n) = (al.max(a), n.zip(k).map(|(n, k)| n.next_multiple_of(a) + k));
                i += tipo(&t[i..]);
            }
            (al, n.map(|n| n.next_multiple_of(al).max(1)))
        }
        _ => (1, None),
    }
}

/// Quello che c'è dentro un elenco, un gruppo o una scatola, col suo tipo.
fn dentro<'a>((t, d): Dato<'a>) -> Option<Vec<Dato<'a>>> {
    let largo = match d.len() { 0..=255 => 1, 256..=65535 => 2, 65536..=0xFFFF_FFFF => 4, _ => 8 };
    let num = |o: usize| Some(d.get(o..o + largo)?.iter().rev().fold(0, |a, &c| a << 8 | c as usize));
    let mut v = Vec::new();
    match t[0] {
        b'v' => {
            let k = d.iter().rposition(|&c| c == 0)?;
            v.push((&d[k + 1..], &d[..k]));
        }
        b'a' if d.is_empty() => {}
        b'a' => {
            let t = &t[1..];
            let (al, n) = misura(t);
            if let Some(n) = n {
                return (d.len() % n == 0).then(|| d.chunks(n).map(|d| (t, d)).collect());
            }
            let da = num(d.len().checked_sub(largo)?)?;
            let mut i = 0usize;
            for o in (da..d.len()).step_by(largo) {
                let (s, e) = (i.next_multiple_of(al), num(o)?);
                v.push((t, d.get(s..e.max(s))?));
                i = e;
            }
        }
        _ => {
            let (mut i, mut k, mut fine) = (1, 0usize, d.len());
            while i + 1 < t.len() {
                let q = &t[i..i + tipo(&t[i..])];
                i += q.len();
                let (al, n) = misura(q);
                let s = k.next_multiple_of(al);
                k = match n {
                    Some(n) => s + n,
                    None if i + 1 >= t.len() => fine,
                    None => {
                        fine = fine.checked_sub(largo)?;
                        num(fine)?
                    }
                };
                v.push((q, d.get(s..k.max(s))?));
            }
        }
    }
    Some(v)
}

fn testo(p: Dato) -> String {
    String::from_utf8_lossy(p.1.strip_suffix(b"\0").unwrap_or(p.1)).into_owned()
}

/// La voce `k` di un `a{sv}`, fuori dalla sua scatola.
fn voce<'a>(p: Dato<'a>, k: &str) -> Option<Dato<'a>> {
    dentro(p)?.into_iter().find_map(|e| {
        let e = dentro(e)?;
        (testo(e[0]) == k).then(|| dentro(e[1])?.pop())?
    })
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|c| format!("{c:02x}")).collect()
}

fn impronta(b: &[u8]) -> Vec<u8> {
    Sha256::digest(b).to_vec()
}

/// Il nome di una cartella di `deltas`: base64 con `_` al posto di `/`.
fn cartella(b: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+_";
    let mut s: String = b.chunks(3).flat_map(|c| {
        let n = c.iter().fold(0u32, |a, &c| a << 8 | c as u32) << (8 * (3 - c.len()));
        (0..=c.len()).map(move |i| A[(n >> (18 - 6 * i) & 63) as usize] as char)
    }).collect();
    s.insert(2, '/');
    s
}

// ---- Un albero ----

/// Un file: in che blocco sta, da dove a dove, com'è (`EXEC`, `LINK`), quanto è lungo e la sua impronta.
struct Pezzetto {
    blocco: usize,
    da: usize,
    n: usize,
    flags: u32,
    sha: [u8; 32],
}

#[derive(Default)]
struct Albero {
    /// Cartelle, per impronta.
    rami: BTreeMap<Vec<u8>, Vec<u8>>,
    file: BTreeMap<Vec<u8>, Pezzetto>,
}

/// Un'app, una base o le sue traduzioni, prima di scaricarla.
struct Ramo {
    radice: Vec<u8>,
    /// La sua scheda (`metadata`).
    dati: String,
    dove: String,
    /// I blocchi che la fanno da zero: impronta, e gli oggetti che ha dentro.
    parti: Vec<(Vec<u8>, Vec<u8>)>,
    peso: u64,
    /// Quello che prende da altri siti: nome, byte, impronta, indirizzo.
    extra: Vec<(String, u64, String, String)>,
}

struct Flathub<'a> {
    cat: &'a mut Catalogo,
    /// Quello che c'è: nome intero, impronta.
    indice: BTreeMap<String, Vec<u8>>,
    peso: u64,
    fatti: u64,
    /// Mentre si scarica l'app: disegna in 3D? Parla X11? (`TRE_D`, `X11`)
    usa: Option<[bool; 2]>,
}

impl<'a> Flathub<'a> {
    fn apri(cat: &'a mut Catalogo) -> Res<Self> {
        passo(1, "Leggo l'elenco delle app");
        let mut f = Flathub { cat, indice: BTreeMap::new(), peso: 0, fatti: 0, usa: Some([false; 2]) };
        let i = f.prendi("summary.idx")?;
        let i = dentro((b"(a{s(ayaaya{sv})}a{sv})", &i)).ok_or(ROTTO)?;
        let mio = dentro(i[0]).ok_or(ROTTO)?.into_iter().filter_map(dentro).find(|e| testo(e[0]) == "x86_64").ok_or(ROTTO)?;
        let sha = dentro(mio[1]).ok_or(ROTTO)?[0].1.to_vec();
        let s = sgonfia(&f.prendi(&format!("summaries/{}.gz", hex(&sha)))?, "gz").filter(|s| impronta(s) == sha).ok_or(ROTTO)?;
        let s = dentro((b"(a(s(taya{sv}))a{sv})", &s)).ok_or(ROTTO)?;
        for r in dentro(s[0]).ok_or(ROTTO)? {
            let r = dentro(r).ok_or(ROTTO)?;
            f.indice.insert(testo(r[0]), dentro(r[1]).ok_or(ROTTO)?[1].1.to_vec());
        }
        Ok(f)
    }

    /// L'app che si chiama `cosa`: il nome intero, o quello corto.
    fn cerca(&self, cosa: &str) -> Option<String> {
        let cosa = cosa.to_lowercase();
        let v = self.indice.keys().filter_map(|r| r.strip_prefix("app/")?.strip_suffix("/x86_64/stable"));
        v.filter(|id| id.to_lowercase() == cosa || corto(id) == cosa).min_by_key(|id| (id.to_lowercase() != cosa, id.len())).map(String::from)
    }

    fn prendi(&mut self, path: &str) -> Res<Vec<u8>> {
        self.cat.rete.prendi(&format!("{}/{path}", sito().0), None, |_| {}).map_err(|e| e.map_or_else(|e| e, |n| format!("Flathub ha risposto {n}.")))
    }

    fn oggetto(&mut self, id: &[u8], tipo: &str) -> Res<Vec<u8>> {
        let h = hex(id);
        self.prendi(&format!("objects/{}/{}.{tipo}", &h[..2], &h[2..]))
    }

    /// Guarda `r` senza scaricarla; `intera`: coi blocchi già fatti, se Flathub li ha.
    fn ramo(&mut self, r: &str, intera: bool) -> Res<Ramo> {
        let id = self.indice.get(r).cloned().ok_or_else(|| format!("«{}» su Flathub non c'è.", r.split('/').nth(1).unwrap_or(r)))?;
        let c = Some(self.oggetto(&id, "commit")?).filter(|c| impronta(c) == id).ok_or(ROTTO)?;
        if sito().1 {
            if !firmata(&self.oggetto(&id, "commitmeta")?, &c, CHIAVI) {
                return Err("Quest'app non ha la firma di Flathub: qualcuno l'ha cambiata per strada.".into());
            }
        }
        let v = dentro((b"(a{sv}aya(say)sstayay)", &c)).filter(|v| v.len() == 8).ok_or(ROTTO)?;
        // Firmata, ma per un'altra?
        if voce(v[0], "ostree.ref-binding").and_then(dentro).is_none_or(|b| !b.into_iter().any(|b| testo(b) == r)) {
            return Err(ROTTO.into());
        }
        let mut ramo = Ramo { radice: v[6].1.to_vec(), dati: voce(v[0], "xa.metadata").map(|m| pari(&testo(m))).unwrap_or_default(), dove: format!("deltas/{}", cartella(&id)), parti: Vec::new(), peso: 0, extra: Vec::new() };
        for e in voce(v[0], "xa.extra-data-sources").and_then(dentro).unwrap_or_default().into_iter().filter_map(dentro) {
            let n = testo(e[0]);
            if n.is_empty() || n.contains('/') || n.starts_with('.') {
                return Err(ROTTO.into());
            }
            let byte = e[1].1.iter().fold(0, |a, &c| a << 8 | c as u64);
            ramo.peso += byte;
            ramo.extra.push((n, byte, hex(e[3].1), testo(e[4])));
        }
        if let Some(s) = intera.then(|| self.prendi(&format!("{}/superblock", ramo.dove)).ok()).flatten() {
            let s = dentro((b"(a{sv}tayay(a{sv}aya(say)sstayay)aya(uayttay)a(yaytt))", &s)).filter(|s| s.len() == 8 && s[3].1 == id).ok_or(ROTTO)?;
            let n = |b: &[u8]| b.iter().rev().fold(0u64, |a, &c| a << 8 | c as u64);
            for p in dentro(s[6]).ok_or(ROTTO)?.into_iter().filter_map(dentro) {
                ramo.peso += n(p[2].1);
                ramo.parti.push((p[1].1.to_vec(), p[4].1.to_vec()));
            }
            // I file grandi stanno per conto loro.
            ramo.peso += dentro(s[7]).ok_or(ROTTO)?.into_iter().filter_map(dentro).map(|f| n(f[2].1)).sum::<u64>();
        }
        self.peso += ramo.peso;
        Ok(ramo)
    }

    fn nota(&mut self, b: &[u8]) {
        for (u, p) in self.usa.iter_mut().flatten().zip([TRE_D, X11]) {
            *u = *u || b.iter().enumerate().any(|(i, c)| p.iter().any(|p| p[0] == *c && b[i..].starts_with(p)));
        }
    }

    fn avanti(&mut self, n: usize) {
        self.fatti += n as u64;
        passo(4 + self.fatti.min(self.peso) * 64 / self.peso.max(1), &format!("Scarico da Flathub ({} di {} MB)", self.fatti.min(self.peso) >> 20, self.peso >> 20));
    }

    /// Scarica `r`: ogni file va dove dice `metti`. Con `solo`, soltanto quella cartella.
    fn albero(&mut self, r: &Ramo, fab: &mut Fabbrica, solo: &str, metti: impl Fn(&str) -> Option<String>) -> Res<()> {
        let mut a = Albero::default();
        for (i, (sha, quali)) in r.parti.iter().enumerate() {
            let b = Some(self.prendi(&format!("{}/{i}", r.dove))?).filter(|b| impronta(b) == *sha).ok_or(ROTTO)?;
            self.avanti(b.len());
            fab.debs.push(b);
            let k = fab.debs.len() - 1;
            let b = fab.blocco(k)?;
            parte(b, quali, k, &mut a).ok_or(ROTTO)?;
            self.nota(b);
        }
        let mut v = vec![(String::new(), r.radice.clone())];
        while let Some((dove, id)) = v.pop() {
            let b = match a.rami.get(&id) {
                Some(b) => b.clone(),
                None => Some(self.oggetto(&id, "dirtree")?).filter(|b| impronta(b) == id).ok_or(ROTTO)?,
            };
            let t = dentro((b"(a(say)a(sayay))", &b)).ok_or(ROTTO)?;
            for f in dentro(t[0]).ok_or(ROTTO)?.into_iter().filter_map(dentro) {
                let p = format!("{dove}{}", testo(f[0]));
                let Some(n) = p.strip_prefix("files/").filter(|_| p.starts_with(solo)).and_then(&metti) else { continue };
                haiku_pkg::safe_path(n.as_bytes()).map_err(no(ROTTO))?;
                if !a.file.contains_key(f[1].1) {
                    let b = self.oggetto(f[1].1, "filez")?;
                    self.avanti(b.len());
                    let q = sfuso(f[1].1, &b, fab).ok_or(ROTTO)?;
                    self.nota(fab.blocco(q.blocco)?);
                    a.file.insert(f[1].1.to_vec(), q);
                }
                let q = &a.file[f[1].1];
                if q.flags == LINK {
                    let b = fab.blocco(q.blocco)?[q.da..q.da + q.n].to_vec();
                    fab.file.insert(n, app::pronto(b, LINK));
                } else {
                    fab.pezzo(n, q.blocco, q.da, q.n, q.flags, q.sha);
                }
            }
            for d in dentro(t[1]).ok_or(ROTTO)?.into_iter().filter_map(dentro) {
                let p = format!("{dove}{}/", testo(d[0]));
                if p != "export/" && (p.starts_with(solo) || solo.starts_with(&p)) {
                    v.push((p, d[1].1.to_vec()));
                }
            }
        }
        Ok(())
    }
}

/// `meta`, quello che accompagna `c`, ha una firma di una delle `chiavi`?
fn firmata(meta: &[u8], c: &[u8], chiavi: &[u8]) -> bool {
    let firme = voce((b"a{sv}", meta), "ostree.gpgsigs").and_then(dentro).unwrap_or_default();
    firme.iter().any(|f| chiavi.chunks(512).any(|k| verifica(f.1, c, k)))
}

/// Una scheda con le righe tutte `voce=valore`: le basi vere mettono gli spazi intorno all'uguale.
fn pari(t: &str) -> String {
    t.lines().map(|l| l.split_once('=').map_or(l.into(), |(k, v)| format!("{}={}", k.trim_end(), v.trim_start())) + "\n").collect()
}

/// `k` nel gruppo `g` di una scheda (`metadata`); vuoto se non c'è.
fn valore(t: &str, g: &str, k: &str) -> String {
    gruppo(t, g).lines().find_map(|l| l.strip_prefix(k)?.strip_prefix('=')).unwrap_or("").trim().to_string()
}

fn gruppo<'a>(t: &'a str, g: &str) -> &'a str {
    t.split_once(&format!("[{g}]\n")).map_or("", |t| t.1.split("\n[").next().unwrap_or(""))
}

const GL: &str = "org.freedesktop.Platform.GL";

/// La versione di una parte in più, fra quelle che la scheda accetta e che Flathub ha.
fn parte_in_piu(f: &mut Flathub, nome: &str, versioni: &str) -> Res<Option<Ramo>> {
    let r = versioni.split(';').map(|v| format!("runtime/{nome}/x86_64/{v}")).find(|r| f.indice.contains_key(r));
    r.map(|r| f.ramo(&r, true)).transpose()
}

/// Le parti in più che una scheda (`dati`) vuole sempre con sé, come tutti i formati video di `ffmpeg-full`. Dà le cartelle dove
/// cercare le loro librerie.
fn parti(f: &mut Flathub, dati: &str, dove: &str, ramo: &str, fab: &mut Fabbrica) -> Res<String> {
    let mut librerie = String::new();
    for n in dati.lines().filter_map(|l| l.strip_prefix("[Extension ")?.strip_suffix(']')).filter(|n| *n != GL && ![".Locale", ".Debug", ".Sources"].iter().any(|s| n.ends_with(s))) {
        let v = |k: &str| valore(dati, &format!("Extension {n}"), k);
        let dir = format!("{dove}/{}", v("directory").trim_matches('/'));
        if v("no-autodownload") == "true" || v("subdirectories") == "true" || !v("download-if").is_empty() || dir.len() == dove.len() + 1 {
            continue;
        }
        let versioni = format!("{};{}", v("versions"), v("version"));
        // Quelle che stanno su un altro sito (OpenH264) restano fuori: si va anche senza.
        let Some(r) = parte_in_piu(f, n, if versioni == ";" { ramo } else { &versioni })?.filter(|r| r.extra.is_empty()) else { continue };
        f.albero(&r, fab, "", |p| Some(format!("{dir}/{p}")).filter(|p| !p.contains("/include/") && !p.ends_with(".a")))?;
        if !v("add-ld-path").is_empty() {
            librerie += &format!(":/{dir}/{}", v("add-ld-path"));
        }
    }
    Ok(librerie)
}

/// Il 3D: la base lo tiene in un pezzo a parte, in una cartella sua, e di quel pezzo serve solo chi disegna col processore.
/// Dà dove stanno le librerie, e le righe da dire alla partenza.
fn mesa(f: &mut Flathub, base: &str, fab: &mut Fabbrica) -> Res<(String, String)> {
    let v = |k: &str| valore(base, &format!("Extension {GL}"), k);
    let dir = format!("usr/{}", v("directory").trim_matches('/'));
    let Some(r) = parte_in_piu(f, &format!("{GL}.default"), &format!("{};{}", v("versions"), v("version")))?.filter(|_| dir.len() > 4) else { return Ok(Default::default()) };
    let suo = format!("{dir}/default/");
    f.albero(&r, fab, "", |p| {
        let n = p.rsplit('/').next()?;
        let altri = p.starts_with("share/") && !p.starts_with("share/glvnd/") || ["include/", "bin/", "OpenCL", "lib/OpenCL"].iter().any(|i| p.starts_with(i)) || p.contains("/clang/")
            || ["vdpau", "Rusticl", "libclang", "libteflon", "VkLayer"].iter().any(|i| n.contains(i)) || n.ends_with("_drv_video.so") || n.ends_with(".a")
            || n.starts_with("libvulkan_") && !n.starts_with("libvulkan_lvp") || n.contains("_icd.") && !n.starts_with("lvp");
        (!altri).then(|| format!("{suo}{p}"))
    })?;
    // Le cartelle che la base guarda: dentro ci va quello che c'è in ogni pezzo, dove spesso sono collegamenti ad altre.
    for g in v("merge-dirs").split(';').filter(|g| !g.is_empty()) {
        let Some(vera) = strada(fab, &format!("{suo}{g}"), &mut Vec::new(), &mut BTreeSet::new()).map(|v| v + "/") else { continue };
        let sue: Vec<String> = fab.file.range(vera.clone()..).map_while(|x| x.0.strip_prefix(&vera)).map(String::from).collect();
        sue.iter().for_each(|p| fab.link(&format!("{dir}/{g}/{p}"), &format!("/{vera}{p}")));
    }
    Ok((format!(":/{suo}lib"), format!("export __EGL_VENDOR_LIBRARY_DIRS=/{dir}/glvnd/egl_vendor.d LIBGL_DRIVERS_PATH=/{suo}lib/dri\n")))
}

/// Il server delle finestre X11 (`cushion/src/xwm.rs`), che nella base non c'è: quello di Ubuntu, con tutte le sue
/// librerie in una cartella sua, perché quelle della base sono di un'altra famiglia.
fn server_x(cat: &mut Catalogo, fab: &mut Fabbrica) -> Res<()> {
    const X: &str = "usr/lib/haiku/x";
    passo(68, "Scarico il server delle finestre X11");
    cat.leggi("main")?;
    let senza: Vec<String> = app::SENZA.split(' ').map(String::from).collect();
    let tasti = fab.file.keys().any(|n| n.starts_with("usr/share/X11/xkb"));
    for n in cat.dipendenze(&[], &format!("libc6,{}", app::XWAYLAND), &senza)? {
        let (file, byte, sha) = { let p = &cat.p[&n]; (p.file.clone(), p.byte, p.sha.clone()) };
        let b = cat.ubuntu(&file, Some(byte), |_| {})?;
        controlla(&b, &sha)?;
        Fabbrica::stendi(&b, &mut Vec::new(), &mut BTreeMap::new(), |p, d, fl| {
            let (dove, n) = p.rsplit_once('/').unwrap_or(("", p));
            let a = if dove == "usr/lib/x86_64-linux-gnu" && n.contains(".so") || ["usr/bin/Xwayland", "usr/bin/xkbcomp"].contains(&p) {
                format!("{X}/{n}")
            } else if !tasti && p.starts_with("usr/share/X11/xkb/") {
                p.to_string()
            } else {
                return Ok(());
            };
            let qui = |d: &[u8]| d.rsplit(|c| *c == b'/').next().unwrap_or(d).to_vec();
            fab.file.insert(a, pronto(if fl == LINK { qui(d) } else { d.to_vec() }, fl));
            Ok(())
        })?;
    }
    for n in ["Xwayland", "xkbcomp"] {
        fab.file.insert(format!("usr/bin/{n}"), pronto(format!("#!/bin/sh\nexec /{X}/ld-linux-x86-64.so.2 --library-path /{X} /{X}/{n} \"$@\"\n").into(), EXEC));
    }
    Ok(())
}

/// Quello che serve ad `apply_extra`, il programma con cui l'app apre quello che ha preso da un altro sito: lui, i comandi
/// che nomina, e le loro librerie.
fn attrezzi(fab: &mut Fabbrica) -> Res<Vec<Pezzo>> {
    let (mut v, mut visti) = (Vec::new(), BTreeSet::new());
    let mut coda: Vec<String> = "app/bin/apply_extra usr/bin/sh usr/bin/bash usr/bin/gzip usr/bin/xz usr/bin/zstd".split(' ').map(String::from).collect();
    coda.extend("cat chmod cp dirname basename env find grep head install ln ls mkdir mv rm rmdir sed tail tar touch tr".split(' ').map(|c| format!("usr/bin/{c}")));
    while let Some(n) = coda.pop() {
        let Some(n) = segui(fab, &n, &mut v, &mut visti).filter(|n| visti.insert(n.clone())) else { continue };
        let b = fab.leggi(&n)?;
        if let Some(e) = elf(&b) {
            coda.push("lib64/ld-linux-x86-64.so.2".into());
            coda.extend(e.serve.iter().flat_map(|l| [format!("app/lib/{l}"), format!("usr/lib/x86_64-linux-gnu/{l}"), format!("usr/lib/{l}")]));
        } else if n.starts_with("app/bin/") || n.starts_with("usr/bin/") {
            let t = String::from_utf8_lossy(&b[..b.len().min(1 << 16)]).into_owned();
            let parole: BTreeSet<&str> = t.split(|c: char| !c.is_ascii_alphanumeric() && !"._+-".contains(c)).filter(|p| !p.is_empty()).collect();
            coda.extend(parole.iter().flat_map(|p| [format!("app/bin/{p}"), format!("usr/bin/{p}")]));
            if t.contains("python3") {
                coda.extend(fab.file.keys().filter(|n| n.starts_with("usr/lib/python3") && !n.contains("/test")).cloned());
            }
        }
        let f = fab.file[&n].flags;
        v.push((n, b, f));
    }
    Ok(v)
}

/// Il file vero a cui porta `n`; i collegamenti per strada vanno in `v`.
fn segui(fab: &Fabbrica, n: &str, v: &mut Vec<Pezzo>, visti: &mut BTreeSet<String>) -> Option<String> {
    strada(fab, n, v, visti).filter(|n| fab.file.contains_key(n))
}

fn strada(fab: &Fabbrica, n: &str, v: &mut Vec<Pezzo>, visti: &mut BTreeSet<String>) -> Option<String> {
    let (mut qui, mut resto) = (String::new(), n.split('/').rev().map(String::from).collect::<Vec<_>>());
    let mut giri = 0;
    while let Some(p) = resto.pop() {
        if p == ".." {
            qui.truncate(qui.rfind('/').unwrap_or(0));
        }
        if ["", ".", ".."].contains(&&p[..]) {
            continue;
        }
        let q = match (&qui[..], &p[..]) { ("", "bin" | "sbin" | "lib" | "lib64") => format!("usr/{p}"), ("", _) => p, _ => format!("{qui}/{p}") };
        if let Some(File { da: Da::Byte(b), flags: LINK, .. }) = fab.file.get(&q) {
            giri += 1;
            if giri > 20 {
                return None;
            }
            if b.starts_with(b"/") {
                qui.clear();
            }
            resto.extend(String::from_utf8_lossy(b).split('/').rev().map(String::from));
            if visti.insert(q.clone()) {
                v.push((q, b.clone(), LINK));
            }
        } else {
            qui = q;
        }
    }
    Some(qui)
}

/// Un file da solo (`.filez`): un capo, poi il contenuto compresso.
fn sfuso(id: &[u8], b: &[u8], fab: &mut Fabbrica) -> Option<Pezzetto> {
    let k = 8 + u32::from_be_bytes(b.get(..4)?.try_into().ok()?) as usize;
    let c = dentro((b"(tuuuusa(ayay))", b.get(8..k)?))?;
    let link = c[5].1.strip_suffix(b"\0")?;
    fab.debs.push(if link.is_empty() { [b"z", &b[k..]].concat() } else { [b"\0", link].concat() });
    let k = fab.debs.len() - 1;
    file(id, [c[1].1, c[2].1, c[3].1], c[6].1, fab.blocco(k).ok()?, k, 0)
}

/// Un file, se l'impronta che ha (proprietario, permessi, contenuto) è `id`.
fn file(id: &[u8], [u, g, m]: [&[u8]; 3], x: &[u8], d: &[u8], blocco: usize, da: usize) -> Option<Pezzetto> {
    let modo = m.iter().fold(0u32, |a, &c| a << 8 | c as u32);
    let link = modo & 0o170000 == 0o120000;
    let mut c = [u, g, m, &[0; 4], if link { d } else { b"" }, b"\0"].concat();
    let fine = c.len();
    c.extend(x);
    // Dove finisce il nome, con quanti byte bastano.
    let k = if c.len() < 255 { 1 } else { 2 };
    c.extend(&fine.to_le_bytes()[..k]);
    let mut h = Sha256::new();
    h.update((c.len() as u32).to_be_bytes());
    h.update([0; 4]);
    h.update(&c);
    if !link {
        h.update(d);
    }
    (h.finalize()[..] == *id).then(|| Pezzetto { blocco, da, n: d.len(), flags: if link { LINK } else if modo & 0o111 != 0 || d.starts_with(b"\x7fELF") { EXEC } else { 0 }, sha: Sha256::digest(d).into() })
}

/// I file di un blocco: una lista di ordini dice quali pezzi del mucchio sono ogni oggetto di `quali`.
fn parte(b: &[u8], quali: &[u8], blocco: usize, a: &mut Albero) -> Option<()> {
    let v = dentro((b"(a(uuu)aa(ayay)ayay)", b))?;
    let (modi, extra, mucchio) = (dentro(v[0])?, dentro(v[1])?, v[2].1);
    let base = mucchio.as_ptr() as usize - b.as_ptr() as usize;
    let mut o = v[3].1.iter();
    let mut quali = quali.chunks_exact(33);
    let (mut aperto, mut pezzi) = (None, Vec::<(usize, usize)>::new());
    while let Some(&op) = o.next() {
        let mut n = || {
            let (mut x, mut s) = (0usize, 0);
            loop {
                let c = *o.next()?;
                x |= ((c & 127) as usize).checked_shl(s)?;
                s += 7;
                if c < 128 {
                    return Some(x);
                }
            }
        };
        match op {
            b'S' | b'o' => {
                let q = quali.next()?;
                let m = if q[0] == 1 { Some((n()?, n()?)) } else { None };
                let lungo = n()?;
                pezzi.clear();
                if op == b'S' {
                    pezzi.push((n()?, lungo));
                }
                aperto = Some((q, m));
            }
            b'w' => {
                let k = n()?;
                let da = n()?;
                match pezzi.last_mut() {
                    Some(p) if p.0 + p.1 == da => p.1 += k,
                    _ => pezzi.push((da, k)),
                }
            }
            b'c' => {}
            _ => return None,
        }
        if matches!(op, b'S' | b'c') {
            let (q, m) = aperto.take()?;
            // Da zero, ogni file sta tutto di seguito.
            let &[(da, k)] = &pezzi[..] else { return None };
            let d = mucchio.get(da..da.checked_add(k)?)?;
            match m {
                Some((m, x)) => {
                    let m = modi.get(m)?.1;
                    let f = file(&q[1..], [&m[..4], &m[4..8], &m[8..]], extra.get(x)?.1, d, blocco, base + da)?;
                    a.file.insert(q[1..].to_vec(), f);
                }
                None if q[0] == 2 => {
                    (impronta(d) == q[1..]).then_some(())?;
                    a.rami.insert(q[1..].to_vec(), d.to_vec());
                }
                None => {}
            }
        }
    }
    Some(())
}

/// Il nome corto di un'app: `info.febvre.Komikku` è `komikku`, `org.telegram.desktop` è `telegram`.
fn corto(id: &str) -> String {
    let id = id.to_lowercase();
    id.rsplit('.').find(|p| !["app", "client", "desktop", "gui"].contains(p)).unwrap_or(&id).replace('_', "-")
}

/// Il nome dentro un link o un file di Flathub, se lo è.
pub fn nome(cosa: &str) -> Option<String> {
    let t = cosa.trim_start_matches("https://").trim_start_matches("http://").trim_start_matches("www.");
    let id = t.strip_prefix("flathub.org/").and_then(|t| Some(t.split(['?', '#']).next()?.trim_end_matches('/').rsplit('/').next()?.to_string())).or_else(|| {
        let t = std::fs::read_to_string(cosa).ok().filter(|_| cosa.ends_with(".flatpakref"))?;
        t.lines().find_map(|l| Some(l.strip_prefix("Name=")?.trim().to_string()))
    });
    let intero = || cosa.matches('.').count() > 1 && cosa.split('.').next().is_some_and(|p| p.bytes().all(|c| c.is_ascii_alphabetic()));
    id.or_else(|| intero().then(|| cosa.into())).filter(|id| id.bytes().all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c)))
}

/// L'app `cosa` (nome intero o corto), da Flathub. Falso se lì non c'è.
pub fn fai(cat: &mut Catalogo, cosa: &str, chiedi: bool) -> Res<bool> {
    let mut f = Flathub::apri(cat)?;
    let Some(id) = f.cerca(cosa) else { return Ok(false) };
    if let Some((fab, m)) = prepara(&mut f, &id, chiedi)? {
        fab.scrivi(&m)?;
    }
    Ok(true)
}

/// I file dell'app e la sua scheda; niente se la persona non la vuole.
fn prepara(f: &mut Flathub, id: &str, chiedi: bool) -> Res<Option<(Fabbrica, String)>> {
    let sua = f.ramo(&format!("app/{id}/x86_64/stable"), true)?;
    let chiede = |k: &str| valore(&sua.dati, "Application", k);
    let base = chiede("runtime");
    let sotto = f.ramo(&format!("runtime/{base}"), true)?;
    let (n, resto) = base.split_once('/').ok_or(ROTTO)?;
    // Di cento lingue ne serve una: i suoi file si prendono uno a uno.
    let mut lingue = Vec::new();
    for (n, ramo, dove, dati) in [(id, "x86_64/stable", "app", &sua.dati), (n, resto, "usr", &sotto.dati)] {
        let r = format!("runtime/{n}.Locale/{ramo}");
        if f.indice.contains_key(&r) {
            // Quasi sempre `share/runtime/locale`; Thunderbird e Firefox ne vogliono un'altra.
            let sua = valore(dati, &format!("Extension {n}.Locale"), "directory");
            let ramo = match f.ramo(&r, false) {
                // Un avanzo di anni fa (GIMP), che l'app non nomina più e che ha una firma troppo debole.
                Err(_) if sua.is_empty() => continue,
                r => r?,
            };
            lingue.push((ramo, format!("{dove}/{}", Some(sua.trim_matches('/')).filter(|s| !s.is_empty()).unwrap_or("share/runtime/locale"))));
        }
    }
    let nome = corto(id);
    if !app::presenta(chiedi, format!("{nome}\t\t2\t{}\tflathub.org\t\t", f.peso))? {
        return Ok(None);
    }
    let mut fab = Fabbrica::default();
    f.albero(&sua, &mut fab, "", |p| (!p.contains("share/locale/") || p.ends_with("/it") || p.contains("/it/")).then(|| format!("app/{p}")))?;
    let miei: Vec<String> = fab.file.keys().cloned().collect();
    let mut usa = f.usa.take().unwrap_or_default();
    let prese = valore(&sua.dati, "Context", "sockets");
    let vecchia = prese.contains("x11") && !prese.split(';').any(|p| p == "wayland");
    f.albero(&sotto, &mut fab, "", |p| {
        let p = if p.starts_with("etc/") { p.into() } else { format!("usr/{p}") };
        app::posto(&p).or_else(|| app::icona(&p).then_some(p)).filter(|p| !p.starts_with("usr/include/") && !p.ends_with(".a"))
    })?;
    for (r, dove) in &lingue {
        f.albero(r, &mut fab, "files/it/", |p| Some(format!("{dove}/{p}")))?;
    }
    if !sua.extra.is_empty() {
        let mut pezzi = attrezzi(&mut fab)?;
        for (n, byte, sha, url) in &sua.extra {
            let da = url.split('/').nth(2).unwrap_or("");
            let b = f.cat.rete.prendi(url, Some(*byte), |_| {}).map_err(|e| e.map_or_else(|e| e, |n| format!("Il programma sta su {da}, che ha risposto {n}.")))?;
            controlla(&b, sha)?;
            f.avanti(b.len());
            pezzi.push((format!("app/extra/{n}"), b, 0));
        }
        f.usa = Some(usa);
        for (n, b, fl) in cantiere::extra(pezzi)? {
            f.nota(&b);
            fab.file.insert(n, pronto(b, fl));
        }
        usa = f.usa.take().unwrap_or_default();
    }
    let [tre_d, x11] = usa;
    let mut librerie = parti(f, &sua.dati, "app", "stable", &mut fab)? + &parti(f, &sotto.dati, "usr", base.rsplit('/').next().unwrap_or(""), &mut fab)?;
    let mut gl = String::new();
    if tre_d {
        let (l, righe) = mesa(f, &sotto.dati, &mut fab)?;
        (librerie, gl) = (librerie + &l, righe);
    }
    if vecchia || prese.contains("x11") && x11 {
        server_x(f.cat, &mut fab)?;
    }
    // La scheda, le icone, la versione.
    let mut fuori = Vec::new();
    let tipi = fab.file.keys().filter(|n| n.starts_with("usr/") && anteprime::serve(n)).cloned();
    for n in tipi.chain(miei.iter().filter(|n| anteprime::serve(n)).cloned()).collect::<Vec<_>>() {
        if let Ok(b) = fab.leggi(&n) {
            fab.anteprime.nota(&n, &b);
        }
    }
    for n in miei {
        let s = n.replacen("app/", "usr/", 1);
        if s == format!("usr/share/applications/{id}.desktop") || s.starts_with("usr/share/icons/") && s.contains(&format!("/apps/{id}.")) || s.contains("/metainfo/") || s.contains("/appdata/") {
            fuori.push((s, fab.leggi(&n)?));
        }
    }
    let info = fuori.iter().find(|f| f.0.ends_with(".xml")).map(|f| String::from_utf8_lossy(&f.1).into_owned()).unwrap_or_default();
    let versione = app::versione(info.split_once("<release ").and_then(|t| t.1.split_once("version=\"")?.1.split('"').next()).unwrap_or(""));
    let desk = app::scheda_app(&fuori);
    let (come, icona) = fab.vesti(&fuori, desk.as_ref().map(|d| d.0.clone()), &nome);
    let mut anche = format!("export FLATPAK_ID={id} PATH=/app/bin:/usr/bin LD_LIBRARY_PATH=/app/lib{librerie} XDG_CONFIG_DIRS=/app/etc/xdg:/etc/xdg XDG_DATA_DIRS=\"$d:/app/share:/usr/share\" XDG_CONFIG_HOME=\"$HOME/.config\" XDG_DATA_HOME=\"$HOME/.local/share\" XDG_CACHE_HOME=\"$HOME/.cache\" XDG_STATE_HOME=\"$HOME/.local/state\"\nmkdir -p \"$XDG_RUNTIME_DIR/app/$FLATPAK_ID\"\n{gl}{}", if vecchia { app::VECCHIE } else { "" });
    // Prima quello che vuole la base, poi quello che vuole l'app.
    for (k, v) in [&sotto.dati, &sua.dati].iter().flat_map(|t| gruppo(t, "Environment").lines().filter_map(|l| l.split_once('=')).map(|(k, v)| (k.to_string(), v.to_string())).collect::<Vec<_>>()) {
        if k.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_') && !v.contains('\'') && k != "XDG_DATA_DIRS" {
            // In coda le nostre: Blender mette solo le sue, e senza il disegnatore 3D non si apre.
            let poi = if k == "LD_LIBRARY_PATH" { ":$LD_LIBRARY_PATH" } else { "" };
            anche += &format!("export {k}='{v}'{poi}\n");
        }
    }
    // Come nelle app fatte coi pacchetti di Ubuntu: chiudere e ridurre stanno già nel titolo del foglio.
    fab.file.insert("etc/glib-2.0/settings/defaults".into(), app::pronto("[org/gnome/desktop/wm/preferences]\nbutton-layout=':'\n[org/gnome/desktop/interface]\ncursor-theme='haiku'\n".into(), 0));
    // Senza questo file i caratteri della base non si leggono; di qui passano anche quelli del sistema.
    fab.file.insert("run/host/font-dirs.xml".into(), app::pronto("<fontconfig><include ignore_missing=\"yes\">/etc/fonts/local.conf</include></fontconfig>\n".into(), 0));
    // Il vero `ldconfig` legge un elenco che qui non c'è, e Python non troverebbe le librerie.
    if let Some(p) = strada(&fab, "usr/sbin/ldconfig", &mut Vec::new(), &mut BTreeSet::new()) {
        fab.file.insert(p, app::pronto(app::LDCONFIG.into(), EXEC));
    }
    // Electron e Chrome chiedono a Flatpak una sandbox per ogni pagina: qui l'app intera è già chiusa.
    if let Some(p) = strada(&fab, "app/bin/zypak-helper", &mut Vec::new(), &mut BTreeSet::new()) {
        fab.file.insert(p, app::pronto(ZYPAK.into(), EXEC));
    }
    let comando = chiede("command");
    let entry = fab.avvia(&format!("/app/bin/{comando}"), &desk.filter(|d| d.1 == comando).map_or(String::new(), |d| d.3), &versione, &anche);
    fab.link(&format!("usr/bin/{nome}"), &format!("/{entry}"));
    let m = format!("id = \"linux.{nome}\"\nname = \"{come}\"\nversion = \"{versione}\"\narch = \"x86_64\"\nentry = \"{entry}\"\norigin = \"linux\"\ncommands = \"{nome}\"\nwindow = \"640x480\"\n{icona}{}", fab.righe_file(&fuori));
    haiku_pkg::Manifest::parse(&m).map_err(no("L'app ha un nome che qui non va bene."))?;
    Ok(Some((fab, m)))
}

/// `zypak-helper host - PROGRAMMA …` avvia un programma fatto con Chromium.
const ZYPAK: &str = "#!/bin/sh\nshift 2\nexec \"$@\" --no-sandbox --ozone-platform=wayland --disable-gpu\n";

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};

    #[test]
    fn nomi() {
        assert_eq!(corto("info.febvre.Komikku"), "komikku");
        assert_eq!(corto("org.telegram.desktop"), "telegram");
        assert_eq!(valore(&pari("[A]\nx = 1\n[B]\nx = a=b\ny=2"), "B", "x"), "a=b");
        for (a, b) in [("https://flathub.org/apps/info.febvre.Komikku", Some("info.febvre.Komikku")), ("https://flathub.org/it/apps/org.gnome.Podcasts?x=1", Some("org.gnome.Podcasts")), ("org.gnome.Podcasts", Some("org.gnome.Podcasts")), ("htop", None), ("linux-image-6.8.0-31", None), ("https://github.com/a/b.c.d", None), ("/tmp/a.b.c", None)] {
            assert_eq!(nome(a).as_deref(), b, "{a}");
        }
    }

    /// Un Flathub piccolissimo, fatto con `ostree` e `flatpak build-update-repo` veri: un'app, la sua base, le lingue.
    #[test]
    fn archivio_vero() {
        let tar = sgonfia(include_bytes!("../prove/flathub.tar.gz"), "gz").unwrap();
        let mut file = BTreeMap::new();
        haiku_debpkg::tar_walk(&tar, |e| if let haiku_debpkg::Entry::File(p, d) = e {
            file.insert(String::from_utf8_lossy(p).trim_start_matches("./").to_string(), d.to_vec());
        }).unwrap();
        // Firmato con una chiave fatta per la prova.
        let mut firmati = 0;
        for (n, m) in file.iter().filter(|f| f.0.ends_with(".commitmeta")) {
            let mut c = file[n.trim_end_matches("meta")].clone();
            assert!(firmata(m, &c, &file["chiave"]) && !firmata(m, &c, CHIAVI));
            c[9] ^= 1;
            assert!(!firmata(m, &c, &file["chiave"]));
            firmati += 1;
        }
        assert_eq!(firmati, 5);
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        std::env::set_var("HAIKU_GITHUB", format!("http://{}", l.local_addr().unwrap()));
        std::env::remove_var("http_proxy");
        std::thread::spawn(move || for c in l.incoming() {
            let mut c = BufReader::new(c.unwrap());
            let (mut chiede, mut riga) = (String::new(), String::new());
            c.read_line(&mut chiede).unwrap();
            while c.read_line(&mut riga).unwrap() > 2 {
                riga.clear();
            }
            let b = chiede.split(' ').nth(1).and_then(|p| file.get(p.strip_prefix("/flathub/")?));
            let _ = c.get_mut().write_all(&[format!("HTTP/1.1 {}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n", if b.is_some() { "200 OK" } else { "404 no" }, b.map_or(0, |b| b.len())).as_bytes(), b.map_or(b"", |b| &b[..])].concat());
        });
        let mut cat = Catalogo::default();
        let mut f = Flathub::apri(&mut cat).unwrap();
        assert_eq!(f.cerca("nessuno"), None);
        let id = f.cerca("provino").unwrap();
        let (mut fab, m) = prepara(&mut f, &id, false).unwrap().unwrap();
        for r in ["name = \"Provino\"", "version = \"1.2.0\"", "icon = \"icona.svg\"", "commands = \"provino\""] {
            assert!(m.contains(r), "{r}: {m}");
        }
        for (n, d) in [("app/share/provino/testo", "Ciao da Flathub\n"), ("app/bin/provino2", "provino"), ("usr/lib/base.txt", "la base\n"), ("etc/base.conf", "conf\n"), ("app/share/runtime/locale/it/share/it/LC_MESSAGES/provino.mo", "ciao\n"), ("usr/bin/provino", "/usr/lib/haiku/avvia"),
            // Disegna in 3D: il pezzo di Mesa, e quello che la base cerca nelle cartelle in comune. E la parte in più che vuole sempre.
            ("usr/lib/x86_64-linux-gnu/GL/default/lib/libgallium.so", "gallium\n"), ("usr/lib/x86_64-linux-gnu/GL/glvnd/egl_vendor.d/50_mesa.json", "/usr/lib/x86_64-linux-gnu/GL/default/glvnd/egl_vendor.d/50_mesa.json"),
            ("usr/lib/x86_64-linux-gnu/GL/default/lib/libvulkan_lvp.so", "lvp\n"), ("app/video/lib/libvideo.so", "video\n")] {
            assert_eq!(String::from_utf8_lossy(&fab.leggi(n).unwrap_or_default()), d, "{n}");
        }
        assert!(!fab.file.keys().any(|n| n.contains("/de/") || n.starts_with("usr/include/") || n.contains("intel") || n.contains("drv_video") || n.contains("Xwayland")), "{:?}", fab.file.keys());
        let avvia = String::from_utf8(fab.leggi("usr/lib/haiku/avvia").unwrap()).unwrap();
        assert!(avvia.contains("export PROVA='due'\n") && avvia.contains(" LD_LIBRARY_PATH=/app/lib:/app/video/lib:/usr/lib/x86_64-linux-gnu/GL/default/lib "), "{avvia}");
    }

    /// Per aprire quello che arriva da un altro sito: i comandi nominati e le loro librerie, seguendo i collegamenti.
    #[test]
    fn attrezzi_che_servono() {
        let mut fab = Fabbrica::default();
        for (n, b, f) in [("app/bin/apply_extra", "#!/bin/sh\nbsdtar -xf a.deb; cat x|unzip y", EXEC), ("usr/bin/sh", "bash", LINK), ("usr/bin/bash", "\x7fELF", EXEC), ("usr/bin/bsdtar", "/usr/libexec/bsdtar", LINK), ("usr/libexec", "lib/exec", LINK), ("usr/lib/exec/bsdtar", "vero", EXEC), ("usr/bin/unzip", "z", EXEC), ("usr/bin/gimp", "g", EXEC), ("usr/bin/tar", "../bin/giro", LINK), ("usr/bin/giro", "tar", LINK)] {
            fab.file.insert(n.into(), pronto(b.into(), f));
        }
        let v = attrezzi(&mut fab).unwrap();
        let n: BTreeSet<&str> = v.iter().map(|p| &p.0[..]).collect();
        assert_eq!(n, BTreeSet::from(["app/bin/apply_extra", "usr/bin/bash", "usr/bin/bsdtar", "usr/bin/giro", "usr/bin/sh", "usr/bin/tar", "usr/bin/unzip", "usr/lib/exec/bsdtar", "usr/libexec"]));
        assert_eq!(v.len(), n.len());
    }
}
