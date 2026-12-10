# A GOT load with an addend other than -4: counter@GOTPCREL+4 reads 8 bytes
# from 4 bytes into counter's GOT entry, which is not counter's address, so
# the linker must not relax the mov into `mov $counter+4`. GNU ld leaves it,
# and the program exits with 0: the high half of the entry, and the zeros
# that follow it.
        .text
        .globl  main
        .type   main, @function
main:
        movq    counter@GOTPCREL+4(%rip), %rax
        ret
        .size   main, .-main

        .data
        .globl  counter
counter:
        .long   10
        .section .note.GNU-stack,"",@progbits
