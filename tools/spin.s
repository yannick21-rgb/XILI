; spin.s — second processus utilisateur pour le test de préemption J3.6.
;
; Écrit un 'M' sur la série, puis boucle en espace utilisateur pendant
; que le timer préempte entre ce processus et le shell.

global _start

%define SYS_WRITE 1

section .text
_start:
.loop:
    mov rax, SYS_WRITE
    mov rdi, 1
    mov rsi, msg
    mov rdx, 1
    syscall

    ; Boucle calibrée pour laisser plusieurs ticks de timer entre
    ; deux marqueurs (100 Hz sous QEMU).
    mov rcx, 4000000
.delay:
    dec rcx
    jnz .delay
    jmp .loop

section .rodata
msg: db 'M'
