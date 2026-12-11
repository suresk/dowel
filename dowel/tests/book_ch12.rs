//! The examples in Chapter 12: `cargo test --test book_ch12`.
mod common;
use common::*;
use dowel::{
    Link, Object, build_id, discarded_sections, executable_stack, link,
    program_headers, properties_of, sha1,
};

/// dowel's executable for `name`, linked with the options on its line in
/// `programs.txt`.
fn exe(name: &str) -> Object {
    Object::parse(name, link(&program(name), options(name)).unwrap()).unwrap()
}

/// The program headers of GNU ld's executable for `name`, as `readelf`
/// prints them, squeezed, one line per header.
fn ld_segments(name: &str) -> Vec<String> {
    let text = squeeze(&oracle(&format!("{name}.ld.readelf")));
    let table = text.split("Program Headers:\n").nth(1).unwrap();
    let rows = table.lines().skip(1).take_while(|l| !l.starts_with("Section to"));
    rows.map(String::from).collect()
}

/// The same for dowel's.
fn our_segments(name: &str) -> Vec<String> {
    let text = squeeze(&program_headers(&exe(name).segments));
    text.lines().skip(2).map(String::from).collect()
}

/// The bytes of section `name` of `exe`.
fn contents(exe: &Object, name: &str) -> Option<Vec<u8>> {
    exe.section(name).map(|(i, _)| exe.data(i).to_vec())
}

#[test]
fn the_property_note() {
    // @listing property
    // @unprinted Chapter 12 quotes its numbers in the prose
    // GCC's -fcf-protection marks cet_main.o: it supports IBT and SHSTK.
    let main = object("cet_main.cet");
    let x86_feature_1_and = 0xc000_0002;
    assert_eq!(properties_of(&main), Some(vec![(x86_feature_1_and, 0b11)]));
    // Plain gcc output has no note at all.
    assert_eq!(properties_of(&object("cet_lib")), None);
    // All three of cet's objects have the note, so the executable does,
    // in a PT_NOTE and a PT_GNU_PROPERTY of its own, as ld writes them.
    let cet = exe("cet");
    assert_eq!(
        contents(&cet, ".note.gnu.property"),
        ld_contents("cet", ".note.gnu.property")
    );
    let segments = our_segments("cet");
    let ld = ld_segments("cet");
    for kind in ["NOTE ", "GNU_PROPERTY ", "GNU_STACK "] {
        let find = |rows: &[String]| rows.iter().position(|r| r.starts_with(kind));
        assert_eq!(find(&segments), find(&ld), "{kind}");
        assert_eq!(segments[find(&ld).unwrap()], ld[find(&ld).unwrap()]);
    }
    // cet_mixed has a plain object, so ld drops the note, and so does dowel.
    assert!(exe("cet_mixed").section(".note.gnu.property").is_none());
    assert!(!ld_segments("cet_mixed").iter().any(|r| r.starts_with("NOTE")));
    assert!(!our_segments("cet_mixed").iter().any(|r| r.starts_with("NOTE")));
    // @end
}

#[test]
fn an_executable_stack() {
    // @listing execstack
    // @unprinted Chapter 12 quotes its numbers in the prose
    // nonote.s has no .note.GNU-stack section, so ld assumes the worst.
    assert!(object("nonote").section(".note.GNU-stack").is_none());
    assert!(executable_stack(&program("execstack")));
    assert!(!executable_stack(&program("hello")));
    let stack = "GNU_STACK 0x000000 0x0000000000000000 0x0000000000000000 \
                 0x000000 0x000000 RWE 0x10";
    assert!(ld_segments("execstack").contains(&stack.to_string()));
    assert_eq!(our_segments("execstack"), ld_segments("execstack"));
    // @end
}

#[test]
fn comdat_groups() {
    // @listing comdat
    // @unprinted Chapter 12 quotes its numbers in the prose
    // comdat1.o and comdat2.o each have a group "shared": the second is
    // discarded whole, .text.shared and .data.shared both.
    let objects = program("comdat");
    let discarded = discarded_sections(&objects);
    let dropped = |file: usize| -> Vec<&str> {
        let sections = objects[file].sections.iter().enumerate();
        let names = sections.filter(|&(i, _)| discarded[file][i]);
        names.map(|(_, s)| s.name.as_str()).collect()
    };
    assert_eq!(dropped(1), [] as [&str; 0]);
    assert_eq!(dropped(2), [".text.shared", ".data.shared"]);
    // So shared returns 1, from comdat1.o, and there is no .data.
    let comdat = exe("comdat");
    assert!(comdat.section(".data").is_none());
    assert_eq!(contents(&comdat, ".text"), ld_contents("comdat", ".text"));
    assert_eq!(oracle("comdat.ld.exit").trim(), "1");
    if let Some(run) = run("comdat", &link(&objects, options("comdat")).unwrap()) {
        assert_eq!(run.status, 1);
    }
    // @end
}

#[test]
fn the_data_segment_as_ld_places_it() {
    // @listing data-segment
    // @unprinted Chapter 12 quotes its numbers in the prose
    // Every program header is ld's, but for the read-only segment that
    // holds .eh_frame, which dowel doesn't shrink as ld does (Chapter 18).
    // got and got_norelax: ld relaxes the GOT away (Chapter 9).
    let mut same = Vec::new();
    for name in programs() {
        if link(&program(&name), options(&name)).is_err() {
            continue;
        }
        if ["got", "got_norelax"].contains(&name.as_str()) {
            continue;
        }
        let (ours, ld) = (our_segments(&name), ld_segments(&name));
        assert_eq!(ours.len(), ld.len(), "{name}");
        for (a, b) in ours.iter().zip(&ld) {
            let eh_frame = a.starts_with("LOAD 0x002000 0x0000000000402000");
            assert!(a == b || eh_frame, "{name}\n{a}\n{b}");
        }
        if ours == ld {
            same.push(name);
        }
    }
    // The programs with no .eh_frame, or one ld leaves as it is.
    let all_alike = [
        "hello",
        "weak_only",
        "hello_clang",
        "execstack",
        "comdat",
        "build_id",
        "got_addend",
    ];
    // (Since Chapter 18 edits .eh_frame as ld does, so are all the others.)
    assert!(all_alike.iter().all(|name| same.contains(&name.to_string())));
    // common has only .bss to write: its segment's file offset is 0, an
    // offset ld calls meaningless, since there is nothing to map from it.
    let common = our_segments("common");
    assert!(common[3].starts_with("LOAD 0x000000 0x0000000000403000"));
    // @end
}

#[test]
fn relro() {
    // @listing relro
    // undef_weak has a GOT, which a dynamic linker may make read-only after
    // relocating it: ld places it to end on a page boundary, with the
    // three reserved entries of .got.plt after it, and says so in
    // PT_GNU_RELRO.
    // (All but the .eh_frame segment, which is 4 bytes longer: Chapter 18.)
    let ours = our_segments("undef_weak");
    assert_eq!(ours[3..], ld_segments("undef_weak")[3..]);
    assert_eq!(
        ours[5],
        "GNU_RELRO 0x002fe0 0x0000000000403fe0 0x0000000000403fe0 \
         0x000020 0x000020 R 0x1"
    );
    let exe = exe("undef_weak");
    let (_, got_plt) = exe.section(".got.plt").unwrap();
    assert_eq!((got_plt.addr, got_plt.size), (0x403fe8, 24));
    assert_eq!(contents(&exe, ".got.plt"), ld_contents("undef_weak", ".got.plt"));
    let objects = program("undef_weak");
    let link_ = Link::new(&objects, options("undef_weak")).unwrap();
    assert_eq!(link_.address("_GLOBAL_OFFSET_TABLE_"), Some(0x403fe8));
    // @end
}

#[test]
fn the_build_id() {
    // @listing build-id
    // @unprinted Chapter 12 quotes its numbers in the prose
    // The test vector of FIPS 180-4.
    let hex: String = sha1(b"abc").iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(hex, "a9993e364706816aba3e25717850c26c9cd0d89d");
    // dowel's hash of ld's executable is the ID ld wrote in it.
    let ld = ld_contents("build_id", "").unwrap(); // all of build_id.ld.hex
    let note = ld_contents("build_id", ".note.gnu.build-id").unwrap();
    assert_eq!(build_id(&ld), note[16..]);
    // dowel writes the same note header, and its own file's hash.
    let ours = exe("build_id");
    let (i, s) = ours.section(".note.gnu.build-id").unwrap();
    assert_eq!((s.addr, s.size, s.align), (0x400158, 0x24, 4));
    let our_note = ours.data(i);
    assert_eq!(our_note[..16], note[..16]);
    let bytes = link(&program("build_id"), options("build_id")).unwrap();
    assert_eq!(our_note[16..], build_id(&bytes));
    assert_eq!(our_segments("build_id"), ld_segments("build_id"));
    // @end
}

#[test]
fn the_property_note_comes_first() {
    // with --build-id and a GNU property note, ld 2.40 puts
    // .note.gnu.property at 0x4001c8 and .note.gnu.build-id after it.
    let objects = program("cet_build_id");
    let link_ = Link::new(&objects, options("cet_build_id")).unwrap();
    let at = |n: &str| link_.layout.output_section(n).unwrap().addr;
    assert_eq!(
        (at(".note.gnu.property"), at(".note.gnu.build-id")),
        (0x4001c8, 0x4001e8)
    );
}

#[test]
fn a_data_segment_starts_at_its_first_section() {
    // without RELRO, .data aligned to 8 after a 2-byte
    // .rodata: the segment starts at .data, 0x403008, not at 0x403002.
    let exe = link(&program("data_unaligned"), options("data_unaligned")).unwrap();
    let ours = Object::parse("x", exe).unwrap();
    let table = squeeze(&program_headers(&ours.segments));
    assert!(
        table
            .contains("LOAD 0x002008 0x0000000000403008 0x0000000000403008 0x000008")
    );
}
