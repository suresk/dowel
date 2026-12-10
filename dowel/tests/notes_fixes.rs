//! Tests for the bugs the prose reported in `NOTES-for-code.md`, one each,
//! each against what GNU ld 2.40 did with the same objects.
mod common;
use common::*;
use dowel::{Link, Object, link, program_headers, sha1};

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// dowel's executable for `name` is ld's, byte for byte.
fn same_as_ld(name: &str) -> Vec<u8> {
    let exe = link(&program(name), options(name)).unwrap();
    assert_eq!(hex(&sha1(&exe)), oracle(&format!("{name}.ld.sha1")).trim(), "{name}");
    exe
}

#[test]
fn a_weak_reference_made_strong_loads_its_member() {
    // Chapter 13: ld searches libweak.a again after a pass that loaded a
    // member, so f's member comes in after g's makes f strong.
    let objects = program("archive_weak_strong");
    let names: Vec<&str> = objects.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(
        names,
        ["start.o", "weak_main.o", "libweak.a(weak_b.o)", "libweak.a(weak_a.o)"]
    );
    assert!(
        oracle("archive_weak_strong.ld.trace").ends_with("(libweak.a)weak_a.o\n")
    );
    let exe = same_as_ld("archive_weak_strong");
    if let Some(run) = run("archive_weak_strong", &exe) {
        assert_eq!(run.status, 42);
    }
}

#[test]
fn old_constructors_go_to_init_array() {
    // Chapter 15: .ctors.65434 sorts as priority 101, before
    // .init_array.00150; plain .ctors follows, in .init_array of type
    // INIT_ARRAY with entries of 8 bytes.
    let objects = program("oldctors");
    let link_ = Link::new(&objects, options("oldctors")).unwrap();
    let array = link_.layout.output_section(".init_array").unwrap();
    assert_eq!((array.size, array.kind, array.entsize), (0x18, 14, 8));
    assert!(link_.layout.output_section(".ctors").is_none());
    assert_eq!(oracle("oldctors.ld.stdout"), "bxd\n");
    let exe = same_as_ld("oldctors");
    if let Some(run) = run("oldctors", &exe) {
        assert_eq!((run.status, &run.stdout[..]), (4, &b"bxd\n"[..]));
    }
}

#[test]
fn hash_order_after_the_table_grows() {
    // Chapter 10: 3,107 globals make ld's table grow from 4,051 buckets to
    // 4,093; every symbol is still in ld's order.
    let exe = same_as_ld("many");
    let ours = Object::parse("many", exe).unwrap();
    let globals = ours.symbols.len() - ours.first_global;
    // main, g0 to g3099, start.o's three, _edata, __bss_start and _end.
    assert_eq!(globals, 3107);
}

#[test]
fn the_property_note_comes_first() {
    // Chapter 12: with --build-id and a GNU property note, ld 2.40 puts
    // .note.gnu.property at 0x4001c8 and .note.gnu.build-id after it.
    let objects = program("cet_build_id");
    let link_ = Link::new(&objects, options("cet_build_id")).unwrap();
    let at = |n: &str| link_.layout.output_section(n).unwrap().addr;
    assert_eq!(
        (at(".note.gnu.property"), at(".note.gnu.build-id")),
        (0x4001c8, 0x4001e8)
    );
    same_as_ld("cet_build_id");
}

#[test]
fn a_data_segment_starts_at_its_first_section() {
    // Chapter 12: without RELRO, .data aligned to 8 after a 2-byte
    // .rodata: the segment starts at .data, 0x403008, not at 0x403002.
    let exe = same_as_ld("data_unaligned");
    let ours = Object::parse("x", exe).unwrap();
    let table = squeeze(&program_headers(&ours.segments));
    assert!(
        table
            .contains("LOAD 0x002008 0x0000000000403008 0x0000000000403008 0x000008")
    );
}

#[test]
fn rela_iplt_bounds_after_the_headers() {
    // Chapter 15: with no .rela.iplt, ld defines its bounds where it would
    // be, at the end of the headers (0x400120), in the section after them.
    let exe = same_as_ld("rela_iplt");
    let symbols = Object::parse("x", exe).unwrap().symbol_table();
    let line = squeeze(&symbols);
    assert!(
        line.contains("0000000000400120 0 NOTYPE LOCAL DEFAULT 1 __rela_iplt_start")
    );
}

#[test]
fn an_input_defining_end_keeps_it() {
    // Chapter 15, a deliberate difference: GNU ld's script assigns `_end`
    // over the input's definition (its program reads the zero after .data
    // and exits 5); dowel, like lld 14, keeps the input's `_end` (exit 11).
    assert_eq!(oracle("defines_end.ld.exit").trim(), "5");
    let objects = program("defines_end");
    let link_ = Link::new(&objects, options("defines_end")).unwrap();
    let data = link_.layout.output_section(".data").unwrap();
    let exe = link(&objects, options("defines_end")).unwrap();
    let symbols = squeeze(&Object::parse("x", exe.clone()).unwrap().symbol_table());
    let ld = squeeze(&oracle("defines_end.ld.readelf"));
    // ld: `_end` at the end of .data (0x403008), keeping the input's size.
    assert!(ld.contains("0000000000403008 4 OBJECT GLOBAL DEFAULT 5 _end"));
    let ours = format!("{:016x} 4 OBJECT GLOBAL DEFAULT 5 _end", data.addr);
    assert!(symbols.contains(&ours), "{symbols}");
    if let Some(run) = run("defines_end", &exe) {
        assert_eq!(run.status, 11);
    }
}

#[test]
fn a_lone_tbss_has_no_relro() {
    // Chapter 16: .tbss alone isn't in the file, so ld writes no
    // PT_GNU_RELRO, and the program (x = 6, exit x + 1) is ld's.
    let exe = same_as_ld("tbss_only");
    let ours = Object::parse("x", exe.clone()).unwrap();
    assert!(!ours.segments.iter().any(|p| p.kind == 0x6474_e552));
    if let Some(run) = run("tbss_only", &exe) {
        assert_eq!(run.status, 7);
    }
}

#[test]
fn collected_code_has_no_undefined_references() {
    // Chapter 18: gc_undef.c's only call to `missing` is in `unused`,
    // which --gc-sections collects; ld links it, and it exits 7.
    assert_eq!(oracle("gc_undef.ld.exit").trim(), "7");
    let exe = same_as_ld("gc_undef");
    if let Some(run) = run("gc_undef", &exe) {
        assert_eq!(run.status, 7);
    }
    // Without --gc-sections, the call is kept, and so is the error.
    let options = dowel::Options::default();
    let error = link(&program("gc_undef"), options).unwrap_err().to_string();
    assert!(error.contains("undefined reference to `missing'"));
}
