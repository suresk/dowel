# The same load as got.s, assembled with -mrelax-relocations=no so that it
# carries the original R_X86_64_GOTPCREL, which a linker must not rewrite.
        .text
        .globl  main
        .type   main, @function
main:
        movq    counter@GOTPCREL(%rip), %rax
        movl    (%rax), %eax
        ret
        .size   main, .-main
        .data
counter:
        .long   33
        .section .note.GNU-stack,"",@progbits
