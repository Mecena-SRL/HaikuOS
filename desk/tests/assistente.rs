//! L'app Assistente con un motore finto: elenco, scarico, discorso, tasti.
use std::sync::Mutex;

use haiku_desk::app::AppKind;
use haiku_desk::desk::Desk;
use haiku_desk::input::{Event, Key, Mods};
use haiku_desk::modelli::{self, Battuta, Fai, File, Motore, Stato};

#[derive(Default)]
struct Dentro {
    st: Stato,
    fatto: Vec<String>,
}
struct Finto(Mutex<Dentro>);
static FINTO: Finto = Finto(Mutex::new(Dentro { st: Stato { file: Vec::new(), scarica: None, carica: None, aperto: None, parla: false, legge: 0, scritte: 0, ritmo: 0, scheda: false, errore: None, liberi: 0 }, fatto: Vec::new() }));
static MOTORE: &dyn Motore = &FINTO;

impl Motore for Finto {
    fn giro(&self) -> u32 {
        self.0.lock().unwrap().fatto.len() as u32 + 1
    }
    fn stato(&self) -> Stato {
        self.0.lock().unwrap().st.clone()
    }
    fn battute(&self) -> &[Battuta] {
        &[]
    }
    fn fai(&self, f: Fai) {
        let mut d = self.0.lock().unwrap();
        let s = match f {
            Fai::Scarica(u, n, _) => format!("scarica {n} da {u}"),
            Fai::Apri(n) => format!("apri {n}"),
            Fai::Togli(n) => format!("togli {n}"),
            Fai::Chiedi(t) => {
                d.st.parla = true;
                format!("chiedi {t}")
            }
            Fai::Basta => {
                d.st.parla = false;
                "basta".into()
            }
            Fai::Ferma => "ferma".into(),
            Fai::Chiudi => "chiudi".into(),
            Fai::Nuovo => "nuovo".into(),
        };
        d.fatto.push(s);
    }
}

fn scrivi(d: &mut Desk, t: &str) {
    for c in t.chars() {
        d.event(Event::Key(Key::Char(c), Mods::NONE));
    }
    d.event(Event::Key(Key::Enter, Mods::NONE));
}
fn fatto() -> Vec<String> {
    std::mem::take(&mut FINTO.0.lock().unwrap().fatto)
}

#[test]
fn dal_modello_alla_domanda() {
    modelli::set_motore(&MOTORE);
    // Anche sullo schermo più piccolo.
    for (w, h) in [(1280, 800), (480, 272)] {
        let mut d = Desk::new(w, h, 256);
        let mut px = vec![0; (w * h) as usize];
        let mut t = 0;
        let mut frame = |d: &mut Desk| {
            t += 500;
            d.tick(t);
            d.frame(&mut px, w as usize);
        };
        d.open(AppKind::Assistente, None);
        (0..6).for_each(|_| frame(&mut d));
        scrivi(&mut d, "http://sito.it/a.gguf");
        assert!(fatto().is_empty(), "solo collegamenti sicuri");
        d.event(Event::Key(Key::Char('a'), Mods { ctrl: true, ..Mods::NONE }));
        scrivi(&mut d, "https://sito.it/m/a.gguf");
        assert_eq!(fatto(), ["scarica a.gguf da https://sito.it/m/a.gguf"]);
        frame(&mut d);

        FINTO.0.lock().unwrap().st.file = vec![File { nome: "a.gguf".into(), byte: 5_000_000, intero: true }];
        frame(&mut d);
        FINTO.0.lock().unwrap().st.aperto = Some("a.gguf".into());
        frame(&mut d);
        scrivi(&mut d, "come va?");
        assert_eq!(fatto(), ["chiedi come va?"]);
        frame(&mut d);
        // Mentre risponde non si manda altro; Esc lo ferma.
        scrivi(&mut d, "e poi?");
        assert!(fatto().is_empty());
        d.event(Event::Key(Key::Esc, Mods::NONE));
        assert_eq!(fatto(), ["basta"]);
        FINTO.0.lock().unwrap().st = Stato::default();
    }
}
