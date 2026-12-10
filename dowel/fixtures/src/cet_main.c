/* Chapter 12: compiled with -fcf-protection, which marks the object with a
   GNU property note: it supports IBT and SHSTK. */
int helper(int x);

int main(void) { return helper(20) + 1; }
