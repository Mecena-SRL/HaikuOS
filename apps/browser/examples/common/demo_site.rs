//! Sito dimostrativo servito da un connettore finto (nessuna rete): usato da anteprime e test.
use web::http::{Connector, HttpError, Stream};

pub const HOME: &str = r#"<!DOCTYPE html><html lang=it><head><meta charset=utf-8><title>HaikuOS Notizie</title>
<link rel=stylesheet href=/stile.css></head><body>
<header><b class=logo>HaikuOS Notizie</b><nav><a href=/>Home</a><a href=/tech>Tecnologia</a><a href=/info>Info</a></nav></header>
<main><article><h1>Il browser impara a disegnare le pagine</h1>
<p class=meta>1 dicembre 2026 · <a href=/autori>Redazione</a></p>
<p>Il motore web di <strong>HaikuOS</strong> ora analizza <em>HTML5</em>, applica i fogli <code>CSS</code> con la cascata
e impagina blocchi, righe, liste, tabelle e <a href=/flex>flexbox</a>. JavaScript non è supportato.</p>
<ul><li>URL secondo WHATWG</li><li>HTTP/1.1 con TLS 1.3 verificato</li><li>Layout a partire da 480×272</li></ul>
<div class=cards><div class=card><h3>Rete</h3><p>chunked, gzip, redirect</p></div><div class=card><h3>HTML</h3><p>tree builder completo</p></div><div class=card><h3>CSS</h3><p>selettori e cascata</p></div></div>
<table><tr><th>Modulo</th><th>Test</th></tr><tr><td>url</td><td>9</td></tr><tr><td>html</td><td>22</td></tr><tr><td>layout</td><td>14</td></tr></table>
<p><img class=foto src=/foto.png alt="Paesaggio">Le immagini PNG sono decodificate dal motore e questa scorre a sinistra con <code>float</code>: il testo le gira attorno riga per riga, poi torna a tutta larghezza sotto di essa. Gli altri formati, come <img src=/manca.jpg alt="JPEG">, restano segnaposto.</p><p class=nota>Nota posizionata in modo assoluto</p>
</article></main><footer>© 2026 HaikuOS · <a href=/info>Contatti</a></footer></body></html>"#;

pub const CSS: &str = r#":root{--accent:#de7b63;--ink:#102139}
body{margin:0;font-family:sans-serif;color:var(--ink);background:#fbf7f2}
header{display:flex;justify-content:space-between;align-items:center;padding:6px 10px;background:var(--ink);color:#f7efe7}
header a{color:#efce8c;margin-left:10px;text-decoration:none}
main{max-width:52em;margin:0 auto;padding:0 10px}
h1{color:var(--accent);font-size:1.6em;margin:.5em 0}
.meta{color:#6a6a6a;font-size:.85em}
code{background:#efe4d6;padding:0 3px}
.cards{display:flex;flex-wrap:wrap;gap:8px}
.card{flex:1 1 120px;border:1px solid #d8c9b8;border-radius:6px;padding:4px 8px;background:#fff}
.card h3{margin:2px 0;font-size:1em;color:var(--accent)}
.card p{margin:2px 0;font-size:.85em}
table{border-collapse:collapse;margin:8px 0}
th{background:var(--ink);color:#fff;padding:2px 8px}
td{border-bottom:1px solid #d8c9b8;padding:2px 8px}
main{position:relative} .foto{float:left;margin:2px 8px 2px 0} .nota{position:absolute;top:0;right:10px;margin:0;font-size:.7em;background:#efce8c;padding:1px 4px}
footer{text-align:center;font-size:.8em;padding:8px;color:#6a6a6a}
@media (min-width: 700px){h1{font-size:2em} .cards{gap:16px}}"#;

pub struct Demo;

pub struct Reply(Vec<u8>);

impl Stream for Reply {
    fn write_all(&mut self, req: &[u8]) -> Result<(), HttpError> {
        let line = String::from_utf8_lossy(req);
        let path = line.split(' ').nth(1).unwrap_or("/").to_string();
        if path == "/foto.png" {
            let img = include_bytes!("foto.png");
            self.0 = format!("HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\n\r\n", img.len()).into_bytes();
            self.0.extend_from_slice(img);
            return Ok(());
        }
        let (ct, body) = match path.as_str() {
            "/stile.css" => ("text/css", CSS.to_string()),
            "/" => ("text/html; charset=utf-8", HOME.to_string()),
            p => ("text/html; charset=utf-8", format!("<title>{p}</title><h1>Pagina {p}</h1><p><a href=/>Torna alla home</a></p>")),
        };
        self.0 = format!("HTTP/1.1 200 OK\r\nContent-Type: {ct}\r\nContent-Length: {}\r\n\r\n{body}", body.len()).into_bytes();
        Ok(())
    }
    fn read(&mut self, b: &mut [u8]) -> Result<usize, HttpError> {
        let n = b.len().min(self.0.len());
        b[..n].copy_from_slice(&self.0[..n]);
        self.0.drain(..n);
        Ok(n)
    }
}

impl Connector for Demo {
    fn connect(&mut self, _h: &str, _p: u16, _tls: bool) -> Result<Box<dyn Stream>, HttpError> {
        Ok(Box::new(Reply(Vec::new())))
    }
}
