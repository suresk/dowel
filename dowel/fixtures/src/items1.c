/* Chapter 15: entries in the section "items", whose name is a C identifier,
   so the linker defines __start_items and __stop_items around it. main adds
   up the entries of both files: 1 + 2 + 10 + 20 = 33. */
__attribute__((section("items"), used)) static const int one = 1;
__attribute__((section("items"), used)) static const int two = 2;

extern const int __start_items[], __stop_items[];

int main(void) {
    int sum = 0;
    for (const int *p = __start_items; p < __stop_items; p++)
        sum += *p;
    return sum;
}
