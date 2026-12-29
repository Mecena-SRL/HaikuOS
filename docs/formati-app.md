# Formati di app da rendere compatibili (censimento 28/12/2026)

Ivan (28/12/2026): «aggiungi tutto al lavoro». «C'è» = funziona nelle prove del progetto, quasi mai su un PC vero.
Priorità e lavoro sono stime. Dettagli sui layer: [compat-layer.md](compat-layer.md). Con le fonti:
[documento](https://claude.ai/artifact/74uqSfzNbp5FRYv7DLnLnA).

## Aggiunti al lavoro

| # | Cosa | Chi la segue | Lavoro |
| --- | --- | --- | --- |
| 1 | MSIX, APPX (non cifrati) | «Far girare i programmi Windows» | poco per aprirli, di più per le API nuove |
| 2 | Macchina virtuale: ISO, VMDK, QCOW2, VHDX | thread da aprire | molto |
| 3 | JAR, Python, BAT/CMD col doppio clic | «Far girare app e comandi Linux» | poco o medio |
| 4 | ROM di console d'epoca: fatti GBA, GB, GBC, NES, SNES, Mega Drive, Master System, Game Gear ([console.md](console.md)) | «Giocare ai giochi delle console d'epoca» | fatto |
| 5 | Estensioni CRX, XPI | «Progettare il Browser in ogni forma» | medio |
| 6 | WebAssembly | «Progettare il Browser in ogni forma» | medio |

## Già coperti o in corso

| Formati | Stato | Chi |
| --- | --- | --- |
| HPK (nostro) | c'è su x86, manca ARM64 | pacchetti |
| DEB, RPM, SH, AppImage, Flatpak (64 bit) | c'è | Linux |
| Linux a 32 bit e d'epoca (`.deb` i386, `.tar.gz`, programmi sciolti), Java, script | c'è | Linux |
| Altri Unix (FreeBSD, Solaris x86) | da fare | Linux |
| EXE, MSI, NSIS, Inno, ZIP | c'è a 64 bit; 32 bit e .NET da fare | Windows |
| DOS, Windows 3.1, 95, 98 | DOS e Windows 3.1 ci sono in parte: `docs/dos.md` | DOS e vecchi Windows |
| APP, DMG, PKG Intel | c'è in parte | Mac |
| Solo Apple Silicon, PowerPC, Intel 32 bit, Mac OS 9 | da fare | Mac |
| APK, APKS, XAPK, APKM | solo studio | Android |
| Siti come app (PWA), ZIP di KaiOS | da fare | Siti in app |

AAB non si installa (serve a Google per generare gli APK): non c'è niente da fare.

## In coda a bassa priorità, senza thread

- HarmonyOS (HAP, APP): base OpenHarmony aperta, parti Huawei e firma chiuse.
- TV: Tizen (TPK, WGT), webOS (IPK). I WGT e molte app TV sono pagine web.
- Linux: Snap, Arch (PKG.TAR.ZST), Alpine (APK), Nix. BSD: PKG, TGZ.
- HPKG di Haiku/BeOS (altro progetto, nome quasi uguale al nostro).
- Epoca: SIS, PRC, JAR con JAD, CAB; Amiga (ADF, LHA), Atari, C64, OS/2.
- Web App isolate (SWBN), immagini Docker/OCI (serve la macchina virtuale).
- boot.img Android, UF2. Effetti audio VST3, CLAP, AU di altri (thread audio).

## Fuori

- IPA (iPhone, iPad): App Store cifrato, anche fuori dal negozio in UE
  ([Apple](https://developer.apple.com/support/dma-and-apps-in-the-eu)).
- NSP, XCI, PKG PlayStation, XVC Xbox: cifrati con chiavi del produttore.
- watchOS, tvOS, Roku, mini programmi cinesi: legati a negozi e motori chiusi.
- VSIX: girano già dentro VSCodium; il negozio Microsoft è riservato ai suoi prodotti.

## Final Cut: tre lavori diversi

| Versione | Vuole |
| --- | --- |
| 2 | PowerPC, Mac OS 9.1 ([Apple](https://support.apple.com/en-ca/112425)) |
| 3 | PowerPC, Mac OS 9.2.2 o OS X 10.1.1 ([Apple](https://support.apple.com/en-gw/112424)) |
| 7 | Intel, OS X 10.5.6, QuickTime 7.6 ([Apple](https://support.apple.com/kb/sp635)) |
| di oggi | macOS 15.6, Metal ([Apple](https://support.apple.com/en-us/111903)); cifratura del programma non verificata |
