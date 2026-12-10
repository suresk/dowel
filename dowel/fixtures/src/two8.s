# A program with no .eh_frame, so GNU ld lays its data segment out without
# RELRO: .data, aligned to 8, follows a 2-byte .rodata. The segment starts at
# .data's address, 0x403008, not at the 0x403002 where ld's DATA_SEGMENT_ALIGN
# left the location counter.
        .text
        .globl  main
        .type   main, @function
main:
        xorl    %eax, %eax
        ret
        .size   main, .-main

        .section .rodata,"a"
        .byte   1, 2

        .data
        .p2align 3
        .quad   5

        .section .note.GNU-stack,"",@progbits
