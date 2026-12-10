/* Pointers stored in data: each needs the absolute address of its target. */
int a = 5, b = 6;
int *pointers[2] = {&a, &b};
static int twice(int x) { return 2 * x; }
static int thrice(int x) { return 3 * x; }
int (*ops[2])(int) = {twice, thrice};
static char buffer[8192];             /* .bss: no bytes in the file */

int main(void) {
    buffer[8191] = 1;
    return ops[0](*pointers[0]) + ops[1](*pointers[1]) + buffer[8191];
}
