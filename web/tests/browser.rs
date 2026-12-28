//! Browser senza interfaccia: navigazione, sicurezza, schede, segnalibri, scorrimento e clic,
//! con un connettore finto che serve pagine da una tabella.

mod comune;

use web::browser::{Browser, Security};
use web::dom::NodeId;
use web::host::input::{Act, Ask, Mods};
use web::http::{Client, Connector, HttpError, Stream};
use web::layout::{ApproxMeasure, Item};
use web::mem::{Free, Meter};
use core::sync::atomic::AtomicUsize;

struct Site;

thread_local! {
    /// Il percorso dell'ultimo collegamento aperto.
    static ROUTE: core::cell::Cell<u32> = const { core::cell::Cell::new(0) };
}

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
            ("grosso.test", "/" | "/funzione") => (200, "text/html", format!("<title>G</title><p id=p>x</p><script src={}.js></script>", if path == "/" { "/b" } else { &path })),
            ("grosso.test", "/b.js") => (200, "text/javascript", format!("document.getElementById('p').textContent = 'ESEGUITO'; //{}", "x".repeat(7 << 20))),
            ("grosso.test", "/funzione.js") => (200, "text/javascript", format!("function mai() {{ //{}\n }} document.getElementById('p').textContent = 'ESEGUITO'", "x".repeat(7 << 20))),
            ("icona.test", "/") => (200, "text/html", "<title>I</title><p><svg width=20 height=10 viewBox='0 0 2 1'><rect width=2 height=1 fill='#00f'/></svg></p>".into()),
            ("fogli.test", "/") => (200, "text/html", "<title>F</title><p style='color:#f00'><svg width=20 height=20 fill=currentColor><use href='/icone.svg#a'/></svg><svg width=20 height=20><use href='http://altri.test/x.svg#a'/></svg></p>".into()),
            ("fogli.test", "/icone.svg") => (200, "image/svg+xml", "<?xml version='1.0'?><svg xmlns='http://www.w3.org/2000/svg'><style>.b{fill:lime}</style><symbol id='a' viewBox='0 0 2 1'><path d='M0 0h1v1H0z'/><path class='b' d='M1 0h1v1H1z'/></symbol></svg>".into()),
            ("altri.test", _) => panic!("i disegni di un'altra origine non si scaricano"),
            ("tinta.test", "/") => (200, "text/html", "<title>T</title><style>p{color:#f00}.l{fill:#00f}</style><p><svg width=2 height=2><rect width=2 height=2 fill=currentColor /></svg><svg class=l fill=none width=2 height=2><rect width=2 height=2 /></svg></p>".into()),
            ("storia.test", "/") => (200, "text/html", "<title>S0</title><p id=p>0</p><script>onpopstate = (e) => { document.getElementById('p').textContent = JSON.stringify(e.state); document.title = 'S' + (e.state?.n ?? 0) }; onpageshow = (e) => console.log('mostrata', e.persisted); onpagehide = () => console.log('via'); document.onvisibilitychange = () => console.log(document.visibilityState); let k = 7</script>".into()),
            ("biscotti.test", "/") => (200, "text/html", "<title>B</title><script>document.cookie = 'mio=1'; document.cookie = 'segreto=9'; setTimeout(() => console.log(document.cookie), 40)</script>".into()),
            ("biscotti.test", "/vedi") => (200, "text/html", format!("<title>{}</title>", line.lines().find_map(|l| l.strip_prefix("Cookie: ")).unwrap_or("niente"))),
            ("biscotti.test", "/dati") => (200, "application/json", "{\"n\": 7}".into()),
            ("aperto.test", _) => (200, "text/plain", format!("origine {}", line.lines().find_map(|l| l.strip_prefix("Origin: ")).unwrap_or("nessuna"))),
            ("altro.test", "/") => (200, "text/html", "<title>A</title><script>(async () => { const r = []; for (const u of ['https://biscotti.test/dati', 'https://aperto.test/x', 'http://aperto.test/x']) r.push(await fetch(u).then((r) => r.text() , (e) => e.message)); r.push(await fetch('https://aperto.test/put', { method: 'PUT', headers: { 'x-a': '1' } }).then((r) => r.text(), (e) => e.message)); console.log(r.join(' | ')) })()</script><a id=a href=https://biscotti.test/vedi>vai</a>".into()),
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
        let extra = match host.as_str() {
            _ if status == 301 => "Location: http://chiaro.test/\r\n",
            "biscotti.test" if path == "/" => "Set-Cookie: segreto=1; HttpOnly; Path=/; SameSite=Lax\r\nSet-Cookie: stretto=1; SameSite=Strict; Path=/\r\n",
            "aperto.test" if line.starts_with("OPTIONS") => "Access-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: PUT\r\nAccess-Control-Allow-Headers: x-a\r\n",
            "aperto.test" => "Access-Control-Allow-Origin: *\r\n",
            _ => "",
        };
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
    fn connect_via(&mut self, route: u32, host: &str, port: u16, tls: bool) -> Result<Box<dyn Stream>, HttpError> {
        ROUTE.set(route);
        self.connect(host, port, tls)
    }
}

const M: ApproxMeasure = ApproxMeasure;

fn nuovo() -> (Browser, Client<Site>) {
    (Browser::new((480.0, 272.0), &M), Client::new(Site))
}
fn go(b: &mut Browser, c: &mut Client<Site>, text: &str) {
    b.tabs[b.active].address = text.to_string();
    b.submit_address(c);
    b.settle(c, 50.0);
}
fn testo(b: &Browser) -> String {
    b.layout().unwrap().text()
}
fn titolo(b: &Browser) -> &str {
    &b.tab().current().unwrap().title
}
fn id(b: &Browser, name: &str) -> NodeId {
    b.page().unwrap().host.by_id(name).unwrap()
}
fn clic(b: &mut Browser, c: &mut Client<Site>, x: f32, y: f32) {
    for a in [Act::Down(x as f64, y as f64, 0), Act::Up(x as f64, y as f64, 0)] {
        b.input(a, Mods::default());
    }
    b.settle(c, 50.0);
}
/// Clic al centro di un elemento.
fn premi(b: &mut Browser, c: &mut Client<Site>, n: NodeId) {
    let r = b.page_mut().unwrap().rect(n);
    clic(b, c, (r[0] + r[2] / 2.0) as f32, (r[1] + r[3] / 2.0) as f32);
}
fn collegamento(b: &Browser) -> (f32, f32) {
    let r = b.layout().unwrap().links[0].rect;
    (r.x + 1.0, r.y + 1.0 - b.scroll())
}

#[test]
fn https_page_with_stylesheet_and_mixed_content_blocked() {
    let (mut b, mut c) = nuovo();
    go(&mut b, &mut c, "sicuro.test");
    let e = b.tab().current().unwrap();
    assert_eq!(e.url, "https://sicuro.test/");
    assert_eq!(e.title, "Sicuro");
    assert_eq!(e.security, Security::Secure);
    // il foglio https colora il testo; quello http non si scarica (il sito finto andrebbe in panico)
    assert!(b.layout().unwrap().items.iter().any(|i| matches!(i, Item::Text { color, .. } if *color == web::css::values::Color::rgb(1, 2, 3))));
}

#[test]
fn http_is_flagged_insecure_and_decoded_from_1252() {
    let (mut b, mut c) = nuovo();
    go(&mut b, &mut c, "http://chiaro.test/");
    let e = b.tab().current().unwrap();
    assert_eq!(e.security, Security::Insecure);
    assert!(e.security.warn());
    assert!(testo(&b).contains("caffè"));
    // Redirect da https a http: declassamento segnalato.
    go(&mut b, &mut c, "https://sicuro.test/vecchio");
    assert_eq!(b.tab().current().unwrap().security, Security::Downgraded);
}

#[test]
fn certificate_error_blocks_page_and_transport_error_offers_http_explicitly() {
    let (mut b, mut c) = nuovo();
    go(&mut b, &mut c, "falso.test");
    assert_eq!(b.tab().current().unwrap().security, Security::CertificateError);
    assert!(testo(&b).contains("certificato"));
    go(&mut b, &mut c, "giu.test");
    assert!(b.layout().unwrap().hrefs.iter().any(|h| h == "http://giu.test/"), "http solo come scelta esplicita");
}

#[test]
fn back_forward_click_scroll_and_bookmarks() {
    let (mut b, mut c) = nuovo();
    go(&mut b, &mut c, "sicuro.test");
    let (x, y) = collegamento(&b);
    clic(&mut b, &mut c, x, y);
    assert_eq!(titolo(&b), "Due");
    // Pagina lunga: scorrimento limitato all'altezza del documento.
    b.scroll_by(1e9);
    let max = b.scroll();
    assert!(max > 0.0);
    b.input(Act::Key("PageUp"), Mods::default());
    assert!(b.scroll() < max);
    b.scroll_by(1e9);
    assert!(b.toggle_bookmark());
    assert!(b.is_bookmarked());
    assert!(b.back(&mut c));
    b.settle(&mut c, 20.0);
    assert_eq!(titolo(&b), "Sicuro");
    assert!(!b.back(&mut c));
    assert!(b.forward(&mut c));
    b.settle(&mut c, 20.0);
    assert_eq!((b.tab().address.as_str(), b.scroll()), ("https://sicuro.test/due", max), "torna dov'era");
    // La pagina iniziale elenca i segnalibri; la cronologia le visite.
    go(&mut b, &mut c, "about:home");
    assert!(testo(&b).contains("Due"));
    go(&mut b, &mut c, "about:history");
    let t = testo(&b);
    assert!(t.contains("Sicuro") && t.contains("Due"));
    assert!(!b.tab().can_forward());
}

#[test]
fn tabs_are_independent_and_resize_relayouts() {
    let (mut b, mut c) = nuovo();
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
    let h1 = b.layout().unwrap().height;
    b.viewport = (1920.0, 1080.0);
    b.settle(&mut c, 20.0);
    assert!(b.layout().unwrap().height >= 1080.0 && h1 >= 272.0);
}

#[test]
fn search_without_engine_shows_message() {
    let (mut b, mut c) = nuovo();
    go(&mut b, &mut c, "parole a caso");
    assert!(testo(&b).contains("motore"));
}

#[test]
fn fragment_links_scroll_to_anchor_without_network() {
    let (mut b, mut c) = nuovo();
    // Caricamento diretto con frammento: si apre già scorsa all'ancora.
    go(&mut b, &mut c, "sicuro.test/ancore#fine");
    let target = b.layout().unwrap().anchor_y("fine").unwrap();
    assert!(target > 272.0);
    assert_eq!(b.scroll(), target);
    // Torna su, poi clic sul link interno: stesso documento, nuova voce, scorrimento all'ancora.
    go(&mut b, &mut c, "sicuro.test/ancore");
    assert_eq!(b.scroll(), 0.0);
    let (n, sent) = (b.tab().entries.len(), c.sent);
    let (x, y) = collegamento(&b);
    clic(&mut b, &mut c, x, y);
    assert_eq!((b.tab().entries.len(), c.sent, b.scroll()), (n, sent, target));
    assert_eq!(b.tab().address, "https://sicuro.test/ancore#fine");
    assert!(b.tab().can_back() && b.back(&mut c));
    b.settle(&mut c, 20.0);
    assert_eq!((b.tab().address.as_str(), b.scroll()), ("https://sicuro.test/ancore", 0.0));
    // Frammento inesistente: nessuno scorrimento.
    go(&mut b, &mut c, "https://sicuro.test/ancore#manca");
    assert_eq!(b.scroll(), 0.0);
}

#[test]
fn script_eseguiti_e_pagina_aggiornata() {
    let (mut b, mut c) = nuovo();
    go(&mut b, &mut c, "https://script.test");
    assert_eq!(b.console, ["ciao"]);
    assert!(testo(&b).contains("JS"));
    let (mut b, mut c) = nuovo();
    b.scripts = false;
    go(&mut b, &mut c, "https://script.test");
    assert!(!testo(&b).contains("JS") && b.console.is_empty());
}

#[test]
fn programma_enorme() {
    // Con poca memoria libera non parte, e la pagina resta; una funzione che nessuno chiama non pesa.
    static POCA: AtomicUsize = AtomicUsize::new(60 << 20);
    for (poca, url, si) in [(false, "", true), (true, "", false), (true, "/funzione", true)] {
        let (mut b, mut c) = nuovo();
        b.setup = poca.then_some(|it| it.free = &POCA);
        go(&mut b, &mut c, &format!("https://grosso.test{url}"));
        assert_eq!(testo(&b).contains("ESEGUITO"), si);
        assert_eq!(b.console.iter().any(|r| r.contains("Out of memory")), !si, "{:?}", b.console);
    }
}

#[test]
fn lettura_schede_private_e_percorso() {
    let (mut b, mut c) = nuovo();
    go(&mut b, &mut c, "https://sicuro.test");
    assert!(!b.toggle_reader(), "una pagina di una riga non ha testo da leggere");
    // scheda privata: la cronologia non cresce e il percorso passa al connettore
    let n = b.history.len();
    let i = b.new_private_tab();
    b.tabs[i].route = 7;
    go(&mut b, &mut c, "https://sicuro.test/due");
    assert_eq!(b.history.len(), n);
    assert_eq!(ROUTE.get(), 7);
    b.close_tab(i);
    assert!(b.private_cookies.is_none());
}

#[test]
fn pagina_viva_clic_campi_e_moduli() {
    let (mut b, mut c) = nuovo();
    b.viewport = (800.0, 600.0);
    go(&mut b, &mut c, "https://vivo.test");
    // Clic sul pulsante: l'ascoltatore dello script cambia la pagina, che si ridisegna.
    for _ in 0..2 {
        let n = id(&b, "b");
        premi(&mut b, &mut c, n);
    }
    assert!(testo(&b).contains('2'));
    // Campo: fuoco, testo (con cancellazione), invio GET con la query.
    let q = id(&b, "q");
    premi(&mut b, &mut c, q);
    for k in "ciao mondox".chars().map(|k| k.to_string()).chain(["Backspace".into()]) {
        assert!(b.input(Act::Key(&k), Mods::default()));
    }
    assert_eq!(b.page().unwrap().host.doc.value(q), "ciao mondo");
    let s = id(&b, "s");
    premi(&mut b, &mut c, s);
    assert_eq!(titolo(&b), "q=ciao+mondo");
    // Indietro: la pagina è ancora viva, col testo scritto prima.
    assert!(b.back(&mut c));
    b.settle(&mut c, 20.0);
    assert_eq!(b.page().unwrap().host.doc.value(id(&b, "q")), "ciao mondo");
    // Menu a tendina: opzioni, scelta, evento change e valore nel modulo mandato in POST.
    let l = id(&b, "l");
    premi(&mut b, &mut c, l);
    assert!(matches!(b.page_mut().unwrap().host.ask.take(), Some(Ask::Menu(n)) if n == l));
    assert_eq!(b.menu(l), (vec![("it".to_string(), true), ("English".to_string(), true)], 0));
    b.pick(l, 1);
    b.settle(&mut c, 20.0);
    assert_eq!(b.menu(l).1, 1);
    assert!(testo(&b).contains("cambiato"));
    let entra = *b.page().unwrap().host.doc.find_all("button").last().unwrap();
    premi(&mut b, &mut c, entra);
    assert_eq!(titolo(&b), "POST u=ivan&l=en");
}

#[test]
fn fetch_con_la_rete_del_browser() {
    let (mut b, mut c) = nuovo();
    go(&mut b, &mut c, "https://vivo.test/f");
    assert!(testo(&b).contains("n=7"), "{:?}", b.console);
    let n = id(&b, "b");
    premi(&mut b, &mut c, n);
    assert!(testo(&b).contains("200 ciao"), "{:?} {}", b.console, testo(&b));
}

#[test]
fn la_scheda_dorme_e_si_risveglia() {
    let (mut b, mut c) = nuovo();
    go(&mut b, &mut c, "sicuro.test/due");
    b.scroll_by(300.0);
    assert!(!b.asleep());
    assert!(b.nap() && !b.nap(), "la seconda volta non c'è più niente da liberare");
    assert!(b.asleep() && b.page().is_none());
    assert_eq!(b.tab().title(), "Due", "indirizzo e titolo restano");
    let sent = c.sent;
    b.settle(&mut c, 50.0);
    assert!(!b.asleep() && b.page().is_some());
    assert_eq!((c.sent, b.scroll()), (sent, 300.0), "senza rete, e allo stesso punto");
    b.reload(&mut c);
    b.settle(&mut c, 50.0);
    assert_eq!((c.sent, b.scroll(), b.tab().entries.len()), (sent + 1, 300.0, 1), "la ricarica non aggiunge voci");
}

#[test]
fn un_file_si_scarica_e_la_pagina_resta() {
    let (mut b, mut c) = nuovo();
    go(&mut b, &mut c, "sicuro.test");
    go(&mut b, &mut c, "https://sicuro.test/doc/manuale.pdf");
    assert_eq!(b.tab().title(), "Sicuro", "la scheda resta sulla pagina");
    assert_eq!(b.tab().entries.len(), 1);
    let d = b.downloads.pop().unwrap();
    assert_eq!((d.name.as_str(), d.ctype.as_str(), d.body.as_slice()), ("manuale.pdf", "application/pdf", &b"%PDF-1.4"[..]));
}

#[test]
fn xmlhttprequest_sopra_fetch() {
    let (mut b, mut c) = nuovo();
    go(&mut b, &mut c, "https://vivo.test/x");
    assert!(testo(&b).contains("xhr 200 7"), "{}", testo(&b));
}

#[test]
fn un_file_parte_col_modulo_multipart() {
    let (mut b, mut c) = nuovo();
    go(&mut b, &mut c, "https://vivo.test/su");
    let f = id(&b, "f");
    premi(&mut b, &mut c, f);
    assert!(matches!(b.page_mut().unwrap().host.ask.take(), Some(Ask::File(n)) if n == f));
    b.attach(f, vec![("nota.txt".into(), "text/plain".into(), b"riga uno".to_vec())]);
    b.settle(&mut c, 20.0);
    assert!(testo(&b).contains("nota.txt"));
    let s = id(&b, "s");
    premi(&mut b, &mut c, s);
    assert_eq!(titolo(&b), "multipart true");
}

#[test]
fn cronologia_dentro_la_pagina_e_pagine_che_restano_vive() {
    let (mut b, mut c) = nuovo();
    go(&mut b, &mut c, "storia.test");
    b.page_mut().unwrap().eval_source("history.pushState({ n: 1 }, '', '/uno'); history.pushState({ n: 2 }, '', '/due'); k = 8").unwrap();
    b.settle(&mut c, 20.0);
    assert_eq!((b.tab().address.as_str(), b.tab().entries.len(), b.tab().can_forward()), ("https://storia.test/due", 1, false));
    assert!(b.back(&mut c));
    b.settle(&mut c, 20.0);
    assert_eq!((b.tab().address.as_str(), titolo(&b), b.tab().can_forward()), ("https://storia.test/uno", "S1", true));
    assert!(testo(&b).contains("{\"n\":1}"));
    // Da un'altra pagina si torna alla stessa, con le sue variabili.
    go(&mut b, &mut c, "sicuro.test");
    let n = b.tab().entries.len();
    b.console.clear();
    assert!(b.back(&mut c));
    b.settle(&mut c, 20.0);
    assert_eq!((n, b.console.join(",").as_str()), (2, "visible,mostrata true"));
    let it = b.page_mut().unwrap();
    assert_eq!(comune::eval(it, "k"), "8");
}

#[test]
fn cookie_degli_script_e_degli_altri_siti() {
    let (mut b, _) = nuovo();
    let mut c = Client::new(Site).with_policies();
    go(&mut b, &mut c, "biscotti.test");
    // uno script non vede e non cambia un cookie HttpOnly
    assert_eq!(b.console, ["stretto=1; mio=1"]);
    go(&mut b, &mut c, "biscotti.test/vedi");
    assert_eq!(titolo(&b), "segreto=1; stretto=1; mio=1");
    // da un altro sito: niente lettura senza permesso, niente http da una pagina https, permesso chiesto prima di una PUT
    go(&mut b, &mut c, "altro.test");
    assert_eq!(b.console, ["Failed to fetch | origine https://altro.test | Failed to fetch | origine https://altro.test"]);
    // e con un collegamento arrivano i cookie Lax, non quelli Strict
    let a = id(&b, "a");
    premi(&mut b, &mut c, a);
    assert_eq!(titolo(&b), "segreto=1; mio=1");
}

#[test]
fn svg_in_linea_disegnato_nella_pagina() {
    let (mut b, mut c) = nuovo();
    go(&mut b, &mut c, "icona.test");
    let r = b.layout().unwrap().items.iter().find_map(|i| match i { Item::Vector { rect, .. } => Some(*rect), _ => None }).expect("icona");
    assert_eq!((r.w, r.h), (20.0, 10.0));
}

#[test]
fn svg_prende_colore_e_fill_dal_foglio() {
    let (mut b, mut c) = nuovo();
    go(&mut b, &mut c, "tinta.test");
    let px: Vec<u32> = b.layout().unwrap().items.iter().filter_map(|i| match i { Item::Vector { svg, .. } => Some(svg.paint((2.0, 2.0), (0, 0), 2, 2, &Meter::new(Free::default(), 0)).unwrap()[3]), _ => None }).collect();
    assert_eq!(px, [0xffff0000, 0xff0000ff]);
}

#[test]
fn icone_prese_da_un_altro_file() {
    let (mut b, mut c) = nuovo();
    go(&mut b, &mut c, "fogli.test");
    let svg = b.layout().unwrap().items.iter().find_map(|i| match i { Item::Vector { svg, .. } => Some(svg.clone()), _ => None }).expect("icona");
    let px = svg.paint((20.0, 20.0), (0, 0), 20, 20, &Meter::new(Free::default(), 0)).unwrap();
    // Il colore viene da dove sta il `<use>`, la classe dal suo foglio.
    assert_eq!((px[10 * 20 + 5], px[10 * 20 + 15], px[5]), (0xffff0000, 0xff00ff00, 0));
}

#[test]
fn video_webm_parte_col_clic_e_avanza() {
    let (mut b, mut c) = nuovo();
    go(&mut b, &mut c, "video.test");
    assert_eq!(b.page().unwrap().host.media.len(), 2, "src e <source> WebM");
    let r = b.layout().unwrap().items.iter().find_map(|i| match i { Item::Image { rect, src: Some(_), .. } => Some(*rect), _ => None }).expect("fotogramma");
    assert_eq!((r.w, r.h), (64.0, 48.0));
    let pos = |b: &Browser| b.page().unwrap().host.media.values().next().unwrap().player.as_ref().unwrap().pos;
    b.settle(&mut c, 300.0);
    assert_eq!(pos(&b), 0, "fermo prima del clic");
    b.page_mut().unwrap().eval_source("document.querySelector('video').onclick = (e) => e.target.play()").unwrap();
    clic(&mut b, &mut c, r.x + 5.0, r.y + 5.0);
    b.settle(&mut c, 300.0);
    assert!(pos(&b) >= 200, "{}", pos(&b));
}

/// Lasciando la pagina i suoi filmati si chiudono; tornando si riaprono, scaricati di nuovo, al punto in cui erano.
#[test]
fn i_video_della_pagina_lasciata_si_chiudono() {
    let (mut b, mut c) = nuovo();
    go(&mut b, &mut c, "video.test");
    let first = |b: &Browser, e: usize| b.tabs[0].entries[e].live.as_ref().unwrap().host.media.values().next().unwrap().player.as_ref().map(|p| (p.pos, p.resting()));
    assert_eq!(first(&b, 0), Some((0, true)), "aperto ma fermo: il decoder riposa");
    b.page_mut().unwrap().eval_source("const v = document.querySelector('video'); v.muted = true; v.play()").unwrap();
    b.settle(&mut c, 300.0);
    let at = first(&b, 0).unwrap();
    assert!(at.0 >= 200 && !at.1, "{at:?}");
    go(&mut b, &mut c, "sicuro.test");
    assert_eq!(first(&b, 0), None);
    b.back(&mut c);
    b.settle(&mut c, 100.0);
    let new = first(&b, 0).unwrap();
    assert!((at.0..at.0 + 300).contains(&new.0) && !new.1, "{at:?} {new:?}");
    // dietro a un'altra scheda il decoder si spegne, e riparte da dov'era
    b.new_tab();
    b.settle(&mut c, 1100.0);
    assert!(first(&b, 0).unwrap().1);
    b.select_tab(0);
    b.settle(&mut c, 100.0);
    assert!(!first(&b, 0).unwrap().1);
}
