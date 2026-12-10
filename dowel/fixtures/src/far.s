# A 32-bit reference to `far`, which far_def.s defines as an absolute symbol
# above 4 GiB. No linker can resolve it: the value does not fit in the field.
        .text
        .globl  main
main:
        movl    $far, %eax
        ret
        .section .note.GNU-stack,"",@progbits
