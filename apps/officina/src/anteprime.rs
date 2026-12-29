//! I file che un'app apre (`opens` nel manifest, dalle sue schede `.desktop`), e le anteprime che sa fare senza aprirsi: quelle che dichiara (`.thumbnailer`, come sugli altri Linux) e quelle dei
//! programmi che lo sanno fare e non lo dicono. Nel manifest diventano `previews = "epub mobi:ebook-meta --get-cover=%o %i;…"`:
//! `%i` e `%u` sono il file, `%o` la PNG da scrivere, `%s` il suo lato. Chi le chiede è `desk/src/linux.rs`.
use std::collections::BTreeMap;

/// Comando, estensioni, come si chiede: ogni programma è provato, con almeno un tipo. Chi non dice dove scrive lascia una PNG o un PDF accanto a `%o`.
const NOTI: &[(&str, &str, &str)] = &[
    ("ebook-meta", "epub mobi azw azw3 fb2 lit prc", "ebook-meta --get-cover=%o %i"),
    ("blender-thumbnailer", "blend", "blender-thumbnailer %i %o"),
    ("librecad", "dxf", "librecad dxf2pdf -a -f 8,8,8,8 %i"),
    ("vlc", "wmv asf avi flv mkv mpg mpeg vob ogv rm rmvb 3gp divx m2ts ts", "vlc -I dummy --no-audio --vout dummy --video-filter scene --scene-format png --scene-prefix a --scene-replace --scene-path /tmp --start-time 1 --stop-time 2 --play-and-exit %i"),
    ("inkscape", "ai cdr vsd wmf emf", "inkscape -w %s -o %o %i"),
    ("libreoffice", "doc dot rtf wpd xls xlsb ppt pps pptx ppsx odp odg vsd vsdx pub wmf emf", "libreoffice --headless --norestore --convert-to png --outdir /tmp %i"),
];
/// Quello che il sistema mostra da sé.
const NOSTRE: &str = " png jpg jpeg jpe gif bmp webp pdf docx odt xlsx ods csv txt ";

#[derive(Default)]
pub struct Anteprime {
    schede: Vec<String>,
    /// Da ogni tipo di file alle sue estensioni.
    tipi: BTreeMap<String, Vec<String>>,
}

/// È un file che `nota` vuole leggere?
pub fn serve(n: &str) -> bool {
    n.ends_with(".thumbnailer") && n.contains("share/thumbnailers/") || n.ends_with(".xml") && n.contains("share/mime/packages/")
}

fn campo<'a>(scheda: &'a str, k: &str) -> &'a str {
    scheda.lines().find_map(|l| l.strip_prefix(k)?.trim_start().strip_prefix('=')).unwrap_or("").trim()
}

impl Anteprime {
    pub fn nota(&mut self, n: &str, d: &[u8]) {
        let t = String::from_utf8_lossy(d);
        if n.ends_with(".thumbnailer") {
            self.schede.push(t.into());
            return;
        }
        fn dopo<'a>(t: &'a str, s: &'a str) -> impl Iterator<Item = &'a str> {
            t.split(s).skip(1).filter_map(|x| x.split('"').next())
        }
        for m in t.split("<mime-type").skip(1) {
            let est: Vec<String> = dopo(m, "pattern=\"*.").filter(|e| !e.is_empty() && e.len() < 9 && e.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())).map(Into::into).collect();
            // Il suo nome, e gli altri con cui lo chiamano.
            for n in dopo(m, "type=\"") {
                self.tipi.entry(n.into()).or_default().extend(est.clone());
            }
        }
    }

    fn est<'a>(&'a self, tipi: &'a str) -> impl Iterator<Item = &'a str> {
        tipi.split(';').filter_map(|m| self.tipi.get(m)).flatten().map(|e| &e[..])
    }

    /// Le estensioni che l'app apre: `opens`, o niente.
    pub fn apre<'a>(&self, schede: impl Iterator<Item = &'a str>) -> String {
        let mut v: Vec<String> = schede.flat_map(|s| self.est(campo(s, "MimeType")).map(String::from).collect::<Vec<_>>()).collect();
        v.sort();
        v.dedup();
        v.truncate(400);
        if v.is_empty() { String::new() } else { format!("opens = \"{}\"\n", v.join(" ")) }
    }

    /// La riga del manifest, o niente. `ha`: il comando c'è, nell'app.
    pub fn riga(&self, ha: impl Fn(&str) -> bool) -> String {
        let (mut prese, mut fatte) = (Vec::new(), Vec::new());
        let mut metti = |est: Vec<&str>, c: &str| {
            let est: Vec<String> = est.into_iter().filter(|e| !NOSTRE.contains(&format!(" {e} "))).map(String::from).collect();
            let nuove: Vec<String> = est.into_iter().fold(Vec::new(), |mut v, e| { if !prese.contains(&e) { prese.push(e.clone()); v.push(e); } v });
            if !nuove.is_empty() {
                fatte.push(format!("{}:{c}", nuove.join(" ")));
            }
        };
        for s in &self.schede {
            let v = |k| campo(s, k);
            let c = v("Exec");
            if ha(c.split(' ').next().unwrap_or("")) && !c.contains(['"', '\'', '\\', '#', ';', '$', '*', '?']) && c.contains("%o") {
                metti(self.est(v("MimeType")).collect(), c);
            }
        }
        for (_, est, c) in NOTI.iter().filter(|n| ha(n.0)) {
            metti(est.split(' ').collect(), c);
        }
        // Il manifest intero sta in 16 KB.
        while fatte.iter().map(|f| f.len() + 1).sum::<usize>() > 4096 {
            fatte.pop();
        }
        if fatte.is_empty() { String::new() } else { format!("previews = \"{}\"\n", fatte.join(";")) }
    }
}

#[cfg(test)]
#[test]
fn dichiarate_e_note() {
    let mut a = Anteprime::default();
    assert!(serve("usr/share/mime/packages/x.xml") && serve("app/share/thumbnailers/a.thumbnailer") && !serve("usr/share/thumbnailers/a.png"));
    a.nota("x.xml", br#"<mime-type type="image/vnd.djvu"><alias type="image/x-djvu"/><glob pattern="*.djvu"/><glob pattern="*.djv"/></mime-type><mime-type type="application/pdf"><glob pattern="*.pdf"/></mime-type>"#);
    a.nota("e.thumbnailer", b"[Thumbnailer Entry]\nTryExec=evince-thumbnailer\nExec=evince-thumbnailer -s %s %u %o\nMimeType=application/pdf;image/x-djvu;\n");
    a.nota("s.thumbnailer", b"[Thumbnailer Entry]\nExec=sh -c \"x %o\"\nMimeType=image/x-djvu;\n");
    assert_eq!(a.riga(|c| ["evince-thumbnailer", "ebook-meta", "sh"].contains(&c)), "previews = \"djvu djv:evince-thumbnailer -s %s %u %o;epub mobi azw azw3 fb2 lit prc:ebook-meta --get-cover=%o %i\"\n");
    assert_eq!(a.riga(|_| false), "");
    assert_eq!(a.apre(["[Desktop Entry]\nMimeType=application/pdf;x-scheme-handler/http;", "MimeType=image/x-djvu;"].into_iter()), "opens = \"djv djvu pdf\"\n");
}
