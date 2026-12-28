# Alimentazione (x86)

Codice: `x86/kernel/src/acpi.rs` (tabelle, S5, S3) e `x86/kernel/src/battery.rs` (batteria, con l'interprete `aml/`).

## Spegni e Riavvia (S5)

`acpi::poweroff()` legge `_S5_` dal DSDT e scrive SLP_TYP|SLP_EN nei registri PM1. `acpi::reboot()` usa 0xCF9, poi la tastiera. Prova: `x86/scripts/test-poweroff.sh` (pc, q35, UEFI).

## Sospensione in RAM (S3)

`acpi::can_suspend()` dice se si può: servono `_S3_` nel DSDT, la FACS (dal FADT), uno schermo che poi si riaccende (`gpus::wakes`) e un firmware che non tenga niente di suo nella memoria che il kernel si prende a indirizzi fissi (`mem::firmware_intact`). Se no `suspend` non fa niente: chi offre «Sospendi» lo chieda prima. Poi `acpi::suspend()`:

1. ferma app, rete, USB, audio e dischi; le schede grafiche finiscono ciò che fanno e lo schermo si spegne (`gpus::sleep`);
2. scrive nella FACS il vettore di risveglio 0x6000, cioè il trampolino dei core secondari (`smp.rs`), con CR0, CR3, CR4 ed EFER presi in quel momento (`smp::arm`);
3. salva i registri e la pila (`s3_save`), svuota le cache (`wbinvd`) e dorme;
4. al risveglio il firmware salta a 0x6000, il trampolino torna a 64 bit e vede `S3_RSP`: rientra in `suspend`;
5. si rifanno GDT, TSS, IDT, PAT, XCR0, seriale, tempo (il TSC riparte da zero, `timer::resume`), APIC, schermo e schede grafiche (`gpus::wake`), audio, USB e core secondari (`smp::restart`).

Se il firmware alla fine rifiuta di dormire, lo stesso giro rimette tutto com'era.

Prova: `x86/scripts/test-s3.sh`. QEMU pc e q35 con 4 e 12 core: dorme, lo script lo sveglia (`system_wakeup` via QMP), e tornano gli altri core, audio, USB, dischi, rete e la stessa immagine sullo schermo. Lo script legge da fuori anche i registri della scheda, perché QEMU tiene l'ultima immagine pure a schermo spento.

Limiti noti:

- **Schermo**: il firmware non lo riaccende. Torna nelle macchine virtuali, e sui portatili Intel coi Core dalla 3ª alla 5ª generazione, MacBook Pro 13" 2013 compreso ([gpu-intel.md](gpu-intel.md) §4): questi provati solo su un pannello finto. Su ogni altro PC `can_suspend` dice di no.
- **La prima volta su un computer vero** salvare tutto prima: se lo schermo resta nero si può solo spegnere tenendo premuto il tasto. La scrivania offre «Sospendi» (menu di sistema e Ctrl Alt Canc) e dorme alla chiusura del coperchio: prima salva, blocca lo schermo e scrive tutto, così se lo schermo restasse nero non si perde niente. Al risveglio si rimette anche il controller PS/2. Il coperchio non è provato nemmeno in emulatore.
- **Rete su core dedicato** (`nic::start_core`): il core riparte ma il suo lavoro fisso no.
- **q35 con SeaBIOS**: al risveglio PMBASE dell'ICH9 resta spento, quindi dopo S3 lo spegnimento ACPI non funziona. È un limite di SeaBIOS: su PC veri lo ripristina il firmware.
- **UEFI (OVMF)**: `can_suspend` dice di no, perché OVMF tiene il codice del suo risveglio a 8 MB, sotto il kernel. In più QEMU senza KVM sbaglia l'ultimo salto del suo firmware (un indirizzo tagliato a 16 bit). Aggirati dall'esterno i due ostacoli, il kernel dorme e si risveglia, schermo compreso, con VGA e con virtio-vga.
- **Mac del 2013**: la loro mappa della memoria (vista in un registro d'avvio di Linux di un MacBookPro11,1) lascia libero tutto da 1 MB a 2 GB, ma riserva le pagine 0x58000 e 0x8F000: il loader tiene lo stack sotto 0x8F000 per questo.
- **Hardware vero, da provare**: vettore di risveglio a 0x6000 accettato dal firmware; TSC dopo il risveglio; core secondari (INIT-SIPI); portatili con S0ix ("Modern Standby"), che non hanno `_S3_`: lì `suspend()` restituisce falso.

## Batteria e alimentatore

`aml/` (crate `haiku-aml`, sans-io, ~1000 righe) è un interprete AML piccolo: carica DSDT e SSDT ed esegue i metodi. `battery.rs` gli dà l'accesso all'hardware (memoria, porte, PCI bus 0, CMOS, EC) e:

1. parte solo se le tabelle contengono `EISAID("PNP0C0A")`: desktop e VM non eseguono AML;
2. prende le porte dell'EC dal suo `_CRS` (di solito 0x62/0x66), chiama `\_INI`, `\_SB._INI` e `_REG(EC, 1)`, così l'AML sa che l'EC risponde;
3. `battery::status()` legge `_STA`, `_BIX` o `_BIF` (capacità piena) e `_BST` (stato, consumo, carica); `battery::ac()` legge `_PSR` di `ACPI0003`.

All'avvio il kernel scrive `[ok] batteria: N%, in scarica|in carica` sulla seriale; la scrivania mostra la percentuale nella barra in alto (aggiornata ogni 30 s; senza batteria niente numero).

Prove:

- `cargo test -p haiku-aml`: batteria finta su campi EC (`aml/tests/data/bat.asl`), `_REG`, mutex, While, pacchetti modificati, `_PSR`.
- Tabelle vere (`AML_CORPUS=cartella cargo test -p haiku-aml real_tables -- --nocapture`): MacBook Pro 16" 2019 (MacBookPro16,1), Dell G3 3500, Lenovo G50-80, Acer Aspire 5750 caricate senza blocchi saltati; `_STA`, `_BIF`, `_BST` eseguiti con un EC finto. Sul MacBook con l'EC finto `_BST` fallisce come in ACPICA (`acpiexec`): la lettura SMBus non finisce e il metodo usa un Local vuoto. Tabelle prese da linuxhw/ACPI (non nel repo).
- `x86/scripts/test-battery.sh`: QEMU pc e q35 con una SSDT finta (`bat-ssdt.asl`, legge la CMOS con un IndexField): 50%, in scarica, alimentatore scollegato; senza SSDT nessuna riga.

Limiti e cose da provare su hardware vero:

- **EC vero**: protocollo 0x80/0x81 a polling, mai provato su un portatile. Niente ECDT, niente burst, niente eventi `_Qxx` (la percentuale si rilegge ogni 30 s).
- **MacBook**: la batteria passa dal bus SMBus dell'EC (`SBRW`); va provata su MacBook Pro 2019 vero.
- **Interprete**: niente `Load`/`LoadTable`, Notify ignorati, mutex sempre liberi (un solo core legge), PCI solo bus 0, memoria solo sotto 4 GB. `_INI` dei singoli dispositivi non chiamati.
- **Batteria Smart (ACPI0002, `_SBS`)** e batterie multiple: si legge solo la prima per la barra.
