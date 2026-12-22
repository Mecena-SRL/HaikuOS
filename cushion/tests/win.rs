//! Programmi Windows nel layer: il programma di prova del kernel (`apps/win/ciao.c`), solo o con quelli Linux.
mod host;
use haiku_cushion::{files::{Files, Tree, What}, screen::Event, Session};
use host::{run, Real};

const CIAO: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../apps/bin/win-ciao-x86_64.exe");

fn bin(n: &str) -> String {
    format!("{}/../apps/bin/{n}", env!("CARGO_MANIFEST_DIR"))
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
    let r = run(&mut Real::new(), d.to_str().unwrap(), &[&bin("win-libc-x86_64.exe"), "a b", "\"c\"", "x\\", ""], "", None, |_| {});
    std::fs::remove_dir_all(&d).unwrap();
    assert_eq!((r.out.as_str(), r.code), ("[a b][\"c\"][x\\][]\n0 errori\nfine\n", 0), "{}", r.err);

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

/// Eccezioni (`apps/win/cpp.cpp`), nelle tre forme dei compilatori: MinGW, Visual C++ di prima del 2019 e di oggi.
/// Poi una che nessuno prende: il programma si chiude e dice perché.
#[test]
fn eccezioni() {
    for e in ["win-cpp-x86_64.exe", "win-cpp3-x86_64.exe", "win-cpp4-x86_64.exe"] {
        let r = run(&mut Real::new(), "/tmp", &[&bin(e)], "", None, |_| {});
        assert_eq!((r.out.as_str(), r.code), ("eccezioni: 0 errori\n", 0), "{e}: {}", r.err);
    }
    let r = run(&mut Real::new(), "/tmp", &[&bin("win-cpp-x86_64.exe"), "x"], "", None, |_| {});
    assert!(r.code == 3 && r.err.contains("terminate called after throwing an instance of 'int'"), "{} {}", r.code, r.err);
}

/// I caratteri che la scrivania mette dove Windows li tiene.
fn caratteri(r: &Real) {
    for (n, p) in [("inter", "Inter/Inter-Regular-Latin.ttf"), ("interb", "Inter/Inter-SemiBold-Latin.ttf"), ("mono", "JetBrainsMono/JetBrainsMono-Regular.ttf")] {
        let b = std::fs::read(format!("{}/../fonts/{p}", env!("CARGO_MANIFEST_DIR"))).unwrap();
        r.tree.borrow_mut().put(&format!("/Windows/Fonts/{n}.ttf"), What::File, b, false).unwrap();
    }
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
