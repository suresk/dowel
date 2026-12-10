/* Chapter 15: refers to symbols the linker defines. __ehdr_start is the ELF
   header itself, so its second byte is 'E' (69), the exit status. */
extern char __executable_start[], etext[], _etext[], __etext[];
extern char edata[], _edata[], end[], _end[], __bss_start[];
extern const char __ehdr_start[];

char *addresses[] = {
    __executable_start, etext, _etext, __etext, edata, _edata, end, _end,
    __bss_start,
};
int zeroed;

int main(void) { return __ehdr_start[1]; }
