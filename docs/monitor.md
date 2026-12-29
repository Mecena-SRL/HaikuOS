# Monitor attività

Chi lavora nel computer, quanto pesa e da dove passa. Cuore `apps/monitorcore`, app isolata `apps/monitor` (la scrivania fa
da guscio in `desk/src/apps/monitor.rs` dove le app isolate non ci sono). Studio e prima versione del 28/12/2026.

## C'è
- **Cruscotto:** come va in una frase, poi processore, memoria con la sua pressione, grafica, rete e chi pesa di più.
- **Mappa del sistema:** app, servizi, kernel, microkernel, hardware, uno sopra l'altro. Ogni pezzo dice che cos'è e che cosa
  fa (`strati.rs`). Scegliendo un'app si accende **solo** quello da cui passa davvero adesso, coi numeri; scegliendo un pezzo
  si accendono le app che lo usano. Le linee sono più grosse dove passa più lavoro.
- **App e programmi, Servizi, Microkernel**, e una pagina per risorsa (processore core per core, memoria, grafica, dischi, rete).
- **A destra** la scheda di quello che è scelto: impatto in parole semplici, da dove passa, che cosa chiede al kernel, quote.
- **Chiudi** (come la ×: chiede se salvare) e **Ferma subito** (chiede conferma: non salva). I pezzi del sistema non si chiudono.
- **Modalità avanzata:** Storia (ultimi 10 minuti), Tempi (chi × dove, costo di una volta), Richieste per tipo. «Esporta»
  scrive tutto in un file di testo nei Documenti.
- **Terminale:** `monitor [app | dove | parti | richieste | tutto] [-n secondi] [-s]`, `ps`, `top`, `kill finestra`. `-s`
  scrive anche sulla porta seriale, per le prove in emulatore.
- **Ctrl+Maiusc+Esc** lo apre da ovunque; c'è anche nella schermata di Ctrl+Alt+Canc.
- Scrivania, telefono e schermi piccoli; frecce ovunque; chiaro e sera.

## Le misure
Il sistema scrive una riga per cosa, contatori che crescono dall'accensione; le percentuali escono dalla differenza fra due
letture (formato in `apps/monitorcore/src/foto.rs`). Si legge una volta al secondo e solo finché qualcuno guarda. Le
percentuali di app, servizi e microkernel sono di **tutto** il computer.

**I conti del tempo** (`x86/kernel/src/misure.rs`): ogni core ha sempre un conto aperto, *per chi* lavora e *in che luogo*.
Niente campioni: la somma dei conti è il tempo che i core hanno lavorato, letti nello stesso momento (`assesta`), e la prova
controlla che tornino entro lo 0,5%. Quello che non si misura è «–», mai un numero inventato.

Il suono è di chi suona: il lettore del sistema e il giro del motore audio vanno sul conto dell'app che ha avviato il brano
(`Engine::whose` in `haudio`); se suonano in più d'una, il giro resta al sistema.

Per chi scrive codice:
- lavoro nuovo in un luogo: `let _c = crate::misure::qui(luogo::RETE);` (per conto di chi c'è già) o `conto(chi, luogo)`,
  finché `_c` vive. Nella scrivania e nei file comuni ad altre macchine si usa `haiku_desk::misure`, che senza agganci non fa niente.
- servizio o microkernel nuovo: un luogo in `foto::LUOGO`, una riga in `righe()`, un pezzo in `strati::PEZZI` (due frasi semplici).
- la scheda grafica conta con `Host::worked` (`hgpu`), i dischi in `blkdev`, la rete in `nic`.
- la scrivania che esce dal kernel deve portarsi dietro `misure::Ganci`: senza, il Monitor dice «Niente misure».

## Ottimizzare con questo
`x86/scripts/test-monitor.sh [app…]` apre quelle app nel sistema vero e stampa tutte le tabelle. «dove» dice chi spende e in
quale luogo, «parti» quanto costa una volta e quante volte al secondo, «richieste» chi bussa troppo spesso.

Trovato così e sistemato (28/12/2026): un'app isolata ferma chiedeva 17.000 cose al secondo e pesava l'8,6% di un core, perché
`Idle` lasciava il core solo al tic dopo. Ora lo lascia subito (`smp::subito`): 250 richieste, 1,3%.

Il 29/12/2026: a computer fermo il ciclo principale si svegliava mille volte al secondo, ora dorme l'1% del tempo passato
dall'ultima cosa successa ([power.md](power.md), «A computer fermo»). I risvegli stanno nella riga `core` (tutti, poi quelli dal
sonno profondo). Per misurare il riposo: `monitor tutto -s -n 12`, che fra la prima lettura e l'ultima non legge.

Da guardare: la scrivania copia la finestra di ogni app isolata a ogni giro anche se non è cambiata.

## Manca
- La memoria delle app dentro il sistema e quella sulla scheda grafica di ogni app; i byte su disco e in rete per app.
- ARM64, i686 e scrivania fuori dal kernel: nessun aggancio, l'app lo dice.
- La storia c'è solo da quando il Monitor è aperto.

## Come si prova
`cargo test` in `apps/monitorcore`; `cargo test --test monitor` in `desk/`; `x86/scripts/test-monitor.sh`; anteprime `monitor`,
`monitor_mappa`, `monitor_app`, `monitor_pezzo`, `monitor_elenco`, `monitor_memoria`, `monitor_processore`, `monitor_avanzate`.
