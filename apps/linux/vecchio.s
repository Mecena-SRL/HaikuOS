# Programma Linux a 32 bit (i386) senza libc. Prova quello che chiede al processore e al cuscinetto: i dati del thread in un
# segmento suo (GS), un segnale con la cornice vecchia e uno con la nuova, un salto fra 32 e 64 bit nello stesso thread, un
# secondo thread coi suoi dati, e `stat` coi numeri lunghi.
.intel_syntax noprefix
.code32
.globl _start
_start:
    mov ebp, 1
    # set_thread_area: la prima voce libera, da `dati`
    mov eax, 243
    lea ebx, area
    int 0x80
    test eax, eax
    jnz no
    mov eax, area
    lea eax, [eax * 8 + 3]
    mov gs, eax
    cmp dword ptr gs:[4], 0x1234
    jne no

    inc ebp
    # sigaction(USR1, vecchia forma) e kill(getpid)
    mov eax, 67
    mov ebx, 10
    lea ecx, vecchio
    xor edx, edx
    int 0x80
    mov eax, 20
    int 0x80
    mov ebx, eax
    mov ecx, 10
    mov eax, 37
    mov esi, 0x5555
    int 0x80
    test eax, eax
    jnz no
    cmp dword ptr visti, 10
    jne no
    cmp esi, 0x5555
    jne no

    inc ebp
    # rt_sigaction(SEGV, SA_SIGINFO): legge a 0x20, e il gestore fa saltare l'istruzione
    mov eax, 174
    mov ebx, 11
    lea ecx, nuovo
    xor edx, edx
    mov esi, 8
    int 0x80
    mov eax, dword ptr [0x20]
    cmp dword ptr visti, 0x20
    jne no

    inc ebp
    # Nel modo a 64 bit e ritorno, con GS al suo posto. Con due salti: QEMU 8.2 sbaglia le chiamate lontane se la CPU ha SMAP
    # (scrive sulla pila coi permessi del kernel).
    mov eax, 7
    .byte 0xea                  # jmp 0x33:lungo
    .long lungo
    .word 0x33
torna:
    cmp eax, 0x77
    jne no
    cmp dword ptr gs:[4], 0x1234
    jne no

    inc ebp
    # clone(VM|FS|FILES|SIGHAND|THREAD|SETTLS), poi futex finché ha finito
    mov eax, 120
    mov ebx, 0xd0f00
    lea ecx, pila + 4096
    lea esi, area2
    push area
    pop dword ptr [esi]
    int 0x80
    test eax, eax
    jz thread
    js no
2:  mov edx, fatto
    test edx, edx
    jnz 3f
    mov eax, 240
    lea ebx, fatto
    xor ecx, ecx
    xor esi, esi
    int 0x80
    jmp 2b
3:  cmp edx, 0x4321
    jne no
    cmp dword ptr gs:[4], 0x1234
    jne no

    inc ebp
    # stat64("/"): una cartella, e la misura nel posto giusto
    mov eax, 195
    lea ebx, radice
    lea ecx, stato
    int 0x80
    test eax, eax
    jnz no
    mov eax, stato + 16
    and eax, 0xf000
    cmp eax, 0x4000
    jne no
    mov eax, 4
    mov ebx, 1
    lea ecx, msg
    mov edx, OFFSET msg_len
    int 0x80
    xor ebx, ebx
    jmp fine
no: mov ebx, ebp
fine:
    mov eax, 252                # exit_group: 0, o la prova andata male
    int 0x80

gestore:
    mov eax, [esp + 4]
    mov visti, eax
    ret
guasto:
    mov eax, [esp + 8]          # siginfo: l'indirizzo
    mov eax, [eax + 12]
    mov visti, eax
    mov eax, [esp + 12]         # ucontext: `mov eax, [0x20]` è lunga 5
    add dword ptr [eax + 20 + 56], 5
    ret
thread:
    mov eax, gs:[4]
    mov fatto, eax
    mov eax, 240                # futex(fatto, WAKE, 1)
    lea ebx, fatto
    mov ecx, 1
    mov edx, 1
    int 0x80
    mov eax, 1
    int 0x80
.code64
lungo:
    mov r9, 0x1122334455667788
    shr r9, 56
    lea eax, [rax * 8 + r9 - 17]
    add eax, 0x77 - 56
    .byte 0xff, 0x2d            # jmp far [rip + ritorno]
    .long ritorno - . - 4
.code32

.data
ritorno: .long torna
    .word 0x23
    .balign 4
area: .long -1, dati, 0xfffff, 0x51
area2: .long 0, dati2, 0xfffff, 0x51
dati: .long 0, 0x1234
dati2: .long 0, 0x4321
vecchio: .long gestore, 0, 0, 0
nuovo: .long guasto, 4, 0, 0, 0
radice: .asciz "/"
msg: .ascii "ciao a 32 bit\n"
.set msg_len, . - msg
.bss
.balign 16
visti: .skip 4
fatto: .skip 4
stato: .skip 96
pila: .skip 4096
