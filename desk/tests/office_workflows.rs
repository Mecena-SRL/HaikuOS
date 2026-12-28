use haiku_desk::{app::AppKind, fs::Kind, input::{Event, Key, Mods}, Desk};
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

/// Voce del ☰ della finestra davanti.
fn hamburger(d: &mut Desk, label: &str) {
    d.event(Event::ModsDown(Mods { alt: true, ..Mods::NONE })); d.event(Event::ModsUp(Mods::NONE)); // Alt da solo = ☰ (tutti i comandi)
    let r = d.menu_view().into_iter().find(|r| r.1 == label).unwrap_or_else(|| panic!("Manca nel ☰: {label}")).0;
    d.click(r.cx(), r.cy());
}

/// A1 di un xlsx.
fn cella(b: &[u8]) -> Vec<u8> {
    let mut s = Sheet::<64, 26>::new();
    s.read_xlsx(b, &mut vec![0; 256 * 1024], &mut vec![0; 64 * 1024]).unwrap();
    s.get(0, 0).to_vec()
}

#[test]
fn griglia_apre_csv_e_roundtrip_xlsx_con_formula() {
    let mut d = Desk::new(1080, 800, 256);
    let ctrl = Mods { ctrl: true, ..Mods::NONE };
    let csv = d.fs.add(d.fs.docs, "Budget.csv", Kind::Text("12\n".into()), 3, 0);
    d.open_file(csv);
    assert_eq!(d.active_app(), Some(AppKind::Griglia));
    d.key(Key::Enter, Mods::NONE);
    type_into(&mut d, "=A1/3");
    d.key(Key::Enter, Mods::NONE);
    // Il proprio CSV nei Documenti si salva al suo posto (Ctrl+S sigilla la versione).
    d.key(Key::Char('s'), ctrl);
    assert_eq!(package(&d, "Budget.csv").1, b"12\n=A1/3\n");
    hamburger(&mut d, "Esporta come Excel (.xlsx)");
    let (xlsx, data) = package(&d, "Budget.xlsx");

    let mut s = Sheet::<64, 26>::new();
    s.read_xlsx(&data, &mut vec![0; 256 * 1024], &mut vec![0; 64 * 1024]).unwrap();
    assert_eq!(s.get(0, 0), b"12");
    assert_eq!(s.get(1, 0), b"=A1/3");
    assert_eq!(s.value(1, 0), Some(4.0));
    // L'xlsx di Griglia si salva al suo posto; quello d'altri resta com'era, e il lavoro va in un foglio accanto.
    let mut altri = data.clone();
    let n = altri.len();
    altri.splice(n - 2.., [2, 0, b'E', b'x']);
    let altri_id = d.fs.add(d.fs.docs, "Excel.xlsx", Kind::Office(altri.clone()), 3, 0);
    d.open_file(xlsx);
    assert_eq!(d.active_app(), Some(AppKind::Griglia));
    type_into(&mut d, "18");
    d.key(Key::Enter, Mods::NONE);
    d.key(Key::Char('s'), ctrl);
    assert_eq!(cella(&package(&d, "Budget.xlsx").1), b"18");
    assert_eq!(package(&d, "Budget.csv").1, b"12\n=A1/3\n");
    d.open_file(altri_id);
    type_into(&mut d, "20");
    d.key(Key::Enter, Mods::NONE);
    d.key(Key::Char('s'), ctrl);
    assert_eq!(cella(&package(&d, "Excel 2.xlsx").1), b"20");
    assert_eq!(package(&d, "Excel.xlsx").1, altri);
}

#[test]
fn scena_salva_riapre_due_diapositive_e_presenta_senza_modificare() {
    let mut d = Desk::new(1080, 800, 256);
    d.open(AppKind::Scena, None);
    type_into(&mut d, "Napoli");
    d.key(Key::Enter, Mods::NONE);
    type_into(&mut d, "Una storia in 16 mm");
    d.key(Key::Enter, Mods { ctrl: true, ..Mods::NONE });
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

/// Titolo e testo di ogni diapositiva salvata.
fn slides_of(d: &Desk, name: &str) -> Vec<String> {
    let bytes = package(d, name).1;
    let (mut scratch, mut text, mut ends) = (vec![0; 256 * 1024], vec![0; 32 * 1024], [0; 40]);
    let n = slides::read_pptx_slides(&bytes, &mut scratch, &mut text, &mut ends).unwrap();
    (0..n).map(|i| String::from_utf8(text[if i == 0 { 0 } else { ends[i - 1] }..ends[i]].to_vec()).unwrap()).collect()
}

#[test]
fn scena_come_impress_sposta_annulla_presenta_ed_esporta() {
    let mut d = Desk::new(1080, 800, 256);
    let ctrl = Mods { ctrl: true, ..Mods::NONE };
    let id = d.open(AppKind::Scena, None);
    let f = d.frame_of(id).unwrap();
    type_into(&mut d, "Napoli");
    d.key(Key::Enter, Mods::NONE);
    type_into(&mut d, "Il mare");
    d.key(Key::Enter, Mods::NONE);
    type_into(&mut d, "Il porto");
    for t in ["Due", "Tre"] {
        d.key(Key::Char('m'), ctrl);
        type_into(&mut d, t);
    }
    // Esc lascia il testo; Ctrl+Maiusc+↑ sposta la diapositiva, come in Impress. Si salva da solo.
    d.key(Key::Esc, Mods::NONE);
    d.key(Key::Up, Mods { shift: true, ..ctrl });
    d.settle();
    let name = "Senza titolo.pptx";
    assert_eq!(slides_of(&d, name), ["Napoli\nIl mare\nIl porto", "Tre", "Due"]);
    d.key(Key::Delete, Mods::NONE);
    d.settle();
    assert_eq!(slides_of(&d, name), ["Napoli\nIl mare\nIl porto", "Due"]);
    d.key(Key::Char('z'), ctrl);
    d.settle();
    assert_eq!(slides_of(&d, name), ["Napoli\nIl mare\nIl porto", "Tre", "Due"], "Ctrl+Z la rimette al suo posto");
    let bytes = package(&d, name).1;

    // Presentazione: tutto lo schermo senza intestazione; 3 e Invio saltano alla terza, B fa il nero.
    d.key(Key::F(5), Mods::NONE);
    d.settle();
    assert_eq!(d.frame_of(id).map(|r| (r.w, r.h)), Some((1080, 800)));
    let (mut a, mut b) = (vec![0u32; 1080 * 800], vec![0u32; 1080 * 800]);
    d.key(Key::Right, Mods::NONE);
    d.key(Key::Right, Mods::NONE);
    d.frame(&mut a, 1080);
    d.key(Key::Home, Mods::NONE);
    type_into(&mut d, "3");
    d.key(Key::Enter, Mods::NONE);
    d.invalidate(); // un altro buffer
    d.frame(&mut b, 1080);
    assert!(a == b, "3 e Invio portano alla terza");
    assert_eq!(a[540], 0xFF000000, "sopra la diapositiva il nero, non la barra del titolo");
    d.key(Key::Char('b'), Mods::NONE);
    d.frame(&mut b, 1080);
    assert!(b.iter().all(|&p| p == 0xFF000000), "B: tutto nero, anche la freccia sparisce coi tasti");
    d.key(Key::Esc, Mods::NONE);
    d.settle();
    assert_eq!(d.frame_of(id), Some(f), "Esc torna alla finestra");
    assert_eq!(package(&d, name).1, bytes, "presentare non cambia il file");

    // Esporta come PDF: una pagina per diapositiva, il pptx resta.
    hamburger(&mut d, "Esporta come PDF");
    d.frame(&mut a, 1080); // le pagine si disegnano al giro dopo il menu
    let pdf = package(&d, "Senza titolo.pdf").1;
    assert!(pdf.starts_with(b"%PDF") && pdf.windows(9).any(|w| w == b"/Count 3 "));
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
