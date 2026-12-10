/* Chapter 19: twice, defined here and in dupf2.c, so that GNU ld reports a
   multiple definition inside a function. */
int twice(int x) { return 2 * x; }

int main(void) { return twice(21); }
