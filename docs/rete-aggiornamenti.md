# Rete per gli aggiornamenti

Stato dei pezzi, in ordine di percorso dei dati. Tutto ciò che è testato è testato sull'host.

| Pezzo | Dove | Stato |
|---|---|---|
| Framing virtio-net (intestazione 12 byte, MAC) | `virtio/src/net.rs` | testato sull'host |
| DHCP | `net/` (smoltcp) | provato in QEMU, anche con due schede |
| Client HTTP/1.1 | `web/src/http.rs` | già su main |
| Client TLS 1.3 (embedded-tls, webpki) | `tls/` | su main (PR #419), test verdi |
| Download manifest + immagine, SHA-256 | `updfetch/` | testato sull'host con connettore finto |
| Driver virtio-net nel kernel, DHCP al boot | `x86/kernel/src/vnet.rs` | **provato in QEMU** (`x86/scripts/test-virtio-net.sh`) |
| Stack TCP/IP e socket bloccante | `net/` (smoltcp) | test sull'host e in QEMU |
| Download http dal kernel, verifica SHA-256 | `x86/kernel/src/netio.rs`, `updfetch/` | **provato in QEMU** verso server locale (`x86/scripts/test-update-net.sh`) |
| HTTPS nel kernel: rustls + RustCrypto + radici Mozilla | `x86/kernel/src/tlsio.rs` | **provato in QEMU** (`x86/scripts/test-tls.sh`): download verificato, CA estranea rifiutata |
| Collegamento a `desk::updates::Source` e scrittura slot | `desk/src/updates.rs` | **non fatto** |

**Note di diagnosi:** il server di QEMU (SLIRP) manda segmenti da 1460 byte anche se il SYN annuncia MSS 128: per questo il TCP del kernel usa `wide-mss` (sim) e finestra da 4 KB. Il profilo GBA di sim resta a 128.

**da verificare:** download reale da GitHub; latenza e memoria su hardware o QEMU; il limite di 64 MiB per l'immagine (`updfetch::IMAGE_MAX`) va misurato contro lo spazio disponibile.
