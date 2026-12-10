/* Chapter 20: a constant table of pointers to data defined in this file,
   which GCC puts in .data.rel.ro.local. GNU ld's default script places it
   before the .data.rel.ro of relro_global.c, though relro_global.o comes first
   on the link line. Exits with 3 + 2 = 5. */
extern int *const globals[];
int one = 1, two = 2, three = 3;
int *const locals[] = {&one, &three};
volatile int which = 1;

int main(void) { return *locals[which] + *globals[which]; }
