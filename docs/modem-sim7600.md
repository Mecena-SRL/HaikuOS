# Modem SIM7600G-H (scheda Waveshare): documentazione di lavoro

> Stato: scelta di Ivan (card, 2026-12-02). Scheda da acquistare da Ivan, non ancora in mano. Tutto ciò che non è letto dalla fonte ufficiale è **da verificare**.
> Legato a [telefono-radio-sim.md](telefono-radio-sim.md) (regole: nessun AT grezzo fuori dal modulo) e a `sim/src/baseband.rs` (`Link` e frame).

## 1. Cosa si sa (da verificare sulla scheda)

| Voce | Valore | Fonte |
|---|---|---|
| Produttore scheda | Waveshare, HAT per Raspberry Pi, banda globale | waveshare.com (SIM7600G-H 4G HAT) |
| Modem | SIMCom SIM7600G-H, LTE Cat-4, 4G/3G/2G, GNSS | Scheda Waveshare |
| Collegamento | USB e UART (da confermare sulla scheda) | **da verificare** |
| Comandi | AT (set proprietario del modem) | **da verificare** sul manuale SIMCom |
| Firmware | Chiuso, di SIMCom. Non nel repo | Regola in `telefono-radio-sim.md` |
| Prezzo | **da verificare** | — |

## 2. Come lo colleghiamo

- Il sistema **non** vede mai un comando AT. Il modulo parla AT solo dentro la corazza confinata (scelta da confermare con Ivan).
- Dalla corazza entrano solo frame tipizzati (`sim/src/baseband.rs`): 2 byte, codice e argomento, da un `Link` (UART o USB).
- Il livello AT è in `sim/src/sim7600.rs`: un `Link` confinato. Traduce `CFUN`, `CREG` e `CPIN` in frame. Test host in `sim/tests/telefono_sim7600.rs`.
- La porta reale (UART o USB) implementa `AtPort`. Da scrivere con la scheda in mano.

## 3. Test

- Host: porta finta in `sim/tests/telefono_sim7600.rs`. Gli AT esistono solo dentro questo livello.
- Collaudo: da fare sulla scheda, con uno script in `arm64/` o nel PC di Ivan. **Da verificare** con la scheda vera.

## 4. Da verificare

- Collegamento fisico (USB o UART) e alimentazione della scheda.
- Set AT usato per accensione, registrazione e chiamata. Da leggere sul manuale.
- Prezzo e disponibilità.

## Dati (internet)

Dopo `AT+CGDCONT=1,"IP","<apn>"` e `ATD*99#` il modem risponde `CONNECT` e la linea parla PPP.
Il client è `net/src/ppp.rs`: HDLC con FCS-16, LCP (MRU, ACCM, Magic; niente compressione),
PAP se richiesto (CHAP: proponiamo PAP), IPCP con indirizzo e DNS. `PppNic` lo collega a smoltcp.
Collaudo: test unitari in `net/tests/ppp.rs`; interop con un server PPP indipendente (`slirp ppp`)
in `net/tests/ppp_slirp.rs` (`cargo test -- --ignored`): negozia e scarica una pagina HTTP.

## Chiamate e SMS

All'accensione: `AT+CREG=1;+CLIP=1;+CMGF=1;+CNMI=1,2,0,0,0` (registrazione, numero chiamante,
SMS di testo consegnati subito come `+CMT:`). Chiamata: `ATD<numero>;`, risposta `ATA`, chiusura
`AT+CHUP`; `VOICE CALL: BEGIN/END`, `NO CARRIER`, `BUSY`, `NO ANSWER` diventano `InCorso`/`Fine`.
SMS: `AT+CMGS="<numero>"`, al prompt `> ` il testo e Ctrl-Z; `+CMGS:` = inviato, `+CMS ERROR` = fallito.
Sicurezza: numeri (cifre, `+` in testa, `*`, `#`, max 24) e testi (ASCII stampabile, max 160)
sono validati prima di entrare in una riga AT, così né Ctrl-Z né `;` possono iniettare comandi.
Da verificare sulla scheda: SMS con accenti (UCS2), SMS lunghi (concatenati), audio sul jack.
