# Audio e Bluetooth dei Mac prima del T2

> Chiesto da Ivan il 27/12/2026: piena compatibilità col MacBook Pro 13" del 2013, inizio anno (10,2) e fine anno (11,1). Vale anche per gli altri Mac Intel coi codec CS4206, CS4207 e CS4208. **Provato solo contro codec e controller finti**, fatti coi registri letti da altri su quei Mac: mai su un Mac vero.

## 1. Che cosa c'è dentro

| | Inizio 2013 (10,2) | Fine 2013 (11,1) |
|---|---|---|
| Codec, su un normale controller Intel HDA | Cirrus CS4206 | Cirrus CS4208 |
| Altoparlanti (elemento, convertitore) | 0x0B su 0x04, 0x0A su 0x03 | 0x12 su 0x03, 0x13 su 0x04 |
| Cuffie | 0x09 su 0x02 | 0x10 su 0x02 |
| Microfono interno, digitale | 0x0E, ingresso 1 di 0x06 | 0x1C su 0x09 |
| Microfono degli auricolari | no | 0x18, ingresso 1 di 0x07 |
| Ottica, nella presa delle cuffie | 0x10 | 0x21 |
| Amplificatore degli altoparlanti | GPIO 3 | GPIO 0 |
| Amplificatore delle cuffie | GPIO 1 | sempre acceso |
| Bluetooth, dietro un hub USB interno (0a5c:4500) | BCM20702, 05ac:8286 | BCM20702, 05ac:8289 |

I dati sono dei gemelli da 15" (10,1 e 11,2), gli unici di cui si trova la copia intera dei registri. Che i 13" siano uguali lo dicono i driver di Linux, che li trattano allo stesso modo: **da verificare sul Mac**.

## 2. Che cosa fa il driver in più (`Mac` in `haudio/src/hda.rs`)

- **Amplificatori.** Il codec suona, ma senza il suo filo (GPIO) non si sente niente. Il filo è acceso solo mentre la porta è aperta: a riposo l'amplificatore non consuma, e si spegne prima del flusso.
- **Registri propri.** Sul CS4206 il numero 4 dà al microfono digitale il piedino che divide col GPIO 0. Sul CS4208 i numeri 0x33 e 0x34, come fa Linux: a che servono non è pubblico.
- **Microfoni a +20 dB.** Dicono di stare a 0 dB, ma sono 20 dB sotto. Per il CS4208 lo fanno anche Linux e Haiku-OS; per il CS4206 è una scelta nostra, stessi microfoni.
- **Prese non scritte.** Certi firmware (visto sul 12,1) lasciano ai pin i valori di fabbrica, con sette microfoni che non esistono. Si riconoscono, e valgono quelli della tabella.

## 3. Bluetooth (`x86/kernel/src/btusb.rs`)

Il controller si dichiara «del produttore» (classe FF/01/01) e non Bluetooth: ora si riconosce, per Apple e per chi monta moduli Broadcom. Il programma ce l'ha già dentro, quindi non c'è niente da caricare. È Bluetooth 4.0: tastiere, mouse, cuffie e il loro microfono sono gli stessi degli altri.

I moduli Broadcom dei PC vorrebbero un file `.hcd` che nessuna licenza permette di ridistribuire: partono con la loro ROM, e qualcuno può non bastare.

## 4. Che cosa guardare sul Mac vero

1. Sullo schermo d'avvio: `[ok] audio Cirrus Logic CS4206` (o `CS4208`), con altoparlanti, cuffie, uscita digitale e microfono; `[ok] bluetooth: …, HCI 6, produttore 15`.
2. Un brano dagli altoparlanti, poi le cuffie infilate a metà: il suono deve passare di là, e tornare.
3. Il microfono. Sul 15" del 2012 chi scrisse il driver di Linux sentiva la voce solo a destra e fruscio a sinistra: se succede, si tiene solo il canale destro.
4. Dopo la sospensione, di nuovo il punto 2.

## 5. Fonti

- FreeBSD `hdaa_patches.c` (BSD-2-Clause) e OpenBSD `azalia_codec.c` (ISC): i GPIO.
- Manuale pubblico del CS4207, capitolo 6.15: registri propri e valori di fabbrica delle prese.
- Linux `cs420x.c`, `btusb.c`, `btbcm.c` (GPL): solo fatti, nessun codice.
- Copie dei registri: `cs4206-macbook-pro-101` e `cs4208-macbook-pro-112` in [hda-emu](https://github.com/tiwai/hda-emu); il 12,1 da [una mail su lore.kernel.org](https://lore.kernel.org/c966518e-80f5-ca07-416f-0949da304b8c@schinagl.nl/); interfacce del Bluetooth da [quest'altra](https://lore.kernel.org/lkml/1346000930.1779.29.camel@aeonflux/T/).
