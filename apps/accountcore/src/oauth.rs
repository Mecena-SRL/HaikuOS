//! Accesso Microsoft (Outlook.com, Microsoft 365) col codice da scrivere su un altro dispositivo, e rinnovo del
//! gettone. Solo testi: la rete la fa chi chiama, così serve a Posta e (poi) al Calendario.
use alloc::format;
use alloc::string::String;

/// L'identificativo di HaikuOS registrato in Microsoft Entra. Vuoto: l'accesso Microsoft non è offerto.
pub const CLIENT_MICROSOFT: &str = "";
pub const HOST: &str = "login.microsoftonline.com";
pub const CODICE: &str = "/common/oauth2/v2.0/devicecode";
pub const GETTONE: &str = "/common/oauth2/v2.0/token";
/// I permessi della posta; il Calendario chiederà i suoi (un gettone vale per un servizio solo).
pub const POSTA: &str = "offline_access https://outlook.office.com/IMAP.AccessAsUser.All https://outlook.office.com/SMTP.Send";
/// Davanti al segreto di un account che entra così: dopo c'è il gettone di rinnovo.
pub const SEGNO: &str = "oauth:";

/// La richiesta HTTP intera. Versione 1.0: la risposta non arriva a pezzi e il server chiude.
pub fn richiesta(via: &str, campi: &[(&str, &str)]) -> String {
    let mut corpo = String::new();
    for (k, v) in campi {
        if !corpo.is_empty() {
            corpo.push('&');
        }
        corpo += k;
        corpo.push('=');
        for b in v.bytes() {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                corpo.push(b as char);
            } else {
                corpo += &format!("%{b:02X}");
            }
        }
    }
    format!("POST {via} HTTP/1.0\r\nHost: {HOST}\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{corpo}", corpo.len())
}

/// Il corpo della risposta, quando è arrivato tutto (`chiuso`: non arriverà altro).
pub fn corpo(r: &[u8], chiuso: bool) -> Option<&str> {
    let i = r.windows(4).position(|w| w == b"\r\n\r\n")?;
    let testa = core::str::from_utf8(&r[..i]).ok()?.to_ascii_lowercase();
    let lungo = testa.lines().find_map(|l| l.strip_prefix("content-length:")?.trim().parse::<usize>().ok());
    let c = &r[i + 4..];
    match lungo {
        Some(n) if c.len() >= n => core::str::from_utf8(&c[..n]).ok(),
        None if chiuso => core::str::from_utf8(c).ok(),
        _ => None,
    }
}

/// Il valore (testo o numero) di una chiave del JSON piatto delle risposte.
pub fn campo(j: &str, nome: &str) -> Option<String> {
    let da = j.find(&format!("\"{nome}\""))? + nome.len() + 2;
    let v = j[da..].trim_start().strip_prefix(':')?.trim_start();
    let Some(testo) = v.strip_prefix('"') else {
        return Some(v.chars().take_while(char::is_ascii_digit).collect());
    };
    let (mut o, mut fuga) = (String::new(), false);
    for c in testo.chars() {
        match (fuga, c) {
            (false, '"') => return Some(o),
            (false, '\\') => fuga = true,
            _ => {
                o.push(c);
                fuga = false;
            }
        }
    }
    None
}
