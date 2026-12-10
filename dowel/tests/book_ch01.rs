//! The examples in Chapter 1: `cargo test --test book_ch01`.
mod common;
use common::*;
use dowel::elf::*;
use dowel::{Object, Reader};

#[test]
fn hello_header() {
    // @listing hello-header
    let bytes = std::fs::read(fixture("obj/hello.o")).unwrap();
    assert_eq!(bytes.len(), 1488);
    assert_eq!(bytes[..8], [0x7f, b'E', b'L', b'F', 2, 1, 1, 0]);

    let hello = Object::parse("hello.o", bytes).unwrap();
    assert_eq!(hello.header.kind, ET_REL);
    assert_eq!(hello.header.entry, 0);
    assert_eq!(hello.header.phnum, 0);
    assert_eq!(hello.header.shoff, 592);
    assert_eq!((hello.header.shnum, hello.header.shstrndx), (14, 13));
    // @end
}

#[test]
fn reads_are_checked() {
    // @listing reader-test
    let mut r = Reader::new(&[0x7f, 0x45, 0x4c, 0x46, 0x02, 0x01]);
    assert_eq!(r.u32().unwrap(), 0x464c_457f);
    assert_eq!(r.u8().unwrap(), 2);
    let Err(e) = r.u16() else { panic!("read past the end") };
    assert_eq!(
        e.to_string(),
        "malformed input: truncated: 2 bytes needed at offset 5, 1 left"
    );
    assert_eq!(r.offset(), 5);
    // @end
}

#[test]
fn files_that_are_not_ours() {
    // @listing not-ours
    let error = |bytes: &[u8]| Object::parse("x.o", bytes.to_vec()).unwrap_err();
    assert_eq!(
        error(b"!<arch>\nhello.o/").to_string(),
        "malformed input: x.o: not an ELF file: it starts with [21, 3c, 61, 72]"
    );
    let mut i386 = [0u8; 64];
    i386[..7].copy_from_slice(&[0x7f, b'E', b'L', b'F', 1, 1, 1]);
    assert_eq!(
        error(&i386).to_string(),
        "unsupported: x.o: dowel reads 64-bit little-endian ELF files, and \
         this one has class 1 and data encoding 1"
    );
    assert_eq!(
        error(&[0x7f, b'E', b'L', b'F', 2, 1, 1, 0]).to_string(),
        "malformed input: x.o: truncated: 16 bytes needed at offset 0, 8 left"
    );
    // @end
}

#[test]
fn hello_sections() {
    // @listing hello-sections
    // @unprinted Chapter 1 shows the same facts as readelf output
    let hello = object("hello");
    let names: Vec<&str> = hello.sections.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "",
            ".text",
            ".data",
            ".bss",
            ".rodata.str1.1",
            ".text.startup",
            ".rela.text.startup",
            ".comment",
            ".note.GNU-stack",
            ".eh_frame",
            ".rela.eh_frame",
            ".symtab",
            ".strtab",
            ".shstrtab",
        ]
    );
    let (i, text) = hello.section(".text.startup").unwrap();
    assert_eq!((i, text.kind, text.size, text.align), (5, SHT_PROGBITS, 33, 16));
    assert_eq!(text.flags, SHF_ALLOC | SHF_EXECINSTR);
    assert_eq!(hello.section(".text").unwrap().1.size, 0);
    // @end
}

#[test]
fn section_contents() {
    // @listing section-contents
    let hello = object("hello");
    let (i, strings) = hello.section(".rodata.str1.1").unwrap();
    assert_eq!(hello.data(i), b"Hello from dowel\n\0");
    assert_eq!(strings.flags, SHF_ALLOC | SHF_MERGE | SHF_STRINGS);
    assert_eq!(strings.entsize, 1);

    let (i, text) = hello.section(".text.startup").unwrap();
    assert_eq!(text.offset, 0x60);
    assert_eq!(hello.data(i)[..4], [0x48, 0x83, 0xec, 0x08]); // sub $8, %rsp

    let (i, bss) = hello.section(".bss").unwrap();
    assert_eq!((bss.kind, bss.flags), (SHT_NOBITS, SHF_ALLOC | SHF_WRITE));
    assert!(hello.data(i).is_empty());
    // @end
}

#[test]
fn a_section_past_the_end() {
    // @listing past-the-end
    let mut bytes = std::fs::read(fixture("obj/hello.o")).unwrap();
    // sh_offset of section 5 is 24 bytes into its header, at shoff + 5 * 64.
    let at = 592 + 5 * 64 + 24;
    bytes[at..at + 8].copy_from_slice(&0x10000u64.to_le_bytes());
    assert_eq!(
        Object::parse("hello.o", bytes).unwrap_err().to_string(),
        "malformed input: hello.o: section 5 has 33 bytes at offset 0x10000, \
         past the end of the file (0x5d0 bytes)"
    );
    // @end

    // e_shoff, at offset 40 of the ELF header, so close to 2^64 that adding a
    // header's offset to it would overflow.
    let mut bytes = std::fs::read(fixture("obj/hello.o")).unwrap();
    bytes[40..48].copy_from_slice(&(u64::MAX - 8).to_le_bytes());
    assert_eq!(
        Object::parse("hello.o", bytes).unwrap_err().to_string(),
        "malformed input: hello.o: section header 0 is past the end of the file"
    );
}

#[test]
fn clang_sections() {
    // @listing clang-sections
    let hello = object("hello.clang");
    let (_, unwind) = hello.section(".eh_frame").unwrap();
    assert_eq!(unwind.kind, SHT_X86_64_UNWIND);
    let (_, addrsig) = hello.section(".llvm_addrsig").unwrap();
    assert_eq!(addrsig.kind, 0x6fff_4c03); // SHT_LLVM_ADDRSIG
    assert_eq!(addrsig.flags, SHF_EXCLUDE);
    assert_eq!(hello.header.shstrndx, 1); // .strtab holds the section names too
    // @end
}

#[test]
fn every_section_table_matches_readelf() {
    // @listing every-section-table
    for name in all_objects() {
        let ours = object(&name).section_table();
        let theirs = oracle(&format!("{name}.readelf"));
        assert!(squeeze(&theirs).contains(&squeeze(&ours)), "{name}.o:\n{ours}");
    }
    // @end
}
