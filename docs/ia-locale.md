# IA locale (studio e piano, 28/12/2026)

Richiesta di Ivan: un'IA dentro il sistema, tipo Apple Foundation Models: tutta in locale, pronta al primo avvio senza rete,
da terminale, da una chat e dentro le app; occhi, orecchie, voce, lettura del testo nelle immagini, codice.

## 1. Come fa Apple

| Punto | Dichiarato da Apple | Misurato o dedotto da altri |
|---|---|---|
| Modelli sul dispositivo | AFM 3 Core: 3 miliardi di parametri, densi. Core Advanced: ~20 miliardi sparsi, 1-4 attivi [1] | file degli esperti da 4,95 GB [2] |
| Sparsità (MoE) | un blocco fisso sceglie gli esperti e li cambia ogni tanto; il resto resta in flash [1] | riscelta ogni ~32 parole-pezzo (in parte supposta) [2] |
| Compressione | 2 bit per peso, addestrata apposta (QAT); tabella 4 bit, memoria di conversazione 8 bit (modello 2025) [3] | |
| Specializzazioni | adattatori LoRA di rango 32, da rifare a ogni versione del modello [3] | |
| Uscita guidata | il formato è uno schema; un demone di sistema vincola la generazione [3] | |
| Strumenti | l'app dichiara le funzioni; nomi e argomenti inventati sono impossibili [3] | |
| Contesto | 4096 nella documentazione [4] | 8192 nella prova su M3 Max, macOS 27 [2]: gli 8k di Ivan tornano |
| Perché non scalda | «ottimizzato per Apple silicon» [1] | gira sul Neural Engine a ~4-5 W con la GPU ferma [2]; Ollama usa la GPU |

**Che cosa non si copia:** il Neural Engine. Sul MacBook 2013, sul 2019 (Intel) e sul PC con GTX 1060 si calcola con
processore o scheda video: più watt e più caldo di un Mac recente, qualunque programma si scriva. Si riduce il danno con
modelli piccoli, priorità bassa, core limitati dal monolite e modello scaricato dalla memoria quando non serve.

**Addestrare da zero** un modello di quel livello non è alla nostra portata. Si parte da pesi aperti già compressi; più
avanti adattatori LoRA sui modelli piccoli (addestrabili sulla GTX 1060). «Da zero in Rust» vale per il motore.

## 2. I modelli

Pesi misurati sui file GGUF di Docker Hub (`ai/…`), in GB.

| Compito | Scelta | Licenza | Peso | Nota |
|---|---|---|---|---|
| Testo, codice, immagini (leggero) | Qwen3.5 0.8B Q4 | Apache 2.0 | 0,53 + 0,20 occhi | 201 lingue, italiano; contesto 262k |
| idem (medio) | Qwen3.5 4B Q4 | Apache 2.0 | 2,74 + 0,67 | |
| idem (grande) | Qwen3.5 9B Q4 | Apache 2.0 | 5,68 + 0,92 | GTX 1060 6 GB: in parte sul processore |
| MoE (32 GB di RAM) | Gemma 4 26B-A4B QAT | Apache 2.0 | 14,25 + 1,19 | 3,8 miliardi attivi |
| Testo nelle immagini (OCR) | PP-OCRv6 small (7,7 M parametri) | Apache 2.0 (PaddleOCR) | < 0,1 | 0,6 s a pagina su Xeon [5]; molto più leggero di un modello che vede |
| Ascolto | Parakeet TDT 0.6B v3 | CC-BY 4.0 (citare NVIDIA) | ~0,7 | italiano compreso |
| Voce | la nostra (`voce/`), Kokoro dopo | Apache 2.0 | 0,001 / 0,09 | |
| Ricerca per significato | Granite Embedding 278M multilingue | Apache 2.0 | 0,56 (0,3 a 8 bit) | per «trova quel documento che parlava di…» |

Da riverificare sulla scheda ufficiale prima di ridistribuire: licenza di ogni file (il GGUF di Gemma 4 di terzi scrive
ancora «gemma»), PP-OCR e Parakeet. Scartati per ora: Qwen4 35B-A3B (35 GB), DeepSeek e simili (troppo grandi).

## 3. Taglie e ISO

| Taglia | Macchina | Modello | Con occhi, orecchie, OCR, ricerca |
|---|---|---|---|
| Leggera | 4-8 GB (MacBook 2013) | 0.8B | ~2 GB |
| Media | 8-16 GB | 4B | ~5 GB |
| Grande | 16-32 GB o GTX 1060 | 9B | ~8 GB |
| Esperti | 32 GB o più | 26B-A4B | ~17 GB |

L'installer guarda RAM, core e scheda video e propone la taglia; si può cambiare dopo.

Tutte insieme fanno ~27 GB. GitHub accetta file sotto i 2 GB ciascuno, senza tetto sul totale. Proposta:
- **ISO base**: sistema + taglia leggera (funziona subito, offline, ovunque);
- **ISO completa**: tutte le taglie, pubblicata a pezzi da meno di 2 GB che uno script riunisce; chiavetta da 32 GB.

## 4. Contesto più lungo e compattazione

Qwen3.5 tiene l'attenzione piena solo in 1 strato su 4; gli altri hanno uno stato di misura fissa. Per lo 0.8B:
~24 KB di memoria a pezzo di testo oggi (virgola mobile a 32 bit), 6 KB a 8 bit: 32k ≈ 800 MB oggi, 200 MB a 8 bit.
Obiettivo: 16k sulla leggera, 32k+ sulle altre. Quando il contesto è all'80%: si tengono istruzioni, strumenti e ultimi scambi, il resto diventa un riassunto
scritto dal modello; i documenti lunghi non entrano interi, si cercano a pezzi (ricerca per significato).

## 5. Dove vive

Un **servizio isolato fuori dal kernel** (nel kernel niente):
- una sola copia dei pesi, letta dal disco a pezzi e condivisa; le app mandano richieste, non caricano modelli;
- core e memoria concessi dal monolite, priorità sotto l'utente, pesi liberati dopo un po' di silenzio;
- il calcolo oggi sul processore (AVX2), poi sulle schede video con la lingua `hgpu` e gli stessi file di pesi.

**App e strumenti.** Ogni app dichiara una volta le sue azioni nello strato dell'interfaccia di sistema (i verbi dei
menu): nome, descrizione, argomenti, effetto (`legge`, `modifica`, `invia`). Il motore le usa come strumenti, con uscita
vincolata allo schema; verso l'esterno si parla MCP (`suite/src/mcp.rs`), e si possono leggere server MCP altrui.

**Sicurezza.** L'IA vede solo ciò che l'utente le dà; `modifica` e `invia` chiedono conferma; il testo letto da file,
pagine e messaggi è un dato, mai un ordine (e le azioni proposte dopo averlo letto chiedono sempre conferma).

## 6. Piano a passi

1. Motore `ia/`: legge GGUF, tokenizza, fa girare Qwen3.5 sul processore; confrontato con llama.cpp (MIT).
2. Comando `ia` nel terminale: domanda e risposta, chat con contesto e compattazione.
3. Uscita vincolata a uno schema e chiamata di strumenti.
4. Servizio nel sistema (con «Spostare le app fuori dal kernel») e installazione dei pesi sul disco.
5. Finestra di chat e contratto delle azioni per le app.
6. OCR, ricerca per significato, ascolto, immagini.
7. Scheda video (con «Perfezionare il nostro motore grafico»), NEON per ARM64.

## 7. Passo 1, fatto: il motore `ia/`

`cd ia && cargo run --release -- modello.gguf "domanda"`. Stessi token di llama.cpp (anche emoji e giapponese) e stessa
risposta in greedy. I pesi si prestano da un blocco di byte (`Model`), ogni conversazione ha la sua `Session`.

Misure su un server a 4 core virtuali con AVX2 (non sono le macchine di Ivan):

| Modello | 1 core | 4 core | llama.cpp 1 / 4 core | RAM di picco |
|---|---|---|---|---|
| 0.8B | 9 parole-pezzo/s | 16-17/s | 13 / 27 | 0,6 GB |
| 2B | | 10/s | | 1,3 GB |

**Qualità:** lo 0.8B parla bene italiano ma **inventa i fatti** (fiumi e lunghezze sbagliati, come con llama.cpp); il 2B
sbaglia meno ma sbaglia. Le taglie piccole vanno bene per riassumere, riscrivere, ordinare e usare strumenti sui dati
dell'utente; per i fatti serve dare al modello il documento, o una taglia più grande.

**Passo 2 (chat e azioni), `ia/src/chat.rs`.** La conversazione si compatta a 3/4 del contesto (di base 8192): resta
l'ultimo scambio, il resto diventa un riassunto scritto dal modello. Un'app dichiara le azioni così:

```rust
Azione { nome: "leggi_agenda", descrizione: "Legge gli appuntamenti di un giorno",
         argomenti: &[("giorno", "il giorno, per esempio domani")], effetto: Effetto::Legge }
```

`Chat::chiedi` torna il testo e, se il modello la chiede, una `Chiamata` con `conferma` vero quando l'azione cambia o
invia qualcosa, o dopo che è entrato testo letto da fuori. Passano solo nomi e argomenti dichiarati. **Lo 0.8B non sa
chiamare le azioni** (nella prova scrive a parole), il 2B sì: la taglia leggera con le app è il 2B, finché non c'è
l'uscita vincolata (passo 3).

Ancora da fare sulla velocità: squadra di fili fissa, contesto a 8/16 bit, NEON per ARM.

**Impronta dei volti, `ia/src/volti.rs`** (per raggruppare le persone in Foto). SFace a 8 bit di opencv_zoo (Apache 2.0,
9,9 MB; `ia/scarica.sh` lo prende e controlla): `Volti::new(file)?.impronta(px, larga, x, y, lato)` con il quadrato del
rilevatore di Prisma dà 128 numeri, lunghi 1; stessa persona se il prodotto scalare passa `STESSA` (0,363). Il file in
virgola mobile dà le stesse uscite di onnxruntime (coseno 1,000). Su 60 persone di LFW, 4 foto a testa: stesse coppie
riconosciute 87%, persone diverse scambiate 0,4%; ~85 ms a volto su un core del server. Il rilevatore di Prisma, a 3
conferme, ne trova 159 su 240. Il file `volti-sface.onnx` è nella ISO (`docs/foto.md` §7).

**Dentro il sistema.** Nel Terminale, `ia <domanda>`, o la finestra Assistente (stessa conversazione). Il motore è `apps/ia`, un programma in un processo suo (ring 3)
che vede solo il modello e la sua memoria; il programma viaggia nel pacco
(`apps/bin/ia-x86_64.elf`, da ricopiare quando `apps/ia` o `ia/` cambiano); il kernel (`x86/kernel/src/ia.rs`) legge il
modello, un file grande (`docs/file-di-sistema.md`), alla prima domanda, in pagine prese in prestito dalla memoria unificata, e lo chiama
un passo (un token) alla volta: tra un passo e l'altro la scrivania risponde. A ogni passo il kernel fa entrare il
servizio anche sui core liberi (al più 7), che si dividono i conti; un core occupato non si aspetta. Se uno si guasta escono tutti entro un
millesimo di secondo e il servizio si chiude. Al kernel il servizio può solo tornare: le chiamate dei driver non sono sue. Prova: `x86/scripts/test-ia.sh qwen3.5-0.8b-q4.gguf`
(in QEMU senza KVM la risposta dello 0.8B arriva in circa 5 minuti con 4 core, 14 con uno). Sull'host, su un Xeon:
4 s con un core, 1,5 s con quattro. Limiti di oggi: contesto 4096,
circa 1 GB di RAM preso finché il sistema è acceso (2 GB col
modello medio). Due taglie: `qwen3.5-0.8b` sempre, `qwen3.5-2b` se scelto nell'installer (passo «Tu», consigliato quando
entra in memoria) e se al momento c'è posto; se no risponde il piccolo. I modelli li scarica `ia/scarica.sh` in `x86/build/grandi` prima di
`mkiso.sh` (lo fa il rilascio): stanno sulla chiavetta, l'installer li copia sul disco. Chi aggiorna un sistema già
installato non li riceve ancora, e da CD non si leggono.

**OCR (il testo nelle immagini), `ia/src/ocr.rs` sopra `ia/src/onnx.rs`.** Nel Terminale `ia leggi foto.png`.
PP-OCRv6 small (rilevatore, lettore, elenco dei caratteri: 31 MB, Apache 2.0, `ia/scarica.sh`) sul nostro esecutore
ONNX; sull'host una pagina in 2 s con 4 core. Le righe lette con poca sicurezza (icone, fregi) si scartano; i riquadri
sono diritti (niente testo ruotato) e la foto si riduce a 2048 di lato. I modelli si caricano alla prima richiesta.
Contratto per le app (Anteprima): `desk::ia::leggi(px, larga)` con i pixel 0x00RRGGBB, poi `ia::passo(&mut testo)` come
per la chat: il testo arriva una riga per volta. Prova sull'host: `IA_OCR=cartella cargo test --release --test ocr` in `ia/`.

**Ascolto (dalla voce al testo), `ia/src/ascolto.rs`.** Nel Terminale `ia ascolta nota.wav` (WAV a 16 bit).
Whisper base a 8 bit (codifica, scrittura, vocabolario: 76 MB, MIT, `ia/scarica.sh`) sul nostro esecutore ONNX;
riconosce da solo la lingua. Finestre di 30 s; il silenzio si salta. Sull'host 7 s di voce in 8 s con 4 core, quasi
tutto nella codifica (che costa uguale per 30 s). Le reti chiedono 768 MB in più, presi al primo ascolto e tenuti.
Contratto per le app: `desk::ia::ascolta(campioni, hz)` (un canale), `ia::wav` per leggere un file, poi `ia::passo`.
**Dettatura:** `ia detta` apre il microfono, smette dopo due secondi di pausa (dieci senza voce, un minuto al
massimo) e trascrive; per le app è `desk::ia::Dettatura`. `ia ascolta` legge anche i vocali di Messaggi (μ-law).
Mancano: altri formati audio e il modello grande (Parakeet, 630 MB). Prova sull'host: `IA_VOCE=cartella cargo test --release --test ascolto` in `ia/`.

**I modelli** stanno anche in una release nostra, `modelli-N` (`.github/workflows/modelli.yml`, N in `ia/VERSIONE`):
`ia/scarica.sh` li prende da lì e solo se manca dalle fonti.

**Versione completa, senza ricomporre niente.** Un modello che non sta nella ISO si scarica dalla release
`modelli-N` col suo `.SHA` e si copia nella cartella `HaikuOS` di una chiavetta FAT32 o exFAT: il sistema lo legge da
lì (e l'installer lo copia sul disco). `mkiso.sh` lascia fuori il modello medio se la ISO supererebbe i 2 GB, così la
pubblicazione non si ferma. Un file oltre i 2 GB (il 4B) non sta ancora né in una release né nel posto di memoria del
modello.

## Fonti

1. <https://machinelearning.apple.com/research/introducing-third-generation-of-apple-foundation-models>
2. <https://www.julien.org/blog/industry-perspectives/2026-10-25_exploring-apples-on-device-model-twenty-billion-parameters-in-flash/>
3. <https://arxiv.org/html/2507.13575v3>
4. <https://developer.apple.com/documentation/technotes/tn3193-managing-the-on-device-foundation-model-s-context-window>
5. <https://arxiv.org/pdf/2606.13108>
