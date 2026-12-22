# Prova sul Nexus 7 (2013, "flo")

Il sistema parte **solo in RAM** con `fastboot boot`: non scrive niente sul tablet. Spegnendo si torna ad Android.
Costruzione: `armv7/scripts/build-flo.sh` → `armv7/build/haikuos-flo.img`.

## Passi
1. Sul computer installa gli strumenti Android (platform-tools: `adb` e `fastboot`).
2. Tablet spento: tieni premuti **volume giù + accensione** finché compare il bootloader (Android disteso).
3. Collega il cavo USB. Nel terminale: `fastboot devices` deve mostrare il tablet.
4. In fondo allo schermo del bootloader leggi **LOCK STATE**. Se è `LOCKED` serve `fastboot oem unlock`:
   **cancella tutti i dati del tablet** (foto, app). Fallo solo se va bene perderli.
5. `fastboot boot haikuos-flo.img`

## Cosa si vede
- Schermo blu notte con **7 barre**: verdi = prova riuscita, rosse = errore. Ultima barra = "ARMv7 pronto".
- Se lo schermo resta nero o col logo: il bootloader ha spento lo schermo prima di partire. Il kernel gira
  lo stesso; per vederlo serve il cavo seriale (sotto). Tieni premuto accensione 10 s per spegnere.

## Seriale (facoltativo)
Cavo dal jack delle cuffie (TRRS, senza resistenze) a un adattatore USB-seriale a 3,3 V:
punta = RX, primo anello = TX, secondo anello = massa. 115200 baud, 8N1. Fonte: df.lth.se/~triad/krad/nexus7-flo.

## Limiti di questo passo
Un solo core, niente tocco, Wi-Fi, suono. GPU Adreno 320: c'è il traduttore dei programmi, mancano driver, accensione e i microcodici di Qualcomm ([gpu-adreno.md](gpu-adreno.md)).
Indirizzi e registri presi da fonti pubbliche: **da verificare** sul tablet.
