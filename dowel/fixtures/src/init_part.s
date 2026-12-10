# Chapter 15: an object that adds code to _init, between mini_crti.o's
# prologue and mini_crtn.o's epilogue, as crtbegin.o does in a GCC toolchain:
# it writes "init\n".
        .section .init,"ax",@progbits
        movl    $1, %edi
        leaq    message(%rip), %rsi
        movl    $5, %edx
        call    sys_write

        .section .rodata
message:
        .ascii  "init\n"

        .section .note.GNU-stack,"",@progbits
