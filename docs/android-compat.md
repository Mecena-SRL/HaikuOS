# Android open source: kernel e componenti da riscrivere

> Stato: ricerca e mappa. Nessun codice copiato da Android o dal kernel Linux (GPL): si usano come specifica. Ogni ipotesi non verificata è **da verificare**.
> Legato a [phone.md](phone.md), [telefono-radio-sim.md](telefono-radio-sim.md), [resource-microkernels.md](resource-microkernels.md).

## 1. Kernel per release Android

Fonte: pagine Android su kernel comune e versioni GKI (lette il 2026-12-02).

| Android | Kernel di riferimento | Fine supporto (ramo) |
|---|---|---|
| 12 | android12-5.10 | 2027-07 |
| 13 | android13-5.10, android13-5.15 | 2027-07 / 2028-07 |
| 14 | android14-5.15, android14-6.1 | 2028-07 / 2029-07 |
| 15 | android15-6.6 | 2028-07 |
| 16 | android16-6.12 | 2029-07 |
| 17 | android17-6.18 | 2030-07 |

- **GKI (Generic Kernel Image):** kernel comune con interfaccia dei moduli stabile (KMI). I driver del produttore sono moduli separati: il kernel si aggiorna senza ricompilarli.
- **Schema di versione:** `androidN-k` nella KMI; `k` cresce solo per correzioni di sicurezza che cambiano la KMI.
- **Implicazione per noi:** un kernel Android non è sostituibile con un altro senza ricompilare i moduli. Il nostro target non è il kernel Linux, ma i microkernel per risorsa: la stessa idea (interfaccia stabile, driver separati) senza il kernel monolitico.

## 2. Da 2.2 a oggi: cosa cambia lato sistema

| Area | Android 2.2 (Froyo) | Oggi (Android 12–17) | Cosa ci interessa |
|---|---|---|---|
| Kernel | Linux 2.6.32 | 5.10 → 6.18 con GKI | interfaccia driver stabile |
| Radio | RIL (`rild`) in C, librerie del produttore | HAL di telefonia con interfaccia AIDL | confine modem/sistema |
| SIM | gestita dal RIL | gestita da telephony, con APDU via HAL | APDU ISO 7816 (fatto in `sim/`) |
| Audio | ALSA + AudioFlinger | AudioHAL AIDL, percorsi per dispositivo | mixer a campioni (microkernel audio) |
| Schermo | framebuffer / gralloc | HWC (compositor HAL) + gralloc | framebuffer e composizione |
| Input | eventi Linux (`evdev`) | eventi Linux + InputFlinger | coda eventi (fatto in `sim/input.rs`) |
| Alimentazione | PowerManager + wakelock | suspend/idle con HAL dedicata | stati di riposo (fatto in `sim/power.rs`) |
| Sicurezza | permessi per UID | SELinux, verified boot, Keystore | capability e firma (da verificare) |

## 3. Cosa riscriviamo come microkernel

| Componente Android | Microkernel nostro | Stato nel repo |
|---|---|---|
| RIL / telephony HAL | Radio (`Kind::Radio`) | prototipo (`sim/src/radio.rs`) |
| SIM / UICC | SIM (`Kind::Sim`) | prototipo (`sim/src/simcard.rs`) |
| AudioHAL | Audio (`Kind::Audio`) | prototipo (`sim/src/audio.rs`) |
| HWC / gralloc | GPU (`Kind::Gpu`) | prototipo (`sim/src/gpu.rs`) |
| InputFlinger | Input (`Kind::Input`) | prototipo (`sim/src/input.rs`) |
| Power HAL | Alimentazione (`Kind::Power`) | prototipo (`sim/src/power.rs`) |
| Keystore / verified boot | Crittografia (`Kind::Crypto`) | prototipo (`sim/src/crypto.rs`) |

## 4. Regole

- **Licenze:** Android (Apache 2.0) e Linux (GPL-2.0) si leggono come specifica. Non si copia codice nei nostri crate.
- **Un componente alla volta:** prima il confine (eventi, comandi, errori), poi il driver. Ogni driver reale sta dietro un trait testabile sull'host.
- **Hardware:** nessun firmware proprietario. Il modem resta una scatola nera filtrata.

## 5. Da verificare

- Versioni esatte delle HAL per ogni release (AIDL e HIDL) e quale è obbligatoria.
- Quali dispositivi open source (Pixel, tablet AOSP, LineageOS) hanno sorgenti driver utili.
- Quanto del kernel di ogni release serve davvero per il telefono (DMA, IOMMU, clock).
- Tempi di supporto dopo la fine del ramo kernel.
