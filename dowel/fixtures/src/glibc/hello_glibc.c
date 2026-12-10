/* Chapter 25: a program linked against glibc's libc.so, as gcc links it
   (a PIE), with glibc's startup files. It calls printf, fflush and puts
   through the PLT, reads stdout from the executable's copy of it
   (R_X86_64_COPY), and exits with 5. */
#include <stdio.h>

int main(void) {
    printf("hello, %s\n", "glibc");
    fflush(stdout);
    puts("bye");
    return 5;
}
