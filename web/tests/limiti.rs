//! Programmi e pagine fatti per finire la memoria, la pila o il tempo: si devono fermare da soli.
//!
//! Qui la memoria è in tutto quella del kernel: chi ne prende oltre, o scende troppo nella pila, fa cadere la prova.

use std::alloc::{GlobalAlloc, Layout, System};
use prisma::container::{mkv, mp4, Codec, Meta, Packet, Track};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use web::js::Interp;
use web::mem::Free;
use web::video::Player;

const TUTTA: usize = 160 << 20;
const PILA: usize = 8 << 20;
static LIBERI: AtomicUsize = AtomicUsize::new(TUTTA);

struct Conta;

unsafe impl GlobalAlloc for Conta {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if LIBERI.load(Relaxed) < l.size() {
            return core::ptr::null_mut();
        }
        LIBERI.fetch_sub(l.size(), Relaxed);
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        LIBERI.fetch_add(l.size(), Relaxed);
        unsafe { System.dealloc(p, l) }
    }
}

#[global_allocator]
static CONTA: Conta = Conta;

fn nuovo() -> Interp {
    let mut it = Interp::new();
    (it.free, it.max_steps, it.host.viewport) = (&LIBERI, 10_000_000, (1280.0, 800.0));
    it.set_stack(PILA - (2 << 20));
    it
}

/// Il valore di un'espressione, o il suo errore.
fn vale(it: &mut Interp, e: &str) -> String {
    match it.eval_source(e) {
        Ok(v) => it.to_str(&v).map_or(String::new(), |s| s.as_str().into()),
        Err(e) => e,
    }
}

/// Quanto vale `e` in una pagina aperta, disposta e guardata per qualche fotogramma.
fn page(html: &str, e: &str) -> String {
    let mut it = nuovo();
    it.open_page(web::html::parse_within(html, true, Free(&LIBERI)), "https://a.it/");
    for _ in 0..4 {
        it.turn(it.real + 16.0);
        it.host.layout();
    }
    vale(&mut it, e)
}

/// Un elemento Matroska.
fn el(id: u32, b: &[u8]) -> Vec<u8> {
    [&id.to_be_bytes()[id.leading_zeros() as usize / 8..], &(b.len() as u64 | 1 << 56).to_be_bytes(), b].concat()
}

/// `n` pezzi, uno per numero.
fn tanti(n: usize, f: impl Fn(usize) -> String) -> String {
    (0..n).map(f).collect()
}

/// Una prova alla volta: la memoria è una sola.
#[test]
fn si_fermano_da_soli() {
    std::thread::Builder::new().stack_size(PILA).spawn(tutte).unwrap().join().unwrap();
}

/// Un foglio da disegno, e `n`: il valore di una funzione o il nome del suo errore.
const FOGLIO: &str = "<canvas id=c></canvas><script>const x = c.getContext('2d'), n = f => { try { return f() } catch (e) { return e.name } }</script>";

fn tutte() {
    let programmi = [
        ("JSON.parse('['.repeat(1e6))", "SyntaxError"),
        ("Function('['.repeat(1e6))", "Maximum call stack"),
        ("Function('x=>{'.repeat(1e5))", "Maximum call stack"),
        ("RegExp('('.repeat(1e6))", "SyntaxError"),
        ("let s = 'x'; for (;;) s += s", "Invalid string length"),
        ("let a = [0]; for (;;) a = a.concat(a)", "Invalid array length"),
        ("let a = []; for (;;) a = [a]", "memoria esaurita"),
        ("let f = () => 1; for (let i = 0; i < 1e5; i++) f = f.bind(); f()", "1"),
        ("2n ** 100000000n", "RangeError"),
        ("BigInt('9'.repeat(1e6))", "SyntaxError"),
        ("'é'.repeat(3e7).normalize('NFD')", "RangeError"),
        ("Array(1e5).fill('x'.repeat(2000)).join()", "RangeError"),
        ("new Uint8Array(2 ** 30)", "RangeError"),
        ("JSON.stringify(Array(1e5).fill('x'.repeat(2000)))", "RangeError"),
        // a raccogliere non basta la memoria per segnare ogni riferimento
        ("const a = Array(1e6).fill({}); for (let i = 0; i < 1e5; i++) ({}); a.length", "1000000"),
        ("throw Error('x'.repeat(2e7))", "Error: xxx"),
        ("const n = Array.from({ length: 7e4 }, (_, i) => 'a' + i); eval(`(() => { let ${n}; return () => [${n}] })()`)", "function too large"),
        ("eval(`class A { ${Array.from({ length: 2e4 }, (_, i) => '#a' + i + ' = 1;').join('')} }`)", "undefined"),
    ];
    for (src, esito) in programmi {
        eprintln!("{src}");
        let r = vale(&mut nuovo(), src);
        assert!(r.contains(esito) && r.len() < 20_000, "{}", &r[..r.len().min(200)]);
    }
    let pagine = [
        ("<div>".repeat(100_000), "document.querySelectorAll('div').length > 500", "true"),
        ("<b><p>".repeat(10_000), "document.querySelectorAll('p').length", "10000"),
        // variabili una dentro l'altra, poi dieci volte ognuna dentro la prossima
        (format!("<style>:root{{--a0:7px;{}}} p{{width:var(--a30000)}}</style><p id=p>", tanti(30_000, |i| format!("--a{}:var(--a{i});", i + 1))), "p.offsetWidth", "7"),
        (format!("<style>:root{{--a0:abcdefghij;{}}}</style>", tanti(9, |i| format!("--a{}:{};", i + 1, format!("var(--a{i})").repeat(10)))), "getComputedStyle(document.documentElement).getPropertyValue('--a9')", ""),
        (format!("<style>i{{animation:a 1s}} @keyframes a{{{}}}</style>{}", tanti(5000, |i| format!("{}%{{left:{i}px}}", i as f32 / 50.0)), "<i></i>".repeat(30)), "document.querySelectorAll('i').length", "30"),
        (format!("<style>i{{transition:all 1s}} .b i{{{}}}</style><div id=d>{}</div>", tanti(300, |i| format!("--v{i}:{i}px;")), "<i></i>".repeat(200)), "d.className = 'b'; d.offsetWidth", "1264"),
        (format!("<style>{}</style><p id=p>a", "@font-face{font-family:a;src:url(a)}".repeat(30_000)), "p.offsetWidth", "1264"),
        (format!("<table>{}</table>", "<tr><td colspan=1000 rowspan=60000>".repeat(500)), "document.querySelectorAll('td').length", "500"),
        ("<div style='display:grid;grid-template:repeat(9999,1px)/repeat(9999,1px)'><p style='grid-area:1/1/9999/9999'>a</div>".repeat(20), "document.querySelector('p').offsetWidth", "9998"),
        ("<div style='width:1e30px;height:1e30px;border-radius:1e20px;box-shadow:0 0 1e10px red'>a</div>".repeat(500), "document.querySelectorAll('div').length", "500"),
        (format!("<svg><g id=a0><path d='M0 0h1v1z'/></g>{}</svg>", tanti(40, |i| format!("<g id=a{}>{}</g>", i + 1, format!("<use href=#a{i} />").repeat(4)))), "document.querySelectorAll('use').length", "160"),
        (format!("<style>{}{{color:red}}</style>{}", "div ".repeat(150), "<div>".repeat(400)), "document.querySelectorAll('div').length", "400"),
        ("<b style='float:left;width:9px'>a</b>".repeat(5000), "document.querySelectorAll('b').length", "5000"),
        (format!("<p id=p style='width:9px;overflow-wrap:anywhere'>{}", "a".repeat(30_000)), "p.offsetHeight > 3e5", "true"),
        ("<a id=a>".into(), "a.href = 'x'.repeat(3e6); try { history.pushState(0, '', 'y'.repeat(3e6)) } catch (e) { e.name + location }", "SecurityErrorhttps://a.it/"),
        ("<p>".into(), "for (let i = 0; i < 300; i++) document.cookie = `c${i}=${'x'.repeat(3000)}`; document.cookie.split(';').length", "180"),
        ("<p>".into(), "for (let i = 0; i < 100; i++) console.log('x'.repeat(1e6)); 1", "1"),
        // riempita la memoria di nodi, nessuno può farne l'elenco
        ("<p id=p><script>for (;;) p.append('')</script>".into(), "p.childNodes.length", "Error: memoria esaurita"),
        // trentacinque milioni di trattini
        (FOGLIO.into(), "x.setLineDash([.2, .2]); for (let i = 0; i < 1000; i++) { x.moveTo(0, i); x.lineTo(7000, i); } x.stroke(); x.isPointInStroke(.1, 1)", "true"),
        // fuori dal foglio, e fogli che non ci stanno
        (FOGLIO.into(), "const d = x.getImageData(500, 500, 3, 3); x.putImageData(d, 1e4, -1e4); x.clearRect(400, 0, 9, 9); x.fillRect(-1e30, -1e30, 2e30, 2e30); [d.data.length, x.getImageData(-1e9, 0, 1, 1).data.join(''), n(() => x.getImageData(0, 0, 1e6, 1e6)), n(() => new ImageData(1e5, 1e5)), x.getImageData(9, 9, 1, 1).data[3], (c.width = 1e9, x.fillRect(0, 0, 9, 9), c.toDataURL())].join()", "36,0000,RangeError,RangeError,255,data:,"),
        // sfocature e scritte enormi
        (FOGLIO.into(), "x.shadowColor = 'red'; x.shadowBlur = 1e9; x.fillRect(0, 0, 9, 9); x.font = '1e9px serif'; x.fillText('a'.repeat(1e5), 0, 9); x.lineWidth = 1e30; x.arc(0, 0, 1e30, 0, 1e30); x.stroke(); x.fill(); 1", "1"),
        // un foglio nuovo dopo l'altro
        (FOGLIO.into(), "for (let i = 0; i < 200; i++) { const k = document.createElement('canvas'); k.width = k.height = 1000; k.getContext('2d').fillRect(0, 0, 1, 1); x.drawImage(k, 0, 0); } x.getImageData(0, 0, 1, 1).data[3]", "255"),
    ];
    for (html, e, esito) in &pagine {
        eprintln!("{}… {e}", &html[..html.len().min(100)]);
        assert_eq!(page(html, e), *esito);
    }
    drop(pagine);
    // filmati e suoni: pochi byte che chiedono miliardi
    let (vp8, uno) = (Track { id: 1, codec: Codec::Vp8, video: true, w: 16, h: 16, timescale: 1000, ..Track::default() }, |data: &[u8]| Packet { track: 1, key: true, data: data.to_vec(), ..Packet::default() });
    let mut mp4 = mp4::mux(&[Track { id: 1, codec: Codec::Mp3, rate: 48000, channels: 2, timescale: 1000, ..Track::default() }], &[uno(&[0; 9])], &Meta::default()).unwrap();
    let i = mp4.windows(4).position(|w| w == b"stsz").unwrap() + 8;
    mp4[i..i + 8].copy_from_slice(&[0, 0, 0, 1, 255, 255, 255, 255]);
    let tolta = el(0x6D80, &el(0x6240, &el(0x5034, &[el(0x4254, &[3]), el(0x4255, &[0; 1 << 20])].concat())));
    let traccia = el(0x1654AE6B, &el(0xAE, &[el(0xD7, &[1]), el(0x83, &[1]), el(0x86, b"V_VP8"), tolta].concat()));
    let film = [
        // un fotogramma che si dice di 16383 per 16383, in un filmato che dice 16 per 16
        mkv::mux(&[vp8.clone()], &[uno(&[&[0x10, 0, 0, 0x9D, 1, 0x2A, 255, 63, 255, 63][..], &[0; 99]].concat())], &Meta::default()).unwrap(),
        // quattro miliardi di campioni da un byte
        mp4,
        // centomila blocchi di un byte, a cui rimettere davanti un milione di byte
        [el(0x1A45DFA3, &el(0x4282, b"webm")), el(0x18538067, &[traccia, el(0x1F43B675, &el(0xA3, &[0x81, 0, 0, 0x80, 1]).repeat(100_000))].concat())].concat(),
        // 65.535 canali
        [&b"RIFF\xff\xff\xff\x7fWAVEfmt \x10\0\0\0\x01\0\xff\xff\x80\xbb\0\0\0\0\0\0\xfe\xff\x10\0data\0\0\x10\0"[..], &[0; 1 << 20]].concat(),
    ];
    for (i, b) in film.iter().enumerate() {
        assert!(Player::open(String::new(), b, Free(&LIBERI)).is_none(), "filmato {i}");
    }
    drop(film);
    assert!(LIBERI.load(Relaxed) > TUTTA - (2 << 20), "chiusa una pagina, la sua memoria torna tutta");
}
