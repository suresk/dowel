/* Chapter 13: a member of libmath.a that needs another member, square.o. */
int square(int x);

int cube(int x) { return square(x) * x; }
