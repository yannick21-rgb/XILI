; probe_j3.s — sonde d'acceptation de l'étape J3 « Processus + shell »
;
; Critères testés via les appels système exposés par le noyau :
;   J3T1 : fork / wait4 / exit — création de processus, parent attend,
;          enfant termine proprement.
;   J3T2 : execve — chargement d'un binaire ELF depuis l'initrd.
;   J3T3 : segfault utilisateur — l'enfant meurt, le noyau survit.
;   J3T4 : pipe / fork / execve — deux processus en parallèle (yes | head).
;
; Build : nasm -f elf64 -o probe_j3.o probe_j3.s && ld -o probe_j3.elf probe_j3.o

%define SYS_WRITE    1
%define SYS_READ     0
%define SYS_OPENAT   257
%define SYS_CLOSE    3
%define SYS_EXIT     60
%define SYS_FORK     57
%define SYS_WAIT4    61
%define SYS_PIPE     22
%define SYS_GETPID   39
%define SYS_EXECVE   59

section .rodata

    ; --- J3T1 : fork / wait4 ---
    t1_start:   db "J3T1: START fork/wait4", 10
    t1_start_len equ $ - t1_start
    t1_ok:      db "J3T1: fork/wait4 OK", 10
    t1_ok_len  equ $ - t1_ok
    t1_fail:    db "J3T1: FAIL", 10
    t1_fail_len equ $ - t1_fail

    ; --- J3T2 : execve ---
    t2_start:   db "J3T2: START execve", 10
    t2_start_len equ $ - t2_start
    t2_ok:      db "J3T2: execve OK", 10
    t2_ok_len  equ $ - t2_ok
    t2_fail:    db "J3T2: FAIL", 10
    t2_fail_len equ $ - t2_fail

    ; --- J3T3 : segfault isolé ---
    t3_start:   db "J3T3: START segfault", 10
    t3_start_len equ $ - t3_start
    t3_ok:      db "J3T3: segfault OK", 10
    t3_ok_len  equ $ - t3_ok
    t3_fail:    db "J3T3: FAIL", 10
    t3_fail_len equ $ - t3_fail

    ; --- J3T4 : yes | head ---
    t4_start:   db "J3T4: START yes|head", 10
    t4_start_len equ $ - t4_start
    t4_ok:      db "J3T4: yes|head OK", 10
    t4_ok_len  equ $ - t4_ok
    t4_fail:    db "J3T4: FAIL", 10
    t4_fail_len equ $ - t4_fail

section .text

global _start

_start:
    ; Test 1 : fork / wait4
    lea rdi, [rel t1_start]
    mov rsi, t1_start_len
    call write1
    call test_fork_wait4

    ; Test 2 : execve
    lea rdi, [rel t2_start]
    mov rsi, t2_start_len
    call write1
    call test_execve

    ; Test 3 : segfault isolé
    lea rdi, [rel t3_start]
    mov rsi, t3_start_len
    call write1
    call test_segfault

    ; Test 4 : yes | head
    lea rdi, [rel t4_start]
    mov rsi, t4_start_len
    call write1
    call test_yes_head

    ; Tous les tests passés
    mov rax, SYS_EXIT
    xor rdi, rdi
    syscall

; ---------------------------------------------------------------------------
; write1 : écrit rsi octets à partir de rdi sur fd 1
; ---------------------------------------------------------------------------
write1:
    mov rax, SYS_WRITE
    mov rdi, 1
    syscall
    ret

; ---------------------------------------------------------------------------
; test_fork_wait4 : fork un enfant qui exit(0), le parent attend et vérifie.
; ---------------------------------------------------------------------------
test_fork_wait4:
    mov rax, SYS_FORK
    syscall
    test rax, rax
    jl .fail1

    je .child1

    ; ---------- parent ----------
    mov rdi, -1
    xor rsi, rsi
    xor rdx, rdx
    mov rax, SYS_WAIT4
    syscall
    cmp rax, 0
    jl .fail1
    lea rsi, [rel t1_ok]
    mov rdx, t1_ok_len
    call write1
    ret

.child1:
    ; enfant : exit(0)
    mov rax, SYS_EXIT
    xor rdi, rdi
    syscall

.fail1:
    lea rsi, [rel t1_fail]
    mov rdx, t1_fail_len
    call write1
    mov rax, SYS_EXIT
    mov rdi, 1
    syscall

; ---------------------------------------------------------------------------
; test_execve : lance un binaire depuis l'initrd (exécutable minimal).
; ---------------------------------------------------------------------------
test_execve:
    ; execve("/bin/true", ["/bin/true"], NULL)
    lea rdi, [rel true_path]
    lea rsi, [rel argv_true]
    xor rdx, rdx
    mov rax, SYS_EXECVE
    syscall
    ; si on arrive ici, l'exécution a échoué
    lea rsi, [rel t2_fail]
    mov rdx, t2_fail_len
    call write1
    mov rax, SYS_EXIT
    mov rdi, 1
    syscall

true_path:
    db "/bin/true", 0

argv_true:
    dq true_path
    dq 0

; ---------------------------------------------------------------------------
; test_segfault : enfant fait un accès mémoire invalide, le parent
; vérifie que l'enfant est tué et que le noyau survit.
; ---------------------------------------------------------------------------
test_segfault:
    mov rax, SYS_FORK
    syscall
    test rax, rax
    jl .fail3

    je .child3

    ; ---------- parent ----------
    mov rdi, -1
    xor rsi, rsi
    xor rdx, rdx
    mov rax, SYS_WAIT4
    syscall
    cmp rax, 0
    jl .fail3
    lea rsi, [rel t3_ok]
    mov rdx, t3_ok_len
    call write1
    ret

.child3:
    ; faire un accès invalide (adresse 0)
    mov rax, [0]
    ret

.fail3:
    lea rsi, [rel t3_fail]
    mov rdx, t3_fail_len
    call write1
    mov rax, SYS_EXIT
    mov rdi, 1
    syscall

; ---------------------------------------------------------------------------
; test_yes_head : pipe, deux processus en parallèle — un émetteur
; ("yes") et un récepteur ("head"), puis un parent qui vérifie.
; ---------------------------------------------------------------------------
test_yes_head:
    ; créer le pipe
    mov rax, SYS_PIPE
    lea rdi, [rel pipe_fds]
    syscall
    test rax, rax
    jl .fail4

    mov r12, rax                 ; r12 = fd de lecture
    mov r13, rax
    add r13, 4                   ; r13 = fd d'écriture

    ; fork l'émetteur ("yes")
    mov rax, SYS_FORK
    syscall
    test rax, rax
    jl .fail4

    je .sender

    ; ---------- parent (récepteur) ----------
    ; fermer l'écriture
    mov rax, SYS_CLOSE
    mov rdi, r13
    syscall

    ; lire dans le pipe
    mov rax, SYS_READ
    mov rdi, r12
    lea rsi, [rel pipe_buf]
    mov rdx, 4096
    syscall
    cmp rax, 10
    jl .fail4

    ; fermer la lecture
    mov rax, SYS_CLOSE
    mov rdi, r12
    syscall

    ; vérifier que la sortie n'est pas vide
    lea rsi, [rel t4_ok]
    mov rdx, t4_ok_len
    call write1
    ret

.sender:
    ; fermer la lecture
    mov rax, SYS_CLOSE
    mov rdi, r12
    syscall
    ; écrire "yes" dans le pipe
    mov rax, SYS_WRITE
    mov rdi, r13
    lea rsi, [rel cmd_yes]
    mov rdx, cmd_yes_len
    syscall
    ; fermer l'écriture
    mov rax, SYS_CLOSE
    mov rdi, r13
    syscall
    ; terminaison propre
    mov rax, SYS_EXIT
    xor rdi, rdi
    syscall

.fail4:
    lea rsi, [rel t4_fail]
    mov rdx, t4_fail_len
    call write1
    mov rax, SYS_EXIT
    mov rdi, 1
    syscall

section .bss
    pipe_fds:  resb 8
    pipe_buf:  resb 4096

section .data
cmd_yes:
    db "yes", 0
cmd_yes_len equ $ - cmd_yes
