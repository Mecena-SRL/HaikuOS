//! Monitor attività nella scrivania (docs/monitor.md): ogni finestra ha il suo conto, il Monitor le chiude e le ferma, il
//! Terminale legge le stesse misure. Il kernel qui è finto: ogni volta che si apre un conto passano 10 µs.
use haiku_desk::app::AppKind;
use haiku_desk::apps::{iso::APP_IDS, monitor::Monitor, terminal::Terminal};
use haiku_desk::input::{Key, Mods};
use haiku_desk::misure::{self, luogo, riga, Ganci, LUOGHI, SISTEMA, STESSO};
use haiku_desk::Desk;
use haiku_monitor::foto::{Foto, Tipo, AL_DAVANTI, APP_FIN, APP_KB, APP_STATO, US};
use haiku_monitor::Sel;
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard};

static VOLTE: [[AtomicU64; LUOGHI]; 64] = [const { [const { AtomicU64::new(0) }; LUOGHI] }; 64];
static CHI: AtomicU8 = AtomicU8::new(0);
static MS: AtomicU64 = AtomicU64::new(0);
static SERIALE: Mutex<String> = Mutex::new(String::new());

static GANCI: Ganci = Ganci {
    righe: |o| {
        let tutto = VOLTE.iter().flatten().map(|v| v.load(Relaxed)).sum::<u64>() * 10;
        riga(o, "ora", "", "", "", &[MS.load(Relaxed) * 1000]);
        riga(o, "core", "0", "", "", &[tutto, 0]);
    },
    apri: |chi, l| {
        let prima = CHI.load(Relaxed);
        let chi = if chi == STESSO { prima } else { chi };
        CHI.store(chi, Relaxed);
        VOLTE[chi as usize][l].fetch_add(1, Relaxed);
        prima as u16
    },
    rendi: |p| CHI.store(p as u8, Relaxed),
    chi: || CHI.load(Relaxed),
    tempi: |chi, n| {
        for (l, v) in VOLTE[chi as usize].iter().enumerate() {
            (n[l], n[LUOGHI + l]) = (v.load(Relaxed) * 10, v.load(Relaxed));
        }
        0
    },
    azzera: |chi| VOLTE[chi as usize].iter().for_each(|v| v.store(0, Relaxed)),
    isolata: |_| None,
    seriale: |t| SERIALE.lock().unwrap().push_str(t),
};

/// Una prova alla volta: le misure sono una sola per tutto il processo.
static FILA: Mutex<()> = Mutex::new(());

fn scrivania() -> (Desk, MutexGuard<'static, ()>) {
    let fila = FILA.lock().unwrap_or_else(|e| e.into_inner());
    misure::set(&GANCI);
    let mut d = Desk::new(1280, 800, 256);
    avanti(&mut d, 1000);
    (d, fila)
}

fn avanti(d: &mut Desk, ms: u64) {
    for _ in 0..ms / 20 {
        MS.fetch_add(20, Relaxed);
        d.tick(MS.load(Relaxed) as u32);
    }
}

fn app<A>(d: &mut Desk, id: u32) -> &mut A {
    // SAFETY: chi chiama sa che app c'è in quella finestra.
    unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn haiku_desk::app::App as *mut A) }
}

#[test]
fn ogni_finestra_ha_il_suo_conto() {
    let (mut d, _fila) = scrivania();
    let f = d.open(AppKind::Files, None);
    let m = d.open(AppKind::Monitor, None);
    avanti(&mut d, 3000);
    let foto = Foto::leggi(&misure::testo().expect("nessuna lettura"));
    let una = |id: u32| foto.di(Tipo::App).find(|a| a.n(APP_FIN) == Some(id as u64)).expect("manca la finestra");
    let (file, monitor) = (una(f), una(m));
    assert_eq!((file.nome.as_str(), file.nota.as_str(), file.n(APP_KB)), ("File", "dentro il sistema", None), "quel che non si misura resta vuoto");
    assert!(file.o0(US) > 0 && foto.una(Tipo::Uso, &file.sigla).unwrap().o0(luogo::SUO) > 0, "File si è disegnato");
    assert_eq!((file.o0(APP_STATO) & AL_DAVANTI, monitor.o0(APP_STATO) & AL_DAVANTI), (0, AL_DAVANTI));
    assert!(foto.una(Tipo::Uso, SISTEMA).is_some());
    assert!(!app::<Monitor>(&mut d, m).c.muto && app::<Monitor>(&mut d, m).c.foto.ora > 0, "il Monitor legge");
    d.close(f);
    avanti(&mut d, 2000);
    assert!(Foto::leggi(&misure::testo().unwrap()).di(Tipo::App).all(|a| a.n(APP_FIN) != Some(f as u64)));
}

/// Il brano lo suona il sistema, ma per conto dell'app che lo ha avviato.
#[test]
fn il_suono_e_di_chi_suona() {
    let (mut d, _fila) = scrivania();
    let brano = d.fs.all_of(d.fs.music, |k| matches!(k, haiku_desk::fs::Kind::Audio { .. }))[0];
    let m = d.open(AppKind::Music, None);
    let c = d.open(AppKind::Monitor, None);
    let suo = |s: String| Foto::leggi(&misure::testo().unwrap()).una(Tipo::Uso, &s).unwrap().o0(luogo::SUONO);
    avanti(&mut d, 3000);
    assert_eq!(suo(format!("w{m}")), 0, "aperta e zitta");
    d.open(AppKind::Music, Some(brano));
    avanti(&mut d, 3000);
    assert!(suo(format!("w{m}")) > 0 && suo(format!("w{c}")) == 0);
}

#[test]
fn chiude_e_ferma_dopo_aver_chiesto() {
    let (mut d, _fila) = scrivania();
    let c = d.open(AppKind::Calculator, None);
    let f = d.open(AppKind::Files, None);
    let m = d.open(AppKind::Monitor, None);
    avanti(&mut d, 3000);
    app::<Monitor>(&mut d, m).c.sel = Sel::App(format!("w{c}"));
    d.key(Key::Delete, Mods::NONE);
    avanti(&mut d, 1000);
    assert!(d.app_of(c).is_none() && d.app_of(f).is_some(), "Canc chiude solo la scelta");
    app::<Monitor>(&mut d, m).c.sel = Sel::App(format!("w{f}"));
    let ferma = APP_IDS + 31;
    d.menu_action(ferma);
    avanti(&mut d, 100);
    d.key(Key::Esc, Mods::NONE);
    avanti(&mut d, 100);
    assert!(d.app_of(f).is_some(), "Esc: non si ferma niente");
    d.menu_action(ferma);
    d.key(Key::Enter, Mods::NONE);
    avanti(&mut d, 100);
    assert!(d.app_of(f).is_none() && d.app_of(m).is_some());
}

/// Ctrl+Maiusc+Esc lo apre da qualunque app, una volta sola; con lo schermo bloccato no.
#[test]
fn si_apre_coi_tasti() {
    let (mut d, _fila) = scrivania();
    d.open(AppKind::Terminal, None);
    let conta = |d: &Desk| d.wins.iter().filter(|w| w.app.kind() == AppKind::Monitor).count();
    let tasti = Mods { ctrl: true, shift: true, ..Mods::NONE };
    for _ in 0..2 {
        d.key(Key::Esc, tasti);
        avanti(&mut d, 1000);
        assert_eq!(conta(&d), 1);
    }
    let mut d = Desk::new(1280, 800, 256);
    d.lock();
    d.key(Key::Esc, tasti);
    assert_eq!(conta(&d), 0);
}

#[test]
fn il_terminale_misura() {
    let (mut d, _fila) = scrivania();
    let c = d.open(AppKind::Calculator, None);
    let t = d.open(AppKind::Terminal, None);
    let run = |d: &mut Desk, l: &str| {
        let n = app::<Terminal>(d, t).views[0].lines.len();
        l.chars().for_each(|c| _ = d.key(Key::Char(c), Mods::NONE));
        d.key(Key::Enter, Mods::NONE);
        avanti(d, 4000);
        let v = &app::<Terminal>(d, t).views[0].lines;
        v.get(n + 1..).unwrap_or(&[]).iter().map(|l| l.0.as_str()).collect::<Vec<_>>().join("\n")
    };
    let v = run(&mut d, "ps");
    assert!(v.starts_with("APP ") && v.contains("Calcolatrice") && v.contains("Terminale"), "{v}");
    let v = run(&mut d, "monitor dove -s");
    // La prova del nove: quel che è sui conti è quel che i core hanno lavorato.
    let r = v.lines().last().unwrap().replace('.', "");
    let n: Vec<u64> = r.split(' ').filter_map(|p| p.parse().ok()).collect();
    assert!(n.len() == 2 && n[0] > 0 && n[0].abs_diff(n[1]) <= 20, "{v}");
    assert_eq!(SERIALE.lock().unwrap().trim_end(), v);
    assert_eq!(run(&mut d, "ps | wc -l"), "3", "in testa a una riga le altre aspettano");
    assert!(run(&mut d, "echo a | ps").contains("si usa all'inizio"));
    assert!(run(&mut d, "monitor boh").contains("uso: monitor"));
    assert!(run(&mut d, "kill 999").contains("nessuna app"));
    run(&mut d, &format!("kill {c}"));
    assert!(d.app_of(c).is_none() && d.app_of(t).is_some());
}
