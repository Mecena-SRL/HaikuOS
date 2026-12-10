# Programma Linux x86-64 senza libc: gira uguale su Linux e su HaikuOS (cuscinetto, docs/process-cushion.md).
# Indirizzo 0x8000000000 = inizio dello spazio di un'app HaikuOS; valido anche per Linux.
.intel_syntax noprefix
.globl _start
_start:
    mov eax, 1              # write(1, msg, len)
    mov edi, 1
    lea rsi, [rip + msg]
    mov edx, OFFSET msg_len
    syscall
    mov eax, 1000           # syscall inesistente: Linux e HaikuOS rispondono -ENOSYS
    syscall
    cmp rax, -38
    jne 1f
    mov eax, 1
    mov edi, 1
    lea rsi, [rip + ok]
    mov edx, OFFSET ok_len
    syscall
1:  mov eax, 231            # exit_group(0)
    xor edi, edi
    syscall
msg: .ascii "ciao da Linux\n"
.set msg_len, . - msg
ok: .ascii "ENOSYS ok\n"
.set ok_len, . - ok
