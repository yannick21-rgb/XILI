; Première session graphique XILI, rendue depuis le userland via /dev/wm.
; Le splash sert de fond ; six icônes sont dessinées comme petites fenêtres.

; CREATE_WINDOW title, x, y, width, height, color
%macro CREATE_WINDOW 6
    lea rdi, [rel cmd_buf]
    xor eax, eax
    mov ecx, 9
    cld
    rep stosq
    mov byte [rel cmd_buf], 0x01
    lea rsi, [rel %1]
    lea rdi, [rel cmd_buf + 1]
    mov ecx, 32
    rep movsb
    mov qword [rel cmd_buf + 33], %2
    mov qword [rel cmd_buf + 41], %3
    mov qword [rel cmd_buf + 49], %4
    mov qword [rel cmd_buf + 57], %5
    mov dword [rel cmd_buf + 65], %6
    mov rax, 1                   ; write CREATE
    mov rdi, r12
    lea rsi, [rel cmd_buf]
    mov rdx, 71
    syscall
    cmp rax, 71
    jne fail
    mov rax, 0                   ; read returned window id
    mov rdi, r12
    lea rsi, [rel resp_buf]
    mov rdx, 4
    syscall
    cmp rax, 4
    jne fail
    mov r13d, [rel resp_buf]
    test r13d, r13d
    jle fail
%endmacro

; DRAW_FILL window_id, x, y, width, height, color
%macro DRAW_FILL 6
    mov byte [rel cmd_buf], 0x02
    mov qword [rel cmd_buf + 1], %1
    mov qword [rel cmd_buf + 9], %2
    mov qword [rel cmd_buf + 17], %3
    mov qword [rel cmd_buf + 25], %4
    mov qword [rel cmd_buf + 33], %5
    mov dword [rel cmd_buf + 41], %6
    mov rax, 1
    mov rdi, r12
    lea rsi, [rel cmd_buf]
    mov rdx, 45
    syscall
    cmp rax, 45
    jne fail
%endmacro

global _start
section .text
_start:
    ; Ouvrir le service de fenêtres.
    mov rax, 257                 ; SYS_openat
    mov rdi, -100                ; AT_FDCWD
    lea rsi, [rel wm_path]
    mov rdx, 1                   ; O_WRONLY
    xor r10, r10
    syscall
    test rax, rax
    js fail
    mov r12, rax                 ; fd /dev/wm

    ; Icônes compactes : une surface 31x31 tient dans une page slab.
    CREATE_WINDOW title_files, 40, 92, 40, 40, 0
    DRAW_FILL r13, 0, 0, 40, 40, 0x001A2030
    DRAW_FILL r13, 7, 19, 17, 17, 0x00FF6B2D

    CREATE_WINDOW title_apps, 96, 92, 40, 40, 0
    DRAW_FILL r13, 0, 0, 40, 40, 0x001A2030
    DRAW_FILL r13, 7, 19, 17, 17, 0x00FFC53D

    CREATE_WINDOW title_settings, 152, 92, 40, 40, 0
    DRAW_FILL r13, 0, 0, 40, 40, 0x001A2030
    DRAW_FILL r13, 7, 19, 17, 17, 0x0082AFC8

    CREATE_WINDOW title_terminal, 208, 92, 40, 40, 0
    DRAW_FILL r13, 0, 0, 40, 40, 0x001A2030
    DRAW_FILL r13, 7, 19, 17, 17, 0x00F5F1E6

    CREATE_WINDOW title_trash, 264, 92, 40, 40, 0
    DRAW_FILL r13, 0, 0, 40, 40, 0x001A2030
    DRAW_FILL r13, 7, 19, 17, 17, 0x004B5870

    CREATE_WINDOW title_network, 320, 92, 40, 40, 0
    DRAW_FILL r13, 0, 0, 40, 40, 0x001A2030
    DRAW_FILL r13, 7, 19, 17, 17, 0x003F9B74

    ; Marqueur série : la capture ne valide le bureau qu'après tous les fills.
    mov rax, 1
    mov rdi, 1
    lea rsi, [rel ready_msg]
    mov rdx, ready_len
    syscall

    mov rax, 3                   ; close
    mov rdi, r12
    syscall
    mov rax, 60                  ; exit(0)
    xor rdi, rdi
    syscall

fail:
    mov rax, 1
    mov rdi, 1
    lea rsi, [rel fail_msg]
    mov rdx, fail_len
    syscall
    mov rax, 60
    mov rdi, 1
    syscall

section .rodata
wm_path: db "/dev/wm", 0
title_files:    db "Fichiers", 0
                times 32-($-title_files) db 0
title_apps:     db "Applications", 0
                times 32-($-title_apps) db 0
title_settings: db "Parametres", 0
                times 32-($-title_settings) db 0
title_terminal: db "Terminal", 0
                times 32-($-title_terminal) db 0
title_trash:    db "Corbeille", 0
                times 32-($-title_trash) db 0
title_network:  db "Reseau", 0
                times 32-($-title_network) db 0
ready_msg: db "XILI_DESKTOP_READY", 10
ready_len equ $ - ready_msg
fail_msg: db "XILI_DESKTOP_FAILED", 10
fail_len equ $ - fail_msg

section .bss
cmd_buf: resb 80
resp_buf: resb 16
