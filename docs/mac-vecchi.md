# Le app dei vecchi Mac, fino a Final Cut

Studio del 28/12/2026, nessuna riga di codice ancora. Traguardo di Ivan: «mac anche app power pc (dobbiamo poter eseguire da final cut 2, 3, 7
all'ultimissimo final cut)». Il layer del Mac di oggi è in [compat-layer.md](compat-layer.md) §0.4, i traduttori in [traduttori.md](traduttori.md).

## Che cosa chiede ogni Final Cut

| Versione | Processore | Sistema | Che cosa usa | Per noi |
|---|---|---|---|---|
| [2](https://support.apple.com/en-ca/112425) (2001) | PowerPC G3 300 MHz | **Mac OS 9.1**, QuickTime 5 | programma «classico» | l'ultimo: serve il Mac OS prima di Unix |
| [3](https://support.apple.com/en-gw/112424) | PowerPC G3 | Mac OS 9.2.2 oppure OS X 10.1.1 | Carbon | PowerPC + Carbon + QuickTime |
| [4](https://support.apple.com/en-sa/112647) (la 5 è simile) | PowerPC G4 350 MHz, AGP | OS X 10.2.5, QuickTime 6.1 | Carbon | come sopra |
| [6](https://support.apple.com/en-ca/112643) | PowerPC G4/G5 **o Intel** | OS X 10.4.9, QuickTime 7.1.6, Quartz Extreme | Carbon a 32 bit | la metà Intel non vuole traduttore |
| [7](https://support.apple.com/en-gw/112299) (2009) | **solo Intel** | OS X 10.5.6, QuickTime 7.6, scheda video da 128 MB | Carbon a 32 bit; Apple ha [tolto i 32 bit](https://support.apple.com/en-afri/103076) dopo macOS 10.14 | **il primo da fare** |
| X 10.0 (2011) | Intel a 64 bit | OS X 10.6, [OpenCL con 256 MB](https://www.macrumors.com/2011/06/21/final-cut-pro-x-tidbits-software-add-ons-graphics-card-requirements-supported-cameras/) | Cocoa, solo App Store | dopo OpenCL ([lanterna.md](lanterna.md)) |
| [di oggi](https://www.apple.com/final-cut-pro/specs/) | Apple Silicon, o Intel con Metal; certe funzioni solo Apple Silicon | macOS 26.6 | Metal, e parti di macOS da scoprire | non realistico adesso |

«Che cosa usa» per 2, 3 e 4 è dedotto dal sistema richiesto: va guardato sul disco vero. Nessuna copia ce l'abbiamo: la dà chi la possiede.

**Che cosa blocca quelli recenti:** si scaricano solo dall'App Store con un Apple ID (e non aggireremo il controllo dell'acquisto); disegnano con Metal; e un'app
di Apple può usare parti di macOS chiuse e senza documenti (quali, si vede solo guardando una copia).

## Le licenze (lette, non un parere legale)

- [Final Cut Pro 5](https://images.apple.com/jp/legal/sla/finalcutpro5.pdf) e [QuickTime 7](https://apple.com.cn/legal/sla/docs/quicktime7.pdf): «install and use one copy … on a
  single computer». Non dicono che dev'essere un Mac. Quella di Final Cut 7 è da leggere.
- [Mac OS X](https://www.apple.com/legal/sla/docs/macosx_snowleopard.pdf): solo su computer Apple. Quindi **Carbon e il resto del sistema li scriviamo noi**;
  QuickTime invece può essere quello che sta sul disco dell'utente, insieme a Final Cut.
- Il numero di serie lo scrive l'utente, come sul Mac.

## I formati

| Che cosa | Formati | Oggi |
|---|---|---|
| Programmi di OS X | Mach-O a 32 bit: Intel (`i386`), PowerPC (`ppc`), PowerPC a 64 bit (raro); universali | Installa li riconosce e dice perché no |
| Programmi classici e molti Carbon | PEF (PowerPC), risorse `CODE` (Motorola 68000) | no |
| Metà nascosta dei file (icone, menu, finestre, disegni) | «resource fork», anche come `._nome`, MacBinary, BinHex | si leggono solo quelle compresse |
| Dischi | HFS+ (fatto), HFS dei Mac anni '90, ISO dei CD, `.dmg` vecchi (NDIF) | HFS+, APFS, ISO |
| Pacchetti | `.pkg` a cartella (`Archive.pax.gz`), `.mpkg`, installatori VISE, StuffIt `.sit` | solo `.pkg` da 10.5 in poi |

## Come si fa

1. **Un lato a 32 bit del nostro layer.** Un programma Intel a 32 bit gira diretto (il cuscinetto lo fa già per Linux: un salto cambia modo). Le nostre librerie
   restano a 64 bit: il passaggio converte gli argomenti, come `arm.rs` fa per Apple Silicon. Cambiano le misure (puntatori, `CGFloat` e
   `NSInteger` da 4 byte) e gli oggetti Objective-C, che a 32 bit hanno la forma vecchia. Quello che app e librerie toccano insieme (testi, oggetti,
   «handle», superfici) sta sotto i 4 GB, nella forma che si aspetta l'app.
2. **PowerPC** (`apps/ppc`, crate a parte come `a64`): prima l'interprete, poi la traduzione. È a 32 registri come Arm, ma legge i numeri **dal lato opposto**: ogni
   accesso alla memoria va girato (`movbe`), anche nel passaggio del punto 1. AltiVec entra in SSE quasi pari. Si usa lo stesso passaggio a 32 bit.
3. **Carbon.** Apple dice che è il [70% delle funzioni del vecchio Mac OS](https://developer.apple.com/library/archive/documentation/Carbon/Conceptual/carbon_porting_guide/cpg_intro_struct/cpg_intro_struct.html), documentate in *Inside Macintosh*:
   memoria, risorse, file, eventi, menu, finestre, controlli, QuickDraw. Migliaia di funzioni: si scrivono quelle che chiedono le app vere, sopra i nostri
   disegni e la nostra barra dei menu.
4. **QuickTime 7** della copia dell'utente sopra il nostro Carbon; in mancanza, i nostri lettori (`prisma/`) dietro le stesse funzioni.
5. **Mac OS classico:** PEF, 68000 (nei programmi PowerPC del tempo ce n'è ancora) e un sistema senza Unix sotto. Riusa Carbon, che è lo stesso con meno pezzi.

## Ordine, e come si prova

| Passo | App di prova libere | Vale anche per |
|---|---|---|
| 1. Intel a 32 bit, Cocoa | VLC 2.0.10 per Intel a 32 bit | tutte le app 2006-2019 |
| 2. PowerPC, Cocoa | VLC 2.0.10 per PowerPC | app 2001-2009 |
| 3. Carbon | app piccole a sorgente aperto, poi Final Cut 7 fino alla finestra | Photoshop, Office 2004-2008 |
| 4. QuickTime | aprire e montare un filmato in Final Cut 7, poi 6 | Final Cut 4 e 3 |
| 5. Mac OS classico | giochi e strumenti liberi anni '90, poi Final Cut 2 | tutto fino al 2001 |
| 6. Final Cut X | dopo OpenCL e Metal | |

I passi 1 e 2 sono simili a quello che c'è già. Il 3 e il 4 sono **lavori lunghi**, da misurare dopo le prime app. Un Final Cut che monta davvero, col suono a tempo e
gli effetti, è molto più di uno che si apre: lo diremo un gradino alla volta.

## Chi c'è già passato

- [systemless](https://docs.rs/crate/systemless/latest) (Rust, 68000 e PowerPC, riscrive le funzioni del Mac OS; GPL-3) e [classix](https://github.com/zneak/classix) (GPL-3): **si studiano, non si copiano**.
- [mpw-emu](https://wuffs.org/blog/emulating-mac-compilers): compilatori PowerPC del 1998 fatti girare riscrivendo solo le funzioni chieste. È la stessa strada.
- [Executor](https://github.com/autc04/executor): Mac OS per 68000 senza niente di Apple, licenza permissiva quasi ovunque: da guardare per QuickDraw.
- [Retroactive](https://github.com/cormiertyshawn895/Retroactive) fa aprire Final Cut 7 fino a macOS Mojave: mostra di quali librerie ha bisogno.
