# Modelli linguistici sul computer

> Stato: **funziona nel kernel x86-64**, provato in QEMU. **Mai provato su un PC vero né su una scheda grafica vera.** ARM64 non ha ancora questo servizio.

L'app **Assistente** fa parlare con un modello che gira sul computer: si scarica una volta, poi le domande e le risposte non escono di lì.

## Pezzi

| Dove | Cosa fa |
|---|---|
| `llm/` | il motore, `no_std`: legge i file GGUF, divide il testo in token, fa i conti, sceglie la parola dopo. Non sa niente del kernel: chiede memoria, core e schede al trait `Host` |
| `updfetch/src/pezzi.rs` | scarica un file grande a pezzi da 4 MB: riprende da dov'era, richiede il collegamento se scade, controlla dimensione e SHA-256 |
| `x86/kernel/src/mente.rs` | il servizio: rete, disco, memoria unificata, core e schede, al massimo 11 ms per giro della scrivania |
| `desk/src/modelli.rs` | ciò che l'app può chiedere (`Motore`, `Fai`) e il catalogo |
| `desk/src/apps/assistente.rs` | l'app |

## Cosa legge

- **Famiglie:** llama, qwen2, qwen3. Le altre si rifiutano con un messaggio, non si provano a caso.
- **Numeri:** F32, F16, BF16, Q4_0, Q5_0, Q8_0, Q4_K, Q5_K, Q6_K. In memoria diventano righe a 4 o 8 bit fatte per i nostri conti. Q4 e Q5_0 e Q8 restano esatti; Q5_K e Q6_K si arrotondano a 8 bit e occupano più che nel file.
- **Testo:** BPE (GPT-2, Llama 3, Qwen) e SentencePiece.

## Memoria e schede

- I pesi stanno nella memoria unificata ([fusion-memory.md](fusion-memory.md) §8): in RAM, compressi o su disco, secondo quanto si usano.
- Per ogni tipo di matrice si misura chi è più svelto, processore o scheda, nelle prime passate; poi lavora quello.
- Il discorso ricorda fino a 4096 token, meno se la memoria non basta. Quando è pieno si dimentica la parte più vecchia, non le istruzioni.

## Catalogo

Tre modelli, licenza Apache 2.0, ognuno a una versione precisa del file con la sua impronta. Provati col nostro motore: si danno gli stessi 40 token a noi e a llama.cpp e si confrontano i voti di tutte le parole possibili (1 = uguali) dopo il primo, il 18º e il 40º.

| Modello | File | Somiglianza dei voti | Token al secondo |
|---|---|---|---|
| Qwen3 0.6B Q8_0 | 639 MB | 0,9997 · 0,9998 · 0,9999 | 25 |
| Qwen3 1.7B Q8_0 | 1,8 GB | 1,0000 · 0,9997 · 0,9997 | 10 |
| Qwen3 4B Q4_K_M | 2,5 GB | 0,9669 · 0,9994 · 0,9987 | da 3 a 5 |

Le velocità sono del solo motore **su Linux**, quattro core Xeon a 2,1 GHz, senza scheda. Sulla stessa macchina llama.cpp ne scrive 14 col secondo: siamo a circa il 70%. Provato anche Qwen2.5 0.5B (0,9989 · 0,9992 · 0,9998), lasciato fuori perché risponde peggio: per lui la capitale d'Italia è Milano, e lo dice anche con llama.cpp.

Un altro modello si aggiunge scrivendo il suo indirizzo `https://….gguf`. Lì l'impronta non si conosce, quindi si controlla solo la dimensione.

## Prove

- `cd llm && cargo test --release`: un modellino vero (`tests/prova.gguf`, addestrato sui nostri documenti con `tools/llm-prova.py`) dice le stesse 32 parole di llama.cpp col processore e con una scheda finta, con poca memoria e a lotti; 1.500 file rovinati senza un crash.
- `cd desk && cargo test --release --test assistente`: l'app con un motore finto, anche a 480×272.
- `x86/scripts/test-llm.sh`: nel kernel, scarico con la linea che cade, apertura dal disco, risposta, cancellazione; poi di nuovo con la GPU 3D virtuale.
- `x86/scripts/test-llm.sh --vero file.gguf [RAM]`: lo stesso con un modello vero.
- `cargo run --release --example confronto` e `--example parla`: confronto dei voti e discorso, sull'host.

## Limiti

- I modelli piccoli sbagliano, anche con sicurezza: per quello da 1.7B l'Egitto è in Asia, per quello da 0.6B giallo e blu fanno bianco. L'app non sa quando succede.
- Un modello più grande della RAM gira solo se c'è lo spazio di scambio, e piano: dal disco si legge una pagina alla volta.
- Si risponde a un discorso alla volta, e i discorsi non si salvano.
- Una sola scheda lavora sulla stessa matrice; niente AVX-512 nei conti del processore.
