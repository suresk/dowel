/* Chapter 23: calls through the PLT to musl's libc.so, several functions,
   one of them (printf) also by address, which makes its PLT entry its
   address in the executable. Prints three lines and exits with 3. */
#include <stdio.h>
#include <string.h>
#include <stdlib.h>

int (*volatile print)(const char *, ...) = printf;

int main(void) {
    puts("one");
    print("%s\n", "two");
    printf("%zu\n", strlen("three"));
    return abs(-3);
}
