/* Chapter 13: libweak.a's second member: g, which needs f. */
int f(void);
int g(void) { return f() + 2; }
