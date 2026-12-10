//! The numbers of the ELF format that dowel uses, named as in `<elf.h>`, so
//! that each can be looked up in the specification (the System V ABI's
//! "Object Files" chapter) and in the x86-64 psABI.

// @listing ident
// @unprinted <elf.h> constants: the reader copies elf.rs (Chapter 1)
/// The first four bytes of every ELF file.
pub const ELFMAG: [u8; 4] = [0x7f, b'E', b'L', b'F'];
/// `e_ident[EI_CLASS]`: 64-bit objects.
pub const ELFCLASS64: u8 = 2;
/// `e_ident[EI_DATA]`: little-endian (two's complement, least significant
/// byte first).
pub const ELFDATA2LSB: u8 = 1;
/// `e_ident[EI_VERSION]` and `e_version`: the only version there is.
pub const EV_CURRENT: u8 = 1;
/// `e_machine` for x86-64.
pub const EM_X86_64: u16 = 62;

/// `e_type`: a relocatable object, the output of `cc -c`.
pub const ET_REL: u16 = 1;
/// `e_type`: an executable at a fixed address.
pub const ET_EXEC: u16 = 2;
/// `e_type`: a shared object, or a position-independent executable.
pub const ET_DYN: u16 = 3;

/// The sizes of the ELF header, a program header, a section header, a
/// symbol and a relocation with addend, in a 64-bit file.
pub const EHDR_SIZE: u64 = 64;
pub const PHDR_SIZE: u64 = 56;
pub const SHDR_SIZE: u64 = 64;
pub const SYM_SIZE: u64 = 24;
pub const RELA_SIZE: u64 = 24;
// @end

// @listing sht
// @unprinted <elf.h> constants: the reader copies elf.rs (Chapter 1)
pub const SHT_NULL: u32 = 0;
pub const SHT_PROGBITS: u32 = 1;
pub const SHT_SYMTAB: u32 = 2;
pub const SHT_STRTAB: u32 = 3;
pub const SHT_RELA: u32 = 4;
pub const SHT_HASH: u32 = 5;
pub const SHT_DYNAMIC: u32 = 6;
pub const SHT_NOTE: u32 = 7;
pub const SHT_NOBITS: u32 = 8;
pub const SHT_REL: u32 = 9;
pub const SHT_DYNSYM: u32 = 11;
pub const SHT_INIT_ARRAY: u32 = 14;
pub const SHT_FINI_ARRAY: u32 = 15;
pub const SHT_PREINIT_ARRAY: u32 = 16;
pub const SHT_GROUP: u32 = 17;
pub const SHT_SYMTAB_SHNDX: u32 = 18;
/// Clang's type for `.eh_frame` on x86-64; GCC's is `SHT_PROGBITS`.
pub const SHT_X86_64_UNWIND: u32 = 0x7000_0001;

pub const SHF_WRITE: u64 = 0x1;
pub const SHF_ALLOC: u64 = 0x2;
pub const SHF_EXECINSTR: u64 = 0x4;
pub const SHF_MERGE: u64 = 0x10;
pub const SHF_STRINGS: u64 = 0x20;
pub const SHF_INFO_LINK: u64 = 0x40;
pub const SHF_LINK_ORDER: u64 = 0x80;
pub const SHF_GROUP: u64 = 0x200;
pub const SHF_TLS: u64 = 0x400;
/// Keep the section even if nothing refers to it (`--gc-sections`).
pub const SHF_GNU_RETAIN: u64 = 0x20_0000;
pub const SHF_EXCLUDE: u64 = 0x8000_0000;

/// `st_shndx` of an undefined symbol (and section index 0, which is empty).
pub const SHN_UNDEF: u32 = 0;
/// The first reserved section index; real ones are below it.
pub const SHN_LORESERVE: u32 = 0xff00;
/// `st_shndx` of an absolute symbol, whose value is a number, not an address.
pub const SHN_ABS: u32 = 0xfff1;
/// `st_shndx` of a COMMON symbol, which the linker allocates.
pub const SHN_COMMON: u32 = 0xfff2;
/// The index didn't fit in 16 bits; the real one is stored elsewhere.
pub const SHN_XINDEX: u32 = 0xffff;
// @end

// @listing stb
// @unprinted <elf.h> constants: the reader copies elf.rs (Chapter 1)
pub const STB_LOCAL: u8 = 0;
pub const STB_GLOBAL: u8 = 1;
pub const STB_WEAK: u8 = 2;

pub const STT_NOTYPE: u8 = 0;
pub const STT_OBJECT: u8 = 1;
pub const STT_FUNC: u8 = 2;
pub const STT_SECTION: u8 = 3;
pub const STT_FILE: u8 = 4;
pub const STT_COMMON: u8 = 5;
pub const STT_TLS: u8 = 6;

pub const STV_DEFAULT: u8 = 0;
pub const STV_INTERNAL: u8 = 1;
pub const STV_HIDDEN: u8 = 2;
pub const STV_PROTECTED: u8 = 3;
// @end

// @listing pt
// @unprinted <elf.h> constants: the reader copies elf.rs (Chapter 1)
pub const PT_NULL: u32 = 0;
pub const PT_LOAD: u32 = 1;
pub const PT_DYNAMIC: u32 = 2;
pub const PT_INTERP: u32 = 3;
pub const PT_NOTE: u32 = 4;
pub const PT_PHDR: u32 = 6;
pub const PT_TLS: u32 = 7;
pub const PT_GNU_EH_FRAME: u32 = 0x6474_e550;
pub const PT_GNU_STACK: u32 = 0x6474_e551;
pub const PT_GNU_RELRO: u32 = 0x6474_e552;
pub const PT_GNU_PROPERTY: u32 = 0x6474_e553;

pub const PF_X: u32 = 0x1;
pub const PF_W: u32 = 0x2;
pub const PF_R: u32 = 0x4;
// @end
