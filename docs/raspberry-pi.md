# HaikuOS su Raspberry Pi (telefono vero)

Kernel in `rpi/` (Pi 3, BCM2837; Pi 4 con `--features pi4`). Usa gli stessi driver di `sim/src`
provati sull'host: livello AT del SIM7600 (`sim7600.rs`), radio (`radio.rs`), GPS (`gnss.rs`),
I2C del Pi (`bsc.rs`), sensori (`imu.rs`), radio FM/AM (`radio_fm.rs`).

| Cosa | Dove |
|---|---|
| Console | mini UART (GPIO 14/15 se il Bluetooth resta acceso; in QEMU è la seconda seriale) |
| Modulo SIM7600G-H HAT | PL011, GPIO 14 (TX) e 15 (RX), 115200 8N1 |
| Sense HAT (B), radio Si4732 | I2C1, GPIO 2 (SDA) e 3 (SCL), 100 kHz |

Stato: avvio da EL2 a EL1, un core, MMU spenta, polling. Da fare per la scheda vera: MMU con
memoria cache (servono gli atomici), interrupt, il pin PWRKEY del modulo, schermo HDMI.

## Prova in QEMU

`rpi/scripts/test-rpi.sh`: Pi 3 emulato, modem finto (`modem-finto.py`) sulla PL011. Il kernel
si registra in rete, legge il GPS, manda un SMS, chiama, riceve un SMS e una chiamata.
In QEMU 8.2 l'I2C del Pi non è emulato: sensori e radio risultano assenti (`bsc.rs` è provato
sull'host in `sim/tests/bsc.rs`).

## Sulla scheda

1. Scheda SD con la partizione di boot del firmware Raspberry Pi (`bootcode.bin`, `start.elf`, `fixup.dat`).
2. `rpi/scripts/kernel8.sh` (o `kernel8.sh pi4`) e copia `rpi/kernel8.img` sulla partizione.
3. `config.txt`: `arm_64bit=1`, `enable_uart=1`, `dtoverlay=disable-bt` (PL011 sui GPIO 14/15), `dtparam=i2c_arm=on`.
4. HAT SIM7600 con i ponticelli UART verso il Pi; Sense HAT (B) e radio sull'I2C.
