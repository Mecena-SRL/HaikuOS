# HaikuOS sul telefono: app di base e telefonia

> Stato: primo nucleo (prototipo host in `apps/phone/`). Nessun driver reale. Ogni ipotesi non verificata è segnata **da verificare**.
> Legato a [apps-connected.md](apps-connected.md) (app e risorse), [portability.md](portability.md) (architetture) e [resource-microkernels.md](resource-microkernels.md).

## 1. Inventario: cosa c'è e cosa manca

| Area | Stato nel repo | Per il telefono |
|---|---|---|
| Rubrica | Modello dati in `sim/src/contacts.rs` (128 contatti, numeri e mail validati) | Manca persistenza su storage e schermata touch. Usata da `apps/phone` |
| Messaggi (email) | Modello in `sim/src/mail.rs`; app SMS-like in `gba/src/apps/messages.rs` | Gli SMS non sono email: serve un modello separato (fatto in `apps/phone`) |
| Telefono | Assente | Nuovo: tastiera, chiamata, SMS, stato chiamata (fatto in `apps/phone`) |
| Rete | TCP/IP in `sim/src/tcp.rs`, `ip.rs` | Non basta per chiamate e SMS: servono il modem e la SIM |
| Schermo | Profilo di base 800x480 e 1920x1080 (desktop, GBA 240x160) | Manca il profilo verticale touch. Fatto: 480x800 in `layout.rs` (**da verificare**) |
| Input | Tastiera e mouse | Manca il tocco. Ogni bersaglio è almeno 48 px (**da verificare** sul display reale) |
| Calendario, Mail, Browser, Mappe | Modelli o prototipi, schermi desktop | Da adattare a schermo verticale in una fase successiva |

## 2. Architettura della telefonia

Regola di base (da `apps-connected.md`): **un'app non parla mai con l'hardware.**

```
App Telefono / Messaggi / Rubrica
        |  (trait Modem, eventi: squilli, connesso, fine, SMS)
        v
Monolite  --- quote, permessi, filtro messaggi a regole fisse
        |
        v
Servizio telefonia  (microkernel di risorsa, uno per modem)
        |
        v
Driver modem / SIM  (specifico per il chip: da verificare)
```

- **`trait Modem`** (`apps/phone/src/telephony.rs`): `dial`, `hangup`, `send_sms`, `poll`. Le app dipendono solo da questo trait.
- **`SimModem`**: modem finto per test e simulatore. Il driver vero implementa lo stesso trait.
- **Dati**: la rubrica e gli SMS sono dati dell'utente. Vanno su storage cifrato (`docs/memory-security.md`). Persistenza: **da fare**.
- **Audio della chiamata**: passa dal microkernel audio, non dall'app (**da verificare**: percorso audio del modem).
- **Assenza di modem**: l'app resta usabile. Telefono mostra "nessun servizio", rubrica e SMS già ricevuti restano leggibili (`PhoneError::Modem`).
- **Sicurezza**: il numero da chiamare è validato prima del modem. Il filtro dei messaggi (allowlist) decide quali app possono chiamare o inviare SMS. Il monolite assegna il permesso (**da verificare**: regole iniziali).

## 3. Schermo piccolo

- Profilo `PHONE_PORTRAIT` 480x800, barra a schede in basso (Telefono, Messaggi, Rubrica), altezza 64 px.
- Tastiera 3x4 sotto un display di 160 px. Ogni tasto è almeno 48 px.
- Liste con righe da 72 px: si vedono almeno 9 righe.
- Niente finestre multiple: un'app alla volta a schermo intero.

## 4. Cosa c'è in `apps/phone/`

| File | Contenuto |
|---|---|
| `src/telephony.rs` | Trait `Modem`, eventi, `SimModem` |
| `src/phone.rs` | Stato chiamata, composizione, SMS (limite 160 caratteri), conversazioni, chiamata da rubrica |
| `src/layout.rs` | Geometria touch: schede, tastiera, righe di lista |

Test: `cd apps/phone && cargo test` (8 test, tutti ok).

## 5. Prossimi passi

1. Disegno delle tre schermate con `haiku-gui` su profilo verticale.
2. Persistenza di rubrica e SMS su storage cifrato.
3. Driver modem per un primo hardware (**da verificare**: quale).
4. Coordinamento con il thread dell'editor app semplificate per il design system.

## 6. Decisioni e domande aperte

- **Decisione (Ivan):** riferimento per il modem = scheda di sviluppo 4G. Il telefono reale viene dopo.
- Da scegliere: modello esatto della scheda 4G e suo driver (**da verificare**).
1. Telefono reale: modello da decidere in seguito.
2. Schermo reale: dimensioni e densità. Il profilo 480x800 è solo una stima.
3. SMS in multi-parte oltre 160 caratteri: si supporta o si rifiuta? Scelta attuale: rifiuto.

## 7. Vista scrivania

Dati e logica sono in un solo posto, telefono e scrivania cambiano solo il disegno:

| App | Logica condivisa | Telefono | Scrivania |
|---|---|---|---|
| Telefono, Messaggi, Rubrica | `apps/phonecore` (`no_std`: `Phone`, `Modem`, `Book`) | `apps/phone` | `desk/src/apps/phone.rs`, `contacts.rs` |
| Posizione/mappa (traccia GPS), Radio, Bussola, Sensori (inclinazione), Rete (APN, IP, DNS) | `apps/strumenti` | schede in `rpi` | `desk/src/apps/tools.rs` |

- `sim` riusa `phonecore` (`contacts`, `valid_address`). `AtModem` (in `apps/phone/src/at.rs`) collega `Sim7600` a `Modem`.
- Rete: `Rete` tiene APN (stessa regola di `Sim7600::dati`), fase, IP e DNS; il kernel la riempie da `net::ppp` (`Phase::Open`, `local_ip`, `dns`). Il collegamento al kernel e' da fare.
- Telefono: le schede Posizione (mappa a traccia) e Rete sono in `apps/strumenti` (barra a 4 schede, 480x800); Rete si aggiorna con `Rete::aggiorna` dallo stato di `net::ppp` (test sull'host con `Ppp` vero). Il driver `sim/src/dati.rs` (APN, `CONNECT`, PPP, `Rete`) e' provato con un modem finto (`sim/tests/dati_ppp.rs`). Con la scheda vera mancano: la chiamata in `rpi` (la PL011 passa da AT a PPP, serve anche un heap per `net`), la prova su una SIM con dati e il passaggio dei pacchetti IP allo stack TCP/IP.
- Giroscopio: `giro` (milligradi/s dall'IMU) mostrato nella scheda Bussola e nell'app Strumenti.
- Mappa: solo traccia dei punti, senza tessere (nessuna cartografia offline).
- Sensori: accelerometro e bussola coperti; anche il giroscopio.
- Da fare: il telefono vero usa ancora `SimModem`; rubrica e SMS condivisi tra le finestre della scrivania (oggi ogni app ha la sua copia).
