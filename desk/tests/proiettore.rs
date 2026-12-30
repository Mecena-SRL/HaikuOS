//! Proiettore nella scrivania: un filmato si apre da File, la finestra prende le sue proporzioni, il titolo va e viene coi tasti e
//! i comandi arrivano all'app. L'app qui è finta: fa le domande che fa quella vera (`apps/proiettore`).
use haiku_desk::app::AppKind;
use haiku_desk::apps::iso::{set_hooks, Hooks, FILM, PROIETTORE};
use haiku_desk::input::{Event, Key, Mods};
use haiku_desk::Desk;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::Mutex;

type Domanda = (u8, u16, u32, Vec<u8>);
static CHIEDE: Mutex<Vec<Domanda>> = Mutex::new(Vec::new());
static RISPOSTE: Mutex<Vec<Option<Vec<u8>>>> = Mutex::new(Vec::new());
static TASTI: Mutex<Vec<u32>> = Mutex::new(Vec::new());
static N: AtomicU32 = AtomicU32::new(1);
static BLU: [u32; 320 * 136] = [0xFF20_40C0; 320 * 136];
/// Un fotogramma tutto rosso com'esce dal decoder: luminanza, e i due colori a metà misura.
static ROSSO: [[u32; 80]; 204] = {
    let mut v = [[0x5151_5151; 80]; 204];
    let mut y = 136;
    while y < 204 {
        v[y] = [if y < 170 { 0x5A5A_5A5A } else { 0xF0F0_F0F0 }; 80];
        y += 1;
    }
    v
};
static A_PIXEL: AtomicU32 = AtomicU32::new(0);

/// Dichiarazione: misure (6) e «si guarda» (13).
fn guarda(px: &mut [u8]) {
    const DECL: usize = 2 + 16384;
    px[DECL..DECL + 4].copy_from_slice(&[2, 0, 6, 13]);
}

fn ganci() {
    set_hooks(Hooks {
        seq: |p| (p == PROIETTORE).then(|| N.fetch_add(1, Relaxed)),
        surf: |_, f| {
            if A_PIXEL.load(Relaxed) == 0 {
                f(ROSSO.as_flattened(), 320, 136, 320, FILM);
            } else {
                f(&BLU, 320, 136, 320, 0);
            }
            true
        },
        big: || true,
        load: |_| Err("no"),
        frame: |_, _, _, px| {
            guarda(px);
            true
        },
        wants: |_| 0,
        key: |_, k| {
            TASTI.lock().unwrap().push(k);
            true
        },
        close: |_| {},
        req: |_| {
            let mut q = CHIEDE.lock().unwrap();
            (!q.is_empty()).then(|| q.remove(0))
        },
        answer: |_, r| RISPOSTE.lock().unwrap().push(r.map(|r| r.to_vec())),
        sorda: |_| false,
    });
}

fn passa(d: &mut Desk, buf: &mut [u32], ms: u32) {
    for _ in 0..ms / 50 {
        d.tick(d.now + 50);
        d.frame(buf, 1280);
    }
}

fn tratto(at: u64, n: u32) -> Vec<u8> {
    let mut d = vec![0];
    d.extend(at.to_le_bytes());
    d.extend(n.to_le_bytes());
    d
}

#[test]
fn un_filmato_da_file() {
    ganci();
    let mut d = Desk::new(1280, 800, 256);
    d.tick(1000);
    d.event(Event::Key(Key::Enter, Mods::NONE));
    let mut buf = vec![0u32; 1280 * 800];
    // Su una chiavetta grande quanto si vuole: si legge a tratti, e non se ne fa una copia.
    d.fs.fetch_at = Some(|h, at, o| {
        assert_eq!(h, 7);
        o.iter_mut().enumerate().for_each(|(i, b)| *b = (at + i as u64) as u8);
        Ok(())
    });
    let v = d.fs.mount("CINEMA", 0);
    let f = d.fs.add_remote(v, "Vacanze.MKV", Some(7), 5 << 30, 0);
    assert_eq!(d.app_per(f), AppKind::Proiettore);
    assert_eq!(d.fs.node(f).type_name(), "Filmato");
    let scaricati = d.fs.children(d.fs.downloads).len();
    d.open_file(f);
    assert_eq!(d.fs.children(d.fs.downloads).len(), scaricati, "niente copia in Download");
    passa(&mut d, &mut buf, 600);
    let id = d.wins.iter().find(|w| w.app.kind() == AppKind::Proiettore).expect("la finestra").id;
    // L'app chiede quanto è lungo, poi un tratto oltre i 4 GB.
    CHIEDE.lock().unwrap().extend([(22, 1, 0, tratto(0, 0)), (22, 1, 0, tratto((4 << 30) + 3, 4))]);
    passa(&mut d, &mut buf, 200);
    let r = core::mem::take(&mut *RISPOSTE.lock().unwrap());
    assert_eq!(r[0].as_ref().unwrap()[..8], (5u64 << 30).to_le_bytes());
    assert_eq!(r[1].as_deref(), Some(&[3u8, 4, 5, 6][..]));
    // Oltre la fine no; né le altre domande di Archivi.
    CHIEDE.lock().unwrap().extend([(22, 1, 0, tratto(6 << 30, 4)), (17, 1, 0, vec![0])]);
    passa(&mut d, &mut buf, 200);
    assert_eq!(core::mem::take(&mut *RISPOSTE.lock().unwrap()), [None, None]);

    // Suona: la scrivania sa a che punto è e quanto dura.
    let mut p = vec![0, 1];
    p.extend(90_000u32.to_le_bytes());
    CHIEDE.lock().unwrap().push((14, 1, 4000, p));
    passa(&mut d, &mut buf, 1000);
    assert!(d.media.playing && d.media.dur == 90_000 && (4500..5200).contains(&d.media.pos), "{:?}", d.media);
    let fr = d.frame_of(id).unwrap();
    // Le proporzioni del video, da bordo a bordo: nessuna riga del titolo toglie posto.
    assert!((fr.w * 136 - fr.h * 320).abs() < 400, "{fr:?}");
    let px = |b: &[u32], x: i32, y: i32| b[(y * 1280 + x) as usize] & 0xFF_FFFF;
    let su = (fr.cx(), fr.y + 20);
    // Il puntatore sopra: il titolo c'è. Fermo due secondi: solo il video.
    d.pointer(fr.cx(), fr.cy());
    passa(&mut d, &mut buf, 300);
    assert_ne!(px(&buf, su.0, su.1), 0xFE_0000, "titolo e tasti");
    passa(&mut d, &mut buf, 3000);
    assert_eq!(px(&buf, su.0, su.1), 0xFE_0000, "solo il video");
    // Un'app che li ha già a pixel li consegna così.
    A_PIXEL.store(1, Relaxed);
    passa(&mut d, &mut buf, 200);
    assert_eq!(px(&buf, su.0, su.1), 0x20_40C0, "a pixel");
    A_PIXEL.store(0, Relaxed);
    passa(&mut d, &mut buf, 200);
    // Spazio lo ferma, le frecce cambiano punto.
    TASTI.lock().unwrap().clear();
    d.event(Event::Key(Key::Char(' '), Mods::NONE));
    passa(&mut d, &mut buf, 100);
    d.event(Event::Key(Key::Right, Mods::NONE));
    passa(&mut d, &mut buf, 100);
    let t = TASTI.lock().unwrap().clone();
    assert!(t.contains(&0x4000_FD01), "{t:x?}");
    assert!(t.iter().any(|&k| k & 0xFF00_0000 == 0xA000_0000), "{t:x?}");
    // Si trascina dall'alto, dove c'era il titolo.
    let tasto = |left| Event::Button { left, right: false, middle: false };
    d.pointer(su.0 - 60, su.1);
    d.event(tasto(true));
    d.pointer(su.0 - 120, su.1 + 30);
    d.event(tasto(false));
    passa(&mut d, &mut buf, 100);
    assert_ne!(d.frame_of(id).unwrap().x, fr.x, "la finestra si è spostata");
    // A tutto schermo e ritorno.
    d.event(Event::Key(Key::Char('f'), Mods::NONE));
    passa(&mut d, &mut buf, 500);
    assert_eq!(d.frame_of(id).unwrap().h, 800);
    d.event(Event::Key(Key::Esc, Mods::NONE));
    passa(&mut d, &mut buf, 500);
    assert!(d.frame_of(id).unwrap().h < 800);
    if let Ok(o) = std::env::var("FOTO") {
        std::fs::write(o, buf.iter().flat_map(|p| p.to_le_bytes()).collect::<Vec<_>>()).unwrap();
    }
}
