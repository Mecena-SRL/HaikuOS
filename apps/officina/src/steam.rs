//! Steam. Il pacchetto che Valve distribuisce scarica il programma vero, a 64 bit, al primo avvio, e lo fa girare in un suo
//! contenitore: qui lo scarica l'officina, dallo stesso sito e con le stesse impronte, e il contenitore è la nostra sandbox.
//! Gli aggiornamenti si prendono preparandolo di nuovo. Restano fuori le parti a 32 bit, che qui non girano, e quelle per
//! i giochi Windows (Proton).
use crate::catalogo::controlla;
use crate::progetto::Progetto;
use crate::rete::Rete;
use crate::{no, Res};
use haiku_pkg::EXEC;

const SITO: &str = "https://client-update.steamstatic.com/";
const DOVE: &str = "usr/lib/steam/";
pub const ICONA: &str = "usr/lib/steam/public/steam_tray_posix.png";
/// Quello che i suoi file caricano da fuori; `lsof` gli dice chi bussa alle sue porte.
const SERVE: &str = "libgtk-3-0t64 libgtk2.0-0t64 libgl1 libvulkan1 libx11-6 libx11-xcb1 libxcb-res0 libxtst6 libxi6 libxcomposite1 libxdamage1 libxrandr2 libxss1 libpipewire-0.3-0t64 libpulse0 libnss3 libcups2t64 libatk-bridge2.0-0t64 libasound2t64 libibus-1.0-5 libnm0 libsdl2-2.0-0 libva2 libva-drm2 libva-x11-2 libvdpau1 libopenal1 libudev1 libgbm1 xwayland x11-xkb-utils xkb-data bash lsof xdg-user-dirs";
/// Valve lo vuole in una cartella dove può scrivere: lì ci sono i due programmi che la cercano partendo da sé, il resto
/// sono collegamenti. `ID=steamrt` gli dice che è già nel suo contenitore; 42 vuol dire «riavviami».
const AVVIO: &str = r#"#!/bin/sh
A=/usr/lib/steam; S=$HOME/.local/share/Steam; V=$(cat $A/versione)
if [ "$(cat "$S/.versione" 2>/dev/null)" != "$V" ]; then
  mkdir -p "$S/steamrt64" "$S/ubuntu12_64" "$S/logs" "$HOME/.steam"
  find "$S" -maxdepth 2 -type l -exec rm {} +
  for f in $A/*; do case $f in */steamrt64 | */ubuntu12_64) ln -s $f/* "$S/${f##*/}/" ;; *) ln -s $f "$S/" ;; esac; done
  rm -f "$S/steamrt64/steam" "$S/steamrt64/steamwebhelper"
  cp $A/steamrt64/steam $A/steamrt64/steamwebhelper "$S/steamrt64/"
  ln -sfn "$S" "$HOME/.steam/steam"; ln -sfn "$S" "$HOME/.steam/root"
  [ -e "$HOME/.steam/registry.vdf" ] || cp $A/registro "$HOME/.steam/registry.vdf"
  echo "$V" > "$S/.versione"
fi
export SDL_VIDEODRIVER=x11 GDK_BACKEND=x11 STEAM_RUNTIME_LOGGER=0
cd "$S"
while "$S/steamrt64/steam" -cef-disable-sandbox -cef-disable-gpu "$@"; [ $? = 42 ]; do :; done
"#;
const REGISTRO: &str = r#""Registry" { "HKCU" { "Software" { "Valve" { "Steam" { "language" "italian" } } } } }
"#;

/// L'app `cosa` è Steam: il suo nome, quello su Flathub, o il pacchetto di Valve.
pub fn suo(cosa: &str) -> bool {
    let n = cosa.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    let n = n.strip_suffix(".deb").map_or(n, |n| n.split('_').next().unwrap_or(n));
    ["steam", "steam:i386", "steam-installer", "steam-launcher", "com.valvesoftware.Steam"].contains(&n)
}

/// Il programma, e quello che c'è da scaricare: nome, byte, impronta.
pub fn leggi(rete: &mut Rete) -> Res<(Progetto, Vec<(String, u64, String)>)> {
    let m = rete.prendi(&format!("{SITO}steam_client_steamrt64"), None, |_| {}).map_err(|e| e.map_or_else(|e| e, |n| format!("Il sito di Steam risponde {n}.")))?;
    let m = String::from_utf8(m).map_err(no("L'elenco di Steam è rovinato."))?;
    let (versione, v) = elenco(&m).ok_or("L'elenco di Steam è rovinato.")?;
    let f = |n: &str, t: &str, k| (n.to_string(), t.as_bytes().to_vec(), k);
    let pezzi = vec![
        f("usr/bin/steam", AVVIO, EXEC),
        f("usr/share/applications/steam.desktop", "[Desktop Entry]\nType=Application\nName=Steam\nExec=steam\nIcon=steam\n", 0),
        f("usr/lib/steam/registro", REGISTRO, 0),
        f("usr/lib/steam/versione", &versione, 0),
        f("usr/lib/steam/steam.cfg", "BootStrapperInhibitAll=enable\n", 0),
        f("etc/os-release", "NAME=\"HaikuOS\"\nID=steamrt\nID_LIKE=debian\nVERSION_ID=\"3\"\n", 0),
    ];
    Ok((Progetto { nome: "steam".into(), versione, cosa: "Il negozio di giochi di Valve".into(), pezzi, librerie: SERVE.split(' ').map(String::from).collect(), ..Default::default() }, v))
}

/// Versione e pezzi dall'elenco di Valve: righe `"chiave" "valore"`, un gruppo per pezzo.
fn elenco(m: &str) -> Option<(String, Vec<(String, u64, String)>)> {
    let (mut versione, mut v) = (None, Vec::<(String, u64, String)>::new());
    for l in m.lines() {
        let w: Vec<&str> = l.split('"').collect();
        let &[_, k, _, x, _] = &w[..] else { continue };
        match k {
            "version" => versione = Some(x.to_string()),
            "file" if x.contains('/') => return None,
            "file" => v.push((x.into(), 0, String::new())),
            "size" => v.last_mut()?.1 = x.parse().ok()?,
            "sha2" => v.last_mut()?.2 = x.into(),
            _ => {}
        }
    }
    // Il contenitore, che non serve.
    v.retain(|p| !p.0.starts_with("runtime_"));
    (!v.is_empty() && v.iter().all(|p| p.2.len() == 64)).then_some((versione?, v))
}

/// Un pezzo, controllato.
pub fn prendi(rete: &mut Rete, (nome, byte, sha): &(String, u64, String), f: impl FnMut(u64)) -> Res<Vec<u8>> {
    let b = rete.prendi(&format!("{SITO}{nome}"), Some(*byte), f).map_err(|e| e.map_or_else(|e| e, |n| format!("Il sito di Steam risponde {n}.")))?;
    controlla(&b, sha)?;
    Ok(b)
}

/// Dove va un suo file; `None` se non serve.
pub fn posto(n: &str) -> Option<String> {
    let n = n.replace('\\', "/");
    let via = ["ubuntu12_32/", "steamrt32/", "linux32/", "legacycompat/", "steamrt64/pv-runtime/"].iter().any(|v| n.starts_with(v)) || n.starts_with("ubuntu12_64/") && !n.ends_with("driverquery") || !n.contains('/') && n.ends_with(".dll");
    (!via).then(|| format!("{DOVE}{n}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn riconosce_e_legge() {
        for n in ["steam", "steam:i386", "/home/x/steam_latest.deb", "steam-launcher_1.0.0.85_all.deb", "https://flathub.org/apps/com.valvesoftware.Steam", "com.valvesoftware.Steam"] {
            assert!(suo(n), "{n}");
        }
        for n in ["steamcmd", "com.valvesoftware.SteamLink", "https://github.com/a/steam-tui", "steam-devices_1_all.deb", "/steam/x.deb", ""] {
            assert!(!suo(n), "{n}");
        }
        let h = "ab".repeat(32);
        let m = format!("\"steamrt64\"\n{{\n\t\"version\"\t\t\"17\"\n\t\"bins\"\n\t{{\n\t\t\"file\"\t\t\"bins.zip.1\"\n\t\t\"size\"\t\t\"9\"\n\t\t\"sha2\"\t\t\"{h}\"\n\t\t\"sha2vz\"\t\t\"x\"\n\t}}\n\t\"r\"\n\t{{\n\t\t\"file\"\t\t\"runtime_x\"\n\t\t\"sha2\"\t\t\"{h}\"\n\t}}\n}}\n\"kvsign2\"\n{{\n\t\"steamrt64\"\t\t\"2b\"\n}}\n");
        assert_eq!(elenco(&m), Some(("17".into(), vec![("bins.zip.1".into(), 9, h.clone())])));
        assert_eq!((elenco(""), elenco(&m.replace(&h, "ab")), elenco(&m.replace("bins.zip", "../x"))), (None, None, None));
        assert_eq!(posto("steamrt64\\steam").as_deref(), Some("usr/lib/steam/steamrt64/steam"));
        assert_eq!((posto("ubuntu12_32\\steam"), posto("steamclient.dll"), posto("ubuntu12_64\\video\\a")), (None, None, None));
        assert!(posto("ubuntu12_64\\gldriverquery").is_some());
    }
}
