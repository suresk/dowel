# Chapter 15: the end of _init and _fini (see mini_crti.s).
        .section .init,"ax",@progbits
        popq    %rax
        ret

        .section .fini,"ax",@progbits
        popq    %rax
        ret

        .section .note.GNU-stack,"",@progbits
