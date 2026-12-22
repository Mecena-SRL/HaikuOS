# Come `cat > file`: copia l'ingresso nel file dato, o sull'uscita. Serve a provare tastiera, Ctrl+C e file
# (`desk/tests/linux.rs`). Gira uguale su Linux.
.intel_syntax noprefix
.globl _start
_start:
    mov r12d, 1             # uscita
    cmp qword ptr [rsp], 2
    jl 1f
    mov rdi, [rsp + 16]
    mov eax, 2              # open(argv[1], O_CREAT | O_TRUNC | O_WRONLY, 0644)
    mov esi, 0x241
    mov edx, 0x1A4
    syscall
    test rax, rax
    js 3f
    mov r12, rax
1:  xor eax, eax            # read(0, buf, 512)
    xor edi, edi
    lea rsi, [rsp - 512]
    mov edx, 512
    syscall
    test rax, rax
    jle 2f
    mov rdx, rax
    mov eax, 1
    mov rdi, r12
    syscall
    jmp 1b
2:  xor edi, edi
    jmp 4f
3:  mov edi, 1
4:  mov eax, 231
    syscall
