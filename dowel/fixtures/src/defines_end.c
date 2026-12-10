/* Chapter 15: an input that defines _end, which GNU ld's default script also
   assigns (not PROVIDE). ld lets its assignment win and the program exits 5;
   dowel, as lld, keeps the input's definition, and it exits 11. */
int end = 5;
int _end = 6;

int main(void) { return end + _end; }
