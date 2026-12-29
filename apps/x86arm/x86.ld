/* A indirizzo fisso, nella zona delle app (arm64/src/mmu.rs `USER_BASE`): codice e sola lettura, poi dal blocco da 2 MB
   dopo i dati. Lo carica arm64/src/x86.rs. */
ENTRY(_start)
SECTIONS {
    . = 0x6080000000;
    .text : { *(.text .text.*) }
    .rodata : { *(.rodata .rodata.*) }
    . = ALIGN(0x200000);
    .data : { *(.data .data.*) *(.got .got.*) }
    .bss : { *(.bss .bss.*) *(COMMON) }
    /DISCARD/ : { *(.eh_frame*) }
}
