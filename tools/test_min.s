.global _start

.section .data
test_var:
    .long 42

.section .text
_start:
    movq $1, %rax
    movq $1, %rdi
    leaq test_var(%rip), %rsi
    movq $4, %rdx
    syscall
    movq $60, %rax
    xorq %rdi, %rdi
    syscall
