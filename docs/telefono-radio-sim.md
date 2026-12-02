# Telefono: microkernel radio e SIM

> Stato: prototipo host (`sim/`), nessun hardware. Ogni ipotesi non verificata è **da verificare**.
> Legato a [phone.md](phone.md) e [resource-microkernels.md](resource-microkernels.md) (sezione 3, contratto comune).

## 1. Cosa c'è

| Microkernel | File | Ruolo | Test |
|---|---|---|---|
| SIM (UICC) | `sim/src/simcard.rs` | APDU ISO 7816-4 in forma corta, lettura file, PIN, ICCID e IMSI | `sim/tests/telefono.rs` |
| Radio | `sim/src/radio.rs` | Macchina a stati di attach e registrazione dietro il trait `Baseband` | `sim/tests/telefono.rs` |
| Driver modem astratto | `sim/src/baseband.rs` | Frame di 2 byte da un `Link` (UART/USB) verso `Baseband`; nessun AT | `sim/tests/telefono_modem.rs` |
| Audio chiamata | `sim/src/call_audio.rs` | Voce su canale proprio del mixer, musica a zero in chiamata, ripristino al riaggancio | `sim/tests/telefono_audio.rs` |

Nel contratto comune (`mk/`) ci sono due nuove risorse: `Kind::Sim` e `Kind::Radio`.

## 2. Regole

- **Antenna e modem sono una scatola nera.** Il sistema non invia comandi grezzi (AT) né carica firmware proprietario. Dal modem entrano solo eventi tipizzati (`Event`): accensione, SIM presente, rete trovata, registrazione, rifiuto, perdita.
- **La SIM dipende dal lettore.** Il lettore reale sta dietro `Transport`. Ogni scambio passa da un solo punto (`Uicc::exchange`).
- **Radio richiede SIM.** Nel piano (`plan`) la radio dipende da `Kind::Sim`: senza SIM non si attacca. Le chiamate di emergenza senza SIM restano **da verificare**.
- **Errori su transizioni non valide.** Un evento non previsto nello stato attuale non cambia lo stato: restituisce `RadioError::Transition`.

## 3. Macchina a stati (radio)

```
Off --PowerOn--> Searching --SimMissing--> NoSim --SimReady--> Searching
Searching --Found--> Attaching --Attached(Home|Roaming)--> Registered
Attaching --Rejected(causa)--> Denied(causa)   (esce solo con PowerOff)
Registered --Lost--> Searching
Qualsiasi stato acceso --PowerOff--> Off
```

## 4. SIM

- Comando: classe `00`, forma corta. Lc fino a 255, Le fino a 256 (codificato `00`).
- Lettura: `read_file(percorso, buffer)` seleziona le cartelle poi il file, e legge a blocchi di 256 byte. Gestisce `6Cxx` (Le errato), `6B00` (fine file) e `6282`.
- PIN: `VERIFY` con cifre in nibble BCD e riempimento `F`. Tre errori bloccano (`6983`).
- PUK: `UNBLOCK CHV1` (`INS 2C`): PUK di 8 cifre più nuovo PIN. Dieci errori bloccano (`6983`). Il PIN sbloccato riparte da tre tentativi.
- ICCID (`2FE2`): 10 byte BCD con nibble invertiti. IMSI (`6F07`): byte di tipo `001`, bit di parità, cifre a coppie.

## 5. Da verificare

- Modem reale: il `Link` e il formato dei frame sono nostri e astratti. Il chip scelto dovrà implementare `Link` con il suo formato (da verificare sulla scheda scelta).

- Chiamate di emergenza senza SIM.
- Quale modem e quale scheda 4G (decisione di Ivan in `phone.md`): il driver reale implementa `Baseband`.
- Dove passa l'audio della chiamata (microkernel audio o modem).
- Il firmware del modem resta fuori dal repo: se un modem lo richiede, va dentro la "corazza" descritta in `architecture.md`.
- Tempi di attach e di registrazione reali.
