//! Da un pacchetto Debian e dalle sue dipendenze, un'app sola: si tengono i file che servono a farla girare,
//! al loro posto di Linux (`usr/bin`, `usr/lib`...). Gli script d'installazione non si eseguono: quel che
//! fanno di utile (nomi alternativi, certificati) si rifà qui.
use crate::anteprime::{self, Anteprime};
use crate::catalogo::{self, a_32, Catalogo, Pacchetto, I386};
use crate::cantiere::{Cantiere, Come};
use crate::progetto::{self, Progetto, Trovato};
use crate::{flatpak, no, passo, steam, Res};
use haiku_debpkg::{ar_find, tar_walk, Entry};
use haiku_pkg::capo::{Capo, Voce};
use haiku_pkg::{EXEC, LINK};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};

/// Un archivio non compresso più grande di così non sta in memoria.
pub const TAR_MAX: u64 = 1 << 30;
/// Un pacchetto più grande di così, aperto, si scrive mentre passa; un suo file più grande di `ENORME` nemmeno si tiene.
const GRANDE: u64 = 256 << 20;
const ENORME: u64 = 64 << 20;
/// Comandi che un'app dichiara al massimo.
const COMANDI: usize = 250;
/// Quello che in Ubuntu c'è sempre e nessuno dichiara: una shell coi comandi di base, solo dove manca quello
/// vero, e come sono fatti i terminali.
const SEMPRE: &str = "busybox-static, ncurses-base";
/// Di `libc-bin` serve solo questa cartella (`C.utf8`, una volta `C.UTF-8`): senza, un programma non sa che i caratteri sono UTF-8.
const LINGUA: &str = "usr/lib/locale/C.";
/// Lo stesso, ma solo per chi ha degli script che li vogliono.
const INTERPRETI: &[(&str, &str)] = &[("bash", "bash"), ("perl", "perl-base"), ("python3", "python3"), ("mktemp", "dash,coreutils,sed,grep")];
const BASE: &str = "sh ash awk basename cat chmod cp cut date dirname echo env expr false find grep egrep gunzip gzip head hostname id kill less ln ls mkdir mktemp more mv nproc od printf ps pwd readlink realpath rm rmdir sed seq sleep sort stat stty tail tar tee test [ timeout touch tr true tty uname uniq wc which xargs yes";
/// I formati che un lettore di musica o filmati si aspetta.
const MEDIA: &str = "gstreamer1.0-plugins-base,gstreamer1.0-plugins-good,gstreamer1.0-libav";
const GTK: &str = "librsvg2-common,gsettings-desktop-schemas,language-pack-gnome-it-base";
/// Chi disegna finestre e sa parlare Wayland, col pacchetto che gli serve per farlo.
const FINESTRE: &[(&str, &str)] = &[("libgtk-3-0", GTK), ("libgtk-4-1", GTK), ("libqt5gui5", "qtwayland5,libqt5svg5,qt5-xdgdesktopportal-platformtheme"), ("libqt6gui6", "qt6-wayland,qt6-xdgdesktopportal-platformtheme"), ("libsdl2-2.0-0", ""), ("libsdl3-0", ""), ("libwayland-client0", ""), ("libreoffice-core", "libreoffice-gtk3,libreoffice-l10n-it,librsvg2-common,gsettings-desktop-schemas,language-pack-gnome-it-base")];
/// Chi disegna in 3D: OpenGL e Vulkan, finché non c'è il nostro motore, li fa Mesa col processore. Chi lo sostituirà mette
/// la sua scheda accanto a quella di Mesa (`usr/share/vulkan/icd.d`, `usr/share/glvnd/egl_vendor.d`).
const TRE_D: &[&str] = &["libgl1", "libopengl0", "libglx0", "libegl1", "libgles2", "libgl1-mesa-glx", "libglu1-mesa", "libglew2.2", "libglfw3", "libglut3.12", "libclutter-1.0-0", "libclutter-gtk-1.0-0", "libcogl20", "libvulkan1", "libsdl1.2debian"];
const TRE: &str = "3D";
const MESA: &str = "libgl1-mesa-dri,libegl-mesa0,libegl1,libglx-mesa0,libgl1,libgles2,mesa-libgallium,mesa-vulkan-drivers";
/// Chi parla X11, sempre o quando gli pare (Krita, Blender), si porta dietro un server che ne fa finestre di Wayland: parte
/// quando qualcuno lo cerca (`cushion/src/xwm.rs`).
const X11: &[&str] = &["libx11-6", "libxcb1"];
pub const XWAYLAND: &str = "xwayland";
pub const VECCHIE: &str = "export GDK_BACKEND=x11 QT_QPA_PLATFORM=xcb SDL_VIDEODRIVER=x11\n";
/// Quello che a un'app con le finestre qui non serve: la scheda video, i servizi di sistema.
pub const SENZA: &str = "libgl1-mesa-dri libegl-mesa0 libglx-mesa0 mesa-vulkan-drivers mesa-libgallium dconf-service dconf-gsettings-backend gsettings-backend dbus dbus-x11 dbus-bin dbus-daemon dbus-user-session default-dbus-session-bus dbus-session-bus libpam-systemd systemd at-spi2-core xdg-desktop-portal xdg-desktop-portal-gtk xdg-utils gtk-update-icon-cache colord cups-client polkitd pkexec udev locales language-pack-gnome-it ubuntu-mono perl session-migration";
/// Un'app con le finestre parte da qui: la prima volta prepara gli elenchi che di solito fa l'installazione, poi dice
/// alle librerie come disegnare.
const AVVIA: &str = r#"#!/bin/sh
L=/usr/lib/x86_64-linux-gnu; d=$HOME/.cache/avvio-VERSIONE
if [ ! -e "$d/fatto" ]; then
  rm -rf "$HOME"/.cache/avvio-*; mkdir -p "$d/mime" "$HOME/.local/share" "$HOME/.config"
  for n in DOWNLOAD=Downloads DOCUMENTS=Documents MUSIC=Music PICTURES=Pictures VIDEOS=Videos; do mkdir -p "$HOME/${n#*=}"; echo "XDG_${n%=*}_DIR=\"\$HOME/${n#*=}\""; done > "$HOME/.config/user-dirs.dirs"
  [ ! -d /usr/share/glib-2.0/schemas ] || $L/glib-2.0/glib-compile-schemas --targetdir="$d" /usr/share/glib-2.0/schemas 2>/dev/null
  [ ! -x $L/gdk-pixbuf-2.0/gdk-pixbuf-query-loaders ] || $L/gdk-pixbuf-2.0/gdk-pixbuf-query-loaders > "$d/loaders.cache" 2>/dev/null
  [ ! -x /usr/bin/update-mime-database ] || { ln -s /usr/share/mime/packages "$d/mime/packages"; update-mime-database "$d/mime" 2>/dev/null; mv "$d/mime/mime.cache" "$d"; rm -rf "$d/mime"; mkdir "$d/mime"; mv "$d/mime.cache" "$d/mime"; }
  : > "$d/fatto"
fi
[ ! -e "$d/gschemas.compiled" ] || export GSETTINGS_SCHEMA_DIR="$d"
[ ! -s "$d/loaders.cache" ] || export GDK_PIXBUF_MODULE_FILE="$d/loaders.cache"
export XCURSOR_PATH=/usr/share/icons XCURSOR_THEME=haiku XDG_DATA_DIRS="$d:/usr/share" GSETTINGS_BACKEND=keyfile GIO_USE_VFS=local NO_AT_BRIDGE=1 GTK_CSD=0 GTK_A11Y=none
export DISPLAY=:0 LIBGL_ALWAYS_SOFTWARE=1 XAUTHORITY=$XDG_RUNTIME_DIR/xauth GDK_BACKEND=wayland GSK_RENDERER=cairo QT_QPA_PLATFORM=wayland QT_QUICK_BACKEND=software QT_WAYLAND_DISABLE_WINDOWDECORATION=1 SDL_VIDEODRIVER=wayland SDL_RENDER_DRIVER=software SAL_USE_VCLPLUGIN=gtk3
# Per aprire e salvare si chiede al sistema (cushion/src/dbus.rs).
export PULSE_SERVER="unix:$XDG_RUNTIME_DIR/pulse/native" DBUS_SESSION_BUS_ADDRESS="unix:path=$XDG_RUNTIME_DIR/bus" GTK_USE_PORTAL=1 GDK_DEBUG=portals QT_QPA_PLATFORMTHEME=xdgdesktopportal
# L'app intera è già chiusa: WebKit non deve farsi una sandbox sua.
export WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1 LD_PRELOAD=/usr/lib/haiku/hgtk.so
VECCHIE
# Solo l'anteprima di un file: niente finestre.
[ -z "$ANTEPRIMA" ] || { unset LD_PRELOAD DISPLAY DBUS_SESSION_BUS_ADDRESS GTK_USE_PORTAL QT_QPA_PLATFORMTHEME; export QT_QPA_PLATFORM=offscreen SAL_USE_VCLPLUGIN=svp; exec $ANTEPRIMA; }
exec "PROGRAMMA" OPZIONI"$@"
"#;

/// La finestra per i file delle app GTK 3 e l'immagine dei giochi SDL 2 (`apps/hgtk`), anche per i programmi a 32 bit.
const HGTK: [&[u8]; 2] = [include_bytes!("../../bin/hgtk-x86_64.so"), include_bytes!("../../bin/hgtk-i386.so")];
/// Dove stanno le librerie, a 64 e a 32 bit.
const CARTELLE: [&str; 2] = ["x86_64-linux-gnu", "i386-linux-gnu"];

/// Un file dell'app: byte già pronti, o dove trovarli.
pub enum Da {
    /// Pacchetto, percorso nel suo archivio.
    Deb(usize, Vec<u8>),
    /// Blocco di Flathub, dove comincia lì dentro.
    Blocco(usize, usize),
    /// Pacchetto che è uno ZIP, e il file lì dentro.
    Zip(usize, progetto::Chiuso),
    /// File grande di un AppImage.
    Disco(crate::appimage::Nodo),
    Byte(Vec<u8>),
}

pub struct File {
    pub da: Da,
    size: u64,
    sha256: [u8; 32],
    pub flags: u32,
    /// Chi viene prima fra quelli dello stesso pacchetto: i piccoli o, se è grande, chi arriva prima.
    turno: u64,
}

pub fn pronto(b: Vec<u8>, flags: u32) -> File {
    File { size: b.len() as u64, turno: b.len() as u64, sha256: Sha256::digest(&b).into(), flags, da: Da::Byte(b) }
}

/// Un membro del `.deb` (`control.tar.*`, `data.tar.*`), decompresso.
fn membro(deb: &[u8], nome: &[u8]) -> Res<Vec<u8>> {
    let (b, forma) = chiuso(deb, nome)?;
    sgonfia(b, forma).ok_or(ROTTO.into())
}

const ROTTO: &str = "Il pacchetto è rovinato, o non è un pacchetto Debian.";

/// Lo stesso, ancora compresso, e come.
fn chiuso<'a>(deb: &'a [u8], nome: &[u8]) -> Res<(&'a [u8], &'a str)> {
    let (n, b) = ar_find(deb, |n| n.starts_with(nome)).map_err(no(ROTTO))?;
    Ok((b, n.rsplit(|&c| c == b'.').next().and_then(|f| std::str::from_utf8(f).ok()).unwrap_or("")))
}

/// `b` che si decomprime mentre si legge.
fn flusso<'a>(b: &'a [u8], forma: &str) -> Option<Box<dyn Read + 'a>> {
    Some(match forma {
        "xz" => Box::new(lzma_rust2::XzReader::new(b, true)),
        "zst" => Box::new(ruzstd::decoding::StreamingDecoder::new(b).ok()?),
        _ => Box::new(std::io::Cursor::new(sgonfia(b, forma)?)),
    })
}

/// Un tar che passa e non si tiene: `f` riceve una voce per volta, e di un file enorme (non un programma) chi lo legge.
/// Dà quanto era lungo.
fn scorri(mut r: impl Read, mut f: impl FnMut(Entry, Option<&mut dyn Read>) -> Res<()>) -> Res<u64> {
    let (mut b, mut tot) = (Vec::new(), 0);
    loop {
        let k = b.len();
        r.by_ref().take(512).read_to_end(&mut b).map_err(no(ROTTO))?;
        let Some(h) = b.get(k..k + 512).filter(|h| h.iter().any(|&c| c != 0)) else { return Ok(tot) };
        let (len, tipo) = (u64::from_str_radix(String::from_utf8_lossy(&h[124..136]).trim_matches(['\0', ' ']), 8).map_err(no(ROTTO))?, h[156]);
        let resto = len.next_multiple_of(512);
        tot += 512 + resto;
        let letti = r.by_ref().take(resto.min(4)).read_to_end(&mut b).map_err(no(ROTTO))? as u64;
        let enorme = len > ENORME && matches!(tipo, 0 | b'0') && !b.ends_with(b"\x7fELF");
        let mut via = if enorme {
            // Per chi legge l'intestazione è vuoto: il contenuto arriva a parte.
            let capo = b.split_off(k + 512);
            b[k + 124..k + 136].copy_from_slice(b"00000000000\0");
            Some(std::io::Cursor::new(capo).chain(r.by_ref().take(len - letti)))
        } else {
            let n = r.by_ref().take(resto - letti).read_to_end(&mut b).map_err(no(ROTTO))? as u64;
            (n == resto - letti).then_some(()).ok_or(ROTTO)?;
            None
        };
        if matches!(tipo, b'L' | b'K') {
            continue; // il nome lungo della voce che viene dopo
        }
        let mut e = Ok(());
        tar_walk(&b, |v| e = f(v, via.as_mut().map(|v| v as &mut dyn Read))).map_err(no(ROTTO))?;
        e?;
        if let Some(mut v) = via {
            std::io::copy(&mut v, &mut std::io::sink()).map_err(no(ROTTO))?;
            (v.into_inner().1.limit() == 0).then_some(()).ok_or(ROTTO)?;
            std::io::copy(&mut r.by_ref().take(resto - len), &mut std::io::sink()).map_err(no(ROTTO))?;
        }
        b.clear();
    }
}

/// Decomprime `b`; `forma` è come finisce il nome del file.
pub fn sgonfia(b: &[u8], forma: &str) -> Option<Vec<u8>> {
    let mut v = Vec::new();
    match forma {
        "xz" | "zst" => _ = flusso(b, forma)?.take(TAR_MAX).read_to_end(&mut v).ok()?,
        "gz" => {
            // Intestazione gzip: 10 byte, e il nome se c'è.
            let h = b.get(..10).filter(|h| h.starts_with(b"\x1f\x8b") && h[3] & !8 == 0)?;
            let k = if h[3] & 8 != 0 { b[10..].iter().position(|&c| c == 0)? + 1 } else { 0 };
            v = miniz_oxide::inflate::decompress_to_vec_with_limit(&b[10 + k..], TAR_MAX as usize).ok()?;
        }
        "bz2" => v = haiku_scarta::bunzip(b, TAR_MAX as usize)?,
        "tar" => v = b.to_vec(),
        _ => return None,
    }
    Some(v)
}

/// Dove sta `p` nell'app, o niente se non serve a farla girare: manuali, traduzioni, servizi di sistema.
pub fn posto(p: &str) -> Option<String> {
    let p = if ["bin/", "sbin/", "lib/", "lib64/"].iter().any(|d| p.starts_with(d)) { format!("usr/{p}") } else { p.into() };
    const VIA: &[&str] = &[
        "usr/share/doc/", "usr/share/doc-base/", "usr/share/man/", "usr/share/info/", "usr/share/lintian/", "usr/share/bug/", "usr/share/menu/", "usr/share/help/", "usr/share/gtk-doc/", "usr/share/i18n/",
        "usr/share/bash-completion/", "usr/share/zsh/", "usr/share/fish/", "usr/share/icons/", "usr/share/pixmaps/", "usr/share/applications/", "usr/share/metainfo/", "usr/share/appdata/", "usr/share/polkit-1/",
        "usr/share/apport/", "usr/share/initramfs-tools/", "usr/lib/systemd/", "usr/lib/udev/", "usr/lib/tmpfiles.d/", "usr/lib/sysusers.d/", "usr/lib/debug/", "etc/init.d/", "etc/cron", "etc/logrotate.d/", "var/", "boot/",
    ];
    // Un percorso con un a capo o una barra al contrario non è di un pacchetto sano: il formato non lo ammette.
    if VIA.iter().any(|v| p.starts_with(v)) || p.contains('\\') || p.chars().any(char::is_control) {
        return None;
    }
    if let Some(l) = p.strip_prefix("usr/share/locale/") {
        return (l == "it" || l.starts_with("it/")).then_some(p);
    }
    // Tabelle dei vecchi alfabeti: restano quelle che si incontrano ancora.
    if let Some((_, g)) = p.split_once("/gconv/") {
        return ["gconv-modules", "ISO8859-1.", "ISO8859-15.", "CP1252.", "CP437.", "CP850.", "UTF-16.", "UTF-32.", "UTF-7."].iter().any(|k| g.starts_with(k)).then_some(p);
    }
    Some(p)
}

/// Un'icona di un tema, che le app con le finestre cercano da sé.
pub fn icona(p: &str) -> bool {
    (p.starts_with("usr/share/icons/") || p.starts_with("usr/share/pixmaps/")) && !p.ends_with("/icon-theme.cache") && !p.contains("/cursors/") && !p.contains(['\\', '\n'])
}

/// Un file che dice com'è l'app: scheda o icona.
pub fn da_scheda(n: &str, d: &[u8]) -> bool {
    n.starts_with("usr/share/applications/") || n.starts_with("usr/lib/menu/") || n.starts_with("usr/share/menu/") || (n.ends_with(".png") || n.ends_with(".svg") && n.contains("/apps/")) && d.len() <= 1 << 20
}

#[derive(Default)]
pub struct Fabbrica {
    pub file: BTreeMap<String, File>,
    pub debs: Vec<Vec<u8>>,
    /// L'AppImage, se viene da lì.
    disco: Option<crate::appimage::Disco>,
    /// Quali di questi, aperti, non stanno in memoria.
    grandi: BTreeSet<usize>,
    /// L'ultimo blocco aperto.
    aperto: Option<(usize, Vec<u8>)>,
    /// Interpreti chiamati dagli script.
    script: BTreeSet<&'static str>,
    /// Nomi alternativi chiesti dagli script: collegamento, file.
    alt: Vec<(String, String)>,
    /// Ha le finestre: servono anche le icone e le schede dei tipi di file.
    finestre: bool,
    /// Il programma è a 32 bit, e così le sue librerie.
    piccolo: bool,
    pub anteprime: Anteprime,
}

impl Fabbrica {
    /// Il blocco `k` di Flathub decompresso: il primo byte dice come (`x` xz, `z` deflate, 0 niente).
    pub fn blocco(&mut self, k: usize) -> Res<&[u8]> {
        if self.aperto.as_ref().is_none_or(|a| a.0 != k) {
            self.aperto = None;
            let b = &self.debs[k];
            let v = match b.first() {
                Some(0) => Some(b[1..].to_vec()),
                Some(b'x') => sgonfia(&b[1..], "xz"),
                Some(b'z') => miniz_oxide::inflate::decompress_to_vec_with_limit(&b[1..], TAR_MAX as usize).ok(),
                _ => None,
            };
            self.aperto = Some((k, v.ok_or("Un pezzo dell'app è rovinato.")?));
        }
        Ok(&self.aperto.as_ref().ok_or("")?.1)
    }

    /// Quello che c'è nel file `n`, che viene da Flathub.
    pub fn leggi(&mut self, n: &str) -> Res<Vec<u8>> {
        let f = self.file.get(n).ok_or("Un pezzo dell'app è rovinato.")?;
        let size = f.size as usize;
        match &f.da {
            Da::Byte(b) => Ok(b.clone()),
            &Da::Blocco(k, da) => Ok(self.blocco(k)?[da..da + size].to_vec()),
            Da::Zip(k, f) => f.apri(&self.debs[*k]).ok_or(ROTTO.into()),
            Da::Deb(..) | Da::Disco(_) => Err("Un pezzo dell'app è rovinato.".into()),
        }
    }

    /// Un file che sta nel blocco `k`, da `da`.
    pub fn pezzo(&mut self, nome: String, k: usize, da: usize, size: usize, flags: u32, sha256: [u8; 32]) {
        self.file.insert(nome, File { da: Da::Blocco(k, da), size: size as u64, turno: size as u64, sha256, flags });
    }

    /// Sceglie l'icona fra quelle in `fuori`, e il nome: quello della scheda, se si può scrivere; quello di un'app del
    /// sistema (`HAIKU_NOMI`) no. Dà il nome e la riga dell'icona.
    pub fn vesti(&mut self, fuori: &[(String, Vec<u8>)], scheda: Option<String>, nome: &str) -> (String, String) {
        let mut icona = String::new();
        let png = fuori.iter().filter_map(|(n, b)| Some((lato(b).filter(|_| n.contains("/apps/") || n.contains("/pixmaps/"))?, b))).min_by_key(|x| x.0.abs_diff(256));
        // Una PNG piccola è peggio del disegno.
        let svg = || fuori.iter().find(|(n, _)| n.ends_with(".svg") && !n.contains("symbolic")).map(|f| ("svg", &f.1));
        if let Some((e, b)) = png.filter(|p| p.0 >= 128).map(|p| ("png", p.1)).or_else(svg).or(png.map(|p| ("png", p.1))) {
            self.file.insert(format!("icona.{e}"), pronto(b.clone(), 0));
            icona = format!("icon = \"icona.{e}\"\n");
        }
        let sistema = std::env::var("HAIKU_NOMI").unwrap_or_default();
        let mut come = scheda.filter(|n| !n.is_empty() && n.len() < 50 && !n.contains(['"', '\\', '/', '#']) && !n.starts_with('.')).unwrap_or_else(|| nome[..1].to_uppercase() + &nome[1..]);
        if sistema.split(';').any(|s| s == come.to_lowercase()) {
            come += " per Linux";
        }
        (come, icona)
    }

    /// Mette la partenza di un'app con le finestre, che poi apre `cosa`; `anche` sono righe sue. Dà dove sta.
    pub fn avvia(&mut self, cosa: &str, opzioni: &str, versione: &str, anche: &str) -> String {
        let s = AVVIA.replace(CARTELLE[0], CARTELLE[self.piccolo as usize]).replace("VECCHIE\n", anche).replace("VERSIONE", versione).replace("PROGRAMMA", cosa).replace("OPZIONI", opzioni);
        self.file.insert("usr/lib/haiku/avvia".into(), pronto(s.into(), EXEC));
        self.file.insert("usr/lib/haiku/hgtk.so".into(), pronto(HGTK[self.piccolo as usize].into(), 0));
        // L'app intera è già chiusa: chi si vuole chiudere da solo (`bwrap`), come chi legge le immagini di GTK, parte e basta.
        self.file.insert("usr/bin/bwrap".into(), pronto(BWRAP.into(), EXEC));
        "usr/lib/haiku/avvia".into()
    }

    /// Aggiunge i file di un `.deb`, tutti o `solo` quelli di una cartella. Dà quelli lasciati fuori che dicono com'è
    /// l'app (icona, scheda).
    fn metti(&mut self, deb: Vec<u8>, solo: &str) -> Res<Vec<(String, Vec<u8>)>> {
        let finestre = self.finestre;
        let posto = |p: &str| posto(p).or_else(|| (finestre && icona(p)).then(|| p.into())).filter(|p| p.starts_with(solo));
        let (k, (tar, forma), mut fuori, mut turno) = (self.debs.len(), chiuso(&deb, b"data.tar")?, Vec::new(), 0);
        let s = |b: &[u8]| String::from_utf8(b.to_vec()).ok();
        let mut hard = Vec::new();
        let lungo = scorri(flusso(tar, forma).ok_or(ROTTO)?, |e, enorme| Ok(match e {
            Entry::Dir(_) => {}
            Entry::File(p, d) => {
                turno += 1;
                let Some(n) = s(p) else { return Ok(()) };
                if let Some(r) = enorme {
                    let mut h = Sha256::new();
                    let size = std::io::copy(r, &mut h).map_err(no(ROTTO))?;
                    if let Some(n) = posto(&n) {
                        self.file.insert(n, File { da: Da::Deb(k, p.into()), size, turno, sha256: h.finalize().into(), flags: 0 });
                    }
                    return Ok(());
                }
                if finestre && da_scheda(&n, d) {
                    fuori.push((n.clone(), d.to_vec()));
                }
                if anteprime::serve(&n) {
                    self.anteprime.nota(&n, d);
                }
                if let Some(n) = posto(&n) {
                    let exec = d.starts_with(b"\x7fELF") || d.starts_with(b"#!");
                    // SDL carica OpenGL quando il gioco glielo chiede: nessun pacchetto lo dice.
                    let ha = |s: &[u8]| d.windows(s.len()).any(|w| w == s);
                    if finestre && (k == 0 || !n.rsplit('/').next().unwrap_or("").starts_with("lib")) && d.starts_with(b"\x7fELF") && [&b"SDL_GL_CreateContext\0"[..], b"libGL.so.1\0", b"libvulkan.so.1\0"].into_iter().any(ha) {
                        self.script.insert(TRE);
                    }
                    if finestre && k == 0 && d.starts_with(b"\x7fELF") && [&b"libX11.so.6\0"[..], b"libxcb.so.1\0", b"QT_QPA_PLATFORM\0"].into_iter().any(ha) {
                        self.script.insert(XWAYLAND);
                    }
                    // Un comando che è uno script conta sui comandi veri, non su quelli ridotti di BusyBox.
                    if k == 0 && finestre && (n.starts_with("usr/bin/") || n.starts_with("usr/games/")) && d.starts_with(b"#!") && d[..d.len().min(20)].windows(2).any(|w| w == b"sh") {
                        self.script.insert("mktemp");
                    }
                    self.interpreti(d, 2); // chi vuole Python in un pacchetto Debian lo dichiara
                    self.file.insert(n, File { da: Da::Deb(k, p.into()), size: d.len() as u64, turno, sha256: Sha256::digest(d).into(), flags: if exec { EXEC } else { 0 } });
                } else if da_scheda(&n, d) {
                    fuori.push((n, d.to_vec()));
                }
            }
            Entry::Link(p, to) => {
                if let Some(n) = s(p).and_then(|n| posto(&n)) {
                    self.file.insert(n, pronto(to.into(), LINK));
                }
            }
            Entry::Hard(p, to) => hard.extend(s(p).and_then(|n| posto(&n)).zip(s(to).and_then(|n| posto(&n)))),
        }))?;
        if lungo > GRANDE {
            self.grandi.insert(k);
        } else {
            self.file.values_mut().filter(|f| matches!(f.da, Da::Deb(i, _) if i == k)).for_each(|f| f.turno = f.size);
        }
        for (n, to) in hard {
            if let Some(File { da: Da::Deb(k, p), size, sha256, flags, turno }) = self.file.get(&to) {
                let f = File { da: Da::Deb(*k, p.clone()), size: *size, sha256: *sha256, flags: *flags, turno: *turno };
                self.file.insert(n, f);
            }
        }
        let _ = tar_walk(&membro(&deb, b"control.tar")?, |e| {
            if let Entry::File(b"postinst", d) = e {
                self.alternative(&String::from_utf8_lossy(d));
            }
        });
        self.debs.push(deb);
        Ok(fuori)
    }

    /// I file di un progetto: valgono come il primo pacchetto. I comandi sono collegamenti in `usr/bin`. Dà quelli
    /// lasciati fuori, come `metti`.
    fn progetto(&mut self, p: Progetto) -> Vec<(String, Vec<u8>)> {
        let mut fuori = Vec::new();
        for (n, b, f) in p.pezzi {
            if anteprime::serve(&n) {
                self.anteprime.nota(&n, &b);
            }
            if self.finestre && da_scheda(&n, &b) {
                fuori.push((n.clone(), b.clone()));
            }
            if let Some(n) = posto(&n).or_else(|| (self.finestre && icona(&n)).then_some(n.clone())) {
                self.interpreti(&b, 3);
                self.file.insert(n, pronto(b, f));
            } else if da_scheda(&n, &b) {
                fuori.push((n, b));
            }
        }
        for (n, d, flags) in p.lontani {
            if let Some(n) = posto(&n) {
                self.file.insert(n, File { size: d.len as u64, turno: d.len as u64, sha256: d.sha256, flags, da: Da::Disco(d) });
            }
        }
        self.disco = p.disco;
        p.comandi.iter().for_each(|(c, a)| self.link(&format!("usr/bin/{c}"), &format!("/{a}")));
        self.alternative(&p.dopo);
        self.debs.push(Vec::new());
        fuori
    }

    /// I file di uno ZIP, dove dice `dove`. Restano chiusi finché non si scrive l'app.
    pub fn zip(&mut self, b: Vec<u8>, dove: impl Fn(&str) -> Option<String>) -> Res<()> {
        for f in progetto::indice(&b).ok_or(ROTTO)? {
            let Some(n) = dove(&f.nome).filter(|n| haiku_pkg::safe_path(n.as_bytes()).is_ok()) else { continue };
            let d = f.apri(&b).ok_or(ROTTO)?;
            let file = match f.link {
                true => pronto(d, LINK),
                _ => File { size: d.len() as u64, turno: d.len() as u64, sha256: Sha256::digest(&d).into(), flags: if d.starts_with(b"\x7fELF") || d.starts_with(b"#!") { EXEC } else { 0 }, da: Da::Zip(self.debs.len(), f) },
            };
            self.file.insert(n, file);
        }
        self.debs.push(b);
        Ok(())
    }

    /// I file di un `.deb`, uno alla volta, per usarlo adesso (`cantiere`); in `alt` i nomi alternativi, in
    /// `librerie` che pacchetto porta ogni libreria.
    pub fn stendi(deb: &[u8], alt: &mut Vec<(String, String)>, librerie: &mut BTreeMap<String, String>, mut f: impl FnMut(&str, &[u8], u32) -> Res<()>) -> Res<()> {
        let mut e = Ok(());
        progetto::archivio(&membro(deb, b"data.tar")?, |n, d, k| {
            if let (Some(p), Ok(())) = (posto(n), &e) {
                e = f(&p, d, if k == LINK { LINK } else if d.starts_with(b"\x7fELF") || d.starts_with(b"#!") { EXEC } else { 0 });
            }
        }).ok_or("Il pacchetto è rovinato.")?;
        e?;
        let mut io = Fabbrica::default();
        progetto::archivio(&membro(deb, b"control.tar")?, |n, d, _| match n {
            "postinst" => io.alternative(&String::from_utf8_lossy(d)),
            // `libncursesw 6 libncursesw6 (>= 6)`
            "shlibs" => librerie.extend(String::from_utf8_lossy(d).lines().filter(|l| !l.starts_with("udeb:")).filter_map(|l| {
                let w: Vec<&str> = l.split_whitespace().filter(|w| !w.ends_with(':')).collect();
                Some((format!("{}.so.{}", w.first()?, w.get(1)?), w.get(2)?.to_string()))
            })),
            _ => {}
        }).ok_or("Il pacchetto è rovinato.")?;
        alt.extend(io.alt);
        Ok(())
    }

    /// Segna gli interpreti, fra i primi `n`, che servono allo script `d`.
    fn interpreti(&mut self, d: &[u8], n: usize) {
        if d.starts_with(b"#!") {
            let riga = String::from_utf8_lossy(&d[..d.len().min(80)]).lines().next().unwrap_or("").to_string();
            self.script.extend(INTERPRETI.iter().take(n).map(|i| i.0).filter(|i| riga.split(['/', ' ']).any(|w| w == *i)));
        }
    }

    /// `update-alternatives --install /usr/bin/vi vi /usr/bin/vim.tiny 15 --slave ...`: quelli scritti per esteso o con variabili semplici (`ver=1.16`).
    fn alternative(&mut self, script: &str) {
        let script = script.replace("\\\n", " ");
        let var: Vec<(&str, &str)> = script.lines().filter_map(|l| l.trim().split_once('=')).filter(|(k, v)| !v.is_empty() && k.bytes().chain(v.bytes()).all(|c| c.is_ascii_alphanumeric() || b"_.-/".contains(&c))).collect();
        // `ucf --three-way "/usr/lib/x.conf" "/etc/x.conf"`: un file da copiare fra le impostazioni.
        self.alt.extend(script.lines().filter_map(|l| {
            let mut w = l.trim().strip_prefix("ucf ")?.split_whitespace().filter(|w| !w.starts_with('-')).map(|w| w.trim_matches('"').strip_prefix('/').filter(|w| !w.contains('$')));
            let (a, l) = (w.next()??, w.next()??);
            Some((l.into(), a.into()))
        }));
        for l in script.lines().filter(|l| l.contains("alternatives")) {
            let l = var.iter().fold(l.to_string(), |l, (k, v)| l.replace(&format!("${{{k}}}"), v).replace(&format!("${k}"), v));
            let w: Vec<&str> = l.split_whitespace().collect();
            for (i, _) in w.iter().enumerate().filter(|x| matches!(*x.1, "--install" | "--slave")) {
                if let Some([link, _, to]) = w.get(i + 1..i + 4) {
                    if link.starts_with('/') && to.starts_with('/') && !l.contains('$') {
                        self.alt.push((link[1..].into(), to[1..].into()));
                    }
                }
            }
        }
    }

    pub fn link(&mut self, da: &str, a: &str) {
        if let (Some(da), true) = (posto(da), haiku_pkg::safe_path(da.as_bytes()).is_ok()) {
            self.file.entry(da).or_insert_with(|| pronto(a.into(), LINK));
        }
    }

    /// Quello che gli script d'installazione avrebbero fatto.
    fn rifinisci(&mut self) {
        for (l, a) in std::mem::take(&mut self.alt) {
            if self.file.contains_key(&a) {
                self.link(&l, &format!("/{a}"));
            }
        }
        if self.file.contains_key("usr/bin/busybox") {
            BASE.split(' ').for_each(|c| self.link(&format!("usr/bin/{c}"), "busybox"));
        }
        // Il caricatore di prima di glibc, ricompilato nel 2005, inciampa in un segno che non conosce (`DT_RELCOUNT`); e senza un elenco
        // delle librerie si lamenta a ogni avvio.
        const LD1: &str = "usr/lib/ld-linux.so.1.9.11";
        if let Some(Da::Deb(k, p)) = self.file.get(LD1).map(|f| &f.da) {
            let mut ld = Vec::new();
            let _ = tar_walk(&membro(&self.debs[*k], b"data.tar").unwrap_or_default(), |e| match e {
                Entry::File(q, d) if q == &p[..] => ld = d.to_vec(),
                _ => {}
            });
            if let Some(i) = ld.windows(8).position(|w| w == b"\xFA\xFF\xFF\x6F\x0E\0\0\0") {
                ld[i..i + 4].fill(0);
            }
            self.file.insert(LD1.into(), pronto(ld, EXEC));
            self.file.insert("etc/ld.so.cache".into(), pronto(b"ld.so-1.7.0\0\0\0\0\0".to_vec(), 0));
        }
        // Tutti i certificati in un file, dove li cercano curl, OpenSSL e gli altri.
        let mut ca = Vec::new();
        for (k, deb) in self.debs.iter().enumerate() {
            if self.file.iter().any(|f| f.0.starts_with("usr/share/ca-certificates/") && matches!(&f.1.da, Da::Deb(i, _) if *i == k)) {
                let tar = membro(deb, b"data.tar").unwrap_or_default();
                let _ = tar_walk(&tar, |e| match e {
                    Entry::File(p, d) if p.starts_with(b"usr/share/ca-certificates/") => ca.extend([d, b"\n"].concat()),
                    _ => {}
                });
            }
        }
        if !ca.is_empty() {
            let java = di_java(&ca);
            self.file.retain(|n, _| !n.starts_with("usr/share/ca-certificates/"));
            self.file.insert("etc/ssl/certs/ca-certificates.crt".into(), pronto(ca, 0));
            self.link("usr/lib/ssl/cert.pem", "/etc/ssl/certs/ca-certificates.crt");
            if self.file.keys().any(|n| n.starts_with("usr/lib/jvm/")) {
                self.file.insert("etc/ssl/certs/java/cacerts".into(), pronto(java, 0));
            }
        }
    }

    /// Le righe del manifest coi file che l'app apre, e quelli di cui sa fare l'anteprima.
    pub fn righe_file(&self, fuori: &[(String, Vec<u8>)]) -> String {
        let schede: Vec<_> = fuori.iter().filter(|f| f.0.ends_with(".desktop")).map(|f| String::from_utf8_lossy(&f.1)).collect();
        self.anteprime.apre(schede.iter().map(|s| &s[..])) + &self.anteprime.riga(|c| match c.strip_prefix('/') {
            Some(c) => self.file.contains_key(c),
            _ => ["usr/bin", "usr/games", "app/bin"].iter().any(|d| self.file.contains_key(&format!("{d}/{c}"))),
        })
    }

    /// Comandi che `k` (il numero di un pacchetto) porta.
    fn comandi(&self, k: usize) -> BTreeSet<String> {
        // I file di un progetto sono già pronti, e contano come il primo pacchetto.
        let suo = |n: &str| self.file.get(n).is_some_and(|f| f.flags == EXEC && match f.da { Da::Deb(i, _) => i == k, Da::Byte(_) => k == 0, _ => false });
        self.file.iter().filter_map(|(n, f)| {
            let (d, c) = n.rsplit_once('/')?;
            // Un collegamento conta se porta, qui dentro, a un programma dello stesso pacchetto.
            let mut to = n.clone();
            for _ in 0..4 {
                if let Some(File { da: Da::Byte(b), flags: LINK, .. }) = self.file.get(&to) {
                    let b = String::from_utf8_lossy(b);
                    to = b.strip_prefix('/').map_or_else(|| format!("{}/{b}", to.rsplit_once('/').map_or("", |x| x.0)), String::from);
                    while let Some(i) = to.find("/../") {
                        to.replace_range(to[..i].rfind('/').map_or(0, |k| k + 1)..i + 4, "");
                    }
                }
            }
            let ok = ["usr/bin", "usr/sbin", "usr/games"].contains(&d) && f.flags != 0 && suo(&to) && !c.contains(['"', ',', ' ', '#']);
            ok.then(|| n.strip_prefix("usr/bin/").unwrap_or(n).to_string())
        }).collect()
    }

    /// Scrive l'app sull'uscita: prima il capo, poi i file, ogni pacchetto decompresso una volta sola.
    pub fn scrivi(mut self, manifest: &str) -> Res<()> {
        let ordine = |f: &File| match &f.da { Da::Byte(_) | Da::Disco(_) => 0, Da::Deb(k, _) | Da::Blocco(k, _) | Da::Zip(k, _) => k + 1 };
        let mut nomi: Vec<String> = self.file.keys().cloned().collect();
        // I piccoli vicini, poi i grandi: gli spazi vuoti per allineare sono pochi.
        nomi.sort_by_key(|n| (ordine(&self.file[n]), self.file[n].turno));
        let mut voci: Vec<Voce> = nomi.iter().map(|n| { let f = &self.file[n]; Voce { path: n.clone(), at: 0, size: f.size, sha256: f.sha256, flags: f.flags } }).collect();
        let (capo, fine) = Capo::build(manifest, &mut voci).map_err(no("L'app è troppo grande."))?;
        let mut o = std::io::BufWriter::with_capacity(1 << 18, std::io::stdout().lock());
        let e = |_| "L'app non si è potuta scrivere.".to_string();
        o.write_all(&capo).map_err(e)?;
        let (mut qui, mut aperto) = (capo.len() as u64, (usize::MAX, Vec::new(), BTreeMap::new()));
        // Un file al suo posto, dopo lo spazio vuoto che lo allinea.
        let mut metti = |v: &Voce, d: &mut dyn Read| {
            std::io::copy(&mut std::io::repeat(0).take(v.at - qui), &mut o).map_err(e)?;
            let n = std::io::copy(d, &mut o).map_err(e)?;
            qui = v.at + v.size;
            passo(70 + 30 * qui / fine.max(1), "Metto insieme l'app");
            if n == v.size { Ok(()) } else { Err(ROTTO.to_string()) }
        };
        let mut voci = voci.iter().filter(|v| v.size > 0).peekable();
        while let Some(v) = voci.next() {
            match &self.file[&v.path].da {
                Da::Byte(b) => metti(v, &mut &b[..])?,
                Da::Disco(f) => metti(v, &mut &self.disco.as_mut().and_then(|d| d.file(f)).ok_or(ROTTO)?[..])?,
                Da::Zip(k, f) => {
                    metti(v, &mut &f.apri(&self.debs[*k]).ok_or(ROTTO)?[..])?;
                    if voci.peek().is_none_or(|v| !matches!(self.file[&v.path].da, Da::Zip(i, _) if i == *k)) {
                        self.debs[*k] = Vec::new();
                    }
                }
                &Da::Blocco(k, da) => metti(v, &mut self.blocco(k)?.get(da..da + v.size as usize).ok_or("")?)?,
                &Da::Deb(k, _) if self.grandi.contains(&k) => {
                    // Passa una volta sola, e i suoi file sono in fila come arrivano.
                    let (mut ora, mut turno) = (Some(v), 0);
                    let (tar, forma) = chiuso(&self.debs[k], b"data.tar")?;
                    scorri(flusso(tar, forma).ok_or(ROTTO)?, |e, mut enorme| {
                        let Entry::File(_, mut d) = e else { return Ok(()) };
                        turno += 1;
                        while let Some(v) = ora.filter(|v| self.file[&v.path].turno == turno) {
                            match &mut enorme { Some(r) => metti(v, r)?, None => metti(v, &mut d)? }
                            ora = voci.next_if(|v| matches!(self.file[&v.path].da, Da::Deb(i, _) if i == k));
                        }
                        Ok(())
                    })?;
                    if ora.is_some() {
                        return Err(ROTTO.into());
                    }
                    self.debs[k] = Vec::new();
                }
                Da::Deb(k, p) => {
                    if aperto.0 != *k {
                        aperto = (*k, Vec::new(), BTreeMap::new());
                        aperto.1 = membro(&self.debs[*k], b"data.tar")?;
                        self.debs[*k] = Vec::new();
                        let base = aperto.1.as_ptr() as usize;
                        let m = &mut aperto.2;
                        let _ = tar_walk(&aperto.1, |e| if let Entry::File(p, d) = e {
                            m.insert(p.to_vec(), d.as_ptr() as usize - base..d.as_ptr() as usize - base + d.len());
                        });
                    }
                    let r = aperto.2.get(p).cloned().ok_or("Il pacchetto è rovinato.")?;
                    metti(v, &mut &aperto.1[r])?;
                }
            }
        }
        o.flush().map_err(e)
    }
}

/// Tre numeri dalla versione Debian: `1:3.4.2-4build1` è `3.4.2`.
pub fn versione(v: &str) -> String {
    let v = v.split_once(':').map_or(v, |x| x.1);
    let v = v.split(['-', '+', '~']).next().unwrap_or("");
    let mut n = v.split(|c: char| !c.is_ascii_digit()).filter(|x| !x.is_empty()).map(|x| x.parse::<u64>().unwrap_or(0).min(65535));
    format!("{}.{}.{}", n.next().unwrap_or(0), n.next().unwrap_or(0), n.next().unwrap_or(0))
}

/// Gli stessi certificati come li vuole Java (JKS): di solito li prepara un programma suo, all'installazione.
fn di_java(pem: &[u8]) -> Vec<u8> {
    let t = String::from_utf8_lossy(pem);
    let der: Vec<Vec<u8>> = t.split("-----BEGIN CERTIFICATE-----").skip(1).filter_map(|c| Some(catalogo::base64(c.split_once("-----END")?.0.bytes()))).collect();
    let corto = |s: &str| [&(s.len() as u16).to_be_bytes(), s.as_bytes()].concat();
    let mut v = [0xFEED_FEEDu32, 2, der.len() as u32].map(u32::to_be_bytes).concat();
    for (i, d) in der.iter().enumerate() {
        v.extend([&2u32.to_be_bytes()[..], &corto(&format!("ca{i}")), &[0; 8], &corto("X.509"), &(d.len() as u32).to_be_bytes(), d].concat());
    }
    let sigillo = sha1::Sha1::new().chain_update("changeit".encode_utf16().flat_map(u16::to_be_bytes).collect::<Vec<_>>()).chain_update("Mighty Aphrodite").chain_update(&v).finalize();
    v.extend(&sigillo[..]);
    v
}

/// I primi quattro byte di un file, o niente.
fn primi(f: &str) -> [u8; 4] {
    let mut b = [0; 4];
    let _ = std::fs::File::open(f).and_then(|mut f| f.read_exact(&mut b));
    b
}

/// Lato di una PNG quadrata.
fn lato(b: &[u8]) -> Option<u32> {
    let n = |o: usize| Some(u32::from_be_bytes(b.get(o..o + 4)?.try_into().ok()?));
    (b.starts_with(b"\x89PNG")).then(|| n(16))?.filter(|w| Some(*w) == n(20) && (16..=512).contains(w))
}

/// Dice cosa installerebbe; falso se la persona non vuole.
pub fn presenta(chiedi: bool, riga: String) -> Res<bool> {
    let _ = writeln!(std::io::stderr(), "#{riga}");
    let mut r = String::new();
    if chiedi {
        std::io::stdin().read_line(&mut r).map_err(no("Nessuna risposta."))?;
    }
    Ok(!chiedi || r.trim() == "s")
}

pub fn fai(cosa: &str, chiedi: bool) -> Res<()> {
    let mut cat = Catalogo::default();
    let cosa = if steam::suo(cosa) { "steam" } else { cosa };
    if let Some(id) = flatpak::nome(cosa) {
        return if flatpak::fai(&mut cat, &id, chiedi)? { Ok(()) } else { Err(format!("«{id}» su Flathub non c'è.")) };
    }
    // Il link di un progetto, un file della persona, o un nome da cercare in Ubuntu.
    let link = progetto::link(cosa);
    let file = |est: &str| cosa.to_ascii_lowercase().ends_with(est);
    let script = link.is_none() && crate::script::suo(cosa);
    let shell = link.is_none() && (file(".sh") || file(".run"));
    // Un archivio con dentro un programma, o il programma da solo.
    let sciolto = link.is_none() && ([".tgz", ".txz", ".tar"].iter().any(|e| file(e)) || cosa.to_ascii_lowercase().contains(".tar.") || cosa.starts_with('/') && primi(cosa) == *b"\x7fELF" && !file(".appimage"));
    let suo = script || shell || sciolto || link.is_none() && [".deb", ".rpm", ".appimage"].iter().any(|e| file(e));
    let base = cosa.rsplit('/').next().unwrap_or(cosa);
    let da_dove = link.as_ref().map_or(if suo { base.into() } else { String::new() }, |l| format!("github.com/{}/{}", l.0, l.1));
    let mut presentata = false;
    let leggi = || std::fs::read(cosa).map_err(no("Il file non si legge."));
    let mut zip = Vec::new();
    let trovato = match link {
        Some(l) => Some(progetto::prendi(&mut cat.rete, l)?),
        None if cosa == "steam" => {
            let (p, v) = steam::leggi(&mut cat.rete)?;
            zip = v;
            Some(Trovato::Pronto(p))
        }
        None if script => Some(Trovato::Pronto(crate::script::apri(base, leggi()?)?)),
        None if sciolto => Some(progetto::da_file(base, leggi()?)?),
        None if file(".rpm") => Some(Trovato::Pronto(crate::rpm::apri(&leggi()?)?)),
        None if file(".appimage") => Some(Trovato::Pronto(crate::appimage::apri(base, leggi()?)?)),
        None if shell => {
            let b = leggi()?;
            Some(if crate::script::installa(&b) {
                let (p, src) = crate::cantiere::installer(base, b);
                Trovato::Sorgenti(p, src, Come::Script)
            } else {
                Trovato::Pronto(crate::script::apri(base, b)?)
            })
        }
        None => None,
    };
    let mut prog = match trovato {
        None => None,
        Some(Trovato::Pronto(p)) => Some(p),
        Some(Trovato::Sorgenti(p, src, come)) => {
            cat.leggi("main")?;
            let c = Cantiere::nuovo(&mut cat, p, src, come)?;
            let (pezzi, peso) = c.peso(&cat);
            if !presenta(chiedi, format!("{}\t{}\t{pezzi}\t{peso}\t{da_dove}\t{}\t{}", if c.p.nome.is_empty() { base } else { &c.p.nome }, c.p.versione, come.nome(), c.p.cosa))? {
                return Ok(());
            }
            presentata = true;
            let p = match c.costruisci(&mut cat) {
                Err(e) if e == crate::cantiere::NIENTE => crate::script::apri(base, leggi()?)?,
                p => p?,
            };
            crate::GIA.store(60, std::sync::atomic::Ordering::Relaxed);
            Some(p)
        }
    };
    let locale = match prog.as_mut().and_then(|p| p.deb.take()) {
        None if prog.is_none() && file(".deb") => Some(leggi()?),
        d => d,
    };
    let (mut fab, mut fuori, progetto, si_sa) = (Fabbrica::default(), Vec::new(), prog.is_some(), prog.as_ref().and_then(|p| p.finestre));
    let (mut piccolo, mut uguali) = (false, Vec::new());
    let (nome, p): (String, Pacchetto) = match (&locale, prog) {
        (None, Some(p)) => {
            cat.leggi("main")?;
            // Le librerie che nei suoi file non ci sono.
            let mut serve = String::new();
            piccolo = progetto::elfi(&p.pezzi).iter().any(|e| e.piccolo);
            if piccolo {
                (serve, uguali) = progetto::a_32_bit(&mut cat, &p.librerie)?;
            }
            for l in p.librerie.iter().filter(|_| !piccolo) {
                let v = [vec![l.clone()], progetto::di_ubuntu(l)].concat();
                if !v.iter().any(|n| cat.p.contains_key(n)) {
                    cat.leggi("universe")?;
                }
                let n = v.iter().find(|n| cat.p.contains_key(*n)).ok_or_else(|| format!("Le serve la libreria {l}, che in Ubuntu 24.04 non c'è."))?;
                serve += &format!("{n},");
            }
            if shell && p.anche.iter().any(|n| !cat.p.contains_key(n)) {
                cat.leggi("universe")?;
            }
            p.anche.iter().filter(|n| cat.p.contains_key(*n)).for_each(|n| serve += &format!("{n},"));
            let (nome, versione, cosa) = (p.nome.clone(), p.versione.clone(), p.cosa.clone());
            fuori = fab.progetto(p);
            (nome, Pacchetto { versione, serve, suoi: Vec::new(), media: false, offre: String::new(), file: String::new(), byte: 0, sha: String::new(), cosa })
        }
        (Some(b), _) => {
            let t = membro(b, b"control.tar")?;
            let mut c = None;
            tar_walk(&t, |e| if let Entry::File(b"control", d) = e {
                c = Some(String::from_utf8_lossy(d).lines().map(String::from).collect::<Vec<_>>());
            }).map_err(no("Il pacchetto è rovinato."))?;
            let c = c.ok_or("Nel pacchetto manca la scheda.")?;
            let arch = c.iter().find_map(|l| l.strip_prefix("Architecture: ")).unwrap_or("").trim();
            if !matches!(arch, "amd64" | "all" | "i386") {
                return Err(format!("È per un altro tipo di computer ({arch}): ne serve uno per amd64."));
            }
            piccolo = arch == "i386";
            cat.leggi("main")?;
            catalogo::scheda(&c, piccolo).ok_or("Nel pacchetto manca il nome.")?
        }
        (None, None) if cosa.ends_with(I386) => {
            piccolo = true;
            let p = cat.a_ritroso(1, |cat| cat.p.remove(cosa).ok_or_else(|| format!("«{cosa}» non c'è fra i programmi a 32 bit di Ubuntu.")))?;
            (cosa.into(), p)
        }
        (None, None) => {
            cat.leggi("main")?;
            if !cat.p.contains_key(cosa) {
                cat.leggi("universe")?;
            }
            // `1:1snap1-0ubuntu5`: il pacchetto c'è, ma dentro ha solo l'invito a prendere lo snap.
            let Some(p) = cat.p.remove(cosa).filter(|p| !p.versione.contains("snap1-")) else {
                return if flatpak::fai(&mut cat, cosa, chiedi)? { Ok(()) } else { Err(format!("«{cosa}» non c'è né fra i programmi di Ubuntu 24.04 né su Flathub.")) };
            };
            (cosa.into(), p)
        }
    };
    passo(16, "Guardo di cosa ha bisogno");
    if piccolo && cat.piccoli.is_none() {
        cat.a_ritroso(0, |cat| cat.dipendenze(&[], &p.serve, &[nome.clone()]))?;
    }
    let mut resto = cat.dipendenze(&[], &p.serve, &[nome.clone()])?;
    let ha = |r: &[String], n: &str| r.iter().map(|r| r.trim_end_matches(I386)).any(|r| r.strip_suffix("t64").unwrap_or(r) == n);
    // I nomi per questo programma; a 32 bit solo quelli che ci sono.
    let mie = |c: &Catalogo, s: &str| if piccolo { a_32(s).split(',').filter(|n| c.p.contains_key(*n)).collect::<Vec<_>>().join(",") } else { s.to_string() };
    // Un AppImage può portarsele dentro.
    let x11 = X11.iter().any(|f| ha(&resto, f)) || fab.file.keys().any(|n| n.starts_with("opt/") && ["/libX11.so.6", "/libxcb.so.1"].iter().any(|l| n.ends_with(l)));
    // Le librerie di Wayland arrivano anche con quelle di X11: contano se le vuole l'app.
    let mut sue: Vec<&str> = FINESTRE.iter().filter(|f| ha(&resto, f.0) && (f.0 != "libwayland-client0" || p.serve.contains(f.0))).map(|f| f.1).collect();
    // Le librerie del 2018 parlano un Wayland che non c'è più.
    let vecchie = x11 && (sue.is_empty() || cat.piccoli > Some(0));
    if vecchie {
        sue.push("");
    }
    let serve = |s: &str| p.serve.split([',', '|']).any(|d| catalogo::nome(d).trim_end_matches(I386).trim_end_matches("t64") == s);
    // Le usa lui o una libreria fatta per quello (`cheese`), non chi le nomina e basta (GTK).
    let tre_d = !sue.is_empty() && TRE_D.iter().any(|g| serve(g) || (g.contains("clutter") || g.contains("sdl1")) && ha(&resto, g));
    let vulkan = tre_d && serve("libvulkan1");
    let mesa = |s: &str| tre_d && (s != "mesa-vulkan-drivers" || vulkan) && MESA.split(',').any(|m| m == s);
    let senza: Vec<String> = if sue.is_empty() { Vec::new() } else { SENZA.split(' ').filter(|s| !serve(s) && !mesa(s)).flat_map(|s| [s.into(), a_32(s)]).collect() };
    let gia = |r: &[String]| [r, &[nome.clone()], &senza].concat();
    if !sue.is_empty() {
        fab.finestre = true;
        // SDL di una volta non parte senza, e nessun pacchetto lo dice: c'era sempre.
        sue.extend(piccolo.then_some("libudev1"));
        let sue = mie(&cat, &sue.join(","));
        resto = cat.dipendenze(&[], &format!("{},{sue}", p.serve), &gia(&[]))?;
    }
    let suoi: Vec<&str> = p.suoi.iter().filter(|n| cat.p.contains_key(*n)).map(|n| &n[..]).collect();
    resto.extend(cat.dipendenze(&[], &suoi.join(","), &gia(&resto))?);
    resto.extend(cat.dipendenze(&[], SEMPRE, &gia(&resto))?);
    if tre_d {
        let m: Vec<&str> = MESA.split(',').filter(|m| mesa(m)).collect();
        let m = mie(&cat, &m.join(","));
        resto.extend(cat.dipendenze(&[], &m, &gia(&resto))?);
    }
    if p.media {
        let m = mie(&cat, MEDIA);
        resto.extend(cat.dipendenze(&[], &m, &gia(&resto))?);
    }
    // Chi suona con ALSA passa dal suono del sistema (`cushion/src/pulse.rs`): del pacchetto serve un pezzo solo.
    let alsa = ha(&resto, "libasound2") || serve("libasound2");
    if alsa {
        let v = "libavcodec60 libavutil58 libswresample4 libjack-jackd2-0 libjack0 libsamplerate0 libspeexdsp1".split(' ').flat_map(|n| [n.into(), a_32(n)]);
        let m = mie(&cat, "libasound2-plugins");
        resto.extend(cat.dipendenze(&[], &m, &gia(&resto).into_iter().chain(v).collect::<Vec<_>>())?);
    }
    // Pezzi che molti programmi in Python usano senza dirlo.
    if ha(&resto, "python3") && !sue.is_empty() {
        let gi = if p.serve.contains("gir1.2-") { ",python3-gi,python3-gi-cairo" } else { "" };
        let m = mie(&cat, &format!("python3-pkg-resources,python3-chardet{gi}"));
        resto.extend(cat.dipendenze(&[], &m, &gia(&resto))?);
    }
    resto.extend(["", I386].iter().filter(|x| resto.contains(&format!("libc6{x}"))).map(|x| format!("libc-bin{x}")).collect::<Vec<_>>());
    if progetto {
        // Un progetto non dice se va in rete: i certificati ci vogliono (`openssl` serve solo a gestirli).
        resto.extend(cat.dipendenze(&[], "ca-certificates", &[gia(&resto), vec!["openssl".into()]].concat())?);
    }

    // Da qui il nome serve a chi lo legge.
    let nome = nome.trim_end_matches(I386).to_string();
    // Da scaricare: il pacchetto, se non è già qui, poi le dipendenze.
    let qui = locale.is_some() || !fab.debs.is_empty();
    let tutti: Vec<&Pacchetto> = (!qui).then_some(&p).into_iter().chain(resto.iter().map(|r| &cat.p[r])).collect();
    let peso: u64 = tutti.iter().map(|p| p.byte).chain(zip.iter().map(|z| z.1)).sum();
    let scheda = |p: &Pacchetto| (p.file.clone(), p.byte, p.sha.clone());
    let mut da: Vec<(String, u64, String)> = tutti.into_iter().map(scheda).collect();
    let da_dove = if cosa == "steam" { "steampowered.com".into() } else { da_dove };
    if !presentata && !presenta(chiedi, format!("{nome}\t{}\t{}\t{peso}\t{da_dove}\t\t{}", p.versione, resto.len() + 1, p.cosa))? {
        return Ok(());
    }

    fab.piccolo = piccolo;
    if let Some(b) = locale {
        fuori = fab.metti(b, "")?;
    }
    let mut fatti = 0u64;
    let mut k = 0;
    while let Some((file, byte, sha)) = da.get(k).cloned() {
        let testo = format!("Scarico {} ({} di {})", file.rsplit('/').next().unwrap_or("").split('_').next().unwrap_or(""), k + 1, da.len());
        let b = cat.ubuntu(&file, Some(byte), |n| {
            fatti = fatti.wrapping_add(n);
            passo(18 + fatti * 47 / peso.max(1), &testo);
        })?;
        catalogo::controlla(&b, &sha)?;
        let f = fab.metti(b, if file.contains("/libc-bin_") { LINGUA } else { "" })?;
        if fab.debs.len() == 1 {
            fuori = f; // icona e scheda contano solo dal pacchetto scelto
        } else {
            // O dai suoi pezzi (`openttd-data`), e l'icona che la scheda nomina da chi ce l'ha.
            let suo = file.rsplit('/').next().and_then(|n| n.strip_prefix(&nome)).is_some_and(|n| n.starts_with('-'));
            let segno = fuori.iter().filter(|(n, _)| n.ends_with(".desktop")).find_map(|(_, d)| Some(format!("/{}.", std::str::from_utf8(d).ok()?.lines().find_map(|l| l.strip_prefix("Icon="))?)));
            fuori.extend(f.into_iter().filter(|(n, _)| suo || segno.as_ref().is_some_and(|s| n.contains(s))));
        }
        k += 1;
        if k == da.len() {
            for (_, p) in INTERPRETI.iter().filter(|i| fab.script.contains(i.0) && !fab.file.contains_key(&format!("usr/bin/{}", i.0))) {
                let v = cat.dipendenze(&[], p, &gia(&resto))?;
                da.extend(v.iter().map(|n| scheda(&cat.p[n])));
                resto.extend(v);
            }
            if fab.script.contains(TRE) && !tre_d {
                let gia: Vec<String> = gia(&resto).into_iter().filter(|g| resto.contains(g) || !MESA.split(',').any(|m| m == g.trim_end_matches(I386))).collect();
                let m = mie(&cat, MESA.trim_end_matches(",mesa-vulkan-drivers"));
                let v = cat.dipendenze(&[], &m, &gia)?;
                da.extend(v.iter().map(|n| scheda(&cat.p[n])));
                resto.extend(v);
            }
            // Se non è un programma con le finestre si lascia stare.
            if (vecchie || fab.script.contains(XWAYLAND)) && !resto.iter().any(|r| r == XWAYLAND) && scheda_app(&fuori).map_or(progetto, |d| !d.2) {
                let v = cat.dipendenze(&[], XWAYLAND, &gia(&resto))?;
                da.extend(v.iter().map(|n| scheda(&cat.p[n])));
                resto.extend(v);
            }
            fab.script.clear();
        }
    }
    for (k, z) in zip.iter().enumerate() {
        let testo = format!("Scarico il programma ({} di {})", k + 1, zip.len());
        let b = steam::prendi(&mut cat.rete, z, |n| {
            fatti = fatti.wrapping_add(n);
            passo(18 + fatti * 47 / peso.max(1), &testo);
        })?;
        fab.zip(b, steam::posto)?;
    }
    if !zip.is_empty() {
        fuori.push(("usr/share/pixmaps/steam.png".into(), fab.leggi(steam::ICONA)?));
    }
    let desk = scheda_app(&fuori);
    let schermo = desk.as_ref().is_some_and(|d| !d.2);
    // Un programma da terminale che si porta dietro quelle librerie (`ffmpeg`): le icone non gli servono.
    // Un progetto senza scheda che le usa, invece, è fatto di finestre.
    let finestre = fab.finestre && si_sa.unwrap_or(desk.as_ref().map_or(progetto, |_| schermo));
    if fab.finestre && !finestre {
        fab.file.retain(|n, _| !icona(n));
    }
    // Delle traduzioni di tutta GNOME, quelle dell'app e delle sue librerie; i nomi delle faccine in due lingue.
    const DI_TUTTI: &[&str] = &["gtk30", "gtk40", "glib20", "libadwaita", "gtksourceview-4", "gtksourceview-5"];
    fab.file.retain(|n, _| n.strip_prefix("usr/share/locale-langpack/").is_none_or(|n| n.rsplit('/').next().and_then(|m| m.strip_suffix(".mo")).is_some_and(|m| nome.starts_with(m) || DI_TUTTI.contains(&m))));
    fab.file.retain(|n, _| n.split_once("/emoji/").is_none_or(|(_, n)| ["it.", "en."].iter().any(|l| n.starts_with(l))));
    fab.rifinisci();

    for (chi, porta) in uguali {
        if let Some(n) = fab.file.keys().find(|n| n.ends_with(&format!("/{porta}"))).cloned() {
            fab.link(&format!("usr/lib/{chi}"), &format!("/{n}"));
        }
    }
    // `vim` è `vim.basic`, `nc` è `nc.openbsd`.
    if !fab.file.contains_key(&format!("usr/bin/{nome}")) {
        if let Some(t) = ["basic", "openbsd", "traditional", "tiny"].iter().map(|s| format!("{nome}.{s}")).find(|t| fab.file.contains_key(&format!("usr/bin/{t}"))) {
            fab.link(&format!("usr/bin/{nome}"), &t);
        }
    }
    let mut cmd = fab.comandi(0);
    if !cmd.contains(&nome) {
        // Un pacchetto che ne raccoglie altri: i comandi sono di quelli.
        let altri: Vec<_> = (1..=resto.len()).filter(|&k| k < fab.debs.len() && resto[k - 1].starts_with(&nome)).map(|k| fab.comandi(k)).collect();
        if cmd.is_empty() || altri.iter().any(|c| c.contains(&nome)) {
            altri.into_iter().for_each(|c| cmd.extend(c));
        }
    }
    let c = |n: &str| cmd.iter().find(|c| c.rsplit('/').next() == Some(n)).cloned();
    let sua = desk.as_ref().and_then(|d| c(&d.1));
    // `mpv` senza le opzioni della scheda è un programma da terminale.
    let opzioni = desk.as_ref().filter(|_| sua.is_some()).map_or(String::new(), |d| d.3.clone());
    let primo = sua.or_else(|| c(&nome))
        // `libreoffice-writer` si apre con `lowriter`.
        .or_else(|| cmd.iter().find(|c| nome.rsplit_once('-').is_some_and(|n| c.ends_with(n.1))).cloned()).or_else(|| cmd.iter().min_by_key(|c| (c.contains('/'), c.len())).cloned());
    let primo = primo.ok_or_else(|| format!("«{nome}» non è un programma: è una libreria o una raccolta di dati."))?;

    let (come, icona) = fab.vesti(&fuori, desk.map(|d| d.0), &nome);
    let id: String = nome.chars().map(|c| match c { 'a'..='z' | '0'..='9' | '-' => c, '+' => 'p', _ => '-' }).collect();
    let cmd: Vec<String> = std::iter::once(primo.clone()).chain(cmd.into_iter().filter(|c| *c != primo)).take(COMANDI).collect();
    if alsa {
        fab.file.insert("etc/asound.conf".into(), pronto("pcm.!default { type pulse }\nctl.!default { type pulse }\n".into(), 0));
    }
    let mut entry = if primo.contains('/') { primo } else { format!("usr/bin/{primo}") };
    let mut schermo = "";
    if finestre {
        entry = fab.avvia(&format!("/{entry}"), &opzioni, &versione(&p.versione), if vecchie { VECCHIE } else { "" });
        // Python e qualche AppImage cercano le librerie nell'elenco di `ldconfig`.
        if fab.file.contains_key("usr/bin/python3") || fab.file.keys().any(|n| n.ends_with("/AppRun")) {
            fab.file.insert("usr/sbin/ldconfig".into(), pronto(LDCONFIG.replace(CARTELLE[0], CARTELLE[piccolo as usize]).into(), EXEC));
        }
        // Chiudere e ridurre stanno già nel titolo del foglio.
        fab.file.insert("usr/share/glib-2.0/schemas/zz_haiku.gschema.override".into(), pronto("[org.gnome.desktop.wm.preferences]\nbutton-layout=':'\n[org.gnome.desktop.interface]\ncursor-theme='haiku'\n".into(), 0));
        schermo = "window = \"640x480\"\n";
    }
    let m = format!("id = \"linux.{id}\"\nname = \"{come}\"\nversion = \"{}\"\narch = \"x86_64\"\nentry = \"{entry}\"\norigin = \"linux\"\ncommands = \"{}\"\n{schermo}{icona}", versione(&p.versione), cmd.join(",")) + &fab.righe_file(&fuori);
    haiku_pkg::Manifest::parse(&m).map_err(no("Il pacchetto ha un nome che qui non va bene."))?;
    fab.scrivi(&m)
}

pub const LDCONFIG: &str = "#!/bin/sh
for f in /app/lib/*.so* /usr/lib/x86_64-linux-gnu/*.so.* /usr/lib/x86_64-linux-gnu/*/*.so.*; do [ ! -e $f ] || echo \"\t${f##*/} (libc6,x86-64) => $f\"; done
";
const BWRAP: &str = r#"#!/bin/sh
while :; do
  case "$1" in
    --) shift; break ;;
    --setenv) export "$2=$3"; shift 3 ;;
    --unsetenv) unset "$2"; shift 2 ;;
    --chdir) cd "$2"; shift 2 ;;
    --bind | --bind-try | --dev-bind | --dev-bind-try | --ro-bind | --ro-bind-try | --symlink | --chmod | --file | --bind-data | --ro-bind-data | --bind-fd | --ro-bind-fd | --overlay) shift 3 ;;
    --unshare-* | --share-* | --die-with-parent | --new-session | --as-pid-1 | --clearenv | --disable-userns) shift ;;
    --*) shift 2 ;;
    *) break ;;
  esac
done
exec "$@"
"#;

/// Nome, comando, «vive nel Terminale» e opzioni dalla scheda `.desktop`: se sono più d'una, quella che apre l'app e basta.
pub fn scheda_app(fuori: &[(String, Vec<u8>)]) -> Option<(String, String, bool, String)> {
    let schede = fuori.iter().filter(|f| f.0.ends_with(".desktop")).filter_map(|f| {
        let t = String::from_utf8_lossy(&f.1).into_owned();
        let t = t.split_once("[Desktop Entry]")?.1.split("\n[").next()?.to_string();
        let c = |k: &str| t.lines().find_map(|l| l.strip_prefix(k)?.trim_start().strip_prefix('=')).unwrap_or("").trim().to_string();
        let exec = c("Exec");
        let mut pezzi = exec.split_whitespace().skip_while(|p| *p == "env" || p.contains('=') && !p.starts_with('-'));
        let nome = pezzi.next().unwrap_or("").rsplit('/').next().unwrap_or("").to_string();
        let ok = |p: &&str| p.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_=./:,+".contains(&b));
        let opzioni: String = pezzi.filter(ok).flat_map(|p| [p, " "]).collect();
        Some(((c("NoDisplay") == "true", exec.contains(" -"), f.0.len()), (c("Name"), nome, c("Terminal") == "true", opzioni)))
    });
    schede.min_by_key(|s| s.0).map(|s| s.1).or_else(|| scheda_di_una_volta(fuori))
}

/// Prima delle schede `.desktop`, Debian aveva le sue: `?package(xmms): needs="X11" title="XMMS" command="/usr/bin/xmms"`.
fn scheda_di_una_volta(fuori: &[(String, Vec<u8>)]) -> Option<(String, String, bool, String)> {
    let t: String = fuori.iter().filter(|f| f.0.contains("/menu/")).map(|f| String::from_utf8_lossy(&f.1).replace("\\\n", " ") + "\n").collect();
    let v = t.lines().filter(|l| l.starts_with('?')).filter_map(|l| {
        let c = |k: &str| {
            let r = l.split_once(&format!("{k}="))?.1;
            Some(if let Some(r) = r.strip_prefix('"') { r.split('"').next()? } else { r.split_whitespace().next()? }.to_string())
        };
        let comando = c("command")?;
        let nome = comando.split_whitespace().next()?.rsplit('/').next()?.to_string();
        Some((comando.contains(' '), (c("title")?, nome, !c("needs")?.eq_ignore_ascii_case("x11"), String::new())))
    });
    Some(v.min_by_key(|s| s.0)?.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un archivio che passa dà le stesse voci di uno tenuto intero; di un file enorme arriva chi lo legge.
    #[test]
    fn archivio_che_passa() {
        let voce = |nome: &str, tipo: u8, d: &[u8]| {
            let mut h = [0u8; 512];
            h[..nome.len()].copy_from_slice(nome.as_bytes());
            h[124..136].copy_from_slice(format!("{:011o}\0", d.len()).as_bytes());
            h[156] = tipo;
            let mut v = [&h[..], d].concat();
            v.resize(v.len().next_multiple_of(512), 0);
            v
        };
        let (lungo, grande) = (format!("usr/{}/f", "x".repeat(150)), vec![7; ENORME as usize + 1001]);
        let t = [voce("usr/", b'5', b""), voce("././@LongLink", b'L', lungo.as_bytes()), voce("corto", b'0', b"ciao"), voce("usr/grande", b'0', &grande), voce("usr/dopo", b'0', &[1; 600]), vec![0; 1024]].concat();
        let mut v = Vec::new();
        let n = scorri(&t[..], |e, r| {
            if let Entry::File(n, d) = e {
                let mut d = d.to_vec();
                assert_eq!(r.is_some(), n == b"usr/grande");
                r.map(|r| r.read_to_end(&mut d).unwrap());
                v.push((String::from_utf8(n.to_vec()).unwrap(), d));
            }
            Ok(())
        });
        assert_eq!(n, Ok(t.len() as u64 - 1024));
        assert!(v == [(lungo, b"ciao".to_vec()), ("usr/grande".into(), grande), ("usr/dopo".into(), vec![1; 600])]);
        // Chi non lo legge va avanti lo stesso; uno troncato non passa.
        let mut quanti = 0;
        assert!(scorri(&t[..], |_, _| { quanti += 1; Ok(()) }).is_ok() && quanti == 4);
        assert!(scorri(&t[..t.len() - 1500], |_, _| Ok(())).is_err() && scorri(&t[..70_000], |_, _| Ok(())).is_err());
    }

    #[test]
    fn posti_versioni_e_schede() {
        for (a, b) in [("bin/ls", Some("usr/bin/ls")), ("usr/share/doc/x/y", None), ("lib/x86_64-linux-gnu/libc.so.6", Some("usr/lib/x86_64-linux-gnu/libc.so.6")), ("usr/share/locale/de/x", None), ("usr/share/locale/it/x", Some("usr/share/locale/it/x")), ("usr/lib/x86_64-linux-gnu/gconv/IBM037.so", None), ("etc/ssl/openssl.cnf", Some("etc/ssl/openssl.cnf")), ("usr/x\ny", None)] {
            assert_eq!(posto(a).as_deref(), b, "{a}");
        }
        for (a, b) in [("3.3.0-4build1", "3.3.0"), ("1:9.6p1-3ubuntu13", "9.6.1"), ("2:8.2", "8.2.0"), ("20240203-1", "65535.0.0"), ("7.2+dfsg-1", "7.2.0")] {
            assert_eq!(versione(a), b);
        }
        let d = b"[Desktop Entry]\nName=Htop\nName[it]=Atop\nExec=/usr/bin/htop %F\nTerminal=true\n[Desktop Action x]\nExec=no\n".to_vec();
        assert_eq!(scheda_app(&[("a.desktop".into(), d)]), Some(("Htop".into(), "htop".into(), true, String::new())));
        let s = |n: &str, e: &str| (n.to_string(), format!("[Desktop Entry]\nName={n}\nExec={e}\n").into_bytes());
        assert_eq!(scheda_app(&[s("p-settings.desktop", "p --prefs"), s("p.desktop", "p %U")]), Some(("p.desktop".into(), "p".into(), false, String::new())));
        let mut f = Fabbrica::default();
        f.alternative("if x; then\n  update-alternatives --quiet --install /usr/bin/awk awk /usr/bin/mawk 5 \\\n    --slave /usr/share/man/man1/awk.1.gz awk.1.gz /usr/share/man/man1/mawk.1.gz\nupdate-alternatives --install /usr/bin/$i $i /usr/bin/v 3\nfi\nver=1.16\nupdate-alternatives --install /usr/bin/automake automake \\\n\t/usr/bin/automake-$ver 34");
        assert_eq!(f.alt[0], ("usr/bin/awk".into(), "usr/bin/mawk".into()));
        assert_eq!(f.alt[2].1, "usr/bin/automake-1.16");
        assert_eq!(f.alt.len(), 3);
        f.alternative("\tucf --three-way \"/usr/lib/a.xcd\" \"/etc/a.xcd\"\nucfr --force a \"/etc/a.xcd\"\nucf $a /etc/b");
        assert_eq!(f.alt[3..], [("etc/a.xcd".into(), "usr/lib/a.xcd".into())]);
    }
}
