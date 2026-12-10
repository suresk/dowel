//! The examples in Chapter 19: `cargo test --test book_ch19`. Each message
//! is compared with what GNU ld 2.40 printed for the same objects, recorded
//! in `fixtures/oracle/*.ld.stderr`.
mod common;
use common::*;
use dowel::{Link, Options, load_explained, locate, trace_symbols};

// @listing ld-says
/// What ld printed for `program`, without its "ld: " before each message:
/// what `dowel --ld-messages` prints after "dowel: ".
fn ld_says(file: &str) -> String {
    let text = oracle(file);
    let lines = text.lines().map(|l| l.strip_prefix("ld: ").unwrap_or(l));
    lines.collect::<Vec<_>>().join("\n")
}

/// dowel's messages linking `name`, in ld's words, the output named as
/// ld's was (`/tmp/<name>`).
fn dowel_says(name: &str) -> String {
    let options = Options {
        diagnostics: true,
        output: format!("/tmp/{name}"),
        ..options(name)
    };
    let objects = program(name);
    let error = Link::new(&objects, options.clone()).and_then(|l| l.write());
    error.expect_err("the link fails").to_string()
}
// @end

// @listing locate
#[test]
fn a_location_names_the_function() {
    let main = object("undef_data");
    let (text, _) = main.section(".text.startup").unwrap();
    let at = locate(&main, text, 9);
    assert_eq!(at.function.as_deref(), Some("main"));
    assert_eq!(at.source.as_deref(), Some("undef_data.c"));
    let (data, _) = main.section(".data.rel").unwrap();
    assert_eq!(locate(&main, data, 0).function, None);
}
// @end

// @listing undefined-as-ld
#[test]
fn undefined_references_as_ld_reports_them() {
    // One message per relocation, the function named once for a run.
    for name in ["undefined", "undefined_data", "archive_first", "pingpong"] {
        assert_eq!(dowel_says(name), ld_says(&format!("{name}.ld.stderr")), "{name}");
    }
}
// @end

// @listing duplicate-as-ld
// @unprinted Chapter 19 states what it compares
#[test]
fn multiple_definitions_as_ld_reports_them() {
    for name in ["duplicate", "duplicate_function"] {
        assert_eq!(dowel_says(name), ld_says(&format!("{name}.ld.stderr")), "{name}");
    }
}
// @end

// @listing truncated-as-ld
// @unprinted Chapter 19 states what it compares
#[test]
fn a_truncated_relocation_as_ld_reports_it() {
    assert_eq!(dowel_says("far"), ld_says("far.ld.stderr"));
}
// @end

// @listing trace-as-ld
#[test]
fn trace_symbol_as_ld_traces() {
    let names = ["cube", "square", "nothing"].map(String::from);
    let objects = program("archive");
    let lines = trace_symbols(&objects, &names).join("\n");
    assert_eq!(lines, ld_says("archive.ld.y"));
    let names = ["bump", "counter"].map(String::from);
    let lines = trace_symbols(&program("main_lib"), &names).join("\n");
    assert_eq!(lines, ld_says("main_lib.ld.y"));
}
// @end

// @listing map-as-ld
#[test]
fn the_map_as_ld_writes_it() {
    let (objects, reasons) =
        load_explained(inputs("start.o use_math.o libmath.a")).unwrap();
    let link_ = Link::new(&objects, Options::default()).unwrap();
    let map = link_.map(&reasons);
    let ld = oracle("archive.ld.map");
    // The first part, why each member was loaded, is ld's word for word.
    let why = &map[..map.find("Memory map").unwrap()];
    assert!(why.starts_with("Archive member included") && ld.starts_with(why));
    // Every line of dowel's memory map is a line of ld's (ld's also has
    // its linker script, and the sections it found empty).
    let ld_lines: Vec<String> = ld.lines().map(squeeze).collect();
    let ours = &map[map.find("Memory map").unwrap()..];
    for line in ours.lines().skip(1).filter(|l| !l.trim().is_empty()) {
        assert!(ld_lines.contains(&squeeze(line)), "not in ld's map: {line:?}");
    }
}
// @end

// @listing command-line
#[test]
fn dowel_traces_and_maps() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));
    let (out, map) = (dir.join("traced"), dir.join("traced.map"));
    let ran = std::process::Command::new(env!("CARGO_BIN_EXE_dowel"))
        .current_dir(fixture("obj"))
        .args(["-y", "cube", "--trace-symbol=square", "-o"])
        .arg(&out)
        .arg(format!("-Map={}", map.display()))
        .args(["start.o", "use_math.o", "libmath.a"])
        .output()
        .unwrap();
    assert!(ran.status.success());
    let said = String::from_utf8(ran.stderr).unwrap();
    assert_eq!(said.replace("dowel: ", ""), ld_says("archive.ld.y") + "\n");
    let map = std::fs::read_to_string(map).unwrap();
    assert!(map.starts_with("Archive member included to satisfy reference"));

    // With --ld-messages, the messages of Chapter 5 come in ld's words.
    let failed = std::process::Command::new(env!("CARGO_BIN_EXE_dowel"))
        .current_dir(fixture("obj"))
        .args(["--ld-messages", "-o"])
        .arg(&out)
        .args(["start.o", "dup1.o", "dup2.o"])
        .output()
        .unwrap();
    let said = String::from_utf8(failed.stderr).unwrap();
    assert_eq!(said.replace("dowel: ", ""), ld_says("duplicate.ld.stderr") + "\n");
}
// @end

#[test]
fn only_overflow_is_truncation() {
    // A field past the end of its section isn't "truncated to fit", with
    // ld's messages on or off.
    let mut objects = program("far");
    let far = objects.iter_mut().find(|o| o.name == "far.o").unwrap();
    let (text, _) = far.section(".text").unwrap();
    far.sections[text].relocs[0].offset = 0x100;
    let options = Options { diagnostics: true, ..options("far") };
    let error = Link::new(&objects, options).and_then(|l| l.write()).unwrap_err();
    let error = error.to_string();
    assert!(error.contains("has a field past the end of the section"), "{error}");
    assert!(!error.contains("truncated"));
}
