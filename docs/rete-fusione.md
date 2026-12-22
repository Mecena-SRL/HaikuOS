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
- **Preferenze per app** (Impostazioni › Rete › Rete per app): Tutte, Solo cavo, Solo Wi-Fi, No modem (evita modem e telefono via USB finché c'è altro). Valgono per Browser, aggiornamenti, controllo delle password e programmi Linux e Windows che hanno il permesso di rete, per le connessioni nuove; anche i nomi chiesti al DNS escono dalle schede ammesse. Con "Solo", se la scheda manca l'app resta senza rete e lo dice. Le app isolate di HaikuOS non aprono ancora connessioni e non ci sono.
- **Tunnel:** mai scelti da soli (`Prefer::Only(Tunnel)`). Oggi l'unico è il VPN **server** (porta ai dispositivi abbinati, non a internet): "questa app solo sul VPN" richiede prima un VPN client nel registro delle schede. **da fare**
- **Misure:** byte per scheda (velocità e capacità: la misura alza la stima del tipo, una scheda ferma non sembra lenta), ritardo dalla sonda ARP al gateway (ogni 2 s), salute (il gateway risponde da meno di 7 s). Una scheda che cade non riceve connessioni nuove; quando torna, sì.
- **Impostazioni › Rete:** riga "Rete unica" (schede insieme, capacità, connessioni), una riga "Via" per scheda (tipo, ritardo, velocità di capacità, connessioni), le schede trovate **senza driver** con la famiglia Linux e cosa manca.

| Pezzo | Dove | Prova |
|---|---|---|
| Scelta per connessione, classi, preferenze, misure | `router/src/fuse.rs` | 7 test host (`router/tests/fuse.rs`) |
| Preferenze per app, salvate in `/Library/NetworkPreferences` | `desk/src/vie.rs`, `nic::con`, `netio::prefer`, `linuxnet.rs` | test host; QEMU `test-rete-app.sh` (connessioni vere per ogni scelta), `test-rete-unica.sh` (scelta, salvataggio, riavvio) |
| Registro schede: byte, ritardo ARP, salute, `uplink_for`, conto dei flussi | `x86/kernel/src/nic.rs` | QEMU `test-rete-unica.sh` |
| Classi usate: browser normale, aggiornamenti massa, DNS interattivo | `x86/kernel/src/netio.rs`, `tlsio.rs` | QEMU |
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
