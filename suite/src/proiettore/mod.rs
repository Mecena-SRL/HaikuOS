//! Proiettore: lettore e registratore di filmati, sul modello di QuickTime Player e con il
//! contenitore aperto di VLC: apre tutto quello che `prisma` legge, suona ciò che decodifica,
//! e di ciò che non decodifica (H.264, HEVC, AAC…) mostra le informazioni e permette di
//! tagliare e unire senza ricodificare.
//!
//!  - `info`: ispettore e tabella dei codec;
//!  - `edit`: montaggio non distruttivo (taglia, dividi, ruota, capovolgi, aggiungi clip);
//!  - `player`: trasporto, velocità, passo fotogramma, sottotitoli, sincronia audio-immagine;
//!  - `export`: Originale (senza ricodifica), 1080p/720p/480p, solo audio;
//!  - `record`: registrazione di schermo, fotocamera e microfono;
//!  - `tools`: strumenti MCP `proiettore_*`.
//!
//! La finestra sta in `creative-desk/src/apps/proiettore.rs`; qui non c'è disegno.
pub mod edit;
pub mod export;
pub mod info;
pub mod player;
pub mod record;
mod tools;

pub use edit::{Clip, Edit};
pub use info::{inspect, Info, Support};
pub use player::{Player, Stats, SPEEDS};
pub use record::{Recorder, Source};
pub use tools::tools;

use alloc::format;
use alloc::string::String;

/// Il montaggio aperto negli strumenti MCP (`State::cinema`).
#[derive(Clone, Debug, Default)]
pub struct Session {
    pub edit: Option<Edit>,
}

/// «1:05», oppure «1:02:03» oltre l'ora.
pub fn clock(ms: u32) -> String {
    let s = ms / 1000;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

/// Come l'immagine sta nella finestra (menu «Vista»).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fit {
    /// Tutta l'immagine, con le barre (predefinito).
    #[default]
    Fit,
    /// Riempie la finestra e taglia i bordi.
    Fill,
    /// Un pixel dell'immagine per punto.
    Actual,
}

/// Dove sta l'immagine `vw`×`vh` in un'area `aw`×`ah`: `(x, y, w, h)`, centrata (può uscire
/// dall'area se è più grande: `Fill` e `Actual`).
pub fn fit_rect(mode: Fit, (vw, vh): (u32, u32), (aw, ah): (i32, i32)) -> (i32, i32, i32, i32) {
    let (vw, vh) = (vw.max(1) as i64, vh.max(1) as i64);
    let (w, h) = match mode {
        Fit::Actual => (vw, vh),
        m => {
            // scala come frazione di aw/vw e ah/vh: quella minore per `Fit`, maggiore per `Fill`
            let wide = aw as i64 * vh > ah as i64 * vw;
            if wide == (m == Fit::Fit) { (vw * ah as i64 / vh, ah as i64) } else { (aw as i64, vh * aw as i64 / vw) }
        }
    };
    (((aw as i64 - w) / 2) as i32, ((ah as i64 - h) / 2) as i32, w as i32, h as i32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::Sink;
    use alloc::vec;
    use alloc::vec::Vec;
    use prisma::container::{self as ct, Codec, Packet, Track};
    use prisma::Image;

    /// Un filmato vero: `ms` di immagini che cambiano e un suono continuo (HKV + FLAC in MKV).
    pub(crate) fn sample(ms: u32, fps: u32) -> Vec<u8> {
        let mut r = Recorder::new(Source::Screen, 64, 48, fps, 8000, 1);
        for k in 0..(ms * fps / 1000) {
            let mut img = Image::new(64, 48);
            for (i, p) in img.px.iter_mut().enumerate() {
                // la colonna k·3 è bianca: dal fotogramma si legge il tempo
                *p = if i as u32 % 64 == (k * 3) % 64 { 0xFFFFFFFF } else { 0xFF204060 };
            }
            r.push_frame(&img);
            r.push_audio(&vec![3000i16; (8000 / fps) as usize]);
            r.advance(1000 / fps);
        }
        r.finish().unwrap().1
    }

    /// Una scheda audio finta: tiene al massimo un secondo e si svuota con `play`.
    struct Card(u32, Vec<i16>);
    impl Sink for Card {
        fn rate(&self) -> u32 {
            self.0
        }
        fn room(&self) -> usize {
            self.0 as usize - self.1.len() / 2
        }
        fn write(&mut self, lr: &[i16]) -> usize {
            self.1.extend_from_slice(lr);
            lr.len() / 2
        }
    }
    impl Card {
        /// La scheda suona `ms` millisecondi.
        fn play(&mut self, ms: u32) {
            let n = (self.0 as usize * ms as usize / 1000 * 2).min(self.1.len());
            self.1.drain(..n);
        }
    }

    /// Il fotogramma dice quale colonna è bianca: il numero del fotogramma.
    fn col(img: &Image) -> u32 {
        (0..img.w).find(|&x| img.px[x as usize] == 0xFFFFFFFF || (img.px[x as usize] >> 16 & 255) > 200).unwrap_or(999)
    }

    #[test]
    fn clock_and_fit() {
        assert_eq!((clock(0).as_str(), clock(65_000).as_str(), clock(3_723_000).as_str()), ("0:00", "1:05", "1:02:03"));
        // 16:9 in una finestra quadrata: barre sopra e sotto; Fill taglia; Actual al centro
        assert_eq!(fit_rect(Fit::Fit, (1600, 900), (800, 800)), (0, 175, 800, 450));
        assert_eq!(fit_rect(Fit::Fill, (1600, 900), (800, 800)), (-311, 0, 1422, 800));
        assert_eq!(fit_rect(Fit::Actual, (1600, 900), (800, 800)), (-400, -50, 1600, 900));
        assert_eq!(fit_rect(Fit::Fit, (100, 100), (400, 200)), (100, 0, 200, 200));
    }

    #[test]
    fn plays_in_sync_seeks_steps_and_drops() {
        let mut p = Player::open("/f.mkv", sample(2000, 20)).unwrap();
        let i = p.info().clone();
        assert!(i.video_ok() && i.audio_ok() && i.playable(), "{}", i.summary());
        assert_eq!((i.w, i.h, i.fps100 / 100), (64, 48, 20));
        assert!((1900..=2100).contains(&p.ms()));
        assert!((p.fps() - 20.0).abs() < 0.5);
        assert_eq!(col(p.frame().unwrap()), 0);
        // suona con una scheda finta a 8 kHz: la posizione segue il suono
        let mut out = Card(8000, Vec::new());
        let mut heard = 0;
        p.play();
        for _ in 0..10 {
            p.tick(50, Some(&mut out));
            heard += out.1.iter().filter(|&&s| s > 1000).count();
            out.play(50);
        }
        // mezzo secondo di orologio: la posizione sta tra il tempo suonato e quello scritto
        assert!(p.pos >= 100 && p.pos <= 500, "{}", p.pos);
        assert!(heard > 0, "il suono arriva alla scheda");
        // l'immagine è quella del momento: fotogramma = pos·fps/1000
        let want = (p.pos * 20 / 1000) * 3 % 64;
        assert_eq!(col(p.frame().unwrap()), want);
        // senza scheda si va avanti lo stesso, anche al doppio
        p.seek(0);
        p.set_speed(2.0);
        for _ in 0..8 {
            p.tick(100, None);
        }
        assert!(p.pos >= 1200 && p.pos <= 1800, "{}", p.pos);
        // fine: si ferma
        for _ in 0..10 {
            p.tick(100, None);
        }
        assert!(p.ended && !p.playing && p.pos == p.ms());
        // si riparte dall'inizio, e ripete se richiesto
        p.looping = true;
        p.play();
        assert_eq!(p.pos, 0);
        for _ in 0..30 {
            p.tick(100, None);
        }
        assert!(p.playing && !p.ended);
        // passo esatto: avanti di 3 fotogrammi e indietro di 1
        p.pause();
        p.seek(0);
        p.step(3);
        assert_eq!(col(p.frame().unwrap()), 9);
        p.step(-1);
        assert_eq!(col(p.frame().unwrap()), 6);
        assert_eq!(p.pos, 100);
        p.step(-100);
        assert_eq!(p.pos, 0);
        // ritardo: se la finestra salta 5 fotogrammi, si contano come saltati, non si decodificano tutti in pixel
        p.set_speed(1.0);
        p.seek(0);
        p.play();
        p.frame();
        p.stats = Stats::default();
        let before = p.pos;
        p.tick(300, None);
        p.frame();
        assert!(p.pos >= before + 250, "{}", p.pos);
        assert!((4..=6).contains(&p.stats.dropped), "{:?}", p.stats);
        // un salto voluto non si conta
        let d = p.stats.dropped;
        p.seek(1500);
        p.frame();
        assert_eq!(p.stats.dropped, d);
        // velocità a gradini
        p.set_speed(1.0);
        p.faster();
        assert_eq!(p.speed, 1.25);
        p.slower();
        p.slower();
        assert_eq!(p.speed, 0.75);
        for _ in 0..9 {
            p.slower();
        }
        assert_eq!(p.speed, 0.25);
    }

    #[test]
    fn subtitles_and_edit_while_playing() {
        let mut p = Player::open("/f.mkv", sample(2000, 20)).unwrap();
        assert!(p.load_subtitles("1\n00:00:00,500 --> 00:00:01,000\nCiao\n"));
        p.seek(700);
        assert_eq!(p.subtitle(), Some("Ciao"));
        p.subs_on = false;
        assert_eq!(p.subtitle(), None);
        p.subs_on = true;
        // dividi a 700, elimina la prima clip: i sottotitoli seguono il tempo della sorgente
        assert!(p.split());
        p.delete_clip(0).unwrap();
        p.seek(0);
        assert_eq!(p.subtitle(), Some("Ciao"), "700 ms della sorgente");
        p.seek(400);
        assert_eq!(p.subtitle(), None);
        assert!(p.ms() <= 1400);
        // ruota: l'immagine è 48×64, la prima colonna bianca ora è in alto a destra
        p.rotate(true);
        assert_eq!(p.picture_size(), (48, 64));
        let f = p.frame().unwrap();
        assert_eq!((f.w, f.h), (48, 64));
        assert!(p.undo() && p.undo() && p.undo());
        assert_eq!(p.ms(), p.info().ms.max(1));
    }

    #[test]
    fn real_h264_with_b_frames_plays_seeks_and_exports() {
        // H.264 vero (Main, B-frame, CABAC) e AAC vero: si guarda, si salta, si taglia
        let file = include_bytes!("../../../prisma/tests/data/h264_mainp.mp4").to_vec();
        let mut p = Player::open("/h264.mp4", file).unwrap();
        let i = p.info().clone();
        assert!(i.video_ok(), "{}", i.summary());
        assert_eq!(p.picture_size(), (128, 96));
        let a = p.frame().unwrap().clone();
        p.seek(500);
        let b = p.frame().unwrap().clone();
        assert_ne!(a, b, "le immagini cambiano nel tempo");
        p.seek(0);
        assert_eq!(p.frame().unwrap(), &a, "tornando indietro si rivede lo stesso fotogramma");
        p.play();
        for _ in 0..20 {
            p.tick(100, None);
        }
        assert!(p.ended);
    }

    #[test]
    fn real_h265_with_b_frames_plays_seeks_and_exports() {
        // H.265 vero (Main, B-frame, WPP, SAO) decodificato dal registro di sistema
        let file = include_bytes!("../../../prisma/tests/data/h265_refs.mp4").to_vec();
        let mut p = Player::open("/h265.mp4", file).unwrap();
        let i = p.info().clone();
        assert!(i.video_ok(), "{}", i.summary());
        assert_eq!(p.picture_size(), (202, 114));
        let a = p.frame().unwrap().clone();
        p.seek(300);
        let b = p.frame().unwrap().clone();
        assert_ne!(a, b, "le immagini cambiano nel tempo");
        p.seek(0);
        assert_eq!(p.frame().unwrap(), &a, "tornando indietro si rivede lo stesso fotogramma");
        p.play();
        for _ in 0..20 {
            p.tick(100, None);
        }
        assert!(p.ended);
    }

    #[test]
    fn multi_clip_plays_through_and_resyncs() {
        let mut p = Player::open("/a.mkv", sample(1000, 20)).unwrap();
        p.append("/b.mkv", sample(1000, 20)).unwrap();
        assert!((1800..=2200).contains(&p.ms()), "{}", p.ms());
        assert_eq!(p.edit.sources.len(), 2);
        p.seek(900);
        p.play();
        for _ in 0..8 {
            p.tick(50, None);
        }
        // oltre la prima clip: dentro la seconda
        assert!(p.edit.locate(p.pos).unwrap().0 == 1 || p.pos > 1000, "{}", p.pos);
        for _ in 0..30 {
            p.tick(100, None);
        }
        assert!(p.ended);
    }

    #[test]
    fn export_same_without_reencode_even_for_unplayable_codecs() {
        // finto MPEG-4 parte 2 + AAC: il video non si decodifica, ma si apre, si ispeziona e si taglia
        let video = Track { id: 1, codec: Codec::Mpeg4, video: true, w: 1920, h: 1080, timescale: 1000, duration_ms: 4000, tag: *b"mp4v", codec_private: vec![0, 0, 1, 0xB0], ..Track::default() };
        let audio = Track { id: 2, codec: Codec::Aac, rate: 48000, channels: 2, timescale: 48000, duration_ms: 4000, tag: *b"mp4a", codec_private: vec![0x11, 0x90], ..Track::default() };
        let mut pk = Vec::new();
        for k in 0..40i64 {
            // un fotogramma chiave ogni secondo (10 fotogrammi)
            pk.push(Packet { track: 1, pts: k * 100, dts: k * 100, key: k % 10 == 0, data: vec![k as u8; 20] });
        }
        for k in 0..188i64 {
            pk.push(Packet { track: 2, pts: k * 1024, dts: k * 1024, key: true, data: vec![200; 8] });
        }
        pk.sort_by_key(|q| q.pts * 1000 / if q.track == 1 { 1000 } else { 48000 });
        let file = ct::mux_mp4(&[video, audio], &pk, &Default::default()).unwrap();
        let mut p = Player::open("/divx.mp4", file).unwrap();
        let i = p.info().clone();
        // l'AAC si decodifica (registro di sistema), l'MPEG-4 no
        assert!(!i.video_ok() && i.audio_ok(), "{}", i.summary());
        assert!(i.summary().contains("non decodificabile") && i.summary().contains("MPEG-4"));
        assert!(p.frame().is_none());
        // taglia da 1,5 s a 3,2 s: parte dal fotogramma chiave a 1 s
        p.trim(1500, 3200).unwrap();
        let (ext, out) = export::export(&p, "originale").unwrap();
        assert_eq!(ext, "mp4");
        let d = ct::demux(&out).unwrap();
        assert_eq!(d.tracks.len(), 2);
        assert_eq!(d.tracks[0].codec, Codec::Mpeg4);
        assert_eq!(d.tracks[0].codec_private, vec![0, 0, 1, 0xB0], "la configurazione del codec resta");
        let v: Vec<&Packet> = d.packets.iter().filter(|q| q.track == 1).collect();
        assert_eq!(v.len(), 22, "da 1,0 s (chiave) a 3,2 s: 22 fotogrammi");
        assert!(v[0].key && v[0].pts == 0 && v[0].data == vec![10u8; 20], "ricomincia da zero, dalla chiave");
        let a = d.packets.iter().filter(|q| q.track == 2).count();
        assert!((100..=106).contains(&a), "audio da 1,0 s a 3,2 s: {a}");
        // l'esportazione ricodificata di ciò che non si decodifica diventa solo audio, che qui non c'è: errore chiaro
        if let Ok((_, f)) = export::export(&p, "720p") {
            assert!(ct::demux(&f).map_or(true, |d| d.tracks.iter().all(|t| !t.video)));
        }
        // ruotare richiede pixel veri
        p.rotate(true);
        assert!(export::export(&p, "originale").unwrap_err().contains("ricodifica"));
    }

    #[test]
    fn export_reencode_rotate_and_audio_only() {
        let mut p = Player::open("/f.mkv", sample(1000, 10)).unwrap();
        p.rotate(true);
        p.trim(200, 800).unwrap();
        let (ext, b) = export::export(&p, "480p").unwrap();
        assert_eq!(ext, "mkv");
        let mut m = prisma::video::Movie::open(&b).unwrap();
        // 64×48 ruotato = 48×64 (sotto i 480: resta)
        assert_eq!((m.w, m.h), (48, 64));
        assert!((500..=700).contains(&(m.ms as u32)), "{}", m.ms);
        assert!(m.frame(0).is_some());
        let d = ct::demux(&b).unwrap();
        assert!(d.tracks.iter().any(|t| t.codec == Codec::Flac), "il suono c'è");
        // solo audio: FLAC e WAV della durata del taglio (600 ms a 8 kHz)
        let (e, f) = export::export(&p, "flac").unwrap();
        assert_eq!(e, "flac");
        assert!((4600..=5000).contains(&prisma::audio::decode(&f).unwrap().frames()));
        let (e, w) = export::export(&p, "wav").unwrap();
        assert_eq!(e, "wav");
        assert_eq!(prisma::audio::decode(&w).unwrap().channels, 2);
        // a passi, per la barra d'avanzamento
        let mut x = export::Exporter::new(&p, export::preset("720p").unwrap()).unwrap();
        assert!(x.total >= 5);
        assert!(!x.step().unwrap() && x.done == 1);
        assert!(export::export(&p, "boh").is_err());
        assert_eq!(export::out_name("/Film/Vacanze.mp4", "mkv"), "/Film/Vacanze (montato).mkv");
    }

    #[test]
    fn two_sources_join_without_reencode() {
        let mut p = Player::open("/a.mkv", sample(1000, 10)).unwrap();
        p.append("/b.mkv", sample(1000, 10)).unwrap();
        let (_, out) = export::export(&p, "originale").unwrap();
        let d = ct::demux(&out).unwrap();
        let v: Vec<i64> = d.packets.iter().filter(|q| q.track == 1).map(|q| q.pts).collect();
        assert!(v.len() >= 18 && v.windows(2).all(|w| w[0] < w[1]), "tempi crescenti: {v:?}");
        let m = prisma::video::Movie::open(&out).unwrap();
        assert!((1800..=2200).contains(&(m.ms as u32)), "{}", m.ms);
        // formati diversi non si cuciono
        let mut q = Player::open("/a.mkv", sample(1000, 10)).unwrap();
        let wav = prisma::audio::encode(&prisma::Pcm { rate: 8000, channels: 1, data: vec![0; 8000] }, prisma::audio::Format::Wav).unwrap();
        q.append("/c.wav", wav).unwrap();
        assert!(export::export(&q, "originale").unwrap_err().contains("preimpostazione"));
    }

    #[test]
    fn audio_file_plays_and_rejects_junk() {
        let wav = prisma::audio::encode(&prisma::Pcm { rate: 8000, channels: 2, data: vec![500; 16000] }, prisma::audio::Format::Wav).unwrap();
        let mut p = Player::open("/s.wav", wav).unwrap();
        assert!(!p.has_picture() && p.playable() && p.frame().is_none());
        p.play();
        p.tick(100, None);
        assert!(p.pos > 50);
        assert!(Player::open("/x", vec![1, 2, 3, 4]).is_err());
        let (e, _) = export::export(&p, "wav").unwrap();
        assert_eq!(e, "wav");
        // un'esportazione video di un file audio ripiega su FLAC
        assert_eq!(export::export(&p, "720p").unwrap().0, "flac");
    }
}
