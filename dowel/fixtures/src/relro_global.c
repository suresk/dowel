/* Chapter 20: a constant table of pointers to data defined in another file,
   which GCC puts in .data.rel.ro (Lua's linit.c has one, of functions); see
   relro_local.c. */
extern int one, two;
int *const globals[] = {&one, &two};
