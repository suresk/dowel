/* The bounds of .rela.iplt, which a static glibc program walks to apply its
   IRELATIVE relocations. With none, GNU ld still defines them, at the end of
   the headers. Exits with 0. */
extern char __rela_iplt_start[], __rela_iplt_end[];

int main(void) {
    return __rela_iplt_end - __rela_iplt_start;
}
