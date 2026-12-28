# File e Dolphin: l'elenco (28/12/2026)

Riferimento: Dolphin di KDE, con uno sguardo a Esplora file e Finder. Codice `desk/src/apps/files.rs`, prove `desk/tests/file_tasti.rs`.

## C'è

- Viste Icone, Compatta, Dettagli ad albero, Colonne (ricordate per cartella), gruppi, anteprime, file nascosti, zoom.
- Ordinamento per nome, data, dimensione, tipo, anche inverso; cartelle sempre prima.
- Schede (riapribili), vista divisa con copia e sposta nell'altra, percorso a briciole o scritto.
- Luoghi (aggiungi e togli), Cartelle (F7), Informazioni, Terminale (F4), schede con etichette, voto e commento.
- Selezione a riquadro, con «+», Ctrl e Maiusc; Inizio, Fine, Pag↑↓; scrivendo si salta al nome.
- Rinomina (anche multipla), nuova cartella e file, duplica, taglia, copia, incolla, trascinamento con menu, annulla e ripeti.
- Stesso nome: si tengono entrambi, il biglietto offre «Sostituisci».
- Cestino con ripristino e svuota; eliminare per sempre (Maiusc+Canc), con conferma.
- Comprimi ed Estrai, Apri con, Anteprima rapida, Invia a, Copia percorso, Proprietà, Imposta come sfondo, Confronta.
- Ricerca per nome o nei testi, qui o ovunque, con filtri; «Mostra nella cartella».
- Spazio libero e barra del disco, dal file system vero (senza dato non si mostrano).

## Manca

| Cosa | Perché ancora no |
|---|---|
| Spazio libero di chiavette e dischi esterni | il lettore FAT/exFAT dà solo la grandezza: spetta al lavoro sui dischi Windows, Linux e Mac |
| Cartelle di rete (SFTP, SMB) | serve la rete nel file system; lato server c'è l'app Server |
| Clic centrale (apri in una scheda) | la scrivania non riceve il tasto centrale |
| Riordinare i Luoghi trascinando | raro |
| «Sostituisci» ed eliminare per sempre sulle icone della scrivania | parte della scrivania, non di File |
| Indice della ricerca | ora basta tenere il risultato; servirà con molti file (Kintsugi) |

## Scelto di no

- Domanda bloccante sui nomi uguali: meglio non fermare chi lavora.
- Unire due cartelle omonime: «Sostituisci» manda la vecchia nel Cestino, niente si perde.
- Collegamenti simbolici e permessi Unix: HaikuOS non li ha nella scrivania.
- Cursore dello zoom in basso e colonne in più nei Dettagli: bastano Ctrl +/− e le Informazioni.
