# Chapter 16: a startup object for programs with thread-local variables.
# Before main runs, it does what a C library does for the main thread: it
# finds the PT_TLS program header (through __ehdr_start, the ELF header the
# linker maps), copies the initial image to a block that ends at the thread
# pointer, leaving the rest zero, stores the thread pointer at %fs:0 (the
# x86-64 ABI's TCB self-pointer), and sets %fs with arch_prctl. sys_write and
# sys_exit are as in start.s.
        .text
        .globl  _start
        .type   _start, @function
_start:
        xorl    %ebp, %ebp          # mark the outermost frame
        leaq    __ehdr_start(%rip), %rsi
        movq    0x20(%rsi), %rbx    # e_phoff
        addq    %rsi, %rbx          # the first program header
        movzwl  0x38(%rsi), %ecx    # e_phnum
1:      testl   %ecx, %ecx
        jz      3f                  # no PT_TLS: nothing to copy
        cmpl    $7, (%rbx)          # p_type == PT_TLS
        je      2f
        addq    $56, %rbx
        decl    %ecx
        jmp     1b
2:      movq    0x28(%rbx), %rax    # p_memsz, rounded up to p_align:
        movq    0x30(%rbx), %rdx    # the block's size
        leaq    -1(%rax,%rdx), %rax
        negq    %rdx
        andq    %rdx, %rax
        leaq    tcb(%rip), %rdi
        subq    %rax, %rdi          # the block starts that far below
        movq    0x10(%rbx), %rsi    # p_vaddr: the initial image
        movq    0x20(%rbx), %rcx    # p_filesz
        rep movsb                   # .tdata; .tbss stays zero
3:      leaq    tcb(%rip), %rsi
        movq    %rsi, (%rsi)        # %fs:0 holds the thread pointer
        movl    $0x1002, %edi       # ARCH_SET_FS
        movl    $158, %eax          # arch_prctl
        syscall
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

        .bss
        .balign 64
        .zero   4096                # room for the TLS block, below the TCB
tcb:    .zero   64                  # the thread control block

        .section .note.GNU-stack,"",@progbits
