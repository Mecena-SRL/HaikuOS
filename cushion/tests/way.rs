//! Le finestre dei programmi Linux (`src/wayland.rs`).
#![cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod host;
use haiku_cushion::{screen::Event, Session};
use host::{run, Real};

const ENV: [&str; 3] = ["/usr/bin/env", "XDG_RUNTIME_DIR=/run/user/1000", "WAYLAND_DISPLAY=wayland-0"];

/// Salva in `$FOTO` tutte le finestre, una sotto l'altra.
fn foto(s: &Session, n: usize) {
    let Ok(d) = std::env::var("FOTO") else { return };
    for (i, w) in s.screen.windows.iter().enumerate() {
        let b: Vec<u8> = w.px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
        std::fs::write(format!("{d}/{n:02}-{i}.ppm"), [format!("P6 {} {} 255\n", w.w, w.h).as_bytes(), &b].concat()).unwrap();
        println!("{n:02}-{i}: «{}» {}x{} a {},{} di {} {}{}{}{}", w.title, w.w, w.h, w.x, w.y, w.owner, if w.popup { "menu " } else { "" }, if w.full { "intera " } else { "" }, if w.lock { "ferma " } else { "" }, w.cursor);
    }
}

/// Tutto il giro senza librerie: finestra, puntatore, tastiera, appunti, e quello che vuole un gioco (`finestra.py`).
#[test]
fn finestra() {
    let py = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/finestra.py");
    let (mut n, mut punti) = (0, Vec::new());
    let r = run(&mut Real::new(), "/tmp", &[&ENV[..], &["/usr/bin/python3", py]].concat(), "", None, |s| {
        let Some(w) = s.screen.windows.first() else { return };
        let (id, copiato) = (w.id, s.screen.copied);
        match n {
            0 => {
                assert_eq!((w.title.as_str(), w.w, w.h, w.popup, w.sizable), ("Prova è", 40, 30, false, true));
                punti = vec![w.px[0], w.px[39]];
                s.screen.clip = "dal sistema è".into();
                s.screen.send(id, Event::Focus(true));
                s.screen.send(id, Event::Button { x: 7, y: 9, which: 0, down: true });
                s.screen.send(id, Event::Key { code: 0xC0, char: '@' as u32, down: true, mods: 0 });
            }
            _ if copiato => {
                assert_eq!(s.screen.clip, "copiato è");
                s.screen.copied = false;
            }
            2 if w.full && w.lock => {
                s.screen.send(id, Event::Push { x: 3, y: -2 });
                s.screen.send(id, Event::Push { x: 1, y: 0 });
                // Maiusc e W insieme; W ripetuto dalla tastiera non conta.
                for (code, down, mods) in [(16, true, 1), (87, true, 1), (87, true, 1), (87, false, 1), (16, false, 0)] {
                    s.screen.send(id, Event::Key { code, char: 0, down, mods });
                }
            }
            3 if !w.full && !w.lock => s.screen.send(id, Event::Close),
            _ => return,
        }
        n += 1;
    });
    assert_eq!((r.out.as_str(), r.code, n), ("tastiera 1 b'xkb_keymap' True\nmisura (0, 0)\nincolla dal sistema è\nentra [7.0, 9.0] preme (272, 1)\ntasto (16, 1) copia text/plain\nintera (1280, 800) (4, 2)\nspinta [4.0, -2.0]\ngiù e su (42, 1) (17, 1) (17, 0) (42, 0)\ncom'era (40, 30) (4,)\nchiude\n", 0, 4), "{}", r.err);
    // Quello che lascia trasparente mostra la carta.
    assert_eq!(punti, [0xFF10_2030, 0xFFF9_7877]);
}

/// Un programma a scelta, per provare a mano: `PROVA='comando' PASSI='c 10 20;t ciao;x' FOTO=dir cargo test --release --test way prova -- --ignored --nocapture`.
/// Passi, sull'ultima finestra aperta (o `@n` per la n-esima): `m x y` muove, `c x y` clicca, `r x y` tasto destro, `d x y` giù, `u x y` su,
/// `t testo` scrive, `k codice mod` preme, `h codice giù` tiene un tasto (1) o lo lascia (0), `g x y` spinge il mouse, `w x y n` rotella, `s l a` misura, `l x y` posto sullo schermo, `a testo` negli appunti, `f percorso` risponde a chi vuole un file, `p` aspetta, `n comando` riapre l'app mentre gira, `q` smette, `o 0` e `o 1` toglie e dà la tastiera, `x` chiude. Uno ogni volta che è tutto fermo.
#[test]
#[ignore]
fn prova() {
    let passi = std::env::var("PASSI").unwrap_or_default();
    let mut passi = passi.split(';').filter(|p| !p.is_empty());
    let calma: u32 = std::env::var("CALMA").map_or(200, |c| c.parse().unwrap());
    let (mut n, mut calmo, mut visto, mut fuoco, mut da) = (0, 0, 0, 0, std::time::Instant::now());
    // I nostri puntatori: `XCURSOR_PATH=$TEMA XCURSOR_THEME=haiku`.
    if let Ok(d) = std::env::var("TEMA") {
        std::fs::create_dir_all(format!("{d}/haiku/cursors")).unwrap();
        haiku_cushion::pointers().for_each(|(n, b)| std::fs::write(format!("{d}/haiku/cursors/{n}"), b).unwrap());
    }
    let mut args = ENV.to_vec();
    let cmd = std::env::var("PROVA").unwrap();
    args.extend(["/bin/sh", "-c", &cmd]);
    if std::env::var_os("RADICE").is_some() {
        args = cmd.split(' ').collect();
    }
    let t0 = std::time::Instant::now();
    let rete = std::env::var_os("RETE").map(|_| host::Wire::new(0));
    let r = host::run_net(&mut Real::new(), "/tmp", &args, "", None, rete.as_ref().map(|r| r as _), |s, w| {
        let ora = s.screen.windows.iter().fold(0u32, |a, w| a.wrapping_mul(31).wrapping_add(w.shown ^ w.id << 20));
        calmo = if ora == visto { calmo + 1 } else { 0 };
        visto = ora;
        let Some(prima) = s.screen.windows.iter().rev().find(|w| !w.popup).map(|w| w.id) else { return };
        if fuoco != prima {
            s.screen.send(fuoco, Event::Focus(false));
            s.screen.send(prima, Event::Focus(true));
            fuoco = prima;
            (calmo, da) = (0, std::time::Instant::now());
        }
        // Un gioco non sta mai fermo: dopo un po' si va avanti lo stesso.
        if calmo < calma && da.elapsed().as_secs() < 5 {
            return;
        }
        (calmo, da) = (0, std::time::Instant::now());
        if let Some((id, p)) = &s.screen.pick {
            println!("chiede un file per {id}: {p:?}");
        }
        if std::mem::take(&mut s.screen.copied) {
            println!("copiato: «{}»", s.screen.clip);
        }
        foto(s, n);
        n += 1;
        let mut v: Vec<&str> = passi.next().unwrap_or("x").split(' ').collect();
        let i = v[0].strip_prefix('@').map(|i| i.parse::<usize>().unwrap());
        if i.is_some() {
            v.remove(0);
        }
        let id = s.screen.windows.get(i.unwrap_or(usize::MAX)).or(s.screen.windows.last()).unwrap().id;
        let k = |i: usize| v.get(i).map_or(0, |v| v.parse::<i32>().unwrap());
        let (x, y) = if matches!(v[0], "t" | "a" | "f" | "n") { (0, 0) } else { (k(1), k(2)) };
        let mut b = |which, down| s.screen.send(id, Event::Button { x, y, which, down });
        match v[0] {
            "m" => s.screen.send(id, Event::Move { x, y }),
            "d" => b(0, true),
            "u" => b(0, false),
            "c" => [true, false].into_iter().for_each(|d| b(0, d)),
            "r" => [true, false].into_iter().for_each(|d| b(1, d)),
            "w" => s.screen.send(id, Event::Wheel { x, y, by: k(3), side: false }),
            "s" => s.screen.send(id, Event::Size { w: x, h: y }),
            "k" => [true, false].into_iter().for_each(|down| s.screen.send(id, Event::Key { code: x as u8, char: 0, down, mods: y as u8 })),
            "h" => s.screen.send(id, Event::Key { code: x as u8, char: 0, down: y != 0, mods: 0 }),
            "g" => s.screen.send(id, Event::Push { x, y }),
            "t" => v[1..].join(" ").chars().for_each(|c| [true, false].into_iter().for_each(|down| s.screen.send(id, Event::Key { code: c.to_ascii_uppercase() as u8, char: c as u32, down, mods: 0 }))),
            "p" => {}
            "n" => s.again(w, "/bin/sh", ["sh", "-c", &v[1..].join(" ")].map(|a| a.as_bytes().to_vec()).into()).unwrap(),
            "q" => {
                println!("{}\n--- errori\n{}\n--- stato aperto in {} ms, mancanti: {}", String::from_utf8_lossy(&s.term.out), String::from_utf8_lossy(&s.err), t0.elapsed().as_millis(), s.missing());
                std::process::exit(0)
            }
            "o" => s.screen.send(id, Event::Focus(x != 0)),
            "l" => s.screen.send(id, Event::Place { x, y }),
            "a" => s.screen.clip = v[1..].join(" "),
            "f" => {
                let Some((id, _)) = s.screen.pick.take() else { return println!("nessuno chiede un file") };
                s.screen.picked = v[1..].iter().map(|f| f.to_string()).collect();
                s.screen.send(id, Event::Picked { n: v.len() as u16 - 1, kind: 0 });
            }
            _ => s.screen.send(id, Event::Close),
        }
    });
    println!("{}\n--- errori\n{}\n--- stato {} in {} ms, mancanti: {}", r.out, r.err, r.code, r.ms, r.missing);
}
