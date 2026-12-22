//! Browser senza interfaccia: navigazione, sicurezza, schede, segnalibri, scorrimento e clic,
//! con un connettore finto che serve pagine da una tabella.

mod comune;

use web::browser::{Browser, Security};
use web::http::{Client, Connector, HttpError, Stream};
use web::layout::ApproxMeasure;
use web::url::Url;

struct Site;

struct Canned(Vec<u8>, bool);

impl Stream for Canned {
    fn write_all(&mut self, req: &[u8]) -> Result<(), HttpError> {
        let line = String::from_utf8_lossy(req);
        let path = line.split(' ').nth(1).unwrap_or("/").to_string();
        let host = line.lines().find_map(|l| l.strip_prefix("Host: ")).unwrap_or("").to_string();
        let (status, ctype, body): (u16, &str, String) = match (host.as_str(), path.as_str()) {
            ("sicuro.test", "/") => (200, "text/html; charset=utf-8", "<title>Sicuro</title><link rel=stylesheet href=/s.css><link rel=stylesheet href=http://cdn.test/x.css><p id=p>Ciao <a href=/due>due</a></p>".into()),
            ("sicuro.test", "/s.css") => (200, "text/css", "p { color: rgb(1,2,3) }".into()),
            ("sicuro.test", "/due") => (200, "text/html", format!("<title>Due</title>{}", "<p>riga</p>".repeat(60))),
            ("sicuro.test", "/doc/manuale.pdf") => (200, "application/pdf", "%PDF-1.4".into()),
            ("sicuro.test", "/vecchio") => (301, "text/html", String::new()),
            ("sicuro.test", "/ancore") => (200, "text/html", format!("<title>Ancore</title><p><a href=#fine>vai</a></p>{}<h2 id=fine>Fine</h2>{}", "<p>riga</p>".repeat(40), "<p>x</p>".repeat(20))),
            ("script.test", "/") => (200, "text/html", "<title>S</title><p id=p>x</p><script src=/a.js></script><script src=https://ads.doubleclick.net/t.js></script><script>console.log('ciao'); document.title; document.getElementById('p').textContent = 'JS'</script>".into()),
            ("vivo.test", "/") => (200, "text/html", "<title>Vivo</title><p id=n>0</p><button id=b>Più</button><form action=/cerca><input name=q id=q><input type=checkbox name=c value=si><input type=submit id=s value=Cerca></form><form method=post action=/invia><input name=u value=ivan><select name=l id=l><option>it<option value=en>English</select><button>Entra</button></form><p id=c>-</p><script>document.getElementById('l').addEventListener('change', () => { document.getElementById('c').textContent = 'cambiato' })</script><script>document.getElementById('b').addEventListener('click', () => { const n = document.getElementById('n'); n.textContent = String(+n.textContent + 1) })</script>".into()),
            ("vivo.test", p) if p.starts_with("/cerca?") => (200, "text/html", format!("<title>{}</title>", &p[7..])),
            ("vivo.test", "/f") => (200, "text/html", "<title>F</title><p id=o>-</p><button id=b>Manda</button><script>fetch('/dati').then(r => r.json()).then(d => { document.getElementById('o').textContent = 'n=' + d.n + (r0 ? '' : '') }); var r0 = 1; document.getElementById('b').onclick = async () => { const r = await fetch('/eco', { method: 'POST', body: 'ciao' }); document.getElementById('o').textContent = r.status + ' ' + await r.text() }</script>".into()),
            ("vivo.test", "/x") => (200, "text/html", "<title>X</title><p id=o>-</p><script>var x = new XMLHttpRequest(); x.open('get', '/dati'); x.responseType = 'json'; x.onload = function () { document.getElementById('o').textContent = 'xhr ' + this.status + ' ' + x.response.n }; x.send()</script>".into()),
            ("vivo.test", "/su") => (200, "text/html", "<title>Su</title><form method=post action=/carica enctype=multipart/form-data><input name=t value=ciao><input type=file name=f id=f><input type=submit id=s value=Manda></form>".into()),
            ("vivo.test", "/carica") => {
                let b = line.splitn(2, "\r\n\r\n").nth(1).unwrap_or("");
                let ok = b.contains("name=\"t\"\r\n\r\nciao\r\n") && b.contains("filename=\"nota.txt\"") && b.contains("\r\n\r\nriga uno\r\n--");
                (200, "text/html", format!("<title>multipart {ok}</title>"))
            }
            ("vivo.test", "/dati") => (200, "application/json", "{\"n\": 7}".into()),
            ("vivo.test", "/eco") => (200, "text/plain", line.split("\r\n\r\n").nth(1).unwrap_or("").into()),
            ("vivo.test", "/invia") => (200, "text/html", format!("<title>POST {}</title>", line.split("\r\n\r\n").nth(1).unwrap_or(""))),
            ("grosso.test", "/") => (200, "text/html", "<title>G</title><p id=p>x</p><script src=/b.js></script>".into()),
            ("grosso.test", "/b.js") => (200, "text/javascript", format!("document.getElementById('p').textContent = 'ESEGUITO'; //{}", "x".repeat(600 * 1024))),
            ("icona.test", "/") => (200, "text/html", "<title>I</title><p><svg width=20 height=10 viewBox='0 0 2 1'><rect width=2 height=1 fill='#00f'/></svg></p>".into()),
            ("fogli.test", "/") => (200, "text/html", "<title>F</title><p style='color:#f00'><svg width=20 height=20 fill=currentColor><use href='/icone.svg#a'/></svg><svg width=20 height=20><use href='http://altri.test/x.svg#a'/></svg></p>".into()),
            ("fogli.test", "/icone.svg") => (200, "image/svg+xml", "<?xml version='1.0'?><svg xmlns='http://www.w3.org/2000/svg'><style>.b{fill:lime}</style><symbol id='a' viewBox='0 0 2 1'><path d='M0 0h1v1H0z'/><path class='b' d='M1 0h1v1H1z'/></symbol></svg>".into()),
            ("altri.test", _) => panic!("i disegni di un'altra origine non si scaricano"),
            ("tinta.test", "/") => (200, "text/html", "<title>T</title><style>p{color:#f00}.l{fill:#00f}</style><p><svg width=2 height=2><rect width=2 height=2 fill=currentColor /></svg><svg class=l fill=none width=2 height=2><rect width=2 height=2 /></svg></p>".into()),
            ("video.test", "/") => (200, "text/html", "<title>V</title><video src=/v.webm loop></video><video><source src=/x.mp4 type=video/mp4><source src=/v.webm type=video/webm></video>".into()),
            ("video.test", "/v.webm") => (200, "video/webm", String::new()),
            ("script.test", "/a.js") => (200, "text/javascript", "var k = 41;".into()),
            ("ads.doubleclick.net", _) => panic!("script pubblicitario: va bloccato"),
            ("chiaro.test", "/") => (200, "text/html; charset=windows-1252", "<title>Chiaro</title><p>caff\u{e8}</p>".into()),
            ("cdn.test", _) => panic!("contenuto misto: il foglio http non va scaricato"),
            _ => (404, "text/html", "<title>404</title>".into()),
        };
        let mut body_bytes = body.into_bytes();
        if path.ends_with(".webm") {
            body_bytes = include_bytes!("../testdata/video/prova.webm").to_vec();
        }
        if ctype.contains("1252") {
            body_bytes = body_bytes.iter().copied().collect::<Vec<u8>>();
            let s = String::from_utf8(body_bytes).unwrap();
            body_bytes = s.chars().map(|c| c as u32 as u8).collect();
        }
        let extra = if status == 301 { "Location: http://chiaro.test/\r\n" } else { "" };
        self.0 = format!("HTTP/1.1 {status} X\r\nContent-Type: {ctype}\r\n{extra}Content-Length: {}\r\n\r\n", body_bytes.len()).into_bytes();
        self.0.extend(body_bytes);
        let _ = self.1;
        Ok(())
    }
    fn read(&mut self, b: &mut [u8]) -> Result<usize, HttpError> {
        let n = b.len().min(self.0.len());
        b[..n].copy_from_slice(&self.0[..n]);
        self.0.drain(..n);
        Ok(n)
    }
}

impl Connector for Site {
    fn connect(&mut self, host: &str, _port: u16, tls: bool) -> Result<Box<dyn Stream>, HttpError> {
        if host == "falso.test" && tls {
            return Err(HttpError::Certificate("nome host non corrispondente".into()));
        }
        if host == "giu.test" {
            return Err(HttpError::Transport("connessione rifiutata".into()));
        }
        Ok(Box::new(Canned(Vec::new(), tls)))
    }
}

const M: ApproxMeasure = ApproxMeasure;

fn go(b: &mut Browser, c: &mut Client<Site>, text: &str) {
    b.tabs[b.active].address = text.to_string();
    b.submit_address(c, &M);
}

#[test]
fn https_page_with_stylesheet_and_mixed_content_blocked() {
    let mut b = Browser::new((480.0, 272.0));
    let mut c = Client::new(Site);
    go(&mut b, &mut c, "sicuro.test");
    let e = b.tab().current().unwrap();
    assert_eq!(e.url, "https://sicuro.test/");
    assert_eq!(e.title, "Sicuro");
    assert_eq!(e.security, Security::Secure);
    assert_eq!(e.css.iter().filter(|s| !s.contains("display:none!important")).count(), 1, "solo il foglio https (più i filtri estetici)");
    let page = b.tab().page.as_ref().unwrap();
    assert!(page.items.iter().any(|i| matches!(i, web::layout::Item::Text { color, .. } if *color == web::css::values::Color::rgb(1, 2, 3))));
}

#[test]
fn http_is_flagged_insecure_and_decoded_from_1252() {
    let mut b = Browser::new((480.0, 272.0));
    let mut c = Client::new(Site);
    go(&mut b, &mut c, "http://chiaro.test/");
    let e = b.tab().current().unwrap();
    assert_eq!(e.security, Security::Insecure);
    assert!(e.security.warn());
    assert!(b.tab().page.as_ref().unwrap().text().contains("caffè"));
    // Redirect da https a http: declassamento segnalato.
    go(&mut b, &mut c, "https://sicuro.test/vecchio");
    assert_eq!(b.tab().current().unwrap().security, Security::Downgraded);
}

#[test]
fn certificate_error_blocks_page_and_transport_error_offers_http_explicitly() {
    let mut b = Browser::new((480.0, 272.0));
    let mut c = Client::new(Site);
    go(&mut b, &mut c, "falso.test");
    let e = b.tab().current().unwrap();
    assert_eq!(e.security, Security::CertificateError);
    assert!(b.tab().page.as_ref().unwrap().text().contains("certificato"));
    go(&mut b, &mut c, "giu.test");
    let p = b.tab().page.as_ref().unwrap();
    assert!(p.links.iter().any(|l| l.href == "http://giu.test/"), "http solo come scelta esplicita");
}

#[test]
fn back_forward_click_scroll_and_bookmarks() {
    let mut b = Browser::new((480.0, 272.0));
    let mut c = Client::new(Site);
    go(&mut b, &mut c, "sicuro.test");
    // Clic sul collegamento "due".
    let link = b.tab().page.as_ref().unwrap().links[0].clone();
    assert!(b.click(&mut c, &M, link.rect.x + 1.0, link.rect.y + 1.0));
    assert_eq!(b.tab().current().unwrap().title, "Due");
    // Pagina lunga: scorrimento limitato all'altezza del documento.
    b.scroll_by(1e9);
    let max = b.scroll();
    assert!(max > 0.0);
    b.page_up();
    assert!(b.scroll() < max);
    assert!(b.toggle_bookmark());
    assert!(b.is_bookmarked());
    assert!(b.back(&M));
    assert_eq!(b.tab().current().unwrap().title, "Sicuro");
    assert!(!b.back(&M));
    assert!(b.forward(&M));
    assert_eq!(b.tab().address, "https://sicuro.test/due");
    // La pagina iniziale elenca i segnalibri; la cronologia le visite.
    go(&mut b, &mut c, "about:home");
    assert!(b.tab().page.as_ref().unwrap().text().contains("Due"));
    go(&mut b, &mut c, "about:history");
    let t = b.tab().page.as_ref().unwrap().text();
    assert!(t.contains("Sicuro") && t.contains("Due"));
    assert!(!b.tab().can_forward());
}

#[test]
fn tabs_are_independent_and_resize_relayouts() {
    let mut b = Browser::new((480.0, 272.0));
    let mut c = Client::new(Site);
    go(&mut b, &mut c, "sicuro.test");
    b.new_tab();
    assert!(b.tab().current().is_none());
    assert_eq!(b.tab().title(), "Nuova scheda");
    go(&mut b, &mut c, "http://chiaro.test");
    assert_eq!(b.tabs.len(), 2);
    b.select_tab(0);
    assert_eq!(b.tab().title(), "Sicuro");
    b.close_tab(0);
    assert_eq!(b.tab().title(), "Chiaro");
    b.close_tab(0);
    assert_eq!(b.tabs.len(), 1, "resta sempre una scheda");
    go(&mut b, &mut c, "sicuro.test");
    let h1 = b.tab().page.as_ref().unwrap().height;
    b.resize((1920.0, 1080.0), &M);
    assert!(b.tab().page.as_ref().unwrap().height >= 1080.0 && h1 >= 272.0);
}

#[test]
fn search_without_engine_shows_message() {
    let mut b = Browser::new((480.0, 272.0));
    let mut c = Client::new(Site);
    go(&mut b, &mut c, "parole a caso");
    assert!(b.tab().page.as_ref().unwrap().text().contains("motore"));
    let _ = Url::parse("https://x/");
}

#[test]
fn fragment_links_scroll_to_anchor_without_network() {
    let mut b = Browser::new((480.0, 272.0));
    let mut c = Client::new(Site);
    // Caricamento diretto con frammento: si apre già scorsa all'ancora.
    go(&mut b, &mut c, "sicuro.test/ancore#fine");
    let target = b.tab().page.as_ref().unwrap().anchor_y("fine").unwrap();
    assert!(target > 272.0);
    assert_eq!(b.scroll(), target);
    // Torna su, poi clic sul link interno: stesso documento, nuova voce, scorrimento all'ancora.
    go(&mut b, &mut c, "sicuro.test/ancore");
    assert_eq!(b.scroll(), 0.0);
    let n = b.tab().entries.len();
    let link = b.tab().page.as_ref().unwrap().links[0].clone();
    assert!(link.href.ends_with("#fine"));
    assert!(b.click(&mut c, &M, link.rect.x + 1.0, link.rect.y + 1.0));
    assert_eq!(b.tab().entries.len(), n + 1);
    assert_eq!(b.scroll(), target);
    // Frammento inesistente: nessuno scorrimento.
    go(&mut b, &mut c, "https://sicuro.test/ancore#manca");
    assert_eq!(b.scroll(), 0.0);
}

#[test]
fn script_eseguiti_e_pagina_aggiornata() {
    let mut b = Browser::new((480.0, 272.0));
    let mut c = Client::new(Site);
    go(&mut b, &mut c, "https://script.test");
    assert_eq!(b.console, ["ciao"]);
    let e = b.tab().current().unwrap();
    assert!(e.source.contains("<p id=\"p\">JS</p>"), "{}", e.source);
    let mut b2 = Browser::new((480.0, 272.0));
    b2.scripts = false;
    go(&mut b2, &mut c, "https://script.test");
    assert!(b2.tab().current().unwrap().source.contains("<p id=p>x</p>") || b2.tab().current().unwrap().source.contains("x</p>"));
}

#[test]
fn script_enormi_saltati() {
    let mut b = Browser::new((480.0, 272.0));
    let mut c = Client::new(Site);
    go(&mut b, &mut c, "https://grosso.test");
    assert!(!b.tab().current().unwrap().source.contains("ESEGUITO"));
}

#[test]
fn lettura_schede_private_e_percorso() {
    let mut b = Browser::new((480.0, 272.0));
    let mut c = Client::new(Site);
    go(&mut b, &mut c, "https://sicuro.test");
    assert!(!b.toggle_reader(&M), "una pagina di una riga non ha testo da leggere");
    // scheda privata: la cronologia non cresce e il percorso passa al connettore
    let n = b.history.len();
    let i = b.new_private_tab();
    b.tabs[i].route = 7;
    go(&mut b, &mut c, "https://sicuro.test/due");
    assert_eq!(b.history.len(), n);
    assert_eq!(c.route, 7);
    b.close_tab(i);
    assert!(b.private_cookies.is_none());
}

#[test]
fn pagina_viva_clic_campi_e_moduli() {
    let mut b = Browser::new((800.0, 600.0));
    let mut c = Client::new(Site);
    go(&mut b, &mut c, "https://vivo.test");
    let hit = |b: &Browser, id: &str| {
        let src = &b.tab().current().unwrap().source;
        let i = src.find(&format!("id=\"{id}\"")).unwrap();
        let k = i + src[i..].find("data-hk=\"").unwrap() + 9;
        let n = &src[k..k + src[k..].find('"').unwrap()];
        let l = b.tab().page.as_ref().unwrap().links.iter().find(|l| l.href == format!("hk:{n}")).expect("zona cliccabile").clone();
        (l.rect.x + 1.0, l.rect.y + 1.0)
    };
    // Clic sul pulsante: l'ascoltatore dello script cambia la pagina, che si ridisegna.
    for _ in 0..2 {
        let (x, y) = hit(&b, "b");
        assert!(b.click(&mut c, &M, x, y));
    }
    assert!(b.tab().page.as_ref().unwrap().text().contains('2'));
    // Campo: fuoco, testo (con cancellazione), casella, invio GET con la query.
    let (x, y) = hit(&b, "q");
    b.click(&mut c, &M, x, y);
    assert!(b.type_text(&M, "ciao mondox\u{8}"));
    let src = b.tab().current().unwrap().source.clone();
    assert!(src.contains("value=\"ciao mondo\""), "{src}");
    let (x, y) = hit(&b, "s");
    b.click(&mut c, &M, x, y);
    assert_eq!(b.tab().current().unwrap().title, "q=ciao+mondo");
    // Modulo POST: corpo urlencoded.
    b.back(&M);
    go(&mut b, &mut c, "https://vivo.test");
    // Menu a tendina: opzioni, scelta, evento change e valore nel modulo.
    let src = b.tab().current().unwrap().source.clone();
    let i = src.find("id=\"l\"").unwrap();
    let k = i + src[i..].find("data-hk=\"").unwrap() + 9;
    let n: usize = src[k..k + src[k..].find('"').unwrap()].parse().unwrap();
    assert_eq!(b.options(n), Some((vec!["it".to_string(), "English".to_string()], 0)));
    b.choose(&M, n, 1);
    assert_eq!(b.options(n).unwrap().1, 1);
    assert!(b.tab().page.as_ref().unwrap().text().contains("cambiato"));
    let l = b.tab().page.as_ref().unwrap().links.iter().filter(|l| l.href.starts_with("hk:")).last().unwrap().clone();
    b.click(&mut c, &M, l.rect.x + 1.0, l.rect.y + 1.0);
    assert_eq!(b.tab().current().unwrap().title, "POST u=ivan&l=en");
}

#[test]
fn fetch_con_la_rete_del_browser() {
    let mut b = Browser::new((800.0, 600.0));
    let mut c = Client::new(Site);
    go(&mut b, &mut c, "https://vivo.test/f");
    assert!(b.tab().page.as_ref().unwrap().text().contains("n=7"), "{:?}", b.console);
    let l = b.tab().page.as_ref().unwrap().links.iter().find(|l| l.href.starts_with("hk:")).unwrap().clone();
    b.click(&mut c, &M, l.rect.x + 1.0, l.rect.y + 1.0);
    assert!(b.tab().page.as_ref().unwrap().text().contains("200 ciao"), "{:?} {}", b.console, b.tab().page.as_ref().unwrap().text());
}

#[test]
fn la_scheda_dorme_e_si_risveglia() {
    let mut b = Browser::new((480.0, 272.0));
    let mut c = Client::new(Site);
    go(&mut b, &mut c, "sicuro.test");
    assert!(!b.asleep());
    assert!(b.nap() && !b.nap(), "la seconda volta non c'è più niente da liberare");
    assert!(b.asleep() && b.tab().page.is_none());
    assert_eq!(b.tab().title(), "Sicuro", "indirizzo e titolo restano");
    b.reload(&mut c, &M);
    assert!(!b.asleep() && b.tab().page.is_some());
    assert_eq!(b.tab().entries.len(), 1, "il risveglio non aggiunge voci");
}

#[test]
fn un_file_si_scarica_e_la_pagina_resta() {
    let mut b = Browser::new((480.0, 272.0));
    let mut c = Client::new(Site);
    go(&mut b, &mut c, "sicuro.test");
    go(&mut b, &mut c, "https://sicuro.test/doc/manuale.pdf");
    assert_eq!(b.tab().title(), "Sicuro", "la scheda resta sulla pagina");
    assert_eq!(b.tab().entries.len(), 1);
    let d = b.downloads.pop().unwrap();
    assert_eq!((d.name.as_str(), d.ctype.as_str(), d.body.as_slice()), ("manuale.pdf", "application/pdf", &b"%PDF-1.4"[..]));
}

#[test]
fn xmlhttprequest_sopra_fetch() {
    let mut b = Browser::new((480.0, 272.0));
    let mut c = Client::new(Site);
    go(&mut b, &mut c, "https://vivo.test/x");
    b.pump(&mut c, &M);
    assert!(b.tab().page.as_ref().unwrap().text().contains("xhr 200 7"), "{}", b.tab().page.as_ref().unwrap().text());
}

#[test]
fn un_file_parte_col_modulo_multipart() {
    let mut b = Browser::new((480.0, 272.0));
    let mut c = Client::new(Site);
    go(&mut b, &mut c, "https://vivo.test/su");
    let id = |b: &Browser, name: &str| {
        let src = &b.tab().current().unwrap().source;
        let i = src.find(&format!("id=\"{name}\"")).unwrap();
        let k = i + src[i..].find("data-hk=\"").unwrap() + 9;
        src[k..k + src[k..].find('"').unwrap()].parse::<usize>().unwrap()
    };
    let f = id(&b, "f");
    assert!(b.is_file_input(f) && !b.is_file_input(id(&b, "s")));
    b.attach(&M, f, "nota.txt", b"riga uno".to_vec());
    assert!(b.tab().page.as_ref().unwrap().text().contains("nota.txt"));
    let s = id(&b, "s");
    b.activate(&mut c, &M, s);
    assert_eq!(b.tab().current().unwrap().title, "multipart true");
}

#[test]
fn svg_in_linea_disegnato_nella_pagina() {
    let mut b = Browser::new((480.0, 272.0));
    let mut c = Client::new(Site);
    go(&mut b, &mut c, "icona.test");
    let page = b.tab().page.as_ref().unwrap();
    let r = page.items.iter().find_map(|i| match i { web::layout::Item::Vector { rect, .. } => Some(*rect), _ => None }).expect("icona");
    assert_eq!((r.w, r.h), (20.0, 10.0));
}

#[test]
fn svg_prende_colore_e_fill_dal_foglio() {
    let mut b = Browser::new((480.0, 272.0));
    let mut c = Client::new(Site);
    go(&mut b, &mut c, "tinta.test");
    let page = b.tab().page.as_ref().unwrap();
    let px: Vec<u32> = page.items.iter().filter_map(|i| match i { web::layout::Item::Vector { svg, .. } => Some(svg.paint((2.0, 2.0), (0, 0), 2, 2, 0.0)[3]), _ => None }).collect();
    assert_eq!(px, [0xffff0000, 0xff0000ff]);
}

#[test]
fn icone_prese_da_un_altro_file() {
    let mut b = Browser::new((480.0, 272.0));
    let mut c = Client::new(Site);
    go(&mut b, &mut c, "fogli.test");
    let page = b.tab().page.as_ref().unwrap();
    let svg = page.items.iter().find_map(|i| match i { web::layout::Item::Vector { svg, .. } => Some(svg.clone()), _ => None }).expect("icona");
    let px = svg.paint((20.0, 20.0), (0, 0), 20, 20, 0.0);
    // Il colore viene da dove sta il `<use>`, la classe dal suo foglio.
    assert_eq!((px[10 * 20 + 5], px[10 * 20 + 15], px[5]), (0xffff0000, 0xff00ff00, 0));
}

#[test]
fn video_webm_parte_col_clic_e_avanza() {
    let mut b = Browser::new((480.0, 272.0));
    let mut c = Client::new(Site);
    go(&mut b, &mut c, "video.test");
    assert_eq!(b.videos.len(), 2, "src e <source> WebM");
    let page = b.tab().page.as_ref().unwrap();
    let r = page.items.iter().find_map(|i| match i { web::layout::Item::Image { rect, src: Some(s), .. } if s.ends_with("v.webm") => Some(*rect), _ => None }).expect("fotogramma");
    assert_eq!((r.w, r.h), (64.0, 48.0));
    let shown = |b: &Browser| b.tab().current().unwrap().images.find("https://video.test/v.webm").unwrap().1.clone();
    let first = shown(&b);
    assert!(!b.play(300), "fermo prima del clic");
    assert!(b.click(&mut c, &M, r.x + 5.0, r.y + 5.0));
    assert!(b.play(300));
    assert!(shown(&b) != first);
}

/// Lasciando la pagina i suoi video si chiudono; tornando si riaprono, scaricati di nuovo, al punto in cui erano.
#[test]
fn i_video_della_pagina_lasciata_si_chiudono() {
    let mut b = Browser::new((480.0, 272.0));
    let mut c = Client::new(Site);
    go(&mut b, &mut c, "video.test");
    let src = "https://video.test/v.webm";
    assert!(b.videos.iter().all(|v| v.1.resting()), "aperti ma fermi: il decoder riposa");
    assert!(b.toggle_video(src) && b.play(300));
    let shown = |b: &Browser| b.tab().current().unwrap().images.find(src).unwrap().1.clone();
    let (at, last) = (b.videos.iter().map(|v| v.1.pos).max().unwrap(), shown(&b));
    // Un'ancora non cambia pagina: il video va avanti.
    go(&mut b, &mut c, "https://video.test/#giu");
    assert!(b.videos.len() == 2 && b.play(100));
    b.back(&M);
    assert!(b.videos.len() == 2 && !b.videos_left());

    go(&mut b, &mut c, "sicuro.test");
    assert!(b.videos.is_empty() && !b.videos_left());
    b.back(&M);
    assert!(b.videos.is_empty() && b.videos_left());
    assert!(shown(&b) == last, "resta l'ultimo fotogramma visto");
    b.wake_videos(&mut c, &M);
    assert!(!b.videos_left() && b.videos.iter().any(|v| v.1.pos == at + 100 && !v.1.playing));
    assert!(b.toggle_video(src) && (0..50).any(|_| b.play(1)));
    assert!(b.videos.iter().any(|v| v.1.pos == at + 101), "riparte da dov'era");

    // Anche da un'altra scheda.
    b.new_tab();
    assert!(b.videos.is_empty());
    b.select_tab(0);
    assert!(b.videos_left());
    b.close_tab(0);
    assert!(!b.videos_left());
}

/// Il decoder spento e riacceso torna allo stesso fotogramma.
#[test]
fn un_video_che_riposa_riprende_dallo_stesso_punto() {
    let mut b = Browser::new((480.0, 272.0));
    let mut c = Client::new(Site);
    go(&mut b, &mut c, "video.test");
    let src = "https://video.test/v.webm";
    assert!(b.toggle_video(src) && b.play(500));
    let shown = |b: &Browser| b.tab().current().unwrap().images.find(src).unwrap().1.clone();
    (0..20).for_each(|_| drop(b.play(1)));
    let before = shown(&b);
    b.rest_videos();
    assert!(b.videos.iter().all(|v| v.1.resting()) && b.suona().is_none());
    (0..20).for_each(|_| drop(b.play(0)));
    assert!(b.videos.iter().any(|v| !v.1.resting()));
    assert!(shown(&b) == before);
}
