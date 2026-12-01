//! Il gioco demo si carica e si riscrive identico.
use haiku_studio::format::{parse, write};

const FARO: &str = include_str!("../games/faro.hgame");

#[test]
fn faro_parses_and_roundtrips() {
    let p = parse(FARO).unwrap_or_else(|e| panic!("riga {}: {}", e.line, e.msg));
    assert_eq!(p.maps.len(), 11);
    assert_eq!(parse(&write(&p)).unwrap(), p);
}
