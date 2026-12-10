//! The examples in Chapter 8: `cargo test --test book_ch08`.
mod common;
use common::*;
use dowel::elf::*;
use dowel::{Object, Options, link};
use std::process::Command;

#[test]
fn hello_is_an_executable() {
    // @listing hello-exe
    let exe = link(&program("hello"), Options::default()).unwrap();
    let parsed = Object::parse("hello", exe.clone()).unwrap();
    assert_eq!(parsed.header.kind, ET_EXEC);
    assert_eq!(parsed.header.entry, 0x401021); // _start
    let names: Vec<&str> = parsed.sections.iter().map(|s| s.name.as_str()).collect();
    // Chapter 10 adds .symtab and .strtab before .shstrtab.
    assert_eq!(names[..4], ["", ".text", ".rodata", ".eh_frame"]);
    assert_eq!(names.last(), Some(&".shstrtab"));
    // The loaded part of the file ends with .eh_frame, at 0x2048.
    let (_, eh_frame) = parsed.section(".eh_frame").unwrap();
    assert_eq!(eh_frame.offset + eh_frame.size, 0x2048);

    if let Some(run) = run("hello", &exe) {
        assert_eq!(run.status, 0);
        assert_eq!(run.stdout, b"Hello from dowel\n");
    }
    // @end
}

#[test]
fn hello_has_lds_headers() {
    // @listing hello-headers
    let exe =
        Object::parse("hello", link(&program("hello"), Options::default()).unwrap())
            .unwrap();
    let ld = oracle("hello.ld.readelf");
    assert!(ld.contains("Entry point address:               0x401021"));
    assert!(squeeze(&ld).contains(&squeeze(&dowel::program_headers(&exe.segments))));
    // The loaded sections, [1] to [3], are ld's too; then ld has .comment,
    // .symtab and .strtab, and dowel only the section names.
    let ours: Vec<String> =
        squeeze(&exe.section_table()).lines().map(String::from).collect();
    assert!(squeeze(&ld).contains(&ours[2..6].join("\n")));
    // @end
}

#[test]
fn every_program_runs_as_lds_does() {
    // @listing every-program
    for name in programs() {
        let Ok(exe) = link(&program(&name), Options::default()) else { continue };
        if let Some(run) = run(&name, &exe) {
            assert_eq!(
                format!("{}\n", run.status),
                oracle(&format!("{name}.ld.exit"))
            );
            assert_eq!(run.stdout, oracle(&format!("{name}.ld.stdout")).as_bytes());
        }
    }
    // @end
}

#[test]
fn the_same_bytes_as_ld() {
    // @listing same-bytes
    let no_got = [
        "answer",
        "hello",
        "main_lib",
        "main_lib_nopic",
        "data",
        "data_nopic",
        "weak_only",
        "weak_then_strong",
        "strong_then_weak",
        "common",
        "common_sizes",
        "answer_clang",
        "hello_clang",
        "weak_then_common",
        "common_then_weak",
        "absolute",
    ];
    for name in no_got {
        let exe =
            Object::parse(name, link(&program(name), Options::default()).unwrap())
                .unwrap();
        for section in [".text", ".rodata", ".data"] {
            let ours = exe.section(section).map(|(i, _)| exe.data(i).to_vec());
            assert_eq!(ours, ld_contents(name, section), "{name} {section}");
        }
    }
    // @end
}

#[test]
fn no_entry_point() {
    // @listing no-entry
    let objects = vec![object("answer")]; // main, but no _start
    assert_eq!(
        link(&objects, Options::default()).unwrap_err().to_string(),
        "undefined entry symbol `_start'"
    );
    // With -e main it links, but main's ret has no return address to pop.
    let exe = link(&objects, Options { entry: "main".into(), ..Options::default() })
        .unwrap();
    assert_eq!(Object::parse("x", exe).unwrap().header.entry, 0x401000);
    // @end
}

#[test]
fn the_dowel_command() {
    // @listing command
    let out = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("hello-cli");
    let status = Command::new(env!("CARGO_BIN_EXE_dowel"))
        .arg("-o")
        .arg(&out)
        .args(["start.o", "hello.o"].map(|f| fixture(&format!("obj/{f}"))))
        .status()
        .unwrap();
    assert!(status.success());
    let written = std::fs::read(&out).unwrap();
    assert_eq!(written, link(&program("hello"), Options::default()).unwrap());

    let failed = Command::new(env!("CARGO_BIN_EXE_dowel"))
        .args(["start.o", "dup1.o", "dup2.o"].map(|f| fixture(&format!("obj/{f}"))))
        .output()
        .unwrap();
    assert_eq!(failed.status.code(), Some(1));
    assert_eq!(
        String::from_utf8(failed.stderr).unwrap(),
        "dowel: dup2.o: multiple definition of `dup'; dup1.o: first defined here\n"
    );
    // @end
}

#[test]
fn no_damaged_object_makes_dowel_panic() {
    // Every byte of every object of `hello`, replaced in turn by 0x00, 0x80
    // and 0xff: dowel may refuse the link, but must not panic. Debug builds
    // check arithmetic, so an unchecked sum read from the file would panic.
    let objects = program("hello");
    let mut refused = 0;
    for (k, object) in objects.iter().enumerate() {
        for i in 0..object.bytes().len() {
            for v in [0x00, 0x80, 0xff] {
                let mut bytes = object.bytes().to_vec();
                bytes[i] = v;
                let mut inputs = program("hello");
                match Object::parse(&object.name, bytes) {
                    Ok(damaged) => inputs[k] = damaged,
                    Err(_) => {
                        refused += 1;
                        continue;
                    }
                }
                if link(&inputs, Options::default()).is_err() {
                    refused += 1;
                }
            }
        }
    }
    assert!(refused > 0);
}
