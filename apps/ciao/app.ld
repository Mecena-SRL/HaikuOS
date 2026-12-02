/* Codice e costanti nella prima pagina (sola lettura), dati nella seconda (non eseguibili).
   Se il codice supera 4 KB il collegamento fallisce. */
ENTRY(_start)
SECTIONS {
    . = BASE;
    .text : { *(.text._start) *(.text .text.*) *(.rodata .rodata.*) }
    . = BASE + 0x1000;
    .data : { *(.data.app) *(.data .data.*) *(.bss .bss.*) *(COMMON) }
    /DISCARD/ : { *(.eh_frame*) *(.comment) *(.note*) }
}
