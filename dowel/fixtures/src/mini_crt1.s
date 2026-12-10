# Chapter 15: a small C runtime's startup object, in the shape of musl's
# crt1.o and __libc_start_main. `_start` calls `_init` (built from the .init
# sections of mini_crti.o, the objects and mini_crtn.o), the functions in
# .preinit_array and .init_array, then `main`, then the functions in
# .fini_array, last first, then `_fini`, and exits with main's return value.
# The array bounds are symbols the linker defines. sys_write and sys_exit are
# as in start.s.
        .text
        .globl  _start
        .type   _start, @function
_start:
        xorl    %ebp, %ebp          # mark the outermost frame
        call    _init
        leaq    __preinit_array_start(%rip), %rbx
        leaq    __preinit_array_end(%rip), %r12
        call    run_forward
        leaq    __init_array_start(%rip), %rbx
        leaq    __init_array_end(%rip), %r12
        call    run_forward
        call    main
        movl    %eax, %r13d         # main's return value, for exit
        leaq    __fini_array_start(%rip), %r12
        leaq    __fini_array_end(%rip), %rbx
1:      cmpq    %r12, %rbx          # the destructors, last first
        je      2f
        subq    $8, %rbx
        call    *(%rbx)
        jmp     1b
2:      call    _fini
        movl    %r13d, %edi
        movl    $60, %eax           # exit
        syscall
        .size   _start, .-_start

        .type   run_forward, @function
run_forward:                        # calls each pointer from %rbx to %r12
        subq    $8, %rsp            # keep the stack 16-byte aligned
1:      cmpq    %r12, %rbx
        je      2f
        call    *(%rbx)
        addq    $8, %rbx
        jmp     1b
2:      addq    $8, %rsp
        ret
        .size   run_forward, .-run_forward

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
