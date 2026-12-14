//! Prova sull'host: risponde a una stretta di mano HaikuNet su un socket (per provarla contro
//! un'altra implementazione di Noise):  cargo run --example hnetd -- 7777
//! Messaggi con lunghezza su 2 byte. Dopo la stretta rimanda ogni messaggio in maiuscolo.
use haiku_hnet::{pairing_code, Handshake, PROLOGUE};
use std::io::{Read, Write};
use std::net::TcpListener;

fn read_msg(s: &mut impl Read) -> std::io::Result<Vec<u8>> {
    let mut l = [0u8; 2];
    s.read_exact(&mut l)?;
    let mut b = vec![0u8; u16::from_be_bytes(l) as usize];
    s.read_exact(&mut b)?;
    Ok(b)
}

fn write_msg(s: &mut impl Write, b: &[u8]) -> std::io::Result<()> {
    s.write_all(&(b.len() as u16).to_be_bytes())?;
    s.write_all(b)
}

fn main() {
    let port = std::env::args().nth(1).unwrap_or("7777".into());
    let l = TcpListener::bind(format!("127.0.0.1:{port}")).unwrap();
    eprintln!("in ascolto su {port}");
    let (mut s, _) = l.accept().unwrap();
    let mut h = Handshake::new(false, [2u8; 32], [22u8; 32], PROLOGUE);
    let p1 = h.read(&read_msg(&mut s).unwrap()).unwrap();
    write_msg(&mut s, &h.write(b"dal NAS B").unwrap()).unwrap();
    let p3 = h.read(&read_msg(&mut s).unwrap()).unwrap();
    eprintln!("payload: {:?} {:?}", String::from_utf8_lossy(&p1), String::from_utf8_lossy(&p3));
    let peer = h.remote_static().unwrap();
    let (mut t, hash) = h.split().unwrap();
    println!("PEER {}", peer.iter().map(|b| format!("{b:02x}")).collect::<String>());
    println!("CODE {:06}", pairing_code(&hash));
    while let Ok(m) = read_msg(&mut s) {
        let pt = t.decrypt(&m).unwrap();
        let up = pt.to_ascii_uppercase();
        write_msg(&mut s, &t.encrypt(&up).unwrap()).unwrap();
    }
}
