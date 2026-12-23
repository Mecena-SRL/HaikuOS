# Prova sul Nexus 7 (2013, "flo")

Il sistema parte **solo in RAM** con `fastboot boot`: non scrive niente sul tablet. Spegnendo si torna ad Android.
Costruzione: `armv7/scripts/build-flo.sh` → `armv7/build/haikuos-flo.img` (il kernel, poi i due microcodici della GPU con la loro licenza).

## Passi
1. Sul computer installa gli strumenti Android (platform-tools: `adb` e `fastboot`).
2. Tablet spento: tieni premuti **volume giù + accensione** finché compare il bootloader (Android disteso).
3. Collega il cavo USB. Nel terminale: `fastboot devices` deve mostrare il tablet.
4. In fondo allo schermo del bootloader leggi **LOCK STATE**. Se è `LOCKED` serve `fastboot oem unlock`:
   **cancella tutti i dati del tablet** (foto, app). Fallo solo se va bene perderli.
5. `fastboot boot haikuos-flo.img`
6. Dopo dieci secondi **fotografa lo schermo**, qualunque cosa mostri. Per spegnere: accensione premuta 10 s.

## Cosa si vede
- **Metà alta**: sfondo blu notte e una riga per ogni prova, su verde se è riuscita, su rosso se no.
- **Metà bassa**: due luci che si muovono. Le disegna la GPU: se ci sono, il suo driver funziona. L'ultima riga
  dice quanti disegni fa al secondo.
- **Un numero di otto cifre a metà schermo, e tutto fermo**: si stava accendendo la GPU, e il registro con quel
  numero non ha risposto. È l'indizio più utile che c'è.
- **Schermo nero o col logo**: il bootloader ha spento lo schermo prima di partire. Il kernel gira lo stesso; per
  vederlo serve il cavo seriale (sotto).

## Seriale (facoltativo)
Cavo dal jack delle cuffie (TRRS, senza resistenze) a un adattatore USB-seriale a 3,3 V:
punta = RX, primo anello = TX, secondo anello = massa. 115200 baud, 8N1. Fonte: df.lth.se/~triad/krad/nexus7-flo.
Se il bootloader ha lasciato la seriale spenta non esce niente, e il resto va avanti.

## Che cosa è provato
**Mai provato sul tablet.** Nessun emulatore imita il suo chip. Questa immagine, intera, è partita su un banco nostro:
un processore ARM emulato (Unicorn, un programma GPL che resta fuori dal repository) e il tablet finto delle prove del
driver (`gpudrv/tests/adreno.rs`). Accende la GPU, la prova e disegna, da quattro stati di partenza e con schermi a 2, 3
e 4 byte per punto. Con diciassette guasti messi apposta (orologi fermi, microcodici rovinati, GPU che si blocca) lo dice
in rosso invece di fermarsi muta. Indirizzi e registri vengono da fonti pubbliche: **da verificare** sul tablet.

## Limiti di questo passo
Un solo core, niente tocco, Wi-Fi, suono, memoria interna. La GPU va a 128 MHz ([gpu-adreno.md](gpu-adreno.md)).
