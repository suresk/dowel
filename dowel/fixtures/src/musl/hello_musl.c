/* Chapter 17: a C program for musl's static library, compiled with
   musl-gcc. It prints "Hello, dowel! 42" with printf, from a string that
   strcpy copies into memory from malloc. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

int main(void) {
    char *name = malloc(16);
    if (name == NULL)
        return 1;
    strcpy(name, "dowel");
    printf("Hello, %s! %d\n", name, 6 * 7);
    free(name);
    return 0;
}
