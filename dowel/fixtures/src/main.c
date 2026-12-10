/* Calls into lib.c: a function, a global variable it defines, and an array. */
extern int counter;
extern int table[4];
int bump(int by);

int main(void) {
    bump(3);
    bump(4);
    return counter + table[2];
}
