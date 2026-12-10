//! The examples in Chapter 11: `cargo test --test book_ch11`.
mod common;
use common::*;
use dowel::elf::*;
use dowel::{Link, Object, Options, link};

// @listing ours
/// The bytes of section `name` in dowel's executable for `program`.
fn ours(program: &str, name: &str) -> Option<Vec<u8>> {
    let exe = link(&common::program(program), Options::default()).unwrap();
    let exe = Object::parse(program, exe).unwrap();
    exe.section(name).map(|(i, _)| exe.data(i).to_vec())
}
// @end

#[test]
fn the_mergeable_inputs() {
    // @listing inputs
    // @unprinted Chapter 11 gives these sizes as a readelf table
    // merge1.o's strings: "Hello, world\n" at 0 and "world\n" at 0xe.
    let merge1 = object("merge1");
    let (i, s) = merge1.section(".rodata.str1.1").unwrap();
    assert_eq!(
        (s.flags, s.entsize, s.size),
        (SHF_ALLOC | SHF_MERGE | SHF_STRINGS, 1, 0x15)
    );
    assert_eq!(merge1.data(i), b"Hello, world\n\0world\n\0");
    // A long string goes to .rodata.str1.8, aligned to 8, and the double
    // 2.5 to .rodata.cst8, a section of 8-byte constants.
    let (_, s) = merge1.section(".rodata.str1.8").unwrap();
    assert_eq!((s.align, s.size), (8, 0x35));
    let (i, s) = merge1.section(".rodata.cst8").unwrap();
    assert_eq!((s.flags, s.entsize), (SHF_ALLOC | SHF_MERGE, 8));
    assert_eq!(merge1.data(i), 2.5f64.to_le_bytes());
    // merge2.o has the same three, less "world\n".
    let merge2 = object("merge2");
    let sizes: Vec<u64> = [".rodata.str1.1", ".rodata.str1.8", ".rodata.cst8"]
        .iter()
        .map(|n| merge2.section(n).unwrap().1.size)
        .collect();
    assert_eq!(sizes, [0xe, 0x35, 8]);
    // @end
}

#[test]
fn merged_as_ld_merges() {
    // @listing rodata
    // 0x15 + 0xe + 0x35 + 0x35 + 8 + 8 = 0x9d bytes in, 0x50 out.
    let rodata = ours("merge", ".rodata").unwrap();
    assert_eq!(rodata.len(), 0x50);
    assert_eq!(Some(rodata.clone()), ld_contents("merge", ".rodata"));
    assert_eq!(&rodata[..14], b"Hello, world\n\0");
    // Each string and the constant once.
    let count =
        |needle: &[u8]| rodata.windows(needle.len()).filter(|w| w == &needle).count();
    assert_eq!(count(b"Hello, world\n"), 1);
    assert_eq!(count(b"A string long enough"), 1);
    assert_eq!(count(&2.5f64.to_le_bytes()), 1);
    // @end
}

#[test]
fn where_the_strings_went() {
    // @listing place-of
    let objects = program("merge"); // start.o merge1.o merge2.o
    let link_ = Link::new(&objects, Options::default()).unwrap();
    let merged = &link_.layout.merged;
    let (str1, _) = objects[1].section(".rodata.str1.1").unwrap();
    // "world\n", at 0xe in merge1.o, is now the tail of "Hello, world\n".
    assert_eq!(merged.place_of(1, str1, 0xe), Some(((1, str1), 7)));
    // merge2.o's "Hello, world\n" is merge1.o's, and its section is empty.
    let (str2, _) = objects[2].section(".rodata.str1.1").unwrap();
    assert_eq!(merged.place_of(2, str2, 0), Some(((1, str1), 0)));
    assert!(!merged.section(2, str2).unwrap().kept);
    assert_eq!(merged.section(1, str1).unwrap().contents, b"Hello, world\n\0");
    // @end
}

#[test]
fn relocations_into_merged_sections() {
    // @listing relocations
    // GCC refers to its strings by local labels, .LC1 and .LC2; Clang by
    // the section symbol and an addend: .rodata.str1.1 + 0xe.
    let clang = object("merge1.clang.nopic");
    let (_, text) = clang.section(".text").unwrap();
    let r = text.relocs.iter().find(|r| r.addend == 0xe).unwrap();
    assert_eq!(clang.symbols[r.symbol as usize].kind, STT_SECTION);
    for name in ["merge", "merge_clang"] {
        for section in [".text", ".rodata", ".data"] {
            assert_eq!(
                ours(name, section),
                ld_contents(name, section),
                "{name} {section}"
            );
        }
        let exe = link(&program(name), Options::default()).unwrap();
        if let Some(run) = run(name, &exe) {
            assert_eq!(run.status, 21);
            assert_eq!(run.stdout, oracle(&format!("{name}.ld.stdout")).as_bytes());
        }
    }
    // @end
}

#[test]
fn the_comment_section() {
    // @listing comment
    // Every object GCC made says so, with a leading empty string. ld keeps
    // one copy of the banner, and dowel now writes .comment as ld does.
    let (i, _) = object("hello").section(".comment").unwrap();
    assert_eq!(
        object("hello").data(i),
        b"\0GCC: (Debian 12.2.0-14+deb12u1) 12.2.0\0"
    );
    assert_eq!(
        ours("hello", ".comment").unwrap(),
        b"GCC: (Debian 12.2.0-14+deb12u1) 12.2.0\0"
    );
    assert_eq!(
        ours("merge_clang", ".comment").unwrap(),
        b"Debian clang version 14.0.6\0"
    );
    for name in programs() {
        if link(&program(&name), Options::default()).is_ok() {
            assert_eq!(
                ours(&name, ".comment"),
                ld_contents(&name, ".comment"),
                "{name}"
            );
        }
    }
    // @end
}

#[test]
fn section_headers_as_lds() {
    // @listing headers
    // @unprinted Chapter 11 states the result in prose
    // With .comment, dowel's section names are ld's, in ld's order, and so
    // is the name table.
    for name in ["hello", "merge", "main_lib"] {
        assert_eq!(ours(name, ".shstrtab"), ld_contents(name, ".shstrtab"), "{name}");
    }
    let exe = link(&program("hello"), Options::default()).unwrap();
    let exe = Object::parse("hello", exe).unwrap();
    let names: Vec<&str> = exe.sections.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "",
            ".text",
            ".rodata",
            ".eh_frame",
            ".comment",
            ".symtab",
            ".strtab",
            ".shstrtab"
        ]
    );
    // @end
}
