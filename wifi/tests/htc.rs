//! AR9271: firmware, avvio HTC e comandi WMI contro un firmware simulato.
use haiku_wifi::htc::*;

#[test]
fn firmware_a_pezzi() {
    let fw = vec![7u8; 4096 * 2 + 10];
    let s: Vec<_> = firmware_steps(&fw).map(|(r, v, d)| (r, v, d.len())).collect();
    assert_eq!(s, [(FW_DOWNLOAD, 0x5010, 4096), (FW_DOWNLOAD, 0x5020, 4096), (FW_DOWNLOAD, 0x5030, 10), (FW_DOWNLOAD_COMP, 0x9030, 0)]);
}

/// Risposta del firmware al CONNECT in `req`: canale `ep`.
fn connect_rsp(req: &[u8], ep: u8, status: u8) -> Vec<u8> {
    let (e, b) = htc_parse(req).unwrap();
    assert_eq!((e, &b[..2]), (0, &[0, 2][..]));
    let mut out = vec![0u8; 64];
    let n = htc(&mut out, 0, &[0, 3, b[2], b[3], status, ep, 0x06, 0x00, 0, 0]).unwrap();
    out.truncate(n);
    out
}

#[test]
fn avvio_htc_e_wmi() {
    let (mut h, mut out) = (Htc::default(), [0u8; 512]);
    let mut ready = [0u8; 16];
    let n = htc(&mut ready, 0, &[0, 1, 0, 33, 0x06, 0x40, 8, 0]).unwrap();
    let mut req = h.receive(&ready[..n], &mut out).unwrap().unwrap();
    assert_eq!(h.credits, 33);
    for i in 0..SERVICES.len() {
        let (_, b) = htc_parse(&out[..req]).unwrap();
        assert_eq!(u16::from_be_bytes([b[2], b[3]]), SERVICES[i]);
        assert_eq!(b[7], if i == SVC_WMI { PIPE_REG_OUT } else { PIPE_TX });
        let rsp = connect_rsp(&out[..req], i as u8 + 1, 0);
        req = h.receive(&rsp, &mut out).unwrap().unwrap();
    }
    assert!(h.done());
    assert_eq!(htc_parse(&out[..req]).unwrap(), (0, &[0, 4][..]), "SETUP COMPLETE");
    assert_eq!((h.ep[SVC_WMI], h.ep[SVC_DATA_BE]), (1, 6));
    // Servizio rifiutato e messaggi fuori posto.
    let mut h = Htc::default();
    let req = h.receive(&ready[..n], &mut out).unwrap().unwrap();
    assert_eq!(h.receive(&connect_rsp(&out[..req], 1, 2), &mut out), Err(HtcError::Refused(2)));
    assert_eq!(Htc::default().receive(&connect_rsp(&out[..req], 1, 0), &mut out), Err(HtcError::State));

    // WMI: lettura di due registri, risposta col numero giusto; scrittura; evento.
    let mut w = Wmi::default();
    let (k, seq) = w.reg_read(&mut out, 1, &[0x4020, 0x7000]).unwrap();
    let (ep, b) = htc_parse(&out[..k]).unwrap();
    assert_eq!((ep, &b[..2], b.len()), (1, &WMI_REG_READ.to_be_bytes()[..], 12));
    let mut rsp = vec![0u8; 64];
    let body = [&WMI_REG_READ.to_be_bytes()[..], &seq.to_be_bytes(), &0xdead_beefu32.to_be_bytes(), &1u32.to_be_bytes()].concat();
    let m = htc(&mut rsp, 1, &body).unwrap();
    match wmi_parse(&rsp[..m]).unwrap() {
        WmiIn::Reply { cmd, seq: s, body } => {
            assert_eq!((cmd, s), (WMI_REG_READ, seq));
            assert_eq!(reg_values(body).collect::<Vec<_>>(), [0xdead_beef, 1]);
        }
        x => panic!("{x:?}"),
    }
    let (k, s2) = w.reg_write(&mut out, 1, &[(0x4020, 5)]).unwrap();
    assert_eq!((s2, k), (seq + 1, 8 + 4 + 8));
    let m = htc(&mut rsp, 1, &[0x10, 0x01, 0, 0, 9]).unwrap();
    assert_eq!(wmi_parse(&rsp[..m]), Some(WmiIn::Event { id: 0x1001, body: &[9] }));
}

#[test]
fn flussi_usb() {
    let mut out = [0u8; 32];
    let n = tx_stream(&mut out, &[1, 2, 3]).unwrap();
    assert_eq!(&out[..n], &[3, 0, 0x7e, 0x69, 1, 2, 3]);
    let rx = [3, 0, 0, 0x4e, 1, 2, 3, 0, 2, 0, 0, 0x4e, 4, 5, 9, 9];
    assert_eq!(rx_stream(&rx).collect::<Vec<_>>(), [&[1, 2, 3][..], &[4, 5]]);
    assert_eq!(rx_stream(&[3, 0, 0, 0x99, 1, 2, 3]).count(), 0, "marca sbagliata");
}
