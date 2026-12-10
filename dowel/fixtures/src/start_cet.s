# start.s with a GNU property note that claims IBT and SHSTK, as GCC's
# -fcf-protection writes it (Chapter 12): a startup object for programs built
# that way. The note is only a claim; nothing here enforces it.
        .text
        .globl  _start
        .type   _start, @function
_start:
        xorl    %ebp, %ebp          # mark the outermost frame
        call    main
        movl    %eax, %edi          # main's return value is the exit status
        movl    $60, %eax           # exit
        syscall
        .size   _start, .-_start

        .globl  sys_write
        .type   sys_write, @function
sys_write:                          # sys_write(fd, buf, len)
        movl    $1, %eax            # write
        syscall
        ret
        .size   sys_write, .-sys_write

        .globl  sys_exit
        .type   sys_exit, @function
sys_exit:                           # sys_exit(status)
        movl    $60, %eax           # exit
        syscall
        .size   sys_exit, .-sys_exit

        .section .note.GNU-stack,"",@progbits

        .section .note.gnu.property,"a"
        .align  8
        .long   1f - 0f             # n_namesz
        .long   4f - 1f             # n_descsz
        .long   5                   # n_type: NT_GNU_PROPERTY_TYPE_0
0:      .string "GNU"
1:      .align  8
        .long   0xc0000002          # GNU_PROPERTY_X86_FEATURE_1_AND
        .long   3f - 2f             # pr_datasz
2:      .long   0x3                 # IBT | SHSTK
3:      .align  8
4:
