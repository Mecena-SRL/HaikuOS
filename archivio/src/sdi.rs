//! Fattura elettronica (FatturaPA 1.2, `FPR12`) da una riga di Fatture, per lo SDI (docs/costruttore.md §11).
//! Legge i campi per nome: Azienda (chi emette), Clienti, Fatture e le righe collegate. Niente firma né invio:
//! il file va caricato sul portale «Fatture e Corrispettivi» o dato all'intermediario. `mancano` dice cosa serve.
use crate::{Base, Kind};
use alloc::{format, string::String, vec::Vec};
use haiku_md::Val;

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;")
}

/// Testo o numero di un campo per nome ("" se non c'è).
fn txt(b: &Base, t: usize, r: usize, name: &str) -> String {
    b.tables[t].field(name).map_or(String::new(), |f| b.tables[t].rows[r].cells[f].trim().into())
}

fn num(b: &Base, t: usize, r: usize, name: &str) -> f64 {
    match b.tables[t].field(name).and_then(|f| b.value(t, r, f)) {
        Some(Val::Num(n)) => n,
        _ => 0.0,
    }
}

fn eur(n: f64) -> String {
    format!("{:.2}", (n * 100.0 + if n < 0.0 { -0.5 } else { 0.5 }) as i64 as f64 / 100.0)
}

/// `<Sede>` e anagrafica (Denominazione) di una riga di Azienda o Clienti; segna in `m` cosa manca.
fn sede(b: &Base, t: usize, r: usize, chi: &str, m: &mut Vec<String>) -> String {
    let mut s = String::from("<Sede>");
    for (tag, f) in [("Indirizzo", "Indirizzo"), ("CAP", "CAP"), ("Comune", "Comune"), ("Provincia", "Provincia")] {
        let v = txt(b, t, r, f);
        if v.is_empty() && tag != "Provincia" {
            m.push(format!("{f} {chi}"));
        }
        if !v.is_empty() {
            s += &format!("<{tag}>{}</{tag}>", esc(&v));
        }
    }
    s + "<Nazione>IT</Nazione></Sede>"
}

fn ana(b: &Base, t: usize, r: usize, chi: &str, m: &mut Vec<String>) -> String {
    let (iva, cf) = (txt(b, t, r, "Partita IVA"), txt(b, t, r, "Codice fiscale"));
    let nome = b.tables[t].title(r).trim();
    if iva.is_empty() && cf.is_empty() {
        m.push(format!("Partita IVA o codice fiscale {chi}"));
    }
    if nome.is_empty() {
        m.push(format!("nome {chi}"));
    }
    let mut s = String::from("<DatiAnagrafici>");
    if !iva.is_empty() {
        s += &format!("<IdFiscaleIVA><IdPaese>IT</IdPaese><IdCodice>{}</IdCodice></IdFiscaleIVA>", esc(&iva));
    }
    if !cf.is_empty() {
        s += &format!("<CodiceFiscale>{}</CodiceFiscale>", esc(&cf));
    }
    s + &format!("<Anagrafica><Denominazione>{}</Denominazione></Anagrafica>", esc(nome))
}

/// (nome del file, XML, cosa manca) della fattura `r` della tabella `t`.
pub fn fattura(b: &Base, t: usize, r: usize) -> (String, String, Vec<String>) {
    let mut m = Vec::new();
    let az = b.table("Azienda").filter(|&a| !b.tables[a].rows.is_empty());
    let cl = b.tables[t].fields.iter().find_map(|f| match &f.kind {
        Kind::Link(n) => b.table(n).filter(|&c| b.tables[c].field("Codice SDI").is_some() || b.tables[c].field("Partita IVA").is_some()),
        _ => None,
    });
    let cr = cl.and_then(|c| {
        let k = b.tables[t].fields.iter().position(|f| f.kind == Kind::Link(b.tables[c].name.clone()))?;
        let id: u32 = b.tables[t].rows[r].cells[k].split(',').next()?.parse().ok()?;
        b.tables[c].rows.iter().position(|x| x.id == id)
    });
    let piva = az.map_or(String::new(), |a| txt(b, a, 0, "Partita IVA"));
    let (num_doc, data) = (txt(b, t, r, "Numero"), txt(b, t, r, "Data"));
    for (v, n) in [(&num_doc, "Numero della fattura"), (&data, "Data della fattura")] {
        if v.is_empty() {
            m.push(String::from(n));
        }
    }
    // Chi emette.
    let mut x = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<p:FatturaElettronica versione=\"FPR12\" xmlns:p=\"http://ivaservizi.agenziaentrate.gov.it/docs/xsd/fatture/v1.2\" xmlns:ds=\"http://www.w3.org/2000/09/xmldsig#\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">\n<FatturaElettronicaHeader>");
    let (sdi, pec) = match (cl, cr) {
        (Some(c), Some(k)) => (txt(b, c, k, "Codice SDI"), txt(b, c, k, "PEC")),
        _ => (String::new(), String::new()),
    };
    let sdi = if sdi.is_empty() { String::from("0000000") } else { sdi };
    let id = if piva.is_empty() { az.map_or(String::new(), |a| txt(b, a, 0, "Codice fiscale")) } else { piva.clone() };
    x += &format!("<DatiTrasmissione><IdTrasmittente><IdPaese>IT</IdPaese><IdCodice>{}</IdCodice></IdTrasmittente><ProgressivoInvio>{}</ProgressivoInvio><FormatoTrasmissione>FPR12</FormatoTrasmissione><CodiceDestinatario>{}</CodiceDestinatario>", esc(&id), esc(&num_doc), esc(&sdi));
    if sdi == "0000000" && !pec.is_empty() {
        x += &format!("<PECDestinatario>{}</PECDestinatario>", esc(&pec));
    }
    x += "</DatiTrasmissione><CedentePrestatore>";
    match az {
        Some(a) => {
            let rf = txt(b, a, 0, "Regime fiscale");
            x += &ana(b, a, 0, "della tua azienda", &mut m);
            x += &format!("<RegimeFiscale>{}</RegimeFiscale></DatiAnagrafici>", if rf.is_empty() { "RF01" } else { &rf });
            x += &sede(b, a, 0, "della tua azienda", &mut m);
        }
        None => m.push(String::from("la tabella Azienda (i tuoi dati)")),
    }
    x += "</CedentePrestatore><CessionarioCommittente>";
    match (cl, cr) {
        (Some(c), Some(k)) => {
            x += &ana(b, c, k, "del cliente", &mut m);
            x += "</DatiAnagrafici>";
            x += &sede(b, c, k, "del cliente", &mut m);
        }
        _ => m.push(String::from("il cliente")),
    }
    // Corpo: dati generali, righe, riepilogo IVA.
    let (imp, iva, tot) = (num(b, t, r, "Imponibile"), num(b, t, r, "IVA"), num(b, t, r, "Totale"));
    let aliq = if imp > 0.0 { (iva * 100.0 / imp + 0.5) as i64 as f64 } else { 22.0 };
    x += &format!("</CessionarioCommittente></FatturaElettronicaHeader>\n<FatturaElettronicaBody><DatiGenerali><DatiGeneraliDocumento><TipoDocumento>TD01</TipoDocumento><Divisa>EUR</Divisa><Data>{}</Data><Numero>{}</Numero><ImportoTotaleDocumento>{}</ImportoTotaleDocumento></DatiGeneraliDocumento></DatiGenerali><DatiBeniServizi>", esc(&data), esc(&num_doc), eur(tot));
    let mut n = 0;
    for (ct, cr) in b.links_to(t, r) {
        if b.tables[ct].field("Descrizione").is_none() {
            continue;
        }
        n += 1;
        let (q, p) = (num(b, ct, cr, "Quantità"), num(b, ct, cr, "Prezzo"));
        let q = if q == 0.0 { 1.0 } else { q };
        x += &format!("<DettaglioLinee><NumeroLinea>{n}</NumeroLinea><Descrizione>{}</Descrizione><Quantita>{}</Quantita><PrezzoUnitario>{}</PrezzoUnitario><PrezzoTotale>{}</PrezzoTotale><AliquotaIVA>{}</AliquotaIVA></DettaglioLinee>", esc(&txt(b, ct, cr, "Descrizione")), eur(q), eur(p), eur(q * p), eur(aliq));
    }
    if n == 0 {
        m.push(String::from("almeno una riga"));
    }
    x += &format!("<DatiRiepilogo><AliquotaIVA>{}</AliquotaIVA><ImponibileImporto>{}</ImponibileImporto><Imposta>{}</Imposta><EsigibilitaIVA>I</EsigibilitaIVA></DatiRiepilogo></DatiBeniServizi>", eur(aliq), eur(imp), eur(iva));
    let iban = az.map_or(String::new(), |a| txt(b, a, 0, "IBAN"));
    if !iban.is_empty() {
        x += &format!("<DatiPagamento><CondizioniPagamento>TP02</CondizioniPagamento><DettaglioPagamento><ModalitaPagamento>MP05</ModalitaPagamento><ImportoPagamento>{}</ImportoPagamento><IBAN>{}</IBAN></DettaglioPagamento></DatiPagamento>", eur(tot), esc(&iban));
    }
    x += "</FatturaElettronicaBody>\n</p:FatturaElettronica>\n";
    let prog: String = num_doc.chars().filter(char::is_ascii_alphanumeric).collect();
    (format!("IT{id}_{:0>5}.xml", prog), x, m)
}
