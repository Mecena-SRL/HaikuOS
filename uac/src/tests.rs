use super::*;
use haiku_usb::desc::{CS_ENDPOINT, CS_INTERFACE};

fn fix_total(c: &mut [u8]) {
    let n = c.len() as u16;
    c[2..4].copy_from_slice(&n.to_le_bytes());
}

/// Scheda UAC1 tipo "cuffia USB": riproduzione stereo 16 bit 44,1/48 kHz, microfono mono.
fn uac1_headset() -> Vec<u8> {
    let mut c = vec![9, 2, 0, 0, 3, 1, 0, 0x80, 50];
    c.extend([9, 4, 0, 0, 0, CLASS_AUDIO, SUBCLASS_CONTROL, 0, 0]);
    c.extend([10, CS_INTERFACE, 1, 0, 1, 0, 0, 2, 1, 2]);
    // IT 1: streaming USB, 2 canali. OT 2: cuffie, dal regolatore 5.
    c.extend([12, CS_INTERFACE, AC_INPUT_TERMINAL, 1, 0x01, 0x01, 0, 2, 3, 0, 0, 0]);
    c.extend([9, CS_INTERFACE, AC_OUTPUT_TERMINAL, 2, 0x02, 0x03, 0, 5, 0]);
    // Regolatore 5: muto generale, volume per canale.
    c.extend([10, CS_INTERFACE, AC_FEATURE, 5, 1, 1, MUTE, VOLUME, VOLUME, 0]);
    // IT 3: microfono, 1 canale. OT 4: streaming USB, sorgente 3.
    c.extend([12, CS_INTERFACE, AC_INPUT_TERMINAL, 3, 0x01, 0x02, 0, 1, 0, 0, 0, 0]);
    c.extend([9, CS_INTERFACE, AC_OUTPUT_TERMINAL, 4, 0x01, 0x01, 0, 3, 0]);
    // Interfaccia 1: riproduzione.
    c.extend([9, 4, 1, 0, 0, CLASS_AUDIO, SUBCLASS_STREAMING, 0, 0]);
    c.extend([9, 4, 1, 1, 1, CLASS_AUDIO, SUBCLASS_STREAMING, 0, 0]);
    c.extend([7, CS_INTERFACE, AS_GENERAL, 1, 1, 1, 0]);
    c.extend([14, CS_INTERFACE, AS_FORMAT_TYPE, 1, 2, 2, 16, 2, 0x44, 0xAC, 0x00, 0x80, 0xBB, 0x00]);
    c.extend([9, 5, 0x01, 0x09, 0xC0, 0x00, 1, 0, 0]);
    c.extend([7, CS_ENDPOINT, 1, 1, 0, 0, 0]);
    // Interfaccia 2: cattura, frequenza continua 8-48 kHz.
    c.extend([9, 4, 2, 0, 0, CLASS_AUDIO, SUBCLASS_STREAMING, 0, 0]);
    c.extend([9, 4, 2, 1, 1, CLASS_AUDIO, SUBCLASS_STREAMING, 0, 0]);
    c.extend([7, CS_INTERFACE, AS_GENERAL, 4, 1, 1, 0]);
    c.extend([14, CS_INTERFACE, AS_FORMAT_TYPE, 1, 1, 2, 16, 0, 0x40, 0x1F, 0x00, 0x80, 0xBB, 0x00]);
    c.extend([9, 5, 0x82, 0x05, 0x64, 0x00, 1, 0, 0]);
    fix_total(&mut c);
    c
}

#[test]
fn uac1_cuffia() {
    let d = Device::parse(&uac1_headset()).unwrap();
    assert_eq!(d.version, Version::Uac1);
    assert_eq!(d.nodes.len(), 5);
    let s = &d.streams;
    let (kind, knobs) = d.path(&s[0]);
    assert_eq!((kind, knobs.len(), &knobs[0].ctl[..]), (TT_HEADPHONES, 1, &[MUTE, VOLUME, VOLUME][..]));
    assert_eq!(d.path(&s[1]), (TT_MICROPHONE, vec![]));
    assert_eq!(s.len(), 2);
    assert!(s[0].playback && !s[1].playback);
    assert_eq!((s[0].channels, s[0].subslot, s[0].bits, s[0].endpoint, s[0].max_packet), (2, 2, 16, 0x01, 192));
    assert!(s[0].has(48_000) && s[0].has(44_100) && !s[0].has(96_000) && s[0].set_rate && !s[1].set_rate);
    assert_eq!(s[1].rates, [(8_000, 48_000)]);
    let (setup, data) = set_rate_uac1(0x01, 48_000);
    assert_eq!(setup.to_bytes(), [0x22, 1, 0, 1, 1, 0, 3, 0]);
    assert!(!setup.discovery_safe(CLASS_AUDIO)); // scrittura: solo all'attivazione
    assert_eq!(data, [0x80, 0xBB, 0x00, 0]);
}

/// Interfaccia UAC2: clock interno programmabile 10, IT USB 1 (clock 10) → OT altoparlante.
fn uac2_dac() -> Vec<u8> {
    let mut c = vec![9, 2, 0, 0, 2, 1, 0, 0x80, 50];
    c.extend([9, 4, 0, 0, 0, CLASS_AUDIO, SUBCLASS_CONTROL, PROTO_UAC2, 0]);
    c.extend([9, CS_INTERFACE, 1, 0, 2, 8, 0, 0, 0]);
    c.extend([8, CS_INTERFACE, AC_CLOCK_SOURCE, 10, 0x03, 0x07, 0, 0]);
    c.extend([8, CS_INTERFACE, AC_CLOCK_SOURCE, 12, 0x00, 0x01, 0, 0]);
    c.extend([8, CS_INTERFACE, AC_CLOCK_SELECTOR, 11, 2, 12, 10, 3]);
    c.extend([17, CS_INTERFACE, AC_INPUT_TERMINAL, 1, 0x01, 0x01, 0, 11, 2, 3, 0, 0, 0, 0, 0, 0, 0]);
    c.extend([12, CS_INTERFACE, AC_OUTPUT_TERMINAL, 2, 0x01, 0x03, 0, 1, 11, 0, 0, 0]);
    c.extend([9, 4, 1, 0, 0, CLASS_AUDIO, SUBCLASS_STREAMING, PROTO_UAC2, 0]);
    c.extend([9, 4, 1, 1, 1, CLASS_AUDIO, SUBCLASS_STREAMING, PROTO_UAC2, 0]);
    c.extend([16, CS_INTERFACE, AS_GENERAL, 1, 0, 1, 1, 0, 0, 0, 2, 3, 0, 0, 0, 0]);
    c.extend([6, CS_INTERFACE, AS_FORMAT_TYPE, 1, 4, 24]);
    // Due transazioni per micro-frame, e l'endpoint di ritorno.
    c.extend([7, 5, 0x01, 0x05, 0x00, 0x0C, 1, 7, 5, 0x81, 0x11, 4, 0, 4]);
    fix_total(&mut c);
    c
}

#[test]
fn uac2_con_clock() {
    let d = Device::parse(&uac2_dac()).unwrap();
    assert_eq!(d.version, Version::Uac2);
    let s = &d.streams[0];
    // Il terminale prende il clock dal selettore 11, acceso sul secondo ingresso.
    assert_eq!(d.clock(s, |_| Some(2)).map(|n| (n.id, n.ctl[0])), Some((10, FREQ)));
    assert_eq!(d.clock(s, |_| None).map(|n| (n.id, n.ctl[0])), Some((12, 0)));
    assert_eq!((s.asynchronous, s.endpoint, s.max_packet, s.feedback, s.feedback_interval), (true, 1, 0x0C00, 0x81, 4));
    assert!(s.pcm && s.playback);
    assert_eq!((s.channels, s.subslot, s.bits), (2, 4, 24));
    assert!(s.rates.is_empty());
    assert_eq!(range_setup(10, 0, 256).to_bytes(), [0xA1, 0x02, 0x00, 0x01, 0, 10, 0, 1]);
    assert!(range_setup(10, 0, 256).discovery_safe(CLASS_AUDIO));
    // Risposta: 44,1 kHz fisso e 48-192 kHz a passi di 48 kHz.
    let mut r = 2u16.to_le_bytes().to_vec();
    for v in [44_100u32, 44_100, 0, 48_000, 192_000, 48_000] {
        r.extend(v.to_le_bytes());
    }
    assert_eq!(parse_range(&r).unwrap(), [(44_100, 44_100), (48_000, 192_000)]);
    assert!(parse_range(&r[..20]).is_err());
    let (setup, data) = set_rate_uac2(10, 0, 96_000);
    assert_eq!(setup.to_bytes(), [0x21, 0x01, 0x00, 0x01, 0, 10, 4, 0]);
    assert!(!setup.discovery_safe(CLASS_AUDIO));
    assert_eq!(u32::from_le_bytes(data), 96_000);
}

#[test]
fn non_audio() {
    let c = [9, 2, 18, 0, 1, 1, 0, 0x80, 50, 9, 4, 0, 0, 0, 3, 1, 1, 0];
    assert_eq!(Device::parse(&c).err(), Some(Error::NotAudio));
}

#[test]
fn descrittore_troncato_rifiutato() {
    let c = uac1_headset();
    assert_eq!(Device::parse(&c[..c.len() - 1]).err(), Some(Error::Malformed));
}

/// Tastiera MIDI: due cavi in ingresso, uno in uscita, senza niente da suonare.
#[test]
fn tastiera_midi() {
    let mut c = vec![9, 2, 0, 0, 2, 1, 0, 0x80, 50];
    c.extend([9, 4, 0, 0, 0, CLASS_AUDIO, SUBCLASS_CONTROL, 0, 0]);
    c.extend([9, 4, 1, 0, 2, CLASS_AUDIO, SUBCLASS_MIDI, 0, 0]);
    c.extend([9, 5, 0x02, 2, 64, 0, 0, 0, 0, 5, CS_ENDPOINT, 1, 1, 1]);
    c.extend([9, 5, 0x82, 2, 64, 0, 0, 0, 0, 6, CS_ENDPOINT, 1, 2, 3, 4]);
    fix_total(&mut c);
    let d = Device::parse(&c).unwrap();
    assert!(d.streams.is_empty());
    assert_eq!(d.midi.iter().map(|m| (m.endpoint, m.cables, m.max_packet, m.interrupt)).collect::<Vec<_>>(), [(0x02, 1, 64, false), (0x82, 2, 64, false)]);
}
