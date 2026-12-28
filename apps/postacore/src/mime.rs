//! Messaggi Internet (RFC 5322 e MIME): intestazioni con parole codificate (RFC 2047), parti, base64 e
//! quoted-printable, UTF-8/Latin-1/Windows-1252, allegati; l'HTML diventa testo (niente script né immagini da
//! fuori: non si caricano mai). Tutto ciò che arriva è dato non fidato.
use super::stamp;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Allegato {
    pub nome: String,
    pub tipo: String,
    pub dati: Vec<u8>,
}

#[derive(Default, Debug)]
pub struct Parsed {
    pub from: String,
    pub to: String,
    pub cc: String,
    pub subj: String,
    pub id: String,
    /// Minuti di `stamp` nel fuso chiesto; 0 = senza data.
    pub t: u32,
    pub text: String,
    pub att: Vec<Allegato>,
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn b64(d: &[u8]) -> String {
    let mut o = String::with_capacity(d.len().div_ceil(3) * 4);
    for c in d.chunks(3) {
        let n = c.iter().enumerate().fold(0u32, |n, (i, &b)| n | (b as u32) << (16 - 8 * i));
        for i in 0..4 {
            o.push(if i <= c.len() { B64[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    o
}

/// Base64 tollerante: salta spazi e caratteri estranei.
pub fn unb64(s: &[u8]) -> Vec<u8> {
    let (mut o, mut n, mut bit) = (Vec::with_capacity(s.len() * 3 / 4), 0u32, 0);
    for &c in s {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => {
                (n, bit) = (0, 0);
                continue;
            }
            _ => continue,
        };
        (n, bit) = (n << 6 | v as u32, bit + 6);
        if bit >= 8 {
            bit -= 8;
            o.push((n >> bit) as u8);
        }
    }
    o
}

fn hex(c: u8) -> Option<u8> {
    (c as char).to_digit(16).map(|d| d as u8)
}

/// Quoted-printable; `parola`: nelle intestazioni `_` è uno spazio.
fn unqp(s: &[u8], parola: bool) -> Vec<u8> {
    let (mut o, mut i) = (Vec::with_capacity(s.len()), 0);
    while i < s.len() {
        match s[i] {
            b'=' => match (s.get(i + 1).copied().and_then(hex), s.get(i + 2).copied().and_then(hex)) {
                (Some(a), Some(b)) => {
                    o.push(a << 4 | b);
                    i += 2;
                }
                // A capo morbido.
                _ if s.get(i + 1) == Some(&b'\r') => i += 2,
                _ if s.get(i + 1) == Some(&b'\n') => i += 1,
                _ => o.push(b'='),
            },
            b'_' if parola => o.push(b' '),
            c => o.push(c),
        }
        i += 1;
    }
    o
}

/// Byte in testo secondo il charset dichiarato.
pub fn testo(d: &[u8], charset: &str) -> String {
    let c = charset.to_ascii_lowercase();
    if c.starts_with("iso-8859-") || c.starts_with("windows-125") {
        const W: [char; 32] = ['€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ'];
        d.iter().map(|&b| if (0x80..0xA0).contains(&b) { W[(b - 0x80) as usize] } else { b as char }).collect()
    } else {
        String::from_utf8_lossy(d).into_owned()
    }
}

/// Parole codificate `=?charset?B|Q?testo?=` in un'intestazione.
pub fn parole(s: &str) -> String {
    let (mut o, mut r, mut dopo) = (String::new(), s, false);
    while let Some(a) = r.find("=?") {
        let mut p = r[a + 2..].splitn(3, '?');
        let (Some(cs), Some(e), Some(rest)) = (p.next(), p.next(), p.next()) else { break };
        let Some(z) = rest.find("?=") else { break };
        // Lo spazio fra due parole codificate non conta.
        if !(dopo && r[..a].trim().is_empty()) {
            o.push_str(&r[..a]);
        }
        let d = if e.eq_ignore_ascii_case("b") { unb64(&rest.as_bytes()[..z]) } else { unqp(&rest.as_bytes()[..z], true) };
        o.push_str(&testo(&d, cs.split('*').next().unwrap_or(cs)));
        (r, dopo) = (&rest[z + 2..], true);
    }
    o.push_str(r);
    o.chars().filter(|c| !c.is_control()).collect()
}

/// «Mon, 14 Dec 2026 08:40:00 +0100» nel fuso `tz` (minuti da UTC).
pub fn data(s: &str, tz: i32) -> u32 {
    let s = s.split_once(',').map_or(s, |x| x.1);
    let mut w = s.split_whitespace();
    let (Some(d), Some(m), Some(y), Some(hm)) = (w.next(), w.next(), w.next(), w.next()) else { return 0 };
    let Some(mo) = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"].iter().position(|x| m.eq_ignore_ascii_case(x)) else { return 0 };
    let z = w.next().and_then(|z| z.parse::<i32>().ok()).map_or(0, |z| z / 100 * 60 + z % 100);
    let mut t = hm.split(':').map(|x| x.parse::<i32>().unwrap_or(0));
    let (h, mi) = (t.next().unwrap_or(0), t.next().unwrap_or(0));
    let (mut d, mut mo, mut y): (u32, u32, u32) = (d.parse().unwrap_or(1), mo as u32 + 1, y.parse().unwrap_or(2000));
    let mut min = h * 60 + mi - z + tz;
    let lungo = |y: u32, m: u32| [31, 28 + (y % 4 == 0) as u32, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31][(m as usize + 11) % 12];
    if min < 0 {
        min += 1440;
        d = d.saturating_sub(1);
        if d == 0 {
            mo = if mo == 1 { y = y.saturating_sub(1); 12 } else { mo - 1 };
            d = lungo(y, mo);
        }
    } else if min >= 1440 {
        min -= 1440;
        d += 1;
        if d > lungo(y, mo) {
            d = 1;
            mo = if mo == 12 { y += 1; 1 } else { mo + 1 };
        }
    }
    stamp(y, mo, d, min as u32 / 60, min as u32 % 60)
}

/// Intestazioni (nome minuscolo, valore su una riga) e dove comincia il corpo.
fn intestazioni(d: &[u8]) -> (Vec<(String, String)>, &[u8]) {
    let (mut h, mut i): (Vec<(String, String)>, usize) = (Vec::new(), 0);
    while i < d.len() {
        let fine = d[i..].iter().position(|&c| c == b'\n').map_or(d.len(), |p| i + p);
        let riga = String::from_utf8_lossy(&d[i..fine]);
        let riga = riga.trim_end_matches('\r');
        i = (fine + 1).min(d.len());
        if riga.is_empty() {
            break;
        }
        if riga.starts_with([' ', '\t']) {
            if let Some(l) = h.last_mut() {
                l.1.push(' ');
                l.1.push_str(riga.trim());
            }
        } else if let Some((k, v)) = riga.split_once(':') {
            h.push((k.to_ascii_lowercase(), v.trim().into()));
        }
    }
    (h, &d[i..])
}

fn get<'a>(h: &'a [(String, String)], k: &str) -> &'a str {
    h.iter().find(|x| x.0 == k).map_or("", |x| &x.1)
}

/// Parametro di un'intestazione (`boundary`, `charset`, `filename`), anche nella forma `nome*=utf-8''...`.
fn param(v: &str, k: &str) -> Option<String> {
    for p in v.split(';').skip(1) {
        let Some((n, val)) = p.split_once('=') else { continue };
        let (n, val) = (n.trim().to_ascii_lowercase(), val.trim().trim_matches('"'));
        if n == k {
            return Some(parole(val));
        }
        if n.strip_suffix('*') == Some(k) || n.strip_suffix("*0*") == Some(k) {
            let val = val.splitn(3, '\'').nth(2).unwrap_or(val);
            let q: String = val.replace('%', "=");
            return Some(testo(&unqp(q.as_bytes(), false), "utf-8"));
        }
    }
    None
}

/// Entità HTML più comuni.
fn entita(e: &str) -> Option<char> {
    Some(match e {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => ' ',
        "euro" => '€',
        "egrave" => 'è',
        "eacute" => 'é',
        "agrave" => 'à',
        "ograve" => 'ò',
        "ugrave" => 'ù',
        "igrave" => 'ì',
        _ => {
            let n = e.strip_prefix('#')?;
            let n = match n.strip_prefix(['x', 'X']) {
                Some(x) => u32::from_str_radix(x, 16).ok()?,
                None => n.parse().ok()?,
            };
            char::from_u32(n).filter(|c| !c.is_control())?
        }
    })
}

/// HTML in testo leggibile. Gli indirizzi dei collegamenti restano scritti accanto, così si vede dove portano.
pub fn da_html(s: &str) -> String {
    let (mut o, mut i, mut salta, mut link) = (String::new(), 0, "", String::new());
    let b = s.as_bytes();
    while i < b.len() {
        if b[i] == b'<' {
            if s[i..].starts_with("<!--") {
                i = s[i..].find("-->").map_or(b.len(), |p| i + p + 3);
                continue;
            }
            let fine = s[i..].find('>').map_or(b.len(), |p| i + p);
            let tag = &s[i + 1..fine];
            let chiude = tag.starts_with('/');
            let nome: String = tag.trim_start_matches('/').chars().take_while(char::is_ascii_alphanumeric).collect::<String>().to_ascii_lowercase();
            i = fine + 1;
            if !salta.is_empty() {
                if chiude && nome == salta {
                    salta = "";
                }
                continue;
            }
            match nome.as_str() {
                "script" | "style" | "head" | "title" if !chiude && !tag.ends_with('/') => salta = ["script", "style", "head", "title"].into_iter().find(|n| *n == nome).unwrap_or(""),
                "br" => o.push('\n'),
                "p" | "div" | "tr" | "h1" | "h2" | "h3" | "table" | "ul" | "ol" | "blockquote" if !o.ends_with('\n') => o.push('\n'),
                "li" if !chiude => o.push_str("\n• "),
                "td" if !chiude => o.push(' '),
                "a" if !chiude => {
                    link = tag.split_once("href=").map_or("", |x| x.1).trim_start_matches(['"', '\'']).split(['"', '\'', ' ']).next().unwrap_or("").into();
                }
                "a" => {
                    if link.starts_with("http") && !o.ends_with(&link) {
                        o.push_str(&format!(" ({link})"));
                    }
                    link.clear();
                }
                _ => {}
            }
            continue;
        }
        let c = s[i..].chars().next().unwrap_or(' ');
        i += c.len_utf8();
        if !salta.is_empty() {
            continue;
        }
        let mut c = c;
        if c == '&' {
            if let Some((e, n)) = s[i..].find(';').filter(|&p| p < 10).and_then(|p| Some((entita(&s[i..i + p])?, p + 1))) {
                (c, i) = (e, i + n);
                o.push(c);
                continue;
            }
        }
        if c.is_whitespace() {
            if !o.is_empty() && !o.ends_with([' ', '\n']) {
                o.push(' ');
            }
        } else if !c.is_control() && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{34f}') {
            o.push(c);
        }
    }
    let mut righe: Vec<&str> = o.lines().map(str::trim).collect();
    righe.dedup_by(|a, b| a.is_empty() && b.is_empty());
    righe.join("\n").trim().to_string()
}

/// Una parte (ricorsiva): il testo semplice vince sull'HTML, il resto sono allegati.
fn parte(h: &[(String, String)], corpo: &[u8], fondo: u8, p: &mut Parsed, html: &mut String) {
    let ct = get(h, "content-type");
    let tipo = ct.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    if tipo.starts_with("multipart/") && fondo < 8 {
        let Some(b) = param(ct, "boundary") else { return };
        let sep = format!("--{b}");
        let mut inizio = None;
        let mut i = 0;
        while i <= corpo.len() {
            let fine = corpo[i.min(corpo.len())..].iter().position(|&c| c == b'\n').map_or(corpo.len(), |p| i + p);
            let riga = &corpo[i.min(corpo.len())..fine];
            if riga.starts_with(sep.as_bytes()) {
                if let Some(a) = inizio {
                    let mut z = i;
                    // L'a capo prima del separatore è suo.
                    z -= (z > a && corpo[z - 1] == b'\n') as usize;
                    z -= (z > a && corpo[z - 1] == b'\r') as usize;
                    let (h, c) = intestazioni(&corpo[a..z]);
                    parte(&h, c, fondo + 1, p, html);
                }
                if riga[sep.len()..].starts_with(b"--") {
                    break;
                }
                inizio = Some((fine + 1).min(corpo.len()));
            }
            if fine >= corpo.len() {
                break;
            }
            i = fine + 1;
        }
        return;
    }
    let dati = match get(h, "content-transfer-encoding").to_ascii_lowercase().as_str() {
        "base64" => unb64(corpo),
        "quoted-printable" => unqp(corpo, false),
        _ => corpo.to_vec(),
    };
    let cd = get(h, "content-disposition");
    let nome = param(cd, "filename").or_else(|| param(ct, "name"));
    let allegato = cd.to_ascii_lowercase().starts_with("attachment") || nome.is_some();
    let cs = param(ct, "charset").unwrap_or_default();
    if !allegato && (tipo.is_empty() || tipo == "text/plain") {
        if !p.text.is_empty() {
            p.text.push('\n');
        }
        p.text.push_str(&testo(&dati, &cs));
    } else if !allegato && tipo == "text/html" {
        html.push_str(&testo(&dati, &cs));
    } else if !dati.is_empty() {
        // Il nome non deve poter scegliere cartelle.
        let nome = nome.unwrap_or_else(|| if tipo == "message/rfc822" { "Messaggio.eml".into() } else { "Allegato".into() });
        let nome: String = nome.chars().map(|c| if matches!(c, '/' | '\\' | ':') { '_' } else { c }).collect();
        p.att.push(Allegato { nome: nome.trim_start_matches('.').into(), tipo, dati });
    }
}

/// Il messaggio intero (o le sole intestazioni), con le date nel fuso `tz`.
pub fn leggi(d: &[u8], tz: i32) -> Parsed {
    let (h, corpo) = intestazioni(d);
    let mut p = Parsed { from: parole(get(&h, "from")), to: parole(get(&h, "to")), cc: parole(get(&h, "cc")), subj: parole(get(&h, "subject")), id: get(&h, "message-id").into(), t: data(get(&h, "date"), tz), ..Parsed::default() };
    let mut html = String::new();
    parte(&h, corpo, 0, &mut p, &mut html);
    if p.text.trim().is_empty() && !html.is_empty() {
        p.text = da_html(&html);
    }
    p.text = p.text.replace('\r', "").chars().filter(|&c| c == '\n' || c == '\t' || !c.is_control()).collect();
    p
}

/// Intestazione in ASCII o in parole codificate, a pezzi.
fn codifica(s: &str) -> String {
    let s: String = s.chars().filter(|c| !c.is_control()).collect();
    if s.is_ascii() {
        return s;
    }
    let (mut o, mut a) = (Vec::new(), 0);
    for (i, c) in s.char_indices() {
        if i + c.len_utf8() - a > 42 {
            o.push(format!("=?utf-8?B?{}?=", b64(&s.as_bytes()[a..i])));
            a = i;
        }
    }
    o.push(format!("=?utf-8?B?{}?=", b64(&s.as_bytes()[a..])));
    o.join("\r\n ")
}

/// Indirizzi «Nome <a@b>, c@d» con i nomi codificati.
fn indirizzi(s: &str) -> String {
    s.split(',')
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .map(|x| match x.rsplit_once('<') {
            Some((n, a)) if !n.trim().is_empty() => format!("{} <{a}", codifica(n.trim().trim_matches('"'))),
            _ => codifica(x),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Solo l'indirizzo di «Nome <a@b>».
pub fn indirizzo(s: &str) -> &str {
    s.rsplit_once('<').map_or(s, |x| x.1.split('>').next().unwrap_or(x.1)).trim()
}

fn a_righe(o: &mut String, d: &[u8]) {
    for r in b64(d).as_bytes().chunks(76) {
        o.push_str(core::str::from_utf8(r).unwrap_or(""));
        o.push_str("\r\n");
    }
}

/// Quel che serve per comporre un messaggio. `quando` è «14 Dec 2026 08:40:00 +0100», `id` unico.
pub struct Nuovo<'a> {
    pub from: &'a str,
    pub to: &'a str,
    pub cc: &'a str,
    pub subj: &'a str,
    pub body: &'a str,
    pub att: &'a [Allegato],
    pub quando: &'a str,
    pub id: &'a str,
}

/// Il messaggio pronto per SMTP e per le cartelle del server.
pub fn componi(n: &Nuovo) -> Vec<u8> {
    let mut o = format!("Date: {}\r\nMessage-ID: <{}>\r\nFrom: {}\r\nTo: {}\r\n", n.quando, n.id, indirizzi(n.from), indirizzi(n.to));
    if !n.cc.is_empty() {
        o.push_str(&format!("Cc: {}\r\n", indirizzi(n.cc)));
    }
    o.push_str(&format!("Subject: {}\r\nMIME-Version: 1.0\r\n", codifica(n.subj)));
    let testo = n.body.replace('\r', "").replace('\n', "\r\n");
    let parte_testo = |o: &mut String| {
        o.push_str("Content-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: base64\r\n\r\n");
        a_righe(o, testo.as_bytes());
    };
    if n.att.is_empty() {
        parte_testo(&mut o);
    } else {
        let b = format!("=_haiku_{}", n.id.split('@').next().unwrap_or("x"));
        o.push_str(&format!("Content-Type: multipart/mixed; boundary=\"{b}\"\r\n\r\n--{b}\r\n"));
        parte_testo(&mut o);
        for a in n.att {
            let nome = codifica(&a.nome.replace('"', "'"));
            o.push_str(&format!("--{b}\r\nContent-Type: {}; name=\"{nome}\"\r\nContent-Disposition: attachment; filename=\"{nome}\"\r\nContent-Transfer-Encoding: base64\r\n\r\n", if a.tipo.is_empty() { "application/octet-stream".to_string() } else { a.tipo.clone() }));
            a_righe(&mut o, &a.dati);
        }
        o.push_str(&format!("--{b}--\r\n"));
    }
    o.into_bytes()
}
