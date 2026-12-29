//! Comandi del Terminale (`apps/sh.rs`), una riga alla volta su una scrivania vera.
use haiku_desk::app::AppKind;
use haiku_desk::apps::terminal::Terminal;
use haiku_desk::input::{Key, Mods};
use haiku_desk::Desk;

/// Le prove girano una alla volta: Wi-Fi e Bluetooth sono uno solo per tutto il processo, e ogni
/// scrivania li legge a ogni giro.
static RADIO_IN_PROVA: std::sync::Mutex<()> = std::sync::Mutex::new(());

struct T(Desk, u32, #[allow(dead_code)] std::sync::MutexGuard<'static, ()>);

impl T {
    fn new() -> T {
        let fila = RADIO_IN_PROVA.lock().unwrap_or_else(|e| e.into_inner());
        let mut d = Desk::new(1280, 800, 256);
        d.tick(1000);
        let id = d.open(AppKind::Terminal, None);
        T(d, id, fila)
    }
    /// Le righe scritte da `l` (senza il prompt).
    fn run(&mut self, l: &str) -> String {
        self.run_e(l, 0)
    }
    /// Come `run`, poi `giri` della scrivania: per le righe che aspettano la radio.
    fn run_e(&mut self, l: &str, giri: u32) -> String {
        for c in l.chars() {
            self.0.key(Key::Char(c), Mods::NONE);
        }
        let id = self.1;
        // SAFETY: la finestra `id` è un Terminale.
        let te = |d: &mut Desk| unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn haiku_desk::app::App as *mut Terminal) };
        let n = te(&mut self.0).views[0].lines.len();
        self.0.key(Key::Enter, Mods::NONE);
        for _ in 0..giri {
            self.0.tick(self.0.now + 20);
        }
        let v = &te(&mut self.0).views[0].lines;
        v.get(n + 1..).unwrap_or(&[]).iter().map(|l| l.0.as_str()).collect::<Vec<_>>().join("\n")
    }
}

/// Righe e uscita attesa. Confrontate con bash e coreutils sulle stesse righe (cambiano solo
/// i messaggi, in italiano).
#[test]
fn comandi_come_su_linux() {
    let mut t = T::new();
    t.run("mkdir -p prove/a/b && cd prove");
    for (l, want) in [
        ("printf 'pera 3\\nmela 10\\nuva 2\\nmela 10\\n' > f; cat f | wc -l", "4"),
        ("sort f | uniq -c | sort -rn | head -1", "      2 mela 10"),
        ("sort -k 2 -n f | head -n 2", "uva 2\npera 3"),
        ("cut -d ' ' -f 2 f | paste -s -d +", "3+10+2+10"),
        ("grep -n mela f", "2:mela 10\n4:mela 10"),
        ("grep -c a$ f; grep -vE 'mela|uva' f", "0\npera 3"),
        ("grep -oE '[0-9]+' f | tail -n +3", "2\n10"),
        ("grep 'm\\(el\\)a' f | wc -l; grep -w el f || echo no", "2\nno"),
        ("grep -F 'a.b' f; echo $?", "1"),
        ("sed 's/\\([a-z]*\\) \\([0-9]*\\)/\\2 \\1/' f | head -1", "3 pera"),
        ("sed -n '2,3p' f", "mela 10\nuva 2"),
        ("sed '/mela/d; s/a/A/g' f", "perA 3\nuvA 2"),
        ("sed '$d' f | tail -1; sed 2q f | wc -l", "uva 2\n2"),
        ("awk '/mela/ {print NR \": \" $1, $NF}' f", "2: mela 10\n4: mela 10"),
        ("awk -F e '{print $2}' f | head -1", "ra 3"),
        ("tr a-z A-Z < f | head -1; echo aabb | tr -s a; echo a1b2 | tr -cd 0-9", "PERA 3\nabb\n12"),
        ("echo uno due > g; echo tre >> g; cat -n g", "     1  uno due\n     2  tre"),
        ("cat manca 2>&1 | head -1", "cat: manca: file o cartella inesistente"),
        ("cat manca 2>/dev/null; echo $?", "1"),
        ("false && echo si || echo no; true; echo $?", "no\n0"),
        ("X='due parole'; echo \"$X\" '$X' \\$X", "due parole $X $X"),
        ("echo $(cat g | wc -w) $((2 + 3 * 4)) $(( (7 - 1) / 2 ))", "3 14 3"),
        ("N=5; echo $((N * 2)) ${N}x", "10 5x"),
        ("touch u1.txt u2.txt v.md; echo u*.txt [v]*.md '*.txt' u?.txt nulla*", "u1.txt u2.txt v.md *.txt u1.txt u2.txt nulla*"),
        ("ls -1 *.txt | xargs -n 1 echo x", "x u1.txt\nx u2.txt"),
        ("ls *.txt | xargs -I {} echo [{}]", "[u1.txt]\n[u2.txt]"),
        ("find . -name '*.txt'", "./u1.txt\n./u2.txt"),
        ("find . -type d", ".\n./a\n./a/b"),
        ("find . -name 'u*' -exec basename {} .txt \\;", "u1\nu2"),
        ("seq 3 | tac | paste -s -d ,; seq 10 -4 1", "3,2,1\n10\n6\n2"),
        ("printf '%5d|%-4s|%03d|%x\\n' 42 ab 7 255", "   42|ab  |007|ff"),
        ("echo ciao | base64; echo Y2lhbwo= | base64 -d", "Y2lhbwo=\nciao"),
        ("printf abc | sha256sum", "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  -"),
        ("printf 'AB\\n' | xxd", "00000000: 4142 0a                                  AB."),
        ("printf 'a\\nb\\nc\\n' > x; printf 'a\\nB\\nc\\nd\\n' > y; diff x y", "2c2\n< b\n---\n> B\n3a4\n> d"),
        ("comm -12 x x | wc -l; cmp x y", "3\nx y differiscono: byte 3, riga 2"),
        ("cp x a && mv a/x a/z && cat a/z | head -1; test -f a/z && echo ok; [ 3 -gt 5 ] || echo minore", "a\nok\nminore"),
        ("tar -czf t.tgz a x && tar -tf t.tgz", "a/\na/b/\na/z\nx"),
        ("mkdir e && tar xf t.tgz -C e && diff x e/x && cat e/a/z | wc -l", "3"),
        ("gzip -k x; ls x*; zcat x.gz | head -1; file x.gz x", "x   x.gz\na\nx.gz: dati gzip\nx: testo UTF-8"),
        ("rm a; rm -r a; ls -d a", "rm: a: è una cartella (usa rm -r)\nls: a: file o cartella inesistente"),
        ("rmdir e", "rmdir: e: la cartella non è vuota"),
        ("echo 'echo $1-$#; cat' > s.sh; sh s.sh k w", "k-2\ncat: manca il file"),
        ("date +%Y | wc -c; cal 2 2024 | tail -1", "5\n26 27 28 29"),
        ("basename /a/b.txt .txt; dirname /a/b.txt; expr 7 % 4", "b\n/a\n3"),
        ("echo a > /System/x", "/System: sola lettura"),
        ("ls -Q; vim; ecco", "ls: opzione -Q non gestita\nvim: non c'è: si installa con «apt install», seguito dal suo nome\necco: comando non trovato (help li elenca)"),
        ("echo \"aperta", "virgolette non chiuse"),
        ("yes | head -2; echo a;; echo b", "y\ny\na\ncomando non completo"),
        ("alias c='echo ciao'; c tu; echo 2*3 | bc", "ciao tu\n6"),
        ("cd ..; cd -; pwd | rev | cut -c 1-5 | rev", "/Users/utente/prove\nprove"),
    ] {
        assert_eq!(t.run(l), want, "{l}");
    }
}

/// Nessuna riga, per quanto storta, ferma la scrivania.
#[test]
fn righe_storte_senza_panico() {
    let mut t = T::new();
    t.run("mkdir p; cd p; printf 'a b\\nc\\n' > f");
    let bits = ["$", "${", "$(", ")", "((", "'", "\"", "\\", "|", ">", "<", ";", "&", "*", "[", "]", "{}", "~", "é", " ", "f", "-", "-n", "0", "9", "/", ".", ",", "s/", "%", "print", "!"];
    let mut r = 12345u32;
    let mut next = |n: usize| {
        r = r.wrapping_mul(1664525).wrapping_add(1013904223);
        (r >> 16) as usize % n
    };
    let cmds: Vec<&str> = haiku_desk::apps::sh::CMDS.iter().map(|c| c.0).filter(|c| !matches!(*c, "exit" | "yes" | "open")).collect();
    for k in 0..2000 {
        let mut l = String::from(cmds[k % cmds.len()]);
        for _ in 0..next(6) {
            l.push_str([" ", ""][next(4) / 3]);
            l.push_str(bits[next(bits.len())]);
        }
        l.push_str(["", " f", " < f"][next(3)]);
        t.run(&l);
    }
}

#[test]
fn tab_completa_comandi_e_percorsi() {
    let mut t = T::new();
    let mut tab = |s: &str| {
        s.chars().for_each(|c| drop(t.0.key(Key::Char(c), Mods::NONE)));
        t.0.key(Key::Tab, Mods::NONE);
        let id = t.1;
        // SAFETY: la finestra `id` è un Terminale.
        let te = unsafe { &mut *(t.0.app_of(id).unwrap().as_mut() as *mut dyn haiku_desk::app::App as *mut Terminal) };
        let r = te.views[0].input.text.clone();
        te.views[0].input.set("");
        r
    };
    assert_eq!(tab("sha2"), "sha256sum ");
    assert_eq!(tab("ls Docu"), "ls Documents/");
    assert_eq!(tab("ls | whoa"), "ls | whoami ");
    assert_eq!(tab("cat Do"), "cat Do", "Documents e Downloads: si sceglie");
}

/// Il comando `vpn`: importa un file, dice dove porta, accende, spegne e toglie.
#[test]
fn comando_vpn() {
    let mut t = T::new();
    assert_eq!(t.run("vpn"), "nessuna VPN: vpn importa file.conf");
    t.run("printf '[Interface]\\nPrivateKey = AgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgI=\\nAddress = 10.9.0.2/24\\n[Peer]\\nPublicKey = AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE=\\nAllowedIPs = 10.9.0.0/24\\nEndpoint = casa.it:51820\\n' > casa.conf");
    let r = t.run("vpn importa casa.conf");
    assert!(r.starts_with("casa  casa.it:51820") && r.contains("Porta a 10.9.0.0/24"), "{r}");
    assert!(t.run("vpn tutto").contains("non porta a tutta internet"));
    t.run("vpn giù");
    assert!(!haiku_desk::vpn::get().unwrap().accesa);
    t.run("vpn su");
    assert!(haiku_desk::vpn::get().unwrap().accesa);
    assert!(t.run("vpn boh").contains("non conosco «boh»"));
    assert_eq!(t.run("vpn togli"), "nessuna VPN: vpn importa file.conf");
}

/// Il comando `bluetooth`: cerca, abbina dicendo il numero da scrivere, elenca, dimentica.
#[test]
fn comando_bluetooth() {
    use haiku_desk::bluetooth::{self, Cosa, Dispositivo, Passo, Radio, Stato};
    use std::sync::Mutex;
    static S: Mutex<Option<Stato>> = Mutex::new(None);
    fn su(f: impl FnOnce(&mut Stato)) {
        f(S.lock().unwrap().get_or_insert_default());
    }
    static RADIO: Radio = Radio {
        // A ogni domanda un passo avanti: la ricerca finisce, il numero si scrive.
        stato: || {
            let mut s = S.lock().unwrap();
            let r = s.clone();
            if let Some(s) = &mut *s {
                s.cerca = false;
                match &mut s.abbina {
                    Some((_, p @ Passo::Scrivi(_))) => *p = Passo::Fatto,
                    Some((_, p @ Passo::Lavoro)) => *p = Passo::Fallito("non risponde"),
                    _ => {}
                }
            }
            r
        },
        accendi: |_| {},
        cerca: || su(|s| {
            let d = |n: u8, nome: &str, cosa| Dispositivo { id: [n; 6], nome: nome.into(), cosa, collegato: false, batteria: None, da_rifare: false };
            (s.cerca, s.vicini) = (true, vec![d(1, "Pebble", Cosa::Tastiera), d(2, "Rotto", Cosa::Mouse), d(3, "Stampante", Cosa::Altro), d(4, "Coso", Cosa::Ignoto)]);
        }),
        abbina: |id| {
            let id = *id;
            su(|s| {
                let d = s.vicini.iter().find(|d| d.id == id).unwrap().clone();
                s.abbina = Some((d.nome.clone(), if id[0] == 1 { Passo::Scrivi(42) } else { Passo::Lavoro }));
                if id[0] == 1 {
                    s.abbinati.push(Dispositivo { collegato: true, batteria: Some(77), ..d });
                }
            })
        },
        rispondi: |_| su(|s| s.abbina = None),
        collega: |id, si| {
            let id = *id;
            su(|s| s.abbinati.iter_mut().filter(|d| d.id == id).for_each(|d| d.collegato = si))
        },
        dimentica: |id| {
            let id = *id;
            su(|s| s.abbinati.retain(|d| d.id != id))
        },
        tasto: || None,
        chiavi: || vec![],
        cambiate: || false,
        ricorda: |_| {},
    };
    let mut t = T::new();
    assert!(t.run("bluetooth").contains("nessun controller Bluetooth"));
    bluetooth::set(&RADIO);
    su(|_| {});
    assert_eq!(t.run("bluetooth"), "acceso");
    assert_eq!(t.run_e("bluetooth cerca", 6), "Pebble  Tastiera\nRotto  Mouse\nStampante  Non ancora supportato\nCoso  Tipo da scoprire");
    assert_eq!(t.run_e("bluetooth abbina Pebble && echo poi", 6), "Pebble: abbinato\npoi");
    assert_eq!(t.run("bluetooth"), "acceso\n* Pebble  Collegato · batteria 77%");
    t.run("bluetooth scollega Pebble");
    assert_eq!(t.run("bluetooth"), "acceso\n  Pebble  Si collega da solo quando è acceso e vicino");
    t.run("bluetooth collega Pebble");
    assert!(t.run("bluetooth").contains("* Pebble") && t.run("bluetooth collega Boh").contains("non è fra gli abbinati"));
    assert!(t.run_e("bluetooth abbina Rotto", 6).contains("Rotto: non risponde"));
    assert!(t.run_e("bluetooth abbina Stampante", 6).contains("non sappiamo ancora usarlo"));
    assert!(t.run_e("bluetooth abbina Boh", 6).contains("non si fa trovare"));
    assert!(t.run("bluetooth dimentica Boh").contains("non è fra gli abbinati"));
    su(|s| s.abbinati[0].collegato = false);
    assert!(!t.run("bluetooth").contains('*'));
    t.run("bluetooth collega Pebble");
    assert!(t.run("bluetooth").contains("* Pebble"));
    assert!(t.run("bluetooth collega Boh").contains("non è fra gli abbinati"));
    t.run("bluetooth dimentica Pebble");
    assert_eq!(t.run("bluetooth"), "acceso");
    t.run("bluetooth spegni");
    assert_eq!(t.run("bluetooth"), "spento");
    assert!(t.run_e("bluetooth cerca", 6).contains("è spento"));
    t.run("bluetooth accendi");
}

/// Il comando `wifi`: la riga aspetta la radio, il resto della scrivania no.
#[test]
fn comando_wifi() {
    use haiku_desk::wifi::{self, Lavoro, Radio, Rete, Stato};
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::SeqCst};
    static PRONTA: AtomicBool = AtomicBool::new(true);
    static ULTIMO: AtomicU32 = AtomicU32::new(0);
    static FATTI: std::sync::Mutex<Vec<Lavoro>> = std::sync::Mutex::new(Vec::new());
    static RADIO: Radio = Radio {
        chiedi: |l| {
            FATTI.lock().unwrap().push(l);
            ULTIMO.fetch_add(1, SeqCst) + 1
        },
        esito: |id| {
            let r = |nome: &str, protetta| Rete { nome: nome.into(), canale: 6, segnale: -40, protetta, ok: true };
            PRONTA.load(SeqCst).then(|| match &FATTI.lock().unwrap()[id as usize - 1] {
                Lavoro::Cerca => Ok(vec![r("Casa", false), r("Zia Ada", true)]),
                Lavoro::Collega { nome, password } if nome == "Zia Ada" && password != "segreta99" => Err("password sbagliata"),
                _ => Ok(Vec::new()),
            })
        },
        ricorda: |_, _| {},
        stato: || Some(Stato { rete: "Casa".into(), collegata: true, smesso: false }),
    };
    let mut t = T::new();
    assert!(t.run("wifi").contains("serve una chiavetta Wi-Fi"));
    wifi::set(&RADIO);
    assert_eq!(t.run("wifi"), "* Casa  canale 6  -40 dBm  aperta\n  Zia Ada  canale 6  -40 dBm  con password");
    assert_eq!(t.run("wifi | grep -c canale && echo poi"), "2\npoi");
    assert_eq!(t.run("wifi collega Casa"), "collegata a Casa");
    assert_eq!(wifi::scelta(), Some("Casa"));
    assert_eq!(t.run("wifi collega 'Zia Ada' segreta99; echo $?"), "collegata a Zia Ada\n0");
    assert_eq!(t.run("wifi collega 'Zia Ada' boh || echo no"), "wifi: password sbagliata\nno");
    assert!(t.run("wifi collega 'Zia Ada'").contains("serve la password"));
    assert!(t.run("wifi collega Nessuna").contains("rete non trovata"));
    assert!(t.run("echo $(wifi)").contains("solo dalla riga di comando"));
    assert_eq!(wifi::scelta(), Some("Zia Ada"));
    assert_eq!(t.run("wifi scollega"), "");
    assert_eq!(wifi::scelta(), None);
    assert_eq!(t.run("wifi spegni && wifi accendi; echo $?"), "0");
    assert!(matches!(FATTI.lock().unwrap()[..], [.., Lavoro::Accendi(false), Lavoro::Accendi(true)]) && wifi::acceso());
    // La radio lavora: la riga aspetta, un giro della scrivania non la finisce; Ctrl+C lascia perdere.
    PRONTA.store(false, SeqCst);
    assert_eq!(t.run("wifi && echo dopo"), "");
    t.0.tick(2000);
    t.0.key(Key::Char('x'), Mods::NONE);
    t.0.key(Key::Char('c'), Mods { ctrl: true, ..Mods::NONE });
    assert_eq!(t.run("echo libero"), "libero");
}

#[test]
fn incolla_piu_righe_ctrl_r_e_file_trascinato() {
    use haiku_desk::app::App;
    let mut t = T::new();
    t.run("echo primo > nota.txt");
    t.run("echo 'due parole' > 'mia nota'");
    let id = t.1;
    // SAFETY: la finestra `id` è un Terminale.
    let te = |d: &mut Desk| unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut Terminal) };
    let v = Key::Char('v');
    let m = Mods { ctrl: true, shift: true, ..Mods::NONE };
    // Due righe: la prima volta avvisa e non esegue, la seconda le esegue.
    t.0.clip = "echo a\necho b\n".into();
    let n = te(&mut t.0).views[0].lines.len();
    t.0.key(v, m);
    assert_eq!(te(&mut t.0).views[0].lines.len(), n + 1);
    t.0.key(v, m);
    let out: Vec<String> = te(&mut t.0).views[0].lines[n + 1..].iter().map(|l| l.0.clone()).collect();
    assert_eq!((out[1].as_str(), out[3].as_str()), ("a", "b"));
    // Ctrl+R: il comando più recente che contiene «nota», poi quello prima.
    "nota".chars().for_each(|c| drop(t.0.key(Key::Char(c), Mods::NONE)));
    let r = Mods { ctrl: true, ..Mods::NONE };
    t.0.key(Key::Char('r'), r);
    assert_eq!(te(&mut t.0).views[0].input.text, "echo 'due parole' > 'mia nota'");
    t.0.key(Key::Char('r'), r);
    assert_eq!(te(&mut t.0).views[0].input.text, "echo primo > nota.txt");
    // Un file lasciato sulla finestra scrive il suo nome, fra apici se serve.
    te(&mut t.0).views[0].input.set("cat ");
    let f = t.0.fs.resolve(t.0.fs.home, "mia nota").unwrap();
    te(&mut t.0).give(f);
    t.0.tick(t.0.now + 20);
    assert_eq!(te(&mut t.0).views[0].input.text, "cat 'mia nota' ");
}

#[test]
fn una_finestra_nuova_ricorda_comandi_e_testo_e_salva() {
    use haiku_desk::app::App;
    let mut t = T::new();
    t.run("echo ricordami");
    t.0.key(Key::Char('+'), Mods { ctrl: true, ..Mods::NONE });
    t.0.key(Key::Char('s'), Mods { ctrl: true, shift: true, ..Mods::NONE });
    let f = t.0.fs.resolve(t.0.fs.docs, "Terminale.txt").unwrap();
    assert!(matches!(&t.0.fs.node(f).kind, haiku_desk::fs::Kind::Text(s) if s.contains("ricordami\n")));
    let id = t.0.open(AppKind::Terminal, None);
    let mut buf = vec![0u32; 1280 * 800];
    for i in 1..30 {
        t.0.tick(1000 + i * 50);
        drop(t.0.frame(&mut buf, 1280));
    }
    // SAFETY: la finestra `id` è un Terminale.
    let te = unsafe { &mut *(t.0.app_of(id).unwrap().as_mut() as *mut dyn App as *mut Terminal) };
    assert_eq!((te.zoom, te.views[0].sh.hist.last().map(String::as_str)), (2, Some("echo ricordami")));
}

/// Il comando `adb` con un telefono finto al posto del kernel: aspetta, dice a che punto è, salva, installa.
#[test]
fn comando_adb() {
    use haiku_desk::adb::{set_ganci, Esito, Ganci, Job, Passo, Telefono};
    use std::sync::Mutex;
    /// Lavoro in corso con i passi che mancano, e quelli chiesti finora.
    static TEL: Mutex<(Option<(Job, u32)>, Vec<String>)> = Mutex::new((None, Vec::new()));
    let mut t = T::new();
    assert!(t.run("adb devices").contains("nessun telefono"));
    set_ganci(Ganci {
        elenco: || vec![Telefono { id: 3, nome: "Prova".into(), collegato: false, da_autorizzare: false }],
        avvia: |id, j| {
            let mut s = TEL.lock().unwrap();
            let libero = id == 3 && s.0.is_none();
            if libero {
                s.1.push(match &j {
                    Job::Shell(c) => format!("shell {c}"),
                    Job::Pull(p) => format!("pull {p}"),
                    Job::Push(p, d, ..) => format!("push {p} {}", d.len()),
                });
                s.0 = Some((j, 0));
            }
            libero
        },
        passo: |_| {
            let mut s = TEL.lock().unwrap();
            let Some((j, n)) = &mut s.0 else { return Passo::Fatto(Err("perso".into())) };
            *n += 1;
            match (&*j, *n) {
                (_, 1) => Passo::Consenso,
                (_, 2) => Passo::Fa(9),
                (Job::Shell(c), _) if c == "dorme" => Passo::Fa(0),
                (Job::Shell(c), _) if c == "no" => Passo::Fatto(Ok(Esito { uscita: b"a\r\n".to_vec(), errori: b"male\n".to_vec(), codice: 4 })),
                (Job::Pull(p), _) if p == "/manca" => Passo::Fatto(Err("non c'è".into())),
                (Job::Pull(_), _) => Passo::Fatto(Ok(Esito { uscita: b"dal telefono\n".to_vec(), ..Default::default() })),
                _ => Passo::Fatto(Ok(Esito::default())),
            }
        },
        ferma: |_| TEL.lock().unwrap().0 = None,
    });
    assert_eq!(t.run("adb devices"), "Prova  pronto");
    assert!(t.run("adb").contains("uso: adb"));
    assert_eq!(t.run_e("adb shell no; echo fine $?", 10), "a\nmale\nfine 4");
    assert!(t.run_e("adb pull /sdcard/nota.txt && cat nota.txt", 10).ends_with("dal telefono"));
    assert_eq!(t.run_e("adb pull /manca || echo pazienza", 10), "adb: non c'è\npazienza");
    assert!(t.run("echo a | adb shell ls").contains("non legge da"));
    t.run_e("adb push nota.txt /sdcard/", 10);
    // Un pacchetto: prima si manda, poi si installa.
    t.run("zip nota.txt; mv nota.zip a.apk");
    assert!(t.run("adb install nota.txt").contains("non è un pacchetto Android"));
    t.run_e("adb install a.apk", 20);
    let s = TEL.lock().unwrap().1.clone();
    assert!(s.contains(&"push /sdcard/nota.txt 13".into()), "{s:?}");
    assert!(s[s.len() - 2].starts_with("push /data/local/tmp/haikuos.apk") && s[s.len() - 1].starts_with("shell pm install -r"), "{s:?}");
    // Ctrl+C lo ferma, e il telefono torna libero.
    t.run_e("adb shell dorme", 5);
    assert!(TEL.lock().unwrap().0.is_some());
    t.0.key(Key::Char('c'), Mods { ctrl: true, ..Mods::NONE });
    assert!(TEL.lock().unwrap().0.is_none());
}

/// Il comando `thunderbolt`: elenco, permesso a uno solo, errori del kernel.
#[test]
fn comando_thunderbolt() {
    use haiku_desk::tbolt::{set_ganci, Dispositivo, Ganci, Stato};
    use std::sync::Mutex;
    static V: Mutex<Vec<Dispositivo>> = Mutex::new(Vec::new());
    static SI: Mutex<Vec<u32>> = Mutex::new(Vec::new());
    let mut t = T::new();
    assert!(t.run("thunderbolt").contains("nessun controller"));
    set_ganci(Ganci {
        elenco: || Ok(V.lock().unwrap().clone()),
        consenti: |id| {
            SI.lock().unwrap().push(id);
            if id == 9 { Err("serve la protezione DMA") } else { Ok(()) }
        },
    });
    assert!(t.run("thunderbolt").contains("niente di collegato"));
    assert!(t.run("thunderbolt consenti").contains("nessun dispositivo aspetta"));
    let d = |id, stato| Dispositivo { id, nome: format!("Dock{id}"), stato };
    *V.lock().unwrap() = vec![d(2, Stato::Aperto), d(5, Stato::Aspetta)];
    let s = t.run("thunderbolt");
    assert!(s.contains("Dock2  collegato") && s.contains("5  Dock5  aspetta il tuo permesso"), "{s}");
    assert!(t.run("thunderbolt consenti").contains("Permesso dato"));
    V.lock().unwrap().push(d(9, Stato::Aspetta));
    assert!(t.run("thunderbolt consenti").contains("scrivi il numero"));
    assert!(t.run("thunderbolt consenti 77").contains("non c'è"));
    assert!(t.run("thunderbolt consenti 9").contains("serve la protezione DMA"));
    assert_eq!(*SI.lock().unwrap(), [5, 9]);
}
