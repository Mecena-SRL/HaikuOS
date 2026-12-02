# Rete per gli aggiornamenti

Stato dei pezzi, in ordine di percorso dei dati. Tutto ciò che è testato è testato sull'host.

| Pezzo | Dove | Stato |
|---|---|---|
| Framing virtio-net (intestazione 12 byte, MAC) | `virtio/src/net.rs` | testato sull'host |
| DHCP: DISCOVER, REQUEST, lettura OFFER/ACK | `dhcp/` | testato sull'host |
| Client HTTP/1.1 | `web/src/http.rs` | già su main |
| Client TLS 1.3 (embedded-tls, webpki) | `tls/` | su main (PR #419), test verdi |
| Download manifest + immagine, SHA-256 | `updfetch/` | testato sull'host con connettore finto |
| Driver virtio-net sul dispositivo (code, interrupt) | — | **non fatto** |
| TCP su virtio-net sul dispositivo | — | **non fatto** (esiste solo nel simulatore) |
| Connettore reale TCP+TLS per `web::http::Connector` | — | **non fatto** |
| Collegamento a `desk::updates::Source` e scrittura slot | `desk/src/updates.rs` | **non fatto** |

**da verificare:** download reale da GitHub; latenza e memoria su hardware o QEMU; il limite di 64 MiB per l'immagine (`updfetch::IMAGE_MAX`) va misurato contro lo spazio disponibile.
