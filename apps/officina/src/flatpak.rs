//! App di Flathub. Lì ogni app è un albero di file con un'impronta sola in cima, firmata (OSTree): si scarica a pezzi già
//! compressi (`deltas`), ogni file si controlla, e insieme all'app si prende la base su cui è fatta (`org.gnome.Platform`).
//! L'app finisce in `app/`, la base in `usr/`, come se lo aspettano tutte e due.

use crate::app::{self, sgonfia, Fabbrica};
use crate::catalogo::verifica;
use crate::rete::Rete;
use crate::{no, passo, Res};
use haiku_pkg::{EXEC, LINK};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

const ROTTO: &str = "Quello che arriva da Flathub è rovinato.";
/// Moduli RSA delle due chiavi di Flathub: quella con cui firma (impronta 54A6CDDD8919FB204200D8AC562702E9E3ED7EE8) e la sua
/// principale (6E5C05D979C76DAF93C081354184DD4D907A7CAE). Presi da `flathub.flatpakrepo` nel pacchetto `flatpak` di Ubuntu.
const CHIAVI: &[u8; 1024] = include_bytes!("flathub.key");

/// Dove si chiede, e se si guarda la firma: il server finto delle prove non ce l'ha.
fn sito() -> (String, bool) {
    std::env::var("HAIKU_GITHUB").map_or(("https://dl.flathub.org/repo".into(), true), |s| (s + "/flathub", false))
}

// ---- GVariant, il formato di tutto quello che c'è qui dentro ----

type Pezzo<'a> = (&'a [u8], &'a [u8]);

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
fn dentro<'a>((t, d): Pezzo<'a>) -> Option<Vec<Pezzo<'a>>> {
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

fn testo(p: Pezzo) -> String {
    String::from_utf8_lossy(p.1.strip_suffix(b"\0").unwrap_or(p.1)).into_owned()
}

/// La voce `k` di un `a{sv}`, fuori dalla sua scatola.
fn voce<'a>(p: Pezzo<'a>, k: &str) -> Option<Pezzo<'a>> {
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
}

struct Flathub<'a> {
    rete: &'a mut Rete,
    /// Quello che c'è: nome intero, impronta.
    indice: BTreeMap<String, Vec<u8>>,
    peso: u64,
    fatti: u64,
}

impl<'a> Flathub<'a> {
    fn apri(rete: &'a mut Rete) -> Res<Self> {
        passo(1, "Leggo l'elenco delle app");
        let mut f = Flathub { rete, indice: BTreeMap::new(), peso: 0, fatti: 0 };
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
        self.rete.prendi(&format!("{}/{path}", sito().0), None, |_| {}).map_err(|e| e.map_or_else(|e| e, |n| format!("Flathub ha risposto {n}.")))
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
        let mut ramo = Ramo { radice: v[6].1.to_vec(), dati: voce(v[0], "xa.metadata").map(testo).unwrap_or_default(), dove: format!("deltas/{}", cartella(&id)), parti: Vec::new(), peso: 0 };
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
            parte(fab.blocco(k)?, quali, k, &mut a).ok_or(ROTTO)?;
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
                    a.file.insert(f[1].1.to_vec(), sfuso(f[1].1, &b, fab).ok_or(ROTTO)?);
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
pub fn fai(rete: &mut Rete, cosa: &str, chiedi: bool) -> Res<bool> {
    let mut f = Flathub::apri(rete)?;
    let Some(id) = f.cerca(cosa) else { return Ok(false) };
    if let Some((fab, m)) = prepara(&mut f, &id, chiedi)? {
        fab.scrivi(&m)?;
    }
    Ok(true)
}

/// I file dell'app e la sua scheda; niente se la persona non la vuole.
fn prepara(f: &mut Flathub, id: &str, chiedi: bool) -> Res<Option<(Fabbrica, String)>> {
    let sua = f.ramo(&format!("app/{id}/x86_64/stable"), true)?;
    if sua.dati.contains("[Extra Data]") {
        return Err("Quest'app prende il suo programma da un altro sito mentre si installa: qui ancora non si può.".into());
    }
    let gruppo = |t: &str, g: &str| t.split_once(&format!("[{g}]\n")).map_or(String::new(), |t| t.1.split("\n[").next().unwrap_or("").to_string());
    let chiede = |k: &str| gruppo(&sua.dati, "Application").lines().find_map(|l| l.strip_prefix(k)?.strip_prefix('=')).unwrap_or("").trim().to_string();
    let base = chiede("runtime");
    let sotto = f.ramo(&format!("runtime/{base}"), true)?;
    let (n, resto) = base.split_once('/').ok_or(ROTTO)?;
    // Di cento lingue ne serve una: i suoi file si prendono uno a uno.
    let mut lingue = Vec::new();
    for (r, dove) in [(format!("runtime/{id}.Locale/x86_64/stable"), "app"), (format!("runtime/{n}.Locale/{resto}"), "usr")] {
        if f.indice.contains_key(&r) {
            lingue.push((f.ramo(&r, false)?, dove));
        }
    }
    let nome = corto(id);
    if !app::presenta(chiedi, format!("{nome}\t\t2\t{}\tflathub.org\t\t", f.peso))? {
        return Ok(None);
    }
    let mut fab = Fabbrica::default();
    f.albero(&sua, &mut fab, "", |p| (!p.contains("share/locale/") || p.ends_with("/it") || p.contains("/it/")).then(|| format!("app/{p}")))?;
    let miei: Vec<String> = fab.file.keys().cloned().collect();
    f.albero(&sotto, &mut fab, "", |p| {
        let p = if p.starts_with("etc/") { p.into() } else { format!("usr/{p}") };
        app::posto(&p).or_else(|| app::icona(&p).then_some(p)).filter(|p| !p.starts_with("usr/include/") && !p.ends_with(".a"))
    })?;
    for (r, dove) in &lingue {
        f.albero(r, &mut fab, "files/it/", |p| Some(format!("{dove}/share/runtime/locale/{p}")))?;
    }
    // La scheda, le icone, la versione.
    let mut fuori = Vec::new();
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
    let mut anche = format!("export FLATPAK_ID={id} PATH=/app/bin:/usr/bin LD_LIBRARY_PATH=/app/lib XDG_CONFIG_DIRS=/app/etc/xdg:/etc/xdg XDG_DATA_DIRS=\"$d:/app/share:/usr/share\"\n");
    // Prima quello che vuole la base, poi quello che vuole l'app.
    for (k, v) in [&sotto.dati, &sua.dati].iter().flat_map(|t| gruppo(t, "Environment").lines().filter_map(|l| l.split_once('=')).map(|(k, v)| (k.to_string(), v.to_string())).collect::<Vec<_>>()) {
        if k.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_') && !v.contains('\'') && k != "XDG_DATA_DIRS" {
            anche += &format!("export {k}='{v}'\n");
        }
    }
    // Come nelle app fatte coi pacchetti di Ubuntu: chiudere e ridurre stanno già nel titolo del foglio.
    fab.file.insert("etc/glib-2.0/settings/defaults".into(), app::pronto("[org/gnome/desktop/wm/preferences]\nbutton-layout=':'\n[org/gnome/desktop/interface]\ncursor-theme='haiku'\n".into(), 0));
    let comando = chiede("command");
    let entry = fab.avvia(&format!("/app/bin/{comando}"), &desk.filter(|d| d.1 == comando).map_or(String::new(), |d| d.3), &versione, &anche);
    fab.link(&format!("usr/bin/{nome}"), &format!("/{entry}"));
    let m = format!("id = \"linux.{nome}\"\nname = \"{come}\"\nversion = \"{versione}\"\narch = \"x86_64\"\nentry = \"{entry}\"\norigin = \"linux\"\ncommands = \"{nome}\"\nwindow = \"640x480\"\n{icona}");
    haiku_pkg::Manifest::parse(&m).map_err(no("L'app ha un nome che qui non va bene."))?;
    Ok(Some((fab, m)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};

    #[test]
    fn nomi() {
        assert_eq!(corto("info.febvre.Komikku"), "komikku");
        assert_eq!(corto("org.telegram.desktop"), "telegram");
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
        assert_eq!(firmati, 3);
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
        let mut rete = Rete::default();
        let mut f = Flathub::apri(&mut rete).unwrap();
        assert_eq!(f.cerca("nessuno"), None);
        let id = f.cerca("provino").unwrap();
        let (mut fab, m) = prepara(&mut f, &id, false).unwrap().unwrap();
        for r in ["name = \"Provino\"", "version = \"1.2.0\"", "icon = \"icona.svg\"", "commands = \"provino\""] {
            assert!(m.contains(r), "{r}: {m}");
        }
        for (n, d) in [("app/share/provino/testo", "Ciao da Flathub\n"), ("app/bin/provino2", "provino"), ("usr/lib/base.txt", "la base\n"), ("etc/base.conf", "conf\n"), ("app/share/runtime/locale/it/share/it/LC_MESSAGES/provino.mo", "ciao\n"), ("usr/bin/provino", "/usr/lib/haiku/avvia")] {
            assert_eq!(String::from_utf8_lossy(&fab.leggi(n).unwrap_or_default()), d, "{n}");
        }
        assert!(!fab.file.keys().any(|n| n.contains("/de/") || n.starts_with("usr/include/")), "{:?}", fab.file.keys());
        assert!(String::from_utf8_lossy(&fab.leggi("usr/lib/haiku/avvia").unwrap()).contains("export PROVA='due'\n"));
    }
}
