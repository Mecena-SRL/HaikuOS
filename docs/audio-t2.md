# Audio dei Mac col chip T2

> Per il MacBook Pro 16" 2019 di Ivan. Driver `haudio/src/t2.rs`, code `haudio/src/bce.rs`, filtro degli altoparlanti `haudio/src/speaker.rs`, collegamento `x86/kernel/src/bce.rs`. **Provato solo contro un T2 finto** (`haudio/tests/t2.rs`): su un Mac vero non è mai partito.

## 1. Come passa il suono

Non ci sono registri da programmare. Il T2 è un altro computer: gli si parla a messaggi, e il suono sta in memorie che vedono tutti e due.

- La funzione PCI 106b:1803 porta due finestre: BAR0 è la memoria condivisa, BAR4 tiene i registri generali da 0xC000 (versione almeno 3, firma 0x19870423, dove comincia la tabella nella BAR0).
- I messaggi viaggiano sul BCE (funzione 106b:1801, la stessa della tastiera), su due code: `com.apple.BridgeAudio.IntelToARM` e `com.apple.BridgeAudio.ARMToIntel`, 20 messaggi da 4 KB.
- Un messaggio comincia con 21 byte senza spazi: etichetta (4), tipo (1 comando, 2 risposta, 3 avviso), dispositivo (8), numero (4), stato (4). La risposta riporta l'etichetta.
- Ci si saluta (avviso 100, protocollo 1, messaggi 3), si chiede l'elenco dei dispositivi (101), poi di ognuno nome, flussi e formato con le proprietà di CoreAudio (`uid `, `pft `, `saft`, `jack`), si scrivono gli indirizzi degli ingressi (18) e si chiede il permesso (32, valore 2).
- La tabella ha 20 posti da 48 620 byte: nome (128), numero di flussi, 5 ingressi e 5 uscite da 4836. Le uscite sono anelli già pronti nella BAR0, gli ingressi anelli in RAM di 16 640 fotogrammi preparati da noi.
- Avviato un dispositivo (0), a ogni giro dell'anello arriva l'ora in cui è ripartito (4), sull'orologio che il Mac gli manda ogni 150 ms. Va confermata (34). Fra un'ora e l'altra la posizione si calcola: niente letture, niente interrupt.

## 2. Dispositivi

| Nome | Porta | Canali sul 16" |
|---|---|---|
| `Speaker` | altoparlanti, stereo per chi suona | 6: woofer, woofer, tweeter a sinistra, poi a destra |
| `Codec Output` | cuffie | 2 |
| `Digital Mic` | microfono interno | 3 |
| `Codec Input` | microfono delle cuffie | 1 |

La frequenza è quella che il T2 dichiara: per ora non la cambiamo, ricampiona il motore. Sui modelli con quattro altoparlanti suona solo la prima coppia: quale sia la seconda cambia da un modello all'altro.

## 3. Gli altoparlanti

Il T2 dà gli altoparlanti nudi. macOS divide, corregge e protegge; senza, un basso forte può rovinarli. Il nostro filtro taglia sotto 60 Hz, divide a 2 kHz (48 dB per ottava), corregge la risposta con cinque campane e mette un tetto a -6 dB. Costa lo 0,7% di un core.

La correzione è rifatta sulla risposta dei filtri di [lemmyg/t2-apple-audio-dsp](https://github.com/lemmyg/t2-apple-audio-dsp) (MIT), nati da misure col microfono su questo modello; le sta dietro entro 1,8 dB i woofer ed entro 3,5 dB i tweeter. Il livello è prudente apposta: si alza dopo averlo sentito.

## 4. Da verificare sul Mac

1. Quanto il T2 si porta avanti rispetto all'ora che dà. Se non lo dice (`saft`) teniamo 10 ms: è anche la latenza in più. Se il suono è pulito si prova a scendere.
2. Se le ore degli ingressi sono sul nostro orologio. Per prudenza vale l'istante in cui arriva il messaggio.
3. Se il BCE lavora senza interrupt attivi, come per la tastiera.
4. Dopo la sospensione le code vanno rifatte: per ora la scheda si toglie.

Sullo schermo d'avvio: `[ok] audio Apple T2: 4 porte`, oppure `[audio] Apple T2:` e il passo che non è riuscito.

## 5. Fonti

- Fatti del protocollo: la [serie di patch apple-bce](https://lkml.rescloud.iu.edu/2503.1/00644.html) proposta a Linux (GPL: letta per i fatti, nessuna riga copiata).
- Code del BCE: driver apple_bce di FreeBSD (BSD-2-Clause, Abdelkader Boudih).
- Canali: [kekrby/t2-better-audio](https://github.com/kekrby/t2-better-audio) e il progetto del §3.
