# Alimentazione (x86)

Codice: `x86/kernel/src/acpi.rs`. Niente interprete AML completo: i valori si leggono dalle tabelle.

## Spegni e Riavvia (S5)

`acpi::poweroff()` legge `_S5_` dal DSDT e scrive SLP_TYP|SLP_EN nei registri PM1. `acpi::reboot()` usa 0xCF9, poi la tastiera. Prova: `x86/scripts/test-poweroff.sh` (pc, q35, UEFI).

## Sospensione in RAM (S3)

`acpi::suspend()`:

1. legge `_S3_` dal DSDT e la FACS (dal FADT);
2. scrive nella FACS il vettore di risveglio 0x6000, cioè il trampolino dei core secondari (`smp.rs`), con CR0, CR3, CR4 ed EFER presi in quel momento (`smp::arm`);
3. salva i registri e la pila (`s3_save`), svuota le cache (`wbinvd`) e dorme;
4. al risveglio il firmware salta a 0x6000, il trampolino torna a 64 bit e vede `S3_RSP`: rientra in `suspend`;
5. si rifanno GDT, TSS, IDT, PAT, XCR0, seriale, tempo (il TSC riparte da zero, `timer::resume`), APIC e core secondari (`smp::restart`).

Prova: `x86/scripts/test-s3.sh`. QEMU pc e q35 con 2 core: dorme, lo script lo sveglia (`system_wakeup` via QMP), il secondo core lavora di nuovo.

Limiti noti:

- **Dispositivi**: dopo S3 ripartono solo CPU, seriale, APIC e core. Schermo, dischi, USB, rete e audio vanno reinizializzati dai loro driver. Per questo la scrivania non offre ancora "Sospendi".
- **Rete su core dedicato** (`nic::start_core`): il core riparte ma il suo lavoro fisso no.
- **q35 con SeaBIOS**: al risveglio PMBASE dell'ICH9 resta spento, quindi dopo S3 lo spegnimento ACPI non funziona. È un limite di SeaBIOS: su PC veri lo ripristina il firmware.
- **UEFI (OVMF)**: S3 non provato.
- **Hardware vero, da provare**: vettore di risveglio a 0x6000 accettato dal firmware; TSC dopo il risveglio; core secondari (INIT-SIPI); portatili con S0ix ("Modern Standby"), che non hanno `_S3_`: lì `suspend()` restituisce falso.
