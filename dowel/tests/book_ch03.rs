//! The examples in Chapter 3: `cargo test --test book_ch03`.
mod common;
use common::*;
use dowel::Object;
use dowel::Rela;
use dowel::x86_64::*;

#[test]
fn hello_relocations() {
    // @listing hello-relocations
    let hello = object("hello");
    let (i, text) = hello.section(".text.startup").unwrap();
    assert_eq!(
        text.relocs,
        [
            Rela { offset: 0x11, symbol: 3, kind: R_X86_64_PC32, addend: -4 },
            Rela { offset: 0x16, symbol: 5, kind: R_X86_64_PLT32, addend: -4 },
        ]
    );
    // lea 0(%rip), %rsi and call 0: the fields are zero until the link.
    let code = hello.data(i);
    assert_eq!(code[0xe..0x15], [0x48, 0x8d, 0x35, 0, 0, 0, 0]);
    assert_eq!(code[0x15..0x1a], [0xe8, 0, 0, 0, 0]);
    // @end
}

#[test]
fn absolute_relocations() {
    // @listing absolute
    let o = object("absolute.nopic");
    let (i, text) = o.section(".text.startup").unwrap();
    let kinds: Vec<u32> = text.relocs.iter().map(|r| r.kind).collect();
    assert_eq!(kinds, [R_X86_64_32, R_X86_64_PC32, R_X86_64_32S, R_X86_64_PLT32]);
    // mov $table, %edi: the field is the last four bytes of the instruction.
    assert_eq!(o.data(i)[0x6..0x7], [0xbf]);
    // mov table(,%rax,4), %ebx: a 32-bit displacement, sign-extended.
    assert_eq!(o.data(i)[0x12..0x15], [0x8b, 0x1c, 0x85]);

    let data = object("data.nopic");
    let (_, pointers) = data.section(".data").unwrap();
    assert!(pointers.relocs.iter().all(|r| r.kind == R_X86_64_64));
    assert_eq!(pointers.relocs.len(), 4);
    // @end
}

#[test]
fn got_relocations() {
    // @listing got
    // The relocation types in the one code section that has relocations.
    let kinds = |name: &str| -> Vec<u32> {
        let o = object(name);
        let mut code = o.sections.iter().filter(|s| s.name.starts_with(".text"));
        let text = code.find(|s| !s.relocs.is_empty()).unwrap();
        text.relocs.iter().map(|r| r.kind).collect()
    };
    // Clang -fPIE reads extern data through the GOT; GCC -fPIE does not.
    assert_eq!(kinds("extern_data.clang"), [R_X86_64_PLT32, R_X86_64_REX_GOTPCRELX]);
    assert_eq!(kinds("extern_data"), [R_X86_64_PLT32, R_X86_64_PC32]);
    // GCC -fPIC -fno-plt calls through the GOT too.
    assert_eq!(
        kinds("extern_data.noplt"),
        [R_X86_64_GOTPCRELX, R_X86_64_REX_GOTPCRELX]
    );
    // as -mrelax-relocations=no writes the original, unrelaxable type.
    assert_eq!(kinds("got_norelax"), [R_X86_64_GOTPCREL]);
    // @end
}

#[test]
fn an_addend_that_is_not_minus_four() {
    // @listing minus-five
    let o = object("undef_weak");
    let (i, text) = o.section(".text.startup").unwrap();
    let r = text.relocs[0];
    assert_eq!((r.kind, r.offset, r.addend), (R_X86_64_GOTPCREL, 3, -5));
    // cmpq $0x0, maybe@GOTPCREL(%rip): a one-byte immediate follows the field.
    assert_eq!(o.data(i)[..8], [0x48, 0x83, 0x3d, 0, 0, 0, 0, 0x00]);
    // @end
}

#[test]
fn a_relocation_with_a_bad_symbol() {
    // @listing bad-symbol
    let hello = object("hello");
    let (rela, _) = hello.section(".rela.text.startup").unwrap();
    let rela = &hello.sections[rela];
    let mut bytes = hello.bytes().to_vec();
    // The symbol index is the high half of r_info, 12 bytes into the entry.
    let at = rela.offset as usize + 12;
    bytes[at..at + 4].copy_from_slice(&99u32.to_le_bytes());
    assert_eq!(
        Object::parse("hello.o", bytes).unwrap_err().to_string(),
        "malformed input: hello.o: a relocation in .rela.text.startup names \
         symbol 99, and there are 6"
    );
    // @end
}

#[test]
fn every_relocation_table_matches_readelf() {
    // @listing every-relocation-table
    for name in all_objects() {
        let ours = object(&name).relocation_tables();
        let theirs = oracle(&format!("{name}.readelf"));
        assert!(squeeze(&theirs).contains(&squeeze(&ours)), "{name}.o:\n{ours}");
    }
    // @end
}
