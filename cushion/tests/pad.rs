//! I controller di gioco: un gioco Linux (`tests/pad.c`) e uno Windows (`apps/win/controller.c`).
#![cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod host;
use haiku_cushion::input::Pad;
use haiku_gamepad::btn::*;
use host::{run, Real};

/// Passa allo stato dopo quando il programma ha scritto la riga giusta.
fn play(args: &[&str], steps: &[(&str, &[(u32, Pad)])]) -> (host::Done, Vec<(u32, u16, u16)>, bool) {
    let (mut k, mut shakes, mut used, t0) = (0, vec![], false, std::time::Instant::now());
    let r = run(&mut Real::new(), "/tmp", args, "", None, |s| {
        if k < steps.len() && String::from_utf8_lossy(&s.term.out).contains(steps[k].0) {
            k += 1;
        }
        s.pads.set(if k > 0 { steps[k - 1].1 } else { &[] }, t0.elapsed().as_nanos() as u64);
        shakes.append(&mut s.pads.rumble);
        used |= s.pads.used();
    });
    (r, shakes, used)
}

#[test]
fn gioco_linux() {
    let exe = format!("{}/pad-c", env!("CARGO_TARGET_TMPDIR"));
    let ok = std::process::Command::new("cc").args(["-O1", "-o", &exe, concat!(env!("CARGO_MANIFEST_DIR"), "/tests/pad.c")]).status();
    if !ok.is_ok_and(|s| s.success()) {
        return println!("manca un compilatore C: salto");
    }
    let base = Pad { lx: -300, ..Pad::default() };
    let on = Pad { buttons: A | LEFT, rt: 0x8000, ..base };
    let (r, shakes, used) = play(&[&exe], &[("", &[(7, base)]), ("vuoto", &[(7, on)]), ("3 10 -1", &[(7, base)]), ("3 10 0", &[])]);
    let want = "/dev/input/event7\n0 045e:028e Microsoft X-Box 360 pad, eventi 20000b, sud 1, C 0, assi 03003f, effetti 16\n0 x -300 da -32768 a 32767; uniq 2; toccate 4\n0 effetto 0, 24\nvuoto -1 1\n1 130 1\n3 5 128\n3 10 -1\n0 0 0.\n1 130 0\n3 5 0\n3 10 0\n0 0 0.\nfine 1, eventi 18\n";
    assert_eq!((r.out.as_str(), r.code, used), (want, 0, true), "{}", r.err);
    assert_eq!(shakes[0], (7, 0x4000, 0x2000));
}

#[test]
fn gioco_windows() {
    let on = Pad { buttons: A | UP | GUIDE, lx: -32768, ly: -32768, rx: 1, ry: 100, lt: 65535, ..Pad::default() };
    let still = [(3, Pad::default())];
    let (r, shakes, used) = play(&[concat!(env!("CARGO_MANIFEST_DIR"), "/../apps/bin/win-controller-x86_64.exe")], &[("posti", &still), ("vibra", &[(3, on)]), ("joy", &[])]);
    let want = "posti 1167 1167\nc'e' 0, tipo 1.1, pulsanti f3ff, pila 0 1 3\nvibra 0\n1001 255 0, -32768 32767, 1 -100\ntasto 5800 1 di 0\ntasto 5810 1 di 0\ntasto 5806 1 di 0\ntasto 5820 1 di 0\ntasto 5823 1 di 0\ncol centrale 0 1401\njoy 0 Microsoft X-Box 360 pad 10 65535; 0 0 0 65534 1 0; 167\nstaccato\n";
    assert_eq!((r.out.as_str(), r.code, used), (want, 0, true), "{}", r.err);
    assert_eq!(shakes, [(3, 0x1234, 0x5678)]);
}
