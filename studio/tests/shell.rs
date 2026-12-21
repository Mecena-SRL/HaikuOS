//! `Shell`: la sessione di Studio che ogni ospite (kernel, app isolata, finestra) pilota.

use haiku_studio::art::Px;
use haiku_studio::editor::{EdKey, Tab};
use haiku_studio::shell::{Out, Shell};
use haiku_studio::{format, ui};

const FARO: &str = include_str!("../games/faro.hgame");
const W: i32 = 480;
const H: i32 = 272;

fn shell() -> Shell {
    Shell::new(format::parse(FARO).unwrap(), W, H, 44100, 0)
}

fn draw(s: &mut Shell, now: u64) -> (bool, Vec<u32>) {
    let mut px = vec![0u32; (W * H) as usize];
    let drew = s.frame(now, &mut Px { px: &mut px, w: W, h: H });
    (drew, px)
}

#[test]
fn disegna_l_editor_una_volta_e_poi_aspetta_un_evento() {
    let mut s = shell();
    let (drew, px) = draw(&mut s, 1_000);
    assert!(drew && px.iter().any(|&p| p != 0), "primo fotogramma");
    // Uguale al disegno diretto dell'editor.
    let mut direct = vec![0u32; (W * H) as usize];
    ui::draw(&mut Px { px: &mut direct, w: W, h: H }, &s.ed, W, H);
    assert_eq!(px, direct);
    assert!(!draw(&mut s, 2_000).0, "nulla è cambiato");
    s.key(EdKey::Tab);
    assert!(draw(&mut s, 3_000).0, "un tasto ridisegna");
}

#[test]
fn f5_gioca_e_torna_all_editor_e_indietro_esce_solo_dall_editor() {
    let mut s = shell();
    assert_eq!(s.key(EdKey::F(5)), Out::None);
    assert!(s.playing());
    let (drew, _) = draw(&mut s, 1_000);
    assert!(drew);
    // In gioco i tasti sono del gioco: Esc apre il menu, non esce.
    assert_eq!(s.key(EdKey::Esc), Out::None);
    assert!(s.playing());
    assert_eq!(s.key(EdKey::F(5)), Out::None);
    assert!(!s.playing(), "F5 torna all'editor");
    s.key(EdKey::F(5));
    assert_eq!(s.back(), Out::None);
    assert!(!s.playing(), "indietro dal gioco");
    assert_eq!(s.back(), Out::Quit, "indietro dall'editor");
}

#[test]
fn il_pulsante_gioca_col_mouse_e_le_schede_non_cambiano_in_gioco() {
    let mut s = shell();
    let l = s.ed.layout();
    let (x, y) = (l.play.x + l.play.w / 2, l.play.y + l.play.h / 2);
    s.mouse(x, y, false);
    s.mouse(x, y, true);
    s.mouse(x, y, false);
    assert!(s.playing(), "clic su Gioca");
    let tab = s.ed.tab;
    s.step_tab(1);
    assert_eq!(s.ed.tab, tab, "in gioco L e R non fanno nulla");
    s.back();
    s.step_tab(1);
    assert_ne!(s.ed.tab, tab);
}

#[test]
fn salva_chiede_il_testo_all_ospite_e_poi_lo_dice_all_editor() {
    let mut s = shell();
    s.ed.set_tab(Tab::Mondo);
    s.ed.dirty = true;
    let Out::Save(text) = s.key(EdKey::Ctrl('s')) else { panic!("Ctrl+S deve chiedere di salvare") };
    assert!(format::parse(&text).is_ok(), "il testo è un progetto");
    s.saved("Salvato in prova".into());
    assert!(!s.ed.dirty);
    assert_eq!(s.ed.status, "Salvato in prova");
    assert_eq!(s.key(EdKey::Ctrl('q')), Out::Quit);
}

#[test]
fn pace_lascia_tempo_all_input_e_load_ferma_il_gioco() {
    let mut s = shell();
    s.key(EdKey::F(5));
    let (d1, _) = draw(&mut s, 1_000);
    assert!(d1);
    // Un fotogramma costato 50 ms: il prossimo non prima di altri 50 ms.
    s.pace(1_000, 51_000);
    assert!(!draw(&mut s, 60_000).0);
    assert!(draw(&mut s, 101_001).0);
    s.set_undo(6);
    s.load(format::parse(FARO).unwrap());
    assert!(!s.playing());
    assert!(!s.ed.dirty);
    assert_eq!(s.ed.undo_max, 6);
}

#[test]
fn render_da_campioni_e_la_musica_segue_il_gioco() {
    let mut s = shell();
    s.key(EdKey::F(5));
    let mut out = vec![0i16; 2048];
    for t in 0..30 {
        s.sound();
        draw(&mut s, 1_000 + t * 20_000);
        s.render(&mut out);
    }
    // Il gioco di prova ha una musica: nei campioni c'è qualcosa.
    assert!(out.iter().any(|&v| v != 0), "silenzio");
    // Fuori dal gioco la musica si ferma.
    s.back();
    for _ in 0..40 {
        s.sound();
        s.render(&mut out);
    }
    assert!(out.iter().all(|&v| v.abs() < 64), "la musica doveva sfumare");
}
