/* Extern data and calls. Built with Clang -fPIE, every access to `counter`
   goes through the GOT; built with GCC -fPIC -fno-plt, so do the calls. */
extern int counter;
int bump(int by);

int main(void) {
    bump(5);
    return counter;
}
