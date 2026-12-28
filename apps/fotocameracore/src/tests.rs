extern crate std;
use super::*;
use std::vec::Vec;

fn cam(c: Capacita) -> Fotocamera {
    let mut f = Fotocamera::new(c);
    f.m = Metrics { w: 640, h: 300, adv64: 8 * 64, lh: 20, fs: 13, cells: false, dito: false };
    f
}

#[test]
fn contenitori_e_codec_si_tengono_per_mano() {
    let c = Capacita::TUTTO;
    let mut i = Impostazioni { contenitore: Contenitore::Mov, video: Video::ProResHq, ..Default::default() };
    i.aggiusta(&c);
    assert_eq!((i.contenitore, i.video, i.bit), (Contenitore::Mov, Video::ProResHq, 10));
    // MXF vuole il PCM: l'AAC si cambia da solo.
    i.contenitore = Contenitore::Mxf;
    i.audio = Audio::Aac;
    i.aggiusta(&c);
    assert_eq!(i.audio, Audio::Pcm);
    // MP4 non porta ProRes: si torna al primo codec possibile.
    i.contenitore = Contenitore::Mp4;
    i.aggiusta(&c);
    assert_eq!(i.video, Video::H264);
    assert!(i.codec_video(&c).all(|v| matches!(v, Video::H264 | Video::H265 | Video::Av1 | Video::Apv)));
}

#[test]
fn senza_hardware_si_vede_solo_cio_che_scriviamo() {
    let c = Capacita::PROGRAMMA;
    let mut i = Impostazioni::default();
    i.aggiusta(&c);
    assert_eq!((i.contenitore, i.video, i.audio), (Contenitore::Avi, Video::Mjpeg, Audio::Pcm));
    assert_eq!(i.contenitori(&c).count(), 2);
    // Il 4K non c'è: la risoluzione scende a quella che regge 25 fotogrammi.
    assert_eq!(i.ris, (1920, 1080));
    assert!(i.riprese(&c).all(|f| f <= 30));
}

#[test]
fn rallentatore_e_fotogrammi() {
    let c = Capacita::TELEFONO;
    let mut i = Impostazioni { ris: (1920, 1080), fps: 25, ripresa: 25, ..Default::default() };
    i.aggiusta(&c);
    let r: Vec<u16> = i.riprese(&c).collect();
    assert_eq!(r, [25, 100, 120, 200, 240]);
    i.ripresa = 200;
    assert_eq!(i.lento(), 8);
    // In UHD il sensore arriva a 60: il rallentatore a 200 non si può, torna a 25.
    i.ris = (3840, 2160);
    i.aggiusta(&c);
    assert_eq!(i.ripresa, 25);
    assert_eq!(i.fotogrammi(&c).collect::<Vec<_>>(), [24, 25, 30, 50, 60]);
}

#[test]
fn audio_bit_e_campioni() {
    let c = Capacita::TUTTO;
    let mut i = Impostazioni { contenitore: Contenitore::Mkv, audio: Audio::Pcm, hz: 96_000, bit_audio: 32, ..Default::default() };
    i.aggiusta(&c);
    assert_eq!((i.hz, i.bit_audio), (96_000, 32));
    i.audio = Audio::Mp3;
    i.aggiusta(&c);
    assert_eq!(i.hz, 48_000);
    assert_eq!(i.bit_audio(&c).count(), 0);
    assert_eq!(i.campionamenti(&c).collect::<Vec<_>>(), [44_100, 48_000]);
}

#[test]
fn spazio_e_otturatore() {
    let i = Impostazioni { contenitore: Contenitore::Mov, video: Video::ProRes422, bit: 8, ris: (1920, 1080), fps: 30, ripresa: 30, audio: Audio::Pcm, hz: 48_000, bit_audio: 24, canali: 2, wav_a_parte: false };
    let mbit = i.bitrate() / 1_000_000;
    assert!((140..=152).contains(&mbit), "{mbit}");
    assert_eq!(tempo_da_angolo(1800, 25), 50);
    assert_eq!(tempo_da_angolo(1728, 25), 52);
}

#[test]
fn wav_a_16_24_e_32_bit() {
    let f = wav::file(48_000, 24, 1, &[0, 16384, -32768]);
    assert_eq!(&f[..4], b"RIFF");
    assert_eq!(u16::from_le_bytes([f[20], f[21]]), 1);
    assert_eq!(u32::from_le_bytes([f[40], f[41], f[42], f[43]]), 9);
    assert_eq!(&f[47..50], &[0x00, 0x00, 0x40]);
    let g = wav::file(96_000, 32, 2, &[16384, 0]);
    assert_eq!(u16::from_le_bytes([g[20], g[21]]), 3);
    assert_eq!(f32::from_le_bytes([g[44], g[45], g[46], g[47]]), 0.5);
    assert_eq!(u32::from_le_bytes([g[28], g[29], g[30], g[31]]), 96_000 * 8);
}

#[test]
fn semplice_scatta_e_registra() {
    let mut f = cam(Capacita::TELEFONO);
    f.key(32);
    assert_eq!(f.eventi, [Evento::Foto("FOTO_0001.jpg".into())]);
    f.key(9);
    assert_eq!(f.modo, Modo::Video);
    f.set_now(1000);
    f.key(13);
    assert!(f.rec.is_some());
    // Durante la registrazione non si cambia modo.
    f.key(9);
    assert_eq!(f.modo, Modo::Video);
    assert!(f.set_now(4200));
    f.key(32);
    assert_eq!(f.eventi.last(), Some(&Evento::Fine("VIDEO_0002.mp4".into(), 3200)));
}

#[test]
fn pro_big6_fn_e_menu_con_le_frecce() {
    let mut f = cam(Capacita::TUTTO);
    f.key(9);
    f.key(0x70);
    assert!(f.pro);
    // Giù = Big 6; destra = Otturatore; Invio apre i valori; su = 172,8°; Invio sceglie.
    f.key(K_DOWN);
    assert_eq!(f.pag, Pagina::Big6);
    f.key(K_RIGHT);
    f.key(13);
    assert_eq!(f.lista, Some((Lista::Misura(Otturatore), 5)));
    f.key(K_UP);
    f.key(13);
    assert_eq!(f.valore(Otturatore), "172,8°");
    assert_eq!(f.secondi(), "= 1/52 s");
    f.key(27);
    assert_eq!(f.pag, Pagina::Ripresa);
    // Fn: 12 caselle, la settima è il fuoco.
    f.key(0x66);
    assert_eq!(f.fn12()[6], Fuoco);
    // MENU › Audio › Codec audio › WAV (in MP4 il PCM non c'è: prima MOV).
    f.imp.contenitore = Contenitore::Mov;
    f.key(0x6D);
    f.key(K_DOWN);
    f.key(13);
    assert!(f.nelle_voci);
    f.key(13);
    assert_eq!(f.lista.map(|l| l.0), Some(Lista::Voce(Voce::CodecAudio)));
    let wav = f.opzioni(Voce::CodecAudio).iter().position(|s| s.starts_with("WAV")).unwrap();
    while f.lista.unwrap().1 > wav {
        f.key(K_UP);
    }
    while f.lista.unwrap().1 < wav {
        f.key(K_DOWN);
    }
    f.key(13);
    assert_eq!(f.imp.audio, Audio::Pcm);
    assert_eq!(f.valore_voce(Voce::BitAudio), "24 bit");
}

#[test]
fn il_telefono_non_mostra_nd_ne_prores() {
    let f = cam(Capacita::TELEFONO);
    assert_eq!(f.valori(Nd), ["—"]);
    assert!(!f.opzioni(Voce::Codec).iter().any(|s| s.starts_with("ProRes")));
    assert!(f.opzioni(Voce::Contenitore).iter().all(|s| s != "MXF"));
}

#[test]
fn disegno_e_tocchi() {
    let mut f = cam(Capacita::TUTTO);
    let mut o = Vec::new();
    f.paint(&mut o);
    f.key(9);
    assert!(!o.is_empty() && o.len() < 16384);
    f.key(0x70);
    f.key(0x62);
    f.paint(&mut o);
    // Tocco sulla seconda tessera del Big 6 (riga in alto, al centro): apre l'otturatore.
    let k = K_CLICK | 270 << 12 | 80;
    f.key(k);
    assert_eq!(f.lista.map(|l| l.0), Some(Lista::Misura(Otturatore)));
    f.paint(&mut o);
    f.key(0x6D);
    f.paint(&mut o);
    f.declare(&mut o);
    assert!(o.len() > 20);
}

#[test]
fn sensore_dai_valori() {
    let mut c = Fotocamera::new(Capacita::TUTTO);
    assert_eq!(c.sensore(), [0, 0, 0, 1]);
    c.imposta(Tempo, 2);
    c.imposta(Ei, 2);
    c.imposta(Bianco, 4);
    c.imposta(Fuoco, 2);
    assert_eq!(c.sensore(), [166, 200, 5600, 0]);
    c.modo = Modo::Video;
    c.imp.ripresa = 25;
    assert_eq!(c.sensore()[0], 200);
}

#[test]
fn avi_con_due_fotogrammi_e_audio() {
    let mut a = avi::Avi::new(640, 480, 25, Some((48_000, 1, 16)));
    a.frame(&[0xFF, 0xD8, 1, 0xFF, 0xD9]);
    a.suono(&[0; 3200]);
    a.frame(&[0xFF, 0xD8, 2, 3, 0xFF, 0xD9]);
    let f = a.fine();
    let u = |i: usize| u32::from_le_bytes(f[i..i + 4].try_into().unwrap());
    assert_eq!((&f[..4], u(4) as usize + 8, &f[8..12]), (&b"RIFF"[..], f.len(), &b"AVI "[..]));
    // avih: 40 ms per fotogramma, 2 fotogrammi, 2 flussi.
    assert_eq!((u(32), u(48), u(56)), (40_000, 2, 2));
    // Le due intestazioni di flusso sono lunghe uguali; quella del suono dice quanti campioni al secondo.
    let strh: Vec<usize> = f.windows(4).enumerate().filter(|w| w.1 == b"strh").map(|w| w.0).collect();
    assert_eq!((u(strh[0] + 4), u(strh[1] + 4)), (56, 56));
    assert_eq!((u(strh[1] + 32) / u(strh[1] + 28), u(strh[1] + 40)), (48_000, 1600));
    let i = f.windows(4).position(|w| w == b"idx1").unwrap();
    assert_eq!(u(i + 4), 3 * 16);
}

#[test]
fn dng_si_apre() {
    let dati: Vec<u16> = (0..64 * 48).map(|i| (i % 64 * 60) as u16).collect();
    let f = dng::scrivi(&dng::Raw { w: 64, h: 48, cfa: [0, 1, 1, 2], nero: 0, bianco: 4095, matrice: dng::MATRICE_SRGB, modello: "Prova", dati: &dati });
    assert_eq!(&f[..4], b"II*\0");
    assert_eq!(f.len() % 2, 0);
    if let Ok(p) = std::env::var("DNG_OUT") {
        std::fs::write(p, &f).unwrap();
    }
}

#[test]
fn autoscatto_e_raffica() {
    let mut c = Fotocamera::new(Capacita::TUTTO);
    c.imposta(Timer, 1);
    c.scatta();
    assert!(c.eventi.is_empty());
    c.set_now(1500);
    assert_eq!(c.nota, "Scatto tra 2 s");
    c.set_now(3000);
    assert_eq!(c.eventi.len(), 1);
    c.imposta(Timer, 0);
    c.imposta(Raffica, 1);
    c.eventi.clear();
    c.scatta();
    for t in 1..20 {
        c.set_now(3000 + t * 125);
    }
    assert_eq!(c.eventi.len(), 8);
}
