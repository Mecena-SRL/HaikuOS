# Albero dei file di sistema (modello macOS)

> Richiesta di Ivan (9/12/2026): dalla radice, cartelle ordinate e comprensibili come su Mac,
> con nomi tradotti e icone. Questo documento è la mappa; il codice segue a piccoli passi.

## 1. Regola

- **Nome tecnico** in inglese, uguale in ogni lingua: lo usano programmi, script, terminale,
  rete e il livello di compatibilità. Non cambia mai.
- **Nome visibile** tradotto: lo mostrano File, barra del percorso, Spotlight, titoli.
  Il percorso accetta tutti e due (`/Utenti/utente/Documenti` = `/Users/utente/Documents`).
- **Icona**: cartella blu con un simbolo inciso, come su macOS.
- Le cartelle di sistema non si rinominano, non si spostano e non vanno nel cestino.
- In radice si vedono solo quattro cartelle. Il resto è nascosto in File, ma raggiungibile.

## 2. Gerarchia

```
/                     HaikuOS (nome del disco)
├── Applications      Applicazioni   app installate dall'utente (pacchetti)
├── Library           Libreria       dati della macchina, scrivibili dall'amministratore
│   ├── Preferences                  impostazioni di sistema
│   ├── Caches                       cache (disegni, miniature)
│   ├── Fonts                        caratteri installati per tutti
│   ├── Server                       utenti, condivisioni, servizi
│   ├── Security                     hash delle password
│   └── Logs                         registri (avvii)
├── System            Sistema        il sistema: in sola lettura, sigillato (Kintsugi)
│   ├── Kernel                       kernel e microkernel
│   ├── Applications                 app di sistema (File, Terminale, Impostazioni...)
│   ├── Drivers, Firmware            driver e firmware (sandbox, docs/firmware-sandbox.md)
│   └── Fonts                        caratteri del sistema
├── Users             Utenti
│   ├── Shared        Condivisa      file per tutti gli utenti
│   └── <nome>        (casa)         Desktop, Documents, Downloads, Pictures, Music, Movies,
│                                    Library (nascosta), .Trash
├── Volumes           Volumi         dischi montati (nascosta, i dischi stanno nella barra)
└── bin etc usr var tmp              compatibilità .deb/ELF (nascoste, collegamenti dentro
                                     System e Library, docs/compat-layer.md)
```

Dentro `Library` e `System` i nomi restano tecnici, come su Mac: sono per chi sa cosa cerca.

## 3. Nomi e icone

| Tecnico | Visibile | Simbolo | Dove vale |
|---|---|---|---|
| `Applications` | Applicazioni | griglia | radice |
| `Library` | Libreria | colonne | radice, casa |
| `System` | Sistema | cursori | radice |
| `Users` | Utenti | persona | radice |
| `Volumes` | Volumi | disco | radice (nascosta) |
| `Shared` | Condivisa | condividi | `/Users` |
| (nome utente) | (nome utente) | casa | `/Users` |
| `Desktop` | Scrivania | schermo | casa |
| `Documents` | Documenti | documento | casa |
| `Downloads` | Download | freccia giù | casa |
| `Pictures` | Immagini | foto | casa |
| `Music` | Musica | nota | casa |
| `Movies` | Filmati | pellicola | casa |
| `.Trash` | Cestino | cestino | casa |

Una cartella con lo stesso nome altrove (es. `Documents/Music`) è una cartella normale.
Altre lingue: una colonna in più nella tabella `KNOWN` (`desk/src/fs.rs`).

## 4. Dal disco di oggi

Il kernel scrive su Kintsugi in `/sistema/...`. Da spostare, leggendo ancora il vecchio
percorso finché il disco non è riscritto:

| Oggi | Domani |
|---|---|
| `/sistema/impostazioni` | `/Library/Preferences/impostazioni` |
| `/sistema/cache-disegni` | `/Library/Caches/disegni` |
| `/sistema/server` | `/Library/Server/server` |
| `/sistema/password` e utenti di `/sistema/server` | **fatto**: `/Library/Accounts` (docs/users.md) |
| `/sistema/avvii` | `/Library/Logs/avvii` |
| volume `root` mostrato «Sistema» | volume `root` mostrato «HaikuOS» |

## 5. Passi

1. **Fatto**: scrivania (`desk/`): albero di esempio con nomi tecnici, nomi tradotti, simboli
   sulle cartelle, `Volumes` nascosta, cartelle di sistema protette, percorsi in tutti e due
   i nomi. Test `system_tree_like_macos`; anteprime `desk_file_radice`, `desk_file_casa`.
2. Kernel: percorsi `/sistema/*` → `/Library/*` con lettura del vecchio percorso.
3. Kintsugi: cartelle create all'installazione. **Fatto:** volume `System` sigillato con kernel e firmware (docs/kintsugi.md, «Volumi sigillati»). **Fatto:** `/System` in File e nel terminale ne mostra i file (solo elenco e taglie), e solo se la firma è buona; vuota altrimenti. Non ci si scrive.
4. Collegamenti nascosti `bin etc usr var tmp` per il livello di compatibilità.
5. `creative-desk/` e `gui/` (scrivania GBA): stessa tabella.

![Radice](../design/screens/desk/desk_file_radice_1920x1080.png)
