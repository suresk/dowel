/* Chapter 19: an undefined reference from data, outside any function, and
   one from code, in main. */
extern int missing;
int *pointer = &missing;

int main(void) { return *pointer + missing; }
