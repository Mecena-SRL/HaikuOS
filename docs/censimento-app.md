# Censimento delle app di sistema (28/12/2026)

Richiesta di Ivan: censire tutte le app, portarle fuori dal kernel, integrarle nel sistema grafico, studiarle una per una.

## Come leggerlo

- **Dove gira.** *Isolata*: programma a sé, fuori dal kernel. *Interna*: dentro la scrivania, che oggi è nel kernel. *Kernel*: codice del kernel a schermo intero.
- **Mattoni.** *Sì*: intestazione, menu, campi ed elenchi di sistema (`lato`, `gruppo`, `elenco`, o i comandi delle app isolate). *In parte*: intestazione e menu di sistema, corpo disegnato a mano. *No*: disegno suo.
- **Uscita.** Spostando la scrivania in un processo suo (`docs/scrivania-fuori.md`) tutte le app *interne* escono dal kernel insieme, senza toccarle. La colonna dice quanto pesa poi dare a ognuna un processo suo: **F** fatto, **P** poco (il cuore c'è o sono poche righe), **M** medio (va estratto il cuore), **G** grande (servono anche chiamate di sistema nuove).
- **Manca** viene dai limiti scritti nei documenti; «da studiare» dove nessuno ha ancora confrontato l'app con le migliori.

## App in finestra

| App (modello) | Dove gira | Mattoni | Cosa manca | Uscita |
|---|---|---|---|---|
| Testo (Kate) | Isolata | Sì | più schede e vista divisa da studiare | F |
| Calcolatrice (GNOME) | Isolata | Sì | appunti, modi Programmatore e Finanza, valute | F |
| Orologio (GNOME Orologi) | Isolata | Sì | suono degli avvisi e il resto dei limiti in carta-e-luce §6 | F |
| Calendario (Merkuro) | Isolata | Sì | sincronizzazione; ripetizioni solo semplici, niente attività | F |
| Contatti (GNOME) | Isolata | Sì | foto, gruppi, più rubriche | F |
| Posta (KMail) | Isolata | Sì | posta vera in rete da verificare | F |
| Telefono | Isolata | Sì | modem finto: serve quello vero | F |
| Dizionario (GNOME) | Isolata | Sì | dizionario piccolo; da studiare | F |
| Strumenti (Sensori KDE) | Isolata | Sì | nessun driver di sensore | F |
| Foto (GNOME Foto, Loupe) | Isolata | Sì (comandi) | visore senza ingrandimento; vedi [foto.md](foto.md) §7 | F |
| Musica (GNOME Musica) | Isolata | Sì (comandi) | playlist, coda da vedere; vedi [musica.md](musica.md) | F |
| Anteprima (Okular) | Immagini isolate; PDF e documenti interni | Sì | cuore comune per le pagine (`pagine.rs`) | M |
| File (Dolphin) | Interna | Sì | da studiare contro Dolphin; ricerca indicizzata | G |
| Carta / Documenti (Writer) | Interna | In parte (pagina sua) | immagini, tabelle e stampa da studiare | P (`cartacore` c'è) |
| Griglia (Calc) | Interna | In parte | 64×26 celle da 24 caratteri, niente formati, grafici, fogli | M |
| Scena (Impress) | Interna | In parte | solo titolo e testo: niente immagini, forme, note, transizioni | M |
| Terminale (Konsole) | Interna | In parte | da studiare contro Konsole | G (processi e file) |
| Impostazioni (KDE) | Interna | Sì | Rete in sola lettura, suggerimenti con «Risolvi» | G (comanda tutto il sistema) |
| Browser (Web, Falkon) | Interna | Sì | **ha un thread**; elenco in `docs/browser-roadmap.md` | G |
| Messaggi | Interna | Sì | confronto e gruppi veri da studiare | M (`messaggicore` c'è, serve la rete) |
| Fotocamera | Interna | In parte | programma Pro, video in formato comune | M (serve il flusso della webcam) |
| Password | Interna | In parte | codice a tempo da sé, togliere una persona dal cassetto | P (`passwordcore` c'è) |
| Appunti | Interna | In parte | da studiare | P (`appunticore` c'è) |
| Gestionale e Officina | Interna | In parte | vedi `docs/gestionale.md` | P (`gestionalecore` c'è) |
| Informazioni | Interna | Sì | temperature, frequenze, nomi delle schede | P |
| Caratteri | Interna | Sì | fatto (`docs/carta-e-luce.md`); resta la scelta nei menu di Carta e Scena | P |
| Server (Cockpit) | Interna | Sì | permessi per servizio non applicati; 2 servizi su 6 collegati | G |
| Dischi (GNOME Dischi) | Interna | Sì | **ha un thread** | G |
| Diapason | Interna | Sì (banco suo) | **ha un thread** | G |
| Installa (pacchetti), Proprietà | Interne | Sì | da studiare | P |

## A schermo intero o fuori dalla scrivania

Questi li prende il thread «Portare Haiku Studio e i giochi in finestra», tranne l'installatore.

| Programma | Dove gira | Finestra | Mattoni | Cosa manca | Uscita |
|---|---|---|---|---|---|
| Haiku Studio | App isolata a pixel (`apps/studio`) | Sì | No (disegna l'interno da sé) | colori e barre di sistema, Nuovo/Apri, traduzioni, audio | M |
| Wilkanoid | App isolata a pixel (`apps/wilkanoid`) | Sì | No | record e salvataggi, audio, controller | S |
| Scacchi | App isolata a pixel (`apps/scacchi`) | Sì | No | salvare le partite (PGN), colori di sistema | S |
| Carte napoletane | App isolata a pixel (`apps/carte`) | Sì | No | punteggi salvati, colori di sistema | S |
| Installa HaikuOS | Kernel (`installmode.rs`), solo da chiavetta | No | In parte | resta a parte: parte prima della scrivania | M |

Kart, platformer, rpg, gwent, pinball, carte e gestionale di città (`games/`) non sono nel kernel: nel sistema non si aprono.

La «vecchia scrivania» (`gui/`, ciclo in `x86/kernel/src/main.rs`) parte solo sui computer con poca memoria: è lì che i giochi girano senza l'interfaccia di oggi.

**Fuori censimento:** blocco schermo e accesso (restano nel kernel, percorso fidato), Moviola (per ora solo la prova cliccabile, ha i suoi thread), Archivi (funzione di File, ha un thread), programmi Linux, Windows e Mac.

## Ordine consigliato per i thread

1. **File**: è la porta di tutto il resto.
2. **Carta**, poi **Griglia** e **Scena**: il lavoro di tutti i giorni, con le mancanze più grosse.
3. **Impostazioni** e **Terminale**.
4. **Foto, Musica, Anteprima**.
5. **Posta, Calendario, Contatti, Messaggi, Telefono** (serve la rete vera: meglio insieme o in fila).
6. **Testo, Calcolatrice, Orologio, Dizionario, Appunti, Gestionale, Password**.
7. **Fotocamera, Informazioni, Caratteri, Strumenti, Server, Installa**.

Browser, Diapason, Dischi: hanno già il loro thread.
