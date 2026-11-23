.global _start
.section .rodata
path:
    .asciz "/"
ok_msg:
    .asciz "/ ls ok\n"

.section .bss
.lcomm buf, 8192

.section .text
_start:
    /* openat(AT_FDCWD, "/", O_RDONLY) */
    mov $257, %rax
    movq $-100, %rdi
    lea path(%rip), %rsi
    xor %rdx, %rdx
    xor %r10, %r10
    syscall
    test %eax, %eax
    js fail
    mov %rax, %r12                 /* root fd */

    /* getdents64(root, buf, 4096) */
    mov $217, %rax
    mov %r12, %rdi
    lea buf(%rip), %r8
    mov $4096, %edx
    syscall
    test %eax, %eax
    js fail
    mov %rax, %r10                 /* bytes read */

.println:
    cmp %r10, %rcx
    jge .print_ok
    movw 16(%r8,%rcx), %r11w       /* reclen */
    movb 18(%r8,%rcx), %r13b       /* type */
    cmpb $'.', 19(%r8,%rcx)
    je .skip
    cmpb $'.', 20(%r8,%rcx)
    je .skip
    mov %r11, %rdx                 /* reclen - 19 */
    sub $19, %rdx
    lea 19(%r8,%rcx), %rsi
.putc:
    test %rdx, %rdx
    jz .putstr_done
    movzbl (%rsi), %eax
    mov $1, %edx
    mov $1, %edi
    mov $1, %eax
    syscall
    inc %rsi
    dec %rdx
    jmp .putc
.putstr_done:
    mov $10, %edx
    xor %edi, %edi
    mov $1, %eax
    syscall
.skip:
    add %r11, %rcx
    jmp .println
.print_ok:
    lea ok_msg(%rip), %rsi
    mov $9, %edx
    xor %edi, %edi
    mov $1, %eax
    syscall
.exit0:
    mov $60, %eax
    xor %edi, %edi
    syscall
fail:
    mov $60, %eax
    mov $1, %edi
    syscall
