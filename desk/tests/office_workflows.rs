use haiku_desk::{app::AppKind, fs::Kind, input::{Key, Mods}, Desk};
use haiku_office::{sheet::Sheet, slides};

fn type_into(d: &mut Desk, text: &str) {
    for ch in text.chars() { d.key(Key::Char(ch), Mods::NONE); }
}

fn save(d: &mut Desk) { d.key(Key::Char('s'), Mods::CMD); }

fn package(d: &Desk, name: &str) -> (usize, Vec<u8>) {
    let id = d.fs.lookup(d.fs.docs, name).unwrap_or_else(|| panic!("Manca il file: {name}"));
    let Kind::Office(b) = &d.fs.node(id).kind else { panic!("Non è un file Office: {name}") };
    (id, b.clone())
}

#[test]
fn griglia_apre_csv_e_roundtrip_xlsx_con_formula() {
    let mut d = Desk::new(1080, 800, 256);
    let csv = d.fs.add(d.fs.docs, "Budget.CSV", Kind::Text("12\n".into()), 3, 0);
    d.open_file(csv);
    assert_eq!(d.active_app(), Some(AppKind::Griglia));
    d.key(Key::Enter, Mods::NONE);
    type_into(&mut d, "=A1/3");
    save(&mut d);
    let (xlsx, data) = package(&d, "Budget.xlsx");

    let mut s = Sheet::<64, 26>::new();
    s.read_xlsx(&data, &mut vec![0; 256 * 1024], &mut vec![0; 64 * 1024]).unwrap();
    assert_eq!(s.get(0, 0), b"12");
    assert_eq!(s.get(1, 0), b"=A1/3");
    assert_eq!(s.value(1, 0), Some(4.0));
    d.open_file(xlsx);
    assert_eq!(d.active_app(), Some(AppKind::Griglia));

    type_into(&mut d, "18");
    save(&mut d);
    let copy_id = d.fs.children(d.fs.docs).into_iter().find(|&id| {
        id != xlsx && matches!(d.fs.node(id).kind, Kind::Office(_))
            && d.fs.node(id).name.ends_with(".xlsx")
    }).unwrap();
    let Kind::Office(copy) = &d.fs.node(copy_id).kind else { panic!() };
    s.read_xlsx(copy, &mut vec![0; 256 * 1024], &mut vec![0; 64 * 1024]).unwrap();
    assert_eq!(s.value(1, 0), Some(6.0));
    assert_eq!(package(&d, "Budget.xlsx").1, data);
    assert_eq!(d.fs.node(csv).kind, Kind::Text("12\n".into()));
}

#[test]
fn scena_salva_riapre_due_diapositive_e_presenta_senza_modificare() {
    let mut d = Desk::new(1080, 800, 256);
    d.open(AppKind::Scena, None);
    type_into(&mut d, "Napoli");
    d.key(Key::Enter, Mods::NONE);
    type_into(&mut d, "Una storia in 16 mm");
    d.key(Key::Enter, Mods::CMD);
    type_into(&mut d, "L’archivio");
    save(&mut d);
    let (pptx, bytes) = package(&d, "Senza titolo.pptx");

    let mut scratch = vec![0; 256 * 1024];
    let mut text = vec![0; 32 * 1024];
    let mut ends = [0; 8];
    let n = slides::read_pptx_slides(&bytes, &mut scratch, &mut text, &mut ends).unwrap();
    assert_eq!(n, 2);
    assert_eq!(&text[..ends[0]], b"Napoli\nUna storia in 16 mm");
    assert_eq!(&text[ends[0]..ends[1]], "L’archivio".as_bytes());

    d.open_file(pptx);
    assert_eq!(d.active_app(), Some(AppKind::Scena));
    d.settle();
    let mut before = vec![0u32; 1080 * 800];
    d.frame(&mut before, 1080);
    d.key(Key::F(5), Mods::NONE);
    d.key(Key::Right, Mods::NONE);
    let mut presented = vec![0u32; 1080 * 800];
    d.frame(&mut presented, 1080);
    assert_ne!(before, presented);
    d.key(Key::Esc, Mods::NONE);
    assert_eq!(package(&d, "Senza titolo.pptx").1, bytes);
}

#[test]
fn le_associazioni_di_carta_e_gli_indici_precedenti_restano_stabili() {
    use haiku_desk::app::app_for_file;
    assert_eq!(AppKind::from_index(12), AppKind::Documents);
    assert_eq!(AppKind::from_index(19), AppKind::Server);
    assert_eq!(AppKind::from_index(20), AppKind::Griglia);
    assert_eq!(AppKind::from_index(21), AppKind::Scena);
    assert_eq!(app_for_file(&Kind::Office(vec![]), "n.docx"), AppKind::Documents);
    assert_eq!(app_for_file(&Kind::Office(vec![]), "n.PPTX"), AppKind::Scena);
    assert_eq!(app_for_file(&Kind::Office(vec![]), "n.XLSX"), AppKind::Griglia);
}
