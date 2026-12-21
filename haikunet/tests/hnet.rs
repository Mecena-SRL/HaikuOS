use haiku_hnet::msg::{split, Assembler, Msg, Refused, MAX_CHUNK};
use haiku_hnet::peers::Peers;
use haiku_hnet::{pairing_code, public_of, Error, Handshake, PROLOGUE};

fn pair(pro_a: &[u8], pro_b: &[u8]) -> Result<(haiku_hnet::Transport, haiku_hnet::Transport, [u8; 32], [u8; 32]), Error> {
    let (sa, sb) = ([1u8; 32], [2u8; 32]);
    let mut a = Handshake::new(true, sa, [11u8; 32], pro_a);
    let mut b = Handshake::new(false, sb, [22u8; 32], pro_b);
    let m1 = a.write(b"")?;
    b.read(&m1)?;
    let m2 = b.write(b"ciao da B")?;
    assert_eq!(a.read(&m2)?, b"ciao da B");
    let m3 = a.write(b"ciao da A")?;
    assert_eq!(b.read(&m3)?, b"ciao da A");
    assert_eq!(a.remote_static(), Some(public_of(&sb)));
    assert_eq!(b.remote_static(), Some(public_of(&sa)));
    let (ta, ha) = a.split()?;
    let (tb, hb) = b.split()?;
    Ok((ta, tb, ha, hb))
}

#[test]
fn handshake_and_transport() {
    let (mut ta, mut tb, ha, hb) = pair(PROLOGUE, PROLOGUE).unwrap();
    assert_eq!(ha, hb);
    assert_eq!(pairing_code(&ha), pairing_code(&hb));
    let c = ta.encrypt(b"snapshot").unwrap();
    assert_eq!(tb.decrypt(&c).unwrap(), b"snapshot");
    let c = tb.encrypt(b"ricevuto").unwrap();
    assert_eq!(ta.decrypt(&c).unwrap(), b"ricevuto");
    // Un messaggio alterato o ripetuto non passa.
    let mut c = ta.encrypt(b"x").unwrap();
    let ok = c.clone();
    c[0] ^= 1;
    assert_eq!(tb.decrypt(&c), Err(Error::Auth));
    assert_eq!(tb.decrypt(&ok).unwrap(), b"x", "il contatore non avanza su un errore");
    assert_eq!(tb.decrypt(&ok), Err(Error::Auth), "ripetere lo stesso messaggio è rifiutato");
}

#[test]
fn different_protocol_versions_cannot_start() {
    assert!(pair(b"HaikuNet/1", b"HaikuNet/2").is_err());
}

#[test]
fn man_in_the_middle_sees_different_codes() {
    // M parla con A e con B separatamente: i due lati finiscono con riassunti diversi.
    let mut a = Handshake::new(true, [1; 32], [11; 32], PROLOGUE);
    let mut m1 = Handshake::new(false, [3; 32], [33; 32], PROLOGUE);
    let mut m2 = Handshake::new(true, [3; 32], [34; 32], PROLOGUE);
    let mut b = Handshake::new(false, [2; 32], [22; 32], PROLOGUE);
    let x = a.write(b"").unwrap();
    m1.read(&x).unwrap();
    let y = m2.write(b"").unwrap();
    b.read(&y).unwrap();
    let r = b.write(b"").unwrap();
    m2.read(&r).unwrap();
    let r = m1.write(b"").unwrap();
    a.read(&r).unwrap();
    let z = a.write(b"").unwrap();
    m1.read(&z).unwrap();
    let z = m2.write(b"").unwrap();
    b.read(&z).unwrap();
    let (_, ha) = a.split().unwrap();
    let (_, hb) = b.split().unwrap();
    assert_ne!(pairing_code(&ha), pairing_code(&hb));
}

#[test]
fn replication_roundtrip_and_refusals() {
    let stream: Vec<u8> = (0..100_000u32).map(|i| (i * 7) as u8).collect();
    let msgs = split("Foto", &stream);
    assert!(msgs.len() > 3 && matches!(msgs[0], Msg::Offer { .. }));
    let mut asm = Assembler::default();
    let mut got = None;
    for m in &msgs {
        // Passa per la codifica come sul filo.
        got = asm.push(Msg::decode(&m.encode()).unwrap()).unwrap();
    }
    assert_eq!(got, Some(("Foto".to_string(), stream.clone())));
    // Un pezzo cambiato: impronta diversa.
    let mut bad = msgs.clone();
    if let Msg::Chunk(d) = &mut bad[1] {
        d[0] ^= 1;
    }
    let mut asm = Assembler::default();
    let r: Vec<_> = bad.into_iter().map(|m| asm.push(m)).collect();
    assert_eq!(r.last().unwrap(), &Err(Refused::Corrupt));
    // Più byte del dichiarato; pezzo senza offerta; flusso gigante.
    let mut asm = Assembler::default();
    asm.push(Msg::Offer { name: "x".into(), len: 3 }).unwrap();
    assert_eq!(asm.push(Msg::Chunk(vec![0; 4])), Err(Refused::TooBig));
    assert_eq!(Assembler::default().push(Msg::Chunk(vec![1])), Err(Refused::Order));
    assert_eq!(Assembler::default().push(Msg::Offer { name: "x".into(), len: u64::MAX }), Err(Refused::TooBig));
    assert!(Msg::decode(&Msg::Chunk(vec![0; MAX_CHUNK + 1]).encode()).is_none());
}

#[test]
fn peers_are_saved_and_checked() {
    let mut p = Peers::default();
    assert!(p.add("Cantina", [5; 32]) && !p.add("Cantina", [6; 32]) && !p.add("Altro", [5; 32]) && !p.add("a:b", [7; 32]));
    let q = Peers::decode(&p.encode()).unwrap();
    assert_eq!(q.by_key(&[5; 32]).unwrap().name, "Cantina");
    assert!(q.by_key(&[9; 32]).is_none());
    assert!(Peers::decode("zz:xx\n").is_none());
}
