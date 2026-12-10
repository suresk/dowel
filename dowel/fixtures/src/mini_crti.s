# Chapter 15: the start of the functions _init and _fini, as in musl's crti.o.
# Each is only a prologue: the .init and .fini sections of the objects that
# follow on the link line come next, and mini_crtn.o's epilogue ends them.
        .section .init,"ax",@progbits
        .globl  _init
        .type   _init, @function
_init:
        pushq   %rax                # align the stack to 16 bytes

        .section .fini,"ax",@progbits
        .globl  _fini
        .type   _fini, @function
_fini:
        pushq   %rax

        .section .note.GNU-stack,"",@progbits
