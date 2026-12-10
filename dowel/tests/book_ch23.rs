//! The examples in Chapter 23: `cargo test --test book_ch23`, linking
//! programs against musl's shared C library as GNU ld links them. They
//! need `cargo xtask musl`; without it they say so and pass.
mod common;
use common::*;
use dowel::*;

/// `bytes` in hex.
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

// @listing dyn-musl
// @unprinted the chapter describes what it compares
/// dowel's link of `program` against musl's `libc.so`, as ld's line in
/// `fixtures/inside.sh` links it, or `None`, after saying so, without
/// musl's files.
fn link_against_libc_so(program: &str) -> Option<Vec<u8>> {
    link_variant(program, "")
}

/// As `link_against_libc_so`, for `variant` "" or "_pie" (with `-pie`
/// and `Scrt1.o`).
fn link_variant(program: &str, variant: &str) -> Option<Vec<u8>> {
    let dir = fixture("musl");
    if !dir.join("libc.so").exists() {
        eprintln!("skipped: no libc.so in fixtures/musl; run `cargo xtask musl`");
        return None;
    }
    let musl_object = |name: &str| Object::read(&dir.join(name)).unwrap();
    let bytes = std::fs::read(dir.join("libc.so")).unwrap();
    // ld records the library under the name the link line gave it.
    let libc = SharedLibrary::parse("/usr/lib/x86_64-linux-musl/libc.so", bytes);
    let inputs = vec![
        Input::Object(musl_object(if variant == "_pie" {
            "Scrt1.o"
        } else {
            "crt1.o"
        })),
        Input::Object(musl_object("crti.o")),
        Input::Object(object(program)),
        Input::Shared(libc.unwrap()),
        Input::Object(musl_object("crtn.o")),
    ];
    let (objects, shared, _) = load_dynamic(inputs).unwrap();
    let options = Options {
        shared,
        interpreter: Some("/lib/ld-musl-x86_64.so.1".into()),
        pie: variant == "_pie",
        ..Options::default()
    };
    Some(link(&objects, options).unwrap())
}

/// Checks dowel's link of musl program `name` against `libc.so` with
/// ld's as far as Chapter 23 can: every section dowel writes is one of
/// ld's, and the tables of names, `.hash`, `.gnu.hash` and `.dynstr`, are
/// ld's byte for byte. Everything with an address in it waits for the PLT
/// that `crt1.o`'s call to `__libc_start_main` goes through, which
/// Chapter 24 makes; `book_ch24.rs` compares the rest.
fn as_ld_links_it(name: &str) {
    let (program, variant) = match name.rsplit_once('_') {
        Some((p, "pie")) => (p, "_pie"),
        _ => (name, ""),
    };
    let exe = match variant {
        "" => link_against_libc_so(program),
        _ => link_variant(program, variant),
    };
    let Some(exe) = exe else { return };
    let ours = Object::parse("dowel", exe).unwrap();
    let ld = squeeze(&oracle(&format!("{name}.ld.readelf")));
    let table = squeeze(&ours.section_table());
    for line in table.lines().filter(|l| l.contains("] .")) {
        let line = line.split_once("] ").unwrap().1;
        let line = line.split_whitespace().next().unwrap();
        assert!(ld.contains(&format!("] {line} ")), "{name}: {line}");
    }
    for section in [".hash", ".gnu.hash", ".dynstr"] {
        let (i, _) = ours.section(section).unwrap();
        let ld = oracle(&format!("{name}.ld{section}.hex"));
        let ld: String = ld.split_whitespace().collect();
        assert_eq!(hex(ours.data(i)), ld, "{name}: {section}");
    }
}

#[test]
fn dyn_musl_as_ld_links_it() {
    as_ld_links_it("dyn_musl");
}
// @end

#[test]
fn the_others_as_ld_links_them() {
    for name in [
        "dyn_plt",
        "dyn_stdout",
        "dyn_weak",
        "dyn_musl_pie",
        "dyn_plt_pie",
        "dyn_stdout_pie",
        "dyn_weak_pie",
    ] {
        as_ld_links_it(name);
    }
}
