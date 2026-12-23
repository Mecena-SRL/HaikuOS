# Rete unica: più schede fuse dal kernel

> Stato: primo passo fatto e provato in QEMU (`x86/scripts/test-rete-unica.sh`: tre schede su tre reti, Impostazioni › Rete). Richiesta di Ivan (21/12/2026). Le ipotesi non provate sono segnate **da verificare**.
> Legato a [rete-architettura.md](rete-architettura.md) (multi-rete, VPN), [rete-driver-linux.md](rete-driver-linux.md) (driver), [microkernel-layers.md](microkernel-layers.md).

## Cosa vuole l'utente

Cavo e due Wi-Fi collegati insieme: tre microkernel hardware (uno per scheda), il canale mk e il monolite le fondono in **una rete sola**. Il sistema e le app vedono un flusso di rete unico; le Impostazioni mostrano ogni scheda, ma il traffico lo divide il kernel. Con un tunnel tipo Tailscale (la nostra rete HaikuNet o WireGuard), si decide in modo furbo quale app o servizio va su quale rete.

## Come funziona oggi

```
 app, browser, aggiornamenti, DNS
        |  una connessione = una classe (interattiva, normale, massa)
 MONOLITE: fusione (router/src/fuse.rs) sceglie la scheda per ogni connessione nuova
        |  canale mk (nic.rs, MkPort)
 [rtl8139] [pcnet] [igb] [usb-net] [Wi-Fi] [tunnel]   <- un microkernel per scheda, nella corazza
```

- **Per connessione, non per pacchetto.** Ogni connessione nuova esce dalla scheda scelta e ci resta (niente riordino, stesso indirizzo sorgente). La banda si somma sulle connessioni: pagine con molte risorse, download a pezzi, aggiornamenti e servizi usano tutte le schede insieme.
- **Classi:** interattiva (DNS, chiamate, giochi, SSH) → la scheda con meno ritardo; normale → in proporzione alla capacità; massa (aggiornamenti, download) → la capacità libera, mai su una scheda a consumo (modem) se ce n'è un'altra.
- **Preferenze per app** (Impostazioni › Rete › Rete per app): Tutte, Cavo, Wi-Fi, No modem (evita modem e telefono via USB finché c'è altro), VPN. Un adattatore USB col chip riconosciuto conta come cavo. Valgono per Browser, aggiornamenti, controllo delle password e programmi Linux e Windows che hanno il permesso di rete, per le connessioni nuove; anche i nomi chiesti al DNS escono dalle schede ammesse. Con Cavo, Wi-Fi e VPN, se quella manca l'app resta senza rete e lo dice. Le app isolate di HaikuOS non aprono ancora connessioni e non ci sono.
- **Wi-Fi** (Impostazioni › Rete, comando `wifi`): scelta la rete, la chiavetta diventa una scheda come le altre. La radio lavora in secondo piano (`x86/kernel/src/ar9271.rs`: funzioni `async`, al più 2 ms alla volta dal ciclo principale), quindi accendersi, cercare e collegarsi non ferma la scrivania. Se la rete cade, la chiavetta torna o si riavvia, ci si ricollega da soli e la si cerca finché non torna (al più ogni minuto); dopo tre password rifiutate si smette. Il nome della rete sta nella casa cifrata dell'utente (`Library/Wifi`), la password in Password: con un account protetto ci si collega dopo l'accesso. «Scollega» la dimentica, la password resta. L'interruttore (Impostazioni, Regolazioni, `wifi spegni`) saluta l'access point e non trasmette più: niente ricerche né ritorni; riacceso, torna sulla rete scelta. L'uso in aereo fa lo stesso e, tolto, lascia il Wi-Fi com'era. Entrambi restano dopo un riavvio. A una rete aperta con lo stesso nome di una protetta non ci si collega. Durante una scansione (circa 2 s) l'access point tiene da parte le trame; una connessione che esce dal Wi-Fi aspetta la fine del lavoro.
- **Bluetooth** (Impostazioni › Bluetooth, comando `bluetooth`): si cercano i dispositivi, si abbinano tastiere, mouse, gamepad, cuffie e casse, sia **LE** sia **classici**, e quelli abbinati tornano da soli quando si accendono, anche dopo un riavvio e anche se cambiano indirizzo. Con una tastiera si scrive il numero mostrato; con un altro schermo si confronta; un mouse non può dimostrare chi è, come su ogni sistema. L'interruttore (Impostazioni, Regolazioni, `bluetooth spegni`) e l'uso in aereo spengono davvero la radio: niente collegamenti, ricerche né ascolto. Le chiavi stanno in `/Library/Bluetooth`, in chiaro: sono del computer e non dell'utente, perché con la tastiera si scrive la password per entrare. I dispositivi classici chiamano loro quando si accendono; cuffie e casse si possono anche chiamare e lasciare (`bluetooth collega NOME`, `bluetooth scollega NOME`, o il pulsante accanto al nome). Alle tastiere del vecchio tipo si fa scrivere un codice di sei cifre. I tasti del suono (volume, muto, pausa, avanti, indietro) valgono da ogni tastiera e dalle cuffie; la luce di Bloc Maiusc segue il sistema. Un gamepad fa da tastiera: croce per muoversi, A conferma, B torna indietro. **Suono**: le cuffie collegate diventano una scheda audio e ricevono da sole ciò che suona (compresso in SBC, il formato che tutte capiscono, a 44,1 kHz e alla qualità più alta concordata). Non ancora: il microfono delle cuffie, i formati AAC, aptX e LDAC, LE Audio, i gamepad come tali nei giochi, telefoni, stampanti e scambio di file, controller non USB (Mac Apple Silicon, telefoni, Intel su PCIe). **Programma del controller**: quasi tutti i portatili e molte chiavette nascono vuoti e a ogni accensione vogliono un file del produttore. Impostazioni › Bluetooth dice quale e quanto pesa; «Scarica» (o `bluetooth scarica`) prende solo quello, ne controlla l'impronta e lo tiene in `/Library/Firmware`: dalla volta dopo parte da solo. Intel (dal 2013), Realtek, MediaTek e Qualcomm; elenco e origine in `firmware/bluetooth/SOURCE.md`. Strati e prove: `bt/` (`smp.rs` abbinamento LE, `host.rs` collegamenti e GATT, `host/classic.rs` e `host/sdp.rs` dispositivi classici e suono, `sbc.rs` compressione, `input.rs` rapporti, `setup.rs` programma del controller, `files.rs` elenco), `x86/kernel/src/btusb.rs`, `btfw.rs` e `btsnd.rs`. Provato contro un controller e dispositivi finti, mai su hardware vero.
- **VPN client** (Impostazioni › Rete › VPN, comando `vpn`): una configurazione WireGuard dal file `.conf` del servizio (dai Documenti o incollata).
  - Il tunnel è una scheda (`wireguard`) che cifra da sé sopra la rete in uscita e la segue quando cambia; la rete unica non la sceglie mai da sola.
  - Le **reti precise** in `AllowedIPs` (prefisso da /8 in su: casa, ufficio) passano dal tunnel per le app su Tutte e No modem, tranne quelle che sono già la rete di una scheda.
  - App su **VPN**: solo il tunnel. Nomi dal `DNS` del file, dentro il tunnel, senza ripiego; se la VPN è spenta o cade, niente rete.
  - **Per tutte le app** (solo se il file porta a tutta internet): vale per le app su Tutte, anche mentre si ricollega.
  - Dal tunnel entrano solo pacchetti che vengono dalle sue reti e sono per noi; i servizi del NAS non ci ascoltano. `PostUp` e simili si ignorano.
  - La chiave privata sta nella casa cifrata dell'utente (`/Users/<nome>/Library/Vpn`); senza utenti con password in `/Library/Vpn`. Il file originale resta nei Documenti finché non lo si toglie.
  - Limiti: un server solo, solo IPv4 (dentro e fuori). **Non passano dalla VPN** Messaggi (Trama), hotspot e servizi del NAS. Il server spento si nota solo se c'è traffico (circa 20 s).
- **VPN server** (Server › VPN): porta i dispositivi abbinati ai servizi del NAS; non è una rete in uscita.
- **Misure:** byte per scheda (velocità e capacità: la misura alza la stima del tipo, una scheda ferma non sembra lenta), ritardo dalla sonda ARP al gateway (ogni 2 s), salute (il gateway risponde da meno di 7 s). Una scheda che cade non riceve connessioni nuove; quando torna, sì.
- **Impostazioni › Rete:** riga "Rete unica" (schede insieme, capacità, connessioni), una riga "Via" per scheda (tipo, ritardo, velocità di capacità, connessioni), le schede trovate **senza driver** con la famiglia Linux e cosa manca.

| Pezzo | Dove | Prova |
|---|---|---|
| Scelta per connessione, classi, preferenze, misure | `router/src/fuse.rs` | 7 test host (`router/tests/fuse.rs`) |
| Preferenze per app, salvate in `/Library/NetworkPreferences` | `desk/src/vie.rs`, `nic::con`, `netio::prefer`, `linuxnet.rs` | test host; QEMU `test-rete-app.sh` (connessioni vere per ogni scelta), `test-rete-unica.sh` (scelta, salvataggio, riavvio) |
| Registro schede: byte, ritardo ARP, salute, `uplink_for`, conto dei flussi | `x86/kernel/src/nic.rs` | QEMU `test-rete-unica.sh` |
| Classi usate: browser normale, aggiornamenti massa, DNS interattivo | `x86/kernel/src/netio.rs`, `tlsio.rs` | QEMU |
| VPN client | `wg/src/conf.rs`, `desk/src/vpn.rs`, `x86/kernel/src/vpn.rs` | test host; QEMU `test-vpn.sh` contro boringtun (13 controlli, secondo avvio compreso) |
| Impostazioni | `desk/src/net.rs`, `desk/src/apps/settings.rs` | `desk/tests/rete_unica.rs`, schermata `x86/build/rete-unica.png` |

## Il limite onesto: una sola connessione

Una connessione TCP non va più veloce della sua scheda. Per sommare la banda **dentro** una connessione servono due capi che si parlano:

1. **Download a pezzi** (richieste HTTP Range su schede diverse, ricucite in ordine): funziona con qualunque server che accetta Range. Prossimo passo, prima negli aggiornamenti (`updfetch/`). **da fare**
2. **Tunnel di aggregazione**: un nostro server (o il NAS di casa) all'altro capo; i pacchetti del tunnel WireGuard viaggiano su tutte le schede e il server li rimette in ordine. Così anche una sola connessione somma cavo + Wi-Fi + modem, e cambiare rete non la interrompe. **da fare**, serve il server.
3. MPTCP: richiede che anche il server lo parli; raro fuori da Apple e da alcuni operatori. Non per ora.

## Mesh di dispositivi

HaikuNet (`haikunet/`, Noise) collega già i dispositivi abbinati. Passi successivi (**da fare**): annunciare ai dispositivi abbinati le schede e la capacità di ognuno, usare un dispositivo vicino come via in più (il telefono col 5G come "scheda" del portatile via tunnel).

## Da verificare

- Su hardware vero: Wi-Fi + cavo insieme, ritardi reali, modem a consumo.
- Equilibrio con molte connessioni brevi (browser): il conto dei flussi conta quelle aperte, non il traffico futuro.
