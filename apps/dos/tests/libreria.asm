; Una libreria NE per la prova: LibMain mette 3 nei suoi dati, la funzione 1 lo rende. nasm -f bin -o libreria.dll libreria.asm
        bits 16
        db 'MZ'
        times 0x3c-2 db 0
        dd ne
        times 0x80-($-$$) db 0

ne:     db 'NE', 5, 1
        dw entries-ne, entries_end-entries
        dd 0
        dw 0x8001               ; libreria, dati unici
        dw 2                    ; il segmento dei dati
        dw 256, 0               ; heap e pila
        dw init-code, 1         ; CS:IP
        dw 0, 0                 ; SS:SP
        dw 2, 0                 ; segmenti, moduli
        dw 0
        dw segments-ne, segments_end-ne, names-ne, names_end-ne, names_end-ne
        dd 0
        dw 0, 4, 0
        db 2, 0
        dw 0, 0, 0, 0x030a
segments:
        dw (code-$$)/16, code_end-code, 0x0000, code_end-code
        dw (data-$$)/16, data_end-data, 0x0001, data_end-data
segments_end:
names:  db 8, 'LIBRERIA'
        dw 0
        db 3, 'TRE'
        dw 1
        db 0
names_end:
entries: db 1, 1, 3             ; un punto nel segmento 1, esportato con i dati condivisi
        dw tre-code
        db 0
entries_end:

        align 16, db 0
code:
init:   mov word [value-data], 3
        mov ax, 1
        retf
tre:    mov ax, ds              ; il caricatore lo cambia in mov ax, DGROUP
        nop
        push ds
        mov ds, ax
        mov ax, [value-data]
        pop ds
        retf
code_end:
        align 16, db 0
data:   times 16 db 0
value:  dw 0
data_end:
