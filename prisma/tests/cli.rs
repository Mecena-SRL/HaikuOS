//! Il comando `prisma` sui file di prova: ogni uscita si rilegge con prisma stesso.
use prisma::{audio, container, image, video};
use std::process::Command;

fn run(args: &[&str]) -> String {
    let o = Command::new(env!("CARGO_BIN_EXE_prisma")).args(args).output().unwrap();
    assert!(o.status.success(), "{args:?}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8(o.stdout).unwrap()
}

#[test]
fn cli() {
    let d = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/");
    let t = std::env::temp_dir().join(format!("prisma-cli-{}", std::process::id()));
    std::fs::create_dir_all(&t).unwrap();
    let (i, o) = (|n: &str| format!("{d}{n}"), |n: &str| t.join(n).to_string_lossy().into_owned());
    let read = |n: &str| std::fs::read(o(n)).unwrap();

    let s = run(&["info", &i("m3_cbr44.mp3"), &i("ct_vp8_opus.webm")]);
    assert!(s.contains("titolo: Prova") && s.contains("copertina:") && s.contains("Vp8 64x48") && s.contains("Opus"), "{s}");

    run(&["convert", &i("b444.jpg"), &o("a.png")]);
    assert!(image::decode(&read("a.png")).is_ok());
    for (src, dst) in [("m3_vbr48.mp3", "a.wav"), ("vo_lib44.ogg", "a.flac"), ("m2_48.mp2", "a.aiff")] {
        run(&["convert", &i(src), &o(dst)]);
        let (a, b) = (audio::decode(&std::fs::read(i(src)).unwrap()).unwrap(), audio::decode(&read(dst)).unwrap());
        assert_eq!(a, b, "{src} → {dst}");
    }

    let src = container::demux(&std::fs::read(i("ct_mjpeg_pcm.avi")).unwrap()).unwrap();
    for n in ["r.mkv", "r.mp4", "r.avi"] {
        run(&["convert", &i("ct_mjpeg_pcm.avi"), &o(n)]);
        let r = container::demux(&read(n)).unwrap();
        assert_eq!(r.packets.iter().map(|p| &p.data).collect::<Vec<_>>(), src.packets.iter().map(|p| &p.data).collect::<Vec<_>>(), "{n}");
    }

    run(&["transcode", &i("ct_vp8_opus.webm"), &o("h.mkv"), "-q", "70"]);
    let h = container::demux(&read("h.mkv")).unwrap();
    assert_eq!(h.tracks.iter().map(|t| t.codec).collect::<Vec<_>>(), [container::Codec::Hkv, container::Codec::Opus]);

    run(&["frame", &i("vp8_clip.ivf"), &o("f.png"), "-t", "0.3"]);
    let want = video::Movie::open(&std::fs::read(i("vp8_clip.ivf")).unwrap()).unwrap().frame(300).cloned().unwrap();
    assert_eq!(image::decode(&read("f.png")).unwrap(), want);
    run(&["frame", &o("h.mkv"), &o("g.png")]);

    assert!(!Command::new(env!("CARGO_BIN_EXE_prisma")).args(["convert", &i("m3_cbr44.mp3"), &o("x.mp3")]).status().unwrap().success());
    std::fs::remove_dir_all(&t).unwrap();
}
