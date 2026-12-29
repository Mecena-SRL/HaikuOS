//! Programmi Windows nel layer: il programma di prova del kernel (`apps/win/ciao.c`), solo o con quelli Linux.
mod host;
use haiku_cushion::{files::{Files, Tree, What}, screen::Event, Session};
use host::{run, run_net, Real, Wire};

const CIAO: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../apps/bin/win-ciao-x86_64.exe");

fn bin(n: &str) -> String {
    format!("{}/../apps/bin/{n}", env!("CARGO_MANIFEST_DIR"))
}

/// Lo stesso programma a 64 e a 32 bit scrive le stesse cose.
fn due(n: &str, attesa: &str, fine: i32) {
    for a in ["x86_64", "i686"] {
        let r = run(&mut Real::new(), "/tmp", &[&bin(&format!("win-{n}-{a}.exe"))], "", None, |_| {});
        assert_eq!((r.out.replace(a, "x86_64").as_str(), r.code), (attesa, fine), "{n} {a}: {}", r.err);
    }
}

#[test]
fn ciao() {
    let r = run(&mut Real::new(), "/tmp", &[CIAO], "", None, |_| {});
    assert_eq!((r.out.as_str(), r.code), ("ciao da Windows\n", 3), "{}", r.err);
}

/// Una shell Linux lo avvia e legge quello che scrive: stessa sessione, due sistemi.
#[test]
fn con_linux() {
    let r = run(&mut Real::new(), "/tmp", &["/bin/sh", "-c", &format!("{CIAO} | tr a-z A-Z; {CIAO} >/dev/null; echo $?")], "", None, |_| {});
    assert_eq!(r.out, "CIAO DA WINDOWS\n3\n", "{}", r.err);
}

/// La nostra libreria C (`apps/hcrt`), provata da un programma compilato con MinGW: `apps/win/libc.c`.
#[test]
fn libreria_c() {
    let d = std::env::temp_dir().join(format!("hcrt-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    for e in ["win-libc-x86_64.exe", "win-libc-i686.exe"] {
        let r = run(&mut Real::new(), d.to_str().unwrap(), &[&bin(e), "a b", "\"c\"", "x\\", ""], "", None, |_| {});
        assert_eq!((r.out.as_str(), r.code), ("[a b][\"c\"][x\\][]\n0 errori\nfine\n", 0), "{e}: {}", r.err);
    }
    std::fs::remove_dir_all(&d).unwrap();

    // Nel mondo tutto finto, come nel kernel: dei file che ha cancellato, anche alla fine, non resta niente.
    let mut f = Tree::default();
    f.put("/x/libc.exe", What::File, std::fs::read(bin("win-libc-x86_64.exe")).unwrap(), true).unwrap();
    let prima = f.used();
    let r = run(&mut f, "/x", &["/x/libc.exe"], "", None, |_| {});
    assert_eq!((r.code, f.used()), (0, prima), "{}{}", r.out, r.err);
}

/// Un programma con la sua `.dll` accanto, e `pthread` (`apps/win/dll.c`).
#[test]
fn dll_e_thread() {
    let r = run(&mut Real::new(), "/tmp", &[&bin("win-dll-x86_64.exe")], "", None, |_| {});
    assert_eq!((r.out.as_str(), r.code), ("dalla dll 40, 42 43\n4000 4000\n", 0), "{}", r.err);
}

/// Librerie caricate a programma avviato (`apps/win/carica.c`): una che manca, una che non vuole partire, un plugin con la
/// sua libreria accanto e i dati per thread, le finestre, e una aperta solo per leggerla.
#[test]
fn plugin() {
    let r = run(&mut Real::new(), "/tmp", &[&bin("win-carica-x86_64.exe")], "", None, |_| {});
    let attesa = "manca: 0 126\nnon parte: 0 1114 0\n48 49, di nuovo la stessa: 1\nthread: 49 49, di chi: 1, plugin.dll\nwinmm: 1 1 1 1\nschermo: 1\nda leggere: 600\n";
    assert_eq!((r.out.as_str(), r.code), (attesa, 0), "{}", r.err);
}

/// Il registro (`apps/win/registro.c`): un'app installata lo ritrova la volta dopo; senza la sua cartella dura finché gira.
#[test]
fn registro() {
    // Il programma sta anche lui nella cartella finta: quella vera, se c'è, da qui non si vede.
    let exe = "/home/user/registro.exe";
    let mut f = Real::new();
    f.tree.borrow_mut().put(exe, What::File, std::fs::read(bin("win-registro-x86_64.exe")).unwrap(), true).unwrap();
    let r = run(&mut f, "/tmp", &[exe, "scrivi"], "", None, |_| {});
    assert_eq!((r.out.as_str(), r.code), ("prima 2, creata 1, via 0 2\npiena 5, vuota 0\n", 0), "{}", r.err);
    let letto = "4 800, corto 234 11, 20 1, Windows_NT\\qui 1\nchiavi 1 (7), valori 3: Nome Larghezza Dove, File 0, File 2\nversione 19045, tolta 0 2\n";
    let r = run(&mut f, "/tmp", &[exe], "", None, |_| {});
    assert_eq!((r.out.as_str(), r.code), (letto, 0), "{}", r.err);
    let r = run(&mut f, "/tmp", &[exe], "", None, |_| {});
    assert_eq!((r.out.as_str(), r.code), ("non c'e'\n", 1), "{}", r.err);
}

/// Le funzioni di sistema più rare (`apps/win/sistema.c`).
#[test]
fn sistema() {
    let attesa = "dalla pipe, poi 0 109\nvista: 42, chiuse 1 1 1\nriusata: 200\nfile 8192: salvato, ancora 111\nAppData\\Roaming, c'e': 1, 4: C:\\un posto\\a.exe|due tre|qu\"attro\n\
        {3EB685DB-65F9-4CF6-A03A-E3EF65729F3D} 1 0, 5\nsid 1 12 1\n";
    due("sistema", attesa, 0);
}

/// COM, GDI+, versioni e impronte (`apps/win/oggetti.c`).
#[test]
fn oggetti() {
    let attesa = "immagine 0: 2x2, 00000000 ff112233, 1\nchiusa 0 0 0, resta 0\ntabella 0 2 fino a 3: qui, fuori 8002000b, via 0\n\
        numero 0 3 42, testo 0 -7, no 1\nversione 1 30002.10000 Oggetti di prova, manca 0\n\
        sha256 ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad\nmd5 900150983cd24fb0d6963f7d28e17f72\n\
        base64 Y2lhbyE=\npuntatore 1 0 3,5 4x4\n";
    due("oggetti", attesa, 0);
}

/// Un server che ripete quello che riceve, e saluta quando l'altro ha finito: la sua porta.
fn eco() -> u16 {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || for c in l.incoming() {
        std::thread::spawn(move || {
            use std::io::{Read, Write};
            let (mut c, mut b) = (c.unwrap(), [0; 4096]);
            while let Ok(n @ 1..) = c.read(&mut b) {
                c.write_all(&b[..n]).unwrap();
            }
            let _ = c.write_all(b"addio");
        });
    });
    port
}

/// La rete (`apps/win/rete.c`), e la stessa cosa senza permesso.
#[test]
fn rete() {
    let port = eco();
    let go = |net: Option<&dyn haiku_cushion::net::Net>| {
        let r = run_net(&mut Real::new(), "/tmp", &[&bin("win-rete-x86_64.exe")], "", None, net, |_, _| {});
        (r.out, r.code, r.err)
    };
    let (out, code, err) = go(Some(&Wire::new(port)));
    let attesa = "0 202\n10.1.2.3:http, 11001, 10.1.2.3\n80 2, 70000 70005, o\n1 1 1 3, eco 0\ncollegato 0, scrive 4, ciaoaddio, chiuso\nrifiutato 10061 10061\nsciolto 0, -1 10051\n";
    assert_eq!((out.as_str(), code), (attesa, 0), "{err}");
    assert_eq!(go(None).0, "0 202\nsenza rete: 11002, socket 10013\n");
}

/// Le operazioni sovrapposte (`apps/win/coda.c`).
#[test]
fn coda() {
    let r = run_net(&mut Real::new(), "/tmp", &[&bin("win-coda-x86_64.exe")], "", None, Some(&Wire::new(eco())), |_, _| {});
    let attesa = "1 1\n0\ncollega 0 997\ncollegato 1 5 7 0\n0\nletto 1 5 7 0\nprima\nlegge -1 997, 0 996\nmandato 1 4 7 0\nletto 1 4 7 0\ntanti 150000 150000\nevento 258 0 1 3\nannulla 1 0\nannullato 0 0 7 995\nfine 1 5 7 0\nfine 1 0 7 0\nrifiutato 0 0 9 1225\ndoppia 1 1 0 109\n10.1.2.3:8080 10.1.2.3:8080 10.1.2.3:0 10.1.2.3:0 127.0.0.1:0 no 127.1.2.3:0 no no no no no no no 0,1,0,0 254,2,7,443 0,1,0,0 no no 100007f\n";
    assert_eq!((r.out.as_str(), r.code), (attesa, 0), "{}", r.err);
}

/// Percorsi e testi di `shlwapi`, e quello che da noi non c'è (`apps/win/percorsi.c`).
#[test]
fn percorsi() {
    let attesa = concat!(
        "due.txt|uno\\|.gz||\n", "C:\\uno|C:\\||C:\\uno|C:\\uno.bak|uno.exe|\n", "due|C:\\uno\\|C:\\uno|C:\\|\"due parole\"|due parole|\\\\pc\\dati|C:\\a|\n",
        "C:\\uno\\tre.txt|C:\\tre|D:\\x|C:\\uno\\due\\tre|C:\\b|\n", "100 101 10 10 16\n", "1101\n", "C:\\una\\cart...\\nome.txt|C:\\due parole\\a.txt|10\n",
        "Due Tre|/c|=b|0 0 -1 -1\n", "ciao|31 -12|900 bytes|1.46 KB|94.1 MB|5.00 GB\n", "copia\n", "1 1 38 1 0\n", "12 1 01\n", "due uno\n"
    );
    due("percorsi", attesa, 0);
}

/// Due programmi con una memoria in comune, che si avvisano con eventi che hanno un nome (`apps/win/insieme.c`).
#[test]
fn insieme() {
    let r = run(&mut Real::new(), "/tmp", &[&bin("win-insieme-x86_64.exe")], "", None, |_| {});
    let mut v: Vec<&str> = r.out.lines().collect();
    // Quello che dice il figlio arriva quando finisce.
    v.sort();
    assert_eq!(v, ["cartella 1 1 1 1 1", "figlio: ancora dal padre", "figlio: dal padre", "finito con 7, viva 1, persa 0 2, secondo mutex 183 1", "nuova 0, già c'era 183, viste diverse 1", "padre: dal figlio, dal figlio, ciao"], "{}", r.err);
}

/// Un programma che ne avvia altri (`apps/win/figli.c`), e un tasto preso senza Invio.
#[test]
fn figli() {
    let r = run(&mut Real::new(), "/tmp", &[&bin("win-figli-x86_64.exe")], "", None, |_| {});
    let attesa = "avviato 1\ndice: figlio 'leggi' 'due parole' ciao\nsua\nuscito 300, numero 1\ndorme 1 259, fermato 0 7\nfiglio 'uno' '' mia\nsystem 300\npopen 300: figlio 'uno' '' mia\nfiglio 'tre' '' mia\nspawn 300\nmanca 0 2\n";
    assert_eq!((r.out.as_str(), r.code), (attesa, 0), "{}", r.err);
    // Una lettera, una freccia (due numeri) e Invio, poi una riga come sempre, con l'eco.
    let mut n = 0;
    let r = run(&mut Real::new(), "/tmp", &[&bin("win-tasti-x86_64.exe")], "", Some((80, 24)), |s| {
        n += 1;
        match n { 20 => s.type_in(b"q\x1b[A\r"), 60 => s.type_in(b"ciao\r"), 100 => s.type_in(b"z"), _ => {} }
    });
    assert_eq!((r.out.replace('\r', "").as_str(), r.code), ("113 224 72 13\nciao\nriga ciao\nPress any key to continue . . . \n", 5), "{}", r.err);
}

/// Due programmi che si parlano come fa Chromium (`apps/win/tubi.c`).
#[test]
fn tubi() {
    let r = run(&mut Real::new(), "/tmp", &[&bin("win-tubi-x86_64.exe")], "", None, |_| {});
    let attesa = "1 1 256 C:\\Windows\\System32\\shlwapi.dll\nsecondo 0\naspetta 0 997\narrivato 1 0 7\nletto 1 7 7\nquanti?, 43\nscritto 1 3 7\nfiglio 42 0\nchiede 1 3 tre\nmaniglia 1 8 7\nvale 0\nchiuso 109\n";
    assert_eq!((r.out.as_str(), r.code), (attesa, 0), "{}", r.err);
}

/// Eccezioni (`apps/win/cpp.cpp`), nelle tre forme dei compilatori: MinGW, Visual C++ di prima del 2019 e di oggi.
/// Poi una che nessuno prende: il programma si chiude e dice perché.
#[test]
fn eccezioni() {
    for e in ["win-cpp-x86_64.exe", "win-cpp3-x86_64.exe", "win-cpp4-x86_64.exe", "win-cpp3-i686.exe"] {
        let r = run(&mut Real::new(), "/tmp", &[&bin(e)], "", None, |_| {});
        assert_eq!((r.out.as_str(), r.code), ("eccezioni: 0 errori\n", 0), "{e}: {}", r.err);
    }
    let r = run(&mut Real::new(), "/tmp", &[&bin("win-cpp-x86_64.exe"), "x"], "", None, |_| {});
    assert!(r.code == 3 && r.err.contains("terminate called after throwing an instance of 'int'"), "{} {}", r.code, r.err);
}

/// Quello che chiamano i programmi dell'epoca di Windows XP (`apps/win/epoca.c`).
#[test]
fn epoca() {
    let attesa = "0 ,due 7 no,due\n----- ----- 0 22\nC:|\\Giochi\\Vecchi\\|gioco.v1|.exe D:dati\\uno.txt\n3142 2 1 123 -2\n1 4 4 10\n4 ciao\n\
        7 5-sei-7 6 8.nove 7 1 due 3 uno due\n9 e8 20ac 2 c3 a8 3 80e83f 1\n1 1\n1000000000 12345678\n909090eb\n1024 1 2\n32\nfiglio due\nuscito 7\nfiglio tre\n";
    due("epoca", attesa, 7);
}

/// I caratteri che la scrivania mette dove Windows li tiene.
fn caratteri(r: &Real) {
    for (n, p) in [("inter", "Inter/Inter-Regular-Latin.ttf"), ("interb", "Inter/Inter-SemiBold-Latin.ttf"), ("mono", "JetBrainsMono/JetBrainsMono-Regular.ttf")] {
        let b = std::fs::read(format!("{}/../fonts/{p}", env!("CARGO_MANIFEST_DIR"))).unwrap();
        r.tree.borrow_mut().put(&format!("/Windows/Fonts/{n}.ttf"), What::File, b, false).unwrap();
    }
}

/// DirectWrite (`apps/win/lettere.c`): famiglie, misure, punti, curve, caratteri portati dal programma e chi scrive quello che manca.
#[test]
fn lettere() {
    let mut w = Real::new();
    caratteri(&w);
    let r = run(&mut w, "/tmp", &[&bin("win-lettere-x86_64.exe")], "", None, |_| {});
    let attesa = "0 0\n1 1 0\nTimes New Roman Bold Italic 700 2 3, euro 1, sole 0\nmisure 1 1, A 1, lettere 1\nriquadro 1 1, pieni 1, grigi 1\nriquadro 1 1, pieni 1, grigi 0\ncurve 2 1, alto 1\nC:\\Windows\\Fonts\\inter.ttf 1 1\nsuo 1 2 1 1, 0\nriquadro 1 1, pieni 1, grigi 1\ntiene 1, lascia 0\n0:2 Comic Sans MS 2:1 Segoe UI Symbol 3:1 nessuno \nTahoma 700 0\n";
    assert_eq!((r.out.as_str(), r.code), (attesa, 0), "{}", r.err);
}

/// Quello che chiede Chromium (`apps/win/chiede.c`): maniglie in sola lettura, chi è la persona, blocchi e ore, COM, e i tasti
/// battuti tutti insieme prima che il programma li guardi.
#[test]
fn chiede() {
    let mut fatto = false;
    let r = run(&mut Real::new(), "/tmp", &[&bin("win-chiede-x86_64.exe")], "", None, |s| {
        let Some(id) = s.screen.windows.first().map(|w| w.id) else { return };
        if core::mem::replace(&mut fatto, true) { return; }
        for (c, mods) in [('a', 0), ('B', 1), ('c', 0), ('d', 0)] {
            let code = c.to_ascii_uppercase() as u8;
            s.screen.send(id, Event::Key { code, char: c as u32, down: true, mods });
            if c != 'd' { s.screen.send(id, Event::Key { code, char: 0, down: false, mods }); }
        }
    });
    let attesa = "zona 7 5, 7, scrivere 0\nfile 1, 1 0, errore 5\nancora 0 5\nSection, posti 1\nelevato 0, livello 2000, corto 1\nblocco 1 0 1, una volta 1 0 0000000000001230\nore 1\ncom 0 1 80010106, 3\nfilo 1 1\na0 B1 c0 d0 \n";
    assert_eq!((r.out.as_str(), r.code), (attesa, 0), "{} {}", r.err, r.missing);
}

/// Quello che chiede una suite da ufficio (`apps/win/ufficio.c`): errori precisi sui percorsi, codice in un blocco qualunque, lavori in
/// disparte, la coda, gli appunti come oggetto, che si fa vivo solo quando serve, e il tema dei controlli.
#[test]
fn ufficio() {
    let r = run(&mut Real::new(), "/tmp", &[&bin("win-ufficio-x86_64.exe")], "", None, |_| {});
    let attesa = "apre 0 2 3, crea 0 3, trova 4 1 -3\nscrive 1, esegue 42, misura 64 70, 42 0\nlavori 15\nattese 1 0\ncoda 0 8 0\noggetto 0 0 uno 1, messo 0 0, chiesto 0 dopo 1\nlasciato 1\ntema 1 0, disegna 0 0 ff, casella 16\n";
    assert_eq!((r.out.as_str(), r.code), (attesa, 0), "{} {}", r.err, r.missing);
}

/// Quello che chiede un browser per scaricare e allegare (`apps/win/sito.c`). Il file lo vuole un processo senza finestre: la domanda
/// arriva dalla finestra dell'altro, e la risposta torna a lui.
#[test]
fn sito() {
    let mut chiesto = Vec::new();
    let r = run(&mut Real::new(), "/tmp", &[&bin("win-sito-x86_64.exe")], "", None, |s| {
        let Some((id, _)) = s.screen.pick.take() else { return };
        chiesto.push((s.screen.windows.iter().position(|w| w.id == id), s.screen.windows.len()));
        s.screen.picked = vec!["/casa/due è.txt".into()];
        s.screen.send(id, Event::Picked { n: 1, kind: 0 });
    });
    let attesa = "memoria 332211 ff0000 1 0\naltro 0 123\nsposta 0 0 0 0 1 1 1\nmanca 80070002\nscelto 0 C:\\casa\\due è.txt\nfine 7\n";
    assert_eq!((r.out.as_str(), r.code, chiesto), (attesa, 0, vec![(Some(0), 2)]), "{} {}", r.err, r.missing);
}

/// Le finestre (`apps/huser`), provate da `apps/win/finestra.c`: gli eventi che darebbe la scrivania, uno ogni volta che
/// il programma è fermo. Con `FOTO=cartella` salva quello che si vede.
#[test]
fn finestra() {
    let foto = |s: &Session, n: &str| {
        let (Ok(d), Some(w)) = (std::env::var("FOTO"), s.screen.windows.first()) else { return };
        let b: Vec<u8> = w.px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
        std::fs::write(format!("{d}/{n}.ppm"), [format!("P6 {} {} 255\n", w.w, w.h).as_bytes(), &b].concat()).unwrap();
    };
    let click = |x, y, down| Event::Button { x, y, which: 0, down };
    let key = |code, char: char, down| Event::Key { code, char: char as u32, down, mods: 0 };
    let passi = [
        vec![Event::Focus(true)],
        vec![key(67, 'c', true), key(67, 'c', false), key(0, 'è', true)],
        vec![Event::Move { x: 60, y: 245 }, click(60, 245, true)],
        vec![click(60, 245, false)],
        vec![click(200, 240, true), Event::Move { x: 260, y: 260 }],
        vec![Event::Move { x: 300, y: 235 }, click(300, 235, false)],
        vec![Event::Size { w: 500, h: 300 }],
        vec![Event::Close],
    ];
    let r = Real::new();
    caratteri(&r);
    let (mut n, mut calmo, mut visto) = (0, 0, 0);
    let (mut r, mut colori, mut titolo) = (r, Vec::new(), String::new());
    let d = run(&mut r, "/tmp", &[&bin("win-finestra-x86_64.exe"), "/finestra.txt"], "", None, |s| {
        let Some(w) = s.screen.windows.first() else { return };
        calmo = if w.shown == visto { calmo + 1 } else { 0 };
        visto = w.shown;
        if calmo < 100 || visto == 0 {
            return;
        }
        if n > passi.len() {
            return;
        }
        foto(s, &n.to_string());
        let w = &s.screen.windows[0];
        // Il fondo, il riquadro che si preme, il tondo giallo, la riga tirata col mouse.
        let p = |x: i32, y: i32| w.px[(y * w.w + x) as usize] & 0xFF_FFFF;
        colori.push([p(5, 5), p(30, 236), p(150, 110), p(230, 250)]);
        titolo.clone_from(&w.title);
        let id = s.screen.windows[0].id;
        passi.get(n).into_iter().flatten().for_each(|e| s.screen.send(id, *e));
        (n, calmo) = (n + 1, 0);
    });
    assert_eq!((d.out.as_str(), d.code), ("", 5), "{} {}", d.err, d.missing);
    let (carta, faccia, blu, giallo) = (0xFF_FFFF, 0xF3_F1EE, 0x2B_59E8, 0xFA_D250);
    let mut attesi = [[carta, faccia, giallo, carta]; 8];
    attesi[3][1] = blu;
    attesi[5..].iter_mut().for_each(|a| a[3] = 0);
    assert_eq!(colori, attesi);
    assert_eq!(titolo, "Cliccato");
    let id = r.child(0, "finestra.txt").unwrap();
    assert_eq!(String::from_utf8(r.tree.borrow().data(id)).unwrap(), "misura 440 280\ndavanti\ntasto 67\ntasto 231\ncomando 7\nmisura 500 300\nchiusa\n");
}

/// Trascinare, provato da `apps/win/trascina.c`: file lasciati su chi riceve oggetti e su chi vuole solo i nomi, e una parola portata
/// da una parte all'altra; poi si preme senza muoversi, e si rinuncia con Esc.
#[test]
fn trascina() {
    let click = |x, y, down| Event::Button { x, y, which: 0, down };
    let muove = |x, y| Event::Move { x, y };
    let mut passi: std::collections::VecDeque<Vec<Event>> = [
        vec![Event::Focus(true)],
        vec![Event::Drop { x: 50, y: 60 }],
        vec![Event::Drop { x: 250, y: 60 }],
        vec![Event::Drop { x: 190, y: 60 }],
        vec![muove(20, 20), click(20, 20, true)], vec![muove(40, 40)], vec![muove(60, 70)], vec![click(60, 70, false)],
        vec![click(20, 20, true)], vec![click(20, 20, false)],
        vec![click(20, 20, true)], vec![muove(40, 40)], vec![Event::Key { code: 27, char: 27, down: true, mods: 0 }], vec![click(40, 40, false)],
        vec![Event::Close],
    ].into();
    let (mut r, mut calmo) = (Real::new(), 0);
    let d = run(&mut r, "/tmp", &[&bin("win-trascina-x86_64.exe"), "/trascina.txt"], "", None, |s| {
        let Some(w) = s.screen.windows.first().filter(|w| w.shown > 0) else { return };
        calmo += 1;
        if calmo < 100 { return; }
        let id = w.id;
        assert!(w.drops);
        s.screen.dropped = vec!["/casa/uno.txt".into(), "/casa/due è.txt".into()];
        passi.pop_front().into_iter().flatten().for_each(|e| s.screen.send(id, e));
        calmo = 0;
    });
    assert_eq!((d.out.as_str(), d.code), ("", 0), "{} {}", d.err, d.missing);
    let id = r.child(0, "trascina.txt").unwrap();
    let t = String::from_utf8_lossy(&r.tree.borrow().data(id)).replace("\r\n", "\n");
    let attesa = "0 80040101
entra 50 60 con 1, si puo' 5
lascia dopo 1: 15 C:\\casa\\uno.txt 17 C:\\casa\\due è.txt
nomi in 49 59: 15 C:\\casa\\uno.txt 17 C:\\casa\\due è.txt
entra 40 40 con 1, si puo' 3
lascia dopo 2: «mela»
portato 40100 1
solo un clic
entra 40 40 con 1, si puo' 3
esce
portato 40101 0
";
    assert_eq!(t, attesa);
}

/// Stampare, provato da `apps/win/stampa.c`: due pagine diventano un PDF; il lavoro lasciato a metà, niente.
#[test]
fn stampa() {
    let (mut r, mut fatto) = (Real::new(), None);
    let d = run(&mut r, "/tmp", &[&bin("win-stampa-x86_64.exe")], "", None, |s| if let Some(p) = s.screen.print.take() { assert!(fatto.replace(p).is_none()) });
    assert_eq!(d.out.replace("\r\n", "\n"), "1 Stampa di HaikuOS
1 1
Stampa di HaikuOS, HAIKU:, foglio 9
A4 A3 A5 Letter Legal 
dialogo 1 100
foglio 2480 x 3508, 300 per pollice, 210 x 297 mm, tipo 2
prima: -1, 1 1
fine pagina 1
foglio 3508 x 2480, 300 per pollice, 297 x 210 mm, tipo 2
1 1
1 1 1
-1
", "{} {}", d.err, d.missing);
    let (nome, pdf) = fatto.expect("il PDF");
    assert_eq!(nome, "C:\\casa\\Prova.txt");
    if let Ok(p) = std::env::var("FOTO") { std::fs::write(p + "/stampa.pdf", &pdf).unwrap(); }
    let t = String::from_utf8_lossy(&pdf);
    assert!(t.starts_with("%PDF-1.4") && t.contains("/Count 2/") && t.contains("/MediaBox[0 0 841.92 595.20]"));
    // A strisce: 16 nella prima pagina, 11 nella seconda, dove il rosso ne tocca tre.
    assert_eq!((t.matches("/DeviceGray").count(), t.matches("/DeviceRGB").count()), (24, 3));
}

/// Controlli e dialoghi, provati da `apps/win/controlli.c`: ogni passo è quello che farebbe una persona.
#[test]
fn controlli() {
    let r = Real::new();
    caratteri(&r);
    let click = |x, y| [vec![Event::Move { x, y }, Event::Button { x, y, which: 0, down: true }], vec![Event::Button { x, y, which: 0, down: false }]];
    let key = |code: u8, mods| vec![vec![Event::Key { code, char: 0, down: true, mods }, Event::Key { code, char: 0, down: false, mods }]];
    let testo = |t: &str| vec![t.chars().map(|c| Event::Key { code: if c == '\r' { 13 } else { 0 }, char: c as u32, down: true, mods: 0 }).collect::<Vec<_>>()];
    let ctrl = |c: u8| vec![vec![Event::Key { code: c, char: c as u32 & 31, down: true, mods: 2 }, Event::Key { code: c, char: 0, down: false, mods: 2 }]];
    let mut passi: std::collections::VecDeque<Vec<Event>> = [
        vec![vec![Event::Focus(true)]],
        // Le due caselle, passando da una all'altra col tasto Tab. Dalla prima si copia, da quella segreta no.
        testo("Ivan"), ctrl(b'A'), ctrl(b'C'), key(9, 0), testo("segreto"), ctrl(b'A'), ctrl(b'C'),
        // Il menu a tendina: si apre, si sceglie «Uva».
        click(200, 94).to_vec(), click(120, 168).to_vec(),
        // Una città che non c'è nell'elenco.
        key(9, 0), testo("Lecce"),
        click(36, 186).to_vec(), click(144, 186).to_vec(), click(144, 210).to_vec(), click(144, 210).to_vec(),
        // Elenchi: la terza voce; poi dalla seconda alla quarta con Maiusc.
        click(290, 64).to_vec(), click(420, 45).to_vec(), key(0x28, 1), key(0x28, 1),
        // La barra: una pagina a destra.
        click(200, 283).to_vec(),
        // In fondo alla casella grande, una riga nuova e poi due incollate.
        click(300, 200).to_vec(), key(0x23, 2), testo("\r"), ctrl(b'V'),
        // L'avviso: No.
        click(58, 331).to_vec(), key(9, 0), key(13, 0),
        click(369, 331).to_vec(),
    ].concat().into();
    let mut r = r;
    let (mut n, mut calmo, mut visto, mut copiato) = (0, 0, 0, Vec::new());
    let d = run(&mut r, "/tmp", &[&bin("win-controlli-x86_64.exe"), "/controlli.txt"], "", None, |s| {
        let v: u32 = s.screen.windows.iter().map(|w| w.shown.wrapping_mul(31).wrapping_add(w.id)).fold(0, u32::wrapping_add);
        calmo = if v == visto { calmo + 1 } else { 0 };
        visto = v;
        if calmo < 100 || visto == 0 { return; }
        if let Ok(d) = std::env::var("FOTO") {
            for (i, w) in s.screen.windows.iter().enumerate() {
                let b: Vec<u8> = w.px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
                std::fs::write(format!("{d}/{n:02}-{i}.ppm"), [format!("P6 {} {} 255\n", w.w, w.h).as_bytes(), &b].concat()).unwrap();
            }
        }
        (n, calmo) = (n + 1, 0);
        // Gli eventi vanno alla finestra di sopra; un elenco aperto ha il mouse nella sua, coi punti di quella sotto.
        let Some(id) = s.screen.windows.iter().rev().find(|w| !w.popup).map(|w| w.id) else { return };
        if core::mem::take(&mut s.screen.copied) {
            copiato.push(core::mem::replace(&mut s.screen.clip, "Terza\nQuarta".into()));
        }
        passi.pop_front().into_iter().flatten().for_each(|e| s.screen.send(id, e));
    });
    assert_eq!((d.out.as_str(), d.err.as_str(), d.missing.as_str(), d.code), ("", "", "", 3));
    assert_eq!(copiato, ["Ivan"]);
    let id = r.child(0, "controlli.txt").unwrap();
    let detto = String::from_utf8_lossy(&r.tree.borrow().data(id)).into_owned();
    let (avvisi, resto) = detto.split_once("\nrisposta ").unwrap();
    // I tre menu e pulsanti, coi loro avvisi: aperto, scelto, chiuso.
    assert!(avvisi.contains("12:7 12:9 12:8 12:1 ") && avvisi.contains("20:0 23:0 24:0 24:0 ") && avvisi.ends_with("40:0 "), "{avvisi}");
    assert_eq!(resto, "7\n\n10 [Ivan]\n11 [segreto]\n12 [Uva]\n13 [Lecce]\n100120\nelenco 2, scelte 1 2 3\nrighe 5, la seconda [capo da sola nella casella.]\nbarra 10\n");
}
