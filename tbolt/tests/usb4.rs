//! Il gestore USB4 contro la rete finta di `rete`.
mod rete;
use haiku_tbolt::icm::Tunnel;
use haiku_tbolt::usb4::*;
use rete::*;

fn start(f: Rete) -> Cm<Rete> {
    Cm::new(f, || Some(true)).unwrap_or_else(|(f, why)| panic!("{why:?} {:?}", f.bad))
}

fn turn(c: &mut Cm<Rete>, n: usize) {
    for _ in 0..n {
        c.bus().t += 100_000;
        c.poll();
    }
}

fn seen(c: &Cm<Rete>) -> Vec<(u64, Tunnel, bool)> {
    c.devices().map(|d| (d.route, d.tunnel, d.usb3)).collect()
}

fn fine(c: &mut Cm<Rete>) {
    let b = c.bus();
    assert!(b.bad.is_empty(), "{:?}", b.bad);
    assert!(b.waiting.is_empty(), "avvisi non confermati {:?}", b.waiting);
}

#[test]
fn usb3_da_solo_e_pcie_col_permesso() {
    let mut c = start(Rete::new());
    assert!(seen(&c).is_empty());
    c.bus().plug(3, dock());
    turn(&mut c, 2);
    assert_eq!(seen(&c), [(3, Tunnel::Waiting, true)]);
    let d = c.devices().next().unwrap();
    assert_eq!((d.vendor, d.device, d.pcie), (0x8086, 0x0B26, true));
    {
        let b = c.bus();
        // Seconda presa, quindi seconda porta USB 3; il PCIe resta chiuso.
        assert!(b.on(0, 9) && b.on(3, 7) && !b.on(0, 7) && !b.on(3, 5));
        assert_eq!((b.follow(0, 9), b.follow(3, 7)), (Some((3, 7)), Some((0, 9))));
        // Corsie unite, cavo e dispositivo configurati, banda USB 3 di 9 Gb/s, richiesta chiusa.
        assert_eq!(b.sw[&0].p(3, LANE_AT + 1) >> 20 & 0x3F, 2);
        assert_eq!((b.sw[&0].p(3, USB4_AT + 0x13) >> 3 & 1, b.sw[&3].p(1, USB4_AT + 0x13) >> 3 & 1), (1, 1));
        assert_eq!((b.sw[&3].regs[5] >> 31, b.sw[&3].regs[5] >> 24 & 7), (1, 3));
        let units = 9_000 * 125u32 / 512 + 1;
        assert_eq!(b.sw[&0].p(9, ADP_AT + 2), units << 12 | units);
    }
    assert!(!c.approve(99));
    assert!(c.approve(d.id));
    assert!(!c.approve(d.id));
    assert_eq!(seen(&c), [(3, Tunnel::Open, true)]);
    let b = c.bus();
    assert!(b.on(0, 7) && b.on(3, 5));
    assert_eq!((b.follow(0, 7), b.follow(3, 5)), (Some((3, 5)), Some((0, 7))));
    // Il percorso PCIe: 40 posti sulla corsia, flusso controllato, priorità 3.
    let h = &b.sw[&3].hops;
    assert_eq!((h[&(1, 18)] >> 17 & 0x7F, h[&(1, 19)] & 0xFFFF_FFFF), (40, 1 | 3 << 8 | 1 << 24));
    assert_eq!(b.sw[&0].hops[&(7, 17)] >> 25 & 1, 1);
    fine(&mut c);
}

#[test]
fn catena_staccata_e_riattaccata() {
    let mut c = start(Rete::new());
    c.bus().plug(1, dock());
    turn(&mut c, 2);
    c.bus().plug(0x301, dock());
    turn(&mut c, 2);
    assert_eq!(seen(&c), [(1, Tunnel::Waiting, true), (0x301, Tunnel::Waiting, true)]);
    let id: Vec<u32> = c.devices().map(|d| d.id).collect();
    // Il secondo non si apre finché il primo non ha il permesso.
    assert!(!c.approve(id[1]));
    assert!(c.approve(id[0]) && c.approve(id[1]));
    assert_eq!(c.bus().follow(1, 6), Some((0x301, 5)));
    c.bus().unplug(1);
    turn(&mut c, 1);
    assert!(seen(&c).is_empty());
    {
        let b = c.bus();
        assert!((6..=9).all(|p| !b.on(0, p)));
        assert!(b.sw[&0].hops.iter().all(|((_, a), v)| *a == 0 || a % 2 == 1 || v >> 31 == 0), "percorsi rimasti");
    }
    // Un altro al suo posto, senza che nessuno guardi in mezzo: numero nuovo, permesso da ridare.
    c.bus().plug(1, dock());
    turn(&mut c, 2);
    let new = c.devices().next().unwrap();
    assert!(c.approve(new.id));
    c.bus().unplug(1);
    c.bus().plug(1, dock());
    turn(&mut c, 2);
    let last = c.devices().next().unwrap();
    assert!(!id.contains(&new.id) && last.id != new.id);
    assert_eq!(seen(&c), [(1, Tunnel::Waiting, true)]);
    assert!(!c.bus().on(0, 6));
    fine(&mut c);
}

#[test]
fn thunderbolt_3_solo_pcie() {
    let mut c = start(Rete::new());
    c.bus().plug(1, old());
    turn(&mut c, 2);
    assert_eq!(seen(&c), [(1, Tunnel::Waiting, false)]);
    // Avvisi accesi, quello USB compreso (Alpine Ridge).
    assert_eq!(c.bus().sw[&1].regs[0x29], 0);
    let id = c.devices().next().unwrap().id;
    assert!(c.approve(id));
    // Senza operazioni i posti sono quelli fissi: 32 a corsie unite, 7 nella porta PCIe.
    let b = c.bus();
    assert_eq!((b.sw[&1].hops[&(1, 16)] >> 17 & 0x7F, b.sw[&1].hops[&(5, 16)] >> 17 & 0x7F), (32, 7));
    fine(&mut c);
}

#[test]
fn collegati_dal_firmware() {
    // Con uno schermo acceso non si scrive niente.
    let mut f = Rete::new();
    let s = f.sw.get_mut(&0).unwrap();
    s.regs[3] = 1 << 31;
    s.port.insert((10, ADP_AT), 4 << 8 | 3 << 30);
    let Err((f, why)) = Cm::new(f, || Some(true)) else { panic!() };
    assert_eq!((why, f.writes), (Refused::Screen, 0));
    // Un PCIe aperto dal firmware si chiude: ci vuole il permesso.
    let mut f = Rete::new();
    let s = f.sw.get_mut(&0).unwrap();
    s.regs[3] = 1 << 31;
    s.port.insert((6, ADP_AT), 1 << 31);
    s.hops.insert((6, 16), 1 << 31 | 8 | 1 << 11);
    s.hops.insert((1, 18), 1 << 31 | 8 | 6 << 11);
    // La capacità della porta si legge dallo stesso registro: qui è già accesa.
    s.port.insert((6, 1), 0x1F);
    s.port.insert((6, 0x1F), 4 << 8 | 0x20);
    s.port.insert((6, 0x20), 1 << 31);
    let c = start(f);
    let f = c.stop();
    assert_eq!((f.sw[&0].hops[&(6, 16)] >> 31, f.sw[&0].hops[&(1, 18)] >> 31), (0, 0));
}

#[test]
fn versione_2_si_azzera_in_una_volta() {
    let mut f = Rete::new();
    f.reg.insert(CAPS, 0x40 << 16);
    f.sw.get_mut(&0).unwrap().regs[4] = 0x40 << 24;
    let mut c = start(f);
    assert_eq!(c.bus().sw[&0].regs[4] & 0xFFFF, 0x200A);
    c.bus().plug(1, dock());
    turn(&mut c, 2);
    assert_eq!(seen(&c), [(1, Tunnel::Waiting, true)]);
    fine(&mut c);
}

#[test]
fn guasti() {
    // Non USB4, o muto.
    let mut f = Rete::new();
    f.sw.get_mut(&0).unwrap().regs[4] = 3 << 24;
    assert!(matches!(Cm::new(f, || Some(true)), Err((_, Refused::Silent))));
    let mut f = Rete::new();
    f.sw.clear();
    assert!(matches!(Cm::new(f, || Some(true)), Err((_, Refused::Silent))));
    // Il firmware non cede il comando: solo letture.
    let Err((f, why)) = Cm::new(Rete::new(), || None) else { panic!() };
    assert_eq!((why, f.writes), (Refused::Firmware, 0));
    // L'USB 3 non lo cede: resta il PCIe.
    let mut c = Cm::new(Rete::new(), || Some(false)).unwrap_or_else(|_| panic!());
    c.bus().plug(1, dock());
    turn(&mut c, 2);
    assert_eq!((seen(&c), c.bus().sw[&1].regs[5] >> 24 & 7), (vec![(1, Tunnel::Waiting, false)], 5));
    // Banda USB 3 negata: niente USB 3, il resto sì.
    let mut f = Rete::new();
    f.mute_band = true;
    let mut c = start(f);
    c.bus().plug(1, dock());
    turn(&mut c, 2);
    assert_eq!(seen(&c), [(1, Tunnel::Waiting, false)]);
    let id = c.devices().next().unwrap().id;
    // Troppo pochi posti sulla corsia: il PCIe non si apre e non resta niente a metà.
    let total = c.bus().sw.get_mut(&1).unwrap().port.insert((1, 4), 30 << 20).unwrap();
    assert!(!c.approve(id));
    assert!(!c.bus().on(0, 6) && !c.bus().on(1, 5));
    c.bus().sw.get_mut(&1).unwrap().port.insert((1, 4), total);
    assert!(c.approve(id));
    // Sparito senza avviso: il permesso fallisce, l'elenco regge fino all'avviso.
    c.bus().sw.remove(&1);
    turn(&mut c, 3);
    c.bus().event(0, 1, true);
    turn(&mut c, 1);
    assert!(seen(&c).is_empty());
    // Avvisi assurdi: strade e porte che non esistono, e una raffica.
    for i in 0..200u64 {
        c.bus().event(i * 0x0101_0101, (i % 64) as u8, i % 3 == 0);
        c.poll();
    }
    turn(&mut c, 30);
    assert!(seen(&c).is_empty());
    // «Staccata la porta 0»: non deve portarsi via gli altri.
    c.bus().plug(1, dock());
    turn(&mut c, 2);
    c.bus().event(0, 0, true);
    c.bus().event(1, 1, true);
    turn(&mut c, 1);
    assert_eq!(seen(&c).len(), 1);
    fine(&mut c);
}
