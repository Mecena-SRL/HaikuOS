//! Documenti come Writer (LibreOffice): il cuore `haiku_carta` (`apps/cartacore`) disegna a
//! comandi (`iso::paint_cmds`) e dichiara ☰, verbi e riga in fondo (`iso::decl`), come Testo.
//! Formato nativo `.hdoc` (`Kind::Rich`, `haiku_carta::rich`): una riga per paragrafo, il primo
//! carattere è lo stile, i segni U+E000+k cambiano grassetto, corsivo e sottolineato.
//! Word e ODT si aprono e si esportano (`haiku_office::rich`).
use super::{carattere, elenchi, figure, iso, note_office, rimandi, tabelle};
use super::figure::parte;
use crate::apps::files::{Filo, Files, Scelto};
use haiku_cushion::screen::Pick;
use alloc::{boxed::Box, rc::Rc};
use core::cell::RefCell;
use crate::app::*;
use crate::fs::{date_of, Fs, Id, Kind, MONTHS_LONG};
use crate::geom::*;
use crate::icons::Sym;
use crate::input::{Key, Mods};
use crate::lang::say;
use crate::paint::Painter;
use crate::text::{Face, Weight};
use crate::theme::Theme;
use crate::ui;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use haiku_carta::{note, rich, slot_char, Carta, SLOTS};
use haiku_office::rich::{read_comments, read_docx_notes, read_odt_notes, write_comment, write_docx_notes, write_odt_notes, Comments};
use haiku_office::zip;
use haiku_testo::{K_CLICK, K_MENU, K_SHIFT, K_SYS, SYS_CERCA, SYS_DORME, SYS_RIGA};

/// Un docx di solo testo, un paragrafo per riga (i PDF esportati da Anteprima).
pub(crate) fn docx(text: &[u8]) -> Option<Vec<u8>> {
    let tags = vec![0u8; 1 + text.iter().filter(|&&b| b == b'\n').count()];
    let cap = text.len() * 8 + tags.len() * 256 + 16 * 1024;
    let (mut xml, mut z) = (vec![0u8; cap], vec![0u8; cap]);
    let n = write_docx_notes(text, &tags, &[], &[], &Comments::default(), &mut xml, &mut z).ok()?;
    z.truncate(n);
    Some(z)
}

/// Pacchetto docx (o odt) del documento. None se non entra nei buffer.
pub fn package(c: &Carta, odt: bool) -> Option<Vec<u8>> {
    let (righe, segni) = carattere::segnate(&c.t.lines, &c.t.side.runs);
    let (text, segni) = rich::flat(&righe, &segni);
    let runs: Vec<u8> = segni.iter().map(|&k| k as u8).collect();
    let (tags, col) = (&c.t.side.tags, &c.t.side.colori);
    let di = di_chi(&text, &segni);
    let com = if odt { None } else { commenti(&c.t.side.note, &di) };
    let ann = if odt { note_office::in_odt(&c.t.side.note) } else { Vec::new() };
    let ann: Vec<(&[u8], &[u8])> = ann.iter().map(|a| (a.0.as_bytes(), a.1.as_bytes())).collect();
    let turns = runs.windows(2).filter(|w| w[0] != w[1]).count();
    let cap = text.len() * 8 + (tags.len() + turns) * 256 + 16 * 1024 + com.as_ref().map_or(0, |c| c.1.len() + 4096) + ann.iter().map(|a| a.0.len() + a.1.len()).sum::<usize>();
    let (mut xml, mut z) = (vec![0u8; cap], vec![0u8; cap]);
    let n = if odt { write_odt_notes(text.as_bytes(), tags, &runs, col, &di, &ann, &mut xml, &mut z) } else {
        let com = com.as_ref().map_or(Comments::default(), |c| Comments { at: &di, ids: &c.0, xml: &c.1 });
        write_docx_notes(text.as_bytes(), tags, &runs, col, &com, &mut xml, &mut z)
    }
    .ok()?;
    z.truncate(n);
    let z = elenchi::scrivi(carattere::scrivi(z, odt, c)?, odt, &c.t.lines)?;
    rimandi::scrivi(tabelle::scrivi(figure::scrivi(z, odt, &c.t.side.figure)?, odt, &c.t.lines)?, odt, c)
}

/// Per ogni byte del testo quale commento, da 1 (0 = nessuno). L'a capo fra due parole dello stesso è suo.
fn di_chi(text: &str, segni: &[rich::Segno]) -> Vec<u8> {
    let mut di: Vec<u8> = segni.iter().map(|&k| rich::nota(k) as u8).collect();
    for i in (1..di.len().saturating_sub(1)).filter(|&i| text.as_bytes()[i] == b'\n') {
        let dopo = di[i + 1..].iter().zip(&text.as_bytes()[i + 1..]).find(|x| *x.1 != b'\n').map_or(0, |x| *x.0);
        di[i] = if di[i - 1] == dopo { dopo } else { 0 };
    }
    di
}

/// I commenti per Word: i numeri delle frasi di ognuno e `comments.xml`; `di` è di `di_chi`.
fn commenti(note: &[Vec<note::Voce>], di: &[u8]) -> Option<(Vec<(u16, u16)>, Vec<u8>)> {
    let (mut ids, mut n, mut o) = (Vec::new(), 0, 0);
    let mut xml = vec![0u8; 1024 + note.iter().flatten().map(|v| (v.testo.len() + v.chi.len()) * 6 + 400 + v.testo.matches('\n').count() * 64).sum::<usize>()];
    for (k, voci) in note.iter().enumerate() {
        let quante = if di.contains(&(k as u8 + 1)) { voci.len() as u16 } else { 0 };
        ids.push((n, quante));
        for v in &voci[..quante as usize] {
            o = write_comment(&mut xml, o, n, &v.chi, &note_office::data(v.quando), Some(&v.testo))?;
            n += 1;
        }
    }
    if n == 0 {
        return None;
    }
    let o = write_comment(&mut xml, o, 0, "", "", None)?;
    xml.truncate(o);
    Some((ids, xml))
}

/// I commenti di un docx: le frasi di ognuno, coi numeri che `di` e `of` dicono (`read_docx_notes`).
fn rileggi(data: &[u8], di: &mut [u8], of: &[u8; 256]) -> Option<Vec<Vec<note::Voce>>> {
    let (mut xml, mut buf) = (vec![0u8; 256 * 1024], vec![0u8; 64 * 1024]);
    let d = zip::extract(data, b"word/comments.xml", &mut xml).ok()?;
    let mut v: Vec<(u8, Vec<note::Voce>)> = Vec::new();
    read_comments(&xml[..d], &mut buf, |id, chi, quando, s| {
        let Some(&k) = of.get(id as usize + 1).filter(|&&k| k > 0) else { return };
        let voce = note::Voce { chi: chi.into(), quando: note_office::quando(quando), testo: s.into() };
        match v.iter_mut().find(|x| x.0 == k) {
            Some(x) => x.1.push(voce),
            None => v.push((k, vec![voce])),
        }
    })?;
    di.iter_mut().for_each(|k| *k = v.iter().position(|x| x.0 == *k).map_or(0, |i| i as u8 + 1));
    Some(v.into_iter().map(|x| x.1).collect())
}

/// Legge un docx o un odt. None se il file non è leggibile.
pub fn unpack(data: &[u8], odt: bool) -> Option<Carta> {
    let styles = parte(data, if odt { "styles.xml" } else { "word/styles.xml" })?;
    let xml = parte(data, if odt { "content.xml" } else { "word/document.xml" })?;
    if xml.is_empty() {
        return None;
    }
    let mut immagini = Vec::new();
    let (mut link, mut piedini) = (Vec::new(), Vec::new());
    let xml = rimandi::leggi(data, xml, odt, &mut link, &mut piedini);
    let mut caratteri = Vec::new();
    let xml = tabelle::leggi(figure::leggi(data, carattere::leggi(xml, odt, &mut caratteri), odt, &mut immagini), odt);
    let xml = if odt { elenchi::odt(&xml, &styles) } else { elenchi::docx(&xml, &parte(data, "word/numbering.xml")?, &styles) };
    // Il testo è sempre più corto del suo XML.
    let (d, cap) = (xml.len(), xml.len() + 1);
    let (mut out, mut fm, mut runs) = (vec![0u8; cap], vec![0u8; cap / 4 + 64], vec![0u8; cap]);
    let (mut col, mut di, mut of) = ([0u32; 31], vec![0u8; if odt { 0 } else { cap }], [0u8; 256]);
    // Le frasi di un odt: ognuna dice dove comincia, e poi dove finisce.
    let mut frasi: Vec<(Vec<u8>, usize, Option<usize>, note::Voce)> = Vec::new();
    let (k, n) = if odt {
        read_odt_notes(&xml[..d], &mut out, &mut fm, &mut runs, &mut col, |nome, at, d| match d {
            Some([chi, q, t]) => frasi.push((nome.into(), at, None, note::Voce { chi: chi.into(), quando: note_office::quando(q), testo: t.into() })),
            None => frasi.iter_mut().filter(|f| f.0 == nome).for_each(|f| f.2 = Some(at)),
        })
    } else { read_docx_notes(&xml[..d], &mut out, &mut fm, &mut runs, &mut col, &mut di, &mut of) }.ok()?;
    let note = if odt {
        let (d, note) = note_office::da_odt(&out[..k], frasi);
        di = d;
        note
    } else {
        rileggi(data, &mut di[..k], &of).unwrap_or_default()
    };
    let segni: Vec<rich::Segno> = (0..k).map(|i| runs[i] as rich::Segno | if note.is_empty() { 0 } else { (di[i] as rich::Segno) << 8 }).collect();
    let (mut lines, mut r) = rich::unflat(core::str::from_utf8(&out[..k]).ok()?, &segni);
    lines.truncate(n.max(1));
    r.truncate(lines.len());
    let tags = fm.iter().copied().take(lines.len()).collect();
    carattere::applica(&mut lines, &mut r);
    let mut c = Carta::new(lines, tags, r);
    (c.t.side.testa, c.t.side.piede, c.t.side.numeri) = carattere::bordi(data, odt);
    c.t.side.foglio = carattere::foglio(data, odt);
    c.t.side.note = note;
    c.t.side.figure = immagini;
    (c.t.side.link, c.t.side.piedini, c.t.side.caratteri) = (link, piedini, caratteri);
    c.t.side.colori = col.iter().take_while(|&&c| c > 0).map(|c| c & 0xFF_FFFF).collect();
    Some(c)
}

/// Il grafico dei dati di una tabella, come immagine.
fn grafico(p: &mut Painter, tipo: u8, dati: &str, largo: u16) -> Option<haiku_carta::figure::Immagine> {
    let (w, h) = (960, 540);
    let mut px = vec![0u32; (w * h) as usize];
    let mut q = Painter::new(&mut px, w, h, w as usize, 256, p.fonts.as_deref_mut());
    q.fill(Rect::new(0, 0, w, h), crate::geom::rgb(0xFFFFFF));
    crate::grafico::su_carta(&mut q, Rect::new(24, 16, w - 48, h - 32), tipo as u32, dati, 24);
    px.iter_mut().for_each(|c| *c |= 0xFF00_0000);
    figure::pronta(prisma::Image { w: w as u32, h: h as u32, px }, largo)
}

/// Il più grande documento che il disco accetta (`CARTA_MAX` del kernel).
const TETTO: usize = 4 << 20;
const PIENO: &str = "Il documento è pieno: togli qualche immagine.";

pub struct Documents {
    pub file: Option<Id>,
    pub c: Carta,
    pub dirty: bool,
    /// L'ultimo salvataggio è fallito: pallino corallo finché non riesce.
    pub errore: bool,
    /// Angolo dell'area, misure mandate, comandi e dichiarazione dell'ultimo disegno.
    at: (i32, i32),
    sent: iso::Misure,
    buf: Vec<u8>,
    d: iso::Decl,
    /// Barra unica: l'ultimo `SYS_RIGA` mandato (su, spostamento).
    su: u32,
    area: Rect,
    /// Millisecondi dell'ultimo giro.
    ora: u32,
    /// La finestra per scegliere un'immagine, e il suo filo.
    apri: Option<Box<Files>>,
    filo: Option<Rc<RefCell<Filo>>>,
    /// I pixel delle immagini del testo, per numero.
    pixel: Vec<Option<crate::paint::Bitmap>>,
    /// Si sta tirando l'angolo dell'immagine: quale.
    tira: Option<usize>,
    /// Dove si è fatto il doppio clic: il trascinamento lì vicino non disfa la scelta.
    doppio: Option<(i32, i32)>,
    /// Come si chiama finché non ha un file.
    nome: &'static str,
    /// La versione del testo con cui i grafici sono aggiornati.
    visto: (u32, usize),
    /// I file delle famiglie installate, per il PDF.
    installati: Vec<alloc::rc::Rc<Vec<u8>>>,
}

/// I modelli (`.hdoc`: il primo carattere di ogni riga è lo stile), nell'ordine di `MODELLI`; «{}» è la data di oggi.
fn modelli() -> [&'static str; 3] {
    [
        say(
            "@Nome Cognome\n@Via e numero, CAP Città\n@\nHSpettabile Destinatario\nHVia e numero, CAP Città\n@\n@Città, {}\n@\nPOggetto: di che cosa si tratta\n@\n@Gentile Destinatario,\n@le scrivo per dirle in poche righe di che cosa si tratta e che cosa le chiedo.\n@Qui i particolari che servono per rispondere: date, numeri, nomi.\n@Resto a disposizione per qualunque chiarimento.\n@\n@Cordiali saluti,\n@\n@Nome Cognome",
            "@Full Name\n@Street and number, City, Postcode\n@\nHRecipient\nHStreet and number, City, Postcode\n@\n@City, {}\n@\nPSubject: what this is about\n@\n@Dear Recipient,\n@I am writing to say in a few lines what this is about and what I am asking.\n@Here the details needed to reply: dates, numbers, names.\n@Please get in touch with any questions.\n@\n@Kind regards,\n@\n@Full Name",
        ),
        say(
            "ATitolo della relazione\n`Nome Cognome, {}\n@\nB\u{E101}2B6FD8\u{E008}In breve\n@Tre righe per chi ha poco tempo: che cosa si è fatto, che cosa si è trovato, che cosa si propone.\n@\nB\u{E008}Che cosa si è fatto\n@Da dove si è partiti, in quanto tempo, con chi.\n@\nB\u{E008}Che cosa si è trovato\n@• Il primo risultato, con il suo numero.\n@• Il secondo risultato.\n@• Quel che ancora non si sa.\n@\nB\u{E008}Che cosa si propone\n@1. Il primo passo, chi lo fa, entro quando.\n@2. Il secondo passo.",
            "AReport title\n`Full Name, {}\n@\nB\u{E101}2B6FD8\u{E008}In short\n@Three lines for busy readers: what was done, what was found, what is proposed.\n@\nB\u{E008}What was done\n@Where it started, how long it took, who took part.\n@\nB\u{E008}What was found\n@• The first result, with its number.\n@• The second result.\n@• What is still unknown.\n@\nB\u{E008}What is proposed\n@1. The first step, who does it, by when.\n@2. The second step.",
        ),
        say(
            "AVerbale della riunione\n`{}, ora e luogo\n@\n@\u{E001}Presenti:\u{E000} i nomi di chi c'era\n@\u{E001}Assenti:\u{E000} i nomi di chi mancava\n@\nB\u{E101}208F5A\u{E008}Di che cosa si è parlato\n@1. Il primo punto, in una riga.\n@2. Il secondo punto.\n@3. Il terzo punto.\n@\nB\u{E008}Che cosa si è deciso\n@• La prima decisione.\n@• La seconda decisione.\n@\nB\u{E008}Chi fa che cosa\n@• Nome: che cosa, entro quando.\n@• Nome: che cosa, entro quando.\n@\n`La prossima riunione: giorno e ora.",
            "AMeeting minutes\n`{}, time and place\n@\n@\u{E001}Present:\u{E000} who was there\n@\u{E001}Absent:\u{E000} who was missing\n@\nB\u{E101}208F5A\u{E008}What was discussed\n@1. The first item, in one line.\n@2. The second item.\n@3. The third item.\n@\nB\u{E008}What was decided\n@• The first decision.\n@• The second decision.\n@\nB\u{E008}Who does what\n@• Name: what, by when.\n@• Name: what, by when.\n@\n`Next meeting: day and time.",
        ),
    ]
}

impl Documents {
    fn leggi(fs: &Fs, file: Option<Id>) -> Carta {
        match file.and_then(|f| fs.get(f)).map(|n| (&n.kind, n.name.as_str())) {
            Some((Kind::Rich(t), _)) => Carta::from_hdoc(t),
            // Mai un foglio bianco al posto di un file che non si è capito.
            Some((Kind::Office(d), name)) => unpack(d, name.ends_with(".odt")).unwrap_or_else(|| {
                Carta::from_hdoc(say("BQuesto documento non si apre\n@Il file è intatto: non è stato toccato.", "BThis document can't be opened\n@The file is untouched."))
            }),
            _ => Carta::from_hdoc(""),
        }
    }

    pub fn new(fs: &Fs, file: Option<Id>) -> Documents {
        let mut c = Self::leggi(fs, file);
        // Cerca sta nel titolo (record 10): sotto il titolo scende solo Sostituisci.
        c.key(K_SYS | SYS_CERCA);
        let mut d = Documents { file, c, dirty: false, errore: false, at: (0, 0), sent: Default::default(), buf: Vec::new(), d: iso::Decl::default(), su: 0, area: Rect::default(), ora: 0, doppio: None, apri: None, filo: None, pixel: Vec::new(), tira: None, nome: "Senza titolo", visto: (u32::MAX, 0), installati: Vec::new() };
        d.sync();
        d
    }

    /// Dichiarazione del cuore (☰, verbi, riga in fondo), pronta prima del disegno.
    fn sync(&mut self) {
        self.c.declare(&mut self.buf);
        self.d = iso::decl(&self.buf);
    }

    fn fail(cx: &mut Ctx, body: &str) {
        cx.reqs.push(Req::Notify { app: AppKind::Documents, title: "Carta".into(), body: body.into() });
    }

    /// Nome del file senza estensione.
    fn base(&self, fs: &Fs) -> String {
        let n = self.file.filter(|&f| fs.exists(f)).map_or(crate::lang::tr(self.nome), |f| fs.node(f).name.as_str());
        String::from(n.rsplit_once('.').map_or(n, |(s, _)| s))
    }

    pub fn save(&mut self, cx: &mut Ctx) {
        let text = self.c.hdoc();
        // Un file Word/ODT aperto si salva come nuovo documento .hdoc, senza sovrascriverlo.
        let own = self.file.filter(|&f| cx.fs.exists(f) && matches!(cx.fs.node(f).kind, Kind::Rich(_)));
        let name = match own {
            Some(f) => cx.fs.node(f).name.clone(),
            None => cx.fs.free_name(cx.fs.docs, &format!("{}.hdoc", self.base(cx.fs))),
        };
        if cx.office_store.is_some_and(|write| !write(&name, text.as_bytes(), own.is_some())) {
            Self::fail(cx, if text.len() > TETTO { PIENO } else { "Salvataggio su disco non riuscito. Le modifiche restano nella finestra." });
            self.errore = true;
            return;
        }
        self.errore = false;
        let f = own.unwrap_or_else(|| {
            let docs = cx.fs.docs;
            let f = cx.fs.add(docs, &name, Kind::Rich(String::new()), 0, cx.now_min);
            self.file = Some(f);
            f
        });
        let node = cx.fs.node_mut(f);
        node.size = text.len() as u64;
        node.mtime = cx.now_min;
        node.kind = Kind::Rich(text);
        self.dirty = false;
    }

    /// Esporta come nuovo file docx o odt nella cartella Documenti.
    fn export(&mut self, cx: &mut Ctx, odt: bool) {
        if odt && self.c.t.side.tags.iter().any(|&t| (t & rich::BREAK) >= rich::SECT_NEXT) {
            Self::fail(cx, "ODT non conserva ancora le sezioni: salva in .hdoc o esporta in DOCX.");
            return;
        }
        let Some(data) = package(&self.c, odt) else {
            Self::fail(cx, "Esportazione non riuscita. Il documento originale è invariato.");
            return;
        };
        let n = cx.fs.free_name(cx.fs.docs, &format!("{}.{}", self.base(cx.fs), if odt { "odt" } else { "docx" }));
        if cx.office_store.is_some_and(|write| !write(&n, &data, false)) {
            Self::fail(cx, "Impossibile scrivere il file esportato su disco.");
            return;
        }
        let (docs, size) = (cx.fs.docs, data.len() as u64);
        cx.fs.add(docs, &n, Kind::Office(data), size, cx.now_min);
    }

    /// Il riquadro a video dell'immagine scelta (la scelta è lei sola).
    fn scelta(&self) -> Option<(usize, Rect)> {
        let (a, b) = self.c.t.sel()?;
        self.c.figure.iter().find(|f| f.1 == a && b.row == a.row && b.col == a.col + 1).map(|f| (f.0, Rect::new(self.at.0 + f.2[0], self.at.1 + f.2[1], f.2[2], f.2[3])))
    }

    fn su_figura(&self, x: i32, y: i32) -> Option<haiku_testo::Pos> {
        self.c.figure.iter().find(|f| Rect::new(self.at.0 + f.2[0], self.at.1 + f.2[1], f.2[2], f.2[3]).contains(x, y)).map(|f| f.1)
    }

    /// Le immagini sopra il testo, e la maniglia di quella scelta.
    fn immagini(&mut self, p: &mut Painter, th: &Theme, r: Rect) {
        if self.c.figure.is_empty() {
            return;
        }
        let v = self.c.view();
        let old = p.clip_to(Rect::new(r.x + v[0], r.y + v[1], v[2], v[3]));
        for f in &self.c.figure {
            let (n, q) = (f.0, Rect::new(r.x + f.2[0], r.y + f.2[1], f.2[2], f.2[3]));
            if self.pixel.len() <= n {
                self.pixel.resize(n + 1, None);
            }
            if self.pixel[n].is_none() {
                self.pixel[n] = self.c.t.side.figure.get(n).and_then(|i| crate::oggetti::Foto::new(i.jpg.clone())).map(|f| f.b);
            }
            match &self.pixel[n] {
                Some(b) => p.image(b, q, 0),
                None => p.stroke(q, 0, 1, th.text2),
            }
        }
        if let Some((_, q)) = self.scelta() {
            p.stroke(q.inset(-2), 0, 2, th.accent);
            p.fill(Rect::new(q.r() - 6, q.b() - 6, 12, 12), th.accent);
        }
        p.restore(old);
    }

    /// Il PDF nella cartella Documenti, uguale alla pagina.
    fn pdf(&mut self, cx: &mut Ctx) {
        let mut fonts: Vec<&[u8]> = crate::text::per_pdf().to_vec();
        fonts.extend(self.installati.iter().map(|f| f.as_slice()));
        let data = self.c.pdf(&fonts);
        let n = cx.fs.free_name(cx.fs.docs, &format!("{}.pdf", self.base(cx.fs)));
        if cx.office_store.is_some_and(|write| !write(&n, &data, false)) {
            Self::fail(cx, "Impossibile scrivere il file esportato su disco.");
            return;
        }
        let (docs, size) = (cx.fs.docs, data.len() as u64);
        cx.fs.add(docs, &n, Kind::Office(data), size, cx.now_min);
        cx.reqs.push(Req::Eco(format!("{n}: {}", crate::lang::tr("salvato in Documenti"))));
    }

    /// Un messaggio al cuore: vero se lo usa.
    fn send(&mut self, k: u32) -> bool {
        let r = self.c.key(k);
        self.dirty |= r == Some(true);
        if r.is_some() {
            self.sync();
        }
        r.is_some()
    }

    /// Clic (o trascinamento, che estende la selezione) nell'area.
    fn click(&mut self, x: i32, y: i32, extend: bool) {
        let (x, y) = ((x - self.at.0).clamp(0, 0xFFF) as u32, (y - self.at.1).clamp(0, 0xFFF) as u32);
        self.send(K_CLICK | if extend { K_SHIFT } else { 0 } | x << 12 | y);
    }
}

impl App for Documents {
    fn stato(&self) -> Stato {
        if self.errore { Stato::Errore } else { Stato::da(self.file.is_some(), self.dirty) }
    }
    fn kind(&self) -> AppKind {
        AppKind::Documents
    }
    fn title(&self, fs: &Fs) -> String {
        self.file.filter(|&f| fs.exists(f)).map(|f| fs.node(f).name.clone()).unwrap_or_else(|| self.nome.into())
    }
    fn size(&self) -> (i32, i32) {
        (920, 600)
    }
    fn modelli(&self) -> (&'static [&'static str], (i32, i32)) {
        (&["Vuoto", "Lettera", "Relazione", "Verbale"], (104, 136))
    }
    fn modello(&mut self, k: usize, ora: u32) {
        let (d, m, y, ..) = date_of(ora);
        let oggi = format!("{d} {} {y}", crate::fs::lower(crate::lang::tr(MONTHS_LONG[m as usize % 12])));
        self.c = Carta::from_hdoc(&modelli()[k - 1].replace("{}", &oggi));
        self.c.key(K_SYS | SYS_CERCA);
        self.nome = self.modelli().0[k];
        self.sync();
    }
    /// Ogni riga di testo è un tratto lungo quanto le sue parole, col colore delle sue lettere.
    fn in_piccolo(&self, p: &mut Painter, r: Rect, th: &Theme) {
        let (s, q) = (&self.c.t.side, r.inset(12));
        let mut y = q.y;
        for ((l, &t), k) in self.c.t.lines.iter().zip(&s.tags).zip(&s.runs) {
            let titolo = (t & rich::HEAD) as i32;
            // Punti per lettera, spessore e passo.
            let (a, h, passo) = match titolo { 1 => (9, 4, 9), 2 => (6, 3, 7), 3 => (5, 3, 6), _ => (4, 2, 5) };
            let c = k.first().and_then(|&k| s.tinta(k)).map(|c| ui::leggibile(0xFF << 24 | c, th));
            let c = c.unwrap_or(if titolo > 0 { th.text } else { mix(th.window, th.text, 110) });
            let mut n = l.chars().count() as i32 * a / 3;
            loop {
                if y + h > q.b() {
                    return;
                }
                let w = n.min(q.w);
                let x = match t >> 2 & 3 { 1 => q.cx() - w / 2, 2 => q.r() - w, _ => q.x };
                p.fill(Rect::new(x, y, w, h), c);
                y += passo;
                n -= q.w;
                if n <= 0 {
                    break;
                }
            }
        }
    }
    fn typing(&self) -> bool {
        true
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        let mut fresh = self.sent.di(p, &th, r, &self.d, |k| _ = self.c.key(k));
        // Larghezze delle lettere a 64 punti, una volta: si misurano senza disegnarle.
        if let Some(f) = p.fonts.as_ref() {
            self.c.installati(f.famiglie().iter().map(|f| f.nome.as_str()));
            self.installati = f.famiglie().iter().map(|f| f.sfnt.clone()).collect();
        }
        while let Some(i) = self.c.need() {
            let face = [Face::Ui, Face::Title, Face::Mono].get(i as usize).copied().unwrap_or_else(|| Face::File(i - 3));
            let w: Vec<u16> = (0..SLOTS).map(|s| p.fonts.as_mut().map_or(2048, |f| f.adv64(face, slot_char(s), 64, Weight::Regular)) as u16).collect();
            self.c.give(i, &w);
            fresh = true;
        }
        // Un grafico chiesto dal menu è un'immagine che ricorda i suoi dati: si ridisegna con loro.
        if let Some((tipo, dati)) = self.c.chiedi_grafico() {
            if let Some(mut i) = grafico(p, tipo as u8, &dati, 480) {
                i.grafico = Some((tipo as u8, dati));
                self.dirty |= self.c.inserisci_figura(i);
                self.sync();
                fresh = true;
            }
        }
        // Mentre si scrive nella tabella aspetta: si guarda di nuovo quando il cursore si muove.
        if self.visto != (self.c.t.ver, self.c.t.cur.row) {
            self.visto = (self.c.t.ver, self.c.t.cur.row);
            for (n, tipo, dati) in self.c.grafici_da_rifare() {
                if let Some(i) = grafico(p, tipo, &dati, 0) {
                    self.c.rifai_grafico(n, i);
                    if let Some(px) = self.pixel.get_mut(n) {
                        *px = None;
                    }
                    self.dirty = true;
                }
            }
        }
        (self.at, self.area) = ((r.x, r.y), r);
        (self.c.ora, self.c.quando) = (cx.now_min, super::commenti::quanto_fa);
        if self.c.chi != cx.user.0 {
            self.c.chi = cx.user.0.into();
        }
        self.c.paint(&mut self.buf);
        let old = p.clip_to(r);
        self.sent.disegna(p, &th, r, &self.buf, Some(cx.icons));
        p.restore(old);
        self.immagini(p, &th, r);
        if fresh {
            self.sync();
        }
    }
    fn riga(&self, _p: &mut Painter, _th: &Theme) -> Option<[i32; 5]> {
        self.d.riga
    }
    fn draw_riga(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        if let Some(v) = self.d.riga {
            self.c.paint(&mut self.buf);
            iso::paint_riga(p, cx.th, r, self.sent.0, v, &self.buf[self.c.strumenti..]);
        }
    }
    fn riga_su(&mut self, su: bool, dx: i32) {
        let k = (su as u32) << 12 | dx.clamp(0, 0xFFF) as u32;
        if k != self.su {
            self.su = k;
            self.send(K_SYS | SYS_RIGA | k);
        }
    }
    fn dorme(&mut self, si: bool) {
        self.send(K_SYS | SYS_DORME | si as u32);
    }
    fn riprendi(&mut self, fs: &Fs, f: Id) {
        self.file = Some(f);
        self.c.riprendi(Self::leggi(fs, Some(f)));
        self.sync();
    }
    fn status(&self) -> Option<&str> {
        Some(&self.d.status)
    }
    fn head(&self) -> Vec<MenuItem> {
        self.d.head.clone()
    }
    fn scelti(&self) -> Option<crate::app::Scelti> {
        // Con un'immagine scelta gli strumenti delle lettere non servono.
        self.d.accanto(self.at, self.area, self.c.accanto().filter(|_| self.scelta().is_none()), &[(44, None), (45, None), (46, None), (haiku_carta::COLORE, Some(Sym::Tinta)), (0, None), (note::COMMENTA, Some(Sym::Bubble)), (51, Some(Sym::List)), (4, Some(Sym::Copy))])
    }
    fn chiede(&mut self) -> Option<Chiede> {
        if let Some(f) = self.apri.take() {
            return Some(Chiede::Apri(f));
        }
        if let Some((x, y)) = self.c.puntini.take() {
            return Some(Chiede::Menu(self.c.altri.iter().map(|&id| self.d.voce(id, None)).collect(), self.at.0 + x, self.at.1 + y));
        }
        let [x, y, w, h] = self.c.colora.take()?;
        Some(Chiede::Colore(Colore { sotto: Rect::new(self.at.0 + x, self.at.1 + y, w, h), ora: self.c.colore(), usati: self.c.colori(), niente: Some("Colore del testo"), id: 0 }))
    }
    fn colore(&mut self, _cx: &mut Ctx, _id: u16, c: Option<u32>) {
        let v = self.c.t.ver;
        self.c.dai_colore(c);
        self.dirty |= self.c.t.ver != v;
        self.sync();
    }
    fn sbaglio(&self) -> Option<Sbaglio> {
        let (r, n) = self.c.t.sbaglio.as_ref()?;
        Some(iso::sbaglio(self.at, *r, n.frase, &n.giusto))
    }
    fn hover(&mut self, x: i32, y: i32) -> Cursor {
        if self.su_figura(x, y).is_some() || self.c.sulla_nota(x - self.at.0, y - self.at.1) { Cursor::Arrow } else { Cursor::Text }
    }
    /// La linea di un commento esce e rientra.
    fn tick(&mut self, cx: &mut Ctx) -> bool {
        // L'immagine scelta nella finestra di File.
        if self.filo.as_ref().is_some_and(|f| f.borrow().scelto.is_some() || Rc::strong_count(f) == 1) {
            let scelto = self.filo.take().and_then(|f| f.borrow_mut().scelto.take());
            if let Some(Scelto::File(v)) = scelto {
                for id in v {
                    match crate::importa::file_of(cx.fs, id, prisma::image::Format::Jpeg).and_then(|f| figure::immagine(&f, 0)) {
                        // Un'immagine che non ci starebbe non entra: se no il documento non si salva più.
                        Some(i) if self.c.hdoc().len() + i.jpg.len() * 4 / 3 + 64 > TETTO => Self::fail(cx, PIENO),
                        Some(i) => self.dirty |= self.c.inserisci_figura(i),
                        None => Self::fail(cx, "L'immagine non si legge."),
                    }
                }
                self.sync();
                return true;
            }
        }
        let ms = cx.now_ms.wrapping_sub(core::mem::replace(&mut self.ora, cx.now_ms)).min(50);
        self.c.anima(ms, cx.cfg.anim_ms)
    }
    /// Due clic scelgono la parola, tre il paragrafo.
    fn down(&mut self, _cx: &mut Ctx, x: i32, y: i32, c: u8, m: Mods) {
        self.tira = self.scelta().filter(|s| (x - s.1.r()).abs() < 12 && (y - s.1.b()).abs() < 12).map(|s| s.0);
        if self.tira.is_some() {
            return;
        }
        self.click(x, y, m.shift);
        self.doppio = None;
        if let Some(pos) = self.su_figura(x, y) {
            self.c.scegli_figura(pos);
            self.doppio = Some((x, y));
            self.sync();
            return;
        }
        if c > 1 && !m.shift && self.c.scegli(c > 2) {
            self.doppio = Some((x, y));
            self.sync();
        }
    }
    fn drag(&mut self, _cx: &mut Ctx, x: i32, y: i32) {
        if let Some(n) = self.tira {
            if let Some((_, q)) = self.scelta() {
                self.c.allarga(n, x - q.x);
                self.dirty = true;
                self.sync();
            }
        } else if self.doppio.is_none_or(|d| (x - d.0).abs() > 4 || (y - d.1).abs() > 4) {
            self.doppio = None;
            self.click(x, y, true);
        }
    }
    fn wheel(&mut self, _cx: &mut Ctx, x: i32, _y: i32, d: i32) {
        self.send(iso::rotella(x - self.at.0, d));
    }
    fn lati(&self) -> [Option<(u16, bool)>; 3] {
        self.d.lati
    }
    /// Ctrl+tasto e tasti F prima del sistema (come Writer); Ctrl+N, W, Q e S restano al sistema.
    fn claims(&self, k: Key, m: Mods) -> bool {
        m.ctrl && !m.sup && !m.alt && !matches!(k, Key::Char('n' | 'w' | 'q' | 's')) || matches!(k, Key::F(_))
    }
    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        // Appunti condivisi con le altre app (docs/analisi-ui-ux.md): dentro e fuori dal cuore.
        self.c.t.clip_in(cx.clip);
        let f = self.d.fuoco();
        let r = self.sent.3.tasto(&self.d, k, m).is_some_and(|v| v.into_iter().fold(true, |_, c| self.send(c)));
        if self.c.t.clip != *cx.clip {
            *cx.clip = self.c.t.clip.clone();
        }
        self.d.segui(f, cx.reqs);
        r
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
    fn cerca_ferma(&self) -> bool {
        self.d.ferma
    }
    fn cerca_su(&mut self, su: bool) {
        self.send(K_SYS | SYS_CERCA | su as u32);
    }
    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        let mut m = vec![(
            "Archivio",
            vec![
                MenuItem::new("Nuovo foglio", "Ctrl N", 800).sym(Sym::Plus),
                MenuItem::new("Esporta come PDF", "", 810),
                MenuItem::new("Esporta come Word (.docx)", "", 808),
                MenuItem::new("Esporta come OpenDocument (.odt)", "", 809),
            ],
        )];
        m.extend(self.d.menus.iter().cloned());
        m
    }
    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        match id {
            800 => cx.reqs.push(Req::Launch(AppKind::Documents)),
            808 | 809 => self.export(cx, id == 809),
            810 => self.pdf(cx),
            _ => {
                if let Some(id) = id.checked_sub(iso::APP_IDS) {
                    let f = self.d.fuoco();
                    self.c.t.clip_in(cx.clip);
                    self.send(K_MENU | id as u32);
                    *cx.clip = self.c.t.clip.clone();
                    if core::mem::take(&mut self.c.chiedi_figura) {
                        let exts = [".jpg", ".jpeg", ".png", ".gif", ".bmp", ".webp", ".heic", ".avif"];
                        let q = Pick { save: false, many: true, folder: false, any: false, title: say("Inserisci un'immagine", "Insert an image").into(), dir: String::new(), name: String::new(), ext: String::new(), kinds: vec![(say("Immagini", "Images").into(), exts.iter().map(|e| String::from(*e)).collect())], kind: 0 };
                        let (f, filo) = Files::scegli(AppKind::Documents, q, cx.fs.pictures, cx.fs);
                        (self.apri, self.filo) = (Some(Box::new(f)), Some(filo));
                    }
                    if let Some(u) = self.c.apri_link.take() {
                        cx.reqs.push(Req::To(AppKind::Browser, rimandi::indirizzo(&u)));
                    }
                    self.d.segui(f, cx.reqs);
                }
            }
        }
    }
    fn autosave(&mut self, cx: &mut Ctx) -> Option<Id> {
        if self.dirty {
            self.save(cx);
        }
        self.file.filter(|&f| cx.fs.exists(f))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use haiku_carta::rich::{PAGE, RUN_B, RUN_I, SECT_NEXT};

    #[test]
    fn interruzioni_via_scrivania_salva_e_riapri() {
        use crate::Desk;
        let ctrl = Mods { ctrl: true, ..Mods::NONE };
        let mut d = Desk::new(1080, 800, 256);
        let id = d.open(AppKind::Documents, None);
        d.settle();
        for ch in "Capitolo ès".chars() {
            d.key(Key::Char(ch), Mods::NONE);
        }
        d.key(Key::Left, Mods::NONE); // divide accanto a una lettera UTF-8
        d.key(Key::Enter, ctrl);
        d.key(Key::End, Mods::NONE);
        d.key(Key::Enter, Mods { shift: true, ..ctrl });
        for ch in "Appendice".chars() {
            d.key(Key::Char(ch), Mods::NONE);
        }
        d.key(Key::Char('s'), ctrl);

        let file = d.fs.lookup(d.fs.docs, "Senza titolo.hdoc").unwrap();
        let a = Documents::new(&d.fs, Some(file));
        assert_eq!(a.c.t.lines, ["Capitolo è", "s", "Appendice"]);
        assert_eq!(a.c.t.side.tags, [0, PAGE, SECT_NEXT]);
        let w = d.w as usize;
        let mut frame = vec![0u32; w * d.h as usize];
        d.frame(&mut frame, w);
        assert!(d.app_of(id).is_some());
        // Il primo Backspace toglie l'interruzione, non fonde i paragrafi.
        d.key(Key::Home, Mods::NONE);
        d.key(Key::Backspace, Mods::NONE);
        d.key(Key::Char('s'), ctrl);
        let a = Documents::new(&d.fs, Some(file));
        assert_eq!(a.c.t.lines, ["Capitolo è", "s", "Appendice"]);
        assert_eq!(a.c.t.side.tags[2], 0);
    }

    #[test]
    fn il_grafico_segue_la_tabella() {
        let mut d = crate::Desk::new(1080, 800, 256);
        let docs = d.fs.docs;
        let f = d.fs.add(docs, "g.hdoc", Kind::Rich("@\u{F100}Mese\u{F100}Vendite\u{F100}\n@\u{F100}gen\u{F100}3\u{F100}\n@\u{F100}feb\u{F100}5\u{F100}".into()), 0, 0);
        d.open(AppKind::Documents, Some(f));
        let mut frame = vec![0u32; d.w as usize * d.h as usize];
        let w = d.w as usize;
        d.frame(&mut frame, w);
        d.key(Key::Home, Mods { ctrl: true, ..Mods::NONE });
        d.menu_action(iso::APP_IDS + 130);
        d.frame(&mut frame, w);
        d.settle();
        let jpg = |d: &mut crate::Desk| {
            d.key(Key::Char('s'), Mods::CMD);
            let Kind::Rich(t) = &d.fs.node(f).kind else { panic!() };
            Carta::from_hdoc(t).t.side.figure.first().map(|i| (i.jpg.clone(), i.grafico.clone()))
        };
        d.key(Key::Char('s'), Mods::CMD);
        let prima = jpg(&mut d).expect("grafico");
        // Il cursore è dopo il grafico: su fino all'ultima cella e si cambia il numero.
        for k in [Key::Up, Key::Up, Key::Tab, Key::End] {
            d.key(k, Mods::NONE);
        }
        d.key(Key::Char('0'), Mods::NONE);
        d.key(Key::End, Mods { ctrl: true, ..Mods::NONE });
        d.frame(&mut frame, w);
        let dopo = jpg(&mut d).unwrap();
        assert!(prima.0 != dopo.0 && prima.1 != dopo.1, "{:?} {:?}", prima.1, dopo.1);
    }

    #[test]
    fn errore_disco_non_finge_un_salvataggio() {
        let mut d = crate::Desk::new(1080, 800, 256);
        d.office_store = Some(|_, _, _| false);
        d.open(AppKind::Documents, None);
        d.settle();
        d.key(Key::Char('a'), Mods::NONE);
        d.key(Key::Char('s'), Mods::CMD);
        assert!(d.fs.lookup(d.fs.docs, "Senza titolo.hdoc").is_none());
        d.office_store = Some(|n, b, replace| n == "Senza titolo.hdoc" && b == b"@a" && !replace);
        d.key(Key::Char('s'), Mods::CMD);
        assert!(d.fs.lookup(d.fs.docs, "Senza titolo.hdoc").is_some());
    }

    #[test]
    fn esporta_e_rileggi_docx_e_odt() {
        let lines = ["Titolo", "Centro con parola forte", "Riga & <fine> corsiva"].map(String::from).to_vec();
        let mut runs: Vec<Vec<rich::Segno>> = lines.iter().map(|l| vec![0; l.chars().count()]).collect();
        runs[1][17..].fill(RUN_B);
        runs[2][14..].fill(RUN_I);
        let c = Carta::new(lines.clone(), vec![1, 1 << 2, 0], runs.clone());
        for odt in [false, true] {
            let back = unpack(&package(&c, odt).unwrap(), odt).unwrap();
            assert_eq!(back.t.lines, lines);
            assert_eq!(back.t.side.tags[..2], [1, 1 << 2]);
            assert_eq!(back.t.side.runs, runs);
        }
    }

    /// Un commento scritto dalla scrivania, salvato, portato in Word e riletto.
    #[test]
    fn i_commenti_dalla_scrivania_a_word() {
        let mut d = crate::Desk::new(1080, 800, 256);
        d.open(AppKind::Documents, None);
        d.settle();
        let scrivi = |d: &mut crate::Desk, s: &str| s.chars().for_each(|c| _ = d.key(if c == '\n' { Key::Enter } else { Key::Char(c) }, Mods::NONE));
        scrivi(&mut d, "Le bobine\nsono sei");
        d.key(Key::Char('a'), Mods { ctrl: true, ..Mods::NONE });
        d.key(Key::Char('m'), Mods { ctrl: true, alt: true, ..Mods::NONE });
        d.settle();
        // La casella è del sistema: in mezzo si corregge.
        let (w, t) = (d.w as usize, d.now);
        let mut frame = vec![0u32; w * d.h as usize];
        (1..12).for_each(|i| _ = d.tick(t + i * 40));
        scrivi(&mut d, "Set?");
        d.frame(&mut frame, w);
        d.key(Key::Left, Mods::NONE);
        scrivi(&mut d, "te");
        d.key(Key::Enter, Mods::NONE);
        d.key(Key::Char('s'), Mods { ctrl: true, ..Mods::NONE });
        let file = d.fs.lookup(d.fs.docs, "Senza titolo.hdoc").unwrap();
        let mut a = Documents::new(&d.fs, Some(file)).c;
        assert_eq!(a.t.lines, ["Le bobine", "sono sei"]);
        assert_eq!((a.t.side.note.len(), a.t.side.note[0][0].testo.as_str(), a.commenti().len()), (1, "Sette?", 1));
        a.t.side.note[0].push(note::Voce { chi: "Anna & C.".into(), quando: 400_000, testo: "Sei.\nContate.".into() });
        let b = unpack(&package(&a, false).unwrap(), false).unwrap();
        assert_eq!((&b.t.lines, &b.t.side.runs, &b.t.side.note), (&a.t.lines, &a.t.side.runs, &a.t.side.note));
        let o = unpack(&package(&a, true).unwrap(), true).unwrap();
        assert_eq!((&o.t.lines, &o.t.side.runs, &o.t.side.note), (&a.t.lines, &a.t.side.runs, &a.t.side.note));
    }
}
