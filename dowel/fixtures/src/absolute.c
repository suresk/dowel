/* Compiled with -fno-pic, the addresses of `table` become immediates and
   displacements inside instructions: R_X86_64_32 and R_X86_64_32S. */
extern int table[4];
int sum(const int *p, int n);
volatile int which = 2;

int main(void) {
    int i = which;
    return table[i] + sum(table, 4);
}
