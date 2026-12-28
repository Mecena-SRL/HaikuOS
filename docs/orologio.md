# Orologio

Come GNOME Orologi (con qualcosa di KClock), uno sguardo a iOS e macOS. Cuore `apps/orologiocore`, usato dall'app isolata
(`apps/orologio`) e dalla scrivania (`desk/src/apps/clock.rs`). Studio a fondo del 28/12/2026.

## C'è
- **Mondo:** ora di qui e data; 40 città con giorno o notte, «Oggi/Domani/Ieri», differenza e ora legale (UE, USA, Australia,
  Nuova Zelanda); si scrive per cercare, Canc toglie, Ctrl+Z rimette.
- **Sveglie:** ora (scritta, o ← → di 5 minuti, PagSu/PagGiù di un'ora, o i quattro tasti), giorni, nome, rimando 5-30 minuti,
  interruttore. Una sveglia nuova prende il posto di quella lasciata suonare.
- **Quando suona** (sveglia o timer): suona un minuto e, se nessuno risponde, di nuovo dopo cinque (tre volte), anche
  a computer muto, con «Non disturbare», ad app chiusa o a schermo bloccato; un bordo color sigillo lampeggia (si vede
  anche senza scheda audio). La musica va in pausa. Orologio si apre davanti con Ferma e Rimanda (o Ricomincia). Un
  tasto o un clic zittisce.
- **Volume e suono propri** (Impostazioni › Suono › Sveglie e timer): 10-100%, Bip, Campana o Scala, generati.
- **Cronometro:** giri con tempo e totale, «veloce» e «lento», l'elenco scorre.
- **Timer:** più d'uno, 9 durate pronte o scritta, col nome («7 Pasta»), Pausa, Azzera, `+` un minuto in più, cartellino in
  barra (entro 8 ore).
- Frecce e due tasti ovunque; scrivania, telefono e schermi piccoli (480×272); chiaro e sera.

## Manca
- Con le cuffie inserite suona solo lì. Se suonano altre app, mentre la sveglia suona prendono il suo volume.
- Un suono diverso per ogni sveglia.
- Sveglia che risveglia il computer sospeso (dal sistema oggi non si sospende).
- Timer a cavallo del cambio d'ora legale o di un cambio di fuso: sbagliano di quanto cambia l'ora. Una sveglia nell'ora
  saltata di marzo non suona.
- Senza disco dati i dati dell'app si perdono chiudendola (vale per tutte le app isolate); l'avviso del sistema resta.
- Riordinare le città; più delle 40 città.
- Sul telefono il cartellino del timer copre i verbi dell'intestazione (parte del sistema).

## Scelto di non fare
- Mappa del mondo e orologio a lancette (peso nel kernel).
- Suonerie da file o dalla Musica.
- Sveglia «A letto» e riposo di iOS.

## Come si prova
`cargo test` in `apps/orologiocore`; `cargo test --test desk orologio` in `desk/`; anteprima `orologio`. Nel sistema: QEMU con
un secondo disco (i dati dell'app), `-rtc base=…` in ora universale e `-audiodev wav` per registrare il suono.
