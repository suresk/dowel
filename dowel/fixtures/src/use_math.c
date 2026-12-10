/* Chapter 13: calls into libmath.a: cube, which needs square, and the
   member with the long name. Exits with 3 * 3 * 3 + 3 = 30. */
int cube(int x);
int long_named(void);

int main(void) { return cube(3) + long_named(); }
