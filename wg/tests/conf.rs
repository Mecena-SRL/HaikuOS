use haiku_wg::conf::{chiave, parse};

const BUONA: &str = "# casa\r\n[Interface]\r\nPrivateKey = AgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgI=\r\nAddress = fd00::2/64, 10.9.0.2/24\r\nDNS = 10.9.0.1, casa.lan\r\nMTU = 1420\r\nPostUp = rm -rf /\r\n\r\n[peer]\r\npublickey=pOCSkrZRwni5dyxWn1+puxPZBrRqtoyd+dwrRAn4ogk=\r\nPresharedKey = CQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQk= # prova\r\nAllowedIPs = 10.9.0.0/24, 192.168.7.0/24, ::/0\r\nEndpoint = vpn.casa.it:51820\r\nPersistentKeepalive = 25\r\n";

#[test]
fn legge_un_file_vero() {
    let c = parse(BUONA).ok().unwrap();
    assert_eq!((c.private, c.psk, c.ip, c.dns, c.keepalive), ([2; 32], Some([9; 32]), [10, 9, 0, 2], Some([10, 9, 0, 1]), 25));
    assert_eq!(c.public, haiku_wg::public_key(&[1; 32]));
    assert_eq!((c.endpoint.0.as_str(), c.endpoint.1), ("vpn.casa.it", 51820));
    assert!(c.allows([192, 168, 7, 9]) && c.precisa([10, 9, 0, 1]) && !c.allows([192, 168, 8, 1]) && !c.intera());
    for (r, precisa) in [("0.0.0.0/0", false), ("0.0.0.0/1, 128.0.0.0/1", false), ("0.0.0.0/0, 10.0.0.0/8", true)] {
        let c = parse(&BUONA.replace("10.9.0.0/24, 192.168.7.0/24, ::/0", r)).ok().unwrap();
        assert!(c.intera() && c.allows([9, 9, 9, 9]) && !c.precisa([9, 9, 9, 9]));
        assert_eq!(c.precisa([10, 1, 2, 3]), precisa);
    }
}

#[test]
fn dice_cosa_non_va() {
    let e = |da: &str, a: &str| {
        assert!(BUONA.contains(da));
        parse(&BUONA.replace(da, a)).err().unwrap()
    };
    assert_eq!(parse("ciao").err(), Some("non è una configurazione WireGuard"));
    assert_eq!(e("AgICAgIC", "AgICAg"), "la chiave privata non è valida");
    assert_eq!(e(":51820", ""), "l'indirizzo del server non ha la porta");
    assert_eq!(e("vpn.casa.it", "[2001:db8::1]"), "il server ha solo un indirizzo IPv6: non ancora supportato");
    assert_eq!(e("10.9.0.0/24", "10.9.0.0/33"), "una rete in AllowedIPs non è valida");
    assert_eq!(e("10.9.0.0/24, 192.168.7.0/24, ", ""), "porta solo a reti IPv6: non ancora supportato");
    assert_eq!(e(", 10.9.0.2/24", ""), "manca l'indirizzo IPv4 (Address)");
    assert_eq!(parse(&format!("{BUONA}[Peer]\n")).err(), Some("ha più di un server: ne serve uno solo"));
    for s in ["", "=", "AgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgJ=", "àgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgI="] {
        assert_eq!(chiave(s), None, "{s}");
    }
}
