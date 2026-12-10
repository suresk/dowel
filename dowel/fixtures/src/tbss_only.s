# Chapter 16: a program whose only thread-local section is .tbss, so the
# writable segment has nothing in the file. It sets x to 6, reads it back
# and exits with x + 1, 7.
        .section .tbss,"awT",@nobits
        .globl  x
        .align  4
x:      .zero   4

        .text
        .globl  main
main:   movq    x@gottpoff(%rip), %rax
        movl    $6, %fs:(%rax)
        movl    %fs:(%rax), %eax
        incl    %eax
        ret
        .section .note.GNU-stack,"",@progbits
