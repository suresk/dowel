# Chapter 12: the second copy of the group `shared` (see comdat1.s). It
# returns 2, so the exit status says which copy the linker kept.
        .section .text.shared,"axG",@progbits,shared,comdat
        .globl  shared
        .type   shared, @function
shared:
        movl    $2, %eax
        ret
        .size   shared, .-shared

        .section .data.shared,"awG",@progbits,shared,comdat
        .globl  shared_data
shared_data:
        .long   2

        .section .note.GNU-stack,"",@progbits
