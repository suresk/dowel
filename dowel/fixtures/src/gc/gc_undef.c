/* Chapter 18: the only reference to missing is in unused, which
   --gc-sections collects; GNU ld then links the program, which exits 7. */
int missing(int);

int unused(int x) { return missing(x); }

int main(void) { return 7; }
