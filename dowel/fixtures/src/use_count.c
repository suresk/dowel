/* Chapter 13: compiled with -fcommon, so count is a common symbol here. The
   archive member that defines it is loaded, and the program exits with 5. */
int count;

int main(void) { return count; }
