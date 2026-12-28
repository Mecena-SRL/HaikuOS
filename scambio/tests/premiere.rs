//! Un progetto di Premiere fatto a mano sulla struttura che legge py-premiere: non è un file uscito da Premiere.
use haiku_moviola::film::{Passaggio, Pezzo, Ripresa, Segno, Serie, Titolo};
use haiku_scambio::leggi;

const T: i64 = 254_016_000_000 / 25; // un fotogramma a 25

fn progetto() -> Vec<u8> {
    let item = |id: u32, da: i64, a: i64, sub: u32| {
        format!(
            r#"<VideoClipTrackItem ObjectID="{id}"><ClipTrackItem><TrackItem><Start>{}</Start><End>{}</End></TrackItem><SubClip ObjectRef="{sub}"/></ClipTrackItem></VideoClipTrackItem>"#,
            da * T,
            a * T
        )
    };
    let clip = |sub: u32, id: u32, dentro: i64, altro: &str| {
        format!(
            r#"<SubClip ObjectID="{sub}"><Clip ObjectRef="{id}"/><Name>pezzo {sub}</Name></SubClip><VideoClip ObjectID="{id}"><Clip><Source ObjectRef="50"/><InPoint>{}</InPoint>{altro}</Clip></VideoClip>"#,
            dentro * T
        )
    };
    let xml = format!(
        r#"<?xml version="1.0"?><PremiereData Version="3">
<Sequence ObjectUID="s"><Name>Montaggio</Name><Node><Properties><MZ.ZeroPoint>{zero}</MZ.ZeroPoint></Properties></Node>
<TrackGroups><TrackGroup><First>228cda18-3625-4d2d-951e-348879e4ed93</First><Second ObjectRef="1"/></TrackGroup></TrackGroups></Sequence>
<VideoTrackGroup ObjectID="1"><TrackGroup><Tracks><Track ObjectURef="t"/></Tracks><FrameRate>{T}</FrameRate></TrackGroup><FrameRect>0,0,1280,720</FrameRect></VideoTrackGroup>
<VideoClipTrack ObjectUID="t"><ClipTrack><ClipItems><TrackItems><TrackItem ObjectRef="10"/><TrackItem ObjectRef="11"/></TrackItems></ClipItems>
<TransitionItems><TrackItems><TrackItem ObjectRef="12"/></TrackItems></TransitionItems></ClipTrack></VideoClipTrack>
{}{}{}{}
<VideoTransitionTrackItem ObjectID="12"><TransitionTrackItem><TrackItem><Start>{}</Start><End>{}</End></TrackItem><Alignment>{}</Alignment><MatchName>AE.ADBE Cross Dissolve New</MatchName></TransitionTrackItem></VideoTransitionTrackItem>
<VideoMediaSource ObjectID="50"><MediaSource><Media ObjectURef="m"/></MediaSource></VideoMediaSource>
<Media ObjectUID="m"><FilePath>/ripresa/A001.mov</FilePath><VideoStream ObjectRef="51"/></Media>
<VideoStream ObjectID="51"><Duration>{}</Duration><FrameRate>{T}</FrameRate><FrameRect>0,0,1280,720</FrameRect></VideoStream>
<Markers ObjectID="60"><Markers><Marker ObjectRef="61"/></Markers></Markers>
<Marker ObjectID="61"><DVAMarker>{{"DVAMarker":{{"mName":"qui","mComment":"nota","mStartTime":{{"ticks":{}}}}}}}</DVAMarker></Marker>
</PremiereData>"#,
        item(10, 0, 50, 20),
        item(11, 50, 70, 21),
        clip(20, 30, 100, ""),
        // Al doppio della velocità, InPoint sta nel tempo già accelerato.
        clip(21, 31, 200, r#"<PlaybackSpeed>2</PlaybackSpeed><MarkerOwner><Markers ObjectRef="60"/></MarkerOwner>"#),
        44 * T,
        56 * T,
        6 * T,
        1000 * T,
        3 * T,
        zero = 90_000 * T,
    );
    let mut gz = vec![0x1f, 0x8b, 8, 8, 0, 0, 0, 0, 0, 3, b'p', 0];
    gz.extend(miniz_oxide::deflate::compress_to_vec(xml.as_bytes(), 6));
    gz
}

#[test]
fn premiere_al_fotogramma() {
    let l = leggi("prova.prproj", &progetto(), None).unwrap();
    let f = &l.film;
    let s = f.get::<Serie>(f.tutti::<Titolo>().next().unwrap().1.serie).unwrap();
    assert_eq!((s.nome.as_str(), s.fps.n, s.larga, s.tc), ("Montaggio", 25, 1280, 90_000 * T));
    let mut p: Vec<_> = f.tutti::<Pezzo>().map(|x| (x.1.a / T, x.1.lungo / T, x.1.da / T, x.1.quando(x.1.fine()) / T)).collect();
    p.sort();
    assert_eq!(p, [(0, 50, 100, 150), (50, 20, 400, 440)]);
    let r = f.tutti::<Ripresa>().next().unwrap().1;
    assert_eq!((r.nome.as_str(), r.lunga / T), ("A001.mov", 1000));
    let t = f.tutti::<Passaggio>().next().unwrap().1;
    assert_eq!((t.tipo.as_str(), t.avanti / T, t.dopo / T), ("dissolvenza", 6, 6));
    let m = f.tutti::<Segno>().next().unwrap().1;
    assert_eq!((m.nome.as_str(), m.a / T), ("qui", 3));
}

#[test]
fn premiere_rovinato() {
    let intero = progetto();
    let xml = miniz_oxide::inflate::decompress_to_vec(&intero[12..]).unwrap();
    let mut x = 0x2545_f491_4f6c_dd1du64;
    let mut caso = move |n: usize| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x % n.max(1) as u64) as usize
    };
    for i in 0..intero.len().min(200) {
        let _ = leggi("a.prproj", &intero[..i], None);
    }
    for _ in 0..3000 {
        let mut b = xml.clone();
        for _ in 0..=caso(5) {
            let i = caso(b.len());
            match caso(3) {
                0 => b[i] = b"0123456789-/\"<>{}."[caso(18)],
                1 => drop(b.splice(i..i, *b"99999999999999")),
                _ => drop(b.drain(i..(i + caso(20)).min(b.len()))),
            }
        }
        let mut gz = intero[..12].to_vec();
        gz.extend(miniz_oxide::deflate::compress_to_vec(&b, 1));
        let _ = leggi("a.prproj", &gz, None);
    }
}
