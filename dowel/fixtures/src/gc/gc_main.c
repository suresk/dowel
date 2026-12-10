/* Chapter 18: a program with things --gc-sections can remove. Compiled with
   -ffunction-sections -fdata-sections, so each function and variable has a
   section of its own. main, what it uses, the constructor (.init_array is a
   root) and retained() (SHF_GNU_RETAIN) stay; the rest goes. Exits with
   (3 + 1) * 10 = 40 and prints "kept". */
void sys_write(int fd, const void *buf, unsigned long len);
int used_helper(int x);                     /* gc_lib.c */

static int counter = 3;                     /* .data.counter */
int unused_table[64] = {1};                 /* .data.unused_table */
const char spare[] = "spare\n";             /* .rodata.spare */

int unused_function(int x) {                /* .text.unused_function */
    return unused_table[x] + spare[x];
}

__attribute__((retain)) int retained(void) {    /* a root */
    return 7;
}

__attribute__((constructor)) static void setup(void) {
    counter += 1;
}

int main(void) {
    sys_write(1, "kept\n", 5);
    return used_helper(counter);
}
