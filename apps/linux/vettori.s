# Programma Linux x86-64 senza libc: padre e figlio tengono valori diversi in tutti i registri vettoriali (AVX
# intero, se il sistema lo dà) attraverso chiamate di sistema e turni del timer, e ognuno controlla i suoi.
.intel_syntax noprefix
.globl _start
_start:
    mov eax, 57                 # fork()
    syscall
    mov r12d, eax
    test eax, eax
    js 9f
    mov eax, 1                  # r13 = AVX acceso (CPUID 1, ECX 27 e 28)
    cpuid
    shr ecx, 27
    and ecx, 3
    cmp ecx, 3
    sete r13b
    movzx r13d, r13b
    lea rbx, [rip + prima]
    lea rbp, [rip + dopo]
    rdtsc
    add eax, r12d
    mov ecx, 128
1:  imul eax, eax, 1103515245
    add eax, 12345
    mov [rbx + rcx * 4 - 4], eax
    dec ecx
    jnz 1b
    test r13d, r13d
    jz 2f
.irp n, 0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15
    vmovups ymm\n, [rbx + 32 * \n]
.endr
    jmp 3f
2:
.irp n, 0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15
    movups xmm\n, [rbx + 16 * \n]
.endr
3:  mov r14d, 400
4:  mov eax, 39                 # getpid()
    syscall
    mov ecx, 10000
5:  dec ecx
    jnz 5b
    mov eax, 32
    test r13d, r13d
    jz 6f
    mov eax, 64
.irp n, 0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15
    vmovups [rbp + 32 * \n], ymm\n
.endr
    jmp 7f
6:
.irp n, 0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15
    movups [rbp + 16 * \n], xmm\n
.endr
7:  mov ecx, eax
    mov rsi, rbx
    mov rdi, rbp
    repe cmpsq
    jne 9f
    dec r14d
    jnz 4b
    test r12d, r12d
    jz 8f
    mov edi, r12d               # wait4(figlio, &stato, 0, 0): anche il figlio ha ritrovato i suoi
    lea rsi, [rip + stato]
    xor edx, edx
    xor r10d, r10d
    mov eax, 61
    syscall
    cmp dword ptr [rip + stato], 0
    jne 9f
    mov eax, 1
    mov edi, 1
    lea rsi, [rip + msg]
    mov edx, OFFSET msg_len
    syscall
8:  xor edi, edi
    jmp 10f
9:  mov edi, 1
10: mov eax, 231                # exit_group
    syscall
msg: .ascii "registri vettoriali intatti\n"
.set msg_len, . - msg
.bss
.balign 64
prima: .skip 512
dopo: .skip 512
stato: .skip 4
