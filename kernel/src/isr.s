/* ============================================================
 * isr.s — stubs d'interruption (vecteurs 0..31)
 *
 * Chaque stub uniformise la pile à :
 *   [vector][error_code][rip][cs][rflags]
 *
 * Exceptions SANS code d'erreur : le stub pousse un 0 factice.
 * Exceptions AVEC code d'erreur : le CPU l'a déjà poussé.
 *
 * Le point commun `isr_common` passe rsp (→ cadre) dans rdi et
 * appelle `handle_exception` (Rust, extern "C", → !).
 * ============================================================ */

    .section .text
    .align 16

# --- Point commun ---
isr_common:
    # Sauvegarde du base FS user (MSR IA32_FS) puis des GPR (15 qwords).
    # Le cadre est au-dessus : rdi = rsp + 128 (16 qwords pushes).
    # Le handler lit le FS base a frame-8 et les GPR a frame-128.
    mov $0xC0000100, %ecx
    rdmsr
    shl $32, %edx
    mov %eax, %eax
    or %rdx, %rax
    pushq %rax                     # base FS user
    pushq %r15
    pushq %r14
    pushq %r13
    pushq %r12
    pushq %r11
    pushq %r10
    pushq %r9
    pushq %r8
    pushq %rbp
    pushq %rdi
    pushq %rsi
    pushq %rdx
    pushq %rcx
    pushq %rbx
    pushq %rax
    lea 128(%rsp), %rdi           # rdi = &ExceptionFrame
    call handle_exception

1:  hlt
    jmp 1b

# --- Exception sans code d'erreur : pousser un 0 factice ---
    .macro NOERR vec
    .global isr_stub_\vec
isr_stub_\vec:
    pushq $0
    pushq $\vec
    jmp isr_common
    .endm

# --- Exception avec code d'erreur (déjà poussé par le CPU) ---
    .macro ERR vec
    .global isr_stub_\vec
isr_stub_\vec:
    pushq $\vec
    jmp isr_common
    .endm

NOERR 0   /* #DE  Divide Error                */
NOERR 1   /* #DB  Debug                      */
NOERR 2   /* NMI                            */
NOERR 3   /* #BP  Breakpoint                  */
NOERR 4   /* #OF  Overflow                   */
NOERR 5   /* #BR  BOUND Range Exceeded        */
NOERR 6   /* #UD  Invalid Opcode             */
NOERR 7   /* #NM  Device Not Available        */
NOERR 8   /* #DF  Double Fault (IST1)        */
NOERR 9   /* FS Error                        */
ERR  10   /* #TS  Invalid TSS                 */
ERR  11   /* #NP  Segment Not Present         */
ERR  12   /* #SS  Stack-Segment Fault         */
ERR  13   /* #GP  General Protection Fault    */
ERR  14   /* #PF  Page Fault                  */
NOERR 16  /* #MF  x87 FPU                    */
ERR  17   /* #AC  Alignment Check            */
NOERR 18  /* #MC  Machine Check              */
NOERR 19  /* #XF  SIMD FP Exception           */
NOERR 20  /* #VE  Virtualization Exception   */
ERR  21   /* #VC  Virtual Callable           */
NOERR 22  /* #NPF  Nested Page Fault          */
NOERR 23  /* 23 (reserved)                    */
NOERR 24  /* 24 (reserved)                    */
NOERR 25  /* 25 (reserved)                    */
NOERR 26  /* 26 (reserved)                    */
NOERR 27  /* 27 (reserved)                    */
NOERR 28  /* #HP  Hypervisor Injection        */
ERR  29   /* #HV  Hypervisor                 */
ERR  30   /* #VM  VMX Preemption             */
NOERR 31  /* 31 (reserved)                    */

/* ============================================================
 * Stubs d'interruptions matérielles (vecteurs 32..47)
 *
 * Le CPU n'envoie PAS de code d'erreur pour les IRQ → on pousse
 * un 0 factice + le numéro du vecteur, exactement comme NOERR.
 *
 * Contrairement aux exceptions, les IRQ doivent *revenir* :
 * `irq_common` appelle `handle_irq`, puis `iretq` restaure
 * RIP/CS/RFLAGS. Le handler envoie un EOI au PIC avant de
 * retourner.
 * ============================================================ */

    .section .text
    .align 16

# --- Point commun IRQ : appelle handle_irq, puis iretq ---
# Entrée : rsp → [vector][error_code][rip][cs][rflags]
# handle_irq retourne dans rax le RSP de la prochaine tâche
# (switch contextuel) → mov %rax, %rsp, pop GPRs, iretq
#
# J2.8 : sauvegarde et restauration des 15 registres généraux.
# Sans cela, handle_timer et schedule() clobblent les registres
# de la tâche interrompue → contexte corrompu à la reprise.
irq_common:
    # --- Sauvegarde des GPRs (15 registres, 120 octets) ---
    # Ordre push : r15 (adresse la plus haute) → rax (la plus basse)
    # Le bloc [r15..rax] est en dessous de l'interrupt frame sur la pile.
    pushq %r15
    pushq %r14
    pushq %r13
    pushq %r12
    pushq %r11
    pushq %r10
    pushq %r9
    pushq %r8
    pushq %rbp
    pushq %rdi
    pushq %rsi
    pushq %rdx
    pushq %rcx
    pushq %rbx
    pushq %rax

    # rdi = &gpr_state (= RSP courant, pointe vers le bloc sauvé)
    mov %rsp, %rdi
    call handle_irq           # rax = next_rsp (switch ou non)

    # Si handle_irq a créé une nouvelle tâche (next_rsp != 0), on change
    # de pile puis on restaure ses GPRs comme pour le contexte courant.
    # Si next_rsp = 0, pas de changement : on reste sur la pile courante
    # et on restaure les 15 GPRs, puis on ajuste l'alignement pour que
    # l'iretq (qui lit [rsp]=RIP) voie la vraie adresse de l'IPC.
    test %rax, %rax
    jz 1f                     # saut si next_rsp = 0

    # Changement de tâche : rsp = next_rsp (la pile de la nouvelle tâche)
    mov %rax, %rsp
    jmp 1f                    # restaurer GPRs et dépiler le frame IRQ

1:
    # Pas de changement de tâche : restauration des 15 GPRs de la tâche courante.
    # La pile contient : adresse de retour de call, puis 15 GPRs, puis
    # error_code et vector (cadre d'IRQ). On fait les 15 popq pour restaurer
    # les GPRs (l'ordre est l'inverse du save : rax → r15).
    popq %rax
    popq %rbx
    popq %rcx
    popq %rdx
    popq %rsi
    popq %rdi
    popq %rbp
    popq %r8
    popq %r9
    popq %r10
    popq %r11
    popq %r12
    popq %r13
    popq %r14
    popq %r15

    # Après les 15 popq, rsp pointe sur [vector][error_code][rip][cs][rflags].
    # Écarter les deux mots ajoutés par le stub pour que iretq lise rip.
    add $16, %rsp

2:
    iretq

# --- Stub IRQ : même pattern que NOERR, mais → irq_common ---
    .macro IRQ vec
    .global irq_stub_\vec
irq_stub_\vec:
    pushq $0                  # code d'erreur factice
    pushq $\vec
    jmp irq_common
    .endm

IRQ 32   /* timer (IRQ 0)           */
IRQ 33   /* clavier (IRQ 1)         */
IRQ 34   /* (réservé / cascade)     */
IRQ 35   /* COM2 / IRQ 3            */
IRQ 36   /* COM3 / IRQ 4            */
IRQ 37   /* COM4 / IRQ 5            */
IRQ 38   /* floppy (IRQ 6)          */
IRQ 39   /* fin de session (IRQ 7)  */
IRQ 40   /* esclave (IRQ 8)         */
IRQ 41   /* IRQ 9                   */
IRQ 42   /* IRQ 10                  */
IRQ 43   /* IRQ 11                  */
IRQ 44   /* IRQ 12 (souris)         */
IRQ 45   /* IRQ 13                  */
IRQ 46   /* IRQ 14 (disque)         */
IRQ 47   /* IRQ 15 (disque)         */

/* ============================================================
 * syscall_entry — point d'entrée SYSCALL (J3.2)
 *
 * Le CPU entre ici en anneau 0, sur la pile de l'appelant (anneau 3).
 * RCX = RIP utilisateur, R11 = RFLAGS utilisateur (sauvés par syscall).
 * RAX = numéro de syscall, RDI/RSI/RDX/R10/R8/R9 = arguments.
 *
 * Le handler :
 *   1. Sauvegarde RSP utilisateur dans R15, switch pile noyau
 *   2. Pousse les 15 GPRs (même ordre que irq_common)
 *   3. Appelle handle_syscall(gpr_ptr) — lit/modifie le bloc
 *   4. Restaure les GPRs (RCX=RIP, R11=RFLAGS pour sysret)
 *   5. Restore user RSP
 *   6. `sysret` → retour en anneau 3
 * ============================================================ */

/* Pile noyau pour syscalls — 16 Kio dans la BSS. */
.section .bss
.align 16
.global syscall_stack
syscall_stack:
    .skip 16384
.global syscall_stack_top
syscall_stack_top:

/* Sauvegarde du r15 utilisateur : le stub utilise r15 comme temporaire
 * pour l'RSP utilisateur, mais r15 est callee-saved et doit etre
 * preserve a travers les syscalls. Sans ceci, le userland corrompt ses
 * registres preserves (crashes 'stack smashing', sauts folles). */
.section .bss
.align 8
.global syscall_user_r15
syscall_user_r15:
    .quad 0

/* Dernier RSP utilisateur (mis a jour a chaque retour sysret), pour les
 * diagnostics : le handler d'exception n'a pas le RSP user dans son
 * cadre. */
.global current_user_rsp
current_user_rsp:
    .quad 0

/* Drapeaux pour J3.2 — syscall_entry lit SYSCALL_TEST_DONE
 * pour décider entre sysret (anneau 3) et iretq (anneau 0). */
.align 8
.global SYSCALL_TEST_DONE
SYSCALL_TEST_DONE:
    .byte 0

.global EXIT_REQUESTED
EXIT_REQUESTED:
    .byte 0

/* Stub d'entrée. */
.section .text
.align 16
.extern handle_syscall

.global syscall_entry
syscall_entry:
    # Sauver le r15 utilisateur avant de l'ecraser avec l'RSP utilisateur.
    movq %r15, syscall_user_r15(%rip)
    # Sauvegarder user RSP avant de changer de pile.
    movq %rsp, %r15                # r15 = user RSP (temporaire)
    leaq syscall_stack_top(%rip), %rsp  # switch vers pile noyau
    cli                                # IRQ masquées, comme l'irq_common

    # Pousser les 15 GPRs — même ordre que irq_common (r15 → rax).
    # r15 contient user RSP (pour le restaurer avant sysret).
    pushq %r15                       # user RSP (offset 112)
    pushq %r14
    pushq %r13
    pushq %r12
    pushq %r11                       # user RFLAGS (sauvé par syscall)
    pushq %r10
    pushq %r9
    pushq %r8
    pushq %rbp
    pushq %rdi                       # arg1
    pushq %rsi                       # arg2
    pushq %rdx                       # arg3
    pushq %rcx                       # user RIP (sauvé par syscall)
    pushq %rbx
    pushq %rax                       # syscall number / return value

    # Alignement de la pile sur 16 octets avant l'appel.
    # 15 pushes = 120 octets = 8 (mod 16) ; un dummy supplementaire
    # donne 128 octets = 0 (mod 16). Apres `call`, RSP est 8 (mod 16)
    # a l'entree de handle_syscall ; son prologue (push rbp + push rbx
    # + sub 0x58 = 104 = 8 mod 16) ramene alors RSP a 0 (mod 16), ce
    # que les instructions SSE (movdqa) attendent.
    pushq $0
    movq %rsp, %rdi                  # rdi = gpr_ptr (arg de handle_syscall)
    addq $8, %rdi                    # sauter le dummy pour pointer sur rax
    call handle_syscall
    addq $8, %rsp                     # retirer le dummy (call a déjà dépilé son retour)

    # Restore GPRs dans l'ordre inverse (rax → r15).
    # rcx = user RIP, r11 = user RFLAGS — utilisés par sysret/iretq.
    popq %rax                        # return value
    popq %rbx
    popq %rcx                        # user RIP
    popq %rdx
    popq %rsi
    popq %rdi
    popq %rbp
    popq %r8
    popq %r9
    popq %r10
    popq %r11                        # user RFLAGS
    popq %r12
    popq %r13
    popq %r14
    popq %r15                        # user RSP

    # Vérifier si un retour en anneau 0 est demandé.
    # SYSCALL_TEST_DONE (J3.2 — test done) et EXIT_REQUESTED (J3.3 —
    # sys_exit ELF) sont fixés par handle_syscall. Dans les deux cas,
    # RCX pointe vers une fonction ring-0 et R11 contient les RFLAGS.
    cmpb $0, SYSCALL_TEST_DONE(%rip)
    jne ring0_return
    cmpb $0, EXIT_REQUESTED(%rip)
    je sysret_return

    # Fall-through : SYSCALL_TEST_DONE = 0 mais EXIT_REQUESTED != 0.
    # (J3.3 — sys_exit a été appelé par le binaire ELF.)
ring0_return:
    # Consommer les drapeaux de sortie (J3.2 / J3.3) avant de sauter :
    # sans reset, le prochain syscall serait re-intercepte en R0.
    movb $0, SYSCALL_TEST_DONE(%rip)
    movb $0, EXIT_REQUESTED(%rip)
    # Retour en anneau 0 — jmp direct vers la fonction ring-0.
    # iretq non utilisable : QEMU TCG 8.2 charge CS depuis STAR[47:32]
    # (KERNEL_DS=0x10) au lieu de STAR[63:48] (KERNEL_CS=0x38), puis
    # iretq #GP. On repart sur la pile noyau (r15 est la RSP user) et
    # saute directement vers la fonction ring-0.
    leaq syscall_stack_top(%rip), %rsp
    jmp *%rcx

sysret_return:
    # Retour normal en anneau 3 via sysret (avec REX.W pour 64-bit).
    movq %r15, %rsp                  # restore user stack
    movq %r15, current_user_rsp(%rip) # memoire du rsp user pour les diagnostics
    movq syscall_user_r15(%rip), %r15 # restore le r15 utilisateur (callee-saved)
    sysretq

/* ============================================================
 * entry_ring3 — entre en anneau 3 depuis l'anneau 0 (J3.2 test)
 *
 * Construit un cadre iret pour passer de l'anneau 0 à l'anneau 3 :
 *   RDI = ring-3 entry point (user RIP)
 *   RSI = ring-3 stack top
 *
 * Stack layout (iret pops from low to high address) :
 *   [rsp]    = rip   (user entry)
 *   [rsp+8]  = cs    (USER_CS | RPL=3 = 0x33 — J7-B2, cf. tss.rs)
 *   [rsp+16] = rflags (IF=1 — IRQ actifs en anneau 3, J7-B2)
 *   [rsp+24] = rsp   (user stack top)
 *   [rsp+32] = ss    (USER_DS | RPL=3 = 0x2b)
 * ============================================================ */

.global entry_ring3
entry_ring3:
    # Préparer la transition R0→R3 : CS/SS sont poussés pour iretq,
    # mais les segments data (DS/ES/FS/GS) doivent aussi être valides
    # en R3, sinon le CPU peut lever un #GP (GDT/LDT, index 0).
    # J7-B2 : USER_DS = 0x28 (entrée [5]), USER_CS = 0x30 (entrée [6]).
    movq $0x28, %rax           # USER_DS (DPL=3)
    movq %rax, %ds
    movq %rax, %es
    movq %rax, %fs
    movq %rax, %gs

    pushq $0x2b                      # User SS (0x28 | RPL=3)   ← 1er push (pile la plus haute)
    pushq %rsi                        # User RSP (stack top)    ← 2e push
    pushq $0x202                      # User RFLAGS (IF=1)    ← 3e push
    pushq $0x33                       # User CS (0x30 | RPL=3) ← 4e push
    pushq %rdi                        # User RIP (entry point) ← 5e push (pile la plus basse, lu 1er par iretq)
    # Au retour en anneau 3, on fournit les registres de l'entry point
    # de l'espace utilisateur au format C numérique (Linux ABI) : celui
    # que glibc/les binaires statiques attendent pour leur _start —
    # rdi=argc, rsi=argv, rdx=envp, rcx=auxv. La pile est déjà alimentée
    # par build_stack (argc, argv[0..], envp[0..], auxv[0..]).
    movq (%rsi), %rdi                 # rdi = argc
    leaq 8(%rsi), %rsi                # rsi = argv[0]
    movq 16(%rsi), %rdx               # rdx = envp[0] (NULL)
    leaq 24(%rsi), %rcx               # rcx = &auxv[0]
    iretq


/* ============================================================
 * resume_ring3 — stub de reprise d'une tache userland (J4-C)
 *
 * Le scheduler saute ici (jmp) pour demarrer ou reprendre une tache
 * userland. RSP pointe sur un frame iretq prepare par
 * `register_user_task` / `save_user_context` :
 *
 *   [rsp]     = user RIP
 *   [rsp+8]   = 0x33 (USER_CS | RPL3 — J7-B2, cf. tss.rs)
 *   [rsp+16]  = 0x202 (RFLAGS, IF)
 *   [rsp+24]  = user RSP
 *   [rsp+32]  = 0x2b (USER_DS | RPL3)
 *
 * Contrairement a irq_common, il n'y a PAS de `add $16, %rsp` : le
 * frame est deja au bon format pour iretq. C'est ce chemin qui permet
 * de reprendre un userland depuis le scheduler (irq_common ne le peut
 * pas : il retirerait les 2 premiers mots du frame).
 * ============================================================ */

.global resume_ring3
resume_ring3:
    # Les segments data doivent etre valides en R3 (J7-B2 : 0x28).
    movq $0x28, %rax
    movq %rax, %ds
    movq %rax, %es
    movq %rax, %fs
    movq %rax, %gs

    # RAX = valeur de retour fork (0 pour l'enfant, PID pour le parent).
    # Elle est stockée dans le bloc GPR juste sous le frame iretq.
    movq -120(%rsp), %rax

    # RSP pointe sur le frame prepare : iretq tel quel.
    iretq

/* ============================================================
 * ring3_test_func — code utilisateur de test (J3.2)
 *
 * S'exécute en anneau 3. Appelle `syscall` pour écrire 'S'
 * sur le port serie, puis appelle le syscall 0x1FF (test done).
 *
 * Le message "S" est stocké dans .rodata, accessible depuis
 * l'anneau 3 via l'identity map (0..1 Gio) ou le higher-half.
 * ============================================================ */

.section .rodata
.align 1
ring3_test_msg:
    .byte 'S'

.section .text
.global ring3_test_func
ring3_test_func:
    # sys_write(1, &msg, 1) — ecrire 'S' sur le serie
    movq $1, %rax                     # sys_write
    movq $1, %rdi                     # fd = 1 (stdout/serial)
    leaq ring3_test_msg(%rip), %rsi   # buf = "S"
    movq $1, %rdx                     # count = 1
    syscall

    # sys_getpid() -- test de valeur de retour en anneau 3
    movq $39, %rax                    # sys_getpid
    syscall

    # syscall 0x1FF -- test done: le handler ecrit le marqueur
    # J3.2, modifie rcx (-> ring0_after_test) + r11 (-> RFLAGS),
    # puis syscall_entry utilise iretq au lieu de sysret
    # pour revenir en anneau 0.
    movq $0x1FF, %rax
    syscall

    # Ne devrait pas arriver -- le handler retourne en anneau 0
1:
    hlt
    jmp 1b
