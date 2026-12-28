# La scrivania fuori dal kernel

Scelta di Ivan (28/12/2026): anche l'ambiente grafico esce dal kernel. Passo 9 di `docs/lanterna.md`.

## Confine

**Nel kernel** (solo ciò che comanda la macchina): processore, memoria, quote; schermo (modo video, buffer mostrati, puntatore); schede video (`hgpu/src/hal.rs`: lista di `Cmd` e `Code` controllati, risposta con un `Point`); tastiera, mouse e tocco; dischi e file system; rete; audio; USB e gli altri driver; blocco schermo e password (percorso fidato, come deciso per le app). Dischi, rete e driver possono uscire più avanti, uno per uno: non fanno parte di questo lavoro.

**Fuori, in un processo solo, la scrivania**: `desk/`, `hdraw/`, icone, caratteri, tutte le app ancora interne. Compone solo lei. Un solo processo alla volta ha il permesso «Schermo». Se si guasta, il kernel la riavvia; le app isolate restano vive e le loro superfici tornano (pagine dell'app lette in sola lettura, `Pixels`). Vulkan e il 3D restano nella sandbox di ogni app.

Più avanti le app interne escono anche dalla scrivania, una per una (`docs/app-sandbox.md`).

## Cosa serve al processo

| | |
|---|---|
| Spazio | ~23 MB di codice e dati costanti (misura: `apps/scrivania`), 160 MB di heap: pagine da 2 MB, non le 4096 pagine da 4 KB delle app |
| Fili | più fili sui core (`hvideo::team()`), o ridisegna 2-4 volte più piano |
| Codice generato | pagine scritte, poi eseguibili e mai più scrivibili (`paging::code`) |
| Chiamate | le tabelle di funzioni che `x86/kernel/src/desk.rs` passa oggi a `haiku_desk` (`set_hooks`, `set_stato`, …) diventano chiamate, un gruppo alla volta |

## Tappe (il sistema si avvia sempre)

1. `apps/scrivania`: la scrivania compila come programma a sé. **Fatto.**
2. Kernel: processo grande, schermo e ingresso. Parte solo con la scelta d'avvio di prova; di norma resta la scrivania interna.
3. File e salvataggi; poi rete, audio, impostazioni, aggiornamenti, app isolate, programmi Linux/Windows/Mac.
4. Passaggio: di norma parte quella fuori; quella interna si toglie dal kernel.

Chi dipinge con la scheda video (`hdraw::Pittore`) e chi fa correre i programmi compilati (`haiku_gpu::jit::Prog`) sono già fuori dal kernel. Al processo basta dare loro le schede (`hdraw::Schede`: quali sono, l'orologio, le attese) e la casa (`jit::Casa`: pagine di codice e core), come fanno oggi `x86/kernel/src/{desk,smp}.rs`.
