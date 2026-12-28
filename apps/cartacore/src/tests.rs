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
    let (l, q) = rich::decode("A\u{E001}Ciao\u{E000} mondo\n\u{52}vecchio");
    assert_eq!(l, ["Ciao mondo", "vecchio"]);
    let (t, r) = (&q.tags, &q.runs);
    assert_eq!(*t, [1, 2]); // grassetto di riga (0x10) passato alle lettere
    assert_eq!(r[0], [1, 1, 1, 1, 0, 0, 0, 0, 0, 0]);
    assert_eq!(r[1], [1; 7]);
    assert_eq!(rich::encode(&l, &q), "A\u{E001}Ciao\u{E000} mondo\nB\u{E001}vecchio");
    let (s, b) = rich::flat(&l, r);
    assert_eq!(rich::unflat(&s, &b), (l, r.clone()));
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
    let (l, q) = decode(&u);
    let (t, r, c) = (q.tags, q.runs, q.colori);
    assert_eq!((l.join("|").as_str(), t[2]), ("liscia|rossa e blu|Blu", 1));
    assert_eq!((c[(r[1][0] >> 3) as usize - 1], c[(r[2][0] >> 3) as usize - 1]), (0xC03030, 0x2B6FD8));
    assert_eq!(decode(&da_righe(&ra)), decode(a));
}

/// Un clic sulla colonna `col` della riga `row`, a metà della lettera.
fn tocca(c: &mut Carta, row: usize, col: usize) {
    c.paint(&mut Vec::new());
    let vi = c.lay[c.vis_of(at(row, col))];
    let (v, x) = (c.view(), c.text_x() + (c.x_in(&vi, col) + c.x_in(&vi, col + 1)) / 2);
    c.key(K_CLICK | (x as u32) << 12 | (v[1] + vi.y - c.scroll + vi.h / 2) as u32);
    c.anima(1000, 200);
    c.paint(&mut Vec::new());
}

/// Un comando della nota, dove si vede.
fn premi(c: &mut Carta, id: u16) {
    c.paint(&mut Vec::new());
    let r = c.btns.iter().rev().find(|b| b.1 == id).unwrap_or_else(|| panic!("{id} non si vede: {:?}", c.btns)).0;
    c.key(K_CLICK | ((r[0] + r[2] / 2) as u32) << 12 | (r[1] + r[3] / 2) as u32);
    c.anima(1000, 200);
    c.paint(&mut Vec::new());
}

#[test]
fn commenti_a_margine() {
    use note::{Voce, COMMENTA};
    let mut c = carta("Dai materiali girati in casa\nnasce tutto.");
    (c.chi, c.ora) = ("Anna".into(), 100);
    c.t.anchor = Some(at(0, 4));
    c.t.cur = at(0, 20);
    c.key(K_CTRL | K_ALT | 'm' as u32);
    c.paint(&mut Vec::new());
    assert!(c.scrive_nota() && c.t.side.runs[0][4] == 0, "finché non si manda, il testo è com'era");
    keys(&mut c, "Manca l'anno");
    c.key(K_SHIFT | 13);
    keys(&mut c, "dei rulli.\n");
    let nota = |c: &Carta, col: usize| rich::nota(c.t.side.runs[0][col]);
    assert_eq!((nota(&c, 3), nota(&c, 4), nota(&c, 19), nota(&c, 20)), (0, 1, 1, 0));
    let prima = Voce { chi: "Anna".into(), quando: 100, testo: "Manca l'anno\ndei rulli.".into() };
    assert_eq!(c.t.side.note, [vec![prima.clone()]]);
    assert_eq!(c.t.lines[0], "Dai materiali girati in casa", "i tasti erano della nota");
    // Un tocco la chiude, un altro la riapre, uno altrove la chiude.
    tocca(&mut c, 0, 8);
    assert!(c.aperta.is_none());
    tocca(&mut c, 0, 8);
    assert!(c.aperta.is_some());
    let sotto = c.lay[0];
    c.key(K_CLICK | (c.text_x() as u32 + 90) << 12 | (c.view()[1] + sotto.y + sotto.h * 9) as u32);
    assert!(c.anima(0, 0) && c.aperta.is_none(), "sotto la riga non è la parola");
    tocca(&mut c, 0, 8);
    // La risposta di un altro, poi il documento salvato e riaperto.
    (c.chi, c.ora) = ("Ivan".into(), 160);
    premi(&mut c, 57);
    keys(&mut c, "Sì, 1961.");
    premi(&mut c, 57);
    let s = c.hdoc();
    let d = Carta::from_hdoc(&s);
    assert_eq!(d.t.side.note, [vec![prima, Voce { chi: "Ivan".into(), quando: 160, testo: "Sì, 1961.".into() }]]);
    assert_eq!((d.t.side.runs == c.t.side.runs, d.t.lines == c.t.lines, d.hdoc() == s), (true, true, true));
    assert_eq!(rich::decode(&rich::da_righe(&rich::righe(&s))).1.note, d.t.side.note);
    // In mezzo si scrive dentro il commento, in fondo fuori; senza formato il commento resta.
    c.t.go(at(0, 8), false);
    keys(&mut c, "x");
    c.t.go(at(0, 21), false);
    keys(&mut c, "y");
    assert_eq!((nota(&c, 8), nota(&c, 20), nota(&c, 21), nota(&c, 22)), (1, 1, 0, 0));
    c.act(6);
    c.act(53);
    assert_eq!(c.commenti(), [(1, at(0, 4))]);
    // Spostate le parole il commento le segue; copiate no.
    c.t.anchor = Some(at(0, 4));
    c.t.cur = at(0, 21);
    c.act(3);
    c.paint(&mut Vec::new());
    assert!(c.commenti().is_empty() && c.aperta.is_none());
    c.t.go(at(1, 0), false);
    c.act(5);
    c.act(5);
    assert_eq!((c.commenti(), c.dove(1)), (vec![(1, at(1, 0))], Some((at(1, 0), at(1, 17)))));
    // Risolto sparisce, e Annulla lo rimette.
    tocca(&mut c, 1, 3);
    premi(&mut c, 58);
    assert!(c.aperta.is_none() && c.commenti().is_empty());
    c.act(1);
    assert_eq!(c.commenti().len(), 1);
    // Dove un commento c'è già si risponde; vuoto non lascia niente.
    c.t.go(at(1, 3), false);
    c.act(COMMENTA);
    c.key(27);
    c.anima(1000, 200);
    assert_eq!(c.t.side.note[0].len(), 2);
    c.t.go(at(0, 1), false);
    c.act(COMMENTA);
    c.key(27);
    c.anima(1000, 200);
    assert!(c.aperta.is_none() && c.commenti().len() == 1);
    // Dalla barra laterale si va alla parola, e la nota è già fuori.
    c.key(K_MENU | 994);
    c.paint(&mut Vec::new());
    c.key(K_CLICK | 60 << 12 | 110);
    assert_eq!((c.t.cur, c.aperta.is_some()), (at(1, 0), true));
}

/// Le due metà di un foglio diviso dicono i colori e i commenti con numeri loro: si riprende quel che è cambiato e
/// basta, e si annulla.
#[test]
fn riprende_stili_e_commenti() {
    let mut a = Carta::from_hdoc("@uno\n@due\n@tre");
    let mut b = Carta::from_hdoc(&a.hdoc());
    let rosso = a.t.side.colore(Some(0xC00000));
    b.t.side.colore(Some(0x0000C0));
    a.t.side.note.push(alloc::vec![note::Voce { chi: "Ada".into(), quando: 7, testo: "qui".into() }]);
    a.t.side.runs[1] = alloc::vec![rosso | 1 << 8; 3];
    b.t.cur = at(2, 3);
    let prima = b.hdoc();
    b.riprendi(Carta::from_hdoc(&a.hdoc()));
    assert_eq!((rich::righe(&b.hdoc()), b.t.cur, b.commenti().len()), (rich::righe(&a.hdoc()), at(2, 3), 1));
    assert_eq!(b.t.side.tinta(b.t.side.runs[1][0]), Some(0xC00000));
    let v = b.t.ver;
    b.riprendi(Carta::from_hdoc(&a.hdoc()));
    assert_eq!(b.t.ver, v, "uguale: niente da annullare in più");
    b.key(K_CTRL | 'z' as u32);
    assert_eq!(b.hdoc(), prima);
}

#[test]
fn due_clic_la_parola_tre_il_paragrafo() {
    let mut c = carta("uno due, tre");
    c.t.go(at(0, 5), false);
    assert!(c.scegli(false));
    assert_eq!(c.t.sel(), Some((at(0, 4), at(0, 7))));
    assert!(c.scegli(true));
    assert_eq!(c.t.sel(), Some((at(0, 0), at(0, 12))));
}

#[test]
fn il_pdf_ha_le_pagine_e_il_testo_dello_schermo() {
    let mut c = carta("Perché (no)\nseconda");
    c.pages = Some(false);
    let p = c.pdf(&[b"ttf", b"ttf", b"ttf"]);
    let t = |s: &[u8]| p.windows(s.len()).any(|w| w == s);
    assert!(t(b"%PDF-1.4") && t(b"/Count 1 ") && t(b"(Perch\xE9 \\(no\\)) Tj") && t(b"%%EOF"));
    assert_eq!(c.pages, Some(false));
}

#[test]
fn immagine_nel_testo_si_salva_si_impagina_e_va_nel_pdf() {
    let mut c = carta("prima");
    c.key(K_END);
    let i = figure::Immagine { jpg: vec![0xFF, 0xD8, 1, 2, 3], w: 200, h: 100, largo: 0, grafico: None };
    assert!(c.inserisci_figura(i.clone()));
    assert_eq!(c.t.lines, ["prima", "\u{F000}", ""]);
    let d = Carta::from_hdoc(&c.hdoc());
    assert_eq!((&d.t.lines, &d.t.side.figure), (&c.t.lines, &vec![i]));
    let mut o = Vec::new();
    c.paint(&mut o);
    assert_eq!((c.figure.len(), c.figure[0].2[2], c.figure[0].2[3]), (1, 200, 100));
    let p = c.pdf(&[b"t", b"t", b"t"]);
    assert!(p.windows(8).any(|w| w == b"/Im0 Do "));
    c.allarga(0, 100);
    c.paint(&mut o);
    assert_eq!(c.figure[0].2[3], 50);
    assert_eq!(rich::da_righe(&rich::righe(&c.hdoc())), c.hdoc());
}

#[test]
fn una_tabella_si_scrive_cella_per_cella() {
    let mut c = carta("");
    c.key(K_MENU | 58);
    for ch in "uno\tdue\ttre\tquattro".chars() {
        c.key(ch as u32);
    }
    assert_eq!(c.t.lines[0], "\u{F100}uno\u{F100}due\u{F100}tre");
    assert_eq!(c.t.lines[1], "\u{F100}quattro\u{F100}\u{F100}");
    // A inizio cella il segno resta; su e giù stanno nella colonna.
    c.key(9);
    c.key(8);
    assert_eq!(c.t.lines[1].matches('\u{F100}').count(), 3);
    c.key(K_UP);
    c.key('x' as u32);
    assert!(c.t.lines[0].ends_with("\u{F100}duex") || c.t.lines[0].contains("\u{F100}xdue") || c.t.lines[0].contains('x'), "{:?}", c.t.lines);
    c.key(K_MENU | 92);
    assert!(c.t.lines.iter().take(3).all(|l| l.matches('\u{F100}').count() == 4), "{:?}", c.t.lines);
    c.key(K_MENU | 91);
    assert_eq!(c.t.lines.iter().filter(|l| l.starts_with('\u{F100}')).count(), 2);
}

#[test]
fn barrato_grandezza_interlinea_e_margini_si_salvano() {
    let mut c = carta("grande barrato\nsotto");
    c.paint(&mut Vec::new());
    let h = c.lay[0].h;
    for id in [100, 101, 106, 112] {
        c.key(K_MENU | 6);
        c.key(K_MENU | id);
    }
    c.paint(&mut Vec::new());
    assert!(c.lay[0].h > h * 3 / 2, "{} {h}", c.lay[0].h);
    c.key(K_MENU | 120);
    keys(&mut c, "Testata");
    c.key(13);
    c.key(K_MENU | 122);
    let d = Carta::from_hdoc(&c.hdoc());
    assert_eq!(d.t.side.runs, c.t.side.runs);
    assert_eq!((d.t.side.testa.as_str(), d.t.side.numeri, d.t.lines.clone()), ("Testata", true, c.t.lines.clone()));
    let k = d.t.side.runs[0][0];
    assert_eq!((k & rich::RUN_S != 0, (k & rich::RUN_F) >> 17, (k & rich::RUN_G) >> 19, (k & rich::RUN_L) >> 23), (true, 2, 6, 2));
    let p = c.pdf(&[b"t", b"t", b"t"]);
    assert!(p.windows(9).any(|w| w == b"(Testata)"));
}

#[test]
fn elenchi_a_livelli() {
    let mut c = carta("1. uno\n2. due\n3. tre");
    c.key(K_DOWN);
    c.key(K_END);
    c.key(9);
    assert_eq!(c.t.lines, ["1. uno", "    1. due", "2. tre"]);
    c.key(13);
    assert_eq!(c.t.lines[2], "    2. ");
    c.key(K_SHIFT | 9);
    assert_eq!(c.t.lines[2..], ["2. ", "3. tre"]);
}

#[test]
fn collegamenti_note_e_sommario() {
    let mut c = carta("Capitolo\nguarda qui\n");
    c.paint(&mut Vec::new());
    c.key(K_MENU | 41);
    c.key(K_DOWN);
    c.key(K_CTRL | 'k' as u32);
    keys(&mut c, "haiku.org\n");
    assert_eq!(c.t.side.link, ["haiku.org"]);
    c.key(K_END);
    c.key(K_MENU | 153);
    keys(&mut c, "Una nota\n");
    assert_eq!(c.t.side.piedini, ["Una nota"]);
    c.key(K_DOWN);
    c.key(K_MENU | 154);
    c.paint(&mut Vec::new());
    assert_eq!(c.piedi.len(), 1);
    assert!(c.lay.iter().any(|v| v.voce == 1));
    let d = Carta::from_hdoc(&c.hdoc());
    assert_eq!((&d.t.lines, &d.t.side.runs, &d.t.side.link, &d.t.side.piedini), (&c.t.lines, &c.t.side.runs, &c.t.side.link, &c.t.side.piedini));
    let p = c.pdf(&[b"t", b"t", b"t"]);
    let ha = |s: &[u8]| p.windows(s.len()).any(|w| w == s);
    assert!(ha(b"(1. Una nota)") && ha(b"(Capitolo)"));
}

#[test]
fn ctrl_k_dopo_un_indirizzo_lo_collega() {
    let mut c = carta("vedi haiku.org.");
    c.paint(&mut Vec::new());
    c.key(K_END);
    c.key(K_LEFT);
    c.key(K_CTRL | 'k' as u32);
    keys(&mut c, "\n");
    assert_eq!((c.t.lines[0].as_str(), c.t.side.link.as_slice()), ("vedi haiku.org.", &["haiku.org".to_string()][..]));
    assert_eq!(c.t.side.runs[0].iter().filter(|&&k| k & RUN_K != 0).count(), 9);
}

#[test]
fn carattere_installato_va_e_torna() {
    let mut c = carta("ciao mondo");
    c.installati(["Segni"].into_iter());
    c.key(K_HOME);
    c.key(K_SHIFT | K_END);
    c.act_carattere(180);
    // Le larghezze mancanti sono anche quelle del carattere scelto.
    for i in 0..3 {
        c.give(i, &[1000; 1]);
    }
    assert_eq!(c.need(), Some(3));
    c.give(3, &[1000; 1]);
    assert_eq!(c.need(), None);
    let h = c.hdoc();
    let d = crate::Carta::from_hdoc(&h);
    assert_eq!(d.t.side.caratteri, ["Segni"]);
    assert_eq!((d.t.side.tipo_di(d.t.side.runs[0][0]), d.hdoc()), (Some("Segni"), h));
}
