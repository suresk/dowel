# An absolute symbol: its value is a number, not an address in any section.
        .globl  far
        .set    far, 0x100000000
        .section .note.GNU-stack,"",@progbits
