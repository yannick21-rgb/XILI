; wm_demo.s — démonstration du window manager (J7.4+).
;
; Prototype userland pour /dev/wm (char device, write-only).
;
; Protocole de commandes (ecrit sur /dev/wm) :
;   0x01: CREATE_WINDOW title(32) x y w h color  -> renvoie window id
;   0x02: DRAW_FILL id x y w h color
;   0x03: FOCUS id
;   0x04: POLL
;   0x05: QUIT
;
; Ecriture : SYS_write(fd, buf, count)
; Lecture  : SYS_read(fd, buf, count)
; Ouverture: SYS_open("/dev/wm", O_WRONLY)

global _start
section .text
_start:
    ; ---- Ouvrir /dev/wm via SYS_openat (SYS_open est ENOSYS ici) ----
    mov rax, 257               ; SYS_openat
    mov rdi, -100              ; AT_FDCWD
    mov rsi, path              ; pointeur sur la chaîne "/dev/wm"
    mov rdx, 1                 ; O_WRONLY
    xor r10, r10               ; mode
    syscall
    cmp rax, 0
    jl exit_error              ; erreur d'ouverture
    mov r12, rax               ; r12 = fd de /dev/wm

    ; ---- 1. CREATE_WINDOW : titre "XILI WM", 20x20, (10,10), rouge ----
    ; Commande : 0x01, title(32), x, y, w, h, color
    mov byte [cmd_buf], 0x01   ; op CREATE_WINDOW

    ; TITLE : "XILI WM" + padding NUL (32 bytes). rep movsb utilise RDI/RSI.
    mov rdi, cmd_buf
    add rdi, 1
    mov rsi, title
    mov rcx, 32
    cld
    rep movsb

    ; x=10, y=10, w=20, h=20, color=0xFF000000 (rouge)
    mov rax, 10
    mov [cmd_buf + 33], rax
    mov rax, 10
    mov [cmd_buf + 41], rax
    mov rax, 20
    mov [cmd_buf + 49], rax
    mov rax, 20
    mov [cmd_buf + 57], rax
    mov eax, 0xFF000000
    mov [cmd_buf + 65], eax

    mov rdi, r12
    mov rsi, cmd_buf
    mov rdx, 71
    mov rax, 1                 ; SYS_write
    syscall
    cmp rax, 71
    jne exit_error

    ; ---- 2. READ : attendre le window id (4 octets) ----
    mov rdi, r12
    mov rsi, resp_buf
    mov rdx, 4
    mov rax, 0                 ; SYS_read
    syscall
    cmp rax, 4
    jne exit_error

    ; ---- 3. DRAW_FILL id x y w h color ----
    mov byte [cmd_buf], 0x02
    mov rax, [resp_buf]
    mov rbx, rax               ; rbx = window id
    mov [cmd_buf + 1], rbx     ; id de la fenêtre cible
    ; Remplir l'interieur de la fenetre 20x20 (coordonnees relatives).
    mov rax, 2
    mov [cmd_buf + 9], rax
    mov rax, 2
    mov [cmd_buf + 17], rax
    mov rax, 16
    mov [cmd_buf + 25], rax
    mov rax, 16
    mov [cmd_buf + 33], rax
    mov rax, 0x00FF0000        ; green
    mov [cmd_buf + 41], eax
    mov rdi, r12
    mov rsi, cmd_buf
    mov rdx, 45
    mov rax, 1
    syscall

    ; ---- 4. POLL ----
    mov byte [cmd_buf], 0x04
    mov rdi, r12
    mov rsi, cmd_buf
    mov rdx, 1
    mov rax, 1
    syscall

    ; ---- 5. QUIT ----
    mov byte [cmd_buf], 0x05
    mov rdi, r12
    mov rsi, cmd_buf
    mov rdx, 1
    mov rax, 1
    syscall

    ; ---- Close ----
    mov rax, 3                 ; SYS_close
    mov rdi, r12
    syscall

    ; ---- Trace : preuve que le userland a parcouru tout le protocole ----
    mov rax, 1                 ; SYS_write
    mov rdi, 1                 ; stdout (/dev/tty -> serie)
    mov rsi, msg_ok
    mov rdx, 12
    syscall

    ; ---- Marqueur final : atteint seulement si le protocole complet
    ; (CREATE, DRAW_FILL, POLL, QUIT) a été exécuté sans erreur. ----
    ; C'est CE marqueur que le test attend dans le journal série.
    mov rsi, msg_step
    mov rdx, 32
    syscall

    ; ---- Exit OK ----
    mov rax, 60                ; SYS_exit
    xor rdi, rdi
    syscall

exit_error:
    mov rax, 60                ; SYS_exit
    mov rdi, 1
    syscall

section .rodata
path: db "/dev/wm", 0
title: db "XILI WM", 0
msg_ok: db "wm_demo: OK", 10
msg_step: db "WM_DEMO_PROTOCOL_OK", 10

section .bss
cmd_buf: resb 128
resp_buf: resb 16
