/* Codice e costanti nelle prime 4 pagine (sola lettura), dati dalla quinta (non eseguibili):
   prima `.bss.app` (la pagina che il kernel legge), poi il resto. Gli zeri non stanno nel file.
   Se il codice supera 16 KB il collegamento fallisce. */
ENTRY(_start)
SECTIONS {
    . = BASE;
    .text : { *(.text._start) *(.text .text.*) *(.rodata .rodata.*) }
    . = BASE + 0x4000;
    .bss (NOLOAD) : { *(.bss.app) *(.bss .bss.*) *(COMMON) }
    .data : { *(.data .data.*) }
    /DISCARD/ : { *(.eh_frame*) *(.comment) *(.note*) }
}
