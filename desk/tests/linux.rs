//! Programmi Linux dal Terminale: la scrivania vera, con la CPU delle prove del layer (`ptrace`).
#![cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[allow(dead_code)]
#[path = "../../cushion/tests/host/mod.rs"]
mod host;
use haiku_cushion::files::{Store, What};
use haiku_cushion::finto::Finto;
use haiku_cushion::Machine;
use haiku_desk::app::{AppKind, MenuItem};
use haiku_desk::apps::{installer::Installer, sh, terminal::Terminal};
use haiku_desk::fs::Kind;
use haiku_desk::input::{Event, Key, Mods};
use haiku_desk::linux::{set_hooks, Hooks};
use haiku_desk::Desk;
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, AtomicUsize, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use haiku_desk::officina::{Banco, Stato};
use haiku_desk::pacchetti::{self, Disco, Op};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Mutex;

static PORTA: AtomicU16 = AtomicU16::new(0);
static mut CPU: Option<host::Host> = None;

use host::mono;

struct T(Desk, u32, u32);

impl T {
    fn term(&mut self) -> &mut Terminal {
        // SAFETY: la finestra è un Terminale.
        unsafe { &mut *(self.0.app_of(self.1).unwrap().as_mut() as *mut dyn haiku_desk::app::App as *mut Terminal) }
    }
    fn text(&mut self, s: &str) {
        s.chars().for_each(|c| _ = self.0.key(if c == '\n' { Key::Enter } else { Key::Char(c) }, Mods::NONE));
    }
    /// Un'app parte quando la sua finestra sa quanto è grande.
    /// Due fotogrammi: il primo mentre la finestra si apre, in piccolo, il secondo a grandezza vera.
    fn disegna(&mut self) {
        for _ in 0..2 {
            self.0.frame(&mut vec![0; 1280 * 800], 1280);
            self.wait(300);
        }
    }
    fn ctrl(&mut self, c: char) {
        self.0.key(Key::Char(c), Mods { ctrl: true, ..Mods::NONE });
    }
    fn wait(&mut self, ms: u32) {
        for _ in 0..ms / 10 {
            self.2 += 16;
            self.0.tick(self.2);
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    /// Una riga fino alla fine: quello che ha scritto.
    fn run(&mut self, l: &str) -> String {
        let n = self.term().views[0].lines.len();
        self.text(l);
        self.text("\n");
        for _ in 0..200 {
            if self.term().views[0].sh.wait.is_none() {
                break;
            }
            self.wait(10);
        }
        self.term().views[0].lines[n + 1..].iter().map(|l| l.0.as_str()).collect::<Vec<_>>().join("\n")
    }
    fn file(&mut self, p: &str) -> String {
        let fs = &self.0.fs;
        let i = fs.resolve(fs.docs, p).unwrap_or_else(|| panic!("manca {p}"));
        String::from_utf8(sh::bytes(fs, i).unwrap()).unwrap()
    }
}

/// Il disco delle app: nome del file e byte.
static DISCO: Mutex<BTreeMap<String, Vec<u8>>> = Mutex::new(BTreeMap::new());
thread_local! {
    /// I file che ogni app tiene per sé.
    static CASE: RefCell<BTreeMap<String, Rc<Finto>>> = RefCell::default();
}
/// Quelli di `id`: percorso e contenuto.
fn casa(id: &str) -> BTreeMap<String, Vec<u8>> {
    let c = pacchetti::casa(id).unwrap();
    c.all().into_iter().filter(|i| i.stat.what == What::File).map(|i| (i.path, c.read(i.n, 0, i.stat.size as usize))).collect()
}

fn disco() {
    pacchetti::set_disco(Disco {
        fai: |o| {
            let mut d = DISCO.lock().unwrap();
            match o {
                Op::Pezzo(id, at, b) => {
                    let v = d.entry(format!(".{id}")).or_default();
                    v.truncate(at as usize);
                    v.extend(b);
                }
                Op::Metti(id) => {
                    let b = d.remove(&format!(".{id}")).unwrap();
                    d.insert(id.into(), b);
                }
                Op::Lascia(id) => drop(d.remove(&format!(".{id}"))),
                Op::Casa(id) => drop(d.remove(&format!("casa {id}"))),
                _ => {}
            }
            true
        },
        leggi: |id, _, at, n| DISCO.lock().unwrap().get(id).map(|b| b[(at as usize).min(b.len())..].iter().take(n).copied().collect()),
        casa: |id| Some(CASE.with(|c| c.borrow_mut().entry(id.into()).or_insert_with(|| Rc::new(Finto::new(1 << 30))).clone())),
        vecchia: |id| DISCO.lock().unwrap().get(&format!("casa {id}")).cloned(),
        seme: || Some([9; 32]),
    });
}

/// La macchina è una sola: le prove vanno una alla volta.
static TURNO: Mutex<()> = Mutex::new(());

/// Una scheda audio finta, che suona al passo dell'orologio vero: quello che si è sentito, a che frequenza, e quante volte
/// è rimasta senza.
#[derive(Default)]
struct Cassa {
    rate: u32,
    coda: std::collections::VecDeque<i32>,
    sentito: Vec<i32>,
    usciti: u64,
    vuoti: u32,
    passati: f64,
    ora: Option<std::time::Instant>,
}
static CASSA: Mutex<Option<Cassa>> = Mutex::new(None);
struct Finta;
impl Finta {
    fn con<T>(f: impl FnOnce(&mut Cassa) -> T) -> T {
        let mut c = CASSA.lock().unwrap();
        let c = c.get_or_insert_default();
        let dt = c.ora.replace(std::time::Instant::now()).map_or(0.0, |o| o.elapsed().as_secs_f64());
        let suona = !c.coda.is_empty();
        c.passati += dt * c.rate as f64 * suona as u8 as f64;
        let n = c.passati as usize;
        c.passati -= n as f64;
        let k = (n * 2).min(c.coda.len());
        c.vuoti += (k < n * 2) as u32;
        c.usciti += k as u64 / 2;
        c.sentito.extend(c.coda.drain(..k));
        f(c)
    }
}
impl haiku_desk::suono::Voce for Finta {
    fn posto(&self) -> usize { Self::con(|c| (c.rate as usize / 5).saturating_sub(c.coda.len() / 2)) }
    fn scrivi(&mut self, q: &[i32]) { Self::con(|c| c.coda.extend(q)) }
    fn ms(&mut self) -> u32 { Self::con(|c| (c.usciti * 1000 / c.rate as u64) as u32) }
    fn vai(&mut self, _ms: u32) {}
    fn suona(&mut self, _si: bool) {}
    fn vuota(&self) -> bool { Self::con(|c| c.coda.is_empty()) }
}
fn cassa(c: haiku_desk::suono::Cosa) -> Option<Box<dyn haiku_desk::suono::Voce>> {
    let haiku_desk::suono::Cosa::Campioni(rate, 2) = c else { return None };
    let prima = CASSA.lock().unwrap().replace(Cassa { rate, ..Cassa::default() });
    // Un'uscita che cambia frequenza non butta quello che si è già sentito, se era la stessa.
    if let Some(p) = prima.filter(|p| p.rate == rate) {
        CASSA.lock().unwrap().as_mut().unwrap().sentito = p.sentito;
    }
    Some(Box::new(Finta))
}

/// Byte liberi nella memoria del sistema.
static HEAP: AtomicUsize = AtomicUsize::new(64 << 20);

/// Il controller di gioco finto, se un programma l'ha preso, e le vibrazioni chieste.
static GIOCO: Mutex<Option<haiku_cushion::input::Pad>> = Mutex::new(None);
static PRESI: AtomicBool = AtomicBool::new(false);
static TREMA: Mutex<Vec<(u16, u16)>> = Mutex::new(Vec::new());

fn ganci(officina: &'static [u8]) {
    haiku_desk::suono::set_apri(cassa);
    set_hooks(Hooks {
        officina,
        github: std::env::var("HAIKU_GITHUB").unwrap_or_default().leak(),
        // SAFETY: una prova sola, un thread solo.
        machine: || unsafe { (*std::ptr::addr_of_mut!(CPU)).get_or_insert_with(Default::default) as &mut dyn Machine }.into(),
        mono,
        real: || {
            static ZERO: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
            *ZERO.get_or_init(|| std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos() as u64 - mono())
        },
        random: || mono().wrapping_mul(0x9E37_79B9_7F4A_7C15),
        free: || std::env::var("PAGINE").map_or_else(|_| (65536, HEAP.load(Ordering::Relaxed)), |p| p.parse().map(|p: usize| (p, p << 12)).unwrap()),
        net: |_| Box::new(host::Wire::new(PORTA.load(Ordering::Relaxed))),
        pads: |take| {
            PRESI.fetch_or(take, Ordering::Relaxed);
            GIOCO.lock().unwrap().iter().map(|p| (5, *p)).collect()
        },
        rumble: |_, a, b| TREMA.lock().unwrap().push((a, b)),
    });
    disco();
}

#[test]
fn programmi_dal_terminale() {
    let _t = TURNO.lock().unwrap_or_else(|e| e.into_inner());
    ganci(&[]);
    let mut d = Desk::new(1280, 800, 256);
    d.tick(1000);
    let docs = d.fs.docs;
    for (n, b) in [("ciao", &include_bytes!("../../apps/bin/linux-ciao-x86_64.elf")[..]), ("eco", include_bytes!("../../apps/bin/linux-eco-x86_64.elf"))] {
        d.fs.add(docs, n, Kind::Office(b.to_vec()), b.len() as u64, 0);
    }
    let id = d.open(AppKind::Terminal, None);
    let mut t = T(d, id, 1000);
    t.term().cd(docs);

    // Da solo, in una catena, in un file, dentro `$(...)`: la riga riprende dopo il programma.
    assert_eq!(t.run("./ciao"), "ciao da Linux\nENOSYS ok");
    assert_eq!(t.run("./ciao | wc -l && echo dopo; echo $?"), "2\ndopo\n0");
    assert_eq!(t.run("./ciao | ./eco | ./eco > copia.txt; cat copia.txt"), "ciao da Linux\nENOSYS ok");
    assert_eq!(t.run("x=$(./ciao | head -1); echo \"[$x]\""), "[ciao da Linux]");
    assert_eq!(t.run("./eco /nonce/x || echo no; ./eco /System/x < copia.txt || echo no"), "no\nno");

    // Tastiera: riga corretta, eco, Ctrl+D; il file che scrive compare nella scrivania.
    t.text("./eco nota.txt\n");
    t.text("prixma\n");
    t.0.key(Key::Char('d'), Mods { ctrl: true, ..Mods::NONE });
    t.wait(100);
    assert!(t.term().views[0].sh.wait.is_none());
    assert_eq!(t.file("nota.txt"), "prixma\n");
    t.text("./eco && echo mai\n");
    t.text("ab");
    t.0.key(Key::Backspace, Mods::NONE);
    t.text("c\n");
    t.wait(50);
    let n = t.term().views[0].lines.len();
    t.ctrl('c');
    t.wait(50);
    assert_eq!(t.term().views[0].lines[n..].iter().map(|l| l.0.as_str()).collect::<Vec<_>>(), ["ac", "ac", "^C"]);
    assert_eq!(t.run("echo $?"), "130");

    // Vede solo dove siamo: i file altrove no, se la riga non li nomina.
    t.run("mkdir -p altro/dentro; ./ciao > altro/segreto; cd altro/dentro");
    assert_eq!(t.run("../../eco < ../segreto"), "ciao da Linux\nENOSYS ok");
    assert_eq!(t.run("../../eco /Users/nessuno/x; echo $?"), "1");
    assert_eq!(t.run("./manca; echo $?; cd ..; ./segreto; echo $?").lines().filter(|l| l.len() < 4).collect::<Vec<_>>(), ["127", "126"]);
    // Chiudere la finestra ferma il programma e libera la CPU.
    t.text("../eco\n");
    assert!(t.term().views[0].sh.wait.is_some());
    t.0.key(Key::Char('w'), Mods { ctrl: true, shift: true, ..Mods::NONE });
    t.wait(500);
    assert!(t.0.app_of(t.1).is_none());
}

/// Un programma del Mac nel Terminale, da solo e insieme ai nostri comandi.
#[test]
fn programma_mac() {
    let _t = TURNO.lock().unwrap_or_else(|e| e.into_inner());
    ganci(&[]);
    let mut d = Desk::new(1280, 800, 256);
    d.tick(1000);
    let docs = d.fs.docs;
    let b = include_bytes!("../../apps/bin/mac-sistema-x86_64");
    d.fs.add(docs, "prova-mac", Kind::Office(b.to_vec()), b.len() as u64, 0);
    let id = d.open(AppKind::Terminal, None);
    let mut t = T(d, id, 1000);
    t.term().cd(docs);
    assert_eq!(t.run("./prova-mac figlio | tr a-z A-Z; ./prova-mac muto; echo $?"), "SONO\n5");
    assert_eq!(t.run("file prova-mac"), "prova-mac: programma del Mac (Mach-O)");
}

/// Un `.pkg`, un `.dmg` (`scarta/tests/mac.py`) e un programma del Mac da solo: un file unico `.hmac`, coi file ai loro posti.
#[test]
fn pacchetto_del_mac() {
    let _t = TURNO.lock().unwrap_or_else(|e| e.into_inner());
    ganci(include_bytes!("../../apps/bin/officina-x86_64.gz"));
    let mut d = Desk::new(1280, 800, 256);
    d.tick(1000);
    let dl = d.fs.downloads;
    let cpp = include_bytes!("../../apps/bin/mac-cpp-x86_64");
    // Lo stesso, ma vuole la libreria delle finestre.
    let mut finestre = cpp.to_vec();
    let at = finestre.windows(22).position(|w| w == b"/usr/lib/libc++.1.dyli").unwrap();
    finestre[at..at + 22].copy_from_slice(b"/L/AppKit.framework/Ap");
    let mut metti = |n: &str, b: &[u8]| d.fs.add(dl, n, Kind::Office(b.to_vec()), b.len() as u64, 0);
    let pkg = metti("prova-4.5.pkg", include_bytes!("../../scarta/tests/prova.pkg"));
    let dmg = metti("Prova.dmg", include_bytes!("../../scarta/tests/prova-apfs.dmg"));
    let solo = metti("conta-v1.4-darwin-amd64", cpp);
    let finestre = metti("finestre", &finestre);
    let app = |f| haiku_desk::exe::leggi(&haiku_desk::exe::pacco(&d.fs, f).unwrap()).unwrap();
    let (capo, a) = app(pkg);
    assert_eq!((a.id.as_str(), a.version, a.entry.as_str(), &a.commands[..]), ("mac.prova", [4, 5, 0], "usr/local/bin/prova", &["usr/local/bin/prova".to_string()][..]));
    assert_eq!(capo.files.iter().map(|v| (v.path.as_str(), v.flags)).collect::<Vec<_>>(), [("usr/local/bin/prova", haiku_pkg::EXEC), ("usr/local/bin/altro", haiku_pkg::LINK), ("usr/local/share/prova/testo.txt", 0)]);
    let a = app(dmg).1;
    assert_eq!((a.id.as_str(), a.name.as_str(), a.version, a.entry.as_str()), ("mac.prova", "Prova", [1, 2, 3], "Applications/Prova.app/Contents/MacOS/prova"));
    let a = app(solo).1;
    assert_eq!((a.id.as_str(), a.version, a.entry.as_str()), ("mac.conta", [1, 4, 0], "usr/local/bin/conta"));
    assert_eq!((a.window.is_some(), app(finestre).1.window.is_some()), (false, true));

    let mut t = T(d, 0, 1000);
    t.1 = t.0.open(AppKind::Installer, Some(pkg));
    schermo(&mut t);
    t.wait(1000);
    t.0.key(Key::Enter, Mods::NONE);
    schermo(&mut t);
    let n = pacchetti::elenco(&t.0.fs)[0];
    assert!(t.0.fs.node(pacchetti::file_di(&t.0.fs, n).unwrap()).name.ends_with(".hmac"));
    t.1 = t.0.open(AppKind::Terminal, None);
    assert_eq!(t.run("prova; echo $?"), "420.5 0 errori\n0");

    // Uno troppo grande per la memoria del sistema lo scioglie l'officina.
    let via = pacchetti::file_di(&t.0.fs, n).unwrap();
    assert!(t.0.fs.trash_it(via).is_ok());
    HEAP.store(200_000, Ordering::Relaxed);
    t.1 = t.0.open(AppKind::Installer, Some(dmg));
    for _ in 0..2 {
        (0..200).for_each(|_| t.wait(20));
        schermo(&mut t);
        t.wait(1000);
        t.0.key(Key::Enter, Mods::NONE);
    }
    HEAP.store(64 << 20, Ordering::Relaxed);
    let a = pacchetti::app(pacchetti::elenco(&t.0.fs)[0]).unwrap();
    assert_eq!((a.id.as_str(), a.version, a.entry.as_str()), ("mac.prova", [1, 2, 3], "Applications/Prova.app/Contents/MacOS/prova"));
}

/// Un `.exe` nel Terminale: vede la cartella in cui si è, e uno con le finestre si apre come il suo file.
#[test]
fn programma_windows() {
    let _t = TURNO.lock().unwrap_or_else(|e| e.into_inner());
    ganci(&[]);
    let mut d = Desk::new(1280, 800, 256);
    d.tick(1000);
    let docs = d.fs.docs;
    let exe = include_bytes!("../../apps/bin/win-ciao-x86_64.exe");
    let mut finestre = exe.to_vec();
    let pe = u32::from_le_bytes(exe[0x3C..0x40].try_into().unwrap()) as usize;
    finestre[pe + 24 + 68] = 2;
    for (n, b) in [("ciao.exe", exe.to_vec()), ("finestre.exe", finestre)] {
        let len = b.len() as u64;
        d.fs.add(docs, n, Kind::Office(b), len, 0);
    }
    let id = d.open(AppKind::Terminal, None);
    let mut t = T(d, id, 1000);
    t.term().cd(docs);
    assert_eq!(t.run("./ciao.exe; echo $?"), "ciao da Windows\n3");
    assert_eq!(t.run("./ciao.exe | tr a-z A-Z"), "CIAO DA WINDOWS");
    assert_eq!(t.run("./finestre.exe"), "");
    let v = t.0.window_ids();
    assert_eq!(v.iter().filter_map(|&i| t.0.app_of(i).map(|a| a.kind())).collect::<Vec<_>>(), [AppKind::Terminal, AppKind::Installer]);
}

/// Un programma di installazione (`scarta/tests/prova.nsi`, `prova.wxs`): non si esegue, se ne prendono i file.
#[test]
fn programma_di_installazione() {
    let _t = TURNO.lock().unwrap_or_else(|e| e.into_inner());
    ganci(include_bytes!("../../apps/bin/officina-x86_64.gz"));
    let mut d = Desk::new(1280, 800, 256);
    d.tick(1000);
    // Uno script parte, un testo si legge; e chi parte si può leggere, e al contrario.
    let codice = Kind::Code(String::new());
    for (nome, apre, anche) in [("a.py", AppKind::Installer, AppKind::Editor), ("a.SH", AppKind::Installer, AppKind::Editor), ("a.lua", AppKind::Editor, AppKind::Installer), ("a.rs", AppKind::Editor, AppKind::Preview)] {
        let v = haiku_desk::app::apps_for_file(&codice, nome);
        assert!(v[0] == apre && v.contains(&anche), "{nome}: {v:?}");
    }
    assert_eq!(haiku_desk::app::app_for_file(&Kind::Office(Vec::new()), "a.jar"), AppKind::Installer);
    // Un programma Linux sciolto si riconosce dai byte, una libreria no; un archivio può averne dentro uno.
    let elf = |tipo| {
        let mut b = [b"\x7fELF\x01\x01\x01", &[0; 93][..]].concat();
        (b[16], b[18]) = (tipo, 3);
        Kind::Office(b)
    };
    assert_eq!([2, 3].map(|x| haiku_desk::app::app_for_file(&elf(x), "acroread") == AppKind::Installer), [true, false]);
    let v = haiku_desk::app::apps_for_file(&Kind::Office(Vec::new()), "xmms-1.2.10.tar.gz");
    assert!(v[0] != AppKind::Installer && v.contains(&AppKind::Installer), "{v:?}");
    for (nome, b) in [("prova.msi", &include_bytes!("../../scarta/tests/prova.msi")[..]), ("prova-setup.exe", include_bytes!("../../scarta/tests/prova-lzma.exe")), ("prova-inno.exe", include_bytes!("../../scarta/tests/prova-inno6.exe"))] {
        let dl = d.fs.downloads;
        let f = d.fs.add(dl, nome, Kind::Office(b.to_vec()), b.len() as u64, 0);
        let (capo, app) = haiku_desk::exe::leggi(&haiku_desk::exe::pacco(&d.fs, f).unwrap()).unwrap();
        // Anche i programmi oltre al primo si possono avviare.
        assert!(capo.files.iter().all(|v| v.path.ends_with(".exe") == (v.flags & haiku_pkg::EXEC != 0)));
        let mut file: Vec<String> = capo.files.into_iter().map(|v| v.path).collect();
        file.sort();
        assert_eq!(file, ["app/System.txt", "app/bin/ciao.exe", "app/dati/Appunti.txt", "app/finestra.exe", "app/mia.dll", "icona.png"]);
        assert_eq!((app.id.as_str(), app.name.as_str(), app.version, app.entry.as_str()), ("windows.prova-uno", "Prova Uno", [1, 2, 3], "app/finestra.exe"));
        assert_eq!(app.commands, ["app/finestra.exe", "app/bin/ciao.exe"]);
    }
    let f = d.fs.children(d.fs.downloads).into_iter().find(|&i| d.fs.node(i).name == "prova.msi").unwrap();
    let mut t = T(d, 0, 1000);
    t.1 = t.0.open(AppKind::Installer, Some(f));
    schermo(&mut t);
    t.wait(1000);
    t.0.key(Key::Enter, Mods::NONE);
    schermo(&mut t);
    assert_eq!(pacchetti::elenco(&t.0.fs).len(), 1);

    // Uno troppo grande per la memoria del sistema lo scioglie l'officina, che usa quella delle app.
    let via = pacchetti::file_di(&t.0.fs, pacchetti::elenco(&t.0.fs)[0]).unwrap();
    assert!(t.0.fs.trash_it(via).is_ok());
    HEAP.store(1024, Ordering::Relaxed);
    let f = t.0.fs.children(t.0.fs.downloads).into_iter().find(|&i| t.0.fs.node(i).name == "prova-inno.exe").unwrap();
    t.1 = t.0.open(AppKind::Installer, Some(f));
    for _ in 0..2 {
        (0..200).for_each(|_| t.wait(20));
        schermo(&mut t);
        t.wait(1000);
        t.0.key(Key::Enter, Mods::NONE);
    }
    HEAP.store(64 << 20, Ordering::Relaxed);
    let a = pacchetti::app(pacchetti::elenco(&t.0.fs)[0]).unwrap();
    assert_eq!((a.id.as_str(), a.name.as_str(), a.version, a.entry.as_str()), ("windows.prova-uno", "Prova Uno", [1, 2, 3], "app/finestra.exe"));
}

/// Un programma con la sua cartella (`apps/win/portatile.c`): nel pacchetto entra tutta, il programma parte da lì, e quello
/// che ci scrive lo ritrova la volta dopo.
#[test]
fn cartella_del_programma() {
    let _t = TURNO.lock().unwrap_or_else(|e| e.into_inner());
    ganci(&[]);
    let mut d = Desk::new(1280, 800, 256);
    d.tick(1000);
    let exe = include_bytes!("../../apps/bin/win-portatile-x86_64.exe");
    let cartella = |fs: &mut haiku_desk::fs::Fs, dove| {
        let c = fs.mkdir(dove, "Portatile", 0);
        let bin = fs.mkdir(c, "bin", 0);
        let dati = fs.mkdir(bin, "Dati", 0);
        fs.add(dati, "testo.txt", Kind::Text("trovato".into()), 7, 0);
        fs.add(c, "leggimi.txt", Kind::Text("ciao".into()), 4, 0);
        fs.add(bin, "Portatile 1.exe", Kind::Office(exe.to_vec()), exe.len() as u64, 0)
    };
    let docs = d.fs.docs;
    let f = cartella(&mut d.fs, docs);
    let b = haiku_desk::exe::pacco(&d.fs, f).unwrap();
    let file: Vec<String> = haiku_desk::exe::leggi(&b).unwrap().0.files.into_iter().map(|v| v.path).collect();
    assert_eq!(file, ["app/bin/Dati/testo.txt", "app/bin/Portatile 1.exe", "app/leggimi.txt"]);
    // Fra le cose della persona, invece, il programma si prende da solo.
    let solo = d.fs.add(docs, "portatile.exe", Kind::Office(exe.to_vec()), exe.len() as u64, 0);
    let s = haiku_desk::exe::pacco(&d.fs, solo).unwrap();
    assert_eq!(haiku_desk::exe::leggi(&s).unwrap().0.files.len(), 1);
    // Uno da terminale prende il nome corto, col quale si chiama.
    let c = d.fs.mkdir(docs, "eco", 0);
    let ciao = include_bytes!("../../apps/bin/win-ciao-x86_64.exe");
    let eco = d.fs.add(c, "eco-windows-amd64.exe", Kind::Office(ciao.to_vec()), ciao.len() as u64, 0);
    let e = haiku_desk::exe::pacco(&d.fs, eco).unwrap();
    assert_eq!(haiku_desk::exe::leggi(&e).unwrap().1.commands, ["app/eco.exe"]);
    // La scheda dice che dentro c'è tutto.
    let mut t = T(d, 0, 1000);
    t.1 = t.0.open(AppKind::Installer, Some(f));
    schermo(&mut t);
    t.wait(1000);
    t.0.key(Key::Enter, Mods::NONE);
    schermo(&mut t);
    let n = pacchetti::elenco(&t.0.fs)[0];
    t.0.close(t.1);
    schermo(&mut t);
    for volta in 1..=3 {
        t.1 = t.0.open(AppKind::Pkg(n), None);
        schermo(&mut t);
        assert_eq!(titoli(&mut t), [format!("trovato, volta {volta}")]);
        // Un indirizzo del web: decide la persona, ogni volta, e lo apre il Browser.
        if volta < 3 {
            let id = t.1;
            t.0.key(Key::Char('l'), Mods::NONE);
            titolo(&mut t, "aperto");
            schermo(&mut t);
            let (testo, tasti) = t.0.fascia_di(id).unwrap();
            assert!(testo.ends_with("vuole aprire prova.example."), "{testo}");
            let r = tasti[volta - 1];
            clic(&mut t, (r.cx(), r.cy()), false);
            schermo(&mut t);
            assert!(t.0.fascia_di(id).is_none());
            let web: Vec<u32> = t.0.window_ids().into_iter().filter(|&w| w != id).collect();
            assert_eq!(web.len(), 2 - volta);
            for w in web {
                let a = t.0.app_of(w).unwrap();
                assert_eq!((a.kind(), a.keep().unwrap().as_str()), (AppKind::Browser, "https://prova.example/pagina?a=1"));
                t.0.close(w);
            }
            schermo(&mut t);
        }
        // Ne avvia un altro e si chiude: l'app è quello che resta, e i tasti vanno a lui.
        if volta == 3 {
            t.0.key(Key::Char('f'), Mods::NONE);
            (0..200).for_each(|_| if t.0.window_ids().len() < 2 { t.wait(20) });
            schermo(&mut t);
            assert_eq!(titoli(&mut t), ["trovato, volta 3", "secondo"]);
            t.0.close(t.1);
            schermo(&mut t);
            titolo(&mut t, "secondo");
        }
        // Un tasto lo chiude: i suoi file si salvano.
        t.0.key(Key::Char('x'), Mods::NONE);
        schermo(&mut t);
        assert!(t.0.window_ids().is_empty());
    }
}

/// Mette il programma `b` in Documenti e lo apre senza installarlo: il suo foglio.
fn apri(b: &[u8]) -> (T, u32) {
    apri_con(b, "", if b.starts_with(&[0xD0, 0xCF]) { "programma.msi" } else { "programma.exe" })
}

/// Lo stesso, col suo nome, e con la cartella `dir` in cui sta coi suoi file (vuoto: nessuna).
fn apri_con(b: &[u8], dir: &str, nome: &str) -> (T, u32) {
    ganci(&[]);
    let mut d = Desk::new(1280, 800, 256);
    d.tick(1000);
    let mut docs = d.fs.docs;
    if !dir.is_empty() {
        fn metti(fs: &mut haiku_desk::fs::Fs, dove: haiku_desk::fs::Id, dir: &std::path::Path) {
            for e in std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()) {
                let n = e.file_name().unwrap().to_str().unwrap();
                if e.is_dir() {
                    let c = fs.mkdirs(dove, n, 0);
                    metti(fs, c, &e);
                } else {
                    let b = std::fs::read(&e).unwrap();
                    let l = b.len() as u64;
                    fs.add(dove, n, Kind::Office(b), l, 0);
                }
            }
        }
        docs = d.fs.mkdirs(docs, "programma", 0);
        metti(&mut d.fs, docs, std::path::Path::new(dir));
    }
    let exe = d.fs.lookup(docs, nome).unwrap_or_else(|| d.fs.add(docs, nome, Kind::Office(b.to_vec()), b.len() as u64, 0));
    let a = haiku_desk::exe::leggi(&haiku_desk::exe::pacco(&d.fs, exe).unwrap()).unwrap().1;
    let n = pacchetti::prova(&mut d.fs, exe, a).unwrap();
    // `DATO`: un file della persona da aprire con lui.
    let dato = std::env::var("DATO").ok().map(|f| {
        let b = std::fs::read(&f).unwrap();
        let (l, docs) = (b.len() as u64, d.fs.docs);
        d.fs.add(docs, f.rsplit('/').next().unwrap(), Kind::Office(b), l, 0)
    });
    let id = d.open(AppKind::Pkg(n), dato);
    (T(d, id, 1000), id)
}

/// Fa passare `giri` decimi di secondo, disegnando.
fn disegna(t: &mut T, giri: u32) -> std::sync::MutexGuard<'static, Vec<u32>> {
    // Di ogni fotogramma arriva solo quello che cambia: il resto è quello di prima.
    static PX: Mutex<Vec<u32>> = Mutex::new(Vec::new());
    let mut px = PX.lock().unwrap();
    px.resize(1280 * 800, 0);
    for _ in 0..giri {
        t.wait(100);
        t.0.frame(&mut px, 1280);
    }
    px
}

/// Aspetta che si fermi tutto e ridà lo schermo; con `FOTO=cartella` lo salva.
fn schermo(t: &mut T) -> Vec<u32> {
    static FOTO: AtomicU32 = AtomicU32::new(1);
    // Il fuoco lo sa chi disegna: più di un giro, perché il programma risponda.
    let px = disegna(t, 4);
    if let Ok(c) = std::env::var("FOTO") {
        let mut b = b"P6 1280 800 255\n".to_vec();
        px.iter().for_each(|p| b.extend(&p.to_be_bytes()[1..]));
        std::fs::write(format!("{c}/scrivania-{:02}.ppm", FOTO.fetch_add(1, Ordering::Relaxed)), b).unwrap();
    }
    px.clone()
}

fn titoli(t: &mut T) -> Vec<String> {
    let nulla = haiku_desk::fs::Fs::default();
    t.0.window_ids().into_iter().map(|i| t.0.app_of(i).unwrap().title(&nulla)).collect()
}

/// Aspetta che l'unica finestra abbia questo titolo.
fn titolo(t: &mut T, come: &str) {
    for _ in 0..500 {
        if titoli(t) == [come] {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
        t.wait(20);
    }
    panic!("{:?} invece di {come}", titoli(t));
}

/// Un clic in (x, y) dello schermo.
fn clic(t: &mut T, (x, y): (i32, i32), right: bool) {
    t.0.pointer(x, y);
    t.0.event(Event::Button { left: !right, right, middle: false });
    t.0.event(Event::Button { left: false, right: false, middle: false });
}

/// I comandi di AppKit (`apps/mac/comandi.m`): ogni gesto cambia il titolo. Poi salva un file dalla nostra finestra, e Invio è «Fine».
#[test]
fn finestra_mac() {
    comandi(include_bytes!("../../apps/bin/mac-comandi-x86_64"));
}
/// Gli stessi, per Apple Silicon: tradotti mentre girano.
#[test]
fn finestra_mac_arm() {
    comandi(include_bytes!("../../apps/bin/mac-comandi-arm64"));
}
fn comandi(prog: &[u8]) {
    let _t = TURNO.lock().unwrap_or_else(|e| e.into_inner());
    let (mut t, id) = apri_con(prog, "", "comandi");
    schermo(&mut t);
    titolo(&mut t, "Comandi");
    let tasto = |t: &mut T, k| { t.0.key(k, Mods::NONE); schermo(t); };
    let premi = |t: &mut T, x: i32, y: i32| { let f = t.0.frame_of(id).unwrap(); clic(t, (f.x + x, f.b() - 300 + y), false); schermo(t); };
    tasto(&mut t, Key::Char('x'));
    titolo(&mut t, "tasto x");
    // Con AltGr, premuto e lasciato prima che il programma legga.
    t.text("@");
    schermo(&mut t);
    titolo(&mut t, "tasto @");
    // I suoi menu sono nella barra di sistema, al posto dei nostri: il primo si apre dal nome.
    let voci = |v: &[MenuItem]| v.iter().map(|x| format!("{}{}{} {}", if x.checked { "✓" } else { "" }, if x.enabled { "" } else { "-" }, x.label, x.key)).collect::<Vec<_>>().join("|");
    let menu = |t: &mut T| { let a = t.0.app_of(id).unwrap(); (voci(&a.menu_nome().unwrap()), a.menus(&Default::default()).iter().map(|(n, v)| format!("{n}: {}", voci(v))).collect::<Vec<_>>()) };
    assert_eq!(menu(&mut t), ("Informazioni su Comandi |- |Esci da Comandi Ctrl Q".into(), vec!["Vista: Griglia Ctrl G|-Di nessuno |Zoom › Doppio Ctrl Maiusc D|- |Zoom › Vicino Ctrl +".into()]));
    let barra = |t: &mut T, n: &str| {
        if t.0.isola_view().iter().all(|v| v.1 != n) {
            let r = t.0.freccia_isola();
            clic(t, (r.cx(), r.cy()), false);
        }
        let r = t.0.isola_view().into_iter().find(|v| v.1 == n).unwrap().0;
        clic(t, (r.cx(), r.cy()), false);
        schermo(t);
    };
    let voce = |t: &mut T, i| { let r = t.0.menu_rect_of(i); clic(t, (r.cx(), r.cy()), false); schermo(t); };
    barra(&mut t, "");
    assert_eq!(t.0.isola_view().iter().map(|v| &v.1[..]).collect::<Vec<_>>(), ["", "Vista"]);
    voce(&mut t, 0);
    titolo(&mut t, "voce Informazioni su Comandi 1");
    barra(&mut t, "Vista");
    voce(&mut t, 0);
    titolo(&mut t, "voce Griglia 1");
    assert!(menu(&mut t).1[0].starts_with("Vista: ✓Griglia"));
    t.0.key(Key::Char('g'), Mods { ctrl: true, ..Mods::NONE });
    schermo(&mut t);
    titolo(&mut t, "voce Griglia 0");
    // Un menu dentro il menu si apre di fianco: col puntatore, poi coi tasti.
    let righe = |t: &mut T| t.0.menu_view().into_iter().map(|v| v.1).collect::<Vec<_>>();
    barra(&mut t, "Vista");
    assert_eq!(righe(&mut t), ["Griglia", "-", "Zoom"]);
    let r = t.0.menu_rect_of(2);
    t.0.pointer(r.cx(), r.cy());
    assert_eq!(righe(&mut t), ["Griglia", "-", "Zoom", "Doppio", "", "Vicino"]);
    let r = t.0.menu_view()[3].0;
    clic(&mut t, (r.cx(), r.cy()), false);
    schermo(&mut t);
    titolo(&mut t, "voce Doppio 1");
    barra(&mut t, "Vista");
    for k in [Key::Down, Key::Down, Key::Right, Key::Left, Key::Right, Key::Enter] {
        tasto(&mut t, k);
    }
    titolo(&mut t, "voce Doppio 0");
    premi(&mut t, 30, 79);
    titolo(&mut t, "Ricorda la scelta 0");
    premi(&mut t, 250, 113);
    titolo(&mut t, "Grande 1");
    premi(&mut t, 120, 154);
    tasto(&mut t, Key::Down);
    tasto(&mut t, Key::Enter);
    titolo(&mut t, "Documento PDF 2");
    premi(&mut t, 287, 266);
    tasto(&mut t, Key::Esc);
    titolo(&mut t, "avviso 1001");
    premi(&mut t, 182, 266);
    t.text("nota");
    tasto(&mut t, Key::Enter);
    titolo(&mut t, "salvato");
    t.wait(3000);
    let n = t.0.fs.lookup(t.0.fs.docs, "nota.txt").unwrap();
    assert!(matches!(&t.0.fs.node(n).kind, Kind::Text(s) if s == "ciao dal Mac\n"));
    tasto(&mut t, Key::Enter);
    t.wait(200);
    assert!(t.0.window_ids().is_empty());
}

/// Un programma con le finestre (`apps/win/finestra.c`): ognuna è un foglio, e chiusa l'ultima il programma finisce.
/// Con `FOTO=cartella` salva quello che si vede.
#[test]
fn finestre() {
    finestre_di(include_bytes!("../../apps/bin/win-finestra-x86_64.exe"));
    finestre_di(include_bytes!("../../apps/bin/win-finestra-i686.exe"));
}
fn finestre_di(b: &[u8]) {
    let _t = TURNO.lock().unwrap_or_else(|e| e.into_inner());
    let (mut t, id) = apri(b);
    // Il punto (x, y) della finestra: sopra ha solo l'intestazione.
    let punto = |t: &T, id: u32, h: i32, x: i32, y: i32| { let f = t.0.frame_of(id).unwrap(); (f.x + x, f.b() - h + y) };
    let vai = |t: &mut T, (x, y): (i32, i32)| t.0.pointer(x, y);
    let tasto = |t: &mut T, left: bool, right: bool| t.0.event(Event::Button { left, right, middle: false });
    schermo(&mut t);
    assert_eq!(titoli(&mut t), ["Prova delle finestre"]);
    let f = t.0.frame_of(id).unwrap();
    assert_eq!((f.w, f.h > 280 && f.h < 340), (440, true), "{f:?}");
    // Tastiera, e un clic sul riquadro.
    t.text("ciao");
    let p = punto(&t, id, 280, 60, 245);
    vai(&mut t, p);
    tasto(&mut t, true, false);
    schermo(&mut t);
    tasto(&mut t, false, false);
    // Tasto destro nell'angolo: un riquadro che esce dalla finestra; il clic è suo anche lì, e se ne va.
    let p = punto(&t, id, 280, 425, 265);
    let prima = schermo(&mut t);
    clic(&mut t, p, true);
    let (fuori, qui) = ((p.0 + 40, p.1 + 25), ((p.1 + 25) * 1280 + p.0 + 100) as usize);
    let cambia = |s: Vec<u32>| s[qui] != prima[qui];
    assert!(cambia(schermo(&mut t)));
    assert_eq!(titoli(&mut t), ["Cliccato"]);
    clic(&mut t, fuori, false);
    assert!(!cambia(schermo(&mut t)));
    // Tirata dall'angolo: il programma si ridisegna alla misura nuova.
    let f = t.0.frame_of(id).unwrap();
    vai(&mut t, (f.r() - 2, f.b() - 2));
    tasto(&mut t, true, false);
    vai(&mut t, (f.r() + 98, f.b() + 48));
    tasto(&mut t, false, false);
    // F2: un'altra finestra, un altro foglio, che non si tira.
    t.0.key(Key::F(2), Mods::NONE);
    schermo(&mut t);
    assert_eq!(titoli(&mut t), ["Cliccato", "Seconda"]);
    let due = t.0.window_ids()[1];
    let g = t.0.frame_of(due).unwrap();
    vai(&mut t, (g.r() - 2, g.b() - 2));
    tasto(&mut t, true, false);
    vai(&mut t, (g.r() + 50, g.b() + 50));
    tasto(&mut t, false, false);
    assert_eq!((t.0.frame_of(due).unwrap().w, t.0.frame_of(id).unwrap().w), (g.w, f.w + 100));
    // La chiusura la decide il programma: chiusa la seconda la prima resta, chiusa la prima ha finito.
    t.0.close(due);
    t.wait(200);
    assert_eq!(titoli(&mut t), ["Cliccato"]);
    schermo(&mut t);
    t.0.close(id);
    t.wait(200);
    assert!(t.0.window_ids().is_empty() && t.0.closed_rect().is_none());
}

/// Un dialogo vero (`apps/win/controlli.c`): menu a tendina, appunti, un avviso che ferma la finestra sotto.
#[test]
fn dialogo_windows() {
    dialogo_windows_di(include_bytes!("../../apps/bin/win-controlli-x86_64.exe"));
    dialogo_windows_di(include_bytes!("../../apps/bin/win-controlli-i686.exe"));
}
fn dialogo_windows_di(b: &[u8]) {
    const CTRL: Mods = Mods { ctrl: true, ..Mods::NONE };
    let _t = TURNO.lock().unwrap_or_else(|e| e.into_inner());
    let (mut t, id) = apri(b);
    schermo(&mut t);
    assert_eq!(titoli(&mut t), ["Controlli"]);
    let punto = |t: &T, x: i32, y: i32| { let f = t.0.frame_of(id).unwrap(); (f.x + x, f.b() - 356 + y) };
    // Quello che si copia altrove si incolla qui, e il contrario.
    t.0.clip = "Ivan".into();
    t.0.key(Key::Char('v'), CTRL);
    t.text(" M");
    t.0.key(Key::Char('a'), CTRL);
    t.0.key(Key::Char('c'), CTRL);
    schermo(&mut t);
    assert_eq!(t.0.clip, "Ivan M");
    // L'avviso sta davanti, e un clic sulla finestra ferma sotto lo riporta lì.
    let p = punto(&t, 58, 331);
    clic(&mut t, p, false);
    schermo(&mut t);
    assert_eq!(titoli(&mut t), ["Controlli", "Avviso"]);
    let p = punto(&t, 20, 20);
    clic(&mut t, p, false);
    schermo(&mut t);
    assert_eq!(titoli(&mut t), ["Controlli", "Avviso"]);
    t.0.key(Key::Enter, Mods::NONE);
    schermo(&mut t);
    assert_eq!(titoli(&mut t), ["Controlli"]);
    // In fondo allo schermo la tendina si apre in su; un clic sul titolo la chiude.
    let f = t.0.frame_of(id).unwrap();
    t.0.pointer(f.cx(), f.y + 8);
    t.0.event(Event::Button { left: true, right: false, middle: false });
    t.0.pointer(f.cx(), 630);
    t.0.event(Event::Button { left: false, right: false, middle: false });
    let prima = schermo(&mut t);
    let p = punto(&t, 200, 94);
    clic(&mut t, p, false);
    let su = ((p.1 - 78) * 1280 + p.0) as usize;
    assert_ne!(schermo(&mut t)[su], prima[su]);
    clic(&mut t, (f.cx(), 630), false);
    assert_eq!(schermo(&mut t)[su], prima[su]);
}

/// Barra degli strumenti, cartellino, schede, cursore, frecce e una casella col filtro del programma (`apps/win/barre.c`).
#[test]
fn barre_windows() {
    let _t = TURNO.lock().unwrap_or_else(|e| e.into_inner());
    let (mut t, id) = apri(include_bytes!("../../apps/bin/win-barre-x86_64.exe"));
    let prima = schermo(&mut t);
    let f = t.0.frame_of(id).unwrap();
    let sotto = ((f.y + 94) * 1280 + f.x + 100) as usize;
    // Fermo su un pulsante, il cartellino arriva dopo mezzo secondo (del programma: orologio vero) e se ne va col puntatore.
    t.0.pointer(f.x + 40, f.y + 60);
    schermo(&mut t);
    std::thread::sleep(Duration::from_millis(550));
    assert_ne!(schermo(&mut t)[sotto], prima[sotto]);
    t.0.pointer(f.x + 300, f.y + 60);
    assert_eq!(schermo(&mut t)[sotto], prima[sotto]);
    let fa = |t: &mut T, x: i32, y: i32| {
        clic(t, (f.x + x, f.y + y), false);
        schermo(t);
        titoli(t).remove(0)
    };
    // Una spunta sua, poi una sola accesa nel gruppo; quello spento non risponde.
    assert_eq!(fa(&mut t, 100, 60), "comando 103, 110");
    assert_eq!(fa(&mut t, 152, 60), "comando 105, 101");
    assert_eq!(fa(&mut t, 67, 60), "comando 105, 101");
    assert_eq!(fa(&mut t, 150, 102), "scheda 71");
    // Le frecce, coi punti delle migliaia; il cursore va dove si preme.
    assert_eq!(fa(&mut t, 372, 162), "frecce 999+1");
    assert_eq!(fa(&mut t, 372, 162), "frecce 1000+1");
    assert_eq!(fa(&mut t, 200, 170), "cursore 7");
    // Il filtro del programma vede i tasti prima della casella.
    fa(&mut t, 200, 207);
    t.text("CiAO");
    schermo(&mut t);
    assert_eq!(fa(&mut t, 200, 243), "ciao|1.001");
}

/// Impostazioni a schede (`apps/win/schede.c`): una pagina può non farsi lasciare, Applica e OK le salvano. Poi copiare,
/// spostare e cancellare cartelle.
#[test]
fn schede_windows() {
    let _t = TURNO.lock().unwrap_or_else(|e| e.into_inner());
    let (mut t, _) = apri(include_bytes!("../../apps/bin/win-schede-x86_64.exe"));
    schermo(&mut t);
    t.text("i");
    schermo(&mut t);
    let f = t.0.frame_of(*t.0.window_ids().last().unwrap()).unwrap();
    let fa = |t: &mut T, x: i32, y: i32| {
        clic(t, (f.x + x, f.y + y), false);
        schermo(t);
        titoli(t).remove(0)
    };
    let (generali, avanzate, spunta, testo) = ((48, 64), (126, 64), (36, 111), (130, 145));
    let (ok, applica) = ((101, 279), (290, 279));
    assert_eq!(titoli(&mut t), ["davanti1 ", "Impostazioni"]);
    // Applica è spento finché non cambia niente.
    assert_eq!(fa(&mut t, applica.0, applica.1), "davanti1 ");
    fa(&mut t, spunta.0, spunta.1);
    assert_eq!(fa(&mut t, applica.0, applica.1), "davanti1 lascia1 applica1 ");
    assert_eq!(fa(&mut t, avanzate.0, avanzate.1), "davanti1 lascia1 applica1 lascia1 davanti2 ");
    fa(&mut t, testo.0, testo.1);
    for _ in 0..8 {
        t.0.key(Key::Backspace, Mods::NONE);
    }
    t.text("no");
    schermo(&mut t);
    assert_eq!(fa(&mut t, generali.0, generali.1), "davanti1 lascia1 applica1 lascia1 davanti2 lascia2 ");
    assert_eq!(fa(&mut t, ok.0, ok.1), "davanti1 lascia1 applica1 lascia1 davanti2 lascia2 lascia2 ");
    fa(&mut t, testo.0, testo.1);
    t.text("!");
    assert_eq!(fa(&mut t, ok.0, ok.1), "davanti1 lascia1 applica1 lascia1 davanti2 lascia2 lascia2 lascia2 applica1 applica2 = 1");
    assert_eq!(titoli(&mut t).len(), 1);
    // Cancellare per sempre si chiede, e Invio da solo dice di no.
    t.text("f");
    schermo(&mut t);
    assert_eq!(titoli(&mut t).len(), 2);
    t.0.key(Key::Tab, Mods::NONE);
    t.0.key(Key::Enter, Mods::NONE);
    schermo(&mut t);
    assert_eq!(titoli(&mut t), ["01 01 0000"]);
}

/// Le fasce e il menu a tendina con le figure (`apps/win/fasce.c`).
#[test]
fn fasce_windows() {
    let _t = TURNO.lock().unwrap_or_else(|e| e.into_inner());
    let (mut t, id) = apri(include_bytes!("../../apps/bin/win-fasce-x86_64.exe"));
    schermo(&mut t);
    let f = t.0.frame_of(id).unwrap();
    let fa = |t: &mut T, x: i32, y: i32| {
        clic(t, (f.x + x, f.y + y), false);
        schermo(t);
        titoli(t).remove(0)
    };
    let tasto = |t: &mut T, k: Key| {
        t.0.key(k, Mods::NONE);
        schermo(t);
        titoli(t).remove(0)
    };
    assert_eq!(fa(&mut t, 21, 56), "2 fasce 1 riga 1 barra100 ");
    fa(&mut t, 300, 56);
    t.text("ciao");
    assert_eq!(tasto(&mut t, Key::Enter), "2 fasce 1 riga 1 barra100 scritto ciao 1 -1 ");
    // Dall'elenco, e di nuovo a mano.
    fa(&mut t, 422, 56);
    assert_eq!(fa(&mut t, 300, 110), "2 fasce 1 riga 1 barra100 scritto ciao 1 -1 scelta uno.txt 71 ");
    tasto(&mut t, Key::Esc);
    assert_eq!(tasto(&mut t, Key::Enter), "2 fasce 1 riga 1 barra100 scritto ciao 1 -1 scelta uno.txt 71 esc scritto lasciato 0 -1 ");
}

/// Finestre dentro la finestra (`apps/win/documenti.c`), i tasti del titolo fatti dal programma, e un file o una cartella.
#[test]
fn documenti_windows() {
    let _t = TURNO.lock().unwrap_or_else(|e| e.into_inner());
    let (mut t, id) = apri(include_bytes!("../../apps/bin/win-documenti-x86_64.exe"));
    schermo(&mut t);
    let f = t.0.frame_of(id).unwrap();
    let (rosso, blu) = (0xC8_0000, 0xC8);
    // Quello che è successo dopo un tasto, il documento davanti, e il colore in mezzo.
    let mut prima = String::new();
    let mut fa = |t: &mut T, k: Key, ctrl: bool| {
        t.0.key(k, Mods { ctrl, ..Mods::NONE });
        let px = schermo(t);
        let v = titoli(t).remove(0);
        let nuovo = v[..v.rfind(" - ").unwrap()].to_string();
        let r = (nuovo[prima.len()..].to_string(), v[v.rfind(" - ").unwrap() + 3..].to_string(), px[f.cy() as usize * 1280 + f.cx() as usize] & 0xFF_FFFF);
        prima = nuovo;
        r
    };
    let di = |s: &str, d: &str, c: u32| (s.to_string(), d.to_string(), c);
    // La «q» se la tiene chi guarda i tasti.
    assert_eq!(fa(&mut t, Key::Char('q'), false), di("4 nate, 4 voci, schermo 1 sopra ", "[due]", rosso));
    t.0.pointer(f.x - 40, f.cy());
    assert_eq!(fa(&mut t, Key::Char('m'), false), di("tasti 2 pieno 1 via ", "[due]", rosso));
    assert_eq!(fa(&mut t, Key::F(6), true), di("", "[uno]", blu));
    assert_eq!(fa(&mut t, Key::F(6), true), di("", "[due]", rosso));
    // Grande quanto lo schermo e poi com'era: il documento lo riempie sempre.
    fa(&mut t, Key::Char('g'), false);
    assert!(t.0.frame_of(id).unwrap().w > 1200);
    assert_eq!(fa(&mut t, Key::Char('m'), false), di("tasti 6 pieno 1 ", "[due]", rosso));
    fa(&mut t, Key::Char('g'), false);
    assert_eq!(t.0.frame_of(id), Some(f));
    // Una cartella, poi un file.
    fa(&mut t, Key::Char('s'), false);
    assert_eq!(titoli(&mut t)[1], "Apri");
    assert_eq!(fa(&mut t, Key::Enter, false).0, "cartella Documents ");
    let docs = t.0.fs.docs;
    t.0.fs.add(docs, "zeta.txt", Kind::Text("riga".into()), 4, 0);
    fa(&mut t, Key::Char('s'), false);
    "zeta".chars().for_each(|c| _ = fa(&mut t, Key::Char(c), false));
    assert_eq!(fa(&mut t, Key::Enter, false).0, "file zeta.txt ");
    // Uno si chiude, e davanti va l'altro; poi la finestra si riduce.
    assert_eq!(fa(&mut t, Key::Char('c'), false), di("", "[uno]", blu));
    fa(&mut t, Key::Char('r'), false);
    assert_ne!(t.0.top_index(), Some(0));
}

/// Chi si disegna il titolo da sé (`apps/win/titolo.c`) ne mostra uno solo, il nostro: le sue linguette ci salgono e i suoi
/// tasti non si vedono, né quando sta su né quando resta sotto perché non ci sta.
#[test]
fn titolo_windows() {
    let _t = TURNO.lock().unwrap_or_else(|e| e.into_inner());
    let (mut t, id) = apri(include_bytes!("../../apps/bin/win-titolo-x86_64.exe"));
    let (rosso, blu) = (0xC8_0000, 0xC8);
    let mut px = schermo(&mut t);
    let f = t.0.frame_of(id).unwrap();
    let r = t.0.riga_salita(id).expect("la riga non è salita");
    assert_eq!((r.w, r.h), (180, 30));
    let a = |px: &[u32], x: i32, y: i32| px[(y * 1280 + x) as usize] & 0xFF_FFFF;
    let neri = |px: &[u32]| (f.y..f.y + 90).any(|y| (f.r() - 90..f.r() - 4).filter(|&x| a(px, x, y) == 0).count() > 30);
    assert_eq!((a(&px, r.x + 40, r.cy()), a(&px, r.x + 130, r.cy()), a(&px, f.cx(), f.cy())), (rosso, blu, rosso));
    assert!(!neri(&px));
    // La seconda linguetta, premuta nel nostro titolo.
    t.0.click(r.x + 130, r.cy());
    px = schermo(&mut t);
    assert_eq!(a(&px, f.cx(), f.cy()), blu);
    assert_eq!(titoli(&mut t), ["programma"]);
    // Dieci non ci stanno: la riga torna sotto, senza i tasti, e lì non si preme niente.
    t.0.key(Key::Char('t'), Mods::NONE);
    t.wait(400);
    px = schermo(&mut t);
    assert_eq!(t.0.riga_salita(id), None);
    assert!(!neri(&px));
    let giu = (f.y..f.cy()).find(|&y| a(&px, f.x + 60, y) == rosso).expect("le linguette non si vedono");
    t.0.click(f.r() - 20, giu + 8);
    // Senza linguette la riga sparisce, e il titolo è quello del documento.
    t.0.key(Key::Char('n'), Mods::NONE);
    t.0.key(Key::Char('x'), Mods::NONE);
    t.wait(400);
    px = schermo(&mut t);
    assert!(!neri(&px));
    assert_eq!(titoli(&mut t), ["niente"]);
    // Le schede di Windows le mostra il sistema, a destra come le sue, e la riga del programma non c'è più.
    t.0.key(Key::Char('s'), Mods::NONE);
    t.wait(400);
    px = schermo(&mut t);
    assert_eq!(a(&px, f.cx(), f.cy()), rosso);
    let v = t.0.head_view(id);
    assert_eq!(v.iter().map(|x| &x.1[..]).collect::<Vec<_>>(), ["primo", "secondo", "terzo"]);
    assert!(v[2].0.r() > f.r() - 30 && t.0.riga_salita(id).is_some_and(|r| r.w == 0));
    t.0.click(v[1].0.cx(), v[1].0.cy());
    px = schermo(&mut t);
    assert_eq!(a(&px, f.cx(), f.cy()), blu);
}

/// Un programma che si disegna tutto da sé, come quelli fatti con Qt (`apps/win/dase.c`): testo per numero di disegno,
/// maschera di un'icona, Ctrl con una lettera, e un menu che non dice di chi è.
#[test]
fn dase_windows() {
    let _t = TURNO.lock().unwrap_or_else(|e| e.into_inner());
    let (mut t, id) = apri(include_bytes!("../../apps/bin/win-dase-x86_64.exe"));
    schermo(&mut t);
    t.0.key(Key::Char('o'), Mods { ctrl: true, ..Mods::NONE });
    schermo(&mut t);
    assert_eq!(titoli(&mut t), ["prove 15"]);
    let f = t.0.frame_of(id).unwrap();
    let (x, y) = (f.cx(), f.cy());
    clic(&mut t, (x, y), true);
    let px = schermo(&mut t);
    // Sta sopra la sua finestra, dove si è premuto, e non è una finestra in più.
    let rosso = |x: i32, y: i32| px[(y * 1280 + x) as usize] & 0xFF_FFFF == 0xC8_0000;
    assert!(rosso(x + 60, y + 40) && rosso(x + 110, y + 70) && !rosso(x - 4, y) && !rosso(x + 124, y));
    assert_eq!(titoli(&mut t), ["prove 15"]);
}

/// Il suono (`apps/win/suono.c`): un la a pezzi con `waveOut`, e insieme un altro suono che gira con DirectSound, a un'altra
/// frequenza e solo a destra. Si sentono giusti, senza buchi, e quando si fermano tacciono.
#[test]
fn suono_windows() {
    let _t = TURNO.lock().unwrap_or_else(|e| e.into_inner());
    let (mut t, _) = apri(include_bytes!("../../apps/bin/win-suono-x86_64.exe"));
    gira(&mut t, 600);
    // Le volte che la forza `x` cambia segno in un secondo, diviso due: la frequenza di un suono solo.
    let hertz = |v: &[i32], lato: usize, rate: u32| {
        let v: Vec<i32> = v.iter().skip(lato).step_by(2).copied().collect();
        v.windows(2).filter(|w| w[0] < 0 && w[1] >= 0).count() as f64 * rate as f64 / v.len() as f64
    };
    let prendi = || CASSA.lock().unwrap().as_mut().map(|c| (c.rate, std::mem::take(&mut c.sentito), std::mem::take(&mut c.vuoti))).unwrap();
    t.0.key(Key::Char('w'), Mods::NONE);
    gira(&mut t, 400);
    prendi();
    gira(&mut t, 1500);
    let (rate, v, vuoti) = prendi();
    // Un vuoto può farlo anche il computer che prova, se è sotto sforzo.
    assert!(rate == 44_100 && vuoti < 3, "{rate} {vuoti}");
    assert!((v.len() as i32 / 2 - 66_150).abs() < 6000, "{}", v.len() / 2);
    let (a, b) = (hertz(&v, 0, rate), hertz(&v, 1, rate));
    assert!((a - 440.0).abs() < 3.0 && (b - 440.0).abs() < 3.0, "{a} {b}");
    // Di continuo: fra un campione e l'altro mai un salto.
    let salto = v.chunks(2).zip(v.chunks(2).skip(1)).map(|(a, b)| (a[0] as i64 - b[0] as i64).abs()).max().unwrap();
    assert!(salto < 1 << 28, "{salto:#x}");
    t.0.key(Key::Char('d'), Mods::NONE);
    gira(&mut t, 400);
    prendi();
    gira(&mut t, 1500);
    let (_, v, vuoti) = prendi();
    // A sinistra solo il la; tolto quello, a destra l'altro.
    let solo: Vec<i32> = v.chunks(2).flat_map(|c| [c[0], (c[1] as i64 - c[0] as i64) as i32]).collect();
    let (a, b) = (hertz(&solo, 0, rate), hertz(&solo, 1, rate));
    assert!(vuoti < 3 && (a - 440.0).abs() < 3.0 && (b - 1000.0).abs() < 6.0, "{vuoti} {a} {b}");
    // I pezzi finiti (40 al secondo) e gli avvisi (uno al secondo) arrivano.
    let n: Vec<u32> = titoli(&mut t)[0].split(' ').map(|n| n.parse().unwrap()).collect();
    assert!((110..190).contains(&n[0]) && (1..=2).contains(&n[1]), "{n:?}");
    t.0.key(Key::Char('f'), Mods::NONE);
    gira(&mut t, 300);
    prendi();
    gira(&mut t, 300);
    assert_eq!((prendi().1.len(), titoli(&mut t)), (0, vec!["fermo 0 0".to_string()]));
}

/// Un gioco coi controller (`apps/win/gioco.c`): li vede solo mentre è davanti e la scrivania non lo copre, e allora
/// sono suoi; quando va dietro, la vibrazione che aveva lasciato smette.
#[test]
fn controller_windows() {
    use haiku_cushion::input::Pad;
    let _t = TURNO.lock().unwrap_or_else(|e| e.into_inner());
    *GIOCO.lock().unwrap() = Some(Pad { lx: 99, ..Pad::default() });
    let (mut t, _) = apri(include_bytes!("../../apps/bin/win-gioco-x86_64.exe"));
    t.disegna();
    gira(&mut t, 600);
    t.disegna();
    gira(&mut t, 100);
    assert_eq!(titoli(&mut t), ["0 99"]);
    assert!(PRESI.swap(false, Ordering::Relaxed) && TREMA.lock().unwrap().is_empty());
    *GIOCO.lock().unwrap() = Some(Pad { buttons: 1, lx: -7, ..Pad::default() });
    gira(&mut t, 200);
    assert_eq!((titoli(&mut t), std::mem::take(&mut *TREMA.lock().unwrap())), (vec!["1000 -7".to_string()], vec![(0x4000, 0x8000)]));
    t.0.open(AppKind::Terminal, None);
    gira(&mut t, 400);
    t.disegna();
    PRESI.store(false, Ordering::Relaxed);
    gira(&mut t, 200);
    assert_eq!((&titoli(&mut t)[0][..], std::mem::take(&mut *TREMA.lock().unwrap())[0]), ("0 0", (0, 0)));
    assert!(!PRESI.load(Ordering::Relaxed));
    *GIOCO.lock().unwrap() = None;
    gira(&mut t, 200);
    assert_eq!(titoli(&mut t)[0], "manca");
}

/// Alberi ed elenchi a colonne (`apps/win/elenchi.c`): si aprono, si ordinano, si scelgono, cambiano nome, e centomila voci
/// le tiene il programma.
#[test]
fn elenchi_windows() {
    let _t = TURNO.lock().unwrap_or_else(|e| e.into_inner());
    let (mut t, id) = apri(include_bytes!("../../apps/bin/win-elenchi-x86_64.exe"));
    schermo(&mut t);
    let f = t.0.frame_of(id).unwrap();
    let fa = |t: &mut T, x: i32, y: i32| {
        clic(t, (f.x + x, f.y + y), false);
        schermo(t);
        titoli(t).remove(0)
    };
    let tasto = |t: &mut T, k: Key, shift: bool| {
        t.0.key(k, Mods { shift, ..Mods::NONE });
        schermo(t);
        titoli(t).remove(0)
    };
    // L'albero: il ramo si riempie quando si apre; a sinistra si torna su; un altro clic sul nome lo cambia.
    assert_eq!(fa(&mut t, 60, 65), "ramo 1 di 4: Documenti");
    fa(&mut t, 25, 90);
    assert_eq!(fa(&mut t, 60, 115), "ramo 6 di 6: Cori");
    assert_eq!(tasto(&mut t, Key::Left, false), "ramo -2 di 6: Musica");
    fa(&mut t, 60, 90);
    // Il tempo di un doppio clic, sull'orologio vero: quello del programma.
    std::thread::sleep(Duration::from_millis(550));
    schermo(&mut t);
    t.text("Suoni");
    assert_eq!(tasto(&mut t, Key::Enter, false), "ramo -2 ora Suoni");
    // Le colonne mettono in ordine, coi testi che il programma dice solo quando servono.
    assert_eq!(fa(&mut t, 240, 60), "colonna 0, prima arancia");
    assert_eq!(fa(&mut t, 400, 60), "colonna 1, prima uva");
    // uva, arancia, pera, limone, Mela, fico.
    assert_eq!(fa(&mut t, 300, 117), "scelte 1: arancia");
    tasto(&mut t, Key::Down, true);
    assert_eq!(tasto(&mut t, Key::Down, true), "scelte 3: arancia pera limone");
    // L'elenco è sceso di una riga per far vedere l'ultima scelta: lì ora c'è la pera.
    assert_eq!(fa(&mut t, 213, 117), "spunta 0: 1");
    // Una lettera va alla voce che comincia così; F2 le cambia nome; Canc la toglie.
    assert_eq!(tasto(&mut t, Key::Char('m'), false), "scelte 1: Mela");
    tasto(&mut t, Key::F(2), false);
    t.text("kiwi");
    assert_eq!(tasto(&mut t, Key::Enter, false), "nome 4: kiwi");
    assert_eq!(tasto(&mut t, Key::Delete, false), "restano 5, tolti 2");
    // Icone piccole, in fila, icone, e di nuovo colonne: la quarta voce si sposta.
    assert_eq!([(); 4].map(|_| tasto(&mut t, Key::F(5), false)), ["modo 2: sotto", "modo 3: sotto", "modo 0: a destra", "modo 1: sotto"]);
    // L'ultima di centomila.
    assert_eq!(fa(&mut t, 60, 231), "scelte 1: voce 0");
    assert_eq!(tasto(&mut t, Key::End, false), "scelte 1: voce 99999");
}

/// Apri e Salva: il file lo sceglie la persona in una finestra di File, e il programma vede solo quello.
#[test]
fn apri_e_salva_windows() {
    let _t = TURNO.lock().unwrap_or_else(|e| e.into_inner());
    let (mut t, id) = apri(include_bytes!("../../apps/bin/win-apri-x86_64.exe"));
    let docs = t.0.fs.docs;
    let prima: Vec<_> = [("zeta.txt", "riga"), ("zeta-2.txt", "un'altra"), ("zeta.md", "# no")].map(|(n, b)| t.0.fs.add(docs, n, Kind::Text(b.into()), b.len() as u64, 0)).into();
    // Quello che scrive arriva nella scrivania entro mezzo secondo.
    let testo = |t: &mut T, n: &str| {
        t.wait(3000);
        match t.0.fs.lookup(docs, n).map(|i| &t.0.fs.node(i).kind) {
            Some(Kind::Text(s)) => s.clone(),
            _ => String::from("?"),
        }
    };
    // Il titolo del programma dopo i tasti, dati alla finestra che si apre.
    let fa = |t: &mut T, lettera: char, tasti: &[(Key, bool)]| {
        t.0.key(Key::Char(lettera), Mods::NONE);
        schermo(t);
        let v = t.0.window_ids();
        assert_eq!(v.len(), 2, "{:?}", titoli(t));
        for &(k, ctrl) in tasti {
            t.0.key(k, Mods { ctrl, ..Mods::NONE });
            schermo(t);
        }
        assert_eq!(t.0.window_ids(), [id]);
        titoli(t).remove(0)
    };
    schermo(&mut t);
    // Un file di testo: vede quello, e nessun altro della cartella.
    assert_eq!(fa(&mut t, 'a', &[(Key::Char('z'), false), (Key::Char('e'), false), (Key::Enter, false)]), "zeta-2.txt|zeta-2.txt|txt|1|1|8");
    assert_eq!(fa(&mut t, 'a', &[(Key::Esc, false)]), "niente");
    // Con «Tutti i file» si vedono anche gli altri, tutti insieme; le cartelle no.
    let n = t.0.fs.children(docs).into_iter().filter(|&i| !t.0.fs.node(i).is_dir() && haiku_desk::linux::reale(&t.0.fs, i)).count();
    assert_eq!(fa(&mut t, 'm', &[(Key::Char('a'), true), (Key::Enter, false)]), format!("{n} file, ne vede {n}"));
    // Salva: il nome proposto con la finale, poi lo stesso di nuovo, che chiede; poi passando da un file provvisorio.
    assert_eq!(fa(&mut t, 's', &[(Key::Enter, false)]), "prova.txt 1");
    assert_eq!(testo(&mut t, "prova.txt"), "ciao");
    assert_eq!(fa(&mut t, 'p', &[(Key::Enter, false), (Key::Enter, false)]), "prova.txt 1");
    assert_eq!(testo(&mut t, "prova.txt"), "ciao di nuovo");
    assert!(t.0.fs.lookup(docs, "prova.txt.tmp").is_none());
    assert_eq!(prima.iter().filter(|&&i| t.0.fs.exists(i)).count(), 3);
}

/// Una cartella da scegliere, e Apri e Salva nella forma nuova (`apps/win/cartella.c`).
#[test]
fn cartella_windows() {
    let _t = TURNO.lock().unwrap_or_else(|e| e.into_inner());
    let (mut t, id) = apri(include_bytes!("../../apps/bin/win-cartella-x86_64.exe"));
    let docs = t.0.fs.docs;
    let copie = t.0.fs.mkdir(docs, "Zzz copie", 0);
    for (d, n) in [(copie, "a.txt"), (copie, "b.txt"), (docs, "zeta.txt")] {
        t.0.fs.add(d, n, Kind::Text("ciao".into()), 4, 0);
    }
    let testo = |t: &mut T, d, n: &str| {
        t.wait(3000);
        t.0.fs.lookup(d, n).map(|i| match &t.0.fs.node(i).kind { Kind::Text(s) => s.clone(), _ => "?".into() })
    };
    let fa = |t: &mut T, lettera: char, tasti: &[Key]| {
        t.0.key(Key::Char(lettera), Mods::NONE);
        schermo(t);
        let v = titoli(t);
        assert_eq!(v.len(), 2, "{v:?}");
        for &k in tasti {
            t.0.key(k, Mods::NONE);
            schermo(t);
        }
        assert_eq!(t.0.window_ids(), [id], "{:?}", titoli(t));
        titoli(t).remove(0)
    };
    schermo(&mut t);
    // La cartella dei dati dell'app c'è già.
    assert_eq!(titoli(&mut t), ["C:\\home\\user\\AppData\\Roaming"]);
    let z = [Key::Char('z'), Key::Char('z'), Key::Enter];
    // Vede quello che c'è dentro e ci scrive davvero; la volta dopo trova anche il suo.
    assert_eq!(fa(&mut t, 'b', &z), "Zzz copie: 2");
    assert_eq!(testo(&mut t, copie, "scritto.txt").as_deref(), Some("da fuori"));
    assert_eq!(fa(&mut t, 'c', &[Key::Esc]), "niente");
    // Senza segnarne una si sceglie quella in cui si è: si riparte dall'ultima.
    assert_eq!(fa(&mut t, 'c', &[Key::Enter]), "Zzz copie: 3");
    assert_eq!(fa(&mut t, 'o', &[Key::Char('s'), Key::Enter]), "1, scritto.txt");
    assert_eq!(fa(&mut t, 's', &[Key::Enter]), "nuovo.txt 1");
    assert_eq!(testo(&mut t, copie, "nuovo.txt").as_deref(), Some("nuovo"));
}

/// La rete in un programma con le finestre (`apps/win/chiama.c`): la prima volta lo chiede una fascia, e il programma
/// aspetta la risposta. Il contenuto resta della sua misura.
#[test]
fn rete_windows() {
    use std::io::{Read, Write};
    let _t = TURNO.lock().unwrap_or_else(|e| e.into_inner());
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    PORTA.store(server.local_addr().unwrap().port(), Ordering::Relaxed);
    std::thread::spawn(move || {
        for c in server.incoming() {
            let mut c = c.unwrap();
            let mut b = [0; 5];
            c.read_exact(&mut b).unwrap();
            c.write_all(&b[..4]).unwrap();
            c.write_all(b" a te").unwrap();
            // Come in `cushion/tests/linux.rs`: un processo sdoppiato da un'altra prova può tenerla aperta.
            c.shutdown(std::net::Shutdown::Write).unwrap();
        }
    });
    let (mut t, id) = apri(include_bytes!("../../apps/bin/win-chiama-x86_64.exe"));
    titolo(&mut t, "pronto");
    schermo(&mut t);
    let alto = t.0.frame_of(id).unwrap().h;
    assert!(t.0.fascia_di(id).is_none());
    // No: il programma lo sa, e non si chiede più.
    t.0.key(Key::Char('c'), Mods::NONE);
    schermo(&mut t);
    let (testo, [_, no]) = t.0.fascia_di(id).unwrap();
    assert!(testo.contains("vuole usare la rete"), "{testo}");
    assert!(t.0.frame_of(id).unwrap().h > alto);
    clic(&mut t, (no.cx(), no.cy()), false);
    titolo(&mut t, "1: no 10013");
    schermo(&mut t);
    assert_eq!((t.0.fascia_di(id), t.0.frame_of(id).unwrap().h), (None, alto));
    t.0.key(Key::Char('c'), Mods::NONE);
    titolo(&mut t, "2: no 10013");
    // Sì: la chiamata che aspettava parte.
    let AppKind::Pkg(n) = t.0.app_of(id).unwrap().kind() else { panic!() };
    haiku_desk::perms::forget(&pacchetti::chiave(n));
    t.0.key(Key::Char('c'), Mods::NONE);
    schermo(&mut t);
    let (_, [si, _]) = t.0.fascia_di(id).unwrap();
    clic(&mut t, (si.cx(), si.cy()), false);
    titolo(&mut t, "3: ciao a te 9");
    t.0.key(Key::Char('c'), Mods::NONE);
    titolo(&mut t, "4: ciao a te 9");
    PORTA.store(0, Ordering::Relaxed);
}

/// La scelta di un carattere e di un colore (`apps/win/scegli.c`).
#[test]
fn scegli_windows() {
    let _t = TURNO.lock().unwrap_or_else(|e| e.into_inner());
    let (mut t, id) = apri(include_bytes!("../../apps/bin/win-scegli-x86_64.exe"));
    let fa = |t: &mut T, lettera: char, punti: &[(i32, i32)], tasti: &[Key]| {
        t.0.key(Key::Char(lettera), Mods::NONE);
        schermo(t);
        assert_eq!(t.0.window_ids().len(), 2, "{:?}", titoli(t));
        let f = t.0.frame_of(*t.0.window_ids().last().unwrap()).unwrap();
        for p in punti {
            clic(t, (f.x + p.0, f.y + p.1), false);
            schermo(t);
        }
        for &k in tasti {
            t.0.key(k, Mods::NONE);
            schermo(t);
        }
        assert_eq!(t.0.window_ids(), [id], "{:?}", titoli(t));
        titoli(t).remove(0)
    };
    schermo(&mut t);
    assert_eq!(titoli(&mut t), ["Scegli 67"]);
    use Key::{Char, Enter, Esc, Tab};
    // Il carattere, lo stile, la misura, sottolineato.
    let tasti = [Char('t'), Tab, Char('g'), Tab, Char('1'), Char('8'), Tab, Char(' '), Enter];
    assert_eq!(fa(&mut t, 'f', &[], &tasti), "Times New Roman 180, -24 1 01 100");
    assert_eq!(fa(&mut t, 'f', &[], &[Esc]), "niente");
    // Un colore della tavolozza, tenuto fra i propri.
    assert_eq!(fa(&mut t, 'c', &[(191, 137), (480, 288), (374, 349)], &[]), "0 64 255, ff4000");
    assert_eq!(fa(&mut t, 'c', &[], &[Esc]), "niente");
}

/// I menu di un programma (`apps/win/menu.c`) stanno coi nostri: nella barra in alto, e quelli del tasto destro.
#[test]
fn menu_windows() {
    let _t = TURNO.lock().unwrap_or_else(|e| e.into_inner());
    let (mut t, id) = apri(include_bytes!("../../apps/bin/win-menu-x86_64.exe"));
    schermo(&mut t);
    let nulla = haiku_desk::fs::Fs::default();
    let menu = |t: &mut T| {
        let v = t.0.app_of(id).unwrap().menus(&nulla);
        v.into_iter().map(|(n, v)| format!("{n}: {}", v.iter().map(|x| format!("{}{}{}{}", if x.checked { "✓" } else { "" }, if x.enabled || x.label.is_empty() { "" } else { "-" }, x.label, x.key)).collect::<Vec<_>>().join("|"))).collect::<Vec<_>>()
    };
    assert_eq!(menu(&mut t), ["File: NuovoCtrl N|-Uno & due||Esporta › PNG|Esporta › PDFCtrl Maiusc P|Esci", "Vista: Griglia|-Così", "Subito: Subito", "Altro: Informazioni..."]);
    // Scelti dalla barra: il comando arriva, e alla prossima apertura la spunta c'è.
    let scegli = |t: &mut T, m: usize, v: usize| {
        let x = t.0.app_of(id).unwrap().menus(&nulla)[m].1[v].id;
        t.0.menu_action(x);
        schermo(t);
        titoli(t)
    };
    assert_eq!(scegli(&mut t, 1, 0), ["comando 400 da 0"]);
    let r = t.0.freccia_isola();
    clic(&mut t, (r.cx(), r.cy()), false);
    schermo(&mut t);
    let r = t.0.isola_view().into_iter().find(|v| v.1 == "Vista").unwrap().0;
    clic(&mut t, (r.cx(), r.cy()), false);
    schermo(&mut t);
    assert_eq!(menu(&mut t)[1], "Vista: ✓Griglia|Così");
    let r = t.0.menu_rect_of(1);
    clic(&mut t, (r.cx(), r.cy()), false);
    schermo(&mut t);
    assert_eq!(titoli(&mut t), ["comando 401 da 0"]);
    assert_eq!(scegli(&mut t, 0, 4), ["comando 111 da 0"]);
    assert_eq!(scegli(&mut t, 3, 0), ["sistema"]);
    t.0.key(Key::Char('n'), Mods { ctrl: true, ..Mods::NONE });
    schermo(&mut t);
    assert_eq!(titoli(&mut t), ["comando 100 da 1"]);
    // Il tasto destro: si sceglie con la tastiera, o si chiude e basta.
    let f = t.0.frame_of(id).unwrap();
    for (tasti, detto) in [(&[Key::Down, Key::Down, Key::Right, Key::Down, Key::Enter][..], "Grande 311 8"), (&[Key::Esc], "niente 0 0")] {
        clic(&mut t, (f.cx(), f.cy()), true);
        schermo(&mut t);
        tasti.iter().for_each(|&k| t.0.key(k, Mods::NONE));
        schermo(&mut t);
        assert_eq!(titoli(&mut t), [detto]);
    }
    // Esci: il programma finisce, e con lui la finestra.
    let x = t.0.app_of(id).unwrap().menus(&nulla)[0].1[5].id;
    t.0.menu_action(x);
    t.wait(300);
    assert!(t.0.window_ids().is_empty());
}

/// Un `.exe` con la sua `.dll` accanto: si apre senza installarlo, o diventa un file solo in Applicazioni.
#[test]
fn exe_in_un_file_solo() {
    let _t = TURNO.lock().unwrap_or_else(|e| e.into_inner());
    ganci(&[]);
    let mut d = Desk::new(1280, 800, 256);
    d.tick(1000);
    let docs = d.fs.docs;
    let metti = |d: &mut Desk, n: &str, b: &[u8]| d.fs.add(docs, n, Kind::Office(b.to_vec()), b.len() as u64, 0);
    let exe = metti(&mut d, "win-dll-1.2.3-x86_64.exe", include_bytes!("../../apps/bin/win-dll-x86_64.exe"));
    // Nome, versione e icona sono quelli scritti dentro.
    let ciao = metti(&mut d, "ciao.exe", include_bytes!("../../apps/bin/win-ciao-x86_64.exe"));
    let a = haiku_desk::exe::leggi(&haiku_desk::exe::pacco(&d.fs, ciao).unwrap()).unwrap().1;
    assert_eq!((&a.id[..], &a.name[..], a.version, a.icon.map(|i| i.w)), ("windows.ciao", "Ciao Windows", [2, 5, 1], Some(32)));
    // Quello che gli manca lo dice col nome.
    let e = haiku_desk::exe::pacco(&d.fs, exe).unwrap_err();
    assert!(e.contains("«win-dll-x86_64.dll»"), "{e}");
    let dll = metti(&mut d, "win-dll-x86_64.dll", include_bytes!("../../apps/bin/win-dll-x86_64.dll"));
    let a = haiku_desk::exe::leggi(&haiku_desk::exe::pacco(&d.fs, exe).unwrap()).unwrap().1;
    assert_eq!((&a.id[..], &a.name[..], a.version, a.files), ("windows.win-dll", "win-dll", [1, 2, 3], 2));
    // «Apri» senza installare: gira, e non resta niente.
    let n = pacchetti::prova(&mut d.fs, exe, a.clone()).unwrap();
    let id = d.open(AppKind::Pkg(n), None);
    let mut t = T(d, id, 1000);
    t.disegna();
    t.wait(200);
    let righe = format!("{:?}", t.term().views[0].lines);
    assert!(righe.contains("4000 4000"), "{righe}");
    assert!(pacchetti::elenco(&t.0.fs).is_empty());
    // Installata: il file di partenza e la `.dll` non servono più.
    let mut i = Installer::new(&t.0.fs, Some(exe));
    i.run(&mut t.0.fs, 1);
    let n = pacchetti::elenco(&t.0.fs)[0];
    assert_eq!((pacchetti::nome(n), t.0.fs.node(pacchetti::file_di(&t.0.fs, n).unwrap()).name.as_str()), ("win-dll", "win-dll.hwin"));
    [exe, dll].into_iter().for_each(|f| t.0.fs.trash_it(f).unwrap());
    t.1 = t.0.open(AppKind::Terminal, None);
    assert_eq!(t.run("which win-dll"), "win-dll: comando dell'app win-dll");
    let r = t.run("win-dll; echo $?");
    assert!(r.starts_with("dalla dll") && r.ends_with("4000 4000\n0"), "{r}");
    assert_eq!(t.run("apt remove win-dll"), "win-dll: nel Cestino");
    // Il registro di un'app installata resta fra una volta e l'altra; quello di un `.exe` aperto e basta no.
    let b = include_bytes!("../../apps/bin/win-registro-x86_64.exe");
    let docs = t.0.fs.docs;
    let exe = t.0.fs.add(docs, "win-registro.exe", Kind::Office(b.to_vec()), b.len() as u64, 0);
    let mut i = Installer::new(&t.0.fs, Some(exe));
    i.run(&mut t.0.fs, 1);
    assert!(t.run("win-registro scrivi").contains("creata 1"));
    let r = t.run("win-registro");
    assert!(r.starts_with("4 800,"), "{r}");
    assert_eq!(t.run("cd Documents; ./win-registro.exe scrivi > /dev/null; ./win-registro.exe"), "non c'e'");
}

/// Un programma di installazione che non si sa leggere (`apps/win/installa.c`, a 32 bit): si avvia nella sandbox, e quello che ha messo
/// al suo posto diventa un'app, coi suoi percorsi, il registro e una libreria in `System32`.
#[test]
fn installazione_windows() {
    let _t = TURNO.lock().unwrap_or_else(|e| e.into_inner());
    ganci(&[]);
    let mut d = Desk::new(1280, 800, 256);
    d.tick(1000);
    let (docs, b) = (d.fs.docs, include_bytes!("../../apps/bin/win-installa-i686.exe"));
    let f = d.fs.add(docs, "prova-setup.exe", Kind::Office(b.to_vec()), b.len() as u64, 0);
    let mut t = T(d, 0, 1000);
    // La prima volta si chiude senza installare: non resta niente, e non lo si chiede.
    for tasto in [Key::Esc, Key::Char('i')] {
        t.1 = t.0.open(AppKind::Installer, Some(f));
        schermo(&mut t);
        t.wait(1000);
        t.0.key(Key::Enter, Mods::NONE);
        titolo(&mut t, "Installa Prova uno");
        schermo(&mut t);
        t.0.key(tasto, Mods::NONE);
        for _ in 0..200 {
            t.wait(20);
            if titoli(&mut t) != ["Installa Prova uno"] { break; }
        }
        assert!(pacchetti::elenco(&t.0.fs).is_empty());
    }
    titolo(&mut t, "Prova uno");
    schermo(&mut t);
    t.wait(1000);
    t.0.key(Key::Enter, Mods::NONE);
    schermo(&mut t);
    let a = pacchetti::app(pacchetti::elenco(&t.0.fs)[0]).unwrap();
    assert_eq!((&a.id[..], a.version, &a.entry[..], a.files), ("windows.prova-uno", [3, 4, 5], "Program Files/Prova uno/Prova uno.exe", 4));
    // Dalla scheda si apre; poi di nuovo, coi file che ha cambiato.
    t.0.key(Key::Enter, Mods::NONE);
    for volta in 1..=2 {
        titolo(&mut t, &format!("C:\\Program Files\\Prova uno, libreria, volta {volta}"));
        schermo(&mut t);
        t.0.key(Key::Esc, Mods::NONE);
        for _ in 0..200 {
            t.wait(20);
            if titoli(&mut t).is_empty() { break; }
        }
        let n = pacchetti::elenco(&t.0.fs)[0];
        if volta == 1 { t.1 = t.0.open(AppKind::Pkg(n), None); }
    }
}

/// Un'app preparata dall'officina: comando nel Terminale, finestra sua, file suoi che restano.
#[test]
fn app_installata() {
    use haiku_pkg::capo::{Capo, Voce};
    let _t = TURNO.lock().unwrap_or_else(|e| e.into_inner());
    ganci(&[]);
    let eco = include_bytes!("../../apps/bin/linux-eco-x86_64.elf");
    let file: [(&str, &[u8], u32); 3] = [("usr/bin/eco2", eco, 1), ("usr/bin/prova", b"eco2", 2), ("usr/share/dati", &[7; 100_000], 0)];
    let mut v: Vec<Voce> = file.iter().map(|f| Voce { path: f.0.into(), at: 0, size: f.1.len() as u64, sha256: [0; 32], flags: f.2 }).collect();
    let (mut b, _) = Capo::build("id = \"linux.prova\"\nname = \"Prova\"\nversion = \"1.0.0\"\narch = \"x86_64\"\nentry = \"usr/bin/prova\"\norigin = \"linux\"\ncommands = \"prova,eco2\"\n", &mut v).unwrap();
    for (v, f) in v.iter().zip(&file) {
        b.resize(v.at as usize, 0);
        b.extend(f.1);
    }
    let mut d = Desk::new(1280, 800, 256);
    d.tick(1000);
    let mut o = Banco::default();
    o.riceve(&d.fs, &b).unwrap();
    let n = o.finisce(&mut d.fs, 1).unwrap();
    let docs = d.fs.docs;
    let id = d.open(AppKind::Terminal, None);
    let mut t = T(d, id, 1000);
    t.term().cd(docs);
    assert_eq!(t.run("echo ciao | prova | eco2 > uscita.txt; cat uscita.txt; which prova"), "ciao\nprova: comando dell'app Prova");
    // Scrive in casa sua: lì resta, e la scrivania non la vede. Quello che teneva in un pezzo solo, com'era una volta, non si perde.
    let mut v = vec![Voce { path: ".config/tema".into(), at: 0, size: 5, sha256: [0; 32], flags: 0 }];
    let (mut b, _) = Capo::build("", &mut v).unwrap();
    b.resize(v[0].at as usize, 0);
    b.extend(b"scuro");
    DISCO.lock().unwrap().insert("casa linux.prova".into(), b);
    t.run("echo mio | prova /home/user/.nota; echo $?");
    let prima = casa("linux.prova");
    assert_eq!(prima, [(".config/tema".into(), b"scuro".to_vec()), (".nota".into(), b"mio\n".to_vec())].into());
    assert!(!DISCO.lock().unwrap().contains_key("casa linux.prova"));
    t.run("echo altro | prova altro.txt");
    assert_eq!((casa("linux.prova"), t.file("altro.txt")), (prima, "altro\n".into()));
    // La sua finestra: il programma dentro, coi tasti; chi non ha preso tutto lo schermo lascia il Terminale aperto.
    t.1 = t.0.open(AppKind::Pkg(n), None);
    t.disegna();
    t.wait(50);
    t.text("dentro\n");
    t.wait(50);
    assert_eq!(t.term().views[0].sh.wait.as_ref().unwrap().run.vt.as_ref().unwrap().row(1).0, "dentro");
    t.ctrl('d');
    t.wait(50);
    assert!(t.term().views[0].sh.wait.is_none());
    assert_eq!(t.run("which eco2"), "eco2: comando dell'app Prova");
    // Nel Cestino: il comando non c'è più e la finestra si chiude.
    assert_eq!(t.run("apt remove prova"), "prova: nel Cestino");
    t.wait(50);
    assert!(t.0.app_of(t.1).is_none());
}

/// La barra spaziatrice su un file che il sistema non sa mostrare: la pagina la fa l'app installata che sa farla. Vede solo quel
/// file, non apre finestre, e di quello che scrive non resta niente.
#[test]
fn anteprima_di_un_programma() {
    use haiku_pkg::capo::{Capo, Voce};
    let _t = TURNO.lock().unwrap_or_else(|e| e.into_inner());
    ganci(&[]);
    let eco = include_bytes!("../../apps/bin/linux-eco-x86_64.elf");
    let mut v = vec![Voce { path: "usr/bin/eco2".into(), at: 0, size: eco.len() as u64, sha256: [0; 32], flags: 1 }];
    let (mut b, _) = Capo::build("id = \"linux.disegna\"\nname = \"Disegna\"\nversion = \"1.0.0\"\narch = \"x86_64\"\nentry = \"usr/bin/eco2\"\norigin = \"linux\"\ncommands = \"eco2\"\npreviews = \"cad dis:eco2 %o %i;rotto:eco2 /tmp/altro %i\"\nopens = \"cad rotto txt docx\"\n", &mut v).unwrap();
    b.resize(v[0].at as usize, 0);
    b.extend(eco);
    let mut d = Desk::new(1280, 800, 256);
    d.tick(1000);
    let mut o = Banco::default();
    o.riceve(&d.fs, &b).unwrap();
    let app = AppKind::Pkg(o.finisce(&mut d.fs, 1).unwrap());
    let docs = d.fs.docs;
    let px: Vec<u32> = (0..60 * 40).map(|i| if i % 60 < 30 { 0xFF_C03A20 } else { 0xFF_1B4FD8 }).collect();
    let png = prisma::image::encode(&prisma::Image { w: 60, h: 40, px }, prisma::image::Format::Png, 0).unwrap();
    let n = png.len() as u64;
    let f = d.fs.add(docs, "Casa.CAD", Kind::Office(png.clone()), n, 0);
    let rotto = d.fs.add(docs, "x.rotto", Kind::Text("non è un disegno".into()), 9, 0);
    // Chi dice di aprirli li apre col doppio clic, ma dove il sistema ha un'app sua resta quella, finché la persona non sceglie.
    let nota = d.fs.add(docs, "nota.txt", Kind::Text("ciao".into()), 4, 0);
    assert_eq!([f, rotto, nota].map(|f| d.app_per(f)), [app, app, AppKind::Editor]);
    assert_eq!(d.apps_per(nota).last(), Some(&app));
    d.predefinite = vec![("txt".into(), app)];
    let tavoli = d.tables_text();
    d.load_tables(&tavoli);
    assert_eq!((d.predefinite.len(), d.app_per(nota)), (1, app));
    let prima = d.fs.children(docs).len();
    let mut t = T(d, 0, 1000);
    // La seconda volta è già fatta: nessuno ci lavora.
    for (f, lavora, pagina) in [(rotto, true, false), (f, true, true), (f, false, true)] {
        t.0.quick_look(Some(f));
        assert_eq!(t.0.ql_stato(), (lavora, !lavora));
        for _ in 0..300 {
            if t.0.ql_stato().0 {
                t.wait(10);
            }
        }
        assert_eq!(t.0.ql_stato(), (false, pagina));
        t.0.quick_look(None);
        t.wait(10);
    }
    assert_eq!(t.0.fs.children(docs).len(), prima, "nessun file nuovo accanto");
    assert!(matches!(&t.0.fs.node(f).kind, Kind::Office(b) if *b == png));
    assert!(casa("linux.disegna").is_empty());
    // Un file grande di una chiavetta lo legge da dov'è; quello piccolo si copia, così lo si può cambiare.
    let usb = t.0.fs.mount("USB", 0);
    t.0.fs.fetch = Some(|_| Ok(vec![7; 9]));
    t.0.fs.fetch_at = Some(|_, _, o| Ok(o.fill(7)));
    let giu = t.0.fs.downloads;
    let quanti = t.0.fs.children(giu).len();
    for (nome, size, copie) in [("grande.cad", 40 << 20, 0), ("piccolo.cad", 9, 1)] {
        let f = t.0.fs.add_remote(usb, nome, Some(1), size, 0);
        t.0.open_file(f);
        assert!(!t.0.window_ids().is_empty());
        t.wait(50);
        assert_eq!(t.0.fs.children(giu).len(), quanti + copie, "{nome}");
    }
}

/// Un'app Linux riaperta con un file mentre gira: la finestra è quella, e il file lo prende un altro avvio dentro la stessa app.
#[test]
fn app_riaperta() {
    use haiku_pkg::capo::{Capo, Voce};
    let _t = TURNO.lock().unwrap_or_else(|e| e.into_inner());
    ganci(&[]);
    // Senza un file gira a vuoto invece di leggere: `cmp [rsp], 2` e `jl` a sé stesso.
    let mut eco = include_bytes!("../../apps/bin/linux-eco-x86_64.elf").to_vec();
    let i = eco.windows(6).position(|b| b == [0x48, 0x83, 0x3C, 0x24, 2, 0x7C]).unwrap();
    eco[i + 6] = 0xFE;
    let mut v = vec![Voce { path: "eco".into(), at: 0, size: eco.len() as u64, sha256: [0; 32], flags: 1 }];
    let (mut b, _) = Capo::build("id = \"linux.riaperta\"\nname = \"Riaperta\"\nversion = \"1.0.0\"\narch = \"x86_64\"\nentry = \"eco\"\norigin = \"linux\"\nwindow = \"640x480\"\ncommands = \"riaperta\"\n", &mut v).unwrap();
    b.resize(v[0].at as usize, 0);
    b.extend(&eco);
    let mut d = Desk::new(1280, 800, 256);
    d.tick(1000);
    let mut o = Banco::default();
    o.riceve(&d.fs, &b).unwrap();
    let n = o.finisce(&mut d.fs, 1).unwrap();
    let docs = d.fs.docs;
    let f = d.fs.add(docs, "nota.txt", Kind::Text("piena".into()), 5, 0);
    let id = d.open(AppKind::Pkg(n), None);
    let mut t = T(d, id, 1000);
    drop(disegna(&mut t, 2));
    // Quanto serve, anche su un computer occupato: quello che scrive arriva ogni mezzo secondo vero (`Run::step`).
    let vuoto = |t: &mut T, nome: &str| {
        let da = Instant::now();
        while !t.file(nome).is_empty() && da.elapsed().as_secs() < 20 {
            drop(disegna(t, 1));
        }
        t.file(nome).is_empty()
    };
    // Il primo gira ancora; il secondo copia nel file quello che legge, cioè niente, e finisce.
    assert_eq!(t.0.open(AppKind::Pkg(n), Some(f)), id);
    vuoto(&mut t, "nota.txt");
    assert_eq!((t.file("nota.txt").as_str(), t.0.window_ids().len()), ("", 1));
    // Dal Terminale con più parole: un file arriva col suo percorso e si può scrivere, il resto com'è.
    t.1 = t.0.open(AppKind::Terminal, None);
    t.term().cd(docs);
    t.run("echo piena > altra.txt; riaperta altra.txt --piano");
    assert!(vuoto(&mut t, "altra.txt"));
    t.1 = t.0.open(AppKind::Terminal, None);
    t.run("riaperta parola --piano");
    drop(disegna(&mut t, 20));
    t.0.close(id);
    drop(disegna(&mut t, 2));
    assert_eq!(casa("linux.riaperta"), [("parola".into(), Vec::new())].into());
}

/// Tutto vero, dalla rete: `apt install htop`, e htop parte. Serve l'officina (`apps/build.sh`):
/// `cargo test --release --test linux -- --ignored`. `NOME` può essere un link, con `HAIKU_GITHUB` un GitHub finto.
#[test]
#[ignore = "scarica da archive.ubuntu.com"]
fn apt_install() {
    let _t = TURNO.lock().unwrap_or_else(|e| e.into_inner());
    ganci(include_bytes!("../../apps/bin/officina-x86_64.gz"));
    PORTA.store(0, Ordering::Relaxed);
    let nome = std::env::var("NOME").unwrap_or("htop".into());
    let mut d = Desk::new(1280, 800, 256);
    d.tick(1000);
    let id = d.open(AppKind::Terminal, None);
    let mut t = T(d, id, 1000);
    t.text(&format!("apt install {nome}\n"));
    let t0 = Instant::now();
    let mut detto = String::new();
    while let Some(o) = &t.term().views[0].sh.officina {
        assert!(t0.elapsed().as_secs() < secondi(), "troppo lenta: {detto}");
        let chiede = o.stato == Stato::Chiede;
        if o.b.testo != detto {
            detto = o.b.testo.clone();
            println!("{:6} ms {}% {detto}", t0.elapsed().as_millis(), o.b.percento);
        }
        if chiede {
            t.text("s");
        }
        t.wait(10);
    }
    println!("{} ms\n{}", t0.elapsed().as_millis(), t.term().views[0].lines.iter().map(|l| l.0.as_str()).collect::<Vec<_>>().join("\n"));
    let n = pacchetti::comando(&t.0.fs, nome.rsplit('/').next().unwrap()).expect("non è installata").0;
    t.1 = t.0.open(AppKind::Pkg(n), None);
    t.disegna();
    t.wait(4000);
    let v = &t.term().views[0];
    let w = v.sh.wait.as_ref().map(|w| (w.run.vt.as_ref().map(|v| (0..v.rows).map(|y| v.row(y).0).collect::<Vec<_>>().join("\n")), w.run.missing()));
    println!("{:?} {:?}", v.sh.size, v.area);
    println!("{}\n{:?}", v.lines.iter().map(|l| l.0.as_str()).collect::<Vec<_>>().join("\n"), w.as_ref().map(|w| &w.1));
    println!("{}", w.and_then(|w| w.0).unwrap_or_default());
}

/// Quanto aspettare: con `SECONDI` di più, per i progetti da compilare (e `PAGINE=1200000`, che dà loro la memoria).
fn secondi() -> u64 {
    std::env::var("SECONDI").map_or(100, |s| s.parse().unwrap())
}

/// Come `apt_install`, dalla finestra Installa: scrivere il nome, Invio, Installa. Con `FOTO=cartella` ne salva
/// le pagine (PPM). `NOME` può essere un file di questo computer (`.deb`, `.rpm`, `.exe`…) o un link.
#[test]
#[ignore = "scarica da archive.ubuntu.com"]
fn finestra_installa() {
    use haiku_desk::apps::installer::{Installer, Step};
    let _t = TURNO.lock().unwrap_or_else(|e| e.into_inner());
    ganci(include_bytes!("../../apps/bin/officina-x86_64.gz"));
    PORTA.store(0, Ordering::Relaxed);
    let nome = std::env::var("NOME").unwrap_or("htop".into());
    let mut d = Desk::new(1280, 800, 256);
    d.tick(1000);
    let deb = std::path::Path::new(&nome).is_file().then(|| {
        let dl = d.fs.downloads;
        d.fs.add(dl, nome.rsplit('/').next().unwrap(), haiku_desk::fs::Kind::Office(std::fs::read(&nome).unwrap()), 0, 0)
    });
    // Con `CON=file` ce n'è uno in più in Musica, da aprire; alla fine si dice che cosa c'è lì (e con `FOTO` si salva).
    let musica = d.fs.music;
    if let Ok(f) = std::env::var("CON") {
        d.fs.add(musica, f.rsplit('/').next().unwrap(), haiku_desk::fs::Kind::Office(std::fs::read(&f).unwrap()), 0, 0);
    }
    let id = d.open(AppKind::Installer, deb);
    let mut t = T(d, id, 1000);
    let n = std::cell::Cell::new(0);
    // La scrivania ridisegna solo ciò che cambia: lo schermo è sempre lo stesso.
    let mut px = vec![0u32; 1280 * 800];
    let mut foto = |t: &mut T| {
        // I passi disegnano anche altrove: qui si rifà tutto.
        t.0.invalidate();
        t.0.frame(&mut px, 1280);
        n.set(n.get() + 1);
        if let Ok(c) = std::env::var("FOTO") {
            let mut b = b"P6 1280 800 255\n".to_vec();
            px.iter().for_each(|p| b.extend(&p.to_be_bytes()[1..]));
            std::fs::write(format!("{c}/installa-{}.ppm", n.get()), b).unwrap();
        }
    };
    t.wait(400);
    let app = |t: &mut T| unsafe { &*(t.0.app_of(t.1).unwrap().as_ref() as *const dyn haiku_desk::app::App as *const Installer) };
    let passo = |t: &mut T| app(t).step;
    if deb.is_none() {
        assert_eq!(passo(&mut t), Step::Cerca);
        foto(&mut t);
        t.text(&format!("{nome}\n"));
    }
    let t0 = Instant::now();
    for fine in [Step::Scheda, Step::Fatto] {
        while passo(&mut t) == Step::Lavora || passo(&mut t) == Step::Cerca {
            assert!(fine == Step::Scheda || passo(&mut t) != Step::Cerca, "{}", app(&mut t).msg);
            assert!(t0.elapsed().as_secs() < secondi());
            t.wait(20);
            if fine == Step::Fatto && n.get() == 2 {
                foto(&mut t);
            }
        }
        t.wait(1000);
        foto(&mut t);
        assert_eq!(passo(&mut t), fine, "{}", app(&mut t).msg);
        t.0.key(Key::Enter, Mods::NONE);
        t.wait(20);
    }
    // Con `RAPIDA='file file'` non si apre: si guarda che anteprima ne fa, e chi li aprirebbe col doppio clic.
    if let Ok(v) = std::env::var("RAPIDA") {
        for p in v.split(' ') {
            let b = std::fs::read(p).unwrap();
            let f = haiku_desk::importa::add_file(&mut t.0.fs, musica, p.rsplit('/').next().unwrap(), b, 0);
            t.0.quick_look(Some(f));
            let t1 = Instant::now();
            while t.0.ql_stato().0 {
                t.wait(10);
            }
            println!("{p}: {:?} in {} ms, si apre con {:?}", t.0.ql_stato().1, t1.elapsed().as_millis(), t.0.apps_per(f).iter().map(|a| a.name()).collect::<Vec<_>>());
            t.wait(300);
            foto(&mut t);
            t.0.quick_look(None);
        }
        return;
    }
    // Dopo Fatto, Invio apre: la finestra è quella dell'app.
    for ms in [300, 4000, 0] {
        foto(&mut t);
        t.wait(ms);
    }
    assert!(t.0.app_of(t.1).is_none());
    t.wait(1500);
    for p in std::env::var("PASSI").unwrap_or_default().split_whitespace() {
        self::passo(&mut t, p);
        t.wait(1500);
        foto(&mut t);
        println!("{p}: {:?}", titoli(&mut t));
    }
    for i in t.0.fs.children(musica) {
        let Some(b) = haiku_desk::linux::body(&t.0.fs, i) else { continue };
        println!("{} {}", t.0.fs.path(i), b.len());
        if let Ok(c) = std::env::var("FOTO") { std::fs::write(format!("{c}/{}", t.0.fs.node(i).name), b).unwrap(); }
    }
    ascolto();
}

/// Con `SUONO=file.wav` salva quello che si è sentito.
fn ascolto() {
    let Ok(f) = std::env::var("SUONO") else { return };
    let c = CASSA.lock().unwrap().take().unwrap_or_default();
    println!("suono: {} Hz, {} fotogrammi, vuoti {}", c.rate, c.sentito.len() / 2, c.vuoti);
    let v: Vec<u8> = c.sentito.iter().flat_map(|v| ((v >> 16) as i16).to_le_bytes()).collect();
    let n = |v: usize| (v as u32).to_le_bytes();
    let capo = [&b"RIFF"[..], &n(36 + v.len()), b"WAVEfmt ", &n(16), &[1, 0, 2, 0], &n(c.rate as usize), &n(c.rate as usize * 4), &[4, 0, 16, 0], b"data", &n(v.len())].concat();
    std::fs::write(f, [capo, v].concat()).unwrap();
}

/// Il tempo passa davvero, a sessanta giri al secondo.
fn gira(t: &mut T, ms: u64) {
    let da = std::time::Instant::now();
    while da.elapsed().as_millis() < ms as u128 {
        t.wait(16);
    }
}

/// Un passo di `PASSI`: `x,y` clic, `@x,y` e `su:x,y` clic e puntatore in un punto dello schermo, `x,y,d` tasto destro, `vai:x,y` solo il puntatore, `ctrl+n`, `F2`, `invio`, `testo:ciao`, `menu:Nome`,
/// `tab`, `agita`, `aspetta` (un secondo vero; `aspetta5`: cinque), `finestra:Titolo`, `tieni:destra,500`, `gira:1000`, `porta:x,y,a,b` da un punto all'altro, `scrivania:/file` ce lo mette. I punti sono della finestra davanti.
fn passo(t: &mut T, p: &str) {
    let v: Vec<&str> = p.split(',').collect();
    if p == "invio" {
        t.0.key(Key::Enter, Mods::NONE);
    } else if p == "tab" {
        t.0.key(Key::Tab, Mods::NONE);
    } else if let Some(n) = p.strip_prefix("aspetta") {
        for _ in 0..n.parse().unwrap_or(1) {
            std::thread::sleep(std::time::Duration::from_millis(800));
            disegna(t, 10);
        }
    } else if let Some((k, ms)) = p.strip_prefix("tieni:").and_then(|p| p.split_once(',')) {
        // Un tasto tenuto giù, come in un gioco: `su`, `giu`, `sinistra`, `destra`, `invio`, `spazio` o una lettera, e per quanti millesimi.
        let k = match k { "su" => Key::Up, "giu" => Key::Down, "sinistra" => Key::Left, "destra" => Key::Right, "invio" => Key::Enter, "spazio" => Key::Char(' '), _ => Key::Char(k.chars().next().unwrap()) };
        t.0.event(Event::KeyUp(Key::Enter)); // Quello che ha aperto il programma.
        t.0.event(Event::Key(k, Mods::NONE));
        gira(t, ms.parse().unwrap());
        t.0.event(Event::KeyUp(k));
        gira(t, 50);
    } else if let Some(ms) = p.strip_prefix("gira:") {
        gira(t, ms.parse().unwrap());
    } else if p == "agita" {
        // Il puntatore a spasso per la finestra (PuTTYgen ci fa le chiavi).
        let f = t.0.frame_of(*t.0.window_ids().last().unwrap()).unwrap();
        for i in 0..900 {
            t.0.pointer(f.x + 60 + i * 11 % 400, f.y + 90 + i * 17 % 150);
            t.wait(20);
        }
    } else if let Some(x) = p.strip_prefix("finestra:") {
        // Finché non si apre (la rete ha i suoi tempi).
        for _ in 0..1000 {
            if titoli(t).last().is_some_and(|t| t.contains(x)) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
            t.wait(20);
        }
    } else if let Some(x) = p.strip_prefix("testo:") {
        t.text(x);
    } else if let Some((x, y)) = p.strip_prefix("lento:").and_then(|p| p.split_once(',')) {
        // Un clic con la sua durata, come quello di una mano.
        let f = t.0.frame_of(*t.0.window_ids().last().unwrap()).unwrap();
        t.0.pointer(f.x + x.parse::<i32>().unwrap(), f.y + y.parse::<i32>().unwrap());
        gira(t, 60);
        t.0.event(Event::Button { left: true, right: false, middle: false });
        gira(t, 80);
        t.0.event(Event::Button { left: false, right: false, middle: false });
        gira(t, 60);
    } else if let Some(x) = p.strip_prefix("scrivania:") {
        // Un file vero sulla scrivania.
        let (b, d) = (std::fs::read(x).unwrap(), t.0.fs.desktop);
        let n = b.len() as u64;
        t.0.fs.add(d, x.rsplit('/').next().unwrap(), Kind::Office(b), n, 0);
    } else if let Some(x) = p.strip_prefix("porta:") {
        // Premuto nel primo punto (con `@` è dello schermo: un file della scrivania), portato nel secondo e lasciato.
        let f = t.0.frame_of(*t.0.window_ids().last().unwrap()).unwrap();
        let n: Vec<i32> = x.trim_start_matches('@').split(',').map(|n| n.parse().unwrap()).collect();
        let da = if x.starts_with('@') { (n[0], n[1]) } else { (f.x + n[0], f.y + n[1]) };
        let a = (f.x + n[2], f.y + n[3]);
        for i in 0..=20 {
            t.0.pointer(da.0 + (a.0 - da.0) * i / 20, da.1 + (a.1 - da.1) * i / 20);
            gira(t, 60);
            if i == 0 {
                t.0.event(Event::Button { left: true, right: false, middle: false });
                gira(t, 80);
            }
        }
        gira(t, 200);
        schermo(t);
        t.0.event(Event::Button { left: false, right: false, middle: false });
        gira(t, 100);
    } else if let Some(x) = p.strip_prefix("tira:") {
        // Un file dei Documenti, fuori dal banco, accanto alle immagini.
        let id = t.0.fs.lookup(t.0.fs.docs, x).unwrap_or_else(|| panic!("{x} non c'è"));
        let Kind::Office(b) = &t.0.fs.node(id).kind else { panic!("{x} non è un file di byte") };
        std::fs::write(format!("{}/{x}", std::env::var("FOTO").unwrap()), b).unwrap();
    } else if let Some(x) = p.strip_prefix("ctrl+") {
        t.0.key(Key::Char(x.chars().next().unwrap()), Mods { ctrl: true, ..Mods::NONE });
        t.0.event(Event::ModsUp(Mods::NONE));
    } else if let Some(x) = p.strip_prefix("F") {
        t.0.key(Key::F(x.parse().unwrap()), Mods::NONE);
    } else if let Some((x, y)) = p.strip_prefix('@').and_then(|p| p.split_once(',')) {
        // Un punto dello schermo, per la barra di sistema.
        clic(t, (x.parse().unwrap(), y.parse().unwrap()), false);
    } else if let Some((x, y)) = p.strip_prefix("su:").and_then(|p| p.split_once(',')) {
        t.0.pointer(x.parse().unwrap(), y.parse().unwrap());
    } else if let Some((x, y)) = p.strip_prefix("vai:").and_then(|p| p.split_once(',')) {
        let f = t.0.frame_of(*t.0.window_ids().last().unwrap()).unwrap();
        t.0.pointer(f.x + x.parse::<i32>().unwrap(), f.y + y.parse::<i32>().unwrap());
    } else if let Some(x) = p.strip_prefix("menu:") {
        let id = *t.0.window_ids().last().unwrap();
        let v = t.0.app_of(id).unwrap().menus(&haiku_desk::fs::Fs::default());
        let v = v.into_iter().flat_map(|m| m.1).find(|m| m.label.replace(' ', "_").starts_with(x)).unwrap();
        t.0.menu_action(v.id);
    } else {
        let f = t.0.frame_of(*t.0.window_ids().last().unwrap()).unwrap();
        clic(t, (f.x + v[0].parse::<i32>().unwrap(), f.y + v[1].parse::<i32>().unwrap()), v.len() > 2);
    }
}

/// Un programma a scelta, per guardarlo: `EXE=file FOTO=cartella PASSI='x,y ctrl+n'` (vedi `passo`); `CARTELLA` se ha dei
/// file accanto, `DATO` se deve aprirne uno.
#[test]
#[ignore = "serve EXE"]
fn prova_exe() {
    let _t = TURNO.lock().unwrap_or_else(|e| e.into_inner());
    let exe = std::env::var("EXE").unwrap();
    PORTA.store(std::env::var("RETE").map_or(0, |p| p.parse().unwrap()), Ordering::Relaxed);
    let nome = std::path::Path::new(&exe).file_name().unwrap().to_str().unwrap();
    let (mut t, _) = apri_con(&std::fs::read(&exe).unwrap(), &std::env::var("CARTELLA").unwrap_or_default(), nome);
    schermo(&mut t);
    for p in std::env::var("PASSI").unwrap_or_default().split_whitespace() {
        passo(&mut t, p);
        schermo(&mut t);
        println!("{p}: {:?}", titoli(&mut t));
    }
    ascolto();
    // Quello che ha stampato.
    for i in t.0.fs.children(t.0.fs.docs).into_iter().filter(|_| std::env::var("FOTO").is_ok()) {
        if let Kind::Office(b) = &t.0.fs.node(i).kind {
            std::fs::write(format!("{}/{}", std::env::var("FOTO").unwrap(), t.0.fs.node(i).name), b).unwrap();
        }
    }
    let nulla = haiku_desk::fs::Fs::default();
    for id in t.0.window_ids() {
        for (n, v) in t.0.app_of(id).unwrap().menus(&nulla) {
            println!("{n}: {}", v.iter().map(|x| x.label.as_str()).collect::<Vec<_>>().join(" | "));
        }
    }
}
