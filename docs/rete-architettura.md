# Rete di HaikuOS: architettura

Obiettivo (Ivan, 2026-12-02): stack di rete moderno, veloce, sicuro, semplice ma profondo. Più
interfacce (VirtualBox, LAN, USB, Wi-Fi, Bluetooth), più reti insieme, client e hotspot in
parallelo, VPN. Stato del lavoro già fatto: `docs/rete-aggiornamenti.md`.

## Principi
- **La rete è ostile, anche la scheda.** Cifratura end-to-end sempre (TLS 1.3, WireGuard);
  DMA delle schede confinato con IOMMU (**da fare**); firmware verificati con impronta.
- **Sans-io e buffer fissi.** I protocolli non fanno I/O: ricevono byte e restituiscono byte.
  Si testano sull'host, poi girano nel kernel con lo stesso codice.
- **Poco codice nostro dove esiste codice migliore.** Il nucleo TCP/IP sarà `smoltcp`
  (0BSD, no_std, senza heap, 10 anni di uso e fuzzing). Lo avvolgiamo in una nostra API di socket,
  così resta sostituibile.
- **Privacy di default.** MAC casuale per rete, DHCP anonimo (RFC 7844), niente nome host,
  niente annunci mDNS/NetBIOS, ISN e porte casuali.

## Livelli
| Livello | Pezzo | Stato |
|---|---|---|
| Schede | virtio-net (QEMU, cloud), e1000/82574L (VirtualBox, QEMU) | provati in QEMU |
| Schede | USB: CDC-ECM, CDC-NCM e RNDIS (adattatori, tethering) su xHCI, anche a macchina accesa: `usb/src/eth.rs`, `usbnet.rs` | provati in QEMU (`test-usb-rete.sh`); protocolli privati Realtek/ASIX e iPhone: da fare |
| Schede | RTL8139, PCnet (VirtualBox), Intel igb (82576/I210/I211/I350): driver sans-io nella corazza dei registri (`nicdrv/`, `nicpci.rs`); catalogo di 1.483 ID PCI e 2.836 USB da Linux v7.4 che riconosce ogni scheda senza driver. Inventario e priorità: `docs/rete-driver-linux.md` | provati in QEMU (`test-nic-compat.sh`); I210/I211/I350 e VirtualBox: **da verificare** |
| Schede | Realtek RTL8111/8125, Intel I219/I225/I226 (schede madri) | da fare, solo hardware vero (priorità 1-3 in `rete-driver-linux.md`) |
| Schede | Wi-Fi: sicurezza WPA2 e WPA3-Personal (SAE con H2E e hunting-and-pecking, 4-way AKM 8, IGTK) e CCMP pronta (`wifi/`, vettori IEEE 802.11-2020 J.10); driver Atheros AR9271 (firmware aperto) per primo, coi dati nella rete unica (`wifi/src/traffic.rs`: trame, chiavi rinnovate, SA Query) | driver: serve una chiavetta vera per provarlo; verifica BIP dei frame di gestione a tutti (oggi un addio a tutti si controlla con una SA Query) e uniformità dei tempi di P-256: **da verificare** |
| Schede | Bluetooth PAN | ultimo: poco utile per la rete (1-2 Mbit/s, molto codice) |
| Registro | `nic.rs`: tutte le schede, DHCP per ognuna, interfaccia predefinita | fatto |
| Esecuzione | da 8 core in su la rete gira su un core di sistema dedicato (`nic::start_core`, lavoro di `smp::POOL`); sotto, nel ciclo principale e, se questo resta fermo oltre 10 ms, dall'interrupt del timer. Interfacce e console protette da un lock tra core (`corelock.rs`) | provato in QEMU a 1 e 8 core (`test-hotspot.sh`); chi fa girare la rete dorme senza traffico e lo sveglia la scheda (MSI-X di virtio-net, passando dal canale mk) o il timer (ogni 1-2 ms, ogni 10 ms se tutte le schede con un indirizzo hanno MSI-X): a riposo il 98% in QEMU con hotspot attivo. Quello che si scrive parte subito, dal core di chi scrive (`nic::with`): con 8 core una risposta aspettava 10 ms, ora 1; MSI per e1000e/xHCI: da fare |
| Nucleo | IPv4/IPv6, TCP (CUBIC), UDP, ICMP, DHCP, DNS: `smoltcp` | nel kernel, crate `net/`; DHCP provato in QEMU su 2 schede |
| Sicurezza | casualità RDRAND + BLAKE2s (`rng.rs`), ISN e porte casuali (smoltcp), anti-spoofing e limiti per dispositivo nel NAT | SYN cookie, virtio-rng: da fare |
| Router | hotspot: NAT44 con firewall a stato, server DHCP, ARP (`router/`, `hotspot.rs`) | provato in QEMU con due macchine; DNS con cache e IPv6: da fare |
| VPN | WireGuard nel kernel (`wg/`): client come scheda della rete unica (`vpn.rs`, file `.conf`), server per i dispositivi abbinati (`vpns.rs`); client provato in QEMU contro boringtun | aggancio PSK post-quantum: da fare |
| Multi-rete | rete in uscita scelta per salute (sonda ARP al gateway ogni 2 s), riserva automatica e ritorno; connessioni aperte restano sulla loro scheda; la VPN segue la rete | provato in QEMU (`test-uplink.sh`); bilanciamento per flusso: da fare |
| IPv6 | RA/SLAAC/RDNSS, indirizzi privati RFC 7217 e RFC 8981 | da fare |
| DNS | risoluzione nel kernel (smoltcp) con cache di 5 minuti; netio accetta nomi | provato in QEMU (`test-dns.sh`, server di prova sull'host) |
| TLS | rustls 0.23 (TLS 1.2/1.3) con crittografia RustCrypto e radici Mozilla, tutto Rust: niente C né SSE (`tlsio.rs`) | provato in QEMU (`test-tls.sh`); provider RustCrypto ancora alfa: **da verificare** |
| DNS cifrato | escalation a 3 livelli (scelta di Ivan): DNS su TLS (853), poi DNS su HTTPS (443), poi DNS della rete in chiaro con avviso. Server: Quad9, poi Cloudflare. Domande riempite a 128 byte, TTL vero in cache, niente User-Agent, niente mascheramento (`netio.rs`, `net/src/dnsmsg.rs`) | provato in QEMU: `test-tls.sh` (TLS e HTTPS), `test-dns.sh` (ripiego); IPv6 (AAAA) e DNSSEC: da fare |

## Scelte motivate dalla ricerca
- **Non scriviamo un TCP nostro per il kernel.** smoltcp ha già CUBIC, window scaling,
  timestamp, riordino, DHCP e DNS. Il TCP di `sim/` resta per il profilo GBA.
- **Niente MPTCP, TCP Fast Open, BBR, QUIC nel nucleo.** Complessi, poco usati o ancora bozze.
  QUIC solo in spazio utente, più avanti.
- **Più reti insieme = per flusso, non per pacchetto.** Ogni connessione resta su un uplink;
  i nuovi flussi vanno sull'uplink sano. Unire una sola connessione su più reti richiede un
  server nostro dall'altra parte (VPN di aggregazione): **da valutare**.
- **Hotspot mentre si è collegati.** Via cavo/USB funziona con due schede. Via Wi-Fi richiede
  una scheda che supporti stazione + access point insieme: AR9271 sì sullo stesso canale
  (**da verificare**).

## Firmware: aperti per primi, chiusi solo nella corazza (deciso da Ivan, 2026-12-02)
- **Aperto:** driver e firmware open source si riscrivono in Rust nei nostri microkernel
  (es. ath9k, r8169). Il firmware AR9271: prima compilato dal sorgente C, poi portato in Rust.
- **Chiuso/firmato** (Intel, Realtek, MediaTek, Broadcom): non si può riscrivere (firma del
  produttore, norme radio, licenze). Si carica solo per singola scheda, dentro la **corazza**:
  - IOMMU: la scheda vede solo i suoi buffer DMA; ogni accesso fuori genera un allarme.
  - Lista bianca dei comandi nel microkernel del driver; il resto è bloccato e segnalato.
  - Controllo dei frame consegnati (tipo, dimensione, frequenza) con allarmi sulle anomalie.
  - Impronta SHA-256 del firmware approvato: un firmware diverso non parte.
  - Limite: la radio può trasmettere da sola; con IOMMU e cifratura end-to-end non ha dati
    del sistema né traffico in chiaro da inviare.

## Privacy (deciso 2026-12-02)
- Niente imitazione di altri sistemi operativi: servirebbe ad aggirare i controlli di chi
  gestisce la rete. Si fa invece:
- MAC diverso per ogni rete, stabile sulla stessa (`router/src/privacy.rs`).
- Profilo che rivela il minimo: il client DHCP non manda nome né versione del sistema.
- Avvisi: rete mai vista (dal MAC del gateway) e dispositivo nuovo sull'hotspot.

## Fonti principali
smoltcp 0.13 (docs.rs/smoltcp), WireGuard (wireguard.com/protocol), RFC 6528, 6056, 5961, 4987,
7844, 7217, 8981, 4787, 5382, 8966; manuale VirtualBox (schede emulate); driver Redox e Theseus
per e1000/rtl8168; open-ath9k-htc-firmware (github.com/qca).
