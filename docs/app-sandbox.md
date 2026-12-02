# App in sandbox con risorse dinamiche

> Stato: prototipo host (`mk/src/sandbox.rs`, 11 test in `mk/tests/sandbox.rs`, prova all'avvio in QEMU x86-64 e ARM64). Le quote vere le decide il registro del monolite (`mk/src/ledger.rs`); i test usano quello vero. Le ipotesi non verificate sono segnate **da verificare**.
> Livello 4 di [microkernel-layers.md](microkernel-layers.md).

## 1. L'idea

Ogni app crede di girare da sola su una macchina sua. Quella macchina è la sua quota: thread CPU, percentuale di GPU, RAM, VRAM.

- All'avvio riceve solo il **minimo** dichiarato nel manifest.
- Quando le serve potenza, **chiede** una quota totale. Il monolite concede tutto o una parte.
- Non supera mai il **tetto** del manifest, anche con la macchina libera.
- Quando è in attesa, il monolite si riprende la parte non fissa.
- Il sistema tiene sempre libera una **riserva** (5-10% di CPU, GPU, RAM, VRAM; almeno 1 thread). Nessuna app può prenderla.
- Una quota **fissa** (`pin`) resta all'app anche se vuota, pronta all'uso.

Esempio: un gioco parte con 1 thread e 5% di GPU, chiede 4 thread e 40% di GPU, li ottiene se ci sono, torna a 1 thread in pausa.

## 2. Due metà, per fiducia

| Metà | Dove gira | Cosa fa |
|---|---|---|
| `AppLayer` | dentro l'app | Vede la `Machine`, manda chiamate, legge risposte. **Non fidato.** |
| `Sandboxes` | nel monolite | Tiene permessi, tetto e quota di ogni app. Taglia ogni richiesta prima del registro. |
| `Quota` (ledger) | nel monolite | Concede le risorse vere e difende la riserva. Thread del monolite. |

Ogni controllo si fa nel monolite. Se l'app manomette il proprio layer, ottiene comunque solo ciò che le spetta.

## 3. Permessi

Insieme a bit di `haiku-caps`: `DISPLAY`, `INPUT`, `AUDIO`, `FS_READ`, `FS_WRITE`, `NET`, `SPAWN`.

- Fissati all'avvio dal manifest.
- **Revoca**: il monolite toglie un permesso (`revoke`). Non si riaggiungono.
- Le risorse seguono i permessi: senza `DISPLAY` niente GPU né VRAM. Revocando `DISPLAY`, GPU e VRAM tornano al sistema.
- Se il permesso tolto serve al minimo dell'app (es. un gioco che parte con GPU), l'app non può girare: viene chiusa e tutto torna al sistema.
- Un manifest che chiede GPU nel minimo senza `DISPLAY` viene rifiutato.
- Un'app parla solo col monolite: nessuna regola app → app né app → driver sul bus.

## 4. Contratto di traduzione

Messaggi da 12 byte (entrano nei 64 del bus), little-endian, senza puntatori. Lo stesso binario di app funziona su GBA, ARM64 e x86-64: cambia solo il layer sotto. **da verificare** quando esisterà un binario di app portabile (oggi le app sono compilate per architettura).

| Byte 0 | Nome | Resto |
|---|---|---|
| `1` | `Want` | quota totale: thread u16, GPU % u8, RAM KB u32, VRAM KB u32 |
| `2` | `Idle` | — |
| `3` | `Exit` | — |
| `0x81` | `Granted` | quota ora in vigore (stesso formato) |
| `0x82` | `Denied` | motivo: `0` app sconosciuta, `1` messaggio non valido, `2` quota negata |

`Want` è la quota totale desiderata, non un incremento: chiedere meno restringe.

## 5. Passi

1. `launch`: controlla id e manifest, apre solo il canale app ↔ monolite, chiede il minimo al registro.
2. `serve`: il monolite legge i messaggi, taglia a permessi e tetto, chiama il registro, risponde.
3. `poll`: l'app aggiorna la propria `Machine`.
4. `Exit`: tutto torna al sistema, l'id si libera.

## 6. Cosa manca

- **Isolamento vero.** Senza ring 3 e memoria separata (`memiso`) il layer è convenzione. Vedi [gap-analysis.md](gap-analysis.md).
- **Applicazione nel kernel.** Lo scheduler (`sched/`) deve rispettare i thread concessi; la memoria deve fermarsi alla RAM concessa. **da verificare**.
- **GPU %.** Serve un modo per dividere i core GPU per app (code o fette di tempo). **da verificare** su virtio-gpu e hardware vero.
- **Chi chiede.** Oggi l'app chiede da sola. Ipotesi: il monolite misura il carico e propone. **da verificare**.
- **Prova in QEMU.** Fatta come autotest all'avvio (`sandbox::selftest`, riga `[ok] sandbox app` in `x86/scripts/test-qemu.sh` e `arm64/scripts/test-qemu.sh`). Gira dentro il kernel, non ancora con un'app vera in un processo separato.
