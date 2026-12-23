# Livelli dei microkernel e app in sandbox

> Stato: bozza di design. Il primo pezzo di codice è il canale `mk/src/bus.rs` (host, 7 test). Le ipotesi non verificate sono segnate **da verificare**.
> Legato a [resource-microkernels.md](resource-microkernels.md) (contratto per risorsa), [process-management.md](process-management.md) (processi e messaggi), [fusion-gpu.md](fusion-gpu.md), [rete-architettura.md](rete-architettura.md).

## 1. Il modello in breve

Cinque livelli, dal basso verso l'alto:

1. **Driver di risorsa (microkernel hardware).** Uno per classe di dispositivo: CPU, GPU, memoria, storage, rete, audio, input, schermo, alimentazione. Parlano con l'hardware (registri, DMA, interrupt) e con nessun altro.
2. **Microkernel di comunicazione.** Instradano i messaggi tra driver e verso il monolite. Non decidono risorse: applicano solo le regole concesse.
3. **Monolite.** Decide quote (memoria, tempo di CPU, banda), priorità, avvio e stop dei driver. È l'unico che cambia regole e stato.
4. **Microkernel di app (layer di sandbox).** Sta tra ogni app e il monolite. Dà all'app un'interfaccia "nativa" e traduce le sue chiamate in richieste al monolite.
5. **App.** Non sanno su quale architettura girano né quante risorse hanno davvero.

Conseguenza pratica: l'app non viene compilata per 32, 64 bit o ARM. Il layer di app parla con il monolite in forma neutra (messaggi a dimensione fissa). Il codice specifico dell'architettura sta solo nei driver.

## 2. Diagramma (testo)

```
 App A        App B        App C          <- 5 app (sandbox, nessun accesso diretto)
  |            |            |
 [layer A]    [layer B]    [layer C]      <- 4 microkernel di app (una per app)
  \            |           /
   +----- canale (bus) ---+               <- 2 comunicazione: regole fisse, messaggi 64 byte
            |
      MONOLITE  (quote, priorità, stop)   <- 3 decide; unico che cambia regole
            |
   +--------+---------+---------+
 [CPU]   [GPU]    [RETE]    [STORAGE] ... <- 1 driver di risorsa (uno per dispositivo)
   |        |         |          |
  hw       hw        hw         hw
```

Regole di flusso:
- App → layer di app → monolite. Mai app → driver.
- Driver → monolite (stato, completamenti, errori). Driver → driver solo con una regola del monolite, tramite il canale.
- Il monolite non manda dati di app ai driver senza una concessione esplicita (pagine o quota).

## 3. Cosa esiste oggi (verificato nel repo, `origin/main`)

| Pezzo | Dove | Stato |
|---|---|---|
| Contratto per risorsa: manifest, stato, coda fissa, `plan`/`activate` | `mk/src/lib.rs` | fatto, testato |
| Canale fisso con regole, stop, coda per endpoint | `mk/src/bus.rs` | 7 test host |
| GPU simulata dietro il canale | `mk/tests/bus_gpu.rs` | 3 test host |
| Coda SPSC in memoria condivisa + campanello (`Link` = `down` + `up`) | `mk/src/ring.rs` | 2 test host (uno a due thread) |
| Guasti: watchdog, riavvio con limite, poi stop; messaggio `[0xFF, ep, motivo, riavvii]` | `mk/src/supervisor.rs` | 2 test host |
| Canale verso un driver: buffer con proprietario (controllo DMA software), messaggi da 12 byte, guasto → riavvio/stop | `mk/src/chan.rs` | 3 test host |
| Rete dietro il canale: virtio-net, e1000, usb-net (`MkPort`), frame per concessione (nessuna copia; host: 1,7x più veloce della copia, 12 KB in meno per scheda) | `x86/kernel/src/nic.rs` | DHCP e aggiornamento firmato verdi in QEMU |
| ARM64: schermo (ramfb), suono (virtio-sound), tocco (virtio-input) dietro il canale | `arm64/src/mkdev.rs` | tutti i test QEMU ARM64 verdi |
| IOMMU VT-d: dominio di base (identità 0..4 GB) e dominio isolato per dispositivo; guasti letti | `mk/src/vtd.rs` (formati, 2 test host), `x86/kernel/src/iommu.rs` | `test-iommu.sh` (q35): DMA AHCI fuori zona bloccato. Feature `iommu`, spenta di default |
| Campanello tra core: driver sul core 1, monolite sul core 0. Polling, IPI a ogni messaggio, adattivo (gira a vuoto ~2000 giri, poi `hlt`; IPI solo se dorme) | `x86/kernel/src/mkbell.rs`, `Rx::recv_ready` | QEMU TCG: polling 1,3 µs, IPI 69 µs, adattivo 1,3 µs. **da verificare** su hardware |
| Schermo di una GPU dietro il canale: flush e attesa (`ScreenDev`) | `x86/kernel/src/gpus.rs` | QEMU virtio-gpu |
| Concessione: buffer del chiamante prestato per una sola chiamata (`call_rw`, `call_ro` in sola lettura), senza copia | `mk/src/chan.rs` | test host |
| Dischi dietro il canale: IDE, AHCI, NVMe (`MkBlock`), letture/scritture per concessione | `x86/kernel/src/blkdev.rs` | `test-storage.sh` verde, prestazioni invariate **da verificare** su hardware |
| Audio: motore unico nell'interrupt del timer, chi suona scrive in un tubo e non tocca la scheda | `haudio/`, `x86/kernel/src/snd.rs` | `test-audio.sh`, `test-voce.sh`: suono registrato |
| Quota di banda per driver (`set_budget`, `new_period`, `QUOTA_ERR`) e contatori per `Usage` | `mk/src/chan.rs` | test host |
| CPU dietro il canale: un microkernel per pacchetto (`CpuMk`), federazione nel monolite per due o più processori (NUMA, P/E, SMT, guasti) che sceglie i core delle app e un organizzatore che sposta i thread mentre girano, catalogo da Linux v7.4 e XNU | `cpu/`, `x86/kernel/src/cpumk.rs`, `arm64/src/cpumk.rs`, [cpu-microkernel.md](cpu-microkernel.md) | 36 test host; `x86/scripts/test-cpu.sh` (5 macchine, fino a 4 socket) e `arm64/scripts/test-cpu.sh` (4 macchine) verdi in QEMU |
| Autoconfigurazione: RAM ARM64 dal device tree, VRAM x86 dal registro della scheda | `mk/src/fdt.rs`, `arm64/src/main.rs`, `x86/kernel/src/fb.rs` | QEMU: 128/512 MB, VRAM 64 MB |
| Prova del canale all'avvio (code, guasti, watchdog, isolamento) | `mk/src/selftest.rs` | verde in QEMU x86-64 e ARM64 |
| Monolite simulato: registro, quote, allowlist messaggi | `sim/src/lib.rs` (`Monolith`) | fatto, testato in simulatore |
| Federazione delle GPU: più schede e il processore come una sola `Gpu`, lavori divisi o in parallelo, guasti | `fusion/src/team.rs`, `x86/kernel/src/gpus.rs`, [fusion-gpu.md](fusion-gpu.md) | 13 prove con schede finte; QEMU: GPU virgl più processore. Mai su due GPU vere |
| GPU: lingua dei programmi, contratto dei driver, scheda di riferimento | `hgpu/`, [gpu-api.md](gpu-api.md), [gpu-driver.md](gpu-driver.md) | fatto |
| Driver virtio-gpu dietro il contratto | `gpudrv/src/virtio.rs`, [virtio-gpu.md](virtio-gpu.md) | QEMU 2D e virgl |
| Driver Intel dall'8ª all'11ª generazione | `gpudrv/src/intel.rs`, `x86/kernel/src/igpu.rs`, [gpu-intel.md](gpu-intel.md) | scheda finta di 12 modelli. Mai su una scheda vera |
| Driver AMD Navi 10, 12 e 14, firmware nella sandbox | `gpudrv/src/amd.rs`, `x86/kernel/src/agpu.rs`, [gpu-amd.md](gpu-amd.md) | scheda finta di 5 modelli, coi firmware veri. Mai su una scheda vera |
| Driver NVIDIA Pascal (GT 1030, GTX 1050-1080 Ti), firmware nella sandbox | `gpudrv/src/nvidia.rs`, `x86/kernel/src/nvgpu.rs`, [gpu-nvidia.md](gpu-nvidia.md) | scheda finta di 5 modelli, coi firmware veri. Mai su una scheda vera |
| Rete: schede (virtio-net, e1000, USB CDC-ECM), `smoltcp` nel kernel, NAT, WireGuard | `net/`, `nic.rs`, `router/`, `wg/`, `docs/rete-architettura.md` | provati in QEMU; **non ancora driver separati dal kernel** |
| Processi: tabella fissa, messaggi a 64 byte solo tramite monolite | `docs/process-management.md`, `sim/src/process.rs` | simulato |

## 4. Cosa manca

- **Canale nel kernel: fatto a metà.** Code, campanello e guasti girano nei due kernel (QEMU). Mancano: la mappatura della coda in due spazi di indirizzi (serve ring 3) e la notifica con interrupt (oggi polling). **da verificare** il costo di IPI/SGI.
- **Driver GPU e rete come microkernel separati.** Oggi girano nel kernel: la GPU è dietro il contratto `hal::Gpu`, e solo lo schermo passa dal canale `mk`. Il passo è dar loro uno spazio di memoria proprio.
- **Isolamento.** Le app girano ancora in ring 0 (secondo il lavoro in corso su APIC/hlt #461 e W^X #459). Il passo successivo è ring 3 con memoria separata. Senza questo, il layer di app è solo convenzione.
- **Layer di app.** Prototipo per le quote e i permessi: [app-sandbox.md](app-sandbox.md), `mk/src/sandbox.rs`. Mancano i messaggi per file, disegno, rete, audio.
- **Background e clock basso.** Da definire. Ipotesi: la CPU va a frequenza minima quando tutti i processi sono fermi (`hlt` già usato); i task in background hanno quota di tempo bassa dal monolite (`sched/`, `mk/src/ledger.rs`). **da verificare** il guadagno di energia su hardware vero.
- **DNS e rete per le app.** Il DNS del router ha cache e IPv6 ancora da fare (`docs/rete-architettura.md`). Il layer di rete per le app va dopo.

## 5. Regole del canale (`mk/src/bus.rs`)

1. Endpoint `0` = monolite, gli altri hanno id fissi decisi dal monolite.
2. Solo il monolite aggiunge regole `from -> to` (`allow`). Un messaggio non concede né modifica diritti.
3. Messaggio a dimensione fissa: `MSG_BYTES` = 64. **da verificare** sul profilo GBA.
4. Coda fissa per endpoint. Coda piena → `Full`, il mittente decide se riprovare.
5. Endpoint fermo (`stop`) → `Stopped` in invio, sia come mittente sia come destinatario. Il suo residuo si legge ancora.
6. Errore o stop di un driver non tocca gli altri (test `fermo_di_un_driver_non_tocca_gli_altri`).

## 6. Prossimi passi

1. ~~Collegare un driver GPU simulato al monolite con il canale.~~ Fatto in `mk/tests/bus_gpu.rs` (3 test host): richieste monolite→GPU, risultati GPU→monolite, GPU fermo, rete senza regola verso la GPU. Il payload è 12 byte (id + op).
2. ~~Spostare la rete dietro il canale.~~ Fatto: scheda → `chan` → stack, `smoltcp` invariato. Studio GPU: [gpu-nvdriver-studio.md](gpu-nvdriver-studio.md).
3. Ring 3 e memoria separata per una app di prova (dipende dal lavoro su APIC/W^X).
4. ~~Definire il layer di app con il set minimo di messaggi.~~ Quote e permessi fatti in `mk/src/sandbox.rs` (10 test host); file, disegno, rete e audio da aggiungere.

## 7. Da verificare

- Dimensione del messaggio (64 byte) e della coda sulla GBA (RAM 288 KB).
- Notifica dal driver al canale: scelto l'adattivo (vedi tabella). Costo dell'IPI su hardware vero e su ARM64 (SGI) **da verificare**.
- Come l'IOMMU limita il DMA dei driver separati. Design: [firmware-sandbox.md](firmware-sandbox.md).
- Effetto reale del clock basso e degli stati di riposo sull'energia.
