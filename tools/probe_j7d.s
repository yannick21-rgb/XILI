.global _start
.equ SYS_OPEN, 257
.equ SYS_READ, 0
.equ SYS_CLOSE, 3
.equ SYS_EXIT, 60
.equ SYS_WRITE, 1
.equ SYS_FCNTL, 55
.equ F_GETFL, 3
.equ F_SETFL, 16
.equ O_NONBLOCK, 0x800
.equ MAX_LOOPS, 250

.section .data
evdev_event11:
    .asciz "/dev/input/event11"
evdev_event12:
    .asciz "/dev/input/event12"

.section .bss
    .balign 16
digits:
    .space 24
buf:
    .space 64

.section .text
_start:
    /* open /dev/input/event11 */
    movq $SYS_OPEN, %rax
    leaq evdev_event11(%rip), %rsi
    xorq %rdx, %rdx
    syscall
    testq %rax, %rax
    js       fail
    movq %rax, %r12

    /* open /dev/input/event12 */
    movq $SYS_OPEN, %rax
    leaq evdev_event12(%rip), %rsi
    xorq %rdx, %rdx
    syscall
    testq %rax, %rax
    js       fail
    movq %rax, %r13

    /* non-blocking sur le clavier */
    movq $SYS_FCNTL, %rax
    movq %r12, %rdi
    movq $F_GETFL, %rsi
    syscall
    movq %rax, %r8
    movq $SYS_FCNTL, %rax
    movq %r12, %rdi
    movq $F_SETFL, %rsi
    orq $O_NONBLOCK, %r8
    movq %r8, %rdx
    syscall

    /* non-blocking sur la souris */
    movq $SYS_FCNTL, %rax
    movq %r13, %rdi
    movq $F_GETFL, %rsi
    syscall
    movq %rax, %r8
    movq $SYS_FCNTL, %rax
    movq %r13, %rdi
    movq $F_SETFL, %rsi
    orq $O_NONBLOCK, %r8
    movq %r8, %rdx
    syscall

    /* boucle bornée */
    movq $0, %rbx
    movq $0, %rcx
    movq $MAX_LOOPS, %r10
.loop:
    movq $SYS_READ, %rax
    movq %r12, %rdi
    leaq buf(%rip), %rsi
    movq $64, %rdx
    syscall
    cmpq $-11, %rax
    je   .skip_kb
    testq %rax, %rax
    js   fail
    incq %rbx
.skip_kb:
    movq $SYS_READ, %rax
    movq %r13, %rdi
    leaq buf(%rip), %rsi
    movq $64, %rdx
    syscall
    cmpq $-11, %rax
    je   .skip_mb
    testq %rax, %rax
    js   fail
    incq %rcx
.skip_mb:
    decq %r10
    jnz  .loop

    /* succès */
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
    movq %rcx, %rax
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

print_uint:
    /* %rax = nombre. Place les chiffres à l'envers dans digits, puis write. */
    leaq digits+15(%rip), %r8      /* pointe la fin du buffer */
    xorq %r9, %r9                  /* nb de chiffres */
.loop10:
    testq %rax, %rax
    je   .print
    xorq %rdx, %rdx
    movq $10, %r10
    divq %r10                     /* rax=quotient, rdx=reste */
    addq $48, %rdx
    decq %r8
    movb %dl, (%r8)
    incq %r9
    jmp  .loop10
.print:
    testq %r9, %r9
    jnz  .hasdigits
    decq %r8                       /* nombre=0 -> un '0' */
    movb $48, (%r8)
    incq %r9
.hasdigits:
    movq $SYS_WRITE, %rax
    movq $1, %rdi                  /* fd = 1 = stdout */
    movq %r8, %rsi                 /* buffer */
    movq %r9, %rdx                 /* longueur */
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
