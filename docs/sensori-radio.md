# Sensori e radio del telefono

Tutto in `sim/src`, `no_std`, senza heap; test sull'host con chip finti che seguono i datasheet
(`sim/tests/sensori.rs`, `sim/tests/telefono_voce.rs`). Collaudo vero quando arrivano le schede.

| Funzione | Chip | Codice | Bus |
|---|---|---|---|
| GPS, GLONASS, Galileo, BeiDou | SIM7600G-H (già in lista) | `sim7600.rs` `gps()` + `gnss.rs` | AT |
| Reti cellulari visibili | SIM7600G-H | `sim7600.rs` `operatori()` (`AT+COPS=?`) | AT |
| Accelerometro, giroscopio, bussola | ICM-20948 + AK09916 (Sense HAT (B)) | `imu.rs` | I2C 0x68, 0x0C |
| Radio FM con RDS, onde medie, lunghe, corte | Si4732/Si4735 | `radio_fm.rs` | I2C 0x11 |

- `gnss.rs`: frasi NMEA RMC e GGA (qualsiasi ricevitore, checksum verificato) e `+CGPSINFO`.
  Interi: gradi × 1e7, quota in cm, velocità in cm/s.
- `imu.rs`: ±2 g e ±250 °/s, unità mg, m°/s, decimi di µT; `verso()` ruota lo schermo,
  `scossa()` riconosce scosse e cadute.
- `radio_fm.rs`: accensione per banda, sintonia, ricerca, scansione di tutta la banda con
  segnale e rumore, volume, nome della stazione dall'RDS. Comandi FM da AN332 (Skyworks);
  la parte AM (0x40-0x42, proprietà 0x34xx) e l'indirizzo I2C sono **da verificare** sul chip.
- Limite: solo ricezione di trasmissioni pubbliche (broadcast). Niente intercettazione di reti
  cellulari o comunicazioni private: `operatori()` dà solo l'elenco pubblico delle reti, come la
  scelta manuale dell'operatore di ogni telefono.

## Acquisti (da confermare)

- Sense HAT (B) Waveshare, £29,30: https://thepihut.com/products/sense-hat-b-for-raspberry-pi
- AM/FM 2 Click MikroElektronika (Si4732): https://www.digikey.co.uk/en/products/detail/mikroelektronika/MIKROE-5793/21304746
  (prezzo da leggere sulla pagina) più un'antenna a filo per FM e onde corte.
- GPS: nessun acquisto, usa l'antenna GNSS inclusa nel SIM7600G-H HAT.
