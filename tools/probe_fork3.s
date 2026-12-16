; probe_fork3.s — fork + wait4 : le parent vérifie le PID et le statut 42.
;
; Marqueurs :
;   K0 avant fork
;   K1 parent fork ok (RAX = pid enfant)
;   K2 enfant tourne (exit 42)
;   K3 wait4 PID + statut OK
;   K4 final OK

global _start

%define SYS_WRITE      1
%define SYS_FORK       57
%define SYS_WAIT4      61
%define SYS_EXIT       60

section .text
_start:
    mov rax, SYS_WRITE
    mov rdi, 1
    lea rsi, [rel m_k0]
    mov rdx, m_k0_len
    syscall

    ; fork
    mov rax, SYS_FORK
    syscall
    test rax, rax
    js .fail
    jz .child

    ; parent : mémoriser le PID enfant (r12), K1, puis wait4(-1, &status, 0)
    mov r12, rax
    mov rax, SYS_WRITE
    mov rdi, 1
    lea rsi, [rel m_k1]
    mov rdx, m_k1_len
    syscall

    ; RSI/RDX doivent etre reparames juste avant wait4 : le write de K1
    ; a ecrase RSI.
    mov rdi, -1
    lea rsi, [rel status]
    xor edx, edx
    mov rax, SYS_WAIT4
    syscall
    mov rbx, rax                  ; retour de wait4, avant tout write

    ; vérification du PID et du statut
    cmp rbx, r12
    jne .badpid
    cmp dword [rel status], 42 << 8
    jne .badstatus

    mov rax, SYS_WRITE
    mov rdi, 1
    lea rsi, [rel m_k3]
    mov rdx, m_k3_len
    syscall
    mov rax, SYS_WRITE
    mov rdi, 1
    lea rsi, [rel m_k4]
    mov rdx, m_k4_len
    syscall
    mov rax, SYS_EXIT
    xor edi, edi
    syscall

.child:
    mov rax, SYS_WRITE
    mov rdi, 1
    lea rsi, [rel m_k2]
    mov rdx, m_k2_len
    syscall
    mov rax, SYS_EXIT
    mov edi, 42
    syscall

.badpid:
    mov rax, SYS_WRITE
    mov rdi, 1
    lea rsi, [rel m_err_pid]
    mov rdx, m_err_pid_len
    syscall
    mov edi, 1
    jmp .exit
.badstatus:
    mov rax, SYS_WRITE
    mov rdi, 1
    lea rsi, [rel m_err_status]
    mov rdx, m_err_status_len
    syscall
    mov edi, 2
    jmp .exit
.fail:
    mov rax, SYS_WRITE
    mov rdi, 1
    lea rsi, [rel m_err_fork]
    mov rdx, m_err_fork_len
    syscall
    mov edi, 3
.exit:
    mov rax, SYS_EXIT
    syscall

section .bss
status: resb 4

section .rodata
m_k0:      db "K0: avant fork", 10
m_k0_len   equ $ - m_k0
m_k1:      db "K1: parent fork ok", 10
m_k1_len   equ $ - m_k1
m_k2:      db "K2: enfant tourne exit42", 10
m_k2_len   equ $ - m_k2
m_k3:      db "K3: wait4 pid+status OK", 10
m_k3_len   equ $ - m_k3
m_k4:      db "K4: fork/wait4 OK", 10
m_k4_len   equ $ - m_k4
m_err_pid:     db "K0: wait4 mauvais pid", 10
m_err_pid_len  equ $ - m_err_pid
m_err_status:  db "K0: statut inattendu", 10
m_err_status_len equ $ - m_err_status
m_err_fork:    db "K0: ECHEC fork", 10
m_err_fork_len equ $ - m_err_fork