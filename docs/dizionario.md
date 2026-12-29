# Dizionario

Italiano e inglese, tutto senza rete. L'app è `apps/dizionario` (isolata), il lettore dei dati `dizionario/`
(`haiku-dizionario`, riusabile: cerca, voce, «forse cercavi»).

## C'è e manca (contro Dizionario del Mac, GNOME Wordbook, KDE)

| Cosa | Mac | GNOME/KDE | Noi |
|---|---|---|---|
| Definizioni ed esempi senza rete | sì | sì (inglese) | sì, 387.000 voci italiane |
| Forme di verbi e plurali («andrò» porta ad «andare») | sì | in parte | sì |
| Sinonimi e contrari da premere | sì | sì | sì |
| Traduzione italiano ↔ inglese | sì | no | sì, 52.000 parole inglesi |
| Pronuncia scritta e sillabe, origine | sì | in parte | sì |
| Risultati mentre si scrive, «forse cercavi» | sì | sì | sì |
| Indietro/avanti, recenti, preferite, parola a caso | in parte | sì | sì |
| Testo più grande | sì | sì | sì |
| «Cerca nel Dizionario» dalle altre app | sì, ovunque | in parte | tasto destro su testo scelto, in Testo e nelle app che dicono cosa è scelto |
| Ascoltare la pronuncia | sì | sì | manca (la voce di sistema `voce/` c'è) |
| Controllo ortografico mentre si scrive | sì | sì | sì, in Testo, Carta, Appunti, Posta e Messaggi: onda sotto, Alt+Invio corregge |
| «Aggiungi al dizionario», altre lingue nel correttore | sì | sì | manca |
| Correttore nel Browser e nei campi a una riga | sì | sì | manca |
| «Cerca» dal Browser, da Carta, da Posta | sì | in parte | manca |
| Definizioni inglesi, altre lingue, Wikipedia | sì | in parte | manca |

## Dati e licenze

Il file `dizionario.hdz` (14 MB) è un file grande del sistema ([file-di-sistema.md](file-di-sistema.md)): sta
nella ISO accanto ai modelli, **non** nel repo né nel kernel. Lo fa `dizionario/scarica.sh` (lo chiama la
pubblicazione): lo prende dalla nostra release `dizionario-N` (N in `dizionario/VERSIONE`; la fa
`.github/workflows/dizionario.yml`), se manca lo rifà dalle fonti fisse, e se non ci riesce l'immagine esce senza.
`dizionario/fai.py` è deterministico, e l'impronta è in `sistema/grandi.txt`: cambiati dati o `fai.py`, si
aggiornano l'impronta e `VERSIONE` insieme.

| Fonte | Cosa | Licenza |
|---|---|---|
| [Wikizionario](https://it.wiktionary.org), estratto `snizio/parsed-italian-wiktionary` (Hugging Face) | voci italiane | CC BY-SA 4.0 |
| MultiWordNet (`omwn/omw-data`) | significati italiani allineati all'inglese | CC BY 3.0 |
| WordNet 3.0, Princeton (`omwn/omw-data`) | parole inglesi | WordNet (permissiva) |
| `dizionario/dati/coppie.txt` | 362 traduzioni scritte da noi | CC0 |

Il file con i dati CC BY-SA è separato dal codice (MIT/Apache) e porta dentro fonti e avvisi: nell'app,
☰ → «Fonti e licenze». Senza il file (simulatore, immagine di prova) restano le 362 parole di `piccolo.hdz`.

## Correttore

È nel cuore comune (`apps/testocore`): `rivedi.rs` segna gli errori noti (accenti, apostrofi, ripetizioni) e
`parole.rs` le parole che non esistono, con un filtro di Bloom di 1 MB dentro `dizionario.hdz` (412.000 parole).
Accetta plurali e coniugazioni regolari; salta le maiuscole (nomi), le parole sotto le tre lettere, il codice e
le righe in un'altra lingua. Sui nostri documenti tecnici segna 1,2 parole su 100, quasi tutte gergo.
Lo consegna chi ospita il cuore: `apps/testo` a pezzi quando è fermo, la scrivania aprendo Carta, l'editor,
Appunti, Posta o Messaggi. Nelle caselle a più righe tenute dal sistema (comando 17: Posta, Messaggi) lo segna la
scrivania (`desk/src/ui.rs`), senza il suggerimento accanto.

## Prove

`cd dizionario && HDZ=percorso/dizionario.hdz cargo test --release`. Nel sistema: un disco ISO9660 con
`sistema/dizionario.hdz` e `.SHA` (`x86/scripts/grandi.py iso`) accanto a `haikuos.img` in QEMU.

Schermata: [design/screens/identity/dizionario.png](../design/screens/identity/dizionario.png).

## Limiti

- Le traduzioni vengono dai significati allineati: a volte la più usata non è la prima.
- Solo x86-64 legge il file grande; su ARM64 ci sono le 362 parole e niente parole sconosciute.
- Un errore che somiglia a una forma regolare può passare.
