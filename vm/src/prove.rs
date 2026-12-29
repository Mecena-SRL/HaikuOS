use super::*;

struct Finta {
    ora: u64,
    uscita: Vec<u8>,
}

impl Casa for Finta {
    fn ora_us(&mut self) -> u64 {
        self.ora
    }
    fn scrive(&mut self, b: u8) {
        self.uscita.push(b);
    }
    fn cpuid(&mut self, _: u32, _: u32) -> [u32; 4] {
        [u32::MAX; 4]
    }
}

fn io(m: &mut Macchina, f: &mut Finta, porta: u16, entra: bool, v: u8) -> u8 {
    let mut s = Stato { uscita: U_IO, info: u64::from(porta) | 1 << 16 | u64::from(entra) << 24, lunga: 1, ..Stato::default() };
    s.r[RAX] = v.into();
    let mut disco: &[u8] = &[];
    m.esce(&mut s, f, &mut [], &mut disco);
    s.r[RAX] as u8
}

#[test]
fn orologio_e_seriale_interrompono() {
    let (mut m, mut f) = (Macchina::new(), Finta { ora: 0, uscita: Vec::new() });
    // Il PIC come lo mette Linux, poi il contatore 0 a 100 Hz.
    for (p, v) in [(0x20, 0x11), (0x21, 0x30), (0x21, 4), (0x21, 1), (0x21, 0xEE), (0x43, 0x34), (0x40, 0x9C), (0x40, 0x2E)] {
        io(&mut m, &mut f, p, false, v);
    }
    let mut s = Stato { accetta: 1, ..Stato::default() };
    f.ora = 9_000;
    m.prepara(&mut s, &mut f);
    assert_eq!(s.inietta, 0);
    f.ora = 10_100;
    s.accetta = 0;
    m.prepara(&mut s, &mut f);
    assert_eq!((s.inietta, s.vuole), (0, 1));
    s.accetta = 1;
    m.prepara(&mut s, &mut f);
    assert_eq!(s.inietta, 1 << 31 | 0x30);
    io(&mut m, &mut f, 0x20, false, 0x20);
    // La seriale: un byte esce, uno entra e fa l'interruzione 4.
    io(&mut m, &mut f, 0x3F8, false, b'a');
    assert_eq!(f.uscita, b"a");
    io(&mut m, &mut f, 0x3F9, false, 1);
    m.d.digita(b'z');
    s.accetta = 1;
    m.prepara(&mut s, &mut f);
    assert_eq!(s.inietta, 1 << 31 | 0x34);
    assert_eq!(io(&mut m, &mut f, 0x3F8, true, 0), b'z');
}

#[test]
fn la_tastiera_risponde_e_interrompe() {
    let (mut m, mut f) = (Macchina::new(), Finta { ora: 0, uscita: Vec::new() });
    for (p, v) in [(0x20, 0x11), (0x21, 0x30), (0x21, 4), (0x21, 1), (0x21, 0), (0x64, 0x60), (0x60, 0x47)] {
        io(&mut m, &mut f, p, false, v);
    }
    io(&mut m, &mut f, 0x64, false, 0xAA);
    assert_eq!((io(&mut m, &mut f, 0x64, true, 0) & 1, io(&mut m, &mut f, 0x60, true, 0)), (1, 0x55));
    io(&mut m, &mut f, 0x20, false, 0x20);
    m.d.tasto(0x1E);
    let mut s = Stato { accetta: 1, ..Stato::default() };
    m.prepara(&mut s, &mut f);
    assert_eq!((s.inietta, io(&mut m, &mut f, 0x60, true, 0)), (1 << 31 | 0x31, 0x1E));
}

#[test]
fn il_mouse_risponde_e_si_muove() {
    let (mut m, mut f) = (Macchina::new(), Finta { ora: 0, uscita: Vec::new() });
    let leggi = |m: &mut Macchina, f: &mut Finta| (io(m, f, 0x64, true, 0) & 0x21, io(m, f, 0x60, true, 0));
    // Non abilitato: fermo. Abilitato: «ricevuto», poi pacchetti di tre byte dalla porta ausiliaria.
    m.d.topo(1, 5, 5);
    assert_eq!(leggi(&mut m, &mut f).0, 0);
    io(&mut m, &mut f, 0x64, false, 0xA8);
    io(&mut m, &mut f, 0x64, false, 0xD4);
    io(&mut m, &mut f, 0x60, false, 0xF4);
    assert_eq!(leggi(&mut m, &mut f), (0x21, 0xFA));
    m.d.topo(1, -2, 3);
    let p: Vec<u8> = (0..3).map(|_| leggi(&mut m, &mut f).1).collect();
    assert_eq!(p, [8 | 1 | 0x10 | 0x20, 0xFE, 0xFD]);
}

#[test]
fn niente_virtualizzazione_nell_ospite() {
    let (mut m, mut f) = (Macchina::new(), Finta { ora: 0, uscita: Vec::new() });
    let mut s = Stato { uscita: U_CPUID, lunga: 2, ..Stato::default() };
    s.r[RAX] = 0x8000_0001;
    let mut disco: &[u8] = &[];
    m.esce(&mut s, &mut f, &mut [], &mut disco);
    assert_eq!((s.r[RCX] & 4, s.rip), (0, 2));
}

/// Un'ISO minima: descrittore, radice con `boot/grub/grub.cfg`, kernel e initrd.
fn iso(cfg: &[u8], kernel: &[u8]) -> Vec<u8> {
    let mut d = vec![0u8; 64 * 2048];
    let voce = |nome: &str, lba: u32, lungo: u32| {
        let mut v = vec![0u8; (33 + nome.len() + 1) & !1];
        v[0] = v.len() as u8;
        v[2..6].copy_from_slice(&lba.to_le_bytes());
        v[10..14].copy_from_slice(&lungo.to_le_bytes());
        v[32] = nome.len() as u8;
        v[33..33 + nome.len()].copy_from_slice(nome.as_bytes());
        v
    };
    let p = 16 * 2048;
    d[p] = 1;
    d[p + 1..p + 6].copy_from_slice(b"CD001");
    d[p + 156..p + 190].copy_from_slice(&voce("\0", 18, 2048)[..34]);
    let metti = |d: &mut Vec<u8>, lba: usize, b: &[u8]| d[lba * 2048..lba * 2048 + b.len()].copy_from_slice(b);
    let radice = [voce("BOOT", 19, 2048), voce("VMLINUZ.;1", 22, kernel.len() as u32), voce("INITRD.;1", 30, 2)].concat();
    metti(&mut d, 18, &radice);
    metti(&mut d, 19, &voce("GRUB", 20, 2048));
    metti(&mut d, 20, &voce("GRUB.CFG;1", 21, cfg.len() as u32));
    metti(&mut d, 21, cfg);
    metti(&mut d, 22, kernel);
    metti(&mut d, 30, b"rd");
    d
}

#[test]
fn avvia_da_una_iso() {
    let mut k = vec![0u8; 4096];
    k[0x1F1] = 1;
    k[0x201] = 0x66;
    k[0x202..0x206].copy_from_slice(b"HdrS");
    k[0x206..0x208].copy_from_slice(&0x20Fu16.to_le_bytes());
    k[0x236] = 1;
    k[0x22C..0x230].copy_from_slice(&0x7FFF_FFFFu32.to_le_bytes());
    k[0x238] = 255;
    k[1024] = 0xAA;
    let img = iso(b"menuentry x {\n linux /vmlinuz boot=live quiet ---\n initrd /initrd\n}\nmenuentry y {\n linux /no\n}\n", &k);
    let mut d: &[u8] = &img;
    let a = iso::avvio(&mut d).unwrap();
    assert_eq!((a.riga(), a.initrd.lungo), (&b"boot=live "[..], 2));
    let mut ram = vec![0u8; 64 << 20];
    let s = carica::linux(&mut ram, &mut d, &a).unwrap();
    assert_eq!((s.rip, ram[0x100_0000]), (0x100_0200, 0xAA));
    assert!(ram[0x2_0000..].starts_with(b"console=ttyS0"));
}

#[test]
fn il_disco_serve_una_lettura() {
    let img: Vec<u8> = (0..2048u32).map(|i| (i / 7) as u8).collect();
    let mut d: &[u8] = &img;
    let mut ram = vec![0u8; 1 << 16];
    let mut b = virtio::Blocco::new();
    // Coda alla pagina 1: intestazione (settore 2), 512 byte di dati, esito.
    let desc = |ram: &mut [u8], i: usize, a: u64, n: u32, flag: u16, poi: u16| {
        let v = &mut ram[0x1000 + 16 * i..][..16];
        v[..8].copy_from_slice(&a.to_le_bytes());
        v[8..12].copy_from_slice(&n.to_le_bytes());
        v[12..14].copy_from_slice(&flag.to_le_bytes());
        v[14..].copy_from_slice(&poi.to_le_bytes());
    };
    desc(&mut ram, 0, 0x8000, 16, 1, 1);
    desc(&mut ram, 1, 0x9000, 512, 3, 2);
    desc(&mut ram, 2, 0x8800, 1, 2, 0);
    ram[0x8008] = 2;
    ram[0x8800] = 9;
    ram[0x1000 + 16 * 128 + 2] = 1; // una richiesta disponibile, la testa è il descrittore 0
    b.porta_scrivi(virtio::BASE + 8, 1, &mut ram, &mut d);
    assert_eq!(b.porta_scrivi(virtio::BASE + 16, 0, &mut ram, &mut d), Some(11));
    assert_eq!((ram[0x8800], &ram[0x9000..0x9200]), (0, &img[1024..1536]));
}

/// Un sito finto: risponde «ciao» a ciò che riceve e chiude.
#[derive(Default)]
struct Sito {
    ricevuto: Vec<u8>,
    dato: bool,
    chiuse: u32,
}

impl crate::rete::Fuori for Sito {
    fn apri(&mut self, ip: [u8; 4], porta: u16) -> Option<u32> {
        assert_eq!((ip, porta), ([93, 184, 0, 1], 80));
        Some(7)
    }
    fn stato(&mut self, _: u32) -> u64 {
        4 | u64::from(!self.ricevuto.is_empty())
    }
    fn leggi(&mut self, _: u32, b: &mut [u8]) -> Option<usize> {
        if core::mem::replace(&mut self.dato, true) {
            return Some(0);
        }
        b[..4].copy_from_slice(b"ciao");
        Some(4)
    }
    fn scrivi(&mut self, _: u32, d: &[u8]) -> usize {
        self.ricevuto.extend_from_slice(d);
        d.len()
    }
    fn fine(&mut self, _: u32) {}
    fn chiudi(&mut self, _: u32) {
        self.chiuse += 1;
    }
    fn risolvi(&mut self, _: &str) -> Option<[u8; 4]> {
        None
    }
}

#[test]
fn l_ospite_parla_con_un_sito_attraverso_il_router() {
    use smoltcp::iface::{Config, Interface, SocketSet};
    use smoltcp::phy::{Loopback, Medium};
    use smoltcp::socket::tcp;
    use smoltcp::time::Instant;
    use smoltcp::wire::{EthernetAddress, IpCidr, Ipv4Address};
    // L'ospite è un'altra pila smoltcp; la sua «scheda» è una coda che svuotiamo a mano.
    let mut filo = Loopback::new(Medium::Ethernet);
    let mut iface = Interface::new(Config::new(EthernetAddress(crate::virtio::MAC).into()), &mut filo, Instant::ZERO);
    iface.update_ip_addrs(|a| _ = a.push(IpCidr::new(Ipv4Address::new(10, 0, 3, 15).into(), 24)));
    iface.routes_mut().add_default_ipv4_route(Ipv4Address::from(crate::rete::ROUTER)).unwrap();
    let mut s = SocketSet::new(Vec::new());
    let coda = || tcp::SocketBuffer::new(vec![0; 4096]);
    let h = s.add(tcp::Socket::new(coda(), coda()));
    s.get_mut::<tcp::Socket>(h).connect(iface.context(), (Ipv4Address::new(93, 184, 0, 1), 80), 40000).unwrap();
    let (mut r, mut sito, mut letto) = (crate::rete::Uscita::new(0), Sito::default(), Vec::new());
    for ms in 0..2000 {
        use smoltcp::phy::{Device, RxToken, TxToken};
        // Cio che l'ospite manda va al router; ciò che il router manda torna nella coda dell'ospite.
        iface.poll_egress(Instant::from_millis(ms), &mut filo, &mut s);
        let mut mandati = Vec::new();
        while let Some((rx, _)) = filo.receive(Instant::from_millis(ms)) {
            rx.consume(|p| mandati.push(p.to_vec()));
        }
        mandati.iter().for_each(|p| r.dal_ospite(p, ms as u64, &mut sito));
        r.giro(ms as u64, &mut sito);
        while let Some(p) = r.per_ospite() {
            let (n, p) = (p.len(), p.to_vec());
            filo.transmit(Instant::from_millis(ms)).unwrap().consume(n, |b| b.copy_from_slice(&p));
            r.preso();
            iface.poll_ingress_single(Instant::from_millis(ms), &mut filo, &mut s);
        }
        let t = s.get_mut::<tcp::Socket>(h);
        if t.may_send() && t.send_queue() == 0 && sito.ricevuto.is_empty() {
            t.send_slice(b"GET /").unwrap();
        }
        let _ = t.recv(|b| (letto.extend_from_slice(b), (b.len(), ())).1);
        if t.state() == tcp::State::CloseWait {
            t.close();
        }
    }
    assert_eq!((sito.ricevuto.as_slice(), letto.as_slice(), sito.chiuse), (&b"GET /"[..], &b"ciao"[..], 1));
}
