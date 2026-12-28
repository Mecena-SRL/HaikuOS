; Prova del suono: un blocco di 100 campioni con la Sound Blaster (DMA 1, IRQ 7), poi una nota con l'AdLib.
; Rifare: nasm -f bin -o suono.com suono.asm
        org 0x100
        mov ax, 250Fh
        mov dx, finito
        int 21h
        ; indirizzo lineare del buffer per il DMA
        mov ax, cs
        mov dx, 16
        mul dx
        add ax, onda
        adc dx, 0
        mov bx, ax
        mov al, 5
        out 0Ah, al
        xor al, al
        out 0Ch, al
        mov al, 49h
        out 0Bh, al
        mov al, bl
        out 02h, al
        mov al, bh
        out 02h, al
        mov al, dl
        out 83h, al
        mov al, 99
        out 03h, al
        xor al, al
        out 03h, al
        mov al, 1
        out 0Ah, al
        mov dx, 22Ch
        mov al, 40h
        out dx, al
        mov al, 165         ; 11 kHz
        out dx, al
        mov al, 14h
        out dx, al
        mov al, 99
        out dx, al
        xor al, al
        out dx, al
aspetta:
        hlt
        cmp byte [fatto], 0
        je aspetta
        mov ah, 9
        mov dx, msg
        int 21h
        ; AdLib: un solo operatore udibile, F-number 580 nel blocco 4 = 440 Hz
        mov si, note
.reg:   lodsw
        cmp al, 0
        je .fermo
        mov dx, 388h
        out dx, al
        inc dx
        mov al, ah
        out dx, al
        jmp .reg
.fermo: hlt
        jmp .fermo
finito: mov byte [cs:fatto], 1
        push ax
        mov al, 20h
        out 20h, al
        pop ax
        iret
msg:    db "irq$"
fatto:  db 0
note:   db 0x20,0x21, 0x40,0x3f, 0x60,0xf0, 0x80,0x00, 0x23,0x21, 0x43,0x00, 0x63,0xf0, 0x83,0x00, 0xc0,0x00, 0xa0,0x44, 0xb0,0x32, 0, 0
onda:   times 5 db 230,230,230,230,230,230,230,230,230,230, 26,26,26,26,26,26,26,26,26,26
