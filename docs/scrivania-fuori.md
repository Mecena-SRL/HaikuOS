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
2. Kernel: processo grande, schermo e ingresso. **Fatto in prova** (`x86/scripts/test-scrivania.sh`, feature `scrivania-fuori`, programma passato da QEMU); di norma resta la scrivania interna. Il processo sta nello slot 0, su un core, senza prelazione; dipinge il processore.
3. Impostazioni (**fatto**: `desk/src/salvate.rs`, percorsi `impostazioni:/Nome`); file e salvataggi (**fatto**: documenti letti all'avvio e salvati, chiamate 0x110 e 0x120-0x124); audio (**fatto** per brani, filmati, voce e porte: chiamate 0x130-0x135; chi calcola il suono da sé o suona dal vivo è ancora muto); rete (**fatto** per il Browser: chiamate 0x138-0x13C, TCP e TLS restano nel kernel; stato di schede e VPN con la 0x13D; Wi-Fi e Bluetooth ancora no); app isolate (**fatto**: chiamate 0x150-0x159, le esegue il kernel come nella scrivania interna; i programmi installati ancora no); poi aggiornamenti, programmi Linux/Windows/Mac.
4. Passaggio: di norma parte quella fuori; quella interna si toglie dal kernel.
5. Poi, senza altre domande: dischi, rete e driver escono come servizi isolati, uno per volta, d'accordo con chi li scrive (GPU, audio, file system). Il processo per i driver c'è: `docs/driver-processo.md`.

## Per chi tocca un'app o la scrivania

- Niente ganci nuovi in `x86/kernel/src/desk.rs` senza dirlo al thread di questo lavoro: ognuno diventerà una chiamata di sistema.
- Il codice in `desk/` deve restare `no_std` e senza accesso diretto alla macchina: compila uguale dentro e fuori.
- Le misure del Monitor attività ([monitor.md](monitor.md)) passano da `haiku_desk::misure::Ganci`, messi dal kernel: fuori la scrivania deve tenere da sé i conti delle finestre (orologio e tabella) e chiedere il resto al kernel. Senza, il Monitor dice «Niente misure».
- Chiamate del processo: numeri da `0x100` in `x86/kernel/src/scrivania.rs`, stessi in `apps/scrivania/src/main.rs`.

Chi dipinge con la scheda video (`hdraw::Pittore`) e chi fa correre i programmi compilati (`haiku_gpu::jit::Prog`) sono già fuori dal kernel. Al processo basta dare loro le schede (`hdraw::Schede`: quali sono, l'orologio, le attese) e la casa (`jit::Casa`: pagine di codice e core), come fanno oggi `x86/kernel/src/{desk,smp}.rs`. Nel processo mancano un `hal::Gpu` che passi dalle chiamate (lavoro su Lanterna); finché non c'è, dipinge il processore.

## Cosa fa la scrivania interna e quella fuori ancora no

Prima di avviare quella fuori di norma (`x86/kernel/src/desk.rs`, `run`):
- utenti e accesso, in un programma piccolo isolato a parte (blocco, password, casa cifrata, messaggi, VPN e Wi-Fi salvati);
- Wi-Fi e Bluetooth (batteria, coperchio, sospensione, spegnimento e tavoli fatti: 0x106-0x107);
- dischi, chiavette, telefoni, fotocamere, webcam, stampanti;
- aggiornamenti, programmi installati, Server, IA, programmi Linux, Windows e Mac;
- secondo schermo, GPU (thread Lanterna), installazione dalla chiavetta, scrivania in caratteri sulla seriale.

La casa su disco (cartelle, etichette, note, registrazioni, Condivisa) è fatta: `custodia` con la chiamata 0x13E.

Da fare anche: le misure per Monitor attività (`misure::set`, PR 1694) e la macchina virtuale (`apps::macchina::set_ganci`, PR 1731).

## Accesso (disegno, da fare)

Un programma piccolo a parte, `apps/accesso`, disegna il blocco; la scrivania non vede mai la password.
- Il kernel tiene `/Library/Accounts` (`haiku_accounts`), controlla la password, conta i tentativi e apre la casa (`kfs::home`).
- `apps/accesso` chiede: nomi degli utenti, «entra (nome, password)», e per la casa rimasta con la password di prima «rimetti (chiave, nuova)».
- La scrivania parte solo dopo l'accesso e riceve nome, ruolo e la lista senza impronte. Per bloccare chiama il kernel, che ferma la scrivania e riavvia `accesso`.
- Impostazioni › Persone (aggiungi, togli, cambia password) diventa una chiamata al kernel: la conferma dell'amministratore la chiede `accesso`.
- Passi: 1) kernel: accesso e apertura casa come chiamate; 2) `apps/accesso` con lo schermo e la tastiera; 3) blocco dalla scrivania; 4) Persone.
- Prova: `test-accounts.sh` anche con la scrivania fuori.
