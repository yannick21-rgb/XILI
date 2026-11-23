
.global _start
.section .text
_start:
    mov $1, %rax
    xor %rdi, %rdi
    mov $1, %rdi
    mov $msg, %rsi
    mov $13, %rdx
    syscall
    mov $60, %rax
    xor %rdi, %rdi
    syscall
.section .data
msg:
    .ascii "Hello, world\n"
