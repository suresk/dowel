# GOT-relative references that compilers rarely write, one of each kind.
        .text
        .globl  main
        .type   main, @function
main:
        movq    counter@GOTPCREL(%rip), %rax  # REX_GOTPCRELX: relaxable mov
        movl    (%rax), %ecx
        cmpq    counter@GOTPCREL(%rip), %rax  # REX_GOTPCRELX: cmp, keeps its GOT slot
        jne     1f
        addl    $1, %ecx
1:      pushq   %rcx
        call    *bump@GOTPCREL(%rip)          # GOTPCRELX: call through the GOT
        popq    %rcx
        addl    %ecx, %eax                     # eax = 11 + 11
        jmp     *finish@GOTPCREL(%rip)         # GOTPCRELX: tail call through the GOT
        .size   main, .-main

        .type   finish, @function
finish:
        subl    $2, %eax                       # return 20
        ret
        .size   finish, .-finish

        .globl  bump
        .type   bump, @function
bump:
        movl    $11, %eax
        ret
        .size   bump, .-bump

        .data
        .globl  counter
counter:
        .long   10
        .section .note.GNU-stack,"",@progbits
