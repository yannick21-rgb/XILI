.global _start

.equ SYS_READ,   0
.equ SYS_WRITE,  1
.equ SYS_CLOSE,  3
.equ SYS_OPENAT, 257
.equ SYS_EXIT,   60
.equ MAX_LOOPS,  250

.section .data
evdev_event11:
    .asciz "/dev/input/event11"
evdev_event12:
    .asciz "/dev/input/event12"
digits:
    .space 32

.section .bss
    .balign 16
buf:
    .space 64

.section .text
_start:
    /* openat(AT_FDCWD, "/dev/input/event11", O_RDONLY, 0) -> r12 */
    movq $-100, %rdi
    leaq evdev_event11(%rip), %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    movq $SYS_OPENAT, %rax
    syscall
    testq %rax, %rax
    js       fail
    movq %rax, %r12

    /* openat(AT_FDCWD, "/dev/input/event12", O_RDONLY, 0) -> r13 */
    movq $-100, %rdi
    leaq evdev_event12(%rip), %rsi
    xorq %rdx, %rdx
    xorq %r10, %r10
    movq $SYS_OPENAT, %rax
    syscall
    testq %rax, %rax
    js       fail
    movq %rax, %r13

    /* ATTENTION : `syscall` ecrase %rcx et %r11 ; le noyau ecrase aussi
     * %r15 (utilise pour user RSP dans syscall_entry). Les comptages
     * vivent dans %rbx, %r12, %r13, %r14 et le compteur dans %rbp. */
    xorq %rbx, %rbx          /* evenements clavier */
    xorq %r14, %r14          /* evenements souris  */
    movq $MAX_LOOPS, %rbp
.loop:
    movq $SYS_READ, %rax
    movq %r12, %rdi
    leaq buf(%rip), %rsi
    movq $64, %rdx
    syscall
    testq %rax, %rax
    jle  .skip_kb            /* 0 = rien a lire, negatif = errno */
    incq %rbx
.skip_kb:
    movq $SYS_READ, %rax
    movq %r13, %rdi
    leaq buf(%rip), %rsi
    movq $64, %rdx
    syscall
    testq %rax, %rax
    jle  .skip_mouse
    incq %r14
.skip_mouse:
    decq %rbp
    jnz  .loop

    movq $SYS_WRITE, %rax
    movq $1, %rdi
    leaq done_msg(%rip), %rsi
    movq $done_msg_len, %rdx
    syscall

    movq $SYS_WRITE, %rax
    movq $1, %rdi
    leaq kb_count(%rip), %rsi
    movq $kb_count_len, %rdx
    syscall
    movq %rbx, %rax
    call print_uint

    movq $SYS_WRITE, %rax
    movq $1, %rdi
    leaq newline(%rip), %rsi
    movq $1, %rdx
    syscall

    movq $SYS_WRITE, %rax
    movq $1, %rdi
    leaq mouse_count(%rip), %rsi
    movq $mouse_count_len, %rdx
    syscall
    movq %r14, %rax
    call print_uint

    movq $SYS_WRITE, %rax
    movq $1, %rdi
    leaq newline(%rip), %rsi
    movq $1, %rdx
    syscall

    movq $SYS_CLOSE, %rax
    movq %r12, %rdi
    syscall
    movq $SYS_CLOSE, %rax
    movq %r13, %rdi
    syscall
    movq $SYS_EXIT, %rax
    xorq %rdi, %rdi
    syscall

fail:
    movq $SYS_WRITE, %rax
    movq $1, %rdi
    leaq fail_msg(%rip), %rsi
    movq $fail_msg_len, %rdx
    syscall
    movq $SYS_EXIT, %rax
    movq $1, %rdi
    syscall

/* print_uint : formate %rax dans un tampon statique puis un seul write.
 * Ne touche ni %rbx/%r12/%r13/%r15, ni %rcx (ecrase par syscall). */
print_uint:
    leaq digits+31(%rip), %r8
    xorq %r9, %r9
.countloop:
    testq %rax, %rax
    je   .print
    xorq %rdx, %rdx
    movq $10, %r10
    divq %r10                   /* rax = quotient, rdx = reste */
    addq $48, %rdx
    decq %r8
    movb %dl, (%r8)
    incq %r9
    jmp  .countloop
.print:
    testq %r9, %r9
    jnz  .hasdigits
    decq %r8
    movb $48, (%r8)
    incq %r9
.hasdigits:
    movq $SYS_WRITE, %rax
    movq $1, %rdi               /* fd = stdout */
    movq %r8, %rsi              /* buffer = digits */
    movq %r9, %rdx              /* longueur */
    syscall
    ret

.section .rodata
done_msg:
    .asciz "probe_j7d: OK"
done_msg_len = . - done_msg - 1
kb_count:
    .asciz "keyboard: "
kb_count_len = . - kb_count - 1
mouse_count:
    .asciz "mouse:     "
mouse_count_len = . - mouse_count - 1
newline:
    .byte 10
fail_msg:
    .asciz "J7.3: ECHEC lecture evdev"
fail_msg_len = . - fail_msg - 1
