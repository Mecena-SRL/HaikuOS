//! I commenti a margine nei file: Excel (una nota per cella), PowerPoint, Writer. Il resto del pacchetto lo scrive
//! `haiku-office`; qui si aggiungono le parti loro, e si rileggono. Word sta in `documents.rs`.
use alloc::{borrow::Cow, collections::BTreeMap, format, string::String, vec, vec::Vec};
pub use haiku_carta::note::Voce;
use haiku_griglia::formula::cell_name;
use haiku_office::{slides::{slide_files, MAX_SLIDES}, zip};

/// I commenti di un foglio: riga e colonna.
pub type Celle = BTreeMap<(usize, usize), Vec<Voce>>;

/// Un commento sulle lettere `a..b` (byte) di un campo della diapositiva: 0 il titolo, 1 il testo.
#[derive(Clone, Debug, PartialEq)]
pub struct Tratto {
    pub campo: u8,
    pub a: usize,
    pub b: usize,
    pub voci: Vec<Voce>,
}

const TESTA: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>";
const RELAZIONI: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PPT: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
/// Dove, nel `.pptx`, sta scritto a quali parole è un commento: gli altri programmi sanno solo il punto.
const DOVE: &str = "{5E1C9A52-7B0D-4C7A-9C36-48414B494F53}";

/// Dove finisce il titolo di una diapositiva, in 576esimi di pollice.
const TITOLO: usize = 1037;

/// I minuti della scrivania come li vogliono i file: «2026-12-28T01:48:00».
pub fn data(q: u32) -> String {
    let (d, m, y, h, mi) = crate::fs::date_of(q);
    format!("{y:04}-{:02}-{d:02}T{h:02}:{mi:02}:00", m + 1)
}

/// Il contrario di `data`; 0 se non si capisce o viene prima del 2026.
pub fn quando(s: &str) -> u32 {
    let n: Vec<u32> = s.split(|c: char| !c.is_ascii_digit()).filter_map(|x| x.parse().ok()).collect();
    match n[..] {
        [y, m, d, h, mi, ..] if (2026..3000).contains(&y) => crate::fs::mins_of(d.min(31), m.saturating_sub(1), y, h.min(23), mi.min(59)),
        _ => 0,
    }
}

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            c if c.is_control() && c != '\n' && c != '\t' => {}
            c => o.push(c),
        }
    }
    o
}

fn unesc(s: &str) -> String {
    let (mut o, mut r) = (String::with_capacity(s.len()), s);
    while let Some((a, b)) = r.split_once('&') {
        o.push_str(a);
        let (e, dopo) = b.split_once(';').unwrap_or((b, ""));
        let n = e.strip_prefix("#x").map(|h| u32::from_str_radix(h, 16)).or_else(|| e.strip_prefix('#').map(str::parse));
        o.push(match e {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            _ => n.and_then(Result::ok).and_then(char::from_u32).unwrap_or('?'),
        });
        r = dopo;
    }
    o + r
}

/// Ogni tag di `x`: nome, se chiude, gli attributi e il testo che viene dopo.
fn tag(x: &str) -> impl Iterator<Item = (&str, bool, &str, &str)> {
    x.split('<').skip(1).filter_map(|p| {
        let (t, dopo) = p.split_once('>')?;
        let (chiude, t) = t.strip_prefix('/').map_or((false, t), |t| (true, t));
        let (nome, attr) = t.trim_end_matches('/').split_once(char::is_whitespace).unwrap_or((t.trim_end_matches('/'), ""));
        Some((nome, chiude, attr, dopo))
    })
}

fn attr<'a>(a: &'a str, nome: &str) -> Option<&'a str> {
    let (i, _) = a.match_indices(nome).find(|&(i, _)| (i == 0 || a.as_bytes()[i - 1].is_ascii_whitespace()) && a[i + nome.len()..].starts_with("=\""))?;
    a[i + nome.len() + 2..].split('"').next()
}

/// Un pacchetto da leggere, col suo posto di lavoro.
struct Pacco<'a>(&'a [u8], Vec<u8>);

impl Pacco<'_> {
    fn parte(&mut self, nome: &str) -> Option<String> {
        self.1.resize(256 * 1024, 0);
        let n = zip::extract(self.0, nome.as_bytes(), &mut self.1).ok()?;
        core::str::from_utf8(&self.1[..n]).ok().map(String::from)
    }
    /// La parte che `di` (`cartella/nome.xml`) chiama con una relazione che finisce per `tipo`.
    fn legata(&mut self, di: &str, tipo: &str) -> Option<String> {
        let (dir, nome) = di.rsplit_once('/')?;
        let rel = self.parte(&format!("{dir}/_rels/{nome}.rels"))?;
        let t = tag(&rel).find(|t| t.0 == "Relationship" && attr(t.2, "Type").is_some_and(|t| t.ends_with(tipo)))?;
        let t = attr(t.2, "Target")?;
        let su = dir.rsplit_once('/').map_or("", |d| d.0);
        self.parte(&t.strip_prefix('/').map(String::from).unwrap_or_else(|| t.strip_prefix("../").map_or_else(|| format!("{dir}/{t}"), |t| format!("{su}/{t}"))))
    }
}

/// Riscrive il pacchetto `pkg`, senza compressione come lo fa `haiku-office`, con le parti `nuove` e con dentro alle
/// sue (nome, prima di che cosa) quel che serve.
fn metti(pkg: &[u8], nuove: &[(String, String)], dentro: &[(&str, &str, String)]) -> Option<Vec<u8>> {
    let mut parti: Vec<(&[u8], Cow<[u8]>)> = Vec::new();
    zip::voci(pkg, |v| {
        parti.push((v.nome, v.dati.into()));
        v.metodo != 0
    })?;
    for (nome, prima, che) in dentro {
        let p = parti.iter_mut().find(|p| p.0 == nome.as_bytes())?;
        let i = core::str::from_utf8(&p.1).ok()?.rfind(prima)?;
        p.1.to_mut().splice(i..i, che.bytes());
    }
    let tutte: Vec<(&[u8], &[u8])> = parti.iter().map(|p| (p.0, &p.1[..])).chain(nuove.iter().map(|n| (n.0.as_bytes(), n.1.as_bytes()))).collect();
    let mut out = vec![0; 22 + tutte.iter().map(|p| 76 + 2 * p.0.len() + p.1.len()).sum::<usize>()];
    let n = zip::write(&tutte, &mut out).ok()?;
    out.truncate(n);
    Some(out)
}

/// Il numero di chi scrive: chi non c'è si aggiunge.
fn autore<'a>(v: &mut Vec<&'a str>, chi: &'a str) -> usize {
    v.iter().position(|a| *a == chi).unwrap_or_else(|| {
        v.push(chi);
        v.len() - 1
    })
}

/// Il foglio `pkg` coi suoi commenti: una nota per cella, che dice in grassetto chi e quando, e sotto che cosa.
pub fn in_xlsx(pkg: Vec<u8>, foglio: usize, note: &Celle) -> Option<Vec<u8>> {
    if note.is_empty() {
        return Some(pkg);
    }
    let (mut chi, mut com, mut vml) = (Vec::new(), String::new(), String::new());
    for (i, ((r, c), voci)) in note.iter().enumerate() {
        com += &format!("<comment ref=\"{}\" authorId=\"{}\"><text>", cell_name(*r as u32, *c as u16), autore(&mut chi, &voci.first()?.chi));
        for (j, v) in voci.iter().enumerate() {
            let ora = if v.quando > 0 { format!(", {}", &data(v.quando).replace('T', " ")[..16]) } else { String::new() };
            com += &format!("<r><rPr><b/><sz val=\"9\"/><rFont val=\"Tahoma\"/></rPr><t xml:space=\"preserve\">{}{}{ora}:</t></r><r><rPr><sz val=\"9\"/><rFont val=\"Tahoma\"/></rPr><t xml:space=\"preserve\">\n{}</t></r>", if j > 0 { "\n" } else { "" }, esc(&v.chi), esc(&v.testo));
        }
        com += "</text></comment>";
        // Excel apre una nota solo se ne trova anche il riquadro.
        vml += &format!("<v:shape id=\"_x0000_s{}\" type=\"#_x0000_t202\" style=\"position:absolute;margin-left:59.25pt;margin-top:1.5pt;width:150pt;height:{}pt;z-index:{};visibility:hidden\" fillcolor=\"#ffffe1\" o:insetmode=\"auto\"><v:fill color2=\"#ffffe1\"/><v:shadow color=\"black\" obscured=\"t\"/><v:path o:connecttype=\"none\"/><v:textbox style=\"mso-direction-alt:auto\"><div style=\"text-align:left\"/></v:textbox><x:ClientData ObjectType=\"Note\"><x:MoveWithCells/><x:SizeWithCells/><x:AutoFill>False</x:AutoFill><x:Row>{r}</x:Row><x:Column>{c}</x:Column></x:ClientData></v:shape>", 1025 + i, 30 + 30 * voci.len().min(8), i + 1);
    }
    let autori: String = chi.iter().map(|a| format!("<author>{}</author>", esc(a))).collect();
    let mut nuove = vec![
        (format!("xl/comments{foglio}.xml"), format!("{TESTA}<comments xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><authors>{autori}</authors><commentList>{com}</commentList></comments>")),
        (format!("xl/drawings/vmlDrawing{foglio}.vml"), format!("<xml xmlns:v=\"urn:schemas-microsoft-com:vml\" xmlns:o=\"urn:schemas-microsoft-com:office:office\" xmlns:x=\"urn:schemas-microsoft-com:office:excel\"><v:shapetype id=\"_x0000_t202\" coordsize=\"21600,21600\" o:spt=\"202\" path=\"m,l,21600r21600,l21600,xe\"><v:stroke joinstyle=\"miter\"/><v:path gradientshapeok=\"t\" o:connecttype=\"rect\"/></v:shapetype>{vml}</xml>")),
    ];
    let mut dentro = vec![
        ("[Content_Types].xml", "</Types>", format!("<Override PartName=\"/xl/comments{foglio}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.comments+xml\"/>")),
    ];
    // Il tipo dei riquadri si dichiara una volta per tutti i fogli.
    let vml = "<Default Extension=\"vml\"";
    if !pkg.windows(vml.len()).any(|w| w == vml.as_bytes()) {
        dentro.push(("[Content_Types].xml", "<Override", format!("{vml} ContentType=\"application/vnd.openxmlformats-officedocument.vmlDrawing\"/>")));
    }
    let sheet = format!("xl/worksheets/sheet{foglio}.xml");
    dentro.push((&sheet, "</worksheet>", format!("<legacyDrawing xmlns:r=\"{RELAZIONI}\" r:id=\"rIdV\"/>")));
    // Il foglio può avere già dei legami (un grafico): i nostri si aggiungono.
    let rels = format!("xl/worksheets/_rels/sheet{foglio}.xml.rels");
    let legami = format!("<Relationship Id=\"rIdV\" Type=\"{RELAZIONI}/vmlDrawing\" Target=\"../drawings/vmlDrawing{foglio}.vml\"/><Relationship Id=\"rIdC\" Type=\"{RELAZIONI}/comments\" Target=\"../comments{foglio}.xml\"/>");
    if pkg.windows(rels.len()).any(|w| w == rels.as_bytes()) {
        dentro.push((&rels, "</Relationships>", legami));
    } else {
        nuove.push((rels.clone(), format!("{TESTA}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{legami}</Relationships>")));
    }
    metti(&pkg, &nuove, &dentro)
}

/// «B3» → (2, 1).
fn cella(s: &str) -> Option<(usize, usize)> {
    match haiku_griglia::formula::lex(s)?.first()?.0 {
        haiku_griglia::formula::Tok::Ref(ref r) => Some((r.a.row? as usize, r.a.col? as usize)),
        _ => None,
    }
}

/// Le frasi di una nota: prima di ognuna una riga dice chi, e quando. È in grassetto (qui `\u{1}`), ma LibreOffice lo
/// toglie: allora la si riconosce dalla data, o dal nome di chi ha scritto la nota.
fn frasi(t: &str, autore: &str) -> Vec<Voce> {
    let mut v: Vec<Voce> = Vec::new();
    for r in t.trim().split('\n') {
        let (grasso, r) = r.strip_prefix('\u{1}').map_or((false, r), |r| (true, r));
        let capo = r.trim_end().strip_suffix(':').map(|c| match c.rsplit_once(", ").map(|(n, d)| (n, if d.len() == 16 { quando(d) } else { 0 })) {
            Some((n, q)) if q > 0 => (n, q),
            _ => (c, 0),
        });
        match capo.filter(|c| grasso || c.1 > 0 || v.is_empty() && c.0 == autore) {
            Some((chi, quando)) => v.push(Voce { chi: chi.into(), quando, testo: String::new() }),
            None => {
                if v.is_empty() {
                    v.push(Voce { chi: autore.into(), ..Voce::default() });
                }
                let testo = &mut v.last_mut().unwrap().testo;
                *testo += r;
                testo.push('\n');
            }
        }
    }
    v.iter_mut().for_each(|v| v.testo = v.testo.trim().into());
    v.retain(|v| !v.testo.is_empty());
    v
}

/// I commenti di un foglio (dal primo, 1): le note, e le conversazioni di Excel 365 (che nelle note mette solo un avviso).
pub fn da_xlsx(z: &[u8], foglio: usize) -> Celle {
    let nome = format!("xl/worksheets/sheet{foglio}.xml");
    let nome = nome.as_str();
    let (mut p, mut v) = (Pacco(z, Vec::new()), Celle::new());
    if let Some(x) = p.legata(nome, "/threadedComment") {
        let persone = p.parte("xl/persons/person.xml").unwrap_or_default();
        let (mut dove, mut chi, mut ora) = (None, String::new(), 0);
        for (nome, chiude, a, testo) in tag(&x).filter(|t| !t.1) {
            match nome {
                "threadedComment" => {
                    dove = attr(a, "ref").and_then(cella);
                    ora = quando(attr(a, "dT").unwrap_or(""));
                    let id = attr(a, "personId").unwrap_or("");
                    chi = tag(&persone).find(|t| t.0 == "person" && attr(t.2, "id") == Some(id)).and_then(|t| attr(t.2, "displayName")).map_or(String::new(), unesc);
                }
                "text" if !chiude => if let Some(k) = dove {
                    v.entry(k).or_default().push(Voce { chi: chi.clone(), quando: ora, testo: unesc(testo) });
                },
                _ => {}
            }
        }
    }
    let Some(x) = p.legata(nome, "/comments") else { return v };
    let autori: Vec<String> = tag(&x).filter(|t| t.0 == "author" && !t.1).map(|t| unesc(t.3)).collect();
    let (mut dove, mut chi, mut grasso, mut t) = (None, "", false, String::new());
    for (nome, chiude, a, testo) in tag(&x) {
        match nome {
            "comment" if !chiude => {
                dove = attr(a, "ref").and_then(cella).filter(|k| !v.contains_key(k));
                chi = attr(a, "authorId").and_then(|k| autori.get(k.parse::<usize>().ok()?)).map_or("", |a| a);
                t.clear();
            }
            "comment" => if let Some(k) = dove {
                v.insert(k, frasi(&t, chi));
            },
            "r" => grasso = false,
            "b" => grasso = attr(a, "val") != Some("0"),
            "t" if !chiude => {
                let testo = unesc(testo);
                if grasso && testo.trim().ends_with(':') {
                    t += "\n\u{1}";
                    t += testo.trim();
                } else {
                    t += &testo;
                }
            }
            _ => {}
        }
    }
    v.retain(|_, voci| !voci.is_empty());
    v
}

/// La presentazione `pkg` coi commenti di ogni diapositiva.
pub fn in_pptx<'a>(pkg: Vec<u8>, note: impl Iterator<Item = &'a [Tratto]>) -> Option<Vec<u8>> {
    let (mut chi, mut quanti, mut nuove, mut tipi, mut dentro) = (Vec::new(), Vec::new(), Vec::new(), String::new(), Vec::new());
    for (i, tratti) in note.enumerate().filter(|n| !n.1.is_empty()) {
        let mut x = format!("{TESTA}<p:cmLst xmlns:p=\"{PPT}\">");
        for (k, t) in tratti.iter().enumerate() {
            // La prima frase, a cui le altre rispondono.
            let mut prima = None;
            for v in &t.voci {
                let a = autore(&mut chi, &v.chi);
                quanti.resize(chi.len(), 0);
                quanti[a] += 1;
                let risponde = prima.map_or(String::new(), |(a, n)| format!("<p:ext uri=\"{{C676402C-5697-4E1C-873F-D02D1690AC5C}}\"><p15:threadingInfo xmlns:p15=\"http://schemas.microsoft.com/office/powerpoint/2012/main\" timeZoneBias=\"0\"><p15:parentCm authorId=\"{a}\" idx=\"{n}\"/></p15:threadingInfo></p:ext>"));
                prima.get_or_insert((a, quanti[a]));
                x += &format!("<p:cm authorId=\"{a}\" dt=\"{}.000\" idx=\"{}\"><p:pos x=\"{}\" y=\"{}\"/><p:text>{}</p:text><p:extLst><p:ext uri=\"{DOVE}\"><h:dove xmlns:h=\"urn:haikuos:commento\" campo=\"{}\" da=\"{}\" a=\"{}\"/></p:ext>{risponde}</p:extLst></p:cm>", data(v.quando), quanti[a], 384 + 60 * k, if t.campo == 0 { 260 } else { 1250 }, esc(&v.testo), t.campo, t.a, t.b);
            }
        }
        let n = i + 1;
        nuove.push((format!("ppt/comments/comment{n}.xml"), x + "</p:cmLst>"));
        tipi += &format!("<Override PartName=\"/ppt/comments/comment{n}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.comments+xml\"/>");
        dentro.push((format!("ppt/slides/_rels/slide{n}.xml.rels"), format!("<Relationship Id=\"rId9\" Type=\"{RELAZIONI}/comments\" Target=\"../comments/comment{n}.xml\"/>")));
    }
    if nuove.is_empty() {
        return Some(pkg);
    }
    let autori: String = chi.iter().zip(&quanti).enumerate().map(|(i, (a, n))| format!("<p:cmAuthor id=\"{i}\" name=\"{}\" initials=\"{}\" lastIdx=\"{n}\" clrIdx=\"{i}\"/>", esc(a), esc(&a.chars().take(1).collect::<String>()))).collect();
    nuove.push(("ppt/commentAuthors.xml".into(), format!("{TESTA}<p:cmAuthorLst xmlns:p=\"{PPT}\">{autori}</p:cmAuthorLst>")));
    tipi += "<Override PartName=\"/ppt/commentAuthors.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.commentAuthors+xml\"/>";
    dentro.push(("ppt/_rels/presentation.xml.rels".into(), format!("<Relationship Id=\"rId9\" Type=\"{RELAZIONI}/commentAuthors\" Target=\"commentAuthors.xml\"/>")));
    let mut dove: Vec<(&str, &str, String)> = dentro.iter().map(|(n, c)| (n.as_str(), "</Relationships>", c.clone())).collect();
    dove.push(("[Content_Types].xml", "</Types>", tipi));
    metti(&pkg, &nuove, &dove)
}

/// I commenti di ogni diapositiva, nell'ordine in cui si vedono. Di quelli d'altri si sa solo il punto: prendono il
/// campo intero (`b` è più in là della fine).
pub fn da_pptx(z: &[u8]) -> Vec<Vec<Tratto>> {
    let mut p = Pacco(z, Vec::new());
    let Some(autori) = p.parte("ppt/commentAuthors.xml") else { return Vec::new() };
    let nome = |id: Option<&str>| tag(&autori).find(|t| t.0 == "p:cmAuthor" && attr(t.2, "id") == id).and_then(|t| attr(t.2, "name")).map_or(String::new(), unesc);
    let mut quali = [0; MAX_SLIDES];
    p.1.resize(256 * 1024, 0);
    let n = slide_files(z, &mut p.1, &mut quali).unwrap_or(0);
    quali[..n].iter().map(|k| {
        let mut v: Vec<Tratto> = Vec::new();
        let Some(x) = p.legata(&format!("ppt/slides/slide{k}.xml"), "/comments") else { return v };
        let (mut voce, mut dove) = (Voce::default(), (0, 0, usize::MAX));
        for (n, chiude, a, testo) in tag(&x) {
            let num = |k| attr(a, k).and_then(|n| n.parse::<usize>().ok()).unwrap_or(0);
            match n {
                "p:cm" if !chiude => (voce, dove) = (Voce { chi: nome(attr(a, "authorId")), quando: quando(attr(a, "dt").unwrap_or("")), testo: String::new() }, (0, 0, usize::MAX)),
                "p:pos" => dove.0 = (num("y") > TITOLO) as u8,
                "p:text" if !chiude => voce.testo = unesc(testo),
                "h:dove" => dove = (num("campo").min(1) as u8, num("da"), num("a")),
                "p:cm" => {
                    let voce = core::mem::take(&mut voce);
                    match v.iter_mut().find(|t| (t.campo, t.a, t.b) == dove) {
                        Some(t) => t.voci.push(voce),
                        None => v.push(Tratto { campo: dove.0, a: dove.1, b: dove.2, voci: vec![voce] }),
                    }
                }
                _ => {}
            }
        }
        v
    }).collect()
}

/// Per ogni commento di Carta, che cosa lo apre e che cosa lo chiude in un `.odt`.
pub fn in_odt(note: &[Vec<Voce>]) -> Vec<(String, String)> {
    let una = |k: usize, j: usize, v: &Voce| {
        let testo: String = v.testo.split('\n').map(|r| format!("<text:p>{}</text:p>", esc(r))).collect();
        format!("<office:annotation office:name=\"c{k}.{j}\"><dc:creator>{}</dc:creator><dc:date>{}</dc:date>{testo}</office:annotation>", esc(&v.chi), data(v.quando))
    };
    note.iter().enumerate().map(|(k, voci)| (voci.iter().enumerate().map(|(j, v)| una(k, j, v)).collect(), (0..voci.len()).map(|j| format!("<office:annotation-end office:name=\"c{k}.{j}\"/>")).collect())).collect()
}

/// Le frasi lette da un `.odt` (nome, da dove, fin dove se è un tratto) sul testo `t`: di ogni byte quale commento, da
/// 1, e le frasi di ognuno. Una frase nello stesso punto di un'altra le risponde; una su niente prende la parola lì.
pub fn da_odt(t: &[u8], mut frasi: Vec<(Vec<u8>, usize, Option<usize>, Voce)>) -> (Vec<u8>, Vec<Vec<Voce>>) {
    // LibreOffice scrive prima le risposte; i nomi dicono in che ordine sono nate.
    frasi.sort_by(|x, y| (x.1, x.0.len(), &x.0, x.3.quando).cmp(&(y.1, y.0.len(), &y.0, y.3.quando)));
    let (mut di, mut note, mut dove) = (vec![0u8; t.len()], Vec::<Vec<Voce>>::new(), Vec::new());
    for (_, a, b, voce) in frasi {
        if let Some(k) = dove.iter().position(|&d: &(usize, Option<usize>)| d.0 == a && (b.is_none() || d.1 == b)) {
            note[k].push(voce);
            continue;
        }
        let bianco = |c: &u8| c.is_ascii_whitespace();
        let (x, y) = match b.filter(|&b| b > a) {
            Some(b) => (a, b),
            None => (t[..a].iter().rposition(bianco).map_or(0, |i| i + 1), t[a..].iter().position(bianco).map_or(t.len(), |i| a + i)),
        };
        let liberi: Vec<usize> = (x..y.min(t.len())).filter(|&i| di[i] == 0).collect();
        match (liberi.is_empty(), di.get(x).copied().unwrap_or(0)) {
            // Tutto dentro un altro: gli risponde.
            (true, k) if k > 0 => note[k as usize - 1].push(voce),
            (false, _) if note.len() < 255 => {
                note.push(vec![voce]);
                dove.push((a, b));
                liberi.into_iter().for_each(|i| di[i] = note.len() as u8);
            }
            _ => {}
        }
    }
    (di, note)
}
