//! Nomi ripiegati contro la risposta di Python (`scripts/fold.py`): tutti i caratteri delle tabelle e
//! 1500 miscugli a caso.
use kintsugi::fold::fold;

fn text(h: &str) -> String {
    String::from_utf8((0..h.len()).step_by(2).map(|i| u8::from_str_radix(&h[i..i + 2], 16).unwrap()).collect()).unwrap()
}

#[test]
fn matches_python() {
    let mut n = 0;
    for l in include_str!("fold.in").lines() {
        let (a, b) = l.split_once(' ').unwrap();
        let (a, b) = (text(a), text(b));
        assert_eq!(fold(&a), b, "{a:?}");
        assert_eq!(fold(&b), b, "ripiegare due volte non cambia niente: {a:?}");
        n += 1;
    }
    assert!(n > 1500);
}

#[test]
fn names_people_type() {
    for (a, b) in [("Città.TXT", "citta\u{300}.txt"), ("STRASSE", "Straße"), ("Σίσυφος", "ΣΊΣΥΦΟΣ"), ("README", "ReadMe"), ("Ça", "C\u{327}A")] {
        assert_eq!(fold(a), fold(b), "{a} {b}");
    }
    for (a, b) in [("e", "è"), ("a b", "ab"), ("ﬁ1", "f1"), ("ı", "i"), ("о", "o")] {
        assert_ne!(fold(a), fold(b), "{a} {b}");
    }
}

#[test]
fn repeated_names_get_a_number() {
    let mut v = ["nota.txt", "Nota.txt", "NOTA 2.txt", "nota.TXT", ".a", ".A", "x", "X"].map(String::from);
    kintsugi::fold::distinct(v.iter_mut());
    assert_eq!(v, ["nota.txt", "Nota 3.txt", "NOTA 2.txt", "nota 4.TXT", ".a", ".A 2", "x", "X 2"]);
}
