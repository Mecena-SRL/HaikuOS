//! Schermi stretti (PSP, telefono): un pannello alla volta, scelto dalla riga in basso o dal fuoco.

use haiku_studio::art::Px;
use haiku_studio::editor::{Area, EdKey, Editor, Tab};
use haiku_studio::ui::{self, Hit};
use haiku_studio::format;

const FARO: &str = include_str!("../games/faro.hgame");
const TABS: [Tab; 8] = [Tab::Mondo, Tab::Mappa, Tab::Database, Tab::Bibbia, Tab::Storia, Tab::Eventi, Tab::Preset, Tab::Gioca];

fn editor(w: i32, h: i32) -> Editor {
    let mut ed = Editor::new(format::parse(FARO).unwrap());
    ed.resize(w, h);
    ed
}

fn tap(ed: &mut Editor, x: i32, y: i32) {
    ed.mouse(x, y, true);
    ed.mouse(x, y, false);
}

#[test]
fn stretto_solo_sotto_la_soglia_e_il_largo_non_cambia() {
    for (w, h, narrow) in [(480, 272, true), (390, 844, true), (640, 360, false), (800, 480, false), (1280, 800, false), (3840, 2160, false)] {
        let l = ui::layout(w, h, Area::Side);
        assert_eq!(l.narrow, narrow, "{w}x{h}");
        if !narrow {
            // Tre colonne che non si sovrappongono.
            assert!(l.side.x + l.side.w <= l.main.x && l.main.x + l.main.w <= l.insp.x, "{w}x{h}");
            assert!(l.segs.iter().all(|r| r.w == 0));
        }
    }
}

#[test]
fn ogni_scheda_e_pannello_si_disegna_dentro_lo_schermo() {
    for (w, h) in [(480, 272), (390, 844), (800, 480)] {
        let mut ed = editor(w, h);
        for t in TABS {
            for a in [Area::Side, Area::Main, Area::Insp] {
                ed.set_tab(t);
                ed.area = a;
                let mut px = vec![0u32; (w * h) as usize];
                ui::draw(&mut Px { px: &mut px, w, h }, &ed, w, h);
                let l = ed.layout();
                for wi in ui::widgets(&ed, &l) {
                    assert!(wi.r.x >= 0 && wi.r.y >= 0 && wi.r.x + wi.r.w <= w && wi.r.y + wi.r.h <= h, "{w}x{h} {t:?} {a:?}: {:?} {:?}", wi.hit, wi.r);
                }
            }
        }
    }
}

#[test]
fn stretto_si_tocca_solo_il_pannello_che_si_vede() {
    let (w, h) = (390, 844);
    let mut ed = editor(w, h);
    ed.set_tab(Tab::Database);
    for (a, only) in [(Area::Side, "side"), (Area::Main, "main"), (Area::Insp, "insp")] {
        ed.area = a;
        let l = ed.layout();
        let ws = ui::widgets(&ed, &l);
        let has_row = ws.iter().any(|x| matches!(x.hit, Hit::Row(_)));
        let has_field = ws.iter().any(|x| matches!(x.hit, Hit::Field(_)));
        assert_eq!(has_row, only == "side", "{only}");
        assert_eq!(has_field, only == "insp", "{only}");
        // La barra in alto e la riga dei pannelli ci sono sempre.
        assert_eq!(ws.iter().filter(|x| matches!(x.hit, Hit::Pane(_))).count(), 3);
        assert!(ws.iter().any(|x| matches!(x.hit, Hit::Op(_))));
    }
}

#[test]
fn la_riga_dei_pannelli_porta_il_fuoco_e_le_frecce_cambiano_scheda() {
    let (w, h) = (480, 272);
    let mut ed = editor(w, h);
    ed.set_tab(Tab::Database);
    assert_eq!(ed.area, Area::Side);
    for (k, a) in [Area::Main, Area::Insp, Area::Side].into_iter().enumerate() {
        let l = ed.layout();
        let sg = l.segs[[Area::Side, Area::Main, Area::Insp].iter().position(|x| *x == a).unwrap()];
        tap(&mut ed, sg.x + sg.w / 2, sg.y + sg.h / 2);
        assert_eq!(ed.area, a, "passo {k}");
    }
    // «›» passa alla scheda dopo, «‹» a quella prima (si gira intorno).
    let l = ed.layout();
    tap(&mut ed, l.next.x + l.next.w / 2, l.next.y + l.next.h / 2);
    assert_eq!(ed.tab, Tab::Bibbia);
    let l = ed.layout();
    tap(&mut ed, l.prev.x + l.prev.w / 2, l.prev.y + l.prev.h / 2);
    assert_eq!(ed.tab, Tab::Database);
    ed.set_tab(Tab::Mondo);
    let l = ed.layout();
    tap(&mut ed, l.prev.x + l.prev.w / 2, l.prev.y + l.prev.h / 2);
    assert_eq!(ed.tab, Tab::Gioca, "dalla prima si torna all'ultima");
    // Il tasto Tab gira tra i pannelli, come sul largo.
    ed.set_tab(Tab::Database);
    ed.key(EdKey::Tab);
    assert_eq!(ed.area, Area::Main);
    // I tasti L e R delle console fanno lo stesso dei pulsanti «‹ ›».
    ed.step_tab(1);
    assert_eq!((ed.tab, ed.area), (Tab::Bibbia, Area::Side));
    ed.step_tab(-1);
    ed.step_tab(-3);
    assert_eq!(ed.tab, Tab::Gioca);
}

#[test]
fn scelta_una_voce_si_passa_alla_pagina_ma_non_sulla_mappa() {
    let (w, h) = (390, 844);
    let mut ed = editor(w, h);
    ed.set_tab(Tab::Eventi);
    let l = ed.layout();
    let row = ui::widgets(&ed, &l).into_iter().find(|x| matches!(x.hit, Hit::Row(_))).expect("una riga");
    tap(&mut ed, row.r.x + row.r.w / 2, row.r.y + row.r.h / 2);
    assert_eq!(ed.area, Area::Main, "evento scelto: si vede il testo");
    ed.set_tab(Tab::Mappa);
    ed.area = Area::Side;
    let l = ed.layout();
    let row = ui::widgets(&ed, &l).into_iter().find(|x| matches!(x.hit, Hit::Row(_))).expect("un tile");
    tap(&mut ed, row.r.x + row.r.w / 2, row.r.y + row.r.h / 2);
    assert_eq!(ed.area, Area::Side, "sulla mappa il tile resta nell'elenco");
    // Largo: il fuoco va alla lista e basta (non c'è niente da cambiare).
    let mut ed = editor(1280, 800);
    ed.set_tab(Tab::Eventi);
    let l = ed.layout();
    let row = ui::widgets(&ed, &l).into_iter().find(|x| matches!(x.hit, Hit::Row(_))).unwrap();
    tap(&mut ed, row.r.x + row.r.w / 2, row.r.y + row.r.h / 2);
    assert_eq!(ed.area, Area::Side);
}

#[test]
fn suoni_e_crea_si_disegnano_stretti() {
    for (w, h) in [(480, 272), (390, 844)] {
        let mut ed = editor(w, h);
        ed.key(EdKey::F(10));
        let mut px = vec![0u32; (w * h) as usize];
        ui::draw(&mut Px { px: &mut px, w, h }, &ed, w, h);
        ed.key(EdKey::Esc);
        ed.key(EdKey::Ctrl('g'));
        ui::draw(&mut Px { px: &mut px, w, h }, &ed, w, h);
    }
}
