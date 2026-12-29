//! Appunti (docs/appunti.md): il cuore `haiku_appunti` (`apps/appunticore`) disegnato a comandi come
//! Documenti. Le note sono i file `.md` di Documenti (anche nelle sottocartelle); ogni cambio torna
//! nel file, e quelli in Documenti anche su disco (`Ctx::office_store`).
use super::{iso, office_files};
use crate::app::*;
use crate::fs::{Fs, Id, Kind};
use crate::geom::*;
use crate::icons::Sym;
use crate::input::{Key, Mods};
use crate::paint::Painter;
use crate::text::{Face, Weight};
use alloc::borrow::Cow;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use haiku_appunti::{slot_char, Appunti as Core, K_CLICK, K_MENU, K_SHIFT, K_SYS, SLOTS, SYS_CERCA};

/// Riga del promemoria: elenco per nome.
const PER_NOME: &str = "appunti-per-nome";

pub struct Appunti {
    pub c: Core,
    /// File di ogni nota (stesso ordine di `c.notes`; `None` = nuova, ancora senza file).
    files: Vec<Option<Id>>,
    want: Option<Id>,
    dated: bool,
    at: (i32, i32),
    area: Rect,
    sent: iso::Misure,
    buf: Vec<u8>,
    d: iso::Decl,
    /// Note cifrate aperte: (nota, chiave, sale). Si salvano cifrate con questa chiave.
    keys: Vec<(usize, [u8; 32], [u8; 16])>,
    /// Contatore per la casualità dei nonce.
    n: u64,
    /// Come ogni file era scritto (1 = BOM, 2 = a capo di Windows): si risalva uguale.
    form: Vec<u8>,
    /// `Fs::gen` dell'ultima occhiata ai file.
    seen: u32,
}

/// Note cifrate: testata `cifrata: sì`, poi `%%haiku-cifrata <sale> <HMD1|nonce|cifrato>%%` in esadecimale.
/// Chiave = Argon2id della password (come l'accesso), cifratura XChaCha20-Poly1305 della cassaforte.
const MAGIC: &[u8; 4] = b"HMD1";

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}

fn derive(pw: &str, salt: &[u8; 16]) -> [u8; 32] {
    haiku_setup::password::Hash::new(pw.as_bytes(), salt, haiku_setup::password::COST).digest
}

fn seal(k: &[u8; 32], salt: &[u8; 16], text: &str, n: u64) -> String {
    // Seme del sistema, contatore e testo: lo stesso nonce torna solo per lo stesso testo.
    let mut d = haiku_password::Drbg::new(&crate::password_dati::random());
    d.mix(&n.to_le_bytes());
    d.mix(text.as_bytes());
    let b = haiku_password::vault::seal_bytes(k, MAGIC, text.as_bytes(), &mut |x| d.fill(x));
    format!("---\ncifrata: sì\n---\n{}{} {}%%\n", haiku_appunti::LOCK, hex(salt), hex(&b))
}

fn unseal(src: &str, pw: &str) -> Option<([u8; 32], [u8; 16], String)> {
    let rest = &src[src.find(haiku_appunti::LOCK)? + haiku_appunti::LOCK.len()..];
    let (salt, b) = rest[..rest.find("%%")?].split_once(' ')?;
    let salt: [u8; 16] = unhex(salt)?.try_into().ok()?;
    let k = derive(pw, &salt);
    let pt = haiku_password::vault::open_bytes(&k, MAGIC, &unhex(b.trim())?).ok()?;
    Some((k, salt, String::from_utf8(pt).ok()?))
}

/// Note `.md` e lavagne `.canvas` sotto `dir`, col percorso relativo senza `.md`.
fn collect<'a>(fs: &'a Fs, dir: Id, pre: &str, out: &mut Vec<(String, &'a str, Id)>) {
    for c in fs.children(dir) {
        let n = fs.node(c);
        if n.is_dir() {
            if !n.name.starts_with('.') {
                collect(fs, c, &format!("{pre}{}/", n.name), out);
            }
        } else if let Kind::Text(t) = &n.kind {
            // Note senza `.md`; le lavagne tengono `.canvas`.
            let name = n.name.strip_suffix(".md").or(n.name.ends_with(".canvas").then_some(n.name.as_str()));
            if let Some(base) = name {
                out.push((format!("{pre}{base}"), t, c));
            }
        }
    }
}

/// Il testo senza BOM e con gli a capo semplici (l'editor lavora così), e com'era.
fn plain(t: &str) -> (Cow<'_, str>, u8) {
    let (t, bom) = t.strip_prefix('\u{FEFF}').map_or((t, 0), |t| (t, 1));
    let crlf = t.matches("\r\n").count() * 2 > t.matches('\n').count();
    if crlf { (t.replace("\r\n", "\n").into(), bom | 2) } else { (t.into(), bom) }
}

/// L'inverso di `plain`.
fn shaped(t: String, form: u8) -> String {
    let t = if form & 2 != 0 { t.replace('\n', "\r\n") } else { t };
    if form & 1 != 0 { format!("\u{FEFF}{t}") } else { t }
}

/// Righe della nota a capo entro `w` lettere (per il PDF, che non va a capo da solo).
fn wrap(l: &str, w: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for word in l.split(' ') {
        if !cur.is_empty() && cur.chars().count() + word.chars().count() >= w {
            out.push(core::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(word);
    }
    out.push(cur);
    out
}

/// PDF a pagine A4: titoli in grassetto (`# `), 50 righe per pagina, un titolo grande apre una pagina nuova.
fn pdf(src: &str) -> Option<Vec<u8>> {
    let mut pages: Vec<String> = alloc::vec![String::new()];
    let mut n = 0;
    for (l, st) in super::pagine::markdown(src) {
        let rows = if st == super::pagine::MONO { alloc::vec![l] } else { wrap(&l, 88) };
        for (k, r) in rows.into_iter().enumerate() {
            if n >= 50 || st == 1 && k == 0 && n > 8 {
                pages.push(String::new());
                n = 0;
            }
            let pg = pages.last_mut().unwrap();
            if (1..super::pagine::MONO).contains(&st) {
                pg.push_str("# ");
            }
            pg.push_str(&r);
            pg.push('\n');
            n += 1;
        }
    }
    let refs: Vec<&str> = pages.iter().map(|p| p.trim_end()).collect();
    let mut out = alloc::vec![0; 256 * 1024];
    let len = haiku_office::pdf::write_text(&refs, &mut out)?;
    out.truncate(len);
    Some(out)
}

/// Documento di Documenti: titoli come stili, grassetto e corsivo come segni.
fn carta(src: &str) -> haiku_carta::Carta {
    use haiku_carta::rich::{RUN_B, RUN_I};
    let (mut lines, mut tags, mut runs) = (Vec::new(), Vec::new(), Vec::new());
    for b in haiku_md::parse(src).blocks {
        let pre = match &b.kind {
            haiku_md::Kind::Item(d, n, t) => format!("{}{}", "    ".repeat(*d as usize), match (t, n) {
                (1, _) => String::from("[ ] "),
                (2, _) => String::from("[x] "),
                (_, 0) => String::from("• "),
                _ => format!("{n}. "),
            }),
            _ => String::new(),
        };
        if let haiku_md::Kind::Code(_) | haiku_md::Kind::Math = b.kind {
            for l in b.text().lines() {
                lines.push(String::from(l));
                tags.push(0);
                runs.push(Vec::new());
            }
            continue;
        }
        let mut line = pre.clone();
        let mut r: Vec<haiku_carta::rich::Segno> = alloc::vec![0; pre.chars().count()];
        for (k, sp) in b.spans.iter().enumerate() {
            if sp.st & haiku_md::CELL != 0 && k > 0 {
                line.push('\t');
                r.push(0);
            }
            let m = if sp.st & haiku_md::BOLD != 0 { RUN_B } else { 0 } | if sp.st & haiku_md::ITALIC != 0 { RUN_I } else { 0 };
            line.push_str(&sp.text);
            r.extend(core::iter::repeat(m).take(sp.text.chars().count()));
        }
        tags.push(match b.kind {
            haiku_md::Kind::H(l) => l.min(3),
            _ => 0,
        });
        lines.push(line);
        runs.push(r);
    }
    haiku_carta::Carta::new(lines, tags, runs)
}

/// Presentazione: una diapositiva per titolo (o per riga `---`), il titolo in cima e i punti sotto.
fn slides(src: &str) -> Option<Vec<u8>> {
    let mut sl: Vec<(String, Vec<String>)> = Vec::new();
    for b in haiku_md::parse(src).blocks {
        match b.kind {
            haiku_md::Kind::H(_) => sl.push((b.text(), Vec::new())),
            haiku_md::Kind::Rule => sl.push((String::new(), Vec::new())),
            haiku_md::Kind::Code(_) => {}
            _ => {
                if sl.is_empty() {
                    sl.push((String::new(), Vec::new()));
                }
                sl.last_mut().unwrap().1.push(b.text());
            }
        }
    }
    sl.retain(|s| !s.0.is_empty() || !s.1.is_empty());
    sl.truncate(haiku_office::slides::MAX_SLIDES);
    let texts: Vec<String> = sl.iter().map(|(t, b)| format!("{t}\n{}", b.join("\n"))).collect();
    let refs: Vec<&[u8]> = texts.iter().map(|s| s.as_bytes()).collect();
    let (mut xml, mut out) = (alloc::vec![0; 256 * 1024], alloc::vec![0; 256 * 1024]);
    let n = haiku_office::slides::write_pptx_slides(&refs, &mut xml, &mut out).ok()?;
    out.truncate(n);
    Some(out)
}

/// Un file per nome, ovunque nella casa (prima uguale, poi senza maiuscole).
fn find(fs: &Fs, name: &str) -> Option<Id> {
    let hits = fs.search(fs.home, name, 64);
    hits.iter().copied().find(|&f| fs.node(f).name == name).or_else(|| hits.into_iter().find(|&f| fs.node(f).name.eq_ignore_ascii_case(name)))
}

/// Documento di Word → Markdown: stili di titolo come `#`, grassetto e corsivo come segni.
fn from_carta(c: &haiku_carta::Carta) -> String {
    use haiku_carta::rich::{HEAD, RUN_B, RUN_I};
    let mut o = String::new();
    for (i, l) in c.t.lines.iter().enumerate() {
        let h = c.t.side.tags.get(i).map_or(0, |t| t & HEAD);
        if h > 0 {
            o.push_str(&"#".repeat(h as usize));
            o.push(' ');
        }
        let runs = c.t.side.runs.get(i);
        let mut was = 0;
        for (k, ch) in l.chars().filter(|c| !('\u{E000}'..='\u{F8FF}').contains(c)).enumerate() {
            // Nei titoli il grassetto è già dello stile.
            let m = runs.and_then(|r| r.get(k)).copied().unwrap_or(0) & if h > 0 { RUN_I } else { RUN_B | RUN_I };
            if m != was {
                o.push_str(&close_open(was, m));
                was = m;
            }
            o.push(ch);
        }
        o.push_str(&close_open(was, 0));
        o.push_str("\n\n");
    }
    o
}

fn close_open(was: haiku_carta::rich::Segno, m: haiku_carta::rich::Segno) -> String {
    use haiku_carta::rich::{RUN_B, RUN_I};
    let mut s = String::new();
    for (bit, mk) in [(RUN_I, "*"), (RUN_B, "**")] {
        if was & bit != 0 && m & bit == 0 {
            s.push_str(mk);
        }
    }
    for (bit, mk) in [(RUN_B, "**"), (RUN_I, "*")] {
        if m & bit != 0 && was & bit == 0 {
            s.push_str(mk);
        }
    }
    s
}

/// Note da un file di Scaricati: `.md`, `.docx` (Word), `.csv` (base dati di Notion), `.zip` (Notion o
/// Obsidian, anche uno dentro l'altro). Tutte in piano: le cartelle restano solo nei nomi dei collegamenti.
fn gather(name: &str, data: &[u8], notion: bool, out: &mut Vec<(String, String)>) {
    use haiku_md::import;
    let low = name.to_lowercase();
    let file = import::clean_name(name.rsplit('/').next().unwrap_or(name));
    let stem = String::from(file.rsplit_once('.').map_or(file.as_str(), |x| x.0));
    let text = || core::str::from_utf8(data).ok();
    if low.ends_with(".md") {
        if let Some(t) = text() {
            out.push((stem, if notion { import::notion(t) } else { String::from(t) }));
        }
    } else if low.ends_with(".canvas") {
        if let Some(t) = text() {
            out.push((file, String::from(t)));
        }
    } else if low.ends_with(".csv") && !low.ends_with("_all.csv") {
        if let Some(t) = text() {
            let (view, rows) = import::table(&stem, t);
            for (n, body) in rows {
                // La pagina della riga c'è già (Notion esporta anche quella): le basta il campo.
                match out.iter_mut().find(|x| x.0 == n) {
                    Some(x) => x.1 = haiku_md::props::set(&x.1, "database", &stem),
                    None => out.push((n, body)),
                }
            }
            out.push((stem, view));
        }
    } else if low.ends_with(".docx") {
        if let Some(c) = super::documents::unpack(data, false) {
            out.push((stem, from_carta(&c)));
        }
    } else if low.ends_with(".zip") {
        let mut names: Vec<&[u8]> = Vec::new();
        if haiku_office::zip::list(data, |n| names.push(n)).is_none() {
            return;
        }
        let strs: Vec<&str> = names.iter().filter_map(|n| core::str::from_utf8(n).ok()).collect();
        let notion = import::is_notion(&strs);
        // I CSV per ultimi: trovano le pagine delle righe già lette.
        let mut order: Vec<&str> = strs.iter().copied().filter(|n| !n.ends_with('/') && !n.split('/').any(|c| c.starts_with('.') || c == "__MACOSX")).collect();
        order.sort_by_key(|n| n.to_lowercase().ends_with(".csv"));
        for n in order {
            let cap = if n.to_lowercase().ends_with(".zip") { data.len() * 2 + (1 << 20) } else { 1 << 20 };
            let mut buf = alloc::vec![0u8; cap];
            if let Ok(k) = haiku_office::zip::extract(data, n.as_bytes(), &mut buf) {
                gather(n, &buf[..k], notion, out);
            }
        }
    }
}

impl Appunti {
    pub fn new(fs: &Fs, file: Option<Id>) -> Appunti {
        let mut v = Vec::new();
        collect(fs, fs.docs, "", &mut v);
        let files = v.iter().map(|x| Some(x.2)).collect();
        let form = v.iter().map(|x| plain(x.1).1).collect();
        let when = v.iter().map(|x| fs.node(x.2).mtime).collect();
        let mut c = Core::new(v.into_iter().map(|x| (x.0, plain(x.1).0.into_owned())).collect(), "");
        c.dated(when);
        let mut a = Appunti { form, seen: fs.gen, c, files, want: file, dated: false, at: (0, 0), area: Rect::default(), sent: Default::default(), buf: Vec::new(), d: iso::Decl::default(), keys: Vec::new(), n: 0 };
        a.c.key(K_SYS | SYS_CERCA); // la Cerca sta nel titolo
        a.sync();
        a
    }

    fn sync(&mut self) {
        self.c.declare(&mut self.buf);
        self.d = iso::decl(&self.buf);
    }

    /// Esporta la nota aperta accanto ai Documenti: PDF, Word (Documenti) o presentazione (Scena).
    fn export(&mut self, cx: &mut Ctx, k: u8) {
        let Some(i) = self.c.cur else { return };
        let src = self.c.notes[i].1.clone();
        let data = match k {
            0 => pdf(&src),
            1 => super::documents::package(&carta(&src), false),
            _ => slides(&src),
        };
        let ext = ["pdf", "docx", "pptx"][k.min(2) as usize];
        let Some(data) = data else {
            return office_files::notify(cx, AppKind::Notes, "Nota troppo lunga per questo formato.");
        };
        if let Some(f) = office_files::save_copy(cx, AppKind::Notes, self.files.get(i).copied().flatten(), data, ext) {
            let body = format!("Esportata nei Documenti: {}", cx.fs.node(f).name);
            office_files::notify(cx, AppKind::Notes, &body);
        }
    }

    /// Scrive le note cambiate nei loro file (e su disco quelle in Documenti).
    fn save(&mut self, cx: &mut Ctx) {
        if let Some(k) = self.c.export.take() {
            self.export(cx, k);
        }
        if core::mem::take(&mut self.c.want_files) {
            // Si allegano le foto, i file di Scaricati e i documenti che non sono note.
            let mut v = Vec::new();
            for d in [cx.fs.pictures, cx.fs.downloads, cx.fs.docs] {
                for f in cx.fs.children(d) {
                    let n = cx.fs.node(f);
                    if !n.is_dir() && !n.name.ends_with(".md") && !n.name.ends_with(".canvas") && !v.contains(&n.name) {
                        v.push(n.name.clone());
                    }
                }
            }
            self.c.pick = Some(v);
            self.c.models = false;
            self.sync();
        }
        if let Some(name) = self.c.want_open.take() {
            match find(&cx.fs, &name) {
                Some(f) => cx.reqs.push(Req::Open(f)),
                None => office_files::notify(cx, AppKind::Notes, &format!("Non trovo «{name}» tra i file.")),
            }
        }
        if core::mem::take(&mut self.c.want_import) {
            let mut v = Vec::new();
            for f in cx.fs.children(cx.fs.downloads) {
                let n = cx.fs.node(f);
                match &n.kind {
                    Kind::Text(t) | Kind::Code(t) => gather(&n.name, t.as_bytes(), false, &mut v),
                    Kind::Office(b) => gather(&n.name, b, false, &mut v),
                    _ => {}
                }
            }
            let k = self.c.import(v);
            self.sync();
            let body = if k == 0 { String::from("Niente da importare in Scaricati (.md, .docx, .csv, .zip di Notion o Obsidian).") } else { format!("Importate {k} note da Scaricati.") };
            office_files::notify(cx, AppKind::Notes, &body);
        }
        if let Some((m, i, pw)) = self.c.want_crypt.take() {
            self.crypt(m, i, &pw, cx.now_min);
        }
        for i in core::mem::take(&mut self.c.want_move) {
            let Some(f) = self.files.get(i).copied().flatten().filter(|&f| cx.fs.exists(f)) else { continue };
            let path = self.c.notes[i].0.clone();
            let (folders, base) = path.rsplit_once('/').unwrap_or(("", &path));
            let dir = cx.fs.mkdirs(cx.fs.docs, folders, cx.now_min);
            let file = if base.ends_with(".canvas") { String::from(base) } else { format!("{base}.md") };
            if cx.fs.node(f).parent != dir {
                _ = cx.fs.move_to(f, dir);
            }
            if let Err(e) = cx.fs.rename(f, &file) {
                office_files::notify(cx, AppKind::Notes, e);
            }
        }
        for i in core::mem::take(&mut self.c.changed) {
            let (path, mut text) = self.c.notes[i].clone();
            if let Some(&(_, k, salt)) = self.keys.iter().find(|x| x.0 == i) {
                self.n += 1;
                text = seal(&k, &salt, &text, self.n);
            }
            self.files.resize(self.c.notes.len(), None);
            let f = match self.files[i].filter(|&f| cx.fs.exists(f)) {
                Some(f) => f,
                None => {
                    // Nuova nota: nella sua cartella sotto Documenti (creata se manca).
                    let (folders, base) = path.rsplit_once('/').unwrap_or(("", &path));
                    let dir = cx.fs.mkdirs(cx.fs.docs, folders, cx.now_min);
                    let file = if base.ends_with(".canvas") { String::from(base) } else { format!("{base}.md") };
                    let name = cx.fs.free_name(dir, &file);
                    let f = cx.fs.add(dir, &name, Kind::Text(String::new()), 0, cx.now_min);
                    self.files[i] = Some(f);
                    f
                }
            };
            self.form.resize(self.c.notes.len(), 0);
            let text = shaped(text, self.form[i]);
            // Su disco anche nelle sottocartelle di Documenti (`Lavoro/Nota.md`).
            let disk = cx.fs.rel(cx.fs.docs, f);
            if disk.is_some_and(|n| cx.office_store.is_some_and(|w| !w(&n, text.as_bytes(), true))) {
                cx.reqs.push(Req::Notify { app: AppKind::Notes, title: "Appunti".into(), body: "Salvata solo in questa sessione: il disco non risponde.".into() });
            }
            let n = cx.fs.node_mut(f);
            n.size = text.len() as u64;
            n.mtime = cx.now_min;
            n.kind = Kind::Text(text);
            self.c.when.resize(self.c.notes.len(), u32::MAX);
            self.c.when[i] = cx.now_min;
        }
        if let Some(f) = self.c.want_trash.take().and_then(|i| self.files.get(i).copied().flatten()) {
            match cx.fs.trash_it(f) {
                Ok(()) => office_files::notify(cx, AppKind::Notes, "Nota nel Cestino."),
                Err(e) => office_files::notify(cx, AppKind::Notes, e),
            }
            self.reload(cx.fs);
            self.sync();
        }
    }

    /// I file sono cambiati da fuori (cartella copiata, file tolto o riscritto): si rileggono. Vero se è così.
    fn reload(&mut self, fs: &Fs) -> bool {
        self.seen = fs.gen;
        let mut v = Vec::new();
        collect(fs, fs.docs, "", &mut v);
        // Una nota aperta con la password è in chiaro qui e cifrata nel file: non si confronta.
        let known = |p: &str, t: &str, f: Id| {
            self.files.iter().position(|&x| x == Some(f)).is_some_and(|j| self.c.notes[j].0 == p && (self.c.unlocked.contains(&j) || self.c.notes[j].1 == plain(t).0))
        };
        if v.len() == self.files.iter().flatten().count() && v.iter().all(|x| known(&x.0, x.1, x.2)) {
            return false;
        }
        let new = |j: usize| self.files.get(j).copied().flatten().and_then(|f| v.iter().position(|x| x.2 == f));
        let cur = self.c.cur.and_then(new);
        let keys: Vec<_> = self.keys.iter().filter_map(|k| Some((new(k.0)?, k.1, k.2))).collect();
        let open: Vec<_> = self.c.unlocked.iter().filter_map(|&j| Some((new(j)?, self.c.notes[j].1.clone()))).collect();
        let mut notes: Vec<(String, String)> = v.iter().map(|x| (x.0.clone(), plain(x.1).0.into_owned())).collect();
        self.form = v.iter().map(|x| plain(x.1).1).collect();
        self.files = v.iter().map(|x| Some(x.2)).collect();
        self.keys = keys;
        self.c.when = v.iter().map(|x| fs.node(x.2).mtime).collect();
        let unlocked = open.into_iter().map(|(j, t)| {
            notes[j].1 = t;
            j
        }).collect();
        self.c.reload(notes, cur, unlocked);
        true
    }

    /// 0 apre con la password, 1 cifra, 2 richiude, 3 toglie la cifratura.
    fn crypt(&mut self, m: u8, i: usize, pw: &str, now: u32) {
        let at = self.keys.iter().position(|x| x.0 == i);
        match (m, at) {
            (0, _) => match unseal(&self.c.notes[i].1, pw) {
                Some((k, salt, t)) => {
                    self.keys.push((i, k, salt));
                    self.c.reveal(i, t);
                }
                None => {
                    self.c.pw = Some((0, String::new()));
                    self.c.pw_err = true;
                }
            },
            (1, None) => {
                let mut d = haiku_password::Drbg::new(&crate::password_dati::random());
                d.mix(&[now.to_le_bytes(), (self.n as u32).to_le_bytes()].concat());
                d.mix(pw.as_bytes());
                let mut salt = [0u8; 16];
                d.fill(&mut salt);
                self.keys.push((i, derive(pw, &salt), salt));
                let t = self.c.notes[i].1.clone();
                self.c.reveal(i, t);
                self.c.changed.push(i);
            }
            (2, Some(a)) => {
                let (_, k, salt) = self.keys.remove(a);
                self.n += 1;
                let sealed = seal(&k, &salt, &self.c.notes[i].1, self.n);
                self.c.conceal(i, sealed);
                self.c.changed.push(i);
            }
            (3, Some(a)) => {
                self.keys.remove(a);
                self.c.unlocked.retain(|&x| x != i);
                self.c.changed.push(i);
            }
            _ => {}
        }
        self.sync();
    }

    fn send(&mut self, k: u32) -> bool {
        let r = self.c.key(k);
        if r.is_some() {
            self.sync();
        }
        r.is_some()
    }

    /// Quel che il cuore ha copiato va agli appunti del sistema. Vuoto no: una nota appena aperta ha un
    /// editor nuovo, e cancellerebbe quel che viene da fuori.
    fn copiato(&self, cx: &mut Ctx) {
        if !self.c.t.clip.is_empty() {
            cx.clip.clone_from(&self.c.t.clip);
        }
    }

    fn click(&mut self, x: i32, y: i32, extend: bool) {
        let (x, y) = ((x - self.at.0).clamp(0, 0xFFF) as u32, (y - self.at.1).clamp(0, 0xFFF) as u32);
        self.send(K_CLICK | if extend { K_SHIFT } else { 0 } | x << 12 | y);
    }
}

impl App for Appunti {
    fn kind(&self) -> AppKind {
        AppKind::Notes
    }
    fn title(&self, _fs: &Fs) -> String {
        // Sul foglio stretto l'elenco è dell'app, la nota ha il suo nome.
        self.c.cur.filter(|_| self.c.page_note || !self.c.narrow()).map_or_else(|| "Appunti".into(), |i| String::from(self.c.notes[i].0.rsplit('/').next().unwrap_or("").trim_end_matches(".canvas")))
    }
    fn size(&self) -> (i32, i32) {
        (1100, 700)
    }
    fn typing(&self) -> bool {
        true
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        if !self.dated {
            self.c.by_name = cx.memo.lines().any(|l| l == PER_NOME);
        }
        if !self.dated {
            self.dated = true;
            let t = cx.time;
            self.c.today = format!("{:04}-{:02}-{:02}", t.year, t.month, t.day);
            // Aperta con un file: quella nota.
            if let Some(i) = self.want.take().and_then(|f| self.files.iter().position(|&x| x == Some(f))) {
                self.c.open(i);
            }
        }
        if self.seen != cx.fs.gen && self.reload(&cx.fs) {
            self.sync();
        }
        self.c.t.clip_in(cx.clip);
        let mut fresh = self.sent.di(p, &th, r, &self.d, |k| _ = self.c.key(k));
        while let Some(i) = self.c.need() {
            let face = if i == 0 { Face::Ui } else { Face::Title };
            let w: Vec<u16> = (0..SLOTS).map(|s| p.fonts.as_mut().map_or(2048, |f| f.adv64(face, slot_char(s), 64, Weight::Regular)) as u16).collect();
            self.c.give(i, &w);
            fresh = true;
        }
        (self.at, self.area) = ((r.x, r.y), r);
        self.c.paint(&mut self.buf);
        let old = p.clip_to(r);
        self.sent.disegna(p, &th, r, &self.buf, Some(&mut *cx.icons));
        fresh |= self.d.propone();
        // Le immagini nei riquadri lasciati dal cuore (miniature dalla cache del sistema).
        for (b, name) in core::mem::take(&mut self.c.images) {
            if let Some(f) = find(&cx.fs, &name) {
                let img = cx.thumbs.get(&cx.fs, f, b[2], b[3]);
                p.image(img, Rect::new(r.x + b[0], r.y + b[1], b[2], b[3]), 12);
            }
        }
        p.restore(old);
        if fresh {
            self.sync();
        }
    }
    fn status(&self) -> Option<&str> {
        Some(&self.d.status)
    }
    fn head(&self) -> Vec<MenuItem> {
        self.d.head.clone()
    }
    fn chiede(&mut self) -> Option<crate::app::Chiede> {
        let [x, y, w, h] = self.c.colora.take()?;
        let (ora, usati) = self.c.colore();
        Some(crate::app::Chiede::Colore(crate::app::Colore { sotto: Rect::new(self.at.0 + x, self.at.1 + y, w, h), ora, usati, niente: Some("Senza colore"), id: 0 }))
    }
    fn colore(&mut self, cx: &mut Ctx, _id: u16, c: Option<u32>) {
        self.c.dai_colore(c);
        self.save(cx);
    }
    fn suggeriti(&self) -> Option<crate::app::Suggeriti> {
        self.d.suggeriti(self.at)
    }
    fn scelti(&self) -> Option<crate::app::Scelti> {
        self.d.accanto(self.at, self.area, self.c.accanto(), &[(30, None), (31, None), (32, Some(Sym::Brush)), (0, None), (33, Some(Sym::Legami))])
    }
    fn hover(&mut self, x: i32, y: i32) -> Cursor {
        [Cursor::Arrow, Cursor::Text, Cursor::Hand][self.c.puntatore(x - self.at.0, y - self.at.1) as usize]
    }
    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, _c: u8, m: Mods) {
        self.click(x, y, m.shift);
        self.save(cx);
    }
    fn drag(&mut self, _cx: &mut Ctx, x: i32, y: i32) {
        self.click(x, y, true);
    }
    fn up(&mut self, cx: &mut Ctx, x: i32, y: i32) {
        let (x, y) = ((x - self.at.0).clamp(0, 0xFFF) as u32, (y - self.at.1).clamp(0, 0xFFF) as u32);
        self.send(haiku_appunti::K_RELEASE | x << 12 | y);
        self.save(cx);
    }
    fn wheel(&mut self, _cx: &mut Ctx, x: i32, _y: i32, d: i32) {
        self.send(iso::rotella(x - self.at.0, d));
    }
    /// Ctrl+tasto prima del sistema (Ctrl+N è «Nuova nota»); Ctrl+W, Q e S restano al sistema.
    fn claims(&self, k: Key, m: Mods) -> bool {
        m.ctrl && !m.sup && !m.alt && !matches!(k, Key::Char('w' | 'q' | 's'))
    }
    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        // Appunti condivisi con le altre app: dentro e fuori dal cuore.
        self.c.t.clip_in(cx.clip);
        let f = self.d.fuoco();
        let used = self.sent.3.tasto(&self.d, k, m).is_some_and(|v| v.into_iter().fold(true, |_, c| self.send(c)));
        self.copiato(cx);
        self.d.segui(f, cx.reqs);
        self.save(cx);
        used
    }
    fn lati(&self) -> [Option<(u16, bool)>; 3] {
        self.d.lati
    }
    fn cerca(&self) -> Option<(crate::ui::TextField, String)> {
        self.sent.3.casella(&self.d)
    }
    fn cerca_mut(&mut self) -> Option<&mut crate::ui::TextField> {
        self.sent.3.titolo(&self.d)
    }
    fn campi(&mut self) -> Vec<&mut crate::ui::TextField> {
        self.sent.3.campi()
    }
    fn cerca_key(&mut self, cx: &mut Ctx, k: Key, m: Mods) {
        self.key(cx, k, m);
    }
    fn cerca_su(&mut self, su: bool) {
        self.send(K_SYS | SYS_CERCA | su as u32);
    }
    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        self.d.menus.clone()
    }
    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        if let Some(id) = id.checked_sub(iso::APP_IDS) {
            self.c.t.clip_in(cx.clip);
            let f = self.d.fuoco();
            self.send(K_MENU | id as u32);
            self.copiato(cx);
            self.d.segui(f, cx.reqs);
            if id == 17 {
                let mut m: String = cx.memo.lines().filter(|&l| l != PER_NOME).flat_map(|l| [l, "\n"]).collect();
                if self.c.by_name {
                    m += PER_NOME;
                    m.push('\n');
                }
                *cx.memo = m;
            }
            self.save(cx);
        }
    }
    fn autosave(&mut self, cx: &mut Ctx) -> Option<Id> {
        self.save(cx);
        self.c.cur.and_then(|i| self.files.get(i).copied().flatten()).filter(|&f| cx.fs.exists(f))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrive_nel_file_e_crea_le_note() {
        let mut d = crate::Desk::new(1280, 800, 256);
        d.office_store = Some(|n, _, _| n.ends_with(".md"));
        let id = d.open(AppKind::Notes, None);
        d.settle();
        let w = d.w as usize;
        let mut frame = alloc::vec![0u32; w * d.h as usize];
        d.frame(&mut frame, w);
        let t = d.app_of(id).unwrap().title(&crate::fs::Fs::new());
        assert_eq!(t, "Benvenuto in Appunti");
        // Si scrive in fondo al titolo: il file cambia subito.
        for ch in " ok".chars() {
            d.key(Key::Char(ch), Mods::NONE);
        }
        let f = d.fs.lookup(d.fs.docs, "Benvenuto in Appunti.md").unwrap();
        let Kind::Text(t) = &d.fs.node(f).kind else { panic!() };
        assert!(t.starts_with("# Benvenuto in Appunti ok\n"));
        // Ctrl+N: nuova nota, file nuovo in Documenti.
        d.key(Key::Char('n'), Mods { ctrl: true, ..Mods::NONE });
        d.key(Key::Char('X'), Mods::NONE);
        assert!(d.fs.lookup(d.fs.docs, "Senza titolo.md").is_some());
        // Un .md si apre con Appunti.
        assert_eq!(app_for_file(&Kind::Text(String::new()), "x.md"), AppKind::Notes);
        d.frame(&mut frame, w);
    }

    #[test]
    fn esporta_pdf_word_presentazione() {
        // Senza scrivania: i negozi globali delle prove in parallelo non vanno toccati.
        let src = "# Alba\n\nUn **forte** passo.\n\n- [ ] prova\n\n## Prezzi\n\n| A | B |\n|---|---|\n| 1 | 2 |\n";
        let c = carta(src);
        assert_eq!(c.t.lines, ["Alba", "Un forte passo.", "[ ] prova", "Prezzi", "A\tB", "1\t2"]);
        assert_eq!((c.t.side.tags[0], c.t.side.tags[3], c.t.side.runs[1][3]), (1, 2, haiku_carta::rich::RUN_B));
        assert!(pdf(src).unwrap().starts_with(b"%PDF"));
        assert!(super::super::documents::package(&c, false).unwrap().starts_with(b"PK"));
        assert!(slides(src).unwrap().starts_with(b"PK"));
        assert_eq!(wrap("aa bb cc", 5), ["aa bb", "cc"]);
    }

    #[test]
    fn importa_word_notion_obsidian() {
        // Word: andata e ritorno da Documenti.
        let docx = super::super::documents::package(&carta("# Alba\n\nUn **forte** e *lieve* passo.\n"), false).unwrap();
        let mut v = Vec::new();
        gather("Alba.docx", &docx, false, &mut v);
        assert_eq!(v[0].0, "Alba");
        assert!(v[0].1.starts_with("# Alba\n\nUn **forte** e *lieve* passo."), "{}", v[0].1);
        // Notion: zip con pagina, base dati e la cartella delle righe; i file nascosti restano fuori.
        let h = "0123456789abcdef0123456789abcdef";
        let page = format!("# Lavoro\n\nVedi [Progetti](Progetti%20{h}.csv) e [Sito](Progetti%20{h}/Sito%20{h}.md).\n");
        let row = "# Sito\n\nStato: In corso\n\nTesto.\n";
        let csv = "Name,Stato\nSito,In corso\nMostra,Fatto\n";
        let (n1, n2, n3) = (format!("Lavoro {h}.md"), format!("Progetti {h}.csv"), format!("Progetti {h}/Sito {h}.md"));
        let e: [(&[u8], &[u8]); 4] = [(n1.as_bytes(), page.as_bytes()), (n2.as_bytes(), csv.as_bytes()), (n3.as_bytes(), row.as_bytes()), (b".obsidian/app.json", b"{}")];
        let mut z = alloc::vec![0u8; 4096];
        let k = haiku_office::zip::write(&e, &mut z).unwrap();
        let mut v = Vec::new();
        gather("Export.zip", &z[..k], false, &mut v);
        let names: Vec<&str> = v.iter().map(|x| x.0.as_str()).collect();
        assert_eq!(names, ["Lavoro", "Sito", "Mostra", "Progetti"]);
        assert!(v[0].1.contains("[[Progetti]]") && v[0].1.contains("[[Sito]]"), "{}", v[0].1);
        assert!(v[1].1.contains("database: Progetti\n") && v[1].1.contains("---\n# Sito"), "{}", v[1].1);
        assert!(v[3].1.contains("where: database = Progetti"));
    }

    #[test]
    fn cifra_e_riapre() {
        let (k, salt) = (derive("alba", &[7; 16]), [7u8; 16]);
        let s = seal(&k, &salt, "# Segreto\n\nTesto.\n", 1);
        assert!(haiku_appunti::locked(&s) && s.starts_with("---\ncifrata: sì\n---\n") && !s.contains("Segreto"));
        assert_eq!(unseal(&s, "alba").unwrap().2, "# Segreto\n\nTesto.\n");
        assert!(unseal(&s, "sbagliata").is_none());
        // Il cuore: la nota cifrata chiede la password e non si scrive.
        let mut c = Core::new(alloc::vec![(String::from("Segreto"), s)], "");
        c.open(0);
        assert!(c.pw.is_some());
        for ch in "alba\r".chars() {
            c.key(if ch == '\r' { 13 } else { ch as u32 });
        }
        assert_eq!(c.want_crypt.as_ref().map(|w| (w.0, w.2.as_str())), Some((0, "alba")));
    }
}
