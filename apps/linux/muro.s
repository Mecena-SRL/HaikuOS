# Programma Linux x86-64 senza libc, a indirizzo fisso come tanti (0x400000, dove HaikuOS ha il kernel).
# Il figlio cambia una pagina e poi legge la memoria del kernel: deve finire con SIGSEGV. Il padre lo
# aspetta e controlla che la sua copia della pagina non sia cambiata.
.intel_syntax noprefix
.globl _start
_start:
    mov dword ptr [rip + dato], 7
    mov eax, 57             # fork()
    syscall
    test eax, eax
    js 1f
    jnz 2f
    mov dword ptr [rip + dato], 9
    mov eax, dword ptr [0x100000]
    mov eax, 60             # se la lettura riesce: exit(0), e il padre non trova il segnale
    xor edi, edi
    syscall
2:  mov edi, eax            # wait4(figlio, &stato, 0, 0)
    lea rsi, [rip + stato]
    xor edx, edx
    xor r10d, r10d
    mov eax, 61
    syscall
    mov eax, [rip + stato]
    and eax, 0x7f
    cmp eax, 11
    jne 1f
    cmp dword ptr [rip + dato], 7
    jne 1f
    mov eax, 1
    mov edi, 1
    lea rsi, [rip + msg]
    mov edx, OFFSET msg_len
    syscall
    xor edi, edi
    jmp 3f
1:  mov edi, 1
3:  mov eax, 231            # exit_group
    syscall
msg: .ascii "kernel irraggiungibile, memoria del padre intatta\n"
.set msg_len, . - msg
.bss
.balign 8
dato: .skip 4
stato: .skip 4
