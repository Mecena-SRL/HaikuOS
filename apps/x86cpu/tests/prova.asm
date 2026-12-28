; Un programma del modo reale che usa memoria, pila, chiamate e interruzioni. Rifare: nasm -f bin -o prova.bin prova.asm
        org 0x100
        xor ax, ax
        mov es, ax
        mov word [es:0x60*4], servizio      ; aggancia INT 60h
        mov [es:0x60*4+2], cs
        ; crivello: i primi sotto 10000 sono 1229
        push cs
        pop es
        mov di, 0x2000
        mov cx, 10000
        xor al, al
        cld
        rep stosb
        xor bx, bx
        mov si, 2
.prossimo:
        cmp byte [si+0x2000], 0
        jne .salta
        inc bx
        mov ax, si
        mul si
        test dx, dx
        jnz .salta
.segna:
        cmp ax, 10000
        jae .salta
        mov di, ax
        mov byte [di+0x2000], 1
        add ax, si
        jmp .segna
.salta:
        inc si
        cmp si, 10000
        jb .prossimo
        ; chiamata lontana, interruzione, indirizzi a 32 bit
        push cs
        call lontana
        int 0x60
        mov ecx, 100
        xor eax, eax
.somma: add eax, ecx
        loop .somma
        mov esi, 0x1000
        mov [esi*2+0x1000], eax
        les di, [puntatore]
        hlt
lontana:
        add bx, 1
        retf
servizio:
        add bx, 10
        iret
puntatore:
        dw 0x1234, 0x5678
