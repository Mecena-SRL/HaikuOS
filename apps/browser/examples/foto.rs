//! Foto di pagine vere, senza scrivania: `cargo run --release --example foto -- CARTELLA URL…`
//! scrive un PPM per indirizzo e i tempi. Variabili: `W`, `H` (px CSS, 1280×800), `ZOOM`,
//! `SCROLL` (px CSS), `T` (ms che la pagina vive prima della foto, 1000), `TUTTA=1` (la pagina intera),
//! `SALVA=1` (accanto alla foto anche la pagina, i fogli di stile, i comandi di disegno e i riquadri degli elementi),
//! `RETE=1` (elenca le richieste), `JS=espressione` (ne scrive il valore, a pagina viva).
use haiku_browser::faces::SYSTEM;
use haiku_browser::surface::RgbSurface;
use haiku_browser::view::Painter;
use haiku_gui::layout::Rect;
use std::io::Write;
use std::process::{Command, Stdio};
use std::time::Instant;
use web::browser::Browser;
use web::http::{Client, Connector, HttpError, Stream};
use web::layout::View;

/// La richiesta scritta dal motore la manda `curl` (TLS e proxy dell'ambiente).
struct Curl(String, Vec<u8>, usize);

impl Stream for Curl {
    fn write_all(&mut self, req: &[u8]) -> Result<(), HttpError> {
        let err = |e: std::io::Error| HttpError::Transport(e.to_string());
        let i = req.windows(4).position(|w| w == b"\r\n\r\n").map_or(req.len(), |i| i + 4);
        let head = String::from_utf8_lossy(&req[..i]).into_owned();
        let mut lines = head.trim_end().lines();
        let mut first = lines.next().unwrap_or("").split(' ');
        let (method, path) = (first.next().unwrap_or("GET"), first.next().unwrap_or("/"));
        let mut cmd = Command::new("curl");
        cmd.args(["-s", "-i", "--raw", "--http1.1", "--max-time", "20", "-X", method]);
        for l in lines.filter(|l| !l.to_ascii_lowercase().starts_with("host:")) {
            cmd.args(["-H", l]);
        }
        if i < req.len() {
            cmd.args(["--data-binary", "@-"]);
        }
        let mut ch = cmd.arg(format!("{}{path}", self.0)).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().map_err(err)?;
        let _ = ch.stdin.take().unwrap().write_all(&req[i..]);
        let mut out = ch.wait_with_output().map_err(err)?.stdout;
        // Il proxy antepone la sua risposta al CONNECT.
        while out.starts_with(b"HTTP/1.1 200 Connection") || out.starts_with(b"HTTP/1.0 200 Connection") {
            let i = out.windows(4).position(|w| w == b"\r\n\r\n").map_or(out.len(), |i| i + 4);
            out.drain(..i);
        }
        if out.is_empty() {
            return Err(HttpError::Transport("nessuna risposta".into()));
        }
        if std::env::var("RETE").is_ok() {
            eprintln!("  {method} {}{path:.200} {} byte, {}", self.0, out.len(), String::from_utf8_lossy(&out[..out.len().min(80)]).lines().next().unwrap_or(""));
        }
        (self.1, self.2) = (out, 0);
        Ok(())
    }

    fn read(&mut self, b: &mut [u8]) -> Result<usize, HttpError> {
        let n = b.len().min(self.1.len() - self.2);
        b[..n].copy_from_slice(&self.1[self.2..self.2 + n]);
        self.2 += n;
        Ok(n)
    }
}

struct Net;

impl Connector for Net {
    fn connect(&mut self, host: &str, port: u16, tls: bool) -> Result<Box<dyn Stream>, HttpError> {
        let p = if port == 443 || port == 80 { String::new() } else { format!(":{port}") };
        Ok(Box::new(Curl(format!("{}://{host}{p}", if tls { "https" } else { "http" }), Vec::new(), 0)))
    }
}

fn var(k: &str, or: f32) -> f32 {
    std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(or)
}

fn main() {
    let mut a = std::env::args().skip(1);
    let dir = a.next().expect("cartella");
    let (w, h, z) = (var("W", 1280.0), var("H", 800.0), var("ZOOM", 1.0));
    let ms = |t: Instant| t.elapsed().as_micros() as f32 / 1000.0;
    for url in a {
        let mut b = Browser::new((w, h), &SYSTEM);
        let mut net = Client::new(Net).with_policies();
        let t = Instant::now();
        b.now = std::time::UNIX_EPOCH.elapsed().unwrap().as_millis() as f64;
        // come nel sistema: uno script che non finisce mai si ferma
        b.setup = Some(|it| it.time = Some(|| std::time::UNIX_EPOCH.elapsed().unwrap().as_millis() as f64));
        b.tabs[0].address = url.clone();
        b.submit_address(&mut net);
        b.settle(&mut net, var("T", 1000.0) as f64);
        let load = ms(t);
        let Some(tall) = b.layout().map(|p| p.height.min(6000.0)) else { continue };
        let whole = std::env::var("TUTTA").is_ok();
        // si scorre tutta: molte cose arrivano solo quando si vedono
        for _ in 0..if whole { (tall / h) as usize } else { 0 } {
            b.scroll_by(h);
            b.settle(&mut net, 100.0);
        }
        b.scroll_by(if whole { -1e9 } else { var("SCROLL", 0.0) });
        b.settle(&mut net, 300.0);
        let t = Instant::now();
        b.page_mut().unwrap().host.touch();
        b.page_mut().unwrap().host.layout();
        let again = ms(t);
        for l in b.console.iter().take(12) {
            eprintln!("  {l:.200}");
        }
        if let Ok(js) = std::env::var("JS") {
            let it = b.page_mut().unwrap();
            let v = it.eval_source(&js).map(|v| it.inspect(&v, 3));
            eprintln!("  {}", v.unwrap_or_else(|e| e));
        }
        let (it, page) = (b.page().unwrap(), b.layout().unwrap());
        let h = if whole { page.height.min(6000.0) } else { h };
        let (pw, ph) = ((w * z) as i32, (h * z) as i32);
        let mut px = vec![0u32; (pw * ph) as usize];
        let mut p = Painter::default();
        let view = View { height: h, off: true, ..b.view() };
        let mut shots = [0.0; 2];
        for s in &mut shots {
            let t = Instant::now();
            p.page(&mut RgbSurface::new(&mut px, pw, ph), page, Some(&it.host.show.images), Rect::new(0, 0, pw, ph), &view, z);
            *s = ms(t);
        }
        let name: String = url.trim_start_matches("https://").trim_start_matches("http://").chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
        let save = |ext: &str, data: Vec<u8>| std::fs::write(format!("{dir}/{name:.80}.{ext}"), data).unwrap();
        let mut out = format!("P6\n{pw} {ph}\n255\n").into_bytes();
        out.extend(px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]));
        save("ppm", out);
        if let Some(e) = b.tab().current().filter(|_| std::env::var("SALVA").is_ok()) {
            save("html", e.source.clone().unwrap_or_default().into_bytes());
            let doc = &it.host.doc;
            let sheets = doc.descendants(0).into_iter().filter(|n| doc.element(*n).is_some_and(|e| matches!(&*e.name, "style" | "link"))).filter_map(|n| it.host.sheet_text(n));
            save("css", sheets.map(|s| format!("{s}\n")).collect::<String>().into_bytes());
            save("txt", page.items.iter().map(|i| format!("{:.600}\n", format!("{i:?}"))).collect::<String>().into_bytes());
        }
        // il picco di memoria di tutto il programma, dove il sistema lo dice
        let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
        let peak = status.lines().find_map(|l| l.strip_prefix("VmHWM:")?.trim().split(' ').next()?.parse::<u32>().ok()).unwrap_or(0) / 1024;
        println!("{url}: caricata {load:.0} ms, disposta {again:.1} ms, disegnata {:.1} e poi {:.1} ms, {} comandi, {}x{}, picco {peak} MB", shots[0], shots[1], page.items.len(), page.width, page.height);
        if std::env::var("SALVA").is_ok() {
            let it = b.page_mut().unwrap();
            let mut boxes = String::new();
            for n in it.host.doc.descendants(0).collect::<Vec<_>>() {
                let r = it.rect(n);
                let Some(e) = it.host.doc.element(n) else { continue };
                boxes += &format!("{}#{}.{} {} {} {} {}\n", e.name, e.id().unwrap_or(""), e.attr("class").unwrap_or("").replace(char::is_whitespace, "."), r[0], r[1], r[2], r[3]);
            }
            save("box", boxes.into_bytes());
        }
    }
}
