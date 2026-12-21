//! Programmi Linux dal Terminale: la scrivania vera, con la CPU delle prove del layer (`ptrace`).
#![cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[allow(dead_code)]
#[path = "../../cushion/tests/host/mod.rs"]
mod host;
use haiku_cushion::Machine;
use haiku_desk::app::AppKind;
use haiku_desk::apps::{sh, terminal::Terminal};
use haiku_desk::fs::Kind;
use haiku_desk::input::{Key, Mods};
use haiku_desk::linux::{set_hooks, Hooks};
use haiku_desk::Desk;
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

static PORTA: AtomicU16 = AtomicU16::new(0);
static mut CPU: Option<host::Host> = None;

fn mono() -> u64 {
    static T: OnceLock<Instant> = OnceLock::new();
    T.get_or_init(Instant::now).elapsed().as_nanos() as u64
}

struct T(Desk, u32, u32);

impl T {
    fn term(&mut self) -> &mut Terminal {
        // SAFETY: la finestra è un Terminale.
        unsafe { &mut *(self.0.app_of(self.1).unwrap().as_mut() as *mut dyn haiku_desk::app::App as *mut Terminal) }
    }
    fn text(&mut self, s: &str) {
        s.chars().for_each(|c| _ = self.0.key(if c == '\n' { Key::Enter } else { Key::Char(c) }, Mods::NONE));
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

#[test]
fn programmi_dal_terminale() {
    set_hooks(Hooks {
        // SAFETY: una prova sola, un thread solo.
        machine: || unsafe { (*std::ptr::addr_of_mut!(CPU)).get_or_insert_with(Default::default) as &mut dyn Machine }.into(),
        mono,
        real: || 1_797_876_000_000_000_000,
        random: || mono().wrapping_mul(0x9E37_79B9_7F4A_7C15),
        free: || (65536, 64 << 20),
        net: || Box::new(host::Wire::new(PORTA.load(Ordering::Relaxed))),
    });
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
