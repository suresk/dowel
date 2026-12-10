# The startup object every test program links with until Part IV brings in a C
# library: `_start` calls `main` and exits with its return value, and two thin
# system-call wrappers stand in for `write` and `exit`.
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
