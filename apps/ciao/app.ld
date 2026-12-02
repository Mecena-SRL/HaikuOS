/* Codice e costanti nella prima pagina (sola lettura), dati nella seconda (non eseguibili):
   prima `.bss.app` (la pagina che il kernel legge), poi il resto. Gli zeri non stanno nel file.
   Se il codice supera 4 KB il collegamento fallisce. */
ENTRY(_start)
SECTIONS {
    . = BASE;
    .text : { *(.text._start) *(.text .text.*) *(.rodata .rodata.*) }
    . = BASE + 0x1000;
    .bss (NOLOAD) : { *(.bss.app) *(.bss .bss.*) *(COMMON) }
    .data : { *(.data .data.*) }
    /DISCARD/ : { *(.eh_frame*) *(.comment) *(.note*) }
}
