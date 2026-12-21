//! Screenshot dell'editor: una PPM per scheda a 1280×800 e una a 800×480.
//! Uso: `cargo run --example editor_shots -- /cartella` (predefinita `/tmp`).

use haiku_studio::art::Px;
use haiku_studio::editor::{Area, EdKey, Editor, Op, Tab};
use haiku_studio::{format, presets, ui};
use std::io::Write;

const EXTRA: &str = r#"
actor lia "Lia" class=ladro look=eroina
  bio "Figlia del guardiano del faro. Conosce ogni scoglio dell'isola e non ha paura del buio."
  ruolo "Protagonista"
  carattere "Testarda, ironica, leale."
  obiettivo "Riaccendere il faro prima della tempesta."
end
actor bruno "Bruno" class=mago look=mago lv=3
  bio "Vecchio studioso che vive nella torre."
end
event anziano
  say Anziano "Il faro si è spento da tre notti."
  if sw luce
    say Anziano "Grazie, ora le navi tornano!"
  else
    ask "Ci aiuterai?" "Sì" "No"
    if choice 0
      set luce on
      give chiave
    end
  end
end
cutscene intro
  fade in
  view mode7
  say "" "Isola di Sale, anno 312."
end
doc faro "Il faro" kind=lore
  Il faro dell'Isola di Sale fu costruito dai primi coloni, trecento anni fa, sulla roccia più alta della costa nord.
  La sua luce non è fuoco: è un cristallo che si nutre delle maree.
  Quando il cristallo si spegne, le navi si perdono e la nebbia sale fino al villaggio.
end
doc trama "Trama principale" kind=storia
  Atto 1: il faro si spegne.
end
doc battaglie "Sistema di combattimento" kind=design
  Preset a turni; incontri casuali nella foresta.
end
doc menu "Menu di pausa" kind=interfaccia
  Oggetti, Abilità, Equip, Salva.
end
"#;

fn main() {
    let dir = std::env::args().nth(1).unwrap_or_else(|| "/tmp".into());
    let mut p = format::parse(&presets::starter("Il Faro")).unwrap();
    for (n, _) in presets::MAPS {
        if p.map(n).is_none() {
            format::merge(&mut p, &presets::map_template(n, n).unwrap()).unwrap();
        }
    }
    format::merge(&mut p, EXTRA).unwrap();
    for (m, parent) in [("villaggio", "isola"), ("foresta", "isola"), ("castello", "isola"), ("casa", "villaggio"), ("grotta", "foresta")] {
        p.map_mut(m).unwrap().parent = parent.into();
    }
    let vil = format::entry(&p, "map", "villaggio").unwrap();
    format::merge(
        &mut p,
        &vil.replace(
            "\nend",
            "\n  npc 5 5 look=vecchio name=Anziano event=anziano\n  npc 13 7 look=mercante name=Mercante\n  door 3 4 -> casa:4,5\n  door 11 4 -> casa:4,5\n  chest 16 2 item=pozione\n  sign 8 6 event=anziano\nend",
        ),
    )
    .unwrap();
    p.game.party = vec!["eroe".into(), "lia".into()];
    let mut ed = Editor::new(p);
    ed.resize(1280, 800);

    // Mondo: villaggio scelto nell'albero.
    ed.set_tab(Tab::Mondo);
    let v = ed.proj.maps.iter().position(|m| m.id == "villaggio").unwrap();
    ed.set_side(v);
    shot(&ed, &dir, "1_mondo", 1280, 800);
    small(&mut ed, &dir, "1_mondo");

    // Mappa: qualche pennellata, poi un personaggio posato e aperto nel modulo.
    ed.set_tab(Tab::Mappa);
    ed.brush = b'~';
    let l = ed.layout();
    let (ox, oy, cs) = ed.origin(&l);
    for (x, y) in [(12, 9), (13, 9), (14, 9), (12, 10), (13, 10), (14, 10)] {
        ed.mouse(ox + x * cs + 2, oy + y * cs + 2, true);
    }
    ed.mouse(0, 0, false);
    ed.run(Op::Obj(0));
    ed.mouse(ox + 9 * cs + 2, oy + 8 * cs + 2, true);
    ed.mouse(ox + 9 * cs + 2, oy + 8 * cs + 2, false);
    ed.mx = ox + 4 * cs;
    ed.my = oy + 3 * cs;
    shot(&ed, &dir, "2_mappa", 1280, 800);
    small(&mut ed, &dir, "2_mappa");
    // Stessa scheda con lo strumento Matita, a 800×480.
    ed.run(Op::Tool(0));
    ed.resize(800, 480);
    ed.center();
    shot(&ed, &dir, "2_mappa_800x480", 800, 480);
    ed.resize(1280, 800);
    ed.center();

    // Database: nemici, il drago.
    ed.set_tab(Tab::Database);
    ed.run(Op::Sec(4));
    let d = ed.proj.enemies.iter().position(|e| e.id == "drago").unwrap();
    ed.set_side(d);
    ed.area = Area::Insp;
    ed.field = 1;
    shot(&ed, &dir, "3_database", 1280, 800);
    small(&mut ed, &dir, "3_database");

    // Bibbia: Lia.
    ed.set_tab(Tab::Bibbia);
    let a = ed.proj.actors.iter().position(|a| a.id == "lia").unwrap();
    ed.set_side(a);
    shot(&ed, &dir, "4_bibbia", 1280, 800);

    // Suoni (F10): la canzone "battaglia" nella griglia tracker, cursore sulla melodia.
    ed.key(EdKey::F(10));
    let n = ed.snd.as_ref().unwrap().entries(&ed.proj).iter().position(|e| e.id == "battaglia").unwrap();
    for _ in 0..n {
        ed.key(EdKey::Down);
    }
    for k in [EdKey::Tab, EdKey::Down, EdKey::Down, EdKey::Down, EdKey::Down] {
        ed.key(k);
    }
    shot(&ed, &dir, "4_suoni", 1280, 800);
    ed.key(EdKey::Tab);
    ed.key(EdKey::Home);
    ed.key(EdKey::Tab);
    shot(&ed, &dir, "4_suoni_effetto", 1280, 800);
    ed.key(EdKey::Esc);
    ed.listen = None;

    // Storia: il documento di lore, mentre si scrive.
    ed.set_tab(Tab::Storia);
    let f = ed.proj.docs.iter().position(|d| d.id == "faro").unwrap();
    ed.set_side(f);
    ed.area = Area::Main;
    for k in [EdKey::Down, EdKey::Down, EdKey::End] {
        ed.key(k);
    }
    shot(&ed, &dir, "5_storia", 1280, 800);

    // Eventi: l'evento dell'anziano con un comando sbagliato applicato.
    ed.set_tab(Tab::Eventi);
    ed.area = Area::Main;
    for _ in 0..9 {
        ed.key(EdKey::Down);
    }
    ed.key(EdKey::End);
    ed.key(EdKey::Enter);
    for c in "dai pozione".chars() {
        ed.key(EdKey::Char(c));
    }
    ed.key(EdKey::Ctrl('\n'));
    shot(&ed, &dir, "6_eventi", 1280, 800);
    small(&mut ed, &dir, "6_eventi");

    ed.set_tab(Tab::Preset);
    ed.chip = 1;
    shot(&ed, &dir, "7_preset", 1280, 800);

    ed.set_tab(Tab::Gioca);
    ed.issues = vec!["Mappa «grotta»: nessuna porta ci arriva".into(), "Evento «cartello» non esiste (cartello in villaggio 8,6)".into()];
    shot(&ed, &dir, "8_gioca", 1280, 800);
}

/// La stessa schermata a 800×480, sulla PSP (480×272) e sul telefono (390×844), e a 3840×2160 con
/// `SHOT_4K=1`. Sugli schermi stretti si vede un pannello alla volta: una immagine per pannello.
fn small(ed: &mut Editor, dir: &str, name: &str) {
    let sizes: &[(i32, i32)] = if std::env::var("SHOT_4K").is_ok() { &[(800, 480), (480, 272), (390, 844), (3840, 2160)] } else { &[(800, 480), (480, 272), (390, 844)] };
    let area = ed.area;
    for &(w, h) in sizes {
        ed.resize(w, h);
        if ui::layout(w, h, area).narrow {
            for (an, a) in [("elenco", Area::Side), ("pagina", Area::Main), ("proprieta", Area::Insp)] {
                ed.area = a;
                shot(ed, dir, &format!("{name}_{an}_{w}x{h}"), w, h);
            }
            ed.area = area;
        } else {
            shot(ed, dir, &format!("{name}_{w}x{h}"), w, h);
        }
    }
    ed.resize(1280, 800);
}

fn shot(ed: &Editor, dir: &str, name: &str, w: i32, h: i32) {
    let mut px = vec![0u32; (w * h) as usize];
    let t = std::time::Instant::now();
    ui::draw(&mut Px { px: &mut px, w, h }, ed, w, h);
    let ms = t.elapsed().as_millis();
    let path = format!("{dir}/editor_{name}.ppm");
    let mut f = std::io::BufWriter::new(std::fs::File::create(&path).unwrap());
    write!(f, "P6\n{w} {h}\n255\n").unwrap();
    for p in px {
        f.write_all(&[(p >> 16) as u8, (p >> 8) as u8, p as u8]).unwrap();
    }
    println!("{path} ({ms} ms)");
}
