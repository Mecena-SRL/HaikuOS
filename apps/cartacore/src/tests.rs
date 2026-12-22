use super::*;
use alloc::vec;

const CB: u32 = K_CTRL | 'b' as u32;

fn carta(text: &str) -> Carta {
    let lines: Vec<String> = text.split('\n').map(String::from).collect();
    let n = lines.len();
    let mut c = Carta::new(lines, vec![0; n], Vec::new());
    c.give(0, &[2048; SLOTS]);
    c.give(1, &[2048; SLOTS]);
    c.key(K_SYS | 900 << 12 | 600);
    c.key(K_SYS | SYS_FONT | 512 << 12 | 20 << 6 | 13);
    c
}

fn keys(c: &mut Carta, s: &str) {
    for ch in s.chars() {
        c.key(if ch == '\n' { 13 } else { ch as u32 });
    }
}

#[test]
fn formato_nativo_coi_segni_e_file_vecchi() {
    let (l, t, r, _) = rich::decode("A\u{E001}Ciao\u{E000} mondo\n\u{52}vecchio");
    assert_eq!(l, ["Ciao mondo", "vecchio"]);
    assert_eq!(t, [1, 2]); // grassetto di riga (0x10) passato alle lettere
    assert_eq!(r[0], [1, 1, 1, 1, 0, 0, 0, 0, 0, 0]);
    assert_eq!(r[1], [1; 7]);
    assert_eq!(rich::encode(&l, &t, &r, &[]), "A\u{E001}Ciao\u{E000} mondo\nB\u{E001}vecchio");
    let (s, b) = rich::flat(&l, &r);
    assert_eq!(rich::unflat(&s, &b), (l, r));
}

#[test]
fn grassetto_su_quel_che_si_scrive_sulla_parola_e_annulla() {
    let mut c = carta("uno due");
    c.key(K_END);
    c.key(CB);
    keys(&mut c, " tre");
    assert_eq!(c.t.lines[0], "uno due tre");
    assert_eq!(c.t.side.runs[0], [0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1]);
    // Cursore dentro «uno»: Ctrl+B fa la parola intera.
    c.key(K_HOME);
    c.key(K_RIGHT);
    c.key(CB);
    assert_eq!(&c.t.side.runs[0][..4], [1, 1, 1, 0]);
    c.key(K_CTRL | 'z' as u32);
    assert_eq!(&c.t.side.runs[0][..4], [0, 0, 0, 0]);
    c.key(K_CTRL | 'y' as u32);
    assert_eq!(&c.t.side.runs[0][..4], [1, 1, 1, 0]);
}

#[test]
fn titoli_a_capo_elenchi_e_numeri() {
    let mut c = carta("Titolo");
    c.key(K_CTRL | '1' as u32);
    c.key(K_END);
    keys(&mut c, "\n- uno\ndue\n\n");
    assert_eq!(c.t.lines, ["Titolo", "• uno", "• due", ""]);
    assert_eq!(c.t.side.tags, [1, 0, 0, 0]);
    keys(&mut c, "a\nb");
    c.key(K_SHIFT | K_UP);
    c.key(K_F1 + 11); // F12: elenco numerato
    assert_eq!(&c.t.lines[3..], ["1. a", "2. b"]);
    c.key(K_DOWN);
    c.key(K_END);
    keys(&mut c, "\nc");
    assert_eq!(&c.t.lines[3..], ["1. a", "2. b", "3. c"]);
    c.key(K_UP);
    c.key(K_UP);
    c.key(K_END);
    keys(&mut c, "\nx");
    assert_eq!(&c.t.lines[3..], ["1. a", "2. x", "3. b", "4. c"]);
    // Annulla torna indietro in un passo, numeri compresi.
    c.key(K_CTRL | 'z' as u32);
    c.key(K_CTRL | 'z' as u32);
    assert_eq!(&c.t.lines[3..], ["1. a", "2. b", "3. c"]);
}

#[test]
fn sostituisci_tutti_e_incolla_tengono_gli_stili() {
    let mut c = carta("gatto e gatto\naltro");
    c.key(K_SHIFT | K_END);
    c.key(CB);
    c.key(K_HOME);
    c.key(K_CTRL | 'h' as u32);
    keys(&mut c, "gatto");
    c.key(9);
    keys(&mut c, "cane");
    c.key(K_CTRL | 13);
    assert_eq!(c.t.lines[0], "cane e cane");
    assert_eq!(c.t.side.runs[0], [1; 11]);
    c.key(27);
    // Copia di un titolo intero e incolla in fondo: il titolo resta titolo.
    c.key(K_CTRL | K_HOME);
    c.key(K_CTRL | '2' as u32);
    c.key(K_SHIFT | K_DOWN);
    c.key(K_SHIFT | K_HOME);
    c.key(K_CTRL | 'c' as u32);
    c.key(K_CTRL | K_END);
    c.key(K_CTRL | 'v' as u32);
    assert_eq!(c.t.lines, ["cane e cane", "altrocane e cane", ""]);
    assert_eq!(c.t.side.tags, [2, 0, 0]);
    assert_eq!(&c.t.side.runs[1][5..], [1; 11]);
}

#[test]
fn pagine_interruzioni_clic_e_disegno() {
    let mut c = carta(&"parola ".repeat(3000));
    assert!(c.paged());
    let s = c.status();
    assert!(s.starts_with("Pagina 1 di "), "{s}");
    assert!(!s.starts_with("Pagina 1 di 1 "), "{s}");
    let mut o = Vec::new();
    c.paint(&mut o);
    assert!(o.len() <= draw_cap(), "{}", o.len());
    // Clic nel testo: il cursore va lì; trascinare sceglie.
    let tx = c.text_x();
    c.key(K_CLICK | ((tx + 8 * 7 + 2) as u32) << 12 | 80);
    assert_eq!(c.t.cur.col % 7, 0);
    c.key(K_CLICK | K_SHIFT | ((tx + 8 * 21 + 2) as u32) << 12 | 80);
    assert_eq!(c.t.sel().map(|(a, b)| b.col - a.col), Some(14));
    // Interruzione di pagina: il paragrafo dopo va sulla pagina 2.
    let mut c = carta("primo\nsecondo");
    c.key(K_END);
    c.key(K_CTRL | 13);
    keys(&mut c, "dopo");
    assert_eq!(c.t.side.tags[1] & BREAK, PAGE);
    assert!(c.status().starts_with("Pagina 2 di 2"), "{}", c.status());
    c.key(K_HOME);
    c.key(8);
    assert!(c.status().starts_with("Pagina 1 di 1"));
    assert_eq!(c.t.lines.len(), 3);
}

#[test]
fn su_e_giu_tengono_la_colonna_e_lo_stretto_scorre() {
    let mut c = carta(&"abc ".repeat(400));
    c.key(K_RIGHT);
    c.key(K_RIGHT);
    c.key(K_DOWN);
    let p = c.t.cur;
    assert!(p.col > 2);
    c.key(K_UP);
    assert_eq!(c.t.cur.col, 2);
    // Stretto (telefono, PSP): niente pagine, il testo va a capo sulla vista.
    c.key(K_SYS | 460 << 12 | 250);
    assert!(!c.paged());
    assert!(c.status().ends_with("· Testo normale · 100%"), "{}", c.status());
}

fn draw_cap() -> usize {
    haiku_testo::draw::MAX_PAINT
}

#[test]
fn righe_che_bastano_a_se_stesse() {
    use crate::rich::{da_righe, decode, righe};
    let a = "A\u{E101}2B6FD8\u{E008}Blu\n@liscia\n@\u{E102}C03030\u{E010}rossa\u{E000} e \u{E008}blu";
    let b = "@\u{E101}C03030\u{E008}rossa\u{E000} e \u{E102}2B6FD8\u{E010}blu";
    let (ra, rb) = (righe(a), righe(b));
    assert_eq!(ra[2], rb[0], "stessi colori in un altro ordine: riga uguale");
    // Una riga dell'altro documento non porta via i colori.
    let u = da_righe(&[ra[1].clone(), rb[0].clone(), ra[0].clone()]);
    let (l, t, r, c) = decode(&u);
    assert_eq!((l.join("|").as_str(), t[2]), ("liscia|rossa e blu|Blu", 1));
    assert_eq!((c[(r[1][0] >> 3) as usize - 1], c[(r[2][0] >> 3) as usize - 1]), (0xC03030, 0x2B6FD8));
    assert_eq!(decode(&da_righe(&ra)), decode(a));
}
