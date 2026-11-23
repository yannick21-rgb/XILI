# simple test
global _start
section .text
_start:
    mov rax, 1
    mov rdi, 1
    mov rsi, msg
    mov rdx, 5
    syscall
section .rodata
msg: db "hello", 0
