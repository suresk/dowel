# Chapter 12: hand-written assembly with no .note.GNU-stack section, which
# GNU ld takes to mean that the code needs an executable stack.
        .text
        .globl  main
        .type   main, @function
main:
        movl    $7, %eax
        ret
        .size   main, .-main
