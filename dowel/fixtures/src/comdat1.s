# Chapter 12: `shared` is in a COMDAT group, as a C++ inline function or a
# template instance would be. comdat2.s has a group with the same signature;
# the linker keeps the first and drops the other, whole.
        .text
        .globl  main
        .type   main, @function
main:
        jmp     shared
        .size   main, .-main

        .section .text.shared,"axG",@progbits,shared,comdat
        .globl  shared
        .type   shared, @function
shared:
        movl    $1, %eax
        ret
        .size   shared, .-shared

        .section .note.GNU-stack,"",@progbits
